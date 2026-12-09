//! `derive [Variants]` (設計_改修計画 C4・TYP-8): ペイロードの無い列挙型の「全列挙子・個数・番号」を Kasane のソースに展開する。
//!
//! 展開は `derive_json` と同じ道 (文面を作り、`Program` の組み立てで型の定義のあとに足す)。作るもの:
//! - `impl core.enums.Variants for T` と、そのトレイトのメソッド `T.ordinal(self: &T) -> usize` (宣言の順の番号。0 始まり)
//! - `T.count() -> usize` (列挙子の数)
//! - `T.nth(i: usize) -> Option<T>` (全列挙子を宣言の順に 1 つずつ。範囲外は `None`。配列は関数の値として返せないので、列挙は番号で引く)
//!
//! 列挙子を足すと `ordinal` と `nth` の `match` も自動で増える。値を列挙子ごとに持つ表 `std.variant_map.VariantMap` は
//! `nth` で全列挙子を数え上げ、この番号で引く。

use crate::program::{Def, Program};

fn is_pub(d: &Def) -> bool {
    d.header.trim_end().ends_with(" pub")
}

/// 展開できない理由 (空なら展開できる)。
pub(crate) fn problems(d: &Def) -> Vec<String> {
    let mut out = vec![];
    if d.kw != "enum" {
        out.push("only an enum can derive Variants".to_string());
    } else {
        if d.generics.iter().any(|g| g.0 == "type" || g.0 == "const") {
            out.push("an enum with type parameters cannot derive Variants".to_string());
        }
        if d.variants.is_empty() {
            out.push("an enum without variants has no value to list".to_string());
        }
        for (vn, tys) in &d.variants {
            if !tys.is_empty() {
                out.push(format!("the variant `{}` carries data: only an enum whose variants all carry none can derive Variants", vn));
            }
        }
    }
    out
}

fn text_for(d: &Def) -> String {
    let n = &d.name;
    let vis = if is_pub(d) { " pub" } else { "" };
    let k = d.variants.len();
    let mut s = format!("impl core.enums.Variants for {n}\n");
    s += &format!("fn {n}.ordinal(self: &{n}) -> usize uses [] panics never impls core.enums.Variants\n    match self {{\n");
    for (i, (vn, _)) in d.variants.iter().enumerate() {
        s += &format!("        {n}.{vn} => {i}usize\n");
    }
    s += &format!("    }}\nend {n}.ordinal\n\n");
    s += &format!("fn {n}.count() -> usize uses [] panics never{vis}\n    {k}usize\nend {n}.count\n\n");
    s += &format!("fn {n}.nth(index: usize) -> Option<{n}> uses [] panics never{vis}\n    match index {{\n");
    for (i, (vn, _)) in d.variants.iter().enumerate() {
        s += &format!("        {i}usize => Some({n}.{vn})\n");
    }
    s += &format!("        _ => None\n    }}\nend {n}.nth\n");
    s
}

/// `p.defs[from..]` のうち `derive [Variants]` を持つ列挙型について、生成した定義を `p` に足す (`user` の型からのものは `user` にも)。
pub(crate) fn expand(p: &mut Program, from: usize, user: &mut Vec<usize>) {
    let n = p.defs.len();
    let mut made: Vec<(bool, Vec<Def>)> = vec![];
    for i in from..n {
        let d = &p.defs[i];
        if d.kw != "enum" || !d.derive.iter().any(|x| x == "Variants") || !problems(d).is_empty() {
            continue;
        }
        let padded = format!("{}{}", "\n".repeat(d.line.saturating_sub(1)), text_for(d));
        match crate::program::load_file(&d.file, &d.module, &padded) {
            Ok(defs) => made.push((user.contains(&i), defs)),
            Err(e) => eprintln!("ksn: internal: cannot parse the code derived for {}: {}", d.name, e),
        }
    }
    for (is_user, defs) in made {
        for mut def in defs {
            def.end_line = def.end_line.max(def.line);
            if is_user {
                user.push(p.defs.len());
            }
            p.add_def(def);
        }
    }
}
