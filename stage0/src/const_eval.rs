//! `const` / `static` の初期化式の評価 (設計_信頼の変換.md 5.5 の 2・設計_改修計画.md の決定 41。段 5 の D4)。
//!
//! 検査の後・下ろしの前に、利用者の初期化式を実行時と同じ形の関数 `ksn.const.<名前>` に KIR へ下ろし、参照実行器 kir_exec で
//! 的の配置のまま評価する (木走査の評価器は使わない)。依る `const fn` は呼ばれる先だけが下ろされる (閉包)。
//! 手数 (1 つの初期化式あたり 1,000 万の命令) と確保量 (累計 64 MiB) の上限つきで、超えたら E4024 で止める。
//! 評価中の panic・中断も E4024。初期化式から extern・利用者の `unsafe`・`std.process.exit` に届くものは評価せずに E4024 で拒む。
//! スカラー (整数・浮動小数・bool・char) の const・static の値は `Program::const_vals` に置き、下ろしが `Const` 命令にする
//! (`ksn.const.*` の実行時の呼び出しは無くなる。static の初期化の関数 `ksn.static.*` の本体は定数を書くだけになり、検算器が panics never を確かめる)。集成体は評価して panic だけを見る (値は使い場所で式を下ろす従来どおり)。
//! KIR に下ろせない初期化式は評価できず、黙って数える (`LAST_UNCHECKED`。信頼のビルドは証明書の前提に載せる)。

use std::collections::{HashMap, HashSet};

use crate::check::Diag;
use crate::kir::{Module, Op, Ty};
use crate::kir_exec::Outcome;
use crate::program::Program;

/// 1 つの初期化式の手数の上限 (仕様 4.1 の処理系定義の値)。
pub const STEP_LIMIT: u64 = 10_000_000;
/// 1 つの初期化式の確保量 (累計の要求バイト) の上限。
pub const ALLOC_LIMIT: u64 = 64 << 20;

/// 鍵 `fi` の関数から届く所に extern・`std.process.exit`・利用者の `unsafe` があれば、その理由。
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
pub(crate) fn has_unsafe(v: &crate::parser::V) -> bool {
    let mut todo = vec![v];
    while let Some(x) = todo.pop() {
        if crate::check::nname(x) == "Unsafe" {
            return true;
        }
        todo.extend(crate::check::children(x));
    }
    false
}

/// 直前の `eval` の、評価できなかった初期化式の数 (KIR に下ろせない・参照実行器が扱えない)。信頼のビルドの証明書が読む。
pub static LAST_UNCHECKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// static の集成体の評価結果: 葉がスカラーだけの木 (構造体・タプルは欄の順、配列は要素の順)。
#[derive(Clone, Debug, PartialEq)]
pub enum CVal {
    Scalar(i128),
    Agg(Vec<CVal>),
}

/// 集成体 `t` の配置のバイト列 `b` を木にする。スカラー・構造体・タプル・配列だけ (ポインタ・参照・Option・Result・列挙型・`&str` を含めば `None`)。
fn cval(aggs: &[crate::kir::AggDef], t: Ty, b: &[u8]) -> Option<CVal> {
    use crate::kir::{size_of, AggKind};
    let n = size_of(aggs, t) as usize;
    let b = b.get(..n)?;
    match t {
        t if t.is_int() || t.is_float() || t == Ty::Bool => {
            let mut raw = [0u8; 16];
            raw[..n.min(16)].copy_from_slice(&b[..n.min(16)]);
            Some(CVal::Scalar(if t == Ty::Bool { (b[0] != 0) as i128 } else { t.wrap(u128::from_le_bytes(raw) as i128) }))
        }
        Ty::Agg(i) => match &aggs.get(i as usize)?.kind {
            AggKind::Struct(fs) | AggKind::Tuple(fs) => fs.iter().map(|f| cval(aggs, f.ty, b.get(f.off as usize..)?)).collect::<Option<Vec<_>>>().map(CVal::Agg),
            AggKind::Array(et, k) => {
                let es = size_of(aggs, *et) as usize;
                (0..*k as usize).map(|j| cval(aggs, *et, b.get(j * es..)?)).collect::<Option<Vec<_>>>().map(CVal::Agg)
            }
            AggKind::Enum(_) => None,
        },
        _ => None,
    }
}

/// 評価の件数 (隠しの CONSTX の行)。
#[derive(Default, Debug, PartialEq)]
pub struct Stats {
    pub scalar: usize,
    pub agg: usize,
    pub rejected: usize,
    pub unlowered: usize,
    pub failed: usize,
}

fn diag(p: &Program, di: usize, msg: String) -> Diag {
    let d = &p.defs[di];
    Diag { file: d.file.clone(), code: "E4024".into(), fqn: d.name.clone(), line: d.line, col: 0, msg }
}

/// `idx` (定義の添字。循環に入らないもの) の初期化式を kir_exec で評価する。診断と、スカラーの値 (`const` だけ) を返す。
/// `step_limit` は 1 つの初期化式の手数の上限。
pub fn eval(p: &Program, user: &[usize], idx: &[usize], step_limit: u64) -> (Vec<Diag>, HashMap<usize, i128>, HashMap<usize, CVal>) {
    LAST_UNCHECKED.store(0, std::sync::atomic::Ordering::Relaxed);
    let mut vals = HashMap::new();
    let mut aggs = HashMap::new();
    if idx.is_empty() {
        return (vec![], vals, aggs);
    }
    let lo = crate::kir_lower::lower_consts_lazy(p, user, idx);
    let m = &lo.module;
    let keys: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let mut st = Stats::default();
    let mut notes: Vec<String> = vec![];
    let mut out = vec![];
    // kir_exec の panic の文言は stderr に書かずにためる (E4024 の文面に使う)。
    let saved = crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).replace(vec![]);
    for &di in idx {
        let d = &p.defs[di];
        let key = format!("{}{}", crate::kir::CONST_FN, d.name);
        let Some(&fi) = keys.get(key.as_str()) else {
            st.unlowered += 1;
            let why = lo.unsupported.iter().find(|(k, _)| *k == key).map_or("下ろしの理由が無い", |(_, w)| w.as_str());
            notes.push(format!("CONSTX- {} unlowered: {}", d.name, why));
            // 型が大きすぎて下ろせない = 確保量の上限を確実に超える。黙って数えず E4024 で止める (fail-closed)。
            if why.contains("大きすぎる") {
                out.push(diag(p, di, format!("evaluating the initializer of `{}` did not finish: its type is too large to build within {} bytes, the allocation limit of constant evaluation (4.1)", d.name, ALLOC_LIMIT)));
            }
            continue;
        };
        if let Some(why) = outside(p, d.init.as_ref().is_some_and(has_unsafe), m, fi) {
            st.rejected += 1;
            notes.push(format!("CONSTX- {} rejected: {}", d.name, why));
            out.push(diag(p, di, format!("the initializer of `{}` reaches {} (4.1: constant evaluation rejects extern, `unsafe` and `std.process`)", d.name, why)));
            continue;
        }
        let ty = m.funcs[fi].ret;
        let got = crate::kir_exec::run_const(m, &key, step_limit, ALLOC_LIMIT);
        let text = || String::from_utf8_lossy(&crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).replace(vec![]).unwrap_or_default()).trim().to_string();
        let msg = match got {
            Ok(Outcome::Value(x)) => {
                if (ty.is_int() || ty.is_float() || ty == Ty::Bool) {
                    st.scalar += 1;
                    vals.insert(di, x);
                } else {
                    st.agg += 1;
                    if d.kw == "static" {
                        if let Some(c) = crate::kir_exec::take_last_agg().and_then(|(t, b)| cval(&m.aggs, t, &b)) {
                            aggs.insert(di, c);
                        }
                    }
                }
                continue;
            }
            Err(e) if e == crate::kir_exec::STEP_LIMIT_ERR => format!("evaluating the initializer of `{}` did not finish: it exceeded {} evaluation steps, the limit of constant evaluation (4.1)", d.name, step_limit),
            Err(e) if e == crate::kir_exec::ALLOC_LIMIT_ERR => format!("evaluating the initializer of `{}` did not finish: it allocated more than {} bytes, the limit of constant evaluation (4.1)", d.name, ALLOC_LIMIT),
            Ok(Outcome::Panic(m)) => format!("evaluating the initializer of `{}` panics: {} (4.1: a panic during const evaluation is a compile error)", d.name, m),
            Ok(Outcome::Abort) => format!("evaluating the initializer of `{}` panics: {} (4.1: a panic during const evaluation is a compile error)", d.name, text()),
            Ok(Outcome::Exit(c)) => format!("evaluating the initializer of `{}` did not finish: the constant evaluation was interrupted (exit {}) (4.1)", d.name, c),
            Ok(Outcome::StackOverflow) => format!("evaluating the initializer of `{}` did not finish: stack overflow (4.1)", d.name),
            // 参照実行器が Rust で落ちた = 評価の結果を信じられない。黙って数えず E4024 で止める (fail-closed)。
            Err(e) if e.starts_with(crate::kir_exec::INTERNAL_ERR) => format!("evaluating the initializer of `{}` did not finish: internal error of the constant evaluator ({}) (4.1)", d.name, e),
            Err(e) => {
                // 参照実行器が扱えない形。評価できなかったものとして数える (値は使い場所で式を下ろす)。
                st.failed += 1;
                notes.push(format!("CONSTX- {} failed: {}", d.name, e));
                continue;
            }
        };
        out.push(diag(p, di, msg));
    }
    *crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()) = saved;
    LAST_UNCHECKED.store(st.unlowered + st.failed, std::sync::atomic::Ordering::Relaxed);
    if std::env::var_os("KSN_CONST_STATS").is_some_and(|v| !v.is_empty() && v != "0") {
        for n in &notes {
            eprintln!("{}", n);
        }
        eprintln!("CONSTX scalar={} agg={} rejected={} unlowered={} failed={}", st.scalar, st.agg, st.rejected, st.unlowered, st.failed);
    }
    (out, vals, aggs)
}
