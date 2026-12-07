//! 呼び出しの木と強連結成分 (Tarjan)。G12 (深さ) と G13 (停止) で共有する。

use std::collections::{HashMap, HashSet};

use crate::kir::{Module, Op};

/// 関数ごとの直接の呼び先 (`Op::Call` の呼び先の `m.funcs` での添字。重複なし。モジュールに無い呼び先は落とす)。
pub fn calls(m: &Module) -> Vec<Vec<usize>> {
    let idx: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    m.funcs
        .iter()
        .map(|f| {
            let mut cs = vec![];
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                if let Op::Call { callee, .. } = &i.op {
                    if let Some(&c) = idx.get(callee.as_str()) {
                        if !cs.contains(&c) {
                            cs.push(c);
                        }
                    }
                }
            }
            cs
        })
        .collect()
}

/// 輪 (自己再帰・相互再帰) に入る節点 → その強連結成分の番号 (Tarjan。輪に入らない節点は `None`)。
/// 番号は同じ輪かどうかを比べるためだけのもの。
pub fn cycles(adj: &[Vec<usize>]) -> Vec<Option<usize>> {
    let n = adj.len();
    let (mut index, mut low, mut on) = (vec![usize::MAX; n], vec![0usize; n], vec![false; n]);
    let (mut stack, mut counter, mut ncomp) = (vec![], 0usize, 0usize);
    let mut out = vec![None; n];
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        // 深い呼び出しの鎖でも Rust のスタックを溢れさせないよう、再帰でなく作業の列で回す。
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = counter;
        low[root] = counter;
        counter += 1;
        stack.push(root);
        on[root] = true;
        while let Some(&(v, e)) = work.last() {
            if e < adj[v].len() {
                work.last_mut().unwrap().1 += 1;
                let w = adj[v][e];
                if index[w] == usize::MAX {
                    index[w] = counter;
                    low[w] = counter;
                    counter += 1;
                    stack.push(w);
                    on[w] = true;
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                work.pop();
                if let Some(&(u, _)) = work.last() {
                    low[u] = low[u].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut members = vec![];
                    while let Some(w) = stack.pop() {
                        on[w] = false;
                        members.push(w);
                        if w == v {
                            break;
                        }
                    }
                    if members.len() > 1 || adj[v].contains(&v) {
                        for w in members {
                            out[w] = Some(ncomp);
                        }
                    }
                    ncomp += 1;
                }
            }
        }
    }
    out
}

/// 再帰 (直接・間接) を持つ関数の鍵の集合。
pub fn recursive_keys(m: &Module) -> HashSet<String> {
    cycles(&calls(m)).into_iter().zip(&m.funcs).filter_map(|(c, f)| c.map(|_| f.key.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{Block, Func, Inst, Origin, Term, Ty};

    fn func(key: &str, callees: &[&str]) -> Func {
        let insts = callees.iter().enumerate().map(|(i, c)| Inst { dst: i as u32 + 1, ty: Ty::U64, op: Op::Call { callee: (*c).into(), args: vec![0] } }).collect();
        Func { fqn: key.into(), key: key.into(), uses: vec![], may_panic: false, stack: None, ret: Ty::U64, link: None, origin: Origin::User, blocks: vec![Block { params: vec![(0, Ty::U64)], insts, term: Term::Ret(0) }] }
    }

    fn rec(funcs: Vec<Func>) -> Vec<String> {
        let m = Module { funcs, aggs: vec![], depth: 0, gen: vec![], sigs: vec![], decls: vec![] };
        let mut v: Vec<String> = recursive_keys(&m).into_iter().collect();
        v.sort();
        v
    }

    #[test]
    fn self_recursion() {
        assert_eq!(rec(vec![func("a", &["a", "b"]), func("b", &[])]), vec!["a"]);
    }

    #[test]
    fn mutual_recursion_and_callers() {
        // a → b → c → b: 輪は {b, c}。輪を呼ぶだけの a は入らない。d → e → d は別の輪。
        let fs = vec![func("a", &["b"]), func("b", &["c"]), func("c", &["b"]), func("d", &["e"]), func("e", &["d"])];
        assert_eq!(rec(fs.clone()), vec!["b", "c", "d", "e"]);
        let m = Module { funcs: fs, aggs: vec![], depth: 0, gen: vec![], sigs: vec![], decls: vec![] };
        let c = cycles(&calls(&m));
        assert_eq!(c[0], None);
        assert_eq!(c[1], c[2]);
        assert_eq!(c[3], c[4]);
        assert_ne!(c[1], c[3]);
    }

    #[test]
    fn acyclic() {
        assert!(rec(vec![func("a", &["b", "c"]), func("b", &["c"]), func("c", &[])]).is_empty());
    }

    #[test]
    fn missing_callee_is_dropped() {
        let m = Module { funcs: vec![func("a", &["x.missing", "a"])], aggs: vec![], depth: 0, gen: vec![], sigs: vec![], decls: vec![] };
        assert_eq!(calls(&m), vec![vec![0]]);
        assert!(rec(vec![func("a", &["x.missing"])]).is_empty());
    }
}
