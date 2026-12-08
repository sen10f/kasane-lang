//! 段 4 C3・C5: 基本型の境界の表 (.sig) と閉じたトレイト `core.num.Int`。通る形と、拒まれる形の両方を固定する
//! (拒まれる形の反例は `tests/data/unsound/s4c3_*.ksn`)。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const OK: &str = "fn t.main() -> () uses [] panics never
    core.mem.drop(t.pick(1u8, 2u8))
    core.mem.drop(t.pick(-1i64, 2i64))
    core.mem.drop(t.pick(3usize, 2usize).min(1usize))
    core.mem.drop(t.same(true, false))
    core.mem.drop(t.same('a', 'b'))
    core.mem.drop(t.same(1.0f64, 2.0f64))
    core.mem.drop(t.same((1u8, 'a'), (2u8, 'b')))
    core.mem.drop(t.same((), ()))
    core.mem.drop('a'.min('b'))
end t.main

fn t.pick[T: core.num.Int](a: T, b: T) -> T uses [] panics never
    if a < b {
        a
    } else {
        b
    }
end t.pick

fn t.same[T: core.cmp.PartialEq<T>](a: T, b: T) -> bool uses [] panics never
    a == b
end t.same
";

fn check(src: &str, name: &str) -> (i32, String) {
    let t = Tmp::new_strict(name, src);
    let o = run(&["check"], &t.0);
    (o.status.code().unwrap_or(-1), format!("{}{}", text(&o.stdout), text(&o.stderr)))
}

#[test]
fn builtin_table_accepts_declared_pairs() {
    let (rc, out) = check(OK, "s4c3_ok");
    assert_eq!(rc, 0, "{}", out);
}

#[test]
fn float_is_not_eq_ord_hash_in_a_bound() {
    for tr in ["core.cmp.Eq", "core.cmp.Ord", "core.hash.Hash"] {
        let src = format!("fn t.f[T: {}](a: T) -> T uses [] panics never\n    a\nend t.f\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.f(1.0f32))\nend t.main\n", tr);
        let (rc, out) = check(&src, "s4c3_float_bound");
        assert_eq!(rc, 1, "{}", out);
        assert!(out.contains("E2030"), "{}", out);
    }
}
