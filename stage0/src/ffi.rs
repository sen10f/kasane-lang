//! インタプリタの FFI (`extern` 関数の動的呼び出し、C から Kasane へのコールバック、動的ロード)。
//!
//! x86_64 Linux では、System V AMD64 の呼び出し規約を自前の薄いアセンブリ (`ksn_ffi_call_raw`) で実装する。
//! 引数はレジスタ (GP 6 本・XMM 8 本) とスタックへ振り分け、構造体は INTEGER / SSE / MEMORY に分類して渡す
//! (戻り値も同じ)。引数の個数の上限はない。コールバックは、固定個数の入口 (`tramp::<N>`) の表から
//! Kasane の関数ごとに 1 つ割り当て、レジスタを読んでインタプリタへ戻る。
//! 他のターゲット (AArch64・Windows など) は従来の限定版 (整数・ポインタ・浮動小数のみ、6 個まで) で、
//! 構造体の値渡し・コールバックは、呼び出しの名前つきの明確なエラーになる (ネイティブ生成なら x86_64 のみ対応)。
//! 生ポインタの読み書き (`core.ptr.read` / `write` / `add`) は、インタプリタが値の型を持たないので、
//! ポインタを作った側が `Interp::ptr_elem` (アドレス → 要素型) に覚えた型から引く。

use std::ffi::c_void;
use std::rc::Rc;

// ---------------------------------------------------------------- 動的ロード

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    extern "system" {
        pub fn LoadLibraryA(name: *const u8) -> *mut c_void;
        pub fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod sys {
    use std::ffi::c_void;
    #[link(name = "dl")]
    extern "C" {
        pub fn dlopen(path: *const u8, flags: i32) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const u8) -> *mut c_void;
        pub fn dlerror() -> *const u8;
    }
    pub const RTLD_DEFAULT: *mut c_void = std::ptr::null_mut();
}

#[cfg(target_os = "macos")]
mod sys {
    use std::ffi::c_void;
    extern "C" {
        pub fn dlopen(path: *const u8, flags: i32) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const u8) -> *mut c_void;
        pub fn dlerror() -> *const u8;
    }
    pub const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
}

fn cstr(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.bytes().collect();
    v.push(0);
    v
}

/// 共有ライブラリを開く (同じ名前は 1 度だけ)。失敗したら OS のメッセージ。
pub(crate) fn open_lib(lib: &str) -> Result<*mut c_void, String> {
    thread_local! {
        static LIBS: std::cell::RefCell<std::collections::HashMap<String, usize>> = Default::default();
    }
    if let Some(h) = LIBS.with(|l| l.borrow().get(lib).copied()) {
        return Ok(h as *mut c_void);
    }
    let name = cstr(lib);
    #[cfg(windows)]
    let h = unsafe { sys::LoadLibraryA(name.as_ptr()) };
    #[cfg(unix)]
    let h = unsafe { sys::dlopen(name.as_ptr(), 2) };
    if h.is_null() {
        #[cfg(unix)]
        let why = unsafe {
            let e = sys::dlerror();
            if e.is_null() { String::new() } else { std::ffi::CStr::from_ptr(e as *const std::ffi::c_char).to_string_lossy().to_string() }
        };
        #[cfg(windows)]
        let why = String::new();
        return Err(if why.is_empty() { format!("cannot load the shared library `{}`", lib) } else { format!("cannot load the shared library `{}`: {}", lib, why) });
    }
    LIBS.with(|l| l.borrow_mut().insert(lib.to_string(), h as usize));
    Ok(h)
}

/// std.display の実行時 (display_rt.c を build.rs が共有ライブラリにして埋め込んだもの) を開く (プロセスで 1 度だけ)。
/// ディスクに一時ファイルを置かず、memfd に書き出して `/proc/self/fd/N` を dlopen する (Q14)。
#[cfg(target_os = "linux")]
fn display_lib() -> Result<*mut c_void, String> {
    use std::io::Write;
    use std::os::fd::{FromRawFd, IntoRawFd};
    static LIB: std::sync::OnceLock<Result<usize, String>> = std::sync::OnceLock::new();
    extern "C" {
        fn memfd_create(name: *const u8, flags: u32) -> i32;
    }
    let r = LIB.get_or_init(|| {
        let bytes = crate::assets::display_so().ok_or("std.display is not available: this ksn was built without the display runtime (clang was missing when ksn was built)")?;
        let fd = unsafe { memfd_create(c"ksn_display".as_ptr() as *const u8, 1 /* MFD_CLOEXEC */) };
        if fd < 0 {
            return Err(format!("std.display: memfd_create failed: {}", std::io::Error::last_os_error()));
        }
        // SAFETY: memfd_create が返した持ち主の無い記述子。File が閉じる。
        let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
        f.write_all(bytes).map_err(|e| format!("std.display: cannot write the runtime: {}", e))?;
        let fd = f.into_raw_fd();
        let h = open_lib(&format!("/proc/self/fd/{}", fd));
        // 開いた後は写像が中身を持つので記述子は要らない。
        drop(unsafe { std::fs::File::from_raw_fd(fd) });
        h.map(|h| h as usize)
    });
    r.clone().map(|h| h as *mut c_void)
}

#[cfg(not(target_os = "linux"))]
fn display_lib() -> Result<*mut c_void, String> {
    Err("std.display is not available on this host (Linux only)".into())
}

/// シンボルのアドレスを探す。`lib` があればその共有ライブラリ (`dlopen` / `LoadLibrary`)、なければホストの C ライブラリ。
pub fn lookup(lib: Option<&str>, symbol: &str) -> Result<*mut c_void, String> {
    let name = cstr(symbol);
    // std.display の extern (`link "ksn_rt_display_*"`) は、ksn が埋め込んだ display_rt.c の共有ライブラリから引く (段 2a の EF16)。
    if lib.is_none() && symbol.starts_with("ksn_rt_display_") {
        let h = display_lib()?;
        #[cfg(unix)]
        let p = unsafe { sys::dlsym(h, name.as_ptr()) };
        #[cfg(windows)]
        let p = unsafe { sys::GetProcAddress(h, name.as_ptr()) };
        return if p.is_null() { Err(format!("symbol `{}` was not found in the std.display runtime", symbol)) } else { Ok(p) };
    }
    if let Some(lib) = lib {
        let h = open_lib(lib)?;
        #[cfg(windows)]
        let p = unsafe { sys::GetProcAddress(h, name.as_ptr()) };
        #[cfg(unix)]
        let p = unsafe { sys::dlsym(h, name.as_ptr()) };
        return if p.is_null() { Err(format!("symbol `{}` was not found in `{}`", symbol, lib)) } else { Ok(p) };
    }
    #[cfg(windows)]
    unsafe {
        for l in ["ucrtbase.dll", "msvcrt.dll", "kernel32.dll", "user32.dll"] {
            let h = sys::LoadLibraryA(cstr(l).as_ptr());
            if h.is_null() {
                continue;
            }
            let p = sys::GetProcAddress(h, name.as_ptr());
            if !p.is_null() {
                return Ok(p);
            }
        }
        // `[native] dynamic` のライブラリを開いて探す (3.8)。
        for lib in native_candidates() {
            let h = sys::LoadLibraryA(cstr(&lib).as_ptr());
            if h.is_null() {
                continue;
            }
            let p = sys::GetProcAddress(h, name.as_ptr());
            if !p.is_null() {
                return Ok(p);
            }
        }
        Err(format!("symbol `{}` was not found in the host C libraries{}", symbol, native_hint()))
    }
    #[cfg(unix)]
    unsafe {
        let p = sys::dlsym(sys::RTLD_DEFAULT, name.as_ptr());
        if !p.is_null() {
            return Ok(p);
        }
        // 数学関数 (`sqrt` など) は libm にある。インタプリタ自身が libm を使わないとき (超越関数は自前実装) は
        // プロセスに読み込まれていないので、ホストの libm を明示的に開いて探す (macOS は libSystem にある)。
        #[cfg(not(target_os = "macos"))]
        if let Ok(h) = open_lib("libm.so.6") {
            let p = sys::dlsym(h, name.as_ptr());
            if !p.is_null() {
                return Ok(p);
            }
        }
        // `[native] dynamic` のライブラリを開いて探す (3.8)。
        for lib in native_candidates() {
            if let Ok(h) = open_lib(&lib) {
                let p = sys::dlsym(h, name.as_ptr());
                if !p.is_null() {
                    return Ok(p);
                }
            }
        }
        Err(format!("symbol `{}` was not found in the host C libraries{}", symbol, native_hint()))
    }
}

/// `link "lib:symbol"` を (ライブラリ, シンボル) に分ける。`:` が無ければライブラリなし。区切りは最後の `:`
/// (Windows のドライブ文字つきパスを許すため)。
/// `c`・`m` は libc・libm の論理名 (決定 S1) で、ライブラリなしと同じくホストの C ライブラリから引く。
pub fn split_link(link: &str) -> (Option<&str>, &str) {
    match link.rsplit_once(':') {
        Some(("c" | "m", sym)) if !sym.is_empty() => (None, sym),
        Some((lib, sym)) if !lib.is_empty() && !sym.is_empty() => (Some(lib), sym),
        _ => (None, link),
    }
}

/// T7 (信頼の変換 3.1、決定 S1・S5): extern の `link` の書き方の規則。違反なら (符号, 文面)。
/// 書けるのは `link "<ライブラリ>:記号"` で、ライブラリは論理名 `c` (libc)・`m` (libm) か、宣言したパッケージの
/// `[native]` に挙げた名前 (`names`)。wasm の import の `env:` と Windows の `msvcrt` は制限の外 (S5)。
pub fn link_rule(link: &str, names: &[String]) -> Option<(&'static str, String)> {
    let listed = if names.is_empty() { "this package has no [native] table".to_string() } else { format!("[native] lists {}", names.iter().map(|n| format!("`{}`", n)).collect::<Vec<_>>().join(", ")) };
    match link.rsplit_once(':').filter(|(l, s)| !l.is_empty() && !s.is_empty()) {
        None => Some(("E1031", format!(
            "extern without a library: `link \"{0}\"` would take `{0}` from any library of the host; write `link \"<library>:{0}\"` where <library> is `c` (libc), `m` (libm) or a name in the [native] table of kasane.toml ({1})",
            link, listed
        ))),
        Some((l, _)) if matches!(l, "c" | "m" | "env") || l.eq_ignore_ascii_case("msvcrt") || l.eq_ignore_ascii_case("msvcrt.dll") || names.iter().any(|n| n == l) => None,
        Some((l, s)) => Some(("E1032", format!(
            "link library `{}` is not allowed: write `c` (libc), `m` (libm) or a name in the [native] table of kasane.toml ({}); paths and file names such as `libfoo.so` are not accepted, so list the library in [native] static/dynamic (and search) and write `link \"<name>:{}\"`",
            l, listed, s
        ))),
    }
}

// ---------------------------------------------------------------- `[native]` (3.8)

/// `kasane.toml` の `[native]`。インタプリタ (`ksn run`) は `extern` の `lib:` なしのシンボル (リンク時に
/// 解決するもの) を `dynamic` のライブラリから探す。プロセスごとに 1 つで、ロードしたパッケージが設定する
/// (あとの設定が前のものを置き換える)。`static` のアーカイブは実行ファイルへのリンク時にしか読み込めない。
static NATIVE: std::sync::OnceLock<std::sync::Mutex<crate::project::NativeLibs>> = std::sync::OnceLock::new();

/// `[native]` の C のライブラリを登録する (`ksn run` / `ksn test` の前にパッケージのロードが設定する)。
pub fn set_native_libs(nat: &crate::project::NativeLibs) {
    let m = NATIVE.get_or_init(|| std::sync::Mutex::new(crate::project::NativeLibs::default()));
    if let Ok(mut g) = m.lock() {
        *g = nat.clone();
    }
}

fn native() -> crate::project::NativeLibs {
    NATIVE.get_or_init(|| std::sync::Mutex::new(crate::project::NativeLibs::default()))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// OS ごとの共有ライブラリのファイル名 (`-lm` の `m` → `libm.so`)。
pub(crate) fn soname(name: &str) -> String {
    let (prefix, ext) = if cfg!(windows) {
        (String::new(), "dll")
    } else if cfg!(target_os = "macos") {
        ("lib".to_string(), "dylib")
    } else {
        ("lib".to_string(), "so")
    };
    format!("{}{}.{}", prefix, name, ext)
}

/// `[native] dynamic` の名前から開く候補 (OS のローダーに探せるファイル名・`search` の探索先つき)。
fn native_candidates() -> Vec<String> {
    let n = native();
    let mut out = vec![];
    for name in &n.dynamic {
        let so = soname(name);
        out.push(so.clone());
        for d in &n.search {
            out.push(std::path::Path::new(d).join(&so).display().to_string());
        }
    }
    out
}

/// 静的アーカイブだけが理由で見つからないときの助け (インタプリタはアーカイブを読み込めない)。
fn native_hint() -> String {
    let n = native();
    if n.archives.is_empty() {
        String::new()
    } else {
        format!(" (kasane.toml `[native] static` libraries need `ksn build`: the interpreter cannot load archives)")
    }
}

// ---------------------------------------------------------------- C の型の配置 (`layout c`)

/// C の型。構造体の配置は C の規則 (宣言順・自然境界・末尾を整列に切り上げ)。
#[derive(Clone, Debug)]
pub enum CTy {
    /// `i8`..`u64` / `isize` / `usize` / `bool` / `char` / `f32` / `f64` / `ptr` (生ポインタ・関数ポインタ)
    Scalar(&'static str),
    Struct(Rc<CStruct>),
    Array(Rc<CTy>, u32),
}

#[derive(Debug)]
pub struct CStruct {
    pub name: String,
    pub size: u32,
    pub align: u32,
    /// (名前, オフセット, 型)
    pub fields: Vec<(String, u32, CTy)>,
}

pub fn scalar_size(n: &str) -> u32 {
    match n {
        "i8" | "u8" | "bool" => 1,
        "i16" | "u16" => 2,
        "i32" | "u32" | "f32" | "char" => 4,
        _ => 8,
    }
}

pub fn is_float_name(n: &str) -> bool {
    n == "f32" || n == "f64"
}

impl CTy {
    pub fn size(&self) -> u32 {
        match self {
            CTy::Scalar(n) => scalar_size(n),
            CTy::Struct(s) => s.size,
            CTy::Array(e, n) => e.size() * n,
        }
    }
    pub fn align(&self) -> u32 {
        match self {
            CTy::Scalar(n) => scalar_size(n),
            CTy::Struct(s) => s.align,
            CTy::Array(e, _) => e.align(),
        }
    }
    /// 葉のスカラーを (オフセット, 大きさ, 浮動小数か) で並べる。
    pub fn flatten(&self, base: u32, out: &mut Vec<(u32, u32, bool)>) {
        match self {
            CTy::Scalar(n) => out.push((base, scalar_size(n), is_float_name(n))),
            CTy::Struct(s) => {
                for (_, off, t) in &s.fields {
                    t.flatten(base + off, out);
                }
            }
            CTy::Array(e, n) => {
                for i in 0..*n {
                    e.flatten(base + i * e.size(), out);
                }
            }
        }
    }
}

/// 構造体の配置を計算する。空の構造体は C にない (サイズ 0) のでエラー。
pub fn make_struct(name: &str, fields: Vec<(String, CTy)>) -> Result<CStruct, String> {
    if fields.is_empty() {
        return Err(format!("`layout c` struct `{}` has no fields", name));
    }
    let (mut off, mut align) = (0u32, 1u32);
    let mut out = vec![];
    for (n, t) in fields {
        let a = t.align();
        off = off.div_ceil(a) * a;
        let sz = t.size();
        out.push((n, off, t));
        off += sz;
        align = align.max(a);
    }
    Ok(CStruct { name: name.to_string(), size: off.div_ceil(align) * align, align, fields: out })
}

/// 引数・戻り値の渡し方 (System V AMD64): 8 バイトごとの分類 (`true` = SSE) か、メモリ。
#[derive(Clone, Debug, PartialEq)]
pub enum Pass {
    Regs(Vec<bool>),
    Memory,
}

pub fn classify(t: &CTy) -> Pass {
    let mut flat = vec![];
    t.flatten(0, &mut flat);
    classify_flat(&flat, t.size())
}

/// 葉のスカラー (オフセット, 大きさ, 浮動小数か) の並びと全体の大きさから分類する。
pub fn classify_flat(flat: &[(u32, u32, bool)], size: u32) -> Pass {
    if size == 0 || size > 16 {
        return Pass::Memory;
    }
    let n = size.div_ceil(8) as usize;
    // 各 8 バイトは、INTEGER のフィールドが 1 つでもあれば INTEGER、浮動小数だけなら SSE
    let mut sse = vec![true; n];
    for (off, _, f) in flat {
        if !*f {
            sse[(off / 8) as usize] = false;
        }
    }
    Pass::Regs(sse)
}

// ---------------------------------------------------------------- 呼び出し

/// 実引数。`Agg` は構造体 (メモリ上のバイト列と型)。
pub enum ArgV {
    Int(u64),
    F32(f32),
    F64(f64),
    Agg(Vec<u8>, CTy),
}

#[derive(Clone)]
pub enum RetTy {
    Void,
    Int,
    F32,
    F64,
    Agg(CTy),
}

pub enum RetV {
    None,
    Int(u64),
    F32(f32),
    F64(f64),
    Agg(Vec<u8>),
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub const GENERIC: bool = true;
#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
pub const GENERIC: bool = false;

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod x64 {
    use super::*;

    #[repr(C)]
    pub struct Frame {
        pub fnptr: u64,
        pub gp: [u64; 6],
        pub sse: [u64; 8],
        pub stack: *const u64,
        pub nstack: u64,
        pub ret: [u64; 4],
    }

    std::arch::global_asm!(
        ".text",
        ".globl ksn_ffi_call_raw",
        ".type ksn_ffi_call_raw,@function",
        "ksn_ffi_call_raw:",
        "push rbp",
        "mov rbp, rsp",
        "push rbx",
        "push r12",
        "mov rbx, rdi",
        "mov rax, [rbx + 128]",
        "lea rcx, [rax*8 + 15]",
        "and rcx, -16",
        "sub rsp, rcx",
        "mov rsi, [rbx + 120]",
        "mov rdi, rsp",
        "mov rcx, rax",
        "cld",
        "rep movsq",
        "movq xmm0, [rbx + 56]",
        "movq xmm1, [rbx + 64]",
        "movq xmm2, [rbx + 72]",
        "movq xmm3, [rbx + 80]",
        "movq xmm4, [rbx + 88]",
        "movq xmm5, [rbx + 96]",
        "movq xmm6, [rbx + 104]",
        "movq xmm7, [rbx + 112]",
        "mov rdi, [rbx + 8]",
        "mov rsi, [rbx + 16]",
        "mov rdx, [rbx + 24]",
        "mov rcx, [rbx + 32]",
        "mov r8, [rbx + 40]",
        "mov r9, [rbx + 48]",
        "mov r11, [rbx]",
        "mov eax, 8",
        "call r11",
        "mov [rbx + 136], rax",
        "mov [rbx + 144], rdx",
        "movq [rbx + 152], xmm0",
        "movq [rbx + 160], xmm1",
        "lea rsp, [rbp - 16]",
        "pop r12",
        "pop rbx",
        "pop rbp",
        "ret",
        ".size ksn_ffi_call_raw, .-ksn_ffi_call_raw",
    );

    extern "C" {
        fn ksn_ffi_call_raw(f: *mut Frame);
    }

    fn bytes_at(b: &[u8], i: usize) -> u64 {
        let mut x = [0u8; 8];
        let end = (i * 8 + 8).min(b.len());
        x[..end - i * 8].copy_from_slice(&b[i * 8..end]);
        u64::from_le_bytes(x)
    }

    pub unsafe fn call(p: *mut c_void, args: &[ArgV], ret: &RetTy) -> Result<RetV, String> {
        let mut gp: Vec<u64> = vec![];
        let mut sse: Vec<u64> = vec![];
        let mut stack: Vec<u64> = vec![];
        // 戻り値がメモリのときは、隠し引数 (戻り先のアドレス) が最初の GP
        let mut sret: Vec<u64> = vec![];
        if let RetTy::Agg(t) = ret {
            if classify(t) == Pass::Memory {
                sret = vec![0u64; (t.size() as usize).div_ceil(8) + 2];
                gp.push(sret.as_mut_ptr() as u64);
            }
        }
        for a in args {
            match a {
                ArgV::Int(v) => {
                    if gp.len() < 6 { gp.push(*v) } else { stack.push(*v) }
                }
                ArgV::F32(f) => {
                    let v = f.to_bits() as u64;
                    if sse.len() < 8 { sse.push(v) } else { stack.push(v) }
                }
                ArgV::F64(f) => {
                    let v = f.to_bits();
                    if sse.len() < 8 { sse.push(v) } else { stack.push(v) }
                }
                ArgV::Agg(b, t) => match classify(t) {
                    Pass::Regs(cls) => {
                        let need_sse = cls.iter().filter(|s| **s).count();
                        let need_gp = cls.len() - need_sse;
                        if gp.len() + need_gp <= 6 && sse.len() + need_sse <= 8 {
                            for (i, s) in cls.iter().enumerate() {
                                let v = bytes_at(b, i);
                                if *s { sse.push(v) } else { gp.push(v) }
                            }
                        } else {
                            for i in 0..b.len().div_ceil(8) {
                                stack.push(bytes_at(b, i));
                            }
                        }
                    }
                    Pass::Memory => {
                        for i in 0..b.len().div_ceil(8) {
                            stack.push(bytes_at(b, i));
                        }
                    }
                },
            }
        }
        let mut frame = Frame { fnptr: p as u64, gp: [0; 6], sse: [0; 8], stack: stack.as_ptr(), nstack: stack.len() as u64, ret: [0; 4] };
        frame.gp[..gp.len()].copy_from_slice(&gp);
        frame.sse[..sse.len()].copy_from_slice(&sse);
        ksn_ffi_call_raw(&mut frame);
        let [rax, rdx, x0, x1] = frame.ret;
        Ok(match ret {
            RetTy::Void => RetV::None,
            RetTy::Int => RetV::Int(rax),
            RetTy::F32 => RetV::F32(f32::from_bits(x0 as u32)),
            RetTy::F64 => RetV::F64(f64::from_bits(x0)),
            RetTy::Agg(t) => {
                let size = t.size() as usize;
                let mut out = vec![0u8; size.div_ceil(8) * 8];
                match classify(t) {
                    Pass::Memory => {
                        let src = std::slice::from_raw_parts(sret.as_ptr() as *const u8, size);
                        out[..size].copy_from_slice(src);
                    }
                    Pass::Regs(cls) => {
                        let (mut gi, mut si) = (0, 0);
                        for (i, s) in cls.iter().enumerate() {
                            let v = if *s {
                                si += 1;
                                if si == 1 { x0 } else { x1 }
                            } else {
                                gi += 1;
                                if gi == 1 { rax } else { rdx }
                            };
                            out[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                        }
                    }
                }
                out.truncate(size);
                RetV::Agg(out)
            }
        })
    }
}

/// Win64 で構造体をレジスタ 1 つ (値) で渡し・返すか。1・2・4・8 バイト以外は参照 (複製へのポインタ・sret)。
pub fn win64_by_value(t: &CTy) -> bool {
    matches!(t.size(), 1 | 2 | 4 | 8)
}

/// Microsoft x64 (Win64) の呼び出し規約。第 i 引数 (i < 4) は型により RCX/RDX/R8/R9 か XMM0-3 の i 番目 (位置で決まり、
/// 整数と浮動小数で別々に数えない)、5 番目以降は宣言順にスタック。呼び出し時は 32 バイトのシャドウスペースと 16 バイト境界。
/// 構造体は大きさがちょうど 1・2・4・8 バイトなら整数レジスタ 1 つ (浮動小数の欄でも)、それ以外は呼び出し側の複製へのポインタ。
/// 戻り値は RAX/XMM0、1・2・4・8 バイト以外の構造体は sret (隠しポインタが第 1 引数になり、ほかの引数を 1 つずらす)。
/// Linux の試験でも `extern "win64"` で同じ規約の呼び先を作って確かめられるよう、`cfg(test)` では Linux でも組む。
#[cfg(any(all(target_arch = "x86_64", target_os = "windows"), all(test, target_arch = "x86_64", target_os = "linux")))]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
mod x64_win {
    use super::*;

    /// Microsoft x64 呼び出し規約の枠。
    /// [+0] fnptr、[+8..40) gp (RCX,RDX,R8,R9)、[+40..72) sse (XMM0-3)、
    /// [+72] stack ptr、[+80] nstack、[+88..120) ret (RAX,RDX,XMM0,XMM1)
    #[repr(C)]
    pub struct Frame {
        pub fnptr: u64,
        pub gp: [u64; 4],
        pub sse: [u64; 4],
        pub stack: *const u64,
        pub nstack: u64,
        pub ret: [u64; 4],
    }

    // 枠へのポインタは RCX で来る。不揮発の RBX・RSI・RDI は退避して戻す (XMM6-15 は触らない)。
    // 入口の rsp ≡ 8 (mod 16)。rbp・rbx・rsi・rdi の 4 つを積んで ≡ 8、パディング 8 で ≡ 0 にし、
    // スタック引数 + シャドウスペースの分は 16 の倍数に切り上げて確保するので、call の時点で 16 バイト境界になる。
    std::arch::global_asm!(
        ".text",
        ".globl ksn_ffi_call_raw_win",
        "ksn_ffi_call_raw_win:",
        "push rbp",
        "mov rbp, rsp",
        "push rbx",
        "push rsi",
        "push rdi",
        "sub rsp, 8",
        "mov rbx, rcx",
        "mov rax, [rbx + 80]",
        "lea rcx, [rax*8 + 47]",
        "and rcx, -16",
        "sub rsp, rcx",
        "mov rsi, [rbx + 72]",
        "lea rdi, [rsp + 32]",
        "mov rcx, rax",
        "cld",
        "rep movsq",
        "movq xmm0, [rbx + 40]",
        "movq xmm1, [rbx + 48]",
        "movq xmm2, [rbx + 56]",
        "movq xmm3, [rbx + 64]",
        "mov rcx, [rbx + 8]",
        "mov rdx, [rbx + 16]",
        "mov r8,  [rbx + 24]",
        "mov r9,  [rbx + 32]",
        "call qword ptr [rbx]",
        "mov [rbx + 88], rax",
        "mov [rbx + 96], rdx",
        "movq [rbx + 104], xmm0",
        "movq [rbx + 112], xmm1",
        "lea rsp, [rbp - 24]",
        "pop rdi",
        "pop rsi",
        "pop rbx",
        "pop rbp",
        "ret",
    );

    // Windows では "win64" は "C" と同じ。Linux の試験で RCX 渡しにするため明示する。
    extern "win64" {
        fn ksn_ffi_call_raw_win(f: *mut Frame);
    }

    use super::win64_by_value as by_value;

    fn bytes_at(b: &[u8], i: usize) -> u64 {
        let mut x = [0u8; 8];
        let end = (i * 8 + 8).min(b.len());
        x[..end - i * 8].copy_from_slice(&b[i * 8..end]);
        u64::from_le_bytes(x)
    }

    pub unsafe fn call(p: *mut c_void, args: &[ArgV], ret: &RetTy) -> Result<RetV, String> {
        // 位置ごとの 8 バイト。i < 4 は gp[i] と sse[i] の両方に置く (呼び先は型に合う方だけを読む。可変長引数の浮動小数も GP に要るので同じ形)。
        let mut slots: Vec<u64> = vec![];
        // 呼び出しの間生きている領域: sret の戻り先と、参照渡しの構造体の複製 (8 バイト境界)。
        let mut sret_buf: Vec<u64> = vec![];
        let mut copies: Vec<Vec<u64>> = vec![];
        if let RetTy::Agg(t) = ret {
            if !by_value(t) {
                sret_buf = vec![0u64; (t.size() as usize).div_ceil(8).max(1)];
                slots.push(sret_buf.as_mut_ptr() as u64);
            }
        }
        for a in args {
            slots.push(match a {
                ArgV::Int(v) => *v,
                // f32 は XMM の下位 32 ビット (スタックでも 8 バイトの枠の下位)。
                ArgV::F32(f) => f.to_bits() as u64,
                ArgV::F64(f) => f.to_bits(),
                ArgV::Agg(b, t) if by_value(t) => bytes_at(b, 0),
                ArgV::Agg(b, _) => {
                    let mut c = vec![0u64; b.len().div_ceil(8).max(1)];
                    std::ptr::copy_nonoverlapping(b.as_ptr(), c.as_mut_ptr() as *mut u8, b.len());
                    let ptr = c.as_mut_ptr() as u64;
                    copies.push(c);
                    ptr
                }
            });
        }
        let nreg = slots.len().min(4);
        let stack = &slots[nreg..];
        let mut frame = Frame { fnptr: p as u64, gp: [0; 4], sse: [0; 4], stack: stack.as_ptr(), nstack: stack.len() as u64, ret: [0; 4] };
        frame.gp[..nreg].copy_from_slice(&slots[..nreg]);
        frame.sse[..nreg].copy_from_slice(&slots[..nreg]);
        ksn_ffi_call_raw_win(&mut frame);
        drop(copies);

        let [rax, _rdx, x0, _x1] = frame.ret;
        Ok(match ret {
            RetTy::Void => RetV::None,
            RetTy::Int => RetV::Int(rax),
            RetTy::F32 => RetV::F32(f32::from_bits(x0 as u32)),
            RetTy::F64 => RetV::F64(f64::from_bits(x0)),
            RetTy::Agg(t) => {
                let size = t.size() as usize;
                let src: &[u8] = if by_value(t) {
                    &rax.to_le_bytes()[..size]
                } else {
                    std::slice::from_raw_parts(sret_buf.as_ptr() as *const u8, size)
                };
                RetV::Agg(src.to_vec())
            }
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::rc::Rc;

        fn st(name: &str, fields: &[&'static str]) -> CTy {
            let fs = fields.iter().enumerate().map(|(i, n)| (format!("f{}", i), CTy::Scalar(n))).collect();
            CTy::Struct(Rc::new(make_struct(name, fs).unwrap()))
        }
        fn bytes<T>(v: &T) -> Vec<u8> {
            unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()).to_vec() }
        }
        fn int(r: RetV) -> u64 {
            match r {
                RetV::Int(x) => x,
                _ => panic!("not int"),
            }
        }
        fn f64v(r: RetV) -> f64 {
            match r {
                RetV::F64(x) => x,
                _ => panic!("not f64"),
            }
        }
        fn agg(r: RetV) -> Vec<u8> {
            match r {
                RetV::Agg(b) => b,
                _ => panic!("not agg"),
            }
        }

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct S3(u8, u8, u8);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct S5(u8, u8, u8, u8, u8);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct S6(u16, u16, u16);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct S8f(f32, f32);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct S12(i32, i32, i32);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct S24(i64, i64, i64);

        // 呼び先は rustc の "win64" 規約 (Microsoft x64 と同じ割り当て) で作る。
        extern "win64" fn mix(a: i64, b: f64, c: i32, d: f32, e: i64, f: f64, g: u8, h: f32) -> f64 {
            a as f64 * 1e7 + b * 1e6 + c as f64 * 1e5 + d as f64 * 1e4 + e as f64 * 1e3 + f * 1e2 + g as f64 * 10.0 + h as f64
        }
        extern "win64" fn fi(a: f64, b: i64) -> i64 {
            a as i64 * 100 + b
        }
        extern "win64" fn structs(a: S3, b: i32, c: S5, d: f64, e: S6, f: S12, g: S8f, h: S3) -> i64 {
            let s3 = |s: S3| s.0 as i64 + s.1 as i64 * 10 + s.2 as i64 * 100;
            s3(a)
                + b as i64 * 1_000
                + (c.0 as i64 + c.4 as i64) * 10_000
                + d as i64 * 100_000
                + (e.0 as i64 + e.2 as i64) * 1_000_000
                + (f.0 + f.2) as i64 * 10_000_000
                + (g.0 + g.1) as i64 * 100_000_000
                + s3(h) * 1_000_000_000
        }
        extern "win64" fn ret3(x: u8) -> S3 {
            S3(x, x + 1, x + 2)
        }
        extern "win64" fn ret8f(x: f32) -> S8f {
            S8f(x, x * 2.0)
        }
        extern "win64" fn ret12(a: i32) -> S12 {
            S12(a, a + 1, a + 2)
        }
        extern "win64" fn ret24(a: i64, b: f64, c: i64, d: i64, e: i64) -> S24 {
            S24(a + b as i64, c + d, e)
        }

        #[test]
        fn win64_positional_mixed_args_and_stack() {
            let args = [ArgV::Int(1), ArgV::F64(2.0), ArgV::Int(3), ArgV::F32(4.0), ArgV::Int(5), ArgV::F64(6.0), ArgV::Int(7), ArgV::F32(8.0)];
            let r = unsafe { call(mix as *mut c_void, &args, &RetTy::F64) }.unwrap();
            assert_eq!(f64v(r), 12345678.0);
            let r = unsafe { call(fi as *mut c_void, &[ArgV::F64(3.0), ArgV::Int(4)], &RetTy::Int) }.unwrap();
            assert_eq!(int(r), 304);
        }

        #[test]
        fn win64_struct_args_by_value_and_by_reference() {
            let s3 = st("S3", &["u8", "u8", "u8"]);
            let args = [
                ArgV::Agg(bytes(&S3(1, 2, 3)), s3.clone()),
                ArgV::Int(4),
                ArgV::Agg(bytes(&S5(2, 0, 0, 0, 3)), st("S5", &["u8", "u8", "u8", "u8", "u8"])),
                ArgV::F64(6.0),
                ArgV::Agg(bytes(&S6(3, 0, 4)), st("S6", &["u16", "u16", "u16"])),
                ArgV::Agg(bytes(&S12(4, 0, 4)), st("S12", &["i32", "i32", "i32"])),
                ArgV::Agg(bytes(&S8f(4.0, 5.0)), st("S8f", &["f32", "f32"])),
                ArgV::Agg(bytes(&S3(1, 0, 0)), s3),
            ];
            let r = unsafe { call(structs as *mut c_void, &args, &RetTy::Int) }.unwrap();
            assert_eq!(int(r), 1_987_654_321);
        }

        #[test]
        fn win64_struct_returns_in_rax_or_sret() {
            let r = unsafe { call(ret3 as *mut c_void, &[ArgV::Int(5)], &RetTy::Agg(st("S3", &["u8", "u8", "u8"]))) }.unwrap();
            assert_eq!(agg(r), bytes(&S3(5, 6, 7)));
            let r = unsafe { call(ret8f as *mut c_void, &[ArgV::F32(1.5)], &RetTy::Agg(st("S8f", &["f32", "f32"]))) }.unwrap();
            assert_eq!(agg(r), bytes(&S8f(1.5, 3.0)));
            let r = unsafe { call(ret12 as *mut c_void, &[ArgV::Int(7)], &RetTy::Agg(st("S12", &["i32", "i32", "i32"]))) }.unwrap();
            assert_eq!(agg(r), bytes(&S12(7, 8, 9)));
            // sret が第 1 引数をずらすので、第 4 引数 (d) がスタックの先頭へ回る。
            let args = [ArgV::Int(1), ArgV::F64(2.0), ArgV::Int(3), ArgV::Int(4), ArgV::Int(5)];
            let r = unsafe { call(ret24 as *mut c_void, &args, &RetTy::Agg(st("S24", &["i64", "i64", "i64"]))) }.unwrap();
            assert_eq!(agg(r), bytes(&S24(3, 7, 5)));
        }

        // 不揮発レジスタ (RBX・RBP・RSI・RDI・R12-R15) に印を置いてサンクを呼び、戻った後も同じかを確かめる。
        // 奇数個のスタック引数で、確保の切り下げが退避した値を上書きしないことも見る。
        std::arch::global_asm!(
            ".text",
            ".globl ksn_ffi_win_probe",
            "ksn_ffi_win_probe:",
            "push rbx",
            "push rbp",
            "push rsi",
            "push rdi",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "sub rsp, 40",
            "mov rbx, 0x1111",
            "mov rbp, 0x2222",
            "mov rsi, 0x3333",
            "mov rdi, 0x4444",
            "mov r12, 0x5555",
            "mov r13, 0x6666",
            "mov r14, 0x7777",
            "mov r15, 0x8888",
            "call ksn_ffi_call_raw_win",
            "xor eax, eax",
            "cmp rbx, 0x1111",
            "jne 2f",
            "cmp rbp, 0x2222",
            "jne 2f",
            "cmp rsi, 0x3333",
            "jne 2f",
            "cmp rdi, 0x4444",
            "jne 2f",
            "cmp r12, 0x5555",
            "jne 2f",
            "cmp r13, 0x6666",
            "jne 2f",
            "cmp r14, 0x7777",
            "jne 2f",
            "cmp r15, 0x8888",
            "jne 2f",
            "mov eax, 1",
            "2:",
            "add rsp, 40",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rdi",
            "pop rsi",
            "pop rbp",
            "pop rbx",
            "ret",
        );
        extern "win64" {
            fn ksn_ffi_win_probe(f: *mut Frame) -> u32;
        }

        extern "win64" fn five(a: i64, b: i64, c: i64, d: i64, e: i64) -> i64 {
            a + b + c + d + e * 100
        }
        extern "win64" fn seven(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64) -> i64 {
            a + b + c + d + e * 10 + f * 100 + g * 1000
        }
        extern "win64" fn four(a: i64, b: i64, c: i64, d: i64) -> i64 {
            a + b + c + d
        }

        #[test]
        fn win64_thunk_preserves_nonvolatile_registers() {
            let stack = [5u64, 1, 1];
            let cases: [(*mut c_void, u64, i64); 3] = [(four as *mut c_void, 0, 4), (five as *mut c_void, 1, 504), (seven as *mut c_void, 3, 1154)];
            for (fp, nstack, want) in cases {
                let mut f = Frame { fnptr: fp as u64, gp: [1; 4], sse: [0; 4], stack: stack.as_ptr(), nstack, ret: [0; 4] };
                assert_eq!(unsafe { ksn_ffi_win_probe(&mut f) }, 1, "不揮発レジスタが壊れた (nstack={})", nstack);
                assert_eq!(f.ret[0] as i64, want);
            }
        }
    }
}

/// AArch64 Linux の呼び出し (AAPCS64)。整数・ポインタ・浮動小数の引数と戻り値を扱う。
/// 構造体の値渡し・値返しは、この経路では未対応 (ネイティブ生成と同じく x86_64 だけで検証している) なので、名前つきのエラーにする。
#[cfg(all(target_arch = "aarch64", target_os = "linux"))]
mod a64 {
    use super::*;

    /// 呼び出しの枠。先頭から 8 バイトずつ: fnptr (0)、x0..x7 (8..72)、d0..d7 (72..136)、スタックの引数 (136, 144)、戻り値 x0・x1・d0・d1 (152..184)。
    #[repr(C)]
    pub struct Frame {
        pub fnptr: u64,
        pub gp: [u64; 8],
        pub sse: [u64; 8],
        pub stack: *const u64,
        pub nstack: u64,
        pub ret: [u64; 4],
    }

    // 引数をレジスタとスタックへ置き、`blr` で呼び、戻り値を枠へ書き戻す。x19 は呼び出し中の枠の保持に使う (呼び出し先で保存される)。
    std::arch::global_asm!(
        ".text",
        ".globl ksn_ffi_call_raw",
        ".type ksn_ffi_call_raw,%function",
        "ksn_ffi_call_raw:",
        "stp x29, x30, [sp, #-32]!",
        "mov x29, sp",
        "str x19, [sp, #16]",
        "mov x19, x0",
        "ldr x9, [x19, #144]",
        "add x10, x9, #1",
        "and x10, x10, #-2",
        "lsl x10, x10, #3",
        "sub sp, sp, x10",
        "ldr x1, [x19, #136]",
        "mov x12, #0",
        "2:",
        "cmp x12, x9",
        "b.ge 3f",
        "ldr x11, [x1, x12, lsl #3]",
        "str x11, [sp, x12, lsl #3]",
        "add x12, x12, #1",
        "b 2b",
        "3:",
        "ldr d0, [x19, #72]",
        "ldr d1, [x19, #80]",
        "ldr d2, [x19, #88]",
        "ldr d3, [x19, #96]",
        "ldr d4, [x19, #104]",
        "ldr d5, [x19, #112]",
        "ldr d6, [x19, #120]",
        "ldr d7, [x19, #128]",
        "ldr x0, [x19, #8]",
        "ldr x1, [x19, #16]",
        "ldr x2, [x19, #24]",
        "ldr x3, [x19, #32]",
        "ldr x4, [x19, #40]",
        "ldr x5, [x19, #48]",
        "ldr x6, [x19, #56]",
        "ldr x7, [x19, #64]",
        "ldr x16, [x19]",
        "blr x16",
        "str x0, [x19, #152]",
        "str x1, [x19, #160]",
        "str d0, [x19, #168]",
        "str d1, [x19, #176]",
        "mov sp, x29",
        "ldr x19, [sp, #16]",
        "ldp x29, x30, [sp], #32",
        "ret",
        ".size ksn_ffi_call_raw, .-ksn_ffi_call_raw",
    );

    extern "C" {
        fn ksn_ffi_call_raw(f: *mut Frame);
    }

    pub unsafe fn call(p: *mut c_void, args: &[ArgV], ret: &RetTy) -> Result<RetV, String> {
        let mut gp: Vec<u64> = vec![];
        let mut sse: Vec<u64> = vec![];
        // 8 個を超えた引数は、宣言の順にスタックへ 8 バイトずつ置く (AAPCS64 の規則どおり)。
        let mut stack: Vec<u64> = vec![];
        for a in args {
            match a {
                ArgV::Int(v) => {
                    if gp.len() < 8 { gp.push(*v) } else { stack.push(*v) }
                }
                ArgV::F32(f) => {
                    let v = f.to_bits() as u64;
                    if sse.len() < 8 { sse.push(v) } else { stack.push(v) }
                }
                ArgV::F64(f) => {
                    let v = f.to_bits();
                    if sse.len() < 8 { sse.push(v) } else { stack.push(v) }
                }
                ArgV::Agg(..) => return Err("passing a struct by value is not supported by the interpreter on AArch64 yet (it works on x86_64 Linux)".into()),
            }
        }
        let mut frame = Frame { fnptr: p as u64, gp: [0; 8], sse: [0; 8], stack: stack.as_ptr(), nstack: stack.len() as u64, ret: [0; 4] };
        frame.gp[..gp.len()].copy_from_slice(&gp);
        frame.sse[..sse.len()].copy_from_slice(&sse);
        ksn_ffi_call_raw(&mut frame);
        let [x0, _x1, d0, _d1] = frame.ret;
        Ok(match ret {
            RetTy::Void => RetV::None,
            RetTy::Int => RetV::Int(x0),
            RetTy::F32 => RetV::F32(f32::from_bits(d0 as u32)),
            RetTy::F64 => RetV::F64(f64::from_bits(d0)),
            RetTy::Agg(_) => return Err("returning a struct by value is not supported by the interpreter on AArch64 yet (it works on x86_64 Linux)".into()),
        })
    }
}

/// C の関数 `p` を、C の呼び出し規約で呼ぶ (x86_64 Linux は System V AMD64、AArch64 Linux は AAPCS64)。
/// それ以外のホストでは `call_basic` (整数・浮動小数の 6 引数まで) を使う。
pub fn call_generic(p: *mut c_void, args: &[ArgV], ret: &RetTy) -> Result<RetV, String> {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    return unsafe { x64::call(p, args, ret) };
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    return unsafe { a64::call(p, args, ret) };
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    return unsafe { x64_win::call(p, args, ret) };
    #[cfg(not(all(any(target_arch = "x86_64", target_arch = "aarch64"), target_os = "linux")))]
    #[cfg(not(all(target_arch = "x86_64", target_os = "windows")))]
    call_basic(p, args, ret)
}

// ---------------------------------------------------------------- 従来の限定版 (x86_64 Linux 以外)

/// C の呼び出し規約での実引数 (限定版)。`f32` は、下位 32 ビットにビットパターンを置いた `f64` として渡す。
#[derive(Clone, Copy)]
enum Arg {
    Int(i64),
    F32(f32),
    F64(f64),
}

macro_rules! abi_ty {
    (I) => { i64 };
    (F) => { f64 };
}
macro_rules! abi_pick {
    (I, $args:expr, $i:tt) => { match $args.get($i) { Some(Arg::Int(v)) => *v, _ => 0 } };
    (F, $args:expr, $i:tt) => { match $args.get($i) { Some(Arg::F64(v)) => *v, Some(Arg::F32(v)) => f64::from_bits(v.to_bits() as u64), _ => 0.0 } };
}
macro_rules! abi_dispatch {
    (@wrap I, $e:expr) => { RetV::Int($e as u64) };
    (@wrap F, $e:expr) => { RetV::F64($e) };
    ($key:expr, $p:expr, $args:expr, $ret:ident; [$($c:ident $i:tt),*];) => {
        if $key == concat!($(stringify!($c)),*) {
            return Ok(abi_dispatch!(@wrap $ret, std::mem::transmute::<*mut c_void, extern "C" fn($(abi_ty!($c)),*) -> abi_ty!($ret)>($p)($(abi_pick!($c, $args, $i)),*)));
        }
    };
    ($key:expr, $p:expr, $args:expr, $ret:ident; [$($c:ident $i:tt),*]; $n:tt $($rest:tt)*) => {
        abi_dispatch!($key, $p, $args, $ret; [$($c $i,)* I $n]; $($rest)*);
        abi_dispatch!($key, $p, $args, $ret; [$($c $i,)* F $n]; $($rest)*);
    };
}

#[allow(dead_code)]
fn call_basic(p: *mut c_void, args: &[ArgV], ret: &RetTy) -> Result<RetV, String> {
    if args.len() > 6 {
        return Err("an extern call takes at most 6 arguments on this target (the interpreter's generic call is x86_64 Linux only)".into());
    }
    let mut a: Vec<Arg> = vec![];
    for x in args {
        a.push(match x {
            ArgV::Int(v) => Arg::Int(*v as i64),
            ArgV::F32(f) => Arg::F32(*f),
            ArgV::F64(f) => Arg::F64(*f),
            ArgV::Agg(..) => return Err("passing a struct by value is supported by the interpreter on x86_64 Linux only".into()),
        });
    }
    if matches!(ret, RetTy::Agg(_)) {
        return Err("returning a struct by value is supported by the interpreter on x86_64 Linux only".into());
    }
    let float_ret = matches!(ret, RetTy::F32 | RetTy::F64);
    let key: String = (0..6).map(|i| if matches!(a.get(i), Some(Arg::F32(_)) | Some(Arg::F64(_))) { 'F' } else { 'I' }).collect();
    // 引数の位置ごとのクラス (I / F) の組合せの腕を、関数型へ組み替えて呼ぶ (6 個に満たない分は 0 を渡す)。
    let r = (|| -> Result<RetV, String> {
        unsafe {
            if float_ret {
                abi_dispatch!(key, p, a, F; []; 0 1 2 3 4 5);
            } else {
                abi_dispatch!(key, p, a, I; []; 0 1 2 3 4 5);
            }
        }
        Err("this argument pattern is not supported by the interpreter".into())
    })()?;
    Ok(match (r, ret) {
        (RetV::F64(x), RetTy::F32) => RetV::F32(f32::from_bits(x.to_bits() as u32)),
        (_, RetTy::Void) => RetV::None,
        (r, _) => r,
    })
}

// ---------------------------------------------------------------- コールバック (C から Kasane)

/// コールバックの入口の表の大きさ。Kasane の関数 (またはクロージャ式) ごとに 1 つ使う。
pub const CALLBACK_SLOTS: usize = 1072;

/// 入口から呼ばれるハンドラ: (スロット, GP レジスタ 6 本, XMM レジスタ 8 本の下位 64 ビット, 戻り値の書き出し先) -> ()。
/// ハンドラは `out` の `rax`/`rdx`/`x0`/`x1` に、この入口の戻り値のレジスタクラス (`RetAbi`) に従って
/// C が読むレジスタの中身を書き込む。メモリ返し (`sret`) の構造体は、第 1 GP 引数 (`gp[0]`) が示す先に
/// ハンドラ自身がバイト列を書き込み、`out` は書き換えない。
pub struct RetRegs {
    pub rax: u64,
    pub rdx: u64,
    pub x0: u64,
    pub x1: u64,
}

impl Default for RetRegs {
    fn default() -> Self {
        RetRegs { rax: 0, rdx: 0, x0: 0, x1: 0 }
    }
}

/// コールバックの戻り値のレジスタクラス (x86_64 System V)。
pub enum RetAbi {
    /// `()`、またはメモリ返し (`sret`：呼び出し側が第 1 引数で渡すポインタに書き込む)。
    Void,
    /// 1 つの整数八バイト: RAX。
    Int,
    /// 2 つの整数八バイト: RAX, RDX。
    Int2,
    /// 1 つの浮動小数点八バイト: XMM0。
    F64,
    /// 2 つの浮動小数点八バイト: XMM0, XMM1。
    F64_2,
    /// 整数八バイト + 浮動小数点八バイト: RAX, XMM0。
    IntF64,
    /// 浮動小数点八バイト + 整数八バイト: XMM0, RAX。
    F64Int,
}

/// 構造体の戻り値の `CTy` から `RetAbi` を決める (`classify` の分類をそのまま使う)。
pub fn ret_abi(t: &CTy) -> RetAbi {
    match classify(t) {
        Pass::Memory => RetAbi::Void,
        Pass::Regs(cls) => match cls.as_slice() {
            [false] => RetAbi::Int,
            [true] => RetAbi::F64,
            [false, false] => RetAbi::Int2,
            [true, true] => RetAbi::F64_2,
            [false, true] => RetAbi::IntF64,
            [true, false] => RetAbi::F64Int,
            _ => RetAbi::Void, // ありえない: 16 バイト以下なら 2 つの八バイトまで
        },
    }
}

/// 入口から呼ばれるハンドラ: (スロット, GP レジスタ 6 本, XMM レジスタ 8 本の下位 64 ビット,
/// 呼び出し元のスタック上の実引数領域の先頭 (戻り番地のすぐ後、8 バイトずつ、`Pass::Memory`
/// の構造体だけが宣言の順に並ぶ。レジスタクラスの引数はここには現れない), 戻り値の書き出し先)。
pub type CallbackHandler = fn(usize, &[u64; 6], &[u64; 8], *const u64, &mut RetRegs);

/// 入口の番号の振り分け: `0..VM_SLOT_BASE` は木走査 (`ffi_interp`)、`VM_SLOT_BASE..` はバイトコード VM (`vm/run.rs`)。
/// 同じプロセスで両方が動いても (`ksn test --engine=both`)、ハンドラが混ざらない。
pub const VM_SLOT_BASE: usize = 48;

static HANDLER: std::sync::OnceLock<CallbackHandler> = std::sync::OnceLock::new();
static VM_HANDLER: std::sync::OnceLock<CallbackHandler> = std::sync::OnceLock::new();

pub fn set_vm_callback_handler(h: CallbackHandler) {
    let _ = VM_HANDLER.set(h);
}

pub fn set_callback_handler(h: CallbackHandler) {
    let _ = HANDLER.set(h);
}

fn handler_for(n: usize) -> CallbackHandler {
    let h = if n >= VM_SLOT_BASE { VM_HANDLER.get() } else { HANDLER.get() };
    *h.expect("callback handler")
}

/// スロット `N` の入口 (C から見た関数ポインタ)。`ret` に応じて 7 つの戻り値のレジスタクラスを使い分ける。
/// `N` は入口番号 (スロット)。レジスタを読んでハンドラへ渡し、ハンドラが書き込んだ `out` から戻り値を作る。
///
/// メモリクラスの構造体 (`size > 16`) は System V AMD64 でスタック (戻り番地のすぐ後、8 バイトずつ) に渡され、
/// レジスタは消費しない。`extern "C" fn` のトランポリンでは入口時の `rsp` が prologue 後でずれるため、
/// トランポリンは `global_asm!` で書き、入口時の `rsp` をそのままスタック引数の基点にする。
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod x64_trampoline {
    use core::arch::global_asm;
    use super::{handler_for, RetRegs};

    /// トランポリンの共有ディスパッチャ。`global_asm!` のトランポリンから呼ばれる。
    /// レジスタ実引数をメモリ上の配列に退避し、コールバックのハンドラを呼んで戻り値を `out` に書き込む。
    /// `stack` は呼び出し元のスタック上の実引数領域の先頭 (戻り番地のすぐ後)。
    #[no_mangle]
    pub extern "C" fn ksn_tramp_dispatch(
        slot: usize,
        gp: *const u64,
        sse: *const u64,
        stack: *const u64,
        out: *mut RetRegs,
    ) {
        let h = handler_for(slot);
        // SAFETY: トランポリンが `gp`/`sse` は 6/8 個、`out` は書き込み可能、`stack` は
        // ハンドラが必要な分だけ確保された領域を示す。
        unsafe {
            h(slot, &*(gp as *const [u64; 6]), &*(sse as *const [u64; 8]), stack, &mut *out);
        }
    }

    /// スロット `N` の入口スタブ。
    /// `mov r10d, N; lea rax, [rip + 共有ルーチン]; jmp *rax`。全スロットで固定 16 バイトなので、
    /// 入口 `i` のアドレスは `スロット0 のアドレス + i * 16` で求められる（`.quad` アドレス表は
    /// PIE リンク時にローカルシンボルへの絶対リロケーションとなりリンクエラーになるため使わない）。
    macro_rules! stub {
        ($ret:literal, $($n:literal),*) => {
            concat!(
                $(concat!(
                    "ksn_tramp_", $ret, "_", stringify!($n), ":\n",
                    "    mov r10d, ", stringify!($n), "\n",
                    "    lea rax, [rip + ksn_tramp_", $ret, "_shared]\n",
                    "    jmp rax\n",
                    "    nop\n",
                )),*
            )
        };
    }

    /// マクロ `M` に `M!("void", 0, 1, ..., 63)` を展開する。
    macro_rules! for_each_slot {
        ($macro:ident, $ret:literal) => {
            $macro!($ret, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 239, 240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 251, 252, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 267, 268, 269, 270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294, 295, 296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314, 315, 316, 317, 318, 319, 320, 321, 322, 323, 324, 325, 326, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 347, 348, 349, 350, 351, 352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362, 363, 364, 365, 366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 378, 379, 380, 381, 382, 383, 384, 385, 386, 387, 388, 389, 390, 391, 392, 393, 394, 395, 396, 397, 398, 399, 400, 401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415, 416, 417, 418, 419, 420, 421, 422, 423, 424, 425, 426, 427, 428, 429, 430, 431, 432, 433, 434, 435, 436, 437, 438, 439, 440, 441, 442, 443, 444, 445, 446, 447, 448, 449, 450, 451, 452, 453, 454, 455, 456, 457, 458, 459, 460, 461, 462, 463, 464, 465, 466, 467, 468, 469, 470, 471, 472, 473, 474, 475, 476, 477, 478, 479, 480, 481, 482, 483, 484, 485, 486, 487, 488, 489, 490, 491, 492, 493, 494, 495, 496, 497, 498, 499, 500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517, 518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535, 536, 537, 538, 539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553, 554, 555, 556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571, 572, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586, 587, 588, 589, 590, 591, 592, 593, 594, 595, 596, 597, 598, 599, 600, 601, 602, 603, 604, 605, 606, 607, 608, 609, 610, 611, 612, 613, 614, 615, 616, 617, 618, 619, 620, 621, 622, 623, 624, 625, 626, 627, 628, 629, 630, 631, 632, 633, 634, 635, 636, 637, 638, 639, 640, 641, 642, 643, 644, 645, 646, 647, 648, 649, 650, 651, 652, 653, 654, 655, 656, 657, 658, 659, 660, 661, 662, 663, 664, 665, 666, 667, 668, 669, 670, 671, 672, 673, 674, 675, 676, 677, 678, 679, 680, 681, 682, 683, 684, 685, 686, 687, 688, 689, 690, 691, 692, 693, 694, 695, 696, 697, 698, 699, 700, 701, 702, 703, 704, 705, 706, 707, 708, 709, 710, 711, 712, 713, 714, 715, 716, 717, 718, 719, 720, 721, 722, 723, 724, 725, 726, 727, 728, 729, 730, 731, 732, 733, 734, 735, 736, 737, 738, 739, 740, 741, 742, 743, 744, 745, 746, 747, 748, 749, 750, 751, 752, 753, 754, 755, 756, 757, 758, 759, 760, 761, 762, 763, 764, 765, 766, 767, 768, 769, 770, 771, 772, 773, 774, 775, 776, 777, 778, 779, 780, 781, 782, 783, 784, 785, 786, 787, 788, 789, 790, 791, 792, 793, 794, 795, 796, 797, 798, 799, 800, 801, 802, 803, 804, 805, 806, 807, 808, 809, 810, 811, 812, 813, 814, 815, 816, 817, 818, 819, 820, 821, 822, 823, 824, 825, 826, 827, 828, 829, 830, 831, 832, 833, 834, 835, 836, 837, 838, 839, 840, 841, 842, 843, 844, 845, 846, 847, 848, 849, 850, 851, 852, 853, 854, 855, 856, 857, 858, 859, 860, 861, 862, 863, 864, 865, 866, 867, 868, 869, 870, 871, 872, 873, 874, 875, 876, 877, 878, 879, 880, 881, 882, 883, 884, 885, 886, 887, 888, 889, 890, 891, 892, 893, 894, 895, 896, 897, 898, 899, 900, 901, 902, 903, 904, 905, 906, 907, 908, 909, 910, 911, 912, 913, 914, 915, 916, 917, 918, 919, 920, 921, 922, 923, 924, 925, 926, 927, 928, 929, 930, 931, 932, 933, 934, 935, 936, 937, 938, 939, 940, 941, 942, 943, 944, 945, 946, 947, 948, 949, 950, 951, 952, 953, 954, 955, 956, 957, 958, 959, 960, 961, 962, 963, 964, 965, 966, 967, 968, 969, 970, 971, 972, 973, 974, 975, 976, 977, 978, 979, 980, 981, 982, 983, 984, 985, 986, 987, 988, 989, 990, 991, 992, 993, 994, 995, 996, 997, 998, 999, 1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 1015, 1016, 1017, 1018, 1019, 1020, 1021, 1022, 1023, 1024, 1025, 1026, 1027, 1028, 1029, 1030, 1031, 1032, 1033, 1034, 1035, 1036, 1037, 1038, 1039, 1040, 1041, 1042, 1043, 1044, 1045, 1046, 1047, 1048, 1049, 1050, 1051, 1052, 1053, 1054, 1055, 1056, 1057, 1058, 1059, 1060, 1061, 1062, 1063, 1064, 1065, 1066, 1067, 1068, 1069, 1070, 1071)
        };
    }

    /// 戻り値クラスごとの共有ルーチン＋入口アドレスの表を、`global_asm!` で 1 つずつ定義する。
    /// 枠: [rsp+0..48) = gp[0..5]、[rsp+48..112) = sse[0..7]、[rsp+112..120) = スタック領域の先頭、
    /// [rsp+120..152) = `out` (rax/rdx/x0/x1)。入口時の `rsp` は 16 バイト境界から 8 バイトずれているので、
    /// 152 バイト減らすと `call` 直前に 16 バイト境界になる。
    /// 最後の命令列（`$retbody`）はハンドラの戻り値を `out` ([rsp+120..152)) からレジスタへ戻す。
    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_void_shared\n",
        ".type ksn_tramp_void_shared, @function\n",
        "ksn_tramp_void_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_void_shared, .-ksn_tramp_void_shared\n",
        ".globl ksn_tramp_void_0\n",
        for_each_slot!(stub, "void"),
    );

    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_int_shared\n",
        ".type ksn_tramp_int_shared, @function\n",
        "ksn_tramp_int_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    mov rax, [rsp + 120]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_int_shared, .-ksn_tramp_int_shared\n",
        ".globl ksn_tramp_int_0\n",
        for_each_slot!(stub, "int"),
    );

    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_int2_shared\n",
        ".type ksn_tramp_int2_shared, @function\n",
        "ksn_tramp_int2_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    mov rax, [rsp + 120]\n",
        "    mov rdx, [rsp + 128]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_int2_shared, .-ksn_tramp_int2_shared\n",
        ".globl ksn_tramp_int2_0\n",
        for_each_slot!(stub, "int2"),
    );

    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_f64_shared\n",
        ".type ksn_tramp_f64_shared, @function\n",
        "ksn_tramp_f64_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    movq xmm0, [rsp + 136]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_f64_shared, .-ksn_tramp_f64_shared\n",
        ".globl ksn_tramp_f64_0\n",
        for_each_slot!(stub, "f64"),
    );

    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_f64_2_shared\n",
        ".type ksn_tramp_f64_2_shared, @function\n",
        "ksn_tramp_f64_2_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    movq xmm0, [rsp + 136]\n",
        "    movq xmm1, [rsp + 144]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_f64_2_shared, .-ksn_tramp_f64_2_shared\n",
        ".globl ksn_tramp_f64_2_0\n",
        for_each_slot!(stub, "f64_2"),
    );

    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_int_f64_shared\n",
        ".type ksn_tramp_int_f64_shared, @function\n",
        "ksn_tramp_int_f64_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    mov rax, [rsp + 120]\n",
        "    movq xmm0, [rsp + 136]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_int_f64_shared, .-ksn_tramp_int_f64_shared\n",
        ".globl ksn_tramp_int_f64_0\n",
        for_each_slot!(stub, "int_f64"),
    );

    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_f64_int_shared\n",
        ".type ksn_tramp_f64_int_shared, @function\n",
        "ksn_tramp_f64_int_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 0], rdi\n",
        "    mov [rsp + 8], rsi\n",
        "    mov [rsp + 16], rdx\n",
        "    mov [rsp + 24], rcx\n",
        "    mov [rsp + 32], r8\n",
        "    mov [rsp + 40], r9\n",
        "    movq [rsp + 48], xmm0\n",
        "    movq [rsp + 56], xmm1\n",
        "    movq [rsp + 64], xmm2\n",
        "    movq [rsp + 72], xmm3\n",
        "    movq [rsp + 80], xmm4\n",
        "    movq [rsp + 88], xmm5\n",
        "    movq [rsp + 96], xmm6\n",
        "    movq [rsp + 104], xmm7\n",
        "    lea rax, [r11 + 8]\n",
        "    mov [rsp + 112], rax\n",
        "    mov rdi, r10\n",
        "    lea rsi, [rsp + 0]\n",
        "    lea rdx, [rsp + 48]\n",
        "    mov rcx, [rsp + 112]\n",
        "    lea r8, [rsp + 120]\n",
        "    call ksn_tramp_dispatch\n",
        "    movq xmm0, [rsp + 136]\n",
        "    mov rax, [rsp + 120]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".size ksn_tramp_f64_int_shared, .-ksn_tramp_f64_int_shared\n",
        ".globl ksn_tramp_f64_int_0\n",
        for_each_slot!(stub, "f64_int"),
    );

    /// 各戻り値クラスのスロット 0 の入口アドレス。`global_asm!` のラベルはシンボル（Rust の値ではない）なので、
    /// `extern "C"` の `static` として宣言し、`trampoline()` から `base + i * 16` のアドレスを取得する。
    extern "C" {
        pub(crate) static ksn_tramp_void_0: usize;
        pub(crate) static ksn_tramp_int_0: usize;
        pub(crate) static ksn_tramp_int2_0: usize;
        pub(crate) static ksn_tramp_f64_0: usize;
        pub(crate) static ksn_tramp_f64_2_0: usize;
        pub(crate) static ksn_tramp_int_f64_0: usize;
        pub(crate) static ksn_tramp_f64_int_0: usize;
    }
}

/// Microsoft x64 (Win64) コールバックトランポリン。
/// SysV と異なり、整数レジスタ 4 つ (RCX/RDX/R8/R9) と XMM レジスタ 4 つ (XMM0-3)、
/// 32 バイトのシャドウスペースを使う。戻り値クラスごとに共有ルーチンを分けず、
/// 1 つの共有ルーチンで `out` (RetRegs) の rax/rdx/x0/x1 をすべてレジスタに書き戻すので、
/// C 側が使うレジスタだけを読む。全スタブ固定 16 バイト。
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
mod x64_win_trampoline {
    use core::arch::global_asm;
    use super::{handler_for, RetRegs};

    /// トランポリンの共有ディスパッチャ。`global_asm!` のトランポリンから呼ばれる。
    /// 引数は SysV と同じ署名 (slot, gp, sse, stack, out)。Windows では 5 番目の `out` はスタック経由。
    #[no_mangle]
    pub extern "C" fn ksn_tramp_dispatch(
        slot: usize,
        gp: *const u64,
        sse: *const u64,
        stack: *const u64,
        out: *mut RetRegs,
    ) {
        let h = handler_for(slot);
        // SAFETY: トランポリンが `gp`/`sse` は 6/8 個 (Windows は先頭 4 つが有効)、`out` は書き込み可能、
        // `stack` はハンドラが必要な分だけ確保された領域を示す。
        unsafe {
            h(slot, &*(gp as *const [u64; 6]), &*(sse as *const [u64; 8]), stack, &mut *out);
        }
    }

    /// スロット `N` の入口スタブ。`mov r10d, N; lea rax, [rip + 共有ルーチン]; jmp rax`。
    /// 全スタブ固定 16 バイトなので、入口 `i` のアドレスは `スロット0 のアドレス + i * 16` で求められる。
    macro_rules! stub {
        ($($n:literal),*) => {
            concat!(
                $(concat!(
                    "ksn_tramp_win_", stringify!($n), ":\n",
                    "    mov r10d, ", stringify!($n), "\n",
                    "    lea rax, [rip + ksn_tramp_win_shared]\n",
                    "    jmp rax\n",
                    "    nop\n",
                )),*
            )
        };
    }

    /// マクロ `M` に `M!(0, 1, ..., 63)` を展開する。
    macro_rules! for_each_slot {
        ($macro:ident) => {
            $macro!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135, 136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 190, 191, 192, 193, 194, 195, 196, 197, 198, 199, 200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 215, 216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 239, 240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 251, 252, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 267, 268, 269, 270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288, 289, 290, 291, 292, 293, 294, 295, 296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311, 312, 313, 314, 315, 316, 317, 318, 319, 320, 321, 322, 323, 324, 325, 326, 327, 328, 329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 347, 348, 349, 350, 351, 352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362, 363, 364, 365, 366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 378, 379, 380, 381, 382, 383, 384, 385, 386, 387, 388, 389, 390, 391, 392, 393, 394, 395, 396, 397, 398, 399, 400, 401, 402, 403, 404, 405, 406, 407, 408, 409, 410, 411, 412, 413, 414, 415, 416, 417, 418, 419, 420, 421, 422, 423, 424, 425, 426, 427, 428, 429, 430, 431, 432, 433, 434, 435, 436, 437, 438, 439, 440, 441, 442, 443, 444, 445, 446, 447, 448, 449, 450, 451, 452, 453, 454, 455, 456, 457, 458, 459, 460, 461, 462, 463, 464, 465, 466, 467, 468, 469, 470, 471, 472, 473, 474, 475, 476, 477, 478, 479, 480, 481, 482, 483, 484, 485, 486, 487, 488, 489, 490, 491, 492, 493, 494, 495, 496, 497, 498, 499, 500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517, 518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535, 536, 537, 538, 539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553, 554, 555, 556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571, 572, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586, 587, 588, 589, 590, 591, 592, 593, 594, 595, 596, 597, 598, 599, 600, 601, 602, 603, 604, 605, 606, 607, 608, 609, 610, 611, 612, 613, 614, 615, 616, 617, 618, 619, 620, 621, 622, 623, 624, 625, 626, 627, 628, 629, 630, 631, 632, 633, 634, 635, 636, 637, 638, 639, 640, 641, 642, 643, 644, 645, 646, 647, 648, 649, 650, 651, 652, 653, 654, 655, 656, 657, 658, 659, 660, 661, 662, 663, 664, 665, 666, 667, 668, 669, 670, 671, 672, 673, 674, 675, 676, 677, 678, 679, 680, 681, 682, 683, 684, 685, 686, 687, 688, 689, 690, 691, 692, 693, 694, 695, 696, 697, 698, 699, 700, 701, 702, 703, 704, 705, 706, 707, 708, 709, 710, 711, 712, 713, 714, 715, 716, 717, 718, 719, 720, 721, 722, 723, 724, 725, 726, 727, 728, 729, 730, 731, 732, 733, 734, 735, 736, 737, 738, 739, 740, 741, 742, 743, 744, 745, 746, 747, 748, 749, 750, 751, 752, 753, 754, 755, 756, 757, 758, 759, 760, 761, 762, 763, 764, 765, 766, 767, 768, 769, 770, 771, 772, 773, 774, 775, 776, 777, 778, 779, 780, 781, 782, 783, 784, 785, 786, 787, 788, 789, 790, 791, 792, 793, 794, 795, 796, 797, 798, 799, 800, 801, 802, 803, 804, 805, 806, 807, 808, 809, 810, 811, 812, 813, 814, 815, 816, 817, 818, 819, 820, 821, 822, 823, 824, 825, 826, 827, 828, 829, 830, 831, 832, 833, 834, 835, 836, 837, 838, 839, 840, 841, 842, 843, 844, 845, 846, 847, 848, 849, 850, 851, 852, 853, 854, 855, 856, 857, 858, 859, 860, 861, 862, 863, 864, 865, 866, 867, 868, 869, 870, 871, 872, 873, 874, 875, 876, 877, 878, 879, 880, 881, 882, 883, 884, 885, 886, 887, 888, 889, 890, 891, 892, 893, 894, 895, 896, 897, 898, 899, 900, 901, 902, 903, 904, 905, 906, 907, 908, 909, 910, 911, 912, 913, 914, 915, 916, 917, 918, 919, 920, 921, 922, 923, 924, 925, 926, 927, 928, 929, 930, 931, 932, 933, 934, 935, 936, 937, 938, 939, 940, 941, 942, 943, 944, 945, 946, 947, 948, 949, 950, 951, 952, 953, 954, 955, 956, 957, 958, 959, 960, 961, 962, 963, 964, 965, 966, 967, 968, 969, 970, 971, 972, 973, 974, 975, 976, 977, 978, 979, 980, 981, 982, 983, 984, 985, 986, 987, 988, 989, 990, 991, 992, 993, 994, 995, 996, 997, 998, 999, 1000, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 1015, 1016, 1017, 1018, 1019, 1020, 1021, 1022, 1023, 1024, 1025, 1026, 1027, 1028, 1029, 1030, 1031, 1032, 1033, 1034, 1035, 1036, 1037, 1038, 1039, 1040, 1041, 1042, 1043, 1044, 1045, 1046, 1047, 1048, 1049, 1050, 1051, 1052, 1053, 1054, 1055, 1056, 1057, 1058, 1059, 1060, 1061, 1062, 1063, 1064, 1065, 1066, 1067, 1068, 1069, 1070, 1071)
        };
    }

    /// 枠: [rsp+0..32) = シャドウスペース、[rsp+32..40) = 5 番目のスタック引数 (out ポインタ)、
    /// [rsp+40..72) = out (RetRegs: rax/rdx/x0/x1)、[rsp+72..104) = gp (RCX,RDX,R8,R9)、
    /// [rsp+104..136) = sse (XMM0-3)、[rsp+136..144) = スタック領域の先頭、[rsp+144..152) = パディング。
    /// 入口時の `rsp` は 16 バイト境界から 8 バイトずれているので、152 (≡8 mod 16) 減らすと
    /// `call` 直前に 16 バイト境界になる。
    global_asm!(
        ".align 16\n",
        ".globl ksn_tramp_win_shared\n",
        "ksn_tramp_win_shared:\n",
        "    mov r11, rsp\n",
        "    sub rsp, 152\n",
        "    mov [rsp + 72], rcx\n",
        "    mov [rsp + 80], rdx\n",
        "    mov [rsp + 88], r8\n",
        "    mov [rsp + 96], r9\n",
        "    movq [rsp + 104], xmm0\n",
        "    movq [rsp + 112], xmm1\n",
        "    movq [rsp + 120], xmm2\n",
        "    movq [rsp + 128], xmm3\n",
        // 5 番目以降の引数は、戻り番地 (8) とシャドウスペース (32) の後にある。
        "    lea rax, [r11 + 40]\n",
        "    mov [rsp + 136], rax\n",
        "    mov rcx, r10\n",
        "    lea rdx, [rsp + 72]\n",
        "    lea r8, [rsp + 104]\n",
        "    mov r9, [rsp + 136]\n",
        "    lea rax, [rsp + 40]\n",
        "    mov [rsp + 32], rax\n",
        "    call ksn_tramp_dispatch\n",
        "    mov rax, [rsp + 40]\n",
        "    mov rdx, [rsp + 48]\n",
        "    movq xmm0, [rsp + 56]\n",
        "    movq xmm1, [rsp + 64]\n",
        "    add rsp, 152\n",
        "    ret\n",
        ".globl ksn_tramp_win_0\n",
        for_each_slot!(stub),
    );

    /// スロット 0 の入口アドレス。`trampoline()` から `base + i * 16` のアドレスを取得する。
    extern "C" {
        pub(crate) static ksn_tramp_win_0: usize;
    }
}

/// コールバックトランポリンの入口アドレスの表。
/// スロット `i` の入口は、`戻り値クラスのスロット 0 アドレス + i * 16`（全スタブ固定 16 バイト）。
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub fn trampoline(i: usize, ret: RetAbi) -> Option<usize> {
    if i >= CALLBACK_SLOTS {
        return None;
    }
    let base = match ret {
        RetAbi::Void => unsafe { &x64_trampoline::ksn_tramp_void_0 },
        RetAbi::Int => unsafe { &x64_trampoline::ksn_tramp_int_0 },
        RetAbi::Int2 => unsafe { &x64_trampoline::ksn_tramp_int2_0 },
        RetAbi::F64 => unsafe { &x64_trampoline::ksn_tramp_f64_0 },
        RetAbi::F64_2 => unsafe { &x64_trampoline::ksn_tramp_f64_2_0 },
        RetAbi::IntF64 => unsafe { &x64_trampoline::ksn_tramp_int_f64_0 },
        RetAbi::F64Int => unsafe { &x64_trampoline::ksn_tramp_f64_int_0 },
    };
    // 各スタブは固定 16 バイト。スロット i の入口 = スロット 0 のアドレス + i * 16。
    Some(base as *const usize as usize + i * 16)
}

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
pub fn trampoline(i: usize, _ret: RetAbi) -> Option<usize> {
    if i >= CALLBACK_SLOTS {
        return None;
    }
    let base = unsafe { &x64_win_trampoline::ksn_tramp_win_0 };
    // 各スタブは固定 16 バイト。スロット i の入口 = スロット 0 のアドレス + i * 16。
    Some(base as *const usize as usize + i * 16)
}

#[cfg(not(all(any(target_arch = "x86_64", target_arch = "aarch64"), target_os = "linux")))]
#[cfg(not(all(target_arch = "x86_64", target_os = "windows")))]
pub fn trampoline(_i: usize, _ret: RetAbi) -> Option<usize> {
    None
}
