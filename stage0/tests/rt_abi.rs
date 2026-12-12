//! C ランタイム (`kir_rt.c`・`sysrt.c`) の公開関数の表 (`ksn_verify::kir_axioms::RT_ABI`) の照合 (設計_改修計画.md 段 5 の F7)。
//! 表の各行は、C の定義 (名前・戻り値・引数の型) と、kir_llvm が出す `declare` の両方に一致し、kir_llvm の `call` の戻り値の型も表と同じ。
//! kir_llvm が表に無い C の関数を宣言する (`ksn_` で始まる名前の `declare`) と落ちる。

use ksn_verify::kir_axioms::RT_ABI;
use std::collections::BTreeSet;

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{}/src/{}", env!("CARGO_MANIFEST_DIR"), rel)).unwrap()
}

/// C の型 (名前つき・名前なし) を表の型の名前にする。分からない型はそのまま返す (表と食い違って落ちる)。
fn cty(s: &str, named: bool) -> String {
    if s.contains('*') {
        return "ptr".into();
    }
    let mut t: Vec<&str> = s.split_whitespace().filter(|w| *w != "const" && *w != "extern").collect();
    let words = ["unsigned", "signed", "long", "int", "short", "char"];
    if named && t.len() >= 2 && !words.contains(t.last().unwrap()) {
        t.pop();
    }
    match t.join(" ").as_str() {
        "int" | "i32" | "uint32_t" | "unsigned" | "unsigned int" => "i32".into(),
        "long long" | "unsigned long long" | "i64" | "u64" | "uint64_t" | "int64_t" => "i64".into(),
        "size_t" | "ptrdiff_t" | "ssize_t" => "sz".into(),
        o => o.to_string(),
    }
}

/// `src` の中の `name(` の定義 (行頭から始まり、`)` の次が `{`) の (戻り値, 引数) の全部。`static` の定義は落とす (リンクできない)。
fn c_defs(src: &str, name: &str) -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    let pat = format!("{name}(");
    for (at, _) in src.match_indices(&pat) {
        let ls = src[..at].rfind('\n').map_or(0, |i| i + 1);
        let pre = &src[ls..at];
        if pre.is_empty() || pre.starts_with([' ', '\t', '#', '/', '*']) || pre.contains(['(', '=', ';', ',']) || !pre.ends_with([' ', '*']) {
            continue;
        }
        let rest = &src[at + pat.len()..];
        let Some(end) = rest.find(')') else { continue };
        if !rest[end + 1..].trim_start().starts_with('{') {
            continue;
        }
        assert!(!pre.starts_with("static"), "{name}: static で定義されている (公開関数ではない)");
        let args = rest[..end].trim();
        let ps = if args == "void" || args.is_empty() { vec![] } else { args.split(',').map(|a| cty(a.trim(), true)).collect() };
        out.push((cty(pre, false), ps));
    }
    out
}

fn llvm_ty(t: &str) -> String {
    let t = t.trim();
    if t.ends_with('*') {
        "ptr".into()
    } else if t == "{}" || t == "{sz}" {
        "sz".into()
    } else {
        t.to_string()
    }
}

#[test]
fn table_matches_c_definitions() {
    let src = read("kir_rt.c") + &read("sysrt.c");
    let mut bad = vec![];
    for (name, ret, ps) in RT_ABI {
        let defs = c_defs(&src, name);
        if defs.is_empty() {
            bad.push(format!("{name}: C の定義が無い"));
        }
        let want = (ret.to_string(), ps.iter().map(|p| p.to_string()).collect::<Vec<_>>());
        for d in defs.iter().filter(|d| **d != want) {
            bad.push(format!("{name}: 表 {want:?} と C の定義 {d:?} が違う"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn table_matches_kir_llvm_declares_and_calls() {
    let src = read("kir_llvm.rs");
    let mut declared = BTreeSet::new();
    let mut bad = vec![];
    for (at, _) in src.match_indices("declare ") {
        let rest = &src[at + 8..];
        let Some(sp) = rest.find(" @") else { continue };
        let Some(open) = rest.find('(') else { continue };
        if sp > 12 || open < sp {
            continue;
        }
        let name = &rest[sp + 2..open];
        if !name.starts_with("ksn_") || name.contains([' ', '"']) {
            continue;
        }
        let Some(close) = rest[open..].find(')') else { continue };
        let args = rest[open + 1..open + close].trim();
        let ps: Vec<String> = if args.is_empty() { vec![] } else { args.split(',').map(llvm_ty).collect() };
        let ret = llvm_ty(&rest[..sp]);
        match RT_ABI.iter().find(|r| r.0 == name) {
            None => bad.push(format!("{name}: kir_llvm が宣言しているが表に無い")),
            Some((_, r, p)) if *r != ret || p.iter().map(|x| x.to_string()).collect::<Vec<_>>() != ps => bad.push(format!("{name}: 表 {r} {p:?} と kir_llvm の宣言 {ret} {ps:?} が違う")),
            Some(_) => {
                declared.insert(name.to_string());
            }
        }
    }
    for (name, _, _) in RT_ABI {
        if !declared.contains(*name) {
            bad.push(format!("{name}: 表にあるが kir_llvm が宣言していない"));
        }
    }
    // `call <戻り値> @ksn_...(`: 戻り値の型が表と同じ (型が式の置き換え `{}` のものは見ない)。
    for (at, _) in src.match_indices("call ") {
        let rest = &src[at + 5..];
        let Some(sp) = rest.find(" @ksn_") else { continue };
        if sp > 8 {
            continue;
        }
        let name: String = rest[sp + 2..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let ret = llvm_ty(&rest[..sp]);
        if ret == "sz" || ret.starts_with('{') {
            continue;
        }
        if let Some((_, r, _)) = RT_ABI.iter().find(|r| r.0 == name) {
            if *r != ret {
                bad.push(format!("{name}: 表の戻り値 {r} と kir_llvm の call の戻り値 {ret} が違う"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
