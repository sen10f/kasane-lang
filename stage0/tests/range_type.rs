//! 範囲型 `type t.Percent = u8 range 0..=100 pub` (設計_証明の導入 2.3・改修計画 C1 の段 6) の試験。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const OK: &str = "\
type t.Percent = u8 range 0..=100 pub

type t.Temp = i16 range -40..=60

fn t.half(p: t.Percent) -> u8 uses [] panics never pub
    p.get() / 2u8
end t.half

fn t.parse(x: u8) -> Result<t.Percent, core.num.TryFromIntError> uses [] panics never pub
    t.Percent.try_from_u8(x)
end t.parse

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.half.test_range
    let a = t.Percent.new(50u8)
    let b = t.Percent.new(100u8)
    core.check.is_true(a < b)
    core.check.eq(t.half(a), 25u8)
    core.check.is_true(t.Temp.new(-40i16).get() < 0i16)
    match t.parse(101u8) {
        Ok(_) => core.check.is_true(false)
        Err(_) => core.check.is_true(true)
    }
    match t.parse(100u8) {
        Ok(p) => core.check.eq(p.get(), 100u8)
        Err(_) => core.check.is_true(false)
    }
end t.half.test_range
";

#[test]
fn range_type_makes_literals_and_try_from() {
    let t = Tmp::new_strict("range_ok", OK);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
}

fn code_of(name: &str, src: &str) -> Vec<String> {
    let t = Tmp::new_raw(name, src);
    codes(&text(&run(&["check", "--json"], &t.0).stdout))
}

fn prog(body: &str) -> String {
    format!("type t.Percent = u8 range 0..=100 pub\n\ntype t.Age = u8\n\n{}", body)
}

#[test]
fn range_type_rejects_out_of_range_literals_variables_and_the_raw_field() {
    let cases: [(&str, &str, &str); 9] = [
        ("above", "E2086", "fn t.f() -> t.Percent uses [] panics never\n    t.Percent.new(101u8)\nend t.f\n"),
        ("variable", "E2086", "fn t.f(x: u8) -> t.Percent uses [] panics never\n    t.Percent.new(x)\nend t.f\n"),
        ("expr", "E2086", "fn t.f() -> t.Percent uses [] panics never\n    t.Percent.new(50u8 + 1u8)\nend t.f\n"),
        ("fn_value", "E2086", "fn t.f() -> fn(u8) -> t.Percent uses [] panics never\n    t.Percent.new\nend t.f\n"),
        ("raw_literal", "E1122", "fn t.f() -> t.Percent uses [] panics never\n    t.Percent {\n        value: 200u8\n    }\nend t.f\n"),
        ("raw_field", "E1122", "fn t.f(a: t.Percent) -> u8 uses [] panics never\n    a.value\nend t.f\n"),
        ("arith", "E2020", "fn t.f(a: t.Percent, b: t.Percent) -> t.Percent uses [] panics never\n    a + b\nend t.f\n"),
        ("to_base", "E2020", "fn t.f(a: t.Percent) -> u8 uses [] panics never\n    a\nend t.f\n"),
        ("two_types", "E2024", "fn t.f(a: t.Percent, b: t.Age) -> bool uses [] panics never\n    a == b\nend t.f\n"),
    ];
    for (name, code, body) in cases {
        let got = code_of(&format!("range_{name}"), &prog(body));
        assert!(got.iter().any(|c| c == code), "{name}: {code} not in {got:?}");
    }
}

#[test]
fn range_type_header_must_be_a_closed_integer_interval() {
    for (name, src) in [
        ("empty", "type t.X = u8 range 5..=1\n"),
        ("outside", "type t.X = u8 range 0..=256\n"),
        ("half_open", "type t.X = u8 range 0..10\n"),
        ("float", "type t.X = f64 range 0..=1\n"),
        ("suffix", "type t.X = u8 range 0u8..=9u8\n"),
    ] {
        let got = code_of(&format!("range_bad_{name}"), src);
        assert!(got.iter().any(|c| c == "E0063" || c == "E0002" || c == "E0003"), "{name}: {got:?}");
    }
}
