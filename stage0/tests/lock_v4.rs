//! `kasane.lock` 版 4 (信頼の変換 3.5、段 2b の L1): 版 4 の書式と正規形、unsafe のモジュール名の `trusted` への移動、
//! 段 3 の予約の鍵、版 1〜3 の lock の E9048 と `ksn lock --upgrade`。依存は path だけ (git を使わない)。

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

const PL: &str = "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n";
const APP: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console] panics may\n    core.check.eq(pl.one(), 1u32)\n    std.io.print_line(\"ok\")\nend app.main\n";

/// 根 `app` と path の依存 `pl` (`unsafe` が真なら `[unsafe] modules = ["pl"]`)。`ksn update` で lock を書く。
fn setup(name: &str, unsafe_mod: bool) -> Fx {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ksn_lockv4_{}_{}_{}", std::process::id(), name, n));
    let _ = fs::remove_dir_all(&dir);
    let f = Fx { dir };
    let un = if unsafe_mod { "\n[unsafe]\nmodules = [\"pl\"]\n" } else { "" };
    write(&f.pl().join("kasane.toml"), &format!("[package]\nname = \"pl\"\nversion = \"0.1.0\"\nedition = 1\n{}\n[dependencies]\n", un));
    write(&f.pl().join("src/pl.ksnl"), PL);
    write(&f.app().join("kasane.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[dependencies]\npl = { path = \"../pl\" }\n");
    write(&f.app().join("kasane.lock"), "version = 1\n");
    write(&f.app().join("src/app.ksnl"), APP);
    let o = f.ksn(&["update"]);
    assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
    f
}

impl Fx {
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
    assert!(lock.starts_with("version = 4\n\n[[package]]\nname = \"pl\"\nsource = \"path+../pl\"\nhash = \"sha256:"), "{}", lock);
    assert!(lock.contains("deps = []\ntrusted = {}\n[[package.api]]\nfqn = \"pl.one\"\n"), "{}", lock);
    assert!(!lock.contains("unsafe_modules"), "{}", lock);
    // check は lock の正規形も見る (E0020)。ksn fmt も変えない。update をもう一度打っても同じ。
    assert_eq!(f.check().status.code(), Some(0), "{}", all(&f.check()));
    assert_eq!(f.ksn(&["fmt"]).status.code(), Some(0));
    assert_eq!(f.lock(), lock);
    assert_eq!(f.ksn(&["update"]).status.code(), Some(0));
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
    write(&g.app().join("src/app.ksnl"), "fn app.main() -> Result<(), std.io.Error> uses [io.console] panics never\n    std.io.print_line(\"ok\")\nend app.main\n");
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
    assert!(all(&f.ksn(&["lock", "--diff"])).contains("no recorded api"));
    assert_eq!(f.ksn(&["lock", "--accept", "pl"]).status.code(), Some(0));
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
    let v4 = f.lock();
    let full = v4
        .replacen("version = 4\n", "version = 4\nksn = \"b1\"\nstdlib = \"sha256:00\"\neffect_table = 1\nruleset = \"r1\"\n", 1)
        .replace(
            "trusted = {}\n",
            "trusted = {}\nfull_power = []\neffects = [\"alloc\"]\nallow_expand = {}\nexterns = []\nunsafe_blocks = []\npanic_points = 0\nprops = []\n",
        )
        .replace("pub\"\n", "pub\"\nterm = \"total\"\nkir = \"sha256:00\"\n");
    assert!(full.contains("term = \"total\"\nkir = "), "{}", full);
    f.set_lock(&full);
    let o = f.check();
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    assert_eq!(f.ksn(&["fmt"]).status.code(), Some(0));
    assert_eq!(f.lock(), full, "fmt keeps the reserved keys and their empty values");
    // 並びが違えば E0020 (正規形は信頼の変換 3.5 の表の順)。
    f.set_lock(&full.replace("ksn = \"b1\"\nstdlib = \"sha256:00\"\n", "stdlib = \"sha256:00\"\nksn = \"b1\"\n"));
    assert!(all(&f.check()).contains("E0020"), "{}", all(&f.check()));
}
