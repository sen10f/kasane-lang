//! 参照は二級の値 (仕様 4.1、`設計_二級の参照.md`、E3060)。
//!
//! 参照を運ぶ型を、型の欄・容れ物・チャネルに入れる形を、型の宣言と型の使用の位置から拒む。借用の流れ
//! (`borrowck.rs`) は見ず、字句 (`lexer`) と推論済みの型 (`types::Ty`) だけを読む。
//! - 型の宣言 (`type` / `enum`): ヘッダのライフタイム引数、欄・ペイロードの参照を運ぶ型。
//! - 容れ物・総称の型の型引数: ヘッダ・`let` の注釈・式中の型引数のどこに書いても (山括弧の対応を見る)。
//! - 参照を取り込んだクロージャ (`capture [&x]`) を、欄・容れ物・チャネル・`spawn` に渡す形。
//! - 推論で決まった `let` の型 (`let v = Vec::new(); v.push(&x)`)。
//! 領域 (ライフタイム) の流れは見ない。`&'static T` は借用ではないので許す。決まらない所は拒む側 (保守側)。

use std::collections::{HashMap, HashSet};

use crate::lexer::{lex, Tok};
use crate::parser::V;
use crate::program::Program;
use crate::types::Ty;

/// 読み込んだファイルの文面 (ファイル名 → 文面)。`ksn rename` の試走・LSP のように、ディスクと違う文面を検査することがあるので、
/// `program::load_file` が最後に読んだ文面をここに覚える (ディスクは使わない)。
static SOURCES: std::sync::Mutex<Option<HashMap<String, std::sync::Arc<String>>>> = std::sync::Mutex::new(None);

pub fn remember(path: &str, src: &str) {
    if path.ends_with(".sig") {
        return;
    }
    if let Ok(mut g) = SOURCES.lock() {
        g.get_or_insert_with(HashMap::new).insert(path.to_string(), std::sync::Arc::new(src.to_string()));
    }
}

fn source_of(path: &str) -> Option<std::sync::Arc<String>> {
    if let Ok(g) = SOURCES.lock() {
        if let Some(s) = g.as_ref().and_then(|m| m.get(path)) {
            return Some(s.clone());
        }
    }
    std::fs::read_to_string(path).ok().map(std::sync::Arc::new)
}

/// 診断 1 件 (定義の添字、行と列を符号化した位置、メッセージ)。
pub struct Hit {
    pub di: usize,
    pub pos: usize,
    pub msg: String,
}

/// 標準の容れ物・共有・送受信の型 (型名の末尾)。型引数に参照を運ぶ型を入れられない。
const CONTAINERS: &[&str] = &[
    "Vec", "HashMap", "BtreeMap", "HashSet", "VecDeque", "MapEntry", "Box", "Buf", "Rc", "Arc", "Mutex", "RwLock", "Sender", "Receiver",
    "SendError", "JoinHandle", "Task", "Cell", "RefCell", "Arena", "Handle",
];
/// 参照を運ぶ標準の型 (末尾 2 つの名前で照合する)。
const RC_STD: &[(&str, &str)] =
    &[("slice", "Iter"), ("str", "Chars"), ("str", "Split"), ("collections", "HashMapIter"), ("collections", "BtreeMapIter"), ("collections", "HashSetIter"), ("sync", "MutexGuard")];
/// 値を保存・送る関数・メソッドの名前 (クロージャを渡すと E3060)。
const STORE_FNS: &[&str] = &["push", "insert", "push_back", "push_front", "send", "try_send", "spawn", "spawn_deep", "spawn_local", "into_dyn", "set", "put"];
const STORE_NEW: &[&str] = &["Box", "Rc", "Arc", "Mutex", "RwLock", "Cell", "RefCell"];

fn is_op(t: &Tok, s: &str) -> bool {
    t.kind == "op" && t.text == s
}

fn is_path_tok(t: &Tok) -> bool {
    matches!(t.kind, "ident" | "upper")
}

/// `toks[end]` を最後の語とするパス (`a.b.C`) の語の並び。
fn path_ending_at(toks: &[Tok], end: usize) -> Vec<&str> {
    let mut segs = vec![toks[end].text.as_str()];
    let mut k = end;
    while k >= 2 && is_op(&toks[k - 1], ".") && is_path_tok(&toks[k - 2]) {
        segs.push(toks[k - 2].text.as_str());
        k -= 2;
    }
    segs.reverse();
    segs
}

/// `toks[open]` が開き括弧 (`(` `[` `<` `{`) のとき、対応する閉じの次の添字 (見つからなければ `toks.len()`)。
fn skip_group(toks: &[Tok], open: usize) -> usize {
    let (o, c) = match toks[open].text.as_str() {
        "(" => ("(", ")"),
        "[" => ("[", "]"),
        "<" => ("<", ">"),
        _ => ("{", "}"),
    };
    let mut depth = 0i32;
    let mut i = open;
    while i < toks.len() {
        if is_op(&toks[i], o) {
            depth += 1;
        } else if is_op(&toks[i], c) {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        } else if toks[i].kind == "nl" && o == "<" {
            return i;
        }
        i += 1;
    }
    toks.len()
}

/// 型の位置の語の並び `toks[a..b]` に、参照を運ぶ型があるか。あれば最初の語の添字。
/// `fn(..) -> T` の型と `dyn Fn<..>` / `Fn<(&T,), ..>` の引数は、保存される値ではないので読み飛ばす。
fn rc_in(toks: &[Tok], a: usize, b: usize) -> Option<usize> {
    let mut i = a;
    while i < b {
        let t = &toks[i];
        if t.kind == "op" && (t.text == "&" || t.text == "&&") {
            if i + 1 < b && toks[i + 1].kind == "life" && toks[i + 1].text == "'static" {
                i += 2;
                continue;
            }
            return Some(i);
        }
        if t.kind == "life" {
            if t.text != "'static" {
                return Some(i);
            }
            i += 1;
            continue;
        }
        if t.kind == "kw" && t.text == "fn" && i + 1 < b && is_op(&toks[i + 1], "(") {
            i = skip_group(toks, i + 1);
            if i < b && is_op(&toks[i], "->") {
                i += 1;
                let mut depth = 0i32;
                while i < b {
                    let x = &toks[i];
                    if x.kind == "op" && matches!(x.text.as_str(), "(" | "[" | "<") {
                        depth += 1;
                    } else if x.kind == "op" && matches!(x.text.as_str(), ")" | "]" | ">") {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    } else if depth == 0 && (x.kind == "nl" || (x.kind == "op" && x.text == ",") || (x.kind == "kw" && matches!(x.text.as_str(), "uses" | "panics")) || x.text == "capture") {
                        break;
                    }
                    i += 1;
                }
            }
            continue;
        }
        if is_path_tok(t) {
            let segs = path_ending_at(toks, i);
            let last = *segs.last().unwrap();
            let next_lt = i + 1 < b && is_op(&toks[i + 1], "<");
            if matches!(last, "Fn" | "FnMut" | "FnOnce") && next_lt {
                i = skip_group(toks, i + 1);
                continue;
            }
            let is_path_end = !(i + 1 < toks.len() && is_op(&toks[i + 1], "."));
            if is_path_end && segs.len() >= 2 && RC_STD.iter().any(|(m, n)| segs[segs.len() - 2] == *m && last == *n) {
                return Some(i);
            }
        }
        if t.kind == "kw" && t.text == "dyn" {
            // `dyn Tr<..>` の引数は読み飛ばす (`+ 'a` は次の周で見る)。
            let mut j = i + 1;
            while j < b && (is_path_tok(&toks[j]) || is_op(&toks[j], ".")) {
                j += 1;
            }
            if j < b && is_op(&toks[j], "<") {
                j = skip_group(toks, j);
            }
            i = j;
            continue;
        }
        i += 1;
    }
    None
}

/// 総称の `type` / `enum` の型名の末尾 (利用者の定義だけ)。
/// 型 (V) が総称の名前 (`names`) を含むか。
fn v_mentions(v: &V, names: &[String]) -> bool {
    match v {
        V::S(s) => names.iter().any(|n| n == s),
        V::L(xs) | V::Node(_, xs, _, _) => xs.iter().any(|x| v_mentions(x, names)),
        _ => false,
    }
}

/// 引数の型 `&T` のうち、参照の先が `str` / スライス / 配列でないもの (それらは `'static` でありうる)。
fn strong_ref_v(v: &V) -> bool {
    let V::L(xs) = v else { return false };
    if !matches!(xs.first(), Some(V::S(k)) if k == "ref") || xs.len() < 3 {
        return false;
    }
    match &xs[2] {
        V::L(ys) => match ys.first() {
            Some(V::S(k)) if k == "slice" || k == "array" => false,
            Some(V::S(k)) if k == "prim" => !matches!(ys.get(1), Some(V::S(s)) if s == "str"),
            _ => true,
        },
        _ => true,
    }
}

fn user_generic_names(p: &Program, user: &[usize]) -> HashSet<String> {
    let mut out = HashSet::new();
    for &i in user {
        let d = &p.defs[i];
        if matches!(d.kw.as_str(), "type" | "enum") && d.generics.iter().any(|g| g.0 == "type") {
            if let Some(n) = d.name.rsplit('.').next() {
                out.insert(n.to_string());
            }
        }
    }
    out
}

struct Scan<'a> {
    toks: Vec<Tok>,
    base_line: usize,
    di: usize,
    user_generic: &'a HashSet<String>,
    out: Vec<Hit>,
    seen: HashSet<(usize, &'static str)>,
}

impl<'a> Scan<'a> {
    fn hit(&mut self, kind: &'static str, tok: usize, msg: String) {
        let t = &self.toks[tok];
        let line = self.base_line + t.line - 1;
        if self.seen.insert((line, kind)) {
            self.out.push(Hit { di: self.di, pos: crate::parser::pack_pos(line, t.col), msg });
        }
    }

    /// `type` / `enum`: ヘッダのライフタイム引数と、欄・ペイロードの参照を運ぶ型。
    fn type_decl(&mut self, name: &str) {
        let toks = std::mem::take(&mut self.toks);
        self.toks = toks.clone();
        let mut i = 0;
        // ヘッダ (最初の nl まで)
        while i < toks.len() && toks[i].kind != "nl" {
            if toks[i].kind == "life" {
                self.hit(
                    "decl",
                    i,
                    format!(
                        "{}: a type cannot declare a lifetime parameter (references are second-class values); hold a position index and pass the source data as an argument instead",
                        name
                    ),
                );
                break;
            }
            i += 1;
        }
        // 本体: 1 行ずつ、先頭の名前 (欄名・バリアント名) を除いて読む
        let mut line_start = i + 1;
        while line_start < toks.len() {
            let mut line_end = line_start;
            while line_end < toks.len() && toks[line_end].kind != "nl" {
                line_end += 1;
            }
            if line_end > line_start + 1 {
                if let Some(k) = rc_in(&toks, line_start + 1, line_end) {
                    self.hit(
                        "field",
                        k,
                        format!(
                            "{}: a field or variant payload cannot hold a reference (references are second-class values); hold an index or an owned value, and pass the source data as an argument",
                            name
                        ),
                    );
                }
            }
            line_start = line_end + 1;
        }
    }

    /// 容れ物・利用者の総称の型の型引数 (どの位置でも)。
    fn containers(&mut self) {
        let n = self.toks.len();
        let mut i = 0;
        while i < n {
            let t = &self.toks[i];
            // 配列・スライスの型 `[&T; N]` / `&mut [&T]` (型注釈・引数・戻り値の位置)。要素は容れ物の欄と同じに参照を持てない。
            if is_op(t, "[") && i > 0 && (is_op(&self.toks[i - 1], ":") || is_op(&self.toks[i - 1], "->") || is_op(&self.toks[i - 1], "&") || (self.toks[i - 1].kind == "kw" && self.toks[i - 1].text == "mut")) {
                let close = skip_group(&self.toks, i);
                // `&str` / `&[T]` の要素は fat の値 (推論の側でも除く)。それ以外の参照 (`&u32`・`&mut T`) を拒む。
                let mut from = i + 1;
                while let Some(k) = rc_in(&self.toks, from, close.saturating_sub(1)) {
                    let fat = is_op(&self.toks[k], "&") && {
                        let n = if self.toks.get(k + 1).is_some_and(|x| x.kind == "life") { k + 2 } else { k + 1 };
                        self.toks.get(n).is_some_and(|x| x.text == "str" || is_op(x, "["))
                    };
                    if !fat {
                        self.hit(
                            "container",
                            k,
                            "an array or slice cannot hold a reference (references are second-class values); use an owned value or an index (`&'static T` is allowed)".to_string(),
                        );
                        break;
                    }
                    from = k + 1;
                }
            }
            let t = &self.toks[i];
            if is_path_tok(t) {
                let mut j = i + 1;
                // `Vec::<T>` (式中の型引数) は `::` を挟む
                if j < n && is_op(&self.toks[j], "::") {
                    j += 1;
                }
                let end_of_path = !(i + 1 < n && is_op(&self.toks[i + 1], "."));
                if end_of_path && j < n && is_op(&self.toks[j], "<") {
                    let last = t.text.clone();
                    if CONTAINERS.contains(&last.as_str()) || self.user_generic.contains(&last) {
                        let close = skip_group(&self.toks, j);
                        if let Some(k) = rc_in(&self.toks, j + 1, close.saturating_sub(1)) {
                            self.hit(
                                "container",
                                k,
                                format!(
                                    "`{}<..>` cannot hold a reference (references are second-class values); use an owned value or an index (`&'static T` is allowed)",
                                    last
                                ),
                            );
                        }
                    }
                }
            }
            i += 1;
        }
    }

    /// `impl Trait<&T, ..> for X`: トレイトの型引数に入れた参照は impl 全体で 1 つの領域になり、
    /// メソッドが `self` の借用を返して総称の側の `T` に隠れて流れる (M10)。`&'static` だけ通す。
    fn impl_header(&mut self) {
        let n = self.toks.len();
        // 自分の型が寿命の引数を持つ (`for BtreeMapIter<'a, K, V>`) なら、参照はその寿命に結ばれる。
        let mut j = 0;
        let mut after_for = false;
        while j < n && self.toks[j].kind != "nl" {
            if self.toks[j].kind == "kw" && self.toks[j].text == "for" {
                after_for = true;
            } else if after_for && self.toks[j].kind == "life" && self.toks[j].text != "'static" {
                return;
            }
            j += 1;
        }
        let mut i = 0;
        while i < n && self.toks[i].kind != "nl" {
            if self.toks[i].kind == "kw" && self.toks[i].text == "for" {
                break;
            }
            if is_op(&self.toks[i], "<") {
                let close = skip_group(&self.toks, i);
                if let Some(k) = rc_in(&self.toks, i + 1, close.saturating_sub(1)) {
                    self.hit(
                        "impl_targ",
                        k,
                        "a trait impl cannot take a reference as a trait type argument (references are second-class values; the method could return a borrow of `self` through it); use an owned value or an index (`&'static T` is allowed)".to_string(),
                    );
                }
                i = close;
                continue;
            }
            i += 1;
        }
    }

    /// 参照を取り込んだクロージャを欄・容れ物・チャネルへ渡す形。
    fn closures(&mut self) {
        let n = self.toks.len();
        let mut tainted: HashSet<String> = HashSet::new();
        let mut i = 0;
        // クロージャ式 = `fn ( .. ) -> T capture [ .. ]`。`capture` を持たない `fn(..)` は型
        let mut lits: Vec<(usize, bool, usize)> = Vec::new();
        while i < n {
            if self.toks[i].kind == "kw" && self.toks[i].text == "fn" && i + 1 < n && is_op(&self.toks[i + 1], "(") {
                let mut j = skip_group(&self.toks, i + 1);
                // 戻り値の型を `capture` まで読む (同じ行。括弧の中の `,` や `{` は深さで読み飛ばす)
                let mut depth = 0i32;
                while j < n && self.toks[j].kind != "nl" {
                    let x = &self.toks[j];
                    if x.kind == "op" && matches!(x.text.as_str(), "(" | "[" | "<") {
                        depth += 1;
                    } else if x.kind == "op" && matches!(x.text.as_str(), ")" | "]" | ">") {
                        depth -= 1;
                        if depth < 0 {
                            break;
                        }
                    } else if depth == 0 && (x.text == "capture" || is_op(x, "{") || is_op(x, ",")) {
                        break;
                    }
                    j += 1;
                }
                if j + 1 < n && self.toks[j].text == "capture" && is_op(&self.toks[j + 1], "[") {
                    let close = skip_group(&self.toks, j + 1);
                    let by_ref = self.toks[j + 1..close].iter().any(|t| is_op(t, "&") || is_op(t, "&&"));
                    let body_end = if close < n && is_op(&self.toks[close], "{") { skip_group(&self.toks, close) } else { close };
                    lits.push((i, by_ref, body_end));
                }
            }
            i += 1;
        }
        for (start, by_ref, body_end) in lits {
            if !by_ref {
                continue;
            }
            // 関数から返す形: `return fn ..` と、関数の本体の最後の式 (閉じた後に `end`)。
            let tail = body_end + 1 < n && self.toks[body_end].kind == "nl" && self.toks[body_end + 1].kind == "kw" && self.toks[body_end + 1].text == "end";
            if tail || (start > 0 && self.toks[start - 1].kind == "kw" && self.toks[start - 1].text == "return") {
                self.hit("closure", start, closure_ret_msg());
            }
            // 直前の語で使われ方を決める
            let prev = if start > 0 { Some(start - 1) } else { None };
            let Some(pv) = prev else { continue };
            if is_op(&self.toks[pv], "(") || is_op(&self.toks[pv], ",") {
                if let Some(callee) = self.enclosing_callee(pv) {
                    if self.is_store(&callee) {
                        self.hit("closure", start, closure_msg());
                    }
                }
            } else if is_op(&self.toks[pv], ":") && pv > 0 && is_path_tok(&self.toks[pv - 1]) {
                // 構造体リテラルの欄の初期化 (`name: fn(..) capture [&x] {..}`)
                self.hit("closure", start, closure_msg());
            } else if is_op(&self.toks[pv], "=") && pv >= 2 && is_path_tok(&self.toks[pv - 1]) {
                tainted.insert(self.toks[pv - 1].text.clone());
            }
        }
        if tainted.is_empty() {
            return;
        }
        for i in 0..n {
            if is_path_tok(&self.toks[i]) && tainted.contains(&self.toks[i].text) && i > 0 {
                let pv = i - 1;
                if is_op(&self.toks[pv], "(") || is_op(&self.toks[pv], ",") {
                    if let Some(callee) = self.enclosing_callee(pv) {
                        if self.is_store(&callee) {
                            self.hit("closure", i, closure_msg());
                        }
                    }
                } else if is_op(&self.toks[pv], ":") && pv > 0 && is_path_tok(&self.toks[pv - 1]) {
                    self.hit("closure", i, closure_msg());
                }
            }
        }
    }

    /// `toks[pos]` を含む括弧の呼び出し先 (`a.b.push(`/`Box.new(` のパス)。決まらなければ `None`。
    /// 利用者の総称の構造体リテラル `W { f: v }` で、総称の型 `T` の欄 (型が `T` を含む) に参照を入れる式。
    /// 束縛 (`let w = W { .. }`) の推論と同じ判定を、リテラルの式そのものに当てる。`let` に束縛せず
    /// `W { f: &x }.f` や関数の引数で使っても、参照を運ぶ型引数になるので拒む。`'static` と示せる値は通す。
    fn literal_refs(&mut self, p: &Program, let_tys: &HashMap<(usize, usize, String), Ty>, params: &[(String, V)]) {
        let n = self.toks.len();
        let statics = static_names(p, &self.toks);
        let mut i = 0;
        while i + 1 < n {
            let t = &self.toks[i];
            if t.kind != "upper" || !is_op(&self.toks[i + 1], "{") || !self.user_generic.contains(&t.text) {
                i += 1;
                continue;
            }
            let name = t.text.clone();
            let close = skip_group(&self.toks, i + 1);
            // パターン (`let W { .. } = ..`・`W { .. } =>`) は値を作らない。
            let pattern = (close < n && (is_op(&self.toks[close], "=") || is_op(&self.toks[close], "=>")))
                || (i > 0 && self.toks[i - 1].kind == "kw" && matches!(self.toks[i - 1].text.as_str(), "let" | "mut" | "type" | "enum"));
            let Some(td) = p.defs.iter().find(|d| d.kw == "type" && d.name.rsplit('.').next() == Some(name.as_str())) else {
                i += 1;
                continue;
            };
            let gen_names: Vec<String> = td.generics.iter().filter(|g| g.0 == "type").map(|g| g.1.clone()).collect();
            if pattern || close < i + 3 || gen_names.is_empty() {
                i += 1;
                continue;
            }
            // 欄の並び `f: 値` (値は次の `,` まで。括弧の中の `,` は読み飛ばす) と、省略形 `f` (値は同名の変数)。
            let end = close - 1;
            let mut j = i + 2;
            while j < end {
                if self.toks[j].kind == "nl" {
                    j += 1;
                    continue;
                }
                if self.toks[j].kind != "ident" {
                    break;
                }
                let fname = self.toks[j].text.clone();
                let (va, vb, next) = if j + 1 < end && is_op(&self.toks[j + 1], ":") {
                    let mut k = j + 2;
                    while k < end && !is_op(&self.toks[k], ",") && self.toks[k].kind != "nl" {
                        k = if self.toks[k].kind == "op" && matches!(self.toks[k].text.as_str(), "(" | "[" | "{") { skip_group(&self.toks, k) } else { k + 1 };
                    }
                    (j + 2, k, k + 1)
                } else {
                    (j, j + 1, j + 2)
                };
                let generic_field = td.fields.iter().any(|(f, ty, _)| *f == fname && v_mentions(ty, &gen_names));
                if generic_field && va < vb {
                    let line = self.base_line + self.toks[va].line - 1;
                    let stored = if is_op(&self.toks[va], "&") || is_op(&self.toks[va], "&&") {
                        Some(!static_expr(p, &self.toks, va, vb, &statics))
                    } else if vb == va + 1 && self.toks[va].kind == "ident" {
                        let v = self.toks[va].text.clone();
                        Some(!statics.contains(&v) && self.local_is_strong_ref(let_tys, params, &v, line))
                    } else {
                        None
                    };
                    if stored == Some(true) {
                        self.hit(
                            "literal",
                            va,
                            format!(
                                "`{}` literal stores a reference in its generic field `{}` (references are second-class values); use an owned value or an index (`&'static T` is allowed)",
                                name, fname
                            ),
                        );
                    }
                }
                j = next;
            }
            i += 1;
        }
    }

    /// 名前 `v` が、位置 `line` より前に参照 (強い参照。`str` / スライス / 配列の参照は除く) を束ねているか。
    /// 同じ名前の `let` が前にあれば最後のものの型、無ければ引数の型。
    fn local_is_strong_ref(&self, let_tys: &HashMap<(usize, usize, String), Ty>, params: &[(String, V)], v: &str, line: usize) -> bool {
        let last_let = let_tys
            .iter()
            .filter(|((d, l, nm), _)| *d == self.di && nm == v && crate::parser::unpack_pos(*l).0 < line)
            .max_by_key(|((_, l, _), _)| crate::parser::unpack_pos(*l).0);
        match last_let {
            Some((_, ty)) => matches!(ty, Ty::Ref(_, inner, _) if !matches!(**inner, Ty::Prim(ref s) if s == "str") && !matches!(**inner, Ty::Slice(_) | Ty::Array(_, _))),
            None => params.iter().any(|(n, ty)| n == v && strong_ref_v(ty)),
        }
    }

    fn enclosing_callee(&self, pos: usize) -> Option<Vec<String>> {
        let mut depth = 0i32;
        let mut k = pos as isize;
        while k >= 0 {
            let t = &self.toks[k as usize];
            if t.kind == "op" && matches!(t.text.as_str(), ")" | "]" | "}") {
                depth += 1;
            } else if t.kind == "op" && matches!(t.text.as_str(), "(" | "[" | "{") {
                if depth == 0 {
                    if t.text == "(" && k >= 1 && is_path_tok(&self.toks[k as usize - 1]) {
                        let segs = path_ending_at(&self.toks, k as usize - 1);
                        return Some(segs.iter().map(|s| s.to_string()).collect());
                    }
                    return None;
                }
                depth -= 1;
            } else if t.kind == "nl" && depth == 0 {
                // 括弧の外 (複数行の呼び出しは 1 行目まで戻って見る)
            }
            k -= 1;
        }
        None
    }

    fn is_store(&self, callee: &[String]) -> bool {
        let last = callee.last().map(|s| s.as_str()).unwrap_or("");
        if STORE_FNS.contains(&last) {
            return true;
        }
        if last == "new" && callee.len() >= 2 {
            return STORE_NEW.contains(&callee[callee.len() - 2].as_str());
        }
        false
    }
}

fn closure_ret_msg() -> String {
    "a closure that captures a reference (`capture [&x]` / `[&mut x]`) cannot be returned from a function (references are second-class values); capture by `move` an owned value instead".to_string()
}

fn closure_msg() -> String {
    "a closure that captures a reference (`capture [&x]` / `[&mut x]`) cannot be stored in a field, a container, or a channel, and cannot be spawned (references are second-class values); capture by `move` an owned value instead".to_string()
}

/// 推論で決まった型 (`let v = Vec::new(); v.push(&x)` の `Vec<&u32>`) が、容れ物に参照を入れているか。
/// 型には領域が残らないので、静的な文字列・配列の可能性が高い `&str` / `&[T]` は見逃す
/// (`&'static` かどうかは書かれた型だけが決める。流れは `borrowck.rs` の E3010 が見る)。
pub fn inferred_container_ref(ty: &Ty, user_generic: &HashSet<String>) -> Option<(String, bool, Vec<usize>)> {
    /// 戻り値の真偽: Some(weak)。weak = 参照の先が `str` / スライス / 配列だけ (リテラルなら `'static` でありうる)。
    fn has_ref(ty: &Ty) -> Option<bool> {
        match ty {
            Ty::Ref(_, inner, _) => Some(matches!(**inner, Ty::Prim(ref s) if s == "str") || matches!(**inner, Ty::Slice(_) | Ty::Array(_, _))),
            Ty::Tuple(xs) => xs.iter().filter_map(has_ref).fold(None, |a, w| Some(a.unwrap_or(true) && w)),
            Ty::Named(n, args, _) => {
                let last = n.rsplit('.').next().unwrap_or("");
                let segs: Vec<&str> = n.split('.').collect();
                if segs.len() >= 2 && RC_STD.iter().any(|(m, k)| segs[segs.len() - 2] == *m && last == *k) {
                    return Some(false);
                }
                args.iter().filter_map(has_ref).fold(None, |a, w| Some(a.unwrap_or(true) && w))
            }
            Ty::Array(x, _) | Ty::Slice(x) => has_ref(x),
            _ => None,
        }
    }
    match ty {
        // 配列の要素が参照 (`[&mut x]`): 参照の先が `str` / スライス / 配列のものは fat の値なので除く。
        Ty::Array(x, _) if has_ref(x) == Some(false) => return Some(("array".to_string(), false, vec![0])),
        Ty::Named(n, args, _) => {
            let last = n.rsplit('.').next().unwrap_or("");
            if CONTAINERS.contains(&last) || user_generic.contains(last) {
                if let Some(w) = args.iter().filter_map(has_ref).fold(None, |a, w| Some(a.unwrap_or(true) && w)) {
                    let idx: Vec<usize> = args.iter().enumerate().filter(|(_, a)| has_ref(a).is_some()).map(|(i, _)| i).collect();
                    return Some((last.to_string(), w, idx));
                }
            }
            args.iter().find_map(|a| inferred_container_ref(a, user_generic))
        }
        Ty::Tuple(xs) => xs.iter().find_map(|a| inferred_container_ref(a, user_generic)),
        Ty::Ref(_, x, _) | Ty::Array(x, _) | Ty::Slice(x) => inferred_container_ref(x, user_generic),
        _ => None,
    }
}

/// 容れ物の型に合わせた注釈の例 (診断の文面)。
fn annotation_example(container: &str) -> String {
    match container {
        "HashMap" | "BtreeMap" => format!("alloc.collections.{}<&'static str, V, std.alloc.System>", container),
        "VecDeque" => "alloc.collections.VecDeque<&'static str, std.alloc.System>".to_string(),
        "Vec" => "alloc.vec.Vec<&'static str, std.alloc.System>".to_string(),
        other => format!("{}<&'static str, ..>", other),
    }
}

/// `let [mut] name: 型 = ..` (型注釈つきの束縛)。
fn annotated_let(toks: &[Tok], name: &str) -> bool {
    (0..toks.len().saturating_sub(3)).any(|i| {
        toks[i].kind == "kw" && toks[i].text == "let" && {
            let j = if toks[i + 1].kind == "kw" && toks[i + 1].text == "mut" { i + 2 } else { i + 1 };
            j + 1 < toks.len() && is_path_tok(&toks[j]) && toks[j].text == name && is_op(&toks[j + 1], ":")
        }
    })
}

/// `let [mut] name = a.b.f(..)` の `f` が、戻り値に `&'static` を書いた関数 (`-> Vec<&'static str, A>`)。
fn init_from_static_fn(p: &Program, toks: &[Tok], name: &str) -> bool {
    for i in 0..toks.len().saturating_sub(4) {
        let mut j = i;
        if !(toks[j].kind == "kw" && toks[j].text == "let") {
            continue;
        }
        j += 1;
        if toks[j].kind == "kw" && toks[j].text == "mut" {
            j += 1;
        }
        if !(is_path_tok(&toks[j]) && toks[j].text == name && j + 2 < toks.len() && is_op(&toks[j + 1], "=")) {
            continue;
        }
        let mut k = j + 2;
        let mut path = String::new();
        while k < toks.len() && (is_path_tok(&toks[k]) || is_op(&toks[k], ".")) {
            path.push_str(&toks[k].text);
            k += 1;
        }
        if k < toks.len() && is_op(&toks[k], "(") {
            let suffix = format!(".{}", path);
            return p.defs.iter().any(|d| {
                d.kw == "fn" && (d.name == path || d.name.ends_with(&suffix)) && d.header.split("->").nth(1).map_or(false, |r| r.contains("&'static"))
            });
        }
    }
    false
}

/// `let [mut] name = T { f: e, .. }` で、どの欄の値も `'static` の式かリテラルか。
fn init_literal_static(p: &Program, toks: &[Tok], name: &str, statics: &HashSet<String>) -> bool {
    for i in 0..toks.len().saturating_sub(4) {
        let mut j = i + 1;
        if !(toks[i].kind == "kw" && toks[i].text == "let") {
            continue;
        }
        if toks[j].kind == "kw" && toks[j].text == "mut" {
            j += 1;
        }
        if !(is_path_tok(&toks[j]) && toks[j].text == name && is_op(&toks[j + 1], "=")) {
            continue;
        }
        let mut k = j + 2;
        while k < toks.len() && (is_path_tok(&toks[k]) || is_op(&toks[k], ".")) {
            k += 1;
        }
        if !(k < toks.len() && is_op(&toks[k], "{")) {
            return false;
        }
        let close = skip_group(toks, k);
        let end = close.saturating_sub(1);
        let mut depth = 0;
        let mut starts = vec![k + 1];
        for m in k + 1..end {
            if toks[m].kind == "op" && matches!(toks[m].text.as_str(), "(" | "[" | "{") {
                depth += 1;
            } else if toks[m].kind == "op" && matches!(toks[m].text.as_str(), ")" | "]" | "}") {
                depth -= 1;
            } else if depth == 0 && (is_op(&toks[m], ",") || toks[m].kind == "nl") {
                starts.push(m + 1);
            }
        }
        starts.push(end + 1);
        for w in starts.windows(2) {
            let (a, b) = (w[0], (w[1] - 1).min(end));
            // 欄は改行区切り: 空の区間 (`{` の直後の改行・閉じの前の改行) は読み飛ばす。
            if a >= b {
                continue;
            }
            // `欄: 値` の値の部分
            if a + 1 >= b || !is_op(&toks[a + 1], ":") {
                return false;
            }
            let lit = b == a + 3 && matches!(toks[a + 2].kind, "int" | "float" | "char" | "byte");
            if !lit && !static_expr(p, toks, a + 2, b, statics) {
                return false;
            }
        }
        return true;
    }
    false
}

/// `'static` の `&str` を作る受け手のメソッド (署名の省略の規則 (a)(b): 戻り値は受け手の借用)。
const STATIC_METHODS: &[&str] = &["split", "lines", "trim", "trim_start", "trim_end", "as_str", "split_whitespace", "as_bytes", "chars"];

/// 式の語 `toks[a..b]` が `'static` の参照だと示せるか: 文字列リテラル、`const` / `static` の参照 (`: &str` など)、
/// `'static` と示せた束縛 (`statics`)、およびそれらに `STATIC_METHODS` を連ねたもの。
fn static_expr(p: &Program, toks: &[Tok], a: usize, b: usize, statics: &HashSet<String>) -> bool {
    if a >= b {
        return false;
    }
    if b == a + 1 && toks[a].kind == "str" {
        return true;
    }
    // 先頭の `&` / `*` は外す
    let a = if is_op(&toks[a], "&") && a + 1 < b { a + 1 } else { a };
    // 分節 (名前、呼び出しか) の列
    let mut segs: Vec<(String, bool)> = vec![];
    let mut i = a;
    while i < b {
        if !is_path_tok(&toks[i]) {
            return false;
        }
        let name = toks[i].text.clone();
        i += 1;
        let mut call = false;
        if i < b && is_op(&toks[i], "(") {
            i = skip_group(toks, i);
            call = true;
        }
        segs.push((name, call));
        if i < b {
            if !is_op(&toks[i], ".") {
                return false;
            }
            i += 1;
            if i >= b {
                return false;
            }
        }
    }
    // 呼び出しの前までを土台にする
    let first_call = segs.iter().position(|s| s.1).unwrap_or(segs.len());
    if first_call == 0 {
        return false;
    }
    let (base, rest) = (&segs[..first_call], &segs[first_call..]);
    if base.is_empty() || !rest.iter().all(|s| s.1 && STATIC_METHODS.contains(&s.0.as_str())) {
        return false;
    }
    if base.len() == 1 && statics.contains(&base[0].0) {
        return true;
    }
    let path = base.iter().map(|s| s.0.as_str()).collect::<Vec<_>>().join(".");
    let suffix = format!(".{}", path);
    p.defs.iter().any(|d| matches!(d.kw.as_str(), "const" | "static") && (d.name == path || d.name.ends_with(&suffix)) && d.header.split(':').nth(1).map_or(false, |t| t.trim_start().starts_with('&')))
}

/// `'static` と示せる束縛の名前 (`let x = <静的な式>` と `for x in <静的な式> {`)。連鎖は不動点まで。
fn static_names(p: &Program, toks: &[Tok]) -> HashSet<String> {
    let mut out: HashSet<String> = HashSet::new();
    loop {
        let before = out.len();
        for i in 0..toks.len() {
            if toks[i].kind != "kw" {
                continue;
            }
            let (kw, mut j) = (toks[i].text.as_str(), i + 1);
            if kw == "let" {
                if j < toks.len() && toks[j].kind == "kw" && toks[j].text == "mut" {
                    j += 1;
                }
                if j + 1 < toks.len() && is_path_tok(&toks[j]) && is_op(&toks[j + 1], "=") {
                    let mut e = j + 2;
                    while e < toks.len() && toks[e].kind != "nl" {
                        e += 1;
                    }
                    if static_expr(p, toks, j + 2, e, &out) {
                        out.insert(toks[j].text.clone());
                    }
                }
            } else if kw == "for" {
                if j + 1 < toks.len() && is_path_tok(&toks[j]) && toks[j + 1].kind == "kw" && toks[j + 1].text == "in" {
                    let mut e = j + 2;
                    while e < toks.len() && !is_op(&toks[e], "{") && toks[e].kind != "nl" {
                        e += 1;
                    }
                    if static_expr(p, toks, j + 2, e, &out) {
                        out.insert(toks[j].text.clone());
                    }
                }
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// 呼び出し `name.push(..)` / `insert` / `push_back` / `push_front` で、参照を持つ型引数 (`ref_args`) に入る引数が
/// すべて `'static` と示せ、そのような呼び出しが 1 回以上ある。呼び出しの位置 (文・引数・`match` の対象・`?`・`let` の右辺)
/// には依らず、語の列から `name . メソッド (` を探す 1 か所で決める。
fn static_stores_only(p: &Program, toks: &[Tok], name: &str, container: &str, ref_args: &[usize]) -> bool {
    if init_from_static_fn(p, toks, name) {
        return true;
    }
    let statics = static_names(p, toks);
    if !CONTAINERS.contains(&container) {
        // 利用者の総称型: 構造体リテラルの欄の値がすべて `'static` と示せるリテラル・束縛のときだけ通す
        return init_literal_static(p, toks, name, &statics);
    }
    let mut n = 0;
    let mut i = 0;
    while i + 4 < toks.len() {
        if is_path_tok(&toks[i]) && toks[i].text == name && is_op(&toks[i + 1], ".") && is_op(&toks[i + 3], "(") {
            let method = toks[i + 2].text.as_str();
            // 引数の位置 → 容れ物の型引数の添字
            let positions: Option<Vec<usize>> = match (container, method) {
                (_, "push" | "push_back" | "push_front") => Some(ref_args.iter().filter(|&&k| k == 0).map(|_| 0).collect()),
                ("HashMap" | "BtreeMap", "insert") => Some(ref_args.iter().filter(|&&k| k < 2).cloned().collect()),
                ("Vec" | "VecDeque", "insert") => Some(ref_args.iter().filter(|&&k| k == 0).map(|_| 1).collect()),
                ("Arena", "insert") => Some(ref_args.iter().filter(|&&k| k == 0).map(|_| 0).collect()),
                _ => None,
            };
            if let Some(positions) = positions {
                let close = skip_group(toks, i + 3);
                let end = close.saturating_sub(1);
                let mut depth = 0;
                let mut starts = vec![i + 4];
                for k in i + 4..end {
                    if toks[k].kind == "op" && matches!(toks[k].text.as_str(), "(" | "[" | "{" | "<") {
                        depth += 1;
                    } else if toks[k].kind == "op" && matches!(toks[k].text.as_str(), ")" | "]" | "}" | ">") {
                        depth -= 1;
                    } else if depth == 0 && is_op(&toks[k], ",") {
                        starts.push(k + 1);
                    }
                }
                starts.push(end + 1);
                for pos in positions {
                    if pos + 1 >= starts.len() {
                        return false;
                    }
                    let (a, mut b) = (starts[pos], starts[pos + 1] - 1);
                    if b > end {
                        b = end;
                    }
                    if !static_expr(p, toks, a, b, &statics) {
                        return false;
                    }
                }
                n += 1;
            }
        }
        i += 1;
    }
    n > 0
}

/// 利用者の定義 (`user`) を検査する。`let_tys` は推論済みの `let` の型 (`(定義, 行, 名前)`)。
pub fn check(p: &Program, user: &[usize], let_tys: &HashMap<(usize, usize, String), Ty>) -> Vec<Hit> {
    let generic = user_generic_names(p, user);
    let mut cache: HashMap<String, Option<std::sync::Arc<String>>> = HashMap::new();
    let mut out: Vec<Hit> = Vec::new();
    let mut flagged: HashSet<(usize, usize)> = HashSet::new();
    let mut toks_of: HashMap<usize, Vec<Tok>> = HashMap::new();
    for &di in user {
        let d = &p.defs[di];
        if d.file.ends_with(".sig") || d.line == 0 {
            continue;
        }
        let src = cache.entry(d.file.clone()).or_insert_with(|| source_of(&d.file));
        let Some(src) = src else { continue };
        let lines: Vec<&str> = src.split('\n').collect();
        let end = if d.end_line >= d.line { d.end_line } else { d.line };
        if d.line > lines.len() || lines[d.line - 1] != d.header {
            continue;
        }
        let text = lines[d.line - 1..end.min(lines.len())].join("\n") + "\n";
        let Ok(toks) = lex(&text) else { continue };
        toks_of.insert(di, toks.clone());
        let mut sc = Scan { toks, base_line: d.line, di, user_generic: &generic, out: Vec::new(), seen: HashSet::new() };
        match d.kw.as_str() {
            "type" | "enum" => sc.type_decl(&d.name),
            "fn" | "test" | "impl" | "const" | "static" | "trait" => {
                if d.kw == "impl" {
                    sc.impl_header();
                }
                sc.containers();
                sc.closures();
                sc.literal_refs(p, let_tys, &d.params);
            }
            _ => {}
        }
        for h in sc.out {
            flagged.insert((di, crate::parser::unpack_pos(h.pos).0));
            out.push(h);
        }
    }
    // 推論で決まった型 (書かれた型で拒んだ行は重ねない)
    let mut keys: Vec<_> = let_tys.keys().collect();
    keys.sort();
    for (di, line, name) in keys {
        if !user.contains(di) || flagged.contains(&(*di, crate::parser::unpack_pos(*line).0)) {
            continue;
        }
        let ty = &let_tys[&(*di, *line, name.clone())];
        if let Some((c, weak, ref_args)) = inferred_container_ref(ty, &generic) {
            // 型注釈つきの `let` は、書かれた型 (上の字句の検査) が決める
            if toks_of.get(di).map_or(false, |t| annotated_let(t, name)) {
                continue;
            }
            if weak && toks_of.get(di).map_or(false, |t| static_stores_only(p, t, name, &c, &ref_args)) {
                continue;
            }
            let msg = if c == "array" {
                format!("`{}` has an array type whose elements are references (references are second-class values); hold an owned value or an index instead", name)
            } else {
                format!(
                    "`{}` has the inferred type `{}<..>` holding a reference (references are second-class values) and `'static` cannot be shown; annotate it (`let {}: {} = ..`, only for string literals and `'static` data such as a `const` `&str`) or hold an owned value (`String`) or an index",
                    name,
                    c,
                    name,
                    annotation_example(&c)
                )
            };
            out.push(Hit { di: *di, pos: *line, msg });
        }
    }
    out
}
