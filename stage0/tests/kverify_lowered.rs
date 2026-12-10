//! G8 の下ろしきり (設計_信頼の変換.md 2.7): 下ろせなかった関数が KIR の文面に `unlowered` の印で出て、
//! 検算器 (隠しの計測 `KSN_LOWERED_STATS=1`) が文面だけから数え、根ごとに下ろしきりかを報告する。

mod common;
use common::*;

const MAIN: &str = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";
// 連鎖した `std.io.stdout().flush()` は今の下ろしの対象外 (理由つきで未下ろしになる。意図して残す形)。
const BAD_TEST: &str = "\nfn t.helper() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.stdout().flush()?\n    Ok(())\nend t.helper\n\ntest t.main.test_bad\n    let _ = t.helper()\nend t.main.test_bad\n";
const OK_TEST: &str = "\ntest t.main.test_fine\n    core.check.eq(1u64, 1u64)\nend t.main.test_fine\n";

fn check_stderr(t: &Tmp, var: &str) -> String {
    let o = run_with_env(&["check"], &t.0, &[(var, "1"), ("KSN_CHECK_CACHE", "0")]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stderr)
}

fn lines<'a>(err: &'a str, tag: &str) -> Vec<Vec<&'a str>> {
    err.lines().map(|l| l.split('\t').collect::<Vec<_>>()).filter(|f| f[0] == tag).collect()
}

#[test]
fn an_unlowered_function_is_marked_in_the_kir_text_and_counted() {
    let t = Tmp::new("kvl_bad", &format!("{}{}{}", MAIN, OK_TEST, BAD_TEST));
    // KIR の文面に印が出る (読み戻しの往復は lib の単体 kverify::lowered)。
    let dumped = check_stderr(&t, "KSN_DUMP_KIR");
    assert!(dumped.contains("\nunlowered t.helper "), "{}", dumped);
    // 検算器が数える。
    let err = check_stderr(&t, "KSN_LOWERED_STATS");
    assert!(lines(&err, "LOWERED_MISMATCH").is_empty(), "{}", err);
    assert!(lines(&err, "LOWERED_FN").iter().any(|f| f[1] == "t.helper"), "{}", err);
    let roots = lines(&err, "LOWERED");
    let get = |r: &str| roots.iter().find(|f| f[2] == r).unwrap_or_else(|| panic!("{} の LOWERED の行が無い: {}", r, err))[4];
    assert_eq!(get("t.main"), "ok");
    assert_eq!(get("t.main.test_fine"), "ok");
    assert!(get("t.main.test_bad").contains("unlowered:"), "{}", err);
}

#[test]
fn a_fully_lowered_package_reports_zero() {
    let t = Tmp::new("kvl_ok", &format!("{}{}", MAIN, OK_TEST));
    let err = check_stderr(&t, "KSN_LOWERED_STATS");
    assert!(lines(&err, "LOWERED_FN").is_empty() && lines(&err, "LOWERED_MISMATCH").is_empty(), "{}", err);
    assert!(lines(&err, "LOWERED").iter().all(|f| f[4] == "ok") && !lines(&err, "LOWERED").is_empty(), "{}", err);
    let dumped = check_stderr(&t, "KSN_DUMP_KIR");
    assert!(!dumped.contains("\nunlowered "), "{}", dumped);
}
