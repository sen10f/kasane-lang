//! 型と SSA の検査 (`verify_module` / `verify_func`)。段 3 の検算器の一部 (設計_信頼の変換.md 3.3)。
//! `crate::kir` と表 (`effects`・`kir_axioms`) だけに依存し、下ろし・型推論・TAST を参照しない。

use crate::kir::*;
use std::collections::{HashMap, HashSet};

/// 関数 1 つの検査。値の一意性と使用前の定義、型、ブロック引数、効果を調べる。
/// 生成の補助の効果の照らし先: プログラムの中の spawn・枠の new の命令の注釈 (`eff.note`) の uses の和と、panics may が 1 つでもあるか
/// (信頼の変換 2.2 の 2 の (ii))。
pub(crate) fn note_union(m: &Module) -> (HashSet<&str>, bool) {
    let (mut uses, mut may) = (HashSet::new(), false);
    for i in m.funcs.iter().flat_map(|g| g.blocks.iter().flat_map(|b| b.insts.iter())) {
        if let Op::EffNote { uses: u, may: y } = &i.op {
            uses.extend(u.iter().map(String::as_str));
            may |= *y;
        }
    }
    (uses, may)
}

/// `g` が公理の表の行で、panic に前提の印 (G4 の除外、決定 S2) が付いているか。鍵と `origin = rt` の組で引く。
pub(crate) fn premise_panic(g: &Func) -> bool {
    g.origin == Origin::Rt && matches!(crate::kir_axioms::lookup(&g.key).map(|a| a.panics), Some(crate::kir_axioms::Panics::Premise(_)))
}

fn verify_func(m: &Module, f: &Func, notes: &(HashSet<&str>, bool)) -> Result<(), String> {
    let fail = |msg: String| Err(format!("{}: {}", f.key, msg));
    if f.blocks.is_empty() {
        return fail("ブロックがない".into());
    }
    // 型に現れる集成体の番号 (Option / Result の中も) が型表にあるか
    let all_tys = std::iter::once(f.ret).chain(f.blocks.iter().flat_map(|b| b.params.iter().map(|(_, t)| *t).chain(b.insts.iter().map(|i| i.ty))));
    for t in all_tys {
        check_agg_ids(m, t).map_err(|e| format!("{}: {}", f.key, e))?;
    }
    let mut tys: HashMap<VId, Ty> = HashMap::new();
    let mut def = |v: VId, t: Ty| -> Result<(), String> {
        if tys.insert(v, t).is_some() {
            return Err(format!("{}: %{} が二重に定義されている", f.key, v));
        }
        Ok(())
    };
    for b in &f.blocks {
        for (v, t) in &b.params {
            def(*v, *t)?;
        }
        for i in &b.insts {
            def(i.dst, i.ty)?;
        }
    }
    let ty_of = |v: VId| -> Result<Ty, String> {
        tys.get(&v).copied().ok_or_else(|| format!("{}: %{} が定義されていない", f.key, v))
    };
    // 定数の定義 (除数が正の定数の `/` `%` は 0 除算も `MIN / -1` も起こさないので trap しない)。
    let consts: HashMap<VId, i128> = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| if let Op::Const(v) = &i.op { Some((i.dst, *v)) } else { None })
        .collect();
    let callees: HashMap<&str, &Func> = m.funcs.iter().map(|g| (g.key.as_str(), g)).collect();
    // 生成の補助 (表の鍵と `origin = rt` の組) の本体の効果は、自分の宣言ではなく注釈の和と照らす ((ii))。
    let gen_self = m.is_gen(f);
    let fu: HashSet<&str> = if gen_self { notes.0.clone() } else { f.uses.iter().map(|s| s.as_str()).collect() };
    // 呼び出しの uses は版の包含 (`covers_v`) で照らす (版 2 では io.* の葉と process.spawn が io.handle を覆う。検査器と同じ)。
    let fu_v: Vec<String> = fu.iter().map(|s| s.to_string()).collect();
    let covered = |u: &str| fu.contains(u) || crate::effects::covers(&fu_v, u);
    let f_may = if gen_self { notes.1 } else { f.may_panic };
    let check_target = |t: &Target| -> Result<(), String> {
        let b = f.blocks.get(t.0).ok_or_else(|| format!("{}: 移動先 b{} がない", f.key, t.0))?;
        if b.params.len() != t.1.len() {
            return fail(format!("b{} へ渡す引数が {} 個、期待は {} 個", t.0, t.1.len(), b.params.len()));
        }
        for (a, (_, pt)) in t.1.iter().zip(b.params.iter()) {
            if !ty_of(*a)?.flows_to(*pt) {
                return fail(format!("b{} の引数の型が合わない (%{})", t.0, a));
            }
        }
        Ok(())
    };
    for b in &f.blocks {
        for i in &b.insts {
            let res = (|| -> Result<(), String> {
                // 命令が求める効果は、効果の表の命令ごとの葉で照らす (effects::op_rule。段 2a の EF3)。
                let ver = crate::effects::EFFECT_TABLE_VERSION;
                if let Some((need, msg)) = crate::effects::op_rule(&i.op, ver) {
                    if !crate::effects::op_allowed(&f.uses, need, ver) {
                        return Err(if msg.is_empty() { format!("{} は uses [{}] の関数だけ", fmt_inst(i), need.join(" か ")) } else { msg });
                    }
                }
                match &i.op {
                    Op::Const(v) => {
                        if matches!(i.ty, Ty::Ref(..)) {
                            return Err("参照の定数は作れない (ポインタは null だけ。参照は alloca / as_shared などで作る)".into());
                        }
                        if matches!(i.ty, Ty::Agg(_)) {
                            return Err("集成体の型の定数は作れない".into());
                        }
                        if matches!(i.ty, Ty::Res(..)) {
                            return Err("Result の定数はない (Ok / Err で作る)".into());
                        }
                        if matches!(i.ty, Ty::Opt(_)) && *v != 0 {
                            return Err("Option の定数は none (0) だけ".into());
                        }
                        if i.ty.is_ptr() && *v != 0 {
                            return Err("ポインタの定数は null (0) だけ".into());
                        }
                        // 整数の定数は型の範囲内 (u128 はビットパターンなので見ない)。範囲外の値を前提に溢れの証拠を読まない。
                        if i.ty.is_int() && i.ty != Ty::U128 && !i.ty.in_range(*v) {
                            return Err(format!("整数の定数 {} が型 {} の範囲にない", v, i.ty.name()));
                        }
                    }
                    Op::Some(a) => {
                        let Ty::Opt(p) = i.ty else { return Err("some の結果は Option のはず".into()) };
                        if !ty_of(*a)?.flows_to(p.ty()) {
                            return Err("some の被演算子の型が Option の要素と合わない".into());
                        }
                    }
                    Op::Ok(a) => {
                        let Ty::Res(t, _) = i.ty else { return Err("ok の結果は Result のはず".into()) };
                        if !ty_of(*a)?.flows_to(t.ty()) {
                            return Err("ok の被演算子の型が Result の Ok 側と合わない".into());
                        }
                    }
                    Op::Err(a) => {
                        let Ty::Res(_, e) = i.ty else { return Err("err の結果は Result のはず".into()) };
                        if !ty_of(*a)?.flows_to(e.ty()) {
                            return Err("err の被演算子の型が Result の Err 側と合わない".into());
                        }
                    }
                    Op::Tag(a) => match ty_of(*a)? {
                        Ty::Agg(ai) => {
                            let d = m.aggs.get(ai as usize).ok_or("集成体の番号が表にない")?;
                            if i.ty != Ty::I32 || !matches!(d.kind, AggKind::Enum(_)) {
                                return Err("tag は列挙型の i32 のはず".into());
                            }
                        }
                        Ty::Opt(_) | Ty::Res(..) => {
                            if i.ty != Ty::Bool {
                                return Err("tag の結果は bool のはず".into());
                            }
                        }
                        _ => return Err("tag の被演算子は集成体の列挙型・Option・Result のはず".into()),
                    },
                    Op::Payload(a) => {
                        let ok = match ty_of(*a)? {
                            Ty::Opt(p) => p.ty() == i.ty,
                            Ty::Res(t, e) => t.ty() == i.ty || e.ty() == i.ty,
                            _ => false,
                        };
                        if !ok {
                            return Err("payload の結果の型が被演算子のペイロードの型と合わない".into());
                        }
                    }
                    Op::Checked { a, b, .. } => {
                        let Ty::Opt(p) = i.ty else { return Err("checked の結果は Option のはず".into()) };
                        if ty_of(*a)? != p.ty() || ty_of(*b)? != p.ty() {
                            return Err("checked の被演算子の型が Option の要素と合わない".into());
                        }
                    }
                    Op::Arith { op, mode, a, b } => {
                        if !i.ty.is_int() {
                            return Err(format!("算術の結果の型 {} は整数ではない", i.ty.name()));
                        }
                        if *mode != Mode::Trap && !matches!(op, Aop::Add | Aop::Sub | Aop::Mul) {
                            return Err(format!("{} に {} は使えない", op.name(), if *mode == Mode::Wrap { "wrap" } else { "sat" }));
                        }
                        let safe_div = matches!(op, Aop::Div | Aop::Rem) && consts.get(b).map_or(false, |&c| c > 0);
                        // `+` / `-` は溢れないことの証拠を後で確かめる (`kverify::arith`。支配する分岐の条件から)。
                        // `/` `%` も同じ (除数が 1 以上と言えることを検算器が後で確かめる。定数の除数は上の `safe_div`)。
                        let checked_later = matches!(op, Aop::Add | Aop::Sub | Aop::Div | Aop::Rem);
                        if *mode == Mode::Trap && !f.may_panic && !safe_div && !checked_later {
                            return Err("panics never の関数に trap 付きの算術".into());
                        }
                        if ty_of(*a)? != i.ty || ty_of(*b)? != i.ty {
                            return Err("算術の被演算子の型が結果と合わない".into());
                        }
                    }
                    Op::FArith { op, a, b } => {
                        if !i.ty.is_float() || !matches!(op, Aop::Add | Aop::Sub | Aop::Mul | Aop::Div) {
                            return Err("浮動小数の算術は f32 / f64 の + - * / だけ".into());
                        }
                        if ty_of(*a)? != i.ty || ty_of(*b)? != i.ty {
                            return Err("浮動小数の被演算子の型が結果と合わない".into());
                        }
                    }
                    Op::Shift { a, n, .. } => {
                        if !i.ty.is_int() || ty_of(*a)? != i.ty || ty_of(*n)? != Ty::U32 {
                            return Err("シフトは整数どうし (量は u32) のはず".into());
                        }
                    }
                    Op::MinMax { a, b, .. } => {
                        if !i.ty.is_int() || ty_of(*a)? != i.ty || ty_of(*b)? != i.ty {
                            return Err("max / min は同じ整数型のはず".into());
                        }
                    }
                    Op::FUn { f: fun, src, a } => {
                        if !src.is_float() || ty_of(*a)? != *src {
                            return Err("浮動小数の単項演算の被演算子の型が合わない".into());
                        }
                        let want = if matches!(fun, FUn::IsNan | FUn::IsFinite) { Ty::Bool } else { *src };
                        if i.ty != want {
                            return Err(format!("{} の結果の型は {} のはず", fun.name(), want.name()));
                        }
                    }
                    Op::FBin { f: fb, a, b } => {
                        if !i.ty.is_float() || ty_of(*a)? != i.ty {
                            return Err("浮動小数の 2 引数演算の被演算子の型が合わない".into());
                        }
                        let bt = if *fb == FBin::Powi { Ty::I32 } else { i.ty };
                        if ty_of(*b)? != bt {
                            return Err(format!("{} の第 2 引数の型は {} のはず", fb.name(), bt.name()));
                        }
                    }
                    Op::Conv { src, a } => {
                        if ty_of(*a)? != *src || !(conv_ok(*src, i.ty) || float_to_int_ok(*src, i.ty)) {
                            return Err(format!("{} から {} への変換は使えない", src.name(), i.ty.name()));
                        }
                    }
                    Op::Bitcast { src, a } => {
                        // 参照 (集成体への) と ptr の相互変換: 構造体のフィールドの Vec / String のヘッダを借用のヘッダとして扱う (設計_KIR.md 13.7)。
                        let ok = matches!((src, i.ty), (Ty::F64, Ty::U64) | (Ty::U64, Ty::F64) | (Ty::F32, Ty::U32) | (Ty::U32, Ty::F32))
                            || matches!((src, i.ty), (Ty::Ref(..), Ty::Ptr(_)) | (Ty::Ptr(_), Ty::Ref(..)))
                            // 型なしの ptr から型つきへ (区域を作る)。置ける関数は `ptrcheck` が型なしの Ptr の命令として数える。
                            || matches!((src, i.ty), (Ty::Ptr(0), Ty::Ptr(_)))
                            // 区域を忘れる向き (型の流れと同じ)。
                            || matches!((src, i.ty), (Ty::Ptr(_), Ty::Ptr(0)))
                            || matches!((src, i.ty), (Ty::Ptr(j), Ty::Ptr(k)) if *j == k)
                            // 集成体 1 つの区域 ⇔ 同じ配置の見出しの区域 (範囲は `ptrcheck` が見る)。
                            || matches!((src, i.ty), (Ty::Ptr(j), Ty::Ptr(k)) if crate::ptrcheck::one_rec_pair(m, *j, k))
                            // 固定長の列 → 同じ要素の列 (領域の先頭かは `ptrcheck` が見る)。
                            || matches!((src, i.ty), (Ty::Ptr(j), Ty::Ptr(k)) if crate::ptrcheck::fixed_elems_pair(m, *j, k))
                            // 要素の列 → 同じ要素の固定長の列 (長さの証拠は `ptrcheck` が見る)。
                            || matches!((src, i.ty), (Ty::Ptr(j), Ty::Ptr(k)) if crate::ptrcheck::elems_fixed_pair(m, *j, k))
                            // 参照どうしは同じ指す先なら機械語では同じ (アドレス) なので読み替えを許す (`&T` → `&mut T` の受け手など)。
                            || matches!((src, i.ty), (Ty::Ref(_, p), Ty::Ref(_, q)) if *p == q)
                            // 関数値は署名を広げる向きだけ (狭めると、署名で照らす間接呼び出しが効果を洗う)。
                            || matches!((src, i.ty), (Ty::FnPtr(a), Ty::FnPtr(b)) if sig_within(m, *a, b));
                        if !ok || ty_of(*a)? != *src {
                            return Err(format!("{} から {} へのビット再解釈は使えない", src.name(), i.ty.name()));
                        }
                    }
                    Op::Cmp { cc, ty, a, b } => {
                        if i.ty != Ty::Bool {
                            return Err("比較の結果は bool のはず".into());
                        }
                        if !ty.is_scalar() || *ty == Ty::Unit || (ty.is_ptr() && !matches!(cc, Cc::Eq | Cc::Ne)) || (*ty == Ty::Bool && !matches!(cc, Cc::Eq | Cc::Ne)) {
                            return Err(format!("型 {} の比較 {} は使えない", fmt_ty(*ty), cc.name()));
                        }
                        // ptr の比較は区域を問わない (型つきの番地と null など)。
                        let same = |t: Ty| t == *ty || (*ty == Ty::Ptr(0) && matches!(t, Ty::Ptr(_)));
                        if !same(ty_of(*a)?) || !same(ty_of(*b)?) {
                            return Err("比較の被演算子の型が合わない".into());
                        }
                    }
                    Op::BitCount { src, a, .. } => {
                        if !src.is_int() || i.ty != Ty::U32 || ty_of(*a)? != *src {
                            return Err("count_ones などは整数の被演算子と u32 の結果のはず".into());
                        }
                    }
                    Op::Neg { a, mode } => {
                        if !i.ty.is_int() {
                            return Err("単項 - は整数の型のはず".into());
                        }
                        match mode {
                            Mode::Trap => {
                                if !i.ty.signed() {
                                    return Err("符号なし整数の単項 - は使えない".into());
                                }
                                if !f.may_panic {
                                    return Err("panics never の関数に trap 付きの neg".into());
                                }
                            }
                            Mode::Wrap => {}
                            Mode::Sat => return Err("neg に sat は使えない".into()),
                        }
                        if ty_of(*a)? != i.ty {
                            return Err("neg の被演算子の型が合わない".into());
                        }
                    }
                    Op::Not(a) => {
                        if !(i.ty == Ty::Bool || i.ty.is_int()) || ty_of(*a)? != i.ty {
                            return Err("not は bool か整数のはず".into());
                        }
                    }
                    Op::Bool(_, a, b) => {
                        if !(i.ty == Ty::Bool || i.ty.is_int()) || ty_of(*a)? != i.ty || ty_of(*b)? != i.ty {
                            return Err("論理・ビット演算は同じ bool か整数の型のはず".into());
                        }
                    }
                    Op::Alloca => {
                        if !matches!(i.ty, Ty::Ref(true, _)) {
                            return Err("alloca の結果は mutref のはず".into());
                        }
                    }
                    Op::Load(p) => {
                        let Ty::Ref(_, q) = ty_of(*p)? else {
                            return Err("load の被演算子は参照のはず".into());
                        };
                        if q.ty() != i.ty {
                            return Err("load の結果の型が指す先の型と合わない".into());
                        }
                    }
                    Op::Store { ptr, val } => {
                        if i.ty != Ty::Unit {
                            return Err("store の結果は unit のはず".into());
                        }
                        let vt = ty_of(*val)?;
                        match ty_of(*ptr)? {
                            Ty::Ref(true, q) if vt.flows_to(q.ty()) => {}
                            Ty::Ref(false, _) => return Err("共有参照 ref<T> への store は使えない".into()),
                            _ => return Err("store の被演算子の型が合わない".into()),
                        }
                    }
                    Op::Borrow { a, .. } => {
                        // 型つきの番地を型なしの借用として複製してよい (区域を忘れる向き。型の流れと同じ)。
                        if !ty_of(*a)?.flows_to(i.ty) || !(i.ty.is_ptr() || i.ty.is_ref()) {
                            return Err("borrow は ptr / 参照を同じ型で複製するだけのはず".into());
                        }
                    }
                    Op::Own { a, .. } => {
                        ty_of(*a)?;
                        if i.ty != Ty::Unit {
                            return Err("own.* の結果は unit のはず".into());
                        }
                    }
                    Op::ScopeEnd(a) => {
                        ty_of(*a)?;
                        if i.ty != Ty::Unit {
                            return Err("scope.end の結果は unit のはず".into());
                        }
                    }
                    Op::EffNote { uses, may } => {
                        if i.ty != Ty::Unit {
                            return Err("eff.note の結果は unit のはず".into());
                        }
                        // 注釈はそれを含む関数の uses と panics に含まれる ((i))。
                        if let Some(u) = uses.iter().find(|u| !fu.contains(u.as_str())) {
                            return Err(format!("eff.note の uses {} が関数にない", u));
                        }
                        if *may && !f_may {
                            return Err("panics never の関数の eff.note が panics may".into());
                        }
                    }
                    Op::Carry { a, b } => {
                        let ta = ty_of(*a)?;
                        ty_of(*b)?;
                        if !(ta.is_ref() || ta.is_ptr()) || i.ty != Ty::Unit {
                            return Err("carry は参照 (a) と値 (b) を取り、結果は unit のはず".into());
                        }
                    }
                    Op::Reborrow(a) => {
                        if !matches!(i.ty, Ty::Ref(true, _)) || ty_of(*a)? != i.ty {
                            return Err("reborrow は mutref を同じ型で複製するだけのはず".into());
                        }
                    }
                    Op::FieldAddr { a, off } => {
                        let Ty::Ref(mt, Pointee::Agg(ai)) = ty_of(*a)? else {
                            return Err("fieldaddr の対象は集成体への参照のはず".into());
                        };
                        let d = m.aggs.get(ai as usize).ok_or("集成体の番号が表にない")?;
                        if matches!(d.kind, AggKind::Enum(_)) {
                            return Err("fieldaddr は構造体・タプルだけ (列挙型には使わない)".into());
                        }
                        let Ty::Ref(rm, q) = i.ty else {
                            return Err("fieldaddr の結果は参照のはず".into());
                        };
                        if rm != mt || !has_field(d, *off, q.ty()) {
                            return Err(format!("{} に +{} の {} のフィールドがない (可変性も同じはず)", d.name, off, fmt_ty(q.ty())));
                        }
                    }
                    Op::AsShared(a) => {
                        let Ty::Ref(false, q) = i.ty else {
                            return Err("asshared の結果は ref のはず".into());
                        };
                        if ty_of(*a)? != Ty::Ref(true, q) {
                            return Err(format!("asshared の被演算子は mutref で、指す先が同じはず (被演算子 {}, 結果 {})", fmt_ty(ty_of(*a)?), fmt_ty(i.ty)) + &m.aggs.iter().enumerate().map(|(k, d)| format!(" #{}={}", k, d.name)).collect::<String>());
                        }
                    }
                    Op::Make { variant, fields } => {
                        let Ty::Agg(ai) = i.ty else {
                            return Err("make の結果は集成体のはず".into());
                        };
                        let d = m.aggs.get(ai as usize).ok_or("集成体の番号が表にない")?;
                        let want: Vec<Ty> = match (&d.kind, variant) {
                            (AggKind::Enum(vs), Some(k)) => {
                                let v = vs.get(*k as usize).ok_or("バリアントの番号が不正")?;
                                v.fields.iter().map(|f| f.ty).collect()
                            }
                            (AggKind::Struct(fs) | AggKind::Tuple(fs), None) => fs.iter().map(|f| f.ty).collect(),
                            _ => return Err("make の変種の指定が集成体の種類と合わない".into()),
                        };
                        if want.len() != fields.len() {
                            return Err("make の要素数が型と合わない".into());
                        }
                        for (a, t) in fields.iter().zip(want) {
                            if !ty_of(*a)?.flows_to(t) {
                                return Err("make の要素の型が合わない".into());
                            }
                        }
                    }
                    Op::Field { a, off } => {
                        let Ty::Agg(ai) = ty_of(*a)? else {
                            return Err("field の対象は集成体のはず".into());
                        };
                        let d = m.aggs.get(ai as usize).ok_or("集成体の番号が表にない")?;
                        if !has_field(d, *off, i.ty) {
                            return Err(format!("{} に +{} の {} のフィールドがない", d.name, off, fmt_ty(i.ty)));
                        }
                    }
                    Op::SetField { a, off, v } => {
                        let ta = ty_of(*a)?;
                        let Ty::Agg(ai) = ta else {
                            return Err("setfield の対象は集成体のはず".into());
                        };
                        let d = m.aggs.get(ai as usize).ok_or("集成体の番号が表にない")?;
                        if i.ty != ta || matches!(d.kind, AggKind::Enum(_)) {
                            return Err("setfield は構造体・タプルの同じ型の値を返すはず".into());
                        }
                        if !has_field_for(d, *off, ty_of(*v)?) {
                            return Err(format!("{} に +{} の型の合うフィールドがない", d.name, off));
                        }
                    }
                    Op::FrameBytes { size } => {
                        if !matches!(i.ty, Ty::Ptr(_)) || *size == 0 {
                            return Err("frame.bytes は ptr の型で、大きさは 1 以上のはず".into());
                        }
                    }
                    Op::GlobalBytes { size, .. } => {
                        if !matches!(i.ty, Ty::Ptr(_)) || *size == 0 {
                            return Err("global.bytes は ptr の型で、大きさは 1 以上のはず".into());
                        }
                    }
                    Op::StaticBytes(_) => {
                        if i.ty != Ty::Ptr(0) {
                            return Err("static.bytes は ptr の型のはず".into());
                        }
                    }
                    Op::PtrAdd { p, off } => {
                        if !matches!(i.ty, Ty::Ptr(_)) || !matches!(ty_of(*p)?, Ty::Ptr(_)) || ty_of(*off)? != Ty::Usize {
                            return Err("ptr.add は ptr と usize の被演算子のはず".into());
                        }
                    }
                    Op::Utf8Valid { p, len } => {
                        if i.ty != Ty::Usize || !matches!(ty_of(*p)?, Ty::Ptr(_)) || ty_of(*len)? != Ty::Usize {
                            return Err("utf8.valid は ptr と usize を受けて usize を返すはず".into());
                        }
                    }
                    Op::MemLoad { p, .. } => {
                        // 集成体の読み出し (`Vec<Struct>` の要素など) と `Option` / `Result` の枠 (`Vec<Option<T>>` の要素など) は認める。
                        if !(memable(i.ty) || matches!(i.ty, Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..))) || !matches!(ty_of(*p)?, Ty::Ptr(_)) {
                            return Err("load は ptr から整数・浮動小数・bool・ptr・集成体を読むはず".into());
                        }
                    }
                    Op::MemStore { ty, p, v, .. } => {
                        if i.ty != Ty::Unit || !(memable(*ty) || matches!(*ty, Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..))) || !matches!(ty_of(*p)?, Ty::Ptr(_)) || !ty_of(*v)?.flows_to(*ty) {
                            return Err("store の型が合わない".into());
                        }
                    }
                    Op::HeapAlloc(n) | Op::HeapAllocL(n) => {
                        if i.ty != Ty::Ptr(0) || ty_of(*n)? != Ty::Usize {
                            return Err("malloc は usize の大きさで、結果は ptr のはず".into());
                        }
                    }
                    Op::HeapRealloc { p, size } | Op::HeapReallocL { p, size } => {
                        if i.ty != Ty::Ptr(0) || !matches!(ty_of(*p)?, Ty::Ptr(_)) || ty_of(*size)? != Ty::Usize {
                            return Err("realloc は ptr と usize の被演算子のはず".into());
                        }
                    }
                    Op::HeapFree(p) => {
                        if i.ty != Ty::Unit || !matches!(ty_of(*p)?, Ty::Ptr(_)) {
                            return Err("free は ptr を解放するはず".into());
                        }
                    }
                    Op::IndexCheck { i: ix, len } => {
                        // `panics never` の関数では、`i < len` を検算器 (K12 の `unproven`) が範囲型の欄の区間などから確かめる。
                        if i.ty != Ty::Unit || ty_of(*ix)? != Ty::Usize || ty_of(*len)? != Ty::Usize {
                            return Err("添字の境界検査は usize の被演算子のはず".into());
                        }
                    }
                    Op::Panic { arg, .. } => {
                        if !f.may_panic {
                            return Err("panics never の関数に panic".into());
                        }
                        if i.ty != Ty::Unit {
                            return Err("panic の結果は unit のはず".into());
                        }
                        if let Some(a) = arg {
                            let at = ty_of(*a)?;
                            if !at.is_int() || at.bits() > 64 {
                                return Err("panic の値は 64 ビット以下の整数のはず".into());
                            }
                        }
                    }
                    Op::Write { fd, data, .. } => {
                        if ty_of(*fd)? != Ty::I32 || !matches!(ty_of(*data)?, Ty::Agg(d) if m.aggs[d as usize].name == "fat") {
                            return Err("write の被演算子は i32 の fd と fat のはず".into());
                        }
                        let ok = matches!(i.ty, Ty::Res(Pay::Unit, e) if matches!(e.ty(), Ty::Agg(a) if m.aggs[a as usize].name == "std.io.Error"));
                        if !ok {
                            return Err("write の結果は Result<unit, std.io.Error> のはず".into());
                        }
                    }
                    Op::NetListen { addr } | Op::NetConnect { addr } => {
                        if ty_of(*addr)? != fat_ty(m)? {
                            return Err("net.listen / net.connect のアドレスは fat (&str) のはず".into());
                        }
                        let ok = matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_net_error(m, e.ty()));
                        if !ok {
                            return Err("net.listen / net.connect の結果は Result<ソケット集成体, std.net.Error> のはず".into());
                        }
                    }
                    Op::NetAccept { sock } | Op::NetFlush { sock } | Op::NetClose { sock } | Op::NetLocalPort { sock } => {
                        if ty_of(*sock)? != Ty::I32 {
                            return Err("net.accept / net.flush / net.close / net.local_port のソケットは i32 のはず".into());
                        }
                        match &i.op {
                            Op::NetAccept { .. } => {
                                let ok = matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_net_error(m, e.ty()));
                                if !ok {
                                    return Err("net.accept の結果は Result<ソケット集成体, std.net.Error> のはず".into());
                                }
                            }
                            Op::NetLocalPort { .. } => {
                                let ok = matches!(i.ty, Ty::Res(Pay::U16, e) if is_net_error(m, e.ty()));
                                if !ok {
                                    return Err("net.local_port の結果は Result<u16, std.net.Error> のはず".into());
                                }
                            }
                            Op::NetClose { .. } => {
                                let ok = matches!(i.ty, Ty::Res(Pay::Unit, e) if is_net_error(m, e.ty()));
                                if !ok {
                                    return Err("net.close の結果は Result<(), std.net.Error> のはず".into());
                                }
                            }
                            _ => {
                                let ok = matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty()));
                                if !ok {
                                    return Err("net.flush の結果は Result<(), std.io.Error> のはず".into());
                                }
                            }
                        }
                    }
                    Op::Proc { f: pf, args } => {
                        if args.len() != pf.arity() {
                            return Err(format!("proc.{} の被演算子は {} 個のはず", pf.name(), pf.arity()));
                        }
                        for (k, a) in args.iter().enumerate() {
                            let want_fat = matches!((pf, k), (ProcFn::New, 0) | (ProcFn::Arg | ProcFn::EnvRemove | ProcFn::Dir | ProcFn::Env | ProcFn::Scope, 1) | (ProcFn::Env, 2));
                            let want = if want_fat { fat_ty(m)? } else { Ty::I32 };
                            if ty_of(*a)? != want {
                                return Err(format!("proc.{} の被演算子 {} の型が違う", pf.name(), k));
                            }
                        }
                        let res_ok = match pf {
                            ProcFn::New => i.ty == Ty::I32,
                            ProcFn::Spawn | ProcFn::Output => matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_io_error(m, e.ty())),
                            ProcFn::Wait => matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_io_error(m, e.ty())),
                            ProcFn::Kill => matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty())),
                            _ => i.ty == Ty::Unit,
                        };
                        if !res_ok {
                            return Err(format!("proc.{} の結果の型が違う", pf.name()));
                        }
                    }
                    Op::FsCreate { path } | Op::FsOpen { path } => {
                        if ty_of(*path)? != fat_ty(m)? {
                            return Err("std.fs.create / std.fs.open のパスは fat (&str) のはず".into());
                        }
                        let ok = matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_io_error(m, e.ty()));
                        if !ok {
                            return Err("std.fs.create / std.fs.open の結果は Result<std.fs.File, std.io.Error> のはず".into());
                        }
                    }
                    Op::FsExists { path } => {
                        if ty_of(*path)? != fat_ty(m)? {
                            return Err("std.fs.exists のパスは fat (&str) のはず".into());
                        }
                        if i.ty != Ty::Bool {
                            return Err("std.fs.exists の結果は bool のはず".into());
                        }
                    }
                    Op::NetSys { kind, args } => {
                        if args.len() != kind.arity() {
                            return Err(format!("net.{} の引数は {} 個のはず", kind.name(), kind.arity()));
                        }
                        let fat = fat_ty(m)?;
                        let want: Vec<Ty> = match kind {
                            NetK::ReadTimeout | NetK::WriteTimeout => vec![Ty::I32, Ty::U64],
                            NetK::Shutdown => vec![Ty::I32, Ty::I32],
                            NetK::PeerAddr | NetK::LocalAddr | NetK::ReadTry | NetK::WriteTry => vec![Ty::I32, Ty::Ptr(0), Ty::Usize],
                            NetK::Resolve => vec![fat, Ty::U16, Ty::Ptr(0), Ty::Usize],
                            NetK::UdpBind => vec![fat],
                            NetK::UdpSendTo => vec![Ty::I32, Ty::Ptr(0), Ty::Usize, fat],
                            NetK::UdpRecvFrom => vec![Ty::I32, Ty::Ptr(0), Ty::Usize, Ty::Ptr(0), Ty::Usize],
                            NetK::ReadDeadline | NetK::WriteDeadline => vec![Ty::I32, Ty::U64],
                            NetK::ClearDeadlines => vec![Ty::I32],
                            NetK::SetNoDelay => vec![Ty::I32, Ty::Bool],
                            NetK::AcceptTimeout => vec![Ty::I32, Ty::U64],
                            NetK::ConnectTimeout => vec![fat, Ty::U64],
                            NetK::OwnPort => vec![Ty::Usize],
                        };
                        for (a, w) in args.iter().zip(want.iter()) {
                            if ty_of(*a)? != *w {
                                return Err(format!("net.{} の引数の型が合わない", kind.name()));
                            }
                        }
                        let ok = match kind {
                            NetK::OwnPort => i.ty == Ty::Bool,
                            NetK::UdpBind | NetK::AcceptTimeout | NetK::ConnectTimeout => {
                                matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_net_error(m, e.ty()))
                            }
                            NetK::ReadTimeout
                            | NetK::WriteTimeout
                            | NetK::Shutdown
                            | NetK::ReadDeadline
                            | NetK::WriteDeadline
                            | NetK::ClearDeadlines
                            | NetK::SetNoDelay => {
                                matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty()))
                            }
                            _ => matches!(i.ty, Ty::Res(Pay::Usize, e) if is_io_error(m, e.ty())),
                        };
                        if !ok {
                            return Err(format!("net.{} の結果の型が合わない", kind.name()));
                        }
                    }
                    Op::FsRemove { path } => {
                        if ty_of(*path)? != fat_ty(m)? {
                            return Err("std.fs.remove_file のパスは fat (&str) のはず".into());
                        }
                        let ok = matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty()));
                        if !ok {
                            return Err("std.fs.remove_file の結果は Result<(), std.io.Error> のはず".into());
                        }
                    }
                    Op::FsSys { kind, args } => {
                        if args.len() != kind.arity() {
                            return Err(format!("fs.{} の引数は {} 個のはず", kind.name(), kind.arity()));
                        }
                        for &ix in kind.path_slots() {
                            if ty_of(args[ix])? != fat_ty(m)? {
                                return Err(format!("fs.{} のパスは fat (&str) のはず", kind.name()));
                            }
                        }
                        let ok = match kind {
                            FsK::Rename | FsK::CreateDir | FsK::RemoveDir | FsK::AtBeneath | FsK::RenameBeneath => matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty())),
                            k if k.returns_handle() => matches!(i.ty, Ty::Res(Pay::Agg(_), e) if is_io_error(m, e.ty())),
                            FsK::Stat => matches!(i.ty, Ty::Res(_, e) if is_io_error(m, e.ty())) && ty_of(args[1])? == Ty::U32,
                            FsK::FStat => matches!(i.ty, Ty::Res(_, e) if is_io_error(m, e.ty())) && ty_of(args[0])? == Ty::I32 && ty_of(args[1])? == Ty::U32,
                            _ => matches!(i.ty, Ty::Res(_, e) if is_io_error(m, e.ty())),
                        };
                        if kind.takes_dirfd() && ty_of(args[0])? != Ty::I32 {
                            return Err("fs.open_beneath の記述子は i32 のはず".into());
                        }
                        if !ok {
                            return Err(format!("fs.{} の結果の型が合わない", kind.name()));
                        }
                    }
                    Op::FsClose { fd } | Op::FsFlush { fd } | Op::FsSync { fd } => {
                        if ty_of(*fd)? != Ty::I32 {
                            return Err("std.fs.File の記述子は i32 のはず".into());
                        }
                        let ok = matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty()));
                        if !ok {
                            return Err("std.fs.File.{close,flush,sync} の結果は Result<(), std.io.Error> のはず".into());
                        }
                    }
                    Op::FsRead { fd, buf, len } | Op::FsWrite { fd, buf, len } => {
                        // `std.io.write_stderr` (fd 2 への書き込み) は `io.console` で使える。
                        if ty_of(*fd)? != Ty::I32 || ty_of(*buf)? != Ty::Ptr(0) || ty_of(*len)? != Ty::Usize {
                            return Err("std.fs.File.{read,write} は i32 の記述子と ptr のバッファと usize の長さを取る".into());
                        }
                        let ok = matches!(i.ty, Ty::Res(Pay::Usize, e) if is_io_error(m, e.ty()));
                        if !ok {
                            return Err("std.fs.File.{read,write} の結果は Result<usize, std.io.Error> のはず".into());
                        }
                    }
                    Op::RandFill { buf, len, fatal } => {
                        if ty_of(*buf)? != Ty::Ptr(0) || ty_of(*len)? != Ty::Usize {
                            return Err("rand.fill は ptr のバッファと usize の長さを取る".into());
                        }
                        if let Some(why) = fatal_rand_refused(*fatal, f.may_panic) {
                            return Err(why.into());
                        }
                        let ok = if *fatal { i.ty == Ty::Unit } else { matches!(i.ty, Ty::Res(Pay::Unit, e) if is_io_error(m, e.ty())) };
                        if !ok {
                            return Err("rand.fill の結果は Result<(), std.io.Error> (fatal なら unit) のはず".into());
                        }
                    }
                    Op::EnvArgCount => {
                        if i.ty != Ty::Usize {
                            return Err("std.env.arg_count の結果は usize のはず".into());
                        }
                    }
                    Op::EnvArg { index } | Op::EnvVar { name: index } => {
                        let at = ty_of(*index)?;
                        match &i.op {
                            Op::EnvArg { .. } => {
                                if at != Ty::Usize {
                                    return Err("std.env.arg の引数は usize のはず".into());
                                }
                            }
                            Op::EnvVar { .. } => {
                                let fat = fat_ty(m)?;
                                if at != fat {
                                    return Err("std.env.var の引数は &str (fat) のはず".into());
                                }
                            }
                            _ => {}
                        }
                        let fat = fat_ty(m)?;
                        let Ty::Agg(fat_idx) = fat else { return Err("fat 型が見つからない".into()); };
                        let ok = matches!(i.ty, Ty::Opt(Pay::Agg(a)) if a == fat_idx);
                        if !ok {
                            return Err("std.env.arg / std.env.var の結果は Option<&'static str> (Option<fat>) のはず".into());
                        }
                    }
                    Op::TimeNowNs { .. } => {
                        if i.ty != Ty::I64 {
                            return Err("std.time.system_nanos の結果は i64 のはず".into());
                        }
                    }
                    Op::NetRead { sock, buf, len } | Op::NetWrite { sock, buf, len } => {
                        if ty_of(*sock)? != Ty::I32 || ty_of(*buf)? != Ty::Ptr(0) || ty_of(*len)? != Ty::Usize {
                            return Err("net.read / net.write は i32 のソケットと ptr のバッファと usize の長さを取る".into());
                        }
                        let want = match &i.op {
                            Op::NetRead { .. } | Op::NetWrite { .. } => {
                                matches!(i.ty, Ty::Res(Pay::Usize, e) if is_io_error(m, e.ty()))
                            }
                            _ => false,
                        };
                        if !want {
                            return Err("net.read / net.write の結果は Result<usize, std.io.Error> のはず".into());
                        }
                    }
                    Op::Eprint { data } => {
                        if !f.may_panic {
                            return Err("panics never の関数に eprint".into());
                        }
                        if i.ty != Ty::Unit || !matches!(ty_of(*data)?, Ty::Agg(d) if m.aggs[d as usize].name == "fat") {
                            return Err("eprint の被演算子は fat のはず".into());
                        }
                    }
                    Op::Exit { code } => {
                        if i.ty != Ty::Unit || ty_of(*code)? != Ty::I32 {
                            return Err("std.process.exit の引数は i32 で、結果は unit のはず".into());
                        }
                    }
                    Op::Abort => {
                        if !f.may_panic {
                            return Err("panics never の関数に abort".into());
                        }
                        if i.ty != Ty::Unit {
                            return Err("abort の結果は unit のはず".into());
                        }
                    }
                    Op::FmtFloat { bits, a } => {
                        if !f.may_panic {
                            return Err("panics never の関数に fmtfloat".into());
                        }
                        if i.ty != Ty::Unit {
                            return Err("fmtfloat の結果は unit のはず".into());
                        }
                        let at = ty_of(*a)?;
                        let ok = match bits {
                            32 => at == Ty::F32,
                            64 => at == Ty::F64,
                            _ => false,
                        };
                        if !ok {
                            return Err(format!("fmtfloat の被演算子は f{} のはず", bits));
                        }
                    }
                    Op::FloatText { bits, a, dst } => {
                        if i.ty != Ty::Usize {
                            return Err("floattext の結果は usize のはず".into());
                        }
                        let at = ty_of(*a)?;
                        if !(matches!((bits, at), (32, Ty::F32) | (64, Ty::F64))) {
                            return Err(format!("floattext の被演算子は f{} のはず", bits));
                        }
                        if ty_of(*dst)? != Ty::Ptr(0) {
                            return Err("floattext の書き先は ptr のはず".into());
                        }
                    }
                    Op::ParseInt { ty, s, radix, .. } => {
                        if !ty.is_int() {
                            return Err(format!("parseint の結果の整数型 {} は整数ではない", ty.name()));
                        }
                        // 結果は Result<整数, ParseIntError>。
                        let Ty::Res(_, _) = i.ty else {
                            return Err(format!("parseint の結果の型 {} は Result ではない", i.ty.name()));
                        };
                        // `s` は `&str` (fat: 集成体)、`radix` は `u32`。
                        if !matches!(ty_of(*s)?, Ty::Agg(_)) {
                            return Err("parseint の第 1 被演算子は &str (fat) のはず".into());
                        }
                        if ty_of(*radix)? != Ty::U32 {
                            return Err("parseint の第 2 被演算子は u32 のはず".into());
                        }
                    }
                    Op::Call { callee, args } => {
                        let Some(g) = callees.get(callee.as_str()) else {
                            return Err(format!("呼び先 {} がモジュールにない", callee));
                        };
                        if g.params().len() != args.len() {
                            return Err(format!("{} の引数の個数が違う", callee));
                        }
                        for (a, (_, pt)) in args.iter().zip(g.params().iter()) {
                            if !ty_of(*a)?.flows_to(*pt) {
                                return Err(format!("{} の引数の型が合わない (%{})", callee, a));
                            }
                        }
                        if i.ty != g.ret {
                            return Err(format!("{} の戻り値の型が合わない", callee));
                        }
                        // 生成の補助の呼び出しは関数単位の包含を見ない。効果は spawn・枠の new の注釈の側で数える ((iii))。
                        // 名前の接頭辞ではなく、表の鍵の完全一致と `origin = rt` の組で決める (F3d)。
                        let gen = m.is_gen(g);
                        // 公理の表の行の panic の前提の印 (スレッドの表の満杯・deadlock・null の検査) は呼び出し元の panics never を崩さない。
                        // static の初期化の関数 (`ksn.static.*`) の panic だけは呼び元に伝えない: 初期化式は検査のとき const として評価済みで (E2038・const_eval)、
                        // `panics may` の const 関数を呼んでも (`x + 1`) 実行では起きない。効果 (uses) の免除は無い。
                        if g.may_panic && !f_may && !gen && !premise_panic(g) && !callee.starts_with(STATIC_FN) {
                            return Err(format!("panics never の関数が panics may の {} を呼ぶ", callee));
                        }
                        let uses_premise = g.origin == Origin::Rt && crate::kir_axioms::uses_premise(callee);
                        if let Some(u) = g.uses.iter().find(|u| !covered(u.as_str())) {
                            if !gen && !uses_premise {
                                return Err(format!("{} の uses {} が呼び出し元にない", callee, u));
                            }
                        }
                    }
                    Op::CallIndirect { f: fv, args } => {
                        // 効果は命令の注釈ではなく、関数値の型の署名の表で照らす (信頼の変換 2.2 の 3)。
                        let Ty::FnPtr(si) = ty_of(*fv)? else { return Err("calli の関数値は関数値 (fn#) のはず".into()) };
                        let sig = m.sigs.get(si as usize).ok_or("calli の関数値の署名が表にない")?;
                        for a in args {
                            ty_of(*a)?;
                        }
                        if sig.may && !f.may_panic {
                            return Err("panics never の関数が panics may の関数値を呼ぶ".into());
                        }
                        if let Some(u) = sig.uses.iter().find(|u| !covered(u.as_str())) {
                            return Err(format!("関数値の uses {} が呼び出し元にない", u));
                        }
                    }
                    Op::FnAddr { callee } | Op::FnPtr { callee } => {
                        let k = if matches!(i.op, Op::FnAddr { .. }) { "fnaddr" } else { "fnptr" };
                        let Ty::FnPtr(si) = i.ty else { return Err(format!("{} の結果は関数値 (fn#) のはず", k)) };
                        let sig = m.sigs.get(si as usize).ok_or_else(|| format!("{} の結果の署名が表にない", k))?;
                        let Some(g) = callees.get(callee.as_str()) else {
                            return Err(format!("{} の呼び先 {} がモジュールにない", k, callee));
                        };
                        // 間接呼び出し (calli・C から) は引数の区域を照らせない (署名の表は効果だけ) ので、番地を取る関数の引数・戻り値に型つきの ptr は使えない。
                        if g.params().iter().map(|p| p.1).chain(std::iter::once(g.ret)).any(|t| matches!(t, Ty::Ptr(k) if k != 0)) {
                            return Err(format!("{} の呼び先 {} は型つきの ptr を引数・戻り値に持つ (間接呼び出しは区域を照らせない)", k, callee));
                        }
                        // 番地を取った関数の効果は、値の型の署名に含まれる (含まれなければ、署名で照らす呼び出しが効果を洗う)。
                        // fnptr (C のコールバック) は C から呼ばれ、KIR の calli では呼ばない。trampoline の入口 `$tramp` の uses は
                        // 閉包と同じく包む関数の uses の写し (広い) なので照らさない。C 越しの効果は extern の宣言 (EF10) と
                        // trampoline の `uses [E] panics P` (検査器) で数える。
                        if k == "fnptr" {
                            return Ok(());
                        }
                        if g.may_panic && !sig.may {
                            return Err(format!("{} の呼び先 {} は panics may だが、関数値の署名は panics never", k, callee));
                        }
                        if let Some(u) = g.uses.iter().find(|u| !crate::effects::covers(&sig.uses, u)) {
                            return Err(format!("{} の呼び先 {} の uses {} が関数値の署名にない", k, callee, u));
                        }
                    }
                }
                Ok(())
            })();
            if let Err(msg) = res {
                return fail(format!("%{}: {}", i.dst, msg));
            }
            // 被演算子の定義も確かめる (ty_of が未定義を報告する)
            for a in operands(&i.op) {
                ty_of(a)?;
            }
        }
        match &b.term {
            Term::Br(t) => check_target(t)?,
            Term::BrIf(c, t1, t2) => {
                if ty_of(*c)? != Ty::Bool {
                    return fail("br_if の条件は bool のはず".into());
                }
                check_target(t1)?;
                check_target(t2)?;
            }
            Term::Ret(v) => {
                if !ty_of(*v)?.flows_to(f.ret) {
                    return fail("ret の値の型が戻り値の型と合わない".into());
                }
            }
            Term::Unreachable => {}
        }
    }
    Ok(())
}

/// 型の中の集成体の番号が型表 (`Module::aggs`) にあるか (`Option` / `Result` の中も見る)。
fn check_agg_ids(m: &Module, t: Ty) -> Result<(), String> {
    match t {
        Ty::Agg(i) | Ty::Ref(_, Pointee::Agg(i)) if (i as usize) < m.aggs.len() => Ok(()),
        Ty::Agg(_) | Ty::Ref(_, Pointee::Agg(_)) => Err("集成体の番号が表にない".into()),
        Ty::Ptr(k) if (k as usize) > m.areas.len() => Err("区域の番号が表にない".into()),
        Ty::FnPtr(i) | Ty::Ref(_, Pointee::FnPtr(i)) if (i as usize) >= m.sigs.len() => Err("関数値の署名の番号が表にない".into()),
        Ty::Ref(_, Pointee::Opt(p)) => check_agg_ids(m, Ty::Opt(p)),
        Ty::Opt(p) => check_agg_ids(m, p.ty()),
        Ty::Res(t0, e0) => {
            check_agg_ids(m, t0.ty())?;
            check_agg_ids(m, e0.ty())
        }
        _ => Ok(()),
    }
}

/// 署名 `a` の uses・panics が署名 `b` に含まれるか (表に無い番号は含まれない)。
fn sig_within(m: &Module, a: u32, b: u32) -> bool {
    match (m.sigs.get(a as usize), m.sigs.get(b as usize)) {
        (Some(x), Some(y)) => (!x.may || y.may) && x.uses.iter().all(|u| crate::effects::covers(&y.uses, u)),
        _ => false,
    }
}

/// `fat` (`{ptr, len}`) 集成体の型。型表に無ければ `None`。
fn fat_ty(m: &Module) -> Result<Ty, String> {
    let i = m
        .aggs
        .iter()
        .position(|d| d.name == "fat")
        .ok_or_else(|| "型表に fat がない".to_string())?;
    Ok(Ty::Agg(i as u32))
}

/// 型 `t` が `std.io.Error` 集成体か。
fn is_net_error(m: &Module, t: Ty) -> bool {
    matches!(
        t,
        Ty::Agg(i) if (i as usize) < m.aggs.len() && m.aggs[i as usize].name == "std.net.Error"
    )
}

fn is_io_error(m: &Module, t: Ty) -> bool {
    matches!(
        t,
        Ty::Agg(i) if (i as usize) < m.aggs.len() && m.aggs[i as usize].name == "std.io.Error"
    )
}

/// 型 `t` の値を、`d` のオフセット `off` の欄へ入れてよいか (欄の型へ流れる)。
fn has_field_for(d: &AggDef, off: u32, t: Ty) -> bool {
    let hit = |fs: &[Field]| fs.iter().any(|f| f.off == off && t.flows_to(f.ty));
    match &d.kind {
        AggKind::Struct(fs) | AggKind::Tuple(fs) => hit(fs),
        AggKind::Array(..) => false,
        AggKind::Enum(vs) => vs.iter().any(|v| hit(&v.fields)),
    }
}

/// 集成体の型 `d` に、オフセット `off` で型 `t` のフィールドがあるか (構造体・タプルは本体、列挙型は全バリアント)。
fn has_field(d: &AggDef, off: u32, t: Ty) -> bool {
    let hit = |fs: &[Field]| fs.iter().any(|f| f.off == off && f.ty == t);
    match &d.kind {
        AggKind::Struct(fs) | AggKind::Tuple(fs) => hit(fs),
        AggKind::Array(..) => false,
        AggKind::Enum(vs) => vs.iter().any(|v| hit(&v.fields)),
    }
}

/// モジュールを検査する。違反のあった関数を (鍵, 理由) で返す。空なら正しい。
pub fn verify_module(m: &Module) -> Vec<(String, String)> {
    let mut out = vec![];
    // 集成体の型表: フィールドの型が表の中にあり、ユニットでないこと。
    let n = m.aggs.len() as u32;
    let agg_ok = |t: Ty| match t {
        Ty::Agg(i) => i < n,
        Ty::Unit => false,
        _ => true,
    };
    for d in &m.aggs {
        let fs: Vec<Ty> = match &d.kind {
            AggKind::Struct(fs) | AggKind::Tuple(fs) => fs.iter().map(|f| f.ty).collect(),
            AggKind::Array(t, _) => vec![*t],
            AggKind::Enum(vs) => vs.iter().flat_map(|v| v.fields.iter().map(|f| f.ty)).collect(),
        };
        if let Some(t) = fs.into_iter().find(|t| !agg_ok(*t)) {
            out.push((d.name.clone(), format!("{}: フィールドの型 {} が不正", d.name, fmt_ty(t))));
        }
    }
    out.extend(crate::ptrcheck::check_areas(m).into_iter().map(|e| ("area".to_string(), e)));
    let mut keys = HashSet::new();
    let notes = note_union(m);
    for f in &m.funcs {
        if !keys.insert(f.key.as_str()) {
            out.push((f.key.clone(), format!("{}: 鍵が重複している", f.key)));
            continue;
        }
        // 出どころと鍵の頭の照合 (信頼の変換 2.2 の 2): 下ろしは定義のファイルの場所で origin を決めるので、検算器は鍵の頭 (最初の `.` か `<` まで) で
        // 独立に確かめる。標準ライブラリの関数の頭は同梱のパッケージ名か基本型名、利用者の関数の頭は同梱のパッケージ名にならない (予約名)。
        if let Some(why) = origin_key_mismatch(f) {
            out.push((f.key.clone(), format!("{}: {}", f.key, why)));
            continue;
        }
        if f.origin != Origin::Rt && m.gen.binary_search(&f.key).is_ok() {
            out.push((f.key.clone(), format!("{}: 生成の補助の鍵に origin=rt でない関数がある", f.key)));
            continue;
        }
        // 検算から外れる属性は偽れない (所有の注記・借用の検算): `origin = rt` で外れるのは公理の表か生成の補助の表の鍵だけ (`borrow::exempt`)、`link=` (extern) は本体のない 1 ブロックだけ。
        if f.link.is_some() && !(f.blocks.len() == 1 && f.blocks[0].insts.is_empty() && matches!(f.blocks[0].term, Term::Unreachable)) {
            out.push((f.key.clone(), format!("{}: link= の関数 (extern) に本体がある", f.key)));
            continue;
        }
        // 公理の表の鍵の rt の関数は、表の行 (署名・本体の hash・uses・panic) と合わなければならない (信頼の変換 2.2 の 2 の (i))。
        if f.origin == Origin::Rt && crate::kir_axioms::lookup(&f.key).is_some() {
            if let Err(e) = crate::kir_axioms::check(f) {
                out.push((f.key.clone(), format!("{}: {}", f.key, e)));
                continue;
            }
        }
        // 標準ライブラリの intrinsic (extern で来た本体の無い関数) は、名前でなく表の行 (spec/stdlib の fn の行から作った kir_intrinsics) と照らす。
        if f.origin == Origin::Stdlib && f.link.is_some() {
            if let Err(e) = crate::kir_axioms::check_intrinsic(f) {
                out.push((f.key.clone(), e));
                continue;
            }
        }
        if let Err(e) = verify_func(m, f, &notes) {
            out.push((f.key.clone(), e));
        } else {
            // 番地の命令を区域の表で型と範囲まで見る。型なしの Ptr の命令は利用者の関数に置けない (`DENY_UNTYPED_IN_USER` が true のとき)。
            match crate::ptrcheck::check(m, f) {
                Err(e) => out.push((f.key.clone(), e)),
                Ok(n) if n > 0 && crate::ptrcheck::DENY_UNTYPED_IN_USER && !crate::ptrcheck::raw_allowed(f) => {
                    out.push((f.key.clone(), format!("{} {} に {} 個", crate::ptrcheck::UNTYPED_MARK, f.key, n)));
                }
                Ok(_) => {}
            }
        }
    }
    out.extend(verify_decls(m));
    out.extend(crate::kverify::trust::check(m));
    // 使う値の定義がその使いを支配すること (検算器の型と SSA の規則の 1 つ目。信頼の変換 3.3)。
    let dv: Vec<(String, String)> = m.funcs.iter().filter_map(|f| crate::kverify::dom::check(f).err().map(|e| (f.key.clone(), e))).collect();
    out.extend(dv);
    // `panics never` の関数の trap 付きの `+` / `-` は、支配する分岐の条件から溢れないことが読み取れること (証明の段 A-1)。
    for f in m.funcs.iter().filter(|f| !f.may_panic) {
        out.extend(crate::kverify::arith::unproven(m, f).into_iter().map(|e| (f.key.clone(), format!("{} {}", crate::kverify::arith::K12_MARK, e))));
    }
    // 範囲型の値を作る所 (`make` / `setfield` / `store`) は、区間に収まると言えること (どの関数にも。範囲型の欄の読み出しを区間の事実にする裏づけ)。
    for f in m.funcs.iter() {
        out.extend(crate::kverify::arith::range_unproven(m, f).into_iter().map(|e| (f.key.clone(), format!("{} {}", crate::kverify::arith::K12_MARK, e))));
    }
    // 署名の注記の形と、利用者の関数の借用の検算 (所有の注記。前段の借用検査と独立。`kverify::borrow`)。
    out.extend(crate::borrow::shape(m));
    // 注記を持たない素の KIR (単体の試験) は借用の検算の対象外。証明書と下ろしの出口は `borrow::require_notes` で注記の有無を要求する。
    if crate::borrow::ENABLED && !m.own.is_empty() {
        out.extend(crate::borrow::check(m));
    }
    out
}

/// 段 1b の RN: 失敗で 101 に止まる乱数 (`rand.fill.fatal`、from_entropy) は `panics never` の関数に置けない (abort と同じ)。
pub(crate) fn fatal_rand_refused(fatal: bool, may_panic: bool) -> Option<&'static str> {
    (fatal && !may_panic).then_some("panics never の関数に rand.fill.fatal (失敗で 101 に止まる)")
}

const BUNDLED_HEADS: &[&str] = &["std", "core", "alloc"];
const PRIM_HEADS: &[&str] = &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str"];

/// `origin` と鍵の頭が合わないときの理由。`rt` は公理の表・生成の補助の表で別に照らすのでここでは見ない。
pub(crate) fn origin_key_mismatch(f: &Func) -> Option<String> {
    let head = f.key.split(|c| c == '.' || c == '<').next().unwrap_or("");
    match f.origin {
        Origin::Stdlib if !BUNDLED_HEADS.contains(&head) && !PRIM_HEADS.contains(&head) => Some(format!("origin=stdlib の鍵の頭 `{}` が同梱のパッケージ名でも基本型名でもない", head)),
        Origin::User if BUNDLED_HEADS.contains(&head) => Some(format!("origin=user の鍵の頭 `{}` は同梱のパッケージ名 (予約名)", head)),
        _ => None,
    }
}
