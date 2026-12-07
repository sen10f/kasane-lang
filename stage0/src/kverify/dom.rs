//! 支配の木と、KIR の静的な支配の検査 (設計_信頼の変換.md 3.3。検算器の型と SSA の規則の 1 つ目)。
//! 支配の木は Cooper-Harvey-Kennedy の反復 (後順の番号で交わりを取る) で求め、支配の問いは木の出入りの番号で O(1) に答える。
//! 検査は「使う値の定義がその使いを支配する」こと。`verify_func` は定義の有無しか見ないので、それを補う。

use std::collections::HashMap;

use crate::kir::{operands, Func, Term, VId};

const NONE: usize = usize::MAX;

/// 入口 (ブロック 0) からの支配の木。入口から辿れないブロックは何にも支配されず、何も支配しない。
pub struct Dom {
    idom: Vec<usize>,
    tin: Vec<usize>,
    tout: Vec<usize>,
}

impl Dom {
    pub fn new(n: usize, succ: &dyn Fn(usize) -> Vec<usize>) -> Dom {
        // 入口からの後順 (再帰を使わない)。
        let mut po = vec![NONE; n];
        let mut order = vec![];
        let mut preds: Vec<Vec<usize>> = vec![vec![]; n];
        let mut seen = vec![false; n];
        let mut stack: Vec<(usize, Vec<usize>, usize)> = vec![];
        if n > 0 {
            seen[0] = true;
            stack.push((0, succ(0), 0));
        }
        while let Some((b, ss, k)) = stack.last_mut() {
            if *k < ss.len() {
                let t = ss[*k];
                *k += 1;
                preds[t].push(*b);
                if !seen[t] {
                    seen[t] = true;
                    let st = succ(t);
                    stack.push((t, st, 0));
                }
            } else {
                po[*b] = order.len();
                order.push(*b);
                stack.pop();
            }
        }
        let mut idom = vec![NONE; n];
        if n > 0 {
            idom[0] = 0;
        }
        let mut changed = true;
        while changed {
            changed = false;
            for &b in order.iter().rev().filter(|&&b| b != 0) {
                let mut new = NONE;
                for &p in preds[b].iter().filter(|&&p| idom[p] != NONE) {
                    new = if new == NONE { p } else { intersect(&idom, &po, p, new) };
                }
                if new != idom[b] {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        // 支配の木の出入りの番号 (a が b を支配する ⇔ a の区間が b の区間を含む)。
        let mut kids: Vec<Vec<usize>> = vec![vec![]; n];
        for b in 1..n {
            if idom[b] != NONE {
                kids[idom[b]].push(b);
            }
        }
        let (mut tin, mut tout) = (vec![NONE; n], vec![NONE; n]);
        let mut clock = 0;
        let mut st: Vec<(usize, usize)> = if n > 0 { vec![(0, 0)] } else { vec![] };
        while let Some((b, k)) = st.last_mut() {
            if *k == 0 {
                tin[*b] = clock;
                clock += 1;
            }
            if *k < kids[*b].len() {
                let c = kids[*b][*k];
                *k += 1;
                st.push((c, 0));
            } else {
                tout[*b] = clock;
                clock += 1;
                st.pop();
            }
        }
        Dom { idom, tin, tout }
    }

    /// a が b を支配するか (a == b を含む)。辿れないブロックはどちら側でも偽。
    pub fn dominates(&self, a: usize, b: usize) -> bool {
        self.idom[a] != NONE && self.idom[b] != NONE && self.tin[a] <= self.tin[b] && self.tout[b] <= self.tout[a]
    }

    pub fn reachable(&self, b: usize) -> bool {
        self.idom[b] != NONE
    }
}

fn intersect(idom: &[usize], po: &[usize], mut a: usize, mut b: usize) -> usize {
    while a != b {
        while po[a] < po[b] {
            a = idom[a];
        }
        while po[b] < po[a] {
            b = idom[b];
        }
    }
    a
}

/// 関数の制御の後続 (存在しないブロックへの移動は `verify_func` が落とすので、ここでは除く)。
pub fn succs(f: &Func, b: usize) -> Vec<usize> {
    let ts: Vec<usize> = match &f.blocks[b].term {
        Term::Br((t, _)) => vec![*t],
        Term::BrIf(_, (t, _), (e, _)) => vec![*t, *e],
        Term::Ret(_) | Term::Unreachable => vec![],
    };
    ts.into_iter().filter(|&t| t < f.blocks.len()).collect()
}

/// 辿れるブロックの使いはどれも、定義に支配されること (同じブロックなら前で定義、ブロック引数は頭で定義)。
/// 辿れないブロックの中は見ない (実行されない)。定義の無い値・二重の定義は `verify_func` が落とす。
pub fn check(f: &Func) -> Result<(), String> {
    let dom = Dom::new(f.blocks.len(), &|b| succs(f, b));
    // 値 → (ブロック, ブロックの中の位置)。引数は 0、命令 k は k + 1、終端は命令の数 + 1。
    let mut def: HashMap<VId, (usize, usize)> = HashMap::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (v, _) in &b.params {
            def.insert(*v, (bi, 0));
        }
        for (k, i) in b.insts.iter().enumerate() {
            def.insert(i.dst, (bi, k + 1));
        }
    }
    let ok = |v: VId, b: usize, pos: usize| -> Result<(), String> {
        match def.get(&v) {
            Some(&(db, dp)) if (db == b && dp < pos) || (db != b && dom.dominates(db, b)) => Ok(()),
            Some(&(db, _)) => Err(format!("{}: b{} で使う %{} の定義 (b{}) がその使いを支配しない", f.key, b, v, db)),
            None => Ok(()),
        }
    };
    for (bi, b) in f.blocks.iter().enumerate().filter(|(bi, _)| dom.reachable(*bi)) {
        for (k, i) in b.insts.iter().enumerate() {
            for v in operands(&i.op) {
                ok(v, bi, k + 1)?;
            }
        }
        let end = b.insts.len() + 1;
        let used: Vec<VId> = match &b.term {
            Term::Br((_, a)) => a.clone(),
            Term::BrIf(c, (_, a), (_, e)) => std::iter::once(*c).chain(a.iter().copied()).chain(e.iter().copied()).collect(),
            Term::Ret(v) => vec![*v],
            Term::Unreachable => vec![],
        };
        for v in used {
            ok(v, bi, end)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 菱形 0 → {1, 2} → 3 と、3 → 1 へ戻る辺 (入口の 2 つある閉路 1・2・3)、辿れない 4。
    #[test]
    fn idom_of_diamond_irreducible_and_unreachable() {
        let g: Vec<Vec<usize>> = vec![vec![1, 2], vec![3], vec![3], vec![1], vec![3]];
        let d = Dom::new(5, &|b| g[b].clone());
        assert!(d.dominates(0, 3) && d.dominates(0, 1) && d.dominates(3, 3));
        assert!(!d.dominates(1, 3) && !d.dominates(2, 3) && !d.dominates(3, 1));
        assert!(!d.reachable(4) && !d.dominates(4, 3) && !d.dominates(0, 4));
        // 鎖 0 → 1 → 2 → 0 (入口へ戻る): 0 は全部を、1 は 2 を支配する。
        let g: Vec<Vec<usize>> = vec![vec![1], vec![2], vec![0]];
        let d = Dom::new(3, &|b| g[b].clone());
        assert!(d.dominates(1, 2) && d.dominates(0, 2) && !d.dominates(2, 1));
    }
}
