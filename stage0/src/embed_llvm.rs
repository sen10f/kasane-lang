//! プロセス内の LLVM (`embedded-llvm`、設計_KIR.md 12.6): LLVM IR のテキストを最適化して目的ファイルにする。
//! 外部の `clang -x ir` の代わり。X86 / AArch64 / WebAssembly を初期化する。
use llvm_sys::core::*;
use llvm_sys::error::LLVMGetErrorMessage;
use llvm_sys::ir_reader::LLVMParseIRInContext;
use llvm_sys::linker::LLVMLinkModules2;
use llvm_sys::prelude::*;
use llvm_sys::target::*;
use llvm_sys::target_machine::*;
use llvm_sys::transforms::pass_builder::*;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::Once;

static INIT: Once = Once::new();

fn init() {
    INIT.call_once(|| unsafe {
        LLVMInitializeX86TargetInfo();
        LLVMInitializeX86Target();
        LLVMInitializeX86TargetMC();
        LLVMInitializeX86AsmPrinter();
        LLVMInitializeAArch64TargetInfo();
        LLVMInitializeAArch64Target();
        LLVMInitializeAArch64TargetMC();
        LLVMInitializeAArch64AsmPrinter();
        LLVMInitializeWebAssemblyTargetInfo();
        LLVMInitializeWebAssemblyTarget();
        LLVMInitializeWebAssemblyTargetMC();
        LLVMInitializeWebAssemblyAsmPrinter();
    });
}

unsafe fn take_msg(p: *mut c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = CStr::from_ptr(p).to_string_lossy().trim().to_string();
    LLVMDisposeMessage(p);
    s
}

/// `opt` は clang と同じ綴り (`-O0` `-O1` `-O2` `-O3` `-Os` `-Oz`)。`triple` が空なら今の機械。
/// 返すのは `obj` に書いた目的ファイル。
pub fn ir_to_object(ll: &str, opt: &str, triple: &str, obj: &std::path::Path) -> Result<(), String> {
    init();
    unsafe {
        let ctx = LLVMContextCreate();
        let r = ir_to_object_in(ctx, ll, opt, triple, obj);
        LLVMContextDispose(ctx);
        r
    }
}

/// ユーザの IR (`ll`) に実行時の C のビットコード (`rt`：(部品名, ビットコード) の列) を
/// `LLVMLinkModules2` で組み込んでから `opt` のパスパイプラインを走らせ、目的ファイル `obj` に出す。
/// ビットコードは最適化なし (`-O0`) で埋め込まれているので、ここでユーザと同じ最適化レベル (`default<O1>` デバッグ / リリースレベル) に最適化され、
/// ランタイム関数をユーザ関数へクロスモジュールインライン展開できる。
pub fn ir_to_object_with_rt(
    ll: &str,
    rt: &[(&str, &[u8])],
    opt: &str,
    triple: &str,
    obj: &std::path::Path,
) -> Result<(), String> {
    init();
    unsafe {
        let ctx = LLVMContextCreate();
        let buf = LLVMCreateMemoryBufferWithMemoryRangeCopy(ll.as_ptr() as *const c_char, ll.len(), c"ksn.ll".as_ptr());
        let mut module: LLVMModuleRef = std::ptr::null_mut();
        let mut err: *mut c_char = std::ptr::null_mut();
        if LLVMParseIRInContext(ctx, buf, &mut module, &mut err) != 0 {
            return Err(format!("LLVM IR を読めない: {}", take_msg(err)));
        }
        for (name, bc) in rt {
            let rbuf = LLVMCreateMemoryBufferWithMemoryRangeCopy(
                bc.as_ptr() as *const c_char,
                bc.len(),
                CString::new(*name).unwrap().as_ptr(),
            );
            let mut rmodule: LLVMModuleRef = std::ptr::null_mut();
            let rc = llvm_sys::bit_reader::LLVMParseBitcodeInContext2(ctx, rbuf, &mut rmodule);
            LLVMDisposeMemoryBuffer(rbuf);
            if rc != 0 {
                LLVMDisposeModule(module);
                LLVMContextDispose(ctx);
                return Err(format!("実行時のビットコード {name} を読めない"));
            }
            if LLVMLinkModules2(module, rmodule) != 0 {
                LLVMDisposeModule(module);
                LLVMContextDispose(ctx);
                return Err(format!("実行時のビットコード {name} をリンクできない"));
            }
        }
        let r = emit_module(module, opt, triple, obj);
        LLVMContextDispose(ctx);
        r
    }
}

/// ビットコード (build.rs が clang で作って埋め込んだ実行時の C) を目的ファイルにする。`triple` は対象の三つ組 (空なら今の機械)。
pub fn bc_to_object(bc: &[u8], opt: &str, triple: &str, obj: &std::path::Path) -> Result<(), String> {
    init();
    unsafe {
        let ctx = LLVMContextCreate();
        let buf = LLVMCreateMemoryBufferWithMemoryRangeCopy(bc.as_ptr() as *const c_char, bc.len(), c"rt.bc".as_ptr());
        let mut module: LLVMModuleRef = std::ptr::null_mut();
        let rc = llvm_sys::bit_reader::LLVMParseBitcodeInContext2(ctx, buf, &mut module);
        LLVMDisposeMemoryBuffer(buf);
        let r = if rc != 0 { Err("実行時のビットコードを読めない".to_string()) } else {
            let r = emit_module(module, opt, triple, obj);
            LLVMDisposeModule(module);
            r
        };
        LLVMContextDispose(ctx);
        r
    }
}

unsafe fn ir_to_object_in(ctx: LLVMContextRef, ll: &str, opt: &str, triple: &str, obj: &std::path::Path) -> Result<(), String> {
    let buf = LLVMCreateMemoryBufferWithMemoryRangeCopy(ll.as_ptr() as *const c_char, ll.len(), c"ksn.ll".as_ptr());
    let mut module: LLVMModuleRef = std::ptr::null_mut();
    let mut err: *mut c_char = std::ptr::null_mut();
    // 成功すると buf は module が引き取る。
    if LLVMParseIRInContext(ctx, buf, &mut module, &mut err) != 0 {
        return Err(format!("LLVM IR を読めない: {}", take_msg(err)));
    }
    let r = emit_module(module, opt, triple, obj);
    LLVMDisposeModule(module);
    r
}

static FRAMES: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());
static CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 信頼のビルドの証明書 (G12 の (s)) 用: 以降の目的ファイル生成で関数ごとの枠を集めはじめる (前に集めた分は捨てる)。`take_frames` で取り出して止める。
pub fn capture_frames() {
    FRAMES.lock().unwrap().clear();
    CAPTURE.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// `capture_frames` から今までに集めた枠 (整列・重複なし) を返して集めるのを止める。
pub fn take_frames() -> Vec<(String, u64)> {
    CAPTURE.store(false, std::sync::atomic::Ordering::SeqCst);
    let mut v = std::mem::take(&mut *FRAMES.lock().unwrap());
    v.sort();
    v.dedup();
    v
}

/// G12 の (s) の計測: 診断 `stack frame size (N) exceeds limit (0) in function 'f'` から関数ごとの枠の大きさを集める。
extern "C" fn frame_diag(d: llvm_sys::prelude::LLVMDiagnosticInfoRef, _: *mut std::os::raw::c_void) {
    let m = unsafe { take_msg(llvm_sys::core::LLVMGetDiagInfoDescription(d)) };
    let n = m.split("stack frame size (").nth(1).and_then(|r| r.split(')').next()).and_then(|n| n.parse::<u64>().ok());
    let f = m.split("in function '").nth(1).and_then(|r| r.strip_suffix('\''));
    if let (Some(n), Some(f)) = (n, f) {
        FRAMES.lock().unwrap().push((f.to_string(), n));
    }
}

unsafe fn emit_module(module: LLVMModuleRef, opt: &str, triple: &str, obj: &std::path::Path) -> Result<(), String> {
    (|| {
        let triple_c = if triple.is_empty() {
            let t = LLVMGetDefaultTargetTriple();
            let s = CStr::from_ptr(t).to_owned();
            LLVMDisposeMessage(t);
            s
        } else {
            CString::new(triple).map_err(|e| e.to_string())?
        };
        let mut target: LLVMTargetRef = std::ptr::null_mut();
        let mut err: *mut c_char = std::ptr::null_mut();
        if LLVMGetTargetFromTriple(triple_c.as_ptr(), &mut target, &mut err) != 0 {
            return Err(format!("LLVM の対象 {:?} を使えない: {}", triple_c, take_msg(err)));
        }
        let t = triple_c.to_string_lossy();
        // clang の既定の CPU (x86-64 は `x86-64`、ほかは generic) と、PIC (clang の Linux の PIE の既定)。
        let cpu: &CStr = if t.starts_with("x86_64") { c"x86-64" } else { c"generic" };
        let (level, pipeline) = match opt {
            "-O0" => (LLVMCodeGenOptLevel::LLVMCodeGenLevelNone, "default<O0>"),
            "-O2" => (LLVMCodeGenOptLevel::LLVMCodeGenLevelDefault, "default<O2>"),
            "-O3" => (LLVMCodeGenOptLevel::LLVMCodeGenLevelAggressive, "default<O3>"),
            "-Os" => (LLVMCodeGenOptLevel::LLVMCodeGenLevelDefault, "default<Os>"),
            "-Oz" => (LLVMCodeGenOptLevel::LLVMCodeGenLevelDefault, "default<Oz>"),
            _ => (LLVMCodeGenOptLevel::LLVMCodeGenLevelDefault, "default<O1>"),
        };
        let reloc = if t.starts_with("wasm") || t.contains("windows") { LLVMRelocMode::LLVMRelocDefault } else { LLVMRelocMode::LLVMRelocPIC };
        let tm = LLVMCreateTargetMachine(target, triple_c.as_ptr(), cpu.as_ptr(), c"".as_ptr(), level, reloc, LLVMCodeModel::LLVMCodeModelDefault);
        if tm.is_null() {
            return Err("LLVM の TargetMachine を作れない".to_string());
        }
        let r = (|| {
            LLVMSetTarget(module, triple_c.as_ptr());
            let dl = LLVMCreateTargetDataLayout(tm);
            let dls = LLVMCopyStringRepOfTargetData(dl);
            LLVMSetDataLayout(module, dls);
            LLVMDisposeMessage(dls);
            LLVMDisposeTargetData(dl);
            let po = LLVMCreatePassBuilderOptions();
            let pl = CString::new(pipeline).unwrap();
            let e = LLVMRunPasses(module, pl.as_ptr(), tm, po);
            LLVMDisposePassBuilderOptions(po);
            if !e.is_null() {
                let m = LLVMGetErrorMessage(e);
                let s = CStr::from_ptr(m).to_string_lossy().to_string();
                llvm_sys::error::LLVMDisposeErrorMessage(m);
                return Err(format!("LLVM の最適化が失敗した: {}", s));
            }
            // 隠しの計測 `KSN_FRAME_SIZES_OUT=<ファイル>`: 関数ごとの枠の大きさ (`名前\t バイト`) を追記する (kir_term の STACK が読む)。
            let capture = CAPTURE.load(std::sync::atomic::Ordering::SeqCst);
            let frames_out = std::env::var_os("KSN_FRAME_SIZES_OUT");
            let n0 = FRAMES.lock().unwrap().len();
            if frames_out.is_some() || capture {
                let ctx = LLVMGetModuleContext(module);
                let a = LLVMCreateStringAttribute(ctx, c"warn-stack-size".as_ptr(), 15, c"0".as_ptr(), 1);
                let mut f = LLVMGetFirstFunction(module);
                while !f.is_null() {
                    if LLVMCountBasicBlocks(f) > 0 {
                        LLVMAddAttributeAtIndex(f, llvm_sys::LLVMAttributeFunctionIndex, a);
                    }
                    f = LLVMGetNextFunction(f);
                }
                LLVMContextSetDiagnosticHandler(ctx, Some(frame_diag), std::ptr::null_mut());
            }
            let path = CString::new(obj.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
            let mut err: *mut c_char = std::ptr::null_mut();
            if LLVMTargetMachineEmitToFile(tm, module, path.as_ptr() as *mut c_char, LLVMCodeGenFileType::LLVMObjectFile, &mut err) != 0 {
                return Err(format!("LLVM の目的ファイル生成が失敗した: {}", take_msg(err)));
            }
            if let Some(p) = frames_out {
                use std::io::Write;
                let mut fh = std::fs::OpenOptions::new().create(true).append(true).open(p).map_err(|e| e.to_string())?;
                let mut all = FRAMES.lock().unwrap();
                // 集めている最中 (`capture_frames`) は消さずに、この目的ファイルの分だけ書く。
                let from = if capture { n0.min(all.len()) } else { 0 };
                for (n, b) in &all[from..] {
                    writeln!(fh, "{}\t{}", n, b).map_err(|e| e.to_string())?;
                }
                if !capture {
                    all.clear();
                }
            }
            Ok(())
        })();
        LLVMDisposeTargetMachine(tm);
        r
    })()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 埋め込んだ実行時の C のビットコードを文字の IR にする。
    fn bc_text(bc: &[u8]) -> String {
        unsafe {
            let ctx = LLVMContextCreate();
            let buf = LLVMCreateMemoryBufferWithMemoryRangeCopy(bc.as_ptr() as *const c_char, bc.len(), c"rt.bc".as_ptr());
            let mut module: LLVMModuleRef = std::ptr::null_mut();
            assert_eq!(llvm_sys::bit_reader::LLVMParseBitcodeInContext2(ctx, buf, &mut module), 0);
            LLVMDisposeMemoryBuffer(buf);
            let s = take_msg(LLVMPrintModuleToString(module));
            LLVMDisposeModule(module);
            LLVMContextDispose(ctx);
            s
        }
    }

    /// 段 1c の CF: 実行時の C は -fwrapv と -fno-delete-null-pointer-checks で作る。符号つきの溢れの nsw が無く、
    /// すべての define が null_pointer_is_valid を持つ。
    #[test]
    fn runtime_bitcode_has_no_nsw_and_keeps_null_checks() {
        let mut seen = 0;
        for piece in ["kir_rt", "sysrt"] {
            let Some(bc) = crate::assets::rt_bc("x86_64-linux-gnu", piece) else { continue };
            seen += 1;
            let ir = bc_text(bc);
            assert!(!ir.contains(" nsw "), "{}: nsw が残っている", piece);
            let groups: Vec<&str> = ir.lines().filter(|l| l.starts_with("attributes #")).collect();
            let mut defines = 0;
            for l in ir.lines().filter(|l| l.starts_with("define ")) {
                defines += 1;
                let g = l.rsplit(" #").next().and_then(|t| t.split_whitespace().next()).expect("属性の組");
                let grp = groups.iter().find(|x| x.starts_with(&format!("attributes #{} ", g))).expect("属性の組の定義");
                assert!(grp.contains("null_pointer_is_valid"), "{}: {} に null_pointer_is_valid が無い", piece, l);
            }
            assert!(defines > 0, "{}: define が無い", piece);
        }
        assert!(seen > 0, "x86_64-linux-gnu の実行時のビットコードが埋め込まれていない");
    }
}
