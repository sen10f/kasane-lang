//! G3 (信頼の変換 段 1a): 枠 (人が置く全体の許可、`/etc/ksn/policy.toml`) による承認。
//! 枠の場所の差し替え `KSN_TEST_POLICY` は隠しの切り替えで、配布ビルドでは効かない:
//! `cargo test --release --features test-hooks --test trust_policy` で回す。差し替えの下では持ち主を今の利用者とし、
//! 確かめる親をファイルの親だけにする (root の持ち物の確かめは policy.rs の単体試験)。
#![cfg(all(feature = "test-hooks", target_os = "linux"))]

#[path = "common/scratch.rs"]
mod scratch;
#[path = "common/lock_token.rs"]
mod lock_token;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Work {
    dir: PathBuf,
}
impl Work {
    fn new(name: &str) -> Work {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ksn_policy_{}_{}_{}", std::process::id(), name, n));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Work { dir }
    }
    fn put(&self, rel: &str, text: &str) {
        let p = self.dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn policy(&self) -> PathBuf {
        self.dir.join("etc_ksn/policy.toml")
    }
    /// 枠を置く (ファイル 0644、親 0755)。
    fn set_policy(&self, text: &str) {
        self.put("etc_ksn/policy.toml", text);
        fs::set_permissions(self.policy(), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(self.dir.join("etc_ksn"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn ksn(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ksn"))
            .args(args)
            .current_dir(self.dir.join("a"))
            .env("KSN_CACHE_DIR", self.dir.join("cache"))
            .env("KSN_TEST_POLICY", self.policy())
            .output()
            .expect("spawn ksn")
    }
    fn out(&self, args: &[&str]) -> (String, i32) {
        let o = self.ksn(args);
        (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
    }
    /// path 依存の lock を記録し直す (sec_deps.rs と同じ。トークンの承認が書く `[trusted]` は戻し、人の書いたものだけを見る)。
    fn relock(&self) {
        let _ = self.ksn(&["update"]);
        let d = self.ksn(&["lock", "--diff"]);
        let ts = lock_token::tokens(&String::from_utf8_lossy(&d.stdout));
        if !ts.is_empty() {
            let mut args = vec!["lock", "--accept"];
            args.extend(ts.iter().map(String::as_str));
            let toml = self.dir.join("a/kasane.toml");
            let keep = fs::read_to_string(&toml).unwrap();
            let _ = self.ksn(&args);
            fs::write(&toml, keep).unwrap();
        }
    }
    fn check(&self) -> (String, i32) {
        self.relock();
        self.out(&["check"])
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        scratch::remove(&self.dir);
    }
}

const ROOT_TOML: &str = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"a.main\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n";
const MAIN: &str = "fn a.main() -> () uses [io.console] panics never\n    core.mem.drop(dep.raw.pid())\n    core.mem.drop(std.io.print_line(\"hi\"))\nend a.main\n";
const DEP_TOML: &str = "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nmodules = [\"dep.raw\"]\n\n[dependencies]\n";
const DEP_RAW: &str = "extern dep.raw.getpid() -> i32 link \"c:getpid\"\n\nfn dep.raw.pid() -> i32 uses [] panics never pub\n    unsafe \"pid\" \"call libc\" {\n        dep.raw.getpid()\n    }\nend dep.raw.pid\n";

/// 根 `a` と、自分の `[unsafe] modules` で extern を呼ぶ依存 `dep` (全権の面 unsafe・link を持つ)。根に `[trusted]` は無い。
fn setup(name: &str) -> Work {
    let w = Work::new(name);
    w.put("a/kasane.toml", ROOT_TOML);
    w.put("a/kasane.lock", "version = 2\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n");
    w.put("a/src/a.ksnl", MAIN);
    w.put("dep/kasane.toml", DEP_TOML);
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep/raw.ksnl", DEP_RAW);
    w
}

/// 診断が示す `[trusted]` の行 `dep = { link = …, unsafe = … }`。
fn trust_line(out: &str) -> String {
    let at = out.find("`dep = {").unwrap_or_else(|| panic!("no line:\n{}", out)) + 1;
    let end = at + out[at..].find("}`").unwrap() + 1;
    out[at..end].to_string()
}

fn policy(effects: &str, line: &str) -> String {
    format!("effects = [{}]\n\n[trusted]\n{}\n", effects, line)
}

fn has(out: &str, code: &str) -> bool {
    out.contains(&format!(": {}:", code))
}

/// 枠の中の新しいパッケージ (根の `[trusted]` も人の承認も無い) は通り、check と `ksn lock --diff` が枠による承認と枠の hash を示す。
/// 枠の効果の上限は下の効果を含む (`io` は `io.console` を覆う)。
#[test]
fn g3_new_package_inside_the_policy_is_approved() {
    let w = setup("inside");
    let (out, rc) = w.check();
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001"), "{}", out);
    w.set_policy(&policy("\"io\"", &trust_line(&out)));
    let (out, rc) = w.check();
    assert_eq!(rc, 0, "{}", out);
    assert!(out.contains("note: approved by: dep (policy sha256:"), "{}", out);
    assert!(out.contains("note: full power") && out.contains("dep [unsafe, link]"), "{}", out);
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("dep (policy sha256:"), "{}", out);
}

/// 枠の外の効果と全権の依存の面で止まり (E5001)、はみ出した所だけを示す。
#[test]
fn g3_outside_the_policy_stops_and_names_only_the_overflow() {
    let w = setup("outside");
    let line = trust_line(&w.check().0);
    w.set_policy(&policy("\"alloc\"", &line));
    let (out, rc) = w.check();
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E5001") && out.contains("outside the policy: effect `io.console` of the root (`a.main`)."), "{}", out);
    assert!(!out.contains("surface sha256"), "{}", out);
    // link の面を枠に載せないと、link の面だけがはみ出す。
    let unsafe_only = format!("dep = {{ unsafe{}", &line[line.find(", unsafe").unwrap() + ", unsafe".len()..]);
    w.set_policy(&policy("\"io\"", &unsafe_only));
    let (out, rc) = w.check();
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("outside the policy: the link surface sha256:") && !out.contains("the unsafe surface sha256"), "{}", out);
    assert!(!out.contains("effect `"), "{}", out);
}

/// root (試験では今の利用者) 以外が書ける枠は無視され、警告を 1 行出す (fail-closed)。
#[test]
fn g3_writable_policy_is_ignored() {
    let w = setup("writable");
    let line = trust_line(&w.check().0);
    w.set_policy(&policy("\"io\"", &line));
    fs::set_permissions(w.policy(), fs::Permissions::from_mode(0o664)).unwrap();
    let (out, rc) = w.check();
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("is ignored: ") && out.contains("writable by its group or others") && has(&out, "E5001"), "{}", out);
    w.set_policy(&policy("\"io\"", &line));
    fs::set_permissions(w.dir.join("etc_ksn"), fs::Permissions::from_mode(0o777)).unwrap();
    let (out, rc) = w.check();
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("is ignored: ") && has(&out, "E5001"), "{}", out);
}

/// 人が承認済みの状態からの広がりは、枠の中でも門で止まる: 根の `[trusted]` の面の変化は E9063、lock の記録からの効果の広がりは E9060。
#[test]
fn g3_widening_from_a_person_approval_is_gated_even_inside_the_policy() {
    let w = setup("gate");
    let line = trust_line(&w.check().0);
    w.put("a/kasane.toml", &ROOT_TOML.replacen("\n[dependencies]", &format!("\n[trusted]\n{}\n\n[dependencies]", line), 1));
    let (out, rc) = w.check();
    assert_eq!(rc, 0, "{}", out);
    // 面を変える。枠は新しい面の hash を載せても、人の承認 (失効) には効かない。
    w.put("dep/src/dep/raw.ksnl", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let (out, _) = w.check();
    assert!(has(&out, "E9063"), "{}", out);
    let new_line = trust_line(&out);
    w.set_policy(&policy("\"io\"", &new_line));
    let (out, rc) = w.check();
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9063"), "{}", out);
    // lock の記録 (人の承認) からの効果の広がりは、枠の効果の上限の中でも E9060。
    let w = setup("gate_lock");
    let line = trust_line(&w.check().0);
    w.set_policy(&policy("\"io\"", &line));
    assert_eq!(w.check().1, 0);
    w.put("dep/src/dep.ksnl", "fn dep.say() -> () uses [io.console] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\nend dep.say\n");
    let _ = w.ksn(&["update"]);
    // 関数の追加 (E9061) は名前で承認でき、lock の記録 (人の承認) になる。
    let o = w.ksn(&["lock", "--accept", "dep"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    w.put("dep/src/dep.ksnl", "fn dep.say() -> () uses [io.console, io.fs] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\nend dep.say\n");
    let _ = w.ksn(&["update"]);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9060") && out.contains("io.fs"), "{}", out);
}
