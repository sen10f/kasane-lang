//! const・static の初期化式の評価 (設計_信頼の変換.md 5.5 の 2、stage0/src/const_eval.rs): 検査の後・下ろしの前に、
//! 初期化式を KIR に下ろして kir_exec で評価する。スカラーの const は `Const` 命令になり、上限と拒む形は E4024 で止まる。

#[allow(dead_code, unused_imports)]
mod common;

use common::{run_with_env, text, Tmp};

const MAIN: &str = "\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.V)\n    Ok(())\nend t.main\n";

fn check(name: &str, src: &str, env: &[(&str, &str)]) -> (Option<i32>, String) {
    let t = Tmp::new(name, src);
    let mut e = vec![("KSN_CHECK_CACHE", "0")];
    e.extend_from_slice(env);
    let o = run_with_env(&["check"], &t.0, &e);
    (o.status.code(), format!("{}{}", text(&o.stdout), text(&o.stderr)))
}

/// 整数 (負の i8・u128 の最大・const fn の繰り返し)・浮動小数 (f64・f32)・bool・char の const はスカラーとして評価され、
/// スカラーの static も値を持つ (初期化の関数が定数を書くだけになる)。集成体 (タプル) は評価だけされる (値は使い場所で下ろす)。
#[test]
fn scalar_initializers_are_evaluated_and_aggregates_are_counted() {
    let t = Tmp::new("consteval_scalars", include_str!("data/check_ok/const_xcheck_scalars_ok.ksn"));
    let o = run_with_env(&["check"], &t.0, &[("KSN_CONST_STATS", "1"), ("KSN_CHECK_CACHE", "0")]);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), err);
    assert!(err.contains("CONSTX scalar=9 agg=1 rejected=0 unlowered=0 failed=0"), "{}", err);
}

/// 評価中の panic (ゼロ除算) は E4024。
#[test]
fn a_panic_in_a_const_is_e4024() {
    let src = format!("const t.V: i64 = 1i64 / t.z()\n\nfn t.z() -> i64 const uses [] panics may\n    0i64\nend t.z\n{}", MAIN);
    let (rc, out) = check("consteval_panic", &src, &[]);
    assert_eq!(rc, Some(1), "{}", out);
    assert!(out.contains("E4024") && out.contains("panics"), "{}", out);
}

/// 手数の上限を超えると E4024 (隠しの上限で下げて確かめる)。
#[test]
fn the_step_limit_is_e4024() {
    let src = format!("const t.V: i64 = t.sum(2000i64)\n\nfn t.sum(n: i64) -> i64 const uses [] panics may\n    let mut s = 0i64\n    let mut i = 0i64\n    while i < n {{\n        s = s + i\n        i = i + 1i64\n    }}\n    s\nend t.sum\n{}", MAIN);
    let (rc, out) = check("consteval_steps", &src, &[("KSN_CONST_KIR_STEP_LIMIT", "100")]);
    assert_eq!(rc, Some(1), "{}", out);
    assert!(out.contains("E4024") && out.contains("evaluation steps"), "{}", out);
}

/// スカラーの const は `ksn.const.*` の呼び出しではなく `Const` 命令に下りる (KIR に `ksn.const.` が残らない)。
#[test]
fn a_scalar_const_lowers_to_a_const_instruction() {
    let src = format!("const t.V: i64 = t.f(40i64)\n\nfn t.f(x: i64) -> i64 const uses [] panics may\n    x + 2i64\nend t.f\n{}", MAIN);
    let t = Tmp::new("consteval_inst", &src);
    let o = run_with_env(&["kir", "t.main"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(!out.contains("ksn.const."), "{}", out);
}
