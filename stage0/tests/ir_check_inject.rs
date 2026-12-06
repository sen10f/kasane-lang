//! 出した IR の検査 (段 1c の IR、E9042)。違反を混ぜる隠しの `KSN_IR_CHECK_INJECT` は feature `test-hooks` のビルドだけが認める:
//! `cargo test --release --features test-hooks --test ir_check_inject` で回す。違反は処理系の不具合なので、debug でも
//! バンドルへ退避せずに E9042 で止まる。規則ごとの通る形と落ちる形は ir_check.rs の単体の試験にある。
#![cfg(feature = "test-hooks")]

mod common;
use common::*;

#[test]
fn an_ir_rule_violation_is_e9042_even_in_debug() {
    let t = Tmp::new("ir_check_inject", &main_wrap("", "    std.io.print_line(\"hi\")?\n"));
    let o = run_with_env(&["build"], &t.0, &[("KSN_IR_CHECK_INJECT", "1")]);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}{}", text(&o.stdout), err);
    assert!(err.contains("E9042") && err.contains("nsw"), "{}", err);
    assert!(!text(&o.stdout).contains("interpreter bundle"), "E9042 はバンドルへ退避しない: {}", text(&o.stdout));
    // 混ぜなければ同じ入力は通る。
    let o = run(&["build"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert!(text(&o.stdout).contains("native executable:"), "{}", text(&o.stdout));
}

/// `ksn test --both` も、E9042 をバンドルへ退避して通さない (段 1c の検証の直し: 退避して `both: bundle (llvm skipped: E9042 ..)` で
/// 合格になり、IR の検査の網が test --both では働かなかった)。
#[test]
fn an_ir_rule_violation_fails_test_both_instead_of_falling_back() {
    let src = main_wrap("", "    std.io.print_line(\"hi\")?\n") + "\ntest t.main.test_one\n    core.check.eq(1u8, 1u8)\nend t.main.test_one\n";
    let t = Tmp::new("ir_check_inject_both", &src);
    let o = run_with_env(&["test", "--both"], &t.0, &[("KSN_IR_CHECK_INJECT", "1")]);
    let out = text(&o.stdout) + &text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}", out);
    assert!(out.contains("E9042") && !out.contains("both: bundle"), "{}", out);
    // 混ぜなければ通る。
    let o = run(&["test", "--both"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
}
