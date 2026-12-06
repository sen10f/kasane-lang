//! 意味の基準の 4 番 (実行時) と 5 番の N4 (浮動小数の順序): VM (`ksn run`) とネイティブ (`ksn build`) が同じに振る舞う。
//! U1 null の生ポインタの読み書きは panic (101)、P1 標準入出力の OS エラーは Err (SIGPIPE で落ちない・閉じた記述子を開き直さない)、
//! T3 join したスレッドの表の項目は使い回す (VM で通算 1024 本を超えて spawn できる)。

#![allow(dead_code, unused_imports)]

mod common;

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use common::*;

fn pkg(name: &str) -> Tmp {
    let src = fs::read_to_string(root().join("stage0").join("tests").join("data").join("rt_semantics").join(format!("{}.ksnl", name))).unwrap();
    let t = Tmp::new_raw(&format!("rtsem_{}", name), &src);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\n\n[dependencies]", 1)).unwrap();
    t.fmt();
    t.effects();
    t
}

/// ネイティブの実行ファイル (debug)。下ろせなければ理由つきの退避 (ランチャー) を返す。
fn build(t: &Tmp) -> PathBuf {
    let cache = scratch::Scratch::at(format!("ksn_cache_rtsem_{}_{}", std::process::id(), t.0.file_name().unwrap().to_string_lossy()));
    let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).env("KSN_CACHE_DIR", &cache).output().unwrap();
    assert_native_or_reasoned_skip(&(text(&o.stdout) + &text(&o.stderr)));
    let p = t.0.join("target").join("debug").join(if cfg!(windows) { "t.exe" } else { "t" });
    let p = native_or_launcher(p, &(text(&o.stdout) + &text(&o.stderr)));
    let _ = fs::remove_dir_all(&cache);
    p
}

/// VM とネイティブのコマンド (同じ `t` の中で走らせる)。
fn both(t: &Tmp) -> Vec<Command> {
    let mut vm = Command::new(exe());
    vm.arg("run").current_dir(&t.0);
    let mut out = vec![vm];
    if !cfg!(windows) {
        let mut n = Command::new(build(t));
        n.current_dir(&t.0);
        out.push(n);
    }
    out
}

#[test]
fn null_pointer_read_and_write_panic_in_vm_and_native() {
    for (name, what) in [("null_read", "core.ptr.read"), ("null_write", "core.ptr.write")] {
        let t = pkg(name);
        // `panics never` の関数の中の読み (null_read の t.get) も、VM で退避せずネイティブの実体に下ろせる。
        if !cfg!(windows) {
            let o = Command::new(exe()).args(["build", "--backend", "llvm"]).current_dir(&t.0).output().unwrap();
            assert!(text(&o.stdout).contains("(native)") && !text(&o.stderr).contains("skipped"), "{}{}", text(&o.stdout), text(&o.stderr));
        }
        for mut c in both(&t) {
            let r = c.output().unwrap();
            assert!(!text(&r.stderr).contains("skipped"), "{}", text(&r.stderr));
            assert_eq!(r.status.code(), Some(101), "{}: {}{}", name, text(&r.stdout), text(&r.stderr));
            assert_eq!(text(&r.stdout), "start\n");
            assert!(text(&r.stderr).contains(&format!("panic: {}: null pointer dereference", what)), "{}", text(&r.stderr));
        }
    }
}

#[cfg(unix)]
#[test]
fn stdout_to_a_closed_pipe_returns_broken_pipe_instead_of_dying() {
    // 読み手が先に閉じた管へ print_line し続ける。SIGPIPE (141) で落ちず、Err(BrokenPipe) を受けて 0 で終わる。
    let t = pkg("broken_pipe");
    for mut c in both(&t) {
        let mut ch = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        drop(ch.stdout.take());
        let r = ch.wait_with_output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert!(text(&r.stderr).contains("broken pipe"), "{}", text(&r.stderr));
    }
}

#[cfg(unix)]
#[test]
fn closed_stdout_is_not_reopened_and_writes_fail_with_ebadf() {
    // 記述子 1 を閉じて起動する。print_line・Stdout.write は /dev/null へ黙って書かず EBADF (9) の Err。
    let t = pkg("closed_stdout");
    for c in both(&t) {
        let prog = c.get_program().to_owned();
        let args: Vec<_> = c.get_args().map(|a| a.to_owned()).collect();
        let r = Command::new("sh").arg("-c").arg("exec \"$0\" \"$@\" >&-").arg(prog).args(args).current_dir(&t.0).output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert!(text(&r.stderr).contains("badf ok"), "{}", text(&r.stderr));
    }
}

#[test]
fn joined_threads_free_their_table_entries() {
    // spawn と join を 3000 回 (VM の表は 1024 項目)。join した項目を使い回すので満杯にならない。
    let t = pkg("thread_reuse");
    for mut c in both(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert_eq!(text(&r.stdout), "threads ok\n");
    }
}

#[test]
fn float_sort_is_rejected_and_points_to_total_cmp() {
    // 意味の基準 N4: 浮動小数は Ord を持たない。`v.sort()`・配列・スライスの sort と binary_search を E2030 で拒み、total_cmp を案内する。
    let t = pkg("float_sort");
    let o = run(&["check"], &t.0);
    let out = text(&o.stdout) + &text(&o.stderr);
    assert_eq!(out.matches("E2030").count(), 4, "{}", out);
    assert!(out.contains("a.total_cmp(b)"), "{}", out);
}

#[test]
fn total_cmp_orders_floats_totally_in_vm_and_native() {
    // -1 < -0 < +0 < 1 < 2.5 < NaN。VM は退避せず、ネイティブも同じ順。
    let t = pkg("total_cmp");
    for mut c in both(&t) {
        let r = c.output().unwrap();
        assert!(!text(&r.stderr).contains("skipped"), "{}", text(&r.stderr));
        assert_eq!(r.status.code(), Some(0), "{}", text(&r.stderr));
        assert_eq!(text(&r.stdout), "total_cmp ok\n");
    }
}

#[test]
fn float_min_and_max_order_signed_zeros_and_skip_nan_in_every_engine() {
    // 意味の基準 N2: min・max は minimumNumber・maximumNumber (-0 < +0、NaN は他方)。定数 (畳み込み) と実行時の値、f64 と f32。
    let t = pkg("minmax_zero");
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert!(!text(&r.stderr).contains("skipped"), "{}: {}", engine, text(&r.stderr));
        assert_eq!(r.status.code(), Some(0), "{}: {}", engine, text(&r.stderr));
        assert_eq!(text(&r.stdout), "minmax ok\n", "{}", engine);
    }
}

/// 3 つの実行系 (VM・木走査・ネイティブ) のコマンドと名前 (同じ `t` の中で走らせる)。
fn all3(t: &Tmp) -> Vec<(&'static str, Command)> {
    let mut vm = Command::new(exe());
    vm.arg("run").current_dir(&t.0);
    let mut tree = Command::new(exe());
    tree.args(["run", "--engine=tree"]).current_dir(&t.0);
    let mut out = vec![("vm", vm), ("tree", tree)];
    if !cfg!(windows) {
        let mut n = Command::new(build(t));
        n.current_dir(&t.0);
        out.push(("native", n));
    }
    out
}

/// stderr の診断の行 (`panic: ` か `Error: ` で始まる行)。
fn diag_lines(r: &Output) -> Vec<String> {
    text(&r.stderr).lines().filter(|l| l.starts_with("panic: ") || l.starts_with("Error: ")).map(str::to_string).collect()
}

const TRUNC: &str = " ...[truncated]";
const SUPPRESSED: &str = "panic: (a further panic or error message was suppressed)";

#[test]
fn panic_and_entry_err_are_escaped_and_capped_the_same_in_every_engine() {
    // 段 1c の PL0 の形: 制御文字・DEL・bidi・ゼロ幅を 1 バイトごとに `\xNN` に逃がし、逃がした後で 256 バイトまで。
    // 切るのは文字の境目で、` ...[truncated]` を付ける。check.eq の文言も、入口の Err の Debug 表示も同じ規則。
    let eq = format!("assertion failed: left: \"{}", "0123456789".repeat(30));
    let err = format!("\"{}", "abcdefghij".repeat(30));
    let cases = [
        ("cap_check_eq", 101, "start\n", format!("panic: {}{}", &eq[..256], TRUNC)),
        ("cap_entry_err", 1, "", format!("Error: {}{}", &err[..256], TRUNC)),
        ("cap_escape", 101, "start\n", "panic: bell\\x07esc\\x1b[2Jrlo\\xe2\\x80\\xaezw\\xe2\\x80\\x8bdel\\x7fnl\\x0aend".to_string()),
    ];
    for (name, code, out, line) in cases {
        let t = pkg(name);
        for (engine, mut c) in all3(&t) {
            let r = c.output().unwrap();
            assert_eq!(r.status.code(), Some(code), "{} ({}): {}", name, engine, text(&r.stderr));
            assert_eq!(text(&r.stdout), out, "{} ({})", name, engine);
            assert_eq!(diag_lines(&r), vec![line.clone()], "{} ({}): {}", name, engine, text(&r.stderr));
        }
    }
}

#[test]
fn only_the_first_of_two_thread_panics_is_written() {
    // 2 つのスレッドが panic しても、書く診断は 1 件。2 件目が書かれるなら固定の 1 行 (ネイティブは先に書き始めたスレッドが勝つ)。
    let t = pkg("cap_two_threads");
    for (engine, mut c) in all3(&t) {
        let r = c.output().unwrap();
        assert_eq!(r.status.code(), Some(101), "{}: {}", engine, text(&r.stderr));
        let ls = diag_lines(&r);
        assert!(!ls.is_empty() && ls.len() <= 2, "{}: {:?}", engine, ls);
        assert!(ls[0] == "panic: thread one" || ls[0] == "panic: thread two", "{}: {:?}", engine, ls);
        assert!(ls[1..].iter().all(|l| l == SUPPRESSED), "{}: {:?}", engine, ls);
    }
}
