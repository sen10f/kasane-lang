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
