//! G13 (停止の一部) の前段 (設計_信頼の変換.md 2.13)。判定そのものは検算器の部品 `kverify::term::judge` で、ここは
//! 依存の総称でない pub の関数の印を lock の `[[package.api]] term` に書く (承認の門に掛ける) のと、隠しの計測
//! (`KSN_TERM_STATS`・`KSN_DEPTH_STATS`・`KSN_MEM_STATS`) だけを持つ。

use std::collections::{HashMap, HashSet};

use crate::kverify::term::judge;

/// 隠しの計測 `KSN_TERM_STATS=1`: 利用者の関数ごとに `TERM	<ファイル>	<鍵>	<total|理由,…>` を stderr に出す
/// (tests/term_stats.py が数える。KSN_D5_STATS と同じ形)。下ろせなかった関数は `unlowered`。合否は変えない。
/// あわせて `TERMV	<ファイル>	<鍵>	<前段の判定>	<最終の KIR の判定|absent|error:…>` を出す (段 3 の終わりの条件の照合)。
pub fn stats_hidden(prog: Option<&crate::program::Program>, user: &[usize]) {
    ivl_stats_hidden(prog, user); // cli.rs を触らずに同じ呼び口から出す
    if std::env::var_os("KSN_TERM_STATS").is_none() {
        return;
    }
    let Some(p) = prog else { return };
    let lo = crate::kir_lower::lower_user(p, user);
    let j = judge(&lo.module);
    // 段 3 の照合: 検算器の入力になる最終の KIR (kir_opt の後、文面に出して読み直したもの) にも同じ判定を当てる。
    let fin = crate::kir_opt::optimize(&lo.module).and_then(|m| crate::kir::parse_module(&crate::kir::print_module(&m))).map(|m| judge(&m));
    let show = |w: &Vec<String>| if w.is_empty() { "total".to_string() } else { w.join(",") };
    for f in lo.module.funcs.iter().filter(|f| f.origin == crate::kir::Origin::User) {
        let file = lo.lines.get(&f.key).map_or("?", |l| l.file.as_str());
        let w = show(&j[&f.key]);
        eprintln!("TERM	{}	{}	{}", file, f.key, w);
        let v = match &fin {
            Ok(fj) => fj.get(&f.key).map_or("absent".to_string(), show),
            Err(e) => format!("error:{}", e.replace(['\t', '\n'], " ")),
        };
        eprintln!("TERMV	{}	{}	{}	{}", file, f.key, w, v);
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

/// 隠しの計測 `KSN_IVL_STATS=1` (段 5 の終わりの条件。TAST の判定と KIR の区間の突き合わせ): 最終の KIR (TERMV と同じ) の関数ごとに
/// `IVL<TAB>ファイル<TAB>鍵<TAB>user|stdlib|stdlib-inst|rt<TAB>never|may<TAB>kir_ok=<N>,kir_bad=<N>,tast=<N|->,why=<種類:数,..>` を stderr に出す。
/// kir_ok/kir_bad は検算器 `kverify::arith::unproven` が証拠を読めた/読めなかった義務 (`+` `-` の溢れ・`/` `%` の除数・index.check・契約の pre/post)。
/// tast は前段 (`arith_proof::prove`) が示した `+` `-` と契約の呼び出しの節点数 (利用者の総称でない関数だけ)。合否は変えない。
/// 食い違い = (a) never の関数で kir_bad > 0 (前段が通したのに検算器が示せない。ネイティブでは E9072)、(b) tast > kir_ok の加減・契約 (前段の過大な主張)。
pub fn ivl_stats_hidden(prog: Option<&crate::program::Program>, user: &[usize]) {
    use crate::kir::{Aop, Mode, Op};
    if std::env::var_os("KSN_IVL_STATS").is_none() {
        return;
    }
    let Some(p) = prog else { return };
    let lo = crate::kir_lower::lower_user(p, user);
    let m = match crate::kir_opt::optimize(&lo.module).and_then(|m| crate::kir::parse_module(&crate::kir::print_module(&m))) {
        Ok(m) => m,
        Err(e) => return eprintln!("IVLERR	{}", e.replace(['\t', '\n'], " ")),
    };
    let tast: HashMap<&str, usize> = user
        .iter()
        .map(|&i| &p.defs[i])
        .filter(|d| !crate::project::is_stdlib_file(&d.file))
        .map(|d| (d.name.as_str(), crate::arith_proof::prove(p, d).values().filter(|s| s.wrap.is_none()).count()))
        .collect();
    for f in m.funcs.iter().filter(|f| f.link.is_none() && !f.blocks.is_empty()) {
        let bad = crate::kverify::arith::unproven(&m, f);
        let kind = |s: &str| {
            if s.contains("溢れない") { "addsub" } else if s.contains("index.check") { "index" } else if s.contains("除数") { "div" } else if s.contains("pre が") { "pre" } else { "post" }
        };
        let mut why: std::collections::BTreeMap<&str, usize> = Default::default();
        for b in &bad {
            *why.entry(kind(b)).or_default() += 1;
        }
        // 義務の総数 (検算器が見る形): 加減・除算・index.check・契約のある関数の呼び出し・post の ret。
        let sites = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter(|i| match &i.op {
                Op::Arith { mode: Mode::Trap, op: Aop::Add | Aop::Sub | Aop::Div | Aop::Rem, .. } | Op::IndexCheck { .. } => true,
                Op::Call { callee, .. } => m.contracts.iter().any(|c| c.key == *callee && !c.pre.is_empty()),
                _ => false,
            })
            .count();
        let posts = f.blocks.iter().filter(|b| matches!(b.term, crate::kir::Term::Ret(_))).count() * m.contracts.iter().filter(|c| c.key == f.key && !c.post.is_empty()).count();
        let ok = (sites + posts).saturating_sub(bad.len());
        let o = match f.origin {
            crate::kir::Origin::User => "user",
            crate::kir::Origin::Stdlib if f.key.contains('<') => "stdlib-inst",
            crate::kir::Origin::Stdlib => "stdlib",
            crate::kir::Origin::Rt => "rt",
        };
        let t = if f.origin == crate::kir::Origin::User && f.key == f.fqn { tast.get(f.fqn.as_str()).map_or("-".to_string(), |n| n.to_string()) } else { "-".to_string() };
        let w: Vec<String> = why.iter().map(|(k, n)| format!("{}:{}", k, n)).collect();
        let file = lo.lines.get(&f.key).map_or("?", |l| l.file.as_str());
        eprintln!("IVL	{}	{}	{}	{}	kir_ok={},kir_bad={},tast={},why={}", file, f.key, o, if f.may_panic { "may" } else { "never" }, ok, bad.len(), t, w.join(";"));
    }
}

/// 隠しの計測 `KSN_DEPTH_STATS=1` (G12 の (d)、設計_信頼の変換.md 2.12): 根 (入口・試験・spawn の本体 `ksn.thr.site.*`) ごとに
/// `DEPTH	<ファイル>	<根>	<entry|test|spawn>	<D|unbounded:理由,…>` を stderr に出す (tests/depth_stats.py が数える)。
/// 根は VM の `ksn run`・`ksn test` と同じ下ろし (入口・全試験を根にした遅延の下ろし) で見る。下ろせなかった根は `unbounded:unlowered`。合否は変えない。
///
/// 同じ根で、隠しの計測 `KSN_LOWERED_STATS=1` (G8 の下ろしきり、設計_信頼の変換.md 2.7) は検算器 `kverify::lowered` の結果を出す。
/// 入力は下ろした KIR を文面に印字して読み戻したものだけ (SOUND-9)。根ごとに
/// `LOWERED	<ファイル>	<根>	<entry|test|spawn>	<ok|理由,…>` (`ok` は根から届く全部が下りている。理由は `unlowered:<鍵>`・`missing:<鍵>`)、
/// 食い違い (印を消した/偽った文面) は `LOWERED_MISMATCH	<詳細>`、未下ろしの関数は `LOWERED_FN	<鍵>	<理由>` を出す。合否は変えない。
pub fn depth_stats_hidden(prog: Option<&crate::program::Program>, user: &[usize], entry: Option<&str>) {
    let (depth_on, lowered_on) = (std::env::var_os("KSN_DEPTH_STATS").is_some(), std::env::var_os("KSN_LOWERED_STATS").is_some());
    if !depth_on && !lowered_on {
        return;
    }
    let Some(p) = prog else { return };
    let builtin = crate::cert::builtin;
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
        if lowered_on {
            match crate::kir::parse_module(&crate::kir::print_module(&lo.module)) {
                Err(e) => eprintln!("LOWERED_ERR	{}", e.replace(['\t', '\n'], " ")),
                Ok(m) => {
                    for e in crate::kverify::lowered::mismatches(&m, &builtin) {
                        eprintln!("LOWERED_MISMATCH	{}", e);
                    }
                    for (k, w) in &m.unlowered {
                        eprintln!("LOWERED_FN	{}	{}", k, w);
                    }
                    for ((file, root, kind), r) in roots.iter().zip(crate::kverify::lowered::roots(&m, &keys, &builtin)) {
                        eprintln!("LOWERED	{}	{}	{}	{}", file, root, kind, r.map_or_else(|w| w.join(","), |_| "ok".to_string()));
                    }
                }
            }
        }
        if !depth_on {
            continue;
        }
        for ((file, root, kind), b) in roots.iter().zip(crate::kverify::depth::bounds(&lo.module, &keys, &builtin)) {
            let v = match b {
                _ if lo.module.find(root).is_none() => "unbounded:unlowered".to_string(),
                Ok(d) => d.to_string(),
                Err(w) => format!("unbounded:{}", w.join(",")),
            };
            eprintln!("DEPTH	{}	{}	{}	{}", file, root, kind, v);
        }
        // G12 の (s): KSN_FRAME_SIZES_IN (ビルドのときの KSN_FRAME_SIZES_OUT の出力) があれば、根ごとの S(r) (バイト) も出す。
        // 枠の表に無い関数は 0 (LLVM が枠を持たない・全部畳んだ)。入口は実行系の `ksn.rt.entryc`・`ksn.rt.entry`・`ksn.rt.entry0` (畳まれて無ければ 0) の枠も足す。
        if let Some(path) = std::env::var_os("KSN_FRAME_SIZES_IN") {
            let tab = std::fs::read_to_string(path).unwrap_or_default();
            let mut fr: HashMap<&str, usize> = HashMap::new();
            for l in tab.lines() {
                if let Some((n, b)) = l.split_once('\t') {
                    let e = fr.entry(n).or_default();
                    *e = (*e).max(b.parse().unwrap_or(usize::MAX / 4));
                }
            }
            let frame = |k: &str| ["", ".slow", ".d", ".w"].iter().map(|x| fr.get(format!("k.{}{}", k, x).as_str()).copied().unwrap_or(0)).max().unwrap_or(0);
            let base = ["ksn.rt.entryc", "ksn.rt.entry", "ksn.rt.entry0"].iter().map(|k| fr.get(k).copied().unwrap_or(0) + 8).sum::<usize>();
            for ((file, root, kind), b) in roots.iter().zip(crate::kverify::depth::stack_bytes(&lo.module, &keys, &builtin, &frame)) {
                if let Ok(s) = b {
                    eprintln!("STACK	{}	{}	{}	{}", file, root, kind, s + if *kind == "entry" { base } else { 0 });
                }
            }
        }
    }
}

/// 隠しの計測 `KSN_MEM_STATS=1` (型つきの Ptr を入れるかの材料、設計_信頼の変換.md 2.1 の 1・8 章の 26): 最終の KIR (TERMV と同じく
/// kir_opt の後に文面から読み直したもの) の関数ごとに `MEM	<ファイル>	<鍵>	<user|stdlib|stdlib-inst|rt>	<命令>.<分類>=<数>,…` を
/// stderr に出す (tests/mem_stats.py が数える。分類は `kverify::memstats`)。`stdlib-inst` は鍵に型引数のある std の単相インスタンス。合否は変えない。
pub fn mem_stats_hidden(prog: Option<&crate::program::Program>, user: &[usize]) {
    if std::env::var_os("KSN_MEM_STATS").is_none() {
        return;
    }
    let Some(p) = prog else { return };
    let lo = crate::kir_lower::lower_user(p, user);
    let m = match crate::kir_opt::optimize(&lo.module).and_then(|m| crate::kir::parse_module(&crate::kir::print_module(&m))) {
        Ok(m) => m,
        Err(e) => return eprintln!("MEMERR	{}", e.replace(['\t', '\n'], " ")),
    };
    for f in &m.funcs {
        let c = crate::kverify::memstats::count(f, &m.aggs);
        if c.is_empty() {
            continue;
        }
        let o = match f.origin {
            crate::kir::Origin::User => "user",
            crate::kir::Origin::Stdlib if f.key.contains('<') => "stdlib-inst",
            crate::kir::Origin::Stdlib => "stdlib",
            crate::kir::Origin::Rt => "rt",
        };
        let file = lo.lines.get(&f.key).map_or("?", |l| l.file.as_str());
        let cs: Vec<String> = c.iter().map(|((k, w), n)| format!("{}.{}={}", k, w, n)).collect();
        eprintln!("MEM	{}	{}	{}	{}", file, f.key, o, cs.join(","));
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
