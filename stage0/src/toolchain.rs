//! 外の道具を使う旗 `--untrusted-toolchain` (段 1c の U1、設計_信頼の変換.md 4.1)。
//!
//! ネイティブ生成の道具を差し替える環境変数 (`TOOL_ENV`) は、旗があるときだけ読む。旗なしで設定されていれば、
//! `ksn build`・`ksn kir --native/--llvm`・`ksn test --both` は E9044 で止まる (承認 Q6: 黙って無視すると
//! sanitizer の試験などが素通りで通るため)。旗ありの成果物は信頼しない (`.ksn-trust` の `untrusted-toolchain`)。
//! リリースのビルドは、旗なしなら組み込みの LLVM・lld・実行時のビットコードだけを使い、外の clang へ退避しない。
use std::sync::atomic::{AtomicBool, Ordering};

static UNTRUSTED: AtomicBool = AtomicBool::new(false);
static STRICT: AtomicBool = AtomicBool::new(false);

/// 旗の名前。
pub const FLAG: &str = "--untrusted-toolchain";

/// 旗の下でだけ読む、外の道具の環境変数。
pub const TOOL_ENV: &[&str] = &["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN"];

pub fn set_untrusted(on: bool) {
    UNTRUSTED.store(on, Ordering::Relaxed);
}

pub fn untrusted() -> bool {
    UNTRUSTED.load(Ordering::Relaxed)
}

/// 外の道具の環境変数を読む。旗なしなら読まない (`None`)。
pub fn tool_env(name: &str) -> Option<String> {
    debug_assert!(TOOL_ENV.contains(&name), "{} は TOOL_ENV に無い", name);
    if untrusted() { std::env::var(name).ok() } else { None }
}

/// 旗なしで設定されている外の道具の環境変数があれば、E9044 の 1 行を返す。
pub fn unflagged_env_error() -> Option<String> {
    if untrusted() {
        return None;
    }
    let n = TOOL_ENV.iter().find(|n| std::env::var_os(n).is_some_and(|v| !v.is_empty()))?;
    Some(format!(
        "ksn: E9044: the environment variable `{}` replaces part of the native toolchain; pass `{}` to use it (the output is then marked untrusted), or unset it",
        n, FLAG
    ))
}

/// リリースのビルドで旗なしのとき、外の clang への退避を禁じる (`set_strict(release && !untrusted)`)。
pub fn set_strict(on: bool) {
    STRICT.store(on, Ordering::Relaxed);
}

/// 外の clang を使ってよいか。だめなら理由を返す (`what` は使おうとした部品)。
pub fn external_allowed(what: &str) -> Result<(), String> {
    if STRICT.load(Ordering::Relaxed) {
        return Err(format!(
            "{} needs the system clang because the embedded LLVM/lld/runtime bitcode is not available in this ksn; a release build uses only the embedded toolchain unless `{}` is given",
            what, FLAG
        ));
    }
    Ok(())
}
