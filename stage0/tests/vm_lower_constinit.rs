//! 定数・static の初期化式 (関数の呼び出し・他の static の参照・配列リテラルへの添字) が KIR に下り、
//! 木走査・VM・ネイティブで標準出力・標準エラー・終了コードがそろうことを確かめる。
//! panics never の関数から使う定数は `ksn.const.<名前>` の関数に下ろして呼ぶ (検査で評価済みなので検証は呼び出しを免除する)。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

/// 木走査・VM・ネイティブ (release) の (標準出力, 標準エラー, 終了コード) を比べ、木走査のものを返す。
fn three_way(name: &str, src: &str) -> (String, String, Option<i32>) {
    let t = Tmp::new(name, src);
    let tree = run(&["run", "--engine=tree"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "{}: VM が木走査へ退避した: {}", name, vm_err);
    let want = (text(&tree.stdout), text(&tree.stderr), tree.status.code());
    assert_eq!((text(&vm.stdout), vm_err, vm.status.code()), want, "{}: VM と木走査が違う", name);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("{}: ネイティブの実行ファイルがない: {}", name, out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!((text(&nat.stdout), text(&nat.stderr), nat.status.code()), want, "{}: ネイティブと木走査が違う", name);
    want
}

#[test]
fn const_init_calling_fn_agrees() {
    let (_, _, code) = three_way("constinit_call", include_str!("data/check_ok/const_init_ok.ksnl"));
    assert_eq!(code, Some(0));
}

#[test]
fn static_init_chain_agrees() {
    let (_, _, code) = three_way("constinit_chain", include_str!("data/check_ok/static_init_chain_ok.ksnl"));
    assert_eq!(code, Some(0));
}

/// panics may / never の両方から使う定数と、実行時の配列リテラルへの添字 (範囲外の panic まで) をそろえる。
#[test]
fn const_values_and_array_lit_index_agree() {
    let (out, err, code) = three_way("constinit_values", VALUES);
    assert_eq!(out, "ok\n");
    assert!(err.contains("index out of bounds: the len is 2 but the index is 3"), "{}", err);
    assert_eq!(code, Some(101));
}

const VALUES: &str = r#"const t.A: u8 = t.f(1u8)

static t.C: u64 = t.D + 1u64

static t.D: u64 = t.g(4u64) * 3u64

const t.K: u32 = 4u32 / 2u32

static t.S: u32 = [1u32, 2u32][1usize]

fn t.calm() -> u64 uses [] panics never
    t.C
end t.calm

fn t.f(x: u8) -> u8 const uses [] panics may
    x + 1u8
end t.f

fn t.g(x: u64) -> u64 const uses [] panics may
    x - 1u64
end t.g

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    core.check.eq(t.A, 2u8)
    core.check.eq(t.K, 2u32)
    core.check.eq(t.S, 2u32)
    core.check.eq(t.C, 10u64)
    core.check.eq(t.calm(), 10u64)
    std.io.print_line("ok")?
    let i = 3usize
    core.check.eq([7u32, 8u32, 9u32][i - 1usize], 9u32)
    core.check.eq([7u32, 8u32][i], 0u32)
    Ok(())
end t.main
"#;

/// 初期化式が static のアトミックを読む static は、最初に使うとき 1 度だけ評価される (static は 1 つの場所。意味の基準 V2)。
/// 木走査・VM・ネイティブがそろう (panics may / never の両方)。
#[test]
fn static_init_reading_atomic_agrees() {
    for (name, src) in [("constinit_atomic_may", ATOMIC_MAY), ("constinit_atomic_never", ATOMIC_NEVER)] {
        let (out, _, code) = three_way(name, src);
        assert_eq!((out.as_str(), code), ("ok\n", Some(0)), "{}", name);
    }
}

/// 同じ形の const は使うたびに評価する値の置き換えなので、木走査 (1 度だけ評価して覚える) と食い違いうる。
/// VM は理由を出して下ろさず、ネイティブは E9040 にする (V5 で検査が拒むまで)。
#[test]
fn const_init_reading_atomic_is_refused() {
    for (name, src) in [("constinit_atomic_cmay", ATOMIC_MAY), ("constinit_atomic_cnever", ATOMIC_NEVER)] {
        let src = src.replace("static t.SNAP", "const t.SNAP");
        let t = Tmp::new(name, &src);
        let tree = run(&["run", "--engine=tree"], &t.0);
        assert_eq!((text(&tree.stdout), tree.status.code()), ("ok\n".to_string(), Some(0)), "{}: 木走査", name);
        let vm = run(&["run", "--engine=vm"], &t.0);
        let vm_err = text(&vm.stderr);
        assert!(vm_err.contains("vm engine skipped") && vm_err.contains("定数 t.SNAP の初期化式が関数を呼び"), "{}: {}", name, vm_err);
        assert_eq!(vm.status.code(), Some(1), "{}", name);
        let nat = run(&["build", "--release"], &t.0);
        let out = text(&nat.stdout) + &text(&nat.stderr);
        assert!(!nat.status.success() && out.contains("E9040") && out.contains("定数 t.SNAP の初期化式が関数を呼び"), "{}: {}", name, out);
    }
}

const ATOMIC_MAY: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

static t.SNAP: u64 = t.HITS.load(core.sync.Ordering.SeqCst)

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    core.check.eq(t.SNAP, 0u64)
    core.mem.drop(t.HITS.fetch_add(5u64, core.sync.Ordering.SeqCst))
    core.check.eq(t.SNAP, 0u64)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

const ATOMIC_NEVER: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

static t.SNAP: u64 = t.HITS.load(core.sync.Ordering.SeqCst)

fn t.calm() -> u64 uses [] panics never
    t.SNAP
end t.calm

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    core.check.eq(t.calm(), 0u64)
    core.mem.drop(t.HITS.fetch_add(5u64, core.sync.Ordering.SeqCst))
    core.check.eq(t.calm(), 0u64)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;
