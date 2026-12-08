//! 組み込みの lld (L3、feature `embedded-llvm`)。ELF (x86_64 / aarch64 の linux-gnu) と wasm のリンクを、外部の `ld` / `wasm-ld` なしで行う。
//! 実行時に ホスト (aarch64 は sysroot) から crt と libgcc を探し、`clang -###` が ld に渡すのと同じ引数を組む。
//! `KSN_LINKER=external` なら使わない (呼び出し側が従来の clang / wasm-ld の経路へ戻す)。

use std::path::{Path, PathBuf};

/// リンクに組み込みの lld を使うか。feature が無い、または `KSN_LINKER=external` なら `false`。
pub fn enabled() -> bool {
    cfg!(feature = "embedded-llvm") && crate::toolchain::tool_env("KSN_LINKER").map_or(true, |v| v != "external")
}

#[cfg(feature = "embedded-llvm")]
extern "C" {
    fn ksn_lld_link(flavor: i32, argc: i32, argv: *const *const std::os::raw::c_char, out: *mut *mut std::os::raw::c_char, err: *mut *mut std::os::raw::c_char) -> i32;
    fn free(p: *mut std::os::raw::c_void);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flavor {
    Elf,
    Wasm,
    /// COFF (MinGW-w64 の `x86_64-windows-gnu`)。
    MinGw,
    /// Mach-O (macOS の `aarch64-apple-darwin` / `x86_64-apple-darwin`、`ld64.lld`)。
    MachO,
}

/// lld を同じプロセスで走らせる。`args` に `ld.lld` / `wasm-ld` の名前 (argv[0]) は含めない。失敗なら lld の標準エラーを返す。
/// lld はプロセスの大域状態を使うので、同時に 1 本だけ (内部で排他する)。
#[cfg(feature = "embedded-llvm")]
pub fn lld_link(flavor: Flavor, args: &[String]) -> Result<(), String> {
    use std::ffi::CString;
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let name = match flavor {
        Flavor::Wasm => "wasm-ld",
        Flavor::MinGw => "ld.lld",
        Flavor::Elf => "ld.lld",
        Flavor::MachO => "ld64.lld",
    };
    let mut cs = vec![CString::new(name).unwrap()];
    for a in args {
        cs.push(CString::new(a.as_str()).map_err(|_| format!("リンクの引数に NUL がある: {:?}", a))?);
    }
    let ptrs: Vec<*const std::os::raw::c_char> = cs.iter().map(|c| c.as_ptr()).collect();
    let (mut o, mut e) = (std::ptr::null_mut(), std::ptr::null_mut());
    let rc = unsafe { ksn_lld_link(match flavor { Flavor::Elf => 0, Flavor::Wasm => 1, Flavor::MinGw => 2, Flavor::MachO => 3 }, ptrs.len() as i32, ptrs.as_ptr(), &mut o, &mut e) };
    let take = |p: *mut std::os::raw::c_char| -> String {
        if p.is_null() {
            return String::new();
        }
        let s = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { free(p as *mut _) };
        s
    };
    let (so, se) = (take(o), take(e));
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("{} が失敗した (終了コード {}): {}{}", name, rc, so.trim(), se.trim()))
    }
}

#[cfg(not(feature = "embedded-llvm"))]
pub fn lld_link(_flavor: Flavor, _args: &[String]) -> Result<(), String> {
    Err("組み込みの lld は feature `embedded-llvm` でビルドしたときだけ使える".into())
}

fn first_existing(dirs: &[PathBuf], file: &str) -> Option<PathBuf> {
    dirs.iter().map(|d| d.join(file)).find(|p| p.exists())
}

/// `<base>/<版>` のうち版が最も新しく `file` を持つもの。
fn newest_gcc_dir(base: &Path, file: &str) -> Option<PathBuf> {
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for e in std::fs::read_dir(base).ok()?.flatten() {
        let p = e.path();
        let ver: Option<Vec<u32>> = e.file_name().to_string_lossy().split('.').map(|x| x.parse().ok()).collect();
        if let Some(v) = ver.filter(|_| p.join(file).exists()) {
            if best.as_ref().is_none_or(|(b, _)| v > *b) {
                best = Some((v, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// (emulation, dynamic linker, Debian の三つ組, gcc の置き場, ホストか)。
fn elf_params(name: &str, root: Option<&str>) -> Result<(&'static str, &'static str, &'static str, &'static str, bool), String> {
    Ok(match name {
        "x86_64-linux-gnu" => ("elf_x86_64", "/lib64/ld-linux-x86-64.so.2", "x86_64-linux-gnu", "/usr/lib/gcc/x86_64-linux-gnu", root.is_none()),
        "aarch64-linux-gnu" => ("aarch64linux", "/lib/ld-linux-aarch64.so.1", "aarch64-linux-gnu", if root.is_none() { "/usr/lib/gcc/aarch64-linux-gnu" } else { "/usr/lib/gcc-cross/aarch64-linux-gnu" }, root.is_none()),
        _ => return Err(format!("組み込みの lld は {} を知らない", name)),
    })
}

/// ELF のリンクが読む sysroot の場所 (crt と libgcc の版の置き場)。
struct ElfFiles {
    libdirs: Vec<PathBuf>,
    gcc: PathBuf,
    crt1: PathBuf,
    crti: PathBuf,
    crtn: PathBuf,
}

fn elf_files(name: &str, root: Option<&str>) -> Result<ElfFiles, String> {
    let (_, _, deb, gccbase, host) = elf_params(name, root)?;
    let (libdirs, hint): (Vec<PathBuf>, &str) = if host {
        ([format!("/usr/lib/{}", deb), format!("/lib/{}", deb), "/usr/lib64".into(), "/usr/lib".into()].iter().map(PathBuf::from).collect(), "libc6-dev")
    } else {
        let r = PathBuf::from(root.unwrap_or("/usr/aarch64-linux-gnu"));
        (vec![r.join("lib"), PathBuf::from(format!("/usr/lib/{}", deb))], "libc6-dev-arm64-cross")
    };
    let need = |f: &str, dirs: &[PathBuf], hint: &str| first_existing(dirs, f).ok_or_else(|| format!("{} が見つからない ({}): {} を入れる", f, dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", "), hint));
    let crt1 = need("Scrt1.o", &libdirs, hint)?;
    let crti = need("crti.o", &libdirs, hint)?;
    let crtn = need("crtn.o", &libdirs, hint)?;
    // Arch は `x86_64-pc-linux-gnu`、Fedora 系は `x86_64-redhat-linux` に gcc の crt・libgcc を置く。
    let alt: &[&str] = if root.is_none() && name == "x86_64-linux-gnu" { &["/usr/lib/gcc/x86_64-pc-linux-gnu", "/usr/lib/gcc/x86_64-redhat-linux"] } else { &[] };
    let gcc = std::iter::once(gccbase).chain(alt.iter().copied()).find_map(|b| newest_gcc_dir(Path::new(b), "crtbeginS.o")).ok_or_else(|| format!("{}/<版>/crtbeginS.o が見つからない: {} を入れる", gccbase, if host { "gcc (libgcc-*-dev)" } else { "gcc-aarch64-linux-gnu" }))?;
    Ok(ElfFiles { libdirs, gcc, crt1, crti, crtn })
}

/// ELF の実行ファイルをつなぐ lld の引数。`objs` は目的ファイル、`name` は `x86_64-linux-gnu` / `aarch64-linux-gnu`、`root` はクロスのときの sysroot。
/// PIE と動的リンクの glibc (実行時の `dlopen` を保つ)。crt・libgcc が見つからなければ、入れるべき package を示して失敗する。
/// `nat` は `[native]` の追加のリンクの引数 (`-L`・静的アーカイブ・`-l`、3.8)。目的ファイルの後ろに置く (アーカイブは参照する側より後ろが必要)。
pub fn elf_args(name: &str, root: Option<&str>, objs: &[PathBuf], exe: &Path, nat: &[String]) -> Result<Vec<String>, String> {
    let (emul, dynld, _, _, _) = elf_params(name, root)?;
    let ElfFiles { libdirs, gcc, crt1, crti, crtn } = elf_files(name, root)?;
    let mut a: Vec<String> = ["-z", "relro", "--hash-style=gnu", "--build-id", "--eh-frame-hdr", "-m", emul, "-pie", "-dynamic-linker", dynld].iter().map(|s| s.to_string()).collect();
    a.push("-o".into());
    a.push(exe.display().to_string());
    a.push(crt1.display().to_string());
    a.push(crti.display().to_string());
    a.push(gcc.join("crtbeginS.o").display().to_string());
    for d in libdirs.iter().chain([&gcc]) {
        if d.exists() {
            a.push(format!("-L{}", d.display()));
        }
    }
    for o in objs {
        a.push(o.display().to_string());
    }
    // `[native] dynamic` のうち実行ファイルが直接参照しないもの (`link "<名前>:記号"` で実行時に引くだけのもの、T7) は
    // DT_NEEDED に載せない (載せると実行時に OS のローダーが search の外で探して起動できない)。
    a.push("--as-needed".into());
    a.extend(nat.iter().cloned());
    a.push("--no-as-needed".into());
    for s in ["-lm", "-lgcc", "--as-needed", "-lgcc_s", "--no-as-needed", "-lpthread", "-lc", "-lgcc", "--as-needed", "-lgcc_s", "--no-as-needed"] {
        a.push(s.into());
    }
    a.push(gcc.join("crtendS.o").display().to_string());
    a.push(crtn.display().to_string());
    Ok(a)
}

/// `13-posix` のような名前のうち版が最も新しく crtbegin.o を持つ mingw-w64 の gcc の置き場。
fn mingw_gcc_dir() -> Option<PathBuf> {
    let gccbase = Path::new("/usr/lib/gcc/x86_64-w64-mingw32");
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for e in std::fs::read_dir(gccbase).ok().into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let Some(v) = n.strip_suffix("-posix") else { continue };
        let ver: Option<Vec<u32>> = v.split('.').map(|x| x.parse().ok()).collect();
        if let Some(ver) = ver.filter(|_| e.path().join("crtbegin.o").exists()) {
            if best.as_ref().is_none_or(|(b, _)| ver > *b) {
                best = Some((ver, e.path()));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Windows (MinGW-w64) の実行ファイルをつなぐ lld の引数。`root` は mingw-w64 の sysroot (crt・import ライブラリ。既定 /usr/x86_64-w64-mingw32)。
/// libgcc 等は `/usr/lib/gcc/x86_64-w64-mingw32/<版>-posix` (winpthreads を使う posix の構成) から探す。無ければ入れるべき package を示して失敗する。
pub fn mingw_args(root: Option<&str>, objs: &[PathBuf], exe: &Path, nat: &[String]) -> Result<Vec<String>, String> {
    let r = PathBuf::from(root.unwrap_or("/usr/x86_64-w64-mingw32"));
    let libdir = r.join("lib");
    let hint = "mingw-w64 (gcc-mingw-w64-x86-64-posix と mingw-w64-x86-64-dev) を入れる";
    let crt2 = libdir.join("crt2.o");
    if !crt2.exists() {
        return Err(format!("{} が見つからない: {}", crt2.display(), hint));
    }
    let gccbase = Path::new("/usr/lib/gcc/x86_64-w64-mingw32");
    let gcc = mingw_gcc_dir().ok_or_else(|| format!("{}/<版>-posix/crtbegin.o が見つからない: {}", gccbase.display(), hint))?;
    let mut a: Vec<String> = ["-m", "i386pep", "--enable-auto-image-base"].iter().map(|s| s.to_string()).collect();
    a.push("-o".into());
    a.push(exe.display().to_string());
    a.push(crt2.display().to_string());
    a.push(gcc.join("crtbegin.o").display().to_string());
    a.push(format!("-L{}", libdir.display()));
    a.push(format!("-L{}", gcc.display()));
    for o in objs {
        a.push(o.display().to_string());
    }
    a.extend(nat.iter().cloned());
    // winpthreads は静的に取り込む (実行ファイルが libwinpthread-1.dll に依存しない)。
    let pth = libdir.join("libwinpthread.a");
    if !pth.exists() {
        return Err(format!("{} が見つからない: {}", pth.display(), hint));
    }
    for s in ["-lmingw32", "-lgcc", "-lgcc_eh", "@PTHREAD@", "-lmoldname", "-lmingwex", "-lmsvcrt", "-lws2_32", "-ladvapi32", "-lshell32", "-luser32", "-lkernel32", "-lmingw32", "-lgcc", "-lgcc_eh", "@PTHREAD@", "-lmoldname", "-lmingwex", "-lmsvcrt"] {
        a.push(if s == "@PTHREAD@" { pth.display().to_string() } else { s.into() });
    }
    a.push(gcc.join("crtend.o").display().to_string());
    Ok(a)
}

/// macOS (Mach-O) の実行ファイルをつなぐ ld64.lld の引数。`root` は macOS SDK のパス (`KSN_SYSROOT`。
/// SDK が無ければ失敗し、`KSN_SYSROOT` を名指しして設定を促す。`.tbd` スタブで libSystem を参照する。
pub fn darwin_args(name: &str, root: Option<&str>, objs: &[PathBuf], exe: &Path, nat: &[String]) -> Result<Vec<String>, String> {
    let (arch, sdk) = match name {
        "aarch64-apple-darwin" => ("arm64", root.ok_or("KSN_SYSROOT が空")?),
        "x86_64-apple-darwin" => ("x86_64", root.ok_or("KSN_SYSROOT が空")?),
        _ => return Err(format!("組み込みの lld は {} を知らない", name)),
    };
    let sdk_path = PathBuf::from(sdk);
    let lib_dir = sdk_path.join("usr").join("lib");
    if !lib_dir.is_dir() {
        return Err(format!(
            "macOS SDK の usr/lib が見つからない ({}): KSN_SYSROOT に macOS SDK を指定する",
            sdk_path.display()
        ));
    }
    for f in ["crt1.o", "crti.o", "crtn.o"] {
        let p = lib_dir.join(f);
        if !p.exists() {
            return Err(format!(
                "{} が見つからない ({}): macOS SDK (KSN_SYSROOT) に含まれているか確認する",
                p.display(),
                sdk_path.display()
            ));
        }
    }
    let mut a: Vec<String> = vec![
        "-arch".into(),
        arch.into(),
        "-platform_version".into(),
        "macos".into(),
        "14.0".into(),
        "14.0".into(),
        "-syslibroot".into(),
        sdk.into(),
    ];
    a.push("-o".into());
    a.push(exe.display().to_string());
    a.push(lib_dir.join("crt1.o").display().to_string());
    a.push(lib_dir.join("crti.o").display().to_string());
    a.push(format!("-L{}", lib_dir.display()));
    for o in objs {
        a.push(o.display().to_string());
    }
    a.extend(nat.iter().cloned());
    a.push("-lSystem".into());
    a.push(lib_dir.join("crtn.o").display().to_string());
    Ok(a)
}

/// sysroot の識別子 (G10、信頼の変換 2.9 の (b))。リンクが読む crt・libgcc・libc の中身を順に hash し、まとめた hash を
/// `sha256:<hex>` で返す (絶対パスは入れない。同じ中身なら置き場が違っても同じ値)。信頼のビルドが対象にする ELF と MinGW だけ。
/// 読めない・見つからないときと、sysroot を持たない対象 (wasm・macOS) は `unpinned:<理由>`: 証明書にそのまま載り、再現は保証しない。
pub fn sysroot_id(target: Option<crate::kir_llvm::Target>) -> String {
    use sha2::{Digest, Sha256};
    let cross = target.is_some();
    let Some(t) = target.or_else(crate::kir_llvm::host_target) else { return "unpinned:no-target".into() };
    let mut files: Vec<(String, PathBuf)> = vec![];
    if crate::kir_llvm::is_windows(Some(t)) {
        let r = PathBuf::from(if t.sysroot.is_empty() { "/usr/x86_64-w64-mingw32" } else { t.sysroot });
        let Some(gcc) = mingw_gcc_dir() else { return "unpinned:mingw-gcc-missing".into() };
        for f in ["crt2.o", "libmingw32.a", "libmingwex.a", "libmsvcrt.a", "libwinpthread.a"] {
            files.push((f.into(), r.join("lib").join(f)));
        }
        for f in ["crtbegin.o", "crtend.o", "libgcc.a", "libgcc_eh.a"] {
            files.push((f.into(), gcc.join(f)));
        }
    } else if crate::kir_llvm::is_wasm(Some(t)) || crate::kir_llvm::is_macos(Some(t)) {
        return format!("unpinned:{}", t.name);
    } else {
        let root = (cross && !t.sysroot.is_empty()).then_some(t.sysroot);
        let Ok(ElfFiles { libdirs, gcc, crt1, crti, crtn }) = elf_files(t.name, root) else { return "unpinned:crt-missing".into() };
        files.extend([("Scrt1.o", crt1), ("crti.o", crti), ("crtn.o", crtn)].map(|(n, p)| (n.to_string(), p)));
        for f in ["crtbeginS.o", "crtendS.o", "libgcc.a", "libgcc_s.so", "libgcc_s.so.1"] {
            files.push((f.into(), gcc.join(f)));
        }
        // 無いファイルがあってもよい (配布物ごとに libc の分け方が違う)。有無は hash に入る。
        for f in ["libc.so", "libc.so.6", "libc_nonshared.a", "libm.so", "libm.so.6", "libpthread.a"] {
            if let Some(p) = first_existing(&libdirs, f) {
                files.push((f.into(), p));
            }
        }
    }
    let mut h = Sha256::new();
    h.update(format!("ksn-sysroot-v1\n{}\n", t.name));
    for (n, p) in files {
        // 無い部品は印だけを入れる (必須の部品が無ければ、リンクがそれを名指しして失敗する)。
        let d = match std::fs::read(&p) {
            Ok(b) => crate::parser::hex(&Sha256::digest(b)),
            Err(_) => "-".into(),
        };
        h.update(format!("{} {}\n", n, d));
    }
    format!("sha256:{}", crate::parser::hex(&h.finalize()))
}
