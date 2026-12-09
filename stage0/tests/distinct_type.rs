//! 区別型 `type t.NodeId = usize pub` (設計_改修計画 C1・決定 28) の試験。
//! 比較だけ許す・元の型との暗黙の変換なし・作るのは `new`、取り出しは `.get()`・欄は直接書けない。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const OK: &str = "\
type t.Age = u8

type t.NodeId = usize pub

fn t.later(a: t.NodeId, b: t.NodeId) -> bool uses [] panics never pub
    a < b
end t.later

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.later.test_distinct
    let a = t.NodeId.new(3usize)
    let b = t.NodeId.new(5usize)
    core.check.is_true(t.later(a, b))
    core.check.is_true(a <= b)
    core.check.is_true(b > a)
    core.check.is_true(a != b)
    core.check.is_true(a == t.NodeId.new(3usize))
    core.check.eq(a.get(), 3usize)
    core.check.eq(t.Age.new(7u8).get(), 7u8)
end t.later.test_distinct
";

#[test]
fn distinct_type_compares_and_converts_through_new_and_get() {
    let t = Tmp::new_strict("distinct_ok", OK);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    // VM とネイティブの両方で同じ結果 (区別型は KIR では中の整数と同じ比較に下りる)。
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
}

#[test]
fn distinct_type_is_stable_under_fmt_and_fix() {
    let t = Tmp::new_raw("distinct_fmt", OK);
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
    let f = run(&["fix"], &t.0);
    assert_eq!(f.status.code(), Some(0), "{}{}", text(&f.stdout), text(&f.stderr));
    assert_eq!(std::fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap(), OK);
}

fn code_of(name: &str, src: &str) -> Vec<String> {
    let t = Tmp::new_raw(name, src);
    codes(&text(&run(&["check", "--json"], &t.0).stdout))
}

fn prog(body: &str) -> String {
    format!("type t.Age = u8\n\ntype t.NodeId = usize pub\n\n{}", body)
}

#[test]
fn distinct_type_rejects_arithmetic_mixing_and_the_raw_field() {
    let cases: [(&str, &str, &str); 6] = [
        ("arith", "E2020", "fn t.f(a: t.NodeId, b: t.NodeId) -> t.NodeId uses [] panics never\n    a + b\nend t.f\n"),
        ("to_base", "E2020", "fn t.f(a: t.NodeId) -> usize uses [] panics never\n    a\nend t.f\n"),
        ("from_base", "E2020", "fn t.f() -> t.NodeId uses [] panics never\n    5usize\nend t.f\n"),
        ("two_types", "E2024", "fn t.f(a: t.NodeId, b: t.Age) -> bool uses [] panics never\n    a == b\nend t.f\n"),
        ("literal", "E1122", "fn t.f() -> t.NodeId uses [] panics never\n    t.NodeId {\n        value: 3usize\n    }\nend t.f\n"),
        ("field", "E1122", "fn t.f(a: t.NodeId) -> usize uses [] panics never\n    a.value\nend t.f\n"),
    ];
    for (name, code, body) in cases {
        let got = code_of(&format!("distinct_{name}"), &prog(body));
        assert!(got.iter().any(|c| c == code), "{name}: {code} not in {got:?}");
    }
}

#[test]
fn distinct_type_needs_an_integer_base_and_no_alias() {
    for (name, src) in [
        ("float", "type t.X = f64\n"),
        ("struct", "type t.Y = u8\n\ntype t.X = t.Y\n"),
        ("attr", "type t.X = u8 derive [Debug]\n"),
        ("generic", "type t.X[T] = u8\n"),
    ] {
        let got = code_of(&format!("distinct_bad_{name}"), src);
        assert!(got.iter().any(|c| c == "E0063" || c == "E0002" || c == "E0003"), "{name}: {got:?}");
    }
}
