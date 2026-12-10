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

const MATCH_OK: &str = "\
type t.Percent = u8 range 0..=100 pub

type t.Temp = i16 range -40..=60 pub

fn t.bucket(b: u8) -> u8 uses [] panics never pub
    match b {
        0..=9 => 0u8
        10..=255 => 1u8
    }
end t.bucket

fn t.grade(p: t.Percent) -> u8 uses [] panics never pub
    match p {
        0..=49 => 0u8
        50..=89 => 1u8
        90..=100 => 2u8
    }
end t.grade

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

fn t.sign(x: t.Temp) -> i8 uses [] panics never pub
    match x {
        -40..=-1 => -1i8
        0 => 0i8
        1..=60 => 1i8
    }
end t.sign

test t.grade.test_match
    core.check.eq(t.grade(t.Percent.new(0u8)), 0u8)
    core.check.eq(t.grade(t.Percent.new(49u8)), 0u8)
    core.check.eq(t.grade(t.Percent.new(50u8)), 1u8)
    core.check.eq(t.grade(t.Percent.new(100u8)), 2u8)
    core.check.eq(t.sign(t.Temp.new(-40i16)), -1i8)
    core.check.eq(t.sign(t.Temp.new(0i16)), 0i8)
    core.check.eq(t.sign(t.Temp.new(60i16)), 1i8)
    core.check.eq(t.bucket(9u8), 0u8)
    core.check.eq(t.bucket(255u8), 1u8)
end t.grade.test_match
";

#[test]
fn range_pattern_counts_exhaustiveness_by_range_and_runs_on_vm_and_native() {
    let t = Tmp::new_strict("range_match", MATCH_OK);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
}

#[test]
fn range_pattern_reports_gaps_dead_arms_and_bad_bounds() {
    let cases: [(&str, &str, &str); 8] = [
        ("gap", "E2021", "fn t.f(p: t.Percent) -> u8 uses [] panics never\n    match p {\n        0..=49 => 0u8\n        51..=100 => 1u8\n    }\nend t.f\n"),
        ("short_top", "E2021", "fn t.f(p: t.Percent) -> u8 uses [] panics never\n    match p {\n        0..=99 => 0u8\n    }\nend t.f\n"),
        ("dead", "E2052", "fn t.f(p: t.Percent) -> u8 uses [] panics never\n    match p {\n        0..=60 => 0u8\n        10..=50 => 1u8\n        _ => 2u8\n    }\nend t.f\n"),
        ("above_range", "E2087", "fn t.f(p: t.Percent) -> u8 uses [] panics never\n    match p {\n        0..=101 => 0u8\n        _ => 1u8\n    }\nend t.f\n"),
        ("lit_above_range", "E2087", "fn t.f(p: t.Percent) -> u8 uses [] panics never\n    match p {\n        200u8 => 0u8\n        _ => 1u8\n    }\nend t.f\n"),
        ("empty", "E2087", "fn t.f(b: u8) -> u8 uses [] panics never\n    match b {\n        9..=1 => 0u8\n        _ => 1u8\n    }\nend t.f\n"),
        ("plain_int_gap", "E2021", "fn t.f(b: u8) -> u8 uses [] panics never\n    match b {\n        0..=9 => 0u8\n        11..=255 => 1u8\n    }\nend t.f\n"),
        ("on_str", "E2023", "fn t.f(s: &str) -> u8 uses [] panics never\n    match s {\n        1..=9 => 0u8\n        _ => 1u8\n    }\nend t.f\n"),
    ];
    for (name, code, body) in cases {
        let got = code_of(&format!("range_pat_{name}"), &prog(body));
        assert!(got.iter().any(|c| c == code), "{name}: {code} not in {got:?}");
    }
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

/// NonZero (標準ライブラリの `core.num.NonZeroU32` など。下端 1 の範囲型): `panics never` の関数で `x / n.get()` が書け、VM とネイティブで同じ結果になる。
#[test]
fn nonzero_divisor_is_accepted_in_never_functions_and_agrees_on_vm_and_native() {
    let src = "\
fn t.div(a: u32, n: core.num.NonZeroU32) -> u32 uses [] panics never pub
    a / n.get()
end t.div

fn t.rem(a: usize, n: core.num.NonZeroUsize) -> usize uses [] panics never pub
    a % n.get()
end t.rem

fn t.safe(a: u32, x: u32) -> u32 uses [] panics never pub
    match core.num.NonZeroU32.try_from_u32(x) {
        Ok(n) => t.div(a, n)
        Err(_) => 0u32
    }
end t.safe

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.div.test_nonzero
    core.check.eq(t.div(100u32, core.num.NonZeroU32.new(7u32)), 14u32)
    core.check.eq(t.rem(100usize, core.num.NonZeroUsize.new(7usize)), 2usize)
    core.check.eq(t.safe(100u32, 0u32), 0u32)
    core.check.eq(t.safe(100u32, 4u32), 25u32)
end t.div.test_nonzero
";
    let t = Tmp::new_strict("nonzero_ok", src);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
    // 最適化したネイティブの組み立てでも検算器 (K12) が通る (処理系の不具合 E9072 が出ない)。
    let b = run(&["build", "--release"], &t.0);
    assert_eq!(b.status.code(), Some(0), "{}{}", text(&b.stdout), text(&b.stderr));
}

/// 0 を含む範囲型・普通の変数・`new(0)` では割れない。
#[test]
fn nonzero_divisor_needs_a_range_without_zero() {
    let cases: [(&str, &str, &str); 5] = [
        ("zero_in_range", "E4004", "type t.Z = u8 range 0..=9\n\nfn t.f(a: u8, z: t.Z) -> u8 uses [] panics never\n    a / z.get()\nend t.f\n"),
        ("variable", "E4004", "fn t.f(a: u8, b: u8) -> u8 uses [] panics never\n    a / b\nend t.f\n"),
        ("get_of_plain", "E4004", "type t.Id = u8\n\nfn t.f(a: u8, z: t.Id) -> u8 uses [] panics never\n    a / z.get()\nend t.f\n"),
        ("new_zero", "E2086", "fn t.f() -> core.num.NonZeroU8 uses [] panics never\n    core.num.NonZeroU8.new(0u8)\nend t.f\n"),
        ("wrong_op", "E4004", "type t.P = u8 range 1..=9\n\nfn t.f(a: u8, p: t.P) -> u8 uses [] panics never\n    a + p.get()\nend t.f\n"),
    ];
    for (name, code, body) in cases {
        let got = code_of(&format!("nonzero_{name}"), body);
        assert!(got.iter().any(|c| c == code), "{name}: {code} not in {got:?}");
    }
}

/// Below: 固定長配列 `[T; N]` を、上端が N 未満の範囲型 (`usize range 0..=N-1`) の `i.get()` で引く添字は `panics never` で書け、VM とネイティブで同じ結果になる。
#[test]
fn below_index_into_a_fixed_array_is_accepted_and_agrees_on_vm_and_native() {
    let src = "\
type t.Slot = usize range 0..=3 pub

fn t.at(a: &[u8; 4], i: t.Slot) -> u8 uses [] panics never pub
    a[i.get()]
end t.at

fn t.pick(a: &[u8; 4], x: usize) -> u8 uses [] panics never pub
    match t.Slot.try_from_usize(x) {
        Ok(i) => t.at(a, i)
        Err(_) => 0u8
    }
end t.pick

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.at.test_below
    let a = [10u8, 20u8, 30u8, 40u8]
    core.check.eq(t.at(&a, t.Slot.new(0usize)), 10u8)
    core.check.eq(t.at(&a, t.Slot.new(3usize)), 40u8)
    core.check.eq(t.pick(&a, 2usize), 30u8)
    core.check.eq(t.pick(&a, 4usize), 0u8)
end t.at.test_below
";
    let t = Tmp::new_strict("below_ok", src);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
    let b = run(&["build", "--release"], &t.0);
    assert_eq!(b.status.code(), Some(0), "{}{}", text(&b.stdout), text(&b.stderr));
}

/// 上端が長さに届く範囲型・普通の添字・`Vec` やスライスの添字・範囲外の `new` は拒む。
#[test]
fn below_index_rejects_wide_ranges_plain_indices_and_growable_sequences() {
    let slot = "type t.Slot = usize range 0..=3 pub\n\ntype t.Wide = usize range 0..=4 pub\n\n";
    let cases: [(&str, &str, &str); 7] = [
        ("wide", "E4003", "fn t.f(a: &[u8; 4], i: t.Wide) -> u8 uses [] panics never\n    a[i.get()]\nend t.f\n"),
        ("plain", "E4003", "fn t.f(a: &[u8; 4], i: usize) -> u8 uses [] panics never\n    a[i]\nend t.f\n"),
        ("vec", "E4003", "fn t.f(a: &Vec<u8>, i: t.Slot) -> u8 uses [] panics never\n    a[i.get()]\nend t.f\n"),
        ("slice", "E4003", "fn t.f(a: &[u8], i: t.Slot) -> u8 uses [] panics never\n    a[i.get()]\nend t.f\n"),
        ("long_array_ok_short_array_bad", "E4003", "fn t.f(a: &[u8; 2], i: t.Slot) -> u8 uses [] panics never\n    a[i.get()]\nend t.f\n"),
        ("new_out_of_range", "E2086", "fn t.f() -> t.Slot uses [] panics never\n    t.Slot.new(4usize)\nend t.f\n"),
        ("signed_base_negative", "E4003", "type t.Neg = i32 range -1..=1\n\nfn t.f(a: &[u8; 4], i: t.Neg) -> u8 uses [] panics never\n    a[i.get()]\nend t.f\n"),
    ];
    for (name, code, body) in cases {
        let got = code_of(&format!("below_{name}"), &format!("{slot}{body}"));
        assert!(got.iter().any(|c| c == code), "{name}: {code} not in {got:?}");
    }
}

/// 範囲型の `x.get() + k` / `k + x.get()` / `x.get() - k` は、区間から溢れないと言えれば `panics never` で書け (前段 = check と下ろし)、
/// 検算器 (K12) が範囲型の欄の区間から確かめ直す (最適化したネイティブの組み立ても E9072 にならない)。区間が足りない形は E4004。
#[test]
fn range_get_arithmetic_is_proven_from_the_interval_and_agrees_on_vm_and_native() {
    let src = "\
type t.Pct = u8 range 0..=100 pub

type t.Pos = u32 range 1..=50 pub

fn t.inc(p: t.Pct) -> u8 uses [] panics never pub
    p.get() + 155u8
end t.inc

fn t.inc2(p: t.Pct) -> u8 uses [] panics never pub
    1u8 + p.get()
end t.inc2

fn t.dec(p: t.Pos) -> u32 uses [] panics never pub
    p.get() - 1u32
end t.dec

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.inc.test_range_arith
    core.check.eq(t.inc(t.Pct.new(100u8)), 255u8)
    core.check.eq(t.inc2(t.Pct.new(100u8)), 101u8)
    core.check.eq(t.dec(t.Pos.new(1u32)), 0u32)
    core.check.eq(t.dec(t.Pos.new(50u32)), 49u32)
end t.inc.test_range_arith
";
    let t = Tmp::new_strict("range_get_arith_ok", src);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
    let b = run(&["build", "--release"], &t.0);
    assert_eq!(b.status.code(), Some(0), "{}{}", text(&b.stdout), text(&b.stderr));
}

/// 区間が溢れを除けない形・区間を持たない形は E4004 のまま (前段は K12 が確かめ直せる形だけを通す)。
#[test]
fn range_get_arithmetic_needs_the_interval_to_fit() {
    let cases: [(&str, &str); 6] = [
        ("add_over", "type t.P = u8 range 0..=100\n\nfn t.f(p: t.P) -> u8 uses [] panics never\n    p.get() + 156u8\nend t.f\n"),
        ("sub_under", "type t.P = u8 range 0..=100\n\nfn t.f(p: t.P) -> u8 uses [] panics never\n    p.get() - 1u8\nend t.f\n"),
        ("sub_lit_left", "type t.P = u8 range 0..=100\n\nfn t.f(p: t.P) -> u8 uses [] panics never\n    200u8 - p.get()\nend t.f\n"),
        ("two_gets", "type t.P = u8 range 0..=10\n\nfn t.f(p: t.P) -> u8 uses [] panics never\n    p.get() + p.get()\nend t.f\n"),
        ("mul", "type t.P = u8 range 0..=10\n\nfn t.f(p: t.P) -> u8 uses [] panics never\n    p.get() * 2u8\nend t.f\n"),
        ("plain_distinct", "type t.Id = u8\n\nfn t.f(p: t.Id) -> u8 uses [] panics never\n    p.get() + 1u8\nend t.f\n"),
    ];
    for (name, body) in cases {
        let got = code_of(&format!("range_get_{name}"), body);
        // `x.get() + y.get()` は型検査が整数と決めないので E4004 でなく、下ろせない警告 (W9040。`--release` では E9040) になる。どちらでも受理はされない。
        assert!(got.iter().any(|c| c == "E4004" || (name == "two_gets" && c == "W9040")), "{name}: E4004 not in {got:?}");
    }
}
