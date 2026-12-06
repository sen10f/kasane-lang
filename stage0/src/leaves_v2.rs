//! 段 2a の EF2: 効果の葉の表の版 2 (22 葉) の推論を影で回す (docs/plan/実装計画.d/stage2-steps.md の EF2)。
//! `KSN_2A=shadow` のときだけ、関数ごとに `D2A\t<ファイル>\t<鍵>\t<版 2 の葉>\t<出るはずの符号,…>` を stderr に出す。
//! ヘッダ・診断・受理は変えない。版 2 を既定にする EF4 で、この推論を D5 (effects_exact.rs) の表の版に寄せて消す。
//!
//! 葉の求め方: 呼び先が標準ライブラリなら spec/stdlib/leaves_v2.toml の行 (細分化 3 章)、利用者の関数なら本体からの推移
//! (不動点)、extern は宣言の欄が無いので決まらない (EF10 の前)。本体の効果が決まらない形 (D5 の uncertain と同じ理由、
//! 局所の関数値・dyn 越しの効果) は葉を `?` にし、名前の検査 (E4032・E4033) の符号だけを出す。
//! 出るはずの符号: E4032 (親の名前)、E4033=1 / E4033=0 (未知の名前。候補が 1 つに決まるか)、E4001 (版 2 で足りない葉。
//! 親は展開表 (b) で覆うとみなす)、E4025 (版 2 の葉として書いた名前が本体より広い)、E4034 (欄の無い extern)、
//! E4036 (`Fn*` 境界の効果実引数の省略。EF9)。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use crate::check::is_effect_var;
use crate::effects::{self, NameCheck};
use crate::program::{Def, Program};
use crate::tast::{Callee, TExpr, TKind, Tast};

pub const TABLE: &str = include_str!("../../spec/stdlib/leaves_v2.toml");

/// fqn → (版 2 の葉, 根拠の行)。
pub fn table() -> &'static HashMap<String, (Vec<String>, String)> {
    static T: OnceLock<HashMap<String, (Vec<String>, String)>> = OnceLock::new();
    T.get_or_init(|| parse(TABLE).expect("spec/stdlib/leaves_v2.toml が読めない"))
}

pub fn parse(text: &str) -> Result<HashMap<String, (Vec<String>, String)>, String> {
    let v: toml::Value = text.parse().map_err(|e| format!("{}", e))?;
    let mut out = HashMap::new();
    for (k, r) in v.as_table().ok_or("表でない")? {
        let leaves = r.get("leaves").and_then(|x| x.as_array()).ok_or_else(|| format!("{} に leaves が無い", k))?;
        let leaves: Vec<String> = leaves.iter().map(|x| x.as_str().map(String::from).ok_or_else(|| format!("{} の leaves が文字列でない", k))).collect::<Result<_, _>>()?;
        let at = r.get("at").and_then(|x| x.as_str()).ok_or_else(|| format!("{} に at が無い", k))?.to_string();
        out.insert(k.clone(), (leaves, at));
    }
    Ok(out)
}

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

/// 版 2 の葉 (効果変数を除く)。None は決まらない。
type Leaves = Option<BTreeSet<String>>;

fn callee_leaves(p: &Program, ci: usize, sets: &HashMap<usize, Leaves>) -> Leaves {
    let c = &p.defs[ci];
    if c.kw == "extern" {
        // 欄の無い extern は決まらない (E4034)。欄があれば宣言の葉 (版 1 の名前は展開表 (b) で写す)。
        return c.panics.as_ref().map(|_| v2_names(&c.uses));
    }
    if c.name == "std.task.await_js" {
        return None; // 宿主の import は extern と同じく申告が要る (細分化 7.5)。申告の欄はまだ無い
    }
    if in_std(c) {
        if let Some((l, _)) = table().get(&c.name) {
            return Some(l.iter().filter(|x| !is_effect_var(x)).cloned().collect());
        }
        if c.uses.iter().all(|u| is_effect_var(u)) {
            return Some(BTreeSet::new());
        }
        // 行の無い非公開の補助は、`check-stdlib` で本体から求めたときだけ使う (下の推移と同じ)。
    }
    match sets.get(&ci) {
        Some(s) => s.clone(),
        None if c.uses.iter().all(|u| is_effect_var(u)) => Some(BTreeSet::new()),
        None => None,
    }
}

/// 宣言に書いた名前を版 2 の葉にする: 版 2 の葉はそのまま、版 1 の親は展開表 (b) で写す。効果変数は除く。
fn v2_names(u: &[String]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for x in u.iter().filter(|x| !is_effect_var(x)) {
        match effects::check_name(x, 2) {
            NameCheck::Ok => {
                out.insert(x.clone());
            }
            _ => out.extend(effects::v1_to_v2(x).into_iter().map(String::from)),
        }
    }
    out
}

/// 欄の無い extern で、E4034 の例外 (処理系の panic の入口) に当たるもの (信頼の変換 2.2 の 4)。
const E4034_EXEMPT: &[&str] = &["core.panic.rt_panic"];

/// 影の推論を回し、`user` の関数ごとに D2A の行を出す。同じ関数は 1 回の実行で 1 度だけ出す (旧い検査と新しい検査の両方が呼ぶ)。
pub fn shadow(p: &Program, user: &[usize], tast: &Tast) {
    let mut directs: HashMap<usize, Direct> = HashMap::new();
    let mine: HashSet<usize> = user.iter().copied().collect();
    for (&di, b) in &tast.bodies {
        let d = &p.defs[di];
        // 標準ライブラリの本体は行 (leaves_v2.toml) で読むので推移させない。`ksn check-stdlib` で検査する側のときだけ数える。
        if d.kw == "fn" && (!in_std(d) || mine.contains(&di)) {
            directs.insert(di, direct(p, d, &b.body));
        }
    }
    // 不動点: 空から始めて和を広げる (再帰も止まる)。決まらない呼び先を持つ関数は決まらない。
    let mut sets: HashMap<usize, Leaves> = directs.keys().map(|&k| (k, Some(BTreeSet::new()))).collect();
    for _ in 0..=directs.len() {
        let mut changed = false;
        for (&di, dr) in &directs {
            let mut acc: Leaves = if dr.uncertain.is_some() { None } else { Some(BTreeSet::new()) };
            for &ci in &dr.callees {
                match (acc.as_mut(), callee_leaves(p, ci, &sets)) {
                    (Some(a), Some(l)) => a.extend(l),
                    (Some(_), None) => acc = None,
                    _ => {}
                }
            }
            if sets.get(&di) != Some(&acc) {
                sets.insert(di, acc);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    static SEEN: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    for &di in user {
        let d = &p.defs[di];
        if d.kw == "extern" {
            // 欄の無い extern は E4034 (fix は埋めない)。欄があれば宣言の名前の検査だけ。
            if !seen.lock().unwrap().insert((d.file.clone(), d.name.clone())) {
                continue;
            }
            let (leaves, mut codes) = judge(d, None);
            if d.panics.is_none() && !E4034_EXEMPT.contains(&d.name.as_str()) {
                codes.push("E4034".into());
            }
            let leaves = if d.panics.is_some() { v2_names(&d.uses).into_iter().collect::<Vec<_>>().join(",") } else { leaves };
            eprintln!("D2A	{}	{}	{}	{}", d.file, d.name, leaves, codes.join(","));
            continue;
        }
        if d.kw != "fn" || d.body.is_none() || !directs.contains_key(&di) {
            continue;
        }
        if !seen.lock().unwrap().insert((d.file.clone(), d.name.clone())) {
            continue;
        }
        let (leaves, mut codes) = judge(d, sets.get(&di).cloned().flatten());
        // EF9: `Fn*` 境界の効果実引数の省略 (program.rs の elide_fn_effects が `E$F` を補った関数) は E4036。
        // 既定で拒むのは EF4 (段 1b の既定化の検証が頼る check の出力を変えないため、段 2a の間は影で数えるだけ)。
        if d.generics.iter().any(|g| g.1.starts_with("E$")) {
            codes.push("E4036".into());
        }
        eprintln!("D2A\t{}\t{}\t{}\t{}", d.file, d.name, leaves, codes.join(","));
    }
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

/// 版 2 の行が process.spawn を持つ標準ライブラリの関数か (EF11 の印の種)。
pub fn row_spawns(fqn: &str) -> bool {
    table().get(fqn).is_some_and(|(l, _)| l.iter().any(|x| x == "process.spawn"))
}

/// 宣言 `d` と版 2 の葉 `got` (None は決まらない) から、(葉の文字列, 出るはずの符号)。
fn judge(d: &Def, got: Leaves) -> (String, Vec<String>) {
    let mut codes = vec![];
    let mut cover: Vec<String> = vec![];
    let mut own_leaves: Vec<String> = vec![];
    for u in &d.uses {
        match effects::check_name(u, 2) {
            NameCheck::Ok if is_effect_var(u) => {}
            NameCheck::Ok => {
                cover.push(u.clone());
                own_leaves.push(u.clone());
            }
            NameCheck::Parent(_) => {
                codes.push("E4032".to_string());
                cover.extend(effects::v1_to_v2(u).into_iter().map(String::from));
            }
            NameCheck::Unknown(c) => codes.push(if c.len() == 1 { "E4033=1" } else { "E4033=0" }.to_string()),
        }
    }
    let Some(got) = got else { return ("?".into(), codes) };
    let req = effects::reduce_v(2, &got.iter().cloned().collect::<Vec<_>>());
    let vars = d.uses.iter().any(|u| is_effect_var(u));
    if !vars {
        if req.iter().any(|l| !effects::covers_v(2, &cover, l)) {
            codes.push("E4001".into());
        }
        if !d.has_impls && own_leaves.iter().any(|o| !effects::covers_v(2, &req, o)) {
            codes.push("E4025".into());
        }
    }
    (req.join(","), codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdlib() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../spec/stdlib")
    }

    /// 行の葉は版 2 の葉か効果変数で、根拠の行 (`at`) は今の宣言の行を指す (名前の最後の区切りがその行にある)。
    #[test]
    fn every_row_is_v2_leaves_and_points_at_its_declaration() {
        for (k, (lv, at)) in table() {
            for l in lv {
                assert_eq!(effects::check_name(l, 2), NameCheck::Ok, "{} の {}", k, l);
            }
            let (f, n) = at.rsplit_once(':').unwrap();
            let text = std::fs::read_to_string(stdlib().join(f)).unwrap_or_else(|_| panic!("{} の {} が無い", k, f));
            let line = text.lines().nth(n.parse::<usize>().unwrap() - 1).unwrap_or("");
            assert!(line.starts_with(&format!("fn {}", k)), "{} の根拠の行 {} は `{}`", k, at, line);
        }
    }

    /// 網羅: uses が空でない公開の標準ライブラリの関数は、すべて行を持つ。
    #[test]
    fn every_public_std_function_with_effects_has_a_row() {
        let mut missing = vec![];
        let mut stack = vec![stdlib()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !matches!(p.extension().and_then(|x| x.to_str()), Some("sig" | "ksnl")) {
                    continue;
                }
                for l in std::fs::read_to_string(&p).unwrap().lines() {
                    let Some(rest) = l.strip_prefix("fn ") else { continue };
                    let name: String = rest.chars().take_while(|c| *c != '(' && *c != '[').collect();
                    let Some(u) = l.split(" uses [").nth(1).and_then(|x| x.split(']').next()) else { continue };
                    let public = l.ends_with(" pub") || l.contains(" impls ");
                    if public && !u.trim().is_empty() && !table().contains_key(&name) {
                        missing.push(name);
                    }
                }
            }
        }
        assert!(missing.is_empty(), "leaves_v2.toml に行が無い: {:?}", missing);
    }

    #[test]
    fn rows_follow_the_design_table() {
        let t = table();
        let g = |k: &str| t[k].0.join(",");
        assert_eq!(g("std.fs.open"), "io.fs.read");
        assert_eq!(g("std.fs.File.read"), "io.handle");
        assert_eq!(g("std.process.Command.new"), "alloc");
        assert_eq!(g("std.process.Command.spawn"), "process.spawn");
        assert_eq!(g("std.io.print_line"), "io.console.out");
        assert_eq!(g("std.env.arg"), "env.args");
        assert_eq!(g("core.sync.AtomicU64.load"), "state");
        assert_eq!(g("std.log.info"), "io.console.err,time.wall,alloc");
        assert_eq!(g("std.display.Window.open"), "io.display");
        assert_eq!(g("std.display.clipboard_get"), "io.clipboard.read");
        assert_eq!(g("std.display.png_write"), "io.fs.write");
        assert_eq!(g("std.display.shape_text"), "io.fs.read,alloc");
    }

    /// EF6: state を持つ行は細分化 3 章の表 (:248・:251・:254・:256) の操作ちょうど 20 個 (Atomic の 14 操作、Mutex.lock・RwLock の
    /// 2 つ、Sender.send・Receiver.recv、JoinHandle.join) で、Atomic の new (操作でない) とガードの get・drop には付かない。
    #[test]
    fn state_rows_are_exactly_the_shared_state_operations() {
        let mut got: Vec<&str> = table().iter().filter(|(_, (lv, _))| lv.iter().any(|l| l == "state")).map(|(k, _)| k.as_str()).collect();
        got.sort();
        let mut want = vec!["std.sync.Mutex.lock", "std.sync.RwLock.read", "std.sync.RwLock.write", "std.sync.Sender.send", "std.sync.Receiver.recv", "std.thread.JoinHandle.join"];
        let ops = |t: &str| -> Vec<String> {
            let mut v = vec!["compare_exchange", "load", "store", "swap"];
            if t != "AtomicBool" {
                v.push("fetch_add");
            }
            v.into_iter().map(|o| format!("core.sync.{}.{}", t, o)).collect()
        };
        let atomics: Vec<String> = ["AtomicBool", "AtomicU64", "AtomicUsize"].iter().flat_map(|t| ops(t)).collect();
        want.extend(atomics.iter().map(|s| s.as_str()));
        want.sort();
        assert_eq!(got, want);
        for k in &got {
            assert_eq!(table()[*k].0, ["state"], "{} は state だけ", k);
        }
    }
}
