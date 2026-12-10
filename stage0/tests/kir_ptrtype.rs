//! 段 5 の型つきの Ptr: 下ろしの後の型づけ (`kir_ptrtype`) と検算器 (`ptrcheck`) の結びつき。
//! `&str` / スライスの `fat` は ptr の欄が型つき (`ptr#k`)。`field` の結果・`ptr.add` の結果が型を持ち、
//! 添字 < 長さの分岐の本体で読むバイトの読み出しが区域の表で検算を通る (型なしの Ptr の命令にならない)。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

const SRC: &str = "fn t.count(s: &str, b: u8) -> u32 uses [] panics never
    let mut n = core.num.Wrapping.new(0u32)
    for c in s.as_bytes().iter() {
        if *c == b {
            n = n + core.num.Wrapping.new(1u32)
        }
    }
    n.get()
end t.count

fn t.sum(xs: &[i32]) -> i32 uses [] panics never
    let mut n = core.num.Wrapping.new(0i32)
    for x in xs.iter() {
        n = n + core.num.Wrapping.new(*x)
    }
    n.get()
end t.sum

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    core.check.eq(t.count(\"banana\", 97u8), 3u32)
    Ok(())
end t.main
";

fn kir(t: &Tmp, f: &str) -> String {
    let o = run(&["kir", f], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    text(&o.stdout)
}

/// 関数 `f` の本体 (`fn f` から `end f` まで)。
fn body<'a>(s: &'a str, f: &str) -> &'a str {
    let a = s.find(&format!("\nfn {} key=", f)).expect("関数がない");
    let b = s[a..].find(&format!("\nend {}\n", f)).expect("end がない");
    &s[a..a + b]
}

#[test]
fn byte_slice_loop_is_typed() {
    let t = Tmp::new("kir_ptrtype_bytes", SRC);
    let s = kir(&t, "t.count");
    // fat は ptr の欄が型つき。
    assert!(s.contains("struct fat size=16 align=8 {ptr:ptr#1@0 len:usize@8}"), "{}", s);
    assert!(s.contains("area#1 elems u8 8"), "{}", s);
    let b = body(&s, "t.count");
    // field の結果・ptr.add の結果が型つき、読みは型つきの番地から。型なしへ忘れる bitcast・型なしからの bitcast は無い。
    assert!(b.contains(": ptr#1 = field"), "{}", b);
    assert!(b.contains("= ptr.add"), "{}", b);
    assert!(!b.contains(": ptr = ptr.add") && !b.contains("bitcast"), "{}", b);
}

#[test]
fn slices_of_other_elements_get_their_own_fat() {
    let t = Tmp::new("kir_ptrtype_i32", SRC);
    let s = kir(&t, "t.sum");
    // 要素の型ごとに fat を分ける (`fat<i32>`)。要素の列の区域は要素の型ごと。
    assert!(s.contains("struct fat<i32> size=16 align=8 {ptr:ptr#"), "{}", s);
    assert!(s.contains(" elems i32 8"), "{}", s);
    let b = body(&s, "t.sum");
    assert!(!b.contains(": ptr = ptr.add") && !b.contains("bitcast"), "{}", b);
}

const CUT_SRC: &str = "fn t.cut(xs: &[u8], a: usize, b: usize) -> usize uses [] panics never
    match xs.sub(a, b) {
        Some(part) => part.len()
        None => 0usize
    }
end t.cut

fn t.starts(s: &str) -> bool uses [] panics never
    s.starts_with(\"ab\")
end t.starts

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    core.check.eq(t.cut(\"banana\".as_bytes(), 1usize, 3usize), 2usize)
    core.check.eq(t.starts(\"abc\"), true)
    Ok(())
end t.main
";

#[test]
fn slice_cut_and_prefix_test_are_typed() {
    let t = Tmp::new("kir_ptrtype_cut", CUT_SRC);
    let s = kir(&t, "t.cut");
    // sub: a ≤ b ≤ len の分岐の中の ptr.add と b - a の組。型なしへ忘れる・作る bitcast は無い。
    let b = body(&s, "t.cut");
    assert!(!b.contains("bitcast") && !b.contains(": ptr = ptr.add"), "{}", b);
    let s = kir(&t, "t.starts");
    let b = body(&s, "t.starts");
    assert!(!b.contains(": ptr = ptr.add"), "{}", b);
}
