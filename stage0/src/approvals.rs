//! root の持ち物の承認の記録 (信頼の変換 段 1a の G4、decisions/README.md の 4 章 2026-12-04「人の承認を AI が代わりに打てない形」)。
//! リポジトリの `kasane.toml`・`kasane.lock` と `ksn lock --accept` は AI が書け・打てるので、それだけでは人の承認と数えない。
//! 枠 `/etc/ksn/policy.toml` (G3 と同じ確かめ方) に `approvals = "root"` があるときだけ有効で、門に掛かる承認 (G1 のトークンの
//! 承認と G2 の `[trusted]` の hash) は、人が `sudo ksn approve` で `/etc/ksn/approvals/` に書いた記録でしか効かない。
//! 記録は根のパッケージの正規の絶対パスの sha256 の先頭 16 桁の名前のファイルで、依存ごとに承認した時点の lock の項目と
//! 根の `[trusted]` の面の hash を持つ。読む前の確かめは枠と同じ (O_NOFOLLOW の fd の持ち主と権、親のディレクトリ)。
//! 満たさない記録は無いものとして警告を 1 行出す (fail-closed)。製品の ksn に、枠のほかから有効・無効を切り替える道は無い。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::lockapi::{compare, lock_marks, read_api, read_terms};
use crate::policy::Trusted;
use crate::project::Package;

pub const DIR: &str = "/etc/ksn/approvals";

/// 依存の承認済みの状態: lock の項目 (`[[package]]` の表) と根の `[trusted]` の面の hash (項目 → hash)。
#[derive(Clone)]
pub struct Entry {
    pub lock: toml::Value,
    pub trusted: BTreeMap<String, String>,
}

#[derive(Clone)]
pub struct Record {
    /// 根のパッケージの正規の絶対パス。
    pub root: String,
    pub deps: BTreeMap<String, Entry>,
    /// 人が承認した根の `[scope]` (lock の `scope` と同じ形)。無ければ空の範囲を承認したものと扱う。
    pub scope: Option<toml::Value>,
}

/// G4 が有効か (枠に `approvals = "root"`)。
pub fn enabled() -> bool {
    crate::policy::get().is_some_and(|p| p.approvals_root)
}

/// (記録の置き場, 記録と置き場の持ち主の uid, 確かめる親の段数)。
/// 隠しの切り替え (試験用。配布の release ビルドでは効かない: debug か feature `test-hooks` のときだけ): `KSN_TEST_APPROVALS`
/// で置き場を差し替え、持ち主 (と `ksn approve` に要る実効 uid) を今の利用者、確かめる親を置き場だけにする。
#[cfg(target_os = "linux")]
fn place() -> (PathBuf, u32, usize) {
    let test = if cfg!(any(debug_assertions, feature = "test-hooks")) { std::env::var_os("KSN_TEST_APPROVALS") } else { None };
    match test {
        Some(d) => (PathBuf::from(d), unsafe { libc::getuid() }, 1),
        None => (PathBuf::from(DIR), 0, 3),
    }
}

#[cfg(not(target_os = "linux"))]
fn place() -> (PathBuf, u32, usize) {
    (PathBuf::from(DIR), 0, 3)
}

/// `ksn approve` を打てるか: 実効 uid が記録の持ち主 (root) であること。
pub fn may_approve(euid: u32, owner: u32) -> Result<(), String> {
    if euid == owner {
        return Ok(());
    }
    let who = if owner == 0 { "root".to_string() } else { format!("uid {}", owner) };
    Err(format!("it must run as {} (`sudo ksn approve ...`): the record is written where only root can write, so an account without sudo (the AI's) cannot approve", who))
}

#[cfg(target_os = "linux")]
pub fn may_approve_now() -> Result<(), String> {
    may_approve(unsafe { libc::geteuid() }, place().1)
}

#[cfg(not(target_os = "linux"))]
pub fn may_approve_now() -> Result<(), String> {
    Err("the approval record is only on Linux".into())
}

fn canon(root: &Path) -> String {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()).display().to_string()
}

/// 記録のファイルの名前: 根の正規の絶対パスの sha256 の先頭 16 桁。
pub fn record_name(canon_root: &str) -> String {
    use sha2::{Digest, Sha256};
    let h: String = Sha256::digest(canon_root.as_bytes()).iter().take(8).map(|b| format!("{:02x}", b)).collect();
    format!("{}.toml", h)
}

pub fn record_path(root: &Path) -> PathBuf {
    place().0.join(record_name(&canon(root)))
}

/// 根の記録 (無い・守りが足りない・壊れているなら `None`。後の 2 つは警告を 1 回だけ出す)。
pub fn read(root: &Path) -> Option<&'static Record> {
    static R: OnceLock<Option<Record>> = OnceLock::new();
    R.get_or_init(|| match load(root) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ksn: warning: the approval record {} is ignored: {}", record_path(root).display(), e);
            None
        }
    })
    .as_ref()
}

#[cfg(target_os = "linux")]
fn load(root: &Path) -> Result<Option<Record>, String> {
    let (dir, owner, depth) = place();
    let c = canon(root);
    match crate::policy::read_guarded(&dir.join(record_name(&c)), owner, depth)? {
        Some(text) => parse(&text, &c).map(Some),
        None => Ok(None),
    }
}

#[cfg(not(target_os = "linux"))]
fn load(_: &Path) -> Result<Option<Record>, String> {
    Ok(None)
}

/// 記録の本文: `root = "<正規の絶対パス>"` と、依存ごとの `[deps.<名前>]` の `trusted` (項目 = hash) と `lock` (lock の項目の写し)。
pub fn parse(text: &str, root: &str) -> Result<Record, String> {
    let v: toml::Value = text.parse().map_err(|e| format!("invalid TOML: {}", e))?;
    let r = v.get("root").and_then(|r| r.as_str()).ok_or("it has no `root`")?;
    if r != root {
        return Err(format!("it is for {}, not {}", r, root));
    }
    let mut deps = BTreeMap::new();
    for (n, e) in v.get("deps").and_then(|d| d.as_table()).into_iter().flatten() {
        let lock = e.get("lock").cloned().unwrap_or_else(|| toml::Value::Table(Default::default()));
        let trusted = e.get("trusted").and_then(|t| t.as_table()).map(|t| t.iter().filter_map(|(k, h)| Some((k.clone(), h.as_str()?.to_string()))).collect()).unwrap_or_default();
        deps.insert(n.clone(), Entry { lock, trusted });
    }
    Ok(Record { root: r.to_string(), deps, scope: v.get("scope").cloned() })
}

pub fn render(rec: &Record) -> String {
    use toml::Value::{String as S, Table as T};
    let mut deps = toml::map::Map::new();
    for (n, e) in &rec.deps {
        let mut t = toml::map::Map::new();
        t.insert("trusted".into(), T(e.trusted.iter().map(|(k, h)| (k.clone(), S(h.clone()))).collect()));
        t.insert("lock".into(), e.lock.clone());
        deps.insert(n.clone(), T(t));
    }
    let mut top = toml::map::Map::new();
    top.insert("root".into(), S(rec.root.clone()));
    top.insert("deps".into(), T(deps));
    if let Some(s) = &rec.scope {
        top.insert("scope".into(), s.clone());
    }
    toml::to_string(&T(top)).unwrap_or_default()
}

/// 依存 `names` の今の状態 (lock の項目と根の `[trusted]` の面の hash) を記録に書く。`fresh` なら前の記録を捨てる (`--baseline`)。
/// `names` に根の名前 `root_name` があるか `fresh` なら、根の `[scope]` (`scope`) も記録する (L5 の広がりの承認)。
/// 書くのは root の持ち物・0644 の一時ファイルからの rename。
#[allow(clippy::too_many_arguments)]
pub fn record(root: &Path, trusted: &Trusted, lock: &HashMap<String, toml::Value>, names: &[String], fresh: bool, root_name: &str, scope: toml::Value) -> Result<PathBuf, String> {
    let c = canon(root);
    let mut rec = match (fresh, read(root)) {
        (false, Some(r)) => r.clone(),
        _ => Record { root: c.clone(), deps: BTreeMap::new(), scope: None },
    };
    if fresh || names.iter().any(|n| n == root_name) {
        rec.scope = Some(scope);
    }
    for n in names.iter().filter(|n| *n != root_name) {
        let lock = lock.get(n).cloned().unwrap_or_else(|| toml::Value::Table(Default::default()));
        let trusted = trusted.get(n).into_iter().flatten().filter_map(|(k, h)| Some((k.clone(), h.clone()?))).collect();
        rec.deps.insert(n.clone(), Entry { lock, trusted });
    }
    write(&rec)
}

#[cfg(target_os = "linux")]
fn write(rec: &Record) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    let dir = place().0;
    std::fs::DirBuilder::new().recursive(true).mode(0o755).create(&dir).map_err(|e| format!("cannot create {}: {}", dir.display(), e))?;
    let name = record_name(&rec.root);
    let (path, tmp) = (dir.join(&name), dir.join(format!(".{}.tmp{}", name, std::process::id())));
    let _ = std::fs::remove_file(&tmp);
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).custom_flags(libc::O_NOFOLLOW).open(&tmp)?;
        f.write_all(render(rec).as_bytes())?;
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        f.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    res.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot write {}: {}", path.display(), e)
    })?;
    Ok(path)
}

#[cfg(not(target_os = "linux"))]
fn write(_: &Record) -> Result<PathBuf, String> {
    Err("the approval record is only on Linux".into())
}

/// 承認した面の中身の置き場 (`<記録の置き場>/surfaces/<hash の 16 進>.surface`)。`ksn lock --diff` と `sudo ksn approve` が
/// 承認の記録の hash の中身と今の中身の差を出すのに使う (project::stored_surface。読むときに hash と照らす)。
pub fn surfaces_dir() -> PathBuf {
    place().0.join("surfaces")
}

/// 承認した面の中身 (hash, 部品の連結) を置き場に書く (root の持ち物・0644、一時ファイルからの rename)。
/// 書けなくても承認は壊さない (差分の表示が全文に落ちるだけ)。
#[cfg(target_os = "linux")]
pub fn store_surfaces(items: &[(String, Vec<u8>)]) {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = surfaces_dir();
    if std::fs::DirBuilder::new().recursive(true).mode(0o755).create(&dir).is_err() {
        return;
    }
    for (h, s) in items {
        let Some(hex) = h.strip_prefix("sha256:") else { continue };
        let (path, tmp) = (dir.join(format!("{}.surface", hex)), dir.join(format!(".{}.tmp{}", hex, std::process::id())));
        let _ = std::fs::remove_file(&tmp);
        let ok = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).custom_flags(libc::O_NOFOLLOW).open(&tmp).and_then(|mut f| {
            f.write_all(s)?;
            // umask に関わらず利用者も読めるように (記録と同じ 0644)。
            f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644))
        }).and_then(|_| std::fs::rename(&tmp, &path));
        if ok.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn store_surfaces(_: &[(String, Vec<u8>)]) {}

/// `sudo` で書いた kasane.toml・kasane.lock を、根のディレクトリの持ち主に戻す (人が続けて編集できるように)。
#[cfg(target_os = "linux")]
pub fn give_back(root: &Path) {
    use std::os::unix::fs::MetadataExt;
    if let Ok(m) = std::fs::metadata(root) {
        for f in ["kasane.toml", "kasane.lock"] {
            let _ = std::os::unix::fs::chown(root.join(f), Some(m.uid()), Some(m.gid()));
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub fn give_back(_: &Path) {}

/// 根の `[trusted]` に無く、枠 (G3) が覆う依存 (根と依存の効果と全権の面の hash がすべて枠の中のとき)。記録の無いこれらの依存は
/// G4 でも止めない (枠による承認)。覆わない依存は記録が無ければ止める (手順書 G4 の「基準」)。
pub fn by_policy(root: &Package, deps: &[Package]) -> BTreeSet<String> {
    let human = crate::project::trusted_of(&root.manifest);
    match crate::policy::get() {
        Some(p) if crate::policy::outside(p, root, deps).is_empty() => deps.iter().map(|d| d.name.clone()).filter(|n| !human.contains_key(n)).collect(),
        _ => BTreeSet::new(),
    }
}

/// 依存 `name` の、記録の承認済みの状態から今 (`lock` の項目と根の `trusted` の面の hash) への門に掛かる差 (G1 と同じ判定:
/// lock の記録の広がり E9060、`[trusted]` の面の hash の食い違い、全権の印と経由の増加)。狭まりは数えない。記録の無い依存は
/// それだけで差とする (記録に無い依存の lock は AI が書けるので、後の広がりを比べる元にならない)。
pub fn gate(rec: Option<&Record>, name: &str, lock: &HashMap<String, toml::Value>, trusted: &Trusted) -> Vec<String> {
    let r = rec.and_then(|r| r.deps.get(name));
    let mut out = vec![];
    if r.is_none() {
        out.push(format!("{}: the dependency is not in the approval record", name));
    }
    match (r.and_then(|e| read_api(&e.lock)), lock.get(name).and_then(read_api)) {
        (Some((oa, ou, on)), Some((a, u, n))) => {
            // L4: 記録と lock の hash が同じなら、表の版上げで初めて見えた葉 (文面を分けた E9060) として数える。
            let same = r.and_then(|e| crate::lockapi::recorded_source(&e.lock)).is_some_and(|h| lock.get(name).and_then(crate::lockapi::recorded_source) == Some(h));
            // compare の案内 (`ksn lock --accept`) は G4 では効かないので落とし、差の本文だけを残す。
            out.extend(compare(name, &oa, &ou, &a, &u, &on, &n, same).into_iter().filter(|(c, _)| c == "E9060").map(|(_, m)| match m.find("; a person reviews") {
                Some(i) => format!("{}{}", &m[..i], m[i..].find('\n').map_or("", |j| &m[i + j..])),
                None => m,
            }));
        }
        (Some(_), None) => out.push(format!("{}: kasane.lock lost the recorded api of the dependency", name)),
        _ => {}
    }
    // L7: 停止の印も記録と比べる (lock の `term` を書き換えた total → may_diverge と、lock の api に残る関数の印の欠けは門)。
    if let (Some(e), Some(l)) = (r, lock.get(name)) {
        // L5: 関数単位の全権の印 (lock の `full_power.fns`) も記録と比べる (lock を手で書き換えて check の門を越えない)。
        let more = crate::lockapi::new_full_power_fns(&crate::lockapi::read_recs(&e.lock), &crate::lockapi::read_recs(l));
        if !more.is_empty() {
            out.push(format!("{}: public functions reaching full power ({}) are not in the record", name, more.join(", ")));
        }
        // 段 3: `api.kir`・`props`・`panic_points` の弱まり (E9071) も記録と比べる。`sudo ksn approve` で受けた承認は記録に載る。
        // 取り方の版は記録の写しに無いので、版の違う lock は E9048 が先に止める前提で、ここでは常に比べる。
        let (_, gate_hint) = crate::lockapi::accept_hints(name);
        for (_, m) in crate::lockapi::stage3_gate(name, &crate::lockapi::read_recs(&e.lock), &crate::lockapi::read_recs(l), true) {
            out.push(m.replace(&gate_hint, ""));
        }
        let (rt, lt) = (read_terms(&e.lock), read_terms(l));
        let api = read_api(l).map(|a| a.0).unwrap_or_default();
        for (f, t) in &rt {
            match lt.get(f) {
                None if api.iter().any(|(k, _)| k == f) => out.push(format!("{}: kasane.lock lost the recorded term of {}", name, f)),
                Some(x) if t == "total" && x != "total" => out.push(format!("{}: {} may diverge in kasane.lock but the record has total (G13)", name, f)),
                _ => {}
            }
        }
    }
    for (item, h) in trusted.get(name).into_iter().flatten() {
        if let Some(h) = h {
            if r.and_then(|e| e.trusted.get(item)) != Some(h) {
                out.push(format!("{}: the {} approval {} in the root [trusted] is not in the record", name, item, h));
            }
        }
    }
    let rec_lock: HashMap<String, toml::Value> = rec.map(|r| r.deps.iter().map(|(n, e)| (n.clone(), e.lock.clone())).collect()).unwrap_or_default();
    let (ow, ov) = lock_marks(&rec_lock).remove(name).unwrap_or_default();
    if let Some((w, v)) = lock_marks(lock).remove(name) {
        let more: Vec<&str> = w.into_iter().filter(|x| !ow.contains(x)).collect();
        if !more.is_empty() {
            out.push(format!("{}: full power ({}) is not in the record", name, more.join(", ")));
        }
        let more: Vec<String> = v.into_iter().filter(|x| !ov.contains(x)).collect();
        if !more.is_empty() {
            out.push(format!("{}: depending on full-power packages ({}) is not in the record", name, more.join(", ")));
        }
    }
    out
}

/// G4 が有効なとき、check・build・run・test が E9064 で止める依存の文面。
pub fn check(root: &Package, deps: &[Package], lock: &HashMap<String, toml::Value>) -> Vec<String> {
    if !enabled() {
        return vec![];
    }
    let rec = read(&root.root);
    let trusted = crate::project::trusted_of(&root.manifest);
    let free = by_policy(root, deps);
    let mut out = vec![];
    for d in deps {
        if !rec.is_some_and(|r| r.deps.contains_key(&d.name)) && free.contains(&d.name) {
            continue;
        }
        let g = gate(rec, &d.name, lock, &trusted);
        if g.is_empty() {
            continue;
        }
        let none = if rec.is_none() { "; there is no record yet: after reviewing the current kasane.lock and [trusted], a person runs `sudo ksn approve --baseline`" } else { "" };
        out.push(format!(
            "the approval of dependency `{}` is not in the root-owned approval record {} (G4 is on: /etc/ksn/policy.toml has approvals = \"root\")\n   {}\n   = a person reviews it with `ksn lock --diff` and approves it with `sudo ksn approve {}@<token>` (`ksn lock --accept` and edits to kasane.lock or [trusted] do not count){}",
            d.name,
            record_path(&root.root).display(),
            g.join("\n   "),
            d.name,
            none
        ));
    }
    // L5: 根の `[scope]` の広がりも記録と比べる (kasane.toml と lock の `scope` を両方書き換えても越えない)。
    let (wider, _) = crate::allow_scope::scope_diff(&crate::allow_scope::scope_of_lock(rec.and_then(|r| r.scope.as_ref())), &crate::allow_scope::scope_of(&root.manifest));
    if !wider.is_empty() {
        out.push(format!(
            "the root [scope] of `{}` is wider than the root-owned approval record {} (G4 is on: /etc/ksn/policy.toml has approvals = \"root\")\n   widened: {}\n   = a person reviews it with `ksn lock --diff` and approves it with `sudo ksn approve {}@<token>`, or, when kasane.lock already has this [scope] so `ksn lock --diff` shows no token, with `sudo ksn approve --baseline` (`ksn lock --accept` and edits to kasane.toml or kasane.lock do not count)",
            root.name,
            record_path(&root.root).display(),
            wider.join("; "),
            root.name
        ));
    }
    out
}

/// check の要約の 1 行: G4 が無効で、根の `[trusted]` に人の承認 (hash) があるとき。
pub fn off_note(root: &Package) -> Option<String> {
    if enabled() || !crate::project::trusted_of(&root.manifest).values().flat_map(|t| t.values()).any(|h| h.is_some()) {
        return None;
    }
    Some("note: person approvals ([trusted] and kasane.lock) can be forged by the AI's hand (G4 is off: a person enables it with approvals = \"root\" in /etc/ksn/policy.toml and approves with `sudo ksn approve`)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ksn approve` は実効 uid が root (記録の持ち主) のときだけ (試験の中では root になれないので、uid を引数で渡す)。
    #[test]
    fn g4_approve_needs_the_record_owner_uid() {
        assert!(may_approve(0, 0).is_ok());
        assert!(may_approve(1000, 0).unwrap_err().contains("must run as root"));
        assert!(may_approve(1000, 1000).is_ok());
    }

    /// 記録と置き場の持ち主と書き込みの権 (`/etc/ksn/approvals` と `/etc/ksn`・`/etc` まで)。
    #[test]
    fn g4_record_must_be_root_owned_and_not_group_or_other_writable() {
        let chain = |file: u32, dir: u32, owner: u32| {
            vec![("/etc/ksn/approvals/x.toml".to_string(), owner, file), ("/etc/ksn/approvals".to_string(), 0, dir), ("/etc/ksn".to_string(), 0, 0o40755), ("/etc".to_string(), 0, 0o40755)]
        };
        assert_eq!(crate::policy::unguarded(&chain(0o100644, 0o40755, 0), 0), None);
        assert!(crate::policy::unguarded(&chain(0o100664, 0o40755, 0), 0).unwrap().contains("x.toml is writable"));
        assert!(crate::policy::unguarded(&chain(0o100644, 0o40775, 0), 0).unwrap().contains("/etc/ksn/approvals is writable"));
        assert!(crate::policy::unguarded(&chain(0o100644, 0o40755, 1000), 0).unwrap().contains("x.toml is not owned by root"));
        assert_eq!(record_name("/home/u/p").len(), 16 + ".toml".len());
    }

    fn entry(api: &str) -> toml::Value {
        format!("name = \"dep\"\ndeps = []\nunsafe_modules = []\n{}", api).parse().unwrap()
    }

    /// 記録からの広がり・`[trusted]` の hash の食い違い・全権の印の増加は門に掛かり、狭まりと記録どおりは掛からない。記録は書式の往復で保つ。
    #[test]
    fn g4_gate_compares_the_record_with_the_lock_and_trusted() {
        let narrow = entry("[[api]]\nfqn = \"dep.f\"\nsig = \"fn dep.f() -> () uses [] panics never pub\"\n");
        let wide = entry("[[api]]\nfqn = \"dep.f\"\nsig = \"fn dep.f() -> () uses [io.fs] panics never pub\"\n");
        let rec = Record { root: "/p".into(), deps: [("dep".to_string(), Entry { lock: wide.clone(), trusted: [("unsafe".to_string(), "sha256:aa".to_string())].into() })].into(), scope: None };
        let rec = parse(&render(&rec), "/p").unwrap();
        assert!(parse(&render(&rec), "/q").is_err());
        let lock = |e: &toml::Value| -> HashMap<String, toml::Value> { [("dep".to_string(), e.clone())].into() };
        let tr = |h: &str| -> Trusted { [("dep".to_string(), [("unsafe".to_string(), Some(h.to_string()))].into())].into() };
        assert!(gate(Some(&rec), "dep", &lock(&wide), &tr("sha256:aa")).is_empty());
        assert!(gate(Some(&rec), "dep", &lock(&narrow), &Trusted::new()).is_empty());
        let rec2 = Record { root: "/p".into(), deps: [("dep".to_string(), Entry { lock: narrow.clone(), trusted: BTreeMap::new() })].into(), scope: None };
        let g = gate(Some(&rec2), "dep", &lock(&wide), &Trusted::new());
        assert!(g.len() == 1 && g[0].contains("effects widened") && !g[0].contains("ksn lock --accept"), "{:?}", g);
        assert!(gate(Some(&rec), "dep", &lock(&wide), &tr("sha256:bb"))[0].contains("unsafe approval sha256:bb"));
        let mut full = entry("");
        full.as_table_mut().unwrap().insert("unsafe_modules".into(), toml::Value::Array(vec!["dep.raw".into()]));
        let g = gate(Some(&rec2), "dep", &lock(&full), &Trusted::new());
        assert!(g.iter().any(|m| m.contains("full power (unsafe)")), "{:?}", g);
        assert!(gate(None, "dep", &lock(&narrow), &Trusted::new()).iter().any(|m| m.contains("not in the approval record")));
        // L5: lock の `full_power.fns` に記録に無い関数を足しても門。
        let mut fns = narrow.clone();
        fns.as_table_mut().unwrap().insert("full_power".into(), "why = []\nfns = [\"dep.f\"]".parse::<toml::Value>().unwrap());
        let g = gate(Some(&rec2), "dep", &lock(&fns), &Trusted::new());
        assert!(g.iter().any(|m| m.contains("public functions reaching full power (dep.f) are not in the record")), "{:?}", g);
        let rec3 = Record { scope: Some("x = 1".parse().unwrap()), ..rec2.clone() };
        assert!(parse(&render(&rec3), "/p").unwrap().scope.is_some());
        assert!(gate(Some(&rec), "dep2", &lock(&narrow), &Trusted::new()).iter().any(|m| m.contains("not in the approval record")));
    }

    /// L7: 停止の印も記録と比べる。lock の `term` を total から may_diverge に書き換えた・消したものは門に掛かり、逆向きは掛からない。
    #[test]
    fn g4_gate_compares_the_terms() {
        let with = |t: &str| entry(&format!("[[api]]\nfqn = \"dep.f\"\nsig = \"fn dep.f() -> () uses [] panics never pub\"\n{}", t));
        let rec = |e: &toml::Value| Record { root: "/p".into(), deps: [("dep".to_string(), Entry { lock: e.clone(), trusted: BTreeMap::new() })].into(), scope: None };
        let lock = |e: &toml::Value| -> HashMap<String, toml::Value> { [("dep".to_string(), e.clone())].into() };
        let (total, div, none) = (with("term = \"total\"\n"), with("term = \"may_diverge\"\n"), with(""));
        assert!(gate(Some(&rec(&total)), "dep", &lock(&total), &Trusted::new()).is_empty());
        assert!(gate(Some(&rec(&div)), "dep", &lock(&total), &Trusted::new()).is_empty());
        let g = gate(Some(&rec(&total)), "dep", &lock(&div), &Trusted::new());
        assert!(g.len() == 1 && g[0].contains("dep.f may diverge"), "{:?}", g);
        let g = gate(Some(&rec(&div)), "dep", &lock(&none), &Trusted::new());
        assert!(g.len() == 1 && g[0].contains("lost the recorded term of dep.f"), "{:?}", g);
    }
}
