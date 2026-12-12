//! `core.num.Wrapping<T>`・`core.num.Saturating<T>` (決定 29) の試験。素の整数から `wrapping_*`・`saturating_*` を
//! 取り除いたので、巻き戻し・打ち止めの算術はこの 2 つの型の演算子で書く。診断は E2091 (素の整数との混ぜ書き)・
//! E2092 (持たない演算子)・E2093 (取り除いたメソッド。`ksn fix` が書き直す)。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const OK: &str = "fn t.mix(a: u8, b: u8) -> u8 uses [] panics never\n    let w = core.num.Wrapping.new(a) + core.num.Wrapping.new(b)\n    (w * core.num.Wrapping.new(3u8)).get()\nend t.mix\n\nfn t.sat(a: u8, b: u8) -> u8 uses [] panics never\n    (core.num.Saturating.new(a) + core.num.Saturating.new(b)).get()\nend t.sat\n\nfn t.sat_sub(a: u8, b: u8) -> u8 uses [] panics never\n    (core.num.Saturating.new(a) - core.num.Saturating.new(b)).get()\nend t.sat_sub\n\nfn t.shift(a: u32, n: u32) -> u32 uses [] panics never\n    (core.num.Wrapping.new(a) << n | core.num.Wrapping.new(a) >> n).get()\nend t.shift\n\nfn t.rot(a: u8) -> u8 uses [] panics never\n    core.num.Wrapping.new(a).rotate_left(1u32).get()\nend t.rot\n\nfn t.neg(a: u8) -> u8 uses [] panics never\n    (-core.num.Wrapping.new(a)).get()\nend t.neg\n\ntest t.mix.test_wrapping_and_saturating\n    core.check.eq(t.mix(250u8, 10u8), 12u8)\n    core.check.eq(t.sat(250u8, 10u8), 255u8)\n    core.check.eq(t.sat_sub(3u8, 10u8), 0u8)\n    core.check.eq(t.shift(1u32, 33u32), 2u32)\n    core.check.eq(t.rot(129u8), 3u8)\n    core.check.eq(t.neg(1u8), 255u8)\nend t.mix.test_wrapping_and_saturating\n";

#[test]
fn wrapping_and_saturating_agree_in_vm_and_native() {
    let t = Tmp::new_strict("wrap_ok", OK);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("both: llvm") && !all.contains("E9040"), "{}", all);
}

fn code_of(name: &str, body: &str) -> Vec<String> {
    let src = format!("fn t.f(a: u64, b: u64) -> u64 uses [] panics never\n{}\nend t.f\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1u64, 2u64))\nend t.main\n", body);
    let t = Tmp::new_raw(name, &src);
    codes(&text(&run(&["check", "--json"], &t.0).stdout))
}

#[test]
fn mixing_a_wrapper_with_a_plain_integer_is_e2091() {
    let c = code_of("wrap_mix", "    (core.num.Wrapping.new(a) + b).get()");
    assert!(c.iter().any(|x| x == "E2091"), "{:?}", c);
    let c = code_of("wrap_mix_cmp", "    let w = core.num.Saturating.new(a)\n    if w == 0u64 {\n        return 1u64\n    }\n    a");
    assert!(c.iter().any(|x| x == "E2091"), "{:?}", c);
}

#[test]
fn operators_a_wrapper_does_not_have_are_e2092() {
    // Wrapping は `/` `%` を持たない (`!` は単項の型の誤り E2020)。Saturating は `+ - *` だけ。素の整数のシフトも無い。
    for (name, body) in [
        ("wrap_div", "    (core.num.Wrapping.new(a) / core.num.Wrapping.new(b)).get()"),
        ("wrap_rem", "    (core.num.Wrapping.new(a) % core.num.Wrapping.new(b)).get()"),
        ("sat_shift", "    (core.num.Saturating.new(a) << 1u32).get()"),
        ("sat_bit", "    (core.num.Saturating.new(a) & core.num.Saturating.new(b)).get()"),
        ("plain_shift", "    a << 1u32"),
    ] {
        let c = code_of(name, body);
        assert!(c.iter().any(|x| x == "E2092"), "{}: {:?}", name, c);
    }
}

#[test]
fn removed_plain_integer_methods_are_e2093() {
    for (name, body) in [
        ("rm_add", "    a.wrapping_add(b)"),
        ("rm_mul", "    a.wrapping_mul(b)"),
        ("rm_shr", "    a.wrapping_shr(1u32)"),
        ("rm_sat", "    a.saturating_sub(b)"),
    ] {
        let c = code_of(name, body);
        assert!(c.iter().any(|x| x == "E2093"), "{}: {:?}", name, c);
    }
}

#[test]
fn ksn_fix_rewrites_removed_methods_into_wrapper_expressions() {
    let src = "fn t.f(a: u64, b: u64, c: u64) -> u64 uses [] panics never\n    a.wrapping_add(b).wrapping_mul(c)\nend t.f\n\nfn t.g(a: u32) -> u32 uses [] panics never\n    a.wrapping_shr(3u32)\nend t.g\n\nfn t.h(a: u8, b: u8) -> u8 uses [] panics never\n    a.saturating_sub(b)\nend t.h\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1u64, 2u64, 3u64))\n    core.mem.drop(t.g(8u32))\n    core.mem.drop(t.h(1u8, 2u8))\nend t.main\n";
    let t = Tmp::new_raw("wrap_fix", src);
    for _ in 0..3 {
        run(&["fix"], &t.0);
    }
    let fixed = std::fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(!fixed.contains("wrapping_") && !fixed.contains("saturating_"), "{}", fixed);
    assert!(fixed.contains("core.num.Wrapping.new(a)") && fixed.contains("core.num.Saturating.new(a)"), "{}", fixed);
    // 連なりは 1 つの式に: (a + b) * c の優先順位が括弧で守られる。
    assert!(fixed.contains(") * core.num.Wrapping.new(c)"), "{}", fixed);
    let o = run(&["check"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}\n{}", text(&o.stdout), text(&o.stderr), fixed);
}

#[test]
fn ksn_fix_leaves_plain_wrapping_add_for_a_human_decision() {
    // 回り込みが意図と読めない `wrapping_add` は Wrapping に機械的に書き換えない (w/ovf)。文面は checked_* と範囲の証明を先に勧める。
    let src = "fn t.f(a: u64, b: u64) -> u64 uses [] panics never\n    a.wrapping_add(b)\nend t.f\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1u64, 2u64))\nend t.main\n";
    let t = Tmp::new_raw("wrap_nofix", src);
    let c = text(&run(&["check"], &t.0).stdout);
    assert!(c.contains("E2093") && c.contains("checked_add") && c.contains("prove the range"), "{}", c);
    for _ in 0..2 {
        run(&["fix"], &t.0);
    }
    let after = std::fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(after.contains("a.wrapping_add(b)") && !after.contains("Wrapping.new"), "{}", after);
}

#[test]
fn compound_shift_assignment_is_e0044() {
    let src = "fn t.f(a: u32) -> u32 uses [] panics never\n    let mut x = a\n    x <<= 1u32\n    x\nend t.f\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1u32))\nend t.main\n";
    let t = Tmp::new_raw("wrap_shl_assign", src);
    let c = codes(&text(&run(&["check", "--json"], &t.0).stdout));
    assert!(c.iter().any(|x| x == "E0044"), "{:?}", c);
}

#[test]
fn long_wrapping_line_is_hoisted_by_fmt() {
    let src = "fn t.f(a: u32) -> u32 uses [] panics never\n    let h = core.num.Wrapping.new(a) * core.num.Wrapping.new(1_664_525u32) + core.num.Wrapping.new(1_013_904_223u32)\n    h.get()\nend t.f\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1u32))\nend t.main\n";
    let t = Tmp::new_raw("wrap_hoist", src);
    run(&["fmt"], &t.0);
    let fixed = std::fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    assert!(fixed.contains("let wrap_k = core.num.Wrapping.new(1_664_525u32)"), "{}", fixed);
    let o = run(&["check"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}\n{}", text(&o.stdout), text(&o.stderr), fixed);
}

#[test]
fn e4004_on_add_points_to_a_wrapping_variable() {
    let t = Tmp::new_raw("wrap_e4004", "fn t.f(a: u32, b: u32) -> u32 uses [] panics never\n    a + b\nend t.f\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1u32, 2u32))\nend t.main\n");
    let o = run(&["check"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(all.contains("E4004") && all.contains("hold the variable itself as `core.num.Wrapping<T>`"), "{}", all);
}
