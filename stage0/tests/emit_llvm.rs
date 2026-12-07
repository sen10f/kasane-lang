//! `ksn build --emit-llvm <ファイル>`: ネイティブを作らず、clang に渡す前の LLVM IR (`.ll`) を書き出す。
//! 書き出した `.ll` をランタイム C (`kir_rt.c`) と clang でリンクして実行し、`ksn build` のネイティブと
//! 出力が一致することを確かめる。

#![allow(dead_code, unused_imports)]

#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::process::{Command, Output};

mod common;
use common::*;

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

/// `Result` を返す入口 `t.main` で、標準出力に 1 行書くだけのプログラム。
fn emit_prog() -> String {
    main_wrap("", &body(&["std.io.print_line(\"emit-llvm ok\")?"]))
}

#[test]
fn emit_llvm_matches_native_output() {
    let t = Tmp::new("emit_llvm", &emit_prog());
    let cache = scratch::Scratch::at(format!("ksn_emit_llvm_{}", std::process::id()));
    let _ = fs::remove_dir_all(&cache);
    let stdlib = root().join("spec").join("stdlib");

    // `ksn build --emit-llvm out.ll`: ネイティブは作らず `.ll` だけを書き出す。
    let ll = t.0.join("out.ll");
    let o = run_with_env(
        &["build", "--emit-llvm", "out.ll"],
        &t.0,
        &[("KSN_CACHE_DIR", cache.to_str().unwrap()), ("KSN_STDLIB", stdlib.to_str().unwrap())],
    );
    assert_eq!(o.status.code(), Some(0), "{} {}", text(&o.stdout), text(&o.stderr));
    assert!(ll.exists(), "emit-llvm should write the .ll file: {} {}", text(&o.stdout), text(&o.stderr));

    // `ksn build` のネイティブ。
    let o = run_with_env(
        &["build"],
        &t.0,
        &[("KSN_CACHE_DIR", cache.to_str().unwrap()), ("KSN_STDLIB", stdlib.to_str().unwrap())],
    );
    assert_eq!(o.status.code(), Some(0), "{} {}", text(&o.stdout), text(&o.stderr));
    let native = t.0.join("target").join("debug").join(if cfg!(windows) { "t.exe" } else { "t" });
    assert!(crate::common::artifact_is_native(&native), "native executable after ksn build");
    let n = Command::new(&native).output().unwrap();
    assert_eq!(n.status.code(), Some(0), "{} {}", text(&n.stdout), text(&n.stderr));

    // `.ll` を clang でランタイム C (`kir_rt.c`) とリンクして実行。
    let clang = std::env::var("KSN_CLANG").unwrap_or_else(|_| "clang".to_string());
    let rt = root().join("stage0").join("src").join("kir_rt.c");
    assert!(rt.exists(), "runtime C not found: {}", rt.display());
    let exe_out = t.0.join(if cfg!(windows) { "emit_llvm.exe" } else { "emit_llvm" });
    let _ = fs::remove_file(&exe_out);
    let co = Command::new(&clang)
        .args(["-O1", "-Wno-override-module"])
        .arg(&ll)
        .arg(&rt)
        .arg("-o")
        .arg(&exe_out)
        .arg("-lm")
        .arg("-pthread")
        .output()
        .expect("spawn clang");
    assert!(co.status.success(), "clang link should succeed: {} {}", text(&co.stdout), text(&co.stderr));
    let r = Command::new(&exe_out).output().unwrap();
    assert_eq!(r.status.code(), Some(0), "{} {}", text(&r.stdout), text(&r.stderr));
    assert_eq!(text(&r.stdout), text(&n.stdout), "emit-llvm output must match the native output");

    let _ = fs::remove_dir_all(&cache);
}

/// 動的ロードの extern (`link "lib:名前"`) の slot の大域を鍵の順に出す (1cV の 2 回ビルドの比較で、HashMap の順のため
/// 同じソースの実行ファイルがビルドごとに違っていた)。別のプロセス (HashMap の種が違う) で 3 回書き出して一致を見る。
#[test]
fn dynamic_extern_slots_are_emitted_in_a_stable_order() {
    // ライブラリは実際には無くてよい (--emit-llvm は IR を書くだけ)。libm の名前は直接の呼び出しや組み込みになるので避ける。
    let names = ["fa", "fb", "fc", "fd", "fe", "ff"];
    let mut src = String::new();
    for n in names {
        src.push_str(&format!("extern t.{0}(x: f64) -> f64 uses [] panics never link \"x:x_{0}\"\n\n", n));
    }
    src.push_str("fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    let mut s = 0.5f64\n");
    for n in names {
        src.push_str(&format!("    s = unsafe \"libm\" \"loaded at run time\" {{\n        t.{}(s)\n    }}\n", n));
    }
    src.push_str("    if s > 1.0f64 {\n        std.io.print_line(\"big\")?\n    }\n    Ok(())\nend t.main\n");
    let t = Tmp::new_raw("emit_llvm_dl_order", &src);
    fs::write(t.0.join("kasane.toml"), TOML.replacen("[dependencies]", "[unsafe]\nmodules = [\"t\"]\nnative = true\n\n[native]\ndynamic = [\"x\"]\nsearch = [\".\"]\n\n[dependencies]", 1)).unwrap();
    t.fmt();
    let mut outs = vec![];
    for i in 0..3 {
        let f = format!("out{}.ll", i);
        let o = run_with_env(&["build", "--emit-llvm", &f], &t.0, &[("KSN_CHECK_CACHE", "0")]);
        assert_eq!(o.status.code(), Some(0), "{} {}", text(&o.stdout), text(&o.stderr));
        outs.push(fs::read_to_string(t.0.join(&f)).unwrap());
    }
    let slots: Vec<&str> = outs[0].lines().filter(|l| l.starts_with("@ksn.ext.slot.")).collect();
    assert_eq!(slots.len(), names.len(), "{:?}", slots);
    let mut sorted = slots.clone();
    sorted.sort();
    assert_eq!(slots, sorted);
    assert!(outs.iter().all(|o| *o == outs[0]), "--emit-llvm の出力が回ごとに違う");
}
