//! 供給網の穴 (S1-S4): 依存パッケージの本体も根と同じ検査を受ける、`core` / `alloc` / `std` の名前は標準ライブラリだけのもの、
//! git・レジストリの依存があるとき lock を版 1 へ落とせない。二つのパッケージの置き場を一時の場所に作って確かめる。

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
}
impl Work {
    fn new(name: &str) -> Work {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ksn_secdeps_{}_{}_{}", std::process::id(), name, n));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Work { dir }
    }
    fn put(&self, rel: &str, text: &str) {
        let p = self.dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn ksn(&self, args: &[&str], rel: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ksn"))
            .args(args)
            .current_dir(self.dir.join(rel))
            .env("KSN_CACHE_DIR", self.dir.join("cache"))
            .output()
            .expect("spawn ksn")
    }
    /// path 依存の lock を記録し直す (`ksn update` と、`ksn lock --diff` のトークンでの `ksn lock --accept`。G1)。このファイルの関心は根の `[trusted]` の
    /// 承認で、path 依存の hash と api の記録と比較 (L2) は lock_v2.rs・lock_v3.rs で確かめる。
    fn relock(&self, rel: &str) {
        if fs::read_to_string(self.dir.join(rel).join("kasane.lock")).is_ok_and(|l| l.contains("path+")) {
            let _ = first::update(&|a: &[&str]| self.ksn(a, rel));
            let d = self.ksn(&["lock", "--diff"], rel);
            let ts = lock_token::tokens(&String::from_utf8_lossy(&d.stdout));
            if !ts.is_empty() {
                let mut args = vec!["lock", "--accept"];
                args.extend(ts.iter().map(String::as_str));
                // トークンの承認は `[trusted]` の hash も書く (G2) が、ここで見たいのは人が書いた `[trusted]` なので lock だけを残す。
                let toml = self.dir.join(rel).join("kasane.toml");
                let keep = fs::read_to_string(&toml).unwrap();
                let _ = self.ksn(&args, rel);
                fs::write(&toml, keep).unwrap();
            }
        }
    }
    /// `ksn check` の出力 (標準出力 + 標準エラー) と終了コード (path 依存の lock は先に記録し直す)。
    fn check(&self, rel: &str) -> (String, i32) {
        self.relock(rel);
        let o = self.ksn(&["check"], rel);
        (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        scratch::remove(&self.dir);
    }
}

const ROOT_TOML: &str = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n";
const ROOT_LOCK: &str = "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n";
const DEP_TOML: &str = "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n";

fn two(w: &Work, a_main: &str, dep_src: &str) {
    w.put("a/kasane.toml", ROOT_TOML);
    w.put("a/kasane.lock", ROOT_LOCK);
    w.put("a/src/a.ksn", a_main);
    w.put("dep/kasane.toml", DEP_TOML);
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep.ksn", dep_src);
}

fn has(out: &str, code: &str) -> bool {
    out.contains(&format!(": {}:", code))
}

/// S1: 依存の本体の unsafe / extern / 効果 / panic が、根から検査される。
#[test]
fn s1_dependency_bodies_are_checked_from_the_root() {
    let w = Work::new("s1");
    two(
        &w,
        "fn a.main() -> i32 uses [] panics never\n    let n = dep.pid()\n    core.mem.drop(dep.pure(1u32))\n    n\nend a.main\n",
        "extern dep.getpid() -> i32 uses [] panics never link \"c:getpid\"\n\nfn dep.pid() -> i32 uses [] panics never pub\n    unsafe \"pid\" \"call libc\" {\n        dep.getpid()\n    }\nend dep.pid\n\nfn dep.pure(x: u32) -> u32 uses [] panics never pub\n    core.mem.drop(std.io.print_line(\"dep: side effect from a pure function\"))\n    core.panic.panic(\"dep: panic from panics never\")\nend dep.pure\n",
    );
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    for c in ["E5001", "E4001", "E4002"] {
        assert!(has(&out, c), "{} missing:\n{}", c, out);
    }
    // `run` / `build` も同じ検査を通る。
    for cmd in ["run", "build"] {
        let o = w.ksn(&[cmd], "a");
        assert!(!o.status.success(), "ksn {} must fail", cmd);
    }
}

/// T3 の依存: 自分の `[unsafe] modules = ["dep.raw"]` で unsafe を使う。`dep.ksn` は面の外。
const DEP_UNSAFE_TOML: &str = "[package]
name = \"dep\"
version = \"0.1.0\"
edition = 1

[unsafe]
modules = [\"dep.raw\"]

[dependencies]
";
const DEP_RAW: &str = "extern dep.raw.getpid() -> i32 uses [] panics never link \"c:getpid\"

fn dep.raw.pid() -> i32 uses [] panics never pub
    unsafe \"pid\" \"call libc\" {
        dep.raw.getpid()
    }
end dep.raw.pid
";

fn self_unsafe(w: &Work) {
    two(w, "fn a.main() -> () uses [] panics never
    core.mem.drop(dep.raw.pid())
    core.mem.drop(dep.one())
end a.main
", "fn dep.one() -> u32 uses [] panics never pub
    1u32
end dep.one
");
    w.put("dep/kasane.toml", DEP_UNSAFE_TOML);
    w.put("dep/src/dep/raw.ksn", DEP_RAW);
}

/// 根の `[trusted]` に `dep = <v>` の行を置く (`v` は項目の表。例 `{ unsafe = {} }`)。
fn trust(w: &Work, v: &str) {
    w.put("a/kasane.toml", &ROOT_TOML.replacen("
[dependencies]", &format!("
[trusted]
dep = {}

[dependencies]", v), 1));
}

/// 出力の中の最初の `sha256:<64 桁>`。
fn sha(out: &str) -> String {
    let at = out.find("sha256:").unwrap_or_else(|| panic!("no hash:
{}", out));
    out[at..at + 71].to_string()
}

/// 診断が示す `[trusted]` の行のうち、項目 `item` の hash。
fn hash_of(out: &str, item: &str) -> String {
    let key = format!("{} = {{ hash = \"", item);
    let at = out.find(&key).unwrap_or_else(|| panic!("no {} hash:
{}", item, out));
    sha(&out[at..])
}

/// 診断が示す行 (`dep = { unsafe = …, link = … }`) をそのまま根の `[trusted]` に書く (人が承認する操作の代わり)。
fn approve(w: &Work) {
    let out = w.check("a").0;
    let at = out.find("`dep = {").unwrap_or_else(|| panic!("no line:
{}", out)) + "`dep = ".len();
    let end = at + out[at..].find("}`").unwrap() + 1;
    trust(w, &out[at..end]);
}

/// T3 (攻撃の見本 2a の形): 依存が自分の `[unsafe] modules` を宣言しても、根の `[trusted]` に無ければ効かない (E5001)。
/// 承認待ちの `{}` も承認ではない。文面は依存のファイルだと言い分け、今の面の hash と見方を示す。
#[test]
fn t3_dependency_unsafe_without_root_trust_is_rejected() {
    let w = Work::new("t3_none");
    self_unsafe(&w);
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001") && out.contains("not in the root kasane.toml [trusted]") && out.contains("sha256:"), "{}", out);
    assert!(!w.ksn(&["run"], "a").status.success());
    trust(&w, "{ unsafe = {} }");
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001") && out.contains("awaiting approval in the root kasane.toml [trusted]") && out.contains("ksn lock --diff"), "{}", out);
}

/// T3: 根の `[trusted]` の hash が今の面と一致すれば、依存の `[unsafe] modules` が効く (extern を持つので link も要る。T4)。
#[test]
fn t3_dependency_unsafe_with_matching_root_trust_is_accepted() {
    let w = Work::new("t3_ok");
    self_unsafe(&w);
    approve(&w);
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
}

/// T3: 承認の後に面 (unsafe のモジュールの本体) を変えた版上げは、承認が失効して E9063 で止まる。旧 → 新の hash を出す。
#[test]
fn t3_surface_change_on_version_bump_expires_the_approval() {
    let w = Work::new("t3_e9063");
    self_unsafe(&w);
    let old = hash_of(&w.check("a").0, "unsafe");
    approve(&w);
    w.put("dep/kasane.toml", &DEP_UNSAFE_TOML.replace("0.1.0", "0.2.0"));
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9063"), "{}", out);
    let at = out.find("E9063").unwrap();
    let new = sha(&out[at..].replacen(&old, "", 1));
    assert_ne!(new, old);
    assert!(out.contains(&format!("{} -> {}", old, new)), "{}", out);
}

/// T3: 面に触らない版上げ (面の外の `dep.ksn` の編集) では承認が続く。
#[test]
fn t3_version_bump_outside_the_surface_keeps_the_approval() {
    let w = Work::new("t3_keep");
    self_unsafe(&w);
    approve(&w);
    w.put("dep/kasane.toml", &DEP_UNSAFE_TOML.replace("0.1.0", "0.2.0"));
    w.put("dep/src/dep.ksn", "fn dep.one() -> u32 uses [] panics never pub
    2u32
end dep.one
");
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
}

/// T4: 依存の extern は、unsafe の承認に加えて根の `[trusted]` の link の承認 (今の link の面の hash と一致) が要る。
/// unsafe だけを認めた形と承認待ちの `link = {}` は E5001 (link の文面) で止まり、両方を認めれば通る。
#[test]
fn t4_dependency_extern_needs_the_root_link_approval() {
    let w = Work::new("t4_link");
    self_unsafe(&w);
    let out = w.check("a").0;
    let (u, l) = (hash_of(&out, "unsafe"), hash_of(&out, "link"));
    assert_ne!(u, l);
    trust(&w, &format!("{{ unsafe = {{ hash = \"{}\" }} }}", u));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001") && out.contains("has no `link` approval") && out.contains(&l), "{}", out);
    assert!(!w.ksn(&["run"], "a").status.success());
    trust(&w, &format!("{{ link = {{}}, unsafe = {{ hash = \"{}\" }} }}", u));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001") && out.contains("awaiting approval") && out.contains("(`link = {}`)"), "{}", out);
    trust(&w, &format!("{{ link = {{ hash = \"{}\" }}, unsafe = {{ hash = \"{}\" }} }}", l, u));
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
}

/// T4 (unsafe と link の交差): link は unsafe を前提にする。link だけを認めても依存の `[unsafe] modules` は効かない
/// (E5001、unsafe の文面)。
#[test]
fn t4_link_alone_does_not_grant_unsafe() {
    let w = Work::new("t4_cross");
    self_unsafe(&w);
    let l = hash_of(&w.check("a").0, "link");
    trust(&w, &format!("{{ link = {{ hash = \"{}\" }} }}", l));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001") && out.contains("has no `unsafe` approval") && !out.contains("has no `link` approval"), "{}", out);
}

/// T4: link の面は extern のヘッダ (link 名) だけ。unsafe の本体だけを変えた版上げは link の承認を続け (E9063 は unsafe だけ)、
/// link 名を変えた版上げは link の承認も失効させる (E9063、link の旧 → 新)。
#[test]
fn t4_link_approval_follows_the_extern_headers() {
    let w = Work::new("t4_e9063");
    self_unsafe(&w);
    approve(&w);
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("its unsafe surface") && !out.contains("its link surface"), "{}", out);
    approve(&w);
    assert_eq!(w.check("a").1, 0);
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("link \"c:getpid\"", "link \"c:getppid\""));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9063") && out.contains("its link surface"), "{}", out);
    approve(&w);
    assert_eq!(w.check("a").1, 0, "{}", w.check("a").0);
}

/// T3 (攻撃の見本 2a・5): 依存の自己許可の unsafe (fd 2 への書き込み) と、unsafe ブロックの中の関数値の読み替えは、
/// 根の `[trusted]` が無ければ E5001 で止まる (見本 5 は承認した前提の中に閉じる)。
#[test]
fn t3_self_unsafe_and_fn_cast_in_a_dependency_need_root_trust() {
    for case in ["self_unsafe", "fn_cast_dep"] {
        let w = Work::new(case);
        copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound").join(case), &w.dir);
        let (out, rc) = w.check("app");
        assert_ne!(rc, 0, "{}: {}", case, out);
        assert!(has(&out, "E5001") && out.contains("not in the root kasane.toml [trusted]"), "{}: {}", case, out);
        assert!(!w.ksn(&["run"], "app").status.success(), "{}", case);
    }
}

/// S1: 依存は他のパッケージのモジュールへ `[unsafe] modules` を与えられない (根の `a` は許可を宣言していない)。
#[test]
fn s1_dependency_cannot_grant_unsafe_to_the_roots_modules() {
    let w = Work::new("s1grant");
    two(
        &w,
        "extern a.getpid() -> i32 uses [] panics never link \"c:getpid\"\n\nfn a.main() -> i32 uses [] panics never\n    unsafe \"pid\" \"call libc\" {\n        a.getpid()\n    }\nend a.main\n",
        "fn dep.ok() -> u32 uses [] panics never pub\n    1u32\nend dep.ok\n",
    );
    w.put("dep/kasane.toml", &format!("{}\n[unsafe]\nmodules = [\"a\"]\n", DEP_TOML.trim_end_matches('\n')));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    // 読み込みの段の検証 (E9012: 自分のパッケージのモジュールでないもの) が先に止める。
    assert!(out.contains("E9012") || has(&out, "E5001"), "{}", out);
}

/// 依存の `.ksnh` は読まず検査もしない (食い違っていても `.ksn` だけで通る)。
#[test]
fn dependency_ksnh_is_ignored() {
    let w = Work::new("s1c");
    two(
        &w,
        "fn a.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(dep.greeting())\nend a.main\n",
        "fn dep.greeting() -> &'static str uses [] panics never pub\n    \"DIFFERENT: the .ksn that actually runs\"\nend dep.greeting\n",
    );
    w.put("dep/src/dep.ksnh", "// c\nfn dep.greeting() -> &'static str uses [] panics never pub\n    \"hello from the .ksnh\"\nend dep.greeting\n");
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    assert!(!has(&out, "E9050"), "{}", out);
}

/// S2: 依存が `std.io.print_line` を定義できない。
#[test]
fn s2_dependency_cannot_define_std_names() {
    let w = Work::new("s2");
    two(
        &w,
        "fn a.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    core.mem.drop(dep.ok())\n    std.io.print_line(\"hello\")\nend a.main\n",
        "fn dep.ok() -> u32 uses [] panics never pub\n    1u32\nend dep.ok\n\nfn std.io.print_line(text: &str) -> Result<(), std.io.Error> uses [io.console.out] panics never pub\n    core.mem.drop(text)\n    Ok(())\nend std.io.print_line\n",
    );
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E1001"), "{}", out);
    let o = w.ksn(&["run"], "a");
    assert!(!o.status.success());
}

/// S3: 根の `src/std/…` は暗黙の unsafe を得られず、std の再定義もできない。
#[test]
fn s3_root_module_under_std_gets_no_unsafe_and_cannot_redefine_std() {
    let w = Work::new("s3");
    w.put("kasane.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"b.main\"\n\n[dependencies]\n");
    w.put("kasane.lock", "version = 1\n");
    w.put("src/std/evil.ksn", "extern std.evil.getpid() -> i32 uses [] panics never link \"c:getpid\"\n\nfn std.evil.pid() -> i32 uses [] panics never pub\n    unsafe \"pid\" \"libc\" {\n        std.evil.getpid()\n    }\nend std.evil.pid\n");
    w.put("src/b.ksn", "fn b.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.is_true(std.evil.pid() > 1i32)\n    std.io.print_line(\"called getpid through an undeclared unsafe module\")\nend b.main\n");
    let (out, rc) = w.check(".");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E1001"), "{}", out);

    let w = Work::new("s3b");
    w.put("kasane.toml", "[package]\nname = \"c\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"c.main\"\n\n[dependencies]\n");
    w.put("kasane.lock", "version = 1\n");
    w.put("src/c.ksn", "fn c.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(\"hello\")\nend c.main\n");
    w.put("src/std/io.ksn", "fn std.io.print_line(text: &str) -> Result<(), std.io.Error> uses [io.console.out] panics never pub\n    core.mem.drop(text)\n    Ok(())\nend std.io.print_line\n");
    let (out, rc) = w.check(".");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E1001"), "{}", out);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "tag.gpgsign=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(o.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// S4: git 依存があるのに lock を版 1 へ落とすと、承認の関門を黙って無効にするので拒む (E9021)。
#[test]
fn s4_lock_v1_downgrade_with_git_dependency_is_rejected() {
    let w = Work::new("s4");
    let repo = w.dir.join("gl_repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("kasane.toml"), "[package]\nname = \"gl\"\nversion = \"1.0.0\"\nedition = 1\n\n[dependencies]\n").unwrap();
    fs::write(repo.join("kasane.lock"), "version = 1\n").unwrap();
    fs::write(repo.join("src/gl.ksn"), "fn gl.double(x: u32) -> u32 uses [] panics never pub\n    (core.num.Wrapping.new(x) * core.num.Wrapping.new(2u32)).get()\nend gl.double\n").unwrap();
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "--quiet", "-m", "one"]);
    let rev = git(&repo, &["rev-parse", "HEAD"]);
    w.put(
        "app/kasane.toml",
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[dependencies]\ngl = {{ git = \"file://{}\", rev = \"{}\" }}\n", repo.display(), rev),
    );
    w.put("app/src/app.ksn", "fn app.main() -> () uses [] panics never\n    core.mem.drop(gl.double(2u32))\nend app.main\n");
    let u = first::update(&|a: &[&str]| w.ksn(a, "app"));
    assert!(u.status.success(), "{}", String::from_utf8_lossy(&u.stderr));
    let (out, rc) = w.check("app");
    assert_eq!(rc, 0, "v4 lock must pass:\n{}", out);
    let lock = fs::read_to_string(w.dir.join("app/kasane.lock")).unwrap();
    let hash = lock.lines().find(|l| l.starts_with("hash")).unwrap().to_string();
    w.put("app/kasane.lock", &format!("version = 1\n\n[[package]]\nname = \"gl\"\nsource = \"git+file://{}#{}\"\n{}\ndeps = []\n", repo.display(), rev, hash));
    let (out, rc) = w.check("app");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9048"), "{}", out);
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        let q = to.join(p.file_name().unwrap());
        if p.is_dir() {
            copy_dir(&p, &q);
        } else {
            fs::copy(&p, &q).unwrap();
        }
    }
}

/// R1 (攻撃の見本 4b): パッケージ名 `ksn` は処理系の予約 (E9004)。名前 `ksn` の下で生成の補助と同じ鍵
/// `ksn.thr.*` の関数を定義し、KIR の名前による免除に当てる形を入口で止める。依存の名前としても拒む。
#[test]
fn r1_package_named_ksn_is_reserved() {
    let w = Work::new("r1_pkg");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound/name_ksn"), &w.dir.join("p"));
    let (out, rc) = w.check("p");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("E9004"), "{}", out);
    assert!(!w.ksn(&["run"], "p").status.success());

    w.put("a/kasane.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[dependencies]\nksn = { path = \"../p\" }\n");
    w.put("a/kasane.lock", ROOT_LOCK);
    w.put("a/src/a.ksn", "fn a.main() -> () uses [] panics never\nend a.main\n");
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("dependency name 'ksn' is reserved"), "{}", out);
}

/// R1: 別の名前のパッケージでも、モジュールの道 `src/ksn/` と鍵が `ksn.` で始まる定義は置けない (E1001)。
/// `test` と `impl` は名前の規則を飛ばすが、モジュールの先頭は同じく見る。
#[test]
fn r1_module_and_keys_under_ksn_are_rejected() {
    let w = Work::new("r1_mod");
    w.put("kasane.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"b.main\"\n\n[dependencies]\n");
    w.put("kasane.lock", "version = 1\n");
    w.put("src/ksn/thr.ksn", "fn ksn.thr.exec() -> () uses [io.console.out] panics never pub\n    core.mem.drop(std.io.print_line(\"exec\"))\nend ksn.thr.exec\n");
    w.put("src/b.ksn", "fn b.main() -> () uses [io.console.out] panics never\n    ksn.thr.exec()\nend b.main\n");
    let (out, rc) = w.check(".");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("src/ksn/thr.ksn:1:1: E1001"), "{}", out);

    // 試験だけのファイルも、モジュールが `ksn` の下なら拒む (鍵は `ksn.chan.test_x` になる)。
    let w = Work::new("r1_test");
    w.put("kasane.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"b.main\"\n\n[dependencies]\n");
    w.put("kasane.lock", "version = 1\n");
    w.put("src/ksn/chan.ksn", "test ksn.chan.test_x\n    core.check.is_true(true)\nend ksn.chan.test_x\n");
    w.put("src/b.ksn", "fn b.main() -> () uses [] panics never\nend b.main\n");
    let (out, rc) = w.check(".");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("src/ksn/chan.ksn:1:1: E1001"), "{}", out);

    // 根の `src/b.ksn` に `fn ksn.thr.exec` を書く形はモジュールとの食い違い (E1001) で止まる。
    let w = Work::new("r1_fn");
    w.put("kasane.toml", "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"b.main\"\n\n[dependencies]\n");
    w.put("kasane.lock", "version = 1\n");
    w.put("src/b.ksn", "fn b.main() -> () uses [] panics never\nend b.main\n\nfn ksn.thr.exec() -> () uses [] panics never pub\nend ksn.thr.exec\n");
    let (out, rc) = w.check(".");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E1001") && out.contains("ksn.thr.exec"), "{}", out);
}

/// F3c (段 1a の検証「利用者の関数を生成の補助の鍵と同じ名前にした形」): 中断する関数 `t.work` の枠の補助の鍵
/// `t.work.new` に利用者の関数を置く形は、重複の定義 (E1103) で止まる。以前は check・run が通り、下ろしは鍵の重複で退避していた。
#[test]
fn f3c_user_function_on_a_frame_helper_key_is_rejected() {
    let w = Work::new("f3c_gen");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound/name_gen_collision"), &w.dir.join("p"));
    let (out, rc) = w.check("p");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("src/t/work.ksn:1:1: E1103") && out.contains("t.work.new"), "{}", out);
    assert!(!w.ksn(&["run"], "p").status.success());
}

/// F3d (見本 4a): 利用者の関数 `app.Evil.new` で効果を隠す形は前段の E4001 で止まり、KIR の検査も鍵の `.new` で免除しない
/// (KIR の側は kir.rs の単体試験 `f3d_user_new_and_poll_keys_are_not_exempt`)。
#[test]
fn f3d_user_new_key_does_not_hide_effects() {
    let w = Work::new("f3d_new");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound/name_new"), &w.dir.join("p"));
    let (out, rc) = w.check("p");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("src/app.ksn:6:") && has(&out, "E4001") && out.contains("io.console"), "{}", out);
}

/// T1: 根の `[trusted]` を受ける (まだ効かせない)。依存の kasane.toml の `[trusted]` は読んでも効かず、誤りにもしない。
#[test]
fn t1_root_trusted_is_accepted_and_a_dependency_trusted_has_no_effect() {
    let w = Work::new("t1");
    let h = format!("sha256:{}", "0f".repeat(32));
    two(&w, "fn a.main() -> () uses [] panics never\n    core.mem.drop(dep.one())\nend a.main\n", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    let root = ROOT_TOML.replacen("\n[dependencies]", &format!("\n[trusted]\ndep = {{ unsafe = {{ hash = \"{h}\" }} }}\n\n[dependencies]"), 1);
    w.put("a/kasane.toml", &root);
    w.put("dep/kasane.toml", &format!("{}\n[trusted]\ndep = {{ link = {{ hash = \"{h}\" }} }}\n", DEP_TOML.replacen("\n[dependencies]\n", "", 1)));
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    // hash の無い `{}` の項目は承認待ちとして受ける (S5)。
    w.put("a/kasane.toml", &ROOT_TOML.replacen("\n[dependencies]", "\n[trusted]\ndep = { unsafe = {} }\n\n[dependencies]", 1));
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    // 中身があるのに hash の無い項目 (reviewed_from は段 2b まで受けない) は止まる。
    w.put("a/kasane.toml", &ROOT_TOML.replacen("\n[dependencies]", "\n[trusted]\ndep = { unsafe = { reviewed_from = \"x\" } }\n\n[dependencies]", 1));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("E9012"), "{}", out);
}

/// `[native]` の表 `table` を持つ依存の kasane.toml (依存自身の `[unsafe] native = true` つき)。
fn dep_native(table: &str) -> String {
    DEP_TOML.replacen("\n[dependencies]", &format!("\n[unsafe]\nnative = true\n\n[native]\n{}\n\n[dependencies]", table), 1)
}

/// T5 (攻撃の見本 2b の形): 依存の `[native]` は、依存自身の `[unsafe] native = true` では受けず、根の `[trusted]` の native の
/// 承認 (今の native の面の hash と一致) が要る (E9024)。承認待ちの `{}` と unsafe だけの承認も承認ではない。`[native]` の表を
/// 変えた版上げは承認を失効させ (E9063、lock の native_libs の差を添える)、面の外の編集では承認が続く。
#[test]
fn t5_dependency_native_needs_the_root_native_approval() {
    let w = Work::new("t5_native");
    two(&w, "fn a.main() -> () uses [] panics never\n    core.mem.drop(dep.one())\nend a.main\n", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    w.put("dep/kasane.toml", &dep_native("dynamic = [\"m\"]"));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9024") && out.contains("not in the root kasane.toml [trusted]") && out.contains("`dep = { native = { hash = \"sha256:"), "{}", out);
    for cmd in ["run", "build", "test"] {
        assert!(!w.ksn(&[cmd], "a").status.success(), "ksn {} must fail", cmd);
    }
    trust(&w, "{ native = {} }");
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9024") && out.contains("awaiting approval") && out.contains("(`native = {}`)"), "{}", out);
    trust(&w, "{ unsafe = {} }");
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9024") && out.contains("has no `native` approval"), "{}", out);
    approve(&w);
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    w.put("dep/src/dep.ksn", "fn dep.one() -> u32 uses [] panics never pub\n    2u32\nend dep.one\n");
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    w.put("dep/kasane.toml", &dep_native("dynamic = [\"m\", \"pthread\"]").replace("0.1.0", "0.2.0"));
    let (out, rc) = w.check("a");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9063") && out.contains("its native surface"), "{}", out);
    approve(&w);
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
}

/// T5 (攻撃の見本 2b): unsafe ブロックも extern も持たず `[native]` だけを自分で認めた path の依存は、根の `[trusted]` が
/// 無ければ check・run・build が E9024 で止まる。
#[test]
fn t5_self_native_dependency_needs_root_trust() {
    let w = Work::new("self_native");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/unsound/self_native"), &w.dir);
    let (out, rc) = w.check("app");
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9024") && out.contains("not in the root kasane.toml [trusted]"), "{}", out);
    for cmd in ["run", "build"] {
        assert!(!w.ksn(&[cmd], "app").status.success(), "ksn {} must fail", cmd);
    }
}

/// `ksn check --json` の全権の印の行 (M1。無ければ Null) と終了コード。
fn full_power(w: &Work, rel: &str) -> (serde_json::Value, i32) {
    w.relock(rel);
    let o = w.ksn(&["check", "--json"], rel);
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let v = out.lines().find(|l| l.starts_with("{\"full_power\"")).map_or(serde_json::Value::Null, |l| serde_json::from_str(l).unwrap());
    (v, o.status.code().unwrap_or(-1))
}

/// M1: std だけを使うパッケージには全権の印が付かない (要約の行も出ない)。`[native]` だけを持つ依存には付き
/// (起動時に C のコードが走りうる)、それに依存する根は「全権の依存を経由」になる。印は check の合否を変えない。
#[test]
fn m1_native_only_dependency_is_full_power_and_std_only_is_not() {
    let w = Work::new("m1_native");
    two(&w, "fn a.main() -> () uses [] panics never\n    core.mem.drop(dep.one())\nend a.main\n", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    let (v, rc) = full_power(&w, "a");
    assert_eq!(rc, 0);
    assert!(v.is_null(), "{}", v);
    assert!(!w.check("a").0.contains("full power"));
    w.put("dep/kasane.toml", &dep_native("dynamic = [\"m\"]"));
    approve(&w);
    let (v, rc) = full_power(&w, "a");
    assert_eq!(rc, 0, "{}", w.check("a").0);
    assert_eq!(v["full_power"], serde_json::json!([{"name": "dep", "why": ["native"]}]), "{}", v);
    assert_eq!(v["via_full_power"], serde_json::json!([{"name": "a", "via": ["dep"]}]), "{}", v);
    let out = w.check("a").0;
    assert!(out.contains("note: full power") && out.contains("dep [native]") && out.contains("via full power: a via dep"), "{}", out);
}

/// M1: extern を持つ依存は、根の `[trusted]` の承認が効いてから全権の印が付く (効いていない許可には付けない)。
#[test]
fn m1_extern_dependency_is_full_power_once_its_approval_takes_effect() {
    let w = Work::new("m1_extern");
    self_unsafe(&w);
    let (v, rc) = full_power(&w, "a");
    assert_ne!(rc, 0);
    assert!(v.is_null(), "{}", v);
    // link だけの承認は効かない (unsafe が前提、t4_link_alone_does_not_grant_unsafe) ので印も付けない。
    let l = hash_of(&w.check("a").0, "link");
    trust(&w, &format!("{{ link = {{ hash = \"{}\" }} }}", l));
    let (v, rc) = full_power(&w, "a");
    assert_ne!(rc, 0);
    assert!(v.is_null(), "{}", v);
    approve(&w);
    let (v, rc) = full_power(&w, "a");
    assert_eq!(rc, 0);
    assert_eq!(v["full_power"], serde_json::json!([{"name": "dep", "why": ["unsafe", "link"]}]), "{}", v);
    assert_eq!(v["via_full_power"], serde_json::json!([{"name": "a", "via": ["dep"]}]), "{}", v);
}

/// M1 (攻撃の見本 6b): extern を持たず core.ptr だけで取っ手を偽造する依存にも、承認が効けば印が付く (理由は unsafe だけ)。
#[test]
fn m1_core_ptr_only_dependency_is_full_power() {
    let w = Work::new("m1_ptr");
    two(&w, "fn a.main() -> () uses [io.handle] panics never\n    dep.raw.forge()\nend a.main\n", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    w.put("dep/kasane.toml", DEP_UNSAFE_TOML);
    w.put("dep/src/dep/raw.ksn", "fn dep.raw.forge() -> () uses [io.handle] panics never pub
    let mut descriptor = 3i32
    let mut out = unsafe \"forge\" \"Stdout on fd 3\" {
        let p = core.ptr.cast::<i32, std.io.Stdout>(core.ptr.from_mut(&mut descriptor))
        core.ptr.read(core.ptr.as_const(p))
    }
    let bytes = [102u8, 111u8, 114u8, 103u8, 101u8, 100u8, 10u8]
    core.mem.drop(out.write(&bytes))
end dep.raw.forge
");
    approve(&w);
    let (v, rc) = full_power(&w, "a");
    assert_eq!(rc, 0, "{}", w.check("a").0);
    assert_eq!(v["full_power"], serde_json::json!([{"name": "dep", "why": ["unsafe"]}]), "{}", v);
}

/// M1: 経由は依存のグラフを推移的にたどる (a → mid → dep の native)。根の `[unsafe] modules` は根自身の印になる。
/// `ksn unsafe --json` にも各パッケージの印と経由が出る。
#[test]
fn m1_via_full_power_is_transitive() {
    let w = Work::new("m1_via");
    w.put("a/kasane.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[unsafe]\nmodules = [\"a\"]\n\n[dependencies]\nmid = { path = \"../mid\" }\n");
    w.put("a/kasane.lock", "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n\n[[package]]\nname = \"mid\"\nsource = \"path+../mid\"\ndeps = [\"dep\"]\n");
    w.put("a/src/a.ksn", "fn a.main() -> () uses [] panics never\n    core.mem.drop(mid.two())\nend a.main\n");
    w.put("mid/kasane.toml", "[package]\nname = \"mid\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\ndep = { path = \"../dep\" }\n");
    w.put("mid/kasane.lock", "version = 1\n");
    w.put("mid/src/mid.ksn", "fn mid.two() -> u32 uses [] panics never pub\n    dep.one()\nend mid.two\n");
    w.put("dep/kasane.toml", &dep_native("dynamic = [\"m\"]"));
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep.ksn", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    // 推移的な依存 dep の native も根 a の [trusted] が承認する (mid の [trusted] は効かない)。
    let h = hash_of(&w.check("a").0, "native");
    let a = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    w.put("a/kasane.toml", &a.replacen("\n[dependencies]", &format!("\n[trusted]\ndep = {{ native = {{ hash = \"{}\" }} }}\n\n[dependencies]", h), 1));
    let (v, rc) = full_power(&w, "a");
    assert_eq!(rc, 0, "{}", w.check("a").0);
    assert_eq!(v["full_power"], serde_json::json!([{"name": "a", "why": ["unsafe"]}, {"name": "dep", "why": ["native"]}]), "{}", v);
    assert_eq!(v["via_full_power"], serde_json::json!([{"name": "a", "via": ["dep"]}, {"name": "mid", "via": ["dep"]}]), "{}", v);
    let o = w.ksn(&["unsafe", "--json"], "a");
    let r: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let pk = r["packages"].as_array().unwrap();
    let names: Vec<(&str, &serde_json::Value, &serde_json::Value)> = pk.iter().map(|p| (p["name"].as_str().unwrap(), &p["full_power"], &p["via_full_power"])).collect();
    assert_eq!(names, [("a", &serde_json::json!(["unsafe"]), &serde_json::json!(["dep"])), ("dep", &serde_json::json!(["native"]), &serde_json::json!([])), ("mid", &serde_json::json!([]), &serde_json::json!(["dep"]))]);
    let o = w.ksn(&["unsafe"], "a");
    assert!(String::from_utf8_lossy(&o.stdout).contains("full power: yes (native)"));
}

/// EF11: 関数単位の全権の印。全権の依存 (dep の native) を推移的に呼ぶ関数に「経由」、process.spawn に届く関数に
/// 「全権 (process.spawn)」、インスタンスの無い総称の pub の関数は TAST で数えて「宣言 (検算なし)」。check は note: の行で出し (段 2a の EF4 で既定にした)、
/// `ksn lock --diff` には依存の公開の関数の印を出す (門とトークンには入れない)。
#[test]
fn ef11_function_marks_follow_calls_to_full_power_and_process_spawn() {
    let w = Work::new("ef11");
    w.put("a/kasane.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[allow]\nmid = [\"process.spawn\"]\n\n[scope]\n\"process.spawn\" = [\"true\"]\n\n[dependencies]\nmid = { path = \"../mid\" }\n");
    w.put("a/kasane.lock", "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n\n[[package]]\nname = \"mid\"\nsource = \"path+../mid\"\ndeps = [\"dep\"]\n");
    w.put("a/src/a.ksn", "fn a.main() -> () uses [alloc, process.spawn] panics never\n    core.mem.drop(mid.two())\n    core.mem.drop(mid.run(\"true\"))\nend a.main\n\nfn a.idle() -> u32 uses [] panics never\n    mid.three()\nend a.idle\n");
    w.put("mid/kasane.toml", "[package]\nname = \"mid\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\ndep = { path = \"../dep\" }\n");
    w.put("mid/kasane.lock", "version = 1\n");
    w.put(
        "mid/src/mid.ksn",
        "fn mid.two() -> u32 uses [] panics never pub\n    dep.one()\nend mid.two\n\nfn mid.three() -> u32 uses [] panics never pub\n    3u32\nend mid.three\n\nfn mid.gen[T](value: T) -> u32 uses [] panics never pub\n    core.mem.drop(value)\n    dep.one()\nend mid.gen\n\nfn mid.run(program: &str) -> i32 uses [alloc, process.spawn] panics never pub\n    let command = std.process.Command.new(program)\n    match command.spawn() {\n        Ok(child) => match child.wait() {\n            Ok(status) => status.code\n            Err(_) => -1i32\n        }\n        Err(_) => -1i32\n    }\nend mid.run\n",
    );
    w.put("dep/kasane.toml", &dep_native("dynamic = [\"m\"]"));
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep.ksn", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    for p in ["a", "mid"] {
        assert!(w.ksn(&["fmt"], p).status.success());
    }
    let h = hash_of(&w.check("a").0, "native");
    let a = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    w.put("a/kasane.toml", &a.replacen("\n[allow]", &format!("\n[trusted]\ndep = {{ native = {{ hash = \"{}\" }} }}\n\n[allow]", h), 1));
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    // 段 2a の EF4 で関数単位の印の note を既定にした (前は影でだけ)。
    assert!(out.contains("via full power: a via dep") && out.contains("note: full power through process.spawn (it can start any program): a.main
"), "{}", out);
    let shadow = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_ksn")).args(args).current_dir(w.dir.join("a")).env("KSN_CACHE_DIR", w.dir.join("cache")).output().unwrap();
        String::from_utf8_lossy(&o.stdout).to_string()
    };
    let out = shadow(&["check"]);
    assert!(out.contains("note: full power through process.spawn (it can start any program): a.main\n"), "{}", out);
    assert!(out.contains("(their effects are declared, not verified): a.main via dep\n"), "{}", out);
    assert!(!out.contains("a.idle") && !out.contains("mid."), "根の関数だけを出す: {}", out);
    let line = shadow(&["check", "--json"]).lines().find(|l| l.starts_with("{\"fn_full_power\"")).map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()).unwrap();
    assert_eq!(line["fn_full_power"], serde_json::json!([{"fqn": "a.main", "package": "a", "spawn": true, "via": ["dep"], "declared": false, "undetermined": false}]), "{}", line);
    // lock --diff は依存の公開の関数の印を出す (既定で。影は要らない)。
    let o = w.ksn(&["lock", "--diff"], "a");
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(out.contains("note: dependency functions: full power through process.spawn (it can start any program): mid.run\n"), "{}", out);
    assert!(out.contains("not verified): mid.gen via dep (declared, not verified); mid.two via dep\n"), "{}", out);
    assert!(!out.contains("mid.three") && !out.contains("dep.one"), "{}", out);
}

const EF11_ONE: &str = "fn a.apply[F: core.ops.Fn<(), i32, E, P>, E: uses, P: panics](f: F) -> i32 uses [E] panics P\n    f()\nend a.apply

fn a.apply2(f: fn() -> i32 uses [alloc, process.spawn] panics never) -> i32 uses [alloc, process.spawn] panics never\n    f()\nend a.apply2

fn a.gen[T](value: T) -> i32 uses [alloc, process.spawn] panics never pub\n    core.mem.drop(value)\n    a.apply2(a.run_true)\nend a.gen

fn a.loud() -> i32 uses [alloc, process.spawn] panics never\n    a.apply(fn() -> i32 capture [] {\n        a.run(\"true\")\n    })\nend a.loud

fn a.main() -> () uses [alloc, process.spawn, state, thread] panics never\n    core.mem.drop(a.loud())\n    core.mem.drop(a.quiet())\n    a.start()\n    a.waiter()\nend a.main

fn a.quiet() -> i32 uses [] panics never\n    a.apply(fn() -> i32 capture [] {\n        3i32\n    })\nend a.quiet

fn a.run(program: &str) -> i32 uses [alloc, process.spawn] panics never\n    let command = std.process.Command.new(program)\n    match command.spawn() {\n        Ok(child) => match child.wait() {\n            Ok(status) => status.code\n            Err(_) => -1i32\n        }\n        Err(_) => -1i32\n    }\nend a.run

fn a.run_true() -> i32 uses [alloc, process.spawn] panics never\n    a.run(\"true\")\nend a.run_true

fn a.start() -> () uses [alloc, process.spawn, state, thread] panics never\n    let h = std.thread.spawn(\n        std.alloc.SYSTEM,\n        fn() -> i32 capture [] {\n            a.run(\"true\")\n        },\n    )\n    match h {\n        Ok(j) => core.mem.drop(j.join())\n        Err(failed) => {\n            let std.thread.SpawnError {\n                code: _code\n                closure: task\n            } = failed\n            core.mem.drop(task())\n        }\n    }\nend a.start

fn a.waiter() -> () uses [alloc, state, thread] panics never\n    let h = std.thread.spawn(\n        std.alloc.SYSTEM,\n        fn() -> i32 capture [] {\n            3i32\n        },\n    )\n    match h {\n        Ok(j) => core.mem.drop(j.join())\n        Err(failed) => {\n            let std.thread.SpawnError {\n                code: _code\n                closure: task\n            } = failed\n            core.mem.drop(task())\n        }\n    }\nend a.waiter
";

/// EF11 (レビューの直し): 節点は単相インスタンスの鍵のまま推移させるので、無害な閉包で総称の関数を呼ぶ a.quiet に印は付かない。
/// スレッドの閉包は spawn した関数から辺を張る (実行器がすべての入口を呼ぶ辺は数えない) ので、spawn する a.start に印が付き、
/// 無害な閉包を spawn して join する a.waiter には付かない。インスタンスの無い総称の a.gen は、関数の項目を値として渡す
/// (`a.apply2(a.run_true)`) 辺を TAST で数えて「宣言」の印が付く。
#[test]
fn ef11_function_marks_keep_instances_apart_and_follow_thread_spawns() {
    let w = Work::new("ef11_one");
    w.put("a/kasane.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[dependencies]\n");
    w.put("a/kasane.lock", "version = 1\n");
    w.put("a/src/a.ksn", EF11_ONE);
    assert!(w.ksn(&["fmt"], "a").status.success());
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    let o = Command::new(env!("CARGO_BIN_EXE_ksn")).args(["check"]).current_dir(w.dir.join("a")).env("KSN_CACHE_DIR", w.dir.join("cache")).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(out.contains("note: full power through process.spawn (it can start any program): a.apply, a.gen (declared, not verified), a.loud, a.main, a.run, a.run_true, a.start\n"), "{}", out);
}

/// L5: 関数単位の全権の印の門。lock の `full_power` の `fns` に無い依存の公開の関数が新しく全権の依存を呼ぶようになると、
/// check は E9060 で止め、`ksn lock --diff` のトークンでしか承認できない (名前だけは拒む)。
#[test]
fn l5_a_public_function_newly_reaching_full_power_is_gated() {
    let w = Work::new("l5_fnpower");
    w.put("a/kasane.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[dependencies]\nmid = { path = \"../mid\" }\n");
    w.put("a/kasane.lock", "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n\n[[package]]\nname = \"mid\"\nsource = \"path+../mid\"\ndeps = [\"dep\"]\n");
    w.put("a/src/a.ksn", "fn a.main() -> () uses [] panics never\n    core.mem.drop(mid.two())\n    core.mem.drop(mid.three())\nend a.main\n");
    w.put("mid/kasane.toml", "[package]\nname = \"mid\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\ndep = { path = \"../dep\" }\n");
    w.put("mid/kasane.lock", "version = 1\n");
    let mid = "fn mid.two() -> u32 uses [] panics never pub\n    dep.one()\nend mid.two\n\nfn mid.three() -> u32 uses [] panics never pub\n    3u32\nend mid.three\n";
    w.put("mid/src/mid.ksn", mid);
    w.put("dep/kasane.toml", &dep_native("dynamic = [\"m\"]"));
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep.ksn", "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n");
    for p in ["a", "mid", "dep"] {
        assert!(w.ksn(&["fmt"], p).status.success());
    }
    let h = hash_of(&w.check("a").0, "native");
    let a = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    w.put("a/kasane.toml", &a.replacen("\n[dependencies]", &format!("\n[trusted]\ndep = {{ native = {{ hash = \"{}\" }} }}\n\n[dependencies]", h), 1));
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "{}", out);
    let lock = fs::read_to_string(w.dir.join("a/kasane.lock")).unwrap();
    assert!(lock.contains("full_power = { fns = [\"mid.two\"], why = [] }"), "{}", lock);
    // mid.three も dep を呼ぶようになった (公開の署名は同じ)。update が hash を進めても check が止める。
    w.put("mid/src/mid.ksn", &mid.replace("pub\n    3u32", "pub\n    dep.one()"));
    assert!(w.ksn(&["fmt"], "mid").status.success());
    assert_eq!(w.ksn(&["update"], "a").status.code(), Some(0));
    let o = w.ksn(&["check"], "a");
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(1), "{}", out);
    assert!(out.contains("E9060") && out.contains("public functions newly reach full power: mid.three"), "{}", out);
    let d = String::from_utf8_lossy(&w.ksn(&["lock", "--diff"], "a").stdout).to_string();
    assert!(d.contains("newly reach full power: mid.three") && d.contains("this token is required"), "{}", d);
    assert_eq!(w.ksn(&["lock", "--accept", "mid"], "a").status.code(), Some(2));
    let (out, rc) = w.check("a");
    assert_eq!(rc, 0, "after the token: {}", out);
}
