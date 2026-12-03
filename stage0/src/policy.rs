//! 枠 (人が置く全体の許可) による承認 (信頼の変換 段 1a の G3、decisions/README.md の 4 章「承認と使い捨てのスクリプト (枠)」)。
//! 枠は `/etc/ksn/policy.toml` の 1 か所だけ (環境変数・`~/.config`・パッケージの中からの上書きは作らない。Linux 以外では無い)。
//! 読む前にファイルと `/etc/ksn`・`/etc` が root の持ち物で group と other に書き込みの権が無いことを確かめ、満たさなければ
//! 枠を無いものとして警告を 1 行出す (fail-closed)。書式は最小: 効果の上限 `effects` と、`[trusted]` なしで使ってよい全権の依存
//! (根の `[trusted]` と同じ形の `[trusted]`)。根と依存の効果・使う全権の依存の面の hash がすべて枠の中なら、根の `[trusted]` に
//! 項目の無い依存を承認済みと扱う。判定は検査のたびに計算し直す。人が `[trusted]` に書いた依存 (失効・承認待ちを含む) には
//! 枠を効かせない (人の承認からの広がりは枠の中でも門 (E9063・lock の E9060) に掛ける)。
//! `approvals = "root"` は G4 (root の持ち物の承認の記録、approvals.rs) を有効にする。

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::project::Package;

pub type Trusted = BTreeMap<String, BTreeMap<String, Option<String>>>;

pub const PATH: &str = "/etc/ksn/policy.toml";

pub struct Policy {
    /// 枠の本文の hash (`sha256:<64 桁>`)。承認が枠によることの表示に使う。
    pub hash: String,
    effects: Vec<String>,
    trusted: Trusted,
    /// `approvals = "root"`: 門に掛かる承認を root の持ち物の承認の記録でしか効かせない (G4、approvals.rs)。
    pub approvals_root: bool,
}

/// 枠 (無い・読めない・守りが足りないなら `None`。最後の 2 つは警告を 1 回だけ出す)。
pub fn get() -> Option<&'static Policy> {
    static P: OnceLock<Option<Policy>> = OnceLock::new();
    P.get_or_init(|| match load() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("ksn: warning: the policy {} is ignored: {}", PATH, e);
            None
        }
    })
    .as_ref()
}

#[cfg(target_os = "linux")]
fn load() -> Result<Option<Policy>, String> {
    use std::path::Path;
    // 隠しの切り替え (試験用。配布の release ビルドでは効かない: debug か feature `test-hooks` のときだけ): 枠の場所を差し替え、
    // 持ち主を root ではなく今の利用者、確かめる親をファイルの親だけにする (試験の中では root の持ち物を作れない)。
    let test = if cfg!(any(debug_assertions, feature = "test-hooks")) { std::env::var_os("KSN_TEST_POLICY") } else { None };
    let (path, owner, depth) = match &test {
        Some(p) => (Path::new(p).to_path_buf(), unsafe { libc::getuid() }, 1),
        None => (Path::new(PATH).to_path_buf(), 0, 2),
    };
    match read_guarded(&path, owner, depth)? {
        Some(text) => parse(&text).map(Some),
        None => Ok(None),
    }
}

#[cfg(not(target_os = "linux"))]
fn load() -> Result<Option<Policy>, String> {
    Ok(None)
}

/// 持ち主が `owner` で group と other が書けないファイル (と親のディレクトリ `depth` 段) の本文。無ければ `None`。
/// シンボリックリンクは辿らない (指す先の持ち主と親を確かめられない)。開いた fd の持ち主と権を見て、同じ fd から読む。
/// 枠 (G3) と承認の記録 (G4) が使う。
#[cfg(target_os = "linux")]
pub fn read_guarded(path: &std::path::Path, owner: u32, depth: usize) -> Result<Option<String>, String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let mut f = match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot open it: {}", e)),
    };
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() {
        return Err("it is not a regular file".into());
    }
    let mut chain = vec![(path.display().to_string(), m.uid(), m.mode())];
    for dir in path.ancestors().skip(1).take(depth) {
        let d = std::fs::symlink_metadata(dir).map_err(|e| format!("cannot stat {}: {}", dir.display(), e))?;
        chain.push((dir.display().to_string(), d.uid(), d.mode()));
    }
    unguarded(&chain, owner).map_or(Ok(()), Err)?;
    let mut text = String::new();
    f.read_to_string(&mut text).map_err(|e| format!("cannot read it: {}", e))?;
    Ok(Some(text))
}

/// 枠のファイルと親のディレクトリ (道, 持ち主の uid, mode) のうち、守りが足りないもの (持ち主が `owner` でない・group か
/// other が書ける) の理由。足りていれば `None`。
pub fn unguarded(chain: &[(String, u32, u32)], owner: u32) -> Option<String> {
    chain.iter().find_map(|(p, uid, mode)| {
        if *uid != owner {
            Some(format!("{} is not owned by {}", p, if owner == 0 { "root".to_string() } else { format!("uid {}", owner) }))
        } else if mode & 0o022 != 0 {
            Some(format!("{} is writable by its group or others", p))
        } else {
            None
        }
    })
}

/// 枠の本文を読む。字句と正規形の検査は kasane.toml と同じ tomlstrict に掛け、キーは `effects` (効果の名前の配列) と
/// `[trusted]` (依存名 = { link・native・unsafe = { hash = "sha256:…" } }) だけを受ける。外れたら枠ごと無いものとする。
pub fn parse(text: &str) -> Result<Policy, String> {
    if let Some(f) = crate::tomlstrict::analyze(crate::tomlstrict::Kind::Manifest, text).findings.first() {
        return Err(format!("{} at line {}: {}", f.code, f.line, f.msg));
    }
    let v: toml::Value = text.parse().map_err(|e| format!("invalid TOML: {}", e))?;
    let t = v.as_table().ok_or("not a table")?;
    if let Some(k) = t.keys().find(|k| !matches!(k.as_str(), "effects" | "trusted" | "approvals")) {
        return Err(format!("unknown key `{}` (only `effects`, `approvals` and `[trusted]`)", k));
    }
    let approvals_root = match t.get("approvals") {
        None => false,
        Some(a) if a.as_str() == Some("root") => true,
        Some(_) => return Err("`approvals` must be \"root\"".into()),
    };
    let effects: Vec<String> = match t.get("effects") {
        None => vec![],
        Some(e) => e.as_array().and_then(|a| a.iter().map(|x| x.as_str().map(String::from)).collect()).ok_or("`effects` must be an array of effect names")?,
    };
    for (dn, dv) in t.get("trusted").and_then(|x| x.as_table()).into_iter().flatten() {
        let items = dv.as_table().ok_or_else(|| format!("[trusted] `{}` must be a table", dn))?;
        for (item, iv) in items {
            let ok = matches!(item.as_str(), "link" | "native" | "unsafe")
                && iv.as_table().is_some_and(|x| x.len() == 1 && x.get("hash").and_then(|h| h.as_str()).is_some_and(|h| h.starts_with("sha256:")));
            if !ok {
                return Err(format!("[trusted] `{}`.`{}` must be `{{ hash = \"sha256:…\" }}` under link, native or unsafe", dn, item));
            }
        }
    }
    let hash = {
        use sha2::{Digest, Sha256};
        format!("sha256:{}", Sha256::digest(text.as_bytes()).iter().map(|b| format!("{:02x}", b)).collect::<String>())
    };
    Ok(Policy { hash, effects, trusted: crate::project::trusted_of(&v), approvals_root })
}

/// 根の `[trusted]` に項目の無い依存のうち、全権の面 (unsafe・link・native) を持つもの: (名前, 今の面の hash)。
fn unapproved<'a>(root: &Package, deps: &'a [Package]) -> Vec<(&'a Package, BTreeMap<String, String>)> {
    let human = crate::project::trusted_of(&root.manifest);
    deps.iter()
        .filter(|d| !human.contains_key(&d.name))
        .filter_map(|d| {
            let cur = crate::project::surface_hashes(d).ok()?;
            (!cur.is_empty()).then_some((d, cur))
        })
        .collect()
}

/// 枠からはみ出した所 (空なら枠の中): 根と依存の関数の効果 (`uses`) と、根の `[trusted]` に無い全権の依存の面の hash。
pub fn outside(p: &Policy, root: &Package, deps: &[Package]) -> Vec<String> {
    let mut out = vec![];
    for (who, pkg) in std::iter::once(("the root".to_string(), root)).chain(deps.iter().map(|d| (format!("dependency `{}`", d.name), d))) {
        let mut seen: Vec<String> = vec![];
        for d in pkg.sources.iter().flat_map(|s| s.defs.iter()) {
            for e in crate::lockapi::uses_of(&d.header) {
                // 大文字で始まる名前は効果の変数 (`uses [E]`)。具体的な効果は呼ぶ側の uses に現れる。
                if !e.starts_with(|c: char| c.is_ascii_uppercase()) && !crate::lockapi::covered(&e, &p.effects) && !seen.contains(&e) {
                    out.push(format!("effect `{}` of {} (`{}`)", e, who, d.name));
                    seen.push(e);
                }
            }
        }
    }
    for (d, cur) in unapproved(root, deps) {
        for (item, h) in &cur {
            if p.trusted.get(&d.name).and_then(|t| t.get(item)) != Some(&Some(h.clone())) {
                out.push(format!("the {} surface {} of dependency `{}`", item, h, d.name));
            }
        }
    }
    out
}

/// 枠が承認する依存の項目 (枠があり、はみ出しが無いときだけ): 依存名 → 項目 → 今の面の hash。
fn approved(root: &Package, deps: &[Package]) -> Option<(&'static Policy, Trusted)> {
    let p = get()?;
    let un = unapproved(root, deps);
    if un.is_empty() || !outside(p, root, deps).is_empty() {
        return None;
    }
    Some((p, un.into_iter().map(|(d, cur)| (d.name.clone(), cur.into_iter().map(|(k, h)| (k, Some(h))).collect())).collect()))
}

/// 承認の表: 根の `[trusted]` (人の承認) に、枠が承認した依存の項目を足したもの。unsafe・link・native の承認と全権の印はこれで照らす。
pub fn trusted(root: &Package, deps: &[Package]) -> Trusted {
    let mut t = crate::project::trusted_of(&root.manifest);
    if let Some((_, more)) = approved(root, deps) {
        t.extend(more);
    }
    t
}

/// 根の `[trusted]` に無い依存の E5001・E9024 に添える、枠が承認しない理由 (枠が無ければ空)。
pub fn note(root: &Package, deps: &[Package]) -> String {
    let Some(p) = get() else { return String::new() };
    let o = outside(p, root, deps);
    if o.is_empty() {
        return String::new();
    }
    format!(" The policy {} ({}) does not approve it: outside the policy: {}.", PATH, p.hash, o.join("; "))
}

/// check の要約と `ksn lock --diff` の承認の種類の 1 行: 全権の面を持つ依存ごとに、人 (`[trusted]`) か枠 (と枠の hash) か。
pub fn approvals(root: &Package, deps: &[Package], as_json: bool) -> Option<String> {
    let human = crate::project::trusted_of(&root.manifest);
    let by_policy = approved(root, deps);
    let mut rows: Vec<(String, String)> = vec![];
    for d in deps {
        if let Some((p, t)) = &by_policy {
            if t.contains_key(&d.name) {
                rows.push((d.name.clone(), format!("policy {}", p.hash)));
                continue;
            }
        }
        if human.get(&d.name).is_some_and(|t| t.values().any(|h| h.is_some())) {
            rows.push((d.name.clone(), "person".into()));
        }
    }
    by_policy.as_ref()?;
    Some(if as_json {
        serde_json::json!({ "approved_by": rows.iter().map(|(n, b)| serde_json::json!({"name": n, "by": b})).collect::<Vec<_>>() }).to_string()
    } else {
        format!("note: approved by: {}", rows.iter().map(|(n, b)| format!("{} ({})", n, b)).collect::<Vec<_>>().join("; "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 持ち主と書き込みの権の確かめ (試験の中では root の持ち物を作れないので、uid と mode を引数で渡す)。
    #[test]
    fn g3_policy_must_be_root_owned_and_not_group_or_other_writable() {
        let ok = |m: u32| vec![("/etc/ksn/policy.toml".to_string(), 0, 0o100644), ("/etc/ksn".to_string(), 0, 0o40755), ("/etc".to_string(), 0, m)];
        assert_eq!(unguarded(&ok(0o40755), 0), None);
        assert!(unguarded(&ok(0o40775), 0).unwrap().contains("/etc is writable"));
        assert!(unguarded(&ok(0o40757), 0).unwrap().contains("/etc is writable"));
        let mut c = ok(0o40755);
        c[0].1 = 1000;
        assert!(unguarded(&c, 0).unwrap().contains("policy.toml is not owned by root"));
        let mut c = ok(0o40755);
        c[1].2 = 0o40777;
        assert!(unguarded(&c, 0).unwrap().contains("/etc/ksn is writable"));
    }

    #[test]
    fn g3_policy_format_is_minimal_and_strict() {
        let p = parse("effects = [\"io\"]\n\n[trusted]\ndep = { unsafe = { hash = \"sha256:00\" } }\n").unwrap();
        assert_eq!(p.effects, vec!["io"]);
        assert!(p.hash.starts_with("sha256:"));
        assert!(parse("allow = [\"io\"]\n").err().unwrap().contains("unknown key"));
        assert!(parse("[trusted]\ndep = { unsafe = {} }\n").is_err());
        assert!(parse("[trusted]\ndep = { all = { hash = \"sha256:00\" } }\n").is_err());
    }
}
