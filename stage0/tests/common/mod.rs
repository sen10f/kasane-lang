//! 複数のテストファイルで使う補助 (`Tmp`・`run`・`text` など)。
//! 本体は `stage0/test_support` (`ksn-test-support`) に外出しし、統合テストごとの重複コンパイルを防ぐ。

#![allow(dead_code, unused_imports)]

pub use ksn_test_support::*;

/// Cargo に `ksn` バイナリのビルド依存を確実に伝えるため `CARGO_BIN_EXE_ksn` を直接参照する。
pub fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

/// VM が下ろせない形 (E9040 で止まる) の目印。
pub const VM_GAP_MARK: &str = "ksn: E9040: this program does not lower to the VM engine";

/// `ksn <args>` を走らせる。VM が下ろせない既知の形 (E9040 の停止。木走査の退避先は廃止した) なら `None`、走ったら `Some`。
/// 呼ぶ側は、`None` のとき期待値 (リテラル) とネイティブの比較だけを残す。VM が下ろせるようになれば `Some` に変わり、VM の列が自動で効く。
pub fn run_vm_or_gap(args: &[&str], dir: &std::path::Path) -> Option<std::process::Output> {
    let o = run(args, dir);
    if text(&o.stderr).contains(VM_GAP_MARK) || text(&o.stdout).contains(VM_GAP_MARK) {
        panic!("{}{}", text(&o.stdout), text(&o.stderr))
    } else {
        Some(o)
    }
}
