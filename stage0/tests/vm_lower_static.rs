//! static は 1 つの場所 (意味の基準 V2): 配列・タプル・構造体の static は大域の 1 つの領域に置かれ、最初に使うとき 1 度だけ
//! 初期化される (`ksn.static.<名前>`。kir_lower_static.rs)。`&'static` で返した参照が他の呼び出しの後も同じ値を指し、
//! 欄の Atomic を `&t.S` の参照・`&'static` を返す関数・`&t.S` を受ける関数のどれから触っても同じセルに届くことを、
//! 木走査・VM・ネイティブでそろえる。番地の同一性はネイティブで確かめる (木走査はタプルのピンを作れず、VM はピンの 2 つある
//! パッケージを下ろさない)。

#[allow(dead_code, unused_imports)]
mod common;

use common::{build_native_strict, run, text, Tmp, TOML};
use std::process::Command;

/// 木走査・VM・ネイティブ (release) の (標準出力, 標準エラー, 終了コード) を比べ、木走査のものを返す。
fn three_way(name: &str, src: &str) -> (String, String, Option<i32>) {
    let t = Tmp::new(name, src);
    let chk = run(&["check"], &t.0);
    assert!(chk.status.success(), "{}: ksn check が通らない: {}{}", name, text(&chk.stdout), text(&chk.stderr));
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

const SHOW: &str = r#"
fn t.show(k: &str, v: u64) -> () uses [alloc, io.console] panics never
    let mut s = std.string.String.new()
    core.mem.drop(s.push_str(k))
    core.mem.drop(s.push_str("="))
    core.mem.drop(s.push_u64(v))
    core.mem.drop(std.io.print_line(s.as_str()))
end t.show
"#;

/// `&'static` で返したタプル・配列・構造体の参照が、別の呼び出しで枠を使った後も static の値を指す
/// (以前は使うたびに初期化式から一時の値を作り直し、VM は use after free、ネイティブは壊れた値になった)。
#[test]
fn static_ref_returned_as_static_agrees() {
    let src = format!("{}{}", RET_REF, SHOW);
    let (out, _, code) = three_way("static_ret_ref", &src);
    assert_eq!(out, "k=198\np0=7\np1=8\na0=11\na3=44\nb=5\nn=6\n");
    assert_eq!(code, Some(0));
}

const RET_REF: &str = r#"static t.P: (u64, u64) = (7u64, 8u64)

static t.A: [u64; 4] = [11u64, 22u64, 33u64, 44u64]

static t.R: t.Rec = t.mk_rec()

type t.Rec
    b: u64
    n: u64
end t.Rec

fn t.clobber(n: u64) -> u64 uses [] panics may
    let z = [n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n]
    z[0usize].wrapping_add(z[15usize])
end t.clobber

fn t.getp() -> &'static (u64, u64) uses [] panics never
    &t.P
end t.getp

fn t.geta() -> &'static [u64; 4] uses [] panics never
    &t.A
end t.geta

fn t.getr() -> &'static t.Rec uses [] panics never
    &t.R
end t.getr

fn t.mk_rec() -> t.Rec const uses [] panics never
    t.Rec {
        b: 5u64
        n: 6u64
    }
end t.mk_rec

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics may
    let rp = t.getp()
    let ra = t.geta()
    let rr = t.getr()
    let k = t.clobber(99u64)
    t.show("k", k)
    let (p0, p1) = *rp
    t.show("p0", p0)
    t.show("p1", p1)
    t.show("a0", ra[0usize])
    t.show("a3", ra[3usize])
    t.show("b", rr.b)
    t.show("n", rr.n)
    Ok(())
end t.main
"#;

/// 欄に Atomic を持つ static: `&t.H` の参照・`&'static` を返す関数・`&t.H` を受ける関数の
/// どれから `fetch_add` しても同じセルに届く。Atomic そのものの static の `&t.C` を関数に渡す形も同じ場所。
#[test]
fn static_field_atomic_is_one_cell() {
    let src = format!("{}{}", FIELD_ATOMIC, SHOW);
    let (out, _, code) = three_way("static_field_atomic", &src);
    assert_eq!(out, "old=0\nc=15\na=3\nn=2\n");
    assert_eq!(code, Some(0));
}

const FIELD_ATOMIC: &str = r#"static t.H: t.Holder = t.mk_h()

static t.C: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)

type t.Holder
    a: u64
    c: core.sync.AtomicU64
end t.Holder

fn t.bump(h: &t.Holder, d: u64) -> u64 uses [] panics never
    h.c.fetch_add(d, core.sync.Ordering.SeqCst)
end t.bump

fn t.bumpc(a: &core.sync.AtomicU64) -> () uses [] panics never
    core.mem.drop(a.fetch_add(1u64, core.sync.Ordering.SeqCst))
end t.bumpc

fn t.get() -> &'static t.Holder uses [] panics never
    &t.H
end t.get

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics never
    let r1 = &t.H
    let old = r1.c.fetch_add(1u64, core.sync.Ordering.SeqCst)
    t.show("old", old)
    core.mem.drop(t.get().c.fetch_add(2u64, core.sync.Ordering.SeqCst))
    core.mem.drop(t.bump(&t.H, 4u64))
    core.mem.drop(r1.c.fetch_add(8u64, core.sync.Ordering.SeqCst))
    let r2 = &t.H
    t.show("c", r2.c.load(core.sync.Ordering.SeqCst))
    t.show("a", r2.a)
    t.bumpc(&t.C)
    let rc = &t.C
    core.mem.drop(rc.fetch_add(1u64, core.sync.Ordering.SeqCst))
    t.show("n", t.C.load(core.sync.Ordering.SeqCst))
    Ok(())
end t.main

fn t.mk_h() -> t.Holder const uses [] panics never
    t.Holder {
        a: 3u64
        c: core.sync.AtomicU64.new(0u64)
    }
end t.mk_h
"#;

/// 4 本のスレッドが同時に初めて使っても、初期化は 1 度だけ (旗が 1 の間は待つ) で、全員が同じセルに足す。
#[test]
fn static_first_use_from_threads_is_once() {
    let (out, _, code) = three_way("static_threads", THREADS);
    assert_eq!((out.as_str(), code), ("ok\n", Some(0)));
}

const THREADS: &str = r#"static t.H: t.Holder = t.mk_h()

type t.Holder
    a: u64
    c: core.sync.AtomicU64
end t.Holder

fn t.mk_h() -> t.Holder const uses [] panics never
    t.Holder {
        a: 3u64
        c: core.sync.AtomicU64.new(0u64)
    }
end t.mk_h

fn t.worker() -> std.thread.JoinHandle<(), std.alloc.System> uses [alloc, thread] panics may
    let spawned = std.thread.spawn(
        std.alloc.SYSTEM,
        fn() -> () capture [] {
            let mut i = 0u32
            while i < 1000u32 {
                let r = &t.H
                core.mem.drop(r.c.fetch_add(1u64, core.sync.Ordering.SeqCst))
                i = i + 1u32
            }
        },
    )
    match spawned {
        Ok(handle) => handle
        Err(_e) => core.panic.panic("spawn failed")
    }
end t.worker

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console, thread] panics may
    let a = t.worker()
    let b = t.worker()
    let c = t.worker()
    let d = t.worker()
    a.join()
    b.join()
    c.join()
    d.join()
    let r = &t.H
    core.check.eq(r.c.load(core.sync.Ordering.SeqCst), 4000u64)
    std.io.print_line("ok")?
    Ok(())
end t.main
"#;

/// `&t.S` は何度とっても同じ番地 (ネイティブ)。VM はピンが 2 つあるパッケージを理由を出して下ろさない。
#[test]
fn static_address_is_stable() {
    let t = Tmp::new("static_addr", ADDR);
    std::fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\n\n[dependencies]", 1)).unwrap();
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(vm_err.contains("vm engine skipped") && vm_err.contains("ピンが 2 つ以上"), "{}", vm_err);
    let o = run(&["build", "--release"], &t.0);
    assert!(o.status.success(), "{}{}", text(&o.stdout), text(&o.stderr));
    let exe = t.0.join("target").join("release").join("t");
    assert!(common::artifact_is_native(&exe));
    let nat = Command::new(&exe).current_dir(&t.0).output().unwrap();
    assert_eq!(text(&nat.stdout), "P same\nN same\nA same\n");
}

const ADDR: &str = r#"static t.P: (u64, u64) = (7u64, 8u64)

static t.N: u64 = 5u64

static t.A: [u32; 3] = [1u32, 2u32, 3u32]

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    unsafe "ptr" "compare addresses" {
        let p = core.ptr.from_ref(&t.P)
        let q = core.ptr.from_ref(&t.P)
        if p == q {
            std.io.print_line("P same")?
        } else {
            std.io.print_line("P diff")?
        }
        let m = core.ptr.from_ref(&t.N)
        let n = core.ptr.from_ref(&t.N)
        if m == n {
            std.io.print_line("N same")?
        } else {
            std.io.print_line("N diff")?
        }
        let a = core.ptr.from_ref(&t.A)
        let b = core.ptr.from_ref(&t.A)
        if a == b {
            std.io.print_line("A same")?
        } else {
            std.io.print_line("A diff")?
        }
    }
    Ok(())
end t.main
"#;

/// Copy でない static を値で取り出す形 (V4 で検査が拒む予定) は、2 つの持ち主ができるので KIR は理由を出して下ろさない。
#[test]
fn static_move_out_is_refused() {
    let t = Tmp::new("static_move", &format!("{}{}", MOVE_OUT, SHOW));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(vm_err.contains("vm engine skipped") && vm_err.contains("Copy でない static t.S の値を取り出す形は下ろさない"), "{}", vm_err);
    let nat = run(&["build", "--release"], &t.0);
    let out = text(&nat.stdout) + &text(&nat.stderr);
    assert!(!nat.status.success() && out.contains("E9040") && out.contains("Copy でない static t.S"), "{}", out);
}

const MOVE_OUT: &str = r#"static t.S: t.Reg = t.mk_s()

type t.Reg
    names: std.vec.Vec<u64>
    count: u64
end t.Reg

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics never
    let v = t.S
    t.show("count", v.count)
    let rs = &t.S
    t.show("len", u64.from_usize(rs.names.len()))
    Ok(())
end t.main

fn t.mk_s() -> t.Reg const uses [] panics never
    t.Reg {
        names: std.vec.Vec.new()
        count: 3u64
    }
end t.mk_s
"#;

/// VM とネイティブ (release) の (標準出力, 終了コード) をそろえて返す (木走査は比べない)。
fn vm_and_native(name: &str, src: &str) -> (String, Option<i32>) {
    let t = Tmp::new(name, src);
    let chk = run(&["check"], &t.0);
    assert!(chk.status.success(), "{}: ksn check が通らない: {}{}", name, text(&chk.stdout), text(&chk.stderr));
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(!vm_err.contains("vm engine skipped"), "{}: VM が下ろせない: {}", name, vm_err);
    let (bt, exe, out) = build_native_strict(&format!("{}_native", name), src, true);
    let exe = exe.unwrap_or_else(|| panic!("{}: ネイティブの実行ファイルがない: {}", name, out));
    let nat = Command::new(&exe).current_dir(&bt.0).output().unwrap();
    assert_eq!((text(&nat.stdout), nat.status.code()), (text(&vm.stdout), vm.status.code()), "{}: ネイティブと VM が違う", name);
    (text(&vm.stdout), vm.status.code())
}

/// VM が理由 `why` を出して下ろさず、`ksn build --release` は E9040 で止まる。
fn refused(name: &str, src: &str, why: &str) {
    let t = Tmp::new(name, src);
    let vm = run(&["run", "--engine=vm"], &t.0);
    let vm_err = text(&vm.stderr);
    assert!(vm_err.contains("vm engine skipped") && vm_err.contains(why), "{}: {}", name, vm_err);
    let nat = run(&["build", "--release"], &t.0);
    let out = text(&nat.stdout) + &text(&nat.stderr);
    assert!(!nat.status.success() && out.contains("E9040") && out.contains(why), "{}: {}", name, out);
}

/// 配列の static を値で読むと写し (意味の基準 V1): `let mut a = t.A` を書き換えても `t.A` は変わらず、ループの中で読むたびに
/// もとの値になる。木走査は写さずに static そのものを書き換える (V1 の既知の誤り。木走査の廃止で解消) ので、VM とネイティブを
/// 意味の基準の値と比べる。
#[test]
fn static_array_value_is_a_copy() {
    let (out, code) = vm_and_native("static_arr_value", &format!("{}{}", ARR_VALUE, SHOW));
    assert_eq!(out, "k=18\na1=50\nb1=2\nr1=2\ntot=318\n");
    assert_eq!(code, Some(0));
}

const ARR_VALUE: &str = r#"static t.A: [u64; 4] = [1u64, 2u64, 3u64, 4u64]

fn t.clobber(n: u64) -> u64 uses [] panics may
    let z = [n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n]
    z[0usize].wrapping_add(z[15usize])
end t.clobber

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics may
    let mut a = t.A
    a[1usize] = 50u64
    let b = t.A
    let k = t.clobber(9u64)
    t.show("k", k)
    t.show("a1", a[1usize])
    t.show("b1", b[1usize])
    let r = &t.A
    t.show("r1", r[1usize])
    let mut tot = 0u64
    for i in core.iter.range(0usize, 3usize) {
        let mut c = t.A
        c[i] = c[i] + 100u64
        tot = tot + c[0usize] + c[1usize] + c[2usize]
    }
    t.show("tot", tot)
    Ok(())
end t.main
"#;

/// `&str` の配列の static は、要素 (大域の文字列を指す `fat`) を写してよい。値でも参照でも読める。
#[test]
fn static_str_array_agrees() {
    let (out, _, code) = three_way("static_str_arr", STR_ARR);
    assert_eq!(out, "cd\nef\n");
    assert_eq!(code, Some(0));
}

const STR_ARR: &str = r#"static t.NAMES: [&str; 3] = ["ab", "cd", "ef"]

static t.T: &[u64; 3] = &[1u64, 2u64, 3u64]

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    let n = t.NAMES
    std.io.print_line(n[1usize])?
    let r = &t.NAMES
    std.io.print_line(r[2usize])?
    Ok(())
end t.main
"#;

/// ループ・入れ子の欄の参照・総称の関数・クロージャの中の `&t.S`、スレッドから使う `&t.A` と欄の Atomic は、どれも同じ場所。
#[test]
fn static_place_in_loops_generics_closures_threads() {
    let (out, _, code) = three_way("static_place_b1", &format!("{}{}", PLACE_MIX, SHOW));
    assert_eq!(out, "tot=165\nk=6\npx=10\nfy=20\nsk=1\nsix=10\n");
    assert_eq!(code, Some(0));
    let (out, _, code) = three_way("static_place_d2", &format!("{}{}", PLACE_THREADS, SHOW));
    assert_eq!(out, "c=110\nsum=10\nfb=7\n");
    assert_eq!(code, Some(0));
}

const PLACE_MIX: &str = r#"static t.S: t.Outer = t.mk()

type t.Inner
    x: u64
    y: u64
end t.Inner

type t.Outer
    k: u64
    inner: t.Inner
end t.Outer

fn t.clobber(n: u64) -> u64 uses [] panics may
    let z = [n, n, n, n, n, n, n, n, n, n, n, n, n, n, n, n]
    z[0usize].wrapping_add(z[15usize])
end t.clobber

fn t.inner() -> &'static t.Inner uses [] panics never
    let o = &t.S
    &o.inner
end t.inner

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics may
    let mut tot = 0u64
    for i in core.iter.range(0u64, 5u64) {
        let r = t.inner()
        tot = tot + r.x + r.y + i
        let o = &t.S
        tot = tot + o.k
    }
    t.show("tot", tot)
    let local = t.Inner {
        x: 1u64
        y: 2u64
    }
    let p = t.pick(t.inner(), &local, true)
    let k = t.clobber(3u64)
    t.show("k", k)
    t.show("px", p.x)
    let f = fn() -> u64 capture [] {
        t.inner().y
    }
    t.show("fy", f())
    let s = t.S
    t.show("sk", s.k)
    t.show("six", s.inner.x)
    Ok(())
end t.main

fn t.mk() -> t.Outer const uses [] panics never
    t.Outer {
        k: 1u64
        inner: t.Inner {
            x: 10u64
            y: 20u64
        }
    }
end t.mk

fn t.pick['a, T](a: &'a T, b: &'a T, first: bool) -> &'a T uses [] panics never
    if first {
        a
    } else {
        b
    }
end t.pick
"#;

const PLACE_THREADS: &str = r#"static t.A: [u64; 4] = [1u64, 2u64, 3u64, 4u64]

static t.B: [u32; 3] = [7u32, 8u32, 9u32]

static t.H: t.Holder = t.mk_h()

type t.Holder
    a: u64
    c: core.sync.AtomicU64
end t.Holder

fn t.first[T: core.ops.Copy](a: &[T; 3]) -> T uses [] panics may
    a[0usize]
end t.first

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console, thread] panics may
    let x = t.worker(1u64)
    let y = t.worker(10u64)
    x.join()
    y.join()
    let h = &t.H
    t.show("c", h.c.load(core.sync.Ordering.SeqCst))
    t.show("sum", t.sum(&t.A))
    t.show("fb", u64.from_u32(t.first(&t.B)))
    Ok(())
end t.main

fn t.mk_h() -> t.Holder const uses [] panics never
    t.Holder {
        a: 3u64
        c: core.sync.AtomicU64.new(0u64)
    }
end t.mk_h


fn t.sum(s: &[u64]) -> u64 uses [] panics may
    let mut acc = 0u64
    for x in s {
        acc = acc + *x
    }
    acc
end t.sum

fn t.worker(k: u64) -> std.thread.JoinHandle<(), std.alloc.System> uses [alloc, thread] panics may
    let spawned = std.thread.spawn(
        std.alloc.SYSTEM,
        fn() -> () capture [move k] {
            let a = &t.A
            for j in core.iter.range(0usize, 4usize) {
                let h = &t.H
                core.mem.drop(h.c.fetch_add(a[j] * k, core.sync.Ordering.SeqCst))
            }
        },
    )
    match spawned {
        Ok(handle) => handle
        Err(_e) => core.panic.panic("spawn failed")
    }
end t.worker
"#;

/// 内部可変の値 (欄の Atomic) を持つ const は使うたびに新しい値 (意味の基準 V3) で、木走査 (1 度だけ評価して覚える) と結果が
/// 違う。`&t.K` を通した書き込み・`let k = t.K` の写し・ループの中の `&t.K` のどれも、VM は理由を出して下ろさず、
/// --release は E9040 にする (以前は VM とネイティブが黙って n=0 になった。検査器が拒むまでの断り)。
#[test]
fn const_with_interior_is_refused() {
    let why = "定数 t.K の型が内部可変の値";
    refused("const_interior_ref", &format!("{}{}", CONST_INTERIOR, SHOW), why);
    refused("const_interior_copy", &format!("{}{}", CONST_INTERIOR_COPY, SHOW), why);
}

const CONST_INTERIOR: &str = r#"const t.K: t.Holder = t.mk_k()

type t.Holder
    n: core.sync.AtomicU64
end t.Holder

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics never
    let r1 = &t.K
    core.mem.drop(r1.n.fetch_add(1u64, core.sync.Ordering.SeqCst))
    let r2 = &t.K
    t.show("n", r2.n.load(core.sync.Ordering.SeqCst))
    Ok(())
end t.main

fn t.mk_k() -> t.Holder const uses [] panics never
    t.Holder {
        n: core.sync.AtomicU64.new(0u64)
    }
end t.mk_k
"#;

const CONST_INTERIOR_COPY: &str = r#"const t.K: t.Holder = t.mk_k()

type t.Holder
    n: core.sync.AtomicU64
end t.Holder

fn t.main() -> Result<(), std.io.Error> uses [alloc, io.console] panics never
    let k = t.K
    let r1 = &k
    core.mem.drop(r1.n.fetch_add(1u64, core.sync.Ordering.SeqCst))
    let k2 = t.K
    let r2 = &k2
    t.show("n", r2.n.load(core.sync.Ordering.SeqCst))
    for i in core.iter.range(0u64, 3u64) {
        let r3 = &t.K
        t.show("l", r3.n.fetch_add(i, core.sync.Ordering.SeqCst))
    }
    Ok(())
end t.main

fn t.mk_k() -> t.Holder const uses [] panics never
    t.Holder {
        n: core.sync.AtomicU64.new(0u64)
    }
end t.mk_k
"#;

/// 配列への参照・配列を要素に持つタプルの static は、場所の形が値の形と合わないので理由を出して下ろさない (以前は KIR の検証の
/// 内部メッセージ・タプルの要素の型の食い違いで落ちた)。
#[test]
fn static_with_inner_array_is_refused() {
    let why = "配列への参照・配列を要素に持つタプルの static";
    refused("static_ref_arr", REF_ARR, why);
    refused("static_tuple_arr", TUPLE_ARR, why);
}

const REF_ARR: &str = r#"static t.T: &[u64; 3] = &[1u64, 2u64, 3u64]

fn t.get() -> &'static [u64; 3] uses [] panics never
    t.T
end t.get

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    let r = t.get()
    if r[1usize] == 2u64 {
        std.io.print_line("ok")?
    }
    Ok(())
end t.main
"#;

const TUPLE_ARR: &str = r#"static t.TA: ([u64; 3], u64) = ([1u64, 2u64, 3u64], 4u64)

fn t.main() -> Result<(), std.io.Error> uses [io.console] panics may
    let (a, b) = t.TA
    if b == 4u64 && a[1usize] == 2u64 {
        std.io.print_line("ok")?
    }
    Ok(())
end t.main
"#;
