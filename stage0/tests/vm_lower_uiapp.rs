//! `()` のフィールドを持つ構造体 (`ui.app.App` の `model: ()`) を KIR に下ろす。
//! 幅 0 の欄は配置から外し、読みは `()`、代入・リテラルは値を評価して捨てる (`kir_lower_agg.rs` の `unit_fields`)。
//! 木走査・VM・ネイティブの出力が一致し、VM が木走査へ退避しないことを確かめる。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

const SRC: &str = r#"type t.App
    model: ()
    items: std.vec.Vec<u64>
    frame: u64
end t.App

fn t.App.apply(self: &mut t.App, m: ()) -> () uses [alloc] panics never
    self.model = m
    match self.items.push(self.frame) {
        Ok(_) => ()
        Err(_) => ()
    }
    self.frame = (core.num.Wrapping.new(self.frame) + core.num.Wrapping.new(1u64)).get()
end t.App.apply

fn t.App.get(self: &t.App) -> () uses [] panics never
    self.model
end t.App.get

fn t.App.new(model: ()) -> t.App uses [] panics never
    t.App {
        model: model
        items: std.vec.Vec.new()
        frame: 0u64
    }
end t.App.new

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut a = t.App.new(())
    a.apply(())
    a.apply(a.get())
    let mut b = t.App.new(())
    b.model = ()
    b.frame = 7u64
    core.mem.drop(a.model)
    core.check.eq(a.items.len(), 2usize)
    core.check.eq(a.frame, 2u64)
    core.check.eq(b.frame, 7u64)
    std.io.print_line("end")?
    Ok(())
end t.main
"#;

#[test]
fn unit_field_struct_agrees_across_tree_vm_and_native() {
    let t = Tmp::new("vm_lower_uiapp", SRC);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    assert_eq!(text(&tree.stdout), "end\n");
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が木走査へ退避した: {}", vm_err);
    assert_eq!(vm.status.code(), tree.status.code());
    assert_eq!(text(&vm.stdout), text(&tree.stdout));
    assert_eq!(vm_err, text(&tree.stderr));
    let (bt, exe, out) = build_native_strict("vm_lower_uiapp_native", SRC, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), tree.status.code());
    assert_eq!(text(&nat.stdout), text(&tree.stdout));
}

/// derive [PartialEq] の比較: 末尾でない `()` の欄を飛ばして、残りの欄を配置と組にする。
const EQ_SRC: &str = r#"type t.K derive [PartialEq]
    n: u64
end t.K

type t.P derive [PartialEq]
    z: ()
    k: t.K
    m: u64
end t.P

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let a = t.P { z: (), k: t.K { n: 1u64 }, m: 5u64 }
    let b = t.P { z: (), k: t.K { n: 2u64 }, m: 5u64 }
    let c = t.P { z: (), k: t.K { n: 1u64 }, m: 5u64 }
    if a == b {
        std.io.print_line("eq")?
    } else {
        std.io.print_line("ne")?
    }
    if a == c {
        std.io.print_line("eq")?
    } else {
        std.io.print_line("ne")?
    }
    Ok(())
end t.main
"#;

#[test]
fn unit_field_partial_eq_agrees_across_tree_vm_and_native() {
    let t = Tmp::new("vm_lower_uiapp_eq", EQ_SRC);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    assert_eq!(text(&tree.stdout), "ne
eq
");
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が木走査へ退避した: {}", vm_err);
    assert_eq!(vm.status.code(), tree.status.code());
    assert_eq!(text(&vm.stdout), text(&tree.stdout));
    assert_eq!(vm_err, text(&tree.stderr));
    let (bt, exe, out) = build_native_strict("vm_lower_uiapp_eq_native", EQ_SRC, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), tree.status.code());
    assert_eq!(text(&nat.stdout), text(&tree.stdout));
}
