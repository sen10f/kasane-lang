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
//! - bitcast: 参照 `ref<T>` ⇔ `ptr#k` は区域 k が `One(T)` のとき。`ptr` ⇔ 参照と、`ptr` → `ptr#k` (区域を作る) は型なしの Ptr の命令。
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

/// 利用者の関数に型なしの Ptr の命令を許さない。下ろしが利用者の関数の番地を全部型つきで出すようになるまでは false (数だけ報告する)。
pub const DENY_UNTYPED_IN_USER: bool = false;

/// 型なしの Ptr の命令を置いてよい関数か (公理・下ろしの補助・標準ライブラリの単相インスタンス)。利用者の全権の印の関数は KIR にまだ印が無い。
pub fn raw_allowed(f: &Func) -> bool {
    f.origin != Origin::User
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
        Area::Rec { fields, .. } => fields
            .iter()
            .find(|(o, ft)| *o == off && erase(*ft) == erase(t))
            .map(|(_, ft)| *ft)
            .ok_or_else(|| format!("{}: 区域 {} に +{} の {} の欄がない", what, k, off, t.name())),
        Area::One(ot) if off == 0 && erase(*ot) == erase(t) => Ok(*ot),
        Area::One(_) => Err(format!("{}: 区域 {} (1 つの値) の位置 0 の {} 以外は読み書きできない", what, k, t.name())),
        Area::Elems { .. } => Err(format!("{}: 要素の列 (区域 {}) は直には読み書きできない (PtrAdd で 1 つに絞る)", what, k)),
    }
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
    let mut tys = HashMap::new();
    let mut defs = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (v, t) in &b.params {
            tys.insert(*v, *t);
        }
        for (k, i) in b.insts.iter().enumerate() {
            tys.insert(i.dst, i.ty);
            defs.insert(i.dst, (bi, k + 1, i));
        }
    }
    let c = Ctx { m, tys, defs, dom: Dom::new(f.blocks.len(), &|b| succs(f, b)), f };
    let mut raw = 0usize;
    let mut errs: Vec<(VId, String)> = vec![];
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
                            elem_ptradd(&c, at, a, r, *p, *off)?;
                            0
                        }
                        _ => 0,
                    },
                    Op::Bitcast { src, a } => match (*src, i.ty) {
                        (Ty::Ref(_, pt), Ty::Ptr(k)) if k != 0 => one_of(&c, k, pt.ty(), "bitcast")?,
                        (Ty::Ptr(k), Ty::Ref(_, pt)) if k != 0 => one_of(&c, k, pt.ty(), "bitcast")?,
                        (Ty::Ptr(0), Ty::Ref(..)) => 1,
                        (Ty::Ptr(0), Ty::Ptr(k)) if k != 0 => {
                            // 区域を作る向き。型なしの番地を型つきにするのは、型なしの Ptr の命令の置ける関数だけ。
                            // ただし大きさの分かる領域 (static.bytes・frame.bytes) の先頭を要素の列にするのは、その領域から外へ出られない使い方 (下の `Make`) しかできないので数えない。
                            tyv(*a)?;
                            if matches!(c.area(k)?, Area::Elems { .. }) && region_bytes(&c, *a).is_some() {
                                0
                            } else {
                                1
                            }
                        }
                        // 区域を忘れる向き (型の流れと同じ。型なしの Ptr の命令にはならない)。
                        (Ty::Ptr(_), Ty::Ptr(0)) => 0,
                        (Ty::Ptr(j), Ty::Ptr(k)) if j != k => return Err("型つきの ptr どうしの bitcast は使えない (忘れる向きは型の流れ、作る向きは型なしの ptr から)".into()),
                        _ => 0,
                    },
                    Op::Make { variant: None, fields } => slice_pair(&c, i.ty, fields)?,
                    // 組の欄 (ptr・長さ・cap) の 1 つだけを取り替えると、組が食い違う。証拠の形が無いので数える。
                    Op::SetField { off, .. } if slice_shape(&c, i.ty).is_some_and(|fs| fs.iter().any(|f| f.off == *off)) => 1,
                    // 局所の領域を型つきの番地にする (Vec・String の見出しなど): 区域の配置がフレームの大きさに収まること。
                    Op::FrameBytes { size } => match i.ty {
                        Ty::Ptr(k) if k != 0 => {
                            let need = match c.area(k)? {
                                Area::Rec { size: rs, .. } => *rs,
                                Area::One(t) => size_of(&c.m.aggs, *t),
                                Area::Elems { .. } => return Err("frame.bytes は要素の列にできない (長さが分からない)".into()),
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
                Ok(n) => raw += n,
                Err(e) => errs.push((i.dst, format!("{}: %{}: {}", f.key, i.dst, e))),
            }
        }
    }
    (raw, errs)
}

/// 値 `v` が、大きさの分かる領域 (static.bytes・frame.bytes。直接かその先頭を要素の列へ読み替えたもの) の先頭なら、その領域のバイト数。
fn region_bytes(c: &Ctx, v: VId) -> Option<u64> {
    let direct = |v: VId| match &c.defs.get(&v)?.2.op {
        Op::StaticBytes(b) => Some(b.len() as u64),
        Op::FrameBytes { size } => Some(*size as u64),
        // null (要素が 0 個の空の列)。
        Op::Const(0) => Some(0),
        _ => None,
    };
    match &c.defs.get(&v)?.2.op {
        Op::Bitcast { a, .. } => direct(*a),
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
fn slice_pair(c: &Ctx, t: Ty, fields: &[VId]) -> Result<usize, String> {
    let Some(fs) = slice_shape(c, t) else { return Ok(0) };
    let Ty::Ptr(k) = fs[0].ty else { return Ok(0) };
    let Area::Elems { elem, .. } = *c.area(k)? else { return Ok(0) };
    if fields.len() != fs.len() {
        return Ok(0);
    }
    let p = fields[0];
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
    Ok(1)
}

fn one_of(c: &Ctx, k: u32, t: Ty, what: &str) -> Result<usize, String> {
    match c.area(k)? {
        Area::One(ot) if *ot == t => Ok(0),
        _ => Err(format!("{}: 区域 {} が 1 つの {} ではない", what, k, t.name())),
    }
}

/// 要素の番地: `p` (区域 a = `Elems`) に `off` を足した結果が区域 r (= `One(elem)`) になる証拠 (`index.check` の支配と、長さの出どころ)。
fn elem_ptradd(c: &Ctx, at: (usize, usize), a: u32, r: u32, p: VId, off: VId) -> Result<(), String> {
    let Area::Elems { elem, len_off } = *c.area(a)? else {
        return Err(format!("区域 {} は要素の列ではない (ptr.add の結果を型つきにできるのは要素の列の番地だけ)", a));
    };
    if !matches!(c.area(r)?, Area::One(t) if *t == elem) {
        return Err(format!("区域 {} が 1 つの {} ではない (ptr.add の結果の区域)", r, elem.name()));
    }
    // 番地の出どころ: 入れ物 h の位置 po の欄。
    let (h, po, is_mem) = match c.defs.get(&p).map(|d| &d.2.op) {
        Some(Op::MemLoad { p: h, off: po }) => (*h, *po, true),
        Some(Op::Field { a: h, off: po }) => (*h, *po, false),
        _ => return Err("要素の列の番地は見出しの記憶 (mem.load) か fat の欄 (field) から読んだ値のはず".into()),
    };
    // 位置: i * size (size 1 なら i)。
    let size = size_of(&c.m.aggs, elem) as i128;
    let iv = match c.defs.get(&off).map(|d| &d.2.op) {
        Some(Op::Arith { op: Aop::Mul, a, b, .. }) if c.const_of(*b) == Some(size) => *a,
        Some(Op::Arith { op: Aop::Mul, a, b, .. }) if c.const_of(*a) == Some(size) => *b,
        _ if size == 1 => off,
        _ => return Err(format!("位置は i * {} の形のはず", size)),
    };
    // 支配する index.check iv, len で、len が同じ入れ物の長さの欄から読んだ値のもの。
    let len_at = po.checked_add(len_off).ok_or("len_off が大きすぎる")?;
    let is_len = |v: VId| match c.defs.get(&v).map(|d| (&d.2.op, d.2.ty)) {
        Some((Op::MemLoad { p: h2, off: o }, Ty::Usize)) => is_mem && *h2 == h && *o == len_at,
        Some((Op::Field { a: h2, off: o }, Ty::Usize)) => !is_mem && *h2 == h && *o == len_at,
        _ => false,
    };
    for (bi, b) in c.f.blocks.iter().enumerate() {
        for (k, j) in b.insts.iter().enumerate() {
            if let Op::IndexCheck { i: ci, len } = j.op {
                if ci == iv && is_len(len) && c.before((bi, k + 1), at) {
                    return Ok(());
                }
            }
        }
    }
    // もう 1 つの証拠: 添字 < 長さの分岐の、その辺だけから入るブロック (`while i < len` の本体など) が使う所を支配する。
    let mut edges: HashMap<usize, usize> = HashMap::new();
    for bi in (0..c.f.blocks.len()).filter(|bi| c.dom.reachable(*bi)) {
        for t in succs(c.f, bi) {
            *edges.entry(t).or_default() += 1;
        }
    }
    for (bi, b) in c.f.blocks.iter().enumerate().filter(|(bi, _)| c.dom.reachable(*bi)) {
        let Term::BrIf(cv, t, e) = &b.term else { continue };
        let Some(Op::Cmp { cc, ty: Ty::Usize, a, b: bb }) = c.defs.get(cv).map(|d| &d.2.op) else { continue };
        // (辺の先, 添字, 長さ): 真の辺で i < len か len > i、偽の辺で i >= len の否定か len <= i の否定。
        let facts = [(t.0, *cc, *a, *bb, true), (e.0, *cc, *a, *bb, false)];
        for (to, cc, l, r, on_true) in facts {
            let lt = match (cc, on_true) {
                (Cc::Lt, true) | (Cc::Ge, false) => Some((l, r)),
                (Cc::Gt, true) | (Cc::Le, false) => Some((r, l)),
                _ => None,
            };
            if let Some((i2, len)) = lt {
                if i2 == iv && is_len(len) && to != 0 && edges.get(&to) == Some(&1) && c.dom.dominates(to, at.0) {
                    return Ok(());
                }
            }
        }
    }
    Err("要素の番地に、同じ入れ物の長さと添字を照らす支配する index.check (か添字 < 長さの分岐) がない".into())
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
}
