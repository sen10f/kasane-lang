//! 段 2 の直後の R5 (docs/plan/実装計画.d/stage2-steps.md の 3 章、設計_エフェクトの細分化.md 4.6・11 章の 15):
//! `ksn test` は、試験ごとの一時ディレクトリ (TMPDIR に置く) を io.fs.read・io.fs.write の範囲に、`127.0.0.1:0` を
//! io.net.listen の範囲に、その試験が自分で listen・bind した口への接続を io.net.connect の範囲に自動で足す
//! (env.vars の範囲には TMPDIR を足す)。足すのは根の `[scope]` にキーがある葉だけで、ほかの範囲の外は今までどおり拒む。

mod common;

use common::*;
use std::fs;

const SRC: &str = include_str!("data/scope_test.ksnl");

const SCOPE: &str = "[allow]\nt = [\"io.console.out\", \"io.fs.read\", \"io.fs.write\", \"io.net.connect\", \"io.net.listen\", \"env.vars\"]\n\n[scope]\n\"io.fs.read\" = [\"./data\"]\n\"io.fs.write\" = [\"./out\"]\n\"io.net.connect\" = [\"example.invalid:1\"]\n\"io.net.listen\" = [\"10.1.2.3:0\"]\n\"env.vars\" = [\"HOME\"]\n\n";

fn passed(o: &std::process::Output, n: usize) -> String {
    let log = text(&o.stdout) + &text(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{}", log);
    assert!(log.contains(&format!("{} passed; 0 failed", n)), "{}", log);
    log
}

/// 範囲を書いたパッケージの `ksn test` で、一時ディレクトリの読み書きと loopback (TCP・UDP) の試験が通り、
/// 試験ごとの一時ディレクトリは前の試験のものと別で、範囲の外 (一時ディレクトリの外・別の口・固定のポートの listen・
/// 自分が UDP で bind した番号への TCP の接続) は拒む。
/// VM と LLVM の debug のネイティブ (`--both`) で同じ結果。
#[test]
fn ksn_test_adds_temp_dir_and_loopback_to_the_scope() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let t = Tmp::new("scopetest", SRC);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", &format!("{}[dependencies]", SCOPE), 1)).unwrap();
    accept_root_scope(&t.0);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let o = run(&["test", "--engine=vm"], &t.0);
    passed(&o, 8);
    let o = run(&["test", "--both"], &t.0);
    let log = passed(&o, 8);
    assert!(log.contains("compared with: llvm 8, bundle fallback 0"), "{}", log);
}

/// 範囲を書いていないパッケージの `ksn test` でも、一時ディレクトリと loopback の試験が通る。
#[test]
fn ksn_test_without_scope_passes_temp_dir_and_loopback() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let t = Tmp::new("scopetest_none", SRC);
    assert_eq!(run(&["fmt"], &t.0).status.code(), Some(0));
    let o = run(&["test", "--engine=vm", "t.main.test_ok_"], &t.0);
    passed(&o, 4);
}
