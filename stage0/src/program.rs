//! 構造化した定義 (Def) と定義表 (Program)。Python 参照実装の Def / Interp(add_def, resolve_global) に対応する。

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::contract;
use crate::defs;
use crate::parser;
use crate::lexer;
use crate::parser::{parse_body, Parser, V};

pub type R<T> = Result<T, String>;

#[derive(Debug, Clone, Default)]
pub struct Def {
    pub kw: String,
    pub name: String,
    pub line: usize,
    pub end_line: usize,
    pub file: String,
    pub module: String,
    pub header: String,
    /// (種別, 名前, 境界)。種別は type / uses / panics / const / life
    pub generics: Vec<(String, String, V)>,
    pub params: Vec<(String, V)>,
    pub ret: V,
    /// `const fn` (コンパイル時評価可能関数)。
    pub is_const: bool,
    pub uses: Vec<String>,
    /// `uses` / `panics` を省略した関数 (本体から推論する)。
    pub inferred: bool,
    pub panics: Option<String>,
    pub stack: Option<u64>,
    /// 入口の `depth M` (呼び出しの深さの上限。5.3)。
    pub depth: Option<u64>,
    /// 入口の `heap M` (ヒープの合計の上限。バイト)。
    pub heap: Option<u64>,
    pub derive: Vec<String>,
    pub linear: bool,
    /// `type` の `layout c` (C 互換の配置。3.8)
    pub layout_c: bool,
    /// 区別型 `type X = T [pub]` (設計_改修計画 C1)。欄 `value: T` 1 つの構造体として扱い、`new`・`get` は `Program::add_def` が足す。
    pub distinct: bool,
    /// 範囲型 `type X = u8 range 0..=100 [pub]` の閉区間 (設計_証明の導入 2.3)。`distinct` のうち範囲を持つもの。
    pub range: Option<(i128, i128)>,
    /// 前後条件の項 (正規形。`contract.rs`)。`pre` が先、`post` が後。
    pub pre: Vec<contract::Term>,
    pub post: Vec<contract::Term>,
    pub fields: Vec<(String, V, bool)>,
    /// `type` の欄ごとに、欄の型文面に現れるライフタイム名 (`'` を除く。`'static` も含む)。
    /// 型の `V` はライフタイムを持たないので、欄がどの領域を運ぶかはここから読む。
    pub field_lifetimes: Vec<(String, Vec<String>)>,
    pub variants: Vec<(String, Vec<V>)>,
    /// 名前付きの列挙子 (設計_改修計画 C4) の欄の名前 (列挙子名, 欄名の並び。`variants` の同じ列挙子の payload と同じ順)。位置の列挙子は載せない。
    pub variant_fields: Vec<(String, Vec<String>)>,
    /// `type` / `enum` のフィールド・バリアントのうち、参照のライフタイムを省略したものの名前 (4.1 / E3020)。
    pub elided_refs: Vec<String>,
    pub body: Option<V>,
    /// 本体の無い `fn` (ヘッダの直後に `end` が来る形)。`ksn check --signatures-only` でだけ本体なしの宣言として扱う (E0067 が他で止める)。
    pub header_only: bool,
    pub init: Option<V>,
    pub has_impls: bool,
    /// `impls <トレイト>` のトレイト名 (基底。`has_impls` のときだけ意味を持つ)。
    pub impls_trait: String,
    pub methods: Vec<String>,
    /// トレイトのメソッドのシグネチャ (名前, 引数, 戻り値)。解析できたものだけ。
    pub trait_sigs: Vec<(String, Vec<(String, V)>, V)>,
    /// トレイトのメソッドの宣言された効果 (名前, uses, panics)。`uses` / `panics` を書いたシグネチャだけ (4.3 / 5.1)。
    /// 効果変数 (大文字) を含みうる。トレイト境界・`dyn` 経由の呼び出しの効果検査に使う。
    pub trait_effs: Vec<(String, Vec<String>, String)>,
    /// トレイトの `requires` スーパートレイト (基底名, 型引数)。解析できたものだけ (5.1)。
    pub requires: Vec<(String, V)>,
    /// ジェネリクス `[..]` を持つトレイトメソッドの名前 (dyn 安全性 5.1)。
    pub generic_methods: Vec<String>,
    /// トレイトのメソッドごとの自身のジェネリクス (メソッド名, (種別, 名前, 境界) の列)。`tast_rules/impl_sig.rs` が impl の側と照らす。
    pub trait_method_generics: Vec<(String, Vec<(String, String, V)>)>,
    /// トレイトのメソッドの宣言行の文面 (メソッド名, 行)。型の `V` に残らないライフタイムを `impl_sig.rs` が読む。
    pub trait_sig_text: Vec<(String, String)>,
    pub impl_trait: String,
    /// `extern` の `link "名前"` (省略時は FQN の末尾)。`link "ライブラリ:名前"` は、共有ライブラリを実行時に
    /// `dlopen` / `LoadLibrary` して `名前` を引く (3.8)。
    pub link: String,
    pub impl_for: V,
    /// `impl` の実装するトレイトの型引数 (`core.iter.Iterator<T, E, P>` の `T, E, P` の並び)。型検査の境界解決に使う。
    pub impl_targs: V,
}

impl Def {
    /// 列挙の `k` 番目の列挙子の宣言の行 (1 始まり)。名前付きの列挙子は 1 + 欄の数 + 1 行を使う。
    pub fn variant_line(&self, k: usize) -> usize {
        let mut ln = self.line + 1;
        for (vn, tys) in self.variants.iter().take(k) {
            ln += if self.variant_fields.iter().any(|x| &x.0 == vn) { tys.len() + 2 } else { 1 };
        }
        ln
    }

    pub fn gnames(&self) -> HashSet<String> {
        self.generics.iter().filter(|g| g.0 != "life").map(|g| g.1.clone()).collect()
    }
    pub fn is_method(&self) -> bool {
        self.params.first().map_or(false, |p| p.0 == "self")
    }

    /// トレイト側に置いた impl のメソッド `<トレイトFQN>.<型FQN>.<名前>` の型の FQN (基本型なら基本型名、blanket なら `blanket`)。
    /// 型側の `<型FQN>.<名前>` や impls の無い fn では `None`。
    pub fn trait_side_owner(&self) -> Option<String> {
        if !self.has_impls {
            return None;
        }
        let rest = self.name.strip_prefix(self.impls_trait.as_str())?.strip_prefix('.')?;
        let (x, _) = rest.rsplit_once('.')?;
        Some(x.to_string())
    }
}

fn items(v: &V) -> &[V] {
    match v {
        V::L(xs) => xs,
        _ => &[],
    }
}
fn text(v: &V) -> String {
    match v {
        V::S(s) | V::N(s) => s.clone(),
        other => other.dump(),
    }
}
fn conv_generics(v: &V) -> Vec<(String, String, V)> {
    items(v)
        .iter()
        .map(|g| {
            let f = items(g);
            (text(&f[0]), text(&f[1]), f[2].clone())
        })
        .collect()
}
/// `Fn*` 境界の効果実引数の省略 (4.3): `F: core.ops.Fn<Args, R>` は `Fn<Args, R, E$F, P$F>` に補い、
/// `E$F: uses` / `P$F: panics` を関数の型パラメータの末尾に足す。`uses` に `E$F` を足し、`panics never` は
/// `panics P$F` に読み替える (`panics may` はそのまま)。省略した境界は 1 関数に 1 つだけ。
fn elide_fn_effects(d: &mut Def) -> Result<(), String> {
    const FNS: [&str; 3] = ["core.ops.Fn", "core.ops.FnMut", "core.ops.FnOnce"];
    let mut hits: Vec<(usize, usize)> = Vec::new();
    for (gi, g) in d.generics.iter().enumerate() {
        if g.0 != "type" {
            continue;
        }
        for (bi, b) in items(&g.2).iter().enumerate() {
            if let V::L(f) = b {
                if f.len() == 2 && FNS.contains(&text(&f[0]).as_str()) {
                    match items(&f[1]).len() {
                        2 => hits.push((gi, bi)),
                        3 => return Err(format!("`{}` bound: write both the effect and the panic argument, or neither (4.3)", text(&f[0]))),
                        _ => {}
                    }
                }
            }
        }
    }
    if hits.is_empty() {
        return Ok(());
    }
    if hits.len() > 1 {
        return Err("more than one `Fn*` bound omits its effect arguments: write `E` / `P` explicitly (4.3)".to_string());
    }
    let (gi, bi) = hits[0];
    if !d.inferred && !matches!(d.panics.as_deref(), Some("never") | Some("may")) {
        return Err("an `Fn*` bound omits its effect arguments but `panics` names another variable: write `E` / `P` explicitly (4.3)".to_string());
    }
    let gname = d.generics[gi].1.clone();
    let (e, pv) = (format!("E${}", gname), format!("P${}", gname));
    let mut bounds = items(&d.generics[gi].2).to_vec();
    if let V::L(f) = &bounds[bi] {
        let mut args = items(&f[1]).to_vec();
        args.push(V::L(vec![V::S("named".into()), V::S(e.clone()), V::L(vec![])]));
        args.push(V::L(vec![V::S("named".into()), V::S(pv.clone()), V::L(vec![])]));
        bounds[bi] = V::L(vec![f[0].clone(), V::L(args)]);
    }
    d.generics[gi].2 = V::L(bounds);
    d.generics.push(("uses".into(), e.clone(), V::L(vec![])));
    d.generics.push(("panics".into(), pv.clone(), V::L(vec![])));
    if !d.inferred {
        d.uses.push(e);
        if d.panics.as_deref() == Some("never") {
            d.panics = Some(pv);
        }
    }
    Ok(())
}
pub(crate) fn conv_params(v: &V) -> Vec<(String, V)> {
    items(v).iter().map(|p| (text(&items(p)[0]), items(p)[1].clone())).collect()
}

/// 字句エラー `コード|行|列|文面` の行を `by` だけ後ろへずらす (定義の一部だけを切り出して字句解析したとき)。
fn shift_err(e: String, by: usize) -> String {
    shift_err_col(e, by, 0)
}

/// `shift_err` で、列も `cols` だけ後ろへずらす (字下げを落とした行を字句解析したとき)。
fn shift_err_col(e: String, by: usize, cols: usize) -> String {
    let mut it = e.splitn(4, '|');
    let (Some(c), Some(l), Some(col), Some(m)) = (it.next(), it.next(), it.next(), it.next()) else { return e };
    match (l.parse::<usize>(), col.parse::<usize>()) {
        (Ok(n), Ok(k)) => format!("{}|{}|{}|{}", c, n + by, k + cols, m),
        _ => e,
    }
}

/// 列挙の本体の行から、`Name {` ... `}` の欄の並びを `Name { a: T, b: U }` の 1 行に畳む (行番号は先頭の行)。
pub(crate) fn merge_variant_blocks(lines: &[&str], base: usize) -> R<Vec<(usize, String)>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.ends_with('{') && !t.is_empty() {
            let at = i;
            let mut parts: Vec<String> = Vec::new();
            i += 1;
            loop {
                let Some(l) = lines.get(i) else {
                    return Err(format!("E0077|{}|1|the field list of a variant opened by `{{` is not closed by a line `}}`", base + at + 1));
                };
                let ft = l.trim();
                i += 1;
                if ft == "}" {
                    break;
                }
                if !ft.is_empty() {
                    parts.push(ft.to_string());
                }
            }
            if parts.is_empty() {
                return Err(format!("E0077|{}|1|a variant with `{{ }}` lists at least one field (write a variant without payload as `Name`)", base + at + 1));
            }
            let pad = " ".repeat(indent_of(lines[at]));
            out.push((at, format!("{}{} {} }}", pad, t, parts.join(", "))));
        } else {
            out.push((i, lines[i].to_string()));
            i += 1;
        }
    }
    Ok(out)
}

fn indent_of(l: &str) -> usize {
    l.chars().take_while(|c| *c == ' ').count()
}

fn line_tokens(line: &str, ln: usize) -> R<Vec<lexer::Tok>> {
    let mut toks = lexer::lex(&format!("{}\n", line)).map_err(|e| shift_err(e, ln - 1))?;
    for t in toks.iter_mut() {
        t.line = ln;
    }
    Ok(toks)
}

/// 型のトークン列に、ライフタイムを省略した参照 (`&T` / `&&T`) があるか (4.1)。
/// `fn` 型と `dyn` 型の内側は省略規則の対象外として、そこから先は調べない (黙る)。
fn has_elided_ref(toks: &[lexer::Tok]) -> bool {
    for (k, t) in toks.iter().enumerate() {
        if t.kind == "kw" && (t.text == "fn" || t.text == "dyn") {
            return false;
        }
        if t.kind == "op" && t.text == "&&" {
            return true;
        }
        if t.kind == "op" && t.text == "&" && !toks.get(k + 1).is_some_and(|n| n.kind == "life") {
            return true;
        }
    }
    false
}

fn ends_with_pub(line: &str) -> bool {
    let t = line.trim_end();
    if t.ends_with("\"pub\"") || !t.ends_with("pub") {
        return false;
    }
    let before = &t[..t.len() - 3];
    !before.chars().last().map_or(false, |c| c.is_alphanumeric() || c == '_')
}

/// ファイル1つを Def の列にする。module / layer は呼び出し側が与える。
pub fn load_file(path: &str, module: &str, src: &str) -> R<Vec<Def>> {
    load_file_all(path, module, src).map_err(|mut v| v.remove(0).2)
}

/// `load_file` と同じだが、誤りを定義ごとに全部返す: (始めの行, 終わりの行, 誤り)。定義の構造そのものが
/// 壊れている (`end` の欠落など) ときは、ファイル全体を指す 1 件だけ。定義の構文解析は互いに独立。
pub fn load_file_all(path: &str, module: &str, src: &str) -> Result<Vec<Def>, Vec<(usize, usize, String)>> {
    let sig = path.ends_with(".sig");
    let lines: Vec<&str> = src.split('\n').collect();
    let spans = defs::scan_with(src, sig).map_err(|e| vec![(1, lines.len().max(1), e)])?;
    let build = |sp: &defs::DefSpan| -> R<Def> {
        let l = lines[sp.line - 1];
        let mut p = Parser::new(line_tokens(l, sp.line)?);
        let mut d = Def {
            kw: sp.kw.clone(),
            name: sp.name.clone(),
            line: sp.line,
            end_line: sp.end_line,
            file: path.to_string(),
            module: module.to_string(),
            header: l.to_string(),
            ret: V::Nil,
            impl_for: V::Nil,
            impl_targs: V::Nil,
            ..Default::default()
        };
        let mut body_lines: Vec<&str> = if sp.end_line > 0 { lines[sp.line..sp.end_line - 1].to_vec() } else { vec![] };
        let mut nc = 0usize;
        match sp.kw.as_str() {
            "import" | "test" => {
                p.i = 1;
                d.name = p.fqn()?;
            }
            "fn" => {
                p.expect_kw("fn")?;
                d.name = p.fqn()?;
                d.generics = conv_generics(&p.generics()?);
                p.expect_op("(")?;
                d.params = conv_params(&p.params()?);
                p.expect_op(")")?;
                p.expect_op("->")?;
                d.ret = p.ty()?;
                d.is_const = p.accept_kw("const");
                if p.is_kw("uses") {
                    p.expect_kw("uses")?;
                    d.uses = items(&p.effect_set()?).iter().map(text).collect();
                    p.expect_kw("panics")?;
                    d.panics = Some(p.panic_val()?);
                } else {
                    d.inferred = true;
                }
                // `stack N`・`depth M`・`heap K` は正規形では `stack`・`depth`・`heap` の順。逆順も読み、並べ替えは `ksn fmt` が直す。
                loop {
                    if d.stack.is_none() && p.accept_kw("stack") {
                        d.stack = text(&V::N(crate::parser::split_number(&p.cur().text, false)?.0)).parse().ok();
                        p.i += 1;
                    } else if d.depth.is_none() && p.accept_kw("depth") {
                        d.depth = text(&V::N(crate::parser::split_number(&p.cur().text, false)?.0)).parse().ok();
                        p.i += 1;
                    } else if d.heap.is_none() && p.accept_kw("heap") {
                        d.heap = text(&V::N(crate::parser::split_number(&p.cur().text, false)?.0)).parse().ok();
                        p.i += 1;
                    } else {
                        break;
                    }
                }
                if p.accept_kw("impls") {
                    let tr = p.trait_ref()?;
                    d.impls_trait = text(&items(&tr)[0]);
                    d.has_impls = true;
                }
                elide_fn_effects(&mut d).map_err(|m| format!("E0002|{}|1|{}", sp.line, m))?;
                // 前後条件 (ヘッダの直後の継続行。`pre` が先、`post` が後)。本体の構文解析からは外す。
                nc = parse_contracts(&mut d, &lines, sp)?;
                if sp.end_line > 0 {
                    body_lines.drain(..nc);
                }
                // 本体の `let x: 型 = ..` の型注釈が使うライフタイム。型の抽象木には残らないので、ここで名前を集める。
                // 宣言の有無は `check_lifetime_names` が見る (E1126)。トレイトのメソッドの名前と同じ置き場 (`field_lifetimes`) を使う。
                let mut lts: Vec<String> = vec![];
                for (bi, bl) in body_lines.iter().enumerate() {
                    let bt = line_tokens(bl.trim(), 1).map_err(|e| shift_err_col(e, sp.line + nc + bi, indent_of(bl)))?;
                    let Some(l) = bt.iter().position(|t| t.kind == "kw" && t.text == "let") else { continue };
                    let Some(c) = bt[l..].iter().position(|t| t.kind == "op" && t.text == ":").map(|k| k + l) else { continue };
                    let eq = bt[c..].iter().position(|t| t.kind == "op" && t.text == "=").map_or(bt.len(), |k| k + c);
                    lts.extend(bt[c..eq].iter().filter(|t| t.kind == "life").map(|t| t.text.trim_start_matches('\'').to_string()));
                }
                if !lts.is_empty() {
                    d.field_lifetimes.push(("let".to_string(), lts));
                }
            }
            "type" if defs::is_distinct_header("type", l) => {
                p.i = 1;
                d.name = p.fqn()?;
                p.expect_op("=")?;
                let base = p.ty()?;
                let b = match &base {
                    V::L(f) if f.len() == 2 && text(&f[0]) == "prim" => text(&f[1]),
                    _ => text(&base),
                };
                if !DISTINCT_BASES.contains(&b.as_str()) {
                    return Err(format!("E0063|{}|1|a distinct type needs an integer base type (`type app.NodeId = usize pub`): `{}` is not one", sp.line, b));
                }
                if p.cur().kind == "ident" && p.cur().text == "range" {
                    p.i += 1;
                    let lo = p.range_bound().map_err(|e| format!("E0063|{}|1|{}", sp.line, e))?;
                    if !p.accept_range_dots() {
                        return Err(format!("E0063|{}|1|a range type is a closed interval `{} range lo..=hi` (`..=` only)", sp.line, b));
                    }
                    let hi = p.range_bound().map_err(|e| format!("E0063|{}|1|{}", sp.line, e))?;
                    let (tmin, tmax) = int_bounds(&b);
                    if lo > hi || lo < tmin || hi > tmax {
                        return Err(format!("E0063|{}|1|the range `{}..={}` of `{}` is empty or outside the base type `{}` ({}..={})", sp.line, lo, hi, d.name, b, tmin, tmax));
                    }
                    d.range = Some((lo, hi));
                }
                p.accept_kw("pub");
                if !matches!(p.cur().kind, "nl" | "eof") {
                    return Err(format!("E0063|{}|1|a distinct type has no other attributes: `type {} = {} [range lo..=hi] [pub]`", sp.line, d.name, b));
                }
                d.distinct = true;
                d.derive = ["Debug", "Clone", "Copy", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash"].map(String::from).to_vec();
                d.field_lifetimes.push(("value".to_string(), vec![]));
                d.fields.push(("value".to_string(), base, false));
            }
            "type" | "enum" => {
                p.i = 1;
                d.name = p.fqn()?;
                d.generics = conv_generics(&p.generics()?);
                if p.accept_kw("layout") {
                    d.layout_c = p.name_tok()? == "c";
                }
                if p.accept_kw("derive") {
                    p.expect_op("[")?;
                    loop {
                        d.derive.push(p.name_tok()?);
                        if !p.accept_op(",") {
                            break;
                        }
                    }
                    p.expect_op("]")?;
                }
                d.linear = p.accept_kw("linear");
                // 名前付きの列挙子 (設計_改修計画 C4) は `Rect {` の行から `}` の行までを 1 行に畳んで、以降は 1 行 1 列挙子として読む。
                let merged = if sp.kw == "enum" { merge_variant_blocks(&body_lines, sp.line)? } else { body_lines.iter().enumerate().map(|(i, l)| (i, l.to_string())).collect() };
                for (bi, bl) in merged.iter().map(|(i, l)| (*i, l.as_str())) {
                    let st = bl.trim();
                    if st.is_empty() {
                        continue;
                    }
                    let mut bp = Parser::new(line_tokens(st, 1).map_err(|e| shift_err_col(e, sp.line + bi, indent_of(bl)))?);
                    if sp.kw == "type" {
                        let fnm = bp.name_tok()?;
                        bp.expect_op(":")?;
                        let start = bp.i;
                        let t = bp.ty()?;
                        if has_elided_ref(&bp.t[start..bp.i]) {
                            d.elided_refs.push(fnm.clone());
                        }
                        let lts: Vec<String> = bp.t[start..bp.i]
                            .iter()
                            .filter(|t| t.kind == "life")
                            .map(|t| t.text.trim_start_matches('\'').to_string())
                            .collect();
                        d.field_lifetimes.push((fnm.clone(), lts));
                        let pb = bp.accept_kw("pub");
                        d.fields.push((fnm, t, pb));
                    } else {
                        let vn = bp.name_tok()?;
                        let mut tys = Vec::new();
                        let start = bp.i;
                        if bp.accept_op("{") {
                            let mut names: Vec<String> = Vec::new();
                            loop {
                                let fnm = bp.name_tok()?;
                                bp.expect_op(":")?;
                                if names.contains(&fnm) {
                                    return Err(format!("E0077|{}|1|the field `{}` of the variant `{}` is declared twice", sp.line + bi + 1, fnm, vn));
                                }
                                names.push(fnm);
                                tys.push(bp.ty()?);
                                if !bp.accept_op(",") {
                                    break;
                                }
                            }
                            bp.expect_op("}")?;
                            d.variant_fields.push((vn.clone(), names));
                        } else if bp.accept_op("(") {
                            tys.push(bp.ty()?);
                            while bp.accept_op(",") {
                                tys.push(bp.ty()?);
                            }
                            bp.expect_op(")")?;
                        }
                        if has_elided_ref(&bp.t[start..bp.i]) {
                            d.elided_refs.push(vn.clone());
                        }
                        // 列挙子の payload が運ぶ領域 (`'static` を含む)。欄の `field_lifetimes` と同じ置き場に、列挙子名で入れる。
                        let lts: Vec<String> = bp.t[start..bp.i].iter().filter(|t| t.kind == "life").map(|t| t.text.trim_start_matches('\'').to_string()).collect();
                        d.field_lifetimes.push((vn.clone(), lts));
                        d.variants.push((vn, tys));
                    }
                }
            }
            "trait" => {
                p.i = 1;
                d.name = p.fqn()?;
                d.generics = conv_generics(&p.generics()?);
                if p.accept_kw("requires") {
                    loop {
                        let tr = p.trait_ref()?;
                        let f = items(&tr);
                        if f.len() >= 2 {
                            d.requires.push((text(&f[0]), f[1].clone()));
                        }
                        if !p.accept_op(",") {
                            break;
                        }
                    }
                }
                for (bi, bl) in body_lines.iter().enumerate() {
                    let st = bl.trim();
                    if st.is_empty() {
                        continue;
                    }
                    let mut bp = Parser::new(line_tokens(st, 1).map_err(|e| shift_err_col(e, sp.line + bi, indent_of(bl)))?);
                    bp.expect_kw("fn")?;
                    let mname = bp.name_tok()?;
                    d.methods.push(mname.clone());
                    let gstart = bp.i;
                    let mut declared_lts: Vec<String> = vec![];
                    let mut sig_ok = true;
                    match bp.generics() {
                        Ok(g) => {
                            d.trait_method_generics.push((mname.clone(), conv_generics(&g)));
                            d.trait_sig_text.push((mname.clone(), st.to_string()));
                            if !items(&g).is_empty() {
                                d.generic_methods.push(mname.clone());
                            }
                            declared_lts = conv_generics(&g).into_iter().filter(|x| x.0 == "life").map(|x| x.1.trim_start_matches('\'').to_string()).collect();
                        }
                        Err(_) => sig_ok = false,
                    }
                    let sig = if sig_ok {
                        (|| -> R<(Vec<(String, V)>, V, Option<(Vec<String>, String)>)> {
                            bp.expect_op("(")?;
                            let ps = conv_params(&bp.params()?);
                            bp.expect_op(")")?;
                            bp.expect_op("->")?;
                            let r = bp.ty()?;
                            // `uses [..] panics P` は省略できない (3.2) が、書かれていなければ効果は分からないものとして残さない。
                            let eff = if bp.is_kw("uses") {
                                bp.expect_kw("uses")?;
                                let u: Vec<String> = items(&bp.effect_set()?).iter().map(text).collect();
                                bp.expect_kw("panics")?;
                                Some((u, bp.panic_val()?))
                            } else {
                                None
                            };
                            Ok((ps, r, eff))
                        })()
                    } else {
                        Err(String::new())
                    };
                    if let Ok((ps, r, eff)) = sig {
                        // 署名が使うライフタイム (`'a`) のうち、メソッド・トレイトのどこでも宣言されていないもの。
                        // 本体の無い宣言は借用の流れを見られないので、ここで宣言の有無を見る (`check_trait_lifetimes`)。
                        let used: BTreeSet<String> = bp.t[gstart..bp.i].iter().filter(|t| t.kind == "life").map(|t| t.text.trim_start_matches('\'').to_string()).collect();
                        let outer: Vec<String> = d.generics.iter().filter(|g| g.0 == "life").map(|g| g.1.trim_start_matches('\'').to_string()).collect();
                        let undeclared: Vec<String> = used.into_iter().filter(|l| l != "static" && !declared_lts.contains(l) && !outer.contains(l)).collect();
                        if !undeclared.is_empty() {
                            d.field_lifetimes.push((mname.clone(), undeclared));
                        }
                        if let Some((u, pv)) = eff {
                            d.trait_effs.push((mname.clone(), u, pv));
                        }
                        d.trait_sigs.push((mname, ps, r));
                    }
                }
            }
            "const" | "static" => {
                // 構造体リテラルの初期化式は複数行 (行頭の `}` まで)。
                let l = if sp.end_line > sp.line { lines[sp.end_line - 1] } else { l };
                if sp.end_line > sp.line {
                    let text = lines[sp.line - 1..sp.end_line].join("\n");
                    let mut toks = lexer::lex(&format!("{}\n", text)).map_err(|e| shift_err(e, sp.line - 1))?;
                    for t in toks.iter_mut() {
                        t.line += sp.line - 1;
                    }
                    p = Parser::new(toks);
                    // `pub` は閉じの行 (`} pub`) にある。公開の判定は見出しの字面で行うので、見出しの末尾に写す。
                    if ends_with_pub(l) {
                        d.header.push_str(" pub");
                    }
                }
                p.i = 1;
                d.name = p.fqn()?;
                p.expect_op(":")?;
                d.ret = p.ty()?;
                p.expect_op("=")?;
                let mut init: Vec<lexer::Tok> = p.t[p.i..].to_vec();
                if ends_with_pub(l) {
                    if let Some(k) = init.iter().rposition(|t| t.kind == "kw" && t.text == "pub") {
                        init.remove(k);
                    }
                }
                // 式 ID を振る (本体と同じ。TAST の型の表が初期化式を引けるように)。
                let mut e = Parser::new(init).expr(false)?;
                crate::parser::number_nodes(&mut e, &mut 0);
                d.init = Some(e);
            }
            "extern" => {
                p.i = 1;
                d.name = p.fqn()?;
                p.expect_op("(")?;
                d.params = conv_params(&p.params()?);
                p.expect_op(")")?;
                p.expect_op("->")?;
                d.ret = p.ty()?;
                // 効果の欄 `uses [..] panics ..` (段 2a の EF10)。無い extern は uses が空で panics が None のまま (今と同じ)。
                if p.is_kw("uses") {
                    p.expect_kw("uses")?;
                    d.uses = items(&p.effect_set()?).iter().map(text).collect();
                    p.expect_kw("panics")?;
                    d.panics = Some(p.panic_val()?);
                }
                d.link = d.name.rsplit('.').next().unwrap_or("").to_string();
                if p.cur().text == "link" {
                    p.i += 1;
                    let t = p.cur().text.clone();
                    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
                        d.link = t[1..t.len() - 1].to_string();
                        p.i += 1;
                    }
                }
            }
            "impl" => {
                p.i = 1;
                d.generics = conv_generics(&p.generics()?);
                let tr = p.trait_ref()?;
                d.impl_trait = text(&items(&tr)[0]);
                d.impl_targs = items(&tr)[1].clone();
                p.expect_kw("for")?;
                d.impl_for = p.ty()?;
                d.name = l.to_string();
            }
            _ => {}
        }
        if sp.kw == "fn" && !sig {
            d.header_only = body_lines.is_empty();
        }
        if (sp.kw == "fn" && !sig) || sp.kw == "test" {
            let body = body_lines.join("\n") + "\n";
            d.body = Some(parse_body(lexer::lex(&body).map_err(|e| shift_err(e, sp.line + nc))?, sp.line + nc)?);
        }
        Ok(d)
    };
    // 定義の数が多いファイル (`core/num.sig` は約 800 件) は、定義ごとの構文解析が独立なので並列にする。
    let mut out: Vec<Def> = Vec::with_capacity(spans.len());
    let mut errs: Vec<(usize, usize, String)> = vec![];
    let nt = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8);
    if spans.len() >= 256 && nt > 1 {
        let per = spans.len().div_ceil(nt);
        let parts: Vec<Vec<R<Def>>> = std::thread::scope(|sc| {
            let hs: Vec<_> = spans.chunks(per).map(|ch| sc.spawn(|| ch.iter().map(&build).collect::<Vec<R<Def>>>())).collect();
            hs.into_iter().map(|h| h.join().expect("構文解析のスレッド")).collect()
        });
        let all = parts.into_iter().flatten();
        for (sp, r) in spans.iter().zip(all) {
            match r {
                Ok(d) => out.push(d),
                Err(e) => errs.push((sp.line, sp.end_line.max(sp.line), e)),
            }
        }
    } else {
        for sp in &spans {
            match build(sp) {
                Ok(d) => out.push(d),
                Err(e) => errs.push((sp.line, sp.end_line.max(sp.line), e)),
            }
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    normalize_short_names(&mut out);
    Ok(out)
}

/// 整数 12 型の最小・最大 (`isize`・`usize` は 64 ビット)。
pub(crate) fn int_bounds(t: &str) -> (i128, i128) {
    let bits: u32 = match t {
        "i8" | "u8" => 8,
        "i16" | "u16" => 16,
        "i32" | "u32" => 32,
        "i128" | "u128" => 128,
        _ => 64,
    };
    if t.starts_with('i') {
        (if bits == 128 { i128::MIN } else { -(1i128 << (bits - 1)) }, if bits == 128 { i128::MAX } else { (1i128 << (bits - 1)) - 1 })
    } else {
        (0, if bits >= 127 { i128::MAX } else { (1i128 << bits) - 1 })
    }
}

pub(crate) const DISTINCT_BASES: [&str; 12] = ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize"];

/// ヘッダの直後の継続行 (`  pre ..` / `  post ..`) を読み、`d.pre` / `d.post` に正規形の項を入れる。読んだ行数を返す。
/// 置き場 (`pub` の非総称の関数、`pre` が先)・書ける形 (E0074)・定数の範囲 (E0076) をここで拒む。
fn parse_contracts(d: &mut Def, lines: &[&str], sp: &defs::DefSpan) -> R<usize> {
    let end = if sp.end_line > 0 { sp.end_line - 1 } else { lines.len() };
    let mut nc = 0;
    let mut seen_post = false;
    while sp.line + nc < end {
        let raw = lines[sp.line + nc];
        let Some((kw, text)) = contract::split_line(raw) else { break };
        let ln = sp.line + nc + 1;
        let err = |code: &str, m: &str| format!("{code}|{ln}|3|{m}");
        let post = kw == "post";
        if !post && seen_post {
            return Err(err("E0075", "`pre` lines come before `post` lines"));
        }
        seen_post |= post;
        if d.header.split_whitespace().last() != Some("pub") {
            return Err(err("E0075", "`pre` / `post` can only be written on a `pub` function (a contract is part of the public API)"));
        }
        if !d.generics.is_empty() {
            return Err(err("E0075", "`pre` / `post` cannot be written on a generic function yet"));
        }
        if d.header.split_whitespace().any(|w| w == "impls") {
            return Err(err("E0075", "`pre` / `post` cannot be written on a trait implementation (the trait declaration cannot state them, so callers through the trait could not rely on them)"));
        }
        let toks = line_tokens(&text, ln)?;
        let e = parser::parse_expr_line(toks)?;
        let ts = contract::terms_of(&e, post).map_err(|(c, m)| err(c, &m))?;
        for t in ts {
            for a in [Some(&t.lhs), t.rhs.as_ref()].into_iter().flatten() {
                match a {
                    contract::Atom::Param(n) => {
                        let Some((_, ty)) = d.params.iter().find(|(pn, _)| pn == n) else {
                            return Err(err("E0074", &format!("`{n}` is not an argument of `{}`", d.name)));
                        };
                        if !is_small_int(ty) {
                            return Err(err("E0074", &format!("`{n}` is not an integer argument of at most 64 bits; compare `{n}.len()` or an integer argument")));
                        }
                    }
                    contract::Atom::Len(n) => {
                        if !d.params.iter().any(|(pn, _)| pn == n) {
                            return Err(err("E0074", &format!("`{n}` is not an argument of `{}`", d.name)));
                        }
                        let shared = crate::contract_fns::header_params(&d.header).iter().any(|(pn, t)| pn == n && t.starts_with('&') && !t.starts_with("&mut"));
                        if !shared {
                            return Err(err("E0074", &format!("`{n}.len()` needs `{n}` to be a shared reference argument (`&T`)")));
                        }
                    }
                    contract::Atom::ResultLen => {
                        return Err(err("E0074", "`result.len()` cannot be written yet (compare an integer `result` or an argument)"));
                    }
                    contract::Atom::Result if !is_small_int(&d.ret) => {
                        return Err(err("E0074", "`result` is not an integer of at most 64 bits; compare `result.len()` or return a smaller integer"));
                    }
                    _ => {}
                }
            }
            if contract::is_const_range(&t) {
                return Err(err("E0076", &format!("`{}` bounds one value by a constant: put the range in a range type (`type t.Name = u8 range 0..=100 pub`) instead of `{kw}`", t.text())));
            }
            if post {
                d.post.push(t);
            } else {
                d.pre.push(t);
            }
        }
        nc += 1;
    }
    Ok(nc)
}

/// 64 ビット以下の整数型か (契約の原子にできる型)。
fn is_small_int(t: &V) -> bool {
    let n = match t {
        V::L(f) if f.len() >= 2 => text(&f[1]),
        v => text(v),
    };
    matches!(n.as_str(), "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize")
}

/// 区別型の `new` と `get` (本体は構造体の欄 `value` の出し入れだけ)。字面に無い定義なので行は 0 (fmt・診断・refs は読み飛ばす)。
/// ソースの `defs` には入れず、`Program::add_def` が足す。
fn distinct_fns(d: &Def) -> Vec<Def> {
    let t = match &d.fields[0].1 {
        V::L(f) => text(&f[1]),
        v => text(v),
    };
    let publ = if d.header.split_whitespace().last() == Some("pub") { " pub" } else { "" };
    let n = &d.name;
    let mut src = format!(
        "fn {n}.new(v: {t}) -> {n} uses [] panics never{publ}\n    {n} {{\n        value: v\n    }}\nend {n}.new\n\nfn {n}.get(self: &{n}) -> {t} uses [] panics never{publ}\n    self.value\nend {n}.get\n"
    );
    // 範囲型: `new` は範囲内の整数リテラルだけを受ける (検査 E2086)。変数は `try_from_<基>` を通す (範囲外は Err)。
    // 値を作る道は `new` と `try_from_<基>` の 2 つだけで、どちらも検算器 (K12) が「欄に入る値が区間に収まる」ことを支配する分岐の比較から確かめる。
    // そのため `new` は範囲外 (E2086 でリテラルは入らない) の枝を `lo` に倒した形にする (panic せず `panics never` のまま。比較は 1 つずつの `if`)。
    if let Some((lo, hi)) = d.range {
        src = src.replacen(
            &format!("    {n} {{\n        value: v\n    }}\nend {n}.new"),
            &format!("    if v < {lo}{t} {{\n        return {n} {{\n            value: {lo}{t}\n        }}\n    }}\n    if v > {hi}{t} {{\n        return {n} {{\n            value: {lo}{t}\n        }}\n    }}\n    {n} {{\n        value: v\n    }}\nend {n}.new"),
            1,
        );
        src += &format!(
            "\nfn {n}.try_from_{t}(v: {t}) -> Result<{n}, core.num.TryFromIntError> uses [] panics never{publ}\n    if v < {lo}{t} {{\n        return Err(core.num.TryFromIntError {{\n            kind: 0u8\n        }})\n    }}\n    if v > {hi}{t} {{\n        return Err(core.num.TryFromIntError {{\n            kind: 0u8\n        }})\n    }}\n    Ok({n} {{\n        value: v\n    }})\nend {n}.try_from_{t}\n"
        );
    }
    let mut fs = load_file_all(&d.file, &d.module, &src).expect("区別型の new・get は必ず読める");
    for f in fs.iter_mut() {
        f.line = 0;
        f.end_line = 0;
    }
    fs
}

/// 3.3: import 済みモジュールの短縮形 (`net.Error`) を FQN (`app.net.Error`) に展開する。
/// ヘッダの型・トレイト参照と本体の型注釈に適用し、以後の検査は常に FQN だけを見る。
/// 解決順: ジェネリクス名 > import 末尾名 (先頭成分が一致) > そのまま (FQN)。
fn normalize_short_names(defs: &mut [Def]) {
    let mut imps: HashMap<String, String> = HashMap::new();
    for d in defs.iter() {
        if d.kw == "import" {
            imps.insert(d.name.rsplit('.').next().unwrap().to_string(), d.name.clone());
        }
    }
    if imps.is_empty() {
        return;
    }
    for d in defs.iter_mut() {
        if d.kw == "import" {
            continue;
        }
        let gn = d.gnames();
        let ex = |name: &str| -> String { expand_short(name, &imps, &gn) };
        for g in d.generics.iter_mut() {
            if let V::L(bs) = &mut g.2 {
                for b in bs.iter_mut() {
                    norm_trait_ref(b, &ex);
                }
            }
        }
        for p in d.params.iter_mut() {
            norm_types(&mut p.1, &ex);
        }
        norm_types(&mut d.ret, &ex);
        norm_types(&mut d.impl_for, &ex);
        for f in d.fields.iter_mut() {
            norm_types(&mut f.1, &ex);
        }
        for v in d.variants.iter_mut() {
            for t in v.1.iter_mut() {
                norm_types(t, &ex);
            }
        }
        for s in d.trait_sigs.iter_mut() {
            for p in s.1.iter_mut() {
                norm_types(&mut p.1, &ex);
            }
            norm_types(&mut s.2, &ex);
        }
        for r in d.requires.iter_mut() {
            r.0 = ex(&r.0);
            norm_types(&mut r.1, &ex);
        }
        if !d.impl_trait.is_empty() {
            d.impl_trait = ex(&d.impl_trait);
        }
        if !d.impls_trait.is_empty() {
            d.impls_trait = ex(&d.impls_trait);
        }
        if let Some(b) = d.body.as_mut() {
            norm_types(b, &ex);
        }
        if let Some(b) = d.init.as_mut() {
            norm_types(b, &ex);
        }
    }
}

fn expand_short(name: &str, imps: &HashMap<String, String>, generics: &HashSet<String>) -> String {
    let Some((first, rest)) = name.split_once('.') else { return name.to_string() };
    if generics.contains(first) {
        return name.to_string();
    }
    match imps.get(first) {
        Some(full) => format!("{}.{}", full, rest),
        None => name.to_string(),
    }
}

fn norm_trait_ref(v: &mut V, ex: &dyn Fn(&str) -> String) {
    if let V::L(xs) = v {
        if xs.len() == 2 {
            if let V::S(n) = &xs[0] {
                xs[0] = V::S(ex(n));
            }
            norm_types(&mut xs[1], ex);
        }
    }
}

/// 型の木 (本体の式の木を含む) の `named` と `dyn` の名前を展開する。
fn norm_types(v: &mut V, ex: &dyn Fn(&str) -> String) {
    match v {
        V::L(xs) => {
            let tag = match xs.first() {
                Some(V::S(t)) => t.clone(),
                _ => String::new(),
            };
            if tag == "named" && xs.len() == 3 && matches!(xs[2], V::L(_)) {
                if let V::S(n) = &xs[1] {
                    xs[1] = V::S(ex(n));
                }
            } else if tag == "dyn" && xs.len() == 3 && matches!(xs[1], V::L(_)) {
                if let V::L(tr) = &mut xs[1] {
                    if let Some(V::S(n)) = tr.first() {
                        tr[0] = V::S(ex(n));
                    }
                }
            }
            for x in xs.iter_mut() {
                norm_types(x, ex);
            }
        }
        V::Node(_, fs, _, _) => {
            for f in fs.iter_mut() {
                norm_types(f, ex);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Fn(usize),
    Sig(usize),
    Const(usize),
    Type(usize),
    /// 列挙子: (enum 名, 列挙子名)。プレリュードは "Option" / "Result"。
    Variant(String, String),
    Native(String),
    Value(String),
}

#[derive(Debug, Clone)]
pub struct Resolved {
    pub target: Target,
    #[allow(dead_code)]
    pub name: String,
    pub rest: Vec<String>,
}

impl Resolved {
    #[allow(dead_code)]
    pub fn kind(&self) -> &'static str {
        match self.target {
            Target::Fn(_) => "fn",
            Target::Sig(_) => "sig",
            Target::Const(_) => "const",
            Target::Type(_) => "type",
            Target::Variant(..) => "variant",
            Target::Native(_) => "native",
            Target::Value(_) => "value",
        }
    }
}

const PRIMS: &[&str] = &[
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64",
    "bool", "char", "str",
];
const INTS: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize"];
const NUM_EXTRA: &[&str] = &[
    "abs", "max", "min", "count_ones", "leading_zeros", "trailing_zeros", "successor", "to_f64", "from_str_radix", "parse",
    "to_bits", "from_bits", "rem", "sqrt", "floor", "ceil", "sin", "cos", "tan", "exp", "ln", "powi", "trunc",
    "round_ties_even", "is_nan", "is_finite", "atan2", "nearest_to_f32", "then_some", "is_ascii_alphabetic",
    "is_ascii_digit", "is_ascii_whitespace", "len_utf8", "to_ascii_lowercase", "to_ascii_uppercase", "to_u32",
    "try_from_u32",
];

fn known_num(name: &str) -> bool {
    ["wrapping_", "checked_", "saturating_", "from_", "try_from_", "trunc_to_"].iter().any(|p| name.starts_with(p))
        || NUM_EXTRA.contains(&name)
}

fn num_const(ty: &str, name: &str) -> bool {
    if INTS.contains(&ty) {
        return matches!(name, "MAX" | "MIN" | "BITS");
    }
    (ty == "f32" || ty == "f64")
        && matches!(name, "INFINITY" | "NEG_INFINITY" | "NAN" | "EPSILON" | "MAX" | "MIN_POSITIVE")
}

#[derive(Default)]
pub struct Program {
    pub defs: Vec<Def>,
    pub funcs: HashMap<String, usize>,
    pub sigs: HashMap<String, usize>,
    pub consts: HashMap<String, usize>,
    pub types: HashMap<String, usize>,
    pub variants: HashMap<String, (usize, usize)>,
    pub natives: HashSet<String>,
    pub imports: HashMap<String, HashMap<String, String>>,
    pub method_idx: HashMap<String, Vec<usize>>,
    /// トレイト側に置いた impl のメソッド (`<トレイトFQN>.<型FQN>.<名前>`、3.2) の (型の FQN, メソッド名) -> 定義の添字。
    pub trait_side: HashMap<(String, String), usize>,
    /// `derive [ToJson, FromJson]` から生成した Kasane の文面 (型の FQN → 文面)。`ksn get --derived` が表示する。
    pub derived_json: HashMap<String, String>,
    pub impls: HashSet<(String, String)>,
    /// `derive [From]` を宣言した `enum` の FQN (4.3 の `?` のエラー変換)。
    pub from_enums: HashSet<String>,
    /// 書き戻し前の木で測った診断 (E2053 冗長な注釈)。型検査 (`check.rs`) がその結果に足す。
    pub src_diags: Vec<crate::check::Diag>,
    /// パッケージの入口 (`kasane.toml` の `entry`。ライブラリは `None`)。`depth M` を書ける関数 (E4014)。
    pub entry: Option<String>,
    /// 検査の後に kir_exec で評価したスカラーの `const` の値 (定義の添字 → KIR の符号化。const_eval.rs)。下ろしは `Const` 命令にする。
    pub const_vals: HashMap<usize, i128>,
    /// 同じく集成体 (構造体・タプル・配列、入れ子も。葉がスカラーだけのもの) の static の評価結果 (const_eval.rs)。下ろしは定数の `Make` にする。
    pub const_aggs: HashMap<usize, crate::const_eval::CVal>,
}

/// `?` のエラー変換 (4.1) で、`E1` を包むバリアントを引いた結果。
#[derive(Debug, Clone, PartialEq)]
pub enum FromVariant {
    /// ちょうど 1 つ見つかった (バリアント名)。
    One(String),
    /// `E2` が `derive [From]` を宣言していない、または該当バリアントがない。
    None,
    /// 該当バリアントが 2 つ以上ある (バリアント名)。
    Many(Vec<String>),
}

impl Program {

    /// `impl <tr><..> for <ty>` (`ty` は型の FQN) の型引数の並び。
    pub fn impl_targs_of(&self, tr: &str, ty: &str) -> Option<Vec<V>> {
        self.defs.iter().find_map(|x| {
            if x.kw != "impl" || x.impl_trait != tr {
                return None;
            }
            let tgt = match &x.impl_for {
                V::L(xs) if matches!(xs.first(), Some(V::S(k)) if k == "named") => crate::check::st(&xs[1]),
                _ => return None,
            };
            (tgt == ty).then(|| crate::check::items(&x.impl_targs).to_vec())
        })
    }

    /// 型パラメータの境界 `T: Tr<.., [E], ..>` の効果変数 `E` を、`T` の具体的な型 (`tys`: 型パラメータの名前 → 型の FQN) の
    /// impl の効果実引数から当てはめる (`R: std.io.Read<[E]>` で R = std.tls.TlsStream なら、`impl std.io.Read<[io.net]> for
    /// std.tls.TlsStream` から E = [io.net])。段 2a の EF8。KIR の単相化と D5 (effects_exact) が同じ規則で引く。
    /// 当てはまらない効果変数 (閉包の境界・impl が効果変数のままのもの) は返さない。
    pub fn bound_effects(&self, d: &Def, tys: &HashMap<String, String>) -> HashMap<String, Vec<String>> {
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for (k, t, b) in &d.generics {
            let (true, Some(n)) = (k == "type", tys.get(t)) else { continue };
            for bv in crate::check::items(b) {
                let V::L(bx) = bv else { continue };
                let Some(root) = bx.first().and_then(|x| crate::check::resolve_trait_fqn(self, &crate::check::st(x))) else { continue };
                let Some(itargs) = self.impl_targs_of(&root, n) else { continue };
                for (w, g) in crate::check::items(crate::check::tel(bv, 1)).iter().zip(itargs.iter()) {
                    let (Some(wv), Some(gv)) = (crate::check::targ_effs(w), crate::check::targ_effs(g)) else { continue };
                    if let [e] = wv.as_slice() {
                        if d.generics.iter().any(|x| x.0 == "uses" && x.1 == *e) && !gv.iter().any(|u| crate::check::is_effect_var(u)) {
                            out.entry(e.clone()).or_default().extend(gv);
                        }
                    }
                }
            }
        }
        out
    }

    /// `?` のエラー変換 (4.1): `enum e2` が `derive [From]` で、ペイロードがちょうど 1 つで型が `e1` (`Ty::show()` の表記)
    /// と一致するバリアントを引く。型パラメータを持つ `enum` は対象にしない。
    pub fn from_variant(&self, e2: &str, e1: &str) -> FromVariant {
        if !self.from_enums.contains(e2) {
            return FromVariant::None;
        }
        let Some(&i) = self.types.get(e2) else { return FromVariant::None };
        let d = &self.defs[i];
        if d.generics.iter().any(|g| g.0 == "type") {
            return FromVariant::None;
        }
        let hits: Vec<String> = d
            .variants
            .iter()
            .filter(|(_, pl)| pl.len() == 1 && crate::types::from_v(&pl[0], &HashSet::new()).show() == e1)
            .map(|(vn, _)| vn.clone())
            .collect();
        match hits.len() {
            0 => FromVariant::None,
            1 => FromVariant::One(hits[0].clone()),
            _ => FromVariant::Many(hits),
        }
    }

    pub fn add_def(&mut self, mut d: Def) {
        let extra = if d.distinct { distinct_fns(&d) } else { crate::contract_fns::expand(&mut d) };
        self.add_def_one(d);
        for f in extra {
            self.add_def_one(f);
        }
    }

    /// `from` 以降に足した、字面に無い定義 (区別型の `new`・`get`) の番号。
    pub fn synthetic_since(&self, from: usize) -> Vec<usize> {
        (from..self.defs.len()).filter(|&i| self.defs[i].line == 0).collect()
    }

    fn add_def_one(&mut self, d: Def) {
        let idx = self.defs.len();
        match d.kw.as_str() {
            "fn" => {
                if d.body.is_some() {
                    self.funcs.insert(d.name.clone(), idx);
                } else {
                    self.sigs.insert(d.name.clone(), idx);
                }
                if d.is_method() {
                    let mn = d.name.rsplit('.').next().unwrap().to_string();
                    self.method_idx.entry(mn.clone()).or_default().push(idx);
                    if d.has_impls && d.body.is_some() {
                        if let Some(x) = d.trait_side_owner() {
                            self.trait_side.insert((x, mn), idx);
                        }
                    }
                }
            }
            "extern" => {
                self.sigs.insert(d.name.clone(), idx);
            }
            "const" | "static" => {
                if d.kw == "const" {
                    crate::types::note_item_const(&d.name, d.init.as_ref());
                }
                self.consts.insert(d.name.clone(), idx);
            }
            "type" | "enum" | "trait" => {
                self.types.insert(d.name.clone(), idx);
                // デフォルト確保器の短縮名 (`std.vec.Vec` = `alloc.vec.Vec<..., std.alloc.System>` など) も型表に入れる。
                if let Some(short) = crate::types::alloc_std_alias(d.name.as_str()) {
                    self.types.insert(short.to_string(), idx);
                }
                if d.kw == "enum" {
                    if d.derive.iter().any(|x| x == "From") {
                        self.from_enums.insert(d.name.clone());
                    }
                    for (i, (vn, _)) in d.variants.iter().enumerate() {
                        self.variants.insert(format!("{}.{}", d.name, vn), (idx, i));
                    }
                }
            }
            "import" => {
                let tail = d.name.rsplit('.').next().unwrap().to_string();
                self.imports.entry(d.file.clone()).or_default().insert(tail, d.name.clone());
            }
            "impl" => {
                let tgt = match &d.impl_for {
                    V::L(xs) if matches!(xs.first(), Some(V::S(k)) if k == "named" || k == "prim") => text(&xs[1]),
                    V::L(xs) => text(&xs[0]),
                    other => other.dump(),
                };
                self.impls.insert((d.impl_trait.clone(), tgt));
            }
            _ => {}
        }
        self.defs.push(d);
    }

    pub fn expand(&self, segs: &[String], file: &str) -> Vec<String> {
        if let Some(imps) = self.imports.get(file) {
            if let Some(full) = imps.get(&segs[0]) {
                let mut v: Vec<String> = full.split('.').map(String::from).collect();
                v.extend_from_slice(&segs[1..]);
                return v;
            }
        }
        segs.to_vec()
    }

    pub fn resolve(&self, segs: &[String], file: &str) -> Option<Resolved> {
        crate::s5_meter::count_active("resolve");
        let segs = Self::expand_alias_segs(segs);
        if segs.is_empty() {
            // `t.id(f)()` のように、呼び出しの結果を呼ぶ式は名前の道を持たない。
            // 範囲外の添字で panic せず、未解決（None）として普通の診断の道へ渡す。
            return None;
        }
        if segs.len() == 1 {
            let pre = match segs[0].as_str() {
                "Some" => Some(("Option", "Some")),
                "None" => Some(("Option", "None")),
                "Ok" => Some(("Result", "Ok")),
                "Err" => Some(("Result", "Err")),
                _ => None,
            };
            if let Some((en, vn)) = pre {
                return Some(Resolved {
                    target: Target::Variant(en.to_string(), vn.to_string()),
                    name: format!("{}.{}", en, vn),
                    rest: vec![],
                });
            }
        }
        let segs: Vec<String> = if PRIMS.contains(&segs[0].as_str()) {
            let m = if INTS.contains(&segs[0].as_str()) || segs[0] == "f32" || segs[0] == "f64" {
                "num".to_string()
            } else {
                segs[0].clone()
            };
            let mut v = vec!["core".to_string(), m];
            v.extend_from_slice(&segs);
            v
        } else {
            self.expand(&segs, file)
        };
        for k in (1..=segs.len()).rev() {
            let fq = segs[..k].join(".");
            let rest = segs[k..].to_vec();
            let target = if let Some(&i) = self.funcs.get(&fq) {
                Target::Fn(i)
            } else if let Some(&i) = self.consts.get(&fq) {
                Target::Const(i)
            } else if let Some(&(ei, vi)) = self.variants.get(&fq) {
                Target::Variant(self.defs[ei].name.clone(), self.defs[ei].variants[vi].0.clone())
            } else if self.natives.contains(&fq) {
                Target::Native(fq.clone())
            } else if let Some(&i) = self.types.get(&fq) {
                Target::Type(i)
            } else if let Some(&i) = self.sigs.get(&fq) {
                Target::Sig(i)
            } else {
                continue;
            };
            return Some(Resolved { target, name: fq, rest });
        }
        if segs.len() >= 4
            && segs[0] == "core"
            && matches!(segs[1].as_str(), "num" | "bool" | "char")
            && PRIMS.contains(&segs[2].as_str())
        {
            let nm = format!("{}.{}", segs[2], segs[3]);
            if known_num(&segs[3]) {
                return Some(Resolved { target: Target::Native(nm.clone()), name: nm, rest: segs[4..].to_vec() });
            }
            if num_const(&segs[2], &segs[3]) {
                return Some(Resolved { target: Target::Value(nm.clone()), name: nm, rest: segs[4..].to_vec() });
            }
        }
        None
    }

    /// 完全修飾名 (型の FQN など、推論が決めた名前) の定義を引く。`import` の展開はしない (S5-4: 下ろしが `resolve` を引き直さない入口)。
    pub fn lookup_fqn(&self, name: &str) -> Option<Target> {
        let segs: Vec<String> = name.split('.').map(String::from).collect();
        let fq = Self::expand_alias_segs(&segs).join(".");
        Some(if let Some(&i) = self.funcs.get(&fq) {
            Target::Fn(i)
        } else if let Some(&i) = self.consts.get(&fq) {
            Target::Const(i)
        } else if let Some(&(ei, vi)) = self.variants.get(&fq) {
            Target::Variant(self.defs[ei].name.clone(), self.defs[ei].variants[vi].0.clone())
        } else if self.natives.contains(&fq) {
            Target::Native(fq.clone())
        } else if let Some(&i) = self.types.get(&fq) {
            Target::Type(i)
        } else if let Some(&i) = self.sigs.get(&fq) {
            Target::Sig(i)
        } else {
            return None;
        })
    }

    /// `std.vec.Vec.new` → `alloc.vec.Vec.new` のように、デフォルト確保器の短縮名 (`std..`) を
    /// 正式名 (`alloc..`) に置き換える。短縮名がプレフィックスに続く場合も同様に置き換える。
    pub(crate) fn expand_alias_segs_pub(segs: &[String]) -> Vec<String> {
        Self::expand_alias_segs(segs)
    }

    fn expand_alias_segs(segs: &[String]) -> Vec<String> {
        for (std, alloc, _) in crate::types::ALLOC_ALIASES {
            let std_segs: Vec<&str> = std.split('.').collect();
            let n = std_segs.len();
            if segs.len() >= n && segs.iter().zip(std_segs).all(|(s, a)| *s == *a) {
                let alloc_segs: Vec<&str> = alloc.split('.').collect();
                let mut v: Vec<String> = alloc_segs.iter().map(|s| s.to_string()).collect();
                v.extend_from_slice(&segs[n..]);
                return v;
            }
        }
        segs.to_vec()
    }

    pub fn fn_def(&self, r: &Resolved) -> Option<&Def> {
        match r.target {
            Target::Fn(i) | Target::Sig(i) => Some(&self.defs[i]),
            _ => None,
        }
    }
}

#[allow(dead_code)]
pub fn btree<T: Ord + Clone>(xs: &HashSet<T>) -> BTreeSet<T> {
    xs.iter().cloned().collect()
}
