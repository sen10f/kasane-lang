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
                let ch = effect_change(ov, nv);
                let what: String;
                let code = match &ch {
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
pub fn render_api(api: &Api, uns: &[String], nat: &[String], row: Option<&toml::Value>, terms: &Terms) -> Vec<String> {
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
    for (f, s) in api {
        l.push("[[package.api]]".into());
        l.push(format!("fqn = {}", q(f)));
        l.push(format!("sig = {}", q(s)));
        if let Some(t) = terms.get(f) {
            l.push(format!("term = {}", q(t)));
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
    }
}
