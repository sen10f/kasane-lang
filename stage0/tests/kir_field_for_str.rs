//! KIR → LLVM の下ろしの試験: フィールド経由の `for` (設計_KIR.md 28 章) と文字列 API (同 29 章)。
//!
//! どの試験も、`ksn run` (木走査) の標準出力と、`ksn build --release` で作ったネイティブの実行ファイルの
//! 標準出力と終了コードが一致することを確かめる。出力は `名前` と `ok` / `NG` の組で、`NG` が出たら失敗。

#![allow(dead_code, unused_imports)]

mod common;

use std::process::Command;

use common::*;

/// `ksn run` の出力と、ネイティブの実行ファイルの出力 (標準出力) を返す。どちらも終了コード 0 でなければ失敗。
fn run_and_native(name: &str, src: &str) -> (String, String) {
    let (t, found, out) = build_native_strict(name, src, true);
    let Some(p) = found else {
        panic!("ネイティブの実行ファイルが作れない (下ろせない形がある): {}", out);
    };
    let r = run(&["run"], &t.0);
    assert_eq!(r.status.code(), Some(0), "ksn run: {}{}", text(&r.stdout), text(&r.stderr));
    let n = Command::new(&p).current_dir(&t.0).output().unwrap();
    assert_eq!(n.status.code(), Some(0), "ネイティブ: {}{}", text(&n.stdout), text(&n.stderr));
    (text(&r.stdout), text(&n.stdout))
}

/// `run` と native の出力が同じで、`NG` が無く、`ok` が `want` 件あること。
fn assert_same_and_ok(name: &str, src: &str, want: usize) {
    let (r, n) = run_and_native(name, src);
    assert_eq!(r, n, "run と native の出力が違う");
    assert!(!n.lines().any(|l| l == "NG"), "NG が出た:\n{}", n);
    assert_eq!(n.lines().filter(|l| *l == "ok").count(), want, "ok の件数:\n{}", n);
}

// ---------------- フィールド経由の for ----------------

/// 構造体 (`t.Bag`) の Vec のフィールドを、`for` で `&self` / `&mut self` / 局所の参照から回す。
/// 要素は構造体 (`t.Item` は `String` を持つ)・`String`・`Vec`・`Copy` の構造体・`usize`。
const FIELD_SRC: &str = "type t.Bag\n    items: std.vec.Vec<t.Item>\n    names: std.vec.Vec<std.string.String>\n    subs: std.vec.Vec<std.vec.Vec<u32>>\n    pts: std.vec.Vec<t.Point>\n    nums: std.vec.Vec<usize>\n    inner: t.Inner\n    tot: u32\nend t.Bag\n\ntype t.Inner\n    names: std.vec.Vec<std.string.String>\nend t.Inner\n\ntype t.Item\n    name: std.string.String\n    n: u32\nend t.Item\n\ntype t.Point derive [Clone, Copy]\n    x: u32\n    y: u32\nend t.Point\n\nfn t.Bag.bump(self: &mut t.Bag) -> u32 uses [] panics never\n    for it in &mut self.items {\n        it.n = (core.num.Wrapping.new(it.n) + core.num.Wrapping.new(1u32)).get()\n    }\n    self.sum()\nend t.Bag.bump\n\nfn t.Bag.count_tot(self: &mut t.Bag) -> u32 uses [] panics never\n    for it in self.items.as_slice().iter() {\n        self.tot = (core.num.Wrapping.new(self.tot) + core.num.Wrapping.new(it.n)).get()\n    }\n    self.tot\nend t.Bag.count_tot\n\nfn t.Bag.inner_len(self: &t.Bag) -> usize uses [] panics never\n    let mut acc = core.num.Wrapping.new(0usize)\n    for s in self.inner.names.iter() {\n        acc = acc + core.num.Wrapping.new(s.len())\n    }\n    acc.get()\nend t.Bag.inner_len\n\nfn t.Bag.lens(self: &t.Bag) -> usize uses [] panics never\n    let mut acc = core.num.Wrapping.new(0usize)\n    for s in self.names.iter() {\n        acc = acc + core.num.Wrapping.new(s.len())\n    }\n    acc.get()\nend t.Bag.lens\n\nfn t.Bag.nums_sum(self: &t.Bag) -> usize uses [] panics never\n    let mut acc = core.num.Wrapping.new(0usize)\n    for n in self.nums.as_slice().iter() {\n        acc = acc + core.num.Wrapping.new(*n)\n    }\n    acc.get()\nend t.Bag.nums_sum\n\nfn t.Bag.px(self: &t.Bag) -> u32 uses [] panics never\n    let mut acc = core.num.Wrapping.new(0u32)\n    for d in self.pts.iter() {\n        let q = *d\n        acc = acc + core.num.Wrapping.new(q.x)\n    }\n    acc.get()\nend t.Bag.px\n\nfn t.Bag.sub_len(self: &t.Bag) -> usize uses [] panics never\n    let mut acc = core.num.Wrapping.new(0usize)\n    for v in &self.subs {\n        acc = acc + core.num.Wrapping.new(v.len())\n    }\n    acc.get()\nend t.Bag.sub_len\n\nfn t.Bag.sum(self: &t.Bag) -> u32 uses [] panics never\n    let mut acc = core.num.Wrapping.new(0u32)\n    for it in self.items.as_slice().iter() {\n        acc = acc + core.num.Wrapping.new(it.n)\n    }\n    acc.get()\nend t.Bag.sum\n\nfn t.Bag.ys(self: &t.Bag) -> u32 uses [] panics never\n    let mut acc = core.num.Wrapping.new(0u32)\n    for d in self.pts.iter() {\n        acc = acc + core.num.Wrapping.new(d.y)\n    }\n    acc.get()\nend t.Bag.ys\n\nfn t.bag() -> t.Bag uses [alloc] panics may\n    let i0 = std.vec.Vec.new()\n    let n0 = std.vec.Vec.new()\n    let s0 = std.vec.Vec.new()\n    let p0 = std.vec.Vec.new()\n    let u0 = std.vec.Vec.new()\n    let in0 = std.vec.Vec.new()\n    let inn = t.Inner {\n        names: in0\n    }\n    let z = 0u32\n    let mut b = t.Bag {\n        items: i0\n        names: n0\n        subs: s0\n        pts: p0\n        nums: u0\n        inner: inn\n        tot: z\n    }\n    core.mem.drop(b.items.push(t.Item {\n        name: t.mk_name(\"a\")\n        n: 3u32\n    }))\n    core.mem.drop(b.names.push(t.mk_name(\"abcd\")))\n    core.mem.drop(b.pts.push(t.Point {\n        x: 5u32\n        y: 6u32\n    }))\n    core.mem.drop(b.nums.push(7usize))\n    core.mem.drop(b.inner.names.push(t.mk_name(\"xy\")))\n    let mut sub = std.vec.Vec.new()\n    core.mem.drop(sub.push(1u32))\n    core.mem.drop(sub.push(2u32))\n    core.mem.drop(b.subs.push(sub))\n    b\nend t.bag\n\nfn t.check(name: &str, ok: bool) -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(name)?\n    if ok {\n        std.io.print_line(\"ok\")?\n    } else {\n        std.io.print_line(\"NG\")?\n    }\n    Ok(())\nend t.check\n\nfn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may\n    let mut b = t.bag()\n    t.check(\"sum\", b.sum() == 3u32)?\n    t.check(\"lens\", b.lens() == 4usize)?\n    t.check(\"sub_len\", b.sub_len() == 2usize)?\n    t.check(\"px\", b.px() == 5u32)?\n    t.check(\"ys\", b.ys() == 6u32)?\n    t.check(\"nums_sum\", b.nums_sum() == 7usize)?\n    t.check(\"inner_len\", b.inner_len() == 2usize)?\n    t.check(\"total_len\", t.total_len(&b) == 4usize)?\n    t.check(\"bump\", b.bump() == 4u32)?\n    t.check(\"sum_after_bump\", b.sum() == 4u32)?\n    t.check(\"count_tot\", b.count_tot() == 4u32)?\n    Ok(())\nend t.main\n\nfn t.mk_name(s: &str) -> std.string.String uses [alloc] panics may\n    std.string.String.from_str(s).unwrap()\nend t.mk_name\n\nfn t.total_len(b: &t.Bag) -> usize uses [] panics never\n    let mut acc = core.num.Wrapping.new(0usize)\n    for s in b.names.iter() {\n        acc = acc + core.num.Wrapping.new(s.len())\n    }\n    acc.get()\nend t.total_len\n";

#[test]
fn field_for_struct_string_vec_and_copy_elements_native_matches_run() {
    // 上の検査は 11 件。
    assert_same_and_ok("kff_field", FIELD_SRC, 11);
}

/// 反復中に同じ Vec を変える形 (`push`) は、ネイティブの実行ファイルを作らない (黙って作らない)。
/// 今は借用の検査 (E3010) が先に止める。下ろしの側の拒否 (E9040) も残っていれば、どちらかで止まればよい。
#[test]
fn field_for_body_that_mutates_the_iterated_vec_is_not_native() {
    let grow = "fn t.Bag.grow(self: &mut t.Bag) -> usize uses [alloc] panics may
    for _ in self.names.iter() {
        core.mem.drop(self.names.push(t.mk_name(\"z\")))
    }
    self.names.len()
end t.Bag.grow

fn t.total_len(b: &t.Bag)";
    let src = FIELD_SRC
        .replace("fn t.total_len(b: &t.Bag)", grow)
        .replace("    t.check(\"sum\", b.sum() == 3u32)?", "    core.check.eq(b.grow(), 0usize)\n    t.check(\"sum\", b.sum() == 3u32)?");
    let (_t, found, out) = build_native_strict("kff_grow", &src, true);
    assert!(found.is_none(), "反復中の変更がネイティブになった: {}", out);
    assert!(out.contains("E3010") || out.contains("E9040"), "止めた理由が出ていない: {}", out);
}

// ---------------- 文字列 API ----------------

/// 文字列 API の境界値。`rfind`、`split` / `chars` の `for` の形 (反復の列を `for` で数える)、既存の API の代表。
/// 値の反復子 (`let mut it = s.split(p)`) は下ろさない (`kir_native.rs` の試験が、インタプリタだけと固定している)。
const STR_SRC: &str = "fn t.chars_count(s: &str) -> usize uses [] panics never\n    let mut n = core.num.Wrapping.new(0usize)\n    for _ in s.chars() {\n        n = n + core.num.Wrapping.new(1usize)\n    }\n    n.get()\nend t.chars_count\n\nfn t.chars_for_count(s: &str) -> usize uses [] panics never\n    let mut n = core.num.Wrapping.new(0usize)\n    for _ in s.chars() {\n        n = n + core.num.Wrapping.new(1usize)\n    }\n    n.get()\nend t.chars_for_count\n\nfn t.chars_sum(s: &str) -> u32 uses [] panics never\n    let mut acc = core.num.Wrapping.new(0u32)\n    for c in s.chars() {\n        acc = acc + core.num.Wrapping.new(c.to_u32())\n    }\n    acc.get()\nend t.chars_sum\n\nfn t.check(name: &str, ok: bool) -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(name)?\n    if ok {\n        std.io.print_line(\"ok\")?\n    } else {\n        std.io.print_line(\"NG\")?\n    }\n    Ok(())\nend t.check\n\nfn t.fnd(s: &str, p: &str) -> usize uses [] panics never\n    match s.find(p) {\n        Some(i) => i\n        None => 99usize\n    }\nend t.fnd\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    t.check(\"rfind empty pattern\", t.rf(\"abc\", \"\") == 3usize)?\n    t.check(\"rfind last of several\", t.rf(\"abcabc\", \"bc\") == 4usize)?\n    t.check(\"rfind overlapping\", t.rf(\"aaa\", \"aa\") == 1usize)?\n    t.check(\"rfind at start\", t.rf(\"abc\", \"a\") == 0usize)?\n    t.check(\"rfind whole\", t.rf(\"abc\", \"abc\") == 0usize)?\n    t.check(\"rfind absent\", t.rf(\"abc\", \"x\") == 99usize)?\n    t.check(\"rfind longer pattern\", t.rf(\"abc\", \"abcd\") == 99usize)?\n    t.check(\"rfind empty in empty\", t.rf(\"\", \"\") == 0usize)?\n    t.check(\"split trailing sep\", t.split_count(\"a,b,\", \",\") == 3usize)?\n    t.check(\"split leading sep\", t.split_count(\",a\", \",\") == 2usize)?\n    t.check(\"split consecutive\", t.split_count(\",,\", \",\") == 3usize)?\n    t.check(\"split empty string\", t.split_count(\"\", \",\") == 1usize)?\n    t.check(\"split empty sep\", t.split_count(\"abc\", \"\") == 1usize)?\n    t.check(\"split longer sep\", t.split_count(\"abc\", \"abcd\") == 1usize)?\n    t.check(\"split two-char sep\", t.split_count(\"a::b\", \"::\") == 2usize)?\n    t.check(\"split piece lengths\", t.split_lens(\"a,bc,d\", \",\") == 4usize)?\n    t.check(\"split for trailing\", t.split_for_count(\"a,b,\", \",\") == 3usize)?\n    t.check(\"chars count utf8\", t.chars_count(\"aé日😀\") == 4usize)?\n    t.check(\"chars code sum\", t.chars_sum(\"aé日😀\") == 154_927u32)?\n    t.check(\"chars empty\", t.chars_count(\"\") == 0usize)?\n    t.check(\"chars ascii\", t.chars_sum(\"ab\") == 195u32)?\n    t.check(\"chars for count\", t.chars_for_count(\"aé日😀\") == 4usize)?\n    t.check(\"contains\", \"a,bc\".contains(\"bc\"))?\n    t.check(\"find\", t.fnd(\"a,bc,d\", \",\") == 1usize)?\n    Ok(())\nend t.main\n\nfn t.rf(s: &str, p: &str) -> usize uses [] panics never\n    match s.rfind(p) {\n        Some(i) => i\n        None => 99usize\n    }\nend t.rf\n\nfn t.split_count(s: &str, sep: &str) -> usize uses [] panics never\n    let mut n = core.num.Wrapping.new(0usize)\n    for _ in s.split(sep) {\n        n = n + core.num.Wrapping.new(1usize)\n    }\n    n.get()\nend t.split_count\n\nfn t.split_for_count(s: &str, sep: &str) -> usize uses [] panics never\n    let mut n = core.num.Wrapping.new(0usize)\n    for _ in s.split(sep) {\n        n = n + core.num.Wrapping.new(1usize)\n    }\n    n.get()\nend t.split_for_count\n\nfn t.split_lens(s: &str, sep: &str) -> usize uses [] panics never\n    let mut n = core.num.Wrapping.new(0usize)\n    for p in s.split(sep) {\n        n = n + core.num.Wrapping.new(p.len())\n    }\n    n.get()\nend t.split_lens\n";

#[test]
fn str_api_native_matches_run() {
    // 上の検査は 24 件。
    assert_same_and_ok("kff_str", STR_SRC, 24);
}
