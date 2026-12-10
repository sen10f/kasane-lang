//! 列挙型への参照の `match` / `if let` で束縛した Vec / String のペイロード (`E.V(bytes)` の `bytes: &Vec<u8>`) が
//! KIR に下りること (`bytes.as_slice()` / `bytes.len()` / `s.as_str()`)。木走査・VM・ネイティブの出力が一致し、
//! VM が木走査へ退避しない (`vm engine skipped` が出ない) ことを確かめる。元は ui/kasane/widgets の `TextInput.on_event`。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

const SRC: &str = r#"enum t.Ev pub
    Text(std.vec.Vec<u8>)
    Name(std.string.String)
    Tick(usize)
end t.Ev

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut v = std.vec.Vec.new()
    v.push(3u8).unwrap()
    v.push(4u8).unwrap()
    let a = t.Ev.Text(v)
    let b = t.Ev.Name(std.string.String.from_str("hello").unwrap())
    let c = t.Ev.Tick(9usize)
    core.check.eq(t.on(&a), 9usize)
    core.check.eq(t.on(&b), 5usize)
    core.check.eq(t.on(&c), 9usize)
    core.check.eq(t.text_len(&a), 7usize)
    core.check.eq(t.text_len(&c), 0usize)
    std.io.print_line("end")?
    Ok(())
end t.main

fn t.on(ev: &t.Ev) -> usize uses [] panics never
    match ev {
        t.Ev.Text(bytes) => {
            let w9 = core.num.Wrapping.new(t.sum(bytes.as_slice()))
            (w9 + core.num.Wrapping.new(bytes.len())).get()
        }
        t.Ev.Name(s) => s.as_str().len()
        t.Ev.Tick(k) => *k
    }
end t.on

fn t.sum(s: &[u8]) -> usize uses [] panics never
    let mut n = core.num.Wrapping.new(0usize)
    let mut i = 0usize
    while i < s.len() {
        if let Some(v) = s.get(i) {
            n = n + core.num.Wrapping.new(usize.from_u8(*v))
        }
        i = i + 1usize
    }
    n.get()
end t.sum

fn t.text_len(ev: &t.Ev) -> usize uses [] panics never
    if let t.Ev.Text(bytes) = ev {
        t.sum(bytes.as_slice())
    } else {
        0usize
    }
end t.text_len
"#;

#[test]
fn ref_enum_vec_payload_agrees_across_tree_vm_and_native() {
    let t = Tmp::new("vm_lower_asslice", SRC);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が木走査へ退避した: {}", vm_err);
    assert_eq!(vm.status.code(), Some(0), "VM: {}{}", text(&vm.stdout), vm_err);
    assert_eq!(text(&vm.stdout), text(&tree.stdout));
    assert_eq!(vm_err, text(&tree.stderr));
    let (bt, exe, out) = build_native_strict("vm_lower_asslice_native", SRC, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), Some(0), "ネイティブ: {}{}", text(&nat.stdout), text(&nat.stderr));
    assert_eq!(text(&nat.stdout), text(&tree.stdout));
    assert_eq!(text(&tree.stdout), "end\n");
}

/// 可変参照越しの束縛への代入 (`*s = ..`): 古いヘッダを解放してから新しいヘッダを書く (8ad5a34a より前と同じ)。
const SET_SRC: &str = r#"enum t.Ev pub
    Text(std.vec.Vec<u8>)
    Name(std.string.String)
    Tick(usize)
end t.Ev

fn t.set(ev: &mut t.Ev) -> () uses [alloc] panics may
    match ev {
        t.Ev.Text(bytes) => {
            *bytes = std.vec.Vec.new()
            bytes.push(7u8).unwrap()
        }
        t.Ev.Name(s) => {
            *s = std.string.String.from_str("world").unwrap()
        }
        t.Ev.Tick(_) => {
        }
    }
end t.set

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut v = std.vec.Vec.new()
    v.push(3u8).unwrap()
    v.push(4u8).unwrap()
    let mut a = t.Ev.Text(v)
    let mut b = t.Ev.Name(std.string.String.from_str("hello").unwrap())
    t.set(&mut a)
    t.set(&mut b)
    match a {
        t.Ev.Text(x) => core.check.eq(x.len(), 1usize)
        t.Ev.Name(_) => {
        }
        t.Ev.Tick(_) => {
        }
    }
    match b {
        t.Ev.Name(s) => std.io.print_line(s.as_str())?
        t.Ev.Text(_) => {
        }
        t.Ev.Tick(_) => {
        }
    }
    Ok(())
end t.main
"#;

#[test]
fn store_through_ref_enum_vec_payload_agrees_across_tree_vm_and_native() {
    let t = Tmp::new("vm_lower_asslice_set", SET_SRC);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}{}", text(&tree.stdout), text(&tree.stderr));
    assert_eq!(text(&tree.stdout), "world
");
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "VM が木走査へ退避した: {}", vm_err);
    assert_eq!(vm.status.code(), Some(0), "VM: {}{}", text(&vm.stdout), vm_err);
    assert_eq!(text(&vm.stdout), text(&tree.stdout));
    assert_eq!(vm_err, text(&tree.stderr));
    let (bt, exe, out) = build_native_strict("vm_lower_asslice_set_native", SET_SRC, true);
    let exe = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルがない: {}", out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!(nat.status.code(), Some(0), "ネイティブ: {}{}", text(&nat.stdout), text(&nat.stderr));
    assert_eq!(text(&nat.stdout), text(&tree.stdout));
}
