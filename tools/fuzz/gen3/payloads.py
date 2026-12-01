"""gen3 の生成器: ペイロード付き enum (String / Vec / 構造体 / 入れ子の enum / Option<String>)。

値で・`&` で・`&mut` で match する、if let / is、`&mut` の束縛越しの代入 (`*s = ..`)・Vec のペイロードへの push・
値全体の置き換え (`*e = ..`)、ペイロードを値で取り出す (move)、Option<String> を返す関数と `?`、
Result<Vec<u8>, E> と `?` (derive [From] で AllocError を包む)、derive [Debug, PartialEq, TryClone] と
alloc.fmt.debug での表示、構造体の `()` の欄を組み合わせる。すべての中間の状態を print_line で出す。

注意 (検査器・実行系の制限で避けている形):
- 手書きの Drop は木走査が走らせない (パッケージごと木走査が断る) ので使わない。
- Vec / String の欄を持つ型に Clone は付けられない (TryClone を使う)。Vec は PartialEq を持たない。
- 使わないパターンの束縛は E1020 なので `_` で始める。`iter_mut` は無い (添字と get_mut で回す)。
- VM は Vec<利用者の enum> の push(..).unwrap() と Debug、利用者の型の try_clone を下ろせない
  (try_clone・Vec の Debug はまれにだけ出す)。VM もネイティブも `()` の欄を持つ構造体を運ぶ enum、
  所有物を持つ型の ==、&Result<Vec<u8>, E> の Debug を下ろせない (どれも低い確率にしている)。
"""

WORDS = ["a", "bc", "dog", "xy", "kasane", "q", "zz", "hello", "", "mid", "tail", "07"]


def lit_s(r):
    return '"%s"' % r.choice(WORDS)


class G:
    def __init__(self, r, uid):
        self.r = r
        self.u = uid
        self.n = 0
        self.has_vec = False  # Vec の欄を持つ (PartialEq を付けない)
        self.rec = None  # 構造体の欄: [(名前, 型の種類)]
        self.inner = None  # 入れ子の enum のバリアント
        self.vars = []  # 主 enum のバリアント: (名前, [種類, ..])

    def zz(self):
        self.n += 1
        return "z%d" % self.n

    def fresh(self, p):
        self.n += 1
        return "%s_%s%d" % (self.u, p, self.n)

    def T(self, name):
        return "t.%s_%s" % (self.u, name)

    def F(self, name):
        return "t.%s_%s" % (self.u, name)

    # ---- 型 ----
    def types(self):
        r = self.r
        out = []
        self.tryclone = r.random() < 0.1
        tc = ", TryClone" if self.tryclone else ""
        pool = ["S", "W", "V", "L", "R", "N", "O", "U", "K"]
        r.shuffle(pool)
        k = r.randint(3, 6)
        names = pool[:k]
        if not any(n in names for n in "SWRNO"):
            names.append("S")
        if "U" not in names and r.random() < 0.5:
            names.append("U")
        kinds = {"S": ["str"], "W": ["u32", "str"], "V": ["vu8"], "L": ["vi64"], "R": ["rec"],
                 "N": ["in"], "O": ["ostr"], "U": [], "K": ["i64"]}
        self.vars = [(n, kinds[n]) for n in names]
        if "V" in names or "L" in names:
            self.has_vec = True
        if "R" in names:
            fields = [("name", "str"), ("n", "i64")]
            if r.random() < 0.05:
                fields.append(("u", "unit"))
            if r.random() < 0.5:
                fields.append(("tags", "vu8"))
                self.has_vec = True
            r.shuffle(fields)
            self.rec = fields
            pe = ", PartialEq" if not any(t == "vu8" for _, t in fields) else ""
            ty = {"str": "std.string.String", "i64": "i64", "unit": "()", "vu8": "std.vec.Vec<u8>"}
            out.append("type %s derive [Debug%s%s]\n%s\nend %s" % (
                self.T("Rec"), pe, tc, "\n".join("    %s: %s" % (f, ty[t]) for f, t in fields), self.T("Rec")))
        if "N" in names:
            iv = [("Num", ["i64"]), ("Txt", ["str"]), ("Nil", [])]
            if r.random() < 0.4:
                iv.append(("Deep", ["ostr"]))
            r.shuffle(iv)
            self.inner = iv
            out.append("enum %s derive [Debug, PartialEq%s]\n%s\nend %s" % (
                self.T("In"), tc, "\n".join("    " + self.vdecl(n, ks) for n, ks in iv), self.T("In")))
        der = "Debug" + ("" if self.has_vec else ", PartialEq")
        der += tc
        # 所有物を持つ型の == は VM・ネイティブが下ろせない (プログラム全体が退く) ので、まれにだけ使う
        self.cmp_ok = not self.has_vec and r.random() < 0.15
        out.append("enum %s derive [%s]\n%s\nend %s" % (
            self.T("E"), der, "\n".join("    " + self.vdecl(n, ks) for n, ks in self.vars), self.T("E")))
        out.append("enum %s derive [Debug, PartialEq, From]\n    Alloc(alloc.alloc.AllocError)\n"
                   "    Big(u32)\n    Empty\nend %s" % (self.T("Err"), self.T("Err")))
        return out

    def ty(self, k):
        return {"str": "std.string.String", "u32": "u32", "i64": "i64", "vu8": "std.vec.Vec<u8>",
                "vi64": "std.vec.Vec<i64>", "rec": self.T("Rec"), "in": self.T("In"),
                "ostr": "Option<std.string.String>"}[k]

    def vdecl(self, n, ks):
        return n if not ks else "%s(%s)" % (n, ", ".join(self.ty(k) for k in ks))

    # ---- 値の式 (main の中: 文字列は t.<uid>_s で作る) ----
    def val(self, k, d=0):
        r = self.r
        if k == "str":
            return "%s(%s)" % (self.F("s"), lit_s(r))
        if k == "u32":
            return "%du32" % r.choice([0, 1, 2, 7, 100, 4294967295])
        if k == "i64":
            return "%di64" % r.choice([0, 1, -1, 5, -40, 9223372036854775807, -9223372036854775807])
        if k == "vu8":
            return "%s(%du32, %du8)" % (self.F("vb"), r.randint(0, 4), r.randint(0, 250))
        if k == "vi64":
            return "%s(%du32, %di64)" % (self.F("vi"), r.randint(0, 4), r.randint(-9, 9))
        if k == "ostr":
            return "None" if r.random() < 0.4 else "Some(%s)" % self.val("str")
        if k == "in":
            n, ks = r.choice(self.inner)
            return self.ctor(self.T("In"), n, ks)
        if k == "rec":
            return "%s {\n%s\n}" % (self.T("Rec"), "\n".join(
                "    %s: %s" % (f, "()" if t == "unit" else self.val(t)) for f, t in self.rec))
        raise ValueError(k)

    def ctor(self, tname, n, ks):
        p = "%s.%s" % (tname, n)
        return p if not ks else "%s(%s)" % (p, ", ".join(self.val(k) for k in ks))

    def new_e(self):
        n, ks = self.r.choice(self.vars)
        return self.ctor(self.T("E"), n, ks)

    # ---- 補助関数 ----
    def helpers(self):
        out = ["fn %s(x: &str) -> std.string.String uses [] panics may\n"
               "    alloc.string.String.from_str(std.alloc.SYSTEM, x).unwrap()\nend %s" % (self.F("s"), self.F("s")),
               "fn %s(n: u32, x: u8) -> std.vec.Vec<u8> uses [] panics may\n    let mut v = std.vec.Vec.new()\n"
               "    for i in core.iter.range(0u32, n) {\n        v.push(x.wrapping_add(u8.try_from_u32(i).unwrap())).unwrap()\n"
               "    }\n    v\nend %s" % (self.F("vb"), self.F("vb")),
               "fn %s(n: u32, x: i64) -> std.vec.Vec<i64> uses [] panics may\n    let mut v = std.vec.Vec.new()\n"
               "    for i in core.iter.range(0u32, n) {\n        v.push(x.wrapping_mul(i64.from_u32(i))).unwrap()\n"
               "    }\n    v\nend %s" % (self.F("vi"), self.F("vi"))]
        out.append(self.show_fn())
        if self.inner:
            out.append(self.show_in_fn())
        out.append(self.mut_fn())
        out.append(self.take_fn())
        out.append(self.first_fn())
        out.append(self.bytes_fns())
        out.append("fn %s(v: &mut std.vec.Vec<%s>, e: %s) -> Result<(), alloc.alloc.AllocError> uses [] panics may\n"
                   "    v.push(e)?\n    Ok(())\nend %s" % (self.F("put"), self.T("E"), self.T("E"), self.F("put")))
        return out

    def show_k(self, k, x, o, ind):
        """種類 k の値への参照 x を o に書き足す文の列 (ind は字下げ)。"""
        p = " " * ind
        if k == "str":
            return [p + '%s.push_str("\\"")?' % o, p + "%s.push_str(%s.as_str())?" % (o, x), p + '%s.push_str("\\"")?' % o]
        if k == "u32":
            return [p + "%s.push_u64(u64.from_u32(*%s))?" % (o, x)]
        if k == "i64":
            return [p + "%s.push_i64(*%s)?" % (o, x)]
        if k in ("vu8", "vi64"):
            push = "%s.push_u64(u64.from_u8(*y))?" if k == "vu8" else "%s.push_i64(*y)?"
            return [p + '%s.push_str("[")?' % o, p + "for y in %s.iter() {" % x, p + "    " + push % o,
                    p + '    %s.push_str(";")?' % o, p + "}", p + '%s.push_str("]")?' % o]
        if k == "ostr":
            z = self.zz()
            return [p + "match %s {" % x, p + "    Some(%s) => {" % z] + self.show_k("str", z, o, ind + 8) + [
                p + "    }", p + '    None => %s.push_str("None")?' % o, p + "}"]
        if k == "in":
            return [p + "%s.push_str(%s(%s)?.as_str())?" % (o, self.F("show_in"), x)]
        if k == "rec":
            ls = []
            for f, t in self.rec:
                ls.append(p + '%s.push_str(" %s=")?' % (o, f))
                if t == "unit":
                    ls.append(p + "core.mem.drop(%s.%s)" % (x, f))
                else:
                    ls += self.show_k(t, "&%s.%s" % (x, f) if t in ("str", "vu8") else "&%s.%s" % (x, f), o, ind)
            return ls
        raise ValueError(k)

    def arms_show(self, tname, vs, scrut, ind):
        p = " " * ind
        ls = [p + "match %s {" % scrut]
        for n, ks in vs:
            bs = ["b%d" % i for i in range(len(ks))]
            pat = "%s.%s" % (tname, n) + ("(%s)" % ", ".join(bs) if ks else "")
            ls.append(p + "    %s => {" % pat)
            ls.append(p + '        o.push_str("%s")?' % n)
            for b, k in zip(bs, ks):
                ls.append(p + '        o.push_str(" ")?')
                ls += self.show_k(k, b, "o", ind + 8)
            ls.append(p + "    }")
        ls.append(p + "}")
        return ls

    def show_fn(self):
        f = self.F("show")
        body = ["    let mut o = std.string.String.new()"] + self.arms_show(self.T("E"), self.vars, "e", 4) + ["    Ok(o)"]
        return ("fn %s(e: &%s) -> Result<std.string.String, alloc.alloc.AllocError> uses [] panics may\n%s\nend %s"
                % (f, self.T("E"), "\n".join(body), f))

    def show_in_fn(self):
        f = self.F("show_in")
        body = ["    let mut o = std.string.String.new()"] + self.arms_show(self.T("In"), self.inner, "e", 4) + ["    Ok(o)"]
        return ("fn %s(e: &%s) -> Result<std.string.String, alloc.alloc.AllocError> uses [] panics may\n%s\nend %s"
                % (f, self.T("In"), "\n".join(body), f))

    # &mut 越しの変更
    def mut_k(self, k, x, ind):
        r = self.r
        p = " " * ind
        c = r.random()
        if k == "str":
            if c < 0.35:
                return [p + "*%s = %s(%s)" % (x, self.F("s"), lit_s(r))]
            if c < 0.7:
                return [p + "%s.push_str(%s)?" % (x, lit_s(r))]
            return [p + "if k > %du32 {" % r.randint(0, 9), p + "    %s.push_u64(u64.from_u32(k))?" % x, p + "} else {",
                    p + "    *%s = %s(%s)" % (x, self.F("s"), lit_s(r)), p + "}"]
        if k == "u32":
            return [p + "*%s = %s.wrapping_%s(k)" % (x, x, r.choice(["add", "mul", "sub"]))]
        if k == "i64":
            return [p + "*%s = %s.wrapping_%s(i64.from_u32(k))" % (x, x, r.choice(["add", "mul", "sub"]))]
        if k == "vu8":
            if c < 0.5:
                return [p + "%s.push(%du8)?" % (x, r.randint(0, 255)), p + "%s.push(u8.try_from_u32(k %% 256u32).unwrap())?" % x]
            if c < 0.75:
                return [p + "*%s = %s(k %% 4u32, %du8)" % (x, self.F("vb"), r.randint(0, 9))]
            return [p + "match %s.get_mut(0usize) {" % x, p + "    Some(y) => {", p + "        *y = y.wrapping_add(%du8)" % r.randint(1, 255),
                    p + "    }", p + "    None => %s.push(1u8)?" % x, p + "}"]
        if k == "vi64":
            if c < 0.5:
                return [p + "%s.push(i64.from_u32(k))?" % x]
            return [p + "let ln = %s.len()" % x, p + "match %s.get_mut(ln.wrapping_sub(1usize)) {" % x, p + "    Some(y) => {",
                    p + "        *y = y.wrapping_mul(-3i64)", p + "    }", p + "    None => %s.push(-1i64)?" % x, p + "}"]
        if k == "ostr":
            if c < 0.4:
                z = self.zz()
                return [p + "if let Some(%s) = %s {" % (z, x), p + "    %s.push_str(%s)?" % (z, lit_s(r)), p + "}"]
            if c < 0.7:
                z = self.zz()
                return [p + "match %s {" % x, p + "    Some(%s) => %s.push_u64(u64.from_u32(k))?" % (z, z), p + "    None => ()", p + "}",
                        p + "if k %% 2u32 == %du32 {" % r.randint(0, 1), p + "    *%s = Some(%s(%s))" % (x, self.F("s"), lit_s(r)), p + "}"]
            return [p + "*%s = None" % x]
        if k == "in":
            ls = [p + "match %s {" % x]
            for n, ks in self.inner:
                if not ks:
                    ls.append(p + "    %s.%s => ()" % (self.T("In"), n))
                    continue
                z = self.zz()
                ls.append(p + "    %s.%s(%s) => {" % (self.T("In"), n, z))
                ls += self.mut_k(ks[0], z, ind + 8)
                ls.append(p + "    }")
            ls.append(p + "}")
            if r.random() < 0.4:
                n, ks = r.choice(self.inner)
                ls += [p + "if k == %du32 {" % r.randint(0, 5), p + "    *%s = %s" % (x, self.ctor(self.T("In"), n, ks).replace("\n", "\n    " + p)), p + "}"]
            return ls
        if k == "rec":
            ls = []
            for f, t in self.rec:
                if t == "unit":
                    if r.random() < 0.5:
                        ls.append(p + "%s.%s = ()" % (x, f))
                elif r.random() < 0.6:
                    if t == "i64":
                        ls.append(p + "%s.%s = %s.%s.wrapping_add(i64.from_u32(k))" % (x, f, x, f))
                    elif t == "str":
                        ls.append(p + "%s.%s.push_str(%s)?" % (x, f, lit_s(r)))
                    else:
                        ls.append(p + "%s.%s.push(%du8)?" % (x, f, r.randint(0, 255)))
            return ls or [p + "%s.n = %s.n.wrapping_sub(1i64)" % (x, x)]
        raise ValueError(k)

    def mut_fn(self):
        r = self.r
        f = self.F("mut")
        ls = ["    match e {"]
        for n, ks in self.vars:
            bs = ["b%d" % i for i in range(len(ks))]
            used = [r.random() < 0.8 for _ in ks]
            if ks and not any(used):
                used[0] = True
            pat = "%s.%s" % (self.T("E"), n) + ("(%s)" % ", ".join(b if us else "_" + b for b, us in zip(bs, used)) if ks else "")
            body = []
            for b, k, us in zip(bs, ks, used):
                if us:
                    body += self.mut_k(k, b, 12)
            if not body:
                ls.append("        %s => core.mem.drop(k)" % pat)
            else:
                ls += ["        %s => {" % pat] + body + ["        }"]
        ls.append("    }")
        if r.random() < 0.5:
            ls += ["    if k == %du32 {" % r.randint(0, 9), "        *e = %s" % self.new_e().replace("\n", "\n        "), "    }"]
        return ("fn %s(e: &mut %s, k: u32) -> Result<(), alloc.alloc.AllocError> uses [] panics may\n%s\n    Ok(())\nend %s"
                % (f, self.T("E"), "\n".join(ls), f))

    # 値で消費して String を取り出す
    def take_k(self, k, x):
        if k == "str":
            return x
        if k == "ostr":
            z = self.zz()
            return "match %s {\n    Some(%s) => %s\n    None => %s(\"none\")\n}" % (x, z, z, self.F("s"))
        if k == "rec":
            return "%s.name" % x
        return None

    def take_fn(self):
        f = self.F("take")
        ls = ["    match e {"]
        for n, ks in self.vars:
            pick = None
            for i, k in enumerate(ks):
                if self.take_k(k, "b") is not None or k == "in":
                    pick = i
                    break
            bs = ["b" if i == pick else "_b%d" % i for i in range(len(ks))]
            pat = "%s.%s" % (self.T("E"), n) + ("(%s)" % ", ".join(bs) if ks else "")
            if pick is None:
                if ks and ks[0] in ("vu8", "vi64"):
                    bs[0] = "b"
                    pat = "%s.%s(%s)" % (self.T("E"), n, ", ".join(bs))
                    ls.append("        %s => {\n            let mut o = %s(\"len \")\n            o.push_u64(u64.from_usize(b.len())).unwrap()\n            o\n        }" % (pat, self.F("s")))
                else:
                    ls.append('        %s => %s("%s")' % (pat, self.F("s"), n))
            elif ks[pick] == "in":
                arms = []
                for m, iks in self.inner:
                    if not iks:
                        arms.append('            %s.%s => %s("%s")' % (self.T("In"), m, self.F("s"), m))
                    elif iks[0] == "i64":
                        arms.append('            %s.%s(_z) => %s("%s")' % (self.T("In"), m, self.F("s"), m))
                    else:
                        z = self.zz()
                        tk = self.take_k(iks[0], z).replace("\n", "\n            ")
                        arms.append("            %s.%s(%s) => %s" % (self.T("In"), m, z, tk))
                ls.append("        %s => match b {\n%s\n        }" % (pat, "\n".join(arms)))
            else:
                ls.append("        %s => %s" % (pat, self.take_k(ks[pick], "b").replace("\n", "\n        ")))
        ls.append("    }")
        return "fn %s(e: %s) -> std.string.String uses [] panics may\n%s\nend %s" % (f, self.T("E"), "\n".join(ls), f)

    # Option<String> と ? : Vec<E> の i 番目が文字列を運ぶなら複製を返す
    def first_fn(self):
        f = self.F("first")
        ls = ["    let e = v.get(i)?", "    let mut o = std.string.String.new()", "    match e {"]
        for n, ks in self.vars:
            if "str" in ks:
                j = ks.index("str")
                bs = ["b" if q == j else "_b%d" % q for q in range(len(ks))]
                ls.append("        %s.%s(%s) => o.push_str(b.as_str()).ok()?" % (self.T("E"), n, ", ".join(bs)))
            elif "ostr" in ks:
                ls.append("        %s.%s(b) => match b {\n            Some(z) => o.push_str(z.as_str()).ok()?\n"
                          "            None => return None\n        }" % (self.T("E"), n))
            else:
                pat = "%s.%s" % (self.T("E"), n) + ("(%s)" % ", ".join("_b%d" % q for q in range(len(ks))) if ks else "")
                ls.append("        %s => return None" % pat)
        ls += ["    }", "    Some(o)"]
        return ("fn %s(v: &std.vec.Vec<%s>, i: usize) -> Option<std.string.String> uses [] panics may\n%s\nend %s"
                % (f, self.T("E"), "\n".join(ls), f))

    def bytes_fns(self):
        r = self.r
        fb, fs = self.F("bytes"), self.F("bsum")
        lim = r.randint(1, 6)
        return ("fn %s(n: u32) -> Result<std.vec.Vec<u8>, %s> uses [] panics may\n"
                "    if n == 0u32 {\n        return Err(%s.Empty)\n    }\n"
                "    if n > %du32 {\n        return Err(%s.Big(n))\n    }\n"
                "    let mut v = std.vec.Vec.new()\n    for i in core.iter.range(0u32, n) {\n"
                "        v.push(u8.try_from_u32(i.wrapping_mul(%du32) %% 256u32).unwrap())?\n    }\n    Ok(v)\nend %s\n\n"
                "fn %s(n: u32) -> Result<u64, %s> uses [] panics may\n    let v = %s(n)?\n    let mut s = 0u64\n"
                "    for x in v.iter() {\n        s = s.wrapping_mul(31u64).wrapping_add(u64.from_u8(*x))\n    }\n    Ok(s)\nend %s"
                % (fb, self.T("Err"), self.T("Err"), lim, self.T("Err"), r.randint(1, 99), fb,
                   fs, self.T("Err"), fb, fs))

    # ---- main の文 ----
    def body(self):
        r = self.r
        B = []
        live = []  # 生きている E の値の名前
        for _ in range(r.randint(2, 4)):
            v = self.fresh("v")
            B += ("let mut %s = %s" % (v, self.new_e())).split("\n")
            live.append(v)
        vec = None
        dbg_n = [0]

        def show(v):
            B.append("std.io.print_line(%s(&%s).unwrap().as_str())?" % (self.F("show"), v))

        def debug(expr):
            d = self.fresh("d")
            B.append("let mut %s = std.string.String.new()" % d)
            B.append("alloc.fmt.debug(&mut %s, %s).unwrap()" % (d, expr))
            B.append("std.io.print_line(%s.as_str())?" % d)
            dbg_n[0] += 1

        for _ in range(r.randint(4, 10)):
            c = r.random()
            if not live:
                v = self.fresh("v")
                B += ("let mut %s = %s" % (v, self.new_e())).split("\n")
                live.append(v)
            v = r.choice(live)
            if c < 0.15:
                show(v)
            elif c < 0.3:
                B.append("core.mem.drop(%s(&mut %s, %du32))" % (self.F("mut"), v, r.choice([0, 1, 2, 3, 5, 7, 9, 12])))
                show(v)
            elif c < 0.42:
                debug("&" + v)
            elif c < 0.5:
                # if let を & で
                n, ks = r.choice(self.vars)
                if "str" in ks:
                    j = ks.index("str")
                    z = self.fresh("z")
                    pat = "%s.%s(%s)" % (self.T("E"), n, ", ".join(z if q == j else "_%s_q%d" % (self.u, q) for q in range(len(ks))))
                    B += ["if let %s = &%s {" % (pat, v), "    std.io.print_line(%s.as_str())?" % z, "} else {",
                          '    std.io.print_line("not %s")?' % n, "}"]
                else:
                    pat = "%s.%s" % (self.T("E"), n) + ("(%s)" % ", ".join("_" for _ in ks) if ks else "")
                    B += ["if %s is %s {" % (v, pat), '    std.io.print_line("is %s")?' % n, "} else {",
                          '    std.io.print_line("not %s")?' % n, "}"]
            elif c < 0.58:
                # main の中で &mut の match: 文字列と整数だけ書き換える
                B.append("match &mut %s {" % v)
                for n, ks in self.vars:
                    bs = [self.fresh("z") for i in range(len(ks))]
                    pat = "%s.%s" % (self.T("E"), n)
                    body = []
                    names = []
                    for b, k in zip(bs, ks):
                        if k == "str":
                            names.append(b)
                            body.append("        *%s = %s(%s)" % (b, self.F("s"), lit_s(r)) if r.random() < 0.5
                                        else "        %s.push_str(%s).unwrap()" % (b, lit_s(r)))
                        elif k in ("u32", "i64"):
                            names.append(b)
                            body.append("        *%s = %s.wrapping_add(1%s)" % (b, b, k))
                        else:
                            names.append("_" + b)
                    if ks:
                        pat += "(%s)" % ", ".join(names)
                    if body:
                        B += ["    %s => {" % pat] + body + ["    }"]
                    else:
                        B.append("    %s => ()" % pat)
                B.append("}")
                show(v)
            elif c < 0.64:
                # 値全体の置き換え (古い値は捨てられる)
                B += ("%s = %s" % (v, self.new_e())).split("\n")
                show(v)
            elif c < 0.72 and self.cmp_ok and len(live) >= 2:
                a, b = r.sample(live, 2)
                B += ["if %s == %s {" % (a, b), '    std.io.print_line("eq")?', "} else {", '    std.io.print_line("ne")?', "}"]
                n, ks = r.choice(self.vars)
                B += ("std.io.print_line(if %s != %s {\n    \"ne2\"\n} else {\n    \"eq2\"\n})?" % (a, self.ctor(self.T("E"), n, ks))).split("\n")
            elif c < 0.8:
                # 値で消費して中の String を取り出す
                live.remove(v)
                B.append("std.io.print_line(%s(%s).as_str())?" % (self.F("take"), v))
            elif c < 0.86:
                # 値で match (main の中、ペイロードを move)
                live.remove(v)
                B.append("match %s {" % v)
                for n, ks in self.vars:
                    pat = "%s.%s" % (self.T("E"), n)
                    if "str" in ks:
                        j = ks.index("str")
                        z = self.fresh("z")
                        pat += "(%s)" % ", ".join(z if q == j else "_%s_q%d" % (self.u, q) for q in range(len(ks)))
                        B.append("    %s => std.io.print_line(%s.as_str())?" % (pat, z))
                    else:
                        if ks:
                            pat += "(%s)" % ", ".join("_%s_q%d" % (self.u, q) for q in range(len(ks)))
                        B.append('    %s => std.io.print_line("moved %s")?' % (pat, n))
                B.append("}")
            elif c < 0.92 and self.tryclone:
                w = self.fresh("c")
                B.append("let mut %s = %s.try_clone().unwrap()" % (w, v))
                B.append("core.mem.drop(%s(&mut %s, %du32))" % (self.F("mut"), w, r.randint(0, 9)))
                show(v)
                show(w)
                live.append(w)
            else:
                # Vec<E> に移して、添字と get_mut で書き換え、Option<String> を引く
                if vec is None:
                    vec = self.fresh("all")
                    B.append("let mut %s = std.vec.Vec.new()" % vec)
                live.remove(v)
                B.append("core.mem.drop(%s(&mut %s, %s))" % (self.F("put"), vec, v))
                i = self.fresh("i")
                B += ["for %s in core.iter.range(0usize, %s.len()) {" % (i, vec),
                      "    if let Some(%s_z) = %s.get_mut(%s) {" % (i, vec, i),
                      "        core.mem.drop(%s(%s_z, u32.try_from_usize(%s).unwrap()))" % (self.F("mut"), i, i), "    }", "}"]
                e = self.fresh("e")
                B += ["for %s in %s.iter() {" % (e, vec), "    std.io.print_line(%s(%s).unwrap().as_str())?" % (self.F("show"), e), "}"]
                z = self.fresh("z")
                B += ["match %s(&%s, %dusize) {" % (self.F("first"), vec, r.randint(0, 2)),
                      "    Some(%s) => std.io.print_line(%s.as_str())?" % (z, z), '    None => std.io.print_line("no first")?', "}"]
        # Result<Vec<u8>, E> と ?
        for _ in range(r.randint(0, 2)):
            n = r.randint(0, 7)
            if r.random() < 0.5:
                rr = self.fresh("r")
                B += ["let %s = %s(%du32)" % (rr, self.F("bytes"), n)]
                # Result<Vec<u8>, E> と Vec<u8> の Debug は VM・ネイティブが下ろせないので、まれにだけ
                if r.random() < 0.02:
                    debug("&" + rr)
                else:
                    z = self.fresh("z")
                    B += ["match %s {" % rr, "    Ok(%s) => {" % z, "        std.io.print_line(\"ok\")?"]
                    if r.random() < 0.08:
                        B += ["        " + l for l in self.debug_lines(z)]
                    else:
                        w, y = self.fresh("w"), self.fresh("y")
                        B += ["        let mut %s = std.string.String.new()" % w,
                              "        for %s in %s.iter() {" % (y, z),
                              "            %s.push_u64(u64.from_u8(*%s)).unwrap()" % (w, y),
                              '            %s.push_str(",").unwrap()' % w, "        }",
                              "        std.io.print_line(%s.as_str())?" % w]
                    B += ["    }", "    Err(%s) => {" % z] + ["        " + l for l in self.debug_lines(z)] + ["    }", "}"]
            else:
                z, w = self.fresh("z"), self.fresh("w")
                B += ["match %s(%du32) {" % (self.F("bsum"), n), "    Ok(%s) => {" % z,
                      "        let mut %s = std.string.String.new()" % w, "        %s.push_u64(%s).unwrap()" % (w, z),
                      "        std.io.print_line(%s.as_str())?" % w, "    }",
                      "    Err(%s) => std.io.print_line(if %s == %s.Big(%du32) {" % (z, z, self.T("Err"), n),
                      '        "big"', "    } else {", '        "other"', "    })?", "}"]
        if vec is not None and r.random() < 0.03:
            debug("&" + vec)
        for v in live:
            show(v)
        return B

    def debug_lines(self, x):
        d = self.fresh("d")
        return ["let mut %s = std.string.String.new()" % d, "alloc.fmt.debug(&mut %s, &%s).unwrap()" % (d, x),
                "std.io.print_line(%s.as_str())?" % d]


def gen(rng, uid):
    g = G(rng, uid)
    defs = g.types()
    body = g.body()
    defs += g.helpers()
    return {"defs": "\n\n".join(defs), "body": body, "unsafe": False}
