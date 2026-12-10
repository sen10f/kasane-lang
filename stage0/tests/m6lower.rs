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
