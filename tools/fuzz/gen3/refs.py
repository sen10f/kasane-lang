"""fuzz3 の生成器: 参照と場所 (place)。

3 段の入れ子の構造体 P { a, q: Q { b, c: R { d, e } }, n [, arr] [, dr] } を局所に作り、
入れ子の欄への代入 (a.b.c = v)、欄への &mut を局所に持っての書き込み、&mut 越しの構造体の分解と束縛越しの書き込み、
self: &mut を取り &mut 欄・Option<&T>・Option<&mut T> を返すメソッド (局所に対して / &mut 引数に対して)、
呼び出しをまたいで局所に持つ参照、&T と T の core.check.eq、参照のタプル、Vec / 配列の get_mut、
mem.swap / mem.replace、&mut 越しの Drop 付きの欄の置き換え (Drop の順を、値に持たせた生のポインタ (main の局所を
指す fuzz3 の drop_lg) に unsafe で記録。Drop は `uses [] panics never` で固定) を乱択で組み合わせる。
各段の後で全欄を 1 行に出力し、意味の違いが stdout に出るようにする。
型名は UpperCamelCase が要るので t.<UID>P の形 (uid の先頭を大文字に)、関数・局所は <uid>_ で始める。
"""

# 既知の不具合を避ける: 木走査は Copy の構造体の欄への self 越しの書き込み (self.q.b = v) を落とす
AVOID_KNOWN = True

INTS = ["u8", "u16", "u32", "u64", "i32", "i64"]
BITS = {"u8": 8, "u16": 16, "u32": 32, "u64": 64, "i32": 32, "i64": 64}


class Ctx:
    def __init__(self, rng, uid):
        self.r = rng
        self.u = uid
        self.T = "t." + uid[0].upper() + uid[1:]  # 型名の前置き (t.A3)
        self.n = 0
        self.defs = []
        self.body = []
        self.have = set()

    def fresh(self, p):
        self.n += 1
        return "%s_%s%d" % (self.u, p, self.n)

    def fn(self, name):
        return "t.%s_%s" % (self.u, name)

    def once(self, key, text):
        if key not in self.have:
            self.have.add(key)
            self.defs.append(text)

    # ---- 値 ----
    def lit(self, ty, nonzero=False):
        r = self.r
        b = BITS[ty]
        signed = ty[0] == "i"
        hi = (1 << (b - 1)) - 1 if signed else (1 << b) - 1
        c = r.random()
        if c < 0.6:
            v = r.randint(0, 20)
        elif c < 0.8:
            v = hi - r.randint(0, 3)
        else:
            v = r.randint(0, min(hi, 100000))
        if signed and r.random() < 0.35:
            v = -v
        if nonzero and v in (0, 1):  # ksn fix が r.wrapping_add(0) / r.wrapping_mul(1) を r に縮めて * を落とすため
            v = 2
        s = "%d" % abs(v)
        if len(s) >= 5:  # 5 桁以上は 3 桁ごとに _ (正規形)
            s = "{:,}".format(abs(v)).replace(",", "_")
        return ("-" if v < 0 else "") + s + ty

    def upd(self, ty, val, recv, others=()):
        """場所の新しい値の式。val は演算子で読む形 (*r)、recv はメソッドの受け手の形 (r)。"""
        r = self.r
        c = r.randrange(6 if others else 5)
        if c == 0:
            return self.lit(ty)
        if c == 1:
            return "%s.wrapping_add(%s)" % (recv, self.lit(ty, nonzero=True))
        if c == 2:
            return "%s.wrapping_mul(%s)" % (recv, self.lit(ty, nonzero=True))
        if c == 3:
            return "%s ^ %s" % (val, self.lit(ty))
        if c == 4:
            return "%s.wrapping_sub(%s)" % (recv, self.lit(ty, nonzero=True))
        return "%s.wrapping_add(%s)" % (recv, r.choice(others))

    def conv(self, ty, e):
        if ty[0] == "u":
            return ("pu", e if ty == "u64" else "u64.from_%s(%s)" % (ty, e))
        return ("pi", e if ty == "i64" else "i64.from_%s(%s)" % (ty, e))

    def pr(self, tag, ty, e):
        k, x = self.conv(ty, e)
        return '%s("%s", %s)' % (self.fn(k), tag, x)


def setup(c):
    r = c.r
    T = c.T
    c.ty = {k: r.choice(INTS) for k in "abden"}
    c.arr = r.choice([0, 0, 2, 3, 4])
    c.drop = r.random() < 0.35
    c.direct = r.random() < 0.3  # 欄を main で直接読むだけにする (&p を作らない)
    td = c.ty
    c.copy = r.random() < 0.6  # Copy のときだけ欄の写しを取る (木走査の self.q.b への書き込みが消える不具合に当たる)
    c.der = "Debug, Clone, Copy, PartialEq" if c.copy else "Debug, PartialEq"
    # 全葉 (経路, 型)。arr と dr は別扱い
    c.leaves = [("a", td["a"]), ("q.b", td["b"]), ("q.c.d", td["d"]), ("q.c.e", td["e"]), ("n", td["n"])]
    c.defs.append("fn %s(tag: &str, v: u64) -> () uses [] panics never\n"
                  "    let mut s = std.string.String.new()\n"
                  "    core.mem.drop(s.push_str(tag))\n"
                  '    core.mem.drop(s.push_str("="))\n'
                  "    core.mem.drop(s.push_u64(v))\n"
                  "    core.mem.drop(std.io.print_line(s.as_str()))\n"
                  "end %s" % (c.fn("pu"), c.fn("pu")))
    c.defs.append("fn %s(tag: &str, v: i64) -> () uses [] panics never\n"
                  "    let mut s = std.string.String.new()\n"
                  "    core.mem.drop(s.push_str(tag))\n"
                  '    core.mem.drop(s.push_str("="))\n'
                  "    core.mem.drop(s.push_i64(v))\n"
                  "    core.mem.drop(std.io.print_line(s.as_str()))\n"
                  "end %s" % (c.fn("pi"), c.fn("pi")))
    c.defs.append("type %sR derive [%s]\n    d: %s\n    e: %s\nend %sR"
                  % (T, c.der, td["d"], td["e"], T))
    c.defs.append("type %sQ derive [%s]\n    b: %s\n    c: %sR\nend %sQ"
                  % (T, c.der, td["b"], T, T))
    pf = "    a: %s\n    q: %sQ\n    n: %s\n" % (td["a"], T, td["n"])
    if c.arr:
        pf += "    arr: [u32; %d]\n" % c.arr
    if c.drop:
        pf += "    dr: %sD\n" % T
        c.defs.append("type %sD\n    id: u64\n    log: *mut u64\nend %sD" % (T, T))
        c.defs.append("fn %s(log: *mut u64, id: u64) -> () uses [] panics never\n"
                      "    unsafe \"drop\" \"append to the drop log owned by main\" {\n"
                      "        let old = core.ptr.read(core.ptr.as_const(log))\n"
                      "        core.ptr.write(log, old.wrapping_mul(10u64).wrapping_add(id))\n"
                      "    }\nend %s" % (c.fn("note"), c.fn("note")))
        c.defs.append("impl core.ops.Drop for %sD\n"
                      "fn %sD.drop(self: &mut %sD) -> () uses [] panics never impls core.ops.Drop\n"
                      "    %s(self.log, self.id)\n"
                      "end %sD.drop" % (T, T, T, c.fn("note"), T))
        c.defs.append("fn %s(tag: &str, log: *mut u64) -> () uses [] panics never\n"
                      "    let v = unsafe \"drop\" \"read and reset the drop log owned by main\" {\n"
                      "        let v = core.ptr.read(core.ptr.as_const(log))\n"
                      "        core.ptr.write(log, 0u64)\n        v\n    }\n"
                      "    %s(tag, v)\n"
                      "end %s" % (c.fn("log"), c.fn("pu"), c.fn("log")))
        c.defs.append("fn %s(log: *mut u64, id: u64) -> %sD uses [] panics never\n    %sD {\n        id: id\n        log: log\n    }\nend %s"
                      % (c.fn("mkd"), T, T, c.fn("mkd")))
    c.defs.append("type %sP\n%send %sP" % (T, pf, T))
    # mk
    params = "a: %s, b: %s, d: %s, e: %s, n: %s" % (td["a"], td["b"], td["d"], td["e"], td["n"])
    lit = ("        a: a\n        q: %sQ {\n            b: b\n            c: %sR {\n                d: d\n"
           "                e: e\n            }\n        }\n        n: n\n" % (T, T))
    if c.arr:
        lit += "        arr: [0u32; %d]\n" % c.arr
    if c.drop:
        params += ", id: u64, log: *mut u64"
        lit += "        dr: %s(log, id)\n" % c.fn("mkd")
    c.defs.append("fn %s(%s) -> %sP uses [] panics never\n    %sP {\n%s    }\nend %s"
                  % (c.fn("mk"), params, T, T, lit, c.fn("mk")))
    # dump: 全欄を 1 行に
    lines = ["    let mut s = std.string.String.new()", "    core.mem.drop(s.push_str(tag))"]
    for path, ty in c.leaves:
        k, x = c.conv(ty, "p." + path)
        lines.append('    core.mem.drop(s.push_str(" %s="))' % path)
        lines.append("    core.mem.drop(s.push_%s(%s))" % ("u64" if k == "pu" else "i64", x))
    if c.arr:
        for i in range(c.arr):
            lines.append('    core.mem.drop(s.push_str(" "))')
            lines.append("    core.mem.drop(s.push_u64(u64.from_u32(p.arr[%dusize])))" % i)
    if c.drop:
        lines.append('    core.mem.drop(s.push_str(" dr="))')
        lines.append("    core.mem.drop(s.push_u64(p.dr.id))")
    lines.append("    core.mem.drop(std.io.print_line(s.as_str()))")
    # 配列の欄は添字で読む (panics may)。get は VM が &P 越しに下ろせない
    c.defs.append("fn %s(tag: &str, p: &%sP) -> () uses [] panics %s\n%s\nend %s"
                  % (c.fn("dump"), T, "may" if c.arr else "never", "\n".join(lines), c.fn("dump")))
    c.p = c.u + "_p"
    c.next_id = 1
    c.body.append("let mut %s = %s" % (c.p, mk_call(c)))


def mk_call(c):
    td = c.ty
    args =[c.lit(td[k]) for k in "abden"]
    if c.drop:
        args += ["%du64" % c.next_id, "drop_lg"]
        c.next_id = c.next_id % 9 + 1
    return "%s(%s)" % (c.fn("mk"), ", ".join(args))


def dump(c, tag):
    # 局所の欄を main で直接読む形も混ぜる。direct のときは &p を一度も作らない
    # (&p を渡すと局所が記憶域に置かれ、メソッドの返す参照越しの書き込みを VM が見失う不具合が隠れる)
    k = len(c.leaves) if c.direct else c.r.randint(0, 2)
    for path, ty in c.r.sample(c.leaves, k):
        c.body.append(c.pr("%s.%s" % (tag, path), ty, "%s.%s" % (c.p, path)))
    if not c.direct:
        c.body.append('%s("%s", &%s)' % (c.fn("dump"), tag, c.p))


def same_ty(c, ty, root, but):
    return [root + p for p, t in c.leaves if t == ty and p != but]


# ---- 機能 ----

def f_nested(c):
    """局所の入れ子の欄への代入。"""
    for _ in range(c.r.randint(1, 4)):
        path, ty = c.r.choice(c.leaves)
        pl = "%s.%s" % (c.p, path)
        c.body.append("%s = %s" % (pl, c.upd(ty, pl, pl, same_ty(c, ty, c.p + ".", path))))
    if c.arr and c.r.random() < 0.6:
        i = c.r.randrange(c.arr)
        c.body.append("%s.arr[%dusize] = %s.arr[%dusize].wrapping_add(%s)" % (c.p, i, c.p, i, c.lit("u32")))
    dump(c, "nest")


def f_fieldref(c):
    """欄・入れ子の構造体への &mut を局所に持って書く。"""
    r = c.fresh("r")
    k = c.r.randrange(3)
    if k == 0:
        path, ty = c.r.choice(c.leaves)
        c.body.append("let %s = &mut %s.%s" % (r, c.p, path))
        for _ in range(c.r.randint(1, 3)):
            c.body.append("*%s = %s" % (r, c.upd(ty, "*" + r, r)))
        c.body.append(c.pr(r, ty, "*" + r))
    else:
        base = "q" if k == 1 else "q.c"
        c.body.append("let mut %s = &mut %s.%s" % (r, c.p, base))
        subs = [(p[len(base) + 1:], t) for p, t in c.leaves if p.startswith(base + ".")]
        for _ in range(c.r.randint(1, 3)):
            sp, ty = c.r.choice(subs)
            pl = "%s.%s" % (r, sp)
            c.body.append("%s = %s" % (pl, c.upd(ty, pl, pl)))
    dump(c, "fref")


def f_destructure(c):
    """&mut 越しに構造体を分解し、束縛越しに書く (let か match)。"""
    T = c.T
    name = c.fresh("de")
    lvl = c.r.randrange(3)
    if lvl == 0:
        sty, arg = T + "P", "&mut " + c.p
        fields = [("a", c.ty["a"]), ("q", "Q"), ("n", c.ty["n"])]
        if c.arr:
            fields.append(("arr", "ARR"))
        if c.drop:
            fields.append(("dr", "D"))
    elif lvl == 1:
        sty, arg = T + "Q", "&mut %s.q" % c.p
        fields = [("b", c.ty["b"]), ("c", "R")]
    else:
        sty, arg = T + "R", "&mut %s.q.c" % c.p
        fields = [("d", c.ty["d"]), ("e", c.ty["e"])]
    kty = c.r.choice([t for _, t in fields if t in INTS])
    pat = ["%s {" % sty]
    stmts = []
    used_k = False
    for f, t in fields:
        b = "p" + f
        use = c.r.random() < 0.75
        if f == "arr" and use and c.r.random() < 0.7:  # 配列の get_mut は VM が下ろせないので控えめに
            stmts.append("*%s = [%s; %d]" % (b, c.lit("u32"), c.arr))
        elif f == "arr" and use:
            stmts.append("if let Some(x) = %s.get_mut(%dusize) {" % (b, c.r.randrange(c.arr + 1)))
            stmts.append("    *x = x.wrapping_add(%s)" % c.lit("u32", nonzero=True))
            stmts.append("}")
        elif f == "dr" and use:
            stmts.append("*%s = %s(%s.log, %du64)" % (b, c.fn("mkd"), b, c.next_id))
            c.next_id = c.next_id % 9 + 1
        elif t == "Q" and use:
            stmts.append("%s(%s, %s)" % (need_setq(c), b, c.lit(c.ty["b"])))
        elif t == "R" and use:
            stmts.append("%s(%s, %s)" % (need_setr(c), b, c.lit(c.ty["e"])))
        elif t in INTS and use:
            if t == kty and not used_k:
                used_k = True
                stmts.append("*%s = %s.wrapping_add(k)" % (b, b))
            else:
                stmts.append("*%s = %s" % (b, c.upd(t, "*" + b, b)))
        else:
            b = "_" + b
        pat.append("    %s: %s" % (f, b))
    pat.append("}")
    if not used_k:
        stmts.append("core.mem.drop(k)")
    if c.r.random() < 0.5:
        lines = ["    let " + pat[0]] + ["    " + l for l in pat[1:-1]] + ["    } = p"]
        lines += ["    " + s for s in stmts]
    else:
        lines = ["    match p {", "        " + pat[0]] + ["        " + l for l in pat[1:-1]]
        lines += ["        } => {"] + ["            " + s for s in stmts] + ["        }", "    }"]
    c.defs.append("fn %s(p: &mut %s, k: %s) -> () uses [] panics never\n%s\nend %s"
                  % (c.fn(name[len(c.u) + 1:]), sty, kty, "\n".join(lines), c.fn(name[len(c.u) + 1:])))
    c.destr = getattr(c, "destr", []) + [(name[len(c.u) + 1:], lvl, kty)]
    c.body.append("%s(%s, %s)" % (c.fn(name[len(c.u) + 1:]), arg, c.lit(kty)))
    if c.drop and lvl == 0:
        c.body.append('%s("dlog", drop_lg)' % c.fn("log"))
    dump(c, "destr")


def need_setq(c):
    c.once("setq", "fn %s(q: &mut %sQ, v: %s) -> () uses [] panics never\n    q.b = q.b.wrapping_add(v)\n"
           "    q.c.d = %s\nend %s" % (c.fn("setq"), c.T, c.ty["b"], c.upd(c.ty["d"], "q.c.d", "q.c.d"), c.fn("setq")))
    return c.fn("setq")


def need_setr(c):
    c.once("setr", "fn %s(r: &mut %sR, v: %s) -> () uses [] panics never\n    r.e = r.e ^ v\n"
           "    r.d = %s\nend %s" % (c.fn("setr"), c.T, c.ty["e"], c.upd(c.ty["d"], "r.d", "r.d"), c.fn("setr")))
    return c.fn("setr")


def need_methods(c):
    T = c.T
    c.once("qm", "fn %sP.qm(self: &mut %sP) -> &mut %sQ uses [] panics never\n    &mut self.q\nend %sP.qm"
           % (T, T, T, T))
    c.once("cm", "fn %sQ.cm(self: &mut %sQ) -> &mut %sR uses [] panics never\n    &mut self.c\nend %sQ.cm"
           % (T, T, T, T))
    c.once("dm", "fn %sR.dm(self: &mut %sR) -> &mut %s uses [] panics never\n    &mut self.d\nend %sR.dm"
           % (T, T, c.ty["d"], T))
    if "bump" not in c.have:
        ta, tb = c.ty["a"], c.ty["b"]
        st = ["    self.a = %s" % c.upd(ta, "self.a", "self.a")]
        if not (AVOID_KNOWN and c.copy):
            st.append("    self.q.b = self.q.b.wrapping_add(%s)" % c.lit(tb))
        if ta == tb and not (AVOID_KNOWN and c.copy):
            st.append("    self.q.b = self.q.b ^ k")
        else:
            st.append("    self.a = self.a.wrapping_add(k)")
        c.r.shuffle(st)
        c.once("bump", "fn %sP.bump(self: &mut %sP, k: %s) -> () uses [] panics never\n%s\nend %sP.bump"
               % (T, T, ta, "\n".join(st), T))
    c.once("sum", "fn %sQ.sum(self: &%sQ) -> u64 uses [] panics never\n    let x = %s\n    let y = %s\n"
           "    x ^ y ^ %s\nend %sQ.sum"
           % (T, T, cu(c.ty["b"], "self.b"), cu(c.ty["d"], "self.c.d"), cu(c.ty["e"], "self.c.e"), T))


def cu(ty, e):
    """どの整数でも u64 へ (符号つきは立っているビットの数と先頭の 0 の数から。符号なしへの変換が無いため)。"""
    if ty == "u64":
        return e
    if ty[0] == "u":
        return "u64.from_%s(%s)" % (ty, e)
    return "u64.from_u32(%s.count_ones()).wrapping_mul(131u64).wrapping_add(u64.from_u32(%s.leading_zeros()))" % (e, e)


def f_methods(c):
    """self: &mut を取り &mut 欄を返すメソッドを局所に対して呼ぶ。"""
    need_methods(c)
    p = c.p
    for _ in range(c.r.randint(1, 3)):
        k = c.r.choice([0, 1, 1, 2, 3, 3, 4, 4])  # 0 と 2 (呼び出しの結果への代入) は VM・ネイティブが下ろせない
        if k == 0:
            c.body.append("%s.qm().cm().d = %s" % (p, c.lit(c.ty["d"])))
        elif k == 1:
            r = c.fresh("m")
            c.body.append("let mut %s = %s.qm().cm()" % (r, p))
            c.body.append("%s.e = %s" % (r, c.upd(c.ty["e"], r + ".e", r + ".e")))
            c.body.append("%s.d = %s" % (r, c.upd(c.ty["d"], r + ".d", r + ".d")))
        elif k == 2:
            c.body.append("*%s.qm().cm().dm() = %s" % (p, c.lit(c.ty["d"])))
        elif k == 3:
            c.body.append("%s.bump(%s)" % (p, c.lit(c.ty["a"])))
        else:
            r = c.fresh("m")
            c.body.append("let mut %s = %s.qm()" % (r, p))
            c.body.append("%s.b = %s" % (r, c.upd(c.ty["b"], r + ".b", r + ".b")))
            c.body.append('%s("sum", %s.sum())' % (c.fn("pu"), r))
    c.body.append('%s("qsum", %s.q.sum())' % (c.fn("pu"), p))
    dump(c, "meth")


def f_optref(c):
    """Option<&T> / Option<&mut T> を返すメソッド。"""
    T = c.T
    ty = c.r.choice([t for _, t in c.leaves])
    mut = c.r.random() < 0.5
    paths = [p for p, t in c.leaves if t == ty and not (AVOID_KNOWN and c.copy and mut and "." in p)]
    if not paths:
        mut = False
        paths = [p for p, t in c.leaves if t == ty]
    c.r.shuffle(paths)
    nm = c.fresh("pk")[len(c.u) + 1:]
    rs = "&mut " if mut else "&"
    lines = []
    for i, path in enumerate(paths):
        lines += ["    if i == %du32 {" % i, "        return Some(%sself.%s)" % (rs, path), "    }"]
    lines.append("    None")
    c.defs.append("fn %sP.%s(self: %s%sP, i: u32) -> Option<%s%s> uses [] panics never\n%s\nend %sP.%s"
                  % (T, nm, rs, T, rs, ty, "\n".join(lines), T, nm))
    sh = c.fresh("so")[len(c.u) + 1:]
    k, x = c.conv(ty, "*x")
    if mut:
        c.defs.append("fn %s(o: Option<&mut %s>, v: %s) -> () uses [] panics never\n"
                      "    if let Some(x) = o {\n        *x = x.wrapping_add(v)\n"
                      '        %s("set", %s)\n    } else {\n        %s("none", 0u64)\n    }\nend %s'
                      % (c.fn(sh), ty, ty, c.fn(k), x, c.fn("pu"), c.fn(sh)))
    else:
        c.defs.append("fn %s(o: Option<&%s>) -> () uses [] panics never\n    match o {\n"
                      '        Some(x) => %s("got", %s)\n        None => %s("none", 0u64)\n    }\nend %s'
                      % (c.fn(sh), ty, c.fn(k), x, c.fn("pu"), c.fn(sh)))
    for _ in range(c.r.randint(1, 3)):
        i = c.r.randrange(len(paths) + 1)
        if mut:
            c.body.append("%s(%s.%s(%du32), %s)" % (c.fn(sh), c.p, nm, i, c.lit(ty)))
        elif c.r.random() < 0.5:
            o = c.fresh("o")
            c.body.append("let %s = %s.%s(%du32)" % (o, c.p, nm, i))
            c.body.append("%s(%s)" % (c.fn(sh), o))
            c.body.append("core.check.eq(%s.is_some(), %s)" % (o, "true" if i < len(paths) else "false"))
        else:
            c.body.append("%s(%s.%s(%du32))" % (c.fn(sh), c.p, nm, i))
    dump(c, "opt")


def f_viaparam(c):
    """&mut 引数に対してメソッド・入れ子の代入・ほかの関数への再借用。"""
    need_methods(c)
    T = c.T
    nm = c.fresh("via")[len(c.u) + 1:]
    ta = c.ty["a"]
    st = []
    for _ in range(c.r.randint(2, 4)):
        k = c.r.choice([0, 0, 1, 1, 2, 3, 4, 4, 5, 6, 6])  # 2 と 5 (呼び出しの結果への代入) は VM・ネイティブが下ろせない
        if k == 0:
            st.append("p.bump(k)")
        elif k == 1:
            st.append("p.q.c.d = %s" % c.upd(c.ty["d"], "p.q.c.d", "p.q.c.d"))
        elif k == 2:
            st.append("p.qm().b = %s" % c.lit(c.ty["b"]))
        elif k == 6:
            r = c.fresh("m")
            st.append("let mut %s = p.qm().cm()" % r)
            st.append("%s.e = %s" % (r, c.upd(c.ty["e"], r + ".e", r + ".e")))
        elif k == 3:
            st.append('%s("in", p)' % c.fn("dump"))
        elif k == 4 and getattr(c, "destr", None):
            dn, lvl, kty = c.r.choice(c.destr)
            a = ["p", "&mut p.q", "&mut p.q.c"][lvl]
            st.append("%s(%s, %s)" % (c.fn(dn), a, c.lit(kty)))
        else:
            st.append("*p.qm().cm().dm() = %s" % c.lit(c.ty["d"]))
    if not any("k)" in s for s in st):
        st.append("p.a = k")
    c.defs.append("fn %s(p: &mut %sP, k: %s) -> () uses [] panics never\n%s\nend %s"
                  % (c.fn(nm), T, ta, "\n".join("    " + s for s in st), c.fn(nm)))
    c.body.append("%s(&mut %s, %s)" % (c.fn(nm), c.p, c.lit(ta)))
    if c.r.random() < 0.4:
        r = c.fresh("pp")
        c.body.append("let %s = &mut %s" % (r, c.p))
        c.body.append("%s(%s, %s)" % (c.fn(nm), r, c.lit(ta)))
        c.body.append("%s(%s, %s)" % (c.fn(nm), r, c.lit(ta)))
    if c.drop and any("de" in s for s in st):
        c.body.append('%s("vlog", drop_lg)' % c.fn("log"))
    dump(c, "via")


def f_across(c):
    """呼び出しをまたいで局所に持つ参照 (共有 / 可変 / 関数が返す参照)。"""
    T = c.T
    k = c.r.randrange(3)
    if k == 0:
        c.once("qshow", "fn %s(q: &%sQ) -> () uses [] panics never\n    %s\nend %s"
               % (c.fn("qshow"), T, c.pr("qb", c.ty["b"], "q.b"), c.fn("qshow")))
        s = c.fresh("s")
        c.body.append("let %s = &%s.q" % (s, c.p))
        c.body.append("%s(%s)" % (c.fn("qshow"), s))
        c.body.append('%s("mid", &%s)' % (c.fn("dump"), c.p))
        c.body.append("%s(%s)" % (c.fn("qshow"), s))
        c.body.append(c.pr("sd", c.ty["d"], s + ".c.d"))
    elif k == 1:
        td, te = c.ty["d"], c.ty["e"]
        c.once("rbump", "fn %s(r: &mut %sR, k: %s) -> () uses [] panics never\n"
               "    r.d = r.d.wrapping_add(k)\n    r.e = %s\nend %s"
               % (c.fn("rbump"), T, td, c.upd(te, "r.e", "r.e"), c.fn("rbump")))
        m = c.fresh("mr")
        c.body.append("let mut %s = &mut %s.q.c" % (m, c.p))
        for _ in range(c.r.randint(1, 3)):
            c.body.append("%s(%s, %s)" % (c.fn("rbump"), m, c.lit(td)))
        c.body.append(c.pr(m, td, m + ".d"))
        c.body.append("%s.e = %s" % (m, c.upd(te, m + ".e", m + ".e")))
    else:
        path, ty = c.r.choice(c.leaves)
        nm = c.fresh("deep")[len(c.u) + 1:]
        c.defs.append("fn %s(p: &mut %sP) -> &mut %s uses [] panics never\n    &mut p.%s\nend %s"
                      % (c.fn(nm), T, ty, path, c.fn(nm)))
        r = c.fresh("dr")
        c.body.append("let %s = %s(&mut %s)" % (r, c.fn(nm), c.p))
        c.body.append("*%s = %s" % (r, c.upd(ty, "*" + r, r)))
        c.body.append(c.pr(r, ty, "*" + r))
    dump(c, "acr")


def f_eq(c):
    """core.check.eq を &T と T で。値の写し (Copy) と元の食い違いも見る。"""
    path, ty = c.r.choice(c.leaves)
    s = c.fresh("e")
    v = c.fresh("w")
    # 同じ場所の借用を 2 つ渡すと検査器が E3010 を出す (偽陽性) ので、片方は写しにする
    c.body.append("let %s = %s.%s" % (v, c.p, path))
    c.body.append("let %s = &%s.%s" % (s, c.p, path))
    c.body.append(c.r.choice(["core.check.eq(*%s, %s)" % (s, v), "core.check.eq(%s, &%s)" % (s, v),
                              "core.check.eq(*%s, %s.%s)" % (s, c.p, path)]))
    cp = c.fresh("cp")
    if c.copy and c.r.random() < 0.3:  # 構造体どうしの eq はネイティブに下ろせない (E9040) ので控えめに
        c.body.append("let %s = %s.q.c" % (cp, c.p))
        c.body.append("core.check.eq(%s, %s.q.c)" % (cp, c.p))
        c.body.append("core.check.eq(&%s, &%s.q.c)" % (cp, c.p))
        c.body.append("%s.q.c.d = %s.q.c.d.wrapping_add(%s)" % (c.p, c.p, c.lit(c.ty["d"], nonzero=True)))
        c.body.append("core.check.eq(%s == %s.q.c, false)" % (cp, c.p))
        c.body.append(c.pr("cpd", c.ty["d"], cp + ".d"))
    else:
        c.body.append("let %s = %s.%s" % (cp, c.p, path))
        c.body.append("core.check.eq(&%s, &%s.%s)" % (cp, c.p, path))
        c.body.append("%s.%s = %s.%s ^ %s" % (c.p, path, c.p, path, c.lit(ty, nonzero=True)))
        c.body.append("core.check.eq(%s != %s.%s, true)" % (cp, c.p, path))
        c.body.append(c.pr("cp", ty, cp))
    dump(c, "eq")


def pair(c):
    """先頭の欄が違う 2 つの葉。q.b と q.c.d のような兄弟を同時に &mut で借りると KIR の検査が E3010 を出す (偽陽性)。"""
    while True:
        (p1, t1), (p2, t2) = c.r.sample(c.leaves, 2)
        if p1.split(".")[0] != p2.split(".")[0]:
            return (p1, t1), (p2, t2)


def f_tuple(c):
    """参照のタプル・mem.swap / mem.replace。"""
    k = c.r.randrange(4)
    if k == 0:
        (p1, t1), (p2, t2) = pair(c)
        a, b = c.fresh("ta"), c.fresh("tb")
        c.body.append("let (%s, %s) = (&mut %s.%s, &mut %s.%s)" % (a, b, c.p, p1, c.p, p2))
        c.body.append("*%s = %s" % (a, c.upd(t1, "*" + a, a)))
        c.body.append("*%s = %s" % (b, c.upd(t2, "*" + b, b)))
    elif k == 1:
        (p1, t1), (p2, t2) = pair(c)
        nm = c.fresh("two")[len(c.u) + 1:]
        st = ["    let (x, y) = t", "    *x = %s" % c.upd(t1, "*x", "x")]
        if t1 == t2:
            st.append("    *y = y.wrapping_add(*x)")
        else:
            st.append("    *y = %s" % c.upd(t2, "*y", "y"))
        c.defs.append("fn %s(t: (&mut %s, &mut %s)) -> () uses [] panics never\n%s\nend %s"
                      % (c.fn(nm), t1, t2, "\n".join(st), c.fn(nm)))
        c.body.append("%s((&mut %s.%s, &mut %s.%s))" % (c.fn(nm), c.p, p1, c.p, p2))
    elif k == 2:
        path, ty = c.r.choice(c.leaves)
        x = c.fresh("x")
        c.body.append("let mut %s = %s" % (x, c.lit(ty)))
        c.body.append("core.mem.swap(&mut %s.%s, &mut %s)" % (c.p, path, x))
        c.body.append(c.pr(x, ty, x))
        t = c.fresh("tp")
        c.body.append("let %s = (&%s, %s.%s)" % (t, x, c.p, path))
        c.body.append("let (%sx, %sy) = %s" % (t, t, t))
        c.body.append("core.check.eq(*%sx, %s)" % (t, x))
        c.body.append(c.pr(t, ty, "%sy" % t))
    else:
        path, ty = c.r.choice(c.leaves)
        o = c.fresh("old")
        c.body.append("let %s = core.mem.replace(&mut %s.%s, %s)" % (o, c.p, path, c.lit(ty)))
        c.body.append(c.pr(o, ty, o))
        if c.drop:
            c.body.append("core.mem.drop(core.mem.replace(&mut %s.dr, %s(drop_lg, %du64)))" % (c.p, c.fn("mkd"), c.next_id))
            c.next_id = c.next_id % 9 + 1
            c.body.append('%s("rlog", drop_lg)' % c.fn("log"))
    dump(c, "tup")


def f_getmut(c):
    """Vec<P> / 配列の欄の get_mut と get。"""
    T = c.T
    if c.arr and c.r.random() < 0.3:  # 配列の get_mut は VM が下ろせない
        nm = c.fresh("aset")[len(c.u) + 1:]
        c.defs.append("fn %s(p: &mut %sP, i: usize, v: u32) -> () uses [] panics never\n"
                      "    match p.arr.get_mut(i) {\n        Some(x) => {\n"
                      "            *x = x.wrapping_mul(3u32).wrapping_add(v)\n        }\n"
                      '        None => %s("aoob", u64.from_usize(i))\n    }\nend %s'
                      % (c.fn(nm), T, c.fn("pu"), c.fn(nm)))
        for _ in range(c.r.randint(1, 3)):
            c.body.append("%s(&mut %s, %dusize, %s)" % (c.fn(nm), c.p, c.r.randrange(c.arr + 2), c.lit("u32")))
        dump(c, "arr")
        return
    v = c.fresh("v")
    c.body.append("let mut %s: std.vec.Vec<%sP> = std.vec.Vec.new()" % (v, T))
    cnt = c.r.randint(1, 3)
    for _ in range(cnt):
        c.body.append("core.mem.drop(%s.push(%s))" % (v, mk_call(c)))
    nm = c.fresh("vset")[len(c.u) + 1:]
    tb = c.ty["b"]
    body2 = ["            e.q.b = %s" % c.upd(tb, "e.q.b", "e.q.b"),
             "            e.q.c.e = %s" % c.upd(c.ty["e"], "e.q.c.e", "e.q.c.e")]
    if c.drop and c.r.random() < 0.5:
        body2.append("            e.dr = %s(e.dr.log, %du64)" % (c.fn("mkd"), c.next_id))
        c.next_id = c.next_id % 9 + 1
    c.defs.append("fn %s(v: &mut std.vec.Vec<%sP>, i: usize) -> () uses [] panics never\n"
                  "    match v.as_mut_slice().get_mut(i) {\n        Some(e) => {\n%s\n        }\n"
                  '        None => %s("voob", u64.from_usize(i))\n    }\nend %s'
                  % (c.fn(nm), T, "\n".join(body2), c.fn("pu"), c.fn(nm)))
    c.once("vdump", "fn %s(v: &std.vec.Vec<%sP>) -> () uses [] panics never\n"
           "    for i in core.iter.range(0usize, v.len()) {\n"
           "        match v.as_slice().get(i) {\n"
           '            Some(e) => %s("ve", e)\n'
           '            None => %s("gone", 0u64)\n        }\n    }\nend %s'
           % (c.fn("vdump"), T, c.fn("dump"), c.fn("pu"), c.fn("vdump")))
    for _ in range(c.r.randint(1, 3)):
        c.body.append("%s(&mut %s, %dusize)" % (c.fn(nm), v, c.r.randrange(cnt + 1)))
    if c.drop:
        c.body.append('%s("vglog", drop_lg)' % c.fn("log"))
    c.body.append("%s(&%s)" % (c.fn("vdump"), v))
    if c.drop:
        c.body.append("core.mem.drop(%s)" % v)
        c.body.append('%s("vdrop", drop_lg)' % c.fn("log"))


def f_drop(c):
    """&mut 越しに Drop 付きの欄を置き換え、古い値の破棄の順を見る。"""
    if not c.drop:
        return f_nested(c)
    p = c.p
    for _ in range(c.r.randint(1, 3)):
        k = c.r.randrange(3)
        if k == 0:
            c.body.append("%s.dr = %s(drop_lg, %du64)" % (p, c.fn("mkd"), c.next_id))
        elif k == 1:
            r = c.fresh("rd")
            c.body.append("let mut %s = &mut %s" % (r, p))
            c.body.append("%s.dr = %s(drop_lg, %du64)" % (r, c.fn("mkd"), c.next_id))
        else:
            o = c.fresh("od")
            c.body.append("let %s = core.mem.replace(&mut %s.dr, %s(drop_lg, %du64))" % (o, p, c.fn("mkd"), c.next_id))
            c.body.append('%s("od", %s.id)' % (c.fn("pu"), o))
            c.body.append("core.mem.drop(%s)" % o)
        c.next_id = c.next_id % 9 + 1
        c.body.append('%s("dlog", drop_lg)' % c.fn("log"))
    if c.r.random() < 0.4:
        c.body.append("%s = %s" % (p, mk_call(c)))
        c.body.append('%s("whole", drop_lg)' % c.fn("log"))
    dump(c, "drop")


FEATURES = [f_nested, f_fieldref, f_destructure, f_methods, f_optref, f_viaparam, f_across, f_eq,
            f_tuple, f_getmut, f_drop]
# 局所 p 全体の参照 (&p / &mut p) を明示的に作らない機能 (direct のとき用)
DIRECT = [f_nested, f_fieldref, f_methods, f_optref, f_optref, f_optref, f_eq, f_tuple]


def gen(rng, uid):
    c = Ctx(rng, uid)
    setup(c)
    for f in [rng.choice(DIRECT if c.direct else FEATURES) for _ in range(rng.randint(2, 5))]:
        f(c)
    if c.drop:
        c.body.append("core.mem.drop(%s)" % c.p)
        c.body.append('%s("end", drop_lg)' % c.fn("log"))
    return {"defs": "\n\n".join(c.defs), "body": c.body, "unsafe": c.drop, "droplog": c.drop}


if __name__ == "__main__":  # 自己検査: 生成が例外なく回り、名前が uid で始まる
    import random
    import re
    for s in range(200):
        g = gen(random.Random(s), "a%d" % s)
        for m in re.finditer(r"^(?:fn|type|static) (t\.[\w.]+)", g["defs"], re.M):
            assert m.group(1).lower().startswith("t.a%d" % s), m.group(1)
        assert all("\n" not in l for l in g["body"])
    print("ok")
