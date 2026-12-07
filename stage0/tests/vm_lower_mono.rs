//! 単相化 (`kir_lower_mono.rs`) の穴を塞いだ入力が、木走査・VM・ネイティブで同じ出力になることを確かめる。
//!
//! - 効果のパラメータ (`uses` / `panics`) を `::<..>` で明示した呼び出し (`t.spin::<never>`、`t.run::<u32, []>`)。効果は値の形を変えないので消す。
//! - `Option<&&str>` を返す単相化 (`alloc.arena.Arena.get<&str, System>`、`Vec<&str>.get`)。`&str` の値 (`fat`) の番地を `bref` で持つ。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

/// 木走査・VM・ネイティブ (release) の標準出力・標準エラー・終了コードが一致し、VM が木走査へ退避していないことを確かめる。
fn three_way(name: &str, src: &str) -> String {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が木走査へ退避した: {}", vm_err);
    assert_eq!(text(&vm.stdout), text(&tree.stdout), "{}: VM と木走査の標準出力が違う", name);
    assert_eq!(vm_err, text(&tree.stderr), "{}: VM と木走査の標準エラーが違う", name);
    assert_eq!(vm.status.code(), tree.status.code(), "{}: VM と木走査の終了コードが違う", name);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(text(&nat.stdout), text(&tree.stdout), "{}: ネイティブと木走査の標準出力が違う", name);
    assert_eq!(nat.status.code(), tree.status.code(), "{}: ネイティブと木走査の終了コードが違う", name);
    text(&tree.stdout)
}

#[test]
fn explicit_panics_param_is_erased() {
    three_way("mono_panics_param", include_str!("data/check_ok/generic_recur_panics_var_stack_ok.ksnl"));
}

#[test]
fn explicit_uses_param_is_erased() {
    let out = three_way("mono_uses_param", USES);
    assert_eq!(out, "ok\n");
}

#[test]
fn arena_get_of_static_str() {
    let out = three_way("mono_arena_str", include_str!("data/check_ok/arena_static_str_handle_ok.ksnl"));
    assert_eq!(out, "ok\n");
}

#[test]
fn option_ref_ref_str_some_and_none() {
    let out = three_way("mono_opt_ref_str", REF_STR);
    assert_eq!(out, "hi\nhi\nnone\n");
}

const USES: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.check.eq(t.run::<u32, []>(2u32), 2u32)
    std.io.print_line("ok")?
    Ok(())
end t.main

fn t.run[T, E: uses](x: T) -> T uses [E] panics never
    x
end t.run
"#;

const REF_STR: &str = r#"const t.GREET: &'static str = "hi"

enum t.E derive [Debug, Clone, Copy, PartialEq, From] pub
    Alloc(alloc.alloc.AllocError)
    Io(std.io.Error)
end t.E

fn t.main() -> Result<(), t.E> uses [alloc, io.console.out] panics never
    let mut a = alloc.arena.Arena.new(std.alloc.SYSTEM)
    let h: alloc.arena.Handle<&'static str> = a.insert(t.GREET)?
    match a.get(h) {
        Some(s) => std.io.print_line(*s)?
        None => std.io.print_line("none")?
    }
    let mut v: std.vec.Vec<&'static str> = std.vec.Vec.new()
    v.push(t.GREET)?
    match v.get(0usize) {
        Some(s) => std.io.print_line(*s)?
        None => std.io.print_line("none")?
    }
    match v.get(3usize) {
        Some(s) => std.io.print_line(*s)?
        None => std.io.print_line("none")?
    }
    Ok(())
end t.main
"#;
