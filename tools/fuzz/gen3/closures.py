"""差分ファジング (第 3 版) の生成器: クロージャ。

取り込み (`[&x]` / `[move x]` / `[&mut x]` / `move` した `&mut`)、Fn を何度も呼ぶ・FnOnce を一度だけ呼ぶ、
`core.ops.Fn` / `FnOnce` 境界の総称関数に渡す、`let d = c` の別名、ブロック・if・match の値になるクロージャ、
関数から返すクロージャ、クロージャを取り込むクロージャ、String / Vec / 構造体 / 手書き Drop の値の取り込みを、
乱数で組み合わせる。値と副作用の順 (クロージャ内での表示、Drop の履歴) をすべて表示する。

注意 (検査器・実装の制約):
- 命名規約があるので、関数は t.<uid>_x、型は t.<Uid>X (UpperCamelCase)、static は t.<UID>_X とする。
- 手書きの Drop があるパッケージは KIR でしか走らない (木走査の参照も KIR になる) ので、
  ブロック・if・match の値になるクロージャ (VM に下ろせない) とは同じ断片に入れない。
- Drop は `uses [] panics never` で固定 (static の Atomic の state も使えない) なので、値に持たせた生のポインタ
  (main の局所を指す fuzz3 の drop_lg) に履歴 (log * 10 + id) を unsafe で書き、main で表示する。
"""

OPS = ["wrapping_add", "wrapping_mul", "wrapping_sub", "rotate_left_n", "xor", "max", "min"]


def _op(r, a, b):
    if a == b:  # `x.min(x)` などは lint (E2062) で落ちる
        b = "%du64" % r.randint(1, 9)
    k = r.choice(OPS)
    if k == "xor":
        return "(%s ^ %s)" % (a, b)
    if k == "rotate_left_n":
        return "%s.wrapping_shl(%s.count_ones())" % (a, b)
    return "%s.%s(%s)" % (a, k, b)


class G:
    def __init__(self, r, uid):
        self.r = r
        self.u = uid
        self.T = uid[0].upper() + uid[1:]
        self.S = uid.upper()
        self.n = 0
        self.defs = {}  # 名前 → 定義 (重複を避ける)
        self.body = []
        self.drop = False
        self.nokir = False  # KIR (VM・Drop) に下ろせない形を使ってよいか

    def fresh(self, p):
        self.n += 1
        return "%s_%s%d" % (self.u, p, self.n)

    def lit(self):
        r = self.r.random()
        if r < 0.5:
            return "%du64" % self.r.randint(1, 9)  # 0 は fix が `x * 0` を畳んで引数を消すことがある
        if r < 0.9:
            return "%du64" % self.r.randint(10, 100000)
        return "%du64" % self.r.choice([2**32 - 1, 2**63, 2**64 - 1])

    def expr(self, leaves, d=2, need=None):
        """leaves から作る u64 の式。need は必ず使う葉 (未使用の引数を避ける)。長すぎる式は作り直す。"""
        for _ in range(20):
            e = self._expr(leaves, d)
            if need is not None and need not in e:
                e = _op(self.r, need, e)
            if len(e) <= 56:
                return e
        return need if need is not None else self.lit()

    def _expr(self, leaves, d):
        if d == 0 or self.r.random() < 0.3:
            return self.r.choice(leaves) if leaves and self.r.random() < 0.8 else self.lit()
        return _op(self.r, self._expr(leaves, d - 1), self._expr(leaves, d - 1))

    def show(self, tag, v, q=True):
        tag = tag.replace("%s_" % self.u, "")
        s = 't.%s_show("%s.%s", %s)' % (self.u, self.u, tag, v)
        return s + "?" if q else "core.mem.drop(%s)" % s

    def emit(self, *lines):
        self.body.extend(lines)

    # ---- 定義 ----
    def d_show(self):
        self.defs["show"] = (
            "fn t.%s_show(tag: &str, v: u64) -> Result<(), std.io.Error> uses [alloc, io.console.out] panics never\n"
            "    let mut s = alloc.string.String.new(std.alloc.SYSTEM)\n"
            "    core.mem.drop(s.push_str(tag))\n"
            '    core.mem.drop(s.push_str("="))\n'
            "    core.mem.drop(s.push_u64(v))\n"
            "    std.io.print_line(s.as_str())\n"
            "end t.%s_show" % (self.u, self.u))

    def d_drop(self):
        if "drop" in self.defs:
            return
        u, T, S = self.u, self.T, self.S
        self.defs["drop"] = (
            "type t.{T}Dr\n    id: u64\n    log: *mut u64\nend t.{T}Dr\n\n"
            "fn t.{u}_note(log: *mut u64, id: u64) -> () uses [] panics never\n"
            "    unsafe \"drop\" \"append to the drop log owned by main\" {{\n"
            "        let old = core.ptr.read(core.ptr.as_const(log))\n"
            "        core.ptr.write(log, old.wrapping_mul(10u64).wrapping_add(id))\n"
            "    }}\nend t.{u}_note\n\n"
            "fn t.{u}_read(log: *mut u64, reset: bool) -> u64 uses [] panics never\n"
            "    unsafe \"drop\" \"read the drop log owned by main\" {{\n"
            "        let v = core.ptr.read(core.ptr.as_const(log))\n"
            "        if reset {{\n            core.ptr.write(log, 0u64)\n        }}\n        v\n"
            "    }}\nend t.{u}_read\n\n"
            "impl core.ops.Drop for t.{T}Dr\n"
            "fn t.{T}Dr.drop(self: &mut t.{T}Dr) -> () uses [] panics never impls core.ops.Drop\n"
            "    t.{u}_note(self.log, self.id)\n"
            "end t.{T}Dr.drop".format(T=T, u=u))
        self.drop = True

    def log(self, tag):
        # 履歴を表示して空にする (どの区間で落ちたかが分かる)
        self.emit(self.show(tag, "t.%s_read(drop_lg, true)" % self.u))

    def d_pt(self):
        self.defs.setdefault("pt", "type t.%sPt derive [Clone, Copy]\n    a: u64\n    b: u64\nend t.%sPt" % (self.T, self.T))

    def d_ap(self):
        # Fn 境界の総称関数: f を 1〜4 回、前の結果をつないで呼ぶ
        if "ap" in self.defs:
            return
        k = self.r.randint(1, 4)
        lines = ["fn t.%s_ap[F: core.ops.Fn<(u64,), u64>](f: F, x: u64) -> u64 uses [] panics never" % self.u,
                 "    let mut acc = x"]
        for _ in range(k):
            lines.append("    acc = %s" % _op(self.r, "f(acc)", self.lit()))
        lines += ["    acc", "end t.%s_ap" % self.u]
        self.defs["ap"] = "\n".join(lines)

    def d_ap2(self):
        # 2 引数の Fn を Vec の要素で畳み込む
        self.defs.setdefault("ap2", (
            "fn t.%s_fold[F: core.ops.Fn<(u64, u64), u64>](v: &std.vec.Vec<u64>, f: F) -> u64 uses [] panics never\n"
            "    let mut acc = 0u64\n"
            "    for x in v.iter() {\n"
            "        acc = f(acc, *x)\n"
            "    }\n"
            "    acc\n"
            "end t.%s_fold" % (self.u, self.u)))

    def d_once(self):
        self.defs.setdefault("once", (
            "fn t.%s_once[F: core.ops.FnOnce<(), u64>](f: F) -> u64 uses [] panics never\n"
            "    f()\n"
            "end t.%s_once" % (self.u, self.u)))

    def d_mk(self):
        if "mk" in self.defs:
            return
        e = _op(self.r, "y", "k")
        self.defs["mk"] = (
            "fn t.%s_mk(k: u64) -> fn(u64) -> u64 uses [] panics never uses [] panics never\n"
            "    fn(y: u64) -> u64 capture [move k] {\n"
            "        %s\n"
            "    }\n"
            "end t.%s_mk" % (self.u, e, self.u))

    def d_named(self):
        if "named" in self.defs:
            return
        self.defs["named"] = (
            "fn t.%s_named(y: u64) -> u64 uses [] panics never\n"
            "    %s\n"
            "end t.%s_named" % (self.u, _op(self.r, "y", self.lit()), self.u))

    # ---- 部品 (main の本体に文を足す) ----
    def p_ref(self):
        """[&x] / [move k] の Fn を何度も呼ぶ。別名 (let d = c) と元の両方を呼ぶ。"""
        xs = []
        for _ in range(self.r.randint(1, 3)):
            x = self.fresh("x")
            self.emit("let %s = %s" % (x, self.lit()))
            xs.append(x)
        caps = []
        leaves = ["y"]
        for x in xs:
            if self.r.random() < 0.6:
                caps.append("&" + x)
                leaves.append("(*%s)" % x)
            else:
                caps.append("move " + x)
                leaves.append(x)
        c = self.fresh("c")
        inner = self.r.random() < 0.3
        self.emit("let %s = fn(y: u64) -> u64 capture [%s] {" % (c, ", ".join(caps)))
        if inner:
            self.emit("    " + self.show(c + "in", "y", q=False))
        self.emit("    " + self.expr(leaves, 3, "y"), "}")
        names = [c]
        if self.r.random() < 0.5:
            d = self.fresh("d")
            self.emit("let %s = %s" % (d, c))
            names.append(d)
        for _ in range(self.r.randint(1, 4)):
            f = self.r.choice(names)
            self.emit(self.show(f, "%s(%s)" % (f, self.lit())))
        if self.r.random() < 0.5:
            self.d_ap()
            self.emit(self.show("ap", "t.%s_ap(%s, %s)" % (self.u, self.r.choice(names), self.lit())))
        if self.r.random() < 0.3:
            # クロージャを取り込むクロージャ
            g = self.fresh("g")
            self.emit("let %s = fn() -> u64 capture [&%s] {" % (g, names[-1]),
                      "    %s" % _op(self.r, "%s(%s)" % (names[-1], self.lit()), "%s(%s)" % (names[-1], self.lit())),
                      "}")
            for _ in range(self.r.randint(1, 2)):
                self.emit(self.show(g, "%s()" % g))

    def p_mut(self):
        """[&mut n] の状態を持つクロージャを何度も呼び、呼び出しの順が結果に出る。"""
        n = self.fresh("n")
        self.emit("let mut %s = %s" % (n, self.lit()))
        g = self.fresh("g")
        k = self.r.random()
        if k >= 0.8 and not self.nokir:
            k = 0.0
        if k < 0.6:
            self.emit("let %s = fn(k: u64) -> () capture [&mut %s] {" % (g, n),
                      "    *%s = %s" % (n, _op(self.r, _op(self.r, n, self.lit()), "k")), "}")
        elif k < 0.8:
            self.emit("let %s = fn(k: u64) -> u64 capture [&mut %s] {" % (g, n),
                      "    let old = *%s" % n,
                      "    *%s = %s" % (n, _op(self.r, "old", "k")),
                      "    old", "}")
        else:  # 参照の変数の move 取り込みは KIR に下ろせない (nokir の断片だけ)
            r = self.fresh("r")
            self.emit("let mut %s = &mut %s" % (r, n),
                      "let %s = fn(k: u64) -> () capture [move %s] {" % (g, r),
                      "    *%s = %s" % (r, _op(self.r, "k", "(*%s)" % r)), "}")
            k = 0
        for _ in range(self.r.randint(1, 5)):
            call = "%s(%s)" % (g, self.lit())
            if 0.6 <= k < 0.8:
                self.emit(self.show(g, call))
            else:
                self.emit(call)
        self.emit(self.show(n, n))

    def p_vec_mut(self):
        """[&mut v] で Vec に push し、2 引数の Fn で畳み込む。"""
        v = self.fresh("v")
        self.emit("let mut %s: std.vec.Vec<u64> = std.vec.Vec.new()" % v)
        p = self.fresh("p")
        self.emit("let %s = fn(k: u64) -> () capture [&mut %s] {" % (p, v),
                  "    core.mem.drop(%s.push(%s))" % (v, _op(self.r, "k", self.lit())), "}")
        for _ in range(self.r.randint(0, 5)):
            self.emit("%s(%s)" % (p, self.lit()))
        self.emit(self.show(v + "len", "u64.from_usize(%s.len())" % v))
        self.d_ap2()
        cap = ""
        leaves = ["a", "b"]
        if self.r.random() < 0.5:
            w = self.fresh("w")
            self.emit("let %s = %s" % (w, self.lit()))
            cap = "&" + w
            leaves.append("(*%s)" % w)
        self.emit('t.%s_show("%s.fold", t.%s_fold(&%s, fn(a: u64, b: u64) -> u64 capture [%s] {'
                  % (self.u, self.u, self.u, v, cap),
                  "    %s" % _op(self.r, "a", self.expr(leaves, 2, "b")), "}))?")

    def p_string(self):
        """String を [&s] / [move s] で取り込む。move の FnOnce は s を返す。"""
        s = self.fresh("s")
        self.emit("let mut %s = alloc.string.String.new(std.alloc.SYSTEM)" % s)
        for _ in range(self.r.randint(0, 3)):
            self.emit('core.mem.drop(%s.push_str("%s"))' % (s, "".join(self.r.choice("abxyz") for _ in range(self.r.randint(1, 5)))))
        c = self.fresh("c")
        k = self.r.random()
        if k < 0.4:
            self.emit("let %s = fn(y: u64) -> u64 capture [&%s] {" % (c, s),
                      "    %s" % _op(self.r, "u64.from_usize(%s.len())" % s, "y"), "}")
            for _ in range(self.r.randint(1, 3)):
                self.emit(self.show(c, "%s(%s)" % (c, self.lit())))
            self.emit(self.show(s + "len", "u64.from_usize(%s.len())" % s))
        elif k < 0.7:
            self.emit("let %s = fn() -> alloc.string.String capture [move %s] {" % (c, s),
                      "    %s" % s, "}")
            if self.r.random() < 0.5:
                d = self.fresh("d")
                self.emit("let %s = %s" % (d, c))
                c = d
            o = self.fresh("o")
            self.emit("let %s = %s()" % (o, c))
            self.emit(self.show(o, "u64.from_usize(%s.len())" % o))
            self.emit("std.io.print_line(%s.as_str())?" % o)
        else:
            self.d_once()
            self.emit("let %s = fn() -> u64 capture [move %s] {" % (c, s),
                      "    let n = u64.from_usize(%s.len())" % s,
                      "    core.mem.drop(%s)" % s, "    n", "}")
            self.emit(self.show("once", "t.%s_once(%s)" % (self.u, c)))

    def p_vec(self):
        """Vec を取り込み、添字で読む Fn を何度も呼ぶ。"""
        v = self.fresh("v")
        self.emit("let mut %s: std.vec.Vec<u64> = std.vec.Vec.new()" % v)
        for _ in range(self.r.randint(0, 4)):
            self.emit("core.mem.drop(%s.push(%s))" % (v, self.lit()))
        c = self.fresh("c")
        mv = self.r.random() < 0.5
        self.emit("let %s = fn(i: usize) -> u64 capture [%s%s] {" % (c, "move " if mv else "&", v),
                  "    match %s.get(i) {" % v,
                  "        Some(e) => %s" % _op(self.r, "(*e)", self.lit()),
                  "        None => %s" % self.lit(),
                  "    }", "}")
        for _ in range(self.r.randint(1, 4)):
            self.emit(self.show(c, "%s(%dusize)" % (c, self.r.randint(0, 5))))
        if not mv:
            self.emit(self.show(v + "len", "u64.from_usize(%s.len())" % v))

    def p_struct(self):
        """Copy な構造体を & / move で取り込む。"""
        self.d_pt()
        p = self.fresh("p")
        self.emit("let %s = t.%sPt {" % (p, self.T), "    a: %s" % self.lit(), "    b: %s" % self.lit(), "}")
        c = self.fresh("c")
        if self.r.random() < 0.5:
            self.emit("let %s = fn(y: u64) -> u64 capture [&%s] {" % (c, p),
                      "    %s" % self.expr(["y", "%s.a" % p, "%s.b" % p], 2, "y"), "}")
        else:
            self.emit("let %s = fn(y: u64) -> u64 capture [move %s] {" % (c, p),
                      "    %s" % self.expr(["y", "%s.a" % p, "%s.b" % p], 2, "y"), "}")
        for _ in range(self.r.randint(1, 3)):
            self.emit(self.show(c, "%s(%s)" % (c, self.lit())))
        self.emit(self.show(p + "a", "%s.a" % p))

    def p_ret(self):
        """関数から返したクロージャ (move k) と、関数名を値として Fn 境界へ渡す。"""
        self.d_mk()
        f = self.fresh("f")
        self.emit("let %s = t.%s_mk(%s)" % (f, self.u, self.lit()))
        for _ in range(self.r.randint(1, 3)):
            self.emit(self.show(f, "%s(%s)" % (f, self.lit())))
        if self.r.random() < 0.5:
            self.d_ap()
            self.emit(self.show("apf", "t.%s_ap(%s, %s)" % (self.u, f, self.lit())))
        if self.r.random() < 0.4:
            self.d_ap()
            self.d_named()
            self.emit(self.show("apn", "t.%s_ap(t.%s_named, %s)" % (self.u, self.u, self.lit())))

    def p_value(self):
        """ブロック・if・match の値になるクロージャ (VM には下ろせない形)。"""
        x = self.fresh("x")
        self.emit("let %s = %s" % (x, self.lit()))
        c = self.fresh("c")
        k = self.r.randint(0, 2)

        def clo(ind):
            return [ind + "fn(y: u64) -> u64 capture [&%s] {" % x,
                    ind + "    %s" % self.expr(["y", "(*%s)" % x], 2, "y"), ind + "}"]
        if k == 0:
            self.emit("let %s = if %s %s %s {" % (c, x, self.r.choice(["<", ">", "==", "!="]), self.lit()))
            self.emit(*clo("    "))
            self.emit("} else {")
            self.emit(*clo("    "))
            self.emit("}")
        elif k == 1:
            self.emit("let %s = match %s %% 3u64 {" % (c, x))
            self.emit("    0u64 => %s" % clo("")[0])
            self.emit(*clo("    ")[1:])
            self.emit("    1u64 => %s" % clo("")[0])
            self.emit(*clo("    ")[1:])
            self.emit("    _ => %s" % clo("")[0])
            self.emit(*clo("    ")[1:])
            self.emit("}")
        else:
            w = self.fresh("w")
            self.emit("let %s = {" % c, "    let %s = %s" % (w, self.lit()))
            self.emit("    fn(y: u64) -> u64 capture [move %s, &%s] {" % (w, x),
                      "        %s" % self.expr(["y", w, "(*%s)" % x], 2, "y"), "    }", "}")
        for _ in range(self.r.randint(1, 3)):
            self.emit(self.show(c, "%s(%s)" % (c, self.lit())))

    def p_drop(self):
        """手書き Drop の値を move で取り込み、クロージャの破棄の時点を履歴で見る。"""
        self.d_drop()
        ids = list(range(1, 10))
        self.r.shuffle(ids)
        k = self.r.randint(0, 3)
        mk = lambda d, i: ["let %s = t.%sDr {" % (d, self.T), "    id: %du64" % i, "    log: drop_lg", "}"]
        d1, c1 = self.fresh("d"), self.fresh("c")
        if k == 0:
            # ブロックの終わりで落ちる (宣言の逆順)。片方は呼んで消費する
            d2, c2 = self.fresh("d"), self.fresh("c")
            self.emit("{")
            for l in mk(d1, ids[0]) + mk(d2, ids[1]):
                self.emit("    " + l)
            self.emit("    let %s = fn() -> u64 capture [move %s] {" % (c1, d1), "        %s.id" % d1, "    }")
            self.emit("    let %s = fn() -> () capture [move %s] {" % (c2, d2), "        core.mem.drop(%s)" % d2, "    }")
            calls = ["    " + self.show(c1, "%s()" % c1)] * self.r.randint(1, 2)
            if self.r.random() < 0.5:
                calls.append("    %s()" % c2)
            self.r.shuffle(calls)
            self.emit(*calls)
            self.emit("    " + self.show("in", "t.%s_read(drop_lg, false)" % self.u))
            self.emit("}")
            self.log("blk")
        elif k == 1:
            # core.mem.drop でクロージャを明示的に捨てる
            self.emit(*mk(d1, ids[0]))
            self.emit("let %s = fn(y: u64) -> u64 capture [move %s] {" % (c1, d1),
                      "    %s" % _op(self.r, "%s.id" % d1, "y"), "}")
            if self.r.random() < 0.5:
                d = self.fresh("a")
                self.emit("let %s = %s" % (d, c1))
                c1 = d
            for _ in range(self.r.randint(0, 2)):
                self.emit(self.show(c1, "%s(%s)" % (c1, self.lit())))
            self.log("pre")
            self.emit("core.mem.drop(%s)" % c1)
            self.log("post")
        elif k == 2:
            # FnOnce で消費する (直接、または総称関数経由)
            self.emit(*mk(d1, ids[0]))
            self.emit("let %s = fn() -> u64 capture [move %s] {" % (c1, d1),
                      "    let i = %s.id" % d1, "    core.mem.drop(%s)" % d1, "    i", "}")
            if self.r.random() < 0.5:
                self.emit(self.show(c1, "%s()" % c1))
            else:
                self.d_once()
                self.emit(self.show("once", "t.%s_once(%s)" % (self.u, c1)))
            self.log("once")
        else:
            # Vec<Dr> を取り込み、要素を読み、ブロックの終わりで要素の順に落ちる
            v = self.fresh("v")
            self.emit("{", "    let mut %s = std.vec.Vec.new()" % v)
            for i in ids[:self.r.randint(1, 3)]:
                self.emit("    core.mem.drop(%s.push(t.%sDr {" % (v, self.T), "        id: %du64" % i, "        log: drop_lg", "    }))")
            self.emit("    let %s = fn() -> u64 capture [move %s] {" % (c1, v),
                      "        u64.from_usize(%s.len())" % v, "    }")
            self.emit("    " + self.show(c1, "%s()" % c1))
            self.emit("}")
            self.log("vec")

    def run(self):
        self.d_show()
        parts = [self.p_ref, self.p_mut, self.p_vec_mut, self.p_string, self.p_vec,
                 self.p_struct, self.p_ret, self.p_value, self.p_drop]
        # KIR に下ろせない形 (値になる・関数が返すクロージャ、参照の変数の move) は 1/4 の断片だけにし、
        # その断片には Drop を入れない (Drop は KIR だけで走り、木走査も退く)。他の断片は VM で比べられる。
        self.nokir = self.r.random() < 0.25
        if self.nokir:
            pool = [p for p in parts if p != self.p_drop]
            self.r.choice([self.p_value, self.p_ret])()
        else:
            pool = [p for p in parts if p not in (self.p_value, self.p_ret)]
        for _ in range(self.r.randint(1 if self.nokir else 2, 4)):
            self.r.choice(pool)()
        defs = sorted(self.defs.items(), key=lambda kv: (kv[0] != "drop", kv[0] != "pt", kv[0]))
        return {"defs": "\n\n".join(d for _, d in defs), "body": self.body, "unsafe": self.drop, "droplog": self.drop}


def gen(rng, uid):
    return G(rng, uid).run()
