//! `unsafe` ブロック、`extern` の呼び出し、`core.ptr.*` の下ろし (段階 1)。
//!
//! `kir_lower.rs` の子モジュール (`#[path]` で読み込む) なので、`Lw` の非公開の項目を使う.
//!
//! - `unsafe "名" "理由" { .. }`: 中身のブロックをそのまま下ろす.
//! - `core.ptr.read/write/add/null_mut/is_null/from_mut/from_ref/cast`: KIR の
//!   `MemLoad` / `MemStore` / `PtrAdd` / `Const(0)` / `Bitcast` (ref<->ptr) を使う.
//! - `extern` の呼び出し: `Op::Call` で表し、関数は `Func.link` にリンク名を持つ.
//!   LLVM 側で `declare` して C の呼び出し規約で呼ぶ。参照実行器は `ffi::call_generic`
//!   でホストの C 関数を呼ぶ.

use std::collections::HashSet;

use crate::check::{is_nil, items, nlineno as nline, strs};
use crate::kir::{self, Aop, Block, Func, Mode, Op, Pointee, Term, Ty, VId};
use crate::parser::V;
use crate::program::{Def, Program, Target as Tgt};
use crate::types::{from_v, Cap, Ty as Src};

use super::{agg, Lw, LR, show};

/// `core.ptr.*` と `extern` の呼び出し。`call` から `builtin_call` の後に呼ばれる。
/// 対象外なら `None`。
pub(super) fn ffi_call(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = crate::check::nf(e);
    let segs = strs(&crate::check::nf(&f[0])[0]);
    if segs.len() >= 3 && segs[0] == "core" && segs[1] == "ptr" {
        return Some(ptr_call(lw, e, &segs[2], f.get(2).cloned().unwrap_or(crate::parser::V::Nil)));
    }
    if segs.len() == 3 && segs[0] == "core" && segs[1] == "mem" && segs[2] == "size_of" {
        let line = nline(e);
        let targs = f.get(2).cloned().unwrap_or(crate::parser::V::Nil);
        return Some((|| {
            if !items(&f[1]).is_empty() {
                return lw.err(line, "core.mem.size_of は引数を取らない");
            }
            let elem = ptr_elem_ty(lw, &targs, line)?;
            let sz = kir::size_of(&lw.aggs.borrow().defs, elem) as i128;
            Ok(Some(lw.emit(Ty::Usize, Op::Const(sz))))
        })());
    }
    if segs.join(".") == "core.ffi.trampoline" {
        return Some(super::coll::trampoline(lw, e));
    }
    // `extern` 宣言の呼び出し。
    let line = nline(e);
    let Some(target) = lw.path_res(&f[0]).map(|r| r.target) else { return None };
    let Tgt::Sig(di) = target else { return None };
    let d = &lw.p.defs[di];
    if d.kw != "extern" {
        return None;
    }
    Some(extern_call(lw, e, d, line))
}

/// `unsafe "名" "理由" { .. }`。中身のブロックをそのまま下ろす。
pub(super) fn unsafe_block(lw: &mut Lw, e: &V) -> LR<Option<VId>> {
    let f = crate::check::nf(e);
    // `Unsafe(name, reason, block)`: f[2] はブロック。
    lw.expr(&f[2])
}

// ---------------------------------------------------------------- core.ptr.*

fn ptr_call(lw: &mut Lw, e: &V, name: &str, targs: V) -> LR<Option<VId>> {
    let f = crate::check::nf(e);
    let line = nline(e);
    let args = items(&f[1]);
    match name {
        "null_mut" => {
            if !args.is_empty() {
                return lw.err(line, "core.ptr.null_mut は引数を取らない");
            }
            Ok(Some(lw.emit(Ty::Ptr(0), Op::Const(0))))
        }
        "is_null" => {
            if args.len() != 1 {
                return lw.err(line, "core.ptr.is_null は 1 個の引数を取る");
            }
            let Some(p) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(p) != Ty::Ptr(0) {
                return lw.err(line, "core.ptr.is_null の引数はポインタのはず");
            }
            let zero = lw.emit(Ty::Ptr(0), Op::Const(0));
            Ok(Some(lw.emit(Ty::Bool, Op::Cmp { cc: kir::Cc::Eq, ty: Ty::Ptr(0), a: p, b: zero })))
        }
        "read" => {
            if args.len() != 1 {
                return lw.err(line, "core.ptr.read は 1 個の引数を取る");
            }
            let Some(p) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(p) != Ty::Ptr(0) {
                return lw.err(line, "core.ptr.read の引数はポインタのはず");
            }
            let ty = lw.ty_of(e)?;
            ptr_check(lw, CHECK_READ, p, ty);
            if let Ty::Agg(ai) = ty {
                // 集成体 (`layout c` の構造体など) は、番地を参照にして読む (配置は型表のとおり)。
                let r = lw.emit(Ty::Ref(false, Pointee::Agg(ai)), Op::Bitcast { src: Ty::Ptr(0), a: p });
                return Ok(Some(lw.emit(ty, Op::Load(r))));
            }
            if !crate::kir::memable(ty) {
                return lw.err(line, format!("core.ptr.read の型 {} は未対応", ty.name()));
            }
            Ok(Some(lw.emit(ty, Op::MemLoad { p, off: 0 })))
        }
        "write" => {
            if args.len() != 2 {
                return lw.err(line, "core.ptr.write は 2 個の引数を取る");
            }
            let Some(p) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(p) != Ty::Ptr(0) {
                return lw.err(line, "core.ptr.write の第 1 引数はポインタのはず");
            }
            let Some(v) = lw.expr(&args[1])? else { return Ok(None) };
            let ty = lw.vty(v);
            ptr_check(lw, CHECK_WRITE, p, ty);
            if let Ty::Agg(ai) = ty {
                let r = lw.emit(Ty::Ref(true, Pointee::Agg(ai)), Op::Bitcast { src: Ty::Ptr(0), a: p });
                return Ok(Some(lw.emit(Ty::Unit, Op::Store { ptr: r, val: v })));
            }
            if !crate::kir::memable(ty) {
                return lw.err(line, format!("core.ptr.write の型 {} は未対応", ty.name()));
            }
            Ok(Some(lw.emit(Ty::Unit, Op::MemStore { ty, p, off: 0, v })))
        }
        "add" | "add_const" => {
            if args.len() != 2 {
                return lw.err(line, "core.ptr.add は 2 個の引数を取る");
            }
            let Some(p) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(p) != Ty::Ptr(0) {
                return lw.err(line, "core.ptr.add の第 1 引数はポインタのはず");
            }
            let Some(n) = lw.expr(&args[1])? else { return Ok(None) };
            if lw.vty(n) != Ty::Usize {
                return lw.err(line, "core.ptr.add の第 2 引数は usize のはず");
            }
            let elem = match ptr_elem_ty(lw, &targs, line) {
                Ok(t) => t,
                // 型実引数を書かない `core.ptr.add(p, n)` は、ポインタの型から要素の型を取る。
                Err(e) => match lw.src_ty(&args[0]) {
                    Ok(Src::Ptr(_, inner)) => lw.conv_t(&inner).ok_or(e)?,
                    _ => return Err(e),
                },
            };
            let sz = kir::size_of(&lw.aggs.borrow().defs, elem) as u64;
            let szv = lw.emit(Ty::Usize, Op::Const(sz as i128));
            let off = lw.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: n, b: szv });
            Ok(Some(lw.emit(Ty::Ptr(0), Op::PtrAdd { p, off })))
        }
        "from_mut" | "from_ref" => {
            if args.len() != 1 {
                return lw.err(line, "core.ptr.from_mut/from_ref は 1 個の引数を取る");
            }
            let Some(r) = lw.expr(&args[0])? else { return Ok(None) };
            let rt = lw.vty(r);
            // `&mut T` / `&T` (スカラー・集成体への参照): ref → ptr のビットキャスト。
            // ただし、配列への参照は fat ポインタとして格納され、そのアドレスが ref になる
            // ため、中身をロードして ptr フィールドを取る必要がある。
            let is_fat = |lw: &Lw, ai: u32| lw.aggs.borrow().defs[ai as usize].name.starts_with("fat");
            let fat = match (pointee_of(rt), rt) {
                (Some(Pointee::Agg(ai)), _) if is_fat(lw, ai) => Some(lw.emit(Ty::Agg(ai), Op::Load(r))),
                (Some(p), _) => {
                    let m = matches!(rt, Ty::Ref(true, _));
                    let q = lw.emit(Ty::Ptr(0), Op::Bitcast { src: Ty::Ref(m, p), a: r });
                    let sz = kir::size_of(&lw.aggs.borrow().defs, p.ty()) as i128;
                    let n = lw.emit(Ty::Usize, Op::Const(sz));
                    super::thread_lower::rt_call(lw, PIN, vec![q, n], Ty::Unit);
                    return Ok(Some(q));
                }
                // `{ptr, len}` の fat ポインタ (スライス参照): 先頭の ptr フィールドを取る。
                (None, Ty::Agg(ai)) if is_fat(lw, ai) => Some(r),
                _ => None,
            };
            let Some(fat) = fat else { return lw.err(line, "core.ptr.from_mut/from_ref の引数は参照のはず") };
            let q = lw.emit(Ty::Ptr(0), Op::Field { a: fat, off: 0 });
            // 配列・スライスのピンは要素の数 × 要素の幅 (木走査のピンと同じ)。
            if let Ok(Src::Ref(_, inner, _)) = lw.src_ty(&args[0]) {
                if let Src::Array(et, _) | Src::Slice(et) = *inner {
                    if let Some(et) = lw.conv_t(&et) {
                        let len = lw.emit(Ty::Usize, Op::Field { a: fat, off: 8 });
                        let w = lw.emit(Ty::Usize, Op::Const(kir::size_of(&lw.aggs.borrow().defs, et) as i128));
                        let n = lw.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: len, b: w });
                        super::thread_lower::rt_call(lw, PIN, vec![q, n], Ty::Unit);
                    }
                }
            }
            Ok(Some(q))
        }
        "cast" | "cast_const" | "as_const" | "as_mut" => {
            if args.len() != 1 {
                return lw.err(line, "core.ptr.cast は 1 個の引数を取る");
            }
            let Some(p) = lw.expr(&args[0])? else { return Ok(None) };
            if lw.vty(p) != Ty::Ptr(0) {
                return lw.err(line, "core.ptr.cast の引数はポインタのはず");
            }
            Ok(Some(p))
        }
        _ => lw.err(line, format!("core.ptr.{} は段階 1 の対象外", name)),
    }
}

// 生ポインタの検査の補助 (`(ptr, usize) -> unit`)。KIR の本体は null だけを見て木走査と同じ文言で panic する (ネイティブ)。
// VM はこの呼び出しを命令に置き換え、木走査と同じ null 参照・ピン (`from_mut` / `from_ref` の値) の範囲の検査をする。
pub(crate) const CHECK_READ: &str = "ksn.ptr.check_read";
pub(crate) const CHECK_WRITE: &str = "ksn.ptr.check_write";
pub(crate) const PIN: &str = "ksn.ptr.pin";

/// `core.ptr.read` / `write` の前の検査: 番地 `p` から型 `ty` の幅を読み書きする。
fn ptr_check(lw: &mut Lw, which: &str, p: VId, ty: Ty) {
    let w = kir::size_of(&lw.aggs.borrow().defs, ty) as i128;
    let w = lw.emit(Ty::Usize, Op::Const(w));
    super::thread_lower::rt_call(lw, which, vec![p, w], Ty::Unit);
}

/// 全関数を下ろした後に、呼ばれた検査の補助 (何もしない本体) を足す。
pub(super) fn finish(ok: &mut Vec<(Func, std::collections::BTreeSet<String>)>) {
    for name in [CHECK_READ, CHECK_WRITE, PIN] {
        if ok.iter().any(|(_, cs)| cs.contains(name)) {
            let mut b = super::fb::Fb::new(&[Ty::Ptr(0), Ty::Usize]);
            let check = name != PIN;
            if check {
                let z = b.emit(Ty::Ptr(0), Op::Const(0));
                let isnull = b.emit(Ty::Bool, Op::Cmp { cc: kir::Cc::Eq, ty: Ty::Ptr(0), a: 0, b: z });
                let (bad, _) = b.block(&[]);
                let (good, _) = b.block(&[]);
                b.br_if(isnull, bad, good);
                b.at(bad);
                let what = if name == CHECK_WRITE { "core.ptr.write" } else { "core.ptr.read" };
                b.emit(Ty::Unit, Op::Panic { msg: format!("{}: null pointer dereference", what), arg: None });
                b.term(Term::Unreachable);
                b.at(good);
            }
            let u = b.emit(Ty::Unit, Op::Const(0));
            b.term(Term::Ret(u));
            ok.push((crate::kir_axioms::stamp(b.build(name, &[], Ty::Unit)), Default::default()));
        }
    }
}

fn pointee_of(t: Ty) -> Option<Pointee> {
    match t {
        Ty::Ref(_, Pointee::Agg(i)) => Some(Pointee::Agg(i)),
        Ty::Ref(_, Pointee::I8) => Some(Pointee::I8),
        Ty::Ref(_, Pointee::I16) => Some(Pointee::I16),
        Ty::Ref(_, Pointee::I32) => Some(Pointee::I32),
        Ty::Ref(_, Pointee::I64) => Some(Pointee::I64),
        Ty::Ref(_, Pointee::I128) => Some(Pointee::I128),
        Ty::Ref(_, Pointee::Isize) => Some(Pointee::Isize),
        Ty::Ref(_, Pointee::U8) => Some(Pointee::U8),
        Ty::Ref(_, Pointee::U16) => Some(Pointee::U16),
        Ty::Ref(_, Pointee::U32) => Some(Pointee::U32),
        Ty::Ref(_, Pointee::U64) => Some(Pointee::U64),
        Ty::Ref(_, Pointee::U128) => Some(Pointee::U128),
        Ty::Ref(_, Pointee::Usize) => Some(Pointee::Usize),
        Ty::Ref(_, Pointee::F32) => Some(Pointee::F32),
        Ty::Ref(_, Pointee::F64) => Some(Pointee::F64),
        Ty::Ref(_, Pointee::Bool) => Some(Pointee::Bool),
        _ => None,
    }
}

/// `core.ptr.*` の型実引数から要素型を取る。
fn ptr_elem_ty(lw: &Lw, targs: &V, line: usize) -> LR<Ty> {
    let ts = items(targs);
    let Some(first) = ts.first() else {
        return lw.err(line, "core.ptr.* に型実引数が必要");
    };
    let st = from_v(first, &HashSet::new());
    lw.conv_t(&st)
        .ok_or_else(|| format!("core.ptr.* の型 {} は未対応", show(&st)))
}

// ---------------------------------------------------------------- extern

fn extern_call(lw: &mut Lw, e: &V, d: &Def, line: usize) -> LR<Option<VId>> {
    let f = crate::check::nf(e);
    let args = items(&f[1]);
    let gn = HashSet::new();
    let mut pts: Vec<Ty> = vec![];
    // `fn(...)` 型のパラメータは C のコールバック用の関数ポインタ (`ptr`) として渡す。
    let mut is_fn: Vec<bool> = vec![];
    for (_, t) in &d.params {
        let st = from_v(t, &gn);
        is_fn.push(matches!(&st, Src::Closure { cap: Cap::Fn | Cap::Own, id: None, .. }));
        pts.push(src_to_kir(lw, &st, line)?);
    }
    let ret = if is_nil(&d.ret) {
        Ty::Unit
    } else {
        let st = from_v(&d.ret, &gn);
        src_to_kir(lw, &st, line)?
    };
    if pts.len() != args.len() {
        return lw.err(line, format!("extern {} の引数の個数が違う", d.name));
    }
    let mut vs = vec![];
    for (i, a) in args.iter().enumerate() {
        if is_fn[i] {
            // C のコールバック: 関数名から関数ポインタ (`ptr`) を作る。
            let Some(v) = fn_ptr_arg(lw, a, line, pts[i])? else { return Ok(None); };
            vs.push(v);
            continue;
        }
        match lw.expr(a)? {
            Some(v) => vs.push(v),
            None => return Ok(None),
        }
    }
    for (v, pt) in vs.iter().zip(pts.iter()) {
        if lw.vty(*v) != *pt {
            return lw.err(line, format!("extern {} の引数の型が合わない ({:?} / {:?})", d.name, lw.vty(*v), pt));
        }
    }
    lw.callees.insert(d.name.clone());
    Ok(Some(lw.emit(ret, Op::Call { callee: d.name.clone(), args: vs })))
}

/// `extern` の `fn(...)` 型の引数に渡される関数値から、C の関数ポインタ (`ptr`) を作る。
/// 取り込みの無い `fn` のみを受け付ける (クロージャの取り込みは C には渡せない)。
/// 引数・戻り値の型の一致は checker が既に保証している。
fn fn_ptr_arg(lw: &mut Lw, a: &V, line: usize, want: Ty) -> LR<Option<VId>> {
    // `core.ffi.trampoline` が返した関数ポインタを入れた局所変数 (関数値 `fn#`)。
    if crate::check::nname(a) == "Path" {
        let segs = strs(&crate::check::nf(a)[0]);
        if segs.len() == 1 && lw.lookup(&segs[0]).is_some() {
            // 呼び先が静的に決まる局所 (関数項目を渡された包みの引数): 取り込みが無ければその関数の番地を渡す。
            if let Some(super::coll::Kind::Closure { key, caps, .. }) = lw.lookup(&segs[0]).and_then(|s| lw.coll.kinds.get(&s).cloned()) {
                if !caps.is_empty() {
                    return lw.err(line, "extern の関数ポインタ引数のクロージャは取り込みを持てない (C には環境を渡せない)");
                }
                return Ok(Some(lw.emit(want, Op::FnPtr { callee: key })));
            }
            let Some(v) = lw.expr(a)? else { return Ok(None) };
            return Ok(Some(lw.coerce_fn(v, want)));
        }
    }
    // 取り込みの無いクロージャ式 (`fn(..) capture [] { .. }`): 本体は別の関数 (鍵 `closure_key`) に下りるので、その番地を渡す。
    if crate::check::nname(a) == "Closure" {
        super::coll::closure_lit(lw, a)?;
        if !lw.coll.caps.get(&crate::parser::nid(a)).map_or(true, |c| c.0.is_empty()) {
            return lw.err(line, "extern の関数ポインタ引数のクロージャは取り込みを持てない (C には環境を渡せない)");
        }
        return Ok(Some(lw.emit(want, Op::FnPtr { callee: super::coll::closure_key(lw, crate::parser::nid(a)) })));
    }
    if crate::check::nname(a) != "Path" {
        return lw.err(line, "extern の関数ポインタ引数には関数名を指定してください");
    }
    let segs = strs(&crate::check::nf(a)[0]);
    if segs.is_empty() {
        return lw.err(line, "extern の関数ポインタ引数の形式が不正");
    }
    let Some(Tgt::Fn(di)) = lw.path_res(a).map(|r| r.target) else {
        return lw.err(line, format!("extern の関数ポインタ引数 {} は関数ではない", segs.join(".")));
    };
    let fd = &lw.p.defs[di];
    if fd.kw != "fn" {
        return lw.err(line, format!("extern の関数ポインタ引数 {} は関数ではない", segs.join(".")));
    }
    if !fd.generics.is_empty() {
        return lw.err(line, format!("extern の関数ポインタ引数 {} はジェネリクスは持てない", segs.join(".")));
    }
    if fd.panics.as_deref() != Some("never") {
        return lw.err(line, format!("extern の関数ポインタ引数 {} は panics never でなければならない (C から呼ばれる)", segs.join(".")));
    }
    // 番地の型は引数の型の署名 (C のコールバックの宣言)。呼び先の uses・panics がそれに含まれることは verify が照らす。
    Ok(Some(lw.emit(want, Op::FnPtr { callee: fd.name.clone() })))
}

/// 推論済みの型を段階 1 の KIR 型にする (`extern` のシグネチャ用。スカラー・ptr)。
fn src_to_kir(lw: &Lw, t: &Src, line: usize) -> LR<Ty> {
    if let Some(x) = lw.conv_t(t) {
        return Ok(x);
    }
    match t {
        // `fn(...)` (取り込みの無い関数ポインタ) は C に番地として渡す。型は効果つきの署名 (`fn#`。表現は `ptr`)。
        Src::Closure { cap: Cap::Fn | Cap::Own, id: None, eff, .. } => Ok(lw.aggs.borrow_mut().fn_ty(eff)),
        Src::Ptr(_, inner) => match &**inner {
            // `*mut ()` (C の `void *user`) は不透明な番地。
            Src::Unit => Ok(Ty::Ptr(0)),
            Src::Prim(s) => Ty::parse(s)
                .and_then(|t| kir::Pointee::of(t))
                .map(|_| Ty::Ptr(0))
                .ok_or_else(|| format!("ポインタ型 {} は未対応", show(t))),
            Src::Named(..) | Src::Array(..) => match lw.conv_t(inner) {
                Some(Ty::Agg(_)) => Ok(Ty::Ptr(0)),
                _ => lw.err(line, format!("ポインタ型 {} は未対応", show(t))),
            },
            _ => lw.err(line, format!("ポインタ型 {} は未対応", show(t))),
        },
        Src::Named(..) => match lw.conv_t(t) {
            Some(ty @ Ty::Agg(_)) => Ok(ty),
            _ => lw.err(line, format!("型 {} は段階 1 の対象外", show(t))),
        },
        _ => lw.err(line, format!("型 {} は段階 1 の対象外", show(t))),
    }
}

/// `extern` 定義を KIR の関数宣言 (本体なし) にする。`lower_defs` から呼ばれる。
pub(super) fn extern_func(p: &Program, d: &Def, aggs: &std::cell::RefCell<agg::AggTab>) -> LR<Func> {
    let gn = HashSet::new();
    let mut params = vec![];
    for (_, t) in &d.params {
        let st = from_v(t, &gn);
        params.push(src_to_kir_extern(aggs, p, &d.file, &st)?);
    }
    let ret = if is_nil(&d.ret) {
        Ty::Unit
    } else {
        let st = from_v(&d.ret, &gn);
        src_to_kir_extern(aggs, p, &d.file, &st)?
    };
    let uses: Vec<String> = d.uses.clone();
    // C 関数は Kasane の panic を起こさないので `panics never` とする。
    let may_panic = false;
    let bparams: Vec<(VId, Ty)> = params.iter().enumerate().map(|(j, t)| (j as VId, *t)).collect();
    Ok(Func {
        fqn: d.name.clone(),
        key: d.name.clone(),
        uses,
        may_panic,
        stack: d.stack,
        ret,
        link: Some(d.link.clone()),
        origin: super::origin_of(&d.file), full_power: false,
        blocks: vec![Block { params: bparams, insts: vec![], term: Term::Unreachable }],
    })
}

/// `extern` の引数・戻り値の型変換 (スカラー・ptr・集成体へのptr)。
fn src_to_kir_extern(aggs: &std::cell::RefCell<agg::AggTab>, p: &Program, file: &str, t: &Src) -> LR<Ty> {
    if let Some(x) = conv_src(t) {
        return Ok(x);
    }
    match t {
        // `fn(...)` (取り込みの無い関数ポインタ) は C に番地として渡す。型は効果つきの署名 (`fn#`。表現は `ptr`)。
        Src::Closure { cap: Cap::Fn | Cap::Own, id: None, eff, .. } => Ok(aggs.borrow_mut().fn_ty(eff)),
        Src::Ptr(_, inner) => match &**inner {
            Src::Unit => Ok(Ty::Ptr(0)),
            Src::Prim(s) => Ty::parse(s)
                .and_then(|t| kir::Pointee::of(t))
                .map(|_| Ty::Ptr(0))
                .ok_or_else(|| format!("ポインタ型 {} は未対応", show(t))),
            Src::Named(n, _, _) => {
                match p.lookup_fqn(n) {
                    Some(Tgt::Type(_)) => {
                        let ty = aggs.borrow_mut().lower_ty(p, file, &**inner).map_err(|e| format!("{}", e))?;
                        if matches!(ty, Ty::Agg(_)) {
                            Ok(Ty::Ptr(0))
                        } else {
                            Err(format!("ポインタ型 {} は未対応", show(t)))
                        }
                    }
                    _ => Err(format!("ポインタ型 {} は未対応", show(t))),
                }
            }
            _ => Err(format!("ポインタ型 {} は未対応", show(t))),
        },
        // `layout c` の構造体の値渡し・値返し (C ABI への変換は LLVM 側)。
        Src::Named(..) => match aggs.borrow_mut().lower_ty(p, file, t) {
            Ok(ty @ Ty::Agg(_)) => Ok(ty),
            _ => Err(format!("extern の型 {} は未対応", show(t))),
        },
        _ => Err(format!("extern の型 {} は未対応", show(t))),
    }
}

fn conv_src(t: &Src) -> Option<Ty> {
    match t {
        Src::Prim(s) => Ty::parse(s).filter(|t| *t != Ty::Unit),
        Src::Unit => Some(Ty::Unit),
        Src::Ptr(_, inner) => match &**inner {
            Src::Prim(s) => Ty::parse(s).and_then(|t| kir::Pointee::of(t)).map(|_| Ty::Ptr(0)),
            _ => None,
        },
        _ => None,
    }
}
