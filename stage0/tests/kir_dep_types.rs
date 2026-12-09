// 依存パッケージの型 (構造体・列挙型) を、利用者の型と同じく KIR の型表に入れて下ろすことの試験。
// 2 パッケージ (`lib` が型と関数を定義し、`app` がそれを使う) で、`ksn build` (debug / release) のネイティブが
// `ksn run` と同じ出力になり、バンドルへの退避をしないことを確かめる。

#[path = "common/first.rs"]
mod first;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_ksn")
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn all(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).replace("\r\n", "\n")
}

fn manifest(name: &str, entry: Option<&str>, deps: &str) -> String {
    let e = entry.map(|e| format!("entry = \"{}\"\n", e)).unwrap_or_default();
    format!("[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = 1\n{}\n[dependencies]\n{}", name, e, deps)
}

const LIB_SRC: &str = "type lib.Pt pub\n    x: u32 pub\n    y: u32 pub\nend lib.Pt\n\nenum lib.Shape derive [Debug, Clone, Copy, PartialEq] pub\n    Dot\n    Edge\nend lib.Shape\n\nfn lib.Pt.sum(self: &lib.Pt) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(self.x) + core.num.Wrapping.new(self.y)).get()\nend lib.Pt.sum\n\nfn lib.Shape.weight(self: lib.Shape) -> u32 uses [] panics never pub\n    match self {\n        lib.Shape.Dot => 1u32\n        lib.Shape.Edge => 5u32\n    }\nend lib.Shape.weight\n\nfn lib.make(a: u32) -> lib.Pt uses [] panics never pub\n    lib.Pt {\n        x: a\n        y: 2u32\n    }\nend lib.make\n\nfn lib.pick(p: lib.Pt, s: lib.Shape) -> lib.Shape uses [] panics never pub\n    if p.sum() > 4u32 {\n        return s\n    }\n    lib.Shape.Dot\nend lib.pick\n";

const APP_SRC: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    let p = lib.make(3u32)\n    let n0 = p.sum()\n    let s = lib.pick(lib.make(3u32), lib.Shape.Edge)\n    let n = (core.num.Wrapping.new(n0) + core.num.Wrapping.new(s.weight())).get()\n    core.check.eq(n, 10u32)\n    std.io.print_line(\"ok\")?\n    Ok(())\nend app.main\n";

/// `app` (entry `app.main`) が path 依存 `lib` を持つ 2 パッケージを作る。
fn fixture(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ksn_dep_types_{}_{}_{}", std::process::id(), name, n));
    let _ = fs::remove_dir_all(&dir);
    let app = dir.join("app");
    write(&app.join("kasane.toml"), &manifest("app", Some("app.main"), "lib = { path = \"deps/lib\" }\n"));
    write(&app.join("src/app.ksn"), APP_SRC);
    let lib = app.join("deps/lib");
    write(&lib.join("kasane.toml"), &manifest("lib", None, ""));
    write(&lib.join("src/lib.ksn"), LIB_SRC);
    let u = first::update(&|a: &[&str]| ksn(a, &app));
    assert!(u.status.success(), "ksn update: {}", all(&u));
    app
}

fn ksn(args: &[&str], cwd: &Path) -> Output {
    let cache = cwd.join("..").join("cache");
    fs::create_dir_all(&cache).unwrap();
    Command::new(exe()).args(args).current_dir(cwd).env("KSN_CACHE_DIR", &cache).output().expect("spawn ksn")
}

/// `ksn build` の出力のネイティブを走らせ、標準出力と終了コードを返す。
fn run_native(app: &Path, release: bool) -> (String, String) {
    let kind = if release { "release" } else { "debug" };
    let bin = app.join("target").join(kind).join(if cfg!(windows) { "app.exe" } else { "app" });
    let o = if release { ksn(&["build", "--release"], app) } else { ksn(&["build"], app) };
    let out = all(&o);
    assert!(!out.contains("KIR に下ろせない"), "下ろせない理由が出た: {}", out);
    assert!(!out.contains("skipped"), "ネイティブでなくバンドルへ退避した: {}", out);
    assert!(std::fs::read_to_string(&bin.parent().unwrap().join(".ksn-artifact")).map_or(false, |m| m.trim() == "native"), "ネイティブの実行ファイルがない: {}", out);
    let r = Command::new(&bin).current_dir(app).output().expect("run native");
    (all(&r), r.status.code().map(|c| c.to_string()).unwrap_or_default())
}

fn run_interp(app: &Path) -> (String, String) {
    let o = ksn(&["run"], app);
    (all(&o), o.status.code().map(|c| c.to_string()).unwrap_or_default())
}

#[test]
fn dep_types_native_debug_matches_run() {
    let app = fixture("debug");
    let want = run_interp(&app);
    assert_eq!(want.1, "0", "ksn run が成功しない: {}", want.0);
    let got = run_native(&app, false);
    assert_eq!(got, want);
}

#[test]
fn dep_types_native_release_matches_run() {
    let app = fixture("release");
    let want = run_interp(&app);
    assert_eq!(want.1, "0", "ksn run が成功しない: {}", want.0);
    let got = run_native(&app, true);
    assert_eq!(got, want);
}
