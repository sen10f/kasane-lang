//! `panics never` の `+` / `-` の範囲の証明 (arith_proof.rs) と、`ksn fix` による `wrapping_*` の書き換え。

mod common;
use common::*;
use std::fs;

const SRC: &str = "fn t.chain(n: u64) -> u64 uses [] panics never\n    if n >= 10u64 {\n        let v29 = core.num.Wrapping.new(n)\n        (v29 - core.num.Wrapping.new(10u64) + core.num.Wrapping.new(97u64)).get()\n    } else {\n        0u64\n    }\nend t.chain\n\nfn t.last(xs: &[u8]) -> usize uses [] panics never\n    if xs.is_empty() {\n        return 0usize\n    }\n    (core.num.Wrapping.new(xs.len()) - core.num.Wrapping.new(1usize)).get()\nend t.last\n\nfn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n\nfn t.pred(x: u32, y: u32) -> u32 uses [] panics never\n    if x >= 3u32 {\n        let _a = (core.num.Wrapping.new(y) - core.num.Wrapping.new(3u32)).get()\n        (core.num.Wrapping.new(x) - core.num.Wrapping.new(3u32)).get()\n    } else {\n        0u32\n    }\nend t.pred\n\nfn t.up(xs: &[u8]) -> usize uses [] panics never\n    let mut i = 0usize\n    let mut acc = core.num.Wrapping.new(0usize)\n    while i < xs.len() {\n        acc = acc + core.num.Wrapping.new(1usize)\n        i = i + 1usize\n    }\n    acc.get()\nend t.up\n";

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
    assert!(out.contains("(core.num.Wrapping.new(xs.len()) - core.num.Wrapping.new(1usize)).get()"), "{}", out);
    assert!(out.contains("x - 3u32"), "{}", out);
    // 後ろに `.m(..)` が続く形は括弧で包む。
    assert!(out.contains("(core.num.Wrapping.new(n - 10u64) + core.num.Wrapping.new(97u64)).get()"), "{}", out);
    assert!(out.contains("i = i + 1usize"), "{}", out);
    // 証明できないものはそのまま。
    assert!(out.contains("(core.num.Wrapping.new(y) - core.num.Wrapping.new(3u32)).get()"), "{}", out);
    assert!(out.contains("(core.num.Wrapping.new(acc) + core.num.Wrapping.new(1usize)).get()"), "{}", out);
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
