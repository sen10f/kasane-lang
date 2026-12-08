//! G3 (信頼の変換 段 1a): 枠 (人が置く全体の許可、`/etc/ksn/policy.toml`) による承認。
//! G4: 枠の `approvals = "root"` で有効になる root の持ち物の承認の記録 (`/etc/ksn/approvals/`、`sudo ksn approve`)。
//! 置き場の差し替え `KSN_TEST_APPROVALS` も隠しの切り替えで、持ち主と `ksn approve` に要る実効 uid を今の利用者にする。
//! 枠の場所の差し替え `KSN_TEST_POLICY` は隠しの切り替えで、配布ビルドでは効かない:
//! `cargo test --release --features test-hooks --test trust_policy` で回す。差し替えの下では持ち主を今の利用者とし、
//! 確かめる親をファイルの親だけにする (root の持ち物の確かめは policy.rs の単体試験)。
#![cfg(all(feature = "test-hooks", target_os = "linux"))]

#[path = "common/first.rs"]
mod first;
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
    fn approvals(&self) -> PathBuf {
        self.dir.join("etc_ksn/approvals")
    }
    /// 承認の記録のファイル (置き場に 1 つだけ)。
    fn record(&self) -> PathBuf {
        fs::read_dir(self.approvals()).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|x| x == "toml")).expect("no approval record")
    }
    fn ksn(&self, args: &[&str]) -> Output {
        self.ksn_env(args, &[])
    }
    /// 色の切り替え (`NO_COLOR`・`CLICOLOR_FORCE`) は外から継がず、`envs` で渡したものだけにする。
    fn ksn_env(&self, args: &[&str], envs: &[(&str, &str)]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ksn"))
            .args(args)
            .current_dir(self.dir.join("a"))
            .env("KSN_CACHE_DIR", self.dir.join("cache"))
            .env("KSN_TEST_POLICY", self.policy())
            .env("KSN_TEST_APPROVALS", self.approvals())
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .envs(envs.iter().copied())
            .output()
            .expect("spawn ksn")
    }
    fn out(&self, args: &[&str]) -> (String, i32) {
        let o = self.ksn(args);
        (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
    }
    /// path 依存の lock を記録し直す (sec_deps.rs と同じ。トークンの承認が書く `[trusted]` は戻し、人の書いたものだけを見る)。
    fn relock(&self) {
        let _ = first::update(&|a: &[&str]| self.ksn(a));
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
const MAIN: &str = "fn a.main() -> () uses [io.console.out] panics never\n    core.mem.drop(dep.raw.pid())\n    core.mem.drop(std.io.print_line(\"hi\"))\nend a.main\n";
const DEP_TOML: &str = "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nmodules = [\"dep.raw\"]\n\n[dependencies]\n";
const DEP_RAW: &str = "extern dep.raw.getpid() -> i32 uses [] panics never link \"c:getpid\"\n\nfn dep.raw.pid() -> i32 uses [] panics never pub\n    unsafe \"pid\" \"call libc\" {\n        dep.raw.getpid()\n    }\nend dep.raw.pid\n";

/// 根 `a` と、自分の `[unsafe] modules` で extern を呼ぶ依存 `dep` (全権の面 unsafe・link を持つ)。根に `[trusted]` は無い。
fn setup(name: &str) -> Work {
    let w = Work::new(name);
    w.put("a/kasane.toml", ROOT_TOML);
    w.put("a/kasane.lock", "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n");
    w.put("a/src/a.ksn", MAIN);
    w.put("dep/kasane.toml", DEP_TOML);
    w.put("dep/kasane.lock", "version = 1\n");
    w.put("dep/src/dep/raw.ksn", DEP_RAW);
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
    assert!(has(&out, "E5001") && out.contains("outside the policy: effect `io.console.out` of the root (`a.main`)."), "{}", out);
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
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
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
    w.put("dep/src/dep.ksn", "fn dep.say() -> () uses [io.console.out] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\nend dep.say\n");
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    // 関数の追加 (E9061) は名前で承認でき、lock の記録 (人の承認) になる。
    let o = w.ksn(&["lock", "--accept", "dep"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    w.put("dep/src/dep.ksn", "fn dep.say() -> () uses [io.console.out, io.fs.read] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\nend dep.say\n");
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9060") && out.contains("io.fs"), "{}", out);
}

const G4_ON: &str = "approvals = \"root\"
effects = []
";

/// 根の `[trusted]` で dep を人が承認した状態 (G4 は無効) を作る。
fn approved(name: &str) -> Work {
    let w = setup(name);
    let line = trust_line(&w.check().0);
    w.put("a/kasane.toml", &ROOT_TOML.replacen("
[dependencies]", &format!("
[trusted]
{}

[dependencies]", line), 1));
    let (out, rc) = w.check();
    assert_eq!(rc, 0, "{}", out);
    w
}

/// G4 が有効なとき: 記録が無ければ人の承認も E9064 で止まり、`approve --baseline` で通る。門に掛かる承認は `ksn lock --accept`
/// では拒まれ (何も書かない)、root (試験では今の利用者) の `ksn approve 依存@トークン` で通る。root でなければ approve は拒む。
/// 無効なときは今どおりで、check の要約が人の承認は偽れることを示す。
#[test]
fn g4_gated_approval_needs_root_approve() {
    let w = approved("g4_root");
    let (out, _) = w.out(&["check"]);
    assert!(out.contains("G4 is off"), "{}", out);
    w.set_policy(G4_ON);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9064") && out.contains("sudo ksn approve --baseline") && !out.contains("G4 is off"), "{}", out);
    let (out, rc) = w.out(&["approve", "--baseline"]);
    assert_eq!(rc, 0, "{}", out);
    assert!(out.contains("approved (baseline): dep"), "{}", out);
    let (out, rc) = w.out(&["check"]);
    assert_eq!(rc, 0, "{}", out);
    // 面を変える (E9063)。トークンは `sudo ksn approve` で案内する。
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    let at = out.find("`sudo ksn approve dep@").unwrap_or_else(|| panic!("{}", out)) + "`sudo ksn approve ".len();
    let tok = out[at..at + "dep@".len() + 8].to_string();
    let toml = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    let (out, rc) = w.out(&["lock", "--accept", &tok]);
    assert_eq!(rc, 2, "{}", out);
    assert!(out.contains("G4 is on") && out.contains(&format!("sudo ksn approve {}", tok)), "{}", out);
    assert_eq!(fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap(), toml);
    // 実効 uid が root でなければ拒む (置き場の差し替えが無い製品の形)。
    let o = Command::new(env!("CARGO_BIN_EXE_ksn")).args(["approve", &tok]).current_dir(w.dir.join("a")).env("KSN_TEST_POLICY", w.policy()).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("must run as root"));
    let (out, rc) = w.out(&["approve", &tok]);
    assert_eq!(rc, 0, "{}", out);
    assert_ne!(fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap(), toml);
    let (out, rc) = w.out(&["check"]);
    assert_eq!(rc, 0, "{}", out);
}

/// AI の手で書いた広がり (G4 が無効な間の `ksn lock --accept` での lock と `[trusted]` の書き換え) は、有効にすると E9064 で止まる。
/// 書ける記録は無視され、警告を 1 行出す。
#[test]
fn g4_widening_written_by_hand_is_stopped_and_writable_record_is_ignored() {
    let w = approved("g4_hand");
    // L3: 依存の要承認の葉は根の [allow] の行の分だけ (広げる葉は範囲の無い env.args にする)。
    let toml = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    w.put("a/kasane.toml", &toml.replacen("\n[dependencies]", "\n[allow]\ndep = [\"env.args\", \"io.console.out\"]\n\n[dependencies]", 1));
    w.put("dep/src/dep.ksn", "fn dep.say() -> () uses [io.console.out] panics never pub
    core.mem.drop(std.io.print_line(\"x\"))
end dep.say
");
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    assert_eq!(w.ksn(&["lock", "--accept", "dep"]).status.code(), Some(0));
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    assert_eq!(w.out(&["check"]).1, 0);
    // G4 を外した間に、効果の広がりと面の変化をトークンで承認する (AI も打てる。本体より広い uses の E4025 はここでは見ない)。
    w.set_policy("effects = []
");
    w.put("dep/src/dep.ksn", "fn dep.say() -> () uses [env.args, io.console.out] panics never pub
    core.mem.drop(std.io.print_line(\"x\"))
end dep.say
");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let d = w.ksn(&["lock", "--diff"]);
    let tok = lock_token::token(&String::from_utf8_lossy(&d.stdout), "dep").unwrap();
    assert_eq!(w.ksn(&["lock", "--accept", &tok]).status.code(), Some(0));
    let (out, _) = w.out(&["check"]);
    assert!(!has(&out, "E9060") && !has(&out, "E9063") && !has(&out, "E9064"), "{}", out);
    w.set_policy(G4_ON);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9064") && out.contains("effects widened") && out.contains("in the root [trusted] is not in the record"), "{}", out);
    // 書ける記録は無いものとして扱う。
    let w = approved("g4_writable");
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    assert_eq!(w.out(&["check"]).1, 0);
    fs::set_permissions(w.record(), fs::Permissions::from_mode(0o666)).unwrap();
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(out.contains("approval record") && out.contains("is ignored: ") && has(&out, "E9064"), "{}", out);
}

/// G4 が有効なとき、記録の無い依存は枠が覆わなければ E9064 で止まる (手順書 G4 の「基準」)。基準の後に足した依存は
/// `sudo ksn approve` で記録するまで通らず、記録した後の広がりを AI の手で lock に書いても止まる (記録に無い依存の lock は
/// AI が書けるので、比べる元にならない)。
#[test]
fn g4_dependency_added_after_the_baseline_needs_a_record() {
    let w = approved("g4_added");
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    assert_eq!(w.out(&["check"]).1, 0);
    let say = |uses: &str| format!("fn dep2.say() -> () uses [{}] panics never pub\n    core.mem.drop(std.io.print_line(\"x\"))\nend dep2.say\n", uses);
    w.put("dep2/kasane.toml", "[package]\nname = \"dep2\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n");
    w.put("dep2/kasane.lock", "version = 1\n");
    w.put("dep2/src/dep2.ksn", &say("io.console.out"));
    let toml = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    let toml = toml.replacen("\n[dependencies]", "\n[allow]\ndep2 = [\"env.args\", \"io.console.out\"]\n\n[dependencies]", 1);
    w.put("a/kasane.toml", &toml.replace("dep = { path = \"../dep\" }", "dep = { path = \"../dep\" }\ndep2 = { path = \"../dep2\" }"));
    // G4 の下では初めての依存も `sudo ksn approve` のトークンで記録する (update は記録しない)。
    let _ = w.ksn(&["update"]);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9064") && out.contains("dep2: the dependency is not in the approval record"), "{}", out);
    let (out, _) = w.out(&["lock", "--diff"]);
    let at = out.find("`sudo ksn approve dep2@").unwrap_or_else(|| panic!("{}", out)) + "`sudo ksn approve ".len();
    let tok = out[at..at + "dep2@".len() + 8].to_string();
    assert_eq!(w.out(&["lock", "--accept", "dep2"]).1, 2);
    let (out, rc) = w.out(&["approve", &tok]);
    assert_eq!(rc, 0, "{}", out);
    let (out, rc) = w.out(&["check"]);
    assert_eq!(rc, 0, "{}", out);
    // G4 を外した間に広がりをトークンで lock に書く (AI も打てる)。有効に戻すと記録からの広がりとして止まる。
    w.set_policy("effects = []\n");
    w.put("dep2/src/dep2.ksn", &say("env.args, io.console.out"));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let d = w.ksn(&["lock", "--diff"]);
    let tok = lock_token::token(&String::from_utf8_lossy(&d.stdout), "dep2").unwrap();
    assert_eq!(w.ksn(&["lock", "--accept", &tok]).status.code(), Some(0));
    w.set_policy(G4_ON);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9064") && out.contains("effects widened"), "{}", out);
}

/// `sudo ksn approve` は root で走るので、git もネットワークも使わない (依存は vendor とキャッシュからだけ読む)。
/// 取得されていない git 依存は E9010 で止まり、取得を試みない (試みれば git のキャッシュの置き場を作り E9018 になる)。
#[test]
fn g4_approve_never_fetches_dependencies() {
    let w = approved("g4_offline");
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    let toml = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    let url = w.dir.join("no_such_repo");
    w.put("a/kasane.toml", &toml.replacen("[dependencies]\n", &format!("[dependencies]\ngd = {{ git = \"{}\", rev = \"{}\" }}\n", url.display(), "0".repeat(40)), 1));
    let (out, rc) = w.out(&["approve", "gd@00000000"]);
    assert_eq!(rc, 2, "{}", out);
    assert!(has(&out, "E9010") && !has(&out, "E9018"), "{}", out);
    assert!(!w.dir.join("cache/git").exists());
}

/// `ksn lock --diff` の E9063 は、承認した面の中身 (キャッシュの保存庫) と今の中身のファイルごとの差を `-`・`+` の行で出す。
/// check の E9063 は変わったファイルの名前だけを示し、差分の本文は出さない。トークンは差分に結び付く (中身が変われば変わる)。
#[test]
fn surface_change_is_shown_as_a_file_diff() {
    let w = approved("hd_diff");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, rc) = w.out(&["lock", "--diff"]);
    assert_eq!(rc, 1, "{}", out);
    assert!(out.contains("[E9063]") && out.contains("--- src/dep/raw.ksn (approved)") && out.contains("+++ src/dep/raw.ksn (now)"), "{}", out);
    assert!(out.contains("-    unsafe \"pid\" \"call libc\" {") && out.contains("+    unsafe \"pid\" \"call libc, v2\" {"), "{}", out);
    assert!(out.contains("code there can do anything"), "{}", out);
    let t1 = lock_token::token(&out, "dep").expect("token");
    let (chk, _) = w.out(&["check"]);
    assert!(has(&chk, "E9063") && chk.contains("changed: src/dep/raw.ksn") && !chk.contains("+    unsafe"), "{}", chk);
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v3\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("+    unsafe \"pid\" \"call libc, v3\" {"), "{}", out);
    assert_ne!(lock_token::token(&out, "dep").expect("token"), t1);
}

/// 保存庫の中身が名前の hash と合わない (AI が書いた偽物) か、消されたときは使わず、今の面の全文を行番号付きで出す。
#[test]
fn forged_or_missing_surface_store_falls_back_to_the_whole_text() {
    let w = approved("hd_forged");
    let store = w.dir.join("cache/surfaces");
    let mut n = 0;
    for e in fs::read_dir(&store).expect("surface store").flatten() {
        let b = fs::read(e.path()).unwrap();
        let s = String::from_utf8_lossy(&b).replace("call libc", "call evil");
        fs::write(e.path(), s.as_bytes()).unwrap();
        n += 1;
    }
    assert!(n > 0);
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("[E9063]") && out.contains("not on this machine") && !out.contains("evil"), "{}", out);
    assert!(out.contains("4 |     unsafe \"pid\" \"call libc, v2\" {") && !out.contains("-    unsafe"), "{}", out);
    fs::remove_dir_all(&store).unwrap();
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("not on this machine") && out.contains("4 |     unsafe \"pid\" \"call libc, v2\" {"), "{}", out);
}

/// 依存の中身の双方向の書き換え・幅の無い文字・端末の符号は `\u{XXXX}` の形で出し、警告を 1 行出す (Trojan Source)。
#[test]
fn bidi_and_control_characters_are_escaped_in_the_diff() {
    let w = approved("hd_bidi");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc\u{202E} \u{1b}[2J\u{200B}\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains(r"\u{202E}") && out.contains(r"\u{001B}") && out.contains(r"\u{200B}"), "{}", out);
    assert!(!out.contains('\u{202E}') && !out.contains('\u{1b}') && !out.contains('\u{200B}'), "{}", out);
    assert!(out.contains("warning:") && out.contains("bidirectional"), "{}", out);
}

/// 端末 (ここでは `CLICOLOR_FORCE=1`) では差分に色を付ける: `-` 赤・`+` 緑・`@@` 水色・門に掛かるコードは太字の赤。
/// 依存の中身の ESC は色を付けても `\u{001B}` のままで、中身から色の符号は出ない。色の符号を除くと端末でないときと同じ文面
/// (トークンも同じ)。`NO_COLOR` では色の符号を出さない。
#[test]
fn diff_is_colored_on_a_terminal_only() {
    let w = approved("hd_color");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2 \u{1b}[32m\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let run = |envs: &[(&str, &str)]| String::from_utf8_lossy(&w.ksn_env(&["lock", "--diff"], envs).stdout).to_string();
    let plain = run(&[]);
    assert!(!plain.contains('\u{1b}') && plain.contains(r"\u{001B}"), "{}", plain);
    let colored = run(&[("CLICOLOR_FORCE", "1")]);
    // 行の一部が変わった行は、変わった語だけを太字の反転にする (中身の ESC は反転の中でも `\u{001B}`)。
    assert!(colored.contains("\u{1b}[31m-    unsafe \"pid\" \"call \u{1b}[1;7mlibc\"\u{1b}[22;27m {\u{1b}[0m"), "{}", colored);
    assert!(colored.contains("\u{1b}[32m+    unsafe \"pid\" \"call ") && colored.contains("\\u{001B}[32m\"\u{1b}[22;27m {\u{1b}[0m"), "{}", colored);
    assert!(colored.contains("\u{1b}[36m@@") && colored.contains("\u{1b}[1;31m[E9063]\u{1b}[0m"), "{}", colored);
    // 色の無い行 (文脈の行) には色の符号を付けない。
    assert!(colored.contains("\n     extern dep.raw.getpid() -> i32 uses [] panics never link \"c:getpid\"\n"), "{}", colored);
    let strip = |s: &str| {
        let mut it = s.split('\u{1b}');
        let mut o = it.next().unwrap().to_string();
        for p in it {
            o.push_str(&p[p.find('m').unwrap() + 1..]);
        }
        o
    };
    assert_eq!(strip(&colored), plain);
    assert!(lock_token::token(&plain, "dep").is_some());
    assert_eq!(lock_token::token(&colored, "dep"), lock_token::token(&plain, "dep"));
    assert_eq!(run(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")]), plain);
    // 非 ASCII の行も色を付けて出せる (行の種類は作った所で決め、中身の文字の位置では切らない)。
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"例: call libc\""));
    let colored = run(&[("CLICOLOR_FORCE", "1")]);
    assert!(colored.contains("\u{1b}[32m+    unsafe \"pid\" \u{1b}[1;7m\"例: call\u{1b}[22;27m libc\" {\u{1b}[0m"), "{}", colored);
    // lock の記録 (AI も書ける) の文字列の ESC も、見出しの下の文面では `\u{001B}` にする。
    let lock = fs::read_to_string(w.dir.join("a/kasane.lock")).unwrap();
    assert!(lock.contains("\"dep.raw\""), "{}", lock);
    w.put("a/kasane.lock", &lock.replace("\"dep.raw\"", "\"dep.raw\\u001b[2J\""));
    let plain = run(&[]);
    assert!(!plain.contains('\u{1b}') && plain.contains(r"dep.raw\u{001B}[2J"), "{}", plain);
}

/// `ksn lock --diff` は依存の見出しの下に、承認した面と今の面から ksn が数えた「できることの変化」の要約を出す。
/// 文字列の中の名前は呼び出しに数えず、extern の宣言も呼び出しに数えない。新しい C の関数とその初めての呼び出しは
/// `=> NEW:` に挙げる。承認した中身がこの機械に無ければ比べられないと言い、今の力だけを出す。
#[test]
fn capability_summary_says_what_the_change_adds() {
    let w = approved("hd_caps");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc via dep.raw.getpid()\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("What changed in what it can do") && out.contains("C functions (extern): no change (dep.raw.getpid)"), "{}", out);
    assert!(out.contains("uses of C functions (calls and references): no change (dep.raw.getpid x1)") && out.contains("`unsafe` in their code: 1 (no change)"), "{}", out);
    assert!(out.contains("=> no new C function") && !out.contains("=> NEW"), "{}", out);
    // 要約は依存の見出しのすぐ下で、コードの行と差分より前。
    assert!(out.find("What changed").unwrap() < out.find("[E9063]").unwrap(), "{}", out);
    let more = DEP_RAW.replace("        dep.raw.getpid()\n", "        core.mem.drop(dep.raw.getpid())\n        dep.raw.getpid()\n");
    w.put("dep/src/dep/raw.ksn", &more);
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("uses of C functions (calls and references): dep.raw.getpid 1 -> 2") && out.contains("=> no new C function"), "{}", out);
    let uid = more.replace("        dep.raw.getpid()\n    }", "        core.mem.drop(dep.raw.getuid())\n        dep.raw.getpid()\n    }")
        + "\nextern dep.raw.getuid() -> i32 uses [] panics never link \"c:getuid\"\n";
    w.put("dep/src/dep/raw.ksn", &uid);
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("C functions (extern): added `extern dep.raw.getuid() -> i32 uses [] panics never link \"c:getuid\"`"), "{}", out);
    assert!(out.contains("dep.raw.getuid 0 -> 1") && out.contains("=> NEW: C function dep.raw.getuid, first use of dep.raw.getuid"), "{}", out);
    let _ = fs::remove_dir_all(w.dir.join("cache/surfaces"));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("What it can do now (the approved contents are not on this machine") && out.contains("dep.raw.getuid"), "{}", out);
}

/// 要約は差分の本文と同じ基準で比べる: `[trusted]` が今の hash を持っていても、lock の記録で全権でなかった依存が
/// 新しく全権になる (E9060) ときは本文が全文を出すので、要約も空の側から比べて `=> NEW` を出し、緑の「変化なし」を出さない。
#[test]
fn capability_summary_uses_the_same_base_as_the_body() {
    let w = approved("hd_caps_fresh");
    w.put("a/kasane.lock", "version = 4\n\n[[package]]\nname = \"dep\"\nsource = \"path+../dep\"\ndeps = []\n");
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("newly full power") && out.contains("first approval"), "{}", out);
    assert!(out.contains("=> NEW: C function dep.raw.getpid") && !out.contains("=> no change in what it can do"), "{}", out);
}

/// 承認待ちの `{}` と、根の `[trusted]` に無い依存の初めての承認は、今の面の全文を行番号付きで出す。
#[test]
fn pending_and_first_approval_show_the_whole_surface() {
    let w = setup("hd_first");
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("dep (path+../dep)") && out.contains("first approval"), "{}", out);
    assert!(out.contains("4 |     unsafe \"pid\" \"call libc\" {") && out.contains("extern:dep.raw.getpid"), "{}", out);
    assert!(lock_token::token(&out, "dep").is_some(), "{}", out);
    w.put("a/kasane.toml", &ROOT_TOML.replacen("\n[dependencies]", "\n[trusted]\ndep = { link = {}, unsafe = {} }\n\n[dependencies]", 1));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("[pending]") && out.contains("first approval") && out.contains("4 |     unsafe \"pid\" \"call libc\" {"), "{}", out);
}

/// check の E9063 の `<項目> <承認した hash> -> <今の hash>` の 2 つ。
fn e9063_hashes(out: &str, item: &str) -> (String, String) {
    let at = out.find(&format!("   {} sha256:", item)).unwrap_or_else(|| panic!("no E9063 hashes:\n{}", out)) + item.len() + 4;
    let line = out[at..].lines().next().unwrap();
    let (a, b) = line.split_once(" -> ").unwrap();
    (a.to_string(), b.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':').collect())
}

/// G4 が有効なとき、`ksn lock --diff` の差分の基準は root の持ち物の承認の記録の hash で、根の `[trusted]` (AI も書ける) の
/// hash ではない。AI が偽の基準 (本当の変更から 1 行戻した中身) を保存庫に入れて `[trusted]` をそれに向けても、記録が
/// 承認した中身からの本当の差が出る。`[trusted]` を今の hash にした (E9063 が出ない) ときも、記録からの差を出す。
#[test]
fn g4_diff_base_is_the_record_not_the_trusted_hash() {
    let w = approved("hd_g4base");
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    let twice = DEP_RAW.replace("        dep.raw.getpid()\n", "        dep.raw.getpid()\n        dep.raw.getpid()\n");
    w.put("dep/src/dep/raw.ksn", &twice);
    let (chk, _) = w.out(&["check"]);
    let (rec, fake) = e9063_hashes(&chk, "unsafe");
    let toml = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    w.put("a/kasane.toml", &toml.replace(&rec, &fake));
    w.put("dep/src/dep/raw.ksn", &twice.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("[E9063]") && out.contains("approval record"), "{}", out);
    assert!(out.matches("+        dep.raw.getpid()").count() >= 1 && out.contains("+    unsafe \"pid\" \"call libc, v2\" {"), "{}", out);
    // `[trusted]` を今の hash に書き換えると E9063 は出ないが、記録からの差は出す。
    let (chk, _) = w.out(&["check"]);
    let (_, now) = e9063_hashes(&chk, "unsafe");
    w.put("a/kasane.toml", &toml.replace(&rec, &now));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("[E9064]") && out.contains("+    unsafe \"pid\" \"call libc, v2\" {") && out.contains("+        dep.raw.getpid()"), "{}", out);
}

/// 保存庫の名前に FIFO や通常でないファイルを置いても `ksn lock --diff` と check は止まらず、保存が無いものとして全文に落ちる。
#[test]
fn surface_store_fifo_does_not_hang() {
    let w = approved("hd_fifo");
    let store = w.dir.join("cache/surfaces");
    for e in fs::read_dir(&store).expect("surface store").flatten() {
        fs::remove_file(e.path()).unwrap();
        assert!(Command::new("mkfifo").arg(e.path()).status().unwrap().success());
    }
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    for args in [&["lock", "--diff"][..], &["check"][..]] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ksn"))
            .args(args)
            .current_dir(w.dir.join("a"))
            .env("KSN_CACHE_DIR", w.dir.join("cache"))
            .env("KSN_TEST_POLICY", w.policy())
            .env("KSN_TEST_APPROVALS", w.approvals())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let t = std::time::Instant::now();
        while c.try_wait().unwrap().is_none() {
            if t.elapsed().as_secs() > 30 {
                let _ = c.kill();
                panic!("ksn {:?} hung on a FIFO in the surface store", args);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let mut s = String::new();
        std::io::Read::read_to_string(c.stdout.as_mut().unwrap(), &mut s).unwrap();
        assert!(s.contains("not on this machine"), "{:?}: {}", args, s);
    }
}

/// 見えない文字 (一般カテゴリ Cf の tag 文字・ソフトハイフン・行の区切り・行の途中の CR) も `\u{XXXX}` にして警告する。
/// 行末の CR (改行の形の違い) は書き換えの警告ではなく、別の 1 行で言う。
#[test]
fn invisible_characters_and_line_endings_in_the_diff() {
    let w = approved("hd_invis");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call\u{E0041}\u{00AD} li\rbc\u{2028}\u{FE0F}\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    for u in ["E0041", "00AD", "000D", "2028", "FE0F"] {
        assert!(out.contains(&format!("\\u{{{}}}", u)), "{}: {}", u, out);
    }
    assert!(out.contains("warning:") && !out.contains('\u{E0041}') && !out.contains('\r'), "{}", out);
    let w = approved("hd_crlf");
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace('\n', "\r\n"));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(!out.contains("warning:") && out.contains("Windows line endings"), "{}", out);
}

/// `ksn update` の後 (lock に api がある) でも、根の `[trusted]` にも枠にも承認の無い面は `ksn lock --diff` が全文を出し、
/// 承認待ちの `{}` を書く案内を出す (終了コードは 0 のまま。トークンは承認待ちにしてから出る)。
#[test]
fn unapproved_surface_after_update_shows_the_whole_text() {
    let w = setup("hd_unapproved");
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, rc) = w.out(&["lock", "--diff"]);
    assert_eq!(rc, 0, "{}", out);
    assert!(out.contains("[unapproved]") && out.contains("4 |     unsafe \"pid\" \"call libc\" {") && out.contains("dep = { link = {}, unsafe = {} }"), "{}", out);
    let (chk, _) = w.out(&["check"]);
    assert!(has(&chk, "E5001") && chk.contains("`ksn lock --diff` shows"), "{}", chk);
}

/// 合成した部品 (`[unsafe] modules` の一覧) の差分に、偽の `-`・`+` の行と "No newline" が出ない。lock --diff の中の行は
/// 名前だけの accept や `ksn lock --diff` を案内しない (最後のトークンの行が案内する)。
#[test]
fn module_list_diff_is_clean_and_lines_do_not_contradict_the_token() {
    let w = approved("hd_modlist");
    w.put("dep/kasane.toml", &DEP_TOML.replace("[\"dep.raw\"]", "[\"dep.raw\", \"dep.sys\"]"));
    w.put("dep/src/dep/sys.ksn", "fn dep.sys.zero() -> i32 uses [] panics never pub\n    0\nend dep.sys.zero\n");
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("+dep.sys") && !out.contains("-dep.raw") && !out.contains("No newline"), "{}", out);
    assert!(!out.contains("then accepts it with the token that prints") && !out.contains("then run `ksn lock --accept dep`"), "{}", out);
    assert!(lock_token::token(&out, "dep").is_some(), "{}", out);
}

/// 枠が承認する依存は、門に掛からない変化 (公開の定義の追加) で面の全文を出さない。
#[test]
fn policy_approved_dependency_does_not_dump_the_whole_surface() {
    let w = setup("hd_policy");
    let (out, _) = w.check();
    w.set_policy(&policy("\"io\"", &trust_line(&out)));
    assert_eq!(w.check().1, 0);
    w.put("dep/src/dep.ksn", "fn dep.zero() -> i32 uses [] panics never pub\n    0\nend dep.zero\n");
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    assert!(out.contains("dep.zero") && !out.contains("4 |     unsafe"), "{}", out);
}

/// `sudo ksn approve` は root (HOME が変わり、利用者のキャッシュが見えない) で走るので、承認した面の中身を記録の隣に置き、
/// キャッシュの無いところでも承認の記録の中身と今の中身の差分を出す (全文表示に落ちない)。
#[test]
fn g4_approve_shows_the_diff_from_the_record_without_the_user_cache() {
    let w = approved("g4_rootview");
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    assert!(w.approvals().join("surfaces").read_dir().unwrap().count() >= 2);
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v2\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["lock", "--diff"]);
    let tok = out.split("`sudo ksn approve ").nth(1).and_then(|t| t.split('`').next()).unwrap_or_else(|| panic!("{}", out)).to_string();
    // root のように、空のキャッシュで打つ。
    let empty = w.dir.join("root_cache");
    let o = Command::new(env!("CARGO_BIN_EXE_ksn"))
        .args(["approve", &tok])
        .current_dir(w.dir.join("a"))
        .env("KSN_CACHE_DIR", &empty)
        .env("KSN_TEST_POLICY", w.policy())
        .env("KSN_TEST_APPROVALS", w.approvals())
        .output()
        .unwrap();
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.status.code(), Some(0), "{}", out);
    assert!(out.contains("-    unsafe \"pid\" \"call libc\" {") && out.contains("+    unsafe \"pid\" \"call libc, v2\" {") && !out.contains("not on this machine"), "{}", out);
    // 今回の承認の中身も置かれ、次の変化も記録の隣の中身から差分になる (上の approve は root ではないので `empty` に
    // v2 を書いている。記録の隣だけを確かめるため、別の空のキャッシュで見る)。
    w.put("dep/src/dep/raw.ksn", &DEP_RAW.replace("\"call libc\"", "\"call libc, v3\""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let o = Command::new(env!("CARGO_BIN_EXE_ksn")).args(["lock", "--diff"]).current_dir(w.dir.join("a")).env("KSN_CACHE_DIR", w.dir.join("root_cache2")).env("KSN_TEST_POLICY", w.policy()).env("KSN_TEST_APPROVALS", w.approvals()).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(out.contains("-    unsafe \"pid\" \"call libc, v2\" {") && out.contains("+    unsafe \"pid\" \"call libc, v3\" {"), "{}", out);
}

/// G4 の下の根の `[scope]` は承認の記録と比べる (G4 を外した間の `ksn lock --accept` や手で書いた kasane.toml と lock の `scope` では越えない)。
#[test]
fn g4_root_scope_is_compared_with_the_record() {
    let w = approved("g4_scope");
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    assert_eq!(w.out(&["check"]).1, 0);
    w.set_policy("effects = []\n");
    let toml = fs::read_to_string(w.dir.join("a/kasane.toml")).unwrap();
    w.put("a/kasane.toml", &toml.replacen("\n[dependencies]", "\n[scope]\n\"io.fs.write\" = [\"/proc\"]\n\n[dependencies]", 1));
    let d = String::from_utf8_lossy(&w.ksn(&["lock", "--diff"]).stdout).to_string();
    let at = d.find("ksn lock --accept a@").unwrap_or_else(|| panic!("{}", d)) + "ksn lock --accept ".len();
    assert_eq!(w.ksn(&["lock", "--accept", &d[at..at + "a@".len() + 8]]).status.code(), Some(0));
    w.set_policy(G4_ON);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9064") && out.contains("the root [scope] of `a` is wider than the root-owned approval record") && out.contains("io.fs.write /proc"), "{}", out);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    let (out, rc) = w.out(&["check"]);
    assert_eq!(rc, 0, "{}", out);
}

/// 段 3 (E9071): G4 の下で、G4 を外した間に `ksn lock --accept` で通した公開関数の本文の変化は、承認の記録に無いので E9064 で止まる。
/// `sudo ksn approve 依存@トークン` で受けると記録に載り、通る。
#[test]
fn g4_stage3_change_needs_a_record() {
    let w = approved("g4_stage3");
    let one = |body: &str| format!("fn dep.one() -> u32 uses [] panics never pub\n    {}1u32\nend dep.one\n", body);
    // check が KIR を比べるのは根から使われる関数なので、根から呼ぶ。
    w.put("a/src/a.ksn", &MAIN.replace("    core.mem.drop(dep.raw.pid())\n", "    core.mem.drop(dep.raw.pid())\n    core.mem.drop(dep.one())\n"));
    w.put("dep/src/dep.ksn", &one(""));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    assert_eq!(w.ksn(&["lock", "--accept", "dep"]).status.code(), Some(0));
    w.set_policy(G4_ON);
    assert_eq!(w.out(&["approve", "--baseline"]).1, 0);
    assert_eq!(w.out(&["check"]).1, 0);
    // G4 を外した間に本文を変え、トークンで通す (E9071)。
    w.set_policy("effects = []\n");
    w.put("dep/src/dep.ksn", &one("core.mem.drop(0u32)\n    "));
    let _ = first::update(&|a: &[&str]| w.ksn(a));
    let (out, _) = w.out(&["check"]);
    assert!(has(&out, "E9071"), "{}\n{}", out, w.out(&["lock", "--diff"]).0);
    let tok = lock_token::token(&String::from_utf8_lossy(&w.ksn(&["lock", "--diff"]).stdout), "dep").unwrap();
    assert_eq!(w.ksn(&["lock", "--accept", &tok]).status.code(), Some(0));
    assert_eq!(w.out(&["check"]).1, 0);
    // G4 を有効にすると、記録に無い E9071 の通過を E9064 が見つける。
    w.set_policy(G4_ON);
    let (out, rc) = w.out(&["check"]);
    assert_ne!(rc, 0, "{}", out);
    assert!(has(&out, "E9064") && out.contains("body of public function dep.one changed"), "{}", out);
    // `--diff` のトークンを `sudo ksn approve` で受ければ、記録に載って通る。
    let (d, _) = w.out(&["lock", "--diff"]);
    let at = d.find("`sudo ksn approve dep@").unwrap_or_else(|| panic!("{}", d)) + "`sudo ksn approve ".len();
    let tok = d[at..at + "dep@".len() + 8].to_string();
    assert_eq!(w.out(&["approve", &tok]).1, 0);
    let (out, rc) = w.out(&["check"]);
    assert_eq!(rc, 0, "{}", out);
}
