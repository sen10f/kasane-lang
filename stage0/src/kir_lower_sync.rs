//! `std.rand.Rng` と `static` の `std.sync.Mutex` の KIR 下ろし (設計_KIR.md 22 章)。チャネルは `kir_lower_chan.rs`。
//!
//! - `std.rand.Rng` は構造体 `{ state: u64 }`。`from_seed(s)` は `{ s }`、`next_u64(&mut self)` は木走査 (`natives.rs` の `splitmix`) と同じ
//!   列 (`s += 0x9E3779B97F4A7C15`、`z = (s ^ s>>30) * 0xBF58476D1CE4E5B9`、`z = (z ^ z>>27) * 0x94D049BB133111EB`、`z ^ z>>31`)。
//!   `&mut` の受け手は局所の名前だけ (SSA の局所・アドレスを取られた局所・`&mut Rng` の引数)。
//! - `static N: std.sync.Mutex<T> = std.sync.Mutex.new(init)` (T は 8 バイト以下のスカラーか構造体。構造体の値は `+80`、RwLock は同じ形で `read` / `write`): 大域領域 `global.bytes N 16`
//!   (`+0` が初期化の旗、`+8` が値)。`N.lock()` は旗が 0 なら `init` の式を評価して値に書き、旗を 1 にしてから、値の場所を指す
//!   `&mut T` を返す。この `&mut T` が `MutexGuard` の値 (`get()` は共有に、`get_mut()` はそのまま)。木走査の `lock` は無操作
//!   (各スレッドは最後まで走る) なのでロック・アンロックは出さない。

use crate::check::{items, nf, nlineno as nline, nname, st, strs};
use crate::kir::{Aop, BoolOp, Cc, Func, Mode, Op, Pointee, Term, Ty, VId};
use std::collections::BTreeSet;
use crate::parser::V;
use crate::program::Target as Tgt;
use crate::types::{from_v, Ty as Src};

use super::fb::Fb;
use super::thread_lower::{rt_call, LOCK, MINIT, MLOCK, RWRD, RWWR, UNLOCK};
use super::{Lw, LR};

/// 大域領域の中の pthread mutex の位置 (`+0` 旗、`+8` 値、`+16` mutex)。
const MUTEX_OFF: u32 = 16;
/// 集成体の値の置き場所 (旗 +0、mutex +16.. の後ろ)。
const VAL_AGG: u32 = 80;

const RNG: &str = "std.rand.Rng";

/// 型が `std.rand.Rng` (値・参照) か。
fn is_rng(lw: &Lw, t: Ty) -> bool {
    match t {
        Ty::Agg(ai) | Ty::Ref(_, Pointee::Agg(ai)) => lw.aggs.borrow().defs[ai as usize].name == RNG,
        _ => false,
    }
}

fn c64(lw: &mut Lw, v: u64) -> VId {
    lw.emit(Ty::U64, Op::Const(v as i128))
}

fn arith(lw: &mut Lw, op: Aop, a: VId, b: VId) -> VId {
    lw.emit(Ty::U64, Op::Arith { op, mode: Mode::Wrap, a, b })
}

fn xor(lw: &mut Lw, a: VId, b: VId) -> VId {
    lw.emit(Ty::U64, Op::Bool(BoolOp::Xor, a, b))
}

fn shr(lw: &mut Lw, a: VId, n: u32) -> VId {
    let n = lw.emit(Ty::U32, Op::Const(n as i128));
    lw.emit(Ty::U64, Op::Shift { left: false, a, n })
}

/// splitmix64 の 1 手: (次の状態, 出力)。
fn splitmix(lw: &mut Lw, state: VId) -> (VId, VId) {
    let k = c64(lw, 0x9E3779B97F4A7C15);
    let s = arith(lw, Aop::Add, state, k);
    let a = shr(lw, s, 30);
    let x = xor(lw, s, a);
    let m1 = c64(lw, 0xBF58476D1CE4E5B9);
    let z = arith(lw, Aop::Mul, x, m1);
    let b = shr(lw, z, 27);
    let x2 = xor(lw, z, b);
    let m2 = c64(lw, 0x94D049BB133111EB);
    let z2 = arith(lw, Aop::Mul, x2, m2);
    let c = shr(lw, z2, 31);
    let out = xor(lw, z2, c);
    (s, out)
}

/// `std.rand.Rng` の型 (型表)。
pub(super) fn rng_ty(lw: &Lw) -> Option<Ty> {
    lw.conv_t(&Src::Named(RNG.into(), vec![], crate::types::Rgs::default()))
}

/// パスの呼び出し (`std.rand.Rng.from_seed(..)`、`rng.next_u64()`、`NAME.lock()`)。対象外なら `None` (親へ戻す)。
pub(super) fn sync_call(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    if nname(&f[0]) != "Path" {
        return None;
    }
    let segs = strs(&nf(&f[0])[0]);
    let args = items(&f[1]).to_vec();
    let line = nline(e);
    if segs.join(".") == "std.rand.Rng.from_seed" {
        return Some(from_seed(lw, &args, line));
    }
    if segs.join(".") == "std.rand.Rng.from_entropy" {
        return Some(from_entropy(lw, &args, line));
    }
    if let Some(r) = time_path_call(lw, &segs.join("."), &args, line) {
        return Some(r);
    }
    // `core.sync.AtomicX.new(v)` / `core.sync.AtomicX.m(&a, ..)`。
    if segs.len() == 4 && segs[0] == "core" && segs[1] == "sync" && is_atomic_name(&segs[2]) {
        let tname = format!("core.sync.{}", segs[2]);
        return Some(atomic_path_call(lw, e, &tname, &segs[3], &args, line));
    }
    if segs.len() >= 3 {
        if let Some(r) = atomic_field_call(lw, e, &segs, &args, line) {
            return Some(r);
        }
    }
    if segs.len() >= 2 {
        let meth = segs[segs.len() - 1].as_str();
        if let (Some(s), 2) = (lw.lookup(&segs[0]), segs.len()) {
            let t = lw.slots[s].1;
            // `guard.get()` / `guard.get_mut()`: ガードは値の場所への `&mut T`。
            if matches!(meth, "get" | "get_mut") && args.is_empty() {
                if let Ty::Ref(true, p) = t {
                    let g = lw.read_slot(s);
                    let r = if meth == "get" { lw.ref_value(g, p, true) } else { lw.ref_value(g, p, false) };
                    return Some(Ok(Some(r)));
                }
                // `Option<MutexGuard>` から束縛したガード (構造体): 値の場所の番地の欄 `r` から参照にする。
                if let Some((off, k)) = guard_field(lw, t) {
                    if let Some(p) = lw.aggs.borrow().areas.get(k as usize - 1).and_then(|a| if let crate::kir::Area::One(t) = a { Pointee::of(*t) } else { None }) {
                        let g = lw.read_slot(s);
                        let pr = lw.emit(Ty::Ptr(k), Op::Field { a: g, off });
                        let rr = lw.emit(Ty::Ref(true, p), Op::Bitcast { src: Ty::Ptr(k), a: pr });
                        let r = lw.ref_value(rr, p, meth == "get");
                        return Some(Ok(Some(r)));
                    }
                }
            }
            if meth == "next_u64" && is_rng(lw, t) {
                return Some(next_u64(lw, s, &args, line));
            }
            if let Some(r) = time_method_call(lw, s, meth, &args, line) {
                return Some(r);
            }
            // `a.load(..)` など (`a` は Atomic の局所・`&Atomic` の引数)。順序の引数は木走査と同じく無視する。
            if let Some(r) = atomic_local_call(lw, e, s, meth, &args, line) {
                return Some(r);
            }
        }
        {
            if let Some(Tgt::Const(di)) = lw.path_res(&f[0]).filter(|r| r.rest.len() == 1).map(|r| r.target) {
                // `static R: &Atomic = &C` (別の static の Atomic への共有参照の static) は、指す先の Atomic の static として扱う。
                let di = static_atomic_alias(lw, di).unwrap_or(di);
                if lw.p.defs[di].kw == "static" && static_atomic_kind(lw, di).is_some() {
                    return Some(static_atomic_call(lw, e, di, meth, &args, line));
                }
            }
        }
        if matches!(meth, "lock" | "read" | "write") && args.is_empty() {
            if let Some(Tgt::Const(di)) = lw.path_res(&f[0]).filter(|r| r.rest.len() == 1).map(|r| r.target) {
                if lw.p.defs[di].kw == "static" {
                    return Some(static_lock(lw, di, meth, line));
                }
            }
        }
    }
    None
}

/// ロックのガードの構造体 `t` の値の場所の番地の欄 (位置, 区域の番号)。
fn guard_field(lw: &Lw, t: Ty) -> Option<(u32, u32)> {
    let Ty::Agg(ai) = t else { return None };
    let d = lw.agg_def(ai);
    if !d.name.starts_with(super::agg::MUTEX_GUARD) || !d.name.contains('<') {
        return None;
    }
    let crate::kir::AggKind::Struct(fs) = &d.kind else { return None };
    let f = fs.iter().find(|f| f.name == "r")?;
    let Ty::Ptr(k) = f.ty else { return None };
    Some((f.off, k))
}

/// 集成体 `t` の欄の並び `names` をたどった型。構造体でない・欄がなければ `None`。
fn field_chain_ty(lw: &Lw, mut t: Ty, names: &[String]) -> Option<Ty> {
    for n in names {
        let Ty::Agg(ai) = t else { return None };
        let crate::kir::AggKind::Struct(fs) = lw.agg_def(ai).kind else { return None };
        t = fs.iter().find(|x| &x.name == n)?.ty;
    }
    Some(t)
}

/// `r.f.g.m(..)` (`r` は集成体の参照・番地を取られた局所。`let r = &t.S` など) の、欄の Atomic のメソッド。
/// 欄が Atomic でなければ `None` (命令は置かない)。
fn atomic_field_call(lw: &mut Lw, e: &V, segs: &[String], args: &[V], line: usize) -> Option<LR<Option<VId>>> {
    let meth = segs[segs.len() - 1].as_str();
    let base = lw.slots[lw.lookup(&segs[0])?].0;
    let root_ty = match lw.vty(base) {
        Ty::Ref(_, Pointee::Agg(ai)) => Ty::Agg(ai),
        t if lw.is_mem_val(base) => t,
        _ => return None,
    };
    let fields = &segs[1..segs.len() - 1];
    let name = atomic_name_of(lw, field_chain_ty(lw, root_ty, fields)?)?;
    let (cell, sfx) = atomic_kind(&name)?;
    let mut cur = base;
    for n in fields {
        cur = match lw.field_addr(cur, n, line) {
            Ok(c) => c,
            Err(m) => return Some(Err(m)),
        };
    }
    let addr = lw.emit(Ty::Ptr(0), Op::Bitcast { src: lw.vty(cur), a: cur });
    Some(atomic_method(lw, e, &addr, cell, sfx, meth, args, line))
}

/// `x.f.m(..)` のメソッド呼び出しの形 (`t.get().n.fetch_add(..)`。`x` は集成体の参照の式) で、欄 `f` が Atomic のもの。
pub(super) fn atomic_mcall(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    let recv = &f[0];
    if nname(recv) != "Field" {
        return None;
    }
    let rf = nf(recv);
    let Ok(Ty::Ref(_, Pointee::Agg(ai))) = lw.ty_of(&rf[0]) else { return None };
    let fname = st(&rf[1]);
    let name = atomic_name_of(lw, field_chain_ty(lw, Ty::Agg(ai), std::slice::from_ref(&fname))?)?;
    let (cell, sfx) = atomic_kind(&name)?;
    let (meth, args, line) = (st(&f[1]), items(&f[2]).to_vec(), nline(e));
    let Some(base) = (match lw.expr(&rf[0]) {
        Ok(b) => b,
        Err(m) => return Some(Err(m)),
    }) else {
        return Some(Ok(None));
    };
    let a = match lw.field_addr(base, &fname, line) {
        Ok(a) => a,
        Err(m) => return Some(Err(m)),
    };
    let addr = lw.emit(Ty::Ptr(0), Op::Bitcast { src: lw.vty(a), a });
    Some(atomic_method(lw, e, &addr, cell, sfx, &meth, &args, line))
}

/// `core.sync.Atomic*` の型名か。
fn is_atomic_name(n: &str) -> bool {
    matches!(n, "core.sync.AtomicBool" | "core.sync.AtomicU64" | "core.sync.AtomicUsize" | "AtomicBool" | "AtomicU64" | "AtomicUsize")
}

/// 型名から (セルの型, ヘルパ名の接尾辞)。`AtomicBool` のセルは u8、`AtomicU64` / `AtomicUsize` は 64 ビット。
fn atomic_kind(name: &str) -> Option<(Ty, &'static str)> {
    match name.strip_prefix("core.sync.").unwrap_or(name) {
        "AtomicBool" => Some((Ty::U8, "u8")),
        "AtomicU64" => Some((Ty::U64, "u64")),
        "AtomicUsize" => Some((Ty::Usize, "usize")),
        _ => None,
    }
}

/// 値 `v` (Atomic の集成体の値またはその参照) が指すセルのアドレス。
fn atomic_addr_of(lw: &mut Lw, v: VId) -> Option<VId> {
    match lw.vty(v) {
        Ty::Ref(_, Pointee::Agg(_)) => Some(lw.emit(Ty::Ptr(0), Op::Bitcast { src: lw.vty(v), a: v })),
        Ty::Agg(ai) => {
            let sz = lw.aggs.borrow().defs[ai as usize].size;
            let p = super::coll::emit_alloca(lw, sz);
            lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Agg(ai), p, off: 0, v });
            Some(p)
        }
        _ => None,
    }
}

/// Atomic の型名を返す (値・参照どちらでも)。
fn atomic_name_of(lw: &Lw, t: Ty) -> Option<String> {
    let ai = match t {
        Ty::Agg(ai) | Ty::Ref(_, Pointee::Agg(ai)) => ai,
        _ => return None,
    };
    let n = lw.aggs.borrow().defs[ai as usize].name.clone();
    is_atomic_name(&n).then_some(n)
}

/// 型 `t` が内部可変の値 (Atomic・Mutex・RwLock) をどこかに持つか (欄・要素・ペイロードをたどる)。
pub(super) fn has_interior(lw: &Lw, t: Ty) -> bool {
    let Ty::Agg(ai) = t else { return false };
    let d = lw.agg_def(ai);
    if is_atomic_name(&d.name) || d.name.starts_with("std.sync.Mutex") || d.name.starts_with("std.sync.RwLock") {
        return true;
    }
    match &d.kind {
        crate::kir::AggKind::Struct(fs) | crate::kir::AggKind::Tuple(fs) => fs.iter().any(|f| has_interior(lw, f.ty)),
        crate::kir::AggKind::Array(e, _) => has_interior(lw, *e),
        crate::kir::AggKind::Enum(vs) => vs.iter().any(|v| v.fields.iter().any(|f| has_interior(lw, f.ty))),
    }
}

/// 引数の値をセルの型へ (bool は u8 に変換)。
fn atomic_cell_arg(lw: &mut Lw, cell: Ty, a: &V, line: usize) -> LR<Option<VId>> {
    let Some(v) = lw.expr(a)? else { return Ok(None) };
    if lw.vty(v) == cell {
        return Ok(Some(v));
    }
    if cell == Ty::U8 && lw.vty(v) == Ty::Bool {
        // bool -> u8 は分岐で (conv は bool からの変換を認めない)。
        let (t, _) = lw.new_block(&[]);
        let (f, _) = lw.new_block(&[]);
        let (d, dp) = lw.new_block(&[Ty::U8]);
        lw.branch(v, (t, vec![]), (f, vec![]));
        lw.cur = Some(t);
        let one = lw.emit(Ty::U8, Op::Const(1));
        lw.goto(d, vec![one]);
        lw.cur = Some(f);
        let zero = lw.emit(Ty::U8, Op::Const(0));
        lw.goto(d, vec![zero]);
        lw.cur = Some(d);
        return Ok(Some(dp[0]));
    }
    lw.err(line, "Atomic のメソッドの引数の型が合わない")
}

/// セルの値をメソッドの戻り値の型へ (u8 セルは bool に)。
fn atomic_out(lw: &mut Lw, cell: Ty, v: VId) -> VId {
    if cell == Ty::U8 {
        let z = lw.emit(Ty::U8, Op::Const(0));
        lw.emit(Ty::Bool, Op::Cmp { cc: crate::kir::Cc::Ne, ty: Ty::U8, a: v, b: z })
    } else {
        v
    }
}

/// `ksn.atm.<op>.<cell>` の呼び出し (LLVM では実アトミックに差し替える。kir_exec では素の読み書きで木走査と同じ)。
fn atm(lw: &mut Lw, op: &str, cell: Ty, sfx: &str, args: Vec<VId>, ret: Ty) -> VId {
    rt_call(lw, &format!("ksn.atm.{}.{}", op, sfx), args, ret)
}

/// `a.m(args..)` (a は Atomic の局所または `&Atomic` の引数) の下ろし。
fn atomic_local_call(lw: &mut Lw, e: &V, s: usize, meth: &str, args: &[V], line: usize) -> Option<LR<Option<VId>>> {
    let (sv, st) = lw.slots[s];
    let Some(name) = atomic_name_of(lw, st) else { return None };
    let Some((cell, sfx)) = atomic_kind(&name) else { return None };
    let addr = if matches!(st, Ty::Ref(_, Pointee::Agg(_))) {
        lw.emit(Ty::Ptr(0), Op::Bitcast { src: st, a: sv })
    } else if lw.is_mem_val(sv) {
        lw.emit(Ty::Ptr(0), Op::Bitcast { src: lw.vty(sv), a: sv })
    } else {
        // SSA のスロットはここで一度スタックスロットに移す (以後の呼び出しも同じアドレスを指すように)。
        let Ty::Agg(ai) = st else { return None };
        let p = lw.alloca(Pointee::Agg(ai));
        lw.mark_mem(p);
        let v = lw.read_slot(s);
        let pp = lw.emit(Ty::Ptr(0), Op::Bitcast { src: Ty::Ref(true, Pointee::Agg(ai)), a: p });
        lw.emit(Ty::Unit, Op::MemStore { ty: st, p: pp, off: 0, v });
        lw.slots[s] = (p, st);
        pp
    };
    Some(atomic_method(lw, e, &addr, cell, sfx, meth, args, line))
}

/// `core.sync.AtomicX.m(..)` のパス呼び出し (`new` は values のみ、他は第 1 引数が受け手)。
fn atomic_path_call(lw: &mut Lw, e: &V, tname: &str, meth: &str, args: &[V], line: usize) -> LR<Option<VId>> {
    let Some((cell, sfx)) = atomic_kind(tname) else { return lw.err(line, "Atomic でない型") };
    if meth == "new" {
        if args.len() != 1 {
            return lw.err(line, "Atomic の new の引数は 1 個のはず");
        }
        let Some(v) = atomic_cell_arg(lw, cell, &args[0], line)? else { return Ok(None) };
        let ty = lw.conv_t(&Src::Named(tname.to_string(), vec![], crate::types::Rgs::default()));
        let Some(ty) = ty else { return lw.err(line, "Atomic の型が型表に入らない") };
        return Ok(Some(lw.emit(ty, Op::Make { variant: None, fields: vec![v] })));
    }
    if args.is_empty() {
        return lw.err(line, "Atomic のメソッドの第 1 引数 (受け手) がない");
    }
    let Some(a0) = lw.expr(&args[0])? else { return Ok(None) };
    let Some(addr) = atomic_addr_of(lw, a0) else { return lw.err(line, "Atomic の受け手が値か参照でない") };
    atomic_method(lw, e, &addr, cell, sfx, meth, &args[1..], line)
}

/// Atomic のメソッドの下ろし。`addr` はセルのアドレス。順序の引数は無視する (木走査と同じ)。
fn atomic_method(lw: &mut Lw, e: &V, addr: &VId, cell: Ty, sfx: &str, meth: &str, args: &[V], line: usize) -> LR<Option<VId>> {
    let a = *addr;
    match meth {
        "load" if args.len() == 1 => {
            let old = atm(lw, "load", cell, sfx, vec![a], cell);
            Ok(Some(atomic_out(lw, cell, old)))
        }
        "store" if args.len() == 2 => {
            let Some(v) = atomic_cell_arg(lw, cell, &args[0], line)? else { return Ok(None) };
            atm(lw, "store", cell, sfx, vec![a, v], Ty::Unit);
            Ok(Some(lw.unit()))
        }
        "swap" if args.len() == 2 => {
            let Some(v) = atomic_cell_arg(lw, cell, &args[0], line)? else { return Ok(None) };
            let old = atm(lw, "swap", cell, sfx, vec![a, v], cell);
            Ok(Some(atomic_out(lw, cell, old)))
        }
        "fetch_add" if args.len() == 2 && cell != Ty::U8 => {
            let Some(v) = atomic_cell_arg(lw, cell, &args[0], line)? else { return Ok(None) };
            let old = atm(lw, "add", cell, sfx, vec![a, v], cell);
            Ok(Some(old))
        }
        "compare_exchange" if args.len() == 3 => {
            let Some(exp) = atomic_cell_arg(lw, cell, &args[0], line)? else { return Ok(None) };
            let Some(des) = atomic_cell_arg(lw, cell, &args[1], line)? else { return Ok(None) };
            let old = atm(lw, "cas", cell, sfx, vec![a, exp, des], cell);
            let rt = lw.ty_of(e)?;
            let Ty::Res(pok, _) = rt else { return lw.err(line, "compare_exchange の戻り値の型が Result でない") };
            let out_ty = pok.ty();
            let old_out = if out_ty == Ty::Bool { atomic_out(lw, cell, old) } else { old };
            let eq = lw.emit(Ty::Bool, Op::Cmp { cc: crate::kir::Cc::Eq, ty: cell, a: old, b: exp });
            let (okt, _) = lw.new_block(&[]);
            let (errt, _) = lw.new_block(&[]);
            let (done, dp) = lw.new_block(&[rt]);
            lw.branch(eq, (okt, vec![]), (errt, vec![]));
            lw.cur = Some(okt);
            let okv = lw.emit(rt, Op::Ok(old_out));
            lw.goto(done, vec![okv]);
            lw.cur = Some(errt);
            let errv = lw.emit(rt, Op::Err(old_out));
            lw.goto(done, vec![errv]);
            lw.cur = Some(done);
            Ok(Some(dp[0]))
        }
        _ => lw.err(line, format!("Atomic のメソッド {} は段階 1 の対象外", meth)),
    }
}

fn from_seed(lw: &mut Lw, args: &[V], line: usize) -> LR<Option<VId>> {
    if args.len() != 1 {
        return lw.err(line, "Rng.from_seed の引数は 1 個のはず");
    }
    let Some(seed) = lw.expr(&args[0])? else { return Ok(None) };
    if lw.vty(seed) != Ty::U64 {
        return lw.err(line, "Rng.from_seed の引数が u64 でない");
    }
    let Some(ty) = rng_ty(lw) else { return lw.err(line, "std.rand.Rng が型表に入らない") };
    Ok(Some(lw.emit(ty, Op::Make { variant: None, fields: vec![seed] })))
}

/// `Rng.from_entropy()`: OS の乱数で 8 バイトの種を作り、`{ state: 種 }` にする (生成器は splitmix64。暗号用途ではない。仕様 8.3)。
/// 乱数源が読めなければ `ENTROPY_FAILED` を出して 101 で止まる (`Abort`。木走査も同じ) ので `panics may` (段 1b の RN)。
fn from_entropy(lw: &mut Lw, args: &[V], line: usize) -> LR<Option<VId>> {
    if !args.is_empty() {
        return lw.err(line, "Rng.from_entropy の引数は 0 個のはず");
    }
    let Some(ty) = rng_ty(lw) else { return lw.err(line, "std.rand.Rng が型表に入らない") };
    let buf = lw.emit(Ty::Ptr(0), Op::FrameBytes { size: 8 });
    let len = lw.emit(Ty::Usize, Op::Const(8));
    // 失敗は文言を出して終了する (`fatal`。ランタイムが `ENTROPY_FAILED` を出す)。
    lw.emit(Ty::Unit, Op::RandFill { buf, len, fatal: true });
    let seed = lw.emit(Ty::U64, Op::MemLoad { p: buf, off: 0 });
    Ok(Some(lw.emit(ty, Op::Make { variant: None, fields: vec![seed] })))
}

fn next_u64(lw: &mut Lw, s: usize, args: &[V], line: usize) -> LR<Option<VId>> {
    if !args.is_empty() {
        return lw.err(line, "Rng.next_u64 の引数は 0 個のはず");
    }
    let Some(ty) = rng_ty(lw) else { return lw.err(line, "std.rand.Rng が型表に入らない") };
    let (sv, _) = lw.slots[s];
    // `&mut Rng` の引数: 指す先の state を読み書きする。
    if let Ty::Ref(m, Pointee::Agg(_)) = lw.vty(sv) {
        if !m {
            return lw.err(line, "共有参照を通した Rng.next_u64 は呼べない");
        }
        let addr = lw.field_addr(sv, "state", line)?;
        let st = lw.emit(Ty::U64, Op::Load(addr));
        let (ns, out) = splitmix(lw, st);
        lw.emit(Ty::Unit, Op::Store { ptr: addr, val: ns });
        return Ok(Some(out));
    }
    let cur = lw.read_slot(s);
    let st = lw.emit(Ty::U64, Op::Field { a: cur, off: 0 });
    let (ns, out) = splitmix(lw, st);
    let nv = lw.emit(ty, Op::Make { variant: None, fields: vec![ns] });
    lw.assign_slot(s, nv);
    Ok(Some(out))
}

const MONO: &str = "ksn.time.mono";
const SLEEP: &str = "ksn.time.sleep";

fn time_ty(lw: &Lw, name: &str) -> Option<Ty> {
    lw.conv_t(&Src::Named(name.to_string(), vec![], crate::types::Rgs::default()))
}

/// `std.thread.sleep(ms)` / `std.time.Instant.now()` / `std.time.Duration.from_millis(ms)`。
fn time_path_call(lw: &mut Lw, path: &str, args: &[V], line: usize) -> Option<LR<Option<VId>>> {
    match path {
        "std.thread.sleep" => Some((|| {
            if args.len() != 1 {
                return lw.err(line, "std.thread.sleep の引数は 1 個のはず");
            }
            let Some(ms) = lw.expr(&args[0])? else { return Ok(None) };
            rt_call(lw, SLEEP, vec![ms], Ty::Unit);
            Ok(Some(lw.unit()))
        })()),
        "std.time.Instant.now" => Some((|| {
            let Some(ty) = time_ty(lw, "std.time.Instant") else { return lw.err(line, "Instant の型が型表に入らない") };
            let t = rt_call(lw, MONO, vec![], Ty::U64);
            Ok(Some(lw.emit(ty, Op::Make { variant: None, fields: vec![t] })))
        })()),
        "std.time.Duration.from_millis" => Some((|| {
            if args.len() != 1 {
                return lw.err(line, "Duration.from_millis の引数は 1 個のはず");
            }
            let Some(ty) = time_ty(lw, "std.time.Duration") else { return lw.err(line, "Duration の型が型表に入らない") };
            let Some(ms) = lw.expr(&args[0])? else { return Ok(None) };
            let k = c64(lw, 1_000_000);
            let n = arith(lw, Aop::Mul, ms, k);
            Ok(Some(lw.emit(ty, Op::Make { variant: None, fields: vec![n] })))
        })()),
        _ => None,
    }
}

/// 型が `std.time.<name>` (値・参照) か。
fn is_time_ty(lw: &Lw, t: Ty, name: &str) -> bool {
    match t {
        Ty::Agg(ai) | Ty::Ref(_, Pointee::Agg(ai)) => lw.aggs.borrow().defs[ai as usize].name == name,
        _ => false,
    }
}

/// 値 (または参照) `v` の先頭の u64 の欄。
fn first_u64(lw: &mut Lw, v: VId, line: usize) -> LR<VId> {
    let Some(a) = atomic_addr_of(lw, v) else { return lw.err(line, "時刻の値が値か参照でない") };
    Ok(lw.emit(Ty::U64, Op::MemLoad { p: a, off: 0 }))
}

/// `i.elapsed()` / `i.since(&j)` / `d.as_nanos()` (`i` / `d` は局所)。
fn time_method_call(lw: &mut Lw, s: usize, meth: &str, args: &[V], line: usize) -> Option<LR<Option<VId>>> {
    let t = lw.slots[s].1;
    if !is_time_method(lw, t, meth) {
        return None;
    }
    let recv = lw.read_slot(s);
    Some(time_method_on(lw, recv, meth, args, line))
}

/// 型 `t` の受け手で `meth` が時刻のメソッド (`Instant.elapsed` / `Instant.since` / `Duration.as_nanos`) か。
pub(super) fn is_time_method(lw: &Lw, t: Ty, meth: &str) -> bool {
    (is_time_ty(lw, t, "std.time.Instant") && matches!(meth, "elapsed" | "since")) || (is_time_ty(lw, t, "std.time.Duration") && meth == "as_nanos")
}

/// 受け手が式 (`std.time.Duration.from_millis(3).as_nanos()` など) のときの入口。
pub(super) fn time_mcall(lw: &mut Lw, recv: VId, meth: &str, args: &[V], line: usize) -> LR<Option<VId>> {
    time_method_on(lw, recv, meth, args, line)
}

fn time_method_on(lw: &mut Lw, recv: VId, meth: &str, args: &[V], line: usize) -> LR<Option<VId>> {
    let a = first_u64(lw, recv, line)?;
    match meth {
        "as_nanos" => Ok(Some(a)),
        "elapsed" => {
            let Some(dty) = time_ty(lw, "std.time.Duration") else { return lw.err(line, "Duration の型が型表に入らない") };
            let now = rt_call(lw, MONO, vec![], Ty::U64);
            let n = sat_sub(lw, now, a);
            Ok(Some(lw.emit(dty, Op::Make { variant: None, fields: vec![n] })))
        }
        _ => {
            if args.len() != 1 {
                return lw.err(line, "Instant.since の引数は 1 個のはず");
            }
            let Some(other) = lw.expr(&args[0])? else { return Ok(None) };
            let b = first_u64(lw, other, line)?;
            let Some(dty) = time_ty(lw, "std.time.Duration") else { return lw.err(line, "Duration の型が型表に入らない") };
            let Ty::Agg(dai) = dty else { return lw.err(line, "Duration が集成体でない") };
            let rt = Ty::Opt(crate::kir::Pay::Agg(dai));
            let ge = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Ge, ty: Ty::U64, a, b });
            let (yes, _) = lw.new_block(&[]);
            let (no, _) = lw.new_block(&[]);
            let (done, dp) = lw.new_block(&[rt]);
            lw.branch(ge, (yes, vec![]), (no, vec![]));
            lw.cur = Some(yes);
            let n = arith(lw, Aop::Sub, a, b);
            let d = lw.emit(dty, Op::Make { variant: None, fields: vec![n] });
            let sv = lw.emit(rt, Op::Some(d));
            lw.goto(done, vec![sv]);
            lw.cur = Some(no);
            let nv = lw.emit(rt, Op::Const(0));
            lw.goto(done, vec![nv]);
            lw.cur = Some(done);
            Ok(Some(dp[0]))
        }
    }
}

/// `a - b` (u64、`a < b` なら 0)。
fn sat_sub(lw: &mut Lw, a: VId, b: VId) -> VId {
    let ge = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Ge, ty: Ty::U64, a, b });
    let (yes, _) = lw.new_block(&[]);
    let (no, _) = lw.new_block(&[]);
    let (done, dp) = lw.new_block(&[Ty::U64]);
    lw.branch(ge, (yes, vec![]), (no, vec![]));
    lw.cur = Some(yes);
    let d = arith(lw, Aop::Sub, a, b);
    lw.goto(done, vec![d]);
    lw.cur = Some(no);
    let z = c64(lw, 0);
    lw.goto(done, vec![z]);
    lw.cur = Some(done);
    dp[0]
}

/// `static` が `core.sync.Atomic*` なら (型名)。
/// `static R: &Atomic = &C` の `R` なら、指す先の Atomic の static `C`。`R` が参照の static でなければ `None`。参照の連鎖は 4 段まで。
fn static_atomic_alias(lw: &Lw, di: usize) -> Option<usize> {
    let mut di = di;
    for _ in 0..4 {
        let d = &lw.p.defs[di];
        if d.kw != "static" || !matches!(from_v(&d.ret, &std::collections::HashSet::new()), Src::Ref(false, ..)) {
            return static_atomic_kind(lw, di).is_some().then_some(di);
        }
        let init = d.init.as_ref().filter(|v| nname(v) == "Unary" && st(&nf(v)[0]) == "&")?;
        let inner = &nf(init)[1];
        if nname(inner) != "Path" {
            return None;
        }
        di = match lw.p.lookup_fqn(&strs(&nf(inner)[0]).join("."))? {
            Tgt::Const(d2) if lw.p.defs[d2].kw == "static" => d2,
            _ => return None,
        };
    }
    None
}

fn static_atomic_kind(lw: &Lw, di: usize) -> Option<String> {
    let Src::Named(tn, _, _) = from_v(&lw.p.defs[di].ret, &std::collections::HashSet::new()) else { return None };
    atomic_kind(&tn).map(|_| tn)
}

/// `static` のアトミックのメソッド呼び出し (`NAME.fetch_add(..)` など)。大域領域は `+0` が初期化の旗、`+8` がセル。
/// 初期化 (`core.sync.AtomicX.new(リテラル)`) は旗が 0 のとき大域のロックの下で 1 度だけ行う。
fn static_atomic_call(lw: &mut Lw, e: &V, di: usize, meth: &str, args: &[V], line: usize) -> LR<Option<VId>> {
    let Some(tn) = static_atomic_kind(lw, di) else { return lw.err(line, "static の型が Atomic でない") };
    let Some((cell, sfx)) = atomic_kind(&tn) else { return lw.err(line, "static の型が Atomic でない") };
    let Some(addr) = static_atomic_ptr(lw, di, line)? else { return lw.err(line, "static の型が Atomic でない") };
    atomic_method(lw, e, &addr, cell, sfx, meth, args, line)
}

/// `static` のアトミックのセルの番地 (`+8`。`&NAME` の参照もここを指す)。初めてなら初期化する。Atomic の static でなければ `None`。
pub(super) fn static_atomic_ptr(lw: &mut Lw, di: usize, line: usize) -> LR<Option<VId>> {
    let name = lw.p.defs[di].name.clone();
    let Some(tn) = static_atomic_kind(lw, di) else { return Ok(None) };
    let Some((cell, _)) = atomic_kind(&tn) else { return Ok(None) };
    let init = match &lw.p.defs[di].init {
        Some(v) if nname(v) == "Call" && items(&nf(v)[1]).len() == 1 && strs(&nf(&nf(v)[0])[0]).last().map(|s| s.as_str()) == Some("new") => items(&nf(v)[1])[0].clone(),
        _ => return lw.err(line, format!("static {} の初期化が Atomic.new(値) の形でない", name)),
    };
    let g = lw.emit(Ty::Ptr(0), Op::GlobalBytes { name, size: 16 });
    let flag = atm(lw, "load", Ty::U8, "u8", vec![g], Ty::U8);
    let zero = lw.emit(Ty::U8, Op::Const(0));
    let fresh = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::U8, a: flag, b: zero });
    let (run, _) = lw.new_block(&[]);
    let (cont, _) = lw.new_block(&[]);
    lw.branch(fresh, (run, vec![]), (cont, vec![]));
    lw.cur = Some(run);
    rt_call(lw, LOCK, vec![], Ty::Unit);
    let flag2 = lw.emit(Ty::U8, Op::MemLoad { p: g, off: 0 });
    let z2 = lw.emit(Ty::U8, Op::Const(0));
    let fresh2 = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::U8, a: flag2, b: z2 });
    let (set, _) = lw.new_block(&[]);
    let (done, _) = lw.new_block(&[]);
    lw.branch(fresh2, (set, vec![]), (done, vec![]));
    lw.cur = Some(set);
    let iv = match (nname(&init), nf(&init).first().map(|x| crate::check::st(x))) {
        ("Lit", Some(k)) if k == "int" && cell.is_int() => {
            let Some(n) = super::parse_int(&nf(&init)[1]).filter(|n| cell.in_range(*n)) else {
                return lw.err(line, "static のアトミックの初期値の整数が読めない・範囲外");
            };
            lw.emit(cell, Op::Const(n))
        }
        ("Lit", Some(k)) if k == "bool" && cell == Ty::U8 => lw.emit(Ty::U8, Op::Const(matches!(nf(&init)[1], V::B(true)) as i128)),
        _ => return lw.err(line, "static のアトミックの初期値は整数か bool のリテラルだけ対象"),
    };
    lw.emit(Ty::Unit, Op::MemStore { ty: cell, p: g, off: 8, v: iv });
    let one = lw.emit(Ty::U8, Op::Const(1));
    atm(lw, "store", Ty::U8, "u8", vec![g, one], Ty::Unit);
    lw.goto(done, vec![]);
    lw.cur = Some(done);
    rt_call(lw, UNLOCK, vec![], Ty::Unit);
    lw.goto(cont, vec![]);
    lw.cur = Some(cont);
    let off = lw.emit(Ty::Usize, Op::Const(8));
    Ok(Some(lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off })))
}

/// `let m = std.sync.Mutex.new(v)` (局所の Mutex)。フレームの `[旗 8][値 +8 / +VAL_AGG][mutex +16]` のブロック (static と同じ並び) へ
/// 値を置き mutex を初期化する。`m` は値を持たない局所 (`Kind::Mutex`) で、使えるのは `m.lock()` の受け手だけ
/// (返す・構造体へ入れる・`&m` を渡す・スレッドへ渡す形は値が無いので下ろせず E9040)。ブロックは関数の寿命なので番地がぶら下がらず、
/// `Drop` (`pthread_mutex_destroy`) は要らない (フレームの領域は関数を出れば消える)。`None` = この形でない。`Some(false)` = 値の式が発散した。
pub(super) fn local_mutex_let(lw: &mut Lw, name: &str, init: &V, line: usize) -> LR<Option<bool>> {
    if nname(init) != "Call" || nname(&nf(init)[0]) != "Path" || strs(&nf(&nf(init)[0])[0]).join(".") != "std.sync.Mutex.new" || items(&nf(init)[1]).len() != 1 {
        return Ok(None);
    }
    let Some(v) = lw.expr(&items(&nf(init)[1])[0])? else { return Ok(Some(false)) };
    let elem = lw.vty(v);
    let scalar = elem.is_scalar() && elem != Ty::Unit && !matches!(elem, Ty::I128 | Ty::U128);
    if !(scalar || matches!(elem, Ty::Agg(_)) && !super::coll::owns(lw, elem)) {
        return lw.err(line, "局所の Mutex の値の型は 64 ビット以下のスカラーか、所有物を持たない構造体だけ対象");
    }
    let (val_off, gsize) = if scalar { (8u32, 80u32) } else { (VAL_AGG, (VAL_AGG + crate::kir::size_of(&lw.aggs.borrow().defs, elem)).div_ceil(16) * 16) };
    let blk = super::coll::emit_alloca(lw, gsize);
    lw.emit(Ty::Unit, Op::MemStore { ty: elem, p: blk, off: val_off, v });
    let mo = lw.emit(Ty::Usize, Op::Const(MUTEX_OFF as i128));
    let mp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: blk, off: mo });
    rt_call(lw, MINIT, vec![mp], Ty::Unit);
    let u = lw.unit();
    lw.bind(name, u, Ty::Unit);
    if let Some(sl) = lw.lookup(name) {
        lw.coll.kinds.insert(sl, super::coll::Kind::Mutex { blk, elem, val_off });
    }
    Ok(Some(true))
}

/// 局所の Mutex (`Kind::Mutex`) の `m.lock()` (`call` の先頭で、コレクションの種類の振り分けより前に見る)。
pub(super) fn local_mutex_call(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    if nname(&f[0]) != "Path" || !items(&f[1]).is_empty() {
        return None;
    }
    let segs = strs(&nf(&f[0])[0]);
    if segs.len() != 2 || segs[1] != "lock" {
        return None;
    }
    let s = lw.lookup(&segs[0])?;
    let Some(super::coll::Kind::Mutex { blk, elem, val_off }) = lw.coll.kinds.get(&s).cloned() else { return None };
    Some(local_lock(lw, blk, elem, val_off, nline(e)))
}

/// 局所の Mutex の `lock()`: 値の場所を指す `&mut T` (ガード。外すのは `register_unlock`)。
fn local_lock(lw: &mut Lw, blk: VId, elem: Ty, val_off: u32, line: usize) -> LR<Option<VId>> {
    let Some(p) = Pointee::of(elem) else { return lw.err(line, "Mutex の値の型が参照の指す先になれない") };
    let mo = lw.emit(Ty::Usize, Op::Const(MUTEX_OFF as i128));
    let mp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: blk, off: mo });
    rt_call(lw, MLOCK, vec![mp], Ty::Unit);
    let off = lw.emit(Ty::Usize, Op::Const(val_off as i128));
    let vp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: blk, off });
    let r = lw.emit(Ty::Ref(true, p), Op::Bitcast { src: Ty::Ptr(0), a: vp });
    super::coll::register_unlock(lw, mp, r);
    Ok(Some(r))
}

/// `static` の `Mutex<T>` の `lock()`。値の場所を指す `&mut T` を返す。
/// `meth` は `lock` (Mutex)・`read` / `write` (RwLock。glibc の `pthread_rwlock_t` を `+16` に置く: 零で初期化済み = 静的初期化と同じ)。
fn static_lock(lw: &mut Lw, di: usize, meth: &str, line: usize) -> LR<Option<VId>> {
    let rw = meth != "lock";
    let want = if rw { "std.sync.RwLock" } else { "std.sync.Mutex" };
    let d = &lw.p.defs[di];
    let name = d.name.clone();
    let Src::Named(tn, targs, _) = from_v(&d.ret, &std::collections::HashSet::new()) else {
        return lw.err(line, format!("static {} の型が Mutex<T> でない", name));
    };
    if tn != want || targs.len() != 1 {
        return lw.err(line, format!("static {} の型が {}<T> でない", name, want));
    }
    let Some(elem) = lw.conv_t(&targs[0]) else {
        return lw.err(line, format!("static {} の Mutex の値の型 {} は段階 1 の対象外", name, super::show(&targs[0])));
    };
    let scalar = elem.is_scalar() && elem != Ty::Unit && !matches!(elem, Ty::I128 | Ty::U128);
    if !scalar && !matches!(elem, Ty::Agg(_)) {
        return lw.err(line, format!("static {} の Mutex の値の型 {} は 64 ビット以下のスカラーか構造体だけ対象", name, super::show(&targs[0])));
    }
    let Some(p) = Pointee::of(elem) else { return lw.err(line, "Mutex の値の型が参照の指す先になれない") };
    // 値の置き場所: スカラーは `+8` (従来どおり)、集成体は `+VAL_AGG` から (旗・mutex の後ろ、16 バイト境界)。
    let (val_off, gsize) = if scalar { (8u32, 80u32) } else { (VAL_AGG, (VAL_AGG + crate::kir::size_of(&lw.aggs.borrow().defs, elem)).div_ceil(16) * 16) };
    // 初期化の式 `std.sync.Mutex.new(init)` の `init`。
    let init = match &d.init {
        Some(v) if nname(v) == "Call" && strs(&nf(&nf(v)[0])[0]).join(".") == format!("{}.new", want) && items(&nf(v)[1]).len() == 1 => items(&nf(v)[1])[0].clone(),
        _ => return lw.err(line, format!("static {} の初期化が std.sync.Mutex.new(値) の形でない", name)),
    };
    let g = lw.emit(Ty::Ptr(0), Op::GlobalBytes { name: name.clone(), size: gsize });
    // 初期化済みなら (旗の読みはアトミック) 大域のロックを取らずに進む。初期化の判定は大域のロックの下 (実スレッドで 2 重に初期化しない)。
    let f0 = atm(lw, "load", Ty::U8, "u8", vec![g], Ty::U8);
    let z0 = lw.emit(Ty::U8, Op::Const(0));
    let fresh0 = lw.emit(Ty::Bool, Op::Cmp { cc: crate::kir::Cc::Eq, ty: Ty::U8, a: f0, b: z0 });
    let (slow, _) = lw.new_block(&[]);
    let (skip, _) = lw.new_block(&[]);
    lw.branch(fresh0, (slow, vec![]), (skip, vec![]));
    lw.cur = Some(slow);
    rt_call(lw, LOCK, vec![], Ty::Unit);
    let flag = lw.emit(Ty::U8, Op::MemLoad { p: g, off: 0 });
    let zero = lw.emit(Ty::U8, Op::Const(0));
    let fresh = lw.emit(Ty::Bool, Op::Cmp { cc: crate::kir::Cc::Eq, ty: Ty::U8, a: flag, b: zero });
    let (run, _) = lw.new_block(&[]);
    let (cont, _) = lw.new_block(&[]);
    lw.branch(fresh, (run, vec![]), (cont, vec![]));
    lw.cur = Some(run);
    // static の初期化の式は型表に載らないので、整数・bool のリテラルだけを直接読む。
    let iv = match (nname(&init), nf(&init).first().map(|x| crate::check::st(x))) {
        ("Lit", Some(k)) if scalar && k == "int" && elem.is_int() => {
            let Some(n) = super::parse_int(&nf(&init)[1]).filter(|n| elem.in_range(*n)) else {
                return lw.err(line, "static の Mutex の初期値の整数が読めない・範囲外");
            };
            lw.emit(elem, Op::Const(n))
        }
        ("Lit", Some(k)) if scalar && k == "bool" && elem == Ty::Bool => lw.emit(Ty::Bool, Op::Const(matches!(nf(&init)[1], V::B(true)) as i128)),
        // 集成体: 引数なしの `const fn` の呼び出し `path()` (戻り値の型は Mutex の値の型)。
        ("Call", _) if !scalar && items(&nf(&init)[1]).is_empty() => {
            let cname = strs(&nf(&nf(&init)[0])[0]).join(".");
            let Some(ci) = lw.p.defs.iter().position(|d| d.kw == "fn" && d.name == cname && d.params.is_empty() && d.generics.is_empty()) else {
                return lw.err(line, format!("static {} の初期化の関数 {} が見つからない", name, cname));
            };
            match lw.call_def(&init, ci, &[], line)? {
                Some(v) if lw.vty(v) == elem => v,
                _ => return lw.err(line, format!("static {} の初期化の関数の戻り値の型が Mutex の値の型と合わない", name)),
            }
        }
        _ => return lw.err(line, "static の Mutex の初期値は整数・bool のリテラルか、集成体なら引数なしの const fn の呼び出しだけ対象"),
    };
    lw.emit(Ty::Unit, Op::MemStore { ty: elem, p: g, off: val_off, v: iv });
    let mo = lw.emit(Ty::Usize, Op::Const(MUTEX_OFF as i128));
    let mp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off: mo });
    rt_call(lw, MINIT, vec![mp], Ty::Unit);
    let one = lw.emit(Ty::U8, Op::Const(1));
    atm(lw, "store", Ty::U8, "u8", vec![g, one], Ty::Unit);
    lw.goto(cont, vec![]);
    lw.cur = Some(cont);
    rt_call(lw, UNLOCK, vec![], Ty::Unit);
    lw.goto(skip, vec![]);
    lw.cur = Some(skip);
    let mo = lw.emit(Ty::Usize, Op::Const(MUTEX_OFF as i128));
    let mp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off: mo });
    if rw {
        let f = match meth {
            "read" => RWRD,
            _ => RWWR,
        };
        rt_call(lw, f, vec![mp], Ty::Unit);
        let off = lw.emit(Ty::Usize, Op::Const(val_off as i128));
        let vp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off });
        let r = lw.emit(Ty::Ref(true, p), Op::Bitcast { src: Ty::Ptr(0), a: vp });
        super::coll::register_unlock_kind(lw, mp, r, true);
        return Ok(Some(r));
    }
    // 実スレッドの相互排他: 値ごとの futex 型の 32 ビットの語 (0 空き・1 持たれている・2 待ちがいる)。ガードの寿命 (外す時点) は
    // `coll::register_unlock` が決める (4.4): 束縛された変数のスコープの終わり・`core.mem.drop(g)`、束縛されない一時なら文の終わり。
    // 協調実行では何もしない。
    rt_call(lw, MLOCK, vec![mp], Ty::Unit);
    let off = lw.emit(Ty::Usize, Op::Const(val_off as i128));
    let vp = lw.emit(Ty::Ptr(0), Op::PtrAdd { p: g, off });
    let r = lw.emit(Ty::Ref(true, p), Op::Bitcast { src: Ty::Ptr(0), a: vp });
    super::coll::register_unlock(lw, mp, r);
    Ok(Some(r))
}

/// 全関数を下ろした後に、呼ばれた `ksn.atm.*` の補助関数を作って足す。
/// kir_exec では素の読み書き (木走査の atomic と同じく順序は無視)、LLVM では `thread_override` が実アトミックに差し替える。
pub(super) fn finish(ok: &mut Vec<(Func, BTreeSet<String>)>) {
    let mut names: Vec<String> = ok.iter().flat_map(|(_, cs)| cs.iter().cloned()).filter(|c| c.starts_with("ksn.atm.")).collect();
    names.sort();
    names.dedup();
    for name in names {
        if let Some(f) = atm_fn(&name) {
            ok.push((crate::kir_axioms::stamp(f), BTreeSet::new()));
        }
    }
    // 単調時計と sleep (KIR の本体は `TimeNowNs` を使う。LLVM では `ksn_rt_sys_now_ns` / `ksn_rt_sys_sleep_ms` に差し替える)。
    let used = |n: &str| ok.iter().any(|(_, cs)| cs.contains(n));
    let (want_mono, want_sleep) = (used(MONO), used(SLEEP));
    if want_mono || want_sleep {
        let mut b = Fb::new(&[]);
        let t = b.emit(Ty::I64, Op::TimeNowNs { mono: true });
        let u = b.emit(Ty::U64, Op::Conv { src: Ty::I64, a: t });
        b.term(Term::Ret(u));
        let mut f = b.build(MONO, &[], Ty::U64);
        f.uses = vec![crate::effects::TIME_MONO.to_string()];
        ok.push((f, BTreeSet::new()));
    }
    if want_sleep {
        let mut b = Fb::new(&[Ty::U64]);
        let now = b.emit(Ty::U64, Op::Call { callee: MONO.to_string(), args: vec![] });
        let k = b.c(Ty::U64, 1_000_000);
        let d = b.emit(Ty::U64, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: 0, b: k });
        let end = b.emit(Ty::U64, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a: now, b: d });
        let (hd, _) = b.block(&[]);
        let (done, _) = b.block(&[]);
        b.goto(hd, vec![]);
        b.at(hd);
        let n2 = b.emit(Ty::U64, Op::Call { callee: MONO.to_string(), args: vec![] });
        let lt = b.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::U64, a: n2, b: end });
        b.br_if(lt, hd, done);
        b.at(done);
        let u = b.emit(Ty::Unit, Op::Const(0));
        b.term(Term::Ret(u));
        let mut f = b.build(SLEEP, &[], Ty::Unit);
        f.uses = vec![crate::effects::TIME_MONO.to_string()];
        ok.push((f, BTreeSet::from([MONO.to_string()])));
    }
}

/// `ksn.atm.<op>.<cell>` の KIR の本体 (協調実行では素の読み書きでよい)。
fn atm_fn(name: &str) -> Option<Func> {
    let rest = name.strip_prefix("ksn.atm.")?;
    let (op, sfx) = rest.split_once('.')?;
    let cell = match sfx {
        "u8" => Ty::U8,
        "u64" => Ty::U64,
        "usize" => Ty::Usize,
        _ => return None,
    };
    match op {
        "load" => {
            let mut b = Fb::new(&[Ty::Ptr(0)]);
            let v = b.load(cell, 0, 0);
            b.term(Term::Ret(v));
            Some(b.build(name, &[], cell))
        }
        "store" => {
            let mut b = Fb::new(&[Ty::Ptr(0), cell]);
            b.store(cell, 0, 0, 1);
            let u = b.emit(Ty::Unit, Op::Const(0));
            b.term(Term::Ret(u));
            Some(b.build(name, &[], Ty::Unit))
        }
        "swap" => {
            let mut b = Fb::new(&[Ty::Ptr(0), cell]);
            let old = b.load(cell, 0, 0);
            b.store(cell, 0, 0, 1);
            b.term(Term::Ret(old));
            Some(b.build(name, &[], cell))
        }
        "add" => {
            let mut b = Fb::new(&[Ty::Ptr(0), cell]);
            let old = b.load(cell, 0, 0);
            let nv = b.emit(cell, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a: old, b: 1 });
            b.store(cell, 0, 0, nv);
            b.term(Term::Ret(old));
            Some(b.build(name, &[], cell))
        }
        "cas" => {
            let mut b = Fb::new(&[Ty::Ptr(0), cell, cell]);
            let old = b.load(cell, 0, 0);
            let eq = b.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: cell, a: old, b: 1 });
            let (yes, _) = b.block(&[]);
            let (no, _) = b.block(&[]);
            b.br_if(eq, yes, no);
            b.at(yes);
            b.store(cell, 0, 0, 2);
            b.goto(no, vec![]);
            b.at(no);
            b.term(Term::Ret(old));
            Some(b.build(name, &[], cell))
        }
        _ => None,
    }
}
