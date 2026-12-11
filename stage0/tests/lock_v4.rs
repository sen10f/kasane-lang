//! `kasane.lock` 版 4 (信頼の変換 3.5、段 2b の L1): 版 4 の書式と正規形、unsafe のモジュール名の `trusted` への移動、
//! 段 3 の予約の鍵、版 1〜3 の lock の E9048 と `ksn lock --upgrade`。依存は path だけ (git を使わない)。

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

/// lock の最上位の `ruleset` の値 (今の ksn のもの)。
fn ruleset_id(lock: &str) -> String {
    lock.lines().find_map(|l| l.strip_prefix("ruleset = \"")).map(|r| r.trim_end_matches('"').to_string()).expect("ruleset in the lock")
}

const PL: &str = "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n";
const APP: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.eq(pl.one(), 1u32)\n    std.io.print_line(\"ok\")\nend app.main\n";

/// 根 `app` と path の依存 `pl` (`unsafe` が真なら `[unsafe] modules = ["pl"]`)。`ksn update` で lock を書く。
fn setup(name: &str, unsafe_mod: bool) -> Fx {
    setup_with(name, unsafe_mod, PL)
}

fn setup_with(name: &str, unsafe_mod: bool, pl_src: &str) -> Fx {
    setup_app(name, unsafe_mod, pl_src, APP)
}

fn setup_app(name: &str, unsafe_mod: bool, pl_src: &str, app_src: &str) -> Fx {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ksn_lockv4_{}_{}_{}", std::process::id(), name, n));
    let _ = fs::remove_dir_all(&dir);
    let f = Fx { dir };
    let un = if unsafe_mod { "\n[unsafe]\nmodules = [\"pl\"]\n" } else { "" };
    write(&f.pl().join("kasane.toml"), &format!("[package]\nname = \"pl\"\nversion = \"0.1.0\"\nedition = 1\n{}\n[dependencies]\n", un));
    write(&f.pl().join("src/pl.ksn"), pl_src);
    write(&f.app().join("kasane.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[allow]\npl = [\"io.console.out\"]\n\n[dependencies]\npl = { path = \"../pl\" }\n");
    write(&f.app().join("kasane.lock"), "version = 1\n");
    write(&f.app().join("src/app.ksn"), app_src);
    let o = first::update(&|a: &[&str]| f.ksn(a));
    assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
    f
}

impl Fx {
    /// 段 3 の門 (E9071) が掛かる変化の承認: 名前だけは拒まれ、`--diff` のトークンで通る。承認の終了コードを返す。
    fn accept_by_token(&self) -> Option<i32> {
        assert_eq!(self.ksn(&["lock", "--accept", "pl"]).status.code(), Some(2));
        let d = all(&self.ksn(&["lock", "--diff"]));
        let t = d.lines().find_map(|l| l.split('`').find(|s| s.starts_with("ksn lock --accept pl@")).map(|s| s["ksn lock --accept ".len()..].to_string())).unwrap_or_else(|| panic!("no token: {}", d));
        self.ksn(&["lock", "--accept", &t]).status.code()
    }
    fn app(&self) -> PathBuf {
        self.dir.join("app")
    }
    fn pl(&self) -> PathBuf {
        self.dir.join("pl")
    }
    fn ksn(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ksn")).args(args).current_dir(self.app()).env("KSN_CACHE_DIR", self.dir.join("cache")).output().expect("spawn ksn")
    }
    fn lock(&self) -> String {
        fs::read_to_string(self.app().join("kasane.lock")).unwrap()
    }
    fn set_lock(&self, text: &str) {
        write(&self.app().join("kasane.lock"), text);
    }
    fn check(&self) -> Output {
        self.ksn(&["check"])
    }
}

#[test]
fn version_4_lock_is_canonical_fixpoint() {
    let f = setup("canon", false);
    let lock = f.lock();
    // L5: 最上位に前提 (ksn の版・標準ライブラリの hash・葉の表の版) を、`trusted` の後に記録の鍵を書く。
    assert!(lock.starts_with(&format!("version = 4\nksn = \"{}\"\nstdlib = \"sha256:", env!("CARGO_PKG_VERSION"))), "{}", lock);
    // 段 3: `ruleset` が最上位の最後、`props`・`kir` が記録の最後に付く (panic_points は panics may の pub の関数が無いので省かれる)。
    assert!(lock.contains(&format!("\neffect_table = 2\nkir_hash = 2\nruleset = \"{}\"\n\n[[package]]\nname = \"pl\"\nsource = \"path+../pl\"\nhash = \"sha256:", ruleset_id(&lock))), "{}", lock);
    assert!(
        lock.contains("deps = []\ntrusted = {}\nfull_power = { fns = [], why = [] }\neffects = { declared = [], parents = [], verified = [] }\nexterns = []\nunsafe_blocks = []\nprops = { assumptions = [], strength = {")
            && lock.contains("[[package.api]]\nfqn = \"pl.one\"\nsig = \"fn pl.one() -> u32 uses [] panics never pub\"\nterm = \"total\"\nkir = \"sha256:"),
        "{}",
        lock
    );
    assert!(!lock.contains("unsafe_modules"), "{}", lock);
    // check は lock の正規形も見る (E0020)。ksn fmt も変えない。update をもう一度打っても同じ。
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    assert_eq!(f.ksn(&["fmt"]).status.code(), Some(0));
    assert_eq!(f.lock(), lock);
    assert_eq!(first::update(&|a: &[&str]| f.ksn(a)).status.code(), Some(0));
    assert_eq!(f.lock(), lock, "update is stable");
    // 新しいパッケージの lock も版 4。
    let o = Command::new(env!("CARGO_BIN_EXE_ksn")).args(["new", "fresh"]).current_dir(&f.dir).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert_eq!(fs::read_to_string(f.dir.join("fresh/kasane.lock")).unwrap(), "version = 4\n");
}

/// unsafe のモジュール名は版 4 では `trusted` の `unsafe` の項目の `modules` に書く (`unsafe_modules` は無い)。
#[test]
fn trusted_unsafe_modules_are_written() {
    let f = setup("trusted", true);
    let lock = f.lock();
    assert!(lock.contains("deps = []\ntrusted = { unsafe = { modules = [\"pl\"] } }\n"), "{}", lock);
    assert!(!lock.contains("unsafe_modules"), "{}", lock);
    // 記録のモジュールより増えたら今どおり E9060 (記録は trusted から読む)。
    f.set_lock(&lock.replace("trusted = { unsafe = { modules = [\"pl\"] } }", "trusted = {}"));
    let d = all(&f.ksn(&["lock", "--diff"]));
    assert!(d.contains("E9060") && d.contains("pl"), "{}", d);
    // 版 4 のまま正規形の lock に戻せば記録と一致する。
    f.set_lock(&lock);
    assert!(!all(&f.ksn(&["lock", "--diff"])).contains("E9060"), "{}", all(&f.ksn(&["lock", "--diff"])));
}

#[test]
fn version_3_lock_stops_with_upgrade_hint() {
    let f = setup("v3", false);
    let v4 = f.lock();
    let v3 = v4.replacen("version = 4", "version = 3", 1).replace("trusted = {}", "unsafe_modules = []");
    f.set_lock(&v3);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("ksn lock --upgrade"), "{}", all(&o));
    // update と --accept も版 1〜3 の lock を書かない。--diff は読むだけなので通る。
    for args in [&["update"][..], &["lock", "--accept", "pl"][..]] {
        let o = f.ksn(args);
        assert_eq!(o.status.code(), Some(2), "{:?}: {}", args, all(&o));
        assert!(all(&o).contains("E9048"), "{:?}: {}", args, all(&o));
        assert_eq!(f.lock(), v3, "{:?} must not write the lock", args);
    }
    assert_eq!(f.ksn(&["lock", "--diff"]).status.code(), Some(0), "{}", all(&f.ksn(&["lock", "--diff"])));
    let o = f.ksn(&["explain", "E9048"]);
    assert!(all(&o).contains("ksn lock --upgrade"), "{}", all(&o));
    // --upgrade は記録を保って形だけ移す (版 4 で update が書くものと同じ)。
    let o = f.ksn(&["lock", "--upgrade"]);
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert_eq!(f.lock(), v4);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // `[[package]]` の無い版 1〜3 の lock は移す記録が無いので止めない (依存の無いパッケージ)。
    let g = setup("v1_empty", false);
    write(&g.app().join("kasane.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[dependencies]\n");
    write(&g.app().join("src/app.ksn"), "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics never\n    std.io.print_line(\"ok\")\nend app.main\n");
    for v in ["version = 1\n", "version = 2\n", "version = 3\n"] {
        g.set_lock(v);
        assert_eq!(g.check().status.code(), Some(0), "{}: {}", v, all(&g.check()));
    }
}

#[test]
fn version_1_and_2_locks_are_upgraded_through_the_gate() {
    let f = setup("v12", false);
    let v4 = f.lock();
    // 版 2: 記録 (api・unsafe_modules) を保って版 4 に移す。記録と今が違えば、upgrade は承認せず check が止める。
    let v2 = v4.replacen("version = 4", "version = 2", 1).replace("trusted = {}", "unsafe_modules = []");
    f.set_lock(&v2.replace("fn pl.one() -> u32 uses [] panics never pub", "fn pl.one() -> u64 uses [] panics never pub"));
    assert!(all(&f.check()).contains("E9048"));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert!(f.lock().starts_with("version = 4\n") && f.lock().contains("-> u64"), "{}", f.lock());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9061"), "{}", all(&o));
    f.set_lock(&v2);
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert_eq!(f.lock(), v4);
    // 版 1 (記録なし): upgrade は記録を作らず、check が「記録なし」で止め、人が --diff を見て --accept する (決定 7)。
    let v1: String = v4.lines().take_while(|l| !l.starts_with("trusted")).map(|l| format!("{}\n", l)).collect::<String>().replacen("version = 4", "version = 1", 1);
    f.set_lock(&v1);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048"), "{}", all(&o));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert!(f.lock().starts_with("version = 4\n") && !f.lock().contains("[[package.api]]"), "{}", f.lock());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("no recorded api"), "{}", all(&o));
    let d = all(&f.ksn(&["lock", "--diff"]));
    assert!(d.contains("no recorded api"), "{}", d);
    // 初めての記録は門に掛かる (L8・決定 24): 名前だけは拒み、トークンで承認する。
    assert_eq!(f.ksn(&["lock", "--accept", "pl"]).status.code(), Some(2));
    let at = d.find("ksn lock --accept pl@").expect("token") + "ksn lock --accept ".len();
    assert_eq!(f.ksn(&["lock", "--accept", &d[at..at + 11]]).status.code(), Some(0));
    assert_eq!(f.lock(), v4);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

#[test]
fn unknown_key_in_v4_is_e9007() {
    let f = setup("unknown", false);
    let v4 = f.lock();
    for (bad, want) in [
        (v4.replace("trusted = {}", "unsafe_modules = []"), "trusted = { unsafe = { modules"),
        (v4.replace("trusted = {}", "trusted = {}\nextra = 1"), "unknown key extra"),
        (v4.replace("fqn = \"pl.one\"", "fqn = \"pl.one\"\nwho = \"me\""), "unknown key who"),
        (v4.replacen("version = 4\n", "version = 4\nbuild = \"x\"\n", 1), "unknown key build"),
    ] {
        f.set_lock(&bad);
        let o = f.check();
        assert_eq!(o.status.code(), Some(1), "{}", all(&o));
        assert!(all(&o).contains("E9007") && all(&o).contains(want), "{}: {}", want, all(&o));
    }
    // 版 4 の鍵は版 1〜3 では知らない鍵。
    f.set_lock("version = 3\nksn = \"x\"\n");
    assert!(all(&f.check()).contains("E9007"), "{}", all(&f.check()));
    // 型の外れ。
    f.set_lock(&v4.replace("trusted = {}", "trusted = 1"));
    assert!(all(&f.check()).contains("trusted of pl must be a table"), "{}", all(&f.check()));
}

/// 段 3 の鍵 (`ruleset`・`panic_points`・`props`・`api.kir`) と段 2b の後の作業で書き始める鍵は、書かれていれば受ける。
/// 省いたことと空 (`props = []`) は区別したまま正規形に残る。
#[test]
fn reserved_stage3_keys_are_accepted() {
    let f = setup("reserved", false);
    // 今の ksn は段 3 の鍵を書くので、まず外して (省かれた版 4)、予約の形 (空の値・別の hash) で書き直す。`ruleset` は書かれていれば
    // 今の ksn のものと同じでなければならない (違えば E9048) ので、そのまま残す。
    let v4: String = f.lock().lines().filter(|l| !l.starts_with("props = ") && !l.starts_with("kir = ")).map(|l| format!("{}\n", l)).collect();
    let full = v4
        .replace("unsafe_blocks = []\n", "unsafe_blocks = []\npanic_points = 0\nprops = []\n")
        .replace("term = \"total\"\n", "term = \"total\"\nkir = \"sha256:00\"\n");
    assert!(full.contains("term = \"total\"\nkir = "), "{}", full);
    f.set_lock(&full);
    // 予約の形は読める (E9007・E9048・E0020 は出ない)。`kir = "sha256:00"` は今の hash と違うので、段 3 の門 (E9071) だけが止める。
    let o = all(&f.check());
    assert!(o.contains("E9071") && !o.contains("E9007") && !o.contains("E9048") && !o.contains("E0020"), "{}", o);
    assert_eq!(f.ksn(&["fmt"]).status.code(), Some(0));
    assert_eq!(f.lock(), full, "fmt keeps the reserved keys and their empty values");
    // 並びが違えば E0020 (正規形は信頼の変換 3.5 の表の順)。
    let ksn_line = full.lines().nth(1).unwrap().to_string();
    let std_line = full.lines().nth(2).unwrap().to_string();
    f.set_lock(&full.replacen(&format!("{}\n{}\n", ksn_line, std_line), &format!("{}\n{}\n", std_line, ksn_line), 1));
    assert!(all(&f.check()).contains("E0020"), "{}", all(&f.check()));
}

/// L7 (G13): 単相化の後の KIR の支配の検査による停止の判定。再帰・相互再帰・while・loop・recv (待つ操作) は may_diverge、
/// range と Vec の for は total (dyn・extern・join は kir_term.rs の単体の試験)。隠しの `KSN_TERM_STATS` の行で見る。
#[test]
fn term_marks_by_construct() {
    let f = setup("term_kinds", false);
    let src = "fn t.down(n: u64) -> u64 uses [] panics never\n    let mut i = n\n    while i > 0u64 {\n        i = i - 1u64\n    }\n    i\nend t.down\n\nfn t.even(n: u64) -> bool uses [] panics never stack 4096\n    if n == 0u64 {\n        true\n    } else {\n        t.odd((core.num.Wrapping.new(n) - core.num.Wrapping.new(1u64)).get())\n    }\nend t.even\n\nfn t.fact(n: u64) -> u64 uses [] panics never stack 4096\n    if n == 0u64 {\n        1u64\n    } else {\n        let w21 = (core.num.Wrapping.new(n) - core.num.Wrapping.new(1u64)).get()\n        (core.num.Wrapping.new(n) * core.num.Wrapping.new(t.fact(w21))).get()\n    }\nend t.fact\n\nfn t.main() -> () uses [] panics never\n    core.mem.drop(t.sum_range(3u64))\nend t.main\n\nfn t.odd(n: u64) -> bool uses [] panics never stack 4096\n    if n == 0u64 {\n        false\n    } else {\n        t.even((core.num.Wrapping.new(n) - core.num.Wrapping.new(1u64)).get())\n    }\nend t.odd\n\nfn t.recv_one() -> u32 uses [alloc, state] panics never\n    let made = std.sync.channel::<u32, std.alloc.System>(std.alloc.SYSTEM, 1usize)\n    match made {\n        Ok((tx, rx)) => {\n            core.mem.drop(tx.send(5u32))\n            match rx.recv() {\n                Ok(n) => n\n                Err(_) => 0u32\n            }\n        }\n        Err(_) => 0u32\n    }\nend t.recv_one\n\nfn t.spin() -> u64 uses [] panics never\n    let mut i = core.num.Wrapping.new(0u64)\n    loop {\n        i = i + core.num.Wrapping.new(1u64)\n        if i.get() > 10u64 {\n            break\n        }\n    }\n    i.get()\nend t.spin\n\nfn t.sum_range(n: u64) -> u64 uses [] panics never\n    let mut s = core.num.Wrapping.new(0u64)\n    for i in core.iter.range(0u64, n) {\n        s = s + core.num.Wrapping.new(i)\n    }\n    s.get()\nend t.sum_range\n\nfn t.sum_vec(v: std.vec.Vec<u64>) -> u64 uses [] panics never\n    let mut s = core.num.Wrapping.new(0u64)\n    for x in v {\n        s = s + core.num.Wrapping.new(x)\n    }\n    s.get()\nend t.sum_vec\n";
    let d = f.dir.join("t");
    write(&d.join("kasane.toml"), "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n");
    write(&d.join("kasane.lock"), "version = 4\n");
    write(&d.join("src/t.ksn"), src);
    let o = Command::new(env!("CARGO_BIN_EXE_ksn")).arg("check").current_dir(&d).env("KSN_TERM_STATS", "1").env("KSN_CHECK_CACHE", "0").env("KSN_CACHE_DIR", f.dir.join("cache")).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    let term = |k: &str| err.lines().find_map(|l| l.split('\t').collect::<Vec<_>>().get(2..4).filter(|v| v[0] == k).map(|v| v[1].to_string())).unwrap_or_else(|| panic!("{}: {}", k, err));
    for k in ["t.down", "t.spin", "t.fact", "t.even", "t.odd", "t.recv_one"] {
        assert_ne!(term(k), "total", "{}", k);
    }
    assert_eq!(term("t.down"), "loop");
    assert_eq!(term("t.fact"), "recursion");
    assert!(term("t.even").contains("recursion") && term("t.recv_one").contains("wait"), "{}", err);
    for k in ["t.sum_range", "t.sum_vec", "t.main"] {
        assert_eq!(term(k), "total", "{}", k);
    }
}

/// L7 (2.13 の規則 3): dyn のメソッドの呼び出しは、依存の中に impl が無くても (呼び先は根が足しうる) may_diverge。
#[test]
fn lock_term_dyn_call_may_diverge() {
    let src = "trait pl.Run pub\n    fn go(self: &Self) -> u64 uses [] panics never\nend pl.Run\n\nfn pl.call(r: &std.boxed.Box<dyn pl.Run + 'static>) -> u64 uses [] panics never pub\n    r.go()\nend pl.call\n\nfn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n";
    let f = setup_with("term_dyn", false, src);
    let lock = f.lock();
    assert!(lock.contains("fqn = \"pl.call\"\nsig = \"fn pl.call(r: &std.boxed.Box<dyn pl.Run + 'static>) -> u64 uses [] panics never pub\"\nterm = \"may_diverge\"\n"), "{}", lock);
    assert!(lock.contains("fqn = \"pl.one\"\nsig = \"fn pl.one() -> u32 uses [] panics never pub\"\nterm = \"total\"\n"), "{}", lock);
}

const PL_TERM: &str = "fn pl.f(n: u64) -> u64 uses [] panics never pub\n    let mut s = core.num.Wrapping.new(0u64)\n    for i in core.iter.range(0u64, n) {\n        s = s + core.num.Wrapping.new(i)\n    }\n    s.get()\nend pl.f\n\nfn pl.id[T](x: T) -> T uses [] panics never pub\n    x\nend pl.id\n\nfn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n";
const PL_F_WHILE: &str = "fn pl.f(n: u64) -> u64 uses [] panics never pub\n    let mut i = n\n    while i > 0u64 {\n        i = i - 1u64\n    }\n    i\nend pl.f\n";

/// L7: lock の `[[package.api]] term` は総称でない pub の関数だけに書き、依存の total → may_diverge は E9060 (トークンの門)、
/// may_diverge → total は E9062 (名前で通る)。印の無い記録は E9048 で、依存が変わっていなければ `--upgrade` が埋める。
#[test]
fn lock_term_two_directions() {
    let f = setup_with("term_lock", false, PL_TERM);
    let lock = f.lock();
    assert!(lock.contains("fqn = \"pl.f\"\nsig = \"fn pl.f(n: u64) -> u64 uses [] panics never pub\"\nterm = \"total\"\n"), "{}", lock);
    assert!(lock.contains("fqn = \"pl.one\"\nsig = \"fn pl.one() -> u32 uses [] panics never pub\"\nterm = \"total\"\n"), "{}", lock);
    assert!(lock.contains("fqn = \"pl.id\"") && !lock.contains("pl.id[T](x: T) -> T uses [] panics never pub\"\nterm"), "総称の関数は載せない: {}", lock);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // total → may_diverge: 本体だけを while に替える (署名は同じ)。hash の記録を update で直すと E9060 が残る。
    let set_f = |body: &str| {
        let src = PL_TERM.split("\n\nfn pl.id").nth(1).map(|rest| format!("{}\n\nfn pl.id{}", body.trim_end(), rest)).unwrap();
        write(&f.pl().join("src/pl.ksn"), &src);
        assert_eq!(first::update(&|a: &[&str]| f.ksn(a)).status.code(), Some(0));
    };
    set_f(PL_F_WHILE);
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9060") && all(&o).contains("pl.f may now diverge"), "{}", all(&o));
    let o = f.ksn(&["lock", "--accept", "pl"]);
    assert_eq!(o.status.code(), Some(2), "the widening needs the token: {}", all(&o));
    let d = all(&f.ksn(&["lock", "--diff"]));
    let t = d.lines().find_map(|l| l.split('`').find(|s| s.starts_with("ksn lock --accept pl@")).map(|s| s["ksn lock --accept ".len()..].to_string())).unwrap_or_else(|| panic!("no token:\n{}", d));
    assert_eq!(f.ksn(&["lock", "--accept", &t]).status.code(), Some(0));
    assert!(f.lock().contains("fqn = \"pl.f\"\nsig = \"fn pl.f(n: u64) -> u64 uses [] panics never pub\"\nterm = \"may_diverge\"\n"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // may_diverge → total は狭まり (E9062、名前で通る)。
    set_f(PL_TERM.split("\n\nfn pl.id").next().unwrap());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9062") && all(&o).contains("pl.f is now total") && !all(&o).contains("E9060"), "{}", all(&o));
    // 本文が変わったので段 3 の門 (E9071) も掛かり、トークンで通す。
    assert_eq!(f.accept_by_token(), Some(0));
    assert_eq!(f.lock(), lock);
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 印の無い記録 (L7 より前の版 4) は E9048 で止まり、依存が変わっていなければ --upgrade が今の印で埋める。
    f.set_lock(&lock.lines().filter(|l| !l.starts_with("term = ")).map(|l| format!("{}\n", l)).collect::<String>());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("records no term"), "{}", all(&o));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert_eq!(f.lock(), lock);
    // 1 関数ぶんの印の欠けと、total・may_diverge でない値も黙って通さない。
    f.set_lock(&lock.replacen("sig = \"fn pl.f(n: u64) -> u64 uses [] panics never pub\"\nterm = \"total\"\n", "sig = \"fn pl.f(n: u64) -> u64 uses [] panics never pub\"\n", 1));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("no valid term") && all(&o).contains("pl.f"), "{}", all(&o));
    f.set_lock(&lock.replacen("term = \"total\"", "term = \"forever\"", 1));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9021") && all(&o).contains("forever"), "{}", all(&o));
    // 印の無い記録のまま依存が変わったら、update は hash を進めず (E9048)、--upgrade は埋めず、名前だけの承認も拒む (トークンの門だけ)。
    let unmarked: String = lock.lines().filter(|l| !l.starts_with("term = ")).map(|l| format!("{}\n", l)).collect();
    f.set_lock(&unmarked);
    let rest = PL_TERM.split("\n\nfn pl.id").nth(1).unwrap();
    write(&f.pl().join("src/pl.ksn"), &format!("{}\n\nfn pl.id{}", PL_F_WHILE.trim_end(), rest));
    let o = f.ksn(&["update"]);
    assert_eq!(o.status.code(), Some(2), "{}", all(&o));
    assert!(all(&o).contains("E9048") && all(&o).contains("ksn lock --diff"), "{}", all(&o));
    assert_eq!(f.lock(), unmarked);
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert!(!f.lock().contains("term = "), "{}", f.lock());
    for args in [&["lock", "--accept", "pl"][..], &["lock", "--accept", "--all"][..]] {
        assert_eq!(f.ksn(args).status.code(), Some(2), "{:?}", args);
        assert!(!f.lock().contains("term = "), "{:?}: {}", args, f.lock());
    }
    let d = all(&f.ksn(&["lock", "--diff"]));
    assert!(d.contains("E9048") && d.contains("this token is required"), "{}", d);
    let t = d.lines().find_map(|l| l.split('`').find(|s| s.starts_with("ksn lock --accept pl@")).map(|s| s["ksn lock --accept ".len()..].to_string())).unwrap();
    assert_eq!(f.ksn(&["lock", "--accept", &t]).status.code(), Some(0));
    assert!(f.lock().contains("term = \"may_diverge\""), "{}", f.lock());
    assert_eq!(f.ksn(&["update"]).status.code(), Some(0), "{}", all(&f.ksn(&["update"])));
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

const PL_SAY: &str = "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n\nfn pl.say() -> u32 uses [io.console.out] panics may pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n    3u32\nend pl.say\n";

/// L4 (信頼の変換の決定 31): 依存のソースが同じまま記録より狭まったのは精密化で、check は知らせるだけ (門なし) で
/// `ksn lock --upgrade` が書き直す。ソースが同じなのに要承認の葉が見えたのは、葉の表の版上げで初めて見えた葉として
/// 文面を分けた E9060。依存の版上げ (ソースの変更) で狭まったのは今どおり E9062。
#[test]
fn l4_refinement_first_visible_leaves_and_dependency_narrowing() {
    let f = setup_with("l4", false, PL_SAY);
    let lock = f.lock();
    let now = "sig = \"fn pl.say() -> u32 uses [io.console.out] panics may pub\"";
    assert!(lock.contains(now), "{}", lock);
    // 記録が広い (旧い表の親 `io` と性質の葉) → 精密化。
    f.set_lock(&lock.replace(now, "sig = \"fn pl.say() -> u32 uses [io, state] panics may pub\""));
    let o = f.check();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(all(&o).contains("note: pl: effects refined") && !all(&o).contains("E9062"), "{}", all(&o));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert_eq!(f.lock(), lock, "--upgrade records the refinement without a token");
    // 記録に無い要承認の葉がソースの変わらないまま見えた → 文面を分けた E9060 (トークンが要る)。
    f.set_lock(&lock.replace(now, "sig = \"fn pl.say() -> u32 uses [] panics may pub\""));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9060") && all(&o).contains("first visible with the effect table version 2") && all(&o).contains("io.console.out"), "{}", all(&o));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert!(f.lock().contains("uses [] panics may pub"), "--upgrade does not record a gated widening: {}", f.lock());
    assert_eq!(f.ksn(&["lock", "--accept", "pl"]).status.code(), Some(2));
    f.set_lock(&lock);
    // 依存の版上げで狭まった → E9062 (名前だけの承認で通る)。
    write(&f.pl().join("src/pl.ksn"), &PL_SAY.replace("uses [io.console.out] panics may pub\n    core.mem.drop(std.io.print_line(\"x\"))\n    core.check.is_true(true)\n", "uses [] panics never pub\n"));
    assert_eq!(f.ksn(&["update"]).status.code(), Some(0), "{}", all(&f.ksn(&["update"])));
    // update は記録を保って hash を進めるので、記録を取ったときのソースを `recorded_from` に残す。
    assert!(f.lock().contains("recorded_from = \"sha256:"), "{}", f.lock());
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9062") && all(&o).contains("effects narrowed of pl.say"), "{}", all(&o));
    assert_eq!(f.accept_by_token(), Some(0));
    assert!(!f.lock().contains("recorded_from"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
}

/// L5: 前提 (ksn の版・標準ライブラリの hash・葉の表の版) が今と違う lock は E9048 で止まり、依存が変わっていなければ
/// `ksn lock --upgrade` がトークンなしで書き直す。
#[test]
fn l5_other_premises_stop_with_e9048_and_upgrade_rewrites_them() {
    let f = setup("l5prem", false);
    let lock = f.lock();
    for (from, to) in [
        (format!("ksn = \"{}\"", env!("CARGO_PKG_VERSION")), "ksn = \"0.0.9\"".to_string()),
        ("effect_table = 2".to_string(), "effect_table = 1".to_string()),
        // 段 3: `api.kir` の hash の取り方の版を下げる・消す書き換えも、`api.kir` を比べない扱いにはならず E9048 で止まる。
        ("kir_hash = 2".to_string(), "kir_hash = 1".to_string()),
        ("kir_hash = 2\n".to_string(), String::new()),
    ] {
        f.set_lock(&lock.replacen(&from, &to, 1));
        let o = f.check();
        assert_eq!(o.status.code(), Some(1), "{}", all(&o));
        assert!(all(&o).contains("E9048") && all(&o).contains("other premises") && all(&o).contains("ksn lock --upgrade"), "{}", all(&o));
        assert_eq!(f.ksn(&["update"]).status.code(), Some(2), "update stops too");
        assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
        assert_eq!(f.lock(), lock, "{} -> {}", from, to);
    }
    // 記録の鍵の欠けも E9048 で、依存が同じなら --upgrade が埋める。
    let bare: String = lock.lines().filter(|l| !l.starts_with("effects = ")).map(|l| format!("{}\n", l)).collect();
    f.set_lock(&bare);
    assert!(all(&f.check()).contains("pl has no effects"), "{}", all(&f.check()));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert_eq!(f.lock(), lock);
}

/// L5: 根の `[scope]` は lock の最上位の `scope` に写す。広がり (根の追加) は根の名前のトークンの門、狭まりは知らせるだけ。
#[test]
fn l5_widening_the_root_scope_is_gated_and_narrowing_is_not() {
    let f = setup("l5scope", false);
    let toml = fs::read_to_string(f.app().join("kasane.toml")).unwrap();
    let with = |items: &str| toml.replacen("\n[dependencies]", &format!("\n[scope]\n\"io.fs.read\" = [{}]\n\n[dependencies]", items), 1);
    write(&f.app().join("kasane.toml"), &with("\"./data\""));
    let o = f.check();
    assert_eq!(o.status.code(), Some(1), "{}", all(&o));
    assert!(all(&o).contains("E9060") && all(&o).contains("the root [scope] widened since kasane.lock: io.fs.read ./data"), "{}", all(&o));
    assert_eq!(f.ksn(&["lock", "--accept", "app"]).status.code(), Some(2), "the bare name is refused");
    let d = all(&f.ksn(&["lock", "--diff"]));
    let at = d.find("ksn lock --accept app@").unwrap_or_else(|| panic!("{}", d)) + "ksn lock --accept ".len();
    assert_eq!(f.ksn(&["lock", "--accept", &d[at..at + 12]]).status.code(), Some(0));
    assert!(f.lock().contains("scope = { \"io.fs.read\" = [\"./data\"] }"), "{}", f.lock());
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 足す (根の追加) と門、狭める (./data → ./data/in) と知らせるだけ。
    write(&f.app().join("kasane.toml"), &with("\"./data\", \"/etc\""));
    assert!(all(&f.check()).contains("widened since kasane.lock: io.fs.read /etc"), "{}", all(&f.check()));
    write(&f.app().join("kasane.toml"), &with("\"./data/in\""));
    let o = f.check();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert!(all(&o).contains("note: the root [scope] narrowed since kasane.lock: io.fs.read ./data"), "{}", all(&o));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert!(f.lock().contains("scope = { \"io.fs.read\" = [\"./data/in\"] }"), "{}", f.lock());
}

/// 回帰: L5 より前の記録 (full_power・effects・externs・unsafe_blocks の無い版 4) の path 依存のソースが記録の後に変わり、
/// 根の `[scope]` も広がったとき、`--upgrade` は書かず (依存が変わった)、`--accept` も `--upgrade` を求めて拒まれて詰んだ。
/// 今は `--diff` のトークンで `--accept` が通り、承認した依存の hash も今に進む。門 (トークン) は弱めない。
#[test]
fn pre_l5_record_with_changed_source_and_widened_scope_is_accepted_by_token() {
    let f = setup("prel5", false);
    let rec_keys = ["full_power", "effects", "externs", "unsafe_blocks"];
    let stripped: String = f.lock().lines().filter(|l| !rec_keys.iter().any(|k| l.starts_with(&format!("{} = ", k)))).map(|l| format!("{}\n", l)).collect();
    assert_ne!(stripped, f.lock(), "the fixture lock has no L5 record keys to strip");
    f.set_lock(&stripped);
    write(&f.pl().join("src/pl.ksn"), &format!("{}\n\nfn pl.two() -> u32 uses [] panics never\n    2u32\nend pl.two\n", PL.trim_end()));
    let toml = fs::read_to_string(f.app().join("kasane.toml")).unwrap();
    write(&f.app().join("kasane.toml"), &toml.replace("[dependencies]", "[scope]\n\"io.fs.read\" = [\"/usr/share/fonts\"]\n\n[dependencies]"));
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    let d = all(&f.ksn(&["lock", "--diff"]));
    let tok = |name: &str| {
        let at = d.find(&format!("ksn lock --accept {}@", name)).unwrap_or_else(|| panic!("no token for {}: {}", name, d)) + "ksn lock --accept ".len();
        d[at..d[at..].find('`').map_or(d.len(), |e| at + e)].to_string()
    };
    // 名前だけは拒む (門は弱めない)。
    assert_eq!(f.ksn(&["lock", "--accept", "pl", "app"]).status.code(), Some(2));
    let o = f.ksn(&["lock", "--accept", &tok("pl"), &tok("app")]);
    assert_eq!(o.status.code(), Some(0), "{}\n{}", all(&o), d);
    assert!(!all(&o).contains("run `ksn lock --upgrade`"), "{}", all(&o));
    let o = f.check();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
}

/// 依存の pub 関数の `api.kir` の hash は、依存だけを下ろしても、別の型 (String・Vec・HashMap) を多く使う利用側と一緒に下ろしても同じ
/// (型つきの Ptr の区域 `ptr#N` の番号がプログラム全体で採番されても hash に出ない)。本体を変えれば hash は変わる。
#[test]
fn api_kir_hash_is_independent_of_the_program_it_is_lowered_in() {
    const PL_VEC: &str = "fn pl.fill() -> usize uses [alloc] panics never pub\n    let mut v = std.vec.Vec.new()\n    match v.push(3u32) {\n        Ok(_) => ()\n        Err(_) => ()\n    }\n    v.len()\nend pl.fill\n";
    const LIGHT: &str = "fn app.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may\n    let v = pl.fill()\n    core.check.eq(v, 1usize)\n    std.io.print_line(\"ok\")\nend app.main\n";
    const HEAVY: &str = "fn app.main() -> Result<(), std.io.Error> uses [alloc, io.console.out] panics may\n    let mut names: std.vec.Vec<u8> = std.vec.Vec.new()\n    match names.push(7u8) {\n        Ok(_) => ()\n        Err(_) => ()\n    }\n    let mut m: std.collections.HashMap<u8, u32> = std.collections.HashMap.new()\n    match m.insert(1u8, 2u32) {\n        Ok(_) => ()\n        Err(_) => ()\n    }\n    let v = pl.fill()\n    core.check.eq(v, 1usize)\n    std.io.print_line(\"ok\")\nend app.main\n";
    let kir = |f: &Fx| f.lock().lines().skip_while(|l| !l.contains("fqn = \"pl.fill\"")).find(|l| l.starts_with("kir = ")).unwrap_or_else(|| panic!("kir of pl.fill: {}", f.lock())).to_string();
    let light = setup_app("kirhash_l", false, PL_VEC, LIGHT);
    let heavy = setup_app("kirhash_h", false, PL_VEC, HEAVY);
    assert_eq!(kir(&light), kir(&heavy));
    let f = heavy;
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    // 本体が変われば hash も変わる。
    let other = setup_app("kirhash_o", false, &PL_VEC.replace("3u32", "4u32"), HEAVY);
    assert_ne!(kir(&other), kir(&f));
}
