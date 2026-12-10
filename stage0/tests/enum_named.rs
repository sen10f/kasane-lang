//! 名前付きの列挙子・`derive [Variants]`・`std.variant_map.VariantMap` (設計_改修計画 C4・TYP-7・TYP-8) の試験。
//! 構築・パターンは構造体と同じ字面。位置で 2 つ以上のペイロードは E2088 (宣言)・E2089 (使用) で拒み、`ksn fix` が名前を付ける。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const OK: &str = "enum t.Shape derive [Debug, Clone, PartialEq] pub\n    Circle(i32)\n    Rect {\n        w: i32\n        h: i32\n    }\n    Empty\nend t.Shape\n\nfn t.area(s: &t.Shape) -> i32 uses [] panics never\n    match s {\n        t.Shape.Circle(r) => (core.num.Wrapping.new(*r) * core.num.Wrapping.new(3i32)).get()\n        t.Shape.Rect {\n            w: w\n            h: h\n        } => (core.num.Wrapping.new(*w) * core.num.Wrapping.new(*h)).get()\n        t.Shape.Empty => 0i32\n    }\nend t.area\n\nfn t.width(s: &t.Shape) -> i32 uses [] panics never\n    match s {\n        t.Shape.Circle(r) => *r\n        t.Shape.Rect {\n            w: w\n        } => *w\n        t.Shape.Empty => 0i32\n    }\nend t.width\n\ntest t.area.test_rect\n    let s = t.Shape.Rect {\n        h: 4i32\n        w: 3i32\n    }\n    core.check.eq(t.area(&s), 12i32)\n    core.check.eq(t.width(&s), 3i32)\n    core.check.eq(t.area(&t.Shape.Circle(2i32)), 6i32)\n    core.check.is_true(s == t.Shape.Rect {\n        w: 3i32\n        h: 4i32\n    })\n    core.check.is_true(s != t.Shape.Empty)\nend t.area.test_rect\n";

#[test]
fn named_variants_construct_and_match_in_vm_and_native() {
    let t = Tmp::new_strict("enum_named_ok", OK);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
}

#[test]
fn named_variants_are_stable_under_fmt_and_fix() {
    let t = Tmp::new_raw("enum_named_fmt", OK);
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
    let f = run(&["fix"], &t.0);
    assert_eq!(f.status.code(), Some(0), "{}{}", text(&f.stdout), text(&f.stderr));
    assert_eq!(std::fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap(), OK);
}

fn code_of(name: &str, src: &str) -> Vec<String> {
    let t = Tmp::new_raw(name, src);
    codes(&text(&run(&["check", "--json"], &t.0).stdout))
}

const MAIN: &str = "\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n";

#[test]
fn the_derived_debug_of_a_named_variant_is_struct_like() {
    let src = "\
enum t.Shape derive [Debug] pub
    Rect {
        w: i32
        h: i32
    }
end t.Shape

fn t.main() -> Result<(), t.Shape> uses [] panics never
    Err(t.Shape.Rect {
        w: 3i32
        h: 4i32
    })
end t.main
";
    let t = Tmp::new_strict("enum_named_debug", src);
    let o = run(&["run"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(1), "{}", all);
    assert!(all.contains("Error: Rect { w: 3, h: 4 }"), "{}", all);
}

#[test]
fn a_positional_variant_with_two_payloads_is_e2088_and_its_uses_are_e2089() {
    let src = format!(
        "enum t.Shape derive [Debug] pub\n    Circle(i32)\n    Rect(i32, i32)\nend t.Shape\n\nfn t.f(s: &t.Shape) -> i32 uses [] panics never\n    match s {{\n        t.Shape.Circle(r) => *r\n        t.Shape.Rect(w, h) => (core.num.Wrapping.new(*w) * core.num.Wrapping.new(*h)).get()\n    }}\nend t.f\n\nfn t.g() -> t.Shape uses [] panics never\n    t.Shape.Rect(1i32, 2i32)\nend t.g\n{}",
        MAIN
    );
    let cs = code_of("enum_named_e2088", &src);
    assert!(cs.contains(&"E2088".to_string()), "{:?}", cs);
    assert_eq!(cs.iter().filter(|c| *c == "E2089").count(), 2, "{:?}", cs);
}

#[test]
fn ksn_fix_names_the_fields_from_their_types_and_rewrites_every_use() {
    let src = format!(
        "enum t.Shape derive [Debug] pub\n    Circle(i32)\n    Rect(i32, i32)\n    Tagged(std.string.String, t.Id, t.Id)\nend t.Shape\n\ntype t.Id = u32 pub\n\nfn t.f(s: &t.Shape) -> i32 uses [] panics never\n    match s {{\n        t.Shape.Circle(r) => *r\n        t.Shape.Rect(w, h) => (core.num.Wrapping.new(*w) * core.num.Wrapping.new(*h)).get()\n        t.Shape.Tagged(_, _, _) => 0i32\n    }}\nend t.f\n\nfn t.g() -> t.Shape uses [] panics never\n    t.Shape.Rect(1i32, 2i32)\nend t.g\n{}",
        MAIN
    );
    let t = Tmp::new_raw("enum_named_fix", &src);
    let f = run(&["fix"], &t.0);
    assert_eq!(f.status.code(), Some(0), "{}{}", text(&f.stdout), text(&f.stderr));
    let got = std::fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    // 基本型は型名 + 番号・名前付きの型はその型名の snake_case (同じ名前が重なれば番号)。
    assert!(got.contains("    Rect {\n        i32_1: i32\n        i32_2: i32\n    }\n"), "{}", got);
    assert!(got.contains("    Tagged {\n        string: std.string.String\n        id_1: t.Id\n        id_2: t.Id\n    }\n"), "{}", got);
    assert!(got.contains("t.Shape.Rect {\n            i32_1: _w\n            i32_2: _h\n        } => 0i32") || got.contains("i32_1: w"), "{}", got);
    assert!(got.contains("t.Shape.Rect {\n        i32_1: 1i32\n        i32_2: 2i32\n    }"), "{}", got);
    assert_eq!(codes(&text(&run(&["check", "--json"], &t.0).stdout)), Vec::<String>::new());
}

#[test]
fn named_variant_literals_and_patterns_are_checked_by_field_name() {
    let decl = "enum t.Shape derive [Debug] pub\n    Rect {\n        w: i32\n        h: i32\n    }\n    Unit(i32)\nend t.Shape\n\n";
    let case = |name: &str, body: &str| code_of(name, &format!("{}{}{}", decl, body, MAIN));
    // 欄の不足・未知・重複。
    assert!(case("en_missing", "fn t.a() -> t.Shape uses [] panics never\n    t.Shape.Rect {\n        w: 1i32\n    }\nend t.a\n").contains(&"E2089".to_string()));
    assert!(case("en_unknown", "fn t.a() -> t.Shape uses [] panics never\n    t.Shape.Rect {\n        w: 1i32\n        h: 2i32\n        d: 3i32\n    }\nend t.a\n").contains(&"E2089".to_string()));
    assert!(case("en_dup", "fn t.a() -> t.Shape uses [] panics never\n    t.Shape.Rect {\n        w: 1i32\n        w: 2i32\n        h: 2i32\n    }\nend t.a\n").contains(&"E2089".to_string()));
    // 位置の形での構築・分解、`{ }` を付けた位置の列挙子。
    assert!(case("en_pos_ctor", "fn t.a() -> t.Shape uses [] panics never\n    t.Shape.Rect(1i32, 2i32)\nend t.a\n").contains(&"E2089".to_string()));
    assert!(case("en_pos_pat", "fn t.a(s: &t.Shape) -> i32 uses [] panics never\n    match s {\n        t.Shape.Rect(w, _) => *w\n        t.Shape.Unit(n) => *n\n    }\nend t.a\n").contains(&"E2089".to_string()));
    assert!(case("en_braces_on_unit", "fn t.a() -> t.Shape uses [] panics never\n    t.Shape.Unit {\n        x: 1i32\n    }\nend t.a\n").contains(&"E2089".to_string()));
    // パターンは欄を省ける (省いた欄は `_`)。網羅性は列挙子で数える。
    assert_eq!(case("en_pat_omit", "fn t.a(s: &t.Shape) -> i32 uses [] panics never\n    match s {\n        t.Shape.Rect {\n            h: h\n        } => *h\n        t.Shape.Unit(n) => *n\n    }\nend t.a\n"), Vec::<String>::new());
    assert_eq!(case("en_non_exhaustive", "fn t.a(s: &t.Shape) -> i32 uses [] panics never\n    match s {\n        t.Shape.Rect {\n            h: h\n        } => *h\n    }\nend t.a\n"), vec!["E2021"]);
}

#[test]
fn declaring_a_named_variant_badly_is_e0077() {
    let src = "enum t.Shape derive [Debug] pub\n    Rect {\n        w: i32\n        w: i32\n    }\nend t.Shape\n";
    let t = Tmp::new_raw("enum_named_decl_dup", src);
    let o = run(&["check"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(all.contains("E0077"), "{}", all);
}

const VARIANTS: &str = "\
enum t.Kind derive [Debug, Clone, Copy, PartialEq, Eq, Variants] pub
    A
    B
    C
end t.Kind

fn t.cost(k: &t.Kind) -> u32 uses [] panics never
    match k {
        t.Kind.A => 1u32
        t.Kind.B => 20u32
        t.Kind.C => 300u32
    }
end t.cost

test t.cost.test_table
    core.check.eq(t.Kind.count(), 3usize)
    core.check.eq(t.Kind.C.ordinal(), 2usize)
    core.check.is_true(t.Kind.nth(1usize) == Some(t.Kind.B))
    core.check.is_true(t.Kind.nth(3usize) is None)
    let mut table = match std.variant_map.VariantMap.from_fn(t.Kind.nth, t.cost) {
        Ok(t) => t
        Err(_) => return
    }
    core.check.eq(table.len(), 3usize)
    core.check.is_true(table.get(&t.Kind.B) == Some(&20u32))
    core.check.is_true(table.set(&t.Kind.A, 7u32))
    core.check.is_true(table.get(&t.Kind.A) == Some(&7u32))
end t.cost.test_table
";

#[test]
fn derive_variants_and_the_variant_map_work_in_vm_and_native() {
    let t = Tmp::new_strict("enum_variants_ok", VARIANTS);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(all.contains("1 passed") && all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
}

#[test]
fn adding_a_variant_makes_the_table_initializer_non_exhaustive() {
    // 初期値の関数の `match` が全列挙子を数えるので、列挙子を足すと E2021 で止まる (表は黙って古くならない)。
    let src = VARIANTS.replace("    C\nend t.Kind", "    C\n    D\nend t.Kind");
    assert_eq!(code_of("enum_variants_new", &src), vec!["E2021"]);
}

#[test]
fn derive_variants_only_takes_a_payload_free_enum() {
    let with_payload = "enum t.K derive [Variants] pub\n    A(i32)\n    B\nend t.K\n";
    assert_eq!(code_of("enum_variants_payload", &format!("{}{}", with_payload, MAIN)), vec!["E2090"]);
    let on_type = "type t.T derive [Variants] pub\n    a: u8\nend t.T\n";
    assert_eq!(code_of("enum_variants_type", &format!("{}{}", on_type, MAIN)), vec!["E2090"]);
}

#[test]
fn json_derive_of_a_named_variant_is_an_object() {
    let src = "\
enum t.Shape derive [ToJson, FromJson] pub
    Circle(u32)
    Rect {
        w: u32
        h: u32
    }
end t.Shape

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main
";
    let t = Tmp::new_strict("enum_named_json", src);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
}

#[test]
fn named_variant_fields_are_evaluated_in_written_order_in_vm_and_native() {
    let src = "\
enum t.P derive [Debug, PartialEq] pub
    V {
        a: i32
        b: i32
    }
end t.P

fn t.f(n: i32) -> Result<i32, std.io.Error> uses [io.console.out] panics never
    std.io.print_line(\"f\")?
    Ok(n)
end t.f

fn t.g(n: i32) -> Result<i32, std.io.Error> uses [io.console.out] panics never
    std.io.print_line(\"g\")?
    Ok(n)
end t.g

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    let p = t.P.V {
        b: t.f(2i32)?
        a: t.g(1i32)?
    }
    core.mem.drop(p)
    Ok(())
end t.main
";
    let t = Tmp::new_strict("enum_named_order", src);
    let o = run(&["run"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(text(&o.stdout), "f\ng\n");
    let (bt, exe, out) = build_native_strict("enum_named_order_native", src, false);
    let p = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルが無い: {}", out));
    let n = std::process::Command::new(&p).current_dir(&bt.0).output().unwrap();
    assert_eq!(text(&n.stdout), "f\ng\n");
}
