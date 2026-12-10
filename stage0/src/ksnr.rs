//! `.ksnr` (Rust の部分集合) → 正規形 `.ksn` の写しの核 (設計_入力言語と拡張子 6.2 の 1 の「字面の段」)。
//!
//! 出すのは「生の正規形」(内部だけの形): `uses`・`panics` と整数の接尾辞と閉包の型・capture は省いたまま。
//! 後ろの段 (`ksn fix` 相当の推論の直し・`ksn fmt`) が埋めて整える。ここが受け持つのは写し方の
//! 種類 1 (表面: 字面だけで決まる) と、型が字面から分かる範囲の種類 2。Rust の意味と Kasane の意味が
//! 一致すると 1 行で言えない形 (種類 3) は黙って選ばず、`.ksnr` の行・列で E0072 を出して主案を示す。
//! 部分集合の外は E0070、型が字面から決まらない形 (推論の段へ回す) は E0073。
//! 写す道具は信頼の外 (設計 1.3): ここの誤りは「検査を通らない `.ksn`」か「意図と違う `.ksn`」として現れるだけ。
//!
//! 範囲外 (手順 2 以降): ソースマップ・`//` コメントの保存・閉包・種類 3 の対応表・逆変換・既存 CLI への配線。

#![allow(dead_code)] // ponytail: 配線 (手順 2 以降) までは隠しの入口と試験だけが使う

use std::collections::HashSet;
use syn::spanned::Spanned;
use syn::{BinOp, Expr, Item, Lit, Pat, Stmt, Type};

#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub code: &'static str,
    pub line: usize,
    pub col: usize,
    pub msg: String,
    /// 主案 (そのまま貼れる `.ksnr` の書き方)。
    pub fix: Option<String>,
}

/// `#[panics(..)]`・`#[uses(..)]` の上限。生の正規形には書かず横の表に持つ (設計 6.2 の 1)。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bound {
    pub fqn: String,
    pub panics: Option<String>,
    pub uses: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub raw: String,
    pub bounds: Vec<Bound>,
    /// ソースマップ (行単位): `raw` の i 行目 (0 始まり) → `.ksnr` の (行, 列)。文・項目・match の腕の頭で印を付け、
    /// 印の無い行 (閉じの `}`・`end` など) は直前の印を引き継ぐ。トークン単位の対応 (設計 6.2 の 2 段目) は後の手順。
    pub map: Vec<(usize, usize)>,
}

impl Translation {
    /// 生の正規形の行 (1 始まり) に対応する `.ksnr` の (行, 列)。
    pub fn ksnr_pos(&self, raw_line: usize) -> Option<(usize, usize)> {
        self.map.get(raw_line.checked_sub(1)?).copied()
    }

    /// 横の表 (`#[uses(..)]`・`#[panics(..)]`) を、本体のある関数の見出しの `uses [..] panics ..` に書く。両方そろった関数だけ
    /// (文法は uses と panics を対でしか省けない。設計 6.2 の 1)。効果変数 (`uses [E] panics P`) は推論できないのでこれで決まる。
    /// 書かない関数の uses・panics は後ろの推論 (`ksn fix`) が決める。照合 (宣言が実際より広くないか) は検査器の E4025 の仕事。
    pub fn with_bounds(&self) -> String {
        let mut lines: Vec<String> = self.raw.lines().map(String::from).collect();
        for b in &self.bounds {
            let (Some(u), Some(p)) = (&b.uses, &b.panics) else { continue };
            for l in lines.iter_mut() {
                let Some(rest) = l.strip_prefix(&format!("fn {}", b.fqn)) else { continue };
                if !(rest.starts_with('(') || rest.starts_with('[')) {
                    continue;
                }
                // 引数の `)` の後ろの ` -> ` から先が戻り値の型と関数自身の属性 (引数・戻り値の fn ポインタ型の `uses [..]` と区別する)。
                let open = l.find('(').unwrap_or(0);
                let mut depth = 0i32;
                let close = l[open..].char_indices().find_map(|(i, c)| {
                    depth += (c == '(') as i32 - (c == ')') as i32;
                    (depth == 0).then_some(open + i)
                });
                let Some(from) = close.and_then(|c| l[c..].find(" -> ").map(|i| c + i + 4)) else { continue };
                if l[from..].matches(" uses [").count() > l[from..].matches("fn(").count() {
                    continue;
                }
                let at = [" impls ", " stack ", " depth ", " heap "].iter().filter_map(|k| l[from..].find(k)).chain(l[from..].strip_suffix(" pub").map(|s| s.len())).min().map_or(l.len(), |i| from + i);
                l.insert_str(at, &format!(" uses [{}] panics {}", u.join(", "), p));
                break;
            }
        }
        lines.join("\n") + if self.raw.ends_with('\n') { "\n" } else { "" }
    }
}

const MARK_OPEN: char = '\u{1}';
const MARK_CLOSE: char = '\u{2}';

/// 文・項目の頭に付ける位置の印 (`translate` の最後で取り除いて行の表にする)。
fn mark<T: Spanned>(t: &T) -> String {
    let (l, c) = pos(t);
    format!("{MARK_OPEN}{l}:{c}{MARK_CLOSE}")
}

/// 印を取り除き、行ごとの `.ksnr` 位置の表を作る。
fn strip_marks(raw: &str) -> (String, Vec<(usize, usize)>) {
    let (mut out, mut map, mut cur) = (String::new(), vec![], (1, 1));
    for line in raw.split_inclusive('\n') {
        let mut rest = line;
        let mut first = true;
        while let Some(a) = rest.find(MARK_OPEN) {
            let b = rest[a..].find(MARK_CLOSE).map_or(rest.len(), |b| a + b);
            if first {
                if let Some((l, c)) = rest[a + 1..b].split_once(':') {
                    cur = (l.parse().unwrap_or(cur.0), c.parse().unwrap_or(cur.1));
                }
                first = false;
            }
            out.push_str(&rest[..a]);
            rest = &rest[(b + 1).min(rest.len())..];
        }
        out.push_str(rest);
        map.push(cur);
    }
    (out, map)
}

fn unraw_gen(ts: proc_macro2::TokenStream) -> proc_macro2::TokenStream {
    use proc_macro2::TokenTree as TT;
    ts.into_iter()
        .map(|t| match t {
            TT::Group(g) => {
                let mut ng = proc_macro2::Group::new(g.delimiter(), unraw_gen(g.stream()));
                ng.set_span(g.span());
                TT::Group(ng)
            }
            TT::Ident(i) if i.to_string() == "r#gen" => TT::Ident(proc_macro2::Ident::new("gen", i.span())),
            t => t,
        })
        .collect()
}

/// `src` (`.ksnr` の文面) を、モジュール `module` (例 `demo`・`demo.shape`) の生の正規形へ写す。
pub fn translate(src: &str, module: &str) -> Result<Translation, Vec<Diag>> {
    let toks = src.parse::<proc_macro2::TokenStream>();
    // `r#gen` (Rust 2024 の予約語を名前に使う生識別子) は `gen` に戻して読む。他の `r#` は ident_tokens が拒む。
    // (組み直した Group は開き括弧・閉じ括弧の位置を失い、複数行の配列などの字面の判定が変わるので、`r#gen` があるときだけ組み直す。)
    let parsed = match &toks {
        Ok(ts) if src.contains("r#gen") => syn::parse2::<syn::File>(unraw_gen(ts.clone())),
        _ => syn::parse_file(src),
    };
    let file = parsed.map_err(|e| {
        let s = e.span().start();
        if let Some((line, col)) = ksn_form(src) {
            return vec![Diag { code: "E0071", line, col, msg: "これは `.ksn` の形である。`.ksnr` は Rust の形で書く".into(), fix: Some(ksn_form_fix(src, module)) }];
        }
        vec![Diag { code: "E0070", line: s.line, col: s.column + 1, msg: format!("Rust として読めない: {}", e), fix: None }]
    })?;
    let mut cx = Cx::new(module);
    if let Ok(ts) = toks {
        cx.ident_tokens(ts);
    }
    cx.collect_names(&file.items);
    let out = cx.file(&file);
    if cx.diags.is_empty() {
        let (raw, map) = strip_marks(&out);
        Ok(Translation { raw, bounds: cx.bounds, map })
    } else {
        Err(cx.diags)
    }
}

/// 隠しの入口 `ksn ksnr-translate <file.ksnr> <module>`: 生の正規形を標準出力へ、診断は標準エラーへ (行:列 符号 文面)。
/// `--map` で生の正規形の行 → `.ksnr` の行:列 の表 (`map 生の行 行:列`) も標準エラーへ出す。`ksn fmt` への組み込みが入るまでの、試験と手作業の確認用。
pub fn cmd(args: &[String]) -> i32 {
    let (Some(path), Some(module)) = (args.first(), args.get(1)) else {
        eprintln!("使い方: ksn ksnr-translate <file.ksnr> <module>");
        return 2;
    };
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {}", path, e);
            return 2;
        }
    };
    match translate(&src, module) {
        Ok(t) => {
            // `--apply-bounds`: 横の表の効果を見出しに書いた形で出す (往復の道具 tests/ksnr_roundtrip.py が使う)。
            print!("{}", if args.iter().any(|a| a == "--apply-bounds") { t.with_bounds() } else { t.raw.clone() });
            if args.iter().any(|a| a == "--map") {
                for (i, (l, c)) in t.map.iter().enumerate() {
                    eprintln!("map {} {}:{}", i + 1, l, c);
                }
            }
            for b in &t.bounds {
                eprintln!("bound {} panics={:?} uses={:?}", b.fqn, b.panics, b.uses);
            }
            0
        }
        Err(ds) => {
            for d in ds {
                eprintln!("{}:{}:{}: {} {}{}", path, d.line, d.col, d.code, d.msg, d.fix.map(|f| format!("\n  主案: {}", f)).unwrap_or_default());
            }
            1
        }
    }
}

const STD_TYPES: &[(&str, &str)] = &[
    ("Vec", "std.vec.Vec"),
    ("String", "std.string.String"),
    ("HashMap", "std.collections.HashMap"),
    ("BTreeMap", "std.collections.BtreeMap"),
    ("VecDeque", "std.collections.VecDeque"),
    ("Box", "std.boxed.Box"),
    ("Eq", "core.cmp.Eq"),
    ("Ord", "core.cmp.Ord"),
    ("PartialEq", "core.cmp.PartialEq"),
    ("PartialOrd", "core.cmp.PartialOrd"),
    ("Clone", "core.ops.Clone"),
    ("Copy", "core.ops.Copy"),
    ("Drop", "core.ops.Drop"),
    ("Fn", "core.ops.Fn"),
    ("FnMut", "core.ops.FnMut"),
    ("FnOnce", "core.ops.FnOnce"),
    ("Debug", "core.fmt.Debug"),
    ("Display", "core.fmt.Display"),
    ("Send", "core.marker.Send"),
    ("Sync", "core.marker.Sync"),
    ("Hash", "core.hash.Hash"),
    ("Iterator", "core.iter.Iterator"),
];

const PRIMS: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char"];

struct Cx {
    module: String,
    /// この file で宣言した項目の名前 (fn・型・const・static・trait)。
    names: HashSet<String>,
    /// `use` で取り込んだ名前 (`use crate::demo::shape;` の `shape`)。
    imports: HashSet<String>,
    self_ty: Option<String>,
    /// 局所名の幕 (let の重ね書きの検出と `as` の型引き用)。
    scopes: Vec<Vec<(String, Option<String>)>>,
    diags: Vec<Diag>,
    bounds: Vec<Bound>,
    /// 今の fn が明示の `#[panics(never)]` を持つ (unwrap・添字を止める。設計 4.2)。
    never: bool,
    /// 借りて取り込む閉包の本体の中: (閉包の本体の幕の深さ, 借りて取り込んだ名前)。値の位置の使用に `*` を足す (設計 6.2 の 3)。
    caps: Vec<(usize, HashSet<String>)>,
    /// 受け手・欄・添字の土台の名前には `*` を足さない (自動の参照外し)。
    no_star: bool,
    /// 代入・複合代入の左辺の名前は型に関わらず `*` を足す。
    force_star: bool,
    /// `*` を足さない名前の位置 (式の住所): 閉包の末尾の式・呼び出しの関数の位置 (既存の `.ksn` は `x`・`c()` と書く)。
    plain_paths: HashSet<usize>,
    /// `let mut x` の名前 (閉包の末尾の `x` に `*` を足すかの判定に使う。変更する名前は名前のまま返す形に寄せる)。
    mut_names: HashSet<String>,
    /// `let x = ..` の名前 (引数は含まない)。
    let_names: HashSet<String>,
    /// 呼び出しの引数の位置の名前 (型が基本型と分かるときだけ `*` を足す。他は `&&T` → `&T` の強制に任せる)。
    arg_paths: HashSet<usize>,
    /// この file の `&mut self` のメソッド名 (閉包が `&mut` で取り込むかの判定用)。
    mut_methods: HashSet<String>,
}

/// 標準ライブラリの `&mut self` のメソッド (spec/stdlib の `self: &mut`)。閉包の本体で `x.m(..)` と呼ぶ名前を `&mut` で取り込む印。
const MUT_METHODS: &[&str] = &[
    "append", "as_mut", "as_mut_slice", "clear", "compact", "copy_from", "dedup", "extend_from_slice", "get_mut", "grow", "insert", "next", "next_u64", "pop", "pop_back",
    "pop_front", "push", "push_back", "push_bytes", "push_front", "push_str", "push_u64", "push_i64", "remove", "reserve", "resize", "reverse", "sort", "sort_unstable", "swap",
    "swap_remove", "take", "truncate", "write", "write_str", "write_bytes", "flush", "read", "feed", "finish", "sub_mut", "rotate_up", "set_link", "step", "drop",
];

/// 閉包の本体の字句の中で `&mut` で取り込むべき名前 (代入・複合代入・`&mut x`・`&mut self` のメソッド呼び出しの土台)。
fn mutated_names(ts: proc_macro2::TokenStream, outer: &HashSet<String>, mm: &HashSet<String>, out: &mut HashSet<String>) {
    use proc_macro2::TokenTree as TT;
    let v: Vec<TT> = ts.into_iter().collect();
    let p = |i: usize| -> Option<char> {
        match v.get(i) {
            Some(TT::Punct(p)) => Some(p.as_char()),
            _ => None,
        }
    };
    for (i, t) in v.iter().enumerate() {
        match t {
            TT::Group(g) => mutated_names(g.stream(), outer, mm, out),
            TT::Ident(id) if outer.contains(&id.to_string()) && !(i > 0 && p(i - 1) == Some('.')) => {
                let name = id.to_string();
                // `&mut x`
                if i >= 2 && matches!(&v[i - 1], TT::Ident(m) if m == "mut") && p(i - 2) == Some('&') {
                    out.insert(name);
                    continue;
                }
                // 土台の後ろの `[..]` と `.欄` をたどる。
                let mut j = i + 1;
                let mut last_method = None;
                loop {
                    match v.get(j) {
                        Some(TT::Group(g)) if g.delimiter() == proc_macro2::Delimiter::Bracket => j += 1,
                        Some(TT::Punct(d)) if d.as_char() == '.' => match (v.get(j + 1), v.get(j + 2)) {
                            (Some(TT::Ident(m)), Some(TT::Group(g))) if g.delimiter() == proc_macro2::Delimiter::Parenthesis => {
                                last_method = Some(m.to_string());
                                j += 3;
                            }
                            (Some(TT::Ident(_)), _) => {
                                last_method = None;
                                j += 2;
                            }
                            _ => break,
                        },
                        _ => break,
                    }
                    if let Some(m) = &last_method {
                        // メソッドの呼び出しで終わる: `&mut self` のメソッドなら変更。続く `.` があれば先へ。
                        if p(j) != Some('.') {
                            if MUT_METHODS.contains(&m.as_str()) || mm.contains(m) {
                                out.insert(name.clone());
                            }
                            break;
                        }
                    }
                }
                // 代入・複合代入 (`==`・`=>` は除く)。
                let assign = match (p(j), p(j + 1), p(j + 2)) {
                    (Some('='), n, _) => !matches!(n, Some('=') | Some('>')),
                    (Some('+' | '-' | '*' | '/' | '%' | '^' | '&' | '|'), Some('='), _) => true,
                    (Some('<'), Some('<'), Some('=')) | (Some('>'), Some('>'), Some('=')) => true,
                    _ => false,
                };
                if assign && last_method.is_none() {
                    out.insert(name);
                }
            }
            _ => {}
        }
    }
}

/// E0071 の主案: 入力を写し直した Rust の形 (そのまま貼れる)。逆変換が読めない形のときだけ固定の案内にする。
fn ksn_form_fix(src: &str, module: &str) -> String {
    const GENERIC: &str = "`end 名前`・`uses [..]`・FQN の `fn a.b(`・`import` を使わず、Rust の `fn f() { .. }`・`use ..;` で書く";
    match crate::ksnr_rev::reverse(src, module, &HashSet::new()) {
        Ok((rust, _)) => {
            let lines: Vec<&str> = rust.lines().collect();
            let head = lines.iter().take(40).copied().collect::<Vec<_>>().join("\n");
            format!("次の形に書き直す (`.ksn` を写し直した Rust の形){}\n{}", if lines.len() > 40 { " (先頭 40 行)" } else { "" }, head)
        }
        Err(_) => GENERIC.to_string(),
    }
}

/// `.ksn` の形 (`end 名前`・`uses [`・FQN の `fn a.b(`・`import`) の行を生テキストから探す。syn が読めなかったときだけ呼ぶ。
fn ksn_form(src: &str) -> Option<(usize, usize)> {
    for (i, l) in src.lines().enumerate() {
        let t = l.trim_start();
        let col = l.len() - t.len() + 1;
        let w: Vec<&str> = t.split_whitespace().collect();
        let fqn_fn = t.strip_prefix("fn ").map_or(false, |r| {
            let name: String = r.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.').collect();
            name.contains('.') && r[name.len()..].starts_with(['(', '<'])
        });
        let ksn = fqn_fn
            || (w.len() >= 2 && w[0] == "end" && w[1].chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.'))
            || (w.len() >= 2 && w[0] == "import" && !t.ends_with(';'))
            || t.contains(" uses [");
        if ksn {
            return Some((i + 1, col));
        }
    }
    None
}

fn ind(n: usize) -> String {
    "    ".repeat(n)
}

fn pos<T: Spanned>(t: &T) -> (usize, usize) {
    let s = t.span().start();
    (s.line, s.column + 1)
}

impl Cx {
    fn new(module: &str) -> Cx {
        Cx { module: module.to_string(), names: HashSet::new(), imports: HashSet::new(), self_ty: None, scopes: vec![], diags: vec![], bounds: vec![], never: false, caps: vec![], no_star: false, force_star: false, plain_paths: HashSet::new(), mut_names: HashSet::new(), let_names: HashSet::new(), arg_paths: HashSet::new(), mut_methods: HashSet::new() }
    }

    fn diag<T: Spanned>(&mut self, code: &'static str, at: &T, msg: &str, fix: Option<&str>) -> String {
        let (line, col) = pos(at);
        self.diags.push(Diag { code, line, col, msg: msg.to_string(), fix: fix.map(String::from) });
        "<error>".to_string()
    }

    fn outside<T: Spanned>(&mut self, at: &T, what: &str) -> String {
        self.diag("E0070", at, &format!("Kasane の部分集合の外の Rust の形: {}", what), None)
    }

    /// `r#` つきの名前と非 ASCII の識別子 (見た目の似た文字を含む) は `.ksnr` の行で拒む。
    fn ident_tokens(&mut self, ts: proc_macro2::TokenStream) {
        for t in ts {
            match t {
                proc_macro2::TokenTree::Group(g) => self.ident_tokens(g.stream()),
                proc_macro2::TokenTree::Ident(i) => {
                    let n = i.to_string();
                    if n == "gen" {
                        self.diag("E0070", &i, "名前 `gen` は Rust 2024 の予約語なので生識別子 `r#gen` と書く (Kasane の名前は `gen` のまま写す。設計 2.3)", Some("`r#gen` と書く"));
                    }
                    if (n.starts_with("r#") && n != "r#gen") || !n.is_ascii() {
                        self.diag("E0070", &i, &format!("名前 `{}` は書けない (`r#` つき・非 ASCII の識別子は Kasane の字句に無い)", n), Some("別の名前 (ASCII) にする"));
                    }
                }
                _ => {}
            }
        }
    }

    fn fqn(&self, name: &str) -> String {
        format!("{}.{}", self.module, name)
    }

    fn collect_names(&mut self, items: &[Item]) {
        for it in items {
            let is_mut_self = |sig: &syn::Signature| matches!(sig.inputs.first(), Some(syn::FnArg::Receiver(r)) if r.reference.is_some() && r.mutability.is_some());
            match it {
                Item::Impl(im) => {
                    for x in &im.items {
                        if let syn::ImplItem::Fn(f) = x {
                            if is_mut_self(&f.sig) {
                                self.mut_methods.insert(f.sig.ident.to_string());
                            }
                        }
                    }
                }
                Item::Trait(t) => {
                    for x in &t.items {
                        if let syn::TraitItem::Fn(f) = x {
                            if is_mut_self(&f.sig) {
                                self.mut_methods.insert(f.sig.ident.to_string());
                            }
                        }
                    }
                }
                _ => {}
            }
            let n = match it {
                Item::Fn(f) => Some(f.sig.ident.to_string()),
                Item::Struct(s) => Some(s.ident.to_string()),
                Item::Enum(e) => Some(e.ident.to_string()),
                Item::Trait(t) => Some(t.ident.to_string()),
                Item::Const(c) => Some(c.ident.to_string()),
                Item::Static(s) => Some(s.ident.to_string()),
                Item::Use(u) => {
                    self.collect_use(&u.tree, true);
                    None
                }
                Item::ForeignMod(fm) => {
                    for fi in &fm.items {
                        if let syn::ForeignItem::Fn(f) = fi {
                            self.names.insert(f.sig.ident.to_string());
                        }
                    }
                    None
                }
                Item::Mod(m) if m.ident == "tests" && is_cfg_test(&m.attrs) => {
                    if let Some((_, inner)) = &m.content {
                        self.collect_names(inner);
                    }
                    None
                }
                _ => None,
            };
            if let Some(n) = n {
                // モジュール・関数・型の段は RESERVED_NAMES (パッケージ名と FQN の段) に掛かる。
                // 文脈キーワード (`derive`・`linear`・`layout`・`capture` など) は `.ksn` の字句で名前のまま読め、検査器も受ける。
                if crate::project::RESERVED_NAMES.contains(&n.as_str()) && !crate::lexer::is_contextual(&n) {
                    self.diag("E0070", it, &format!("名前 `{}` は Kasane の予約名で `.ksn` に書けない", n), Some("別の名前にする"));
                }
                self.names.insert(n);
            }
        }
    }

    /// `use crate::..`・`self::..`・`super::..` で取り込んだ名前だけ imports に入れる。
    /// 標準ライブラリの名前は FQN に写す (STD_TYPES) ので入れない。
    fn collect_use(&mut self, t: &syn::UseTree, root: bool) {
        match t {
            syn::UseTree::Path(p) => {
                if !root || matches!(p.ident.to_string().as_str(), "crate" | "self" | "super") {
                    self.collect_use(&p.tree, false);
                } else if matches!(p.ident.to_string().as_str(), "std" | "core" | "alloc") {
                    self.collect_std_use(&p.tree);
                }
            }
            syn::UseTree::Name(n) if !root => {
                self.imports.insert(n.ident.to_string());
            }
            syn::UseTree::Group(g) => g.items.iter().for_each(|i| self.collect_use(i, root)),
            _ => {}
        }
    }

    /// 標準ライブラリのモジュールの取り込み (`use std::fs;` の `fs`。最後が小文字の名前だけ。型の名前は STD_TYPES が受け持つ)。
    fn collect_std_use(&mut self, t: &syn::UseTree) {
        match t {
            syn::UseTree::Path(p) => self.collect_std_use(&p.tree),
            syn::UseTree::Name(n) if n.ident.to_string().starts_with(|c: char| c.is_ascii_lowercase()) => {
                self.imports.insert(n.ident.to_string());
            }
            syn::UseTree::Group(g) => g.items.iter().for_each(|i| self.collect_std_use(i)),
            _ => {}
        }
    }

    // ---- ファイルと項目 ----

    fn file(&mut self, f: &syn::File) -> String {
        let mut imports = vec![];
        let mut consts = vec![];
        let mut types = vec![];
        let mut externs = vec![];
        let mut impl_only = vec![];
        let mut fns = vec![];
        let mut tests = vec![];
        let mdoc = self.doc(&f.attrs, 0, true);
        for it in &f.items {
            match it {
                Item::Use(u) => {
                    let s = self.use_item(u);
                    imports.extend(s);
                }
                Item::Const(_) | Item::Static(_) => consts.push(mark(it) + &self.const_item(it)),
                Item::Struct(s) => types.push(mark(s) + &self.struct_item(s)),
                Item::Enum(e) => types.push(mark(e) + &self.enum_item(e)),
                Item::Trait(t) => types.push(mark(t) + &self.trait_item(t)),
                Item::Fn(func) => {
                    if func.attrs.iter().any(|a| a.path().is_ident("test")) {
                        tests.push(mark(func) + &self.test_fn(func));
                    } else {
                        fns.push(mark(func) + &self.fn_item(func, None, None));
                    }
                }
                Item::Impl(i) => {
                    let (only, fs) = self.impl_item(i);
                    impl_only.extend(only);
                    fns.extend(fs);
                }
                Item::ForeignMod(fm) => {
                    let abi_c = fm.abi.name.as_ref().is_some_and(|n| n.value() == "C");
                    if !abi_c || fm.unsafety.is_some() {
                        self.outside(fm, "`extern \"C\" { .. }` 以外の extern ブロック");
                    }
                    for fi in &fm.items {
                        match fi {
                            syn::ForeignItem::Fn(f) => externs.push(mark(f) + &self.extern_fn(f)),
                            other => {
                                self.outside(other, "extern ブロックの中は fn だけ受ける");
                            }
                        }
                    }
                }
                Item::Mod(m) => {
                    // `#[cfg(test)] mod tests { .. }` だけ受け、中の `use super::*;` は写さない。
                    if m.ident == "tests" && is_cfg_test(&m.attrs) {
                        if let Some((_, items)) = &m.content {
                            for ti in items {
                                match ti {
                                    Item::Fn(func) if func.attrs.iter().any(|a| a.path().is_ident("test")) => tests.push(mark(func) + &self.test_fn(func)),
                                    // 試験の補助 fn は ordinary な fn として写す (cfg(test) の区別は Kasane に無い)。
                                    Item::Fn(func) => fns.push(mark(func) + &self.fn_item(func, None, None)),
                                    Item::Use(u) if matches!(&u.tree, syn::UseTree::Path(p) if p.ident == "super" && matches!(&*p.tree, syn::UseTree::Glob(_))) => {}
                                    other => {
                                        self.outside(other, "`mod tests` の中は `use super::*;`・fn だけ受ける");
                                    }
                                }
                            }
                        }
                    } else {
                        self.outside(m, "`mod` (子モジュールはファイルの場所で決まる。`#[cfg(test)] mod tests` だけ受ける)");
                    }
                }
                other => {
                    let w = match other {
                        Item::Type(_) => "型の別名 `type X = ..` は展開して書く (E0063)",
                        Item::Macro(_) => "項目の位置のマクロ",
                        _ => "この項目",
                    };
                    self.outside(other, w);
                }
            }
        }
        let mut groups: Vec<Vec<String>> = vec![];
        if !mdoc.is_empty() {
            groups.push(vec![mdoc.trim_end().to_string()]);
        }
        for g in [imports, consts, types, externs, impl_only, fns, tests] {
            if !g.is_empty() {
                groups.push(g);
            }
        }
        let mut s = groups.iter().map(|g| g.join("\n\n")).collect::<Vec<_>>().join("\n\n");
        s.push('\n');
        s
    }

    /// `///`・`//!` (`#[doc]`) の検査だけ行い、正規形には書かない (`.ksn` にコメントは置けない。E0059)。
    /// 説明の行き先 (`.ksnr` に残す・写しの横の表に持つ) は手順 2 のソースマップと一緒に決める。
    fn doc(&mut self, attrs: &[syn::Attribute], _n: usize, inner: bool) -> String {
        for a in attrs {
            if !a.path().is_ident("doc") || matches!(a.style, syn::AttrStyle::Inner(_)) != inner {
                continue;
            }
            let ok = matches!(&a.meta, syn::Meta::NameValue(nv) if matches!(&nv.value, Expr::Lit(syn::ExprLit { lit: Lit::Str(_), .. })));
            if !ok {
                self.outside(a, "手書きの `#[doc]`");
            }
        }
        String::new()
    }

    fn use_item(&mut self, u: &syn::ItemUse) -> Vec<String> {
        let mut out = vec![];
        self.use_tree(&u.tree, vec![], u, &mut out);
        out
    }

    fn use_tree<T: Spanned>(&mut self, t: &syn::UseTree, mut pre: Vec<String>, at: &T, out: &mut Vec<String>) {
        match t {
            syn::UseTree::Path(p) => {
                pre.push(p.ident.to_string());
                self.use_tree(&p.tree, pre, at, out);
            }
            syn::UseTree::Name(n) => {
                pre.push(n.ident.to_string());
                // `use super::*` 相当の試験用の取り込みは写さない。
                match self.use_path(&pre) {
                    Some(p) => out.push(format!("import {}", p)),
                    None if matches!(pre[0].as_str(), "std" | "core" | "alloc") => {
                        // FQN で書く規則 (設計 2.1)。表にある名前は使う側で FQN に写す。小文字のモジュールは `import` に写す。
                        let last = pre.last().unwrap();
                        if pre.len() >= 2 && last.starts_with(|c: char| c.is_ascii_lowercase()) {
                            out.push(format!("import {}", pre.join(".")));
                        } else if !STD_TYPES.iter().any(|(k, _)| k == last) {
                            self.diag("E0070", at, &format!("標準ライブラリの `{}` は写しの表に無い (FQN で書く)", pre.join("::")), Some("FQN で直接書く"));
                        }
                    }
                    None => {
                        self.diag("E0070", at, &format!("外部クレートの `use {}` は書けない", pre.join("::")), Some("`crate::..` か標準ライブラリの名前にする"));
                    }
                }
            }
            syn::UseTree::Group(g) => g.items.iter().for_each(|i| self.use_tree(i, pre.clone(), at, out)),
            _ => {
                self.outside(at, "`use` の `*`・`as`");
            }
        }
    }

    /// `crate::demo::shape` → `demo.shape`。標準ライブラリの項目 (`std::..`・`core::..`) の `use` は
    /// FQN で書く規則 (設計 2.1) なので import には写さず None。
    fn use_path(&self, p: &[String]) -> Option<String> {
        match p.first().map(String::as_str) {
            Some("crate") => Some(p[1..].join(".")),
            Some("self") => Some(format!("{}.{}", self.module, p[1..].join("."))),
            Some("super") => {
                let mut m: Vec<&str> = self.module.split('.').collect();
                m.pop();
                m.extend(p[1..].iter().map(String::as_str));
                Some(m.join("."))
            }
            _ => None,
        }
    }

    fn vis(&mut self, v: &syn::Visibility) -> bool {
        if let syn::Visibility::Restricted(_) = v {
            self.diag("E0070", v, "`pub(crate)`・`pub(super)`・`pub(in ..)` は Kasane に対応が無い", Some("`pub` にするか、書かない"));
        }
        matches!(v, syn::Visibility::Public(_))
    }

    fn const_item(&mut self, it: &Item) -> String {
        let (kw, vis, ident, ty, e, attrs) = match it {
            Item::Const(c) => ("const", &c.vis, &c.ident, &*c.ty, &*c.expr, &c.attrs),
            Item::Static(s) => ("static", &s.vis, &s.ident, &*s.ty, &*s.expr, &s.attrs),
            _ => unreachable!(),
        };
        let doc = self.doc(attrs, 0, false);
        if let Item::Static(st) = it {
            if !matches!(st.mutability, syn::StaticMutability::None) {
                self.diag("E0070", st, "`static mut` は Kasane に対応が無い", Some("`static` にして、可変な状態は値として持ち回る"));
            }
        }
        for a in attrs.iter().filter(|a| !a.path().is_ident("doc")) {
            let n = a.path().get_ident().map(|i| i.to_string()).unwrap_or_default();
            self.diag("E0070", a, &format!("一覧に無い属性 `#[{}]` (黙って無視せず拒む)", n), None);
        }
        let t = self.ty(ty);
        let v = self.expr(e, 0);
        format!("{}{} {}: {} = {}{}", doc, kw, self.fqn(&ident.to_string()), t, v, if self.vis(vis) { " pub" } else { "" })
    }

    fn derives_and_flags(&mut self, attrs: &[syn::Attribute]) -> String {
        let mut s = String::new();
        let mut derive = vec![];
        let mut linear = false;
        for a in attrs {
            if a.path().is_ident("derive") {
                let r = a.parse_nested_meta(|m| {
                    derive.push(m.path.get_ident().map(|i| i.to_string()).unwrap_or_default());
                    Ok(())
                });
                if r.is_err() {
                    self.outside(a, "`#[derive(..)]` の引数");
                }
            } else if a.path().is_ident("repr") {
                let ok = a.parse_args::<syn::Ident>().map(|i| i == "C").unwrap_or(false);
                if ok {
                    s.push_str(" layout c");
                } else {
                    self.diag("E0070", a, "受ける `#[repr]` は `#[repr(C)]` だけ", None);
                }
            } else if a.path().is_ident("linear") {
                linear = true;
            } else if a.path().is_ident("range") {
                // `#[range(lo, hi)]` は整数 1 つのタプル構造体の範囲 (範囲型。`struct_item` が読む)。Rust に範囲型は無いので属性で運ぶ。
            } else if !(a.path().is_ident("doc") || a.path().is_ident("test")) {
                let n = a.path().get_ident().map(|i| i.to_string()).unwrap_or_default();
                self.diag("E0070", a, &format!("一覧に無い属性 `#[{}]` (黙って無視せず拒む)", n), None);
            }
        }
        if !derive.is_empty() {
            s.push_str(&format!(" derive [{}]", derive.join(", ")));
        }
        if linear {
            s.push_str(" linear");
        }
        s
    }

    fn struct_item(&mut self, s: &syn::ItemStruct) -> String {
        let name = self.fqn(&s.ident.to_string());
        let doc = self.doc(&s.attrs, 0, false);
        let flags = self.derives_and_flags(&s.attrs);
        let g = self.generics(&s.generics);
        if s.generics.lifetimes().next().is_some() {
            self.diag("E3060", &s.generics, "参照を欄に持つ型・寿命つきの型宣言は書けない", Some("所有する型 (`String`) にする"));
        }
        // 整数 1 つのタプル構造体 `struct X(u32);` は区別型 `type app.X = u32 pub` (設計_改修計画 C1)。`new`・`get`・比較は処理系が足すので、
        // derive や `impl` は書かない (`.ksnr` の逆変換はこの形を出す)。`.0` の直接の使い方は写さない。
        // `#[range(lo, hi)]` を付けると範囲型 `type app.X = u8 range lo..=hi pub` (段 6。Rust に範囲型は無いので属性で書く)。
        let range = s.attrs.iter().find(|a| a.path().is_ident("range")).map(|a| a.parse_args_with(syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated));
        let mut range_txt = String::new();
        if let Some(r) = &range {
            let bound = |e: &syn::Expr| -> Option<String> {
                match e {
                    syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(i), .. }) if i.suffix().is_empty() => Some(i.base10_digits().to_string()),
                    syn::Expr::Unary(syn::ExprUnary { op: syn::UnOp::Neg(_), expr, .. }) => match &**expr {
                        syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Int(i), .. }) if i.suffix().is_empty() => Some(format!("-{}", i.base10_digits())),
                        _ => None,
                    },
                    _ => None,
                }
            };
            match r.as_ref().ok().map(|p| p.iter().map(bound).collect::<Vec<_>>()) {
                Some(b) if b.len() == 2 && b.iter().all(Option::is_some) => range_txt = format!(" range {}..={}", b[0].clone().unwrap(), b[1].clone().unwrap()),
                _ => drop(self.diag("E0070", s, "`#[range(lo, hi)]` は接尾辞のない整数 2 つ (閉区間の両端)", None)),
            }
        }
        if let syn::Fields::Unnamed(u) = &s.fields {
            let one_int = u.unnamed.len() == 1 && g.is_empty() && flags.is_empty();
            if one_int {
                let t = self.ty(&u.unnamed[0].ty);
                if ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize"].contains(&t.as_str()) {
                    return format!("{}type {} = {}{}{}", doc, name, t, range_txt, if self.vis(&s.vis) { " pub" } else { "" });
                }
            }
        }
        if range.is_some() {
            self.diag("E0070", s, "`#[range(lo, hi)]` は整数 1 つのタプル構造体 `struct X(u8);` だけに付けられる", None);
        }
        let mut out = format!("{}type {}{}{}{}\n", doc, name, g, flags, if self.vis(&s.vis) { " pub" } else { "" });
        match &s.fields {
            syn::Fields::Named(n) if !n.named.is_empty() => {
                for f in &n.named {
                    let t = self.ty(&f.ty);
                    out.push_str(&format!("    {}: {}{}\n", f.ident.as_ref().unwrap(), t, if self.vis(&f.vis) { " pub" } else { "" }));
                }
            }
            // 整数 1 つの包み `struct X(u32);` は区別型 (`type app.X = u32 pub`。作るのは `X.new(v)`、取り出しは `.get()`)。
            // 中身の `.0` の使い方まで機械で直すのは未対応なので、案内だけを出す (設計: docs/plan/notes/w-s4c1.md)。
            syn::Fields::Unnamed(u) if u.unnamed.len() == 1 => {
                self.diag("E0070", s, "タプル構造体は書けない", Some("整数 1 つで derive・総称の無い `struct X(u32);` は区別型 `type app.X = u32 pub` に写る。そうでなければ名前つきの欄にする"));
            }
            _ => {
                self.diag("E0070", s, "タプル構造体・単位構造体・欄の無い構造体は書けない", Some("名前つきの欄にする"));
            }
        }
        out.push_str(&format!("end {}", name));
        out
    }

    fn enum_item(&mut self, e: &syn::ItemEnum) -> String {
        let name = self.fqn(&e.ident.to_string());
        let doc = self.doc(&e.attrs, 0, false);
        let flags = self.derives_and_flags(&e.attrs);
        let g = self.generics(&e.generics);
        let mut out = format!("{}enum {}{}{}{}\n", doc, name, g, flags, if self.vis(&e.vis) { " pub" } else { "" });
        for v in &e.variants {
            if v.discriminant.is_some() {
                self.diag("E0070", v, "判別値 `A = 1` は書けない", Some("型を並べた要素にする"));
            }
            match &v.fields {
                syn::Fields::Unit => out.push_str(&format!("    {}\n", v.ident)),
                syn::Fields::Unnamed(u) => {
                    if u.unnamed.len() >= 2 {
                        self.diag("E0070", v, "ペイロードが 2 つ以上の列挙の要素 `A(u32, u32)` は書けない", Some("名前つきの欄 `A { w: u32, h: u32 }` にする (C4)"));
                    }
                    let ts: Vec<String> = u.unnamed.iter().map(|f| self.ty(&f.ty)).collect();
                    out.push_str(&format!("    {}({})\n", v.ident, ts.join(", ")));
                }
                syn::Fields::Named(n) => {
                    // 名前つきの欄の要素 (C4): 構造体と同じ 1 行 1 欄。`}` は要素の行の字下げ。
                    out.push_str(&format!("    {} {{\n", v.ident));
                    for f in &n.named {
                        let t = self.ty(&f.ty);
                        out.push_str(&format!("        {}: {}\n", f.ident.as_ref().unwrap(), t));
                    }
                    out.push_str("    }\n");
                }
            }
        }
        out.push_str(&format!("end {}", name));
        out
    }

    fn trait_item(&mut self, t: &syn::ItemTrait) -> String {
        let name = self.fqn(&t.ident.to_string());
        let doc = self.doc(&t.attrs, 0, false);
        let g = self.generics(&t.generics);
        let req: Vec<String> = t.supertraits.iter().filter_map(|b| self.bound(b)).collect();
        let req = if req.is_empty() { String::new() } else { format!(" requires {}", req.join(", ")) };
        let mut out = format!("{}trait {}{}{}{}\n", doc, name, g, req, if self.vis(&t.vis) { " pub" } else { "" });
        let saved = self.self_ty.replace("Self".to_string());
        for it in &t.items {
            match it {
                syn::TraitItem::Fn(f) => {
                    if f.default.is_some() {
                        self.diag("E0070", f, "トレイトの既定メソッドは書けない", Some("型引数 (`Iterator<T, E, P>`) にする"));
                    }
                    let (head, b) = self.sig(&f.sig, &f.attrs, Some(""), &syn::Generics::default());
                    let (u, p) = self.decl_effects(&b);
                    out.push_str(&format!("    {}{}\n", head.replacen("fn ", "fn ", 1), format!(" uses {} panics {}", u, p)));
                }
                other => {
                    self.outside(other, "関連型・関連定数");
                }
            }
        }
        self.self_ty = saved;
        out.push_str(&format!("end {}", name));
        out
    }

    /// 本体の無い所 (トレイトの宣言) の `uses [..] panics ..`。属性が無ければ `[]`・`never` (設計 3.1)。
    fn decl_effects(&self, b: &Bound) -> (String, String) {
        (format!("[{}]", b.uses.clone().unwrap_or_default().join(", ")), b.panics.clone().unwrap_or("never".into()))
    }

    fn impl_item(&mut self, i: &syn::ItemImpl) -> (Vec<String>, Vec<String>) {
        if i.unsafety.is_some() {
            self.diag("E0070", i, "`unsafe impl` は書けない (Send・Sync は型から求める)", Some("消す"));
        }
        let ty = self.ty(&i.self_ty);
        let tr = i.trait_.as_ref().map(|(neg, p, _)| {
            if neg.is_some() {
                self.outside(p, "否定の impl");
            }
            self.path_type(p)
        });
        let g = self.generics(&i.generics);
        let saved = self.self_ty.replace(ty.clone());
        let mut only = vec![];
        let mut fns = vec![];
        let mut any = false;
        for it in &i.items {
            match it {
                syn::ImplItem::Fn(f) => {
                    let s = self.fn_item_parts(&f.sig, &f.attrs, &f.block, &f.vis, Some(&ty), tr.as_deref(), &i.generics);
                    match &tr {
                        // impl 行は 1 つの impl につき 1 回だけ (繰り返すと E1114 の重複)。2 本目以降のメソッドは `impls` だけで足りる。
                        Some(t) if !any => fns.push(format!("{}impl{} {} for {}\n{}", mark(f), g_prefix(&g), t, ty, s)),
                        Some(_) => fns.push(mark(f) + &s),
                        None => fns.push(mark(f) + &s),
                    }
                    any = true;
                }
                other => {
                    self.outside(other, "関連型・関連定数");
                }
            }
        }
        if !any {
            match &tr {
                Some(t) => only.push(format!("{}impl{} {} for {}", mark(i), g_prefix(&g), t, ty)),
                None => {
                    self.outside(i, "メソッドの無い固有の impl");
                }
            }
        }
        self.self_ty = saved;
        (only, fns)
    }

    fn test_fn(&mut self, f: &syn::ItemFn) -> String {
        // `#[test(f)] fn name()` → `test <f の FQN>.test_<name>` (`name` が `test_` で始まれば足さない。設計 3.1)。
        let id = f.sig.ident.to_string();
        let tgt = f.attrs.iter().find(|a| a.path().is_ident("test") && matches!(a.meta, syn::Meta::List(_)));
        let name = match tgt {
            Some(a) => match a.parse_args::<syn::Path>() {
                Ok(p) => format!("{}.{}", self.path_segments(&p, false), if id.starts_with("test_") { id } else { format!("test_{}", id) }),
                Err(_) => self.diag("E0070", a, "`#[test(対象の fn)]` の形で書く", Some("#[test(f)]")),
            },
            None => self.fqn(&id),
        };
        let doc = self.doc(&f.attrs, 0, false);
        for a in &f.attrs {
            if !(a.path().is_ident("doc") || a.path().is_ident("test")) {
                let n = a.path().get_ident().map(|i| i.to_string()).unwrap_or_default();
                self.diag("E0070", a, &format!("試験 fn の属性 `#[{}]` は写せない (黙って無視せず拒む)", n), None);
            }
        }
        self.scopes.push(vec![]);
        let body = self.block_lines(&f.block.stmts, 1);
        self.scopes.pop();
        format!("{}test {}\n{}end {}", doc, name, body, name)
    }

    fn fn_item(&mut self, f: &syn::ItemFn, owner: Option<&str>, tr: Option<&str>) -> String {
        self.fn_item_parts(&f.sig, &f.attrs, &f.block, &f.vis, owner, tr, &syn::Generics::default())
    }

    #[allow(clippy::too_many_arguments)]
    fn fn_item_parts(&mut self, sig: &syn::Signature, attrs: &[syn::Attribute], block: &syn::Block, vis: &syn::Visibility, owner: Option<&str>, tr: Option<&str>, outer: &syn::Generics) -> String {
        let doc = self.doc(attrs, 0, false);
        let (head, b) = self.sig(sig, attrs, owner, outer);
        // 本体のある fn の上限は横の表へ。`stack`・`depth`・`heap` は header に書く。
        let fqn = self.header_fqn(sig, attrs, owner);
        if b.panics.is_some() || b.uses.is_some() {
            self.bounds.push(Bound { fqn: fqn.clone(), ..b.clone() });
        }
        let mut h = head;
        for a in attrs {
            for (k, kw) in [("stack", "stack"), ("depth", "depth"), ("heap", "heap")] {
                if a.path().is_ident(k) {
                    match a.parse_args::<syn::LitInt>() {
                        Ok(n) => h.push_str(&format!(" {} {}", kw, n.base10_digits())),
                        Err(_) => {
                            self.diag("E0070", a, &format!("`#[{}(N)]` の N は整数", k), None);
                        }
                    }
                }
            }
        }
        if let Some(t) = tr {
            h.push_str(&format!(" impls {}", t));
        }
        if self.vis(vis) {
            h.push_str(" pub");
        }
        // 前後条件 `#[pre(x < n)]` / `#[post(x < result)]` (Rust に対応が無いので属性で運ぶ) はヘッダの継続行にする。
        let mut pre = vec![];
        let mut post = vec![];
        for a in attrs {
            for (k, out) in [("pre", &mut pre), ("post", &mut post)] {
                if a.path().is_ident(k) {
                    let text = a.parse_args::<Expr>().ok().and_then(|e| contract_text(&e));
                    let terms = text
                        .and_then(|t| crate::lexer::lex(&format!("{t}\n")).ok().and_then(|tk| crate::parser::parse_expr_line(tk).ok()))
                        .and_then(|e| crate::contract::terms_of(&e, k == "post").ok());
                    match terms {
                        Some(ts) => out.extend(ts.iter().map(|t| format!("  {k} {}", t.text()))),
                        None => {
                            self.diag("E0070", a, &format!("`#[{k}(..)]` は比較と `&&` だけ (引数・`x.len()`・{}整数の線形式)", if k == "post" { "`result`・" } else { "" }), None);
                        }
                    }
                }
            }
        }
        for l in pre.into_iter().chain(post) {
            h.push('\n');
            h.push_str(&l);
        }
        self.scopes.push(vec![]);
        for (n, t) in self.param_names(sig) {
            self.scopes.last_mut().unwrap().push((n, t));
        }
        let saved_never = std::mem::replace(&mut self.never, b.panics.as_deref() == Some("never"));
        let body = self.block_lines(&block.stmts, 1);
        self.never = saved_never;
        self.scopes.pop();
        format!("{}{}\n{}end {}", doc, h, body, fqn)
    }

    /// `extern "C" { #[uses(..)] #[panics(P)] #[link_name = "lib:sym"] fn x(..) -> T; }` の 1 つの fn →
    /// `extern FQN(..) -> T [uses [..] panics P] [link "lib:sym"]`。効果の欄は `#[uses]`・`#[panics]` のどちらかがあるときだけ書く
    /// (足りない方は `uses []`・`panics never`)。extern は推論しないので横の表には持たない。
    fn extern_fn(&mut self, f: &syn::ForeignItemFn) -> String {
        let doc = self.doc(&f.attrs, 0, false);
        let (head, b) = self.sig(&f.sig, &f.attrs, None, &syn::Generics::default());
        let mut h = format!("extern {}", head.strip_prefix("fn ").unwrap_or(&head));
        if b.uses.is_some() || b.panics.is_some() {
            h.push_str(&format!(" uses [{}] panics {}", b.uses.unwrap_or_default().join(", "), b.panics.unwrap_or_else(|| "never".into())));
        }
        for a in &f.attrs {
            if a.path().is_ident("link_name") {
                match &a.meta {
                    syn::Meta::NameValue(syn::MetaNameValue { value: Expr::Lit(syn::ExprLit { lit: Lit::Str(l), .. }), .. }) => h.push_str(&format!(" link {:?}", l.value())),
                    _ => {
                        self.diag("E0070", a, "`#[link_name = \"lib:sym\"]` の形で書く", None);
                    }
                }
            }
        }
        if self.vis(&f.vis) {
            self.outside(&f.vis, "extern の `pub` (extern に可視性は無い)");
        }
        format!("{}{}", doc, h)
    }

    fn header_fqn(&self, sig: &syn::Signature, attrs: &[syn::Attribute], owner: Option<&str>) -> String {
        // `#[fqn("..")]`: 名前が (持ち主の型).名前 の形でない fn (`std.json.ToJson.bool.to_json` など標準ライブラリの impl) の FQN をそのまま書く。
        if let Some(l) = attrs.iter().find(|a| a.path().is_ident("fqn")).and_then(|a| a.parse_args::<syn::LitStr>().ok()) {
            return l.value();
        }
        match owner {
            Some("") => sig.ident.to_string(), // トレイトの中の宣言は名前だけ
            // 基本型の impl (`impl f32 {}`) の名前は今のモジュールの下に置く (`core.num.f32.total_cmp`)。
            Some(o) if PRIMS.contains(&o) => format!("{}.{}.{}", self.module, o, sig.ident),
            // 持ち主の型の総称引数 (`t.Stack<T>`) は FQN に入れない。
            Some(o) => format!("{}.{}", o.split('<').next().unwrap_or(o), sig.ident),
            None => self.fqn(&sig.ident.to_string()),
        }
    }

    fn param_names(&self, sig: &syn::Signature) -> Vec<(String, Option<String>)> {
        sig.inputs
            .iter()
            .filter_map(|a| match a {
                syn::FnArg::Typed(t) => match &*t.pat {
                    Pat::Ident(i) => Some((i.ident.to_string(), prim_of(&t.ty))),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// `fn FQN[G](params) -> T` (uses・panics・stack・pub の前まで) と、`#[uses]`・`#[panics]` の上限。
    fn sig(&mut self, sig: &syn::Signature, attrs: &[syn::Attribute], owner: Option<&str>, outer: &syn::Generics) -> (String, Bound) {
        for (what, bad) in [("async fn", sig.asyncness.is_some()), ("unsafe fn", sig.unsafety.is_some()), ("戻り値の位置の可変長引数", sig.variadic.is_some())] {
            if bad {
                self.outside(sig, what);
            }
        }
        let mut b = Bound::default();
        for a in attrs {
            if a.path().is_ident("panics") {
                match a.parse_args::<syn::Ident>() {
                    Ok(i) if i == "never" || i == "may" || is_upper_var(&i.to_string()) => b.panics = Some(i.to_string()),
                    _ => {
                        self.diag("E0070", a, "`#[panics(never)]`・`#[panics(may)]`・`#[panics(P)]` のどれかで書く", Some("#[panics(never)]"));
                    }
                }
            } else if a.path().is_ident("uses") {
                let mut u = vec![];
                let r = a.parse_args_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated);
                match r {
                    Ok(ps) => ps.iter().for_each(|p| u.push(p.segments.iter().map(|s| s.ident.to_string()).collect::<Vec<_>>().join("."))),
                    Err(_) => {
                        self.diag("E0070", a, "`#[uses(io::console, alloc)]` の形で書く", None);
                    }
                }
                b.uses = Some(u);
            } else if !["doc", "stack", "depth", "heap", "test", "must_use", "inline", "link_name", "fqn", "pre", "post"].iter().any(|k| a.path().is_ident(k)) {
                let n = a.path().get_ident().map(|i| i.to_string()).unwrap_or_default();
                self.diag("E0070", a, &format!("一覧に無い属性 `#[{}]` (黙って無視せず拒む)", n), None);
            }
        }
        let fqn = self.header_fqn(sig, attrs, owner);
        // impl の総称引数は fn の総称引数の前に足す (`fn t.Stack.len[T: Clone](..)`)。
        let mut all = outer.clone();
        all.params.extend(sig.generics.params.iter().cloned());
        if let Some(w) = &sig.generics.where_clause {
            all.where_clause.get_or_insert(syn::WhereClause { where_token: w.where_token, predicates: Default::default() }).predicates.extend(w.predicates.iter().cloned());
        }
        let g = self.generics(&all);
        let mut ps = vec![];
        for a in &sig.inputs {
            match a {
                syn::FnArg::Receiver(r) => {
                    let st = self.self_ty.clone().unwrap_or_else(|| "Self".into());
                    let t = if r.colon_token.is_some() {
                        // `self: &Self` と書いた形は `Self` のまま写す (持ち主の型の名前にしない)。
                        let saved = self.self_ty.take();
                        let t = self.ty(&r.ty);
                        self.self_ty = saved;
                        t
                    } else if let Some((_, lt)) = &r.reference {
                        let l = lt.as_ref().map(|l| format!("'{} ", l.ident)).unwrap_or_default();
                        format!("&{}{}{}", l, if r.mutability.is_some() { "mut " } else { "" }, st)
                    } else {
                        if r.mutability.is_some() {
                            self.outside(r, "`mut self` (引数の `mut`)");
                        }
                        st
                    };
                    ps.push(format!("self: {}", t));
                }
                syn::FnArg::Typed(t) => {
                    let name = match &*t.pat {
                        Pat::Ident(i) if i.by_ref.is_none() && i.subpat.is_none() => {
                            if i.mutability.is_some() {
                                self.diag("E0073", i, "引数の `mut` は本体の先頭での束縛し直しに写す (推論の段で対応)", Some("本体の先頭で `let mut x = x;` と書く"));
                            }
                            self.reserved(i, &i.ident.to_string());
                            i.ident.to_string()
                        }
                        other => self.outside(other, "引数のパターン"),
                    };
                    ps.push(format!("{}: {}", name, self.ty(&t.ty)));
                }
            }
        }
        let ret = match &sig.output {
            syn::ReturnType::Default => "()".to_string(),
            syn::ReturnType::Type(_, t) => self.ty(t),
        };
        // `const fn` は `-> T const` に写す (どちらも「定数の評価に使える関数」。設計 3.1 の表に行を足した)。
        let c = if sig.constness.is_some() { " const" } else { "" };
        (format!("fn {}{}({}) -> {}{}", fqn, g, ps.join(", "), ret, c), b)
    }

    fn generics(&mut self, g: &syn::Generics) -> String {
        let mut ps = vec![];
        let wh: Vec<&syn::WherePredicate> = g.where_clause.iter().flat_map(|w| w.predicates.iter()).collect();
        for p in &g.params {
            match p {
                syn::GenericParam::Lifetime(l) => ps.push(format!("'{}", l.lifetime.ident)),
                syn::GenericParam::Const(c) => ps.push(format!("const {}: {}", c.ident, self.ty(&c.ty))),
                syn::GenericParam::Type(t) => {
                    let mut bs: Vec<String> = t.bounds.iter().filter_map(|b| self.bound(b)).collect();
                    for w in &wh {
                        if let syn::WherePredicate::Type(pt) = w {
                            if matches!(&pt.bounded_ty, Type::Path(tp) if tp.path.is_ident(&t.ident)) {
                                bs.extend(pt.bounds.iter().filter_map(|b| self.bound(b)));
                            }
                        }
                    }
                    if bs.is_empty() {
                        ps.push(t.ident.to_string());
                    } else {
                        ps.push(format!("{}: {}", t.ident, bs.join(" + ")));
                    }
                }
            }
        }
        if ps.is_empty() {
            String::new()
        } else {
            format!("[{}]", ps.join(", "))
        }
    }

    fn bound(&mut self, b: &syn::TypeParamBound) -> Option<String> {
        match b {
            syn::TypeParamBound::Trait(t) => {
                if t.paren_token.is_some() || !matches!(t.modifier, syn::TraitBoundModifier::None) || t.lifetimes.is_some() {
                    self.outside(t, "境界の `?`・括弧・`for<..>`");
                    return None;
                }
                let one = t.path.get_ident().map(|i| i.to_string());
                match one.as_deref() {
                    Some("uses") | Some("panics") | Some("linear") => one,
                    _ => Some(self.path_type(&t.path)),
                }
            }
            syn::TypeParamBound::Lifetime(l) => Some(format!("'{}", l.ident)),
            other => {
                self.outside(other, "この境界");
                None
            }
        }
    }

    // ---- 型 ----

    fn ty(&mut self, t: &Type) -> String {
        match t {
            Type::Path(p) if p.qself.is_none() => self.path_type(&p.path),
            Type::Reference(r) => {
                let l = r.lifetime.as_ref().map(|l| format!("'{} ", l.ident)).unwrap_or_default();
                let inner = match &*r.elem {
                    Type::Slice(s) => format!("[{}]", self.ty(&s.elem)),
                    other => self.ty(other),
                };
                // `&&` は 1 つの字句なので、参照の参照は `& &T` と離す。
                let gap = if l.is_empty() && r.mutability.is_none() && inner.starts_with('&') { " " } else { "" };
                format!("&{}{}{}{}", l, if r.mutability.is_some() { "mut " } else { "" }, gap, inner)
            }
            Type::Slice(_) => self.outside(t, "素のスライス型 (`&[T]` で書く)"),
            Type::Array(a) => format!("[{}; {}]", self.ty(&a.elem), self.const_expr(&a.len)),
            Type::Tuple(tu) if tu.elems.is_empty() => "()".into(),
            Type::Tuple(tu) => {
                let v: Vec<String> = tu.elems.iter().map(|e| self.ty(e)).collect();
                if v.len() == 1 { format!("({},)", v[0]) } else { format!("({})", v.join(", ")) }
            }
            Type::Never(_) => "!".into(),
            Type::Paren(p) => self.ty(&p.elem),
            Type::Ptr(p) => format!("*{} {}", if p.mutability.is_some() { "mut" } else { "const" }, self.ty(&p.elem)),
            Type::TraitObject(o) => {
                let bs: Vec<String> = o.bounds.iter().filter_map(|b| self.bound(b)).collect();
                format!("dyn {}", bs.join(" + "))
            }
            Type::ImplTrait(_) => self.diag("E0070", t, "`impl Trait` は書けない", Some("型引数にするか `Box<dyn ..>` にする")),
            Type::BareFn(_) => self.diag("E0073", t, "fn ポインタ型は効果 (`uses`・`panics`) を決める必要がある", Some("`fn_t!(fn(..) -> .., uses![..], never)` と書くか、型引数 `F: Fn(..) -> ..` にする")),
            Type::Macro(m) => self.type_macro(m),
            _ => self.outside(t, "この型"),
        }
    }

    /// 型の位置のマクロ: `uses![io::console, alloc]` → `[io.console, alloc]`、`fn_t!(fn(T) -> U, uses![..], never)` → `fn(T) -> U uses [..] panics never` (設計 3.1)。
    fn type_macro(&mut self, m: &syn::TypeMacro) -> String {
        if m.mac.path.is_ident("uses") {
            return match m.mac.parse_body_with(syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated) {
                Ok(ps) => format!("[{}]", ps.iter().map(|p| p.segments.iter().map(|s| s.ident.to_string()).collect::<Vec<_>>().join(".")).collect::<Vec<_>>().join(", ")),
                Err(_) => self.outside(m, "`uses![..]` の引数 (効果の名前を `::` で並べる)"),
            };
        }
        if m.mac.path.is_ident("fn_t") {
            let r = m.mac.parse_body_with(|s: syn::parse::ParseStream| {
                let f: Type = s.parse()?;
                s.parse::<syn::Token![,]>()?;
                let u: Type = s.parse()?;
                s.parse::<syn::Token![,]>()?;
                let p: syn::Ident = s.parse()?;
                Ok((f, u, p))
            });
            return match r {
                Ok((Type::BareFn(f), u, p)) => {
                    let ins: Vec<String> = f.inputs.iter().map(|a| self.ty(&a.ty)).collect();
                    let out = match &f.output {
                        syn::ReturnType::Default => "()".to_string(),
                        syn::ReturnType::Type(_, t) => self.ty(t),
                    };
                    format!("fn({}) -> {} uses {} panics {}", ins.join(", "), out, self.ty(&u), p)
                }
                _ => self.outside(m, "`fn_t!(fn(T) -> U, uses![..], never)` の形"),
            };
        }
        self.outside(m, "型の位置のマクロ (受けるのは `uses!`・`fn_t!`)")
    }

    fn const_expr(&mut self, e: &Expr) -> String {
        match e {
            Expr::Lit(_) | Expr::Path(_) | Expr::Paren(_) => self.expr(e, 0),
            _ => self.outside(e, "配列長は整数・定数の名前だけ"),
        }
    }

    fn generic_args(&mut self, a: &syn::PathArguments) -> String {
        match a {
            syn::PathArguments::None => String::new(),
            syn::PathArguments::AngleBracketed(ab) => {
                let v: Vec<String> = ab
                    .args
                    .iter()
                    .map(|g| match g {
                        syn::GenericArgument::Type(t) => self.ty(t),
                        syn::GenericArgument::Lifetime(l) => format!("'{}", l.ident),
                        syn::GenericArgument::Const(e) => self.const_expr(e),
                        other => self.outside(other, "関連型の指定"),
                    })
                    .collect();
                format!("<{}>", v.join(", "))
            }
            syn::PathArguments::Parenthesized(p) => self.outside(p, "`Fn(A) -> B` の括弧の形 (`Fn<(A,), B, E, P>` で書く)"),
        }
    }

    /// 型・トレイトの道筋。名前の解決: `Self`・この file の宣言・取り込んだ名前・std の表・`crate`/`self`/`super`。
    fn path_type(&mut self, p: &syn::Path) -> String {
        let segs = self.path_segments(p, false);
        segs
    }

    fn path_segments(&mut self, p: &syn::Path, expr: bool) -> String {
        let n = p.segments.len();
        let mut parts: Vec<String> = vec![];
        for (i, s) in p.segments.iter().enumerate() {
            let id = s.ident.to_string();
            if !matches!(s.arguments, syn::PathArguments::None) && i + 1 < n {
                return self.outside(s, "道筋の途中の総称引数 (最後の要素にだけ付ける)");
            }
            parts.push(id);
        }
        if p.leading_colon.is_some() {
            return self.outside(p, "先頭の `::`");
        }
        let args = self.generic_args(&p.segments.last().unwrap().arguments);
        let args = if expr && !args.is_empty() { format!("::{}", args) } else { args };
        let first = parts[0].clone();
        let mut out: Vec<String> = parts.clone();
        match first.as_str() {
            "Self" if self.self_ty.is_some() => {
                out = vec![self.self_ty.clone().unwrap()];
                out.extend(parts[1..].iter().cloned());
            }
            "crate" => out = parts[1..].to_vec(),
            "self" if n > 1 => {
                out = self.module.split('.').map(String::from).collect();
                out.extend(parts[1..].iter().cloned());
            }
            "super" => {
                let mut m: Vec<String> = self.module.split('.').map(String::from).collect();
                m.pop();
                for x in &parts[1..] {
                    m.push(x.clone());
                }
                out = m;
            }
            // 局所 (引数・let) が同名なら、それは局所を指す (fn・const への道筋に書き換えない)。
            f if expr && n == 1 && self.scopes.iter().flatten().any(|(k, _)| k == f) => {}
            f if self.names.contains(f) && !self.imports.contains(f) => {
                out = vec![self.module.clone()];
                out.extend(parts.iter().cloned());
            }
            f if !self.imports.contains(f) && !PRIMS.contains(&f) => {
                if let Some((_, full)) = STD_TYPES.iter().find(|(k, _)| *k == f) {
                    out = vec![full.to_string()];
                    out.extend(parts[1..].iter().cloned());
                }
            }
            _ => {}
        }
        format!("{}{}", out.join("."), args)
    }

    // ---- 文・式 ----

    fn block_lines(&mut self, stmts: &[Stmt], n: usize) -> String {
        let mut out = String::new();
        for (k, s) in stmts.iter().enumerate() {
            out.push_str(&mark(s));
            // `#[with(close = f)] let [mut] x = e;` は、ブロックの残りの文を本体にした `with` に写す (設計 3.1)。
            if let Stmt::Local(l) = s {
                if let Some(a) = l.attrs.iter().find(|a| a.path().is_ident("with")) {
                    out.push_str(&self.with_stmt(l, a, &stmts[k + 1..], n));
                    return out;
                }
            }
            out.push_str(&self.stmt(s, n));
        }
        out
    }

    fn with_stmt(&mut self, l: &syn::Local, a: &syn::Attribute, rest: &[Stmt], n: usize) -> String {
        let i = ind(n);
        let parsed = a.parse_args_with(|s: syn::parse::ParseStream| {
            let id: syn::Ident = s.parse()?;
            s.parse::<syn::Token![=]>()?;
            let e: Expr = s.parse()?;
            Ok((id, e))
        });
        let (Ok((key, close)), Some(init)) = (parsed, &l.init) else {
            return format!("{}{}\n", i, self.diag("E0070", a, "`#[with(close = 式)] let x = e;` の形で書く", Some("#[with(close = core::mem::drop(x))]")));
        };
        let (mutq, name) = match &l.pat {
            Pat::Ident(pi) if pi.by_ref.is_none() && pi.subpat.is_none() => (pi.mutability.is_some(), pi.ident.to_string()),
            other => return format!("{}{}\n", i, self.outside(other, "`#[with]` の let の束縛 (名前だけ)")),
        };
        if key != "close" || init.diverge.is_some() || matches!(l.pat, Pat::Type(_)) {
            return format!("{}{}\n", i, self.diag("E0070", a, "`#[with(close = 式)]` の型注釈つき・`let else` の let は書けない", None));
        }
        let v = self.expr(&init.expr, n);
        self.scopes.push(vec![]);
        self.declare(l, &name, None);
        let c = self.expr(&close, n);
        let body = self.block_lines(rest, n + 1);
        self.scopes.pop();
        format!("{i}with {}{name} = {v} close {c} {{\n{body}{i}}}\n", if mutq { "mut " } else { "" })
    }

    fn declare<T: Spanned>(&mut self, at: &T, name: &str, ty: Option<String>) {
        self.reserved(at, name);
        if self.scopes.iter().flatten().any(|(n, _)| n == name) && !name.starts_with('_') {
            self.diag("E0070", at, &format!("同じ名前 `{}` の `let` の重ね (シャドーイング) は書けない", name), Some("別の名前にする"));
        }
        if let Some(s) = self.scopes.last_mut() {
            s.push((name.to_string(), ty));
        }
    }

    /// 局所の名前が Kasane の予約語 (lexer の KEYWORDS) と衝突するなら拒む。
    fn reserved<T: Spanned>(&mut self, at: &T, name: &str) {
        if crate::lexer::KEYWORDS.contains(&name) {
            self.diag("E0070", at, &format!("名前 `{}` は Kasane の予約語で `.ksn` に書けない", name), Some("別の名前にする"));
        }
    }

    fn pat_names(p: &Pat, out: &mut Vec<String>) {
        match p {
            // 大文字始まりの名前 (`None` など) は束縛でなく単位の列挙子・定数のパターン。
            Pat::Ident(i) if !i.ident.to_string().starts_with(|c: char| c.is_ascii_uppercase()) => out.push(i.ident.to_string()),
            Pat::Tuple(t) => t.elems.iter().for_each(|e| Self::pat_names(e, out)),
            Pat::TupleStruct(t) => t.elems.iter().for_each(|e| Self::pat_names(e, out)),
            Pat::Struct(s) => s.fields.iter().for_each(|f| Self::pat_names(&f.pat, out)),
            Pat::Reference(r) => Self::pat_names(&r.pat, out),
            Pat::Type(t) => Self::pat_names(&t.pat, out),
            _ => {}
        }
    }

    fn stmt(&mut self, s: &Stmt, n: usize) -> String {
        let i = ind(n);
        match s {
            Stmt::Local(l) => {
                let Some(init) = &l.init else {
                    return format!("{}{}\n", i, self.diag("E0070", l, "束縛を後に回す `let x;` は書けない", Some("初期化して書く")));
                };
                if matches!(&l.pat, Pat::Wild(_)) && pure_place(&init.expr) {
                    return format!("{}{}\n", i, self.diag("E0072", l, "`let _ = place` は Rust では何も動かさないが、Kasane の `core.mem.drop` は動かす", Some("何もしないなら消す。捨てるなら `core::mem::drop(x)`")));
                }
                let (pat, ty) = match &l.pat {
                    Pat::Type(pt) => (&*pt.pat, Some(self.ty(&pt.ty))),
                    p => (p, None),
                };
                let prim = if let Pat::Type(pt) = &l.pat { prim_of(&pt.ty) } else { self.expr_prim(&init.expr) };
                if let Some((_, els)) = &init.diverge {
                    // let else → match。初期化式は 1 回だけ評価され、else の腕は発散する。
                    let v = self.expr(&init.expr, n + 1);
                    let e = self.expr(els, n + 1);
                    let mut names = vec![];
                    Self::pat_names(pat, &mut names);
                    for nm in &names {
                        self.declare(l, nm, None);
                    }
                    let p = self.pat(pat);
                    let tup = if names.len() == 1 { names[0].clone() } else { format!("({})", names.join(", ")) };
                    return format!("{i}let {tup} = match {v} {{\n{i}    {p} => {tup}\n{i}    _ => {e}\n{i}}}\n");
                }
                // 初期化式は新しい束縛が入る前の幕で写す (`let area = area(&s);` の右辺は fn)。
                let v = self.expr(&init.expr, n);
                let mut names = vec![];
                Self::pat_names(pat, &mut names);
                for nm in &names {
                    self.declare(l, nm, if names.len() == 1 { prim.clone() } else { None });
                }
                let (mutq, p) = match pat {
                    Pat::Ident(pi) if pi.by_ref.is_none() && pi.subpat.is_none() => {
                        self.let_names.insert(pi.ident.to_string());
                        if pi.mutability.is_some() {
                            self.mut_names.insert(pi.ident.to_string());
                        }
                        (pi.mutability.is_some(), pi.ident.to_string())
                    }
                    other => (false, self.pat(other)),
                };
                let t = ty.map(|t| format!(": {}", t)).unwrap_or_default();
                format!("{i}let {}{p}{t} = {v}\n", if mutq { "mut " } else { "" })
            }
            Stmt::Expr(Expr::MethodCall(m), Some(_)) if m.method == "push" && m.args.len() == 1 => {
                let r = self.expr(&m.receiver, n);
                let a = self.expr(&m.args[0], n);
                let fix = format!("{}.push({})?", r, a);
                format!("{}{}\n", i, self.diag("E0072", m, "`push` は Result を返すが、`;` で捨てている (Rust では `#[must_use]` の警告だけ)", Some(&fix)))
            }
            Stmt::Expr(Expr::Block(b), _) if b.label.is_none() && b.attrs.is_empty() && matches!(b.block.stmts.first(), Some(Stmt::Local(l)) if l.attrs.iter().any(|a| a.path().is_ident("with"))) => {
                // むき出しのブロックの先頭が `#[with]` の let なら、ブロックを消して with の本体にする。
                self.block_lines(&b.block.stmts, n)
            }
            Stmt::Expr(e, _) => format!("{}{}\n", i, self.expr(e, n)),
            Stmt::Item(it) => format!("{}{}\n", i, self.outside(it, "関数の中の項目")),
            Stmt::Macro(m) => {
                let e = Expr::Macro(syn::ExprMacro { attrs: m.attrs.clone(), mac: m.mac.clone() });
                format!("{}{}\n", i, self.expr(&e, n))
            }
        }
    }

    fn block(&mut self, b: &syn::Block, n: usize) -> String {
        self.scopes.push(vec![]);
        let body = self.block_lines(&b.stmts, n + 1);
        self.scopes.pop();
        format!("{{\n{}{}}}", body, ind(n))
    }

    fn expr_prim(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Lit(syn::ExprLit { lit: Lit::Int(i), .. }) if PRIMS.contains(&i.suffix()) => Some(i.suffix().to_string()),
            Expr::Path(p) if p.path.segments.len() == 1 => {
                let n = p.path.segments[0].ident.to_string();
                self.scopes.iter().rev().flatten().rev().find(|(k, _)| *k == n).and_then(|(_, t)| t.clone())
            }
            Expr::Paren(p) => self.expr_prim(&p.expr),
            Expr::Cast(c) => prim_of(&c.ty),
            _ => None,
        }
    }

    fn expr(&mut self, e: &Expr, n: usize) -> String {
        match e {
            Expr::Lit(l) => match &l.lit {
                Lit::Int(_) | Lit::Float(_) | Lit::Bool(_) | Lit::Char(_) | Lit::Byte(_) | Lit::ByteStr(_) => lit_text(&l.lit),
                Lit::Str(_) if !lit_text(&l.lit).starts_with('r') => lit_text(&l.lit),
                _ => self.outside(l, "この種類のリテラル (raw 文字列・C 文字列)"),
            },
            Expr::Path(p) if p.qself.is_none() => {
                let addr = p as *const syn::ExprPath as usize;
                let single = p.path.segments.len() == 1 && p.path.leading_colon.is_none();
                let name = if single { p.path.segments[0].ident.to_string() } else { String::new() };
                let forced = std::mem::take(&mut self.force_star);
                let star = single
                    && (forced && self.caps.last().is_some_and(|(_, set)| set.contains(&name)) && !self.no_star
                        || (self.is_borrowed_cap(&name) && !self.plain_paths.contains(&addr) && (!self.arg_paths.contains(&addr) || self.is_prim_name(&name))));
                self.no_star = false;
                format!("{}{}", if star { "*" } else { "" }, self.path_segments(&p.path, true))
            }
            Expr::Paren(p) => format!("({})", self.expr(&p.expr, n)),
            Expr::Unary(u) => {
                let op = match u.op {
                    syn::UnOp::Neg(_) => "-",
                    syn::UnOp::Not(_) => "!",
                    syn::UnOp::Deref(_) => "*",
                    _ => "",
                };
                format!("{}{}", op, self.operand(&u.expr, n))
            }
            Expr::Reference(r) => format!("&{}{}", if r.mutability.is_some() { "mut " } else { "" }, self.operand(&r.expr, n)),
            Expr::Binary(b) => self.binary(b, n),
            Expr::Assign(a) => format!("{} = {}", self.lhs(&a.left, n), self.expr(&a.right, n)),
            Expr::Call(c) if matches!(&*c.func, Expr::Path(p) if p.path.segments.len() == 2 && p.path.segments[0].ident == "String" && p.path.segments[1].ident == "from") && c.args.len() == 1 => {
                let a = self.expr(&c.args[0], n);
                let fix = format!("std::string::String::from_str({})?", a);
                self.diag("E0072", c, "`String::from` は Rust では確保の失敗で abort だが、Kasane の `String.from_str` は Result を返す", Some(&fix))
            }
            Expr::Call(c) => {
                if let Expr::Path(p) = &*c.func {
                    self.plain_paths.insert(p as *const syn::ExprPath as usize);
                }
                let f = self.expr(&c.func, n);
                let hug = hugs_last_closure(&c.args);
                let d = n + usize::from(!hug && c.args.iter().any(|x| matches!(x, Expr::Closure(_))));
                let a: Vec<String> = c.args.iter().map(|x| self.arg(x, d)).collect();
                format!("{}({})", f, wrap_args(&a, n, hug))
            }
            Expr::MethodCall(m) => self.method_call(m, n),
            Expr::Field(f) => match &f.member {
                syn::Member::Named(id) => format!("{}.{}", self.base(&f.base, n), id),
                syn::Member::Unnamed(_) => self.diag("E0065", f, "タプルの添字 `p.0` は書けない", Some("パターンで取り出す: `let (a, b) = p`")),
            },
            // 添字が範囲型の `i.get()` の形 (固定長配列の Below。上端が長さ未満かは Kasane 側の検査が決める) は通す。
            Expr::Index(i) if self.never && !matches!(&*i.index, Expr::MethodCall(m) if m.method == "get" && m.args.is_empty()) => self.diag("E0072", i, "添字 `v[i]` は範囲外で panic するが、この fn は `#[panics(never)]` (E4003)", Some("`v.get(i)` を `match` する。または `#[panics(may)]` にする")),
            Expr::Index(i) => format!("{}[{}]", self.base(&i.expr, n), self.expr(&i.index, n)),
            Expr::Try(t) => format!("{}?", self.operand(&t.expr, n)),
            Expr::Tuple(t) => {
                if t.elems.is_empty() {
                    return "()".into();
                }
                let v: Vec<String> = t.elems.iter().map(|x| self.expr(x, n)).collect();
                if v.len() == 1 { format!("({},)", v[0]) } else { format!("({})", v.join(", ")) }
            }
            // 要素が複数行に書かれた配列 (`.ksnr` の `[` と `]` が別の行) は、要素 1 つ 1 行の形に写す (正規形は文字列を含む長い行を縮めないので、
            // 1 行の配列と複数行の配列のどちらも不動点になる。字面をそのまま引き継ぐ)。
            Expr::Array(a) if a.elems.len() > 1 && a.bracket_token.span.open().start().line != a.bracket_token.span.close().start().line => {
                let es: Vec<String> = a.elems.iter().map(|x| format!("{}{},\n", ind(n + 1), self.expr(x, n + 1))).collect();
                format!("[\n{}{}]", es.concat(), ind(n))
            }
            Expr::Array(a) => format!("[{}]", a.elems.iter().map(|x| self.expr(x, n)).collect::<Vec<_>>().join(", ")),
            Expr::Repeat(r) => format!("[{}; {}]", self.expr(&r.expr, n), self.const_expr(&r.len)),
            // `let x = with a = e close c { .. }`: 先頭が `#[with]` の let のブロックは with の式。
            Expr::Block(b) if b.label.is_none() && b.attrs.is_empty() && matches!(b.block.stmts.first(), Some(Stmt::Local(l)) if l.attrs.iter().any(|a| a.path().is_ident("with"))) => {
                let Some(Stmt::Local(l)) = b.block.stmts.first() else { unreachable!() };
                let a = l.attrs.iter().find(|a| a.path().is_ident("with")).unwrap();
                self.with_stmt(l, a, &b.block.stmts[1..], n).trim().to_string()
            }
            Expr::Block(b) if b.label.is_none() && b.attrs.is_empty() => self.block(&b.block, n),
            Expr::Unsafe(u) => self.unsafe_block(u, n),
            Expr::If(i) => self.if_expr(i, n),
            Expr::Match(m) => self.match_expr(m, n),
            Expr::Loop(l) if l.label.is_none() => format!("loop {}", self.block(&l.body, n)),
            Expr::While(w) if w.label.is_none() => self.while_expr(w, n),
            Expr::ForLoop(f) if f.label.is_none() => self.for_expr(f, n),
            Expr::Break(b) if b.label.is_none() && b.expr.is_none() => "break".into(),
            Expr::Break(b) => self.diag("E0070", b, "値つきの `break`・ラベルは書けない", Some("`let mut` と `break` にする")),
            Expr::Continue(c) if c.label.is_none() => "continue".into(),
            Expr::Return(r) => match &r.expr {
                Some(x) => format!("return {}", self.expr(x, n)),
                None => "return".into(),
            },
            Expr::Struct(s) => self.struct_lit(s, n),
            Expr::Cast(c) => self.cast(c, n),
            Expr::Macro(m) => self.macro_expr(m, n),
            Expr::Closure(c) => self.closure(c, n),
            Expr::Range(r) => self.diag("E0070", r, "範囲式は `for x in a..b` の位置だけ受ける", None),
            Expr::Await(a) => self.diag("E0070", a, "`.await` は書けない", Some("`std.task.spawn_local`・`join_task`")),
            other => self.outside(other, "この式"),
        }
    }

    /// 単項・演算子の項・受け手・欄の土台の位置の式。`is` を含む写し (`.is_some()`・`matches!`) は括弧で囲む。
    fn operand(&mut self, e: &Expr, n: usize) -> String {
        let s = self.expr(e, n);
        if is_cmp_form(e) { format!("({})", s) } else { s }
    }

    /// `is` の左辺は bor 水準以上でなければならないので、それより弱い式は括弧で囲む。
    fn is_lhs(&mut self, e: &Expr, n: usize) -> String {
        let s = self.expr(e, n);
        let weak = match e {
            Expr::Binary(b) => matches!(b.op, BinOp::And(_) | BinOp::Or(_) | BinOp::Eq(_) | BinOp::Ne(_) | BinOp::Lt(_) | BinOp::Le(_) | BinOp::Gt(_) | BinOp::Ge(_)),
            Expr::Assign(_) | Expr::Range(_) | Expr::Closure(_) | Expr::Cast(_) | Expr::If(_) | Expr::Match(_) | Expr::Return(_) | Expr::Break(_) => true,
            _ => is_cmp_form(e),
        };
        if weak { format!("({})", s) } else { s }
    }

    fn binary(&mut self, b: &syn::ExprBinary, n: usize) -> String {
        let (op, compound) = match b.op {
            BinOp::Add(_) => ("+", false),
            BinOp::Sub(_) => ("-", false),
            BinOp::Mul(_) => ("*", false),
            BinOp::Div(_) => ("/", false),
            BinOp::Rem(_) => ("%", false),
            BinOp::And(_) => ("&&", false),
            BinOp::Or(_) => ("||", false),
            BinOp::BitXor(_) => ("^", false),
            BinOp::BitAnd(_) => ("&", false),
            BinOp::BitOr(_) => ("|", false),
            BinOp::Eq(_) => ("==", false),
            BinOp::Lt(_) => ("<", false),
            BinOp::Le(_) => ("<=", false),
            BinOp::Ne(_) => ("!=", false),
            BinOp::Ge(_) => (">=", false),
            BinOp::Gt(_) => (">", false),
            BinOp::AddAssign(_) => ("+", true),
            BinOp::SubAssign(_) => ("-", true),
            BinOp::MulAssign(_) => ("*", true),
            BinOp::DivAssign(_) => ("/", true),
            BinOp::RemAssign(_) => ("%", true),
            BinOp::BitXorAssign(_) => ("^", true),
            BinOp::BitAndAssign(_) => ("&", true),
            BinOp::BitOrAssign(_) => ("|", true),
            // `<<` `>>` は `core.num.Wrapping<T>` だけの演算子 (型の誤りは検査が E2092 で出す)。複合代入のシフトは持たない。
            BinOp::Shl(_) => ("<<", false),
            BinOp::Shr(_) => (">>", false),
            _ => {
                return self.diag("E0072", b, "`<<=`・`>>=` は Kasane に無い (シフト演算子は `core::num::Wrapping<T>` だけにある)", Some("`x = x << n` と書く"));
            }
        };
        // `is` は比較の水準で非結合なので、`&&`・`||` 以外の演算子の項では括弧で囲む。
        let logic = op == "&&" || op == "||";
        let (l, r) = if logic {
            (self.expr(&b.left, n), self.expr(&b.right, n))
        } else if compound {
            (self.lhs(&b.left, n), self.operand(&b.right, n))
        } else {
            (self.operand(&b.left, n), self.operand(&b.right, n))
        };
        if compound {
            // 左辺を 2 回書くので、評価しなおして結果が変わらない場所 (名前と欄の連鎖) だけ受ける。
            if !pure_place(&b.left) {
                return self.diag("E0072", b, "複合代入の左辺が呼び出し・添字を含む (`x = x + y` に写すと評価が 2 回になる)", Some("左辺を `let` に取ってから `x = x + y` と書く"));
            }
            format!("{} = {} {} {}", l, l, op, r)
        } else {
            format!("{} {} {}", l, op, r)
        }
    }

    fn method_call(&mut self, m: &syn::ExprMethodCall, n: usize) -> String {
        let name = m.method.to_string();
        // 設計 4.2: Rust では確保の失敗は abort・失敗しない呼び出しが、Kasane では Result を返す。
        if name == "to_string" && m.args.is_empty() {
            let r = self.expr(&m.receiver, n);
            let fix = format!("std::string::String::from_str({})?", r);
            return self.diag("E0072", m, "`to_string()` は Rust では確保の失敗で abort だが、Kasane の `String.from_str` は Result を返す", Some(&fix));
        }
        if self.never && matches!(name.as_str(), "unwrap" | "expect") {
            return self.diag("E0072", m, &format!("`{}()` は panic しうるが、この fn は `#[panics(never)]` (E4003)", name), Some("`?` か `match` で取り出す。または `#[panics(may)]` にする"));
        }
        // `.is_some()` → `is Some(_)` (E2055)。
        if m.args.is_empty() && m.turbofish.is_none() {
            let pat = match name.as_str() {
                "is_some" => Some("Some(_)"),
                "is_none" => Some("None"),
                "is_ok" => Some("Ok(_)"),
                "is_err" => Some("Err(_)"),
                _ => None,
            };
            // 受け手が単純な名前のときだけ `is` に写す (検査器の E2055 の直しと同じ範囲。呼び出しの結果などは `.is_none()` のまま既存の `.ksn` にある)。
            if let Some(p) = pat.filter(|_| matches!(&*m.receiver, Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1)) {
                return format!("{} is {}", self.is_lhs(&m.receiver, n), p);
            }
        }
        let r = self.base(&m.receiver, n);
        let tf = match &m.turbofish {
            Some(t) => {
                let a = self.generic_args(&syn::PathArguments::AngleBracketed(syn::AngleBracketedGenericArguments {
                    colon2_token: None,
                    lt_token: t.lt_token,
                    args: t.args.clone(),
                    gt_token: t.gt_token,
                }));
                format!("::{}", a)
            }
            None => String::new(),
        };
        let hug = hugs_last_closure(&m.args);
        let d = n + usize::from(!hug && m.args.iter().any(|x| matches!(x, Expr::Closure(_))));
        let a: Vec<String> = m.args.iter().map(|x| self.arg(x, d)).collect();
        format!("{}.{}{}({})", r, name, tf, wrap_args(&a, n, hug))
    }

    fn cast(&mut self, c: &syn::ExprCast, n: usize) -> String {
        let to = match prim_of(&c.ty) {
            Some(t) => t,
            None => return self.outside(c, "`as` の先が基本型でない"),
        };
        let v = self.expr(&c.expr, n);
        let Some(from) = self.expr_prim(&c.expr) else {
            return self.diag("E0073", c, "`as` の元の型が字面から決まらない (型検査の後の段で `T.from_S(x)` か `T.try_from_S(x)?` を選ぶ)", Some("元の式に型を付ける (`let x: u32 = ..`・接尾辞)"));
        };
        if from == to {
            return v;
        }
        if lossless(&from, &to) {
            return format!("{}.from_{}({})", to, from, v);
        }
        let fix = format!("{}.try_from_{}({})?", to, from, v);
        self.diag("E0072", c, &format!("`{} as {}` は切り詰め・飽和・符号の変換になりうる (Kasane の `try_from_*` は Result を返す)", from, to), Some(&fix))
    }

    fn macro_expr(&mut self, m: &syn::ExprMacro, n: usize) -> String {
        let name = m.mac.path.get_ident().map(|i| i.to_string()).unwrap_or_default();
        let args = || m.mac.parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated);
        match name.as_str() {
            "assert_eq" | "assert" | "panic" | "todo" | "unreachable" => {
                let Ok(a) = args() else { return self.outside(m, "このマクロの引数") };
                let v: Vec<&Expr> = a.iter().collect();
                match (name.as_str(), v.len()) {
                    ("assert_eq", 2) => format!("core.check.eq({}, {})", self.expr(v[0], n), self.expr(v[1], n)),
                    ("assert", 1) => format!("core.check.is_true({})", self.expr(v[0], n)),
                    ("panic", 1) if matches!(v[0], Expr::Lit(syn::ExprLit { lit: Lit::Str(_), .. })) => format!("core.panic.panic({})", self.expr(v[0], n)),
                    ("todo", 0) => "core.panic.panic(\"todo\")".into(),
                    ("unreachable", 0) => "core.panic.panic(\"unreachable\")".into(),
                    _ => self.outside(m, "このマクロの引数の形 (`panic!` は固定の文字列だけ)"),
                }
            }
            "matches" => {
                let parsed = m.mac.parse_body_with(|s: syn::parse::ParseStream| {
                    let e: Expr = s.parse()?;
                    s.parse::<syn::Token![,]>()?;
                    let p = syn::Pat::parse_multi_with_leading_vert(s)?;
                    Ok((e, p))
                });
                match parsed {
                    Ok((e, p)) => {
                        if matches!(p, Pat::Or(_)) {
                            return self.outside(m, "`matches!` の or パターン");
                        }
                        format!("{} is {}", self.is_lhs(&e, n), self.pat(&p))
                    }
                    Err(_) => self.outside(m, "`matches!` の引数"),
                }
            }
            "println" | "print" | "eprintln" | "format" | "vec" | "write" | "writeln" => self.diag(
                "E0072",
                m,
                &format!("`{}!` は失敗の扱いが Rust と違う (Kasane の関数は Result を返す)", name),
                Some(match name.as_str() {
                    "println" => "std::io::print_line(..)?",
                    "vec" => "std::vec::Vec::new() と push(..)?",
                    _ => "Kasane の関数 (`std::io::print_line` など)",
                }),
            ),
            _ => self.outside(m, &format!("マクロ `{}!` (受けるのは assert_eq・assert・panic・todo・unreachable・matches)", name)),
        }
    }

    fn cond(&mut self, e: &Expr, n: usize) -> String {
        // 先頭式では struct リテラルを括弧で囲む (`expr_nostruct`)。
        let s = self.expr(e, n);
        if contains_struct_lit(e) { format!("({})", s) } else { s }
    }

    /// `unsafe { safety!("分類", "理由"); .. }` → `unsafe "分類" "理由" { .. }` (設計 3.1)。`safety!` は先頭の文にちょうど 1 つ、引数は文字列リテラル 2 つだけ。
    fn unsafe_block(&mut self, u: &syn::ExprUnsafe, n: usize) -> String {
        let first = match u.block.stmts.first() {
            Some(Stmt::Macro(m)) if m.mac.path.is_ident("safety") => Some(m.mac.clone()),
            Some(Stmt::Expr(Expr::Macro(m), _)) if m.mac.path.is_ident("safety") => Some(m.mac.clone()),
            _ => None,
        };
        let Some(mac) = first else {
            return self.diag("E0070", u, "`unsafe` ブロックの先頭の文は `safety!(\"分類\", \"理由\");` でなければならない", Some("unsafe { safety!(\"分類\", \"理由\"); .. }"));
        };
        let args = mac.parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated);
        let lits: Option<Vec<String>> = args.ok().and_then(|a| {
            let v: Vec<String> = a.iter().filter_map(|e| if let Expr::Lit(syn::ExprLit { lit: Lit::Str(_), .. }) = e { Some(lit_text(match e { Expr::Lit(l) => &l.lit, _ => unreachable!() })) } else { None }).collect();
            (v.len() == 2 && a.len() == 2).then_some(v)
        });
        let Some(l) = lits else {
            return self.diag("E0070", u, "`safety!` の引数は文字列リテラル 2 つだけ", Some("safety!(\"分類\", \"理由\")"));
        };
        if u.block.stmts[1..].iter().any(|st| matches!(st, Stmt::Macro(m) if m.mac.path.is_ident("safety"))) {
            return self.diag("E0070", u, "`safety!` は unsafe ブロックごとにちょうど 1 つ", None);
        }
        self.scopes.push(vec![]);
        let body = self.block_lines(&u.block.stmts[1..], n + 1);
        self.scopes.pop();
        format!("unsafe {} {} {{\n{}{}}}", l[0], l[1], body, ind(n))
    }

    /// 型注釈つきの閉包を写す。外の束縛を使うなら capture を組み立てる (設計 6.2 の 3): `move` なら全部 `move x`、そうでなければ借りて取り込み
    /// (本体で変更する名前は `&mut x`、他は `&x`。本体の値の位置の使用には `*` を足す)。並びは名前順。
    fn closure(&mut self, c: &syn::ExprClosure, n: usize) -> String {
        if c.asyncness.is_some() || c.constness.is_some() || c.movability.is_some() {
            return self.diag("E0073", c, "`async`・`static` の閉包は書けない", None);
        }
        let mut ps = vec![];
        let mut pnames = vec![];
        for p in &c.inputs {
            match p {
                Pat::Type(pt) => match &*pt.pat {
                    Pat::Ident(i) if i.by_ref.is_none() && i.mutability.is_none() && i.subpat.is_none() => {
                        pnames.push(i.ident.to_string());
                        ps.push(format!("{}: {}", i.ident, self.ty(&pt.ty)));
                    }
                    other => return self.outside(other, "閉包の引数のパターン"),
                },
                other => return self.diag("E0073", other, "閉包の引数の型は型検査で求める (推論の段)。この段では `|x: T|` と書く", Some("`|x: T| -> R { .. }`")),
            }
        }
        let ret = match &c.output {
            syn::ReturnType::Type(_, t) => self.ty(t),
            syn::ReturnType::Default => return self.diag("E0073", c, "閉包の戻り値の型は型検査で求める (推論の段)。この段では `-> R` を書く", Some("`|x: T| -> R { .. }`")),
        };
        // 外の束縛を使うか (欄・メソッドの名前は除く)。
        let mut used = vec![];
        let body_ts = syn::__private::ToTokens::to_token_stream(&*c.body);
        idents_of(body_ts.clone(), &mut used, false);
        let mut outer: Vec<String> = used.into_iter().filter(|u| !pnames.contains(u) && self.scopes.iter().flatten().any(|(k, _)| k == u)).collect();
        outer.sort();
        outer.dedup();
        let moves = c.capture.is_some();
        let outer_set: HashSet<String> = outer.iter().cloned().collect();
        let mut muts = HashSet::new();
        if !moves {
            mutated_names(body_ts, &outer_set, &self.mut_methods, &mut muts);
        }
        let cap: Vec<String> = outer
            .iter()
            .map(|o| if moves { format!("move {}", o) } else if muts.contains(o) { format!("&mut {}", o) } else { format!("&{}", o) })
            .collect();
        let tail = match &*c.body {
            Expr::Block(b) => match b.block.stmts.last() {
                Some(Stmt::Expr(e, None)) => Some(e),
                _ => None,
            },
            e => Some(e),
        };
        if let Some(Expr::Path(p)) = tail {
            // 基本型と分かっている外の名前を借りて返すなら `*` を足す (`|| n` → `capture [&n] { *n }`)。それ以外は名前そのまま。
            let prim_cap = !moves && p.path.get_ident().is_some_and(|i| outer.contains(&i.to_string()) && !self.mut_names.contains(&i.to_string()) && self.let_names.contains(&i.to_string()) && self.is_prim_name(&i.to_string()));
            if !prim_cap {
                self.plain_paths.insert(p as *const syn::ExprPath as usize);
            }
        }
        let depth = self.scopes.len();
        self.scopes.push(vec![]);
        if !moves && !outer.is_empty() {
            self.caps.push((depth, outer_set));
        }
        for nm in &pnames {
            self.declare(c, nm, None);
        }
        let body = match &*c.body {
            Expr::Block(b) if b.label.is_none() => self.block(&b.block, n),
            e => format!("{{\n{}{}\n{}}}", ind(n + 1), self.expr(e, n + 1), ind(n)),
        };
        if !moves && !outer.is_empty() {
            self.caps.pop();
        }
        self.scopes.pop();
        format!("fn({}) -> {} capture [{}] {}", ps.join(", "), ret, cap.join(", "), body)
    }

    /// 借りて取り込んだ名前の値の位置の使用か (本体の幕で同名を束縛し直していない)。
    fn is_borrowed_cap(&self, name: &str) -> bool {
        if self.no_star {
            return false;
        }
        match self.caps.last() {
            Some((depth, set)) => set.contains(name) && !self.scopes[*depth..].iter().flatten().any(|(k, _)| k == name),
            None => false,
        }
    }

    /// 名前の型が基本型と分かっている (接尾辞つきのリテラル・型注釈からの初期化。`scopes` の型)。
    fn is_prim_name(&self, name: &str) -> bool {
        self.scopes.iter().rev().flatten().rev().find(|(k, _)| k == name).is_some_and(|(_, t)| t.is_some())
    }

    /// 代入の左辺: 名前なら借りて取り込んだものに必ず `*` を足す。
    fn lhs(&mut self, e: &Expr, n: usize) -> String {
        self.force_star = matches!(e, Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1);
        let s = self.operand(e, n);
        self.force_star = false;
        s
    }

    /// 呼び出しの引数の式を写す。名前そのものの引数は arg_paths に入れる。
    fn arg(&mut self, e: &Expr, n: usize) -> String {
        if let Expr::Path(p) = e {
            self.arg_paths.insert(p as *const syn::ExprPath as usize);
        }
        self.expr(e, n)
    }

    /// 受け手・欄・添字の土台: 名前だけなら `*` を足さない。
    fn base(&mut self, e: &Expr, n: usize) -> String {
        let plain = matches!(e, Expr::Path(p) if p.qself.is_none() && p.path.segments.len() == 1);
        self.no_star = plain;
        let s = self.operand(e, n);
        self.no_star = false;
        s
    }

    fn if_expr(&mut self, i: &syn::ExprIf, n: usize) -> String {
        self.scopes.push(vec![]);
        let head = match &*i.cond {
            Expr::Let(l) => {
                let mut names = vec![];
                Self::pat_names(&l.pat, &mut names);
                let v = self.cond(&l.expr, n);
                let p = self.pat(&l.pat);
                for nm in &names {
                    self.declare(l, nm, None);
                }
                format!("if let {} = {}", p, v)
            }
            c => format!("if {}", self.cond(c, n)),
        };
        let then = self.block(&i.then_branch, n);
        self.scopes.pop();
        let els = match &i.else_branch {
            None => String::new(),
            Some((_, e)) => match &**e {
                Expr::If(ei) => format!(" else {}", self.if_expr(ei, n)),
                Expr::Block(b) => format!(" else {}", self.block(&b.block, n)),
                other => format!(" else {}", self.outside(other, "else の中身")),
            },
        };
        format!("{} {}{}", head, then, els)
    }

    fn match_expr(&mut self, m: &syn::ExprMatch, n: usize) -> String {
        let scrut = self.cond(&m.expr, n);
        let mut out = format!("match {} {{\n", scrut);
        for arm in &m.arms {
            if let Some((_, g)) = &arm.guard {
                self.diag("E0070", g, "match のガード `if` は書けない", Some("腕の中の `if`・`is`"));
            }
            self.scopes.push(vec![]);
            let mut names = vec![];
            Self::pat_names(&arm.pat, &mut names);
            for nm in &names {
                self.declare(&arm.pat, nm, None);
            }
            let body = match &*arm.body {
                Expr::Block(b) if b.label.is_none() => self.block(&b.block, n + 1),
                e => self.expr(e, n + 1),
            };
            self.scopes.pop();
            let pats: Vec<&Pat> = match &arm.pat {
                Pat::Or(o) => o.cases.iter().collect(),
                p => vec![p],
            };
            for p in pats {
                out.push_str(&format!("{}{}{} => {}\n", mark(arm), ind(n + 1), self.pat(p), body));
            }
        }
        out.push_str(&format!("{}}}", ind(n)));
        out
    }

    fn while_expr(&mut self, w: &syn::ExprWhile, n: usize) -> String {
        match &*w.cond {
            Expr::Let(l) => {
                // while let P = e { body } → loop { match e { P => { body } _ => break } }
                let v = self.cond(&l.expr, n + 1);
                self.scopes.push(vec![]);
                let mut names = vec![];
                Self::pat_names(&l.pat, &mut names);
                for nm in &names {
                    self.declare(l, nm, None);
                }
                let p = self.pat(&l.pat);
                let body = self.block(&w.body, n + 2);
                self.scopes.pop();
                let (i1, i2) = (ind(n + 1), ind(n + 2));
                let _ = i2;
                format!("loop {{\n{i1}match {v} {{\n{i2}{p} => {body}\n{i2}_ => break\n{i1}}}\n{}}}", ind(n), i1 = i1, i2 = ind(n + 2))
            }
            c => format!("while {} {}", self.cond(c, n), self.block(&w.body, n)),
        }
    }

    fn for_expr(&mut self, f: &syn::ExprForLoop, n: usize) -> String {
        let it = match &*f.expr {
            Expr::Range(r) => match (&r.start, &r.end, &r.limits) {
                (Some(a), Some(b), syn::RangeLimits::HalfOpen(_)) => format!("core.iter.range({}, {})", self.expr(a, n), self.expr(b, n)),
                _ => self.diag("E0070", r, "`for` の範囲は `a..b` だけ受ける", None),
            },
            Expr::Reference(r) => format!("{}.{}()", self.expr(&r.expr, n), if r.mutability.is_some() { "iter_mut" } else { "iter" }),
            other => self.cond(other, n),
        };
        self.scopes.push(vec![]);
        let mut names = vec![];
        Self::pat_names(&f.pat, &mut names);
        for nm in &names {
            self.declare(&f.pat, nm, None);
        }
        let p = self.pat(&f.pat);
        let body = self.block(&f.body, n);
        self.scopes.pop();
        format!("for {} in {} {}", p, it, body)
    }

    fn struct_lit(&mut self, s: &syn::ExprStruct, n: usize) -> String {
        if s.rest.is_some() || s.qself.is_some() {
            return self.outside(s, "構造体リテラルの `..base`");
        }
        let name = self.path_segments(&s.path, false);
        let mut out = format!("{} {{\n", name);
        for f in &s.fields {
            let syn::Member::Named(id) = &f.member else { return self.outside(f, "タプル構造体のリテラル") };
            let v = self.expr(&f.expr, n + 1);
            out.push_str(&format!("{}{}: {}\n", ind(n + 1), id, v));
        }
        out.push_str(&format!("{}}}", ind(n)));
        out
    }

    // ---- パターン ----

    fn pat(&mut self, p: &Pat) -> String {
        match p {
            Pat::Wild(_) => "_".into(),
            Pat::Lit(l) => match &l.lit {
                Lit::Str(_) | Lit::Int(_) | Lit::Float(_) | Lit::Bool(_) | Lit::Char(_) | Lit::Byte(_) => lit_text(&l.lit),
                _ => self.outside(l, "このリテラルのパターン"),
            },
            Pat::Ident(i) => {
                if i.by_ref.is_some() || i.subpat.is_some() {
                    return self.diag("E0070", i, "`ref`・`@` のパターンは書けない", Some("腕の中の `if`・`is`"));
                }
                if i.mutability.is_some() {
                    return self.diag("E0073", i, "パターンの中の `mut` は別名の `let mut` に写す (型が Copy か元の値を使わないことの確認が要る)", Some("`let mut` を腕の中で書く"));
                }
                let id = i.ident.to_string();
                // 大文字始まりの単独名 (`None`・この file の定数) は列挙子・定数。
                if id.chars().next().map_or(false, |c| c.is_uppercase()) && self.names.contains(&id) { self.fqn(&id) } else { id }
            }
            Pat::Path(pp) => self.path_segments(&pp.path, false),
            Pat::TupleStruct(t) => {
                let v: Vec<String> = t.elems.iter().map(|e| self.pat(e)).collect();
                format!("{}({})", self.path_segments(&t.path, false), v.join(", "))
            }
            Pat::Tuple(t) => format!("({}{})", t.elems.iter().map(|e| self.pat(e)).collect::<Vec<_>>().join(", "), if t.elems.len() == 1 { "," } else { "" }),
            Pat::Reference(r) => format!("&{}", self.pat(&r.pat)),
            Pat::Paren(pp) => self.pat(&pp.pat),
            Pat::Struct(s) => {
                if s.rest.is_some() {
                    return self.diag("E0070", s, "構造体パターンの `..` は書けない", Some("すべての欄を書く"));
                }
                let name = self.path_segments(&s.path, false);
                // 1 行で書く。複数行への展開と字下げは `ksn fmt` が決める。
                let mut fs = vec![];
                for f in &s.fields {
                    let syn::Member::Named(id) = &f.member else { return self.outside(f, "タプルの欄のパターン") };
                    fs.push(format!("{}: {}", id, self.pat(&f.pat)));
                }
                format!("{} {{ {} }}", name, fs.join(", "))
            }
            Pat::Or(_) => self.outside(p, "入れ子の or パターン (腕の最上位だけ受ける)"),
            // 閉区間 `lo..=hi` (整数リテラルどうし。段 6 の範囲のパターン)。半開区間・端の無い範囲は書けない。
            Pat::Range(r) => {
                let end = |e: &Option<Box<syn::Expr>>| -> Option<String> {
                    match e.as_deref()? {
                        syn::Expr::Lit(syn::ExprLit { lit: l @ Lit::Int(_), .. }) => Some(lit_text(l)),
                        syn::Expr::Unary(syn::ExprUnary { op: syn::UnOp::Neg(_), expr, .. }) => match &**expr {
                            syn::Expr::Lit(syn::ExprLit { lit: l @ Lit::Int(_), .. }) => Some(format!("-{}", lit_text(l))),
                            _ => None,
                        },
                        _ => None,
                    }
                };
                match (end(&r.start), end(&r.end), matches!(r.limits, syn::RangeLimits::Closed(_))) {
                    (Some(a), Some(b), true) => format!("{}..={}", a, b),
                    _ => self.diag("E0070", p, "範囲のパターンは整数リテラルどうしの閉区間 `lo..=hi` だけ", Some("半開区間 `lo..hi` は `lo..=hi - 1` に、端の無い範囲は端を書く")),
                }
            }
            Pat::Slice(_) | Pat::Rest(_) => self.diag("E0070", p, "範囲・スライス・`..` のパターンは書けない", Some("腕の中の `if`・`is`")),
            other => self.outside(other, "このパターン"),
        }
    }
}

/// リテラルの元の字面 (接尾辞・`_` 区切り・エスケープをそのまま)。
/// 閉包が唯一の引数なら、閉包の頭を呼び出しの行に置く (`f(fn(x) -> T capture [] {`)。他の引数もあれば 1 引数 1 行 (args_wrap)。
/// 2026-12-08 の利用者の決定 (正規形は `fmt.rs` の `call_closures`) と同じ規則。頭を足した行が 100 文字を超える唯一の引数は、
/// 後ろの `ksn fmt` が 1 つずつ改行の形に戻す。
fn hugs_last_closure(args: &syn::punctuated::Punctuated<Expr, syn::Token![,]>) -> bool {
    args.len() == 1 && matches!(args[0], Expr::Closure(_))
}

/// 引数に複数行の閉包を含む呼び出しは、`hug` でなければ 1 引数 1 行の折り返しの形 (正規形の args_wrap) で書く。
fn wrap_args(a: &[String], n: usize, hug: bool) -> String {
    if !hug && a.iter().any(|x| x.starts_with("fn(") && x.contains('\n')) {
        let i = ind(n + 1);
        format!("\n{}\n{}", a.iter().map(|x| format!("{}{},", i, x)).collect::<Vec<_>>().join("\n"), ind(n))
    } else {
        a.join(", ")
    }
}

fn idents_of(ts: proc_macro2::TokenStream, out: &mut Vec<String>, mut after_dot: bool) {
    for t in ts {
        match t {
            proc_macro2::TokenTree::Group(g) => idents_of(g.stream(), out, false),
            proc_macro2::TokenTree::Ident(i) => {
                if !after_dot {
                    out.push(i.to_string());
                }
                after_dot = false;
            }
            proc_macro2::TokenTree::Punct(p) => after_dot = p.as_char() == '.',
            _ => after_dot = false,
        }
    }
}

fn lit_text(l: &Lit) -> String {
    match l {
        Lit::Str(x) => x.token().to_string(),
        Lit::ByteStr(x) => x.token().to_string(),
        Lit::Byte(x) => x.token().to_string(),
        Lit::Char(x) => x.token().to_string(),
        Lit::Int(x) => x.token().to_string(),
        Lit::Float(x) => x.token().to_string(),
        Lit::Bool(x) => x.value.to_string(),
        _ => "<lit>".to_string(),
    }
}

fn g_prefix(g: &str) -> String {
    g.to_string()
}

fn is_upper_var(s: &str) -> bool {
    s.chars().next().map_or(false, |c| c.is_ascii_uppercase())
}

fn prim_of(t: &Type) -> Option<String> {
    match t {
        Type::Path(p) if p.qself.is_none() && p.path.segments.len() == 1 => {
            let n = p.path.segments[0].ident.to_string();
            PRIMS.contains(&n.as_str()).then_some(n)
        }
        _ => None,
    }
}

/// 属性が `#[cfg(test)]` ちょうどか。
fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| a.path().is_ident("cfg") && a.parse_args::<syn::Ident>().map_or(false, |i| i == "test"))
}

fn is_cmp_form(e: &Expr) -> bool {
    match e {
        Expr::MethodCall(m) => m.args.is_empty() && m.turbofish.is_none() && matches!(m.method.to_string().as_str(), "is_some" | "is_none" | "is_ok" | "is_err"),
        Expr::Macro(m) => m.mac.path.is_ident("matches"),
        _ => false,
    }
}

fn pure_place(e: &Expr) -> bool {
    match e {
        Expr::Path(_) => true,
        Expr::Field(f) => pure_place(&f.base),
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => pure_place(&u.expr),
        Expr::Paren(p) => pure_place(&p.expr),
        _ => false,
    }
}

fn contains_struct_lit(e: &Expr) -> bool {
    match e {
        Expr::Struct(_) => true,
        Expr::Binary(b) => contains_struct_lit(&b.left) || contains_struct_lit(&b.right),
        Expr::Unary(u) => contains_struct_lit(&u.expr),
        Expr::Field(f) => contains_struct_lit(&f.base),
        Expr::MethodCall(m) => contains_struct_lit(&m.receiver) || m.args.iter().any(contains_struct_lit),
        Expr::Call(c) => contains_struct_lit(&c.func) || c.args.iter().any(contains_struct_lit),
        _ => false,
    }
}

/// `to.from_<from>` が情報を失わず在る組 (usize・isize は 8・16・32 ビットの元だけ。幅が環境で変わる側へは広げない)。
fn lossless(from: &str, to: &str) -> bool {
    let bits = |t: &str| -> Option<(u32, bool)> {
        Some(match t {
            "i8" => (8, true),
            "i16" => (16, true),
            "i32" => (32, true),
            "i64" => (64, true),
            "i128" => (128, true),
            "u8" => (8, false),
            "u16" => (16, false),
            "u32" => (32, false),
            "u64" => (64, false),
            "u128" => (128, false),
            _ => return None,
        })
    };
    match (bits(from), bits(to)) {
        (Some((fb, fs)), Some((tb, ts))) => (fs == ts && tb > fb) || (!fs && ts && tb > fb),
        (Some((fb, fs)), None) => (to == "usize" && !fs && fb <= 32) || (to == "isize" && fb <= 16 || to == "isize" && fs && fb <= 32),
        _ => false,
    }
}

#[cfg(test)]
mod tests;

/// 契約の属性の式 (Rust の式) を ksn の式の文面にする。書ける形は比較・`&&`・`+`・`-`・引数・`x.len()`・接尾辞のない整数だけ。
fn contract_text(e: &Expr) -> Option<String> {
    match e {
        Expr::Binary(b) => {
            let op = match b.op {
                BinOp::Add(_) => "+",
                BinOp::Sub(_) => "-",
                BinOp::Lt(_) => "<",
                BinOp::Le(_) => "<=",
                BinOp::Gt(_) => ">",
                BinOp::Ge(_) => ">=",
                BinOp::Eq(_) => "==",
                BinOp::Ne(_) => "!=",
                BinOp::And(_) => "&&",
                _ => return None,
            };
            Some(format!("{} {} {}", contract_text(&b.left)?, op, contract_text(&b.right)?))
        }
        Expr::Path(p) => p.path.get_ident().map(|i| i.to_string()),
        Expr::Lit(syn::ExprLit { lit: Lit::Int(i), .. }) if i.suffix().is_empty() => Some(i.base10_digits().to_string()),
        Expr::Unary(syn::ExprUnary { op: syn::UnOp::Neg(_), expr, .. }) => Some(format!("-{}", contract_text(expr)?)),
        Expr::MethodCall(m) if m.method == "len" && m.args.is_empty() => Some(format!("{}.len()", contract_text(&m.receiver)?)),
        _ => None,
    }
}
