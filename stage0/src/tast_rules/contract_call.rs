//! 規則 P: 契約 (`pre` / `post`) の義務 (設計_証明の導入 2.4、E4040〜E4042)。
//! - `pre` を持つ関数を呼ぶ側のうち、`panics never` (と panic 変数)・効果を省いた関数は、`pre` を静的に示す義務を負う。
//!   示せるのは、検算器 (kverify) が KIR だけから確かめ直せる事実に限る。いまそれは無いので、示せない扱い (fail-closed) で E4040 にする。
//!   `panics may` の呼ぶ側は呼ぶ直前に実行時に確かめる (KIR の下ろし `kir_lower.rs` の `call_def`)。
//! - `post` を持つ `panics never` の関数は、`post` を静的に示す義務を負う。同じく示せないので E4041 にする。
//! - `panics never` の関数で `pre` を持つものを関数値として取り出す (呼び出しの形でない) と、呼ぶ側の義務が見えないので E4042。
//!   `panics may` の関数の契約は呼ばれた側の入口と出口で確かめる (`contract_fns.rs`) ので、関数値でも守られる。

use std::collections::HashSet;

use crate::check::Diag;
use crate::program::{Program, Resolved, Target};
use crate::tast::*;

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
        if never && !d.post.is_empty() {
            found.push(("E4041", d.line, format!("`{}` is `panics never` and has `post`: the post condition must be proven statically, which the verifier cannot do yet; make the function `panics may` (checked at run time) or remove `post`", d.name)));
        }
        if let Some(b) = tast.bodies.get(&di) {
            let mut called: HashSet<ExprId> = HashSet::new();
            super::impl_sig::walk(&b.body, &mut |e| match &e.kind {
                TKind::Call { callee, .. } | TKind::MCall { recv: callee, .. } => {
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
                    if strict && !cd.pre.is_empty() {
                        found.push((
                            "E4040",
                            e.line,
                            format!(
                                "`{}` has `pre {}`: a `panics never` caller (or a function that omits its effects) must prove it statically, which the verifier cannot do yet; call it from a `panics may` function (checked just before the call at run time)",
                                cd.name,
                                cd.pre.iter().map(|t| t.text()).collect::<Vec<_>>().join(" && ")
                            ),
                        ));
                    }
                }
                TKind::Path(_) if !called.contains(&e.id) => {
                    if let Some(t) = path_target(p, e, &d.file) {
                        let cd = &p.defs[t];
                        if !cd.pre.is_empty() && crate::check::never_like(cd.panics.as_deref()) {
                            found.push(("E4042", e.line, format!("`{}` is `panics never` with `pre`: its callers must prove the pre condition, so it cannot be used as a function value; call it directly", cd.name)));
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
