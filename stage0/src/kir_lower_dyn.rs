//! `Box<T>` と `Box<dyn Tr>` の下ろし (設計_KIR.md 21 章)。
//!
//! `kir_lower` の子モジュールとして `Lw` の非公開の項目を使う。
//!
//! - `Box<T, System>` は所有するヒープの 1 要素へのポインタ (型 `box<..>`、`{ptr}`)。`Box.new` は確保して中身を書き、
//!   移動と解放は所有物を持つ型と同じ規則 (解放のとき中身を先に解放して確保を返す。`kir_lower_coll.rs` の `drop_value`)。
//! - `Box<dyn Tr, System>` はデータの番地と vtable の番号の組 (型 `dynbox<Tr>`、`{ptr, vt}`)。`into_dyn` が (トレイト, 具体型) の
//!   組を登録して番号を振る。KIR には間接呼び出しがないので、`dyn` のメソッド呼び出しは vtable の番号で分岐する補助関数
//!   `dyn.call.<Tr>.<m>` を呼ぶ (閉じた世界の単相化。補助関数は全関数を下ろした後に `synth` が作る)。
//!   データの解放も同じ作りの補助関数 `dyn.drop` が、番号ごとに具体型の中身を解放して確保を返す。

use std::collections::{BTreeMap, BTreeSet};

use crate::check::{items, nf, nlineno as nline, nname, st, strs};
use crate::kir::{size_of, Block, Cc, Func, Op, Pointee, Term, Ty, VId};
use crate::parser::V;
use crate::program::{Def, Program, Target as Tgt};
use crate::types::{from_v, Ty as Src};

use super::agg::{trait_fqn, AggTab, VtEntry};
use super::{coll, Lw, TyIdx, LR};

/// 呼び先の標準ライブラリの関数の名前 (`import` した別名の形 `boxed.Box.new` も FQN にする)。
fn canon(lw: &Lw, callee: &V) -> Option<String> {
    let r = lw.path_res(callee)?;
    if !r.rest.is_empty() {
        return None;
    }
    match r.target {
        Tgt::Native(n) => Some(n),
        Tgt::Sig(di) | Tgt::Fn(di) => Some(lw.p.defs[di].name.clone()),
        _ => None,
    }
}

/// 呼び出しの引数がアロケータ `std.alloc.SYSTEM` か。
fn is_system(a: &V) -> bool {
    nname(a) == "Path" && strs(&nf(a)[0]) == ["std", "alloc", "SYSTEM"]
}

/// 値 `v` が `Box` (またはその参照) なら、`Box` の値を取り出す。参照は読む。
fn unref_ty(_lw: &Lw, t: Ty) -> Ty {
    match t {
        Ty::Ref(_, Pointee::Agg(ai)) => Ty::Agg(ai),
        t => t,
    }
}

fn unref(lw: &mut Lw, v: VId) -> VId {
    match lw.vty(v) {
        Ty::Ref(_, Pointee::Agg(ai)) => lw.emit(Ty::Agg(ai), Op::Load(v)),
        _ => v,
    }
}

/// `Box` 系の型 (`box<..>` / `dynbox<..>` とその参照) か。参照を外した型を返す。
fn box_kind(lw: &Lw, t: Ty) -> Option<Ty> {
    let t = match t {
        Ty::Ref(_, Pointee::Agg(ai)) => Ty::Agg(ai),
        t => t,
    };
    let a = lw.aggs.borrow();
    (a.box_elem(t).is_some() || a.is_dynbox(t)).then_some(t)
}

/// 局所からのフィールドの経路 `x.f.g` の型 (命令は作らない)。
fn path_ty(lw: &Lw, segs: &[String]) -> Option<Ty> {
    let s = lw.lookup(&segs[0])?;
    let mut t = lw.slots[s].1;
    for n in &segs[1..] {
        let ai = match t {
            Ty::Agg(ai) | Ty::Ref(_, Pointee::Agg(ai)) => ai,
            _ => return None,
        };
        let a = lw.aggs.borrow();
        match &a.defs[ai as usize].kind {
            crate::kir::AggKind::Struct(fs) => t = fs.iter().find(|f| f.name == *n)?.ty,
            _ => return None,
        }
    }
    Some(t)
}

/// `Box.new` / `Box.into_dyn` / `Box.into_inner` の自由関数の形と、`x.f.m(..)` の形の `Box` のメソッド。扱わないなら `None`。
pub(super) fn try_call(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    if nname(&f[0]) != "Path" {
        return None;
    }
    let segs = strs(&nf(&f[0])[0]);
    let args = items(&f[1]).to_vec();
    // `x.f.m(..)` (局所から始まる経路で、型が Box)
    if segs.len() >= 2 && lw.lookup(&segs[0]).is_some() {
        let t = path_ty(lw, &segs[..segs.len() - 1])?;
        let bt = box_kind(lw, t)?;
        let m = segs[segs.len() - 1].clone();
        let consume = m == "into_inner";
        let s = lw.lookup(&segs[0])?;
        let base = if consume && segs.len() == 2 {
            lw.own_emit(&segs[0], s, crate::kir::OwnKind::Consume);
            coll::path_read(lw, s)
        } else {
            coll::path_peek(lw, s)
        };
        let recv = match lw.field_path(base, &segs[1..segs.len() - 1], nline(e)) {
            Ok(v) => v,
            Err(x) => return Some(Err(x)),
        };
        if m == "into_dyn" && args.is_empty() {
            // `b.into_dyn()` / `x.f.into_dyn()`: 受け手を消費する (局所そのものなら移動、欄なら部分移動)。
            let consumed = if segs.len() == 2 {
                lw.own_emit(&segs[0], s, crate::kir::OwnKind::Consume);
                coll::path_read(lw, s)
            } else {
                recv
            };
            return Some(into_dyn_val(lw, e, consumed));
        }
        let _ = bt;
        return Some(box_user_call(lw, e, recv, &m, &args).unwrap_or_else(|| method(lw, e, recv, &m, &args)));
    }
    let name = canon(lw, &nf(e)[0])?;
    match name.as_str() {
        "alloc.boxed.Box.new" => Some(box_new(lw, e, &args)),
        "alloc.closure.pack" => Some(coll::pack_closure(lw, e, &args)),
        "alloc.closure.try_clone" => Some(coll::try_clone_closure(lw, e, &args)),
        "alloc.boxed.Box.into_dyn" => Some(into_dyn(lw, e, &args)),
        "alloc.boxed.Box.into_inner" | "alloc.boxed.Box.as_ref" | "alloc.boxed.Box.as_mut" if args.len() == 1 => {
            let m = name.rsplit('.').next().unwrap().to_string();
            let recv = if m == "into_inner" { lw.expr(&args[0]) } else { lw.expr_peek(&args[0]) };
            match recv {
                Ok(Some(v)) => Some(method(lw, e, v, &m, &[])),
                Ok(None) => Some(Ok(None)),
                Err(x) => Some(Err(x)),
            }
        }
        _ => None,
    }
}

/// `e.m(..)` の形で受け手の型が Box のもの。
pub(super) fn try_mcall(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    let rt = lw.ty_of(&f[0]).ok()?;
    box_kind(lw, rt)?;
    let m = st(&f[1]);
    let args = items(&f[2]).to_vec();
    // `b.into_dyn()` は `Box.into_dyn(b)` と同じ (受け手を消費する)。
    if m == "into_dyn" && args.is_empty() {
        return Some(into_dyn(lw, e, std::slice::from_ref(&f[0])));
    }
    let recv = if m == "into_inner" { lw.expr(&f[0]) } else { lw.expr_peek(&f[0]) };
    match recv {
        Ok(Some(v)) => Some(box_user_call(lw, e, v, &m, &args).unwrap_or_else(|| method(lw, e, v, &m, &args))),
        Ok(None) => Some(Ok(None)),
        Err(x) => Some(Err(x)),
    }
}

/// `b.m(..)` で `b` が `Box<T>` (入れ子の `Box<Box<T>>` も) で、`m` が `T` の利用者のメソッド (検査器の自動の参照外し): 箱をたどって
/// 中身への参照を作り、通常のメソッド呼び出しの受け手にする。`T` が `dyn` の箱や、`T` にそのメソッドがなければ `None`。
fn box_user_call(lw: &mut Lw, e: &V, recv0: VId, m: &str, args: &[V]) -> Option<LR<Option<VId>>> {
    // 型は KIR の型で見る (検査器の自動の参照外しで式の型表の受け手の型は中身になっていることがある)。
    let mut k = unref_ty(lw, lw.vty(recv0));
    let mut depth = 0;
    while let Some(el) = lw.aggs.borrow().box_elem(k) {
        k = el;
        depth += 1;
    }
    if matches!(m, "as_ref" | "as_mut" | "into_inner" | "into_dyn") {
        return None;
    }
    let Ty::Agg(ai) = k else { return None };
    let tn = lw.aggs.borrow().defs[ai as usize].name.clone();
    if depth == 0 || tn.contains('<') || !tn.contains('.') {
        return None;
    }
    let t = Src::Named(tn.clone(), vec![], crate::types::Rgs::default());
    let di = match lw.p.lookup_fqn(&format!("{}.{}", tn, m))? {
        Tgt::Fn(di) if lw.p.defs[di].is_method() => di,
        _ => return None,
    };
    let want_mut = matches!(from_v(&lw.p.defs[di].params[0].1, &std::collections::HashSet::new()), Src::Ref(true, ..));
    let run = |lw: &mut Lw| -> LR<Option<VId>> {
        let mut recv = recv0;
        for i in 0..depth {
            recv = unref(lw, recv);
            let Some(elem) = lw.aggs.borrow().box_elem(lw.vty(recv)) else {
                return lw.err(nline(e), "Box のメソッド呼び出し: 受け手が Box<T> でない");
            };
            let p = lw.emit(Ty::Ptr(0), Op::Field { a: recv, off: 0 });
            if i + 1 < depth {
                recv = coll::box_load(lw, p, elem);
            } else {
                let Some(pt) = Pointee::of(elem) else { return lw.err(nline(e), "Box の中身は参照できる型だけ対象") };
                recv = lw.emit(Ty::Ref(want_mut, pt), Op::Bitcast { src: Ty::Ptr(0), a: p });
            }
        }
        lw.call_method(e, di, super::method_lower::Place::Val(recv, t.clone()), args)
    };
    Some(run(lw))
}

/// `Box.new(std.alloc.SYSTEM, v)`: 確保して中身を書く。結果は `Ok(box)` (確保の失敗は起こさない)。
fn box_new(lw: &mut Lw, e: &V, args: &[V]) -> LR<Option<VId>> {
    let line = nline(e);
    if args.len() != 2 || !is_system(&args[0]) {
        return lw.err(line, "Box.new のアロケータは std.alloc.SYSTEM だけ対象");
    }
    let rt = lw.ty_of(e)?;
    let Ty::Res(a, _) = rt else { return lw.err(line, "Box.new の結果の型が Result でない") };
    let Some(elem) = lw.aggs.borrow().box_elem(a.ty()) else {
        return lw.err(line, "Box.new の結果が Box<T> でない (Box<dyn> は into_dyn で作る)");
    };
    let Some(v) = lw.expr(&args[1])? else { return Ok(None) };
    if lw.vty(v) != elem {
        return lw.err(line, "Box.new の中身の型が Box の型と合わない");
    }
    // 中身が型つきにできる箱は、確保と書き込みを補助の関数 (origin = rt。`ksn.box.new.<T>`) に出し、型つきの番地を受け取る (利用者の関数に型なしの命令を置かない)。
    if lw.aggs.borrow().typable_box_elem(elem) {
        let pty = lw.aggs.borrow_mut().box_ptr_ty(elem);
        let name = super::chan_lower::reg_box_new(lw, elem, pty, a.ty());
        let b = super::thread_lower::rt_call(lw, &name, vec![v], a.ty());
        return Ok(Some(lw.emit(rt, Op::Ok(b))));
    }
    let sz = size_of(&lw.aggs.borrow().defs, elem).max(1);
    let n = lw.emit(Ty::Usize, Op::Const(sz as i128));
    let p = lw.emit(Ty::Ptr(0), Op::HeapAlloc(n));
    let pt = Pointee::of(elem).expect("Box の中身は参照できる型");
    let r = lw.emit(Ty::Ref(true, pt), Op::Bitcast { src: Ty::Ptr(0), a: p });
    lw.emit(Ty::Unit, Op::Store { ptr: r, val: v });
    let b = lw.emit(a.ty(), Op::Make { variant: None, fields: vec![p] });
    Ok(Some(lw.emit(rt, Op::Ok(b))))
}

/// `Box.into_dyn(b)`: データの番地はそのまま、(トレイト, 具体型) の vtable の番号を付ける。
fn into_dyn(lw: &mut Lw, e: &V, args: &[V]) -> LR<Option<VId>> {
    let line = nline(e);
    if args.len() != 1 {
        return lw.err(line, "Box.into_dyn の引数は 1 つのはず");
    }
    let dst = lw.src_ty(e)?;
    let src = lw.src_ty(&args[0])?;
    let (Src::Named(_, da, _), Src::Named(_, sa, _)) = (&dst, &src) else {
        return lw.err(line, "Box.into_dyn の型が Box でない");
    };
    let (Some(Src::Dyn(trw, _, _)), Some(conc)) = (da.first(), sa.first()) else {
        return lw.err(line, "Box.into_dyn の変換先が dyn でない");
    };
    let tr = trait_fqn(lw.p, &lw.def.file, trw);
    let concrete_name = match conc {
        Src::Named(n, a, _) if a.is_empty() => n.clone(),
        Src::Prim(s) => s.clone(),
        other => return lw.err(line, format!("dyn にする型 {} は対象外 (型引数付きなど)", super::show(other))),
    };
    let concrete = lw.conv_t_why(conc).or_else(|w| lw.err(line, format!("dyn にする型の下ろしに失敗: {}", w)))?;
    if Pointee::of(concrete).is_none() {
        return lw.err(line, "dyn にする型は参照できる型だけ対象");
    }
    let dt = lw.conv_t_why(&dst).or_else(|w| lw.err(line, format!("Box<dyn> の型の下ろしに失敗: {}", w)))?;
    let vt = {
        let mut a = lw.aggs.borrow_mut();
        match a.dynr.vts.iter().position(|v| v.tr == tr && v.concrete_name == concrete_name) {
            Some(k) => k,
            None => {
                a.dynr.vts.push(VtEntry { tr, concrete_name, concrete, file: lw.def.file.clone() });
                a.dynr.vts.len() - 1
            }
        }
    };
    let Some(b) = lw.expr(&args[0])? else { return Ok(None) };
    let b = unref(lw, b);
    let p = lw.emit(Ty::Ptr(0), Op::Field { a: b, off: 0 });
    let k = lw.emit(Ty::Usize, Op::Const(vt as i128));
    Ok(Some(lw.emit(dt, Op::Make { variant: None, fields: vec![p, k] })))
}

/// `b.into_dyn()` (受け手 `b` は評価済みの `Box<T>`): 具体型は KIR の型 (`box<T>` の `T`) から決める。
fn into_dyn_val(lw: &mut Lw, e: &V, b: VId) -> LR<Option<VId>> {
    let line = nline(e);
    let b = unref(lw, b);
    let dst = lw.src_ty(e)?;
    let Some(elem) = lw.aggs.borrow().box_elem(lw.vty(b)) else {
        return lw.err(line, "Box.into_dyn の型が Box でない");
    };
    let Src::Named(_, da, _) = &dst else { return lw.err(line, "Box.into_dyn の型が Box でない") };
    let Some(Src::Dyn(trw, _, _)) = da.first() else {
        return lw.err(line, "Box.into_dyn の変換先が dyn でない");
    };
    let tr = trait_fqn(lw.p, &lw.def.file, trw);
    let concrete_name = match elem {
        Ty::Agg(i) => lw.aggs.borrow().defs[i as usize].name.clone(),
        t => t.name().to_string(),
    };
    if concrete_name.contains('<') {
        return lw.err(line, format!("dyn にする型 {} は対象外 (型引数付きなど)", concrete_name));
    }
    let dt = lw.conv_t_why(&dst).or_else(|w| lw.err(line, format!("Box<dyn> の型の下ろしに失敗: {}", w)))?;
    let vt = {
        let mut a = lw.aggs.borrow_mut();
        match a.dynr.vts.iter().position(|v| v.tr == tr && v.concrete_name == concrete_name) {
            Some(k) => k,
            None => {
                a.dynr.vts.push(VtEntry { tr, concrete_name, concrete: elem, file: lw.def.file.clone() });
                a.dynr.vts.len() - 1
            }
        }
    };
    let p = lw.emit(Ty::Ptr(0), Op::Field { a: b, off: 0 });
    let k = lw.emit(Ty::Usize, Op::Const(vt as i128));
    Ok(Some(lw.emit(dt, Op::Make { variant: None, fields: vec![p, k] })))
}

/// 借用 `&T` / `&mut T` (`T` は利用者の構造体・列挙型) の値 `v` を、型 `target` (`dynref<Tr>` = `&dyn Tr`) にする。
/// 既に `target` の型ならそのまま。(トレイト, 具体型) の組を vtable に登録する。
pub(super) fn coerce_dynref(lw: &mut Lw, v: VId, target: Ty, line: usize) -> LR<VId> {
    if lw.vty(v) == target {
        return Ok(v);
    }
    let Some(tr) = lw.aggs.borrow().dynbox_trait(target) else { return Ok(v) };
    let Ty::Ref(_, Pointee::Agg(ai)) = lw.vty(v) else {
        return lw.err(line, format!("&dyn にする値の型 {} は対象外 (構造体・列挙型への借用だけ)", lw.vty(v).name()));
    };
    let concrete_name = lw.aggs.borrow().defs[ai as usize].name.clone();
    if !concrete_name.contains('.') || concrete_name.contains('<') {
        return lw.err(line, format!("dyn にする型 {} は対象外 (型引数付きなど)", concrete_name));
    }
    let concrete = Ty::Agg(ai);
    let vt = {
        let mut a = lw.aggs.borrow_mut();
        match a.dynr.vts.iter().position(|x| x.tr == tr && x.concrete_name == concrete_name) {
            Some(k) => k,
            None => {
                a.dynr.vts.push(VtEntry { tr, concrete_name, concrete, file: lw.def.file.clone() });
                a.dynr.vts.len() - 1
            }
        }
    };
    let src = lw.vty(v);
    let p = lw.emit(Ty::Ptr(0), Op::Bitcast { src, a: v });
    let k = lw.emit(Ty::Usize, Op::Const(vt as i128));
    Ok(lw.emit(target, Op::Make { variant: None, fields: vec![p, k] }))
}

/// 型 `t` が `&dyn Tr` (`dynref<..>`) か。
pub(super) fn is_dynref(lw: &Lw, t: Ty) -> bool {
    matches!(t, Ty::Agg(i) if lw.aggs.borrow().defs[i as usize].name.starts_with("dynref<"))
}

/// Box の値 (または参照) `recv` へのメソッド呼び出し。
fn method(lw: &mut Lw, e: &V, recv: VId, m: &str, args: &[V]) -> LR<Option<VId>> {
    let line = nline(e);
    let recv = unref(lw, recv);
    let bt = lw.vty(recv);
    let elem = lw.aggs.borrow().box_elem(bt);
    if let Some(elem) = elem {
        let p = lw.emit(Ty::Ptr(0), Op::Field { a: recv, off: 0 });
        return match m {
            "as_ref" | "as_mut" => {
                if lw.aggs.borrow().is_vec(elem) {
                    return Ok(Some(p));
                }
                let pt = Pointee::of(elem).expect("Box の中身は参照できる型");
                Ok(Some(lw.emit(Ty::Ref(m == "as_mut", pt), Op::Bitcast { src: Ty::Ptr(0), a: p })))
            }
            "into_inner" => {
                let v = coll::box_load(lw, p, elem);
                lw.emit(Ty::Unit, Op::HeapFree(p));
                Ok(Some(v))
            }
            _ => lw.err(line, format!("Box のメソッド {} は対象外", m)),
        };
    }
    let Some(tr) = lw.aggs.borrow().dynbox_trait(bt) else {
        return lw.err(line, format!("Box のメソッド {} は対象外", m));
    };
    if matches!(m, "as_ref" | "as_mut") && !is_dynref(lw, bt) {
        // `&dyn Tr` / `&mut dyn Tr`: 同じ組を所有しない型にする。
        let dr = lw.aggs.borrow_mut().dynbox_named("dynref", &tr);
        let p = lw.emit(Ty::Ptr(0), Op::Field { a: recv, off: 0 });
        let vt = lw.emit(Ty::Usize, Op::Field { a: recv, off: 8 });
        return Ok(Some(lw.emit(dr, Op::Make { variant: None, fields: vec![p, vt] })));
    }
    if matches!(m, "as_ref" | "as_mut" | "into_inner") {
        return lw.err(line, format!("Box<dyn> の {} は対象外", m));
    }
    let p = lw.emit(Ty::Ptr(0), Op::Field { a: recv, off: 0 });
    let vt = lw.emit(Ty::Usize, Op::Field { a: recv, off: 8 });
    let mut vs = vec![p, vt];
    let mut held = vec![];
    for a in args {
        match lw.expr(a)? {
            Some(v) => {
                coll::tmp_hold(lw, v);
                held.push(v);
                vs.push(v);
            }
            None => {
                coll::tmp_release(lw, &held);
                return Ok(None);
            }
        }
    }
    coll::tmp_release(lw, &held);
    let rt = lw.ty_of(e)?;
    let pts: Vec<Ty> = vs[2..].iter().map(|v| lw.vty(*v)).collect();
    {
        let mut a = lw.aggs.borrow_mut();
        let sig = (pts, rt);
        match a.dynr.calls.get(&(tr.clone(), m.to_string())) {
            Some(old) if *old != sig => {
                drop(a);
                return lw.err(line, format!("dyn {} の {} の呼び出しで引数・戻り値の型が食い違う", tr, m));
            }
            _ => {
                a.dynr.calls.insert((tr.clone(), m.to_string()), sig);
            }
        }
    }
    let callee = format!("dyn.call.{}.{}", tr, m);
    lw.callees.insert(callee.clone());
    Ok(Some(lw.emit(rt, Op::Call { callee, args: vs })))
}

// ------------------------------------------------ 補助関数 (全関数を下ろした後に作る)

/// 補助関数を 1 つ組み立てる (`Lw` の部品を借りて、手でブロックを置く)。
pub(super) fn build<'a>(
    p: &'a Program,
    tys: &'a TyIdx,
    aggs: &'a std::cell::RefCell<AggTab>,
    def: &'a Def,
    params: &[Ty],
    body: impl FnOnce(&mut Lw<'a>, &[VId]) -> Ty,
    fx: impl FnOnce(&BTreeSet<String>) -> (Vec<String>, bool),
    name: &str,
) -> (Func, BTreeSet<String>) {
    let mut lw = Lw::new(p, tys, aggs, def);
    let (b0, pv) = lw.new_block(params);
    debug_assert_eq!(b0, 0);
    lw.cur = Some(0);
    lw.scopes.push(vec![]);
    let ret = body(&mut lw, &pv);
    lw.flush_allocas();
    let (uses, may_panic) = fx(&lw.callees);
    let mut blocks: Vec<Block> = lw
        .blocks
        .into_iter()
        .map(|b| Block { params: b.params, insts: b.insts, term: b.term.unwrap_or(Term::Unreachable) })
        .collect();
    coll::finish(&mut blocks, std::mem::take(&mut lw.coll.allocas));
    let f = Func { fqn: name.to_string(), key: name.to_string(), uses, may_panic, stack: None, ret, link: None, origin: crate::kir::Origin::Rt, full_power: false, blocks };
    (f, lw.callees)
}

/// 登録された `dyn` の呼び出しと解放の補助関数を `ok` に足す。呼び先が下ろせなかった補助関数は、
/// 既存の「呼び先が未対応」の規則で呼び出し元ごと外れる。
pub(super) fn synth(p: &Program, tys: &TyIdx, aggs: &std::cell::RefCell<AggTab>, def: &Def, ok: &mut Vec<(Func, BTreeSet<String>)>) {
    let reg = aggs.borrow().dynr.clone();
    // 呼び出しの補助関数 `dyn.call.<Tr>.<m>(data, vt, args..)`
    for ((tr, m), (pts, ret)) in &reg.calls {
        let entries: Vec<(usize, &VtEntry)> = reg.vts.iter().enumerate().filter(|(_, v)| v.tr == *tr).collect();
        let mut params = vec![Ty::Ptr(0), Ty::Usize];
        params.extend(pts.iter().copied());
        let name = format!("dyn.call.{}.{}", tr, m);
        let existing: BTreeMap<String, (Vec<String>, bool)> =
            ok.iter().map(|(f, _)| (f.key.clone(), (f.uses.clone(), f.may_panic))).collect();
        let ret = *ret;
        let (f, callees) = build(
            p,
            tys,
            aggs,
            def,
            &params,
            |lw, pv| {
                for (k, ent) in &entries {
                    let mname = format!("{}.{}", ent.concrete_name, m);
                    let self_mut = p
                        .defs
                        .iter()
                        .find(|d| d.name == mname && d.kw == "fn" && !d.params.is_empty())
                        .map(|d| matches!(from_v(&d.params[0].1, &Default::default()), Src::Ref(true, _, _)))
                        .unwrap_or(true);
                    let kk = lw.emit(Ty::Usize, Op::Const(*k as i128));
                    let c = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: pv[1], b: kk });
                    let (yes, _) = lw.new_block(&[]);
                    let (no, _) = lw.new_block(&[]);
                    lw.branch(c, (yes, vec![]), (no, vec![]));
                    lw.cur = Some(yes);
                    let pt = Pointee::of(ent.concrete).expect("登録のとき確かめた");
                    let r = lw.emit(Ty::Ref(self_mut, pt), Op::Bitcast { src: Ty::Ptr(0), a: pv[0] });
                    let mut cargs = vec![r];
                    cargs.extend(pv[2..].iter().copied());
                    lw.callees.insert(mname.clone());
                    let res = lw.emit(ret, Op::Call { callee: mname, args: cargs });
                    lw.terminate(Term::Ret(res));
                    lw.cur = Some(no);
                }
                lw.terminate(Term::Unreachable);
                ret
            },
            |cs| {
                let mut uses = BTreeSet::new();
                let mut may = false;
                for c in cs {
                    match existing.get(c) {
                        Some((u, mp)) => {
                            uses.extend(u.iter().cloned());
                            may |= *mp;
                        }
                        None => may = true,
                    }
                }
                (uses.into_iter().collect(), may)
            },
            &name,
        );
        ok.push((f, callees));
    }
    // 解放の補助関数 `dyn.drop(data, vt)`: 具体型の中身を解放してから確保を返す
    if reg.drop_used {
        let (f, callees) = build(
            p,
            tys,
            aggs,
            def,
            &[Ty::Ptr(0), Ty::Usize],
            |lw, pv| {
                let (join, _) = lw.new_block(&[]);
                for (k, ent) in reg.vts.iter().enumerate() {
                    if !lw.aggs.borrow().owns_heap(ent.concrete) {
                        continue;
                    }
                    let kk = lw.emit(Ty::Usize, Op::Const(k as i128));
                    let c = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: pv[1], b: kk });
                    let (yes, _) = lw.new_block(&[]);
                    let (no, _) = lw.new_block(&[]);
                    lw.branch(c, (yes, vec![]), (no, vec![]));
                    lw.cur = Some(yes);
                    let v = coll::box_load(lw, pv[0], ent.concrete);
                    coll::drop_value(lw, v, ent.concrete);
                    lw.goto(join, vec![]);
                    lw.cur = Some(no);
                }
                lw.goto(join, vec![]);
                lw.cur = Some(join);
                lw.emit(Ty::Unit, Op::HeapFree(pv[0]));
                let u = lw.unit();
                lw.terminate(Term::Ret(u));
                Ty::Unit
            },
            |_| (vec![], false),
            "dyn.drop",
        );
        ok.push((f, callees));
    }
}
