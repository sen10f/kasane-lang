//! `ksn unsafe [--json]`: パッケージと依存の `unsafe` の使用の一覧 (読み出し専用。設計_SendSyncとunsafe.md 第 3 波、H7)。
//! 検査はしない。ソースの行を走査して、レビューの見る場所 (許可モジュール・手動 Send/Sync・unsafe ブロック・extern・生ポインタを持つ型) を並べる。

use crate::project::{Package, Source};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

struct Item {
    kind: &'static str,
    name: String,
    module: String,
    file: String,
    line: usize,
    detail: String,
}

fn quoted(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut inq = false;
    let mut esc = false;
    for ch in s.chars() {
        if inq {
            if esc {
                cur.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                out.push(std::mem::take(&mut cur));
                inq = false;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            inq = true;
        }
    }
    out
}

fn scan(src: &Source, items: &mut Vec<Item>) {
    let file = crate::cli::rel(&src.path);
    let mut ty: Option<(String, usize, bool)> = None;
    for (i, raw) in src.lines.iter().enumerate() {
        let t = raw.trim();
        let line = i + 1;
        if t.starts_with("//") || t.is_empty() {
            continue;
        }
        let mk = |kind: &'static str, name: String, detail: String| Item { kind, name, module: src.module.clone(), file: file.clone(), line, detail };
        if let Some((n, l, found)) = &mut ty {
            if t.starts_with("end ") {
                let _ = (n, l, found);
                ty = None;
                continue;
            }
            if (t.contains("*const ") || t.contains("*mut ")) && !*found {
                *found = true;
                let (n, l) = (n.clone(), *l);
                items.push(Item { kind: "raw_pointer_type", name: n, module: src.module.clone(), file: file.clone(), line: l, detail: t.to_string() });
            }
            continue;
        }
        let head = t.strip_prefix("pub ").unwrap_or(t);
        if let Some(rest) = head.strip_prefix("type ").or_else(|| head.strip_prefix("enum ")) {
            let name: String = rest.chars().take_while(|c| !c.is_whitespace() && *c != '<' && *c != '[').collect();
            ty = Some((name, line, false));
        } else if head.starts_with("impl") && (t.contains("core.marker.Send for ") || t.contains("core.marker.Sync for ")) {
            let tr = if t.contains("core.marker.Send for ") { "Send" } else { "Sync" };
            let target = t.rsplit(" for ").next().unwrap_or("").trim().to_string();
            items.push(mk("manual_impl", target, tr.to_string()));
        } else if head.starts_with("extern ") {
            let name: String = head["extern ".len()..].chars().take_while(|c| *c != '(').collect();
            let link = head.split(" link ").nth(1).map(|l| quoted(l).into_iter().next().unwrap_or_default()).unwrap_or_default();
            items.push(mk("extern", name.trim().to_string(), link));
        } else if t.contains("unsafe \"") {
            let at = t.find("unsafe \"").unwrap_or(0);
            let q = quoted(&t[at..]);
            if q.len() >= 2 {
                items.push(mk("unsafe_block", q[0].clone(), q[1].clone()));
            }
        }
    }
}

fn package_entry(p: &Package, root: bool) -> (String, Value, Vec<String>) {
    let mut mods = crate::project::unsafe_modules(&p.manifest);
    mods.sort();
    let mut items = vec![];
    for s in &p.sources {
        scan(s, &mut items);
    }
    items.sort_by(|a, b| (&a.file, a.line, a.kind).cmp(&(&b.file, b.line, b.kind)));
    let jitems: Vec<Value> = items
        .iter()
        .map(|i| json!({"kind": i.kind, "name": i.name, "module": i.module, "file": i.file, "line": i.line, "detail": i.detail}))
        .collect();
    let mut text = vec![format!("package {} ({})", p.name, if root { "root" } else { "dependency" })];
    text.push(format!("  unsafe modules: {}", if mods.is_empty() { "(none)".to_string() } else { mods.join(", ") }));
    let nat = crate::project::native_libs(&p.manifest);
    let ack = crate::project::native_acknowledged(&p.manifest);
    if !nat.is_empty() {
        text.push(format!("  native libraries (acknowledged: {}):", ack));
        for (k, v) in [("static", &nat.archives), ("dynamic", &nat.dynamic), ("search", &nat.search)] {
            for x in v {
                text.push(format!("    native {} {}", k, x));
            }
        }
    }
    for i in &items {
        let what = match i.kind {
            "manual_impl" => format!("manual impl core.marker.{} for {}", i.detail, i.name),
            "unsafe_block" => format!("unsafe block \"{}\": {}", i.name, i.detail),
            "extern" => format!("extern {} link \"{}\"", i.name, i.detail),
            _ => format!("raw-pointer type {}: {}", i.name, i.detail),
        };
        text.push(format!("  {}:{}: [{}] {}", i.file, i.line, i.module, what));
    }
    let v = json!({"name": p.name, "root": root, "unsafe_modules": mods, "native": {"acknowledged": ack, "static": nat.archives, "dynamic": nat.dynamic, "search": nat.search}, "items": jitems});
    (p.name.clone(), v, text)
}

/// 全権の印 (M1、信頼の変換 1 章・エフェクトの細分化 7.6) のパッケージ 1 つ分。
pub struct Mark {
    pub name: String,
    /// 印の理由 (`unsafe`・`link`・`native`)。空なら印は無い。
    pub why: Vec<&'static str>,
    /// 推移的に依存する全権のパッケージ (自分を除く、名前の順)。
    pub via: Vec<String>,
}

/// 根と依存の全権の印 (根が先、依存は名前の順)。理由は効いている許可: 根は `[unsafe] modules`、依存は根の `[trusted]` の
/// unsafe・link・native の承認が今の面の hash (project::surface_hashes) と一致するもの (cli.rs の unsafe_grants・native_grants と
/// 同じ照らし方)。根は `[native]` が空でなければ native (起動時に C のコードが走りうる)。std・core・alloc は除く。
/// 印は表示 (と後の G1 の門) にだけ使い、check の合否は変えない。
pub fn full_power(root: &Package, deps: &[Package]) -> Vec<Mark> {
    // 人の `[trusted]` に枠 (G3) の承認を足した表で照らす。
    let trusted = crate::policy::trusted(root, deps);
    let why_of = |p: &Package, is_root: bool| -> Vec<&'static str> {
        let mut w = vec![];
        if matches!(p.name.as_str(), "std" | "core" | "alloc") {
            return w;
        }
        if !crate::project::unsafe_modules(&p.manifest).is_empty() {
            if is_root {
                w.push("unsafe");
            } else if let Ok(cur) = crate::project::surface_hashes(p) {
                // link は unsafe を前提にする (unsafe の承認が無ければ extern ごと E5001 で、link の許可は効いていない)。
                for k in ["unsafe", "link"] {
                    if (k == "unsafe" || w.contains(&"unsafe")) && matches!((trusted.get(&p.name).and_then(|t| t.get(k)), cur.get(k)), (Some(Some(h)), Some(c)) if h == c) {
                        w.push(k);
                    }
                }
            }
        }
        if !crate::project::native_libs(&p.manifest).is_empty() {
            let approved = || crate::project::surface_hashes(p).ok().and_then(|cur| cur.get("native").cloned()).is_some_and(|c| matches!(trusted.get(&p.name).and_then(|t| t.get("native")), Some(Some(h)) if *h == c));
            if is_root || approved() {
                w.push("native");
            }
        }
        w
    };
    let mut ds: Vec<&Package> = deps.iter().collect();
    ds.sort_by(|a, b| a.name.cmp(&b.name));
    let all: Vec<(&Package, Vec<&'static str>)> = std::iter::once((root, why_of(root, true))).chain(ds.into_iter().map(|d| (d, why_of(d, false)))).collect();
    let direct = |p: &Package| -> Vec<String> { p.manifest.get("dependencies").and_then(|d| d.as_table()).map(|t| t.keys().cloned().collect()).unwrap_or_default() };
    all.iter()
        .map(|(p, why)| {
            // 依存のグラフを推移的にたどる (菱形・循環は seen で止める)。
            let mut seen: std::collections::BTreeSet<String> = Default::default();
            let mut stack = direct(p);
            while let Some(n) = stack.pop() {
                if n != p.name && seen.insert(n.clone()) {
                    if let Some((q, _)) = all.iter().find(|(q, _)| q.name == n) {
                        stack.extend(direct(q));
                    }
                }
            }
            let via = seen.into_iter().filter(|n| all.iter().any(|(q, w)| q.name == *n && !w.is_empty())).collect();
            Mark { name: p.name.clone(), why: why.clone(), via }
        })
        .collect()
}

/// `ksn check` の全権の印の要約の 1 行 (印も経由も無ければ `None`)。JSON は `full_power`・`via_full_power` の 1 行。
pub fn summary(marks: &[Mark], as_json: bool) -> Option<String> {
    let fp: Vec<&Mark> = marks.iter().filter(|m| !m.why.is_empty()).collect();
    let via: Vec<&Mark> = marks.iter().filter(|m| !m.via.is_empty()).collect();
    if fp.is_empty() {
        return None;
    }
    Some(if as_json {
        let fp: Vec<Value> = fp.iter().map(|m| json!({"name": m.name, "why": m.why})).collect();
        let via: Vec<Value> = via.iter().map(|m| json!({"name": m.name, "via": m.via})).collect();
        json!({"full_power": fp, "via_full_power": via}).to_string()
    } else {
        let fp: Vec<String> = fp.iter().map(|m| format!("{} [{}]", m.name, m.why.join(", "))).collect();
        let via: Vec<String> = via.iter().map(|m| format!("{} via {}", m.name, m.via.join(", "))).collect();
        let via = if via.is_empty() { String::new() } else { format!("; via full power: {}", via.join("; ")) };
        format!("note: full power (can do anything; its effects are declared, not verified): {}{}", fp.join("; "), via)
    })
}

/// 関数単位の全権の印 (EF11、stage2-steps.md の 0.2 の 2・細分化 7.6)。
pub struct FnMark {
    pub fqn: String,
    /// 定義を持つパッケージ。
    pub pkg: String,
    /// 推移的に呼ぶ全権のパッケージ (自分のパッケージを除く。申告の印)。
    pub via: Vec<String>,
    /// process.spawn の葉に届く (他のプログラムを起動できるので全権)。
    pub spawn: bool,
    /// KIR に無く (インスタンスの無い総称・下ろせない関数)、TAST の解決で数えた (宣言、検算なし)。
    pub declared: bool,
}

/// 呼び出し図で印を推移させる。図は KIR (下ろした関数。`Call`・`FnPtr`・`FnAddr` の辺) を正とし、KIR に無い関数だけ
/// TAST の辺 (`tast`、leaves_v2::graph_take) で補う。process.spawn の種は、版 2 の命令の表 (effects::op_rule) で
/// process.spawn を要る命令を持つ関数と、版 2 の行 (leaves_v2.toml) が process.spawn を持つ標準ライブラリの関数。
/// `pkg_of` は利用者の定義の名前 → パッケージ、`full` は全権の印のあるパッケージ。返すのは印のある利用者の関数 (名前の順)。
pub fn fn_marks(kir: Option<&crate::kir::Module>, tast: &HashMap<String, BTreeSet<String>>, pkg_of: &HashMap<String, String>, full: &BTreeSet<String>) -> Vec<FnMark> {
    use crate::kir::Op;
    let mut edges: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    if let Some(m) = kir {
        let fqn_of: HashMap<&str, &str> = m.funcs.iter().map(|f| (f.key.as_str(), f.fqn.as_str())).collect();
        for f in &m.funcs {
            let e = edges.entry(f.fqn.clone()).or_default();
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                match &i.op {
                    Op::Call { callee, .. } | Op::FnPtr { callee } | Op::FnAddr { callee } => {
                        e.insert(fqn_of.get(callee.as_str()).copied().unwrap_or(callee.as_str()).to_string());
                    }
                    op if crate::effects::op_rule(op, 2).is_some_and(|(need, _)| need.contains(&"process.spawn")) => {
                        seeds.insert(f.fqn.clone());
                    }
                    _ => {}
                }
            }
        }
    }
    let in_kir: BTreeSet<String> = edges.keys().cloned().collect();
    for (k, v) in tast {
        if !in_kir.contains(k) {
            edges.insert(k.clone(), v.clone());
        }
    }
    for v in edges.values() {
        seeds.extend(v.iter().filter(|c| crate::leaves_v2::row_spawns(c)).cloned());
    }
    // 逆向きの辺で種から呼び出し元へ広げる。
    let mut rev: HashMap<&str, Vec<&str>> = HashMap::new();
    for (k, v) in &edges {
        for c in v {
            rev.entry(c.as_str()).or_default().push(k.as_str());
        }
    }
    let reach = |start: Vec<&str>| -> BTreeSet<String> {
        let mut seen: BTreeSet<String> = start.iter().map(|s| s.to_string()).collect();
        let mut stack = start;
        while let Some(n) = stack.pop() {
            for &c in rev.get(n).map_or(&[][..], |v| v.as_slice()) {
                if seen.insert(c.to_string()) {
                    stack.push(c);
                }
            }
        }
        seen
    };
    let spawn = reach(seeds.iter().map(String::as_str).collect());
    let via: Vec<(&String, BTreeSet<String>)> = full.iter().map(|x| (x, reach(pkg_of.iter().filter(|(_, p)| *p == x).map(|(f, _)| f.as_str()).collect()))).collect();
    let mut out: Vec<FnMark> = pkg_of
        .iter()
        .filter(|(f, _)| edges.contains_key(f.as_str()))
        .map(|(f, p)| FnMark {
            fqn: f.clone(),
            pkg: p.clone(),
            via: via.iter().filter(|(x, r)| *x != p && r.contains(f)).map(|(x, _)| x.to_string()).collect(),
            spawn: spawn.contains(f),
            declared: !in_kir.contains(f),
        })
        .filter(|m| m.spawn || !m.via.is_empty())
        .collect();
    out.sort_by(|a, b| a.fqn.cmp(&b.fqn));
    out
}

/// 関数単位の印の表示 (`note:` の行。符号を持たない)。JSON は `fn_full_power` の 1 行。
pub fn fn_summary(marks: &[FnMark], as_json: bool) -> Vec<String> {
    if marks.is_empty() {
        return vec![];
    }
    if as_json {
        let v: Vec<Value> = marks.iter().map(|m| json!({"fqn": m.fqn, "package": m.pkg, "spawn": m.spawn, "via": m.via, "declared": m.declared})).collect();
        return vec![json!({"fn_full_power": v}).to_string()];
    }
    let tag = |m: &FnMark| if m.declared { " (declared, not verified)" } else { "" };
    let mut out = vec![];
    let sp: Vec<String> = marks.iter().filter(|m| m.spawn).map(|m| format!("{}{}", m.fqn, tag(m))).collect();
    if !sp.is_empty() {
        out.push(format!("note: full power through process.spawn (it can start any program): {}", sp.join(", ")));
    }
    let via: Vec<String> = marks.iter().filter(|m| !m.via.is_empty()).map(|m| format!("{} via {}{}", m.fqn, m.via.join(", "), tag(m))).collect();
    if !via.is_empty() {
        out.push(format!("note: functions that reach full-power dependencies (their effects are declared, not verified): {}", via.join("; ")));
    }
    out
}

pub fn report(root: &Package, deps: &[Package], as_json: bool) -> i32 {
    let marks = full_power(root, deps);
    let mut entries = vec![package_entry(root, true)];
    let mut ds: Vec<_> = deps.iter().map(|d| package_entry(d, false)).collect();
    ds.sort_by(|a, b| a.0.cmp(&b.0));
    entries.extend(ds);
    // 全権の印 (M1) を各パッケージに添える (marks も根が先・依存は名前の順)。
    for (e, m) in entries.iter_mut().zip(&marks) {
        e.1["full_power"] = json!(m.why);
        e.1["via_full_power"] = json!(m.via);
        let fp = if m.why.is_empty() { "no".to_string() } else { format!("yes ({})", m.why.join(", ")) };
        let via = if m.via.is_empty() { String::new() } else { format!("; via full power: {}", m.via.join(", ")) };
        e.2.insert(1, format!("  full power: {}{}", fp, via));
    }
    if as_json {
        let pk: Vec<Value> = entries.iter().map(|e| e.1.clone()).collect();
        println!("{}", serde_json::to_string_pretty(&json!({"packages": pk})).unwrap_or_default());
    } else {
        for e in &entries {
            for l in &e.2 {
                println!("{}", l);
            }
        }
    }
    0
}
