//! `panics never` の関数の `Trap` 付きの `+` / `-` の溢れないことの確かめ (証明の段 A-1。設計_証明の導入.md 2.1)。
//! 前段 (`arith_proof.rs`) の判定は信じず、KIR の文面だけから確かめる。検算器の入力は SSA なので「変数が途中で変わる」ことが無く、
//! 証拠は支配する分岐の辺から取る。
//!
//! 証拠: `br_if %c, S, E` の `S` (または `E`) への入る辺がその 1 本だけ (到達できる前任が 1 つ。入口の 0 番は外から入るので数に入れる) なら、
//! `S` に支配されるブロックの中では `%c` が真 (偽) だったことが成り立つ。`%c` が `cmp` (と `not`・`and`・`or`) の結果なら、そこから `x < y` などの事実が取れる。
//! 事実の値は SSA の値で、定義が分岐を支配する (`dom::check`)。分岐から使いまでに値が作り直されることは無い:
//! 作り直す定義 `D` は分岐を支配し、したがって `S` を支配する (`S` の入り辺は分岐の 1 本だけ) ので、`D` から `S` を通らずに `S` に支配される場所へは行けない。
//! 確かめる形: `x + k` / `k + x` (k は 0 以上の定数) は `x` の上限 + k が型の最大以下、`x - k` は `x` の下限 - k が型の最小以上。
//! 上限・下限は `x < y` (y が定数 c なら c - 1、そうでなければ最大 - 1)・`x <= c`・`x > y`・`x >= c`・`x == c`・`x != 最小 / 最大` から取る。
//! 128 ビットの型・範囲外の定数は確かめない (拒む)。
//!
//! 契約 (`Module.contracts`、設計_証明の導入 2.4): 同じ事実で、(1) 契約のある関数を呼ぶ直前に `pre` の各項が成り立つこと、
//! (2) 自分に `post` があれば各 `ret` で各項が成り立つことも確かめる。自分の `pre` は入口の事実 (`CTerm::entry_facts`、前段と同じ導出)。
//! 項は数学上の整数の比較: 値どうしは `x - y` の区間、定数との比較は `x` の型の範囲と事実の区間。`len()` の項は `&[T]` の入口の引数の `field v, +8` (仮の値番号にそろえる) だけが値になる。`result.len()` は示さない。

use std::collections::HashMap;

use super::dom::{succs, Dom};
use crate::kir::{cc_bounds, cc_flip, cc_holds, operands, AggDef, Aop, BoolOp, CSide, Cc, Contract, FSide, Func, Mode, Module, Op, Pointee, Term, Ty, VId};

/// 検算器の拒否の文面の目印 (`verify_module` が付ける。前段が示した形の食い違いを内部エラーにする側が読む)。
pub const K12_MARK: &str = "panics never の関数の算術・契約の確かめ:";

#[derive(Clone, Copy, PartialEq)]
struct Fact {
    cc: Cc,
    ty: Ty,
    a: VId,
    b: VId,
}

fn negate(cc: Cc) -> Cc {
    match cc {
        Cc::Lt => Cc::Ge,
        Cc::Le => Cc::Gt,
        Cc::Gt => Cc::Le,
        Cc::Ge => Cc::Lt,
        Cc::Eq => Cc::Ne,
        Cc::Ne => Cc::Eq,
    }
}

fn flip(cc: Cc) -> Cc {
    match cc {
        Cc::Lt => Cc::Gt,
        Cc::Le => Cc::Ge,
        Cc::Gt => Cc::Lt,
        Cc::Ge => Cc::Le,
        c => c,
    }
}

/// `&[T]` / `&str` のファットポインタの集成体 (欄 `ptr@0`・`len@8`)。
fn is_fat(d: Option<&AggDef>) -> bool {
    d.is_some_and(|d| d.name == "fat" && matches!(&d.kind, crate::kir::AggKind::Struct(fs) if fs.iter().any(|f| f.off == 8 && f.ty == Ty::Usize)))
}

fn succs_all(f: &Func, b: usize) -> Vec<usize> {
    let ts = match &f.blocks[b].term {
        Term::Br((t, _)) => vec![*t],
        Term::BrIf(_, (t, _), (e, _)) => vec![*t, *e],
        Term::Ret(_) | Term::Unreachable => vec![],
    };
    ts.into_iter().filter(|&t| t < f.blocks.len()).collect()
}

struct Cx<'a> {
    f: &'a Func,
    aggs: &'a [AggDef],
    /// 範囲型の欄を読んだ値の区間の事実 (`v >= lo`・`v <= hi`。値の性質なので、どのブロックでも成り立つ)。定数の右辺は `consts` に足した仮の値番号。
    rfacts: Vec<Fact>,
    dom: Dom,
    defs: HashMap<VId, &'a Op>,
    consts: HashMap<VId, i128>,
    /// 値 → 定義のあるブロック。
    defblk: HashMap<VId, usize>,
    /// ブロック引数の値 → (ブロック, 引数の位置)。
    params: HashMap<VId, (usize, usize)>,
    /// ブロックごとの、到達できる前任からの入る辺 (前任, 渡す引数)。
    incoming: Vec<Vec<(usize, &'a [VId])>>,
    /// 入る辺の数 (入口は外から 1 本入る)。
    npred: Vec<usize>,
    memo: Vec<Option<Vec<Fact>>>,
    busy: Vec<bool>,
    /// 入口で成り立つ事実 (自分の `pre`。入口へ戻る辺があるときは空)。定数の右辺は `consts` に足した仮の値番号。
    entry: Vec<Fact>,
    /// 値 → 型 (引数・命令の結果)。
    vty: HashMap<VId, Ty>,
    /// `&[T]` (`fat`) の入口の引数の値 → その `len()` を表す仮の値番号。入口の引数は関数の間ずっと同じ値で、`field v, +8` はその純粋な読み出しなので、
    /// 同じ引数の `field v, +8` はすべて同じ値 (`canon`)。仮の値番号は比較の事実と契約の `len()` の項の値になる (入口へ戻る辺があるときは作らない)。
    lenv: HashMap<VId, VId>,
    canon: HashMap<VId, VId>,
}

/// 契約の項の片辺を値に直したもの: 値 ± 定数、または定数。
#[derive(Clone, Copy)]
enum Lin {
    N(VId, i128),
    C(i128),
}

impl Lin {
    fn shift(self, k: i128) -> Lin {
        match self {
            Lin::N(x, a) => Lin::N(x, a + k),
            Lin::C(a) => Lin::C(a + k),
        }
    }
}

impl<'a> Cx<'a> {
    fn new(aggs: &'a [AggDef], f: &'a Func, me: Option<&Contract>) -> Cx<'a> {
        let n = f.blocks.len();
        let dom = Dom::new(n, &|b| succs(f, b));
        let mut defs = HashMap::new();
        let mut consts = HashMap::new();
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            defs.insert(i.dst, &i.op);
            if let Op::Const(v) = &i.op {
                // 範囲外の整数の定数は (verify が拒むが) 事実にも使わない。
                if !i.ty.is_int() || i.ty.in_range(*v) {
                    consts.insert(i.dst, *v);
                }
            }
        }
        let mut params = HashMap::new();
        let mut defblk = HashMap::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (k, (v, _)) in b.params.iter().enumerate() {
                params.insert(*v, (bi, k));
                defblk.insert(*v, bi);
            }
            for i in &b.insts {
                defblk.insert(i.dst, bi);
            }
        }
        let mut incoming: Vec<Vec<(usize, &[VId])>> = vec![vec![]; n];
        let mut npred = vec![0usize; n];
        npred[0] = 1;
        for b in (0..n).filter(|&b| dom.reachable(b)) {
            match &f.blocks[b].term {
                Term::Br((t, a)) if *t < n => incoming[*t].push((b, a)),
                Term::BrIf(_, (t, a), (e, c)) => {
                    if *t < n {
                        incoming[*t].push((b, a));
                    }
                    if *e < n {
                        incoming[*e].push((b, c));
                    }
                }
                _ => {}
            }
            for t in succs_all(f, b) {
                npred[t] += 1;
            }
        }
        let mut vty: HashMap<VId, Ty> = f.blocks.iter().flat_map(|b| b.params.iter().copied()).collect();
        vty.extend(f.blocks.iter().flat_map(|b| &b.insts).map(|i| (i.dst, i.ty)));
        let mut entry = vec![];
        let mut next = u32::MAX;
        let mut lenv = HashMap::new();
        let mut canon = HashMap::new();
        if incoming[0].is_empty() {
            for &(v, t) in f.params() {
                if matches!(t, Ty::Agg(i) if is_fat(aggs.get(i as usize))) {
                    next -= 1;
                    lenv.insert(v, next);
                    vty.insert(next, Ty::Usize);
                }
            }
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Field { a, off: 8 } = &i.op {
                    if let Some(&l) = lenv.get(a) {
                        canon.insert(i.dst, l);
                    }
                }
            }
        }
        if let (Some(c), true) = (me, incoming[0].is_empty()) {
            // 引数の並びの後ろに、`&[T]` の引数の `len()` の仮の引数 (`np + i`) を足す。
            let np = f.params().len();
            let mut ps: Vec<Option<(VId, Ty)>> = f.params().iter().map(|&p| Some(p)).collect();
            ps.extend(f.params().iter().map(|(v, _)| lenv.get(v).map(|&l| (l, Ty::Usize))));
            for t in &c.pre {
                for (cc, l, r) in t.len_as_param(np).entry_facts() {
                    let FSide::P(i) = l else { continue };
                    let Some((a, ty)) = ps.get(i).copied().flatten() else { continue };
                    if !ty.is_int() || ty.bits() > 64 {
                        continue;
                    }
                    let b = match r {
                        FSide::P(j) => match ps.get(j).copied().flatten() {
                            Some((b, tb)) if tb == ty => b,
                            _ => continue,
                        },
                        FSide::K(k) => {
                            next -= 1;
                            consts.insert(next, k);
                            next
                        }
                    };
                    entry.push(Fact { cc, ty, a, b });
                }
            }
        }
        let mut cx = Cx { f, aggs, rfacts: vec![], dom, defs, consts, defblk, params, incoming, npred, memo: vec![None; n], busy: vec![false; n], entry, vty, lenv, canon };
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            let Some((lo, hi)) = cx.range_of_val(i.dst) else { continue };
            if !i.ty.is_int() || i.ty.bits() > 64 || lo < i.ty.min() || hi > i.ty.max() {
                continue;
            }
            for (cc, k) in [(Cc::Ge, lo), (Cc::Le, hi)] {
                next -= 1;
                cx.consts.insert(next, k);
                cx.rfacts.push(Fact { cc, ty: i.ty, a: i.dst, b: next });
            }
        }
        cx
    }

    /// 値 `v` が範囲型の欄の読み出し (`field` か、`fieldaddr` した参照の `load`) なら、その型の区間。範囲型の値は `make` / `setfield` / `store` が区間に収まる値でしか作らない
    /// (`range_unproven` が確かめる) ので、読んだ値は区間に収まる。メモリの読み書きを `unsafe` で直にする所と、他の言語の関数 (FFI) が書く所は、この確かめの外。
    fn range_of_val(&self, v: VId) -> Option<(i128, i128)> {
        let agg_range = |t: Option<&Ty>, by_ref: bool| match t {
            Some(Ty::Agg(i)) if !by_ref => self.aggs.get(*i as usize).and_then(|d| d.range),
            Some(Ty::Ref(_, Pointee::Agg(i))) if by_ref => self.aggs.get(*i as usize).and_then(|d| d.range),
            _ => None,
        };
        match self.defs.get(&v).copied()? {
            Op::Field { a, off: 0 } => agg_range(self.vty.get(a), false),
            Op::Load(p) => match self.defs.get(p).copied()? {
                Op::FieldAddr { a, off: 0 } => agg_range(self.vty.get(a), true),
                _ => None,
            },
            _ => None,
        }
    }

    /// 値 `v` が `[lo, hi]` に収まると、ブロック `bi` で言えるか (定数・範囲型の欄の読み出し・支配する分岐の比較)。
    fn within(&mut self, v: VId, bi: usize, lo: i128, hi: i128) -> bool {
        if let Some(&k) = self.consts.get(&v) {
            return lo <= k && k <= hi;
        }
        let facts = self.facts_at(bi);
        self.term_holds(Cc::Ge, Lin::N(v, 0), Lin::C(lo), &facts) && self.term_holds(Cc::Le, Lin::N(v, 0), Lin::C(hi), &facts)
    }

    /// 値 `c` が `truth` のときに成り立つ事実 (`cmp`・`not`・`and`・`or`・bool のブロック引数を辿る。深さの上限つき)。
    /// bool のブロック引数 (`&&` `||` の合流) は、真偽がありうる入る辺すべてで成り立つ事実 (その辺の引数の事実 + その前任で成り立つ事実) の共通部分。
    fn val_facts(&mut self, c: VId, truth: bool, depth: u32) -> Vec<Fact> {
        if depth > 8 {
            return vec![];
        }
        let op = self.defs.get(&c).copied();
        match op {
            Some(Op::Cmp { cc, ty, a, b }) if !ty.is_float() => vec![Fact { cc: if truth { *cc } else { negate(*cc) }, ty: *ty, a: self.cn(*a), b: self.cn(*b) }],
            Some(Op::Not(x)) => self.val_facts(*x, !truth, depth + 1),
            Some(Op::Bool(BoolOp::And, x, y)) if truth => [self.val_facts(*x, true, depth + 1), self.val_facts(*y, true, depth + 1)].concat(),
            Some(Op::Bool(BoolOp::Or, x, y)) if !truth => [self.val_facts(*x, false, depth + 1), self.val_facts(*y, false, depth + 1)].concat(),
            Some(_) => vec![],
            None => {
                let Some(&(jb, k)) = self.params.get(&c) else { return vec![] };
                let edges: Vec<(usize, VId)> = self.incoming[jb].iter().filter_map(|(p, a)| a.get(k).map(|v| (*p, *v))).collect();
                let mut acc: Option<Vec<Fact>> = None;
                for (p, v) in edges {
                    if self.consts.get(&v).is_some_and(|&x| (x != 0) != truth) {
                        continue;
                    }
                    let mut fs = self.val_facts(v, truth, depth + 1);
                    fs.extend(self.facts_at(p));
                    // 辺の時点の値は、辺の後 (`jb` の引数の付け替え・`jb` の中・`jb` に支配される閉路の本体) で作り直されうる。
                    // 事実に現れる値は定数か、定義が `jb` に支配されない (`jb` 自身も含めない) ものだけを残す。
                    // `jb` の最後の通過より後に定義 `db` を通るには、`jb` を通らずに `db` へ着く道が要る。`jb` は使いを支配するので、
                    // そのような `db` は `jb` に支配される。支配されない値は、最後の通過の時点のものがそのまま使いに届く
                    // (`a && b` の右辺の中で定義した値 `b.len()` の `i < len` もここで残る)。
                    fs.retain(|x| [x.a, x.b].iter().all(|v| self.consts.contains_key(v) || self.lenv.values().any(|l| l == v) || self.defblk.get(v).is_some_and(|&db| !self.dom.dominates(jb, db))));
                    acc = Some(match acc {
                        None => fs,
                        Some(prev) => prev.into_iter().filter(|x| fs.contains(x)).collect(),
                    });
                }
                acc.unwrap_or_default()
            }
        }
    }

    /// ブロック `s` に入る辺が 1 本だけのとき、その辺 (`br_if` の真か偽の側) で成り立つ事実。
    fn edge_facts(&mut self, s: usize) -> Vec<Fact> {
        if let Some(m) = &self.memo[s] {
            return m.clone();
        }
        if self.busy[s] || s == 0 || self.npred[s] != 1 {
            return vec![];
        }
        let Some(&(p, _)) = self.incoming[s].first() else { return vec![] };
        let Term::BrIf(c, (t, _), (e, _)) = &self.f.blocks[p].term else { return vec![] };
        let (c, truth) = (*c, *t == s);
        if t == e {
            return vec![];
        }
        self.busy[s] = true;
        let fs = self.val_facts(c, truth, 0);
        self.busy[s] = false;
        self.memo[s] = Some(fs.clone());
        fs
    }

    /// ブロック `b` を支配するブロックの辺の事実の和 (`b` の中で成り立つ)。
    fn facts_at(&mut self, b: usize) -> Vec<Fact> {
        let mut out = self.entry.clone();
        out.extend(self.rfacts.iter().copied());
        for s in 0..self.f.blocks.len() {
            if self.dom.dominates(s, b) {
                out.extend(self.edge_facts(s));
            }
        }
        out
    }
}

/// 関数 `f` の、証拠の無い義務の一覧 (メッセージ)。`panics never` の関数にだけ呼ぶ。義務は 3 つ。
/// (1) `Trap` 付きの `+` / `-` が溢れない。(2) 契約 (`m.contracts`) のある関数を呼ぶ直前に、その `pre` の各項が成り立つ。
/// (3) 自分に `post` があれば、各 `ret` でその各項が成り立つ。`pre` は入口の事実で、(1)(3) の証拠にも使う。
pub fn unproven(m: &Module, f: &Func) -> Vec<String> {
    let me = m.contracts.iter().find(|c| c.key == f.key);
    let callee_of = |op: &Op| match op {
        Op::Call { callee, .. } => m.contracts.iter().find(|c| c.key == *callee && !c.pre.is_empty()),
        _ => None,
    };
    let has_site = f.blocks.iter().flat_map(|b| &b.insts).any(|i| matches!(i.op, Op::Arith { mode: Mode::Trap, op: Aop::Add | Aop::Sub | Aop::Div | Aop::Rem, .. } | Op::IndexCheck { .. }) || callee_of(&i.op).is_some());
    let has_post = me.is_some_and(|c| !c.post.is_empty());
    if !(has_site || has_post) || f.blocks.is_empty() {
        return vec![];
    }
    let mut cx = Cx::new(&m.aggs, f, me);
    let mut bad = vec![];
    for (bi, b) in f.blocks.iter().enumerate() {
        if !cx.dom.reachable(bi) {
            continue;
        }
        for i in &b.insts {
            if let Some(c) = callee_of(&i.op) {
                let Op::Call { callee, args } = &i.op else { continue };
                let facts = cx.facts_at(bi);
                let ok = c.pre.iter().all(|t| {
                    let sub = |s: CSide| match s {
                        CSide::Param(k, a) => args.get(k).map(|&v| cx.lin(v).shift(a)),
                        CSide::Const(k) => Some(Lin::C(k)),
                        // `&[T]` の入口の引数をそのまま渡すときだけ、その `len()` が値になる。
                        CSide::Len(k, a) => args.get(k).and_then(|v| cx.lenv.get(v)).map(|&l| Lin::N(l, a)),
                        _ => None,
                    };
                    matches!((sub(t.l), sub(t.r)), (Some(l), Some(r)) if cx.term_holds(t.cc, l, r, &facts))
                });
                if !ok {
                    bad.push(format!("{}: b{} の %{} ({} の呼び出し) の pre が支配する分岐の事実から読み取れない", f.key, bi, i.dst, callee));
                }
                continue;
            }
            // 添字の境界検査 `index.check i, len`: `i < len` と言えること (範囲型の欄の区間・支配する分岐の比較・定数から)。`len` が定数の配列の添字だけが通る
            // (`Vec` やスライスの長さは書き換わりうるので、長さの同一性の証拠 (設計 E4) を入れるまで示さない)。
            if let Op::IndexCheck { i: ix, len } = &i.op {
                let facts = cx.facts_at(bi);
                if !(cx.consts.contains_key(len) && cx.term_holds(Cc::Lt, cx.lin(*ix), cx.lin(*len), &facts)) {
                    bad.push(format!("{}: b{} の %{} (index.check) に i < 長さ の証拠がない", f.key, bi, i.dst));
                }
                continue;
            }
            // `/` `%`: 除数が 1 以上と言えること (0 除算も、符号つきの `MIN / -1` の溢れも起きない)。範囲型の欄 (`NonZero`) の区間・支配する分岐の比較・定数から。
            if let Op::Arith { op: dop @ (Aop::Div | Aop::Rem), mode: Mode::Trap, b: rhs, .. } = &i.op {
                let facts = cx.facts_at(bi);
                if !cx.term_holds(Cc::Gt, cx.lin(*rhs), Lin::C(0), &facts) {
                    bad.push(format!("{}: b{} の %{} ({} trap) の除数が 1 以上と読み取れない", f.key, bi, i.dst, dop.name()));
                }
                continue;
            }
            let Op::Arith { op: op @ (Aop::Add | Aop::Sub), mode: Mode::Trap, a, b: rhs } = &i.op else { continue };
            let facts = cx.facts_at(bi);
            // 事実は `&[T]` の引数の `field v, +8` を仮の値番号にそろえてあるので、被演算子も同じくそろえる。
            if !proven(i.ty, *op == Aop::Add, cx.cn(*a), cx.cn(*rhs), &cx.consts, &facts) {
                bad.push(format!("{}: b{} の %{} ({} trap) に溢れないことの証拠がない", f.key, bi, i.dst, op.name()));
            }
        }
        if let (Some(c), Term::Ret(v)) = (me, &b.term) {
            let facts = cx.facts_at(bi);
            let res = cx.result_lin(*v);
            let ps = f.params();
            let ok = c.post.iter().all(|t| {
                let sub = |s: CSide| match s {
                    CSide::Param(k, a) => ps.get(k).map(|&(v, _)| cx.lin(v).shift(a)),
                    CSide::Result(a) => Some(res.shift(a)),
                    CSide::Const(k) => Some(Lin::C(k)),
                    CSide::Len(k, a) => ps.get(k).and_then(|(v, _)| cx.lenv.get(v)).map(|&l| Lin::N(l, a)),
                };
                matches!((sub(t.l), sub(t.r)), (Some(l), Some(r)) if cx.term_holds(t.cc, l, r, &facts))
            });
            if !ok {
                bad.push(format!("{}: b{} の ret で post が支配する分岐の事実と入口の pre から読み取れない", f.key, bi));
            }
        }
    }
    bad
}

/// 範囲型 (`AggDef.range`) の値を作る所ごとの確かめ (全関数に呼ぶ)。範囲型の欄を読んだ値は区間に収まる (`range_of_val`) と事実にするための裏づけで、
/// (1) `make` の欄の値、(2) `setfield` の値、(3) `fieldaddr` した範囲型の欄への `store` の値が、区間に収まると言えること。
/// `fieldaddr` した欄の番地は `load` と `store` にだけ使える (番地を別の所へ渡すと、先で区間の外の値を書かれうるので拒む)。
pub fn range_unproven(m: &Module, f: &Func) -> Vec<String> {
    if m.aggs.iter().all(|d| d.range.is_none()) || f.blocks.is_empty() {
        return vec![];
    }
    let mut cx = Cx::new(&m.aggs, f, None);
    let range_of_ty = |t: Option<&Ty>| match t {
        Some(Ty::Agg(i)) | Some(Ty::Ref(_, Pointee::Agg(i))) => m.aggs.get(*i as usize).and_then(|d| d.range),
        _ => None,
    };
    let mut bad = vec![];
    // 範囲型の欄の番地 (`fieldaddr`) の値と、その型の区間。
    let mut addrs: Vec<(VId, (i128, i128))> = vec![];
    for (bi, b) in f.blocks.iter().enumerate() {
        if !cx.dom.reachable(bi) {
            continue;
        }
        for i in &b.insts {
            match &i.op {
                Op::Make { variant: None, fields } => {
                    if let Some((lo, hi)) = range_of_ty(Some(&i.ty)) {
                        if !(fields.len() == 1 && cx.within(fields[0], bi, lo, hi)) {
                            bad.push(format!("{}: b{} の %{} (make) の値が範囲型の区間 {}..={} に収まると読み取れない", f.key, bi, i.dst, lo, hi));
                        }
                    }
                }
                Op::SetField { a, v, .. } => {
                    if let Some((lo, hi)) = range_of_ty(cx.vty.get(a)) {
                        if !cx.within(*v, bi, lo, hi) {
                            bad.push(format!("{}: b{} の %{} (setfield) の値が範囲型の区間 {}..={} に収まると読み取れない", f.key, bi, i.dst, lo, hi));
                        }
                    }
                }
                Op::FieldAddr { a, .. } => {
                    if let Some(r) = range_of_ty(cx.vty.get(a)) {
                        addrs.push((i.dst, r));
                    }
                }
                _ => {}
            }
        }
    }
    if addrs.is_empty() {
        return bad;
    }
    for (bi, b) in f.blocks.iter().enumerate() {
        if !cx.dom.reachable(bi) {
            continue;
        }
        for i in &b.insts {
            let ops = operands(&i.op);
            for &(d, (lo, hi)) in addrs.iter().filter(|(d, _)| ops.contains(d)) {
                match &i.op {
                    Op::Load(p) if *p == d => {}
                    Op::Store { ptr, val } if *ptr == d && *val != d => {
                        if !cx.within(*val, bi, lo, hi) {
                            bad.push(format!("{}: b{} の %{} (store) の値が範囲型の区間 {}..={} に収まると読み取れない", f.key, bi, i.dst, lo, hi));
                        }
                    }
                    _ => bad.push(format!("{}: b{} の %{} が範囲型の欄の番地 %{} を load と store 以外に使う", f.key, bi, i.dst, d)),
                }
            }
        }
        let t_ops: Vec<VId> = match &b.term {
            Term::Br((_, a)) => a.clone(),
            Term::BrIf(c, (_, a), (_, e)) => [vec![*c], a.clone(), e.clone()].concat(),
            Term::Ret(v) => vec![*v],
            Term::Unreachable => vec![],
        };
        for (d, _) in addrs.iter().filter(|(d, _)| t_ops.contains(d)) {
            bad.push(format!("{}: b{} の終端が範囲型の欄の番地 %{} を渡す", f.key, bi, d));
        }
    }
    bad
}

impl Cx<'_> {
    /// `field v, +8` (`&[T]` の入口の引数の長さ) を、その引数の仮の値番号にそろえる。
    fn cn(&self, v: VId) -> VId {
        self.canon.get(&v).copied().unwrap_or(v)
    }

    /// 値を `値 ± 0` か定数にする。
    fn lin(&self, v: VId) -> Lin {
        self.consts.get(&v).map_or(Lin::N(v, 0), |&k| Lin::C(k))
    }

    /// `ret` の値 `v` を数学上の整数の式にする: 溢れの無い (`Trap`) `x ± 定数` は `x ± k`、定数は定数、それ以外は値そのもの。
    fn result_lin(&self, v: VId) -> Lin {
        if let Some(Op::Arith { op: op @ (Aop::Add | Aop::Sub), mode: Mode::Trap, a, b }) = self.defs.get(&v).copied() {
            match (op, self.lin(*a), self.lin(*b)) {
                (Aop::Add, Lin::N(x, p), Lin::C(q)) | (Aop::Add, Lin::C(q), Lin::N(x, p)) => return Lin::N(x, p + q),
                (Aop::Sub, Lin::N(x, p), Lin::C(q)) => return Lin::N(x, p - q),
                (Aop::Add, Lin::C(p), Lin::C(q)) => return Lin::C(p + q),
                (Aop::Sub, Lin::C(p), Lin::C(q)) => return Lin::C(p - q),
                _ => {}
            }
        }
        self.lin(v)
    }

    /// 型が 64 ビット以下の整数の値だけを扱う。
    fn int_ty(&self, v: VId) -> Option<Ty> {
        self.vty.get(&v).copied().filter(|t| t.is_int() && t.bits() <= 64)
    }

    /// `l cc r` が `facts` から言えるか。値どうしは `x - y` の区間 (同じ値なら 0)、片方が定数なら値の区間 (型の範囲と事実) で決める。
    fn term_holds(&self, cc: Cc, l: Lin, r: Lin, facts: &[Fact]) -> bool {
        // 事実の側は `field v, +8` を仮の値番号にそろえてあるので、義務の側の値も同じくそろえる。
        let cl = |t: Lin| match t {
            Lin::N(x, a) => Lin::N(self.cn(x), a),
            c => c,
        };
        match (cl(l), cl(r)) {
            (Lin::C(a), Lin::C(b)) => cc_holds(cc, Some(a), Some(a), b),
            (Lin::N(x, a), Lin::N(y, b)) => {
                let Some(t) = self.int_ty(x).filter(|t| self.int_ty(y) == Some(*t)) else { return false };
                let (mut lo, mut hi) = if x == y { (Some(0), Some(0)) } else { (None, None) };
                for f in facts.iter().filter(|f| f.ty == t) {
                    let c = if (f.a, f.b) == (x, y) {
                        f.cc
                    } else if (f.a, f.b) == (y, x) {
                        cc_flip(f.cc)
                    } else {
                        continue;
                    };
                    let (l2, h2) = cc_bounds(c, 0);
                    lo = lo.max(l2);
                    hi = match (hi, h2) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                }
                cc_holds(cc, lo, hi, b - a)
            }
            (Lin::N(x, a), Lin::C(k)) => self.var_holds(cc, x, k - a, facts),
            (Lin::C(k), Lin::N(y, b)) => self.var_holds(cc_flip(cc), y, k - b, facts),
        }
    }

    /// `x cc d` が言えるか: `x` の型の範囲と、`x` を定数と比べる事実から作る区間 (と `x != d` の事実)。
    fn var_holds(&self, cc: Cc, x: VId, d: i128, facts: &[Fact]) -> bool {
        let x = self.cn(x);
        let Some(t) = self.int_ty(x) else { return false };
        let (mut lo, mut hi) = (Some(t.min()), Some(t.max()));
        for f in facts.iter().filter(|f| f.ty == t) {
            let (c, y) = if f.a == x {
                (f.cc, f.b)
            } else if f.b == x {
                (cc_flip(f.cc), f.a)
            } else {
                continue;
            };
            let Some(k) = self.consts.get(&y).copied().filter(|&k| k >= t.min() && k <= t.max()) else { continue };
            if c == Cc::Ne && cc == Cc::Ne && k == d {
                return true;
            }
            let (l2, h2) = cc_bounds(c, k);
            lo = lo.max(l2);
            hi = match (hi, h2) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
        cc_holds(cc, lo, hi, d)
    }
}

fn proven(t: Ty, add: bool, a: VId, b: VId, consts: &HashMap<VId, i128>, facts: &[Fact]) -> bool {
    if !t.is_int() || t.bits() > 64 {
        return false;
    }
    let (min, max) = (t.min(), t.max());
    let k_ok = |v: VId| consts.get(&v).copied().filter(|&k| k >= 0 && k <= max);
    let (x, k) = match (k_ok(b), if add { k_ok(a) } else { None }) {
        (Some(k), _) => (a, k),
        (None, Some(k)) => (b, k),
        _ => return false,
    };
    let (mut lo, mut hi) = (min, max);
    if let Some(&c) = consts.get(&x) {
        lo = c;
        hi = c;
    }
    for f in facts.iter().filter(|f| f.ty == t) {
        // `x cc y` の形にそろえる (x が右なら向きを反す)。
        let (cc, y) = if f.a == x {
            (f.cc, f.b)
        } else if f.b == x {
            (flip(f.cc), f.a)
        } else {
            continue;
        };
        let c = consts.get(&y).copied().filter(|&c| c >= min && c <= max);
        match (cc, c) {
            (Cc::Lt, Some(c)) => hi = hi.min(c - 1),
            (Cc::Lt, None) => hi = hi.min(max - 1),
            (Cc::Le, Some(c)) => hi = hi.min(c),
            (Cc::Gt, Some(c)) => lo = lo.max(c + 1),
            (Cc::Gt, None) => lo = lo.max(min + 1),
            (Cc::Ge, Some(c)) => lo = lo.max(c),
            (Cc::Eq, Some(c)) => {
                lo = lo.max(c);
                hi = hi.min(c);
            }
            (Cc::Ne, Some(c)) if c == min => lo = lo.max(min + 1),
            (Cc::Ne, Some(c)) if c == max => hi = hi.min(max - 1),
            _ => {}
        }
    }
    if add {
        hi + k <= max
    } else {
        lo - k >= min
    }
}

#[cfg(test)]
mod tests {
    use crate::kir::{parse_module, Module};

    fn module(args: &str, body: &str) -> Module {
        let text = format!("kir 2\n\nfn t.f key=t.f uses=[] panics=never stack=- ret=u8\n{args}\n{body}end t.f\n");
        parse_module(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn errs(m: &Module) -> Vec<String> {
        m.funcs.iter().flat_map(|f| super::unproven(m, f)).collect()
    }

    const ARGS: &str = "  b0(%0: u8, %1: u8):";

    /// `if i < n { i + 1 } else { 0 }` は通り、条件を落とすと拒む。
    #[test]
    fn add_one_after_lt_is_proven_and_without_it_is_not() {
        let ok = "    %2: bool = icmp.lt.u8 %0, %1\n    br_if %2, b1(), b2()\n  b1():\n    %3: u8 = const.u8 1\n    %4: u8 = add.u8.trap %0, %3\n    ret %4\n  b2():\n    %5: u8 = const.u8 0\n    ret %5\n";
        assert!(errs(&module(ARGS, ok)).is_empty(), "{:?}", errs(&module(ARGS, ok)));
        let no = "    %3: u8 = const.u8 1\n    %4: u8 = add.u8.trap %0, %3\n    ret %4\n";
        assert_eq!(errs(&module(ARGS, no)).len(), 1);
        // 偽の枝 (i >= n) では証拠にならない。
        let wrong = "    %2: bool = icmp.lt.u8 %0, %1\n    br_if %2, b2(), b1()\n  b1():\n    %3: u8 = const.u8 1\n    %4: u8 = add.u8.trap %0, %3\n    ret %4\n  b2():\n    %5: u8 = const.u8 0\n    ret %5\n";
        assert_eq!(errs(&module(ARGS, wrong)).len(), 1);
    }

    /// `a > 5 && b >= 2` の合流 (bool のブロック引数) からも、真の枝では両方の事実が取れる。`||` の偽の枝・片方しか成り立たない枝では取れない。
    #[test]
    fn facts_flow_through_short_circuit_joins() {
        let and = |use_val: &str| format!("    %2: u8 = const.u8 5\n    %3: bool = icmp.gt.u8 %0, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: u8 = const.u8 2\n    %5: bool = icmp.ge.u8 %1, %4\n    br b3(%5)\n  b2():\n    %6: bool = const.bool false\n    br b3(%6)\n  b3(%7: bool):\n    br_if %7, b4(), b5()\n  b4():\n    %8: u8 = sub.u8.trap {use_val}, %2\n    ret %8\n  b5():\n    ret %2\n");
        assert!(errs(&module(ARGS, &and("%0"))).is_empty(), "{:?}", errs(&module(ARGS, &and("%0"))));
        // `b - 5` は b >= 2 だけでは足りない。
        assert_eq!(errs(&module(ARGS, &and("%1"))).len(), 1);
        // 真偽を取り違えて偽の枝に置くと拒む。
        let swapped = and("%0").replace("br_if %7, b4(), b5()", "br_if %7, b5(), b4()");
        assert_eq!(errs(&module(ARGS, &swapped)).len(), 1);
    }

    /// 閉路の合流 (bool のブロック引数) では、辺の時点の引数 (`%4`) の事実は付け替え後の `%4` の事実にならない。
    #[test]
    fn facts_about_a_loop_header_param_do_not_survive_the_back_edge() {
        let body = "    %2: bool = const.bool false\n    %10: u8 = const.u8 0\n    br b1(%10, %2)\n  b1(%4: u8, %5: bool):\n    br_if %5, b2(), b3()\n  b2():\n    %6: u8 = const.u8 1\n    %7: u8 = add.u8.trap %4, %6\n    ret %7\n  b3():\n    %8: bool = icmp.lt.u8 %4, %1\n    %9: u8 = const.u8 255\n    br b1(%9, %8)\n";
        assert_eq!(errs(&module(ARGS, body)).len(), 1);
    }

    /// 戻り辺で運ばれる事実のうち、合流先の中で定義された値 (`%6`) の事実は、次の周では別の値の話なので使わない (反証レビューの反例)。
    #[test]
    fn facts_about_values_defined_inside_the_loop_do_not_survive_the_back_edge() {
        let body = "    %2: bool = const.bool false\n    %3: u8 = const.u8 0\n    br b1(%3, %2)\n  b1(%4: u8, %5: bool):\n    %6: u8 = add.u8.wrap %4, %3\n    br_if %5, b2(), b3()\n  b2():\n    %7: u8 = const.u8 1\n    %8: u8 = add.u8.trap %6, %7\n    ret %8\n  b3():\n    %9: bool = icmp.lt.u8 %6, %1\n    %10: u8 = const.u8 255\n    br b1(%10, %9)\n";
        assert_eq!(errs(&module(ARGS, body)).len(), 1);
    }

    /// 範囲外の整数の定数は事実にも使わない (verify も拒む)。
    #[test]
    fn out_of_range_constants_prove_nothing() {
        let body = "    %2: u8 = const.u8 300\n    %3: u8 = const.u8 1\n    %4: u8 = add.u8.trap %2, %3\n    ret %4\n";
        assert_eq!(errs(&module(ARGS, body)).len(), 1);
        let m = module(ARGS, body);
        assert!(crate::kir::verify_module(&m).iter().any(|(_, e)| e.contains("範囲にない")), "{:?}", crate::kir::verify_module(&m));
        let neg = "    %2: u8 = const.u8 -5\n    ret %2\n";
        assert!(crate::kir::verify_module(&module(ARGS, neg)).iter().any(|(_, e)| e.contains("範囲にない")));
    }

    /// `x - 3` は `x >= 3` の真の枝だけ。別の値 (`%1`) の条件は証拠にならず、2 本の辺が入るブロックの事実は使わない。
    #[test]
    fn sub_needs_a_lower_bound_on_the_same_value_and_a_single_entry_edge() {
        let ok = "    %2: u8 = const.u8 3\n    %3: bool = icmp.ge.u8 %0, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: u8 = sub.u8.trap %0, %2\n    ret %4\n  b2():\n    ret %2\n";
        assert!(errs(&module(ARGS, ok)).is_empty(), "{:?}", errs(&module(ARGS, ok)));
        let other = "    %2: u8 = const.u8 3\n    %3: bool = icmp.ge.u8 %1, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: u8 = sub.u8.trap %0, %2\n    ret %4\n  b2():\n    ret %2\n";
        assert_eq!(errs(&module(ARGS, other)).len(), 1);
        // b3 には b1 と b2 の両方から入る。事実は一方の辺のものなので使えない。
        let join = "    %2: u8 = const.u8 3\n    %3: bool = icmp.ge.u8 %0, %2\n    br_if %3, b1(), b2()\n  b1():\n    br b3()\n  b2():\n    br b3()\n  b3():\n    %4: u8 = sub.u8.trap %0, %2\n    ret %4\n";
        assert_eq!(errs(&module(ARGS, join)).len(), 1);
        // 大きい引き数 (x >= 3 のとき x - 4) は拒む。
        let big = "    %2: u8 = const.u8 3\n    %3: bool = icmp.ge.u8 %0, %2\n    br_if %3, b1(), b2()\n  b1():\n    %5: u8 = const.u8 4\n    %4: u8 = sub.u8.trap %0, %5\n    ret %4\n  b2():\n    ret %2\n";
        assert_eq!(errs(&module(ARGS, big)).len(), 1);
    }

    /// `while going && i < len(..)` の形: 右辺 (`b3`) で定義した `%12` は合流 `b4` に支配されないので、`i < %12` の事実は合流の先に届く。
    #[test]
    fn facts_with_values_defined_on_one_edge_of_a_short_circuit_join_survive() {
        let body = "    %2: u8 = const.u8 0\n    %3: bool = const.bool true\n    br b1(%2, %3)\n  b1(%4: u8, %5: bool):\n    %6: bool = const.bool false\n    br_if %5, b2(), b3(%6)\n  b2():\n    %7: bool = icmp.lt.u8 %4, %1\n    br b3(%7)\n  b3(%8: bool):\n    br_if %8, b4(), b5()\n  b4():\n    %9: u8 = const.u8 1\n    %10: u8 = add.u8.trap %4, %9\n    br b1(%10, %3)\n  b5():\n    ret %4\n";
        assert!(errs(&module(ARGS, body)).is_empty(), "{:?}", errs(&module(ARGS, body)));
    }

    /// 契約つきの 2 関数 (`t.at(x, n)` は `pre x < n`、`t.f` が呼ぶ側) の KIR。`f_body` は `t.f` の本体 (引数 `%0 %1: u8`)。
    fn contract_module(contracts: &str, f_body: &str) -> Module {
        let text = format!(
            "kir 2\n\n{contracts}\nfn t.at key=t.at uses=[] panics=never stack=- ret=u8\n  b0(%0: u8, %1: u8):\n    ret %0\nend t.at\n\nfn t.f key=t.f uses=[] panics=never stack=- ret=u8\n  b0(%0: u8, %1: u8):\n{f_body}end t.f\n"
        );
        parse_module(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn cerrs(m: &Module) -> Vec<String> {
        m.funcs.iter().filter(|f| f.key == "t.f").flat_map(|f| super::unproven(m, f)).collect()
    }

    const AT_PRE: &str = "contract t.at pre lt p0+0 p1+0\n";

    /// 呼ぶ前に `x < n` が支配していれば `pre x < n` は示せる。条件が無い・偽の枝・引数の入れ替え・比べる向きの違い・`<=` だけは拒む。
    #[test]
    fn call_pre_needs_the_dominating_comparison_on_the_same_values() {
        let guarded = |cmp: &str, t: &str, e: &str, call: &str| {
            format!("    %2: bool = icmp.{cmp}.u8 %0, %1\n    br_if %2, {t}(), {e}()\n  b1():\n    %3: u8 = call t.at({call})\n    ret %3\n  b2():\n    ret %0\n")
        };
        assert!(cerrs(&contract_module(AT_PRE, &guarded("lt", "b1", "b2", "%0, %1"))).is_empty());
        // 条件が無い。
        assert_eq!(cerrs(&contract_module(AT_PRE, "    %3: u8 = call t.at(%0, %1)\n    ret %3\n")).len(), 1);
        // 偽の枝 (x >= n の側)。
        assert_eq!(cerrs(&contract_module(AT_PRE, &guarded("lt", "b2", "b1", "%0, %1"))).len(), 1);
        // 引数の入れ替え (n < x を言わない)。
        assert_eq!(cerrs(&contract_module(AT_PRE, &guarded("lt", "b1", "b2", "%1, %0"))).len(), 1);
        // `<=` では `<` を言えない。
        assert_eq!(cerrs(&contract_module(AT_PRE, &guarded("le", "b1", "b2", "%0, %1"))).len(), 1);
        // 向きを変えた `n > x` は同じ事実。
        let gt = format!("    %2: bool = icmp.gt.u8 %1, %0\n    br_if %2, b1(), b2()\n  b1():\n    %3: u8 = call t.at(%0, %1)\n    ret %3\n  b2():\n    ret %0\n");
        assert!(cerrs(&contract_module(AT_PRE, &gt)).is_empty());
    }

    /// 呼ぶ側自身の `pre` は入口の事実になる。表から落とす (偽造) と呼ぶ前の証拠も足し算の証拠も無くなって拒む。
    #[test]
    fn own_pre_is_an_entry_fact_and_dropping_it_is_rejected() {
        let call = "    %3: u8 = call t.at(%0, %1)\n    ret %3\n";
        let both = format!("{AT_PRE}contract t.f pre lt p0+0 p1+0\n");
        assert!(cerrs(&contract_module(&both, call)).is_empty());
        assert_eq!(cerrs(&contract_module(AT_PRE, call)).len(), 1);
        // `pre x < n - 1` は `x < n` に弱まる (`x + 1` の溢れの証拠にもなる)。
        let add = "    %2: u8 = const.u8 1\n    %3: u8 = add.u8.trap %0, %2\n    ret %3\n";
        assert!(cerrs(&contract_module("contract t.f pre lt p0+0 p1-1\n", add)).is_empty());
        assert_eq!(cerrs(&contract_module("", add)).len(), 1);
        // 引数の添字が範囲外の項は事実にならない。
        assert_eq!(cerrs(&contract_module("contract t.f pre lt p0+0 p7-1\n", add)).len(), 1);
    }

    /// `post` は各 `ret` で確かめる。結果の値を書き換えた (偽の) 本体・`post` に使う引数を取り違えた表は拒む。
    #[test]
    fn post_is_checked_at_every_ret() {
        let c = "contract t.f pre lt p0+0 p1-1\ncontract t.f post lt p0+0 r+0\n";
        let add = "    %2: u8 = const.u8 1\n    %3: u8 = add.u8.trap %0, %2\n    ret %3\n";
        assert!(cerrs(&contract_module(c, add)).is_empty(), "{:?}", cerrs(&contract_module(c, add)));
        // 結果を `x` に書き換えると `x < result` は偽。
        assert_eq!(cerrs(&contract_module(c, "    ret %0\n")).len(), 1);
        // 片方の `ret` だけ偽でも拒む。
        let two = "    %2: u8 = const.u8 1\n    %3: u8 = add.u8.trap %0, %2\n    %4: bool = icmp.eq.u8 %0, %2\n    br_if %4, b1(), b2()\n  b1():\n    ret %0\n  b2():\n    ret %3\n";
        assert_eq!(cerrs(&contract_module(c, two)).len(), 1);
        // 結果が `x - 1` では `x < result` を言えない。
        let sub = "    %2: u8 = const.u8 1\n    %3: bool = icmp.gt.u8 %0, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: u8 = sub.u8.trap %0, %2\n    ret %4\n  b2():\n    ret %0\n";
        assert_eq!(cerrs(&contract_module(c, sub)).len(), 2);
        // 溢れを折り返す足し算 (wrap) は数学上の `x + 1` ではないので、結果を `x + 1` と読まない。
        let wrap = "    %2: u8 = const.u8 1\n    %3: u8 = add.u8.wrap %0, %2\n    ret %3\n";
        assert_eq!(cerrs(&contract_module(c, wrap)).len(), 1);
    }

    /// 定数の引数: `d != 0` は `5` なら示せて `0` は拒む。`!=` の分岐も事実になる。`len()` の項は検算器が示さない。
    #[test]
    fn constants_and_len_terms() {
        let nz = "contract t.at pre ne p0+0 #0\n";
        let five = "    %2: u8 = const.u8 5\n    %3: u8 = call t.at(%2, %1)\n    ret %3\n";
        let zero = "    %2: u8 = const.u8 0\n    %3: u8 = call t.at(%2, %1)\n    ret %3\n";
        assert!(cerrs(&contract_module(nz, five)).is_empty());
        assert_eq!(cerrs(&contract_module(nz, zero)).len(), 1);
        let guard = "    %2: u8 = const.u8 0\n    %3: bool = icmp.ne.u8 %0, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: u8 = call t.at(%0, %1)\n    ret %4\n  b2():\n    ret %2\n";
        assert!(cerrs(&contract_module(nz, guard)).is_empty());
        let len = "contract t.at pre ge l0+0 #1\n";
        assert_eq!(cerrs(&contract_module(len, "    %3: u8 = call t.at(%0, %1)\n    ret %3\n")).len(), 1);
    }

    /// `&[T]` (`fat`) の入口の引数の `len()` (`field v, +8`) は、同じ引数なら読み出しごとに別の値でも同じ値として比べる。
    /// 呼ぶ前の比較・自分の `pre` が証拠になり、別の値 (作り直した胖い参照)・事実の無い呼び出し・弱い `pre` は拒む。
    #[test]
    fn slice_len_of_an_entry_parameter_is_one_value() {
        let module = |contracts: &str, body: &str| {
            let text = format!(
                "kir 2\n\n{contracts}\nagg#0 struct fat size=16 align=8 {{ptr:ptr@0 len:usize@8}}\n\nfn t.at key=t.at uses=[] panics=never stack=- ret=usize\n  b0(%0: agg#0):\n    %1: usize = const.usize 0\n    ret %1\nend t.at\n\nfn t.f key=t.f uses=[] panics=never stack=- ret=usize\n  b0(%0: agg#0):\n{body}end t.f\n"
            );
            parse_module(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
        };
        let pre = "contract t.at pre ge l0+0 #1\n";
        let guarded = |read: &str, call: &str| {
            format!("    %1: usize = field %0, +8\n    %2: usize = const.usize 1\n    %3: bool = icmp.ge.usize %1, %2\n    br_if %3, b1(), b2()\n  b1():\n{read}{call}    ret %4\n  b2():\n    ret %2\n")
        };
        let plain = guarded("", "    %4: usize = call t.at(%0)\n");
        assert!(cerrs(&module(pre, &plain)).is_empty(), "{:?}", cerrs(&module(pre, &plain)));
        // 比較は別の読み出し (`%5`) の値で行っても同じ値。
        let other = "    %5: usize = field %0, +8\n    %2: usize = const.usize 1\n    %3: bool = icmp.ge.usize %5, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: usize = call t.at(%0)\n    ret %4\n  b2():\n    ret %2\n";
        assert!(cerrs(&module(pre, other)).is_empty(), "{:?}", cerrs(&module(pre, other)));
        // 条件の無い呼び出し・弱い比較 (`>= 0`)。
        assert_eq!(cerrs(&module(pre, "    %4: usize = call t.at(%0)\n    ret %4\n")).len(), 1);
        let weak = plain.replace("const.usize 1", "const.usize 0");
        assert_eq!(cerrs(&module(pre, &weak)).len(), 1);
        // 入口の引数でない胖い参照 (作り直した値) の長さは別の値。
        let remade = guarded("    %5: ptr = field %0, +0\n    %6: usize = const.usize 0\n    %7: agg#0 = make(%5, %6)\n", "    %4: usize = call t.at(%7)\n");
        assert_eq!(cerrs(&module(pre, &remade)).len(), 1);
        // 自分の `pre` が入口の事実になる (表から落とす偽造は拒む)。
        let call = "    %4: usize = call t.at(%0)\n    ret %4\n";
        assert!(cerrs(&module(&format!("{pre}contract t.f pre ge l0+0 #2\n"), call)).is_empty());
        assert_eq!(cerrs(&module(&format!("{pre}contract t.f pre ge l0+0 #0\n"), call)).len(), 1);
    }

    /// 表の文面は往復し、不正な行は読めない。
    #[test]
    fn contract_lines_round_trip_and_bad_lines_are_rejected() {
        let m = contract_module("contract t.at pre lt p0+0 p1-1\ncontract t.at post ge r-2 #0\ncontract t.f pre ne p0+0 #-3\n", "    ret %0\n");
        assert_eq!(m.contracts.len(), 2);
        let back = parse_module(&crate::kir::print_module(&m)).unwrap();
        assert_eq!(back.contracts, m.contracts);
        for bad in ["contract t.at pre lt p0 p1\n", "contract t.at pre xx p0+0 p1+0\n", "contract t.at mid lt p0+0 p1+0\n", "contract t.at post lt p0+0 p1+0\ncontract t.at pre lt p0+0 p1+0\n", "contract t.f pre lt p0+0 p1+0\ncontract t.at pre lt p0+0 p1+0\n"] {
            let text = format!("kir 2\n\n{bad}\nfn t.at key=t.at uses=[] panics=never stack=- ret=u8\n  b0(%0: u8, %1: u8):\n    ret %0\nend t.at\n");
            assert!(parse_module(&text).is_err(), "{bad}");
        }
    }

    /// 範囲型 `t.R` (u8, 範囲 `lo:hi`) を持つ KIR。`body` は `t.f` の本体 (引数 `%0 %1: u8`、戻り値 u8)。
    fn range_module(range: &str, extra: &str, body: &str) -> Module {
        let text = format!(
            "kir 2\n\nagg#0 struct t.R size=1 align=1{range} {{value:u8@0}}\n{extra}\nfn t.f key=t.f uses=[] panics=never stack=- ret=u8\n  b0(%0: u8, %1: u8):\n{body}end t.f\n"
        );
        parse_module(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    fn rerrs(m: &Module) -> Vec<String> {
        m.funcs.iter().flat_map(|f| super::range_unproven(m, f).into_iter().chain(super::unproven(m, f))).collect()
    }

    const RNG: &str = " range=1:100";

    /// 範囲型の値を作る `make` は、定数が区間に収まるか、支配する比較が区間を言うときだけ通る。
    #[test]
    fn range_make_needs_the_value_inside_the_interval() {
        // 区間内の定数。
        let ok = "    %2: u8 = const.u8 50\n    %3: agg#0 = make(%2)\n    %4: u8 = const.u8 0\n    ret %4\n";
        assert!(rerrs(&range_module(RNG, "", ok)).is_empty(), "{:?}", rerrs(&range_module(RNG, "", ok)));
        // 区間外の定数 (0 と 101)。
        for c in [0, 101] {
            let bad = format!("    %2: u8 = const.u8 {c}\n    %3: agg#0 = make(%2)\n    %4: u8 = const.u8 0\n    ret %4\n");
            assert_eq!(rerrs(&range_module(RNG, "", &bad)).len(), 1, "{c}");
        }
        // 検査のない引数 (`new(x)` の偽造)。
        let param = "    %3: agg#0 = make(%0)\n    %4: u8 = const.u8 0\n    ret %4\n";
        assert_eq!(rerrs(&range_module(RNG, "", param)).len(), 1);
        // `x >= 1` と `x <= 100` の真の枝では通る。片方だけ・偽の枝・別の値の比較では拒む。
        let guard = |c1: &str, c2: &str, v: &str| {
            format!(
                "    %2: u8 = const.u8 1\n    %3: bool = icmp.{c1}.u8 %0, %2\n    br_if %3, b1(), b3()\n  b1():\n    %4: u8 = const.u8 100\n    %5: bool = icmp.{c2}.u8 %0, %4\n    br_if %5, b2(), b3()\n  b2():\n    %6: agg#0 = make({v})\n    br b3()\n  b3():\n    %7: u8 = const.u8 0\n    ret %7\n"
            )
        };
        assert!(rerrs(&range_module(RNG, "", &guard("ge", "le", "%0"))).is_empty(), "{:?}", rerrs(&range_module(RNG, "", &guard("ge", "le", "%0"))));
        assert_eq!(rerrs(&range_module(RNG, "", &guard("ge", "ge", "%0"))).len(), 1);
        assert_eq!(rerrs(&range_module(RNG, "", &guard("gt", "le", "%1"))).len(), 1);
        // `x > 1 && x < 100` は [2, 99] なので区間に収まる。
        assert!(rerrs(&range_module(RNG, "", &guard("gt", "lt", "%0"))).is_empty());
    }

    /// 範囲型の欄を読んだ値は区間の事実になり、`/` の除数にできる。区間に 0 を含む型・範囲のない型・欄でない値は拒む。
    #[test]
    fn range_field_is_a_fact_for_division_and_other_values_are_not() {
        let ok = "    %2: u8 = const.u8 7\n    %3: agg#0 = make(%2)\n    %4: u8 = field %3, +0\n    %5: u8 = div.u8.trap %0, %4\n    ret %5\n";
        assert!(rerrs(&range_module(RNG, "", ok)).is_empty(), "{:?}", rerrs(&range_module(RNG, "", ok)));
        // 範囲を落とした (偽造した) KIR や、区間が 0 を含む型では除数の証拠が無い。
        assert_eq!(rerrs(&range_module("", "", ok)).len(), 1);
        assert_eq!(rerrs(&range_module(" range=0:100", "", ok)).len(), 1);
        // 欄でない値 (引数) で割る。
        let plain = "    %2: u8 = div.u8.trap %0, %1\n    ret %2\n";
        assert_eq!(rerrs(&range_module(RNG, "", plain)).len(), 1);
        // 比較で 1 以上と言えた引数なら、範囲型がなくても通る (`d != 0` 相当)。
        let guard = "    %2: u8 = const.u8 0\n    %3: bool = icmp.gt.u8 %1, %2\n    br_if %3, b1(), b2()\n  b1():\n    %4: u8 = div.u8.trap %0, %1\n    ret %4\n  b2():\n    ret %2\n";
        assert!(rerrs(&range_module("", "", guard)).is_empty(), "{:?}", rerrs(&range_module("", "", guard)));
    }

    /// 範囲型の欄を読んだ値への `x + k` / `x - k` は区間の上端・下端から溢れないと言えるときだけ通る (前段の `x.get() + k` の裏づけ)。範囲を落とした KIR は拒む。
    #[test]
    fn range_field_bounds_add_and_sub_of_a_literal() {
        let f = |op: &str, k: u32| format!("    %2: u8 = const.u8 7\n    %3: agg#0 = make(%2)\n    %4: u8 = field %3, +0\n    %5: u8 = const.u8 {k}\n    %6: u8 = {op}.u8.trap %4, %5\n    ret %6\n");
        // 区間 1..=100: +155 は 255 に収まり、+156 は溢れる。-1 は 0 に収まり、-2 は下回る。
        assert!(rerrs(&range_module(RNG, "", &f("add", 155))).is_empty(), "{:?}", rerrs(&range_module(RNG, "", &f("add", 155))));
        assert_eq!(rerrs(&range_module(RNG, "", &f("add", 156))).len(), 1);
        assert!(rerrs(&range_module(RNG, "", &f("sub", 1))).is_empty());
        assert_eq!(rerrs(&range_module(RNG, "", &f("sub", 2))).len(), 1);
        // 範囲を落とした KIR・区間が広い型では証拠が無い。
        assert_eq!(rerrs(&range_module("", "", &f("add", 155))).len(), 1);
        assert_eq!(rerrs(&range_module(" range=0:200", "", &f("add", 155))).len(), 1);
    }

    /// 範囲型の欄の番地 (`fieldaddr`) は `load` と区間内の `store` にだけ使える。関数へ渡す・区間外を書く・`setfield` で区間外を書くのは拒む。
    #[test]
    fn range_field_address_may_only_be_loaded_or_stored_inside_the_interval() {
        let base = |use_: &str| {
            format!("    %2: mutref<agg#0> = alloca\n    %3: u8 = const.u8 5\n    %4: agg#0 = make(%3)\n    %5: unit = store %2, %4\n    %6: mutref<u8> = fieldaddr %2, +0\n{use_}    %9: u8 = const.u8 0\n    ret %9\n")
        };
        assert!(rerrs(&range_module(RNG, "", &base("    %7: u8 = load %6\n"))).is_empty(), "{:?}", rerrs(&range_module(RNG, "", &base("    %7: u8 = load %6\n"))));
        assert!(rerrs(&range_module(RNG, "", &base("    %7: u8 = const.u8 9\n    %8: unit = store %6, %7\n"))).is_empty());
        assert_eq!(rerrs(&range_module(RNG, "", &base("    %7: u8 = const.u8 200\n    %8: unit = store %6, %7\n"))).len(), 1);
        assert_eq!(rerrs(&range_module(RNG, "", &base("    %8: unit = store %6, %0\n"))).len(), 1);
        // 番地を別の値として使う (ここでは `store` の書かれる値にする) のは拒む。
        assert_eq!(rerrs(&range_module(RNG, "", &base("    %8: unit = store %2, %6\n"))).len(), 1);
        // `setfield` で区間外を書く。
        let set = "    %2: u8 = const.u8 5\n    %3: agg#0 = make(%2)\n    %4: u8 = const.u8 0\n    %5: agg#0 = setfield %3, +0, %4\n    ret %4\n";
        assert_eq!(rerrs(&range_module(RNG, "", set)).len(), 1);
    }

    /// 範囲の行は KIR の文面として往復し、不正な行は読めない。
    #[test]
    fn range_agg_line_round_trips_and_bad_ranges_are_rejected() {
        let m = range_module(RNG, "", "    ret %0\n");
        assert_eq!(m.aggs[0].range, Some((1, 100)));
        assert_eq!(parse_module(&crate::kir::print_module(&m)).unwrap().aggs, m.aggs);
        for bad in [" range=5:1", " range=1", " range=a:2", " rng=1:2"] {
            let text = format!("kir 2\n\nagg#0 struct t.R size=1 align=1{bad} {{value:u8@0}}\n\nfn t.f key=t.f uses=[] panics=never stack=- ret=u8\n  b0(%0: u8, %1: u8):\n    ret %0\nend t.f\n");
            assert!(parse_module(&text).is_err(), "{bad}");
        }
    }

    /// `index.check i, 長さ`: 長さが定数で、`i` が範囲型の欄の区間か支配する比較で `i < 長さ` と言えるときだけ通る (`Below`)。
    #[test]
    fn index_check_needs_a_constant_length_and_a_bound_below_it() {
        let text = |range: &str, body: &str| {
            format!(
                "kir 2\n\nagg#0 struct t.S size=8 align=8{range} {{value:usize@0}}\n\nfn t.f key=t.f uses=[] panics=never stack=- ret=u8\n  b0(%0: usize, %1: usize):\n{body}end t.f\n"
            )
        };
        let via_field = |len: &str| {
            format!("    %2: usize = const.usize 3\n    %3: agg#0 = make(%2)\n    %4: usize = field %3, +0\n{len}    %6: unit = index.check %4, %5\n    %7: u8 = const.u8 0\n    ret %7\n")
        };
        let eight = "    %5: usize = const.usize 8\n";
        let ok = parse_module(&text(" range=0:7", &via_field(eight))).unwrap();
        assert!(rerrs(&ok).is_empty(), "{:?}", rerrs(&ok));
        // 上端が長さに届く (0..=8 の添字で長さ 8)・範囲を落とした KIR は拒む。
        assert_eq!(rerrs(&parse_module(&text(" range=0:8", &via_field(eight))).unwrap()).len(), 1);
        assert_eq!(rerrs(&parse_module(&text("", &via_field(eight))).unwrap()).len(), 1);
        // 長さが定数でない (引数) と拒む。
        let by_param = "    %2: usize = const.usize 3\n    %3: agg#0 = make(%2)\n    %4: usize = field %3, +0\n    %6: unit = index.check %4, %1\n    %7: u8 = const.u8 0\n    ret %7\n";
        assert_eq!(rerrs(&parse_module(&text(" range=0:7", by_param)).unwrap()).len(), 1);
        // 検査のない引数は拒む。支配する比較 (`i < 8`) があれば定数の長さに対しては通る。
        let plain = "    %5: usize = const.usize 8\n    %6: unit = index.check %0, %5\n    %7: u8 = const.u8 0\n    ret %7\n";
        assert_eq!(rerrs(&parse_module(&text("", plain)).unwrap()).len(), 1);
        let guarded = "    %5: usize = const.usize 8\n    %2: bool = icmp.lt.usize %0, %5\n    br_if %2, b1(), b2()\n  b1():\n    %6: unit = index.check %0, %5\n    %7: u8 = const.u8 0\n    ret %7\n  b2():\n    %8: u8 = const.u8 1\n    ret %8\n";
        assert!(rerrs(&parse_module(&text("", guarded)).unwrap()).is_empty());
        // 偽の枝では通らない。
        let wrong = guarded.replace("br_if %2, b1(), b2()", "br_if %2, b2(), b1()");
        assert_eq!(rerrs(&parse_module(&text("", &wrong)).unwrap()).len(), 1);
    }
}
