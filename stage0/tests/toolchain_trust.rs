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

const UNLOWERABLE: &str = "trait t.Speak[E: uses, P: panics]
    fn speak(self: &Self) -> u32 uses [E] panics P
end t.Speak

type t.Dog
    n: u32
end t.Dog

impl t.Speak<[], never> for t.Dog
fn t.Dog.speak(self: &t.Dog) -> u32 uses [] panics never impls t.Speak<[], never>
    self.n
end t.Dog.speak

fn t.call(x: Option<i128>) -> u32 uses [] panics never
    match x {
        Some(_) => 1u32
        None => t.Dog { n: 3u32 }.speak()
    }
end t.call

fn t.main() -> Result<(), std.io.Error> uses [io.console.out] panics may
    core.check.eq(t.call(None), 3u32)
    std.io.print_line(\"x\")
end t.main
";

fn trust(t: &Tmp, kind: &str) -> String {
    fs::read_to_string(t.0.join("target").join(kind).join(".ksn-trust")).unwrap_or_default()
}

/// 段 1c の T1: `.ksn-trust` は release のネイティブを組み込みの道具だけで作ったときだけ `trusted = true`。
/// ほかは理由つきの `trusted = false` と `untrusted output: <理由>` の 1 行。キャッシュを再利用した回も同じ値。
#[test]
fn trust_mark_is_true_only_for_a_release_native_build_with_the_embedded_tools() {
    let t = hello("tc_trust");
    let cache = t.0.join("cache");
    let ok = |o: &Output| assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    for _ in 0..2 {
        let o = build(&t, &cache, &["--release"], &[]);
        ok(&o);
        assert!(text(&o.stdout).contains("native executable:"), "{}", text(&o.stdout));
        let tr = trust(&t, "release");
        assert!(tr.starts_with("trusted = true\n"), "{tr}");
        // R6: G14 の表の版と hash (io.console.out だけの hello の表)。キャッシュを再利用した回も同じ値。
        assert!(tr.contains("confine = \"sha256:") && tr.contains("confine_abi = 4\n") && tr.contains("confine_version = 1\n"), "{tr}");
        assert_eq!(tr, trust(&t, "release"));
        assert!(!text(&o.stdout).contains("untrusted output"), "{}", text(&o.stdout));
        // `.ksn-artifact` は今までどおり。
        assert_eq!(fs::read_to_string(t.0.join("target/release/.ksn-artifact")).unwrap(), "native\n");
    }
    for _ in 0..2 {
        let o = build(&t, &cache, &[], &[]);
        ok(&o);
        assert!(text(&o.stdout).contains("untrusted output: debug"), "{}", text(&o.stdout));
        assert!(trust(&t, "debug").starts_with("trusted = false\nreason = \"debug\"\n"), "{}", trust(&t, "debug"));
    }
    let o = build(&t, &cache, &["--release", FLAG], &[]);
    ok(&o);
    assert!(text(&o.stdout).contains("untrusted output: untrusted-toolchain"), "{}", text(&o.stdout));
    assert!(trust(&t, "release").contains("reason = \"untrusted-toolchain\""));
    // 下ろせない形: debug はバンドル、release の --allow-bundle も信頼しない。
    // kir_native.rs の llvm_build_falls_back_with_a_reason_when_a_function_cannot_be_lowered と同じ形。
    let u = Tmp::new("tc_trust_bundle", UNLOWERABLE);
    let ucache = u.0.join("cache");
    let o = build(&u, &ucache, &[], &[]);
    ok(&o);
    if text(&o.stdout).contains("native backend skipped") {
        assert!(trust(&u, "debug").contains("reason = \"bundle\""), "{}", trust(&u, "debug"));
        let o = build(&u, &ucache, &["--release", "--allow-bundle"], &[]);
        ok(&o);
        assert!(trust(&u, "release").contains("reason = \"allow-bundle\""), "{}", trust(&u, "release"));
    } else {
        eprintln!("skip: この形はネイティブに下りるようになった。バンドルの理由は確かめない");
    }
    let _ = fs::remove_dir_all(&cache);
    let _ = fs::remove_dir_all(&ucache);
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

const TOOLS: [&str; 7] = ["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN"];

/// `ksn kir --native` の実行体のキャッシュ (`target/kir-native/<hash>`) も、旗と外の道具の環境変数を鍵に入れる
/// (段 1c の検証の直し: 旗ありの回に外の道具で作った実行体を、旗なしの回が同じ鍵で使っていた)。
#[test]
fn kir_native_cache_key_includes_the_flag() {
    let t = Tmp::new("tc_kir_native", "fn t.f() -> u64 uses [] panics never\n    7u64\nend t.f\n");
    for extra in [&[FLAG][..], &[][..]] {
        let mut c = Command::new(exe());
        c.args(["kir", "t.f", "--native"]).args(extra).current_dir(&t.0);
        for n in TOOLS {
            c.env_remove(n);
        }
        let o = c.output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{:?}: {}{}", extra, text(&o.stdout), text(&o.stderr));
    }
    let exes: Vec<_> = fs::read_dir(t.0.join("target").join("kir-native"))
        .unwrap()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().contains('.') || e.file_name().to_string_lossy().ends_with(".exe"))
        .collect();
    assert_eq!(exes.len(), 2, "旗の有無で別の実行体になる: {:?}", exes.iter().map(|e| e.file_name()).collect::<Vec<_>>());
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_tree(&p, &to.join(e.file_name()));
        } else {
            fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

/// `KSN_STDLIB` が埋め込みと中身の違う標準ライブラリを指すと、旗なしの build・kir --native・test --both は E9044
/// (段 1c の検証の直し: 差し替えた std で作った成果物が `trusted = true` だった)。同じ中身 (spec/stdlib) を指すだけなら通る。
#[test]
fn a_replaced_stdlib_is_e9044_without_the_flag() {
    let t = hello("tc_stdlib");
    let cache = t.0.join("cache");
    let same = root().join("spec").join("stdlib");
    let o = build(&t, &cache, &["--release"], &[("KSN_STDLIB", same.to_str().unwrap())]);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    assert!(trust(&t, "release").starts_with("trusted = true\n"));
    let alt = t.0.join("altstd");
    copy_tree(&same, &alt);
    let sig = alt.join("core").join("num.sig");
    let mut s = fs::read_to_string(&sig).unwrap();
    s.push('\n');
    fs::write(&sig, s).unwrap();
    let _ = fs::remove_dir_all(t.0.join("target"));
    let o = build(&t, &cache, &["--release"], &[("KSN_STDLIB", alt.to_str().unwrap())]);
    let err = text(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{}{}", text(&o.stdout), err);
    assert!(err.contains("E9044") && err.contains("KSN_STDLIB") && err.contains(FLAG), "{}", err);
    assert!(!t.0.join("target").exists(), "E9044 では何も作らない");
    for args in [&["kir", "t.main", "--native"][..], &["test", "--both"][..]] {
        let o = Command::new(exe()).args(args).current_dir(&t.0).env("KSN_STDLIB", &alt).output().unwrap();
        assert!(o.status.code() == Some(1) && text(&o.stderr).contains("E9044"), "{:?}: {}", args, text(&o.stderr));
    }
    let _ = fs::remove_dir_all(&cache);
}
