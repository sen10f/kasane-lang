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
