//! 規則 I の拡張: 型パラメータの境界の充足 (仕様 5.1、E2030)。呼び出しの型引数の実体 (`targs`) が、呼び先の宣言の境界 `T: Tr`
//! を満たすかを、型・`impl` の表・`derive`・呼び出し元の境界だけで決める。`derive` で得た実装は型引数の成り立ちに還元する
//! (`Option<T>: PartialEq` ⇔ `T: PartialEq`)。旧い検査 (`types.rs` の `check_bounds`・`unsatisfied`) と同じコード・行・文面。

use crate::check::{items, resolve_trait_fqn, st, tel, Diag, DERIVE_TRAITS};
use crate::parser::V;
use crate::program::{Def, Program};
use crate::tast::*;
use crate::types::{from_v, param_bound_implies, Ty};

const UNIT_TRAITS: &[&str] = &[
    "core.fmt.Debug", "core.ops.Clone", "core.ops.Copy", "alloc.alloc.TryClone", "core.cmp.PartialEq", "core.cmp.Eq", "core.cmp.PartialOrd", "core.cmp.Ord", "core.hash.Hash",
];

struct B<'a> {
    tk: &'a crate::types::TypeCk<'a>,
    p: &'a Program,
    caller: &'a Def,
    caller_idx: usize,
}

impl<'a> B<'a> {
    fn implements(&self, ty: &str, tr: &str) -> bool {
        let Some(&i) = self.p.types.get(ty) else { return true };
        if self.p.impls.contains(&(tr.to_string(), ty.to_string())) {
            return true;
        }
        if tr == "alloc.alloc.TryClone" && self.implements(ty, "core.ops.Clone") {
            return true;
        }
        self.p.defs[i].derive.iter().any(|x| DERIVE_TRAITS.iter().any(|(k, v)| k == x && *v == tr))
    }

    /// `dyn n` が `tr` を満たすか (n 自身か、n の requires を推移的にたどって tr)。
    fn dyn_has(&self, n: &str, tr: &str, depth: usize) -> bool {
        let Some(&i) = resolve_trait_fqn(self.p, n).as_ref().and_then(|f| self.p.types.get(f)) else { return true };
        let d = &self.p.defs[i];
        d.name == tr || (depth < 8 && d.requires.iter().any(|(r, _)| resolve_trait_fqn(self.p, r).map_or(true, |f| f == tr || self.dyn_has(&f, tr, depth + 1))))
    }

    fn unsatisfied(&self, t: &Ty, tr: &str) -> Option<Ty> {
        match t {
            Ty::Named(n, args, _) => {
                let n = &match n.as_str() {
                    "Option" => "core.option.Option".to_string(),
                    "Result" => "core.result.Result".to_string(),
                    _ => n.clone(),
                };
                // C3: 宣言の無い型は満たさない (fail-closed)。
                let Some(&i) = self.p.types.get(n) else { return Some(t.clone()) };
                if !self.implements(n, tr) {
                    return Some(t.clone());
                }
                if self.p.impls.contains(&(tr.to_string(), n.clone())) {
                    let imp = self.p.defs.iter().find(|d| d.kw == "impl" && d.impl_trait == tr && crate::check::impl_target(&d.impl_for) == *n);
                    let Some(imp) = imp else { return None };
                    if let Ty::Named(_, iargs, _) = from_v(&imp.impl_for, &imp.gnames()) {
                        if iargs.len() == args.len() {
                            for (ia, a) in iargs.iter().zip(args) {
                                let Ty::Param(gp) = ia else { continue };
                                for g in imp.generics.iter().filter(|g| g.0 == "type" && g.1 == *gp) {
                                    for b in items(&g.2) {
                                        let V::L(bx) = b else { continue };
                                        if let Some(leaf) = self.unsatisfied(a.strip(), &st(&bx[0])) {
                                            return Some(leaf);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    return None;
                }
                let gs: Vec<&(String, String, V)> = self.p.defs[i].generics.iter().filter(|g| g.0 != "life").collect();
                if gs.len() != args.len() {
                    return None;
                }
                gs.iter().zip(args).filter(|(g, _)| g.0 == "type").find_map(|(_, a)| self.unsatisfied(a.strip(), tr))
            }
            Ty::Param(pn) => (param_bound_implies(self.p, self.caller, pn, tr) == Some(false)).then(|| t.clone()),
            // C3: 基本型は .sig の表 (`impl Tr for prim`、`spec/stdlib/core/prim.sig` など) に無い組を満たさない (fail-closed)。
            Ty::Prim(p) => {
                let has = self.p.impls.contains(&(tr.to_string(), p.clone())) || self.p.impls.contains(&(tr.to_string(), "blanket".to_string()));
                (!has).then(|| t.clone())
            }
            // `()`・生ポインタは比較・複製・出力だけ。Display は持たない。
            Ty::Unit | Ty::Ptr(..) => (!UNIT_TRAITS.contains(&tr)).then(|| t.clone()),
            // クロージャ (Copy・Clone は呼び出し側の `marker_unsat` が見る) は比較・ハッシュ・Display できない。Debug は `SpawnError<F>` のように閉包を抱える型の unwrap が要るので通す (中身は出さない)。
            Ty::Closure { .. } => (!(tr.starts_with("core.ops.Fn") || matches!(tr, "core.ops.Copy" | "core.ops.Clone" | "alloc.alloc.TryClone" | "core.fmt.Debug"))).then(|| t.clone()),
            // `dyn Tr` は Tr 自身とその requires だけ。
            Ty::Dyn(n, ..) => (!self.dyn_has(n, tr, 0)).then(|| t.clone()),
            Ty::Tuple(_) | Ty::Array(..) | Ty::Slice(_) if tr == "core.fmt.Display" => Some(t.clone()),
            Ty::Tuple(ts) => ts.iter().find_map(|x| self.unsatisfied(x.strip(), tr)),
            Ty::Array(x, _) | Ty::Slice(x) => self.unsatisfied(x.strip(), tr),
            _ => None,
        }
    }

    fn call(&self, callee: &Def, targs: &[Ty], line: usize, out: &mut Vec<(String, usize)>) {
        // 型引数の表は `type` / `const` の宣言の順。
        let gens: Vec<&(String, String, V)> = callee.generics.iter().filter(|g| g.0 == "type" || g.0 == "const").collect();
        for (g, t) in gens.iter().zip(targs) {
            if g.0 != "type" || items(&g.2).is_empty() {
                continue;
            }
            let t0 = t;
            let t = t.strip();
            for b in items(&g.2) {
                let V::L(bx) = b else { continue };
                let tr = st(&bx[0]);
                if tr.starts_with("core.ops.Fn") {
                    // 取り込みの能力: `Fn` は共有参照だけ、`FnMut` は値での取り込み以外まで、`FnOnce` は無条件。
                    if let Ty::Closure { cap, .. } = t {
                        let ok = match tr.as_str() {
                            "core.ops.Fn" => matches!(*cap, crate::types::Cap::Fn | crate::types::Cap::Own),
                            "core.ops.FnMut" => *cap != crate::types::Cap::FnOnce,
                            _ => true,
                        };
                        if !ok {
                            out.push((format!("the trait bound `{}: {}` of {} is not satisfied by {}", g.1, tr, callee.name, t.show()), line));
                            return;
                        }
                    }
                    continue;
                }
                if tr == "core.marker.Send" || tr == "core.marker.Sync" {
                    // 5.5: 実引数が Send / Sync と言い切れなければ (決まらないものも、fail-closed) 誤り。
                    if self.tk.marker_in(self.caller_idx, t0, tr == "core.marker.Sync") != Some(true) {
                        out.push((format!("the trait bound `{}: {}` of {} is not satisfied by {} (5.5)", g.1, tr, callee.name, t.show()), line));
                    }
                    continue;
                }
                let known = self.p.types.get(&tr).map_or(false, |&i| self.p.defs[i].kw == "trait") || DERIVE_TRAITS.iter().any(|(_, v)| *v == tr);
                let _ = tel;
                if !known {
                    continue;
                }
                let found = if matches!(tr.as_str(), "core.ops.Copy" | "core.ops.Clone" | "alloc.alloc.TryClone") {
                    let caps = |n: &str| self.tk.side.closure_caps.get(n).map(|c| c.iter().map(|c| (c.kind.clone(), c.ty.clone())).collect());
                    crate::types::marker_unsat(t0, tr == "alloc.alloc.TryClone", &caps, &|x: &Ty| self.unsatisfied(x.strip(), &tr))
                } else {
                    self.unsatisfied(t, &tr)
                };
                if let Some(leaf) = found {
                    let mut msg = format!("the trait bound `{}: {}` of {} is not satisfied by {}", g.1, tr, callee.name, t.show());
                    let float = matches!(&leaf, Ty::Prim(f) if f == "f32" || f == "f64");
                    if float && tr == "core.cmp.Ord" {
                        // 意味の基準 N4: 浮動小数は NaN があるので Ord を持たない。全順序は `total_cmp` で比べる。
                        msg.push_str(": floating-point types are not `Ord` (NaN is unordered); compare floats with `a.total_cmp(b)`");
                        let sort = callee.name.rsplit('.').next().map_or(false, |m| m.starts_with("sort"));
                        if sort && leaf == *t {
                            let f = leaf.show();
                            msg.push_str(&format!(", e.g. `v.sort_by(fn(a: &{f}, b: &{f}) -> core.cmp.Ordering capture [] {{` with `a.total_cmp(b)` on the next line and `}})` after it"));
                        }
                    } else if let Ty::Param(pn) = &leaf {
                        let short = tr.rsplit('.').next().unwrap_or(&tr);
                        msg.push_str(&format!(
                            ": `{}` has no bound `{}` in {}; add `{}: {}` to the type parameters of the caller",
                            pn, short, self.caller.name, pn, tr
                        ));
                    } else if leaf != *t {
                        let short = tr.rsplit('.').next().unwrap_or(&tr);
                        msg.push_str(&format!(
                            ": `{}` is not `{}` (the type arguments of a derived impl must satisfy it too); add `derive [{}]` to `{}`",
                            leaf.show(),
                            short,
                            short,
                            leaf.show()
                        ));
                    }
                    out.push((msg, line));
                }
            }
        }
        let _ = resolve_trait_fqn;
    }
}

pub fn check(p: &Program, user: &[usize], tast: &Tast, tk: &crate::types::TypeCk) -> Vec<Diag> {
    let mut out: Vec<Diag> = vec![];
    for &di in user {
        let d = &p.defs[di];
        // test の本体と const / static の初期化式も TAST に本体を持つ (旧の E2030 は捨てるので、ここで見ないと抜ける)。
        if !matches!(d.kw.as_str(), "fn" | "test" | "const" | "static") {
            continue;
        }
        let Some(b) = tast.bodies.get(&di) else { continue };
        let ck = B { tk, p, caller: d, caller_idx: di };
        let mut found: Vec<(String, usize)> = vec![];
        super::impl_sig::walk(&b.body, &mut |e| {
            // 候補が同じ名前の定義だけのメソッド (`v.sort()` は `slice.sig` の宣言と `slice.ksn` の本体の両方の
            // `core.slice.sort` に届く) も 1 つに決まる。
            let one = match &e.res {
                Some(Callee::Def(ci)) => Some(*ci),
                Some(Callee::Methods(ds)) if !ds.is_empty() && ds.iter().all(|d| p.defs[*d].name == p.defs[ds[0]].name) => Some(ds[0]),
                _ => None,
            };
            if let (TKind::Call { .. } | TKind::MCall { .. }, Some(ci)) = (&e.kind, one) {
                if !e.targs.is_empty() {
                    ck.call(&p.defs[ci], &e.targs, e.line, &mut found);
                }
            }
        });
        // 構造体リテラルの型引数が、型宣言の境界 (`type S[T: core.marker.Send]`・`T: core.cmp.Ord` など) を満たすこと。
        super::impl_sig::walk(&b.body, &mut |e| {
            let TKind::StructLit { .. } = &e.kind else { return };
            let Ty::Named(n, args, _) = e.ty.strip() else { return };
            let Some(&ti) = p.types.get(n) else { return };
            ck.call(&p.defs[ti], args, e.line, &mut found);
        });
        // 比較演算子の被演算子が型パラメータのとき、境界が比較のトレイトを (スーパートレイトまで辿って) 含むこと。
        super::impl_sig::walk(&b.body, &mut |e| {
            let TKind::Binary { op, lhs, .. } = &e.kind else { return };
            if !matches!(op.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") {
                return;
            }
            let Ty::Param(pn) = lhs.ty.strip().clone() else { return };
            let Some(g) = d.generics.iter().find(|g| g.0 == "type" && g.1 == pn) else { return };
            let mut todo: Vec<String> = items(&g.2).iter().filter_map(|b| if let V::L(bx) = b { Some(st(&bx[0])) } else { None }).collect();
            let need = if op == "==" || op == "!=" { "core.cmp.PartialEq" } else { "core.cmp.PartialOrd" };
            let mut seen = std::collections::HashSet::new();
            while let Some(tr) = todo.pop() {
                if !seen.insert(tr.clone()) {
                    continue;
                }
                if tr == need {
                    return;
                }
                match p.types.get(&tr) {
                    Some(&ti) => todo.extend(p.defs[ti].requires.iter().map(|r| r.0.clone())),
                    None => return,
                }
            }
            found.push((format!("`{}` on values of type parameter `{}` requires the bound `{}: {}<{}>`", op, pn, pn, need, pn), e.line));
        });
        found.sort();
        found.dedup();
        for (msg, line) in found {
            out.push(Diag { file: d.file.clone(), code: "E2030".into(), fqn: d.name.clone(), line, col: 0, msg });
        }
    }
    out
}
