//! G13 (停止の一部) の判定の部品 (設計_信頼の変換.md 2.13)。関数ごとに may_diverge の理由を返し、理由が空なら total。
//! fail-closed で、分からない形はすべて理由を付ける。段 2b の L7 から、閉路は支配の検査で数え上げのループか確かめ、
//! 依存の総称でない pub の関数の印を lock の `[[package.api]] term` に書いて承認の門に掛ける (隠しの `KSN_TERM_STATS` は基準線の計測)。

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

/// 隠しの計測 `KSN_DEPTH_STATS=1` (G12 の (d)、設計_信頼の変換.md 2.12): 根 (入口・試験・spawn の本体 `ksn.thr.site.*`) ごとに
/// `DEPTH	<ファイル>	<根>	<entry|test|spawn>	<D|unbounded:理由,…>` を stderr に出す (tests/depth_stats.py が数える)。
/// 根は VM の `ksn run`・`ksn test` と同じ下ろし (入口・全試験を根にした遅延の下ろし) で見る。下ろせなかった根は `unbounded:unlowered`。合否は変えない。
pub fn depth_stats_hidden(prog: Option<&crate::program::Program>, user: &[usize], entry: Option<&str>) {
    if std::env::var_os("KSN_DEPTH_STATS").is_none() {
        return;
    }
    let Some(p) = prog else { return };
    use crate::kir_lower::{PTR_CHECK_READ, PTR_CHECK_WRITE, PTR_PIN};
    let builtin = |c: &str| crate::vm::bc::Rt::of(c).is_some() || [PTR_CHECK_READ, PTR_CHECK_WRITE, PTR_PIN].contains(&c);
    let tests: Vec<usize> = user.iter().copied().filter(|&i| p.defs[i].kw == "test" && p.defs[i].body.is_some() && !crate::project::is_stdlib_file(&p.defs[i].file)).collect();
    let mut runs = vec![];
    if let Some(e) = entry.and_then(|e| user.iter().find(|&&i| p.defs[i].name == e)) {
        runs.push((crate::kir_lower::lower_program_lazy(p, user, &p.defs[*e].name), vec![(*e, "entry")]));
    }
    if !tests.is_empty() {
        runs.push((crate::kir_lower::lower_tests_lazy(p, user, &tests), tests.iter().map(|&t| (t, "test")).collect()));
    }
    let mut sites = HashSet::new();
    for (lo, defs) in runs {
        let mut roots: Vec<(String, String, &str)> = defs.into_iter().map(|(i, k)| (p.defs[i].file.clone(), p.defs[i].name.clone(), k)).collect();
        for f in lo.module.funcs.iter().filter(|f| f.key.starts_with("ksn.thr.site.") && sites.insert(f.key.clone())) {
            roots.push((lo.lines.get(&f.key).map_or("?".into(), |l| l.file.clone()), f.key.clone(), "spawn"));
        }
        let keys: Vec<&str> = roots.iter().map(|r| r.1.as_str()).collect();
        for ((file, root, kind), b) in roots.iter().zip(crate::kverify::depth::bounds(&lo.module, &keys, &builtin)) {
            let v = match b {
                _ if lo.module.find(root).is_none() => "unbounded:unlowered".to_string(),
                Ok(d) => d.to_string(),
                Err(w) => format!("unbounded:{}", w.join(",")),
            };
            eprintln!("DEPTH	{}	{}	{}	{}", file, root, kind, v);
        }
    }
}

/// L7 (2.13 の「範囲と印」): 依存パッケージごとの、総称でない pub の関数の停止の印 (`"total"` か `"may_diverge"`)。
/// 依存の定義を根にして KIR に下ろし (呼び先だけ)、`judge` で決める。下ろせなかった関数は may_diverge (fail-closed)。
/// 総称の関数 (型・効果・const の引数を持つもの) は載せない (インスタンスは証明書で出す)。
pub fn dep_terms(p: &crate::program::Program, deps: &[crate::project::Package]) -> HashMap<String, crate::lockapi::Terms> {
    let owner: HashMap<&str, &str> = deps.iter().flat_map(|d| d.sources.iter().map(move |s| (s.path.as_str(), d.name.as_str()))).collect();
    let pick: Vec<(usize, &str)> = p
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kw == "fn" && d.body.is_some() && d.header.split_whitespace().last() == Some("pub") && d.generics.iter().all(|g| g.0 == "life"))
        .filter_map(|(i, d)| owner.get(d.file.as_str()).map(|&n| (i, n)))
        .collect();
    let mut out: HashMap<String, crate::lockapi::Terms> = HashMap::new();
    if pick.is_empty() {
        return out;
    }
    let idx: Vec<usize> = pick.iter().map(|x| x.0).collect();
    let lo = crate::kir_lower::lower_user_lazy(p, &idx);
    let j = judge(&lo.module);
    for (i, dn) in pick {
        let name = &p.defs[i].name;
        let t = if j.get(name).is_some_and(|w| w.is_empty()) { "total" } else { "may_diverge" };
        out.entry(dn.to_string()).or_default().insert(name.clone(), t.to_string());
    }
    out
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
    let rec = crate::kverify::callgraph::recursive_keys(m);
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
                        } else if c.starts_with("dyn.call.") || c == "dyn.drop" {
                            // dyn のメソッドと解放は閉じた世界の振り分けの補助を直接呼ぶ形に下りるが、呼び先の impl は
                            // 下ろした範囲 (依存だけを根にした dep_terms では根の impl が入らない) で変わるので間接と数える (2.13 の規則 3)。
                            add("indirect".into());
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

/// 入口から辿れるブロックの支配の集合 (`dom[b]` は b を支配するブロック。辿れないブロックは空)。反復で固定点を取る。
fn dominators(n: usize, succ: &dyn Fn(usize) -> Vec<usize>) -> Vec<HashSet<usize>> {
    let mut preds: Vec<Vec<usize>> = vec![vec![]; n];
    let mut reach = vec![false; n];
    let mut todo = if n > 0 { vec![0] } else { vec![] };
    while let Some(b) = todo.pop() {
        if std::mem::replace(&mut reach[b], true) {
            continue;
        }
        for t in succ(b) {
            preds[t].push(b);
            todo.push(t);
        }
    }
    let all: HashSet<usize> = (0..n).filter(|&b| reach[b]).collect();
    let mut dom: Vec<HashSet<usize>> = (0..n).map(|b| if b == 0 { [0].into() } else if reach[b] { all.clone() } else { HashSet::new() }).collect();
    loop {
        let mut changed = false;
        for b in 1..n {
            if !reach[b] {
                continue;
            }
            let mut d: Option<HashSet<usize>> = None;
            for &p in preds[b].iter().filter(|&&p| reach[p]) {
                d = Some(match d {
                    None => dom[p].clone(),
                    Some(x) => x.intersection(&dom[p]).copied().collect(),
                });
            }
            let mut d = d.unwrap_or_default();
            d.insert(b);
            if d != dom[b] {
                dom[b] = d;
                changed = true;
            }
        }
        if !changed {
            return dom;
        }
    }
}

/// 関数の制御の閉路のうち、数え上げのループ (2.13 の規則 2) でないものの理由。
/// 閉路はどれも、DFS の後ろ向きの辺 u → h を 1 本は含む。h が u を支配しない (入口の 2 つある閉路) なら `loop`。
/// 支配するなら頭 h の自然なループ (h へ戻る辺すべての本体の和) を見て、頭の引数 p について、頭の出口の条件が `p < e`、
/// e がループの外で定義されて頭を支配し、頭へ戻る辺はどれも p + 1 を渡すときだけ数え上げとする (それ以外は `loop`・`loop-iter`)。
fn loop_reasons(f: &Func) -> Vec<String> {
    let n = f.blocks.len();
    let succ = |b: usize| -> Vec<(usize, &Vec<VId>)> {
        match &f.blocks[b].term {
            Term::Br((t, a)) => vec![(*t, a)],
            Term::BrIf(_, (t, a), (e, c)) => vec![(*t, a), (*e, c)],
            _ => vec![],
        }
    };
    let dom = dominators(n, &|b| succ(b).into_iter().map(|(t, _)| t).collect());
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
    // v を定義するブロック (引数か命令の行き先)。
    let def_block = |v: VId| (0..n).find(|&b| f.blocks[b].params.iter().any(|(p, _)| *p == v) || f.blocks[b].insts.iter().any(|i| i.dst == v));
    let op_of = |v: VId| f.blocks.iter().flat_map(|b| &b.insts).find(|i| i.dst == v).map(|i| &i.op);
    let mut why = vec![];
    let mut add = |w: String| {
        if !why.contains(&w) {
            why.push(w);
        }
    };
    let mut heads: Vec<usize> = vec![];
    for &(u, h) in &back {
        if !dom[u].contains(&h) {
            // 入口の 2 つある閉路 (還元できない制御)。数え上げの形を確かめられないので fail-closed。
            add("loop".into());
        } else if !heads.contains(&h) {
            heads.push(h);
        }
    }
    for h in heads {
        // 自然なループの本体: h へ戻る辺 (h が支配するブロックから) の元から、h を越えずに逆に辿れるブロック。
        let latches: Vec<usize> = preds[h].iter().copied().filter(|&u| dom[u].contains(&h)).collect();
        let mut body: HashSet<usize> = [h].into();
        let mut todo = latches.clone();
        while let Some(x) = todo.pop() {
            if body.insert(x) {
                todo.extend(&preds[x]);
            }
        }
        let counting = (|| {
            let Term::BrIf(c, (t, _), (e, _)) = &f.blocks[h].term else { return false };
            let Some(Op::Cmp { cc: Cc::Lt, a: p, b: end, .. }) = f.blocks[h].insts.iter().find(|i| i.dst == *c).map(|i| &i.op) else { return false };
            let Some(k) = f.blocks[h].params.iter().position(|(v, _)| v == p) else { return false };
            if !body.contains(t) || body.contains(e) {
                return false;
            }
            // 終わりの値 e はループの外で定義され、その場所が頭を支配する (SSA なので本体の中では変わらない)。
            match def_block(*end) {
                Some(d) if !body.contains(&d) && dom[h].contains(&d) => {}
                _ => return false,
            }
            // 頭へ戻る辺はどれも p + 1 を渡す。
            latches.iter().all(|&u| {
                succ(u).iter().filter(|(t, _)| *t == h).all(|(_, args)| {
                    matches!(args.get(k).and_then(|&v| op_of(v)), Some(Op::Arith { op: Aop::Add, a, b, .. }) if a == p && matches!(op_of(*b), Some(Op::Const(1))))
                })
            })
        })();
        if counting {
            continue;
        }
        let next = body.iter().flat_map(|&b| &f.blocks[b].insts).find_map(|i| match &i.op {
            Op::Call { callee, .. } if callee.contains(".next") => Some(callee.clone()),
            _ => None,
        });
        add(next.map_or("loop".to_string(), |c| format!("loop-iter:{}", c)));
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

    /// L7: 支配の検査。入口の 2 つある閉路 (頭が戻る辺の元を支配しない) は、数え上げの形でも may_diverge。
    /// 頭へ戻る辺が 2 本あり 1 本でも p + 1 でなければ may_diverge。extern・待つ実行時の補助 (join) も理由になる。
    #[test]
    fn dominators_decide_counting_loops() {
        // 入口の 2 つある閉路: 0 → 4 → 3 (頭) と 0 → 2 (本体) の両方から入り、終わりの値 10 は片側の入口 4 で定義する。
        // 旧い判定 (後ろ向きの辺 2 → 3 の本体を前に辿るだけで支配を見ない) は、本体 {3, 2, 0} の外で 10 が定義されるので
        // 数え上げ (total) にしていた。支配の検査では 3 が 2 を支配しないので may_diverge。
        let irr = func("m.irr", vec![
            blk(vec![0], vec![(9, Op::Cmp { cc: Cc::Lt, ty: Ty::U64, a: 0, b: 0 })], Term::BrIf(9, (4, vec![]), (2, vec![]))),
            blk(vec![], vec![], Term::Ret(0)),
            blk(vec![], vec![(4, Op::Const(1)), (5, Op::Arith { op: Aop::Add, mode: crate::kir::Mode::Wrap, a: 2, b: 4 })], Term::Br((3, vec![5]))),
            blk(vec![2], vec![(3, Op::Cmp { cc: Cc::Lt, ty: Ty::U64, a: 2, b: 10 })], Term::BrIf(3, (2, vec![]), (1, vec![]))),
            blk(vec![], vec![(10, Op::Const(5)), (1, Op::Const(0))], Term::Br((3, vec![1]))),
        ]);
        // dyn のメソッド・解放の補助の呼び出しは間接 (2.13 の規則 3)。
        let dynf = func("m.dyn", vec![blk(vec![0], vec![(1, Op::Call { callee: "dyn.call.m.Run.go".into(), args: vec![0] })], Term::Ret(1))]);
        let dropf = func("m.drop", vec![blk(vec![0], vec![(1, Op::Call { callee: "dyn.drop".into(), args: vec![0, 0] })], Term::Ret(0))]);
        // 本体 2 から頭 3 へ戻る辺に加えて、本体の中の別のブロック 4 からも頭へ p + 2 で戻る。
        let mut two = counting("m.two", 1);
        two.blocks[2].term = Term::BrIf(3, (3, vec![5]), (4, vec![]));
        two.blocks.push(blk(vec![], vec![(6, Op::Const(2)), (7, Op::Arith { op: Aop::Add, mode: crate::kir::Mode::Wrap, a: 2, b: 6 })], Term::Br((3, vec![7]))));
        let mut ext = func("m.ext", vec![blk(vec![0], vec![], Term::Ret(0))]);
        ext.link = Some("c:abs".into());
        let join = func("m.join", vec![blk(vec![0], vec![(1, Op::Call { callee: "ksn.thr.join".into(), args: vec![0] })], Term::Ret(1))]);
        let j = judged(vec![counting("m.for", 1), irr, two, ext, join, dynf, dropf]);
        assert_eq!(j["m.for"], Vec::<String>::new());
        assert_eq!(j["m.irr"], vec!["loop"]);
        assert_eq!(j["m.dyn"], vec!["indirect"]);
        assert_eq!(j["m.drop"], vec!["indirect"]);
        assert_eq!(j["m.two"], vec!["loop"]);
        assert_eq!(j["m.ext"], vec!["extern"]);
        assert_eq!(j["m.join"], vec!["wait:ksn.thr.join"]);
    }
}
