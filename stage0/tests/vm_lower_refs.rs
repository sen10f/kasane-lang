//! 参照・場所の形の KIR への下ろし: 木走査・VM・ネイティブが同じ出力になり、VM が木走査へ退避しないこと。
//!
//! - `let t.Pt { x: px, .. } = &mut pt` の欄は番地で束縛する (`*px = ..` が元の構造体に書く)。
//! - `&mut self` で参照を返すメソッドの受け手の局所 (`*c.get_mut() = 5`) はスタックスロットに置く。
//! - `core.check.eq(&u32 の値, u32)` は参照を外して比べる。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, exe, run, text, Tmp};
use std::process::Command;

fn three_way(name: &str, src: &str) -> String {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "{}: VM が木走査へ退避した: {}", name, vm_err);
    assert_eq!(tree.status.code(), Some(0), "{}: 木走査: {}{}", name, text(&tree.stdout), text(&tree.stderr));
    assert_eq!((vm.status.code(), text(&vm.stdout), vm_err), (tree.status.code(), text(&tree.stdout), text(&tree.stderr)), "{}: VM と木走査", name);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("{}: ネイティブの実行ファイルがない: {}", name, out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!((nat.status.code(), text(&nat.stdout), text(&nat.stderr)), (tree.status.code(), text(&tree.stdout), text(&tree.stderr)), "{}: ネイティブと木走査", name);
    text(&tree.stdout)
}

#[test]
fn ref_destructure_mut_struct() {
    three_way("vlr_destructure", include_str!("data/check_ok/ref_destructure_mut_struct.ksnl"));
}

#[test]
fn mut_self_ref_return_on_plain_local() {
    three_way("vlr_get_mut", include_str!("data/check_ok/shared_write_generic_ref_ok.ksnl"));
    // 返った参照を通した書き込みが元の局所に届く
    let src = "type t.Cell\n    n: u64\nend t.Cell\n\nfn t.Cell.get_mut(self: &mut t.Cell) -> &mut u64 uses [] panics never\n    &mut self.n\nend t.Cell.get_mut\n\nfn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    let mut c = t.Cell {\n        n: 0u64\n    }\n    *c.get_mut() = 5u64\n    core.check.eq(c.n, 5u64)\n    std.io.print_line(\"ok\")\nend t.main\n";
    assert_eq!(three_way("vlr_get_mut_write", src), "ok\n");
}

#[test]
fn check_eq_ref_against_value() {
    let out = three_way("vlr_native_ref", include_str!("data/native_ref.ksnl"));
    assert_eq!(out, "one, and\n");
}

/// move で取り込んだ局所を `&mut self` で参照を返すメソッドの受け手にすると、返った参照を通した書き込みが
/// 呼び出しをまたいで残る必要がある (取り込みは呼び出しごとに値で渡す)。黙って状態を失わず、下ろせないとする:
/// VM は理由を出して止まり (退避なし)、ネイティブのリリースは E9040。木走査は状態を持ち越す。
#[test]
fn move_capture_mut_self_ref_receiver_refused() {
    let src = "type t.Cell
    n: u64
end t.Cell

fn t.Cell.get_mut(self: &mut t.Cell) -> &mut u64 uses [] panics never
    &mut self.n
end t.Cell.get_mut

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    let mut c = t.Cell {
        n: 0u64
    }
    let mut f = fn() -> u64 capture [move c] {
        let r = c.get_mut()
        *r = *r + 1u64
        *r
    }
    let a = f()
    let b = f()
    core.check.eq(a, 1u64)
    core.check.eq(b, 2u64)
    std.io.print_line(\"ok\")
end t.main
";
    let t = Tmp::new("vlr_move_recv", src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    assert_eq!((tree.status.code(), text(&tree.stdout)), (Some(0), "ok
".to_string()), "木走査: {}", text(&tree.stderr));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert_eq!(vm.status.code(), Some(1), "{}{}", text(&vm.stdout), vm_err);
    assert!(vm_err.contains("vm engine skipped") && vm_err.contains("move で取り込んだ c"), "{}", vm_err);
    let nat = Command::new(exe()).args(["build", "--release"]).current_dir(&t.0).env("KSN_CACHE_DIR", t.0.join("ksn_cache")).output().unwrap();
    let err = text(&nat.stderr);
    assert_eq!(nat.status.code(), Some(1), "{}{}", text(&nat.stdout), err);
    assert!(err.contains("E9040") && err.contains("move で取り込んだ c"), "{}", err);
}

/// `&mut self` のメソッドが返す `Option<&mut u32>` (`Some(&mut self.a)`) を通した書き込みが、受け手の局所に届く
/// (fuzz3 で見つかった食い違い。以前は受け手を一時に写して呼び、VM とネイティブで書き込みが消えていた)。
#[test]
fn option_mut_field_from_mut_self_method_writes_back() {
    assert_eq!(three_way("vlr_opt_mut_field", OPT_MUT_FIELD), "30\n");
}

const OPT_MUT_FIELD: &str = r#"type t.P
    a: u32
    q: t.Q
end t.P

type t.Q
    b: u32
end t.Q

fn t.P.pk(self: &mut t.P) -> Option<&mut u32> uses [] panics never
    Some(&mut self.a)
end t.P.pk

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    let mut p = t.P {
        a: 1u32
        q: t.Q {
            b: 15u32
        }
    }
    if let Some(x) = p.pk() {
        *x = 30u32
    }
    if p.a == 30u32 {
        std.io.print_line("30")?
    } else {
        std.io.print_line("other")?
    }
    Ok(())
end t.main
"#;
