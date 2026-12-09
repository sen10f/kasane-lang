//! 正規形 `.ksn` → `.ksnr` (Rust の部分集合) の逆変換 (設計_入力言語と拡張子 9.1 の「正規形に近い版」)。
//!
//! `.ksn` は 1 行 1 文の行指向の形なので、行と字句の上で組み替える (構文木は使わない)。出すのは
//! `ksnr::translate` が読める形で、FQN は `::` にし (今のモジュールの接頭辞は外す)、`end`・`uses`・`panics` を捨て、
//! 文に `;`・腕と欄に `,` を足し、`is` を `matches!` に戻す。接尾辞・`core.iter.range`・`T.from_S(x)` はそのまま残す
//! (写し直すと同じ字面になる。Rust の慣用の版 = 接尾辞を消す・`..` に戻す・`as` に戻すは次の手順)。
//! 写す道具は信頼の外 (設計 1.3): 逆変換の誤りは往復の不一致として現れる (tests/ksnr_roundtrip.py が数える)。
//!
//! 返す `notes` は、`ksnr::translate` がまだ受けない形 (閉包・`unsafe`・`with`・`extern` など) を使った印。
//! 往復の不一致の分類に使う。

#![allow(dead_code)] // ponytail: 隠しの入口 `ksn ksnr-reverse` と ksnr.rs の E0071 の主案だけが使う

use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq)]
enum K {
    Id,
    Num,
    Str,
    Chr,
    Life,
    Op,
    /// 行ぜんぶがコメント (`//` で始まる行)。
    Cmt,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Frame {
    Block,
    Match,
    Struct,
}

#[derive(Debug, Clone)]
struct T {
    s: String,
    k: K,
    /// 前に空白がある。
    sp: bool,
    /// 行頭なら字下げ (空白の数)。
    nl: Option<usize>,
    /// `{` の種類を字面から決められないとき (閉包の本体) の指定。
    force: Option<Frame>,
}

impl T {
    fn new(s: &str, k: K, sp: bool) -> T {
        T { s: s.to_string(), k, sp, nl: None, force: None }
    }
    fn is(&self, s: &str) -> bool {
        self.k != K::Str && self.k != K::Chr && self.s == s
    }
    /// 出力の字面。`gen` は Rust 2024 の予約語なので生識別子で写す (設計 2.3)。
    fn text(&self) -> &str {
        if self.k == K::Id && self.s == "gen" {
            "r#gen"
        } else {
            &self.s
        }
    }
}

const OPS2: &[&str] = &["=>", "->", "==", "!=", "<=", ">=", "&&", "||", "::", ".."];

fn lex(text: &str) -> Vec<T> {
    let mut out = vec![];
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        let cs: Vec<char> = line.trim_start().chars().collect();
        if cs.starts_with(&['/', '/']) {
            // 本体の中の `///` は何にも付かない (Rust では外側の属性になり読めない) ので `//` にする (設計 9.3)。
            let c = line.trim();
            let mut t = T::new(&if c.starts_with("///") { format!("//{}", &c[3..]) } else { c.to_string() }, K::Cmt, false);
            t.nl = Some(indent);
            out.push(t);
            continue;
        }
        let mut i = 0;
        let mut first = true;
        let mut sp = false;
        while i < cs.len() {
            let c = cs[i];
            if c == ' ' {
                sp = true;
                i += 1;
                continue;
            }
            let st = i;
            let k;
            if c.is_ascii_alphabetic() || c == '_' {
                while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_') {
                    i += 1;
                }
                k = K::Id;
            } else if c.is_ascii_digit() {
                while i < cs.len() {
                    let d = cs[i];
                    let float_dot = d == '.' && cs.get(i + 1).is_some_and(|x| x.is_ascii_digit()) && cs[st..i].iter().all(|x| x.is_ascii_digit() || *x == '_');
                    let exp_sign = (d == '+' || d == '-') && i > st && matches!(cs[i - 1], 'e' | 'E') && !cs[st..i].iter().any(|x| *x == 'x') && cs.get(i + 1).is_some_and(|x| x.is_ascii_digit());
                    if d.is_ascii_alphanumeric() || d == '_' || float_dot || exp_sign {
                        i += 1;
                    } else {
                        break;
                    }
                }
                k = K::Num;
            } else if c == '"' {
                i += 1;
                while i < cs.len() && cs[i] != '"' {
                    i += if cs[i] == '\\' { 2 } else { 1 };
                }
                i = (i + 1).min(cs.len());
                k = K::Str;
            } else if c == '\'' {
                // 文字 `'x'`・`'\n'` か寿命 `'a`。
                let is_chr = cs.get(i + 1) == Some(&'\\') || cs.get(i + 2) == Some(&'\'');
                if is_chr {
                    i += 1;
                    while i < cs.len() && cs[i] != '\'' {
                        i += if cs[i] == '\\' { 2 } else { 1 };
                    }
                    i = (i + 1).min(cs.len());
                    k = K::Chr;
                } else {
                    i += 1;
                    while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_') {
                        i += 1;
                    }
                    k = K::Life;
                }
            } else {
                let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
                i += if OPS2.contains(&two.as_str()) { 2 } else { 1 };
                k = K::Op;
            }
            let mut t = T::new(&cs[st..i].iter().collect::<String>(), k, sp);
            if first {
                t.nl = Some(indent);
                first = false;
            }
            out.push(t);
            sp = false;
        }
    }
    out
}

fn render(ts: &[T], base: usize) -> String {
    let mut s = String::new();
    for (i, t) in ts.iter().enumerate() {
        if let Some(n) = t.nl {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&" ".repeat(n + base));
        } else if t.sp {
            s.push(' ');
        }
        s.push_str(t.text());
    }
    s
}

/// 1 行ぶんの型や式の字面を、字下げなしの 1 つの文字列へ (ヘッダ用)。
fn flat(ts: &[T]) -> String {
    let mut s = String::new();
    for (i, t) in ts.iter().enumerate() {
        if i > 0 && (t.sp || t.nl.is_some()) {
            s.push(' ');
        }
        s.push_str(t.text());
    }
    s
}

pub struct Rev<'a> {
    module: Vec<String>,
    roots: &'a HashSet<String>,
    /// `import std.fs` など標準ライブラリのモジュールの取り込み: 短い名前 → FQN。
    std_imports: Vec<(String, String)>,
    pub notes: Vec<&'static str>,
    /// 推論で戻らない関数 (FQN): `#[uses(..)]`・`#[panics(..)]` に宣言を残す (設計 9.1 の表の「uncertain」・決定 4)。
    keep_effects: HashSet<String>,
    /// このモジュールの項目 (fn・型・定数) の名前。同名のパッケージ名で始まる道筋は `crate::` から書く。
    own_items: HashSet<String>,
}

const PRIM_TYPES: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char"];

fn upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn const_like(s: &str) -> bool {
    s.len() > 1 && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

impl Rev<'_> {
    /// 字句列の中の `a.b.C.f` の連なりを `a::b::C::f` にする (今のモジュールの接頭辞は外す)。
    fn paths(&self, ts: Vec<T>, locals: &HashSet<String>) -> Vec<T> {
        let mut out: Vec<T> = vec![];
        let mut i = 0;
        while i < ts.len() {
            let t = &ts[i];
            let after_dot = out.last().is_some_and(|p: &T| p.is(".") || p.is("::"));
            let head_ok = t.k == K::Id && !after_dot && !locals.contains(&t.s) && (self.roots.contains(&t.s) || upper(&t.s) || self.std_imports.iter().any(|(s, _)| *s == t.s));
            let dotted = ts.get(i + 1).is_some_and(|d| d.is(".") && !d.sp) && ts.get(i + 2).is_some_and(|x| x.k == K::Id && !x.sp);
            if !head_ok || !dotted || ts[i].s == "self" {
                out.push(ts[i].clone());
                i += 1;
                continue;
            }
            // 連なりを集める。定数 (全部大文字) の後ろは欄・メソッド。
            let mut segs = vec![ts[i].s.clone()];
            let mut j = i + 1;
            while ts.get(j).is_some_and(|d| d.is(".") && !d.sp) && ts.get(j + 1).is_some_and(|x| x.k == K::Id && !x.sp) && !const_like(segs.last().unwrap()) {
                segs.push(ts[j + 1].s.clone());
                j += 2;
            }
            // 標準ライブラリのモジュールの短い名前は FQN に戻す。
            if let Some((_, full)) = self.std_imports.iter().find(|(s, _)| *s == segs[0]) {
                let mut f: Vec<String> = full.split('.').map(String::from).collect();
                f.extend(segs[1..].iter().cloned());
                segs = f;
            }
            let mut drained = false;
            if segs.len() > self.module.len() && segs[..self.module.len()] == self.module[..] && (segs.len() == self.module.len() + 1 || upper(&segs[self.module.len()])) {
                // 局所名と衝突する (`http.server(&mut server)`) ときは、接頭辞を落とさず `crate::` から書く。
                if locals.contains(&segs[self.module.len()]) {
                    segs.insert(0, "crate".to_string());
                } else {
                    segs.drain(..self.module.len());
                    drained = true;
                }
            }
            if !drained && segs.len() > 1 && segs[0] != "crate" && self.own_items.contains(&segs[0]) {
                segs.insert(0, "crate".to_string());
            }
            let mut first = ts[i].clone();
            first.s = segs.iter().map(|x| if x == "gen" { "r#gen" } else { x.as_str() }).collect::<Vec<_>>().join("::");
            out.push(first);
            i = j;
        }
        fix_types(out)
    }

    fn type_text(&self, ts: &[T]) -> String {
        flat(&self.paths(ts.to_vec(), &HashSet::new()))
    }

    fn type_str(&self, s: &str) -> String {
        self.type_text(&lex(s))
    }
}

/// 効果の集合 `a.b, c` → `uses![a::b, c]` の字句列。
fn effect_set_tokens(inner: &[T], sp: bool, nl: Option<usize>) -> Vec<T> {
    let mut out = vec![];
    let mut m = T::new("uses!", K::Id, sp);
    m.nl = nl;
    out.push(m);
    out.push(T::new("[", K::Op, false));
    let mut first = true;
    let mut cur = String::new();
    for x in inner {
        if x.is(",") {
            out.push(T::new(&cur, K::Id, !first));
            out.push(T::new(",", K::Op, false));
            cur.clear();
            first = false;
        } else if x.is(".") {
            cur.push_str("::");
        } else {
            cur.push_str(&x.s);
        }
    }
    if !cur.is_empty() {
        out.push(T::new(&cur, K::Id, !first));
    }
    out.push(T::new("]", K::Op, false));
    out
}

/// 型の字面の直し: 型引数の位置の効果の集合 `[io.console]` → `uses![io::console]`、`&dyn A + 'static` → `&(dyn A + 'static)`。
fn fix_types(ts: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    let mut angle: Vec<bool> = vec![]; // 開いている `<` (型引数) の印
    let mut i = 0;
    while i < ts.len() {
        let t = &ts[i];
        let prev = out.last();
        if t.is("<") && !t.sp && prev.is_some_and(|p| p.k == K::Id || p.is("::")) {
            angle.push(true);
        } else if t.is(">") && t.k == K::Op && !angle.is_empty() {
            angle.pop();
        }
        // 型引数の先頭の `[..]`。
        if t.is("[") && !angle.is_empty() && prev.is_some_and(|p| (p.is("<") || p.is(",")) && (!t.sp || p.is(","))) {
            if let Some(c) = find_close(&ts, i) {
                let inner = &ts[i + 1..c];
                if inner.iter().all(|x| x.k == K::Id || x.is(",") || x.is(".")) {
                    out.extend(effect_set_tokens(inner, t.sp, t.nl));
                    i = c + 1;
                    continue;
                }
            }
        }
        if t.is("fn") && t.k == K::Id && ts.get(i + 1).is_some_and(|x| x.is("(")) {
            if let Some(c) = find_close(&ts, i + 1) {
                // 戻り値の型 (あれば) は深さ 0 の `uses` まで。
                let mut j = c + 1;
                let mut d = 0i32;
                while j < ts.len() && !(d == 0 && ts[j].is("uses") && ts[j].k == K::Id) {
                    match ts[j].s.as_str() {
                        "(" | "[" | "<" if ts[j].k == K::Op => d += 1,
                        ")" | "]" | ">" if ts[j].k == K::Op && !(j > 0 && ts[j - 1].is("-")) => {
                            d -= 1;
                            if d < 0 {
                                break;
                            }
                        }
                        "," | "=" | "{" | ";" if d == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                if j + 1 < ts.len() && ts[j].is("uses") && ts[j + 1].is("[") {
                    if let Some(c2) = find_close(&ts, j + 1) {
                        if ts.get(c2 + 1).is_some_and(|x| x.is("panics")) && ts.get(c2 + 2).is_some_and(|x| x.k == K::Id) {
                            let mut head = T::new("fn_t", K::Id, t.sp);
                            head.nl = t.nl;
                            out.push(head);
                            out.push(T::new("!", K::Op, false));
                            out.push(T::new("(", K::Op, false));
                            let mut f = t.clone();
                            f.sp = false;
                            f.nl = None;
                            out.push(f);
                            out.extend(fix_types(ts[i + 1..j].to_vec()));
                            out.push(T::new(",", K::Op, false));
                            out.extend(effect_set_tokens(&ts[j + 2..c2], true, None));
                            out.push(T::new(",", K::Op, false));
                            out.push(T::new(&ts[c2 + 2].s, K::Id, true));
                            out.push(T::new(")", K::Op, false));
                            i = c2 + 3;
                            continue;
                        }
                    }
                }
            }
        }
        if t.is("dyn") && t.k == K::Id && prev.is_some_and(|p| p.is("&") || p.is("mut")) {
            // `dyn A + B` を `+` があれば丸括弧で囲む。
            let mut d = 0i32;
            let mut j = i;
            let mut plus = false;
            while j < ts.len() {
                let x = &ts[j];
                if x.k == K::Op {
                    match x.s.as_str() {
                        "(" | "[" | "<" => d += 1,
                        ")" | "]" | ">" if d == 0 => break,
                        ")" | "]" | ">" => d -= 1,
                        "," | "=" | "{" | ";" | "->" if d == 0 => break,
                        "+" if d == 0 => plus = true,
                        _ => {}
                    }
                }
                if j > i && x.nl.is_some() && d == 0 {
                    break;
                }
                j += 1;
            }
            if plus {
                let mut open = T::new("(", K::Op, t.sp);
                open.nl = t.nl;
                out.push(open);
                let mut first = t.clone();
                first.sp = false;
                first.nl = None;
                out.push(first);
                out.extend(fix_types(ts[i + 1..j].to_vec()));
                out.push(T::new(")", K::Op, false));
                i = j;
                continue;
            }
        }
        out.push(t.clone());
        i += 1;
    }
    out
}

/// 字句列を深さ 0 の `sep` で割る (括弧・角括弧・山括弧の中は割らない)。
fn split_top(ts: &[T], sep: &str) -> Vec<Vec<T>> {
    let mut parts: Vec<Vec<T>> = vec![vec![]];
    let mut d = 0i32;
    for (i, t) in ts.iter().enumerate() {
        let prev_arrow = i > 0 && ts[i - 1].is("-");
        match t.s.as_str() {
            "(" | "[" | "{" | "<" if t.k == K::Op => d += 1,
            ")" | "]" | "}" => d -= 1,
            ">" if t.k == K::Op && !prev_arrow => d -= 1,
            "->" => {}
            _ => {}
        }
        if d == 0 && t.is(sep) && t.k == K::Op {
            parts.push(vec![]);
        } else {
            parts.last_mut().unwrap().push(t.clone());
        }
    }
    if parts.last().is_some_and(|p| p.is_empty()) && parts.len() > 1 {
        parts.pop();
    }
    parts
}

fn find_close(ts: &[T], open: usize) -> Option<usize> {
    let (o, c) = (ts[open].s.clone(), match ts[open].s.as_str() { "(" => ")", "[" => "]", _ => "}" });
    let mut d = 0;
    for (i, t) in ts.iter().enumerate().skip(open) {
        if t.k == K::Op && t.s == o {
            d += 1;
        } else if t.k == K::Op && t.s == c {
            d -= 1;
            if d == 0 {
                return Some(i);
            }
        }
    }
    None
}

// ---- 項目 ----

#[derive(Debug, Clone)]
struct FnItem {
    fqn: String,
    generics: Vec<Vec<T>>,
    params: Vec<Vec<T>>,
    ret: Vec<T>,
    is_const: bool,
    uses: Option<Vec<String>>,
    panics: Option<String>,
    stack: Option<String>,
    depth: Option<String>,
    heap: Option<String>,
    impls: Option<Vec<T>>,
    link: Option<String>,
    public: bool,
    body: Vec<String>,
    /// 前後条件の継続行 (`pre x < n` の `pre` と式)。`#[pre(..)]` / `#[post(..)]` に写す。
    contracts: Vec<(&'static str, String)>,
    lead: Vec<String>,
}

/// `a.b.C` (Id (`.` Id)*) を読む。(名前, 次の位置)。
fn fqn_at(ts: &[T], mut i: usize) -> (String, usize) {
    let mut name = String::new();
    if ts.get(i).is_some_and(|t| t.k == K::Id) {
        name.push_str(&ts[i].s);
        i += 1;
        while ts.get(i).is_some_and(|t| t.is(".")) && ts.get(i + 1).is_some_and(|t| t.k == K::Id) {
            name.push('.');
            name.push_str(&ts[i + 1].s);
            i += 2;
        }
    }
    (name, i)
}

/// `fn FQN[G](params) -> R <属性…>` の 1 行を分解する。
fn parse_fn_head(head: &str) -> Result<FnItem, String> {
    let ts = lex(head);
    if ts.len() < 4 || !(ts[0].is("fn") || ts[0].is("extern")) {
        return Err(format!("fn の頭が読めない: {}", head));
    }
    let fqn = ts[1].s.clone();
    // FQN は `a.b.c` が字句では `a` `.` `b` ...
    let (name, mut i) = fqn_at(&ts, 1);
    let _ = fqn;
    let mut generics = vec![];
    if ts.get(i).is_some_and(|t| t.is("[")) {
        let c = find_close(&ts, i).ok_or("総称の `]` が無い")?;
        generics = split_top(&ts[i + 1..c], ",");
        i = c + 1;
    }
    if !ts.get(i).is_some_and(|t| t.is("(")) {
        return Err(format!("`(` が無い: {}", head));
    }
    let c = find_close(&ts, i).ok_or("引数の `)` が無い")?;
    let params = if c == i + 1 { vec![] } else { split_top(&ts[i + 1..c], ",") };
    i = c + 1;
    if !ts.get(i).is_some_and(|t| t.is("->")) {
        return Err(format!("`->` が無い: {}", head));
    }
    i += 1;
    // 戻り値の型: 深さ 0 の属性の語 (`const`・`uses`・`stack`・`depth`・`impls`・`pub`) まで。
    let st = i;
    let mut d = 0i32;
    // 戻り値の型が fn ポインタ型なら、その型自身の `uses [..] panics X` が先に来る (関数の属性と区別する)。
    let mut fn_types = 0usize;
    while i < ts.len() {
        let t = &ts[i];
        if d == 0 && t.k == K::Id && t.s == "fn" && ts.get(i + 1).is_some_and(|n| n.is("(")) {
            fn_types += 1;
        }
        if d == 0 && fn_types > 0 && t.k == K::Id && t.s == "uses" && ts.get(i + 1).is_some_and(|n| n.is("[")) {
            if let Some(c) = find_close(&ts, i + 1) {
                if ts.get(c + 1).is_some_and(|n| n.is("panics")) {
                    fn_types -= 1;
                    i = c + 3;
                    continue;
                }
            }
        }
        match t.s.as_str() {
            "(" | "[" if t.k == K::Op => d += 1,
            ")" | "]" if t.k == K::Op => d -= 1,
            "<" if t.k == K::Op => d += 1,
            ">" if t.k == K::Op => d -= 1,
            "const" if d == 0 && t.k == K::Id && i > 0 && ts[i - 1].is("*") => {}
            "const" | "uses" | "stack" | "depth" | "heap" | "impls" | "pub" | "link" if d == 0 && t.k == K::Id => break,
            _ => {}
        }
        i += 1;
    }
    let ret = ts[st..i].to_vec();
    let mut f = FnItem { fqn: name, generics, params, ret, is_const: false, uses: None, panics: None, stack: None, depth: None, heap: None, impls: None, link: None, public: false, body: vec![], contracts: vec![], lead: vec![] };
    while i < ts.len() {
        match ts[i].s.as_str() {
            "const" => {
                f.is_const = true;
                i += 1;
            }
            "pub" => {
                f.public = true;
                i += 1;
            }
            "uses" => {
                let c = find_close(&ts, i + 1).ok_or("uses の `]` が無い")?;
                f.uses = Some(split_top(&ts[i + 2..c], ",").iter().filter(|p| !p.is_empty()).map(|p| flat(p)).collect());
                i = c + 1;
            }
            "panics" => {
                f.panics = Some(ts.get(i + 1).map(|t| t.s.clone()).unwrap_or_default());
                i += 2;
            }
            "link" => {
                f.link = ts.get(i + 1).map(|t| t.s.clone());
                i += 2;
            }
            "stack" => {
                f.stack = ts.get(i + 1).map(|t| t.s.clone());
                i += 2;
            }
            "depth" => {
                f.depth = ts.get(i + 1).map(|t| t.s.clone());
                i += 2;
            }
            "heap" => {
                f.heap = ts.get(i + 1).map(|t| t.s.clone());
                i += 2;
            }
            "impls" => {
                let mut v: Vec<T> = ts[i + 1..].to_vec();
                if v.last().is_some_and(|t| t.is("pub")) {
                    v.pop();
                    f.public = true;
                }
                f.impls = Some(v);
                i = ts.len();
            }
            other => return Err(format!("fn の頭の属性が読めない `{}`: {}", other, head)),
        }
    }
    Ok(f)
}

struct TypeDef {
    name: String,
    keyword: &'static str,
    generics: Vec<Vec<T>>,
    repr_c: bool,
    derive: Option<String>,
    linear: bool,
    public: bool,
    lines: Vec<String>,
    lead: Vec<String>,
}

struct TraitDef {
    name: String,
    generics: Vec<Vec<T>>,
    requires: Vec<Vec<T>>,
    public: bool,
    fns: Vec<FnItem>,
    lead: Vec<String>,
}

enum Item {
    Import(String),
    Const { kw: &'static str, line: String, lead: Vec<String> },
    Type(TypeDef),
    Trait(TraitDef),
    ImplLine(Vec<T>),
    Fn(FnItem),
    Extern(FnItem),
    Test(String, Vec<String>, Vec<String>),
}

fn gparam_names(g: &[Vec<T>]) -> Vec<String> {
    g.iter()
        .filter(|p| !p.is_empty() && p[0].k != K::Life)
        .map(|p| if p[0].is("const") { p[1].s.clone() } else { p[0].s.clone() })
        .collect()
}

pub fn infer_module(src: &str) -> Option<String> {
    let mut best: Option<Vec<String>> = None;
    for l in src.lines() {
        let Some(rest) = ["fn ", "type ", "enum ", "trait ", "const ", "static "].iter().find_map(|k| l.strip_prefix(k)) else { continue };
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect();
        let segs: Vec<&str> = name.split('.').collect();
        // 最初の大文字の要素の手前までがモジュール。無ければ最後 (名前) を除く。
        let n = segs.iter().position(|s| upper(s)).unwrap_or(segs.len().saturating_sub(1));
        let m: Vec<String> = segs[..n].iter().map(|s| s.to_string()).collect();
        if m.is_empty() {
            continue;
        }
        best = Some(match best {
            None => m,
            Some(b) => b.iter().zip(m.iter()).take_while(|(a, c)| a == c).map(|(a, _)| a.clone()).collect(),
        });
    }
    // 試験だけのファイル: 試験の名前 `M.対象.test_x` の先頭の要素をモジュールとみなす (`M` 以降は `#[test(crate::M::対象)]` になり、名前は変わらない)。
    best.filter(|m| !m.is_empty()).map(|m| m.join(".")).or_else(|| {
        let name = src.lines().find_map(|l| l.strip_prefix("test "))?;
        let segs: Vec<&str> = name.trim().split('.').collect();
        (segs.len() >= 2).then(|| segs[0].to_string())
    })
}

fn parse_items(src: &str) -> Result<Vec<Item>, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut items = vec![];
    let mut lead: Vec<String> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if l.trim().is_empty() {
            i += 1;
            continue;
        }
        if l.starts_with("//") {
            lead.push(l.to_string());
            i += 1;
            continue;
        }
        if l.starts_with(' ') {
            return Err(format!("{}: 項目の外の字下げした行", i + 1));
        }
        let word = l.split(|c: char| c.is_whitespace() || c == '[').next().unwrap_or("");
        let end_of = |name: &str, from: usize| -> Result<usize, String> {
            let target = format!("end {}", name);
            (from..lines.len()).find(|&j| lines[j] == target).ok_or(format!("{}: `{}` が無い", from + 1, target))
        };
        match word {
            "import" => {
                items.push(Item::Import(l["import ".len()..].trim().to_string()));
                i += 1;
            }
            "const" | "static" => {
                // const 項目は 1 行。折り返し (行末が `(`・`[`・`,`・`{`) があれば次の行も取る。
                let mut text = l.to_string();
                let mut j = i;
                let mut d: i32 = 0;
                loop {
                    d += lex(lines[j]).iter().map(|t| if t.k == K::Op && matches!(t.s.as_str(), "(" | "[" | "{") { 1 } else if t.k == K::Op && matches!(t.s.as_str(), ")" | "]" | "}") { -1 } else { 0 }).sum::<i32>();
                    if d <= 0 {
                        break;
                    }
                    j += 1;
                    if j >= lines.len() {
                        return Err("const の括弧が閉じない".into());
                    }
                    text.push('\n');
                    text.push_str(lines[j]);
                }
                items.push(Item::Const { kw: if word == "const" { "const" } else { "static" }, line: text, lead: std::mem::take(&mut lead) });
                i = j + 1;
            }
            "type" | "enum" => {
                let head = lex(l);
                let (full, mut k) = fqn_at(&head, 1);
                let mut generics = vec![];
                if head.get(k).is_some_and(|t| t.is("[")) {
                    let c = find_close(&head, k).ok_or("総称の `]` が無い")?;
                    generics = split_top(&head[k + 1..c], ",");
                    k = c + 1;
                }
                if word == "type" && head.get(k).is_some_and(|t| t.is("=")) {
                    // 区別型 `type X = T [pub]`: 1 行で `end` が無い。Rust では整数 1 つのタプル構造体 `struct X(T);` に写す。
                    let public = head.last().is_some_and(|t| t.is("pub"));
                    let mut lines = vec![flat(&head[k + 1..head.len() - usize::from(public)])];
                    // 範囲型 `type X = u8 range lo..=hi [pub]`: 基の型と、`#[range(lo, hi)]` に出す端 (2 行目)。
                    if let Some((b, r)) = lines[0].split_once(" range ") {
                        let (lo, hi) = r.replace(' ', "").split_once("..=").map(|(a, b)| (a.to_string(), b.to_string())).ok_or("範囲型の `..=` が無い")?;
                        lines = vec![b.to_string(), format!("{}, {}", lo, hi)];
                    }
                    items.push(Item::Type(TypeDef { name: full, keyword: "distinct", generics: vec![], repr_c: false, derive: None, linear: false, public, lines, lead: std::mem::take(&mut lead) }));
                    i += 1;
                    continue;
                }
                let (mut repr_c, mut derive, mut linear, mut public) = (false, None, false, false);
                while k < head.len() {
                    match head[k].s.as_str() {
                        "layout" => {
                            repr_c = true;
                            k += 2;
                        }
                        "derive" => {
                            let c = find_close(&head, k + 1).ok_or("derive の `]` が無い")?;
                            derive = Some(flat(&head[k + 2..c]));
                            k = c + 1;
                        }
                        "linear" => {
                            linear = true;
                            k += 1;
                        }
                        "pub" => {
                            public = true;
                            k += 1;
                        }
                        o => return Err(format!("型の頭の属性が読めない `{}`", o)),
                    }
                }
                let e = end_of(&full, i + 1)?;
                items.push(Item::Type(TypeDef { name: full, keyword: if word == "type" { "struct" } else { "enum" }, generics, repr_c, derive, linear, public, lines: lines[i + 1..e].iter().map(|s| s.trim().to_string()).collect(), lead: std::mem::take(&mut lead) }));
                i = e + 1;
            }
            "trait" => {
                let head = lex(l);
                let (full, mut k) = fqn_at(&head, 1);
                let mut generics = vec![];
                if head.get(k).is_some_and(|t| t.is("[")) {
                    let c = find_close(&head, k).ok_or("総称の `]` が無い")?;
                    generics = split_top(&head[k + 1..c], ",");
                    k = c + 1;
                }
                let mut requires = vec![];
                let mut public = false;
                if head.get(k).is_some_and(|t| t.is("requires")) {
                    let mut end = head.len();
                    if head.last().is_some_and(|t| t.is("pub")) {
                        public = true;
                        end -= 1;
                    }
                    requires = split_top(&head[k + 1..end], ",");
                } else if head.get(k).is_some_and(|t| t.is("pub")) {
                    public = true;
                }
                let e = end_of(&full, i + 1)?;
                let mut fns = vec![];
                for fl in &lines[i + 1..e] {
                    let mut f = parse_fn_head(fl.trim())?;
                    f.lead = vec![];
                    fns.push(f);
                }
                items.push(Item::Trait(TraitDef { name: full, generics, requires, public, fns, lead: std::mem::take(&mut lead) }));
                i = e + 1;
            }
            "impl" => {
                items.push(Item::ImplLine(lex(l)));
                i += 1;
            }
            "fn" => {
                let mut f = parse_fn_head(l)?;
                let e = end_of(&f.fqn, i + 1)?;
                f.body = lines[i + 1..e].iter().map(|s| s.to_string()).collect();
                while let Some((kw, _)) = f.body.first().and_then(|l| crate::contract::split_line(l)) {
                    let l = f.body.remove(0);
                    f.contracts.push((kw, l.trim_start()[kw.len()..].trim().to_string()));
                }
                f.lead = std::mem::take(&mut lead);
                items.push(Item::Fn(f));
                i = e + 1;
            }
            "test" => {
                let name = l["test ".len()..].trim().to_string();
                let e = end_of(&name, i + 1)?;
                items.push(Item::Test(name, lines[i + 1..e].iter().map(|s| s.to_string()).collect(), std::mem::take(&mut lead)));
                i = e + 1;
            }
            "extern" => {
                let mut f = parse_fn_head(l)?;
                f.lead = std::mem::take(&mut lead);
                items.push(Item::Extern(f));
                i += 1;
            }
            other => return Err(format!("{}: 読めない項目の頭 `{}`", i + 1, other)),
        }
    }
    Ok(items)
}

// ---- 本体 ----

fn local_names(params: &[String], body: &[T]) -> HashSet<String> {
    let mut s: HashSet<String> = params.iter().cloned().collect();
    let bind = |ts: &[T], from: usize, to: usize, s: &mut HashSet<String>| {
        let mut j = from;
        while j < to {
            let t = &ts[j];
            let prev_dot = j > 0 && (ts[j - 1].is(".") || ts[j - 1].is("::"));
            let next_dot = ts.get(j + 1).is_some_and(|n| n.is(".") || n.is("::") || n.is("("));
            if t.k == K::Id && !prev_dot && !next_dot && t.s.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') && !matches!(t.s.as_str(), "mut" | "ref" | "is" | "_") {
                s.insert(t.s.clone());
            }
            j += 1;
        }
    };
    let mut i = 0;
    while i < body.len() {
        let t = &body[i];
        if t.k == K::Id && matches!(t.s.as_str(), "let" | "for" | "with") {
            let end = (i + 1..body.len()).find(|&j| body[j].is("=") || body[j].is("in") || (t.s == "let" && body[j].is(":"))).unwrap_or(body.len());
            bind(body, i + 1, end, &mut s);
        }
        // 行頭の `パターン => `
        if t.nl.is_some() && t.s != "}" {
            if let Some(j) = (i..body.len()).take_while(|&j| j == i || body[j].nl.is_none()).find(|&j| body[j].is("=>")) {
                bind(body, i, j, &mut s);
            }
        }
        // 閉包の引数 `fn(a: T, b: U)`。
        if t.is("fn") && body.get(i + 1).is_some_and(|n| n.is("(")) {
            if let Some(c) = find_close(body, i + 1) {
                for p in split_top(&body[i + 2..c], ",") {
                    if let Some(n) = p.first() {
                        s.insert(n.s.clone());
                    }
                }
            }
        }
        i += 1;
    }
    s
}

/// `x is P` → `matches!(x, P)`。
fn convert_is(mut ts: Vec<T>) -> Vec<T> {
    loop {
        let Some(at) = ts.iter().enumerate().position(|(i, t)| t.is("is") && t.k == K::Id && i > 0 && !ts[i - 1].is(".") && !ts[i - 1].is("let") && !ts[i - 1].is("mut")) else { return ts };
        // 左辺の始まり。
        let mut d = 0i32;
        let mut st = at;
        while st > 0 {
            let p = &ts[st - 1];
            if p.k == K::Op {
                match p.s.as_str() {
                    ")" | "]" => d += 1,
                    "(" | "[" if d > 0 => d -= 1,
                    "(" | "[" | "{" | "}" if d == 0 => break,
                    "&&" | "||" | "," | "=" | "=>" | "==" | "!=" | "<" | ">" | "<=" | ">=" | ";" if d == 0 => break,
                    _ => {}
                }
            } else if p.k == K::Id && d == 0 && matches!(p.s.as_str(), "if" | "while" | "return" | "let" | "match" | "in" | "else") {
                break;
            }
            st -= 1;
            // 行頭の token を含めたら、次 (上) の行が `.` で始まる連鎖でなければ左辺はここまで。
            if ts[st].nl.is_some() && d == 0 && !ts[st].is(".") {
                break;
            }
        }
        // 行頭の token から始まるときは st が行頭。ここでの nl の判定は上で済ませた。
        // パターンの終わり。
        let mut d = 0i32;
        let mut en = at + 1;
        while en < ts.len() {
            let n = &ts[en];
            if en > at + 1 && n.nl.is_some() && d == 0 {
                break;
            }
            if n.k == K::Op {
                match n.s.as_str() {
                    "(" | "[" => d += 1,
                    ")" | "]" => {
                        if d == 0 {
                            break;
                        }
                        d -= 1;
                    }
                    "{" | "&&" | "||" | "," | "=>" | "=" | ";" | "}" if d == 0 => break,
                    _ => {}
                }
            }
            en += 1;
        }
        let nl = ts[st].nl;
        let sp = ts[st].sp;
        let mut rep: Vec<T> = vec![T::new("matches!", K::Id, sp), T::new("(", K::Op, false)];
        let mut lhs: Vec<T> = ts[st..at].to_vec();
        lhs[0].sp = false;
        lhs[0].nl = None;
        rep.extend(lhs);
        rep.push(T::new(",", K::Op, false));
        let mut pat: Vec<T> = ts[at + 1..en].to_vec();
        if let Some(p) = pat.first_mut() {
            p.sp = true;
            p.nl = None;
        }
        rep.extend(pat);
        rep.push(T::new(")", K::Op, false));
        rep[0].nl = nl;
        ts.splice(st..en, rep);
    }
}

/// `with [mut] x = e close f {` ... `}` → `{ #[with(close = f)] let [mut] x = e;` ... `}` (設計 3.1)。
/// `close` の式が 1 行で、行末の `{` が本体の始まりのときだけ (式に `{` を含む形は note に残す)。
fn convert_with(ts: Vec<T>, notes: &mut Vec<&'static str>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    let mut i = 0;
    while i < ts.len() {
        if ts[i].is("with") && ts[i].k == K::Id && out.last().map_or(true, |p| ts[i].nl.is_some() || p.is("{") || ((p.is("=") || p.is("=>")) && p.k == K::Op)) {
            let mut d = 0i32;
            let mut close = None;
            let mut j = i + 1;
            while j < ts.len() {
                let t = &ts[j];
                if t.k == K::Op {
                    match t.s.as_str() {
                        "(" | "[" | "{" => d += 1,
                        ")" | "]" | "}" => d -= 1,
                        _ => {}
                    }
                }
                if d == 0 && t.is("close") && t.k == K::Id {
                    close = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(c) = close {
                // 本体の `{`: `close` 式の中の if/match/else などが使う `{` を数えて飛ばした、深さ 0 の次の `{` (行末にあるもの)。
                let end = {
                    let (mut d, mut pend) = (0i32, 0i32);
                    let mut found = None;
                    for k in c + 1..ts.len() {
                        let t = &ts[k];
                        if t.k == K::Id && d == 0 && matches!(t.s.as_str(), "if" | "match" | "while" | "for" | "loop") {
                            pend += 1;
                        } else if t.k == K::Id && d == 0 && t.s == "else" && !ts.get(k + 1).is_some_and(|n| n.is("if")) {
                            pend += 1;
                        }
                        if t.k == K::Op {
                            match t.s.as_str() {
                                "{" if d == 0 && pend == 0 => {
                                    found = Some(k);
                                    break;
                                }
                                "{" if d == 0 => {
                                    pend -= 1;
                                    d += 1;
                                }
                                "(" | "[" | "{" => d += 1,
                                ")" | "]" | "}" => d -= 1,
                                _ => {}
                            }
                        }
                    }
                    found
                };
                if let Some(e) = end.filter(|&e| ts.get(e + 1).map_or(true, |n| n.nl.is_some())) {
                    let mut open = T::new("{", K::Op, ts[i].nl.is_none());
                    open.nl = ts[i].nl;
                    out.push(open);
                    let ind = ts[i].nl.unwrap_or(0) + 4;
                    let mk = |s: &str, k: K, sp: bool, nl: Option<usize>| {
                        let mut t = T::new(s, k, sp);
                        t.nl = nl;
                        t
                    };
                    out.extend([mk("#", K::Op, false, Some(ind)), mk("[", K::Op, false, None), mk("with", K::Id, false, None), mk("(", K::Op, false, None), mk("close", K::Id, false, None), mk("=", K::Op, true, None)]);
                    for (k, t) in ts[c + 1..e].iter().enumerate() {
                        let mut t = t.clone();
                        t.sp = k == 0 || t.sp;
                        // 複数行の初期化式 (構造体リテラルなど) は行の区切りを残す (`,` の補いに要る)。
                        if k == 0 {
                            t.nl = None;
                        }
                        out.push(t);
                    }
                    out.push(mk(")", K::Op, false, None));
                    out.push(mk("]", K::Op, false, None));
                    out.push(mk("let", K::Id, false, Some(ind)));
                    for (k, t) in ts[i + 1..c].iter().enumerate() {
                        let mut t = t.clone();
                        t.sp = k == 0 || t.sp;
                        // 複数行の初期化式 (構造体リテラルなど) は行の区切りを残す (`,` の補いに要る)。
                        if k == 0 {
                            t.nl = None;
                        }
                        out.push(t);
                    }
                    i = e + 1;
                    continue;
                }
            }
            notes.push("with");
        }
        out.push(ts[i].clone());
        i += 1;
    }
    out
}

/// `unsafe "分類" "理由" {` → `unsafe { safety!("分類", "理由");` (設計 3.1)。
fn convert_unsafe(ts: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    let mut i = 0;
    while i < ts.len() {
        if ts[i].is("unsafe") && ts[i].k == K::Id && ts.get(i + 1).is_some_and(|a| a.k == K::Str) && ts.get(i + 2).is_some_and(|b| b.k == K::Str) && ts.get(i + 3).is_some_and(|c| c.is("{")) {
            out.push(ts[i].clone());
            let mut b = ts[i + 3].clone();
            b.sp = true;
            out.push(b);
            out.push(T::new("safety!", K::Id, true));
            out.push(T::new("(", K::Op, false));
            let mut a = ts[i + 1].clone();
            a.sp = false;
            out.push(a);
            out.push(T::new(",", K::Op, false));
            let mut b2 = ts[i + 2].clone();
            b2.sp = true;
            out.push(b2);
            out.push(T::new(")", K::Op, false));
            out.push(T::new(";", K::Op, false));
            i += 4;
            continue;
        }
        out.push(ts[i].clone());
        i += 1;
    }
    out
}

/// `fn(a: T) -> R capture [..] {` → `|a: T| -> R {` (本体の `{` は Block と決めておく)。
/// capture の組み立て直し (設計 9.1) の逆: 全部 `move x` なら閉包の頭に `move` を付け、`&x`・`&mut x` (借りて取り込む) の名前は
/// 本体の値の位置の `*x` から `*` を外す (Rust の慣用の形)。借りと move が混ざった組は戻せないので `move` を付けず、`*` だけ外す。
fn convert_closures(ts: Vec<T>, notes: &mut Vec<&'static str>) -> Vec<T> {
    let mut ts = ts;
    let mut del = vec![false; ts.len()];
    let mut out: Vec<T> = vec![];
    let mut i = 0;
    while i < ts.len() {
        if del[i] {
            // 外した `*` の前の空白・改行は次の字句が引き継ぐ。
            if i + 1 < ts.len() {
                let (sp, nl) = (ts[i].sp, ts[i].nl);
                ts[i + 1].sp = sp;
                ts[i + 1].nl = nl;
            }
            i += 1;
            continue;
        }
        // `fn(..) -> R uses [..] panics X` は fn ポインタ型 (閉包の頭に `uses` は無い)。
        let is_fn_type = |c: usize| {
            // `)` の後ろを、`capture`・`{` (閉包の頭の終わり) か式・型の終わりまで読み、戻り値の中の fn ポインタ型の数より `uses` が多ければ型。
            let (mut j, mut d, mut fns, mut uses) = (c + 1, 0i32, 0usize, 0usize);
            while j < ts.len() {
                let t = &ts[j];
                if t.k == K::Op {
                    match t.s.as_str() {
                        "(" | "[" => d += 1,
                        ")" | "]" if d == 0 => break,
                        ")" | "]" => d -= 1,
                        "=" | "," | ";" | "{" if d == 0 => break,
                        _ => {}
                    }
                } else if t.k == K::Id && d == 0 {
                    match t.s.as_str() {
                        "capture" => break,
                        "fn" if ts.get(j + 1).is_some_and(|n| n.is("(")) => fns += 1,
                        "uses" => uses += 1,
                        _ => {}
                    }
                }
                j += 1;
            }
            uses > fns
        };
        if ts[i].is("fn") && ts.get(i + 1).is_some_and(|t| t.is("(")) {
            if let Some(c) = find_close(&ts, i + 1).filter(|&c| !is_fn_type(c)) {
                notes.push("closure");
                // capture の欄を先に読む。
                let (mut moves, mut borrows): (usize, Vec<String>) = (0, vec![]);
                let mut j = c + 1;
                while j < ts.len() && !ts[j].is("capture") && !ts[j].is("{") {
                    j += 1;
                }
                if ts.get(j).is_some_and(|t| t.is("capture")) {
                    if let Some(cc) = find_close(&ts, j + 1) {
                        let mut ent_start = true;
                        let mut kind_borrow = false;
                        for t in &ts[j + 2..cc] {
                            if t.is(",") {
                                ent_start = true;
                            } else if ent_start && t.is("&") {
                                kind_borrow = true;
                                ent_start = false;
                            } else if ent_start && t.is("move") {
                                kind_borrow = false;
                                moves += 1;
                                ent_start = false;
                            } else if t.k == K::Id && t.s != "mut" {
                                if kind_borrow {
                                    borrows.push(t.s.clone());
                                }
                                kind_borrow = false;
                            }
                        }
                        // 本体の `{ .. }` の値の位置の `*x` の `*` を外す印。
                        if !borrows.is_empty() && ts.get(cc + 1).is_some_and(|t| t.is("{")) {
                            let ob = cc + 1;
                            if let Some(cb) = find_close(&ts, ob) {
                                for k in ob + 1..cb {
                                    let p = &ts[k - 1];
                                    let prev_operand = matches!(p.k, K::Num | K::Str | K::Chr) || p.is(")") || p.is("]") || (p.k == K::Id && !matches!(p.s.as_str(), "return" | "in" | "if" | "match" | "else" | "while" | "let"));
                                    if ts[k].is("*") && !prev_operand && ts.get(k + 1).is_some_and(|n| n.k == K::Id && borrows.contains(&n.s)) {
                                        del[k] = true;
                                    }
                                }
                            }
                        }
                    }
                }
                let mut bar1 = T::new("|", K::Op, ts[i].sp);
                bar1.nl = ts[i].nl;
                if moves > 0 && borrows.is_empty() {
                    let mut mv = T::new("move", K::Id, ts[i].sp);
                    mv.nl = ts[i].nl;
                    out.push(mv);
                    bar1.nl = None;
                    bar1.sp = true;
                }
                out.push(bar1);
                out.extend(ts[i + 2..c].iter().cloned().map(|mut t| {
                    t.nl = None;
                    t
                }));
                out.push(T::new("|", K::Op, false));
                let mut j = c + 1;
                while j < ts.len() && !ts[j].is("capture") && !ts[j].is("{") {
                    out.push(ts[j].clone());
                    j += 1;
                }
                if ts.get(j).is_some_and(|t| t.is("capture")) {
                    if let Some(cc) = find_close(&ts, j + 1) {
                        j = cc + 1;
                    }
                }
                if let Some(b) = ts.get(j) {
                    let mut b = b.clone();
                    b.force = Some(Frame::Block);
                    b.sp = true;
                    out.push(b);
                    j += 1;
                }
                i = j;
                continue;
            }
        }
        out.push(ts[i].clone());
        i += 1;
    }
    out
}

fn unit_is_block_like(first: &[T]) -> bool {
    first.first().is_some_and(|t| t.k == K::Id && matches!(t.s.as_str(), "if" | "while" | "for" | "loop" | "match" | "unsafe" | "with")) || first.first().is_some_and(|t| t.is("{"))
}

/// 行ごとの文末 (`;` と `,`) を足す。`ts` は本体の全字句 (行頭に `nl` を持つ)。
fn terminators(ts: Vec<T>) -> Vec<T> {
    // 行に分ける。
    let mut lines: Vec<Vec<T>> = vec![];
    for t in ts {
        if t.nl.is_some() || lines.is_empty() {
            lines.push(vec![]);
        }
        lines.last_mut().unwrap().push(t);
    }
    struct Fr {
        kind: Frame,
        base: i32,
        in_unit: bool,
        let_unit: bool,
        block_like: bool,
        start: usize,
    }
    let mut stack = vec![Fr { kind: Frame::Block, base: 0, in_unit: false, let_unit: false, block_like: false, start: 0 }];
    let mut paren = 0i32;
    // 見た `match`・`if` などの語と、その時の括弧の深さ。同じ深さで次に開く `{` の種類になる (語と `{` が別の行でも効く)。
    let mut pending: Vec<(usize, i32, Frame)> = vec![];
    let n = lines.len();
    let mut adds: Vec<Option<&'static str>> = vec![None; n];
    for li in 0..n {
        let line = lines[li].clone();
        if line[0].k == K::Cmt {
            continue;
        }
        // 次の行は、コメントの行を飛ばして見る。
        let nxt = (li + 1..n).find(|&j| lines[j][0].k != K::Cmt);
        let next_cont = nxt.is_some_and(|j| lines[j][0].is(".") || lines[j][0].is("else"));
        let next_close = nxt.map_or(true, |j| lines[j][0].is("}"));
        let mut idx = 0;
        // 行頭の `}` は直前に開いた枠を閉じる (親の文の続き)。
        if !line[0].is("}") && !stack.last().unwrap().in_unit {
            let top = stack.last_mut().unwrap();
            top.in_unit = true;
            top.let_unit = line[0].is("let");
            top.block_like = unit_is_block_like(&line);
            top.start = li;
        }
        while idx < line.len() {
            let t = &line[idx];
            if t.k == K::Op {
                match t.s.as_str() {
                    "(" | "[" => paren += 1,
                    ")" | "]" => paren -= 1,
                    "{" => {
                        // `if let P {` の `P {` が構造体パターンか (その行の `let` の後に `=` がまだ無く、直前が大文字始まりの名前)。
                        let pat_brace = {
                            let lt = line[..idx].iter().rposition(|x| x.k == K::Id && x.s == "let");
                            lt.is_some_and(|l| line[l + 1..idx].iter().all(|x| !(x.k == K::Op && x.s == "=")))
                                && idx > 0
                                && line[idx - 1].k == K::Id
                                && upper(line[idx - 1].s.rsplit("::").next().unwrap_or(&line[idx - 1].s))
                                && pending.last().is_some_and(|(d, _, _)| *d == stack.len())
                        };
                        let pend = if pat_brace && t.force.is_none() { None } else { pending.iter().rposition(|(d, p, _)| *d == stack.len() && *p == paren).map(|pos| {
                            let k = pending[pos].2;
                            pending.truncate(pos);
                            k
                        }) };
                        let kind = t.force.or(pend).or(if pat_brace { Some(Frame::Struct) } else { None }).unwrap_or_else(|| {
                            let before = &line[..idx];
                            // その行の `{` より前に if/while/for/match/else/loop があればその種類。
                            let kw = before.iter().rev().find(|x| x.k == K::Id && matches!(x.s.as_str(), "match" | "if" | "while" | "for" | "loop" | "else" | "unsafe"));
                            match kw {
                                Some(k) if k.s == "match" => Frame::Match,
                                Some(_) => Frame::Block,
                                None if before.last().is_some_and(|p| p.k == K::Id && upper(p.s.rsplit("::").next().unwrap_or(&p.s)) || p.is(">")) => Frame::Struct,
                                None => Frame::Block,
                            }
                        });
                        stack.push(Fr { kind, base: paren, in_unit: false, let_unit: false, block_like: false, start: li });
                    }
                    "}" => {
                        if stack.len() > 1 {
                            stack.pop();
                        }
                    }
                    _ => {}
                }
            }
            if t.k == K::Id && matches!(t.s.as_str(), "match" | "if" | "while" | "for" | "loop" | "else" | "unsafe") && !(idx > 0 && (line[idx - 1].is(".") || line[idx - 1].is("::"))) {
                pending.push((stack.len(), paren, if t.s == "match" { Frame::Match } else { Frame::Block }));
            }
            idx += 1;
        }
        // 行末で文が終わるか。
        let last = line.last().unwrap();
        let depth = stack.len();
        let top = stack.last_mut().unwrap();
        let cont_tail = last.k == K::Op && matches!(last.s.as_str(), "=" | "&&" | "||" | "+" | "-" | "*" | "/" | "%" | "(" | "[" | "{" | "," | "=>" | "." | "|" | "&" | "^" | "->") && !(last.is(",") && top.kind != Frame::Block && paren == top.base);
        let opens = last.is("{") || last.is("(") || last.is("[");
        if top.in_unit && paren == top.base && !next_cont && !(opens || (cont_tail && !last.is(","))) {
            let tail = next_close;
            let ends_block = last.is("}");
            let attr_line = lines[top.start][0].is("#") && last.is("]");
            adds[li] = match top.kind {
                Frame::Block if attr_line => None,
                Frame::Block => {
                    if tail && !top.let_unit {
                        None
                    } else if top.let_unit || !(top.block_like && ends_block) {
                        Some(";")
                    } else {
                        None
                    }
                }
                Frame::Match | Frame::Struct => {
                    if last.is(",") { None } else { Some(",") }
                }
            };
            top.in_unit = false;
            pending.retain(|(d, _, _)| *d != depth);
        }
        let _ = top.start;
    }
    let mut out = vec![];
    for (li, mut line) in lines.into_iter().enumerate() {
        if let Some(a) = adds[li] {
            line.push(T::new(a, K::Op, false));
        }
        out.extend(line);
    }
    out
}

impl Rev<'_> {
    fn body_text(&mut self, body: &[String], params: &[String], base: usize) -> String {
        let text = body.join("\n");
        let toks = lex(&text);
        let locals = local_names(params, &toks);

        let toks = convert_with(toks, &mut self.notes);
        let toks = convert_unsafe(toks);
        let toks = convert_closures(toks, &mut self.notes);
        let toks = self.paths(toks, &locals);
        let toks = convert_is(toks);
        let toks = terminators(toks);
        render(&toks, base)
    }

    fn generics_text(&self, g: &[Vec<T>]) -> String {
        if g.is_empty() {
            return String::new();
        }
        let ps: Vec<String> = g.iter().map(|p| self.type_text(p)).collect();
        format!("<{}>", ps.join(", "))
    }

    /// 持ち主の型の名前 (今のモジュールの接頭辞を外したもの) と、メソッド名。
    fn split_owner(&self, fqn: &str) -> Result<(Option<String>, String), String> {
        let segs: Vec<&str> = fqn.split('.').collect();
        let m = &self.module;
        if segs.len() <= m.len() || segs[..m.len()].iter().zip(m.iter()).any(|(a, b)| a != b) {
            return Err(format!("`{}` は今のモジュール `{}` の名前でない", fqn, m.join(".")));
        }
        let rest = &segs[m.len()..];
        match rest {
            [name] => Ok((None, name.to_string())),
            [ty, name] if upper(ty) || PRIM_TYPES.contains(ty) => Ok((Some(ty.to_string()), name.to_string())),
            _ => Err(format!("`{}` の形が (モジュール).(型).名前 でない", fqn)),
        }
    }
}

fn bare_name(p: &[T]) -> String {
    p.first().map(|t| t.s.clone()).unwrap_or_default()
}

pub fn reverse(src: &str, module: &str, roots: &HashSet<String>) -> Result<(String, Vec<&'static str>), String> {
    reverse_keep(src, module, roots, &HashSet::new())
}

/// `keep` の関数 (FQN) は、効果変数でなくても uses・panics を属性に残す。
pub fn reverse_keep(src: &str, module: &str, roots: &HashSet<String>, keep: &HashSet<String>) -> Result<(String, Vec<&'static str>), String> {
    let items = parse_items(src)?;
    let mut roots = roots.clone();
    roots.extend(["core", "alloc", "std"].map(String::from));
    if let Some(f) = module.split('.').next() {
        roots.insert(f.to_string());
    }
    let mut std_imports = vec![];
    for it in &items {
        if let Item::Import(p) = it {
            let last = p.rsplit('.').next().unwrap_or(p).to_string();
            let _ = &mut std_imports;
            roots.insert(last);
        }
    }
    let mut rv = Rev { module: module.split('.').map(String::from).collect(), roots: &roots, std_imports, notes: vec![], keep_effects: keep.clone(), own_items: HashSet::new() };
    for it in &items {
        let fq = match it {
            Item::Fn(f) => Some(f.fqn.clone()),
            Item::Type(t) => Some(t.name.clone()),
            Item::Trait(t) => Some(t.name.clone()),
            _ => None,
        };
        if let Some(q) = fq {
            if let Some(n) = q.strip_prefix(&format!("{}.", module)) {
                rv.own_items.insert(n.to_string());
            }
        }
    }
    // 型の総称の個数 (impl の型引数を決める)。
    let mut arity: Vec<(String, Vec<String>)> = vec![];
    for it in &items {
        if let Item::Type(t) = it {
            let short = t.name.rsplit('.').next().unwrap_or(&t.name).to_string();
            arity.push((short, gparam_names(&t.generics)));
        }
    }
    // impl 行 (トレイト参照・型) と、それに属する fn の数。
    let impl_lines: Vec<&Vec<T>> = items.iter().filter_map(|i| if let Item::ImplLine(l) = i { Some(l) } else { None }).collect();
    struct Group {
        generics: Vec<Vec<T>>,
        tr: Option<String>,
        ty: String,
        members: Vec<usize>,
    }
    let mut groups: Vec<Group> = vec![];
    let mut fn_group: Vec<Option<usize>> = vec![None; items.len()];
    let mut line_group: Vec<Option<usize>> = vec![None; items.len()];
    // impl 行の解析: `impl[G] Tr<..> for Ty`。
    let parse_impl = |l: &Vec<T>, rv: &Rev| -> Result<(Vec<Vec<T>>, String, String), String> {
        let mut k = 1;
        let mut g = vec![];
        if l.get(k).is_some_and(|t| t.is("[")) {
            let c = find_close(l, k).ok_or("impl の `]` が無い")?;
            g = split_top(&l[k + 1..c], ",");
            k = c + 1;
        }
        let f = (k..l.len()).find(|&j| l[j].is("for") && l[j].k == K::Id).ok_or("impl に `for` が無い")?;
        Ok((g, rv.type_text(&l[k..f]), rv.type_text(&l[f + 1..])))
    };
    let _ = impl_lines;
    let mut by_key: Vec<(String, String, usize)> = vec![]; // (トレイト, 型, 群)
    for (idx, it) in items.iter().enumerate() {
        match it {
            Item::ImplLine(l) => {
                let (g, tr, ty) = parse_impl(l, &rv)?;
                by_key.push((tr.clone(), ty.clone(), groups.len()));
                line_group[idx] = Some(groups.len());
                groups.push(Group { generics: g, tr: Some(tr), ty, members: vec![] });
            }
            Item::Fn(f) => {
                let tr = f.impls.as_ref().map(|t| rv.type_text(t));
                let key = tr.clone().unwrap_or_default();
                let owner = match rv.split_owner(&f.fqn) {
                    Ok((o, _)) => o,
                    Err(e) => {
                        // 名前が (モジュール).(型).名前 の形でない impl のメソッド (`std.json.ToJson.bool.to_json`): 同じトレイトの直近の impl 行の群に入れ、
                        // FQN は `#[fqn("..")]` で残す。
                        let Some(gi) = by_key.iter().rev().find(|(t, _, _)| !key.is_empty() && *t == key).map(|x| x.2) else { return Err(e) };
                        groups[gi].members.push(idx);
                        fn_group[idx] = Some(gi);
                        continue;
                    }
                };
                let Some(owner) = owner else { continue };
                let found = by_key.iter().find(|(t, ty, _)| *t == key && ty.split('<').next() == Some(owner.as_str())).map(|x| x.2);
                let gi = match found {
                    Some(g) => g,
                    None => {
                        // impl 行が無い: 固有の impl か、行の無いトレイト impl。
                        let names = arity.iter().find(|(n, _)| *n == owner).map(|(_, v)| v.clone()).unwrap_or_default();
                        let ty = if names.is_empty() { owner.clone() } else { format!("{}<{}>", owner, names.join(", ")) };
                        let gs: Vec<Vec<T>> = f.generics.iter().take(names.len()).cloned().collect();
                        by_key.push((key.clone(), ty.clone(), groups.len()));
                        groups.push(Group { generics: gs, tr, ty, members: vec![] });
                        groups.len() - 1
                    }
                };
                groups[gi].members.push(idx);
                fn_group[idx] = Some(gi);
            }
            _ => {}
        }
    }
    let mut emitted = vec![false; groups.len()];
    let mut out: Vec<String> = vec![];
    let mut imports = vec![];
    let mut mdoc: Vec<String> = vec![];
    let _ = &mut mdoc;
    for (idx, it) in items.iter().enumerate() {
        match it {
            Item::Import(p) => {
                if matches!(p.split('.').next(), Some("std" | "core" | "alloc")) {
                    imports.push(format!("use {};", p.replace('.', "::")));
                } else {
                    imports.push(format!("use crate::{};", p.replace('.', "::")));
                }
            }
            Item::Const { kw, line, lead } => {
                let l = &line[kw.len() + 1..];
                let mut ts = lex(l);
                let public = ts.last().is_some_and(|t| t.is("pub")) && ts.len() > 1;
                if public {
                    ts.pop();
                }
                // `NAME: T = expr` の NAME は FQN。
                let eq = ts.iter().position(|t| t.is("=")).ok_or("const に `=` が無い")?;
                let colon = ts.iter().position(|t| t.is(":")).ok_or("const に `:` が無い")?;
                let name_fqn = flat(&ts[..colon]).replace(' ', "");
                let name = name_fqn.strip_prefix(&format!("{}.", module)).unwrap_or(&name_fqn).to_string();
                let ty = rv.type_text(&ts[colon + 1..eq]);
                let expr_ts = rv.paths(ts[eq + 1..].to_vec(), &HashSet::new());
                let expr_ts = convert_is(expr_ts);
                let mut es = render(&expr_ts, 0);
                es = es.trim_start().to_string();
                out.push(format!("{}{}{} {}: {} = {};", lead.join("\n") + if lead.is_empty() { "" } else { "\n" }, if public { "pub " } else { "" }, kw, name, ty, es));
            }
            Item::Type(t) => {
                let short = t.name.strip_prefix(&format!("{}.", module)).unwrap_or(&t.name).to_string();
                let mut s = String::new();
                for l in &t.lead {
                    s.push_str(l);
                    s.push('\n');
                }
                if t.repr_c {
                    s.push_str("#[repr(C)]\n");
                }
                if let Some(d) = &t.derive {
                    s.push_str(&format!("#[derive({})]\n", d));
                }
                if t.linear {
                    s.push_str("#[linear]\n");
                }
                if t.keyword == "distinct" {
                    if let Some(r) = t.lines.get(1) {
                        s.push_str(&format!("#[range({})]\n", r));
                    }
                    s.push_str(&format!("{}struct {}({});", if t.public { "pub " } else { "" }, short, t.lines[0]));
                    out.push(s);
                    continue;
                }
                s.push_str(&format!("{}{} {}{} {{\n", if t.public { "pub " } else { "" }, t.keyword, short, rv.generics_text(&t.generics)));
                let mut in_blk = false;
                for l in &t.lines {
                    let mut ts = lex(l);
                    // 名前つきの欄の列挙子 (C4): `Rect {` ... `}` を Rust の `Rect { w: u32, .. },` に。
                    if t.keyword == "enum" {
                        if in_blk && l == "}" {
                            in_blk = false;
                            s.push_str("    },\n");
                            continue;
                        } else if in_blk {
                            let colon = ts.iter().position(|x| x.is(":")).ok_or("欄に `:` が無い")?;
                            s.push_str(&format!("        {}: {},\n", flat(&ts[..colon]), rv.type_text(&ts[colon + 1..])));
                            continue;
                        } else if l.ends_with(" {") {
                            in_blk = true;
                            s.push_str(&format!("    {} {{\n", l.trim_end_matches(" {")));
                            continue;
                        }
                    }
                    if t.keyword == "struct" {
                        let public = ts.last().is_some_and(|x| x.is("pub")) && ts.len() > 2;
                        if public {
                            ts.pop();
                        }
                        let colon = ts.iter().position(|x| x.is(":")).ok_or("欄に `:` が無い")?;
                        s.push_str(&format!("    {}{}: {},\n", if public { "pub " } else { "" }, flat(&ts[..colon]), rv.type_text(&ts[colon + 1..])));
                    } else {
                        s.push_str(&format!("    {},\n", rv.type_text(&ts)));
                    }
                }
                s.push('}');
                out.push(s);
            }
            Item::Trait(t) => {
                let short = t.name.strip_prefix(&format!("{}.", module)).unwrap_or(&t.name).to_string();
                let req = if t.requires.is_empty() { String::new() } else { format!(": {}", t.requires.iter().map(|r| rv.type_text(r)).collect::<Vec<_>>().join(" + ")) };
                let mut s = format!("{}{}trait {}{}{} {{\n", t.lead.join("\n"), if t.public { "pub " } else { "" }, short, rv.generics_text(&t.generics), req);
                for f in &t.fns {
                    let mut attrs = String::new();
                    if let Some(u) = &f.uses {
                        if !u.is_empty() {
                            attrs.push_str(&format!("    #[uses({})]\n", u.iter().map(|x| x.replace('.', "::")).collect::<Vec<_>>().join(", ")));
                        }
                    }
                    if let Some(p) = &f.panics {
                        if p != "never" {
                            attrs.push_str(&format!("    #[panics({})]\n", p));
                        }
                    }
                    let (head, _) = rv.fn_sig(f, Some("Self"), &f.fqn)?;
                    s.push_str(&format!("{}    {};\n", attrs, head));
                }
                s.push('}');
                out.push(s);
            }
            Item::ImplLine(_) => {
                // メソッドの無いトレイトの impl だけここで出す (メソッドがあれば最初の fn の所で出す)。
                if let Some(gi) = line_group[idx] {
                    if groups[gi].members.is_empty() {
                        let g = &groups[gi];
                        out.push(format!("impl{} {} for {} {{}}", rv.generics_text(&g.generics), g.tr.clone().unwrap_or_default(), g.ty));
                    }
                }
            }
            Item::Fn(f) => {
                if let Some(gi) = fn_group[idx] {
                    if emitted[gi] {
                        continue;
                    }
                    emitted[gi] = true;
                    let g = &groups[gi];
                    let mut s = String::new();
                    let hdr = match &g.tr {
                        Some(t) if !t.is_empty() => format!("impl{} {} for {} {{\n", rv.generics_text(&g.generics), t, g.ty),
                        _ => format!("impl{} {} {{\n", rv.generics_text(&g.generics), g.ty),
                    };
                    s.push_str(&hdr);
                    let n_outer = g.generics.len();
                    for (k, m) in g.members.iter().enumerate() {
                        let Item::Fn(mf) = &items[*m] else { continue };
                        s.push_str(&rv.fn_item(mf, Some(&g.ty), n_outer, 1)?);
                        s.push('\n');
                        if k + 1 < g.members.len() {
                            s.push('\n');
                        }
                    }
                    s.push('}');
                    out.push(s);
                } else {
                    out.push(rv.fn_item(f, None, 0, 0)?);
                }
            }
            Item::Extern(f) => {
                let (_, short) = rv.split_owner(&f.fqn)?;
                let (head, _) = rv.fn_sig(f, None, &short)?;
                let mut s = f.lead.join("\n") + if f.lead.is_empty() { "" } else { "\n" };
                s.push_str("extern \"C\" {\n");
                if let Some(u) = &f.uses {
                    s.push_str(&format!("    #[uses({})]\n", u.iter().map(|x| x.replace('.', "::")).collect::<Vec<_>>().join(", ")));
                }
                if let Some(p) = &f.panics {
                    s.push_str(&format!("    #[panics({})]\n", p));
                }
                if let Some(l) = &f.link {
                    s.push_str(&format!("    #[link_name = {}]\n", l));
                }
                s.push_str(&format!("    {};\n}}", head));
                out.push(s);
            }
            Item::Test(name, body, lead) => {
                let rest = name.strip_prefix(&format!("{}.", module)).ok_or(format!("test `{}` は今のモジュールの名前でない", name))?;
                let segs: Vec<&str> = rest.split('.').collect();
                let last = segs.last().unwrap();
                let (attr, fname) = if segs.len() == 1 {
                    ("#[test]".to_string(), last.to_string())
                } else {
                    let tgt = format!("crate::{}::{}", module.replace('.', "::"), segs[..segs.len() - 1].join("::"));
                    let Some(fname) = last.strip_prefix("test_") else {
                        rv.notes.push("test_name");
                        continue;
                    };
                    // 残りが数字で始まる (`test_99999`) と識別子にならないので、`test_` を残す (写すとき `test_` で始まれば足さない)。
                    let fname = if fname.starts_with(|c: char| c.is_ascii_digit()) { last } else { fname };
                    (format!("#[test({})]", tgt), fname.to_string())
                };
                let b = rv.body_text(body, &[], 4);
                out.push(format!("{}{}\nfn {}() {{\n{}\n}}", lead.join("\n") + if lead.is_empty() { "" } else { "\n" }, attr, fname, b));
            }
        }
    }
    let mut res = String::new();
    if !imports.is_empty() {
        res.push_str(&imports.join("\n"));
        res.push_str("\n\n");
    }
    res.push_str(&out.join("\n\n"));
    res.push('\n');
    Ok((res, rv.notes))
}

impl Rev<'_> {
    /// `fn name<G>(params) -> R` (属性・本体なし)。`owner` が Some なら持ち主の型 (self の簡約に使う)。
    fn fn_sig(&mut self, f: &FnItem, owner: Option<&str>, short: &str) -> Result<(String, Vec<String>), String> {
        self.fn_sig_outer(f, owner, short, 0)
    }

    fn fn_sig_outer(&mut self, f: &FnItem, owner: Option<&str>, short: &str, n_outer: usize) -> Result<(String, Vec<String>), String> {
        let name = short.rsplit('.').next().unwrap_or(short);
        let name = if name == "gen" { "r#gen" } else { name };
        let g: Vec<Vec<T>> = f.generics.iter().skip(n_outer).cloned().collect();
        let mut ps = vec![];
        let mut names = vec![];
        for p in &f.params {
            let colon = p.iter().position(|t| t.is(":")).ok_or("引数に `:` が無い")?;
            let pn = flat(&p[..colon]);
            let ty = self.type_text(&p[colon + 1..]);
            if pn == "self" {
                let o = owner.unwrap_or("Self");
                // 持ち主の型の中で `Self` と書いた形は、`self: &Self` のまま残す (`&self` は持ち主の型の名前に写る)。
                let literal_self = owner.is_some_and(|o| o != "Self") && matches!(ty.as_str(), "Self" | "&Self" | "&mut Self");
                let simple = if literal_self {
                    None
                } else if ty == o || ty == "Self" {
                    Some("self".to_string())
                } else if ty == format!("&{}", o) || ty == "&Self" {
                    Some("&self".to_string())
                } else if ty == format!("&mut {}", o) || ty == "&mut Self" {
                    Some("&mut self".to_string())
                } else {
                    None
                };
                ps.push(simple.unwrap_or(format!("self: {}", ty)));
            } else {
                names.push(pn.clone());
                ps.push(format!("{}: {}", pn, ty));
            }
        }
        let ret = self.type_text(&f.ret);
        let ret = if ret == "()" { String::new() } else { format!(" -> {}", ret) };
        Ok((format!("fn {}{}({}){}", name, self.generics_text(&g), ps.join(", "), ret), names))
    }

    fn fn_item(&mut self, f: &FnItem, owner_ty: Option<&str>, n_outer: usize, depth: usize) -> Result<String, String> {
        let pad = "    ".repeat(depth);
        let short = match self.split_owner(&f.fqn) {
            Ok((_, s)) => s,
            Err(_) => f.fqn.rsplit('.').next().unwrap_or(&f.fqn).to_string(),
        };
        let (head, mut names) = self.fn_sig_outer(f, owner_ty, &short, n_outer)?;
        let mut s = String::new();
        for l in &f.lead {
            s.push_str(&format!("{}{}\n", pad, l));
        }
        // impl のメソッドの FQN が (持ち主の型).名前 でなければ `#[fqn("..")]` で残す (写し直しの既定の名前と比べる)。
        if let Some(o) = owner_ty.filter(|o| *o != "Self") {
            let base = o.split('<').next().unwrap_or(o);
            let q = if base.contains("::") { base.replace("::", ".") } else { format!("{}.{}", self.module.join("."), base) };
            if f.fqn != format!("{}.{}", q, short) {
                s.push_str(&format!("{}#[fqn({:?})]\n", pad, f.fqn));
            }
        }
        // 効果変数 (`uses [E] panics P`) は推論で戻らないので `#[uses(..)]`・`#[panics(..)]` に残す (設計 9.1 の表)。
        let uses_var = f.uses.as_ref().is_some_and(|u| u.iter().any(|x| x.starts_with(|c: char| c.is_ascii_uppercase()) && !x.contains('.')));
        let panics_var = f.panics.as_ref().is_some_and(|p| p != "never" && p != "may");
        if uses_var || panics_var || self.keep_effects.contains(&f.fqn) {
            if let (Some(u), Some(p)) = (&f.uses, &f.panics) {
                s.push_str(&format!("{}#[uses({})]\n{}#[panics({})]\n", pad, u.iter().map(|x| x.replace('.', "::")).collect::<Vec<_>>().join(", "), pad, p));
            }
        }
        if let Some(st) = &f.stack {
            s.push_str(&format!("{}#[stack({})]\n", pad, st));
        }
        if let Some(d) = &f.depth {
            s.push_str(&format!("{}#[depth({})]\n", pad, d));
        }
        if let Some(h) = &f.heap {
            s.push_str(&format!("{}#[heap({})]\n", pad, h));
        }
        for (kw, e) in &f.contracts {
            s.push_str(&format!("{}#[{}({})]\n", pad, kw, e));
        }
        s.push_str(&format!("{}{}{}{} {{\n", pad, if f.public { "pub " } else { "" }, if f.is_const { "const " } else { "" }, head));
        names.push("self".into());
        s.push_str(&self.body_text(&f.body, &names, depth * 4));
        s.push_str(&format!("\n{}}}", pad));
        Ok(s)
    }
}

/// 隠しの入口 `ksn ksnr-reverse <file.ksn> <module|-> [--roots a,b,c]`: `.ksnr` を標準出力へ。
/// `module` が `-` なら字面から推す。標準エラーに `module M` と `note <印>` を出す。
pub fn cmd(args: &[String]) -> i32 {
    let (Some(path), Some(module)) = (args.first(), args.get(1)) else {
        eprintln!("使い方: ksn ksnr-reverse <file.ksn> <module|-> [--roots a,b,c]");
        return 2;
    };
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {}", path, e);
            return 2;
        }
    };
    let module = if module == "-" {
        match infer_module(&src) {
            Some(m) => m,
            None => {
                eprintln!("error: モジュールを推せない");
                return 1;
            }
        }
    } else {
        module.clone()
    };
    let roots: HashSet<String> = args.iter().position(|a| a == "--roots").and_then(|i| args.get(i + 1)).map(|r| r.split(',').map(String::from).collect()).unwrap_or_default();
    // `--effects a.f,a.g`: 推論で戻らない関数の宣言を属性に残す (tests/ksnr_roundtrip.py の 2 周目)。
    let keep: HashSet<String> = args.iter().position(|a| a == "--effects").and_then(|i| args.get(i + 1)).map(|r| r.split(',').map(String::from).collect()).unwrap_or_default();
    match reverse_keep(&src, &module, &roots, &keep) {
        Ok((s, notes)) => {
            print!("{}", s);
            eprintln!("module {}", module);
            let mut seen = HashSet::new();
            for n in notes {
                if seen.insert(n) {
                    eprintln!("note {}", n);
                }
            }
            0
        }
        Err(e) => {
            eprintln!("module {}", module);
            eprintln!("error: {}", e);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev(src: &str, module: &str) -> String {
        let roots: HashSet<String> = ["demo", "shape", "std", "core", "alloc"].iter().map(|s| s.to_string()).collect();
        reverse(src, module, &roots).unwrap().0
    }

    #[test]
    fn items_and_paths() {
        let r = rev("import demo.shape\n\ntype demo.C derive [Debug] pub\n    n: u32 pub\nend demo.C\n\nfn demo.C.bump(self: &mut demo.C) -> () uses [] panics never pub\n    self.n = self.n.wrapping_add(1u32)\nend demo.C.bump\n\nfn demo.f(x: &demo.C) -> u32 uses [] panics never stack 64\n    shape.area(demo.g(x.n))\nend demo.f\n", "demo");
        assert!(r.starts_with("use crate::demo::shape;"), "{}", r);
        assert!(r.contains("#[derive(Debug)]\npub struct C {\n    pub n: u32,\n}"), "{}", r);
        assert!(r.contains("impl C {\n    pub fn bump(&mut self) {\n        self.n = self.n.wrapping_add(1u32)\n    }\n}"), "{}", r);
        assert!(r.contains("#[stack(64)]\nfn f(x: &C) -> u32 {\n    shape::area(g(x.n))\n}"), "{}", r);
    }

    #[test]
    fn statements_get_terminators() {
        let r = rev("fn t.f(o: Option<u32>) -> u32 uses [] panics never\n    let a = 1u32\n    let b = match o {\n        Some(n) => n\n        None => 0u32\n    }\n    if a == b {\n        return a\n    }\n    a.wrapping_add(b)\nend t.f\n", "t");
        assert!(r.contains("let a = 1u32;\n    let b = match o {\n        Some(n) => n,\n        None => 0u32,\n    };\n    if a == b {\n        return a\n    }\n    a.wrapping_add(b)\n}"), "{}", r);
    }

    #[test]
    fn is_becomes_matches_and_struct_fields_get_commas() {
        let r = rev("fn t.f(o: Option<u32>) -> t.P uses [] panics never\n    if o is Some(_) && o is Some(1u32) {\n        return t.P {\n            a: 1u32\n            b: 2u32\n        }\n    }\n    t.P {\n        a: 0u32\n        b: 0u32\n    }\nend t.f\n", "t");
        assert!(r.contains("if matches!(o, Some(_)) && matches!(o, Some(1u32)) {"), "{}", r);
        assert!(r.contains("return P {\n            a: 1u32,\n            b: 2u32,\n        }\n"), "{}", r);
    }

    #[test]
    fn closure_with_and_unsafe_forms() {
        let r = rev("fn t.f(p: *const u32) -> u32 uses [] panics may\n    let g = fn(a: u32) -> u32 capture [] {\n        a\n    }\n    with mut x = open(1u32) close core.mem.drop(x) {\n        use_it(&mut x)\n    }\n    unsafe \"ptr\" \"p is valid\" {\n        core.ptr.read(p)\n    }\nend t.f\n", "t");
        assert!(r.contains("let g = |a: u32| -> u32 {\n        a\n    };"), "{}", r);
        assert!(r.contains("{\n        #[with(close = core::mem::drop(x))]\n        let mut x = open(1u32);\n        use_it(&mut x)\n    }"), "{}", r);
        assert!(r.contains("unsafe { safety!(\"ptr\", \"p is valid\");\n        core::ptr::read(p)\n    }"), "{}", r);
    }

    #[test]
    fn fn_pointer_type_with_effects_becomes_fn_t_macro() {
        let r = rev("fn t.f(g: fn(u32) -> u32 uses [io.console] panics never, n: u32) -> u32 uses [] panics never\n    g(n)\nend t.f\n", "t");
        assert!(r.contains("g: fn_t!(fn(u32) -> u32, uses![io::console], never), n: u32"), "{}", r);
    }

    #[test]
    fn closure_capture_is_dropped_into_idiom() {
        // 借りて取り込む閉包: 値の位置の `*x` から `*` を外す (`*total = ..` は `total = ..`)。move の閉包は `move` を付ける。
        let r = rev("fn t.f(k: u32) -> u32 uses [] panics never\n    let mut total = 0u32\n    let g = fn(n: u32) -> u32 capture [&k, &mut total] {\n        *total = total.wrapping_add(n)\n        k.wrapping_add(*total)\n    }\n    let h = fn(n: u32) -> u32 capture [move k] {\n        n\n    }\n    g(1u32)\nend t.f\n", "t");
        assert!(r.contains("total = total.wrapping_add(n);") && r.contains("k.wrapping_add(total)"), "{}", r);
        assert!(r.contains("let h = move |n: u32| -> u32 {"), "{}", r);
    }

    #[test]
    fn tests_and_trait_impls() {
        let r = rev("trait demo.Shape pub\n    fn area(self: &Self) -> u32 uses [] panics never\nend demo.Shape\n\ntype demo.R\n    w: u32\nend demo.R\n\nimpl demo.Shape for demo.R\nfn demo.R.area(self: &demo.R) -> u32 uses [] panics never impls demo.Shape\n    self.w\nend demo.R.area\n\ntest demo.R.area.test_one\n    core.check.eq(1u32, 1u32)\nend demo.R.area.test_one\n", "demo");
        assert!(r.contains("pub trait Shape {\n    fn area(&self) -> u32;\n}"), "{}", r);
        assert!(r.contains("impl Shape for R {\n    fn area(&self) -> u32 {\n        self.w\n    }\n}"), "{}", r);
        assert!(r.contains("#[test(crate::demo::R::area)]\nfn one() {"), "{}", r);
    }

    #[test]
    fn dyn_with_plus_and_effect_args() {
        let r = rev("fn t.f(h: &dyn core.hash.Hash + 'static, g: &H<[io.console], never>) -> () uses [] panics never\n    core.mem.drop(h)\nend t.f\n", "t");
        assert!(r.contains("h: &(dyn core::hash::Hash + 'static)") && r.contains("g: &H<uses![io::console], never>"), "{}", r);
    }

    #[test]
    fn extern_lines_become_blocks() {
        let r = rev("extern t.get(win: *mut u8) -> u64 uses [io.display] panics never link \"lib:sym\"\n", "t");
        assert!(r.contains("extern \"C\" {\n    #[uses(io::display)]\n    #[panics(never)]\n    #[link_name = \"lib:sym\"]\n    fn get(win: *mut u8) -> u64;\n}"), "{}", r);
    }

    #[test]
    fn match_scrutinee_over_lines_and_with_initializer() {
        let r = rev("fn t.f() -> u32 uses [] panics never\n    match g(fn() -> u32 capture [] {\n        1u32\n    }) {\n        Ok(h) => h\n        Err(_) => 0u32\n    }\nend t.f\n", "t");
        assert!(r.contains("Ok(h) => h,"), "{}", r);
        let r = rev("fn t.f() -> u32 uses [] panics never\n    let h = with mut o = a() close core.mem.drop(o) {\n        b(&mut o)\n    }\n    h\nend t.f\n", "t");
        assert!(r.contains("let h = {\n") && r.contains("#[with(close = core::mem::drop(o))]\n") && r.contains("let mut o = a();"), "{}", r);
    }

    #[test]
    fn test_only_file_infers_module() {
        assert_eq!(infer_module("test bench.fib.test_big\n    1\nend bench.fib.test_big\n").as_deref(), Some("bench"));
    }
}
