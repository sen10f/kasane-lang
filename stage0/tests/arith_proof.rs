//! `panics never` の `+` / `-` の範囲の証明 (arith_proof.rs) と、`ksn fix` による `wrapping_*` の書き換え。

mod common;
use common::*;
use std::fs;

const SRC: &str = "fn t.last(xs: &[u8]) -> usize uses [] panics never
    if xs.is_empty() {
        return 0usize
    }
    xs.len().wrapping_sub(1usize)
end t.last

fn t.pred(x: u32, y: u32) -> u32 uses [] panics never
    if x >= 3u32 {
        let _a = y.wrapping_sub(3u32)
        x.wrapping_sub(3u32)
    } else {
        0u32
    }
end t.pred

fn t.up(xs: &[u8]) -> usize uses [] panics never
    let mut i = 0usize
    let mut acc = 0usize
    while i < xs.len() {
        acc = acc.wrapping_add(1usize)
        i = i.wrapping_add(1usize)
    }
    acc
end t.up

fn t.chain(n: u64) -> u64 uses [] panics never
    if n >= 10u64 {
        n.wrapping_sub(10u64).wrapping_add(97u64)
    } else {
        0u64
    }
end t.chain

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main
";

#[test]
fn fix_rewrites_only_proven_wrapping() {
    let t = Tmp::new_strict("arith_fix", SRC);
    // 証明できる `wrapping_*` は E4037 (`ksn fix` が直す)。
    let c = run(&["check"], &t.0);
    assert!(text(&c.stdout).contains("E4037") || text(&c.stderr).contains("E4037"), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["fix"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let out = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    // `v.len()` は呼ぶたびに値が変わりうるので項にしない (AR2)。
    assert!(out.contains("xs.len().wrapping_sub(1usize)"), "{}", out);
    assert!(out.contains("x - 3u32"), "{}", out);
    // 後ろに `.m(..)` が続く形は括弧で包む。
    assert!(out.contains("(n - 10u64).wrapping_add(97u64)"), "{}", out);
    assert!(out.contains("i = i + 1usize"), "{}", out);
    // 証明できないものはそのまま。
    assert!(out.contains("y.wrapping_sub(3u32)"), "{}", out);
    assert!(out.contains("acc.wrapping_add(1usize)"), "{}", out);
    assert_eq!(run(&["check"], &t.0).status.code(), Some(0));
    assert_eq!(run(&["fmt", "--check"], &t.0).status.code(), Some(0));
}

#[test]
fn proven_shapes_run_the_same_in_vm_and_native() {
    let src = "fn t.pred(x: u32) -> u32 uses [] panics never
    if x >= 3u32 {
        x - 3u32
    } else {
        0u32
    }
end t.pred

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.pred.test_both
    core.check.eq(t.pred(10u32), 7u32)
    core.check.eq(t.pred(2u32), 0u32)
end t.pred.test_both
";
    let t = Tmp::new_strict("arith_run", src);
    let o = run(&["test", "--both"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    // AR4: 証明した `-` は KIR に下ろせ (木走査へ退避せず)、LLVM でも走る。
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(all.contains("bundle fallback 0") && !all.contains("falling back"), "{}", all);
    // 信頼のビルド (--release) は検算器が溢れないことを確かめ直したうえで証明書を出す。
    let b = run(&["build", "--release"], &t.0);
    assert_eq!(b.status.code(), Some(0), "{}{}", text(&b.stdout), text(&b.stderr));
    assert!(t.0.join("kasane.cert").exists());
}
