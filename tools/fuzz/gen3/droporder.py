"""差分ファジングの断片生成器: 破棄 (Drop) の順序。

手書きの `impl core.ops.Drop` を持つ型 (D・W・H・G) の drop が、値に持たせた履歴の生のポインタ `log` に
`log * 10 + id` を `unsafe` の中で書く (drop は `uses [] panics never` で固定なので、出力も static の Atomic の
`state` も使えない。履歴は main の局所で、入口で 1 度だけ作ったポインタを場面関数と値に運ぶ)。区切りごとに
`take(lg)` で履歴を取り出して出力するので、破棄の順序・回数の違いが出力の違いになる。

場面関数 (`t.<uid>_sN`) は、生きている値の表を持ちながら文を乱択で並べる: 束縛・再代入・
`core.mem.drop`・関数への move・`pass` を通した束縛し直し・swap / replace・入れ子のブロック・
条件付きの move・Option / Vec / Box / タプル / enum / 構造体 (欄に D) への格納と取り出し・
while の break / continue・早期 return・`?`・`with ... close`。
"""

import re


class _V:
    def __init__(self, name, kind, mut, loop):
        self.name, self.kind, self.mut, self.loop = name, kind, mut, loop
        self.dead = False


class _Gen:
    def __init__(self, rng, uid):
        self.r = rng
        self.u = uid
        self.n = 0
        self.w_drop = rng.random() < 0.6  # W に手書きの Drop があるか (無ければ欄の部分 move を試す)
        self.use_g = rng.random() < 0.4
        self.h_drop = rng.random() < 0.5
        self.lg = "lg"  # 履歴のポインタの名前 (場面関数は仮引数 lg、main は <uid>_lg)

    def p(self, s):
        # 型の t.a3_D などは駆動側 (fuzz3.render) が命名規則に合う t.A3D / t.A3LOG に直す
        return "t.%s_%s" % (self.u, s)

    def fresh(self, pre):
        self.n += 1
        return "%s_%s%d" % (self.u, pre, self.n)

    def did(self):
        return "%du64" % self.r.randint(1, 9)

    def mk(self):
        return "%s(%s, %s)" % (self.p("mk"), self.lg, self.did())

    # ---- 文の生成 ----
    def live(self, vs, kinds=None, mut=None, movable_in=None):
        out = []
        for v in vs:
            if v.dead or (kinds and v.kind not in kinds):
                continue
            if mut is not None and v.mut != mut:
                continue
            if movable_in is not None and v.loop != movable_in:
                continue
            out.append(v)
        return out

    def cond(self):
        k = self.r.randint(0, 3)
        if k == 0:
            return "c"
        if k == 1:
            return "!c"
        return "k > %du64" % self.r.randint(0, 9)

    def show(self, ind, tag):
        return [ind + '%s("%s", %s(%s))' % (self.p("show"), tag, self.p("take"), self.lg)]

    def stmts(self, vs, ind, loop, depth, budget):
        lines = []
        for _ in range(budget):
            lines += self.stmt(vs, ind, loop, depth)
            if self.r.random() < 0.45:
                self.n += 1
                lines += self.show(ind, "%s.%d" % (self.u, self.n))
        return lines

    def new_var(self, vs, kind, mut, loop):
        v = _V(self.fresh(kind.lower()), kind, mut, loop)
        vs.append(v)
        return v

    def stmt(self, vs, ind, loop, depth):
        r = self.r
        p = self.p
        mv = self.live(vs, movable_in=loop)
        ds = [v for v in mv if v.kind == "D"]
        for _ in range(12):
            k = r.randint(0, 35)
            if k <= 2:
                m = r.random() < 0.5
                v = self.new_var(vs, "D", m, loop)
                return [ind + "let %s%s = %s" % ("mut " if m else "", v.name, self.mk())]
            if k == 3 and ds:
                v = r.choice(ds)
                v.dead = True
                return [ind + "core.mem.drop(%s)" % v.name]
            if k == 4 and ds:
                v = r.choice(ds)
                v.dead = True
                return [ind + "%s(\"%s.eat\", %s(%s))" % (p("show"), self.u, p("eat"), v.name)]
            if k == 5:
                d = self.live(vs, ["D"])
                if d:
                    v = r.choice(d)
                    f = r.choice(["%s.id" % v.name, "%s(&%s)" % (p("peek"), v.name)])
                    return [ind + '%s("%s.rd", %s)' % (p("show"), self.u, f)]
            if k == 6:
                d = self.live(vs, ["D"], mut=True)
                if d:
                    # 代入だけの束縛は E1020 (`_` を付けても「使われている」になる) なので直後に読む
                    x = r.choice(d).name
                    return [ind + "%s = %s" % (x, self.mk()), ind + '%s("%s.ra", %s.id)' % (p("show"), self.u, x)]
            if k == 7:
                d = self.live(vs, ["D"], mut=True)
                if len(d) >= 2:
                    a, b = r.sample(d, 2)
                    return [ind + "core.mem.swap(&mut %s, &mut %s)" % (a.name, b.name)]
            if k == 8:
                d = self.live(vs, ["D"], mut=True)
                if d:
                    o = self.new_var(vs, "D", False, loop)
                    return [ind + "let %s = core.mem.replace(&mut %s, %s)" % (o.name, r.choice(d).name, self.mk())]
            if k == 9 and ds:
                a = r.choice(ds)
                a.dead = True
                b = self.new_var(vs, "D", False, loop)
                return [ind + "let %s = %s(%s)" % (b.name, p("pass"), a.name)]
            if k == 10 and depth < 3:
                inner = list(vs)
                body = self.stmts(inner, ind + "    ", loop, depth + 1, r.randint(1, 4))
                return [ind + "{"] + body + [ind + "    %s(\"%s.blk\", 0u64)" % (p("show"), self.u), ind + "}"]
            if k == 11 and depth < 3:
                # 条件付きの move: 外の値は両方の枝のあとで使わない
                inner = list(vs)
                body = self.stmts(inner, ind + "    ", loop, depth + 1, r.randint(1, 3))
                out = [ind + "if %s {" % self.cond()] + body
                if r.random() < 0.5:
                    inner2 = list(vs)
                    body2 = self.stmts(inner2, ind + "    ", loop, depth + 1, r.randint(1, 3))
                    out += [ind + "} else {"] + body2
                out.append(ind + "}")
                return out
            if k == 12 and depth < 2:
                return self.loop(vs, ind, loop, depth)
            if k == 13:
                return [ind + "if %s {" % self.cond(), ind + "    return Ok(%du64)" % r.randint(10, 99), ind + "}"]
            if k == 14:
                return [ind + "core.mem.drop(%s(%s, %du64)?)" % (p("chk"), self.cond(), r.randint(10, 99))]
            if k == 15:
                m = r.random() < 0.5
                w = self.new_var(vs, "W", m, loop)
                xs = self.take_or_mk(ds)
                ys = self.take_or_mk(ds)
                return [ind + "let %s%s = %s {" % ("mut " if m else "", w.name, p("W")),
                        ind + "    x: %s" % xs, ind + "    y: %s" % ys,
                        ind + "    id: %s" % self.did(), ind + "    log: %s" % self.lg, ind + "}"]
            if k == 16:
                ws = self.live(vs, ["W"])
                if ws:
                    w = r.choice(ws)
                    if w.mut and r.random() < 0.6:
                        return [ind + "%s.%s = %s" % (w.name, r.choice("xy"), self.mk())]
                    return [ind + '%s("%s.wf", %s.%s.id)' % (p("show"), self.u, w.name, r.choice("xy"))]
            if k == 17:
                ws = self.live(vs, ["W"], movable_in=loop)
                if ws:
                    w = r.choice(ws)
                    w.dead = True
                    if not self.w_drop and r.random() < 0.6:
                        # 欄の部分 move (残りの欄は w の終わりで破棄)
                        d = self.new_var(vs, "D", False, loop)
                        return [ind + "let %s = %s.%s" % (d.name, w.name, r.choice("xy"))]
                    return [ind + "core.mem.drop(%s)" % w.name]
            if k == 18:
                o = self.new_var(vs, "O", False, loop)
                if r.random() < 0.5:
                    return [ind + "let %s = Some(%s)" % (o.name, self.take_or_mk(ds))]
                return [ind + "let %s = if %s {" % (o.name, self.cond()), ind + "    Some(%s)" % self.take_or_mk(ds),
                        ind + "} else {", ind + "    None", ind + "}"]
            if k == 19:
                os_ = self.live(vs, ["O"], movable_in=loop)
                if os_:
                    o = r.choice(os_)
                    o.dead = True
                    d = self.fresh("od")
                    if r.random() < 0.5:
                        return [ind + "if let Some(%s) = %s {" % (d, o.name),
                                ind + '    %s("%s.some", %s(%s))' % (p("show"), self.u, p("eat"), d), ind + "}"]
                    return [ind + "match %s {" % o.name,
                            ind + '    Some(%s) => %s("%s.m", %s.id)' % (d, p("show"), self.u, d),
                            ind + '    None => %s("%s.none", 0u64)' % (p("show"), self.u), ind + "}"]
            if k == 20:
                v = self.new_var(vs, "V", True, loop)
                out = [ind + "let mut %s = std.vec.Vec.new()" % v.name]
                for _ in range(r.randint(1, 4)):
                    out.append(ind + "core.mem.drop(%s.push(%s))" % (v.name, self.take_or_mk(ds)))
                return out
            if k == 21:
                vv = self.live(vs, ["V"])
                if vv:
                    v = r.choice(vv)
                    j = r.randint(0, 4)
                    if j == 0:
                        return [ind + "core.mem.drop(%s.push(%s))" % (v.name, self.mk())]
                    if j == 1:
                        d = self.fresh("pd")
                        return [ind + "if let Some(%s) = %s.pop() {" % (d, v.name),
                                ind + '    %s("%s.pop", %s.id)' % (p("show"), self.u, d), ind + "}"]
                    if j == 2:
                        d = self.fresh("rd")
                        return [ind + "if let Some(%s) = %s.remove(0usize) {" % (d, v.name),
                                ind + '    %s("%s.rm", %s.id)' % (p("show"), self.u, d), ind + "}"]
                    if j == 3:
                        return [ind + "%s.clear()" % v.name]
                    return [ind + '%s("%s.len", u64.from_usize(%s.len()))' % (p("show"), self.u, v.name)]
            if k == 22:
                vv = self.live(vs, ["V"], movable_in=loop)
                if vv:
                    v = r.choice(vv)
                    v.dead = True
                    d = self.fresh("it")
                    out = [ind + "for %s in %s {" % (d, v.name)]
                    if r.random() < 0.5:
                        out += [ind + "    if %s.id > %du64 {" % (d, r.randint(1, 8)), ind + "        %s" % r.choice(["break", "continue"]), ind + "    }"]
                    out += [ind + '    %s("%s.it", %s.id)' % (p("show"), self.u, d), ind + "}"]
                    return out
            if k == 23:
                b = self.new_var(vs, "B", False, loop)
                return [ind + "let %s = std.boxed.Box.new(%s)" % (b.name, self.take_or_mk(ds))]
            if k == 24:
                bs = self.live(vs, ["B", "T", "E", "G"], movable_in=loop)
                if bs:
                    b = r.choice(bs)
                    b.dead = True
                    return [ind + "core.mem.drop(%s)" % b.name]
            if k == 25:
                if r.random() < 0.5:
                    t = self.new_var(vs, "T", False, loop)
                    return [ind + "let %s = (%s, %s)" % (t.name, self.take_or_mk(ds), self.take_or_mk(ds))]
                ts = self.live(vs, ["T"], movable_in=loop)
                if ts:
                    t = r.choice(ts)
                    t.dead = True
                    a = self.new_var(vs, "D", False, loop)
                    b = self.new_var(vs, "D", False, loop)
                    return [ind + "let (%s, %s) = %s" % (a.name, b.name, t.name)]
            if k == 26:
                if r.random() < 0.5:
                    e = self.new_var(vs, "E", False, loop)
                    if r.random() < 0.6:
                        return [ind + "let %s = %s.A(%s)" % (e.name, p("E"), self.take_or_mk(ds))]
                    return [ind + "let %s = if %s {" % (e.name, self.cond()), ind + "    %s.A(%s)" % (p("E"), self.take_or_mk(ds)),
                            ind + "} else {", ind + "    %s.B(%du64)" % (p("E"), r.randint(1, 50)), ind + "}"]
                es = self.live(vs, ["E"], movable_in=loop)
                if es:
                    e = r.choice(es)
                    e.dead = True
                    d = self.fresh("ed")
                    x = self.fresh("ex")
                    return [ind + "match %s {" % e.name,
                            ind + '    %s.A(%s) => %s("%s.ea", %s.id)' % (p("E"), d, p("show"), self.u, d),
                            ind + '    %s.B(%s) => %s("%s.eb", %s)' % (p("E"), x, p("show"), self.u, x), ind + "}"]
            if k == 27:
                j = r.randint(0, 2)
                if j == 0 and self.use_g:
                    g = self.new_var(vs, "G", False, loop)
                    inner = self.take_or_mk(ds) if r.random() < 0.6 else "%du32" % r.randint(0, 9)
                    return [ind + "let %s = %s {" % (g.name, p("G")), ind + "    v: %s" % inner,
                            ind + "    tag: %s" % self.did(), ind + "    log: %s" % self.lg, ind + "}"]
                if j == 1:
                    # 文の中の一時値
                    return [ind + r.choice([
                        "core.mem.drop(%s.id)" % self.mk(),
                        '%s("%s.tmp", %s(&%s))' % (p("show"), self.u, p("peek"), self.mk()),
                        '%s("%s.tmp", %s(%s(%s)))' % (p("show"), self.u, p("eat"), p("pass"), self.mk()),
                    ])]
                rv = self.fresh("wr")
                d = self.fresh("wd")
                out = [ind + "let %s = with %s = %s close core.mem.drop(%s) {" % (rv, d, self.mk(), d)]
                inner = list(vs)
                out += self.stmts(inner, ind + "    ", loop + 100, depth + 1, r.randint(0, 2))
                out += [ind + "    %s.id" % d, ind + "}", ind + '%s("%s.with", %s)' % (p("show"), self.u, rv)]
                return out
            if k == 28:
                # 条件・scrutinee・let の初期化式の中の一時値 (破棄の時点が文の終わりか枝の後か)
                j = r.randint(0, 3)
                sh = '%s("%s.%s", %s(%s))' % (p("show"), self.u, "%s", p("take"), self.lg)
                if j == 0:
                    return [ind + "if %s(&%s) > %du64 {" % (p("peek"), self.mk(), r.randint(0, 9)),
                            ind + "    " + sh % "ct", ind + "} else {", ind + "    " + sh % "cf", ind + "}"]
                if j == 1:
                    x = self.fresh("mx")
                    return [ind + "match %s.id {" % self.mk(),
                            ind + "    %d => %s" % (r.randint(1, 9), sh % "m1"),
                            ind + "    %s => %s(\"%s.m2\", %s)" % (x, p("show"), self.u, x), ind + "}"]
                if j == 2:
                    x = self.fresh("lt")
                    return [ind + "let %s = %s(&%s)" % (x, p("peek"), self.mk()), ind + sh % "lt",
                            ind + '%s("%s.lv", %s)' % (p("show"), self.u, x)]
                i = self.fresh("wi")
                return [ind + "let mut %s = %du64" % (i, r.randint(0, 3)),
                        ind + "while %s(&%s) > %s {" % (p("peek"), self.mk(), i),
                        ind + "    %s = %s.wrapping_add(%du64)" % (i, i, r.randint(2, 4)), ind + "    " + sh % "wl", ind + "}"]
            if k == 29:
                # Result を返す関数へ move して `?` で取り戻す (Err なら呼ばれた側で破棄)
                a = r.choice(ds) if ds and r.random() < 0.6 else None
                src = a.name if a else self.mk()
                if a:
                    a.dead = True
                b = self.new_var(vs, "D", False, loop)
                return [ind + "let %s = %s(%s, %s)?" % (b.name, p("tr"), src, self.cond())]
            if k == 30:
                m = r.random() < 0.6
                h = self.new_var(vs, "H", m, loop)
                out = [ind + "let %s%s = %s {" % ("mut " if m else "", h.name, p("H")),
                       ind + "    items: std.vec.Vec.new()",
                       ind + "    tail: %s" % (("Some(%s)" % self.take_or_mk(ds)) if r.random() < 0.7 else "None"),
                       ind + "    id: %s" % self.did(), ind + "    log: %s" % self.lg, ind + "}"]
                if m:
                    for _ in range(r.randint(0, 3)):
                        out.append(ind + "core.mem.drop(%s.items.push(%s))" % (h.name, self.take_or_mk(ds)))
                else:
                    out[1] = ind + "    items: %s" % "std.vec.Vec.new()"
                return out
            if k == 31:
                hs = self.live(vs, ["H"], mut=True)
                if hs:
                    h = r.choice(hs)
                    j = r.randint(0, 4)
                    if j == 0:
                        return [ind + "%s.tail = Some(%s)" % (h.name, self.mk())]
                    if j == 1:
                        return [ind + "%s.tail = None" % h.name]
                    if j == 2:
                        # Option.take / unwrap_or は Drop の型では KIR に下ろせず、tree も vm も同じ理由で失敗する
                        # (手書き Drop の包みは tree も KIR で走る) ので、replace と match で書く
                        o = self.new_var(vs, "O", False, loop)
                        return [ind + "let %s = core.mem.replace(&mut %s.tail, None)" % (o.name, h.name)]
                    if j == 3:
                        return [ind + "core.mem.drop(%s.items.push(%s))" % (h.name, self.take_or_mk(ds))]
                    return [ind + "%s.items.truncate(%dusize)" % (h.name, r.randint(0, 2))]
            if k == 32:
                hs = self.live(vs, ["H"], movable_in=loop)
                if hs:
                    h = r.choice(hs)
                    h.dead = True
                    return [ind + "core.mem.drop(%s)" % h.name]
            if k == 33:
                m = True
                o = self.new_var(vs, "O", m, loop)
                return [ind + "let mut %s = Some(%s)" % (o.name, self.take_or_mk(ds))]
            if k == 34:
                os_ = self.live(vs, ["O"], mut=True)
                if os_:
                    o = r.choice(os_)
                    if r.random() < 0.5:
                        return [ind + "%s = Some(%s)" % (o.name, self.mk()), ind + "if %s.is_some() {" % o.name,
                                ind + '    %s("%s.os", 1u64)' % (p("show"), self.u), ind + "}"]
                    n = self.new_var(vs, "O", False, loop)
                    return [ind + "let %s = core.mem.replace(&mut %s, %s)" % (n.name, o.name, r.choice(["None", "Some(%s)" % self.mk()]))]
                os2 = self.live(vs, ["O"], movable_in=loop)
                if os2:
                    o = r.choice(os2)
                    o.dead = True
                    d = self.new_var(vs, "D", False, loop)
                    x = self.fresh("uw")
                    return [ind + "let %s = match %s {" % (d.name, o.name), ind + "    Some(%s) => %s" % (x, x),
                            ind + "    None => %s" % self.mk(), ind + "}"]
            if k == 35:
                vv = self.live(vs, ["V"])
                if vv:
                    v = r.choice(vv)
                    j = r.randint(0, 2)
                    if j == 0:
                        return [ind + "core.mem.drop(%s.insert(0usize, %s))" % (v.name, self.take_or_mk(ds))]
                    if j == 1:
                        return [ind + "%s.truncate(%dusize)" % (v.name, r.randint(0, 3))]
                    x = self.fresh("gd")
                    return [ind + "match %s.get(%dusize) {" % (v.name, r.randint(0, 3)),
                            ind + '    Some(%s) => %s("%s.get", %s.id)' % (x, p("show"), self.u, x),
                            ind + '    None => %s("%s.get", 0u64)' % (p("show"), self.u), ind + "}"]
        return [ind + "core.mem.drop(%s.id)" % self.mk()]

    def take_or_mk(self, ds):
        live = [v for v in ds if not v.dead]
        if live and self.r.random() < 0.4:
            v = self.r.choice(live)
            v.dead = True
            return v.name
        return self.mk()

    def loop(self, vs, ind, loop, depth):
        r = self.r
        n = r.randint(1, 5)
        base = r.randint(0, 9 - n)
        i = self.fresh("i")
        d = self.fresh("ld")
        nl = loop + 1
        inner = list(vs)
        body = [ind + "    %s = %s.wrapping_add(1u64)" % (i, i),
                ind + "    let %s = %s(%s, %s.wrapping_add(%du64))" % (d, self.p("mk"), self.lg, i, base)]
        inner.append(_V(d, "D", False, nl))
        body += self.stmts(inner, ind + "    ", nl, depth + 1, r.randint(0, 2))
        body += [ind + "    if %s == %du64 {" % (i, r.randint(1, n + 1)), ind + "        %s" % r.choice(["break", "continue"]), ind + "    }"]
        body += self.stmts(inner, ind + "    ", nl, depth + 1, r.randint(0, 2))
        return [ind + "let mut %s = 0u64" % i, ind + "while %s < %du64 {" % (i, n)] + body + [ind + "}"]

    # ---- 全体 ----
    def defs(self, scen):
        p = self.p
        rec = "    %s(self.log, self.%%s)" % p("note")
        parts = [
            "fn %s(log: *mut u64, id: u64) -> () uses [] panics never\n    unsafe \"drop\" \"append to the drop log owned by main\" {\n"
            "        let old = core.ptr.read(core.ptr.as_const(log))\n        core.ptr.write(log, old.wrapping_mul(10u64).wrapping_add(id))\n"
            "    }\nend %s" % (p("note"), p("note")),
            "type %s\n    id: u64\n    log: *mut u64\nend %s" % (p("D"), p("D")),
            "type %s\n    x: %s\n    y: %s\n    id: u64\n    log: *mut u64\nend %s" % (p("W"), p("D"), p("D"), p("W")),
            "enum %s\n    A(%s)\n    B(u64)\nend %s" % (p("E"), p("D"), p("E")),
            "impl core.ops.Drop for %s\nfn %s.drop(self: &mut %s) -> () uses [] panics never impls core.ops.Drop\n%s\nend %s.drop"
            % (p("D"), p("D"), p("D"), rec % "id", p("D")),
            "fn %s(log: *mut u64, id: u64) -> %s uses [] panics never\n    %s {\n        id: id\n        log: log\n    }\nend %s" % (p("mk"), p("D"), p("D"), p("mk")),
            "fn %s(d: %s) -> u64 uses [] panics never\n    d.id\nend %s" % (p("eat"), p("D"), p("eat")),
            "fn %s(d: %s) -> %s uses [] panics never\n    d\nend %s" % (p("pass"), p("D"), p("D"), p("pass")),
            "fn %s(d: &%s) -> u64 uses [] panics never\n    d.id\nend %s" % (p("peek"), p("D"), p("peek")),
            "fn %s(log: *mut u64) -> u64 uses [] panics never\n    unsafe \"drop\" \"read and reset the drop log owned by main\" {\n"
            "        let v = core.ptr.read(core.ptr.as_const(log))\n        core.ptr.write(log, 0u64)\n        v\n    }\nend %s" % (p("take"), p("take")),
            "fn %s(tag: &str, v: u64) -> () uses [alloc, io.console.out] panics never\n"
            "    let mut s = std.string.String.new()\n    core.mem.drop(s.push_str(tag))\n    core.mem.drop(s.push_str(\" \"))\n"
            "    core.mem.drop(s.push_u64(v))\n    core.mem.drop(std.io.print_line(s.as_str()))\nend %s" % (p("show"), p("show")),
            "fn %s(tag: &str, r: Result<u64, u64>) -> () uses [alloc, io.console.out] panics never\n    match r {\n"
            "        Ok(v) => %s(tag, v)\n        Err(e) => %s(tag, e.wrapping_add(1000u64))\n    }\nend %s"
            % (p("showr"), p("show"), p("show"), p("showr")),
            "type %s\n    items: std.vec.Vec<%s>\n    tail: Option<%s>\n    id: u64\n    log: *mut u64\nend %s" % (p("H"), p("D"), p("D"), p("H")),
            "fn %s(d: %s, c: bool) -> Result<%s, u64> uses [] panics never\n    if c {\n        return Ok(d)\n    }\n"
            "    Err(d.id)\nend %s" % (p("tr"), p("D"), p("D"), p("tr")),
            "fn %s(c: bool, v: u64) -> Result<u64, u64> uses [] panics never\n    if c {\n        return Ok(v)\n    }\n    Err(v)\nend %s"
            % (p("chk"), p("chk")),
        ]
        if self.w_drop:
            parts.append("impl core.ops.Drop for %s\nfn %s.drop(self: &mut %s) -> () uses [] panics never impls core.ops.Drop\n%s\nend %s.drop"
                         % (p("W"), p("W"), p("W"), rec % "id", p("W")))
        if self.h_drop:
            parts.append("impl core.ops.Drop for %s\nfn %s.drop(self: &mut %s) -> () uses [] panics never impls core.ops.Drop\n%s\nend %s.drop"
                         % (p("H"), p("H"), p("H"), rec % "id", p("H")))
        if self.use_g:
            parts.append("type %s[T]\n    v: T\n    tag: u64\n    log: *mut u64\nend %s" % (p("G"), p("G")))
            parts.append("impl[T] core.ops.Drop for %s<T>\nfn %s.drop[T](self: &mut %s<T>) -> () uses [] panics never impls core.ops.Drop\n%s\nend %s.drop"
                         % (p("G"), p("G"), p("G"), rec % "tag", p("G")))
        parts += scen
        return "\n\n".join(parts)

    def scenario(self, name):
        vs = []
        body = self.stmts(vs, "    ", 0, 0, self.r.randint(3, 9))
        body.append("    Ok(%du64)" % self.r.randint(1, 9))
        text = "\n".join(body)
        # 一度しか現れない (宣言だけの) 束縛: `let` なら文の後に `core.mem.drop(&名前)` (借りるだけ) を置いて使う
        # (`_名前` は破棄の見える値で E2056。破棄はスコープの終わりのまま)。パターンの束縛は `_` を付ける (E1020 を避ける。
        # match の腕の `_名前` は ksn fix が `_` に直す)。
        for nm in sorted(set(re.findall(r"\b%s_[a-z]+\d+\b" % self.u, text))):
            # 代入の左辺は使用に数えない
            assigns = len(re.findall(r"^\s*%s = " % nm, text, re.M))
            if len(re.findall(r"\b%s\b" % nm, text)) - assigns != 1:
                continue
            lines = text.split("\n")
            at = next((i for i, l in enumerate(lines) if re.match(r"\s*let (mut )?(%s|\(.*\b%s\b.*\)) = " % (nm, nm), l)), None)
            if at is None:
                text = re.sub(r"\b%s\b" % nm, "_" + nm, text)
                continue
            ind = lines[at][:len(lines[at]) - len(lines[at].lstrip())]
            end = at
            if lines[at].rstrip().endswith("{"):
                end = next(j for j in range(at + 1, len(lines))
                           if lines[j].startswith(ind + "}") and not lines[j].rstrip().endswith("{"))
            if not assigns:
                lines[at] = lines[at].replace("let mut %s = " % nm, "let %s = " % nm, 1)
            # shortcut: `&Result<Box<..>, AllocError>` は KIR に下ろせないので、Box の束縛だけはその場で move して捨てる
            # (スコープの終わりの破棄は試さない)。下ろせるようになれば借りる形にそろえる。
            lines.insert(end + 1, ind + ("core.mem.drop(%s)" if "Box.new(" in lines[at] else "core.mem.drop(&%s)") % nm)
            text = "\n".join(lines)
        return "fn %s(lg: *mut u64, c: bool, k: u64) -> Result<u64, u64> uses [alloc, io.console.out] panics may\n%s\nend %s" % (
            name, text, name)


def gen(rng, uid):
    g = _Gen(rng, uid)
    scen = []
    for si in range(rng.randint(1, 3)):
        scen.append(g.scenario(g.p("s%d" % si)))
    # 履歴は main の局所 `drop_lg` (fuzz3.render が droplog の断片のために 1 度だけ作る。from_mut のピンが 2 つ以上
    # できうるパッケージは KIR に下ろせないため) に置き、そのポインタを場面関数に渡す (main の一時値も同じポインタを使う)
    lg = g.lg = "drop_lg"
    body = []
    for si in range(len(scen)):
        name = g.p("s%d" % si)
        for _ in range(rng.randint(1, 2)):
            c = rng.choice(["true", "false"])
            k = rng.randint(0, 9)
            body.append('%s("%s.s%d", %s(%s, %s, %du64))' % (g.p("showr"), uid, si, name, lg, c, k))
            body.append('%s("%s.s%d.log", %s(%s))' % (g.p("show"), uid, si, g.p("take"), lg))
    # main に直接置く一時値
    for _ in range(rng.randint(0, 2)):
        body.append(rng.choice([
            "core.mem.drop(%s.id)" % g.mk(),
            '%s("%s.mt", %s(&%s))' % (g.p("show"), uid, g.p("peek"), g.mk()),
            '%s("%s.mt", %s(%s(%s)))' % (g.p("show"), uid, g.p("eat"), g.p("pass"), g.mk()),
        ]))
        body.append('%s("%s.mt.log", %s(%s))' % (g.p("show"), uid, g.p("take"), lg))
    return {"defs": g.defs(scen), "body": body, "unsafe": True, "droplog": True}
