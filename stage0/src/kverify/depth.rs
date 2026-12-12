//! G12 の (d): 根ごとの呼び出しの深さの上界 D(r) (設計_信頼の変換.md 2.12)。
//! 深さは実行時の `ksn.depth` (VM の枠の数) と同じく、根を含む鎖の上のモジュールの関数を 1 つ 1 段と数える。
//! 鎖が D 個の関数なら、上限 (入口の `depth M`) が D 以上で 102 にならない (stage0/tests/depth_limit.rs の境界と同じ数え方)。
//! ネイティブは基本メソッドや純粋域の深さを数えないことがあるが、数えない分は少ない側なので、全部を数えた D が両方の上界になる。

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::kir::{AggDef, Func, Module, Op, Ty};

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

// ---- 深さの検査の省略に使う事実の表 (旧 regions.rs) ----
// 深さの検査の省略に使う事実の表 (設計_信頼の変換.md 3.3・設計_改修計画.md 段 5 の F7)。
// kir_llvm は純粋域 (`pure_region`) と深さを引数で渡す輪 (`depth_sccs`) を自分では求めず、ここで KIR だけから求めた `Facts` を受け取る。
// `Facts` が無い (`None`) とき、kir_llvm は深さの検査を一切省かない (fail-closed)。信頼のビルドは `facts(.., false)` で純粋域を空にする (SOUND-9)。
// 型の幅 (`vbits`) と基本メソッドの見分けも、枠の見積もりの根拠なのでここに置く。

/// 深さの検査の省略の事実: 純粋域 (鍵 → (鎖の高さ, 枠の和)) と、輪に入る関数 (鍵 → 輪の番号)。
#[derive(Default, Clone, Debug)]
pub struct Facts {
    pub pure_h: HashMap<String, (u64, u64)>,
    pub dscc: HashMap<String, usize>,
    /// 深さの記録を省いてよい基本メソッドのインスタンス (`bare_base_insts`)。
    pub bare: HashSet<String>,
}

/// `elide` が偽なら純粋域は空 (深さの検査を省かない)。輪の表は純粋域を除いた候補で数える。
pub fn facts(m: &Module, entry: &str, elide: bool) -> Facts {
    let bare = bare_base_insts(m);
    let pure_h = if elide { pure_region(m, entry, &bare) } else { HashMap::new() };
    let dscc = depth_sccs(m, &pure_h);
    Facts { pure_h, dscc, bare }
}

pub fn agg_bits(aggs: &[AggDef], i: u32) -> u32 {
    aggs[i as usize].size.max(1) * 8
}

/// 値 `t` を整数として表すときの幅 (ペイロードの枠に入る大きさ)。単位型は 0 (枠に置かない)、`bool` は 1、
/// 集成体は `agg_bits`、`Option` / `Result` は タグを含む幅 (`1 + 枠`)。
pub fn vbits(aggs: &[AggDef], t: Ty) -> u32 {
    match t {
        Ty::Unit => 0,
        Ty::Bool => 1,
        Ty::F32 => 32,
        Ty::F64 => 64,
        Ty::Ptr(_) | Ty::FnPtr(_) | Ty::Ref(..) => crate::ptrwidth::bits(),
        Ty::Agg(i) => agg_bits(aggs, i),
        Ty::Opt(_) | Ty::Res(..) => 1 + slot_bits(aggs, t),
        t => t.bits(),
    }
}

/// `Option` / `Result` の枠 (ペイロードの語の幅)。64 ビット以上で、ペイロードのどれも入る幅。
/// 枠の上にタグを 1 ビット置く (`Option` は Some = 1、`Result` は Err = 1)。
pub fn slot_bits(aggs: &[AggDef], t: Ty) -> u32 {
    let pays: Vec<Ty> = match t {
        Ty::Opt(p) => vec![p.ty()],
        Ty::Res(a, e) => vec![a.ty(), e.ty()],
        _ => vec![],
    };
    pays.into_iter().map(|p| vbits(aggs, p)).max().unwrap_or(0).max(64)
}

/// wasm32 の export 名: FQN の最後の成分が `ksn_` で始まる関数 (`ksn_rt_` と `ksn_main` は予約) は、その名前で JS から呼べる。
/// 対象は wasm32 だけ (ほかの三つ組では `None` で、出力を変えない)。
pub fn wasm_export_name(key: &str) -> Option<&str> {
    if crate::ptrwidth::bits() != 32 {
        return None;
    }
    let last = key.rsplit('.').next()?;
    (last.starts_with("ksn_") && !last.starts_with("ksn_rt_") && last != "ksn_main").then_some(last)
}

/// Kasane で書いた基本メソッドの単相インスタンス (`alloc/vec.ksn` / `alloc/string.ksn`) か。再帰せず、呼び先も有界。
pub fn kasane_base_inst(key: &str) -> bool {
    key.starts_with("alloc.string.String.") || key.starts_with("alloc.vec.Vec.")
}

/// 深さの記録を省いてよい基本メソッドのインスタンス: 基本メソッドどうしの直接の呼び出しで輪に入らない (輪に届かない) もの。
/// 名前だけで「再帰しない」と読まず、呼び出しの図で確かめる。残る輪は必ず検査のある関数を通るので、深さの上限を抜けられない。
pub fn bare_base_insts(m: &Module) -> HashSet<String> {
    let base: HashSet<&str> = m.funcs.iter().filter(|f| kasane_base_inst(&f.key)).map(|f| f.key.as_str()).collect();
    let edges: Vec<(&str, Vec<&str>)> = m.funcs.iter().filter(|f| base.contains(f.key.as_str())).map(|f| {
        let cs = f.blocks.iter().flat_map(|b| b.insts.iter()).filter_map(|i| match &i.op {
            Op::Call { callee, .. } if base.contains(callee.as_str()) => Some(callee.as_str()),
            _ => None,
        }).collect();
        (f.key.as_str(), cs)
    }).collect();
    let mut ok: HashSet<String> = HashSet::new();
    loop {
        let before = ok.len();
        for (k, cs) in &edges {
            if !ok.contains(*k) && cs.iter().all(|c| ok.contains(*c)) {
                ok.insert(k.to_string());
            }
        }
        if ok.len() == before {
            return ok;
        }
    }
}

/// 呼び出しの輪に入らず、輪に入る関数・FFI・関数のアドレスも使わない関数 (純粋域) → 自分を含む鎖の高さ。
/// 入口・wasm の公開関数・`ksn.` の補助・`extern`・`fnptr` の対象は含めない。
pub fn pure_region(m: &Module, entry: &str, bare: &HashSet<String>) -> HashMap<String, (u64, u64)> {
    // 1 つの関数の枠の上限 (バイト): 値 (SSA・ブロック引数・引数) の大きさの総和 + 静的な確保 + 余裕。
    // 値がすべてスタックに溢れても、確保がすべて別々でも、これを超えない (レジスタに載れば実際はもっと小さい)。
    fn frame_of(m: &Module, f: &Func) -> u64 {
        let by = |t: Ty| (vbits(&m.aggs, t).max(64) as u64).div_ceil(8);
        let mut n = 1024u64;
        for (_, t) in f.params() {
            n += by(*t);
        }
        for b in &f.blocks {
            for (_, t) in &b.params {
                n += by(*t);
            }
            for i in &b.insts {
                n += by(i.ty);
                match (&i.op, i.ty) {
                    (Op::Alloca, Ty::Ref(_, p)) => n += by(p.ty()),
                    (Op::FrameBytes { size }, _) => n += *size as u64,
                    _ => {}
                }
            }
        }
        n
    }
    let idx: HashMap<&str, usize> = m.funcs.iter().enumerate().map(|(i, f)| (f.key.as_str(), i)).collect();
    let mut taken: BTreeSet<&str> = BTreeSet::new();
    for f in &m.funcs {
        for b in &f.blocks {
            for i in &b.insts {
                if let Op::FnPtr { callee } | Op::FnAddr { callee } = &i.op {
                    taken.insert(callee.as_str());
                }
            }
        }
    }
    // 状態: 0 = 未訪問、1 = 訪問中、2 = 済み。高さ None = 純粋でない。
    fn go(m: &Module, idx: &HashMap<&str, usize>, taken: &BTreeSet<&str>, bare: &HashSet<String>, entry: &str, k: usize, st: &mut Vec<u8>, h: &mut Vec<Option<(u64, u64)>>) -> Option<(u64, u64)> {
        if st[k] == 2 {
            return h[k];
        }
        if st[k] == 1 {
            return None;
        }
        st[k] = 1;
        let f = &m.funcs[k];
        let mut ok = f.key != entry && f.link.is_none() && !f.key.starts_with("ksn.") && wasm_export_name(&f.key).is_none() && !taken.contains(f.key.as_str()) && !kasane_base_inst(&f.key);
        let mut hh = 0u64;
        let mut ff = 0u64;
        if ok {
            'o: for b in &f.blocks {
                for i in &b.insts {
                    match &i.op {
                        Op::FnPtr { .. } | Op::FnAddr { .. } | Op::CallIndirect { .. } => {
                            ok = false;
                            break 'o;
                        }
                        Op::Call { callee, .. } => {
                            let Some(&c) = idx.get(callee.as_str()) else {
                                ok = false;
                                break 'o;
                            };
                            let cf = &m.funcs[c];
                            if cf.link.is_some() {
                                continue;
                            }
                            if bare.contains(&cf.key) {
                                ff = ff.max(frame_of(m, cf));
                                continue;
                            }
                            match go(m, idx, taken, bare, entry, c, st, h) {
                                Some((x, y)) => {
                                    hh = hh.max(x);
                                    ff = ff.max(y);
                                }
                                None => {
                                    ok = false;
                                    break 'o;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        st[k] = 2;
        h[k] = if ok { Some((hh + 1, ff + frame_of(m, f))) } else { None };
        h[k]
    }
    let n = m.funcs.len();
    let mut st = vec![0u8; n];
    let mut h: Vec<Option<(u64, u64)>> = vec![None; n];
    for k in 0..n {
        go(m, &idx, &taken, bare, entry, k, &mut st, &mut h);
    }
    m.funcs.iter().enumerate().filter_map(|(k, f)| h[k].map(|x| (f.key.clone(), x))).collect()
}

/// 呼び出しの輪 (自己再帰・相互再帰) に入る、深さを引数で渡せる関数 → 輪の番号 (Tarjan。輪は候補どうしの辺だけで数える)。
pub fn depth_sccs(m: &Module, pure_h: &HashMap<String, (u64, u64)>) -> HashMap<String, usize> {
    let cand: Vec<bool> = m.funcs.iter().map(|f| f.link.is_none() && !f.key.starts_with("ksn.") && wasm_export_name(&f.key).is_none() && !kasane_base_inst(&f.key) && !pure_h.contains_key(&f.key)).collect();
    let mut adj = callgraph::calls(m);
    for (k, cs) in adj.iter_mut().enumerate() {
        if cand[k] {
            cs.retain(|&c| cand[c]);
        } else {
            cs.clear();
        }
    }
    callgraph::cycles(&adj).into_iter().zip(&m.funcs).filter_map(|(c, f)| c.map(|c| (f.key.clone(), c))).collect()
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

#[cfg(test)]
mod regions_tests {
    use super::*;
    use crate::kir::{Block, Inst, Origin, Term};

    fn func(key: &str, callees: &[&str]) -> Func {
        let insts = callees.iter().enumerate().map(|(i, c)| Inst { dst: i as u32 + 1, ty: Ty::U64, op: Op::Call { callee: (*c).into(), args: vec![0] } }).collect();
        Func { fqn: key.into(), key: key.into(), uses: vec![], may_panic: false, stack: None, ret: Ty::U64, link: None, origin: Origin::User, full_power: false, blocks: vec![Block { params: vec![(0, Ty::U64)], insts, term: Term::Ret(0) }] }
    }

    #[test]
    fn pure_chain_and_cycle() {
        // main → a → b (純粋域: a・b)。c は自己再帰 (輪)。入口は含めない。
        let m = Module { funcs: vec![func("main", &["a", "c"]), func("a", &["b"]), func("b", &[]), func("c", &["c"])], ..Default::default() };
        let f = facts(&m, "main", true);
        assert_eq!(f.pure_h.get("b").map(|x| x.0), Some(1));
        assert_eq!(f.pure_h.get("a").map(|x| x.0), Some(2));
        assert!(!f.pure_h.contains_key("main") && !f.pure_h.contains_key("c"));
        assert!(f.dscc.contains_key("c") && !f.dscc.contains_key("a"));
    }

    #[test]
    fn no_elision_when_not_requested() {
        let m = Module { funcs: vec![func("main", &["a"]), func("a", &[])], ..Default::default() };
        assert!(facts(&m, "main", false).pure_h.is_empty());
    }
}
