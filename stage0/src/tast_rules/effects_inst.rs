//! 規則 E: 効果変数・panic 変数の実体化 (仕様 4.3・5.1、設計_型付き検査.md の S4 の条件の「効果変数の実体化」)。
//!
//! 呼び出し先の宣言 `uses [E] panics P` の変数を、次のものから束ねて呼び出し元の宣言と比べる (E4001 / E4002)。
//! - 実引数の関数・クロージャの型の効果 (`F: Fn<.., E, P>` 境界、`fn(..) uses [E] panics P` の仮引数) (`Ty::Closure` の `eff`)
//! - `I: Iterator<T, E, P>` 境界の実引数の型の `Iterator` の impl の効果 (具体的なものだけ)
//! - `dyn Tr<E, P>` 越しのメソッド: トレイトの宣言を `dyn` の実引数で実体化する (スーパートレイトも辿る)
//! - `for x in it` の暗黙の `next` と、`Iterator` 境界の実引数 (アダプタの入れ子も) の `next` の効果
//! - 束縛されない panic 変数 `P` (呼び出し元が同じ `P` を持たなければ E4002)
//!
//! 見るのは TAST の解決先 (`res`)・実引数と受け手の型・`dyn` の実引数だけ。式の形は見ない。クロージャの本体の中の節点は、
//! クロージャの効果として数えるのでここでは見ない。旧い検査 (`types.rs` の `callee_effects`・`for_next_effects`・`dyn_method`、
//! `check.rs` の `violation_effs`) と同じコード・同じ行・同じ文面で出す。

use std::collections::{HashMap, HashSet};

use crate::check::{covers, is_effect_var, is_panic_var, items, st, tag, targ_effs, targ_panic, tel, Diag};
use crate::parser::V;
use crate::program::{Def, Program};
use crate::tast::*;
use crate::types::{from_v, Ty};

/// 呼び出し元の宣言 (`uses` と `panics`。省略は `may`)。
struct Caller<'a> {
    d: &'a Def,
    uses: Vec<String>,
    panics: String,
}

/// 呼び出し元の宣言が callee の実体化した効果を覆うか (旧い検査の `violation_effs`)。
fn violation(c: &Caller, name: &str, uses: &[String], panics: Option<&str>) -> Option<(&'static str, String)> {
    for eff in uses {
        let covered = if is_effect_var(eff) { c.uses.iter().any(|x| x == eff) } else { covers(&c.uses, eff) };
        if !covered {
            return Some(("E4001", format!("{} uses effect `{}` not declared by the caller", name, eff)));
        }
    }
    match panics {
        // `panics may` の呼び出し元は、どちらに実体化される panic 変数も覆う (`never ⊑ may`。EF9b の欄の dyn を総称にした型の `may` のメソッド)。
        Some(pv) if is_panic_var(pv) && c.panics != pv && c.panics != "may" => {
            Some(("E4002", format!("{} may panic (panic variable `{}`) but the caller does not declare `panics {}`", name, pv, pv)))
        }
        Some("may") if crate::check::never_like(Some(&c.panics)) => Some(("E4002", format!("{} may panic but the caller declares {}", name, crate::check::panics_shown(&c.panics)))),
        _ => None,
    }
}

#[derive(Default)]
struct Bind {
    uses: HashMap<String, Vec<String>>,
    panics: HashMap<String, bool>,
    /// 呼び出し元の panic 変数を渡した呼び先の panic 変数 (型に書いた `Router<E2, P2>` の `P2`)。
    pvars: HashMap<String, String>,
}

struct Ck<'a> {
    p: &'a Program,
    c: Caller<'a>,
    found: Vec<(&'static str, String, usize)>,
}

pub(crate) fn strip_refs(t: &Ty) -> Ty {
    let mut t = t.strip().clone();
    while let Ty::Ref(_, x, _) = t {
        t = x.strip().clone();
    }
    t
}

/// 参照と `Box` を外した先 (`&Box<dyn Tr>` の `dyn Tr`)。
fn dyn_of(t: &Ty) -> Ty {
    let mut t = strip_refs(t);
    while let Ty::Named(n, a, _) = &t {
        if n != "alloc.boxed.Box" || a.is_empty() {
            break;
        }
        t = strip_refs(&a[0]);
    }
    t
}

fn fn_effects(at: &Ty) -> Option<(Vec<String>, Option<bool>)> {
    match at {
        Ty::Closure { eff: crate::types::Eff(Some(info)), .. } => Some((info.uses.clone(), info.may)),
        _ => None,
    }
}

pub(crate) fn fn_bound<'a>(d: &'a Def, name: &str) -> Vec<&'a V> {
    let mut out = vec![];
    for g in d.generics.iter().filter(|g| g.0 == "type" && g.1 == name) {
        for b in items(&g.2) {
            if matches!(b, V::L(bx) if st(&bx[0]).starts_with("core.ops.Fn")) {
                out.push(b);
            }
        }
    }
    out
}

pub(crate) fn bound_effects(d: &Def, name: &str) -> Option<(Vec<String>, Option<bool>)> {
    for b in fn_bound(d, name) {
        let targs = items(tel(b, 1));
        let uses = match targs.get(2) {
            Some(v) if tag(v) == "effects" => items(tel(v, 1)).iter().map(st).collect(),
            Some(v) if tag(v) == "named" => {
                let nm = st(tel(v, 1));
                if d.generics.iter().any(|g| g.0 == "uses" && g.1 == nm) {
                    vec![nm]
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        let may = match targs.get(3) {
            Some(v) if tag(v) == "panic" => match st(tel(v, 1)).as_str() {
                "never" => Some(false),
                "may" => Some(true),
                _ => None,
            },
            Some(v) if tag(v) == "named" => {
                let nm = st(tel(v, 1));
                if d.generics.iter().any(|g| g.0 == "panics" && g.1 == nm) {
                    None
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        return Some((uses, may));
    }
    None
}

pub(crate) fn gen_var(d: &Def, v: Option<&V>, kind: &str) -> Option<String> {
    let v = v?;
    if tag(v) != "named" || !items(tel(v, 2)).is_empty() {
        return None;
    }
    let nm = st(tel(v, 1));
    d.generics.iter().any(|g| g.0 == kind && g.1 == nm).then_some(nm)
}

/// 呼び先 `d` の仮引数の型に書いた効果変数・panic 変数 (`self: &T<E, P>` の `E`・`P`) を、実引数の型 `argt` (仮引数 `off` 番目から並ぶ)
/// に書いた効果実引数 (`r: &T<[io.console], may>`) で当てはめる (段 2a の EF9b。欄の dyn を効果変数で総称にした型のメソッド)。
/// 実引数の型に効果実引数が書かれていない (推論した型) ときは当てはめない。実引数の型に書いた変数は、呼び出し元 `caller` の
/// 効果変数・panic 変数のときだけ使う (呼び先の戻り値の型に残る、ほかの関数の変数の名前は当てはめない)。
pub(crate) fn targ_binds(caller: &Def, d: &Def, off: usize, argt: &[Ty]) -> (HashMap<String, Vec<String>>, HashMap<String, bool>, HashMap<String, String>) {
    let (mut uses, mut panics, mut pvars) = (HashMap::new(), HashMap::new(), HashMap::new());
    // 同じ変数が複数の実引数から当てはまるときは全部が一致しなければ、また効果実引数の分からない (信じない) 実引数の
    // 位置にも現れるときは、当てはめない (後勝ちで上書きしない。EF17 の再々レビュー)。
    let mut clash: HashSet<String> = HashSet::new();
    let gn = d.gnames();
    for ((_, pv), a) in d.params.iter().skip(off).zip(argt) {
        let mut pv = pv;
        while tag(pv) == "ref" {
            pv = tel(pv, 2);
        }
        // `h: &dyn Tr<E, P>` に `&dyn Tr<[io.console], never>` を渡す形 (参照と Box の内側の dyn の実引数)。
        if let (Ty::Dyn(ptr, pta, _), Ty::Dyn(atr, ata, _)) = (dyn_of(&from_v(pv, &gn)), dyn_of(a)) {
            if ptr == atr && pta.0.len() == ata.0.len() {
                for (pt, at) in pta.0.iter().zip(&ata.0) {
                    bind_targ(caller, d, pt, at, &mut uses, &mut panics, &mut pvars);
                }
            }
            continue;
        }
        let (Ty::Named(pn, _, _), Ty::Named(an, _, rgs)) = (from_v(pv, &gn), strip_refs(a)) else { continue };
        let ptargs: Vec<&V> = items(tel(pv, 2)).iter().filter(|x| matches!(x, V::L(_)) && tag(x) != "life").collect();
        if pn != an {
            continue;
        }
        if rgs.1.len() != ptargs.len() {
            clash.extend(ptargs.iter().filter_map(|x| gen_var(d, Some(x), "uses").or_else(|| gen_var(d, Some(x), "panics"))));
            continue;
        }
        for (pt, at) in ptargs.into_iter().zip(&rgs.1) {
            let (mut u1, mut p1, mut v1) = (HashMap::new(), HashMap::new(), HashMap::new());
            bind_targ(caller, d, pt, at, &mut u1, &mut p1, &mut v1);
            if let Some(nm) = gen_var(d, Some(pt), "uses").or_else(|| gen_var(d, Some(pt), "panics")) {
                if u1.is_empty() && p1.is_empty() && v1.is_empty() {
                    clash.insert(nm);
                }
            }
            for (k, x) in u1 {
                let mut x2 = x.clone();
                x2.sort();
                if uses.get(&k).is_some_and(|y: &Vec<String>| {
                    let mut y2 = y.clone();
                    y2.sort();
                    y2 != x2
                }) {
                    clash.insert(k.clone());
                }
                uses.insert(k, x);
            }
            for (k, x) in p1 {
                if panics.get(&k).is_some_and(|y| *y != x) || pvars.contains_key(&k) {
                    clash.insert(k.clone());
                }
                panics.insert(k, x);
            }
            for (k, x) in v1 {
                if pvars.get(&k).is_some_and(|y| *y != x) || panics.contains_key(&k) {
                    clash.insert(k.clone());
                }
                pvars.insert(k, x);
            }
        }
    }
    for k in &clash {
        uses.remove(k);
        panics.remove(k);
        pvars.remove(k);
    }
    (uses, panics, pvars)
}

/// 仮引数の型の実引数 `pt` が呼び先 `d` の効果変数・panic 変数なら、実引数の型に書いた `at` で当てはめる。panic 変数に
/// 呼び出し元の panic 変数を渡す形は `pvars` に入れる (`panics` の `false` は `never` の意味なので混ぜない)。
fn bind_targ(caller: &Def, d: &Def, pt: &V, at: &V, uses: &mut HashMap<String, Vec<String>>, panics: &mut HashMap<String, bool>, pvars: &mut HashMap<String, String>) {
    let own = |x: &str, kind: &str| !is_effect_var(x) || caller.generics.iter().any(|g| g.0 == kind && g.1 == x);
    if let Some(e) = gen_var(d, Some(pt), "uses") {
        if let Some(s) = targ_effs(at).filter(|s| s.iter().all(|x| own(x, "uses"))) {
            uses.insert(e, s);
        }
    } else if let Some(p) = gen_var(d, Some(pt), "panics") {
        match targ_panic(at).as_deref() {
            Some("may") => {
                panics.insert(p, true);
            }
            Some("never") => {
                panics.insert(p, false);
            }
            Some(x) if is_panic_var(x) && own(x, "panics") => {
                pvars.insert(p, x.to_string());
            }
            _ => {}
        }
    }
}

impl<'a> Ck<'a> {
    /// 型の中の `Iterator` の impl の実引数 (トレイトの型引数の列)。
    fn impl_targs_of(&self, tr: &str, ty: &str) -> Option<Vec<V>> {
        self.p.defs.iter().find_map(|x| {
            if x.kw != "impl" || x.impl_trait != tr {
                return None;
            }
            let tgt = match &x.impl_for {
                V::L(xs) if matches!(xs.first(), Some(V::S(k)) if k == "named") => st(&xs[1]),
                _ => return None,
            };
            (tgt == ty).then(|| items(&x.impl_targs).to_vec())
        })
    }

    /// 呼び出し先 `d` の効果変数・panic 変数を、実引数の型 `argt` (メソッドの受け手を含む。`off` は引数と宣言のずれ) で束ねる。
    fn bind(&self, d: &Def, off: usize, argt: &[Ty]) -> Bind {
        let mut out = Bind::default();
        let gn = d.gnames();
        for (k, a) in argt.iter().enumerate() {
            let Some(p) = d.params.get(k + off) else { break };
            let mut pt = from_v(&p.1, &gn);
            while let Ty::Ref(_, x, _) = pt {
                pt = *x;
            }
            if matches!(pt, Ty::Closure { .. }) {
                if tag(&p.1) == "fn" {
                    if let Some((uses, may)) = fn_effects(&strip_refs(a)) {
                        for e in items(tel(&p.1, 3)).iter().map(st) {
                            if is_effect_var(&e) && d.generics.iter().any(|g| g.0 == "uses" && g.1 == e) {
                                out.uses.entry(e).or_default().extend(uses.iter().cloned());
                            }
                        }
                        let pn = st(tel(&p.1, 4));
                        if let Some(m) = may {
                            if is_panic_var(&pn) && d.generics.iter().any(|g| g.0 == "panics" && g.1 == pn) {
                                *out.panics.entry(pn).or_default() |= m;
                            }
                        }
                    }
                }
                continue;
            }
            let mut slots = vec![];
            super::captures::param_slots(&from_v(&p.1, &gn), a, &mut slots);
            for (name, at) in slots {
                let bounds = fn_bound(d, &name);
                if bounds.is_empty() {
                    continue;
                }
                let Some((uses, may)) = fn_effects(&at) else { continue };
                for b in bounds {
                    let bt = items(tel(b, 1));
                    if let Some(e) = gen_var(d, bt.get(2), "uses") {
                        out.uses.entry(e).or_default().extend(uses.iter().cloned());
                    }
                    if let (Some(pv), Some(m)) = (gen_var(d, bt.get(3), "panics"), may) {
                        *out.panics.entry(pv).or_default() |= m;
                    }
                }
            }
        }
        self.iter_bind(d, off, argt, &mut out);
        // 境界 `R: Tr<[E]>` の `E` を、R に渡した値の型の impl の効果実引数で当てはめる (KIR の単相化と D5 と同じ
        // `Program::bound_effects`。EF17: 前は当てはめず、宣言の狭い呼び出し元を検査が通し KIR だけが拒んでいた)。
        let tn: HashSet<String> = d.generics.iter().filter(|g| g.0 == "type").map(|g| g.1.clone()).collect();
        let mut tys: HashMap<String, String> = HashMap::new();
        for ((_, pv), a) in d.params.iter().skip(off).zip(argt) {
            if let (Ty::Param(n), Ty::Named(m, _, _)) = (strip_refs(&from_v(pv, &tn)), strip_refs(a)) {
                tys.insert(n, m);
            }
        }
        for (e, s) in self.p.bound_effects(d, &tys) {
            out.uses.entry(e).or_default().extend(s);
        }
        let (tu, tp, tv) = targ_binds(self.c.d, d, off, argt);
        out.pvars = tv;
        // 呼び出し元の型パラメータの境界 (`Q: Read<[io.console]>` の q を `R: Read<[E]>` へ渡す) で当てはめる (D5 と同じ束ね方)。
        let mut fu = HashMap::new();
        super::effects_exact::param_flow_binds(self.c.d, d, off, argt, &mut fu, &mut out.panics, &mut out.pvars);
        for (e, s) in fu {
            out.uses.entry(e).or_default().extend(s);
        }
        for (e, s) in tu {
            out.uses.entry(e).or_default().extend(s);
        }
        for (pv, m) in tp {
            *out.panics.entry(pv).or_default() |= m;
        }
        out
    }

    /// `I: Iterator<T, E, P>` 境界の引数の型の `Iterator` の impl の、具体的な効果で `E` / `P` を束ねる。
    fn iter_bind(&self, d: &Def, off: usize, argt: &[Ty], out: &mut Bind) {
        let gn = d.gnames();
        for (k, a) in argt.iter().enumerate() {
            let Some(p) = d.params.get(k + off) else { break };
            let mut pt = from_v(&p.1, &gn);
            while let Ty::Ref(_, x, _) = pt {
                pt = *x;
            }
            let Ty::Param(name) = pt else { continue };
            let Ty::Named(tn, _, _) = strip_refs(a) else { continue };
            for g in d.generics.iter().filter(|g| g.0 == "type" && g.1 == name) {
                for b in items(&g.2) {
                    let V::L(bx) = b else { continue };
                    if st(&bx[0]) != "core.iter.Iterator" {
                        continue;
                    }
                    let bt = items(tel(b, 1));
                    let Some(itargs) = self.impl_targs_of("core.iter.Iterator", &tn) else { continue };
                    if let (Some(e), Some(ie)) = (gen_var(d, bt.get(1), "uses"), itargs.get(1)) {
                        if let Some(set) = targ_effs(ie) {
                            if set.iter().all(|x| !is_effect_var(x)) {
                                out.uses.entry(e).or_default().extend(set);
                            }
                        }
                    }
                    if let (Some(pv), Some(ip)) = (gen_var(d, bt.get(2), "panics"), itargs.get(2)) {
                        match targ_panic(ip).as_deref() {
                            Some("never") => {
                                out.panics.entry(pv).or_insert(false);
                            }
                            Some("may") => {
                                out.panics.insert(pv, true);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    fn has_iterator_bound(d: &Def) -> bool {
        d.generics.iter().any(|g| g.0 == "type" && items(&g.2).iter().any(|b| matches!(b, V::L(bx) if st(&bx[0]) == "core.iter.Iterator")))
    }

    /// 呼び出し先の実体化した効果の、検査の義務の部分 (束縛から来た uses と、`may` / 束縛されない panic 変数)。
    fn derived(&self, d: &Def, off: usize, argt: &[Ty]) -> (Vec<String>, Option<String>) {
        let bind = self.bind(d, off, argt);
        let concrete: Vec<String> = d.uses.iter().filter(|e| e.chars().next().map_or(false, |c| c.is_lowercase())).cloned().collect();
        let mut derived = vec![];
        for e in &d.uses {
            if let Some(set) = bind.uses.get(e) {
                derived.extend(set.iter().filter(|x| is_effect_var(x) || !covers(&concrete, x)).cloned());
            }
        }
        let mut dp: Option<String> = None;
        if let Some(pv) = d.panics.as_deref() {
            match bind.panics.get(pv) {
                Some(&m) => {
                    if m {
                        dp = Some("may".into());
                    }
                }
                None => {
                    if let Some(cv) = bind.pvars.get(pv) {
                        dp = Some(cv.clone());
                    } else if is_panic_var(pv) && !Self::has_iterator_bound(d) {
                        // 引数の型から決まるはずの変数が束ねられないときは、呼び出し元に同じ名前の変数があっても別のもの (名前で
                        // 取り違えない)。引数の型に現れない自由な変数だけは、同じ名前の呼び出し元の変数を流す (D5 と同じ)。
                        let mentioned = d.params.iter().any(|(_, t)| super::effects_exact::mentions(t, pv));
                        let same = mentioned && self.c.d.generics.iter().any(|g| g.0 == "panics" && g.1 == pv);
                        dp = Some(if same { "may".into() } else { pv.to_string() });
                    }
                }
            }
        }
        (derived, dp)
    }

    fn report(&mut self, name: &str, uses: &[String], panics: Option<&str>, line: usize) {
        if uses.is_empty() && panics != Some("may") && !panics.map_or(false, is_panic_var) {
            return;
        }
        if let Some((code, msg)) = violation(&self.c, name, uses, panics) {
            self.found.push((code, msg, line));
        }
    }

    /// `for x in it` が暗黙に呼ぶ `next` の効果 (入れ子のアダプタの `next` も)。
    fn for_next(&mut self, it: &Ty, line: usize) {
        let base = without_targs(&strip_refs(it));
        match &base {
            Ty::Array(..) | Ty::Slice(_) => return,
            Ty::Named(n, _, _) if n == "alloc.vec.Vec" => return,
            Ty::Param(pn) => {
                let mut cands = vec![];
                for g in self.c.d.generics.iter().filter(|g| g.0 == "type" && &g.1 == pn) {
                    for b in items(&g.2) {
                        if !matches!(b, V::L(bx) if st(&bx[0]) == "core.iter.Iterator") {
                            continue;
                        }
                        let ta = items(tel(b, 1));
                        cands.push((ta.get(1).and_then(targ_effs).unwrap_or_default(), ta.get(2).and_then(targ_panic)));
                    }
                }
                for (u, pn) in cands {
                    self.report("core.iter.Iterator.next", &u, pn.as_deref(), line);
                }
                return;
            }
            Ty::Named(..) => {}
            _ => return,
        }
        let Ty::Named(n, _, _) = &base else { return };
        let nx = format!("{}.next", n);
        let Some(c) = self.p.defs.iter().find(|x| x.kw == "fn" && x.name == nx && x.params.len() == 1) else { return };
        let self_arg = Ty::Ref(true, Box::new(base.clone()), crate::types::Region::Unk);
        let (fu, fp) = self.derived_full(c, &[self_arg.clone()]);
        let fu: Vec<String> = fu.into_iter().filter(|e| !is_effect_var(e)).collect();
        let fp = fp.filter(|p| !is_panic_var(p));
        if !c.inferred {
            self.report(&c.name.clone(), &fu, fp.as_deref(), line);
        }
        let gn = c.gnames();
        let iter_params: Vec<String> = c
            .generics
            .iter()
            .filter(|g| g.0 == "type" && items(&g.2).iter().any(|b| matches!(b, V::L(bx) if st(&bx[0]) == "core.iter.Iterator")))
            .map(|g| g.1.clone())
            .collect();
        if !iter_params.is_empty() {
            let mut slots = vec![];
            super::captures::param_slots(&from_v(&c.params[0].1, &gn), &self_arg, &mut slots);
            for (nm, at) in slots {
                if iter_params.contains(&nm) {
                    self.for_next(&at, line);
                }
            }
        }
    }

    /// 旧い検査の `callee_effects` の戻り値の (full uses, panics): `next` の宣言の効果を束縛で実体化したもの。
    fn derived_full(&self, d: &Def, argt: &[Ty]) -> (Vec<String>, Option<String>) {
        let bind = self.bind(d, 0, argt);
        let mut full = vec![];
        for e in &d.uses {
            match bind.uses.get(e) {
                Some(set) => full.extend(set.iter().cloned()),
                None => full.push(e.clone()),
            }
        }
        let panics = d.panics.as_deref().map(|p| match bind.panics.get(p) {
            Some(true) => "may".to_string(),
            Some(false) => "never".to_string(),
            None => p.to_string(),
        });
        (full, panics)
    }

    /// `dyn Tr<..>` 越しのメソッド `name`: トレイトの宣言を `dyn` の実引数で実体化する。
    fn dyn_call(&mut self, tr: &str, dargs: &[V], name: &str, line: usize) {
        self.trait_call(tr, dargs, name, line, " (through dyn)");
    }

    /// トレイトのメソッド `name` の宣言の効果を実引数 `dargs` で実体化して呼び出し元と比べる (`dyn` 越しと境界越し)。
    fn trait_call(&mut self, tr: &str, dargs: &[V], name: &str, line: usize, suffix: &str) {
        if let Some((cur, u2, p2)) = trait_method_effects(self.p, tr, dargs, name) {
            let nm = format!("{}.{}{}", cur, name, suffix);
            if let Some((code, msg)) = violation(&self.c, &nm, &u2, Some(p2.as_str())) {
                self.found.push((code, msg, line));
            }
        }
    }
}

/// トレイト `tr` (書いた名前) のメソッド `name` の宣言の効果を、実引数 `dargs` で実体化する (スーパートレイトも辿る)。
/// (宣言のあるトレイトの FQN, uses, panics)。メソッドが見つからない・宣言に効果が無いときは None。
pub(crate) fn trait_method_effects(p: &Program, tr: &str, dargs: &[V], name: &str) -> Option<(String, Vec<String>, String)> {
    let root = crate::check::resolve_trait_fqn(p, tr)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: Vec<(String, Vec<V>)> = vec![(root, dargs.to_vec())];
    while let Some((cur, cur_targs)) = queue.pop() {
        if !seen.insert(cur.clone()) {
            continue;
        }
        let Some(&ti) = p.types.get(&cur) else { continue };
        let td = &p.defs[ti];
        if td.kw != "trait" {
            continue;
        }
        if td.trait_sigs.iter().all(|s| s.0 != name) {
            let pairs = crate::check::align_targs(&td.generics, &cur_targs).unwrap_or_default();
            for (sup, sargs) in &td.requires {
                if let Some(fq) = crate::check::resolve_trait_fqn(p, sup) {
                    let sa: Vec<V> = items(sargs)
                        .iter()
                        .map(|a| {
                            let var = match (targ_effs(a), targ_panic(a)) {
                                (Some(e), _) if e.len() == 1 => Some(e[0].clone()),
                                (_, Some(p)) => Some(p),
                                _ => None,
                            };
                            var.and_then(|v| pairs.iter().find(|(n, _, _)| *n == v.as_str()).map(|(_, _, t)| (*t).clone())).unwrap_or_else(|| a.clone())
                        })
                        .collect();
                    queue.push((fq, sa));
                }
            }
            continue;
        }
        let (_, u, pn) = td.trait_effs.iter().find(|e| e.0 == name)?;
        let (u2, p2) = crate::check::inst_effects(&td.generics, &cur_targs, u, pn);
        return Some((cur, u2, p2));
    }
    None
}

/// 型パラメータの受け手のメソッド `a.go()` / 境界 `F: Fn<..>` の値の `f.call(..)` の効果: 受け手の型パラメータの境界の
/// トレイトの宣言を、境界の実引数で実体化したもの (複数の境界は和。panics は `may` を優先)。境界から見つからなければ None (段 2a の EF17)。
pub(crate) fn bound_recv_effects(p: &Program, d: &Def, e: &TExpr) -> Option<(Vec<String>, Option<String>)> {
    let (pn, name) = bound_recv(e)?;
    let (mut uses, mut panics, mut found) = (vec![], None::<String>, false);
    for g in d.generics.iter().filter(|g| g.0 == "type" && g.1 == pn) {
        for b in items(&g.2) {
            let V::L(bx) = b else { continue };
            let tr = st(&bx[0]);
            let ta = items(tel(b, 1));
            let r = if tr.starts_with("core.ops.Fn") {
                name.starts_with("call").then(|| (ta.get(2).and_then(targ_effs).unwrap_or_default(), ta.get(3).and_then(targ_panic)))
            } else {
                trait_method_effects(p, &tr, ta, &name).map(|(_, u, pv)| (u, Some(pv)))
            };
            if let Some((u, pv)) = r {
                found = true;
                uses.extend(u);
                if panics.as_deref() != Some("may") {
                    panics = pv.or(panics);
                }
            }
        }
    }
    found.then_some((uses, panics))
}

/// 呼び先 `callee` の効果変数・panic 変数を、実引数の型 `argt` (受け手を含め仮引数の先頭から並ぶ) で束ねる
/// (関数・クロージャの値の効果、`Iterator` の impl、型に書いた効果実引数。E4001 / E4002 の検査と同じ束ね方)。D5 (EF17) が使う。
pub(crate) fn call_binds(p: &Program, caller: &Def, callee: &Def, off: usize, argt: &[Ty]) -> (HashMap<String, Vec<String>>, HashMap<String, bool>, HashMap<String, String>) {
    let ck = Ck { p, c: Caller { d: caller, uses: caller.uses.clone(), panics: caller.panics.clone().unwrap_or_else(|| "may".into()) }, found: vec![] };
    let b = ck.bind(callee, off, argt);
    (b.uses, b.panics, targ_binds(caller, callee, off, argt).2)
}

/// 参照と `Box` を外した先の `dyn Tr<..>` (D5 が使う)。
pub(crate) fn dyn_of_pub(t: &Ty) -> Ty {
    dyn_of(t)
}

/// 型パラメータの受け手のメソッド呼び出し (`a.go()` は `MCall`、または経路 `a.go` の `Call` で `a` の型が `Param`) の (型パラメータ名, メソッド名)。
fn bound_recv(e: &TExpr) -> Option<(String, String)> {
    match &e.kind {
        TKind::MCall { recv, name, .. } => match strip_refs(&recv.ty) {
            Ty::Param(pn) => Some((pn, name.clone())),
            _ => None,
        },
        TKind::Call { callee, .. } => match (&callee.kind, strip_refs(&callee.ty)) {
            (TKind::Path(s), Ty::Param(pn)) if s.len() >= 2 => Some((pn, s[s.len() - 1].clone())),
            _ => None,
        },
        _ => None,
    }
}

pub fn check(p: &Program, user: &[usize], tast: &Tast) -> Vec<Diag> {
    let mut out = vec![];
    for &di in user {
        let d = &p.defs[di];
        if d.kw != "fn" || d.inferred {
            continue;
        }
        let Some(b) = tast.bodies.get(&di) else { continue };
        let mut in_closure: HashSet<u32> = HashSet::new();
        super::impl_sig::walk(&b.body, &mut |e| {
            if let TKind::Closure { body, .. } = &e.kind {
                super::impl_sig::walk(body, &mut |x| {
                    in_closure.insert(x.id);
                });
            }
        });
        let mut ck = Ck { p, c: Caller { d, uses: d.uses.clone(), panics: d.panics.clone().unwrap_or_else(|| "may".into()) }, found: vec![] };
        let tr = trust_of(d, &b.body);
        super::impl_sig::walk(&b.body, &mut |e| {
            // クロージャの本体の中は、型パラメータの受け手の呼び出し (総称の効果・panic を持つ) だけを、囲む関数が負う (fail-closed)。
            if in_closure.contains(&e.id) && !(matches!(&e.kind, TKind::MCall { .. } | TKind::Call { .. }) && bound_recv(e).is_some()) {
                return;
            }
            match (&e.kind, &e.res) {
                // 関数型の値を式で呼ぶ `g()()`・`(s.f)(x)`・`xs[0]()`・`(if c { a } else { b })()`: 関数型の効果・panic を呼び出し元が負う。
                (TKind::Call { callee, .. }, _) if !matches!(&callee.kind, TKind::Path(_)) => {
                    if let Ty::Closure { eff, .. } = strip_refs(&callee.ty) {
                        if let Some(ef) = &eff.0 {
                            let uses: Vec<String> = ef.uses.iter().filter(|u| !is_effect_var(u)).cloned().collect();
                            let panics = (ef.may == Some(true)).then(|| "may".to_string());
                            ck.report("the called function value", &uses, panics.as_deref(), e.line);
                        }
                    }
                }
                // `F: Fn<.., E, P>` の型パラメータの値の呼び出し `f(x)`: 境界が宣言する具体的な効果と `may`。
                (TKind::Call { callee, .. }, Some(Callee::Local(f))) => {
                    let Some(pt) = b.params.iter().find(|q| &q.name == f).map(|q| strip_refs(&q.ty)) else { return };
                    let Ty::Param(pn) = pt else { return };
                    if let Some((bu, bp)) = bound_effects(d, &pn) {
                        let uses: Vec<String> = bu.into_iter().filter(|u| !d.generics.iter().any(|g| g.0 == "uses" && &g.1 == u)).collect();
                        let panics = (bp == Some(true)).then(|| "may".to_string());
                        ck.report(&format!("the `{}` bound of `{}`", f, pn), &uses, panics.as_deref(), e.line);
                    }
                    let _ = callee;
                }
                // `f.call(x)`: 境界の `Fn<.., E, P>` の効果の実引数 (変数のままのものは呼び出し元が同じ変数を持つか)。
                (TKind::Call { callee, .. }, Some(Callee::Unknown)) if matches!(&callee.kind, TKind::Path(s) if s.len() >= 2 && s[s.len() - 1].starts_with("call")) => {
                    let TKind::Path(segs) = &callee.kind else { return };
                    let Ty::Param(pn) = strip_refs(&callee.ty) else { return };
                    for g in d.generics.iter().filter(|g| g.0 == "type" && g.1 == pn) {
                        for bd in items(&g.2) {
                            let V::L(bx) = bd else { continue };
                            let tr = st(&bx[0]);
                            if !tr.starts_with("core.ops.Fn") {
                                continue;
                            }
                            let bt = items(tel(bd, 1));
                            let uses = bt.get(2).and_then(targ_effs).unwrap_or_default();
                            let panics = bt.get(3).and_then(targ_panic);
                            ck.report(&format!("{}.{}", tr, segs[segs.len() - 1]), &uses, panics.as_deref(), e.line);
                        }
                    }
                }
                (TKind::Other { name: "For", children }, _) => {
                    if let Some(it) = children.first() {
                        ck.for_next(&it.ty, e.line);
                    }
                }
                (TKind::Call { callee, args }, Some(Callee::Dyn(_))) => {
                    let name = match &callee.kind {
                        TKind::Path(segs) => segs.last().cloned().unwrap_or_default(),
                        _ => String::new(),
                    };
                    if let Ty::Dyn(tr, ta, _) = dyn_of(&callee.ty) {
                        ck.dyn_call(&tr, &ta.0, &name, e.line);
                    }
                    let _ = args;
                }
                // 型パラメータの受け手のメソッド `a.go()`: 境界のトレイトの宣言の効果 (境界の実引数で実体化)。
                (TKind::MCall { .. } | TKind::Call { .. }, Some(Callee::Unknown)) if bound_recv(e).is_some() => {
                    let Some((pn, name)) = bound_recv(e) else { return };
                    let name = &name;
                    let mut bounds: Vec<(String, Vec<V>)> = vec![];
                    for g in d.generics.iter().filter(|g| g.0 == "type" && g.1 == pn) {
                        for b in items(&g.2) {
                            let V::L(bx) = b else { continue };
                            bounds.push((st(&bx[0]), items(tel(b, 1)).to_vec()));
                        }
                    }
                    for (tr, ta) in bounds {
                        if tr.starts_with("core.ops.Fn") {
                            // `f.call(x)` の方法形 (`(*h).f.call(..)`・`self.f.call(..)`): 境界の効果の実引数をそのまま課す。
                            if name.starts_with("call") {
                                let uses = ta.get(2).and_then(targ_effs).unwrap_or_default();
                                let panics = ta.get(3).and_then(targ_panic);
                                ck.report(&format!("{}.{}", tr, name), &uses, panics.as_deref(), e.line);
                            }
                            continue;
                        }
                        ck.trait_call(&tr, &ta, name, e.line, "");
                    }
                }
                (TKind::MCall { recv, name, .. }, Some(Callee::Dyn(_))) => {
                    if let Ty::Dyn(tr, ta, _) = dyn_of(&recv.ty) {
                        ck.dyn_call(&tr, &ta.0, name, e.line);
                    }
                }
                (TKind::Call { args, .. }, Some(Callee::Def(_) | Callee::Methods(_))) | (TKind::MCall { args, .. }, Some(Callee::Def(_) | Callee::Methods(_))) => {
                    // 候補が複数 (`.sig` と本体の同名の定義など) のときは、同じ宣言 (名前・効果) を 1 つにして、残りをすべて検査する。
                    let mut cis: Vec<usize> = vec![];
                    match &e.res {
                        Some(Callee::Def(ci)) => cis.push(*ci),
                        Some(Callee::Methods(v)) => {
                            for &ci in v {
                                let c = &p.defs[ci];
                                if !cis.iter().any(|&o| p.defs[o].name == c.name && p.defs[o].uses == c.uses && p.defs[o].panics == c.panics) {
                                    cis.push(ci);
                                }
                            }
                        }
                        _ => {}
                    }
                    for ci in cis {
                    let c = &p.defs[ci];
                    if c.inferred {
                        continue;
                    }
                    if !e.etargs.0.is_empty() {
                        // 明示型引数 `f::<..>`: 効果・panic の実引数で宣言を実体化する (実体化できなければ宣言のまま)。
                        let (u, pn) = match crate::check::inst_def_effects(c, &e.etargs.0) {
                            Some((u, pn)) => (u, pn),
                            None => (c.uses.iter().filter(|x| !is_effect_var(x)).cloned().collect(), c.panics.clone().filter(|x| !is_panic_var(x))),
                        };
                        if let Some((code, msg)) = violation(&ck.c, &c.name, &u, pn.as_deref()) {
                            ck.found.push((code, msg, e.line));
                        }
                        continue;
                    }
                    let mut argt: Vec<Ty> = vec![];
                    match &e.kind {
                        TKind::MCall { recv, .. } => argt.push(bind_ty(&tr, recv)),
                        // `o.map(f)` は呼び先の経路 `o.map` が受け手を運ぶ (型は受け手の型)。
                        TKind::Call { callee, .. } if c.params.len() > args.len() && matches!(&callee.kind, TKind::Path(s) if s.len() >= 2) => argt.push(bind_ty(&tr, callee)),
                        _ => {}
                    }
                    // 型に書いた効果実引数は、信じる値 (仮引数・注釈つきの let) のものだけ当てはめに使う (`Trust`)。
                    argt.extend(args.iter().map(|a| bind_ty(&tr, a)));
                    let off = 0;
                    let (mut u, mut pn) = ck.derived(c, off, &argt);
                    // 宣言のままの具体的な効果・panic (S4 で旧の `violation` に代わる)。
                    let mut conc: Vec<String> = c.uses.iter().filter(|x| !is_effect_var(x)).cloned().collect();
                    conc.extend(u);
                    u = conc;
                    if pn.is_none() {
                        pn = c.panics.clone().filter(|x| !is_panic_var(x));
                    }
                    ck.report(&c.name.clone(), &u, pn.as_deref(), e.line);
                    // `I: Iterator<..>` 境界の引数は、呼び出し先が中で `next` を呼びうる。
                    let gn = c.gnames();
                    let iter_params: Vec<String> = c
                        .generics
                        .iter()
                        .filter(|g| g.0 == "type" && items(&g.2).iter().any(|b| matches!(b, V::L(bx) if st(&bx[0]) == "core.iter.Iterator")))
                        .map(|g| g.1.clone())
                        .collect();
                    if !iter_params.is_empty() {
                        for (k, a) in argt.iter().enumerate() {
                            let Some(prm) = c.params.get(k) else { continue };
                            let mut slots = vec![];
                            super::captures::param_slots(&from_v(&prm.1, &gn), a, &mut slots);
                            for (nm, at) in slots {
                                if iter_params.contains(&nm) {
                                    ck.for_next(&at, e.line);
                                }
                            }
                        }
                    }
                    }
                }
                _ => {}
            }
        });
        for (code, msg, line) in ck.found {
            let line = if line != 0 { line } else { crate::parser::unpack_pos(d.line).0 };
            let dg = Diag { file: d.file.clone(), code: code.into(), fqn: d.name.clone(), line, col: 0, msg };
            if !out.iter().any(|o: &Diag| o.file == dg.file && o.line == dg.line && o.code == dg.code && o.msg == dg.msg) {
                out.push(dg);
            }
        }
    }
    out
}

/// 型に書いた効果実引数 (`Rgs` の 2 つ目。型の同一性には入らない) を信じてよい値 (EF17 の再レビュー。fail-closed)。
/// 信じるのは、呼び出し元の関数の仮引数と注釈つきの `let x: T = ..` の束縛をそのまま (`&`・`*` を経ても) 使う値だけで、
/// 型はその関数が書いたもの (変数はその関数の変数)。そこへ入る値は `flows` が照らす。欄・戻り値・合流・パターン・列挙子・
/// 配列を経た値の型は、ほかの定義の変数の名前や先の腕の実引数を運ぶので当てはめに使わない (決まらない呼び出しになる)。
pub(crate) struct Trust {
    pids: HashSet<u32>,
    /// 信じる名前 (関数の中で束縛がその 1 つだけの、仮引数か注釈つきの `let`)。受け手を経路に書く `r.run(..)` が使う。
    names: HashSet<String>,
}

pub(crate) fn trust_of(d: &Def, body: &TExpr) -> Trust {
    fn binds(q: &TPat, out: &mut Vec<String>) {
        if let Some(n) = &q.name {
            out.push(n.clone());
        }
        q.children.iter().for_each(|c| binds(c, out));
    }
    let mut pids = HashSet::new();
    let mut good: Vec<String> = d.params.iter().map(|q| q.0.clone()).collect();
    let mut all: Vec<String> = good.clone();
    super::impl_sig::walk(body, &mut |e| {
        match &e.kind {
            TKind::Block(ss) => {
                for s in ss {
                    if let TStmt::Let { pat, .. } = s {
                        // `let mut` は書き換えられるので信じない (EF17 の再々レビュー)。
                        if pat.kind == "PBind" && pat.lit.iter().any(|l| l == "ann") && !pat.lit.iter().any(|l| l == "mut") {
                            pids.insert(pat.id);
                            good.extend(pat.name.clone());
                        }
                        binds(pat, &mut all);
                    }
                }
            }
            TKind::Match { arms, .. } => arms.iter().for_each(|a| binds(&a.pat, &mut all)),
            // 閉包の仮引数は関数の仮引数と同じ番号 (0) で束ねるので、同じ名前があれば信じない。
            TKind::Closure { params, .. } => all.extend(params.iter().map(|q| q.name.clone())),
            _ => {}
        }
        e.pats.iter().for_each(|q| binds(q, &mut all));
    });
    let names = good.into_iter().filter(|n| all.iter().filter(|x| *x == n).count() == 1).collect();
    Trust { pids, names }
}

fn peel(e: &TExpr) -> &TExpr {
    match &e.kind {
        TKind::Unary { op, operand } if matches!(op.as_str(), "&" | "&mut" | "*") => peel(operand),
        _ => e,
    }
}

fn trusted_place(t: &Trust, pl: Option<&Place>) -> bool {
    match pl {
        Some(Place::Local(n, 0)) => t.names.contains(n),
        Some(Place::Local(n, pid)) => t.pids.contains(pid) && t.names.contains(n),
        _ => false,
    }
}

/// 型が `&mut` を含む値は、別名・総称の `&mut T`・`&mut self` のメソッドを経て書き換えられうるので信じない
/// (`mut` で無い束縛の、所有の値か共有参照の先は借用検査で書き換えられない)。
fn has_mut_ref(t: &Ty) -> bool {
    match t {
        Ty::Ref(true, ..) => true,
        Ty::Ref(false, x, _) => has_mut_ref(x),
        _ => false,
    }
}

pub(crate) fn trusted(t: &Trust, e: &TExpr) -> bool {
    let e = peel(e);
    if has_mut_ref(&e.ty) {
        return false;
    }
    match &e.kind {
        TKind::Path(s) if s.len() == 1 => trusted_place(t, e.place.as_ref()),
        // 受け手を経路に書いた呼び先 `r.run` (型は受け手の型)。
        TKind::Path(s) if s.len() == 2 && e.place.is_none() => t.names.contains(&s[0]),
        _ => false,
    }
}

fn without_targs(t: &Ty) -> Ty {
    match t {
        Ty::Ref(m, x, r) => Ty::Ref(*m, Box::new(without_targs(x)), r.clone()),
        Ty::Named(n, a, rs) => Ty::Named(n.clone(), a.clone(), crate::types::Rgs(rs.0.clone(), vec![])),
        o => o.clone(),
    }
}

/// 当てはめに使う実引数の型: 信じない値は、型に書いた効果実引数を外す。
pub(crate) fn bind_ty(t: &Trust, e: &TExpr) -> Ty {
    if trusted(t, e) {
        e.ty.clone()
    } else {
        without_targs(&e.ty)
    }
}

/// 値の流れの照合の結果。`Unknown` は値の効果実引数が分からない (D5 の決まらない呼び出し、依存で E4035)。
pub(crate) enum Verdict {
    Ok,
    Bad(Vec<(&'static str, String)>),
    Unknown,
}

/// 受け側の型 `want` の効果実引数 (呼び先の変数 `skip` の位置を除く) が、値 `e` の型のものを覆うか。
fn verify(p: &Program, own: &Def, t: &Trust, want: &Ty, skip: &dyn Fn(&str) -> bool, e: &TExpr) -> Verdict {
    let inv = matches!(want, Ty::Ref(true, ..));
    let Ty::Named(wn, _, wr) = strip_refs(want) else { return Verdict::Ok };
    let Some(&ti) = p.types.get(&wn) else { return Verdict::Ok };
    let kinds: Vec<String> = p.defs[ti].generics.iter().filter(|g| g.0 != "life").map(|g| g.0.clone()).collect();
    let pos: Vec<usize> = (0..wr.1.len().min(kinds.len()))
        .filter(|&k| match kinds[k].as_str() {
            "uses" => !targ_effs(&wr.1[k]).is_some_and(|s| s.iter().any(|x| skip(x))),
            "panics" => !targ_panic(&wr.1[k]).is_some_and(|x| skip(&x)),
            _ => false,
        })
        .collect();
    if pos.is_empty() {
        return Verdict::Ok;
    }
    let e = peel(e);
    let arms: Vec<&TExpr> = match &e.kind {
        TKind::If { then, els: Some(els), .. } => vec![then, els],
        TKind::Match { arms, .. } => arms.iter().map(|a| &a.body).collect(),
        TKind::Block(ss) => match ss.last() {
            Some(TStmt::Expr(x)) => vec![x],
            _ => return Verdict::Unknown,
        },
        _ => vec![],
    };
    if !arms.is_empty() {
        let mut bad = vec![];
        for a in arms {
            if matches!(a.ty, Ty::Never) {
                continue;
            }
            match verify(p, own, t, want, skip, a) {
                Verdict::Ok => {}
                Verdict::Bad(v) => bad.extend(v),
                Verdict::Unknown => return Verdict::Unknown,
            }
        }
        return if bad.is_empty() { Verdict::Ok } else { Verdict::Bad(bad) };
    }
    if !trusted(t, e) {
        return Verdict::Unknown;
    }
    let Ty::Named(gn, _, gr) = strip_refs(&e.ty) else { return Verdict::Unknown };
    if gn != wn || gr.1.len() != wr.1.len() {
        return Verdict::Unknown;
    }
    let mine = |x: &str, kind: &str| !is_effect_var(x) || own.generics.iter().any(|g| g.0 == kind && g.1 == x);
    let mut bad = vec![];
    for &k in &pos {
        let (w0, g0) = (&wr.1[k], &gr.1[k]);
        let dirs: Vec<(&V, &V)> = if inv { vec![(w0, g0), (g0, w0)] } else { vec![(w0, g0)] };
        for (w, g) in dirs {
            if kinds[k] == "uses" {
                let (Some(wu), Some(gu)) = (targ_effs(w), targ_effs(g)) else { return Verdict::Unknown };
                if !wu.iter().chain(&gu).all(|x| mine(x, "uses")) {
                    return Verdict::Unknown;
                }
                let wvar = wu.iter().any(|y| is_effect_var(y));
                for x in gu.iter().filter(|x| if is_effect_var(x) || wvar { !wu.contains(x) } else { !covers(&wu, x) }) {
                    bad.push(("E4001", format!("the value of type `{}` has effect `{}` but `uses [{}]` is expected", wn, x, wu.join(", "))));
                }
            } else {
                let (Some(wp), Some(gp)) = (targ_panic(w), targ_panic(g)) else { return Verdict::Unknown };
                if !mine(&wp, "panics") || !mine(&gp, "panics") {
                    return Verdict::Unknown;
                }
                if wp != "may" && wp != gp && gp != "never" {
                    bad.push(("E4002", format!("the value of type `{}` has `panics {}` but `panics {}` is expected", wn, gp, wp)));
                }
            }
        }
    }
    if bad.is_empty() {
        Verdict::Ok
    } else {
        Verdict::Bad(bad)
    }
}

/// 関数 `own` の本体で、信じる束縛へ入る値の流れを照らす (呼び出しの実引数と受け手 → 呼び先の仮引数、注釈つきの `let`、
/// 信じる束縛 (とその指す先) への代入)。結果は (行, 照合の結果)。
pub(crate) fn flows(p: &Program, own: &Def, body: &TExpr) -> Vec<(usize, Verdict)> {
    let t = trust_of(own, body);
    let none = |_: &str| false;
    let mut out = vec![];
    super::impl_sig::walk(body, &mut |e| match &e.kind {
        TKind::Block(ss) => {
            for s in ss {
                match s {
                    TStmt::Let { pat, init: Some(init) } if t.pids.contains(&pat.id) => {
                        if let Some((_, ty, _)) = pat.info.as_ref().and_then(|i| i.bind.as_ref()) {
                            out.push((init.line, verify(p, own, &t, ty, &none, init)));
                        }
                    }
                    TStmt::Assign { place, value } => {
                        let mut root = place.place.as_ref();
                        while let Some(Place::Deref(x, _)) = root {
                            root = Some(&**x);
                        }
                        if trusted_place(&t, root) {
                            out.push((value.line, verify(p, own, &t, &place.ty, &none, value)));
                        }
                    }
                    _ => {}
                }
            }
        }
        TKind::Call { args, .. } | TKind::MCall { args, .. } => {
            let ci = match &e.res {
                Some(Callee::Def(ci)) => *ci,
                Some(Callee::Methods(v)) if !v.is_empty() => v[0],
                _ => return,
            };
            let c = &p.defs[ci];
            let gn = c.gnames();
            let skip = |x: &str| c.generics.iter().any(|g| (g.0 == "uses" || g.0 == "panics") && g.1 == x);
            let mut vals: Vec<&TExpr> = vec![];
            match &e.kind {
                TKind::MCall { recv, .. } => vals.push(&**recv),
                TKind::Call { callee, .. } if c.params.len() > args.len() && matches!(&callee.kind, TKind::Path(s) if s.len() >= 2) => vals.push(&**callee),
                _ => {}
            }
            vals.extend(args.iter());
            for (prm, a) in c.params.iter().zip(vals) {
                out.push((e.line, verify(p, own, &t, &from_v(&prm.1, &gn), &skip, a)));
            }
        }
        _ => {}
    });
    out
}
