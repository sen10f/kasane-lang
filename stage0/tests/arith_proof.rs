//! `panics never` の `+` / `-` の範囲の証明 (arith_proof.rs) と、`ksn fix` による `wrapping_*` の書き換え。

mod common;
use common::*;
use std::fs;

const SRC: &str = "fn t.chain(n: u64) -> u64 uses [] panics never\n    if n >= 10u64 {\n        n.wrapping_sub(10u64).wrapping_add(97u64)\n    } else {\n        0u64\n    }\nend t.chain\n\nfn t.last(xs: &[u8]) -> usize uses [] panics never\n    if xs.is_empty() {\n        return 0usize\n    }\n    xs.len().wrapping_sub(1usize)\nend t.last\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n\nfn t.pred(x: u32, y: u32) -> u32 uses [] panics never\n    if x >= 3u32 {\n        let _a = y.wrapping_sub(3u32)\n        x.wrapping_sub(3u32)\n    } else {\n        0u32\n    }\nend t.pred\n\nfn t.up(xs: &[u8]) -> usize uses [] panics never\n    let mut i = 0usize\n    let mut acc = 0usize\n    while i < xs.len() {\n        acc = acc.wrapping_add(1usize)\n        i = i + 1usize\n    }\n    acc\nend t.up\n";

#[test]
fn fix_rewrites_only_proven_wrapping() {
    let t = Tmp::new_strict("arith_fix", SRC);
    // 証明できる `wrapping_*` は E4037 (`ksn fix` が直す)。
    let c = run(&["check"], &t.0);
    assert!(text(&c.stdout).contains("E4037") || text(&c.stderr).contains("E4037"), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["fix"], &t.0);
    // 直せない E2093 が残るので終了コードは 1。
    assert_eq!(o.status.code(), Some(1), "{}{}", text(&o.stdout), text(&o.stderr));
    let out = fs::read_to_string(t.0.join("src").join("t.ksn")).unwrap();
    // 証明できる `wrapping_*` だけを素の `+` / `-` に直す。示せないもの (`v.len()` は呼ぶたびに値が変わりうるので項にしない (AR2)・
    // 条件で守られない `y - 3`・更新ばかりの `acc`) は、意図が読めないので Wrapping へ機械的に書き換えず `wrapping_*` のまま残す (w/ovf)。
    assert!(out.contains("xs.len().wrapping_sub(1usize)"), "{}", out);
    assert!(out.contains("x - 3u32"), "{}", out);
    // 後ろに `.m(..)` が続く形は括弧で包む。
    assert!(out.contains("(n - 10u64).wrapping_add(97u64)") || out.contains("n - 10u64 + 97u64") || out.contains("(core.num.Wrapping.new(n - 10u64)"), "{}", out);
    assert!(out.contains("i = i + 1usize"), "{}", out);
    // 証明できないものはそのまま (E2093 が残る)。
    assert!(out.contains("y.wrapping_sub(3u32)"), "{}", out);
    assert!(out.contains("acc.wrapping_add(1usize)"), "{}", out);
    let c2 = run(&["check"], &t.0);
    assert!(text(&c2.stdout).contains("E2093"), "{}", text(&c2.stdout));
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
    assert!(!all.contains("E9040"), "{}", all);
    // 信頼のビルド (--release) は検算器が溢れないことを確かめ直したうえで証明書を出す。
    let b = run(&["build", "--release"], &t.0);
    assert_eq!(b.status.code(), Some(0), "{}{}", text(&b.stdout), text(&b.stderr));
    assert!(t.0.join("kasane.cert").exists());
}

/// w/ovf2: `for i in core.iter.range(a, b)` の `i + 1`・`b'0'` のバイトリテラルの守りからの `c - b'0'`・`i < j` からの `j - 1` は、
/// 前段 (arith_proof) が示し、KIR の検算器 (K12) が同じ事実を確かめ直す (--release で証明書が出る)。
#[test]
fn range_loop_byte_literal_and_lt_guard_proofs_lower_and_run() {
    let src = "fn t.next(n: usize) -> usize uses [] panics never
    let mut s = 0usize
    for i in core.iter.range(0usize, n) {
        s = i + 1usize
    }
    s
end t.next

fn t.digit(c: u8) -> u8 uses [] panics never
    if c >= b'0' && c <= b'9' {
        return c - b'0'
    }
    0u8
end t.digit

fn t.back(i0: usize, j0: usize) -> usize uses [] panics never
    let i = i0
    let mut j = j0
    if i < j {
        j = j - 1usize
    }
    j
end t.back

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.next.test_both
    core.check.eq(t.next(3usize), 3usize)
    core.check.eq(t.digit(b'7'), 7u8)
    core.check.eq(t.digit(b'x'), 0u8)
    core.check.eq(t.back(1usize, 5usize), 4usize)
end t.next.test_both
";
    let t = Tmp::new_strict("arith_w_ovf2", src);
    let o = run(&["test", "--both"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(!all.contains("E4004") && !all.contains("E9040"), "{}", all);
    let b = run(&["build", "--release"], &t.0);
    assert_eq!(b.status.code(), Some(0), "{}{}", text(&b.stdout), text(&b.stderr));
    assert!(t.0.join("kasane.cert").exists());
}

/// 検算器 (K12) が SSA の値で追えない形 (閉包が触る名前) では前段が事実を作らない: E4037 も内部エラー (E9072) も出ず、`wrapping_*` のまま通る。
#[test]
fn names_touched_by_a_closure_make_no_facts() {
    let src = "fn t.cap(i: u8, n: u8) -> u8 uses [] panics never\n    let g = fn(x: u8) -> u8 capture [move i] {\n        (core.num.Wrapping.new(x) + core.num.Wrapping.new(i)).get()\n    }\n    if i < n {\n        core.mem.drop(g(1u8))\n        (core.num.Wrapping.new(i) + core.num.Wrapping.new(1u8)).get()\n    } else {\n        0u8\n    }\nend t.cap\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(t.cap(1u8, 2u8))\n    Ok(())\nend t.main\n";
    let t = Tmp::new_strict("arith_closure", src);
    let o = run(&["check"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", all);
    assert!(!all.contains("E4037") && !all.contains("E9072"), "{}", all);
}

/// 同じく、中断する関数 (`uses [suspend]`) は枠に値を移すので証明しない。
#[test]
fn suspending_functions_make_no_facts() {
    let src = "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n\nfn t.s(i: u8, n: u8) -> u8 uses [suspend] panics never\n    std.task.yield_now()\n    if i < n {\n        (core.num.Wrapping.new(i) + core.num.Wrapping.new(1u8)).get()\n    } else {\n        0u8\n    }\nend t.s\n";
    let t = Tmp::new_strict("arith_suspend", src);
    let o = run(&["check"], &t.0);
    let all = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert!(!all.contains("E4037") && !all.contains("E9072"), "{}", all);
}
