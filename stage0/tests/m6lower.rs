//! 段 5 M6 の前段 (w/m6lower): バンドルをやめると E9040 になる形を LLVM に下ろせるようにした分の確かめ。
//! どれも `ksn test --both` で VM と機械語の結果が一致する (下ろせなければ E9040 の失敗になる)。

#![allow(dead_code, unused_imports)]

mod common;

use common::{run, text, Tmp};

/// `Result` で終わるテスト: `Ok` なら通り、`Err` ならそのテストだけが失敗する (どちらも VM と同じ)。
#[test]
fn a_test_ending_in_a_result_value_passes_or_fails_like_the_vm() {
    let src = "fn t.main() -> () uses [] panics never
end t.main

fn t.ok() -> Result<(), u8> uses [] panics never
    Ok(())
end t.ok

fn t.bad() -> Result<(), u8> uses [] panics never
    Err(7u8)
end t.bad

fn t.some() -> Option<u8> uses [] panics never
    Some(1u8)
end t.some

test t.main.test_ok
    t.ok()
end t.main.test_ok

test t.main.test_bad
    t.bad()
end t.main.test_bad

test t.main.test_some
    t.some()
end t.main.test_some
";
    let t = Tmp::new("m6_result_test", src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{}{}", out, text(&o.stderr));
    assert!(out.contains("2 passed; 1 failed"), "{}", out);
    assert!(out.contains("t.main.test_ok ... ok (both: llvm)"), "{}", out);
    assert!(out.contains("t.main.test_some ... ok (both: llvm)"), "{}", out);
    assert!(out.contains("t.main.test_bad ... FAILED"), "{}", out);
    assert!(!out.contains("E9040"), "{}", out);
}

/// `String` の `==` は、参照を外した式 (`*n`)・参照の欄 (`p.name`) でも読むだけで比べる (所有を移さない)。
#[test]
fn string_equality_through_a_reference_or_a_field_lowers() {
    let src = "type t.P pub
    name: std.string.String
    n: u32
end t.P

fn t.main() -> () uses [] panics never
end t.main

fn t.has(v: &std.vec.Vec<std.string.String>, probe: &std.string.String) -> bool uses [] panics never
    match v.get(0usize) {
        Some(n) => *n == *probe
        None => false
    }
end t.has

fn t.named(p: &t.P, probe: &std.string.String) -> bool uses [] panics never
    p.name == *probe
end t.named

test t.main.test_string_eq
    let probe = std.string.String.from_str(\"ab\")?
    let mut v: std.vec.Vec<std.string.String> = std.vec.Vec.new()
    v.push(std.string.String.from_str(\"ab\")?)?
    core.check.eq(t.has(&v, &probe), true)
    let p = t.P {
        name: std.string.String.from_str(\"ab\")?
        n: 1u32
    }
    core.check.eq(t.named(&p, &probe), true)
    let q = std.string.String.from_str(\"zz\")?
    core.check.eq(t.named(&p, &q), false)
    core.check.eq(p.name != q, true)
end t.main.test_string_eq
";
    let t = Tmp::new("m6_string_eq", src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains("ok (both: llvm)"), "{}", out);
}

/// 局所の構造体の `Vec` の欄への添字 (`bag.items[i]`) は機械語に下りる。
#[test]
fn indexing_a_vec_field_of_a_local_struct_lowers() {
    let src = "type t.Bag
    items: alloc.vec.Vec<u32, std.alloc.System>
    n: u32
end t.Bag

fn t.fill(count: u32) -> alloc.vec.Vec<u32, std.alloc.System>
    let mut v: alloc.vec.Vec<u32, std.alloc.System> = alloc.vec.Vec.new(std.alloc.SYSTEM)
    let mut i = 0u32
    while i < count {
        core.mem.drop(v.push(i))
        i = i + 1u32
    }
    v
end t.fill

fn t.main() -> () uses [] panics never
end t.main

test t.main.test_bag
    let mut bag = t.Bag { items: t.fill(2u32), n: 7u32 }
    core.mem.drop(bag.items.push(9u32))
    core.check.eq(bag.items.len(), 3usize)
    core.check.eq(bag.items[2usize], 9u32)
end t.main.test_bag
";
    let t = Tmp::new("m6_vec_field_index", src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains("t.main.test_bag ... ok (both: llvm)"), "{}", out);
}

/// `Vec<Option<u8>>` の `std.json.to_string`: 総称の中で `Some(x)` で取り出した `&Option<u8>` の `to_json` の型引数が決まる。
#[test]
fn json_of_a_vec_of_options_lowers() {
    let src = "fn t.main() -> () uses [] panics never
end t.main

test t.main.test_json
    let mut v: std.vec.Vec<Option<u8>> = std.vec.Vec.new()
    v.push(Some(1u8))?
    v.push(None)?
    let s = std.json.to_string(&v)?
    core.check.eq(s.as_str(), \"[1,null]\")
end t.main.test_json
";
    let t = Tmp::new("m6_json_options", src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains("t.main.test_json ... ok (both: llvm)"), "{}", out);
}

/// 総称の戻り値の欄 (`p.swap().first` の `A`) への `core.check.eq` と、`spawn` の本体 (FnOnce) が `&id` で取り込みの値の番地を取る形。
#[test]
fn check_eq_on_generic_fields_and_a_spawn_body_taking_the_address_of_a_capture_lower() {
    let src = "type t.Pair[A, B] derive [Debug, Clone, Copy, PartialEq]
    first: A
    second: B
end t.Pair

fn t.Pair.swap[A, B](self: t.Pair<A, B>) -> t.Pair<B, A>
    t.Pair { first: self.second, second: self.first }
end t.Pair.swap

fn t.worker(id: u32) -> std.thread.JoinHandle<(), std.alloc.System> uses [alloc, thread] panics may
    let spawned = std.thread.spawn(
        std.alloc.SYSTEM,
        fn() -> () capture [move id] {
            let mut s = alloc.string.String.new(std.alloc.SYSTEM)
            core.mem.drop(alloc.fmt.write(&mut s, &id))
            core.check.eq(s.len() > 0usize, true)
        },
    )
    spawned
end t.worker

fn t.main() -> () uses [] panics never
end t.main

test t.main.test_generic
    let p = t.Pair { first: 1u32, second: true }
    let q = p.swap()
    core.check.eq(q.first, true)
    core.check.eq(q.second, 1u32)
end t.main.test_generic

test t.main.test_spawn
    t.worker(7u32).join()
end t.main.test_spawn
";
    let t = Tmp::new("m6_generic_eq_spawn", src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains("t.main.test_generic ... ok (both: llvm)"), "{}", out);
    assert!(out.contains("t.main.test_spawn ... ok (both: llvm)"), "{}", out);
}

/// 128 ビットの `checked_*` / `successor` / `Option<i128>` の値 (`match`・`unwrap`・`is_some`) は、溢れの境界で VM と機械語が一致する。
/// `Option` のペイロードは `{ v: i128 }` の包み (`wide128`) で運ぶ。期待値は Rust の `checked_*` と同じ。
#[test]
fn checked_128_bit_ops_agree_at_the_overflow_edges_in_vm_and_native() {
    let cases: &[(&str, &str, &str, &str)] = &[
        // (名前、受け手、引数、期待 (`Some(..)` / `None`))。名前の頭 `u` は符号なし、`_` の前が演算。
        ("add_max", "core.num.i128.MAX", "1i128", "None"),
        ("add_ok", "core.num.i128.MAX", "-1i128", "Some(170141183460469231731687303715884105726i128)"),
        ("add_min", "core.num.i128.MIN", "-1i128", "None"),
        ("sub_min", "core.num.i128.MIN", "1i128", "None"),
        ("sub_ok", "0i128", "core.num.i128.MAX", "Some(-170141183460469231731687303715884105727i128)"),
        ("sub_neg", "core.num.i128.MAX", "-1i128", "None"),
        ("mul_ok", "-3i128", "7i128", "Some(-21i128)"),
        ("mul_big", "100000000000000000000i128", "100000000000000000000i128", "None"),
        ("mul_m1_min", "-1i128", "core.num.i128.MIN", "None"),
        ("mul_min_m1", "core.num.i128.MIN", "-1i128", "None"),
        ("mul_zero", "0i128", "core.num.i128.MIN", "Some(0i128)"),
        ("div_zero", "5i128", "0i128", "None"),
        ("div_min", "core.num.i128.MIN", "-1i128", "None"),
        ("div_ok", "-7i128", "2i128", "Some(-3i128)"),
        ("rem_ok", "-7i128", "2i128", "Some(-1i128)"),
        ("rem_zero", "5i128", "0i128", "None"),
        ("uadd_max", "core.num.u128.MAX", "1u128", "None"),
        ("uadd_ok", "5u128", "6u128", "Some(11u128)"),
        ("usub_under", "5u128", "6u128", "None"),
        ("usub_ok", "6u128", "5u128", "Some(1u128)"),
        ("umul_big", "core.num.u128.MAX", "2u128", "None"),
        ("umul_ok", "100000000000u128", "100000000000u128", "Some(10000000000000000000000u128)"),
        ("udiv_zero", "5u128", "0u128", "None"),
        ("udiv_ok", "100u128", "7u128", "Some(14u128)"),
    ];
    let mut src = String::from("fn t.main() -> () uses [] panics never\nend t.main\n");
    for (name, a, b, want) in cases {
        let method = match name.trim_start_matches('u').split('_').next().unwrap() {
            "add" => "checked_add",
            "sub" => "checked_sub",
            "mul" => "checked_mul",
            "div" => "checked_div",
            _ => "checked_rem",
        };
        src.push_str(&format!("\ntest t.main.test_{name}\n    let a = {a}\n    core.check.eq(a.{method}({b}), {want})\nend t.main.test_{name}\n"));
    }
    // 値の取り出し (`match`・`unwrap`・`is_some`) と、`successor` の溢れ。
    src.push_str(
        "\ntest t.main.test_unwrap\n    let a = 40i128\n    let s = a.checked_add(2i128)\n    core.check.is_true(s.is_some())\n    core.check.eq(s.unwrap(), 42i128)\n    match a.checked_sub(50i128) {\n        Some(v) => core.check.eq(v, -10i128)\n        None => core.check.is_true(false)\n    }\nend t.main.test_unwrap\n\n\
         test t.main.test_successor\n    let m = core.num.u128.MAX\n    core.check.eq(m.successor(), None)\n    let i = 1i128\n    core.check.eq(i.successor(), Some(2i128))\nend t.main.test_successor\n",
    );
    let t = Tmp::new("m6_checked_128", &src);
    let o = run(&["test", "--both"], &t.0);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{}{}", out, text(&o.stderr));
    assert!(out.contains(&format!("{} passed; 0 failed", cases.len() + 2)), "{}", out);
    assert_eq!(out.matches("(both: llvm)").count(), cases.len() + 2, "{}", out);
}
