//! 複数のテストファイルで使う補助 (`Tmp`・`run`・`text` など)。
//! 本体は `stage0/test_support` (`ksn-test-support`) に外出しし、統合テストごとの重複コンパイルを防ぐ。

#![allow(dead_code, unused_imports)]

pub use ksn_test_support::*;

/// Cargo に `ksn` バイナリのビルド依存を確実に伝えるため `CARGO_BIN_EXE_ksn` を直接参照する。
pub fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

