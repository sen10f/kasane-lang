//! 段 2a の EF11: 関数単位の全権の印 (unsafe_report::fn_marks) のための TAST の呼び出しの辺。
//! 前は EF2 の版 2 (22 葉) の影の推論 (`KSN_2A=shadow` の D2A の行) と spec/stdlib/leaves_v2.toml の表もここに置いたが、
//! 版 2 を既定にした EF4 で表を spec/stdlib の .sig と .ksnl に写し、影の推論を消した (D5 の effects_exact.rs が版 2 で数える)。

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use crate::check::is_effect_var;
use crate::program::{Def, Program};
use crate::tast::{Callee, TExpr, TKind, Tast};

fn in_std(d: &Def) -> bool {
    matches!(d.module.split('.').next(), Some("core" | "alloc" | "std"))
}

/// 本体から直に呼ぶ定義と、決まらない理由。
struct Direct {
    callees: BTreeSet<usize>,
    uncertain: Option<&'static str>,
}

fn direct(p: &Program, d: &Def, body: &TExpr) -> Direct {
    let a = crate::tast_rules::effects_exact::actual(p, d, body);
    let mut out = Direct { callees: BTreeSet::new(), uncertain: a.uncertain.iter().next().copied() };
    let conc = |u: &[String]| u.iter().any(|x| !is_effect_var(x));
    crate::tast_rules::impl_sig::walk(body, &mut |e| match &e.kind {
        TKind::Other { name: "For", children } => {
            if let Some(crate::types::Ty::Named(n, _, _)) = children.first().map(|c| c.ty.strip().clone()) {
                let nx = format!("{}.next", n);
                out.callees.extend(p.defs.iter().enumerate().filter(|(_, c)| c.kw == "fn" && c.has_impls && c.name == nx).map(|(i, _)| i));
            }
        }
        TKind::Call { .. } | TKind::MCall { .. } => match &e.res {
            Some(Callee::Def(ci)) => {
                out.callees.insert(*ci);
            }
            Some(Callee::Methods(v)) => out.callees.extend(v.iter().copied()),
            Some(Callee::Local(n)) => {
                // 関数値・`Fn` 境界の効果は利用者の型に版 1 の名前で書いてある。版 2 の葉に写せないので決まらない。
                if let Some((u, _)) = crate::infer::fn_param_effects(d, n) {
                    if conc(&u) {
                        out.uncertain.get_or_insert("v2-fn-value");
                    }
                } else if !n.is_empty() {
                    out.uncertain.get_or_insert("v2-fn-value");
                }
            }
            Some(Callee::Dyn(ti)) => {
                if p.defs[*ti].trait_effs.iter().any(|x| conc(&x.1)) {
                    out.uncertain.get_or_insert("v2-dyn");
                }
            }
            _ => {}
        },
        _ => {}
    });
    out
}

/// EF11: 関数単位の全権の印 (unsafe_report::fn_marks) のために、TAST の呼び出しの辺 (定義の名前 → 呼び先の名前) を残す。
/// `graph_begin` を呼んだ実行だけ集める (既定の check は集めない)。
static GRAPH: Mutex<Option<HashMap<String, BTreeSet<String>>>> = Mutex::new(None);

pub fn graph_begin() {
    *GRAPH.lock().unwrap() = Some(HashMap::new());
}

pub fn graph_take() -> HashMap<String, BTreeSet<String>> {
    GRAPH.lock().unwrap().take().unwrap_or_default()
}

/// 検査した本体 (根と依存) の呼び出しの辺を足す。旧い検査と新しい検査の両方が呼ぶので和にする。
pub fn graph_record(p: &Program, tast: &Tast) {
    let mut g = GRAPH.lock().unwrap();
    let Some(g) = g.as_mut() else { return };
    SPAWNS.lock().unwrap().extend(p.defs.iter().filter(|d| in_std(d) && d.uses.iter().any(|u| u == "process.spawn")).map(|d| d.name.clone()));
    for (&di, b) in &tast.bodies {
        let d = &p.defs[di];
        if d.kw == "fn" {
            let dr = direct(p, d, &b.body);
            let e = g.entry(d.name.clone()).or_default();
            e.extend(dr.callees.iter().map(|&c| p.defs[c].name.clone()));
            crate::tast_rules::impl_sig::walk(&b.body, &mut |x| match (&x.kind, &x.res) {
                // 関数の項目を値として渡す形 (`f(t.run)`): 渡した先で呼ばれうるので辺にする。
                (TKind::Path(segs), _) => {
                    if let Some(crate::program::Target::Fn(i) | crate::program::Target::Sig(i)) = p.lookup_fqn(&segs.join(".")) {
                        e.insert(p.defs[i].name.clone());
                    }
                }
                // 関数の値・dyn 越しの呼び出しは呼び先が決まらない (unsafe_report::UNKNOWN_CALLEE)。
                (TKind::Call { .. } | TKind::MCall { .. }, Some(Callee::Local(_) | Callee::Dyn(_))) => {
                    e.insert(crate::unsafe_report::UNKNOWN_CALLEE.to_string());
                }
                _ => {}
            });
        }
    }
}

/// process.spawn を宣言する標準ライブラリの関数 (EF11 の印の種。graph_record が検査した Program の宣言から集める)。
static SPAWNS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// 標準ライブラリの関数 `fqn` が process.spawn を宣言するか (EF11 の印の種)。
pub fn row_spawns(fqn: &str) -> bool {
    SPAWNS.lock().unwrap().contains(fqn)
}
