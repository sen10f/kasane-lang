//! 型引数付きの利用者の関数・メソッドの単相化 (設計_KIR.md 20 章)。
//!
//! 呼び出しごとに型引数を決め (`::<..>` の明示、なければ引数と結果の型からの推論)、`fqn<型引数,..>` を鍵とする
//! 別の KIR 関数として下ろす。インスタンスの本体は、型パラメータを具体的な型で置き換えて (`Lw::subst`) 下ろす。
//! 効果 (`uses` / `panics`) のパラメータは消す。定数のパラメータは値を束縛して鍵に入れる (配列の長さの位置だけ)。

use std::collections::{HashMap, HashSet};

use crate::check::{items, nf, nlineno as nline};
use crate::parser::V;
use crate::program::Def;
use crate::types::{from_v, Ty as Src};

use super::{Lw, LR};

/// 宣言の型パラメータの名前の集合 (`from_v` の第 2 引数)。
pub(super) fn tnames(d: &Def) -> HashSet<String> {
    d.generics.iter().filter(|g| g.0 == "type").map(|g| g.1.clone()).collect()
}

/// 型パラメータを `bind` で置き換える。`bind` に無い名前はそのまま。
pub(super) fn subst_ty(t: &Src, bind: &HashMap<String, Src>) -> Src {
    if bind.is_empty() {
        return t.clone();
    }
    let go = |x: &Src| subst_ty(x, bind);
    match t {
        Src::Param(n) => bind.get(n).cloned().unwrap_or_else(|| t.clone()),
        Src::Ref(m, x, _) => Src::Ref(*m, Box::new(go(x)), crate::types::Region::Unk),
        Src::Ptr(m, x) => Src::Ptr(*m, Box::new(go(x))),
        Src::Named(n, a, _) => Src::Named(n.clone(), a.iter().map(go).collect(), crate::types::Rgs::default()),
        Src::Tuple(xs) => Src::Tuple(xs.iter().map(go).collect()),
        Src::Array(x, n) => Src::Array(Box::new(go(x)), *n),
        Src::Slice(x) => Src::Slice(Box::new(go(x))),
        Src::Closure { args, ret, cap, id, eff } => Src::Closure { args: args.iter().map(go).collect(), ret: Box::new(go(ret)), cap: cap.clone(), id: id.clone(), eff: eff.clone() },
        _ => t.clone(),
    }
}

/// 型が決まっているか (未確定・型変数・型パラメータが残っていない)。
pub(super) fn concrete(t: &Src) -> bool {
    match t {
        Src::Unknown | Src::Var(_) | Src::Param(_) | Src::Never => false,
        Src::Ref(_, x, _) | Src::Ptr(_, x) | Src::Array(x, _) | Src::Slice(x) => concrete(x),
        Src::Named(_, a, _) | Src::Tuple(a) => a.iter().all(concrete),
        _ => true,
    }
}

/// 宣言の型 `pat` (型パラメータを含む) と実際の型 `act` を突き合わせて、`bind` を埋める。
pub(super) fn unify(pat: &Src, act: &Src, bind: &mut HashMap<String, Src>) {
    match (pat, act) {
        (Src::Param(n), a) => {
            if concrete(a) {
                bind.entry(n.clone()).or_insert_with(|| a.clone());
            }
        }
        (Src::Ref(_, p, _), Src::Ref(_, a, _)) | (Src::Ptr(_, p), Src::Ptr(_, a)) | (Src::Array(p, _), Src::Array(a, _)) | (Src::Slice(p), Src::Slice(a)) => {
            unify(p, a, bind)
        }
        // `&[T]` の引数に配列・`Vec<T, A>` を渡す (参照外しの強制): 要素型を突き合わせる。
        (Src::Slice(p), Src::Array(a, _)) => unify(p, a, bind),
        (Src::Slice(p), Src::Named(v, a, _)) if v == "alloc.vec.Vec" && !a.is_empty() => unify(p, &a[0], bind),
        // 末尾のアロケータ引数を省いた型 (`alloc.string.String` = `String<std.alloc.System>`、仕様 8.2): 省かれた側の型パラメータは
        // 既定の `System` に束ねる (`HashMap<String<B>, V, A>` の `B`)。
        (Src::Named(n, ps, _), Src::Named(m, as_, _)) if n == m && as_.len() < ps.len() && !as_.is_empty() || (n == m && as_.is_empty() && !ps.is_empty() && n == "alloc.string.String") => {
            for (p, a) in ps.iter().zip(as_) {
                unify(p, a, bind)
            }
            for p in &ps[as_.len()..] {
                if let Src::Param(pn) = p {
                    bind.entry(pn.clone()).or_insert_with(|| Src::Named("std.alloc.System".to_string(), vec![], Default::default()));
                }
            }
        }
        (Src::Named(n, ps, _), Src::Named(m, as_, _)) if n == m && ps.len() == as_.len() => {
            for (p, a) in ps.iter().zip(as_) {
                unify(p, a, bind)
            }
        }
        (Src::Tuple(ps), Src::Tuple(as_)) if ps.len() == as_.len() => {
            for (p, a) in ps.iter().zip(as_) {
                unify(p, a, bind)
            }
        }
        _ => {}
    }
}

/// 単相インスタンスの束縛 `tm` のうち const パラメータ (`Src::Const`) の値。
pub(super) fn const_map(tm: &HashMap<String, Src>) -> HashMap<String, u128> {
    tm.iter().filter_map(|(k, v)| if let Src::Const(c) = v { c.parse().ok().map(|n| (k.clone(), n)) } else { None }).collect()
}

/// 宣言の型 V (`[T; M]`・`&[T; M]`) の長さの名前 `M` を、実際の型 `act` の長さで束縛する。
fn unify_const(pt: &V, act: &Src, bind: &mut HashMap<String, Src>) {
    let mut act = act;
    while let Src::Ref(_, x, _) = act {
        act = x;
    }
    match (crate::check::tag(pt).as_str(), act) {
        ("ref", _) => unify_const(crate::check::tel(pt, 2), act, bind),
        ("array", Src::Array(a, n)) => {
            let len = crate::check::tel(pt, 2);
            if let (V::L(xs), Some(n)) = (len, n) {
                if xs.len() == 2 && crate::check::st(&xs[0]) == "cname" {
                    bind.entry(crate::check::st(&xs[1])).or_insert_with(|| Src::Const(n.to_string()));
                }
            }
            unify_const(crate::check::tel(pt, 1), a, bind);
        }
        _ => {}
    }
}

impl<'a> Lw<'a> {
    /// 宣言された型 (型パラメータは、いま下ろしているインスタンスの具体的な型に置き換える)。
    pub(super) fn decl_ty(&self, v: &V) -> Src {
        subst_ty(&from_v(v, &tnames(self.def)), &self.subst)
    }

    /// 呼び先 `di` の型引数 (名前 → 具体的な型)。`targs` は `::<..>` の明示 (なければ `Nil`)、
    /// なければ引数 `args` (先頭の `skip` 個の宣言の引数は受け手なので飛ばす) と呼び出しの結果の型から決める。
    pub(super) fn mono_targs(&self, e: &V, di: usize, args: &[V], skip: usize, targs: &V, recv: Option<Src>) -> LR<HashMap<String, Src>> {
        let line = nline(e);
        let cd = &self.p.defs[di];
        // 効果 (`uses` / `panics`) は値の形を変えないので、明示されていても消す (インスタンスの鍵にも入れない)。
        let names: Vec<String> = cd.generics.iter().filter(|g| g.0 == "type").map(|g| g.1.clone()).collect();
        let tn = tnames(cd);
        let mut bind: HashMap<String, Src> = HashMap::new();
        let explicit = items(targs);
        if !explicit.is_empty() {
            // 明示の型引数は、効果の位置も含めて宣言のジェネリクスと順に対応させる (`t.run::<u32, []>`)。
            let want = cd.generics.iter().filter(|g| g.0 != "life").count();
            let got = explicit.iter().filter(|a| crate::check::targ_kind(a) != "life").count();
            let Some(pairs) = crate::check::align_targs(&cd.generics, explicit).filter(|_| want == got) else {
                return self.err(line, format!("{} の型引数の個数が違う (宣言 {} 個、明示 {} 個)", cd.name, want, got));
            };
            for (n, k, t) in pairs {
                if k == "type" {
                    bind.insert(n.to_string(), subst_ty(&from_v(t, &tnames(self.def)), &self.subst));
                } else if k == "const" {
                    // 定数の実引数は整数リテラルだけ (`t.fill::<2>`)。名前・式は決められない (下の「決まらない」で断る)。
                    if let Some(n2) = crate::types::array_len(&V::N(crate::check::st(crate::check::tel(t, 1)))) {
                        bind.insert(n.to_string(), Src::Const(n2.to_string()));
                    }
                }
            }
        }
        // メソッドの受け手の型 (`self: &Kvec<T, A>` に対する `Kvec<u32, System>`)。参照の段数は両側から剥がして突き合わせる。
        if let (Some(r), Some((_, pt))) = (recv, cd.params.first().filter(|_| skip == 1)) {
            let mut pat = from_v(pt, &tn);
            while let Src::Ref(_, x, _) = pat {
                pat = *x;
            }
            let mut act = r;
            while let Src::Ref(_, x, _) = act {
                act = *x;
            }
            unify(&pat, &act, &mut bind);
        }
        for ((_, pt), a) in cd.params.iter().skip(skip).zip(args) {
            if let Ok(at) = self.src_ty(a) {
                unify(&from_v(pt, &tn), &at, &mut bind);
            }
        }
        if let Ok(rt) = self.src_ty(e) {
            unify(&from_v(&cd.ret, &tn), &rt, &mut bind);
        }
        // const パラメータ: 配列の長さの位置 (`[T; M]`) から、実際の型の長さで決める。
        if cd.generics.iter().any(|g| g.0 == "const") {
            for ((_, pt), a) in cd.params.iter().skip(skip).zip(args) {
                if let Ok(at) = self.src_ty(a) {
                    unify_const(pt, &at, &mut bind);
                }
            }
            if let Ok(rt) = self.src_ty(e) {
                unify_const(&cd.ret, &rt, &mut bind);
            }
            for g in cd.generics.iter().filter(|g| g.0 == "const") {
                if !bind.contains_key(&g.1) {
                    return self.err(line, format!("{} の const パラメータ {} が決まらない (長さが整数リテラルの型から推論できない。`::<..>` にリテラルで明示する)", cd.name, g.1));
                }
            }
        }
        for n in &names {
            match bind.get(n) {
                Some(t) if concrete(t) => {}
                Some(t) => return self.err(line, format!("{} の型引数 {} が決まらない ({})", cd.name, n, super::show(t))),
                None => return self.err(line, format!("{} の型引数 {} が決まらない (推論できない。`::<..>` で明示する)", cd.name, n)),
            }
        }
        Ok(bind)
    }

    /// 型引数 `tm` での単相インスタンスの鍵。まだ下ろしていなければ下ろして `coll.extra` に積む。
    pub(super) fn mono_instance(&mut self, di: usize, tm: &HashMap<String, Src>, line: usize) -> LR<String> {
        let p = self.p;
        let cd = &p.defs[di];
        // 名前に空白を入れない (KIR のテキストの関数のヘッダは空白で区切る)。
        let shown: Vec<String> = cd.generics.iter().filter(|g| matches!(g.0.as_str(), "type" | "const")).map(|g| tm[&g.1].show().replace(", ", ",").replace(' ', "_")).collect();
        let key = format!("{}<{}>", cd.name, shown.join(","));
        self.callees.insert(key.clone());
        if self.mono_shared.borrow().contains(&key) || !self.mono_done.borrow_mut().insert(key.clone()) {
            return Ok(key);
        }
        let mut child = Lw::new(p, self.tys, self.aggs, cd);
        child.subst = tm.clone();
        child.inst_key = Some(key.clone());
        child.coll.prefix = key.clone();
        child.mono_done = self.mono_done.clone();
        child.mono_shared = self.mono_shared.clone();
        let r = {
            let _cs = crate::types::ConstScope::new(const_map(tm));
            child.lower()
        };
        match r {
            Ok(fs) => {
                self.coll.extra.extend(fs);
                Ok(key)
            }
            Err(why) => self.err(line, format!("{} の単相化 ({}) に失敗: {}", cd.name, key, why)),
        }
    }
}

/// 呼び出し `e` のうち、型引数を書ける位置 (`Call` は 3 番目、`MCall` は 4 番目)。
pub(super) fn targs_of(e: &V) -> &V {
    let f = nf(e);
    if crate::check::nname(e) == "MCall" { &f[3] } else { &f[2] }
}
