//! 検算器の借用の検算 (所有の注記・設計_所有の注記.md 5 章、決定 2026-12-11)。
//!
//! 入力は `Module` の KIR と署名の注記 (`Module::own`) だけ。前段 (`tast_rules`・`borrowck.rs`・`kir_borrowck.rs`) と `Program` を引かない。
//! 解析は `kir_borrowck.rs` の `check_func` と同じ規則 (出どころ `Loan` の前向きの不動点・`heap.free` / `realloc` / move による無効化・
//! 同じ場所の独立した借用の排他・戻り値と引数経由の書き込みの署名との照合) を、検算器の側に独立に持ったもの (設計 D7 の (a): 複製して全コーパスの一致を試験で見張る)。
//! 前段が通して検算器が拒むもの (`BORROW_MARK` つき) は処理系の不具合 (E9072)。
//!
//! 判断できない形は検算しない (誤りにしない): 注記が無い・引数の数が注記と合わない関数、戻り値の借用が値になっている形 (設計 D6 の (c))。
//! 数は `Stats` に数える。

use crate::kir::{operands, Func, Inst, Module, Op, OwnKind, OwnSig, Term, Ty, VId};
use std::collections::{BTreeSet, HashMap, HashSet};

/// 借用の検算を `verify_module` に掛けるか。
pub const ENABLED: bool = true;

/// 借用の検算の誤りの印 (`kir_lower` が下ろしの失敗の理由に載せ、`cli` が E9072 にする)。
pub const BORROW_MARK: &str = "借用の検算 (所有の注記):";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
enum Loan {
    /// 局所スロット (`alloca` / `frame.bytes`) のアドレス。
    Slot(VId),
    /// スロットが持つヒープ領域 (Vec / String の中身)。
    Buf(VId),
    /// 引数 (その借用元は呼び出し側)。
    Param(u32),
    /// 引数の指す先から読んだ値 (戻り値の領域の照合には引数と同じに使うが、引数の指す先への書き込みの出どころには数えない)。
    ParamIn(u32),
    /// 引数の指す先の、領域を持つ欄 (`freg` のキー = 欄のオフセット) から読んだ値。出どころは欄の宣言の領域。
    /// (引数, 欄のキー, 読んだ値の先頭からの欄の相対オフセット)。集成体を丸ごと読んだとき、`field` で欄ごとに分ける。
    ParamFld(u32, u32, u32),
}

type Set = BTreeSet<Loan>;

/// 欄 (葉) のオフセット → (欄の宣言の領域, 欄の終わりのオフセット)。
type Freg = HashMap<u32, (Rg, u32)>;

/// オフセット `k` を含む欄のキー (Option の中身など、欄の途中のオフセットも拾う)。
fn fld_key(m: &Freg, k: u32) -> Option<u32> {
    if m.contains_key(&k) {
        return Some(k);
    }
    m.iter().filter(|(s, (_, e))| **s <= k && k < *e).map(|(s, _)| *s).max()
}

pub struct Diag {
    pub code: &'static str,
    pub line: usize,
    pub msg: String,
}

/// ヘッダの文面から読んだ借用の情報。
struct Hdr {
    params: Vec<String>,
    ret_has_ref: bool,
    /// 戻り値の型の文面に `&` がある (`Option<&u32>` など)。
    ret_amp: bool,
    /// 各引数の借用が戻り値の領域に入るか (`flow_params` と同じ規則)。
    flows: Vec<bool>,
    lts: Vec<BTreeSet<String>>,
    /// 各引数の型の文面に現れる型引数 (`value: T` の `T`)。`&mut Self` と同じ型引数を持つ引数の借用は、呼び出しで `&mut` の指す先へ入る。
    tps: Vec<BTreeSet<String>>,
    mut_ref: Vec<bool>,
    /// 戻り値の借用が型引数 `T` だけを理由に流れてくる (戻り値の型に `&` も寿命もない: `remove` / `pop` の `Option<T>`)。
    ret_tp_only: bool,
    /// 引数の型が参照 (`&` で始まる)。
    ref_param: Vec<bool>,
    carries: Vec<bool>,
    /// 引数ごとの、参照そのものの領域 (`&'a T` の `'a`、省略なら引数ごとの新しい領域) と、中の領域 (`&mut H<'b>` の `'b`)。
    outer: Vec<Rg>,
    inner: Vec<Vec<Rg>>,
    /// 戻り値の領域 (`&'a T` / `H<'a>`)。書かれていなければ None (省略規則か、型引数経由)。
    ret_rg: Option<Rg>,
    /// 戻り値の型に別々のライフタイムが 2 つ以上あり (`Pair<'b, 'a>`)、先頭が `&'x` でない: 欄ごとの領域の対応を持たないので、戻り値への流れは検査しない (AST 側の検査に任せる)。
    ret_multi: bool,
    /// ヘッダの `'a: 'b` (a は b より長生き)。
    facts: Vec<(Rg, Rg)>,
    /// 注記の frozen の印 (共有参照で、関数の間は誰も書かない引数)。
    frozen: Vec<bool>,
}

/// 領域 (ライフタイム) の定数。領域変数は、関数の本体を解くときの制約の両端として、ヘッダの領域を指す。
#[derive(Clone, PartialEq, Eq, Debug)]
enum Rg {
    Static,
    Named(String),
    /// 省略された引数の領域 (引数の番号)。
    Elided(usize),
    /// この関数の局所 (関数を出ると終わる)。
    Local,
}


/// 制約 `sup: sub` (sup は sub より長生き)。`sups` のどれか 1 つが満たせばよい (中の領域のどれかなど)。
struct Cons {
    sups: Vec<Rg>,
    sub: Rg,
    line: usize,
    msg: String,
}

fn outlives(facts: &[(Rg, Rg)], a: &Rg, b: &Rg) -> bool {
    if a == b || *a == Rg::Static {
        return true;
    }
    // ヘッダの `'a: 'b` の推移閉包。
    let mut seen = vec![a.clone()];
    let mut i = 0;
    while i < seen.len() {
        let x = seen[i].clone();
        i += 1;
        for (p, q) in facts {
            if *p == x && !seen.contains(q) {
                if q == b {
                    return true;
                }
                seen.push(q.clone());
            }
        }
    }
    false
}

/// 制約の集合を解く。満たされない制約を返す。
fn solve<'a>(facts: &[(Rg, Rg)], cons: &'a [Cons]) -> Vec<&'a Cons> {
    cons.iter().filter(|c| !c.sups.iter().any(|s| outlives(facts, s, &c.sub))).collect()
}
impl Hdr {
    /// 引数 `k` の借用が、`&mut` の引数 `j` の指す先へ入りうるか。`k` が借用を運びうる型で、`j` と `k` が
    /// ライフタイムか型引数を共有するとき (`Vec<T>::push(self: &mut Vec<T>, value: T)` の `T`、`fn f<'a>(v: &mut X<'a>, s: &'a S)` の `'a`)。
    fn writes_into(&self, j: usize, k: usize) -> bool {
        self.mut_ref[j]
            && k != j
            && (self.carries[k] || !self.tps[k].is_empty())
            && (self.lts[k].iter().any(|x| self.lts[j].contains(x)) || (!self.copy_only_flow(j, k) && self.tps[k].iter().any(|x| self.tps[j].contains(x))))
    }

    /// 引数 `k` が型引数の参照そのもの (`key: &K`、`&mut K`) で、`j` の指す先に `&` もライフタイムもないとき
    /// (`HashMap<K, V, A>::remove(self, key: &K)`): `j` に入りうるのは `*key` のコピー (`K` の中身) であって、`key` の借用そのものではない。
    /// 型引数を共有していても、その借用 (`&local`) が入ったことにはしない。
    fn copy_only_flow(&self, j: usize, k: usize) -> bool {
        let body = |i: usize| self.params[i].split_once(':').map_or(self.params[i].as_str(), |x| x.1).trim().to_string();
        let kt = body(k);
        let Some(inner) = kt.strip_prefix("&mut ").or_else(|| kt.strip_prefix('&')) else { return false };
        let inner = inner.trim();
        let jt = body(j);
        let Some(dest) = jt.strip_prefix("&mut ") else { return false };
        !inner.is_empty() && inner.chars().all(|c| c.is_alphanumeric() || c == '_') && !dest.contains('&') && !dest.contains('\'')
    }
}
fn carries_ty(t: Ty) -> bool {
    matches!(t, Ty::Ptr(_) | Ty::Ref(..) | Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..))
}

/// 型の値が借用を持ちうるか (借用を持たない欄だけの集成体・`Option` / `Result` は持たない)。呼び出しの戻り値が引数の借用を運ぶかの判定に使う。
/// 集成体は欄をたどる (`AllocError { code: u32 }` のような値は持たない。`Result<Option<V>, E>` の `V` が整数なら運ばない)。
fn may_hold(aggs: &[crate::kir::AggDef], t: Ty) -> bool {
    may_hold_d(aggs, t, 0)
}

fn may_hold_d(aggs: &[crate::kir::AggDef], t: Ty, depth: u32) -> bool {
    use crate::kir::AggKind;
    match t {
        Ty::Ptr(_) | Ty::Ref(..) => true,
        Ty::Agg(i) => {
            if depth > 16 {
                return true;
            }
            let Some(d) = aggs.get(i as usize) else { return true };
            match &d.kind {
                AggKind::Struct(fs) | AggKind::Tuple(fs) => fs.iter().any(|f| may_hold_d(aggs, f.ty, depth + 1)),
                AggKind::Array(t, _) => may_hold_d(aggs, *t, depth + 1),
                AggKind::Enum(vs) => vs.iter().any(|v| v.fields.iter().any(|f| may_hold_d(aggs, f.ty, depth + 1))),
            }
        }
        Ty::Opt(p) => may_hold_d(aggs, p.ty(), depth + 1),
        Ty::Res(a, e) => may_hold_d(aggs, a.ty(), depth + 1) || may_hold_d(aggs, e.ty(), depth + 1),
        _ => false,
    }
}

const ELEMS: u32 = u32::MAX;

#[derive(Clone, Default, PartialEq)]
struct Cell {
    live: bool,
    loans: Set,
}

type State = HashMap<(VId, u32), Cell>;

fn join(a: &mut State, b: &State) -> bool {
    let mut ch = false;
    for (k, c) in b {
        let e = a.entry(*k).or_default();
        if c.live && !e.live {
            e.live = true;
            ch = true;
        }
        for l in &c.loans {
            if e.loans.insert(*l) {
                ch = true;
            }
        }
    }
    ch
}

/// 後で調べる要求 (前向きの最終走査で集め、後ろ向きの生存解析で答える)。
enum Req {
    /// `Buf` の無効化 (free / realloc / 所有物の move)。`skip` はその命令の被演算子 (無効化の後は使われない)。
    Inval { loans: Set, skip: Vec<VId>, holders: Vec<VId>, why: &'static str },
    /// 場所 `(root, off)` を値 `via` 経由で読み書きする。
    /// `only`: 集成体を丸ごと読み書きするが、実際に触る欄 (先頭からのオフセット) が分かるとき (`s.b = v` の読み・書き戻し)。
    Access { via: VId, write: bool, only: Option<Vec<u32>> },
    /// 借用の同時生存の検査 (被演算子も含める)。
    Pairs,
    /// 局所の寿命の終わり (`scope.end`)。その後に生きている、このスロットの借用は違反。
    Scope { root: VId, holders: Vec<VId> },
    /// 所有物の move。その後に生きている、このスロットへの借用 (`borrow.*`) は違反。`holders` は借用を
    /// セルに持つ別の場所 (`v.push(&s)` の `v`)。その後で読まれるなら違反。
    MoveBorrowed { root: VId, path: Option<Vec<u32>>, holders: Vec<VId> },
}

struct An<'a> {
    aggs: &'a [crate::kir::AggDef],
    f: &'a Func,
    hdr: &'a Hdr,
    callee: &'a HashMap<String, Hdr>,
    n: usize,
    ty: Vec<Ty>,
    org: Vec<Set>,
    place: Vec<Option<(VId, Option<u32>)>>,
    /// 借用を作る命令 (`reborrow` / `as_shared` / `field_addr`) → 親の値。
    parent: HashMap<VId, VId>,
    move_loads: HashSet<VId>,
    /// 自分のヒープ領域を解放・再確保するスロット (持ち主)。持ち主でない一時のスロットの `Buf` は借用の出どころにしない。
    owners: HashSet<VId>,
    move_stores: HashSet<(usize, usize)>,
    /// 値 → (入口の引数の番号, その引数の指す先からのオフセット)。アドレスの命令をたどって分かる値だけ。
    pabs: Vec<Option<(u32, u32)>>,
    /// 引数ごとの、`'static` だけの領域を持つ欄のオフセット (指す先の構造体の欄)。
    sfo: Vec<BTreeSet<u32>>,
    /// 引数ごとの、指す先の構造体の領域を持つ欄 (入れ子も) のオフセット → 欄の宣言の領域。
    freg: Vec<Freg>,
    /// `load` / `memload` が作る値。
    load_defs: HashSet<VId>,
}
fn is_null_const(f: &Func, v: VId) -> bool {
    // 型つきの欄へ書く null は、型づけの後処理が区域を作る bitcast で包む (`kir_ptrtype`)。包みを通して見る。
    f.blocks.iter().any(|b| b.insts.iter().any(|i| i.dst == v && match &i.op {
        Op::Const(0) => true,
        Op::Bitcast { src: Ty::Ptr(0), a } if matches!(i.ty, Ty::Ptr(_)) => is_null_const(f, *a),
        _ => false,
    }))
}

impl<'a> An<'a> {
    fn setorg(&mut self, v: VId, s: Set, ch: &mut bool) {
        let e = &mut self.org[v as usize];
        for l in s {
            if e.insert(l) {
                *ch = true;
            }
        }
    }

    fn union_ops(&self, ops: &[VId]) -> Set {
        let mut s = Set::new();
        for o in ops {
            s.extend(self.org[*o as usize].iter().copied());
        }
        s
    }

    fn load_from(&self, st: &State, p: VId, off: u32, t: Ty) -> Set {
        let mut out = Set::new();
        if !carries_ty(t) {
            return out;
        }
        let pl = self.place[p as usize];
        for l in &self.org[p as usize] {
            match *l {
                Loan::Slot(r) => {
                    let o = match pl {
                        Some((r2, Some(o))) if r2 == r => Some(o + off),
                        _ => None,
                    };
                    let mut take = |c: &Cell| {
                        if matches!(t, Ty::Ptr(_)) && c.live && self.owners.contains(&r) {
                            out.insert(Loan::Buf(r));
                        }
                        out.extend(c.loans.iter().copied());
                    };
                    match o {
                        Some(o) => {
                            if let Some(c) = st.get(&(r, o)) {
                                take(c);
                            }
                            if let Some(c) = st.get(&(r, ELEMS)) {
                                out.extend(c.loans.iter().copied());
                            }
                        }
                        None => {
                            for ((r2, _), c) in st {
                                if *r2 == r {
                                    take(c);
                                }
                            }
                        }
                    }
                }
                Loan::Buf(r) => {
                    if let Some(c) = st.get(&(r, ELEMS)) {
                        out.extend(c.loans.iter().copied());
                    }
                }
                Loan::Param(j) | Loan::ParamIn(j) | Loan::ParamFld(j, _, _) => {
                    // `'static` だけの欄 (`&'static str`) を読んだ値は、引数の借用ではない (`self` の借用は数えない)。
                    if self.static_field_load(p, j, off) {
                        continue;
                    }
                    let mut found = false;
                    if let (Some((pj, k)), Some(m)) = (self.pabs[p as usize], self.freg.get(j as usize)) {
                        if pj == j {
                            let base = k + off;
                            if let Ty::Agg(ai) = t {
                                let size = self.aggs.get(ai as usize).map_or(0, |a| a.size);
                                for (key, _) in m.iter().filter(|(key, _)| **key >= base && **key < base + size) {
                                    out.insert(Loan::ParamFld(j, *key, *key - base));
                                    found = true;
                                }
                            } else if let Some(key) = fld_key(m, base) {
                                out.insert(Loan::ParamFld(j, key, 0));
                                found = true;
                            }
                        }
                    }
                    if !found {
                        out.insert(Loan::ParamIn(j));
                    }
                }
            }
        }
        out
    }

    /// 値 `v` を作る命令が、メモリからの読み (`load` / `memload`) か。
    fn is_load_def(&self, v: VId) -> bool {
        self.load_defs.contains(&v)
    }

    /// `p` が入口の引数 `j` の指す先の、`'static` だけの欄 (オフセット `off` を足した先) を指すか。
    fn static_field_load(&self, p: VId, j: u32, off: u32) -> bool {
        match self.pabs[p as usize] {
            Some((pj, k)) if pj == j => self.sfo.get(j as usize).map_or(false, |s| s.contains(&(k + off))),
            _ => false,
        }
    }

    /// `p` の指す先へ値 `v` (型 `t`、オフセット `off`) を書く。
    fn store_to(&self, st: &mut State, p: VId, off: u32, v: VId, t: Ty) {
        if !carries_ty(t) {
            return;
        }
        let vorg = self.org[v as usize].clone();
        let pl = self.place[p as usize];
        let single = self.org[p as usize].len() == 1;
        for l in &self.org[p as usize] {
            match *l {
                Loan::Slot(r) => {
                    if let (true, Some((r2, Some(o)))) = (single, pl) {
                        if r2 == r {
                            let c = st.entry((r, o + off)).or_default();
                            if matches!(t, Ty::Ptr(_)) && is_null_const(self.f, v) {
                                c.live = false;
                                c.loans.clear();
                            } else {
                                c.live = true;
                                c.loans = vorg.iter().copied().filter(|x| *x != Loan::Buf(r)).collect();
                            }
                            continue;
                        }
                    }
                    let c = st.entry((r, ELEMS)).or_default();
                    c.loans.extend(vorg.iter().copied().filter(|x| *x != Loan::Buf(r)));
                }
                Loan::Buf(r) => {
                    let c = st.entry((r, ELEMS)).or_default();
                    c.loans.extend(vorg.iter().copied().filter(|x| *x != Loan::Buf(r)));
                }
                Loan::Param(_) | Loan::ParamIn(_) | Loan::ParamFld(..) => {}
            }
        }
    }

    /// 命令 1 つの前向きの効果。`org` を伸ばして変化したら `ch` を立てる。
    fn step(&mut self, st: &mut State, bi: usize, ii: usize, ch: &mut bool) {
        let inst = &self.f.blocks[bi].insts[ii];
        let d = inst.dst;
        let t = inst.ty;
        // 借用の運び (注釈 `carry`): 値 `b` は参照 `a` の借用を足して運ぶ (単調に伸ばす)。
        if let Op::Carry { a, b } = inst.op {
            let src = self.org[a as usize].clone();
            let dst = &mut self.org[b as usize];
            let n = dst.len();
            dst.extend(src);
            if dst.len() != n {
                *ch = true;
            }
            return;
        }
        let mut res = Set::new();
        match &inst.op {
            Op::Alloca | Op::FrameBytes { .. } => {
                res.insert(Loan::Slot(d));
            }
            Op::PtrAdd { p, .. } => res = self.org[*p as usize].clone(),
            Op::Field { a, off } if self.is_load_def(*a) && carries_ty(t) => {
                let ops = self.org[*a as usize].clone();
                let fsz = if let Ty::Agg(ai) = t { self.aggs.get(ai as usize).map_or(8, |g| g.size) } else { 0 };
                let mut js = BTreeSet::new();
                for l in ops {
                    match l {
                        Loan::ParamFld(j, key, rel) => {
                            js.insert(j);
                            let hit = if matches!(t, Ty::Agg(_)) { rel >= *off && rel < off + fsz } else { rel == *off };
                            if hit {
                                res.insert(Loan::ParamFld(j, key, rel - off));
                            }
                        }
                        o => {
                            res.insert(o);
                        }
                    }
                }
                // 該当する欄が見つからなければ、粗い出どころ (引数の中の領域) に戻す。
                for j in js {
                    if !res.iter().any(|l| matches!(l, Loan::ParamFld(jj, _, _) if *jj == j)) {
                        res.insert(Loan::ParamIn(j));
                    }
                }
            }
            Op::FieldAddr { a, .. } | Op::Reborrow(a) | Op::AsShared(a) | Op::Borrow { a, .. } => res = self.org[*a as usize].clone(),
            Op::MemLoad { p, off } => {
                res = self.load_from(st, *p, *off, t);
                if self.move_loads.contains(&d) {
                    res.retain(|l| !matches!(l, Loan::Buf(_)));
                }
            }
            Op::Load(p) => res = self.load_from(st, *p, 0, t),
            Op::MemStore { ty, p, off, v } => self.store_to(st, *p, *off, *v, *ty),
            Op::Store { ptr, val } => {
                let vt = self.ty[*val as usize];
                self.store_to(st, *ptr, 0, *val, vt);
            }
            Op::Call { callee, args } => {
                let key = callee.split('<').next().unwrap_or(callee);
                match self.callee.get(key) {
                    Some(h) if h.params.len() == args.len() => {
                        if (may_hold(self.aggs, t) || args.iter().any(|a| !self.org[*a as usize].is_empty())) && h.ret_has_ref {
                            for (j, a) in args.iter().enumerate() {
                                if h.flows[j] {
                                    if h.ret_tp_only && h.ref_param[j] {
                                        // `&mut Vec<T>` から `T` を取り出す (`remove` / `pop`): 値は容れ物の領域そのものではなく、
                                        // 容れ物が持っている要素の借用だけを運ぶ。
                                        for l in self.org[*a as usize].iter() {
                                            match *l {
                                                Loan::Slot(r) | Loan::Buf(r) => {
                                                    if let Some(c) = st.get(&(r, ELEMS)) {
                                                        res.extend(c.loans.iter().copied());
                                                    }
                                                }
                                                o => {
                                                    res.insert(o);
                                                }
                                            }
                                        }
                                    } else {
                                        res.extend(self.org[*a as usize].iter().copied());
                                    }
                                }
                            }
                        }
                        // `&mut X<'a>` / `&mut X<T>` の引数の指す先へ、同じ `'a` か `T` を持つ別の引数の借用が入る (セッター。`push` の `value` など)。
                        for j in 0..args.len() {
                            if !h.mut_ref[j] {
                                continue;
                            }
                            for k in 0..args.len() {
                                if h.writes_into(j, k) {
                                    let vorg = self.org[args[k] as usize].clone();
                                    for l in self.org[args[j] as usize].clone() {
                                        if let Loan::Slot(r) | Loan::Buf(r) = l {
                                            st.entry((r, ELEMS)).or_default().loans.extend(vorg.iter().copied());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        if carries_ty(t) {
                            res = self.union_ops(args);
                        }
                    }
                }
            }
            // 間接呼び出しは呼び先が分からない: 結果は引数の借用を運び得るものとして、引数の出どころの和を取る。
            Op::CallIndirect { args, .. } => {
                if carries_ty(t) {
                    res = self.union_ops(args);
                }
            }
            Op::Const(_) | Op::StaticBytes(_) | Op::GlobalBytes { .. } | Op::HeapAlloc(_) | Op::HeapRealloc { .. } | Op::HeapAllocL(_) | Op::HeapReallocL { .. } | Op::FnPtr { .. } | Op::FnAddr { .. } => {}
            op @ (Op::Field { .. } | Op::SetField { .. } | Op::Make { .. } | Op::Some(_) | Op::Ok(_) | Op::Err(_) | Op::Payload(_) | Op::Bitcast { .. } | Op::Conv { .. }) => {
                // `Err` の中身を取り出す (`?` の Err の経路) など、取り出した値の型が借用を持ち得ないなら、親の借用は運ばない。
                if carries_ty(t) && !(matches!(op, Op::Payload(_) | Op::Field { .. }) && !may_hold(self.aggs, t)) {
                    res = self.union_ops(&operands(op));
                    // 読みでない値からの `field` は、欄の対応が分からない: 粗い出どころに戻す。
                    if matches!(op, Op::Field { .. }) {
                        res = res.into_iter().map(|l| if let Loan::ParamFld(j, _, _) = l { Loan::ParamIn(j) } else { l }).collect();
                    }
                }
            }
            // 入出力・計算の命令の結果は所有する値 (借用を運ばない)。
            _ => {}
        }
        self.setorg(d, res, ch);
    }

    fn run(&mut self) -> Vec<State> {
        let nb = self.f.blocks.len();
        let mut ins: Vec<Option<State>> = vec![None; nb];
        ins[0] = Some(State::new());
        for (i, (v, _)) in self.f.params().iter().enumerate() {
            if self.hdr.carries[i] {
                self.org[*v as usize].insert(Loan::Param(i as u32));
            }
        }
        loop {
            let mut ch = false;
            for bi in 0..nb {
                let Some(mut st) = ins[bi].clone() else { continue };
                for ii in 0..self.f.blocks[bi].insts.len() {
                    self.step(&mut st, bi, ii, &mut ch);
                }
                let tgts: Vec<(usize, Vec<VId>)> = match &self.f.blocks[bi].term {
                    Term::Br(t) => vec![t.clone()],
                    Term::BrIf(_, a, b) => vec![a.clone(), b.clone()],
                    _ => vec![],
                };
                for (tb, args) in tgts {
                    let ps: Vec<VId> = self.f.blocks[tb].params.iter().map(|p| p.0).collect();
                    for (p, a) in ps.iter().zip(args.iter()) {
                        let s = self.org[*a as usize].clone();
                        self.setorg(*p, s, &mut ch);
                    }
                    match &mut ins[tb] {
                        None => {
                            ins[tb] = Some(st.clone());
                            ch = true;
                        }
                        Some(x) => {
                            if join(x, &st) {
                                ch = true;
                            }
                        }
                    }
                }
            }
            if !ch {
                break;
            }
        }
        ins.into_iter().map(|x| x.unwrap_or_default()).collect()
    }
}
fn succs(t: &Term) -> Vec<usize> {
    match t {
        Term::Br((b, _)) => vec![*b],
        Term::BrIf(_, (a, _), (b, _)) => vec![*a, *b],
        _ => vec![],
    }
}

fn term_uses(t: &Term) -> Vec<VId> {
    match t {
        Term::Br((_, a)) => a.clone(),
        Term::BrIf(c, (_, a), (_, b)) => {
            let mut v = vec![*c];
            v.extend(a.iter().copied());
            v.extend(b.iter().copied());
            v
        }
        Term::Ret(v) => vec![*v],
        Term::Unreachable => vec![],
    }
}
/// 呼び出し `ch(args)` で、`&mut` の引数の指す先へ別の引数の借用が入るときの制約 (前向きの効果は `An::step` のセッター)。
/// 指す先は呼び出し元 (`hdr`) の引数 `pi` の中の領域。入る借用が、その領域より長生きでなければ違反。
/// 引数 `j` の指す先が、借用を持ち得ない型 (標準の所有型と基本型だけ。`&` / ライフタイム / 型引数なし。`Vec<u8>` など) か。
/// そこへ別の引数の中身を書き込んでも、借用は入らない (`out.extend_from_slice(part)` の `part` の中身は `u8` のコピー)。
fn holds_no_borrow(hdr: &Hdr, j: usize) -> bool {
    let text = hdr.params[j].split_once(':').map_or(hdr.params[j].as_str(), |x| x.1).trim();
    let Some(rest) = text.strip_prefix("&mut ") else { return false };
    if rest.contains('&') || rest.contains('\'') || !hdr.tps[j].is_empty() {
        return false;
    }
    const PRIM: [&str; 16] = ["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64", "bool", "char"];
    rest.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
        .filter(|t| !t.is_empty())
        .all(|t| PRIM.contains(&t) || t.chars().all(|c| c.is_ascii_digit()) || t.starts_with("alloc.") || t.starts_with("std.") || t.starts_with("core."))
}

fn call_stores(an: &An, hdr: &Hdr, ch: &Hdr, args: &[VId], line: usize, cons: &mut Vec<Cons>) {
    for j in 0..args.len() {
        if !ch.mut_ref[j] {
            continue;
        }
        for pl in an.org[args[j] as usize].iter() {
            let Loan::Param(pi) = *pl else { continue };
            if holds_no_borrow(hdr, pi as usize) {
                continue;
            }
            let pn = hdr.params[pi as usize].split(':').next().unwrap_or("").to_string();
            let target = hdr.inner[pi as usize].first().cloned().unwrap_or_else(|| hdr.outer[pi as usize].clone());
            for k in 0..args.len() {
                if !ch.writes_into(j, k) {
                    continue;
                }
                for vl in an.org[args[k] as usize].iter() {
                    match vl {
                        Loan::Slot(_) | Loan::Buf(_) => cons.push(Cons { sups: vec![Rg::Local], sub: target.clone(), line, msg: format!("cannot store a borrow of a local variable into `{}` (it outlives the function)", pn) }),
                        Loan::Param(m) if *m != pi => {
                            let mn = hdr.params[*m as usize].split(':').next().unwrap_or("");
                            cons.push(Cons { sups: vec![hdr.outer[*m as usize].clone()], sub: target.clone(), line, msg: format!("cannot store `{}` into `{}`: its lifetime does not outlive the one `{}` holds (header lifetimes)", mn, pn, pn) });
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
/// 根 `root` の借用 (`Slot` / `Buf`) を、いまセルに持っている別の根 (保持者)。
fn holders_of_root(st: &State, root: VId) -> Vec<VId> {
    let mut h: Vec<VId> = vec![];
    for ((r, _), c) in st {
        if *r != root && c.loans.iter().any(|l| matches!(l, Loan::Slot(x) | Loan::Buf(x) if *x == root)) && !h.contains(r) {
            h.push(*r);
        }
    }
    h
}

fn check_func<'a>(aggs: &'a [crate::kir::AggDef], f: &'a Func, hdr: &'a Hdr, callee: &'a HashMap<String, Hdr>, sfo: Vec<BTreeSet<u32>>, freg: Vec<Freg>) -> (Vec<Diag>, Vec<bool>) {
    let n = f.value_count();
    let nb = f.blocks.len();
    let mut ty = vec![Ty::Unit; n];
    for b in &f.blocks {
        for (v, t) in &b.params {
            ty[*v as usize] = *t;
        }
        for i in &b.insts {
            ty[i.dst as usize] = i.ty;
        }
    }
    let mut parent = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            match &i.op {
                Op::Reborrow(a) | Op::AsShared(a) | Op::FieldAddr { a, .. } | Op::Borrow { a, .. } => {
                    parent.insert(i.dst, *a);
                }
                _ => {}
            }
        }
    }
    // 場所 (根のスロット + オフセット)。定義の順がブロック順と限らないので、変化がなくなるまで繰り返す。
    let mut place: Vec<Option<(VId, Option<u32>)>> = vec![None; n];
    // まだどの入口の値も決まっていないブロック引数 (場所の合流で無視する)。
    let mut pending = vec![false; n];
    for b in f.blocks.iter().skip(1) {
        for (v, t) in &b.params {
            if matches!(t, Ty::Ptr(_) | Ty::Ref(..)) {
                pending[*v as usize] = true;
            }
        }
    }
    loop {
        let mut ch = false;
        for b in &f.blocks {
            for i in &b.insts {
                let np = match &i.op {
                    Op::Alloca | Op::FrameBytes { .. } => Some((i.dst, Some(0))),
                    Op::Reborrow(a) | Op::AsShared(a) | Op::Borrow { a, .. } => place[*a as usize],
                    Op::Bitcast { a, .. } if matches!(i.ty, Ty::Ptr(_) | Ty::Ref(..)) => place[*a as usize],
                    Op::FieldAddr { a, off } => place[*a as usize].map(|(r, o)| (r, o.map(|o| o + off))),
                    Op::PtrAdd { p, .. } => place[*p as usize].map(|(r, _)| (r, None)),
                    _ => None,
                };
                if np != place[i.dst as usize] {
                    place[i.dst as usize] = np;
                    ch = true;
                }
                // まだ決まっていない値の写し (bitcast など) も決まっていない値として扱う。
                // 入口のない (到達しない) ブロックの引数を bitcast した値が、合流を「不明」にして根を失わせないため。
                if let Op::Bitcast { a, .. } | Op::Reborrow(a) | Op::AsShared(a) | Op::Borrow { a, .. } | Op::FieldAddr { a, .. } | Op::PtrAdd { p: a, .. } = &i.op {
                    let pd = pending[*a as usize] && np.is_none();
                    if pd != pending[i.dst as usize] {
                        pending[i.dst as usize] = pd;
                        ch = true;
                    }
                }
            }
        }
        // ブロック引数 (ループで持ち回す局所へのポインタなど): 合流する値の場所がすべて同じ根なら、その場所を引き継ぐ
        // (まだ決まっていない引数・自分自身は無視。根が同じでオフセットが違えばオフセット不明)。
        for (bi, b) in f.blocks.iter().enumerate() {
            for (k, (pv, pty)) in b.params.iter().enumerate() {
                if bi == 0 || !matches!(pty, Ty::Ptr(_) | Ty::Ref(..)) {
                    continue;
                }
                let mut acc: Option<Option<(VId, Option<u32>)>> = None;
                for pb in &f.blocks {
                    let args: Vec<&Vec<VId>> = match &pb.term {
                        Term::Br((t, a)) if *t == bi => vec![a],
                        Term::BrIf(_, (t1, a1), (t2, a2)) => {
                            let mut v = vec![];
                            if *t1 == bi {
                                v.push(a1);
                            }
                            if *t2 == bi {
                                v.push(a2);
                            }
                            v
                        }
                        _ => vec![],
                    };
                    for a in args {
                        let Some(&v) = a.get(k) else { continue };
                        if v == *pv || pending[v as usize] {
                            continue;
                        }
                        let q = place[v as usize];
                        acc = Some(match (acc, q) {
                            (None, q) => q,
                            (Some(Some((r1, o1))), Some((r2, o2))) if r1 == r2 => Some((r1, if o1 == o2 { o1 } else { None })),
                            _ => None,
                        });
                    }
                }
                if let Some(np) = acc {
                    pending[*pv as usize] = false;
                    if np != place[*pv as usize] {
                        place[*pv as usize] = np;
                        ch = true;
                    }
                }
            }
        }
        if !ch {
            break;
        }
    }
    // フィールドの道 (根からの `fieldaddr` のオフセットの列)。`None` は不明 (何とでも重なるとみなす)。
    let mut ppath: Vec<Option<Vec<u32>>> = vec![None; n];
    loop {
        let mut ch = false;
        for b in &f.blocks {
            for i in &b.insts {
                let np = match &i.op {
                    Op::Alloca | Op::FrameBytes { .. } => Some(vec![]),
                    Op::Reborrow(a) | Op::AsShared(a) | Op::Borrow { a, .. } => ppath[*a as usize].clone(),
                    Op::Bitcast { a, .. } if matches!(i.ty, Ty::Ptr(_) | Ty::Ref(..)) => ppath[*a as usize].clone(),
                    Op::FieldAddr { a, off } => ppath[*a as usize].clone().map(|mut p| {
                        p.push(*off);
                        p
                    }),
                    _ => None,
                };
                if np != ppath[i.dst as usize] {
                    ppath[i.dst as usize] = np;
                    ch = true;
                }
            }
        }
        if !ch {
            break;
        }
    }
    // 入口の引数の指す先からのオフセット (`field_addr` / 再借用だけをたどる)。
    let consts: HashMap<VId, i128> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| if let Op::Const(c) = i.op { Some((i.dst, c)) } else { None }).collect();
    let mut pabs: Vec<Option<(u32, u32)>> = vec![None; n];
    for (i, (v, _)) in f.params().iter().enumerate() {
        pabs[*v as usize] = Some((i as u32, 0));
    }
    loop {
        let mut ch = false;
        for b in &f.blocks {
            for i in &b.insts {
                let np = match &i.op {
                    Op::Reborrow(a) | Op::AsShared(a) | Op::Borrow { a, .. } => pabs[*a as usize],
                    Op::Bitcast { a, .. } if matches!(i.ty, Ty::Ptr(_) | Ty::Ref(..)) => pabs[*a as usize],
                    Op::FieldAddr { a, off } => pabs[*a as usize].map(|(j, k)| (j, k + off)),
                    Op::PtrAdd { p, off } => match (pabs[*p as usize], consts.get(off)) {
                        (Some((j, k)), Some(c)) if *c >= 0 && *c < u32::MAX as i128 => Some((j, k + *c as u32)),
                        _ => None,
                    },
                    _ => None,
                };
                if np != pabs[i.dst as usize] {
                    pabs[i.dst as usize] = np;
                    ch = true;
                }
            }
        }
        if !ch {
            break;
        }
    }
    // move の検出: 同じブロックで `mem.load.ptr S+o` の後に `mem.store.ptr S+o, null`。
    let mut move_loads = HashSet::new();
    let mut move_stores = HashSet::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        let mut pending: HashMap<(VId, u32), VId> = HashMap::new();
        for (ii, i) in b.insts.iter().enumerate() {
            match &i.op {
                Op::MemLoad { p, off } if matches!(i.ty, Ty::Ptr(_)) => {
                    if let Some((r, Some(o))) = place[*p as usize] {
                        pending.insert((r, o + off), i.dst);
                    }
                }
                Op::MemStore { ty: Ty::Ptr(_), p, off, v } if is_null_const(f, *v) => {
                    if let Some((r, Some(o))) = place[*p as usize] {
                        if let Some(l) = pending.remove(&(r, o + off)) {
                            move_loads.insert(l);
                            move_stores.insert((bi, ii));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // 集成体の move: `load p` (集成体) の後に、同じブロックで、所有の印 (`frame.bytes 1`) を false にするか、`p` へ全部 0 の値を書き戻す。
    let mut agg_moves: HashMap<(usize, usize), VId> = HashMap::new();
    let def_map: HashMap<VId, &Inst> = {
        let mut m = HashMap::new();
        for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
            m.entry(i.dst).or_insert(i);
        }
        m
    };
    let def_of = |v: VId| def_map.get(&v).copied();
    for (bi, b) in f.blocks.iter().enumerate() {
        let mut last_load: Option<VId> = None;
        let mut loaded: HashSet<VId> = HashSet::new();
        for (ii, i) in b.insts.iter().enumerate() {
            match &i.op {
                Op::Load(p) if matches!(i.ty, Ty::Agg(_)) => {
                    last_load = Some(*p);
                    loaded.insert(*p);
                }
                Op::MemStore { ty: Ty::Bool, p, v, .. } => {
                    let flag = matches!(def_of(*p), Some(d) if matches!(d.op, Op::FrameBytes { size: 1 }));
                    let off = matches!(def_of(*v), Some(d) if matches!(d.op, Op::Const(0)));
                    if flag && off {
                        if let Some(l) = last_load {
                            agg_moves.insert((bi, ii), l);
                        }
                    }
                }
                Op::Store { ptr, val } if loaded.contains(ptr) => {
                    let zero = match def_of(*val) {
                        Some(d) => match &d.op {
                            Op::Make { fields, .. } => fields.iter().all(|x| matches!(def_of(*x), Some(fd) if matches!(fd.op, Op::Const(0)))),
                            _ => false,
                        },
                        None => false,
                    };
                    if zero {
                        agg_moves.insert((bi, ii), *ptr);
                    }
                }
                // 所有を持たない集成体 (印も 0 の書き戻しもない) の move は、`load p` の直後の `own.consume` で分かる。
                Op::Own { kind: OwnKind::Consume, .. } if ii > 0 => {
                    if let Op::Load(p) = &b.insts[ii - 1].op {
                        if matches!(b.insts[ii - 1].ty, Ty::Agg(_)) {
                            agg_moves.entry((bi, ii)).or_insert(*p);
                        }
                    }
                    // `with` の後始末式 (`r.close()` / `t.close(r)`) は、`load p` で渡した呼び出しの後に `own.consume` が来る。
                    if let Op::Call { args, .. } = &b.insts[ii - 1].op {
                        for &x in args {
                            if let Some(Inst { op: Op::Load(p), ty: Ty::Agg(_), .. }) = b.insts[..ii - 1].iter().rev().find(|k| k.dst == x) {
                                agg_moves.entry((bi, ii)).or_insert(*p);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // 解放・再確保する値が、スロット自身のメモリからの読み出しそのものなら、そのスロットは持ち主。
    // `&mut` の受け手を写して呼んだあとに読み戻す作業場所は、持ち主でない (所有は読み戻した値へ移っただけ)。
    let mut owners: HashSet<VId> = HashSet::new();
    {
        let defs: HashMap<VId, &Inst> = f.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| (i.dst, i)).collect();
        for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
            if let Op::HeapFree(p) | Op::HeapRealloc { p, .. } | Op::HeapReallocL { p, .. } = &i.op {
                if let Some(Inst { op: Op::MemLoad { p: q, .. } | Op::Load(q), .. }) = defs.get(p) {
                    if let Some((r, _)) = place[*q as usize] {
                        owners.insert(r);
                    }
                }
            }
        }
    }
    let mut an = An { aggs, f, hdr, callee, n, ty, org: vec![Set::new(); n], place, parent, move_loads, owners, move_stores, pabs, sfo, freg, load_defs: f.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| matches!(i.op, Op::MemLoad { .. } | Op::Load(_))).map(|i| i.dst).collect() };
    let ins = an.run();
    let mut diags: Vec<Diag> = vec![];
    let mut frozen_proven: Vec<bool> = hdr.frozen.clone();
    // frozen の引数 (注記の印): 関数の中で、その指す先とそこから読んだ番地へ書かない・解放しない・可変に借りない・`&mut` の引数へ渡さない。
    // 注記の無い呼び先 (公理の補助・intrinsic) は書かないものとみなす (それらの本体は別の規則が見る)。
    if hdr.frozen.iter().any(|x| *x) {
        // 番地の由来: frozen の引数そのもの・そこからの番地の計算 (再借用・欄・加算・bitcast)・その指す先から読んだ番地。
        // 出どころ `org` は「持っている借用」も含むので (`v.push(s)` の `v` が `s` の借用を持つ)、書き込み先の判定には使わない。
        let mut fz: Vec<bool> = vec![false; n];
        for (j, (v, _)) in f.params().iter().enumerate() {
            fz[*v as usize] = hdr.frozen.get(j).copied().unwrap_or(false);
        }
        loop {
            let mut ch = false;
            for b in &f.blocks {
                for i in &b.insts {
                    let r = match &i.op {
                        Op::Reborrow(a) | Op::AsShared(a) | Op::Borrow { a, .. } | Op::FieldAddr { a, .. } | Op::Bitcast { a, .. } | Op::PtrAdd { p: a, .. } => fz[*a as usize],
                        Op::MemLoad { p, .. } | Op::Load(p) => fz[*p as usize] && carries_ty(i.ty),
                        _ => false,
                    };
                    if r && !fz[i.dst as usize] {
                        fz[i.dst as usize] = true;
                        ch = true;
                    }
                }
                for t in match &b.term {
                    Term::Br(t) => vec![t],
                    Term::BrIf(_, a, c) => vec![a, c],
                    _ => vec![],
                } {
                    for ((p, _), a) in f.blocks[t.0].params.iter().zip(t.1.iter()) {
                        if fz[*a as usize] && !fz[*p as usize] {
                            fz[*p as usize] = true;
                            ch = true;
                        }
                    }
                }
            }
            if !ch {
                break;
            }
        }
        let from_frozen = |v: VId| fz[v as usize];
        // frozen の番地がメモリに書き出される・注記の無い呼び先や間接呼び出しへ渡る形は、由来を追えなくなる: 書き込みの検査は掛けるが、frozen の事実は使わない (`frozen_proven` を落とす)。
        let mut escaped = false;
        for b in &f.blocks {
            for i in &b.insts {
                // 由来を追えない命令 (欄・包み・選択・呼び出しの戻り値など) が frozen の番地から番地を運びうる型の値を作る形も、事実を使わない側に倒す。
                if carries_ty(i.ty) && !fz[i.dst as usize] && operands(&i.op).iter().any(|o| fz[*o as usize]) && !matches!(i.op, Op::Call { .. }) {
                    escaped = true;
                }
                match &i.op {
                    Op::MemStore { v, .. } | Op::Store { val: v, .. } if fz[*v as usize] => escaped = true,
                    Op::CallIndirect { args, .. } if args.iter().any(|a| fz[*a as usize]) => escaped = true,
                    Op::Call { callee, args } if args.iter().any(|a| fz[*a as usize]) => {
                        let key = callee.split('<').next().unwrap_or(callee);
                        if !callee_map(&an, key).is_some_and(|ch| ch.params.len() == args.len()) {
                            escaped = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        if escaped {
            frozen_proven.iter_mut().for_each(|x| *x = false);
        }
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, i) in b.insts.iter().enumerate() {
                let bad = match &i.op {
                    Op::MemStore { p, .. } | Op::Store { ptr: p, .. } | Op::HeapFree(p) | Op::HeapRealloc { p, .. } | Op::HeapReallocL { p, .. } => from_frozen(*p),
                    Op::Borrow { a, mutable: true } => from_frozen(*a),
                    Op::Call { callee, args } => {
                        let key = callee.split('<').next().unwrap_or(callee);
                        callee_map(&an, key).map_or(false, |ch| ch.params.len() == args.len() && args.iter().enumerate().any(|(j, a)| ch.mut_ref[j] && from_frozen(*a)))
                    }
                    _ => false,
                };
                if bad {
                    frozen_proven.iter_mut().for_each(|x| *x = false);
                    diags.push(Diag { code: "E3010", line: bi * 65536 + ii + 1, msg: "frozen の引数の指す先へ書く・解放する・可変に渡す".to_string() });
                }
            }
        }
    }
    let mut cons: Vec<Cons> = vec![];
    // 命令の行。分からないときは、同じブロックの手前の命令の行、なければ後ろの命令の行。
    // 検算器は行の表を持たない: 「行」は命令の位置 (ブロック * 65536 + 命令の添字 + 1)。
    let line_at = |bi: usize, ii: usize| -> usize { bi * 65536 + ii + 1 };
    let mut add = |diags: &mut Vec<Diag>, line: usize, msg: String| {
        let code = if msg.contains("reference to a local variable") { "E3030" } else { "E3010" };
        if !diags.iter().any(|d| d.line == line && d.code == code) {
            diags.push(Diag { code, line, msg });
        }
    };

    // 集成体を丸ごと読むが、その値の使い道が `field` / `setfield` の `a` だけのとき、触る欄のオフセット (`s.b = v` の読み・書き戻し)。
    let mut defs: HashMap<VId, &Op> = HashMap::new();
    let mut use_ops: HashMap<VId, Vec<&Op>> = HashMap::new();
    // 値の使いの位置 (ブロック, 命令の添字。終端は usize::MAX)。二段階の借用 (two-phase) の判定に使う。
    let mut use_pos: HashMap<VId, Vec<(usize, usize)>> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, i) in b.insts.iter().enumerate() {
            defs.insert(i.dst, &i.op);
            for o in operands(&i.op) {
                use_ops.entry(o).or_default().push(&i.op);
                use_pos.entry(o).or_default().push((bi, ii));
            }
        }
        for o in term_uses(&b.term) {
            use_pos.entry(o).or_default().push((bi, usize::MAX));
        }
    }
    let touched_fields = |v: VId| -> Option<Vec<u32>> {
        let mut out = vec![];
        for u in use_ops.get(&v)? {
            match u {
                Op::Field { a, off } if *a == v => out.push(*off),
                Op::SetField { a, off, v: x } if *a == v && *x != v => out.push(*off),
                _ => return None,
            }
        }
        if out.is_empty() { None } else { Some(out) }
    };
    // `store p, setfield(.. setfield(load p, o1, ..), o2, ..)` が書く欄 (ほかの欄は読んだ値のまま)。
    let stored_fields = |val: VId, p: VId| -> Option<Vec<u32>> {
        let mut out = vec![];
        let mut x = val;
        loop {
            match defs.get(&x)? {
                Op::SetField { a, off, .. } => {
                    out.push(*off);
                    x = *a;
                }
                Op::Load(q) if *q == p && !out.is_empty() => return Some(out),
                _ => return None,
            }
        }
    };
    // 値の使用 (free 以外)。メモリを後で読むかの判定に使う。
    let mut used_non_free: HashSet<VId> = HashSet::new();
    for b in &f.blocks {
        for i in &b.insts {
            if !matches!(i.op, Op::HeapFree(_)) {
                used_non_free.extend(operands(&i.op));
            }
        }
        used_non_free.extend(term_uses(&b.term));
    }
    // 根ごとの「内容の使用」の位置。
    let mut mem_uses: HashMap<VId, Vec<(usize, usize)>> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (ii, i) in b.insts.iter().enumerate() {
            let ops = operands(&i.op);
            let is_load = matches!(i.op, Op::MemLoad { .. } | Op::Load(_)) && used_non_free.contains(&i.dst);
            let is_call = matches!(i.op, Op::Call { .. } | Op::CallIndirect { .. });
            if !is_load && !is_call {
                continue;
            }
            let ps: &[VId] = if is_load { &ops[..1] } else { &ops };
            for p in ps {
                for l in &an.org[*p as usize] {
                    if let Loan::Slot(r) | Loan::Buf(r) = l {
                        mem_uses.entry(*r).or_default().push((bi, ii));
                    }
                }
            }
        }
    }
    // ブロックの到達可能性 (1 辺以上)。
    let mut reach: Vec<Vec<bool>> = vec![vec![false; nb]; nb];
    for s in 0..nb {
        let mut stack: Vec<usize> = succs(&f.blocks[s].term);
        while let Some(x) = stack.pop() {
            if !reach[s][x] {
                reach[s][x] = true;
                stack.extend(succs(&f.blocks[x].term));
            }
        }
    }
    // 前向きの最終走査: 要求を集める。
    let mut reqs: Vec<(usize, usize, usize, Req)> = vec![]; // (block, idx, line, req)
    let mut st_at: State;
    for bi in 0..nb {
        st_at = ins[bi].clone();
        let mut dummy = false;
        let b = &f.blocks[bi];
        for (ii, i) in b.insts.iter().enumerate() {
            let line = line_at(bi, ii);
            if let Some(p) = agg_moves.get(&(bi, ii)) {
                for l in an.org[*p as usize].iter() {
                    if let Loan::Slot(r) = l {
                        let holders = holders_of_root(&st_at, *r);
                        reqs.push((bi, ii, line, Req::MoveBorrowed { root: *r, path: ppath[*p as usize].clone(), holders }));
                    }
                }
            }
            let holders_of = |st: &State, loans: &Set| -> Vec<VId> {
                let mut h: Vec<VId> = vec![];
                for ((r, _), c) in st {
                    if c.loans.iter().any(|l| loans.contains(l)) && !h.contains(r) {
                        h.push(*r);
                    }
                }
                h
            };
            match &i.op {
                Op::HeapFree(p) | Op::HeapRealloc { p, .. } | Op::HeapReallocL { p, .. } => {
                    let loans: Set = an.org[*p as usize].iter().copied().filter(|l| matches!(l, Loan::Buf(_))).collect();
                    if !loans.is_empty() {
                        let own: Vec<VId> = loans.iter().filter_map(|l| if let Loan::Buf(r) = l { Some(*r) } else { None }).collect();
                        let mut holders = holders_of(&st_at, &loans);
                        holders.retain(|h| !own.contains(h));
                        reqs.push((bi, ii, line, Req::Inval { loans, skip: vec![*p], holders, why: "freed or reallocated" }));
                    }
                }
                Op::MemStore { ty: Ty::Ptr(_), p, off, v } if an.move_stores.contains(&(bi, ii)) => {
                    let _ = (off, v);
                    let loans: Set = an.org[*p as usize].iter().copied().filter_map(|l| if let Loan::Slot(r) = l { Some(Loan::Buf(r)) } else { None }).collect();
                    let own: Vec<VId> = loans.iter().filter_map(|l| if let Loan::Buf(r) = l { Some(*r) } else { None }).collect();
                    let mut holders = holders_of(&st_at, &loans);
                    holders.retain(|h| !own.contains(h));
                    reqs.push((bi, ii, line, Req::Inval { loans, skip: vec![], holders, why: "moved" }));
                    for l in an.org[*p as usize].iter() {
                        if let Loan::Slot(r) = l {
                            let holders = holders_of_root(&st_at, *r);
                            reqs.push((bi, ii, line, Req::MoveBorrowed { root: *r, path: ppath[*p as usize].clone(), holders }));
                        }
                    }
                }
                // 結果を使わない読み (書き戻しのための複製など) は、場所への使用ではない (借用の区間を延ばさない)。
                Op::MemLoad { p, .. } | Op::Load(p) if used_non_free.contains(&i.dst) => reqs.push((bi, ii, line, Req::Access { via: *p, write: false, only: touched_fields(i.dst) })),
                Op::MemStore { p, .. } | Op::Store { ptr: p, .. } => {
                    let only = match &i.op {
                        Op::MemStore { .. } => None,
                        Op::Store { val, .. } => stored_fields(*val, *p),
                        _ => None,
                    };
                    reqs.push((bi, ii, line, Req::Access { via: *p, write: true, only }));
                    // 引数の指す先への書き込み: 局所の借用は入れられない。他の引数は同じライフタイムを共有するときだけ。
                    let (pp, vv, vt) = match &i.op {
                        Op::MemStore { p, v, ty, .. } => (*p, *v, *ty),
                        Op::Store { ptr, val } => (*ptr, *val, an.ty[*val as usize]),
                        _ => unreachable!(),
                    };
                    if carries_ty(vt) {
                        for l in &an.org[pp as usize] {
                            if let Loan::Param(j) | Loan::ParamIn(j) | Loan::ParamFld(j, _, _) = l {
                                if holds_no_borrow(hdr, *j as usize) {
                                    continue;
                                }
                                let jn = hdr.params[*j as usize].split(':').next().unwrap_or("").to_string();
                                // 書き込み先の領域: 引数の中の領域 (なければ参照そのもの)。
                                let target = match (an.pabs[pp as usize], &i.op) {
                                    (Some((pj, k)), Op::MemStore { off, .. }) if pj == *j => an.freg.get(*j as usize).and_then(|m| fld_key(m, k + off).map(|q| m[&q].0.clone())),
                                    (Some((pj, k)), Op::Store { .. }) if pj == *j => an.freg.get(*j as usize).and_then(|m| fld_key(m, k).map(|q| m[&q].0.clone())),
                                    _ => None,
                                }
                                .unwrap_or_else(|| hdr.inner[*j as usize].first().cloned().unwrap_or_else(|| hdr.outer[*j as usize].clone()));
                                for vl in &an.org[vv as usize] {
                                    match vl {
                                        Loan::Slot(_) | Loan::Buf(_) => cons.push(Cons { sups: vec![Rg::Local], sub: target.clone(), line, msg: format!("cannot store a borrow of a local variable into `{}` (it outlives the function)", jn) }),
                                        Loan::ParamFld(k, key, _) => {
                                            if let Some((src, _)) = an.freg.get(*k as usize).and_then(|m| m.get(key)) {
                                                let kn = hdr.params[*k as usize].split(':').next().unwrap_or("");
                                                cons.push(Cons { sups: vec![src.clone()], sub: target.clone(), line, msg: format!("cannot store a borrow read from a field of `{}` (declared lifetime {}) into `{}`: it does not outlive the destination's (declared lifetimes)", kn, format!("{:?}", src), jn) });
                                            }
                                        }
                                        Loan::Param(k) if k != j => {
                                            let kn = hdr.params[*k as usize].split(':').next().unwrap_or("");
                                            cons.push(Cons { sups: vec![hdr.outer[*k as usize].clone()], sub: target.clone(), line, msg: format!("cannot store `{}` into `{}`: its lifetime does not outlive the one `{}` holds (header lifetimes)", kn, jn, jn) });
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                }
                // 呼び出しで `&mut` の引数の指す先へ、別の引数の借用が入る (`v.push(s)` の `s`)。入る借用の領域が、指す先の領域より長生きか。
                Op::Call { callee, args } => {
                    let key = callee.split('<').next().unwrap_or(callee);
                    if let Some(ch) = an.callee.get(key).filter(|ch| ch.params.len() == args.len()) {
                        // `&mut` の引数に渡した局所の場所は、呼び出しで書き換えられる (生きている借用があれば拒否)。
                        for (j, &a) in args.iter().enumerate() {
                            if ch.params[j].contains("&mut") && an.place[a as usize].is_some() {
                                reqs.push((bi, ii, line, Req::Access { via: a, write: true, only: None }));
                            }
                        }
                        call_stores(&an, hdr, ch, args, line, &mut cons);
                    }
                }
                _ => {}
            }
            if let Op::ScopeEnd(a) = &i.op {
                if let Some((r, _)) = an.place[*a as usize] {
                    let loans: Set = [Loan::Slot(r), Loan::Buf(r)].into_iter().collect();
                    let holders: Vec<VId> = holders_of(&st_at, &loans).into_iter().filter(|h| *h != r).collect();
                    reqs.push((bi, ii, line, Req::Scope { root: r, holders }));
                }
            }
            if matches!(i.op, Op::Reborrow(_) | Op::AsShared(_) | Op::Borrow { .. } | Op::FieldAddr { .. } | Op::Call { .. } | Op::CallIndirect { .. }) {
                reqs.push((bi, ii, line, Req::Pairs));
            }
            let mut ch = false;
            an.step(&mut st_at, bi, ii, &mut ch);
            dummy |= ch;
        }
        // 戻り値をヘッダに照らす。
        if let Term::Ret(v) = &b.term {
            let line = if b.insts.is_empty() { bi * 65536 } else { line_at(bi, b.insts.len() - 1) };
            if hdr.ret_has_ref && !hdr.ret_multi {
                for l in &an.org[*v as usize] {
                    match l {
                        Loan::Param(j) | Loan::ParamIn(j) | Loan::ParamFld(j, _, _) => {
                            let ju = *j as usize;
                            // 戻り値の領域: 書かれていればそれ。省略 / 型引数経由なら、流れる引数自身の領域 (流れないなら該当なし)。
                            let sub = match &hdr.ret_rg {
                                Some(r) => r.clone(),
                                None if hdr.flows[ju] => hdr.outer[ju].clone(),
                                None => Rg::Named("<return>".into()),
                            };
                            let mut sups = vec![hdr.outer[ju].clone()];
                            if matches!(l, Loan::ParamIn(_)) {
                                sups.extend(hdr.inner[ju].iter().cloned());
                            }
                            if let Loan::ParamFld(_, key, _) = l {
                                if let Some((src, _)) = an.freg.get(ju).and_then(|m| m.get(key)) {
                                    sups = vec![src.clone()];
                                }
                            }
                            cons.push(Cons { sups, sub, line, msg: format!("cannot return a borrow from `{}`: its lifetime does not outlive the return value's (header lifetimes)", hdr.params[ju].split(':').next().unwrap_or("")) });
                        }
                        Loan::Slot(_) => add(&mut diags, line, "cannot return a reference to a local variable".to_string()),
                        _ => {}
                    }
                }
            }
        }
    }
    for c in solve(&hdr.facts, &cons) {
        add(&mut diags, c.line, c.msg.clone());
    }
    // 所有の検査 (move 済みの再使用 E3002、線形な値の消費漏れ E3003)。`own.*` の注釈の上の前向きの解析。
    {
        type OS = (HashSet<VId>, HashSet<VId>); // (move 済み, 消費の義務が残っている)
        let mut ins: Vec<Option<OS>> = vec![None; nb];
        ins[0] = Some((HashSet::new(), HashSet::new()));
        let mut found: Vec<(usize, &'static str, String)> = vec![];
        for round in 0..2 {
            // round 0: 不動点まで。round 1: 診断を集める。
            loop {
                let mut ch = false;
                for bi in 0..nb {
                    let Some(mut st) = ins[bi].clone() else { continue };
                    let b = &f.blocks[bi];
                    for (ii, i) in b.insts.iter().enumerate() {
                        st.0.remove(&i.dst);
                        match &i.op {
                            Op::Own { a, kind: OwnKind::Consume } => {
                                if st.0.contains(a) && round == 1 {
                                    found.push((line_at(bi, ii), "E3002", "use of moved value (it was moved earlier on some path)".to_string()));
                                }
                                st.0.insert(*a);
                                st.1.remove(a);
                            }
                            Op::Own { a, kind: OwnKind::Owe } => {
                                if st.1.contains(a) && round == 1 {
                                    found.push((line_at(bi, ii), "E3003", "linear value is not consumed on some path before it is bound again".to_string()));
                                }
                                st.1.insert(*a);
                                st.0.remove(a);
                            }
                            Op::Own { a, kind: OwnKind::Part } => {
                                if st.0.contains(a) && round == 1 {
                                    found.push((line_at(bi, ii), "E3002", "use of moved value (its field is read or moved after the whole value was moved)".to_string()));
                                }
                                st.1.remove(a);
                            }
                            Op::Own { a, kind: OwnKind::Use } => {
                                if st.0.contains(a) && round == 1 {
                                    found.push((line_at(bi, ii), "E3002", "use of moved value (it was moved earlier on some path)".to_string()));
                                }
                            }
                            Op::Own { a, kind: OwnKind::Init } => {
                                st.0.remove(a);
                            }
                            Op::MemStore { p, .. } | Op::Store { ptr: p, .. } => {
                                if let Some((r, _)) = an.place[*p as usize] {
                                    st.0.remove(&r);
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Term::Ret(_) = &b.term {
                        if round == 1 && !st.1.is_empty() {
                            let l = if b.insts.is_empty() { bi * 65536 } else { line_at(bi, b.insts.len() - 1) };
                            found.push((l, "E3003", "linear value is not consumed on some path before the function returns".to_string()));
                        }
                    }
                    for s in succs(&b.term) {
                        let mut st2 = st.clone();
                        for (p, _) in &f.blocks[s].params {
                            st2.0.remove(p);
                        }
                        match &mut ins[s] {
                            None => {
                                ins[s] = Some(st2);
                                ch = true;
                            }
                            Some(x) => {
                                let (n0, n1) = (x.0.len(), x.1.len());
                                x.0.extend(st2.0.iter().copied());
                                x.1.extend(st2.1.iter().copied());
                                if x.0.len() != n0 || x.1.len() != n1 {
                                    ch = true;
                                }
                            }
                        }
                    }
                }
                if !ch {
                    break;
                }
            }
        }
        for (l, code, msg) in found {
            if !diags.iter().any(|d| d.line == l && d.code == code) {
                diags.push(Diag { code, line: l, msg });
            }
        }
    }
    let _ = dummy_use(&an.n);
    // 後ろ向きの生存解析。
    let mut live_in: Vec<HashSet<VId>> = vec![HashSet::new(); nb];
    loop {
        let mut ch = false;
        for bi in (0..nb).rev() {
            let b = &f.blocks[bi];
            let mut live: HashSet<VId> = HashSet::new();
            for s in succs(&b.term) {
                live.extend(live_in[s].iter().copied());
            }
            // ブロック引数は後続で定義される: 後続の生存からそのブロックの引数を除き、渡す値を足す。
            for t in match &b.term {
                Term::Br(t) => vec![t],
                Term::BrIf(_, a, c) => vec![a, c],
                _ => vec![],
            } {
                for (p, _) in &f.blocks[t.0].params {
                    live.remove(p);
                }
            }
            live.extend(term_uses(&b.term));
            for i in b.insts.iter().rev() {
                live.remove(&i.dst);
                live.extend(operands(&i.op));
            }
            for (p, _) in &b.params {
                live.remove(p);
            }
            if live != live_in[bi] {
                live_in[bi] = live;
                ch = true;
            }
        }
        if !ch {
            break;
        }
    }
    // 要求ごとに、命令の直後に生きている値を求める。
    let is_borrow = |v: VId| matches!(an.parent.get(&v), Some(_));
    // 値の「親」(単一オペランドの構築命令) — free されるポインタの先祖に所有者 agg がいるかの判定に使う。
    let fparent: Vec<Option<VId>> = {
        let mut m = vec![None; f.value_count()];
        for b in &f.blocks {
            for i in &b.insts {
                let a = match &i.op {
                    Op::Field { a, .. } | Op::Payload(a) | Op::Some(a) | Op::Ok(a) | Op::Err(a) => Some(*a),
                    _ => None,
                };
                if let Some(a) = a {
                    m[i.dst as usize] = Some(a);
                }
            }
        }
        m
    };
    let ancestors = |mut v: VId| -> HashSet<VId> {
        let mut s = HashSet::new();
        while let Some(p) = fparent[v as usize] {
            if !s.insert(p) {
                break;
            }
            v = p;
        }
        s
    };
    let chain = |v: VId| -> Vec<VId> {
        let mut c = vec![v];
        let mut x = v;
        while let Some(p) = an.parent.get(&x) {
            c.push(*p);
            x = *p;
            if c.len() > 64 {
                break;
            }
        }
        c
    };
    let overlap = |a: VId, b: VId| -> bool {
        match (an.place[a as usize], an.place[b as usize]) {
            (Some((r1, _)), Some((r2, _))) if r1 == r2 => match (&ppath[a as usize], &ppath[b as usize]) {
                (Some(x), Some(y)) => x.starts_with(y) || y.starts_with(x),
                _ => true,
            },
            _ => false,
        }
    };
    // 丸ごとの読み書きでも、触る欄が分かっていて、借用が別の欄の中を指すなら重ならない。
    let disjoint_field = |via: VId, w: VId, only: &Option<Vec<u32>>| -> bool {
        match (only, &ppath[via as usize], &ppath[w as usize]) {
            (Some(set), Some(x), Some(y)) => y.len() > x.len() && y.starts_with(x) && !set.contains(&y[x.len()]),
            _ => false,
        }
    };
    let mut bmut: HashSet<VId> = HashSet::new();
    let mut bshared: HashSet<VId> = HashSet::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Op::Borrow { mutable, .. } = i.op {
                if mutable { bmut.insert(i.dst); } else { bshared.insert(i.dst); }
            }
        }
    }
    let is_mut = |v: VId| bmut.contains(&v) || (matches!(an.ty[v as usize], Ty::Ref(true, _)) && !bshared.contains(&v));
    // 二段階の借用 (`a.apply(a.get())`): 可変の再借用 `m` の使いが全部、同じブロックの呼び出しの被演算子で、共有の借用 `o` の使いが
    // すべてその最初の呼び出しより前にあるなら、`m` は呼び出しまで活性化しない (`o` はもう死んでいる)。
    let two_phase = |m: VId, o: VId| -> bool {
        if !is_mut(m) || is_mut(o) || !matches!(defs.get(&m), Some(Op::Reborrow(_) | Op::Borrow { mutable: true, .. })) {
            return false;
        }
        let (Some(mu), Some(ou)) = (use_pos.get(&m), use_pos.get(&o)) else { return false };
        let Some(&(mb, first)) = mu.iter().min() else { return false };
        mu.iter().all(|(b, i)| *b == mb && *i != usize::MAX && matches!(f.blocks[*b].insts[*i].op, Op::Call { .. })) && ou.iter().all(|(b, i)| *b == mb && *i < first)
    };
    let mut reqs_at: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (k, r) in reqs.iter().enumerate() {
        reqs_at.entry((r.0, r.1)).or_default().push(k);
    }
    for bi in 0..nb {
        let b = &f.blocks[bi];
        let mut live: HashSet<VId> = HashSet::new();
        for s in succs(&b.term) {
            live.extend(live_in[s].iter().copied());
        }
        for t in match &b.term {
            Term::Br(t) => vec![t],
            Term::BrIf(_, a, c) => vec![a, c],
            _ => vec![],
        } {
            for (p, _) in &f.blocks[t.0].params {
                live.remove(p);
            }
        }
        live.extend(term_uses(&b.term));
        for ii in (0..b.insts.len()).rev() {
            let i = &b.insts[ii];
            // `live` はこの命令の直後に生きている値。
            for (rb, ri, line, req) in reqs_at.get(&(bi, ii)).into_iter().flatten().map(|k| &reqs[*k]) {
                let _ = (rb, ri);
                match req {
                    Req::Inval { loans, skip, holders, why } => {
                        // free されるバッファが生きている値 (またはその包み) の欄から来ているなら、それは所有者の破棄であって借用ではない。
                        let own = if let Op::HeapFree(p) | Op::HeapRealloc { p, .. } | Op::HeapReallocL { p, .. } = &i.op { ancestors(*p) } else { HashSet::new() };
                        let bad = live.iter().any(|w| {
                            !skip.contains(w) && !own.contains(w) && !ancestors(*w).iter().any(|a| own.contains(a))
                                && an.org[*w as usize].iter().any(|l| loans.contains(l))
                        });
                        let mut bad_holder = false;
                        for h in holders {
                            if let Some(us) = mem_uses.get(h) {
                                if us.iter().any(|(ub, ui)| (*ub == bi && *ui > ii) || reach[bi][*ub]) {
                                    bad_holder = true;
                                }
                            }
                        }
                        if bad || bad_holder {
                            add(&mut diags, *line, format!("cannot invalidate (the buffer is {}) while it is still borrowed", why));
                        }
                    }
                    Req::Access { via, write, only } => {
                        let ch = chain(*via);
                        // 呼び出しが作る値 (戻り値) は、その呼び出しの時点ではまだ無い。引数の借用を運ぶ戻り値を、自分の引数への使用とみない。
                        let own_dst = f.blocks[bi].insts[ii].dst;
                        for w in live.iter().filter(|w| **w != own_dst) {
                            if is_borrow(*w) && !ch.contains(w) && overlap(*via, *w) && !disjoint_field(*via, *w, only) && (is_mut(*w) || *write) {
                                add(&mut diags, *line, "cannot access this place while it is borrowed".to_string());
                            }
                            // 呼び出しの戻り値などを通して引き継いだ借用 (場所を持たない値) が、この場所を指している。
                            if let (None, Some((root, _))) = (an.place[*w as usize], an.place[*via as usize]) {
                                if !ch.contains(w) && an.org[*w as usize].contains(&Loan::Slot(root)) && (is_mut(*w) || *write) {
                                    add(&mut diags, *line, "cannot access this place while a borrow of it is still in use".to_string());
                                }
                            }
                        }
                    }
                    Req::Scope { root, holders } => {
                        let bad = live.iter().any(|w| {
                            (is_borrow(*w) && matches!(an.place[*w as usize], Some((r, _)) if r == *root))
                                || (an.place[*w as usize].is_none() && (an.org[*w as usize].contains(&Loan::Slot(*root)) || an.org[*w as usize].contains(&Loan::Buf(*root))))
                        });
                        let bad_holder = holders.iter().any(|h| mem_uses.get(h).map_or(false, |us| us.iter().any(|(ub, ui)| (*ub == bi && *ui > ii) || reach[bi][*ub])));
                        if bad || bad_holder {
                            add(&mut diags, *line, "borrowed value does not live long enough (the variable goes out of scope while it is still borrowed)".to_string());
                        }
                    }
                    Req::MoveBorrowed { root, path, holders } => {
                        let hit = |w: &VId| {
                            is_borrow(*w)
                                && matches!(an.place[*w as usize], Some((r, _)) if r == *root)
                                && match (path, &ppath[*w as usize]) {
                                    (Some(x), Some(y)) => x.starts_with(y) || y.starts_with(x),
                                    _ => true,
                                }
                        } || (an.place[*w as usize].is_none() && an.org[*w as usize].contains(&Loan::Slot(*root)));
                        let bad_holder = holders.iter().any(|h| mem_uses.get(h).map_or(false, |us| us.iter().any(|(ub, ui)| (*ub == bi && *ui > ii) || reach[bi][*ub])));
                        if live.iter().any(hit) || bad_holder {
                            add(&mut diags, *line, "cannot move out of a variable while it is borrowed".to_string());
                        }
                    }
                    Req::Pairs => {
                        let mut set: Vec<VId> = live.iter().copied().filter(|v| is_borrow(*v)).collect();
                        set.extend(operands(&i.op).into_iter().filter(|v| is_borrow(*v)));
                        if is_borrow(i.dst) {
                            set.push(i.dst);
                        }
                        set.sort();
                        set.dedup();
                        for x in 0..set.len() {
                            for y in x + 1..set.len() {
                                let (a, c) = (set[x], set[y]);
                                if chain(a).contains(&c) || chain(c).contains(&a) || !overlap(a, c) {
                                    continue;
                                }
                                if two_phase(a, c) || two_phase(c, a) {
                                    continue;
                                }
                                if is_mut(a) || is_mut(c) {
                                    add(&mut diags, *line, "cannot borrow the same place twice at the same time (one is mutable)".to_string());
                                }
                            }
                        }
                    }
                }
            }
            live.remove(&i.dst);
            live.extend(operands(&i.op));
        }
    }
    diags.sort_by_key(|d| d.line);
    (diags, frozen_proven)
}
fn dummy_use(_: &usize) {}

fn callee_map<'a>(an: &'a An, key: &str) -> Option<&'a Hdr> {
    an.callee.get(key)
}

// ---- 注記の読みと入口 ----

fn rg_from(t: &str) -> Option<Rg> {
    match t {
        "static" => Some(Rg::Static),
        "local" => Some(Rg::Local),
        _ => {
            if let Some(n) = t.strip_prefix("n:") {
                Some(Rg::Named(n.to_string()))
            } else {
                t.strip_prefix("e:").and_then(|i| i.parse::<usize>().ok()).map(Rg::Elided)
            }
        }
    }
}

/// 注記から見出しの情報を読む。領域の名前が読めなければ None (注記が壊れている: 検算外)。
fn hdr_of(o: &OwnSig) -> Option<Hdr> {
    let mut outer = vec![];
    let mut inner = vec![];
    for p in &o.params {
        outer.push(rg_from(&p.outer)?);
        inner.push(p.inner.iter().map(|r| rg_from(r)).collect::<Option<Vec<_>>>()?);
    }
    Some(Hdr {
        params: o.params.iter().map(|p| p.text.clone()).collect(),
        ret_has_ref: o.ret_has_ref,
        ret_amp: o.ret_amp,
        flows: o.params.iter().map(|p| p.flows).collect(),
        lts: o.params.iter().map(|p| p.lts.iter().cloned().collect()).collect(),
        tps: o.params.iter().map(|p| p.tps.iter().cloned().collect()).collect(),
        mut_ref: o.params.iter().map(|p| p.mut_ref).collect(),
        ret_tp_only: o.ret_tp_only,
        ref_param: o.params.iter().map(|p| p.ref_param).collect(),
        carries: o.params.iter().map(|p| p.carries).collect(),
        outer,
        inner,
        ret_rg: match &o.ret_rg {
            Some(r) => Some(rg_from(r)?),
            None => None,
        },
        ret_multi: o.ret_multi,
        frozen: o.params.iter().map(|p| p.frozen && p.ref_param && !p.mut_ref).collect(),
        facts: o.facts.iter().map(|(a, b)| Some((rg_from(a)?, rg_from(b)?))).collect::<Option<Vec<_>>>()?,
    })
}

/// 数え。検算器は利用者の関数を 1 つも黙って外さない: 注記が無い・読めない・引数の数が合わないものは誤りにし、
/// 署名の照合ができないもの (弱い注記・戻りの借用が値になる形・型引数の借用の流れ) は数えて見えるようにする。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// 出どころ・無効化・排他まで検算した利用者の関数 (弱い・部分のものを含む)。
    pub checked: usize,
    /// うち弱い注記 (閉包の本体・見出しと引数の数が合わない総称のインスタンス): 署名の照合は無い。
    pub weak: usize,
    /// うち普通の鍵の関数 (署名の照合なしの利用者の関数。見出しが読めない・引数の数が合わない形)。
    pub weak_plain: usize,
    /// うち戻りの借用が KIR では値になる形: 戻り値の照合だけ無い (設計 D6 の c)。
    pub ret_lost: usize,
    /// うち型引数を持つ引数の関数: 書き込み先・戻り値の領域の照合を見送った (shortcut)。
    pub generic_sig_skipped: usize,
    /// 注記が無い・読めない・引数の数が合わない (誤りにした)。
    pub no_note: usize,
    pub arity_mismatch: usize,
    /// frozen の印のある引数のうち、検算で有効と確かめられたもの・由来が追えず事実を使わないもの。
    pub frozen_proven: usize,
    pub frozen_demoted: usize,
    /// 有効な frozen の引数 (関数の鍵 → 引数ごと)。frozen の事実を使うのは、ここに載るものだけ。
    pub frozen: std::collections::BTreeMap<String, Vec<bool>>,
}

/// 利用者の関数 (`origin = user`、extern でない) の借用を、署名の注記だけから確かめる。返すのは (関数の鍵, 理由)。理由は `BORROW_MARK` で始まる。
/// 借用の検算から外れる関数: 本体のない extern (`link=`。本体を持つ link= は `verify_module` が拒む)、公理の表・生成の補助の表の鍵の rt の関数、
/// 部分モジュールが落とした関数の注釈を移す `ksn.notes` (`Module::reachable` が作る。形で縛る: 注釈の命令だけの 1 ブロック)、標準ライブラリの関数
/// (鍵の頭と帰属は別の規則が照らす)。表に無い鍵に `origin=rt` を付けても外れない (利用者の関数として扱う)。`ksn.` の頭だけでは外さない
/// (偽りの `origin=rt` + `ksn.` 頭の利用者の関数が外れていた穴。build・wasm が下ろしの後に足す補助で注記を持たないのは `ksn.notes` だけ)。
pub fn exempt(m: &Module, f: &Func) -> bool {
    use crate::kir::Origin;
    f.link.is_some() || match f.origin {
        Origin::User => false,
        Origin::Rt => crate::kir_axioms::lookup(&f.key).is_some() || m.gen.contains(&f.key) || is_notes(f),
        _ => true,
    }
}

/// `Module::reachable` が作る注釈の関数の形: 鍵 `ksn.notes`、引数なし、命令は `eff.note` だけの 1 ブロックで `ret`。メモリにも参照にも触れないので借用の検算に掛ける内容が無い。
fn is_notes(f: &Func) -> bool {
    use crate::kir::{Op, Term};
    f.key == "ksn.notes" && f.params().is_empty() && f.blocks.len() == 1 && matches!(f.blocks[0].term, Term::Ret(_)) && f.blocks[0].insts.iter().all(|i| matches!(i.op, Op::EffNote { .. }))
}

/// 利用者の関数があるのに注記が 1 つも無い KIR (注記を丸ごと外して検算を逃れる形) を誤りにする。証明書の出口が呼ぶ。
pub fn require_notes(m: &Module) -> Vec<(String, String)> {
    use crate::kir::Origin;
    match m.funcs.iter().find(|f| !exempt(m, f)) {
        Some(f) if m.own.is_empty() => vec![(f.key.clone(), format!("{} 所有の注記が 1 つも無い (外せない)", BORROW_MARK))],
        _ => vec![],
    }
}

pub fn check(m: &Module) -> Vec<(String, String)> {
    check_stats(m).0
}

pub fn check_stats(m: &Module) -> (Vec<(String, String)>, Stats) {
    use crate::kir::Origin;
    let mut st = Stats::default();
    let mut hdrs: HashMap<String, Hdr> = HashMap::new();
    let mut by_name: HashMap<&str, &OwnSig> = HashMap::new();
    for o in &m.own {
        by_name.insert(o.fqn.as_str(), o);
        // 呼び先の引く表は FQN の注記だけ (インスタンスの注記は自分の検算にだけ使う)。
        if !o.fqn.contains('<') {
            if let Some(h) = hdr_of(o) {
                hdrs.insert(o.fqn.clone(), h);
            }
        }
    }
    let mut out = vec![];
    let mut fail = |out: &mut Vec<(String, String)>, f: &Func, why: String| out.push((f.key.clone(), format!("{} {}: {}", BORROW_MARK, f.key, why)));
    for f in &m.funcs {
        if exempt(m, f) {
            continue;
        }
        let Some(o) = by_name.get(f.key.as_str()).or_else(|| by_name.get(f.fqn.as_str())) else {
            st.no_note += 1;
            fail(&mut out, f, "利用者の関数に署名の注記が無い (外せない)".to_string());
            continue;
        };
        let Some(mut h) = hdr_of(o) else {
            st.no_note += 1;
            fail(&mut out, f, "署名の注記の領域の名前が読めない".to_string());
            continue;
        };
        if h.params.len() != f.params().len() {
            st.arity_mismatch += 1;
            fail(&mut out, f, format!("引数の数 {} が署名の注記の {} と合わない", f.params().len(), h.params.len()));
            continue;
        }
        if h.ret_amp {
            let lost = match f.ret {
                Ty::Opt(p) => !matches!(p.ty(), Ty::Ptr(_) | Ty::Ref(..) | Ty::Agg(_)),
                Ty::Res(t, _) => !matches!(t.ty(), Ty::Ptr(_) | Ty::Ref(..) | Ty::Agg(_)),
                _ => false,
            };
            if lost {
                // 戻り値の照合だけ外す (本体の出どころ・無効化・排他は検算する)。
                st.ret_lost += 1;
                h.ret_has_ref = false;
            }
        }
        // 総称のインスタンスでは、関数値の型引数が KIR の引数を 0・2 個にして位置がずれうる: 型の照合は単相でない鍵にだけ掛ける。
        let shape_ok = !o.weak && !f.key.contains('<');
        for (j, p) in o.params.iter().enumerate() {
            let kir_ref = matches!(f.params()[j].1, Ty::Ref(..));
            if p.frozen && (!p.ref_param || p.mut_ref) {
                fail(&mut out, f, format!("frozen の印が共有参照でない引数 {} に付いている", j));
            }
            // 注記の参照の種類は KIR の引数の型と合うこと (注記が緩くて検算が弱くなるのを止める)。
            if shape_ok && kir_ref && !matches!(f.params()[j].1, Ty::Ref(true, _)) && p.mut_ref {
                fail(&mut out, f, format!("引数 {} は KIR で共有参照なのに注記は可変", j));
            }
            if shape_ok && matches!(f.params()[j].1, Ty::Ref(true, _)) && !p.mut_ref {
                fail(&mut out, f, format!("引数 {} は KIR で可変参照なのに注記は可変でない", j));
            }
        }
        st.checked += 1;
        if o.weak {
            st.weak += 1;
            // ソースに定義のある普通の鍵 (閉包・インスタンス・導出・補助の印の無いもの) の弱い注記は別に数える (見出しが読めない・引数の数が合わない形)。
            let k = f.key.as_str();
            if !(k.contains("#c") || k.contains('<') || k.contains('$') || k.starts_with("ksn.") || k.starts_with("dyn.")) {
                st.weak_plain += 1;
            }
        }
        let sfo: Vec<BTreeSet<u32>> = o.params.iter().map(|p| p.sfo.iter().copied().collect()).collect();
        let freg: Vec<Freg> = o
            .params
            .iter()
            .map(|p| p.fld.iter().filter_map(|(k, e, r)| rg_from(r).map(|r| (*k, (r, *e)))).collect())
            .collect();
        // shortcut: 型引数を持つ引数の関数 (`HashMap<K, V>::insert`) では、領域の照合 (戻り値・書き込み先) が型引数の借用の流れを近似しすぎて正しい形を拒むので見送る
        // (出どころ・無効化・排他は掛ける)。見送った関数は `generic_sig_skipped` に数える。
        let generic = o.params.iter().any(|p| !p.tps.is_empty());
        if generic {
            st.generic_sig_skipped += 1;
        }
        let (ds, proven) = check_func(&m.aggs, f, &h, &hdrs, sfo, freg);
        for d in ds.into_iter().filter(|d| !matches!(d.code, "E3002" | "E3003")).filter(|d| !(generic && (d.msg.starts_with("cannot store") || d.msg.starts_with("cannot return a borrow")))) {
            out.push((f.key.clone(), format!("{} {} ({}, b{}#{})", BORROW_MARK, d.msg, d.code, d.line / 65536, d.line % 65536)));
        }
        let want = h.frozen.iter().filter(|x| **x).count();
        let got = proven.iter().filter(|x| **x).count();
        st.frozen_proven += got;
        st.frozen_demoted += want - got;
        if got > 0 {
            st.frozen.insert(f.key.clone(), proven);
        }
    }
    (out, st)
}

/// 署名の注記の形: 注記の関数がモジュールにあること、領域の名前が読めること。
pub fn shape(m: &Module) -> Vec<(String, String)> {
    let mut out = vec![];
    for o in &m.own {
        if !m.funcs.iter().any(|f| f.fqn == o.fqn || f.key == o.fqn) {
            out.push((o.fqn.clone(), format!("{} 署名の注記の関数 {} がモジュールに無い", BORROW_MARK, o.fqn)));
        } else if o.params.iter().any(|p| p.outer.strip_prefix("e:").and_then(|i| i.parse::<usize>().ok()).is_some_and(|i| i >= o.params.len())) || o.params.iter().any(|p| p.fld.iter().any(|(a, b, _)| a >= b) || p.fld.windows(2).any(|w| w[0].0 >= w[1].0) || p.sfo.windows(2).any(|w| w[0] >= w[1])) {
            out.push((o.fqn.clone(), format!("{} 署名の注記 {} の欄 (fld・sfo・省略領域の添字) が不正", BORROW_MARK, o.fqn)));
        } else if hdr_of(o).is_none() || o.params.iter().any(|p| p.fld.iter().any(|(_, _, r)| rg_from(r).is_none())) {
            out.push((o.fqn.clone(), format!("{} 署名の注記 {} の領域の名前が読めない", BORROW_MARK, o.fqn)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{parse_module, print_module};

    fn chk(text: &str) -> Vec<String> {
        let m = parse_module(text).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(print_module(&m), text, "往復");
        check(&m).into_iter().map(|(_, w)| w).collect()
    }

    const ST: &str = "own t.f p0 10111 n:a - - a - - a:%20&'a%20u32\nown t.f p1 10111 n:b - - b - - b:%20&'b%20u32\n";

    fn two_refs(body: &str) -> String {
        format!("kir 2\nown t.f ret 11000 n:a\n{ST}\nfn t.f key=t.f uses=[] panics=never stack=- ret=ref<u32>\n  b0(%0: ref<u32>, %1: ref<u32>):\n    ret {body}\nend t.f\n")
    }

    #[test]
    fn return_of_the_declared_region_passes() {
        assert!(chk(&two_refs("%0")).is_empty());
    }

    #[test]
    fn return_of_an_unrelated_region_is_refused() {
        let e = chk(&two_refs("%1"));
        assert!(e.iter().any(|w| w.contains(BORROW_MARK) && w.contains("cannot return a borrow")), "{e:?}");
    }

    #[test]
    fn outlives_fact_lets_the_longer_region_flow() {
        // 'b: 'a (b は a より長生き) なら b を戻り値の領域 'a として返してよい。
        let t = two_refs("%1").replace("own t.f p0", "own t.f fact n:b n:a\nown t.f p0");
        assert!(chk(&t).is_empty());
    }

    #[test]
    fn returning_a_local_slot_is_refused() {
        let t = "kir 2\nown t.g ret 11000 n:a\n\nfn t.g key=t.g uses=[] panics=never stack=- ret=ref<u32>\n  b0():\n    %0: mutref<u32> = alloca\n    %1: ref<u32> = asshared %0\n    ret %1\nend t.g\n";
        let e = chk(t);
        assert!(e.iter().any(|w| w.contains("reference to a local variable")), "{e:?}");
    }

    const TWO_MUT: &str = "kir 2\nown t.h ret 00000 -\n\nfn t.h key=t.h uses=[] panics=never stack=- ret=unit\n  b0():\n    %0: mutref<u32> = alloca\n    %1: mutref<u32> = reborrow %0\n    %2: mutref<u32> = reborrow %0\n    %3: u32 = const.u32 1\n    %4: unit = store %1, %3\n    %5: unit = store %2, %3\n    %6: unit = const.unit ()\n    ret %6\nend t.h\n";

    #[test]
    fn two_live_mutable_reborrows_of_one_place_are_refused() {
        let e = chk(TWO_MUT);
        assert!(e.iter().any(|w| w.contains("same place twice")), "{e:?}");
    }

    #[test]
    fn sequential_mutable_reborrows_pass() {
        let ok = TWO_MUT.replace("    %2: mutref<u32> = reborrow %0\n", "").replace("    %4: unit = store %1, %3\n    %5: unit = store %2, %3\n", "    %4: unit = store %1, %3\n    %7: mutref<u32> = reborrow %0\n    %5: unit = store %7, %3\n");
        assert!(chk(&ok).is_empty(), "{:?}", chk(&ok));
    }

    const WRITE_THROUGH_PARAM: &str = "kir 2\nown t.w ret 00000 -\nown t.w p0 00110 e:0 - - - - - s:%20&u32\n\nfn t.w key=t.w uses=[] panics=never stack=- ret=unit\n  b0(%0: ref<u32>):\n    %1: u32 = const.u32 1\n    %2: unit = store %0, %1\n    ret %2\nend t.w\n";

    #[test]
    fn writing_through_a_frozen_param_is_refused_but_not_through_an_unmarked_one() {
        assert!(chk(WRITE_THROUGH_PARAM).is_empty(), "frozen の印が無ければこの規則は掛けない");
        let e = chk(&WRITE_THROUGH_PARAM.replace("00110", "00111"));
        assert!(e.iter().any(|w| w.contains("frozen")), "{e:?}");
    }

    #[test]
    fn frozen_mark_on_a_mutable_param_is_refused() {
        let t = WRITE_THROUGH_PARAM.replace("00110", "01111");
        let e = chk(&t);
        assert!(e.iter().any(|w| w.contains("共有参照でない")), "{e:?}");
    }

    #[test]
    fn note_for_a_function_not_in_the_module_is_a_shape_error() {
        let m = parse_module(&WRITE_THROUGH_PARAM.replace("own t.w", "own t.zz")).unwrap();
        assert!(shape(&m).iter().any(|(_, w)| w.contains("モジュールに無い")));
        assert!(shape(&parse_module(WRITE_THROUGH_PARAM).unwrap()).is_empty());
    }

    #[test]
    fn missing_note_or_arity_mismatch_is_refused_not_skipped() {
        // 注記が無い・読めない・引数の数が合わない利用者の関数は、検算から外れず誤りになる (外せない)。
        let none = TWO_MUT.replace("own t.h ret 00000 -\n", "");
        let (e, st) = check_stats(&parse_module(&none).unwrap());
        assert!(e.iter().any(|(_, w)| w.contains("署名の注記が無い")) && st.no_note == 1 && st.checked == 0, "{e:?} {st:?}");
        let (e, st) = check_stats(&parse_module(&two_refs("%1").replace("own t.f p1 10111 n:b - - b - - b:%20&'b%20u32\n", "")).unwrap());
        assert!(e.iter().any(|(_, w)| w.contains("引数の数")) && st.arity_mismatch == 1, "{e:?} {st:?}");
    }

    #[test]
    fn weak_note_passes_arity_but_is_counted() {
        // 弱い注記 (閉包の本体など): 引数の署名を持たないが、検算は掛かり、数に「弱い」と出る。
        let t = "kir 2\nown t.h ret 00001 -\nown t.h p0 00000 e:0 - - - - - _\n\nfn t.h key=t.h uses=[] panics=never stack=- ret=unit\n  b0(%9: u32):\n    %0: mutref<u32> = alloca\n    %1: mutref<u32> = reborrow %0\n    %2: mutref<u32> = reborrow %0\n    %4: unit = store %1, %9\n    %5: unit = store %2, %9\n    %6: unit = const.unit ()\n    ret %6\nend t.h\n";
        let (e, st) = check_stats(&parse_module(t).unwrap());
        assert!(st.weak == 1 && st.checked == 1, "{st:?}");
        assert!(e.iter().any(|(_, w)| w.contains("same place twice")), "弱い注記でも排他は検算する: {e:?}");
    }

    #[test]
    fn note_that_contradicts_the_kir_param_type_is_refused() {
        // KIR の引数が可変参照なのに注記が可変でない (緩い注記で検算を弱める) 形。
        let t = "kir 2\nown t.w ret 00000 -\nown t.w p0 00110 e:0 - - - - - s:%20&u32\n\nfn t.w key=t.w uses=[] panics=never stack=- ret=unit\n  b0(%0: mutref<u32>):\n    %1: unit = const.unit ()\n    ret %1\nend t.w\n";
        assert!(chk(t).iter().any(|w| w.contains("可変参照なのに注記は可変でない")));
    }

    #[test]
    fn frozen_param_read_only_is_proven_and_escaping_demotes_it() {
        let read = "kir 2\nown t.r ret 00000 -\nown t.r p0 00111 e:0 - - - - - s:%20&u32\n\nfn t.r key=t.r uses=[] panics=never stack=- ret=u32\n  b0(%0: ref<u32>):\n    %1: u32 = load %0\n    ret %1\nend t.r\n";
        let (e, st) = check_stats(&parse_module(read).unwrap());
        assert!(e.is_empty() && st.frozen_proven == 1 && st.frozen_demoted == 0 && st.frozen.get("t.r") == Some(&vec![true]), "{e:?} {st:?}");
        // frozen の番地を別のスロットへ書き出す: 由来が追えなくなるので frozen の事実を使わない (誤りにはしない)。
        let esc = "kir 2\nown t.r ret 00000 -\nown t.r p0 00111 e:0 - - - - - s:%20&u32\nown t.r p1 01100 e:1 - - - - - s:%20&mut%20u32\n\nfn t.r key=t.r uses=[] panics=never stack=- ret=unit\n  b0(%0: ref<u32>, %1: mutref<u32>):\n    %2: unit = store %1, %0\n    %3: unit = const.unit ()\n    ret %3\nend t.r\n";
        let (e, st) = check_stats(&parse_module(esc).unwrap());
        assert!(e.is_empty() && st.frozen_proven == 0 && st.frozen_demoted == 1 && st.frozen.is_empty(), "{e:?} {st:?}");
    }

    #[test]
    fn forged_origin_or_link_cannot_hide_a_user_function() {
        use crate::verify::verify_module;
        // origin=rt を利用者の関数に付けても、公理の表にも生成の補助の表にも無い鍵は通らない。
        let body = "  b0():\n    %0: unit = const.unit ()\n    ret %0\n";
        let rt = format!("kir 2\n\nfn t.x key=t.x uses=[] panics=never stack=- ret=unit origin=rt\n{body}end t.x\n");
        assert!(check(&parse_module(&rt).unwrap()).iter().any(|(_, w)| w.contains("署名の注記が無い")), "rt は外れない");
        // `ksn.` 頭の鍵に origin=rt を付けても外れない (`ksn.notes` だけは注釈の命令だけの形なら外れ、本体に別の命令があれば外れない)。
        let ksn = rt.replace("t.x", "ksn.t.x");
        assert!(check(&parse_module(&ksn).unwrap()).iter().any(|(_, w)| w.contains("署名の注記が無い")), "ksn. 頭の rt は外れない");
        let notes = |ins: &str| format!("kir 2\n\nfn ksn.notes key=ksn.notes uses=[] panics=never stack=- ret=unit origin=rt\n  b0():\n    %0: unit = {ins}\n    ret %0\nend ksn.notes\n");
        assert!(check(&parse_module(&notes("eff.note uses[] never")).unwrap()).is_empty(), "ksn.notes は注釈の命令だけなら外れる");
        assert!(check(&parse_module(&notes("const.unit ()")).unwrap()).iter().any(|(_, w)| w.contains("署名の注記が無い")), "ksn.notes でも注釈の命令だけでなければ外れない");
        // link= を付けて本体を持つ関数は通らない (本体のある関数を extern に見せて外す形)。
        let lk = format!("kir 2\n\nfn t.x key=t.x uses=[] panics=never stack=- ret=unit link=l:s\n{body}end t.x\n");
        assert!(verify_module(&parse_module(&lk).unwrap()).iter().any(|(_, w)| w.contains("link=")), "link");
        // 本体のない extern は通る (借用の検算の対象外)。
        let ok = "kir 2\n\nfn t.x key=t.x uses=[] panics=never stack=- ret=unit link=l:s\n  b0():\n    unreachable\nend t.x\n";
        assert!(!verify_module(&parse_module(ok).unwrap()).iter().any(|(_, w)| w.contains("link=")));
    }

    #[test]
    fn own_note_with_odd_fields_is_a_shape_error() {
        let t = WRITE_THROUGH_PARAM.replace("e:0 - - -", "e:9 - - -");
        assert!(shape(&parse_module(&t).unwrap()).iter().any(|(_, w)| w.contains("不正")));
    }

    #[test]
    fn arbitrary_fqn_and_items_round_trip() {
        // 空白・引用符・コンマ・セミコロン・% を含む名前でも、印字 → 読み戻しが一致する。
        let mut m = parse_module(&two_refs("%0")).unwrap();
        let weird = "t.@\"k a,b;c%d\".f";
        m.own[0].fqn = weird.to_string();
        m.own[0].facts = vec![("n:a b".to_string(), "n:c,d".to_string())];
        m.own[0].ret_rg = Some("n:x;y".to_string());
        m.own[0].params[0].tps = vec!["T,1".to_string(), "U V".to_string()];
        m.own[0].params[0].inner = vec!["n:p q".to_string(), "e:1".to_string()];
        m.own[0].params[0].fld = vec![(0, 8, "n:a;b".to_string())];
        m.own[0].params[0].text = "x y: &'a u32,%".to_string();
        let text = print_module(&m);
        let back = parse_module(&text).unwrap();
        assert_eq!(back.own, m.own);
        assert_eq!(print_module(&back), text);
        // 空の FQN・空の要素も。
        m.own[0].fqn = String::new();
        m.own[0].params[0].tps = vec![String::new()];
        let text = print_module(&m);
        assert_eq!(parse_module(&text).unwrap().own, m.own);
    }

    #[test]
    fn own_lines_round_trip_through_print_and_parse() {
        let text = two_refs("%0").replace("own t.f p0", "own t.f fact n:b static\nown t.f p0").replace("n:a - - a - - a:", "n:a n:b,e:3 T,U a,b 8:16:n:a;24:32:static 0,8 a:");
        let m = parse_module(&text).unwrap();
        assert_eq!(m.own.len(), 1);
        let p = &m.own[0].params[0];
        assert_eq!((p.inner.len(), p.tps.len(), p.lts.len(), p.fld.len(), p.sfo.len()), (2, 2, 2, 2, 2));
        assert_eq!(print_module(&m), text);
    }

    #[test]
    fn malformed_own_lines_are_parse_errors() {
        for bad in ["own t.f p0 10111 n:a - - a - - a:%20&'a%20u32", "own t.f ret 11 -", "own t.f ret 11000 n:a\nown t.f p1 10111 n:a - - a - - x:%20u32"] {
            let t = format!("kir 2\n{bad}\n");
            assert!(parse_module(&t).is_err(), "{bad}");
        }
    }
}
