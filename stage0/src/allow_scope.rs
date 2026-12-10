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
/// UNIX ソケットの宛先の接頭辞 (`unix:/run/app.sock`)。io.net.connect・io.net.listen の範囲に、`host:port` の代わりに書ける。
pub(crate) const UNIX_PREFIX: &str = "unix:";

/// `unix:/絶対パス` の正規形。パスは字面で畳み (symlink は辿らない)、根 `/` 自体・相対パス・抽象ソケットは書けない。
fn norm_unix(s: &str) -> Result<String, String> {
    let p = norm_path(&s[UNIX_PREFIX.len()..])?;
    if !p.starts_with('/') || p == "/" {
        return Err(format!("`{}`: a UNIX socket destination is `unix:` followed by the absolute path of a socket file (\"unix:/run/app.sock\")", s));
    }
    Ok(format!("{}{}", UNIX_PREFIX, p))
}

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
        "io.net.connect" | "io.net.listen" if s.starts_with(UNIX_PREFIX) => norm_unix(s)?,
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

pub(crate) fn hostport_parts(s: &str) -> (&str, (u16, u16)) {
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
            // UNIX ソケットの宛先は字面の完全一致 (ディレクトリで広げない。TCP の項目とは覆い合わない)。
            "io.net.connect" | "io.net.listen" if w.starts_with(UNIX_PREFIX) || n.starts_with(UNIX_PREFIX) => w == n,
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

/// `src/a/b.ksn` → `a.b` (根の `src/` の下のファイルだけ。`tests/` は上限の外)。
pub fn module_of_rel(file: &str) -> Option<String> {
    let r = file.strip_prefix("src/")?;
    let r = r.strip_suffix(".ksn").or_else(|| r.strip_suffix(".ksnh"))?;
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

/// R1: io.fs.read・io.fs.write の範囲の表 (std.fs の入口の Kasane の本体が `std.fs.scope_table_raw` で読む定数)。
/// 1 行目は `R`/`-` と `W`/`-` (その葉のキーが `[scope]` にあるか。無い葉は照合しない)、2 行目から `r` か `w` に続けて根の
/// 絶対パス (字面の正規化。`./` はパッケージの根 `base` から。`/` そのものは空)。どちらのキーも無ければ空 (照合しない)。
pub fn fs_table(m: &Value, base: &std::path::Path) -> String {
    let sc = scope_of(m);
    let (r, w) = (sc.get("io.fs.read"), sc.get("io.fs.write"));
    if r.is_none() && w.is_none() {
        return String::new();
    }
    let mut out = format!("{}{}\n", if r.is_some() { 'R' } else { '-' }, if w.is_some() { 'W' } else { '-' });
    for (tag, items) in [('r', r), ('w', w)] {
        for it in items.into_iter().flatten() {
            let Item::Lit(s) = it else { continue };
            let joined = if s.starts_with('/') { s.clone() } else { format!("{}/{}", base.display(), s) };
            let Ok(abs) = norm_path(&joined) else { continue };
            out.push(tag);
            out.push_str(if abs == "/" { "" } else { &abs });
            out.push('\n');
        }
    }
    out
}

/// R2: io.net.connect・io.net.listen の範囲の表 (std.net の入口の Kasane の本体が `std.net.scope_table_raw` で読む定数)。
/// 1 行目は `C`/`-` と `L`/`-` (その葉のキーがあるか)。2 行目から 1 項目 1 行で、`c`/`l`、種類 (`n` 名前・`4`・`6`)、
/// ポートの下限と上限 (16 進 4 桁ずつ)、名前の字面か、接頭辞の長さ (16 進 2 桁) と IP のバイト列 (16 進)。どちらのキーも無ければ空。
/// UNIX ソケットの項目は種類 `u`、ポートは `00000000`、続けて絶対パス (`cu00000000/run/app.sock`)。
pub fn net_table(m: &Value) -> String {
    let sc = scope_of(m);
    let (c, l) = (sc.get("io.net.connect"), sc.get("io.net.listen"));
    if c.is_none() && l.is_none() {
        return String::new();
    }
    let mut out = format!("{}{}\n", if c.is_some() { 'C' } else { '-' }, if l.is_some() { 'L' } else { '-' });
    let hex = |b: &[u8]| b.iter().map(|x| format!("{:02x}", x)).collect::<String>();
    for (tag, items) in [('c', c), ('l', l)] {
        for it in items.into_iter().flatten() {
            let Item::Lit(s) = it else { continue };
            if let Some(p) = s.strip_prefix(UNIX_PREFIX) {
                if !p.contains('\n') {
                    out.push_str(&format!("{}u00000000{}\n", tag, p));
                }
                continue;
            }
            let (addr, (lo, hi)) = hostport_parts(s);
            let (ip, len) = match addr.split_once('/') {
                Some((ip, len)) => (ip, len.parse::<u32>().ok()),
                None => (addr, None),
            };
            let rest = match ip.parse::<IpAddr>() {
                Ok(IpAddr::V4(v)) => format!("4{:04x}{:04x}{:02x}{}", lo, hi, len.unwrap_or(32), hex(&v.octets())),
                Ok(IpAddr::V6(v)) => format!("6{:04x}{:04x}{:02x}{}", lo, hi, len.unwrap_or(128), hex(&v.octets())),
                Err(_) => format!("n{:04x}{:04x}{}", lo, hi, addr),
            };
            out.push(tag);
            out.push_str(&rest);
            out.push('\n');
        }
    }
    out
}

/// R4: env.vars の範囲の表 (std.env.var の Kasane の本体が `std.env.scope_table_raw` で読む定数)。
/// 1 行目は `V` (キーがある)。2 行目から 1 項目 1 行で、`=` に続けて名前 (完全一致) か `*` に続けて前置き。キーが無ければ空。
/// 改行を含む項目は書かない (閉じた側)。
pub fn env_table(m: &Value) -> String {
    let Some(items) = scope_of(m).get("env.vars").cloned() else { return String::new() };
    let mut out = String::from("V\n");
    for it in items {
        let (tag, s) = match it {
            Item::Lit(s) => ('=', s),
            Item::Prefix(p) => ('*', p),
        };
        if !s.contains('\n') {
            out.push(tag);
            out.push_str(&s);
            out.push('\n');
        }
    }
    out
}

/// R3: 字面の絶対パス (`p` が相対なら `base` から)。成分単位で `.`・`..`・重なった `/` を畳む (symlink は辿らない。
/// 照合した字面そのものを起動するので、辿らなくても照合と起動は食い違わない)。sysrt.c の `spawn_abs` と同じ規則。
fn lex_abs(base: &str, p: &str) -> String {
    let joined = if p.starts_with('/') { p.to_string() } else { format!("{}/{}", base, p) };
    let mut v: Vec<&str> = vec![];
    for c in joined.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                v.pop();
            }
            c => v.push(c),
        }
    }
    format!("/{}", v.join("/"))
}

/// R3 (Q21): 起動するプログラムの絶対パス。`/` を含む名前は作業ディレクトリ (`dir`。相対なら `cwd` から。無ければ `cwd`)
/// から、含まない名前は `path` (無ければ `/bin:/usr/bin`。空の成分は `.`、相対の成分は作業ディレクトリから) の順に、
/// 実行できる通常ファイルの最初のもの。見つからなければ None。sysrt.c の `spawn_resolve` と同じ規則。
pub fn resolve_prog(prog: &str, dir: Option<&str>, path: Option<&str>, cwd: &str) -> Option<String> {
    let base = lex_abs(cwd, dir.unwrap_or("."));
    if prog.contains('/') {
        return Some(lex_abs(&base, prog));
    }
    if prog.is_empty() {
        return None;
    }
    path.unwrap_or("/bin:/usr/bin").split(':').map(|d| lex_abs(&lex_abs(&base, if d.is_empty() { "." } else { d }), prog)).find(|c| {
        std::fs::metadata(c).is_ok_and(|m| {
            #[cfg(unix)]
            let x = std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
            #[cfg(not(unix))]
            let x = true;
            m.is_file() && x
        })
    })
}

/// R3: process.spawn の範囲の表 (`Command.new` の直後の `proc.scope` の定数)。1 行目は `X` (キーがある)、2 行目から範囲の
/// 絶対パス 1 行ずつ。名前はビルドの時の `path` で `resolve_prog` した絶対パス (Q21。見つからない名前は書かない。閉じた側)。
/// キーが無ければ空 (照合しない)。
pub fn spawn_table(m: &Value, path: Option<&str>, cwd: &str) -> String {
    let Some(items) = scope_of(m).get("process.spawn").cloned() else { return String::new() };
    let mut out = String::from("X\n");
    for it in items {
        let Item::Lit(s) = it else { continue };
        if let Some(abs) = resolve_prog(&s, None, path, cwd).filter(|a| !a.contains('\n')) {
            if !out.lines().any(|l| l == abs) {
                out.push_str(&abs);
                out.push('\n');
            }
        }
    }
    out
}

/// R3: 表 `table` が絶対パス `abs` を許すか (完全一致)。
pub fn spawn_allowed(table: &str, abs: &str) -> bool {
    table.lines().skip(1).any(|l| l == abs)
}

/// 範囲の表があるのに照合しない実行の道 (木走査・`ksn kir --run/--native`) が止まるときの文言。
pub const NO_SCOPE_ENGINE: &str = "the tree-walking interpreter and `ksn kir --run/--native` do not enforce the [scope] of io.fs.* / io.net.* / env.vars / process.spawn (Unsupported); use the VM (ksn run / ksn test) or a native build";

static FS_TABLE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
static NET_TABLE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
static ENV_TABLE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());
static SPAWN_TABLE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// 根のパッケージを読んだときに範囲の表を置く (cli の load_all)。パッケージの根は symlink を解いた絶対パス
/// (実行時の getcwd と同じ形にそろえるため)。
pub fn set_scope_tables(pkg: &Package) {
    let base = std::fs::canonicalize(&pkg.root).unwrap_or_else(|_| pkg.root.clone());
    *FS_TABLE.write().unwrap_or_else(|e| e.into_inner()) = fs_table(&pkg.manifest, &base);
    *NET_TABLE.write().unwrap_or_else(|e| e.into_inner()) = net_table(&pkg.manifest);
    *ENV_TABLE.write().unwrap_or_else(|e| e.into_inner()) = env_table(&pkg.manifest);
    let path = std::env::var("PATH").ok();
    *SPAWN_TABLE.write().unwrap_or_else(|e| e.into_inner()) = spawn_table(&pkg.manifest, path.as_deref(), &base.display().to_string());
}

/// R5: `ksn test` の自動の範囲 (細分化 4.6・11 章の 15)。根の `[scope]` にキーがある葉にだけ足す (無い葉は照合しないまま):
/// io.fs.read・io.fs.write に一時ディレクトリの根 `dir`、io.net.listen に `127.0.0.1:0`、io.net.connect には見出しの 3 文字目の
/// `S` (127.0.0.1 の、このプロセスが listen・bind しているポートへの接続を通す。std.net.scope_code が `os_own_port` で確かめる)、
/// env.vars に TMPDIR (試験が一時ディレクトリを知る名前)。
pub fn add_test_scope(dir: &str) {
    let mut fs = FS_TABLE.write().unwrap_or_else(|e| e.into_inner());
    let mut net = NET_TABLE.write().unwrap_or_else(|e| e.into_inner());
    let mut env = ENV_TABLE.write().unwrap_or_else(|e| e.into_inner());
    test_scope(&mut fs, &mut net, &mut env, dir);
}

fn test_scope(fs: &mut String, net: &mut String, env: &mut String, dir: &str) {
    for (i, tag) in [(0, 'r'), (1, 'w')] {
        if fs.as_bytes().get(i).is_some_and(|c| c.is_ascii_uppercase()) {
            fs.push_str(&format!("{}{}\n", tag, dir));
        }
    }
    if net.as_bytes().get(1) == Some(&b'L') {
        net.push_str(&format!("l4{:04x}{:04x}{:02x}7f000001\n", 0, 0, 32));
    }
    if net.as_bytes().first() == Some(&b'C') {
        net.insert(2, 'S');
    }
    if !env.is_empty() {
        env.push_str("=TMPDIR\n");
    }
}

/// 今の範囲の表 (空なら照合しない)。
pub fn fs_table_now() -> String {
    FS_TABLE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 今の net の範囲の表 (空なら照合しない)。
pub fn net_table_now() -> String {
    NET_TABLE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 今の env.vars の範囲の表 (空なら照合しない)。
pub fn env_table_now() -> String {
    ENV_TABLE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 今の process.spawn の範囲の表 (空なら照合しない)。
pub fn spawn_table_now() -> String {
    SPAWN_TABLE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 実行時に照合する範囲の表がどれかあるか (照合しない実行の道が止まる条件)。
pub fn scoped_now() -> bool {
    !fs_table_now().is_empty() || !net_table_now().is_empty() || !env_table_now().is_empty() || !spawn_table_now().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fs_table_joins_relative_roots_and_marks_keys() {
        let m: Value = toml::from_str("[scope]\n\"io.fs.read\" = [\"./data\", \"/\"]\n\"io.net.connect\" = [\"a.b:1\"]\n").unwrap();
        assert_eq!(fs_table(&m, std::path::Path::new("/p/q")), "R-\nr/p/q/data\nr\n");
        let m: Value = toml::from_str("[scope]\n\"io.fs.write\" = [\"../o\"]\n").unwrap();
        assert_eq!(fs_table(&m, std::path::Path::new("/p/q")), "-W\nw/p/o\n");
        let m: Value = toml::from_str("[scope]\n\"env.vars\" = [\"HOME\"]\n").unwrap();
        assert_eq!(fs_table(&m, std::path::Path::new("/p")), "");
    }

    #[test]
    fn net_table_encodes_names_ips_and_cidrs() {
        let m: Value = toml::from_str("[scope]\n\"io.net.connect\" = [\"API.example.com:443\", \"10.1.2.3/8:1-65535\", \"[::ffff:127.0.0.1]:80\", \"::1:22\"]\n\"io.net.listen\" = [\"127.0.0.1:0\"]\n").unwrap();
        assert_eq!(
            net_table(&m),
            "CL\ncn01bb01bbapi.example.com\nc40001ffff080a000000\nc400500050207f000001\nc6001600168000000000000000000000000000000001\nl400000000207f000001\n"
        );
        let m: Value = toml::from_str("[scope]\n\"io.net.connect\" = [\"unix:/run/a.sock\"]\n").unwrap();
        assert_eq!(net_table(&m), "C-\ncu00000000/run/a.sock\n");
        assert!(covers("io.net.connect", &Item::Lit("unix:/a".into()), &Item::Lit("unix:/a".into())));
        assert!(!covers("io.net.connect", &Item::Lit("unix:/a".into()), &Item::Lit("unix:/a/b".into())));
        let m: Value = toml::from_str("[scope]\n\"io.fs.read\" = [\"./d\"]\n").unwrap();
        assert_eq!(net_table(&m), "");
    }

    #[test]
    fn env_table_encodes_names_and_prefixes() {
        let m: Value = toml::from_str("[scope]\n\"env.vars\" = [\"HOME\", { prefix = \"MYAPP_\" }]\n").unwrap();
        assert_eq!(env_table(&m), "V\n=HOME\n*MYAPP_\n");
        let m: Value = toml::from_str("[scope]\n\"env.vars\" = []\n").unwrap();
        assert_eq!(env_table(&m), "V\n");
        let m: Value = toml::from_str("[scope]\n\"io.fs.read\" = [\"./d\"]\n").unwrap();
        assert_eq!(env_table(&m), "");
    }

    #[test]
    fn spawn_resolves_names_by_path_and_slashes_by_dir() {
        assert_eq!(lex_abs("/w", "../a/./b//c/.."), "/a/b");
        assert_eq!(lex_abs("/w", "/x/../../y"), "/y");
        assert_eq!(resolve_prog("./t", Some("d"), None, "/w").as_deref(), Some("/w/d/t"));
        assert_eq!(resolve_prog("a/t", Some("/d"), None, "/w").as_deref(), Some("/d/a/t"));
        assert_eq!(resolve_prog("", None, None, "/w"), None);
        if cfg!(unix) && std::path::Path::new("/bin/sh").is_file() {
            assert_eq!(resolve_prog("sh", None, Some("/no/such::/bin"), "/w").as_deref(), Some("/bin/sh"));
            assert_eq!(resolve_prog("no-such-ksn-tool", None, Some("/bin"), "/w"), None);
            let m: Value = toml::from_str("[scope]\n\"process.spawn\" = [\"sh\", \"/usr//bin/cc\", \"no-such-ksn-tool\", \"/bin/sh\"]\n").unwrap();
            let t = spawn_table(&m, Some("/bin"), "/w");
            assert_eq!(t, "X\n/bin/sh\n/usr/bin/cc\n");
            assert!(spawn_allowed(&t, "/bin/sh") && !spawn_allowed(&t, "/bin/s") && !spawn_allowed(&t, "X"));
        }
        let m: Value = toml::from_str("[scope]\n\"process.spawn\" = []\n").unwrap();
        assert_eq!(spawn_table(&m, None, "/w"), "X\n");
        let m: Value = toml::from_str("[scope]\n\"env.vars\" = []\n").unwrap();
        assert_eq!(spawn_table(&m, None, "/w"), "");
    }

    #[test]
    fn test_scope_adds_only_to_keyed_leaves() {
        let m: Value = toml::from_str("[scope]\n\"io.fs.write\" = [\"/o\"]\n\"io.net.connect\" = [\"a.b:1\"]\n\"env.vars\" = []\n").unwrap();
        let (mut f, mut n, mut e) = (fs_table(&m, std::path::Path::new("/p")), net_table(&m), env_table(&m));
        test_scope(&mut f, &mut n, &mut e, "/tmp/k");
        assert_eq!((f.as_str(), n.as_str(), e.as_str()), ("-W\nw/o\nw/tmp/k\n", "C-S\ncn00010001a.b\n", "V\n=TMPDIR\n"));
        let m: Value = toml::from_str("[scope]\n\"io.net.listen\" = [\"10.0.0.1:0\"]\n").unwrap();
        let (mut f, mut n, mut e) = (fs_table(&m, std::path::Path::new("/p")), net_table(&m), env_table(&m));
        test_scope(&mut f, &mut n, &mut e, "/tmp/k");
        assert_eq!((f.as_str(), n.as_str(), e.as_str()), ("", "-L\nl400000000200a000001\nl400000000207f000001\n", ""));
    }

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
        assert_eq!(n("io.net.connect", "unix:/run/./a//b.sock").unwrap(), "unix:/run/a/b.sock");
        assert_eq!(n("io.net.listen", "unix:/a/../b.sock").unwrap(), "unix:/b.sock");
        assert!(n("io.net.connect", "unix:rel.sock").is_err());
        assert!(n("io.net.connect", "unix:/").is_err());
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
