//! G13 (停止の一部) の判定の部品 (設計_信頼の変換.md 2.13)。段 0 では隠しの `KSN_TERM_STATS` の基準線を取るためだけに使い、
//! 合否も lock も変えない。関数ごとに may_diverge の理由を返し、理由が空なら total。fail-closed で、分からない形はすべて理由を付ける。

use std::collections::{HashMap, HashSet};

use crate::kir::{Aop, Cc, Func, Module, Op, ProcFn, Term, VId};

/// 隠しの計測 `KSN_TERM_STATS=1`: 利用者の関数ごとに `TERM	<ファイル>	<鍵>	<total|理由,…>` を stderr に出す
/// (tests/term_stats.py が数える。KSN_D5_STATS と同じ形)。下ろせなかった関数は `unlowered`。合否は変えない。
pub fn stats_hidden(prog: Option<&crate::program::Program>, user: &[usize]) {
    if std::env::var_os("KSN_TERM_STATS").is_none() {
        return;
    }
    let Some(p) = prog else { return };
    let lo = crate::kir_lower::lower_user(p, user);
    let j = judge(&lo.module);
    for f in lo.module.funcs.iter().filter(|f| f.origin == crate::kir::Origin::User) {
        let file = lo.lines.get(&f.key).map_or("?", |l| l.file.as_str());
        let w = &j[&f.key];
        eprintln!("TERM	{}	{}	{}", file, f.key, if w.is_empty() { "total".to_string() } else { w.join(",") });
    }
    for &i in user {
        let d = &p.defs[i];
        if crate::project::is_stdlib_file(&d.file) {
            continue;
        }
        let pre = format!("{}<", d.name);
        for (k, _) in lo.unsupported.iter().filter(|(k, _)| *k == d.name || k.starts_with(&pre)) {
            eprintln!("TERM	{}	{}	unlowered", d.file, k);
        }
    }
}

/// 待たない実行時の補助 (スレッドの生成・解放・atomic)。子の本体は数えない (2.13 の規則 5)。
const NOWAIT: &[&str] = &[
    "ksn.thr.new",
    "ksn.thr.ent",
    "ksn.thr.start",
    "ksn.thr.release",
    "ksn.thr.unlock",
    "ksn.thr.minit",
    "ksn.thr.munlock",
    "ksn.thr.rwunlock",
    "ksn.thr.has_pending",
];

/// 鍵 → may_diverge の理由 (空なら total)。直接の理由は `recursion`・`loop`・`loop-iter:<呼び先>`・`indirect`・`extern`・
/// `wait:<操作>`・`suspend`・`missing:<呼び先>`、呼び先から移った理由は `via-<理由の種類>`。
pub fn judge(m: &Module) -> HashMap<String, Vec<String>> {
    let byk: HashMap<&str, &Func> = m.funcs.iter().map(|f| (f.key.as_str(), f)).collect();
    let rec = crate::kir_opt::recursive_keys(m);
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut edges: HashMap<&str, Vec<&str>> = HashMap::new();
    for f in &m.funcs {
        let mut why: Vec<String> = vec![];
        let mut add = |w: String| {
            if !why.contains(&w) {
                why.push(w);
            }
        };
        if f.link.is_some() {
            add("extern".into());
        }
        if rec.contains(&f.key) {
            add("recursion".into());
        }
        for w in loop_reasons(f) {
            add(w);
        }
        let mut cs = vec![];
        for b in &f.blocks {
            for i in &b.insts {
                match &i.op {
                    Op::CallIndirect { .. } => add("indirect".into()),
                    Op::Call { callee, .. } => {
                        let c = callee.as_str();
                        if NOWAIT.contains(&c) || c.starts_with("ksn.atm.") {
                        } else if ["ksn.task.", "ksn.wrap.", "ksn.mt.", "ksn.io."].iter().any(|p| c.starts_with(p)) {
                            add(crate::effects::SUSPEND.into());
                        } else if c.starts_with("ksn.thr.") && !c.starts_with("ksn.thr.site.") {
                            add(format!("wait:{}", c));
                        } else if c == f.key {
                            // 自己再帰は上の recursion で数えた。
                        } else if byk.contains_key(c) {
                            cs.push(c);
                        } else {
                            add(format!("missing:{}", c));
                        }
                    }
                    op => {
                        if let Some(w) = waits(op) {
                            add(format!("wait:{}", w));
                        }
                    }
                }
            }
        }
        edges.insert(&f.key, cs);
        out.insert(f.key.clone(), why);
    }
    // 呼び先の理由を固定点で移す (理由の種類ごとに 1 つ)。
    loop {
        let mut changed = false;
        for f in &m.funcs {
            let mut add: Vec<String> = vec![];
            for &c in &edges[f.key.as_str()] {
                for w in &out[c] {
                    let kind = w.strip_prefix("via-").unwrap_or(w).split(':').next().unwrap_or(w);
                    let v = format!("via-{}", kind);
                    if !out[&f.key].contains(&v) && !add.contains(&v) {
                        add.push(v);
                    }
                }
            }
            if !add.is_empty() {
                out.get_mut(&f.key).unwrap().extend(add);
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

/// 待ちうる基本操作の名前 (2.13 の規則 5)。io の書き込みもパイプでは待ちうるので含める。
fn waits(op: &Op) -> Option<&'static str> {
    Some(match op {
        Op::Write { .. } => "write",
        Op::NetListen { .. } | Op::NetConnect { .. } | Op::NetAccept { .. } | Op::NetRead { .. } | Op::NetWrite { .. } | Op::NetFlush { .. } | Op::NetClose { .. } | Op::NetSys { .. } => "net",
        Op::FsCreate { .. } | Op::FsOpen { .. } | Op::FsExists { .. } | Op::FsRemove { .. } | Op::FsSys { .. } | Op::FsClose { .. } | Op::FsFlush { .. } | Op::FsRead { .. } | Op::FsSync { .. } | Op::FsWrite { .. } => "fs",
        Op::Proc { f: ProcFn::Wait | ProcFn::Output | ProcFn::Spawn, .. } => "process",
        _ => return None,
    })
}

/// 関数の制御の閉路のうち、数え上げのループ (2.13 の規則 2) でないものの理由。
// shortcut: 支配を見ずに DFS の後ろ向きの辺で閉路を取る。段 2b で前段の判定にするときに支配の検査に替える。
fn loop_reasons(f: &Func) -> Vec<String> {
    let n = f.blocks.len();
    let succ = |b: usize| -> Vec<(usize, &Vec<VId>)> {
        match &f.blocks[b].term {
            Term::Br((t, a)) => vec![(*t, a)],
            Term::BrIf(_, (t, a), (e, c)) => vec![(*t, a), (*e, c)],
            _ => vec![],
        }
    };
    let mut preds: Vec<Vec<usize>> = vec![vec![]; n];
    for b in 0..n {
        for (t, _) in succ(b) {
            preds[t].push(b);
        }
    }
    // 後ろ向きの辺 (u → h): DFS で h がまだ途中にあるもの。
    let mut state = vec![0u8; n];
    let mut back = vec![];
    let mut stack = vec![(0usize, 0usize)];
    if n > 0 {
        state[0] = 1;
    }
    while let Some(&(b, k)) = stack.last() {
        let ss = succ(b);
        if k < ss.len() {
            let t = ss[k].0;
            stack.last_mut().unwrap().1 += 1;
            match state[t] {
                0 => {
                    state[t] = 1;
                    stack.push((t, 0));
                }
                1 => back.push((b, t)),
                _ => {}
            }
        } else {
            state[b] = 2;
            stack.pop();
        }
    }
    let def = |v: VId, body: &HashSet<usize>| {
        body.iter().any(|&b| f.blocks[b].params.iter().any(|(p, _)| *p == v) || f.blocks[b].insts.iter().any(|i| i.dst == v))
    };
    let op_of = |v: VId| f.blocks.iter().flat_map(|b| &b.insts).find(|i| i.dst == v).map(|i| &i.op);
    let mut why = vec![];
    for &(u, h) in &back {
        let mut body: HashSet<usize> = [h].into();
        let mut todo = vec![u];
        while let Some(x) = todo.pop() {
            if body.insert(x) {
                todo.extend(&preds[x]);
            }
        }
        let counting = (|| {
            let Term::BrIf(c, (t, _), (e, _)) = &f.blocks[h].term else { return false };
            let Some(Op::Cmp { cc: Cc::Lt, a: p, b: end, .. }) = f.blocks[h].insts.iter().find(|i| i.dst == *c).map(|i| &i.op) else { return false };
            let Some(k) = f.blocks[h].params.iter().position(|(v, _)| v == p) else { return false };
            if !body.contains(t) || body.contains(e) || def(*end, &body) {
                return false;
            }
            // 頭へ戻る辺 (この閉路のもの) はどれも p + 1 を渡す。
            succ(u).iter().filter(|(t, _)| *t == h).all(|(_, args)| {
                matches!(args.get(k).and_then(|&v| op_of(v)), Some(Op::Arith { op: Aop::Add, a, b, .. }) if a == p && matches!(op_of(*b), Some(Op::Const(1))))
            })
        })();
        if counting {
            continue;
        }
        let next = body.iter().flat_map(|&b| &f.blocks[b].insts).find_map(|i| match &i.op {
            Op::Call { callee, .. } if callee.contains(".next") => Some(callee.clone()),
            _ => None,
        });
        let w = next.map_or("loop".to_string(), |c| format!("loop-iter:{}", c));
        if !why.contains(&w) {
            why.push(w);
        }
    }
    why
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{Block, Inst, Origin, Ty};

    fn func(key: &str, blocks: Vec<Block>) -> Func {
        Func { fqn: key.into(), key: key.into(), uses: vec![], may_panic: false, stack: None, ret: Ty::U64, link: None, origin: Origin::User, blocks }
    }

    fn blk(params: Vec<VId>, insts: Vec<(VId, Op)>, term: Term) -> Block {
        Block { params: params.into_iter().map(|v| (v, Ty::U64)).collect(), insts: insts.into_iter().map(|(dst, op)| Inst { dst, ty: Ty::U64, op }).collect(), term }
    }

    /// `for i in range(0, n)` の下ろした形 (kir_lower_coll の数え上げ)。`step` が 1 でなければ while と同じ扱い。
    fn counting(key: &str, step: i128) -> Func {
        func(key, vec![
            blk(vec![0], vec![(1, Op::Const(0))], Term::Br((3, vec![1]))),
            blk(vec![], vec![], Term::Ret(0)),
            blk(vec![], vec![(4, Op::Const(step)), (5, Op::Arith { op: Aop::Add, mode: crate::kir::Mode::Wrap, a: 2, b: 4 })], Term::Br((3, vec![5]))),
            blk(vec![2], vec![(3, Op::Cmp { cc: Cc::Lt, ty: Ty::U64, a: 2, b: 0 })], Term::BrIf(3, (2, vec![]), (1, vec![]))),
        ])
    }

    fn judged(funcs: Vec<Func>) -> HashMap<String, Vec<String>> {
        judge(&Module { funcs, aggs: vec![], depth: 0, gen: vec![], sigs: vec![], decls: vec![] })
    }

    #[test]
    fn classifies_loops_recursion_and_calls() {
        let rec = func("m.rec", vec![blk(vec![0], vec![(1, Op::Call { callee: "m.rec".into(), args: vec![0] })], Term::Ret(1))]);
        let ind = func("m.ind", vec![blk(vec![0], vec![(1, Op::CallIndirect { f: 0, args: vec![] })], Term::Ret(1))]);
        let caller = func("m.caller", vec![blk(vec![0], vec![(1, Op::Call { callee: "m.while".into(), args: vec![0] })], Term::Ret(1))]);
        let j = judged(vec![counting("m.for", 1), counting("m.while", 2), rec, ind, caller]);
        assert_eq!(j["m.for"], Vec::<String>::new());
        assert_eq!(j["m.while"], vec!["loop"]);
        assert_eq!(j["m.rec"], vec!["recursion"]);
        assert_eq!(j["m.ind"], vec!["indirect"]);
        assert_eq!(j["m.caller"], vec!["via-loop"]);
    }
}
