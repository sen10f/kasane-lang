"""差分ファジング第 3 版の生成器: 配列とスライス。

固定長配列 (整数・構造体・String・配列の配列)、get / get_mut / sub / sub_mut、for での走査、
core.mem.swap / replace、Vec の as_slice / as_mut_slice、sort / reverse / binary_search、
&str の配列、長さ、範囲外の Option、手書き Drop の破棄順を組み合わせる。
値と副作用の順はすべて印字する。`gen(rng, uid)` は fuzz3.py の部品の形を返す。
"""

# 整数の型: (名前, 符号つきか, 値の範囲)
INTS = [
    ("u8", False, 0, 255),
    ("u16", False, 0, 65535),
    ("u32", False, 0, 2**32 - 1),
    ("u64", False, 0, 2**64 - 1),
    ("i32", True, -2**31, 2**31 - 1),
    ("i64", True, -2**63, 2**63 - 1),
]
BIG = [2**64 - 1, 2**63]  # usize の端 (64 ビットの対象を仮定)
WORDS = ["fig", "pear", "kiwi", "apple", "plum", "date", "lime", "yuzu", "nashi", "a", "zz", ""]


class G:
    def __init__(self, rng, uid):
        self.r = rng
        self.u = uid
        self.cap = uid[:1].upper() + uid[1:]
        self.n = 0
        self.defs = []
        self.body = []
        self.has = set()

    def fresh(self, p):
        self.n += 1
        return "%s_%s%d" % (self.u, p, self.n)

    def emit(self, *lines):
        self.body.extend(lines)

    # ---- 印字の補助 ----
    def helpers(self):
        u = self.u
        self.defs.append(
            "fn t.%s_pu(tag: &str, x: u64) -> () uses [alloc, io.console.out] panics never\n"
            "    let mut s = std.string.String.new()\n"
            "    core.mem.drop(s.push_str(tag))\n"
            "    core.mem.drop(s.push_str(\"=\"))\n"
            "    core.mem.drop(s.push_u64(x))\n"
            "    core.mem.drop(std.io.print_line(s.as_str()))\n"
            "end t.%s_pu" % (u, u))
        self.defs.append(
            "fn t.%s_pi(tag: &str, x: i64) -> () uses [alloc, io.console.out] panics never\n"
            "    let mut s = std.string.String.new()\n"
            "    core.mem.drop(s.push_str(tag))\n"
            "    core.mem.drop(s.push_str(\"=\"))\n"
            "    core.mem.drop(s.push_i64(x))\n"
            "    core.mem.drop(std.io.print_line(s.as_str()))\n"
            "end t.%s_pi" % (u, u))
        self.defs.append(
            "fn t.%s_s(x: &str) -> std.string.String uses [alloc] panics never\n"
            "    let mut s = std.string.String.new()\n"
            "    core.mem.drop(s.push_str(x))\n"
            "    s\n"
            "end t.%s_s" % (u, u))

    def tag(self):
        return "%s.%d" % (self.u, len(self.body))

    def pr(self, ty, e, tag=None):
        """整数の式 e (型 ty) を印字する文。"""
        tag = tag or self.tag()
        if ty == "usize":
            return 't.%s_pu("%s", u64.from_usize(%s))' % (self.u, tag, e)
        if ty == "u64":
            return 't.%s_pu("%s", %s)' % (self.u, tag, e)
        if ty in ("u8", "u16", "u32"):
            return 't.%s_pu("%s", u64.from_%s(%s))' % (self.u, tag, ty, e)
        if ty == "i64":
            return 't.%s_pi("%s", %s)' % (self.u, tag, e)
        return 't.%s_pi("%s", i64.from_%s(%s))' % (self.u, tag, ty, e)

    def say(self, text):
        return 't.%s_pu("%s", 0u64)' % (self.u, text)

    def ity(self):
        return self.r.choice(INTS)

    def lit(self, t):
        name, _s, lo, hi = t
        r = self.r.random()
        if r < 0.5:
            v = self.r.randint(max(lo, -20), min(hi, 50))
        elif r < 0.8:
            v = self.r.randint(lo, hi)
        else:
            v = self.r.choice([lo, hi, 0, 1])
        return "%d%s" % (v, name)

    def lits(self, t, n, distinct=False):
        out = []
        while len(out) < n:
            x = self.lit(t)
            if distinct and x in out:
                continue
            out.append(x)
        return out

    def idx(self, n):
        """範囲内が多めの添字 (範囲外も出る)。"""
        return self.r.choice(list(range(n)) * 3 + [n, n + 1, 1000, BIG[0], BIG[1]])

    def arr(self, head, items):
        """配列リテラルの let。長ければ 1 行 1 要素に割る (E0055 を避ける)。"""
        one = "%s = [%s]" % (head, ", ".join(items))
        if len(one) <= 80:
            self.emit(one)
        else:
            self.emit(head + " = [", *["    %s," % x for x in items], "]")

    def dump(self, a, ty, what="x"):
        x = self.fresh(what)
        self.emit("for %s in %s.iter() {" % (x, a), "    " + self.pr(ty, "*" + x), "}")

    # ---- 機能 ----
    def f_get(self):
        t = self.ity()
        n = self.r.randint(1, 6)
        a = self.fresh("a")
        if self.r.random() < 0.2:
            self.emit("let %s = [%s; %d]" % (a, self.lit(t), n))
        else:
            self.arr("let " + a, self.lits(t, n))
        self.emit(self.pr("usize", "%s.len()" % a))
        for _ in range(self.r.randint(1, 4)):
            i = self.idx(n)
            x = self.fresh("g")
            self.emit("match %s.get(%dusize) {" % (a, i),
                      "    Some(%s) => %s" % (x, self.pr(t[0], "*" + x)),
                      "    None => %s" % self.say("none"),
                      "}")
        if self.r.random() < 0.5:
            for fn in self.r.sample(["first", "last"], self.r.randint(1, 2)):
                x = self.fresh("f")
                self.emit("if let Some(%s) = %s.%s() {" % (x, a, fn), "    " + self.pr(t[0], "*" + x), "}")
        if self.r.random() < 0.4:
            v = self.lit(t)
            self.emit("if %s.contains(&%s) {" % (a, v))
            self.emit("    " + self.say("has"), "} else {", "    " + self.say("hasnt"), "}")
        self.fold(a, t)

    def fold(self, a, t):
        s = self.fresh("h")
        x = self.fresh("x")
        conv = self.to_u64(t, "*" + x)
        self.emit("let mut %s = 7u64" % s,
                  "for %s in %s.iter() {" % (x, a),
                  "    %s = %s.wrapping_mul(31u64).wrapping_add(%s)" % (s, s, conv),
                  "}",
                  self.pr("u64", s))

    def to_u64(self, t, e):
        name = t[0]
        if name == "u64":
            return e
        if name in ("u8", "u16", "u32"):
            return "u64.from_%s(%s)" % (name, e)
        # shortcut: 符号つきは count_ones だけで畳む (値そのものは別に印字している)
        return "u64.from_u32((%s).count_ones())" % e

    def f_mut(self):
        t = self.ity()
        n = self.r.randint(2, 6)
        a = self.fresh("m")
        self.arr("let mut " + a, self.lits(t, n))
        for _ in range(self.r.randint(1, 4)):
            k = self.r.randint(0, 3)
            if k == 0:
                self.emit("%s[%dusize] = %s" % (a, self.r.randrange(n), self.lit(t)))
            elif k == 1:
                r = self.fresh("r")
                self.emit("match %s.get_mut(%dusize) {" % (a, self.idx(n)),
                          "    Some(%s) => {" % r,
                          "        *%s = %s" % (r, self.lit(t)),
                          "    }",
                          "    None => %s" % self.say("nomut"),
                          "}")
            elif k == 2:
                self.emit("match %s.swap(%dusize, %dusize) {" % (a, self.idx(n), self.idx(n)),
                          "    Ok(()) => %s" % self.say("swapped"),
                          "    Err(_) => %s" % self.say("swaperr"),
                          "}")
            else:
                o = self.fresh("o")
                self.emit("let %s = core.mem.replace(&mut %s[%dusize], %s)" % (o, a, self.r.randrange(n), self.lit(t)),
                          self.pr(t[0], o))
        self.dump(a, t[0])

    def f_sub(self):
        t = self.ity()
        n = self.r.randint(1, 7)
        a = self.fresh("b")
        mut = self.r.random() < 0.6
        self.arr("let %s%s" % ("mut " if mut else "", a), self.lits(t, n))
        i = self.r.randint(0, n + 1)
        j = self.r.choice([self.r.randint(min(i, n), n), self.r.randint(0, n + 1)])
        if self.r.random() < 0.1:  # 端の値 (from + len の溢れを突く)
            i, j = self.r.choice([(1, BIG[0]), (BIG[0], BIG[0]), (BIG[1], 1), (BIG[0], 0)])
        s = self.fresh("s")
        if mut:
            op = self.r.choice(["sort", "reverse", "sort_unstable", "fill"])
            self.emit("match %s.sub_mut(%dusize, %dusize) {" % (a, i, j), "    Some(%s) => {" % s)
            if op == "fill":
                k = self.fresh("k")
                r = self.fresh("r")
                self.emit("        let mut %s = 0usize" % k,
                          "        while %s < %s.len() {" % (k, s),
                          "            if let Some(%s) = %s.get_mut(%s) {" % (r, s, k),
                          "                *%s = %s" % (r, self.lit(t)),
                          "            }",
                          "            %s = %s + 1usize" % (k, k),
                          "        }")
            else:
                self.emit("        %s.%s()" % (s, op))
            self.emit("        " + self.pr("usize", "%s.len()" % s), "    }", "    None => %s" % self.say("subnone"), "}")
            self.dump(a, t[0])
        else:
            x = self.fresh("x")
            self.emit("match %s.sub(%dusize, %dusize) {" % (a, i, j),
                      "    Some(%s) => {" % s,
                      "        " + self.pr("usize", "%s.len()" % s),
                      "        for %s in %s.iter() {" % (x, s),
                      "            " + self.pr(t[0], "*" + x),
                      "        }",
                      "    }",
                      "    None => %s" % self.say("subnone"),
                      "}")
        if self.r.random() < 0.4:
            m = self.r.randint(0, n + 1)
            l, rr = self.fresh("l"), self.fresh("q")
            self.emit("match %s.split_at(%dusize) {" % (a, m),
                      "    Some((%s, %s)) => {" % (l, rr),
                      "        " + self.pr("usize", "%s.len()" % l),
                      "        " + self.pr("usize", "%s.len()" % rr),
                      "    }",
                      "    None => %s" % self.say("splitnone"),
                      "}")

    def f_sort(self):
        t = self.ity()
        n = self.r.randint(1, 8)
        a = self.fresh("o")
        vals = self.lits(t, n, distinct=True)
        self.arr("let mut " + a, vals)
        k = self.r.randint(0, 3)
        if k == 0:
            self.emit("%s.sort()" % a)
        elif k == 1:
            self.emit("%s.as_mut_slice().sort_unstable()" % a)
        elif k == 2:
            self.emit("%s.sort_by(fn(p: &%s, q: &%s) -> core.cmp.Ordering capture [] {" % (a, t[0], t[0]),
                      "    q.cmp(p)", "})")
        else:
            self.emit("%s.sort()" % a, "%s.reverse()" % a)
        self.dump(a, t[0])
        if k in (0, 1):
            for _ in range(self.r.randint(1, 3)):
                v = self.r.choice(vals + self.lits(t, 1))
                p = self.fresh("p")
                self.emit("match %s.binary_search(&%s) {" % (a, v),
                          "    Ok(%s) => %s" % (p, self.pr("usize", p, "found")),
                          "    Err(%s) => %s" % (p, self.pr("usize", p, "ins")),
                          "}")

    def f_struct_type(self):
        ty = "t.%sPt" % self.cap
        if "P" not in self.has:
            self.has.add("P")
            self.defs.append("type %s derive [Clone, Copy]\n    a: u32\n    b: i64\nend %s" % (ty, ty))

    def f_struct(self):
        self.f_struct_type()
        ty = "t.%sPt" % self.cap
        n = self.r.randint(1, 5)
        a = self.fresh("c")
        U32, I64 = INTS[2], INTS[5]

        def lit():
            return "%s {\n    a: %s\n    b: %s\n}" % (ty, self.lit(U32), self.lit(I64))
        if self.r.random() < 0.3:
            body = lit().split("\n")
            self.emit("let mut %s = [%s" % (a, body[0]), *body[1:-1], "}; %d]" % n)
        else:
            parts = [lit() for _ in range(n)]
            self.emit("let mut %s = [" % a)
            for p in parts:
                ls = p.split("\n")
                ls[-1] += ","
                self.emit(*["    " + x for x in ls])
            self.emit("]")
        for _ in range(self.r.randint(1, 3)):
            i = self.r.randrange(n)
            k = self.r.randint(0, 2)
            if k == 0:
                self.emit("%s[%dusize].a = %s" % (a, i, self.lit(U32)))
            elif k == 1:
                r = self.fresh("r")
                self.emit("if let Some(%s) = %s.get_mut(%dusize) {" % (r, a, self.idx(n)),
                          "    %s.b = %s.b.wrapping_add(%s)" % (r, r, self.lit(I64)), "}")
            else:
                c = self.fresh("cp")
                self.emit("let %s = %s[%dusize]" % (c, a, i),
                          "%s[%dusize] = %s[%dusize]" % (a, i, a, self.r.randrange(n)),
                          self.pr("u32", "%s.a" % c))
        x = self.fresh("x")
        self.emit("for %s in %s.iter() {" % (x, a),
                  "    " + self.pr("u32", "%s.a" % x),
                  "    " + self.pr("i64", "%s.b" % x),
                  "}")

    def f_strings(self):
        u = self.u
        n = self.r.randint(1, 5)
        a = self.fresh("w")
        ws = [self.r.choice(WORDS) for _ in range(n)]
        self.arr("let mut " + a, ['t.%s_s("%s")' % (u, w) for w in ws])
        for _ in range(self.r.randint(1, 3)):
            k = self.r.randint(0, 3)
            i = self.r.randrange(n)
            if k == 0:
                o = self.fresh("old")
                self.emit("let %s = core.mem.replace(&mut %s[%dusize], t.%s_s(\"%s\"))" % (o, a, i, u, self.r.choice(WORDS)),
                          "std.io.print_line(%s.as_str())?" % o)
            elif k == 1:
                r = self.fresh("r")
                self.emit("if let Some(%s) = %s.get_mut(%dusize) {" % (r, a, self.idx(n)),
                          "    core.mem.drop(%s.push_str(\"+%s\"))" % (r, self.r.choice(WORDS)), "}")
            elif k == 2:
                self.emit("core.mem.drop(%s.swap(%dusize, %dusize))" % (a, self.idx(n), self.idx(n)))
            else:
                self.emit("%s.sort()" % a)
        x = self.fresh("x")
        self.emit("for %s in %s.iter() {" % (x, a),
                  "    std.io.print_line(%s.as_str())?" % x,
                  "    " + self.pr("usize", "%s.len()" % x), "}")

    def f_strs(self):
        n = self.r.randint(1, 6)
        a = self.fresh("z")
        ws = self.r.sample(WORDS, n)
        self.emit("let mut %s = [%s]" % (a, ", ".join('"%s"' % w for w in ws)))
        if self.r.random() < 0.7:
            self.emit("%s.sort()" % a)
            for _ in range(self.r.randint(1, 2)):
                p = self.fresh("p")
                self.emit("match %s.binary_search(&\"%s\") {" % (a, self.r.choice(WORDS)),
                          "    Ok(%s) => %s" % (p, self.pr("usize", p, "found")),
                          "    Err(%s) => %s" % (p, self.pr("usize", p, "ins")),
                          "}")
        x = self.fresh("x")
        self.emit("for %s in %s.iter() {" % (x, a), "    std.io.print_line(*%s)?" % x, "}")
        i, j = self.r.randint(0, n), self.r.randint(0, n + 1)
        s, y = self.fresh("s"), self.fresh("y")
        self.emit("if let Some(%s) = %s.sub(%dusize, %dusize) {" % (s, a, i, j),
                  "    for %s in %s.iter() {" % (y, s),
                  "        std.io.print_line(*%s)?" % y,
                  "    }", "}")

    def f_nested(self):
        t = self.ity()
        rows, cols = self.r.randint(1, 4), self.r.randint(1, 4)
        g = self.fresh("n")
        # 行が 100 字を超えないよう、配列の配列の要素は小さい値にする
        rs = ["[%s]" % ", ".join("%d%s" % (self.r.randint(max(t[2], -99), min(t[3], 999)), t[0]) for _ in range(cols))
              for _ in range(rows)]
        self.arr("let mut " + g, rs)
        fn = "t." + self.fresh("at")
        self.defs.append(
            "fn %s(g: &[[%s; %d]; %d], i: usize, j: usize) -> Option<%s> uses [] panics never\n"
            "    let r = g.get(i)?\n"
            "    let x = r.get(j)?\n"
            "    Some(*x)\n"
            "end %s" % (fn, t[0], cols, rows, t[0], fn))
        # 読みだけの形 (行の swap と補助関数の読み) は VM・ネイティブにも下ろせる。
        # 添字の代入・get_mut・行の reverse・内側の for は下ろせない (木走査だけで走る)。
        ro = self.r.random() < 0.5
        kinds = [1] if ro else [0, 1, 2, 3, 4]
        for _ in range(self.r.randint(1, 3)):
            k = self.r.choice(kinds)
            if k == 3:
                r, c = self.fresh("r"), self.fresh("c")
                self.emit("if let Some(%s) = %s.get_mut(%dusize) {" % (r, g, self.idx(rows)),
                          "    if let Some(%s) = %s.get_mut(%dusize) {" % (c, r, self.idx(cols)),
                          "        *%s = %d%s" % (c, self.r.randint(0, 99), t[0]),
                          "    }", "}")
            elif k == 4:
                o = self.fresh("o")
                self.emit("if let Some(%s) = %s.get_mut(%dusize) {" % (o, g, self.idx(rows)),
                          "    let %s_old = core.mem.replace(%s, [%s])" % (o, o, ", ".join("%d%s" % (self.r.randint(0, 99), t[0]) for _ in range(cols))),
                          "    " + self.pr("usize", "%s_old.len()" % o), "}")
            elif k == 0:
                self.emit("%s[%dusize][%dusize] = %s" % (g, self.r.randrange(rows), self.r.randrange(cols), self.lit(t)))
            elif k == 1:
                self.emit("core.mem.drop(%s.swap(%dusize, %dusize))" % (g, self.idx(rows), self.idx(rows)))
            else:
                if self.r.random() < 0.5:
                    self.emit("%s[%dusize].reverse()" % (g, self.r.randrange(rows)))
                else:
                    self.emit("%s[%dusize].sort()" % (g, self.r.randrange(rows)))
        for _ in range(self.r.randint(1, 3)):
            v = self.fresh("v")
            self.emit("match %s(&%s, %dusize, %dusize) {" % (fn, g, self.idx(rows), self.idx(cols)),
                      "    Some(%s) => %s" % (v, self.pr(t[0], v)),
                      "    None => %s" % self.say("oob"), "}")
        if ro:
            i, j, v = self.fresh("i"), self.fresh("j"), self.fresh("v")
            self.emit("for %s in core.iter.range(0usize, %dusize) {" % (i, rows),
                      "    for %s in core.iter.range(0usize, %dusize) {" % (j, cols),
                      "        if let Some(%s) = %s(&%s, %s, %s) {" % (v, fn, g, i, j),
                      "            " + self.pr(t[0], v),
                      "        }", "    }", "}")
            return
        row, x = self.fresh("row"), self.fresh("x")
        self.emit("for %s in %s.iter() {" % (row, g),
                  "    " + self.pr("usize", "%s.len()" % row),
                  "    for %s in %s.iter() {" % (x, row),
                  "        " + self.pr(t[0], "*" + x),
                  "    }", "}")

    def f_vec(self):
        t = self.ity()
        v = self.fresh("v")
        n = self.r.randint(0, 6)
        self.emit("let mut %s = std.vec.Vec.new()" % v)
        self.emit("let %s_ty: %s = %s" % (v, t[0], self.lit(t)), "core.mem.drop(%s.push(%s_ty))" % (v, v))
        for x in self.lits(t, n):
            self.emit("core.mem.drop(%s.push(%s))" % (v, x))
        k = self.r.randint(0, 3)
        if k == 0:
            self.emit("%s.as_mut_slice().sort()" % v)
        elif k == 1:
            self.emit("%s.as_mut_slice().reverse()" % v)
        elif k == 2:
            i, j = self.r.randint(0, n + 1), self.r.randint(0, n + 1)
            s = self.fresh("s")
            self.emit("if let Some(%s) = %s.as_mut_slice().sub_mut(%dusize, %dusize) {" % (s, v, i, j),
                      "    %s.sort()" % s, "    %s.reverse()" % s, "}")
        else:
            r = self.fresh("r")
            self.emit("if let Some(%s) = %s.as_mut_slice().get_mut(%dusize) {" % (r, v, self.idx(max(n, 1))),
                      "    *%s = %s" % (r, self.lit(t)), "}")
        sl = self.fresh("sl")
        self.emit("let %s = %s.as_slice()" % (sl, v), self.pr("usize", "%s.len()" % sl))
        self.dump(sl, t[0])
        if self.r.random() < 0.5:
            fn = "t." + self.fresh("sum")
            self.defs.append(
                "fn %s(s: &[%s]) -> u64 uses [] panics never\n"
                "    let mut h = 0u64\n"
                "    for x in s.iter() {\n"
                "        h = h.wrapping_mul(1000003u64).wrapping_add(%s)\n"
                "    }\n"
                "    h\n"
                "end %s" % (fn, t[0], self.to_u64(t, "*x"), fn))
            self.emit(self.pr("u64", "%s(%s)" % (fn, sl)))

    def f_slicefn(self):
        """&mut [T] を受け取る関数で配列を書き換える。"""
        t = self.ity()
        n = self.r.randint(1, 6)
        a = self.fresh("e")
        self.arr("let mut " + a, self.lits(t, n))
        fn = "t." + self.fresh("bump")
        self.defs.append(
            "fn %s(s: &mut [%s], k: %s) -> usize uses [] panics never\n"
            "    let mut i = 0usize\n"
            "    while i < s.len() {\n"
            "        if let Some(r) = s.get_mut(i) {\n"
            "            *r = r.wrapping_add(k)\n"
            "        }\n"
            "        i = i.wrapping_add(2usize)\n"
            "    }\n"
            "    i\n"
            "end %s" % (fn, t[0], t[0], fn))
        arg = self.r.choice(["%s.as_mut_slice()" % a, "&mut %s" % a])
        self.emit(self.pr("usize", "%s(%s, %s)" % (fn, arg, self.lit(t))))
        if self.r.random() < 0.5:
            i, j = self.r.randint(0, n), self.r.randint(0, n + 1)
            s = self.fresh("s")
            self.emit("if let Some(%s) = %s.sub_mut(%dusize, %dusize) {" % (s, a, i, j),
                      "    " + self.pr("usize", "%s(%s, %s)" % (fn, s, self.lit(t))), "}")
        if self.r.random() < 0.4:
            b = self.fresh("cp")
            self.emit("let mut %s = [%s; %d]" % (b, self.lit(t), n))
            self.emit("match %s.copy_from(%s.as_slice()) {" % (b, a) if self.r.random() < 0.7 else
                      "match %s.as_mut_slice().copy_from(%s.sub(0usize, 0usize).unwrap_or(%s.as_slice())) {" % (b, a, a),
                      "    Ok(()) => %s" % self.say("copied"),
                      "    Err(_) => %s" % self.say("lenerr"), "}")
            self.dump(b, t[0])
        self.dump(a, t[0])

    def f_drop(self):
        u = self.u
        # 命名の規則: 型は UpperCamelCase、static は SCREAMING_SNAKE_CASE
        D = "t.%sDr" % self.cap
        # Drop は `uses [] panics never` で固定なので、履歴は main の局所を指す生のポインタ (fuzz3 の drop_lg) に unsafe で書く
        if "D" not in self.has:
            self.has.add("D")
            self.defs.append("type %s\n    id: u64\n    log: *mut u64\nend %s" % (D, D))
            self.defs.append(
                "fn t.{u}_note(log: *mut u64, id: u64) -> () uses [] panics never\n"
                "    unsafe \"drop\" \"append to the drop log owned by main\" {{\n"
                "        let old = core.ptr.read(core.ptr.as_const(log))\n"
                "        core.ptr.write(log, old.wrapping_mul(10u64).wrapping_add(id))\n"
                "    }}\nend t.{u}_note".format(u=u))
            self.defs.append(
                "fn t.{u}_take(log: *mut u64) -> u64 uses [] panics never\n"
                "    unsafe \"drop\" \"read and reset the drop log owned by main\" {{\n"
                "        let v = core.ptr.read(core.ptr.as_const(log))\n"
                "        core.ptr.write(log, 0u64)\n        v\n"
                "    }}\nend t.{u}_take".format(u=u))
            self.defs.append(
                "impl core.ops.Drop for {D}\n"
                "fn {D}.drop(self: &mut {D}) -> () uses [] panics never impls core.ops.Drop\n"
                "    t.{u}_note(self.log, self.id)\n"
                "end {D}.drop".format(D=D, u=u))
            self.defs.append(
                "fn t.%s_mk(log: *mut u64, id: u64) -> %s uses [] panics never\n"
                "    %s {\n        id: id\n        log: log\n    }\n"
                "end t.%s_mk" % (u, D, D, u))
        fn = "t." + self.fresh("sc")
        n = self.r.randint(1, 4)
        ids = [self.r.randint(1, 9) for _ in range(n)]
        mk = lambda: "t.%s_mk(lg, %du64)" % (u, self.r.randint(1, 9))
        if self.r.random() < 0.5:
            # 固定長配列 (VM・ネイティブは Drop の要素の配列を下ろせない)
            lines = ["    let mut a = [%s]" % ", ".join("t.%s_mk(lg, %du64)" % (u, i) for i in ids)]
            sl = "a"
        else:
            # Vec を as_mut_slice で操作する
            lines = ["    let mut v = std.vec.Vec.new()"]
            lines += ["    core.mem.drop(v.push(t.%s_mk(lg, %du64)))" % (u, i) for i in ids]
            lines.append("    let a = v.as_mut_slice()")
            sl = "a"
        for _ in range(self.r.randint(0, 3)):
            k = self.r.randint(0, 3)
            if k == 0:
                lines += ["    if let Some(r) = %s.get_mut(%dusize) {" % (sl, self.idx(n)),
                          "        let o = core.mem.replace(r, %s)" % mk(),
                          "        h0 = h0.wrapping_mul(10u64).wrapping_add(o.id)",
                          "    }"]
            elif k == 1:
                lines.append("    core.mem.drop(%s.swap(%dusize, %dusize))" % (sl, self.idx(n), self.idx(n)))
            elif k == 2:
                lines.append("    %s.reverse()" % sl)
            else:
                lines += ["    if let Some(r) = %s.get_mut(%dusize) {" % (sl, self.idx(n)),
                          "        *r = %s" % mk(), "    }"]
        lines.insert(0, "    let mut h0 = 0u64")
        lines.append("    let mut h = h0")
        lines.append("    for d in %s.iter() {" % sl)
        lines.append("        h = h.wrapping_mul(10u64).wrapping_add(d.id)")
        lines.append("    }")
        lines.append("    h")
        self.defs.append("fn %s(lg: *mut u64) -> u64 uses [] panics never\n%s\nend %s" % (fn, "\n".join(lines), fn))
        self.emit("core.mem.drop(t.%s_take(drop_lg))" % u,
                  self.pr("u64", "%s(drop_lg)" % fn),
                  self.pr("u64", "t.%s_take(drop_lg)" % u))

    def f_copy(self):
        """配列は値: 複製・値渡し・戻り値・== と core.mem.swap で、元が変わらないことを見る。"""
        t = self.ity()
        n = self.r.randint(1, 5)
        a, b = self.fresh("cpa"), self.fresh("cpb")
        self.arr("let mut " + a, self.lits(t, n))
        self.emit("let mut %s = %s" % (b, a))
        self.emit("%s[%dusize] = %s" % (b, self.r.randrange(n), self.lit(t)))
        if self.r.random() < 0.3:  # 配列の == は VM・ネイティブが下ろせない
            self.emit("if %s == %s {" % (a, b), "    " + self.say("same"), "} else {", "    " + self.say("differ"), "}")
        fn = "t." + self.fresh("tw")
        self.defs.append(
            "fn %s(x: [%s; %d], k: usize) -> [%s; %d] uses [] panics never\n"
            "    let mut y = x\n"
            "    if let Some(r) = y.get_mut(k) {\n"
            "        *r = r.wrapping_add(1%s)\n"
            "    }\n"
            "    y.reverse()\n"
            "    y\n"
            "end %s" % (fn, t[0], n, t[0], n, t[0], fn))
        c = self.fresh("cpc")
        self.emit("let %s = %s(%s, %dusize)" % (c, fn, a, self.idx(n)))
        if self.r.random() < 0.5:
            self.emit("core.mem.swap(&mut %s, &mut %s)" % (a, b))
        else:
            self.emit("core.mem.swap(&mut %s[%dusize], &mut %s[%dusize])" % (a, self.r.randrange(n), b, self.r.randrange(n)))
        self.dump(a, t[0])
        self.dump(b, t[0])
        self.dump(c, t[0])

    def oracle(self, cond):
        """Rust の意味で真になるはずの条件 cond を `<uid>_oracle<n>=1` で出す (偽なら =0)。fuzz3 は =0 を食い違いとして数える
        (3 実行系が揃って誤るとき、比べ合わせだけでは見つからないため)。"""
        ok = self.fresh("ok")
        self.emit("let %s = if %s {" % (ok, cond), "    1u64", "} else {", "    0u64", "}",
                  't.%s_pu("%s_oracle%d", %s)' % (self.u, self.u, self.n, ok))

    def f_alias(self):
        """配列は値 (意味の基準 V1): let・代入・for・capture [move]・構造体の欄・`*r` で写してから、元か写しを書き換えて両方を出す。
        写しが元と記憶を共有しないことを、比べ合わせと Rust の意味の条件 (oracle) の両方で見る。"""
        t = self.ity()
        n = self.r.randint(1, 5)
        a, b = self.fresh("ala"), self.fresh("alb")
        self.arr("let mut " + a, self.lits(t, n))
        k = self.r.randrange(8)
        if k == 0:  # let で写す
            self.emit("let mut %s = %s" % (b, a))
        elif k == 1:  # 代入で写す
            self.emit("let mut %s = [%s; %d]" % (b, self.lit(t), n), "%s = %s" % (b, a))
        elif k == 2:  # 構造体の欄へ入れて取り出す
            st = "t.%sAl%d" % (self.cap, self.n)
            self.defs.append("type %s derive [Clone, Copy]\n    xs: [%s; %d]\nend %s" % (st, t[0], n, st))
            s = self.fresh("als")
            self.emit("let mut %s = %s { xs: %s }" % (s, st, a), "let mut %s = %s.xs" % (b, s))
            self.emit("%s.xs[%dusize] = %s" % (s, self.r.randrange(n), self.lit(t)))
            self.dump(s + ".xs", t[0])
        elif k == 3:  # for v in a は写しを回す
            v = self.fresh("alv")
            self.emit("let mut %s = %s" % (b, a))
            self.emit("for %s in %s {" % (v, a), "    %s[%dusize] = %s" % (a, self.r.randrange(n), self.lit(t)),
                      "    " + self.pr(t[0], v), "}")
        elif k == 4:  # capture [move a] は写しを持つ
            c = self.fresh("alc")
            j = self.r.randrange(n)
            self.emit("let %s = fn() -> %s capture [move %s] {" % (c, t[0], a), "    %s[%dusize]" % (a, j), "}")
            self.emit("let mut %s = %s" % (b, a))
            self.emit("%s[%dusize] = %s" % (a, j, self.lit(t)), self.pr(t[0], "%s()" % c))
        elif k == 5:  # ループの中の写し (周ごとに前の周の値が見える)
            i = self.fresh("ali")
            self.emit("let mut %s = %s" % (b, a))
            self.emit("for %s in core.iter.range(0usize, %dusize) {" % (i, n), "    let p = %s" % a,
                      "    %s[%s] = %s" % (a, i, self.lit(t)), "    " + self.pr(t[0], "p[%s]" % i), "}")
        elif k == 6:  # 参照外し `*r` で写す
            r = self.fresh("alr")
            self.emit("let %s = &%s" % (r, a), "let mut %s = *%s" % (b, r))
        else:  # 入れ子の欄の配列: 添字の連なりと &mut self のメソッドで書き換える (書き込みが写しへ行かない)
            si, so = "t.%sAlI%d" % (self.cap, self.n), "t.%sAlO%d" % (self.cap, self.n)
            self.defs.append("type %s derive [Clone, Copy]\n    xs: [%s; %d]\nend %s" % (si, t[0], n, si))
            self.defs.append("type %s derive [Clone, Copy]\n    inner: %s\nend %s" % (so, si, so))
            self.defs.append("fn %s.put(self: &mut %s, i: usize, v: %s) -> () uses [] panics may\n"
                             "    self.inner.xs[i] = v\nend %s.put" % (so, so, t[0], so))
            os_, j = self.fresh("alos"), self.r.randrange(n)
            l1, l2 = self.fresh("all"), self.fresh("all")
            self.emit("let %s = %s" % (l1, self.lit(t)), "let %s = %s" % (l2, self.lit(t)))
            self.emit("let mut %s = [" % os_, *["    %s { inner: %s { xs: %s } }," % (so, si, a)] * 2, "]")
            self.emit("%s[1usize].inner.xs[%dusize] = %s" % (os_, j, l1))
            self.oracle("%s[1usize].inner.xs[%dusize] == %s" % (os_, j, l1))
            self.oracle("%s[0usize].inner.xs[%dusize] == %s[%dusize]" % (os_, j, a, j))
            self.emit("%s[0usize].put(%dusize, %s)" % (os_, j, l2))
            self.oracle("%s[0usize].inner.xs[%dusize] == %s" % (os_, j, l2))
            if self.r.random() < 0.5:
                self.emit("%s[1usize].inner.xs.reverse()" % os_)
                self.oracle("%s[1usize].inner.xs[%dusize] == %s" % (os_, n - 1 - j, l1))
            self.emit("let mut %s = %s[0usize].inner.xs" % (b, os_))
            self.dump(os_ + "[1usize].inner.xs", t[0])
        # 元と写しを両方書き換え (順は乱数。`let mut` が使われないと検査で落ちるので両方)、書いていない方が変わらないことを見る
        j = self.r.randrange(n)
        for w, o in self.r.sample([(a, b), (b, a)], 2):
            keep, l = self.fresh("alk"), self.fresh("all")
            self.emit("let %s = %s[%dusize]" % (keep, o, j), "let %s = %s" % (l, self.lit(t)), "%s[%dusize] = %s" % (w, j, l))
            self.oracle("%s[%dusize] == %s" % (w, j, l))
            self.oracle("%s[%dusize] == %s" % (o, j, keep))
        self.dump(a, t[0])
        self.dump(b, t[0])

    def f_field(self):
        """構造体の欄の配列を、欄の添字・get_mut・&mut self のメソッドで書き換える。"""
        t = self.ity()
        n = self.r.randint(1, 4)
        ty = "t.%sBx%d" % (self.cap, self.n)
        self.n += 1
        self.defs.append("type %s\n    xs: [%s; %d]\n    k: usize\nend %s" % (ty, t[0], n, ty))
        self.defs.append(
            "fn {T}.bump(self: &mut {T}, v: {E}) -> bool uses [] panics never\n"
            "    let i = self.k\n"
            "    self.k = self.k.wrapping_add(1usize)\n"
            "    match self.xs.get_mut(i) {{\n"
            "        Some(r) => {{\n"
            "            *r = v\n"
            "            true\n"
            "        }}\n"
            "        None => false\n"
            "    }}\n"
            "end {T}.bump".format(T=ty, E=t[0]))
        b = self.fresh("bx")
        self.emit("let mut %s = %s {" % (b, ty), "    xs: [%s]" % ", ".join("%d%s" % (self.r.randint(0, 99), t[0]) for _ in range(n)),
                  "    k: %dusize" % self.r.randint(0, n), "}")
        for _ in range(self.r.randint(1, 4)):
            k = self.r.choice([0, 0, 1, 1, 2])  # 欄の配列の sort / reverse は VM・ネイティブが下ろせない
            if k == 0:
                ok = self.fresh("ok")
                self.emit("let %s = %s.bump(%s)" % (ok, b, self.lit(t)),
                          "if %s {" % ok, "    " + self.say("bumped"), "} else {", "    " + self.say("full"), "}")
            elif k == 1:
                self.emit("%s.xs[%dusize] = %s" % (b, self.r.randrange(n), self.lit(t)))
            else:
                self.emit("%s.xs.%s()" % (b, self.r.choice(["sort", "reverse"])))
        self.dump(b + ".xs", t[0])
        self.emit(self.pr("usize", b + ".k"))

    def f_stable(self):
        """sort_by は安定: 鍵が等しい要素の元の順が残ることを見る。"""
        self.f_struct_type()
        ty = "t.%sPt" % self.cap
        n = self.r.randint(2, 7)
        a = self.fresh("st")
        self.emit("let mut %s = [" % a)
        for i in range(n):
            self.emit("    %s {" % ty, "        a: %du32" % self.r.randint(0, 3), "        b: %di64" % i, "    },")
        self.emit("]")
        key = self.r.choice(["p.a.cmp(&q.a)", "q.a.cmp(&p.a)"])
        self.emit("%s.sort_by(fn(p: &%s, q: &%s) -> core.cmp.Ordering capture [] {" % (a, ty, ty), "    " + key, "})")
        x = self.fresh("x")
        self.emit("for %s in %s.iter() {" % (x, a), "    " + self.pr("u32", "%s.a" % x), "    " + self.pr("i64", "%s.b" % x), "}")

    def f_panic(self):
        """まれに範囲外の添字で panic させる (main は panics may)。"""
        t = self.ity()
        n = self.r.randint(1, 4)
        a = self.fresh("pa")
        self.arr("let " + a, self.lits(t, n))
        self.emit(self.pr(t[0], "%s[%dusize]" % (a, self.r.choice([n - 1, n, n + 3]))))


FEATS = [("f_get", 3), ("f_mut", 3), ("f_sub", 3), ("f_sort", 3), ("f_struct", 2), ("f_strings", 2),
         ("f_strs", 2), ("f_nested", 1), ("f_vec", 2), ("f_slicefn", 2), ("f_drop", 2),
         ("f_copy", 2), ("f_field", 2), ("f_stable", 2), ("f_alias", 3)]


def gen(rng, uid):
    g = G(rng, uid)
    g.helpers()
    names = [n for n, w in FEATS for _ in range(w)]
    for _ in range(rng.randint(1, 3)):
        getattr(g, rng.choice(names))()
    if rng.random() < 0.04:
        g.f_panic()
    return {"defs": "\n\n".join(g.defs), "body": g.body, "unsafe": "D" in g.has, "droplog": "D" in g.has}
