//! `panics never` の関数で整数の `+` / `-` を許す範囲の証明 (4.1 の算術、2026-11-26 の決定 案 C)。
//! 関数の中・構文の形だけ・流れに沿う・迷えば証明しない (fail-closed)。
//! 証明する形:
//! - `i + 1` (と `1 + i`): 直前に支配する条件 `i < n` (`while` の条件、`if` の then / `else` の経路、`&&` の右) が成り立つとき。
//! - `x - k` (k は整数リテラル): `x >= k`・`x > k - 1`・`k <= x`・`x > 0` (k = 1)、符号なしなら `x != 0` のあと。
//! 間にその変数への代入・`&mut` の借用があれば事実は消える。項は局所の名前だけ (`v.len()` は呼ぶたびに値が変わりうるので `+` / `-` の証明では項にしない。AR2)。契約の証明 (`pre` / `post`) だけは、入口のままの共有の `&[T]` の引数 `v` の `v.len()` (長さは書き換わらない) を項 `v.len()` として読む。
//! 掛け算・割り算・剰余は証明しない。
//! ここは前段の判定で、受理を決めるが信頼の土台ではない。KIR の検算器 (`kverify::arith`) が、下ろした `Trap` の `+` / `-` ごとに
//! 支配する分岐の条件から溢れないことを SSA の値で確かめ直し、確かめられなければ関数を拒む (A-1)。

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::check::{children, is_nil, items, nf, nline, nname, pat_binds, st, strs};
use crate::parser::{nid, V};
use crate::kir::{cc_bounds, cc_flip, cc_holds, CSide, Cc, FSide};
use crate::program::{Def, Program, Resolved, Target};

/// 証明できる所の `wrapping_add` / `wrapping_sub` を誤り (E4037) にするか。`ksn fix` が `+` / `-` に直す。コーパスの書き換えが終わったので true (段 A-2)。
pub const PROVEN_WRAPPING_IS_ERROR: bool = true;

/// 範囲の証明を使うか。切っていた理由 (AR1: else が抜ける形の後の事実、AR2: 受け手の型を見ない len / is_empty、AR4: 証明した `+`/`-` を KIR が下ろせない。
/// arith-range-proof.md) は、AR1 を直し、AR2 の形 (`v.len()` の項) を取り除き、AR4 を `Trap` のまま下ろして検算器が確かめる形で解いたので入れた (段 A-2)。
pub const ENABLED: bool = true;

/// 証明できた節点。
#[derive(Clone, Debug)]
pub struct Site {
    /// 符号なしの整数でだけ成り立つ証明か (`x != 0` からの `x - 1`)。
    pub unsigned_only: bool,
    /// `x.wrapping_add(c)` / `x.wrapping_sub(k)` の形なら、(位置, 受け手の文面, "add"/"sub", リテラル)。
    pub wrap: Option<(usize, String, &'static str, String)>,
}

/// `ksn fix` が読む、証明できる `wrapping_*` の場所 (ファイル, 位置, 受け手, 演算, リテラル)。
pub static WRAP_SITES: Mutex<Vec<(String, usize, String, &'static str, String)>> = Mutex::new(Vec::new());

#[derive(Clone, Default)]
struct Facts {
    lt: HashSet<String>,
    ge: HashMap<String, u128>,
    ge_u: HashMap<String, u128>,
    locals: HashSet<String>,
    /// `x <= n` の上限 (契約の `pre` の証明。数学上の整数)。
    hi: HashMap<String, i128>,
    /// `x != k`。
    ne: HashSet<(String, i128)>,
    /// `a < b` / `a <= b` (局所の名前の対)。
    lt_rel: HashSet<(String, String)>,
    le_rel: HashSet<(String, String)>,
    /// 入口の値のままの引数 (代入・同名の束縛で消える。`post` の `result` の式と引数を結ぶ)。
    ent: HashSet<String>,
}

/// 契約の項の片辺: 名前 ± 定数、または定数。
#[derive(Clone)]
enum FL {
    N(String, i128),
    C(i128),
}

impl FL {
    fn shift(&self, k: i128) -> FL {
        match self {
            FL::N(x, a) => FL::N(x.clone(), a + k),
            FL::C(a) => FL::C(a + k),
        }
    }
}

impl Facts {
    fn remove_key(&mut self, k: &str) {
        self.remove_one(k);
        // `v` を書き換える・束縛し直すと `v.len()` の事実も消える。
        self.remove_one(&format!("{k}.len()"));
    }
    fn remove_one(&mut self, k: &str) {
        self.lt.remove(k);
        self.ge.remove(k);
        self.ge_u.remove(k);
        self.hi.remove(k);
        self.ent.remove(k);
        self.ne.retain(|(n, _)| n != k);
        self.lt_rel.retain(|(a, b)| a != k && b != k);
        self.le_rel.retain(|(a, b)| a != k && b != k);
    }
    fn remove_all(&mut self, ks: &HashSet<String>) {
        for k in ks {
            self.remove_key(k);
        }
    }
    fn minus(&self, ks: &HashSet<String>) -> Facts {
        let mut f = self.clone();
        f.remove_all(ks);
        f
    }
    fn add_ge(&mut self, k: String, v: u128) {
        let e = self.ge.entry(k).or_insert(0);
        *e = (*e).max(v);
    }
}

fn lit_i(e: &V) -> Option<i128> {
    lit_u(e).and_then(|n| i128::try_from(n).ok())
}

fn lit_u(e: &V) -> Option<u128> {
    if nname(e) != "Lit" || !matches!(st(&nf(e)[0]).as_str(), "int" | "byte") {
        return None;
    }
    // バイトリテラル `b'0'` は符号なし 8 ビットの整数 (値は 10 進の文字コード)。`c >= b'0'` の守りから `c - b'0'` を示す。
    let t = st(&nf(e)[1]).replace('_', "");
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

fn path1(e: &V) -> Option<String> {
    if nname(e) != "Path" {
        return None;
    }
    let s = strs(&nf(e)[0]);
    (s.len() == 1).then(|| s[0].clone())
}

/// 項の鍵: 局所の名前 `x` だけ。`v.len()` は呼ぶたびに値が変わりうる (利用者の型の `len`・内部可変) ので項にしない (AR2)。
fn key(e: &V) -> Option<String> {
    path1(e)
}

fn is_local_key(k: &str, f: &Facts, poison: &HashSet<String>) -> bool {
    // `v.len()` の鍵は、`v` が閉包に触られていないときだけ。
    f.locals.contains(k) && !poison.contains(k) && k.strip_suffix(".len()").map_or(true, |b| !poison.contains(b))
}

fn root_name(t: &V) -> Option<String> {
    match nname(t) {
        "Path" => strs(&nf(t)[0]).first().cloned(),
        "Field" | "Index" => root_name(&nf(t)[0]),
        "Unary" => root_name(&nf(t)[1]),
        "Paren" => root_name(&nf(t)[0]),
        _ => None,
    }
}

/// 部分木が変えうる鍵の集合。代入の根・`&mut` の根。
fn kills(e: &V, out: &mut HashSet<String>) {
    let root = root_name;
    let f = nf(e);
    match nname(e) {
        "Assign" => {
            if let Some(r) = root(&f[0]) {
                out.insert(r);
            }
        }
        "Unary" if st(&f[0]) == "&mut" => {
            if let Some(r) = root(&f[1]) {
                out.insert(r);
            }
        }
        _ => {}
    }
    for c in children(e) {
        kills(c, out);
    }
}

fn kills_of(e: &V) -> HashSet<String> {
    let mut s = HashSet::new();
    kills(e, &mut s);
    s
}

fn negate(op: &str) -> &'static str {
    match op {
        "<" => ">=",
        "<=" => ">",
        ">" => "<=",
        ">=" => "<",
        "==" => "!=",
        _ => "==",
    }
}

struct W<'a> {
    poison: HashSet<String>,
    out: HashMap<u32, Site>,
    file: String,
    never: bool,
    p: &'a Program,
    /// 共有の `&[T]` の引数の名前 (`len()` が関数の間変わらない値。前段は `v.len()` をこの名前の項として読む)。
    slices: HashSet<String>,
    /// 自分の `post` (KIR の項) と引数の名前。`post` を示す必要があるとき (`never` で `post` がある) だけ `Some`。
    post: Option<(Vec<crate::kir::CTerm>, Vec<String>)>,
    /// 全部の出口で `post` が示せているか (出口の形が読めない・`?` があるときは偽)。
    post_ok: bool,
}

impl W<'_> {
    /// 条件 `c` が `truth` のときに成り立つ事実を足す。
    fn facts(&self, c: &V, truth: bool, f: &mut Facts) {
        let a = nf(c);
        match nname(c) {
            "Unary" if st(&a[0]) == "!" => self.facts(&a[1], !truth, f),
            "Bin" => {
                let op = st(&a[0]);
                match op.as_str() {
                    "&&" => {
                        if truth {
                            self.facts(&a[1], true, f);
                            self.facts(&a[2], true, f);
                        }
                    }
                    "||" => {
                        if !truth {
                            self.facts(&a[1], false, f);
                            self.facts(&a[2], false, f);
                        }
                    }
                    "<" | "<=" | ">" | ">=" | "==" | "!=" => {
                        let op = if truth { op.as_str() } else { negate(&op) };
                        self.cmp(op, &a[1], &a[2], f);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// 引数 `n` が入口のままの共有の `&[T]` なら、その `len()` の項の鍵 `n.len()`。長さはファットポインタ (検算器では `field v, +8`) の値で、書き換わらない。
    fn len_name(&self, n: &str, f: &Facts) -> Option<String> {
        let k = format!("{n}.len()");
        (self.slices.contains(n) && f.ent.contains(n) && is_local_key(&k, f, &self.poison)).then_some(k)
    }

    /// 式 `v.len()` (`v` は共有の `&[T]` の入口の引数) の項の鍵。
    fn len_key(&self, e: &V, f: &Facts) -> Option<String> {
        let a = nf(e);
        let n = match nname(e) {
            "MCall" if st(&a[1]) == "len" && items(&a[2]).is_empty() => path1(&a[0])?,
            "Call" if nname(&a[0]) == "Path" && items(&a[1]).is_empty() => {
                let s = strs(&nf(&a[0])[0]);
                (s.len() == 2 && s[1] == "len").then(|| s[0].clone())?
            }
            _ => return None,
        };
        self.len_name(&n, f)
    }

    fn cmp(&self, op: &str, a: &V, b: &V, f: &mut Facts) {
        match op {
            ">" => self.cmp("<", b, a, f),
            ">=" => self.cmp("<=", b, a, f),
            "<" => {
                // a < b: a + 1 は溢れない。a が (リテラル k なら) b >= k + 1。
                self.rel(Cc::Lt, a, b, f);
                if let Some(k) = key(a) {
                    if is_local_key(&k, f, &self.poison) {
                        f.lt.insert(k);
                    }
                }
                if let (Some(n), Some(k)) = (lit_u(a), key(b)) {
                    if is_local_key(&k, f, &self.poison) {
                        f.add_ge(k, n + 1);
                    }
                } else if let Some(k) = key(b) {
                    // `a < b` で a が (符号なしなら 0 以上の) 式: 符号なしの型でだけ b >= 1 (`b - 1` が溢れない)。
                    if is_local_key(&k, f, &self.poison) {
                        let e = f.ge_u.entry(k).or_insert(0);
                        *e = (*e).max(1);
                    }
                }
            }
            "<=" => {
                // a <= b: a がリテラル k なら b >= k。
                self.rel(Cc::Le, a, b, f);
                if let (Some(n), Some(k)) = (lit_u(a), key(b)) {
                    if is_local_key(&k, f, &self.poison) {
                        f.add_ge(k, n);
                    }
                }
            }
            "==" => self.rel(Cc::Eq, a, b, f),
            "!=" => {
                self.rel(Cc::Ne, a, b, f);
                for (x, y) in [(a, b), (b, a)] {
                    if lit_u(x) == Some(0) {
                        if let Some(k) = key(y) {
                            if is_local_key(&k, f, &self.poison) {
                                let e = f.ge_u.entry(k).or_insert(0);
                                *e = (*e).max(1);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// 契約の証明のための事実 (名前どうしの関係・名前と定数の関係)。`a cc b` が成り立つときに足す。
    fn rel(&self, cc: Cc, a: &V, b: &V, f: &mut Facts) {
        let name = |e: &V, f: &Facts| self.len_key(e, f).or_else(|| key(e).filter(|k| is_local_key(k, f, &self.poison)));
        match (name(a, f), name(b, f), lit_i(a), lit_i(b)) {
            (Some(x), Some(y), _, _) if x != y => match cc {
                Cc::Lt => {
                    f.lt_rel.insert((x, y));
                }
                Cc::Le => {
                    f.le_rel.insert((x, y));
                }
                Cc::Eq => {
                    f.le_rel.insert((x.clone(), y.clone()));
                    f.le_rel.insert((y, x));
                }
                _ => {}
            },
            (Some(x), None, _, Some(k)) => Self::bound(cc, x, k, f),
            (None, Some(y), Some(k), _) => Self::bound(cc_flip(cc), y, k, f),
            _ => {}
        }
    }

    /// `x cc k` を事実にする。
    fn bound(cc: Cc, x: String, k: i128, f: &mut Facts) {
        let (lo, hi) = cc_bounds(cc, k);
        if let Some(h) = hi {
            let e = f.hi.entry(x.clone()).or_insert(h);
            *e = (*e).min(h);
        }
        if let Some(l) = lo.filter(|&l| l > 0) {
            f.add_ge(x.clone(), l as u128);
        }
        if cc == Cc::Ne {
            if k == 0 {
                let e = f.ge_u.entry(x.clone()).or_insert(0);
                *e = (*e).max(1);
            }
            f.ne.insert((x, k));
        }
    }

    /// 契約の `pre` を入口の事実にする (検算器と同じ導出 `CTerm::entry_facts`)。
    fn seed(&self, t: &crate::kir::CTerm, names: &[String], f: &mut Facts) {
        let ok: HashSet<String> = names.iter().filter(|n| is_local_key(n, f, &self.poison)).cloned().collect();
        let nm = |i: usize| names.get(i).filter(|n| ok.contains(*n)).cloned();
        for (cc, l, r) in t.entry_facts() {
            let FSide::P(i) = l else { continue };
            let Some(x) = nm(i) else { continue };
            match r {
                FSide::P(j) => {
                    let Some(y) = nm(j) else { continue };
                    match cc {
                        Cc::Lt => {
                            f.lt_rel.insert((x.clone(), y));
                            f.lt.insert(x);
                        }
                        Cc::Le => {
                            f.le_rel.insert((x, y));
                        }
                        Cc::Gt => {
                            f.lt_rel.insert((y, x));
                        }
                        Cc::Ge => {
                            f.le_rel.insert((y, x));
                        }
                        _ => {}
                    }
                }
                FSide::K(k) => Self::bound(cc, x, k, f),
            }
        }
    }

    /// 引数の式を契約の片辺にする: 局所の名前か整数のリテラルだけ。
    fn arg_lin(&self, e: &V, f: &Facts) -> Option<FL> {
        if let Some(k) = lit_i(e) {
            return Some(FL::C(k));
        }
        key(e).filter(|k| is_local_key(k, f, &self.poison)).map(|k| FL::N(k, 0))
    }

    /// 項 `l cc r` が `f` の事実から言えるか (検算器の `term_holds` の部分集合)。
    fn holds(cc: Cc, l: &FL, r: &FL, f: &Facts) -> bool {
        match (l, r) {
            (FL::C(a), FL::C(b)) => cc_holds(cc, Some(*a), Some(*a), *b),
            (FL::N(x, a), FL::N(y, b)) => {
                let (mut lo, mut hi) = if x == y { (Some(0), Some(0)) } else { (None, None) };
                if f.lt_rel.contains(&(x.clone(), y.clone())) {
                    hi = Some(-1);
                } else if f.le_rel.contains(&(x.clone(), y.clone())) {
                    hi = Some(0);
                }
                if f.lt_rel.contains(&(y.clone(), x.clone())) {
                    lo = Some(1);
                } else if f.le_rel.contains(&(y.clone(), x.clone())) {
                    lo = Some(0);
                }
                cc_holds(cc, lo, hi, b - a)
            }
            (FL::N(x, a), FL::C(k)) => Self::var_holds(cc, x, k - a, f),
            (FL::C(k), FL::N(y, b)) => Self::var_holds(cc_flip(cc), y, k - b, f),
        }
    }

    fn var_holds(cc: Cc, x: &str, d: i128, f: &Facts) -> bool {
        if cc == Cc::Ne && f.ne.contains(&(x.to_string(), d)) {
            return true;
        }
        let lo = f.ge.get(x).and_then(|&g| i128::try_from(g).ok());
        cc_holds(cc, lo, f.hi.get(x).copied(), d)
    }

    /// 呼び出し `callee(args)` の呼び先の `pre` が全部、今の事実から言えるか。
    fn call_pre_proven(&self, e: &V, f: &Facts) -> bool {
        let a = nf(e);
        if nname(&a[0]) != "Path" {
            return false;
        }
        let Some(Resolved { target: Target::Fn(i), .. }) = self.p.resolve(&strs(&nf(&a[0])[0]), &self.file) else { return false };
        let cd = &self.p.defs[i];
        let args = items(&a[1]);
        if cd.pre.is_empty() || cd.params.len() != args.len() {
            return false;
        }
        let names: Vec<String> = cd.params.iter().map(|(p, _)| p.clone()).collect();
        cd.pre.iter().all(|t| {
            let t = t.to_kir(&names);
            let sub = |s: CSide| match s {
                CSide::Param(k, o) => args.get(k).and_then(|x| self.arg_lin(x, f)).map(|l| l.shift(o)),
                CSide::Const(k) => Some(FL::C(k)),
                // `&[T]` の入口の引数をそのまま渡すときだけ、その `len()` が項になる。
                CSide::Len(k, o) => args.get(k).and_then(path1).and_then(|n| self.len_name(&n, f)).map(|n| FL::N(n, o)),
                _ => None,
            };
            matches!((sub(t.l), sub(t.r)), (Some(l), Some(r)) if Self::holds(t.cc, &l, &r, f))
        })
    }

    /// 出口の値 `e` で `post` の全項が言えるかを確かめ、言えなければ `post_ok` を偽にする。値は引数のまま (`x`)・`x ± 整数`・整数だけ読む。
    fn exit(&mut self, e: &V, f: &Facts) {
        let Some((terms, names)) = self.post.clone() else { return };
        let param = |n: &str| (f.ent.contains(n) && is_local_key(n, f, &self.poison)).then(|| n.to_string());
        let res: Option<FL> = (|| {
            let a = nf(e);
            match nname(e) {
                "Lit" => lit_i(e).map(FL::C),
                "Path" => param(&key(e)?).map(|n| FL::N(n, 0)),
                "Bin" if st(&a[0]) == "+" => match (key(&a[1]), lit_i(&a[2]), lit_i(&a[1]), key(&a[2])) {
                    (Some(x), Some(k), _, _) | (_, _, Some(k), Some(x)) => param(&x).map(|n| FL::N(n, k)),
                    _ => None,
                },
                "Bin" if st(&a[0]) == "-" => param(&key(&a[1])?).and_then(|n| lit_i(&a[2]).map(|k| FL::N(n, -k))),
                _ => None,
            }
        })();
        let ok = res.is_some_and(|res| {
            terms.iter().all(|t| {
                let sub = |s: CSide| match s {
                    CSide::Param(k, o) => names.get(k).and_then(|n| param(n)).map(|n| FL::N(n, o)),
                    CSide::Result(o) => Some(res.shift(o)),
                    CSide::Const(k) => Some(FL::C(k)),
                    CSide::Len(k, o) => names.get(k).and_then(|n| self.len_name(n, f)).map(|n| FL::N(n, o)),
                };
                matches!((sub(t.l), sub(t.r)), (Some(l), Some(r)) if Self::holds(t.cc, &l, &r, f))
            })
        });
        self.post_ok &= ok;
    }

    /// 本体の値の位置 (`Block` の最後の式・`if` / `else` の枝) の出口を辿る。`return` は `expr` が見る。
    fn tail(&mut self, e: &V, f: &Facts) {
        match nname(e) {
            "Block" => {
                let Some((last, init)) = items(&nf(e)[0]).split_last() else { return self.post_ok = false };
                let g = self.block(init, f.clone());
                if nname(last) == "ExprStmt" {
                    self.tail(&nf(last)[0], &g);
                } else {
                    self.post_ok = false;
                }
            }
            "If" => {
                let a = nf(e);
                if is_nil(&a[2]) {
                    return self.post_ok = false;
                }
                let kc = kills_of(&a[0]);
                let base = f.minus(&kc);
                let mut t = base.clone();
                self.facts(&a[0], true, &mut t);
                t.remove_all(&kc);
                self.tail(&a[1], &t);
                let mut el = base;
                self.facts(&a[0], false, &mut el);
                el.remove_all(&kc);
                self.tail(&a[2], &el);
            }
            "Return" => {}
            _ => self.exit(e, f),
        }
    }

    /// `l + c` / `l - c` の証明 (`l` と `c` は演算子の両辺。`add` なら足し算)。
    fn prove(&self, add: bool, l: &V, r: &V, f: &Facts) -> Option<bool> {
        if add {
            for (x, y) in [(l, r), (r, l)] {
                if lit_u(y) == Some(1) {
                    if let Some(k) = key(x) {
                        if f.lt.contains(&k) && is_local_key(&k, f, &self.poison) {
                            return Some(false);
                        }
                    }
                }
            }
            None
        } else {
            let n = lit_u(r)?;
            let k = key(l)?;
            if !is_local_key(&k, f, &self.poison) {
                return None;
            }
            if f.ge.get(&k).is_some_and(|&g| g >= n) {
                return Some(false);
            }
            if f.ge_u.get(&k).is_some_and(|&g| g >= n) {
                return Some(true);
            }
            None
        }
    }

    fn site(&mut self, e: &V, unsigned_only: bool, wrap: Option<(String, &'static str, String)>) {
        let id = nid(e);
        if id == 0 {
            return;
        }
        let wrap = wrap.map(|(r, o, l)| (nline(e), r, o, l));
        if let (Some(w), true) = (&wrap, self.never && !unsigned_only) {
            WRAP_SITES.lock().unwrap().push((self.file.clone(), w.0, w.1.clone(), w.2, w.3.clone()));
        }
        self.out.insert(id, Site { unsigned_only, wrap });
    }

    fn node_proof(&mut self, e: &V, f: &Facts) {
        let a = nf(e);
        match nname(e) {
            "Bin" if matches!(st(&a[0]).as_str(), "+" | "-") => {
                if let Some(u) = self.prove(st(&a[0]) == "+", &a[1], &a[2], f) {
                    self.site(e, u, None);
                }
            }
            "Call" | "MCall" => {
                if self.never && nname(e) == "Call" && self.call_pre_proven(e, f) {
                    self.site(e, false, None);
                    return;
                }
                let (recv_text, recv_e, name, args): (String, Option<&V>, String, &[V]) = if nname(e) == "Call" && nname(&a[0]) == "Path" {
                    let s = strs(&nf(&a[0])[0]);
                    if s.len() != 2 {
                        return;
                    }
                    (s[0].clone(), None, s[1].clone(), items(&a[1]))
                } else if nname(e) == "MCall" {
                    let Some(t) = path1(&a[0]) else { return };
                    (t, Some(&a[0]), st(&a[1]), items(&a[2]))
                } else {
                    return;
                };
                let (add, op) = match name.as_str() {
                    "wrapping_add" => (true, "add"),
                    "wrapping_sub" => (false, "sub"),
                    _ => return,
                };
                if args.len() != 1 {
                    return;
                }
                let lit = &args[0];
                if lit_u(lit).is_none() {
                    return;
                }
                let lit_text = st(&nf(lit)[1]);
                // 受け手の項: `x` か `v.len()`
                let recv_key = match recv_e {
                    Some(r) => key(r),
                    None => Some(recv_text.clone()),
                };
                let Some(rk) = recv_key else { return };
                let proven = if add {
                    lit_u(lit) == Some(1) && f.lt.contains(&rk) && is_local_key(&rk, f, &self.poison)
                } else {
                    let n = lit_u(lit).unwrap_or(u128::MAX);
                    if !is_local_key(&rk, f, &self.poison) {
                        return;
                    }
                    if f.ge.get(&rk).is_some_and(|&g| g >= n) {
                        self.site(e, false, Some((recv_text, op, lit_text)));
                        return;
                    }
                    if f.ge_u.get(&rk).is_some_and(|&g| g >= n) {
                        self.site(e, true, Some((recv_text, op, lit_text)));
                    }
                    return;
                };
                if proven {
                    self.site(e, false, Some((recv_text, op, lit_text)));
                }
            }
            _ => {}
        }
    }

    fn diverges(b: &V) -> bool {
        let last = match nname(b) {
            "Block" => items(&nf(b)[0]).last(),
            _ => return false,
        };
        let Some(s) = last else { return false };
        let inner = if nname(s) == "ExprStmt" { &nf(s)[0] } else { return false };
        matches!(nname(inner), "Return" | "Break" | "Continue")
    }

    fn block(&mut self, stmts: &[V], mut f: Facts) -> Facts {
        for s in stmts {
            let a = nf(s);
            match nname(s) {
                "Let" => {
                    self.expr(&a[3], &f);
                    f.remove_all(&kills_of(&a[3]));
                    let mut bs = vec![];
                    pat_binds(&a[0], &mut bs);
                    for b in bs {
                        f.remove_key(&b);
                        f.locals.insert(b);
                    }
                }
                "Assign" => {
                    self.expr(&a[1], &f);
                    self.expr(&a[0], &f);
                    f.remove_all(&kills_of(s));
                }
                "ExprStmt" => {
                    let e = &a[0];
                    self.expr(e, &f);
                    let k = kills_of(e);
                    f.remove_all(&k);
                    if nname(e) == "If" {
                        let c = nf(e);
                        let kc = kills_of(&c[0]);
                        let mut g = Facts { locals: f.locals.clone(), ..Facts::default() };
                        if is_nil(&c[2]) && Self::diverges(&c[1]) {
                            self.facts(&c[0], false, &mut g);
                        } else if !is_nil(&c[2]) && Self::diverges(&c[2]) && !Self::diverges(&c[1]) {
                            self.facts(&c[0], true, &mut g);
                            // then の中で変えた名前の事実は if の後ろに残らない (AR1)。
                            g.remove_all(&kills_of(&c[1]));
                        }
                        g.remove_all(&kc);
                        for k in g.lt {
                            f.lt.insert(k);
                        }
                        f.lt_rel.extend(g.lt_rel);
                        f.le_rel.extend(g.le_rel);
                        f.ne.extend(g.ne);
                        for (k, v) in g.hi {
                            let e = f.hi.entry(k).or_insert(v);
                            *e = (*e).min(v);
                        }
                        for (k, v) in g.ge {
                            f.add_ge(k, v);
                        }
                        for (k, v) in g.ge_u {
                            let e = f.ge_u.entry(k).or_insert(0);
                            *e = (*e).max(v);
                        }
                    }
                }
                _ => {
                    self.expr(s, &f);
                    f.remove_all(&kills_of(s));
                }
            }
        }
        f
    }

    fn expr(&mut self, e: &V, f: &Facts) {
        self.node_proof(e, f);
        let a = nf(e);
        match nname(e) {
            "Return" if self.post.is_some() => {
                if is_nil(&a[0]) {
                    self.post_ok = false;
                } else {
                    self.exit(&a[0], f);
                }
            }
            // `?` は関数から抜ける出口になるが値の形を読まない。
            "Try" => self.post_ok = false,
            _ => {}
        }
        match nname(e) {
            "Block" => {
                self.block(items(&a[0]), f.clone());
            }
            "If" => {
                self.expr(&a[0], f);
                let kc = kills_of(&a[0]);
                let base = f.minus(&kc);
                let mut t = base.clone();
                self.facts(&a[0], true, &mut t);
                t.remove_all(&kc);
                self.expr(&a[1], &t);
                if !is_nil(&a[2]) {
                    let mut el = base;
                    self.facts(&a[0], false, &mut el);
                    el.remove_all(&kc);
                    self.expr(&a[2], &el);
                }
            }
            "While" => {
                let k = kills_of(e);
                let entry = f.minus(&k);
                self.expr(&a[0], &entry);
                let kc = kills_of(&a[0]);
                let mut body = entry;
                self.facts(&a[0], true, &mut body);
                body.remove_all(&kc);
                self.expr(&a[1], &body);
            }
            "Loop" => {
                let entry = f.minus(&kills_of(e));
                self.expr(&a[0], &entry);
            }
            "For" => {
                self.expr(&a[1], f);
                let mut entry = f.minus(&kills_of(e));
                let mut bs = vec![];
                pat_binds(&a[0], &mut bs);
                for b in bs.iter() {
                    entry.remove_key(b);
                    entry.locals.insert(b.clone());
                }
                // `for i in core.iter.range(a, b)`: 本体の `i` は `i < b` なので `i + 1` は溢れない (下ろしは `i < end` の分岐で、検算器が同じ事実を確かめる)。
                if let ("PBind", [i], "Call") = (nname(&a[0]), bs.as_slice(), nname(&a[1])) {
                    let c = nf(&a[1]);
                    if nname(&c[0]) == "Path" && strs(&nf(&c[0])[0]) == ["core", "iter", "range"] && items(&c[1]).len() == 2 && is_local_key(i, &entry, &self.poison) {
                        entry.lt.insert(i.clone());
                    }
                }
                self.expr(&a[2], &entry);
            }
            "Match" => {
                self.expr(&a[0], f);
                let base = f.minus(&kills_of(&a[0]));
                for arm in items(&a[1]) {
                    let xs = items(arm);
                    let mut g = base.clone();
                    let mut bs = vec![];
                    if let Some(p) = xs.first() {
                        pat_binds(p, &mut bs);
                    }
                    for b in bs {
                        g.remove_key(&b);
                        g.locals.insert(b);
                    }
                    let ka: HashSet<String> = xs.iter().skip(1).flat_map(|x| kills_of(x)).collect();
                    let _ = ka;
                    for x in xs.iter().skip(1) {
                        self.expr(x, &g);
                    }
                }
            }
            "Closure" => {
                let mut g = Facts::default();
                g.locals = f.locals.clone();
                for c in children(e) {
                    if !crate::check::is_pat(c) {
                        self.expr(c, &g);
                    }
                }
            }
            "Bin" if matches!(st(&a[0]).as_str(), "&&" | "||") => {
                self.expr(&a[1], f);
                let kc = kills_of(&a[1]);
                let mut g = f.minus(&kc);
                self.facts(&a[1], st(&a[0]) == "&&", &mut g);
                g.remove_all(&kc);
                self.expr(&a[2], &g);
            }
            _ => {
                let k = kills_of(e);
                let g = if k.is_empty() { f.clone() } else { f.minus(&k) };
                for c in children(e) {
                    self.expr(c, &g);
                }
            }
        }
    }
}

/// 閉包の中で代入・`&mut` される名前 (どの場所でも事実を作らない)。
fn poisoned(body: &V, out: &mut HashSet<String>) {
    if nname(body) == "Closure" {
        for k in kills_of(body) {
            out.insert(k);
        }
        // 閉包が触る名前は KIR では環境 (メモリ) の場所になり、検算器が SSA の値で追えないので、読むだけでも事実を作らない。
        free_names(body, out);
    }
    // 番地を取った (`&x`) 名前は KIR ではメモリの場所になり、読むたびに別の値になるので事実を作らない (検算器が SSA の値で確かめられない形)。
    if nname(body) == "Unary" && st(&nf(body)[0]).starts_with('&') {
        if let Some(r) = root_name(&nf(body)[1]) {
            out.insert(r);
        }
    }
    for c in children(body) {
        poisoned(c, out);
    }
}

/// 部分木に現れる 1 要素の名前 (局所の名前の候補)。
fn free_names(e: &V, out: &mut HashSet<String>) {
    if let Some(n) = path1(e) {
        out.insert(n);
    }
    for c in children(e) {
        free_names(c, out);
    }
}

fn run<'a>(p: &'a Program, d: &Def) -> Option<W<'a>> {
    if !ENABLED {
        return None;
    }
    let body = d.body.as_ref()?;
    // 中断する関数は枠 (メモリ) に値を移す状態機械に直されるので、検算器が SSA の値で追えない。証明しない。
    if d.uses.iter().any(|u| u == "suspend") {
        return None;
    }
    let mut poison = HashSet::new();
    poisoned(body, &mut poison);
    let never = crate::check::never_like(d.panics.as_deref());
    let names: Vec<String> = d.params.iter().map(|(n, _)| n.clone()).collect();
    let post = (never && d.kw == "fn" && !d.post.is_empty()).then(|| (d.post.iter().map(|t| t.to_kir(&names)).collect(), names.clone()));
    let slices = d.params.iter().filter(|(_, t)| matches!(t, V::L(x) if matches!(x.as_slice(), [V::S(r), V::B(false), V::L(i), ..] if r == "ref" && matches!(i.first(), Some(V::S(s)) if s == "slice")))).map(|(n, _)| n.clone()).collect();
    let mut w = W { poison, out: HashMap::new(), file: d.file.clone(), never, p, slices, post, post_ok: true };
    let mut f = Facts::default();
    for n in &names {
        f.locals.insert(n.clone());
        if w.slices.contains(n) {
            f.locals.insert(format!("{n}.len()"));
        }
        if !w.poison.contains(n) {
            f.ent.insert(n.clone());
        }
    }
    // `pre` は入口で成り立つ (`panics never` の関数だけ。検算器は同じ導出を入口の事実にする)。
    if never && d.kw == "fn" {
        // `len()` の項は、引数の並びの後ろに足した仮の引数 (`v.len()`) として読む (`CTerm::len_as_param`。検算器と同じ写し)。
        let all: Vec<String> = names.iter().cloned().chain(names.iter().map(|n| format!("{n}.len()"))).collect();
        for t in &d.pre {
            let t = t.to_kir(&names).len_as_param(names.len());
            w.seed(&t, &all, &mut f);
        }
    }
    w.expr(body, &f);
    if w.post.is_some() {
        w.tail(body, &f);
    }
    Some(w)
}

/// 関数 `d` の本体で証明できた `+` / `-` (と `wrapping_*`、契約の `pre` を呼ぶ前に示せた呼び出し) の節点。
pub fn prove(p: &Program, d: &Def) -> HashMap<u32, Site> {
    run(p, d).map(|w| w.out).unwrap_or_default()
}

/// `panics never` の関数の `post` が、全部の出口で入口の `pre` と支配する条件から示せたか。`post` が無ければ真。
pub fn post_proven(p: &Program, d: &Def) -> bool {
    d.post.is_empty() || run(p, d).is_some_and(|w| w.post_ok)
}

/// `ksn fix`: 証明できる `x.wrapping_add(c)` / `x.wrapping_sub(k)` を `x + c` / `x - k` に直す案。
/// 検査 (`check`) が溜めた `WRAP_SITES` を読み、行の文面で見つかる同じ形の数と場所の数が合うときだけ、
/// 式が単独に立つ文脈 (前後の字が優先順位を変えない所) で書き換える。
pub fn wrap_fixes() -> Vec<crate::fixes::Fix> {
    let sites = std::mem::take(&mut *WRAP_SITES.lock().unwrap());
    let mut groups: std::collections::BTreeMap<(String, usize, String, &'static str), usize> = Default::default();
    let mut seen = std::collections::BTreeSet::new();
    for s in sites {
        if !seen.insert(s.clone()) {
            continue;
        }
        let line = crate::parser::unpack_pos(s.1).0;
        *groups.entry((s.0, line, s.2, s.3)).or_insert(0) += 1;
    }
    let mut out = vec![];
    for ((file, line, recv, op), count) in groups {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Some(l) = text.split('\n').nth(line.wrapping_sub(1)) else { continue };
        let needle = format!("{recv}.wrapping_{op}(");
        let ident = |c: char| c.is_alphanumeric() || c == '_';
        let mut found = vec![];
        let mut from = 0;
        while let Some(i) = l[from..].find(&needle) {
            let a = from + i;
            from = a + needle.len();
            let rest = &l[from..];
            let Some(close) = rest.find(')') else { break };
            let arg = &rest[..close];
            if arg.is_empty() || !arg.chars().next().unwrap().is_ascii_digit() || !arg.chars().all(ident) {
                continue;
            }
            let end = from + close + 1;
            let before = l[..a].chars().last();
            if before.is_some_and(|c| ident(c) || c == '.') {
                continue;
            }
            let b = l[..a].trim_end();
            let prev_ok = b.is_empty() || b.ends_with(['=', '<', '>', '(', ',', '[']) || b.ends_with("return") || b.ends_with("if") || b.ends_with("while");
            let after = l[end..].trim_start();
            // 後ろが `.m(..)` の呼び出しなら、`+` / `-` は括弧で包む (`(n - 10u64).wrapping_add(97u64)`)。
            let dot = after.starts_with('.') && !after.starts_with("..");
            let next_ok = after.is_empty() || after.starts_with([')', ',', ']', '}', ';', '{']) || after.starts_with("==") || after.starts_with("!=") || after.starts_with('<') || after.starts_with('>');
            if prev_ok && (next_ok || dot) {
                found.push((a, end, arg.to_string(), dot && !next_ok));
            }
            from = end;
        }
        if found.len() != count || count != l.matches(&needle).count() {
            continue;
        }
        let ci = |byte: usize| l[..byte].chars().count();
        for (a, end, arg, paren) in found {
            out.push(crate::fixes::Fix {
                file: file.clone(),
                line,
                col: ci(a) + 1,
                end_line: line,
                end_col: ci(end) + 1,
                replace: {
                    let e = format!("{} {} {}", recv, if op == "add" { "+" } else { "-" }, arg);
                    if paren { format!("({e})") } else { e }
                },
            });
        }
    }
    out
}
