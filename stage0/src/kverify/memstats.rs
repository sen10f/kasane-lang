//! 型つきの Ptr を段 5 で入れるかの材料の測定 (設計_信頼の変換.md 2.1 の 1、8 章の 26、改修計画の決定 45)。
//! 最終の KIR の MemLoad・MemStore・PtrAdd を、指す先の出どころで分ける。合否は変えない (隠しの計測 `KSN_MEM_STATS` だけが使う)。
//!
//! 出どころは、番地の値を PtrAdd の鎖とブロックの引数 (合流) の向こうまでたどった基で決める。分類は次の 6 つ:
//! - `slot`: 基がフレーム・大域・静的の領域 (`frame.bytes`・`global.bytes`・`static.bytes`) か参照からの bitcast (指す先の型が分かる) で、
//!   位置が定数で領域の中に収まる。今の KIR だけで区域と範囲が決まる。
//! - `field`: 基が集成体の欄 (`field`・`payload`) か、記憶から読んだ番地 (`mem.load.ptr`) で、位置が定数。欄の型に区域が載れば型と範囲まで検算になる。
//! - `param`: 基が関数の引数で、位置が定数。署名に区域が載れば型と範囲まで検算になる。
//! - `slot-dyn`: 基は `slot` と同じだが、位置が定数でないか領域からはみ出す。
//! - `buf`: 基が欄・記憶・引数で、位置が定数でない (Buf の要素)。型は区域で見られるが、範囲は Buf の長さの不変条件 (前提) に頼る。
//! - `opaque`: 型の分からない Ptr (確保の戻り値・呼び出しの結果・整数からの変換・null・合流で基が食い違うもの)。区域 0 に残る。
//!
//! 「区域の表で型と範囲まで検算になる形」は `slot`・`field`・`param`、ほかは「ならない形」(tests/mem_stats.py が割合を出す)。
//! 命令は MemLoad (`load`)・MemStore (`store`)・PtrAdd (`ptradd`) と、番地を参照に変える bitcast (`toref`。Vec の要素の読み書きは
//! `bitcast.mutref<T>.ptr` の後の load・store で出るので、型つきの Ptr で区域を照らす所に数える)。

use std::collections::{BTreeMap, HashMap};

use crate::kir::{size_of, AggDef, Func, Op, Term, Ty, VId};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Base {
    Slot(u32),
    Field,
    Param,
    Opaque,
}

/// 値の基と、基からの定数の位置 (`None` は定数でない)。
type St = (Base, Option<u64>);

fn join(a: St, b: St) -> St {
    if a.0 != b.0 {
        return (Base::Opaque, None);
    }
    (a.0, if a.1 == b.1 { a.1 } else { None })
}

fn classify(s: St, extra: u64, width: u64) -> &'static str {
    match s {
        (Base::Slot(n), Some(o)) if o.saturating_add(extra + width) <= n as u64 => "slot",
        (Base::Slot(_), _) => "slot-dyn",
        (Base::Field, Some(_)) => "field",
        (Base::Param, Some(_)) => "param",
        (Base::Field | Base::Param, None) => "buf",
        (Base::Opaque, _) => "opaque",
    }
}

/// 関数 `f` の (`load`|`store`|`ptradd`, 分類) ごとの命令の数。
pub fn count(f: &Func, aggs: &[AggDef]) -> BTreeMap<(&'static str, &'static str), usize> {
    let consts: HashMap<VId, u64> = f.blocks.iter().flat_map(|b| &b.insts).filter_map(|i| if let Op::Const(v) = i.op { u64::try_from(v).ok().map(|v| (i.dst, v)) } else { None }).collect();
    // ブロックの引数ごとの、入ってくる値。
    let mut incoming: HashMap<VId, Vec<VId>> = HashMap::new();
    for b in &f.blocks {
        let ts: Vec<&(usize, Vec<VId>)> = match &b.term {
            Term::Br(t) => vec![t],
            Term::BrIf(_, t, e) => vec![t, e],
            _ => vec![],
        };
        for (bi, args) in ts {
            for (p, a) in f.blocks[*bi].params.iter().zip(args) {
                incoming.entry(p.0).or_default().push(*a);
            }
        }
    }
    let mut st: HashMap<VId, St> = f.blocks[0].params.iter().map(|p| (p.0, (Base::Param, Some(0)))).collect();
    // 合流の輪があるので、値の状態が上がらなくなるまで回す (基は Opaque へ、位置は None へ一方向にだけ動く)。
    loop {
        let mut changed = false;
        let mut set = |st: &mut HashMap<VId, St>, v: VId, s: St| {
            let n = st.get(&v).map_or(s, |&o| join(o, s));
            if st.get(&v) != Some(&n) {
                st.insert(v, n);
                changed = true;
            }
        };
        for (bi, b) in f.blocks.iter().enumerate() {
            if bi > 0 {
                for p in b.params.iter().filter(|p| p.1 == Ty::Ptr(0)) {
                    for a in incoming.get(&p.0).into_iter().flatten() {
                        if let Some(&s) = st.get(a) {
                            set(&mut st, p.0, s);
                        }
                    }
                }
            }
            for i in b.insts.iter().filter(|i| i.ty == Ty::Ptr(0)) {
                let s = match &i.op {
                    Op::FrameBytes { size } | Op::GlobalBytes { size, .. } => (Base::Slot(*size), Some(0)),
                    Op::StaticBytes(v) => (Base::Slot(v.len() as u32), Some(0)),
                    Op::Bitcast { src: Ty::Ref(_, pt), .. } => (Base::Slot(size_of(aggs, pt.ty())), Some(0)),
                    Op::PtrAdd { p, off } => match st.get(p) {
                        Some(&(base, o)) => (base, o.zip(consts.get(off)).map(|(a, b)| a.saturating_add(*b))),
                        None => continue,
                    },
                    Op::Field { .. } | Op::Payload(_) | Op::MemLoad { .. } => (Base::Field, Some(0)),
                    _ => (Base::Opaque, Some(0)),
                };
                set(&mut st, i.dst, s);
            }
        }
        if !changed {
            break;
        }
    }
    let get = |v: &VId| st.get(v).copied().unwrap_or((Base::Opaque, None));
    let mut out = BTreeMap::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        let k = match &i.op {
            Op::MemLoad { p, off } => ("load", classify(get(p), *off as u64, size_of(aggs, i.ty) as u64)),
            Op::MemStore { ty, p, off, .. } => ("store", classify(get(p), *off as u64, size_of(aggs, *ty) as u64)),
            Op::PtrAdd { .. } => ("ptradd", classify(get(&i.dst), 0, 0)),
            Op::Bitcast { src: Ty::Ptr(_), a } => match i.ty {
                Ty::Ref(_, pt) => ("toref", classify(get(a), 0, size_of(aggs, pt.ty()) as u64)),
                _ => continue,
            },
            _ => continue,
        };
        *out.entry(k).or_insert(0) += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(body: &str) -> Vec<(&'static str, &'static str, usize)> {
        let text = format!("kir 2\n\nfn t.m key=t.m uses=[alloc] panics=may stack=- ret=unit\n{}end t.m\n", body);
        let m = crate::kir::parse_module(&text).unwrap();
        count(&m.funcs[0], &m.aggs).into_iter().map(|((a, b), n)| (a, b, n)).collect()
    }

    #[test]
    fn bases_are_classified() {
        let c = counts(
            "  b0(%0: ptr, %1: usize):
    %2: ptr = frame.bytes 16
    %3: u64 = const.u64 1
    %4: unit = mem.store.u64 %2 +8, %3
    %5: unit = mem.store.u64 %2 +12, %3
    %6: ptr = ptr.add %2, %1
    %7: u64 = mem.load.u64 %0 +8
    %8: ptr = mem.load.ptr %0 +0
    %9: ptr = ptr.add %8, %1
    %10: u8 = mem.load.u8 %9 +0
    %11: ptr = heap.alloc %1
    %12: unit = mem.store.u64 %11 +0, %3
    %13: ptr = ptr.add %0, %1
    %14: mutref<u64> = bitcast.mutref<u64>.ptr %9
    ret %4
",
        );
        // +12 から 8 バイトは 16 バイトの枠をはみ出す。
        assert_eq!(
            c,
            vec![("load", "buf", 1), ("load", "param", 2), ("ptradd", "buf", 2), ("ptradd", "slot-dyn", 1), ("store", "opaque", 1), ("store", "slot", 1), ("store", "slot-dyn", 1), ("toref", "buf", 1)]
        );
    }

    #[test]
    fn loop_params_follow_the_base() {
        // ループの合流で同じ枠を回る番地は基を保ち (位置は定数でなくなる)、基の食い違う合流は opaque。
        let c = counts(
            "  b0(%0: ptr, %1: bool):
    %2: ptr = frame.bytes 8
    %3: usize = const.usize 1
    %4: ptr = heap.alloc %3
    br b1(%2, %0)
  b1(%5: ptr, %6: ptr):
    %7: u8 = mem.load.u8 %5 +0
    %8: u8 = mem.load.u8 %6 +0
    %9: ptr = ptr.add %5, %3
    br_if %1, b1(%9, %4), b2()
  b2():
    %10: unit = const.unit ()
    ret %10
",
        );
        assert_eq!(c, vec![("load", "opaque", 1), ("load", "slot-dyn", 1), ("ptradd", "slot-dyn", 1)]);
    }
}
