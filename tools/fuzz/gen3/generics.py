"""差分ファジングの断片生成器: 総称 (generics)。

扱う機能: 型引数を持つ関数、トレイト境界 (core.cmp.Ord・core.ops.Fn・利用者のトレイト)、Fn 境界の効果と panics の変数 (`E: uses, P: panics`)、
効果引数を含む明示の型引数 (`::<u32, []>`・`::<never>`)、総称の構造体・列挙型とそのメソッド、
`&dyn Tr` と `Box<dyn Tr + 'static>` の vtable 呼び出し、型引数ごとに単相化される再帰 (`stack N`)、
総称の型の手書き Drop (破棄の順序を、値に持たせた生のポインタの履歴で見る)。

`gen(rng, uid)` は fuzz3.py の断片の形 `{'defs', 'body', 'unsafe'}` を返す。
"""

UINTS = ["u8", "u16", "u32", "u64"]
SINTS = ["i8", "i16", "i32", "i64"]
BITS = {"u8": 8, "u16": 16, "u32": 32, "u64": 64, "i8": 8, "i16": 16, "i32": 32, "i64": 64}


def num(v, ty):
    """整数リテラル (5 桁以上は 3 桁ごとに `_` で区切る正規形)。"""
    s = str(abs(v))
    if len(s) >= 5:
        g = []
        while s:
            g.insert(0, s[-3:])
            s = s[:-3]
        s = "_".join(g)
    return ("-" if v < 0 else "") + s + ty


class G:
    def __init__(self, rng, uid):
        self.r = rng
        self.u = uid
        self.n = 0
        self.defs = []
        self.body = []
        self.need_pi = False

    def nm(self, s):
        return "t.%s_%s" % (self.u, s)

    def loc(self, s):
        self.n += 1
        return "%s_%s%d" % (self.u, s, self.n)

    def lit(self, ty, neg=True):
        b = BITS[ty]
        r = self.r.random()
        if ty in UINTS:
            hi = 2 ** b - 1
            v = self.r.choice([0, 1, 2, hi, hi - 1]) if r < 0.2 else self.r.randint(0, min(hi, 1000 if r < 0.7 else hi))
        else:
            lo, hi = -(2 ** (b - 1)), 2 ** (b - 1) - 1
            v = self.r.choice([0, 1, -1, lo, hi]) if r < 0.2 else self.r.randint(max(lo, -1000) if r < 0.7 else lo, min(hi, 1000) if r < 0.7 else hi)
            if not neg:
                v = abs(v) if v != lo else hi
        if ty == "i64" and v == -(2 ** 63):
            v = -(2 ** 63) + 1  # 単項 `-` と最小値のリテラルは避ける
        return num(v, ty)

    def op(self, ty):
        """演算の被演算子のリテラル (0 と 1 は `x ^ 0` などの lint E2062 に当たるので避ける)。"""
        while True:
            v = self.lit(ty, neg=False)
            if v.split(ty)[0].replace("_", "") not in ("0", "1"):
                return v

    def show(self, tag, e, ty):
        """値を表示する文 (広げてから印字の補助関数へ)。"""
        if ty == "u64":
            return '%s("%s ", %s)' % (self.nm("pu"), tag, e)
        if ty in UINTS:
            return '%s("%s ", u64.from_%s(%s))' % (self.nm("pu"), tag, ty, e)
        if ty == "bool":
            return '%s("%s ", if %s {\n    1u64\n} else {\n    0u64\n})' % (self.nm("pu"), tag, e)
        self.need_pi = True
        if ty == "i64":
            return '%s("%s ", %s)' % (self.nm("pi"), tag, e)
        return '%s("%s ", i64.from_%s(%s))' % (self.nm("pi"), tag, ty, e)

    def emit(self, *lines):
        # 複数行の式を埋めた行は、続きの行に 1 行目の字下げを足す (fmt は字下げが崩れた入力を読めない)
        for l in lines:
            ls = l.split("\n")
            ind = " " * (len(ls[0]) - len(ls[0].lstrip(" ")))
            self.body.extend([ls[0]] + [ind + x for x in ls[1:]])

    def ity(self):
        return self.r.choice(UINTS + SINTS)

    # ---- 機能: core.cmp.Ord 境界 ----
    def f_ord(self):
        mx, mn, cl, on = self.nm("mx"), self.nm("mn"), self.nm("clamp"), self.nm("ordn")
        less_first = self.r.random() < 0.5
        self.defs.append("""fn %s[T: core.cmp.Ord](a: T, b: T) -> T uses [] panics never
    match a.cmp(&b) {
        core.cmp.Ordering.%s => b
        core.cmp.Ordering.Equal => a
        core.cmp.Ordering.%s => a
    }
end %s""" % (mx, "Less" if less_first else "Greater", "Greater" if less_first else "Less", mx))
        # less_first なら mx は最大、そうでなければ最小を返す (どちらでも決定的)
        self.defs.append("""fn %s[T: core.cmp.Ord](a: T, b: T) -> T uses [] panics never
    match b.cmp(&a) {
        core.cmp.Ordering.Less => b
        core.cmp.Ordering.Equal => a
        core.cmp.Ordering.Greater => a
    }
end %s""" % (mn, mn))
        self.defs.append("""fn %s[T: core.cmp.Ord](x: T, lo: T, hi: T) -> T uses [] panics never
    %s(lo, %s(x, hi))
end %s""" % (cl, mx, mn, cl))
        self.defs.append("""fn %s[T: core.cmp.Ord](a: &T, b: &T) -> u64 uses [] panics never
    match a.cmp(b) {
        core.cmp.Ordering.Less => 1u64
        core.cmp.Ordering.Equal => 2u64
        core.cmp.Ordering.Greater => 3u64
    }
end %s""" % (on, on))
        for _ in range(self.r.randint(2, 5)):
            ty = self.ity()
            e = self.ord_expr(ty, self.r.randint(1, 3))
            v = self.loc("o")
            self.emit("let %s = %s" % (v, e), self.show("ord." + ty, v, ty))
            if self.r.random() < 0.4:
                w = self.loc("o")
                self.emit("let %s = %s" % (w, self.lit(ty)),
                          self.show("ordn", "%s(&%s, &%s)" % (on, v, w), "u64"))
        if self.r.random() < 0.6:
            # スライスの上の総称 (境界 2 つ)。最大を返す
            best = self.nm("best")
            self.defs.append("""fn %s[T: core.cmp.Ord + core.ops.Copy](xs: &[T]) -> Option<T> uses [] panics never
    let mut best: Option<T> = None
    for x in xs.iter() {
        match best {
            Some(b) => {
                if x.cmp(&b) == core.cmp.Ordering.Greater {
                    best = Some(*x)
                }
            }
            None => {
                best = Some(*x)
            }
        }
    }
    best
end %s""" % (best, best))
            for _ in range(self.r.randint(1, 3)):
                ty = self.ity()
                a, x = self.loc("arr"), self.loc("x")
                n = self.r.randint(0, 6)
                els = [self.lit(ty) for _ in range(n)]
                while len(", ".join(els)) > 70:  # 1 行 100 字に収める
                    els.pop()
                n, el = len(els), ", ".join(els)
                self.emit("let %s: [%s; %d] = [%s]" % (a, ty, n, el),
                          "match %s(%s.as_slice()) {" % (best, a),
                          "    Some(%s) => %s" % (x, self.show("best", x, ty)),
                          "    None => %s" % self.show("best.none", "0u64", "u64"),
                          "}")

    def ord_expr(self, ty, d):
        for _ in range(10):
            e = self._ord_expr(ty, d)
            if len(e) <= 64:
                return e
        return self.lit(ty)

    def _ord_expr(self, ty, d):
        if d == 0 or self.r.random() < 0.25:
            return self.lit(ty)
        tf = "::<%s>" % ty if self.r.random() < 0.3 else ""
        k = self.r.randint(0, 2)
        if k == 2:
            return "%s%s(%s, %s, %s)" % (self.nm("clamp"), tf, self._ord_expr(ty, d - 1), self.lit(ty), self.lit(ty))
        f = self.nm("mx" if k == 0 else "mn")
        return "%s%s(%s, %s)" % (f, tf, self._ord_expr(ty, d - 1), self._ord_expr(ty, d - 1))

    # ---- 機能: core.ops.Fn 境界とクロージャ ----
    def f_fn(self):
        ap, inc, two = self.nm("ap"), self.nm("inc"), self.nm("two")
        self.defs.append("""fn %s[F: core.ops.Fn<(u64,), u64>](f: F, x: u64, n: u32) -> u64 uses [] panics never
    let mut acc = x
    for _i in core.iter.range(0u32, n) {
        acc = f(acc)
    }
    acc
end %s""" % (ap, ap))
        self.defs.append("""fn %s(x: u64) -> u64 uses [] panics never
    x.wrapping_mul(%s).wrapping_add(%s)
end %s""" % (inc, self.op("u64"), self.op("u64"), inc))
        # 省略できる境界は 1 つなので、2 つ目は効果を明示する
        self.defs.append("""fn %s[F: core.ops.Fn<(u64,), u64>, H: core.ops.Fn<(u64,), u64, [], never>](f: F, h: H, x: u64) -> u64 uses [] panics never
    h(f(h(x)))
end %s""" % (two, two))
        for _ in range(self.r.randint(2, 4)):
            v = self.loc("f")
            n = self.r.choice([0, 1, 2, 3, self.r.randint(4, 40)])
            x0 = self.lit("u64")
            k = self.r.randint(0, 3) if self.r.random() < 0.9 else 4
            if k == 0:
                self.emit("let %s = %s(%s, %s, %s)" % (v, ap, inc, x0, num(n, "u32")))
            elif k == 1:
                c = self.loc("k")
                self.emit("let %s = %s" % (c, self.lit("u64")),
                          "let %s = %s(fn(y: u64) -> u64 capture [&%s] {\n    y.wrapping_mul(*%s) ^ %s\n}, %s, %s)"
                          % (v, ap, c, c, self.op("u64"), x0, num(n, "u32")))
            elif k == 2:
                # 呼び出しの順序が出力に出るクロージャ (効果は呼び出し側に伝わる)
                self.emit("let %s = %s(fn(y: u64) -> u64 capture [] {\n    %s\n    y.wrapping_add(%s)\n}, %s, %s)"
                          % (v, ap, self.show("cl", "y", "u64"), self.op("u64"), x0, num(min(n, 5), "u32")))
            elif k == 3:
                h = "fn(z: u64) -> u64 capture [] {\n    z.wrapping_shl(%s)\n}" % num(self.r.randint(1, 63), "u32")
                f = inc if self.r.random() < 0.5 else "fn(z: u64) -> u64 capture [] {\n    %s\n    z ^ %s\n}" % (
                    self.show("tw", "z", "u64"), self.op("u64"))
                self.emit("let %s = %s(%s, %s, %s)" % (v, two, f, h, x0))
            else:
                # まれに溢れる `+` (panic の文言と終了コードを比べる)
                self.emit("let %s = %s(fn(y: u64) -> u64 capture [] {\n    y + %s\n}, %s, %s)"
                          % (v, ap, self.op("u64"), x0, num(min(n, 3), "u32")))
            self.emit(self.show("fn", v, "u64"))

    # ---- 機能: Fn 境界の効果と panics の変数 (E・P) を持つ総称の関数 (段 1b の FZ の PF の形) ----
    def f_pvar(self):
        apv, twv = self.nm("apv"), self.nm("twv")
        self.defs.append("""fn %s[F: core.ops.Fn<(u64,), u64, E, P>, E: uses, P: panics](f: F, x: u64, n: u32) -> u64 uses [E] panics P
    let mut acc = x
    for _i in core.iter.range(0u32, n) {
        acc = f(acc)
    }
    acc
end %s""" % (apv, apv))
        # 変数の関数から変数の関数を呼ぶ (P を渡す)
        self.defs.append("""fn %s[F: core.ops.Fn<(u64,), u64, E, P>, E: uses, P: panics](f: F, x: u64) -> u64 uses [E] panics P
    %s(f, x, 2u32)
end %s""" % (twv, apv, twv))
        for _ in range(self.r.randint(2, 4)):
            v = self.loc("p")
            n = self.r.choice([0, 1, 2, 3, self.r.randint(4, 40)])
            x0 = self.lit("u64")
            k = self.r.randint(0, 2) if self.r.random() < 0.95 else 3
            if k == 0:
                c = self.loc("k")
                self.emit("let %s = %s" % (c, self.lit("u64")),
                          "let %s = %s(fn(y: u64) -> u64 capture [&%s] {\n    y.wrapping_mul(*%s) ^ %s\n}, %s, %s)"
                          % (v, apv, c, c, self.op("u64"), x0, num(n, "u32")))
            elif k == 1:
                # 効果 E を持つクロージャ (出力の順序を比べる)
                self.emit("let %s = %s(fn(y: u64) -> u64 capture [] {\n    %s\n    y.wrapping_add(%s)\n}, %s, %s)"
                          % (v, apv, self.show("pv", "y", "u64"), self.op("u64"), x0, num(min(n, 5), "u32")))
            elif k == 2:
                self.emit("let %s = %s(fn(y: u64) -> u64 capture [] {\n    y.wrapping_shl(%s) ^ %s\n}, %s)"
                          % (v, twv, num(self.r.randint(1, 63), "u32"), self.op("u64"), x0))
            else:
                # まれに溢れる `+` (P は may に実体化される。--never では check で止まる)
                self.emit("let %s = %s(fn(y: u64) -> u64 capture [] {\n    y + %s\n}, %s)" % (v, twv, self.op("u64"), x0))
            self.emit(self.show("pv", v, "u64"))

    # ---- 機能: 利用者のトレイト・境界・&dyn・Box<dyn> ----
    def f_trait(self):
        tr = self.nm("Tr")
        eff = self.r.random() < 0.35  # 効果引数を持つトレイト (ネイティブは dyn を退避しうる)
        sup = self.r.random() < 0.4
        base = self.nm("Base")
        targs = "<[], never>" if eff else ""
        tparams = "[E: uses, P: panics]" if eff else ""
        ue = "uses [E] panics P" if eff else "uses [] panics never"
        if sup:
            self.defs.append("trait %s\n    fn tag(self: &Self) -> u64 uses [] panics never\nend %s" % (base, base))
        self.defs.append("""trait %s%s%s
    fn val(self: &Self, k: u64) -> u64 %s
    fn bump(self: &mut Self) -> () %s
end %s""" % (tr, tparams, " requires %s" % base if sup else "", ue, ue, tr))
        types = []
        for i in range(self.r.randint(2, 3)):
            ty = self.nm("S%d" % i)
            fields = ["x"] if i == 0 else ["x", "y"]
            self.defs.append("type %s\n%s\nend %s" % (ty, "\n".join("    %s: u64" % f for f in fields), ty))
            f = self.r.choice(["self.x.wrapping_mul(k)", "self.x ^ k", "k.wrapping_sub(self.x)", "self.x.wrapping_shl(3u32) | k"])
            if len(fields) == 2:
                f = "%s.wrapping_add(self.y)" % f
            bmp = "self.x = self.x.wrapping_add(%s)" % self.op("u64")
            if len(fields) == 2 and self.r.random() < 0.5:
                bmp += "\n    self.y = self.y ^ self.x"
            self.defs.append("""impl %s%s for %s
fn %s.val(self: &%s, k: u64) -> u64 uses [] panics never impls %s%s
    %s
end %s.val

fn %s.bump(self: &mut %s) -> () uses [] panics never impls %s%s
    %s
end %s.bump""" % (tr, targs, ty, ty, ty, tr, targs, f, ty, ty, ty, tr, targs, bmp, ty))
            if sup:
                self.defs.append("""impl %s for %s
fn %s.tag(self: &%s) -> u64 uses [] panics never impls %s
    %s
end %s.tag""" % (base, ty, ty, ty, base, num(i * 100 + self.r.randint(1, 99), "u64"), ty))
            types.append((ty, fields))
        dt = "dyn %s%s + 'static" % (tr, targs)
        gb = "X: %s%s" % (tr, targs)
        gv, gm, dv, dm = self.nm("gv"), self.nm("gm"), self.nm("dv"), self.nm("dm")
        self.defs.append("""fn %s[%s](x: &X, k: u64) -> u64 uses [] panics never
    x.val(k)
end %s""" % (gv, gb, gv))
        self.defs.append("""fn %s[%s](x: &mut X) -> u64 uses [] panics never
    x.bump()
    x.val(1u64)
end %s""" % (gm, gb, gm))
        self.defs.append("""fn %s(x: &%s, k: u64) -> u64 uses [] panics never
    x.val(k)%s
end %s""" % (dv, dt, ".wrapping_add(x.tag())" if sup else "", dv))
        self.defs.append("""fn %s(x: &mut %s) -> () uses [] panics never
    x.bump()
end %s""" % (dm, dt, dm))
        vs = []
        for _ in range(self.r.randint(2, 4)):
            ty, fields = self.r.choice(types)
            v = self.loc("s")
            self.emit("let mut %s = %s {\n%s\n}" % (v, ty, "\n".join("    %s: %s" % (f, self.lit("u64")) for f in fields)))
            vs.append(v)
        for _ in range(self.r.randint(3, 7)):
            v = self.r.choice(vs)
            k = self.r.randint(0, 4)
            if k == 0:
                self.emit(self.show("gv", "%s(&%s, %s)" % (gv, v, self.lit("u64")), "u64"))
            elif k == 1:
                self.emit(self.show("gm", "%s(&mut %s)" % (gm, v), "u64"))
            elif k == 2:
                self.emit(self.show("dv", "%s(&%s, %s)" % (dv, v, self.lit("u64")), "u64"))
            elif k == 3:
                self.emit("%s(&mut %s)" % (dm, v))
            else:
                self.emit(self.show("mv", "%s.val(%s)" % (v, self.lit("u64")), "u64"))
        if self.r.random() < 0.5:
            # 境界つきの型引数を持つ構造体とその総称メソッド
            hd = self.nm("Hold")
            self.defs.append("type %s[%s]\n    x: X\n    n: u64\nend %s" % (hd, gb, hd))
            self.defs.append("""fn %s.run[%s](self: &mut %s<X>) -> u64 uses [] panics never
    self.x.bump()
    self.n = self.n.wrapping_add(1u64)
    self.x.val(self.n)
end %s.run""" % (hd, gb, hd, hd))
            ty, fields = self.r.choice(types)
            h = self.loc("h")
            self.emit("let mut %s = %s {\n    x: %s {\n%s\n    }\n    n: %s\n}"
                      % (h, hd, ty, "\n".join("        %s: %s" % (f, self.lit("u64")) for f in fields), self.lit("u64")))
            for _ in range(self.r.randint(1, 3)):
                self.emit(self.show("hold", "%s.run()" % h, "u64"))
            self.emit(self.show("hold.dyn", "%s(&%s.x, %s)" % (dv, h, self.lit("u64")), "u64"))
        if self.r.random() < 0.6:
            self.boxes(tr, targs, dt, types, sup)

    def boxes(self, tr, targs, dt, types, sup):
        bx, sl = self.nm("bx"), self.nm("Slot")
        # Vec<Box<dyn ..>> の push は VM・ネイティブが下ろせない (要素の型が型表に戻せない) ので、
        # 多くは Box<dyn> を欄に持つ構造体の Vec にする
        slot = self.r.random() < 0.8 or bool(targs)  # 効果引数つきだと注釈の行が 100 字を超える
        if slot:
            self.defs.append("type %s\n    h: std.boxed.Box<%s>\n    id: u64\nend %s" % (sl, dt, sl))
            vt = "std.vec.Vec<%s>" % sl
            wrap = lambda b, i: "%s {\n    h: %s.into_dyn()\n    id: %s\n}" % (sl, b, num(i, "u64"))
            acc = lambda e: "%s.h" % e
        else:
            vt = "std.vec.Vec<std.boxed.Box<%s>>" % dt
            wrap = lambda b, i: "%s.into_dyn()" % b
            acc = lambda e: e
        gen_push = self.r.random() < 0.15
        if gen_push:
            self.defs.append("""fn %s[X: %s%s + 'static](v: &mut %s, x: X) -> () uses [alloc] panics may
    match std.boxed.Box.new(x) {
        Ok(b) => {
            match v.push(%s) {
                Ok(_u) => ()
                Err(_e) => core.panic.panic("oom")
            }
        }
        Err(e) => {
            core.mem.drop(e)
            core.panic.panic("oom")
        }
    }
end %s""" % (bx, tr, targs, vt, wrap("b", 0).replace("\n", "\n            "), bx))
        v = self.loc("v")
        self.emit("let mut %s: %s = std.vec.Vec.new()" % (v, vt))
        for j in range(self.r.randint(1, 4)):
            ty, fields = self.r.choice(types)
            lit = "%s {\n%s\n}" % (ty, "\n".join("    %s: %s" % (f, self.lit("u64")) for f in fields))
            if gen_push:
                self.emit("%s(&mut %s, %s)" % (bx, v, lit))
            else:
                b, e = self.loc("b"), self.loc("e")
                self.emit("match std.boxed.Box.new(%s) {" % lit,
                          "    Ok(%s) => core.mem.drop(%s.push(%s))" % (b, v, wrap(b, j + 1)),
                          "    Err(%s) => core.mem.drop(%s)" % (e, e),
                          "}")
        i = self.loc("i")
        k = self.lit("u64")
        el = acc("%s[%s]" % (v, i))
        self.emit("let mut %s = 0usize" % i,
                  "while %s < %s.len() {" % (i, v))
        if self.r.random() < 0.5:
            self.emit("    %s.bump()" % el)
        self.emit("    " + self.show("box", "%s.val(%s)" % (el, k), "u64"))
        if sup:
            self.emit("    " + self.show("tag", "%s.tag()" % el, "u64"))
        if slot:
            self.emit("    " + self.show("id", "%s[%s].id" % (v, i), "u64"))
        self.emit("    %s = %s + 1usize" % (i, i), "}")
        b = self.loc("b")
        m = "tag()" if sup and self.r.random() < 0.5 else "val(%s)" % self.lit("u64")
        self.emit("for %s in %s.iter() {" % (b, v),
                  "    " + self.show("it", "%s.%s" % (acc(b), m), "u64"),
                  "}")

    # ---- 機能: 明示の型引数 (効果引数を含む) と単相化される再帰 ----
    def f_turbo(self):
        spin, run, dep, ping, pong = self.nm("spin"), self.nm("run"), self.nm("dep"), self.nm("ping"), self.nm("pong")
        st = self.r.choice([4096, 8192])
        self.defs.append("""fn %s[P: panics](n: u32, acc: u64) -> u64 uses [] panics P stack %d
    if n == 0u32 {
        return acc
    }
    let m = acc.wrapping_mul(%s)
    %s::<P>(n.wrapping_sub(1u32), m.wrapping_add(u64.from_u32(n)))
end %s""" % (spin, st, self.op("u64"), spin, spin))
        self.defs.append("""fn %s[T, E: uses](x: T) -> T uses [E] panics never
    x
end %s""" % (run, run))
        self.defs.append("""fn %s[T: core.cmp.Ord](a: T, b: T, n: u32) -> u32 uses [] panics never stack %d
    if n == 0u32 {
        return match a.cmp(&b) {
            core.cmp.Ordering.Less => 1u32
            core.cmp.Ordering.Equal => 2u32
            core.cmp.Ordering.Greater => 3u32
        }
    }
    %s(b, a, n.wrapping_sub(1u32)).wrapping_mul(%s)
end %s""" % (dep, st, dep, self.op("u32"), dep))
        self.defs.append("""fn %s[F: core.ops.Fn<(u64,), u64>](f: F, x: u64, n: u32) -> u64 uses [] panics never stack %d
    if n == 0u32 {
        return x
    }
    let y = f(x)
    %s(f, y, n.wrapping_sub(1u32))
end %s""" % (ping, st, pong, ping))
        self.defs.append("""fn %s[F: core.ops.Fn<(u64,), u64>](f: F, x: u64, n: u32) -> u64 uses [] panics never stack %d
    %s(f, x, n)
end %s""" % (pong, st, ping, pong))
        for _ in range(self.r.randint(2, 5)):
            k = self.r.randint(0, 3)
            if k == 0:
                n = self.r.choice([0, 1, self.r.randint(2, 30), self.r.randint(100, 3000)])
                p = self.r.choice(["never", "may"])
                self.emit(self.show("spin", "%s::<%s>(%s, %s)" % (spin, p, num(n, "u32"), self.lit("u64")), "u64"))
            elif k == 1:
                ty = self.ity()
                e = self.r.choice(["[]", "[]", "[alloc]", "[io.console.out]"])
                self.emit(self.show("run", "%s::<%s, %s>(%s)" % (run, ty, e, self.lit(ty)), ty))
            elif k == 2:
                ty = self.ity()
                n = self.r.choice([0, 1, 2, 3, self.r.randint(4, 200)])
                a, b = self.lit(ty), self.lit(ty)
                tf = "::<%s>" % ty if self.r.random() < 0.5 else ""
                self.emit(self.show("dep", "%s%s(%s, %s, %s)" % (dep, tf, a, b, num(n, "u32")), "u32"))
            else:
                n = self.r.choice([0, 1, self.r.randint(2, 50)])
                c = self.loc("k")
                self.emit("let %s = %s" % (c, self.lit("u64")),
                          self.show("ping", "%s(fn(y: u64) -> u64 capture [&%s] {\n    y.wrapping_mul(3u64) ^ *%s\n}, %s, %s)"
                                    % (ping, c, c, self.lit("u64"), num(n, "u32")), "u64"))

    # ---- 機能: 総称の構造体・列挙型とメソッド ----
    def f_gstruct(self):
        pr, ei, st = self.nm("Pair"), self.nm("Ei"), self.nm("St")
        self.defs.append("type %s[A, B]\n    a: A\n    b: B\nend %s" % (pr, pr))
        self.defs.append("enum %s[A, B]\n    L(A)\n    R(B)\nend %s" % (ei, ei))
        self.defs.append("type %s[T]\n    items: std.vec.Vec<T>\n    pushes: u64\nend %s" % (st, st))
        self.defs.append("""fn %s.swap[A, B](self: %s<A, B>) -> %s<B, A> uses [] panics never
    %s {
        a: self.b
        b: self.a
    }
end %s.swap""" % (pr, pr, pr, pr, pr))
        self.defs.append("""fn %s.map_a[A, B, C, F: core.ops.Fn<(A,), C>](self: %s<A, B>, f: F) -> %s<C, B> uses [] panics never
    %s {
        a: f(self.a)
        b: self.b
    }
end %s.map_a""" % (pr, pr, pr, pr, pr))
        self.defs.append("""fn %s.fst[A, B](self: &%s<A, B>) -> &A uses [] panics never
    &self.a
end %s.fst""" % (pr, pr, pr))
        self.defs.append("""fn %s.pick[A, B](c: bool, a: A, b: B) -> %s<A, B> uses [] panics never
    if c {
        core.mem.drop(b)
        return %s.L(a)
    }
    core.mem.drop(a)
    %s.R(b)
end %s.pick""" % (ei, ei, ei, ei, ei))
        self.defs.append("""fn %s.is_l[A, B](self: &%s<A, B>) -> bool uses [] panics never
    match self {
        %s.L(_x) => true
        %s.R(_y) => false
    }
end %s.is_l""" % (ei, ei, ei, ei, ei))
        self.defs.append("""fn %s.new[T]() -> %s<T> uses [] panics never
    %s {
        items: std.vec.Vec.new()
        pushes: 0u64
    }
end %s.new""" % (st, st, st, st))
        self.defs.append("""fn %s.push[T](self: &mut %s<T>, x: T) -> () uses [alloc] panics never
    core.mem.drop(self.items.push(x))
    self.pushes = self.pushes.wrapping_add(1u64)
end %s.push""" % (st, st, st))
        self.defs.append("""fn %s.pop[T](self: &mut %s<T>) -> Option<T> uses [] panics never
    self.items.pop()
end %s.pop""" % (st, st, st))
        for _ in range(self.r.randint(2, 4)):
            k = self.r.randint(0, 2)
            if k == 0:
                ta, tb = self.ity(), self.ity()
                p = self.loc("p")
                self.emit("let %s = %s {\n    a: %s\n    b: %s\n}" % (p, pr, self.lit(ta), self.lit(tb)))
                cur = p
                for _ in range(self.r.randint(0, 3)):
                    q = self.loc("p")
                    if self.r.random() < 0.12:  # VM は総称メソッドへのクロージャ引数を下ろせない (退避が増える)
                        # 型引数 4 つの総称メソッド (クロージャで a の型を変える)
                        z = self.loc("z")
                        if ta in UINTS:
                            conv, nt, m = ("%s" if ta == "u64" else "u64.from_%s(%%s)" % ta), "u64", self.op("u64")
                        else:
                            conv, nt, m = ("%s" if ta == "i64" else "i64.from_%s(%%s)" % ta), "i64", self.op("i64")
                        self.emit("let %s = %s.map_a(fn(%s: %s) -> %s capture [] {\n    %s.wrapping_mul(%s)\n})"
                                  % (q, cur, z, ta, nt, conv % z, m))
                        ta = nt
                    else:
                        self.emit("let %s = %s.swap()" % (q, cur))
                        ta, tb = tb, ta
                    cur = q
                self.emit(self.show("pa", "%s.a" % cur, ta), self.show("pb", "%s.b" % cur, tb),
                          self.show("pf", "*%s.fst()" % cur, ta))
            elif k == 1:
                ta, tb = self.ity(), self.ity()
                e = self.loc("e")
                tf = "::<%s, %s>" % (ta, tb) if self.r.random() < 0.4 else ""
                self.emit("let %s = %s.pick%s(%s, %s, %s)" % (e, ei, tf, self.r.choice(["true", "false"]), self.lit(ta), self.lit(tb)),
                          self.show("isl", "%s.is_l()" % e, "bool"))
                x, y = self.loc("x"), self.loc("y")
                self.emit("match %s {" % e,
                          "    %s.L(%s) => %s" % (ei, x, self.show("L", x, ta)),
                          "    %s.R(%s) => %s" % (ei, y, self.show("R", y, tb)),
                          "}")
            else:
                ty = self.ity()
                s = self.loc("st")
                self.emit("let mut %s: %s<%s> = %s.new()" % (s, st, ty, st))
                for _ in range(self.r.randint(0, 5)):
                    if self.r.random() < 0.7:
                        self.emit("%s.push(%s)" % (s, self.lit(ty)))
                    else:
                        self.pop_show(s, ty)
                for _ in range(self.r.randint(1, 3)):
                    self.pop_show(s, ty)
                self.emit(self.show("pushes", "%s.pushes" % s, "u64"))

    def pop_show(self, s, ty):
        x = self.loc("x")
        self.emit("match %s.pop() {" % s,
                  "    Some(%s) => %s" % (x, self.show("pop", x, ty)),
                  '    None => %s' % self.show("none", "0u64", "u64"),
                  "}")

    # ---- 機能: 総称の型の手書き Drop (破棄の順序) ----
    def f_drop(self):
        # Drop は `uses [] panics never` で固定なので、履歴は値に持たせた生のポインタ (main の局所を指す fuzz3 の
        # drop_lg) に unsafe で書く
        self.droplog = True
        note, rd, d, w, idf, eat = self.nm("note"), self.nm("rdlog"), self.nm("D"), self.nm("W"), self.nm("id"), self.nm("eat")
        log = "%s(drop_lg)" % rd
        self.defs.append("""fn %s(log: *mut u64, id: u64) -> () uses [] panics never
    unsafe "drop" "append to the drop log owned by main" {
        let old = core.ptr.read(core.ptr.as_const(log))
        core.ptr.write(log, old.wrapping_mul(10u64).wrapping_add(id))
    }
end %s""" % (note, note))
        self.defs.append("""fn %s(log: *mut u64) -> u64 uses [] panics never
    unsafe "drop" "read the drop log owned by main" {
        core.ptr.read(core.ptr.as_const(log))
    }
end %s""" % (rd, rd))
        self.defs.append("type %s\n    id: u64\n    log: *mut u64\nend %s" % (d, d))
        self.defs.append("type %s[T]\n    v: T\n    tag: u64\n    log: *mut u64\nend %s" % (w, w))
        rec = "    %s(self.log, self.%%s)" % note
        self.defs.append("""impl core.ops.Drop for %s
fn %s.drop(self: &mut %s) -> () uses [] panics never impls core.ops.Drop
%s
end %s.drop""" % (d, d, d, rec % "id", d))
        self.defs.append("""impl[T] core.ops.Drop for %s<T>
fn %s.drop[T](self: &mut %s<T>) -> () uses [] panics never impls core.ops.Drop
%s
end %s.drop""" % (w, w, w, rec % "tag", w))
        self.defs.append("fn %s[T](x: T) -> T uses [] panics never\n    x\nend %s" % (idf, idf))
        self.defs.append("fn %s[T](x: T) -> () uses [] panics never\n    core.mem.drop(x)\nend %s" % (eat, eat))
        live = []
        ids = list(range(1, 10))
        self.r.shuffle(ids)
        for _ in range(self.r.randint(3, 7)):
            k = self.r.randint(0, 4)
            if (k <= 1 or not live) and ids:
                v = self.loc("d")
                i = ids.pop()
                e = "%s {\n    id: %s\n    log: drop_lg\n}" % (d, num(i, "u64"))
                if k == 1 and ids:
                    j = ids.pop()
                    e = "%s {\n    v: %s\n    tag: %s\n    log: drop_lg\n}" % (w, e.replace("\n", "\n    "), num(j, "u64"))
                if self.r.random() < 0.4:
                    e = "%s(%s)" % (idf, e)
                self.emit("let %s = %s" % (v, e))
                live.append(v)
            elif k == 2 and live:
                v = live.pop(self.r.randrange(len(live)))
                self.emit("%s(%s)" % (eat, v) if self.r.random() < 0.5 else "core.mem.drop(%s)" % v)
            elif k == 3 and live and ids:
                v = live.pop(self.r.randrange(len(live)))
                q = self.loc("d")
                self.emit("let %s = %s {\n    v: %s\n    tag: %s\n    log: drop_lg\n}" % (q, w, v, num(ids.pop(), "u64")))
                live.append(q)
            else:
                self.emit(self.show("log", log, "u64"))
        self.r.shuffle(live)
        for v in live[: self.r.randint(0, len(live))]:
            self.emit("core.mem.drop(%s)" % v)
        self.emit(self.show("log", log, "u64"))

    def helpers(self):
        out = []
        for name, ty, push in [("pu", "u64", "push_u64")] + ([("pi", "i64", "push_i64")] if self.need_pi else []):
            f = self.nm(name)
            out.append("""fn %s(tag: &str, v: %s) -> () uses [alloc, io.console.out] panics never
    let mut s = alloc.string.String.new(std.alloc.SYSTEM)
    core.mem.drop(s.push_str(tag))
    core.mem.drop(s.%s(v))
    core.mem.drop(std.io.print_line(s.as_str()))
end %s""" % (f, ty, push, f))
        return out


FEATURES = ["f_ord", "f_fn", "f_pvar", "f_trait", "f_turbo", "f_gstruct", "f_drop"]


def gen(rng, uid):
    g = G(rng, uid)
    for f in rng.sample(FEATURES, rng.choice([1, 1, 2, 2, 3])):
        getattr(g, f)()
    dl = getattr(g, "droplog", False)
    return {"defs": "\n\n".join(g.defs + g.helpers()), "body": g.body, "unsafe": dl, "droplog": dl}


if __name__ == "__main__":
    # 自己検査: 断片の形と、検査器に通らないと分かっている形 (長い行・`x ^ 0`) が出ないこと
    import random
    import re
    for i in range(300):
        s = gen(random.Random(i), "a%d" % i)
        assert set(s) == {"defs", "body", "unsafe", "droplog"} and isinstance(s["body"], list), s
        for name in re.findall(r"^(?:fn|type|enum|trait|static) (t\.[\w.]+)", s["defs"], re.M):
            assert name.startswith("t.a%d_" % i), name
        for l in s["defs"].split("\n") + s["body"]:
            assert not re.search(r"\^ [01]u64\b", l), l
    print("ok")
