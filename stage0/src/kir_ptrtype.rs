//! 下ろしの後・検査の前の Ptr の型づけ (段 5。信頼しない。結果は検査器 `ptrcheck` / `verify` がもう一度見る)。
//!
//! 下ろしは番地を `ptr` (型なし) で出す。型つきの集成体 (`fat` の ptr の欄は `ptr#k`) が入ったので、ここで次をする:
//! 1. `field` の結果を欄の型に合わせ、要素の列の番地の `ptr.add` の結果を `ptr#(1 つの要素)` にする (推測)。
//! 2. 検算器 (`ptrcheck::scan`) が通さない推測を取り下げ、通らない読み書きの番地は区域を忘れる (`bitcast ptr#k → ptr`)。
//! 3. 型つきの値が型なしの欄・引数に流れるのは型の流れで通る。型つきでない引数は忘れてから渡す。型なしの値が型つきの欄・引数・戻り値に入る所には
//!    `bitcast ptr → ptr#k` (区域を作る向き。型なしの Ptr の命令として数える) を置く。
//!
//! 数えられる型なしの命令が、下ろしがまだ型を付けていない所の目録になる (`ptrcheck::untyped_ops`)。

use std::collections::HashMap;

use crate::kir::*;
use crate::kir_opt::operands_mut;
use crate::kverify::ptrcheck;

struct Tys<'a>(&'a HashMap<VId, Ty>);
impl Tys<'_> {
    fn at(&self, v: VId) -> Ty {
        self.0.get(&v).copied().unwrap_or(Ty::Unit)
    }
}

fn typed(t: Ty) -> bool {
    matches!(t, Ty::Ptr(k) if k != 0)
}

/// 集成体 `d` の位置 `off` の ptr の欄の型 (候補が 1 つに決まるときだけ)。
fn ptr_field_ty(d: &AggDef, off: u32) -> Option<Ty> {
    let mut found: Option<Ty> = None;
    let mut hit = |fs: &[Field]| {
        for f in fs.iter().filter(|f| f.off == off && f.ty.is_ptr()) {
            if found.is_some_and(|x| x != f.ty) {
                return false;
            }
            found = Some(f.ty);
        }
        true
    };
    let ok = match &d.kind {
        AggKind::Struct(fs) | AggKind::Tuple(fs) => hit(fs),
        AggKind::Array(..) => true,
        AggKind::Enum(vs) => vs.iter().all(|v| hit(&v.fields)),
    };
    if ok { found } else { None }
}

/// 区域の表は下ろし全体 (`AggTab`) が持つ。ここで足した行は、あとで作る別のモジュールにも要る。
pub fn legalize(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>) {
    // 要素の列の区域ごとに、その要素 1 つの区域 (`ptr.add` の結果の型) を用意する。
    let elems: Vec<Ty> = tab.borrow().areas.iter().filter_map(|a| if let Area::Elems { elem, .. } = a { Some(*elem) } else { None }).collect();
    for e in elems {
        tab.borrow_mut().area(Area::One(e));
    }
    m.areas = tab.borrow().areas.clone();
    let one_of = |m: &Module, e: Ty| m.areas.iter().position(|a| *a == Area::One(e)).map(|i| i as u32 + 1);
    forget_address_taken_params(m);
    let sigs: HashMap<String, Vec<Ty>> = m.funcs.iter().map(|f| (f.key.clone(), f.blocks.first().map(|b| b.params.iter().map(|p| p.1).collect()).unwrap_or_default())).collect();
    for fi in 0..m.funcs.len() {
        let mut f = m.funcs[fi].clone();
        retype(m, &mut f, &one_of);
        // 局所の見出し (`frame.bytes` に要素の列の型つき ptr を書く) を見出しの区域の番地にして、読みの型を引き直す。
        if type_frames(m, tab, &mut f) {
            retype(m, &mut f, &one_of);
        }
        type_ref_casts(m, tab, &mut f);
        type_enum_payloads(m, tab, &mut f);
        rec_views(m, tab, &mut f);
        // 参照から作った番地の型 (`type_ref_casts`) と見方の型を、借用の複製・読みの結果へ行き渡らせる。
        retype(m, &mut f, &one_of);
        // 型が行き渡ってから `One(agg)` になった番地の読み書きにも見方を足す。
        if rec_views(m, tab, &mut f) {
            retype(m, &mut f, &one_of);
        }
        fix_stores(m, tab, &mut f);
        repair(m, &mut f);
        coerce(m, &mut f, &sigs);
        repair(m, &mut f);
        // 型つきにした確保 (`coerce` が組の ptr の欄へ置く `bitcast ptr → ptr#k`) の、途中の書き込み先の型を引き直す。
        if type_allocs(m, &mut f) {
            retype(m, &mut f, &one_of);
            coerce(m, &mut f, &sigs);
            repair(m, &mut f);
        }
        m.funcs[fi] = f;
    }
    // 目録 (KSN_UNTYPED_STATS=1): 型なしの Ptr の命令が残る関数と数。=2 は利用者の関数の本体、=3 は命令の種類ごとの数。
    if let Ok(mode) = std::env::var("KSN_UNTYPED_STATS") {
        for f in &m.funcs {
            let (n, errs, raws) = ptrcheck::scan_ex(m, f);
            if n > 0 && errs.is_empty() {
                eprintln!("UNTYPED {} {} {}", if f.full_power { "UserFull".to_string() } else { format!("{:?}", f.origin) }, f.key, n);
                if mode == "3" {
                    let ops: HashMap<VId, &Inst> = f.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| (i.dst, i)).collect();
                    let all_tys = types_of(f);
                    let origin = |v: &VId| -> String {
                        match ops.get(v) {
                            Some(d) => match &d.op {
                                Op::Field { .. } => "field".into(),
                                Op::MemLoad { .. } => "mem.load".into(),
                                Op::PtrAdd { .. } => "ptr.add".into(),
                                Op::Call { callee, .. } => format!("call:{}", callee),
                                Op::FrameBytes { .. } => "frame".into(),
                                Op::Borrow { .. } => "borrow".into(),
                                o => format!("{:?}", o).split(|c: char| !c.is_alphanumeric()).next().unwrap_or("?").to_string(),
                            },
                            None => format!("param:{}", all_tys.get(v).map_or("?".to_string(), |t| t.name())),
                        }
                    };
                    for v in raws {
                        let i = ops[&v];
                        let k = match &i.op {
                            Op::MemLoad { p, .. } => format!("mem.load<-{}", origin(p)),
                            Op::MemStore { p, .. } => format!("mem.store<-{}", origin(p)),
                            Op::PtrAdd { p, .. } => format!("ptr.add<-{}", origin(p)),
                            Op::Bitcast { a, .. } => format!("bitcast {}->{} <-{}", all_tys.get(a).map_or("?".to_string(), |t| t.name()), i.ty.name(), origin(a)),
                            Op::Make { fields, .. } => format!("make<-{}", fields.first().map_or("?".into(), |v| origin(v))),
                            Op::SetField { .. } => "setfield".into(),
                            o => format!("{:?}", o).split(|c: char| !c.is_alphanumeric()).next().unwrap_or("?").to_string(),
                        };
                        eprintln!("UOP {} {} {}", if f.full_power { "UserFull".to_string() } else { format!("{:?}", f.origin) }, f.key, k);
                        if std::env::var("KSN_UNTYPED_IDS").is_ok() {
                            eprintln!("UID {} %{}", f.key, v);
                        }
                    }
                }
                if f.origin == Origin::User && !f.full_power && mode == "2" {
                    eprintln!("{}", print_func(f));
                }
            }
        }
    }
}

/// 番地を取る関数 (`fnaddr` / `fnptr` の呼び先。間接呼び出しは区域を照らせない) の型つきの ptr の引数は、入口で区域を作る (型なしの Ptr の命令。その関数で数える)。
fn forget_address_taken_params(m: &mut Module) {
    let taken: std::collections::HashSet<String> = m.funcs.iter().flat_map(|f| f.blocks.iter().flat_map(|b| b.insts.iter())).filter_map(|i| if let Op::FnAddr { callee } | Op::FnPtr { callee } = &i.op { Some(callee.clone()) } else { None }).collect();
    for f in m.funcs.iter_mut().filter(|f| taken.contains(&f.key)) {
        let mut next = fresh(f);
        let mut pre = vec![];
        for p in f.blocks[0].params.iter_mut().filter(|p| typed(p.1)) {
            pre.push(Inst { dst: p.0, ty: p.1, op: Op::Bitcast { src: Ty::Ptr(0), a: next } });
            *p = (next, Ty::Ptr(0));
            next += 1;
        }
        f.blocks[0].insts.splice(0..0, pre);
    }
}

/// 構造体への参照 (`ref<S>`) から作る番地 (`bitcast ref<S> → ptr`。フィールドの見出しの番地など) は、S と同じ配置の `Rec` の区域の番地にする
/// (欄がスカラー・番地・usize だけの構造体。ptr の欄は S の欄の型のまま)。
fn type_ref_casts(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>, f: &mut Func) {
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        let (Op::Bitcast { src: Ty::Ref(_, pt), .. }, Ty::Ptr(0)) = (&i.op, i.ty) else { continue };
        let Ty::Agg(ai) = pt.ty() else { continue };
        // スカラーの配列 `[T; n]` への参照は、T が n 個続く固定長の列の番地 (検算器は同じ要素・個数の配列への参照との bitcast を範囲の内と言う)。
        if let AggKind::Array(et, n) = m.aggs[ai as usize].kind {
            if n > 0 && ptrcheck::plain(&m.aggs, et) && !matches!(et, Ty::Agg(_)) {
                tab.borrow_mut().area(Area::One(et));
                i.ty = Ty::Ptr(tab.borrow_mut().area(Area::Fixed { elem: et, n }));
                m.areas = tab.borrow().areas.clone();
            }
            continue;
        }
        if let Some(rec) = agg_rec(m, ai) {
            i.ty = Ty::Ptr(tab.borrow_mut().area(rec));
            m.areas = tab.borrow().areas.clone();
        }
    }
}

/// 列挙型への参照 (`ref<E>`) から作る番地で使い道が定数の位置の `ptr.add` だけのものは、`E` 1 つの区域の番地にする。そのうえで検算器 (`ptrcheck::payload_types`) が
/// 「tag を確かめた辺の中」と言える `ptr.add` の結果を、その変種のペイロードの欄の型の区域にする (言えない所は型なしのまま。通らなければ `repair` が取り下げる)。
fn type_enum_payloads(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>, f: &mut Func) {
    let mut uses: HashMap<VId, (usize, usize)> = HashMap::new();
    let consts: std::collections::HashSet<VId> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| matches!(i.op, Op::Const(_))).map(|i| i.dst).collect();
    for b in &f.blocks {
        for i in &b.insts {
            for v in operands(&i.op) {
                uses.entry(v).or_default().0 += 1;
            }
            if let Op::PtrAdd { p, off } = &i.op {
                if consts.contains(off) {
                    uses.entry(*p).or_default().1 += 1;
                }
            }
        }
        let term: Vec<VId> = match &b.term {
            Term::Br(t) => t.1.clone(),
            Term::BrIf(c, t, e) => [vec![*c], t.1.clone(), e.1.clone()].concat(),
            Term::Ret(v) => vec![*v],
            Term::Unreachable => vec![],
        };
        for v in term {
            uses.entry(v).or_default().0 += 1;
        }
    }
    let mut any = false;
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        let (Op::Bitcast { src: Ty::Ref(_, pt), .. }, Ty::Ptr(0)) = (&i.op, i.ty) else { continue };
        let Ty::Agg(ai) = pt.ty() else { continue };
        if matches!(m.aggs[ai as usize].kind, AggKind::Enum(_)) && uses.get(&i.dst).is_some_and(|(all, adds)| all == adds && *all > 0) {
            i.ty = Ty::Ptr(tab.borrow_mut().area(Area::One(Ty::Agg(ai))));
            any = true;
        }
    }
    if any {
        m.areas = tab.borrow().areas.clone();
    }
    // 基点の型が列挙型の区域の ptr.add (参照から作った番地のほか、`field` で読んだ型つきの番地を含む) が 1 つもなければ、検算器へ聞くまでもない。
    let tys = types_of(f);
    let enum_area = |t: Option<&Ty>| matches!(t, Some(Ty::Ptr(k)) if matches!(m.areas.get((*k as usize).wrapping_sub(1)), Some(Area::One(Ty::Agg(e))) if matches!(m.aggs[*e as usize].kind, AggKind::Enum(_))));
    if !f.blocks.iter().flat_map(|b| b.insts.iter()).any(|i| matches!(&i.op, Op::PtrAdd { p, .. } if enum_area(tys.get(p)))) {
        return;
    }
    let hints = ptrcheck::payload_types(m, f);
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        if let Some((_, t)) = hints.iter().find(|(d, _)| *d == i.dst) {
            if !matches!(t, Ty::Unit | Ty::Ref(..) | Ty::Res(..)) {
                i.ty = Ty::Ptr(tab.borrow_mut().area(Area::One(*t)));
            }
        }
    }
    m.areas = tab.borrow().areas.clone();
}

/// 確保したばかりのバイト列 (`heap.alloc n`) を後で 1 バイト要素の列の型つきの番地にしている (`bitcast ptr → ptr#k`) とき、
/// 確保の直後にその型つきの番地を置き、途中の `ptr.add` の基点をそれにする (コピーのループの書き込み先)。
fn type_allocs(m: &Module, f: &mut Func) -> bool {
    let mut want: HashMap<VId, Ty> = HashMap::new();
    for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
        if let (Op::Bitcast { src: Ty::Ptr(0), a }, Ty::Ptr(k)) = (&i.op, i.ty) {
            if k != 0 && matches!(m.areas.get(k as usize - 1), Some(Area::Elems { elem: Ty::U8 | Ty::I8, .. })) {
                want.entry(*a).or_insert(i.ty);
            }
        }
    }
    if want.is_empty() {
        return false;
    }
    let mut next = fresh(f);
    let mut alias: HashMap<VId, VId> = HashMap::new();
    for b in f.blocks.iter_mut() {
        let old = std::mem::take(&mut b.insts);
        for i in old {
            let (dst, is_alloc) = (i.dst, matches!(i.op, Op::HeapAlloc(_) | Op::HeapAllocL(_)));
            b.insts.push(i);
            if let (true, Some(t)) = (is_alloc, want.get(&dst)) {
                b.insts.push(Inst { dst: next, ty: *t, op: Op::Bitcast { src: Ty::Ptr(0), a: dst } });
                alias.insert(dst, next);
                next += 1;
            }
        }
    }
    let mut any = false;
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        if let Op::PtrAdd { p, .. } = &mut i.op {
            if let Some(a) = alias.get(p) {
                *p = *a;
                any = true;
            }
        }
    }
    any
}

/// 構造体 `ai` の配置そのものの `Rec` (欄がスカラー・番地・usize だけのもの)。
fn agg_rec(m: &Module, ai: u32) -> Option<Area> {
    let Some(AggDef { size, kind: AggKind::Struct(fs), .. }) = m.aggs.get(ai as usize) else { return None };
    let ok = fs.iter().all(|f| f.ty.is_ptr() || f.ty.is_int() || f.ty.is_float() || f.ty == Ty::Bool || matches!(f.ty, Ty::Agg(_)) && ptrcheck::plain(&m.aggs, f.ty)) && !fs.is_empty();
    ok.then(|| Area::Rec { size: *size, fields: fs.iter().map(|f| (f.off, f.ty)).collect() })
}

/// 集成体 1 つの区域 (`One(agg)`) の番地の読み書きは、同じ配置の `Rec` の番地へ移して (検算器が通す bitcast) 欄ごとに読み書きする。
fn rec_views(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>, f: &mut Func) -> bool {
    let tys = types_of(f);
    let mut next = fresh(f);
    let mut any = false;
    // 型つきの番地を型なしへ忘れさせるだけの bitcast (下ろしが置く `ptr → ptr`) の元。読み書きの番地がこの形なら、元の型つきの番地から見る (忘れる向きは範囲の内。型は強くなるだけ)。
    let forget: HashMap<VId, VId> = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| match (&i.op, i.ty) {
            (Op::Bitcast { a, .. }, Ty::Ptr(0)) if matches!(tys.get(a), Some(Ty::Ptr(k)) if *k != 0) => Some((i.dst, *a)),
            _ => None,
        })
        .collect();
    for b in f.blocks.iter_mut() {
        let old = std::mem::take(&mut b.insts);
        // 同じブロックの同じ番地は同じ見方を使い回す (読んだ ptr と長さの組が同じ入れ物からと分かるように)。
        let mut views: HashMap<VId, VId> = HashMap::new();
        for mut i in old {
            if let Op::MemLoad { p, .. } | Op::MemStore { p, .. } = &mut i.op {
                let base = forget.get(p).copied().unwrap_or(*p);
                if let Some(Ty::Ptr(k)) = tys.get(&base).copied() {
                    if let Some(Area::One(Ty::Agg(ai))) = m.areas.get((k as usize).wrapping_sub(1)) {
                        if let Some(rec) = agg_rec(m, *ai) {
                            if let Some(v) = views.get(&base) {
                                *p = *v;
                            } else {
                                let ra = tab.borrow_mut().area(rec);
                                m.areas = tab.borrow().areas.clone();
                                b.insts.push(Inst { dst: next, ty: Ty::Ptr(ra), op: Op::Bitcast { src: Ty::Ptr(k), a: base } });
                                views.insert(base, next);
                                *p = next;
                                next += 1;
                            }
                            any = true;
                        }
                    }
                }
            }
            b.insts.push(i);
        }
    }
    any
}

/// 要素の列の型つき ptr を +0 に書く大きさ 24 以上の `frame.bytes` (Vec・String の見出しの局所) の型を、見出しの区域 `Rec {ptr#k, len, cap}` の番地にする。
fn type_frames(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>, f: &mut Func) -> bool {
    let tys = types_of(f);
    let frames: Vec<VId> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| i.ty == Ty::Ptr(0) && matches!(i.op, Op::FrameBytes { size } if size >= 24)).map(|i| i.dst).collect();
    let mut hdr: HashMap<VId, u32> = HashMap::new();
    for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
        if let Op::MemStore { p, off: 0, v, .. } = &i.op {
            if let (true, Some(Ty::Ptr(k))) = (frames.contains(p), tys.get(v)) {
                if matches!(m.areas.get((*k as usize).wrapping_sub(1)), Some(Area::Elems { len_off: 8, .. })) {
                    hdr.entry(*p).or_insert(*k);
                }
            }
        }
    }
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        if let Some(k) = hdr.get(&i.dst) {
            let rec = Area::Rec { size: 24, fields: vec![(0, Ty::Ptr(*k)), (8, Ty::Usize), (16, Ty::Usize)] };
            i.ty = Ty::Ptr(tab.borrow_mut().area(rec));
            m.areas = tab.borrow().areas.clone();
        }
    }
    // 補助 (origin = rt) の本体は公理の表の hash に入っているので、型づけで書き換えない (利用者・標準ライブラリの関数だけ)。
    let fixed = f.origin != Origin::Rt && type_fixed_frames(m, tab, f);
    // 1 つのスカラーを置く局所 (フラグなど): 記憶への読み書きがすべて +0 の同じ型 t なら、型 t 1 つの区域 (`One(t)`) の番地にする。
    let mut one = false;
    let scalar = |t: Ty| t.is_int() || t.is_float() || t == Ty::Bool;
    let sizes: HashMap<VId, u32> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| if let (Ty::Ptr(0), Op::FrameBytes { size }) = (i.ty, &i.op) { Some((i.dst, *size)) } else if let (Ty::Ptr(0), Op::GlobalBytes { size, .. }, true) = (i.ty, &i.op, f.origin != Origin::Rt) { Some((i.dst, *size)) } else { None }).collect();
    let mut seen: HashMap<VId, Vec<(u32, Ty, bool)>> = HashMap::new();
    for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
        let (p, off, t, load) = match &i.op {
            Op::MemLoad { p, off } => (*p, *off, i.ty, true),
            Op::MemStore { ty, p, off, .. } => (*p, *off, *ty, false),
            _ => continue,
        };
        if sizes.contains_key(&p) && !hdr.contains_key(&p) {
            seen.entry(p).or_default().push((off, t, load));
        }
    }
    // 1 つの型だけを +0 で読み書きするか、128 ビットの整数 1 つに、より狭い整数の読み (下位の幅。`try_from_u128` の縮め。リトルエンディアン) が加わるだけなら `One`。
    let wide = |t: Ty| matches!(t, Ty::I128 | Ty::U128);
    let mut acc: HashMap<VId, Option<Ty>> = HashMap::new();
    for (p, xs) in &seen {
        let first = xs[0].1;
        let w = xs.iter().map(|x| x.1).find(|t| wide(*t));
        let one_type = xs.iter().all(|x| x.0 == 0 && x.1 == first) && scalar(first);
        let narrowed = w.is_some_and(|w| xs.iter().all(|x| x.0 == 0 && (x.1 == w || (x.2 && x.1.is_int() && !wide(x.1)))));
        acc.insert(*p, if one_type { Some(first) } else if narrowed { w } else { None });
    }
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        if let Some(Some(t)) = acc.get(&i.dst) {
            if size_of(&m.aggs, *t) <= sizes[&i.dst] {
                i.ty = Ty::Ptr(tab.borrow_mut().area(Area::One(*t)));
                m.areas = tab.borrow().areas.clone();
                one = true;
            }
        }
    }
    // 複数の欄を持つ局所 (タプル・構造体・複数の変数をまとめた枠): 読み書きがすべて定数の位置・スカラーか型なしの ptr で、欄が重ならず枠に収まるなら、見たままの欄の `Rec`。
    let mut recs = false;
    let mut shape: HashMap<VId, Option<Vec<(u32, Ty)>>> = HashMap::new();
    // 集成体の欄の中のスカラーの読み (欄ごとの順序によらず後で畳む): (番地, 位置, 型)。
    let mut inner: Vec<(VId, u32, Ty, bool)> = vec![];
    for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
        let (p, off, t, store) = match &i.op {
            Op::MemLoad { p, off } => (*p, *off, if let Ty::Ptr(_) = i.ty { Ty::Ptr(0) } else { i.ty }, false),
            Op::MemStore { ty, p, off, .. } => (*p, *off, if let Ty::Ptr(_) = ty { Ty::Ptr(0) } else { *ty }, true),
            _ => continue,
        };
        if sizes.contains_key(&p) && !hdr.contains_key(&p) && !matches!(acc.get(&p), Some(Some(_))) {
            let e = shape.entry(p).or_insert_with(|| Some(vec![]));
            if let Some(fs) = e {
                if scalar(t) || t == Ty::Ptr(0) {
                    inner.push((p, off, t, store));
                }
                if !(scalar(t) || t == Ty::Ptr(0) || matches!(t, Ty::Agg(_))) {
                    *e = None;
                } else if let Some((_, ot)) = fs.iter().find(|(o, _)| *o == off).copied() {
                    if ot != t {
                        // 同じ位置に集成体と欄が重なる形は集成体の欄に畳む (下で、集成体の中への書きは取り下げる)。
                        if matches!(ot, Ty::Agg(_)) || matches!(t, Ty::Agg(_)) {
                            fs.retain(|(o, _)| *o != off);
                            fs.push((off, if matches!(t, Ty::Agg(_)) { t } else { ot }));
                        } else {
                            *e = None;
                        }
                    }
                } else {
                    fs.push((off, t));
                }
            }
        }
    }
    // 集成体の欄の中のスカラーの読みは、その集成体の欄に畳む (書きの形は上の重なりで取り下げる)。
    for (p, off, t, store) in inner {
        let Some(e) = shape.get_mut(&p) else { continue };
        let Some(fs) = e else { continue };
        let covered = fs.iter().any(|(o, ft)| matches!(ft, Ty::Agg(_)) && off.checked_sub(*o).is_some_and(|rel| ptrcheck::inner_field(&m.aggs, *ft, rel, t).is_some()));
        if covered && store {
            *e = None;
        } else if covered {
            fs.retain(|(o, ft)| !(*o == off && *ft == t));
        }
    }
    for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
        if let Some(Some(fs)) = shape.get_mut(&i.dst) {
            fs.sort_by_key(|f| f.0);
            let size = sizes[&i.dst];
            let mut end = 0u32;
            let fits = fs.iter().all(|(o, t)| {
                let ok = *o >= end && o.saturating_add(size_of(&m.aggs, *t)) <= size;
                end = o.saturating_add(size_of(&m.aggs, *t));
                ok
            });
            if fits && !fs.is_empty() {
                // 欄の番地 (`ptr.add` の定数の位置) の結果の区域 (`One(欄の型)`) も用意する。
                for (_, t) in fs.iter().filter(|(_, t)| *t != Ty::Ptr(0)) {
                    tab.borrow_mut().area(Area::One(*t));
                }
                i.ty = Ty::Ptr(tab.borrow_mut().area(Area::Rec { size, fields: fs.clone() }));
                m.areas = tab.borrow().areas.clone();
                recs = true;
            }
        }
    }
    !hdr.is_empty() || one || recs || fixed
}

/// 局所の固定長配列 (`frame.bytes` の枠に同じ型 T の要素を並べたもの) を `Fixed { T, n }` の番地にする。
/// 枠を直に読み書きせず、使い道が (1) 定数の位置 (T の大きさの倍数) への `ptr.add` とその結果の T への参照・T の読み書き、
/// (2) 先頭の T への参照、(3) T の要素の列への読み替え (`fat` の組を作る) だけのものに限る。範囲は検算器が定数の位置 < n で見る。
fn type_fixed_frames(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>, f: &mut Func) -> bool {
    let consts: HashMap<VId, i128> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| if let Op::Const(c) = i.op { Some((i.dst, c)) } else { None }).collect();
    let frames: HashMap<VId, u32> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| if let (Ty::Ptr(0), Op::FrameBytes { size }) = (i.ty, &i.op) { Some((i.dst, *size)) } else { None }).collect();
    if frames.is_empty() {
        return false;
    }
    // 値 → その値を使う命令。終端 (分岐・戻り) で使われる値は枠・番地として流れる使い方なので認めない。
    let mut users: HashMap<VId, Vec<&Inst>> = HashMap::new();
    for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
        for v in operands(&i.op) {
            users.entry(v).or_default().push(i);
        }
    }
    let mut term_used: std::collections::HashSet<VId> = std::collections::HashSet::new();
    for b in &f.blocks {
        match &b.term {
            Term::Br(t) => term_used.extend(t.1.iter().copied()),
            Term::BrIf(c, t, e) => {
                term_used.insert(*c);
                term_used.extend(t.1.iter().chain(e.1.iter()).copied());
            }
            Term::Ret(v) => {
                term_used.insert(*v);
            }
            Term::Unreachable => {}
        }
    }
    // 配列 `[T; m]` (集成体) への参照は、要素 T の固定長の列として見る (検算器は `Fixed { T, n }` ⇔ `[T; m]` (m <= n) への参照の bitcast を範囲の内と言う)。
    let arr_elems: HashMap<u32, (Ty, u32)> = m.aggs.iter().enumerate().filter_map(|(i, d)| if let AggKind::Array(et, k) = d.kind { Some((i as u32, (et, k))) } else { None }).collect();
    let ref_elem = |t: Ty| -> Option<Ty> {
        match t {
            Ty::Ref(_, pt) => Some(match pt.ty() {
                Ty::Agg(ai) if arr_elems.contains_key(&ai) => arr_elems[&ai].0,
                t => t,
            }),
            _ => None,
        }
    };
    let mut found: Vec<(VId, Ty, u32)> = vec![];
    'frame: for (&fv, &size) in &frames {
        if term_used.contains(&fv) {
            continue;
        }
        let mut elem: Option<Ty> = None;
        let mut offs: Vec<(Option<i128>, VId)> = vec![];
        let mut direct: Vec<i128> = vec![];
        let mut need = 0u32;
        let mut take = |t: Ty| -> bool {
            if elem.is_some_and(|e| e != t) {
                return false;
            }
            elem = Some(t);
            true
        };
        for u in users.get(&fv).into_iter().flatten() {
            match (&u.op, u.ty) {
                (Op::Bitcast { a, .. }, t) if *a == fv && ref_elem(t).is_some() => {
                    if !take(ref_elem(t).unwrap()) {
                        continue 'frame;
                    }
                    if let Ty::Ref(_, Pointee::Agg(ai)) = t {
                        need = need.max(arr_elems.get(&ai).map_or(0, |x| x.1));
                    }
                }
                (Op::Bitcast { a, .. }, Ty::Ptr(k)) if *a == fv && k != 0 => match m.areas.get(k as usize - 1) {
                    Some(Area::Elems { elem: e, .. }) if take(*e) => {}
                    _ => continue 'frame,
                },
                // `fat` の組を作る (`coerce` が型つきの ptr の欄へ `bitcast ptr → ptr#k` を置く): ptr の欄が T の要素の列。
                (Op::Make { fields, .. }, _) if fields.first() == Some(&fv) && fields.iter().filter(|v| **v == fv).count() == 1 => match slot_tys(m, u).and_then(|sl| sl.first().copied()) {
                    Some(Ty::Ptr(k)) if k != 0 => match m.areas.get(k as usize - 1) {
                        Some(Area::Elems { elem: e, .. }) if take(*e) => {}
                        _ => continue 'frame,
                    },
                    _ => continue 'frame,
                },
                // 位置が定数でなければ、範囲 (添字 < n) は検算器が支配する分岐の事実で見る (言えなければ型づけを取り下げる)。
                // 枠そのものへの定数の位置の読み書き (先頭の要素など)。
                (Op::MemLoad { p, off }, t) if *p == fv => {
                    if !take(t) {
                        continue 'frame;
                    }
                    direct.push(*off as i128);
                }
                (Op::MemStore { ty, p, off, v }, _) if *p == fv && *v != fv => {
                    if !take(*ty) {
                        continue 'frame;
                    }
                    direct.push(*off as i128);
                }
                (Op::PtrAdd { p, off }, Ty::Ptr(0)) if *p == fv => match consts.get(off) {
                    Some(c) if *c < 0 => continue 'frame,
                    Some(c) => offs.push((Some(*c), u.dst)),
                    None => offs.push((None, u.dst)),
                },
                _ => continue 'frame,
            }
        }
        for (_, r) in &offs {
            if term_used.contains(r) {
                continue 'frame;
            }
            for u in users.get(r).into_iter().flatten() {
                let ok = match (&u.op, u.ty) {
                    (Op::Bitcast { a, .. }, t) if *a == *r && ref_elem(t).is_some() => take(ref_elem(t).unwrap()),
                    (Op::MemLoad { p, off: 0 }, t) if *p == *r => take(t),
                    (Op::MemStore { ty, p, off: 0, v }, _) if *p == *r && *v != *r => take(*ty),
                    _ => false,
                };
                if !ok {
                    continue 'frame;
                }
            }
        }
        let Some(e) = elem else { continue };
        // 1 つの値だけを置く局所 (`One`・`Rec` の型づけの対象) は配列として扱わない: 位置の違う読み書きか `ptr.add` が 1 つでもあるときだけ。
        if offs.is_empty() && direct.iter().all(|o| *o == 0) && !users.get(&fv).into_iter().flatten().any(|u| matches!(u.op, Op::Make { .. } | Op::Bitcast { .. })) {
            continue;
        }
        let sz = size_of(&m.aggs, e);
        if sz == 0 || !(e.is_int() || e.is_float() || e == Ty::Bool || matches!(e, Ty::Agg(_) | Ty::Opt(_))) {
            continue;
        }
        let n = size / sz;
        if n == 0 || n < need || direct.iter().any(|o| *o < 0 || *o % sz as i128 != 0 || *o / (sz as i128) >= n as i128) || offs.iter().any(|(o, _)| o.is_some_and(|o| o % sz as i128 != 0 || o / (sz as i128) >= n as i128)) {
            continue;
        }
        found.push((fv, e, n));
    }
    if found.is_empty() {
        return false;
    }
    for (fv, e, n) in found {
        let k = tab.borrow_mut().area(Area::Fixed { elem: e, n });
        tab.borrow_mut().area(Area::One(e));
        m.areas = tab.borrow().areas.clone();
        for i in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
            if i.dst == fv {
                i.ty = Ty::Ptr(k);
            }
        }
    }
    true
}

fn types_of(f: &Func) -> HashMap<VId, Ty> {
    let mut t = HashMap::new();
    for b in &f.blocks {
        for (v, ty) in &b.params {
            t.insert(*v, *ty);
        }
        for i in &b.insts {
            t.insert(i.dst, i.ty);
        }
    }
    t
}

fn retype(m: &Module, f: &mut Func, one_of: &dyn Fn(&Module, Ty) -> Option<u32>) {
    let mut tys = types_of(f);
    // 要素の列のまま使う `ptr.add` (結果が要素の列の型の枠に入る make の ptr の欄か、オフセット 0 の ptr.add の基点) の、使い先の型。
    let zero: std::collections::HashSet<VId> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| matches!(i.op, Op::Const(0))).map(|i| i.dst).collect();
    let consts: HashMap<VId, i128> = f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| if let Op::Const(c) = i.op { Some((i.dst, c)) } else { None }).collect();
    let mut keeps: HashMap<VId, Ty> = HashMap::new();
    // 読み書きの番地・参照への bitcast に使う番地 (オフセット 0 の `ptr.add` でも要素の列のままにせず、要素 1 つの番地にする)。
    let elem_use: std::collections::HashSet<VId> = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| match &i.op {
            Op::MemLoad { p, .. } | Op::MemStore { p, .. } => Some(*p),
            Op::Bitcast { a, .. } if matches!(i.ty, Ty::Ref(..)) => Some(*a),
            _ => None,
        })
        .collect();
    for i in f.blocks.iter().flat_map(|b| b.insts.iter()) {
        if let (Op::Make { fields, .. }, Some(sl)) = (&i.op, slot_tys(m, i)) {
            if let (Some(v), Some(s)) = (fields.first(), sl.first()) {
                if typed(*s) {
                    keeps.insert(*v, *s);
                }
            }
        }
    }
    let users: HashMap<VId, usize> = {
        let mut u: HashMap<VId, usize> = HashMap::new();
        for b in &f.blocks {
            for i in &b.insts {
                for v in operands(&i.op) {
                    *u.entry(v).or_default() += 1;
                }
            }
        }
        u
    };
    // 値の定義の順は支配の順とは限らないので、変わらなくなるまで回す。
    for _ in 0..8 {
        let mut changed = false;
        // ブロック引数 (入口以外): どの入り口の値も同じ型つきの番地なら、その型にする (ループで持ち回す見出しの番地など)。
        // 引数どうしが輪で回る (ループで持ち回す) ので、型なしの引数は「未定」から始めて、入り口の型の合流 (一致か食い違い) を変わらなくなるまで回す。
        let mut incoming: HashMap<(usize, usize), Vec<VId>> = HashMap::new();
        for b in &f.blocks {
            let targets: Vec<&Target> = match &b.term {
                Term::Br(t) => vec![t],
                Term::BrIf(_, t, e) => vec![t, e],
                _ => vec![],
            };
            for t in targets {
                for (k, v) in t.1.iter().enumerate() {
                    incoming.entry((t.0, k)).or_default().push(*v);
                }
            }
        }
        // None = 未定 (まだ入り口の型が分からない)、Some(None) = 食い違い、Some(Some(t)) = 型 t。
        let mut lat: HashMap<VId, Option<Option<Ty>>> = HashMap::new();
        for b in f.blocks.iter().skip(1) {
            for p in b.params.iter().filter(|p| p.1 == Ty::Ptr(0)) {
                lat.insert(p.0, None);
            }
        }
        for _ in 0..64 {
            let mut moved = false;
            for (bi, b) in f.blocks.iter().enumerate().skip(1) {
                for (k, p) in b.params.iter().enumerate().filter(|(_, p)| p.1 == Ty::Ptr(0)) {
                    let mut cur: Option<Option<Ty>> = None;
                    for v in incoming.get(&(bi, k)).into_iter().flatten() {
                        let x = match lat.get(v) {
                            Some(l) => *l,
                            None => Some(tys.get(v).copied()),
                        };
                        cur = match (cur, x) {
                            (c, None) => c,
                            (None, x) => x,
                            (Some(a), Some(b)) => Some(if a == b { a } else { None }),
                        };
                    }
                    if lat[&p.0] != cur {
                        lat.insert(p.0, cur);
                        moved = true;
                    }
                }
            }
            if !moved {
                break;
            }
        }
        for b in f.blocks.iter_mut().skip(1) {
            for p in b.params.iter_mut() {
                if let (Ty::Ptr(0), Some(Some(Some(t)))) = (p.1, lat.get(&p.0)) {
                    if typed(*t) {
                        p.1 = *t;
                        tys.insert(p.0, *t);
                        changed = true;
                    }
                }
            }
        }
        for b in f.blocks.iter_mut() {
            for i in b.insts.iter_mut() {
                let new = match &i.op {
                    Op::Field { a, off } if i.ty.is_ptr() => match tys.get(a) {
                        Some(Ty::Agg(ai)) => ptr_field_ty(&m.aggs[*ai as usize], *off).filter(|t| *t != i.ty),
                        _ => None,
                    },
                    // 見出し (区域が `Rec`) の記憶から読んだ番地は、欄の型 (要素の列の ptr) になる。
                    Op::MemLoad { p, off } if i.ty == Ty::Ptr(0) => match tys.get(p) {
                        Some(Ty::Ptr(k)) if *k != 0 => match m.areas.get(*k as usize - 1) {
                            Some(Area::Rec { fields, .. }) => fields.iter().find(|(o, t)| o == off && matches!(t, Ty::Ptr(_))).map(|(_, t)| *t).filter(|t| *t != Ty::Ptr(0)),
                            _ => None,
                        },
                        _ => None,
                    },
                    // 借用の複製は元の型を持ち越す (コピーの伝播が借用を元の値に置き換えても型が変わらない)。
                    Op::Borrow { a, .. } if i.ty == Ty::Ptr(0) => tys.get(a).copied().filter(|t| matches!(t, Ty::Ptr(k) if *k != 0)),
                    Op::PtrAdd { p, off } if i.ty == Ty::Ptr(0) => match tys.get(p) {
                        Some(Ty::Ptr(k)) if *k != 0 => match m.areas.get(*k as usize - 1) {
                            // オフセット 0 か、`make` の ptr の欄に 1 回だけ入る切り出しは、要素の列のまま。
                            Some(Area::Elems { .. }) if (zero.contains(off) && !elem_use.contains(&i.dst)) || (users.get(&i.dst) == Some(&1) && keeps.get(&i.dst) == Some(&Ty::Ptr(*k))) => Some(Ty::Ptr(*k)),
                            Some(Area::Elems { elem, .. } | Area::Fixed { elem, .. }) => one_of(m, *elem).map(Ty::Ptr),
                            // 固定の配置の欄の番地 (定数の位置)。
                            Some(Area::Rec { fields, .. }) => consts.get(off).and_then(|o| fields.iter().find(|(fo, ft)| *fo as i128 == *o && *ft != Ty::Ptr(0))).and_then(|(_, ft)| match ft {
                                // 欄が配列なら、先頭の番地は同じ要素・個数の固定長の列。
                                Ty::Agg(ai) if matches!(m.aggs[*ai as usize].kind, AggKind::Array(..)) => {
                                    let AggKind::Array(e, n) = m.aggs[*ai as usize].kind else { return None };
                                    m.areas.iter().position(|a| *a == Area::Fixed { elem: e, n }).map(|i| i as u32 + 1)
                                }
                                _ => one_of(m, *ft),
                            }).map(Ty::Ptr),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(t) = new {
                    i.ty = t;
                    tys.insert(i.dst, t);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

fn fresh(f: &Func) -> VId {
    f.blocks.iter().flat_map(|b| b.params.iter().map(|p| p.0).chain(b.insts.iter().map(|i| i.dst))).max().map_or(0, |m| m + 1)
}

/// 型つきの欄 (見出しの `ptr#k`) へ型なしの ptr を書く store は、値を欄の型にして書く (型なしの Ptr の命令として数える)。番地を忘れて書くより、
/// 欄の型が残る (その後の読みが型つきのまま)。
fn fix_stores(m: &mut Module, tab: &std::cell::RefCell<crate::kir_lower::agg::AggTab>, f: &mut Func) {
    let _ = tab;
    let tys = types_of(f);
    let mut next = fresh(f);
    for b in f.blocks.iter_mut() {
        let old = std::mem::take(&mut b.insts);
        for mut i in old {
            if let Op::MemStore { ty: Ty::Ptr(_), p, off, v } = &mut i.op {
                if let Some(Ty::Ptr(k)) = tys.get(p) {
                    let want = match m.areas.get((*k as usize).wrapping_sub(1)) {
                        Some(Area::Rec { fields, .. }) => fields.iter().find(|(o, t)| o == off && matches!(t, Ty::Ptr(_))).map(|(_, t)| *t),
                        _ => None,
                    };
                    if let (Some(w), Some(h)) = (want, tys.get(v).copied()) {
                        *v = flow(m, &mut b.insts, &mut next, *v, h, w);
                    }
                }
            }
            b.insts.push(i);
        }
    }
}

/// 検算器が通さない推測を直す。`ptr.add` の結果の型は取り下げ、読み書きの番地は区域を忘れる。
fn repair(m: &Module, f: &mut Func) {
    for _ in 0..64 {
        let (_, errs) = ptrcheck::scan(m, f);
        if errs.is_empty() {
            return;
        }
        let bad: Vec<VId> = errs.iter().map(|e| e.0).collect();
        if std::env::var("KSN_REPAIR_DBG").is_ok() {
            for e in &errs {
                eprintln!("REPAIR {} %{} {}", f.key, e.0, e.1);
            }
        }
        // 先に `ptr.add` の推測を取り下げる (読み書きの番地の型が変わるので、もう一度見る)。
        let mut reverted = false;
        for b in f.blocks.iter_mut() {
            for i in b.insts.iter_mut() {
                // `Option` の参照から型つきのペイロードの番地を作る bitcast も取り下げる (型なしの番地にして、組へは区域を作って入れる)。
                if bad.contains(&i.dst) && (matches!(i.op, Op::PtrAdd { .. }) || matches!(i.op, Op::Bitcast { src: Ty::Ref(_, Pointee::Opt(_)), .. })) && typed(i.ty) {
                    i.ty = Ty::Ptr(0);
                    reverted = true;
                }
            }
        }
        if reverted {
            continue;
        }
        let mut next = fresh(f);
        let tys0 = types_of(f);
        let tys = Tys(&tys0);
        let mut any = false;
        for b in f.blocks.iter_mut() {
            let old = std::mem::take(&mut b.insts);
            for mut i in old {
                if bad.contains(&i.dst) {
                    let mut forgot = false;
                    for v in operands_mut(&mut i.op).into_iter().take(1) {
                        if typed(tys.at(*v)) {
                            let src = tys.at(*v);
                            b.insts.push(Inst { dst: next, ty: Ty::Ptr(0), op: Op::Bitcast { src, a: *v } });
                            *v = next;
                            next += 1;
                            any = true;
                            forgot = true;
                        }
                    }
                    if let (true, Op::Bitcast { src, .. }) = (forgot, &mut i.op) {
                        *src = Ty::Ptr(0);
                    }
                }
                b.insts.push(i);
            }
        }
        if !any {
            return;
        }
    }
}

fn slot_tys(m: &Module, i: &Inst) -> Option<Vec<Ty>> {
    match (&i.op, i.ty) {
        (Op::Make { variant, fields }, Ty::Agg(ai)) => {
            let d = &m.aggs[ai as usize];
            let fs: Vec<Ty> = match (&d.kind, variant) {
                (AggKind::Struct(fs) | AggKind::Tuple(fs), None) => fs.iter().map(|f| f.ty).collect(),
                (AggKind::Enum(vs), Some(k)) => vs.get(*k as usize)?.fields.iter().map(|f| f.ty).collect(),
                _ => return None,
            };
            (fs.len() == fields.len()).then_some(fs)
        }
        _ => None,
    }
}

/// 値 `v` (型 `have`) を型 `want` の枠へ入れる形にする。型つきの値は区域が違えば忘れ、型なしの値が型つきの枠に入るなら区域を作る。
fn flow(m: &Module, out: &mut Vec<Inst>, next: &mut VId, v: VId, have: Ty, want: Ty) -> VId {
    if !(have.is_ptr() && want.is_ptr()) || have.flows_to(want) {
        return v;
    }
    // 集成体 1 つの区域 ⇔ 同じ配置の見出しの区域は、区域を忘れずに直に読み替える (検算器が欄ごとの型の一致を見る)。
    if let (Ty::Ptr(j), Ty::Ptr(k)) = (have, want) {
        if j != 0 && k != 0 && ptrcheck::one_rec_pair(m, j, k) {
            out.push(Inst { dst: *next, ty: want, op: Op::Bitcast { src: have, a: v } });
            *next += 1;
            return *next - 1;
        }
    }
    // 要素の列 → 同じ要素の固定長の列 (`&[T; N]` の引数): 区域を忘れずに直に読み替える (検算器が長さ ≥ N の事実を見る)。
    if let (Ty::Ptr(j), Ty::Ptr(k)) = (have, want) {
        if j != 0 && k != 0 && ptrcheck::elems_fixed_pair(m, j, k) {
            out.push(Inst { dst: *next, ty: want, op: Op::Bitcast { src: have, a: v } });
            *next += 1;
            return *next - 1;
        }
    }
    let mut v = v;
    if typed(have) {
        out.push(Inst { dst: *next, ty: Ty::Ptr(0), op: Op::Bitcast { src: have, a: v } });
        v = *next;
        *next += 1;
    }
    if typed(want) {
        out.push(Inst { dst: *next, ty: want, op: Op::Bitcast { src: Ty::Ptr(0), a: v } });
        v = *next;
        *next += 1;
    }
    v
}

fn forget(out: &mut Vec<Inst>, next: &mut VId, v: VId, have: Ty) -> VId {
    if !typed(have) {
        return v;
    }
    out.push(Inst { dst: *next, ty: Ty::Ptr(0), op: Op::Bitcast { src: have, a: v } });
    *next += 1;
    *next - 1
}

fn coerce(m: &Module, f: &mut Func, sigs: &HashMap<String, Vec<Ty>>) {
    let tys0 = types_of(f);
    let tys = Tys(&tys0);
    let mut next = fresh(f);
    let param_tys: Vec<Vec<Ty>> = f.blocks.iter().map(|b| b.params.iter().map(|p| p.1).collect()).collect();
    let ret = f.ret;
    for b in f.blocks.iter_mut() {
        let old = std::mem::take(&mut b.insts);
        for mut i in old {
            let slots = slot_tys(m, &i);
            match &mut i.op {
                Op::Make { fields, .. } => {
                    if let Some(sl) = slots {
                        for (v, s) in fields.iter_mut().zip(sl) {
                            // 固定長の列の番地 → 同じ要素の列 (`fat` の ptr の欄): 区域を忘れずに直に読み替える (検算器が領域の先頭かを見る)。
                            if let (Ty::Ptr(j), Ty::Ptr(k)) = (tys.at(*v), s) {
                                if let (Some(Area::Fixed { elem: e1, .. }), Some(Area::Elems { elem: e2, .. })) = (m.areas.get((j as usize).wrapping_sub(1)), m.areas.get((k as usize).wrapping_sub(1))) {
                                    if e1 == e2 {
                                        b.insts.push(Inst { dst: next, ty: s, op: Op::Bitcast { src: Ty::Ptr(j), a: *v } });
                                        *v = next;
                                        next += 1;
                                        continue;
                                    }
                                }
                            }
                            *v = flow(m, &mut b.insts, &mut next, *v, tys.at(*v), s);
                        }
                    }
                }
                Op::SetField { a, off, v } => {
                    if let Ty::Agg(ai) = tys.at(*a) {
                        if let Some(s) = ptr_field_ty(&m.aggs[ai as usize], *off) {
                            *v = flow(m, &mut b.insts, &mut next, *v, tys.at(*v), s);
                        }
                    }
                }
                Op::Call { callee, args } => match sigs.get(callee) {
                    Some(ps) if ps.len() == args.len() => {
                        for (v, s) in args.iter_mut().zip(ps) {
                            *v = flow(m, &mut b.insts, &mut next, *v, tys.at(*v), *s);
                        }
                    }
                    _ => {
                        for v in args.iter_mut() {
                            *v = forget(&mut b.insts, &mut next, *v, tys.at(*v));
                        }
                    }
                },
                // 型つきの値を型なしの欄・番地へ流すだけの命令と、番地の読み書き・加算 (`repair` が済ませた) は、型つきのまま受ける。
                Op::Some(_) | Op::Ok(_) | Op::Err(_) | Op::Field { .. } | Op::PtrAdd { .. } | Op::MemLoad { .. } | Op::MemStore { .. } => {}
                // 所有・借用の注釈は値をそのまま (型つきでも) 指す。忘れると、注釈が追う局所の値の名前が変わる。
                Op::Own { .. } | Op::ScopeEnd(_) | Op::Carry { .. } | Op::Borrow { .. } => {}
                // ptr を取るだけの命令 (解放・再確保・utf8 の検査・ptr の比較) は区域を問わない。忘れる bitcast を挟むと、下ろしの後の借用の検査が値の流れを追えなくなる。
                Op::HeapFree(_) | Op::HeapRealloc { .. } | Op::HeapReallocL { .. } | Op::Utf8Valid { .. } => {}
                Op::Cmp { ty: Ty::Ptr(0), .. } => {}
                // 型の合っている bitcast (この関数が前に置いた、区域を忘れる・作るものを含む) はそのまま。
                Op::Bitcast { src, a } if tys.at(*a) == *src => {}
                // 型つきの番地から参照への bitcast は、被演算子の今の型を src にする (区域の合う参照かは検算器が見て、通らなければ `repair` が忘れる)。
                Op::Bitcast { src: src @ Ty::Ptr(_), a } if matches!(i.ty, Ty::Ref(..)) && typed(tys.at(*a)) => *src = tys.at(*a),
                // ptr どうしの bitcast は、被演算子の今の型を src にする (中断の変換で退避した値の型が変わっても合う)。
                Op::Bitcast { src, a } if matches!(src, Ty::Ptr(_)) && matches!(i.ty, Ty::Ptr(_)) && matches!(tys.at(*a), Ty::Ptr(_)) => *src = tys.at(*a),
                op => {
                    for v in operands_mut(op) {
                        *v = forget(&mut b.insts, &mut next, *v, tys.at(*v));
                    }
                }
            }
            b.insts.push(i);
        }
        // 終端: 戻り値と分岐先のブロック引数は型の流れで受ける。
        match &mut b.term {
            Term::Ret(v) => *v = flow(m, &mut b.insts, &mut next, *v, tys.at(*v), ret),
            Term::Br(t) => retarget(m, &mut b.insts, &mut next, &tys, &param_tys, t),
            Term::BrIf(_, t, e) => {
                retarget(m, &mut b.insts, &mut next, &tys, &param_tys, t);
                retarget(m, &mut b.insts, &mut next, &tys, &param_tys, e);
            }
            Term::Unreachable => {}
        }
    }
}

fn retarget(m: &Module, out: &mut Vec<Inst>, next: &mut VId, tys: &Tys, params: &[Vec<Ty>], t: &mut Target) {
    let Some(ps) = params.get(t.0) else { return };
    for (v, s) in t.1.iter_mut().zip(ps) {
        *v = flow(m, out, next, *v, tys.at(*v), *s);
    }
}
