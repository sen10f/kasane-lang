//! sec1: 信頼境界の穴。道の名前に `/stdlib/` を含む利用者のファイルを標準ライブラリ扱いにしない / 展開した標準ライブラリを
//! 再利用のたびに埋め込みと照合する / `unsafe` ブロックの本体の範囲を字句で取る (文字列の中の波括弧に惑わされない)。

#[allow(dead_code, unused_imports)]
mod common;

use common::{run_with_env, text};
use std::fs;
use std::path::{Path, PathBuf};

const TOML: &str = "[package]\nname = \"PKG\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"PKG.main\"\n\n[unsafe]\nmodules = [\"MODS\"]\n\n[dependencies]\n";
const MAIN: &str = "\nfn PKG.main() -> Result<(), std.io.Error> uses [] panics never\n    core.mem.drop(PKG.V)\n    Ok(())\nend PKG.main\n";

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ksn_sec1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &Path, t: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, t).unwrap();
}

fn check(dir: &Path) -> String {
    let o = run_with_env(&["check"], dir, &[("KSN_CHECK_CACHE", "0")]);
    format!("{}{}", text(&o.stdout), text(&o.stderr))
}

const F: &str = "fn FQN.f(x: i64) -> i64 const uses [] panics may pub\n    let y = unsafe \"t\" \"r\" {\n        x + 2i64\n    }\n    y\nend FQN.f\n";

/// 道の名前に `stdlib` を含むパッケージの置き場でも、利用者のコードは const の初期化式の `unsafe` 拒否 (E4024) を受ける。
#[test]
fn package_under_a_stdlib_named_dir_still_gets_e4024() {
    let root = scratch("pkgdir");
    let d = root.join("stdlib").join("p");
    write(&d.join("kasane.toml"), &TOML.replace("PKG", "t").replace("MODS", "t"));
    write(&d.join("src/t.ksn"), &format!("const t.V: i64 = t.f(40i64)\n\n{}{}", F.replace("FQN", "t"), MAIN.replace("PKG", "t")));
    let out = check(&d);
    assert!(out.contains("E4024"), "{}", out);
    let _ = fs::remove_dir_all(&root);
}

/// パッケージの中の `src/foo/stdlib/x.ksn` (道に `/stdlib/` を含む) も同じ。
#[test]
fn source_file_under_a_stdlib_named_subdir_still_gets_e4024() {
    let root = scratch("srcdir");
    write(&root.join("kasane.toml"), &TOML.replace("PKG", "foo").replace("MODS", "foo.stdlib.x"));
    write(&root.join("src/foo/stdlib/x.ksn"), &F.replace("FQN", "foo.stdlib.x"));
    write(&root.join("src/foo.ksn"), &format!("const foo.V: i64 = foo.stdlib.x.f(40i64)\n{}", MAIN.replace("PKG", "foo")));
    let out = check(&root);
    assert!(out.contains("E4024"), "{}", out);
    let _ = fs::remove_dir_all(&root);
}

#[path = "common/first.rs"]
mod first;

/// 依存 `pl` (`unsafe` のブロックに `"}"` の文字列を含む) を承認して、lock の `unsafe_blocks` の本体の hash を返す。
fn recorded_body(tail: &str) -> String {
    let root = scratch("body");
    let pl = format!("fn pl.one() -> u32 uses [] panics never pub\n    let s = unsafe \"t\" \"r\" {{\n        let a = \"}}\"\n        {}\n    }}\n    s\nend pl.one\n", tail);
    write(&root.join("pl/kasane.toml"), "[package]\nname = \"pl\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nmodules = [\"pl\"]\n\n[dependencies]\n");
    write(&root.join("pl/src/pl.ksn"), &pl);
    write(&root.join("app/kasane.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[allow]\npl = []\n\n[trusted]\npl = { unsafe = {} }\n\n[dependencies]\npl = { path = \"../pl\" }\n");
    write(&root.join("app/src/app.ksn"), "fn app.main() -> Result<(), std.io.Error> uses [] panics may\n    core.check.eq(pl.one(), 1u32)\n    Ok(())\nend app.main\n");
    write(&root.join("app/kasane.lock"), "version = 1\n");
    let app = root.join("app");
    let o = first::update(&|a: &[&str]| run_with_env(a, &app, &[]));
    assert_eq!(o.status.code(), Some(0), "update: {}{}", text(&o.stdout), text(&o.stderr));
    let lock = fs::read_to_string(app.join("kasane.lock")).unwrap();
    let _ = fs::remove_dir_all(&root);
    let at = lock.find("body = \"").unwrap_or_else(|| panic!("no body in lock:\n{}", lock)) + 8;
    lock[at..at + 71].to_string()
}

/// `unsafe` ブロックの中の文字列 `"}"` で本体の範囲が切れない: `}` の後ろの本体の変更が、記録の本体の hash に現れる。
#[test]
fn unsafe_block_body_hash_covers_text_after_a_brace_in_a_string() {
    assert_ne!(recorded_body("1u32"), recorded_body("2u32"));
}

/// 展開した標準ライブラリ用に、`stage0/target` の配置の外へ実行体を写す (配置の中だと実行体の親の `spec/stdlib` が使われ、展開しない)。
fn lone_ksn(root: &Path) -> PathBuf {
    let bin = root.join("bin").join("ksn");
    write(&bin, "");
    fs::copy(common::exe(), &bin).unwrap();
    bin
}

fn tiny_package(root: &Path) -> PathBuf {
    let d = root.join("pkg");
    write(&d.join("kasane.toml"), &TOML.replace("PKG", "t").replace("[unsafe]\nmodules = [\"MODS\"]\n\n", ""));
    write(&d.join("src/t.ksn"), "fn t.main() -> Result<(), std.io.Error> uses [] panics never\n    Ok(())\nend t.main\n");
    d
}

fn sigs(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sigs(&p, out);
        } else if p.extension().is_some_and(|x| x == "sig") {
            out.push(p);
        }
    }
}

fn extracted(home: &Path) -> PathBuf {
    let cache = home.join(".cache").join("ksn");
    fs::read_dir(&cache).unwrap().flatten().map(|e| e.path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with("stdlib-") && p.join(".done").exists()).expect("extracted stdlib")
}

/// 展開済みの標準ライブラリが書き換えられていたら、再利用せず埋め込みから作り直す (警告つき)。
#[test]
fn tampered_extracted_stdlib_is_not_reused() {
    let root = scratch("tamper");
    let (bin, pkg, home) = (lone_ksn(&root), tiny_package(&root), root.join("home"));
    fs::create_dir_all(&home).unwrap();
    let run = |bin: &Path| std::process::Command::new(bin).arg("check").current_dir(&pkg).env("HOME", &home).env_remove("KSN_CACHE_DIR").env_remove("KSN_STDLIB").env("KSN_CHECK_CACHE", "0").output().unwrap();
    let o = run(&bin);
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let dir = extracted(&home);
    let mut v = vec![];
    sigs(&dir, &mut v);
    let victim = v.into_iter().next().expect("a .sig");
    let good = fs::read(&victim).unwrap();
    let mut bad = good.clone();
    bad.extend_from_slice(b"\n// tampered\n");
    fs::write(&victim, &bad).unwrap();
    let o = run(&bin);
    assert!(text(&o.stderr).contains("differs from the one built into this ksn"), "{}{}", text(&o.stdout), text(&o.stderr));
    assert_eq!(fs::read(&victim).unwrap(), good, "tampered file must be rebuilt from the embedded copy");
    let _ = fs::remove_dir_all(&root);
}

/// HOME も KSN_CACHE_DIR も無いとき、共有の一時ディレクトリの決まった名前 (`stdlib-<識別子>`) には展開せず、自分だけが入れる新しい 0700 の場所に展開する。
#[cfg(unix)]
#[test]
fn without_home_the_stdlib_goes_to_a_private_dir() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("nohome");
    let (bin, pkg, tmp) = (lone_ksn(&root), tiny_package(&root), root.join("tmp"));
    fs::create_dir_all(&tmp).unwrap();
    let o = std::process::Command::new(&bin).arg("check").current_dir(&pkg).env_clear().env("PATH", "/usr/bin:/bin").env("TMPDIR", &tmp).env("KSN_CHECK_CACHE", "0").output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}{}", text(&o.stdout), text(&o.stderr));
    let names: Vec<String> = fs::read_dir(&tmp).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert!(!names.iter().any(|n| n.starts_with("stdlib-")), "fixed shared name used: {:?}", names);
    let private = names.iter().find(|n| n.starts_with("ksn-stdlib.")).unwrap_or_else(|| panic!("no private dir: {:?}", names));
    assert_eq!(fs::metadata(tmp.join(private)).unwrap().permissions().mode() & 0o777, 0o700);
    let _ = fs::remove_dir_all(&root);
}
