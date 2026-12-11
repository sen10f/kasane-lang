//! VM が下ろせない形は、木走査へ退避せず E9040 で止まること (M-last: 木走査は廃止した)。
//!
//! - `ksn run` は理由を出して失敗し (終了 1)、プログラムは走らせない。`--engine=vm` / `KSN_ENGINE=vm` も同じ。
//! - `ksn test` は下ろせないテストだけを E9040 で失敗にし、ほかのテストは走る。
//! - `--engine=tree` / `KSN_ENGINE=tree` は廃止を告げて誤りにする (終了 2)。`--engine=both` は VM とネイティブの比較 (`--both`) と同じ。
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

const STOPPED: &str = "E9040: this program does not lower to the VM engine";

fn go(name: &str, src: &str, args: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let t = Tmp::new(name, src);
    let o = run_with_env(args, &t.0, env);
    let r = (o.status.code(), text(&o.stdout), text(&o.stderr));
    let _ = fs::remove_dir_all(&t.0);
    r
}

#[test]
fn run_stops_with_e9040_instead_of_falling_back() {
    for (name, args, env) in [("vmfb_run_def", vec!["run"], vec![]), ("vmfb_run_vm", vec!["run", "--engine=vm"], vec![]), ("vmfb_run_env", vec!["run"], vec![("KSN_ENGINE", "vm")])] {
        let (code, out, err) = go(name, &main_calls_spin(), &args, &env);
        assert_eq!(code, Some(1), "out: {}\nerr: {}", out, err);
        assert_eq!(out, "", "退避して走った");
        assert!(err.contains(STOPPED) && err.contains("&mut &mut u32"), "{:?}", err);
        assert!(!err.contains("falling back"), "{:?}", err);
    }
}

#[test]
fn engine_tree_is_removed() {
    for (args, env) in [(vec!["run", "--engine=tree"], vec![]), (vec!["test", "--engine=tree"], vec![]), (vec!["run"], vec![("KSN_ENGINE", "tree")])] {
        let (code, out, err) = go("vmfb_tree", &main_calls_spin(), &args, &env);
        assert_eq!(code, Some(2), "out: {}\nerr: {}", out, err);
        assert_eq!(out, "");
        assert!(err.contains("木走査") && err.contains("廃止"), "{:?}", err);
    }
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
fn test_fails_the_unlowerable_test_only() {
    for args in [vec!["test"], vec!["test", "--engine=vm"]] {
        let (code, out, err) = go("vmfb_test", &two_tests(), &args, &[]);
        assert_eq!(code, Some(1), "out: {}\nerr: {}", out, err);
        assert!(out.contains("test t.plain.test_ok ... ok"), "{}", out);
        assert!(out.contains("test t.spin.test_generic ... FAILED: E9040"), "{}", out);
        assert!(out.contains("1 passed; 1 failed"), "{}", out);
        assert!(!err.contains("falling back"), "{:?}", err);
    }
}

/// G11 の記述子の試験の VM の側 (common の vm_without_descriptor_leak) は、下ろせない入口を受け入れない。
#[cfg(unix)]
#[test]
#[should_panic(expected = "VM")]
fn descriptor_leak_helper_does_not_accept_an_unlowerable_entry() {
    vm_without_descriptor_leak("vmfb_fd", &main_calls_spin(), &[], "ran\n");
}
