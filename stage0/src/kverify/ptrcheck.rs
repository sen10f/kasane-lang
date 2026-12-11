//! 型つきの Ptr の検算 (設計_信頼の変換.md 2.1 の 1・3.3、改修計画の決定 45): MemLoad・MemStore・PtrAdd・ref との bitcast を区域の表 (`Module::areas`) で、型と範囲まで見る。
//! 型の流れ (`ptr#k` を `ptr` へ忘れる向きだけ) は `verify.rs` が `Ty::flows_to` で見る。ここは番地の命令の規則。
//!
//! 規則 (番地 `p` の型が `ptr#k`、k ≥ 1。`ptr` (k = 0) は「型なしの Ptr の命令」で、下の数え方に回る):
//! - MemLoad {p, off}: 区域 k が `Rec` なら (off, 結果の型) の欄があること (欄の型が `ptr#j` なら結果もその型。`ptr` へ忘れて読むのは可)。`One(t)` なら off = 0 で結果が t。`Elems` は直に読めない。
//! - MemStore {ty, p, off, v}: 同じ形の欄に、`v` の型が欄の型へ流れること (型なしの `ptr` から `ptr#j` の欄へは書けない)。
//! - PtrAdd {p, off} の結果が `ptr#k` (k ≥ 1): `p` が `Elems { elem, len_off }` の区域で、k の区域が `One(elem)`。`p` は見出しの記憶か `fat` の値の欄から読んだ値 (`mem.load` / `field`)、
//!   `off` は `i * size_of(elem)` (size = 1 なら `i` そのもの)、`i` と、`p` と同じ入れ物の `len_off` 後ろの欄から読んだ `len` を取る `index.check i, len` がその PtrAdd を支配すること
//!   (または `i < len` の分岐の、その辺だけから入るブロックがその PtrAdd を支配すること。`while i < len` の本体)。
//!   結果が `ptr` なら (範囲は言わず) 忘れるだけ。
//!   添字 < 長さは、`index.check` と条件分岐の辺の事実 (usize の `<`・`≤`・`==` と、`and`/`or` の分解) の鎖で言う (`Ctx::reach`)。分岐の辺の事実は、辺の先のブロックが
//!   その辺だけから (戻る辺を除いて) 入られるとき、そのブロックが支配する範囲で成り立つ (事実に出る値は範囲の外で定義されるので範囲の中で変わらない)。
//! - PtrAdd {p, off} の結果が `p` と同じ要素の列の区域 (切り出し): オフセット 0 (同じ番地)、または結果が `make(ptr, 終わり - 始め)` の 1 つにだけ使われ、始め ≤ 終わり ≤ 入れ物の長さが言えるもの
//!   (`cut_ptradd`。この組は `slice_pair` が証拠として受ける)。
//! - bitcast: 参照 `ref<T>` ⇔ `ptr#k` は区域 k が `One(T)` のとき。大きさの分かる領域 (static.bytes・frame.bytes) → 参照は、領域が T の大きさ以上なら範囲の内。
//!   それ以外の `ptr` ⇔ 参照と、`ptr` → `ptr#k` (区域を作る) は型なしの Ptr の命令。
//!
//! 前提 (証明書に名前で載せる。`PREMISE_BUF`): 見出しの長さ ≤ 容量 ≤ 確保した要素の数。見出しを作り保つ総称の std のインスタンス (区域 0) は検算しない。
//! 型なしの Ptr の命令の数は `untyped_ops` が数え、`DENY_UNTYPED_IN_USER` が true なら利用者の関数に置けない (`UNTYPED_MARK` で始まる誤り)。

use std::collections::HashMap;

use crate::dom::{succs, Dom};
use crate::kir::*;

/// 区域の前提 (G1 の欄に「検算 (前提つき: 区域 0・Buf の長さの不変条件)」と書く根拠)。
pub const PREMISE_BUF: &str = "Buf の長さの不変条件 (alloc.raw.Buf と、その上の総称の std の関数: 見出しの長さ ≤ 容量 ≤ 確保した要素の数)";

/// 誤りの文面の頭 (呼び出し側が符号に写す)。
pub const UNTYPED_MARK: &str = "型なしの Ptr の命令 (公理・全権の印の関数の外):";

/// 利用者の関数に型なしの Ptr の命令を許さない (全権の印の関数を除く。違反は E9073)。下ろしが利用者の関数の番地を全部型つきで出すようになるまでは false (数だけ報告する)。
pub const DENY_UNTYPED_IN_USER: bool = true;

/// 型なしの Ptr の命令を置いてよい関数か (K14): 公理 (下ろしの補助・標準ライブラリの単相インスタンス) と、全権の印 (`power=full`) の利用者の関数。
pub fn raw_allowed(f: &Func) -> bool {
    f.origin != Origin::User || f.full_power
}

/// 区域の行の整合 (番号・欄の重なり・大きさ)。
pub fn check_areas(m: &Module) -> Vec<String> {
    let mut out = vec![];
    let n = m.areas.len() as u32;
    let ty_ok = |t: Ty| match t {
        Ty::Agg(i) => (i as usize) < m.aggs.len(),
        Ty::Ptr(k) => k <= n,
        Ty::Unit | Ty::Ref(..) | Ty::Res(..) => false,
        _ => true,
    };
    for (ix, a) in m.areas.iter().enumerate() {
        let k = ix + 1;
        if let Some(t) = area_tys(a).into_iter().find(|t| !ty_ok(*t)) {
            out.push(format!("area#{}: 型 {} が不正", k, t.name()));
            continue;
        }
        match a {
            Area::Rec { size, fields } => {
                let mut end = 0u32;
                for (o, t) in fields {
                    let w = size_of(&m.aggs, *t);
                    if *o < end || o.saturating_add(w) > *size {
                        out.push(format!("area#{}: 欄 +{} ({}) が重なるか大きさ {} を超える (位置の順・重なりなし)", k, o, t.name(), size));
                        break;
                    }
                    end = o + w;
                }
            }
            Area::Elems { elem, len_off } => {
                if size_of(&m.aggs, *elem) == 0 || len_off % 8 != 0 {
                    out.push(format!("area#{}: 要素の型 {} の大きさが 0 か len_off {} が 8 の倍数でない", k, elem.name(), len_off));
                }
            }
            Area::One(_) => {}
            Area::Fixed { elem, n } => {
                if size_of(&m.aggs, *elem) == 0 || *n == 0 {
                    out.push(format!("area#{}: 固定長の列の要素の型 {} の大きさが 0 か個数 {} が 0", k, elem.name(), n));
                }
            }
        }
    }
    // 大域の領域: 同じ名前は同じ大きさ (大きさを信じて範囲・区域を言うため。実行系は名前ごとに 1 つだけ確保する)。
    let mut gsz: HashMap<&str, u32> = HashMap::new();
    for f in &m.funcs {
        for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
            if let Op::GlobalBytes { name, size } = &i.op {
                if *gsz.entry(name.as_str()).or_insert(*size) != *size {
                    out.push(format!("global.bytes {}: 大きさが関数によって違う ({} と {})", name, gsz[name.as_str()], size));
                }
            }
        }
    }
    out
}

fn erase(t: Ty) -> Ty {
    if matches!(t, Ty::Ptr(_)) {
        Ty::Ptr(0)
    } else {
        t
    }
}

struct Ctx<'a> {
    m: &'a Module,
    tys: HashMap<VId, Ty>,
    /// 値 → (ブロック, 位置, 命令)。位置は命令の添字 + 1 (引数は 0)。
    defs: HashMap<VId, (usize, usize, &'a Inst)>,
    dom: Dom,
    f: &'a Func,
    /// 大小の事実 `x ≤ y` (strict なら `x < y`): (成り立つ位置の条件, 事実)。条件は「このブロックがその位置を支配する」(`Block`) か「この命令がその位置を支配する」(`Inst`)。
    facts: Vec<(Scope, Fact)>,
    /// `facts` の添字を x ごとに (`reach` の探索用)。
    by_x: HashMap<VId, Vec<usize>>,
    /// 列挙型の tag の事実 (成り立つ範囲, 事実)。
    tagfacts: Vec<(Scope, TagFact)>,
    /// ブロック引数 → 入り口 (到達できるブロックの `br` / `br_if` の辺) ごとの値。
    incoming: HashMap<VId, Vec<VId>>,
}

/// tag の事実: 位置 `load` の `load r` (`r` は `ref<t>`。`t` は列挙型か `Option`) で読んだ値の tag が k だった (列挙型は変種の添字、`Option` は 1 = Some・0 = None)。
#[derive(Clone, Copy, PartialEq)]
struct TagFact {
    r: VId,
    t: Ty,
    k: u32,
    load: (usize, usize),
}

#[derive(Clone, Copy)]
enum Scope {
    Block(usize),
    Inst(usize, usize),
}

#[derive(Clone, Copy)]
struct Fact {
    x: VId,
    y: VId,
    strict: bool,
}

impl Ctx<'_> {
    fn area(&self, k: u32) -> Result<&Area, String> {
        self.m.areas.get((k as usize).wrapping_sub(1)).ok_or_else(|| format!("区域 {} が表にない", k))
    }

    /// 命令 `a` (位置 `pa`) が位置 `pb` の命令 `b` を支配するか。
    fn before(&self, a: (usize, usize), b: (usize, usize)) -> bool {
        if a.0 == b.0 {
            a.1 < b.1
        } else {
            self.dom.dominates(a.0, b.0)
        }
    }

    /// 位置 `at` で成り立つ事実 (分岐の辺の事実・`index.check`) を使い、`x ≤ y1 ≤ ... ` と進んで `goal` を満たす値に着けるか。`strict` なら 1 つは `<` を通ること。
    fn reach(&self, at: (usize, usize), x: VId, strict: bool, goal: &dyn Fn(VId) -> bool) -> bool {
        if !strict && (goal(x) || self.const_of(x) == Some(0)) {
            return true;
        }
        let mut seen: Vec<(VId, bool)> = vec![(x, false)];
        let mut i = 0;
        while i < seen.len() {
            let (n, st) = seen[i];
            i += 1;
            let mut next: Vec<(VId, bool)> = self.by_x.get(&n).into_iter().flatten().map(|k| &self.facts[*k]).filter(|(sc, _)| self.in_scope(sc, at)).map(|(_, fa)| (fa.y, st || fa.strict)).collect();
            // `n = a - k` (k は定数): k = 0 なら `n = a`、k ≥ 1 なら `n < a` (引き算が戻らないこと: 検査つきの引き算、または `k ≤ a` を言う支配する事実)。
            if let Some(Op::Arith { op: Aop::Sub, mode, a, b }) = self.defs.get(&n).map(|d| &d.2.op) {
                if let Some(k) = self.const_of(*b).filter(|k| *k >= 0) {
                    let no_wrap = k == 0 || *mode == Mode::Trap || self.facts.iter().any(|(sc, fa)| fa.y == *a && self.in_scope(sc, at) && self.const_of(fa.x).is_some_and(|c| if fa.strict { c + 1 >= k } else { c >= k }));
                    if no_wrap {
                        next.push((*a, st || k >= 1));
                    }
                }
            }
            for (y, st2) in next {
                if !seen.contains(&(y, st2)) {
                    if goal(y) && (st2 || !strict) {
                        return true;
                    }
                    seen.push((y, st2));
                }
            }
        }
        false
    }

    /// 事実の成り立つ範囲が位置 `at` を含むか。
    fn in_scope(&self, sc: &Scope, at: (usize, usize)) -> bool {
        match sc {
            Scope::Block(b) => self.dom.dominates(*b, at.0),
            Scope::Inst(b, k) => self.before((*b, *k), at),
        }
    }

    fn const_of(&self, v: VId) -> Option<i128> {
        match self.defs.get(&v)?.2.op {
            Op::Const(c) => Some(c),
            _ => None,
        }
    }
}

/// 欄の読み書き: 区域 k (Rec か One) の (off, 型 `t`) の欄の型。無ければ誤り。
fn field_of(c: &Ctx, k: u32, off: u32, t: Ty, what: &str) -> Result<Ty, String> {
    match c.area(k)? {
        Area::Rec { size, fields } => fields
            .iter()
            .find(|(o, ft)| *o == off && erase(*ft) == erase(t))
            .map(|(_, ft)| *ft)
            // 読みだけ: 集成体の欄の中の欄 (構造体・タプルの入れ子) を読むのは、その集成体の値の欄を読むのと同じ (書きは範囲型などの不変条件を壊すので認めない)。
            .or_else(|| if what == "load" { fields.iter().find_map(|(o, ft)| inner_field(&c.m.aggs, *ft, off.checked_sub(*o)?, t)) } else { None })
            // 集成体 1 つをその配置の `Rec` の +0 へ丸ごと読み書きする (欄ごとの型が同じ。範囲型は欄から不変条件を壊せるので除く)。
            .or_else(|| match t {
                Ty::Agg(ai) if off == 0 && c.m.aggs.get(ai as usize).is_some_and(|d| d.range.is_none()) && rec_is_agg(c.m, *size, fields, ai) => Some(t),
                _ => None,
            })
            .ok_or_else(|| format!("{}: 区域 {} に +{} の {} の欄がない", what, k, off, t.name())),
        Area::One(ot) if off == 0 && erase(*ot) == erase(t) => Ok(*ot),
        // 128 ビットの整数 1 つを、下位の幅の整数で読む (リトルエンディアン。整数に不変条件はない)。読みだけ。
        Area::One(Ty::I128 | Ty::U128) if what == "load" && off == 0 && t.is_int() && !matches!(t, Ty::I128 | Ty::U128) => Ok(t),
        Area::One(_) => Err(format!("{}: 区域 {} (1 つの値) の位置 0 の {} 以外は読み書きできない", what, k, t.name())),
        // 固定長の列: 定数の位置が要素の大きさの倍数で n 個の内なら、その要素 (n ≥ 1 は `check_areas` が見る)。
        Area::Fixed { elem, n } => {
            let sz = size_of(&c.m.aggs, *elem);
            if erase(*elem) == erase(t) && sz > 0 && off % sz == 0 && off / sz < *n {
                Ok(*elem)
            } else {
                Err(format!("{}: 区域 {} (固定長の列) の +{} に {} の要素がない", what, k, off, t.name()))
            }
        }
        Area::Elems { .. } => Err(format!("{}: 要素の列 (区域 {}) は直には読み書きできない (PtrAdd で 1 つに絞る)", what, k)),
    }
}

/// 値だけの型か (スカラー、または範囲型・番地・列挙型・`Option` を含まない構造体・タプル・配列)。
pub fn plain(aggs: &[AggDef], t: Ty) -> bool {
    match t {
        Ty::Agg(i) => aggs.get(i as usize).is_some_and(|d| {
            d.range.is_none()
                && match &d.kind {
                    AggKind::Struct(fs) | AggKind::Tuple(fs) => fs.iter().all(|f| plain(aggs, f.ty)),
                    AggKind::Array(et, _) => plain(aggs, *et),
                    _ => false,
                }
        }),
        t => t.is_int() || t.is_float() || t == Ty::Bool,
    }
}

/// 値だけの集成体 `ft` (構造体・タプル・配列。範囲型・番地・列挙型・`Option` を含まない) の中の、位置 `rel` ちょうどにあるスカラー (整数・浮動小数・bool) の型。
/// 書いても (1 つの値の区域の番地から) 他の欄の不変条件を壊さない欄だけ。
pub fn plain_at(aggs: &[AggDef], ft: Ty, rel: u32) -> Option<Ty> {
    let Ty::Agg(ai) = ft else { return None };
    if !plain(aggs, ft) {
        return None;
    }
    match &aggs.get(ai as usize)?.kind {
        AggKind::Array(et, n) => {
            let sz = size_of(aggs, *et);
            (sz > 0 && rel % sz == 0 && rel / sz < *n).then_some(*et).and_then(|e| if matches!(e, Ty::Agg(_)) { plain_at(aggs, e, rel % sz) } else { Some(e) })
        }
        AggKind::Struct(fs) | AggKind::Tuple(fs) => fs.iter().find_map(|f| {
            let r = rel.checked_sub(f.off)?;
            if matches!(f.ty, Ty::Agg(_)) { plain_at(aggs, f.ty, r) } else { (r == 0).then_some(f.ty) }
        }),
        _ => None,
    }
}

/// 集成体 `ft` (構造体・タプル) の中の、位置 `rel` の型 `t` の欄の型 (入れ子の集成体の中も)。
pub fn inner_field(aggs: &[AggDef], ft: Ty, rel: u32, t: Ty) -> Option<Ty> {
    let Ty::Agg(ai) = ft else { return None };
    let (AggKind::Struct(fs) | AggKind::Tuple(fs)) = &aggs.get(ai as usize)?.kind else { return None };
    fs.iter().find_map(|f| {
        if f.off == rel && erase(f.ty) == erase(t) {
            Some(f.ty)
        } else {
            inner_field(aggs, f.ty, rel.checked_sub(f.off)?, t)
        }
    })
}

/// 関数 `f` の番地の命令を区域の表で検算する。成功なら型なしの Ptr の命令の数を返す。
pub fn check(m: &Module, f: &Func) -> Result<usize, String> {
    match scan(m, f) {
        (raw, errs) if errs.is_empty() => Ok(raw),
        (_, errs) => Err(errs[0].1.clone()),
    }
}

/// `check` の、最初の誤りで止まらない版: (型なしの Ptr の命令の数, 各誤りの (命令の結果の値, 文面))。下ろしの型づけ (`kir_ptrtype`) が、通らない命令を直すのに使う。
pub fn scan(m: &Module, f: &Func) -> (usize, Vec<(VId, String)>) {
    let (n, e, _) = scan_ex(m, f);
    (n, e)
}

fn build_ctx<'a>(m: &'a Module, f: &'a Func) -> Ctx<'a> {
    let mut tys = HashMap::new();
    let mut defs = HashMap::new();
    let mut incoming: HashMap<VId, Vec<VId>> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (v, t) in &b.params {
            tys.insert(*v, *t);
        }
        for (k, i) in b.insts.iter().enumerate() {
            tys.insert(i.dst, i.ty);
            defs.insert(i.dst, (bi, k + 1, i));
        }
    }
    let mut c = Ctx { m, tys, defs, dom: Dom::new(f.blocks.len(), &|b| succs(f, b)), f, facts: vec![], by_x: HashMap::new(), tagfacts: vec![], incoming: HashMap::new() };
    for b in f.blocks.iter().enumerate().filter(|(bi, _)| c.dom.reachable(*bi)).map(|x| x.1) {
        let ts: Vec<&Target> = match &b.term {
            Term::Br(t) => vec![t],
            Term::BrIf(_, t, e) => vec![t, e],
            _ => vec![],
        };
        for t in ts {
            for (k, a) in t.1.iter().enumerate() {
                if let Some(p) = f.blocks.get(t.0).and_then(|tb| tb.params.get(k)) {
                    incoming.entry(p.0).or_default().push(*a);
                }
            }
        }
    }
    c.incoming = incoming;
    c.facts = collect_facts(&c);
    for (k, (_, fa)) in c.facts.iter().enumerate() {
        c.by_x.entry(fa.x).or_default().push(k);
    }
    c.tagfacts = collect_tag_facts(&c);
    c
}

/// `scan` に、型なしの Ptr の命令の結果の値 (n 個ぶんの内訳。目録用) を足したもの。
pub fn scan_ex(m: &Module, f: &Func) -> (usize, Vec<(VId, String)>, Vec<VId>) {
    let c = build_ctx(m, f);
    let mut raw = 0usize;
    let mut errs: Vec<(VId, String)> = vec![];
    let mut raws: Vec<VId> = vec![];
    for (bi, b) in f.blocks.iter().enumerate().filter(|(bi, _)| c.dom.reachable(*bi)) {
        for (k, i) in b.insts.iter().enumerate() {
            let at = (bi, k + 1);
            let r = (|| -> Result<usize, String> {
                let tyv = |v: VId| c.tys.get(&v).copied().ok_or_else(|| format!("%{} が定義されていない", v));
                Ok(match &i.op {
                    Op::MemLoad { p, off } => match tyv(*p)? {
                        Ty::Ptr(0) => 1,
                        Ty::Ptr(a) => {
                            let ft = field_of(&c, a, *off, i.ty, "load")?;
                            if !ft.flows_to(i.ty) {
                                return Err(format!("load の結果の型 {} が欄の型 {} と合わない", i.ty.name(), ft.name()));
                            }
                            0
                        }
                        _ => 0,
                    },
                    Op::MemStore { ty, p, off, v } => match tyv(*p)? {
                        Ty::Ptr(0) => 1,
                        Ty::Ptr(a) => {
                            let ft = field_of(&c, a, *off, *ty, "store")?;
                            if !tyv(*v)?.flows_to(ft) {
                                return Err(format!("store の値の型 {} が欄の型 {} へ流れない (型なしの ptr を型つきの欄へは書けない)", tyv(*v)?.name(), ft.name()));
                            }
                            0
                        }
                        _ => 0,
                    },
                    Op::PtrAdd { p, off } => match (tyv(*p)?, i.ty) {
                        (Ty::Ptr(0), Ty::Ptr(0)) => 1,
                        (Ty::Ptr(0), _) => return Err("型なしの ptr から型つきの番地は作れない".into()),
                        (Ty::Ptr(_), Ty::Ptr(0)) => 0,
                        (Ty::Ptr(a), Ty::Ptr(r)) => {
                            if enum_area(&c, a).is_some() {
                                let ft = enum_payload(&c, at, a, *p, *off)?;
                                if !matches!(c.area(r)?, Area::One(t) if *t == ft) {
                                    return Err(format!("区域 {} が 1 つの {} ではない (列挙型のペイロードの欄の型)", r, ft.name()));
                                }
                            } else {
                                elem_ptradd(&c, at, i.dst, a, r, *p, *off)?;
                            }
                            0
                        }
                        _ => 0,
                    },
                    Op::Bitcast { src, a } => match (*src, i.ty) {
                        // `Option` への参照 → ペイロードの番地 (ペイロードの枠は `Option` の先頭)。
                        (Ty::Ref(_, Pointee::Opt(pay)), Ty::Ptr(k)) if k != 0 && matches!(c.area(k), Ok(Area::One(t)) if *t == pay.ty()) => {
                            opt_payload_ptr(&c, at, *a, pay)?;
                            0
                        }
                        // 要素の列 (`fat` の ptr の欄) → 同じ要素の配列 `[T; N]` への参照 (配列の値の写し): 同じ入れ物の長さが N 以上と言えるときだけ範囲の内。
                        (Ty::Ptr(k), Ty::Ref(_, Pointee::Agg(ai))) if k != 0 && matches!(c.area(k), Ok(Area::Elems { .. })) => {
                            array_view(&c, at, *a, k, ai)?;
                            0
                        }
                        (Ty::Ref(_, pt), Ty::Ptr(k)) | (Ty::Ptr(k), Ty::Ref(_, pt)) if k != 0 => match (c.area(k)?, pt.ty()) {
                            // 集成体への参照 ⇔ その集成体と同じ配置の見出しの区域の番地 (欄ごとの型が同じ)。
                            (Area::Rec { size, fields }, Ty::Agg(ai)) if rec_is_agg(c.m, *size, fields, ai) => 0,
                            // 固定長の列の先頭の要素 (n ≥ 1 は `check_areas` が見る) への参照。
                            (Area::Fixed { elem, .. }, t) if *elem == t => 0,
                            // 固定長の列 `Fixed { elem, n }` ⇔ 同じ要素・n 個以下の配列 `[elem; m]` (集成体) への参照 (配列の値の写し): n 個の領域の先頭なので範囲の内。
                            (Area::Fixed { elem, n }, Ty::Agg(ai)) if matches!(c.m.aggs.get(ai as usize).map(|d| &d.kind), Some(AggKind::Array(et, m)) if et == elem && m <= n) => 0,
                            _ => one_of(&c, k, pt.ty(), "bitcast")?,
                        },
                        // 大きさの分かる領域 (static.bytes など) を、そこに収まる型の参照にするのは範囲の内。
                        (Ty::Ptr(0), Ty::Ref(_, pt)) if region_bytes(&c, *a).is_some_and(|n| n >= size_of(&c.m.aggs, pt.ty()) as u64) => 0,
                        (Ty::Ptr(0), Ty::Ref(..)) => 1,
                        (Ty::Ptr(0), Ty::Ptr(k)) if k != 0 => {
                            // 区域を作る向き。型なしの番地を型つきにするのは、型なしの Ptr の命令の置ける関数だけ。
                            // ただし大きさの分かる領域 (static.bytes・frame.bytes) の先頭を要素の列にするのは、その領域から外へ出られない使い方 (下の `Make`) しかできないので数えない。
                            tyv(*a)?;
                            if matches!(c.area(k)?, Area::Elems { .. }) && region_bytes(&c, *a).is_some() {
                                0
                            } else if matches!(c.area(k)?, Area::Fixed { elem, n } if region_bytes(&c, *a).is_some_and(|b| b >= size_of(&c.m.aggs, *elem) as u64 * *n as u64)) {
                                // 要素 n 個分の大きさのある領域 (static.bytes・frame.bytes) の先頭を固定長の列にするのは範囲の内。
                                0
                            } else if fresh_alloc_elems(&c, k, *a).is_some() {
                                // 確保したばかりの 1 バイト要素の列 (`heap.alloc n` の結果)。どのビット列も正しい要素で、範囲は下の `ptr.add`・`make` が n で見る。
                                0
                            } else {
                                1
                            }
                        }
                        // 区域を忘れる向き (型の流れと同じ。型なしの Ptr の命令にはならない)。
                        (Ty::Ptr(_), Ty::Ptr(0)) => 0,
                        // 集成体 1 つの区域 (`One(agg)`) ⇔ その集成体と同じ配置の見出しの区域 (`Rec`)。欄ごとの型が同じなので、参照 ⇔ 区域と同じ理由で範囲の内。
                        (Ty::Ptr(j), Ty::Ptr(k)) if j != k && one_rec_pair(c.m, j, k) => 0,
                        // 固定長の列 → 同じ要素の列 (`fat` の ptr 欄): 領域の先頭のときだけ。長さの組は `slice_pair` が領域の大きさで見る。
                        (Ty::Ptr(j), Ty::Ptr(k)) if j != k && fixed_to_elems(&c, j, k, *a) => 0,
                        // 要素の列 → 同じ要素の固定長の列 (`&[T; N]` の引数): 同じ入れ物の長さ ≥ N を言う支配する事実があるときだけ。
                        (Ty::Ptr(j), Ty::Ptr(k)) if j != k && elems_fixed_pair(c.m, j, k) => {
                            elems_to_fixed(&c, at, j, k, *a)?;
                            0
                        }
                        (Ty::Ptr(j), Ty::Ptr(k)) if j != k => return Err("型つきの ptr どうしの bitcast は使えない (忘れる向きは型の流れ、作る向きは型なしの ptr から)".into()),
                        _ => 0,
                    },
                    Op::Make { variant: None, fields } => slice_pair(&c, at, i.ty, fields)?,
                    // 組の欄 (ptr・長さ・cap) の 1 つだけを取り替えると、組が食い違う。証拠の形が無いので数える。
                    Op::SetField { off, .. } if slice_shape(&c, i.ty).is_some_and(|fs| fs.iter().any(|f| f.off == *off)) => 1,
                    // 局所の領域を型つきの番地にする (Vec・String の見出しなど): 区域の配置がフレームの大きさに収まること。
                    Op::FrameBytes { size } | Op::GlobalBytes { size, .. } => match i.ty {
                        Ty::Ptr(k) if k != 0 => {
                            let need = match c.area(k)? {
                                Area::Rec { size: rs, .. } => *rs,
                                Area::One(t) => size_of(&c.m.aggs, *t),
                                Area::Elems { .. } => return Err("frame.bytes は要素の列にできない (長さが分からない)".into()),
                                Area::Fixed { elem, n } => (size_of(&c.m.aggs, *elem) as u64 * *n as u64).min(u32::MAX as u64) as u32,
                            };
                            if need > *size {
                                return Err(format!("frame.bytes {} が区域 {} の大きさ {} に足りない", size, k, need));
                            }
                            0
                        }
                        _ => 0,
                    },
                    _ => 0,
                })
            })();
            match r {
                Ok(n) => {
                    raw += n;
                    raws.extend(std::iter::repeat(i.dst).take(n));
                }
                Err(e) => errs.push((i.dst, format!("{}: %{}: {}", f.key, i.dst, e))),
            }
        }
    }
    (raw, errs, raws)
}

/// 分岐の条件 `cv` が `on_true` の辺で成り立つ usize の大小の事実 (比較・`and` の真の辺・`or` の偽の辺)。
fn cond_facts(c: &Ctx, cv: VId, on_true: bool, out: &mut Vec<Fact>) {
    match c.defs.get(&cv).map(|d| &d.2.op) {
        Some(Op::Cmp { cc, ty: Ty::Usize, a, b }) => {
            let (a, b) = (*a, *b);
            let f = |x, y, strict| Fact { x, y, strict };
            match (cc, on_true) {
                (Cc::Lt, true) | (Cc::Ge, false) => out.push(f(a, b, true)),
                (Cc::Le, true) | (Cc::Gt, false) => out.push(f(a, b, false)),
                (Cc::Gt, true) | (Cc::Le, false) => out.push(f(b, a, true)),
                (Cc::Ge, true) | (Cc::Lt, false) => out.push(f(b, a, false)),
                (Cc::Eq, true) | (Cc::Ne, false) => out.extend([f(a, b, false), f(b, a, false)]),
                _ => {}
            }
        }
        Some(Op::Bool(BoolOp::And, x, y)) if on_true => {
            cond_facts(c, *x, true, out);
            cond_facts(c, *y, true, out);
        }
        Some(Op::Bool(BoolOp::Or, x, y)) if !on_true => {
            cond_facts(c, *x, false, out);
            cond_facts(c, *y, false, out);
        }
        _ => {}
    }
}

/// 辺 (bi → to) の事実が、`to` が支配する範囲で成り立つか (下の `collect_facts` の説明)。
fn edge_scoped(c: &Ctx, preds: &HashMap<usize, Vec<usize>>, bi: usize, to: usize) -> bool {
    let others_inside = preds.get(&to).is_some_and(|ps| ps.iter().filter(|p| **p == bi).count() == 1 && ps.iter().all(|p| *p == bi || c.dom.dominates(to, *p)));
    to != 0 && !c.dom.dominates(to, bi) && others_inside
}

fn preds_of(c: &Ctx) -> HashMap<usize, Vec<usize>> {
    let mut preds: HashMap<usize, Vec<usize>> = HashMap::new();
    for bi in (0..c.f.blocks.len()).filter(|bi| c.dom.reachable(*bi)) {
        for t in succs(c.f, bi) {
            preds.entry(t).or_default().push(bi);
        }
    }
    preds
}

/// 関数の大小の事実: `index.check i, len` (以降の命令で `i < len`) と、条件分岐の辺 (その辺だけから入るブロックが支配する範囲で成り立つ)。
fn collect_facts(c: &Ctx) -> Vec<(Scope, Fact)> {
    let mut out = vec![];
    // 辺 (bi → to) の事実は、`to` が支配する範囲で成り立つ: bi は `to` に支配されず、`to` へのほかの辺はすべて `to` に支配される側 (戻る辺) から来る
    // (そのとき `to` への最初の入りは必ずこの辺で、事実に出る値は `to` に支配されない場所で定義されるので、範囲の中では変わらない)。
    let preds = preds_of(c);
    for (bi, b) in c.f.blocks.iter().enumerate().filter(|(bi, _)| c.dom.reachable(*bi)) {
        for (k, j) in b.insts.iter().enumerate() {
            if let Op::IndexCheck { i, len } = j.op {
                out.push((Scope::Inst(bi, k + 1), Fact { x: i, y: len, strict: true }));
            }
        }
        if let Term::BrIf(cv, t, e) = &b.term {
            for (to, on_true) in [(t.0, true), (e.0, false)] {
                if edge_scoped(c, &preds, bi, to) {
                    let mut fs = vec![];
                    cond_facts(c, *cv, on_true, &mut fs);
                    out.extend(fs.into_iter().map(|f| (Scope::Block(to), f)));
                }
            }
        }
    }
    out
}

/// 列挙型の tag の事実 (`tag (load r) == k` の辺。`and` の真・`or` の偽・`not`・ブロック引数を通す)。ブロック引数は、成り立たない定数の入り口を除いた全入り口が同じ事実を言うときだけ。
fn tag_facts(c: &Ctx, cv: VId, want: bool, depth: u32) -> Vec<TagFact> {
    if depth > 8 {
        return vec![];
    }
    let Some(d) = c.defs.get(&cv) else {
        let Some(args) = c.incoming.get(&cv) else { return vec![] };
        let mut acc: Option<Vec<TagFact>> = None;
        for a in args.iter().filter(|a| c.const_of(**a) != Some(!want as i128)) {
            let fs = tag_facts(c, *a, want, depth + 1);
            acc = Some(match acc {
                None => fs,
                Some(p) => p.into_iter().filter(|x| fs.contains(x)).collect(),
            });
        }
        return acc.unwrap_or_default();
    };
    match &d.2.op {
        Op::Cmp { cc, ty: Ty::I32, a, b } if (*cc == Cc::Eq && want) || (*cc == Cc::Ne && !want) => tag_cmp(c, *a, *b).or_else(|| tag_cmp(c, *b, *a)).into_iter().collect(),
        // `Option` の値の tag (bool。Some か) そのもの。
        Op::Tag(x) if d.2.ty == Ty::Bool => match c.defs.get(x) {
            Some((lb, lp, Inst { op: Op::Load(r), ty: Ty::Opt(pay), .. })) if matches!(c.tys.get(r), Some(Ty::Ref(_, Pointee::Opt(q))) if q == pay) => vec![TagFact { r: *r, t: Ty::Opt(*pay), k: want as u32, load: (*lb, *lp) }],
            _ => vec![],
        },
        Op::Not(x) => tag_facts(c, *x, !want, depth + 1),
        Op::Bool(BoolOp::And, x, y) if want => [tag_facts(c, *x, true, depth + 1), tag_facts(c, *y, true, depth + 1)].concat(),
        Op::Bool(BoolOp::Or, x, y) if !want => [tag_facts(c, *x, false, depth + 1), tag_facts(c, *y, false, depth + 1)].concat(),
        _ => vec![],
    }
}

/// `t == k` の `t` が列挙型の値の tag (`tag x`、`x = load r`、`r: ref<列挙型>`) で、`k` が変種の添字の定数のとき。
fn tag_cmp(c: &Ctx, t: VId, k: VId) -> Option<TagFact> {
    let kc = c.const_of(k)?;
    let Some((_, _, Inst { op: Op::Tag(x), ty: Ty::I32, .. })) = c.defs.get(&t) else { return None };
    let (lb, lp, Inst { op: Op::Load(r), ty: lt, .. }) = c.defs.get(x)? else { return None };
    let Ty::Ref(_, pt) = *c.tys.get(r)? else { return None };
    let Ty::Agg(e) = pt.ty() else { return None };
    let AggKind::Enum(vs) = &c.m.aggs.get(e as usize)?.kind else { return None };
    (*lt == Ty::Agg(e) && (0..vs.len() as i128).contains(&kc)).then_some(TagFact { r: *r, t: Ty::Agg(e), k: kc as u32, load: (*lb, *lp) })
}

fn collect_tag_facts(c: &Ctx) -> Vec<(Scope, TagFact)> {
    let preds = preds_of(c);
    let mut out = vec![];
    for (bi, b) in c.f.blocks.iter().enumerate().filter(|(bi, _)| c.dom.reachable(*bi)) {
        if let Term::BrIf(cv, t, e) = &b.term {
            for (to, on_true) in [(t.0, true), (e.0, false)] {
                if edge_scoped(c, &preds, bi, to) {
                    out.extend(tag_facts(c, *cv, on_true, 0).into_iter().map(|f| (Scope::Block(to), f)));
                }
            }
        }
    }
    out
}

/// 命令が主記憶へ書きうるか (書かないと言える命令の一覧にないものは、書くとみなす)。
fn may_write(op: &Op) -> bool {
    !matches!(
        op,
        Op::Const(_) | Op::Arith { .. } | Op::Cmp { .. } | Op::Neg { .. } | Op::FArith { .. } | Op::Shift { .. } | Op::MinMax { .. } | Op::FUn { .. } | Op::FBin { .. } | Op::Conv { .. } | Op::Bitcast { .. } | Op::Not(_) | Op::Bool(..)
            | Op::BitCount { .. } | Op::Make { .. } | Op::Field { .. } | Op::SetField { .. } | Op::Tag(_) | Op::Load(_) | Op::FieldAddr { .. } | Op::AsShared(_) | Op::Borrow { .. } | Op::ScopeEnd(_) | Op::Carry { .. } | Op::Own { .. }
            | Op::Reborrow(_) | Op::Some(_) | Op::Ok(_) | Op::Err(_) | Op::Payload(_) | Op::Checked { .. } | Op::FrameBytes { .. } | Op::StaticBytes(_) | Op::GlobalBytes { .. } | Op::PtrAdd { .. } | Op::MemLoad { .. }
            | Op::IndexCheck { .. } | Op::EffNote { .. } | Op::Alloca
    )
}

/// 位置 `from` の命令 (tag の読み) の後から位置 `to` の命令の前まで、通りうる道のどこにも主記憶への書き込みがない (道は CFG の上で見る。`to` が `from` から届かなければ偽)。
/// `from` をもう一度通る道は、読み直すので数えない (`to` の前に最後に実行された読みから先だけを見る)。
fn no_write_between(c: &Ctx, from: (usize, usize), to: (usize, usize)) -> bool {
    let n = c.f.blocks.len();
    let len = |b: usize| c.f.blocks[b].insts.len();
    let clean = |b: usize, lo: usize, hi: usize| c.f.blocks[b].insts.get(lo..hi.max(lo)).is_some_and(|is| is.iter().all(|i| !may_write(&i.op)));
    if from.0 == to.0 && from.1 < to.1 {
        return clean(from.0, from.1, to.1 - 1);
    }
    // 1 辺以上で届くブロック。`from` のブロックには入れるが、そこから先へは広げない (読みの再実行になる)。
    let reach = |start: usize, next: &dyn Fn(usize) -> Vec<usize>| {
        let mut seen = vec![false; n];
        let mut st = next(start);
        while let Some(b) = st.pop() {
            if !seen[b] {
                seen[b] = true;
                if b != from.0 {
                    st.extend(next(b));
                }
            }
        }
        seen
    };
    let preds = preds_of(c);
    let fwd = reach(from.0, &|b| succs(c.f, b));
    let bwd = reach(to.0, &|b| preds.get(&b).cloned().unwrap_or_default());
    fwd[to.0] && clean(from.0, from.1, len(from.0)) && clean(to.0, 0, to.1 - 1) && (0..n).all(|b| b == from.0 || !(fwd[b] && bwd[b]) || clean(b, 0, len(b)))
}

/// 番地・参照の別名 (bitcast・借用・複製) を通り抜けた先の値。
fn peel(c: &Ctx, mut v: VId) -> VId {
    for _ in 0..8 {
        match c.defs.get(&v).map(|d| &d.2.op) {
            Some(Op::Bitcast { a, .. } | Op::AsShared(a) | Op::Borrow { a, .. } | Op::Reborrow(a)) => v = *a,
            _ => break,
        }
    }
    v
}

/// 2 つの番地が同じ値か (別名を通り抜けて同じ値、または同じ位置の `field` / `fieldaddr` で元が同じ番地)。
fn same_addr(c: &Ctx, v: VId, w: VId) -> bool {
    let (v, w) = (peel(c, v), peel(c, w));
    v == w
        || match (c.defs.get(&v).map(|d| &d.2.op), c.defs.get(&w).map(|d| &d.2.op)) {
            (Some(Op::Field { a: a1, off: o1 }), Some(Op::Field { a: a2, off: o2 })) | (Some(Op::FieldAddr { a: a1, off: o1 }), Some(Op::FieldAddr { a: a2, off: o2 })) => o1 == o2 && same_addr(c, *a1, *a2),
            _ => false,
        }
}

/// 区域 `a` が列挙型 1 つ (`One(Agg 列挙型)`) なら、その列挙型の添字。
fn enum_area(c: &Ctx, a: u32) -> Option<u32> {
    match c.area(a) {
        Ok(Area::One(Ty::Agg(e))) if matches!(c.m.aggs.get(*e as usize).map(|d| &d.kind), Some(AggKind::Enum(_))) => Some(*e),
        _ => None,
    }
}

/// 列挙型のペイロードの欄の番地: `p` (区域 a = `One(列挙型 e)`) に定数 `off` を足した番地を、変種 k のペイロードの欄の型で型づけてよいときのその型。
/// 証拠は 3 つ: (1) 同じ番地 (`same_addr`) の列挙型の値を位置 `load` で読んで tag を比べた辺が、この ptr.add を支配する (`tagfacts`)、(2) 比べた定数が変種 k の添字、
/// (3) 変種 k に位置 `off` の欄があり、その型が返る型。tag を読んでからここまでに主記憶へ書きうる命令がない道だけを通す (`no_write_between`)。
fn enum_payload(c: &Ctx, at: (usize, usize), a: u32, p: VId, off: VId) -> Result<Ty, String> {
    let e = enum_area(c, a).ok_or("列挙型の区域ではない")?;
    let Some(AggKind::Enum(vs)) = c.m.aggs.get(e as usize).map(|d| &d.kind) else { return Err("列挙型の区域ではない".into()) };
    let o = c.const_of(off).and_then(|o| u32::try_from(o).ok()).ok_or("列挙型のペイロードの番地への ptr.add の位置が定数でない")?;
    for (_, tf) in c.tagfacts.iter().filter(|(sc, tf)| tf.t == Ty::Agg(e) && matches!(sc, Scope::Block(b) if c.dom.dominates(*b, at.0)) && same_addr(c, tf.r, p)) {
        if !no_write_between(c, tf.load, at) {
            continue;
        }
        return vs.get(tf.k as usize).and_then(|v| v.fields.iter().find(|f| f.off == o)).map(|f| f.ty).ok_or_else(|| format!("変種 {} に +{} のペイロードの欄がない", tf.k, o));
    }
    Err("列挙型のペイロードの番地に、tag を確かめた辺 (同じ値・間に書き込みなし) が支配していない".into())
}

/// `Option` の値への参照 `a` (`ref<Option<pay>>`) の先のペイロード (位置 0) への番地 (区域 k = `One(pay の型)`): `Some` の tag を同じ番地から読んで確かめた辺が支配し、間に書き込みがないとき。
fn opt_payload_ptr(c: &Ctx, at: (usize, usize), a: VId, pay: Pay) -> Result<(), String> {
    for (_, tf) in c.tagfacts.iter().filter(|(sc, tf)| tf.t == Ty::Opt(pay) && tf.k == 1 && matches!(sc, Scope::Block(b) if c.dom.dominates(*b, at.0)) && same_addr(c, tf.r, a)) {
        if no_write_between(c, tf.load, at) {
            return Ok(());
        }
    }
    Err("Option のペイロードの番地に、Some の tag を確かめた辺 (同じ値・間に書き込みなし) が支配していない".into())
}

/// 下ろしの型づけ用の手がかり: 列挙型の区域の番地への ptr.add のうち、`enum_payload` が型を言えるものの (結果の値, 欄の型)。
pub fn payload_types(m: &Module, f: &Func) -> Vec<(VId, Ty)> {
    let c = build_ctx(m, f);
    let mut out = vec![];
    for (bi, b) in f.blocks.iter().enumerate().filter(|(bi, _)| c.dom.reachable(*bi)) {
        for (k, i) in b.insts.iter().enumerate() {
            if let Op::PtrAdd { p, off } = &i.op {
                if let Some(Ty::Ptr(a)) = c.tys.get(p) {
                    if let Ok(t) = enum_payload(&c, (bi, k + 1), *a, *p, *off) {
                        out.push((i.dst, t));
                    }
                }
            }
        }
    }
    out
}

/// 値 `v` が、大きさの分かる領域 (static.bytes・frame.bytes。直接かその先頭を要素の列へ読み替えたもの) の先頭なら、その領域のバイト数。
fn region_bytes(c: &Ctx, v: VId) -> Option<u64> {
    let direct = |v: VId| match &c.defs.get(&v)?.2.op {
        Op::StaticBytes(b) => Some(b.len() as u64),
        Op::FrameBytes { size } | Op::GlobalBytes { size, .. } => Some(*size as u64),
        // null (要素が 0 個の空の列)。
        Op::Const(0) => Some(0),
        _ => None,
    };
    let at_off = |p: VId, off: VId| direct(p)?.checked_sub(u64::try_from(c.const_of(off)?).ok()?);
    match &c.defs.get(&v)?.2.op {
        // 領域の中の定数の位置 (残りの大きさ) を読み替えただけのものも同じ番地。
        Op::Bitcast { a, .. } => match &c.defs.get(a)?.2.op {
            Op::PtrAdd { p, off } => at_off(*p, *off),
            _ => direct(*a),
        },
        // 領域の中の定数の位置 (残りの大きさ)。
        Op::PtrAdd { p, off } => at_off(*p, *off),
        _ => direct(v),
    }
}

/// 型 `t` が「要素の列の ptr と長さ」の組の形 (構造体で、+0 が型つきの要素の列の ptr、次が `len_off` の usize) なら、その欄。
fn slice_shape<'a>(c: &Ctx<'a>, t: Ty) -> Option<&'a [Field]> {
    let Ty::Agg(ai) = t else { return None };
    let AggKind::Struct(fs) = &c.m.aggs.get(ai as usize)?.kind else { return None };
    let (f0, f1) = (fs.first()?, fs.get(1)?);
    let Ty::Ptr(k) = f0.ty else { return None };
    let Some(Area::Elems { len_off, .. }) = c.m.areas.get((k as usize).wrapping_sub(1)) else { return None };
    (k != 0 && f0.off == 0 && f1.ty == Ty::Usize && f1.off == *len_off).then_some(&fs[..])
}

/// `make` が「要素の列の ptr と長さ」の組 (`fat` の形: +0 が型つきの要素の列の ptr、+len_off が usize) を作るとき、組が食い違わない証拠があるか。
/// 証拠の形: (1) 大きさの分かる領域の先頭と、それに収まる定数の長さ、(2) 同じ入れ物の ptr の欄と長さの欄を読んだもの (複写)。
/// 無ければ型なしの Ptr の命令 1 つと数える (組の食い違いは、後の `ptr.add` の範囲の検算の前提を壊す)。
fn slice_pair(c: &Ctx, at: (usize, usize), t: Ty, fields: &[VId]) -> Result<usize, String> {
    slice_pair_d(c, at, t, fields, 0)
}

/// 組の欄がすべて同じブロックのブロック引数なら、そのブロックへの全入り口の組 (入り口のブロックの終わりの位置で) が証拠を持つときだけ通す (輪で持ち回す引数は深さの上限で数える側に倒れる)。
fn param_pair(c: &Ctx, t: Ty, fields: &[VId], depth: u32) -> bool {
    let pos = |v: VId| c.f.blocks.iter().enumerate().skip(1).find_map(|(b, bl)| bl.params.iter().position(|p| p.0 == v).map(|i| (b, i)));
    let Some((b, _)) = fields.first().and_then(|v| pos(*v)) else { return false };
    let idx: Vec<usize> = fields.iter().filter_map(|v| pos(*v).filter(|x| x.0 == b).map(|x| x.1)).collect();
    if idx.len() != fields.len() || depth > 3 {
        return false;
    }
    let mut seen = false;
    for pb in (0..c.f.blocks.len()).filter(|pb| c.dom.reachable(*pb)) {
        let ts: Vec<&Target> = match &c.f.blocks[pb].term {
            Term::Br(t) => vec![t],
            Term::BrIf(_, t, e) => vec![t, e],
            _ => vec![],
        };
        for tg in ts.into_iter().filter(|tg| tg.0 == b) {
            seen = true;
            let args: Vec<VId> = idx.iter().map(|i| tg.1[*i]).collect();
            if !matches!(slice_pair_d(c, (pb, c.f.blocks[pb].insts.len() + 1), t, &args, depth + 1), Ok(0)) {
                return false;
            }
        }
    }
    seen
}

fn slice_pair_d(c: &Ctx, at: (usize, usize), t: Ty, fields: &[VId], depth: u32) -> Result<usize, String> {
    let Some(fs) = slice_shape(c, t) else { return Ok(0) };
    if param_pair(c, t, fields, depth) {
        return Ok(0);
    }
    let Ty::Ptr(k) = fs[0].ty else { return Ok(0) };
    let Area::Elems { elem, .. } = *c.area(k)? else { return Ok(0) };
    if fields.len() != fs.len() {
        return Ok(0);
    }
    let mut p = fields[0];
    // 切り出し (`cut_ptradd` が形と範囲を見た、オフセット 0 でない ptr.add): 組の証拠になる。
    if matches!(c.defs.get(&p).map(|d| &d.2.op), Some(Op::PtrAdd { off, .. }) if c.const_of(*off) != Some(0)) && c.tys.get(&p) == Some(&fs[0].ty) {
        return Ok(0);
    }
    // オフセット 0 の ptr.add は同じ番地。
    while let Some(Op::PtrAdd { p: q, off }) = c.defs.get(&p).map(|d| &d.2.op) {
        if c.const_of(*off) != Some(0) {
            break;
        }
        p = *q;
    }
    // 確保したばかりの 1 バイト要素の列 (`heap.alloc n`): 残りの欄 (len・cap) がすべて n 以下と分岐の事実から言えること。
    if let Some(n) = fresh_alloc_elems(c, k, p) {
        if fs.iter().zip(fields).skip(1).all(|(f, v)| f.ty == Ty::Usize && c.reach(at, *v, false, &|x| x == n)) {
            return Ok(0);
        }
    }
    // 先頭から n 個 (ptr は入れ物自身の ptr、長さ n ≤ 同じ入れ物の長さ。`s[..end]`)。cap の欄を持つ組には使わない。
    if fs.len() == 2 && fs[1].ty == Ty::Usize {
        if let Ok((h, po, is_mem)) = origin(c, p) {
            if let Some(len_at) = po.checked_add(fs[1].off) {
                // 長さの欄の読みそのもの (複写) は下の複写の規則 (間に書き込みがないこと) で見る。
                if !is_len_of(c, fields[1], h, len_at, is_mem) && c.reach(at, fields[1], false, &|v| is_len_of(c, v, h, len_at, is_mem)) {
                    return Ok(0);
                }
            }
        }
    }
    // 長さ (と cap) がすべて定数 0 なら、どの番地とでも組める (要素が 1 つも範囲に入らない)。
    if fs.iter().zip(fields).skip(1).all(|(f, v)| f.ty == Ty::Usize && c.const_of(*v) == Some(0)) {
        return Ok(0);
    }
    let sz = size_of(&c.m.aggs, elem) as i128;
    // 組の残りの欄 (len と、あれば cap の usize) が、すべて領域に収まる定数か、同じ入れ物の同じ位置の欄の読みか。
    let fits = |n: u64| fs.iter().zip(fields).skip(1).all(|(f, v)| f.ty == Ty::Usize && c.const_of(*v).is_some_and(|l| l >= 0 && l.saturating_mul(sz) <= n as i128));
    if region_bytes(c, p).is_some_and(fits) {
        return Ok(0);
    }
    if let Some(Op::Field { a: x, off: 0 }) = c.defs.get(&p).map(|d| &d.2.op) {
        if fs.iter().zip(fields).skip(1).all(|(f, v)| f.ty == Ty::Usize && matches!(c.defs.get(v).map(|d| &d.2.op), Some(Op::Field { a: y, off }) if y == x && *off == f.off)) {
            return Ok(0);
        }
    }
    // 同じ見出しの記憶から、間に書き込み・呼び出しを挟まずに読んだ ptr と長さ (と cap) の組 (`let s = v.as_str()` の形)。
    if let Some((bi, k0, Op::MemLoad { p: h, off: 0 })) = c.defs.get(&p).map(|d| (d.0, d.1, &d.2.op)) {
        let mut lo = k0;
        let mut hi = k0;
        let all = fs.iter().zip(fields).skip(1).all(|(f, v)| match c.defs.get(v) {
            Some((b2, k, i)) if *b2 == bi && f.ty == Ty::Usize && matches!(&i.op, Op::MemLoad { p: h2, off } if h2 == h && *off == f.off) => {
                lo = lo.min(*k);
                hi = hi.max(*k);
                true
            }
            _ => false,
        });
        let calm = c.f.blocks[bi].insts[lo - 1..hi].iter().all(|i| matches!(i.op, Op::Const(_) | Op::Arith { .. } | Op::Cmp { .. } | Op::Field { .. } | Op::MemLoad { .. } | Op::PtrAdd { .. } | Op::Bitcast { .. }));
        if all && calm {
            return Ok(0);
        }
    }
    Ok(1)
}

/// 要素の列の番地 `a` (区域 k = `Elems { elem, len_off }`) を、配列 `[elem; n]` (集成体 `ai`) への参照にする証拠: `len_covers` を見よ。
fn array_view(c: &Ctx, at: (usize, usize), a: VId, k: u32, ai: u32) -> Result<(), String> {
    let Area::Elems { elem, .. } = *c.area(k)? else { return Err("要素の列ではない".into()) };
    let Some(AggKind::Array(et, n)) = c.m.aggs.get(ai as usize).map(|d| &d.kind) else { return Err("配列への参照ではない".into()) };
    if *et != elem {
        return Err(format!("要素の列の要素 {} と配列の要素 {} が違う", elem.name(), et.name()));
    }
    len_covers(c, at, a, k, *n)
}

/// 要素の列 (区域 j) → 同じ要素の固定長の列 (区域 k) の番地 `a` の読み替え (`&[T; N]` の引数): `len_covers` が n を言うときだけ。
fn elems_to_fixed(c: &Ctx, at: (usize, usize), j: u32, k: u32, a: VId) -> Result<(), String> {
    let Area::Fixed { n, .. } = *c.area(k)? else { return Err("固定長の列ではない".into()) };
    if !elems_fixed_pair(c.m, j, k) {
        return Err("要素の列と固定長の列の要素の型が違う".into());
    }
    len_covers(c, at, a, j, n)
}

/// 要素の列の番地 `a` (区域 k = `Elems { len_off, .. }`) の出どころの入れ物の長さについて、「n - 1 < 長さ」(`index.check`) か「n ≤ 長さ」がこの命令を支配すること。
/// n 個の要素は長さの内なので、先頭から n 個を同じ要素の型の値として読み書きしても範囲の内。
fn len_covers(c: &Ctx, at: (usize, usize), a: VId, k: u32, n: u32) -> Result<(), String> {
    let Area::Elems { len_off, .. } = *c.area(k)? else { return Err("要素の列ではない".into()) };
    let (h, po, is_mem) = origin(c, a)?;
    let len_at = po.checked_add(len_off).ok_or("len_off が大きすぎる")?;
    let n = n as i128;
    // 組 `make(p, 定数)` の長さの定数が n 以上なら、事実なしで言える。
    if po == 0 && len_off == 8 && !is_mem && matches!(c.defs.get(&h).map(|d| &d.2.op), Some(Op::Make { variant: None, fields }) if fields.len() == 2 && c.const_of(fields[1]).is_some_and(|l| l >= n)) {
        return Ok(());
    }
    if n == 0 || c.facts.iter().any(|(sc, fa)| c.in_scope(sc, at) && is_len_of(c, fa.y, h, len_at, is_mem) && c.const_of(fa.x).is_some_and(|x| if fa.strict { x + 1 >= n } else { x >= n })) {
        return Ok(());
    }
    Err(format!("要素 {} 個の列への読み替えに、長さ ≥ {} を言う支配する事実がない", n, n))
}

/// 区域 j が要素の列で、区域 k が同じ要素の固定長の列か (型の形だけ)。
pub fn elems_fixed_pair(m: &Module, j: u32, k: u32) -> bool {
    matches!((m.areas.get((j as usize).wrapping_sub(1)), m.areas.get((k as usize).wrapping_sub(1))), (Some(Area::Elems { elem: e1, .. }), Some(Area::Fixed { elem: e2, .. })) if e1 == e2)
}

/// 固定長の列 (区域 j) の番地 `a` (大きさの分かる領域の先頭) を、同じ要素の列 (区域 k) にする向きか。
fn fixed_to_elems(c: &Ctx, j: u32, k: u32, a: VId) -> bool {
    match c.area(j) {
        Ok(Area::Fixed { elem, n }) => fixed_elems_pair(c.m, j, k) && region_bytes(c, a).is_some_and(|b| b >= size_of(&c.m.aggs, *elem) as u64 * *n as u64),
        _ => false,
    }
}

/// 区域 j が固定長の列で、区域 k が同じ要素の列か (型の形だけ。領域の先頭かは `ptrcheck` が見る)。
pub fn fixed_elems_pair(m: &Module, j: u32, k: u32) -> bool {
    matches!((m.areas.get((j as usize).wrapping_sub(1)), m.areas.get((k as usize).wrapping_sub(1))), (Some(Area::Fixed { elem: e1, .. }), Some(Area::Elems { elem: e2, .. })) if e1 == e2)
}

/// 区域 `Rec { size, fields }` が構造体 `ai` の配置そのもの (大きさ・欄の位置と型が同じ) か。
fn rec_is_agg(m: &Module, size: u32, fields: &[(u32, Ty)], ai: u32) -> bool {
    let Some(d) = m.aggs.get(ai as usize) else { return false };
    let AggKind::Struct(fs) = &d.kind else { return false };
    d.size == size && fs.len() == fields.len() && fs.iter().zip(fields).all(|(f, (o, t))| f.off == *o && f.ty == *t)
}

/// 区域 j, k の一方が `One(Agg ai)`、他方がその構造体と同じ配置の `Rec` か。
pub fn one_rec_pair(m: &Module, j: u32, k: u32) -> bool {
    let at = |x: u32| m.areas.get((x as usize).wrapping_sub(1));
    match (at(j), at(k)) {
        (Some(Area::One(Ty::Agg(ai))), Some(Area::Rec { size, fields })) | (Some(Area::Rec { size, fields }), Some(Area::One(Ty::Agg(ai)))) => rec_is_agg(m, *size, fields, *ai),
        _ => false,
    }
}

fn one_of(c: &Ctx, k: u32, t: Ty, what: &str) -> Result<usize, String> {
    match c.area(k)? {
        Area::One(ot) if *ot == t => Ok(0),
        _ => Err(format!("{}: 区域 {} が 1 つの {} ではない", what, k, t.name())),
    }
}

/// 要素の列の番地 `p` の出どころ: 入れ物 h の位置 po の欄 (`mem.load` なら true、`field` なら false)。オフセット 0 の `ptr.add` は同じ番地として通り抜ける。
fn origin(c: &Ctx, mut p: VId) -> Result<(VId, u32, bool), String> {
    for _ in 0..8 {
        match c.defs.get(&p).map(|d| &d.2.op) {
            Some(Op::MemLoad { p: h, off: po }) => return Ok((*h, *po, true)),
            Some(Op::Field { a: h, off: po }) => return Ok((*h, *po, false)),
            Some(Op::PtrAdd { p: q, off }) if c.const_of(*off) == Some(0) => p = *q,
            _ => break,
        }
    }
    Err("要素の列の番地は見出しの記憶 (mem.load) か fat の欄 (field) から読んだ値のはず".into())
}

/// `p` が `heap.alloc n` (か `heap.alloc.lim n`・`heap.realloc p, n`) の結果を 1 バイトの要素 (u8・i8) の列 (区域 `k`) にしたもの (オフセット 0 の `ptr.add` を通り抜ける) なら、その n (確保のバイト数 = 要素数)。
/// `a` を直に渡すと、`a` 自体が確保の結果のときも見る (bitcast の被演算子の側)。
fn fresh_alloc_elems(c: &Ctx, k: u32, mut a: VId) -> Option<VId> {
    if !matches!(c.area(k), Ok(Area::Elems { elem: Ty::U8 | Ty::I8, .. })) {
        return None;
    }
    for _ in 0..8 {
        match &c.defs.get(&a)?.2.op {
            Op::HeapAlloc(n) | Op::HeapAllocL(n) => return Some(*n),
            // 広げた (縮めた) 領域も、確保の要求バイト数 `size` までのどのビット列も正しい 1 バイト要素の列。
            Op::HeapRealloc { size, .. } | Op::HeapReallocL { size, .. } => return Some(*size),
            Op::Bitcast { src: Ty::Ptr(0), a: b } => a = *b,
            Op::Bitcast { src: Ty::Ptr(j), a: b } if *j == k => a = *b,
            Op::PtrAdd { p: q, off } if c.const_of(*off) == Some(0) => a = *q,
            _ => return None,
        }
    }
    None
}

/// 位置 `off` が `i * size` (size 1 なら `i` そのもの) の形のときの `i`。
fn index_of(c: &Ctx, off: VId, size: i128) -> Result<VId, String> {
    match c.defs.get(&off).map(|d| &d.2.op) {
        Some(Op::Arith { op: Aop::Mul, a, b, .. }) if c.const_of(*b) == Some(size) => Ok(*a),
        Some(Op::Arith { op: Aop::Mul, a, b, .. }) if c.const_of(*a) == Some(size) => Ok(*b),
        _ if size == 1 => Ok(off),
        _ => Err(format!("位置は i * {} の形のはず", size)),
    }
}

/// 添字の候補: `index_of` の形か、定数の位置 (定数の畳み込みが `i * size` を畳んだ後の形) なら、その添字と同じ値の定数の値番号すべて。
/// どれかに支配する `index.check` があればよい (値が同じ定数なので、どの番号の確かめも同じ範囲を言う)。
fn index_cands(c: &Ctx, off: VId, size: i128) -> Result<Vec<VId>, String> {
    let Some(o) = c.const_of(off).filter(|o| *o >= 0 && size > 0 && o % size == 0) else { return Ok(vec![index_of(c, off, size)?]) };
    let ivs: Vec<VId> = c.defs.iter().filter(|(_, d)| matches!(d.2.op, Op::Const(k) if k == o / size)).map(|(v, _)| *v).collect();
    if ivs.is_empty() { Err(format!("位置 {} の添字 {} の定数がない", o, o / size)) } else { Ok(ivs) }
}

/// `v` が入れ物 h の長さの欄 (位置 `len_at`) から読んだ値か。
fn is_len_of(c: &Ctx, v: VId, h: VId, len_at: u32, is_mem: bool) -> bool {
    // 組 `make(ptr, 長さ)` の長さの欄は、組を作ったときの長さの値そのもの (`field (make(p, l)), +8` は `l`)。
    if !is_mem && len_at == 8 && matches!(c.defs.get(&h).map(|d| &d.2.op), Some(Op::Make { variant: None, fields }) if fields.len() == 2 && fields[1] == v) {
        return true;
    }
    match c.defs.get(&v).map(|d| (&d.2.op, d.2.ty)) {
        Some((Op::MemLoad { p: h2, off: o }, Ty::Usize)) => is_mem && *h2 == h && *o == len_at,
        Some((Op::Field { a: h2, off: o }, Ty::Usize)) => !is_mem && *h2 == h && *o == len_at,
        _ => false,
    }
}

/// 要素の番地: `p` (区域 a = `Elems`) に `off` を足した結果が区域 r (= `One(elem)`) になる証拠 (添字 < 同じ入れ物の長さ。`index.check`・分岐の辺の事実から `<` / `≤` の鎖で)。
/// 区域 r == a (要素の列のまま): オフセット 0 か、`make` の ptr に 1 回だけ使う切り出し (`cut_ptradd`)。
fn elem_ptradd(c: &Ctx, at: (usize, usize), dst: VId, a: u32, r: u32, p: VId, off: VId) -> Result<(), String> {
    // 固定の配置 (`Rec`) の欄の番地: 定数の位置にある欄 (位置・型が一致) は、その欄 1 つの区域 (`One`)。
    if let Area::Rec { fields, .. } = c.area(a)? {
        let Some(o) = c.const_of(off).and_then(|o| u32::try_from(o).ok()) else { return Err("固定の配置の番地への ptr.add の位置が定数でない".into()) };
        return match (fields.iter().find(|(fo, _)| *fo == o), c.area(r)?) {
            (Some((_, ft)), Area::One(t)) if t == ft => Ok(()),
            // 欄が配列 `[elem; n]` (集成体) なら、その先頭の番地は同じ要素・同じ個数の固定長の列。
            (Some((_, Ty::Agg(ai))), Area::Fixed { elem, n }) if matches!(c.m.aggs.get(*ai as usize).map(|d| &d.kind), Some(AggKind::Array(et, m)) if et == elem && m == n) => Ok(()),
            // 欄の中 (入れ子の構造体の欄・配列の要素) の定数の位置: 値だけの欄 (`plain_at`) で、その位置のスカラーの型の 1 つの値の区域のとき。
            _ => match (fields.iter().find_map(|(fo, ft)| plain_at(&c.m.aggs, *ft, o.checked_sub(*fo)?)), c.area(r)?) {
                (Some(t), Area::One(rt)) if t == *rt => Ok(()),
                _ => Err(format!("固定の配置 (区域 {}) の +{} に区域 {} の欄がない", a, o, r)),
            },
        };
    }
    // 固定長の列: 結果は要素 1 つ。位置は定数 (要素の大きさの倍数で n 個の内) か、`添字 < n` が支配する分岐で言えるもの。
    if let Area::Fixed { elem, n } = *c.area(a)? {
        if !matches!(c.area(r)?, Area::One(t) if *t == elem) {
            return Err(format!("区域 {} が 1 つの {} ではない (固定長の列の ptr.add の結果の区域)", r, elem.name()));
        }
        let size = size_of(&c.m.aggs, elem) as i128;
        if let Some(o) = c.const_of(off) {
            return if o >= 0 && o % size == 0 && o / size < n as i128 { Ok(()) } else { Err(format!("固定長の列 (n = {}) の外の位置 {}", n, o)) };
        }
        let iv = index_of(c, off, size)?;
        if c.reach(at, iv, true, &|v| c.const_of(v).is_some_and(|k| k <= n as i128)) {
            return Ok(());
        }
        return Err("固定長の列の番地に、添字 < 個数を言う支配する分岐がない".into());
    }
    let Area::Elems { elem, len_off } = *c.area(a)? else {
        return Err(format!("区域 {} は要素の列ではない (ptr.add の結果を型つきにできるのは要素の列の番地だけ)", a));
    };
    if let Some(n) = fresh_alloc_elems(c, a, p) {
        // 確保したばかりの 1 バイト要素の列 (`heap.alloc n`): 添字 < n (確保したバイト数) が言えれば範囲の内。切り出しは通さない。
        if r != a && matches!(c.area(r)?, Area::One(t) if *t == elem) && c.reach(at, off, true, &|v| v == n) {
            return Ok(());
        }
        return Err("確保したばかりの列の番地に、添字 < 確保したバイト数を言う支配する分岐がない".into());
    }
    let (h, po, is_mem) = origin(c, p)?;
    let len_at = po.checked_add(len_off).ok_or("len_off が大きすぎる")?;
    let size = size_of(&c.m.aggs, elem) as i128;
    if r == a {
        if c.const_of(off) == Some(0) {
            return Ok(());
        }
        return cut_ptradd(c, at, dst, a, off, (h, len_at, is_mem), size);
    }
    if !matches!(c.area(r)?, Area::One(t) if *t == elem) {
        return Err(format!("区域 {} が 1 つの {} ではない (ptr.add の結果の区域)", r, elem.name()));
    }
    let ivs = index_cands(c, off, size)?;
    if ivs.iter().any(|&iv| c.reach(at, iv, true, &|v| is_len_of(c, v, h, len_at, is_mem))) {
        return Ok(());
    }
    // 書くだけの要素の番地 (`push`・`insert` の書き込み先) は、長さでなく容量の内でもよい (前提 `PREMISE_BUF`: 容量 ≤ 確保した要素の数)。
    // 容量の内の要素は未初期化なので、読めない (結果は書き込みにだけ使う)。見出しは {要素の列, 長さ, 容量} の 24 バイトの `Rec` に限る。
    let hdr = matches!(c.tys.get(&h), Some(Ty::Ptr(j)) if matches!(c.area(*j), Ok(Area::Rec { size: 24, fields }) if fields.as_slice() == [(0, Ty::Ptr(a)), (8, Ty::Usize), (16, Ty::Usize)]));
    if is_mem && len_off == 8 && po == 0 && hdr && write_only(c, dst) && ivs.iter().any(|&iv| c.reach(at, iv, true, &|v| is_len_of(c, v, h, 16, true))) {
        return Ok(());
    }
    Err("要素の番地に、同じ入れ物の長さと添字を照らす支配する index.check (か添字 < 長さの分岐) がない".into())
}

/// `dst` の使い道が、書き込み (`mem.store` の番地・参照にして `store` の番地) だけか。
fn write_only(c: &Ctx, dst: VId) -> bool {
    let used_by = |v: VId| -> Vec<&Inst> { c.f.blocks.iter().flat_map(|b| b.insts.iter()).filter(|j| operands(&j.op).contains(&v)).collect() };
    let in_term = |v: VId| {
        c.f.blocks.iter().any(|b| match &b.term {
            Term::Br(t) => t.1.contains(&v),
            Term::BrIf(cv, t, e) => *cv == v || t.1.contains(&v) || e.1.contains(&v),
            Term::Ret(r) => *r == v,
            Term::Unreachable => false,
        })
    };
    if in_term(dst) {
        return false;
    }
    used_by(dst).into_iter().all(|j| match &j.op {
        Op::MemStore { p, v, .. } => *p == dst && *v != dst,
        Op::Bitcast { a, .. } if *a == dst && matches!(j.ty, Ty::Ref(..)) => !in_term(j.dst) && used_by(j.dst).into_iter().all(|k| matches!(&k.op, Op::Store { ptr, val } if *ptr == j.dst && *val != j.dst)),
        _ => false,
    })
}

/// 切り出し `ptr.add(p, from * size)` (結果は要素の列のまま): 結果の使い道が `make(ptr, end - from)` の 1 つだけで、`from ≤ end ≤ 入れ物の長さ` が支配する分岐で言えること。
/// 結果の ptr を長さ `end - from` の組にしか使えないので、組の「ptr から長さ個の要素が確保の中」が保たれる (`slice_pair` はこの形を証拠にする)。
fn cut_ptradd(c: &Ctx, at: (usize, usize), dst: VId, a: u32, off: VId, (h, len_at, is_mem): (VId, u32, bool), size: i128) -> Result<(), String> {
    let froms = index_cands(c, off, size)?;
    let mut users: Vec<&Inst> = vec![];
    for b in &c.f.blocks {
        for j in &b.insts {
            if operands(&j.op).contains(&dst) {
                users.push(j);
            }
        }
        let term_uses = match &b.term {
            Term::Br(t) => t.1.contains(&dst) as usize,
            Term::BrIf(cv, t, e) => (*cv == dst) as usize + t.1.contains(&dst) as usize + e.1.contains(&dst) as usize,
            Term::Ret(v) => (*v == dst) as usize,
            Term::Unreachable => 0,
        };
        if term_uses > 0 {
            return Err("切り出しの結果の ptr は make の欄にだけ使える".into());
        }
    }
    let bad = || "切り出しの結果の ptr は make(ptr, 終わり - 始め) の 1 つにだけ使える".to_string();
    let [mk] = users[..] else { return Err(bad()) };
    let Op::Make { variant: None, fields } = &mk.op else { return Err(bad()) };
    let ok_shape = slice_shape(c, mk.ty).is_some_and(|fs| matches!(fs[0].ty, Ty::Ptr(k) if k == a) && fs.len() == 2);
    if !(ok_shape && fields.len() == 2 && fields[0] == dst && fields.iter().filter(|v| **v == dst).count() == 1) {
        return Err(bad());
    }
    // (始め, 終わり) の候補。`終わり - 始め` が引き算ならその 2 つ。定数の畳み込みが畳んだ後 (始めも終わりも定数) なら、差が合う定数の組 (始め ≤ 終わりは値で言える)。
    let pairs: Vec<(VId, VId, bool)> = match (c.defs.get(&fields[1]).map(|d| &d.2.op), c.const_of(off)) {
        (Some(Op::Arith { op: Aop::Sub, a: end, b: from2, .. }), _) if froms.contains(from2) => vec![(*from2, *end, false)],
        (Some(Op::Const(d)), Some(o)) if *d >= 0 && size > 0 && o % size == 0 => {
            let e = o / size + *d;
            let ends = c.defs.iter().filter(|(_, x)| matches!(x.2.op, Op::Const(k) if k == e)).map(|(v, _)| *v);
            ends.flat_map(|end| froms.iter().map(move |f| (*f, end, true))).collect()
        }
        _ => return Err(bad()),
    };
    if pairs.iter().any(|&(from, end, consts)| (consts || c.reach(at, from, false, &|v| v == end)) && c.reach(at, end, false, &|v| is_len_of(c, v, h, len_at, is_mem))) {
        return Ok(());
    }
    Err("切り出しに、始め ≤ 終わり ≤ 同じ入れ物の長さを言う支配する分岐がない".into())
}

/// 型なしの Ptr の命令の数 (関数ごと。検算に失敗したら 0)。証明書の前提 (区域 0) の材料。
pub fn untyped_ops(m: &Module, f: &Func) -> usize {
    check(m, f).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(areas: &str, body: &str) -> Module {
        let text = format!("kir 2\n\n{}\nfn t.m key=t.m uses=[] panics=may stack=- ret=unit\n{}end t.m\n", areas, body);
        parse_module(&text).unwrap_or_else(|e| panic!("{}\n{}", e, text))
    }

    // area#1 = 見出し {ptr#2 @0, usize @8 (長さ), usize @16}、area#2 = u8 の列 (長さは +8)、area#3 = u8 1 つ。
    const AREAS: &str = "area#1 rec 24 0:ptr#2,8:usize,16:usize\narea#2 elems u8 8\narea#3 one u8\n";

    fn run(body: &str) -> Result<usize, String> {
        let m = module(AREAS, body);
        check(&m, &m.funcs[0])
    }

    const GOOD: &str = "  b0(%0: ptr#1, %1: usize):
    %2: ptr#2 = mem.load.ptr#2 %0 +0
    %3: usize = mem.load.usize %0 +8
    %4: unit = index.check %1, %3
    %5: ptr#3 = ptr.add %2, %1
    %6: u8 = mem.load.u8 %5 +0
    %7: unit = const.unit ()
    ret %7
";

    #[test]
    fn area_table_round_trips_and_is_checked() {
        let m = module(AREAS, GOOD);
        assert_eq!(m.areas.len(), 3);
        assert!(print_module(&m).contains("area#2 elems u8 8\narea#3 one u8\n"));
        assert_eq!(parse_module(&print_module(&m)).unwrap(), m);
        assert!(check_areas(&m).is_empty());
        // 欄が重なる・大きさを超える・存在しない区域を指す・要素の大きさが 0 の行は表の検査で落ちる。
        for bad in ["area#1 rec 24 0:ptr#2,4:usize", "area#1 rec 8 0:usize,8:usize", "area#1 rec 8 0:ptr#9"] {
            let m = module(bad, "  b0():\n    %0: unit = const.unit ()\n    ret %0\n");
            assert!(!check_areas(&m).is_empty(), "{}", bad);
        }
        // 表にない区域の番号を型に使う関数は verify_module が拒む。
        let m = module("", "  b0(%0: ptr#4):\n    %1: unit = const.unit ()\n    ret %1\n");
        assert!(!verify_module(&m).is_empty());
    }

    #[test]
    fn address_taken_function_cannot_take_typed_ptr() {
        // 間接呼び出しは引数の区域を照らせないので、fnaddr の呼び先は型つきの ptr を引数に持てない。
        let text = |p: &str| {
            format!(
                "kir 2\nsig#0 uses[] never\n\narea#1 one u8\n\nfn t.g key=t.g uses=[] panics=never stack=- ret=unit\n  b0(%0: {p}):\n    %1: unit = const.unit ()\n    ret %1\nend t.g\n\n\
                 fn t.m key=t.m uses=[] panics=never stack=- ret=unit\n  b0():\n    %0: fn#0 = fnaddr t.g\n    %1: unit = const.unit ()\n    ret %1\nend t.m\n"
            )
        };
        assert!(verify_module(&parse_module(&text("ptr")).unwrap()).is_empty());
        let e = verify_module(&parse_module(&text("ptr#1")).unwrap());
        assert!(e.iter().any(|x| x.1.contains("型つきの ptr")), "{:?}", e);
    }

    // fat = {ptr#1 (u8 の列), usize}。
    const FAT: &str = "agg#0 struct fat size=16 align=8 {ptr:ptr#1@0 len:usize@8}\narea#1 elems u8 8\narea#2 one u8\n";

    #[test]
    fn elems_to_fixed_needs_a_dominating_length_fact() {
        // 要素の列 (fat の ptr の欄) → 固定長の列 (u8 4 個): 同じ fat の長さについて index.check 3 < len が支配するときだけ通る。
        let ar = format!("{}area#3 fixed u8 4\n", FAT);
        let with = |k: u32, check: bool| {
            format!(
                "  b0(%0: agg#0):\n    %1: ptr#1 = field %0, +0\n    %2: usize = const.usize {}\n    %3: usize = field %0, +8\n{}    %5: ptr#3 = bitcast.ptr#3.ptr#1 %1\n    %6: unit = const.unit ()\n    ret %6\n",
                k,
                if check { "    %4: unit = index.check %2, %3\n" } else { "" }
            )
        };
        let m = module(&ar, &with(3, true));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0), "{:?}", check(&m, &m.funcs[0]));
        assert!(verify_module(&m).is_empty(), "{:?}", verify_module(&m));
        // 確かめが無い・足りない (2 < len は 3 個しか言わない) と通らない。
        for (k, c) in [(3, false), (2, true)] {
            let m = module(&ar, &with(k, c));
            assert!(check(&m, &m.funcs[0]).is_err(), "k={} check={}", k, c);
        }
        // 別の fat の長さでは通らない。
        let other = "  b0(%0: agg#0, %7: agg#0):\n    %1: ptr#1 = field %0, +0\n    %2: usize = const.usize 3\n    %3: usize = field %7, +8\n    %4: unit = index.check %2, %3\n    %5: ptr#3 = bitcast.ptr#3.ptr#1 %1\n    %6: unit = const.unit ()\n    ret %6\n";
        let m = module(&ar, other);
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    #[test]
    fn slice_pair_needs_evidence() {
        // 文字列リテラル: static.bytes の先頭を要素の列にして、収まる定数の長さと組む。型なしの Ptr の命令には数えない。
        let lit = |n: u32| format!("  b0():\n    %0: ptr = static.bytes 68656c6c6f\n    %1: ptr#1 = bitcast.ptr#1.ptr %0\n    %2: usize = const.usize {}\n    %3: agg#0 = make(%1, %2)\n    %4: unit = const.unit ()\n    ret %4\n", n);
        let m = module(FAT, &lit(5));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        // 領域より長い組は証拠にならない (数える)。
        let m = module(FAT, &lit(6));
        assert_eq!(check(&m, &m.funcs[0]), Ok(1));
        // 型なしの領域 (大きさの分からない ptr) を要素の列にするのは数える (組も数える)。
        let m = module(FAT, "  b0(%0: ptr, %1: usize):\n    %2: ptr#1 = bitcast.ptr#1.ptr %0\n    %3: agg#0 = make(%2, %1)\n    %4: unit = const.unit ()\n    ret %4\n");
        assert_eq!(check(&m, &m.funcs[0]), Ok(2));
        // 同じ fat の ptr の欄と長さの欄を読み直した組 (複写) は数えない。別の長さとの組は数える。
        let copy = "  b0(%0: agg#0, %5: usize):\n    %1: ptr#1 = field %0, +0\n    %2: usize = field %0, +8\n    %3: agg#0 = make(%1, %2)\n    %4: agg#0 = make(%1, %5)\n    %6: unit = const.unit ()\n    ret %6\n";
        let m = module(FAT, copy);
        assert_eq!(check(&m, &m.funcs[0]), Ok(1));
    }

    #[test]
    fn typed_element_read_passes() {
        assert_eq!(run(GOOD), Ok(0));
    }

    #[test]
    fn missing_or_foreign_index_check_is_rejected() {
        let no_check = GOOD.replace("    %4: unit = index.check %1, %3\n", "");
        assert!(run(&no_check).unwrap_err().contains("index.check"));
        // 別の入れ物の長さでは照らせない。
        let other = "  b0(%0: ptr#1, %8: ptr#1, %1: usize):
    %2: ptr#2 = mem.load.ptr#2 %0 +0
    %3: usize = mem.load.usize %8 +8
    %4: unit = index.check %1, %3
    %5: ptr#3 = ptr.add %2, %1
    %6: u8 = mem.load.u8 %5 +0
    %7: unit = const.unit ()
    ret %7
";
        assert!(run(other).unwrap_err().contains("index.check"));
    }

    const LOOP: &str = "  b0(%0: ptr#1):
    %2: usize = mem.load.usize %0 +8
    %3: ptr#2 = mem.load.ptr#2 %0 +0
    %4: usize = const.usize 0
    br b1(%4)
  b1(%7: usize):
    %9: bool = icmp.lt.usize %7, %2
    br_if %9, b2(), b3()
  b2():
    %10: usize = const.usize 8
    %11: usize = mul.usize.wrap %7, %10
    %12: ptr#3 = ptr.add %3, %11
    %13: u64 = mem.load.u64 %12 +0
    %16: usize = const.usize 1
    %17: usize = add.usize.wrap %7, %16
    br b1(%17)
  b3():
    %18: unit = const.unit ()
    ret %18
";
    const LOOP_AREAS: &str = "area#1 rec 24 0:ptr#2,8:usize,16:usize\narea#2 elems u64 8\narea#3 one u64\n";

    #[test]
    fn loop_condition_is_evidence_but_only_on_its_edge() {
        // `ksn kir` が出す for 文の形 (`icmp.lt i, len` の真の辺の本体で i * 8 の番地を読む)。
        let m = module(LOOP_AREAS, LOOP);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        // 分岐の向きを入れ替える (本体が偽の辺 = i >= len の側) と証拠にならない。
        let m = module(LOOP_AREAS, &LOOP.replace("br_if %9, b2(), b3()", "br_if %9, b3(), b2()"));
        assert!(check(&m, &m.funcs[0]).unwrap_err().contains("index.check"));
    }

    #[test]
    fn field_type_and_range_are_checked() {
        // 見出しの +8 を u8 で読む・+4 を読む・見出しの外を読む。
        for bad in ["mem.load.u8 %0 +8", "mem.load.usize %0 +4", "mem.load.usize %0 +24"] {
            let b = format!("  b0(%0: ptr#1):\n    %1: {} = {}\n    %2: unit = const.unit ()\n    ret %2\n", bad.split('.').nth(2).unwrap().split(' ').next().unwrap(), bad);
            assert!(run(&b).is_err(), "{}", bad);
        }
    }

    #[test]
    fn untyped_pointer_cannot_be_stored_into_typed_field() {
        let b = "  b0(%0: ptr#1, %1: ptr):
    %2: unit = mem.store.ptr#2 %0 +0, %1
    ret %2
";
        assert!(run(b).unwrap_err().contains("型なしの ptr"));
    }

    #[test]
    fn untyped_ops_are_counted() {
        let b = "  b0(%0: ptr):
    %1: u8 = mem.load.u8 %0 +0
    %2: unit = const.unit ()
    ret %2
";
        assert_eq!(run(b), Ok(1));
    }

    // 切り出し `s.sub(a, b)` の形: a ≤ b ≤ len の分岐の中で ptr.add(a) と len = b - a の組を作る。
    const CUT: &str = "  b0(%0: agg#0, %1: usize, %2: usize):
    %3: ptr#1 = field %0, +0
    %4: usize = field %0, +8
    %5: bool = icmp.le.usize %1, %2
    %6: bool = icmp.le.usize %2, %4
    %7: bool = and.bool %5, %6
    br_if %7, b1(), b2()
  b1():
    %8: ptr#1 = ptr.add %3, %1
    %9: usize = sub.usize.wrap %2, %1
    %10: agg#0 = make(%8, %9)
    %11: unit = const.unit ()
    ret %11
  b2():
    %12: unit = const.unit ()
    ret %12
";

    #[test]
    fn cut_needs_ordering_facts_and_the_pair_shape() {
        let m = module(FAT, CUT);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        // b ≤ len を落とす (a ≤ b だけ) と、組が確保を超えうるので通らない。
        let m = module(FAT, &CUT.replace("%7: bool = and.bool %5, %6", "%7: bool = and.bool %5, %5"));
        assert!(check(&m, &m.funcs[0]).unwrap_err().contains("始め"));
        // 長さが end - from でない組・別の長さ (他の欄) との組は通らない。
        let m = module(FAT, &CUT.replace("sub.usize.wrap %2, %1", "sub.usize.wrap %1, %2"));
        assert!(check(&m, &m.funcs[0]).is_err());
        // 切り出しの ptr を make 以外にも使う (別の make に流す) のは通らない。
        let m = module(FAT, &CUT.replace("%11: unit = const.unit ()", "%13: agg#0 = make(%8, %4)\n    %11: unit = const.unit ()"));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    #[test]
    fn facts_chain_through_the_loop_header_and_zero_offset() {
        // starts_with の形: 添字 j < n (本体の辺) と n ≤ len (ループの前の分岐の辺)。ループの頭は戻る辺を持つが、事実は支配する範囲で成り立つ。
        let b = "  b0(%0: agg#0, %1: usize):
    %2: ptr#1 = field %0, +0
    %3: usize = field %0, +8
    %4: usize = const.usize 0
    %5: bool = icmp.lt.usize %3, %1
    br_if %5, b3(), b1(%4)
  b1(%6: usize):
    %7: bool = icmp.ge.usize %6, %1
    br_if %7, b3(), b2()
  b2():
    %8: ptr#1 = ptr.add %2, %4
    %9: ptr#2 = ptr.add %8, %6
    %10: u8 = mem.load.u8 %9 +0
    %11: usize = const.usize 1
    %12: usize = add.usize.wrap %6, %11
    br b1(%12)
  b3():
    %13: unit = const.unit ()
    ret %13
";
        let m = module(FAT, b);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
    }

    #[test]
    fn static_bytes_to_ref_needs_the_size() {
        let b = |n: &str| format!("  b0():\n    %0: ptr = static.bytes {}\n    %1: ref<u32> = bitcast.ref<u32>.ptr %0\n    %2: unit = const.unit ()\n    ret %2\n", n);
        let m = module("", &b("01020304"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        let m = module("", &b("0102"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(1));
    }

    #[test]
    fn header_copy_pair_needs_no_write_between() {
        // 見出し {ptr#1, len, cap} の +0 と +8 を続けて読んで組にする (as_str の形)。間に書き込みがあると通らない。
        let ar = "agg#0 struct fat size=16 align=8 {ptr:ptr#2@0 len:usize@8}\narea#1 rec 24 0:ptr#2,8:usize,16:usize\narea#2 elems u8 8\narea#3 one u8\n";
        let b = |mid: &str| format!("  b0(%0: ptr#1, %5: usize):\n    %1: ptr#2 = mem.load.ptr#2 %0 +0\n{}    %2: usize = mem.load.usize %0 +8\n    %3: agg#0 = make(%1, %2)\n    %4: unit = const.unit ()\n    ret %4\n", mid);
        let m = module(ar, &b(""));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        let m = module(ar, &b("    %6: unit = mem.store.usize %0 +8, %5\n"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(1));
    }

    #[test]
    fn struct_ref_and_its_rec_area_cast_both_ways() {
        // 構造体 vec {ptr#2, len, cap} への参照 ⇔ 同じ配置の見出しの区域の番地。配置が違う区域とは変換できない。
        let ar = "agg#0 struct vec size=24 align=8 {ptr:ptr#2@0 len:usize@8 cap:usize@16}\narea#1 rec 24 0:ptr#2,8:usize,16:usize\narea#2 elems u8 8\narea#3 rec 24 0:ptr#2,8:usize,16:u64\n";
        let b = |k: u32| format!("  b0(%0: ref<agg#0>):\n    %1: ptr#{k} = bitcast.ptr#{k}.ref<agg#0> %0\n    %2: ref<agg#0> = bitcast.ref<agg#0>.ptr#{k} %1\n    %3: unit = const.unit ()\n    ret %3\n");
        let m = module(ar, &b(1));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        let m = module(ar, &b(3));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    #[test]
    fn one_agg_and_its_rec_cast_both_ways() {
        // 構造体 1 つの区域 ⇔ 同じ配置の見出しの区域。配置が違う区域とは変換できない。
        let ar = "agg#0 struct vec size=24 align=8 {ptr:ptr#3@0 len:usize@8 cap:usize@16}\narea#1 one agg#0\narea#2 rec 24 0:ptr#3,8:usize,16:usize\narea#3 elems u8 8\narea#4 rec 24 0:ptr#3,8:usize,16:u64\n";
        let b = |k: u32| format!("  b0(%0: ptr#1):\n    %1: ptr#{k} = bitcast.ptr#{k}.ptr#1 %0\n    %2: usize = mem.load.usize %1 +8\n    %3: unit = const.unit ()\n    ret %3\n");
        let m = module(ar, &b(2));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        assert!(verify_module(&m).is_empty());
        let m = module(ar, &b(4));
        assert!(!verify_module(&m).is_empty());
    }

    #[test]
    fn fresh_alloc_copy_needs_the_size_fact() {
        // `heap.alloc n` を u8 の列にして、i < n の辺で 1 バイトずつ書き、長さ n の組にする (String の複製の形)。
        let ar = "agg#0 struct fat size=16 align=8 {ptr:ptr#1@0 len:usize@8}\narea#1 elems u8 8\narea#2 one u8\n";
        let body = "  b0(%0: usize):
    %1: ptr = heap.alloc %0
    %2: ptr#1 = bitcast.ptr#1.ptr %1
    %3: usize = const.usize 0
    br b1(%3)
  b1(%4: usize):
    %5: bool = icmp.lt.usize %4, %0
    br_if %5, b2(), b3()
  b2():
    %6: ptr#2 = ptr.add %2, %4
    %7: u8 = const.u8 0
    %8: unit = mem.store.u8 %6 +0, %7
    %9: usize = const.usize 1
    %10: usize = add.usize.wrap %4, %9
    br b1(%10)
  b3():
    %11: agg#0 = make(%2, %0)
    %12: unit = const.unit ()
    ret %12
";
        let m = module(ar, body);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        // 添字の辺の事実が無い (本体が偽の辺) と通らない。
        let m = module(ar, &body.replace("br_if %5, b2(), b3()", "br_if %5, b3(), b2()"));
        assert!(check(&m, &m.funcs[0]).is_err());
        // 組の長さが確保の大きさ以下と言えないと数える。
        let m = module(ar, &body.replace("make(%2, %0)", "make(%2, %4)"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(1));
    }

    #[test]
    fn fixed_frame_array_needs_const_in_range_or_a_branch_fact() {
        // 局所の固定長配列: frame.bytes 16 を u64 2 個の列にして、定数の位置 0・8 は通る。16 (範囲外)・4 (ずれ) は通らない。変数の添字は i < 2 の辺が要る。
        let ar = "area#1 fixed u64 2\narea#2 one u64\n";
        let body = "  b0():
    %0: ptr#1 = frame.bytes 16
    %1: usize = const.usize 8
    %2: ptr#2 = ptr.add %0, %1
    %3: u64 = const.u64 7
    %4: unit = mem.store.u64 %2 +0, %3
    %5: unit = const.unit ()
    ret %5
";
        let m = module(ar, body);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        assert!(verify_module(&m).is_empty());
        for bad in ["16", "4"] {
            let m = module(ar, &body.replace("const.usize 8", &format!("const.usize {}", bad)));
            assert!(check(&m, &m.funcs[0]).is_err(), "{}", bad);
        }
        // 枠が小さすぎる。
        let m = module(ar, &body.replace("frame.bytes 16", "frame.bytes 15"));
        assert!(check(&m, &m.funcs[0]).is_err());
        let var = "  b0(%0: usize):
    %6: ptr#1 = frame.bytes 16
    %7: bool = icmp.lt.usize %0, %8
    br_if %7, b1(), b2()
  b1():
    %9: usize = const.usize 8
    %10: usize = mul.usize.wrap %0, %9
    %11: ptr#2 = ptr.add %6, %10
    %12: u64 = const.u64 7
    %13: unit = mem.store.u64 %11 +0, %12
    br b2()
  b2():
    %14: unit = const.unit ()
    ret %14
";
        let var = var.replace("%7: bool", "%8: usize = const.usize 2\n    %7: bool");
        let m = module(ar, &var);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0), "{:?}", check(&m, &m.funcs[0]));
        // 添字の辺が偽の側 (i >= 2) では通らない。
        let m = module(ar, &var.replace("br_if %7, b1(), b2()", "br_if %7, b2(), b1()"));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    // 列挙型 {Null | Bool(bool@8) | Num(i64@8)}。area#1 = 列挙型 1 つ、area#2 = bool 1 つ、area#3 = i64 1 つ。
    const ENUM: &str = "agg#0 enum t.J size=16 align=8 {Null() Bool(bool@8) Num(i64@8)}\narea#1 one agg#0\narea#2 one bool\narea#3 one i64\n";

    /// tag (load %0) == k の辺 (b1) で、位置 8 の欄の番地を `ty` の区域 (area#`area`) にする。`mid` は b1 の先頭に挟む命令。
    fn tag_body(k: u32, area: u32, ty: &str, mid: &str) -> String {
        format!(
            "  b0(%0: ref<agg#0>, %20: ptr#3):
    %1: agg#0 = load %0
    %2: i32 = tag %1
    %3: i32 = const.i32 {k}
    %4: bool = icmp.eq.i32 %2, %3
    br_if %4, b1(), b2()
  b1():
{mid}    %5: ptr#1 = bitcast.ptr#1.ref<agg#0> %0
    %6: usize = const.usize 8
    %7: ptr#{area} = ptr.add %5, %6
    %8: ref<{ty}> = bitcast.ref<{ty}>.ptr#{area} %7
    %9: unit = const.unit ()
    ret %9
  b2():
    %10: unit = const.unit ()
    ret %10
"
        )
    }

    fn enum_run(body: &str) -> Result<usize, String> {
        let m = module(ENUM, body);
        check(&m, &m.funcs[0])
    }

    #[test]
    fn enum_payload_needs_the_tag_of_that_variant() {
        // 正しい形: 変種 1 (Bool) の tag を確かめた辺の中で、位置 8 の bool の欄。
        assert_eq!(enum_run(&tag_body(1, 2, "bool", "")), Ok(0));
        assert_eq!(enum_run(&tag_body(2, 3, "i64", "")), Ok(0));
        // 別の変種の tag で確かめた形: 変種 2 の tag では位置 8 は i64 なので bool の区域は通らない (逆も)。
        assert!(enum_run(&tag_body(2, 2, "bool", "")).is_err());
        assert!(enum_run(&tag_body(1, 3, "i64", "")).is_err());
        // 欄のない変種 (Null) の tag では型を付けない。
        assert!(enum_run(&tag_body(0, 2, "bool", "")).is_err());
        // 変種の数を超える定数では事実にならない。
        assert!(enum_run(&tag_body(3, 2, "bool", "")).is_err());
        // tag を確かめない形 (無条件に b1 へ入る): 型を付けない。
        let no_tag = tag_body(1, 2, "bool", "").replace("br_if %4, b1(), b2()", "br b1()");
        assert!(enum_run(&no_tag).is_err());
        // 辺が偽の側 (tag != k の側) では事実にならない。
        let neg = tag_body(1, 2, "bool", "").replace("br_if %4, b1(), b2()", "br_if %4, b2(), b1()");
        assert!(enum_run(&neg).is_err());
        // tag を読んだ値と別の番地の欄は通らない。
        let other = tag_body(1, 2, "bool", "").replace("b0(%0: ref<agg#0>,", "b0(%0: ref<agg#0>, %30: ref<agg#0>,").replace("bitcast.ptr#1.ref<agg#0> %0", "bitcast.ptr#1.ref<agg#0> %30");
        assert!(enum_run(&other).is_err());
    }

    #[test]
    fn enum_payload_rejects_a_write_between_tag_and_address() {
        // tag を読んでから番地を作るまでの間の書き込み (store・呼び出し) は、変種が変わりうるので通さない。
        let st = "    %11: i64 = const.i64 0\n    %12: unit = mem.store.i64 %20 +0, %11\n";
        assert!(enum_run(&tag_body(1, 2, "bool", st)).is_err());
        // 書き込みでない命令は挟んでよい。
        let pure = "    %11: i64 = const.i64 0\n    %12: i64 = add.i64.wrap %11, %11\n";
        assert_eq!(enum_run(&tag_body(1, 2, "bool", pure)), Ok(0));
    }

    #[test]
    fn enum_payload_tag_through_block_param() {
        // json.write の形: tag の比べを `and` に入れ、偽の入り口が定数 false のブロック引数で受ける。
        let body = "  b0(%0: ref<agg#0>, %21: bool):
    br_if %21, b1(), b2()
  b1():
    %1: agg#0 = load %0
    %2: i32 = tag %1
    %3: i32 = const.i32 1
    %4: bool = icmp.eq.i32 %2, %3
    br b3(%4)
  b2():
    %15: bool = const.bool false
    br b3(%15)
  b3(%16: bool):
    br_if %16, b4(), b5()
  b4():
    %5: ptr#1 = bitcast.ptr#1.ref<agg#0> %0
    %6: usize = const.usize 8
    %7: ptr#2 = ptr.add %5, %6
    %8: ref<bool> = bitcast.ref<bool>.ptr#2 %7
    %9: unit = const.unit ()
    ret %9
  b5():
    %10: unit = const.unit ()
    ret %10
";
        assert_eq!(enum_run(body), Ok(0));
        // 偽の入り口が定数 false でない (別の値) と、その入り口からは tag が言えないので通さない。
        // 途中のブロック (b3) の書き込みは通さない。
        let wr = body.replace("  b3(%16: bool):\n", "  b3(%16: bool):\n    %17: i64 = const.i64 0\n    %18: unit = mem.store.i64 %20 +0, %17\n").replace("b0(%0: ref<agg#0>, %21: bool)", "b0(%0: ref<agg#0>, %21: bool, %20: ptr#3)");
        assert!(enum_run(&wr).is_err());
        let ok = body.replace("b0(%0: ref<agg#0>, %21: bool)", "b0(%0: ref<agg#0>, %21: bool, %20: ptr#3)");
        assert_eq!(enum_run(&ok), Ok(0));
        let unknown = body.replace("br b3(%15)", "br b3(%21)");
        assert!(enum_run(&unknown).is_err());
    }

    #[test]
    fn enum_payload_loop_rereads_the_tag_each_round() {
        // 輪の中で毎回 tag を読み直すなら、番地を使った後の書き込みは次の周の読みで見えるので、通る。
        let body = "  b0(%0: ref<agg#0>, %20: ptr#3):
    br b1()
  b1():
    %1: agg#0 = load %0
    %2: i32 = tag %1
    %3: i32 = const.i32 1
    %4: bool = icmp.eq.i32 %2, %3
    br_if %4, b2(), b3()
  b2():
    %5: ptr#1 = bitcast.ptr#1.ref<agg#0> %0
    %6: usize = const.usize 8
    %7: ptr#2 = ptr.add %5, %6
    %8: ref<bool> = bitcast.ref<bool>.ptr#2 %7
    %11: i64 = const.i64 0
    %12: unit = mem.store.i64 %20 +0, %11
    br b1()
  b3():
    %10: unit = const.unit ()
    ret %10
";
        assert_eq!(enum_run(body), Ok(0));
        // tag を輪の外で 1 回だけ読むなら、輪の中の書き込みが次の周の番地の前に入るので通らない。
        let once = "  b0(%0: ref<agg#0>, %20: ptr#3):
    %1: agg#0 = load %0
    %2: i32 = tag %1
    %3: i32 = const.i32 1
    %4: bool = icmp.eq.i32 %2, %3
    br_if %4, b1(), b2()
  b1():
    %5: ptr#1 = bitcast.ptr#1.ref<agg#0> %0
    %6: usize = const.usize 8
    %7: ptr#2 = ptr.add %5, %6
    %8: ref<bool> = bitcast.ref<bool>.ptr#2 %7
    %11: i64 = const.i64 0
    %12: unit = mem.store.i64 %20 +0, %11
    br b1()
  b2():
    %10: unit = const.unit ()
    ret %10
";
        assert!(enum_run(once).is_err());
    }

    #[test]
    fn slice_pair_through_block_params_needs_evidence_on_every_edge() {
        // 組の ptr と長さをブロック引数で持ち回しても、全入り口が同じ fat の欄の読み (複写) なら証拠になる。1 つでも別の長さが入るなら数える。
        let body = |second: &str| format!("  b0(%0: agg#0, %9: bool, %7: usize):\n    %1: ptr#1 = field %0, +0\n    %2: usize = field %0, +8\n    br_if %9, b1(%1, %2), b1(%1, {second})\n  b1(%3: ptr#1, %4: usize):\n    %5: agg#0 = make(%3, %4)\n    %6: unit = const.unit ()\n    ret %6\n");
        let m = module(FAT, &body("%2"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        let m = module(FAT, &body("%7"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(1));
    }

    #[test]
    fn last_element_index_len_minus_one_needs_nonempty_fact() {
        // `s[len - 1]` (末尾の要素): 0 < len が支配する辺で言えるときだけ、len - 1 < len が言える。戻る引き算 (len = 0) は通さない。
        let body = "  b0(%0: agg#0):
    %1: ptr#1 = field %0, +0
    %2: usize = field %0, +8
    %3: usize = const.usize 0
    %4: bool = icmp.lt.usize %3, %2
    br_if %4, b1(), b2()
  b1():
    %5: usize = const.usize 1
    %6: usize = sub.usize.wrap %2, %5
    %7: ptr#2 = ptr.add %1, %6
    %8: u8 = mem.load.u8 %7 +0
    %9: unit = const.unit ()
    ret %9
  b2():
    %10: unit = const.unit ()
    ret %10
";
        let m = module(FAT, body);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0));
        // 偽の辺 (len が 0) では通らない。
        let m = module(FAT, &body.replace("br_if %4, b1(), b2()", "br_if %4, b2(), b1()"));
        assert!(check(&m, &m.funcs[0]).is_err());
        // 2 を引くのに 0 < len だけでは足りない (len = 1 で戻る)。
        let m = module(FAT, &body.replace("const.usize 1\n    %6", "const.usize 2\n    %6"));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    #[test]
    fn option_payload_address_needs_the_some_tag() {
        // `&Option<S>` の先のペイロード (位置 0) の番地: Some の tag を同じ番地から読んで確かめた辺の中だけ、`One(S)` の区域にできる。
        let ar = "agg#0 struct t.S size=8 align=8 {x:u64@0}\narea#1 one agg#0\narea#2 one u64\n";
        let body = "  b0(%0: ref<Option<agg#0>>, %20: ptr#2):
    %1: Option<agg#0> = load %0
    %2: bool = tag %1
    br_if %2, b1(), b2()
  b1():
    %3: ptr#1 = bitcast.ptr#1.ref<Option<agg#0>> %0
    %4: unit = const.unit ()
    ret %4
  b2():
    %5: unit = const.unit ()
    ret %5
";
        let m = module(ar, body);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0), "{:?}", check(&m, &m.funcs[0]));
        // None の辺 (tag が偽の側) と、tag を確かめない形は通さない。
        let m = module(ar, &body.replace("br_if %2, b1(), b2()", "br_if %2, b2(), b1()"));
        assert!(check(&m, &m.funcs[0]).is_err());
        let m = module(ar, &body.replace("br_if %2, b1(), b2()", "br b1()"));
        assert!(check(&m, &m.funcs[0]).is_err());
        // 間に書き込みがあれば通さない。
        let m = module(ar, &body.replace("  b1():\n", "  b1():\n    %8: u64 = const.u64 0\n    %9: unit = mem.store.u64 %20 +0, %8\n"));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    const UNIT_RET: &str = "    %99: unit = const.unit ()\n    ret %99\n";

    #[test]
    fn fat_elements_in_a_fixed_frame_round_trip_and_are_range_checked() {
        // `&[[u64; 2]; 2]` の引数: 要素は内側の列の `fat` (16 バイト) の固定長の列。添字 < 2 の分岐の内だけ、要素 1 つの番地を `ref<fat>` に読み替えて読める。
        let ar = "agg#0 struct fat<u64> size=16 align=8 {ptr:ptr#1@0 len:usize@8}\narea#1 elems u64 8\narea#2 fixed agg#0 2\narea#3 one agg#0\n";
        let ok = format!(
            "  b0(%0: ptr#2, %1: usize):\n    %2: usize = const.usize 2\n    %3: bool = icmp.lt.usize %1, %2\n    br_if %3, b1(), b2()\n  b1():\n    %5: usize = const.usize 16\n    %6: usize = mul.usize.wrap %1, %5\n    %7: ptr#3 = ptr.add %0, %6\n    %8: mutref<agg#0> = bitcast.mutref<agg#0>.ptr#3 %7\n    %9: agg#0 = load %8\n{}  b2():\n{}",
            UNIT_RET, UNIT_RET
        );
        let m = module(ar, &ok);
        assert_eq!(check(&m, &m.funcs[0]), Ok(0), "{:?}", check(&m, &m.funcs[0]));
        assert_eq!(parse_module(&print_module(&m)).unwrap(), m);
        assert!(check_areas(&m).is_empty());
        // 添字の分岐が無いと範囲の外に出うるので通さない。
        let m = module(ar, &ok.replace("br_if %3, b1(), b2()", "br b1()"));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    #[test]
    fn ptr_add_into_a_plain_field_only() {
        // 構造体 { arr: [u64; 3], k: u64 } の `Rec`: 配列の中の要素の番地 (+8) は 1 つの u64 の区域にできる。範囲型の欄の中は通さない。
        let ar = "agg#0 array t.A size=24 align=8 {u64x3}\nagg#1 struct t.R size=8 align=8 range=0:9 {v:u64@0}\narea#1 rec 32 0:agg#0,24:u64\narea#2 one u64\narea#3 rec 8 0:agg#1\n";
        let w = |p: &str, off: u32| format!("  b0(%0: {}):\n    %1: usize = const.usize {}\n    %2: ptr#2 = ptr.add %0, %1\n    %3: u64 = const.u64 5\n    %4: unit = mem.store.u64 %2 +0, %3\n{}", p, off, UNIT_RET);
        let m = module(ar, &w("ptr#1", 8));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0), "{:?}", check(&m, &m.funcs[0]));
        // 配列の外 (位置 4 は要素の途中、位置 32 は Rec の外) は通さない。
        for bad in [4, 32] {
            let m = module(ar, &w("ptr#1", bad));
            assert!(check(&m, &m.funcs[0]).is_err(), "{}", bad);
        }
        let m = module(ar, &w("ptr#3", 0));
        assert!(check(&m, &m.funcs[0]).is_err());
    }

    #[test]
    fn capacity_bounded_address_is_write_only() {
        // 見出し {ptr#2, len, cap} の cap の内の要素の番地は、書き込みにだけ使える (容量の内は未初期化)。
        let body = |tail: &str| {
            format!(
                "  b0(%0: ptr#1, %1: usize, %9: u8):\n    %2: ptr#2 = mem.load.ptr#2 %0 +0\n    %4: usize = mem.load.usize %0 +16\n    %5: bool = icmp.lt.usize %1, %4\n    br_if %5, b1(), b2()\n  b1():\n    %6: ptr#3 = ptr.add %2, %1\n{}{}  b2():\n{}",
                tail, UNIT_RET, UNIT_RET
            )
        };
        assert_eq!(run(&body("    %7: unit = mem.store.u8 %6 +0, %9\n")), Ok(0));
        assert!(run(&body("    %7: u8 = mem.load.u8 %6 +0\n")).is_err());
    }

    #[test]
    fn wide_integer_is_read_by_its_low_part_only() {
        let ar = "area#1 one u128\n";
        let w = |op: &str| format!("  b0(%0: ptr#1, %1: u128, %2: u8):\n    %3: unit = mem.store.u128 %0 +0, %1\n{}{}", op, UNIT_RET);
        let m = module(ar, &w("    %4: u8 = mem.load.u8 %0 +0\n"));
        assert_eq!(check(&m, &m.funcs[0]), Ok(0), "{:?}", check(&m, &m.funcs[0]));
        // 狭い幅の書き込みと、位置のずれた読みは通さない。
        let m = module(ar, &w("    %4: unit = mem.store.u8 %0 +0, %2\n"));
        assert!(check(&m, &m.funcs[0]).is_err());
        let m = module(ar, &w("    %4: u8 = mem.load.u8 %0 +8\n"));
        assert!(check(&m, &m.funcs[0]).is_err());
    }
}
