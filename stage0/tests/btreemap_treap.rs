//! `BtreeMap` (アリーナの上の treap、O(log n)) を、整列した `Vec` の参照と乱数の操作で突き合わせる。
//! 木走査・VM・ネイティブ (debug と release) の出力が一致することを見る。

mod common;
use common::*;

const SRC: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut b = std.collections.BtreeMap.new()
    let mut r: std.vec.Vec<u64> = std.vec.Vec.new()
    let mut s = 88_172_645_463_325_252u64
    let mut bad = core.num.Wrapping.new(0u32)
    let mut n = core.num.Wrapping.new(0u32)
    while n.get() < 6000u32 {
        s = s ^ (core.num.Wrapping.new(s) << 13u32).get()
        s = s ^ (core.num.Wrapping.new(s) >> 7u32).get()
        s = s ^ (core.num.Wrapping.new(s) << 17u32).get()
        let k = s % 300u64
        let op = (core.num.Wrapping.new(s) >> 20u32).get() % 3u64
        let mut pos = 0usize
        let mut eq = false
        while pos < r.len() {
            match r.get(pos) {
                Some(x) => if *x < k {
                    pos = (core.num.Wrapping.new(pos) + core.num.Wrapping.new(1usize)).get()
                } else {
                    if *x == k {
                        eq = true
                    }
                    break
                }
                None => break
            }
        }
        if op < 2u64 {
            match b.insert(k, (core.num.Wrapping.new(k) * core.num.Wrapping.new(3u64)).get()) {
                Ok(old) => if (old is Some(_)) != eq {
                    bad = bad + core.num.Wrapping.new(1u32)
                }
                Err(_) => {
                    bad = bad + core.num.Wrapping.new(1u32)
                }
            }
            if !eq {
                core.mem.drop(r.insert(pos, k))
            }
        } else {
            let got = b.remove(&k)
            if (got is Some(_)) != eq {
                bad = bad + core.num.Wrapping.new(1u32)
            }
            if eq {
                core.mem.drop(r.remove(pos))
            }
        }
        if n.get() % 25u32 == 0u32 && !t.same(&b, &r) {
            bad = bad + core.num.Wrapping.new(1u32)
        }
        n = n + core.num.Wrapping.new(1u32)
    }
    if !t.same(&b, &r) {
        bad = bad + core.num.Wrapping.new(1u32)
    }
    let mut inside = core.num.Wrapping.new(0usize)
    for (_k, _v) in b.range(&100u64, &200u64) {
        inside = inside + core.num.Wrapping.new(1usize)
    }
    let mut expect = core.num.Wrapping.new(0usize)
    let mut j = core.num.Wrapping.new(0usize)
    while j.get() < r.len() {
        match r.get(j.get()) {
            Some(x) => if *x >= 100u64 && *x < 200u64 {
                expect = expect + core.num.Wrapping.new(1usize)
            }
            None => {
            }
        }
        j = j + core.num.Wrapping.new(1usize)
    }
    core.check.eq(inside.get(), expect.get())
    core.check.eq(bad.get(), 0u32)
    core.check.eq(b.len() > 50usize, true)
    core.mem.drop(std.io.print_line("ok"))
    Ok(())
end t.main

fn t.same(b: &std.collections.BtreeMap<u64, u64>, r: &std.vec.Vec<u64>) -> bool uses [] panics never
    if b.len() != r.len() {
        return false
    }
    let mut i = core.num.Wrapping.new(0usize)
    for (k, v) in b.iter() {
        match r.get(i.get()) {
            Some(x) => {
                let v9 = core.num.Wrapping.new(*x)
                let w9 = (v9 * core.num.Wrapping.new(3u64)).get()
                if *x != *k || *v != w9 {
                    return false
                }
            }
            None => return false
        }
        i = i + core.num.Wrapping.new(1usize)
    }
    i.get() == r.len()
end t.same
"#;

#[test]
fn btreemap_matches_sorted_vec_reference() {
    let out = agree_with_interpreter("bt_treap", SRC);
    assert_eq!(out.trim(), "ok");
}

#[test]
fn btreemap_treap_tree_engine() {
    let t = Tmp::new("bt_treap_tree", SRC);
    let o = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(text(&o.stdout).trim(), "ok");
}
