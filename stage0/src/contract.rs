//! 関数の前後条件 `pre` / `post` (設計_証明の導入 2.4・2.5、段 6)。
//! 字面はヘッダの直後の継続行 (2 桁の字下げ) に 1 行 1 項。項は比較 1 つで、片辺は原子 (引数・`v.len()`・`result`・`result.len()`)、
//! もう片辺は原子 ± 定数か定数。量化子・乗除・関数呼び出しは書けない (E0074)。
//! 正規形は `fmt` が決める: 定数は右、原子どうしでは `>`・`>=` を `<`・`<=` に向きをそろえ、`a + 1 < b` は `a < b - 1` に寄せる。
//! 定数は接尾辞なしの整数で、数学上の整数として比べる (実行では i128 に広げる)。

use crate::parser::V;

/// 原子。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Atom {
    Param(String),
    Len(String),
    Result,
    ResultLen,
}

impl Atom {
    pub fn text(&self) -> String {
        match self {
            Atom::Param(n) => n.clone(),
            Atom::Len(n) => format!("{n}.len()"),
            Atom::Result => "result".to_string(),
            Atom::ResultLen => "result.len()".to_string(),
        }
    }
}

/// 比較 1 つの正規形: `lhs op rhs_atom ± k` (rhs_atom が None なら `lhs op k`)。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Term {
    pub lhs: Atom,
    pub op: &'static str,
    pub rhs: Option<Atom>,
    pub k: i128,
}

impl Term {
    pub fn text(&self) -> String {
        let r = match &self.rhs {
            None => self.k.to_string(),
            Some(a) if self.k == 0 => a.text(),
            Some(a) if self.k > 0 => format!("{} + {}", a.text(), self.k),
            Some(a) => format!("{} - {}", a.text(), -self.k),
        };
        format!("{} {} {}", self.lhs.text(), self.op, r)
    }
}

impl Term {
    /// KIR の契約の項 (`params` は引数の名前の並び)。`result.len()` は引数の添字の無い `Len` (検算器が示さない)。
    pub fn to_kir(&self, params: &[String]) -> crate::kir::CTerm {
        use crate::kir::{CSide, Cc, CTerm};
        let idx = |n: &str| params.iter().position(|p| p == n).unwrap_or(usize::MAX);
        let side = |a: &Atom, k: i128| match a {
            Atom::Param(n) => CSide::Param(idx(n), k),
            Atom::Len(n) => CSide::Len(idx(n), k),
            Atom::Result => CSide::Result(k),
            Atom::ResultLen => CSide::Len(usize::MAX, k),
        };
        let cc = match self.op {
            "<" => Cc::Lt,
            "<=" => Cc::Le,
            ">" => Cc::Gt,
            ">=" => Cc::Ge,
            "==" => Cc::Eq,
            _ => Cc::Ne,
        };
        CTerm { cc, l: side(&self.lhs, 0), r: self.rhs.as_ref().map_or(CSide::Const(self.k), |a| side(a, self.k)) }
    }
}

/// 契約の誤り (符号, 文面)。
pub type CErr = (&'static str, String);

fn flip(op: &str) -> &'static str {
    match op {
        "<" => ">",
        "<=" => ">=",
        ">" => "<",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

fn node<'a>(e: &'a V) -> Option<(&'static str, &'a [V])> {
    if let V::Node(n, fs, _, _) = e {
        Some((n, fs))
    } else {
        None
    }
}

fn bad(why: &str) -> CErr {
    (
        "E0074",
        format!("a contract term may only be a comparison of arguments, `v.len()`, `result` and integer constants (linear: `x`, `x + 1`, `n - 2`, `3`), joined by `&&` ({why}); quantifiers, products, calls and other expressions cannot be written"),
    )
}

/// 片辺: 原子 ± 定数、または定数。
fn side(e: &V, post: bool) -> Result<(Option<Atom>, i128), CErr> {
    let (n, fs) = node(e).ok_or_else(|| bad("this expression"))?;
    match n {
        "Lit" => {
            if fs[0].dump() != "int" {
                return Err(bad("only integer constants"));
            }
            if !matches!(fs[2], V::Nil) {
                return Err(bad("write integer constants without a suffix"));
            }
            let t = fs[1].dump().replace('_', "");
            let v: i128 = t.parse().map_err(|_| bad("integer constant"))?;
            Ok((None, v))
        }
        "Unary" if fs[0].dump() == "-" => {
            let (a, k) = side(&fs[1], post)?;
            if a.is_some() {
                return Err(bad("negated argument"));
            }
            Ok((None, -k))
        }
        "Path" => {
            let segs: Vec<String> = match &fs[0] {
                V::L(xs) => xs.iter().map(|x| x.dump()).collect(),
                _ => vec![],
            };
            if segs.len() != 1 {
                return Err(bad("only plain argument names"));
            }
            if segs[0] == "result" {
                if !post {
                    return Err(("E0074", "`result` can only be written in `post`".to_string()));
                }
                return Ok((Some(Atom::Result), 0));
            }
            Ok((Some(Atom::Param(segs[0].clone())), 0))
        }
        // `v.len()` は、`v` が局所の名前のとき `Call (Path [v len])` に読まれる。
        "Call" | "MCall" => {
            let (recv, name, args) = if n == "Call" {
                let Some(("Path", pf)) = node(&fs[0]) else { return Err(bad("only `.len()` may be called")) };
                let segs: Vec<String> = match &pf[0] {
                    V::L(xs) => xs.iter().map(|x| x.dump()).collect(),
                    _ => vec![],
                };
                if segs.len() != 2 {
                    return Err(bad("only `x.len()` of an argument"));
                }
                (segs[0].clone(), segs[1].clone(), &fs[1])
            } else {
                let Some(("Path", pf)) = node(&fs[0]) else { return Err(bad("only `x.len()` of an argument")) };
                let segs: Vec<String> = match &pf[0] {
                    V::L(xs) => xs.iter().map(|x| x.dump()).collect(),
                    _ => vec![],
                };
                if segs.len() != 1 {
                    return Err(bad("only `x.len()` of an argument"));
                }
                (segs[0].clone(), fs[1].dump(), &fs[2])
            };
            if name != "len" || !matches!(args, V::L(a) if a.is_empty()) {
                return Err(bad("only `.len()` may be called"));
            }
            if recv == "result" {
                if !post {
                    return Err(("E0074", "`result` can only be written in `post`".to_string()));
                }
                Ok((Some(Atom::ResultLen), 0))
            } else {
                Ok((Some(Atom::Len(recv)), 0))
            }
        }
        "Bin" => {
            let op = fs[0].dump();
            if op != "+" && op != "-" {
                return Err(bad("only `+` and `-` with a constant"));
            }
            let (la, lk) = side(&fs[1], post)?;
            let (ra, rk) = side(&fs[2], post)?;
            match (la, ra, op.as_str()) {
                (Some(a), None, "+") => Ok((Some(a), lk + rk)),
                (Some(a), None, _) => Ok((Some(a), lk - rk)),
                (None, Some(a), "+") => Ok((Some(a), lk + rk)),
                (None, None, "+") => Ok((None, lk + rk)),
                (None, None, _) => Ok((None, lk - rk)),
                _ => Err(bad("sums and differences of two arguments are not linear terms of one atom")),
            }
        }
        _ => Err(bad("this expression")),
    }
}

fn collect(e: &V, post: bool, out: &mut Vec<Term>) -> Result<(), CErr> {
    let Some((n, fs)) = node(e) else { return Err(bad("this expression")) };
    if n == "Paren" {
        return collect(&fs[0], post, out);
    }
    if n != "Bin" {
        return Err(bad("this expression"));
    }
    let op = fs[0].dump();
    if op == "&&" {
        collect(&fs[1], post, out)?;
        return collect(&fs[2], post, out);
    }
    let op: &'static str = match op.as_str() {
        "<" => "<",
        "<=" => "<=",
        ">" => ">",
        ">=" => ">=",
        "==" => "==",
        "!=" => "!=",
        _ => return Err(bad("only comparisons and `&&`")),
    };
    let mut l = side(&fs[1], post)?;
    let mut r = side(&fs[2], post)?;
    let mut op = op;
    if l.0.is_none() && r.0.is_none() {
        return Err(bad("a comparison of two constants"));
    }
    if l.0.is_none() {
        std::mem::swap(&mut l, &mut r);
        op = flip(op);
    }
    if r.0.is_some() && (op == ">" || op == ">=") {
        std::mem::swap(&mut l, &mut r);
        op = flip(op);
    }
    let (la, lk) = l;
    let (ra, rk) = r;
    let mut t = Term { lhs: la.unwrap(), op, rhs: ra, k: rk - lk };
    // `==` / `!=` の原子どうしは名前の順に並べる (`a == b + k` と `b == a - k` は同じ)。
    if t.rhs.is_some() && (t.op == "==" || t.op == "!=") && t.rhs.as_ref().unwrap() < &t.lhs {
        let r = t.rhs.take().unwrap();
        t.rhs = Some(std::mem::replace(&mut t.lhs, r));
        t.k = -t.k;
    }
    out.push(t);
    Ok(())
}

/// 式 `e` (`&&` でつないだ比較) を正規形の項の列にする。`post` なら `result` が書ける。
pub fn terms_of(e: &V, post: bool) -> Result<Vec<Term>, CErr> {
    let mut out = vec![];
    collect(e, post, &mut out)?;
    Ok(out)
}

/// 継続行の見出し (`pre` / `post`) と式の文面に分ける。字下げは 2 桁ちょうど。
pub fn split_line(l: &str) -> Option<(&'static str, String)> {
    for (kw, name) in [("  pre ", "pre"), ("  post ", "post")] {
        if let Some(rest) = l.strip_prefix(kw) {
            // 本体の文 (4 桁以上の字下げ) と区別する: 見出しの後ろが空白で始まらないこと。
            if !rest.starts_with(' ') {
                // 列を保つため、見出しを空白に置き換えた文面を返す。
                return Some((name, format!("{}{}", " ".repeat(kw.len()), rest)));
            }
        }
    }
    None
}

/// 引数・戻り値の型から、`x OP 定数` が 1 つの値の定数の範囲 (範囲型を案内する形) か。
/// 原子が引数 (または `result`) で、右辺が定数、比較が順序か `==` のとき。`!=` と `len()` は範囲ではない。
pub fn is_const_range(t: &Term) -> bool {
    t.rhs.is_none() && matches!(t.lhs, Atom::Param(_) | Atom::Result) && t.op != "!="
}
