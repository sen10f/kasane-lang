//! lock 版 4 の段 3 のキーの変化の門 (信頼の変換 3.5、E9071): `api.kir` の hash・`props` の弱まり・`panic_points` の増加は
//! `ksn check` が止め、`ksn lock --diff` が見せ、`--accept <依存>@<トークン>` でだけ通る。強くなる変化は止めない。

#[path = "common/first.rs"]
mod first;
#[path = "common/scratch.rs"]
mod scratch;

use std::fs;
use std::path::PathBuf;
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

fn all(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).replace("\r\n", "\n")
}

const PL: &str = "fn pl.one() -> u32 uses [] panics never pub\n    1u32\nend pl.one\n";
const PL_BODY: &str = "fn pl.one() -> u32 uses [] panics never pub\n    core.mem.drop(0u32)\n    1u32\nend pl.one\n";
const PL_P1: &str = "fn pl.one() -> u32 uses [] panics may pub\n    core.check.eq(1u32, 1u32)\n    1u32\nend pl.one\n";
const PL_P2: &str = "fn pl.one() -> u32 uses [] panics may pub\n    core.check.eq(1u32, 1u32)\n    core.check.eq(2u32, 2u32)\n    1u32\nend pl.one\n";
const APP: &str = "fn app.main() -> Result<(), std.io.Error> uses [io.console.out] panics may\n    core.check.eq(pl.one(), 1u32)\n    std.io.print_line(\"ok\")\nend app.main\n";

fn setup(pl_src: &str) -> Fx {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ksn_lockgate3_{}_{}", std::process::id(), n));
    let _ = fs::remove_dir_all(&dir);
    let f = Fx { dir };
    let w = |p: PathBuf, t: &str| {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap();
    };
    w(f.pl().join("kasane.toml"), "[package]\nname = \"pl\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n");
    w(f.pl().join("src/pl.ksn"), pl_src);
    w(f.app().join("kasane.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"app.main\"\n\n[allow]\npl = [\"io.console.out\"]\n\n[dependencies]\npl = { path = \"../pl\" }\n");
    w(f.app().join("kasane.lock"), "version = 1\n");
    w(f.app().join("src/app.ksn"), APP);
    let o = first::update(&|a: &[&str]| f.ksn(a));
    assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
    let c = f.check();
    assert_eq!(c.status.code(), Some(0), "clean check: {}", all(&c));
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
    fn check(&self) -> Output {
        self.ksn(&["check"])
    }
    fn edit_pl(&self, src: &str) {
        fs::write(self.pl().join("src/pl.ksn"), src).unwrap();
        let o = self.ksn(&["update"]);
        assert_eq!(o.status.code(), Some(0), "update: {}", all(&o));
    }
    /// `--diff` のトークン `pl@<8桁>`。
    fn token(&self) -> String {
        let d = String::from_utf8_lossy(&self.ksn(&["lock", "--diff"]).stdout).to_string();
        let at = d.find("ksn lock --accept pl@").unwrap_or_else(|| panic!("no token:\n{}", d)) + "ksn lock --accept ".len();
        d[at..at + 11].to_string()
    }
    /// check が E9071 で止まる → --diff に出る → 名前だけと --all は拒む → トークンで通り、check が通る。
    fn gate_cycle(&self, what: &str) {
        let c = all(&self.check());
        assert!(c.contains("E9071") && c.contains(what), "check: {}", c);
        let d = String::from_utf8_lossy(&self.ksn(&["lock", "--diff"]).stdout).to_string();
        assert!(d.contains("E9071") && d.contains(what), "diff: {}", d);
        assert_eq!(self.ksn(&["lock", "--accept", "pl"]).status.code(), Some(2));
        assert_eq!(self.ksn(&["lock", "--accept", "--all"]).status.code(), Some(2));
        assert_eq!(self.check().status.code(), Some(1));
        let t = self.token();
        let a = self.ksn(&["lock", "--accept", &t]);
        assert_eq!(a.status.code(), Some(0), "accept: {}", all(&a));
        let c = self.check();
        assert_eq!(c.status.code(), Some(0), "after accept: {}", all(&c));
    }
}

#[test]
fn changed_body_of_a_public_fn_stops_until_accepted() {
    let f = setup(PL);
    f.edit_pl(PL_BODY);
    f.gate_cycle("body of public function pl.one changed");
}

#[test]
fn more_panic_points_stop_until_accepted() {
    let f = setup(PL_P1);
    f.edit_pl(PL_P2);
    f.gate_cycle("panic points of pl.one increased");
}

#[test]
fn weaker_props_stop_until_accepted() {
    let f = setup(PL);
    // 記録を今より強い強さに書き換える = 今は弱まった扱い。
    let lock = f.lock();
    let at = lock.find("strength = {").expect("strength");
    let end = at + lock[at..].find('}').unwrap();
    let stronger = lock[at..end].replace("前段", "検算");
    assert_ne!(&lock[at..end], stronger, "{}", lock);
    fs::write(f.app().join("kasane.lock"), format!("{}{}{}", &lock[..at], stronger, &lock[end..])).unwrap();
    f.gate_cycle("got weaker");
}

/// `api.kir` の hash の取り方の版 (`kir_hash`): 古い版の lock は E9048 で止まり (E9071 で比べない)、依存が変わっていなければ
/// `--upgrade` が門なしに書き直す。版を下げて依存を変えても、`--upgrade` は `api.kir` を黙って書き直さず、E9071 が残る。
#[test]
fn old_kir_hash_version_is_upgraded_only_for_unchanged_dependencies() {
    let f = setup(PL);
    let lock = f.lock();
    assert!(lock.contains("\nkir_hash = 2\n"), "{}", lock);
    // 依存が同じ: 版を下げて hash をでたらめにしても、E9048 → --upgrade で元に戻り、承認は要らない。
    let old = lock.replace("kir_hash = 2", "kir_hash = 1");
    let bogus = old.replacen("kir = \"sha256:", "kir = \"sha256:00", 1);
    fs::write(f.app().join("kasane.lock"), &bogus).unwrap();
    let c = all(&f.check());
    assert!(c.contains("E9048") && c.contains("kir_hash") && !c.contains("E9071"), "{}", c);
    assert_eq!(f.ksn(&["lock", "--upgrade"]).status.code(), Some(0));
    assert_eq!(f.lock(), lock);
    assert_eq!(f.check().status.code(), Some(0));
    // 依存が変わった: 版を下げて update しても、--upgrade は api.kir を書き直さず、E9071 で止まる。
    fs::write(f.app().join("kasane.lock"), &old).unwrap();
    fs::write(f.pl().join("src/pl.ksn"), PL_BODY).unwrap();
    let _ = f.ksn(&["update"]);
    let _ = f.ksn(&["lock", "--upgrade"]);
    let kir = |l: &str| l.lines().find(|x| x.starts_with("kir = ")).unwrap().to_string();
    assert_eq!(kir(&f.lock()), kir(&old), "the recorded api.kir must not be rewritten without the token");
    assert_eq!(f.check().status.code(), Some(1));
    // 人がトークンで承認するまで通らない。
    let _ = f.ksn(&["update"]);
    let d = String::from_utf8_lossy(&f.ksn(&["lock", "--diff"]).stdout).to_string();
    if let Some(at) = d.find("ksn lock --accept pl@") {
        let t = d[at + "ksn lock --accept ".len()..][..11].to_string();
        assert_eq!(f.ksn(&["lock", "--accept", &t]).status.code(), Some(0), "{}", d);
        assert_ne!(kir(&f.lock()), kir(&old));
    }
}

/// 穴: `ksn update` が hash を進めたあとの `ksn lock --upgrade` が、同じ版の `api.kir`・増えた `panic_points` を「依存が変わっていない」として
/// 書き直し、E9071 を承認なしに消していた。upgrade は記録を保ち、E9071 が残って accept で通る。
#[test]
fn upgrade_after_update_keeps_e9071_until_accepted() {
    for (before, after, what) in [(PL, PL_BODY, "body of public function pl.one changed"), (PL_P1, PL_P2, "panic points of pl.one increased")] {
        let f = setup(before);
        let recorded = f.lock();
        f.edit_pl(after);
        assert!(all(&f.check()).contains("E9071"));
        let _ = f.ksn(&["lock", "--upgrade"]);
        let rec = |l: &str| l.lines().filter(|x| x.starts_with("kir = ") || x.contains("panic_points")).map(String::from).collect::<Vec<_>>();
        assert_eq!(rec(&f.lock()), rec(&recorded), "--upgrade must not rewrite gated records");
        f.gate_cycle(what);
    }
}

#[test]
fn stronger_changes_do_not_stop() {
    let f = setup(PL_P2);
    // 記録の強さが今より低く、前提が今より多い = 今は強まった。
    let lock = f.lock();
    let weak = lock.replace("前段", "未").replace("assumptions = []", "assumptions = [\"extern pl.gone\"]");
    fs::write(f.app().join("kasane.lock"), weak).unwrap();
    let c = f.check();
    assert_eq!(c.status.code(), Some(0), "{}", all(&c));
    // panic の点が減る (本文も変わるので E9071 の本文の変化は出るが、点の増加は出ない)。
    f.edit_pl(PL_P1);
    let c = all(&f.check());
    assert!(c.contains("body of public function pl.one changed") && !c.contains("panic points"), "{}", c);
}
