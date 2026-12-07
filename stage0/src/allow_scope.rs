//! 段 2b の L2 (docs/plan/実装計画.d/stage2-steps.md の 2 章、設計_エフェクトの細分化.md 4 章・6.3 の (a)):
//! 根の kasane.toml の `[allow]` (依存・モジュールごとの要承認の葉の上限) と `[scope]` (範囲を付ける 6 葉の範囲)。
//! 効くのは根の manifest だけ (依存の kasane.toml の `[allow]`・`[scope]` は形だけ確かめる)。
//! 範囲の字面の正規形はこの 1 か所の関数 (`norm_item`) で作り、lock と後の証明書が同じ形を使う (細分化 11 章の 20)。
//! 範囲の実行時の照合は段 2 の直後 (R1〜R5) で、ここでは書式・正規形・上限と範囲の有無の検査だけを行う。

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use toml::Value;

use crate::effects::{self, Kind};
use crate::project::Package;

/// 範囲の 1 項目の正規形。`Prefix` は env.vars の `{ prefix = "…" }` だけ。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Item {
    Lit(String),
    Prefix(String),
}

impl Item {
    /// lock に写す値 (文字列か `{ prefix = "…" }`)。
    pub fn to_value(&self) -> Value {
        match self {
            Item::Lit(s) => Value::String(s.clone()),
            Item::Prefix(p) => {
                let mut t = toml::map::Map::new();
                t.insert("prefix".into(), Value::String(p.clone()));
                Value::Table(t)
            }
        }
    }
    /// 人に見せる形。
    pub fn show(&self) -> String {
        match self {
            Item::Lit(s) => s.clone(),
            Item::Prefix(p) => format!("{{ prefix = {:?} }}", p),
        }
    }
}

/// 葉 → 正規形の範囲 (葉の名前の順、項目は書いた順で重複を除く)。
pub type Scope = BTreeMap<String, Vec<Item>>;

/// 範囲を付ける葉 (細分化 4.1 の 6 葉。effects.rs の表の `scoped`)。
pub fn scoped_leaves() -> Vec<&'static str> {
    effects::TABLE.iter().filter(|r| r.scoped).map(|r| r.name).collect()
}

fn is_name(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_lowercase()) && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_module_name(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(is_name)
}

/// パスの字面の正規形 (細分化 4.2)。成分単位で `.`・`..`・重なった `/` を畳む (symlink は辿らない)。
/// 絶対パスは `/` から、相対パスはパッケージの根 (kasane.toml のある場所) から: `./a/b`、根そのものは `.`、根より上は `../a`。
fn norm_path(s: &str) -> Result<String, String> {
    if s.is_empty() {
        return Err("a path must not be empty (write \".\" for the package root or \"/\" for the whole file system)".into());
    }
    if s.contains('\\') {
        return Err(format!("`{}`: use `/` as the path separator", s));
    }
    if s.contains('\0') {
        return Err("a path must not contain NUL".into());
    }
    if s.starts_with('~') {
        return Err(format!("`{}`: `~` is not expanded; write an absolute path or a path from the package root", s));
    }
    // `C:/x` を根からの相対パス `./C:/x` と取り違えない (Windows の絶対パスはこの字面では書けない)。
    if s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic() {
        return Err(format!("`{}`: a drive letter is not a path here; write a path from the package root or a `/` path", s));
    }
    let abs = s.starts_with('/');
    let mut comps: Vec<&str> = vec![];
    let mut up = 0usize;
    for c in s.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                if comps.pop().is_none() && !abs {
                    up += 1;
                }
            }
            c => comps.push(c),
        }
    }
    Ok(if abs {
        format!("/{}", comps.join("/"))
    } else if up > 0 {
        let mut v: Vec<&str> = vec![".."; up];
        v.extend(comps);
        v.join("/")
    } else if comps.is_empty() {
        ".".into()
    } else {
        format!("./{}", comps.join("/"))
    })
}

/// 成分の並び (正規形のパスから)。`/` は空、`.` は空。
fn path_comps(p: &str) -> (bool, Vec<&str>) {
    let abs = p.starts_with('/');
    (abs, p.split('/').filter(|c| !c.is_empty() && *c != ".").collect())
}

/// ポートの字面 (`N` か `a-b`)。正規形は `N` (a == b のときも) か `a-b`。
fn norm_port(s: &str, zero_ok: bool) -> Result<(u16, u16), String> {
    let num = |x: &str| -> Result<u16, String> {
        if x.is_empty() || !x.bytes().all(|b| b.is_ascii_digit()) || (x.len() > 1 && x.starts_with('0')) {
            return Err(format!("`{}` is not a port number", x));
        }
        x.parse::<u16>().map_err(|_| format!("`{}` is not a port number (0 to 65535)", x))
    };
    let (a, b) = match s.split_once('-') {
        Some((a, b)) => (num(a)?, num(b)?),
        None => {
            let n = num(s)?;
            (n, n)
        }
    };
    if a > b {
        return Err(format!("port range `{}` runs backwards", s));
    }
    if (a == 0 || b == 0) && !(zero_ok && a == 0 && b == 0) {
        return Err(if zero_ok { "port 0 (\"the OS picks a free port\") is written alone, not in a range".into() } else { "port 0 is only for io.net.listen (\"the OS picks a free port\")".to_string() });
    }
    Ok((a, b))
}

fn show_port((a, b): (u16, u16)) -> String {
    if a == b {
        a.to_string()
    } else {
        format!("{}-{}", a, b)
    }
}

/// IP の正規形: IPv4 を写した IPv6 (`::ffff:10.0.0.1`) は IPv4 に戻し、IPv4 互換 (`::10.0.0.1`) は古い移行の形として拒む。
fn norm_ip(ip: IpAddr) -> Result<IpAddr, String> {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return Ok(IpAddr::V4(v4));
            }
            let s = v6.segments();
            if s[..6].iter().all(|x| *x == 0) && !(s[6] == 0 && s[7] <= 1) {
                return Err(format!("`{}` is an IPv4-compatible IPv6 address (a deprecated form); write the IPv4 address", v6));
            }
            Ok(ip)
        }
        v4 => Ok(v4),
    }
}

/// `host:port`・`IP:port`・`CIDR:port` の正規形。名前は小文字にして末尾の `.` を除く。IPv6 は `[..]` で囲んでも囲まなくてもよい
/// (正規形は囲まない。ポートは最後の `:` の後)。`listen` は IP の字面だけ (名前と CIDR は書けない)。
fn norm_hostport(s: &str, listen: bool) -> Result<String, String> {
    let (addr, port) = s.rsplit_once(':').ok_or_else(|| format!("`{}` needs a port (`host:port`)", s))?;
    let port = show_port(norm_port(port, listen)?);
    let addr = addr.strip_prefix('[').and_then(|a| a.strip_suffix(']')).unwrap_or(addr);
    if addr.is_empty() {
        return Err(format!("`{}` needs an address before the port", s));
    }
    if let Some((ip, len)) = addr.split_once('/') {
        if listen {
            return Err(format!("`{}`: io.net.listen takes the exact address to bind, not a CIDR", s));
        }
        let ip: IpAddr = ip.parse().map_err(|_| format!("`{}`: `{}` is not an IP address", s, ip))?;
        if len.is_empty() || !len.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("`{}`: `{}` is not a prefix length", s, len));
        }
        let len: u32 = len.parse().map_err(|_| format!("`{}`: bad prefix length", s))?;
        let (ip, len) = match ip {
            IpAddr::V6(v6) if v6.to_ipv4_mapped().is_some() && len >= 96 => (IpAddr::V4(v6.to_ipv4_mapped().unwrap()), len - 96),
            IpAddr::V6(v6) if v6.to_ipv4_mapped().is_some() => return Err(format!("`{}`: an IPv4-mapped prefix shorter than 96 bits", s)),
            ip => (norm_ip(ip)?, len),
        };
        let net = match ip {
            IpAddr::V4(v4) if len <= 32 => IpAddr::V4(Ipv4Addr::from(u32::from(v4) & if len == 0 { 0 } else { u32::MAX << (32 - len) })),
            IpAddr::V6(v6) if len <= 128 => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & if len == 0 { 0 } else { u128::MAX << (128 - len) })),
            _ => return Err(format!("`{}`: prefix length {} is too long", s, len)),
        };
        return Ok(format!("{}/{}:{}", net, len, port));
    }
    if let Ok(ip) = addr.parse::<IpAddr>() {
        return Ok(format!("{}:{}", norm_ip(ip)?, port));
    }
    if listen {
        return Err(format!("`{}`: io.net.listen takes an IP literal (a name would need a lookup); write 127.0.0.1, 0.0.0.0, ::1 or ::", s));
    }
    let name = addr.to_ascii_lowercase();
    let name = name.strip_suffix('.').unwrap_or(&name);
    if name.is_empty() || name.split('.').any(|l| l.is_empty() || l.starts_with('-') || l.ends_with('-') || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')) {
        return Err(format!("`{}`: `{}` is not a host name, an IP address or a CIDR", s, addr));
    }
    Ok(format!("{}:{}", name, port))
}

/// 範囲の 1 項目の正規形 (細分化 4.2)。誤りは直し方を含む文面。
pub fn norm_item(leaf: &str, v: &Value) -> Result<Item, String> {
    if leaf == "env.vars" {
        if let Some(t) = v.as_table() {
            let p = match (t.len(), t.get("prefix").and_then(|p| p.as_str())) {
                (1, Some(p)) => p,
                _ => return Err("an env.vars table item is `{ prefix = \"MYAPP_\" }`".into()),
            };
            if p.contains('=') || p.contains('\0') {
                return Err(format!("env.vars prefix {:?} must not contain `=` or NUL", p));
            }
            return Ok(Item::Prefix(p.to_string()));
        }
    }
    let Some(s) = v.as_str() else {
        return Err(if leaf == "env.vars" { "an env.vars item is a name or `{ prefix = \"MYAPP_\" }`".into() } else { format!("a {} item is a string", leaf) });
    };
    let lit = match leaf {
        // 範囲は成分単位の前置きなので、glob のつもりの `*` は `*` という名前の 1 ファイルになってしまう。
        "io.fs.read" | "io.fs.write" if s.contains(['*', '?', '[']) => {
            return Err(format!("`{}`: `*`, `?` and `[` are not patterns here; a directory already covers everything under it (write \"./data\", not \"./data/*\")", s))
        }
        "io.fs.read" | "io.fs.write" => norm_path(s)?,
        "io.net.connect" => norm_hostport(s, false)?,
        "io.net.listen" => norm_hostport(s, true)?,
        "process.spawn" => {
            if s.starts_with('/') {
                norm_path(s)?
            } else if s.is_empty() || s.contains('/') || s.contains('\\') || s.contains('\0') {
                return Err(format!("process.spawn item {:?} is a command name (no `/`) or an absolute path", s));
            } else {
                s.to_string()
            }
        }
        "env.vars" => {
            if s.is_empty() || s.contains('=') || s.contains('\0') {
                return Err(format!("env.vars name {:?} must be non-empty without `=` or NUL (a prefix is `{{ prefix = \"…\" }}`)", s));
            }
            s.to_string()
        }
        _ => return Err(format!("`{}` takes no scope", leaf)),
    };
    Ok(Item::Lit(lit))
}

fn hostport_parts(s: &str) -> (&str, (u16, u16)) {
    let (a, p) = s.rsplit_once(':').unwrap_or((s, "0"));
    let port = match p.split_once('-') {
        Some((x, y)) => (x.parse().unwrap_or(0), y.parse().unwrap_or(0)),
        None => {
            let n = p.parse().unwrap_or(0);
            (n, n)
        }
    };
    (a, port)
}

/// 正規形のアドレス `a` (IP・CIDR・名前) が `b` を含むか。
fn addr_covers(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let net = |x: &str| -> Option<(IpAddr, u32)> {
        match x.split_once('/') {
            Some((ip, l)) => Some((ip.parse().ok()?, l.parse().ok()?)),
            None => {
                let ip: IpAddr = x.parse().ok()?;
                Some((ip, if ip.is_ipv4() { 32 } else { 128 }))
            }
        }
    };
    let (Some((ai, al)), Some((bi, bl))) = (net(a), net(b)) else { return false };
    if al > bl {
        return false;
    }
    match (ai, bi) {
        (IpAddr::V4(x), IpAddr::V4(y)) => al == 0 || (u32::from(x) ^ u32::from(y)) >> (32 - al) == 0,
        (IpAddr::V6(x), IpAddr::V6(y)) => al == 0 || (u128::from(x) ^ u128::from(y)) >> (128 - al) == 0,
        _ => false,
    }
}

/// 正規形の `wide` が `narrow` を覆うか (範囲の拡大の門・依存の範囲が根の範囲の内側か)。
pub fn covers(leaf: &str, wide: &Item, narrow: &Item) -> bool {
    match (wide, narrow) {
        (Item::Prefix(p), Item::Lit(n)) | (Item::Prefix(p), Item::Prefix(n)) => n.starts_with(p.as_str()),
        (Item::Lit(_), Item::Prefix(_)) => false,
        (Item::Lit(w), Item::Lit(n)) => match leaf {
            "io.fs.read" | "io.fs.write" => {
                let ((wa, wc), (na, nc)) = (path_comps(w), path_comps(n));
                // 先頭の `..` の数が違えば別の場所 (`..` は `../..` を覆わない)。`/` は /proc・/sys・/dev を覆わない (細分化 4.3)。
                let ups = |c: &[&str]| c.iter().take_while(|x| **x == "..").count();
                let special = wa && wc.is_empty() && nc.first().is_some_and(|c| SPECIAL.iter().any(|r| r[1..] == **c));
                wa == na && ups(&wc) == ups(&nc) && nc.starts_with(&wc) && !special
            }
            "io.net.connect" | "io.net.listen" => {
                let ((wa, wp), (na, np)) = (hostport_parts(w), hostport_parts(n));
                addr_covers(wa, na) && wp.0 <= np.0 && np.1 <= wp.1
            }
            _ => w == n,
        },
    }
}

/// `narrow` のうち `wide` のどれにも覆われない項目。
pub fn not_covered<'a>(leaf: &str, wide: &[Item], narrow: &'a [Item]) -> Vec<&'a Item> {
    narrow.iter().filter(|n| !wide.iter().any(|w| covers(leaf, w, n))).collect()
}

/// `[allow]`・`[scope]` の形の検査 (validate_manifest から。値の型・キーの名前・範囲の字面)。葉の意味 (性質の葉・未知の葉・
/// 範囲のキーの有無・上限) は根の検査 (`check`) が行の位置つきで出す。
pub fn validate(m: &Value, errs: &mut Vec<(String, String)>) {
    let e = |c: &str, s: String| (c.to_string(), s);
    if let Some(a) = m.get("allow") {
        match a.as_table() {
            None => errs.push(e("E9012", "[allow] must be a table of dependency or module names to arrays of leaves".into())),
            Some(t) => {
                for (k, v) in t {
                    if !is_module_name(k) {
                        errs.push(e("E9012", format!("allow: `{}` must be a dependency name or a module name of this package", k)));
                    }
                    if !v.as_array().is_some_and(|a| a.iter().all(|x| x.is_str())) {
                        errs.push(e("E9012", format!("allow.{} must be an array of leaf names such as [\"io.fs.read\"]", k)));
                    }
                }
            }
        }
    }
    let Some(s) = m.get("scope") else { return };
    let Some(t) = s.as_table() else {
        errs.push(e("E9012", "[scope] must be a table of leaves to arrays of scopes".into()));
        return;
    };
    let leaves = scoped_leaves();
    let leaf_table = |path: &str, t: &toml::map::Map<String, Value>, errs: &mut Vec<(String, String)>| {
        for (k, v) in t {
            if !leaves.contains(&k.as_str()) {
                errs.push(e("E9012", format!("{}: `{}` takes no scope; the keys are {}", path, k, leaves.join(", "))));
                continue;
            }
            let Some(arr) = v.as_array() else {
                errs.push(e("E9012", format!("{}.\"{}\" must be an array", path, k)));
                continue;
            };
            for it in arr {
                if let Err(m) = norm_item(k, it) {
                    errs.push(e("E9012", format!("{}.\"{}\": {}", path, k, m)));
                }
            }
        }
    };
    for (k, v) in t {
        match v {
            Value::Table(dt) => {
                if !is_name(k) {
                    errs.push(e("E9012", format!("scope: `{}` must be a dependency name ([scope.<dependency>])", k)));
                }
                leaf_table(&format!("scope.{}", k), dt, errs);
            }
            _ => leaf_table("scope", &std::iter::once((k.clone(), v.clone())).collect(), errs),
        }
    }
}

/// 正規形の範囲 (`[scope]` の葉のキーか `[scope.<依存>]` の表)。読めない項目は落とす (validate が先に止める)。
fn scope_from(t: &toml::map::Map<String, Value>) -> Scope {
    let mut out = Scope::new();
    for (k, v) in t {
        let Some(arr) = v.as_array() else { continue };
        let mut items: Vec<Item> = vec![];
        for it in arr.iter().filter_map(|x| norm_item(k, x).ok()) {
            if !items.contains(&it) {
                items.push(it);
            }
        }
        out.insert(k.clone(), items);
    }
    out
}

/// 根の `[scope]` (依存ごとの表を除く) の正規形。
pub fn scope_of(m: &Value) -> Scope {
    let t: toml::map::Map<String, Value> = m.get("scope").and_then(|s| s.as_table()).map(|t| t.iter().filter(|(_, v)| v.is_array()).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    scope_from(&t)
}

/// L5: lock の最上位の `scope` (根の `[scope]` の正規形の字面。Q21: 絶対パスへの解決は `ksn build` で、lock は字面を写す)。
pub fn scope_value(sc: &Scope) -> Value {
    Value::Table(sc.iter().map(|(k, v)| (k.clone(), Value::Array(v.iter().map(Item::to_value).collect()))).collect())
}

/// lock の `scope` を読む (無ければ空)。
pub fn scope_of_lock(v: Option<&Value>) -> Scope {
    v.and_then(|x| x.as_table()).map(scope_from).unwrap_or_default()
}

/// L5: `now` の範囲のうち `old` に覆われない項目 (`葉 項目`。広がり = 門) と、`old` のうち `now` に覆われない項目 (狭まり = 知らせ)。
pub fn scope_diff(old: &Scope, now: &Scope) -> (Vec<String>, Vec<String>) {
    let side = |a: &Scope, b: &Scope| -> Vec<String> {
        b.iter().flat_map(|(k, v)| not_covered(k, a.get(k).map_or(&[][..], |x| x.as_slice()), v).into_iter().map(move |i| format!("{} {}", k, i.show()))).collect()
    };
    (side(old, now), side(now, old))
}

/// `[scope.<依存>]` の表 (書式だけ。強制は段 5 の後)。
pub fn dep_scopes(m: &Value) -> BTreeMap<String, Scope> {
    m.get("scope").and_then(|s| s.as_table()).map(|t| t.iter().filter_map(|(k, v)| Some((k.clone(), scope_from(v.as_table()?)))).collect()).unwrap_or_default()
}

/// 下ろしの定数にする根の `[scope]` (L2b。`load_all` が根の manifest から入れ、kir_lower が `Module::scope` に写す)。
static ROOT_SCOPE: std::sync::Mutex<Vec<(String, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

/// `Module::scope` の形 (葉, 項目の文字列)。env.vars の前置きは `=P` (名前に `=` は書けない)。
pub fn flat(scope: &Scope) -> Vec<(String, Vec<String>)> {
    scope
        .iter()
        .map(|(k, v)| {
            (k.clone(), v.iter().map(|i| match i {
                Item::Lit(s) => s.clone(),
                Item::Prefix(p) => format!("={}", p),
            }).collect())
        })
        .collect()
}

pub fn set_root(m: &Value) {
    *ROOT_SCOPE.lock().unwrap_or_else(|e| e.into_inner()) = flat(&scope_of(m));
}

pub fn root_table() -> Vec<(String, Vec<String>)> {
    ROOT_SCOPE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `Module::scope` の env.vars の項目 (名前と `=P` の前置き)。
pub fn env_names(scope: &[(String, Vec<String>)]) -> Vec<String> {
    scope.iter().find(|(k, _)| k == "env.vars").map(|(_, v)| v.clone()).unwrap_or_default()
}

/// 変数の名前 `k` が env.vars の項目 (`env_names`) に当たるか (名前の完全一致か前置き)。sysrt.c の child_env_scope と同じ。
pub fn env_in_scope(names: &[String], k: &str) -> bool {
    names.iter().any(|n| match n.strip_prefix('=') {
        Some(p) => k.starts_with(p),
        None => n == k,
    })
}

/// `[allow]` の行 (キー → 書いた名前)。表が無ければ空。
pub fn allow_rows(m: &Value) -> BTreeMap<String, Vec<String>> {
    m.get("allow")
        .and_then(|a| a.as_table())
        .map(|t| t.iter().map(|(k, v)| (k.clone(), v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default())).collect())
        .unwrap_or_default()
}

/// 行の名前を要承認の葉に展開する (細分化 6.3 の展開表 (a))。返すのは (葉の和 (表の順), 親の略記 → 展開した葉)。
/// 性質の葉・知らない名前・子に要承認の葉の無い親は落とす (`check` が E9047 で止める)。
pub fn expand_row(row: &[String]) -> (Vec<&'static str>, BTreeMap<String, Vec<&'static str>>) {
    let mut leaves: Vec<&'static str> = vec![];
    let mut parents = BTreeMap::new();
    for n in row {
        let x = effects::expand_allow(n);
        if effects::row(n).is_some_and(|r| r.v2 == effects::Role::Parent) && !x.is_empty() {
            parents.insert(n.clone(), x.clone());
        }
        leaves.extend(x);
    }
    let order = effects::leaves(effects::EFFECT_TABLE_VERSION);
    leaves.sort_by_key(|l| order.iter().position(|o| o == l));
    leaves.dedup();
    (leaves, parents)
}

/// 根の検査の診断 1 件 (kasane.toml の行か、根のソースの行)。
pub struct Diag {
    pub code: &'static str,
    pub msg: String,
    pub file: String,
    pub line: usize,
}

/// kasane.toml の `[sec]` の節の中で `key` の行 (1 始まり。見つからなければ節の見出しか 1)。
fn line_of(text: &str, sec: &str, key: &str) -> usize {
    let mut cur = String::new();
    let mut head = 1;
    for (i, l) in text.lines().enumerate() {
        let t = l.trim();
        if t.starts_with('[') {
            cur = t.trim_matches(|c| c == '[' || c == ']').trim().replace('"', "");
            if cur == sec {
                head = i + 1;
            }
            continue;
        }
        if cur == sec {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().trim_matches('"') == key {
                    return i + 1;
                }
            }
        }
    }
    head
}

/// 範囲のキーが無いときの候補: 根のソースの、その葉の取得点の呼び出しに書いた文字列のリテラル (std.fs.open("data/x") など)。
fn candidates(pkg: &Package, leaf: &str) -> Vec<String> {
    let callees: &[&str] = match leaf {
        "io.fs.read" | "io.fs.write" => &["fs."],
        "io.net.connect" => &["connect"],
        "io.net.listen" => &["listen", "bind"],
        "process.spawn" => &["Command.new"],
        "env.vars" => &["env.var"],
        _ => &[],
    };
    let mut out: Vec<String> = vec![];
    for s in pkg.sources.iter().filter(|s| !s.is_test) {
        for l in &s.lines {
            for c in callees {
                let mut rest = l.as_str();
                while let Some(i) = rest.find(c) {
                    rest = &rest[i + c.len()..];
                    let Some(q) = rest.find("(\"") else { break };
                    if rest[..q].contains(' ') {
                        continue;
                    }
                    let lit: String = rest[q + 2..].chars().take_while(|c| *c != '"').collect();
                    if !lit.is_empty() && !out.contains(&lit) {
                        out.push(lit);
                    }
                }
            }
        }
    }
    out.truncate(5);
    out
}

/// L2: 根の `[allow]`・`[scope]` の意味の検査 (E9047・E9046・E9012)。依存の名前と根のモジュールを知る必要があるので
/// validate_manifest ではなく check の流れ (cli.rs の check_lock) から呼ぶ。
pub fn check(pkg: &Package, deps: &[Package]) -> Vec<Diag> {
    let m = &pkg.manifest;
    let text = crate::project::read_text(&crate::project::norm(&pkg.root.join("kasane.toml"))).unwrap_or_default();
    let mut out: Vec<Diag> = vec![];
    let toml_diag = |code: &'static str, msg: String, line: usize| Diag { code, msg, file: "kasane.toml".into(), line };
    let rows = allow_rows(m);
    let is_dep = |k: &str| deps.iter().any(|d| d.name == k);
    let is_root_module = |k: &str| k == pkg.name || k.starts_with(&format!("{}.", pkg.name));
    for (k, names) in &rows {
        let line = line_of(&text, "allow", k);
        if !is_dep(k) && !is_root_module(k) {
            out.push(toml_diag("E9012", format!("allow: `{}` is neither a dependency nor a module of {}", k, pkg.name), line));
        }
        for n in names {
            let why = match effects::row(n) {
                Some(r) if r.v2 == effects::Role::Leaf && r.kind == Kind::Approve => continue,
                Some(r) if r.v2 == effects::Role::Leaf => format!("`{}` is a property leaf, which is always allowed; remove it", n),
                Some(r) if r.v2 == effects::Role::Parent && !effects::expand_allow(n).is_empty() => continue,
                Some(r) if r.v2 == effects::Role::Parent => format!("`{}` has only property leaves ({}), which are always allowed; remove it", n, effects::children(n, effects::EFFECT_TABLE_VERSION).join(", ")),
                _ => {
                    let c: Vec<&str> = effects::candidates(n, effects::EFFECT_TABLE_VERSION).into_iter().filter(|c| effects::row(c).is_some_and(|r| r.kind == Kind::Approve)).collect();
                    let hint = if c.is_empty() { String::new() } else { format!(" (did you mean {}?)", c.join(", ")) };
                    let all: Vec<&str> = effects::TABLE.iter().filter(|r| r.kind == Kind::Approve).map(|r| r.name).collect();
                    format!("`{}` is not a leaf that needs approval{}; the leaves are {}", n, hint, all.join(", "))
                }
            };
            out.push(toml_diag("E9047", format!("allow.{}: {}", k, why), line));
        }
    }
    // E9046: 範囲を付ける葉を許したのに `[scope]` に同じキーが無い (全許可にも黙った全拒否にもしない。細分化 4.1)。
    let scope = scope_of(m);
    let mut told: Vec<&str> = vec![];
    for (k, names) in &rows {
        for leaf in expand_row(names).0 {
            if !effects::row(leaf).is_some_and(|r| r.scoped) || scope.contains_key(leaf) || told.contains(&leaf) {
                continue;
            }
            told.push(leaf);
            let cand = candidates(pkg, leaf);
            let cand = if cand.is_empty() { String::new() } else { format!(" Literals in the source that may belong there: {}.", cand.iter().map(|c| format!("{:?}", c)).collect::<Vec<_>>().join(", ")) };
            let all = match leaf {
                "io.fs.read" | "io.fs.write" => " To allow everything, write it explicitly: \"/\" (it still excludes /proc, /sys and /dev; \"/\" lets it read every file of this user).",
                "io.net.connect" => " To allow everything, write it explicitly: \"0.0.0.0/0:1-65535\" and \"::/0:1-65535\".",
                "env.vars" => " To allow every variable, write it explicitly: { prefix = \"\" }.",
                _ => " List the commands it may start.",
            };
            out.push(toml_diag("E9046", format!("allow.{} allows {}, but [scope] has no \"{}\" key: write the {} it may use under [scope] (a missing key is neither \"everything\" nor \"nothing\").{}{}", k, leaf, leaf, what(leaf), all, cand), line_of(&text, "allow", k)));
        }
    }
    // `[scope.<依存>]`: 書式だけ。依存の範囲は根の範囲の内側でなければならない (細分化 4.5)。
    for (dn, ds) in dep_scopes(m) {
        let line = line_of(&text, &format!("scope.{}", dn), "");
        if !is_dep(&dn) {
            out.push(toml_diag("E9012", format!("scope.{}: {} is not a dependency of {}", dn, dn, pkg.name), line));
            continue;
        }
        for (leaf, items) in &ds {
            let root = scope.get(leaf).map(Vec::as_slice).unwrap_or(&[]);
            let outside = not_covered(leaf, root, items);
            if !outside.is_empty() {
                out.push(toml_diag("E9046", format!("scope.{}.\"{}\": {} is outside the root [scope] \"{}\"; a dependency's scope must lie inside the root's", dn, leaf, outside.iter().map(|i| i.show()).collect::<Vec<_>>().join(", "), leaf), line_of(&text, &format!("scope.{}", dn), leaf)));
            }
        }
    }
    out
}

fn approval(n: &str) -> bool {
    effects::row(n).is_some_and(|r| r.v2 == effects::Role::Leaf && r.kind == Kind::Approve)
}

/// `src/a/b.ksnl` → `a.b` (根の `src/` の下のファイルだけ。`tests/` は上限の外)。
pub fn module_of_rel(file: &str) -> Option<String> {
    let r = file.strip_prefix("src/")?;
    let r = r.strip_suffix(".ksnl").or_else(|| r.strip_suffix(".ksnh"))?;
    Some(r.replace('/', "."))
}

/// L3: 根のモジュール `module` の上限 (`[allow]` の行のうち、モジュール名の成分で最も長く一致するキーの展開)。
/// 一致する行が無ければ `None` (根が自分の行を書かないときは上限なし。Q18)。
pub fn bound_for(m: &Value, pkg: &str, module: &str) -> Option<Vec<&'static str>> {
    let rows = allow_rows(m);
    rows.iter()
        .filter(|(k, _)| (k.as_str() == pkg || k.starts_with(&format!("{}.", pkg))) && (module == k.as_str() || module.starts_with(&format!("{}.", k))))
        .max_by_key(|(k, _)| k.len())
        .map(|(_, row)| expand_row(row).0)
}

/// 効果の並び `uses` のうち、上限 `bound` に無い要承認の葉 (重複なし)。
pub fn over(bound: &[&str], uses: &[String]) -> Vec<String> {
    let mut v: Vec<String> = uses.iter().filter(|u| approval(u) && !bound.contains(&u.as_str())).cloned().collect();
    v.sort();
    v.dedup();
    v
}

/// L3 (LLM-5): 直しの置き換えの文面 `replace` が書く要承認の葉のうち、上限 `bound` に無いもの (`ksn fix` はそれを書かない)。
pub fn fix_over(bound: &[&str], replace: &str) -> Vec<&'static str> {
    let tok = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
    effects::TABLE
        .iter()
        .filter(|r| r.v2 == effects::Role::Leaf && r.kind == Kind::Approve && !bound.contains(&r.name))
        .filter(|r| replace.match_indices(r.name).any(|(i, _)| !replace[..i].ends_with(tok) && !replace[i + r.name.len()..].starts_with(tok)))
        .map(|r| r.name)
        .collect()
}

/// L3: 上限 (`[allow]` の行) を超えた依存と根のモジュール (E9045)。依存の葉は、その依存の `src/` の公開の関数と trait の実装の
/// `uses` (D5 で本体と一致したヘッダなので、非公開の補助と extern (申告) の葉も推移して入る。依存の入口の非公開の main は数えない) の要承認の葉の和で、行の無い依存の上限は空 (要承認の葉なし。
/// 細分化 4.1)。根は自分の行のあるモジュールだけを照らす (Q18)。上限を書き換えるのは kasane.toml の差分だけで、
/// `ksn lock --accept` (名前でもトークンでも) では通らない (lock の記録と関係なく check がここで止める)。
/// 依存の uncertain (E4035) は依存では誤りで先に止まる。根の uncertain は cli.rs が行のあるモジュールで E9045 にする。
/// 親の略記の展開は lock の記録の `allow_expand` に固定する (細分化 6.3 (a)。葉の表の版上げで親に子が増えても上限は広がらない)。
pub fn bounds(pkg: &Package, deps: &[Package], lock: &std::collections::HashMap<String, Value>) -> Vec<Diag> {
    let m = &pkg.manifest;
    let text = crate::project::read_text(&crate::project::norm(&pkg.root.join("kasane.toml"))).unwrap_or_default();
    let rows = allow_rows(m);
    let mut out = vec![];
    for dp in deps {
        let fixed = lock.get(&dp.name).and_then(|e| e.get("allow_expand")).and_then(|t| t.as_table());
        let bound: Vec<&'static str> = rows
            .get(&dp.name)
            .map(|r| {
                r.iter()
                    .flat_map(|n| match fixed.and_then(|t| t.get(n)).and_then(|a| a.as_array()) {
                        Some(a) => a.iter().filter_map(|x| effects::row(x.as_str()?).map(|r| r.name)).collect(),
                        None => expand_row(std::slice::from_ref(n)).0,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut used: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in dp.sources.iter().filter(|s| !s.is_test).flat_map(|s| s.defs.iter()).filter(|d| d.kw == "fn" && (d.header.split_whitespace().last() == Some("pub") || d.has_impls)) {
            for l in over(&bound, &d.uses) {
                used.entry(l).or_default().push(d.name.clone());
            }
        }
        if used.is_empty() {
            continue;
        }
        let line = if rows.contains_key(&dp.name) { line_of(&text, "allow", &dp.name) } else { line_of(&text, "allow", "") };
        let what: Vec<String> = used.iter().map(|(l, fs)| format!("{} (in {}{})", l, fs[0], if fs.len() > 1 { format!(" and {} more", fs.len() - 1) } else { String::new() })).collect();
        let row = match rows.get(&dp.name) {
            Some(r) => format!("its [allow] row {:?}", r),
            None => "it has no [allow] row, so it may use no leaf that needs approval".to_string(),
        };
        out.push(Diag {
            code: "E9045",
            msg: format!(
                "dependency {} uses {}, beyond the bound of the root kasane.toml ({}): a person reviews why it needs them and widens its row, e.g. `{} = [{}]` under [allow] (`ksn lock --accept` does not pass this, and `ksn fix` does not write [allow])",
                dp.name,
                what.join(", "),
                row,
                dp.name,
                rows.get(&dp.name).cloned().unwrap_or_default().into_iter().chain(used.keys().cloned()).map(|x| format!("{:?}", x)).collect::<Vec<_>>().join(", ")
            ),
            file: "kasane.toml".into(),
            line,
        });
    }
    for s in pkg.sources.iter().filter(|s| !s.is_test) {
        let Some(module) = s.defs.first().map(|d| d.module.clone()) else { continue };
        let Some(bound) = bound_for(m, &pkg.name, &module) else { continue };
        for d in s.defs.iter().filter(|d| d.kw == "fn" || d.kw == "extern") {
            let o = over(&bound, &d.uses);
            if !o.is_empty() {
                out.push(Diag {
                    code: "E9045",
                    msg: format!("{} uses {}, beyond the [allow] row for {} in kasane.toml ({}): change the function, or a person widens the row (`ksn fix` does not write leaves beyond the bound)", d.name, o.join(", "), module, bound.join(", ")),
                    file: crate::cli::rel(&s.path),
                    line: d.line,
                });
            }
        }
    }
    out
}

fn what(leaf: &str) -> &'static str {
    match leaf {
        "io.fs.read" | "io.fs.write" => "directories (\"./data\", \"/usr/share/fonts\")",
        "io.net.connect" => "destinations (\"api.example.com:443\", \"10.0.0.0/8:5432\")",
        "io.net.listen" => "addresses to bind (\"127.0.0.1:8080\", \"127.0.0.1:0\")",
        "process.spawn" => "commands (\"git\", \"/usr/bin/cc\")",
        _ => "variable names (\"HOME\", { prefix = \"MYAPP_\" })",
    }
}

/// L2: check の `note:` の行 (符号なし。合否は変えない): `[scope.<依存>]` が予約だけであること、fs の `"/"` の注意。
/// L9 (細分化 4.3): io.fs.write の範囲が /proc・/sys・/dev かその下を明示で覆う項目 (`"/"` は覆わない)。process.spawn と同じ
/// 全権の印 (/proc/self/mem などへの書き込みは何でもできる)。check の `note:` と lock の最上位の `full_power` に出す。
/// 根より上へ出る相対パスは `root` (パッケージの根) の絶対パスから字面で解いて照らす (symlink は辿らない。lock は字面を写す Q21)。
pub fn full_power_items(sc: &Scope, root: &std::path::Path) -> Vec<String> {
    let base = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let special = |p: &str| SPECIAL.iter().any(|r| p == *r || p.starts_with(&format!("{}/", r)));
    sc.get("io.fs.write")
        .into_iter()
        .flatten()
        .filter_map(|i| match i {
            Item::Lit(p) if special(p) => Some(format!("io.fs.write {}", p)),
            Item::Lit(p) if p.starts_with("..") => {
                let abs = norm_path(&format!("{}/{}", base.to_string_lossy(), p)).ok()?;
                special(&abs).then(|| format!("io.fs.write {} (= {})", p, abs))
            }
            _ => None,
        })
        .collect()
}

/// `/` が覆わず、明示で覆えば全権になる場所 (細分化 4.3)。
const SPECIAL: [&str; 3] = ["/proc", "/sys", "/dev"];

pub fn notes(pkg: &Package) -> Vec<String> {
    let mut out = vec![];
    let fp = full_power_items(&scope_of(&pkg.manifest), &pkg.root);
    if !fp.is_empty() {
        out.push(format!("note: full power through [scope] {} (writing /proc, /sys or /dev can do anything, like process.spawn)", fp.join(", ")));
    }
    let ds = dep_scopes(&pkg.manifest);
    if !ds.is_empty() {
        out.push(format!(
            "note: [scope.{}] is read but not enforced per dependency until after stage 5; scopes are matched as the union of the whole program (the root [scope])",
            ds.keys().cloned().collect::<Vec<_>>().join("], [scope.")
        ));
    }
    for (leaf, items) in scope_of(&pkg.manifest) {
        if leaf.starts_with("io.fs.") && items.contains(&Item::Lit("/".into())) {
            out.push(format!("note: [scope] \"{}\" = [\"/\"] covers every file of this user (not /proc, /sys or /dev; adding /proc explicitly also defeats the env.vars and env.args approvals)", leaf));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(leaf: &str, s: &str) -> Result<String, String> {
        norm_item(leaf, &Value::String(s.into())).map(|i| i.show())
    }

    #[test]
    fn literal_normal_forms() {
        assert_eq!(n("io.fs.read", "./data/").unwrap(), "./data");
        assert_eq!(n("io.fs.read", "data//x/./y/..").unwrap(), "./data/x");
        assert_eq!(n("io.fs.read", "./").unwrap(), ".");
        assert_eq!(n("io.fs.read", "./a/../../b").unwrap(), "../b");
        assert_eq!(n("io.fs.write", "/usr//share/../lib/").unwrap(), "/usr/lib");
        assert_eq!(n("io.fs.write", "/..").unwrap(), "/");
        assert!(n("io.fs.read", "~/x").is_err());
        assert!(n("io.fs.read", "a\\b").is_err());
        assert!(n("io.fs.read", "C:/Users/x").is_err() && n("io.fs.read", "./data/*").is_err() && n("io.fs.write", "a?").is_err());
        assert_eq!(n("process.spawn", "[").unwrap(), "[");
        let sc: Scope = [("io.fs.write".to_string(), vec![Item::Lit("../../../proc/self".into()), Item::Lit("../x".into())])].into();
        assert_eq!(full_power_items(&sc, std::path::Path::new("/a/b/c")), vec!["io.fs.write ../../../proc/self (= /proc/self)".to_string()]);
        assert_eq!(n("io.net.connect", "API.Example.com.:443").unwrap(), "api.example.com:443");
        assert_eq!(n("io.net.connect", "::ffff:10.0.0.1:5432").unwrap(), "10.0.0.1:5432");
        assert_eq!(n("io.net.connect", "[::ffff:10.0.0.1]:5432").unwrap(), "10.0.0.1:5432");
        assert!(n("io.net.connect", "::10.0.0.1:5432").is_err());
        assert_eq!(n("io.net.connect", "10.1.2.3/8:5432").unwrap(), "10.0.0.0/8:5432");
        assert_eq!(n("io.net.connect", "::/0:1-65535").unwrap(), "::/0:1-65535");
        assert_eq!(n("io.net.connect", "[2001:db8:0::1]:443").unwrap(), "2001:db8::1:443");
        assert_eq!(n("io.net.connect", "h:80-80").unwrap(), "h:80");
        assert!(n("io.net.connect", "h:0").is_err());
        assert!(n("io.net.connect", "h:90-80").is_err());
        assert!(n("io.net.connect", "h").is_err());
        assert_eq!(n("io.net.listen", "127.0.0.1:0").unwrap(), "127.0.0.1:0");
        assert!(n("io.net.listen", "localhost:8080").is_err());
        assert!(n("io.net.listen", "10.0.0.0/8:80").is_err());
        assert_eq!(n("process.spawn", "git").unwrap(), "git");
        assert_eq!(n("process.spawn", "/usr//bin/cc").unwrap(), "/usr/bin/cc");
        assert!(n("process.spawn", "./tool").is_err());
        assert!(n("env.vars", "A=B").is_err());
        let mut t = toml::map::Map::new();
        t.insert("prefix".into(), Value::String(String::new()));
        assert_eq!(norm_item("env.vars", &Value::Table(t)).unwrap(), Item::Prefix(String::new()));
    }

    #[test]
    fn coverage_by_components() {
        let l = |s: &str| Item::Lit(s.into());
        assert!(covers("io.fs.read", &l("./data"), &l("./data/x")));
        assert!(!covers("io.fs.read", &l("./data"), &l("./database")));
        assert!(covers("io.fs.read", &l("/"), &l("/etc")));
        assert!(!covers("io.fs.read", &l("/"), &l("./x")));
        assert!(!covers("io.fs.read", &l("."), &l("../x")));
        assert!(!covers("io.fs.read", &l("/"), &l("/proc")) && !covers("io.fs.write", &l("/"), &l("/dev/shm")) && !covers("io.fs.read", &l("/"), &l("/sys")));
        assert!(covers("io.fs.read", &l("/"), &l("/process")) && covers("io.fs.write", &l("/proc"), &l("/proc/self")));
        assert!(!covers("io.fs.read", &l(".."), &l("../..")) && !covers("io.fs.read", &l(".."), &l("../../x")) && !covers("io.fs.read", &l("../.."), &l("..")));
        assert!(covers("io.fs.read", &l(".."), &l("../x")) && covers("io.fs.read", &l("../.."), &l("../../x")));
        assert!(covers("io.net.connect", &l("10.0.0.0/8:1-65535"), &l("10.2.3.4:443")));
        assert!(!covers("io.net.connect", &l("10.0.0.0/8:443"), &l("11.2.3.4:443")));
        assert!(!covers("io.net.connect", &l("h:443"), &l("h:80")));
        assert!(covers("env.vars", &Item::Prefix("MY".into()), &l("MYAPP_X")));
        assert!(covers("env.vars", &Item::Prefix(String::new()), &Item::Prefix("A".into())));
        assert!(!covers("env.vars", &l("A"), &Item::Prefix("A".into())));
    }
}
