//! 段 3 の const の評価の照合 (設計_信頼の変換.md 5.5 の 1・設計_改修計画.md の決定 41)。
//!
//! 検査の後の木走査の評価 (cli.rs の eval_const_inits) が値を出した利用者の `const` / `static` の初期化式を、
//! 実行時と同じ形の関数 `ksn.const.<名前>` に KIR へ下ろして参照実行器 kir_exec で評価し、木走査の値と照らす。
//! 食い違いは処理系の不具合なので E9066 で止める。KIR の検証が CONST_FN・STATIC_FN の呼び出しに panic と効果の
//! 包含の照合を免除しているのは、この照合で値が一致することを前提にする (docs/known-limitations.md)。
//! 照らすのはスカラー (整数・浮動小数・bool・char) だけで、集成体・下ろせない初期化式・extern / unsafe / std.process に
//! 届く初期化式・手数の上限を超えたものは照合の外として数える (隠しの `KSN_CONST_STATS=1` が stderr の CONSTX の行に出す)。
//! 段 5 で木走査の評価を kir_exec の評価に置き換えると、この照合は消える。

use std::collections::{HashMap, HashSet};

use crate::check::Diag;
use crate::kir::{Module, Op, Ty};
use crate::kir_exec::Outcome;
use crate::program::Program;
use crate::value::Val;

/// 木走査の値をスカラーとして読む: (整数のビット列, 浮動小数か)。集成体などは `None`。
fn scalar(v: &Val) -> Option<(i128, bool)> {
    Some(match v {
        Val::Int(x, _) => (*x, false),
        Val::Bool(b) => (*b as i128, false),
        Val::Char(c) => (*c as i128, false),
        Val::Float(f) => (f.to_bits() as i128, true),
        Val::F32(f) => (f.to_bits() as i128, true),
        _ => return None,
    })
}

/// 木走査のスカラー `tree` と kir_exec の値 `got` (型 `ty` の符号化) が同じか。整数は型の幅で比べ、NaN どうしは同じとする。
fn same(ty: Ty, v: &Val, got: i128) -> bool {
    match (ty, v) {
        (Ty::F64, Val::Float(f)) => f64::from_bits(got as u64).to_bits() == f.to_bits() || (f.is_nan() && f64::from_bits(got as u64).is_nan()),
        (Ty::F32, Val::F32(f)) => f32::from_bits(got as u32).to_bits() == f.to_bits() || (f.is_nan() && f32::from_bits(got as u32).is_nan()),
        (Ty::F32, Val::Float(f)) => f32::from_bits(got as u32).to_bits() == (*f as f32).to_bits() || (f.is_nan() && f32::from_bits(got as u32).is_nan()),
        (_, Val::Float(_) | Val::F32(_)) => false,
        _ if ty.is_float() => false,
        _ => {
            let Some((x, _)) = scalar(v) else { return false };
            let bits = if ty == Ty::Bool { 1 } else { ty.bits() };
            let mask: u128 = if bits >= 128 { !0 } else { (1u128 << bits) - 1 };
            ((x ^ got) as u128) & mask == 0
        }
    }
}

/// 鍵 `fi` の関数から届く所に extern・`std.process.exit`・利用者の `unsafe` があれば、その理由 (照合の外)。
/// kir_exec の FFI の経路 (extern_call) とホストのプロセスの操作を、検査のときに走らせないため。
fn outside(p: &Program, init_unsafe: bool, m: &Module, fi: usize) -> Option<String> {
    if init_unsafe {
        return Some("unsafe".into());
    }
    let idx: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let mut seen: HashSet<usize> = HashSet::from([fi]);
    let mut todo = vec![fi];
    while let Some(i) = todo.pop() {
        let f = &m.funcs[i];
        if f.link.is_some() {
            return Some(format!("extern {}", f.key));
        }
        if f.origin == crate::kir::Origin::User && p.funcs.get(&f.fqn).is_some_and(|&di| p.defs[di].body.as_ref().is_some_and(has_unsafe)) {
            return Some(format!("unsafe {}", f.key));
        }
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            match &inst.op {
                Op::Exit { .. } => return Some(format!("std.process {}", f.key)),
                Op::Call { callee, .. } | Op::FnPtr { callee } | Op::FnAddr { callee } => {
                    if let Some(&c) = idx.get(callee.as_str()) {
                        if seen.insert(c) {
                            todo.push(c);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// 式に `unsafe` のブロックがあるか。
fn has_unsafe(v: &crate::parser::V) -> bool {
    let mut todo = vec![v];
    while let Some(x) = todo.pop() {
        if crate::check::nname(x) == "Unsafe" {
            return true;
        }
        todo.extend(crate::check::children(x));
    }
    false
}

/// 直前の `check` の、照合の外の数 (集成体・下ろせない・外へ届く) と、手数の上限で打ち切られた数。信頼のビルドの受理の条件と証明書が読む。
pub static LAST_UNCHECKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static LAST_LIMIT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 照合の件数 (隠しの CONSTX の行)。
#[derive(Default, Debug, PartialEq)]
pub struct Stats {
    pub same: usize,
    pub agg: usize,
    pub outside: usize,
    pub unlowered: usize,
    pub limit: usize,
}

/// `vals` (定義の添字と木走査の値) を kir_exec の評価と照らす。食い違いごとに E9066 を返す。`limit` は 1 つの初期化式の手数の上限。
pub fn check(p: &Program, user: &[usize], vals: &[(usize, Val)], limit: u64) -> Vec<Diag> {
    LAST_UNCHECKED.store(0, std::sync::atomic::Ordering::Relaxed);
    LAST_LIMIT.store(0, std::sync::atomic::Ordering::Relaxed);
    if vals.is_empty() {
        return vec![];
    }
    let idx: Vec<usize> = vals.iter().map(|x| x.0).collect();
    let lo = crate::kir_lower::lower_consts_lazy(p, user, &idx);
    let m = &lo.module;
    let keys: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let mut st = Stats::default();
    let mut notes: Vec<String> = vec![];
    let mut out = vec![];
    // kir_exec の panic の文言は stderr に書かずにためる (照合が食い違ったときだけ文面に使う)。
    let saved = crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).replace(vec![]);
    for (di, v) in vals {
        let d = &p.defs[*di];
        let key = format!("{}{}", crate::kir::CONST_FN, d.name);
        let Some(&fi) = keys.get(key.as_str()) else {
            st.unlowered += 1;
            let why = lo.unsupported.iter().find(|(k, _)| *k == key).map_or("下ろしの理由が無い", |(_, w)| w.as_str());
            notes.push(format!("CONSTX- {} unlowered: {}", d.name, why));
            continue;
        };
        if let Some(why) = outside(p, d.init.as_ref().is_some_and(has_unsafe), m, fi) {
            st.outside += 1;
            notes.push(format!("CONSTX- {} outside: {}", d.name, why));
            continue;
        }
        let ty = m.funcs[fi].ret;
        if scalar(v).is_none() || !(ty.is_int() || ty.is_float() || ty == Ty::Bool) {
            st.agg += 1;
            continue;
        }
        let mut got = crate::kir_exec::run_limited(m, &key, &[], Some(limit));
        // 試験用 (debug または feature `test-hooks` だけ。配布の release では効かない): 値の食い違いを混ぜて E9066 の道を確かめる。
        if cfg!(any(debug_assertions, feature = "test-hooks")) && std::env::var("KSN_TEST_CONST_MISMATCH").is_ok_and(|n| n == d.name) {
            if let Ok(Outcome::Value(x)) = got {
                got = Ok(Outcome::Value(x ^ 1));
            }
        }
        let text = || String::from_utf8_lossy(&crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).replace(vec![]).unwrap_or_default()).trim().to_string();
        let kir = match got {
            Ok(Outcome::Value(x)) if same(ty, v, x) => {
                st.same += 1;
                continue;
            }
            Err(e) if e == crate::kir_exec::STEP_LIMIT_ERR => {
                st.limit += 1;
                notes.push(format!("CONSTX- {} limit", d.name));
                continue;
            }
            Ok(Outcome::Value(x)) => format!("the value bits {:#x}", x),
            Ok(Outcome::Panic(msg)) => format!("a panic ({})", msg),
            Ok(Outcome::Abort) => format!("a panic ({})", text()),
            Ok(Outcome::Exit(c)) => format!("an exit ({})", c),
            Ok(Outcome::StackOverflow) => "a stack overflow".to_string(),
            Err(e) => format!("an error of the reference executor ({})", e),
        };
        let (bits, _) = scalar(v).expect("上でスカラーと確かめた");
        out.push(Diag {
            file: d.file.clone(),
            code: "E9066".into(),
            fqn: d.name.clone(),
            line: d.line,
            col: 0,
            msg: format!(
                "internal error: the initializer of `{}` evaluates to the value bits {:#x} in the constant evaluator but to {} in KIR (`{}` run by kir_exec, type {}). This is a bug in ksn, not in your code; please report it with this message",
                d.name,
                bits,
                kir,
                key,
                ty.name()
            ),
        });
    }
    *crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()) = saved;
    LAST_UNCHECKED.store(st.agg + st.outside + st.unlowered, std::sync::atomic::Ordering::Relaxed);
    LAST_LIMIT.store(st.limit, std::sync::atomic::Ordering::Relaxed);
    if std::env::var_os("KSN_CONST_STATS").is_some_and(|v| !v.is_empty() && v != "0") {
        for n in &notes {
            eprintln!("{}", n);
        }
        eprintln!("CONSTX same={} mismatch={} agg={} outside={} unlowered={} limit={}", st.same, out.len(), st.agg, st.outside, st.unlowered, st.limit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 整数は型の幅で比べる (符号つきの負の値と、ビット列で持つ u128 の大きい値)。
    #[test]
    fn ints_compare_by_the_width_of_the_type() {
        assert!(same(Ty::I8, &Val::Int(-1, None), -1));
        assert!(same(Ty::U8, &Val::Int(255, None), 255));
        assert!(same(Ty::U128, &Val::Int(-1, None), u128::MAX as i128));
        assert!(!same(Ty::I32, &Val::Int(3, None), 4));
        assert!(same(Ty::Bool, &Val::Bool(true), 1));
        assert!(!same(Ty::Bool, &Val::Bool(false), 1));
        assert!(same(Ty::U32, &Val::Char('a'), 97));
    }

    /// 浮動小数はビット列で比べ、NaN どうしは同じ。整数の型と浮動小数の値は食い違い。
    #[test]
    fn floats_compare_by_bits() {
        assert!(same(Ty::F64, &Val::Float(1.5), 1.5f64.to_bits() as i128));
        assert!(!same(Ty::F64, &Val::Float(1.5), 2.5f64.to_bits() as i128));
        assert!(same(Ty::F64, &Val::Float(f64::NAN), f64::NAN.to_bits() as i128));
        assert!(same(Ty::F32, &Val::F32(0.25), 0.25f32.to_bits() as i128));
        assert!(!same(Ty::I64, &Val::Float(1.0), 1));
    }
}
