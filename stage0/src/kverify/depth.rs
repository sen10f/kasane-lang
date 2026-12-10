//! G12 の (d): 根ごとの呼び出しの深さの上界 D(r) (設計_信頼の変換.md 2.12)。
//! 深さは実行時の `ksn.depth` (VM の枠の数) と同じく、根を含む鎖の上のモジュールの関数を 1 つ 1 段と数える。
//! 鎖が D 個の関数なら、上限 (入口の `depth M`) が D 以上で 102 にならない (stage0/tests/depth_limit.rs の境界と同じ数え方)。
//! ネイティブは基本メソッドや純粋域の深さを数えないことがあるが、数えない分は少ない側なので、全部を数えた D が両方の上界になる。

use std::collections::HashMap;

use crate::kir::{Module, Op};

use super::callgraph;

/// 根 `roots` ごとの D(r) (`Ok`) か、上界の無い理由 (`Err`。整列済み・重複なし)。
/// 理由は `recursion:<鍵>` (輪に入る関数)・`indirect:<鍵>` (CallIndirect・FnPtr・FnAddr を持つ関数)・`extern:<鍵>` (C の関数)・
/// `missing:<呼び先>` (モジュールに無い呼び先。根そのものが無いときも)。fail-closed で、分からない形はどれかに入れる。
/// `builtin` は、モジュールに無くても実行系が枠を積まずに処理する呼び先 (VM の `Rt`・ポインタの検査) を見分ける。
pub fn bounds(m: &Module, roots: &[&str], builtin: &dyn Fn(&str) -> bool) -> Vec<Result<usize, Vec<String>>> {
    weighted(m, roots, builtin, &|_| 1)
}

/// G12 の (s): 鎖の重みを関数ごとの枠のバイト数 (`frame` は鍵 → 枠。戻り番地の分は足す) にした S(r)。上界の有無の判定は `bounds` と同じ。
pub fn stack_bytes(m: &Module, roots: &[&str], builtin: &dyn Fn(&str) -> bool, frame: &dyn Fn(&str) -> usize) -> Vec<Result<usize, Vec<String>>> {
    weighted(m, roots, builtin, &|k| frame(k) + 8)
}

fn weighted(m: &Module, roots: &[&str], builtin: &dyn Fn(&str) -> bool, weight: &dyn Fn(&str) -> usize) -> Vec<Result<usize, Vec<String>>> {
    let idx: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let adj = callgraph::calls(m);
    let cyc = callgraph::cycles(&adj);
    // 関数ごとの直接の理由。
    let own: Vec<Vec<String>> = m
        .funcs
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let mut w = vec![];
            if cyc[i].is_some() {
                w.push(format!("recursion:{}", f.key));
            }
            if f.link.is_some() {
                w.push(format!("extern:{}", f.key));
            }
            for op in f.blocks.iter().flat_map(|b| &b.insts).map(|i| &i.op) {
                match op {
                    Op::CallIndirect { .. } | Op::FnPtr { .. } | Op::FnAddr { .. } => w.push(format!("indirect:{}", f.key)),
                    Op::Call { callee, .. } if !idx.contains_key(callee.as_str()) && !builtin(callee) => w.push(format!("missing:{}", callee)),
                    _ => {}
                }
            }
            w
        })
        .collect();
    let mut height: Vec<Option<usize>> = vec![None; m.funcs.len()];
    roots
        .iter()
        .map(|r| {
            let Some(&r) = idx.get(r) else { return Err(vec![format!("missing:{}", r)]) };
            // 届く関数の理由を集める。
            let mut seen = vec![false; m.funcs.len()];
            let (mut todo, mut why) = (vec![r], vec![]);
            while let Some(v) = todo.pop() {
                if std::mem::replace(&mut seen[v], true) {
                    continue;
                }
                why.extend(own[v].iter().cloned());
                todo.extend(&adj[v]);
            }
            if !why.is_empty() {
                why.sort();
                why.dedup();
                return Err(why);
            }
            // 届く部分は輪が無いので、後順で最長の鎖 (関数の数) を求める。深い鎖でも溢れないよう作業の列で回す。
            let mut work = vec![(r, 0usize)];
            while let Some(&(v, e)) = work.last() {
                if height[v].is_some() {
                    work.pop();
                } else if e < adj[v].len() {
                    work.last_mut().unwrap().1 += 1;
                    if height[adj[v][e]].is_none() {
                        work.push((adj[v][e], 0));
                    }
                } else {
                    height[v] = Some(weight(&m.funcs[v].key) + adj[v].iter().map(|&c| height[c].unwrap_or(0)).max().unwrap_or(0));
                    work.pop();
                }
            }
            Ok(height[r].unwrap())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kir::{Block, Func, Inst, Origin, Term, Ty};

    fn func(key: &str, ops: Vec<Op>) -> Func {
        let insts = ops.into_iter().enumerate().map(|(i, op)| Inst { dst: i as u32 + 1, ty: Ty::U64, op }).collect();
        Func { fqn: key.into(), key: key.into(), uses: vec![], may_panic: false, stack: None, ret: Ty::U64, link: None, origin: Origin::User, full_power: false, blocks: vec![Block { params: vec![(0, Ty::U64)], insts, term: Term::Ret(0) }] }
    }

    fn call(c: &str) -> Op {
        Op::Call { callee: c.into(), args: vec![0] }
    }

    fn module(funcs: Vec<Func>) -> Module {
        Module { funcs, ..Default::default() }
    }

    #[test]
    fn longest_chain_counts_functions() {
        // main → a → b → c と main → c: 最長は 4 個。b から見れば 2 個。builtin の呼び先は数えない。
        let m = module(vec![func("main", vec![call("a"), call("c")]), func("a", vec![call("b")]), func("b", vec![call("c"), call("rt.x")]), func("c", vec![])]);
        let r = bounds(&m, &["main", "b"], &|c| c == "rt.x");
        assert_eq!(r, vec![Ok(4), Ok(2)]);
    }

    #[test]
    fn stack_bytes_sums_frames_plus_return_addresses_on_the_longest_chain() {
        // main(16) → a(32) → c(8) と main → b(100): 最長は main + b = (16+8) + (100+8)。上界の無い根は理由のまま。
        let m = module(vec![func("main", vec![call("a"), call("b")]), func("a", vec![call("c")]), func("b", vec![]), func("c", vec![]), func("r", vec![call("r")])]);
        let frame = |k: &str| match k { "main" => 16, "a" => 32, "b" => 100, "c" => 8, _ => 0 };
        let r = stack_bytes(&m, &["main", "r"], &|_| false, &frame);
        assert_eq!(r[0], Ok(132));
        assert_eq!(r[1], Err(vec!["recursion:r".to_string()]));
    }

    #[test]
    fn reasons_are_collected_from_reachable_functions() {
        let mut ext = func("e", vec![]);
        ext.link = Some("e".into());
        let m = module(vec![
            func("main", vec![call("r"), call("i")]),
            func("r", vec![call("r")]),
            func("i", vec![Op::FnAddr { callee: "c".into() }, call("e"), call("gone")]),
            func("c", vec![]),
            ext,
            func("ok", vec![call("c")]),
        ]);
        let r = bounds(&m, &["main", "ok", "nowhere"], &|_| false);
        assert_eq!(r[0], Err(vec!["extern:e".into(), "indirect:i".into(), "missing:gone".into(), "recursion:r".into()]));
        assert_eq!(r[1], Ok(2));
        assert_eq!(r[2], Err(vec!["missing:nowhere".into()]));
    }
}
