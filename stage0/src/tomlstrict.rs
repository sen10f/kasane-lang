//! `kasane.toml` / `kasane.lock` の字面の規則 (設計_tomlとlockの書き方.md 7 章)。
//!
//! - 字句は `.ksn` と同じ (lexrules.rs を呼ぶ。同じ規則を 2 か所に書かない): 書けない文字 E0004、
//!   NFC でない E0006 (BOM も E0004)。CR (CRLF) は E0001。
//! - 整形は `ksn fmt` が正規形を作り、`ksn check` は出力と違えば E0020 (`.ksn` と同じ扱い)。
//!   エスケープ (`\uXXXX`)・整数の別の書き方 (`0x1`・`+1`・`1_0`)・単一引用符・複数行文字列・
//!   点付きキー・引用符付きキー・インラインの表・`[dependencies.x]`・`package = [...]` は、
//!   正規形への書き換えで E0020 が拾う (意味が同じでも文面が違えば誤り)。
//! - コメント `#` は許す (字句の規則は同じ)。`ksn fmt` はコメントを消さない: コメントはその行の
//!   キー (または末尾) に属するとみなし、正規形ではそのキーの行の直前に置く。
//! - 整形できない誤り (意味の誤り・ロックの構造の誤り L1〜L6) があるときは整形せず、その誤りを
//!   報告する (整形でデータを落とさないため)。

use std::collections::{HashMap, HashSet};

use toml::Value;
use unicode_normalization::UnicodeNormalization;

use crate::lexrules::Finding;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Manifest,
    Lock,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Manifest => "kasane.toml",
            Kind::Lock => "kasane.lock",
        }
    }
}

pub struct Analyzed {
    pub findings: Vec<Finding>,
    /// 正規形の本文。`None` は整形で直せない誤りがあるということ。
    pub canon: Option<String>,
}

/// `ksn check` と `ksn fmt` の共通の本体。字句の検査と、正規形との比較 (E0020)。
pub fn analyze(kind: Kind, text: &str) -> Analyzed {
    let mut findings: Vec<Finding> = vec![];
    for f in crate::lexrules::scan(text) {
        findings.push(f);
    }
    if text.contains('\r') {
        findings.push(Finding { code: "E0001", line: 1, col: 1, msg: "CR (CRLF) is not allowed; use LF".into() });
    }
    let v: Value = match text.parse() {
        Ok(v) => v,
        Err(e) => {
            findings.push(Finding { code: "E9002", line: 1, col: 1, msg: format!("invalid {}: {}", kind.name(), e) });
            return Analyzed { findings, canon: None };
        }
    };
    let canon = match kind {
        // 意味の誤り (未知のキー・型の外れ) は読み込み側 (project.rs) が報告する。ここでは整形しない。
        Kind::Manifest => {
            if crate::project::validate_manifest(&v).is_empty() {
                Some(emit_manifest(&v, &anchors_manifest(&v, text)))
            } else {
                None
            }
        }
        Kind::Lock => {
            let before = findings.len();
            let a = anchors_lock(&v, text, &mut findings);
            // 構造の誤り (L1〜L6) があるときは整形しない。版 1〜4 を正規形にする (fmt は版を上げない)。
            let shape_ok = findings.len() == before && matches!(v.get("version").and_then(|x| x.as_integer()), Some(1..=crate::project::LOCK_VERSION));
            shape_ok.then(|| emit_lock(&v, &a))
        }
    };
    e0020(text, canon, &mut findings)
}

fn e0020(text: &str, canon: Option<String>, findings: &mut Vec<Finding>) -> Analyzed {
    if let Some(c) = &canon {
        if c != text {
            let (x, y): (Vec<&str>, Vec<&str>) = (text.lines().collect(), c.lines().collect());
            let n = (0..x.len().max(y.len())).filter(|&i| x.get(i) != y.get(i)).count();
            let first = (0..x.len().max(y.len())).find(|&i| x.get(i) != y.get(i)).unwrap_or(0);
            findings.push(Finding {
                code: "E0020",
                line: first + 1,
                col: 1,
                msg: format!("the file differs from the `ksn fmt` output ({} line(s) differ, first at line {}): run `ksn fmt`", n, first + 1),
            });
        }
    }
    Analyzed { findings: std::mem::take(findings), canon }
}

// ------------------------------------------------------------ コメントの割り当て (生の文面 → キー)

type Anchors = HashMap<String, Vec<String>>;

fn flush(a: &mut Anchors, pending: &mut Vec<String>, path: &str) {
    if !pending.is_empty() {
        a.entry(path.to_string()).or_default().append(pending);
    }
}

/// 行頭の裸のキー (`key = ...` の `key`)。点付き・引用符付きのキーは正規形でないので `None`
/// (その行のコメントは次のキーに回す)。
fn bare_key(t: &str) -> Option<&str> {
    let (k, _) = t.split_once('=')?;
    let k = k.trim();
    (!k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(k)
}

/// 行頭の引用符付きのキー (`"io.fs.read" = ...` の `io.fs.read`。`[allow]`・`[scope]` の点つきの名前)。
fn quoted_key(t: &str) -> Option<&str> {
    let rest = t.strip_prefix('"')?;
    let end = rest.find('"')?;
    rest[end + 1..].trim_start().starts_with('=').then(|| &rest[..end])
}

/// 正規形のキー: 裸で書けるもの (`[A-Za-z0-9_-]`) は裸、ほか (点つきの名前) は引用符で囲む。
fn emit_key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        k.to_string()
    } else {
        canon_str(k)
    }
}

/// 行の内容の後のコメント (`# ...`)。文字列の中の `#` は数えない。
fn trailing_comment(t: &str) -> Option<&str> {
    let (mut in_str, mut esc) = (false, false);
    for (i, c) in t.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
        } else if c == '#' {
            return Some(t[i..].trim());
        }
    }
    None
}

/// 正規形の本文に行を置く。
fn put(lines: &mut Vec<String>, a: &Anchors, path: &str) {
    if let Some(cs) = a.get(path) {
        lines.extend(cs.iter().cloned());
    }
}

/// 表のヘッダの前の空行 (正規形: 表の間は 1 つの空行。ファイルの先頭には付けない)。
fn blank(lines: &mut Vec<String>) {
    if !lines.is_empty() {
        lines.push(String::new());
    }
}

fn finish(lines: Vec<String>) -> String {
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

// ------------------------------------------------------------ kasane.toml

/// コメントの割り当て。既知のキーの行だけを拾い、ほかの行のコメントは次のキー (または末尾) に回す。
fn anchors_manifest(v: &Value, raw: &str) -> Anchors {
    let keys_of = |t: &str| -> HashSet<&str> { v.get(t).and_then(|d| d.as_table()).map(|t| t.keys().map(|k| k.as_str()).collect()).unwrap_or_default() };
    let (deps, trusted, allow) = (keys_of("dependencies"), keys_of("trusted"), keys_of("allow"));
    let mut a: Anchors = HashMap::new();
    let mut pending: Vec<String> = vec![];
    let mut section = String::new();
    for line in raw.split('\n') {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        match if t.starts_with('#') { Some(t) } else { trailing_comment(t) } {
            Some(c) => pending.push(c.to_string()),
            None => {}
        }
        if t.starts_with('[') {
            let name = t.trim_matches(|c| c == '[' || c == ']').trim();
            // L2: `[scope.<依存>]` の節は `scope.<依存>` (引用符は外す)。
            let name = name.replace('"', "");
            if matches!(name.as_str(), "package" | "unsafe" | "native" | "trusted" | "allow" | "scope" | "dependencies") || name.starts_with("scope.") {
                section = name;
                flush(&mut a, &mut pending, &section);
            }
            continue;
        }
        if let Some(k) = bare_key(t).or_else(|| quoted_key(t)) {
            let known = match section.as_str() {
                "package" => matches!(k, "name" | "version" | "edition" | "entry"),
                "unsafe" => matches!(k, "modules" | "native"),
                "native" => matches!(k, "static" | "dynamic" | "search"),
                "dependencies" => deps.contains(k),
                "trusted" => trusted.contains(k),
                "allow" => allow.contains(k),
                s if s == "scope" || s.starts_with("scope.") => true,
                _ => false,
            };
            if known {
                flush(&mut a, &mut pending, &format!("{}.{}", section, k));
            }
        }
    }
    flush(&mut a, &mut pending, "");
    a
}

/// 書き換えた値 `v` の正規形。コメントは元の文面 `raw` のキーに付けたまま残す (`ksn lock --accept` が `[trusted]` の hash を書く。G2)。
pub fn emit_manifest_from(v: &Value, raw: &str) -> String {
    emit_manifest(v, &anchors_manifest(v, raw))
}

fn emit_manifest(v: &Value, a: &Anchors) -> String {
    let mut lines: Vec<String> = vec![];
    let empty = toml::map::Map::new();
    let pk = v.get("package").and_then(|p| p.as_table()).unwrap_or(&empty);
    put(&mut lines, a, "package");
    lines.push("[package]".into());
    for k in ["name", "version", "edition", "entry"] {
        if let Some(val) = pk.get(k) {
            put(&mut lines, a, &format!("package.{}", k));
            lines.push(format!("{} = {}", k, emit_value(val)));
        }
    }
    if let Some(u) = v.get("unsafe") {
        blank(&mut lines);
        put(&mut lines, a, "unsafe");
        lines.push("[unsafe]".into());
        if let Some(m) = u.get("modules") {
            put(&mut lines, a, "unsafe.modules");
            lines.push(format!("modules = {}", emit_array(m)));
        }
        if let Some(b) = u.get("native") {
            put(&mut lines, a, "unsafe.native");
            lines.push(format!("native = {}", emit_value(b)));
        }
    }
    if let Some(n) = v.get("native") {
        blank(&mut lines);
        put(&mut lines, a, "native");
        lines.push("[native]".into());
        for k in ["static", "dynamic", "search"] {
            if let Some(val) = n.get(k) {
                put(&mut lines, a, &format!("native.{}", k));
                lines.push(format!("{} = {}", k, emit_array(val)));
            }
        }
    }
    // 節の順は package, unsafe, native, trusted, allow, scope, dependencies (L2)。
    if let Some(d) = v.get("trusted").and_then(|x| x.as_table()) {
        blank(&mut lines);
        put(&mut lines, a, "trusted");
        lines.push("[trusted]".into());
        for (dn, dv) in d {
            put(&mut lines, a, &format!("trusted.{}", dn));
            lines.push(format!("{} = {}", dn, emit_inline_table(dv)));
        }
    }
    // L2: `[allow]` (名前 → 葉の配列)・`[scope]` (葉 → 範囲の配列) と `[scope.<依存>]`。キーの順は名前順 (toml の表の順)。
    if let Some(d) = v.get("allow").and_then(|x| x.as_table()) {
        blank(&mut lines);
        put(&mut lines, a, "allow");
        lines.push("[allow]".into());
        for (k, val) in d {
            put(&mut lines, a, &format!("allow.{}", k));
            lines.push(format!("{} = {}", emit_key(k), emit_any(val)));
        }
    }
    if let Some(d) = v.get("scope").and_then(|x| x.as_table()) {
        if d.values().any(|x| !x.is_table()) || d.is_empty() {
            blank(&mut lines);
            put(&mut lines, a, "scope");
            lines.push("[scope]".into());
            for (k, val) in d.iter().filter(|(_, x)| !x.is_table()) {
                put(&mut lines, a, &format!("scope.{}", k));
                lines.push(format!("{} = {}", emit_key(k), emit_any(val)));
            }
        }
        for (dn, dt) in d.iter().filter_map(|(k, x)| Some((k, x.as_table()?))) {
            blank(&mut lines);
            put(&mut lines, a, &format!("scope.{}", dn));
            lines.push(format!("[scope.{}]", emit_key(dn)));
            for (k, val) in dt {
                put(&mut lines, a, &format!("scope.{}.{}", dn, k));
                lines.push(format!("{} = {}", emit_key(k), emit_any(val)));
            }
        }
    }
    if let Some(d) = v.get("dependencies").and_then(|x| x.as_table()) {
        blank(&mut lines);
        put(&mut lines, a, "dependencies");
        lines.push("[dependencies]".into());
        for (dn, dv) in d {
            put(&mut lines, a, &format!("dependencies.{}", dn));
            lines.push(format!("{} = {}", dn, emit_inline_table(dv)));
        }
    }
    put(&mut lines, a, "");
    finish(lines)
}

fn emit_value(v: &Value) -> String {
    match v {
        Value::String(s) => canon_str(s),
        Value::Integer(i) => i.to_string(),
        // `[trusted]` の項目の値 (`{ hash = "…" }`)。
        Value::Table(_) => emit_inline_table(v),
        // 検査が通る形には現れない (読み込み側が弾く)。
        other => other.to_string(),
    }
}

/// lock の版 4 の記録の値 (文字列・整数・真偽・配列・インラインの表を 1 行に)。表の鍵は名前順 (toml の表の順)。
pub fn emit_any(v: &Value) -> String {
    match v {
        Value::String(s) => canon_str(s),
        Value::Array(a) => format!("[{}]", a.iter().map(emit_any).collect::<Vec<_>>().join(", ")),
        Value::Table(t) if t.is_empty() => "{}".into(),
        // 裸で書けない鍵 (`"io.fs"` のような点つき) は引用符で囲む (囲まないと点が入れ子の表に読まれる)。
        Value::Table(t) => format!(
            "{{ {} }}",
            t.iter()
                .map(|(k, x)| {
                    let bare = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
                    format!("{} = {}", if bare { k.clone() } else { canon_str(k) }, emit_any(x))
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.to_string(),
    }
}

fn emit_array(v: &Value) -> String {
    let items: Vec<String> = v.as_array().map(|a| a.iter().map(emit_value).collect()).unwrap_or_default();
    format!("[{}]", items.join(", "))
}

fn emit_inline_table(v: &Value) -> String {
    match v.as_table() {
        Some(t) => {
            let items: Vec<String> = t
                .iter()
                .map(|(k, val)| {
                    let value = if k == "version" {
                        val.as_str()
                            .and_then(|s| crate::semver::parse_range(s).ok())
                            .map(|r| canon_str(&r.to_string()))
                            .unwrap_or_else(|| emit_value(val))
                    } else {
                        emit_value(val)
                    };
                    format!("{} = {}", k, value)
                })
                .collect();
            // 承認待ちの `[trusted]` の項目は `{}`。
            if items.is_empty() { "{}".into() } else { format!("{{ {} }}", items.join(", ")) }
        }
        None => emit_value(v),
    }
}

/// 文字列の正規形。エスケープは `.ksn` と同じ規則 (lexrules.rs): 構文上要るもの (`\\` と `\"`)、
/// 名前のあるもの (`\n` `\t` `\r`)、そのまま書けない文字の `\uXXXX` / `\UXXXXXXXX`。NFC に直す。
fn canon_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.nfc() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\u0000"),
            c if crate::lexrules::needs_u_escape(c) => {
                if c as u32 <= 0xFFFF {
                    out.push_str(&format!("\\u{:04x}", c as u32));
                } else {
                    out.push_str(&format!("\\U{:08x}", c as u32));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ------------------------------------------------------------ kasane.lock

/// 版 4 の最上位の鍵 (信頼の変換 3.5)。`ruleset` は段 3 の予約 (書かれていれば受ける)。
/// `scope` は L5 の根の `[scope]` の写し (表)。
/// `full_power` は L9 の根の `[scope]` の全権の印 (io.fs.write が /proc・/sys・/dev を覆う項目)。
const V4_TOP: [&str; 7] = ["ksn", "stdlib", "effect_table", "kir_hash", "scope", "full_power", "ruleset"];
/// 版 4 の `[[package]]` の記録の鍵 (正規形の順)。`panic_points`・`props` は段 3 の予約。
/// `unsafe_modules` は版 4 では無く、モジュール名は `trusted = { unsafe = { modules = [..] } }` に移った。
const V4_PKG: [&str; 9] = ["trusted", "full_power", "effects", "allow_expand", "externs", "unsafe_blocks", "panic_points", "props", "native_libs"];
/// 版 4 の `[[package.api]]` の鍵。`kir` は段 3 の予約。
const V4_API: [&str; 4] = ["fqn", "sig", "term", "kir"];

/// ロックの構造の検査 (L1〜L6) とコメントの割り当て。
/// `entries` は生の文面の `[[package]]` の順と同じ (TOML の配列は順を保つ)。
fn anchors_lock(v: &Value, raw: &str, findings: &mut Vec<Finding>) -> Anchors {
    let v4 = v.get("version").and_then(|x| x.as_integer()) == Some(crate::project::LOCK_VERSION);
    let entries: Vec<&Value> = v.get("package").and_then(|p| p.as_array()).map(|a| a.iter().collect()).unwrap_or_default();
    let name_of = |i: usize| -> String {
        entries.get(i).and_then(|e| e.get("name")).and_then(|n| n.as_str()).unwrap_or("~").to_string()
    };
    let mut a: Anchors = HashMap::new();
    let mut pending: Vec<String> = vec![];
    let mut idx = 0usize; // 現在の [[package]] の (生の文面での) 番号
    let mut in_pkg = false;
    let mut in_api = false; // [[package.api]] (版 2) の中
    let mut api_idx = 0usize; // 現在の [[package]] の中の api の項の番号
    let mut prev: Option<(String, usize, bool)> = None; // (名前, ヘッダの行, deps があったか)。L6 の検査用
    let mut dep_line: HashMap<String, usize> = HashMap::new();
    let mut nat_line: HashMap<String, usize> = HashMap::new();
    for (i, line) in raw.split('\n').enumerate() {
        let ln = i + 1;
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        match if t.starts_with('#') { Some(t) } else { trailing_comment(t) } {
            Some(c) => pending.push(c.to_string()),
            None => {}
        }
        if t.starts_with("[[") {
            let inner = t.trim_matches(|c| c == '[' || c == ']').trim();
            if inner == "package.api" {
                // 版 2: 公開の署名の記録 1 つ。前のコメントはこの項の先頭に置く。
                in_api = true;
                let n = name_of(idx.wrapping_sub(1));
                flush(&mut a, &mut pending, &format!("package:{}.api.{}", n, api_idx));
                api_idx += 1;
                continue;
            }
            if let Some((n, h, sd)) = prev.take() {
                close_entry(findings, n, h, sd);
            }
            in_pkg = inner == "package";
            in_api = false;
            api_idx = 0;
            if !in_pkg {
                findings.push(Finding { code: "E9007", line: ln, col: 1, msg: format!("unknown table {} in kasane.lock", t) });
            }
            let n = name_of(idx);
            idx += 1;
            flush(&mut a, &mut pending, &format!("package:{}", n));
            prev = Some((n, ln, false));
            continue;
        }
        if t.starts_with('[') {
            findings.push(Finding { code: "E9007", line: ln, col: 1, msg: format!("unknown table {} in kasane.lock", t) });
            continue;
        }
        let Some(k) = bare_key(t) else { continue };
        let n = name_of(idx.wrapping_sub(1));
        if in_api {
            match k {
                _ if (if v4 { &V4_API[..] } else { &V4_API[..2] }).contains(&k) => flush(&mut a, &mut pending, &format!("package:{}.api.{}k", n, api_idx.wrapping_sub(1))),
                _ => findings.push(Finding {
                    code: "E9007",
                    line: ln,
                    col: 1,
                    msg: format!("unknown key {} in [[package.api]] of kasane.lock", k),
                }),
            }
            continue;
        }
        if !in_pkg {
            if k == "version" || (v4 && V4_TOP.contains(&k)) {
                flush(&mut a, &mut pending, k);
            } else if k == "package" {
                // L5: インラインの配列表。
                findings.push(Finding {
                    code: "E9007",
                    line: ln,
                    col: 1,
                    msg: "inline `package = [...]` is not allowed in kasane.lock; write [[package]] tables".into(),
                });
            } else {
                findings.push(Finding { code: "E9007", line: ln, col: 1, msg: format!("unknown key {} in kasane.lock", k) });
            }
            continue;
        }
        let n = name_of(idx.wrapping_sub(1));
        let known = match k {
            "name" | "source" | "registry" | "repository" | "version" | "hash" | "deps" | "native_libs" => true,
            "unsafe_modules" => !v4,
            // L4: 記録 (api) を取ったときのソースの hash (`hash` と違うときだけ書く。`ksn update` が記録を保ったまま hash を進めたとき)。
            "recorded_from" => v4,
            _ => v4 && V4_PKG.contains(&k),
        };
        match k {
            _ if known => {
                if k == "deps" {
                    if let Some(p) = prev.as_mut() {
                        p.2 = true;
                    }
                    dep_line.insert(n.clone(), ln);
                }
                if k == "native_libs" {
                    nat_line.insert(n.clone(), ln);
                }
                flush(&mut a, &mut pending, &format!("package:{}.{}", n, k));
            }
            _ => {
                // L1: [[package]] の中の知らないキー。版 4 の `unsafe_modules` は移った先を示す。
                let to = if k == "unsafe_modules" { "; version 4 records the module names as `trusted = { unsafe = { modules = [..] } }`" } else { "" };
                findings.push(Finding {
                    code: "E9007",
                    line: ln,
                    col: 1,
                    msg: format!("unknown key {} in [[package]] {} of kasane.lock{}", k, n, to),
                });
            }
        }
    }
    if let Some((n, h, sd)) = prev.take() {
        close_entry(findings, n, h, sd);
    }
    // 版 4 の最上位の鍵の型 (`effect_table` は整数、ほかは文字列)。
    if v4 {
        for k in V4_TOP {
            let ok = match v.get(k) {
                None => true,
                Some(x) if k == "effect_table" || k == "kir_hash" => x.as_integer().is_some(),
                Some(x) if k == "scope" => x.as_table().is_some(),
                Some(x) if k == "full_power" => x.as_array().is_some(),
                Some(x) => x.as_str().is_some(),
            };
            if !ok {
                findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("{} of kasane.lock has the wrong type", k) });
            }
        }
        // L5・L9: 最上位の `scope` は範囲を付ける葉 → 正規形の項目の配列、`full_power` は文字列の配列。
        if let Some(t) = v.get("scope").and_then(|x| x.as_table()) {
            let leaves = crate::allow_scope::scoped_leaves();
            for (k, x) in t {
                if !leaves.contains(&k.as_str()) {
                    findings.push(Finding { code: "E9007", line: 1, col: 1, msg: format!("unknown key scope.{} in kasane.lock", k) });
                } else if !x.as_array().is_some_and(|a| a.iter().all(|i| crate::allow_scope::norm_item(k, i).is_ok_and(|n| n.to_value() == *i))) {
                    findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("scope.{} of kasane.lock must be an array of normal-form scope items", k) });
                }
            }
        }
        if v.get("full_power").is_some_and(|x| !strs(x)) {
            findings.push(Finding { code: "E9021", line: 1, col: 1, msg: "full_power of kasane.lock must be an array of strings".into() });
        }
    }
    // L2 / L3: deps の中身と native_libs の形。位置は生の文面の行。
    for e in &entries {
        let Some(n) = e.get("name").and_then(|x| x.as_str()) else { continue };
        match e.get("deps").map(|d| d.as_array()) {
            None => {}
            Some(None) => findings.push(Finding {
                code: "E9021",
                line: *dep_line.get(n).unwrap_or(&1),
                col: 1,
                msg: format!("deps of {} must be an array of strings", n),
            }),
            Some(Some(arr)) => {
                if arr.iter().any(|x| x.as_str().is_none()) {
                    findings.push(Finding {
                        code: "E9021",
                        line: *dep_line.get(n).unwrap_or(&1),
                        col: 1,
                        msg: format!("deps of {} must contain only strings", n),
                    });
                }
            }
        }
        // L2 (段 1a): `hash` と版 2 の記録 (`unsafe_modules` / `native_libs` / `[[package.api]]`) は git・registry・path の 3 種とも持つ。
        // `native_libs` は文字列の配列 (L2 と同じ扱い)。
        // 版 4 の `trusted` は表 (根の `[trusted]` の行の写しと unsafe のモジュール名)。
        if e.get("trusted").is_some_and(|t| !t.is_table()) {
            findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("trusted of {} must be a table", n) });
        }
        // 中身も根の `[trusted]` の行と同じ形 (項目 → `{ hash, reviewed_from }`、unsafe はモジュール名 `modules` も) に限る。
        for (item, x) in e.get("trusted").and_then(|t| t.as_table()).into_iter().flatten() {
            if !crate::project::TRUSTED_ITEMS.contains(&item.as_str()) {
                findings.push(Finding { code: "E9007", line: 1, col: 1, msg: format!("unknown key trusted.{} in [[package]] {} of kasane.lock", item, n) });
                continue;
            }
            let Some(it) = x.as_table() else {
                findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("trusted.{} of {} must be a table", item, n) });
                continue;
            };
            for (k, y) in it {
                let ok = match k.as_str() {
                    "hash" | "reviewed_from" => y.as_str().is_some_and(crate::project::is_sha256),
                    "modules" if item == "unsafe" => y.as_array().is_some_and(|a| a.iter().all(|m| m.is_str())),
                    _ => {
                        findings.push(Finding { code: "E9007", line: 1, col: 1, msg: format!("unknown key trusted.{}.{} in [[package]] {} of kasane.lock", item, k, n) });
                        continue;
                    }
                };
                if !ok {
                    findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("trusted.{}.{} of {} has the wrong form", item, k, n) });
                }
            }
        }
        // L5: 記録の鍵の中身の形 (知らない鍵は E9007、型の誤りは E9021。黙って受けない)。
        if v4 {
            rec_shape(findings, n, e);
        }
        // 停止の印は total か may_diverge だけ (ほかの値は比べられないので黙って受けない)。
        for ap in e.get("api").and_then(|a| a.as_array()).into_iter().flatten() {
            if let Some(t) = ap.get("term").filter(|t| !matches!(t.as_str(), Some("total" | "may_diverge"))) {
                let f = ap.get("fqn").and_then(|x| x.as_str()).unwrap_or("?");
                findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("term of {} in {} must be \"total\" or \"may_diverge\", not {}", f, n, t) });
            }
        }
        if let Some(arr) = e.get("native_libs").map(|x| x.as_array()) {
            let bad = matches!(arr, None) || arr.is_some_and(|a| a.iter().any(|x| x.as_str().is_none()));
            if bad {
                findings.push(Finding {
                    code: "E9021",
                    line: *nat_line.get(n).unwrap_or(&1),
                    col: 1,
                    msg: format!("native_libs of {} must be an array of strings", n),
                });
            }
        }
    }
    flush(&mut a, &mut pending, "");
    a
}

fn strs(x: &Value) -> bool {
    x.as_array().is_some_and(|a| a.iter().all(|s| s.is_str()))
}

/// L5: `[[package]]` の記録 (`full_power`・`effects`・`allow_expand`・`externs`・`unsafe_blocks`) の形 (lockapi::records_of の書く形)。
fn rec_shape(findings: &mut Vec<Finding>, n: &str, e: &Value) {
    fn table(findings: &mut Vec<Finding>, n: &str, what: String, x: &Value, keys: Option<&[&str]>, ok: &dyn Fn(&str, &Value) -> bool) {
        let Some(t) = x.as_table() else {
            findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("{} of {} must be a table", what, n) });
            return;
        };
        for (k, y) in t {
            if keys.is_some_and(|ks| !ks.contains(&k.as_str())) {
                findings.push(Finding { code: "E9007", line: 1, col: 1, msg: format!("unknown key {}.{} in [[package]] {} of kasane.lock", what, k, n) });
            } else if !ok(k, y) {
                findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("{}.{} of {} has the wrong form", what, k, n) });
            }
        }
    }
    let any_strs = |_: &str, y: &Value| strs(y);
    let any_str = |_: &str, y: &Value| y.is_str();
    if let Some(x) = e.get("full_power") {
        table(findings, n, "full_power".into(), x, Some(&["why", "fns"]), &any_strs);
    }
    if let Some(x) = e.get("effects") {
        table(findings, n, "effects".into(), x, Some(&["verified", "declared", "parents"]), &any_strs);
    }
    if let Some(x) = e.get("allow_expand") {
        table(findings, n, "allow_expand".into(), x, None, &any_strs);
    }
    let ext = |k: &str, y: &Value| if k == "uses" { strs(y) } else { y.is_str() };
    for (key, keys) in [("externs", &["fqn", "link", "symbol", "uses", "panics", "enforce"][..]), ("unsafe_blocks", &["fqn", "tag", "reason", "body"][..])] {
        match e.get(key).map(|x| x.as_array()) {
            None => {}
            Some(None) => findings.push(Finding { code: "E9021", line: 1, col: 1, msg: format!("{} of {} must be an array of tables", key, n) }),
            Some(Some(a)) => {
                for (i, x) in a.iter().enumerate() {
                    let ok: &dyn Fn(&str, &Value) -> bool = if key == "externs" { &ext } else { &any_str };
                    table(findings, n, format!("{}[{}]", key, i), x, Some(keys), ok);
                }
            }
        }
    }
}

/// L6: `[[package]]` に `deps` がない。
fn close_entry(findings: &mut Vec<Finding>, n: String, header_line: usize, saw_deps: bool) {
    if !saw_deps {
        findings.push(Finding {
            code: "E9021",
            line: header_line,
            col: 1,
            msg: format!("deps of {} are missing; run `ksn update`", n),
        });
    }
}

fn emit_lock(v: &Value, a: &Anchors) -> String {
    let mut lines: Vec<String> = vec![];
    put(&mut lines, a, "version");
    let ver = v.get("version").and_then(|x| x.as_integer()).unwrap_or(1);
    lines.push(format!("version = {}", ver));
    for k in V4_TOP {
        if let Some(x) = v.get(k) {
            put(&mut lines, a, k);
            lines.push(format!("{} = {}", k, emit_any(x)));
        }
    }
    let mut entries: Vec<&Value> = v.get("package").and_then(|p| p.as_array()).map(|x| x.iter().collect()).unwrap_or_default();
    entries.sort_by_key(|e| e.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string());
    for e in entries {
        let label = format!("package:{}", e.get("name").and_then(|n| n.as_str()).unwrap_or("~"));
        blank(&mut lines);
        put(&mut lines, a, &label);
        lines.push("[[package]]".into());
        let source = e.get("source").and_then(|s| s.as_str()).unwrap_or("");
        let is_registry = source.starts_with("registry+");
        // 版 3 は `version` (git/registry 依存は必須) と `registry`/`repository` (registry 依存) を記録する。
        // 順序は name, source, [registry], [repository], [version], [hash], deps, [unsafe_modules], [native_libs], [[package.api]]。
        let mut keys: Vec<&str> = vec!["name", "source"];
        if ver >= 3 {
            if is_registry { keys.push("registry"); }
            if is_registry { keys.push("repository"); }
            keys.push("version");
        }
        keys.push("hash");
        if ver >= 4 {
            keys.push("recorded_from");
        }
        keys.push("deps");
        for k in keys {
            if let Some(val) = e.get(k) {
                put(&mut lines, a, &format!("{}.{}", label, k));
                let s = if k == "deps" {
                    // `ksn update` が依存の名前順で書くので、正規形もその順にする。
                    let mut items: Vec<String> = val.as_array().map(|x| x.iter().map(emit_value).collect()).unwrap_or_default();
                    items.sort();
                    format!("[{}]", items.join(", "))
                } else {
                    emit_value(val)
                };
                lines.push(format!("{} = {}", k, s));
            }
        }
        // 版 2 の記録。`ksn update` (render_api) と同じ形と直し方で書く (git・registry・path の 3 種とも)。
        let q = |s: &str| Value::String(s.to_string()).to_string();
        if let Some(u) = e.get("unsafe_modules") {
            put(&mut lines, a, &format!("{}.unsafe_modules", label));
            let items: Vec<String> = u.as_array().map(|x| x.iter().map(|y| q(y.as_str().unwrap_or(""))).collect()).unwrap_or_default();
            lines.push(format!("unsafe_modules = [{}]", items.join(", ")));
        }
        // `[native]` の C のライブラリ。`ksn update` がバイト順で書くので、正規形もその順にする。
        if let Some(nl) = e.get("native_libs") {
            put(&mut lines, a, &format!("{}.native_libs", label));
            let mut items: Vec<String> = nl.as_array().map(|x| x.iter().map(|y| q(y.as_str().unwrap_or(""))).collect()).unwrap_or_default();
            items.sort();
            lines.push(format!("native_libs = [{}]", items.join(", ")));
        }
        // 版 4 の記録 (信頼の変換 3.5 の表の順。中身を作る段の前の鍵は書かれていれば受ける)。
        for k in &V4_PKG[..8] {
            if let Some(x) = e.get(*k) {
                put(&mut lines, a, &format!("{}.{}", label, k));
                lines.push(format!("{} = {}", k, emit_any(x)));
            }
        }
        if let Some(apis) = e.get("api").and_then(|x| x.as_array()) {
            for (i, ap) in apis.iter().enumerate() {
                put(&mut lines, a, &format!("{}.api.{}", label, i));
                lines.push("[[package.api]]".into());
                put(&mut lines, a, &format!("{}.api.{}k", label, i));
                lines.push(format!("fqn = {}", q(ap.get("fqn").and_then(|x| x.as_str()).unwrap_or(""))));
                lines.push(format!("sig = {}", q(ap.get("sig").and_then(|x| x.as_str()).unwrap_or(""))));
                for k in &V4_API[2..] {
                    if let Some(x) = ap.get(*k) {
                        lines.push(format!("{} = {}", k, emit_any(x)));
                    }
                }
            }
        }
    }
    put(&mut lines, a, "");
    finish(lines)
}

// ------------------------------------------------------------ 試験

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n";

    fn find<'a>(an: &'a Analyzed, code: &str) -> bool {
        an.findings.iter().any(|f| f.code == code)
    }

    #[test]
    fn canonical_toml_passes_and_is_a_fixpoint() {
        let an = analyze(Kind::Manifest, TOML);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(TOML));
    }

    #[test]
    fn canonical_lock_passes_and_matches_ksn_update() {
        let lock = "version = 1\n\n[[package]]\nname = \"lib\"\nsource = \"path+../lib\"\ndeps = []\n";
        let an = analyze(Kind::Lock, lock);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(lock));
    }

    #[test]
    fn version_2_lock_is_canonical_and_a_fixpoint() {
        // path 依存の版 2 (`ksn update` が書く形)。
        let lock = "version = 2\n\n[[package]]\nname = \"lib\"\nsource = \"path+../lib\"\ndeps = []\n";
        let an = analyze(Kind::Lock, lock);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(lock));
        // git 依存の版 2: `unsafe_modules` と `[[package.api]]` (記録された順のまま。sig は複数行になり得る)。
        let git = concat!(
            "version = 2\n\n[[package]]\nname = \"gl\"\nsource = \"git+https://x#abc\"\nhash = \"sha256:00\"\ndeps = []\n",
            "unsafe_modules = [\"gl.mem\"]\n[[package.api]]\nfqn = \"gl.double\"\nsig = \"fn gl.double(x: u32) -> u32 uses [] panics never pub\"\n",
            "[[package.api]]\nfqn = \"gl.ty\"\nsig = \"type gl.ty<u32> pub\\n    x\\nend gl.ty\"\n"
        );
        let an = analyze(Kind::Lock, git);
        // 記録はそのまま (順も) 保たれ、2 回目で変わらない (q() の書き方との差は 1 回目の E0020 で直る)。
        let canon = an.canon.expect("canon");
        for c in ["unsafe_modules = [\"gl.mem\"]", "fqn = \"gl.double\"", "fqn = \"gl.ty\"", "gl.double(x: u32)", "end gl.ty"] {
            assert!(canon.contains(c), "{} missing in {}", c, canon);
        }
        let again = analyze(Kind::Lock, &canon);
        assert!(again.findings.is_empty(), "{:?}", again.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(again.canon.as_deref(), Some(canon.as_str()));
        // L2: path 依存も hash と記録を持てる (`ksn update` が書く形のまま正規形)。
        let p = "version = 2\n\n[[package]]\nname = \"p\"\nsource = \"path+../p\"\nhash = \"sha256:00\"\ndeps = []\nunsafe_modules = []\n[[package.api]]\nfqn = \"p.one\"\nsig = \"fn p.one() -> u32 uses [] panics never pub\"\n";
        let an = analyze(Kind::Lock, p);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(p));
    }

    /// T1: `[trusted]` の受理と正規形 (節は native と dependencies の間、項目の値はインラインの表)。
    #[test]
    fn t1_trusted_table_is_accepted_and_canonical() {
        let h = format!("sha256:{}", "ab".repeat(32));
        let ok = format!("{}\n[trusted]\ndep = {{ link = {{ hash = \"{h}\" }}, unsafe = {{ hash = \"{h}\" }} }}\n\n[dependencies]\ndep = {{ path = \"../dep\" }}\n", &TOML[..TOML.len() - "\n[dependencies]\n".len()]);
        let an = analyze(Kind::Manifest, &ok);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(ok.as_str()));
        let v: Value = ok.parse().unwrap();
        let t = crate::project::trusted_of(&v);
        assert_eq!(t["dep"].get("unsafe"), Some(&Some(h.clone())));
        assert_eq!(t["dep"].get("link"), Some(&Some(h.clone())));
        assert!(t["dep"].get("native").is_none());
        // [dependencies] の後に書いた [trusted] は正規形の順に直る (E0020)。
        let late = format!("{}dep = {{ path = \"../dep\" }}\n\n[trusted]\ndep = {{ native = {{ hash = \"{h}\" }} }}\n", TOML);
        let an = analyze(Kind::Manifest, &late);
        assert!(find(&an, "E0020"), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert!(an.canon.unwrap().contains("[trusted]\ndep = { native = { hash = "));
        // 承認待ちの `{}` の項目は受けるが承認ではない (S5)。正規形も `{}` のまま。
        let pending = ok.replace(&format!("unsafe = {{ hash = \"{h}\" }}"), "unsafe = {}");
        assert!(pending.contains("unsafe = {} }"));
        let an = analyze(Kind::Manifest, &pending);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(pending.as_str()));
        let t = crate::project::trusted_of(&pending.parse::<Value>().unwrap());
        assert!(t["dep"].get("unsafe") == Some(&None) && t["dep"].get("link") == Some(&Some(h.clone())));
        // L6: 差分を見た承認の `reviewed_from` は受けて正規形 (鍵は名前順) に残す。
        let reviewed = ok.replace(&format!("unsafe = {{ hash = \"{h}\" }}"), &format!("unsafe = {{ hash = \"{h}\", reviewed_from = \"{h}\" }}"));
        let an = analyze(Kind::Manifest, &reviewed);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(reviewed.as_str()));
        // 形の誤り: 項目の無い行・hash の無い項目・知らない項目・reviewed_from の形・reviewed_from だけ・hash の形。
        for (bad, code) in [
            ("dep = {}".to_string(), "E9012"),
            ("dep = { unsafe = { by = \"me\" } }".into(), "E9012"),
            ("dep = { unsafe = true }".into(), "E9012"),
            (format!("dep = {{ io = {{ hash = \"{h}\" }} }}"), "E9007"),
            (format!("dep = {{ unsafe = {{ hash = \"{h}\", reviewed_from = \"sha256:00\" }} }}"), "E9012"),
            (format!("dep = {{ unsafe = {{ reviewed_from = \"{h}\" }} }}"), "E9012"),
            (format!("dep = {{ unsafe = {{ hash = \"{h}\", by = \"me\" }} }}"), "E9007"),
            ("dep = { unsafe = { hash = \"sha256:00\" } }".into(), "E9012"),
            (format!("dep = {{ unsafe = {{ hash = \"{}\" }} }}", h.to_uppercase()), "E9012"),
        ] {
            let m: Value = format!("{}\n[trusted]\n{}\n", TOML, bad).parse().unwrap();
            let errs = crate::project::validate_manifest(&m);
            assert!(errs.iter().any(|(c, _)| c == code), "{}: {:?}", bad, errs);
        }
        let m: Value = format!("trusted = 1\n{}", TOML).parse().unwrap();
        assert!(crate::project::validate_manifest(&m).iter().any(|(c, _)| c == "E9012"));
    }

    /// L2: `[allow]`・`[scope]` の正規形 (節の順は trusted の後・dependencies の前、点つきのキーは引用符、`[scope.<依存>]` は
    /// `[scope]` の後) と不動点。読めない範囲の字面は E9012 で整形しない。
    #[test]
    fn allow_and_scope_are_canonical() {
        let head = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\n";
        let raw = format!("{}\n[dependencies]\nd = {{ path = \"../d\" }}\n\n[scope.d]\n\"env.vars\" = [{{ prefix = \"D_\" }}]\n\n[scope]\n\"env.vars\" = [\"HOME\", {{ prefix = \"\" }}]\n\n[allow]\n\"t.sys\" = [\"process.spawn\"]\nd = [\"env\"]\n", head);
        let want = format!("{}\n[allow]\nd = [\"env\"]\n\"t.sys\" = [\"process.spawn\"]\n\n[scope]\n\"env.vars\" = [\"HOME\", {{ prefix = \"\" }}]\n\n[scope.d]\n\"env.vars\" = [{{ prefix = \"D_\" }}]\n\n[dependencies]\nd = {{ path = \"../d\" }}\n", head);
        assert_eq!(analyze(Kind::Manifest, &raw).canon.as_deref(), Some(want.as_str()));
        let an = analyze(Kind::Manifest, &want);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| &f.msg).collect::<Vec<_>>());
        for bad in ["[scope]\n\"io.fs.read\" = [\"a\\\\b\"]\n", "[scope]\n\"rand\" = [\"x\"]\n", "[allow]\nd = \"io\"\n", "[scope]\n\"env.vars\" = [{ name = \"X\" }]\n"] {
            let m: Value = format!("{}\n{}", head, bad).parse().unwrap();
            assert!(crate::project::validate_manifest(&m).iter().any(|(c, _)| c == "E9012"), "{}", bad);
            assert!(analyze(Kind::Manifest, &format!("{}\n{}", head, bad)).canon.is_none());
        }
    }

    /// `[native]` の正規形: 節の順は `package, unsafe, native, dependencies`、キーの順は `static, dynamic, search`。
    #[test]
    fn native_section_is_canonical() {
        let toml = concat!(
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n",
            "[unsafe]\nnative = true\n\n[native]\nstatic = [\"libfoo.a\"]\ndynamic = [\"m\", \"SDL3\"]\nsearch = [\"vendor\"]\n\n[dependencies]\n"
        );
        // 認めの無い `[native]` は意味の誤りで、ここでは整形せず (canon なし・findings なし)、読み込み側が E9024 を報告する。
        let noack = toml.replace("[unsafe]\nnative = true\n\n", "");
        let an = analyze(Kind::Manifest, &noack);
        assert!(an.findings.is_empty() && an.canon.is_none(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        let v: Value = noack.parse().unwrap();
        assert_eq!(crate::project::validate_manifest(&v).into_iter().map(|e| e.0).collect::<Vec<_>>(), vec!["E9024".to_string()]);
        let an = analyze(Kind::Manifest, toml);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(toml));
        // 逆順・節の入れ替えは E0020 (整形する)。
        for bad in [
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[unsafe]\nnative = true\n\n[native]\nsearch = [\"v\"]\nstatic = [\"a.a\"]\ndynamic = [\"m\"]\n\n[dependencies]\n",
            "[unsafe]\nnative = true\n\n[native]\nstatic = [\"libfoo.a\"]\ndynamic = [\"m\"]\n\n[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies]\n",
        ] {
            let an = analyze(Kind::Manifest, bad);
            assert!(find(&an, "E0020"), "{}: {:?}", bad, an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn native_libs_in_the_lock_are_canonical() {
        // git 依存の `native_libs` は `unsafe_modules` のあと、`[[package.api]]` の前。並びはバイト順。
        let lock = "version = 2\n\n[[package]]\nname = \"gl\"\nsource = \"git+https://x#abc\"\nhash = \"sha256:00\"\ndeps = []\nunsafe_modules = [\"gl.mem\"]\nnative_libs = [\"SDL3\", \"libz.a\"]\n";
        let an = analyze(Kind::Lock, lock);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(lock));
        // 逆順は E0020。
        let an = analyze(
            Kind::Lock,
            "version = 2\n\n[[package]]\nname = \"gl\"\nsource = \"git+https://x#abc\"\nhash = \"sha256:00\"\ndeps = []\nnative_libs = [\"libz.a\", \"SDL3\"]\nunsafe_modules = [\"gl.mem\"]\n",
        );
        assert!(find(&an, "E0020"), "{:?}", an.findings);
        // L2: path 依存も持てる。文字列の配列でなければ E9021。
        let an = analyze(Kind::Lock, "version = 2\n\n[[package]]\nname = \"p\"\nsource = \"path+../p\"\nhash = \"sha256:00\"\ndeps = []\nunsafe_modules = []\nnative_libs = [\"m\"]\n");
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        let an = analyze(Kind::Lock, "version = 2\n\n[[package]]\nname = \"p\"\nsource = \"path+../p\"\ndeps = []\nnative_libs = [1]\n");
        assert!(find(&an, "E9021") && an.canon.is_none(), "{:?}", an.findings);
    }

    #[test]
    fn deviations_become_e0020() {
        for bad in [
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 0x1\nentry = \"t.main\"\n",
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = 't.main'\n",
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"\"\"t.main\"\"\"\n",
            "package = { name = \"t\", version = \"0.1.0\", edition = 1 }\n",
            "[package]\n\"entry\" = \"t.main\"\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\n",
            "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n[dependencies.x]\npath = \"..\"\n",
        ] {
            let an = analyze(Kind::Manifest, bad);
            assert!(find(&an, "E0020"), "{}: {:?}", bad, an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        }
        for bad in ["version = 0x1\n", "version = 1\n\npackage = [{name = \"x\"}]\n"] {
            let an = analyze(Kind::Lock, bad);
            assert!(find(&an, "E0020") || find(&an, "E9007"), "{}: {:?}", bad, an.findings);
        }
    }

    #[test]
    fn lexical_rules_apply() {
        let an = analyze(Kind::Manifest, "\u{feff}[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n");
        assert!(find(&an, "E0004"));
        let an = analyze(Kind::Manifest, "# caf\u{65}\u{301}\n[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n");
        assert!(find(&an, "E0006"));
        let an = analyze(Kind::Lock, "version = 1\r\n");
        assert!(find(&an, "E0001"));
    }

    #[test]
    fn comments_survive_fmt_and_are_a_fixpoint() {
        let src = "# the package\n[package]\nname = \"t\" # main package\nversion = \"0.1.0\"\nedition = 1\nentry = \"t.main\"\n\n# deps below\n[dependencies]\nk = { path = \"../k\" } # local\n# trailing\n";
        let an = analyze(Kind::Manifest, src);
        let canon = an.canon.expect("canon");
        for c in ["# the package", "# main package", "# deps below", "# local", "# trailing"] {
            assert!(canon.contains(c), "{} missing in {}", c, canon);
        }
        let again = analyze(Kind::Manifest, &canon);
        assert!(!find(&again, "E0020"), "{:?}", again.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(again.canon.as_deref(), Some(canon.as_str()));
    }

    #[test]
    fn lock_structure_errors_block_fmt() {
        // 知らないキー・deps の省略・非文字列。
        let an = analyze(Kind::Lock, "version = 1\nextra = 2\n");
        assert!(find(&an, "E9007") && an.canon.is_none());
        let an = analyze(Kind::Lock, "version = 1\n\n[[package]]\nname = \"x\"\nsource = \"path+../x\"\n");
        assert!(find(&an, "E9021") && an.canon.is_none());
        let an = analyze(Kind::Lock, "version = 1\n\n[[package]]\nname = \"x\"\nsource = \"path+../x\"\ndeps = [1]\n");
        assert!(find(&an, "E9021") && an.canon.is_none());
    }

    /// 版 4: 点つきの鍵は引用符のまま正規形 (不動点)。`trusted` の中身と `term` の値も確かめる。
    #[test]
    fn v4_lock_values_are_checked_and_dotted_keys_stay_quoted() {
        let head = "version = 4\n\n[[package]]\nname = \"x\"\nsource = \"path+../x\"\nhash = \"sha256:00\"\ndeps = []\n";
        let ok = format!("{}trusted = {{}}\nallow_expand = {{ \"io.fs\" = [\"io.fs.read\"] }}\n", head);
        let an = analyze(Kind::Lock, &ok);
        assert!(an.findings.is_empty(), "{:?}", an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        assert_eq!(an.canon.as_deref(), Some(ok.as_str()));
        let h = format!("sha256:{}", "a".repeat(64));
        let good = format!("{}trusted = {{ unsafe = {{ hash = \"{h}\", modules = [\"x\"], reviewed_from = \"{h}\" }} }}\n", head);
        assert!(analyze(Kind::Lock, &good).findings.is_empty(), "{:?}", analyze(Kind::Lock, &good).findings.iter().map(|f| &f.msg).collect::<Vec<_>>());
        for (bad, code) in [
            ("trusted = { bogus = 1 }\n", "E9007"),
            ("trusted = { unsafe = { hash = \"x\" } }\n", "E9021"),
            ("trusted = { link = { modules = [\"x\"] } }\n", "E9007"),
            ("trusted = { link = 1 }\n", "E9021"),
            ("trusted = {}\n[[package.api]]\nfqn = \"x.f\"\nsig = \"fn x.f() -> () uses [] panics never pub\"\nterm = \"forever\"\n", "E9021"),
            ("trusted = {}\n[[package.api]]\nfqn = \"x.f\"\nsig = \"fn x.f() -> () uses [] panics never pub\"\nterm = 3\n", "E9021"),
            ("trusted = {}\nfull_power = { fns = 3, why = [] }\n", "E9021"),
            ("trusted = {}\nfull_power = { bogus = \"x\", why = [] }\n", "E9007"),
            ("trusted = {}\neffects = { declared = 7 }\n", "E9021"),
            ("trusted = {}\neffects = { zz = [] }\n", "E9007"),
            ("trusted = {}\nexterns = [5]\n", "E9021"),
            ("trusted = {}\nunsafe_blocks = [{ fqn = \"x.f\", bogus = \"y\" }]\n", "E9007"),
            ("trusted = {}\nallow_expand = { io = 1 }\n", "E9021"),
        ] {
            let an = analyze(Kind::Lock, &format!("{}{}", head, bad));
            assert!(find(&an, code), "{}: {:?}", bad, an.findings.iter().map(|f| (&f.code, &f.msg)).collect::<Vec<_>>());
        }
    }
}
