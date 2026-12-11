//! `core.check.eq(a, b)` / `core.check.is_true(c)` の下ろし (設計_KIR.md 13.2)。`kir_lower.rs` の子モジュール。
//!
//! - `core.check.eq(a, b)`: 等しさは `<型>.$eq` (kir_debug.rs) を呼ぶ。違えば、stderr に
//!   `panic: assertion failed: left: <a の表示>, right: <b の表示>` を書いて終了コード 101 (木走査と同じ文言)。
//!   表示は `<型>.$debug` を呼んで `eprint` で部分ごとに書く。文言は動的なので `Op::Panic` (静的な文言) を使わない。
//! - `core.check.is_true(c)`: `c` が偽なら `panic: assertion failed: condition is false` (静的な文言の `Op::Panic`)。
//!
//! 両方とも、式として値 `()` を返す (成功の枝は続く)。引数の型が下ろせない・表示できないときは理由付きで止める。

use crate::check::{items, nf, nlineno as nline, nname, strs};
use crate::kir::{Cc, Op, Pay, Pointee, Term, Ty, VId};
use crate::parser::V;
use crate::types::Ty as Src;

use super::debug::Gen;
use super::{LR, Lw};

impl<'a> Lw<'a> {
    /// `core.check.eq` / `core.check.is_true` の呼び出し。対象外の形なら `None` (親の処理に任せる)。
    pub(super) fn check_call(&mut self, e: &V) -> Option<LR<Option<VId>>> {
        let f = nf(e);
        if nname(&f[0]) != "Path" {
            return None;
        }
        let segs = strs(&nf(&f[0])[0]);
        if segs.len() != 3 || segs[0] != "core" || segs[1] != "check" {
            return None;
        }
        match segs[2].as_str() {
            "eq" => Some(self.check_eq(e)),
            "is_true" => Some(self.check_true(e)),
            _ => None,
        }
    }

    fn check_eq(&mut self, e: &V) -> LR<Option<VId>> {
        let line = nline(e);
        let args = items(&nf(e)[1]);
        if args.len() != 2 {
            return self.err(line, "core.check.eq の引数は 2 個のはず");
        }
        // 両辺は比べるだけ: 局所変数は移さずに読み (スコープの終わりに解放される)、一時の値は比べた後に解放する
        // (設計_KIR.md 23 章)。
        let Some(a) = self.expr_peek(&args[0])? else { return Ok(None) };
        let Some(b) = self.expr_peek(&args[1])? else { return Ok(None) };
        let temp_a = super::coll::val_slot(self, &args[0]).is_none() && super::own::chain_of(self, &args[0]).is_none();
        let temp_b = super::coll::val_slot(self, &args[1]).is_none() && super::own::chain_of(self, &args[1]).is_none();
        // `&[T; N]` の局所 (ref<fat>) と `&[T]` (fat) の比較: 参照を外して fat の値にそろえる。
        let fat = self.fat_ty();
        let unref = |lw: &mut Self, v: VId| match lw.vty(v) {
            Ty::Ref(_, Pointee::Agg(i)) if lw.is_fat(Ty::Agg(i)) => lw.emit(Ty::Agg(i), Op::Load(v)),
            _ => v,
        };
        let (a0, b) = (unref(self, a), unref(self, b));
        // 片側だけがスカラーへの参照 (`&u32` と `u32`): 参照先を読んでそろえる (木走査は参照を外して比べる)。
        let (a, b) = self.load_scalar_ref_pair(a0, b);
        let (ta, tb) = (self.vty(a), self.vty(b));
        if ta != tb {
            return self.err(line, "core.check.eq の両辺の型が違う");
        }
        let mut sa = self.src_ty(&args[0])?;
        if a != a0 {
            if let Src::Ref(_, inner, _) = &sa {
                sa = (**inner).clone();
            }
        }
        let file = self.def.file.clone();
        // 総称の戻り値の欄 (`p.swap().first` の `A`) は型表に型パラメータのまま残る。値の型 `ta` から戻す。
        if !super::mono::concrete(&sa) {
            if let Some(t) = super::ext::elem_src(self, ta) {
                sa = t;
            }
        }
        // 参照越しのスカラー (&T / &mut T) は参照先を読んでスカラーどうしにする。
        // `&u8` だけでなく整数・bool・char・浮動小数への参照も同様。
        let (a, b, sa, ta) = if matches!(ta, Ty::Ref(_, p) if !matches!(p, Pointee::Agg(_))) {
            if let Src::Ref(false, inner, _) = &sa {
                let t = match ta { Ty::Ref(_, p) => p.ty(), _ => unreachable!() };
                (self.emit(t, Op::Load(a)), self.emit(t, Op::Load(b)), (*inner).as_ref().clone(), t)
            } else {
                (a, b, sa, ta)
            }
        } else {
            (a, b, sa, ta)
        };
        // 浮動小数は $eq / $debug 未対応なので、Cmp (IEEE ==) と FmtFloat で下ろす。
        if ta.is_float() {
            let bits = match ta { Ty::F32 => 32, Ty::F64 => 64, _ => unreachable!() };
            let same = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: ta, a, b });
            let (yes, _) = self.new_block(&[]);
            let (no, _) = self.new_block(&[]);
            self.branch(same, (yes, vec![]), (no, vec![]));
            self.cur = Some(no);
            let fat = self.aggs.borrow_mut().stderr_fat(self.p)?;
            self.put_static(fat, "panic: assertion failed: left: ");
            self.emit(Ty::Unit, Op::FmtFloat { bits, a });
            self.put_static(fat, ", right: ");
            self.emit(Ty::Unit, Op::FmtFloat { bits, a: b });
            self.put_static(fat, "\n");
            self.emit(Ty::Unit, Op::Abort);
            self.terminate(Term::Unreachable);
            self.cur = Some(yes);
            return Ok(Some(self.emit(Ty::Unit, Op::Const(0))));
        }

        // 比べる関数と、表示の関数 (失敗の文言)。両方を作れるときだけ下ろす。
        let mut g = Gen::new(self.p, self.aggs);
        let eq = g.need_eq(&sa, ta, &file).map_err(|w| format!("行 {}: core.check.eq の比較を下ろせない: {}", line, w))?;
        let dbg = g.need(&sa, ta, &file).map_err(|w| format!("行 {}: core.check.eq の失敗の表示を下ろせない: {}", line, w))?;
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(eq.clone());
        self.callees.insert(dbg.clone());

        let fat = self.aggs.borrow_mut().stderr_fat(self.p)?;
        let same = self.emit(Ty::Bool, Op::Call { callee: eq, args: vec![a, b] });
        let (yes, _) = self.new_block(&[]);
        let (no, _) = self.new_block(&[]);
        self.branch(same, (yes, vec![]), (no, vec![]));
        // 失敗の枝: 文言を部分ごとに書き、終わる
        self.cur = Some(no);
        self.put_static(fat, "panic: assertion failed: left: ");
        self.call_debug(&dbg, a);
        self.put_static(fat, ", right: ");
        self.call_debug(&dbg, b);
        self.put_static(fat, "\n");
        self.emit(Ty::Unit, Op::Abort);
        self.terminate(Term::Unreachable);
        // 成功の枝: 一時の値 (所有物を持つ) は、比べ終えたので解放する
        self.cur = Some(yes);
        if temp_a {
            super::coll::drop_temp(self, a);
        }
        if temp_b {
            super::coll::drop_temp(self, b);
        }
        Ok(Some(self.emit(Ty::Unit, Op::Const(0))))
    }

    fn check_true(&mut self, e: &V) -> LR<Option<VId>> {
        let line = nline(e);
        let args = items(&nf(e)[1]);
        if args.len() != 1 {
            return self.err(line, "core.check.is_true の引数は 1 個のはず");
        }
        let Some(c) = self.expr(&args[0])? else { return Ok(None) };
        if self.vty(c) != Ty::Bool {
            return self.err(line, "core.check.is_true の引数は bool のはず");
        }
        let (yes, _) = self.new_block(&[]);
        let (no, _) = self.new_block(&[]);
        self.branch(c, (yes, vec![]), (no, vec![]));
        self.cur = Some(no);
        self.emit(Ty::Unit, Op::Panic { msg: "assertion failed: condition is false".to_string(), arg: None });
        self.terminate(Term::Unreachable);
        self.cur = Some(yes);
        Ok(Some(self.emit(Ty::Unit, Op::Const(0))))
    }

    /// 比較演算子 `==` / `!=` の被演算子 (値 `a` / `b`) が `Option` / `Result` / 集成体 / `&str` / `&[u8]` のとき、
    /// `<型>.$eq` を呼んで bool を返す (派生の比較。木走査の `v_eq` と同じ意味)。`neg` なら否定。
    pub(super) fn eq_by_call(&mut self, l: &V, r: &V, a: VId, b: VId, neg: bool, line: usize) -> LR<VId> {
        let ta = self.vty(a);
        // 所有物 (String / Vec) を持つ型は値で `$eq` に渡すと所有が移る。派生の比較は所有物のフィールドを許さず
        // (E2036)、手書きの eq は下ろせないので、理由を付けて拒否する (設計_KIR.md 17.15)。
        if self.aggs.borrow().owns_real_heap(ta) {
            return self.err(line, format!("型 {} の比較は段階 1 の対象外: 所有物を持つ型の == / != は値渡しで所有が移るため", ta.name()));
        }
        let mut why = String::new();
        let mut found = None;
        for e in [l, r] {
            let Ok(s) = self.src_ty(e) else { continue };
            let s = norm_src(&s);
            let file = self.def.file.clone();
            let mut g = Gen::new(self.p, self.aggs);
            match g.need_eq(&s, ta, &file) {
                Ok(k) => {
                    found = Some((k, std::mem::take(&mut g.out)));
                    break;
                }
                Err(w) => why = w,
            }
        }
        let Some((eq, out)) = found else {
            return self.err(line, format!("型 {} の比較は段階 1 の対象外: {}", ta.name(), why));
        };
        for (f, c) in out {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(eq.clone());
        let same = self.emit(Ty::Bool, Op::Call { callee: eq, args: vec![a, b] });
        if neg {
            let one = self.emit(Ty::Bool, Op::Const(1));
            return Ok(self.emit(Ty::Bool, Op::Bool(crate::kir::BoolOp::Xor, same, one)));
        }
        Ok(same)
    }

    /// 文字列リテラルを stderr へ書く (`eprint`)。
    pub(super) fn put_static(&mut self, fat: Ty, s: &str) {
        let p = self.emit(Ty::Ptr(0), Op::StaticBytes(s.as_bytes().to_vec()));
        let n = self.emit(Ty::Usize, Op::Const(s.len() as i128));
        let f = self.emit(fat, Op::Make { variant: None, fields: vec![p, n] });
        self.emit(Ty::Unit, Op::Eprint { data: f });
    }

    /// 表示の関数 `dbg` を値 `v` に呼ぶ。
    /// `String.push_display(&x)` / `push_debug(&x)`: 値の型ごとの表示の関数 (`kir_debug` の `String` へ追記する版) を呼ぶ。
    /// `h` は `String` の先頭 (`{ptr, len, cap}`) の参照。結果は常に `Ok(())`。
    pub(super) fn string_push_fmt(&mut self, e: &V, line: usize, h: VId, args: &[V], debug: bool) -> LR<Option<VId>> {
        if args.len() != 1 {
            return self.err(line, "push_display / push_debug の引数は 1 つのはず");
        }
        let Some(mut a) = self.expr_peek(&args[0])? else { return Ok(None) };
        let mut ta = self.vty(a);
        let mut sa = self.src_ty(&args[0])?;
        let file = self.def.file.clone();
        // 参照越しのスカラーは参照先を読む (`core.check.eq` と同じ)。
        if matches!(ta, Ty::Ref(_, p) if !matches!(p, Pointee::Agg(_))) {
            if let Src::Ref(false, inner, _) = &sa {
                let t = match ta { Ty::Ref(_, p) => p.ty(), _ => unreachable!() };
                a = self.emit(t, Op::Load(a));
                sa = (**inner).clone();
                ta = t;
            }
        }
        // 集成体 (構造体・列挙型) への参照は、値を読んで渡す。
        if let Ty::Ref(_, Pointee::Agg(i)) = ta {
            ta = Ty::Agg(i);
            a = self.emit(ta, Op::Load(a));
            if let Src::Ref(_, inner, _) = &sa {
                sa = (**inner).clone();
            }
        }
        let rt = self.ty_of(e)?;
        if !matches!(rt, Ty::Res(Pay::Unit, _)) {
            return self.err(line, "push_display / push_debug の結果の型が Result<(), AllocError> でない");
        }
        // `char` の Display は文字そのもの: `String.push(c)` (UTF-8 に符号化。Kasane 版)。
        if !debug && ta == Ty::U32 && matches!(&sa, Src::Prim(p) if p == "char") {
            if let Some(r) = super::ext::string_push_char(self, e, line, h, a, false) {
                return r;
            }
        }
        let mut g = Gen::new_sink(self.p, self.aggs);
        let made = if debug { g.need(&sa, ta, &file) } else { g.need_display(&sa, ta, &file) };
        let k = match made {
            Ok(k) => k,
            Err(w) => {
                // 型が利用者の `debug_fmt` / `display_fmt` を持てば、そこへ `Formatter` ごと渡す (木走査と同じ)。
                if let Some(r) = self.user_fmt_sink(e, h, a, ta, &sa, debug) {
                    return r;
                }
                return self.err(line, format!("push_{} を下ろせない: {}", if debug { "debug" } else { "display" }, w));
            }
        };
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(k.clone());
        self.emit(Ty::Unit, Op::Call { callee: k, args: vec![a, h] });
        let u = self.unit();
        Ok(Some(self.emit(rt, Op::Ok(u))))
    }

    /// `a.cmp(&b)` / `a.partial_cmp(&b)` (`Option` / `Result` / 構造体・列挙型。受け手の型 `sa`): `Gen::need_cmp` の順序の関数を呼び、
    /// 結果の 0 / 1 / 2 を `core.cmp.Ordering` (`partial_cmp` はその `Some`) にする。所有物を持つ型は値渡しで所有が移るので対象外。
    /// `partial` は `partial_cmp` / `<` の向き (派生の辞書式。手書きの `cmp` は引かない)。
    pub(super) fn agg_cmp_call(&mut self, e: &V, sa: Src, recv: VId, arg: &V, line: usize, partial: bool) -> LR<Option<VId>> {
        let operand = if nname(arg) == "Unary" && crate::check::st(&nf(arg)[0]) == "&" { &nf(arg)[1] } else { arg };
        let Some(other) = self.expr_peek(operand)? else { return Ok(None) };
        let load = |lw: &mut Self, v: VId| match lw.vty(v) {
            Ty::Ref(_, p) => lw.emit(p.ty(), Op::Load(v)),
            _ => v,
        };
        let (a, b) = (load(self, recv), load(self, other));
        let rt = self.ty_of(e)?;
        let file = self.def.file.clone();
        let c = self.agg_cmp_usize(&sa, a, b, line, partial)?;
        let ord = match rt {
            Ty::Opt(_) => self.aggs.borrow_mut().lower_ty(self.p, &file, &Src::Named("core.cmp.Ordering".to_string(), vec![], crate::types::Rgs::default()))?,
            t => t,
        };
        let (lt, _) = self.new_block(&[]);
        let (ge, _) = self.new_block(&[]);
        let (eq, _) = self.new_block(&[]);
        let (gt, _) = self.new_block(&[]);
        let (jb, jp) = self.new_block(&[ord]);
        let z = self.emit(Ty::Usize, Op::Const(0));
        let is_lt = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: c, b: z });
        self.branch(is_lt, (lt, vec![]), (ge, vec![]));
        self.cur = Some(ge);
        let one = self.emit(Ty::Usize, Op::Const(1));
        let is_eq = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: c, b: one });
        self.branch(is_eq, (eq, vec![]), (gt, vec![]));
        for (blk, idx) in [(lt, 0u32), (eq, 1), (gt, 2)] {
            self.cur = Some(blk);
            let v = self.emit(ord, Op::Make { variant: Some(idx), fields: vec![] });
            self.goto(jb, vec![v]);
        }
        self.cur = Some(jb);
        let o = jp[0];
        Ok(Some(match rt {
            Ty::Opt(_) => self.emit(rt, Op::Some(o)),
            _ => o,
        }))
    }

    /// 値 `a` と `b` (同じ型 `sa`) の順序の関数を呼び、0 (小さい) / 1 (等しい) / 2 (大きい) の usize を返す。`<` / `<=` / `>` / `>=` も使う。
    pub(super) fn agg_cmp_usize(&mut self, sa: &Src, a: VId, b: VId, line: usize, partial: bool) -> LR<VId> {
        let ta = self.vty(a);
        if self.vty(b) != ta {
            return self.err(line, "cmp の受け手と引数の型が違う");
        }
        if self.aggs.borrow().owns_real_heap(ta) {
            return self.err(line, format!("型 {} の cmp は段階 1 の対象外: 所有物を持つ型は値渡しで所有が移るため", ta.name()));
        }
        let file = self.def.file.clone();
        let mut g = Gen::new(self.p, self.aggs);
        let made = if partial { g.need_pcmp(sa, ta, &file) } else { g.need_cmp(sa, ta, &file) };
        let k = match made {
            Ok(k) => k,
            Err(w) => return self.err(line, format!("型 {} の cmp は段階 1 の対象外: {}", ta.name(), w)),
        };
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(k.clone());
        Ok(self.emit(Ty::Usize, Op::Call { callee: k, args: vec![a, b] }))
    }

    /// `a.min(b)` / `a.max(b)` (派生の `Ord` を持つ構造体・列挙型): `cmp` で選ぶ。等しいとき `min` は `self`、`max` は `other` (仕様 4.3)。
    pub(super) fn agg_minmax_call(&mut self, sa: Src, recv: VId, arg: &V, max: bool, line: usize) -> LR<Option<VId>> {
        let Some(other) = self.expr_peek(arg)? else { return Ok(None) };
        let load = |lw: &mut Self, v: VId| match lw.vty(v) {
            Ty::Ref(_, p @ Pointee::Agg(_)) => lw.emit(p.ty(), Op::Load(v)),
            _ => v,
        };
        let (a, b) = (load(self, recv), load(self, other));
        let ta = self.vty(a);
        let c = self.agg_cmp_usize(&sa, a, b, line, false)?;
        let two = self.emit(Ty::Usize, Op::Const(2));
        let gt = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Eq, ty: Ty::Usize, a: c, b: two });
        let (yes, _) = self.new_block(&[]);
        let (no, _) = self.new_block(&[]);
        let (jb, jp) = self.new_block(&[ta]);
        self.branch(gt, (yes, vec![]), (no, vec![]));
        // self が大きい: max は self、min は other。それ以外 (等しいを含む): max は other、min は self。
        self.cur = Some(yes);
        self.goto(jb, vec![if max { a } else { b }]);
        self.cur = Some(no);
        self.goto(jb, vec![if max { b } else { a }]);
        self.cur = Some(jb);
        Ok(Some(jp[0]))
    }

    /// `a.eq(&b)` (`Option` / `Result` / 構造体・列挙型): `Gen::need_eq` の関数を呼ぶ。
    pub(super) fn agg_eq_call(&mut self, sa: Src, recv: VId, arg: &V, line: usize) -> LR<Option<VId>> {
        let operand = if nname(arg) == "Unary" && crate::check::st(&nf(arg)[0]) == "&" { &nf(arg)[1] } else { arg };
        let Some(other) = self.expr_peek(operand)? else { return Ok(None) };
        let load = |lw: &mut Self, v: VId| match lw.vty(v) {
            Ty::Ref(_, p @ Pointee::Agg(_)) => lw.emit(p.ty(), Op::Load(v)),
            _ => v,
        };
        let (a, b) = (load(self, recv), load(self, other));
        let ta = self.vty(a);
        if self.vty(b) != ta || self.aggs.borrow().owns_real_heap(ta) {
            return self.err(line, format!("型 {} の eq は段階 1 の対象外", ta.name()));
        }
        let file = self.def.file.clone();
        let mut g = Gen::new(self.p, self.aggs);
        let k = match g.need_eq(&sa, ta, &file) {
            Ok(k) => k,
            Err(w) => return self.err(line, format!("型 {} の eq は段階 1 の対象外: {}", ta.name(), w)),
        };
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(k.clone());
        Ok(Some(self.emit(Ty::Bool, Op::Call { callee: k, args: vec![a, b] })))
    }

    /// `x.hash(&mut state)` (`Option` / `Result` / 派生の `Hash` を持つ構造体・列挙型。受け手の型 `sa`): `Gen::need_hash` の関数を呼ぶ。
    /// 所有物を持つ型は値渡しで所有が移るので対象外。
    pub(super) fn agg_hash_call(&mut self, sa: Src, recv: VId, arg: &V, line: usize) -> LR<Option<VId>> {
        let a = match self.vty(recv) {
            Ty::Ref(_, p @ Pointee::Agg(_)) => self.emit(p.ty(), Op::Load(recv)),
            _ => recv,
        };
        let ta = self.vty(a);
        if self.aggs.borrow().owns_real_heap(ta) {
            return self.err(line, format!("型 {} の hash は段階 1 の対象外: 所有物を持つ型は値渡しで所有が移るため", ta.name()));
        }
        let Some(state) = self.expr(arg)? else { return Ok(None) };
        let st = self.vty(state);
        let file = self.def.file.clone();
        let mut g = Gen::new(self.p, self.aggs);
        let k = match g.need_hash(&sa, ta, st, &file) {
            Ok(k) => k,
            Err(w) => return self.err(line, format!("型 {} の hash は段階 1 の対象外: {}", ta.name(), w)),
        };
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(k.clone());
        Ok(Some(self.emit(Ty::Unit, Op::Call { callee: k, args: vec![a, state] })))
    }

    /// `x.display_fmt(&mut f)` / `x.debug_fmt(&mut f)` (x はスカラー): 一時の `String` へ `push_display` / `push_debug` と同じ表示の関数で書き、
    /// そのバイト列を `core.fmt.Formatter.push_bytes` へ渡す (戻り値は `push_bytes` の `Result<(), core.fmt.Error>`)。一時の領域は解放する。
    pub(super) fn scalar_fmt_call(&mut self, e: &V, recv: VId, mut sa: Src, debug: bool, farg: &V, line: usize) -> LR<Option<VId>> {
        let mut ta = self.vty(recv);
        let mut a = recv;
        if let (Ty::Ref(_, p), Src::Ref(_, inner, _)) = (ta, sa.clone()) {
            if !matches!(p, Pointee::Agg(_)) {
                ta = p.ty();
                a = self.emit(ta, Op::Load(a));
                sa = *inner;
            }
        }
        let rt = self.ty_of(e)?;
        if !matches!(rt, Ty::Res(Pay::Unit, _)) {
            return self.err(line, "display_fmt / debug_fmt の結果の型が Result<(), core.fmt.Error> でない");
        }
        let file = self.def.file.clone();
        let mut g = Gen::new_sink(self.p, self.aggs);
        let is_char = !debug && ta == Ty::U32 && matches!(&sa, Src::Prim(p) if p == "char");
        let made = if is_char { Ok(String::new()) } else if debug { g.need(&sa, ta, &file) } else { g.need_display(&sa, ta, &file) };
        let k = match made {
            Ok(k) => k,
            Err(w) => return self.err(line, format!("{} を下ろせない: {}", if debug { "debug_fmt" } else { "display_fmt" }, w)),
        };
        let Some(fm) = self.expr(farg)? else { return Ok(None) };
        if !matches!(self.vty(fm), Ty::Ref(true, Pointee::Agg(_))) {
            return self.err(line, "display_fmt / debug_fmt の Formatter の引数が &mut Formatter でない");
        }
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        // 一時の `String` の確保・書き込みは補助の関数 (origin = rt) に出し、利用者の関数に型なしの確保の命令を置かない。
        let key = format!("ksn.fmt.tmp.{}.{}@{}", if is_char { "char" } else { k.as_str() }, super::buf::tag(ta), self.def.name);
        let r = super::buf::aux_call_uses(self, key, &[a, fm], rt, &["alloc"], move |lw, p| {
            let (a, fm) = (p[0], p[1]);
            // 一時の `String` のヘッダ `{ptr, len, cap}` (空)。
            let n24 = lw.emit(Ty::Usize, Op::Const(24));
            let hp = lw.emit(Ty::Ptr(0), Op::HeapAlloc(n24));
            let null = lw.emit(Ty::Ptr(0), Op::Const(0));
            let zero = lw.emit(Ty::Usize, Op::Const(0));
            lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Ptr(0), p: hp, off: 0, v: null });
            lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Usize, p: hp, off: 8, v: zero });
            lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Usize, p: hp, off: 16, v: zero });
            if is_char {
                let Some(r) = super::ext::string_push_char(lw, e, line, hp, a, true) else {
                    return lw.err(line, "char の Display を下ろせない (String.push が無い)");
                };
                let Some(r) = r? else { return Ok(None) };
                super::coll::drop_value(lw, r, lw.vty(r));
            } else {
                lw.callees.insert(k.clone());
                lw.emit(Ty::Unit, Op::Call { callee: k, args: vec![a, hp] });
            }
            let fat = lw.fat_ty();
            let bp = lw.emit(Ty::Ptr(0), Op::MemLoad { p: hp, off: 0 });
            let bl = lw.emit(Ty::Usize, Op::MemLoad { p: hp, off: 8 });
            let bytes = lw.emit(fat, Op::Make { variant: None, fields: vec![bp, bl] });
            let pc = "core.fmt.Formatter.push_bytes".to_string();
            lw.callees.insert(pc.clone());
            let r = lw.emit(rt, Op::Call { callee: pc, args: vec![fm, bytes] });
            lw.emit(Ty::Unit, Op::HeapFree(bp));
            lw.emit(Ty::Unit, Op::HeapFree(hp));
            Ok(Some(r))
        })?
        .expect("補助の戻り値");
        Ok(Some(r))
    }

    /// `push_debug` / `push_display` で、値の型 `sa` が利用者の `debug_fmt` / `display_fmt` を持つ場合の下ろし。
    /// `core.fmt.Formatter` を作って利用者の関数へ `(&値, &mut Formatter)` で渡し、`written()` のバイト列を
    /// `String` の末尾へ追記する。関数の戻り値の `Result` は捨てる (木走査の `debug_str` と同じ)。
    fn user_fmt_sink(&mut self, e: &V, h: VId, a: VId, ta: Ty, sa: &Src, debug: bool) -> Option<LR<Option<VId>>> {
        let Src::Named(name, _, _) = sa else { return None };
        let m = if debug { "debug_fmt" } else { "display_fmt" };
        let fname = format!("{}.{}", name, m);
        let di = *self.p.funcs.get(&fname)?;
        let cd = &self.p.defs[di];
        if cd.body.is_none() {
            return None;
        }
        let rt = self.ty_of(e).ok()?;
        if !matches!(rt, Ty::Res(Pay::Unit, _)) {
            return None;
        }
        let Ty::Agg(ai) = ta else { return None };
        let ret = super::coll::sig_ty(self, &crate::types::from_v(&cd.ret, &std::collections::HashSet::new()))?;
        // 型表に `Formatter` を入れておく (補助の中で引く。利用者の関数の第 2 引数の型を先に解くと入る)。
        if let Some((_, pt)) = cd.params.get(1) {
            let _ = super::coll::sig_ty(self, &crate::types::from_v(pt, &std::collections::HashSet::new()));
        }
        // 値と `Formatter` の確保・書き込みは補助の関数 (origin = rt) に出し、利用者の関数に型なしの確保の命令を置かない。
        let key = format!("ksn.fmt.user.{}.{}@{}", fname, super::buf::tag(self.vty(h)), self.def.name);
        let aux = super::buf::aux_call_uses(self, key, &[h, a], Ty::Unit, &["alloc"], move |lw, p| {
            let (h, a) = (p[0], p[1]);
            // `self` の値を置く確保を作り `&T` にする。
            let asz = lw.aggs.borrow().defs[ai as usize].size;
            let an = lw.emit(Ty::Usize, Op::Const(asz as i128));
            let ap = lw.emit(Ty::Ptr(0), Op::HeapAlloc(an));
            lw.emit(Ty::Unit, Op::MemStore { ty: ta, p: ap, off: 0, v: a });
            let aref = lw.emit(Ty::Ref(false, Pointee::Agg(ai)), Op::Bitcast { src: Ty::Ptr(0), a: ap });
            // `Formatter` を生成して確保する (`&mut` と `&` は同じアドレスから)。
            let fi = lw.aggs.borrow().agg_index("core.fmt.Formatter").ok_or_else(|| "core.fmt.Formatter が型表にない".to_string())?;
            let fty = Ty::Agg(fi);
            let fsz = lw.aggs.borrow().defs[fi as usize].size;
            let cap = lw.emit(Ty::Usize, Op::Const(256));
            let newc = "core.fmt.Formatter.new".to_string();
            lw.callees.insert(newc.clone());
            let fv = lw.emit(fty, Op::Call { callee: newc, args: vec![cap] });
            let fnn = lw.emit(Ty::Usize, Op::Const(fsz as i128));
            let fp = lw.emit(Ty::Ptr(0), Op::HeapAlloc(fnn));
            lw.emit(Ty::Unit, Op::MemStore { ty: fty, p: fp, off: 0, v: fv });
            let fmut = lw.emit(Ty::Ref(true, Pointee::Agg(fi)), Op::Bitcast { src: Ty::Ptr(0), a: fp });
            let fsh = lw.emit(Ty::Ref(false, Pointee::Agg(fi)), Op::Bitcast { src: Ty::Ptr(0), a: fp });
            lw.callees.insert(fname.clone());
            let r = lw.emit(ret, Op::Call { callee: fname, args: vec![aref, fmut] });
            super::coll::drop_value(lw, r, ret);
            // 書いたバイト列 `written()` を `String` の末尾へ (`ksn.fmt.append`)。
            let wc = "core.fmt.Formatter.written".to_string();
            lw.callees.insert(wc.clone());
            let fat = lw.fat_ty();
            let bytes = lw.emit(fat, Op::Call { callee: wc, args: vec![fsh] });
            let hp = match lw.vty(h) {
                Ty::Ref(_, Pointee::Agg(_)) => lw.emit(Ty::Ptr(0), Op::Bitcast { src: lw.vty(h), a: h }),
                Ty::Agg(hi) => {
                    let hn = lw.emit(Ty::Usize, Op::Const(lw.aggs.borrow().defs[hi as usize].size as i128));
                    let hpv = lw.emit(Ty::Ptr(0), Op::HeapAlloc(hn));
                    lw.emit(Ty::Unit, Op::MemStore { ty: Ty::Agg(hi), p: hpv, off: 0, v: h });
                    hpv
                }
                _ => h,
            };
            let bp = lw.emit(Ty::Ptr(0), Op::Field { a: bytes, off: 0 });
            let bl = lw.emit(Ty::Usize, Op::Field { a: bytes, off: 8 });
            let app = super::debug::APPEND.to_string();
            lw.callees.insert(app.clone());
            lw.coll.extra.push((super::debug::append_fn(fat), std::collections::BTreeSet::new()));
            lw.emit(Ty::Unit, Op::Call { callee: app, args: vec![hp, bp, bl] });
            Ok(Some(lw.unit()))
        });
        match aux {
            Ok(_) => {}
            Err(x) => return Some(Err(x)),
        }
        let u = self.unit();
        Some(Ok(Some(self.emit(rt, Op::Ok(u)))))
    }

    /// `String` の場所の式 (局所変数・`*x`・`&x`・局所から始まるフィールドの連なり `p.name`) のヘッダの番地。移さずに読む。
    /// 場所でない式・`String` でない式は `None`。
    fn string_place_hdr(&mut self, e: &V) -> LR<Option<VId>> {
        let mut e = e;
        while nname(e) == "Unary" && matches!(crate::check::st(&nf(e)[0]).as_str(), "*" | "&") {
            e = &nf(e)[1];
        }
        if let Some(s) = super::coll::local_slot(self, e).filter(|s| matches!(self.coll.kinds.get(s), Some(super::coll::Kind::String))) {
            return Ok(Some(self.slots[s].0));
        }
        if matches!(nname(e), "Field" | "Path") {
            if let Some((s, names)) = super::own::chain_of(self, e) {
                if !names.is_empty() {
                    if let Some(src) = super::own::field_src(self, s, &names) {
                        let src = match src {
                            Src::Ref(_, inner, _) => *inner,
                            o => o,
                        };
                        if matches!(super::coll::kind_of(self, &src), Some(super::coll::Kind::String)) {
                            let line = nline(e);
                            return Ok(Some(super::own::place(self, s, &names, line)?.hdr));
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    /// 局所変数どうしの `String == String` / `!=`: ヘッダの参照を `<String>.$eq` に渡す (読むだけで移さない)。
    /// どちらかが局所変数の `String` でなければ `None` (従来の下ろしへ)。
    pub(super) fn string_eq_locals(&mut self, l: &V, r: &V, neg: bool) -> LR<Option<VId>> {
        let (Some(hl), Some(hr)) = (self.string_place_hdr(l)?, self.string_place_hdr(r)?) else { return Ok(None) };
        let fat = self.aggs.borrow_mut().stderr_fat(self.p)?;
        let mut g = Gen::new(self.p, self.aggs);
        let src = Src::Named("alloc.string.String".to_string(), vec![], crate::types::Rgs::default());
        let k = g.need_eq(&src, Ty::Ptr(0), &self.def.file.clone())?;
        let _ = fat;
        for (f, c) in std::mem::take(&mut g.out) {
            self.coll.extra.push((f, c));
        }
        self.callees.insert(k.clone());
        let same = self.emit(Ty::Bool, Op::Call { callee: k, args: vec![hl, hr] });
        if neg {
            return Ok(Some(self.emit(Ty::Bool, Op::Not(same))));
        }
        Ok(Some(same))
    }

    pub(super) fn call_debug(&mut self, dbg: &str, v: VId) {
        self.emit(Ty::Unit, Op::Call { callee: dbg.to_string(), args: vec![v] });
    }
}

/// 比較の型: スカラーへの参照 (`Option<&u8>` の `&u8`) は値で持つので、参照を外す。
fn norm_src(s: &crate::types::Ty) -> crate::types::Ty {
    use crate::types::Ty as S;
    match s {
        S::Ref(_, inner, _) if matches!(&**inner, S::Prim(p) if p != "str") => norm_src(inner),
        S::Ref(m, inner, _) => S::Ref(*m, Box::new(norm_src(inner)), crate::types::Region::Unk),
        S::Named(n, a, _) => S::Named(n.clone(), a.iter().map(norm_src).collect(), crate::types::Rgs::default()),
        o => o.clone(),
    }
}
