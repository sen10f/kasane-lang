//! 契約の実行時の確かめ (設計_証明の導入 2.4。意味は debug と release で同じ)。
//!
//! `panics may` の関数の `pre` は呼ばれた側の入口で、`post` は return の直前に確かめる (違反は決まった形の panic)。
//! 述語は字面から作る関数 `<名>__pre` / `<名>__post` にし (引数に現れたものだけを受ける。値は i128 に広げて数学上の整数で比べる)、
//! 本体の前後へ呼びを足す。`post` があるときは元の本体を `<名>__body` に移し、`return` を含むあらゆる出口を通す。
//! `panics never` の関数は panic できないので確かめを足さない (呼ぶ側が示す。`tast_rules/contract_call.rs`)。

use std::collections::{BTreeSet, HashMap};

use crate::contract::{Atom, Term};
use crate::parser::V;
use crate::program::Def;

/// ヘッダの引数並びを (名前, 型の文面) に分ける。括弧と山括弧の入れ子を見て最上位の `,` で切る。
pub fn header_params(header: &str) -> Vec<(String, String)> {
    let Some(open) = header.find('(') else { return vec![] };
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut parts = vec![];
    for c in header[open + 1..].chars() {
        match c {
            '(' | '[' | '<' => depth += 1,
            ')' if depth == 0 => break,
            ')' | ']' | '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    parts
        .into_iter()
        .filter_map(|p| {
            let (n, t) = p.split_once(':')?;
            Some((n.trim().to_string(), t.trim().to_string()))
        })
        .collect()
}

/// ヘッダの戻り値の型の文面。
pub fn header_ret(header: &str) -> String {
    let Some(i) = header.find(") -> ") else { return "()".to_string() };
    let rest = &header[i + 5..];
    let mut end = rest.len();
    for kw in [" uses ", " const", " panics ", " stack ", " depth ", " heap ", " impls ", " pub"] {
        if let Some(k) = rest.find(kw) {
            end = end.min(k);
        }
    }
    rest[..end].trim().to_string()
}

fn conv(a: &Atom, tys: &HashMap<String, String>, ret: &str) -> String {
    match a {
        Atom::Param(n) => format!("i128.from_{}({})", tys[n], n),
        Atom::Len(n) => format!("i128.from_usize({n}.len())"),
        Atom::Result => format!("i128.from_{ret}(result)"),
        Atom::ResultLen => unreachable!("result.len() は契約の読み込みで拒む"),
    }
}

fn pred_expr(ts: &[Term], tys: &HashMap<String, String>, ret: &str) -> String {
    ts.iter()
        .map(|t| {
            let l = conv(&t.lhs, tys, ret);
            let r = match &t.rhs {
                None => format!("{}i128", t.k),
                Some(a) => {
                    let b = conv(a, tys, ret);
                    match t.k {
                        0 => b,
                        k if k > 0 => format!("(core.num.Wrapping.new({b}) + core.num.Wrapping.new({k}i128)).get()"),
                        k => format!("(core.num.Wrapping.new({b}) - core.num.Wrapping.new({}i128)).get()", -k),
                    }
                }
            };
            format!("{l} {} {r}", t.op)
        })
        .collect::<Vec<_>>()
        .join(" && ")
}

pub fn atoms_of(ts: &[Term]) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    for t in ts {
        for a in [Some(&t.lhs), t.rhs.as_ref()].into_iter().flatten() {
            if let Atom::Param(n) | Atom::Len(n) = a {
                s.insert(n.clone());
            }
        }
    }
    s
}

fn lit(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 契約を持つ `panics may` の関数 `d` の本体を書き換え、足す定義 (述語・移した本体) を返す。契約が無い・`panics never` なら何もしない。
pub fn expand(d: &mut Def) -> Vec<Def> {
    if d.kw != "fn" || (d.pre.is_empty() && d.post.is_empty()) || d.body.is_none() {
        return vec![];
    }
    // `panics never` の関数は panic できないので本体に確かめを足さない: `pre` の述語だけ作り、呼ぶ側が使う (`kir_lower.rs` の `call_def`)。
    if d.panics.as_deref() == Some("never") {
        if d.pre.is_empty() {
            return vec![];
        }
        let params = header_params(&d.header);
        let tys: HashMap<String, String> = params.iter().cloned().collect();
        let ps: Vec<(String, String)> = params.iter().filter(|(p, _)| atoms_of(&d.pre).contains(p)).cloned().collect();
        let decl = ps.iter().map(|(p, t)| format!("{p}: {t}")).collect::<Vec<_>>().join(", ");
        let n = &d.name;
        let src = format!("fn {n}__pre({decl}) -> bool uses [] panics never\n    {}\nend {n}__pre\n", pred_expr(&d.pre, &tys, &header_ret(&d.header)));
        let mut fs = crate::program::load_file_all(&d.file, &d.module, &src).expect("契約の述語は必ず読める");
        for f in fs.iter_mut() {
            f.line = 0;
            f.end_line = 0;
        }
        return fs;
    }
    if d.panics.as_deref() != Some("may") {
        return vec![];
    }
    let params = header_params(&d.header);
    let ret = header_ret(&d.header);
    let n = d.name.clone();
    let tys: HashMap<String, String> = params.iter().cloned().collect();
    let sel = |names: &BTreeSet<String>| -> Vec<(String, String)> { params.iter().filter(|(p, _)| names.contains(p)).cloned().collect() };
    let mut src = String::new();
    let mut call_pre = String::new();
    let mut call_post = String::new();
    if !d.pre.is_empty() {
        let ps = sel(&atoms_of(&d.pre));
        let decl = ps.iter().map(|(p, t)| format!("{p}: {t}")).collect::<Vec<_>>().join(", ");
        let args = ps.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>().join(", ");
        src += &format!("fn {n}__pre({decl}) -> bool uses [] panics never\n    {}\nend {n}__pre\n\n", pred_expr(&d.pre, &tys, &ret));
        let why = d.pre.iter().map(|t| t.text()).collect::<Vec<_>>().join(" && ");
        call_pre = format!("    if !{n}__pre({args}) {{\n        core.panic.panic(\"pre violated in {n}: {}\")\n    }}\n", lit(&why));
    }
    if !d.post.is_empty() {
        let ps = sel(&atoms_of(&d.post));
        let mut decl: Vec<String> = ps.iter().map(|(p, t)| format!("{p}: {t}")).collect();
        let mut args: Vec<String> = ps.iter().map(|(p, _)| p.clone()).collect();
        decl.push(format!("result: {ret}"));
        args.push("result__".to_string());
        src += &format!("fn {n}__post({}) -> bool uses [] panics never\n    {}\nend {n}__post\n\n", decl.join(", "), pred_expr(&d.post, &tys, &ret));
        let why = d.post.iter().map(|t| t.text()).collect::<Vec<_>>().join(" && ");
        call_post = format!("    if !{n}__post({}) {{\n        core.panic.panic(\"post violated in {n}: {}\")\n    }}\n", args.join(", "), lit(&why));
    }
    let all_args = params.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>().join(", ");
    let mut extra = vec![];
    if d.post.is_empty() {
        // 本体の前に確かめを足すだけ。
        src += &format!("fn {n}() -> bool uses [] panics may\n{call_pre}end {n}\n");
        let mut fs = crate::program::load_file_all(&d.file, &d.module, &src).expect("契約の述語は必ず読める");
        let w = fs.pop().expect("入口の確かめ");
        let (Some(V::Node(_, mut head, ..)), Some(V::Node(nm, orig, l, i))) = (w.body.clone(), d.body.clone()) else { return vec![] };
        let V::L(mut stmts) = head.remove(0) else { return vec![] };
        let V::L(rest) = orig[0].clone() else { return vec![] };
        stmts.extend(rest);
        let mut nb = V::Node(nm, vec![V::L(stmts)], l, i);
        crate::parser::number_nodes(&mut nb, &mut 0);
        d.body = Some(nb);
        extra.extend(fs);
    } else {
        // 本体を `<名>__body` に移し、入口と出口の確かめを足した本体を作る。
        src += &format!(
            "fn {n}({}) -> {ret} uses [] panics may\n{call_pre}    let result__ = {n}__body({all_args})\n{call_post}    result__\nend {n}\n",
            params.iter().map(|(p, t)| format!("{p}: {t}")).collect::<Vec<_>>().join(", ")
        );
        let mut fs = crate::program::load_file_all(&d.file, &d.module, &src).expect("契約の述語は必ず読める");
        let w = fs.pop().expect("入口と出口の確かめ");
        let mut b = d.clone();
        b.name = format!("{n}__body");
        b.pre.clear();
        b.post.clear();
        b.panics = None;
        b.uses.clear();
        b.inferred = true;
        b.header = b.header.replacen(&format!("fn {n}("), &format!("fn {n}__body("), 1);
        d.body = w.body;
        extra.extend(fs);
        extra.push(b);
    }
    for f in extra.iter_mut() {
        f.line = 0;
        f.end_line = 0;
    }
    extra
}
