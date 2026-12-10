//! `ksn build` で下ろせない関数の理由を全件出すこと、`ksn defs` で `.sig` の宣言を出すことを確かめる。

mod common;
use common::*;

#[test]
fn build_shows_all_lower_reasons() {
    // 128 ビット整数を `Option` に入れる形 (`Option<i128>`) は KIR に下ろせない。
    // `t.call` と `t.helper` の 2 つが下ろせず、両方の理由が出ること。
    let src = "fn t.call(x: Option<i128>) -> u32 uses [] panics never\n    match x {\n        Some(_) => 1u32\n        None => 0u32\n    }\nend t.call\n\n\
fn t.helper(x: Option<i128>) -> u32 uses [] panics never\n    match x {\n        Some(_) => 1u32\n        None => 0u32\n    }\nend t.helper\n\n\
fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.eq(t.call(None), 0u32)\n    core.check.eq(t.helper(None), 0u32)\n    std.io.print_line(\"x\")\nend t.main\n";
    let t = Tmp::new("build_reasons", src);
    let b = run(&["build"], &t.0);
    let out = text(&b.stdout) + &text(&b.stderr);
    // バンドルへ退避せず E9040 で止まる。
    assert_eq!(b.status.code(), Some(1), "{}{}", out, text(&b.stderr));
    // 2 つの下ろせない関数の理由が両方出ること。
    assert!(out.contains("t.call を KIR に下ろせない"), "{}", out);
    assert!(out.contains("t.helper を KIR に下ろせない"), "{}", out);
    // 関数ごとにファイルと行が出ること。
    assert!(out.contains("src/t.ksn:"), "{}", out);
    assert!(out.contains("E9040") && !out.contains("interpreter bundle is used"), "{}", out);
    assert!(!t.0.join("target/debug").exists(), "作りかけの target/debug を残さない");
}

#[test]
fn defs_reads_sig_declarations() {
    let sig = "fn t.sig.foo(x: u32) -> u32 pub\nfn t.sig.bar(y: u32) -> u32 pub\n";
    let t = tmp_files("defs_sig", &[("t.sig", sig)]);
    let path_str = t.0.join("src/t.sig").to_string_lossy().to_string();
    let d = run(&["defs", &path_str], &t.0);
    assert_eq!(d.status.code(), Some(0), "{}", text(&d.stderr));
    let out = text(&d.stdout);
    // 宣言を定義と同じ形 (種別・FQN・行) で出すこと。
    assert!(out.contains("fn\tt.sig.foo\t1\t0"), "{}", out);
    assert!(out.contains("fn\tt.sig.bar\t2\t0"), "{}", out);
}

#[test]
fn defs_errors_on_unreadable_file() {
    let t = Tmp::new("defs_unreadable", "fn t.main() -> () uses [] panics never\nend t.main\n");
    let d = run(&["defs", "/nonexistent/nope.sig"], &t.0);
    assert_eq!(d.status.code(), Some(1));
    let err = text(&d.stderr);
    assert!(err.contains("読めない"), "{}", err);
}
