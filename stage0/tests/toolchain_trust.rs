//! 外の道具の旗 `--untrusted-toolchain` (段 1c の U1)。ネイティブ生成の道具を差し替える環境変数は旗の下だけで読み、
//! 旗なしで設定されていれば E9044 で何も作らずに止まる (承認 Q6)。旗の有無はビルドのキャッシュの鍵に入る。

mod common;
use common::*;
use std::fs;
use std::process::{Command, Output};

const FLAG: &str = "--untrusted-toolchain";

fn hello(name: &str) -> Tmp {
    Tmp::new(name, &main_wrap("", "    std.io.print_line(\"hi\")?\n"))
}

fn build(t: &Tmp, cache: &std::path::Path, extra: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(exe());
    c.arg("build").args(extra).current_dir(&t.0).env("KSN_CACHE_DIR", cache);
    for n in ["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN"] {
        c.env_remove(n);
    }
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().expect("spawn ksn")
}

#[test]
fn tool_env_without_the_flag_is_e9044_and_builds_nothing() {
    let t = hello("tc_unflagged");
    let cache = t.0.join("cache");
    for (n, v) in [("KSN_CLANG_ARGS", "-O2"), ("KSN_CODEGEN", "clang"), ("KSN_THREAD_MAIN", "1"), ("KSN_SYSROOT", "/usr")] {
        let o = build(&t, &cache, &[], &[(n, v)]);
        let err = text(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{}: {}", n, err);
        assert!(err.contains("E9044") && err.contains(n) && err.contains(FLAG), "{}: {}", n, err);
        assert!(!t.0.join("target").exists(), "{}: E9044 では何も作らない", n);
    }
    // 空の値は設定していないのと同じ。
    let o = build(&t, &cache, &[], &[("KSN_CLANG_ARGS", "")]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    // `kir --native` と `test --both` も同じ。VM だけの `ksn test` は道具を使わないので止めない。
    let mut c = Command::new(exe());
    let o = c.args(["kir", "t.main", "--native"]).current_dir(&t.0).env("KSN_CODEGEN", "clang").output().unwrap();
    assert!(o.status.code() == Some(1) && text(&o.stderr).contains("E9044"), "{}", text(&o.stderr));
    let o = Command::new(exe()).args(["test", "--both"]).current_dir(&t.0).env("KSN_CODEGEN", "clang").output().unwrap();
    assert!(o.status.code() == Some(1) && text(&o.stderr).contains("E9044"), "{}", text(&o.stderr));
    let o = Command::new(exe()).args(["test"]).current_dir(&t.0).env("KSN_CODEGEN", "clang").output().unwrap();
    assert!(!text(&o.stderr).contains("E9044"), "{}", text(&o.stderr));
}

#[test]
fn the_flag_reads_the_tool_env_and_changes_the_build_key() {
    let t = hello("tc_flagged");
    let cache = t.0.join("cache");
    let hit = |o: &Output| text(&o.stdout).contains("cache hit");
    let ok = |o: &Output| assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let o = build(&t, &cache, &[], &[]);
    ok(&o);
    let o = build(&t, &cache, &[], &[]);
    ok(&o);
    assert!(hit(&o), "{}", text(&o.stdout));
    // 旗があれば変数を読む (同じ値でも旗の有無で別の鍵)。
    let o = build(&t, &cache, &[FLAG], &[("KSN_CLANG_ARGS", "-O2")]);
    ok(&o);
    assert!(!hit(&o), "旗ありは旗なしの成果物を使わない: {}", text(&o.stdout));
    let o = build(&t, &cache, &[FLAG], &[]);
    ok(&o);
    assert!(!hit(&o), "旗だけでも別の鍵: {}", text(&o.stdout));
    let o = build(&t, &cache, &[FLAG], &[]);
    ok(&o);
    assert!(hit(&o), "{}", text(&o.stdout));
    let _ = fs::remove_dir_all(&cache);
}
