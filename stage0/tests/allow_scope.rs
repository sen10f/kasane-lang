//! 段 2b の L2・L3・L9 (設計_エフェクトの細分化.md 4 章・6.3、docs/plan/実装計画.d/stage2-steps.md の 2 章):
//! 根の kasane.toml の `[allow]` (要承認の葉の上限) と `[scope]` (範囲を付ける 6 葉の範囲)。依存は path だけ。

#[path = "common/first.rs"]
mod first;
#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Fx {
    dir: PathBuf,
}

impl Drop for Fx {
    fn drop(&mut self) {
        scratch::remove(&self.dir);
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn all(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).replace("\r\n", "\n")
}

const HEAD: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n";
const DEPS: &str = "\n[dependencies]\npl = { path = \"../pl\" }\n";
/// 依存 `pl`: 要承認の葉を使わない関数と、ファイルを読む関数 (io.fs.read) を持つ。
const PL: &str = "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n\nfn pl.peek() -> bool uses [io.fs.read] panics never pub\n    std.fs.exists(\"/etc/hostname\")\nend pl.peek\n";
const APP: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.eq(pl.one(), 1u32)\n    std.io.print_line(\"ok\")\nend app.main\n";

impl Fx {
    /// 根 `app` (manifest の `[package]` の後に `mid` を挟む) と path の依存 `pl`。lock は `ksn update` で書く。
    fn new(name: &str, mid: &str) -> Fx {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ksn_allow_{}_{}_{}", std::process::id(), name, n));
        let _ = fs::remove_dir_all(&dir);
        let f = Fx { dir };
        write(&f.dir.join("pl/kasane.toml"), "[package]\nname = \"pl\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n");
        write(&f.dir.join("pl/src/pl.ksnl"), PL);
        f.set_manifest(mid);
        write(&f.app().join("kasane.lock"), "version = 1\n");
        write(&f.app().join("src/app.ksnl"), APP);
        let o = first::update(&|a: &[&str]| f.ksn(a));
        assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
        f
    }
    fn app(&self) -> PathBuf {
        self.dir.join("app")
    }
    fn set_manifest(&self, mid: &str) {
        write(&self.app().join("kasane.toml"), &format!("{}{}{}", HEAD, mid, DEPS));
    }
    fn manifest(&self) -> String {
        fs::read_to_string(self.app().join("kasane.toml")).unwrap()
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ksn")).args(args).current_dir(self.app()).env("KSN_CACHE_DIR", self.dir.join("cache")).output().expect("spawn ksn")
    }
    /// `check`・`fix` の前に、根の `[scope]` の広がりの門 (L5) を人の代わりにトークンで承認する (このファイルの関心は `[allow]`・`[scope]` の意味)。
    fn ksn(&self, args: &[&str]) -> Output {
        if matches!(args.first(), Some(&"check") | Some(&"fix")) {
            self.accept_scope();
        }
        self.run(args)
    }
    fn accept_scope(&self) {
        let d = all(&self.run(&["lock", "--diff"]));
        if let Some(i) = d.find("ksn lock --accept app@") {
            let t = &d[i + "ksn lock --accept ".len()..i + "ksn lock --accept app@".len() + 8];
            let o = self.run(&["lock", "--accept", t]);
            assert_eq!(o.status.code(), Some(0), "accept the root scope: {}", all(&o));
        }
    }
}

/// 正規形の不動点と節の順 (package・unsafe・native・trusted・allow・scope・dependencies)。キーは名前順、点つきの名前は引用符。
#[test]
fn canonical_form_and_section_order() {
    let f = Fx::new("canon", "");
    let raw = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[dependencies]\npl = { path = \"../pl\" }\n\n[scope.pl]\n\"io.fs.read\" = [\"/etc\"]\n\n[scope]\n# 読むのは /etc だけ\n\"io.fs.read\" = [\"/etc\"]\n\n[allow]\npl = [\"io.fs.read\"]\napp = [\"io.console.out\"]\n";
    write(&f.app().join("kasane.toml"), raw);
    assert_eq!(f.ksn(&["fmt"]).status.code(), Some(0));
    let want = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[allow]\napp = [\"io.console.out\"]\npl = [\"io.fs.read\"]\n\n[scope]\n# 読むのは /etc だけ\n\"io.fs.read\" = [\"/etc\"]\n\n[scope.pl]\n\"io.fs.read\" = [\"/etc\"]\n\n[dependencies]\npl = { path = \"../pl\" }\n";
    assert_eq!(f.manifest(), want);
    // 不動点: もう一度 fmt しても同じ。check は通り、`[scope.<依存>]` は知らせるだけ。
    assert_eq!(f.ksn(&["fmt"]).status.code(), Some(0));
    assert_eq!(f.manifest(), want);
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(all(&o).contains("note: [scope.pl] is read but not enforced per dependency until after stage 5"), "{}", all(&o));
}

/// 親の略記は要承認の子に展開して読む (`io.fs` → io.fs.read・io.fs.write) ので、範囲のキーは両方要る。
#[test]
fn parent_abbreviation_expands_to_approval_leaves() {
    let f = Fx::new("parent", "\n[allow]\npl = [\"io.fs\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n");
    let o = f.ksn(&["check", "--json"]);
    let s = all(&o);
    assert!(s.contains("E9046") && s.contains("io.fs.write") && !s.contains("io.fs.read, but"), "{}", s);
    f.set_manifest("\n[allow]\npl = [\"io.fs\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n\"io.fs.write\" = [\"./out\"]\n");
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
}

/// E9046: 範囲を付ける葉を許したのに `[scope]` に同じキーが無い。文面は取得点のリテラルを候補に出す。
#[test]
fn missing_scope_key_is_e9046_with_candidates() {
    let f = Fx::new("e9046", "\n[allow]\npl = [\"io.fs.read\"]\n");
    let o = f.ksn(&["check"]);
    let s = all(&o);
    assert_eq!(o.status.code(), Some(1), "{}", s);
    assert!(s.contains("E9046") && s.contains("[scope] has no \"io.fs.read\" key"), "{}", s);
    // 根の本体の std.fs の呼び出しのリテラルが候補に出る。
    write(&f.app().join("src/app.ksnl"), &APP.replace("    std.io.print_line(\"ok\")\n", "    core.mem.drop(std.fs.exists(\"data/in.txt\"))\n    std.io.print_line(\"ok\")\n").replace("[io.console.out]", "[io.console.out, io.fs.read]"));
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("Literals in the source that may belong there: \"data/in.txt\""), "{}", s);
    // 依存の範囲が根の範囲の外なら止める。
    f.set_manifest("\n[allow]\npl = [\"io.fs.read\"]\n\n[scope]\n\"io.fs.read\" = [\"./data\"]\n\n[scope.pl]\n\"io.fs.read\" = [\"./database\"]\n");
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("E9046") && s.contains("./database is outside the root [scope]"), "{}", s);
}

/// E9047: 性質の葉は `ksn fix` が消す。知らない名前は候補を出すだけで直さない。
#[test]
fn property_and_unknown_leaves_are_e9047() {
    let f = Fx::new("e9047", "\n[allow]\npl = [\"state\", \"io.fs.read\", \"time\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n");
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("E9047") && s.contains("`state` is a property leaf"), "{}", s);
    assert!(s.contains("`time` has only property leaves"), "{}", s);
    let o = f.ksn(&["fix"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(f.manifest().contains("pl = [\"io.fs.read\"]\n"), "{}", f.manifest());
    f.set_manifest("\n[allow]\npl = [\"io.fs.raed\"]\n");
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("E9047") && s.contains("did you mean io.fs.read"), "{}", s);
    let _ = f.ksn(&["fix"]);
    assert!(f.manifest().contains("io.fs.raed"), "an unknown leaf is not fixed: {}", f.manifest());
}

/// 範囲の字面: 読めない字面は E9012 (理由つき)、キーにならない葉も E9012。`"/"` は注意を出す。
#[test]
fn scope_literals_are_checked() {
    let f = Fx::new("lit", "");
    f.set_manifest("\n[scope]\n\"io.net.listen\" = [\"localhost:8080\"]\n");
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("E9012") && s.contains("io.net.listen takes an IP literal"), "{}", s);
    f.set_manifest("\n[scope]\n\"io.console.out\" = [\"x\"]\n");
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("E9012") && s.contains("`io.console.out` takes no scope"), "{}", s);
    f.set_manifest("\n[allow]\npl = [\"io.fs.read\"]\n\n[scope]\n\"env.vars\" = [\"HOME\", { prefix = \"\" }]\n\"io.fs.read\" = [\"/\"]\n\"io.net.connect\" = [\"::ffff:10.0.0.1:5432\", \"Example.COM.:443\"]\n");
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(all(&o).contains("note: [scope] \"io.fs.read\" = [\"/\"] covers every file of this user"), "{}", all(&o));
}

/// L3: 上限を超える依存は E9045 で、lock の承認 (名前でもトークンでも) では通らない。上限を書き換えるのは
/// kasane.toml の差分だけ (段 2b の終わりの条件)。行の無い依存は要承認の葉なし。
#[test]
fn dependency_beyond_the_bound_is_e9045_and_accept_does_not_pass() {
    let f = Fx::new("e9045", "");
    let o = f.ksn(&["check"]);
    let s = all(&o);
    assert_eq!(o.status.code(), Some(1), "{}", s);
    assert!(s.contains("E9045") && s.contains("dependency pl uses io.fs.read (in pl.peek)") && s.contains("no [allow] row"), "{}", s);
    let _ = f.ksn(&["lock", "--accept", "pl"]);
    let _ = f.ksn(&["lock", "--accept", "--all"]);
    let d = all(&f.ksn(&["lock", "--diff"]));
    let at = "lock --accept pl@";
    if let Some(i) = d.find(at) {
        let tok = d[i + "lock --accept ".len()..i + at.len() + 8].to_string();
        let _ = f.ksn(&["lock", "--accept", &tok]);
    }
    assert!(all(&f.ksn(&["check"])).contains("E9045"), "accepting the lock must not pass E9045");
    // 行が別の葉だけでも止まる。行に足せば (と範囲のキーを書けば) 通る。
    f.set_manifest("\n[allow]\npl = [\"io.fs.write\"]\n\n[scope]\n\"io.fs.write\" = [\"./out\"]\n");
    assert!(all(&f.ksn(&["check"])).contains("E9045"));
    f.set_manifest("\n[allow]\npl = [\"io.fs.read\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n");
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
}

/// L3 (LLM-5): 根のモジュールの行は上限として効き、`ksn fix` は上限を超える葉を書かない。行の無い根は上限なし (Q18)。
#[test]
fn root_row_bounds_the_module_and_fix_stays_inside() {
    let f = Fx::new("rootrow", "\n[allow]\napp = [\"io.console.out\"]\npl = [\"io.fs.read\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n");
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    // 本体が io.fs.read を使うようにすると、E4001 の直しは上限を超えるので当てない。ヘッダに書けば E9045。
    let body = APP.replace("    std.io.print_line(\"ok\")\n", "    core.mem.drop(std.fs.exists(\"/etc/hostname\"))\n    std.io.print_line(\"ok\")\n");
    write(&f.app().join("src/app.ksnl"), &body);
    let s = all(&f.ksn(&["fix"]));
    assert!(s.contains("not fixed: the [allow] row of this module does not allow io.fs.read"), "{}", s);
    assert!(!fs::read_to_string(f.app().join("src/app.ksnl")).unwrap().contains("io.fs.read"), "fix wrote a leaf beyond the bound");
    write(&f.app().join("src/app.ksnl"), &body.replace("[io.console.out]", "[io.console.out, io.fs.read]"));
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("E9045") && s.contains("app.main uses io.fs.read, beyond the [allow] row for app"), "{}", s);
    // 根の行を消すと上限なし (依存の行は要る)。
    f.set_manifest("\n[allow]\npl = [\"io.fs.read\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n");
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
}

/// L9 (細分化 4.3): io.fs.write の範囲が /proc・/sys・/dev を明示で覆えば、process.spawn と同じ全権の印を check の `note:` と
/// lock の最上位の `full_power` に付ける。`"/"` は覆わない (印は無く、注意の `note:` だけ)。
#[test]
fn io_fs_write_over_proc_is_full_power_and_root_is_not() {
    let f = Fx::new("l9", "");
    let peek = "\n[allow]\npl = [\"io.fs.read\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n";
    f.set_manifest(&format!("{}\"io.fs.write\" = [\"/proc/self\"]\n", peek));
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains("note: full power through [scope] io.fs.write /proc/self"), "{}", s);
    assert!(fs::read_to_string(f.app().join("kasane.lock")).unwrap().contains("full_power = [\"io.fs.write /proc/self\"]"));
    f.set_manifest(&format!("{}\"io.fs.write\" = [\"/\"]\n", peek));
    let s = all(&f.ksn(&["check"]));
    assert!(!s.contains("full power through [scope]") && s.contains("note: [scope] \"io.fs.write\" = [\"/\"] covers every file"), "{}", s);
    assert!(!fs::read_to_string(f.app().join("kasane.lock")).unwrap().contains("full_power = [\"io.fs.write"));
}

/// レビューの直し: fs の範囲の包含。`"/"` は /proc・/sys・/dev を覆わず、`".."` は `"../.."` を覆わない (どちらも広がりの門 E9060)。
/// 根より上へ出る相対パスが /proc を指せば全権の印。lock が無くても依存が無くても、根の `[scope]` は空と比べて門に掛ける。
#[test]
fn fs_widening_over_proc_and_up_is_gated() {
    let f = Fx::new("cover", "");
    let peek = "\n[allow]\npl = [\"io.fs.read\"]\n\n[scope]\n";
    for (from, to, item) in [("[\"/\", \"/etc\"]", "[\"/\", \"/etc\", \"/proc\"]", "io.fs.read /proc"), ("[\"..\", \"/etc\"]", "[\"../..\", \"/etc\"]", "io.fs.read ../..")] {
        f.set_manifest(&format!("{}\"io.fs.read\" = {}\n", peek, from));
        assert_eq!(f.ksn(&["check"]).status.code(), Some(0), "{}", from);
        f.set_manifest(&format!("{}\"io.fs.read\" = {}\n", peek, to));
        let s = all(&f.run(&["check"]));
        assert!(s.contains("E9060") && s.contains(&format!("the root [scope] widened since kasane.lock: {}", item)), "{}: {}", to, s);
        let o = f.run(&["lock", "--upgrade"]);
        assert!(!fs::read_to_string(f.app().join("kasane.lock")).unwrap().contains(&format!("\"{}\"", &item["io.fs.read ".len()..])), "upgrade wrote the widening: {}", all(&o));
    }
    let up = "../".repeat(f.app().components().count() + 2);
    f.set_manifest(&format!("{}\"io.fs.read\" = [\"/etc\"]\n\"io.fs.write\" = [\"{}proc/self\"]\n", peek, up));
    let s = all(&f.ksn(&["check"]));
    assert!(s.contains(&format!("note: full power through [scope] io.fs.write {}proc/self (= /proc/self)", up)), "{}", s);
    // 依存も lock も無いパッケージ。
    let solo = f.dir.join("solo");
    write(&solo.join("kasane.toml"), "[package]\nname = \"solo\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"solo.main\"\n\n[scope]\n\"env.vars\" = [{ prefix = \"\" }]\n\n[dependencies]\n");
    write(&solo.join("src/solo.ksnl"), "fn solo.main() -> () uses [] panics never\n    ()\nend solo.main\n");
    let o = Command::new(env!("CARGO_BIN_EXE_ksn")).arg("check").current_dir(&solo).env("KSN_CACHE_DIR", f.dir.join("cache")).output().unwrap();
    assert!(all(&o).contains("E9060") && all(&o).contains("the root [scope] widened since kasane.lock: env.vars { prefix = \"\" }"), "{}", all(&o));
}

/// レビューの直し: 親の略記の展開は lock の `allow_expand` に固定する (上限は今の表で展開し直さず、`--upgrade` も書き換えない)。
#[test]
fn parent_expansion_is_fixed_in_the_lock() {
    let f = Fx::new("expand", "\n[allow]\npl = [\"io.fs\"]\n\n[scope]\n\"io.fs.read\" = [\"/etc\"]\n\"io.fs.write\" = [\"/tmp\"]\n");
    let o = f.ksn(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    let lock = f.app().join("kasane.lock");
    let text = fs::read_to_string(&lock).unwrap();
    assert!(text.contains("allow_expand = { io.fs = [\"io.fs.read\", \"io.fs.write\"] }") || text.contains("allow_expand = { \"io.fs\" = [\"io.fs.read\", \"io.fs.write\"] }"), "{}", text);
    // 記録の展開が狭ければ (旧い表で固定した形)、今の表の展開ではなくそれを上限にする。
    write(&lock, &text.replace("= [\"io.fs.read\", \"io.fs.write\"] }", "= [\"io.fs.write\"] }"));
    let s = all(&f.run(&["check"]));
    assert!(s.contains("E9045") && s.contains("dependency pl uses io.fs.read"), "{}", s);
    let _ = f.run(&["lock", "--upgrade"]);
    let s = all(&f.run(&["check"]));
    assert!(s.contains("E9045"), "--upgrade widened the fixed expansion: {}", s);
}
