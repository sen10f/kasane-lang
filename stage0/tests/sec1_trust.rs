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
