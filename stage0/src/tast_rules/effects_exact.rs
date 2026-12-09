//! 規則 X (効果の完全一致、設計_書き方は1通り.md 12 章の D5・D13、設計_ksnhとロック.md 3.4)。
//!
//! 関数の宣言の `uses` / `panics` は、本体から求めた効果と完全に一致していなければならない (広すぎても狭すぎても誤り)。
//! 省略は誤り (D13、E4020)。トレイトの実装のメソッドだけは、本体ではなく `impl` 行で約束した効果 (トレイトの宣言を
//! impl 行の実引数で実体化したもの) と一致させる (`impl_exact`)。違反は E4025。メッセージの末尾の
//! ``write `uses [..] panics ..` `` を `ksn fix` が読んで宣言を書き直す (fixes.rs)。
//!
//! 本体の効果は TAST の解決先 (`Call`/`MCall` の `res`) で求める: 呼び出し先の宣言の効果の和 + 整数の算術・添字の `panics may`。
//! 呼び出し先が決まらない (`Methods`・`Unknown`・型が決まらない算術・効果変数を関数の値で埋める呼び出し) ときは `uncertain` とし、
//! 完全一致の検査は黙る (狭すぎる側は E4001 / E4002 が見る)。クロージャの本体の効果は、定義した関数の効果に数える
//! (`Fn` 境界の効果変数の実体化の近似。呼ばれない閉包だけ過大になる)。

use std::collections::BTreeSet;

use crate::check::{covers, is_effect_var, is_panic_var, Diag};
use crate::parser::V;
use crate::program::{Def, Program};
use crate::tast::{Callee, TExpr, TKind, Tast};
use crate::types::Ty;

/// 階層で包含される要素 (io と io.fs) は広い方だけを残す (効果の表の約め。効果変数は先に外す)。
fn reduce(v: &[String]) -> Vec<String> {
    let s: Vec<String> = v.iter().filter(|e| !is_effect_var(e)).cloned().collect();
    crate::effects::reduce(&s)
}

pub fn header(uses: &[String], may: bool) -> String {
    format!("uses [{}] panics {}", reduce(uses).join(", "), if may { "may" } else { "never" })
}

/// 本体の効果。`uncertain` が空でないとき (決まらない) は `uses` / `may` は確実な分だけ。
pub struct Actual {
    pub uses: BTreeSet<String>,
    pub may: bool,
    /// 決まらない理由の鍵 (固定の名前。`KSN_D5_STATS` の出力と tests/uncertain_floor.json の行の名前)。
    pub uncertain: BTreeSet<&'static str>,
    pub why: String,
    /// 決まらない呼び出しの (行, 理由の鍵)。D5 はこの呼び出しだけを除いて比べ、呼び出しごとに E4035 を出す (段 2a の EF17)。
    pub sites: Vec<(usize, &'static str)>,
    /// 本体が流す自分の panic 変数 (呼び先の panic 変数を呼び出し元の panic 変数で当てはめた)。具体の `may` には数えない。
    pub pvars: BTreeSet<String>,
}

fn unc(a: &mut Actual, line: usize, why: &'static str) {
    a.uncertain.insert(why);
    if !a.sites.contains(&(line, why)) {
        a.sites.push((line, why));
    }
}

fn is_int(t: &Ty) -> Option<bool> {
    match t.strip() {
        Ty::Prim(n) => Some(!matches!(n.as_str(), "f32" | "f64" | "bool" | "char" | "str")),
        // `Wrapping<T>` / `Saturating<T>` の演算は溢れても panic しない (決定 29)。
        Ty::Named(n, ..) if n == "core.num.Wrapping" || n == "core.num.Saturating" => Some(false),
        _ => None,
    }
}

pub fn actual(p: &Program, d: &Def, body: &TExpr) -> Actual {
    let mut a = Actual { uses: BTreeSet::new(), may: false, uncertain: BTreeSet::new(), why: String::new(), sites: vec![], pvars: BTreeSet::new() };
    let tr = super::effects_inst::trust_of(d, body);
    // 信じる束縛 (仮引数・注釈つきの let) へ入る値の型の効果実引数が分からない形は決まらない (EF17 の再レビュー。fail-closed)。
    for (line, v) in super::effects_inst::flows(p, d, body) {
        if matches!(v, super::effects_inst::Verdict::Unknown) {
            unc(&mut a, line, "effect-arg-unknown");
        }
    }
    // `let` で束縛した名前の型 (関数の値の効果を引く)。
    let mut lets: std::collections::HashMap<String, Ty> = Default::default();
    super::impl_sig::walk(body, &mut |e| {
        if let TKind::Block(ss) = &e.kind {
            for st in ss {
                if let crate::tast::TStmt::Let { pat, .. } = st {
                    if let Some((n, t, _)) = pat.info.as_ref().and_then(|i| i.bind.clone()) {
                        lets.insert(n, t);
                    }
                }
            }
        }
        match &e.kind {
        // 段 6 の Below: 固定長配列 `[T; N]` を、上端が N 未満の範囲型の `x.get()` で引く添字は panic しない (E4003・下ろし・検算器と同じ判定)。
        TKind::Index { base, index } => {
            let below = matches!(&index.kind, TKind::MCall { recv, name, args }
                if name == "get" && args.is_empty()
                    && matches!(recv.ty.strip(), Ty::Named(n, _, _) if p.types.get(n).and_then(|&i| p.defs[i].range).is_some_and(|(lo, hi)|
                        lo >= 0 && matches!(base.ty.strip(), Ty::Array(_, Some(len)) if hi >= 0 && (hi as u128) < *len))));
            if !below {
                a.may = true;
            }
        }
        // `for x in it`: ユーザーの型の反復子は `next` の効果を持つ (暗黙の呼び出し)。型が決まらなければ決まらない。
        TKind::Other { name: "For", children } => match children.first().map(|c| c.ty.strip().clone()) {
            Some(Ty::Named(n, _, _)) if p.types.contains_key(&n) && matches!(p.defs[p.types[&n]].kw.as_str(), "type" | "enum") => {
                let nx = format!("{}.next", n);
                let mut found = false;
                for c in p.defs.iter().filter(|c| c.kw == "fn" && c.has_impls && c.name == nx) {
                    found = true;
                    if c.uses.iter().any(|u| is_effect_var(u)) || c.panics.as_deref().map_or(false, is_panic_var) {
                        unc(&mut a, e.line, "for-next-effect-var");
                    }
                    a.uses.extend(c.uses.iter().filter(|u| !is_effect_var(u)).cloned());
                    if c.panics.as_deref() == Some("may") {
                        a.may = true;
                    }
                }
                if !found {
                    unc(&mut a, e.line, "for-next-missing");
                }
            }
            Some(Ty::Named(..)) | Some(Ty::Array(..)) | Some(Ty::Slice(..)) | Some(Ty::Ref(..)) => {}
            _ => {
                unc(&mut a, e.line, "for-iterable-type");
                a.why = format!("for iterable type line {}", e.line);
            }
        },
        // 段 1b の DV: 正のリテラルでの `/` `%` は panic しない (下ろし・E4004 と同じ判定)。
        TKind::Binary { op, rhs, .. }
            if matches!(op.as_str(), "/" | "%") && matches!(&rhs.kind, TKind::Lit(s) if crate::kir_lower::pos_int_lit_text(s)) => {}
        // 段 6 の NonZero: 下端が 1 以上の範囲型の `x.get()` で割る `/` `%` は 0 除算も溢れも起きない (下ろし・E4004・検算器と同じ判定)。
        TKind::Binary { op, rhs, .. }
            if matches!(op.as_str(), "/" | "%")
                && matches!(&rhs.kind, TKind::MCall { recv, name, args }
                    if name == "get" && args.is_empty() && matches!(recv.ty.strip(), Ty::Named(n, _, _) if p.types.get(n).and_then(|&i| p.defs[i].range).is_some_and(|(lo, _)| lo >= 1))) => {}
        TKind::Binary { op, lhs, .. } if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%") => match is_int(&lhs.ty) {
            Some(true) => a.may = true,
            Some(false) => {}
            None => { unc(&mut a, e.line, "binop-type"); a.why = format!("binop-type {} line {}", lhs.ty.show(), e.line); }
        },
        TKind::Unary { op, operand } if op == "-" => match is_int(&operand.ty) {
            Some(true) => a.may = true,
            Some(false) => {}
            None => {
                unc(&mut a, e.line, "neg-type");
            }
        },
        TKind::Call { args, .. } | TKind::MCall { args, .. } => {
            // 束縛した関数の値 (`let f = m.g; f()`・フィールド・戻り値) の呼び出しは、値の型が持つ効果 (型検査の `call_closure` と同じ)。
            if let (TKind::Call { .. }, Some(Callee::Local(n))) = (&e.kind, &e.res) {
                if !n.is_empty() && crate::infer::fn_param_effects(d, n).is_none() && param_bound_effects(d, n).is_none() {
                    if let Some(Ty::Closure { id: None, eff: crate::types::Eff(Some(info)), .. }) = lets.get(n).map(|t| t.strip()) {
                        a.uses.extend(info.uses.iter().filter(|u| !is_effect_var(u)).cloned());
                        if info.may == Some(true) {
                            a.may = true;
                        }
                    }
                }
            }
            // `pre` を持つ `panics never` の関数の呼び出しは、呼ぶ直前に実行時の確かめ (違反は panic) が入る (`kir_lower.rs::call_def`)。
            let pre_callees: Vec<usize> = match &e.res {
                Some(Callee::Def(ci)) => vec![*ci],
                Some(Callee::Methods(v)) => v.clone(),
                _ => vec![],
            };
            if pre_callees.iter().any(|&i| !p.defs[i].pre.is_empty() && p.defs[i].panics.as_deref() == Some("never")) {
                a.may = true;
            }
            let name = if let TKind::MCall { name, .. } = &e.kind { name.as_str() } else { "" };
            match &e.res {
                Some(Callee::Def(ci)) => def_call(p, d, &tr, &p.defs[*ci], e, args, &mut a),
                // 同じ名前・同じ効果の宣言の候補 (`.sig` と本体など) は 1 つに決まったのと同じ。
                Some(Callee::Methods(v)) if !v.is_empty() && v.iter().all(|i| p.defs[*i].name == p.defs[v[0]].name && p.defs[*i].uses == p.defs[v[0]].uses && p.defs[*i].panics == p.defs[v[0]].panics) => {
                    def_call(p, d, &tr, &p.defs[v[0]], e, args, &mut a)
                }
                Some(Callee::Methods(v)) if !v.is_empty() => {
                    // 候補の効果がすべて同じなら (`len` など) 一意に決まったのと同じ。違えば決まらない。
                    let eff = |c: &Def| {
                        let u: Vec<String> = c.uses.iter().filter(|x| !is_effect_var(x)).cloned().collect();
                        (reduce(&u), c.panics.as_deref() == Some("may"), c.uses.iter().any(|x| is_effect_var(x)) || c.panics.as_deref().map_or(false, is_panic_var))
                    };
                    let first = eff(&p.defs[v[0]]);
                    if first.2 || v.iter().any(|i| eff(&p.defs[*i]) != first) {
                        unc(&mut a, e.line, "ambiguous-methods");
                        a.why = format!("ambiguous {} line {}", v.iter().map(|i| p.defs[*i].name.clone()).collect::<Vec<_>>().join("|"), e.line);
                    } else {
                        a.uses.extend(first.0);
                        if first.1 {
                            a.may = true;
                        }
                    }
                }
                Some(Callee::Variant(..)) => {}
                Some(Callee::Local(n)) => {
                    if let Some((u, pn)) = crate::infer::fn_param_effects(d, n) {
                        for x in u {
                            if !is_effect_var(&x) {
                                a.uses.insert(x);
                            }
                        }
                        if pn == "may" {
                            a.may = true;
                        }
                    } else if let Some((u, pn)) = param_bound_effects(d, n) {
                        // `F: core.ops.Fn<.., E, P>` 境界の値の呼び出し: 境界の効果。変数のままの `E` / `P` は
                        // 宣言の側の変数 (宣言が変数を含むときは一致を検査しない)。
                        for x in u {
                            if !is_effect_var(&x) {
                                a.uses.insert(x);
                            }
                        }
                        if pn == Some(true) {
                            a.may = true;
                        }
                    } else if n.is_empty() {
                        // 式の値の関数 (`t.mk()()`・`(s.f)(x)`): 関数型に書いた効果 (E4001 / E4002 の検査と同じ。EF17)。
                        let fx = if let TKind::Call { callee, .. } = &e.kind {
                            match super::effects_inst::strip_refs(&callee.ty) {
                                Ty::Closure { eff: crate::types::Eff(Some(info)), .. } if info.may.is_some() && info.uses.iter().all(|u| !is_effect_var(u)) => Some((info.uses.clone(), info.may == Some(true))),
                                _ => None,
                            }
                        } else {
                            None
                        };
                        match fx {
                            Some((u, m)) => {
                                a.uses.extend(u);
                                if m {
                                    a.may = true;
                                }
                            }
                            None => {
                                unc(&mut a, e.line, "callee-value");
                                a.why = format!("callee value line {}", e.line);
                            }
                        }
                    }
                }
                Some(Callee::Dyn(ti)) => {
                    // `dyn Tr<..>` の実引数でトレイトの宣言を実体化する (EF17。E4001 / E4002 の検査と同じ)。残る変数が呼び出し元の
                    // 変数なら、本体はその変数を流している (決まる)。
                    let (recv_ty, mname) = match &e.kind {
                        TKind::MCall { recv, name, .. } => (Some(&recv.ty), name.clone()),
                        TKind::Call { callee, .. } => (Some(&callee.ty), if let TKind::Path(s) = &callee.kind { s.last().cloned().unwrap_or_default() } else { String::new() }),
                        _ => (None, String::new()),
                    };
                    let inst = recv_ty.and_then(|t| match super::effects_inst::dyn_of_pub(t) {
                        Ty::Dyn(tr, ta, _) => super::effects_inst::trait_method_effects(p, &tr, &ta.0, &mname),
                        _ => None,
                    });
                    let own = |v: &str| d.generics.iter().any(|g| (g.0 == "uses" || g.0 == "panics") && g.1 == v);
                    match inst {
                        Some((_, u, pn)) if u.iter().all(|x| !is_effect_var(x) || own(x)) && (!is_panic_var(&pn) || own(&pn)) => {
                            a.uses.extend(u.into_iter().filter(|x| !is_effect_var(x)));
                            if pn == "may" {
                                a.may = true;
                            }
                            if is_panic_var(&pn) {
                                a.pvars.insert(pn);
                            }
                        }
                        _ => {
                            let td = &p.defs[*ti];
                            match td.trait_effs.iter().find(|x| x.0 == name) {
                                Some((_, u, pn)) => {
                                    for x in u {
                                        if is_effect_var(x) {
                                            unc(&mut a, e.line, "dyn-effect-var");
                                        } else {
                                            a.uses.insert(x.clone());
                                        }
                                    }
                                    if pn == "may" {
                                        a.may = true;
                                    } else if is_panic_var(pn) {
                                        unc(&mut a, e.line, "dyn-panic-var");
                                    }
                                }
                                None => {
                                    unc(&mut a, e.line, "dyn-method-missing");
                                    a.why = format!("dyn method {} line {}", mname, e.line);
                                }
                            }
                        }
                    }
                }
                // 組み込みの型・derive の型の比較・ハッシュ・複製 (`x.cmp(&y)`・`s.eq(t)`・`acc.clone()`。定義の無い組み込みの impl):
                // impl の効果はトレイトの宣言を超えられない (E4021) ので、core のトレイトの宣言 (`uses [] panics never`) で決まる (EF17)。
                Some(Callee::Unknown) if builtin_call(p, e).is_some() => {
                    let (u, pn) = builtin_call(p, e).unwrap_or_default();
                    a.uses.extend(u);
                    if pn == "may" {
                        a.may = true;
                    }
                }
                // 型パラメータの受け手のメソッド (`a.cmp(b)`・`f.call((x,))`): 境界のトレイトの宣言を境界の実引数で実体化する (EF17)。
                Some(Callee::Unknown) if super::effects_inst::bound_recv_effects(p, d, e).is_some() => {
                    let (u, pn) = super::effects_inst::bound_recv_effects(p, d, e).unwrap_or_default();
                    let own = |v: &str| d.generics.iter().any(|g| (g.0 == "uses" || g.0 == "panics") && g.1 == v);
                    if u.iter().all(|x| !is_effect_var(x) || own(x)) && pn.as_deref().map_or(true, |x| !is_panic_var(x) || own(x)) {
                        a.uses.extend(u.into_iter().filter(|x| !is_effect_var(x)));
                        if pn.as_deref() == Some("may") {
                            a.may = true;
                        }
                        a.pvars.extend(pn.filter(|x| is_panic_var(x)));
                    } else {
                        unc(&mut a, e.line, "callee-unresolved");
                        a.why = format!("bound method with foreign vars line {}", e.line);
                    }
                }
                other => {
                    // `Call` の Path の経路や、解決先が表に無い呼び出し。
                    unc(&mut a, e.line, "callee-unresolved");
                    a.why = format!("callee {:?} line {}", other.as_ref().map(|c| match c { Callee::Methods(v) => format!("Methods{}", v.iter().map(|i| p.defs[*i].name.clone()).collect::<Vec<_>>().join("|")), Callee::Unknown => "Unknown".into(), _ => "other".into() }), e.line);
                }
            }
        }
        _ => {}
        }
    });
    a
}

/// 解決した呼び先 `c` (`Call` / `MCall` の `e`) の効果を本体の効果 `a` に足す。呼び先が効果変数を持つときは、変数を
/// 境界の impl の効果実引数 (EF8)・型に書いた効果実引数 (EF9b)・関数とクロージャの値の型・`Iterator` の impl (E4001 の
/// 検査と同じ束ね方)・呼び出し元の型パラメータの境界 (呼び出し元の変数を流す形) で当てはめ、当てはまらなければ決まらない (EF17)。
fn def_call(p: &Program, d: &Def, t: &super::effects_inst::Trust, c: &Def, e: &TExpr, args: &[TExpr], a: &mut Actual) {
    // `extern` (C の関数) の効果は C 側にあり、本体からは分からない。それを呼ぶ関数 (FFI の包み) の宣言は表明として信じる。
    // 効果の欄 (`uses .. panics ..`。段 2a の EF10) を書いた extern は、宣言の効果を普通の呼び出しと同じく推移させる。
    if c.kw == "extern" && c.panics.is_none() {
        unc(a, e.line, "extern");
        a.why = format!("extern {} line {}", c.name, e.line);
    }
    let var = c.uses.iter().any(|u| is_effect_var(u)) || c.panics.as_deref().map_or(false, is_panic_var);
    let closure_lit = args.iter().any(|x| matches!(x.kind, TKind::Closure { .. }));
    let mut bound = false;
    // 明示型引数 `f::<[io.fs], never>()`: 効果・panic の実引数で宣言を実体化する (E4001 / E4002 の検査と同じ。EF17)。
    let explicit = if var && e.tf.is_some() { crate::check::inst_def_effects(c, &e.etargs.0) } else { None };
    if let Some((u, pn)) = &explicit {
        bound = true;
        a.uses.extend(u.iter().filter(|x| !is_effect_var(x)).cloned());
        if pn.as_deref() == Some("may") {
            a.may = true;
        }
    }
    if var && explicit.is_none() {
        let mut argt: Vec<Ty> = vec![];
        match &e.kind {
            TKind::MCall { recv, .. } => argt.push(super::effects_inst::bind_ty(t, recv)),
            TKind::Call { callee, .. } if c.params.len() > args.len() => argt.push(super::effects_inst::bind_ty(t, callee)),
            _ => {}
        }
        argt.extend(args.iter().map(|x| super::effects_inst::bind_ty(t, x)));
        let off = c.params.len().saturating_sub(argt.len());
        // 型パラメータの境界 `R: Tr<[E]>` で決まる効果変数は、R に渡した値の型の impl の効果実引数から当てはめる
        // (段 2a の EF8。KIR の単相化と同じ `Program::bound_effects`)。
        let mut uses: std::collections::HashMap<String, Vec<String>> = p.bound_effects(c, &arg_type_names(c, args));
        let (cu, cp, pflow) = super::effects_inst::call_binds(p, d, c, off, &argt);
        for (k, v) in cu {
            uses.entry(k).or_default().extend(v);
        }
        let mut panics: std::collections::HashMap<String, bool> = cp;
        // 呼び出し元の panic 変数で当てはめた呼び先の panic 変数 (本体はその変数を流す。E4025 の比べ方を変える)。
        let mut vflow = std::collections::HashMap::new();
        // 呼び出し元の panic 変数を流す形 (`h: &dyn Tr<E, P>` に呼び出し元の `P` の dyn を渡す) は、具体の `may` を足さずに決まる。
        for (k, v) in pflow {
            if d.generics.iter().any(|g| g.0 == "panics" && g.1 == v) && !panics.contains_key(&k) {
                panics.insert(k.clone(), false);
                vflow.insert(k, v);
            }
        }
        let mut flow = std::collections::HashMap::new();
        param_flow_binds(d, c, off, &argt, &mut uses, &mut panics, &mut flow);
        for (k, v) in flow {
            if d.generics.iter().any(|g| g.0 == "panics" && g.1 == v) && !panics.contains_key(&k) {
                panics.insert(k.clone(), false);
                vflow.insert(k, v);
            }
        }
        // 引数の型に現れない変数は、実引数から決まらない自由な変数: 効果変数は何も運ばない (E4001 の検査も束ねない変数を課さない)。
        // panic 変数は呼び出し元が同じ名前の変数か `may` を宣言していなければ E4002 なので、同じ名前なら変数を流す・ほかは `may` とする。
        let mentioned = |v: &str| c.params.iter().any(|(_, t)| mentions(t, v));
        for u in c.uses.iter().filter(|u| is_effect_var(u) && !mentioned(u)) {
            uses.entry(u.clone()).or_default();
        }
        if let Some(pv) = c.panics.as_deref().filter(|x| is_panic_var(x) && !mentioned(x)) {
            panics.entry(pv.to_string()).or_insert(d.panics.as_deref() != Some(pv));
        }
        let pvar = c.panics.as_deref().filter(|x| is_panic_var(x));
        bound = pvar.map_or(true, |x| panics.contains_key(x)) && c.uses.iter().filter(|u| is_effect_var(u)).all(|u| uses.contains_key(u));
        if bound {
            for u in c.uses.iter().filter(|u| is_effect_var(u)) {
                a.uses.extend(uses[u].iter().filter(|x| !is_effect_var(x)).cloned());
            }
            if pvar.map_or(false, |x| panics[x]) {
                a.may = true;
            }
            a.pvars.extend(pvar.and_then(|x| vflow.get(x)).cloned());
        }
    }
    if var && !bound && args.iter().any(|x| matches!(x.ty.strip(), Ty::Closure { .. }) && !matches!(x.kind, TKind::Closure { .. })) {
        unc(a, e.line, "effect-var-callee-fn-value");
    }
    // 効果変数を持つ呼び出し先で、明示型引数から実体が決まる形は決まらない。
    if var && e.tf.is_some() && explicit.is_none() {
        unc(a, e.line, "explicit-targs");
        a.why = format!("explicit targs line {}", e.line);
    }
    // 閉包の本体は定義した関数の効果に数えている (閉包を渡す呼び出しは決まる)。
    if var && !bound && !closure_lit {
        unc(a, e.line, "effect-var-callee");
        a.why = format!("effect var callee {} line {}", c.name, e.line);
    }
    for u in &c.uses {
        if !is_effect_var(u) {
            a.uses.insert(u.clone());
        }
    }
    if c.panics.as_deref() == Some("may") {
        a.may = true;
    }
    // 総称の効果変数の実体が閉包以外 (型パラメータの値) で決まるときは、本体の外の効果。
    if var && !bound && args.iter().any(|x| matches!(x.ty.strip(), Ty::Param(_))) {
        unc(a, e.line, "effect-var-callee-type-param");
    }
}

/// 受け手が組み込みの型・derive の型の、解決先の無いメソッド呼び出し (`x.cmp(&y)`・`acc.clone()`) が、組み込みの impl を
/// 持ちうる core のトレイト (比較・ハッシュ・複製) のメソッドなら、その宣言の効果 (変数を含まないものだけ)。
fn builtin_call(p: &Program, e: &TExpr) -> Option<(Vec<String>, String)> {
    let (rt, name) = match &e.kind {
        TKind::MCall { recv, name, .. } => (&recv.ty, name.clone()),
        TKind::Call { callee, .. } => match &callee.kind {
            TKind::Path(s) if s.len() >= 2 => (&callee.ty, s[s.len() - 1].clone()),
            _ => return None,
        },
        _ => return None,
    };
    // 型実引数を持つ型 (`t.Box<String>` の derive) は、実引数の型がトレイトを満たすかを別の検査が見るので、ここでは決めない。
    match super::effects_inst::strip_refs(rt) {
        Ty::Prim(_) => {}
        Ty::Named(_, a, _) if a.is_empty() => {}
        _ => return None,
    }
    ["core.cmp.Ord", "core.cmp.PartialOrd", "core.cmp.PartialEq", "core.hash.Hash", "core.ops.Clone"]
        .iter()
        .find_map(|tr| super::effects_inst::trait_method_effects(p, tr, &[], &name))
        .filter(|(_, u, pn)| u.iter().all(|x| !is_effect_var(x)) && !is_panic_var(pn))
        .map(|(_, u, pn)| (u, pn))
}

/// 構文 `v` (型) の中に名前 `name` が現れるか。
pub(super) fn mentions(v: &crate::parser::V, name: &str) -> bool {
    match v {
        crate::parser::V::S(x) => x == name,
        crate::parser::V::L(xs) => xs.iter().any(|x| mentions(x, name)),
        _ => false,
    }
}

/// 呼び先 `c` の仮引数の型が境界つきの型パラメータ (`F: Fn<.., EF, PF>`・`R: Read<[E]>`) で、渡した値の型が呼び出し元 `d` の
/// 型パラメータ (同じトレイトの境界を持つ) なら、呼び先の変数を呼び出し元の境界の実引数で当てはめる (呼び出し元の変数を流す形。
/// panics が呼び出し元の変数なら具体の `may` は無い)。EF17。
pub(super) fn param_flow_binds(
    d: &Def,
    c: &Def,
    off: usize,
    argt: &[Ty],
    uses: &mut std::collections::HashMap<String, Vec<String>>,
    panics: &mut std::collections::HashMap<String, bool>,
    pvars: &mut std::collections::HashMap<String, String>,
) {
    use crate::check::{items, st, targ_effs, targ_panic, tel};
    use super::effects_inst::{gen_var, strip_refs};
    let bounds = |def: &Def, n: &str| -> Vec<(String, Vec<crate::parser::V>)> {
        def.generics
            .iter()
            .filter(|g| g.0 == "type" && g.1 == n)
            .flat_map(|g| items(&g.2).iter().filter_map(|b| if let crate::parser::V::L(bx) = b { Some((st(&bx[0]), items(tel(b, 1)).to_vec())) } else { None }).collect::<Vec<_>>())
            .collect()
    };
    let cgn = c.gnames();
    for ((_, pv), at) in c.params.iter().skip(off).zip(argt) {
        let (Ty::Param(cn), Ty::Param(dn)) = (strip_refs(&crate::types::from_v(pv, &cgn)), strip_refs(at)) else { continue };
        let theirs = bounds(d, &dn);
        for (tr, ta) in bounds(c, &cn) {
            let Some((_, da)) = theirs.iter().find(|(t2, _)| *t2 == tr) else { continue };
            for (w, g) in ta.iter().zip(da) {
                // `Tr<E>` と `Tr<[E]>` (効果変数 1 つの集合) のどちらの形でも呼び先の効果変数として当てはめる。
                let one_var = || match targ_effs(w).as_deref() {
                    Some([v]) if c.generics.iter().any(|g| g.0 == "uses" && &g.1 == v) => Some(v.clone()),
                    _ => None,
                };
                if let Some(ev) = gen_var(c, Some(w), "uses").or_else(one_var) {
                    if let Some(set) = targ_effs(g) {
                        uses.entry(ev).or_default().extend(set);
                    }
                } else if let Some(pn) = gen_var(c, Some(w), "panics") {
                    match targ_panic(g).as_deref() {
                        Some("may") => {
                            panics.insert(pn, true);
                        }
                        Some("never") => {
                            panics.entry(pn).or_insert(false);
                        }
                        // 呼び出し元の panic 変数を流す形 (E4001 / E4002 の検査は呼び出し元の宣言がその変数を覆うかを見る)。
                        Some(x) => {
                            pvars.insert(pn, x.to_string());
                        }
                        None => {}
                    }
                }
            }
        }
    }
}

/// 宣言の `uses` の具体名 (効果変数を除く) を縮約したものと、実際の縮約を比べる。
fn same_uses(decl: &[String], act: &BTreeSet<String>) -> bool {
    let a: Vec<String> = act.iter().cloned().collect();
    reduce(decl) == reduce(&a)
}

/// 欄の無い extern で、E4034 の例外 (処理系の panic の入口) に当たるもの (信頼の変換 2.2 の 4)。
const E4034_EXEMPT: &[&str] = &["core.panic.rt_panic"];

/// 型の構文の中の `dyn Tr` で、効果・panic の型パラメータを持つトレイトの実引数を省いたもの (段 2a の EF4 で必須にした。E4036)。
fn dyn_omissions(p: &Program, file: &str, v: &V, out: &mut Vec<String>) {
    match v {
        V::L(xs) => {
            if xs.first().map_or(false, |x| matches!(x, V::S(s) if s == "dyn")) {
                let tr = crate::check::st(crate::check::tel(crate::check::tel(v, 1), 0));
                let written = crate::check::items(crate::check::tel(crate::check::tel(v, 1), 1)).iter().filter(|a| crate::check::tag(a) != "life").count();
                let segs: Vec<String> = tr.split('.').map(|s| s.to_string()).collect();
                let fq = match p.resolve(&segs, file).map(|r| r.target) {
                    Some(crate::program::Target::Type(i)) => p.defs[i].name.clone(),
                    _ => tr.clone(),
                };
                if let Some(t) = p.defs.iter().find(|d| d.kw == "trait" && d.name == fq) {
                    let want = t.generics.iter().filter(|g| g.0 != "life").count();
                    if t.generics.iter().any(|g| g.0 == "uses" || g.0 == "panics") && written < want && !out.contains(&tr) {
                        out.push(tr);
                    }
                }
            }
            xs.iter().for_each(|x| dyn_omissions(p, file, x, out));
        }
        V::Node(_, xs, _, _) => xs.iter().for_each(|x| dyn_omissions(p, file, x, out)),
        _ => {}
    }
}

/// 段 2a の EF4 で既定にした宣言の検査: 欄の無い extern (E4034)、`Fn*` 境界・`dyn` の効果実引数の省略 (E4036)。
fn decl_checks(p: &Program, user: &[usize], out: &mut Vec<Diag>) {
    let leaves = crate::effects::leaves(crate::effects::EFFECT_TABLE_VERSION).join(", ");
    for &di in user {
        let d = &p.defs[di];
        let (ln, col) = crate::parser::unpack_pos(d.line);
        let mk = |code: &str, msg: String| Diag { file: d.file.clone(), code: code.into(), fqn: d.name.clone(), line: ln, col, msg };
        if d.kw == "extern" && d.panics.is_none() && !E4034_EXEMPT.contains(&d.name.as_str()) {
            out.push(mk("E4034", format!("extern {} (link `{}`) has no `uses [..] panics ..`: write the effects of the foreign function after the return type (`ksn fix` does not fill them in; the leaves are {}). An effect that needs approval must also be allowed by the package that uses it", d.name, d.link, leaves)));
        }
        if d.kw == "fn" && d.generics.iter().any(|g| g.1.starts_with("E$")) {
            out.push(mk("E4036", format!("{}: the `Fn*` bound omits its effect arguments; write them explicitly (`F: core.ops.Fn<(..), R, EF, PF>` with `EF: uses, PF: panics`, `uses [.., EF]` and `panics PF`) (`ksn fix` で直せる)", d.name)));
        }
        let mut miss = vec![];
        for (_, t) in &d.params {
            dyn_omissions(p, &d.file, t, &mut miss);
        }
        dyn_omissions(p, &d.file, &d.ret, &mut miss);
        for (_, t, _) in &d.fields {
            dyn_omissions(p, &d.file, t, &mut miss);
        }
        for (_, ts) in &d.variants {
            ts.iter().for_each(|t| dyn_omissions(p, &d.file, t, &mut miss));
        }
        if let Some(b) = &d.body {
            dyn_omissions(p, &d.file, b, &mut miss);
        }
        for tr in miss {
            out.push(mk("E4036", format!("{}: `dyn {}` omits the effect arguments of the trait; write them (`dyn {}<E, P>` with effect variables of the type or function, or concrete `uses [..]` and `never` / `may`)", d.name, tr, tr)));
        }
        bare_fn_bound_args(d, out);
    }
}

/// `Fn*` 境界の効果・panic の実引数は `[..]`・`never` / `may`・宣言した変数だけ。角括弧の無い名前 (`process`・`state`・
/// 宣言の無い `X`) は、検査器がどの効果にも数えず素通りしていた (name_checks は `[..]` の中しか見ない) ので拒む。
/// 親の名前は E4032、ほかは E4033。葉か綴りの近い葉が 1 つなら、`ksn fix` が `[..]` の並びに置き換える。
fn bare_fn_bound_args(d: &Def, out: &mut Vec<Diag>) {
    use crate::check::{items, st, tag, tel};
    use crate::effects::{check_name, NameCheck, EFFECT_TABLE_VERSION as VER};
    let (ln, def_col) = crate::parser::unpack_pos(d.line);
    let text = std::fs::read_to_string(&d.file).ok().and_then(|t| t.lines().nth(ln.wrapping_sub(1)).map(String::from)).unwrap_or_default();
    // 名前の列: 見出しの行で `, 名前,` か `, 名前>` の形で最初に現れる所 (無ければ定義の列。fix は名前が一致しなければ当てない)。
    let col_of = |nm: &str| [",", ">"].iter().find_map(|end| text.find(&format!(", {}{}", nm, end))).map_or(def_col, |b| text[..b + 2].chars().count() + 1);
    let mut scopes: Vec<Vec<&(String, String, V)>> = vec![d.generics.iter().collect()];
    for (_, mg) in &d.trait_method_generics {
        scopes.push(d.generics.iter().chain(mg.iter()).collect());
    }
    let mut seen: Vec<String> = vec![];
    for gs in &scopes {
        for g in gs.iter().filter(|g| g.0 == "type") {
            for b in items(&g.2) {
                let V::L(bx) = b else { continue };
                if !st(&bx[0]).starts_with("core.ops.Fn") {
                    continue;
                }
                let targs = items(tel(b, 1));
                for (k, kind) in [(2usize, "uses"), (3, "panics")] {
                    let Some(v) = targs.get(k).filter(|v| tag(v) == "named") else { continue };
                    let nm = st(tel(v, 1));
                    if gs.iter().any(|x| x.0 == kind && x.1 == nm) || seen.contains(&nm) {
                        continue;
                    }
                    seen.push(nm.clone());
                    let col = col_of(&nm);
                    let diag = |code: &str, msg: String| Diag { file: d.file.clone(), code: code.into(), fqn: d.name.clone(), line: ln, col, msg };
                    let at = format!("in the `Fn*` bound of `{}` in {}", g.1, d.name);
                    if kind == "panics" {
                        out.push(diag("E4033", format!("panic argument `{}` {} is not `never`, `may` or a panic variable declared by the function (`{}: panics`)", nm, at, nm)));
                        continue;
                    }
                    let msg = match check_name(&nm, VER) {
                        _ if is_effect_var(&nm) => format!("declare `{}: uses` on the function or write a list of leaves `[..]`", nm),
                        NameCheck::Parent(_) => {
                            let fb = crate::effects::reduce_v(VER, &crate::effects::v1_to_v2(&nm).iter().map(|x| x.to_string()).collect::<Vec<_>>());
                            out.push(diag("E4032", format!("effect `{}` {} is a parent name written without `[..]`; an effect argument is a list of leaves or an effect variable. Write the leaves the closure may use, otherwise `[{}]`", nm, at, fb.join(", "))));
                            continue;
                        }
                        NameCheck::Ok => format!("did you mean `[{}]`? (`ksn fix` replaces it)", nm),
                        NameCheck::Unknown(c) => match c.as_slice() {
                            [one] => format!("did you mean `[{}]`? (`ksn fix` replaces it)", one),
                            [] => format!("write a list of leaves `[..]` (the leaves are {})", crate::effects::leaves(VER).join(", ")),
                            more => format!("did you mean one of {}? (write it in `[..]`)", more.iter().map(|x| format!("`[{}]`", x)).collect::<Vec<_>>().join(", ")),
                        },
                    };
                    out.push(diag("E4033", format!("effect `{}` {} is neither a list `[..]` nor an effect variable declared by the function: {}", nm, at, msg)));
                }
            }
        }
    }
}

/// 段 2a の EF4: 効果の並びに書いた名前を表の今の版で検査する。親の名前 (`io.fs`) は E4032、知らない名前は E4033。
/// 見る並びは `uses [..]` (関数・extern・関数型・トレイトのメソッド) と、型実引数の `<[..]`・`, [..]` (`Fn<.., [..], P>`)。
/// `, [..]` は配列の字面と区別がつかないので、名前がすべて表の名前のときだけ見る (知らない名前は `uses` と `<[` でだけ拒む)。
fn name_checks(p: &Program, user: &[usize], out: &mut Vec<Diag>) {
    use crate::effects::{check_name, NameCheck, EFFECT_TABLE_VERSION as VER};
    let mut files: Vec<&str> = user.iter().map(|&i| p.defs[i].file.as_str()).filter(|f| f.ends_with(".ksn") || f.ends_with(".ksnh")).collect();
    files.sort();
    files.dedup();
    for f in files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let Ok(toks) = crate::lexer::lex(&text) else { continue };
        let owner_def = |line: usize| {
            user.iter().map(|&i| &p.defs[i]).filter(|d| d.file == f && crate::parser::unpack_pos(d.line).0 <= line).max_by_key(|d| crate::parser::unpack_pos(d.line).0)
        };
        let owner = |line: usize| -> String { owner_def(line).map_or(String::new(), |d| d.name.clone()) };
        // 効果変数 (大文字の名前) は、その行を持つ関数・型・トレイト (メソッドの型パラメータを含む) が `X: uses` で宣言したものだけ。
        // 宣言の無い名前はどの効果にも当てはまらず数えられないので、副作用が消えて受理されていた。
        let undeclared_var = |n: &str, line: usize| {
            is_effect_var(n)
                && !owner_def(line).is_some_and(|d| d.generics.iter().chain(d.trait_method_generics.iter().flat_map(|(_, g)| g.iter())).any(|g| g.0 == "uses" && g.1 == n))
        };
        let is = |k: usize, kind: &str, t: &str| toks.get(k).is_some_and(|x| x.kind == kind && x.text == t);
        for k in 0..toks.len() {
            if !is(k, "op", "[") || k == 0 {
                continue;
            }
            let pt = &toks[k - 1];
            let sure = (pt.text == "uses" && matches!(pt.kind, "kw" | "ident")) || (pt.kind == "op" && pt.text == "<");
            if !sure && !(pt.kind == "op" && pt.text == ",") {
                continue;
            }
            // 名前 (`a.b.c`) を `,` で区切った並びを `]` まで読む。形が違えば効果の並びでない。
            let mut names: Vec<(String, usize, usize)> = vec![];
            let mut j = k + 1;
            let mut ok = true;
            while !is(j, "op", "]") {
                let Some(t0) = toks.get(j).filter(|t| matches!(t.kind, "ident" | "upper" | "kw")) else {
                    ok = false;
                    break;
                };
                let (ln, col) = (t0.line, t0.col);
                let mut nm = t0.text.clone();
                j += 1;
                while is(j, "op", ".") && toks.get(j + 1).is_some_and(|t| matches!(t.kind, "ident" | "kw")) {
                    nm.push('.');
                    nm.push_str(&toks[j + 1].text);
                    j += 2;
                }
                names.push((nm, ln, col));
                if is(j, "op", ",") {
                    j += 1;
                } else if !is(j, "op", "]") {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            if !sure {
                // `, [..]` は後ろが `, never|may|変数` か `>` のときだけ効果実引数とみなす。
                let after = toks.get(j + 1);
                let next = toks.get(j + 2);
                let tail = after.is_some_and(|t| t.kind == "op" && t.text == ">")
                    || (after.is_some_and(|t| t.kind == "op" && t.text == ",") && next.is_some_and(|t| t.text == "never" || t.text == "may" || t.kind == "upper"));
                if !tail || names.iter().any(|(n, _, _)| matches!(check_name(n, VER), NameCheck::Unknown(_))) {
                    continue;
                }
            }
            for (n, ln, col) in names {
                let mk = |code: &str, msg: String| Diag { file: f.to_string(), code: code.into(), fqn: owner(ln), line: ln, col, msg };
                match check_name(&n, VER) {
                    NameCheck::Ok if undeclared_var(&n, ln) => {
                        out.push(mk("E4033", format!("effect variable `{}` is not declared by {}; declare `{}: uses` on the function, type or trait, or write the leaves `[..]`", n, owner(ln), n)));
                    }
                    NameCheck::Ok => {}
                    NameCheck::Parent(ch) => {
                        let fb = crate::effects::reduce_v(VER, &crate::effects::v1_to_v2(&n).iter().map(|x| x.to_string()).collect::<Vec<_>>());
                        out.push(mk("E4032", format!("effect `{}` is a parent name; `uses` and effect arguments take leaves only ({}). Write the leaves the code needs; `ksn fix` writes the body's leaves on a function header, otherwise `{}`", n, ch.join(", "), fb.join(", "))));
                    }
                    NameCheck::Unknown(c) => {
                        let hint = match c.as_slice() {
                            [] => format!("the leaves are {}", crate::effects::leaves(VER).join(", ")),
                            [one] => format!("did you mean `{}`? (`ksn fix` replaces it)", one),
                            more => format!("did you mean one of {}?", more.iter().map(|x| format!("`{}`", x)).collect::<Vec<_>>().join(", ")),
                        };
                        out.push(mk("E4033", format!("unknown effect `{}`: {}", n, hint)));
                    }
                }
            }
        }
    }
}

pub fn check(p: &Program, user: &[usize], tast: &Tast) -> Vec<Diag> {
    let mut out = vec![];
    decl_checks(p, user, &mut out);
    name_checks(p, user, &mut out);
    for &di in user {
        let d = &p.defs[di];
        if d.kw != "fn" || d.body.is_none() {
            continue;
        }
        // `derive [ToJson, FromJson]` が作る関数の見出しは派生の契約 (`derive_json.rs`) で、本体の効果の検査の対象外。
        if let Some((owner, meth)) = d.name.rsplit_once('.') {
            if p.derived_json.contains_key(owner) && (meth.starts_with("from_json") || meth.starts_with("to_json")) {
                continue;
            }
        }
        let Some(b) = tast.bodies.get(&di) else { continue };
        let a = actual(p, d, &b.body);
        let mk = |code: &str, msg: String| {
            let (ln, col) = crate::parser::unpack_pos(d.line);
            Diag { file: d.file.clone(), code: code.into(), fqn: d.name.clone(), line: ln, col, msg }
        };
        // 契約の確かめのために本体を移した関数 (`contract_fns.rs`)。効果は元の関数の宣言が見る。
        if d.line == 0 && d.name.ends_with("__body") {
            continue;
        }
        if d.inferred {
            // 省略は誤り (D13)。推論した値を示す (決まらないときは、従来の推論の値)。
            let (u, m) = if !a.uncertain.is_empty() { (d.uses.clone(), d.panics.as_deref() == Some("may")) } else { (a.uses.iter().cloned().collect(), a.may) };
            out.push(mk("E4020", format!("{}: functions must declare `uses` and `panics`; write `{}`", d.name, header(&u, m))));
            continue;
        }
        if !a.uncertain.is_empty() && std::env::var_os("KSN_EXP").is_some() {
            eprintln!("EXPU {} {} {}", d.file, d.name, a.why);
        }
        // 計測 (隠し機能): `KSN_D5_STATS=1` のとき、決まらないで黙った関数を理由の鍵とともに stderr に 1 行ずつ出す
        // (tests/uncertain_floor.py が数える)。旧い検査と新しい検査の両方がここを通るので、読む側で関数ごとに重複を除く。
        if !a.uncertain.is_empty() && std::env::var_os("KSN_D5_STATS").is_some() {
            eprintln!("D5U\t{}\t{}\t{}", d.file, d.name, a.uncertain.iter().copied().collect::<Vec<_>>().join(","));
        }
        // EF17: 決まらない呼び出し (式) は 1 つずつ E4035 にし、その呼び出しだけを除いて宣言と比べる (関数全体を黙らせない)。
        // 依存として読まれるパッケージでは誤り、根のパッケージでは警告 (cli.rs の full_check_loaded が分ける。Q20・決定 15)。
        // 欄の無い extern を呼ぶ包みは、段 2a の間は従来どおり宣言を表明として信じて黙る (E4035 にもしない)。欄を必須にする
        // E4034 と同じ回 (EF4・Q15) に E4035 へ移す: 依存の extern に欄を書くと lock と `[trusted]` の承認 (E9063) が要るため。
        if a.sites.iter().any(|s| s.1 == "extern") {
            continue;
        }
        for (line, why) in &a.sites {
            out.push(Diag {
                file: d.file.clone(),
                code: "E4035".into(),
                fqn: d.name.clone(),
                line: *line,
                col: 0,
                msg: format!("{}: the effects of this call cannot be determined ({}), so this call is left out of the check of `uses` / `panics` against the body; give the value a type annotation, write the type's effect arguments, or call the function by its fully qualified name", d.name, why),
            });
        }
        if d.has_impls {
            continue;
        }
        // 効果変数を持つ宣言は、具体名の部分だけを本体の確実な具体名と比べる (EF17)。変数の部分 (本体がその変数を流して
        // いるか) と panic 変数は比べない。書き直しの案は宣言の変数をそのまま残す。
        let vars: Vec<String> = d.uses.iter().filter(|u| is_effect_var(u)).cloned().collect();
        let pvar = d.panics.as_deref().filter(|x| is_panic_var(x));
        // 省略形の `Fn*` 境界から補った変数 (`E$F`・`P$F`) は書けない名前なので、書き直しの案を示せない。`ksn fix` が明示の
        // `EF`・`PF` に書き出した後で比べる (省略形の廃止は EF4)。
        if vars.iter().chain(pvar.map(|_| d.panics.as_ref().unwrap())).any(|v| v.contains('$')) {
            continue;
        }
        let dmay = d.panics.as_deref() == Some("may");
        // 本体の panics: 具体の `may` か、流す自分の panic 変数が 2 つ以上なら `may`、1 つならその変数 `P`、無ければ `never`。
        // 変数を流すだけの本体に `panics may` は広すぎで、案は `never` でなく `P` (`never` は E4002 になり fix が往復する)。
        let pw: &str = match pvar {
            Some(v) => v,
            None if a.may || a.pvars.len() > 1 => "may",
            None => a.pvars.iter().next().map_or("never", |s| s.as_str()),
        };
        // 除いた決まらない呼び出しは panic しうるとみなす (E4002 は実体化できない panic 変数を `may` と数えるので、`panics may` を
        // `never` へ縮める案を出すと fix が往復する)。
        let pw = if dmay && pvar.is_none() && !a.sites.is_empty() { "may" } else { pw };
        // 省略形の境界から補った変数 (`P$F`) は書けないので案を示せない (上と同じ)。
        if pw.contains('$') {
            continue;
        }
        let mayword = |m: bool| if m { "may" } else { "never" };
        let may_ok = pvar.is_some() || mayword(dmay) == pw;
        if same_uses(&d.uses, &a.uses) && may_ok {
            continue;
        }
        // 狭すぎる (本体の効果を宣言が覆わない・`never` なのに panic しうる) 側は、E4001 / E4002 / E4003 / E4004 が見る。
        // ここは、宣言が本体の効果をすべて覆ったうえで広すぎる場合 (他の診断が出ない形) だけを報告する。
        let narrow_uses = a.uses.iter().any(|e| !covers(&d.uses, e));
        let narrow = narrow_uses || (pvar.is_none() && pw != "never" && !dmay);
        let show = |u: &[String], p: &str| {
            // 呼び先が版 1 の親の名前 (E4032) を宣言しているうちは、案の親を同じ能力の葉に開く (親のまま書くと E4032 になる)。
            // `ksn fix` は呼び先の E4032 で葉にした後で比べ直すので、案より狭くなりうる。
            let parent = |e: &String| matches!(crate::effects::check_name(e, crate::effects::EFFECT_TABLE_VERSION), crate::effects::NameCheck::Parent(_));
            let u: Vec<String> = u.iter().flat_map(|e| if parent(e) { crate::effects::v1_to_v2(e).into_iter().map(String::from).collect() } else { vec![e.clone()] }).collect();
            let mut l = reduce(&u);
            l.extend(vars.iter().cloned());
            format!("uses [{}] panics {}", l.join(", "), p)
        };
        let want = show(&a.uses.iter().cloned().collect::<Vec<_>>(), pw);
        if narrow {
            if std::env::var_os("KSN_EXP").is_some() {
                eprintln!("EXPN {} {} decl={}", d.file, d.name, header(&d.uses, dmay));
            }
            continue;
        }
        let have = show(&d.uses, pvar.unwrap_or(mayword(dmay)));
        let why = if !same_uses(&d.uses, &a.uses) && !may_ok {
            "`uses` and `panics`"
        } else if !may_ok {
            "`panics`"
        } else {
            "`uses`"
        };
        out.push(mk("E4025", format!("{}: declared `{}` but the body has `{}` ({} must be exactly the body's effects, not wider); write `{}`", d.name, have, want, why, want)));
    }
    // 計測: 調べた関数の数 (決まらない関数が 0 のときも行が出るので、tests/uncertain_floor.py が古い ksn と見分けられる)。
    if std::env::var_os("KSN_D5_STATS").is_some() {
        eprintln!("D5N\t{}", user.iter().filter(|&&i| p.defs[i].kw == "fn" && p.defs[i].body.is_some()).count());
    }
    // EF11: 関数単位の全権の印を求めるときだけ、TAST の呼び出しの辺を残す (集めていなければ何もしない)。
    crate::leaves_v2::graph_record(p, tast);
    out
}

/// トレイトの実装のメソッド: `uses` / `panics` は impl 行で約束した効果 (`tu` / `tp`) と一致させる。
pub fn impl_exact(d: &Def, tu: &Option<Vec<String>>, tp: &Option<String>) -> Option<String> {
    let mut bad = false;
    if let Some(tu) = tu {
        let dec: Vec<String> = d.uses.iter().filter(|u| !is_effect_var(u)).cloned().collect();
        if reduce(&dec) != reduce(tu) {
            bad = true;
        }
    }
    if let Some(tp) = tp {
        if !is_panic_var(tp) && d.panics.as_deref().map_or(false, |x| !is_panic_var(x)) && d.panics.as_deref() != Some(tp.as_str()) {
            bad = true;
        }
    }
    if !bad {
        return None;
    }
    let u = tu.clone().unwrap_or_else(|| d.uses.clone());
    let may = match tp {
        Some(t) if !is_panic_var(t) => t == "may",
        _ => d.panics.as_deref() == Some("may"),
    };
    Some(format!("{}: an `impls` method must declare the effects promised by the `impl` line (`{}`); write `{}`", d.name, header(&u, may), header(&u, may)))
}

/// 呼び先 `c` の型パラメータ (引数の型が `T`・`&T`・`&mut T` のもの) → 渡した値の型の FQN。メソッドの形 (`args` が受け手を含まない)
/// は先頭の `self` を飛ばして並べる。
fn arg_type_names(c: &Def, args: &[TExpr]) -> std::collections::HashMap<String, String> {
    let tn: std::collections::HashSet<String> = c.generics.iter().filter(|g| g.0 == "type").map(|g| g.1.clone()).collect();
    let skip = c.params.len().saturating_sub(args.len());
    let deref = |mut t: Ty| {
        while let Ty::Ref(_, x, _) = t {
            t = *x;
        }
        t
    };
    let mut out = std::collections::HashMap::new();
    for ((_, pt), a) in c.params.iter().skip(skip).zip(args) {
        if let (Ty::Param(n), Ty::Named(m, _, _)) = (deref(crate::types::from_v(pt, &tn)), deref(a.ty.strip().clone())) {
            out.insert(n, m);
        }
    }
    out
}

/// 引数 `name` の型が `F: core.ops.Fn<Args, R, E, P>` 境界を持つ型パラメータなら、境界の効果実引数 (`uses`、`panics` の `may` か `None` = 変数)。
fn param_bound_effects(d: &Def, name: &str) -> Option<(Vec<String>, Option<bool>)> {
    use crate::check::{items, st, tag, tel};
    let (_, t) = d.params.iter().find(|(n, _)| n == name)?;
    let mut t = t;
    while tag(t) == "ref" {
        t = tel(t, 2);
    }
    if tag(t) != "named" {
        return None;
    }
    let gname = st(tel(t, 1));
    for g in d.generics.iter().filter(|g| g.0 == "type" && g.1 == gname) {
        for b in items(&g.2) {
            let crate::parser::V::L(bx) = b else { continue };
            if !st(&bx[0]).starts_with("core.ops.Fn") {
                continue;
            }
            let targs = items(tel(b, 1));
            let uses: Vec<String> = match targs.get(2) {
                Some(v) if tag(v) == "effects" => items(tel(v, 1)).iter().map(|x| st(x)).collect(),
                Some(v) if tag(v) == "named" => vec![st(tel(v, 1))],
                _ => vec![],
            };
            let may = match targs.get(3) {
                Some(v) if tag(v) == "panic" => Some(st(tel(v, 1)) == "may"),
                _ => None,
            };
            return Some((uses, may));
        }
    }
    None
}
