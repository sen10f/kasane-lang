//! 段 5 D3 後半 (退避の解消): 下ろせるようにした形が、木走査・VM・ネイティブで同じ出力になり、VM が木走査へ退避しないこと。
//!
//! - 引数が `&str` のクロージャの本体で `a.len()` (引数に種類を結び付ける)。
//! - `panics never` の関数が使う定数 `&(3i32 + 4i32)` (両辺が整数リテラルで溢れない算術)。
//! - 所有物を持つ `Option` の `map` / `unwrap_or` (局所を移し、使わない側を 1 回だけ解放する。Drop の出力の回数で見る)。
//! - 参照型の定数・static (`static X: &u32 = &10u32`・`const Y: &i32 = &(3i32 + 4i32)`) の読みと、定数のスライスの `A.len()`。
//! - `self: &S<T>` を持つ総称関数を経路 `t.expose(&s, fn ..)` で呼び、クロージャごとに単相化する。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

fn three_way(name: &str, src: &str, want: &str) {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "{}: VM が木走査へ退避した: {}", name, vm_err);
    assert_eq!(vm.status.code(), tree.status.code(), "{}: 終了コード", name);
    assert_eq!(text(&vm.stdout), want, "{}: VM の標準出力", name);
    assert_eq!(text(&tree.stdout), want, "{}: 木走査の標準出力", name);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("{}: ネイティブの実行ファイルがない: {}", name, out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), tree.status.code(), "{}: ネイティブの終了コード", name);
    assert_eq!(text(&nat.stdout), want, "{}: ネイティブの出力", name);
}

#[test]
fn closure_str_param_len() {
    three_way("s5d3_str_param", STR_PARAM, "5\n");
}

#[test]
fn const_literal_arith_in_panics_never() {
    three_way("s5d3_const_arith", CONST_ARITH, "7\n");
}

#[test]
fn ref_consts_and_statics() {
    three_way("s5d3_ref_consts", REF_CONSTS, "10 7 2\n");
}

const REF_CONSTS: &str = r#"const t.A: &[i32] = &[1i32, 2i32]

static t.X: &u32 = &10u32

const t.Y: &i32 = &(3i32 + 4i32)

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    if *t.X == 10u32 && *t.Y == 7i32 && t.A.len() == 2usize {
        std.io.print_line("10 7 2")?
    }
    Ok(())
end t.main
"#;

#[test]
fn method_like_generic_with_closure() {
    three_way("s5d3_expose", EXPOSE, "7\n");
}

#[test]
fn owned_option_map_and_unwrap_or() {
    let src = include_str!("data/check_ok/d3_fix_rows_ok.ksn");
    three_way("s5d3_fix_rows", src, "uwor some 3\nuwor none 1\nmap some 4\nmap none\n");
}

const STR_PARAM: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let mut n = 0usize
    let f = fn(a: &str, c: &mut usize) -> () capture [] {
        *c = a.len()
    }
    f("hello", &mut n)
    if n == 5usize {
        std.io.print_line("5")?
    }
    Ok(())
end t.main
"#;

const CONST_ARITH: &str = r#"const t.Y: &i32 = &(3i32 + 4i32)

fn t.get() -> i32 uses [] panics never
    *t.Y
end t.get

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    if t.get() == 7i32 {
        std.io.print_line("7")?
    }
    Ok(())
end t.main
"#;

const EXPOSE: &str = r#"type t.Secret[T]
    v: T
end t.Secret

fn t.expose[T, R, F: core.ops.FnOnce<(&T,), R, E, P>, E: uses, P: panics](self: &t.Secret<T>, f: F) -> R uses [E] panics P
    f(&self.v)
end t.expose

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let s = t.Secret {
        v: 7u32
    }
    let r = t.expose(
        &s,
        fn(v: &u32) -> u32 capture [] {
            *v
        },
    )
    if r == 7u32 {
        std.io.print_line("7")?
    }
    Ok(())
end t.main
"#;
