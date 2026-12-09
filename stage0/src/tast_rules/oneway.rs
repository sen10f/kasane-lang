//! 規則 O: 書き方は 1 通り (設計_書き方は1通り.md 12 章、2026-11-21 の決定)。TAST の型と呼び出し先だけで決める。
//! - E2055: `Option` / `Result` の判定メソッド (`is_some` `is_none` `is_ok` `is_err`) は `式 is Some(_)` 等と書く。
//! - E2055: `Option` と `None` の比較 `x == None` / `x != None` は `x is Some(_)` と書く。
//! - E2057: `core.panic.todo()`・`core.panic.unreachable()` は廃止。`core.panic.panic("..")` と書く。
//! - E2058: `sort_unstable` / `sort_unstable_by` は廃止。`sort` / `sort_by` と書く。
//! - E2059: `core.check.is_true(a == b)` は `core.check.eq(a, b)` と書く。
//! - E2076: `Option` / `Result` のコンビネータ (`map` `and_then` `unwrap_or` `ok_or` `map_err`) は `match` / `if let` と書く (段 3 B4)。
//! - E2077: `core.iter` の `map` `filter` `enumerate` `take` `fold` `count` は `for` と書く (段 3 B4)。
//! - E2078: `let _名前 = e` は `let _ = e` と書く (段 3 B4)。

use crate::check::Diag;
use crate::program::Program;
use crate::tast::*;
use crate::types::Ty;
use std::collections::HashMap;

/// 診断の位置。`col` は `::<` の 1 始まりの列 (E2067 の修正対象を特定する)。0 は「列不明」。
fn diag(p: &Program, di: usize, line: usize, col: usize, code: &str, msg: String) -> Diag {
    Diag { file: p.defs[di].file.clone(), code: code.into(), fqn: p.defs[di].name.clone(), line, col, msg }
}

/// ソースの `line` 行目にある `nth` 番目の `::<` の列 (1 始まり) を返す。見つからなければ 0。
fn nth_turbofish_col(file: &str, line: usize, nth: usize) -> usize {
    let Ok(src) = std::fs::read_to_string(file) else { return 0 };
    let Some(l) = src.split('\n').nth(line.wrapping_sub(1)) else { return 0 };
    let mut count = 0usize;
    let mut start = 0;
    while let Some(at) = l[start..].find("::<") {
        count += 1;
        if count == nth {
            return l[..start + at].chars().count() + 1;
        }
        start += at + 2;
    }
    0
}

fn is_named(t: &Ty, names: &[&str]) -> bool {
    matches!(t.strip(), Ty::Named(n, _, _) if names.contains(&n.as_str()))
}

/// 値の型が `Copy` に近い基本型 (整数・浮動小数・真偽・文字)。`is` や `core.check.eq` は値を取るので、移動しない型だけを直す。
fn scalar(t: &Ty) -> bool {
    matches!(t.strip(), Ty::Prim(_))
}

fn path_is(e: &TExpr, want: &[&str]) -> bool {
    matches!(&e.kind, TKind::Path(p) if p.iter().map(String::as_str).eq(want.iter().copied()))
}

fn is_none_path(e: &TExpr) -> bool {
    path_is(e, &["None"]) || path_is(e, &["core", "option", "None"])
}

/// 整数リテラル `<値>` の値 (接尾辞付きでも可)。`Lit` の文字列は `int:<値>:<接尾辞>` 形。
fn int_lit(e: &TExpr) -> Option<u128> {
    let TKind::Lit(s) = &e.kind else { return None };
    let mut it = s.split(':');
    if it.next()? != "int" {
        return None;
    }
    it.next()?.replace('_', "").parse().ok()
}

fn is_int(t: &Ty) -> bool {
    matches!(t.strip(), Ty::Prim(n) if matches!(n.as_str(), "u8" | "u16" | "u32" | "u64" | "usize" | "i8" | "i16" | "i32" | "i64" | "isize"))
}

/// 型引数を単語として含むか (`V` の `dump` の文字列で見る)。
fn mentions(dump: &str, name: &str) -> bool {
    let b = dump.as_bytes();
    let n = name.len();
    let mut i = 0;
    while let Some(k) = dump[i..].find(name) {
        let at = i + k;
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = at + n >= b.len() || !(b[at + n].is_ascii_alphanumeric() || b[at + n] == b'_');
        if before && after {
            return true;
        }
        i = at + n;
    }
    false
}

/// 引数の式の型が、その場の注釈や他の式の推論に頼らず決まっている (整数・小数・文字列のリテラル、単純な名前、それらの `&` `&mut`)。
fn closed_arg(e: &TExpr) -> bool {
    match &e.kind {
        TKind::Lit(_) => true,
        TKind::Path(p) => p.len() == 1 && p[0] != "None",
        TKind::Unary { op, operand } if op == "&" || op == "&mut" => closed_arg(operand),
        _ => false,
    }
}

fn is_int128(t: &Ty) -> bool {
    is_int(t) || matches!(t.strip(), Ty::Prim(n) if n == "u128" || n == "i128")
}

fn flip(op: &str) -> &'static str {
    match op {
        "<" => ">=",
        "<=" => ">",
        ">" => "<=",
        _ => "<",
    }
}


/// メソッド形の呼び出しの分解: 受け手 (名前の経路 `x.f` か、式)・メソッド名・引数。`x.m(..)` は経路 `x.m` を呼ぶ `Call`、
/// 式の受け手 (`a.m().n()`) は `MCall` で表される。
enum Recv<'a> {
    Key(String),
    Inner(&'a TExpr),
}

fn parts<'a>(e: &'a TExpr) -> Option<(Recv<'a>, &'a str, &'a [TExpr])> {
    match &e.kind {
        TKind::MCall { recv, name, args } => Some((Recv::Inner(recv), name.as_str(), args.as_slice())),
        TKind::Call { callee, args } => {
            let TKind::Path(p) = &callee.kind else { return None };
            if p.len() < 2 || matches!(p[0].as_str(), "core" | "std" | "alloc") || is_int128(&Ty::Prim(p[0].clone())) {
                return None;
            }
            if !matches!(callee.ty.strip(), Ty::Prim(_)) {
                return None;
            }
            Some((Recv::Key(p[..p.len() - 1].join(".")), p[p.len() - 1].as_str(), args.as_slice()))
        }
        _ => None,
    }
}

fn recv_key(r: &Recv) -> Option<String> {
    match r {
        Recv::Key(k) => Some(k.clone()),
        Recv::Inner(x) => path_key(x),
    }
}

fn path_key(e: &TExpr) -> Option<String> {
    match &e.kind {
        TKind::Path(p) if !p.is_empty() && p[0] != "None" => Some(p.join(".")),
        _ => None,
    }
}

fn lit_text(e: &TExpr) -> Option<&str> {
    match &e.kind {
        TKind::Lit(s) if s.starts_with("int:") => Some(s.as_str()),
        _ => None,
    }
}

fn is_max_path(e: &TExpr, t: &Ty) -> bool {
    match (&e.kind, t.strip()) {
        (TKind::Path(p), Ty::Prim(n)) => p.len() == 4 && p[0] == "core" && p[1] == "num" && &p[2] == n && p[3] == "MAX" && matches!(n.as_str(), "u8" | "u16" | "u32" | "u64" | "u128"),
        _ => false,
    }
}

fn all_ones(t: &Ty, v: u128) -> bool {
    match t.strip() {
        Ty::Prim(n) => match n.as_str() {
            "u8" => v == u8::MAX as u128,
            "u16" => v == u16::MAX as u128,
            "u32" => v == u32::MAX as u128,
            "u64" => v == u64::MAX as u128,
            "u128" => v == u128::MAX,
            _ => false,
        },
        _ => false,
    }
}

/// 何も変えない・定数になる整数の式 (E2062)。メッセージの先頭の `[タグ]` が `ksn fix` の書き換えの種類。
fn identity(e: &TExpr) -> Option<String> {
    if !is_int128(&e.ty) && !matches!(&e.kind, TKind::Binary { .. }) {
        return None;
    }
    if let TKind::Binary { op, lhs, rhs } = &e.kind {
        let int = is_int128(&lhs.ty) && is_int128(&rhs.ty);
        if !int {
            return None;
        }
        let zero = |x: &TExpr| int_lit(x) == Some(0);
        match op.as_str() {
            "|" | "^" if zero(rhs) || zero(lhs) => return Some(format!("[bit0] `x {op} 0` changes nothing: write `x`")),
            "&" if int_lit(rhs).map_or(false, |v| all_ones(&lhs.ty, v)) || int_lit(lhs).map_or(false, |v| all_ones(&rhs.ty, v)) || is_max_path(rhs, &lhs.ty) || is_max_path(lhs, &rhs.ty) => {
                return Some("[ones] `x & <all ones>` changes nothing: write `x`".into())
            }
            "==" | "!=" => {
                if let (Some(a), Some(b)) = (path_key(lhs), path_key(rhs)) {
                    if a == b {
                        return Some(format!("[same{op}] `x {op} x` on an integer is a constant: write `{}`", if op == "==" { "true" } else { "false" }));
                    }
                }
            }
            _ => {}
        }
        return None;
    }
    let (recv, name, args) = parts(e)?;
    match (name, args.len()) {
        ("wrapping_shl" | "wrapping_shr" | "shl" | "shr", 1) if int_lit(&args[0]) == Some(0) => Some(format!("[call0] `.{name}(0)` changes nothing: remove the call")),
        ("wrapping_neg", 0) => {
            if let Recv::Inner(i) = &recv {
                if let Some((_, "wrapping_neg", a)) = parts(i) {
                    if a.is_empty() {
                        return Some("[neg2] `.wrapping_neg().wrapping_neg()` changes nothing: remove both calls".into());
                    }
                }
            }
            None
        }
        ("wrapping_sub" | "wrapping_add", 1) => {
            if let (Recv::Inner(i), Some(c)) = (&recv, lit_text(&args[0])) {
                if let Some((_, other, a)) = parts(i) {
                    if a.len() == 1 && lit_text(&a[0]) == Some(c) && ((name == "wrapping_sub" && other == "wrapping_add") || (name == "wrapping_add" && other == "wrapping_sub")) {
                        return Some("[addsub] `.wrapping_add(c).wrapping_sub(c)` changes nothing: remove both calls".into());
                    }
                }
            }
            if name == "wrapping_sub" {
                if let (Some(k), Some(a)) = (recv_key(&recv), path_key(&args[0])) {
                    if k == a {
                        return Some(format!("[subself:{}] `x.wrapping_sub(x)` is `0`: write the literal", e.ty.show()));
                    }
                }
            }
            None
        }
        ("max" | "min", 1) => {
            let (k, a) = (recv_key(&recv)?, path_key(&args[0])?);
            (k == a).then(|| format!("[maxmin] `x.{name}(x)` is `x`"))
        }
        _ => None,
    }
}

fn is_option(t: &Ty) -> bool {
    matches!(t.strip(), Ty::Named(n, _, _) if n == "Option" || n == "core.option.Option")
}

/// `i < b` の `i` の名前 (`while` の条件)。
fn cond_names(c: &TExpr) -> Option<String> {
    match &c.kind {
        TKind::Binary { op, lhs, .. } if op == "<" => match &lhs.kind {
            TKind::Path(p) if p.len() == 1 => Some(p[0].clone()),
            _ => None,
        },
        _ => None,
    }
}

fn root_name(e: &TExpr) -> Option<&str> {
    match &e.kind {
        TKind::Path(p) => p.first().map(String::as_str),
        TKind::Field { base, .. } | TKind::Index { base, .. } => root_name(base),
        TKind::Unary { operand, .. } => root_name(operand),
        _ => None,
    }
}

/// `e` の中で `name` のアドレスを取る (`&i`・`&mut i`・`&self` のメソッドの受け手)。`for` の束縛はネイティブの下ろしでアドレスを取れない
/// (「局所 k のアドレスを取れない」) ので、そういう数え上げは `while` のままにする。
fn takes_address(p: &Program, e: &TExpr, name: &str) -> bool {
    let mut hit = false;
    super::impl_sig::walk(e, &mut |x| match &x.kind {
        TKind::Unary { op, operand } if (op == "&" || op == "&mut") && root_name(operand) == Some(name) => hit = true,
        TKind::MCall { recv, .. } if root_name(recv) == Some(name) && self_is_ref(p, x) => hit = true,
        TKind::Call { callee, .. } => {
            if let TKind::Path(pth) = &callee.kind {
                if pth.first().map(String::as_str) == Some(name) && pth.len() >= 2 && self_is_ref(p, x) {
                    hit = true;
                }
            }
        }
        _ => {}
    });
    hit
}

fn self_is_ref(p: &Program, e: &TExpr) -> bool {
    let Some(Callee::Def(d)) = &e.res else { return true };
    match p.defs[*d].params.first() {
        Some((n, t)) if n == "self" => t.dump().starts_with("[ref"),
        _ => true,
    }
}

/// `e` の中に、`name` を書き換える (代入・`&mut`) 所か `continue` があるか。
fn writes_or_continues(e: &TExpr, name: &str, continues: bool) -> bool {
    let mut hit = false;
    super::impl_sig::walk(e, &mut |x| match &x.kind {
        TKind::Block(ss) => {
            for st in ss {
                if let TStmt::Assign { place, .. } = st {
                    if root_name(place) == Some(name) {
                        hit = true;
                    }
                }
            }
        }
        TKind::Unary { op, operand } if op == "&mut" && root_name(operand) == Some(name) => hit = true,
        TKind::Other { name: "Continue", .. } if continues => hit = true,
        _ => {}
    });
    hit
}

fn mentions_var(e: &TExpr, name: &str) -> bool {
    let mut hit = false;
    super::impl_sig::walk(e, &mut |x| {
        if let TKind::Path(p) = &x.kind {
            if p.first().map(String::as_str) == Some(name) {
                hit = true;
            }
        }
    });
    hit
}

fn stmt_mentions(s: &TStmt, name: &str) -> bool {
    match s {
        TStmt::Let { init, .. } => init.as_ref().map_or(false, |x| mentions_var(x, name)),
        TStmt::Expr(x) => mentions_var(x, name),
        TStmt::Assign { place, value } => mentions_var(place, name) || mentions_var(value, name),
    }
}

/// `name` を書き換える (または書き換えうる) 使い方があるか。保守的: 代入・`&mut`・メソッドの受け手 (`x.m()`)・関数値の呼び出し・
/// 閉包の中の言及は、どれも「書き換えうる」。
fn may_mutate(p: &Program, e: &TExpr, name: &str) -> bool {
    let mut hit = false;
    super::impl_sig::walk(e, &mut |x| match &x.kind {
        TKind::Block(ss) => {
            for st in ss {
                if let TStmt::Assign { place, .. } = st {
                    if root_name(place) == Some(name) {
                        hit = true;
                    }
                }
            }
        }
        TKind::Unary { op, operand } if op == "&mut" && root_name(operand) == Some(name) => hit = true,
        TKind::MCall { recv, .. } if root_name(recv) == Some(name) && takes_mut_self(p, x) => hit = true,
        TKind::Call { callee, .. } => {
            if let TKind::Path(pth) = &callee.kind {
                if pth.first().map(String::as_str) == Some(name) && (pth.len() != 2 || takes_mut_self(p, x)) {
                    hit = true;
                }
            }
        }
        TKind::Closure { .. } if mentions_var(x, name) => hit = true,
        TKind::Other { name: "With", .. } | TKind::Other { name: "For", .. } if false => {}
        _ => {}
    });
    hit
}

/// メソッド呼び出し `e` の解決先が `self` を `&mut` で受けるか (解決できなければ受けるとみなす)。
fn takes_mut_self(p: &Program, e: &TExpr) -> bool {
    let Some(Callee::Def(d)) = &e.res else { return true };
    match p.defs[*d].params.first() {
        Some((n, t)) if n == "self" => t.dump().starts_with("[ref true"),
        _ => true,
    }
}

fn stmt_may_mutate(p: &Program, s: &TStmt, name: &str) -> bool {
    match s {
        TStmt::Let { init, .. } => init.as_ref().map_or(false, |x| may_mutate(p, x, name)),
        TStmt::Expr(x) => may_mutate(p, x, name),
        TStmt::Assign { place, value } => root_name(place) == Some(name) || may_mutate(p, place, name) || may_mutate(p, value, name),
    }
}

/// 複数行の書き換えが要る形 (E2068 bool の `match`・E2069 1 腕の `match`・E2070 数え上げの `while`・E2071 `== Some(リテラル)`)。
fn shapes(p: &Program, lin_params: &[String], e: &TExpr, found: &mut Vec<(usize, usize, &'static str, String)>) {
    match &e.kind {
        TKind::Match { scrut, arms } if arms.len() == 2 => {
            if matches!(scrut.ty.strip(), Ty::Prim(n) if n == "bool") && arms.iter().all(|a| a.pat.kind == "PLit" && a.guard.is_none()) {
                found.push((e.line, 0, "E2068", "`match` on a `bool` is `if` / `else`".into()));
            }
            if is_option(&scrut.ty) {
                let some = arms.iter().find(|a| a.pat.kind == "PVariant" && a.pat.path.last().map(String::as_str) == Some("Some"));
                let none = arms.iter().find(|a| a.pat.kind == "PPath" && a.pat.path.last().map(String::as_str) == Some("None"));
                if let (Some(sm), Some(nn)) = (some, none) {
                    let unit_none = matches!(&nn.body.kind, TKind::Lit(l) if l == "unit") || matches!(&nn.body.kind, TKind::Block(b) if b.is_empty());
                    // 線形な中身を値で持つ Option は if let にすると暗黙の `_` が値を捨てる (E3003) ので、`None` の腕を書くのが 1 通りの形。
                    if unit_none && nn.guard.is_none() && sm.guard.is_none() && matches!(sm.body.ty.strip(), Ty::Unit) && !holds_linear(p, lin_params, &scrut.ty) {
                        found.push((e.line, 0, "E2069", "a `match` on an `Option` whose `None` arm is `()` is `if let Some(..) = x`".into()));
                    }
                }
            }
        }
        TKind::Binary { op, lhs, rhs } if op == "==" || op == "!=" => {
            if let TKind::Call { callee, args } = &rhs.kind {
                if path_is(callee, &["Some"]) && args.len() == 1 && matches!(&args[0].kind, TKind::Lit(l) if l.starts_with("int:") || l.starts_with("bool")) && is_option(&lhs.ty) {
                    found.push((e.line, 0, "E2071", format!("`x {op} Some(lit)` is `x is Some(lit)`")));
                }
            }
        }
        TKind::Closure { params, captures, body, written } if captures.is_empty() && written.is_empty() => {
            let call = match &body.kind {
                TKind::Block(ss) if ss.len() == 1 => match &ss[0] {
                    TStmt::Expr(x) => Some(x),
                    _ => None,
                },
                TKind::Call { .. } => Some(body.as_ref()),
                _ => None,
            };
            if let Some(c) = call {
                if let (TKind::Call { callee, args }, Some(Callee::Def(d))) = (&c.kind, &c.res) {
                    let def = &p.defs[*d];
                    let TKind::Path(cp) = &callee.kind else { return };
                    let in_order = args.len() == params.len() && args.iter().zip(params.iter()).all(|(a, q)| path_is(a, &[q.name.as_str()]));
                    let words = |t: &str| t.split(|c: char| !c.is_alphanumeric() && c != '_').map(str::to_string).collect::<Vec<_>>();
                    let gnames: Vec<&str> = def.generics.iter().filter(|(k, _, _)| k == "type").map(|(_, g, _)| g.as_str()).collect();
                    let same_sig = def.params.len() == params.len()
                        && def.params.iter().zip(params.iter()).all(|((_, pv), q)| {
                            let dt = crate::types::from_v(pv, &Default::default()).show();
                            dt == q.ty.show() || words(&dt).iter().any(|w| gnames.contains(&w.as_str()))
                        });
                    // 戻り値の型も同じときだけ (`fn() -> t.Raw { core.panic.todo() }` の `!` を関数値にすると、閉包に書いた戻り値の型の情報が消える)。
                    let same_ret = match e.ty.strip() {
                        Ty::Closure { ret, .. } => {
                            let dr = crate::types::from_v(&def.ret, &Default::default()).show();
                            dr == ret.show() || words(&dr).iter().any(|w| gnames.contains(&w.as_str()))
                        }
                        _ => true,
                    };
                    // 総称は、型引数がすべて引数の型から決まるときだけ (戻り値だけに現れる型引数は関数値にすると決まらない)。
                    let generic_ok = def.generics.iter().all(|g| g.0 == "type" || g.0 == "life") && gnames.iter().all(|g| def.params.iter().any(|(_, pv)| words(&crate::types::from_v(pv, &Default::default()).show()).iter().any(|w| w == g)));
                    // `std.task.*` (`yield_now` など) は KIR の下ろしが呼びの形でだけ扱う中断点で、関数値にすると下ろせない (「std.task の引数は引数のない閉包」) ので、閉包のままを正とする。
                    if def.kw == "fn" && !def.name.starts_with("std.task.") && generic_ok && !def.is_method() && in_order && same_sig && same_ret && !params.iter().any(|q| cp.first() == Some(&q.name)) && cp.join(".") == def.name {
                        found.push((e.line, 0, "E2073", format!("this closure only calls `{}` with its own parameters: write the function `{}` itself", def.name, def.name)));
                    }
                }
            }
        }
        TKind::Block(ss) => {
            // E2072: 書き換えない `let mut x` は `let x`。
            for (j, st) in ss.iter().enumerate() {
                if let TStmt::Let { pat, init: Some(_) } = st {
                    if pat.kind == "PBind" && pat.lit.iter().any(|l| l == "mut") {
                        if let Some(n) = pat.name.as_deref() {
                            if !n.starts_with('_') && ss[j + 1..].iter().any(|s| stmt_mentions(s, n)) && !ss[j + 1..].iter().any(|s| stmt_may_mutate(p, s, n)) {
                                found.push((pat.line, 0, "E2072", format!("`let mut {n}` is never mutated: write `let {n}`")));
                            }
                        }
                    }
                }
            }
            for k in 1..ss.len() {
                let TStmt::Expr(w) = &ss[k] else { continue };
                let TKind::Other { name: "While", children } = &w.kind else { continue };
                let (Some(cond), Some(body)) = (children.first(), children.get(1)) else { continue };
                let Some(j) = (0..k).rev().find(|&j| matches!(&ss[j], TStmt::Let { pat, .. } if pat.name.is_some() && pat.kind == "PBind" && matches!(&ss[k - 1], _) && cond_names(cond).as_deref() == pat.name.as_deref())) else { continue };
                let TStmt::Let { pat, init: Some(init) } = &ss[j] else { continue };
                // 間の文が `i` に触れない。`let` を `for` の所へ動かすので、離れているときは初期値がリテラルのときだけ。
                if ss[j + 1..k].iter().any(|s| stmt_mentions(s, pat.name.as_deref().unwrap_or(""))) || (j + 1 < k && !matches!(&init.kind, TKind::Lit(_))) {
                    continue;
                }
                if pat.kind != "PBind" || pat.lit.iter().any(|l| l == "ann") {
                    continue;
                }
                let Some(i) = pat.name.as_deref() else { continue };
                let TKind::Binary { op, lhs, rhs } = &cond.kind else { continue };
                if op != "<" || !path_is(lhs, &[i]) || !is_int128(&lhs.ty) || !is_int128(&rhs.ty) || init.ty.show() != lhs.ty.show() {
                    continue;
                }
                let bname = match &rhs.kind {
                    TKind::Lit(l) if l.starts_with("int:") => None,
                    TKind::Path(pth) if pth.len() == 1 => Some(pth[0].as_str()),
                    _ => continue,
                };
                let TKind::Block(bs) = &body.kind else { continue };
                if bs.len() < 2 {
                    continue;
                }
                let Some(TStmt::Assign { place, value }) = bs.last() else { continue };
                let step = matches!(&value.kind, TKind::Call { callee, args } if matches!(&callee.kind, TKind::Path(q) if q.len() == 2 && q[0] == i && q[1] == "wrapping_add") && args.len() == 1 && int_lit(&args[0]) == Some(1));
                if !path_is(place, &[i]) || !step {
                    continue;
                }
                let inner = TExpr { kind: TKind::Block(bs[..bs.len() - 1].to_vec()), ..body.clone() };
                if writes_or_continues(&inner, i, true) || takes_address(p, &inner, i) || bname.map_or(false, |b| writes_or_continues(&inner, b, false)) {
                    continue;
                }
                if ss[k + 1..].iter().any(|s| stmt_mentions(s, i)) {
                    continue;
                }
                found.push((w.line, 0, "E2070", format!("a counting `while` over `{i}` is `for {i} in core.iter.range(a, b)` (the `let mut {i}` is at line {})", pat.line)));
            }
        }
        _ => {}
    }
}

/// E2078 の対象外: 線形かもしれない型 (型引数・`linear` の型・それを欄に持つ型)。線形の値の `let _名前 = x` は E3003 (使い切っていない) で
/// `let _ = x` は E3006 (捨てられない) と診断が変わるので、書き換えると別の誤りに化ける。型引数は線形かもしれないので外す。
fn maybe_linear(p: &Program, t: &Ty) -> bool {
    fn go(p: &Program, t: &Ty, seen: &mut Vec<String>) -> bool {
        match t {
            Ty::Param(..) => true,
            Ty::Tuple(a) => a.iter().any(|x| go(p, x, seen)),
            Ty::Array(x, _) | Ty::Slice(x) => go(p, x, seen),
            Ty::Named(n, a, _) => {
                if a.iter().any(|x| go(p, x, seen)) {
                    return true;
                }
                if seen.contains(n) {
                    return false;
                }
                seen.push(n.clone());
                let Some(&i) = p.types.get(n) else { return false };
                let d = &p.defs[i];
                let gn = d.gnames();
                d.linear
                    || d.fields.iter().any(|f| go(p, &crate::types::from_v(&f.1, &gn), seen))
                    || d.variants.iter().any(|v| v.1.iter().any(|x| go(p, &crate::types::from_v(x, &gn), seen)))
            }
            _ => false,
        }
    }
    go(p, t, &mut vec![])
}

/// E2056: 破棄が目に見える所有物 (利用者の型で `Drop` を手書き・`derive [Drop]` したもの、ロックのガード) を
/// (欄・タプル・型引数の中に) 値で持つ型か。参照は持たない。標準ライブラリの `Vec` などはメモリを返すだけなので対象外。
/// `params`: 型引数 (`T`) も破棄の見える型になりうるとみなすか (match の腕だけ。腕の `_名前` は `ksn fmt` が 1 行の腕でだけ `_` に
/// 書き換え、if let では残すので、総称の関数でも形によって破棄の時が食い違う。let・引数の `_名前` はどの形でも束縛して動かす)。
fn owns_visible_drop(p: &Program, t: &Ty, params: bool) -> bool {
    fn go(p: &Program, t: &Ty, params: bool, seen: &mut Vec<String>) -> bool {
        match t {
            Ty::Tuple(a) => a.iter().any(|x| go(p, x, params, seen)),
            Ty::Array(x, _) => go(p, x, params, seen),
            Ty::Named(n, a, _) => {
                if matches!(n.as_str(), "std.sync.MutexGuard" | "std.sync.RwLockReadGuard" | "std.sync.RwLockWriteGuard") {
                    return true;
                }
                // 標準ライブラリの型は型引数の中を見る (`HashMap<K, V>`・`Mutex<T>` などは値で持つ)。値を持たないと分かっている型
                // (`Arena` の `Handle<T>`・イテレータ・チャネルの端・タスク・スレッドの取っ手) だけ見ない。
                let std_ty = ["core.", "alloc.", "std."].iter().any(|s| n.starts_with(s));
                let not_owner = std_ty
                    && (n.ends_with("Iter")
                        || matches!(n.as_str(), "alloc.arena.Handle" | "std.sync.Sender" | "std.sync.Receiver" | "std.task.Task" | "std.thread.JoinHandle"));
                if !not_owner && a.iter().any(|x| go(p, x, params, seen)) {
                    return true;
                }
                if seen.contains(n) || std_ty {
                    return false;
                }
                seen.push(n.clone());
                let Some(&i) = p.types.get(n) else { return false };
                let d = &p.defs[i];
                if p.impls.contains(&("core.ops.Drop".to_string(), n.clone())) || d.derive.iter().any(|x| x == "Drop") {
                    return true;
                }
                // 欄の型の型パラメータは、この型の型引数に置き換えてから見る (`t.G<u32>` の `v: T` は u32)。
                let gn = d.gnames();
                let tps: Vec<&String> = d.generics.iter().map(|g| &g.0).filter(|g| !g.starts_with('\'')).collect();
                let bind: HashMap<String, Ty> = tps.into_iter().cloned().zip(a.iter().cloned()).collect();
                let field = |v: &crate::parser::V| crate::types::subst(&crate::types::from_v(v, &gn), &bind);
                d.fields.iter().any(|f| go(p, &field(&f.1), params, seen)) || d.variants.iter().any(|v| v.1.iter().any(|x| go(p, &field(x), params, seen)))
            }
            // 型引数は単相化で破棄の見える型になりうる (拒む側に倒す)。
            Ty::Param(..) => params,
            _ => false,
        }
    }
    go(p, t, params, &mut vec![])
}

/// E2069: 型が線形な値を (参照越しでなく) 持つか (`linear` と書いた型・`T: linear` の型パラメータを欄・タプル・型引数の中に持つ)。
/// 参照に照合しても線形な値は捨てないので、外側が参照なら持たない (moves.rs の `linear` と同じ)。
fn holds_linear(p: &Program, lin_params: &[String], t: &Ty) -> bool {
    fn go(p: &Program, lp: &[String], t: &Ty, seen: &mut Vec<String>) -> bool {
        match t {
            Ty::Tuple(a) => a.iter().any(|x| go(p, lp, x, seen)),
            Ty::Array(x, _) => go(p, lp, x, seen),
            Ty::Param(n) => lp.contains(n),
            Ty::Named(n, a, _) => {
                if n == "std.sync.Sender" || seen.contains(n) {
                    return false;
                }
                if a.iter().any(|x| go(p, lp, x, seen)) {
                    return true;
                }
                seen.push(n.clone());
                let Some(&i) = p.types.get(n) else { return false };
                let d = &p.defs[i];
                let gn = d.gnames();
                d.linear || d.fields.iter().any(|f| go(p, lp, &crate::types::from_v(&f.1, &gn), seen)) || d.variants.iter().any(|v| v.1.iter().any(|x| go(p, lp, &crate::types::from_v(x, &gn), seen)))
            }
            _ => false,
        }
    }
    go(p, lin_params, t, &mut vec![])
}

/// `T: linear` と書いた型パラメータの名前 (moves.rs の `W::new` と同じ読み方)。
fn linear_params(d: &crate::program::Def) -> Vec<String> {
    let is_lin = |b: &crate::parser::V| match b {
        crate::parser::V::L(bx) => matches!(bx.first(), Some(crate::parser::V::S(x) | crate::parser::V::N(x)) if x == "linear"),
        crate::parser::V::S(x) => x == "linear",
        _ => false,
    };
    d.generics.iter().filter(|g| g.0 == "type" && matches!(&g.2, crate::parser::V::L(bs) if bs.iter().any(is_lin))).map(|g| g.1.clone()).collect()
}

/// `_名前` (下線で始まる 2 文字以上の名前)。
fn underscore_name(n: &str) -> bool {
    n.len() > 1 && n.starts_with('_')
}

/// E2056: パターンの中の `_名前` の値の束縛で、型が破棄の見える所有物のもの。`fixable` は `_` に直してよいか
/// (match の腕 (if let も) だけ。let・for / with は入れ子でも、直すと値が元の持ち主に残り破棄の時が変わる)。
fn underscore_drop_pats(p: &Program, pat: &TPat, fixable: bool, found: &mut Vec<(usize, usize, &'static str, String)>) {
    if let Some(PatInfo { bind: Some((n, ty, BindMode::Move)), .. }) = &pat.info {
        if pat.kind == "PBind" && underscore_name(n) && owns_visible_drop(p, ty, fixable) {
            found.push((pat.line, 0, "E2056", underscore_msg(n, ty, fixable)));
        }
    }
    for c in &pat.children {
        underscore_drop_pats(p, c, fixable, found);
    }
}

/// E2076・E2077: 呼び先が `Option` / `Result` のコンビネータ、または `core.iter` のアダプタ・畳み込みのときの (符号, 文面)。
/// 文面の「on `Option`」「on `Result`」と `.名前(..)` は `ksn fix` が書き換えの形を決めるのに読む。
fn combinator(p: &Program, e: &TExpr) -> Option<(&'static str, String)> {
    // 隠しの切り替え (試験用): 標準ライブラリに残したコンビネータ・アダプタ自身の検査・下ろしを試験するための入力は
    // 利用者のコードとして書けないので、`KSN_ALLOW_B4=1` で E2076・E2077 を出さない (`0` なら出す。同じ試験の実行の中で打ち消すため)。
    // 読むのは debug ビルドか `test-hooks` の試験用ビルドだけ (`KSN_TEST_APPROVALS` と同じ。配布の実行体では効かない)。利用者向けの手順ではない。
    static ALLOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if cfg!(any(debug_assertions, feature = "test-hooks"))
        && *ALLOW.get_or_init(|| std::env::var("KSN_ALLOW_B4").as_deref() == Ok("1"))
    {
        return None;
    }
    if !matches!(e.kind, TKind::Call { .. } | TKind::MCall { .. }) {
        return None;
    }
    let Some(Callee::Def(id)) = &e.res else { return None };
    let n = p.defs[*id].name.as_str();
    for (head, ty, names) in [("core.option.Option.", "Option", &["map", "and_then", "unwrap_or", "ok_or"][..]), ("core.result.Result.", "Result", &["map", "and_then", "unwrap_or", "map_err"][..])] {
        if let Some(m) = n.strip_prefix(head).filter(|m| names.contains(m)) {
            let how = match m {
                "unwrap_or" if ty == "Result" => "match x { Ok(v) => v, Err(_) => d }",
                "unwrap_or" => "match x { Some(v) => v, None => d }",
                "ok_or" => "match x { Some(v) => Ok(v), None => Err(e) }",
                "map_err" => "match x { Ok(v) => Ok(v), Err(e) => Err(f(e)) }",
                "map" if ty == "Result" => "match x { Ok(v) => Ok(f(v)), Err(e) => Err(e) }",
                "and_then" if ty == "Result" => "match x { Ok(v) => f(v), Err(e) => Err(e) }",
                "map" => "match x { Some(v) => Some(f(v)), None => None }",
                _ => "match x { Some(v) => f(v), None => None }",
            };
            // `match` の腕は既定値・エラーの値を必要な腕でだけ評価する (`unwrap_or(d)` は常に評価して捨てる)。破棄が目に見える所有物なら
            // 破棄の回数・時が変わるので、`ksn fix` は直さない (文面の `(manual)`)。
            let args = match &e.kind {
                TKind::Call { args, .. } | TKind::MCall { args, .. } => args.as_slice(),
                _ => &[],
            };
            let manual = matches!(m, "unwrap_or" | "ok_or") && args.last().map_or(false, |a| owns_visible_drop(p, &a.ty, true));
            let note = if manual { " (manual: the value's drop is observable, so evaluate it only in the arm that needs it)" } else { "" };
            return Some(("E2076", format!("`.{m}(..)` on `{ty}` is not the canonical form: write `match` / `if let` (e.g. `{how}`){note}")));
        }
    }
    let m = n.strip_prefix("core.iter.").filter(|m| matches!(*m, "map" | "filter" | "enumerate" | "take" | "fold" | "count"))?;
    Some(("E2077", format!("`core.iter.{m}(..)` is not the canonical form: write a `for` loop")))
}

fn underscore_msg(n: &str, ty: &Ty, fixable: bool) -> String {
    let how = if fixable { "write `_` (does not bind, does not move)".to_string() } else { format!("write a name that is used (e.g. drop it with `core.mem.drop({})` where it should end)", &n[1..]) };
    format!("`{n}` binds and moves a value of `{}` whose drop is observable: {how}", ty.show())
}

pub fn check(p: &Program, user: &[usize], tast: &Tast) -> Vec<Diag> {
    let mut out: Vec<Diag> = vec![];
    for &di in user {
        let d = &p.defs[di];
        if d.kw != "fn" && d.kw != "test" {
            continue;
        }
        let Some(b) = tast.bodies.get(&di) else { continue };
        let lin_params = linear_params(d);
        let mut found: Vec<(usize, usize, &'static str, String)> = vec![];
        // 同じ行に複数の `::<` があるとき、E2067 の修正対象をどの `::<` か特定するため、
        // 歩行の順序 (= ソース順) でその行に現れた `::<` 付き呼び出しを数える。
        let mut turbo_seen: HashMap<usize, usize> = HashMap::new();
        for q in &b.params {
            if underscore_name(&q.name) && owns_visible_drop(p, &q.ty, false) {
                found.push((d.line, 0, "E2056", underscore_msg(&q.name, &q.ty, false)));
            }
        }
        super::impl_sig::walk(&b.body, &mut |e| {
            // E2056: 束縛の所 (let・match の腕 (if let も)・for / with・閉包の引数)。
            match &e.kind {
                TKind::Block(ss) => ss.iter().for_each(|s| {
                    if let TStmt::Let { pat, .. } = s {
                        underscore_drop_pats(p, pat, false, &mut found);
                        if let Some(PatInfo { bind: Some((n, ty, _)), .. }) = &pat.info {
                            if pat.kind == "PBind" && underscore_name(n) && !owns_visible_drop(p, ty, false) && !maybe_linear(p, ty) {
                                found.push((pat.line, 0, "E2078", format!("`let {n} = e` is not the canonical form: write `let _ = e` (`{n}` is never used)")));
                            }
                        }
                    }
                }),
                TKind::Match { arms, .. } => arms.iter().for_each(|a| underscore_drop_pats(p, &a.pat, true, &mut found)),
                TKind::Closure { params, .. } => params.iter().filter(|q| underscore_name(&q.name) && owns_visible_drop(p, &q.ty, false)).for_each(|q| found.push((e.line, 0, "E2056", underscore_msg(&q.name, &q.ty, false)))),
                _ => {}
            }
            e.pats.iter().for_each(|pt| underscore_drop_pats(p, pt, false, &mut found));
            if let Some(m) = identity(e) {
                found.push((e.line, 0, "E2062", m));
            }
            if let Some((code, m)) = combinator(p, e) {
                found.push((e.line, 0, code, m));
            }
            shapes(p, &lin_params, e, &mut found);
            // `todo`・`unreachable` は廃止 (意味の基準 P5。KIR に下ろせず木走査だけが動いていた)。呼ぶ形も値として使う形も拒む。
            if let TKind::Path(pth) = &e.kind {
                if pth.len() == 3 && pth[0] == "core" && pth[1] == "panic" && (pth[2] == "todo" || pth[2] == "unreachable") {
                    let msg = if pth[2] == "todo" { "`core.panic.todo` is removed: write `core.panic.panic(\"...\")`" } else { "`core.panic.unreachable` is removed: write `core.panic.panic(\"unreachable\")`" };
                    found.push((e.line, 0, "E2057", msg.into()));
                }
            }
            match &e.kind {
            TKind::MCall { recv, name, args } => {
                if args.is_empty() && matches!(name.as_str(), "is_some" | "is_none" | "is_ok" | "is_err") && is_named(&recv.ty, &["core.option.Option", "core.result.Result"]) {
                    found.push((e.line, 0, "E2055", format!("`.{name}()` is not the canonical form: write `x is Some(_)` (or `if let` when the value is used)")));
                }
                // `s.trim_start().trim_end()` (両順) は `s.trim()`。
                if let (Some(Callee::Def(outer)), TKind::Call { .. }) = (&e.res, &recv.kind) {
                    if let Some(Callee::Def(inner)) = &recv.res {
                        let (o, i) = (p.defs[*outer].name.as_str(), p.defs[*inner].name.as_str());
                        if (o == "core.str.trim_end" && i == "core.str.trim_start") || (o == "core.str.trim_start" && i == "core.str.trim_end") {
                            found.push((e.line, 0, "E2060", "`trim_start().trim_end()` (either order) is `trim()`".into()));
                        }
                    }
                }
                if matches!(name.as_str(), "sort_unstable" | "sort_unstable_by") {
                    found.push((e.line, 0, "E2058", format!("`{name}` is removed: use `{}`", name.replacen("sort_unstable", "sort", 1))));
                }
            }
            TKind::Unary { op, operand } if op == "!" => {
                // 整数の `!(a < b)` は `a >= b` (小数は NaN で意味が変わるので対象外)。
                if let TKind::Binary { op: c, lhs, rhs } = &operand.kind {
                    if matches!(c.as_str(), "<" | "<=" | ">" | ">=") && is_int128(&lhs.ty) && is_int128(&rhs.ty) {
                        found.push((e.line, 0, "E2066", format!("`!(a {c} b)` on integers is `a {} b`", flip(c))));
                    }
                }
            }
            TKind::Call { callee, args } => {
                // `::<` を書いた呼び出しをソース順に数え、同一行の E2067 がどの `::<` を指すか特定できるようにする。
                if e.tf.is_some() {
                    let c = turbo_seen.entry(e.line).or_insert(0);
                    *c += 1;
                }
                // `x.clone()` (基本型) は `x`。受け手は呼び出しの経路に入る。
                if args.is_empty() {
                    if let TKind::Path(pth) = &callee.kind {
                        if pth.len() >= 2 && pth.last().map(String::as_str) == Some("clone") && matches!(callee.ty.strip(), Ty::Prim(n) if n != "str") && matches!(e.ty.strip(), Ty::Prim(_)) {
                            found.push((e.line, 0, "E2065", "`.clone()` on a `Copy` type is the value itself: remove the call".into()));
                        }
                    }
                }
                // 明示の型引数 `f::<T>(..)` が引数で決まるなら書かない。
                if let (Some(n), Some(Callee::Def(d))) = (e.tf, &e.res) {
                    let def = &p.defs[*d];
                    let tys: Vec<&str> = def.generics.iter().filter(|g| g.0 != "life").map(|g| g.1.as_str()).collect();
                    let all_type = def.generics.iter().all(|g| g.0 == "type" || g.0 == "life");
                    // 書いた型引数を各引数の宣言の型に入れた型が、引数の式の型と一致するときだけ (食い違いは別の診断が出る。直して通してはならない)。
                    let gn = def.gnames();
                    let written: Vec<Ty> = e.etargs.0.iter().filter(|v| !matches!(v, crate::parser::V::L(y) if matches!(y.first(), Some(crate::parser::V::S(s)) if s == "life"))).map(|v| crate::types::from_v(v, &p.defs[di].gnames())).collect();
                    let bind: std::collections::HashMap<String, Ty> = tys.iter().map(|s| s.to_string()).zip(written.iter().cloned()).collect();
                    let mut ok = n > 0 && all_type && n == tys.len() && !def.is_method() && args.len() == def.params.len() && written.len() == n;
                    if ok {
                        for t in &tys {
                            let mut seen = false;
                            for (i, (_, pty)) in def.params.iter().enumerate() {
                                if mentions(&pty.dump(), t) {
                                    seen = true;
                                    let want = crate::types::subst(&crate::types::from_v(pty, &gn), &bind);
                                    if !closed_arg(&args[i]) || want.show() != args[i].ty.show() {
                                        ok = false;
                                    }
                                }
                            }
                            ok &= seen;
                        }
                    }
                    {
                        if ok {
                            // この呼び出しの `::<` は、同じ行の nth 番目の `::<` (n = turbo_seen[e.line])。
                            let k = *turbo_seen.get(&e.line).unwrap_or(&0);
                            let col = nth_turbofish_col(&p.defs[di].file, e.line, k);
                            found.push((e.line, col, "E2067", "the type argument `::<..>` is decided by the arguments: remove it".into()));
                        }
                    }
                }
                // `alloc.fmt.write(&mut s, &"lit")` は `s.push_str("lit")`。
                if let Some(Callee::Def(d)) = &e.res {
                    if p.defs[*d].name == "alloc.fmt.write" && args.len() == 2 {
                        if let TKind::Unary { op, operand } = &args[1].kind {
                            if op == "&" && matches!(operand.kind, TKind::Lit(_)) && matches!(operand.ty.strip(), Ty::Prim(n) if n == "str") {
                                found.push((e.line, 0, "E2061", "`alloc.fmt.write(&mut s, &\"..\")` of a string literal is `s.push_str(\"..\")`".into()));
                            }
                        }
                    }
                }
                // `s.push_display(&"lit")` は `s.push_str("lit")`。
                if let Some(Callee::Def(d)) = &e.res {
                    if p.defs[*d].name == "alloc.string.String.push_display" && args.len() == 1 {
                        if let TKind::Unary { op, operand } = &args[0].kind {
                            if op == "&" && matches!(operand.kind, TKind::Lit(_)) && matches!(operand.ty.strip(), Ty::Prim(n) if n == "str") {
                                found.push((e.line, 0, "E2061", "`push_display(&\"..\")` of a string literal is `push_str(\"..\")`".into()));
                            }
                        }
                    }
                }
                // `x.is_some()` 等は解決先の定義で見る (受け手は呼び出しの経路に入り、引数には並ばない)。
                if let Some(Callee::Def(id)) = &e.res {
                    let name = p.defs[*id].name.as_str();
                    if let Some(m) = ["is_some", "is_none", "is_ok", "is_err"]
                        .into_iter()
                        .find(|m| (name == format!("core.option.Option.{m}") || name == format!("core.result.Result.{m}")))
                    {
                        let pat = match m {
                            "is_some" => "Some(_)",
                            "is_none" => "None",
                            "is_ok" => "Ok(_)",
                            _ => "Err(_)",
                        };
                        found.push((e.line, 0, "E2055", format!("`.{m}()` is not the canonical form: write `x is {pat}` (or `if let` when the value is used)")));
                    }
                }
                if let Some(Callee::Def(d)) = &e.res {
                    let n = p.defs[*d].name.as_str();
                    let last = n.rsplit('.').next().unwrap_or("");
                    if args.len() == 1 && n.starts_with("core.num.") {
                        let v = int_lit(&args[0]);
                        if matches!((last, v), ("wrapping_add" | "wrapping_sub", Some(0)) | ("wrapping_mul", Some(1))) {
                            found.push((e.line, 0, "E2062", format!("`.{last}(..)` with this literal changes nothing: remove the call")));
                        }
                    }
                    if n == "core.bool.bool.then_some" {
                        found.push((e.line, 0, "E2063", "`then_some` is removed: write `if c { Some(v) } else { None }`".into()));
                    }
                }
                // `u32.from_str_radix(s, 10)` は `u32.parse(s)`。
                if let Some(Callee::Def(d)) = &e.res {
                    let n = p.defs[*d].name.as_str();
                    if n.starts_with("core.num.") && n.ends_with(".from_str_radix") && args.len() == 2 && int_lit(&args[1]) == Some(10) {
                        found.push((e.line, 0, "E2064", "`from_str_radix(s, 10)` is `parse(s)`".into()));
                    }
                }
                if let TKind::Path(pth) = &callee.kind {
                    let s: Vec<&str> = pth.iter().map(String::as_str).collect();
                    if matches!(s.as_slice(), [.., "sort_unstable"] | [.., "sort_unstable_by"]) {
                        let last = *s.last().unwrap();
                        found.push((e.line, 0, "E2058", format!("`{last}` is removed: use `{}`", last.replacen("sort_unstable", "sort", 1))));
                    }
                    if s == ["core", "check", "is_true"] && args.len() == 1 {
                        if let TKind::Binary { op, lhs, rhs } = &args[0].kind {
                            if op == "==" && scalar(&lhs.ty) && scalar(&rhs.ty) {
                                found.push((e.line, 0, "E2059", "`core.check.is_true(a == b)` is not the canonical form: write `core.check.eq(a, b)`".into()));
                            }
                        }
                    }
                }
            }
            TKind::Binary { op, lhs, rhs } if op == "==" || op == "!=" => {
                let opt = |x: &TExpr| is_named(&x.ty, &["core.option.Option"]);
                if (is_none_path(rhs) && opt(lhs)) || (is_none_path(lhs) && opt(rhs)) {
                    found.push((e.line, 0, "E2055", format!("`{op} None` is not the canonical form: write `x is None` / `x is Some(_)`")));
                }
            }
            _ => {}
            }
        });
        found.sort_by(|a, b| (a.0, a.2).cmp(&(b.0, b.2)));
        found.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1 && a.2 == b.2);
        for (line, col, code, msg) in found {
            out.push(diag(p, di, line, col, code, msg));
        }
    }
    out
}
