//! `ksn test --both`: 下ろせない (VM でもネイティブでも下ろせない形の) テストは、退避せず E9040 で失敗にする (旧 `--native-required` と同じ厳しさ)。VM の段で先に止まる。
//! あわせて、E9040 の本文が内部の言い方 (段階 1・型表) でなく利用者の言葉で、構文名と回避策を出すことを確かめる。

#![allow(dead_code, unused_imports)]

mod common;

use common::{run, text, Tmp};

/// 下ろせるテスト (整数の演算) と、連鎖した `std.io.stdout().flush()` を含むため下ろせないテスト。
/// `ksn fmt` の出力と同じ形で書く (E0020 にならないように)。
const MIXED: &str = "fn t.add(a: i32, b: i32) -> i32 uses [] panics never\n    (core.num.Wrapping.new(a) + core.num.Wrapping.new(b)).get()\nend t.add\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    let _ = t.add(1i32, 2i32)\n    Ok(())\nend t.main\n\nfn t.nap() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.stdout().flush()?\n    Ok(())\nend t.nap\n\ntest t.add.test_add\n    core.check.eq(t.add(1i32, 2i32), 3i32)\nend t.add.test_add\n\ntest t.nap.test_nap\n    let _ = t.nap()\nend t.nap.test_nap\n";

/// 入口 (`main`) が下ろせない関数を呼ぶ。`ksn build --release` は E9040 で止まる。
const ENTRY_NAP: &str = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    t.nap()?
    Ok(())
end t.main

fn t.nap() -> Result<(), std.io.Error> uses [io.console.out] panics never
    std.io.stdout().flush()?
    Ok(())
end t.nap
";

#[test]
fn a_test_whose_native_build_cannot_be_made_fails_with_e9040() {
    let t = Tmp::new_raw("test_both_strict", MIXED);
    let o = run(&["test", "--both", "t.nap"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "下ろせないテストは失敗: {}", out);
    assert!(out.contains("test t.nap.test_nap ... FAILED: E9040: this program does not lower to the VM engine, so it cannot run:"), "{}", out);
    assert!(out.contains("t.nap.test_nap") && out.contains("flush"), "理由に関数と構文が出る: {}", out);
    assert!(out.contains("bind the stdout handle first"), "回避策が出る: {}", out);
    assert!(out.contains("1 failed"), "{}", out);
    assert!(!out.contains("both: bundle"), "退避して走らせない: {}", out);
}

#[test]
fn tests_that_build_natively_still_pass() {
    let t = Tmp::new_raw("test_both_strict_ok", MIXED);
    let o = run(&["test", "--both", "t.add"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "下ろせるテストは通る: {}", out);
    assert!(out.contains("test t.add.test_add ... ok"), "{}", out);
}

#[test]
fn native_required_was_removed() {
    let t = Tmp::new_raw("test_both_strict_needs", MIXED);
    let o = run(&["test", "--both", "--native-required"], &t.0);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{}", err);
    assert!(err.contains("E9040") && err.contains("--native-required") && err.contains("was removed"), "{}", err);
}

#[test]
fn e9040_names_the_construct_in_user_terms_with_the_workaround() {
    let t = Tmp::new_raw("e9040_user_terms", ENTRY_NAP);
    let o = run(&["build", "--release"], &t.0);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}", err);
    assert!(err.contains("E9040"), "{}", err);
    assert!(err.contains("t.nap を KIR に下ろせない"), "関数名が出る: {}", err);
    assert!(err.contains("is not supported by native code yet"), "{}", err);
    assert!(err.contains("bind the stdout handle first"), "回避策が出る: {}", err);
    for internal in ["段階 1", "型表"] {
        assert!(!err.contains(internal), "内部の言い方 `{}` が出ている: {}", internal, err);
    }
}
