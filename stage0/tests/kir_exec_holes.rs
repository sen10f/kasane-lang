//! 参照実行器 `kir_exec` の穴 (w/kexec)。const の評価 (`ksn check`) と、実行系どうしを比べる基準 (信頼の変換 5.6) を兼ねるので、
//! 入力が原因の Rust の panic・内部エラー (終了コード 3) があってはならない。
//! 実行の試験は隠しの切り替え `KSN_REF_ENGINE=kir_exec` (test-hooks) で `ksn run --engine=vm` を kir_exec に差し替えて、VM と比べる:
//! `cargo test --release --features test-hooks --test kir_exec_holes`。

#![allow(dead_code, unused_imports)]

mod common;

use common::*;

/// 32 バイト幅 (`Option<24 バイトの構造体>`・`Option<String>`)・16 バイトの整数を欄に持つ構造体・`u128` の配列を、
/// 参照越し (メモリ) と const fn の中で書いて読む。どれも以前は `read` / `write` の 16 バイトの緩衝で Rust の panic だった。
const WIDE: &str = r#"type t.Tri derive [Clone, Copy]
    a: u64
    b: u64
    c: u64
end t.Tri

type t.Two derive [Clone, Copy]
    a: u128
    b: u128
end t.Two

fn t.set(o: &mut Option<t.Tri>, x: t.Tri) -> () const uses [] panics never
    *o = Some(x)
end t.set

fn t.set_str(o: &mut Option<std.string.String>, s: std.string.String) -> () uses [] panics never
    *o = Some(s)
end t.set_str

fn t.take_str(o: &mut Option<std.string.String>) -> Option<std.string.String> uses [] panics never
    core.mem.replace(o, None)
end t.take_str

fn t.check() -> u64 const uses [] panics may
    let mut cell: Option<t.Tri> = None
    t.set(&mut cell, t.Tri { a: 1u64, b: 2u64, c: 3u64 })
    let big = 340282366920938463463374607431768211455u128
    let two = t.Two { a: big, b: 7u128 }
    let arr = [big, 1u128, 2u128]
    let mut ok = 0u64
    if let Some(x) = cell {
        let tri = x.a == 1u64 && x.b == 2u64 && x.c == 3u64
        let wide = two.a == big && two.b == 7u128
        if tri && wide && arr[0usize] == big && arr[2usize] == 2u128 {
            ok = 1u64
        }
    }
    ok
end t.check

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may
    let mut cell: Option<std.string.String> = None
    let mut s = std.string.String.new()
    s.push_str("hello").unwrap()
    t.set_str(&mut cell, s)
    match t.take_str(&mut cell) {
        Some(z) => std.io.print_line(z.as_str())?
        None => std.io.print_line("none")?
    }
    if t.check() == 1u64 {
        std.io.print_line("ok")?
    } else {
        std.io.print_line("bad")?
    }
    Ok(())
end t.main
"#;

fn pkg(name: &str, src: &str) -> Tmp {
    Tmp::new(name, src)
}

/// 32 バイト幅の置き場の読み書き: const の評価 (`ksn check`) が通る (値が違えば 0 除算で E4024)。
#[test]
fn wide_values_are_evaluated_in_const() {
    let src = format!("const t.V: u64 = 100u64 / t.check()\n\n{}", WIDE);
    let t = pkg("kexec_wide_const", &src);
    let o = run_with_env(&["check"], &t.0, &[("KSN_CHECK_CACHE", "0"), ("KSN_CONST_STATS", "1")]);
    let out = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", out);
    assert!(!out.contains("panicked at"), "{}", out);
    assert!(out.contains("failed=0"), "{}", out);
    // 対照: 期待を変えれば 0 除算の E4024 (評価が本当に値を見ている)。
    let bad = src.replace("two.b == 7u128", "two.b == 8u128");
    let t = pkg("kexec_wide_const_bad", &bad);
    let o = run_with_env(&["check"], &t.0, &[("KSN_CHECK_CACHE", "0")]);
    let out = format!("{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(o.status.code(), Some(1), "{}", out);
    assert!(out.contains("E4024"), "{}", out);
}

#[cfg(feature = "test-hooks")]
fn run_both(name: &str, src: &str, env: &[(&str, &str)]) -> ((Option<i32>, String, String), (Option<i32>, String, String)) {
    let t = pkg(name, src);
    let go = |ref_engine: bool| {
        let mut e: Vec<(&str, &str)> = env.to_vec();
        if ref_engine {
            e.push(("KSN_REF_ENGINE", "kir_exec"));
        }
        let o = run_with_env(&["run", "--engine=vm"], &t.0, &e);
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    (go(false), go(true))
}

/// 32 バイト幅の置き場の読み書き: 実行 (kir_exec) も VM と同じ出力・終了コード。
#[cfg(feature = "test-hooks")]
#[test]
fn wide_values_run_like_the_vm() {
    let (vm, rf) = run_both("kexec_wide_run", WIDE, &[]);
    assert_eq!(vm.0, Some(0), "vm: {} {}", vm.1, vm.2);
    assert_eq!(vm.1, "hello\nok\n");
    assert_eq!(rf, vm, "kir_exec");
}

/// 借用検査を外した入力が読む死んだ値は、kir_exec でも VM と同じ panic `use after free` (終了コード 101。内部エラーの 3 ではない)。
#[cfg(feature = "test-hooks")]
#[test]
fn dead_read_is_a_use_after_free_panic() {
    let src = r#"type t.Named
    name: alloc.string.String<std.alloc.System>
end t.Named

fn t.Named.pick(self: &t.Named, other: &str) -> &str uses [] panics never
    if self.name.is_empty() {
        return other
    }
    self.name.as_str()
end t.Named.pick

fn t.hello() -> alloc.string.String<std.alloc.System> uses [alloc] panics never
    match alloc.string.String.from_str(std.alloc.SYSTEM, "hello world, this is a heap string") {
        Ok(s) => s
        Err(_e) => alloc.string.String.new(std.alloc.SYSTEM)
    }
end t.hello

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    let p = t.Named { name: alloc.string.String.new(std.alloc.SYSTEM) }
    let other = t.hello()
    let r = p.pick(other.as_str())
    core.mem.drop(other)
    std.io.print_line(r)
end t.main
"#;
    let (vm, rf) = run_both("kexec_uaf", src, &[("KSN_SKIP_BORROW_DIAGS", "1"), ("KSN_SKIP_BORROW_VERIFY", "1")]);
    assert_eq!(vm.0, Some(101), "vm: {} {}", vm.1, vm.2);
    assert!(vm.2.contains("use after free"), "vm: {}", vm.2);
    assert_eq!(rf.0, Some(101), "kir_exec: {} {}", rf.1, rf.2);
    assert!(rf.2.contains("use after free"), "kir_exec: {}", rf.2);
    assert!(!rf.2.contains("kir_exec"), "内部エラーの形ではない: {}", rf.2);
}

/// 見つからない extern の記号の panic の文言は VM と kir_exec で同じ (`extern <名>:` を付けない)。
#[cfg(all(feature = "test-hooks", unix))]
#[test]
fn missing_extern_symbol_panics_with_the_same_text() {
    let t = ffi_pkg("kexec_nosym", "missing_symbol.ksn");
    let go = |ref_engine: bool| {
        let env: Vec<(&str, &str)> = if ref_engine { vec![("KSN_REF_ENGINE", "kir_exec")] } else { vec![] };
        let o = run_with_env(&["run", "--engine=vm"], &t.0, &env);
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    let (vm, rf) = (go(false), go(true));
    assert_eq!(vm.0, Some(101), "vm: {}", vm.2);
    assert!(vm.2.contains("was not found in"), "vm: {}", vm.2);
    assert!(!rf.2.contains("extern t.nope"), "kir_exec: {}", rf.2);
    assert_eq!(rf, vm);
}
