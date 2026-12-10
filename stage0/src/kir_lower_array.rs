//! 配列リテラル `[e1, e2, ...]` の下ろし (段階 1)。`kir_lower` の子モジュール。
//!
//! KIR に配列の型はない。配列の値は、要素を並べたフレームの領域と長さの `{ptr, len}` (スライスと同じ値の形) で持つ。
//! 要素は整数・浮動小数・bool・ptr (バイト記憶で読み書きできる型) だけ。扱う形:
//! - `for x in [..]` (`coll::for_expr`)、`let a = [..]` と `for x in a` (`a` はスライスの局所として扱う)。
//! `[e; N]` (`ArrayRep`) は、長さ N が整数リテラルで、要素がスカラーのときだけ下ろす。N 回の書き込みは
//! 小さなループ (ブロック 2 つ) にする (N を展開しない)。
//! 配列の引数・戻り値・フィールドは対象外 (KIR に型がないので、理由付きで未対応にする)。
//! リテラルのフレームの領域は式の評価ごとに確保する (ループの中で評価すると、領域はループの回数だけ増える)。
//! 配列は Copy の値 (意味の基準 V1): 局所の配列を値として読む所 (`let`・代入・`for v in x`・`capture [move x]`・欄へ入れる) は
//! `array_copy` で写す。写し先は関数の入口で読む式の場所ごとに 1 回取るので、ループで回しても増えない
//! (`capture [move x]` だけは評価ごとに取る: ループで作ったクロージャがそれぞれの写しを持つため)。

use crate::check::{items, nf, nlineno as nline, nname};
use crate::kir::{Aop, AggKind, Cc, Mode, Op, Pointee, Ty, VId};
use crate::types::Ty as Src;
use crate::parser::V;

use super::coll::{elem_size, owns_heap_pub, store_elem};
use super::{Lw, LR};

/// 配列の要素にできる型: 整数・浮動小数・bool・ptr、と所有物を持たない集成体 (値の写しで並べる)。
fn elem_ok(lw: &Lw, t: Ty) -> bool {
    t.is_int() || t.is_float() || t.is_ptr() || matches!(t, Ty::Bool) || (matches!(t, Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..)) && !owns_heap_pub(lw, t))
}

/// これ以下の大きさ (バイト) の配列の写しは集成体として 1 回で読み書きする (それより大きいものはループで写す)。
const SMALL_COPY: u32 = 64;

/// 要素 `size` バイトを `n` 個並べた領域の大きさ。`FrameBytes` の幅 (u32) に入らないときは `None` (溢れで panic させない)。
fn frame_bytes(size: u32, n: u64) -> Option<u32> {
    u32::try_from(n.checked_mul(size as u64)?).ok()
}

impl<'a> Lw<'a> {
    /// `[]` の値 (`{ptr, len=0}`)。長さ 0 なので読まれない。要素の型は値に出ない (文脈の型は検査が持つ)。
    pub(super) fn empty_array(&mut self, e: Option<&V>, want: Option<Ty>) -> VId {
        let base = self.emit(Ty::Ptr(0), Op::FrameBytes { size: 1 });
        let n = self.emit(Ty::Usize, Op::Const(0));
        // 要素の型は文脈の型 (検査の結果) から取る。決まらなければ u8 の列。
        let fat = want
            .or_else(|| e.and_then(|e| self.ty_of(e).ok()))
            .filter(|t| self.is_fat(*t))
            .or_else(|| match e.and_then(|e| self.src_ty(e).ok()) {
                Some(t @ Src::Array(..)) => Some(self.fat_of_elem_src(&t)),
                _ => None,
            })
            .unwrap_or_else(|| self.fat_ty());
        self.emit(fat, Op::Make { variant: None, fields: vec![base, n] })
    }

    /// `[e1, e2, ...]` の値 (`{ptr, len}`) と要素の型。対象外なら理由付きで止める。
    pub(super) fn array_lit(&mut self, e: &V) -> LR<Option<(VId, Ty)>> {
        let line = nline(e);
        let elems = items(&nf(e)[0]).to_vec();
        if elems.is_empty() {
            return self.err(line, "空の配列リテラルは段階 1 の対象外");
        }
        let mut vs = vec![];
        for x in &elems {
            match self.expr(x)? {
                Some(v) => vs.push(v),
                None => return Ok(None),
            }
        }
        let et = self.vty(vs[0]);
        if !elem_ok(self, et) {
            return self.err(line, "配列の要素の型は段階 1 の対象外 (要素は整数・浮動小数・bool・ptr、所有物を持たない集成体だけ)");
        }
        if vs.iter().any(|v| self.vty(*v) != et) {
            return self.err(line, "配列の要素の型がそろっていない");
        }
        let Some(size) = elem_size(self, et) else {
            return self.err(line, "配列の要素の大きさが決まらない (段階 1 の対象外)");
        };
        let Some(total) = frame_bytes(size, vs.len() as u64) else {
            return self.err(line, "配列が大きすぎる (段階 1 の対象外)");
        };
        let base = self.emit(Ty::Ptr(0), Op::FrameBytes { size: total });
        for (i, v) in vs.iter().enumerate() {
            let p = if i == 0 { base } else {
                let off = self.emit(Ty::Usize, Op::Const((size * i as u32) as i128));
                self.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off })
            };
            store_elem(self, p, et, *v);
        }
        let n = self.emit(Ty::Usize, Op::Const(vs.len() as i128));
        let fat = self.fat_of_elem(et);
        Ok(Some((self.emit(fat, Op::Make { variant: None, fields: vec![base, n] }), et)))
    }

    /// 配列の値 `fat` (`{ptr, len}`、型 `src` は `[T; N]`) の写し (意味の基準 V1: 配列は Copy の値)。値として読む所 (`let`・代入・
    /// 取り込み・`for v in x`) で呼ぶ。写し先は関数の入口で 1 回取る領域 (読む式の場所ごとに 1 つ) なので、ループで回しても増えない。
    /// 同じ場所の写しは前の周の写しを上書きするが、前の周の写しを持つ束縛はその周で終わっている (`let` は周ごとに新しく、代入は同じ束縛へ入る)。
    pub(super) fn array_copy(&mut self, fat: VId, src: &Src, line: usize) -> LR<VId> {
        self.array_copy_in(fat, src, line, false)
    }

    /// `array_copy` の、写し先を評価ごとに取る版 (`capture [move x]`: ループで作ったクロージャがそれぞれの写しを持つ)。
    pub(super) fn array_copy_fresh(&mut self, fat: VId, src: &Src, line: usize) -> LR<VId> {
        self.array_copy_in(fat, src, line, true)
    }

    fn array_copy_in(&mut self, fat: VId, src: &Src, line: usize, fresh: bool) -> LR<VId> {
        let ai = match self.conv_t(src) {
            Some(Ty::Agg(ai)) if matches!(self.agg_def(ai).kind, AggKind::Array(..)) => ai,
            _ => return self.err(line, "長さか要素の型が分からない配列の写しは段階 1 の対象外"),
        };
        let d = self.agg_def(ai);
        let AggKind::Array(et, n) = d.kind else { unreachable!() };
        // 局所の配列の配列は要素を `{ptr, len}` で並べる (集成体 `[[T; M]; N]` の詰めた形と幅が違う)。
        // 要素の番地を写すだけでは中の配列を共有してしまうので下ろさない。
        if matches!(et, Ty::Agg(ei) if matches!(self.agg_def(ei).kind, AggKind::Array(..))) {
            return self.err(line, "配列の配列の写しは段階 1 の対象外 (局所の配列は要素を {ptr, len} で並べ、写すと中の配列を共有する)");
        }
        let base = self.emit(Ty::Ptr(0), Op::Field { a: fat, off: 0 });
        let dst = if fresh { self.emit(Ty::Ptr(0), Op::FrameBytes { size: d.size.max(1) }) } else { super::coll::emit_alloca(self, d.size.max(1)) };
        if d.size <= SMALL_COPY {
            let r = self.emit(Ty::Ref(false, Pointee::Agg(ai)), Op::Bitcast { src: Ty::Ptr(0), a: base });
            let v = self.emit(Ty::Agg(ai), Op::Load(r));
            store_elem(self, dst, Ty::Agg(ai), v);
        } else {
            // 大きな配列は集成体として丸ごと読まない (VM は要素ごとのスロットを取って上限を超え、LLVM は幅 N の整数を読む)。
            // スカラーの要素はその幅で、集成体の要素はバイトで、小さなループで写す。
            let w = match (et, elem_size(self, et)) {
                (Ty::Agg(_) | Ty::Opt(_) | Ty::Res(..), _) | (_, None) => 1,
                (_, Some(s)) => s,
            };
            let ut = match w {
                8 => Ty::U64,
                4 => Ty::U32,
                2 => Ty::U16,
                _ => Ty::U8,
            };
            let w = if ut == Ty::U8 { 1 } else { w };
            let count = self.emit(Ty::Usize, Op::Const((d.size / w) as i128));
            let zero = self.emit(Ty::Usize, Op::Const(0));
            let (hb, hp) = self.new_block(&[Ty::Usize]);
            let (bb, _) = self.new_block(&[]);
            let (xb, _) = self.new_block(&[]);
            self.goto(hb, vec![zero]);
            self.cur = Some(hb);
            let c = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: hp[0], b: count });
            self.branch(c, (bb, vec![]), (xb, vec![]));
            self.cur = Some(bb);
            let k = self.emit(Ty::Usize, Op::Const(w as i128));
            let off = self.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: hp[0], b: k });
            let sp = self.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off });
            let x = self.emit(ut, Op::MemLoad { p: sp, off: 0 });
            let dp = self.emit(Ty::Ptr(0), Op::PtrAdd { p: dst, off });
            self.emit(Ty::Unit, Op::MemStore { ty: ut, p: dp, off: 0, v: x });
            let one = self.emit(Ty::Usize, Op::Const(1));
            let next = self.emit(Ty::Usize, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a: hp[0], b: one });
            self.goto(hb, vec![next]);
            self.cur = Some(xb);
        }
        let len = self.emit(Ty::Usize, Op::Const(n as i128));
        let fat_t = self.fat_of_elem(et);
        Ok(self.emit(fat_t, Op::Make { variant: None, fields: vec![dst, len] }))
    }

    /// 配列の集成体の値 `v` (構造体の欄 `s.arr` の読み) を、局所の配列の形 (`{ptr, len}`) にする。値を関数の入口で取る領域へ置く
    /// (欄の読みが既に写しなので、置き場は `array_copy` と同じく式の場所ごとに 1 つ)。配列の集成体でなければ `v` のまま。
    /// 式 `e` が欄の読み (`s.arr`・`self.arr`) のときだけ。配列の配列の要素 (`let r = aa[1]`) は、局所の配列が要素を `{ptr, len}` で
    /// 並べるのに添字の読みが `[T; M]` の値として読むので、ここで包むと番地を値として読んでしまう (従来どおり下ろしの検査で断る)。
    pub(super) fn array_to_fat(&mut self, e: &V, v: VId) -> VId {
        let field = matches!(nname(e), "Field" | "Call" | "MCall") || (nname(e) == "Path" && crate::check::strs(&nf(e)[0]).len() > 1);
        let Ty::Agg(ai) = self.vty(v) else { return v };
        if !field {
            return v;
        }
        let d = self.agg_def(ai);
        let AggKind::Array(et, n) = d.kind else { return v };
        // 欄の配列の配列 (`s.grid`) は要素を詰めて持つので、要素を `{ptr, len}` で並べる局所の形にはできない (下ろしの検査で断る)。
        if matches!(et, Ty::Agg(ei) if matches!(self.agg_def(ei).kind, AggKind::Array(..))) {
            return v;
        }
        let dst = super::coll::emit_alloca(self, d.size.max(1));
        store_elem(self, dst, Ty::Agg(ai), v);
        let len = self.emit(Ty::Usize, Op::Const(n as i128));
        let fat_t = self.fat_of_elem(et);
        self.emit(fat_t, Op::Make { variant: None, fields: vec![dst, len] })
    }

    /// `[e; N]` の値 (`{ptr, len}`)。N は整数リテラル、要素 `e` はスカラー (整数・浮動小数・bool・ptr)。
    /// 要素を 1 つ評価し、N 回の書き込みを loop で行う (ブロック `header(i)` → `body` → `header(i+1)`、終わりは `exit`)。
    pub(super) fn array_rep(&mut self, e: &V) -> LR<Option<VId>> {
        let line = nline(e);
        let f = nf(e);
        let Some(n) = (match &f[1] {
            crate::parser::V::N(s) => s.replace('_', "").parse::<u64>().ok(),
            // 整数リテラルで書かれた定数 (`[x; t.N]`)
            crate::parser::V::L(xs) if xs.len() == 2 && crate::check::st(&xs[0]) == "cname" => {
                let name = crate::check::st(&xs[1]);
                // const パラメータ (`[x; M]`): いま下ろしている単相インスタンスの束縛 (`ConstScope`)。
                if let Some(n) = crate::types::array_len(&f[1]) {
                    u64::try_from(n).ok()
                } else {
                    match self.p.defs.iter().find(|d| d.kw == "const" && d.name == name) {
                        Some(d) => match d.init.as_ref() {
                            Some(init) if crate::check::nname(init) == "Lit" && crate::check::st(&nf(init)[0]) == "int" => {
                                super::parse_int(&nf(init)[1]).and_then(|v| u64::try_from(v).ok())
                            }
                            _ => None,
                        },
                        _ => None,
                    }
                }
            }
            _ => None,
        }) else {
            return self.err(line, "配列の長さはリテラルか整数リテラルの定数だけ段階 1 の対象");
        };
        let Some(x) = self.expr(&f[0])? else { return Ok(None) };
        let et = self.vty(x);
        if !elem_ok(self, et) {
            return self.err(line, "配列の要素の型は段階 1 の対象外 (要素は整数・浮動小数・bool・ptr、所有物を持たない集成体だけ)");
        }
        let Some(size) = elem_size(self, et) else {
            return self.err(line, "配列の要素の大きさが決まらない (段階 1 の対象外)");
        };
        let Some(total) = frame_bytes(size, n) else {
            return self.err(line, "配列が大きすぎる (段階 1 の対象外)");
        };
        // 空の配列 (`[x; 0]`) も領域は 1 バイト確保する (`frame.bytes` は 1 以上のはず。長さ 0 なので読まれない)。
        let base = self.emit(Ty::Ptr(0), Op::FrameBytes { size: total.max(1) });
        let zero = self.emit(Ty::Usize, Op::Const(0));
        let (hb, hp) = self.new_block(&[Ty::Usize]);
        self.goto(hb, vec![zero]);

        self.cur = Some(hb);
        let limit = self.emit(Ty::Usize, Op::Const(n as i128));
        let (bb, _) = self.new_block(&[]);
        let (xb, _) = self.new_block(&[]);
        let cond = self.emit(Ty::Bool, Op::Cmp { cc: Cc::Lt, ty: Ty::Usize, a: hp[0], b: limit });
        self.branch(cond, (bb, vec![]), (xb, vec![]));

        self.cur = Some(bb);
        let off = if size == 1 {
            hp[0]
        } else {
            let k = self.emit(Ty::Usize, Op::Const(size as i128));
            self.emit(Ty::Usize, Op::Arith { op: Aop::Mul, mode: Mode::Wrap, a: hp[0], b: k })
        };
        let p = self.emit(Ty::Ptr(0), Op::PtrAdd { p: base, off });
        super::coll::store_elem(self, p, et, x);
        let one = self.emit(Ty::Usize, Op::Const(1));
        let next = self.emit(Ty::Usize, Op::Arith { op: Aop::Add, mode: Mode::Wrap, a: hp[0], b: one });
        self.goto(hb, vec![next]);

        self.cur = Some(xb);
        let len = self.emit(Ty::Usize, Op::Const(n as i128));
        let fat = self.fat_of_elem(et);
        Ok(Some(self.emit(fat, Op::Make { variant: None, fields: vec![base, len] })))
    }
}
