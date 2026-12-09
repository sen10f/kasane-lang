//! 規則 P: 契約 (`pre` / `post`) の義務 (設計_証明の導入 2.4、E4043〜E4045)。
//! - `pre` を持つ関数を呼ぶ側のうち、`panics never` (と panic 変数)・効果を省いた関数は、`pre` を静的に示す義務を負う。
//!   示せるのは `arith_proof` (支配する条件・自分の `pre` から名前の比較として言える項) で、検算器 (kverify の K12) が KIR だけから確かめ直せるものに限る。示せなければ E4043。
//!   `panics may` の呼ぶ側は呼ぶ直前に実行時に確かめる (KIR の下ろし `kir_lower.rs` の `call_def`)。
//! - `post` を持つ `panics never` の関数は、`post` を全部の出口で示す義務を負う (`arith_proof::post_proven`)。示せなければ E4044。
//! - `panics never` の関数で `pre` を持つものを関数値として取り出す (呼び出しの形でない) と、呼ぶ側の義務が見えないので E4045。
//!   `panics may` の関数の契約は呼ばれた側の入口と出口で確かめる (`contract_fns.rs`) ので、関数値でも守られる。

use std::collections::HashSet;

use crate::check::Diag;
use crate::program::{Program, Resolved, Target};
use crate::tast::*;

/// 示せない `pre` の案: 呼び先の `pre` の各項の引数を、呼ぶ側の引数の名前に置き換えた項。呼ぶ側が公開で総称でなく、
/// 実引数がすべて呼ぶ側の引数の名前で、`len()` の項が無いときだけ (足せば示せる。自動では書き換えない)。
fn suggest(d: &crate::program::Def, cd: &crate::program::Def, args: &[TExpr]) -> Option<String> {
    use crate::contract::{Atom, Term};
    if d.header.split_whitespace().last() != Some("pub") || !d.generics.is_empty() || cd.params.len() != args.len() {
        return None;
    }
    let sub = |a: &Atom| -> Option<Atom> {
        let Atom::Param(n) = a else { return None };
        let i = cd.params.iter().position(|(p, _)| p == n)?;
        let TKind::Path(s) = &args[i].kind else { return None };
        (s.len() == 1 && d.params.iter().any(|(p, _)| *p == s[0])).then(|| Atom::Param(s[0].clone()))
    };
    let lines: Option<Vec<String>> = cd
        .pre
        .iter()
        .map(|t| Some(format!("pre {}", Term { lhs: sub(&t.lhs)?, op: t.op, rhs: match &t.rhs { None => None, Some(a) => Some(sub(a)?) }, k: t.k }.text())))
        .collect();
    lines.map(|l| l.join(" / "))
}

fn path_target(p: &Program, e: &TExpr, file: &str) -> Option<usize> {
    let TKind::Path(segs) = &e.kind else { return None };
    match p.resolve(segs, file) {
        Some(Resolved { target: Target::Fn(i), .. }) => Some(i),
        _ => None,
    }
}

pub fn check(p: &Program, user: &[usize], tast: &Tast) -> Vec<Diag> {
    let mut out: Vec<Diag> = vec![];
    for &di in user {
        let d = &p.defs[di];
        if d.kw != "fn" || d.line == 0 {
            continue;
        }
        let strict = crate::check::never_like(d.panics.as_deref()) || d.inferred;
        let never = crate::check::never_like(d.panics.as_deref());
        let mut found: Vec<(&str, usize, String)> = vec![];
        if never && !d.post.is_empty() && !crate::arith_proof::post_proven(p, d) {
            found.push(("E4044", d.line, format!("`{}` is `panics never` and has `post`: the post condition cannot be proven at every exit from the exit values and the conditions dominating them; add a `pre`, return `argument ± constant`, make the function `panics may` (checked at run time) or remove `post`", d.name)));
        }
        let proven = if never { crate::arith_proof::prove(p, d) } else { Default::default() };
        if let Some(b) = tast.bodies.get(&di) {
            let mut called: HashSet<ExprId> = HashSet::new();
            super::impl_sig::walk(&b.body, &mut |e| match &e.kind {
                TKind::Call { callee, args } | TKind::MCall { recv: callee, args, .. } => {
                    let target = match &e.res {
                        Some(Callee::Def(t)) => Some(*t),
                        _ if matches!(e.kind, TKind::Call { .. }) => path_target(p, callee, &d.file),
                        _ => None,
                    };
                    if matches!(e.kind, TKind::Call { .. }) {
                        called.insert(callee.id);
                    }
                    let Some(t) = target else { return };
                    let cd = &p.defs[t];
                    let proved = matches!(e.kind, TKind::Call { .. }) && proven.contains_key(&e.id) && path_target(p, callee, &d.file) == Some(t);
                    if strict && !cd.pre.is_empty() && !proved {
                        let hint = match (&e.kind, suggest(d, cd, args)) {
                            (TKind::Call { .. }, Some(s)) => format!(" (suggestion, not applied: add `{s}` to `{}`; it becomes part of its public signature)", d.name),
                            _ => String::new(),
                        };
                        found.push((
                            "E4043",
                            e.line,
                            format!(
                                "`{}` has `pre {}`: a `panics never` caller (or a function that omits its effects) must prove it: guard the call with the same comparison (`if ..`), add the same `pre` to the caller, or call it from a `panics may` function (checked just before the call at run time){}",
                                cd.name,
                                cd.pre.iter().map(|t| t.text()).collect::<Vec<_>>().join(" && "),
                                hint
                            ),
                        ));
                    }
                }
                TKind::Path(_) if !called.contains(&e.id) => {
                    if let Some(t) = path_target(p, e, &d.file) {
                        let cd = &p.defs[t];
                        if !cd.pre.is_empty() && crate::check::never_like(cd.panics.as_deref()) {
                            found.push(("E4045", e.line, format!("`{}` is `panics never` with `pre`: its callers must prove the pre condition, so it cannot be used as a function value; call it directly", cd.name)));
                        }
                    }
                }
                _ => {}
            });
        }
        for (code, line, msg) in found {
            let dg = Diag { file: d.file.clone(), code: code.into(), fqn: d.name.clone(), line, col: 0, msg };
            if !out.iter().any(|o| o.file == dg.file && o.line == dg.line && o.msg == dg.msg) {
                out.push(dg);
            }
        }
    }
    out
}
