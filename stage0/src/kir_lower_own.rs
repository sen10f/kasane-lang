//! KIR の下ろし: 所有の周りのメソッドと、構造体のフィールドの Vec / String (設計_KIR.md 13.7、kir/owned-more)。
//!
//! - フィールドの受け手 `x.f.v.m(..)`: `x` が参照かスタックスロットの構造体なら、`fieldaddr` でヘッダのアドレスを求めて `bitcast` で
//!   `ptr` にし、局所変数の Vec / String と同じメソッドを呼ぶ。`x` が値の構造体 (SSA の値) なら、フィールドの値を一時のヘッダへ写して
//!   メソッドを呼び、結果を `setfield` で `x` へ戻す (バッファの所有は動かない)。
//! - `String.push_str` / `String.push(char)` / `Vec.pop` / `Vec.clear` / `String.clear`: 要素・文字はスカラーだけ。

use std::collections::HashSet;

use super::coll::{self, Kind, Seq};
use super::{Lw, LR};
use crate::check::{items, nf, nlineno as nline, nname, st, strs};
use crate::kir::{AggKind, Aop, Cc, Mode, Op, Pay, Pointee, Term, Ty, VId};
use crate::parser::V;
use crate::types::{from_v, Ty as Src};

/// 受け手の式が「局所変数から始まるフィールドの連なり」なら、(局所変数のスロット, フィールド名の列)。
pub(super) fn chain_of(lw: &Lw, e: &V) -> Option<(usize, Vec<String>)> {
    match nname(e) {
        // 所有物を持つ要素の `v[i]` (`elem_prep` が借用のスロットを作った)
        "Index" => Some((coll::local_slot(lw, e)?, vec![])),
        "Path" => {
            let segs = strs(&nf(e)[0]);
            let s = lw.lookup(&segs[0])?;
            Some((s, segs[1..].to_vec()))
        }
        "Field" => {
            let f = nf(e);
            let (s, mut names) = chain_of(lw, &f[0])?;
            names.push(st(&f[1]));
            Some((s, names))
        }
        // `v.as_slice()` / `v.as_mut_slice()` は `v` と同じ場所 (`get` / `get_mut` の受け手)
        "MCall" if matches!(st(&nf(e)[1]).as_str(), "as_slice" | "as_mut_slice") && items(&nf(e)[2]).is_empty() => chain_of(lw, &nf(e)[0]),
        // `v.as_slice()` / `x.f.as_mut_slice()` (経路の呼び出しの形)
        "Call" if items(&nf(e)[1]).is_empty() && nname(&nf(e)[0]) == "Path" => {
            let segs = strs(&nf(&nf(e)[0])[0]);
            let n = segs.len();
            if n < 2 || !matches!(segs[n - 1].as_str(), "as_slice" | "as_mut_slice") {
                return None;
            }
            let s = lw.lookup(&segs[0])?;
            Some((s, segs[1..n - 1].to_vec()))
        }
        _ => None,
    }
}

/// 局所変数 `s` (構造体の値、またはその参照) のフィールドの連なり `names` の型表の型。利用者の構造体の定義をたどって求める。
pub(super) fn field_src(lw: &Lw, s: usize, names: &[String]) -> Option<Src> {
    let mut ai = match lw.slots[s].1 {
        Ty::Agg(i) | Ty::Ref(_, Pointee::Agg(i)) => i,
        _ => return None,
    };
    let mut src = None;
    for (k, n) in names.iter().enumerate() {
        let d = lw.aggs.borrow().defs[ai as usize].clone();
        let AggKind::Struct(fs) = &d.kind else { return None };
        let fty = fs.iter().find(|f| f.name == *n)?.ty;
        // 型引数付きの構造体は、定義の FQN と型引数を表から引き、フィールドの型の型パラメータを具体型に置き換える。
        let (defname, bind) = match lw.aggs.borrow().generic_args.get(&ai) {
            Some((name, args)) => {
                let def = lw.p.defs.iter().find(|x| x.kw == "type" && x.name == *name)?;
                let names = def.generics.iter().filter(|g| g.0 == "type").map(|g| g.1.clone());
                (name.clone(), names.zip(args.iter().cloned()).collect::<std::collections::HashMap<String, Src>>())
            }
            None => (d.name.clone(), std::collections::HashMap::new()),
        };
        let def = lw.p.defs.iter().find(|x| x.kw == "type" && x.name == defname)?;
        let v = &def.fields.iter().find(|f| f.0 == *n)?.1;
        let tn: HashSet<String> = bind.keys().cloned().collect();
        src = Some(super::mono::subst_ty(&from_v(v, &tn), &bind));
        if k + 1 < names.len() {
            // 途中のフィールドは値の集成体か、共有の参照 (`&T`) の先の集成体。共有の参照は読むだけの経路 (`v.doc.nodes.as_slice()`) で通る。
            // 可変の参照は、書き戻しの経路が無いので対象外。
            let next = match fty {
                Ty::Agg(next) => next,
                Ty::Ref(false, Pointee::Agg(next)) => next,
                _ => return None,
            };
            ai = next;
        }
    }
    src
}

/// `segs` (根の局所と、その後のフィールド) が値の構造体 (SSA の値) のフィールドの Vec / String なら、根の名前。
/// そのメソッド呼び出しは、変えたヘッダを構造体へ戻す (`commit`) ので、代入と同じく合流で受け渡す値の集合に入れる。
pub(super) fn vec_field_root(lw: &Lw, segs: &[String]) -> Option<String> {
    let s = lw.lookup(segs.first()?)?;
    if !matches!(lw.slots[s].1, Ty::Agg(_)) || lw.is_mem_val(lw.slots[s].0) || segs.len() < 2 {
        return None;
    }
    let src = field_src(lw, s, &segs[1..])?;
    coll::kind_of(lw, &src).filter(|k| matches!(k, Kind::Vec(_) | Kind::String))?;
    Some(segs[0].clone())
}

/// フィールドのヘッダの置き場。値の構造体のフィールドは一時のヘッダに写してあり、`wb` があれば呼び出しの後に戻す。
pub(super) struct Place {
    pub(super) hdr: VId,
    wb: Option<(usize, Vec<String>)>,
}

/// 局所変数 `s` のフィールド `names` (Vec / String) のヘッダのアドレス。
pub(super) fn place(lw: &mut Lw, s: usize, names: &[String], line: usize) -> LR<Place> {
    let (p, t) = lw.slots[s];
    let base = match t {
        Ty::Ref(_, Pointee::Agg(_)) => Some(lw.read_slot(s)),
        Ty::Agg(_) if lw.is_mem_val(p) => Some(p),
        _ => None,
    };
    if let Some(mut cur) = base {
        for n in names {
            cur = lw.field_addr(cur, n, line)?;
        }
        let Ty::Ref(_, Pointee::Agg(k)) = lw.vty(cur) else {
            return lw.err(line, "フィールドが Vec / String でない");
        };
        if !super::agg::is_vec_name(&lw.agg_def(k).name) {
            return lw.err(line, "フィールドが Vec / String でない");
        }
        let rt = lw.vty(cur);
        let hdr = lw.emit(Ty::Ptr(0), Op::Bitcast { src: rt, a: cur });
        return Ok(Place { hdr, wb: None });
    }
    // 値の構造体: フィールドの値を一時のヘッダへ写す (所有は構造体のまま)
    let b = lw.read_slot(s);
    let v = lw.field_path(b, names, line)?;
    if !lw.aggs.borrow().is_vec(lw.vty(v)) {
        return lw.err(line, "フィールドが Vec / String でない");
    }
    let vt = lw.vty(v);
    let hdr = coll::emit_alloca(lw, 24);
    coll::store_vec(lw, hdr, v);
    // 一時のヘッダにも元の型 (要素の型を含む) を結び付ける
    lw.coll.hdr_ty.insert(hdr, vt);
    Ok(Place { hdr, wb: Some((s, names.to_vec())) })
}

/// 呼び出しの後、一時のヘッダの 3 語を構造体のフィールドへ戻す。
fn commit(lw: &mut Lw, pl: &Place, line: usize) -> LR<()> {
    let Some((s, names)) = &pl.wb else { return Ok(()) };
    let h = pl.hdr;
    let p = lw.emit(Ty::Ptr(0), Op::MemLoad { p: h, off: 0 });
    let l = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 8 });
    let c = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 16 });
    let vt = lw.coll.hdr_ty.get(&h).copied().unwrap_or_else(|| lw.aggs.borrow_mut().vec_hdr());
    let v = lw.emit(vt, Op::Make { variant: None, fields: vec![p, l, c] });
    let mut segs = vec![String::new()];
    segs.extend(names.iter().cloned());
    lw.store_segs(*s, &segs, v, line, false)?;
    Ok(())
}

/// `x.f.m(args)` で `x.f` が Vec / String のとき。そうでなければ `None` (別の経路へ)。
pub(super) fn field_call(lw: &mut Lw, e: &V, s: usize, names: &[String], m: &str, args: &[V]) -> Option<LR<Option<VId>>> {
    if names.is_empty() {
        return None;
    }
    // Kasane で書いた `Vec` のメソッド (`alloc/vec.ksn`) の `self.buf`: `Vec` と `Buf` は同じヘッダなので、`self` のヘッダそのもの。
    if names.len() == 1 && names[0] == "buf" && coll::in_vec_base(lw) {
        if let Some(kind @ Kind::Vec(_)) = lw.coll.kinds.get(&s).cloned() {
            let h = lw.slots[s].0;
            return Some(coll::method_on(lw, e, nline(e), Some(s), kind, h, m, args));
        }
    }
    // `alloc/string.ksn` の `String` の基本メソッドの `self.buf`: `String` も `Buf<u8>` も同じヘッダなので、要素型 `u8` の `Buf` として扱う。
    if names.len() == 1 && names[0] == "buf" && coll::in_string_base(lw) && matches!(lw.coll.kinds.get(&s), Some(Kind::String)) {
        let h = lw.slots[s].0;
        return Some(coll::method_on(lw, e, nline(e), Some(s), Kind::Vec(Some(Ty::U8)), h, m, args));
    }
    let src = field_src(lw, s, names)?;
    let kind = coll::kind_of(lw, &src).filter(|k| matches!(k, Kind::Vec(_) | Kind::String))?;
    // `&Vec` などのフィールドは借用: ヘッダのアドレスではない
    if matches!(src, Src::Ref(..)) {
        return None;
    }
    Some(field_call_inner(lw, e, s, names, kind, m, args))
}

fn field_call_inner(lw: &mut Lw, e: &V, s: usize, names: &[String], kind: Kind, m: &str, args: &[V]) -> LR<Option<VId>> {
    let line = nline(e);
    let pl = place(lw, s, names, line)?;
    let r = coll::method_on(lw, e, line, None, kind, pl.hdr, m, args)?;
    // 読むだけのメソッドはヘッダを変えないので戻さない。`||` / `&&` の右辺のような条件付きの位置で `setfield` を置くと、
    // 新しい値の定義が後の使用を支配しない (合流で受け渡す名前の集合は if / ループ / match だけが見る)。
    let reads_only = matches!(m, "len" | "is_empty" | "as_str" | "as_slice" | "as_bytes" | "capacity" | "get" | "contains" | "starts_with" | "ends_with" | "chars" | "bytes" | "iter" | "clone" | "first" | "last");
    if r.is_some() && !reads_only {
        commit(lw, &pl, line)?;
    }
    Ok(r)
}

/// 所有の周りの新しいメソッド。扱わない名前は `None` (既存の経路へ)。
pub(super) fn method(lw: &mut Lw, e: &V, line: usize, kind: &Kind, h: VId, m: &str, args: &[V]) -> Option<LR<Option<VId>>> {
    match (kind, m) {
        (Kind::Vec(_), "clear") => Some(clear(lw, line, kind, h, args)),
        (Kind::Vec(_), "pop") => Some(vec_pop(lw, e, line, kind, h, args)),
        (Kind::Vec(_), "remove") => Some(vec_remove(lw, e, line, kind, h, args)),
        (Kind::Vec(_) | Kind::String, "get_mut") => Some(lw.err(line, "get_mut は match の対象のときだけ段階 1 の対象")),
        _ => None,
    }
}

fn usize_const(lw: &mut Lw, n: i128) -> VId {
    lw.emit(Ty::Usize, Op::Const(n))
}

fn add(lw: &mut Lw, ty: Ty, a: VId, b: VId) -> VId {
    lw.emit(ty, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a, b })
}

/// 容量が `len + extra` バイトに足りなければ、`max(cap * 2 + 4, len + extra)` に広げる (要素はバイト)。
pub(super) fn reserve(lw: &mut Lw, h: VId, extra: VId) {
    let len = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 8 });
    let cap = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 16 });
    let need = add(lw, Ty::Usize, len, extra);
    let over = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Gt, ty: Ty::Usize, a: need, b: cap });
    let (grow, _) = lw.new_block(&[]);
    let (cont, _) = lw.new_block(&[]);
    lw.branch(over, (grow, vec![]), (cont, vec![]));
    lw.cur = Some(grow);
    let dbl = add(lw, Ty::Usize, cap, cap);
    let four = usize_const(lw, 4);
    let c2 = add(lw, Ty::Usize, dbl, four);
    let nc = lw.emit(Ty::Usize, Op::MinMax { max: true, a: c2, b: need });
    let old = lw.emit(Ty::Ptr(0), Op::MemLoad { p: h, off: 0 });
    let np = lw.emit(Ty::Ptr(0), Op::HeapRealloc { p: old, size: nc });
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Ptr(0), p: h, off: 0, v: np });
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Usize, p: h, off: 16, v: nc });
    lw.goto(cont, vec![]);
    lw.cur = Some(cont);
}

/// `n` バイトを `src` から `dst` へ写す (重ならない)。
pub(super) fn copy_bytes(lw: &mut Lw, dst: VId, src: VId, n: VId) {
    let zero = usize_const(lw, 0);
    let (hd, hp) = lw.new_block(&[Ty::Usize]);
    let (body, _) = lw.new_block(&[]);
    let (exit, _) = lw.new_block(&[]);
    lw.goto(hd, vec![zero]);
    lw.cur = Some(hd);
    let i = hp[0];
    let c = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: i, b: n });
    lw.branch(c, (body, vec![]), (exit, vec![]));
    lw.cur = Some(body);
    let sp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: src, off: i });
    let b = lw.emit(Ty::U8, Op::MemLoad { p: sp, off: 0 });
    let dp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: dst, off: i });
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::U8, p: dp, off: 0, v: b });
    let one = usize_const(lw, 1);
    let i1 = add(lw, Ty::Usize, i, one);
    lw.goto(hd, vec![i1]);
    lw.cur = Some(exit);
}

/// `v.pop()` (要素はスカラー): 空なら `None`、そうでなければ末尾を取り除いて `Some(要素)`。
fn vec_pop(lw: &mut Lw, e: &V, line: usize, kind: &Kind, h: VId, args: &[V]) -> LR<Option<VId>> {
    if !args.is_empty() {
        return lw.err(line, "pop は引数を取らない");
    }
    let Kind::Vec(Some(elem)) = kind else {
        return lw.err(line, "pop の対象は要素型の分かる Vec だけ段階 1 の対象");
    };
    let elem = *elem;
    let (Some(sz), Some(pay)) = (coll::elem_size(lw, elem), Pay::of(elem)) else {
        return lw.err(line, format!("pop の要素の型 {} は段階 1 の対象外", elem.name()));
    };
    let opt = Ty::Opt(pay);
    if lw.ty_of(e)? != opt {
        return lw.err(line, "pop の結果の型が Option<要素> でない");
    }
    let len = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 8 });
    let zero = usize_const(lw, 0);
    let empty = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: len, b: zero });
    let (eb, _) = lw.new_block(&[]);
    let (tb, _) = lw.new_block(&[]);
    let (jb, jp) = lw.new_block(&[opt]);
    lw.branch(empty, (eb, vec![]), (tb, vec![]));
    lw.cur = Some(eb);
    let none = lw.emit(opt, Op::Const(0));
    lw.goto(jb, vec![none]);
    lw.cur = Some(tb);
    let one = usize_const(lw, 1);
    let nl = lw.emit(Ty::Usize, Op::Arith { op: Aop::Sub, mode: Mode::Wrap, a: len, b: one });
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Usize, p: h, off: 8, v: nl });
    let base = lw.emit(Ty::Ptr(0), Op::MemLoad { p: h, off: 0 });
    let off = if sz == 1 {
        nl
    } else {
        let k = usize_const(lw, sz as i128);
        lw.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: nl, b: k })
    };
    let addr = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off });
    let x = coll::load_elem(lw, addr, elem);
    let some = lw.emit(opt, Op::Some(x));
    lw.goto(jb, vec![some]);
    lw.cur = Some(jb);
    Ok(Some(jp[0]))
}

/// `v.remove(i)` (要素はスカラー): `i < len` なら要素 i を取り出して `Some(elem)`、範囲外なら `None`。
/// 後続の要素を左に詰めて `len` を 1 減らす。panic しない。
fn vec_remove(lw: &mut Lw, e: &V, line: usize, kind: &Kind, h: VId, args: &[V]) -> LR<Option<VId>> {
    if args.len() != 1 {
        return lw.err(line, "remove の引数は 1 つのはず");
    }
    let Kind::Vec(Some(elem)) = kind else {
        return lw.err(line, "remove の対象は要素型の分かる Vec だけ段階 1 の対象");
    };
    let elem = *elem;
    let (Some(sz), Some(pay)) = (coll::elem_size(lw, elem), Pay::of(elem)) else {
        return lw.err(line, format!("remove の要素の型 {} は段階 1 の対象外", elem.name()));
    };
    let opt = Ty::Opt(pay);
    let rt = lw.ty_of(e)?;
    if rt != opt {
        return lw.err(line, "remove の結果の型が Option<要素> でない");
    }
    let Some(i) = lw.expr(&args[0])? else { return Ok(None) };
    if lw.vty(i) != Ty::Usize {
        return lw.err(line, "remove の添字が usize ではない");
    }
    let len = coll::load_len(lw, h);
    let inside = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: i, b: len });
    let (tb, _) = lw.new_block(&[]);
    let (eb, _) = lw.new_block(&[]);
    let (jb, jp) = lw.new_block(&[opt]);
    lw.branch(inside, (tb, vec![]), (eb, vec![]));
    // 成功: 要素 i を読み、左に詰めて len を減らす
    lw.cur = Some(tb);
    let base = lw.emit(Ty::Ptr(0), Op::MemLoad { p: h, off: 0 });
    let szc = usize_const(lw, sz as i128);
    let off = if sz == 1 { i } else {
        lw.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: i, b: szc })
    };
    let addr = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off });
    let x = coll::load_elem(lw, addr, elem);
    let some = lw.emit(opt, Op::Some(x));
    // 新しい長さ = len - 1
    let one = usize_const(lw, 1);
    let last = lw.emit(Ty::Usize, Op::Arith { op: Aop::Sub, mode: Mode::Wrap, a: len, b: one }); // len-1
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Usize, p: h, off: 8, v: last });
    // 詰め直しループ: buf[j] = buf[j+1] (j = i .. len-2)
    let (lh, lj) = lw.new_block(&[Ty::Usize]);
    let (ls, _) = lw.new_block(&[]);
    let (lexit, _) = lw.new_block(&[]);
    lw.goto(lh, vec![i]);
    lw.cur = Some(lh);
    let j = lj[0];
    let cont = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: j, b: last });
    lw.branch(cont, (ls, vec![]), (lexit, vec![]));
    lw.cur = Some(ls);
    let off_j = if sz == 1 { j } else {
        lw.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: j, b: szc })
    };
    let off_j1 = lw.emit(Ty::Usize, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a: off_j, b: szc });
    let addr_j = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off: off_j });
    let addr_j1 = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off: off_j1 });
    let v = coll::load_elem(lw, addr_j1, elem);
    coll::store_elem(lw, addr_j, elem, v);
    let j1 = lw.emit(Ty::Usize, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a: j, b: one });
    lw.goto(lh, vec![j1]);
    lw.cur = Some(lexit);
    lw.goto(jb, vec![some]);
    // 範囲外: None
    lw.cur = Some(eb);
    let none = lw.emit(opt, Op::Const(0));
    lw.goto(jb, vec![none]);
    lw.cur = Some(jb);
    Ok(Some(jp[0]))
}

/// `v.clear()` / `s.clear()` (要素はスカラー): `len` を 0 にする (容量は残す)。
fn clear(lw: &mut Lw, line: usize, kind: &Kind, h: VId, args: &[V]) -> LR<Option<VId>> {
    if !args.is_empty() {
        return lw.err(line, "clear は引数を取らない");
    }
    match kind {
        Kind::Vec(Some(t)) if coll::size_of(*t).is_some() => {}
        // 要素が所有物: 各要素を解放してから長さを 0 にする
        Kind::Vec(Some(Ty::Agg(ea))) => {
            // 局所のヘッダは `hdr_ty` に型がある。借用の引数のヘッダ (`&mut Vec`) は要素の型から求める。
            let vt = match lw.coll.hdr_ty.get(&h).copied() {
                Some(t) => Some(t),
                None => Some(lw.aggs.borrow_mut().vec_of(Some(Ty::Agg(*ea)))),
            };
            let elem = vt.and_then(|t| lw.aggs.borrow().vec_elem(t));
            let (Some(vt), Some(elem)) = (vt, elem) else {
                return lw.err(line, "clear の要素の型は段階 1 の対象外 (スカラーと所有物だけ)");
            };
            let p = lw.emit(Ty::Ptr(0), Op::MemLoad { p: h, off: 0 });
            let l = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 8 });
            let c = lw.emit(Ty::Usize, Op::MemLoad { p: h, off: 16 });
            let v = lw.emit(vt, Op::Make { variant: None, fields: vec![p, l, c] });
            coll::drop_elems(lw, v, p, elem);
        }
        Kind::Vec(_) => return lw.err(line, "clear の要素の型は段階 1 の対象外 (スカラーと所有物だけ)"),
        _ => {}
    }
    let zero = usize_const(lw, 0);
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Usize, p: h, off: 8, v: zero });
    Ok(Some(lw.unit()))
}

/// `match v.get_mut(i) { Some(x) => ..., None => ... }` (`v` は局所変数かフィールドの、スカラー要素の Vec / スライス)。
/// `Option<&mut T>` の値は作らず、境界の内なら要素のアドレスを `&mut T` の変数 `x` に束縛して腕を下ろす。扱わない形は `None`。
pub(super) fn match_get_mut(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    let scrut = &f[0];
    // 受け手が `HashMap` / `BtreeMap` (Kasane 版の集成体) なら、`match` の特別扱いは使わず、メソッドの呼び出しとして下ろす。
    // `m.get_mut(k)` の形 (`Call` の経路 `m.get_mut`) も同じ: 局所 `m` が `HashMap` (Kasane 版) なら特別扱いにしない。
    if nname(scrut) == "Call" {
        let g = nf(scrut);
        if nname(&g[0]) == "Path" {
            let segs = strs(&nf(&g[0])[0]);
            if segs.len() == 2 {
                if let Some(s) = lw.lookup(&segs[0]) {
                    if let Ty::Agg(i) | Ty::Ref(_, Pointee::Agg(i)) = lw.slots[s].1 {
                        if lw.aggs.borrow().defs[i as usize].name.starts_with("alloc.collections.") {
                            return None;
                        }
                    }
                }
            }
        }
    }
    if nname(scrut) == "MCall" {
        let g = nf(scrut);
        // 局所の型 (集成体の名前) からも決める: 型引数の推論が取れない `let` でも、`HashMap` の局所は `get_mut` の特別扱いにしない。
        if let Some((s, names)) = chain_of(lw, &g[0]) {
            if names.is_empty() {
                let t = lw.slots[s].1;
                let ai = match t {
                    Ty::Agg(i) | Ty::Ref(_, Pointee::Agg(i)) => Some(i),
                    _ => None,
                };
                if let Some(i) = ai {
                    let n = lw.aggs.borrow().defs[i as usize].name.clone();
                    if n.starts_with("alloc.collections.") {
                        return None;
                    }
                }
            }
        }
        if let Ok(t) = lw.src_ty(&g[0]) {
            let base = match &t {
                Src::Ref(_, i, _) => (**i).clone(),
                t => t.clone(),
            };
            if matches!(&base, Src::Named(n, _, _) if n == "alloc.collections.HashMap" || n == "alloc.collections.BtreeMap") {
                return None;
            }
        }
    }
    // 受け手と添字の式
    let (recv, idx): ((usize, Vec<String>), &V) = match nname(scrut) {
        "MCall" => {
            let g = nf(scrut);
            let a = items(&g[2]);
            if !matches!(st(&g[1]).as_str(), "get_mut" | "get") || a.len() != 1 {
                return None;
            }
            let (s, names) = chain_of(lw, &g[0])?;
            // 受け手が Vec / スライスでない (`self.state.get_mut(..)` のような独自のメソッド) なら特別扱いしない。
            let k = if names.is_empty() {
                lw.coll.kinds.get(&s).cloned()
            } else {
                field_src(lw, s, &names).and_then(|src| coll::kind_of(lw, &src))
            };
            if !matches!(k, Some(Kind::Vec(_)) | Some(Kind::Slice(_))) {
                return None;
            }
            ((s, names), &a[0])
        }
        "Call" => {
            let g = nf(scrut);
            if nname(&g[0]) != "Path" {
                return None;
            }
            let segs = strs(&nf(&g[0])[0]);
            let a = items(&g[1]);
            if segs.len() < 2 || !matches!(segs[segs.len() - 1].as_str(), "get_mut" | "get") || a.len() != 1 {
                return None;
            }
            ((lw.lookup(&segs[0])?, segs[1..segs.len() - 1].to_vec()), &a[0])
        }
        _ => return None,
    };
    // 受け手が要素型の分かる Vec・スライス・Buf のときだけここで下ろす。ユーザー定義の `get` / `get_mut`
    // (受け手が自分の型のメソッド) は対象外で、呼び出しの一般形に戻す。
    if recv_elem(lw, &recv).is_none() {
        return None;
    }
    // `get` は、要素が所有物のときだけここで下ろす (要素の借用を束縛する)。スカラーなどは従来の値の `Option` のまま。
    let is_get = match nname(scrut) {
        "MCall" => st(&nf(scrut)[1]) == "get",
        _ => strs(&nf(&nf(scrut)[0])[0]).last().is_some_and(|x| x == "get"),
    };
    if is_get && !recv_elem(lw, &recv).is_some_and(|t| coll::owns(lw, t)) {
        return None;
    }
    // 腕は `Some(名前 | _)` と `None | _` の 2 つだけ
    let arms: Vec<(&V, &V)> = items(&f[1]).iter().filter_map(|a| match a {
        V::L(xs) if xs.len() == 2 => Some((&xs[0], &xs[1])),
        _ => None,
    }).collect();
    if arms.len() != 2 || arms.len() != items(&f[1]).len() {
        return None;
    }
    let is_some = |p: &V| nname(p) == "PVariant" && strs(&nf(p)[0]) == ["Some"] && items(&nf(p)[1]).len() == 1;
    let is_none = |p: &V| (nname(p) == "PPath" && strs(&nf(p)[0]) == ["None"]) || nname(p) == "PWild";
    let (some_i, none_i) = if is_some(arms[0].0) && is_none(arms[1].0) {
        (0, 1)
    } else if is_some(arms[1].0) && is_none(arms[0].0) {
        (1, 0)
    } else {
        return None;
    };
    let bind = {
        let sub = &items(&nf(arms[some_i].0)[1])[0];
        match nname(sub) {
            "PBind" => GetBind::Name(st(&nf(sub)[0])),
            "PWild" => GetBind::None,
            // `Some(t.Item { name: _, v: x })`: 構造体の要素を借用のまま分解する (`get` で要素が所有物のときだけ)
            "PStruct" if is_get => GetBind::Struct(sub),
            _ => return None,
        }
    };
    Some(get_mut_match(lw, e, recv, idx, &arms, some_i, none_i, bind))
}

/// `Some(..)` の中の束縛 (`get` / `get_mut` の腕)。
enum GetBind<'a> {
    None,
    Name(String),
    Struct(&'a V),
}

/// 構造体の要素への共有参照 `r` を構造体のパターン `pat` で分解する。スカラーのフィールドは値を読んで束縛し、所有物のフィールドは借用で束縛する
/// (解放しない)。`src` は構造体の型表の型 (`&T` の `T`)。`_` と入れ子の構造体のパターンだけ。
pub(super) fn bind_struct_pat(lw: &mut Lw, line: usize, pat: &V, r: VId, src: Option<&Src>) -> LR<()> {
    let Ty::Ref(_, Pointee::Agg(ai)) = lw.vty(r) else { return lw.err(line, "構造体のパターンの対象が集成体への参照でない") };
    let sname = lw.agg_def(ai).name.clone();
    let _ = src;
    let gn = HashSet::new();
    let def = lw.p.defs.iter().find(|x| x.kw == "type" && x.name == sname).cloned();
    for it in items(&nf(pat)[1]) {
        let V::L(xs) = it else { return lw.err(line, "構造体のパターンの形が不正") };
        let fname = st(&xs[0]);
        let sub = &xs[1];
        if nname(sub) == "PWild" {
            continue;
        }
        let AggKind::Struct(fs) = lw.agg_def(ai).kind.clone() else { return lw.err(line, "構造体のパターンの対象が構造体でない") };
        let Some(fd) = fs.iter().find(|x| x.name == fname) else { return lw.err(line, format!("フィールド {} がない", fname)) };
        let fa = lw.field_addr(r, &fname, line)?;
        let fsrc = def.as_ref().and_then(|d| d.fields.iter().find(|f| f.0 == fname)).map(|f| from_v(&f.1, &gn));
        match nname(sub) {
            "PBind" if !matches!(nf(sub).get(1), Some(V::B(true))) => {
                let name = st(&nf(sub)[0]);
                if matches!(fd.ty, Ty::Opt(_)) {
                    // `Option` の欄は、欄のアドレスを `&Option<T>` として束縛する (`match o { Some(b) => .. }` が読む)。
                    let rt = lw.vty(fa);
                    lw.bind(&name, fa, rt);
                } else if coll::owns(lw, fd.ty) {
                    let p = lw.emit(Ty::Ptr(0), Op::Bitcast { src: lw.vty(fa), a: fa });
                    bind_elem_ref(lw, line, &name, p, fd.ty, fsrc.as_ref(), false)?;
                } else if matches!(lw.vty(fa), Ty::Ref(true, _)) {
                    // `&mut` 越しのスカラーの欄は番地で持つ (`*px = ..` が元の構造体に書く)。
                    let rt = lw.vty(fa);
                    lw.bind(&name, fa, rt);
                } else {
                    let v = lw.emit(fd.ty, Op::Load(fa));
                    lw.bind(&name, v, fd.ty);
                }
            }
            "PStruct" => bind_struct_pat(lw, line, sub, fa, fsrc.as_ref())?,
            _ => return lw.err(line, "get の腕の構造体パターンは、名前・_・入れ子の構造体のパターンだけ段階 1 の対象"),
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn get_mut_match(lw: &mut Lw, e: &V, recv: (usize, Vec<String>), idx: &V, arms: &[(&V, &V)], some_i: usize, none_i: usize, bind: GetBind) -> LR<Option<VId>> {
    let line = nline(e);
    let (s, names) = recv;
    // 受け手の置き場と要素の型
    let (seq, elem) = if names.is_empty() {
        // `lw.coll` と `lw.slots` から必要な値を先にコピーし、その後の `lw.emit` との借用競合を避ける。
        let kind = lw.coll.kinds.get(&s).cloned();
        let slot_ptr = lw.slots[s].0;
        match kind {
            Some(Kind::Vec(Some(t))) => (Seq::Hdr(slot_ptr), t),
            // スロットが fat への参照なら、ロードして fat 値を得る。
            Some(Kind::Slice(Some(t))) => {
                let fat_val = match lw.vty(slot_ptr) {
                    Ty::Ref(_, Pointee::Agg(agg_ai)) => {
                        lw.emit(Ty::Agg(agg_ai), Op::Load(slot_ptr))
                    }
                    _ => slot_ptr,
                };
                (Seq::Fat(fat_val), t)
            }
            _ => return lw.err(line, "get_mut の対象は要素型の分かる Vec・スライスだけ段階 1 の対象"),
        }
    } else {
        let Some(src) = field_src(lw, s, &names) else { return lw.err(line, "get_mut の対象のフィールドの型が分からない") };
        match (coll::kind_of(lw, &src), &src) {
            (Some(Kind::Vec(Some(t))), _) => {
                let pl = place(lw, s, &names, line)?;
                (Seq::Hdr(pl.hdr), t)
            }
            // 構造体の固定長配列のフィールド `[T; N]`: フィールドの番地と長さ N (配列は構造体の中に並ぶ)。
            (Some(Kind::Slice(Some(t))), crate::types::Ty::Array(_, Some(n))) if u32::try_from(*n).is_ok() => {
                let (p, ty) = lw.slots[s];
                let base = match ty {
                    Ty::Ref(_, Pointee::Agg(_)) => Some(lw.read_slot(s)),
                    Ty::Agg(_) if lw.is_mem_val(p) => Some(p),
                    _ => None,
                };
                let Some(mut cur) = base else {
                    return lw.err(line, "get_mut の対象の配列のフィールドは、参照かメモリ上の構造体だけ段階 1 の対象");
                };
                for n in &names {
                    cur = lw.field_addr(cur, n, line)?;
                }
                let rt = lw.vty(cur);
                let ptr = lw.emit(Ty::Ptr(0), Op::Bitcast { src: rt, a: cur });
                (Seq::Ptr(ptr, *n as u32), t)
            }
            _ => return lw.err(line, "get_mut の対象は要素型の分かる Vec・配列のフィールドだけ段階 1 の対象"),
        }
    };
    let is_get = match nname(&nf(e)[0]) {
        "MCall" => st(&nf(&nf(e)[0])[1]) == "get",
        _ => strs(&nf(&nf(&nf(e)[0])[0])[0]).last().is_some_and(|x| x == "get"),
    };
    if is_get && !coll::owns(lw, elem) {
        return lw.err(line, "get は要素が所有物のときだけここで扱う");
    }
    let (Some(sz), Some(p)) = (coll::elem_size(lw, elem), Pointee::of(elem)) else {
        return lw.err(line, format!("get_mut の要素の型 {} は段階 1 の対象外", elem.name()));
    };
    let res: Option<Ty> = match lw.src_ty(e)? {
        Src::Never => None,
        // `&Vec` / `&String` の値はヘッダのアドレス (`ptr`) で持つので `value_ty` を先に見る。
        t => Some(super::coll::value_ty(lw, &t).or_else(|| lw.conv_t(&t)).ok_or_else(|| format!("行 {}: match の型 {:?} は段階 1 の対象外", line, t))?),
    };
    let carry = matches!(res, Some(t) if t != Ty::Unit);
    let bodies: Vec<&V> = arms.iter().map(|(_, b)| *b).collect();
    let slots = lw.assigned(&bodies);
    let slot_tys: Vec<Ty> = slots.iter().map(|x| lw.slots[*x].1).collect();
    let mut params: Vec<Ty> = if carry { res.into_iter().collect() } else { vec![] };
    params.extend(slot_tys.iter().copied());
    let Some(i) = lw.expr(idx)? else { return Ok(None) };
    if lw.vty(i) != Ty::Usize {
        return lw.err(line, "get_mut の添字が usize ではない");
    }
    let (len, base) = seq.len_and_base(lw, None);
    let inside = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: i, b: len });
    let (some_b, _) = lw.new_block(&[]);
    let (none_b, _) = lw.new_block(&[]);
    let (jb, jp) = lw.new_block(&params);
    lw.branch(inside, (some_b, vec![]), (none_b, vec![]));
    let saved = lw.slots.clone();
    for (blk, ai) in [(some_b, some_i), (none_b, none_i)] {
        lw.cur = Some(blk);
        lw.slots = saved.clone();
        lw.scopes.push(vec![]);
        if ai == some_i {
            let off = if sz == 1 {
                i
            } else {
                let k = usize_const(lw, sz as i128);
                lw.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: i, b: k })
            };
            let addr = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off });
            if let GetBind::Struct(pat) = &bind {
                let src = match lw.src_ty(&nf(e)[0]) {
                    Ok(Src::Named(n, a, _)) if n == "Option" => a.into_iter().next(),
                    _ => None,
                };
                let Ty::Agg(ai) = elem else { return lw.err(line, "構造体のパターンの対象が集成体でない") };
                let r = lw.emit(Ty::Ref(false, Pointee::Agg(ai)), Op::Bitcast { src: Ty::Ptr(0), a: addr });
                bind_struct_pat(lw, line, pat, r, src.as_ref())?;
            }
            if let GetBind::Name(name) = &bind {
                let src = match lw.src_ty(&nf(e)[0]) {
                    Ok(Src::Named(n, a, _)) if n == "Option" => a.into_iter().next(),
                    _ => None,
                };
                if is_get {
                    bind_elem_ref(lw, line, name, addr, elem, src.as_ref(), false)?;
                } else if let Ty::Agg(ai) = elem {
                    if super::agg::is_vec_name(&lw.agg_def(ai).name) {
                        // `get_mut` で束縛した `&mut Vec<T>` もヘッダのアドレス (`ptr`) で持ち、種類を結び付ける。
                        let kind = coll::elem_kind(lw, src.as_ref(), elem);
                        lw.bind(name, addr, Ty::Ptr(0));
                        let s = lw.lookup(name).expect("束縛した名前");
                        lw.coll.kinds.insert(s, kind.unwrap_or(Kind::Vec(None)));
                        lw.coll.borrowed.insert(s);
                    } else {
                        let rt = Ty::Ref(true, p);
                        let r = lw.emit(rt, Op::Bitcast { src: Ty::Ptr(0), a: addr });
                        lw.bind(name, r, rt);
                    }
                } else {
                    let rt = Ty::Ref(true, p);
                    let r = lw.emit(rt, Op::Bitcast { src: Ty::Ptr(0), a: addr });
                    lw.bind(name, r, rt);
                }
            }
        }
        if let Some(v) = lw.expr(arms[ai].1)? {
            if let Some(t) = res {
                if carry && lw.vty(v) != t {
                    return lw.err(line, "match の腕の型が結果の型と違う");
                }
            }
            coll::block_end(lw);
            let mut args: Vec<VId> = if carry { vec![v] } else { vec![] };
            args.extend(lw.vals_of(&slots));
            lw.goto(jb, args);
        } else {
            coll::block_end(lw);
        }
        lw.pop_scope();
    }
    lw.slots = saved;
    if lw.blocks[jb].preds == 0 {
        return Ok(None);
    }
    lw.cur = Some(jb);
    let off = carry as usize;
    for (k, x) in slots.iter().enumerate() {
        lw.rebind_slot(*x, jp[off + k], slot_tys[k]);
    }
    let _ = Term::Unreachable;
    Ok(Some(if carry { jp[0] } else { lw.unit() }))
}

/// `match` の受け手 `recv` (局所変数かフィールドの Vec / スライス) の要素の型。分からなければ `None`。
fn recv_elem(lw: &Lw, recv: &(usize, Vec<String>)) -> Option<Ty> {
    let (s, names) = recv;
    let k = if names.is_empty() {
        lw.coll.kinds.get(s).cloned()
    } else {
        coll::kind_of(lw, &field_src(lw, *s, names)?)
    };
    match k {
        Some(Kind::Vec(Some(t))) | Some(Kind::Slice(Some(t))) => Some(t),
        _ => None,
    }
}

/// 要素の番地 `addr` (型 `elem`、所有物を持つ) の借用を、名前 `name` に束縛する。借用なので所有に入れない (解放しない)。
/// Vec / String の要素はヘッダのアドレス (`ptr`) で、種類 (`src` は `&T` の `T`) を結び付ける。構造体などは共有参照 `&T`。
pub(super) fn bind_elem_ref(lw: &mut Lw, line: usize, name: &str, addr: VId, elem: Ty, src: Option<&Src>, m: bool) -> LR<()> {
    let Ty::Agg(ai) = elem else {
        return lw.err(line, "要素の借用は集成体だけ段階 1 の対象");
    };
    // `&[T; N]` の束縛 (`match opt { Some(row) => .. }` の `row: &[u8; 3]` など): 生ポインタで持ち、
    // 種類 `Slice` と長さ N を記録する (`row.get(j)` が `Seq::Ptr` で下ろせるように)。
    // 長さは型表の `Src::Array` には載らないことがあるので、集成体の定義から取る。
    if let AggKind::Array(et, n) = lw.agg_def(ai).kind {
        lw.bind(name, addr, Ty::Ptr(0));
        let s = lw.lookup(name).expect("束縛した名前");
        lw.coll.kinds.insert(s, Kind::Slice(Some(et)));
        lw.coll.arr_len.insert(s, n);
        lw.coll.borrowed.insert(s);
        return Ok(());
    }
    if super::agg::is_vec_name(&lw.agg_def(ai).name) {
        let kind = coll::elem_kind(lw, src, elem);
        let Some(kind) = kind else {
            return lw.err(line, "要素の借用の種類 (Vec / String) が分からない");
        };
        lw.bind(name, addr, Ty::Ptr(0));
        let s = lw.lookup(name).expect("束縛した名前");
        lw.coll.kinds.insert(s, kind);
        lw.coll.borrowed.insert(s);
    } else {
        let rt = Ty::Ref(m, Pointee::Agg(ai));
        let r = lw.emit(rt, Op::Bitcast { src: Ty::Ptr(0), a: addr });
        lw.bind(name, r, rt);
    }
    Ok(())
}
