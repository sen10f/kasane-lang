//! レジスタ型バイトコード VM (設計_KIR.md 4 章)。`ksn run` / `ksn test` の既定の実行系。
//!
//! - `bc.rs`: 命令とスロット、`compile.rs`: KIR → バイトコード、`run.rs`: 実行ループと明示フレーム。
//! - 入口から届く関数のどれかが KIR に下ろせない (または VM が扱えない命令を含む) ときは、実行を始める前に理由を返す。
//!   呼び出し側 (`cli.rs`) は、既定ではその理由を stderr に出して木走査へ退避し、`--engine=vm` では退避せずに失敗する。

pub mod arena;
pub mod bc;
pub mod cabi;
pub mod compile;
pub mod reload;
pub mod run;

use crate::kir::Ty;
use crate::kir_exec::Outcome;
use crate::kir_lower::{self, Lowered};
use crate::program::Program;

/// `KSN_TIMING=1` のとき、直前の `tick` からの経過を stderr に出す (起動時間の内訳の計測用)。
pub fn tick(label: &str) {
    use std::sync::Mutex;
    use std::time::Instant;
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if std::env::var_os("KSN_TIMING").is_none() {
        return;
    }
    let now = Instant::now();
    let mut g = LAST.lock().unwrap();
    if let Some(t) = *g {
        eprintln!("[timing] {:<12} {:>7.2} ms", label, (now - t).as_secs_f64() * 1000.0);
    }
    *g = Some(now);
}

/// 入口 `entry` が下ろせなかった理由 (`呼び先 X が未対応` の鎖をたどった根の理由)。
fn root_reason(lo: &Lowered, entry: &str) -> String {
    let mut key = entry.to_string();
    let mut why = String::from("理由不明");
    for _ in 0..64 {
        let Some((_, w)) = lo.unsupported.iter().find(|(k, _)| *k == key) else { break };
        why = format!("{}: {}", key, w);
        match w.strip_prefix("呼び先 ").and_then(|r| r.strip_suffix(" が未対応")) {
            Some(next) => key = next.to_string(),
            None => break,
        }
    }
    format!("{} を KIR に下ろせない ({})", entry, why)
}

/// 入口 `entry` から届く関数を KIR に下ろしてバイトコードにする。
fn prepare(lo: &Lowered, entry: &str) -> Result<bc::Prog, String> {
    prepare_roots(lo, entry, &[])
}

/// `prepare` に、入口から呼ばれない根 (デバッガの式から呼ぶ関数) を足したもの。
fn prepare_roots(lo: &Lowered, entry: &str, extra: &[&str]) -> Result<bc::Prog, String> {
    if lo.module.find(entry).is_none() {
        return Err(root_reason(&lo, entry));
    }
    let mut roots = vec![entry, kir_lower::debug::ENTRY_DEBUG];
    roots.extend(extra.iter().copied().filter(|k| lo.module.find(k).is_some()));
    let m = lo.module.reachable_from(&roots);
    tick("reachable");
    let errs: Vec<_> = crate::kir::verify_module(&m).into_iter().filter(|e| !(kir_lower::skip_borrow_verify() && e.1.contains(crate::kverify::borrow::BORROW_MARK))).collect();
    tick("verify");
    if let Some(e) = errs.first() {
        return Err(format!("KIR の検査に失敗: {} {}", e.0, e.1));
    }
    let r = compile::compile(&m, &lo.lines);
    tick("compile");
    // `KSN_VM_DUMP=<部分文字列>`: 鍵が一致する関数のバイトコードを stderr に出す (調査用)。
    if let (Ok(p), Ok(filter)) = (&r, std::env::var("KSN_VM_DUMP")) {
        for f in p.funcs.iter().filter(|f| f.key.contains(&filter)) {
            eprintln!("== {} (nslots {}, ret_w {})", f.key, f.nslots, f.ret_w);
            for (i, ins) in f.code.iter().enumerate() {
                eprintln!("{:4} {:?}", i, ins);
            }
        }
    }
    r
}

/// `ksn run --engine=vm`: 入口を VM で実行して終了コードを返す。実行を始める前に分かる理由 (下ろせない・VM が扱えない) は `Err`。
pub fn run_entry(prog: &Program, user: &[usize], entry: &str, args: &[String], watch: Option<Box<dyn FnOnce() -> reload::Reload + '_>>) -> Result<i32, String> {
    if let Some(r) = unsafe_reason(prog, &|n| n == entry) {
        return Err(r.into());
    }
    let lo = kir_lower::lower_program_lazy(prog, user, entry);
    tick("lower");
    // 隠しの切り替え (feature `test-hooks` だけ。配布では効かない): `KSN_REF_ENGINE=kir_exec` で VM ではなく参照実行器 kir_exec で走らせる
    // (信頼の変換 5.6: 適合試験・差分の網の基準。`ksn run --engine=vm` の出力・終了コードの形は VM と同じ)。
    if cfg!(feature = "test-hooks") && std::env::var("KSN_REF_ENGINE").is_ok_and(|v| v == "kir_exec") {
        return run_ref(&lo, entry, args);
    }
    let bc = prepare(&lo, entry)?;
    // 戻り値の型は付け替え後の型表 (`bc.aggs`) の添字で読む。`lo.module` の型は型表を縮める前の添字なので使えない。
    let ret = bc.by_key.get(entry).map(|&i| bc.funcs[i as usize].ret);
    let mut vm = run::Vm::new(&bc);
    vm.args = args.to_vec();
    vm.panic_buf = Some(vec![]);
    vm.hook = watch.map(|mk| mk());
    tick("vm-start");
    let out = vm.run(entry, &[]);
    tick("vm-run");
    Ok(match out {
        Ok(Outcome::Value(_)) => match ret {
            // 入口が `Err(e)` を返したら、stderr に `Error: <e の Debug 表示>` を出して終了コード 1 (木走査の `run_entry` と同じ)。
            Some(Ty::Res(_, e)) if vm.result.first().copied().unwrap_or(0) != 0 => {
                // 表示 (`eprint`) は `panic_buf` にためて、`diag` の上限つきで `Error: ` の 1 行にする。
                let n = bc::slots_of(&bc.aggs, e.ty()) as usize;
                let payload: Vec<u64> = vm.result[1..1 + n].to_vec();
                vm.panic_buf = Some(vec![]);
                let shown = vm.run(kir_lower::debug::ENTRY_DEBUG, &payload);
                vm.flush();
                crate::diag::report("Error", &vm.panic_buf.take().unwrap_or_default());
                if !matches!(shown, Ok(Outcome::Value(_))) {
                    eprintln!("ksn: vm: 入口の Err の表示に失敗した: {:?}", shown);
                }
                1
            }
            _ => 0,
        },
        Ok(Outcome::Panic(m)) => {
            vm.flush();
            crate::diag::report("panic", m.as_bytes());
            // `KSN_PANIC_LOC=1`: panic の位置を、デバッガ (`ksn debug` の `stopped: panic`) と同じ形で添える。
            if std::env::var_os("KSN_PANIC_LOC").is_some() {
                if let Some(loc) = vm.panic_location() {
                    eprintln!("  {}", loc);
                }
            }
            101
        }
        Ok(Outcome::Abort) => {
            vm.flush();
            crate::diag::report_buffered(&vm.panic_buf.take().unwrap_or_default());
            if std::env::var_os("KSN_PANIC_LOC").is_some() {
                if let Some(loc) = vm.panic_location() {
                    eprintln!("  {}", loc);
                }
            }
            101
        }
        Ok(Outcome::Exit(c)) => {
            vm.flush();
            c
        }
        Ok(Outcome::StackOverflow) => {
            vm.flush();
            eprintln!("stack overflow");
            102
        }
        Err(e) => {
            vm.flush();
            eprintln!("ksn: vm: 内部エラー: {}", e);
            3
        }
    })
}

/// `run_entry` の kir_exec 版 (`KSN_REF_ENGINE=kir_exec`)。終了コードと stdout・stderr の形は VM と同じにする。
fn run_ref(lo: &Lowered, entry: &str, args: &[String]) -> Result<i32, String> {
    if lo.module.find(entry).is_none() {
        return Err(root_reason(lo, entry));
    }
    let m = lo.module.reachable_from(&[entry, kir_lower::debug::ENTRY_DEBUG]);
    if let Some(e) = crate::kir::verify_module(&m).iter().find(|e| !(kir_lower::skip_borrow_verify() && e.1.contains(crate::kverify::borrow::BORROW_MARK))) {
        return Err(format!("KIR の検査に失敗: {} {}", e.0, e.1));
    }
    *crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()) = Some(vec![]);
    *crate::kir_exec::PROG_ARGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(args.to_vec());
    let out = crate::kir_exec::run_main(&m, entry);
    let buffered = crate::kir_exec::PANIC_BUF.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    Ok(match out {
        Ok(crate::kir_exec::Outcome::Value(_)) => 0,
        Ok(crate::kir_exec::Outcome::Panic(m)) => {
            crate::diag::report("panic", m.as_bytes());
            101
        }
        Ok(crate::kir_exec::Outcome::Abort) => {
            crate::diag::report_buffered(&buffered);
            101
        }
        Ok(crate::kir_exec::Outcome::Exit(c)) => c,
        Ok(crate::kir_exec::Outcome::StackOverflow) => {
            eprintln!("stack overflow");
            102
        }
        Err(e) => {
            eprintln!("ksn: kir_exec: 内部エラー: {}", e);
            3
        }
    })
}

/// 利用者のコードの `core.ptr.*` の呼び出しの数え上げ (`unsafe_reason` が使う)。
#[derive(Default)]
struct PtrUses {
    /// 型引数のない `cast` / `cast_const`。
    untyped_cast: bool,
    /// 指す先の型を変える `cast::<T, U>` (`T` と `U` が字面で違う) と、そのうち `U` がスカラーでないもの。
    retype_cast: bool,
    retype_agg: bool,
    /// `from_mut` / `from_ref` の結果をそのまま、スカラーへの `cast` に渡している (木走査で番地を引くポインタが残らない)。
    pin_into_cast: bool,
    /// `from_mut` / `from_ref` の呼び出しの場所の数と、そのうち何度も走りうる所 (ループ・閉包の中) にあるか。
    pins: usize,
    pin_repeats: bool,
    /// 呼び出し式の Path の最後の名前 (根の関数が呼ばれているかを見る)。
    called: std::collections::HashSet<String>,
}

fn ptr_uses(v: &crate::parser::V, rep: bool, u: &mut PtrUses) {
    use crate::check::{items, nf, nname, same_v, st, strs, tag, tel};
    use crate::parser::V;
    match v {
        V::Node(n, fs, _, _) => {
            if *n == "Path" {
                if let Some(last) = fs.first().map(strs).and_then(|s| s.last().cloned()) {
                    u.called.insert(last);
                }
            }
            // 型引数は呼び出し式の Path の 2 つ目の成分 (木走査の `ptr_targs` と同じ所を見る)。名前は最後の成分で見る (別名の import も数える)。
            if *n == "Call" {
                if let Some(p @ V::Node("Path", ..)) = fs.first() {
                    let pf = nf(p);
                    let path = strs(&pf[0]);
                    let targs = pf.get(1).map(items).unwrap_or(&[]);
                    // 木走査は、要素型がスカラーのポインタだけ値に型を載せ (`ptr_tag`)、それ以外は番地で覚える。
                    let scalar = |t: &V| tag(t) == "prim" && crate::natives::ptr_tag(&st(tel(t, 1))).is_some();
                    let is_pin = |c: &V| nname(c) == "Call" && nname(&nf(c)[0]) == "Path" && strs(&nf(&nf(c)[0])[0]).last().is_some_and(|l| l == "from_mut" || l == "from_ref");
                    match path.last().map(String::as_str) {
                        Some("cast" | "cast_const") if path.len() > 1 => match targs {
                            [a, b] => {
                                let retype = !same_v(a, b);
                                u.retype_cast |= retype;
                                u.retype_agg |= retype && !scalar(b);
                                u.pin_into_cast |= scalar(b) && fs.get(1).map(items).and_then(|a| a.first()).is_some_and(is_pin);
                            }
                            _ => u.untyped_cast = true,
                        },
                        Some("from_mut" | "from_ref") if path.len() > 1 => {
                            u.pins += 1;
                            u.pin_repeats |= rep;
                        }
                        _ => {}
                    }
                }
            }
            let rep = rep || matches!(*n, "Loop" | "While" | "For" | "Closure");
            fs.iter().for_each(|f| ptr_uses(f, rep, u));
        }
        V::L(xs) => xs.iter().for_each(|x| ptr_uses(x, rep, u)),
        _ => {}
    }
}

/// 利用者 (依存を含む) のコードの生ポインタの使い方のうち、VM が木走査と同じ結果を出せないものの理由。`root` は 1 度だけ
/// 走る入口 (`ksn run` の入口・試験の関数)。
/// - 型引数のない `core.ptr.cast`: 木走査は指す先の型を型引数でしか知らないので panic するが、VM は静的な型で先へ進む。
/// - `from_mut` / `from_ref` のピンが 2 つ以上できうる: 木走査のピンは値ごとに別の写しのバッファ (重ならない) なので、
///   ポインタがどのピンから来たかで検査する。VM は実の番地しか持たず、重なる・隣り合うピン (`a` と `a[1]` など) の
///   どれから来たかを区別できない (`Ins::PtrCheck`)。ピンの場所が 1 つで、入口の中で 1 度だけ走るときだけ VM で走らせる。
/// - ピンと、指す先の型を変える `cast` が両方ある: 木走査は `from_mut` の番地の要素型を番地で覚える (`ptr_elem`) ので、
///   同じ番地を別の型で束縛すると元のポインタの `read` / `add` の幅まで変わる (木走査の不具合。VM とネイティブは静的な型のまま)。
///   ピンの結果をそのままスカラーへの `cast` に渡し、型を変える `cast` の先がどれもスカラーなら、番地で引くポインタが残らないので通す。
fn unsafe_reason(prog: &Program, root: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    let mut all = PtrUses::default();
    let mut pin_def = None;
    for d in prog.defs.iter().filter(|d| !crate::project::is_stdlib_file(&d.file)) {
        let Some(b) = &d.body else { continue };
        let before = all.pins;
        ptr_uses(b, false, &mut all);
        if all.pins > before {
            pin_def = Some(d.name.as_str());
        }
    }
    if all.untyped_cast {
        return Some(UNTYPED_CAST_REASON);
    }
    // 利用者の `extern` (C の関数) を持つパッケージは、この検査の前から VM で走らせている (`examples/ffi` など)。ピンの判定が
    // 分かれたら `Ins::PtrCheck` が内部エラーで止まる (黙って違う結果にはしない)。
    let ext = prog.defs.iter().any(|d| !d.link.is_empty() && !crate::project::is_stdlib_file(&d.file));
    if all.pins == 0 || ext {
        return None;
    }
    let once = pin_def.is_some_and(|n| root(n) && !all.called.contains(n.rsplit('.').next().unwrap_or(n)));
    if all.pins > 1 || all.pin_repeats || !once {
        return Some(PINS_REASON);
    }
    (all.retype_cast && (all.retype_agg || !all.pin_into_cast)).then_some(RETYPE_REASON)
}

const UNTYPED_CAST_REASON: &str = "型引数のない core.ptr.cast は VM が下ろせない (指す先の型が分からず、誤った要素型で読むのを避けて止める。core.ptr.cast[T] と型引数を書く)";
const PINS_REASON: &str = "core.ptr.from_mut / from_ref のピンが 2 つ以上できうるパッケージは VM が下ろせない (VM は番地でしかピンを引けず、重なる・隣り合うピンの検査ができない。ピンを 1 つにする)";
const RETYPE_REASON: &str = "core.ptr.from_mut / from_ref と指す先の型を変える core.ptr.cast を両方持つパッケージは VM が下ろせない (元のポインタの幅が変わり、番地だけでは要素型を引けない)";

/// 全テストを 1 回だけ下ろし、(複数スレッドの実行器を含まなければ) バイトコードも 1 回だけ作る。
pub struct Suite {
    unsafe_pkg: Option<&'static str>,
    lo: Lowered,
    shared: Option<Result<bc::Prog, String>>,
    /// コンパイル直後の確保領域 (試験ごとに戻す。`static` の状態・回収されない確保を持ち越さない)。
    snap: Option<arena::Snapshot>,
}

pub fn lower_tests(prog: &Program, user: &[usize], tests: &[usize]) -> Suite {
    let lo = kir_lower::lower_tests_lazy(prog, user, tests);
    let names: Vec<&str> = tests.iter().map(|&t| prog.defs[t].name.as_str()).filter(|n| lo.module.find(n).is_some()).collect();
    let mut roots = names.clone();
    roots.push(kir_lower::debug::ENTRY_DEBUG);
    let m = lo.module.reachable_from(&roots);
    let special = m.find("ksn.task.mt_begin").is_some() || m.funcs.iter().any(|f| f.key.starts_with("std.net.") && f.key.contains("_async"));
    let mut shared = if names.is_empty() || special || !crate::kir::verify_module(&m).is_empty() { None } else { Some(compile::compile(&m, &lo.lines)) };
    // 試験用: 共有のバイトコードの失敗 (どれかの試験から届く関数を VM が扱えない) を起こす。共有のコンパイルは済ませて
    // 確保領域を使った後で `Err` にするので、試験ごとに作り直す経路の確保領域の扱いを確かめられる。配布ビルドでは効かない。
    if cfg!(any(debug_assertions, feature = "test-hooks")) && std::env::var_os("KSN_TEST_VM_SHARED_FAIL").is_some() && shared.is_some() {
        shared = Some(Err("KSN_TEST_VM_SHARED_FAIL".into()));
    }
    let snap = arena::snapshot();
    let unsafe_pkg = unsafe_reason(prog, &|n| tests.iter().any(|&t| prog.defs[t].name == n));
    Suite { unsafe_pkg, lo, shared, snap }
}

/// `ksn test` (VM): テスト `ti` を VM で実行する。結果は木走査と同じ形 (`None` = 成功、`Some(文言)` = 失敗)。
/// 実行を始める前に分かる理由 (下ろせない・VM が扱えない) だけが `Err(理由)`。実行中の内部エラーは試験の失敗 (`Some`)。
pub fn run_test(prog: &Program, suite: &Suite, ti: usize) -> Result<Option<String>, String> {
    if let Some(r) = suite.unsafe_pkg {
        return Err(r.into());
    }
    let name = prog.defs[ti].name.clone();
    let lo = &suite.lo;
    let own;
    // 共有のバイトコードが作れなかった (どれか 1 つの試験から届く関数が VM で扱えない) ときは、試験ごとに作り直す。
    // 共有の失敗で全試験を木走査へ回すと、その関数に届かない試験まで VM で走らなくなる。
    let (bc, shared) = match &suite.shared {
        Some(Ok(b)) if lo.module.find(&name).is_some() => (b, true),
        _ => {
            own = prepare(lo, &name)?;
            (&own, false)
        }
    };
    // 共有のバイトコードは、写しの後に試験が残した確保だけを捨てる。試験ごとに作ったバイトコードは、文字列リテラル
    // (`StaticBytes`) と `static` (`GlobalBytes`) を写しより上に確保しているので、ここで戻すと消えてしまう。
    // 前の試験の確保は、その試験の終わりに写しへ戻してあるので、この場合は戻さない。
    if shared {
        if let Some(sn) = &suite.snap {
            arena::restore(sn);
        }
    }
    let mut vm = run::Vm::new(bc);
    vm.capture = Some(vec![]);
    let out = vm.run(&name, &[]);
    vm.flush();
    let mut captured = vm.capture.take().unwrap_or_default();
    // 木走査と同じに、試験が書いた stderr はそのまま流し、失敗の理由には最後の `panic: ` 以降だけを使う。
    let mut tail = Vec::new();
    if matches!(out, Ok(Outcome::Abort)) {
        let pat = b"panic: ";
        if let Some(i) = (0..captured.len()).rev().find(|&i| captured[i..].starts_with(pat)) {
            tail = captured.split_off(i);
        } else {
            tail = std::mem::take(&mut captured);
        }
    }
    if !captured.is_empty() {
        let _ = crate::kir_exec::write_fd(2, &captured);
    }
    let captured = tail;
    drop(vm);
    if let Some(sn) = &suite.snap {
        arena::restore(sn);
    }
    Ok(match out {
        Ok(Outcome::Value(_)) => None,
        Ok(Outcome::Panic(m)) => Some(m),
        // `core.check.eq` などは文言を `eprint` で書いてから終わる。書かれた文言 (`panic: ` と末尾の改行を除く) が失敗の理由。
        Ok(Outcome::Abort) => {
            let s = String::from_utf8_lossy(&captured).to_string();
            let s = s.trim_end_matches('\n');
            Some(s.strip_prefix("panic: ").unwrap_or(s).to_string())
        }
        Ok(Outcome::Exit(c)) => Some(format!("exit({})", c)),
        Ok(Outcome::StackOverflow) => {
            eprintln!("stack overflow");
            Some("exit(102)".to_string())
        }
        // 実行を始めた後の内部エラーは試験の失敗にする (`ksn run` の終了コード 3 と同じ扱い)。退避すると木走査が
        // 最初からやり直し、試験の副作用と出力が 2 回起き、VM の不具合も隠れる。
        Err(e) => Some(format!("ksn: vm: 内部エラー: {}", e)),
    })
}

/// `ksn debug` / `ksn test --debug` の対象。
pub enum DebugTarget {
    Entry(String),
    /// テスト (定義の添字)。
    Test(usize),
}

/// `ksn debug` (VM 版): デバッグ用にコンパイルしたバイトコードを、デバッガをつけて走らせる。
pub fn debug(prog: &Program, user: &[usize], target: DebugTarget, args: &[String], json: bool, user_files: std::collections::HashSet<String>, dap: Option<run::dbg::DapSt>) -> Result<i32, String> {
    use std::collections::{BTreeSet, HashMap, HashSet};
    let root = match &target {
        DebugTarget::Entry(e) => e.clone(),
        DebugTarget::Test(ti) => prog.defs[*ti].name.clone(),
    };
    // `ksn run` は木走査と結果が割れうる形を木走査へ退避するが、デバッガは退避先を持たない。VM の意味 (ネイティブと同じ静的な型)
    // で止めて見せ、割れうることだけ知らせる (ピンの判定が割れたら `Ins::PtrCheck` が内部エラーで止まる)。
    if let Some(r) = unsafe_reason(prog, &|n| n == root) {
        eprintln!("ksn: note: debugging with the VM semantics: {}", r);
    }
    kir_lower::set_debug_vars(true);
    compile::set_debug(true);
    let (lo, name) = match &target {
        DebugTarget::Entry(e) => (kir_lower::lower_program_lazy(prog, user, e), e.clone()),
        DebugTarget::Test(ti) => (kir_lower::lower_test_lazy(prog, user, *ti), prog.defs[*ti].name.clone()),
    };
    let pure: HashSet<String> = prog.defs.iter().filter(|d| d.kw == "fn" && crate::debug::debug_callable_def(d)).map(|d| d.name.clone()).collect();
    let roots: Vec<&str> = pure.iter().map(|s| s.as_str()).collect();
    let r = prepare_roots(&lo, &name, &roots);
    kir_lower::set_debug_vars(false);
    compile::set_debug(false);
    let bc = r?;
    let ret = bc.by_key.get(&name).map(|&i| bc.funcs[i as usize].ret);
    let mut d = run::dbg::Dbg::new(json, user_files, pure);
    let is_dap = dap.is_some();
    let stop_entry = dap.as_ref().is_some_and(|x| x.stop_on_entry);
    d.dap = dap;
    let mut code_lines: HashMap<String, BTreeSet<usize>> = HashMap::new();
    for f in &bc.funcs {
        for i in &f.code {
            if let bc::Ins::Line { line, .. } = i {
                code_lines.entry(f.file.clone()).or_default().insert(*line as usize);
            }
        }
    }
    d.code_lines = code_lines;
    for def in prog.defs.iter().filter(|x| matches!(x.kw.as_str(), "fn" | "test") && x.body.is_some()) {
        d.func_at.insert(def.name.clone(), (def.file.clone(), def.line));
    }
    if is_dap {
        if !d.dap_prelude() {
            return Ok(0);
        }
        run::dbg::dap_event("process", serde_json::json!({"name": "ksn", "isLocalProcess": true, "startMethod": "launch"}));
        if stop_entry {
            d.stop_on_entry();
        }
    } else {
        let kind = if matches!(target, DebugTarget::Test(_)) { "test" } else { "entry" };
        d.emit(serde_json::json!({"event": "ready", "target": name, "kind": kind}), format!("ready: {} (commands: break run continue step next finish bt locals print quit)", name));
        match d.prompt_before_run() {
            None => return Ok(0),
            Some(false) => {
                d.emit(serde_json::json!({"event": "terminated", "reason": "quit"}), "quit".into());
                return Ok(0);
            }
            Some(true) => {}
        }
    }
    let last_err = d.last_err.clone();
    let mut vm = run::Vm::new(&bc);
    vm.args = args.to_vec();
    let mut base_hook = run::dbg::flush_json_out(json, is_dap);
    vm.out_hook = Some(Box::new(move |fd, b| {
        if fd == 2 {
            let mut e = last_err.borrow_mut();
            e.clear();
            e.extend_from_slice(b);
        }
        base_hook(fd, b)
    }));
    vm.dbg = Some(Box::new(d));
    let out = vm.run(&name, &[]);
    vm.flush();
    let mut code = 0;
    let mut panic_msg: Option<String> = None;
    let mut err_msg: Option<String> = None;
    let mut quit = false;
    match out {
        Ok(Outcome::Value(_)) => {
            if let Some(Ty::Res(_, e)) = ret {
                if vm.result.first().copied().unwrap_or(0) != 0 {
                    let n = bc::slots_of(&bc.aggs, e.ty()) as usize;
                    let payload: Vec<u64> = vm.result[1..1 + n].to_vec();
                    // `Error:` の表示 (入口の `Err` の Debug 表示) は出力の事件にする。
                    let mut buf: Vec<u8> = vec![];
                    let saved = vm.out_hook.take();
                    vm.capture = Some(vec![]);
                    let _ = vm.run(kir_lower::debug::ENTRY_DEBUG, &payload);
                    vm.flush();
                    if let Some(c) = vm.capture.take() {
                        buf.extend_from_slice(&c);
                    }
                    vm.out_hook = saved;
                    err_msg = Some(String::from_utf8_lossy(&buf).trim_end().to_string());
                    code = 1;
                }
            }
        }
        Ok(Outcome::Panic(m)) => {
            vm.dbg_panic_stop(&m);
            panic_msg = Some(m);
            code = 101;
        }
        Ok(Outcome::Abort) => {
            let m = vm.dbg.as_ref().map(|d| String::from_utf8_lossy(&d.last_err.borrow()).trim_end().to_string()).unwrap_or_default();
            let m = m.strip_prefix("panic: ").unwrap_or(&m).to_string();
            vm.dbg_panic_stop(&m);
            code = 101;
        }
        Ok(Outcome::Exit(c)) => {
            quit = vm.dbg.as_ref().map_or(false, |d| d.quit);
            code = if quit { 0 } else { c };
        }
        Ok(Outcome::StackOverflow) => {
            eprintln!("stack overflow");
            code = 102;
        }
        Err(e) => {
            eprintln!("ksn: vm: 内部エラー: {}", e);
            code = 3;
        }
    }
    let d = vm.dbg.take();
    if let Some(mut d) = d {
        if is_dap {
            d.dap_finished(code, panic_msg, err_msg, quit);
        } else if quit {
            d.emit(serde_json::json!({"event": "terminated", "reason": "quit"}), "quit".into());
        } else {
            if let Some(m) = panic_msg {
                d.emit(serde_json::json!({"event": "output", "stream": "stderr", "text": format!("panic: {}\n", m)}), format!("panic: {}", m));
            }
            if let Some(m) = err_msg {
                let m = m.trim_start_matches("Error: ").to_string();
                d.emit(serde_json::json!({"event": "output", "stream": "stderr", "text": format!("Error: {}\n", m)}), format!("Error: {}", m));
            }
            d.emit(serde_json::json!({"event": "exited", "code": code}), format!("exited with code {}", code));
        }
    }
    Ok(code)
}

/// DAP の状態 (`launch` のあとで `debug` に渡す)。
pub fn run_dap_state(lines1: bool, cols1: bool, stop_on_entry: bool) -> run::dbg::DapSt {
    run::dbg::DapSt::new(lines1, cols1, stop_on_entry)
}
