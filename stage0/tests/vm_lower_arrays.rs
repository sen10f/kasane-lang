//! 配列・スライスの下ろしの穴を埋めた入力が、木走査・VM・ネイティブで同じ出力になることを確かめる。
//!
//! - `sub` の要素が集成体 (`&str` の `fat`、構造体) のとき: 以前は「sub の要素の型 agg#N は段階 1 の対象外」で VM が木走査へ退避していた。
//! - `tests/data/str_ext.ksn` (`parts.sub(0usize, 0usize)`) も同じ穴で退避していた。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

/// 木走査・VM・ネイティブ (release) の標準出力・標準エラー・終了コードを比べ、木走査の標準出力を返す。
fn three_way(name: &str, src: &str) -> String {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=vm"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("E9040"), "VM が木走査へ退避した: {}", vm_err);
    assert_eq!(vm.status.code(), tree.status.code(), "VM: {}{}", text(&vm.stdout), vm_err);
    assert_eq!(vm_err, text(&tree.stderr), "{}: VM と木走査の標準エラーが違う", name);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), tree.status.code(), "ネイティブ: {}{}", text(&nat.stdout), text(&nat.stderr));
    let tree_out = text(&tree.stdout);
    assert_eq!(text(&vm.stdout), tree_out, "{}: VM と木走査の出力が違う", name);
    assert_eq!(text(&nat.stdout), tree_out, "{}: ネイティブと木走査の出力が違う", name);
    tree_out
}

#[test]
fn sub_of_aggregate_elements_runs_on_the_vm_and_natively() {
    let out = three_way("vm_lower_arrays_sub", SUB_AGG);
    assert_eq!(out, "\nsub ok\n");
}

#[test]
fn str_ext_runs_on_the_vm_and_natively() {
    let out = three_way("vm_lower_arrays_str_ext", include_str!("data/str_ext.ksn"));
    assert_eq!(out.trim(), "str ext ok");
}

const SUB_AGG: &str = r#"type t.P
    x: u32
    y: u32
end t.P

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let parts = ["a", "bb", "", "ccc"]
    match parts.sub(1usize, 3usize) {
        Some(mid) => {
            core.check.eq(mid.len(), 2usize)
            core.check.eq(mid[0usize], "bb")
            std.io.print_line(mid[1usize])?
        }
        None => std.io.print_line("none")?
    }
    core.check.eq(parts.sub(3usize, 9usize).is_none(), true)
    let ps = [t.p(1u32, 2u32), t.p(3u32, 4u32), t.p(5u32, 6u32)]
    match ps.sub(1usize, 3usize) {
        Some(s) => {
            core.check.eq(s.len(), 2usize)
            core.check.eq(s[1usize].y, 6u32)
            core.check.eq(s[0usize].x, 3u32)
        }
        None => core.check.eq(1u8, 2u8)
    }
    std.io.print_line("sub ok")?
    Ok(())
end t.main

fn t.p(x: u32, y: u32) -> t.P uses [] panics never
    t.P {
        x: x
        y: y
    }
end t.p
"#;

/// 配列を要素に持つ配列の `sub` (レビューの指摘): 局所の配列は要素 `[u8; 3]` を fat (16 バイト) で並べるのに、
/// sub が要素の幅を 3 として部分の先頭を計算し、VM は不正なメモリアクセス、ネイティブは SIGSEGV になっていた。
/// 要素の幅が置き場で食い違うので下ろさず、VM は理由付きで退避し、ネイティブ (release) は E9040 にする。
#[test]
fn sub_of_nested_array_is_refused_not_miscomputed() {
    let t = Tmp::new("vm_lower_arrays_sub_nested", SUB_NESTED);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(vm_err.contains("E9040") && vm_err.contains("sub の要素が配列"), "VM が理由付きで拒まない: {}{}", text(&vm.stdout), vm_err);
    let b = run(&["build", "--release"], &t.0);
    let out = text(&b.stdout) + &text(&b.stderr);
    assert!(!b.status.success() && out.contains("E9040") && out.contains("sub の要素が配列"), "ネイティブが E9040 にならない: {}", out);
}

const SUB_NESTED: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let aa = [[1u8, 2u8, 3u8], [4u8, 5u8, 6u8], [7u8, 8u8, 9u8]]
    match aa.sub(1usize, 3usize) {
        Some(s) => {
            let r = s[1usize]
            core.check.eq(r[2usize], 9u8)
            std.io.print_line("aa ok")?
        }
        None => std.io.print_line("none")?
    }
    Ok(())
end t.main
"#;

// ---- 配列の写し (意味の基準 V1): 局所の配列を値として読む所はすべて写しになり、木走査・VM・ネイティブで Rust と同じ値になる ----
// 以前は 3 実行系とも局所の配列の写しが記憶を共有していた (`let mut a = x; a[0] = 9` で `x[0]` も 9)。

/// 印字の補助 (各入力の末尾に付ける)。
const SHOW: &str = r#"
fn t.show(k: &str, v: u64) -> () uses [alloc, io.console.out] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(k))
    core.mem.drop(s.push_str("="))
    core.mem.drop(s.push_u64(v))
    core.mem.drop(std.io.print_line(s.as_str()))
end t.show
"#;

fn copy_case(name: &str, body: &str, want: &str) {
    let src = format!("{}{}", body, SHOW);
    let out = three_way(name, &src);
    assert_eq!(out.split_whitespace().collect::<Vec<_>>().join(" "), want, "{}", name);
}

/// let・代入・`[e; N]` の写し (sem2/array_alias の p01・p14)。
#[test]
fn array_copy_let_and_assign() {
    copy_case(
        "arr_copy_let",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut x = [1u64, 2u64, 3u64]
    let mut a = x
    a[0usize] = 9u64
    t.show("a0", a[0usize])
    t.show("x0", x[0usize])
    let b = x
    x[1usize] = 7u64
    t.show("b1", b[1usize])
    let r = [5u64; 3]
    let mut q = r
    q[2usize] = 0u64
    t.show("r2", r[2usize])
    t.show("q2", q[2usize])
    let mut c = [0u64, 0u64, 0u64]
    t.show("c0", c[0usize])
    c = x
    x[0usize] = 4u64
    t.show("c0", c[0usize])
    c[2usize] = 8u64
    t.show("x2", x[2usize])
    Ok(())
end t.main
"#,
        "a0=9 x0=1 b1=2 r2=5 q2=0 c0=0 c0=1 x2=3",
    );
}

/// ループの中の写し (p05): 周ごとに新しい写しで、前の周の書き込みが残らない。代入で運ぶ値は前の周の値。
#[test]
fn array_copy_in_loops() {
    copy_case(
        "arr_copy_loop",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let base = [0u64, 0u64, 0u64]
    for _i in core.iter.range(0u64, 3u64) {
        let mut c = base
        c[0usize] = c[0usize] + 1u64
        t.show("c0", c[0usize])
    }
    t.show("base0", base[0usize])
    let mut acc = [0u64, 0u64]
    let mut k = 0u64
    while k < 3u64 {
        let prev = acc
        acc[0usize] = acc[0usize] + 1u64
        t.show("prev0", prev[0usize])
        k = k + 1u64
    }
    let mut p = [1u64, 2u64]
    let mut q = [3u64, 4u64]
    let mut n = 0u64
    while n < 3u64 {
        let tmp = p
        p = q
        q = tmp
        n = n + 1u64
    }
    t.show("p0", p[0usize])
    t.show("q0", q[0usize])
    Ok(())
end t.main
"#,
        "c0=1 c0=1 c0=1 base0=0 prev0=0 prev0=1 prev0=2 p0=3 q0=1",
    );
}

/// `capture [move x]` (p08) と `for v in x` (p09) は写しを持つ / 回す。
#[test]
fn array_copy_capture_and_for() {
    copy_case(
        "arr_copy_cap_for",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut x = [1u64, 2u64, 3u64]
    let c = fn() -> u64 capture [move x] {
        x[0usize]
    }
    x[0usize] = 9u64
    t.show("c", c())
    t.show("x0", x[0usize])
    let mut y = [1u64, 2u64, 3u64]
    for v in y {
        y[2usize] = 100u64
        t.show("v", v)
    }
    t.show("y2", y[2usize])
    Ok(())
end t.main
"#,
        "c=1 x0=9 v=1 v=2 v=3 y2=100",
    );
}

/// `&mut` での借用は写さない (p11): 借用を通した書き込みは元に届き、先に取った写しには届かない。
#[test]
fn array_borrow_is_not_copied() {
    copy_case(
        "arr_copy_borrow",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut x = [1u64, 2u64, 3u64]
    let y = x
    t.set(&mut x)
    t.show("x0", x[0usize])
    t.show("y0", y[0usize])
    let z = x
    let r = &mut x
    r[1usize] = 8u64
    t.show("x1", x[1usize])
    t.show("z1", z[1usize])
    Ok(())
end t.main

fn t.set(r: &mut [u64; 3]) -> () uses [] panics may
    r[0usize] = 9u64
end t.set
"#,
        "x0=9 y0=1 x1=8 z1=2",
    );
}

/// 構造体の欄の配列 (p02 系): 構造体の写し、欄の取り出し `let a = s.arr`、欄への代入 `s.arr = x`、
/// 番地を持たない局所の欄への添字の書き込み (以前は欄の写しへ書いて捨てていた)。
#[test]
fn array_copy_struct_fields() {
    copy_case(
        "arr_copy_field",
        r#"type t.S derive [Clone, Copy]
    arr: [u64; 3]
    n: u64
end t.S

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let s1 = t.S { arr: [1u64, 2u64, 3u64], n: 0u64 }
    let mut s2 = s1
    s2.arr[0usize] = 9u64
    t.show("s2a0", s2.arr[0usize])
    t.show("s1a0", s1.arr[0usize])
    let mut a = s1.arr
    a[1usize] = 8u64
    t.show("a1", a[1usize])
    t.show("s1a1", s1.arr[1usize])
    let mut x = [1u64, 2u64, 3u64]
    let s3 = t.S { arr: x, n: s2.n }
    x[0usize] = 9u64
    t.show("s3a0", s3.arr[0usize])
    let mut s4 = s3
    s4.arr = x
    x[0usize] = 4u64
    t.show("s4a0", s4.arr[0usize])
    let mut k = 0u64
    let mut sum = 0u64
    while k < 3u64 {
        s4.arr[1usize] = k
        let c = s4.arr
        sum = sum + c[1usize]
        k = k + 1u64
    }
    t.show("sum", sum)
    t.show("x0", x[0usize])
    Ok(())
end t.main
"#,
        "s2a0=9 s1a0=1 a1=8 s1a1=2 s3a0=1 s4a0=9 sum=3 x0=4",
    );
}

/// 配列の配列の要素に局所の配列を入れる (`[x, y]`・`[x; 2]`): 要素は入れたときの写しで、あとで `x` を変えても変わらない。
#[test]
fn array_copy_into_nested_elements() {
    copy_case(
        "arr_copy_nested",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut x = [1u64, 2u64]
    let y = [3u64, 4u64]
    let m = [x, y]
    let z = [x; 2]
    x[0usize] = 9u64
    t.show("m00", t.at(&m, 0usize))
    t.show("m10", t.at(&m, 1usize))
    t.show("z10", t.at(&z, 1usize))
    t.show("x0", x[0usize])
    Ok(())
end t.main

fn t.at(g: &[[u64; 2]; 2], i: usize) -> u64 uses [] panics never
    if let Some(row) = g.get(i) {
        if let Some(c) = row.get(0usize) {
            return *c
        }
    }
    0u64
end t.at
"#,
        "m00=1 m10=3 z10=1 x0=9",
    );
}

/// 配列の配列を丸ごと写す形と、要素を値で取り出す形は、局所の配列が要素を `{ptr, len}` で並べるので正しく写せない。
/// 黙って中の配列を共有せず、VM は理由付きで退避し、ネイティブ (release) は E9040 にする。
#[test]
fn nested_array_copy_is_refused_not_shared() {
    let src = format!(
        "{}{}",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let aa = [[1u64, 2u64], [3u64, 4u64]]
    let bb = aa
    t.show("n", u64.from_usize(bb.len()))
    Ok(())
end t.main
"#,
        SHOW
    );
    let t = Tmp::new("arr_copy_nested_refused", &src);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(vm_err.contains("E9040") && vm_err.contains("配列の配列の写し"), "VM が理由付きで拒まない: {}{}", text(&vm.stdout), vm_err);
    let b = run(&["build", "--release"], &t.0);
    let out = text(&b.stdout) + &text(&b.stderr);
    assert!(!b.status.success() && out.contains("E9040"), "ネイティブが E9040 にならない: {}", out);
}

/// 参照外し `*r` で読む配列も写しになる (`let a = *r`・`y = *r`・`capture [&x]` の中の `*x`・`&[T; N]` の引数の `*p`)。
/// 以前は VM・ネイティブで元と記憶を共有し (`a[0] = 9` で `x[0]` も 9)、`&[T; N]` の引数の `*p` は下ろしの内部 panic だった。
#[test]
fn array_copy_through_deref() {
    copy_case(
        "arr_copy_deref",
        r#"fn t.median(p: &[u64; 3]) -> u64 uses [] panics may
    let mut c = *p
    c[0usize] = 0u64
    c[0usize] + c[1usize]
end t.median

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut x = [1u64, 2u64, 3u64]
    let r = &x
    let mut a = *r
    a[0usize] = 9u64
    t.show("a0", a[0usize])
    t.show("x0", x[0usize])
    let pm = &mut x
    let mut b = *pm
    b[1usize] = 8u64
    t.show("x1", x[1usize])
    t.show("b1", b[1usize])
    let r2 = &x
    let mut y = [0u64, 0u64, 0u64]
    y = *r2
    y[0usize] = 5u64
    t.show("x0", x[0usize])
    let c = fn() -> u64 capture [&x] {
        let mut q = *x
        q[1usize] = 70u64
        q[1usize] + x[1usize]
    }
    t.show("c", c())
    t.show("x1", x[1usize])
    let m = [9u64, 1u64, 5u64]
    t.show("med", t.median(&m))
    t.show("m0", m[0usize])
    Ok(())
end t.main
"#,
        "a0=9 x0=1 x1=2 b1=8 x0=1 c=72 x1=2 med=1 m0=9",
    );
}

/// 大きな配列の写し (要素 20 万個)。以前は集成体として丸ごと読み書きしたので、VM はスロットの上限で退避し、
/// ネイティブ (release) は不正な LLVM IR で E9040 になっていた。いまは小さなループで写す。
#[test]
fn large_array_copy() {
    copy_case(
        "arr_copy_large",
        r#"fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut x = [0u64; 200000]
    let mut i = 0u64
    let mut s = 0u64
    while i < 3u64 {
        let mut c = x
        c[1usize] = i
        x[0usize] = x[0usize] + 1u64
        s = s + c[0usize] + c[1usize] + c[199999usize]
        i = i + 1u64
    }
    t.show("s", s)
    t.show("x1", x[1usize])
    Ok(())
end t.main
"#,
        "s=6 x1=0",
    );
}

/// 入れ子の欄の配列への書き込み (`o.inner.arr[i] = v`・`&mut self` のメソッドの中の `self.inner.arr[i] = v`・`r.inner.arr[i]`)。
#[test]
fn array_nested_field_writes() {
    copy_case(
        "arr_nested_field_writes",
        r#"type t.S derive [Clone, Copy]
    arr: [u64; 3]
    k: u64
end t.S

type t.O derive [Clone, Copy]
    inner: t.S
end t.O

fn t.S.set0(self: &mut t.S) -> () uses [] panics may
    self.arr[0usize] = 60u64
end t.S.set0

fn t.O.set1(self: &mut t.O) -> () uses [] panics may
    self.inner.arr[1usize] = 61u64
    self.inner.k = 9u64
end t.O.set1

fn t.put(r: &mut t.O) -> () uses [] panics may
    r.inner.arr[2usize] = 62u64
end t.put

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut s = t.S { arr: [1u64, 2u64, 3u64], k: 0u64 }
    s.set0()
    t.show("s0", s.arr[0usize])
    let mut o = t.O { inner: s }
    let r = &mut o
    r.inner.arr[0usize] = 50u64
    t.show("o0", o.inner.arr[0usize])
    t.put(&mut o)
    t.show("o2", o.inner.arr[2usize])
    o.set1()
    t.show("o1", o.inner.arr[1usize])
    t.show("k", o.inner.k)
    o.inner.arr[2usize] = 5u64
    t.show("o2", o.inner.arr[2usize])
    t.show("s2", s.arr[2usize])
    Ok(())
end t.main
"#,
        "s0=60 o0=50 o2=62 o1=61 k=9 o2=5 s2=3",
    );
}

/// 木走査の出力が Rust の意味の値 `want` になることを見る (VM・ネイティブが下ろせない形。既定の `ksn run` もこの木走査へ退避する)。
fn gap_case(name: &str, body: &str, want: &str) {
    let src = format!("{}{}", body, SHOW);
    let t = Tmp::new(name, &src);
    for args in [&["run", "--engine=vm"][..], &["run"][..]] {
        let o = run(args, &t.0);
        assert_eq!(o.status.code(), Some(0), "{:?}: {}{}", args, text(&o.stdout), text(&o.stderr));
        assert_eq!(text(&o.stdout).split_whitespace().collect::<Vec<_>>().join(" "), want, "{}: {:?}", name, args);
    }
}

/// 木走査: 配列の中の構造体の欄の配列への書き込み (`os[1].inner.arr[0] = v`)、`&mut self` のメソッドの中の
/// `self.inner.arr[1] = v` と `self.inner.arr.sort()`、添字を通る受け手のメソッド (`ss[0].arr.reverse()`)。
/// 配列を値として読むと写すようにしたとき、場所の土台まで値として読んで写しへ書き、黙って消えていた。
#[test]
fn nested_field_array_places() {
    gap_case(
        "nested_field_places",
        r#"type t.I derive [Clone, Copy]
    arr: [u64; 3]
end t.I

type t.O derive [Clone, Copy]
    inner: t.I
    k: u64
end t.O

fn t.O.bump(self: &mut t.O) -> () uses [] panics may
    self.inner.arr[1usize] = 60u64
end t.O.bump

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut o = t.O { inner: t.I { arr: [3u64, 2u64, 1u64] }, k: 0u64 }
    let mut a = o.inner.arr
    a[0usize] = 9u64
    t.show("o0", o.inner.arr[0usize])
    let mut os = [o, o]
    let mut d = os[0usize].inner.arr
    d[0usize] = 4u64
    t.show("os00", os[0usize].inner.arr[0usize])
    os[1usize].inner.arr[0usize] = 5u64
    t.show("os10", os[1usize].inner.arr[0usize])
    t.show("os00", os[0usize].inner.arr[0usize])
    o.bump()
    t.show("ob1", o.inner.arr[1usize])
    Ok(())
end t.main
"#,
        "o0=3 os00=3 os10=5 os00=3 ob1=60",
    );
}

/// 参照の先・添字の要素の配列の欄を受け手にするメソッド (`self.arr.sort()`、`self.inner.arr.reverse()`、`ss[i].arr.reverse()`、`&self` の `contains`) は、
/// 欄を枠の領域へ写して受け手にし、`&mut` なら呼び出しのあとに書き戻す (参照から要素の列は作れない)。VM・ネイティブとも期待値と一致する。
#[test]
fn array_field_method_receivers_through_a_reference_run() {
    let src = format!(
        "{}{}",
        r#"type t.I derive [Clone, Copy]
    arr: [u64; 3]
    k: u64
end t.I

type t.O derive [Clone, Copy]
    inner: t.I
end t.O

fn t.I.srt(self: &mut t.I) -> () uses [] panics never
    self.arr.sort()
end t.I.srt

fn t.I.has(self: &t.I, x: u64) -> bool uses [] panics never
    self.arr.contains(&x)
end t.I.has

fn t.O.rev(self: &mut t.O) -> () uses [] panics never
    self.inner.arr.reverse()
end t.O.rev

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut o = t.I { arr: [3u64, 2u64, 1u64], k: 7u64 }
    o.srt()
    t.show("srt0", o.arr[0usize])
    t.show("srt2", o.arr[2usize])
    t.show("k", o.k)
    if o.has(2u64) {
        t.show("has", 1u64)
    }
    let mut ss = [t.I { arr: [9u64, 5u64, 7u64], k: 1u64 }, t.I { arr: [4u64, 8u64, 6u64], k: 2u64 }]
    ss[1usize].arr.reverse()
    t.show("ss10", ss[1usize].arr[0usize])
    t.show("ss12", ss[1usize].arr[2usize])
    t.show("ss00", ss[0usize].arr[0usize])
    ss[0usize].arr.sort()
    t.show("ss00b", ss[0usize].arr[0usize])
    let mut w = t.O { inner: t.I { arr: [1u64, 2u64, 3u64], k: 0u64 } }
    w.rev()
    t.show("w0", w.inner.arr[0usize])
    Ok(())
end t.main
"#,
        SHOW
    );
    let out = three_way("array_field_method_recv", &src);
    assert_eq!(out, "srt0=1\nsrt2=3\nk=7\nhas=1\nss10=6\nss12=4\nss00=9\nss00b=5\nw0=3\n");
}
