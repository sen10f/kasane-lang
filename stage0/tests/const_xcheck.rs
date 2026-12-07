//! 段 3 の const の評価の照合 (設計_信頼の変換.md 5.5 の 1、stage0/src/const_xcheck.rs): 検査のときの木走査の評価と、
//! 同じ初期化式を `ksn.const.<名前>` に下ろして kir_exec で評価した値を照らし、食い違えば E9066 で止める。

#[allow(dead_code, unused_imports)]
mod common;

use common::{run_with_env, text, Tmp};

/// 整数 (負の i8・u128 の最大・const fn の繰り返し)・浮動小数 (f64・f32)・bool・char・static の値は一致して通り、
/// 集成体 (タプル) は照らせなかった件数に数える。
#[test]
fn scalar_initializers_agree_and_aggregates_are_counted() {
    let t = Tmp::new("constx_scalars", include_str!("data/check_ok/const_xcheck_scalars_ok.ksnl"));
    let o = run_with_env(&["check"], &t.0, &[("KSN_CONST_STATS", "1"), ("KSN_CHECK_CACHE", "0")]);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), err);
    assert!(err.contains("CONSTX same=9 mismatch=0 agg=1 outside=0 unlowered=0 limit=0"), "{}", err);
}

/// 木走査と KIR で値の違う初期化式 (列挙型の `size_of`: 木走査は 1、KIR は 8) は、切の既定でも E9066 で止まる
/// (`panics never` の関数が検査の評価を信じて実行時に 0 除算で落ちていた G4 の穴を、照合が閉じる)。
#[test]
fn a_value_that_differs_in_kir_stops_with_e9066() {
    let src = "const t.D: usize = 10usize / (8usize - core.mem.size_of::<t.E>())\n\nenum t.E\n    A\n    B(u32)\nend t.E\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.D)\n    Ok(())\nend t.main\n";
    let t = Tmp::new("constx_mismatch", src);
    let o = run_with_env(&["check", "--json"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{}{}", out, text(&o.stderr));
    assert!(out.contains("\"code\": \"E9066\"") && out.contains("t.D") && out.contains("divide by zero"), "{}", out);
}
