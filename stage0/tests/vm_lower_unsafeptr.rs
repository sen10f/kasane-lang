//! `unsafe` の中の生ポインタ (`core.ptr.null_mut` / `cast` / `add` / `from_mut` / `read` / `write`) を持つパッケージを、
//! VM が木走査へ退避せずに走らせ、木走査と同じ結果 (標準出力・標準エラー・終了コード) になることを確かめる。
//! null 参照とピン (`from_mut` の値) の幅を越える読み書きは、VM も木走査と同じ文言の panic (101) で止まる (`Ins::PtrCheck`)。
//! ピンが 2 つ以上できうる形と、ピンのポインタを残したまま指す先の型を変える `cast` は、VM が理由を出して木走査へ退避させる。
//! ネイティブはこれらを検査しない (null は SIGSEGV、ピンの外はそのまま読み書きする) ので、成功する入力だけネイティブと比べる。

#[allow(dead_code, unused_imports)]
mod common;

use common::{run, text, Tmp, TOML};
use std::fs;
use std::process::Command;

/// 番地 (`0x...`) は実行ごとに違うので伏せる。
fn mask(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '0' && it.peek() == Some(&'x') {
            it.next();
            while it.peek().is_some_and(|d| d.is_ascii_hexdigit()) {
                it.next();
            }
            out.push_str("0x_");
        } else {
            out.push(c);
        }
    }
    out
}

/// 木走査と VM を比べる。`native` なら、release のネイティブとも標準出力・終了コードを比べる。木走査の (終了コード, 標準エラー) を返す。
fn tree_vs_vm(name: &str, src: &str, native: bool) -> (Option<i32>, String) {
    let t = Tmp::new(name, src);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\n\n[dependencies]", 1)).unwrap();
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "{}: VM が木走査へ退避した: {}", name, vm_err);
    assert_eq!(vm.status.code(), tree.status.code(), "{}: 終了コード (VM: {})", name, vm_err);
    assert_eq!(text(&vm.stdout), text(&tree.stdout), "{}: 標準出力", name);
    assert_eq!(mask(&vm_err), mask(&text(&tree.stderr)), "{}: 標準エラー", name);
    if native {
        let b = run(&["build", "--release"], &t.0);
        assert_eq!(b.status.code(), Some(0), "{}: build: {}", name, text(&b.stderr));
        let nat = Command::new(t.0.join("target/release/t")).current_dir(&t.0).output().unwrap();
        assert_eq!(nat.status.code(), tree.status.code(), "{}: ネイティブの終了コード", name);
        assert_eq!(text(&nat.stdout), text(&tree.stdout), "{}: ネイティブの標準出力", name);
    }
    (tree.status.code(), text(&tree.stderr))
}

#[test]
fn place_pointers_cast_and_add_agree() {
    let src = r#"fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let mut a = [1i32, 2i32, 3i32]
    unsafe "ptr" "place pointers" {
        let n: *mut i32 = core.ptr.null_mut::<i32>()
        core.check.eq(core.ptr.is_null(n), true)
        let q: *mut i32 = core.ptr.from_mut(&mut a)
        core.ptr.write(core.ptr.add(q, 2usize), 30i32)
        core.check.eq(core.ptr.read(core.ptr.add(q, 1usize)), 2i32)
        core.check.eq(core.ptr.read(core.ptr.cast::<i32, i32>(q)), 1i32)
    }
    core.check.eq(a[2usize], 30i32)
    core.mem.drop(std.io.print_line("ok"))
    Ok(())
end t.main
"#;
    let (code, _) = tree_vs_vm("unsafeptr_ok", src, true);
    assert_eq!(code, Some(0));
}

#[test]
fn null_and_out_of_pin_accesses_panic_like_the_tree_walker() {
    let wrap = |body: &str| {
        format!(
            "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    let mut x = 1i32\n    let mut a = [1i32, 2i32, 3i32]\n    core.mem.drop(std.io.print_line(\"start\"))\n    unsafe \"ptr\" \"bad\" {{\n        {}\n    }}\n    core.check.eq(x + a[0usize], 2i32)\n    core.mem.drop(std.io.print_line(\"after\"))\n    Ok(())\nend t.main\n",
            body
        )
    };
    let cases = [
        ("unsafeptr_null_read", "core.check.eq(core.ptr.read(core.ptr.null_mut::<i32>()), 0i32)", "core.ptr.read: null pointer dereference"),
        ("unsafeptr_null_write", "core.ptr.write(core.ptr.null_mut::<i32>(), 5i32)", "core.ptr.write: null pointer dereference"),
        ("unsafeptr_wide_read", "let w: *mut u64 = core.ptr.cast::<i32, u64>(core.ptr.from_mut(&mut x))\n        core.check.eq(core.ptr.read(w), 1u64)", "runs past the 4-byte value"),
        ("unsafeptr_wide_write", "let w: *mut u64 = core.ptr.cast::<i32, u64>(core.ptr.from_mut(&mut x))\n        core.ptr.write(w, 5u64)", "runs past the 4-byte value"),
        ("unsafeptr_add_past", "let p: *mut i32 = core.ptr.from_mut(&mut x)\n        core.check.eq(core.ptr.read(core.ptr.add(p, 1usize)), 0i32)", "runs past the 4-byte value"),
        ("unsafeptr_array_past", "let p: *mut i32 = core.ptr.from_mut(&mut a)\n        core.check.eq(core.ptr.read(core.ptr.add(p, 3usize)), 0i32)", "runs past the 12-byte value"),
    ];
    for (name, body, want) in cases {
        let (code, err) = tree_vs_vm(name, &wrap(body), false);
        assert_eq!(code, Some(101), "{}: {}", name, err);
        assert!(err.contains(want), "{}: {}", name, err);
    }
}

/// ピンが 2 つ以上できうる形と、`from_mut` のポインタを残したまま指す先の型を変える `cast` は、VM が理由を出して下ろさず
/// (`--engine=vm` は終了コード 1)、既定の `ksn run` は木走査へ退避して木走査と同じ結果になる。
/// VM は実の番地でしかピンを引けず、重なる (`a` と `a[1]`)・隣り合う (`a[0]` と `a[1]`) ピンのどれから来たポインタかを区別できない。
/// 木走査は要素型を番地で覚える (`ptr_elem`) ので、同じ番地を別の型で束縛すると元のポインタの幅が変わる (木走査の不具合)。
#[test]
fn ambiguous_pins_and_retyping_casts_fall_back_to_the_tree_walker() {
    let main = |body: &str| {
        format!(
            "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let mut a = [1i32, 2i32, 3i32, 4i32]
    unsafe \"ptr\" \"s\" {{
{}
    }}
    core.mem.drop(std.io.print_line(\"ok\"))
    Ok(())
end t.main
",
            body
        )
    };
    let helper = "fn t.pin(r: &mut i32) -> *mut i32 uses [] panics never
    unsafe \"ptr\" \"s\" {
        core.ptr.from_mut(r)
    }
end t.pin

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let mut a = [1i32, 2i32, 3i32, 4i32]
    let p0 = t.pin(&mut a[0usize])
    let p1 = t.pin(&mut a[1usize])
    unsafe \"ptr\" \"s\" {
        core.check.eq(core.ptr.read(core.ptr.add(p0, 1usize)), 2i32)
        core.check.eq(core.ptr.read(p1), 2i32)
    }
    core.mem.drop(std.io.print_line(\"ok\"))
    Ok(())
end t.main
".to_string();
    const PINS: &str = "ピンが 2 つ以上できうる";
    const RETYPE: &str = "指す先の型を変える core.ptr.cast";
    let cases = [
        // 部分 (a[1]) を先に、全体 (a) を後にピンし、全体から読む: 木走査は通る。
        ("pins_part_then_whole", main("        let p1: *mut i32 = core.ptr.from_mut(&mut a[1usize])
        core.ptr.write(p1, 2i32)
        let q: *mut i32 = core.ptr.from_mut(&mut a)
        core.check.eq(core.ptr.read(core.ptr.add(q, 1usize)), 2i32)"), PINS, Some(0)),
        // 全体を先に、部分を後にピンし、部分の幅を越えて読む: 木走査は panic する。
        ("pins_whole_then_part", main("        let q: *mut i32 = core.ptr.from_mut(&mut a)
        core.check.eq(core.ptr.read(q), 1i32)
        let p1: *mut i32 = core.ptr.from_mut(&mut a[1usize])
        core.check.eq(core.ptr.read(core.ptr.add(p1, 1usize)), 3i32)"), PINS, Some(101)),
        // 1 つの場所でも、何度も走れば隣り合うピンができる。
        ("pins_helper_twice", helper, PINS, Some(101)),
        ("pins_in_loop", main("        let mut i = 0usize
        while i < 2usize {
            let p: *mut i32 = core.ptr.from_mut(&mut a[i])
            core.check.eq(core.ptr.read(p), a[i])
            i = i + 1usize
        }"), PINS, Some(0)),
        // cast の後に元のポインタで add する: 木走査は u64 の幅で進む (誤り)。
        ("pins_retype_then_add", main("        let q: *mut i32 = core.ptr.from_mut(&mut a)
        let w: *mut u64 = core.ptr.cast::<i32, u64>(core.ptr.add(q, 0usize))
        core.check.eq(core.ptr.read(w), 8589934593u64)
        core.check.eq(core.ptr.read(core.ptr.add(q, 1usize)), 2i32)"), RETYPE, Some(101)),
    ];
    for (name, src, why, want) in cases {
        let t = Tmp::new(name, &src);
        fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\n\n[dependencies]", 1)).unwrap();
        let tree = run(&["run", "--engine=tree"], &t.0);
        assert_eq!(tree.status.code(), want, "{}: 木走査: {}", name, text(&tree.stderr));
        let vm = run(&["run", "--engine=vm"], &t.0);
        let vm_err = text(&vm.stderr);
        assert_eq!(vm.status.code(), Some(1), "{}: {}", name, vm_err);
        assert!(vm_err.contains("vm engine skipped") && vm_err.contains(why), "{}: {}", name, vm_err);
        let def = run(&["run"], &t.0);
        let def_err = text(&def.stderr);
        assert!(def_err.contains("falling back to the tree walker"), "{}: {}", name, def_err);
        assert_eq!(def.status.code(), tree.status.code(), "{}: {}", name, def_err);
        assert_eq!(text(&def.stdout), text(&tree.stdout), "{}", name);
    }
}

/// 利用者の `extern` を持つパッケージは前から VM で走る。重なるピンで判定が分かれる番地を読むと、VM は黙って違う結果に
/// せず、内部エラー (終了コード 3) で止まる。木走査は値ごとの写しなので通る。
#[test]
fn overlapping_pins_with_extern_stop_the_vm_loudly() {
    let src = r#"extern t.labs(x: i64) -> i64 uses [] panics never link "c:labs"

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let mut a = [1i32, 2i32, 3i32, 4i32]
    unsafe "ptr" "s" {
        core.check.eq(t.labs(-3i64), 3i64)
        let p1: *mut i32 = core.ptr.from_mut(&mut a[1usize])
        core.ptr.write(p1, 2i32)
        let q: *mut i32 = core.ptr.from_mut(&mut a)
        let w: *mut u64 = core.ptr.cast::<i32, u64>(core.ptr.add(q, 1usize))
        core.check.eq(core.ptr.read(w), 12884901890u64)
    }
    core.mem.drop(std.io.print_line("ok"))
    Ok(())
end t.main
"#;
    let t = Tmp::new("pins_extern_overlap", src);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\n\n[dependencies]", 1)).unwrap();
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!(tree.status.code(), Some(0), "木走査: {}", text(&tree.stderr));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let err = text(&vm.stderr);
    assert_eq!(vm.status.code(), Some(3), "{}", err);
    assert!(err.contains("ksn: vm: 内部エラー") && err.contains("どれから来たか VM では分からない"), "{}", err);
}
