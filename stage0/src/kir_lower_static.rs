//! `static` の場所 (意味の基準 V2: static はプログラムに 1 つの場所を持つ)。
//!
//! `kir_lower.rs` の子モジュール。Atomic・Mutex・RwLock そのものの static (`kir_lower_sync.rs`) 以外の static は、
//! 大域領域 `global.bytes ksn.static.<名前>` に置く。`+0` が初期化の旗 (0 まだ・1 初期化中・2 済み)、`+16` が値。
//! 配列は値 (`fat` = {ptr, len}) を `+16` に、要素を `+32` から置き、`fat` の ptr は `+32` を指す。
//!
//! 初期化は関数 `ksn.static.<名前>` (戻り値は値の番地 `ptr`) が最初に呼ばれたとき 1 度だけ行う。旗が 2 なら大域のロックを取らずに
//! 番地を返す。0 なら大域のロックの下で 1 にしてからロックを外して初期化式を評価し (初期化式が別の static を使っても
//! ロックを二重に取らない)、値を書いてから旗を 2 にする。1 (別のスレッドが初期化中) なら `ksn.thr.wait` で待つ。
//! VM とネイティブは同じ KIR を使う。const は値の置き換えなので、今のまま使うたびに評価する (`const_val`)。

use super::thread_lower::{rt_call, LOCK, UNLOCK, WAIT};
use super::{coll, Lw, LR};
use crate::check::{nf, nname, st};
use crate::const_eval::CVal;
use crate::kir::{self, Cc, Op, Pointee, Term, Ty, VId};
use crate::parser::V;
use crate::program::Target as Tgt;
use crate::types::{from_v, Ty as Src};
use std::collections::HashSet;

/// 値の置き場所 (旗の後ろ)。
const VAL: u32 = 16;
/// 配列の要素の置き場所 (`fat` の後ろ)。
const ELEMS: u32 = 32;
/// 配列の static の要素を写す命令は要素ごとに並べる。
/// shortcut: 要素の数に上限を置く (大きな配列の static が要るようになったら繰り返しの命令で写す)。
const MAX_ELEMS: u128 = 256;

/// `p + off` の番地 (集成体は参照にして `load` / `store` で読み書きする。VM の `mem.load` / `mem.store` はスカラーと Option だけ)。
fn agg_ref(lw: &mut Lw, p: VId, off: u32, ai: u32) -> VId {
    let q = if off == 0 {
        p
    } else {
        let o = lw.emit(Ty::Usize, Op::Const(off as i128));
        lw.emit(Ty::Ptr(0), Op::PtrAdd { p, off: o })
    };
    lw.emit(Ty::Ref(true, Pointee::Agg(ai)), Op::Bitcast { src: Ty::Ptr(0), a: q })
}

fn load_at(lw: &mut Lw, p: VId, off: u32, ty: Ty) -> VId {
    match ty {
        Ty::Agg(ai) => {
            let r = agg_ref(lw, p, off, ai);
            lw.emit(ty, Op::Load(r))
        }
        _ => lw.emit(ty, Op::MemLoad { p, off }),
    }
}

fn store_at(lw: &mut Lw, p: VId, off: u32, v: VId) {
    match lw.vty(v) {
        Ty::Agg(ai) => {
            let r = agg_ref(lw, p, off, ai);
            lw.emit(Ty::Unit, Op::Store { ptr: r, val: v });
        }
        ty => {
            lw.emit(Ty::Unit, Op::MemStore { ty, p, off, v });
        }
    }
}

/// static の値の型 (宣言の型から)。
fn decl_ty(lw: &Lw, di: usize) -> Option<Ty> {
    // 配列の値は `fat` (式の型と同じ。宣言の型からは集成体の配列になる)。
    if is_array(lw, di) {
        return Some(match array_shape(lw, di) {
            Some((el, _)) => lw.fat_of_elem(el),
            None => lw.fat_ty(),
        });
    }
    let src = from_v(&lw.p.defs[di].ret, &HashSet::new());
    coll::value_ty(lw, &src).or_else(|| lw.conv_t(&src))
}

/// 配列でない static の、場所に置く値の型 (`+16`)。配列・参照・結果型は型づけの対象外 (`None`)。
fn value_area_ty(lw: &Lw, di: usize) -> Option<Ty> {
    if is_array(lw, di) {
        return None;
    }
    let t = decl_ty(lw, di)?;
    let vt = ref_scalar(t).unwrap_or(t);
    (!matches!(vt, Ty::Unit | Ty::Ref(..) | Ty::Res(..))).then_some(vt)
}

/// `ksn.static.<名前>` の戻り値の型: 値の型 1 つの区域の番地 (呼ぶ側はそのまま読み書きできる)。型づけの対象外なら型なしの `ptr`。
pub(super) fn ret_ty(lw: &Lw, di: usize) -> Ty {
    if is_array(lw, di) {
        return array_rec_ty(lw, di).unwrap_or(Ty::Ptr(0));
    }
    match value_area_ty(lw, di) {
        Some(vt) => Ty::Ptr(lw.aggs.borrow_mut().area(kir::Area::One(vt))),
        None => Ty::Ptr(0),
    }
}

/// 配列の static の場所の型 (旗の u8・値の `fat`・`+32` から並べる要素の配列を欄にした `Rec` の番地)。要素の領域の先頭は同じ要素 n 個の固定長の列。
/// 配列の static の `ksn.static.<名前>` は、この場所の先頭 (旗の番地) を返す。
fn array_rec_ty(lw: &Lw, di: usize) -> Option<Ty> {
    let (el, n) = array_shape(lw, di)?;
    let at = lw.conv_t(&from_v(&lw.p.defs[di].ret, &HashSet::new())).filter(|t| matches!(t, Ty::Agg(_)))?;
    let fat = decl_ty(lw, di)?;
    let size = (ELEMS + n * kir::size_of(&lw.aggs.borrow().defs, el)).div_ceil(16) * 16;
    let mut tab = lw.aggs.borrow_mut();
    tab.area(kir::Area::One(fat));
    tab.area(kir::Area::One(el));
    tab.area(kir::Area::Fixed { elem: el, n });
    Some(Ty::Ptr(tab.area(kir::Area::Rec { size, fields: vec![(0, Ty::U8), (VAL, fat), (ELEMS, at)] })))
}

/// 配列の値 `fat` の先頭から n 個の要素 (幅 esz) を、`dst` (n 個の固定長の列) の先頭へ写す。読む側は要素ごとに `index.check k, 長さ` と `ptr.add (k * 幅)` で範囲を言う
/// (長さは `fat` が `make(p, l)` ならその `l`、でなければ `fat` の欄の読み)。
fn copy_elems(lw: &mut Lw, fat: VId, n: u32, esz: u32, el: Ty, dst: VId) {
    let made_len = lw.blocks.iter().flat_map(|b| b.insts.iter()).find_map(|i| match &i.op {
        Op::Make { variant: None, fields } if i.dst == fat && fields.len() == 2 => Some(fields[1]),
        _ => None,
    });
    let len = made_len.unwrap_or_else(|| lw.emit(Ty::Usize, Op::Field { a: fat, off: 8 }));
    let src = lw.emit(Ty::Ptr(0), Op::Field { a: fat, off: 0 });
    for k in 0..n {
        let i = lw.emit(Ty::Usize, Op::Const(k as i128));
        lw.emit(Ty::Unit, Op::IndexCheck { i, len });
        let off = if esz == 1 {
            i
        } else {
            let w = lw.emit(Ty::Usize, Op::Const(esz as i128));
            lw.emit(Ty::Usize, Op::Arith { op: kir::Aop::Mul, mode: kir::Mode::Wrap, a: i, b: w })
        };
        let sp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: src, off });
        let x = load_at(lw, sp, 0, el);
        store_at(lw, dst, k * esz, x);
    }
}

/// スカラーへの参照の static (`static X: &u32 = &10u32`)。場所には指す先の値を置き、読みは場所の番地を参照にする (参照は大域の領域に置けない)。
fn ref_scalar(t: Ty) -> Option<Ty> {
    match t {
        Ty::Ref(_, p) if p.ty().is_int() || p.ty().is_float() || p.ty() == Ty::Bool => Some(p.ty()),
        _ => None,
    }
}

/// 下ろしている `ksn.static.<名前>` の static の番号 (`static_ptr` は `p.defs` の要素で `Lw` を作る)。
pub(super) fn def_index(lw: &Lw) -> usize {
    lw.p.defs.iter().position(|x| std::ptr::eq(x, lw.def)).expect("static の定義は p.defs にある")
}

/// 宣言の型が配列か (値の `fat` は `&str` と同じ型なので、型ではなく宣言で見分ける)。
fn is_array(lw: &Lw, di: usize) -> bool {
    matches!(from_v(&lw.p.defs[di].ret, &HashSet::new()), Src::Array(..))
}

/// 型の中 (参照の先・タプルの要素) に配列があるか (`top` は宣言の型そのもの。配列そのものの static は扱える)。
fn array_inside(t: &Src, top: bool) -> bool {
    match t {
        Src::Array(..) => !top,
        Src::Ref(_, i, _) => array_inside(i, false),
        Src::Tuple(xs) => xs.iter().any(|x| array_inside(x, false)),
        _ => false,
    }
}

/// 配列の static なら (要素の型, 要素の数)。
fn array_shape(lw: &Lw, di: usize) -> Option<(Ty, u32)> {
    match from_v(&lw.p.defs[di].ret, &HashSet::new()) {
        Src::Array(el, Some(n)) => Some((lw.conv_t(&el)?, u32::try_from(n).ok()?)),
        _ => None,
    }
}

/// この static を大域の場所に置くか (Atomic・Mutex・RwLock そのものの static は `kir_lower_sync.rs` の領域)。
pub(super) fn is_place_static(lw: &Lw, di: usize) -> bool {
    let d = &lw.p.defs[di];
    if d.kw != "static" {
        return false;
    }
    !matches!(from_v(&d.ret, &HashSet::new()), Src::Named(n, _, _) if n.starts_with("core.sync.Atomic") || n == "std.sync.Mutex" || n == "std.sync.RwLock")
}

/// `ksn.static.<名前>` を (まだなら) 下ろし、呼んで値の番地 (`ptr`) を得る。
pub(super) fn static_ptr(lw: &mut Lw, di: usize, line: usize) -> LR<VId> {
    let prog = lw.p;
    let c = &prog.defs[di];
    let key = format!("{}{}", kir::STATIC_FN, c.name);
    if !lw.coll.extra.iter().any(|(f, _)| f.key == key) {
        lw.tys.ensure(lw.p, c);
        let mut sub = Lw::new(lw.p, lw.tys, lw.aggs, c);
        sub.inst_key = Some(key.clone());
        let fs = sub.lower().map_err(|m| format!("行 {}: static {} の初期化を下ろせない ({})", line, c.name, m))?;
        lw.coll.extra.extend(fs);
    }
    lw.callees.insert(key.clone());
    let ret = ret_ty(lw, di);
    Ok(lw.emit(ret, Op::Call { callee: key, args: vec![] }))
}

/// `ksn.static.<名前>` の本体の前半: 旗を見て、初期化する枝 (`cur`) と、済んだ後の合流 `done` を作る。(大域領域, done)。
pub(super) fn begin(lw: &mut Lw) -> LR<(VId, usize)> {
    let d = lw.def;
    let di = def_index(lw);
    if array_inside(&from_v(&d.ret, &HashSet::new()), true) {
        return Err(format!("static {} の型は段階 1 の対象外 (配列への参照・配列を要素に持つタプルの static)", d.name));
    }
    let Some(ty) = decl_ty(lw, di) else {
        return Err(format!("static {} の型は段階 1 の対象外", d.name));
    };
    let size = match ty {
        _ if is_array(lw, di) => {
            let Some((el, n)) = array_shape(lw, di) else { return Err(format!("static {} の配列の形が決まらない", d.name)) };
            // 配列の値の要素の配列は `fat` で並ぶ (`arr_elem_ty`) ので、集成体で置く場所と形が合わない。`&str` の要素は大域の文字列を指すので写してよい。
            if matches!(from_v(&d.ret, &HashSet::new()), Src::Array(e, _) if matches!(*e, Src::Array(..))) {
                return Err(format!("static {} の配列は段階 1 の対象外 (要素が配列)", d.name));
            }
            if n as u128 > MAX_ELEMS || coll::owns(lw, el) {
                return Err(format!("static {} の配列は段階 1 の対象外 (要素が所有物か、要素が {} 個より多い)", d.name, MAX_ELEMS));
            }
            ELEMS + n * kir::size_of(&lw.aggs.borrow().defs, el)
        }
        _ if ref_scalar(ty).is_some() => VAL + kir::size_of(&lw.aggs.borrow().defs, ref_scalar(ty).unwrap()),
        _ => VAL + kir::size_of(&lw.aggs.borrow().defs, ty),
    };
    let name = format!("{}{}", kir::STATIC_FN, d.name);
    let size = size.div_ceil(16) * 16;
    // 場所の配置 (旗の u8 と値) を `Rec` の区域にする: 値の欄の番地 (`+16`) が値の型 1 つの区域になり、読み書きと戻り値が型つきになる。
    let gty = match value_area_ty(lw, di) {
        _ if is_array(lw, di) => array_rec_ty(lw, di).unwrap_or(Ty::Ptr(0)),
        Some(vt) => {
            let mut tab = lw.aggs.borrow_mut();
            tab.area(kir::Area::One(vt));
            Ty::Ptr(tab.area(kir::Area::Rec { size, fields: vec![(0, Ty::U8), (VAL, vt)] }))
        }
        None => Ty::Ptr(0),
    };
    let g = lw.emit(gty, Op::GlobalBytes { name, size });
    let f0 = rt_call(lw, "ksn.atm.load.u8", vec![g], Ty::U8);
    let two = lw.emit(Ty::U8, Op::Const(2));
    let ready = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::U8, a: f0, b: two });
    let (slow, _) = lw.new_block(&[]);
    let (done, _) = lw.new_block(&[]);
    lw.branch(ready, (done, vec![]), (slow, vec![]));
    lw.cur = Some(slow);
    rt_call(lw, LOCK, vec![], Ty::Unit);
    let (lp, _) = lw.new_block(&[]);
    lw.goto(lp, vec![]);
    lw.cur = Some(lp);
    let f = lw.emit(Ty::U8, Op::MemLoad { p: g, off: 0 });
    let two = lw.emit(Ty::U8, Op::Const(2));
    let is2 = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::U8, a: f, b: two });
    let (unl, _) = lw.new_block(&[]);
    let (chk, _) = lw.new_block(&[]);
    lw.branch(is2, (unl, vec![]), (chk, vec![]));
    lw.cur = Some(unl);
    rt_call(lw, UNLOCK, vec![], Ty::Unit);
    lw.goto(done, vec![]);
    lw.cur = Some(chk);
    let one = lw.emit(Ty::U8, Op::Const(1));
    let is1 = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::U8, a: f, b: one });
    let (wait, _) = lw.new_block(&[]);
    let (run, _) = lw.new_block(&[]);
    lw.branch(is1, (wait, vec![]), (run, vec![]));
    lw.cur = Some(wait);
    rt_call(lw, WAIT, vec![], Ty::Unit);
    lw.goto(lp, vec![]);
    lw.cur = Some(run);
    let one = lw.emit(Ty::U8, Op::Const(1));
    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::U8, p: g, off: 0, v: one });
    rt_call(lw, UNLOCK, vec![], Ty::Unit);
    Ok((g, done))
}

/// 検査のとき評価済みの static (const_eval.rs) の値を定数で組む: スカラーは `Const`、構造体・タプルは `Make`、配列は要素を枠へ書いた `{ptr, len}`。
/// 葉がスカラーだけの木 (`const_vals`・`const_aggs`) にならない値 (ポインタ・`&str`・Option・列挙型など) は `None` で、本体の式を下ろす
/// (panic しうる呼び先・添字が残れば検算器が落とし、使う側ごと E9040 になる。w/s5d の notes)。
pub(super) fn folded(lw: &mut Lw) -> Option<VId> {
    let di = def_index(lw);
    if let Some(&x) = lw.p.const_vals.get(&di) {
        let ty = decl_ty(lw, di)?;
        return (ty.is_int() || ty.is_float() || ty == Ty::Bool).then(|| lw.emit(ty, Op::Const(x)));
    }
    let c = lw.p.const_aggs.get(&di)?.clone();
    if is_array(lw, di) {
        let (el, n) = array_shape(lw, di)?;
        let CVal::Agg(items) = &c else { return None };
        let esz = coll::elem_size(lw, el)?;
        if items.len() != n as usize {
            return None;
        }
        let vs = items.iter().map(|x| fold_val(lw, el, x)).collect::<Option<Vec<_>>>()?;
        let base = lw.emit(Ty::Ptr(0), Op::FrameBytes { size: (n * esz).max(1) });
        for (i, v) in vs.iter().enumerate() {
            let p = if i == 0 {
                base
            } else {
                let off = lw.emit(Ty::Usize, Op::Const((esz * i as u32) as i128));
                lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off })
            };
            coll::store_elem(lw, p, el, *v);
        }
        let len = lw.emit(Ty::Usize, Op::Const(n as i128));
        let fat = lw.fat_of_elem(el);
        return Some(lw.emit(fat, Op::Make { variant: None, fields: vec![base, len] }));
    }
    let ty = decl_ty(lw, di)?;
    fold_val(lw, ty, &c)
}

/// 評価結果の木 `c` を型 `t` の値にする (構造体・タプルの欄の型は下ろしの型表から引く)。
fn fold_val(lw: &mut Lw, t: Ty, c: &CVal) -> Option<VId> {
    match (c, t) {
        (CVal::Scalar(x), t) if t.is_int() || t.is_float() || t == Ty::Bool => Some(lw.emit(t, Op::Const(*x))),
        (CVal::Agg(items), Ty::Agg(ai)) => {
            let (kir::AggKind::Struct(fs) | kir::AggKind::Tuple(fs)) = lw.agg_def(ai).kind else { return None };
            if fs.len() != items.len() {
                return None;
            }
            let fields = fs.iter().zip(items).map(|(f, x)| fold_val(lw, f.ty, x)).collect::<Option<Vec<_>>>()?;
            Some(lw.emit(t, Op::Make { variant: None, fields }))
        }
        _ => None,
    }
}

/// 本体の後半: 初期化式の値 `v` を場所に書いて旗を 2 にし、`done` で値の番地を返す。`v` が `None` (初期化式が戻らない) でも `done` は閉じる。
pub(super) fn finish(lw: &mut Lw, g: VId, done: usize, v: Option<VId>) -> LR<()> {
    if let Some(v) = v {
        let t = lw.vty(v);
        if is_array(lw, def_index(lw)) {
            let Some((el, n)) = array_shape(lw, def_index(lw)) else { return Err("static の配列の形が決まらない".into()) };
            let esz = kir::size_of(&lw.aggs.borrow().defs, el);
            let off = lw.emit(Ty::Usize, Op::Const(ELEMS as i128));
            let ep = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off });
            copy_elems(lw, v, n, esz, el, ep);
            let len = lw.emit(Ty::Usize, Op::Const(n as i128));
            let fat = lw.emit(t, Op::Make { variant: None, fields: vec![ep, len] });
            store_at(lw, g, VAL, fat);
        } else if let Some(pt) = ref_scalar(t) {
            let x = lw.emit(pt, Op::Load(v));
            store_at(lw, g, VAL, x);
        } else {
            store_at(lw, g, VAL, v);
        }
        rt_call(lw, LOCK, vec![], Ty::Unit);
        let two = lw.emit(Ty::U8, Op::Const(2));
        rt_call(lw, "ksn.atm.store.u8", vec![g, two], Ty::Unit);
        rt_call(lw, UNLOCK, vec![], Ty::Unit);
        lw.goto(done, vec![]);
    }
    lw.cur = Some(done);
    // 配列は場所の先頭 (旗の番地。呼ぶ側が `+16` の値と `+32` の要素の領域へ進む)、そのほかは値の番地。
    let p = if is_array(lw, def_index(lw)) {
        g
    } else {
        let off = lw.emit(Ty::Usize, Op::Const(VAL as i128));
        lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off })
    };
    lw.terminate(Term::Ret(p));
    Ok(())
}

/// static `di` (配列でない集成体) の場所の値を、所有を移さずに読む (`match` の対象。束縛しない部分は読むだけ)。
pub(super) fn peek(lw: &mut Lw, di: usize, ty: Ty, line: usize) -> LR<VId> {
    if is_array(lw, di) {
        return lw.err(line, "static の配列の match は段階 1 の対象外");
    }
    let p = static_ptr(lw, di, line)?;
    Ok(load_at(lw, p, 0, ty))
}

/// static `di` の値を読む (`t.S` を値として使う)。配列は枠へ写し (V1)、所有物を持つ型は取り出さない (V4)。
pub(super) fn read(lw: &mut Lw, di: usize, ty: Ty, line: usize) -> LR<VId> {
    if coll::owns(lw, ty) {
        return lw.err(line, format!("Copy でない static {} の値を取り出す形は下ろさない (static は 1 つの場所で、取り出すと 2 つの持ち主ができる。& で借りるか .clone() を使う)", lw.p.defs[di].name));
    }
    let p = static_ptr(lw, di, line)?;
    if is_array(lw, di) {
        let Some((el, n)) = array_shape(lw, di) else { return lw.err(line, "static の配列の形が決まらない") };
        let esz = kir::size_of(&lw.aggs.borrow().defs, el);
        // 式の型 (型表) は配列の集成体だが、配列の値は `fat` (`array_lit` と同じ) で作る。
        let ty = lw.fat_of_elem(el);
        // 要素の領域 (`+32` から n 個。固定長の列) から直に写す (static は書き換わらない)。
        let off = lw.emit(Ty::Usize, Op::Const(ELEMS as i128));
        let src = lw.emit(Ty::Ptr(0), Op::PtrAdd { p, off });
        let buf = lw.emit(Ty::Ptr(0), Op::FrameBytes { size: (n * esz).max(1) });
        for k in 0..n {
            let x = load_at(lw, src, k * esz, el);
            store_at(lw, buf, k * esz, x);
        }
        let len = lw.emit(Ty::Usize, Op::Const(n as i128));
        return Ok(lw.emit(ty, Op::Make { variant: None, fields: vec![buf, len] }));
    }
    if ref_scalar(ty).is_some() {
        return Ok(lw.emit(ty, Op::Bitcast { src: Ty::Ptr(0), a: p }));
    }
    Ok(load_at(lw, p, 0, ty))
}

/// 式 `v` (`t.S` / `t.S.f.g`) の根が static なら (static の番号, 欄の名前の並び)。根が局所の名前なら `None`。
pub(super) fn static_root(lw: &Lw, v: &V) -> Option<(usize, Vec<String>)> {
    match nname(v) {
        "Path" => {
            let r = lw.path_res(v)?;
            let Tgt::Const(di) = r.target else { return None };
            (lw.p.defs[di].kw == "static").then(|| (di, r.rest.clone()))
        }
        "Field" => {
            let (di, mut rest) = static_root(lw, &nf(v)[0])?;
            rest.push(st(&nf(v)[1]));
            Some((di, rest))
        }
        _ => None,
    }
}

/// `&t.S` / `&t.S.f.g` の参照 (型 `want`)。根が static でなければ `None`。
pub(super) fn addr(lw: &mut Lw, operand: &V, want: Option<Ty>, shared: bool, line: usize) -> LR<Option<VId>> {
    let Some((di, rest)) = static_root(lw, operand) else { return Ok(None) };
    let name = lw.p.defs[di].name.clone();
    if !shared {
        return lw.err(line, format!("static {} の可変の参照 (&mut) は段階 1 の対象外", name));
    }
    let Some(ty) = decl_ty(lw, di) else { return lw.err(line, format!("static {} の型は段階 1 の対象外", name)) };
    let base = if is_place_static(lw, di) {
        static_ptr(lw, di, line)?
    } else if let Some(p) = super::sync_lower::static_atomic_ptr(lw, di, line)? {
        p
    } else {
        return lw.err(line, format!("static {} (Mutex・RwLock) の参照は段階 1 の対象外 (lock() で使う)", name));
    };
    // 配列そのもの: 求められた形 (`&[T; N]` の ptr、`ref<fat>`、スライスの `fat`) にする。
    if rest.is_empty() && is_array(lw, di) {
        // 場所の先頭 (`base`) から値の `fat` (`+16`) と要素の領域 (`+32`) へ進む。
        let voff = lw.emit(Ty::Usize, Op::Const(VAL as i128));
        let fp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off: voff });
        return Ok(Some(match want {
            Some(want_ptr @ Ty::Ptr(_)) => {
                let eoff = lw.emit(Ty::Usize, Op::Const(ELEMS as i128));
                lw.emit(want_ptr, Op::PtrAdd { p: base, off: eoff })
            }
            Some(t) if t == ty => load_at(lw, fp, 0, ty),
            Some(Ty::Ref(_, Pointee::Agg(fi))) if Ty::Agg(fi) == ty => {
                let r = lw.emit(Ty::Ref(true, Pointee::Agg(fi)), Op::Bitcast { src: Ty::Ptr(0), a: fp });
                let rv = lw.ref_value(r, Pointee::Agg(fi), true);
                // 要素の領域 (固定長の列) の番地も覚える: `&t.A` をそのまま `&[T; N]` の引数・戻り値にするとき、fat を読み直さずに済む。
                if let Some((el, n)) = array_shape(lw, di) {
                    let k = lw.aggs.borrow_mut().area(kir::Area::Fixed { elem: el, n });
                    let eoff = lw.emit(Ty::Usize, Op::Const(ELEMS as i128));
                    let ep = lw.emit(Ty::Ptr(k), Op::PtrAdd { p: base, off: eoff });
                    lw.coll.fixed_refs.insert(rv, ep);
                }
                rv
            }
            _ => return lw.err(line, format!("static {} の配列の参照の形は段階 1 の対象外", name)),
        }));
    }
    // Vec / String の参照はヘッダの番地そのもの。
    if rest.is_empty() && want == Some(Ty::Ptr(0)) {
        return Ok(Some(base));
    }
    let Some(p) = Pointee::of(ty) else { return lw.err(line, format!("static {} の型への参照は段階 1 の対象外", name)) };
    let mut cur = lw.emit(Ty::Ref(true, p), Op::Bitcast { src: Ty::Ptr(0), a: base });
    for f in &rest {
        cur = lw.field_addr(cur, f, line)?;
    }
    let Ty::Ref(_, q) = lw.vty(cur) else { return lw.err(line, "static の欄の番地が参照でない") };
    let r = lw.ref_value(cur, q, true);
    if want.is_some_and(|w| w != lw.vty(r)) {
        return lw.err(line, format!("static {} の参照の型が合わない", name));
    }
    Ok(Some(r))
}
