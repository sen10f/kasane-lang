//! 長さを整数リテラルの定数名で書いた配列型 (`[Option<u32>; t.N]`) と、配列を要素に持つタプルが、
//! 検査・VM・ネイティブ (debug・release) で同じ結果になる (`const t.N: usize = 3usize` の値を検査器が引く)。

mod common;

use common::{build_native_strict, run, text, Tmp};

const SRC: &str = r#"const t.N: usize = 3usize

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let d: [Option<u32>; t.N] = [None; t.N]
    let a = [7u32, 8u32, 9u32]
    let b = [4u8; t.N]
    core.check.eq(d.len(), 3usize)
    core.check.eq(a[2], 9u32)
    core.check.eq(b[1], 4u8)
    let tp = (a, b)
    core.mem.drop((d, tp))
    match std.io.print_line("ok") {
        Ok(_x) => Ok(())
        Err(_e) => core.panic.panic("io")
    }
end t.main
"#;

#[test]
fn const_len_array_check_vm_native() {
    let t = Tmp::new("arr_const_len", SRC);
    let o = run(&["check"], &t.0);
    assert_eq!(o.status.code(), Some(0), "check: {}{}", text(&o.stderr), text(&o.stdout));
    let o = run(&["run"], &t.0);
    assert_eq!(o.status.code(), Some(0), "run: {}{}", text(&o.stderr), text(&o.stdout));
    assert_eq!(text(&o.stdout), "ok\n");
    assert!(!text(&o.stderr).contains("falling back"), "VM へ退避した: {}", text(&o.stderr));
    for release in [false, true] {
        let (bt, exe, out) = build_native_strict(&format!("arr_const_len_{}", release), SRC, release);
        let p = exe.unwrap_or_else(|| panic!("ネイティブの実行ファイルが無い (release: {}): {}", release, out));
        let o = std::process::Command::new(&p).current_dir(&bt.0).output().unwrap();
        assert_eq!(o.status.code(), Some(0), "release {}: {}{}", release, text(&o.stdout), text(&o.stderr));
        assert_eq!(text(&o.stdout), "ok\n");
    }
}

/// 長さが定数名の配列 `&[u8; t.N]` を、上端が N 未満の範囲型の `i.get()` で引く添字は (Below) 通り、VM とネイティブが一致する。
/// 範囲が足りない・定数が整数リテラルでない (別の定数・式) ときは、従来どおり E4003。
#[test]
fn const_len_below_index_proof() {
    let ok = "\
const t.N: usize = 4usize

type t.Slot = usize range 0..=3 pub

fn t.at(a: &[u8; t.N], i: t.Slot) -> u8 uses [] panics never pub
    a[i.get()]
end t.at

fn t.main() -> Result<(), std.io.Error> uses [] panics never
    Ok(())
end t.main

test t.at.test_below
    let a = [10u8, 20u8, 30u8, 40u8]
    core.check.eq(t.at(&a, t.Slot.new(3usize)), 40u8)
end t.at.test_below
";
    let t = Tmp::new_strict("const_len_below_ok", ok);
    let c = run(&["check", "--json"], &t.0);
    assert_eq!(c.status.code(), Some(0), "{}{}", text(&c.stdout), text(&c.stderr));
    let o = run(&["test", "--both"], &t.0);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    for (name, head) in [
        ("short", "const t.N: usize = 2usize\n"),
        ("alias", "const t.K: usize = 4usize\n\nconst t.N: usize = t.K\n"),
        ("expr", "const t.N: usize = 2usize + 2usize\n"),
    ] {
        let src = ok.replacen("const t.N: usize = 4usize\n", head, 1);
        let t = Tmp::new_strict(&format!("const_len_below_{}", name), &src);
        let c = run(&["check", "--json"], &t.0);
        assert!(text(&c.stdout).contains("E4003"), "{}: {}{}", name, text(&c.stdout), text(&c.stderr));
    }
}
