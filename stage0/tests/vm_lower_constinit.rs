//! 定数・static の初期化式 (関数の呼び出し・他の static の参照・配列リテラルへの添字) が KIR に下り、
//! 木走査・VM・ネイティブで標準出力・標準エラー・終了コードがそろうことを確かめる。
//! スカラーの const・static は検査のとき評価した値の定数になる (static の初期化の関数 `ksn.static.*` の本体は定数を書くだけで、免除は無い)。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp};
use std::process::Command;

/// 状態を持つ static に初期化式が触れる形を拒んだか。版 2 (段 2a の EF4) では Atomic の操作が `state` を持つので、
/// `const fn` (`uses []` だけ) や初期化式から呼ぶ所で先に E2038・E4001 になることが多い。E4026 なら名前 `what` も見る。
fn rejected_stateful(ok: bool, out: &str, what: &str) -> bool {
    !ok && ((out.contains("E4026") && out.contains(what)) || out.contains("E2038") || (out.contains("E4001") && out.contains("effect `state`")))
}

/// 木走査・VM・ネイティブ (release) の (標準出力, 標準エラー, 終了コード) を比べ、木走査のものを返す。
fn three_way(name: &str, src: &str) -> (String, String, Option<i32>) {
    let t = Tmp::new(name, src);
    // Tmp::new が効果の宣言をそろえた (版 2 の state を足した) ソースをネイティブにも使う。
    let fixed = std::fs::read_to_string(t.0.join("src/t.ksn")).unwrap();
    let src = fixed.as_str();
    let tree = run(&["run", "--engine=vm"], &t.0);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("E9040"), "{}: VM が木走査へ退避した: {}", name, vm_err);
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
    let (_, _, code) = three_way("constinit_call", include_str!("data/check_ok/const_init_ok.ksn"));
    assert_eq!(code, Some(0));
}

#[test]
fn static_init_chain_agrees() {
    let (_, _, code) = three_way("constinit_chain", include_str!("data/check_ok/static_init_chain_ok.ksn"));
    assert_eq!(code, Some(0));
}

/// 集成体 (タプル・構造体・配列、入れ子も) の static の初期化式が panic しうる const 関数・添字を含んでも、検査のとき評価した値の定数で
/// 初期化の関数が組まれ (w/s5d)、panics never の関数から VM・ネイティブで読める。
#[test]
fn aggregate_statics_with_panicking_initializers_are_folded() {
    let (out, err, code) = three_way("constinit_agg_fold", AGG);
    assert_eq!((out.as_str(), code), ("vals ok\nok\n", Some(0)), "{}", err);
}

const AGG: &str = r#"static t.A: [u64; 3] = [t.g(1u64), t.g(2u64) + 1u64, 4u64]

static t.P: (u64, u64) = (t.g(4u64), 2u64)

static t.S: t.Pt = t.mk()

type t.Pt derive [Clone, Copy]
    x: u64
    y: u64
end t.Pt

fn t.g(x: u64) -> u64 const uses [] panics may
    x + 1u64
end t.g

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never
    t.show()?
    std.io.print_line("ok")?
    Ok(())
end t.main

fn t.mk() -> t.Pt const uses [] panics may
    t.Pt {
        x: t.g(6u64)
        y: [1u64, 2u64, 3u64][2usize] + 7u64
    }
end t.mk

fn t.show() -> Result<(), std.io.Error> uses [io.console.out] panics never
    let (a, b) = t.P
    let s = t.S
    let arr = t.A
    let c = match arr.get(2usize) {
        Some(v) => *v == 4u64
        None => false
    }
    if a == 5u64 && b == 2u64 && s.x == 7u64 && s.y == 10u64 && c {
        std.io.print_line("vals ok")?
    }
    Ok(())
end t.show
"#;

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

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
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

/// 初期化式は純粋 (意味の基準 V5): static・const の初期化式が状態を持つ static (Atomic) を、直接・const fn 越し・メソッド越しに
/// 読み書きすると、検査が E4026 で拒む (評価の回数と時点で値が変わるため)。panics may / never のどちらから使っても同じ。
#[test]
fn init_touching_stateful_static_is_rejected() {
    for (name, src) in [("constinit_atomic_may", ATOMIC_MAY), ("constinit_atomic_never", ATOMIC_NEVER)] {
        for kw in ["static", "const"] {
            let src = src.replace("static t.SNAP", &format!("{} t.SNAP", kw));
            for (how, init) in [
                ("direct", "t.HITS.load(core.sync.Ordering.SeqCst)"),
                ("const_fn", "t.peek()"),
                ("method", "t.mk().peek()"),
                ("write", "t.HITS.fetch_add(1u64, core.sync.Ordering.SeqCst)"),
            ] {
                let src = src.replace("t.HITS.load(core.sync.Ordering.SeqCst)\n", &format!("{}\n", init)) + PEEK;
                let t = Tmp::new(&format!("{}_{}_{}", name, kw, how), &src);
                let r = run(&["check"], &t.0);
                let out = text(&r.stdout) + &text(&r.stderr);
                assert!(rejected_stateful(r.status.success(), &out, "t.HITS"), "{} {} {}: {}", name, kw, how, out);
            }
        }
    }
}

/// 純粋な初期化式 (関数を呼ぶ const・static) は、状態を持つ static が同じプログラムにあっても KIR に下り、3 実行系がそろう
/// (V5 の検査が入るまでは、プログラムに状態を持ちうる static があると関数を呼ぶ const の初期化式を下ろさなかった)。
#[test]
fn pure_init_beside_stateful_static_agrees() {
    let (out, _, code) = three_way("constinit_pure_beside_atomic", PURE_BESIDE_ATOMIC);
    assert_eq!((out.as_str(), code), ("ok\n", Some(0)));
}

/// 検査は評価しない枝も見る (検査時に通らない枝で状態を読むと、実行時に通る枝が変われば値が変わる。木走査と
/// ネイティブで値の違う式 (`size_of` など) でも枝は分かれうる)。
#[test]
fn untaken_branch_touching_stateful_static_is_rejected() {
    let t = Tmp::new("constinit_untaken", UNTAKEN);
    let r = run(&["check"], &t.0);
    let out = text(&r.stdout) + &text(&r.stderr);
    assert!(rejected_stateful(r.status.success(), &out, "through `t.peek`"), "{}", out);
}

const UNTAKEN: &str = r#"const t.K: u64 = t.peek()

static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

static t.ON: bool = false

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.check.eq(t.K, 0u64)
    std.io.print_line("ok")?
    Ok(())
end t.main

fn t.peek() -> u64 const uses [] panics never
    if t.ON {
        t.HITS.load(core.sync.Ordering.SeqCst)
    } else {
        0u64
    }
end t.peek
"#;

/// 依存パッケージの初期化式も見る (検査時の評価は利用者の定義だけなので、依存の `const` が状態を読むと
/// VM・ネイティブで使うたびに値が変わっていた)。
#[test]
fn dep_init_touching_stateful_static_is_rejected() {
    let t = Tmp::new_raw("constinit_dep", DEP_APP);
    let toml = t.0.join("kasane.toml");
    let m = std::fs::read_to_string(&toml).unwrap() + "d = { path = \"d\" }\n";
    std::fs::write(&toml, m).unwrap();
    std::fs::create_dir_all(t.0.join("d/src")).unwrap();
    std::fs::write(t.0.join("d/kasane.toml"), "[package]\nname = \"d\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n").unwrap();
    std::fs::write(t.0.join("d/src/d.ksn"), DEP_LIB).unwrap();
    let u = run(&["update"], &t.0);
    assert!(u.status.success(), "ksn update: {}", text(&u.stderr));
    let r = run(&["check"], &t.0);
    let out = text(&r.stdout) + &text(&r.stderr);
    assert!(rejected_stateful(r.status.success(), &out, "d.HITS"), "{}", out);
}

const DEP_APP: &str = r#"fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.check.eq(d.K, 0u64)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

const DEP_LIB: &str = r#"static d.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64) pub

const d.K: u64 = d.bump() pub

fn d.bump() -> u64 const uses [] panics never
    d.HITS.fetch_add(1u64, core.sync.Ordering.SeqCst)
end d.bump
"#;

/// 初期化式の値として状態を持つ static の番地を置くだけ (`&t.C`) と、状態を読む関数を値として持つだけ (呼ばない) は通る。
#[test]
fn address_and_fn_value_of_stateful_static_are_allowed() {
    let t = Tmp::new("constinit_addr", ADDR_ONLY);
    let r = run(&["run", "--engine=vm"], &t.0);
    assert_eq!((text(&r.stdout), r.status.code()), ("ok\n".to_string(), Some(0)), "{}", text(&r.stderr));
}

const ADDR_ONLY: &str = r#"static t.C: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

const t.F: fn() -> u64 uses [state] panics never = t.peek

static t.R: &core.sync.AtomicU64 = &t.C

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.mem.drop(t.R.fetch_add(1u64, core.sync.Ordering.SeqCst))
    core.check.eq(t.C.load(core.sync.Ordering.SeqCst), 1u64)
    let f = t.F
    core.check.eq(f(), 1u64)
    std.io.print_line("ok")?
    Ok(())
end t.main

fn t.peek() -> u64 uses [] panics never
    t.C.load(core.sync.Ordering.SeqCst)
end t.peek
"#;

/// 構文木に呼び出しとして現れない暗の呼び出し (`for` の `Iterator.next`・`==` の `PartialEq.eq`・値を捨てるときの `Drop`) も辿る。
#[test]
fn implicit_calls_touching_stateful_static_are_rejected() {
    for (name, src, via) in [("constinit_for", IMPL_FOR, "t.Up.next"), ("constinit_eq", IMPL_EQ, "t.W.eq"), ("constinit_drop", IMPL_DROP, "t.G.drop")] {
        let t = Tmp::new_strict(name, src); // 版 2 の state を足す後始末をすると、トレイトの `uses []` を超える E4021 になる
        let r = run(&["check"], &t.0);
        let out = text(&r.stdout) + &text(&r.stderr);
        assert!(rejected_stateful(r.status.success(), &out, via), "{}: {}", name, out);
    }
}

/// 利用者の定義のメソッド呼び出しは型検査が解決した先だけを辿る (同じ名前の無関係なメソッド `t.A.len` が状態を読んでも、
/// `"abcd".len()` の初期化式は通る)。
#[test]
fn same_name_method_elsewhere_is_not_followed() {
    let t = Tmp::new("constinit_same_name", SAME_NAME);
    let r = run(&["run", "--engine=vm"], &t.0);
    assert_eq!((text(&r.stdout), r.status.code()), ("ok\n".to_string(), Some(0)), "{}", text(&r.stderr));
}

const IMPL_FOR: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

const t.K: u64 = t.f()

type t.Up
    cur: u64
end t.Up

impl core.iter.Iterator<u64, [], never> for t.Up
fn t.Up.next(self: &mut t.Up) -> Option<u64> uses [] panics never impls core.iter.Iterator<u64, [], never>
    if self.cur >= 1u64 {
        return None
    }
    self.cur = (core.num.Wrapping.new(self.cur) + core.num.Wrapping.new(1u64)).get()
    Some(t.HITS.fetch_add(1u64, core.sync.Ordering.SeqCst))
end t.Up.next

fn t.f() -> u64 const uses [] panics never
    let mut s = core.num.Wrapping.new(0u64)
    let it = t.Up {
        cur: 0u64
    }
    for x in it {
        s = s + core.num.Wrapping.new(x)
    }
    s.get()
end t.f

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    t.show("a", t.K)
    t.show("b", t.K)
    t.show("c", t.K)
    t.show("h", t.HITS.load(core.sync.Ordering.SeqCst))
    Ok(())
end t.main

fn t.show(k: &str, v: u64) -> () uses [alloc, io.console.out] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(k))
    core.mem.drop(s.push_str("="))
    core.mem.drop(s.push_u64(v))
    core.mem.drop(std.io.print_line(s.as_str()))
end t.show
"#;

const IMPL_EQ: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

const t.K: u64 = t.f()

type t.W
    z: u8
end t.W

impl core.cmp.PartialEq<t.W> for t.W
fn t.W.eq(self: &t.W, other: &t.W) -> bool uses [] panics never impls core.cmp.PartialEq<t.W>
    t.HITS.fetch_add(1u64, core.sync.Ordering.SeqCst) == u64.from_u8(other.z)
end t.W.eq

fn t.f() -> u64 const uses [] panics never
    let a = t.W {
        z: 0u8
    }
    if a == a {
        1u64
    } else {
        0u64
    }
end t.f

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    t.show("a", t.K)
    t.show("b", t.K)
    t.show("c", t.K)
    t.show("h", t.HITS.load(core.sync.Ordering.SeqCst))
    Ok(())
end t.main

fn t.show(k: &str, v: u64) -> () uses [alloc, io.console.out] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(k))
    core.mem.drop(s.push_str("="))
    core.mem.drop(s.push_u64(v))
    core.mem.drop(std.io.print_line(s.as_str()))
end t.show
"#;

const IMPL_DROP: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

const t.K: u64 = t.f()

type t.G
    z: u8
end t.G

impl core.ops.Drop for t.G
fn t.G.drop(self: &mut t.G) -> () uses [] panics never impls core.ops.Drop
    core.mem.drop(t.HITS.fetch_add(1u64, core.sync.Ordering.SeqCst))
end t.G.drop

fn t.f() -> u64 const uses [] panics never
    let g = t.G {
        z: 7u8
    }
    core.mem.drop(g)
    7u64
end t.f

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never
    t.show("a", t.K)
    t.show("b", t.K)
    t.show("c", t.K)
    t.show("h", t.HITS.load(core.sync.Ordering.SeqCst))
    Ok(())
end t.main

fn t.show(k: &str, v: u64) -> () uses [alloc, io.console.out] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(k))
    core.mem.drop(s.push_str("="))
    core.mem.drop(s.push_u64(v))
    core.mem.drop(std.io.print_line(s.as_str()))
end t.show
"#;

const SAME_NAME: &str = r#"static t.C: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

const t.N: usize = "abcd".len()

type t.A
    x: u64
end t.A

fn t.A.len(self: &t.A) -> u64 uses [] panics never
    let v10 = core.num.Wrapping.new(t.C.load(core.sync.Ordering.SeqCst))
    (v10 + core.num.Wrapping.new(self.x)).get()
end t.A.len

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.mem.drop(t.C.fetch_add(1u64, core.sync.Ordering.SeqCst))
    let a = t.A {
        x: 1u64
    }
    core.check.eq(a.len(), 2u64)
    core.check.eq(t.N, 4usize)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

const ATOMIC_MAY: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

static t.SNAP: u64 = t.HITS.load(core.sync.Ordering.SeqCst)

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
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

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.check.eq(t.calm(), 0u64)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

const PURE_BESIDE_ATOMIC: &str = r#"static t.HITS: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

static t.M: std.sync.Mutex<u64> = std.sync.Mutex.new(14u64)

static t.S: u64 = t.f(2u64)

const t.K: u64 = t.f(3u64)

fn t.calm() -> u64 uses [] panics never
    t.K
end t.calm

fn t.f(x: u64) -> u64 const uses [] panics may
    x * 7u64
end t.f

fn t.main() -> Result<(), std.io.Error> uses [io.console.out, thread] panics may
    core.mem.drop(t.HITS.fetch_add(t.K, core.sync.Ordering.SeqCst))
    core.check.eq(t.HITS.load(core.sync.Ordering.SeqCst), 21u64)
    core.check.eq(t.calm(), 21u64)
    let g = t.M.lock()
    core.check.eq(*g.get(), t.S)
    core.mem.drop(g)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

const PEEK: &str = r#"
type t.W
    x: u8
end t.W

fn t.W.peek(self: &t.W) -> u64 uses [] panics never
    t.HITS.load(core.sync.Ordering.SeqCst)
end t.W.peek

fn t.mk() -> t.W const uses [] panics never
    t.W { x: 0u8 }
end t.mk

fn t.peek() -> u64 const uses [] panics never
    t.HITS.load(core.sync.Ordering.SeqCst)
end t.peek
"#;
