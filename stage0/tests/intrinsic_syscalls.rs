//! intrinsic が実際に使うシステムコールを `strace` で記録し、公理の表 (`kir_intrinsics`、`.sigx` の印 `//@ sys=`) の申告と照らす
//! (信頼の変換 4.3 の (1)、改修計画 D4)。申告は「使いうる」の上界なので、記録 ⊆ 申告 ∪ 実行時の基本表で見る。
//! 起動 (動的リンカ・ランタイムの初期化) のシステムコールは、同じ手順の基準のプログラム (print_line だけ) の記録を引いて除く。
//! `strace` が無い・Linux でない・`KSN_SYSCALL_TRACE=1` でないときは何もしない (opt-in。CI では手で回す)。静的な照合は `confine_sys` の試験。

mod common;
#[path = "common/scratch.rs"]
mod scratch;

use common::*;
use std::collections::BTreeSet;
use std::process::Command;

/// 基準のプログラム。ほかの例はこれに 1 つの機能を足す。
const BASE: &str = "fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    std.io.print_line(\"x\")?
    Ok(())
end t.main
";

fn strace_ok() -> bool {
    cfg!(target_os = "linux")
        && std::env::var("KSN_SYSCALL_TRACE").is_ok_and(|v| v == "1")
        && Command::new("strace").arg("-V").output().is_ok_and(|o| o.status.success())
}

/// 実行ファイルを `strace -f` で走らせ、出たシステムコール名の集合を返す。
fn trace(exe: &std::path::Path, cwd: &std::path::Path) -> BTreeSet<String> {
    let log = cwd.join("strace.out");
    let st = Command::new("strace").args(["-f", "-qq", "-o"]).arg(&log).arg(exe).current_dir(cwd).output().unwrap();
    assert!(st.status.success(), "{}", text(&st.stderr));
    let mut out = BTreeSet::new();
    for l in std::fs::read_to_string(&log).unwrap().lines() {
        let l = l.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
        if let Some((name, _)) = l.split_once('(') {
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
                out.insert(name.to_string());
            }
        }
    }
    out
}

fn declared(fqns: &[&str]) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    for f in fqns {
        let r = ksn_verify::kir_axioms::intrinsic(f).unwrap_or_else(|| panic!("{} が表に無い", f));
        s.extend(r.sys.iter().map(|x| x.to_string()));
    }
    s
}

/// 基準 + 1 機能のプログラムを作って走らせ、基準に無いシステムコールが申告 (と基本表) に入ることを見る。
fn case(name: &str, body_uses: &str, body: &str, fqns: &[&str]) {
    if !strace_ok() {
        eprintln!("skip {}: strace が無いか KSN_SYSCALL_TRACE=1 でない", name);
        return;
    }
    let (tb, pb, ob) = build_native_strict(&format!("{}_base", name), BASE, true);
    let base = trace(&pb.unwrap_or_else(|| panic!("基準が下りない: {}", ob)), &tb.0);
    let src = format!(
        "fn t.main() -> Result<(), std.io.Error> uses [io.console.out{}] panics may\n    std.io.print_line(\"x\")?\n{}    Ok(())\nend t.main\n",
        body_uses, body
    );
    let (t, p, o) = build_native_strict(name, &src, true);
    let seen = trace(&p.unwrap_or_else(|| panic!("{} が下りない: {}", name, o)), &t.0);
    let mut allow = declared(fqns);
    allow.extend(["exit_group", "write"].map(String::from));
    let extra: Vec<&String> = seen.difference(&base).filter(|s| !allow.contains(*s)).collect();
    assert!(extra.is_empty(), "{}: 申告に無いシステムコール {:?} (申告 {:?})", name, extra, allow);
}

#[test]
fn rand_fill_secure_syscalls_are_declared() {
    case("sys_rand", ", rand", "    let mut a = [0u8; 16]\n    core.check.is_true(std.rand.fill_secure(&mut a) is Ok(_))\n", &["std.rand.fill_secure"]);
}

#[test]
fn fs_exists_syscalls_are_declared() {
    case("sys_exists", ", io.fs.read", "    core.check.is_true(std.fs.exists(\"kasane.toml\"))\n", &["std.fs.os_exists"]);
}

#[test]
fn clock_syscalls_are_declared() {
    case("sys_clock", ", time.mono", "    let t = std.time.Instant.now()\n    let _ = t.elapsed()\n", &["std.time.Instant.now", "std.time.Instant.elapsed"]);
}
