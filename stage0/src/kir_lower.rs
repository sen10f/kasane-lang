//! 型表付きの AST から KIR を作る (設計_KIR.md 2 章、段階 1 の下ろし)。
//!
//! 入力は推論済みの `Program` と、`TypeCk` の型表 (式 ID → 型、第 9 章)。型表の型だけを使い、
//! 型を推測しない。対象外の構文・型・呼び出しに出会った関数は理由を付けて「未対応」にし、
//! その関数を呼ぶ関数も (呼び先が無くなるので) 未対応にする。
//!
//! 変数は「スロット」で持つ。スロットは現在の値 (`VId`) と型を持ち、ブロックをまたぐ変化
//! (代入) は、合流点・ループの先頭・脱出先のブロック引数で渡す。代入される変数の集合は
//! 構文から求め、その集合だけを引数にする。

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::check::{is_nil, items, nf, nlineno as nline, nname, st, strs};
use crate::kir::{self, Aop, Block, BoolOp, Cc, Func, Inst, Mode, Module, Op, Pointee, Term, Ty, VId};
use crate::kir_suspend;
use crate::parser::{nid, V};
use crate::program::{Def, Program, Target as Tgt};
use crate::types::{from_v, ExprTy, Ty as Src, TypeCk};

/// 数値の下ろし (浮動小数・128 ビット・ビット演算・数値のメソッド)。子モジュールとして `Lw` の非公開の関数を使う。
#[path = "kir_lower_scalar.rs"]
mod scalar;
#[path = "kir_lower_refs.rs"]
mod refs;
use refs::RefCx;
// `unsafe` ブロック、`extern` の呼び出し、`core.ptr.*` の下ろし。
#[path = "kir_lower_ffi.rs"]
mod ffi_lower;
pub(crate) use ffi_lower::{CHECK_READ as PTR_CHECK_READ, CHECK_WRITE as PTR_CHECK_WRITE, PIN as PTR_PIN};
// 組み込みの Option / Result の下ろし (子モジュール。親の非公開の項目を使う)。
#[path = "kir_lower_enum.rs"]
mod enum_lower;
// 文字列・バイト列の操作の下ろし (kir_lower_str.rs)。
#[path = "kir_lower_str.rs"]
mod str_lower;
// panic (`core.panic.panic("..")` と `unwrap`) の下ろし (子モジュール)。
#[path = "kir_lower_panic.rs"]
mod panic_lower;
// `core.check.eq` / `core.check.is_true` の下ろし (子モジュール。設計_KIR.md 13.2)。
#[path = "kir_lower_check.rs"]
mod check_lower;
// 利用者の型のメソッド呼び出し (`&mut self` の受け手を含む) の下ろし (子モジュール)。
#[path = "kir_lower_method.rs"]
mod method_lower;
// `std.thread.spawn` / `JoinHandle.join` の下ろし (子モジュール)。
#[path = "kir_lower_thread.rs"]
mod thread_lower;
// `std.task` (`block_on` / `spawn_local` / `yield_now` / `join_task`) の下ろし (子モジュール、設計_KIR.md 26 章)。
#[path = "kir_lower_task.rs"]
mod task_lower;
/// EF11 (unsafe_report::fn_marks): スレッドの入口 `ksn.thr.site.<閉包の鍵>` と、spawn した関数が `ksn.thr.start` の前に書く tag。
pub const THREAD_SITE: &str = thread_lower::SITE;
pub const THREAD_START: &str = thread_lower::TSTART;
pub fn thread_tag(closure_key: &str) -> u64 {
    thread_lower::tag_of(closure_key)
}
#[path = "kir_lower_sync.rs"]
mod sync_lower;
#[path = "kir_lower_static.rs"]
mod static_lower;
#[path = "kir_lower_chan.rs"]
mod chan_lower;
// 型引数付きの関数・メソッドの単相化 (子モジュール)。
#[path = "kir_lower_mono.rs"]
mod mono;
// 配列リテラルの下ろし (子モジュール)。
#[path = "kir_lower_array.rs"]
mod array_lower;
// `Box<T>` と `Box<dyn Tr>` の下ろし (子モジュール。設計_KIR.md 21 章)。
#[path = "kir_lower_dyn.rs"]
mod dyn_lower;

// `derive [Drop]` の再帰する型の解放の補助関数 (子モジュール)。
#[path = "kir_lower_drop.rs"]
mod drop_lower;

// コレクション・文字列・クロージャの下ろし (子モジュール。`Lw` の非公開の項目を使う)。
#[path = "kir_lower_iter.rs"]
mod iter_lower;
#[path = "kir_lower_fb.rs"]
mod fb;
#[path = "kir_lower_strord.rs"]
mod strord;
#[path = "kir_lower_coll.rs"]
mod coll;
#[path = "kir_lower_for.rs"]
mod for_lower;
#[path = "kir_lower_own.rs"]
mod own;
#[path = "kir_lower_buf.rs"]
mod buf;
#[path = "kir_lower_ext.rs"]
mod ext;
use coll::CollCx;

// `std.net` (TCP) の下ろし (設計_KIR.md 12 章)。
#[path = "kir_lower_net.rs"]
mod net_lower;
use net_lower::{is_net_ty, net_call, net_free_call, net_method};

// `std.fs` (ファイル) の下ろし (設計_KIR.md 12 章)。
#[path = "kir_lower_fs.rs"]
mod fs_lower;
use fs_lower::{is_fs_ty, fs_call, fs_method, std_stream_call};
use crate::fs_beneath::fs_os_name;
#[path = "kir_lower_proc.rs"]
mod proc_lower;
use proc_lower::{is_proc_ty, proc_call, proc_method};

// `std.env` (引数・環境変数) の下ろし。
#[path = "kir_lower_env.rs"]
mod env_lower;
use env_lower::env_call;

type LR<T> = Result<T, String>;

// 集成体 (構造体・タプル・列挙型) の下ろし。子モジュールなので、この file の非公開の部品を使う。
#[path = "kir_lower_agg.rs"]
pub(crate) mod agg;

// `derive [Debug]` の表示の関数 (入口の `main` の `Err` の表示に使う。設計_KIR.md 12.3)。
#[path = "kir_debug.rs"]
pub mod debug;

/// 下ろしの結果: 対象になった関数と、未対応の関数 (鍵, 理由)。
/// 隠しの切り替え (試験用。debug か feature `test-hooks` のときだけ): `KSN_SKIP_BORROW_VERIFY` のとき、検算器の借用の検算 (所有の注記) の拒否を外す。
/// 前段の借用診断を `KSN_SKIP_BORROW_DIAGS` で外した穴の形を実行時の検査 (解放済みの値の読み) で確かめる試験が、検算器に先に止められないため。
pub fn skip_borrow_verify() -> bool {
    cfg!(any(debug_assertions, feature = "test-hooks")) && std::env::var_os("KSN_SKIP_BORROW_VERIFY").is_some()
}

pub struct Lowered {
    pub module: Module,
    /// 検算器の借用の検算 (`kverify::borrow`) が拒んだ関数 (鍵, 理由)。関数は落とさない (`module` に残る)。
    pub borrow_rejects: Vec<(String, String)>,
    pub unsupported: Vec<(String, String)>,
    /// 関数の鍵 → 命令ごとの行 (VM の行表の元。設計_KIR.md 7 章 13)。下ろした関数だけ (合成した補助関数にはない)。
    pub lines: HashMap<String, FnLines>,
}

/// 1 つの関数の行の対応: ソースのファイルと、値番号 (命令の結果) → その命令を作った式の行 (0 は不明)。
#[derive(Clone, Debug, Default)]
pub struct FnLines {
    pub file: String,
    pub lines: Vec<u32>,
    /// デバッガ用: 局所変数の束縛・再束縛・スコープの終わりの記録 (`set_debug_vars(true)` のときだけ)。
    pub evs: Vec<DbgEv>,
    /// デバッガ用: 文が始まる行 → 桁 (1 始まり。構文木の位置から。`DAP` の `column` を字下げの近似にしないため)。
    pub cols: Vec<(u32, u32)>,
    /// suspend の変換で足した値 → 元の値 (中断点の呼び出し)。足した命令の行と、履歴の時刻を元の呼び出しに合わせる。
    pub alias: HashMap<VId, VId>,
}

/// 局所変数の履歴の 1 件。`at` は記録した時点の値の数 (命令の値番号がこれ以上なら、この記録が効いている)。
#[derive(Clone, Debug)]
pub struct DbgEv {
    pub bid: u32,
    pub name: String,
    pub vid: VId,
    pub ty: Ty,
    /// スタックスロット (`vid` は番地で、値はそこにある)。
    pub mem: bool,
    pub kill: bool,
    pub at: u32,
    /// 下ろし側のスロット番号 (関数の終わりに `elem` を引く)。
    pub slot: usize,
    /// `Vec<T>` の局所なら要素の型 `T` (ヘッダの `ptr` は型を持たないので、デバッガが中身を読むために残す)。
    pub elem: Option<Ty>,
    /// 状態機械の `poll` のブロック番号 (その中でだけ効く。`vid` はそのブロック内の値)。通常の関数は `None`。
    pub blk: Option<u32>,
}

/// 関数 `key` の行の対応と局所変数の履歴を、終わりに `Lowered::lines` へ移す表へ置く (クロージャの本体の関数も同じ)。
pub(super) fn record_lines(key: &str, file: &str, lines: Vec<u32>, mut evs: Vec<DbgEv>, cols: Vec<(u32, u32)>, kinds: &BTreeMap<usize, coll::Kind>) {
    for e in evs.iter_mut().filter(|e| !e.kill) {
        if let Some(coll::Kind::Vec(Some(t))) = kinds.get(&e.slot) {
            e.elem = Some(*t);
        }
    }
    LINES.with(|l| {
        l.borrow_mut().insert(key.to_string(), FnLines { file: file.to_string(), lines, evs, cols, alias: HashMap::new() });
    });
}

/// suspend の変換 (`kir_suspend`) が作った `poll` へ、元の関数 `orig` の行と局所変数の表を引き継ぐ。
/// 元の値番号はそのまま残る (足した命令だけ `alias` で中断点の呼び出しの行へ寄せる) ので、行表は写すだけでよい。
/// 局所変数は、ブロックごとに値が改名される (辺の引数) ので、各ブロックで見える名前を、そのブロックでの値へ写して `blk` を付ける
/// (そのブロックで作られた値か、受け取った値だけ。受け取らない = 以後使わない変数は出さない)。
/// 中断する関数は元の鍵が包みになるが、包みは値番号が重ならず行も持たないので、元の表はそのまま残す (変換は再試行で繰り返される)。
pub(crate) fn carry_lines(orig: &str, poll: &Func, rn: &[HashMap<VId, VId>], alias: &[(VId, VId)], norig: VId) {
    LINES.with(|l| {
        let mut l = l.borrow_mut();
        let Some(o) = l.get(orig).cloned() else { return };
        let mut p = o.clone();
        p.alias = alias.iter().copied().collect();
        p.evs = vec![];
        let line_of = |v: VId| -> u32 {
            let v = p.alias.get(&v).copied().unwrap_or(v);
            if v < norig { o.lines.get(v as usize).copied().unwrap_or(0) } else { 0 }
        };
        for (k, b) in poll.blocks.iter().enumerate() {
            if !b.insts.iter().any(|i| line_of(i.dst) != 0) {
                continue;
            }
            let defined: HashSet<VId> = b.params.iter().map(|x| x.0).chain(b.insts.iter().map(|i| i.dst)).collect();
            for e in &o.evs {
                let mut e = e.clone();
                if !e.kill {
                    if defined.contains(&e.vid) && e.vid < norig {
                        // このブロックで作られた値 (改名されない)
                    } else if let Some(&nv) = rn.get(k).and_then(|m| m.get(&e.vid)) {
                        e.vid = nv;
                    } else {
                        continue;
                    }
                }
                e.blk = Some(k as u32);
                p.evs.push(e);
            }
        }
        l.insert(format!("{}.poll", orig), p);
    });
}

thread_local! {
    static BORROW_REJ: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    static DBG_VARS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 局所変数の履歴を `FnLines::evs` に記録するか (`ksn debug` の VM だけ)。
pub fn set_debug_vars(on: bool) {
    DBG_VARS.with(|c| c.set(on));
}

thread_local! {
    /// `lower_defs` の間に下ろした関数の行の対応 (終わりに `Lowered::lines` へ移す)。
    static LINES: RefCell<HashMap<String, FnLines>> = RefCell::new(HashMap::new());
    /// `lower_defs` の間に作った生成の補助の鍵 (終わりに `Module::gen` へ移す。F3c)。
    static GEN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// `lower_defs` の間に下ろした総称の関数のインスタンスの鍵 → 効果の実引数 (終わりに `Module::decls` の `inst` へ移す。EF12)。
    static INST_ARGS: RefCell<HashMap<String, Vec<(String, String)>>> = RefCell::new(HashMap::new());
}

/// 総称の関数 `d` のインスタンス `key` の効果の実引数を記録する。uses の変数は `uses` (変数 → 当てはめた効果名) から引き、
/// 無い変数は空 (下ろしが消した)。panics の変数は `may` か `never` (インスタンスの may_panic)。
pub(super) fn note_inst(d: &Def, key: &str, uses: &HashMap<String, Vec<String>>, may: bool) {
    let args = d
        .generics
        .iter()
        .filter_map(|(k, n, _)| match k.as_str() {
            "uses" => Some((n.clone(), kir::norm_uses(uses.get(n).map_or(&[][..], |v| v.as_slice())).join(","))),
            "panics" => Some((n.clone(), if may { "may" } else { "never" }.to_string())),
            _ => None,
        })
        .collect();
    INST_ARGS.with(|m| m.borrow_mut().insert(key.to_string(), args));
}

fn is_pub(d: &Def) -> bool {
    d.header.split_whitespace().last() == Some("pub")
}

/// `panics never` の関数の契約 (`pre` / `post`) を KIR の表にする。検算器 (K12) が呼ぶ直前の `pre` と return の `post` を確かめ直す。
fn contracts_of(p: &Program, m: &Module) -> Vec<kir::Contract> {
    let mut out: Vec<kir::Contract> = vec![];
    for d in &p.defs {
        if d.kw != "fn" || d.body.is_none() || (d.pre.is_empty() && d.post.is_empty()) || d.panics.as_deref() != Some("never") {
            continue;
        }
        if !m.funcs.iter().any(|f| f.key == d.name) || out.iter().any(|c| c.key == d.name) {
            continue;
        }
        let names: Vec<String> = d.params.iter().map(|(p, _)| p.clone()).collect();
        out.push(kir::Contract { key: d.name.clone(), pre: d.pre.iter().map(|t| t.to_kir(&names)).collect(), post: d.post.iter().map(|t| t.to_kir(&names)).collect() });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// 総称の pub の関数の宣言 (EF12)。利用者・依存の関数はインスタンスが無くても置き、標準ライブラリの関数はインスタンスのあるものだけ。
fn decls_of(p: &Program, m: &Module) -> Vec<kir::Decl> {
    let mut out: Vec<kir::Decl> = vec![];
    let mut seen: HashSet<&str> = HashSet::new();
    for d in &p.defs {
        if d.kw != "fn" || d.body.is_none() || !is_pub(d) || !d.generics.iter().any(|g| g.0 != "life") || !seen.insert(d.name.as_str()) {
            continue;
        }
        let insts: Vec<(String, Vec<(String, String)>)> = m
            .funcs
            .iter()
            .filter(|f| f.fqn == d.name && f.origin != kir::Origin::Rt)
            .map(|f| (f.key.clone(), INST_ARGS.with(|a| a.borrow().get(&f.key).cloned().unwrap_or_default())))
            .collect();
        if insts.is_empty() && crate::project::is_stdlib_file(&d.file) {
            continue;
        }
        out.push(kir::Decl {
            fqn: d.name.clone(),
            generics: d.generics.iter().filter(|g| g.0 != "life").map(|g| (g.0.clone(), g.1.clone())).collect(),
            uses: kir::norm_uses(&d.uses),
            panics: d.panics.clone().unwrap_or_else(|| "may".into()),
            insts,
        });
    }
    out.sort_by(|a, b| a.fqn.cmp(&b.fqn));
    out
}

/// EF12 (信頼の変換 2.2 の 7 の (b)): verify の後の効果の表 (`kir::effect_table`) を pub の関数ごとにヘッダ (検査器の D5 が本体と
/// 照らしたもの) と照らし、宣言のインスタンスを検算する。食い違いは処理系の不具合なので E9065 で止める (退避しない)。
/// `entry` は下ろしの入口で、引数があれば `debug_of_entry` が本体を「引数の個数が違う」panic (panics may) に置き換えるので照合の外にする。
fn link_effects(p: &Program, m: &Module, entry: Option<&str>) {
    let mut errs: Vec<String> = kir::verify_decls(m).into_iter().map(|(_, e)| e).collect();
    let t = kir::effect_table(m);
    let replaced = |d: &Def| entry == Some(d.name.as_str()) && !d.params.is_empty();
    for d in p.defs.iter().filter(|d| d.kw == "fn" && d.body.is_some() && !d.inferred && is_pub(d) && !replaced(d)) {
        let Some((u, pn)) = t.get(&d.name) else { continue };
        let want = (kir::norm_uses(&d.uses), d.panics.clone().unwrap_or_else(|| "may".into()));
        if *u != want.0 || *pn != want.1 {
            errs.push(format!("{}: ヘッダは uses [{}] panics {}、KIR は uses [{}] panics {}", d.name, want.0.join(", "), want.1, u.join(", "), pn));
        }
    }
    if !errs.is_empty() {
        panic!("E9065: pub の関数のヘッダの効果と KIR の効果が食い違う (処理系の不具合です。報告してください):\n  {}", errs.join("\n  "));
    }
}

/// 隠しの計測 `KSN_DECL_STATS=1` (KSN_D5_STATS と同じ形): 総称の pub の関数の宣言ごとに `DECL<TAB>ファイル<TAB>FQN<TAB>インスタンスの数` を
/// stderr に出す (tests/effect_link.py がインスタンスの無い宣言を数える)。合否は変えない。
pub fn decl_stats_hidden(p: &Program, m: &Module) {
    if std::env::var_os("KSN_DECL_STATS").is_none() {
        return;
    }
    for d in &m.decls {
        let file = p.funcs.get(&d.fqn).map_or("?", |&i| p.defs[i].file.as_str());
        // 標準ライブラリの宣言はインスタンスのあるものしか置かないので数えない (インスタンスの検算は verify がする)。
        if !crate::project::is_stdlib_file(file) {
            eprintln!("DECL\t{}\t{}\t{}", file, d.fqn, d.insts.len());
        }
    }
}

/// 下ろしがプログラムごとに作った生成の補助 (`ksn.thr.exec`・`ksn.thr.site.*`・`ksn.task.*` など) の鍵を表に載せる。
/// 枠の `.new`・`.poll` は変換 (`kir_suspend::transform`) が `Module::gen` に直に載せる。
pub(super) fn mark_gen(key: &str) {
    GEN.with(|g| g.borrow_mut().insert(key.to_string()));
}

/// 下ろしが読む式の型の表 (S5-1)。入口は TAST (`TExpr::ty`) で、`tytab` は TAST に無い式のときだけの退避
/// (退避は計器の `tyidx.fallback` に数える)。
pub(super) struct TyIdx {
    inner: RefCell<TyInner>,
    /// 遅延の型表 (`type_table_lazy`) のときだけ。定義ごとに初めて下ろすときに、その定義だけを検査して `inner` へ足す。
    /// `TypeCk` が借りる `Program` は呼び出し側 (`lower_defs`) が型表より長く持つ (寿命は消してある)。
    tk: RefCell<Option<Box<crate::types::TypeCk<'static>>>>,
}

#[derive(Default)]
struct TyInner {
    tast: HashMap<(String, u32), Src>,
    tab: BTreeMap<(String, u32), ExprTy>,
    /// 束縛の解決先の表 (設計 3.1、S5-2): (関数の FQN, パターン ID) → (束縛の型, 束縛モード)。TAST の `PatInfo::bind` から作る。
    binds: HashMap<(String, u32), (Src, crate::tast::BindMode)>,
    /// 経路の解決先の表 (S5-4): (関数の FQN, `Path` 節点の式 ID) → 解決先。TAST の `TExpr::pres` から作る。
    paths: HashMap<(String, u32), crate::tast::PathRes>,
    done: HashSet<usize>,
}

impl TyIdx {
    pub(super) fn path(&self, key: &(String, u32)) -> Option<crate::tast::PathRes> {
        self.inner.borrow().paths.get(key).cloned()
    }

    pub(super) fn bind(&self, key: &(String, u32)) -> Option<(Src, crate::tast::BindMode)> {
        self.inner.borrow().binds.get(key).cloned()
    }

    /// 遅延の型表なら、定義 `def` (`p.defs` の中のもの) をまだ検査していなければ検査して表へ足す。
    pub(super) fn ensure(&self, p: &Program, def: &Def) {
        if self.tk.borrow().is_none() {
            return;
        }
        let base = p.defs.as_ptr() as usize;
        let at = def as *const Def as usize;
        let sz = std::mem::size_of::<Def>();
        if at < base || (at - base) % sz != 0 || (at - base) / sz >= p.defs.len() {
            return;
        }
        let di = (at - base) / sz;
        if !self.inner.borrow_mut().done.insert(di) {
            return;
        }
        if !((def.kw == "fn" && def.body.is_some()) || (def.kw == "test" && def.body.is_some()) || (matches!(def.kw.as_str(), "const" | "static") && def.init.is_some())) {
            return;
        }
        let mut g = self.tk.borrow_mut();
        let tk = g.as_mut().unwrap();
        tk.check_def(di);
        let t = crate::tast::build(p, &[di], &tk.tytab, &tk.side, &tk.let_tys);
        let mut inn = self.inner.borrow_mut();
        for ((d2, id), r) in &t.pres {
            inn.paths.insert((p.defs[*d2].name.clone(), *id), r.clone());
        }
        for (d2, body) in &t.bodies {
            let name = &p.defs[*d2].name;
            crate::tast_rules::impl_sig::walk(&body.body, &mut |e| {
                if e.id != 0 && e.ty != Src::Unknown {
                    inn.tast.entry((name.clone(), e.id)).or_insert_with(|| e.ty.clone());
                }
            });
        }
        for ((d2, id), info) in tk.side.pat_tys.iter().filter(|(k, _)| k.0 == di) {
            if let Some((_, ty, m)) = &info.bind {
                if *ty != Src::Unknown {
                    inn.binds.insert((p.defs[*d2].name.clone(), *id), (ty.clone(), *m));
                }
            }
        }
    }

    pub(super) fn get(&self, key: &(String, u32)) -> Option<Src> {
        // `KSN_S5_TYIDX_TAB=1` は旧い経路 (`tytab` だけ) へ強制する。KIR ダンプの前後比較 (`tests/kir_dump_diff.py`) の基準用。
        static TAB_ONLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let tab_only = *TAB_ONLY.get_or_init(|| std::env::var_os("KSN_S5_TYIDX_TAB").is_some_and(|v| !v.is_empty() && v != "0"));
        let inn = self.inner.borrow();
        if let Some(t) = inn.tast.get(key).filter(|_| !tab_only) {
            crate::s5_meter::count_active("tyidx.tast");
            return Some(t.clone());
        }
        let r = inn.tab.get(key).map(|x| x.ty.clone()).or_else(|| self.tk.borrow().as_ref().and_then(|tk| tk.tytab.get(key).map(|x| x.ty.clone())));
        if r.is_some() {
            crate::s5_meter::count_active("tyidx.fallback");
        }
        r
    }
}

/// 遅延の型表: 定義は `Lw::new` が初めて下ろすときに検査する (`ksn check` の KIR の借用検査が使う)。
fn type_table_lazy(p: &Program) -> TyIdx {
    // SAFETY: `p` は `lower_defs` の間ずっと生きていて、この型表はその中でしか使わない。
    let pp: &'static Program = unsafe { &*(p as *const Program) };
    TyIdx { inner: RefCell::new(TyInner::default()), tk: RefCell::new(Some(Box::new(TypeCk::new(pp)))) }
}

/// 型表を作る。ユーザの関数だけを検査して TAST を組み、(FQN, 式 ID) → 型 を TAST から引ける表にする。
/// `test_def` (テストを入口にするとき) は、テストの本体も検査する。
fn type_table(p: &Program, user: &[usize], test_def: Option<usize>) -> TyIdx {
    let mut tk = TypeCk::new(p);
    let mut checked: Vec<usize> = vec![];
    for &i in user {
        let d = &p.defs[i];
        // 定数の初期化式も検査する (下ろしが定数の式を使う場所で下ろすため、式の型が要る)。
        if (d.kw == "fn" && d.body.is_some()) || (matches!(d.kw.as_str(), "const" | "static") && d.init.is_some()) || test_def == Some(i) {
            tk.check_def(i);
            checked.push(i);
        }
    }
    let t = crate::tast::build(p, &checked, &tk.tytab, &tk.side, &tk.let_tys);
    if crate::s5_meter::on() {
        crate::s5_meter::set_tast(p, &t);
    }
    let mut tast: HashMap<(String, u32), Src> = HashMap::new();
    let mut paths: HashMap<(String, u32), crate::tast::PathRes> = HashMap::new();
    for ((di, id), r) in &t.pres {
        paths.insert((p.defs[*di].name.clone(), *id), r.clone());
    }
    for (di, body) in &t.bodies {
        let name = &p.defs[*di].name;
        crate::tast_rules::impl_sig::walk(&body.body, &mut |e| {
            if e.id != 0 && e.ty != Src::Unknown {
                tast.entry((name.clone(), e.id)).or_insert_with(|| e.ty.clone());
            }
        });
    }
    let mut binds = HashMap::new();
    for ((di, id), info) in &tk.side.pat_tys {
        if let Some((_, ty, m)) = &info.bind {
            if *ty != Src::Unknown {
                binds.insert((p.defs[*di].name.clone(), *id), (ty.clone(), *m));
            }
        }
    }
    TyIdx { inner: RefCell::new(TyInner { tast, tab: tk.tytab, binds, paths, done: HashSet::new() }), tk: RefCell::new(None) }
}

/// 定義のファイルから関数の出どころを決める (F3a)。埋め込みの標準ライブラリの定義 (総称のインスタンスを含む) は `stdlib`、ほかは `user`。
fn origin_of(file: &str) -> kir::Origin {
    if crate::project::is_stdlib_file(file) {
        kir::Origin::Stdlib
    } else {
        kir::Origin::User
    }
}

/// 呼び出しの引数の型の照合: 番地どうしは区域が違ってもよい (区域は下ろしの後の型づけ `kir_ptrtype` が揃える)。
fn ty_ok(have: Ty, want: Ty) -> bool {
    have == want || (have.is_ptr() && want.is_ptr())
}

fn is_candidate(d: &Def) -> bool {
    // ライフタイムだけの宣言は型引数ではない (型は変えない)。型引数があるものは単相化していないので対象外。
    // メソッド (`self` を持つ関数) も対象にする。呼ぶ側は `method_lower.rs` が型表から呼び先を決める。
    d.kw == "fn" && d.body.is_some() && d.generics.iter().all(|g| g.0 == "life")
}

/// 推論済みの型を段階 1 の型へ写す。対象外の型は `None`。
fn conv(t: &Src) -> Option<Ty> {
    match t {
        // `char` は Unicode のスカラー値を `u32` で持つ (KIR に char の型はない。Debug 表示は元の型で区別する。設計_KIR.md 12.3)。
        Src::Prim(s) if s == "char" => Some(Ty::U32),
        Src::Prim(s) => Ty::parse(s).filter(|t| *t != Ty::Unit),
        Src::Unit => Some(Ty::Unit),
        Src::Ref(m, x, _) => refs::conv_ref(*m, x),
        // `Option<&スカラー>` (`get` の結果) は値のペイロードで持つ (設計_KIR.md 10.10)。
        Src::Named(n, a, _) if n == "Option" && a.len() == 1 && matches!(&a[0], Src::Ref(false, i, _) if matches!(&**i, Src::Prim(_))) => {
            let Src::Ref(_, i, _) = &a[0] else { return None };
            conv(i).and_then(kir::Pay::of).map(Ty::Opt)
        }
        _ => enum_lower::conv_builtin(t),
    }
}

/// 引数・戻り値の型が対象外のときの理由。型の写し (`conv_t_why`) が理由を出せばそれ、出せなければ値渡しの所有物 (Vec / String) の型。
fn sig_why(lw: &Lw, t: &Src) -> String {
    match lw.conv_t_why(t) {
        Err(why) => why,
        Ok(_) => "値渡しの Vec / String を持つ型は未対応 (所有の移動)".to_string(),
    }
}

fn show(t: &Src) -> String {
    match t {
        Src::Prim(s) => s.clone(),
        Src::Unit => "()".into(),
        Src::Never => "!".into(),
        Src::Unknown => "未確定".into(),
        Src::Var(_) => "型変数".into(),
        Src::Param(p) => format!("型パラメータ {}", p),
        Src::Named(n, a, _) if a.is_empty() => n.clone(),
        Src::Named(n, a, _) => format!("{}<{}>", n, a.iter().map(show).collect::<Vec<_>>().join(", ")),
        Src::Tuple(xs) => format!("({})", xs.iter().map(show).collect::<Vec<_>>().join(", ")),
        Src::Ref(m, x, _) => format!("&{}{}", if *m { "mut " } else { "" }, show(x)),
        Src::Slice(x) => format!("[{}]", show(x)),
        other => format!("{:?}", other),
    }
}

/// 代入の対象の名前を、木の中から (出現順に) 集める。`x = ...` の `x` だけを見る。
fn scan_assigns(v: &V, out: &mut Vec<String>) {
    match v {
        V::Node(n, fs, _, _) => {
            if *n == "Assign" {
                if let Some(name) = fs.first().and_then(path_base) {
                    out.push(name);
                }
            }
            for f in fs {
                scan_assigns(f, out);
            }
        }
        V::L(xs) => {
            for x in xs {
                scan_assigns(x, out);
            }
        }
        _ => {}
    }
}

/// 単一の名前だけの経路 (`x`) なら、その名前。
fn path1(v: &V) -> Option<String> {
    if nname(v) != "Path" {
        return None;
    }
    let segs = strs(&nf(v)[0]);
    (segs.len() == 1).then(|| segs[0].clone())
}

/// 経路の先頭の名前 (`x` も `x.f.g` も `x`)。代入の対象の局所変数を求める。
fn path_base(v: &V) -> Option<String> {
    if nname(v) != "Path" {
        return None;
    }
    strs(&nf(v)[0]).first().cloned()
}

/// 文の結果。`Div` は制御がそこで終わった (以降は到達しない) ことを表す。
enum St {
    Div,
    Unit,
    Val(VId),
}

struct BlockB {
    params: Vec<(VId, Ty)>,
    insts: Vec<Inst>,
    term: Option<Term>,
    /// この block へ入る辺の数 (0 なら到達しない)。
    preds: usize,
}

struct LoopCx {
    header: usize,
    exit: usize,
    slots: Vec<usize>,
    /// break / continue が後始末する最初のスコープの番号 (これより内側の所有値を解放する)。
    depth: usize,
    /// `continue` が header へ渡す先頭の引数 (header が取る値のうち、スロットより前の分)。無ければ空。
    /// `for x in s.split(sep)` / `chars()` は、区切りの位置などをここで渡す。
    cont: Vec<VId>,
}

struct Lw<'a> {
    p: &'a Program,
    tys: &'a TyIdx,
    def: &'a Def,
    /// `panics never` の関数で溢れないと前段 (arith_proof.rs) が示せた `+` / `-` の節点 (遅延で作る)。下ろしは `Trap` のまま出し、検算器が確かめる (A-1)。
    arith: Option<HashMap<u32, crate::arith_proof::Site>>,
    /// 集成体の型表 (全関数で共有。`lower_user` が作る)。
    aggs: &'a RefCell<agg::AggTab>,
    /// 単相インスタンスの型パラメータ名 → 具体的な型 (空なら単相の関数)。設計_KIR.md 20 章。
    subst: HashMap<String, Src>,
    /// 定数の式を下ろしているときの型表の名前 (定数の FQN)。通常の関数では `None` (`def.name` を使う)。
    const_scope: Option<String>,
    /// 単相インスタンスの鍵 (`fqn<型引数,..>`)。単相の関数は `None` (鍵は FQN)。
    inst_key: Option<String>,
    /// 下ろし済み (下ろし中) の型引数付きインスタンスの鍵 (入れ子のインスタンスと共有する)。
    mono_done: std::rc::Rc<RefCell<BTreeSet<String>>>,
    /// 上位の関数の下ろしが Ok で終わったときに確定した単相インスタンスの鍵 (`lower_defs` の全関数で共有)。
    /// ここにある鍵は `ok` に関数が入っているので、別の呼び出し元は下ろし直さない。`mono_done` は確定前の分。
    mono_shared: std::rc::Rc<RefCell<BTreeSet<String>>>,
    blocks: Vec<BlockB>,
    cur: Option<usize>,
    /// 値番号 → 型 (VId は 0 から順に振る)。
    vty: Vec<Ty>,
    /// スロット → (現在の値, 型)。
    slots: Vec<(VId, Ty)>,
    scopes: Vec<Vec<(String, usize)>>,
    loops: Vec<LoopCx>,
    callees: BTreeSet<String>,
    ret: Ty,
    /// 式の下ろしの間、いまの式の行 (`expr` が入るときに立て、出るときに戻す)。
    cur_line: u32,
    /// 値番号 → その命令を作った式の行。
    line_of: Vec<u32>,
    dbg_on: bool,
    dbg_evs: Vec<DbgEv>,
    dbg_cols: Vec<(u32, u32)>,
    dbg_bid: HashMap<usize, u32>,
    dbg_next: u32,
    /// 参照の下ろしの状態 (kir_lower_refs.rs)。
    rf: RefCx,
    /// コレクション・文字列・クロージャの下ろし (kir_lower_coll.rs) の状態。
    coll: CollCx,
}

impl<'a> Lw<'a> {
    /// 経路節点 `v` の解決先を TAST から引く (S5-4)。
    pub(super) fn path_res(&self, v: &V) -> Option<crate::tast::PathRes> {
        let V::Node(_, _, _, id) = v else { return None };
        self.tys.path(&(self.const_scope.clone().unwrap_or_else(|| self.def.name.clone()), *id))
    }

    fn new(p: &'a Program, tys: &'a TyIdx, aggs: &'a RefCell<agg::AggTab>, def: &'a Def) -> Lw<'a> {
        tys.ensure(p, def);
        Lw {
            p,
            tys,
            def,
            arith: None,
            aggs,
            subst: HashMap::new(),
            const_scope: None,
            inst_key: None,
            mono_done: Default::default(),
            mono_shared: Default::default(),
            blocks: vec![],
            cur: None,
            vty: vec![],
            slots: vec![],
            scopes: vec![],
            loops: vec![],
            callees: BTreeSet::new(),
            ret: Ty::Unit,
            cur_line: 0,
            line_of: vec![],
            dbg_on: DBG_VARS.with(|c| c.get()),
            dbg_evs: vec![],
            dbg_cols: vec![],
            dbg_bid: HashMap::new(),
            dbg_next: 0,
            rf: RefCx::default(),
            coll: CollCx::default(),
        }
    }

    // ------------------------------------------------ 基本操作

    fn err<T>(&self, line: usize, msg: impl Into<String>) -> LR<T> {
        Err(format!("行 {}: {}", line, msg.into()))
    }

    fn new_val(&mut self, t: Ty) -> VId {
        self.vty.push(t);
        (self.vty.len() - 1) as VId
    }

    /// ブロックを作る。引数の値番号も返す。
    fn new_block(&mut self, params: &[Ty]) -> (usize, Vec<VId>) {
        let ids: Vec<VId> = params.iter().map(|t| self.new_val(*t)).collect();
        let ps = ids.iter().copied().zip(params.iter().copied()).collect();
        self.blocks.push(BlockB { params: ps, insts: vec![], term: None, preds: 0 });
        (self.blocks.len() - 1, ids)
    }

    /// 現在のブロックに命令を置く。`cur` が無いのは下ろしの不変条件の違反なので、ここでは止める。
    /// 128 ビット整数の `Option` / `Result` のペイロード (包み `wide128`) は、`Some` / `Ok` / `Err` の前で包み、`Payload` の後で中身を取り出す
    /// (呼び出し側は 128 ビット整数の値として扱える。集成体のペイロードと同じ運び方で全実行系が持つ)。
    fn emit(&mut self, ty: Ty, op: Op) -> VId {
        match &op {
            Op::Some(a) | Op::Ok(a) | Op::Err(a) => {
                let want = match (ty, &op) {
                    (Ty::Opt(p), Op::Some(_)) => Some(p.ty()),
                    (Ty::Res(t, _), Op::Ok(_)) => Some(t.ty()),
                    (Ty::Res(_, e), Op::Err(_)) => Some(e.ty()),
                    _ => None,
                };
                if let Some(w) = want {
                    let a2 = self.wide_in(*a, w);
                    if a2 != *a {
                        let op2 = match op {
                            Op::Some(_) => Op::Some(a2),
                            Op::Ok(_) => Op::Ok(a2),
                            _ => Op::Err(a2),
                        };
                        return self.emit_raw(ty, op2);
                    }
                }
            }
            Op::Payload(_) if self.aggs.borrow().wide_inner(ty).is_some() => {
                let w = self.emit_raw(ty, op);
                return self.wide_out(w);
            }
            _ => {}
        }
        self.emit_raw(ty, op)
    }

    fn emit_raw(&mut self, ty: Ty, op: Op) -> VId {
        // 手書きの `Drop` を含む値を取り込んだ `FnOnce` のクロージャは、環境を取り込み側のスコープが持つ (呼ばれなければ終わりで破棄)。
        // 取り込んだ値を渡す呼び出しの直前に印を落とし、以後は呼び先が所有する。
        if !self.coll.once_flags.is_empty() {
            if let Op::Call { args, .. } = &op {
                let flags: Vec<VId> = args.iter().filter_map(|a| self.coll.once_flags.get(a).copied()).collect();
                for f in flags {
                    let b = self.new_val(Ty::Bool);
                    let cur = self.cur.expect("到達しないブロックへ命令を置いた");
                    self.blocks[cur].insts.push(Inst { dst: b, ty: Ty::Bool, op: Op::Const(0) });
                    let u = self.new_val(Ty::Unit);
                    self.blocks[cur].insts.push(Inst { dst: u, ty: Ty::Unit, op: Op::MemStore { ty: Ty::Bool, p: f, off: 0, v: b } });
                }
            }
        }
        let v = self.new_val(ty);
        let cur = self.cur.expect("KIR 下ろしの内部不変条件: 到達しないブロックへ命令を置いた");
        self.blocks[cur].insts.push(Inst { dst: v, ty, op });
        if self.line_of.len() <= v as usize {
            self.line_of.resize(v as usize + 1, 0);
        }
        self.line_of[v as usize] = self.cur_line;
        v
    }

    fn unit(&mut self) -> VId {
        self.emit(Ty::Unit, Op::Const(0))
    }

    fn terminate(&mut self, t: Term) {
        let cur = self.cur.take().expect("KIR 下ろしの内部不変条件: 終端命令を二重に置いた");
        self.blocks[cur].term = Some(t);
    }

    fn goto(&mut self, t: usize, args: Vec<VId>) {
        self.blocks[t].preds += 1;
        self.terminate(Term::Br((t, args)));
    }

    fn branch(&mut self, c: VId, a: (usize, Vec<VId>), b: (usize, Vec<VId>)) {
        self.blocks[a.0].preds += 1;
        self.blocks[b.0].preds += 1;
        self.terminate(Term::BrIf(c, a, b));
    }

    fn vty(&self, v: VId) -> Ty {
        self.vty[v as usize]
    }

    fn new_slot(&mut self, v: VId, t: Ty) -> usize {
        self.slots.push((v, t));
        let s = self.slots.len() - 1;
        // 枝の終わりで `slots` を切り詰めるので、番号は再利用される。前の持ち主の種類・借用の印は消す。
        self.coll.kinds.remove(&s);
        self.coll.borrowed.remove(&s);
        s
    }

    fn bind(&mut self, name: &str, v: VId, t: Ty) {
        let s = self.new_slot(v, t);
        self.scopes.last_mut().expect("スコープ").push((name.to_string(), s));
        if self.dbg_on {
            let bid = self.dbg_next;
            self.dbg_next += 1;
            self.dbg_bid.insert(s, bid);
            self.dbg_ev(s, name);
        }
    }

    /// デバッガ用: スロット `s` の今の値を履歴に足す。
    pub(super) fn dbg_ev(&mut self, s: usize, name: &str) {
        let Some(&bid) = self.dbg_bid.get(&s) else { return };
        let (vid, ty) = self.slots[s];
        let mem = self.rf.is_mem(vid);
        let at = self.vty.len() as u32;
        self.dbg_evs.push(DbgEv { bid, name: name.to_string(), vid, ty, mem, kill: false, at, slot: s, elem: None, blk: None });
    }

    pub(super) fn dbg_slot_changed(&mut self, s: usize) {
        if !self.dbg_on {
            return;
        }
        let Some(name) = self.scopes.iter().flatten().rev().find(|(_, x)| *x == s).map(|(n, _)| n.clone()) else { return };
        self.dbg_ev(s, &name);
    }

    pub(super) fn pop_scope(&mut self) {
        if let Some(sc) = self.scopes.pop() {
            if self.dbg_on {
                let at = self.vty.len() as u32;
                for (name, s) in sc {
                    if let Some(bid) = self.dbg_bid.remove(&s) {
                        self.dbg_evs.push(DbgEv { bid, name, vid: 0, ty: Ty::Unit, mem: false, kill: true, at, slot: s, elem: None, blk: None });
                    }
                }
            }
        }
    }

    /// `match` の振り分け: 対象が `Option` / `Result` なら `match_` (タグの判定)、それ以外は `match_e` (集成体・スカラーの腕)。
    fn match_any(&mut self, e: &V) -> LR<Option<VId>> {
        // 腕の値のクロージャ (取り込みなし) は関数の番地 (`block` と同じ)。
        for a in items(&nf(e)[1]) {
            if let Some(b) = items(a).last().filter(|b| nname(b) == "Closure") {
                self.coll.closure_val.insert(nid(b));
            }
        }
        let scrut = nf(e)[0].clone();
        if let Some(r) = own::match_get_mut(self, e) {
            return r;
        }
        let stt = self.src_ty(&scrut)?;
        // `match &e { Some(p) => .. }` (e は所有物を持たない Option / Result): 共有の借用で読むだけなので `match e` と同じ
        // (束縛した名前は値で持ち、`*p` は恒等になる)。
        if nname(&scrut) == "Unary" && st(&nf(&scrut)[0]) == "&" {
            if let Src::Ref(false, inner, _) = &stt {
                if matches!(&**inner, Src::Named(n, _, _) if n == "Option" || n == "Result") {
                    let operand = nf(&scrut)[1].clone();
                    if self.ty_of(&operand).map(|t| !coll::owns(self, t)).unwrap_or(false) && !matches!(self.src_ty(&operand), Ok(Src::Ref(..))) {
                        if let V::Node(n, fs, a, b) = e {
                            let mut fs = fs.clone();
                            fs[0] = operand;
                            let e2 = V::Node(n, fs, *a, *b);
                            return self.match_(&e2);
                        }
                    }
                }
            }
        }
        // `match o { None => .., Some(b) => .. }` (`o: &Option<T>` / `&mut Option<T>`): 参照の先の `Option` を読んで、
        // ペイロードの番地を `bref` に包んだ `Option<&T>` として判定する (腕の名前は `&T` の借用で束縛される)。
        if let Src::Ref(m, inner, _) = &stt {
            if let Src::Named(n, a, _) = &**inner {
                if n == "Option" && a.len() == 1 {
                    if let Some(r) = self.match_ref_option(e, &scrut, *m, &a[0])? {
                        return Ok(r);
                    }
                }
            }
        }
        match stt {
            Src::Named(n, _, _) if n == "Option" || n == "Result" => self.match_(e),
            _ => self.match_e(e),
        }
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        for sc in self.scopes.iter().rev() {
            if let Some((_, s)) = sc.iter().rev().find(|(n, _)| n == name) {
                return Some(*s);
            }
        }
        None
    }

    /// `&str` とスライスの値の型 (`{ptr, len}`)。型表に登録する。
    fn fat_ty(&self) -> Ty {
        self.aggs.borrow_mut().fat()
    }

    /// 要素 `et` のスライスの値の型 (スカラーの要素は ptr の欄が型つき。それ以外は型なしの `fat<?>`)。
    fn fat_of_elem(&self, et: Ty) -> Ty {
        self.aggs.borrow_mut().fat_of(Some(et))
    }

    /// 要素 `et` (分からなければ None) のスライスの値の型。
    fn fat_of_elem_opt(&self, et: Option<Ty>) -> Ty {
        self.aggs.borrow_mut().fat_of(et)
    }

    /// 配列の型 `[T; N]` (`src`) の要素のスライスの値の型。
    fn fat_of_elem_src(&self, src: &Src) -> Ty {
        let elem = match src {
            Src::Array(e, _) => self.conv_t(e),
            _ => None,
        };
        self.aggs.borrow_mut().fat_of(elem)
    }

    /// `t` が `fat` 系 (`&str`・スライス) の値の型か。
    fn is_fat(&self, t: Ty) -> bool {
        self.aggs.borrow().is_fat(t)
    }

    fn vals_of(&mut self, slots: &[usize]) -> Vec<VId> {
        // スタックスロットに昇格した局所は、合流の引数もそこから読む (書き込みが見えるように)。
        slots.iter().map(|s| self.read_slot(*s)).collect()
    }

    /// 木の中で代入される (現在の有効範囲で見える) スロットを、出現順に集める。
    fn assigned(&self, nodes: &[&V]) -> Vec<usize> {
        let mut names = vec![];
        for n in nodes {
            scan_assigns(n, &mut names);
        }
        names.extend(self.mut_recv_names(nodes));
        let mut out: Vec<usize> = vec![];
        for n in names {
            if let Some(s) = self.lookup(&n) {
                if !out.contains(&s) && !self.rf.is_mem(self.slots[s].0) {
                    out.push(s);
                }
            }
        }
        out
    }

    // ------------------------------------------------ 型表

    fn src_ty(&self, e: &V) -> LR<Src> {
        let line = nline(e);
        let id = nid(e);
        let scope = self.const_scope.clone().unwrap_or_else(|| self.def.name.clone());
        match self.tys.get(&(scope, id)) {
            Some(x) if id != 0 => {
                // S5-0 の計器: 型表から読んだ型を、TAST の同じ式の型と比べる (単相化の代入の後は比べない)。
                if crate::s5_meter::on() {
                    if self.subst.is_empty() {
                        let t = crate::s5_meter::tast_ty(&self.def.name, id).map(|t| (format!("{:?}", t), t == Src::Unknown));
                        crate::s5_meter::compare("src_ty", &self.def.name, id, line, &format!("{:?}", x), t);
                    } else {
                        crate::s5_meter::count("src_ty.generic");
                    }
                }
                Ok(if self.subst.is_empty() { x.clone() } else { mono::subst_ty(&x, &self.subst) })
            }
            _ => self.err(line, format!("式 {} の型が決まらない (型表にない)", nname(e))),
        }
    }

    /// 式の型 (段階 1 の型)。対象外・未確定なら理由付きで止める。
    fn ty_of(&self, e: &V) -> LR<Ty> {
        let t = match self.src_ty(e) {
            Ok(t) if t != Src::Unknown => t,
            r => r?,
        };
        if let Some(x) = coll::value_ty(self, &t) {
            return Ok(x);
        }
        match self.conv_t_why(&t) {
            Ok(x) => Ok(x),
            Err(why) => self.err(nline(e), format!("型 {} は段階 1 の対象外 ({})", show(&t), why)),
        }
    }

    // ------------------------------------------------ 関数全体

    fn lower(mut self) -> LR<Vec<(Func, BTreeSet<String>)>> {
        let d = self.def;
        // 定数・static は初期化式を本体として下ろす (`const_fn`)。
        // 宣言だけの関数 (.sig の `std.sync.MutexGuard.drop` など) が単相化の候補に来ることがある (Option<MutexGuard> の捨て方)。
        // 内部 panic にせず、下ろせない理由にする (VM は退避、`--release` は E9040)。
        let Some(body) = d.body.as_ref().or(d.init.as_ref()) else {
            return Err(format!("{} は本体を持たない (宣言だけ) ので KIR に下ろせない", d.name));
        };
        let rewritten = ufcs_rewrite(body, self.p, self.tys, &d.name);
        let body = rewritten.as_ref().unwrap_or(body);
        let mut params = vec![];
        for (_, t) in &d.params {
            let st = self.decl_ty(t);
            match coll::sig_ty(&self, &st) {
                Some(x) => params.push(x),
                None => return Err(format!("引数の型 {} は段階 1 の対象外 ({})", show(&st), sig_why(&self, &st))),
            }
        }
        // `-> !` は戻らない関数。KIR の戻り値は unit にして、本体の末尾は到達しないものとして扱う。
        let never_ret = !is_nil(&d.ret) && matches!(self.decl_ty(&d.ret), Src::Never);
        // `ksn.static.<名前>`: static の場所を (最初の 1 度だけ) 初期化して、値の番地を返す (kir_lower_static.rs)。
        let static_fn = self.inst_key.as_deref().is_some_and(|k| k.starts_with(kir::STATIC_FN));
        let ret = if static_fn {
            static_lower::ret_ty(&self, static_lower::def_index(&self))
        } else if is_nil(&d.ret) || never_ret {
            Ty::Unit
        } else {
            let st = self.decl_ty(&d.ret);
            match coll::sig_ty(&self, &st) {
                Some(x) => x,
                None => return Err(format!("戻り値の型 {} は段階 1 の対象外 ({})", show(&st), sig_why(&self, &st))),
            }
        };
        self.ret = ret;
        let (b0, pv) = self.new_block(&params);
        debug_assert_eq!(b0, 0);
        self.cur = Some(0);
        self.rf.begin(body, self.p);
        self.scopes.push(vec![]);
        for ((name, pt), (v, t)) in d.params.iter().zip(pv.iter().zip(params.iter())) {
            let pst = self.decl_ty(pt);
            coll::bind_param(&mut self, name, *v, *t, &pst);
            if let Some(s) = self.lookup(name) {
                self.own_declare(name, s, &pst);
            }
            // `&[T; N]` / `&mut [T; N]` のパラメータ: 長さ N は型から分かる (ptr にするだけ)。
            if let Some(n) = coll::ref_array_len(&self, pt) {
                let s = self.lookup(name).expect("直後に束縛したパラメータ");
                self.coll.arr_len.insert(s, n);
            }
        }
        if static_fn {
            let (g, done) = static_lower::begin(&mut self)?;
            // 検査のとき評価済みのスカラーは定数に畳む: 初期化の関数に panic しうる呼び先・添字が残らず、検算器が panics never を確かめる。
            let v = match static_lower::folded(&mut self) {
                Some(v) => Some(v),
                None => self.expr(body)?,
            };
            if v.is_some() {
                coll::drop_from(&mut self, 0);
            }
            static_lower::finish(&mut self, g, done, v)?;
        } else if let Some(v) = self.expr(body)? {
            if never_ret {
                // 検査を通った `-> !` の本体は末尾に届かない (exit・発散する呼び出し・無限ループで終わる)。届くなら下ろせない。
                return Err(format!("! を返す関数 {} の本体が戻りうる (発散しない形は段階 1 の対象外)", d.name));
            }
            // `&[T; N]` を返す (`&t.A`。値は `ref<fat>`、戻り値の型は要素の先頭の ptr): 引数の `coerce_args` と同じく先頭の ptr にする。
            let v = match self.vty(v) {
                Ty::Ref(_, kir::Pointee::Agg(_)) if matches!(ret, Ty::Ptr(_)) && self.coll.fixed_refs.contains_key(&v) => self.coll.fixed_refs[&v],
                Ty::Ref(_, kir::Pointee::Agg(ai)) if matches!(ret, Ty::Ptr(_)) && self.is_fat(Ty::Agg(ai)) => {
                    let fat = self.emit(Ty::Agg(ai), Op::Load(v));
                    self.fixed_len_check(fat, ret);
                    self.emit(Ty::Ptr(0), Op::Field { a: fat, off: 0 })
                }
                _ => {
                    // 配列を返す: 本体の値 (`{ptr, len}`、領域は関数のフレーム) をいま読んで値にする (戻ると領域は無くなる)。
                    let v = self.fat_to_array(v, ret);
                    self.coerce_fn(v, ret)
                }
            };
            // `Result` / `Option` で終わるテスト: `Err` / `None` なら失敗、そうでなければ成功 (値は捨てる)。
            let v = if d.kw == "test" && ret == Ty::Unit && matches!(self.vty(v), Ty::Res(..) | Ty::Opt(_)) {
                self.test_abort_on_failure(body, v, nline(body))?;
                self.unit()
            } else {
                v
            };
            // 型なしの `ptr` を型つきの戻り値 (`&Vec<T>` の見出しの区域 `ptr#H` など) で返す: `kir_ptrtype::legalize` の `flow` と同じ
            // 型なし → 型つきの bitcast をここで置く (型なしの Ptr の命令として検算器が数える)。
            let v = if self.vty(v) == Ty::Ptr(0) && matches!(ret, Ty::Ptr(k) if k != 0) { self.emit(ret, Op::Bitcast { src: Ty::Ptr(0), a: v }) } else { v };
            // ptr どうしの区域の違い (型なし ⇔ 型つき・固定長の列) は、下ろしの後の型づけが流れを直す。
            if self.vty(v) != ret && !(matches!(self.vty(v), Ty::Ptr(_)) && matches!(ret, Ty::Ptr(_))) {
                return Err(format!("本体の値の型が戻り値の型と合わない ({} / {})", self.name_ty_dbg(self.vty(v)), self.name_ty_dbg(ret)));
            }
            coll::drop_from(&mut self, 0);
            self.terminate(Term::Ret(v));
        }
        // 効果の型引数 (`uses [E]`) は単相化で消すので、関数の `uses` には具体的な効果だけを残す。ただし型パラメータの境界
        // (`R: std.io.Read<[E]>`) で決まる効果変数は、実引数の型の impl の効果実引数を当てはめる (段 2a の EF8。
        // インスタンスの鍵は型引数だけなので、同じ鍵のインスタンスは同じ impl を通り、効果も同じになる)。
        let tys: HashMap<String, String> = self.subst.iter().filter_map(|(k, v)| if let Src::Named(n, _, _) = v { Some((k.clone(), n.clone())) } else { None }).collect();
        let beff = if tys.is_empty() { HashMap::new() } else { self.p.bound_effects(d, &tys) };
        let mut uses: Vec<String> = d
            .uses
            .iter()
            .flat_map(|u| match beff.get(u) {
                Some(v) => v.clone(),
                None if d.generics.iter().any(|g| g.1 == *u) => vec![],
                None => vec![u.clone()],
            })
            .collect();
        // `test` は下ろしの入口 (`lower_test`) としてだけ下ろされる (`is_candidate` は `fn` だけ)。
        if d.kw == "test" {
            uses.extend(crate::effects::entry_effects(crate::effects::EFFECT_TABLE_VERSION).iter().map(|s| s.to_string()));
        }
        // 試験用 (feature `test-hooks` だけ): 名前の関数の uses を 1 つ広げて下ろし、E9065 の道を確かめる。
        if cfg!(feature = "test-hooks") && std::env::var("KSN_TEST_WIDEN_USES").is_ok_and(|v| v == d.name) {
            uses.push(crate::effects::RAND.to_string());
        }
        uses.sort();
        uses.dedup();
        let key = self.inst_key.clone().unwrap_or_else(|| d.name.clone());
        if d.generics.iter().any(|g| g.0 != "life") {
            note_inst(d, &key, &beff, d.panics.as_deref() != Some("never"));
        }
        self.flush_allocas();
        let mut blocks: Vec<Block> = self
            .blocks
            .into_iter()
            .map(|b| Block { params: b.params, insts: b.insts, term: b.term.unwrap_or(Term::Unreachable) })
            .collect();
        coll::finish(&mut blocks, std::mem::take(&mut self.coll.allocas));
        let f = Func {
            fqn: d.name.clone(),
            key,
            uses,
            // `ksn.static.*` は panics never (免除は無い): 本体が定数を書くだけでなければ検算器が落とし、使う側ごと下ろせない形になる。
            // const の評価 (const_eval.rs) の下ろしだけは値が決まる前なので、宣言のまま (参照実行器が走らせるだけで、信頼の対象ではない)。
            may_panic: !(static_fn && CONST_SET.with(|c| c.borrow().is_empty())) && d.panics.as_deref() != Some("never"),
            stack: d.stack,
            ret,
            link: None,
            origin: origin_of(&d.file),
            // 全権の印: `unsafe` のブロックを持つ利用者の関数 (型なしの Ptr の命令を置いてよい。信頼の変換 2.2)。
            full_power: origin_of(&d.file) == kir::Origin::User && crate::const_eval::has_unsafe(body),
            blocks,
        };
        record_lines(&f.key, &d.file, std::mem::take(&mut self.line_of), std::mem::take(&mut self.dbg_evs), std::mem::take(&mut self.dbg_cols), &self.coll.kinds);
        let mut out = std::mem::take(&mut self.coll.extra);
        // 関数ポインタ (`FnPtr`) の指す先も呼び先に数える (遅延の下ろしが引き込むため)。
        let mut callees = self.callees;
        for b in &f.blocks {
            for i in &b.insts {
                if let Op::FnPtr { callee } | Op::FnAddr { callee } = &i.op {
                    callees.insert(callee.clone());
                }
            }
        }
        out.insert(0, (f, callees));
        Ok(out)
    }

    // ------------------------------------------------ 式

    /// 式を下ろす。`None` は制御がその先へ進まないこと (return / break / continue など) を表す。
    fn expr(&mut self, e: &V) -> LR<Option<VId>> {
        let saved = self.cur_line;
        let l = nline(e);
        if l != 0 {
            self.cur_line = l as u32;
        }
        let r = self.expr_dispatch(e);
        self.cur_line = saved;
        r
    }

    fn expr_dispatch(&mut self, e: &V) -> LR<Option<VId>> {
        coll::elem_prep(self, e)?;
        match nname(e) {
            "Lit" => self.lit(e).map(Some),
            "Path" => self.path_val(e).map(Some),
            "Bin" => self.bin(e),
            "Unary" => self.unary(e),
            "Call" => self.call(e),
            "MCall" => self.mcall(e),
            "Block" => self.block(e),
            "If" => self.if_(e),
            "While" => self.while_(e),
            "Loop" => self.loop_(e),
            "Break" => self.jump_loop(e, true),
            "Continue" => self.jump_loop(e, false),
            "Return" => self.ret_(e),
            "With" => self.with_(e),
            "StructLit" | "TupleE" | "Field" => self.agg_expr(e),
            "Unsafe" => ffi_lower::unsafe_block(self, e),
            "Match" => self.match_any(e),
            "Try" => self.try_(e),
            "Index" => coll::index_read(self, e),
            "For" => coll::for_expr(self, e),
            "Closure" if self.coll.closure_val.contains(&nid(e)) => coll::closure_value(self, e),
            "Closure" => coll::closure_lit(self, e),
            "ArrayE" if items(&nf(e)[0]).is_empty() => Ok(Some(self.empty_array(Some(e), None))),
            "ArrayE" => self.array_lit(e).map(|o| o.map(|(v, _)| v)),
            "ArrayRep" => self.array_rep(e),
            other => self.err(nline(e), format!("式 {} は段階 1 の対象外", other)),
        }
    }

    /// 式を下ろす。単一の名前の局所変数 (所有物の印を持つもの) は、移さずにそのまま読む (場所としての使用)。
    fn expr_peek(&mut self, e: &V) -> LR<Option<VId>> {
        self.coll.peek_field = false;
        if let Some(s) = coll::val_slot(self, e) {
            return Ok(Some(coll::path_peek(self, s)));
        }
        // 局所変数から始まるフィールドの連なり: 所有物でも移さずに読む (`match` の対象にするとき)
        if let Some((s, names)) = own::chain_of(self, e) {
            if !names.is_empty() && matches!(nname(e), "Path" | "Field") {
                let base = self.read_slot(s);
                if let Ok(v) = self.field_path(base, &names, nline(e)) {
                    if coll::owns(self, self.vty(v)) {
                        self.coll.peek_field = true;
                    }
                    return Ok(Some(v));
                }
            }
        }
        // 所有物を持つ static (`match t.E { .. }`) は、取り出さずに場所の値を読むだけ (所有は移らない。取り出す形は検査器が E3002 で拒む)。
        if nname(e) == "Path" {
            if let Some((di, rest)) = static_lower::static_root(self, e) {
                if rest.is_empty() && static_lower::is_place_static(self, di) {
                    if let Ok(ty) = self.ty_of(e) {
                        if coll::owns(self, ty) && matches!(ty, Ty::Agg(_)) {
                            return Ok(Some(static_lower::peek(self, di, ty, nline(e))?));
                        }
                    }
                }
            }
        }
        self.expr(e)
    }

    fn lit(&mut self, e: &V) -> LR<VId> {
        let f = nf(e);
        let line = nline(e);
        match st(&f[0]).as_str() {
            "int" => {
                let ty = self.ty_of(e)?;
                if !ty.is_int() {
                    return self.err(line, "整数リテラルの型が整数ではない");
                }
                let v = parse_int(&f[1]).ok_or_else(|| format!("行 {}: 整数リテラルが扱えない", line))?;
                // `u128` の 2^127 以上は `parse_int` が 2 の補数のビット列 (負の i128) で返す。符号の無い `u128` の値として正しいので、
                // 負の値の `u128` リテラル (`-` 付き) だけを範囲外にする。
                let neg_text = matches!(&f[1], V::N(s) | V::S(s) if s.starts_with('-'));
                let u128_bits = matches!(ty, Ty::U128) && !neg_text;
                if !ty.in_range(v) && !u128_bits {
                    return self.err(line, format!("整数リテラルが {} の範囲にない", ty.name()));
                }
                Ok(self.emit(ty, Op::Const(v)))
            }
            "bool" => {
                let b = matches!(f[1], V::B(true));
                Ok(self.emit(Ty::Bool, Op::Const(b as i128)))
            }
            "unit" => Ok(self.unit()),
            "char" => {
                let v = parse_int(&f[1]).ok_or_else(|| format!("行 {}: 文字リテラルが扱えない", line))?;
                Ok(self.emit(Ty::U32, Op::Const(v)))
            }
            "float" => self.float_lit(e),
            // `b'a'` は u8 の定数 (字句で値に直してある)
            "byte" => {
                let v = parse_int(&f[1]).ok_or_else(|| format!("行 {}: バイトリテラルが扱えない", line))?;
                Ok(self.emit(Ty::U8, Op::Const(v)))
            }
            "str" => coll::str_lit(self, e),
            // `b"..."` は静的なバイト列と長さから `fat` (`{ptr, len}`) を作る。
            "bstr" => self.str_lit(e),
            other => self.err(line, format!("リテラル {} は段階 1 の対象外", other)),
        }
    }

    /// 型が Copy か (`check.rs` の `is_copy_ty` と同じ規則。決まらない型は Copy とみなして黙る)。
    fn src_is_copy(&self, t: &Src) -> bool {
        match t {
            Src::Unknown | Src::Var(_) | Src::Param(_) | Src::Never | Src::Unit | Src::Prim(_) => true,
            // `&mut` の値渡しは再借用 (move ではない) として扱う。
            Src::Ref(..) => true,
            Src::Tuple(xs) => xs.iter().all(|x| self.src_is_copy(x)),
            Src::Named(nm, args, _) => {
                if nm == "Option" || nm == "Result" {
                    return args.iter().all(|a| self.src_is_copy(a));
                }
                if crate::check::has_manual_copy(self.p, nm) {
                    return true;
                }
                self.p.types.get(nm).map_or(false, |&i| self.p.defs[i].derive.iter().any(|x| x == "Copy"))
            }
            Src::Array(el, _) | Src::Slice(el) => self.src_is_copy(el),
            Src::Ptr(..) | Src::Const(_) | Src::Dyn(..) => true,
            Src::Closure { cap, .. } => !matches!(cap, crate::types::Cap::FnOnce | crate::types::Cap::Own),
        }
    }

    /// 型が線形か (`check.rs` の `is_linear` と同じ規則。型パラメータは見ない)。
    fn src_is_linear(&self, t: &Src, seen: &mut HashSet<String>) -> bool {
        match t {
            Src::Tuple(xs) => xs.iter().any(|x| self.src_is_linear(x, seen)),
            Src::Array(el, _) => self.src_is_linear(el, seen),
            Src::Named(nm, args, _) => {
                if nm == "std.sync.Sender" {
                    return false;
                }
                if args.iter().any(|a| self.src_is_linear(a, seen)) {
                    return true;
                }
                let Some(&i) = self.p.types.get(nm) else { return false };
                let d = &self.p.defs[i];
                if d.linear {
                    return true;
                }
                if !seen.insert(nm.clone()) {
                    return false;
                }
                d.fields.iter().any(|f| self.v_is_linear(&f.1, seen)) || d.variants.iter().any(|v| v.1.iter().any(|x| self.v_is_linear(x, seen)))
            }
            _ => false,
        }
    }

    fn v_is_linear(&self, t: &V, seen: &mut HashSet<String>) -> bool {
        use crate::check::{tag, tel};
        match tag(t).as_str() {
            "tuple" => items(tel(t, 1)).iter().any(|x| self.v_is_linear(x, seen)),
            "array" => self.v_is_linear(tel(t, 1), seen),
            "named" => {
                let name = st(tel(t, 1));
                if name == "std.sync.Sender" {
                    return false;
                }
                if items(tel(t, 2)).iter().any(|a| matches!(a, V::L(_)) && self.v_is_linear(a, seen)) {
                    return true;
                }
                let Some(&i) = self.p.types.get(&name) else { return false };
                let d = &self.p.defs[i];
                if d.linear {
                    return true;
                }
                if !seen.insert(name) {
                    return false;
                }
                d.fields.iter().any(|f| self.v_is_linear(&f.1, seen)) || d.variants.iter().any(|v| v.1.iter().any(|x| self.v_is_linear(x, seen)))
            }
            _ => false,
        }
    }

    /// 局所変数 `name` (スロット `s`) を所有の注釈で追う。束縛の位置に識別子 (unit 定数) を作る。Copy でも線形でもない型だけ。
    fn own_declare(&mut self, name: &str, s: usize, t: &Src) {
        // 関数値の束縛 (引数・パターンの束縛): 呼び出しの型 (引数・戻り値・効果) を宣言の型から引く。
        if matches!(t, Src::Closure { cap: crate::types::Cap::Fn | crate::types::Cap::Own, id: None, .. }) && !self.coll.fnptr_tys.contains_key(&s) {
            self.coll.fnptr_tys.insert(s, t.clone());
        }
        let linear = self.src_is_linear(t, &mut HashSet::new());
        if self.cur.is_none() || (self.src_is_copy(t) && !linear) {
            return;
        }
        let id = self.unit();
        self.coll.own_ids.insert((name.to_string(), s), id);
        if linear {
            self.emit(Ty::Unit, Op::Own { a: id, kind: kir::OwnKind::Owe });
        }
    }

    /// 束縛されない一時の線形な値を、借用する (`&f()`、借用の受け手 `f().m()`) とき: 借りるだけで消費しないので義務が残る (E3003)。
    pub(super) fn own_temp(&mut self, t: &Src) {
        if self.cur.is_none() || !self.src_is_linear(t, &mut HashSet::new()) {
            return;
        }
        let id = self.unit();
        self.emit(Ty::Unit, Op::Own { a: id, kind: kir::OwnKind::Owe });
    }

    fn own_emit(&mut self, name: &str, s: usize, kind: kir::OwnKind) {
        if self.cur.is_none() || self.coll.own_mute == Some(s) {
            return;
        }
        if let Some(id) = self.coll.own_ids.get(&(name.to_string(), s)).copied() {
            self.emit(Ty::Unit, Op::Own { a: id, kind });
        }
    }

    fn path_val(&mut self, e: &V) -> LR<VId> {
        let segs = strs(&nf(e)[0]);
        let line = nline(e);
        // 関数の項目を値として使う (`fn(..)` 型の位置): その関数のアドレス。
        if coll::is_fn_item(self, e) && matches!(coll::table_ty(self, e), Some(Src::Closure { cap: crate::types::Cap::Fn | crate::types::Cap::Own, id: None, .. })) {
            if let Some(coll::Kind::Closure { key, .. }) = coll::fn_item_kind(self, e) {
                let t = coll::fn_item_ty(self, &key);
                let fp = self.emit(t, Op::FnAddr { callee: key });
                return Ok(coll::wrap_fn(self, fp));
            }
        }
        if segs.len() == 1 {
            if let Some(s) = self.lookup(&segs[0]) {
                let mut v = coll::path_read(self, s);
                // Copy でない局所変数の値渡し (move) の注釈 (借用・move の検査用。設計_KIR.md 24 章)。
                if let Ok(t) = self.src_ty(e) {
                    if !self.src_is_copy(&t) {
                        self.own_emit(&segs[0], s, kir::OwnKind::Consume);
                    }
                    // 局所の配列 (`{ptr, len}`) を値として読む: 写す (意味の基準 V1)。添字・`&`・`for` は別の経路で写さない。
                    if matches!(t, Src::Array(..)) && self.is_fat(self.vty(v)) {
                        v = self.array_copy(v, &t, line)?;
                    }
                }
                return Ok(v);
            }
            if segs[0] == "None" {
                return self.none_val(e);
            }
        }
        // `x.f.g`: 局所変数 x のフィールドの読み出し
        if segs.len() > 1 {
            if let Some(s) = self.lookup(&segs[0]) {
                let base = self.read_slot(s);
                let v = self.field_path(base, &segs[1..], line)?;
                // Copy でないフィールドの値渡し: 部分的な move (義務は果たし、別のフィールドの move は許す。注釈)。
                // Copy のフィールドの読みは move 済みの値の読みになる (`use`)。
                if let Ok(t) = self.src_ty(e) {
                    if !self.src_is_copy(&t) {
                        self.own_emit(&segs[0], s, kir::OwnKind::Part);
                    } else {
                        self.own_emit(&segs[0], s, kir::OwnKind::Use);
                    }
                }
                if coll::owns(self, self.vty(v)) {
                    // 所有物のフィールドを値として使う: 部分的な移動 (設計_KIR.md 13.7)
                    return coll::field_move(self, s, &segs[1..], line);
                }
                return Ok(v);
            }
        }
        if !matches!(nf(e).get(1), Some(V::Nil) | None) {
            return self.err(line, "型引数付きの名前は段階 1 の対象外");
        }
        let resolved = self.path_res(e);
        if matches!(&resolved, Some(r) if !r.rest.is_empty()) {
            return self.err(line, format!("名前 {} は段階 1 の対象外 (名前の一部だけが解決される)", segs.join(".")));
        }
        match resolved.map(|r| r.target) {
            Some(Tgt::Const(ci)) => self.const_val(ci, e),
            Some(Tgt::Variant(en, vn)) => self.variant_value(&en, &vn, Some(e), line),
            // 関数の項目を値として使う: クロージャと同じ `unit` の印 (呼び先は鍵で決まる。種類は `coll::fn_item_kind`)。
            Some(Tgt::Fn(_)) if coll::fn_item_kind(self, e).is_some() => Ok(self.unit()),
            _ => self.err(line, format!("名前 {} は段階 1 の対象外", segs.join("."))),
        }
    }

    /// 整数か bool のリテラルで書かれた定数 (`const f.N: u64 = 27u64`) と、
    /// 文字列のリテラルで書かれた定数 (`const f.CONFIG: &str = "..."`) を値として扱う。
    /// 定数の値はコンパイル時に分かるので、使う場所で値を作る。
    fn const_val(&mut self, ci: usize, e: &V) -> LR<VId> {
        let c = &self.p.defs[ci];
        // `for x in K.split(..)` の `K` は下ろしが作った式 (番号 0) で型表にない。定数の宣言の型を使う。
        let ty = if nid(e) == 0 || nid(e) & crate::tast::PREFIX_BIT != 0 {
            let src = from_v(&c.ret, &HashSet::new());
            match coll::value_ty(self, &src).or_else(|| self.conv_t(&src)) {
                Some(t) => t,
                None => return self.err(nline(e), format!("定数 {} の型が決まらない", c.name)),
            }
        } else {
            self.ty_of(e)?
        };
        // const は使うたびに新しい値 (意味の基準 V3) なので、内部可変の値への書き込みは残らない。木走査は 1 度だけ評価して覚えるので
        // 結果が食い違う。検査器が拒むまで、理由を出して下ろさない。
        if c.kw != "static" && sync_lower::has_interior(self, ty) {
            return self.err(nline(e), format!("定数 {} の型が内部可変の値 (Atomic・Mutex) を持つ (const は使うたびに新しい値で書き込みが残らない。static にする)", c.name));
        }
        match c.init.as_ref() {
            Some(init) if nname(init) == "Lit" && st(&nf(init)[0]) == "int" && ty.is_int() => {
                let v = parse_int(&nf(init)[1]).ok_or_else(|| "定数の値が扱えない".to_string())?;
                if !ty.in_range(v) && ty != Ty::U128 {
                    return self.err(nline(e), "定数の値が型の範囲にない");
                }
                Ok(self.emit(ty, Op::Const(v)))
            }
            // 浮動小数の定数 (`f64.from_bits(0x7ff8000000000000u64)`): ビット列の整数定数を `Bitcast` で浮動小数にする。
            Some(init) if ty.is_float() && nname(init) == "Call" && matches!(nname(&nf(init)[0]), "Path")
                && strs(&nf(&nf(init)[0])[0]) == [ty.name().to_string(), "from_bits".to_string()]
                && items(&nf(init)[1]).len() == 1
                && nname(&items(&nf(init)[1])[0]) == "Lit" && st(&nf(&items(&nf(init)[1])[0])[0]) == "int" => {
                let bits = parse_int(&nf(&items(&nf(init)[1])[0])[1]).ok_or_else(|| "定数の値が扱えない".to_string())?;
                let src = if ty == Ty::F64 { Ty::U64 } else { Ty::U32 };
                let a = self.emit(src, Op::Const(bits));
                Ok(self.emit(ty, Op::Bitcast { src, a }))
            }
            Some(init) if nname(init) == "Lit" && st(&nf(init)[0]) == "str" && ty == self.fat_ty() => {
                coll::str_lit(self, init)
            }
            // 整数リテラルのフィールドだけの構造体リテラルの定数 (`std.alloc.SYSTEM = std.alloc.System { id: 0u8 }`)。
            Some(init) if nname(init) == "StructLit" && items(&nf(init)[1]).iter().all(|it| matches!(it, V::L(xs) if nname(&xs[1]) == "Lit" && st(&nf(&xs[1])[0]) == "int")) => {
                let Ty::Agg(ai) = ty else { return self.err(nline(e), format!("定数 {} の型が構造体でない", c.name)) };
                let crate::kir::AggKind::Struct(decl) = self.agg_def(ai).kind else { return self.err(nline(e), format!("定数 {} の型が構造体でない", c.name)) };
                let mut vals: Vec<Option<VId>> = vec![None; decl.len()];
                for it in items(&nf(init)[1]) {
                    let V::L(xs) = it else { return self.err(nline(e), format!("定数 {} の形が対象外", c.name)) };
                    let (fname, val) = (st(&xs[0]), &xs[1]);
                    let k = decl.iter().position(|x| x.name == fname);
                    match (k, nname(val)) {
                        (Some(k), "Lit") if st(&nf(val)[0]) == "int" && decl[k].ty.is_int() => {
                            let v = parse_int(&nf(val)[1]).ok_or_else(|| "定数の値が扱えない".to_string())?;
                            if !decl[k].ty.in_range(v) {
                                return self.err(nline(e), "定数の値が型の範囲にない");
                            }
                            vals[k] = Some(self.emit(decl[k].ty, Op::Const(v)));
                        }
                        _ => return self.err(nline(e), format!("定数 {} は段階 1 の対象外 (整数のフィールドだけ)", c.name)),
                    }
                }
                let Some(fields) = vals.into_iter().collect::<Option<Vec<VId>>>() else {
                    return self.err(nline(e), format!("定数 {} のフィールドが足りない", c.name));
                };
                Ok(self.emit(ty, Op::Make { variant: None, fields }))
            }
            // 浮動小数のリテラルの定数 (`const demo.H: f32 = 36.0f32`): 型は宣言の型 (式の型は型表に無い)。
            Some(init) if ty.is_float() && nname(init) == "Lit" && st(&nf(init)[0]) == "float" => {
                let x = st(&nf(init)[2]).parse::<f64>().unwrap_or(0.0);
                Ok(self.emit(ty, Op::Const(crate::kir_scalar::from_f64(ty, x))))
            }
            // それ以外 (配列・タプル・非整数の欄の構造体など): 定数の式を使う場所で下ろす。
            // 定数はコンパイル時の値なので、式を複製しても意味は変わらない (`const` は値の置き換え)。
            // static は 1 つの場所 (意味の基準 V2): 大域の場所を最初に使うとき 1 度だけ初期化し、そこから読む。
            Some(_) if static_lower::is_place_static(self, ci) => static_lower::read(self, ci, ty, nline(e)),
            // 検査の後に kir_exec で評価したスカラーの値 (const_eval.rs。信頼の変換 5.5 の 2): `Const` 命令にする。
            Some(_) if c.kw == "const" && (ty.is_int() || ty.is_float() || ty == Ty::Bool) && self.p.const_vals.contains_key(&ci) => {
                Ok(self.emit(ty, Op::Const(self.p.const_vals[&ci])))
            }
            Some(init) => {
                // 初期化式は純粋 (意味の基準 V5、状態を持つ static に触れれば検査が E4026 で拒む) なので、使う場所ごとに評価しても 1 度だけの評価と同じ値になる。
                self.tys.ensure(self.p, c);
                let saved = self.const_scope.replace(c.name.clone());
                let r = self.expr(&init.clone());
                self.const_scope = saved;
                match r? {
                    Some(v) => Ok(v),
                    None => self.err(nline(e), format!("定数 {} の式が値を作らない", c.name)),
                }
            }
            None => self.err(nline(e), format!("定数 {} は段階 1 の対象外", c.name)),
        }
    }

    fn bin(&mut self, e: &V) -> LR<Option<VId>> {
        if let Some(done) = self.wrap_bin(e)? {
            return Ok(done);
        }
        if let Some(done) = self.scalar_bin(e)? {
            return Ok(done);
        }
        let f = nf(e);
        let line = nline(e);
        let op = st(&f[0]);
        let (l, r) = (&f[1], &f[2]);
        match op.as_str() {
            "&&" | "||" => self.short_circuit(op == "||", l, r, line),
            "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                if matches!(op.as_str(), "==" | "!=") {
                    if let Some(r) = self.string_eq_locals(l, r, op == "!=")? {
                        return Ok(Some(r));
                    }
                }
                if matches!(op.as_str(), "<" | "<=" | ">" | ">=") {
                    if let Some(r) = self.string_order(l, r, op.as_str(), line)? {
                        return Ok(Some(r));
                    }
                }
                // 手書きの `Drop` を持つ型の `==` / `!=` は参照で比べる (所有を移さない): 場所の式は移さずに読む。
                let drop_cmp = matches!(op.as_str(), "==" | "!=") && self.src_ty(l).ok().and_then(|t| self.conv_t(&t)).is_some_and(|t| self.aggs.borrow().has_user_drop_in(t));
                let Some(a) = (if drop_cmp { self.expr_peek(l)? } else { self.expr(l)? }) else { return Ok(None) };
                let Some(b) = (if drop_cmp { self.expr_peek(r)? } else { self.expr(r)? }) else { return Ok(None) };
                // `Some(c) => c == &y` の `&y` は読んでから比べる。比べる型は emit した値の型で決める。
                // `&str` どうしの `==` / `!=` は、バイト列の等しさ (`str.eq` と同じ)。
                if matches!(op.as_str(), "==" | "!=") && self.is_str_ref(l) && self.is_str_ref(r) {
                    let eq = self.str_eq(a, b)?;
                    return Ok(Some(if op == "==" { eq } else { self.emit(Ty::Bool, Op::Not(eq)) }));
                }
                let (a, b) = self.load_scalar_ref_pair(a, b);
                let t = self.vty(a);
                if self.vty(b) != t {
                    return self.err(line, "比較の両辺の型が違う");
                }
                // 区別型 (C1) は中の整数どうしで比べる (欄は 1 つだけ。順序の比較は集成体には無い)。
                let (a, b, t) = match t {
                    Ty::Agg(ai) => {
                        let d = self.aggs.borrow().defs[ai as usize].clone();
                        match &d.kind {
                            crate::kir::AggKind::Struct(fs) if fs.len() == 1 && (d.name.starts_with("core.num.Wrapping") || d.name.starts_with("core.num.Saturating") || self.p.defs.iter().any(|x| x.distinct && x.name == d.name)) => {
                                let it = fs[0].ty;
                                (self.emit(it, Op::Field { a, off: 0 }), self.emit(it, Op::Field { a: b, off: 0 }), it)
                            }
                            _ => (a, b, t),
                        }
                    }
                    _ => (a, b, t),
                };
                if matches!(op.as_str(), "==" | "!=") && (matches!(t, Ty::Opt(_) | Ty::Res(..) | Ty::Agg(_))) {
                    let res = self.eq_by_call(l, r, a, b, op == "!=", line)?;
                    // 手書きの `Drop` を持つ一時値 (`f() == g()`) は、比べ終えたら破棄する。
                    if drop_cmp {
                        for (x, v) in [(l, a), (r, b)] {
                            if !matches!(nname(x), "Path" | "Field") && self.cur.is_some() {
                                coll::drop_temp(self, v);
                            }
                        }
                    }
                    return Ok(Some(res));
                }
                // `Option` / `Result` / 構造体・列挙型の `<` / `<=` / `>` / `>=`: 派生の辞書式の順序の関数 (0 / 1 / 2) を 1 と比べる。
                if matches!(op.as_str(), "<" | "<=" | ">" | ">=") && matches!(t, Ty::Opt(_) | Ty::Res(..) | Ty::Agg(_)) {
                    let sa = match self.src_ty(l) {
                        Ok(s) => s,
                        Err(_) => return self.err(line, "順序の比較の左辺の型が分からない"),
                    };
                    let c = self.agg_cmp_usize(&sa, a, b, line, true)?;
                    let one = self.emit(Ty::Usize, Op::Const(1));
                    let cc = match op.as_str() {
                        "<" => Cc::Lt,
                        "<=" => Cc::Le,
                        ">" => Cc::Gt,
                        _ => Cc::Ge,
                    };
                    return Ok(Some(self.emit(Ty::Bool, Op::Cmp { cc, ty: Ty::Usize, a: c, b: one })));
                }
                let cc = match op.as_str() {
                    "==" => Cc::Eq,
                    "!=" => Cc::Ne,
                    "<" => Cc::Lt,
                    "<=" => Cc::Le,
                    ">" => Cc::Gt,
                    _ => Cc::Ge,
                };
                if t.is_ref() || t == Ty::Unit || (t == Ty::Bool && !matches!(cc, Cc::Eq | Cc::Ne)) {
                    return self.err(line, format!("型 {} の比較は段階 1 の対象外", t.name()));
                }
                Ok(Some(self.emit(Ty::Bool, Op::Cmp { cc, ty: t, a, b })))
            }
            "+" | "-" | "*" | "/" | "%" => {
                let t = self.ty_of(e)?;
                if !t.is_int() {
                    return self.err(line, "算術の型が整数ではない");
                }
                // `panics never` の関数でも、正のリテラルでの `/` `%` は溢れも 0 除算も起きない (`x / 2usize`)。
                // 範囲型の `x.get()` (下端が 1 以上。`NonZero` など) で割るのも同じ (`get` は欄の読み出しに下ろすので、検算器が区間を事実にできる)。
                let safe_div = matches!(op.as_str(), "/" | "%") && (pos_int_lit(r) || self.nonzero_get(r));
                // 両辺が整数リテラルで結果が型に収まるなら溢れない (定数の初期化子 `&(3i32 + 4i32)` を使い側へ下ろす形)。
                let lits_fit = t.bits() < 128
                    && [l, r].iter().all(|x| nname(x) == "Lit" && st(&nf(x)[0]) == "int")
                    && parse_int(&nf(l)[1]).zip(parse_int(&nf(r)[1])).is_some_and(|(a, b)| {
                        let v = match op.as_str() { "+" => a.checked_add(b), "-" => a.checked_sub(b), "*" => a.checked_mul(b), _ => None };
                        v.is_some_and(|v| t.in_range(v))
                    });
                let range_fit = t.bits() <= 64 && range_get_fits(op.as_str(), l, r, (t.min(), t.max()), &|g| self.range_of_recv(g));
                let proven = lits_fit || range_fit || (matches!(op.as_str(), "+" | "-") && self.arith_proven(e, t));
                if !safe_div && !proven && !self.def.panics.as_deref().map_or(true, |p| p == "may") {
                    return self.err(line, "panics never の関数に整数演算子 (溢れの検査が要る)");
                }
                let aop = match op.as_str() {
                    "+" => Aop::Add,
                    "-" => Aop::Sub,
                    "*" => Aop::Mul,
                    "/" => Aop::Div,
                    _ => Aop::Rem,
                };
                let Some(a) = self.expr(l)? else { return Ok(None) };
                let Some(b) = self.expr(r)? else { return Ok(None) };
                Ok(Some(self.emit(t, Op::Arith { op: aop, mode: Mode::Trap, a, b })))
            }
            "&" | "|" | "^" => {
                let t = self.ty_of(e)?;
                if t != Ty::Bool {
                    return self.err(line, "整数のビット演算は段階 1 の対象外");
                }
                let bop = match op.as_str() {
                    "&" => BoolOp::And,
                    "|" => BoolOp::Or,
                    _ => BoolOp::Xor,
                };
                let Some(a) = self.expr(l)? else { return Ok(None) };
                let Some(b) = self.expr(r)? else { return Ok(None) };
                Ok(Some(self.emit(Ty::Bool, Op::Bool(bop, a, b))))
            }
            other => self.err(line, format!("演算子 {} は段階 1 の対象外", other)),
        }
    }

    /// `+` / `-` が溢れないと前段が示した節点か (check の `arith_proven` と同じ表。符号なしだけの証明は符号なしの型のときだけ)。
    fn arith_proven(&mut self, e: &V, t: Ty) -> bool {
        let def = self.def;
        let site = self.arith.get_or_insert_with(|| crate::arith_proof::prove(self.p, def)).get(&nid(e));
        site.is_some_and(|s| !s.unsigned_only || !t.signed())
    }

    /// `a && b` / `a || b`。右辺は必要なときだけ評価する。
    fn short_circuit(&mut self, is_or: bool, l: &V, r: &V, line: usize) -> LR<Option<VId>> {
        let Some(a) = self.expr(l)? else { return Ok(None) };
        if self.vty(a) != Ty::Bool {
            return self.err(line, "論理演算の被演算子が bool ではない");
        }
        let (rhs, _) = self.new_block(&[]);
        let (join, jp) = self.new_block(&[Ty::Bool]);
        let k = self.emit(Ty::Bool, Op::Const(is_or as i128));
        if is_or {
            self.branch(a, (join, vec![k]), (rhs, vec![]));
        } else {
            self.branch(a, (rhs, vec![]), (join, vec![k]));
        }
        self.cur = Some(rhs);
        if let Some(b) = self.expr(r)? {
            if self.vty(b) != Ty::Bool {
                return self.err(line, "論理演算の被演算子が bool ではない");
            }
            self.goto(join, vec![b]);
        }
        if self.blocks[join].preds == 0 {
            return Ok(None);
        }
        self.cur = Some(join);
        Ok(Some(jp[0]))
    }

    fn unary(&mut self, e: &V) -> LR<Option<VId>> {
        if let Some(done) = self.scalar_unary(e)? {
            return Ok(done);
        }
        let f = nf(e);
        let line = nline(e);
        let op = st(&f[0]);
        match op.as_str() {
            "-" => {
                let t = self.ty_of(e)?;
                if !(t.is_int() && t.signed()) {
                    return self.err(line, "単項 - は符号付き整数だけ段階 1 の対象");
                }
                if !self.def.panics.as_deref().map_or(true, |p| p == "may") {
                    return self.err(line, "panics never の関数に単項 - (溢れの検査が要る)");
                }
                let Some(a) = self.expr(&f[1])? else { return Ok(None) };
                Ok(Some(self.emit(t, Op::Neg { a, mode: Mode::Trap })))
            }
            "!" => {
                let t = self.ty_of(e)?;
                if t != Ty::Bool {
                    return self.err(line, "整数のビット反転は段階 1 の対象外");
                }
                let Some(a) = self.expr(&f[1])? else { return Ok(None) };
                Ok(Some(self.emit(Ty::Bool, Op::Not(a))))
            }
            "&" | "&mut" => self.addr_of(e),
            "*" => {
                let Some(v) = self.deref(e)? else { return Ok(None) };
                // 配列の参照外し (`*r`) を値として読む: 写す (意味の基準 V1。`&*r`・`(*r)[i]` はこの経路を通らない)。
                if let Some(t @ Src::Array(_, Some(n))) = self.deref_src(e) {
                    let fat = if self.is_fat(self.vty(v)) {
                        Some(v)
                    } else if matches!(self.vty(v), Ty::Ptr(k) if k != 0) {
                        // 固定長の列の番地 (`&[T; N]` の引数) は、そのまま写す (`array_copy` が番地から読む)。
                        Some(v)
                    } else if self.vty(v) == Ty::Ptr(0) {
                        // `&[T; N]` の引数は番地だけで持つ: 長さを足して `{ptr, len}` にする。
                        let len = self.emit(Ty::Usize, Op::Const(n as i128));
                        let ft = self.fat_of_elem_src(&t);
                        Some(self.emit(ft, Op::Make { variant: None, fields: vec![v, len] }))
                    } else {
                        None
                    };
                    if let Some(fat) = fat {
                        return Ok(Some(self.array_copy(fat, &t, line)?));
                    }
                }
                Ok(Some(v))
            }
            other => self.err(line, format!("単項演算子 {} は段階 1 の対象外", other)),
        }
    }

    /// `x.m(..)` / `x.f.m(..)` の受け手の文字列の種類 (`&str` / `String`)。局所の種類、または欄の型から決める。
    fn str_kind_of_path(&self, s: usize, segs: &[String]) -> Option<coll::Kind> {
        if segs.len() == 2 {
            if let Some(k) = self.coll.kinds.get(&s) {
                if matches!(k, coll::Kind::String | coll::Kind::Str) {
                    return Some(k.clone());
                }
            }
            // 種類を結び付けていない局所: `&str` の値 (fat) か、`String` のヘッダ (集成体 `vec` の値・借用の番地)。
            let t = self.slots[s].1;
            let plain_vec = |n: &str| n == "vec";
            return match t {
                t if coll::is_str_value(self, t) => Some(coll::Kind::Str),
                Ty::Agg(i) | Ty::Ref(_, kir::Pointee::Agg(i)) if plain_vec(&self.aggs.borrow().defs[i as usize].name) => Some(coll::Kind::String),
                Ty::Ptr(_) => Some(coll::Kind::String),
                _ => None,
            };
        }
        let mut t = own::field_src(self, s, &segs[1..segs.len() - 1])?;
        while let Src::Ref(_, i, _) = t {
            t = *i;
        }
        match t {
            Src::Prim(p) if p == "str" => Some(coll::Kind::Str),
            Src::Named(n, _, _) if n == "alloc.string.String" => Some(coll::Kind::String),
            _ => None,
        }
    }

    fn call(&mut self, e: &V) -> LR<Option<VId>> {
        if let Some(r) = self.const_str_call(e) {
            return r;
        }
        if let Some(r) = self.const_scalar_call(e) {
            return r;
        }
        if let Some(r) = self.trait_side_call(e) {
            return r;
        }
        if let Some(r) = dyn_lower::try_call(self, e) {
            return r;
        }
        if let Some(r) = sync_lower::local_mutex_call(self, e) {
            return r;
        }
        if let Some(r) = coll::try_call(self, e) {
            return r;
        }
        if let Some(r) = self.indirect_call(e) {
            return r;
        }
        if let Some(r) = self.check_call(e) {
            return r;
        }
        if let Some(r) = self.panic_call(e) {
            return r;
        }
        if let Some(r) = self.unwrap_path(e) {
            return r;
        }
        if let Some(r) = sync_lower::sync_call(self, e) {
            return r;
        }
        if let Some(r) = chan_lower::chan_call(self, e) {
            return r;
        }
        if let Some(r) = self.user_path_call(e) {
            return r;
        }
        if let Some(done) = self.scalar_call(e)? {
            return Ok(done);
        }
        if let Some(r) = self.builtin_call(e) {
            return r;
        }
        if let Some(r) = ffi_lower::ffi_call(self, e) {
            return r;
        }
        let f = nf(e);
        let line = nline(e);
        let callee = &f[0];
        if nname(callee) != "Path" {
            return self.err(line, "式を呼ぶ形は段階 1 の対象外");
        }
        let segs = strs(&nf(callee)[0]);
        let args = items(&f[1]);
        // `std.task.block_on` / `spawn_local` / `yield_now` (仕様 5.6)。
        if let Some(r) = task_lower::path_call(self, &segs, args, line) {
            return r;
        }
        // `std.thread.spawn(allocator, closure)`。
        if segs == ["std", "thread", "spawn"] || segs == ["std", "thread", "spawn_deep"] {
            let Some(r) = thread_lower::spawn_call(self, e, &segs, args, line) else {
                return self.err(line, "std.thread.spawn は段階 1 の対象外");
            };
            return r;
        }
        // `x.m(..)` (x は利用者の集成体の局所変数で、`m` がそのメソッド): 受け手は局所の番地 (Kasane 版の HashMap など)。
        if segs.len() == 2 {
            if let Some(s) = self.lookup(&segs[0]) {
                let rt = self.slots[s].1;
                if let Some(di) = self.method_of_ty(rt, &segs[1]) {
                    let args = items(&f[1]).to_vec();
                    return self.call_method(e, di, method_lower::Place::Path(vec![segs[0].clone()]), &args);
                }
            }
        }
        // `x.f.v.len()`: 構造体のフィールドの Vec / String の長さ (x は参照またはスタックスロットの構造体)
        if segs.len() >= 3 && matches!(segs[segs.len() - 1].as_str(), "len" | "is_empty") && args.is_empty() {
            if let Some(s) = self.lookup(&segs[0]) {
                if let Some(v) = self.vec_field_len(s, &segs, line)? {
                    return Ok(Some(v));
                }
            }
        }
        // `x.m(..)` / `x.f.m(..)`: 局所変数 x (またはそのフィールド) の整数メソッド (wrapping_* だけ)
        if segs.len() >= 2 {
            if let Some(s) = self.lookup(&segs[0]) {
                let base = self.read_slot(s);
                let recv = if segs.len() > 2 { self.field_path(base, &segs[1..segs.len() - 1], line)? } else { base };
                let rt = self.vty(recv);
                if is_net_ty(self, rt) {
                    let meth = net_meth(&segs[segs.len() - 1]);
                    if matches!(meth.as_str(), "accept" | "read" | "write" | "flush" | "close" | "local_port" | "set_read_timeout" | "set_write_timeout" | "set_read_deadline" | "set_write_deadline" | "clear_deadlines" | "set_nodelay" | "accept_timeout" | "shutdown" | "peer_addr_raw" | "local_addr_raw" | "send_to" | "recv_from_raw" | "read_try" | "write_try" | "fd") {
                        // 値の受け手 (`self`) のメソッドは move (.sig から決める。G11)。
                        if self.sig_takes_self_by_value(rt, &meth) {
                            self.own_emit(&segs[0], s, if segs.len() == 2 { crate::kir::OwnKind::Consume } else { crate::kir::OwnKind::Part });
                        }
                        let args = items(&f[1]).to_vec();
                        return net_method(self, e, &meth, recv, rt, &args, line);
                    }
                }
                if is_proc_ty(self, rt) {
                    let meth = segs[segs.len() - 1].clone();
                    let args = items(&f[1]).to_vec();
                    if let Some(r) = proc_method(self, &meth, recv, rt, &args, line)? {
                        // 値の受け手 (`self`) のメソッドは move (.sig から決める。G11)。
                        if self.sig_takes_self_by_value(rt, &meth) {
                            self.own_emit(&segs[0], s, if segs.len() == 2 { crate::kir::OwnKind::Consume } else { crate::kir::OwnKind::Part });
                        }
                        return Ok(Some(r));
                    }
                }
                if is_fs_ty(self, rt) {
                    let meth = segs[segs.len() - 1].clone();
                    if matches!(meth.as_str(), "close" | "flush" | "read" | "sync" | "write" | "open_file_beneath" | "create_beneath" | "append_beneath" | "open_dir_beneath" | "open_path_beneath" | "read_dir_raw" | "remove_beneath" | "remove_dir_beneath" | "make_dir_beneath" | "rename_beneath" | "temp_beneath") {
                        if self.sig_takes_self_by_value(rt, &meth) {
                            self.own_emit(&segs[0], s, if segs.len() == 2 { crate::kir::OwnKind::Consume } else { crate::kir::OwnKind::Part });
                        }
                        let args = items(&f[1]).to_vec();
                        return fs_method(self, e, &meth, recv, rt, &args, line);
                    }
                }
                let meth = segs[segs.len() - 1].clone();
                if meth == "clone" {
                    if let Ok(src) = self.src_ty(e) {
                        if let Some(v) = self.clone_copy_opt(&src, recv, rt) {
                            return Ok(Some(v));
                        }
                    }
                    return self.lower_clone(line, recv, rt);
                }
                // `task.join_task()`: 実行器のタスクの結果を取り出す (中断点、仕様 5.6)。
                if meth == "join_task" && args.len() == 0 {
                    if let Some(r) = task_lower::join_call(self, recv, rt, line) {
                        return r;
                    }
                }
                // `task.cancel()`: 実行器のタスクを取り消す (仕様 5.6 の第 4 段)。
                if meth == "cancel" && args.len() == 0 {
                    if let Some(r) = task_lower::cancel_call(self, recv, rt, line) {
                        return r;
                    }
                }
                // `handle.join()`: スレッドの結果を取り出す。
                if meth == "join" {
                    if args.len() != 0 {
                        return self.err(line, "join の引数は取れない");
                    }
                    if let Some(r) = thread_lower::join_call(self, e, recv, rt, line) {
                        // `join` は値の受け手 (move。.sig から決める。G11)。スレッドの値を取り出すとき、束縛の義務を果たす。
                        if self.sig_takes_self_by_value(rt, "join") {
                            self.own_emit(&segs[0], s, if segs.len() == 2 { crate::kir::OwnKind::Consume } else { crate::kir::OwnKind::Part });
                        }
                        return r;
                    }
                }
                // `&u32` / `&mut u32` の受け手は、整数メソッドの前に参照を外す (自動の参照外し)
                let (recv, rt) = match rt {
                    Ty::Ref(_, p) if p.ty().is_int() || p.ty().is_float() => (self.emit(p.ty(), Op::Load(recv)), p.ty()),
                    _ => (recv, rt),
                };
                if let Some(r) = self.num_call_on(e, recv, rt, &meth, &items(&f[1]).to_vec())? {
                    return Ok(r);
                }
                if meth == "try_clone" && args.is_empty() && rt.is_int() {
                    return self.int_cmp_named("try_clone", recv, recv, line);
                }
                // 所有物を持たない構造体・列挙型 (derive の TryClone) の `try_clone`: 値のコピーを `Ok` に包む。
                if meth == "try_clone" && args.is_empty() {
                    if let Some(r) = coll::plain_try_clone(self, e, recv, rt) {
                        return Ok(Some(r));
                    }
                }
                if matches!(meth.as_str(), "cmp" | "eq" | "partial_cmp") && args.len() == 1 && rt.is_int() {
                    let Some(b) = self.expr(&args[0])? else { return Ok(None) };
                    return self.int_cmp_named(&meth, recv, b, line);
                }
                if meth == "hash" && args.len() == 1 && rt.is_int() {
                    let Some(st) = self.expr(&args[0])? else { return Ok(None) };
                    return Ok(Some(self.int_hash(recv, st, line)?));
                }
                if matches!(meth.as_str(), "min" | "max") && args.len() == 1 && matches!(rt, Ty::Agg(_) | Ty::Ref(_, Pointee::Agg(_))) && !self.aggs.borrow().is_vec(rt) && self.str_kind_of_path(s, &segs).is_none() {
                    if let Ok(sa) = self.src_ty(&f[0]) {
                        return Ok(self.agg_minmax_call(sa, recv, &args[0], meth == "max", line)?);
                    }
                }
                if meth == "eq" && args.len() == 1 && matches!(rt, Ty::Opt(_) | Ty::Res(..) | Ty::Agg(_) | Ty::Ref(_, Pointee::Agg(_))) && !self.aggs.borrow().is_vec(rt) && self.str_kind_of_path(s, &segs).is_none() {
                    if let Ok(sa) = self.src_ty(&f[0]) {
                        return self.agg_eq_call(sa, recv, &args[0], line);
                    }
                }
                if meth == "hash" && args.len() == 1 && matches!(rt, Ty::Opt(_) | Ty::Res(..) | Ty::Agg(_) | Ty::Ref(_, Pointee::Agg(_))) && !self.aggs.borrow().is_vec(rt) && self.str_kind_of_path(s, &segs).is_none() {
                    if let Ok(sa) = self.src_ty(&f[0]) {
                        return self.agg_hash_call(sa, recv, &args[0], line);
                    }
                }
                // `&str` の値 (fat、または `&&str` の番地) の `eq` / `hash`: 文字列の下ろし。
                if matches!(meth.as_str(), "eq" | "hash" | "cmp" | "partial_cmp" | "try_clone" | "as_str") {
                    if let Some(k) = self.str_kind_of_path(s, &segs) {
                        let args = items(&f[1]).to_vec();
                        return coll::method_on(self, e, line, None, k, recv, &meth, &args);
                    }
                }
                // `Option` / `Result` / 構造体・列挙型の `cmp` / `partial_cmp`。
                if matches!(meth.as_str(), "cmp" | "partial_cmp") && args.len() == 1 && matches!(rt, Ty::Opt(_) | Ty::Res(..) | Ty::Agg(_) | Ty::Ref(..)) {
                    if let Ok(sa) = self.src_ty(&f[0]) {
                        return self.agg_cmp_call(e, sa, recv, &args[0], line, meth == "partial_cmp");
                    }
                }
                // `x.f.checked_*(..)` / `x.f.trunc_to_*()`: フィールドの数値の受け手。
                if enum_lower::is_checked_name(&meth) {
                    let args = items(&f[1]).to_vec();
                    return self.checked_with(e, recv, &meth, &args);
                }
                let aop = match meth.as_str() {
                    "wrapping_add" => Aop::Add,
                    "wrapping_sub" => Aop::Sub,
                    "wrapping_mul" => Aop::Mul,
                    m if matches!(rt, Ty::Agg(_)) => {
                        return self.err(line, format!("メソッド {} は段階 1 の対象外 (利用者の型のメソッド呼び出しは未対応。&mut の受け手は参照の対応が要る)", m))
                    }
                    m => return self.err(line, format!("メソッド {} は段階 1 の対象外", m)),
                };
                if !rt.is_int() || args.len() != 1 {
                    return self.err(line, format!("メソッド {} の受け手や引数が段階 1 の対象外", meth));
                }
                let Some(b) = self.expr(&args[0])? else { return Ok(None) };
                if self.vty(b) != rt {
                    return self.err(line, "wrapping_* の引数の型が受け手と違う");
                }
                return Ok(Some(self.emit(rt, Op::Arith { op: aop, mode: Mode::Wrap, a: recv, b })));
            }
        }
        let resolved = self.path_res(callee);
        // `E.V.m(..)`: 列挙子の値へのメソッド呼び出し。解決は `E.V` で止まり、残りの名前 (`m`) を落とすと別の値になる。
        if let Some(r) = &resolved {
            if let (Tgt::Variant(en, _), false) = (&r.target, r.rest.is_empty()) {
                let en = en.clone();
                if r.rest.len() == 1 {
                    if let Some(res) = self.variant_method_call(e, &en, &r.rest[0].clone()) {
                        return res;
                    }
                }
                return self.err(line, format!("呼び出し {} (列挙子の値のメソッド) は段階 1 の対象外", segs.join(".")));
            }
        }
        let target = resolved.map(|r| r.target);
        if matches!(&target, Some(Tgt::Native(n)) if n == "std.io.print_line") || matches!(&target, Some(Tgt::Sig(di) | Tgt::Fn(di)) if self.p.defs[*di].name == "std.io.print_line") {
            return self.print_line(args, line);
        }
        let callee_name = segs.join(".");
        // `std.alloc.SYSTEM.alloc(..)` / `sys.dealloc(..)` / `sys.realloc(..)` (`sys: std.alloc.System`): ヒープの確保・解放。
        if matches!(segs.last().map(|s| s.as_str()), Some("alloc" | "dealloc" | "realloc")) {
            let is_sys = segs.len() == 4 && segs[..3] == ["std", "alloc", "SYSTEM"]
                || segs.len() == 2 && self.lookup(&segs[0]).is_some_and(|s| matches!(self.slots[s].1, Ty::Agg(a) if self.aggs.borrow().defs[a as usize].name == "std.alloc.System"));
            if is_sys {
                return buf::system_alloc(self, e, &segs[segs.len() - 1].clone(), args, line);
            }
        }
        // R2: 範囲の表が空なら、公開の std.net (範囲の照合の Kasane の本体) を通らず OS の取得 (`std.net.*os_*`) へ直に下ろす。
        let net_os = callee_name.replacen("os_", "", 1);
        let net_direct = callee_name.contains(".os_") || net_table().is_empty();
        if net_direct && matches!(net_os.as_str(), "std.net.listen" | "std.net.connect") {
            return net_call(self, e, net_os == "std.net.listen", line);
        }
        if matches!(callee_name.as_str(), "std.io.stdin" | "std.io.stdout" | "std.io.stderr") {
            return std_stream_call(self, &callee_name, args, line);
        }
        if net_direct && matches!(net_os.as_str(), "std.net.resolve_raw" | "std.net.UdpSocket.bind" | "std.net.connect_timeout") {
            return net_free_call(self, e, &net_os, line);
        }
        if callee_name == "std.net.scope_table_raw" {
            let bytes = net_table().into_bytes();
            let data = self.emit(Ty::Ptr(0), Op::StaticBytes(bytes.clone()));
            let n = self.emit(Ty::Usize, Op::Const(bytes.len() as i128));
            let fat = self.fat_ty();
            return Ok(Some(self.emit(fat, Op::Make { variant: None, fields: vec![data, n] })));
        }
        if callee_name == "std.net.os_own_port" {
            let [a] = args else { return self.err(line, "std.net.os_own_port の引数は 1 個のはず") };
            let Some(p) = self.expr(a)? else { return Ok(None) };
            return Ok(Some(self.emit(Ty::Bool, Op::NetSys { kind: kir::NetK::OwnPort, args: vec![p] })));
        }
        // R1: 範囲の表が空なら、公開の std.fs (範囲の照合の Kasane の本体) を通らず OS の取得 (`std.fs.os_*` と同じ命令) へ直に下ろす
        // (範囲を書かないプログラムの KIR を変えない)。表があれば本体を下ろす。
        if let Some(os) = fs_os_name(&callee_name) {
            if callee_name.starts_with("std.fs.os_") || fs_table().is_empty() {
                return fs_call(self, e, os, args, line);
            }
        } else if matches!(callee_name.as_str(), "std.fs.read_to_end" | "std.fs.open_beneath_raw" | "std.fs.stat_fd_raw" | "std.fs.os_cwd" | "std.fs.scope_table_raw") {
            return fs_call(self, e, &callee_name, args, line);
        }
        // `std.task.Task.cancel(h)` は `h.cancel()` と同じ (fmt/fix が書き換える前後で下ろしが変わらないように)。
        if callee_name == "std.task.Task.cancel" && args.len() == 1 {
            let t = self.ty_of(&args[0])?;
            if task_lower::is_task_ty(self, t) {
                let Some(a) = self.expr(&args[0])? else { return Ok(None) };
                if let Some(r) = task_lower::cancel_call(self, a, t, line) {
                    return r;
                }
            }
        }
        if callee_name == "std.process.Command.new" {
            return proc_call(self, args, line);
        }
        if callee_name == "std.process.exit" {
            return self.process_exit(args, line);
        }
        // `std.process.abort()` は終了コード 101 の exit (VM・ネイティブ・木走査で同じ。細分化 5.5、段 2a の EF15)。
        if callee_name == "std.process.abort" && args.is_empty() {
            let c = self.emit(Ty::I32, Op::Const(101));
            self.emit(Ty::Unit, Op::Exit { code: c });
            self.terminate(Term::Unreachable);
            return Ok(None);
        }
        if let Some(r) = env_call(self, e, &callee_name, args, line)? {
            return Ok(Some(r));
        }
        if let Some(Tgt::Variant(en, vn)) = &target {
            let (en, vn) = (en.clone(), vn.clone());
            return self.variant_call(e, &en, &vn);
        }
        // `HashMap::new(a)` / `BtreeMap::new(a)` (組み込みの宣言だけ) は、Kasane 版の `new_empty` (本体あり) を呼ぶ。
        if matches!(callee_name.as_str(), "alloc.collections.HashMap.new" | "alloc.collections.BtreeMap.new") {
            let alt: Vec<String> = format!("{}_empty", callee_name).split('.').map(String::from).collect();
            let Some(Tgt::Fn(di)) = self.p.lookup_fqn(&alt.join(".")) else {
                return self.err(line, format!("{} の Kasane 版がない", callee_name));
            };
            return self.call_def(e, di, args, line);
        }
        // `core.option.Option.map(o, f)` / `and_then(o, f)` (完全修飾の呼び出し)。
        if matches!(callee_name.as_str(), "core.option.Option.map" | "core.option.Option.and_then") && args.len() == 2 {
            let Some(recv) = self.expr(&args[0])? else { return Ok(None) };
            if matches!(self.vty(recv), Ty::Opt(_)) {
                return self.opt_map(e, recv, callee_name.ends_with("and_then"), &args[1..], false);
            }
        }
        if matches!(callee_name.as_str(), "core.option.Option.unwrap_or" | "core.result.Result.unwrap_or") && args.len() == 2 {
            let Some(recv) = self.expr(&args[0])? else { return Ok(None) };
            if matches!(self.vty(recv), Ty::Opt(_) | Ty::Res(..)) {
                return self.optres_on(e, recv, false, "unwrap_or", &args[1..]);
            }
        }
        if target.is_none() && segs.len() == 1 {
            if let Some(_s) = self.lookup(&segs[0]) {
                // パターンで得た関数値などは `unreachable` にすると誤った機械語になる (Mythos6 FV1)。下ろせないとして退避させる。
                return self.err(line, format!("局所 {} の関数値の呼び出しは段階 1 の対象外", segs[0]));
            }
        }
        let Some(Tgt::Fn(di)) = target else {
            return self.err(line, format!("呼び出し {} は段階 1 の対象外", segs.join(".")));
        };
        self.call_def(e, di, args, line)
    }

    /// 関数の定義 `di` への呼び出し (総称関数は型引数を推論して単相インスタンスにする)。
    /// 関数値 (`fn(A) -> R` 型の局所・欄・式) の呼び出し: `calli`。呼び先は実行時の値で決まり、効果は関数の型が宣言したもの。
    /// 関数の項目 (`p.inc(..)`) と、静的に呼び先が分かる局所 (クロージャの種類を持つもの) は、今までの直接呼び出しの経路が扱う。
    fn indirect_call(&mut self, e: &V) -> Option<LR<Option<VId>>> {
        let f = nf(e);
        let callee = &f[0];
        if coll::is_fn_item(self, callee) {
            return None;
        }
        let mut ft = None;
        if nname(callee) == "Path" {
            let segs = strs(&nf(callee)[0]);
            let s = self.lookup(&segs[0])?;
            if matches!(self.coll.kinds.get(&s), Some(coll::Kind::Closure { .. })) {
                return None;
            }
            if segs.len() == 1 {
                ft = self.coll.fnptr_tys.get(&s).cloned();
            }
        }
        let t = ft.or_else(|| coll::table_ty(self, callee));
        let Some(Src::Closure { args, ret, cap: crate::types::Cap::Fn | crate::types::Cap::Own, id: None, eff }) = t else { return None };
        Some(self.indirect_call_with(e, &args, &ret, &eff))
    }

    fn indirect_call_with(&mut self, e: &V, targs: &[Src], tret: &Src, eff: &crate::types::Eff) -> LR<Option<VId>> {
        let line = nline(e);
        let f = nf(e);
        let args = items(&f[1]).to_vec();
        let mut pts = vec![];
        for t in targs {
            match coll::sig_ty(self, t) {
                Some(x) => pts.push(x),
                None => return self.err(line, "関数値の引数の型は段階 1 の対象外"),
            }
        }
        let rt = match tret {
            Src::Unit => Ty::Unit,
            Src::Never => return self.err(line, "戻らない関数値の呼び出しは段階 1 の対象外"),
            t => match coll::sig_ty(self, t) {
                Some(x) => x,
                None => return self.err(line, "関数値の戻り値の型は段階 1 の対象外"),
            },
        };
        if pts.len() != args.len() {
            return self.err(line, "関数値の引数の個数が違う");
        }
        // 呼ぶだけでは移さない (環境つきの関数値は所有の値): 局所変数の値は移さずに読む。
        let callee_slot = if nname(&f[0]) == "Path" { Some(strs(&nf(&f[0])[0])).filter(|s| s.len() == 1).and_then(|s| self.lookup(&s[0]).map(|sl| (s[0].clone(), sl))) } else { None };
        let fv = match callee_slot {
            Some((n, sl)) => {
                self.own_emit(&n, sl, kir::OwnKind::Use);
                coll::path_peek(self, sl)
            }
            None => match self.expr(&f[0])? {
                Some(v) => v,
                None => return Ok(None),
            },
        };
        // 効果は値の型の署名 (`fn#`) が持つ。呼び出しの位置の型の効果と同じ署名でなければ下ろさない (署名で照らす前提が崩れる)。
        if self.vty(fv) != self.aggs.borrow_mut().fn_val_ty(eff) {
            return self.err(line, "関数値の呼び出し: 値の型が呼び出しの位置の関数値の型 (fn#) と違う");
        }
        let mut vs = vec![];
        for a in &args {
            match self.expr(a)? {
                Some(v) => {
                    coll::tmp_hold(self, v);
                    vs.push(v)
                }
                None => {
                    coll::tmp_release(self, &vs);
                    return Ok(None);
                }
            }
        }
        coll::tmp_release(self, &vs);
        let vs = self.coerce_args(vs, &pts);
        for (v, pt) in vs.iter().zip(pts.iter()) {
            if !ty_ok(self.vty(*v), *pt) {
                return self.err(line, "関数値の引数の型が合わない");
            }
        }
        let Some(sig) = self.aggs.borrow().clo_of(self.vty(fv)) else {
            return Ok(Some(self.emit(rt, Op::CallIndirect { f: fv, args: vs })));
        };
        // 組の表現: 環境の番地が null なら番地だけの呼び出し、そうでなければ環境を先頭の引数に足す。
        let code = self.emit(Ty::FnPtr(sig), Op::Field { a: fv, off: 0 });
        let env = self.emit(Ty::Ptr(0), Op::Field { a: fv, off: 8 });
        let null = self.emit(Ty::Ptr(0), Op::Const(0));
        let c = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Ptr(0), a: env, b: null });
        let carry = rt != Ty::Unit;
        let (nb, _) = self.new_block(&[]);
        let (eb, _) = self.new_block(&[]);
        let (jb, jp) = self.new_block(&if carry { vec![rt] } else { vec![] });
        self.branch(c, (nb, vec![]), (eb, vec![]));
        self.cur = Some(nb);
        let r1 = self.emit(rt, Op::CallIndirect { f: code, args: vs.clone() });
        self.goto(jb, if carry { vec![r1] } else { vec![] });
        self.cur = Some(eb);
        let r2 = self.emit(rt, Op::CallIndirect { f: code, args: std::iter::once(env).chain(vs).collect() });
        self.goto(jb, if carry { vec![r2] } else { vec![] });
        self.cur = Some(jb);
        Ok(Some(if carry { jp[0] } else { self.unit() }))
    }

    pub(super) fn call_def(&mut self, e: &V, di: usize, args: &[V], line: usize) -> LR<Option<VId>> {
        let cd = &self.p.defs[di];
        if cd.kw != "fn" || cd.body.is_none() {
            return self.err(line, format!("呼び先 {} は段階 1 の対象外 (メソッド・本体なし)", cd.name));
        }
        let (name, tmap) = if cd.generics.iter().any(|g| g.0 != "life") {
            let tm = self.mono_targs(e, di, args, 0, &nf(e)[2], None)?;
            (self.mono_instance(di, &tm, line)?, tm)
        } else {
            (cd.name.clone(), HashMap::new())
        };
        let gn = mono::tnames(cd);
        // 呼び先の型の中の const パラメータ (`[u8; M]`) の長さを、この呼び出しの束縛で読む。
        let _cs = crate::types::ConstScope::new(mono::const_map(&tmap));
        let mut pts = vec![];
        for (_, t) in &cd.params {
            match coll::sig_ty(self, &mono::subst_ty(&from_v(t, &gn), &tmap)) {
                Some(x) => pts.push(x),
                None => return self.err(line, format!("呼び先 {} の引数の型は段階 1 の対象外", cd.name)),
            }
        }
        // `-> !` の呼び先は戻らない: 結果は持たず、呼び出しの後ろは到達しない (`panic` と同じ扱い)。
        let diverges = !is_nil(&cd.ret) && matches!(mono::subst_ty(&from_v(&cd.ret, &gn), &tmap), Src::Never);
        let rt = if is_nil(&cd.ret) || diverges {
            Ty::Unit
        } else {
            match coll::sig_ty(self, &mono::subst_ty(&from_v(&cd.ret, &gn), &tmap)) {
                Some(x) => x,
                None => return self.err(line, format!("呼び先 {} の戻り値の型は段階 1 の対象外", cd.name)),
            }
        };
        if pts.len() != args.len() {
            return self.err(line, format!("呼び先 {} の引数の個数が違う", cd.name));
        }
        let mut vs = vec![];
        for a in args {
            match self.expr(a)? {
                Some(v) => {
                    coll::tmp_hold(self, v);
                    vs.push(v)
                }
                None => {
                    coll::tmp_release(self, &vs);
                    return Ok(None);
                }
            }
        }
        coll::tmp_release(self, &vs);
        let vs = self.coerce_args(vs, &pts);
        for (v, pt) in vs.iter().zip(pts.iter()) {
            if !ty_ok(self.vty(*v), *pt) {
                return self.err(line, format!("呼び先 {} の引数の型が合わない", name));
            }
        }
        // 前段が `pre` を示した呼び出し (`panics never` の呼ぶ側。検算器が確かめ直す) は実行時の確かめを足さない。
        let (def, p) = (self.def, self.p);
        if !self.arith.get_or_insert_with(|| crate::arith_proof::prove(p, def)).contains_key(&nid(e)) {
            self.contract_pre_check(di, &vs);
        }
        self.callees.insert(name.clone());
        let res = self.emit(rt, Op::Call { callee: name, args: vs });
        if diverges {
            self.terminate(Term::Unreachable);
            return Ok(None);
        }
        Ok(Some(res))
    }

    /// 契約: `panics never` の呼び先の `pre` は、`panics may` の呼ぶ側が呼ぶ直前に実行時に確かめる (違反は決まった形の panic)。
    /// `panics may` の呼び先は入口で自分が確かめる (`contract_fns.rs`)。`panics never` の呼ぶ側は検査 (E4043) が止める。`args` は呼び先の引数の並び。
    pub(super) fn contract_pre_check(&mut self, di: usize, args: &[VId]) {
        let cd = &self.p.defs[di];
        if cd.pre.is_empty() || cd.panics.as_deref() != Some("never") {
            return;
        }
        let (pn, names) = (format!("{}__pre", cd.name), crate::contract_fns::atoms_of(&cd.pre));
        let why = cd.pre.iter().map(|t| t.text()).collect::<Vec<_>>().join(" && ");
        let pa: Vec<VId> = cd.params.iter().zip(args.iter()).filter(|((p, _), _)| names.contains(p)).map(|(_, v)| *v).collect();
        let msg = format!("pre violated in {}: {}", cd.name, why);
        self.contract_check(&pn, pa, msg);
    }

    /// 述語 `pred` (bool を返す) を呼び、偽なら `msg` で panic する。真なら続きのブロックへ進む。
    fn contract_check(&mut self, pred: &str, args: Vec<VId>, msg: String) {
        self.callees.insert(pred.to_string());
        let ok = self.emit(Ty::Bool, Op::Call { callee: pred.to_string(), args });
        let (good, _) = self.new_block(&[]);
        let (bad, _) = self.new_block(&[]);
        self.branch(ok, (good, vec![]), (bad, vec![]));
        self.cur = Some(bad);
        self.emit(Ty::Unit, Op::Panic { msg, arg: None });
        self.terminate(Term::Unreachable);
        self.cur = Some(good);
    }

    /// `std.process.exit(code)`: 終了コード `code` (i32) で戻らずに終わる。後ろは到達しない (`Ok(None)`)。
    fn process_exit(&mut self, args: &[V], line: usize) -> LR<Option<VId>> {
        if args.len() != 1 {
            return self.err(line, "std.process.exit の引数は 1 個のはず");
        }
        let Some(c) = self.expr(&args[0])? else { return Ok(None) };
        if self.vty(c) != Ty::I32 {
            return self.err(line, "std.process.exit の引数は i32 だけ段階 1 の対象");
        }
        self.emit(Ty::Unit, Op::Exit { code: c });
        self.terminate(Term::Unreachable);
        Ok(None)
    }

    /// `std.io.print_line(s)`: `s` と改行を 1 回の書き込み (`write.nl`) で出す (設計_KIR.md 12.2)。失敗したらその `Err` が結果になる。
    fn print_line(&mut self, args: &[V], line: usize) -> LR<Option<VId>> {
        if args.len() != 1 {
            return self.err(line, "std.io.print_line の引数は 1 個のはず");
        }
        let Some(s) = self.expr(&args[0])? else { return Ok(None) };
        let fat = self.fat_ty();
        if self.vty(s) != fat {
            return self.err(line, "std.io.print_line の引数が &str ではない");
        }
        let io = self.aggs.borrow_mut().io_error(self.p).map_err(|e| format!("行 {}: {}", line, e))?;
        let res = Ty::Res(kir::Pay::Unit, kir::Pay::of(io).expect("集成体はペイロードになる"));
        let fd = self.emit(Ty::I32, Op::Const(1));
        let r1 = self.emit(res, Op::Write { fd, data: s, nl: true });
        Ok(Some(r1))
    }

    /// `e.m(args)` (受け手が式の形)。整数の `wrapping_add` / `wrapping_sub` / `wrapping_mul` だけを扱う。
    /// `recv` (参照でもよい) が範囲型の値なら、その区間 (型表の集成体の定義が持つ。局所の名前の受け手は局所の型、それ以外は式の型)。
    fn range_of_recv(&self, recv: &V) -> Option<(i128, i128)> {
        let segs = if nname(recv) == "Path" && nid(recv) & crate::tast::PREFIX_BIT != 0 { Some(strs(&nf(recv)[0])) } else { None };
        let t = match segs {
            Some(s) if s.len() == 1 => self.slots[self.lookup(&s[0])?].1,
            Some(_) => return None,
            None => self.ty_of(recv).ok()?,
        };
        match t {
            Ty::Agg(i) | Ty::Ref(_, Pointee::Agg(i)) => self.agg_def(i).range,
            _ => None,
        }
    }

    /// `x.get()` で `x` が下端 1 以上の範囲型か。
    fn nonzero_get(&self, r: &V) -> bool {
        get_recv(r).is_some_and(|recv| self.range_of_recv(&recv).is_some_and(|(lo, _)| lo >= 1))
    }

    fn mcall(&mut self, e: &V) -> LR<Option<VId>> {
        let f = nf(e);
        let line = nline(e);
        if let Some(done) = self.wrap_rotate(e, &f[0], &st(&f[1]), items(&f[2]))? {
            return Ok(done);
        }
        // `handle.join()`: スレッドの結果を取り出す。
        if st(&f[1]) == "join_task" && items(&f[2]).is_empty() {
            let t = self.ty_of(&f[0])?;
            let Some(a) = self.expr(&f[0])? else { return Ok(None) };
            if let Some(r) = task_lower::join_call(self, a, t, line) {
                return r;
            }
        }
        // `h.cancel()` (仕様 5.6 の第 4 段)。
        // 受け手の型で先に選ぶ (対象外の `cancel` は式を二度評価しないように、ここで止める)。
        if st(&f[1]) == "cancel" && items(&f[2]).is_empty() {
            let t = self.ty_of(&f[0])?;
            if task_lower::is_task_ty(self, t) {
                let Some(a) = self.expr(&f[0])? else { return Ok(None) };
                if let Some(r) = task_lower::cancel_call(self, a, t, line) {
                    return r;
                }
            }
        }
        if st(&f[1]) == "join" {
            let t = self.ty_of(&f[0])?;
            let Some(a) = self.expr(&f[0])? else { return Ok(None) };
            let args = items(&f[2]);
            if args.len() != 0 {
                return self.err(line, "join の引数は取れない");
            }
            if let Some(r) = thread_lower::join_call(self, e, a, t, line) {
                return r;
            }
        }
        if matches!(st(&f[1]).as_str(), "elapsed" | "since" | "as_nanos") {
            let t = self.ty_of(&f[0])?;
            if sync_lower::is_time_method(self, t, &st(&f[1])) {
                let Some(a) = self.expr(&f[0])? else { return Ok(None) };
                let args = items(&f[2]).to_vec();
                return sync_lower::time_mcall(self, a, &st(&f[1]), &args, line);
            }
        }
        if let Some(r) = sync_lower::atomic_mcall(self, e) {
            return r;
        }
        if let Some(r) = self.trait_side_mcall(e) {
            return r;
        }
        if let Some(r) = dyn_lower::try_mcall(self, e) {
            return r;
        }
        if let Some(r) = coll::try_mcall(self, e) {
            return r;
        }
        // `std.net.TcpListener` / `TcpStream` のメソッド (accept / read / write / flush / close)。
        if let Ok(rt) = self.src_ty(&nf(e)[0]) {
            let is_net = match &rt {
                Src::Named(n, _, _) if n == "std.net.TcpListener" || n == "std.net.TcpStream" || n == "std.net.UdpSocket" => true,
                Src::Ref(_, inner, _) => {
                    matches!(&**inner, Src::Named(n, _, _) if n == "std.net.TcpListener" || n == "std.net.TcpStream" || n == "std.net.UdpSocket")
                }
                _ => false,
            };
            if is_net {
                let m = net_meth(&st(&nf(e)[1]));
                if matches!(m.as_str(), "accept" | "read" | "write" | "flush" | "close" | "local_port" | "set_read_timeout" | "set_write_timeout" | "set_read_deadline" | "set_write_deadline" | "clear_deadlines" | "set_nodelay" | "accept_timeout" | "shutdown" | "peer_addr_raw" | "local_addr_raw" | "send_to" | "recv_from_raw" | "read_try" | "write_try" | "fd") {
                    let Some(recv) = self.expr(&nf(e)[0])? else { return Ok(None) };
                    let rt = self.vty(recv);
                    let args = items(&nf(e)[2]).to_vec();
                    return net_method(self, e, &m, recv, rt, &args, nline(e));
                }
            }
        }
        if let Some(r) = self.unwrap_mcall(e) {
            return r;
        }
        if let Some(r) = self.user_mcall(e) {
            return r;
        }
        if let Some(r) = self.builtin_mcall(e) {
            return r;
        }
        if let Some(done) = self.scalar_mcall(e)? {
            return Ok(done);
        }
        let f = nf(e);
        let line = nline(e);
        if !matches!(f.get(3), Some(V::Nil) | None) {
            return self.err(line, "型引数付きのメソッドは段階 1 の対象外");
        }
        let mname = st(&f[1]);
        let args = items(&f[2]);
        let aop = match mname.as_str() {
            "wrapping_add" => Aop::Add,
            "wrapping_sub" => Aop::Sub,
            "wrapping_mul" => Aop::Mul,
            m => return self.err(line, format!("メソッド {} は段階 1 の対象外", m)),
        };
        let t = self.ty_of(&f[0])?;
        if !t.is_int() || args.len() != 1 {
            return self.err(line, "wrapping_* の受け手か引数が段階 1 の対象外");
        }
        let Some(a) = self.expr(&f[0])? else { return Ok(None) };
        let Some(b) = self.expr(&args[0])? else { return Ok(None) };
        if self.vty(b) != t {
            return self.err(line, "wrapping_* の引数の型が受け手と違う");
        }
        Ok(Some(self.emit(t, Op::Arith { op: aop, mode: Mode::Wrap, a, b })))
    }

    /// `{ 文... 末尾の式 }`。末尾が式文なら、その値が block の値になる。
    fn block(&mut self, e: &V) -> LR<Option<VId>> {
        let stmts = items(&nf(e)[0]);
        // クロージャの値は unit で、取り込みと本体は `let` の束縛が式の節から引く。ブロック (if の枝) の値にすると失われる。
        // 値になるクロージャ (取り込みなし) は関数の番地。環境つきは `alloc.closure.pack` を通す (検査器が E4040 で求める)。
        if let Some(s) = stmts.last().filter(|s| nname(s) == "ExprStmt" && nname(&nf(s)[0]) == "Closure") {
            self.coll.closure_val.insert(nid(&nf(s)[0]));
        }
        self.scopes.push(vec![]);
        let mut out: Option<VId> = None;
        let mut diverged = false;
        for (i, s) in stmts.iter().enumerate() {
            let last = i + 1 == stmts.len();
            // デバッガ: 文ごとに、その行の印になる何もしない命令を置く (命令を作らない文 (`s` だけの式など) にも止まれるように)。
            if self.dbg_on && self.cur.is_some() {
                let l = nline(s);
                let (_, col) = crate::parser::unpack_pos(crate::check::nline(s));
                if l != 0 && col != 0 && !self.dbg_cols.iter().any(|c| c.0 == l as u32) {
                    self.dbg_cols.push((l as u32, col as u32));
                }
                if l != 0 {
                    let saved = std::mem::replace(&mut self.cur_line, l as u32);
                    self.unit();
                    self.cur_line = saved;
                }
            }
            let temp_mark = self.coll.temps.len();
            let guard_mark = coll::guard_mark(self);
            let tmp_mark = coll::temps_mark(self);
            // `let r = &temp()` の一時値の寿命は束縛のスコープまで延びる (文の終わりでは尽きない)。
            let extended = nname(s) == "Let" && nf(s).get(3).map_or(false, |init| nname(init) == "Unary" && st(&nf(init)[0]).starts_with('&'));
            let r = self.stmt(s)?;
            // 文の終わりで、束縛されなかった `Mutex` のガードを外す (4.4: 一時の寿命は文の終わり)。
            coll::end_guards(self, guard_mark);
            // `&式` の一時値の手書きの `Drop` も文の終わりに呼ぶ (延長される `let r = &式` はスコープの終わり)。
            if !extended {
                coll::end_stmt_temps(self, tmp_mark);
            }
            // 文の終わりで一時値の寿命が尽きる (借用検査の注釈)。
            for h in self.coll.temps.split_off(temp_mark) {
                if self.cur.is_some() && !extended {
                    self.emit(Ty::Unit, Op::ScopeEnd(h));
                }
            }
            match r {
                St::Div => {
                    diverged = true;
                    break;
                }
                St::Unit => {
                    if last {
                        out = Some(self.unit());
                    }
                }
                St::Val(v) => {
                    if last {
                        out = Some(v);
                    } else {
                        // 文として評価した式の値は捨てる。所有物なら解放する。
                        coll::drop_temp(self, v);
                    }
                }
            }
        }
        if stmts.is_empty() {
            out = Some(self.unit());
        }
        coll::block_end(self);
        // 局所変数の寿命の終わり (借用検査の注釈)。Vec / String のヘッダは `block_end` の解放が出す。ここはスタックスロットのスカラー。
        if self.cur.is_some() {
            let locals: Vec<usize> = self.scopes.last().map(|sc| sc.iter().map(|x| x.1).collect()).unwrap_or_default();
            for s in locals.into_iter().rev() {
                let v = self.slots[s].0;
                if self.is_mem_val(v) {
                    self.emit(Ty::Unit, Op::ScopeEnd(v));
                }
            }
        }
        self.pop_scope();
        if diverged {
            return Ok(None);
        }
        Ok(out)
    }

    fn stmt(&mut self, s: &V) -> LR<St> {
        let f = nf(s);
        let line = nline(s);
        match nname(s) {
            "Let" => {
                let pat = &f[0];
                if nname(pat) != "PBind" {
                    return self.let_pat(pat, &f[3]);
                }
                if matches!(nf(pat).get(1), Some(V::B(true))) {
                    return self.err(line, "let の束縛はただの名前だけ段階 1 の対象");
                }
                let name = st(&nf(pat)[0]);
                // `let r = core.iter.range(a, b)`: 端だけ評価して覚える (反復子の値は作らない。`fold` / `count` が使う)。
                if let Some((a, b)) = iter_lower::range_args(&f[3]) {
                    let Some(start) = self.expr(a)? else { return Ok(St::Div) };
                    let Some(end) = self.expr(b)? else { return Ok(St::Div) };
                    let ty = self.vty(start);
                    if ty.is_int() && self.vty(end) == ty {
                        coll::bind_owned(self, &name, start, ty);
                        if let Some(sl) = self.lookup(&name) {
                            self.coll.kinds.insert(sl, coll::Kind::Range { start, end, ty });
                        }
                        return Ok(St::Unit);
                    }
                    return self.err(line, "core.iter.range の範囲は同じ整数の型だけ段階 1 の対象");
                }
                match sync_lower::local_mutex_let(self, &name, &f[3], line)? {
                    Some(true) => return Ok(St::Unit),
                    Some(false) => return Ok(St::Div),
                    None => {}
                }
                let Some(v) = self.expr(&f[3])? else { return Ok(St::Div) };
                // `let a = s.arr`: 局所の配列は `{ptr, len}` で持つ。
                let v = self.array_to_fat(&f[3], v);
                // `let h: &dyn Tr = &a`: 宣言の型が `&dyn` なら (番地, vtable の番号) の組にする。
                let v = if matches!(from_v(&f[2], &Default::default()), Src::Ref(_, ref i, _) if matches!(**i, Src::Dyn(..))) {
                    match self.conv_t(&from_v(&f[2], &Default::default())) {
                        Some(tt) => dyn_lower::coerce_dynref(self, v, tt, line)?,
                        None => v,
                    }
                } else {
                    v
                };
                // `let g: fn() uses [io] = t.quiet`: 注釈の関数値の型 (広い署名) に広げて、枠も注釈の署名で持つ。
                let ann = from_v(&f[2], &Default::default());
                let v = match (&ann, self.vty(v)) {
                    (Src::Closure { .. }, Ty::FnPtr(_)) => match coll::sig_ty(self, &ann) {
                        Some(tt) => self.coerce_fn(v, tt),
                        None => v,
                    },
                    _ => v,
                };
                let t = self.vty(v);
                let moved = coll::guard_of_path(self, &f[3]);
                coll::bind_owned(self, &name, v, t);
                coll::bind_guard(self, &name, v);
                coll::move_guard(self, &name, moved);
                coll::after_let(self, &name, &f[3])?;
                // ブロックの値のクロージャ (`let c = { .. fn() .. }`): 型表の型は閉包ごとの型なので、呼び出しの型を型を消した関数型で持つ。
                if matches!(t, Ty::FnPtr(_)) || self.aggs.borrow().clo_of(t).is_some() {
                    if let (Some(sl), Some(Src::Closure { args, ret, eff, .. })) = (self.lookup(&name), coll::table_ty(self, &f[3])) {
                        self.coll.fnptr_tys.entry(sl).or_insert(Src::Closure { args, ret, cap: crate::types::Cap::Fn, id: None, eff });
                    }
                }
                // `let mut g = t.f`: 代入されうる関数値は、静的な種類ではなくアドレスを持つ局所にする。
                if matches!(f.get(1), Some(V::B(true))) && matches!(t, Ty::FnPtr(_)) && coll::is_fn_item(self, &f[3]) {
                    let ft = if matches!(ann, Src::Closure { .. }) { Some(ann.clone()) } else { coll::table_ty(self, &f[3]) };
                    if let (Some(sl), Some(ft @ Src::Closure { .. })) = (self.lookup(&name), ft) {
                        self.coll.kinds.remove(&sl);
                        self.coll.fnptr_tys.insert(sl, ft);
                    }
                }
                // 局所変数の move・線形な値の消費の義務を追う (注釈)。
                if let (Ok(it), Some(s)) = (self.src_ty(&f[3]), self.lookup(&name)) {
                    self.own_declare(&name, s, &it);
                }
                Ok(St::Unit)
            }
            "Assign" => {
                let target = &f[0];
                if nname(target) == "Unary" {
                    return self.store_deref(target, &f[1], line);
                }
                if nname(target) == "Index" {
                    return coll::assign_index(self, s);
                }
                let Some(name) = path1(target) else {
                    if nname(target) == "Path" && strs(&nf(target)[0]).len() > 1 {
                        return self.assign_path(target, &f[1], line);
                    }
                    // `self.f = e` (フィールドの式の形): 根が名前の鎖だけ
                    if nname(target) == "Field" {
                        if let Some(segs) = agg::field_segs(target) {
                            return self.assign_segs(segs, &f[1], line);
                        }
                        // `v[i].f = e` (所有物を持つ要素の Vec): 要素の可変の借用の先のフィールドへ書く (設計_KIR.md 17.15)
                        if let Some(r) = coll::assign_elem_field(self, target, &f[1], line) {
                            return r;
                        }
                    }
                    return self.err(line, "代入先は名前かフィールドだけ段階 1 の対象");
                };
                let Some(s_idx) = self.lookup(&name) else {
                    return self.err(line, format!("代入先 {} が見つからない", name));
                };
                coll::check_assign(self, s_idx, line)?;
                let Some(v) = self.expr(&f[1])? else { return Ok(St::Div) };
                let v = self.array_to_fat(&f[1], v);
                coll::assign_checked(self, s_idx, v, line)?;
                // 再代入: move 済みが解け、線形なら新しい値の義務を負う。
                let linear = self.coll.own_ids.contains_key(&(name.clone(), s_idx)) && self.src_ty(&f[1]).map_or(false, |t| self.src_is_linear(&t, &mut HashSet::new()));
                self.own_emit(&name, s_idx, if linear { kir::OwnKind::Owe } else { kir::OwnKind::Init });
                Ok(St::Unit)
            }
            "ExprStmt" => match self.expr(&f[0])? {
                Some(v) => Ok(St::Val(v)),
                None => Ok(St::Div),
            },
            other => self.err(line, format!("文 {} は段階 1 の対象外", other)),
        }
    }

    fn if_(&mut self, e: &V) -> LR<Option<VId>> {
        let f = nf(e);
        let line = nline(e);
        let gm = coll::guard_mark(self);
        let tm = coll::temps_mark(self);
        let Some(c) = self.expr(&f[0])? else { return Ok(None) };
        // 条件の中の一時のガードは、分岐の前に外す。
        coll::end_guards(self, gm);
        coll::end_stmt_temps(self, tm);
        if self.vty(c) != Ty::Bool {
            return self.err(line, "if の条件が bool ではない");
        }
        // 結果の型。両枝とも発散するなら `!` で、結果の値は持たない。unit の値は合流の引数に載せない。
        // else が無い `if` は値が unit (then 枝の値は捨てる)。検査器はこの形の型を then 枝の型にすることがあるので、
        // そのまま使うと合流の引数 (else 側の unit) と型が合わなくなる。
        let no_else = matches!(f[2], V::Nil);
        let res: Option<Ty> = match self.src_ty(e)? {
            _ if no_else => Some(Ty::Unit),
            Src::Never => None,
            t => Some(coll::value_ty(self, &t).or_else(|| self.conv_t(&t)).ok_or_else(|| format!("行 {}: if の型 {} は段階 1 の対象外", line, show(&t)))?),
        };
        let carry = matches!(res, Some(t) if t != Ty::Unit);
        let slots = self.assigned(&[&f[1], &f[2]]);
        let slot_tys: Vec<Ty> = slots.iter().map(|s| self.slots[*s].1).collect();
        let mut params: Vec<Ty> = if carry { res.into_iter().collect() } else { vec![] };
        params.extend(slot_tys.iter().copied());
        let (tb, _) = self.new_block(&[]);
        let (fb, _) = self.new_block(&[]);
        let (jb, jp) = self.new_block(&params);
        let saved = self.slots.clone();
        self.branch(c, (tb, vec![]), (fb, vec![]));

        // 枝の終わりから合流へ渡す引数: (結果の値、代入された変数の現在値)
        let join_args = |lw: &mut Self, v: Option<VId>| -> Vec<VId> {
            let mut a: Vec<VId> = if carry { v.into_iter().collect() } else { vec![] };
            a.extend(lw.vals_of(&slots));
            a
        };
        self.cur = Some(tb);
        if let Some(v) = self.expr(&f[1])? {
            let v = if carry { self.coerce_fn(v, res.unwrap()) } else { v };
            if carry && self.vty(v) != res.unwrap() {
                return self.err(line, "if の then 枝の型が結果の型と違う");
            }
            if !carry {
                // 結果を運ばない枝の値は捨てる (所有物なら解放する)。
                coll::drop_temp(self, v);
            }
            let args = join_args(self, Some(v));
            self.goto(jb, args);
        }
        self.slots = saved.clone();
        self.cur = Some(fb);
        if matches!(f[2], V::Nil) {
            // else が無いときは値を作らずに合流する (結果は unit)。
            let v = if carry { Some(self.unit()) } else { None };
            let args = join_args(self, v);
            self.goto(jb, args);
        } else if let Some(v) = self.expr(&f[2])? {
            let v = if carry { self.coerce_fn(v, res.unwrap()) } else { v };
            if res.is_some() && self.vty(v) != res.unwrap() {
                return self.err(line, format!("if の else 枝の型が結果の型と違う ({:?} / {:?})", self.vty(v), res));
            }
            let args = join_args(self, Some(v));
            self.goto(jb, args);
        }
        if self.blocks[jb].preds == 0 {
            self.slots = saved;
            return Ok(None);
        }
        self.cur = Some(jb);
        let off = carry as usize;
        for (i, s) in slots.iter().enumerate() {
            self.rebind_slot(*s, jp[off + i], slot_tys[i]);
        }
        Ok(Some(if carry { jp[0] } else { self.unit() }))
    }

    /// 局所変数 `s` の値をブロックの引数 `v` に替える (Vec / String のヘッダの型 `hdr_ty` を引き継ぐ)。
    pub(super) fn rebind_slot(&mut self, s: usize, v: VId, t: Ty) {
        let old = self.slots[s].0;
        if let Some(h) = self.coll.hdr_ty.get(&old).copied() {
            self.coll.hdr_ty.entry(v).or_insert(h);
        }
        self.slots[s] = (v, t);
        self.dbg_slot_changed(s);
    }

    fn while_(&mut self, e: &V) -> LR<Option<VId>> {
        let f = nf(e);
        let slots = self.assigned(&[&f[1]]);
        self.loop_common(Some(&f[0]), &f[1], slots, e)
    }

    fn loop_(&mut self, e: &V) -> LR<Option<VId>> {
        let f = nf(e);
        let slots = self.assigned(&[&f[0]]);
        self.loop_common(None, &f[0], slots, e)
    }

    /// `while` と `loop` の共通部分。先頭ブロックは代入される変数を引数に持つ。
    fn loop_common(&mut self, cond: Option<&V>, body: &V, slots: Vec<usize>, e: &V) -> LR<Option<VId>> {
        let tys: Vec<Ty> = slots.iter().map(|s| self.slots[*s].1).collect();
        let entry = self.vals_of(&slots);
        let (hb, hp) = self.new_block(&tys);
        self.goto(hb, entry);
        self.cur = Some(hb);
        for (i, s) in slots.iter().enumerate() {
            self.rebind_slot(*s, hp[i], tys[i]);
        }
        let (xb, xp) = self.new_block(&tys);
        let mut body_start = hb;
        if let Some(c) = cond {
            let gm = coll::guard_mark(self);
            let tm = coll::temps_mark(self);
            let Some(cv) = self.expr(c)? else { return Ok(None) };
            // 条件の中の一時のガードは、毎回の条件の評価の後で外す (ループの各回で対になる)。
            coll::end_guards(self, gm);
            coll::end_stmt_temps(self, tm);
            if self.vty(cv) != Ty::Bool {
                return self.err(nline(e), "while の条件が bool ではない");
            }
            let (bb, _) = self.new_block(&[]);
            let exit_args = self.vals_of(&slots);
            self.branch(cv, (bb, vec![]), (xb, exit_args));
            body_start = bb;
        }
        self.loops.push(LoopCx { header: hb, exit: xb, slots: slots.clone(), depth: self.scopes.len(), cont: vec![] });
        self.cur = Some(body_start);
        let r = self.expr(body)?;
        if r.is_some() {
            let args = self.vals_of(&slots);
            self.goto(hb, args);
        }
        self.loops.pop();
        if self.blocks[xb].preds == 0 {
            return Ok(None);
        }
        self.cur = Some(xb);
        for (i, s) in slots.iter().enumerate() {
            self.rebind_slot(*s, xp[i], tys[i]);
        }
        Ok(Some(self.unit()))
    }

    fn jump_loop(&mut self, e: &V, is_break: bool) -> LR<Option<VId>> {
        let Some(lc) = self.loops.last() else {
            return self.err(nline(e), "ループの外の break / continue");
        };
        let (target, slots, depth) = (if is_break { lc.exit } else { lc.header }, lc.slots.clone(), lc.depth);
        let lead = if is_break { vec![] } else { lc.cont.clone() };
        coll::drop_from(self, depth);
        // `break` / `continue` で抜けるスコープのスタックスロットの局所変数の寿命の終わり (借用検査の注釈)。
        if self.cur.is_some() {
            let locals: Vec<usize> = self.scopes.iter().skip(depth).flat_map(|sc| sc.iter().map(|x| x.1)).collect();
            for sl in locals.into_iter().rev() {
                let v = self.slots[sl].0;
                if self.is_mem_val(v) {
                    self.emit(Ty::Unit, Op::ScopeEnd(v));
                }
            }
        }
        let mut args = lead;
        args.extend(self.vals_of(&slots));
        self.goto(target, args);
        Ok(None)
    }

    fn name_ty_dbg(&self, t: Ty) -> String {
        let a = self.aggs.borrow();
        match t {
            Ty::Agg(i) => a.defs[i as usize].name.clone(),
            Ty::Opt(crate::kir::Pay::Agg(i)) => format!("Option<{}>", a.defs[i as usize].name),
            _ => crate::kir::fmt_ty(t),
        }
    }

    fn ret_(&mut self, e: &V) -> LR<Option<VId>> {
        let f = nf(e);
        let line = nline(e);
        let v = if matches!(f[0], V::Nil) {
            self.unit()
        } else {
            match self.expr(&f[0])? {
                Some(v) => v,
                None => return Ok(None),
            }
        };
        let v = self.coerce_fn(v, self.ret);
        if self.vty(v) != self.ret {
            return self.err(line, format!("return の値の型が戻り値の型と違う ({} / {})", self.name_ty_dbg(self.vty(v)), self.name_ty_dbg(self.ret)));
        }
        coll::drop_from(self, 0);
        self.terminate(Term::Ret(v));
        Ok(None)
    }

    /// `with [mut] 名前 = 初期化式 close 後始末式 { 本体 }` (仕様 4.4)。
    /// 本体を抜けるあらゆる経路 (末尾 / `return` / `?` / `break` / `continue`) で、
    /// 出口の値を決めたあとに後始末式をちょうど 1 回実行する。panic とプロセス終了は
    /// 実行しない。初期化式が失敗したら束縛も後始末もない。
    fn with_(&mut self, e: &V) -> LR<Option<VId>> {
        let f = nf(e);
        let name = st(&nf(&f[0])[0]);
        let init = &f[2];
        let close_expr = &f[3];
        let body = &f[4];

        // 1. 初期化式を評価。`?` などで抜けたら束縛も後始末もない。
        let Some(v) = self.expr(init)? else { return Ok(None) };
        let t = self.vty(v);

        // 2. 束縛のスコープを作り、束縛 → 後始末式の順に登録する。出口 (`return` / `?` / `break` /
        //    `continue`) は `drop_from` が登録の逆順に解放するので、後始末式 → 束縛の解放の順になり、
        //    出口の終端を置く前に後始末式が下ろされる (木走査と同じ)。
        self.scopes.push(vec![]);
        self.coll.hint = self.src_ty(init).ok();
        coll::bind_owned(self, &name, v, t);
        self.coll.hint = None;
        // 束縛した資源の move・線形の義務を追う (注釈)。後始末式の中の消費 (`r.close()` / `t.close(r)`) が義務を果たす。
        let own_slot = self.lookup(&name);
        if let (Ok(it), Some(s)) = (self.src_ty(init), own_slot) {
            self.own_declare(&name, s, &it);
        }
        coll::register_close(self, close_expr.clone(), own_slot.map(|s| (name.clone(), s)));

        // 3. 本体。
        let r = self.expr(body);
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                self.pop_scope();
                return Err(e);
            }
        };

        // 4. 末尾で普通に抜ける経路: 本体の値を決めたあとに後始末式、続けて束縛の解放。
        if r.is_some() {
            coll::block_end(self);
        } else {
            let depth = self.scopes.len() - 1;
            self.coll.owned.retain(|(d, _)| *d < depth);
        }
        self.pop_scope();
        if let Some(e) = self.coll.close_err.take() {
            return Err(e);
        }
        Ok(r)
    }
}

/// 整数リテラルの字句 (接尾辞は取り除かれている。`-` と `0x` を扱う)。
/// 正の整数リテラルか (`x / 2usize` の除数。溢れも 0 除算も起きない)。下ろし・検査 (E4004)・D5 が同じ判定を使う (段 1b の DV)。
/// 引数のない `.get()` の受け手の式 (`x.get()` は構文木では `x.get` という経路の呼び出し、`f().get()` はメソッド呼び出し)。範囲型の `get` の判定に使う。
pub(crate) fn get_recv(r: &V) -> Option<V> {
    let f = nf(r);
    match nname(r) {
        "MCall" if st(&f[1]) == "get" && items(&f[2]).is_empty() => Some(f[0].clone()),
        "Call" if nname(&f[0]) == "Path" && items(&f[1]).is_empty() => {
            let segs = strs(&nf(&f[0])[0]);
            let (last, prefix) = segs.split_last()?;
            let cid = if let V::Node(_, _, _, i) = &f[0] { *i } else { 0 };
            (last == "get" && !prefix.is_empty()).then(|| V::Node("Path", vec![V::L(prefix.iter().map(|x| V::S(x.clone())).collect()), V::Nil], nline(r), cid | crate::tast::PREFIX_BIT))
        }
        _ => None,
    }
}

/// `x.get() + k` / `k + x.get()` / `x.get() - k` (`x` は範囲型、`k` は 0 以上の整数リテラル) が型の範囲 `bounds` (64 ビット以下) に収まると言えるか。
/// 検算器 (K12 の `proven`) が範囲型の欄の区間を事実にして同じ形を確かめ直す。`rng` は `get` の受け手の範囲型の区間 (下ろしと検査で受け手の型の引き方が違う)。
pub(crate) fn range_get_fits(op: &str, l: &V, r: &V, (min, max): (i128, i128), rng: &dyn Fn(&V) -> Option<(i128, i128)>) -> bool {
    if !matches!(op, "+" | "-") || min < i64::MIN as i128 || max > u64::MAX as i128 {
        return false;
    }
    let lit = |x: &V| (nname(x) == "Lit" && st(&nf(x)[0]) == "int").then(|| parse_int(&nf(x)[1])).flatten().filter(|&k| k >= 0 && k <= max);
    let (x, k) = match (lit(r), lit(l)) {
        (Some(k), _) => (l, k),
        (None, Some(k)) if op == "+" => (r, k),
        _ => return false,
    };
    let Some((lo, hi)) = get_recv(x).and_then(|g| rng(&g)).filter(|&(lo, hi)| lo >= min && hi <= max) else { return false };
    if op == "+" { hi + k <= max } else { lo - k >= min }
}

pub(crate) fn pos_int_lit(r: &V) -> bool {
    nname(r) == "Lit" && st(&nf(r)[0]) == "int" && parse_int(&nf(r)[1]).is_some_and(|v| v > 0)
}

/// TAST の `Lit` の文字列 (`int:2:u32` の形。構文木の Lit の欄を `:` でつないだもの) が正の整数リテラルか。
pub(crate) fn pos_int_lit_text(s: &str) -> bool {
    let mut f = s.split(':');
    f.next() == Some("int") && f.next().is_some_and(|t| parse_int(&V::S(t.to_string())).is_some_and(|v| v > 0))
}

fn parse_int(v: &V) -> Option<i128> {
    let s = match v {
        V::N(s) | V::S(s) => s.replace('_', ""),
        _ => return None,
    };
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b.to_string()),
        None => (false, s.clone()),
    };
    // 大きさは u128 で読む (`i128.MIN` の 2^127 や `u128.MAX` が入る)。`u128` の 2^127 以上は 2 の補数のビット列の i128 で返す (`Ty::max` と同じ約束)。
    let mag = match body.strip_prefix("0x") {
        Some(h) => u128::from_str_radix(h, 16).ok()?,
        None => body.parse::<u128>().ok()?,
    };
    if neg {
        if mag > 1u128 << 127 {
            return None;
        }
        Some((mag as i128).wrapping_neg())
    } else {
        Some(mag as i128)
    }
}

/// ユーザの関数を下ろす。呼び先が未対応・検査違反の関数は、その呼び出し元とともに外す。
pub fn lower_user(p: &Program, user: &[usize]) -> Lowered {
    lower_program(p, user, None)
}

/// `lower_user` と同じ結果のうち、`user` の関数から呼ばれる先だけを下ろす (`ksn check` の KIR の借用検査用。標準ライブラリの全関数を型検査・下ろしをしない)。
/// `KSN_1B=d3` では試験の本体も根にする (試験の中の形も D3 と KIR の借用検査に掛ける)。apps の check が 2 割遅くなるので、
/// 既定にするかは利用者の判断待ち (手順書 stage1bc-steps.md の Q10)。D3 のほかの部分は既定。
pub fn lower_user_lazy(p: &Program, user: &[usize]) -> Lowered {
    if !crate::rule1b::rule_on("d3") {
        return lower_defs_with(p, user, None, None, true);
    }
    let tests: Vec<usize> = user.iter().copied().filter(|&i| p.defs[i].kw == "test" && p.defs[i].body.is_some()).collect();
    TEST_SET.with(|t| *t.borrow_mut() = tests);
    let r = lower_defs_with(p, user, None, None, true);
    TEST_SET.with(|t| t.borrow_mut().clear());
    r
}

/// `lower_user` に加えて、`entry` (入口の関数の FQN) が `Result<T, E>` を返すなら、`E` の Debug 表示の関数 (`<E>.$debug`) も作る。
/// 作れない (`derive [Debug]` がない、未対応の型を含むなど) ときは、入口を未対応にする (理由付き)。
/// `alloc.closure.pack` の名前の経路を含むか。
fn mentions_pack(v: &V) -> bool {
    match v {
        V::Node(n, fs, _, _) => (*n == "Path" && matches!(strs(&fs[0]).as_slice(), [a, b, c] if a == "alloc" && b == "closure" && (c == "pack" || c == "try_clone"))) || fs.iter().any(mentions_pack),
        V::L(xs) => xs.iter().any(mentions_pack),
        _ => false,
    }
}

pub fn lower_program(p: &Program, user: &[usize], entry: Option<&str>) -> Lowered {
    lower_defs(p, user, entry, None)
}

/// `lower_program` と同じ結果のうち、入口から呼ばれる先だけを下ろす (VM の `ksn run`。標準ライブラリの全関数を下ろさない。起動が数百 ms 速い)。
pub fn lower_program_lazy(p: &Program, user: &[usize], entry: &str) -> Lowered {
    lower_defs_with(p, user, Some(entry), None, true)
}

/// `lower_test` の遅延版 (VM の `ksn test`)。
pub fn lower_test_lazy(p: &Program, user: &[usize], test_def: usize) -> Lowered {
    lower_defs_with(p, user, Some(&p.defs[test_def].name), Some(test_def), true)
}

/// 全テストを入口にして 1 回で下ろす (VM の `ksn test`。テストごとに標準ライブラリの下ろしを繰り返さない)。
/// 下ろせなかったテストは `unsupported` に名前で載り、モジュールに入らない。
pub fn lower_tests_lazy(p: &Program, user: &[usize], tests: &[usize]) -> Lowered {
    TEST_SET.with(|t| *t.borrow_mut() = tests.to_vec());
    let r = lower_defs_with(p, user, tests.first().map(|&t| p.defs[t].name.as_str()), tests.first().copied(), true);
    TEST_SET.with(|t| t.borrow_mut().clear());
    r
}

/// const・static の初期化式 `consts` (定義の添字) をそれぞれ関数 `ksn.const.<名前>` に下ろし、そこから呼ばれる先だけを下ろす
/// (const の評価、const_eval.rs)。下ろせなかった初期化式は `unsupported` に鍵で載る。
pub fn lower_consts_lazy(p: &Program, user: &[usize], consts: &[usize]) -> Lowered {
    CONST_SET.with(|t| *t.borrow_mut() = consts.to_vec());
    let r = lower_defs_with(p, user, None, None, true);
    CONST_SET.with(|t| t.borrow_mut().clear());
    r
}

thread_local! {
    static TEST_SET: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static FS_TABLE: RefCell<String> = const { RefCell::new(String::new()) };
    static NET_TABLE: RefCell<String> = const { RefCell::new(String::new()) };
    static ENV_TABLE: RefCell<String> = const { RefCell::new(String::new()) };
    static SPAWN_TABLE: RefCell<String> = const { RefCell::new(String::new()) };
    static CONST_SET: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// 今の下ろしの fs の範囲の表 (`std.fs.scope_table_raw` の定数。空なら照合しない)。
pub(crate) fn fs_table() -> String {
    FS_TABLE.with(|t| t.borrow().clone())
}

/// 今の下ろしの net の範囲の表 (`std.net.scope_table_raw` の定数。空なら照合しない)。
fn net_table() -> String {
    NET_TABLE.with(|t| t.borrow().clone())
}

/// 今の下ろしの process.spawn の範囲の表 (`proc.scope` の定数。空なら照合しない)。
pub(crate) fn spawn_table() -> String {
    SPAWN_TABLE.with(|t| t.borrow().clone())
}

/// 今の下ろしの env.vars の範囲の表 (`std.env.scope_table_raw` の定数。空なら照合しない)。
pub(crate) fn env_table() -> String {
    ENV_TABLE.with(|t| t.borrow().clone())
}

/// R2: ソケットのメソッド名のうち命令へ直に下ろすもの。`os_send_to` は `send_to` の命令、公開の `send_to` は
/// 範囲の表があれば Kasane の本体 (照合) を通すので空 (どの命令にも当たらない) にする。
fn net_meth(m: &str) -> String {
    match m {
        "os_send_to" => "send_to".into(),
        "send_to" if !net_table().is_empty() => String::new(),
        _ => m.to_string(),
    }
}

fn is_test_entry(i: usize, test_def: Option<usize>) -> bool {
    test_def == Some(i) || TEST_SET.with(|t| t.borrow().contains(&i))
}

// テストの入口が宣言として持つ効果 (`test` には uses の宣言がない) は、効果の表の今の版の葉から中断点を除いた全部
// (effects::entry_effects)。`ksn check` は `test` の本体で効果を見ない (check.rs の `check_fn_sema` で `cur_uses = None`) ので、
// 入口はこの全部の効果を持つ関数として下ろす。版 2 を既定にする EF4 で 22 葉に変わる (意図した差の一覧に入れる)。

/// `ksn test` (`--both` の LLVM 側・`--engine=vm`) の入口: テスト本体 `test_def` (定義の添字) を入口にして下ろす。
/// テストは引数を持たず、戻り値は `()` (`test` の本体)。入口の名前はテストの FQN。
/// 入口は全部の効果を持つ (effects::entry_effects)。呼び先の uses を満たさないことで下ろせなくなるのを避ける。
pub fn lower_test(p: &Program, user: &[usize], test_def: usize) -> Lowered {
    lower_defs(p, user, Some(&p.defs[test_def].name), Some(test_def))
}

/// 下ろしの一回分の結果を `ok` と `bad` に反映する。`drop` の鍵のどれかが `ok` の関数に当たれば、その関数を外して `true` (次の回へ)。
/// 当たるものが無いとき (変換で作った関数や集成体の型の検査の失敗) は、同じ検査を永久に繰り返すので、残りを全部下ろせない理由で `bad` に入れて `false` (止める)。
/// `lower_defs` の下ろしの繰り返しが進むことを保つための判断 (2026-11-25、`panics never` の実行器に `rem.usize.trap` を入れた再現で見つけた)。
fn settle_round(ok: &mut Vec<(Func, BTreeSet<String>)>, bad: &mut Vec<(String, String)>, drop: Vec<(String, String)>) -> bool {
    let before = ok.len();
    ok.retain(|(f, _)| !drop.iter().any(|(k, _)| *k == f.key));
    let progressed = ok.len() != before;
    bad.extend(drop);
    if !progressed {
        for (f, _) in ok.drain(..) {
            bad.push((f.key.clone(), "下ろしの検査に失敗: 検査の失敗が関数に当たらない".to_string()));
        }
    }
    progressed
}

#[cfg(test)]
mod settle_tests {
    use super::*;

    fn func(key: &str) -> Func {
        Func { fqn: key.into(), key: key.into(), uses: vec![], may_panic: false, stack: None, link: None, origin: kir::Origin::User, full_power: false, ret: Ty::Unit, blocks: vec![] }
    }

    /// 失敗が関数に当たれば、その関数だけ外れて次の回へ進む。
    #[test]
    fn matched_failure_drops_that_function_and_progresses() {
        let mut ok = vec![(func("t.a"), BTreeSet::new()), (func("t.b"), BTreeSet::new())];
        let mut bad = vec![];
        assert!(settle_round(&mut ok, &mut bad, vec![("t.a".into(), "x".into())]));
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].0.key, "t.b");
        assert_eq!(bad, vec![("t.a".to_string(), "x".to_string())]);
    }

    /// 失敗がどの関数にも当たらない (変換の作った関数や集成体の型) なら、永久に回さず止める。
    #[test]
    fn unmatched_failure_stops_instead_of_looping() {
        let mut ok = vec![(func("t.a"), BTreeSet::new())];
        let mut bad = vec![];
        assert!(!settle_round(&mut ok, &mut bad, vec![("t.agg".into(), "agg が不正".into())]));
        assert!(ok.is_empty());
        assert!(bad.iter().any(|(k, _)| k == "t.agg"));
        assert!(bad.iter().any(|(k, m)| k == "t.a" && m.contains("関数に当たらない")));
    }
}

#[cfg(test)]
mod axiom_tests {
    use super::*;

    /// 公理の表 (kir_axioms.rs) の各行が、下ろしの作る固定の補助と署名・本体の hash・uses・panic で合い、下ろしの作る補助のうち
    /// 生成の補助 (本体がプログラムごとに変わるもの) でないものはすべて表にある。
    #[test]
    fn axioms_match_the_lowered_helpers() {
        let mut cs: BTreeSet<String> = crate::kir_axioms::AXIOMS.iter().map(|a| a.key.to_string()).collect();
        cs.insert(thread_lower::JOIN.to_string());
        let caller = Func { fqn: "t.x".into(), key: "t.x".into(), uses: vec![], may_panic: false, stack: None, link: None, origin: kir::Origin::User, full_power: false, ret: Ty::Unit, blocks: vec![] };
        let mut ok = vec![(caller, cs)];
        chan_lower::pre_finish(&mut ok);
        thread_lower::finish(&mut ok);
        sync_lower::finish(&mut ok);
        chan_lower::finish(&mut ok);
        ffi_lower::finish(&mut ok);
        let generated = ["ksn.thr.exec", "ksn.thr.run_one", "ksn.thr.join", "ksn.thr.wait"];
        let mut errs = vec![];
        for a in crate::kir_axioms::AXIOMS {
            match ok.iter().find(|(f, _)| f.key == a.key) {
                Some((f, _)) => errs.extend(crate::kir_axioms::check(f).err()),
                None => errs.push(format!("{} を下ろしが作らない", a.key)),
            }
        }
        for (f, _) in &ok[1..] {
            if !generated.contains(&f.key.as_str()) && crate::kir_axioms::lookup(&f.key).is_none() {
                errs.push(format!("{} が公理の表にも生成の補助にも無い", f.key));
            }
        }
        assert!(errs.is_empty(), "{}", errs.join("
"));
    }
}

fn lower_defs(p: &Program, user: &[usize], entry: Option<&str>, test_def: Option<usize>) -> Lowered {
    lower_defs_with(p, user, entry, test_def, false)
}

fn lower_defs_with(p: &Program, user: &[usize], entry: Option<&str>, test_def: Option<usize>, lazy: bool) -> Lowered {
    let first_user: Vec<usize> = user.to_vec();
    // R1: 実行の下ろし (入口あり) だけが fs の範囲の表を使う。検査の下ろしは表を空として公開の std.fs を命令へ直に下ろす。
    FS_TABLE.with(|t| *t.borrow_mut() = if entry.is_some() { crate::allow_scope::fs_table_now() } else { String::new() });
    NET_TABLE.with(|t| *t.borrow_mut() = if entry.is_some() { crate::allow_scope::net_table_now() } else { String::new() });
    ENV_TABLE.with(|t| *t.borrow_mut() = if entry.is_some() { crate::allow_scope::env_table_now() } else { String::new() });
    SPAWN_TABLE.with(|t| *t.borrow_mut() = if entry.is_some() { crate::allow_scope::spawn_table_now() } else { String::new() });
    LINES.with(|l| l.borrow_mut().clear());
    GEN.with(|g| g.borrow_mut().clear());
    INST_ARGS.with(|g| g.borrow_mut().clear());
    task_lower::reset();
    // このパッケージから呼び出す依存パッケージ (別 module) の fn も下ろし対象にする。
    // そうしなければ、依存先が「呼び先が未対応」となり、このパッケージの関数も下ろせなくなる。
    let mut user_vec: Vec<usize> = user.to_vec();
    let cur_module = entry
        .and_then(|e| p.funcs.get(e).copied())
        .or_else(|| user.first().copied())
        .and_then(|i| Some(p.defs[i].module.clone()));
    if let Some(m) = cur_module.as_ref() {
        for (i, d) in p.defs.iter().enumerate() {
            if d.kw == "fn"
                && d.body.is_some()
                && d.module != *m
                && !user_vec.contains(&i)
            {
                user_vec.push(i);
            }
        }
    }
    // 依存パッケージの型 (構造体・列挙型) も、利用者の型と同じ集成体として型表に入れる。入れないと、依存先の型を
    // 引数・戻り値に持つ関数が下ろせない (`selfhost/parse` の `parse.cur.P` など)。関数の一覧には入れない。
    let mut agg_user: Vec<usize> = user_vec.clone();
    if let Some(m) = cur_module.as_ref() {
        for (i, d) in p.defs.iter().enumerate() {
            if (d.kw == "type" || d.kw == "enum") && d.module != *m && !agg_user.contains(&i) {
                agg_user.push(i);
            }
        }
    }
    crate::vm::tick("ll_setup");
    let user = &user_vec;
    let tys = if lazy { type_table_lazy(p) } else { type_table(p, user, test_def) };
    crate::vm::tick("ll_types");
    let aggs = RefCell::new(agg::AggTab::new(&agg_user));
    // `alloc.closure.pack` を呼ぶプログラムだけ、型を消した関数値を {番地, 環境} の組で持つ (使わないプログラムの下ろしは変えない)。
    aggs.borrow_mut().clo_pair = p.defs.iter().any(|d| d.kw == "fn" && d.body.as_ref().map_or(false, mentions_pack));
    // `std.net.listen`/`connect`/`accept` が返すソケット集成体と、その失敗の `std.net.Error` を、誰も参照しなくても型表に入れる。
    for name in ["std.net.TcpListener", "std.net.TcpStream", "std.net.UdpSocket", "std.net.Shutdown", "std.net.Error"] {
        if let Some(di) = p.defs.iter().position(|d| d.name == name) {
            let _ = aggs.borrow_mut().intern_def(p, di);
        }
    }
    let mut ok: Vec<(Func, BTreeSet<String>)> = vec![];
    let mut bad: Vec<(String, String)> = vec![];
    // 下ろせなかった `extern` (リンク先の宣言)。呼ぶ関数が下ろせないときの理由として使う。呼ばれないものは一覧に出さない
    // (`core.panic.rt_panic` のように、どの利用者の関数からも呼ばれない宣言の理由が E9040 の一覧に混ざるのを防ぐ)。
    let mut ext_bad: Vec<(String, String)> = vec![];
    crate::s5_meter::set_active(true);
    let mut tried: HashSet<usize> = HashSet::new();
    let user_set: HashSet<usize> = user.iter().copied().collect();
    // 入口を指定した遅延の下ろし (VM の `ksn run` / `ksn test`) は、入口から呼ばれる先だけを下ろす。
    let entry_only: Vec<usize> = match (lazy, test_def, entry) {
        (true, Some(t), _) => {
            let mut v = TEST_SET.with(|s| s.borrow().clone());
            if v.is_empty() {
                v.push(t);
            }
            v
        }
        (true, None, Some(e)) => p.funcs.get(e).copied().into_iter().collect(),
        _ => vec![],
    };
    // `ksn debug` (VM): 式から呼ばれうる利用者の関数は、プログラムが呼ばなくても下ろす (遅延下ろしで VM に無い、をなくす)。
    let mut entry_only = entry_only;
    if lazy && !entry_only.is_empty() && DBG_VARS.with(|c| c.get()) {
        for &i in user {
            let d = &p.defs[i];
            if is_candidate(d) && crate::debug::debug_callable_def(d) && !entry_only.contains(&i) {
                entry_only.push(i);
            }
        }
    }
    let consts: Vec<usize> = CONST_SET.with(|s| s.borrow().clone());
    let initial: &[usize] = if !consts.is_empty() {
        &consts
    } else if !entry_only.is_empty() {
        &entry_only
    } else if lazy {
        &first_user
    } else {
        user
    };
    // 上位の関数を下ろす。中で下ろした単相インスタンスの鍵は、Ok のときだけ共有の集合に移す
    // (Err なら `coll.extra` ごと捨てるので、印だけ残すと後の呼び出し元が下ろさず「呼び先が未対応」になる)。
    let shared: std::rc::Rc<RefCell<BTreeSet<String>>> = Default::default();
    let lower_top = |d: &Def| {
        let mut lw = Lw::new(p, &tys, &aggs, d);
        if matches!(d.kw.as_str(), "const" | "static") {
            lw.inst_key = Some(format!("{}{}", kir::CONST_FN, d.name));
        }
        lw.mono_shared = shared.clone();
        let local = lw.mono_done.clone();
        let r = lw.lower();
        if r.is_ok() {
            shared.borrow_mut().append(&mut local.borrow_mut());
        }
        r
    };
    for &i in initial {
        let d = &p.defs[i];
        let is_const = consts.contains(&i);
        if !is_candidate(d) && !is_test_entry(i, test_def) && !is_const {
            continue;
        }
        tried.insert(i);
        match lower_top(d) {
            Ok(x) => ok.extend(x),
            Err(why) if is_const => bad.push((format!("{}{}", kir::CONST_FN, d.name), why)),
            Err(why) => bad.push((d.name.clone(), why)),
        }
    }
    // 遅延のとき: 呼び先 (標準ライブラリ・依存の関数) のうち、まだ下ろしていないものを、増えなくなるまで下ろす。
    let pull = |ok: &mut Vec<(Func, BTreeSet<String>)>, bad: &mut Vec<(String, String)>, tried: &mut HashSet<usize>| {
        if !lazy {
            return;
        }
        let mut from = 0;
        loop {
            let have: HashSet<String> = ok.iter().map(|(f, _)| f.key.clone()).collect();
            let mut want: Vec<usize> = vec![];
            for (_, callees) in &ok[from..] {
                for c in callees {
                    if have.contains(c) {
                        continue;
                    }
                    if let Some(&di) = p.funcs.get(c) {
                        if user_set.contains(&di) && is_candidate(&p.defs[di]) && tried.insert(di) {
                            want.push(di);
                        }
                    }
                }
            }
            from = ok.len();
            if want.is_empty() {
                break;
            }
            for di in want {
                let d = &p.defs[di];
                match lower_top(d) {
                    Ok(x) => ok.extend(x),
                    Err(why) => bad.push((d.name.clone(), why)),
                }
            }
        }
    };
    pull(&mut ok, &mut bad, &mut tried);
    // 遅延のとき: `dyn` の呼び出しが登録されたトレイトのメソッドは、登録された具体型 (vtable の相手) の実装も下ろす
    // (補助関数 `dyn.call.*` が呼ぶ。増えなくなるまで)。
    if lazy {
        loop {
            let reg = aggs.borrow().dynr.clone();
            let mut want: Vec<usize> = vec![];
            for (tr, m) in reg.calls.keys() {
                for ent in reg.vts.iter().filter(|v| v.tr == *tr) {
                    if let Some(&di) = p.funcs.get(&format!("{}.{}", ent.concrete_name, m)) {
                        if user_set.contains(&di) && is_candidate(&p.defs[di]) && tried.insert(di) {
                            want.push(di);
                        }
                    }
                }
            }
            if want.is_empty() {
                break;
            }
            for di in want {
                let d = &p.defs[di];
                match lower_top(d) {
                    Ok(x) => ok.extend(x),
                    Err(why) => bad.push((d.name.clone(), why)),
                }
            }
            pull(&mut ok, &mut bad, &mut tried);
        }
    }
    crate::s5_meter::set_active(false);
    crate::vm::tick("ll_fns");
    // スレッドの補助の関数 (`ksn.thr.*`) は、全部の入口 (クロージャ) が揃ってから作る。
    task_lower::pre_finish(&mut ok);
    // チャネル・箱の補助 (呼び先に `ksn.chan.rt.*` を持つ) を、スレッドの補助が呼び先を数える前に作る。
    chan_lower::pre_finish(&mut ok);
    thread_lower::finish(&mut ok);
    sync_lower::finish(&mut ok);
    chan_lower::finish(&mut ok);
    ffi_lower::finish(&mut ok);
    // `std.task` の実行器 (使われたときだけ)。閉包の表は、この後の変換 (`kir_suspend::transform`) が `.poll` を作る。
    task_lower::finish(&mut ok);
    // `extern` 宣言を KIR の関数宣言 (本体なし) にする。リンク名は `Func.link` に持つ。
    // 同梱の `std` の extern (`std.tls` の OpenSSL の関数) も、呼ぶ側の関数の呼び先として下ろす (`user` に入らないため)。
    // 依存パッケージの `extern` (EF16 より前の ui の `raw_ksnui_*` など) も、呼ぶ側の呼び先になるので下ろす。
    let mut externs: Vec<usize> = user.to_vec();
    for (i, d) in p.defs.iter().enumerate() {
        if d.kw == "extern" && !externs.contains(&i) {
            externs.push(i);
        }
    }
    for &i in &externs {
        let d = &p.defs[i];
        if d.kw != "extern" {
            continue;
        }
        match ffi_lower::extern_func(p, d, &aggs) {
            Ok(f) => ok.push((f, BTreeSet::new())),
            Err(why) => ext_bad.push((d.name.clone(), why)),
        }
    }
    if let Some(e) = entry {
        if let Some(pos) = ok.iter().position(|(f, _)| f.key == e) {
            if let Err(why) = debug_of_entry(p, &aggs, e, &mut ok, pos) {
                let (f, _) = ok.remove(pos);
                bad.push((f.key, why));
            }
        }
    }
    // `Box<dyn Tr>` の呼び出しと解放の補助関数 (登録された変換と呼び出しがそろった後に作る)。
    if let Some(&i0) = user.first() {
        dyn_lower::synth(p, &tys, &aggs, &p.defs[i0], &mut ok);
        drop_lower::synth(p, &tys, &aggs, &p.defs[i0], &mut ok);
    }
    pull(&mut ok, &mut bad, &mut tried);
    // 同じ単相インスタンスを、別々の呼び出し元が下ろしていることがある (内容は同じ)。鍵の重複は先の一つだけ残す。
    let mut seen: HashSet<String> = HashSet::new();
    ok.retain(|(f, _)| seen.insert(f.key.clone()));
    crate::vm::tick("ll_finish");
    let (funcs, all_aggs, gen) = loop {
        let keys: HashSet<String> = ok.iter().map(|(f, _)| f.key.clone()).collect();
        let mut drop: Vec<(String, String)> = vec![];
        for (f, callees) in &ok {
            if let Some(c) = callees.iter().find(|c| !keys.contains(*c)) {
                let why = match ext_bad.iter().find(|(k, _)| k == c) {
                    Some((_, w)) => format!("{} を下ろせない: {}", c, w),
                    // shortcut: 空の鍵がどこで積まれるかは追っていない (Option<MutexGuard> の捨て方で起きる)。理由だけは読める形にする。
                    None if c.is_empty() => "名前の無い呼び先 (下ろせなかった関数の呼び出し) が未対応".to_string(),
                    None => format!("呼び先 {} が未対応", c),
                };
                drop.push((f.key.clone(), why));
            }
        }
        if drop.is_empty() {
            let gen = GEN.with(|g| g.borrow().iter().filter(|k| keys.contains(*k)).cloned().collect());
            let mut m = Module { funcs: ok.iter().map(|(f, _)| f.clone()).collect(), aggs: aggs.borrow().defs.clone(), depth: 0, heap: 0, gen, sigs: aggs.borrow().sigs.clone(), areas: aggs.borrow().areas.clone(), decls: vec![], scope: crate::allow_scope::root_table(), unlowered: vec![], contracts: vec![], trust: vec![], owners: vec![], own: vec![] };
            crate::kir_ptrtype::legalize(&mut m, &aggs);
            m.contracts = contracts_of(p, &m);
            // 中断する関数と閉包の本体を、枠の形 (`.new` / `.poll`) にする (設計_KIR.md 26 章)。変換できなければ落とす。
            crate::vm::tick("ll_mod");
            drop.extend(kir_suspend::transform(&mut m, &task_lower::task_keys()));
            crate::vm::tick("ll_susp");
            // 枠の形にした関数 (`.new` / `.poll`) の型づけを、もう一度整える (退避した値の型が変わる)。
            crate::kir_ptrtype::legalize(&mut m, &aggs);
            // 署名の注記は、中断する関数の変換 (関数を足す・落とす) の後に作る: 変換が落とした関数の注記を残すと形の検査で落ちる。
            m.own = crate::kir_borrowck::signature_notes(p, &m);
            // 借用の検算 (所有の注記) の拒否は関数を落とさず別に持つ (落とすと前段の `kir_borrowck` が Unknown になり、診断が消える)。呼び手が E9072 にする。
            let mut borrow_rej: Vec<(String, String)> = vec![];
            for (key, msg) in kir::verify_module(&m) {
                if msg.contains(crate::kverify::borrow::BORROW_MARK) {
                    if !skip_borrow_verify() {
                        borrow_rej.push((key, msg));
                    }
                    continue;
                }
                if std::env::var_os("KSN_DUMP_BAD").is_some() {
                    if let Some(f) = m.funcs.iter().find(|f| f.key == key) {
                        eprintln!("{}", kir::print_func(f));
                    }
                }
                drop.push((key, format!("下ろしの検査に失敗: {}", msg)));
            }
            crate::vm::tick("ll_verify");
            BORROW_REJ.with(|r| *r.borrow_mut() = borrow_rej);
            if drop.is_empty() {
                break (m.funcs, m.aggs, m.gen);
            }
        }
        if !settle_round(&mut ok, &mut bad, drop) {
            break (vec![], aggs.borrow().defs.clone(), vec![]);
        }
    };
    let mut funcs = funcs;
    funcs.sort_by(|a, b| a.key.cmp(&b.key));
    bad.sort();
    // S6-0 の計器: 対象の関数ごとに、下ろせたかと下ろせなかった理由を数える (動作は変えない)。
    if crate::s5_meter::on() {
        let keys: HashSet<&str> = funcs.iter().map(|f| f.key.as_str()).collect();
        let (mut total, mut low) = (0usize, 0usize);
        for &i in user {
            let d = &p.defs[i];
            if !(d.kw == "fn" && d.body.is_some()) && !is_test_entry(i, test_def) {
                continue;
            }
            // 標準ライブラリ (`spec/stdlib`) の関数は、被覆の数には入れず、理由だけ `origin: std` で出す。
            let std = crate::project::is_stdlib_file(&d.file);
            // 総称の関数は、定義そのものではなく、呼び出しごとの単相インスタンス (`名前<型>`) を数える (下ろしは呼び出し元が単相化する)。
            if !is_candidate(d) && !is_test_entry(i, test_def) {
                let pre = format!("{}<", d.name);
                for k in keys.iter().filter(|k| k.starts_with(&pre)) {
                    if !std {
                        total += 1;
                        low += 1;
                    }
                    let _ = k;
                }
                for (k, w) in bad.iter().filter(|(k, _)| k.starts_with(&pre)) {
                    if !std {
                        total += 1;
                    }
                    crate::s5_meter::unsupported(k, &d.file, w, std);
                }
                continue;
            }
            if !std {
                total += 1;
            }
            if keys.contains(d.name.as_str()) {
                if !std {
                    low += 1;
                }
                continue;
            }
            let why = match bad.iter().find(|(k, _)| *k == d.name) {
                Some((_, w)) => w.clone(),
                None => "下ろしの理由が無い".to_string(),
            };
            crate::s5_meter::unsupported(&d.name, &d.file, &why, std);
        }
        crate::s5_meter::coverage(low, total);
        if std::env::var_os("KSN_S5_METER").is_some_and(|v| !v.is_empty() && v != "0") {
            eprint!("{}", crate::s5_meter::take_report());
        }
    }
    let depth = entry.and_then(|e| p.funcs.get(e)).and_then(|&i| p.defs[i].depth).unwrap_or(0);
    let heap = entry.and_then(|e| p.funcs.get(e)).and_then(|&i| p.defs[i].heap).unwrap_or(0);
    let mut module = Module { funcs, aggs: all_aggs, depth, heap, gen, sigs: aggs.borrow().sigs.clone(), areas: aggs.borrow().areas.clone(), decls: vec![], scope: crate::allow_scope::root_table(), unlowered: unlowered_of(&bad), contracts: vec![], trust: vec![], owners: vec![], own: vec![] };
    module.decls = decls_of(p, &module);
    crate::kir_ptrtype::legalize(&mut module, &aggs);
    module.contracts = contracts_of(p, &module);
    module.own = crate::kir_borrowck::signature_notes(p, &module);
    link_effects(p, &module, entry);
    kir::prune_aggs(&mut module);
    Lowered { module, borrow_rejects: BORROW_REJ.with(|r| std::mem::take(&mut *r.borrow_mut())), unsupported: bad, lines: LINES.with(|l| std::mem::take(&mut *l.borrow_mut())) }
}

/// 下ろせなかった関数の一覧を KIR の `unlowered` の形 (鍵の順・重複なし・理由は 1 行で空でない・鍵に空白なし) にする。
fn unlowered_of(bad: &[(String, String)]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = bad
        .iter()
        .map(|(k, w)| {
            let w = w.split_whitespace().collect::<Vec<_>>().join(" ");
            (k.split_whitespace().collect::<Vec<_>>().join("_"), if w.is_empty() { "-".to_string() } else { w })
        })
        .collect();
    v.sort();
    v.dedup_by(|b, a| a.0 == b.0);
    v
}

/// 入口 `e` の戻り値が `Result<T, E>` なら、`E` の Debug 表示の関数を `ok` に足す。
fn debug_of_entry(p: &Program, aggs: &RefCell<agg::AggTab>, e: &str, ok: &mut Vec<(Func, BTreeSet<String>)>, pos: usize) -> Result<(), String> {
    // テストの本体は `fn` ではないので、定義が無くてもよい (引数も戻り値の Debug 表示も要らない)。
    let Some(d) = p.defs.iter().find(|d| d.name == e && d.kw == "fn") else {
        return if matches!(ok[pos].0.ret, Ty::Res(..)) { Err(format!("入口 {} の定義がない", e)) } else { Ok(()) };
    };
    if !d.params.is_empty() {
        // 引数のある入口は、木走査と同じく「引数の個数が違う」panic で終わる入口に置き換える (引数を渡す経路がない)。
        let msg = format!("arity mismatch calling {}: expected {}, got 0", e, d.params.len());
        let f = &mut ok[pos].0;
        f.blocks = vec![Block {
            params: vec![],
            insts: vec![Inst { dst: 0, ty: Ty::Unit, op: Op::Panic { msg, arg: None } }],
            term: Term::Unreachable,
        }];
        f.may_panic = true;
    }
    // 戻り値が `()` の入口 (テストの本体を含む) は、Debug 表示の関数を要らない。
    let Ty::Res(_, err) = ok[pos].0.ret else { return Ok(()) };
    let rt = from_v(&d.ret, &HashSet::new());
    let Src::Named(n, args, _) = &rt else { return Err("入口の戻り値の型が読めない".to_string()) };
    if n != "Result" || args.len() != 2 {
        return Err("入口の戻り値の型が読めない".to_string());
    }
    let mut g = debug::Gen::new(p, aggs);
    let k = g.need(&args[1], err.ty(), &d.file).map_err(|w| format!("main の Err の Debug 表示を作れない: {}", w))?;
    g.entry_wrapper(&k, err.ty())?;
    ok.extend(g.out);
    Ok(())
}

/// `KSN_DUMP_KIR=1 ksn check` のときだけ、KIR と未対応の一覧を stderr に出す (隠し機能)。
pub fn dump_hidden(prog: Option<&Program>, user: &[usize]) {
    if std::env::var_os("KSN_DUMP_KIR").is_none() {
        return;
    }
    let Some(p) = prog else { return };
    let lo = lower_user(p, user);
    eprint!("{}", kir::print_module(&lo.module));
    for (f, why) in &lo.unsupported {
        eprintln!("kir: 未対応 {}: {}", f, why);
    }
}

/// 完全修飾のメソッド呼び出し `core.num.i32.checked_shl(x, n)` / `core.slice.get(&a, i)` を、受け手を第 1 引数にしたメソッド呼び出し
/// (`x.checked_shl(n)` / `a.get(i)`) の木に直す (式 ID は同じ)。直す所がなければ `None`。
fn ufcs_rewrite(v: &V, p: &crate::program::Program, tys: &TyIdx, fname: &str) -> Option<V> {
    match v {
        V::Node(n, fs, line, id) => {
            let mut changed = false;
            let mut fs2: Vec<V> = fs
                .iter()
                .map(|x| match ufcs_rewrite(x, p, tys, fname) {
                    Some(y) => {
                        changed = true;
                        y
                    }
                    None => x.clone(),
                })
                .collect();
            if *n == "Call" && fs2.len() >= 2 && matches!(fs2.get(2), Some(V::Nil) | None) && nname(&fs2[0]) == "Path" {
                let segs = strs(&nf(&fs2[0])[0]);
                let m = segs.last().map(|x| x.as_str()).unwrap_or("");
                let assoc = m.starts_with("from_") || m.starts_with("try_from") || m == "parse" || m == "new" || m == "with_capacity";
                let ty_ok = (segs.len() == 4 && segs[1] == "num" && Ty::parse(&segs[2]).is_some()) || (segs.len() == 3 && segs[1] == "slice");
                let args = items(&fs2[1]).to_vec();
                let pid = if let V::Node(_, _, _, i) = &fs2[0] { *i } else { 0 };
                let bodiless = matches!(tys.path(&(fname.to_string(), pid)).as_ref().map(|r| &r.target), Some(Tgt::Sig(di) | Tgt::Fn(di)) if p.defs[*di].body.is_none());
                // `core.str.find(s, p)` なども受け手を第 1 引数にしたメソッド呼び出しへ (Kasane 版の本体を持つので bodiless は問わない)。
                let str_ok = segs.len() == 3 && segs[1] == "str" && !assoc && !matches!(m, "from_utf8" | "from_utf8_unchecked");
                if segs[0] == "core" && ((ty_ok && bodiless) || str_ok) && !assoc && !args.is_empty() {
                    // `&x` / `&mut x` の受け手は、メソッド呼び出しの自動の借用と同じなので `x` にする。
                    let mut recv = args[0].clone();
                    if nname(&recv) == "Unary" && matches!(st(&nf(&recv)[0]).as_str(), "&" | "&mut") && nname(&nf(&recv)[1]) == "Path" {
                        recv = nf(&recv)[1].clone();
                    }
                    return Some(V::Node("MCall", vec![recv, V::S(m.to_string()), V::L(args[1..].to_vec()), V::Nil], *line, *id));
                }
            }
            if changed {
                fs2.shrink_to_fit();
                Some(V::Node(n, fs2, *line, *id))
            } else {
                None
            }
        }
        V::L(xs) => {
            let mut changed = false;
            let ys: Vec<V> = xs
                .iter()
                .map(|x| match ufcs_rewrite(x, p, tys, fname) {
                    Some(y) => {
                        changed = true;
                        y
                    }
                    None => x.clone(),
                })
                .collect();
            changed.then(|| V::L(ys))
        }
        _ => None,
    }
}
