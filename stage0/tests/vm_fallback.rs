//! VM から木走査への退避を黙って行わないこと (意味の一本化)。
//!
//! - 既定の `ksn run` / `ksn test` は、VM に下ろせない入口・テストを木走査で走らせるが、そのことを必ず stderr に 1 行出す。
//! - `--engine=vm` / `KSN_ENGINE=vm` は退避しない。理由を出して失敗し、プログラムは走らせない。
//! - `--engine=tree` は VM を試さないので、退避の行を出さない。
//! - `--engine=both` は比べるための形なので、VM が下ろせないテストは木走査だけで走らせて `vm skipped` と数える (従来どおり)。
mod common;
use common::*;
use std::fs;

/// `&mut &mut u32` (参照を指す参照) は KIR の型にない (VM に下ろせない)。木走査では 2u32 を返す。
const SPIN: &str = "fn t.spin() -> u32 uses [] panics never
    let mut a = 1u32
    let mut b = 2u32
    let mut q = &mut a
    let mut r = &mut b
    core.mem.swap(&mut q, &mut r)
    *q
end t.spin
";

/// 入口が `t.spin` を呼ぶ (入口ごと VM に下ろせない)。走ったら `ran` を出す。
fn main_calls_spin() -> String {
    format!(
        "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.check.eq(t.spin(), 2u32)
    std.io.print_line(\"ran\")?
    Ok(())
end t.main

{}",
        SPIN
    )
}

const SKIPPED: &str = "vm engine skipped";
const FALLING_BACK: &str = "falling back to the tree walker";
const NOT_FALLING_BACK: &str = "not falling back";

fn go(name: &str, src: &str, args: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let t = Tmp::new(name, src);
    let o = run_with_env(args, &t.0, env);
    let r = (o.status.code(), text(&o.stdout), text(&o.stderr));
    let _ = fs::remove_dir_all(&t.0);
    r
}

#[test]
fn run_default_falls_back_and_says_so() {
    let (code, out, err) = go("vmfb_run_def", &main_calls_spin(), &["run"], &[]);
    assert_eq!(code, Some(0), "out: {}\nerr: {}", out, err);
    assert_eq!(out, "ran\n", "木走査で走るはず: {}", err);
    assert!(err.contains(SKIPPED) && err.contains(FALLING_BACK), "退避を黙って行った: {:?}", err);
    assert!(err.contains("&mut &mut u32"), "理由が出ていない: {:?}", err);
}

#[test]
fn run_engine_vm_does_not_fall_back() {
    let (code, out, err) = go("vmfb_run_vm", &main_calls_spin(), &["run", "--engine=vm"], &[]);
    assert_eq!(code, Some(1), "out: {}\nerr: {}", out, err);
    assert_eq!(out, "", "--engine=vm なのに木走査で走った");
    assert!(err.contains(SKIPPED) && err.contains(NOT_FALLING_BACK), "{:?}", err);
}

#[test]
fn run_ksn_engine_env_vm_does_not_fall_back() {
    let (code, out, err) = go("vmfb_run_env", &main_calls_spin(), &["run"], &[("KSN_ENGINE", "vm")]);
    assert_eq!(code, Some(1), "out: {}\nerr: {}", out, err);
    assert_eq!(out, "");
    assert!(err.contains(NOT_FALLING_BACK), "{:?}", err);
}

#[test]
fn run_engine_tree_has_no_fallback_line() {
    let (code, out, err) = go("vmfb_run_tree", &main_calls_spin(), &["run", "--engine=tree"], &[]);
    assert_eq!(code, Some(0), "{}", err);
    assert_eq!(out, "ran\n");
    assert!(!err.contains(SKIPPED), "{:?}", err);
}

fn two_tests() -> String {
    format!(
        "fn t.main() -> () uses [] panics never
    core.mem.drop(t.plain(1u8))
end t.main

fn t.plain(n: u8) -> u8 uses [] panics never
    n
end t.plain

{}
test t.plain.test_ok
    core.check.eq(t.plain(1u8), 1u8)
end t.plain.test_ok

test t.spin.test_generic
    core.check.eq(t.spin(), 2u32)
end t.spin.test_generic
",
        SPIN
    )
}

#[test]
fn test_default_falls_back_per_test_and_says_so() {
    let (code, out, err) = go("vmfb_test_def", &two_tests(), &["test"], &[]);
    assert_eq!(code, Some(0), "out: {}\nerr: {}", out, err);
    assert!(out.contains("test t.plain.test_ok ... ok") && out.contains("test t.spin.test_generic ... ok"), "{}", out);
    assert!(err.contains("test t.spin.test_generic: vm engine skipped") && err.contains(FALLING_BACK), "{:?}", err);
    assert!(!err.contains("t.plain.test_ok: vm engine skipped"), "下ろせるテストまで退避した: {:?}", err);
}

#[test]
fn test_engine_vm_fails_the_unlowerable_test_only() {
    let (code, out, err) = go("vmfb_test_vm", &two_tests(), &["test", "--engine=vm"], &[]);
    assert_eq!(code, Some(1), "out: {}\nerr: {}", out, err);
    assert!(out.contains("test t.plain.test_ok ... ok"), "{}", out);
    assert!(out.contains("test t.spin.test_generic ... FAILED: vm engine skipped") && out.contains(NOT_FALLING_BACK), "{}", out);
    assert!(out.contains("1 passed; 1 failed"), "{}", out);
}

#[test]
fn test_engine_both_still_counts_vm_skips() {
    let (code, out, err) = go("vmfb_test_both", &two_tests(), &["test", "--engine=both"], &[]);
    assert_eq!(code, Some(0), "out: {}\nerr: {}", out, err);
    assert!(out.contains("compared tree walker with vm: 1 (vm skipped 1)"), "{}", out);
}

/// G11 の記述子の試験の VM の側 (common の vm_without_descriptor_leak) は、木走査への退避を受け入れない (段 1c の検証の直し)。
/// 受け入れると、VM に下ろせなくなる退行で、試験が木走査の記述子の扱いだけを見て通ってしまう。
#[cfg(unix)]
#[test]
#[should_panic(expected = "VM")]
fn descriptor_leak_helper_does_not_accept_a_tree_walker_fallback() {
    vm_without_descriptor_leak("vmfb_fd", &main_calls_spin(), &[], "ran\n");
}
