//! 値を捨てる時点 (意味の基準 D1・D2): 最後の持ち主が手放した時点で捨てる。別の束縛へ move した値は移った先のスコープの終わり、
//! 値で渡した引数は呼ばれた側の終わり、move で取り込んだクロージャは `core.mem.drop(c)`・値で渡した先の終わり。
//! ロックのガードも同じ規則 (同じ `Mutex` をもう 1 度 `lock` して deadlock にならないことで見る)。木走査・VM・ネイティブを比べる。

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOML: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[unsafe]\nmodules = [\"t\"]\n\n[dependencies]\n";

fn run(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ksn")).args(args).current_dir(cwd).output().expect("spawn ksn")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str, src: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ksn_do_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(d.join("kasane.toml"), TOML).unwrap();
        fs::write(d.join("kasane.lock"), "version = 1\n").unwrap();
        fs::write(d.join("src").join("t.ksn"), src).unwrap();
        // 定義の並びなどは ksn fmt に任せる (前置きと本体を連ねて作るので)。
        run(&["fmt"], &d);
        Tmp(d)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        scratch::remove(&self.0);
    }
}

/// `engines` の実行系で走らせて "ok" を出すこと (VM が退避したら失敗)。`native` ならネイティブも。
fn all_ok(name: &str, src: &str, engines: &[&str], native: bool) {
    let t = Tmp::new(name, src);
    let c = run(&["check"], &t.0);
    assert_eq!(c.status.code(), Some(0), "check: {}{}", text(&c.stdout), text(&c.stderr));
    for e in engines {
        let o = run(&["run", e], &t.0);
        let err = text(&o.stderr);
        assert!(!err.contains("E9040"), "{}: {}", e, err);
        assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), "ok\n".to_string()), "{}: {}", e, err);
    }
    if native && !cfg!(windows) {
        let cache = scratch::Scratch::at(format!("ksn_cache_do_{}_{}", std::process::id(), name));
        let b = Command::new(env!("CARGO_BIN_EXE_ksn")).args(["build", "--release"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
        let _ = fs::remove_dir_all(&cache);
        assert_eq!(b.status.code(), Some(0), "build: {}{}", text(&b.stdout), text(&b.stderr));
        let o = Command::new(t.0.join("target").join("release").join("t")).output().unwrap();
        assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), "ok\n".to_string()), "native: {}", text(&o.stderr));
    }
}

/// 手書きの `Drop`: 別の束縛への move・値で渡した引数・クロージャの束縛のスコープ・`core.mem.drop(c)`。
#[test]
fn drop_moved_values_at_the_last_owner() {
    all_ok("moved", P1, &["--engine=vm"], true);
}

/// クロージャを値で渡した先の終わり・FnOnce の呼び出しの終わり。
#[test]
fn drop_closure_captures_where_the_closure_is_released() {
    all_ok("closure", P2, &["--engine=vm"], true);
}

/// 取り込んだ値を FnOnce の境界へ値で渡す形 (Fn のクロージャ) は、呼び出しの後で捨てると遅いので、黙って違う順にせず断る。
#[test]
fn closure_with_drop_capture_to_fnonce_bound_is_refused() {
    let t = Tmp::new("fnonce", &P2.replace("core.mem.drop(a2)\n", "core.mem.drop(a2.id)\n"));
    let o = run(&["build", "--release"], &t.0);
    let out = text(&o.stdout) + &text(&o.stderr);
    assert_ne!(o.status.code(), Some(0), "{}", out);
    assert!(out.contains("E9040") && out.contains("FnOnce の境界"), "{}", out);
}

/// ガードを別の束縛へ move すると、移った先のスコープの終わりでロックを離す (VM・ネイティブ)。
#[test]
fn guard_moved_to_inner_binding_unlocks_at_its_scope_end() {
    all_ok("guard_move", P3, &["--engine=vm"], true);
}

/// FnOnce のクロージャを、一度も呼ばない FnOnce の境界へ値で渡すと、取り込みは呼び先の終わりで捨てる (7 1 8)。
#[test]
fn fnonce_closure_never_called_drops_at_callee_end() {
    all_ok("never_called", &format!("{}{}", PRE, P7), &["--engine=vm"], true);
}

/// 値で受けたクロージャを呼び先がさらに値で渡す形 (転送)・FnOnce を呼ぶとは限らない形は、
/// 呼び出しの後で捨てると時点が合わないので、黙って違う順にせず断る 。
#[test]
fn forwarded_or_maybe_called_closure_with_drop_capture_is_refused() {
    let fwd = P8.to_string();
    let fwd_fn = P8.replace("core.ops.FnOnce", "core.ops.Fn");
    let maybe = P7.replace("_f: F)", "f: F)").replace("    t.p(lg, 7u64)\n", "    if t.yes(lg) {\n        f()\n    }\n    t.p(lg, 7u64)\n");
    for (n, p, why) in [("fwd", fwd, "呼ぶ以外に使う"), ("fwd_fn", fwd_fn, "呼ぶ以外に使う"), ("maybe", maybe, "必ず呼ぶとは限らない")] {
        let t = Tmp::new(n, &format!("{}{}", PRE, p));
        for args in [&["run", "--engine=vm"][..], &["build", "--release"][..]] {
            let o = run(args, &t.0);
            let out = text(&o.stdout) + &text(&o.stderr);
            assert_ne!(o.status.code(), Some(0), "{} {:?}: {}", n, args, out);
            assert!(out.contains(why), "{} {:?}: {}", n, args, out);
        }
    }
}

/// `Option<MutexGuard>` / `Result<MutexGuard, _>` を返す関数 (`try_lock` 相当): ガードは構造体の値になり、持ち主が移る。
/// 受け取った側が `if let` / `match` / 束縛 / `core.mem.drop` / 早い `return` のどの形で手放しても、ちょうど 1 度だけ外れる
/// (外れ漏れは次の `lock` が deadlock になるので、各形の後に `lock` し直して見る)。木走査の退避は無い。
const OG: &str = r#"static t.M: std.sync.Mutex<u32> = std.sync.Mutex.new(1u32) pub

fn t.try_it(c: bool) -> Option<std.sync.MutexGuard<'static, u32>> uses [state] panics never
    if c {
        Some(t.M.lock())
    } else {
        None
    }
end t.try_it

fn t.held() -> Option<std.sync.MutexGuard<'static, u32>> uses [state] panics never
    let g = t.M.lock()
    Some(g)
end t.held

fn t.res(c: bool) -> Result<std.sync.MutexGuard<'static, u32>, u32> uses [state] panics never
    if c {
        Ok(t.M.lock())
    } else {
        Err(7u32)
    }
end t.res

fn t.early(c: bool) -> u64 uses [state] panics never
    if let Some(g) = t.try_it(true) {
        if c {
            return 1u64
        }
        core.mem.drop(g)
    }
    2u64
end t.early

fn t.relock() -> () uses [state] panics never
    let l = t.M.lock()
    core.mem.drop(l)
end t.relock

fn t.main() -> () uses [io.console.out, state] panics never
    if let Some(g) = t.try_it(true) {
        core.mem.drop(g)
    }
    t.relock()
    core.mem.drop(t.try_it(true))
    t.relock()
    let o = t.try_it(true)
    core.mem.drop(o)
    t.relock()
    if let Some(g) = t.try_it(false) {
        core.mem.drop(g)
    }
    t.relock()
    match t.held() {
        Some(_) => core.mem.drop(1u8)
        None => core.mem.drop(0u8)
    }
    t.relock()
    if let Ok(_) = t.res(true) {
        core.mem.drop(1u8)
    }
    t.relock()
    if let Err(e) = t.res(false) {
        core.mem.drop(e)
    }
    t.relock()
    let o2 = t.try_it(true)
    if let Some(_) = o2 {
        core.mem.drop(1u8)
    }
    core.mem.drop(o2)
    t.relock()
    let a = t.early(true)
    let b = t.early(false)
    if a != 1u64 || b != 2u64 {
        core.mem.drop(std.io.print_line("bad early"))
    }
    t.relock()
    if let Some(g0) = t.try_it(true) {
        let mut g = g0
        *g.get_mut() = 9u32
    }
    if let Some(g) = t.try_it(true) {
        if *g.get() == 9u32 {
            core.mem.drop(std.io.print_line("ok"))
        }
    }
end t.main
"#;

#[test]
fn option_and_result_of_a_guard_run_and_unlock_exactly_once() {
    all_ok("opt_guard", OG, &["--engine=vm"], true);
}

/// 返ってきたガードは受け取った側が持つ間ずっと保たれる (呼んだ関数の終わりで外れない): 保つ間の `lock` は deadlock になる (VM)。
#[test]
fn a_returned_guard_stays_held_by_the_caller() {
    let src = OG.split("fn t.main()").next().unwrap().to_string() + r#"
fn t.main() -> () uses [state] panics never
    if let Some(g) = t.try_it(true) {
        let l = t.M.lock()
        core.mem.drop(l)
        core.mem.drop(g)
    }
end t.main
"#;
    let t = Tmp::new("opt_guard_held", &src);
    let o = run(&["run", "--engine=vm"], &t.0);
    let out = text(&o.stdout) + &text(&o.stderr);
    assert!(!out.contains("E9040") && out.contains("deadlock"), "{}", out);
}

/// ガードを値で渡す呼び出し (`t.take(g)`) は、ガードを構造体の値にして呼び先へ移す (呼び先の終わりで 1 度だけ外れる)。VM・ネイティブとも走る。
#[test]
fn a_guard_passed_by_value_runs_and_unlocks_in_the_callee() {
    all_ok("guard_arg", P5, &["--engine=vm"], true);
}

/// ガードを move で取り込むクロージャは、VM に下ろさず E9040 で止める (外す時点を合わせられない形。
/// 木走査の退避先は廃止したので、走らせずに止まる)。
#[test]
fn guard_capture_forms_stop_with_e9040() {
    for (n, p) in [
        ("guard_cap_scope", P9.to_string()),
        ("guard_cap_moved", P9.replace("        c()\n", "        let d = c\n        d()\n")),
        ("guard_cap", P6.to_string()),
    ] {
        let t = Tmp::new(n, &p);
        let o = run(&["run", "--engine=vm"], &t.0);
        assert_eq!((o.status.code(), text(&o.stdout)), (Some(1), String::new()), "{}: {}", n, text(&o.stderr));
        assert!(text(&o.stderr).contains("E9040"), "{}: {}", n, text(&o.stderr));
    }
}

const P1: &str = r#"type t.D
    id: u64
    log: *mut u64
end t.D

impl core.ops.Drop for t.D
fn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop
    t.mark(self.log, self.id)
end t.D.drop

fn t.main() -> () uses [io.console.out] panics may
    let mut log = 0u64
    let lg = unsafe "drop" "the drop log of the test" {
        core.ptr.from_mut(&mut log)
    }
    let a = t.D {
        id: 1u64
        log: lg
    }
    {
        let b = a
        core.mem.drop(b.id)
        t.mark(lg, 5u64)
    }
    t.mark(lg, 6u64)
    let a2 = t.D {
        id: 2u64
        log: lg
    }
    t.take(lg, a2)
    t.mark(lg, 8u64)
    let a3 = t.D {
        id: 3u64
        log: lg
    }
    {
        let c = fn() -> () capture [move a3] {
            core.mem.drop(a3.id)
        }
        c()
        t.mark(lg, 4u64)
    }
    t.mark(lg, 9u64)
    let a4 = t.D {
        id: 1u64
        log: lg
    }
    let c4 = fn() -> () capture [move a4] {
        core.mem.drop(a4.id)
    }
    core.mem.drop(c4)
    t.mark(lg, 2u64)
    let v = unsafe "drop" "read the drop log" {
        core.ptr.read(core.ptr.as_const(lg))
    }
    core.check.eq(v, 51_672_843_912u64)
    core.mem.drop(std.io.print_line("ok"))
end t.main

fn t.mark(log: *mut u64, n: u64) -> () uses [] panics never
    unsafe "drop" "append to the drop log owned by the test" {
        let old = core.ptr.read(core.ptr.as_const(log))
        let v63 = core.num.Wrapping.new(old)
        let w63 = (v63 * core.num.Wrapping.new(10u64) + core.num.Wrapping.new(n)).get()
        core.ptr.write(log, w63)
    }
end t.mark

fn t.take(lg: *mut u64, d: t.D) -> () uses [] panics never
    core.mem.drop(d.id)
    t.mark(lg, 7u64)
end t.take
"#;

const P2: &str = r#"type t.D
    id: u64
    log: *mut u64
end t.D

impl core.ops.Drop for t.D
fn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop
    t.mark(self.log, self.id)
end t.D.drop

fn t.keep[F: core.ops.Fn<(), (), E, P>, E: uses, P: panics](lg: *mut u64, _f: F) -> () uses [] panics never
    t.mark(lg, 7u64)
end t.keep

fn t.main() -> () uses [io.console.out] panics may
    let mut log = 0u64
    let lg = unsafe "drop" "the drop log of the test" {
        core.ptr.from_mut(&mut log)
    }
    let a = t.D {
        id: 1u64
        log: lg
    }
    let c = fn() -> () capture [move a] {
        core.mem.drop(a.id)
    }
    t.keep(lg, c)
    t.mark(lg, 8u64)
    let a2 = t.D {
        id: 2u64
        log: lg
    }
    let c2 = fn() -> () capture [move a2] {
        core.mem.drop(a2)
    }
    t.once(lg, c2)
    t.mark(lg, 8u64)
    let a3 = t.D {
        id: 3u64
        log: lg
    }
    let c3 = fn() -> () capture [move a3] {
        core.mem.drop(a3)
    }
    c3()
    t.mark(lg, 9u64)
    let v = unsafe "drop" "read the drop log" {
        core.ptr.read(core.ptr.as_const(lg))
    }
    core.check.eq(v, 71_827_839u64)
    core.mem.drop(std.io.print_line("ok"))
end t.main

fn t.mark(log: *mut u64, n: u64) -> () uses [] panics never
    unsafe "drop" "append to the drop log owned by the test" {
        let old = core.ptr.read(core.ptr.as_const(log))
        let v57 = core.num.Wrapping.new(old)
        let w57 = (v57 * core.num.Wrapping.new(10u64) + core.num.Wrapping.new(n)).get()
        core.ptr.write(log, w57)
    }
end t.mark

fn t.once[F: core.ops.FnOnce<(), (), E, P>, E: uses, P: panics](lg: *mut u64, f: F) -> () uses [E] panics P
    f()
    t.mark(lg, 7u64)
end t.once
"#;

const P3: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [io.console.out, state] panics never
    let g = t.S.lock()
    {
        let h = g
        core.mem.drop(*h.get())
    }
    let g2 = t.S.lock()
    core.mem.drop(*g2.get())
    core.mem.drop(g2)
    core.mem.drop(std.io.print_line("ok"))
end t.main
"#;

const P5: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [io.console.out, state] panics never
    let g = t.S.lock()
    t.take(g)
    let g2 = t.S.lock()
    core.mem.drop(g2)
    core.mem.drop(std.io.print_line("ok"))
end t.main

fn t.take(g: std.sync.MutexGuard<u32>) -> () uses [] panics never
    core.mem.drop(*g.get())
end t.take
"#;

const P6: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [io.console.out, state] panics never
    let g = t.S.lock()
    let c = fn() -> () capture [move g] {
        core.mem.drop(*g.get())
    }
    c()
    core.mem.drop(c)
    let g2 = t.S.lock()
    core.mem.drop(g2)
    core.mem.drop(std.io.print_line("ok"))
end t.main
"#;

/// 手書きの Drop の値 (捨てると番号を、値の持つ生ポインタが指す `main` の局所の履歴に足す) と結果の確かめ。
/// `Drop` は `uses []` なので `state` の Atomic は使えない (E4021)。
const PRE: &str = r#"type t.D
    id: u64
    log: *mut u64
end t.D

impl core.ops.Drop for t.D
fn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop
    t.p(self.log, self.id)
end t.D.drop

fn t.fin(lg: *mut u64, want: u64) -> () uses [io.console.out] panics may
    let v = unsafe "drop" "read the drop log" {
        core.ptr.read(core.ptr.as_const(lg))
    }
    core.check.eq(v, want)
    core.mem.drop(std.io.print_line("ok"))
end t.fin

fn t.p(log: *mut u64, n: u64) -> () uses [] panics never
    unsafe "drop" "append to the drop log owned by the test" {
        let old = core.ptr.read(core.ptr.as_const(log))
        let v14 = core.num.Wrapping.new(old)
        let w14 = (v14 * core.num.Wrapping.new(10u64) + core.num.Wrapping.new(n)).get()
        core.ptr.write(log, w14)
    }
end t.p

fn t.yes(lg: *mut u64) -> bool uses [] panics never
    let v = unsafe "drop" "read the drop log" {
        core.ptr.read(core.ptr.as_const(lg))
    }
    v < 1_000_000_000_000u64
end t.yes
"#;

const P7: &str = r#"fn t.ignore[F: core.ops.FnOnce<(), (), E, P>, E: uses, P: panics](lg: *mut u64, _f: F) -> () uses [E] panics P
    t.p(lg, 7u64)
end t.ignore

fn t.main() -> () uses [io.console.out] panics may
    let mut log = 0u64
    let lg = unsafe "drop" "the drop log of the test" {
        core.ptr.from_mut(&mut log)
    }
    let a = t.D {
        id: 1u64
        log: lg
    }
    let c = fn() -> () capture [move a] {
        core.mem.drop(a)
    }
    t.ignore(lg, c)
    t.p(lg, 8u64)
    t.fin(lg, 718u64)
end t.main
"#;

const P8: &str = r#"fn t.inner[F: core.ops.FnOnce<(), (), E, P>, E: uses, P: panics](lg: *mut u64, f: F) -> () uses [E] panics P
    f()
    t.p(lg, 7u64)
end t.inner

fn t.main() -> () uses [io.console.out] panics may
    let mut log = 0u64
    let lg = unsafe "drop" "the drop log of the test" {
        core.ptr.from_mut(&mut log)
    }
    let a = t.D {
        id: 1u64
        log: lg
    }
    let c = fn() -> () capture [move a, move lg] {
        t.p(lg, (core.num.Wrapping.new(a.id) + core.num.Wrapping.new(2u64)).get())
    }
    t.outer(lg, c)
    t.p(lg, 9u64)
    t.fin(lg, 31_789u64)
end t.main

fn t.outer[F: core.ops.Fn<(), (), E, P>, E: uses, P: panics](lg: *mut u64, f: F) -> () uses [E] panics P
    t.inner(lg, f)
    t.p(lg, 8u64)
end t.outer
"#;

const P9: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [io.console.out, state] panics never
    let g = t.S.lock()
    {
        let c = fn() -> () capture [move g] {
            core.mem.drop(*g.get())
        }
        c()
    }
    let g2 = t.S.lock()
    core.mem.drop(g2)
    core.mem.drop(std.io.print_line("ok"))
end t.main
"#;
