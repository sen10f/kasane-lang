"""差分ファジング第 3 版の生成器: unsafe の中の生ポインタ。

置き場 (局所の配列・Vec のスライス・局所の数・layout c の構造体・malloc の領域) を 1 つ選び、
core.ptr.from_mut / from_ref / add / read / write / cast::<T, U> / null_mut / is_null を組み合わせる。
ポインタは補助関数 (具体型の fill / sum / swap と、総称の *mut T の読み書き) にも渡す。
書き込みの後に安全な側 (a[i] / v[i]) から読み直して別名の書き込みが届くかを印字する。
まれに、ピンの幅を越える読み出し (木走査は panic、ネイティブは検査しない) と、伸びた Vec の取り直しを入れる。

VM は from_mut / from_ref のピンが 2 つ以上できうるパッケージを下ろさない (理由を出して拒む) ので、
ピンは断片あたり既定で 1 つにし、2 つ目のピンを作る形 (from_ref・構造体・Vec の取り直し) は確率を下げてある。
malloc の領域はピンにならないので VM でも走る。`gen(rng, uid)` は fuzz3.py の部品の形を返す。
"""

# (名前, バイト幅, 符号つきか)
INTS = [("u8", 1, False), ("i8", 1, True), ("u16", 2, False), ("i16", 2, True),
        ("u32", 4, False), ("i32", 4, True), ("u64", 8, False), ("i64", 8, True)]


def lit(r, t, small=False):
    name, size, signed = t
    if small:
        v = r.randint(-9, 9) if signed else r.randint(0, 9)
    elif r.random() < 0.15:  # 端の値
        lo, hi = (-(1 << (size * 8 - 1)), (1 << (size * 8 - 1)) - 1) if signed else (0, (1 << (size * 8)) - 1)
        v = r.choice([lo, hi, 0, 1])
    else:
        v = r.randint(-300, 300) if signed else r.randint(0, 600)
        lo, hi = (-(1 << (size * 8 - 1)), (1 << (size * 8 - 1)) - 1) if signed else (0, (1 << (size * 8)) - 1)
        v = max(lo, min(hi, v))
    return "%d%s" % (v, name)


def widen(t, e):
    """印字用に i64 / u64 へ広げる式。"""
    name, _, signed = t
    if name in ("i64", "u64"):
        return e
    return "%s.from_%s(%s)" % ("i64" if signed else "u64", name, e)


class G:
    def __init__(self, r, u):
        self.r = r
        self.u = u
        self.defs = []
        self.body = []
        self.n = 0
        self.helpers = set()

    def fresh(self, p):
        self.n += 1
        return "%s_%s%d" % (self.u, p, self.n)

    def emit(self, *ls):
        self.body.extend(ls)

    def pr(self, t, tag, e, ind=""):
        f = "pi" if t[2] else "pu"
        self.need(f)
        self.emit('%st.%s_%s("%s", %s)' % (ind, self.u, f, tag, widen(t, e)))

    # ---- 補助関数 (使うものだけ定義する) ----
    def need(self, h, t=None):
        key = h if t is None else "%s_%s" % (h, t[0])
        if key in self.helpers:
            return "t.%s_%s" % (self.u, key)
        self.helpers.add(key)
        u = self.u
        fn = "t.%s_%s" % (u, key)
        if h in ("pi", "pu"):
            ty, push = ("i64", "push_i64") if h == "pi" else ("u64", "push_u64")
            self.defs.append(
                "fn %s(tag: &str, x: %s) -> () uses [] panics never\n"
                "    let mut s = std.string.String.new()\n"
                "    core.mem.drop(s.push_str(tag))\n"
                "    core.mem.drop(s.push_str(\"=\"))\n"
                "    core.mem.drop(s.%s(x))\n"
                "    core.mem.drop(std.io.print_line(s.as_str()))\n"
                "end %s" % (fn, ty, push, fn))
        elif h == "pb":
            self.defs.append(
                "fn %s(tag: &str, b: bool) -> () uses [] panics never\n"
                "    core.mem.drop(std.io.print_line(tag))\n"
                "    if b {\n"
                "        core.mem.drop(std.io.print_line(\"  true\"))\n"
                "    } else {\n"
                "        core.mem.drop(std.io.print_line(\"  false\"))\n"
                "    }\n"
                "end %s" % (fn, fn))
        elif h == "rd":  # 総称の読み出し
            self.defs.append(
                "fn %s[T](p: *mut T) -> T uses [] panics never\n"
                "    unsafe \"ptr\" \"generic read\" {\n"
                "        core.ptr.read(p)\n"
                "    }\n"
                "end %s" % (fn, fn))
        elif h == "wr":  # 総称の書き込み
            self.defs.append(
                "fn %s[T](p: *mut T, x: T) -> () uses [] panics never\n"
                "    unsafe \"ptr\" \"generic write\" {\n"
                "        core.ptr.write(p, x)\n"
                "    }\n"
                "end %s" % (fn, fn))
        elif h == "xch":  # 総称の入れ替え: 古い値を返して新しい値を書く
            self.defs.append(
                "fn %s[T](p: *mut T, x: T) -> T uses [] panics never\n"
                "    unsafe \"ptr\" \"generic exchange\" {\n"
                "        let old = core.ptr.read(p)\n"
                "        core.ptr.write(p, x)\n"
                "        old\n"
                "    }\n"
                "end %s" % (fn, fn))
        elif h == "fill":  # p[i] = k * i + c (wrapping)
            ty = t[0]
            self.defs.append(
                "fn %s(p: *mut %s, n: usize, k: %s, c: %s) -> () uses [] panics never\n"
                "    let mut i = 0usize\n"
                "    let mut x = c\n"
                "    while i < n {\n"
                "        unsafe \"ptr\" \"fill\" {\n"
                "            core.ptr.write(core.ptr.add(p, i), x)\n"
                "        }\n"
                "        x = x.wrapping_add(k)\n"
                "        i = i.wrapping_add(1usize)\n"
                "    }\n"
                "end %s" % (fn, ty, ty, ty, fn))
        elif h == "sum":  # *const で受けて as_mut で読む (add_const はネイティブに下りない)
            ty = t[0]
            self.defs.append(
                "fn %s(p: *const %s, n: usize) -> %s uses [] panics never\n"
                "    let mut s = %s\n"
                "    let mut i = 0usize\n"
                "    while i < n {\n"
                "        let x = unsafe \"ptr\" \"sum\" {\n"
                "            core.ptr.read(core.ptr.add(core.ptr.as_mut(p), i))\n"
                "        }\n"
                "        s = s.wrapping_mul(3%s).wrapping_add(x)\n"
                "        i = i.wrapping_add(1usize)\n"
                "    }\n"
                "    s\n"
                "end %s" % (fn, ty, ty, "0" + ty, ty, fn))
        elif h == "swap":
            ty = t[0]
            self.defs.append(
                "fn %s(p: *mut %s, i: usize, j: usize) -> () uses [] panics never\n"
                "    unsafe \"ptr\" \"swap\" {\n"
                "        let a = core.ptr.read(core.ptr.add(p, i))\n"
                "        let b = core.ptr.read(core.ptr.add(p, j))\n"
                "        core.ptr.write(core.ptr.add(p, i), b)\n"
                "        core.ptr.write(core.ptr.add(p, j), a)\n"
                "    }\n"
                "end %s" % (fn, ty, fn))
        elif h == "rev":
            ty = t[0]
            self.defs.append(
                "fn %s(p: *mut %s, n: usize) -> () uses [] panics never\n"
                "    let mut i = 0usize\n"
                "    while i.wrapping_mul(2usize) < n {\n"
                "        let j = n.wrapping_sub(1usize).wrapping_sub(i)\n"
                "        unsafe \"ptr\" \"reverse\" {\n"
                "            let a = core.ptr.read(core.ptr.add(p, i))\n"
                "            core.ptr.write(core.ptr.add(p, i), core.ptr.read(core.ptr.add(p, j)))\n"
                "            core.ptr.write(core.ptr.add(p, j), a)\n"
                "        }\n"
                "        i = i.wrapping_add(1usize)\n"
                "    }\n"
                "end %s" % (fn, ty, fn))
        return fn


def gen(rng, uid):
    g = G(rng, uid)
    r = rng
    u = uid
    t = r.choice(INTS)
    ty = t[0]
    kind = r.choice(["arr", "arr", "vec", "scalar", "heap", "heap"])
    n = 1 if kind == "scalar" else r.randint(1, 7)
    vals = [lit(r, t) for _ in range(n)]
    p = "%s_p" % u
    buf = "%s_b" % u
    safe = None  # 安全な側から i 番目を読む式の書式
    pins = 0
    if kind == "arr":
        if r.random() < 0.2:
            g.emit("let mut %s = [%s; %d]" % (buf, vals[0], n))
            vals = [vals[0]] * n
        else:
            g.emit("let mut %s = [%s]" % (buf, ", ".join(vals)))
        g.emit('let %s: *mut %s = unsafe "ptr" "pin the array" {' % (p, ty),
               "    core.ptr.from_mut(&mut %s)" % buf, "}")
        safe = buf + "[%dusize]"
        pins = 1
    elif kind == "vec":
        g.emit("let mut %s: std.vec.Vec<%s> = std.vec.Vec.new()" % (buf, ty))
        for v in vals:
            g.emit("core.mem.drop(%s.push(%s))" % (buf, v))
        g.emit('let %s: *mut %s = unsafe "ptr" "pin the vec" {' % (p, ty),
               "    core.ptr.from_mut(%s.as_mut_slice())" % buf, "}")
        safe = buf + "[%dusize]"
        pins = 1
    elif kind == "scalar":
        g.emit("let mut %s = %s" % (buf, vals[0]))
        g.emit('let %s: *mut %s = unsafe "ptr" "pin the local" {' % (p, ty),
               "    core.ptr.from_mut(&mut %s)" % buf, "}")
        safe = buf
        pins = 1
    else:
        mal = "t.%s_malloc" % u
        g.defs.append('extern %s(n: usize) -> *mut u8 link "malloc"' % mal)
        g.defs.append('extern t.%s_free(p: *mut u8) -> () link "free"' % u)
        g.emit('let %s: *mut %s = unsafe "libc" "allocate" {' % (p, ty),
               "    core.ptr.cast::<u8, %s>(%s(%dusize))" % (ty, mal, n * t[1]), "}")
        g.emit('unsafe "ptr" "initialise" {')
        for i, v in enumerate(vals):
            g.emit("    core.ptr.write(core.ptr.add(%s, %dusize), %s)" % (p, i, v))
        g.emit("}")

    def idx():
        return r.randrange(n)

    def show_safe(i):
        if safe is None:
            return
        e = safe % i if "%d" in safe else safe
        g.pr(t, "safe%d" % i, e)

    # 書き込みが入る式: 前の値に依存させる
    def newval(i):
        k = r.random()
        old = "core.ptr.read(core.ptr.add(%s, %dusize))" % (p, i)
        if k < 0.4:
            return lit(r, t)
        if k < 0.7:
            return "%s.wrapping_add(%s)" % (old, lit(r, t, True))
        if k < 0.85:
            return "%s.wrapping_mul(%s)" % (old, lit(r, t, True))
        x = lit(r, t)
        return "%s ^ %s" % (old, x if not x.startswith("0") else "1" + t[0])  # x ^ 0 は E2062

    retyped = False  # ピンのポインタを別の型に cast した後か (以後は元のポインタを使わない)
    steps = r.randint(3, 9)
    for s in range(steps):
        k = r.random()
        if retyped:
            # 型を変えた後は安全な側から読むだけ (元のポインタの再利用は VM が拒み、木走査は幅を誤る: 既知)
            show_safe(idx())
            continue
        if k < 0.18:
            i = idx()
            g.emit('unsafe "ptr" "write" {', "    core.ptr.write(core.ptr.add(%s, %dusize), %s)" % (p, i, newval(i)), "}")
            if r.random() < 0.6:
                show_safe(i)
        elif k < 0.32:
            i = idx()
            g.emit('unsafe "ptr" "read" {')
            g.pr(t, "rd%d" % i, "core.ptr.read(core.ptr.add(%s, %dusize))" % (p, i), "    ")
            g.emit("}")
        elif k < 0.42:
            # 総称の補助関数へポインタを渡す。木走査は要素型を番地で覚えるので、ピンの先頭の番地を
            # 総称の関数に通すと以後その番地の要素型が `T` のままになり、元のポインタの add / read が panic する
            # (VM・ネイティブは走る: 既知の食い違い)。同じ食い違いばかり出ないよう、ピンでは先頭を避けることが多い
            if kind != "heap" and r.random() < 0.92:
                if n < 2:
                    continue
                i = r.randrange(1, n)
            else:
                i = idx()
            which = r.choice(["rd", "wr", "xch"])
            fn = g.need(which)
            # ピンのポインタをそのまま総称の補助関数へ渡すと、木走査は要素型が分からず panic する (既知) ので、まれに
            q = "core.ptr.add(%s, %dusize)" % (p, i) if r.random() < 0.93 else p
            j = i if q != p else 0
            g.emit('unsafe "ptr" "make the element pointer" {')
            if which == "rd":
                g.pr(t, "grd%d" % j, "%s(%s)" % (fn, q), "    ")
            elif which == "wr":
                g.emit("    %s(%s, %s)" % (fn, q, lit(r, t)))
            else:
                g.pr(t, "xch%d" % j, "%s(%s, %s)" % (fn, q, lit(r, t)), "    ")
            g.emit("}")
            if which != "rd":
                show_safe(j)
        elif k < 0.52:
            fn = g.need("fill", t)
            g.emit('unsafe "ptr" "fill through a helper" {',
                   "    %s(%s, %dusize, %s, %s)" % (fn, p, n, lit(r, t, True), lit(r, t)), "}")
            show_safe(idx())
        elif k < 0.6:
            fn = g.need("sum", t)
            m = r.randint(1, n)
            g.emit('unsafe "ptr" "sum through a helper" {')
            g.pr(t, "sum%d" % m, "%s(core.ptr.as_const(%s), %dusize)" % (fn, p, m), "    ")
            g.emit("}")
        elif k < 0.66 and n >= 2:
            i, j = idx(), idx()
            fn = g.need("swap", t)
            g.emit('unsafe "ptr" "swap through a helper" {', "    %s(%s, %dusize, %dusize)" % (fn, p, i, j), "}")
            show_safe(i)
            show_safe(j)
        elif k < 0.7 and n >= 2:
            fn = g.need("rev", t)
            g.emit('unsafe "ptr" "reverse through a helper" {', "    %s(%s, %dusize)" % (fn, p, n), "}")
            show_safe(0)
        elif k < 0.78:
            # 上限付きの while でポインタを進めながら畳み込む (main は panics may)
            acc = g.fresh("acc")
            cur = g.fresh("q")
            g.emit("let mut %s = %s" % (acc, "0" + ty), "let mut %s = 0usize" % cur)
            g.emit("while %s < %dusize {" % (cur, n),
                   '    let x = unsafe "ptr" "walk" {',
                   "        core.ptr.read(core.ptr.add(%s, %s))" % (p, cur), "    }")
            if r.random() < 0.5:
                g.emit("    if x > %s {" % lit(r, t), '        core.mem.drop(std.io.print_line("big"))', "    }")
            g.emit("    %s = %s.wrapping_mul(7%s).wrapping_add(x)" % (acc, acc, ty),
                   "    %s = %s.wrapping_add(1usize)" % (cur, cur), "}")
            g.pr(t, "walk", acc)
        elif k < 0.86 and t[1] > 1 and (kind == "heap" or r.random() < 0.3):
            # バイト列として読む・書く (リトルエンディアン)。ピンなら以後は元のポインタを使わない。
            # ピンと型を変える cast を両方持つパッケージは VM が拒むので、ピンでは控えめにする
            bp = g.fresh("bytes")
            j = r.randrange(n * t[1])
            g.emit('unsafe "ptr" "view as bytes" {',
                   "    let %s: *mut u8 = core.ptr.cast::<%s, u8>(%s)" % (bp, ty, p))
            g.pr(INTS[0], "byte%d" % j, "core.ptr.read(core.ptr.add(%s, %dusize))" % (bp, j), "    ")
            if r.random() < 0.5:
                g.emit("    core.ptr.write(core.ptr.add(%s, %dusize), %s)" % (bp, j, lit(r, INTS[0])))
            g.emit("}")
            if kind == "heap":
                g.emit('unsafe "ptr" "read back" {')
                g.pr(t, "back%d" % (j // t[1]), "core.ptr.read(core.ptr.add(%s, %dusize))" % (p, j // t[1]), "    ")
                g.emit("}")
            else:
                retyped = True
                show_safe(j // t[1])
        elif k < 0.92:
            nn = g.fresh("null")
            fn = g.need("pb")
            g.emit('unsafe "ptr" "null" {',
                   "    let %s: *mut %s = core.ptr.null_mut::<%s>()" % (nn, ty, ty),
                   '    %s("isnull", core.ptr.is_null(%s))' % (fn, nn),
                   '    %s("pnull", core.ptr.is_null(%s))' % (fn, p), "}")
        else:
            # 条件つきの unsafe (if の中) と入れ子のブロック
            i = idx()
            g.emit("if %s > %s {" % (("%s.len()" % buf) if kind == "vec" else "%dusize" % n, "%dusize" % r.randint(0, 8)),
                   '    unsafe "ptr" "nested" {',
                   "        core.ptr.write(core.ptr.add(%s, %dusize), %s)" % (p, i, lit(r, t)), "    }",
                   '    core.mem.drop(std.io.print_line("took"))', "} else {",
                   '    core.mem.drop(std.io.print_line("skipped"))', "}")
            show_safe(i)

    # 2 つ目のピン (VM は拒む) を作る形はまれに
    extra = r.random()
    if kind != "heap" and not retyped and extra < 0.12:
        # from_ref は後の書き込みも見る
        rp = g.fresh("ref")
        e0 = (buf + "[0usize]") if kind != "scalar" else buf
        g.emit('let %s: *const %s = unsafe "ptr" "const pointer" {' % (rp, ty), "    core.ptr.from_ref(&%s)" % e0, "}")
        if kind == "scalar":
            g.emit("%s = %s" % (buf, lit(r, t)))
        else:
            g.emit("%s[0usize] = %s" % (buf, lit(r, t)))
        g.emit('unsafe "ptr" "read through const" {')
        g.pr(t, "cref", "core.ptr.read(core.ptr.as_mut(%s))" % rp, "    ")
        g.emit("}")
    elif kind == "vec" and extra < 0.3:
        # 伸びた Vec を取り直す (古いポインタは使わない)
        m = r.randint(1, 9)
        for _ in range(m):
            g.emit("core.mem.drop(%s.push(%s))" % (buf, lit(r, t)))
        p2 = g.fresh("p")
        g.emit('let %s: *mut %s = unsafe "ptr" "re-pin the grown vec" {' % (p2, ty),
               "    core.ptr.from_mut(%s.as_mut_slice())" % buf, "}")
        last = n + m - 1
        g.emit('unsafe "ptr" "read the grown vec" {')
        g.pr(t, "grown%d" % last, "core.ptr.read(core.ptr.add(%s, %dusize))" % (p2, last), "    ")
        g.emit("    core.ptr.write(%s, %s)" % (p2, lit(r, t)), "}")
        g.need("pu")
        g.emit('t.%s_pu("len", u64.from_usize(%s.len()))' % (u, buf))
        show_safe(0)
    elif kind != "heap" and extra < 0.2:
        add_struct(g, r)

    if kind == "heap":
        g.emit('unsafe "libc" "free" {', "    t.%s_free(core.ptr.cast::<%s, u8>(%s))" % (u, ty, p), "}")
    elif not retyped and r.random() < 0.07 and kind in ("arr", "scalar"):
        # ピンの幅を越える読み出し: 木走査・VM は panic (101)。ネイティブは検査しない (既知) ので最後に置く
        g.emit('core.mem.drop(std.io.print_line("oob next"))', 'unsafe "ptr" "past the end" {')
        g.pr(t, "oob", "core.ptr.read(core.ptr.add(%s, %dusize))" % (p, n), "    ")
        g.emit("}")
    g.defs.sort(key=lambda d: d.split("\n")[0].split()[1].split("(")[0].split("[")[0].encode())
    return {"defs": "\n\n".join(g.defs), "body": g.body, "unsafe": True}


def add_struct(g, r):
    """layout c の構造体を指すポインタ (2 つ目のピン)。読み・丸ごとの書き込み・補助関数での更新。"""
    u = g.u
    fts = [r.choice(INTS) for _ in range(r.randint(1, 3))]
    names = ["f%d" % i for i in range(len(fts))]
    tn = "t.%s_S" % u
    g.defs.append("type %s layout c derive [Clone, Copy]\n%s\nend %s" % (
        tn, "\n".join("    %s: %s" % (nm, ft[0]) for nm, ft in zip(names, fts)), tn))
    bump = "t.%s_bump" % u
    k = lit(r, fts[0], True)
    g.defs.append(
        "fn %s(q: *mut %s) -> () uses [] panics never\n"
        "    unsafe \"ptr\" \"update a field\" {\n"
        "        let mut c = core.ptr.read(q)\n"
        "        c.f0 = c.f0.wrapping_add(%s)\n"
        "        core.ptr.write(q, c)\n"
        "    }\n"
        "end %s" % (bump, tn, k, bump))
    sv = g.fresh("s")
    sp = g.fresh("sp")

    def mk(ind):
        out = ["%s {" % tn]
        out += ["    %s: %s" % (nm, lit(r, ft)) for nm, ft in zip(names, fts)]
        return out + ["}"]
    first = mk("")
    g.emit("let mut %s = %s" % (sv, first[0]), *first[1:])
    g.emit('let %s: *mut %s = unsafe "ptr" "pin the struct" {' % (sp, tn), "    core.ptr.from_mut(&mut %s)" % sv, "}")
    for _ in range(r.randint(1, 3)):
        c = r.random()
        if c < 0.4:
            g.emit('unsafe "ptr" "bump" {', "    %s(%s)" % (bump, sp), "}")
        elif c < 0.7:
            st = mk("")
            g.emit('unsafe "ptr" "write the struct" {', "    core.ptr.write(%s, %s" % (sp, st[0]))
            g.emit(*["    " + l for l in st[1:-1]], "    })", "}")
        else:
            i = r.randrange(len(fts))
            g.emit('unsafe "ptr" "read the struct" {')
            g.pr(fts[i], "sf%d" % i, "core.ptr.read(%s).f%d" % (sp, i), "    ")
            g.emit("}")
    for i, ft in enumerate(fts):
        g.pr(ft, "s.f%d" % i, "%s.f%d" % (sv, i))
