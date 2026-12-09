//! 規則 R: 範囲型 (`type t.Percent = u8 range 0..=100`) の作り方 (設計_証明の導入 2.3、E2086)。
//! 範囲型の `T.new(v)` は、範囲内の整数リテラルだけを受ける (範囲の検査は検査時に終わる)。変数・式・範囲外のリテラルは
//! `T.try_from_<基>(x)` (範囲外は Err) を通す。`new` を関数値として取り出す (`let f = t.Percent.new`) と引数が見えなくなるので、同じに拒む。
//! 範囲型の値が範囲を外れないことの根拠はこの規則と `try_from_<基>` の本体の 2 つだけ (欄は E1122 で書けない)。

use std::collections::HashSet;

use crate::check::Diag;
use crate::program::{Program, Resolved, Target};
use crate::tast::*;

/// `new` の定義が範囲型のものなら、その範囲と型名と基の型。
fn range_new(p: &Program, di: usize) -> Option<((i128, i128), String)> {
    let d = &p.defs[di];
    let ty = d.name.strip_suffix(".new")?;
    let td = &p.defs[*p.types.get(ty)?];
    if d.kw != "fn" || d.line != 0 {
        return None;
    }
    Some((td.range?, ty.to_string()))
}

/// 引数の整数リテラルの値 (`-` が前に付いた形も、字句が 1 つにまとめた `-5` も)。
fn lit_value(e: &TExpr) -> Option<i128> {
    match &e.kind {
        TKind::Lit(s) => {
            let mut it = s.split(':');
            if it.next()? != "int" {
                return None;
            }
            it.next()?.parse().ok()
        }
        TKind::Unary { op, operand } if op == "-" => lit_value(operand).and_then(|v| v.checked_neg()),
        _ => None,
    }
}

pub fn check(p: &Program, user: &[usize], tast: &Tast) -> Vec<Diag> {
    let mut out: Vec<Diag> = vec![];
    for &di in user {
        let d = &p.defs[di];
        let Some(b) = tast.bodies.get(&di) else { continue };
        let mut found: Vec<(usize, String)> = vec![];
        let mut called: HashSet<ExprId> = HashSet::new();
        super::impl_sig::walk(&b.body, &mut |e| match &e.kind {
            TKind::Call { callee, args } => {
                let target = match &e.res {
                    Some(Callee::Def(t)) => Some(*t),
                    _ => path_target(p, callee, &d.file),
                };
                let Some(((lo, hi), ty)) = target.and_then(|t| range_new(p, t)) else { return };
                called.insert(callee.id);
                match args.first().and_then(lit_value) {
                    Some(v) if (lo..=hi).contains(&v) => {}
                    Some(v) => found.push((e.line, format!("the literal {} is outside the range {}..={} of `{}`: write a value in the range, or use `{}.try_from_*(x)`", v, lo, hi, ty, ty))),
                    None => found.push((e.line, format!("`{0}.new` takes an integer literal inside {1}..={2}; a variable or an expression goes through `{0}.try_from_*(x)` (an `Err` when out of range)", ty, lo, hi))),
                }
            }
            TKind::Path(_) if !called.contains(&e.id) => {
                if let Some((_, ty)) = path_target(p, e, &d.file).and_then(|t| range_new(p, t)) {
                    found.push((e.line, format!("`{0}.new` is called with an integer literal; it is not a function value (use `{0}.try_from_*` for a computed value)", ty)));
                }
            }
            _ => {}
        });
        for (line, msg) in found {
            let dg = Diag { file: d.file.clone(), code: "E2086".into(), fqn: d.name.clone(), line, col: 0, msg };
            if !out.iter().any(|o| o.file == dg.file && o.line == dg.line && o.msg == dg.msg) {
                out.push(dg);
            }
        }
    }
    out
}

fn path_target(p: &Program, e: &TExpr, file: &str) -> Option<usize> {
    let TKind::Path(segs) = &e.kind else { return None };
    match p.resolve(segs, file) {
        Some(Resolved { target: Target::Fn(i), .. }) => Some(i),
        _ => None,
    }
}
