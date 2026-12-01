//! 値を捨てる時点 (意味の基準 D1・D2): 最後の持ち主が手放した時点で捨てる。別の束縛へ move した値は移った先のスコープの終わり、
//! 値で渡した引数は呼ばれた側の終わり、move で取り込んだクロージャは `core.mem.drop(c)`・値で渡した先の終わり。
//! ロックのガードも同じ規則 (同じ `Mutex` をもう 1 度 `lock` して deadlock にならないことで見る)。木走査・VM・ネイティブを比べる。

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOML: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n";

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
        fs::write(d.join("src").join("t.ksnl"), src).unwrap();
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
        assert!(!err.contains("vm engine skipped"), "{}: {}", e, err);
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

/// ガードを別の束縛へ move すると、移った先のスコープの終わりでロックを離す (3 実行系)。
#[test]
fn guard_moved_to_inner_binding_unlocks_at_its_scope_end() {
    all_ok("guard_move", P3, &["--engine=tree", "--engine=vm"], true);
}

/// 木走査 (VM が下ろせないときの退避先): ガードを値で渡した先・ガードを取り込んだクロージャの `core.mem.drop(c)` で離す。
#[test]
fn tree_walker_releases_guard_passed_by_value_or_captured() {
    for (n, p) in [("guard_arg", P5), ("guard_cap", P6)] {
        let t = Tmp::new(n, p);
        let o = run(&["run", "--engine=tree"], &t.0);
        assert_eq!((o.status.code(), text(&o.stdout)), (Some(0), "ok\n".to_string()), "{}: {}", n, text(&o.stderr));
    }
}

const P1: &str = r#"static t.LOG: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64) pub

type t.D
    id: u64
end t.D

impl core.ops.Drop for t.D
fn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop
    t.mark(self.id)
end t.D.drop

fn t.main() -> () uses [io.console] panics may
    let a = t.D {
        id: 1u64
    }
    {
        let b = a
        core.mem.drop(b.id)
        t.mark(5u64)
    }
    t.mark(6u64)
    let a2 = t.D {
        id: 2u64
    }
    t.take(a2)
    t.mark(8u64)
    let a3 = t.D {
        id: 3u64
    }
    {
        let c = fn() -> () capture [move a3] {
            core.mem.drop(a3.id)
        }
        c()
        t.mark(4u64)
    }
    t.mark(9u64)
    let a4 = t.D {
        id: 1u64
    }
    let c4 = fn() -> () capture [move a4] {
        core.mem.drop(a4.id)
    }
    core.mem.drop(c4)
    t.mark(2u64)
    let v = t.LOG.load(core.sync.Ordering.SeqCst)
    core.check.eq(v, 51_672_843_912u64)
    core.mem.drop(std.io.print_line("ok"))
end t.main

fn t.mark(n: u64) -> () uses [] panics never
    let old = t.LOG.load(core.sync.Ordering.SeqCst)
    t.LOG.store(old.wrapping_mul(10u64).wrapping_add(n), core.sync.Ordering.SeqCst)
end t.mark

fn t.take(d: t.D) -> () uses [] panics never
    core.mem.drop(d.id)
    t.mark(7u64)
end t.take
"#;

const P2: &str = r#"static t.LOG: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64) pub

type t.D
    id: u64
end t.D

impl core.ops.Drop for t.D
fn t.D.drop(self: &mut t.D) -> () uses [] panics never impls core.ops.Drop
    t.mark(self.id)
end t.D.drop

fn t.keep[F: core.ops.Fn<(), (), E, P>, E: uses, P: panics](_f: F) -> () uses [] panics never
    t.mark(7u64)
end t.keep

fn t.main() -> () uses [io.console] panics may
    let a = t.D {
        id: 1u64
    }
    let c = fn() -> () capture [move a] {
        core.mem.drop(a.id)
    }
    t.keep(c)
    t.mark(8u64)
    let a2 = t.D {
        id: 2u64
    }
    let c2 = fn() -> () capture [move a2] {
        core.mem.drop(a2)
    }
    t.once(c2)
    t.mark(8u64)
    let a3 = t.D {
        id: 3u64
    }
    let c3 = fn() -> () capture [move a3] {
        core.mem.drop(a3)
    }
    c3()
    t.mark(9u64)
    let v = t.LOG.load(core.sync.Ordering.SeqCst)
    core.check.eq(v, 71_827_839u64)
    core.mem.drop(std.io.print_line("ok"))
end t.main

fn t.mark(n: u64) -> () uses [] panics never
    let old = t.LOG.load(core.sync.Ordering.SeqCst)
    t.LOG.store(old.wrapping_mul(10u64).wrapping_add(n), core.sync.Ordering.SeqCst)
end t.mark

fn t.once[F: core.ops.FnOnce<(), (), E, P>, E: uses, P: panics](f: F) -> () uses [E] panics P
    f()
    t.mark(7u64)
end t.once
"#;

const P3: &str = r#"static t.S: std.sync.Mutex<u32> = std.sync.Mutex.new(0u32)

fn t.main() -> () uses [io.console, thread] panics never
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

fn t.main() -> () uses [io.console, thread] panics never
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

fn t.main() -> () uses [io.console, thread] panics never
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
