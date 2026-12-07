//! 規則 U: `extern` の関数と `core.ptr` の関数 (と踏み台の `core.ffi.trampoline`) は `unsafe` ブロックの中の直接の呼び出しでしか使えない (仕様 3.8、E5003)。
//! 踏み台に渡す閉包の効果 (E5005) もここで型から決める。
//! 呼び先は名前の解決先 (`Program::resolve` の `Sig`)、`unsafe` の中かは TAST の `Unsafe` の節点の下かで決める。
//! 関数を値として参照する形 (呼び出しの関数位置以外に名前が現れる) は `unsafe` の中でも E5003。旧い検査 (`check.rs` の
//! `check_extern_calls`) と同じコード・行・文面。`[unsafe] modules` の許可の検査 (E5001) は定義の署名・型の綴りを見る別の段に残す。

use std::collections::HashSet;

use crate::check::Diag;
use crate::program::{Program, Target};
use crate::types::Ty;
use crate::tast::*;

pub fn check(p: &Program, user: &[usize], tast: &Tast, unsafe_modules: &[(String, String)]) -> Vec<Diag> {
    let mut out: Vec<Diag> = vec![];
    for &di in user {
        let d = &p.defs[di];
        let Some(b) = tast.bodies.get(&di) else { continue };
        let mut in_unsafe: HashSet<u32> = HashSet::new();
        let mut callee_ids: HashSet<u32> = HashSet::new();
        super::impl_sig::walk(&b.body, &mut |e| match &e.kind {
            TKind::Other { name: "Unsafe", children } => {
                for c in children {
                    super::impl_sig::walk(c, &mut |x| {
                        in_unsafe.insert(x.id);
                    });
                }
            }
            TKind::Call { callee, .. } => {
                callee_ids.insert(callee.id);
            }
            _ => {}
        });
        let target = |segs: &[String]| -> Option<String> {
            let r = p.resolve(segs, &d.file)?;
            if let Target::Sig(i) = r.target {
                let t = &p.defs[i];
                if r.rest.is_empty() && crate::check::is_unsafe_only(t) {
                    return Some(t.name.clone());
                }
            }
            None
        };
        let mut found: Vec<(usize, String)> = vec![];
        super::impl_sig::walk(&b.body, &mut |e| match &e.kind {
            TKind::Call { callee, .. } if !in_unsafe.contains(&e.id) => {
                if let TKind::Path(segs) = &callee.kind {
                    if let Some(n) = target(segs) {
                        found.push((e.line, format!("the external or raw-pointer function `{}` can only be called inside an `unsafe` block", n)));
                    }
                }
            }
            TKind::Path(segs) if !callee_ids.contains(&e.id) => {
                if let Some(n) = target(segs) {
                    found.push((e.line, format!("the external or raw-pointer function `{}` cannot be used as a value (it can only be called directly, e.g. `{}(..)`)", n, n)));
                }
            }
            _ => {}
        });
        found.sort();
        found.dedup();
        // E5001: 許可の無いモジュールでは、呼び先の署名が生ポインタを持つ呼び出しを、呼び方 (経路・メソッド・総称の境界・閉包の中) に関わらず拒む。
        if !crate::check::module_allows_unsafe(unsafe_modules, &d.module, &d.file) {
            let mut raw: Vec<(usize, String)> = vec![];
            super::impl_sig::walk(&b.body, &mut |e| {
                if !matches!(e.kind, TKind::Call { .. } | TKind::MCall { .. }) {
                    return;
                }
                let mut ids: Vec<usize> = vec![];
                match &e.res {
                    Some(Callee::Def(i)) | Some(Callee::Dyn(i)) => ids.push(*i),
                    Some(Callee::Methods(v)) => ids.extend(v.iter().copied()),
                    _ => {}
                }
                for i in ids {
                    let t = &p.defs[i];
                    let mname = if let TKind::MCall { name, .. } = &e.kind { name.as_str() } else { "" };
                    let hit = crate::check::is_unsafe_only(t)
                        || crate::check::sig_has_ptr(t)
                        || (t.kw == "trait" && t.trait_sigs.iter().any(|(n, ps, r)| n == mname && (ps.iter().any(|q| crate::check::find_ptr_ty(&q.1, 0).is_some()) || crate::check::find_ptr_ty(r, 0).is_some())));
                    if hit {
                        raw.push((e.line, format!("`{}` uses raw pointers and is only allowed in modules listed in [unsafe] modules", t.name)));
                    }
                }
            });
            raw.sort();
            raw.dedup();
            for (line, msg) in raw {
                out.push(Diag { file: d.file.clone(), code: "E5001".into(), fqn: d.name.clone(), line, col: 0, msg });
            }
        }
        for (line, msg) in found {
            out.push(Diag { file: d.file.clone(), code: "E5003".into(), fqn: d.name.clone(), line, col: 0, msg });
        }
        let mut calls: Vec<TExpr> = vec![];
        super::impl_sig::walk(&b.body, &mut |e| {
            if let TKind::Call { callee, args } = &e.kind {
                if is_trampoline(p, d, e, callee) {
                    calls.extend(args.first().cloned());
                }
            }
        });
        // 踏み台の実引数として現れること自体は中身を入れ替えない (同じ閉包を何度渡しても拒まない)。
        let tramp_ids: Vec<u32> = calls.iter().map(|a| peel(a).id).collect();
        let mut tr: Vec<(usize, String)> = vec![];
        for a in &calls {
            if let Err(msg) = trampoline_arg(d, &b.body, a, &tramp_ids) {
                tr.push((a.line, msg));
            }
        }
        tr.sort();
        tr.dedup();
        for (line, msg) in tr {
            out.push(Diag { file: d.file.clone(), code: "E5005".into(), fqn: d.name.clone(), line, col: 0, msg });
        }
    }
    out
}

fn is_trampoline(p: &Program, d: &crate::program::Def, e: &TExpr, callee: &TExpr) -> bool {
    if let Some(Callee::Def(i)) = &e.res {
        return p.defs[*i].name == "core.ffi.trampoline";
    }
    let TKind::Path(segs) = &callee.kind else { return false };
    matches!(p.resolve(segs, &d.file), Some(r) if r.rest.is_empty() && matches!(r.target, Target::Sig(i) if p.defs[i].name == "core.ffi.trampoline"))
}

fn peel(e: &TExpr) -> &TExpr {
    match &e.kind {
        TKind::Unary { op, operand } if matches!(op.as_str(), "&" | "&mut") => peel(operand),
        _ => e,
    }
}

const TRAMP_EFF: &str = "the closure passed to C through `core.ffi.trampoline` must be `uses [] panics never`";

/// E5005 (3.8): `core.ffi.trampoline` が返す関数ポインタは `uses [] panics never` なので、渡す閉包もそうでなければならない。
/// 式の形ではなく型で決める: 実引数の型が型パラメータなら境界 `core.ops.Fn*<.., [], never>`、閉包の型なら、その名前の束縛へ入る
/// 全ての値 (`let` の初期化子と代入。順序・ループに依らず和を取る) の閉包の型の効果。束縛へ入る値が閉包の式 (と if / match /
/// ブロックの枝) で尽くせない形、別名・取り込み・移動で書き換えられうる形 (直接の呼び出しと踏み台の実引数以外の使用) は
/// 決まらないとして拒む (fail-closed。型の同一性は効果を見ないので、`core.mem.replace` などで中身が入れ替わりうる)。
fn trampoline_arg(d: &crate::program::Def, body: &TExpr, a: &TExpr, tramp_ids: &[u32]) -> Result<(), String> {
    let undetermined = || {
        Err(format!(
            "{}; its effects cannot be determined here (pass `&mut x` where the local `x` is only bound or assigned to closure expressions and only called or passed to `core.ffi.trampoline`, or a type parameter bounded by `core.ops.FnMut<(A,), R, [], never>`)",
            TRAMP_EFF
        ))
    };
    let pure = |t: &Ty| matches!(t, Ty::Closure { eff: crate::types::Eff(Some(i)), .. } if i.uses.is_empty() && i.may == Some(false));
    match super::effects_inst::strip_refs(&a.ty) {
        Ty::Param(n) => {
            return match super::effects_inst::bound_effects(d, &n) {
                Some((u, Some(false))) if u.is_empty() => Ok(()),
                _ => Err(format!("{} (the bound of `{}` must declare `[]` and `never`)", TRAMP_EFF, n)),
            }
        }
        Ty::Closure { .. } => {}
        _ => return undetermined(),
    }
    let x = peel(a);
    let name = match &x.kind {
        TKind::Path(s) if s.len() == 1 && matches!(x.place, Some(Place::Local(..))) => s[0].clone(),
        _ => return undetermined(),
    };
    if d.params.iter().any(|q| q.0 == name) {
        return undetermined();
    }
    fn binds(q: &TPat, name: &str) -> bool {
        q.name.as_deref() == Some(name) || q.children.iter().any(|c| binds(c, name))
    }
    /// 束縛へ入る値が `uses [] panics never` の閉包か (`None` = 閉包の式と枝で尽くせない)。
    fn src_pure(e: &TExpr, pure: &dyn Fn(&Ty) -> bool) -> Option<bool> {
        if matches!(e.ty, Ty::Never) {
            return Some(true);
        }
        match &e.kind {
            TKind::Closure { .. } => Some(pure(&e.ty)),
            TKind::If { then, els: Some(els), .. } => Some(src_pure(then, pure)? && src_pure(els, pure)?),
            TKind::Match { arms, .. } => arms.iter().try_fold(true, |acc, m| Some(acc && src_pure(&m.body, pure)?)),
            TKind::Block(ss) => match ss.last() {
                Some(TStmt::Expr(v)) => src_pure(v, pure),
                _ => None,
            },
            _ => None,
        }
    }
    let mut ok_ids: Vec<u32> = tramp_ids.to_vec();
    let mut srcs: Vec<Option<bool>> = vec![];
    let mut bad = false;
    super::impl_sig::walk(body, &mut |e| {
        let is_name = |t: &TExpr| matches!(&t.kind, TKind::Path(s) if s.len() == 1 && s[0] == name);
        match &e.kind {
            TKind::Block(ss) => {
                for s in ss {
                    match s {
                        TStmt::Let { pat, init } if binds(pat, &name) => {
                            if pat.kind != "PBind" {
                                bad = true;
                            }
                            srcs.extend(init.iter().map(|v| src_pure(v, &pure)));
                        }
                        TStmt::Assign { place, value } if is_name(place) => {
                            ok_ids.push(place.id);
                            srcs.push(src_pure(value, &pure));
                        }
                        _ => {}
                    }
                }
            }
            // 直接の呼び出し `x(..)` は中身を入れ替えない。
            TKind::Call { callee, .. } if is_name(callee) => ok_ids.push(callee.id),
            TKind::Match { arms, .. } => bad |= arms.iter().any(|m| binds(&m.pat, &name)),
            TKind::Closure { params, captures, .. } => bad |= params.iter().any(|q| q.name == name) || captures.iter().any(|c| c.name == name),
            _ => {}
        }
        bad |= e.pats.iter().any(|q| binds(q, &name));
    });
    super::impl_sig::walk(body, &mut |e| {
        if matches!(&e.kind, TKind::Path(s) if s.len() == 1 && s[0] == name) && !ok_ids.contains(&e.id) {
            bad = true;
        }
    });
    if bad || srcs.is_empty() {
        return undetermined();
    }
    if srcs.iter().any(|v| v.is_none()) {
        return undetermined();
    }
    if srcs.iter().all(|v| *v == Some(true)) {
        Ok(())
    } else {
        Err(TRAMP_EFF.into())
    }
}
