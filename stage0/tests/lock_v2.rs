//! `kasane.lock` 版 2: 依存の公開の署名と効果の記録 (E9060 広がり / E9061 署名の変化・消えた / E9062 狭まり・増えた)、
//! `ksn lock --accept / --diff / --upgrade`。ネットワークには出ない (一時のローカルの git リポジトリ)。

#[path = "common/first.rs"]
mod first;
#[path = "common/scratch.rs"]
mod scratch;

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
        let dir = std::env::temp_dir().join(format!("ksn_lockv2_{}_{}_{}", std::process::id(), name, n));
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

/// 依存 `gl` の 1 版目。`double` は引数 1 つ、`pi` は `panics may`。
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
    write(&app.join("kasane.lock"), "version = 1\n");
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
        let m = manifest("app", true, &format!("gl = {{ git = \"{}\", rev = \"{}\" }}\n", self.url, rev));
        write(&self.app.join("kasane.toml"), &m.replace("[allow]", &format!("{}[allow]", self.trusted())));
        let o = self.w.ksn(&["update", "gl"], &self.app);
        assert_eq!(o.status.code(), Some(0), "update gl: {}", all(&o));
    }
    /// extern は `[unsafe] modules` のモジュールにだけ置ける。次の `bump` で一緒にコミットされる。
    fn allow_unsafe(&self) {
        let m = manifest("gl", false, "").replace("\n[dependencies]", "\n[unsafe]\nmodules = [\"gl\"]\n\n[dependencies]");
        write(&self.repo.join("kasane.toml"), &m);
    }
    /// 根の `[trusted]` の節 (無ければ空)。`bump` が根の kasane.toml を書き直しても承認を保つ。
    fn trusted(&self) -> String {
        let t = fs::read_to_string(self.app.join("kasane.toml")).unwrap();
        t.find("[trusted]\n").map_or(String::new(), |i| format!("{}\n\n", t[i..].split("\n\n").next().unwrap()))
    }
    /// T3・T4: gl の unsafe・link の面を根の `[trusted]` で承認する (人が書く行。E5001・E9063 が今の hash で示す行)。
    fn trust(&self) {
        let out = all(&self.check());
        let at = out.find("`gl = {").unwrap_or_else(|| panic!("no line:\n{}", out)) + 1;
        let end = at + out[at..].find("}`").unwrap() + 1;
        let line = format!("[trusted]\n{}\n\n", &out[at..end]);
        let t = fs::read_to_string(self.app.join("kasane.toml")).unwrap();
        let t = if self.trusted().is_empty() { t.replacen("[allow]", &format!("{}[allow]", line), 1) } else { t.replacen(&self.trusted(), &line, 1) };
        write(&self.app.join("kasane.toml"), &t);
    }
    fn check(&self) -> Output {
        self.w.ksn(&["check"], &self.app)
    }
    fn lock(&self) -> String {
        fs::read_to_string(self.app.join("kasane.lock")).unwrap()
    }
    /// G1: `ksn lock --diff` が出した `gl@<8桁>` のトークンで承認する (門に掛かる変化は名前だけでは通らない)。
    fn accept_token(&self) -> Output {
        let d = all(&self.w.ksn(&["lock", "--diff"], &self.app));
        let t = token(&d, "gl").unwrap_or_else(|| panic!("no token:\n{}", d));
        self.w.ksn(&["lock", "--accept", &t], &self.app)
    }
}

#[path = "common/lock_token.rs"]
mod lock_token;
use lock_token::token;

#[test]
fn update_writes_version_2_with_the_public_headers() {
    let f = setup("record");
    let lock = f.lock();
    assert!(lock.starts_with("version = 4\n"), "{}", lock);
    assert!(lock.contains("[[package.api]]") && lock.contains("fqn = \"gl.double\""), "{}", lock);
    assert!(lock.contains("fn gl.double(x: u32) -> u32 uses [] panics never pub"), "{}", lock);
    assert!(lock.contains("fn gl.pi() -> u32 uses [io.console.out] panics may pub"), "{}", lock);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    let first = lock.clone();
    assert_eq!(first::update(&|a: &[&str]| f.w.ksn(a, &f.app)).status.code(), Some(0));
    assert_eq!(f.lock(), first, "update is stable");
}

#[test]
fn widened_effects_stop_with_e9060_until_accepted() {
    let f = setup("widen");
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u32) -> u32 uses [io.console.out] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()"));
    for sub in ["check", "build", "test", "run"] {
        let o = f.w.ksn(&[sub], &f.app);
        assert_eq!(o.status.code(), Some(1), "{}: {}", sub, all(&o));
        let out = all(&o);
        assert!(out.contains("E9060") && !out.contains("E9061") && !out.contains("E9062"), "{}: {}", sub, out);
        assert!(out.contains("- fn gl.double") && out.contains("+ fn gl.double") && out.contains("uses [io.console.out]"), "{}: {}", sub, out);
    }
    // `--diff` は書かずに差分だけ。
    let before = f.lock();
    let o = f.w.ksn(&["lock", "--diff"], &f.app);
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9060"), "{}", all(&o));
    assert_eq!(f.lock(), before);
    // `panics never` → `may` も広がり。広がりは `--diff` のトークンで承認する (G1)。
    let o = f.accept_token();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(f.lock().contains("uses [io.console.out] panics never pub"));
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

#[test]
fn panics_never_to_may_and_a_new_extern_are_widenings() {
    let f = setup("widen2");
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u32) -> u32 uses [] panics may pub\n    core.check.is_true(x > 0u32)\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()"));
    let out = all(&f.check());
    assert!(out.contains("E9060"), "{}", out);
    // `pub` の無い extern を足すのも E9060 (C の関数の入口は公開の関数から呼べるので、pub に関係なく記録する)。
    let g = setup("widen_extern");
    g.allow_unsafe();
    g.bump(&format!("{}\n{}", GL1, GL_EXTERN));
    let o = g.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    let out = all(&o);
    // `[unsafe] modules` も同時に増えるので E9060 は 2 件。
    assert!(out.contains("E9060") && out.contains("extern gl.c_abs was added") && out.contains("c:abs"), "{}", out);
    assert!(!out.contains("E9061") && !out.contains("E9062"), "{}", out);
    assert_eq!(g.accept_token().status.code(), Some(0));
    assert!(g.lock().contains("fqn = \"extern:gl.c_abs\""), "{}", g.lock());
    // 依存の `[unsafe] modules` は根の `[trusted]` の承認が要る (T3)。
    g.trust();
    assert_eq!(g.check().status.code(), Some(0), "{}", all(&g.check()));
}

/// `pub` の無い extern。link 名を替えると呼ぶ C の関数が替わる。
const GL_EXTERN: &str = "extern gl.c_abs(x: i32) -> i32 uses [] panics never link \"c:abs\"\n";

#[test]
fn removed_extern_is_e9062_and_a_changed_link_name_is_e9060() {
    let f = setup("extern_link");
    f.allow_unsafe();
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN));
    assert_eq!(f.accept_token().status.code(), Some(0));
    f.trust();
    // 旧い記録 (公開の extern を FQN の鍵で持つ) は `extern:` の鍵に読み替える。
    write(&f.app.join("kasane.lock"), &f.lock().replace("fqn = \"extern:gl.c_abs\"", "fqn = \"gl.c_abs\""));
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN.replace("c:abs", "c:labs")));
    let out = all(&f.check());
    assert!(out.contains("E9060") && out.contains("link name changed") && out.contains("c:labs"), "{}", out);
    assert!(!out.contains("E9061") && !out.contains("E9062"), "{}", out);
    f.bump(GL1);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    let out = all(&o);
    assert!(out.contains("E9062") && out.contains("extern gl.c_abs was removed"), "{}", out);
    assert!(!out.contains("E9060") && !out.contains("E9061"), "{}", out);
    // extern を消すと unsafe の面も変わり承認が失効した (E9063) ので、名前だけの承認は門で止まる (G1)。
    let o = f.w.ksn(&["lock", "--accept", "gl"], &f.app);
    assert_eq!(o.status.code(), Some(2), "{}", all(&o));
    assert!(all(&f.w.ksn(&["lock", "--diff"], &f.app)).contains("E9063"));
    // トークンでの承認は、失効した `[trusted]` の項目に今の面の hash も書く (G2) ので、そのまま通る。
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

/// G2: トークンでの承認 (`ksn lock --accept gl@<トークン>`) が、人が書いた根の `[trusted]` の項目 (承認待ちの `{}`・
/// 失効した hash) に今の面の hash を書く。名前と項目は足さず、コメントを保ち、正規形 (E0020 なし) で書く。
#[test]
fn g2_accept_writes_the_trusted_hash() {
    let f = setup("g2_write");
    let toml = || fs::read_to_string(f.app.join("kasane.toml")).unwrap();
    f.allow_unsafe();
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN));
    // `[trusted]` に行が無ければ、承認は lock だけを書く (名前と項目は人だけが書く)。
    let before = toml();
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert_eq!(toml(), before);
    assert!(!toml().contains("[trusted]"), "{}", toml());
    // 承認待ちの `{}` (S5): `--diff` が面の全文を出し、名前だけの承認は門で止まり、トークンの承認が hash を書く。
    write(&f.app.join("kasane.toml"), &before.replacen("[allow]", "[trusted]\n# a person reviewed gl\ngl = { link = {}, unsafe = {} }\n\n[allow]", 1));
    let d = all(&f.w.ksn(&["lock", "--diff"], &f.app));
    assert!(d.contains("awaits approval") && d.contains("=== extern:gl.c_abs (1 line)") && d.contains("c:abs") && d.contains("=== kasane.toml#unsafe.modules (1 line)\n        1 | gl"), "{}", d);
    let o = f.w.ksn(&["lock", "--accept", "gl"], &f.app);
    assert_eq!(o.status.code(), Some(2), "{}", all(&o));
    assert_eq!(f.accept_token().status.code(), Some(0));
    let t = toml();
    assert!(t.contains("# a person reviewed gl\ngl = { link = { hash = \"sha256:") && t.contains("unsafe = { hash = \"sha256:"), "{}", t);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    assert_eq!(f.w.ksn(&["lock", "--diff"], &f.app).status.code(), Some(0));
    // 面が変わった (link 名): E9063 の失効を、トークンの承認が新しい hash に書き換える。
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN.replace("c:abs", "c:labs")));
    assert!(all(&f.check()).contains("E9063"), "{}", all(&f.check()));
    let old = toml();
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert!(toml() != old && toml().contains("# a person reviewed gl"), "{}", toml());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

#[test]
fn changed_or_removed_signatures_stop_with_e9061() {
    let f = setup("sig");
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u64) -> u32 uses [] panics never pub\n    1u32"));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    let out = all(&o);
    assert!(out.contains("E9061") && !out.contains("E9060"), "{}", out);
    assert_eq!(f.w.ksn(&["lock", "--accept", "gl"], &f.app).status.code(), Some(0));
    assert!(f.lock().contains("x: u64"));
    // 注: app が呼ぶ gl.double(21u32) は型が合わなくなるので、診断は E9061 の後の型の誤りになる。
    let g = setup("removed");
    g.bump(&GL1.replace("fn gl.old() -> u32 uses [] panics never pub\n    1u32\nend gl.old\n", ""));
    let out = all(&g.check());
    assert!(out.contains("E9061") && out.contains("gl.old") && out.contains("was removed"), "{}", out);
    assert_eq!(g.w.ksn(&["lock", "--accept", "gl"], &g.app).status.code(), Some(0));
    assert_eq!(g.check().status.code(), Some(0), "{}", all(&g.check()));
}

/// 契約 (`pre` / `post`。ヘッダの継続行) は署名の一部で、pre が強まる・post が弱まる変化は門 (E9060)、逆向きは知らせて止める (E9062)。
#[test]
fn contract_changes_are_gated_by_direction() {
    let f = setup("contract");
    let guarded = GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n", "fn gl.double(x: u32) -> u32 uses [] panics never pub\n  pre x != 0\n");
    let inc = "\nfn gl.inc(x: u32) -> u32 uses [] panics may pub\n  post x < result\n    x + 1u32\nend gl.inc\n";
    // pre を足すのは強まり (門。トークンで承認)。
    f.bump(&format!("{}{}", guarded, inc));
    let out = all(&f.check());
    assert!(out.contains("E9060") && out.contains("contract changed") && out.contains("pre x != 0") && !out.contains("E9061"), "{}", out);
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert!(f.lock().contains("  pre x != 0") && f.lock().contains("  post x < result"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // post を外すのは弱まり (門)。
    f.bump(&format!("{}{}", guarded, inc.replace("  post x < result\n", "")));
    let out = all(&f.check());
    assert!(out.contains("E9060") && out.contains("contract changed") && out.contains("gl.inc"), "{}", out);
    assert_eq!(f.accept_token().status.code(), Some(0));
    // pre を外すのは緩み (知らせて止める。名前で承認)。
    f.bump(&GL1.to_string());
    let out = all(&f.check());
    assert!(out.contains("E9062") && out.contains("contract relaxed") && !out.contains("E9060"), "{}", out);
    assert_eq!(f.w.ksn(&["lock", "--accept", "gl"], &f.app).status.code(), Some(0));
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

/// 範囲型の定義 (`type gl.Pct = u8 range lo..=hi pub`) は公開 API の署名として lock に載る。範囲型の前の古い lock (版 1) から `--upgrade` で版 4 に移し、
/// 範囲の変化 (狭まる・広がる) は E9060、範囲を外す (署名の変化) は E9061 で止まる。契約の弱化 (post を外す) は `contract_changes_are_gated_by_direction`。
#[test]
fn range_type_is_recorded_migrated_from_an_old_lock_and_gated() {
    let f = setup("range_gate");
    let with = |r: &str| format!("type gl.Pct = u8{} pub\n\n{}", r, GL1);
    let accept = |f: &Fx| {
        let d = all(&f.w.ksn(&["lock", "--diff"], &f.app));
        let a = token(&d, "gl").unwrap_or_else(|| "gl".to_string());
        assert_eq!(f.w.ksn(&["lock", "--accept", &a], &f.app).status.code(), Some(0), "{}", d);
    };
    f.bump(&with(" range 0..=100"));
    accept(&f);
    assert!(f.lock().contains("type gl.Pct = u8 range 0..=100 pub"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 範囲型の前の古い lock (版 1。api なし) からの移行: --upgrade で版 4 に上がり、記録は承認の門を通して入る。
    let v1: String = f.lock()
        .lines()
        .take_while(|l| !l.starts_with("trusted"))
        .filter(|l| !l.starts_with("version = \""))
        .map(|l| format!("{}\n", l))
        .collect::<String>()
        .replacen("version = 4", "version = 1", 1);
    write(&f.app.join("kasane.lock"), &v1);
    let o = f.w.ksn(&["lock", "--upgrade"], &f.app);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(f.lock().starts_with("version = 4\n") && !f.lock().contains("gl.Pct"), "{}", f.lock());
    accept(&f);
    assert!(f.lock().contains("type gl.Pct = u8 range 0..=100 pub"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 範囲が狭まる・広がるのは門 (E9060)。
    for r in [" range 0..=50", " range 0..=200"] {
        f.bump(&with(r));
        let out = all(&f.check());
        assert!(out.contains("E9060") && out.contains("range") && !out.contains("E9061"), "{}: {}", r, out);
        accept(&f);
        assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    }
    // 範囲を外す (区別型になる) のは署名の変化 (E9061)。
    f.bump(&with(""));
    let out = all(&f.check());
    assert!(out.contains("E9061") && out.contains("gl.Pct") && !out.contains("E9060"), "{}", out);
}

#[test]
fn narrowed_and_added_definitions_stop_with_e9062() {
    let f = setup("narrow");
    f.bump(&GL1.replace("fn gl.pi() -> u32 uses [io.console.out] panics may pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n    3u32\nend gl.pi", "fn gl.pi() -> u32 uses [] panics never pub\n    3u32\nend gl.pi"));
    let out = all(&f.check());
    assert!(out.contains("E9062") && !out.contains("E9060") && !out.contains("E9061"), "{}", out);
    // 段 3: 公開の関数の本文が変わった (E9071。check は別の致命の診断があると KIR に下ろさず出さないが、--diff と --accept は見る)ので、
    // 名前だけの承認は拒まれ、トークンで通す。
    assert_eq!(f.w.ksn(&["lock", "--accept", "gl"], &f.app).status.code(), Some(2));
    let d = String::from_utf8_lossy(&f.w.ksn(&["lock", "--diff"], &f.app).stdout).to_string();
    let at = d.find("ksn lock --accept gl@").expect("token") + "ksn lock --accept ".len();
    assert_eq!(f.w.ksn(&["lock", "--accept", &d[at..at + 11]], &f.app).status.code(), Some(0));
    assert_eq!(f.check().status.code(), Some(0));
    let g = setup("added");
    g.bump(&format!("{}\nfn gl.extra() -> u32 uses [] panics never pub\n    5u32\nend gl.extra\n", GL1));
    let o = g.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    let out = all(&o);
    assert!(out.contains("E9062") && out.contains("gl.extra") && out.contains("was added"), "{}", out);
    // 非公開の関数の追加は止めない。公開の関数の本体だけの変更は、署名・効果が同じでも段 3 の門 (E9071) だけが止める。
    let h = setup("private");
    h.bump(&format!("{}\nfn gl.hidden() -> u32 uses [io.console.out] panics may\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n    5u32\nend gl.hidden\n", GL1.replace("(core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "(core.num.Wrapping.new(x) + core.num.Wrapping.new(x)).get()")));
    let out = all(&h.check());
    assert!(out.contains("E9071") && !out.contains("E9060") && !out.contains("E9061") && !out.contains("E9062") && !out.contains("hidden"), "{}", out);
}

#[test]
fn accept_requires_a_dependency_and_path_dependencies_are_recorded() {
    let f = setup("accept_args");
    assert_eq!(f.w.ksn(&["lock", "--accept"], &f.app).status.code(), Some(2));
    assert_eq!(f.w.ksn(&["lock", "--accept", "nope"], &f.app).status.code(), Some(2));
    // L2: path 依存も記録して比べる (同じ作業ツリーにあることを信頼の理由にしない)。
    let pl = f.w.path("pl");
    write(&pl.join("kasane.toml"), &manifest("pl", false, ""));
    write(&pl.join("src/pl.ksn"), "fn pl.one() -> u32 uses [] panics never pub
    1u32
end pl.one
");
    let toml = fs::read_to_string(f.app.join("kasane.toml")).unwrap();
    write(&f.app.join("kasane.toml"), &format!("{}pl = {{ path = \"../pl\" }}
", toml));
    assert_eq!(first::update(&|a: &[&str]| f.w.ksn(a, &f.app)).status.code(), Some(0));
    let lock = f.lock();
    assert!(lock.contains("fqn = \"pl.one\""), "{}", lock);
    assert_eq!(f.w.ksn(&["lock", "--accept", "pl"], &f.app).status.code(), Some(0));
    write(&pl.join("src/pl.ksn"), "fn pl.one() -> u32 uses [io.console.out] panics may pub
    core.mem.drop(std.io.print_line(\"x\"))
    core.check.is_true(true)
    1u32
end pl.one
");
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9022"), "{}", all(&o));
}

#[test]
fn version_1_locks_are_read_and_upgraded() {
    let f = setup("upgrade");
    // 版 1 の形 (api なし) に戻す。
    let v1: String = f.lock()
        .lines()
        .take_while(|l| !l.starts_with("trusted"))
        .filter(|l| !l.starts_with("version = \""))
        .map(|l| format!("{}\n", l))
        .collect::<String>()
        .replacen("version = 4", "version = 1", 1);
    write(&f.app.join("kasane.lock"), &v1);
    // 版 1 は api の記録を持たず承認の関門 (E9060-E9062) を無効にするので、git 依存があるとき check は止める (S4・L1 の E9048)。
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("version 1"), "{}", all(&o));
    // `vendor` は lock を書かない (版 1 からの初めての記録は `--upgrade` と `--accept` の門を通す。決定 7)。
    assert_eq!(f.w.ksn(&["vendor"], &f.app).status.code(), Some(0));
    assert_eq!(f.lock(), v1);
    let o = f.w.ksn(&["lock", "--upgrade"], &f.app);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    let lock = f.lock();
    assert!(lock.starts_with("version = 4\n") && !lock.contains("fqn = \"gl.double\""), "{}", lock);
    // 記録の無い依存の初めての記録は門に掛かる (L8・決定 24): 名前だけは拒み、`--diff` のトークンで承認する。
    assert_eq!(f.w.ksn(&["lock", "--accept", "gl"], &f.app).status.code(), Some(2));
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert!(f.lock().contains("fqn = \"gl.double\""), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0));
    // 版 4 で api の記録が欠けていれば止める。
    let v4_no_api: String = f.lock()
        .lines()
        .take_while(|l| !l.starts_with("trusted"))
        .map(|l| format!("{}\n", l))
        .collect::<String>();
    write(&f.app.join("kasane.lock"), &v4_no_api);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9021") && all(&o).contains("no recorded api"), "{}", all(&o));
}

/// L8 (決定 24): 初めての依存は `ksn update` が記録せず、`ksn lock --diff` のトークンでしか記録されない (名前だけと `--all` は拒む)。
#[test]
fn l8_a_first_git_dependency_needs_the_token() {
    let f = setup("first");
    write(&f.app.join("kasane.lock"), "version = 1\n");
    let o = f.w.ksn(&["update"], &f.app);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(all(&o).contains("gl has no record yet") && all(&o).contains("ksn lock --diff"), "{}", all(&o));
    assert!(f.lock().contains("name = \"gl\"") && !f.lock().contains("fqn = "), "{}", f.lock());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9021") && all(&o).contains("first dependency"), "{}", all(&o));
    let before = f.lock();
    for args in [&["lock", "--accept", "gl"][..], &["lock", "--accept", "--all"][..]] {
        let o = f.w.ksn(args, &f.app);
        assert_eq!(o.status.code(), Some(2), "{:?}: {}", args, all(&o));
        assert_eq!(f.lock(), before, "{:?} must not write the lock", args);
    }
    let d = all(&f.w.ksn(&["lock", "--diff"], &f.app));
    assert!(d.contains("first dependency with no recorded api") && d.contains("this token is required"), "{}", d);
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert!(f.lock().contains("fqn = \"gl.double\""), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 2 つ目の依存: ほかの依存 (差の無い gl) を名前だけで承認しても、記録の無い依存はついでに記録されない。
    let pl = f.w.path("pl");
    write(&pl.join("kasane.toml"), &manifest("pl", false, ""));
    write(&pl.join("src/pl.ksn"), "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n");
    let toml = fs::read_to_string(f.app.join("kasane.toml")).unwrap();
    write(&f.app.join("kasane.toml"), &format!("{}pl = {{ path = \"../pl\" }}\n", toml));
    let o = f.w.ksn(&["update"], &f.app);
    assert!(all(&o).contains("pl has no record yet"), "{}", all(&o));
    let o = f.w.ksn(&["lock", "--accept", "gl"], &f.app);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(!f.lock().contains("fqn = \"pl.one\""), "{}", f.lock());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9021") && all(&o).contains("first dependency"), "{}", all(&o));
    // `trusted = {}` だけの手書きの記録も初めての記録と同じ門 (名前だけは拒む)。
    let lock = f.lock();
    let at = lock.find("name = \"pl\"").unwrap();
    let end = at + lock[at..].find("deps = []\n").unwrap() + "deps = []\n".len();
    write(&f.app.join("kasane.lock"), &format!("{}trusted = {{}}\n{}", &lock[..end], &lock[end..]));
    let o = f.w.ksn(&["lock", "--accept", "pl"], &f.app);
    assert_eq!(o.status.code(), Some(2), "{}", all(&o));
    assert!(all(&f.w.ksn(&["lock", "--diff"], &f.app)).contains("first dependency with no recorded api"));
}

#[test]
fn explain_knows_the_new_codes() {
    let f = setup("explain");
    for c in ["E9060", "E9061", "E9062"] {
        let o = f.w.ksn(&["explain", c], &f.app);
        assert_eq!(o.status.code(), Some(0), "{}: {}", c, all(&o));
        assert!(all(&o).contains("lock --accept"), "{}: {}", c, all(&o));
    }
}

/// G1 (改修計画 A6): 門に掛かる変化 (E9060 など) は `ksn lock --diff` が出した `依存@<8桁>` のトークンが今の差分と
/// 一致したときだけ承認できる。名前だけの `--accept`・`--accept --all`・違うトークン・古い差分のトークンは拒み、lock を書かない。
/// E9061・E9062 だけの依存はトークンなしで通る。
#[test]
fn g1_gated_changes_need_the_token_of_the_current_diff() {
    let f = setup("token");
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u32) -> u32 uses [io.console.out] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()"));
    let before = f.lock();
    for args in [&["lock", "--accept", "gl"][..], &["lock", "--accept", "--all"][..], &["lock", "--accept", "gl@00000000"][..], &["lock", "--accept", "gl@zz"][..]] {
        let o = f.w.ksn(args, &f.app);
        assert_eq!(o.status.code(), Some(2), "{:?}: {}", args, all(&o));
        assert!(all(&o).contains("token") && all(&o).contains("ksn lock --diff"), "{:?}: {}", args, all(&o));
        assert_eq!(f.lock(), before, "{:?} must not write the lock", args);
    }
    // check の文面もトークンの承認を案内する。
    assert!(all(&f.check()).contains("ksn lock --accept gl@<token>"), "{}", all(&f.check()));
    let d = all(&f.w.ksn(&["lock", "--diff"], &f.app));
    let old = token(&d, "gl").unwrap_or_else(|| panic!("no token:\n{}", d));
    assert_eq!(token(&all(&f.w.ksn(&["lock", "--diff"], &f.app)), "gl").as_deref(), Some(old.as_str()), "the token is stable");
    // 差分が変わると古いトークンは通らない。
    f.bump(&GL1.replace("fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()", "fn gl.double(x: u32) -> u32 uses [io.console.out] panics may pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()"));
    let before = f.lock();
    let o = f.w.ksn(&["lock", "--accept", &old], &f.app);
    assert_eq!(o.status.code(), Some(2), "{}", all(&o));
    assert_eq!(f.lock(), before);
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert!(f.lock().contains("uses [io.console.out] panics may pub"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // E9062 だけなら名前だけで通る (トークンも通る)。
    let g = setup("token_narrow");
    g.bump(&format!("{}\nfn gl.extra() -> u32 uses [] panics never pub\n    5u32\nend gl.extra\n", GL1));
    assert_eq!(g.w.ksn(&["lock", "--accept", "--all"], &g.app).status.code(), Some(0));
    assert_eq!(g.check().status.code(), Some(0), "{}", all(&g.check()));
}

/// G1: 全権の印の増加も門に掛ける。前の印は lock の記録 (`unsafe_modules`・extern・`native_libs`) から求めるので、
/// 根の `[trusted]` で承認された依存の面が lock に無いまま印が付くと、名前だけの承認は止まる。
#[test]
fn g1_a_new_full_power_mark_is_gated() {
    let f = setup("token_mark");
    f.allow_unsafe();
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN));
    f.trust();
    let d = all(&f.w.ksn(&["lock", "--diff"], &f.app));
    assert!(d.contains("newly full power") && d.contains("unsafe") && d.contains("link"), "{}", d);
    let o = f.w.ksn(&["lock", "--accept", "gl"], &f.app);
    assert_eq!(o.status.code(), Some(2), "{}", all(&o));
    assert_eq!(f.accept_token().status.code(), Some(0));
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 記録に載った後は印は増えていない (差分なし)。
    let o = f.w.ksn(&["lock", "--diff"], &f.app);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
}

/// L6: 差分を見た承認 (失効した `[trusted]` の項目を `ksn lock --accept 依存@<トークン>` で書き直す) だけが `reviewed_from` に
/// 差分の元の面の hash を書く。初めての承認 (承認待ちの `{}`) では書かない。lock の `trusted` は根の行の写し。
#[test]
fn l6_reviewed_from_is_written_by_the_approval_after_a_diff() {
    let f = setup("l6_reviewed");
    let toml = || fs::read_to_string(f.app.join("kasane.toml")).unwrap();
    f.allow_unsafe();
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN));
    write(&f.app.join("kasane.toml"), &toml().replacen("[allow]", "[trusted]\ngl = { link = {}, unsafe = {} }\n\n[allow]", 1));
    assert_eq!(f.accept_token().status.code(), Some(0));
    let first = toml();
    assert!(first.contains("link = { hash = \"sha256:") && !first.contains("reviewed_from"), "{}", first);
    let link = |t: &str| t.split("link = { hash = \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let old = link(&first);
    assert!(f.lock().contains(&format!("trusted = {{ link = {{ hash = \"{}\" }}, unsafe = {{ hash = \"sha256:", old)) && f.lock().contains("modules = [\"gl\"]"), "{}", f.lock());
    // 面が変わった (link 名): 差分を見せた E9063 の承認は、元の hash を reviewed_from に書く。
    f.bump(&format!("{}\n{}", GL1, GL_EXTERN.replace("c:abs", "c:labs")));
    assert!(all(&f.check()).contains("E9063"), "{}", all(&f.check()));
    assert_eq!(f.accept_token().status.code(), Some(0));
    let t = toml();
    let now = link(&t);
    assert!(now != old && t.contains(&format!("link = {{ hash = \"{}\", reviewed_from = \"{}\" }}", now, old)), "{}", t);
    // unsafe の面 (モジュールのソース) も変わったので、同じく元の hash を書く。
    let old_unsafe = first.split("unsafe = { hash = \"").nth(1).unwrap().split('"').next().unwrap();
    assert!(t.contains(&format!("reviewed_from = \"{}\" }} }}", old_unsafe)), "{}", t);
    assert!(f.lock().contains(&format!("reviewed_from = \"{}\"", old)), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}
