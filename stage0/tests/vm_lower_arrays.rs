//! 配列・スライスの下ろしの穴を埋めた入力が、木走査・VM・ネイティブで同じ出力になることを確かめる。
//!
//! - `sub` の要素が集成体 (`&str` の `fat`、構造体) のとき: 以前は「sub の要素の型 agg#N は段階 1 の対象外」で VM が木走査へ退避していた。
//! - `tests/data/str_ext.ksnl` (`parts.sub(0usize, 0usize)`) も同じ穴で退避していた。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

/// 木走査・VM・ネイティブ (release) の標準出力・標準エラー・終了コードを比べ、木走査の標準出力を返す。
fn three_way(name: &str, src: &str) -> String {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が木走査へ退避した: {}", vm_err);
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
    let out = three_way("vm_lower_arrays_str_ext", include_str!("data/str_ext.ksnl"));
    assert_eq!(out.trim(), "str ext ok");
}

const SUB_AGG: &str = r#"type t.P
    x: u32
    y: u32
end t.P

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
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
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    assert_eq!(text(&tree.stdout).trim(), "aa ok");
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(vm_err.contains("vm engine skipped") && vm_err.contains("sub の要素が配列"), "VM が理由付きで拒まない: {}{}", text(&vm.stdout), vm_err);
    let b = run(&["build", "--release"], &t.0);
    let out = text(&b.stdout) + &text(&b.stderr);
    assert!(!b.status.success() && out.contains("E9040") && out.contains("sub の要素が配列"), "ネイティブが E9040 にならない: {}", out);
}

const SUB_NESTED: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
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
