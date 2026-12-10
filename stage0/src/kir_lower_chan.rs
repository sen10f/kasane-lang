//! `std.sync.channel` / `Sender<T>` / `Receiver<T>` の KIR 下ろし (設計_KIR.md 22 章)。
//!
//! 木走査 (`natives.rs` の `std.sync.channel`、`native_method` の `Chan`) と同じ意味:
//! - 容量 (0 は 1) を超える `send` は、`recv` が空きを作るか受信側が全部落ちるまで待つ (保留のスレッドを走らせ、走らせるものが無ければ deadlock の panic)。受信側が 0 本なら `send` は `Err(SendError { value })`。
//! - `recv`: キューが空でなければ先頭を取る。空で、送信側が 0 本なら `Err(RecvError { code: 0 })`。空で送信側が生きていれば、
//!   保留中のスレッドを生成順に 1 本走らせて (`ksn.thr.run_one`) やり直し、走らせるものが無ければ deadlock の panic (interp.rs の文言)。
//! - 端の `clone` は同じチャネルの端を 1 本増やし、端が落ちる (スコープの終わり・関数の引数・スレッド終了で取り込み値が落ちる) と減る。
//!
//! 表現: 端 `Sender<T>` / `Receiver<T>` は `{ state: ptr }` (8 バイト)。状態はヒープの 48 バイト
//! `{ buf: ptr @0, head: usize @8, len: usize @16, cap: usize @24, senders: usize @32, receivers: usize @40 }`。
//! キューは `buf[head..len]` (要素は 8 バイトの枠に 1 つ。`len == cap` で `cap*2+4` に伸ばす)。
//! 端は「所有物を持つ型」で、落とす (`drop_end`) と本数を 1 減らし、両方が 0 になったら `buf` と状態を解放する。
//! 要素の型 `T` は 64 ビット以下のスカラー。

use crate::check::{items, nf, nlineno as nline, nname, strs};
use crate::kir::{Aop, Cc, Mode, Op, Pay, Pointee, Term, Ty, VId};
use crate::parser::V;

use super::fb::Fb;
use super::thread_lower::{rt_call, HAS_PENDING, RUN_ONE};
use crate::kir::{BoolOp, Func};
use std::collections::BTreeSet;
use super::{Lw, LR};

const STATE: i128 = 184;
/// チャネルごとのロックと待ち (ネイティブ。`kir_llvm.rs` の `ksn.chan.rt.*`)。状態の `+48` に `pthread_mutex_t` (40 バイト)、`+88` に
/// `pthread_cond_t` (48 バイト)、`+136` に待っている数、`+144` に起こしの札の数。実行器 (協調実行) では何もしない (`wait` は保留のスレッドを 1 本走らせる)。
const CINIT: &str = "ksn.chan.rt.init";
const CLOCK: &str = "ksn.chan.rt.lock";
/// 起こさずに外す / 待っている 1 本だけ起こして外す / 待っている全員を起こして外す。
const CUNLOCK: &str = "ksn.chan.rt.unlock";
const CUNLOCK1: &str = "ksn.chan.rt.unlock1";
const CUNLOCKALL: &str = "ksn.chan.rt.unlockall";
const CWAIT: &str = "ksn.chan.rt.wait";
/// 満杯の `send` の待ち (待ちの本体は `wait` と同じで、全員待ちの panic の文言だけ違う) と、空きを作った `recv` のあとの解放
/// (待っている送り手がいれば全員を起こす。いなければ `unlock` と同じ)。
const CWAITS: &str = "ksn.chan.rt.waitsend";
const CUNLOCKR: &str = "ksn.chan.rt.unlockrecv";
/// 補助の関数: `grow(state)` は `cap*2+4` 要素に伸ばす、`free(state)` は `buf` と状態を解放する。`alloc` の効果は端の側 (`channel` の
/// `uses [alloc]`) が持つので、呼び出し側の効果の包含は見ない (kir.rs の検査)。
const GROW: &str = "ksn.chan.grow";
const FREE: &str = "ksn.chan.free";
const BUF: u32 = 0;
const HEAD: u32 = 8;
const LEN: u32 = 16;
const CAPF: u32 = 24;
const SENDERS: u32 = 32;
const RECEIVERS: u32 = 40;
/// 容量 (`channel` の引数。0 は 1)。待っている送り手の数 (ロックの下)。
const LIMIT: u32 = 152;
const SWAIT: u32 = 160;
/// 協調実行だけ: いま `recv` で止まっている枠の数 (満杯の `send` が容量を超えて続ける根拠)。
const RWAITC: u32 = 168;
/// ネイティブの待ちの登録の通し番号 (`kir_llvm.rs` の `ksn.chan.rt.wait`・`waitsend`。ロックの下)。
const ENQ: u32 = 176;

fn us(lw: &mut Lw, n: i128) -> VId {
    lw.emit(Ty::Usize, Op::Const(n))
}

fn add(lw: &mut Lw, a: VId, b: VId) -> VId {
    lw.emit(Ty::Usize, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a, b })
}

/// 状態の読み書きを担う補助の関数 (origin = rt)。利用者の関数は `call` だけにする (型なしの記憶域の命令を置かない)。
const DEC_S: &str = "ksn.chan.dec.s";
const DEC_R: &str = "ksn.chan.dec.r";
const INC_S: &str = "ksn.chan.inc.s";
const INC_R: &str = "ksn.chan.inc.r";
const HEADF: &str = "ksn.chan.head";
const LENF: &str = "ksn.chan.len";
const CLOSEQ: &str = "ksn.chan.closeq";
const NEWF: &str = "ksn.chan.new";

/// 要素の型ごとの補助の種類。名前は `ksn.chan.<種類>.<要素の型>`。
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Send,
    Recv,
    Slot,
    /// `ksn.box.new.<T>(v) -> box<T>` (`Box.new`)。`rty` は箱の型 (集成体 `{ptr#One(T)}`。値で返すので、ptr で返すと実行器の漏れの検査が戻り値の根に数えない)、`stride` は中身の大きさ。
    BoxNew,
}

#[derive(Clone)]
struct Spec {
    kind: Kind,
    elem: Ty,
    rty: Ty,
    /// `BoxNew` の箱の ptr の欄の型 (`ptr#One(T)`)。それ以外は使わない。
    pty: Ty,
    stride: i128,
}

thread_local! {
    /// 呼び出しの場所が登録した、要素の型ごとの補助 (名前 → 仕様)。`finish` が呼ばれたものだけ作る (名前は要素の型で決まるので、前の下ろしの残りは上書きされる)。
    static SPECS: std::cell::RefCell<std::collections::BTreeMap<String, Spec>> = Default::default();
}

fn call(lw: &mut Lw, name: &str, args: Vec<VId>, ret: Ty) -> VId {
    rt_call(lw, name, args, ret)
}

/// 要素の型 `elem` の補助 (`kind`) を登録して名前を返す。`rty` は結果の型 (`send`・`recv`)。
fn reg(lw: &mut Lw, kind: Kind, elem: Ty, rty: Ty) -> String {
    let tag: String = format!("{:?}", elem).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let k = match kind {
        Kind::Send => "send",
        Kind::Recv => "recv",
        Kind::Slot => "slot",
        Kind::BoxNew => "new",
    };
    let name = if kind == Kind::BoxNew { format!("ksn.box.{k}.{tag}") } else { format!("ksn.chan.{k}.{tag}") };
    let stride = stride_of(lw, elem);
    SPECS.with(|m| m.borrow_mut().insert(name.clone(), Spec { kind, elem, rty, pty: Ty::Ptr(0), stride }));
    name
}

/// `Box.new` の補助 (中身 `elem` の箱。`pty` は箱の ptr の欄の型) を登録して名前を返す。
pub(super) fn reg_box_new(lw: &mut Lw, elem: Ty, pty: Ty, boxty: Ty) -> String {
    let sz = match elem {
        Ty::Agg(i) => lw.aggs.borrow().defs[i as usize].size as i128,
        _ => 8,
    };
    let name = reg(lw, Kind::BoxNew, elem, pty);
    SPECS.with(|m| m.borrow_mut().get_mut(&name).map(|s| {
        s.stride = sz.max(1);
        s.rty = boxty;
        s.pty = pty;
    }));
    name
}

/// 要素の枠の幅 (8 の倍数に切り上げ)。スカラーは 8 のまま。
fn stride_of(lw: &Lw, elem: Ty) -> i128 {
    let sz = match elem {
        Ty::Agg(i) => lw.aggs.borrow().defs[i as usize].size as i128,
        _ => 8,
    };
    (sz.max(1) + 7) / 8 * 8
}

fn cmp_eq0(lw: &mut Lw, v: VId) -> VId {
    let z = us(lw, 0);
    lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: v, b: z })
}

/// 端 `v` (`Sender` なら `sender`) を落とす: 本数を 1 減らし、両方 0 なら `buf` と状態を解放する。
/// 状態の読み書きは補助の関数 (origin = rt。`ksn.chan.dec.*`・`head`・`len`・`slot.<T>`) に出し、利用者の関数には型なしの記憶域の命令を置かない。
pub(crate) fn drop_end(lw: &mut Lw, v: VId, sender: bool, elem: Ty) {
    let st = lw.emit(Ty::Ptr(0), Op::Field { a: v, off: 0 });
    // 本数を変えたので待っている受け手を起こす (補助の中で)。0 になったなら誰も状態に触れないので、ロックを外してから解放する。
    let z = call(lw, if sender { DEC_S } else { DEC_R }, vec![st], Ty::Bool);
    let (free, _) = lw.new_block(&[]);
    let (join, _) = lw.new_block(&[]);
    lw.branch(z, (free, vec![]), (join, vec![]));
    lw.cur = Some(free);
    // 残った要素 (`buf[head..len]`) が所有物を持つなら、1 つずつ解放してから。
    if super::coll::owns_heap_pub(lw, elem) {
        let head = call(lw, HEADF, vec![st], Ty::Usize);
        let len = call(lw, LENF, vec![st], Ty::Usize);
        let slot_fn = reg(lw, Kind::Slot, elem, Ty::Unit);
        let (hd, hp) = lw.new_block(&[Ty::Usize]);
        let (body, _) = lw.new_block(&[]);
        let (exit, _) = lw.new_block(&[]);
        lw.goto(hd, vec![head]);
        lw.cur = Some(hd);
        let i = hp[0];
        let c = lw.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: i, b: len });
        lw.branch(c, (body, vec![]), (exit, vec![]));
        lw.cur = Some(body);
        let x = call(lw, &slot_fn, vec![st, i], elem);
        super::coll::drop_value(lw, x, elem);
        let one = us(lw, 1);
        let i1 = add(lw, i, one);
        lw.goto(hd, vec![i1]);
        lw.cur = Some(exit);
    }
    call(lw, FREE, vec![st], Ty::Unit);
    lw.goto(join, vec![]);
    lw.cur = Some(join);
}

/// 端の型 (`Agg`) と、その要素の型・送り手か。
fn end_info(lw: &Lw, t: Ty) -> Option<(Ty, bool, Ty)> {
    let aggs = lw.aggs.borrow();
    let sender = aggs.chan_kind(t)?;
    let Ty::Agg(i) = t else { return None };
    Some((t, sender, *aggs.chan_elem.get(&i)?))
}

/// パスの呼び出し (`std.sync.channel::<T, A>(..)`、`tx.send(v)`、`rx.recv()`、`tx.clone()`)。対象外なら `None`。
pub(super) fn chan_call(lw: &mut Lw, e: &V) -> Option<LR<Option<VId>>> {
    let f = nf(e);
    if nname(&f[0]) != "Path" {
        return None;
    }
    let segs = strs(&nf(&f[0])[0]);
    let args = items(&f[1]).to_vec();
    let line = nline(e);
    if segs.join(".") == "std.sync.channel" {
        return Some(channel(lw, e, &args, line));
    }
    if segs.len() != 2 {
        return None;
    }
    let s = lw.lookup(&segs[0])?;
    // 受け手: 端の値の局所か、端への参照 (`&Sender<T>`)。
    let (end_t, via_ref) = match lw.slots[s].1 {
        Ty::Agg(_) => (lw.slots[s].1, false),
        Ty::Ref(_, Pointee::Agg(i)) => (Ty::Agg(i), true),
        _ => return None,
    };
    let (_, sender, elem) = end_info(lw, end_t)?;
    let meth = segs[1].as_str();
    let supported = match meth {
        "send" => sender && args.len() == 1,
        "recv" => !sender && args.is_empty(),
        "clone" => args.is_empty(),
        "close" => !sender && args.is_empty() && !via_ref,
        _ => false,
    };
    if !supported {
        return Some(lw.err(line, format!("チャネルの端のメソッド {} は段階 1 の対象外 (send / recv / clone / Receiver.close だけ)", meth)));
    }
    if meth == "close" {
        // 受け手を消費する (局所の印を下ろす)。ほかに受信側があるか、キューが空なら端を畳んで `Ok(())`、残りがあれば端をそのまま `Err` で返す。
        let end = super::coll::path_read(lw, s);
        lw.own_emit(&segs[0], s, crate::kir::OwnKind::Consume);
        return Some(close_end(lw, e, end, end_t, line));
    }
    let end = if via_ref {
        let r = lw.read_slot(s);
        lw.emit(end_t, Op::Load(r))
    } else {
        lw.read_slot(s)
    };
    let st = lw.emit(Ty::Ptr(0), Op::Field { a: end, off: 0 });
    Some(match meth {
        "send" => send(lw, e, st, elem, &args[0], line),
        "recv" => recv(lw, e, st, elem, line),
        _ => {
            call(lw, if sender { INC_S } else { INC_R }, vec![st], Ty::Unit);
            Ok(Some(lw.emit(end_t, Op::Make { variant: None, fields: vec![st] })))
        }
    })
}

fn close_end(lw: &mut Lw, e: &V, end: VId, end_t: Ty, line: usize) -> LR<Option<VId>> {
    let rty = lw.ty_of(e)?;
    let Ty::Res(_, Pay::Agg(back)) = rty else { return lw.err(line, "Receiver.close の結果の型が Result<(), Receiver<T>> でない") };
    if Ty::Agg(back) != end_t {
        return lw.err(line, "Receiver.close の結果の型が Result<(), Receiver<T>> でない");
    }
    let elem = end_info(lw, end_t).map(|x| x.2).unwrap_or(Ty::U8);
    let st = lw.emit(Ty::Ptr(0), Op::Field { a: end, off: 0 });
    let (fin, fp) = lw.new_block(&[rty]);
    // ロックを取り、ほかに受信側があるかキューが空かを見る (ロックは持ったまま返る)。
    let shut_c = call(lw, CLOSEQ, vec![st], Ty::Bool);
    let (shut, _) = lw.new_block(&[]);
    let (keep, _) = lw.new_block(&[]);
    lw.branch(shut_c, (shut, vec![]), (keep, vec![]));
    lw.cur = Some(shut);
    rt_call(lw, CUNLOCKALL, vec![st], Ty::Unit);
    drop_end(lw, end, false, elem);
    let u = lw.unit();
    let ok = lw.emit(rty, Op::Ok(u));
    lw.goto(fin, vec![ok]);
    lw.cur = Some(keep);
    rt_call(lw, CUNLOCK, vec![st], Ty::Unit);
    let er = lw.emit(rty, Op::Err(end));
    lw.goto(fin, vec![er]);
    lw.cur = Some(fin);
    Ok(Some(fp[0]))
}

fn channel(lw: &mut Lw, e: &V, args: &[V], line: usize) -> LR<Option<VId>> {
    if args.len() != 2 {
        return lw.err(line, "std.sync.channel の引数は 2 個のはず");
    }
    let rty = lw.ty_of(e)?;
    let Ty::Res(Pay::Agg(tup), _) = rty else { return lw.err(line, "std.sync.channel の結果の型が (Sender, Receiver) の組でない") };
    let fields: Vec<Ty> = match &lw.aggs.borrow().defs[tup as usize].kind {
        crate::kir::AggKind::Tuple(fs) => fs.iter().map(|f| f.ty).collect(),
        _ => vec![],
    };
    if fields.len() != 2 {
        return lw.err(line, "std.sync.channel の結果の型が (Sender, Receiver) の組でない");
    }
    // アロケータは KIR では使わない。容量 0 は 1 として扱う。
    let Some(cap) = lw.expr(&args[1])? else { return Ok(None) };
    let cap0 = cmp_eq0(lw, cap);
    let (lim_blk, lp) = lw.new_block(&[Ty::Usize]);
    let (zero_blk, _) = lw.new_block(&[]);
    let (keep_blk, _) = lw.new_block(&[]);
    lw.branch(cap0, (zero_blk, vec![]), (keep_blk, vec![]));
    lw.cur = Some(zero_blk);
    let one0 = us(lw, 1);
    lw.goto(lim_blk, vec![one0]);
    lw.cur = Some(keep_blk);
    lw.goto(lim_blk, vec![cap]);
    lw.cur = Some(lim_blk);
    let limit = lp[0];
    let st = call(lw, NEWF, vec![limit], Ty::Ptr(0));
    let tx = lw.emit(fields[0], Op::Make { variant: None, fields: vec![st] });
    let rx = lw.emit(fields[1], Op::Make { variant: None, fields: vec![st] });
    let pair = lw.emit(Ty::Agg(tup), Op::Make { variant: None, fields: vec![tx, rx] });
    Ok(Some(lw.emit(rty, Op::Ok(pair))))
}

fn send(lw: &mut Lw, e: &V, st: VId, elem: Ty, arg: &V, line: usize) -> LR<Option<VId>> {
    let rty = lw.ty_of(e)?;
    let Ty::Res(_, Pay::Agg(_)) = rty else { return lw.err(line, "send の結果の型が Result<(), SendError<T>> でない") };
    let Some(v) = lw.expr(arg)? else { return Ok(None) };
    if lw.vty(v) != elem {
        return lw.err(line, "send の引数の型が要素の型と違う");
    }
    let name = reg(lw, Kind::Send, elem, rty);
    Ok(Some(call(lw, &name, vec![st, v], rty)))
}

fn recv(lw: &mut Lw, e: &V, st: VId, elem: Ty, line: usize) -> LR<Option<VId>> {
    let rty = lw.ty_of(e)?;
    let Ty::Res(okp, Pay::Agg(_)) = rty else { return lw.err(line, "recv の結果の型が Result<T, RecvError> でない") };
    if okp.ty() != elem {
        return lw.err(line, "recv の結果の型が要素の型と違う");
    }
    let name = reg(lw, Kind::Recv, elem, rty);
    Ok(Some(call(lw, &name, vec![st], rty)))
}

/// 補助の関数の組み立て (`Fb` に呼び先の集合を添えたもの)。
struct H {
    b: Fb,
    cs: BTreeSet<String>,
}

impl H {
    fn new(params: &[Ty]) -> H {
        H { b: Fb::new(params), cs: BTreeSet::new() }
    }
    fn call(&mut self, name: &str, args: Vec<VId>, ret: Ty) -> VId {
        self.cs.insert(name.to_string());
        self.b.emit(ret, Op::Call { callee: name.to_string(), args })
    }
    fn rt(&mut self, name: &str, st: VId) {
        self.call(name, vec![st], Ty::Unit);
    }
    fn ld(&mut self, st: VId, off: u32) -> VId {
        self.b.load(Ty::Usize, st, off as i128)
    }
    /// 待ちの前の回転がロックなしで読む欄は、原子的な release の書き込み (`kir_llvm.rs` の `ksn.chan.rt.st*`)。
    fn put(&mut self, st: VId, off: u32, v: VId) {
        if matches!(off, HEAD | LEN | SENDERS | RECEIVERS) {
            self.call(&format!("ksn.chan.rt.st{off}"), vec![st, v], Ty::Unit);
        } else {
            self.b.store(Ty::Usize, st, off as i128, v);
        }
    }
    fn us(&mut self, n: i128) -> VId {
        self.b.c(Ty::Usize, n)
    }
    fn eq0(&mut self, v: VId) -> VId {
        let z = self.us(0);
        self.b.cmp(Cc::Eq, v, z)
    }
    fn br(&mut self, c: VId, t: (usize, Vec<VId>), e: (usize, Vec<VId>)) {
        self.b.term(Term::BrIf(c, t, e));
    }
    fn slot_load(&mut self, slot: VId, elem: Ty) -> VId {
        match elem {
            Ty::Agg(i) => {
                let r = self.b.emit(Ty::Ref(true, Pointee::Agg(i)), Op::Bitcast { src: Ty::Ptr(0), a: slot });
                self.b.emit(elem, Op::Load(r))
            }
            _ => self.b.load(elem, slot, 0),
        }
    }
    fn slot_store(&mut self, slot: VId, elem: Ty, v: VId) {
        match elem {
            Ty::Agg(i) => {
                let r = self.b.emit(Ty::Ref(true, Pointee::Agg(i)), Op::Bitcast { src: Ty::Ptr(0), a: slot });
                self.b.emit(Ty::Unit, Op::Store { ptr: r, val: v });
            }
            _ => self.b.store(elem, slot, 0, v),
        }
    }
    fn done(self, name: &str, ret: Ty, uses: &[&str]) -> (Func, BTreeSet<String>) {
        (self.b.build(name, uses, ret), self.cs)
    }
}

/// 端の本数を 1 増やす (`dec` でなければ) / 1 減らして「両方 0 か」を返す補助 (ロックの中で。減らす側は待っている受け手を起こしてロックを外す)。
fn build_count(name: &str, off: u32, dec: bool) -> (Func, BTreeSet<String>) {
    let mut h = H::new(&[Ty::Ptr(0)]);
    let st = 0;
    h.rt(CLOCK, st);
    let n = h.ld(st, off);
    let one = h.us(1);
    let n1 = if dec { h.b.sub(n, one) } else { h.b.add(n, one) };
    h.put(st, off, n1);
    if !dec {
        h.rt(CUNLOCK, st);
        let u = h.b.c(Ty::Unit, 0);
        h.b.term(Term::Ret(u));
        return h.done(name, Ty::Unit, &[]);
    }
    let s = h.ld(st, SENDERS);
    let r = h.ld(st, RECEIVERS);
    let sum = h.b.add(s, r);
    let z = h.eq0(sum);
    h.rt(CUNLOCKALL, st);
    h.b.term(Term::Ret(z));
    h.done(name, Ty::Bool, &[])
}

/// 要素 1 つの読み (`slot.<T>(st, i)`)・送り (`send.<T>(st, v)`)・受け (`recv.<T>(st)`)。
fn build_elem(name: &str, sp: &Spec) -> (Func, BTreeSet<String>) {
    match sp.kind {
        Kind::Slot => {
            let mut h = H::new(&[Ty::Ptr(0), Ty::Usize]);
            let buf = h.b.load(Ty::Ptr(0), 0, BUF as i128);
            let sz = h.us(sp.stride);
            let o = h.b.mul(1, sz);
            let slot = h.b.padd(buf, o);
            let x = h.slot_load(slot, sp.elem);
            h.b.term(Term::Ret(x));
            h.done(name, sp.elem, &[])
        }
        Kind::Recv => build_recv(name, sp),
        Kind::Send => build_send(name, sp),
        Kind::BoxNew => {
            // 確保して中身を書き、型つきの番地 (`ptr#One(T)`) で返す。確保したばかりの記憶に値 1 つを書く (欄はすべて書かれる)。
            let Ty::Agg(i) = sp.elem else { unreachable!("typable_box_elem は集成体だけ") };
            let mut h = H::new(&[sp.elem]);
            let n = h.us(sp.stride);
            let p = h.b.emit(Ty::Ptr(0), Op::HeapAlloc(n));
            let r = h.b.emit(Ty::Ref(true, Pointee::Agg(i)), Op::Bitcast { src: Ty::Ptr(0), a: p });
            h.b.emit(Ty::Unit, Op::Store { ptr: r, val: 0 });
            let q = h.b.emit(sp.pty, Op::Bitcast { src: Ty::Ptr(0), a: p });
            let bx = h.b.emit(sp.rty, Op::Make { variant: None, fields: vec![q] });
            h.b.term(Term::Ret(bx));
            h.done(name, sp.rty, &[crate::effects::ALLOC])
        }
    }
}

fn build_recv(name: &str, sp: &Spec) -> (Func, BTreeSet<String>) {
    let (elem, rty, stride) = (sp.elem, sp.rty, sp.stride);
    let Ty::Res(_, Pay::Agg(rerr)) = rty else { unreachable!("recv の結果の型は登録のときに確かめた") };
    let mut h = H::new(&[Ty::Ptr(0)]);
    let st = 0;
    let (lp, _) = h.b.block(&[]);
    let (take, _) = h.b.block(&[]);
    let (empty, _) = h.b.block(&[]);
    let (closed, _) = h.b.block(&[]);
    let (wait, _) = h.b.block(&[]);
    h.rt(CLOCK, st);
    h.b.goto(lp, vec![]);
    h.b.at(lp);
    let head = h.ld(st, HEAD);
    let len = h.ld(st, LEN);
    let has = h.b.cmp(Cc::Lt, head, len);
    h.br(has, (take, vec![]), (empty, vec![]));
    h.b.at(take);
    let buf = h.b.load(Ty::Ptr(0), st, BUF as i128);
    let sz = h.us(stride);
    let o = h.b.mul(head, sz);
    let slot = h.b.padd(buf, o);
    let x = h.slot_load(slot, elem);
    let one = h.us(1);
    let h1 = h.b.add(head, one);
    h.put(st, HEAD, h1);
    h.rt(CUNLOCKR, st);
    let ok = h.b.emit(rty, Op::Ok(x));
    h.b.term(Term::Ret(ok));
    h.b.at(empty);
    let senders = h.ld(st, SENDERS);
    let none = h.eq0(senders);
    h.br(none, (closed, vec![]), (wait, vec![]));
    h.b.at(closed);
    h.rt(CUNLOCK, st);
    let zero = h.b.c(Ty::U8, 0);
    let re = h.b.emit(Ty::Agg(rerr), Op::Make { variant: None, fields: vec![zero] });
    let er = h.b.emit(rty, Op::Err(re));
    h.b.term(Term::Ret(er));
    h.b.at(wait);
    // 空で送り手が生きている: 協調実行では保留中のスレッドを 1 本走らせる (走らせるものが無ければ deadlock の panic)。
    // LLVM では条件変数で待つ (ロックを手放して、起こされたら取り直す)。
    h.rt(CWAIT, st);
    h.b.goto(lp, vec![]);
    h.done(name, rty, &[])
}

fn build_send(name: &str, sp: &Spec) -> (Func, BTreeSet<String>) {
    let (elem, rty, stride) = (sp.elem, sp.rty, sp.stride);
    let Ty::Res(_, Pay::Agg(serr)) = rty else { unreachable!("send の結果の型は登録のときに確かめた") };
    let mut h = H::new(&[Ty::Ptr(0), elem]);
    let (st, v) = (0, 1);
    let (sl, _) = h.b.block(&[]);
    let (cl, _) = h.b.block(&[]);
    let (chk, _) = h.b.block(&[]);
    let (wt, _) = h.b.block(&[]);
    let (open, _) = h.b.block(&[]);
    let (grow, _) = h.b.block(&[]);
    let (push, _) = h.b.block(&[]);
    let (pack, _) = h.b.block(&[]);
    let (real, _) = h.b.block(&[]);
    let (ph, pp) = h.b.block(&[Ty::Usize]);
    let (pb, _) = h.b.block(&[]);
    let (pe, _) = h.b.block(&[]);
    let (w1, _) = h.b.block(&[]);
    let (wall, _) = h.b.block(&[]);
    h.rt(CLOCK, st);
    h.b.goto(sl, vec![]);
    h.b.at(sl);
    let rc = h.ld(st, RECEIVERS);
    let closed = h.eq0(rc);
    h.br(closed, (cl, vec![]), (chk, vec![]));
    h.b.at(cl);
    h.rt(CUNLOCK, st);
    let se = h.b.emit(Ty::Agg(serr), Op::Make { variant: None, fields: vec![v] });
    let er = h.b.emit(rty, Op::Err(se));
    h.b.term(Term::Ret(er));
    h.b.at(chk);
    // 満杯 (待っている要素が容量以上) なら、空きができるか受信側が全部落ちるまで待つ。
    let head0 = h.ld(st, HEAD);
    let len0 = h.ld(st, LEN);
    let queued = h.b.sub(len0, head0);
    let limit = h.ld(st, LIMIT);
    let is_full = h.b.cmp(Cc::Ge, queued, limit);
    h.br(is_full, (wt, vec![]), (open, vec![]));
    h.b.at(wt);
    let sw = h.ld(st, SWAIT);
    let one1 = h.us(1);
    let sw1 = h.b.add(sw, one1);
    h.put(st, SWAIT, sw1);
    h.rt(CWAITS, st);
    let sw2 = h.ld(st, SWAIT);
    let sw3 = h.b.sub(sw2, one1);
    h.put(st, SWAIT, sw3);
    h.b.goto(sl, vec![]);
    h.b.at(open);
    // 満杯なら伸ばす。
    let len = h.ld(st, LEN);
    let cap = h.ld(st, CAPF);
    let full = h.b.cmp(Cc::Eq, len, cap);
    h.br(full, (grow, vec![]), (push, vec![]));
    h.b.at(grow);
    // 先頭 (`head`) がバッファの半分以上なら、伸ばさずに残りを先頭へ詰める (有界のキューのメモリを抑える。要素の型のまま読み書きする)。
    let hd0 = h.ld(st, HEAD);
    let cp0 = h.ld(st, CAPF);
    let two = h.us(2);
    let h2 = h.b.mul(hd0, two);
    let big = h.b.cmp(Cc::Ge, h2, cp0);
    let z0 = h.us(0);
    let pos = h.b.cmp(Cc::Gt, hd0, z0);
    let want = h.b.emit(Ty::Bool, Op::Bool(BoolOp::And, big, pos));
    h.br(want, (pack, vec![]), (real, vec![]));
    h.b.at(pack);
    let pbuf = h.b.load(Ty::Ptr(0), st, BUF as i128);
    let plen = h.ld(st, LEN);
    let pn = h.b.sub(plen, hd0);
    let pst = h.us(stride);
    h.b.goto(ph, vec![z0]);
    h.b.at(ph);
    let pi = pp[0];
    let pc = h.b.cmp(Cc::Lt, pi, pn);
    h.br(pc, (pb, vec![]), (pe, vec![]));
    h.b.at(pb);
    let si = h.b.add(pi, hd0);
    let so = h.b.mul(si, pst);
    let sslot = h.b.padd(pbuf, so);
    let xv = h.slot_load(sslot, elem);
    let dof = h.b.mul(pi, pst);
    let dslot = h.b.padd(pbuf, dof);
    h.slot_store(dslot, elem, xv);
    let one2 = h.us(1);
    let pi1 = h.b.add(pi, one2);
    h.b.goto(ph, vec![pi1]);
    h.b.at(pe);
    h.put(st, HEAD, z0);
    h.put(st, LEN, pn);
    h.b.goto(push, vec![]);
    h.b.at(real);
    let gs = h.us(stride);
    h.call(GROW, vec![st, gs], Ty::Unit);
    h.b.goto(push, vec![]);
    h.b.at(push);
    let len = h.ld(st, LEN);
    let buf = h.b.load(Ty::Ptr(0), st, BUF as i128);
    let eight = h.us(stride);
    let o = h.b.mul(len, eight);
    let slot = h.b.padd(buf, o);
    h.slot_store(slot, elem, v);
    let one = h.us(1);
    let l1 = h.b.add(len, one);
    h.put(st, LEN, l1);
    // 送り手が待っているなら、札の取り違えを避けて全員を起こす。
    let swn = h.ld(st, SWAIT);
    let no_sw = h.eq0(swn);
    h.br(no_sw, (w1, vec![]), (wall, vec![]));
    for (blk, rtn) in [(w1, CUNLOCK1), (wall, CUNLOCKALL)] {
        h.b.at(blk);
        h.rt(rtn, st);
        let u = h.b.c(Ty::Unit, 0);
        let ok = h.b.emit(rty, Op::Ok(u));
        h.b.term(Term::Ret(ok));
    }
    h.done(name, rty, &[])
}

/// 固定の補助 (`dec.*`・`inc.*`・`head`・`len`・`closeq`・`new`) と、登録された要素の型ごとの補助のうち呼ばれているものを作る。
fn build_state_helpers(ok: &mut Vec<(Func, BTreeSet<String>)>) {
    let called = |ok: &Vec<(Func, BTreeSet<String>)>, n: &str| ok.iter().any(|(_, cs)| cs.contains(n));
    let mut out: Vec<(Func, BTreeSet<String>)> = vec![];
    if called(ok, DEC_S) {
        out.push(build_count(DEC_S, SENDERS, true));
    }
    if called(ok, DEC_R) {
        out.push(build_count(DEC_R, RECEIVERS, true));
    }
    if called(ok, INC_S) {
        out.push(build_count(INC_S, SENDERS, false));
    }
    if called(ok, INC_R) {
        out.push(build_count(INC_R, RECEIVERS, false));
    }
    for (name, off) in [(HEADF, HEAD), (LENF, LEN)] {
        if called(ok, name) {
            let mut h = H::new(&[Ty::Ptr(0)]);
            let x = h.ld(0, off);
            h.b.term(Term::Ret(x));
            out.push(h.done(name, Ty::Usize, &[]));
        }
    }
    if called(ok, CLOSEQ) {
        // ロックを取り、ほかに受信側があるか (`receivers > 1`) キューが空かを返す。ロックは持ったまま。
        let mut h = H::new(&[Ty::Ptr(0)]);
        h.rt(CLOCK, 0);
        let rc = h.ld(0, RECEIVERS);
        let one = h.us(1);
        let many = h.b.cmp(Cc::Gt, rc, one);
        let head = h.ld(0, HEAD);
        let len = h.ld(0, LEN);
        let empty = h.b.cmp(Cc::Ge, head, len);
        let r = h.b.emit(Ty::Bool, Op::Bool(BoolOp::Or, many, empty));
        h.b.term(Term::Ret(r));
        out.push(h.done(CLOSEQ, Ty::Bool, &[]));
    }
    if called(ok, NEWF) {
        // 状態 (ヒープ `STATE` バイト) を確保して初期化する。`alloc` の効果は `std.sync.channel` の側 (`uses [alloc]`) が持つ。
        let mut h = H::new(&[Ty::Usize]);
        let n = h.us(STATE);
        let st = h.b.emit(Ty::Ptr(0), Op::HeapAlloc(n));
        let null = h.b.c(Ty::Ptr(0), 0);
        h.b.store(Ty::Ptr(0), st, BUF as i128, null);
        let z = h.us(0);
        h.put(st, LIMIT, 0);
        for off in [HEAD, LEN, CAPF, SWAIT, RWAITC, ENQ] {
            h.put(st, off, z);
        }
        let one = h.us(1);
        h.b.store(Ty::Usize, st, SENDERS as i128, one);
        h.b.store(Ty::Usize, st, RECEIVERS as i128, one);
        h.rt(CINIT, st);
        h.b.term(Term::Ret(st));
        out.push(h.done(NEWF, Ty::Ptr(0), &[crate::effects::ALLOC]));
    }
    let specs: Vec<(String, Spec)> = SPECS.with(|m| m.borrow().iter().filter(|(n, _)| called(ok, n)).map(|(n, s)| (n.clone(), s.clone())).collect());
    for (name, sp) in specs {
        out.push(build_elem(&name, &sp));
    }
    ok.extend(out);
}

/// 状態の補助 (`ksn.chan.send.<T>` など) を作る。呼び先の `ksn.chan.rt.*` をスレッドの補助 (`thread_lower::finish`) が数えるので、その前に呼ぶ。
pub(super) fn pre_finish(ok: &mut Vec<(Func, BTreeSet<String>)>) {
    build_state_helpers(ok);
}

/// 補助の関数 (`ksn.chan.grow` / `ksn.chan.free`) を、呼ばれていれば足す。
pub(super) fn finish(ok: &mut Vec<(crate::kir::Func, std::collections::BTreeSet<String>)>) {
    let called = |n: &str| ok.iter().any(|(_, cs)| cs.contains(n));
    let (want_grow, want_free) = (called(GROW), called(FREE));
    // ロックと待ちの補助 (実行器では協調実行なので何もしない。ネイティブは `kir_llvm.rs` が本体に差し替える)。
    // 待ちの補助 (wait・waitsend) は保留のスレッドを走らせるので、その効果は入口の効果の和 (生成の補助。F3c)。ほかは公理の表から付ける。
    let all = super::thread_lower::sites_uses(ok);
    let wanted_rt: Vec<&str> = [CINIT, CLOCK, CUNLOCK, CUNLOCK1, CUNLOCKALL, CWAIT, CWAITS, CUNLOCKR].into_iter().filter(|n| called(n)).collect();
    let want_st: Vec<u32> = [HEAD, LEN, SENDERS, RECEIVERS].into_iter().filter(|o| called(&format!("ksn.chan.rt.st{o}"))).collect();
    for off in want_st {
        let name = format!("ksn.chan.rt.st{off}");
        let mut b = Fb::new(&[Ty::Ptr(0), Ty::Usize]);
        b.store(Ty::Usize, 0, off as i128, 1);
        let u = b.emit(Ty::Unit, Op::Const(0));
        b.term(Term::Ret(u));
        ok.push((crate::kir_axioms::stamp(b.build(&name, &[], Ty::Unit)), BTreeSet::new()));
    }
    for name in wanted_rt {
        let mut b = Fb::new(&[Ty::Ptr(0)]);
        let mut callees = BTreeSet::new();
        if name == CWAIT || name == CWAITS {
            // 保留中のスレッドを 1 本走らせる。走らせるものが無ければ: `send` は上の枠が同じチャネルの `recv` で止まっていれば
            // 容量を 1 つ上げて続け (+168 が 0 より大きい)、そうでなければ deadlock の panic。`recv` は deadlock の panic。
            callees.insert(if name == CWAITS { HAS_PENDING } else { RUN_ONE }.to_string());
            let one = b.c(Ty::Usize, 1);
            if name == CWAIT {
                let c0 = b.load(Ty::Usize, 0, RWAITC as i128);
                let c1 = b.add(c0, one);
                b.store(Ty::Usize, 0, RWAITC as i128, c1);
            }
            let r = b.emit(Ty::Bool, Op::Call { callee: (if name == CWAITS { HAS_PENDING } else { RUN_ONE }).to_string(), args: vec![] });
            if name == CWAIT {
                let c0 = b.load(Ty::Usize, 0, RWAITC as i128);
                let c1 = b.sub(c0, one);
                b.store(Ty::Usize, 0, RWAITC as i128, c1);
            }
            let (yes, _) = b.block(&[]);
            let (dead, _) = b.block(&[]);
            if name == CWAITS {
                // 保留のスレッドがあれば、満杯でも容量を 1 つ上げて続ける (そのスレッドが受け手でも、入れ子では main に戻れないため)。
                let (g1, _) = b.block(&[]);
                b.br_if(r, g1, dead);
                b.at(g1);
                let l = b.load(Ty::Usize, 0, LIMIT as i128);
                let l1 = b.add(l, one);
                b.store(Ty::Usize, 0, LIMIT as i128, l1);
                let u = b.emit(Ty::Unit, Op::Const(0));
                b.term(Term::Ret(u));
            } else {
                b.br_if(r, yes, dead);
            }
            b.at(dead);
            if name == CWAITS {
                let rc = b.load(Ty::Usize, 0, RWAITC as i128);
                let z = b.c(Ty::Usize, 0);
                let any = b.cmp(Cc::Gt, rc, z);
                let (grow, _) = b.block(&[]);
                let (pn, _) = b.block(&[]);
                b.br_if(any, grow, pn);
                b.at(grow);
                let l = b.load(Ty::Usize, 0, LIMIT as i128);
                let l1 = b.add(l, one);
                b.store(Ty::Usize, 0, LIMIT as i128, l1);
                let u = b.emit(Ty::Unit, Op::Const(0));
                b.term(Term::Ret(u));
                b.at(pn);
            }
            b.emit(Ty::Unit, Op::Panic { msg: (if name == CWAITS { crate::interp::DEADLOCK_SEND } else { crate::interp::DEADLOCK_RECV }).to_string(), arg: None });
            b.term(Term::Unreachable);
            b.at(yes);
        }
        let u = b.emit(Ty::Unit, Op::Const(0));
        b.term(Term::Ret(u));
        let mut f = b.build(name, &[], Ty::Unit);
        if name == CWAIT || name == CWAITS {
            super::mark_gen(&f.key);
            f.uses = all.clone();
            f.may_panic = true;
        } else {
            f = crate::kir_axioms::stamp(f);
        }
        ok.push((f, callees));
    }
    if want_grow {
        let mut b = Fb::new(&[Ty::Ptr(0), Ty::Usize]);
        let cap = b.load(Ty::Usize, 0, CAPF as i128);
        let two = b.c(Ty::Usize, 2);
        let c2 = b.mul(cap, two);
        let four = b.c(Ty::Usize, 4);
        let ncap = b.add(c2, four);
        let bytes = b.mul(ncap, 1);
        let buf = b.load(Ty::Ptr(0), 0, BUF as i128);
        let nb = b.emit(Ty::Ptr(0), Op::HeapRealloc { p: buf, size: bytes });
        b.store(Ty::Ptr(0), 0, BUF as i128, nb);
        b.store(Ty::Usize, 0, CAPF as i128, ncap);
        let u = b.emit(Ty::Unit, Op::Const(0));
        b.term(Term::Ret(u));
        ok.push((crate::kir_axioms::stamp(b.build(GROW, &[], Ty::Unit)), BTreeSet::new()));
    }
    if want_free {
        let mut b = Fb::new(&[Ty::Ptr(0)]);
        let buf = b.load(Ty::Ptr(0), 0, BUF as i128);
        b.emit(Ty::Unit, Op::HeapFree(buf));
        b.emit(Ty::Unit, Op::HeapFree(0));
        let u = b.emit(Ty::Unit, Op::Const(0));
        b.term(Term::Ret(u));
        ok.push((crate::kir_axioms::stamp(b.build(FREE, &[], Ty::Unit)), BTreeSet::new()));
    }
}
