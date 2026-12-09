//! 名前付きの列挙子 (設計_改修計画 C4・TYP-7): 構築 `t.Shape.Rect { w: 1, h: 2 }` とパターン `t.Shape.Rect { w: a, h: b }` を、
//! 宣言の欄の順の位置の形 (`Call` / `PVariant`) へ書き換える。型検査・借用・移動・網羅性・KIR・VM・ネイティブは位置の
//! payload だけを知っていればよく、名前の検査 (未知・重複・不足の欄、位置の形での構築・分解) はこの 1 か所に集める。
//!
//! 欄の評価順は書いた順 (構造体のリテラルと同じ)。書いた順が宣言の順と違い、リテラル以外の欄が 2 つ以上あるときは、
//! 書いた順の一時の `let` に束ねてから位置の形で組む。`Program` の組み立て
//! (`cli::build_program_with`) の `derive_json::expand` と `infer::run` の前で 1 回だけ走る。
//!
//! 位置で 2 つ以上のペイロードを持つ列挙子 (E2088) とその使用 (E2089) も、ここで数える。`ksn fix` は欄の名前を
//! 型から機械的に作る (`proposed_names`)。診断の文面の `[fields: a, b]` を直し手 (`fixes.rs`) が読む。

use crate::check::{items, st, strs as strs_of, tag, tel, Diag};
use crate::parser::{ndl, number_nodes, strs, unpack_pos, V};
use crate::program::{Def, Program, Target};

/// 位置の欄の仮の名前 (`ksn fix` が付ける。人が付け直す前提)。型の見かけだけから決める: 基本型は型名 (`u32`・`bool`・`str`) に
/// 出てくる順の `_1`・`_2`… (基本型の名前だけでは予約語になるので、1 つでも必ず付ける)、名前付きの型はその型名の snake_case
/// (同じ名前が 2 つ以上のときだけ `_1`・`_2`… を付ける)、参照・ポインタは指す先、配列・切り口は `items`、それ以外は `value`。
pub fn proposed_names(tys: &[V]) -> Vec<String> {
    let base: Vec<(String, bool)> = tys.iter().map(base_name).collect();
    base.iter()
        .enumerate()
        .map(|(i, (b, always))| {
            if *always || base.iter().filter(|x| x.0 == *b).count() > 1 {
                format!("{}_{}", b, base[..=i].iter().filter(|x| x.0 == *b).count())
            } else {
                b.clone()
            }
        })
        .collect()
}

/// (名前の元, 必ず番号を付けるか)。
fn base_name(t: &V) -> (String, bool) {
    let n = match tag(t).as_str() {
        "prim" => return (st(tel(t, 1)), true),
        "named" => snake(st(tel(t, 1)).rsplit('.').next().unwrap_or("value")),
        "ref" | "ptr" => return base_name(tel(t, 2)),
        "array" | "slice" => "items".to_string(),
        _ => "value".to_string(),
    };
    if crate::lexer::KEYWORDS.contains(&n.as_str()) || n.is_empty() {
        (format!("{}_value", n), false)
    } else {
        (n, false)
    }
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

struct Var {
    /// 欄の名前 (名前付きなら宣言のもの、位置で 2 つ以上なら `proposed_names`)。
    names: Vec<String>,
    /// 列挙子の完全な名前。
    full: String,
    /// 位置で 2 つ以上のペイロード (まだ名前付きに直していない)。
    positional: bool,
    /// ペイロードの数。
    n: usize,
}

/// 列挙子として引く。位置 1 つ・欄なしの列挙子と、列挙子でないものは `None`。
fn lookup(p: &Program, segs: &[String], file: &str) -> Option<Var> {
    let r = p.resolve(segs, file)?;
    let Target::Variant(en, vn) = &r.target else { return None };
    if !r.rest.is_empty() {
        return None;
    }
    let d = &p.defs[*p.types.get(en)?];
    let tys = &d.variants.iter().find(|x| &x.0 == vn)?.1;
    let full = format!("{}.{}", en, vn);
    match d.variant_fields.iter().find(|x| &x.0 == vn) {
        Some((_, names)) => Some(Var { names: names.clone(), full, positional: false, n: tys.len() }),
        None if tys.len() >= 2 => Some(Var { names: proposed_names(tys), full, positional: true, n: tys.len() }),
        None => None,
    }
}

/// 位置の欄が 1 つ以下の列挙子か (`{ }` で書けない列挙子)。
fn plain_variant(p: &Program, segs: &[String], file: &str) -> Option<String> {
    let r = p.resolve(segs, file)?;
    let Target::Variant(en, vn) = &r.target else { return None };
    r.rest.is_empty().then(|| format!("{}.{}", en, vn))
}

struct Cx<'a> {
    p: &'a Program,
    file: &'a str,
    diags: Vec<(usize, String)>,
    changed: bool,
}

impl Cx<'_> {
    fn err(&mut self, pos: usize, msg: String) {
        self.diags.push((pos, msg));
    }

    /// 位置の形の使用 (`Rect(a, b)`・`Rect(a, b) =>`)。`fixable` なら直し手が読む `[fields: ..]` を付ける。
    fn positional_use(&mut self, pos: usize, v: &Var, fixable: bool, what: &str) {
        let short = v.full.rsplit('.').next().unwrap_or("").to_string();
        let how = if v.positional { "will have named fields once its declaration is named (`ksn fix` renames both)" } else { "has named fields" };
        let msg = if fixable {
            format!("the variant `{}` {}: {} it as `{} {{ {}: .. }}`, not positionally [fields: {}]", v.full, how, what, short, v.names.join(": .., "), v.names.join(", "))
        } else {
            format!("the variant `{}` has named fields: it cannot be used {} (write `{} {{ name: .. }}`; there is no automatic fix)", v.full, what, short)
        };
        self.err(pos, msg);
    }

    fn walk(&mut self, v: &mut V) {
        match v {
            V::L(xs) => xs.iter_mut().for_each(|x| self.walk(x)),
            V::Node(..) => {
                let skip = usize::from(self.rewrite(v));
                if let V::Node(_, fs, _, _) = v {
                    fs.iter_mut().skip(skip).for_each(|x| self.walk(x));
                }
            }
            _ => {}
        }
    }

    /// 書き換えたか、先頭の子 (`Path` / 名前) を `walk` の検査から外すなら `true`。
    fn rewrite(&mut self, v: &mut V) -> bool {
        let V::Node(kind, fs, pos, _) = v else { return false };
        let pos = *pos;
        match *kind {
            "StructLit" => {
                let segs: Vec<String> = st(&fs[0]).split('.').map(String::from).collect();
                match lookup(self.p, &segs, self.file) {
                    Some(var) if !var.positional => {
                        let (names, full) = (&var.names, &var.full);
                        let lit: Vec<(String, V)> = items(&fs[1]).iter().map(|f| (st(&items(f)[0]), items(f)[1].clone())).collect();
                        let mut bad = false;
                        for (i, (n, _)) in lit.iter().enumerate() {
                            if !names.contains(n) {
                                self.err(pos, format!("the variant `{}` has no field `{}` (fields: {})", full, n, names.join(", ")));
                                bad = true;
                            } else if lit[..i].iter().any(|(m, _)| m == n) {
                                self.err(pos, format!("the field `{}` of the variant `{}` is written twice", n, full));
                                bad = true;
                            }
                        }
                        let mut args: Vec<V> = vec![];
                        for n in names {
                            match lit.iter().find(|(m, _)| m == n) {
                                Some((_, e)) => args.push(e.clone()),
                                None => {
                                    self.err(pos, format!("missing field `{}` in the variant `{}` (write every field as `name: value`)", n, full));
                                    bad = true;
                                }
                            }
                        }
                        if !bad {
                            let callee = ndl(pos, "Path", vec![strs(&segs), V::Nil]);
                            let in_order = lit.iter().map(|(n, _)| names.iter().position(|m| m == n)).is_sorted();
                            let is_lit = |e: &V| nname_is(e, "Lit");
                            if !in_order && lit.iter().filter(|(_, e)| !is_lit(e)).count() >= 2 {
                                // 書いた順に束ねる。束ねた欄は宣言の位置で一時の名前の参照に置き換える。
                                let mut stmts: Vec<V> = vec![];
                                for (i, (n, e)) in lit.iter().enumerate() {
                                    if is_lit(e) {
                                        continue;
                                    }
                                    let tmp = format!("enum_field{}_{}", pos, i);
                                    let pat = ndl(pos, "PBind", vec![V::S(tmp.clone()), V::B(false)]);
                                    stmts.push(ndl(pos, "Let", vec![pat, V::B(false), V::Nil, e.clone()]));
                                    args[names.iter().position(|m| m == n).unwrap()] = ndl(pos, "Path", vec![strs(&[tmp]), V::Nil]);
                                }
                                stmts.push(ndl(pos, "ExprStmt", vec![ndl(pos, "Call", vec![callee, V::L(args), V::Nil])]));
                                *v = ndl(pos, "Block", vec![V::L(stmts)]);
                            } else {
                                *v = ndl(pos, "Call", vec![callee, V::L(args), V::Nil]);
                            }
                            self.changed = true;
                            return true;
                        }
                    }
                    Some(var) => self.err(pos, format!("the variant `{}` is declared with {} unnamed payloads (E2088): name its fields first", var.full, var.n)),
                    None => {
                        if let Some(full) = plain_variant(self.p, &segs, self.file) {
                            self.err(pos, format!("the variant `{}` has no named fields: write it without `{{ }}`", full));
                        }
                    }
                }
            }
            "PStruct" => {
                let segs = strs_of(&fs[0]);
                match lookup(self.p, &segs, self.file) {
                    Some(var) if !var.positional => {
                        let (names, full) = (&var.names, &var.full);
                        let pats: Vec<(String, V)> = items(&fs[1]).iter().map(|f| (st(&items(f)[0]), items(f)[1].clone())).collect();
                        let mut bad = false;
                        for (i, (n, _)) in pats.iter().enumerate() {
                            if !names.contains(n) {
                                self.err(pos, format!("the variant `{}` has no field `{}` (fields: {})", full, n, names.join(", ")));
                                bad = true;
                            } else if pats[..i].iter().any(|(m, _)| m == n) {
                                self.err(pos, format!("the field `{}` of the variant `{}` is matched twice", n, full));
                                bad = true;
                            }
                        }
                        if !bad {
                            let sub: Vec<V> = names
                                .iter()
                                .map(|n| pats.iter().find(|(m, _)| m == n).map(|(_, q)| q.clone()).unwrap_or_else(|| ndl(pos, "PWild", vec![])))
                                .collect();
                            *v = ndl(pos, "PVariant", vec![strs(&segs), V::L(sub)]);
                            self.changed = true;
                            return true;
                        }
                    }
                    Some(var) => self.err(pos, format!("the variant `{}` is declared with {} unnamed payloads (E2088): name its fields first", var.full, var.n)),
                    None => {
                        if let Some(full) = plain_variant(self.p, &segs, self.file) {
                            self.err(pos, format!("the variant `{}` has no named fields: write it without `{{ }}`", full));
                        }
                    }
                }
            }
            "Call" if nname_is(&fs[0], "Path") => {
                let segs = strs_of(&items_of(&fs[0])[0]);
                if let Some(var) = lookup(self.p, &segs, self.file) {
                    self.positional_use(pos, &var, true, "construct");
                    return true;
                }
            }
            "PVariant" => {
                let segs = strs_of(&fs[0]);
                if let Some(var) = lookup(self.p, &segs, self.file) {
                    self.positional_use(pos, &var, true, "match");
                    return true;
                }
            }
            "Path" | "PPath" => {
                let segs = strs_of(&fs[0]);
                if segs.len() >= 2 || segs.first().map_or(false, |s| s.chars().next().map_or(false, |c| c.is_uppercase())) {
                    if let Some(var) = lookup(self.p, &segs, self.file) {
                        self.positional_use(pos, &var, false, "as a value or bare pattern");
                    }
                }
            }
            _ => {}
        }
        false
    }
}

fn nname_is(v: &V, k: &str) -> bool {
    matches!(v, V::Node(n, ..) if *n == k)
}

fn items_of(v: &V) -> &[V] {
    match v {
        V::Node(_, fs, _, _) => fs,
        _ => &[],
    }
}

/// 位置の payload が 2 つ以上の列挙子 (E2088)。
fn positional_multi(d: &Def) -> Vec<(String, usize)> {
    d.variants
        .iter()
        .filter(|(vn, tys)| tys.len() >= 2 && !d.variant_fields.iter().any(|x| &x.0 == vn))
        .map(|(vn, tys)| (vn.clone(), tys.len()))
        .collect()
}

/// 名前付きの列挙子の構築・パターンを位置の形へ書き換え、字面の誤りを `src_diags` に足す。
pub fn run(p: &mut Program) {
    let any_special = p.defs.iter().any(|d| d.kw == "enum" && (!d.variant_fields.is_empty() || !positional_multi(d).is_empty()));
    let mut diags: Vec<Diag> = vec![];
    for d in p.defs.iter().filter(|d| d.kw == "enum" && d.line != 0) {
        for (vn, n) in positional_multi(d) {
            let tys = &d.variants.iter().find(|x| x.0 == vn).unwrap().1;
            diags.push(Diag {
                file: d.file.clone(),
                code: "E2088".into(),
                fqn: d.name.clone(),
                line: d.line,
                col: 0,
                msg: format!(
                    "the variant `{}` carries {} unnamed payloads: with two or more payloads, name every field (`{} {{` then `name: Type` on one line each, then `}}`); `ksn fix` names them from their types [fields: {}]",
                    vn,
                    n,
                    vn,
                    proposed_names(tys).join(", ")
                ),
            });
        }
    }
    let mut rewritten: Vec<(usize, Option<V>, Option<V>)> = vec![];
    if any_special {
        for i in 0..p.defs.len() {
            let d = &p.defs[i];
            if d.body.is_none() && d.init.is_none() {
                continue;
            }
            let mut cx = Cx { p, file: &d.file, diags: vec![], changed: false };
            let mut body = d.body.clone();
            let mut init = d.init.clone();
            if let Some(b) = body.as_mut() {
                cx.walk(b);
            }
            if let Some(b) = init.as_mut() {
                cx.walk(b);
            }
            for (pos, msg) in cx.diags {
                let (line, col) = unpack_pos(pos);
                diags.push(Diag { file: d.file.clone(), code: "E2089".into(), fqn: d.name.clone(), line, col, msg });
            }
            if cx.changed {
                if let Some(b) = body.as_mut() {
                    number_nodes(b, &mut 0);
                }
                if let Some(b) = init.as_mut() {
                    number_nodes(b, &mut 0);
                }
                rewritten.push((i, body, init));
            }
        }
    }
    for (i, body, init) in rewritten {
        p.defs[i].body = body;
        p.defs[i].init = init;
    }
    p.src_diags.extend(diags);
}
