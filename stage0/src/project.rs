//! パッケージ(kasane.toml)・標準ライブラリの読み込み (stage0)。Python 参照実装 ksn/project.py の移植。

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::program::{load_file, Def};

pub const RESERVED_NAMES: &[&str] = &[
    "fn", "type", "enum", "trait", "impl", "const", "static", "extern", "test", "end", "import", "let", "mut", "if",
    "else", "match", "loop", "while", "for", "in", "break", "continue", "return", "true", "false", "self", "Self",
    "pub", "uses", "panics", "stack", "impls", "derive", "linear", "layout", "requires", "unsafe", "move", "with", "capture",
    "dyn", "blanket", "link", "never", "may", "async", "await", "where", "ref", "as", "i8", "i16", "i32", "i64",
    "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str", "core", "alloc",
    "std", "ksn",
];
pub const BUNDLED: &[&str] = &["core", "alloc", "std"];

#[derive(Debug, Clone)]
pub struct ProjectError {
    pub code: String,
    pub msg: String,
}
pub fn perr<T>(code: &str, msg: impl Into<String>) -> Result<T, ProjectError> {
    Err(ProjectError { code: code.into(), msg: msg.into() })
}

#[derive(Debug, Clone)]
pub struct PErr {
    pub code: String,
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

/// パース系のエラー文字列 "CODE|LINE|COL|MSG" を分解する。
pub fn decode_err(s: &str) -> PErr {
    let parts: Vec<&str> = s.splitn(4, '|').collect();
    if parts.len() == 4 && parts[0].starts_with('E') {
        if let (Ok(l), Ok(c)) = (parts[1].parse(), parts[2].parse()) {
            return PErr { code: parts[0].into(), line: l, col: c, msg: parts[3].into() };
        }
    }
    PErr { code: "E0002".into(), line: 1, col: 1, msg: s.to_string() }
}

pub fn norm(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

// ------------------------------------------------------------ 未保存バッファの上書き (ksn lsp 用)
// パスごとに「ディスクの代わりに読む本文」を持つ。空の間は従来どおりディスクだけを読む。
static OVERLAY: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

fn overlay_key(path: &str) -> String {
    let p = Path::new(path);
    if p.is_absolute() {
        norm(p)
    } else {
        norm(&std::env::current_dir().unwrap_or_default().join(p))
    }
}

/// 上書き本文を設定する (`None` で解除)。
pub fn overlay_set(path: &str, text: Option<String>) {
    let mut g = OVERLAY.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(Default::default);
    match text {
        Some(t) => m.insert(overlay_key(path), t),
        None => m.remove(&overlay_key(path)),
    };
}

fn overlay_get(path: &str) -> Option<String> {
    let g = OVERLAY.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().filter(|m| !m.is_empty()).and_then(|m| m.get(&overlay_key(path)).cloned())
}

/// 上書きがあればそれを、なければディスクの本文を返す (`overlay_hide` したパスは `None`)。
pub fn read_text(path: &str) -> Option<String> {
    match overlay_get(path) {
        Some(t) if t == HIDDEN => None,
        Some(t) => Some(t),
        None => fs::read_to_string(path).ok(),
    }
}

/// 上書き側で「存在しない」ことにするパス (改名の検証用)。空文字の本文で表す。
pub fn overlay_hide(path: &str) {
    overlay_set(path, Some(HIDDEN.to_string()));
}
const HIDDEN: &str = "\u{0}hidden\u{0}";

/// 上書きの全消去。
pub fn overlay_clear() {
    let mut g = OVERLAY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = g.as_mut() {
        m.clear();
    }
}

fn overlay_paths_under(dir: &str) -> Vec<String> {
    let g = OVERLAY.lock().unwrap_or_else(|e| e.into_inner());
    let pre = format!("{}/", dir);
    g.as_ref()
        .map(|m| m.keys().filter(|k| k.starts_with(&pre) && (k.ends_with(".ksn") || k.ends_with(".ksnh"))).cloned().collect())
        .unwrap_or_default()
}

pub struct Source {
    pub path: String,
    #[allow(dead_code)]
    pub module: String,
    pub text: String,
    pub lines: Vec<String>,
    pub defs: Vec<Def>,
    pub error: Option<PErr>,
    /// 誤りのある定義ごとの (始めの行, 終わりの行, 誤り)。`error` は先頭の 1 件。構造の誤りはファイル全体の 1 件。
    pub all_errors: Vec<(usize, usize, PErr)>,
    /// `tests/` 配下の統合テストのファイルか (3.2)。
    pub is_test: bool,
    /// `.ksnh` から読んだソースのとき、横の `.ksn` の本文 (無ければ `None`)。`path` は `.ksnh`。
    pub ksn: Option<String>,
}

pub fn module_of(path: &str, root: &str) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path).trim_start_matches('/');
    let m = rel
        .trim_end_matches(".ksnh")
        .trim_end_matches(".ksn")
        .trim_end_matches(".sig");
    m.replace('/', ".")
}

/// ソースを読む。不正な UTF-8 のときは置き換えた本文と、最初の不正なバイトの (行, 列) を返す (E0007)。
fn read_source(path: &str) -> (String, Option<(usize, usize)>) {
    if let Some(t) = overlay_get(path) {
        return (t, None);
    }
    let bytes = fs::read(path).unwrap_or_default();
    match String::from_utf8(bytes) {
        Ok(t) => (t, None),
        Err(e) => {
            let at = e.utf8_error().valid_up_to();
            let head = String::from_utf8_lossy(&e.as_bytes()[..at]).to_string();
            let line = head.matches('\n').count() + 1;
            let col = head.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            (String::from_utf8_lossy(e.as_bytes()).to_string(), Some((line, col)))
        }
    }
}

impl Source {
    /// 不正な UTF-8 だったファイルは E0007 (ほかの字句エラーより優先)。
    fn mark_bad_utf8(&mut self, bad: Option<(usize, usize)>) {
        if let Some((line, col)) = bad {
            let e = PErr { code: "E0007".into(), line, col, msg: "invalid UTF-8 byte sequence (source files must be valid UTF-8)".into() };
            self.all_errors = vec![(1, self.lines.len().max(1), e.clone())];
            self.error = Some(e);
        }
    }

    pub fn load(path: &str, srcdir: &str) -> Source {
        let (text, bad) = read_source(path);
        let mut src = Source::from_text(path, srcdir, text);
        src.mark_bad_utf8(bad);
        src.attach_ksn();
        src
    }

    /// `.ksnh` のソースに、横の `.ksn` の本文を付ける。
    fn attach_ksn(&mut self) {
        if let Some(stem) = self.path.strip_suffix(".ksnh") {
            self.ksn = read_text(&format!("{}.ksn", stem));
        }
    }

    pub fn from_text(path: &str, srcdir: &str, text: String) -> Source {
        let module = module_of(path, srcdir);
        Source::from_text_in(path, module, text, false)
    }

    /// `tests/` 配下のファイル。モジュール名は `<パッケージ>.tests.<ファイル>` (3.2 / 3.6)。
    pub fn load_test(path: &str, testsdir: &str, pkg: &str) -> Source {
        let (text, bad) = read_source(path);
        let module = format!("{}.tests.{}", pkg, module_of(path, testsdir));
        let mut src = Source::from_text_in(path, module, text, true);
        src.mark_bad_utf8(bad);
        src.attach_ksn();
        src
    }

    /// テキストから `tests/` 配下のファイルを作る (`ksn test` が `///` のコード例を読み込むときに使う。3.2)。
    pub fn from_text_test(path: &str, testsdir: &str, pkg: &str, text: String) -> Source {
        let module = format!("{}.tests.{}", pkg, module_of(path, testsdir));
        Source::from_text_in(path, module, text, true)
    }

    fn from_text_in(path: &str, module: String, text: String, is_test: bool) -> Source {
        let lines = text.split('\n').map(String::from).collect();
        crate::refs_check::remember(path, &text);
        let (defs, all_errors) = match crate::program::load_file_all(path, &module, &text) {
            Ok(d) => (d, vec![]),
            Err(v) => (vec![], v.into_iter().map(|(a, b, e)| (a, b, decode_err(&e))).collect()),
        };
        let error = all_errors.first().map(|e| e.2.clone());
        Source { path: path.to_string(), module, text, lines, defs, error, all_errors, is_test, ksn: None }
    }
}

pub struct Package {
    pub name: String,
    pub root: PathBuf,
    pub manifest: toml::Value,
    pub sources: Vec<Source>,
    /// 依存として読んだときの取得元 (`git+<URL>#<rev>` / `path+<ルートからの相対パス>` / `registry+<index>#<commit>`)。ルートは空。
    pub source: String,
    /// レジストリ依存のときその取得元リポジトリ URL (`repository` 欄)。ロック v3 に記録する。
    pub repository: Option<String>,
}

impl Package {
    #[allow(dead_code)]
    pub fn defs(&self) -> Vec<Def> {
        self.sources.iter().flat_map(|s| s.defs.clone()).collect()
    }
    pub fn entry(&self) -> Option<String> {
        self.manifest.get("package").and_then(|p| p.get("entry")).and_then(|e| e.as_str()).map(String::from)
    }
}

pub fn read_manifest(root: &Path) -> Result<toml::Value, ProjectError> {
    let p = root.join("kasane.toml");
    let text = match read_text(&norm(&p)) {
        Some(t) => t,
        None => return perr("E9001", format!("kasane.toml not found in {}", norm(root))),
    };
    text.parse::<toml::Value>().or_else(|e| perr("E9002", format!("invalid kasane.toml: {}", e)))
}

fn is_name(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_lowercase()) && cs.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `git` 依存の URL。HTTPS・SSH・file と、ローカルパスを許す (8.1)。
fn valid_git_url(s: &str) -> bool {
    if s.is_empty() || s.starts_with('-') {
        return false;
    }
    match s.split_once("://") {
        Some((scheme, rest)) => matches!(scheme, "https" | "ssh" | "file") && !rest.is_empty(),
        None => true,
    }
}

/// レジストリの URL は HTTPS か SSH だけ (8.1)。
fn valid_registry_url(s: &str) -> bool {
    ["https://", "ssh://"].iter().any(|prefix| s.starts_with(prefix) && s.len() > prefix.len())
}

/// Git の commit ID は小文字 40 桁の 16 進 (8.1)。
fn valid_rev(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// `[native]` の C のライブラリの指定 (3.8)。`static` は静的アーカイブのパス、`dynamic` は `-l` のライブラリ名、
/// `search` はリンク時の探索先のディレクトリ。相対パスはパッケージのルート (`kasane.toml` のある場所) から。
/// 依存パッケージの `[native]` は読まず (リンクの追加は利用者の明示のままでいる)、`kasane.lock` に記録して比べる (8.1)。
#[derive(Debug, Clone, Default)]
pub struct NativeLibs {
    pub archives: Vec<String>,
    pub dynamic: Vec<String>,
    pub search: Vec<String>,
}

/// `[native]` の三つの配列 (無ければ空)。
pub fn native_libs(m: &toml::Value) -> NativeLibs {
    let get = |k: &str| -> Vec<String> {
        m.get("native")
            .and_then(|n| n.get(k))
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default()
    };
    NativeLibs { archives: get("static"), dynamic: get("dynamic"), search: get("search") }
}

/// `[trusted]` の項目 (面) の名前。
pub const TRUSTED_ITEMS: &[&str] = &["unsafe", "link", "native"];

pub fn is_sha256(s: &str) -> bool {
    s.strip_prefix("sha256:").map_or(false, |h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// 根の `[trusted]`: 依存名 → 項目 (unsafe・link・native) → 面の hash。`m` には根の manifest だけを渡す
/// (依存の kasane.toml の `[trusted]` は効かせない)。validate_manifest を通った manifest を前提にする。
/// hash の無い承認待ちの項目 (`unsafe = {}`) は `None` (承認ではないが、診断で「承認待ち」と言い分けるために載せる)。
pub fn trusted_of(m: &toml::Value) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, Option<String>>> {
    let Some(t) = m.get("trusted").and_then(|t| t.as_table()) else { return Default::default() };
    t.iter()
        .map(|(dn, dv)| {
            let items = dv.as_table().into_iter().flatten().map(|(item, iv)| (item.clone(), iv.get("hash").and_then(|h| h.as_str()).map(String::from)));
            (dn.clone(), items.collect())
        })
        .collect()
}

/// `[unsafe] native = true` があるか。
pub fn native_acknowledged(m: &toml::Value) -> bool {
    m.get("unsafe").and_then(|u| u.get("native")).and_then(|b| b.as_bool()) == Some(true)
}

impl NativeLibs {
    pub fn is_empty(&self) -> bool {
        self.archives.is_empty() && self.dynamic.is_empty() && self.search.is_empty()
    }

    /// `static` のアーカイブの名前 (`native/libksnui.a` → `ksnui`)。
    pub fn static_names(&self) -> Vec<String> {
        self.archives
            .iter()
            .filter_map(|f| Path::new(f).file_name()?.to_str().map(String::from))
            .map(|f| {
                let f = f.strip_suffix(".a").or_else(|| f.strip_suffix(".lib")).unwrap_or(&f).to_string();
                f.strip_prefix("lib").map(String::from).unwrap_or(f)
            })
            .collect()
    }

    /// extern の `link "<名前>:記号"` に書ける名前 (T7、決定 S1): `static` のアーカイブの名前と `dynamic` の名前。
    pub fn link_names(&self) -> Vec<String> {
        let mut v = self.static_names();
        v.extend(self.dynamic.iter().cloned());
        v.sort();
        v.dedup();
        v
    }

    /// リンカに渡す引数 (`-L<探索先>`・アーカイブのパス・`-l<名前>`)。`root` はパッケージのルート (相対パスの起点)。
    pub fn link_args(&self, root: &Path) -> Vec<String> {
        let mut a: Vec<String> = vec![];
        for d in &self.search {
            a.push(format!("-L{}", root.join(d).display()));
        }
        for f in &self.archives {
            a.push(root.join(f).display().to_string());
        }
        for n in &self.dynamic {
            a.push(format!("-l{}", n));
        }
        a
    }
}

pub fn validate_manifest(m: &toml::Value) -> Vec<(String, String)> {
    let mut errs: Vec<(String, String)> = vec![];
    let e = |c: &str, m: String| (c.to_string(), m);
    let empty = toml::map::Map::new();
    let pk = m.get("package").and_then(|p| p.as_table()).unwrap_or(&empty);
    let name = pk.get("name").and_then(|n| n.as_str());
    match name {
        Some(n) if is_name(n) => {
            if RESERVED_NAMES.contains(&n) {
                errs.push(e("E9004", format!("package name '{}' is reserved", n)));
            }
        }
        _ => errs.push(e("E9003", "package.name must match [a-z][a-z0-9_]*".into())),
    }
    let ver_ok = pk.get("version").and_then(|v| v.as_str()).map_or(false, |v| crate::semver::parse_version(v).is_ok());
    if !ver_ok {
        errs.push(e("E9005", "package.version must be MAJOR.MINOR.PATCH without leading zeros, pre-release, or build metadata".into()));
    }
    if !pk.get("edition").map_or(false, |v| v.is_integer()) {
        errs.push(e("E9006", "package.edition must be an integer".into()));
    }
    // T17: entry が文字列でないと黙ってライブラリ扱いになるので誤りにする (設計_tomlとlockの書き方.md 7 章)。
    if let Some(ev) = pk.get("entry") {
        if ev.as_str().is_none() {
            errs.push(e("E9007", "package.entry must be a string".into()));
        }
    }
    for k in pk.keys() {
        if !["name", "version", "edition", "entry"].contains(&k.as_str()) {
            errs.push(e("E9007", format!("unknown key package.{}", k)));
        }
    }
    if let Some(deps_value) = m.get("dependencies") {
        if deps_value.as_table().is_none() {
            errs.push(e("E9008", "dependencies must be a table".into()));
        }
        let deps = deps_value.as_table().unwrap_or(&empty);
        let range_ok = |v: &toml::Value| v.as_str().map_or(false, |s| crate::semver::parse_range(s).is_ok());
        for (dn, dv) in deps {
            if BUNDLED.contains(&dn.as_str()) || dn == "ksn" {
                errs.push(e("E9004", format!("dependency name '{}' is reserved", dn)));
            }
            if !is_name(dn) {
                errs.push(e("E9003", format!("dependency name '{}' must match [a-z][a-z0-9_]*", dn)));
            }
            if name == Some(dn.as_str()) {
                errs.push(e("E9011", format!("package {} depends on itself", dn)));
            }
            let Some(t) = dv.as_table() else {
                errs.push(e("E9008", format!("dependency {}: must be a table", dn)));
                continue;
            };
            for k in t.keys() {
                match k.as_str() {
                    "path" | "git" | "registry" | "rev" | "version" => {}
                    "tag" => errs.push(e("E9008", format!("dependency {}: tag is not supported; use version", dn))),
                    _ => errs.push(e("E9007", format!("unknown key dependencies.{}.{}", dn, k))),
                }
            }
            let source_count = [t.contains_key("path"), t.contains_key("git"), t.contains_key("registry")].into_iter().filter(|x| *x).count();
            if source_count != 1 {
                errs.push(e("E9008", format!("dependency {}: exactly one of path, git, or registry is required", dn)));
                continue;
            }
            if t.contains_key("path") {
                if t.get("path").and_then(|p| p.as_str()).map_or(true, |p| p.is_empty()) {
                    errs.push(e("E9008", format!("dependency {}: path must be a non-empty string", dn)));
                }
                if t.contains_key("rev") {
                    errs.push(e("E9008", format!("dependency {}: path dependencies take no rev", dn)));
                }
                if t.contains_key("version") {
                    errs.push(e("E9008", format!("dependency {}: path dependencies take no version", dn)));
                }
            } else if t.contains_key("git") {
                if t.get("git").and_then(|g| g.as_str()).map_or(true, |u| !valid_git_url(u)) {
                    errs.push(e("E9008", format!("dependency {}: git must be an HTTPS, SSH, file, or local-path URL", dn)));
                }
                match (t.get("rev"), t.get("version")) {
                    (Some(_), Some(_)) | (None, None) => {
                        errs.push(e("E9008", format!("dependency {}: git requires exactly one of rev or version", dn)));
                    }
                    _ => {}
                }
                if let Some(rev) = t.get("rev") {
                    if rev.as_str().map_or(true, |r| !valid_rev(r)) {
                        errs.push(e("E9008", format!("dependency {}: git rev must be 40 lowercase hexadecimal digits", dn)));
                    }
                }
                if let Some(version) = t.get("version") {
                    if !range_ok(version) {
                        errs.push(e("E9008", format!("dependency {}: version must be a valid range", dn)));
                    }
                }
            } else {
                if t.get("registry").and_then(|r| r.as_str()).map_or(true, |u| !valid_registry_url(u)) {
                    errs.push(e("E9008", format!("dependency {}: registry must be an HTTPS or SSH URL", dn)));
                }
                if let Some(version) = t.get("version") {
                    if !range_ok(version) {
                        errs.push(e("E9008", format!("dependency {}: version must be a valid range", dn)));
                    }
                } else {
                    errs.push(e("E9008", format!("dependency {}: registry requires version", dn)));
                }
                if t.contains_key("rev") {
                    errs.push(e("E9008", format!("dependency {}: registry dependencies take no rev", dn)));
                }
            }
        }
    }
    // [unsafe] modules = ["app.sys"]: unsafe / extern / 生ポインタを許すモジュール (3.5)。
    if let Some(u) = m.get("unsafe") {
        match u.as_table() {
            None => errs.push(e("E9012", "[unsafe] must be a table".into())),
            Some(t) => {
                for (k, v) in t {
                    if k == "native" {
                        if v.as_bool().is_none() {
                            errs.push(e("E9012", "unsafe.native must be true or false".into()));
                        }
                        continue;
                    }
                    if k != "modules" {
                        errs.push(e("E9007", format!("unknown key unsafe.{}", k)));
                        continue;
                    }
                    let Some(arr) = v.as_array() else {
                        errs.push(e("E9012", "unsafe.modules must be an array of module names".into()));
                        continue;
                    };
                    for it in arr {
                        let Some(mn) = it.as_str() else {
                            errs.push(e("E9012", "unsafe.modules must contain strings".into()));
                            continue;
                        };
                        let comps: Vec<&str> = mn.split('.').collect();
                        if !comps.iter().all(|c| is_name(c)) {
                            errs.push(e("E9012", format!("unsafe.modules: invalid module name '{}'", mn)));
                        } else if name.map_or(true, |n| comps[0] != n) {
                            errs.push(e("E9012", format!("unsafe.modules: '{}' is not a module of this package", mn)));
                        }
                    }
                }
            }
        }
    }
    // [native] static / dynamic / search: C のライブラリを実行ファイルにリンクする (3.8)。
    if let Some(n) = m.get("native") {
        match n.as_table() {
            None => errs.push(e("E9012", "[native] must be a table".into())),
            Some(t) => {
                for (k, v) in t {
                    if !["static", "dynamic", "search"].contains(&k.as_str()) {
                        errs.push(e("E9007", format!("unknown key native.{}", k)));
                        continue;
                    }
                    let Some(arr) = v.as_array() else {
                        errs.push(e("E9012", format!("native.{} must be an array of strings", k)));
                        continue;
                    };
                    for it in arr {
                        let Some(s) = it.as_str() else {
                            errs.push(e("E9012", format!("native.{} must contain strings", k)));
                            continue;
                        };
                        // リンカの引数になるので、空や `-` 始まり (オプションと誤解される) は受けない。
                        if s.is_empty() || s.starts_with('-') {
                            errs.push(e("E9012", format!("native.{}: `{}` is not a library name or path", k, s)));
                        }
                        // `dynamic` は `-l<名前>` の名前なので、`lib:名前` の形・パス区切り・拡張子は書けない。
                        if k == "dynamic" && (s.contains(':') || s.contains('/') || s.contains('\\') || s.contains('.')) {
                            errs.push(e("E9012", format!("native.dynamic: `{}` is a library name (no `:`, no path separator, no extension)", s)));
                        }
                    }
                }
            }
        }
    }
    // [native] を持つパッケージ (依存を含む) は `[unsafe] native = true` で明示する (起動時に C のコードが走りうるため)。
    if !native_libs(m).is_empty() && !native_acknowledged(m) {
        errs.push(e("E9024", "[native] libraries are declared but not acknowledged: add `native = true` to the [unsafe] table in kasane.toml".into()));
    }
    // [trusted] 依存名 = { unsafe|link|native = { hash = "sha256:…" } } (信頼の変換 3.1、決定 K23)。
    // 効くのは根の manifest だけ (trusted_of)。hash の無い `{}` の項目は承認待ちとして受ける (S5、decisions/README.md)。
    if let Some(tr) = m.get("trusted") {
        match tr.as_table() {
            None => errs.push(e("E9012", "[trusted] must be a table".into())),
            Some(t) => {
                for (dn, dv) in t {
                    if !is_name(dn) {
                        errs.push(e("E9003", format!("trusted: dependency name '{}' must match [a-z][a-z0-9_]*", dn)));
                    }
                    let items = match dv.as_table() {
                        Some(it) if !it.is_empty() => it,
                        _ => {
                            errs.push(e("E9012", format!("trusted.{} must be a table of unsafe, link, or native", dn)));
                            continue;
                        }
                    };
                    for (item, iv) in items {
                        if !TRUSTED_ITEMS.contains(&item.as_str()) {
                            errs.push(e("E9007", format!("unknown key trusted.{}.{}", dn, item)));
                            continue;
                        }
                        let Some(it) = iv.as_table() else {
                            errs.push(e("E9012", format!("trusted.{}.{} must be {{ hash = \"sha256:…\" }} (or {{}} while awaiting approval)", dn, item)));
                            continue;
                        };
                        for (k, hv) in it {
                            match k.as_str() {
                                "hash" if hv.as_str().map_or(false, is_sha256) => {}
                                "hash" => errs.push(e("E9012", format!("trusted.{}.{}.hash must be \"sha256:\" and 64 lowercase hexadecimal digits", dn, item))),
                                // 差分を見た承認の元の面の hash (L6。書くのは `ksn lock --accept 依存@<トークン>` だけ)。
                                "reviewed_from" if hv.as_str().map_or(false, is_sha256) => {}
                                "reviewed_from" => errs.push(e("E9012", format!("trusted.{}.{}.reviewed_from must be \"sha256:\" and 64 lowercase hexadecimal digits", dn, item))),
                                _ => errs.push(e("E9007", format!("unknown key trusted.{}.{}.{}", dn, item, k))),
                            }
                        }
                        if !it.is_empty() && !it.contains_key("hash") {
                            errs.push(e("E9012", format!("trusted.{}.{} requires hash", dn, item)));
                        }
                    }
                }
            }
        }
    }
    // L2: `[allow]`・`[scope]` の形 (葉の意味と上限は根の検査 allow_scope::check)。
    crate::allow_scope::validate(m, &mut errs);
    if let Some(t) = m.as_table() {
        for k in t.keys() {
            if !["package", "dependencies", "unsafe", "native", "trusted", "allow", "scope"].contains(&k.as_str()) {
                errs.push(e("E9007", format!("unknown table {}", k)));
            }
        }
    }
    errs
}

fn walk_files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            walk_files(&p, exts, out);
        } else if p.extension().and_then(|e| e.to_str()).map_or(false, |e| exts.contains(&e)) {
            out.push(p);
        }
    }
}

/// L10: パッケージの `src/`・`tests/` に残った旧拡張子 `.ksnl` のファイル (E9049。`ksn fix` が `.ksn` に改名する)。 // ksnl-keep
pub fn stale_ksnl(root: &Path) -> Vec<PathBuf> { // ksnl-keep
    let mut ps = vec![];
    for d in ["src", "tests"] {
        walk_files(&root.join(d), &["ksnl"], &mut ps); // ksnl-keep
    }
    ps.sort();
    ps
}

/// 読むファイルの一覧。`use_ksnh` のとき、`.ksnh` があるモジュールは `.ksnh` だけを (正として) 読み、横の `.ksn` は
/// `Source::ksn` に持つ。依存は `.ksnh` を読まない (`use_ksnh` が偽。`.ksn` だけ)。
fn pick_sources(mut ps: Vec<String>, use_ksnh: bool) -> Vec<String> {
    ps.sort();
    ps.dedup();
    ps.retain(|p| overlay_get(p).map_or(true, |t| t != HIDDEN));
    if !use_ksnh {
        ps.retain(|p| p.ends_with(".ksn"));
        return ps;
    }
    let hs: std::collections::HashSet<String> = ps.iter().filter(|p| p.ends_with(".ksnh")).map(|p| p.trim_end_matches(".ksnh").to_string()).collect();
    ps.retain(|p| !p.ends_with(".ksn") || !hs.contains(p.trim_end_matches(".ksn")));
    ps
}

pub fn load_dir_sources(srcdir: &Path, use_ksnh: bool) -> Vec<Source> {
    let mut paths = vec![];
    walk_files(srcdir, &["ksn", "ksnh"], &mut paths);
    let mut ps: Vec<String> = paths.iter().map(|p| norm(p)).collect();
    let sd = norm(srcdir);
    ps.extend(overlay_paths_under(&sd));
    pick_sources(ps, use_ksnh).iter().map(|p| Source::load(p, &sd)).collect()
}

/// `<root>/tests/` 配下の統合テスト (3.2)。依存パッケージの `tests/` は読まない。
pub fn load_test_sources(root: &Path, pkg: &str) -> Vec<Source> {
    let td = root.join("tests");
    let mut paths = vec![];
    walk_files(&td, &["ksn", "ksnh"], &mut paths);
    let mut ps: Vec<String> = paths.iter().map(|p| norm(p)).collect();
    let tds = norm(&td);
    ps.extend(overlay_paths_under(&tds));
    pick_sources(ps, true).iter().map(|p| Source::load_test(p, &tds, pkg)).collect()
}

pub fn load_package(root: &Path) -> Result<Package, ProjectError> {
    let mut p = load_package_src_opt(root, true)?;
    let t = load_test_sources(&p.root, &p.name);
    p.sources.extend(t);
    Ok(p)
}

/// `src/` だけを読む (依存パッケージ用)。
pub fn load_package_src(root: &Path) -> Result<Package, ProjectError> {
    load_package_src_opt(root, false)
}

fn load_package_src_opt(root: &Path, use_ksnh: bool) -> Result<Package, ProjectError> {
    let root = fs::canonicalize(root).unwrap_or(root.to_path_buf());
    let root = PathBuf::from(norm(&root).trim_start_matches("//?/"));
    let m = read_manifest(&root)?;
    let errs = validate_manifest(&m);
    if let Some((c, msg)) = errs.into_iter().next() {
        return perr(&c, msg);
    }
    let name = m["package"]["name"].as_str().unwrap().to_string();
    let mut sources = load_dir_sources(&root.join("src"), use_ksnh);
    // `extern` の `link "ライブラリ:名前"` で相対パス（`/` または `\` を含み、絶対パスでない）を、
    // パッケージのルートからの相対として絶対パスに正規化する。
    // インタプリタ (`ffi::open_lib` → `dlopen`/`LoadLibrary`) とネイティブ
    // (`kir_rt.c::ksn_ext_resolve` → `dlopen`/`LoadLibrary`、`ksn.ext.lib.*` 文字列) の両方が
    // 同じ絶対パスを見るため、実行時の CWD に依存しない (B10)。
    // スラッシュのない単純な soname（`libm.so.6` や `qsort`）と、すでに絶対のパスはそのまま残す。
    let nat = native_libs(&m);
    for s in &mut sources {
        for d in &mut s.defs {
            d.link = native_link(&d.link, &root, &nat);
        }
    }
    Ok(Package { name, root, manifest: m, sources, source: String::new(), repository: None })
}

/// `link "<[native] の名前>:記号"` (T7、決定 S1) を実行系の形に直す。static のアーカイブの名前はリンク時に解決する
/// (記号だけにする。VM は `[native] dynamic` のライブラリから引く)。dynamic の名前は `search` にある共有ライブラリの
/// 絶対パス (無ければ OS の名前 `lib<名前>.so`) から実行時に引く。それ以外は normalize_link のとおり。
fn native_link(link: &str, root: &Path, nat: &NativeLibs) -> String {
    if let Some((lib, sym)) = link.rsplit_once(':').filter(|(l, s)| !s.is_empty() && !l.contains(['/', '\\', '.'])) {
        if nat.static_names().iter().any(|n| n == lib) {
            return sym.to_string();
        }
        if nat.dynamic.iter().any(|n| n == lib) {
            let so = crate::ffi::soname(lib);
            // ホストの名前を先に、無ければ Windows の DLL の名前 (クロスビルドで search に DLL だけを置いたとき)。
            let names = [so.clone(), format!("lib{}.dll", lib), format!("{}.dll", lib)];
            let found = nat.search.iter().flat_map(|d| names.iter().map(move |f| root.join(d).join(f))).find(|p| p.is_file());
            return format!("{}:{}", found.map_or(so, |p| norm(&p)), sym);
        }
    }
    normalize_link(link, root)
}

/// `extern` の `link` 文字列（`"ライブラリ:名前"` または単体のライブラリ名）のうち、相対の
/// ファイルパスだけを `root` からの相対として絶対パスに書き換える。`:` でライブラリと
/// シンボルを分ける（最後の `:` が区切り。Windows のドライブ文字つきパスを許すため）。
/// パス区切りを含まなければ soname と見なし、絶対パスであればそのまま返す。
fn normalize_link(link: &str, root: &Path) -> String {
    let (lib, sym) = match link.rsplit_once(':') {
        Some((l, s)) if !l.is_empty() && !s.is_empty() => (Some(l), Some(s)),
        _ => (None, None),
    };
    let lib = match lib {
        Some(l) => l,
        None => return link.to_string(),
    };
    // パス区切りを含まなければ soname（OS の探索規則に委ねる）なのでそのまま。
    if !lib.contains('/') && !lib.contains('\\') {
        return match sym {
            Some(s) => format!("{}:{}", lib, s),
            None => lib.to_string(),
        };
    }
    // すでに絶対パスならそのまま。
    if is_absolute_path(lib) {
        return match sym {
            Some(s) => format!("{}:{}", lib, s),
            None => lib.to_string(),
        };
    }
    // `./` や `.\` の先頭を除いて、ルート直結のきれいな絶対パスにする。
    let lib = lib.strip_prefix("./").or_else(|| lib.strip_prefix(".\\")).unwrap_or(lib);
    let abs = root.join(lib);
    let abs = abs.to_string_lossy().to_string();
    match sym {
        Some(s) => format!("{}:{}", abs, s),
        None => abs,
    }
}

/// `lib` が絶対パス（Unix では `/` で始まる、Windows ではドライブ文字または `\` で始まる）か。
fn is_absolute_path(lib: &str) -> bool {
    // 的 (target) が Windows のときは、Linux の上でビルドしても `Z:/..` や `\\..` が絶対の道になる。
    // 機械によらず、どの書き方も絶対として扱う。
    lib.starts_with('/')
        || lib.starts_with('\\')
        || (lib.len() >= 2
            && lib.as_bytes()[1] == b':'
            && lib.chars().next().map_or(false, |c| c.is_ascii_alphabetic()))
}

// ------------------------------------------------------------ 依存の解決 (8.1)

/// ビルドキャッシュのルート (`KSN_CACHE_DIR`、既定は `~/.ksn/cache`)。
pub fn cache_dir() -> PathBuf {
    let p = if let Ok(d) = std::env::var("KSN_CACHE_DIR") {
        PathBuf::from(d)
    } else {
        let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".ksn").join("cache")
    };
    // 無ければ 0700 で作る (他のユーザに書かれるキャッシュを避ける。既にあるものは `safe_cache_dir` が検査する)。
    #[cfg(unix)]
    if !p.exists() {
        use std::os::unix::fs::DirBuilderExt;
        let _ = fs::DirBuilder::new().recursive(true).mode(0o700).create(&p);
    }
    p
}

/// 取得済みの git 依存の置き場 (`<キャッシュ>/git/<URL と rev のハッシュ>`)。内容は `rev` で決まる。
pub fn git_cache_path(url: &str, rev: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    h.update([0u8]);
    h.update(rev.as_bytes());
    let hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    cache_dir().join("git").join(&hex[..32])
}

/// 取得済みのレジストリ依存の取得元リポジトリの置き場 (`<キャッシュ>/registry-pkg/<URL と commit のハッシュ>`)。内容は `commit` で決まる。
pub fn registry_pkg_cache_path(repository: &str, commit: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(repository.as_bytes());
    h.update([0u8]);
    h.update(commit.as_bytes());
    let hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    cache_dir().join("registry-pkg").join(&hex[..32])
}

pub(crate) fn git_cmd() -> std::process::Command {
    let mut c = std::process::Command::new("git");
    // 認証を尋ねて止まらない。外部コマンドを起動する転送 (`ext::`) は許さない。
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_ALLOW_PROTOCOL", "file:https:http:ssh:git").stdin(std::process::Stdio::null());
    c
}

pub(crate) fn git_run(args: &[&str]) -> Result<String, String> {
    match git_cmd().args(args).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        Err(e) => Err(format!("cannot run git: {}", e)),
    }
}

/// `url` の `rev` を `dest` に取り出す (`.git` は残さない。内容は `rev` のコミットのファイルだけ)。
pub fn git_materialize(url: &str, rev: &str, dest: &Path) -> Result<(), ProjectError> {
    let fail = |m: String| -> Result<(), ProjectError> { perr("E9018", format!("cannot fetch git dependency {}#{}: {}", url, rev, m)) };
    let tmp = PathBuf::from(format!("{}.tmp{}", norm(dest), std::process::id()));
    if let Some(parent) = dest.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::remove_dir_all(&tmp);
    let t = norm(&tmp);
    // `--` を挟み、URL がオプションとして解釈されないようにする。
    if let Err(m) = git_run(&["clone", "--quiet", "--no-checkout", "--", url, &t]) {
        let _ = fs::remove_dir_all(&tmp);
        return fail(m);
    }
    let r = git_run(&["-C", &t, "-c", "advice.detachedHead=false", "checkout", "--quiet", rev, "--"]).and_then(|_| {
        let head = git_run(&["-C", &t, "rev-parse", "HEAD"])?;
        if head == rev { Ok(()) } else { Err(format!("checked out {} instead of {}", head, rev)) }
    });
    if let Err(m) = r {
        let _ = fs::remove_dir_all(&tmp);
        return fail(m);
    }
    let _ = fs::remove_dir_all(tmp.join(".git"));
    let _ = fs::remove_dir_all(dest);
    if let Err(e) = fs::rename(&tmp, dest) {
        let _ = fs::remove_dir_all(&tmp);
        return fail(e.to_string());
    }
    Ok(())
}

/// レジストリから取り出した依存の `hash`（索引の分配 hash）を、`kasane.toml` と `src/*.ksn` から
/// 算出した実際のパッケージハッシュと照合する。不一致なら E9022。
fn verify_registry_hash(_root: &Package, dn: &str, cache: &Path, hash: Option<&str>) -> Result<(), ProjectError> {
    let Some(hash) = hash else { return Ok(()); };
    match try_package_hash(cache) {
        Err(e) => Err(e),
        Ok(actual) if actual != hash => perr(
            "E9022",
            format!(
                "hash mismatch for {}: registry says {} but the fetched source has {}; the index or source was modified",
                dn,
                hash,
                actual
            ),
        ),
        Ok(_) => Ok(()),
    }
}

/// git 依存をどう取得するか。
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GitMode {
    /// `vendor/<名前>` かキャッシュだけを使う (`check` / `build` / `test` / `run`。ネットワークに出ない)。
    Offline,
    /// 無いときだけ取得する。
    IfMissing,
    /// 必ず取得し直す (`update`。取得元が正で、古いキャッシュを信用しない)。版の依存は範囲から選び直す。
    Fresh,
    /// 必ず取得し直すが、版の依存はロックに記録したコミットを使う (`vendor`。ロックが正)。
    Pinned,
}

pub fn load_deps(pkg: &Package) -> Result<Vec<Package>, ProjectError> {
    load_deps_with(pkg, &|_| GitMode::Offline)
}

/// 推移的な依存をすべて読む (ルート自身は含まない)。`mode` は依存名ごとの git の取得方法。
pub fn load_deps_with(pkg: &Package, mode: &dyn Fn(&str) -> GitMode) -> Result<Vec<Package>, ProjectError> {
    let picks = crate::deps_resolve::resolve_picks(pkg, mode)?;
    let mut seen: Vec<(String, String)> = vec![];
    let mut out = vec![];
    resolve_rec(pkg, pkg, mode, &picks, &mut seen, &mut out)?;
    Ok(out)
}

/// 依存 `dn` の (取得元文字列, 置き場所)。
/// 8.1: 手元を指す依存を持てるのは手元のパッケージ (ルートと path 依存先) だけ。git・registry など取ってきた先が
/// `path` 依存や、ローカルパス・`file://` の `git` 依存を持てば、キャッシュの外 (利用者の手元) の任意の場所を読むことになる。
pub(crate) fn check_remote_dep(pkg: &Package, dn: &str, dv: &toml::Value) -> Result<(), ProjectError> {
    if pkg.source.is_empty() || pkg.source.starts_with("path+") {
        return Ok(());
    }
    match local_dep(dv) {
        Some(what) => perr(
            "E9013",
            format!("remote dependency {} ({}) has a dependency {} with {}; a git or registry dependency may only have registry dependencies and git dependencies on https:// or ssh:// URLs", pkg.name, pkg.source, dn, what),
        ),
        None => Ok(()),
    }
}

/// 依存の書き方が手元を指すなら、その説明 (`path` か、https:// でも ssh:// でもない `git` の URL)。
pub(crate) fn local_dep(dv: &toml::Value) -> Option<String> {
    if dv.get("path").is_some() {
        return Some("a path".to_string());
    }
    match dv.get("git").and_then(|g| g.as_str()) {
        Some(u) if !valid_registry_url(u) => Some(format!("the git URL {}, which is neither https:// nor ssh://", u)),
        _ => None,
    }
}

pub(crate) fn locate_dep(root: &Package, pkg: &Package, dn: &str, dv: &toml::Value, mode: &dyn Fn(&str) -> GitMode, picks: &crate::deps_resolve::Picks) -> Result<(String, PathBuf), ProjectError> {
    check_remote_dep(pkg, dn, dv)?;
    if let Some(index_url) = dv.get("registry").and_then(|r| r.as_str()) {
        // レジストリ依存: 解決済みの版 (deps_resolve::resolve_picks) を取得元リポジトリの commit から取り出す。
        let m = mode(dn);
        let Some(p) = picks.get(dn) else {
            return perr("E9010", format!("registry dependency {} has no resolved version (run `ksn update`)", dn));
        };
        let repository = p.repository.as_deref().unwrap_or("");
        let source = format!("registry+{}#{}", index_url, p.commit);
        let cache = registry_pkg_cache_path(repository, &p.commit);
        match m {
            GitMode::Fresh | GitMode::Pinned => {
                git_materialize(repository, &p.commit, &cache)?;
                return verify_registry_hash(root, dn, &cache, p.hash.as_deref()).map(|()| (source, cache));
            }
            _ => {}
        }
        let vend = root.root.join("vendor").join(dn);
        if vend.is_dir() {
            if let Ok(mark) = fs::read_to_string(vend.join(".ksn-source")) {
                if mark.trim() != source {
                    return perr("E9019", format!("vendor/{} was vendored from {} but kasane.toml says {}; run `ksn vendor`", dn, mark.trim(), source));
                }
            }
            return Ok((source, vend));
        }
        if cache.is_dir() {
            return Ok((source, cache));
        }
        if m == GitMode::IfMissing {
            git_materialize(repository, &p.commit, &cache)?;
            return verify_registry_hash(root, dn, &cache, p.hash.as_deref()).map(|()| (source, cache));
        }
        return perr("E9010", format!("registry dependency {} is not vendored or cached (run `ksn vendor` or `ksn update`)", dn));
    }
    if dv.get("registry").is_some() {
        // `rev` 付きなど、上の `registry` 分岐で取りきれない形は未対応。
        return perr("E9040", format!("dependency {}: registry version resolution is not implemented yet", dn));
    }
    if let Some(p) = dv.get("path").and_then(|p| p.as_str()) {
        let d = normalize_path(&pkg.root.join(p));
        let source = format!("path+{}", relative_path(&norm(&d), &norm(&root.root)));
        // ビルド成果物 (`target/*/pkg`) には元の `path` が無いので、複製された `vendor/<名前>` を使う。
        let vend = root.root.join("vendor").join(dn);
        let loc = if !d.is_dir() && vend.is_dir() { vend } else { d };
        return Ok((source, loc));
    }
    let url = dv.get("git").and_then(|g| g.as_str()).unwrap_or("");
    let m = mode(dn);
    // コミットを決める。rev はそのまま。版は依存グラフの解決 (`deps_resolve::resolve_picks`) の結果を使う。
    let rev: String = match (dv.get("rev").and_then(|g| g.as_str()), dv.get("version").and_then(|g| g.as_str())) {
        (Some(r), _) => r.to_string(),
        (None, Some(range)) => match picks.get(dn) {
            Some(p) => p.commit.clone(),
            None => return perr("E9010", format!("git dependency {} has no resolved version \"{}\" (run `ksn update`)", dn, range)),
        },
        _ => String::new(),
    };
    let rev = rev.as_str();
    let source = format!("git+{}#{}", url, rev);
    let cache = git_cache_path(url, rev);
    if m == GitMode::Fresh || m == GitMode::Pinned {
        git_materialize(url, rev, &cache)?;
        return Ok((source, cache));
    }
    let v = root.root.join("vendor").join(dn);
    if v.is_dir() {
        if let Ok(mark) = fs::read_to_string(v.join(".ksn-source")) {
            if mark.trim() != source {
                return perr("E9019", format!("vendor/{} was vendored from {} but kasane.toml says {}; run `ksn vendor`", dn, mark.trim(), source));
            }
        }
        return Ok((source, v));
    }
    if cache.is_dir() {
        return Ok((source, cache));
    }
    if m == GitMode::IfMissing {
        git_materialize(url, rev, &cache)?;
        return Ok((source, cache));
    }
    perr("E9010", format!("git dependency {} is not vendored or cached (run `ksn vendor` or `ksn update`)", dn))
}

fn resolve_rec(
    root: &Package,
    pkg: &Package,
    mode: &dyn Fn(&str) -> GitMode,
    picks: &crate::deps_resolve::Picks,
    seen: &mut Vec<(String, String)>,
    out: &mut Vec<Package>,
) -> Result<(), ProjectError> {
    let Some(deps) = pkg.manifest.get("dependencies").and_then(|d| d.as_table()) else { return Ok(()) };
    for (dn, dv) in deps {
        if *dn == root.name {
            return perr("E9015", format!("dependency cycle: {} depends back on the root package {}", pkg.name, root.name));
        }
        let (source, loc) = locate_dep(root, pkg, dn, dv, mode, picks)?;
        if let Some((_, prev)) = seen.iter().find(|(n, _)| n == dn) {
            // 菱形依存: 同じ取得元なら1つとして扱い、違う取得元はエラー (8.1。版の自動調停はしない)。
            if *prev != source {
                return perr("E9014", format!("package {} is required from two different sources: {} and {}", dn, prev, source));
            }
            continue;
        }
        let mut dp = load_package_src(&loc)?;
        if dp.name != *dn {
            return perr("E9011", format!("dependency {}: package name is {}", dn, dp.name));
        }
        dp.source = source.clone();
        // L8 (決定 24): 取ってきた依存 (git・registry) は静的アーカイブを持ち込めない。C のライブラリは根の `[native]` に書く。
        if !source.starts_with("path+") && !native_libs(&dp.manifest).archives.is_empty() {
            return perr(
                "E9024",
                format!("{} dependency {} declares [native] static archives ({}); a git or registry dependency may not bring static archives: build the C library yourself and list it in the root kasane.toml [native] static", if source.starts_with("git+") { "git" } else { "registry" }, dn, native_libs(&dp.manifest).archives.join(", ")),
            );
        }
        if source.starts_with("registry+") {
            dp.repository = picks.get(dn).and_then(|p| p.repository.clone());
        }
        seen.push((dn.clone(), source));
        let mut sub = vec![];
        resolve_rec(root, &dp, mode, picks, seen, &mut sub)?;
        out.push(dp);
        out.extend(sub);
    }
    Ok(())
}

pub fn normalize_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `base` から `target` への `/` 区切りの相対パス (どちらも正規化済みの絶対パス)。
pub fn relative_path(target: &str, base: &str) -> String {
    let t: Vec<&str> = target.split('/').collect();
    let b: Vec<&str> = base.split('/').collect();
    let mut i = 0;
    while i < t.len() && i < b.len() && t[i] == b[i] {
        i += 1;
    }
    let mut out: Vec<String> = vec!["..".to_string(); b.len() - i];
    out.extend(t[i..].iter().map(|x| x.to_string()));
    if out.is_empty() { ".".into() } else { out.join("/") }
}

/// 8.1 のパッケージハッシュ。対象は `kasane.toml` と `src/` 配下の `*.ksn`。
/// パスはルートからの相対 (`/` 区切り) でバイト列順に並べ、各ファイルを
/// 「パス, 0x00, 内容長 (u64 LE), 生バイト列」で連結して SHA-256 を取る。
pub fn package_hash(root: &Path) -> String {
    try_package_hash(root).unwrap_or_default()
}

/// `package_hash` に、対象にシンボリックリンクがあれば E9016 を返す検査を足したもの。
pub fn try_package_hash(root: &Path) -> Result<String, ProjectError> {
    let mut files: Vec<String> = vec!["kasane.toml".into()];
    let mut ps = vec![];
    walk_files(&root.join("src"), &["ksn"], &mut ps);
    let base = norm(root);
    for p in ps {
        files.push(norm(&p).strip_prefix(&format!("{}/", base)).unwrap_or("").to_string());
    }
    // `[native] static` のアーカイブも対象 (差し替えを検出する。`vendor/` などパッケージ内の相対パスだけ)。
    if let Ok(m) = read_manifest(root) {
        for a in native_libs(&m).archives {
            files.push(archive_rel(&a)?);
        }
    }
    let mut parts = vec![];
    for rel in files {
        let data = read_hashed(root, &rel)?;
        parts.push((rel, data));
    }
    Ok(hash_parts(parts))
}

/// `[native] static` のパスを、パッケージのルートからの `/` 区切りの相対パスにする。外を指せば E9016。
fn archive_rel(a: &str) -> Result<String, ProjectError> {
    let p = a.replace('\\', "/");
    if p.starts_with('/') || p.split('/').any(|c| c == ".." || c.is_empty()) || p.contains(':') {
        return perr("E9016", format!("native static library must be a relative path inside the package: {}", a));
    }
    Ok(p.trim_start_matches("./").to_string())
}

/// hash の対象のファイルを読む (無ければ空)。ファイルそのものも、途中のディレクトリもシンボリックリンクであってはならない (E9016)。
fn read_hashed(root: &Path, rel: &str) -> Result<Vec<u8>, ProjectError> {
    let mut cur = root.to_path_buf();
    for c in rel.split('/') {
        cur = cur.join(c);
        if fs::symlink_metadata(&cur).map_or(false, |m| m.file_type().is_symlink()) {
            return perr("E9016", format!("symbolic links are not allowed in a hashed package: {}", rel));
        }
    }
    Ok(fs::read(root.join(rel)).unwrap_or_default())
}

/// (鍵, バイト列) の組を鍵のバイト順に並べ (同じ鍵は先の 1 つ)、「鍵, 0x00, 長さ (u64 LE), バイト列」で連結した SHA-256。
fn hash_parts(parts: Vec<(String, Vec<u8>)>) -> String {
    sha_tag(&parts_stream(parts))
}

/// hash_parts が hash するバイト列 (面の保存庫の中身もこれ)。
fn parts_stream(mut parts: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    parts.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    parts.dedup_by(|a, b| a.0 == b.0);
    let mut s = vec![];
    for (k, data) in parts {
        s.extend_from_slice(k.as_bytes());
        s.push(0);
        s.extend_from_slice(&(data.len() as u64).to_le_bytes());
        s.extend_from_slice(&data);
    }
    s
}

/// 面の部品の連結 (hash と保存庫の中身) と、その hash。
pub fn surface_stream(parts: &[(String, Vec<u8>)]) -> (Vec<u8>, String) {
    let s = parts_stream(parts.to_vec());
    let h = sha_tag(&s);
    (s, h)
}

fn sha_tag(b: &[u8]) -> String {
    format!("sha256:{}", Sha256::digest(b).iter().map(|b| format!("{:02x}", b)).collect::<String>())
}

/// 面の中身の保存庫 `<KSN_CACHE_DIR>/surfaces/<hash の 16 進>.surface` (中身は hash を求めたバイト列そのもの)。
/// `ksn lock --diff` が承認した面と今の面の差を出すのに使う (承認の記録と lock には hash しか無い)。
fn surface_store(h: &str) -> Option<PathBuf> {
    let hex = h.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| cache_dir().join("surfaces").join(format!("{}.surface", hex)))
}

/// 面の中身を保存庫に書く (有れば書かない。一時ファイルからの rename)。root では書かない
/// (`sudo` が HOME を保つと利用者のキャッシュに root の持ち物ができるため)。
fn store_surface(h: &str, s: &[u8]) {
    #[cfg(unix)]
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let Some(p) = surface_store(h) else { return };
    if p.exists() || p.parent().is_some_and(|d| fs::create_dir_all(d).is_err()) {
        return;
    }
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    if fs::write(&tmp, s).and_then(|_| fs::rename(&tmp, &p)).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

/// 保存庫の 1 つの大きさの上限 (面はソースなので十分に大きい)。
const SURFACE_STORE_MAX: u64 = 64 << 20;

/// 保存庫のファイルを読む。保存庫は AI も書けるので、通常のファイルだけを上限まで読む
/// (FIFO・装置・シンボリックリンク・巨大なファイルで止まったりメモリを使い尽くしたりしない)。
fn read_store(p: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut o = fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let f = o.open(p).ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || m.len() > SURFACE_STORE_MAX {
        return None;
    }
    let mut s = vec![];
    f.take(SURFACE_STORE_MAX + 1).read_to_end(&mut s).ok()?;
    (s.len() as u64 <= SURFACE_STORE_MAX).then_some(s)
}

/// 保存庫の面の部品 (鍵, バイト列)。中身から求め直した hash が `h` と一致したものだけを返す
/// (キャッシュは AI も書けるので、偽物は使わない)。無い・合わない・読めなければ `None`。
/// 置き場は利用者のキャッシュと、G4 の承認の記録の隣 (`sudo ksn approve` が書く。root も利用者も読め、キャッシュの掃除で消えない)。
pub fn stored_surface(h: &str) -> Option<Vec<(String, Vec<u8>)>> {
    // 名前は surface_store が確かめた 64 桁の 16 進だけ (h は AI も書ける [trusted] から来るので、`../` で置き場の外を開かない)。
    let cache = surface_store(h)?;
    let record_side = crate::approvals::surfaces_dir().join(cache.file_name()?);
    let s = [cache, record_side]
        .into_iter()
        .filter_map(|p| read_store(&p))
        .find(|s| sha_tag(s) == h)?;
    let (mut out, mut i) = (vec![], 0);
    while i < s.len() {
        let z = i + s[i..].iter().position(|&b| b == 0)?;
        let n = usize::try_from(u64::from_le_bytes(s.get(z + 1..z + 9)?.try_into().ok()?)).ok()?;
        let end = (z + 9).checked_add(n)?;
        out.push((String::from_utf8(s[i..z].to_vec()).ok()?, s.get(z + 9..end)?.to_vec()));
        i = end;
    }
    Some(out)
}

/// native の面に入れるファイルの拡張子 (C・C++・アセンブリのソースと、アーカイブを作る手順)。
/// 生成物 (`.a`・`.so`・`.o`) と手元の雑多なファイルは入れない (機械ごとに変わり、承認を切るため)。
const NATIVE_SURFACE_EXTS: &[&str] = &["c", "h", "cc", "cpp", "cxx", "hh", "hpp", "inc", "s", "S", "asm", "sh", "mk", "cmake"];

/// 依存の面ごとの hash (信頼の変換 3.1、改修計画の決定 37)。根の `[trusted]` の項目名 (`unsafe`・`link`・`native`) → `sha256:…`。
/// 面の無い項目は載せない (承認が要らない)。連結の形は try_package_hash と同じ (hash_parts)。
/// - unsafe: `[unsafe] modules` の正規の文面 (並べて重複を除いた名前の行) と、module_allows_unsafe と同じ一致の src の下の `.ksn`。
///   依存の `tests/` は根のバイナリにも試験にも入らないので入れない (決定 37)。
/// - link: extern の正規のヘッダ (link 名を含む) を fqn の順に (lockapi::api_of の `extern:` の行と同じもの)。
/// - native: `[native]` の表の正規の文面と、static のアーカイブと同じディレクトリ (直下だけ) のソースと作る手順
///   (NATIVE_SURFACE_EXTS の拡張子と Makefile・CMakeLists.txt。build.sh の取ってくる URL もアーカイブの中身を決める)。
///   アーカイブのバイト列は入れない: ビルドの生成物で git に無く機械ごとに変わるので、面がそれを覆うと承認が機械ごとに切れる。
///   面は C のソースまで覆う (利用者の決定 S3)。
/// 求めた面の中身は保存庫に書く (stored_surface で読む)。
pub fn surface_hashes(dp: &Package) -> Result<std::collections::BTreeMap<String, String>, ProjectError> {
    Ok(surface_hashes_of(&surface_parts(dp)?))
}

/// surface_parts の部品から面の hash を求め、中身を保存庫に書く。表示と hash を 1 回の読みの部品から作るときに使う
/// (2 回読むと、その間にファイルを差し替えて、見せた中身と承認する hash を食い違わせられる)。
pub fn surface_hashes_of(parts: &std::collections::BTreeMap<String, Vec<(String, Vec<u8>)>>) -> std::collections::BTreeMap<String, String> {
    parts
        .iter()
        .map(|(k, parts)| {
            let s = parts_stream(parts.clone());
            let h = sha_tag(&s);
            store_surface(&h, &s);
            (k.clone(), h)
        })
        .collect()
}

/// 面の項目ごとの部品 (鍵, バイト列)。surface_hashes の hash と、`ksn lock --diff` の中身の表示が同じ部品を使う。
pub fn surface_parts(dp: &Package) -> Result<std::collections::BTreeMap<String, Vec<(String, Vec<u8>)>>, ProjectError> {
    let root = &dp.root;
    let base = norm(root);
    let rel_of = |p: &Path| norm(p).strip_prefix(&format!("{}/", base)).unwrap_or("").to_string();
    let mut out = std::collections::BTreeMap::new();
    let mut mods = unsafe_modules(&dp.manifest);
    mods.sort();
    mods.dedup();
    if !mods.is_empty() {
        let src = norm(&root.join("src"));
        let pairs: Vec<(String, String)> = mods.iter().map(|m| (format!("{}/", src), m.clone())).collect();
        let mut parts = vec![("kasane.toml#unsafe.modules".to_string(), mods.join("\n").into_bytes())];
        let mut ps = vec![];
        walk_files(&root.join("src"), &["ksn"], &mut ps);
        for p in ps {
            let path = norm(&p);
            if crate::check::module_allows_unsafe(&pairs, &module_of(&path, &src), &path) {
                let rel = rel_of(&p);
                let data = read_hashed(root, &rel)?;
                parts.push((rel, data));
            }
        }
        out.insert("unsafe".to_string(), parts);
    }
    let ext: Vec<(String, Vec<u8>)> =
        crate::lockapi::api_of(dp).into_iter().filter(|(k, _)| k.starts_with("extern:")).map(|(k, h)| (k, h.into_bytes())).collect();
    if !ext.is_empty() {
        out.insert("link".to_string(), ext);
    }
    let n = native_libs(&dp.manifest);
    if !n.is_empty() {
        let table = format!("static = {:?}\ndynamic = {:?}\nsearch = {:?}\n", n.archives, n.dynamic, n.search);
        let mut parts = vec![("kasane.toml#native".to_string(), table.into_bytes())];
        for a in &n.archives {
            let a = archive_rel(a)?;
            // shortcut: アーカイブの直下のソースと手順だけ。下のディレクトリにソースを置くパッケージが出たら、生成物 (third_party) を除いて再帰にする。
            let dir = a.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string());
            let Ok(rd) = fs::read_dir(root.join(&dir)) else { continue };
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
                if ent.path().is_file() && (NATIVE_SURFACE_EXTS.contains(&ext) || matches!(name.as_str(), "Makefile" | "CMakeLists.txt")) {
                    let rel = if dir.is_empty() { name } else { format!("{}/{}", dir, name) };
                    let data = read_hashed(root, &rel)?;
                    parts.push((rel, data));
                }
            }
        }
        out.insert("native".to_string(), parts);
    }
    Ok(out)
}

/// 今の ksn が書いて check が受ける lock の版 (信頼の変換 3.5 の版 4)。
pub const LOCK_VERSION: i64 = 4;

/// L1 (決定 7): 版 1〜3 で `[[package]]` を持つ lock は、読めるが記録の形が古いので E9048 で止め、`ksn lock --upgrade` に案内する。
/// `[[package]]` の無い lock (依存の無いパッケージの `version = 1`) は移す記録が無いので止めない。
pub fn lock_upgrade_error(v: &toml::Value) -> Option<(String, String)> {
    let ver = v.get("version").and_then(|x| x.as_integer())?;
    let has = v.get("package").and_then(|p| p.as_array()).is_some_and(|a| !a.is_empty());
    // L5: 版 4 の lock の前提 (ksn の版・標準ライブラリの hash・葉の表の版) が今と違うか、記録の鍵が欠けていれば E9048 (信頼の変換の決定 15、Q19)。
    if ver == LOCK_VERSION && has {
        let diff: Vec<String> = lock_premises()
            .iter()
            .filter(|(k, now)| v.get(*k) != Some(now))
            .map(|(k, now)| format!("{} {} (this ksn: {})", k, v.get(*k).map_or("missing".to_string(), |x| x.to_string()), now))
            .collect();
        // 段 3: 依存を持つ lock の `ruleset` は今の ksn のものと同じでなければならない (無くても E9048。信頼の変換 3.5、利用者の決定 2026-12-08)。
        let rs = crate::cert::ruleset_id();
        let diff: Vec<String> = diff
            .into_iter()
            .chain(v.get("ruleset").filter(|r| r.as_str() != Some(rs.as_str())).map(|r| format!("ruleset {} (this ksn: {})", r, rs)).or_else(|| v.get("ruleset").is_none().then(|| format!("ruleset missing (this ksn: {})", rs))))
            .collect();
        let missing: Vec<String> = v
            .get("package")
            .and_then(|p| p.as_array())
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let m = crate::lockapi::recs_missing(e);
                (!m.is_empty()).then(|| format!("{} has no {}", e.get("name").and_then(|n| n.as_str()).unwrap_or("?"), m.join(", ")))
            })
            .collect();
        if !diff.is_empty() || !missing.is_empty() {
            // stdlib の hash の食い違いは ksn の更新のほかに、展開した標準ライブラリ・KSN_STDLIB の改竄や置き場の破損でも起きる (sec1)。
            let stdlib_hint = if diff.iter().any(|d| d.starts_with("stdlib ")) {
                ". A stdlib hash that differs without a ksn upgrade can also mean the standard library in use was tampered with or its location is damaged (the extracted `stdlib-*` under the ksn cache, or the directory `KSN_STDLIB` points to): do not run `--upgrade` blindly; remove that directory so it is extracted again from this ksn, and run it only when the premises still differ"
            } else {
                ""
            };
            return Some(("E9048".to_string(), format!(
                "kasane.lock was written for other premises ({}); run `ksn lock --upgrade`: when the dependencies are unchanged it rewrites the premises and the records without a token, otherwise a person reviews `ksn lock --diff` and accepts each changed dependency with the token it prints. The root kasane.toml needs its [trusted] and [allow] rows first, which `ksn fix` does not write{}",
                diff.into_iter().chain(missing).collect::<Vec<_>>().join("; "),
                stdlib_hint
            )));
        }
    }
    ((1..LOCK_VERSION).contains(&ver) && has).then(|| {
        ("E9048".to_string(), format!(
            "kasane.lock is version {}, but this ksn checks and writes version {} (the unsafe module names moved into `trusted = {{ unsafe = {{ modules = [..] }} }}` of each [[package]]); run `ksn lock --upgrade`: it rewrites the recorded api, unsafe modules and native libraries as version {} without accepting anything new, and a dependency without a record then stops until a person reviews `ksn lock --diff` and accepts it. A dependency that uses unsafe or native code also needs its row under [trusted] in the root kasane.toml, which `ksn fix` does not write",
            ver, LOCK_VERSION, LOCK_VERSION
        ))
    })
}

/// L5: 標準ライブラリの hash (読み込む `.sig`・`.ksn`・`.ksnh` の相対パスと中身、パスの順)。lock の最上位の `stdlib`。
/// shortcut: 使った部分でなく標準ライブラリ全体の hash。標準ライブラリのどこかを変えると全 lock が E9048 になる (Q19 の代価)。
pub fn stdlib_hash() -> String {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| {
        let dir = stdlib_dir();
        let mut files = vec![];
        walk_files(&dir, &["sig", "ksn", "ksnh"], &mut files);
        let mut rel: Vec<(String, PathBuf)> = files.into_iter().map(|p| (p.strip_prefix(&dir).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default(), p)).collect();
        rel.sort();
        let mut h = Sha256::new();
        for (r, p) in rel {
            h.update(r.as_bytes());
            h.update([0u8]);
            h.update(fs::read(&p).unwrap_or_default());
            h.update([0u8]);
        }
        format!("sha256:{}", h.finalize().iter().map(|b| format!("{:02x}", b)).collect::<String>())
    })
    .clone()
}

/// L5: lock の最上位の前提 (`ksn`・`stdlib`・`effect_table`・`kir_hash`) の今の値。
pub fn lock_premises() -> [(&'static str, toml::Value); 4] {
    [
        ("ksn", toml::Value::String(env!("CARGO_PKG_VERSION").into())),
        ("stdlib", toml::Value::String(stdlib_hash())),
        ("effect_table", toml::Value::Integer(crate::effects::EFFECT_TABLE_VERSION as i64)),
        // 段 3: `api.kir` の hash の取り方の版。違う (無い・下げた) lock は E9048 で止まり、依存が変わっていなければ `ksn lock --upgrade` が門なしに書き直す。
        ("kir_hash", toml::Value::Integer(crate::lockapi::KIR_HASH_VERSION)),
    ]
}

/// `root` の `kasane.lock` に `lock_upgrade_error` を当てる (読めなければ `None`。形の誤りは verify_lock が出す)。
pub fn lock_upgrade_error_at(root: &Path) -> Option<(String, String)> {
    let v: toml::Value = fs::read_to_string(root.join("kasane.lock")).ok()?.parse().ok()?;
    lock_upgrade_error(&v)
}

/// `kasane.lock` の検査 (8.1)。`deps` は `load_deps` の結果。見つけた違反を (コード, メッセージ) で返す。
pub fn verify_lock(pkg: &Package, deps: &[Package]) -> Vec<(String, String)> {
    let mut errs: Vec<(String, String)> = vec![];
    let lock = pkg.root.join("kasane.lock");
    if !deps.is_empty() && !lock.exists() {
        errs.push(("E9020".into(), "kasane.lock is missing; run `ksn update`".into()));
        return errs;
    }
    if !lock.exists() {
        // L5: 依存の無いパッケージも、lock を消して根の `[scope]` の広がりの門を越えない (lock が無ければ範囲は空と比べる)。
        errs.extend(scope_gate(pkg, None));
        return errs;
    }
    let bad = |m: String| ("E9021".to_string(), format!("kasane.toml and kasane.lock disagree: {}; run `ksn update`", m));
    let lock_text = fs::read_to_string(&lock).unwrap_or_default();
    let v: toml::Value = match lock_text.parse() {
        Ok(v) => v,
        Err(e) => return vec![bad(format!("invalid kasane.lock ({})", e))],
    };
    let version = v.get("version").and_then(|x| x.as_integer());
    if !matches!(version, Some(1..=LOCK_VERSION)) {
        return vec![bad(format!("lock version must be 1 to {}", LOCK_VERSION))];
    }
    // L1: 版 1〜3 の記録は読めるが、check は版 4 だけを受ける (決定 7)。
    if let Some(e) = lock_upgrade_error(&v) {
        return vec![e];
    }
    let entries: Vec<&toml::Value> = v.get("package").and_then(|p| p.as_array()).map(|a| a.iter().collect()).unwrap_or_default();
    let mut by_name: std::collections::BTreeMap<String, &toml::Value> = Default::default();
    for e in &entries {
        let Some(n) = e.get("name").and_then(|n| n.as_str()) else {
            errs.push(bad("a [[package]] has no name".into()));
            continue;
        };
        if by_name.insert(n.to_string(), e).is_some() {
            errs.push(bad(format!("package {} is listed twice", n)));
        }
    }
    for dp in deps {
        if !by_name.contains_key(&dp.name) {
            errs.push(bad(format!("package {} is missing from the lock", dp.name)));
        }
    }
    for n in by_name.keys() {
        if !deps.iter().any(|d| d.name == *n) {
            errs.push(bad(format!("package {} is in the lock but not a dependency", n)));
        }
    }
    for dp in deps {
        let Some(e) = by_name.get(&dp.name) else { continue };
        let lock_source = e.get("source").and_then(|s| s.as_str()).unwrap_or("(none)");
        if lock_source != dp.source {
            errs.push(bad(format!("source of {} is {} in kasane.toml but {} in the lock", dp.name, dp.source, lock_source)));
        }
        // 版 1〜3 の `[[package]]` は上の E9048 で止まっている。ここに来るのは版 4 だけ。
        let mut want: Vec<String> =
            dp.manifest.get("dependencies").and_then(|d| d.as_table()).map(|t| t.keys().cloned().collect()).unwrap_or_default();
        want.sort();
        let have: Vec<String> = e
            .get("deps")
            .and_then(|d| d.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if want != have {
            errs.push(bad(format!("deps of {} are {:?} but the lock says {:?}", dp.name, want, have)));
        }
        // L2: hash・版・公開の署名と効果の記録は git・registry・path の 3 種とも比べる (G9・決定 12)。
        let is_path = dp.source.starts_with("path+");
        let kind = if is_path { "path" } else if dp.source.starts_with("registry+") { "registry" } else { "git" };
        match try_package_hash(&dp.root) {
            Err(e) => errs.push((e.code, e.msg)),
            Ok(actual) => match e.get("hash").and_then(|h| h.as_str()) {
                None => errs.push(bad(format!("{} dependency {} has no hash", kind, dp.name))),
                Some(h) if h != actual => errs.push((
                    "E9022".into(),
                    match kind {
                        "path" => format!(
                            "hash mismatch for {}: kasane.lock says {} but {} has {}; the path dependency was edited after the lock was written: run `ksn update` to record its source (a change to its public api, effects, unsafe modules or native libraries then stops with E9060-E9062 until a person reviews `ksn lock --diff` and accepts it: `ksn lock --accept {}`, or with the token it prints for E9060 and E9063)",
                            dp.name,
                            h,
                            norm(&dp.root),
                            actual,
                            dp.name
                        ),
                        "registry" => format!(
                            "hash mismatch for {}: kasane.lock says {} but the fetched source has {}; run `ksn update` to restore it",
                            dp.name, h, actual
                        ),
                        _ => format!(
                            "hash mismatch for {}: kasane.lock says {} but {} has {}; the vendored copy or cache was modified (run `ksn vendor` to restore it)",
                            dp.name,
                            h,
                            norm(&dp.root),
                            actual
                        ),
                    },
                )),
                _ => {}
            },
        }
        // 版 4 (版 3 から): git・registry の `version` は manifest の `package.version` と一致する必要がある (path 依存は版を記録しない)。
        if !is_path {
            let lock_ver = e.get("version").and_then(|v| v.as_str()).unwrap_or("");
            let actual_ver = dp.manifest.get("package").and_then(|p| p.get("version")).and_then(|v| v.as_str()).unwrap_or("");
            if lock_ver != actual_ver {
                errs.push(bad(format!("version of {} is {} in kasane.toml but {} in the lock", dp.name, actual_ver, lock_ver)));
            }
        }
        // 公開の署名と効果の記録と比べる。
        {
            match crate::lockapi::read_api(e) {
                None => errs.push(bad(format!("{} dependency {} has no recorded api (a first dependency); a person reviews `ksn lock --diff`, then runs `ksn lock --accept {}@<token>` with the token it prints", kind, dp.name, dp.name))),
                Some((old, old_uns, old_nat)) => {
                    errs.extend(crate::lockapi::compare(
                        &dp.name,
                        &old,
                        &old_uns,
                        &crate::lockapi::api_of(dp),
                        &crate::lockapi::unsafe_of(dp),
                        &old_nat,
                        &crate::lockapi::native_of(dp),
                        crate::lockapi::recorded_source(e).is_some_and(|h| try_package_hash(&dp.root).is_ok_and(|a| a == h)),
                    ));
                }
            }
        }
    }
    errs.extend(scope_gate(pkg, v.get("scope")));
    errs
}

/// L5: 根の `[scope]` と lock の写し (`old`) の比べ。広がりは門 (根の名前のトークン)、狭まりは知らせ (`ksn lock --upgrade` が書く)。
fn scope_gate(pkg: &Package, old: Option<&toml::Value>) -> Option<(String, String)> {
    let now = crate::allow_scope::scope_of(&pkg.manifest);
    let (wider, narrower) = crate::allow_scope::scope_diff(&crate::allow_scope::scope_of_lock(old), &now);
    if !wider.is_empty() {
        Some(("E9060".into(), format!("the root [scope] widened since kasane.lock: {}; a person reviews `ksn lock --diff`, then accepts it with the token that prints: `ksn lock --accept {}@<token>`", wider.join("; "), pkg.name)))
    } else if !narrower.is_empty() {
        Some(("note".into(), format!("the root [scope] narrowed since kasane.lock: {} (not gated; `ksn lock --upgrade` records it)", narrower.join("; "))))
    } else {
        None
    }
}

/// L4: lock の比べ方の知らせ (性質の葉の追加と、ソースが同じままの狭まり。門に掛けず `ksn lock --upgrade` が書き直す)。
/// verify_lock の `note` の行で、check_lock は誤りにしない。
pub fn lock_notes(pkg: &Package, deps: &[Package]) -> Vec<String> {
    verify_lock(pkg, deps).into_iter().filter(|(c, _)| c == "note").map(|(_, m)| format!("note: {}", m)).collect()
}

/// `file` が標準ライブラリのファイルか。ディスクの `spec/stdlib` だけでなく、実行体に埋め込んだ標準ライブラリを
/// 展開した場所 (`stdlib-<識別子>/`) も含める (2026-11-20: 道に `/stdlib/` を含むかで見ていたため、展開した場所の
/// 標準ライブラリを利用者のコードと取り違えていた)。道の名前の部分一致 (`/stdlib/`) では判定しない
/// (sec1: 道に `stdlib` を含む利用者・依存のファイルが Origin::Stdlib になり、全権の印・lock の KIR hash・const の unsafe 拒否を外れた)。
pub fn is_stdlib_file(file: &str) -> bool {
    in_stdlib_dir(file)
}

/// `file` が標準ライブラリの置き場 (stdlib_dir) の下か。道の名前 (`/stdlib/`) では判定しない (利用者のパッケージが
/// `stdlib` という名のディレクトリの下にあっても標準ライブラリと取り違えない。T7 の link の例外に使う)。
pub fn in_stdlib_dir(file: &str) -> bool {
    static ROOT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let root = ROOT.get_or_init(|| std::fs::canonicalize(stdlib_dir()).ok());
    let f = Path::new(file);
    root.as_ref().is_some_and(|r| f.starts_with(r) || std::fs::canonicalize(f).is_ok_and(|c| c.starts_with(r)))
}

pub fn stdlib_dir() -> PathBuf {
    if let Ok(d) = std::env::var("KSN_STDLIB") {
        return PathBuf::from(d);
    }
    // 作業ディレクトリとその親は見ない (2026-11-22 sec2-X2: 落としてきたリポジトリの stdlib/ が標準ライブラリになった)。
    // 実行体の場所だけから探す: 実行体の隣の stdlib/、実行体の親をたどった先の spec/stdlib (開発の配置 stage0/target/<profile>/ksn)。
    if let Ok(e) = std::env::current_exe() {
        if let Some(dir) = e.parent() {
            let c2 = dir.join("stdlib");
            if c2.is_dir() {
                return c2;
            }
            // 開発の配置だけ: <root>/stage0/target/<profile>/ksn か <root>/stage0/target/<triple>/<profile>/ksn の <root>。
            for up in [3, 4] {
                if let Some(root) = dir.ancestors().nth(up) {
                    let ok = dir.ancestors().nth(up - 2).is_some_and(|t| t.ends_with("stage0/target"));
                    let c = root.join("spec").join("stdlib");
                    if ok && c.is_dir() {
                        return c;
                    }
                }
            }
        }
    }
    let rel = PathBuf::from("spec/stdlib");
    embedded_stdlib_dir().unwrap_or(rel)
}

/// `dir` の標準ライブラリ (読み込む `.sig`・`.ksn`・`.ksnh`) が、実行体に埋め込んだもの (`assets::STDLIB`) とバイト列まで同じか
/// (段 1c の U1: `KSN_STDLIB` で差し替えた標準ライブラリは外の道具と同じ扱い)。
pub fn stdlib_matches_embedded(dir: &Path) -> bool {
    let mut want: std::collections::HashMap<String, &[u8]> = std::collections::HashMap::new();
    let mut b = crate::assets::STDLIB;
    while b.len() >= 12 {
        let n = u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
        let rel = String::from_utf8_lossy(&b[4..4 + n]).to_string();
        let m = u64::from_le_bytes(b[4 + n..12 + n].try_into().unwrap()) as usize;
        if [".sig", ".ksn", ".ksnh"].iter().any(|e| rel.ends_with(e)) {
            want.insert(rel, &b[12 + n..12 + n + m]);
        }
        b = &b[12 + n + m..];
    }
    let mut have = vec![];
    walk_files(dir, &["sig", "ksn", "ksnh"], &mut have);
    have.len() == want.len()
        && have.iter().all(|p| {
            let rel = p.strip_prefix(dir).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            want.get(&rel).is_some_and(|w| fs::read(p).is_ok_and(|d| d == *w))
        })
}

/// 埋め込みの標準ライブラリ (`assets::STDLIB`) を `dst` に書き、`.done` を置く。
fn extract_embedded(dst: &Path) -> Option<()> {
    let mut b = crate::assets::STDLIB;
    while b.len() >= 4 {
        let n = u32::from_le_bytes(b[..4].try_into().ok()?) as usize;
        let rel = std::str::from_utf8(b.get(4..4 + n)?).ok()?;
        let m = u64::from_le_bytes(b.get(4 + n..12 + n)?.try_into().ok()?) as usize;
        let data = b.get(12 + n..12 + n + m)?;
        let p = dst.join(rel);
        fs::create_dir_all(p.parent()?).ok()?;
        fs::write(&p, data).ok()?;
        b = &b[12 + n + m..];
    }
    fs::write(dst.join(".done"), "").ok()
}

/// 自分だけが入れる (所有者が自分・権限 0700) 新しいディレクトリを作る。名前は毎回違い、`create_dir` は既存の名前 (他人が先に
/// 置いた道・シンボリックリンク) では失敗するので、共有の `/tmp` でも他の利用者が先に置いた場所を使わない。
fn private_dir(parent: &Path, stem: &str) -> Option<PathBuf> {
    use std::time::{SystemTime, UNIX_EPOCH};
    for i in 0..8u32 {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let p = parent.join(format!("{}.{}.{}.{}", stem, std::process::id(), nanos, i));
        #[cfg(unix)]
        let made = {
            use std::os::unix::fs::{DirBuilderExt, MetadataExt};
            std::fs::DirBuilder::new().mode(0o700).create(&p).is_ok()
                && fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0)
        };
        #[cfg(not(unix))]
        let made = fs::create_dir(&p).is_ok();
        if made {
            return Some(p);
        }
    }
    None
}

/// 実行体に埋め込んだ標準ライブラリの宣言 (`assets::STDLIB`) を、キャッシュの場所 (`KSN_CACHE_DIR` > `~/.cache/ksn` >
/// `XDG_RUNTIME_DIR/ksn`) の `stdlib-<実行体の識別子>/` に展開してその場所を返す (1 度だけ。ディスクに `spec/stdlib` があるときは使われない)。
/// 展開済み (`.done`) でも、使う前に毎回埋め込みとバイト列まで照合し (sec1)、食い違えば警告して作り直す。どの場所も使えない
/// (HOME が無いなど) ときは、共有の一時ディレクトリの決まった名前ではなく、自分だけが入れる新しい一時ディレクトリ (0700) に展開する。
fn embedded_stdlib_dir() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::var_os("KSN_CACHE_DIR")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").filter(|s| !s.is_empty()).map(|h| PathBuf::from(h).join(".cache").join("ksn")))
            .or_else(|| std::env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()).map(|d| PathBuf::from(d).join("ksn")));
        if let Some(base) = base {
            let dir = base.join(format!("stdlib-{}", env!("KSN_BUILD_ID")));
            if dir.join(".done").exists() {
                if stdlib_matches_embedded(&dir) {
                    return Some(dir);
                }
                eprintln!("ksn: warning: the extracted standard library `{}` differs from the one built into this ksn (tampered or damaged); extracting it again", dir.display());
                let _ = fs::remove_dir_all(&dir);
            }
            let tmp = base.join(format!("stdlib-{}.{}.tmp", env!("KSN_BUILD_ID"), std::process::id()));
            let _ = fs::remove_dir_all(&tmp);
            if extract_embedded(&tmp).is_some() {
                if fs::rename(&tmp, &dir).is_err() {
                    // 別のプロセスが先に展開した (中身は下で照合する)。
                    let _ = fs::remove_dir_all(&tmp);
                }
                if dir.join(".done").exists() && stdlib_matches_embedded(&dir) {
                    return Some(dir);
                }
            }
            let _ = fs::remove_dir_all(&tmp);
        }
        let dir = private_dir(&std::env::temp_dir(), "ksn-stdlib")?;
        extract_embedded(&dir).map(|_| dir)
    })
    .clone()
}

/// 32 ビットのターゲット (wasm32) の `core/num.sig`: `usize` / `isize` の定数を 32 ビットの値にし、
/// 32 ビットでは値を失いうる変換 (`usize.from_u64`・`isize.from_i64`・`isize.from_u32`) を `try_from_` にする。
/// 64 ビット用に生成した文面 (`spec/tools/gen_num_sig.py`) を、その行だけ書き換える。
fn num_sig_32(text: &str) -> String {
    let fixed = [
        ("const core.num.usize.BITS:", "const core.num.usize.BITS: u32 = 32u32 pub"),
        ("const core.num.usize.MAX:", "const core.num.usize.MAX: usize = 4294967295usize pub"),
        ("const core.num.isize.BITS:", "const core.num.isize.BITS: u32 = 32u32 pub"),
        ("const core.num.isize.MAX:", "const core.num.isize.MAX: isize = 2147483647isize pub"),
        ("const core.num.isize.MIN:", "const core.num.isize.MIN: isize = -2147483648isize pub"),
    ];
    let lossy = [("usize", "u64"), ("isize", "i64"), ("isize", "u32")];
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut l = line.to_string();
        if let Some((_, new)) = fixed.iter().find(|(p, _)| line.starts_with(p)) {
            l = new.to_string();
        }
        for (t, m) in lossy {
            if line.starts_with(&format!("fn core.num.{t}.from_{m}(")) {
                l = format!("fn core.num.{t}.try_from_{m}(x: {m}) -> Result<{t}, core.num.TryFromIntError> uses [] panics never pub");
            }
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

#[cfg(test)]
pub fn walk_files_for_test(root: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    walk_files(root, exts, out)
}

pub fn load_stdlib() -> Vec<Source> {
    let root = stdlib_dir();
    let rs = norm(&root);
    let mut ps: Vec<(usize, String)> = vec![];
    for (k, ext) in ["sig", "ksn"].iter().enumerate() {
        let mut fs = vec![];
        walk_files(&root, &[*ext, "ksnh"], &mut fs);
        let mut fs: Vec<String> = fs.iter().map(|p| norm(p)).filter(|p| p.ends_with(&format!(".{}", ext)) || (k == 1 && p.ends_with(".ksnh"))).collect();
        if k == 1 {
            fs = pick_sources(fs, true);
        }
        fs.sort();
        ps.extend(fs.into_iter().map(|p| (k, p)));
    }
    // 文面は先にまとめて読む (読み込み用の overlay (`--watch` / LSP) があればそちらが優先。`Source::load` と同じ)。
    let mut texts: Vec<(String, String)> = ps
        .iter()
        .map(|(_, p)| {
            let t = match overlay_get(p) {
                Some(t) => t,
                None => match String::from_utf8(fs::read(p).unwrap_or_default()) {
                    Ok(t) => t,
                    Err(e) => String::from_utf8_lossy(e.as_bytes()).to_string(),
                },
            };
            (p.clone(), t)
        })
        .collect();
    if crate::ptrwidth::bits() == 32 {
        for (p, t) in texts.iter_mut().filter(|(p, _)| p.ends_with("core/num.sig")) {
            *t = num_sig_32(t);
        }
    }
    // 構文解析の結果は実行体の識別子と全文面を鍵にして保存してある (stdcache.rs)。命中すれば構文解析しない。
    let use_cache = crate::check_cache::enabled();
    let key = if use_cache { Some(crate::stdcache::key(&texts)) } else { None };
    let mods: Vec<String> = texts.iter().map(|(p, _)| module_of(p, &rs)).collect();
    if let Some(k) = &key {
        let files: Vec<(&str, &str)> = texts.iter().zip(&mods).map(|((p, _), m)| (p.as_str(), m.as_str())).collect();
        let ld = crate::stdcache::load(k, &files);
        if let Some(defs) = ld {
            return texts
                .into_iter()
                .zip(mods)
                .zip(defs)
                .map(|(((path, text), module), defs)| {
                    let lines = text.split('\n').map(String::from).collect();
                    Source { path, module, text, lines, defs, error: None, all_errors: vec![], is_test: false, ksn: None }
                })
                .collect();
        }
    }
    let out = parse_stdlib(texts, &rs);
    if let Some(k) = &key {
        if out.iter().all(|s| s.error.is_none()) {
            let ds: Vec<&[Def]> = out.iter().map(|s| s.defs.as_slice()).collect();
            crate::stdcache::store(k, &ds);
        }
    }
    out
}

fn parse_stdlib(texts: Vec<(String, String)>, rs: &str) -> Vec<Source> {
    // 構文解析は互いに独立なので、ファイルごとにスレッドで並列化する。順序は保つ。
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8);
    if n == 1 || texts.len() < 4 {
        return texts.into_iter().map(|(p, t)| Source::from_text(&p, rs, t)).collect();
    }
    // 大きいファイルから始める (最後に残った 1 本が全体を待たせないように)。
    let mut order: Vec<usize> = (0..texts.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(texts[i].1.len()));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<Source>>> = texts.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..n {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= texts.len() {
                    break;
                }
                let i = order[i];
                *slots[i].lock().unwrap() = Some(Source::from_text(&texts[i].0, rs, texts[i].1.clone()));
            });
        }
    });
    slots.into_iter().map(|m| m.into_inner().unwrap().expect("stdlib 読み込み")).collect()
}

pub fn find_root() -> Result<PathBuf, ProjectError> {
    let mut d = std::env::current_dir().unwrap_or_default();
    loop {
        if d.join("kasane.toml").exists() {
            return Ok(d);
        }
        if !d.pop() {
            return perr("E9001", "no kasane.toml in this directory or any parent; run `ksn new <name>` to create a package");
        }
    }
}

/// `[unsafe] modules` に列挙されたモジュール名 (完全一致または接頭辞一致の対象)。
pub fn unsafe_modules(m: &toml::Value) -> Vec<String> {
    m.get("unsafe")
        .and_then(|u| u.get("modules"))
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn fresh(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ksn_surface_unit_{}_{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn surf(root: &Path) -> std::collections::BTreeMap<String, String> {
        surface_hashes(&load_package_src(root).unwrap()).unwrap()
    }

    const TOML: &str = "[package]\nname = \"gl\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nmodules = [\"gl.mem\"]\nnative = true\n\n[native]\nstatic = [\"native/libgl.a\"]\ndynamic = [\"m\"]\n";
    const MEM: &str = "extern gl.mem.c_abs(x: i32) -> i32 link \"libc.so.6:abs\"\n\nfn gl.mem.one() -> i32 uses [] panics never pub\n    1i32\nend gl.mem.one\n";

    fn setup(name: &str) -> PathBuf {
        let d = fresh(name);
        write(&d, "kasane.toml", TOML);
        write(&d, "src/gl.ksn", "fn gl.two() -> i32 uses [] panics never pub\n    2i32\nend gl.two\n");
        write(&d, "src/gl/mem.ksn", MEM);
        write(&d, "tests/t.ksn", "fn gl.tests.t.a() -> i32 uses [] panics never\n    1i32\nend gl.tests.t.a\n");
        write(&d, "native/gl.c", "int gl(void) { return 1; }\n");
        write(&d, "native/libgl.a", "!<arch>\nA");
        write(&d, "native/third_party/x.h", "#define X 1\n");
        d
    }

    #[test]
    fn each_surface_changes_only_with_its_own_files() {
        let d = setup("each");
        let base = surf(&d);
        assert_eq!(base.keys().cloned().collect::<Vec<_>>(), ["link", "native", "unsafe"]);
        let ph = package_hash(&d);
        // 面の外 (safe なモジュール・tests・アーカイブ・下のディレクトリの生成物) を変えても面は変わらない。
        write(&d, "src/gl.ksn", "fn gl.two() -> i32 uses [] panics never pub\n    3i32\nend gl.two\n");
        write(&d, "tests/t.ksn", "// x\n");
        write(&d, "native/libgl.a", "!<arch>\nB");
        write(&d, "native/third_party/x.h", "#define X 2\n");
        assert_eq!(surf(&d), base);
        assert_ne!(package_hash(&d), ph, "the package hash still sees the safe module and the archive");
        // unsafe のモジュールの本体の編集は unsafe の面だけを変える。
        write(&d, "src/gl/mem.ksn", &MEM.replace("    1i32", "    4i32"));
        let s = surf(&d);
        assert_ne!(s["unsafe"], base["unsafe"]);
        assert_eq!((&s["link"], &s["native"]), (&base["link"], &base["native"]));
        // link 名の変化は link の面を変える。
        write(&d, "src/gl/mem.ksn", &MEM.replace("libc.so.6:abs", "libc.so.6:labs"));
        let s2 = surf(&d);
        assert_ne!(s2["link"], base["link"]);
        assert_eq!(s2["native"], base["native"]);
        // C のソースと [native] の表は native の面を変える。
        write(&d, "native/gl.c", "int gl(void) { return 2; }\n");
        let s3 = surf(&d);
        assert_ne!(s3["native"], base["native"]);
        write(&d, "kasane.toml", &TOML.replace("[\"m\"]", "[\"m\", \"z\"]"));
        let s4 = surf(&d);
        assert_ne!(s4["native"], s3["native"]);
        assert_eq!(s4["unsafe"], s3["unsafe"], "the [native] table is not in the unsafe surface");
        // アーカイブを作る手順 (build.sh・アセンブリ) も native の面。版上げと手元の雑多なファイルは面の外。
        write(&d, "native/build.sh", "cc -c gl.c\n");
        let s5 = surf(&d);
        assert_ne!(s5["native"], s4["native"], "the build script is in the native surface");
        write(&d, "native/gl.S", "ret\n");
        let s6 = surf(&d);
        assert_ne!(s6["native"], s5["native"], "assembly is in the native surface");
        write(&d, "native/notes.txt", "x\n");
        write(&d, "kasane.toml", &TOML.replace("[\"m\"]", "[\"m\", \"z\"]").replace("0.1.0", "0.2.0"));
        assert_eq!(surf(&d), s6, "a version bump and a stray file leave every surface alone");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_package_without_surfaces_has_none_and_an_outside_archive_is_e9016() {
        let d = fresh("none");
        write(&d, "kasane.toml", "[package]\nname = \"gl\"\nversion = \"0.1.0\"\nedition = 1\n");
        write(&d, "src/gl.ksn", "fn gl.two() -> i32 uses [] panics never pub\n    2i32\nend gl.two\n");
        assert!(surf(&d).is_empty());
        write(&d, "kasane.toml", "[package]\nname = \"gl\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nnative = true\n\n[native]\nstatic = [\"../libgl.a\"]\n");
        let e = surface_hashes(&load_package_src(&d).unwrap()).unwrap_err();
        assert_eq!(e.code, "E9016");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_package_hash_keeps_its_concatenation() {
        // 8.1 の形 (パス, 0x00, 長さ u64 LE, 内容 をパスのバイト順に) を独立に組んで、hash_parts への書き換えで値が変わらないことを固定する。
        let d = fresh("ph");
        write(&d, "kasane.toml", "[package]\nname = \"gl\"\nversion = \"0.1.0\"\nedition = 1\n\n[unsafe]\nnative = true\n\n[native]\nstatic = [\"./v/l.a\"]\n");
        write(&d, "src/gl.ksn", "a");
        write(&d, "src/gl/b.ksn", "bb");
        write(&d, "v/l.a", "ccc");
        let mut h = Sha256::new();
        for rel in ["kasane.toml", "src/gl.ksn", "src/gl/b.ksn", "v/l.a"] {
            let data = fs::read(d.join(rel)).unwrap();
            h.update(rel.as_bytes());
            h.update([0u8]);
            h.update((data.len() as u64).to_le_bytes());
            h.update(&data);
        }
        let want = format!("sha256:{}", h.finalize().iter().map(|b| format!("{:02x}", b)).collect::<String>());
        assert_eq!(package_hash(&d), want);
        let _ = fs::remove_dir_all(&d);
    }
}
