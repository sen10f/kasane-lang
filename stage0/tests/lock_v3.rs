//! `kasane.lock` 版 3: `source` は解決後の commit、`version`/`hash`/`deps` を記録、
//! `ksn lock --accept / --diff / --upgrade`。ネットワークには出ない (一時のローカルの git リポジトリ)。

#[path = "common/first.rs"]
mod first;
#[path = "common/scratch.rs"]
mod scratch;
#[path = "common/lock_token.rs"]
mod lock_token;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Work {
    dir: PathBuf,
    cache: PathBuf,
}
impl Work {
    fn new(name: &str) -> Work {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ksn_lockv3_{}_{}_{}", std::process::id(), name, n));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("cache");
        fs::create_dir_all(&cache).unwrap();
        Work { dir, cache }
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }
    fn ksn(&self, args: &[&str], cwd: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ksn")).args(args).current_dir(cwd).env("KSN_CACHE_DIR", &self.cache).output().expect("spawn ksn")
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        scratch::remove(&self.dir);
    }
}

fn all(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).replace("\r\n", "\n")
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git must be installed to run these tests");
    assert!(o.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn manifest(name: &str, entry: bool, deps: &str) -> String {
    let e = if entry { format!("entry = \"{}.main\"\n", name) } else { String::new() };
    // L3: 依存は [allow] の行の分しか要承認の葉を使えない (fixture の依存は io.console.out を使う)。
    let rows: String = deps.lines().filter_map(|l| l.split_once(" = ")).map(|(d, _)| format!("{} = [\"io.console.out\"]\n", d.trim())).collect();
    let allow = if rows.is_empty() { String::new() } else { format!("\n[allow]\n{}", rows) };
    format!("[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = 1\n{}{}\n[dependencies]\n{}", name, e, allow, deps)
}

/// 依存 `gl` の 1 版目。
const GL1: &str = "fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()\nend gl.double\n\nfn gl.old() -> u32 uses [] panics never pub\n    1u32\nend gl.old\n\nfn gl.pi() -> u32 uses [io.console.out] panics may pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n    3u32\nend gl.pi\n";
const APP: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.eq(gl.double(21u32), 42u32)\n    std.io.print_line(\"ok\")\nend app.main\n";

struct Fx {
    w: Work,
    app: PathBuf,
    repo: PathBuf,
    url: String,
}

fn setup(name: &str) -> Fx {
    let w = Work::new(name);
    let repo = w.path("gl_repo");
    write(&repo.join("kasane.toml"), &manifest("gl", false, ""));
    write(&repo.join("src/gl.ksn"), GL1);
    let _ = w.ksn(&["fmt"], &repo);
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "--quiet", "-m", "v1"]);
    let rev = git(&repo, &["rev-parse", "HEAD"]);
    let url = format!("file://{}", repo.to_string_lossy());
    let app = w.path("app");
    write(&app.join("kasane.toml"), &manifest("app", true, &format!("gl = {{ git = \"{}\", rev = \"{}\" }}\n", url, rev)));
    write(&app.join("src/app.ksn"), APP);
    let o = first::update(&|a: &[&str]| w.ksn(a, &app));
    assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
    let _ = rev;
    Fx { w, app, repo, url }
}

impl Fx {
    /// 依存の新しい版 (ソースを差し替えてコミット) に上げる。`ksn update gl` は `hash` / `source` を更新するが `api` は保つ。
    fn bump(&self, src: &str) {
        write(&self.repo.join("src/gl.ksn"), src);
        let _ = self.w.ksn(&["fmt"], &self.repo);
        git(&self.repo, &["add", "-A"]);
        git(&self.repo, &["commit", "--quiet", "-m", "v2"]);
        let rev = git(&self.repo, &["rev-parse", "HEAD"]);
        write(&self.app.join("kasane.toml"), &manifest("app", true, &format!("gl = {{ git = \"{}\", rev = \"{}\" }}\n", self.url, rev)));
        let o = self.w.ksn(&["update", "gl"], &self.app);
        assert_eq!(o.status.code(), Some(0), "update gl: {}", all(&o));
    }
    fn check(&self) -> Output {
        self.w.ksn(&["check"], &self.app)
    }
    fn lock(&self) -> String {
        fs::read_to_string(self.app.join("kasane.lock")).unwrap()
    }
}

/// 版 4 (版 3 から): `ksn update` は `version = 4` と git 依存の `version` を書く。
#[test]
fn update_writes_version_4_with_the_public_headers() {
    let f = setup("record");
    let lock = f.lock();
    assert!(lock.starts_with("version = 4\n"), "{}", lock);
    // git 依存には `version` (package.version) と `hash` が記録される。
    assert!(lock.contains("version = \"0.1.0\"\n"), "{}", lock);
    assert!(lock.contains("hash = \"sha256:"), "{}", lock);
    assert!(lock.contains("[[package.api]]") && lock.contains("fqn = \"gl.double\""), "{}", lock);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    let first = lock.clone();
    assert_eq!(first::update(&|a: &[&str]| f.w.ksn(a, &f.app)).status.code(), Some(0));
    assert_eq!(f.lock(), first, "update is stable");
}

/// `ksn update` が書く版 4 のロック (git 依存の `version` を含む) は `ksn fmt` の正規形 (fixpoint)。
#[test]
fn written_lock_is_canonical_fixpoint() {
    let f = setup("canon");
    let lock = f.lock();
    let o = f.w.ksn(&["fmt", "--check"], &f.app);
    assert_eq!(o.status.code(), Some(0), "lock is not canonical: {}", all(&o));
}

/// 版 1 のロックは、git 依存があるとき止まる (S4。版 4 から落として承認の関門を外せない。L1 から E9048)。
#[test]
fn version_1_locks_with_a_git_dependency_are_rejected() {
    let f = setup("v1read");
    let v1: String = f.lock()
        .lines()
        .take_while(|l| !l.starts_with("trusted"))
        .filter(|l| !l.starts_with("version = \""))
        .map(|l| format!("{}\n", l))
        .collect::<String>()
        .replacen("version = 4", "version = 1", 1);
    write(&f.app.join("kasane.lock"), &v1);
    // 版 1 は api の記録を持たず承認の関門 (E9060-E9062) を無効にするので、git 依存があるとき check は止める (S4)。
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("version 1"), "{}", all(&o));
}

/// 版 2 のロックは読める (記録を保ったまま `--upgrade` が版 4 に移す)。読めても check は E9048 で止める (決定 7)。
#[test]
fn version_2_locks_are_read_and_upgraded() {
    let f = setup("v2read");
    let v4 = f.lock();
    let v2: String = v4
        .lines()
        .map(|l| if l == "trusted = {}" { "unsafe_modules = []" } else { l })
        .filter(|l| !l.starts_with("version = \""))
        .map(|l| format!("{}\n", l))
        .collect::<String>()
        .replacen("version = 4\n", "version = 2\n", 1);
    write(&f.app.join("kasane.lock"), &v2);
    assert!(all(&f.check()).contains("E9048"), "{}", all(&f.check()));
    assert_eq!(f.w.ksn(&["lock", "--upgrade"], &f.app).status.code(), Some(0));
    assert_eq!(f.lock(), v4);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

/// 版 1 のロックを `--upgrade` で版 4 に上げる。記録の無い依存には記録を作らず、承認の門 (`--diff` と `--accept`) を通す。
#[test]
fn version_1_locks_are_upgraded_to_version_4_through_the_gate() {
    let f = setup("upgrade");
    let v1: String = f.lock()
        .lines()
        .take_while(|l| !l.starts_with("trusted"))
        .filter(|l| !l.starts_with("version = \""))
        .map(|l| format!("{}\n", l))
        .collect::<String>()
        .replacen("version = 4", "version = 1", 1);
    write(&f.app.join("kasane.lock"), &v1);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("version 1"), "{}", all(&o));
    let o = f.w.ksn(&["lock", "--upgrade"], &f.app);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    let lock = f.lock();
    assert!(lock.starts_with("version = 4\n") && !lock.contains("fqn = \"gl.double\""), "{}", lock);
    assert!(all(&f.check()).contains("no recorded api"), "{}", all(&f.check()));
    // 初めての記録は門に掛かる (L8・決定 24)。
    assert_eq!(f.w.ksn(&["lock", "--accept", "gl"], &f.app).status.code(), Some(2));
    let t = lock_token::token(&all(&f.w.ksn(&["lock", "--diff"], &f.app)), "gl").expect("token");
    assert_eq!(f.w.ksn(&["lock", "--accept", &t], &f.app).status.code(), Some(0));
    assert!(f.lock().contains("fqn = \"gl.double\""), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0));
}

/// 版 4 で `api` の記録が欠けていれば `ksn check` が止める。
#[test]
fn version_4_without_api_fails() {
    let f = setup("noapi");
    let v3_no_api: String = f.lock()
        .lines()
        .take_while(|l| !l.starts_with("trusted"))
        .map(|l| format!("{}\n", l))
        .collect::<String>();
    write(&f.app.join("kasane.lock"), &v3_no_api);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9021") && all(&o).contains("no recorded api"), "{}", all(&o));
}

/// E9060: 効果の広がりは承認前は止める (版 3 でも門は変わらない)。
#[test]
fn widened_effects_stop_with_e9060_until_accepted() {
    let f = setup("widen");
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u32) -> u32 uses [io.console.out] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()"));
    for sub in ["check", "build", "test", "run"] {
        let o = f.w.ksn(&[sub], &f.app);
        assert_eq!(o.status.code(), Some(1), "{}: {}", sub, all(&o));
        assert!(all(&o).contains("E9060"), "{}: {}", sub, all(&o));
    }
    // `--diff` は書かずに差分だけ。
    let before = f.lock();
    let o = f.w.ksn(&["lock", "--diff"], &f.app);
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9060"), "{}", all(&o));
    assert_eq!(f.lock(), before);
}

/// E9061: 署名の変化・消えたは承認前は止める。
#[test]
fn changed_or_removed_signatures_stop_with_e9061() {
    let f = setup("sigchange");
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u64) -> u32 uses [] panics never pub\n    1u32"));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9061"), "{}", all(&o));
}

/// E9062: 狭まり・増えたは承認前は止める。
#[test]
fn narrowed_and_added_definitions_stop_with_e9062() {
    let f = setup("narrow");
    f.bump(&GL1.replace("fn gl.pi() -> u32 uses [io.console.out] panics may pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n    3u32\nend gl.pi", "fn gl.pi() -> u32 uses [] panics never pub\n    3u32\nend gl.pi"));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9062"), "{}", all(&o));
}

/// L2: path 依存も `hash` と `api` を記録して比べる (G9・決定 12)。本体だけの編集は E9022 (`ksn update` で記録し直す)、
/// 効果の広がりは `ksn update` の後も E9060 で止まり、`ksn lock --accept` で通る。
#[test]
fn path_dependencies_are_recorded_and_compared() {
    let w = Work::new("path");
    let app = w.path("app");
    write(&app.join("kasane.toml"), &manifest("app", true, "pl = { path = \"../pl\" }
"));
    write(&app.join("src/app.ksn"), "fn app.main() -> () uses [] panics never pub
    core.mem.drop(pl.one())
end app.main
");
    make_pl_pkg(&w);
    let o = first::update(&|a: &[&str]| w.ksn(a, &app));
    assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
    let lock = fs::read_to_string(app.join("kasane.lock")).unwrap();
    assert!(lock.starts_with("version = 4
"), "path だけの依存も版 4: {}", lock);
    assert!(lock.contains("hash = \"sha256:") && lock.contains("fqn = \"pl.one\""), "path 依存も hash と api を記録する: {}", lock);
    let check = || w.ksn(&["check"], &app);
    assert_eq!(check().status.code(), Some(0), "{}", all(&check()));
    // 本体だけの編集: hash が変わるので E9022。`ksn update` で記録し直すと通る (api は同じ)。
    write(&w.path("pl/src/pl.ksn"), "fn pl.one() -> u32 uses [] panics never pub
    2u32
end pl.one
");
    let out = all(&check());
    assert!(out.contains("E9022") && out.contains("ksn update"), "{}", out);
    assert_eq!(first::update(&|a: &[&str]| w.ksn(a, &app)).status.code(), Some(0));
    // 段 3: 公開の関数の本文が変わったので E9071。署名は同じなのでトークンで承認する。
    assert!(all(&check()).contains("E9071"), "{}", all(&check()));
    let d = String::from_utf8_lossy(&w.ksn(&["lock", "--diff"], &app).stdout).to_string();
    let at = d.find("ksn lock --accept pl@").expect("token") + "ksn lock --accept ".len();
    assert_eq!(w.ksn(&["lock", "--accept", &d[at..at + 11]], &app).status.code(), Some(0));
    assert_eq!(check().status.code(), Some(0), "{}", all(&check()));
    // 効果の広がり: `ksn update` の後も記録した api と比べて E9060 で止まる。
    write(&w.path("pl/src/pl.ksn"), "fn pl.one() -> u32 uses [io.console.out] panics may pub
    core.mem.drop(std.io.print_line(\"x\"))
    core.check.is_true(true)
    1u32
end pl.one
");
    assert_eq!(first::update(&|a: &[&str]| w.ksn(a, &app)).status.code(), Some(0));
    let o = check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9060") && all(&o).contains("pl.one"), "{}", all(&o));
    // 広がりは `--diff` のトークンで承認する (G1)。
    let t = lock_token::token(&all(&w.ksn(&["lock", "--diff"], &app)), "pl").expect("token");
    assert_eq!(w.ksn(&["lock", "--accept", &t], &app).status.code(), Some(0));
    // 承認の後は門を通る (app.main の uses [] が pl.one の io.console を呼ぶ型の誤りは残る)。
    let out = all(&check());
    assert!(!out.contains("E9060") && !out.contains("E9022"), "{}", out);
}

/// L2: path の依存が引く path の依存 (推移的) も根の lock に記録して照らす。path の依存だけの lock を版 1 に落とすと
/// 記録が無くなり承認の門が黙って無効になるので、git の依存と同じく E9021 で拒む。
#[test]
fn transitive_path_dependencies_are_recorded_and_version_1_is_refused() {
    let w = Work::new("path_tr");
    let app = w.path("app");
    write(&app.join("kasane.toml"), &manifest("app", true, "pl = { path = \"../pl\" }\n"));
    write(&app.join("src/app.ksn"), "fn app.main() -> () uses [] panics never pub\n    core.mem.drop(pl.one())\nend app.main\n");
    write(&w.path("pl/kasane.toml"), &manifest("pl", false, "pm = { path = \"../pm\" }\n"));
    write(&w.path("pl/src/pl.ksn"), "fn pl.one() -> u32 uses [] panics never pub\n    pm.two()\nend pl.one\n");
    write(&w.path("pm/kasane.toml"), &manifest("pm", false, ""));
    write(&w.path("pm/src/pm.ksn"), "fn pm.two() -> u32 uses [] panics never pub\n    2u32\nend pm.two\n");
    assert_eq!(first::update(&|a: &[&str]| w.ksn(a, &app)).status.code(), Some(0));
    let lock = fs::read_to_string(app.join("kasane.lock")).unwrap();
    assert!(lock.contains("name = \"pm\"") && lock.contains("fqn = \"pm.two\""), "推移的な path の依存も記録する: {}", lock);
    let check = || w.ksn(&["check"], &app);
    assert_eq!(check().status.code(), Some(0), "{}", all(&check()));
    // 推移的な依存の本体の編集も E9022。
    write(&w.path("pm/src/pm.ksn"), "fn pm.two() -> u32 uses [] panics never pub\n    3u32\nend pm.two\n");
    let out = all(&check());
    assert!(out.contains("E9022") && out.contains("hash mismatch for pm"), "{}", out);
    assert_eq!(first::update(&|a: &[&str]| w.ksn(a, &app)).status.code(), Some(0));
    // 版 1 に落とした lock (path の依存だけ) は拒む。
    let v1 = fs::read_to_string(app.join("kasane.lock")).unwrap().replacen("version = 4", "version = 1", 1);
    write(&app.join("kasane.lock"), &v1);
    let o = check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("version 1"), "{}", all(&o));
}

/// `ksn lock --accept` は差分 token なしでは受け付けない (E906x 門)。
#[test]
fn accept_requires_a_dependency() {
    let f = setup("accept");
    assert_eq!(f.w.ksn(&["lock", "--accept"], &f.app).status.code(), Some(2));
    assert_eq!(f.w.ksn(&["lock", "--accept", "nope"], &f.app).status.code(), Some(2));
}

fn make_pl_pkg(w: &Work) {
    let pl = w.path("pl");
    fs::create_dir_all(pl.join("src")).unwrap();
    write(&pl.join("kasane.toml"), &manifest("pl", false, ""));
    write(&pl.join("src/pl.ksn"), "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n");
}
