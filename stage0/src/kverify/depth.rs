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

/// 主スレッドのスタックの大きさの下限 (`kir_llvm::NATIVE_STACK_BYTES`。`depth M` が大きいと増えるだけ)。試験が kir_llvm の定数と照らす。
pub const ENTRY_STACK_MIN: u64 = 1 << 30;
/// スタックの残りの検査の余白 (`kir_llvm::STACK_MARGIN`。C のランタイム・libc が使う分の申告)。
pub const STACK_MARGIN: u64 = 1 << 20;

/// 枠の表 (`(関数の名前, バイト)`。LLVM の診断から集めた分) の表す関数ごとの枠。名前は `k.<鍵>` と複製 `.slow`・`.d`・`.w`。
/// `k.` か `ksn.rt.entry` の行が 1 つも無い表は、写し方の食い違い (全部 0 に落ちる) と見分けがつかないので表なしとする (fail-closed。
/// 入口の補助は入口の枠を持つので、関数がすべて畳まれても表に残る)。
pub fn frame_table(tab: &[(String, u64)]) -> Option<HashMap<&str, u64>> {
    let mut fr: HashMap<&str, u64> = HashMap::new();
    for (n, b) in tab {
        let e = fr.entry(n.as_str()).or_default();
        *e = (*e).max(*b);
    }
    fr.keys().any(|n| n.starts_with("k.") || n.starts_with("ksn.rt.entry")).then_some(fr)
}

/// G12 の (s): 入口 (`roots[0]`) のスタックの上界 S(r) と、(d)・(s) の両方が示せたか。`Ok(S)` は上界が示せて、
/// D(r) + 2 ≤ 深さの上限、S(r) + 余白 ≤ 主スレッドのスタックの下限、のとき。示せないときは理由 (fail-closed。表なし・上界なし・大きすぎ)。
/// 表に無い関数は枠 0 (LLVM は枠が 0 の関数に診断を出さない)。入口は実行系の `ksn.rt.entryc`・`ksn.rt.entry`・`ksn.rt.entry0` の枠 (+8 ずつ) も足す。
/// spawn の根は深さの上限が実行時の値 (`spawn_deep`) で (d) を示せないので、ここでは扱わず呼び側が「示せない」とする。
pub fn entry_fits(m: &Module, entry: &str, builtin: &dyn Fn(&str) -> bool, tab: Option<&[(String, u64)]>) -> Result<usize, Vec<String>> {
    let Some(fr) = tab.and_then(frame_table) else { return Err(vec!["frames:none".into()]) };
    let d = bounds(m, &[entry], builtin).remove(0)?;
    let limit = if m.depth == 0 { 100_000 } else { m.depth as usize };
    if d + 2 > limit {
        return Err(vec![format!("depth:{}+2>{}", d, limit)]);
    }
    let frame = |k: &str| ["", ".slow", ".d", ".w"].iter().map(|x| fr.get(format!("k.{}{}", k, x).as_str()).copied().unwrap_or(0)).max().unwrap_or(0) as usize;
    let base: usize = ["ksn.rt.entryc", "ksn.rt.entry", "ksn.rt.entry0"].iter().map(|k| fr.get(k).copied().unwrap_or(0) as usize + 8).sum();
    let s = stack_bytes(m, &[entry], builtin, &frame).remove(0)? + base;
    if s as u64 + STACK_MARGIN > ENTRY_STACK_MIN {
        return Err(vec![format!("stack:{}+margin>{}", s, ENTRY_STACK_MIN)]);
    }
    Ok(s)
}

/// 関数ごとに、「深さ・バイト数の上界が示せた根だけから届く」(`Some(true)`) か。どの根からも届かない関数と、示せない根 (`fits[i] = false`) から
/// 1 つでも届く関数は `false`。届く先は直接の呼び先に加えて関数値の参照 (`FnPtr`・`FnAddr`) も辿る (過大側。fail-closed)。G4 の 102 の除外を外せる関数の集合。
pub fn overflow_free(m: &Module, roots: &[&str], fits: &[bool]) -> Vec<bool> {
    let idx: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let (mut hit, mut bad) = (vec![false; m.funcs.len()], vec![false; m.funcs.len()]);
    for (r, &ok) in roots.iter().zip(fits) {
        let mut todo: Vec<usize> = idx.get(r).copied().into_iter().collect();
        let mut seen = vec![false; m.funcs.len()];
        while let Some(v) = todo.pop() {
            if std::mem::replace(&mut seen[v], true) {
                continue;
            }
            hit[v] = true;
            bad[v] |= !ok;
            for op in m.funcs[v].blocks.iter().flat_map(|b| &b.insts).map(|i| &i.op) {
                if let Op::Call { callee, .. } | Op::FnPtr { callee } | Op::FnAddr { callee } = op {
                    todo.extend(idx.get(callee.as_str()).copied());
                }
            }
        }
    }
    hit.iter().zip(&bad).map(|(h, b)| *h && !*b).collect()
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

    fn tab(v: &[(&str, u64)]) -> Vec<(String, u64)> {
        v.iter().map(|(n, b)| (n.to_string(), *b)).collect()
    }

    #[test]
    fn entry_fits_sums_frames_and_is_fail_closed() {
        let m = module(vec![func("main", vec![call("a")]), func("a", vec![]), func("r", vec![call("r")]), func("i", vec![Op::FnAddr { callee: "a".into() }])]);
        let t = tab(&[("k.main", 16), ("k.a.slow", 100), ("ksn.rt.entry", 32)]);
        // main(16+8) + a(100+8) + 入口の補助 (0+8, 32+8, 0+8)。
        assert_eq!(entry_fits(&m, "main", &|_| false, Some(&t)), Ok(24 + 108 + 8 + 40 + 8));
        // 枠の表なし・入口・Kasane の関数の行の無い表は示せない。上界の無い根 (再帰・間接) は理由のまま。
        assert_eq!(entry_fits(&m, "main", &|_| false, None), Err(vec!["frames:none".into()]));
        assert_eq!(entry_fits(&m, "main", &|_| false, Some(&tab(&[("ksn_rt_confine", 32)]))), Err(vec!["frames:none".into()]));
        assert_eq!(entry_fits(&m, "r", &|_| false, Some(&t)), Err(vec!["recursion:r".into()]));
        assert_eq!(entry_fits(&m, "i", &|_| false, Some(&t)), Err(vec!["indirect:i".into()]));
        // バイト数が下限 - 余白を超える・深さの上限を超えるときも示せない。
        let big = tab(&[("k.main", ENTRY_STACK_MIN)]);
        assert!(entry_fits(&m, "main", &|_| false, Some(&big)).unwrap_err()[0].starts_with("stack:"));
        let mut deep = module(vec![func("main", vec![call("a")]), func("a", vec![])]);
        deep.depth = 3;
        assert!(entry_fits(&deep, "main", &|_| false, Some(&t)).unwrap_err()[0].starts_with("depth:"));
        deep.depth = 4;
        assert!(entry_fits(&deep, "main", &|_| false, Some(&t)).is_ok());
    }

    #[test]
    fn overflow_free_needs_every_reaching_root_to_fit() {
        // main → a → c、spawn の根 s → c と s → i。FnAddr の先 d は FnPtr/FnAddr を辿るので s から届く。どの根からも届かない z は外れない。
        let m = module(vec![
            func("main", vec![call("a")]),
            func("a", vec![call("c")]),
            func("c", vec![]),
            func("s", vec![call("c"), Op::FnAddr { callee: "d".into() }]),
            func("d", vec![]),
            func("z", vec![]),
        ]);
        let keys: Vec<&str> = m.funcs.iter().map(|f| f.key.as_str()).collect();
        let r = overflow_free(&m, &["main", "s"], &[true, false]);
        assert_eq!(keys.iter().zip(&r).filter(|(_, x)| **x).map(|(k, _)| *k).collect::<Vec<_>>(), ["main", "a"]);
        let r = overflow_free(&m, &["main", "s"], &[true, true]);
        assert_eq!(r, [true, true, true, true, true, false]);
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
