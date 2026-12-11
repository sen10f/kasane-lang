//! `kasane.lock` 版 2: 依存の公開の署名と効果の記録・比較 (設計_ksnhとロック.md 3 章)。
//! 記録は公開の定義の正規のヘッダの全文 (`pub` の定義・`impl` 行・トレイトの `impls` の関数) と、`pub` に関係なく全ての extern (鍵 `extern:<FQN>`、link 名つきのヘッダ)。
//! 比べて違えば止める: 効果が広がった・extern が増えた・link 名が変わった E9060、署名が変わった・消えた E9061、
//! 狭まった・増えた・extern が消えた E9062。

use std::collections::BTreeMap;

use crate::project::{unsafe_modules, Package};

/// 公開の定義 1 つ = (FQN または `impl:<行>`, 正規のヘッダの全文)。FQN のバイト順。
pub type Api = Vec<(String, String)>;

/// L7 (G13): 総称でない pub の関数の停止の印 (FQN → `"total"` か `"may_diverge"`)。lock の `[[package.api]] term`。
pub type Terms = BTreeMap<String, String>;

/// lock の `[[package]]` の `[[package.api]]` の `term` を読む (書かれていなければ空)。
pub fn read_terms(e: &toml::Value) -> Terms {
    e.get("api")
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|i| Some((i.get("fqn")?.as_str()?.to_string(), i.get("term")?.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

/// L7: 停止の印の記録 (`old`) と今 (`now`) を比べる。total → may_diverge は広がり (E9060、トークンが要る)、
/// may_diverge → total は狭まり (E9062)。記録に印が 1 つも無い (L7 より前の版 4) なら E9048 で `ksn lock --upgrade` に回す。
/// 記録の `api` にある関数の印が欠けた・値が total・may_diverge でない記録も E9048 (黙って比べるのを飛ばさない)。
/// 記録の `api` に無い関数 (新しく足された公開の関数) は E9062 の「増えた」で見るので、ここでは数えない。
pub fn compare_terms(pkg: &str, old: &Terms, old_api: &Api, now: &Terms) -> Vec<(String, String)> {
    let (hint, gate) = accept_hints(pkg);
    let how = "run `ksn lock --upgrade`, which records them when the dependency is unchanged; otherwise a person reviews `ksn lock --diff` and accepts it with the token";
    if old.is_empty() {
        return if now.is_empty() {
            vec![]
        } else {
            vec![("E9048".into(), format!("{}: kasane.lock records no term (total or may_diverge, G13) for its public functions; {}", pkg, how))]
        };
    }
    let mut out = vec![];
    for (f, t) in now {
        match (old.get(f).map(String::as_str), t.as_str()) {
            (Some("total"), "may_diverge") => out.push(("E9060".to_string(), format!("{}: {} may now diverge (it was total; G13){}", pkg, f, gate))),
            (Some("may_diverge"), "total") => out.push(("E9062".to_string(), format!("{}: {} is now total (it was may_diverge; G13){}", pkg, f, hint))),
            (Some("total" | "may_diverge"), _) => {}
            (None, _) if !old_api.iter().any(|(k, _)| k == f) => {}
            _ => out.push(("E9048".to_string(), format!("{}: kasane.lock records no valid term (total or may_diverge, G13) for {}; {}", pkg, f, how))),
        }
    }
    out
}

fn is_pub_header(h: &str) -> bool {
    h.split_whitespace().last() == Some("pub")
}

/// 依存パッケージの現在の公開の署名。本体は含まない (ヘッダだけ)。
pub fn api_of(dp: &Package) -> Api {
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    for s in &dp.sources {
        for d in &s.defs {
            let (key, sig) = match d.kw.as_str() {
                "impl" => (format!("impl:{}", d.header.trim()), d.header.trim().to_string()),
                // C の関数の入口は `pub` に関係なく記録する (非公開でも同じパッケージの公開の関数から呼べる)。link 名はヘッダに含まれる。
                "extern" => (format!("extern:{}", d.name), d.header.trim().to_string()),
                "fn" | "type" | "enum" | "trait" | "const" | "static" => {
                    // トレイトの実装のメソッドは `impl` 行の約束と同じ重さなので、`pub` でなくても記録する。
                    if !(is_pub_header(&d.header) || d.has_impls) {
                        continue;
                    }
                    let multi = matches!(d.kw.as_str(), "type" | "enum" | "trait");
                    let text = if multi && d.end_line >= d.line && d.line >= 1 && d.end_line <= s.lines.len() {
                        s.lines[d.line - 1..d.end_line].iter().map(|l| l.trim_end_matches('\r')).collect::<Vec<_>>().join("\n")
                    } else {
                        d.header.trim().to_string()
                    };
                    // 前後条件は署名の一部: ヘッダの継続行 (正規形) まで含める (設計_証明の導入 2.4)。
                    let text = d.pre.iter().map(|t| ("pre", t)).chain(d.post.iter().map(|t| ("post", t))).fold(text, |a, (k, t)| format!("{a}\n  {k} {}", t.text()));
                    (d.name.clone(), text)
                }
                _ => continue,
            };
            m.insert(key, sig);
        }
    }
    let mut v: Api = m.into_iter().collect();
    v.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    v
}

/// 依存の `[unsafe] modules` (増えたら止める)。
pub fn unsafe_of(dp: &Package) -> Vec<String> {
    let mut v = unsafe_modules(&dp.manifest);
    v.sort();
    v.dedup();
    v
}

/// 依存の `[native]` の C のライブラリ (足されたら止める)。`static` のパスと `dynamic` の名前を合わせて 1 つの記録にする。
pub fn native_of(dp: &Package) -> Vec<String> {
    let n = crate::project::native_libs(&dp.manifest);
    let mut v: Vec<String> = n.archives.into_iter().chain(n.dynamic).collect();
    v.sort();
    v.dedup();
    v
}

/// ヘッダの `uses [..]` と `panics X` を取り出し、残りを返す: (効果を除いたヘッダ, uses, panics)。
fn split_effects(sig: &str) -> Option<(String, Vec<String>, String)> {
    let first = sig.lines().next().unwrap_or("");
    let u = first.find(" uses [")?;
    let after = &first[u + " uses [".len()..];
    let close = after.find(']')?;
    let uses: Vec<String> = after[..close].split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    let rest = after[close + 1..].trim_start();
    let rest = rest.strip_prefix("panics ")?;
    let (pn, tail) = match rest.find(' ') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let stripped = format!("{}{}", &first[..u], tail);
    Some((stripped, uses, pn.to_string()))
}

/// extern のヘッダの `link "<名>"` (無ければ `None` = リンク時に解決)。
fn link_of(h: &str) -> Option<&str> {
    let i = h.find(" link \"")? + " link \"".len();
    h[i..].find('"').map(|j| &h[i..i + j])
}

/// ヘッダの `uses [..]` の効果の名前 (無ければ空)。枠 (policy.rs) の効果の上限と照らす。
pub fn uses_of(h: &str) -> Vec<String> {
    split_effects(h).map(|(_, u, _)| u).unwrap_or_default()
}

/// `e` が `by` のどれかと同じか、その下の効果 (`io.fs` は `io` の下)。包含は効果の表 (effects.rs) が決める。
pub fn covered(e: &str, by: &[String]) -> bool {
    crate::effects::covers(by, e)
}

/// L4 (細分化 6.3): 署名の中のすべての効果の並び (`uses [..]`・`impls T<[..]>`・`impl T<[..]> for`・境界と総称の実引数の
/// `<[..]>`・関数値の型の `uses [..]`) と `panics X` を切り出す: (並びを `#` にした残りの字面, 並び, panics)。
/// `<[..]>` は中身がすべて効果の名前か、ヘッダが `X: uses` で宣言した効果変数のときだけ効果の並びとみなす (`Box<[u8]>` を取らない)。
fn effect_lists(sig: &str) -> (String, Vec<Vec<String>>, Vec<String>) {
    let vars: Vec<&str> = sig
        .match_indices(": uses")
        .filter_map(|(i, _)| {
            let head = &sig[..i];
            let st = head.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |j| j + 1);
            Some(&head[st..]).filter(|v| v.starts_with(|c: char| c.is_ascii_uppercase()))
        })
        .collect();
    let effect_name = |x: &str| vars.contains(&x) || crate::effects::row(x).is_some();
    let (mut out, mut lists, mut panics) = (String::new(), vec![], vec![]);
    let mut rest = sig;
    loop {
        let a = rest.find("uses [").filter(|&i| i == 0 || !rest[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_')).map(|i| (i, i + "uses [".len()));
        let b = rest.find("<[").map(|i| (i, i + 2));
        let c = rest.find("panics ").filter(|&i| i == 0 || rest[..i].ends_with(' ')).map(|i| (i, i + "panics ".len()));
        let Some((_, open, kind)) = [(a, 'u'), (b, '<'), (c, 'p')].into_iter().filter_map(|(x, k)| x.map(|(i, o)| (i, o, k))).min_by_key(|x| x.0) else { break };
        if kind == 'p' {
            let w = &rest[open..];
            let n = w.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(w.len());
            if matches!(&w[..n], "never" | "may") {
                panics.push(w[..n].to_string());
                out.push_str(&rest[..open]);
                out.push('#');
                rest = &w[n..];
            } else {
                out.push_str(&rest[..open]);
                rest = w;
            }
            continue;
        }
        let Some(close) = rest[open..].find(']') else { break };
        let items: Vec<String> = rest[open..open + close].split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        if kind == '<' && !items.iter().all(|x| effect_name(x)) {
            out.push_str(&rest[..open]);
            rest = &rest[open..];
            continue;
        }
        lists.push(items);
        out.push_str(&rest[..open]);
        out.push('#');
        rest = &rest[open + close..];
    }
    out.push_str(rest);
    (out, lists, panics)
}

/// 効果だけが違うときの変化 (効果の並びの外の字面が違う・読めないときは `None` = 署名の変化)。
#[derive(Debug, Default, PartialEq)]
struct Change {
    /// 新しく覆われなくなった要承認の葉・親・効果変数 (門)。
    approval: Vec<String>,
    /// 新しく足された性質の葉 (知らせるだけ)。
    props: Vec<String>,
    /// panics が never から may などへ広がった (門)。
    panics: bool,
    /// どこかが狭まった。
    narrower: bool,
}

fn effect_change(old: &str, new: &str) -> Option<Change> {
    let (os, ol, op) = effect_lists(old);
    let (ns, nl, np) = effect_lists(new);
    if os != ns || ol.len() != nl.len() || op.len() != np.len() || (ol.is_empty() && op.is_empty()) {
        return None;
    }
    let mut c = Change::default();
    for (o, n) in ol.iter().zip(&nl) {
        for e in n.iter().filter(|e| !covered(e, o)) {
            let prop = crate::effects::row(e).is_some_and(|r| r.kind == crate::effects::Kind::Prop);
            if prop { &mut c.props } else { &mut c.approval }.push(e.clone());
        }
        c.narrower |= o.iter().any(|e| !covered(e, n));
    }
    for (o, n) in op.iter().zip(&np) {
        c.panics |= o == "never" && n != "never";
        c.narrower |= n == "never" && o != "never";
    }
    Some(c)
}

/// 契約 (ヘッダの継続行 `  pre ..` / `  post ..`) の変化 (設計_証明の導入 2.4)。比べるのは正規形の項どうしの含意だけ
/// (同じ左辺・同じ右辺の原子の上下限の比べ)。決められないときは安全側に「変化あり」で門に掛ける。
#[derive(Debug, PartialEq)]
struct ContractChange {
    /// pre が強まった (呼ぶ側の義務が増えた) か、post が弱まった (呼ぶ側が使える事実が減った)。門。
    gated: bool,
    /// 契約が変わった (門でない向きだけのときは知らせる)。
    changed: bool,
}

/// 項の文面 `lhs op rhs` を (左辺, 方向, 右辺の原子, 境界 k) にする。方向は上限 `<=` か下限 `>=` (整数なので `<` は k-1、`>` は k+1)。
/// `==`・`!=` と読めないものは `None` (同じ文面のときだけ含意とみなす)。
fn bound_of(t: &str) -> Option<(String, bool, String, i128)> {
    let mut it = t.splitn(3, ' ');
    let (l, op, r) = (it.next()?, it.next()?, it.next()?);
    // 左辺に `.len()` の空白は無い。右辺は `atom`・`atom + k`・`atom - k`・定数。
    let (atom, k) = if let Ok(n) = r.parse::<i128>() {
        (String::new(), n)
    } else if let Some((a, k)) = r.split_once(" + ") {
        (a.to_string(), k.parse::<i128>().ok()?)
    } else if let Some((a, k)) = r.split_once(" - ") {
        (a.to_string(), -k.parse::<i128>().ok()?)
    } else {
        (r.to_string(), 0)
    };
    match op {
        "<=" => Some((l.to_string(), true, atom, k)),
        "<" => Some((l.to_string(), true, atom, k - 1)),
        ">=" => Some((l.to_string(), false, atom, k)),
        ">" => Some((l.to_string(), false, atom, k + 1)),
        _ => None,
    }
}

/// `a` が成り立てば `b` も成り立つと、字面だけで言えるか。
fn term_implies(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (bound_of(a), bound_of(b)) {
        (Some((la, ua, ra, ka)), Some((lb, ub, rb, kb))) => la == lb && ua == ub && ra == rb && if ua { ka <= kb } else { ka >= kb },
        _ => false,
    }
}

fn contract_lines(sig: &str) -> (Vec<&str>, Vec<&str>) {
    let (mut pre, mut post) = (vec![], vec![]);
    for l in sig.lines().skip(1) {
        if let Some(t) = l.strip_prefix("  pre ") {
            pre.push(t);
        } else if let Some(t) = l.strip_prefix("  post ") {
            post.push(t);
        }
    }
    (pre, post)
}

fn contract_change(old: &str, new: &str) -> Option<ContractChange> {
    // 関数の署名 (1 行目が `fn `) だけ。型の定義などの複数行には契約の行が無い。
    if !(old.starts_with("fn ") && new.starts_with("fn ")) {
        return None;
    }
    let ((op, oq), (np, nq)) = (contract_lines(old), contract_lines(new));
    if op == np && oq == nq {
        return None;
    }
    // pre: 新しい項のどれかが、古い項のどれからも導かれない = 強まった。
    let pre_strong = np.iter().any(|n| !op.iter().any(|o| term_implies(o, n)));
    // post: 古い項のどれかが、新しい項のどれからも導かれない = 弱まった (消えた・緩んだ)。
    let post_weak = oq.iter().any(|o| !nq.iter().any(|n| term_implies(n, o)));
    Some(ContractChange { gated: pre_strong || post_weak, changed: true })
}

/// 範囲型の定義 `type t.X = u8 range lo..=hi [pub]` の (基の型, 下端, 上端)。
fn range_of(sig: &str) -> Option<(String, i128, i128)> {
    let first = sig.lines().next()?;
    let rest = first.strip_prefix("type ")?;
    let (_, rhs) = rest.split_once(" = ")?;
    let (base, r) = rhs.split_once(" range ")?;
    let r = r.strip_suffix(" pub").unwrap_or(r);
    let (lo, hi) = r.split_once("..=")?;
    Some((base.to_string(), lo.parse().ok()?, hi.parse().ok()?))
}

fn indent(s: &str, mark: &str) -> String {
    s.lines().map(|l| format!("    {} {}", mark, l)).collect::<Vec<_>>().join("\n")
}

/// compare の文面の末尾の承認の案内: (名前で通る変化, トークンが要る変化)。`ksn lock --diff` の表示は依存ごとの最後の
/// トークンの行が案内するので、行からはこれを落とす。
pub fn accept_hints(pkg: &str) -> (String, String) {
    (
        format!("; review the change, then run `ksn lock --accept {}`", pkg),
        // G1 (改修計画 A6): 広がり (E9060) は `ksn lock --diff` が出すトークンでしか承認できない (名前だけと `--all` は拒む)。
        format!("; a person reviews the change with `ksn lock --diff`, then accepts it with the token that prints: `ksn lock --accept {}@<token>`", pkg),
    )
}

/// ロックの記録 (`old`) と今 (`now`) を比べ、(コード, メッセージ) を並べて返す。
pub fn compare(
    pkg: &str,
    old: &Api,
    old_unsafe: &[String],
    now: &Api,
    now_unsafe: &[String],
    old_native: &[String],
    now_native: &[String],
    same_source: bool,
) -> Vec<(String, String)> {
    let mut out = vec![];
    let (hint, gate) = accept_hints(pkg);
    let o: BTreeMap<&str, &str> = old.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let n: BTreeMap<&str, &str> = now.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    for m in now_unsafe.iter().filter(|m| !old_unsafe.contains(m)) {
        out.push(("E9060".to_string(), format!("{}: unsafe module {} was added to the dependency's [unsafe] modules{}", pkg, m, gate)));
    }
    for m in old_unsafe.iter().filter(|m| !now_unsafe.contains(m)) {
        out.push(("E9062".to_string(), format!("{}: unsafe module {} was removed from the dependency's [unsafe] modules{}", pkg, m, hint)));
    }
    // `[native]` の C のライブラリ: 足されたのは効果の広がりと同じ重さ (ホストに何が要るかが増える)。
    for m in now_native.iter().filter(|m| !old_native.contains(m)) {
        out.push(("E9060".to_string(), format!("{}: native library {} was added to the dependency's [native] table{}", pkg, m, gate)));
    }
    for m in old_native.iter().filter(|m| !now_native.contains(m)) {
        out.push(("E9062".to_string(), format!("{}: native library {} was removed from the dependency's [native] table{}", pkg, m, hint)));
    }
    for (k, ov) in &o {
        match n.get(k) {
            None if k.starts_with("extern:") => out.push(("E9062".into(), format!("{}: extern {} was removed{}\n{}", pkg, &k[7..], hint, indent(ov, "-")))),
            None => out.push(("E9061".into(), format!("{}: public definition {} was removed{}\n{}", pkg, k, hint, indent(ov, "-")))),
            Some(nv) if nv != ov => {
                let cc = contract_change(ov, nv);
                // 契約の継続行があるときは、効果の比べはヘッダの 1 行目だけで行う (契約の行の違いで効果の変化を見落とさない)。
                let (oh, nh) = (ov.lines().next().unwrap_or(""), nv.lines().next().unwrap_or(""));
                let ch = if cc.is_some() { effect_change(oh, nh) } else { effect_change(ov, nv) };
                let rc = match (range_of(ov), range_of(nv)) {
                    (Some((ob, olo, ohi)), Some((nb, nlo, nhi))) if ob == nb && (olo, ohi) != (nlo, nhi) => Some((olo, ohi, nlo, nhi)),
                    _ => None,
                };
                let what: String;
                let code = match &ch {
                    // 契約が強まった (pre) か弱まった (post): 呼ぶ側の義務と使える事実が変わるので、効果の広がりと同じ門 (トークン)。
                    _ if cc.as_ref().is_some_and(|c| c.gated) => {
                        what = "contract changed (a pre condition was strengthened or a post condition weakened or dropped) of".into();
                        "E9060"
                    }
                    // 範囲型の範囲が変わった: 引数では狭まりが、戻り値では広がりが呼ぶ側の前提を壊す。向きは使われ方で決まるので、安全側に門に掛ける。
                    _ if rc.is_some() => {
                        let (a, b, c, d) = rc.unwrap();
                        what = format!("the range of the range type changed ({}..={} -> {}..={}; a narrower argument range or a wider result range breaks callers) of", a, b, c, d);
                        "E9060"
                    }
                    // 門に掛けない向きだけ (pre が弱まった・post が強まった) は知らせて止める (名前で承認)。
                    _ if cc.as_ref().is_some_and(|c| c.changed) && oh == nh => {
                        what = "contract relaxed (a pre condition weakened or a post condition strengthened) of".into();
                        "E9062"
                    }
                    // 呼ぶ C の関数が替わるのは入口が増えるのと同じ重さ。
                    _ if k.starts_with("extern:") && link_of(ov) != link_of(nv) => {
                        what = "link name changed of".into();
                        "E9060"
                    }
                    // L4: 依存のソースが同じなのに要承認の葉が見えたのは、葉の表 (と検査器) の版上げで初めて見えたもの。文面を分けて門に掛ける。
                    Some(c) if (!c.approval.is_empty() || c.panics) && same_source => {
                        what = format!("effects first visible with the effect table version {} (the dependency's source is unchanged: {}) of", crate::effects::EFFECT_TABLE_VERSION, if c.approval.is_empty() { "panics".to_string() } else { c.approval.join(", ") });
                        "E9060"
                    }
                    Some(c) if !c.approval.is_empty() || c.panics => {
                        what = "effects widened of".into();
                        "E9060"
                    }
                    // 性質の葉の追加は知らせるだけ (承認の対象外。time.wall は壁時計を読むので目立たせる)。
                    Some(c) if !c.props.is_empty() && (!c.narrower || same_source) => {
                        let wall = if c.props.iter().any(|p| p == "time.wall") { " (time.wall: it now reads the wall clock)" } else { "" };
                        what = format!("property leaves {} added{} (not gated; `ksn lock --upgrade` records them) to", c.props.join(", "), wall);
                        "note"
                    }
                    // 精密化 (信頼の変換の決定 31): ソースが同じで狭まったのは版の更新によるもの。知らせて `ksn lock --upgrade` が門なしに書き直す。
                    Some(c) if c.narrower && same_source => {
                        what = "effects refined (narrowed with the dependency's source unchanged; not gated; `ksn lock --upgrade` records them) of".into();
                        "note"
                    }
                    Some(c) if c.narrower || !c.props.is_empty() => {
                        what = "effects narrowed of".into();
                        "E9062"
                    }
                    _ => {
                        what = "signature changed of".into();
                        "E9061"
                    }
                };
                let tail = match code {
                    "E9060" => gate.as_str(),
                    "note" => "",
                    _ => hint.as_str(),
                };
                out.push((code.into(), format!("{}: {} {}{}\n{}\n{}", pkg, what, k, tail, indent(ov, "-"), indent(nv, "+"))));
            }
            _ => {}
        }
    }
    for (k, nv) in &n {
        if !o.contains_key(k) {
            // C の関数を呼ぶ入口が増えるのは効果の広がりと同じ重さ。
            if let Some(f) = k.strip_prefix("extern:") {
                out.push(("E9060".into(), format!("{}: extern {} was added{}\n{}", pkg, f, gate, indent(nv, "+"))));
            } else {
                out.push(("E9062".into(), format!("{}: public definition {} was added{}\n{}", pkg, k, hint, indent(nv, "+"))));
            }
        }
    }
    out
}

/// L4: 記録 (api) を取ったときの依存のソースの hash (`recorded_from`、無ければ `hash`)。
pub fn recorded_source(e: &toml::Value) -> Option<&str> {
    e.get("recorded_from").or_else(|| e.get("hash")).and_then(|h| h.as_str())
}

/// ロックの `[[package]]` の `api` / unsafe のモジュール / `native_libs` を読む。記録の無いもの (版 1 など) は `None`。
/// unsafe のモジュールは版 4 では `trusted = { unsafe = { modules = [..] } }`、版 2・3 では `unsafe_modules` (信頼の変換 3.5)。
/// 版 4 は記録のある依存に必ず `trusted` を書く (空なら `{}`) ので、`trusted` があれば記録ありとする。
pub fn read_api(e: &toml::Value) -> Option<(Api, Vec<String>, Vec<String>)> {
    let arr = e.get("api").and_then(|a| a.as_array());
    let mods = e.get("unsafe_modules").or_else(|| e.get("trusted").and_then(|t| t.get("unsafe")).and_then(|u| u.get("modules")));
    let uns: Vec<String> = mods.and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let nat: Vec<String> = e.get("native_libs").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if arr.is_none() && e.get("unsafe_modules").is_none() && e.get("trusted").is_none() && e.get("native_libs").is_none() {
        return None;
    }
    let api = arr
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    let (f, s) = (i.get("fqn")?.as_str()?, i.get("sig")?.as_str()?);
                    // 旧い記録は公開の extern を FQN の鍵で持っていた。`extern:` の鍵に読み替え、消えた + 増えたに見せない。
                    let f = if s.starts_with("extern ") && !f.starts_with("extern:") { format!("extern:{}", f) } else { f.to_string() };
                    Some((f, s.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Some((api, uns, nat))
}

/// 版 4 の `native_libs`・`trusted`・`[[package.api]]` の行 (tomlstrict の emit_lock と同じ順と形)。
/// `trusted` は根の `[trusted]` のこの依存の行 `row` の写し (項目・`hash`・`reviewed_from`。L6) に unsafe のモジュール名を足したもの。
/// `terms` は総称でない pub の関数の停止の印 (L7)。`sig` の後に `term` を書く。
pub fn render_api(api: &Api, uns: &[String], nat: &[String], row: Option<&toml::Value>, terms: &Terms, recs: &Recs) -> Vec<String> {
    let q = |s: &str| toml::Value::String(s.to_string()).to_string();
    let mut l = vec![];
    if !nat.is_empty() {
        l.push(format!("native_libs = [{}]", nat.iter().map(|x| q(x)).collect::<Vec<_>>().join(", ")));
    }
    let mut t = row.and_then(|r| r.as_table()).cloned().unwrap_or_default();
    if !uns.is_empty() {
        let u = t.entry("unsafe").or_insert_with(|| toml::Value::Table(Default::default()));
        if let Some(u) = u.as_table_mut() {
            u.insert("modules".into(), toml::Value::Array(uns.iter().map(|m| toml::Value::String(m.clone())).collect()));
        }
    }
    l.push(format!("trusted = {}", crate::tomlstrict::emit_any(&toml::Value::Table(t))));
    // L5: 記録の鍵 (tomlstrict の emit_lock と同じ順)。
    for k in REC_KEYS {
        if let Some(v) = recs.get(k) {
            l.push(format!("{} = {}", k, crate::tomlstrict::emit_any(v)));
        }
    }
    for (f, s) in api {
        l.push("[[package.api]]".into());
        l.push(format!("fqn = {}", q(f)));
        l.push(format!("sig = {}", q(s)));
        if let Some(t) = terms.get(f) {
            l.push(format!("term = {}", q(t)));
        }
        if let Some(k) = recs.get(API_KIR).and_then(|t| t.get(f)).and_then(|v| v.as_str()) {
            l.push(format!("kir = {}", q(k)));
        }
    }
    l
}

/// G1: lock の記録 (`unsafe_modules`・`extern:` の鍵・`native_libs` と `deps`) から求めた前の全権の印 (理由, 経由)。
/// キーは足さない (決定 23)。記録は宣言の面なので、根の `[trusted]` の承認で効く今の印 (unsafe_report::full_power) より広めになる。
pub fn lock_marks(old: &std::collections::HashMap<String, toml::Value>) -> std::collections::BTreeMap<String, (Vec<&'static str>, Vec<String>)> {
    let why: std::collections::BTreeMap<&str, Vec<&'static str>> = old
        .iter()
        .map(|(n, e)| {
            let (api, uns, nat) = read_api(e).unwrap_or_default();
            let w = [("unsafe", !uns.is_empty()), ("link", api.iter().any(|(k, _)| k.starts_with("extern:"))), ("native", !nat.is_empty())];
            (n.as_str(), w.iter().filter(|(_, b)| *b).map(|(k, _)| *k).collect())
        })
        .collect();
    let deps_of = |n: &str| -> Vec<String> { old.get(n).and_then(|e| e.get("deps")).and_then(|d| d.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    why.iter()
        .map(|(n, w)| {
            let mut seen: std::collections::BTreeSet<String> = Default::default();
            let mut stack = deps_of(n);
            while let Some(d) = stack.pop() {
                if d != *n && seen.insert(d.clone()) {
                    stack.extend(deps_of(&d));
                }
            }
            let via = seen.into_iter().filter(|d| why.get(d.as_str()).is_some_and(|w| !w.is_empty())).collect();
            (n.to_string(), (w.clone(), via))
        })
        .collect()
}


/// L5: `[[package]]` の記録の鍵 (render_api が `trusted` の後に書く順。`panic_points`・`props` は段 3)。
pub const REC_KEYS: [&str; 7] = ["full_power", "effects", "allow_expand", "externs", "unsafe_blocks", "panic_points", "props"];

/// 欠けても E9048 にしない鍵 (任意、または段 3 で書き始めた鍵。版は上げず、読む側は省かれた鍵を受ける。信頼の変換 3.5)。
const REC_OPTIONAL: [&str; 3] = ["allow_expand", "panic_points", "props"];

/// `Recs` の中の `[[package.api]]` の `kir` の置き場 (FQN → `sha256:..`)。`REC_KEYS` には入れず `render_api` が api の項に書く。
pub const API_KIR: &str = "api_kir";

/// L5: 依存の記録 (信頼の変換 3.5)。鍵 → 値。`allow_expand` は根の `[allow]` の行が親の略記を使うときだけ。
pub type Recs = BTreeMap<String, toml::Value>;

fn strs<I: IntoIterator<Item = S>, S: Into<String>>(v: I) -> toml::Value {
    toml::Value::Array(v.into_iter().map(|s| toml::Value::String(s.into())).collect())
}

fn table(kv: Vec<(&str, toml::Value)>) -> toml::Value {
    toml::Value::Table(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// `unsafe "名前" "理由" { .. }` の本体 (最初の `{` から対応する `}` まで) の行。波括弧は字句解析器の字句 (`op`) で数えるので、
/// 文字列・文字の中の `{`・`}` は数えない (sec1)。`end` は関数の終わりの行 (1 始まり、含む) で、字句に直せなければ
/// 従来の文字の数え上げに落ちる (本体の hash の食い違いは面の hash (E9063) でも止まる)。
fn block_body(lines: &[String], at: usize, end: usize) -> String {
    let trimmed: Vec<&str> = lines[at..end.clamp(at + 1, lines.len())].iter().map(|l| l.trim_end_matches('\r')).collect();
    let from = trimmed[0].find("unsafe \"").unwrap_or(0);
    let mut src = trimmed[0][from..].to_string();
    for l in &trimmed[1..] {
        src.push('\n');
        src.push_str(l);
    }
    let last = crate::lexer::lex(&src).ok().and_then(|toks| {
        let mut depth = 0i64;
        for t in toks.iter().filter(|t| t.kind == "op") {
            match t.text.as_str() {
                "{" => depth += 1,
                "}" => {
                    depth -= 1;
                    if depth <= 0 {
                        return Some(t.line);
                    }
                }
                _ => {}
            }
        }
        None
    });
    let last = last.unwrap_or(trimmed.len());
    let mut out = String::new();
    for (i, l) in trimmed.iter().take(last).enumerate() {
        out.push_str(if i == 0 { &l[from..] } else { l });
        out.push('\n');
    }
    out
}

/// L5: 依存の記録を作る。`why` はパッケージ単位の全権の印、`fns` は全権の印のある公開の関数 (関数単位。EF11)、
/// `row` は根の `[allow]` のこの依存の行 (親の略記の展開を `allow_expand` に固定する)。
pub fn records_of(dp: &Package, why: &[&str], fns: &[String], row: Option<&[String]>) -> Recs {
    use sha2::{Digest, Sha256};
    let mut r = Recs::new();
    r.insert("full_power".into(), table(vec![("why", strs(why.iter().copied())), ("fns", strs(fns.iter().cloned()))]));
    let (mut verified, mut declared) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    let (mut externs, mut blocks) = (vec![], vec![]);
    for s in dp.sources.iter().filter(|s| !s.is_test) {
        for d in &s.defs {
            if d.kw == "extern" {
                declared.extend(d.uses.iter().cloned());
                let symbol = d.name.rsplit('.').next().unwrap_or(&d.name).to_string();
                let mut kv = vec![("fqn", toml::Value::String(d.name.clone()))];
                if let Some(l) = link_of(&d.header) {
                    kv.push(("link", toml::Value::String(l.to_string())));
                }
                kv.push(("symbol", toml::Value::String(symbol)));
                kv.push(("uses", strs(d.uses.iter().cloned())));
                kv.push(("panics", toml::Value::String(d.panics.clone().unwrap_or_else(|| "may".into()))));
                // shortcut: 段 2 の直後 (R6) の強制はプロセス全体の表だけなので、どの extern も "process" と書く。関数単位の強制が入れば分ける。
                kv.push(("enforce", toml::Value::String("process".into())));
                externs.push(table(kv));
            } else if d.kw == "fn" && (is_pub_header(&d.header) || d.has_impls) {
                verified.extend(d.uses.iter().cloned());
            }
            if d.kw != "fn" || d.line == 0 {
                continue;
            }
            for i in d.line - 1..d.end_line.min(s.lines.len()) {
                let t = &s.lines[i];
                let Some(at) = t.find("unsafe \"") else { continue };
                let q: Vec<&str> = t[at + "unsafe ".len()..].split('"').collect();
                if q.len() < 4 {
                    continue;
                }
                let body: String = Sha256::digest(block_body(&s.lines, i, d.end_line).as_bytes()).iter().map(|b| format!("{:02x}", b)).collect();
                blocks.push(table(vec![("fqn", toml::Value::String(d.name.clone())), ("tag", toml::Value::String(q[1].into())), ("reason", toml::Value::String(q[3].into())), ("body", toml::Value::String(format!("sha256:{}", body)))]));
            }
        }
    }
    let parents: std::collections::BTreeSet<&str> = verified.iter().chain(&declared).flat_map(|e| std::iter::successors(crate::effects::row(e).and_then(|r| r.parent), |p| crate::effects::row(p).and_then(|r| r.parent))).collect();
    r.insert("effects".into(), table(vec![("verified", strs(verified.iter().cloned())), ("declared", strs(declared.iter().cloned())), ("parents", strs(parents.iter().copied()))]));
    if let Some(row) = row {
        let ex: Vec<(&str, toml::Value)> = row.iter().filter(|n| crate::effects::row(n).is_some_and(|r| r.v2 == crate::effects::Role::Parent)).map(|n| (n.as_str(), strs(crate::effects::expand_allow(n)))).collect();
        if !ex.is_empty() {
            r.insert("allow_expand".into(), table(ex));
        }
    }
    r.insert("externs".into(), toml::Value::Array(externs));
    r.insert("unsafe_blocks".into(), toml::Value::Array(blocks));
    r
}

/// 段 3 の記録 (信頼の変換 3.5 の表): `panic_points` (`panics may` の pub の関数ごとの本体の panic の点の数)・`api.kir`
/// (総称でない pub の関数の KIR の hash。`lock` を作ったときの下ろし (最適化前) の `print_func`)・`props` (性質の強さと前提の要約)。
/// `m` は依存と根を下ろした KIR (下ろせなければ `None` で、`panic_points`・`api.kir` は書かない)。台帳より強い強さは書かない。
pub fn add_stage3(r: &mut Recs, dp: &Package, m: Option<&crate::kir::Module>, why: &[&str]) {
    if let Some(m) = m {
        let (mut points, mut kirs) = (vec![], vec![]);
        for d in dp.sources.iter().filter(|s| !s.is_test).flat_map(|s| &s.defs) {
            let public = d.header.split_whitespace().last() == Some("pub") || d.has_impls;
            if d.kw != "fn" || d.body.is_none() || !public || !d.generics.iter().all(|g| g.0 == "life") {
                continue;
            }
            let Some(f) = m.funcs.iter().find(|f| f.key == d.name && f.origin == crate::kir::Origin::User) else { continue };
            let h = crate::kverify::trust::func_hash(f);
            kirs.push((d.name.as_str(), toml::Value::String(format!("sha256:{}", h))));
            if f.may_panic {
                points.push((d.name.as_str(), toml::Value::Integer(crate::kir::panic_points(f) as i64)));
            }
        }
        if !kirs.is_empty() {
            r.insert(API_KIR.into(), table(kirs));
        }
        if !points.is_empty() {
            r.insert("panic_points".into(), table(points));
        }
    }
    let mut asm: Vec<String> = unsafe_modules(&dp.manifest).into_iter().map(|m| format!("unsafe_module {}", m)).collect();
    let name_of = |t: &str, k: &str| r.get(t).and_then(|a| a.as_array()).into_iter().flatten().filter_map(|x| x.get(k)?.as_str().map(String::from)).collect::<Vec<_>>();
    asm.extend(name_of("externs", "fqn").into_iter().map(|f| format!("extern {}", f)));
    asm.extend(r.get("unsafe_blocks").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|x| Some(format!("unsafe_block {} {}", x.get("fqn")?.as_str()?, x.get("tag")?.as_str()?))));
    let nat = crate::project::native_libs(&dp.manifest);
    asm.extend(nat.archives.into_iter().chain(nat.dynamic).map(|l| format!("native_lib {}", l)));
    let strength = crate::cert::stage3_strengths(&["G1", "G2", "G4", "G6", "G13"])
        .into_iter()
        .map(|(id, s)| if why.is_empty() || !matches!(id.as_str(), "G1" | "G2") { (id, s) } else { (id, "範囲外 (全権の印のパッケージ)".to_string()) })
        .map(|(id, s)| (id, toml::Value::String(s)))
        .collect::<Vec<_>>();
    r.insert("props".into(), toml::Value::Table(
        [("strength".to_string(), toml::Value::Table(strength.into_iter().collect())), ("assumptions".to_string(), strs(asm))].into_iter().collect(),
    ));
}

/// 標準ライブラリの公開の関数 (総称でないもの) の KIR の hash を `鍵<TAB>hash` の行で並べた文面 (鍵の順)。取り方は `api.kir` と同じ `func_hash`
/// (利用者の lock と同じ仕組み)。固定の置き場は `spec/stdlib/kir.pins`、照合は試験 `stdlib_kir_pins`。下ろせない関数は載せない。
pub fn std_kir_pins(p: &crate::program::Program, m: &crate::kir::Module) -> String {
    let mut rows: Vec<String> = p
        .defs
        .iter()
        .filter(|d| crate::project::is_stdlib_file(&d.file) && d.kw == "fn" && d.body.is_some() && (d.header.split_whitespace().last() == Some("pub") || d.has_impls) && d.generics.iter().all(|g| g.0 == "life"))
        .filter_map(|d| m.funcs.iter().find(|f| f.key == d.name && f.origin == crate::kir::Origin::Stdlib))
        .map(|f| format!("{}\t{}\n", f.key, crate::kverify::trust::func_hash(f)))
        .collect();
    rows.sort();
    rows.dedup();
    rows.concat()
}

/// 信頼の表と `origin = user X` の帰属を `m` に付ける (信頼の変換 2.2 の 2、段 5。前段の仕事)。`rows` は `[trusted]` の項目を持つパッケージ X と、
/// X だけを下ろした KIR (`None` は下ろせなかった。一覧が空になり X の関数はすべて trust = none に格下げされる)。帰属はソースの定義の FQN
/// (総称のインスタンスは `<` の前) で決め、一覧は X だけを下ろした KIR の総称でない関数の hash から作る。検算器 (`kverify::trust`) が
/// 全体の KIR の関数をこの一覧と照らすので、全体の下ろしの帰属の誤りは食い違いとして見える。
pub fn attach_trust(m: &mut crate::kir::Module, rows: &[(&Package, Option<&crate::kir::Module>)]) {
    use crate::kir::Origin;
    use crate::kverify::trust::{func_hash, is_instance};
    let mut rows: Vec<_> = rows.to_vec();
    rows.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    rows.dedup_by(|a, b| a.0.name == b.0.name);
    let (mut trust, mut owners) = (vec![], vec![]);
    for (p, alone) in rows {
        let names: std::collections::HashSet<&str> = p.sources.iter().filter(|s| !s.is_test).flat_map(|s| &s.defs).filter(|d| d.kw == "fn").map(|d| d.name.as_str()).collect();
        let owns = |k: &str| names.contains(k.split('<').next().unwrap_or(k));
        let mut hs: Vec<String> = alone.into_iter().flat_map(|a| &a.funcs).filter(|f| f.origin == Origin::User && !is_instance(&f.key) && owns(&f.key)).map(func_hash).collect();
        hs.sort();
        hs.dedup();
        trust.push((p.name.clone(), hs));
        owners.extend(m.funcs.iter().filter(|f| f.origin == Origin::User && owns(&f.key)).map(|f| (f.key.clone(), p.name.clone())));
    }
    owners.sort();
    owners.dedup_by(|a, b| a.0 == b.0);
    m.trust = trust;
    m.owners = owners;
}

/// `api.kir` の hash の取り方の版 (lock の最上位の前提 `kir_hash`)。1 = 関数の文面をそのまま (集合型の番号 `agg#N` がモジュール全体の番号で、
/// 下ろす範囲で変わった。今は書かない)、2 = `kverify::trust::stable_text` で `agg#N` を関数内の現れた順に振り直す。
pub const KIR_HASH_VERSION: i64 = 2;

/// lock の最上位の `kir_hash` が今の取り方の版か。
pub fn kir_comparable(top: Option<toml::Value>) -> bool {
    top.and_then(|v| v.as_integer()) == Some(KIR_HASH_VERSION)
}

/// 確かめ方の強さの順位 (大きいほど強い。信頼の変換 3 章の強さの表)。
fn strength_rank(s: &str) -> u8 {
    [("検算", 6), ("証明", 6), ("前段", 5), ("構文", 4), ("fail-stop", 4), ("申告", 3)].iter().find(|(p, _)| s.starts_with(p)).map_or(0, |(_, r)| *r)
}

/// 段 3 のキーの変化の門 (E9071。信頼の変換 3.5): 総称でない pub 関数の `api.kir` の hash の変化・`props` の弱まり (強さの低下・前提の増加)・
/// `panic_points` の増加を、記録 `old` と今 `now` から求める。記録に無い鍵 (段 3 の前の lock・初めての依存) は比べない (初回承認と `--upgrade` の流れ)。
/// 強くなる変化 (前提が減る・強さが上がる・点が減る) と、記録に無い関数の追加 (E9062 が見る) は止めない。
pub fn stage3_gate(pkg: &str, old: &Recs, now: &Recs, kir_comparable: bool) -> Vec<(String, String)> {
    let (_, gate) = accept_hints(pkg);
    let mut out = vec![];
    let tab = |r: &Recs, k: &str| r.get(k).and_then(|t| t.as_table()).cloned().unwrap_or_default();
    // 取り方の版 (`kir_hash`) が今と違う lock の `api.kir` は記録が無いのと同じ扱い (E9048 が止め、`--upgrade` が書き直す)。
    let (ok, nk) = if kir_comparable { (tab(old, API_KIR), tab(now, API_KIR)) } else { Default::default() };
    for (f, o) in &ok {
        if let (Some(ov), Some(nv)) = (o.as_str(), nk.get(f).and_then(|v| v.as_str())) {
            if ov != nv {
                out.push(("E9071".to_string(), format!("{}: the body of public function {} changed (KIR {} -> {}){}", pkg, f, ov, nv, gate)));
            }
        }
    }
    let (op, np) = (tab(old, "panic_points"), tab(now, "panic_points"));
    for (f, o) in &op {
        if let (Some(ov), Some(nv)) = (o.as_integer(), np.get(f).and_then(|v| v.as_integer())) {
            if nv > ov {
                out.push(("E9071".to_string(), format!("{}: panic points of {} increased: {} -> {}{}", pkg, f, ov, nv, gate)));
            }
        }
    }
    if let (Some(o), Some(n)) = (old.get("props"), now.get("props")) {
        let st = |v: &toml::Value| v.get("strength").and_then(|t| t.as_table()).cloned().unwrap_or_default();
        let (os, ns) = (st(o), st(n));
        for (id, ov) in &os {
            let (Some(ov), Some(nv)) = (ov.as_str(), ns.get(id).and_then(|v| v.as_str())) else { continue };
            // 範囲外 (全権の印のパッケージ) への移りは「新しく全権」の E9060 が先に止めるので重ねない。
            if nv.starts_with("範囲外") || ov.starts_with("範囲外") {
                continue;
            }
            let weaker = strength_rank(nv) < strength_rank(ov) || (strength_rank(nv) == strength_rank(ov) && nv.contains("前提つき") && !ov.contains("前提つき"));
            if weaker {
                out.push(("E9071".to_string(), format!("{}: property {} got weaker: {} -> {}{}", pkg, id, ov, nv, gate)));
            }
        }
        let asm = |v: &toml::Value| -> Vec<String> { v.get("assumptions").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
        let was = asm(o);
        let more: Vec<String> = asm(n).into_iter().filter(|a| !was.contains(a)).collect();
        if !more.is_empty() {
            out.push(("E9071".to_string(), format!("{}: assumptions increased: {}{}", pkg, more.join(", "), gate)));
        }
    }
    out
}

/// `--upgrade` が書く記録 (`now` を、`old` の承認を要する値で押さえたもの)。`update` は hash を進めるだけで承認ではないので、
/// ソースの一致 (`same_source`) に頼らず、取り方の版が同じ lock の記録済みの `api.kir` と、増えた `panic_points`・弱まった `props` は
/// `old` の値を保つ (E9071 が残り、`--accept <依存>@<トークン>` が要る)。記録の無い鍵・古い版の `api.kir`・強くなる向きだけを今の値で埋める。
pub fn upgrade_recs(old: &Recs, mut now: Recs, kir_comparable: bool) -> Recs {
    if let (true, Some(o), Some(n)) = (kir_comparable, old.get(API_KIR).and_then(|t| t.as_table()), now.get_mut(API_KIR).and_then(|t| t.as_table_mut())) {
        for (f, ov) in o {
            if n.contains_key(f) {
                n.insert(f.clone(), ov.clone());
            }
        }
    }
    if let (Some(o), Some(n)) = (old.get("panic_points").and_then(|t| t.as_table()), now.get_mut("panic_points").and_then(|t| t.as_table_mut())) {
        for (f, ov) in o {
            if let (Some(a), Some(b)) = (ov.as_integer(), n.get(f).and_then(|v| v.as_integer())) {
                if b > a {
                    n.insert(f.clone(), ov.clone());
                }
            }
        }
    }
    let only_props = |r: &Recs| r.iter().filter(|(k, _)| *k == "props").map(|(k, v)| (k.clone(), v.clone())).collect::<Recs>();
    if let Some(o) = old.get("props") {
        if !stage3_gate("", &only_props(old), &only_props(&now), false).is_empty() {
            now.insert("props".into(), o.clone());
        }
    }
    now
}

/// 親の略記の展開を記録に固定する: `now` の `allow_expand` のうち、`old` に記録のある親は記録の展開を保つ
/// (葉の表の版上げで増えた子を `--upgrade` や名前だけの承認が黙って足さない。足すのは人が行に子を書くこと)。
pub fn keep_expand(old: &Recs, now: &mut Recs) {
    let Some(o) = old.get("allow_expand").and_then(|t| t.as_table()) else { return };
    if let Some(n) = now.get_mut("allow_expand").and_then(|t| t.as_table_mut()) {
        for (k, v) in n.iter_mut() {
            if let Some(x) = o.get(k) {
                *v = x.clone();
            }
        }
    }
}

/// lock の `[[package]]` の記録の鍵を読む。
pub fn read_recs(e: &toml::Value) -> Recs {
    let mut r: Recs = REC_KEYS.iter().filter_map(|k| Some((k.to_string(), e.get(*k)?.clone()))).collect();
    let kirs: Vec<(&str, &str)> = e.get("api").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|i| Some((i.get("fqn")?.as_str()?, i.get("kir")?.as_str()?))).collect();
    if !kirs.is_empty() {
        r.insert(API_KIR.into(), table(kirs.into_iter().map(|(k, v)| (k, toml::Value::String(v.into()))).collect()));
    }
    r
}

/// L5: 記録の鍵の欠け (`allow_expand` は任意)。版 4 の記録 (`trusted` がある) で欠けていれば E9048 に回す。
pub fn recs_missing(e: &toml::Value) -> Vec<&'static str> {
    if e.get("trusted").is_none() {
        return vec![];
    }
    REC_KEYS.iter().copied().filter(|k| !REC_OPTIONAL.contains(k) && e.get(*k).is_none()).collect()
}

/// L5: 関数単位の全権の印の増加 (記録の `full_power.fns` に無い公開の関数が新しく印を持つ)。門 (E9060) に掛ける。
pub fn new_full_power_fns(old: &Recs, now: &Recs) -> Vec<String> {
    let fns = |r: &Recs| -> Vec<String> { r.get("full_power").and_then(|f| f.get("fns")).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let was = fns(old);
    fns(now).into_iter().filter(|f| !was.contains(f)).collect()
}

/// L5: `ksn lock --diff` の依存ごとの要約: 記録の効果と今の効果を親の単位で並べた行 (変わった親だけ)。
pub fn parent_summary(old: &Recs, now: &Recs) -> Vec<String> {
    let leaves = |r: &Recs| -> std::collections::BTreeSet<String> {
        let e = r.get("effects");
        ["verified", "declared"].iter().flat_map(|k| e.and_then(|e| e.get(*k)).and_then(|a| a.as_array()).cloned().unwrap_or_default()).filter_map(|x| x.as_str().map(String::from)).collect()
    };
    let (o, n) = (leaves(old), leaves(now));
    let top = |e: &str| -> String { std::iter::successors(Some(e.to_string()), |x| crate::effects::row(x).and_then(|r| r.parent).map(String::from)).last().unwrap_or_default() };
    let mut by: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for e in n.difference(&o) {
        by.entry(top(e)).or_default().0.push(e.clone());
    }
    for e in o.difference(&n) {
        by.entry(top(e)).or_default().1.push(e.clone());
    }
    by.into_iter()
        .map(|(p, (add, rm))| {
            let mut parts = vec![];
            if !add.is_empty() {
                parts.push(format!("+{}", add.join(" +")));
            }
            if !rm.is_empty() {
                parts.push(format!("-{}", rm.join(" -")));
            }
            format!("effects under {}: {}", p, parts.join(" "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(sig: &str) -> Api {
        vec![("d.f".to_string(), sig.to_string())]
    }

    fn codes(old: &str, new: &str, same: bool) -> Vec<String> {
        compare("d", &api(old), &[], &api(new), &[], &[], &[], same).into_iter().map(|(c, _)| c).collect()
    }

    #[test]
    fn every_effect_list_is_cut_out() {
        let (rest, lists, panics) = effect_lists("fn d.f[E: uses](w: impl std.io.Write<[io.fs.write]>, g: fn() -> () uses [E]) -> Box<[u8]> uses [alloc, E] panics may pub");
        assert_eq!(rest, "fn d.f[E: uses](w: impl std.io.Write<[#]>, g: fn() -> () uses [#]) -> Box<[u8]> uses [#] panics # pub");
        assert_eq!(lists, vec![vec!["io.fs.write".to_string()], vec!["E".to_string()], vec!["alloc".to_string(), "E".to_string()]]);
        assert_eq!(panics, vec!["may".to_string()]);
        assert!(effect_change("type d.T impls std.io.Write<[io.fs]>", "type d.T impls std.io.Write<[io.fs]> x").is_none());
    }

    #[test]
    fn changes_are_classified_by_6_3() {
        // impls の効果の並びだけの書き換えは署名の変化 (E9061) にしない。旧い親 io.fs から io.handle は狭まり。
        let (o, n) = ("type d.T impls std.io.Write<[io.fs]>", "type d.T impls std.io.Write<[io.handle]>");
        assert_eq!(codes(o, n, true), vec!["note"]);
        assert_eq!(codes(o, n, false), vec!["E9062"]);
        // stdlib の付け替えで生えた性質の葉 (state・alloc) は、依存が変わっていてもいなくても知らせるだけ。
        let o = "fn d.f() -> u32 uses [io.fs.read] panics may pub";
        for same in [true, false] {
            assert_eq!(codes(o, "fn d.f() -> u32 uses [alloc, io.fs.read, state] panics may pub", same), vec!["note"]);
        }
        assert!(compare("d", &api(o), &[], &api("fn d.f() -> u32 uses [io.fs.read, time.wall] panics may pub"), &[], &[], &[], false)[0].1.contains("wall clock"));
        // 要承認の葉の追加は門。ソースが同じなら文面を分ける。
        let w = "fn d.f() -> u32 uses [io.display, io.fs.read] panics may pub";
        let v = compare("d", &api(o), &[], &api(w), &[], &[], &[], true);
        assert!(v[0].0 == "E9060" && v[0].1.contains("first visible") && v[0].1.contains("io.display"), "{:?}", v);
        let v = compare("d", &api(o), &[], &api(w), &[], &[], &[], false);
        assert!(v[0].0 == "E9060" && v[0].1.contains("effects widened"), "{:?}", v);
        assert_eq!(codes("fn d.f() -> u32 uses [] panics never pub", "fn d.f() -> u32 uses [] panics may pub", false), vec!["E9060"]);
        // 効果の外の字面が違えば E9061。
        assert_eq!(codes(o, "fn d.f() -> u64 uses [io.fs.read] panics may pub", true), vec!["E9061"]);
        // 範囲型の範囲の変化 (狭まる・広がる) は、向きが使われ方 (引数か戻り値か) で決まるので安全側に門 (E9060)。範囲をなくすのは署名の変化 (E9061)。
        for n in ["type d.P = u8 range 0..=50 pub", "type d.P = u8 range 0..=200 pub"] {
            assert_eq!(codes("type d.P = u8 range 0..=100 pub", n, true), vec!["E9060"], "{n}");
        }
        assert_eq!(codes("type d.P = u8 range 0..=100 pub", "type d.P = u8 pub", true), vec!["E9061"]);
    }

    #[test]
    fn contract_changes_are_gated_by_direction() {
        let h = "fn d.f(x: u32, n: u32) -> u32 uses [] panics may pub";
        let sig = |lines: &[&str]| lines.iter().fold(h.to_string(), |a, l| format!("{a}\n  {l}"));
        let base = sig(&["pre x < n", "post x < result"]);
        // pre が強まった (項を足した・きつくした)・post が弱まった (消した・緩めた) は門 (E9060)。
        for n in [sig(&["pre x < n", "pre n >= 2", "post x < result"]), sig(&["pre x < n - 1", "post x < result"]), sig(&["pre x < n"]), sig(&["pre x < n", "post x < result + 1"])] {
            assert_eq!(codes(&base, &n, true), vec!["E9060"], "{n}");
        }
        // 逆向き (pre を緩める・消す、post を足す・強める) は知らせて止めるだけ (E9062)。
        for n in [sig(&["pre x < n + 1", "post x < result"]), sig(&["post x < result"]), sig(&["pre x < n", "post x < result", "post result != 0"]), sig(&["pre x < n", "post x < result - 1"])] {
            assert_eq!(codes(&base, &n, true), vec!["E9062"], "{n}");
        }
        // 契約を足すのは pre の強まり (門)、post だけなら強まり (E9062)。同じなら何もない。
        assert_eq!(codes(h, &sig(&["pre x < n"]), true), vec!["E9060"]);
        assert_eq!(codes(h, &sig(&["post x < result"]), true), vec!["E9062"]);
        assert!(codes(&base, &base, true).is_empty());
        // 契約が変わっても、効果の広がりは見落とさない。
        let wide = base.replace("uses []", "uses [io.display]").replace("pre x < n\n", "");
        assert_eq!(codes(&base, &wide, false), vec!["E9060"]);
    }
}

#[cfg(test)]
mod gate3_tests {
    use super::*;

    fn props(asm: &[&str]) -> Recs {
        let strength = toml::Value::Table([("G1".to_string(), toml::Value::String("前段".into()))].into_iter().collect());
        let mut r = Recs::new();
        r.insert("props".into(), toml::Value::Table([("strength".to_string(), strength), ("assumptions".to_string(), strs(asm.iter().copied()))].into_iter().collect()));
        r
    }

    #[test]
    fn assumptions_gate_only_when_they_grow() {
        let g = stage3_gate("d", &props(&[]), &props(&["extern d.f"]), true);
        assert!(g.len() == 1 && g[0].0 == "E9071" && g[0].1.contains("assumptions increased: extern d.f"), "{:?}", g);
        assert!(stage3_gate("d", &props(&["extern d.f"]), &props(&[]), true).is_empty());
        // 記録に段 3 のキーが無ければ比べない。
        assert!(stage3_gate("d", &Recs::new(), &props(&["extern d.f"]), true).is_empty());
    }
    fn kmod(keys: &[(&str, &str)]) -> crate::kir::Module {
        let text = format!(
            "kir 2\n{}",
            keys.iter().map(|(k, v)| format!("\nfn {k} key={k} uses=[] panics=never stack=- ret=i64\n  b0():\n    %0: i64 = const.i64 {v}\n    ret %0\nend {k}\n")).collect::<String>()
        );
        crate::kir::parse_module(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }

    /// 段 5: 持ち主は定義の FQN で決まり、一覧は X だけを下ろした KIR から作る。全体の本体が違えば格下げ、X が下ろせなければ全部格下げ。
    #[test]
    fn attach_trust_lists_hashes_of_the_dependency_alone() {
        use crate::kverify::trust::{standing, Standing};
        let dir = std::env::temp_dir().join(format!("ksn_attach_trust_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("kasane.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = 1\n\n[dependencies]\n").unwrap();
        std::fs::write(dir.join("src/dep.ksn"), "fn dep.one() -> u32 uses [] panics never pub\n    1u32\nend dep.one\n").unwrap();
        let pkg = crate::project::load_package(&dir).expect("load");
        let _ = std::fs::remove_dir_all(&dir);
        let alone = kmod(&[("dep.one", "1")]);
        let mut m = kmod(&[("dep.one", "1"), ("a.main", "9")]);
        attach_trust(&mut m, &[(&pkg, Some(&alone))]);
        assert_eq!(m.trust.len(), 1);
        assert_eq!(m.owners, vec![("dep.one".to_string(), "dep".to_string())], "a.main は dep の定義でない");
        assert_eq!(standing(&m)["dep.one"], Standing::Trusted);
        assert!(crate::kverify::trust::check(&m).is_empty());
        // 全体の下ろしの本体が X 単独と違えば一覧に無く、格下げ (誤りにはしない)。
        let mut m = kmod(&[("dep.one", "2"), ("a.main", "9")]);
        attach_trust(&mut m, &[(&pkg, Some(&alone))]);
        assert_eq!(standing(&m)["dep.one"], Standing::Demoted);
        // X を下ろせなかった (None) ときは一覧が空で全部格下げ。
        attach_trust(&mut m, &[(&pkg, None)]);
        assert_eq!(m.trust, vec![("dep".to_string(), vec![])]);
        assert_eq!(standing(&m)["dep.one"], Standing::Demoted);
    }
}
