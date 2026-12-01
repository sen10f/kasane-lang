"""差分ファジングの生成器 (第 3 版): const と static の領域。

扱うもの:
- const の連鎖 (他の const から計算する、前方参照を含む)。整数の型はいくつか。演算子の値は Python で計算して
  溢れ・0 除算・範囲外のシフトを避ける (const の初期化式の panic は検査器の誤りになるため)。
- const fn (while・if・match・wrapping_*) とその呼び出しを const の初期化式に置き、同じ呼び出しを実行時にもして
  両方を出す。const fn で作る構造体の const。配列・タプルの const。
- static の連鎖 (他の static・const を読む)。
- static の場所 (static は 1 つの場所): タプル・配列・欄に Atomic を持つ構造体の static を `&'static` で返す関数から
  読み、別の呼び出しで枠を使った後も値が変わらないこと。欄の Atomic を `&t.S`・返した参照・`&t.S` を受ける関数の
  どれから fetch_add しても同じセルに届くこと、ループの中で毎回とる参照も同じ場所であること (状態を持つ static なので
  sync の型だけで出す)。
- static の std.sync.Mutex / RwLock (整数、まれに引数なし const fn で作る構造体 + Vec)、core.sync.Atomic*。
  ガードの取り方 (ブロックの終わり・core.mem.drop・関数の終わり・早い return)、2 つのロックを同時に持って
  順を変えて離す、読みガード 2 つの同時保持、アトミックの fetch_add / swap / store / compare_exchange。
- 副作用の順: アトミックの履歴 (log * 10 + d) に、引数の評価順・&& の短絡・ガードの操作の順を書いて出す。

下ろしの制限で外したもの (検査は通るが VM / native が下ろさないか、木走査と食い違うのを避けるもの):
- 状態を持ちうる static (Mutex / RwLock / Atomic) があるとき、const / static の初期化式で関数 (メソッドを含む)
  を呼ぶと、VM と native はプログラム全体を下ろさない。そこで片方の「型」だけを選ぶ:
  pure (関数呼び出しのある初期化式、状態 static なし) と sync (演算子だけの初期化式 + 状態 static)。
  別の生成器の断片と組み合わさったときは、VM / native の拒否になるだけ。
- Mutex の初期値は整数・bool のリテラルか引数なしの const fn だけ。
- const の配列の添字・for・len は直接書かず、型注釈付きの局所に写してから使う。
- ガードを値で関数へ渡す形は入れない (木走査が関数の終わりで離さず deadlock になる。VM / native は拒否)。
- 手書きの Drop は入れない (木走査が KIR へ委ね、組み合わせた他の断片まで巻き込むため)。
- 集成体 (構造体) の Mutex / RwLock は VM が「mem.store の型 agg が書けない」で拒否する。まれにだけ出す。

名前: 関数と局所は <uid>_ 始まり。const / static は命名規則 (SCREAMING_SNAKE_CASE) のため <UID>_、
型は UpperCamelCase のため <Uid> 始まり (例 uid=a3: t.A3_K1, t.A3Reg, fn t.a3_show)。
"""

INTS = {
    "u8": (8, False), "u16": (16, False), "u32": (32, False), "u64": (64, False),
    "i32": (32, True), "i64": (64, True),
}
ORD_LOAD = ["Relaxed", "Acquire", "SeqCst"]
ORD_STORE = ["Relaxed", "Release", "SeqCst"]
ORD_RMW = ["Relaxed", "Acquire", "Release", "AcqRel", "SeqCst"]


def rng_range(ty):
    bits, signed = INTS[ty]
    if signed:
        return -(1 << (bits - 1)), (1 << (bits - 1)) - 1
    return 0, (1 << bits) - 1


def lit(v, ty):
    return "%d%s" % (v, ty)


def wrap(v, ty):
    bits, signed = INTS[ty]
    v &= (1 << bits) - 1
    if signed and v >= 1 << (bits - 1):
        v -= 1 << bits
    return v


def to_u64(e, ty):
    """u64 か i64 にして (式, 'u'|'i') を返す。"""
    if ty == "u64":
        return e, "u"
    if ty == "i64":
        return e, "i"
    if ty in ("u8", "u16", "u32"):
        return "u64.from_%s(%s)" % (ty, e), "u"
    return "i64.from_%s(%s)" % (ty, e), "i"


class Snip:
    def __init__(self, rng, uid):
        self.r = rng
        self.uid = uid
        self.U = uid.upper()
        self.T = uid[:1].upper() + uid[1:]
        self.defs = []
        self.body = []
        self.n = 0
        self.need_showi = False
        self.log = None  # 履歴のアトミックの名前

    def fresh(self, p):
        self.n += 1
        return "%s%d" % (p, self.n)

    def cname(self, p="K"):
        return "t.%s_%s" % (self.U, self.fresh(p))

    def local(self, p="v"):
        return "%s_%s" % (self.uid, self.fresh(p))

    def show(self, label, e, ty="u64", ind=""):
        if len(ind) + len(e) > 60:  # 長い式は局所に移してから出す (E0055)
            loc = self.local("t")
            self.body.append("%slet %s = %s" % (ind, loc, e))
            e = loc
        e, k = to_u64(e, ty)
        if k == "i":
            self.need_showi = True
            fn = "t.%s_showi" % self.uid
        else:
            fn = "t.%s_show" % self.uid
        self.body.append('%s%s("%s:%s", %s)' % (ind, fn, self.uid, label, e))

    def ordn(self, xs):
        return "core.sync.Ordering." + self.r.choice(xs)

    # ---- 値を Python で計算する整数の式 ----
    def int_lit(self, ty):
        lo, hi = rng_range(ty)
        r = self.r.random()
        if r < 0.5:
            v = self.r.randint(0, 20)
        elif r < 0.8:
            v = self.r.randint(0, min(hi, 100000))
        else:
            v = self.r.choice([hi, hi - 1, lo, lo + 1, 1 << (INTS[ty][0] // 2)])
        if INTS[ty][1] and self.r.random() < 0.3:
            v = -v
        v = max(lo, min(hi, v))
        return v

    def expr(self, ty, env, d, calls):
        """(式の文字列, 値)。env は [(名前, 値)] (同じ型の const / static)。溢れない式だけ作る。"""
        e, v = self._expr(ty, env, d, calls)
        if len(e) > 56:  # 1 行 100 字の制限 (E0055) に収める
            v = self.int_lit(ty)
            return lit(v, ty), v
        return e, v

    def _expr(self, ty, env, d, calls):
        lo, hi = rng_range(ty)
        if d == 0 or self.r.random() < 0.3:
            if env and self.r.random() < 0.7:
                return self.r.choice(env)
            v = self.int_lit(ty)
            return lit(v, ty), v
        for _ in range(8):
            a, av = self.expr(ty, env, d - 1, calls)
            b, bv = self.expr(ty, env, d - 1, calls)
            if calls and self.r.random() < 0.3:
                m = self.r.choice(["wrapping_add", "wrapping_sub", "wrapping_mul", "wrapping_shl", "wrapping_shr"])
                bits = INTS[ty][0]
                if m in ("wrapping_shl", "wrapping_shr"):
                    # シフト量は u32 (型の幅で剰余)
                    sv = self.r.randint(1, bits + 3)
                    w = wrap(av << (sv % bits), ty) if m == "wrapping_shl" else (av % (1 << bits)) >> (sv % bits)
                    aa = a if a[0] != "-" and " " not in a else "(%s)" % a
                    return "%s.%s(%du32)" % (aa, m, sv), wrap(w, ty)
                v = wrap({"wrapping_add": av + bv, "wrapping_sub": av - bv, "wrapping_mul": av * bv}[m], ty)
                # 単項マイナスの式に . を付けない
                aa = a if a[0] != "-" and " " not in a else "(%s)" % a
                return "%s.%s(%s)" % (aa, m, b), v
            op = self.r.choice(["+", "-", "*", "^", "|", "&", "/", "%"])
            # 何も変えない演算 (x + 0、x * 1 など) は検査器の lint (E2062) になる
            ones = -1 if INTS[ty][1] else hi
            if bv == 0 and op in "+-^|&" or bv == 1 and op in "*/" or av == 0 and op in "+^|*&" or av == 1 and op == "*":
                continue
            if op in "&|" and ones in (av, bv):
                continue
            if op in ("/", "%"):
                if bv == 0 or (INTS[ty][1] and (av < 0 or bv < 0)):
                    continue  # 符号付きの割り算の丸めは避ける
                v = av // bv if op == "/" else av % bv
            else:
                v = {"+": av + bv, "-": av - bv, "*": av * bv, "^": av ^ bv, "|": av | bv, "&": av & bv}[op]
                if op in ("^", "|", "&") and INTS[ty][1] and (av < 0 or bv < 0):
                    continue
            if not (lo <= v <= hi):
                continue
            return "(%s %s %s)" % (a, op, b), v
        v = self.int_lit(ty)
        return lit(v, ty), v

    def top(self, e):
        # 外側の括弧を外す (ksn fmt に任せてもよいが短くする)
        if e.startswith("(") and e.endswith(")"):
            depth = 0
            for i, c in enumerate(e):
                depth += c == "("
                depth -= c == ")"
                if depth == 0 and i < len(e) - 1:
                    return e
            return e[1:-1]
        return e

    # ---- pure / sync 共通: const / static の連鎖 ----
    def chain(self, kw, calls):
        ty = self.r.choice(list(INTS))
        env = []
        k = self.r.randint(2, 5)
        items = []
        for _ in range(k):
            e, v = self.expr(ty, env, self.r.randint(0, 3), calls)
            name = self.cname("S" if kw == "static" else "K")
            items.append((name, e, v))
            env.append((name, v))
        for name, e, _v in items:
            self.defs.append("%s %s: %s = %s" % (kw, name, ty, self.top(e)))
        for name, e, v in self.r.sample(items, len(items)):
            self.show(name.split(".")[1], name, ty)
            if self.r.random() < 0.4:
                # 同じ式を実行時に計算し直す (const の畳み込みと実行時の演算を比べる)
                loc = self.local("re")
                self.body.append("let %s: %s = %s" % (loc, ty, self.top(e)))
                self.show("re", loc, ty)

    # ---- pure: const fn ----
    def const_fn(self):
        f = "t.%s_%s" % (self.uid, self.fresh("cf"))
        ty = self.r.choice(["u64", "u32"])
        n = self.r.randint(0, 6)
        k = self.r.randint(2, 5)
        m = self.r.randint(2, 7)
        c = self.r.randint(1, 9)
        shape = self.r.randint(0, 2)
        lines = ["fn %s(x: %s, y: %s) -> %s const uses [] panics may" % (f, ty, ty, ty),
                 "    let mut acc = x"]
        if shape == 0:
            lines += ["    let mut i = 0u32",
                      "    while i < %du32 {" % n,
                      "        if acc %% %s == 0%s {" % (lit(k, ty), ty),
                      "            acc = acc / %s" % lit(k, ty),
                      "        } else {",
                      "            acc = acc.wrapping_mul(%s).wrapping_add(y)" % lit(m, ty),
                      "        }",
                      "        i = i + 1u32",
                      "    }"]
        elif shape == 1:
            lines += ["    match y %% %s {" % lit(k, ty),
                      "        0%s => {" % ty,
                      "            acc = acc ^ %s" % lit(c, ty),
                      "        }",
                      "        1%s => {" % ty,
                      "            acc = acc.wrapping_add(y)",
                      "        }",
                      "        _ => {",
                      "            acc = acc.wrapping_mul(%s)" % lit(m, ty),
                      "        }",
                      "    }"]
        else:
            lines += ["    if x > y {",
                      "        acc = x.wrapping_sub(y)",
                      "    } else {",
                      "        acc = y.wrapping_sub(x).wrapping_mul(%s)" % lit(m, ty),
                      "    }"]
        lines += ["    acc", "end %s" % f]
        self.defs.append("\n".join(lines))
        for _ in range(self.r.randint(1, 3)):
            lo, hi = rng_range(ty)
            a = self.r.choice([self.r.randint(0, 100), self.r.randint(0, hi), hi])
            b = self.r.choice([self.r.randint(0, 100), self.r.randint(0, hi)])
            name = self.cname("F")
            call = "%s(%s, %s)" % (f, lit(a, ty), lit(b, ty))
            if self.r.random() < 0.5:
                # 他の const を引数に使う
                inner = self.cname("A")
                self.defs.append("const %s: %s = %s" % (inner, ty, lit(a, ty)))
                call = "%s(%s, %s)" % (f, inner, lit(b, ty))
            kw = self.r.choice(["const", "static"])
            self.defs.append("%s %s: %s = %s" % (kw, name, ty, call))
            self.show(name.split(".")[1], name, ty)
            loc = self.local("rt")
            self.body.append("let %s = %s" % (loc, call))
            self.show("rt", loc, ty)

    # ---- pure: const fn で作る構造体の const ----
    def struct_const(self):
        ty = "t.%sP%d" % (self.T, self.n)
        self.n += 1
        mk = "t.%s_%s" % (self.uid, self.fresh("mk"))
        self.defs.append("type %s\n    a: u64\n    b: i32\n    c: bool\nend %s" % (ty, ty))
        self.defs.append("\n".join([
            "fn %s(x: u64, y: i32) -> %s const uses [] panics may" % (mk, ty),
            "    %s {" % ty,
            "        a: x.wrapping_mul(%s)" % lit(self.r.randint(1, 9), "u64"),
            "        b: y",
            "        c: (x & 1u64) == 0u64",
            "    }",
            "end %s" % mk]))
        name = self.cname("P")
        x = self.r.randint(0, 1000)
        y = self.r.randint(-1000, 1000)
        self.defs.append("const %s: %s = %s(%s, %s)" % (name, ty, mk, lit(x, "u64"), lit(y, "i32")))
        loc = self.local("p")
        self.body.append("let %s = %s" % (loc, name))
        self.show("Pa", loc + ".a")
        self.show("Pb", loc + ".b", "i32")
        self.body.append("if %s.c {" % loc)
        self.show("Pc", "1u64", ind="    ")
        self.body.append("}")

    # ---- 共通: 配列・タプルの const ----
    def agg_const(self):
        ty = self.r.choice(["u64", "u32", "i64"])
        n = self.r.randint(1, 5)
        vals = [self.int_lit(ty) for _ in range(n)]
        name = self.cname("ARR")
        self.defs.append("const %s: [%s; %d] = [%s]" % (name, ty, n, ", ".join(lit(v, ty) for v in vals)))
        loc = self.local("arr")
        self.body.append("let %s: [%s; %d] = %s" % (loc, ty, n, name))
        x = self.local("x")
        acc = self.local("acc")
        self.body.append("let mut %s = 0%s" % (acc, ty))
        self.body.append("for %s in %s {" % (x, loc))
        self.body.append("    %s = %s.wrapping_add(%s)" % (acc, acc, x))
        self.show("el", x, ty, ind="    ")
        self.body.append("}")
        self.show("sum", acc, ty)
        self.show("len", "u64.from_usize(%s.len())" % loc)
        tn = self.cname("TUP")
        a, b = self.r.randint(0, 2**32), self.r.random() < 0.5
        self.defs.append("const %s: (u64, bool) = (%s, %s)" % (tn, lit(a, "u64"), "true" if b else "false"))
        ta, tb = self.local("ta"), self.local("tb")
        self.body.append("let (%s, %s) = %s" % (ta, tb, tn))
        self.show("ta", ta)
        self.body.append("if %s {" % tb)
        self.show("tb", "1u64", ind="    ")
        self.body.append("}")

    # ---- 共通: static の場所 (`&'static` で返す・欄の Atomic) ----
    def static_place(self):
        k = self.n
        self.n += 1
        ty = "t.%sH%d" % (self.T, k)
        mk, geth, gett, geta, bump, clob = ("t.%s_%s%d" % (self.uid, p, k) for p in ("mkh", "geth", "gett", "geta", "bump", "clob"))
        h, tp, sa = ("t.%s_%s%d" % (self.U, p, k) for p in ("H", "TP", "SA"))
        a0, c0 = self.r.randint(0, 1000), self.r.randint(0, 1000)
        x, y = self.r.randint(0, 2**40), self.r.randint(0, 2**31)
        n = self.r.randint(1, 5)
        vals = [self.r.randint(0, 2**40) for _ in range(n)]
        self.defs.append("type %s\n    a: u64\n    c: core.sync.AtomicU64\nend %s" % (ty, ty))
        self.defs.append("\n".join([
            "fn %s() -> %s const uses [] panics never" % (mk, ty),
            "    %s {" % ty,
            "        a: %s" % lit(a0, "u64"),
            "        c: core.sync.AtomicU64.new(%s)" % lit(c0, "u64"),
            "    }",
            "end %s" % mk]))
        self.defs.append("static %s: %s = %s()" % (h, ty, mk))
        self.defs.append("static %s: (u64, u32) = (%s, %s)" % (tp, lit(x, "u64"), lit(y, "u32")))
        self.defs.append("static %s: [u64; %d] = [%s]" % (sa, n, ", ".join(lit(v, "u64") for v in vals)))
        self.defs.append("fn %s() -> &'static %s uses [] panics never\n    &%s\nend %s" % (geth, ty, h, geth))
        self.defs.append("fn %s() -> &'static (u64, u32) uses [] panics never\n    &%s\nend %s" % (gett, tp, gett))
        self.defs.append("fn %s() -> &'static [u64; %d] uses [] panics never\n    &%s\nend %s" % (geta, n, sa, geta))
        self.defs.append("fn %s(h: &%s, d: u64) -> u64 uses [] panics never\n"
                         "    h.c.fetch_add(d, core.sync.Ordering.SeqCst)\nend %s" % (bump, ty, bump))
        # 枠を使う呼び出し (以前の、使うたびに作り直す下ろしでは、返した参照の指す一時の値を上書きした)
        self.defs.append("fn %s(v: u64) -> u64 uses [] panics may\n"
                         "    let z = [v, v, v, v, v, v, v, v, v, v, v, v]\n"
                         "    z[0usize].wrapping_add(z[11usize])\nend %s" % (clob, clob))
        rt, ra, rh = self.local("rt"), self.local("ra"), self.local("rh")
        self.body.append("let %s = %s()" % (rt, gett))
        self.body.append("let %s = %s()" % (ra, geta))
        self.body.append("let %s = %s()" % (rh, geth))
        self.show("clob", "%s(%s)" % (clob, lit(self.r.randint(0, 1000), "u64")))
        tx, ty_ = self.local("tx"), self.local("ty")
        self.body.append("let (%s, %s) = *%s" % (tx, ty_, rt))
        self.show("tx", tx)
        self.show("ty", ty_, "u32")
        self.show("sa", "%s[%dusize]" % (ra, self.r.randint(0, n - 1)))
        self.show("ha", "%s.a" % rh)
        for _ in range(self.r.randint(1, 4)):
            d = lit(self.r.randint(0, 50), "u64")
            form = self.r.randint(0, 2)
            if form == 0:
                self.show("old", "%s.c.fetch_add(%s, core.sync.Ordering.SeqCst)" % (rh, d))
            elif form == 1:
                self.show("old", "%s().c.fetch_add(%s, core.sync.Ordering.SeqCst)" % (geth, d))
            else:
                self.show("old", "%s(&%s, %s)" % (bump, h, d))
        # ループの中で毎回とる `&t.SA` と、返した参照を通した欄の Atomic (どの回も同じ場所)
        li, q = self.local("i"), self.local("q")
        self.body.append("for %s in core.iter.range(0usize, %dusize) {" % (li, n))
        self.body.append("    let %s = &%s" % (q, sa))
        self.body.append("    core.mem.drop(%s().c.fetch_add(%s[%s], core.sync.Ordering.SeqCst))" % (geth, q, li))
        self.body.append("}")
        r2 = self.local("r")
        self.body.append("let %s = &%s" % (r2, h))
        self.show("c", "%s.c.load(core.sync.Ordering.SeqCst)" % r2)

    # ---- sync: 履歴のアトミック ----
    def ensure_log(self):
        if self.log:
            return
        self.log = "t.%s_LOG" % self.U
        self.defs.append("static %s: core.sync.AtomicU64 = core.sync.AtomicU64.new(0u64)" % self.log)
        self.defs.append("\n".join([
            "fn t.%s_ev(d: u64) -> u64 uses [] panics may" % self.uid,
            "    let o = %s.load(core.sync.Ordering.SeqCst)" % self.log,
            "    %s.store(o.wrapping_mul(10u64).wrapping_add(d), core.sync.Ordering.SeqCst)" % self.log,
            "    d",
            "end t.%s_ev" % self.uid]))

    def ev(self, d, ind=""):
        self.ensure_log()
        self.body.append("%score.mem.drop(t.%s_ev(%du64))" % (ind, self.uid, d))

    def show_log(self):
        if self.log:
            self.show("log", "%s.load(core.sync.Ordering.SeqCst)" % self.log)
            self.body.append("%s.store(0u64, core.sync.Ordering.SeqCst)" % self.log)

    def eval_order(self):
        self.ensure_log()
        f = "t.%s_%s" % (self.uid, self.fresh("mix"))
        self.defs.append("fn %s(a: u64, b: u64, c: u64) -> u64 uses [] panics may\n"
                         "    a.wrapping_mul(100u64).wrapping_add(b.wrapping_mul(10u64)).wrapping_add(c)\n"
                         "end %s" % (f, f))
        ds = self.r.sample(range(1, 10), 3)
        ev = "t.%s_ev" % self.uid
        loc = self.local("mix")
        self.body.append("let %s = %s(%s)" % (loc, f, ", ".join("%s(%du64)" % (ev, d) for d in ds)))
        self.show("mix", loc)
        a, b = self.r.sample(range(1, 10), 2)
        op = self.r.choice(["&&", "||"])
        cmp_a = self.r.choice([">", "<"])
        self.body.append("if %s(%du64) %s 4u64 %s %s(%du64) > 4u64 {" % (ev, a, cmp_a, op, ev, b))
        self.show("sc", "1u64", ind="    ")
        self.body.append("}")
        self.show_log()

    # ---- sync: Mutex<整数> ----
    def mutex_int(self):
        ty = self.r.choice(["u64", "u32", "i64", "u8"])
        m = "t.%s_%s" % (self.U, self.fresh("M"))
        v0 = self.int_lit(ty)
        self.defs.append("static %s: std.sync.Mutex<%s> = std.sync.Mutex.new(%s)" % (m, ty, lit(v0, ty)))
        bump = "t.%s_%s" % (self.uid, self.fresh("bump"))
        self.defs.append("\n".join([
            "fn %s(k: %s) -> %s uses [] panics may" % (bump, ty, ty),
            "    let mut g = %s.lock()" % m,
            "    let old = *g.get()",
            "    *g.get_mut() = old.wrapping_add(k)",
            "    old",
            "end %s" % bump]))
        tryf = "t.%s_%s" % (self.uid, self.fresh("try"))
        self.defs.append("\n".join([
            "fn %s(k: %s) -> Option<%s> uses [] panics may" % (tryf, ty, ty),
            "    let mut g = %s.lock()" % m,
            "    if *g.get() %% %s == 0%s {" % (lit(self.r.randint(2, 3), ty), ty),
            "        return None",
            "    }",
            "    *g.get_mut() = (*g.get()).wrapping_add(k)",
            "    Some(*g.get())",
            "end %s" % tryf]))
        other = None
        if self.r.random() < 0.5:
            other = "t.%s_%s" % (self.U, self.fresh("N"))
            self.defs.append("static %s: std.sync.Mutex<u64> = std.sync.Mutex.new(%s)" % (other, lit(self.int_lit("u64"), "u64")))
        use_ev = self.r.random() < 0.5
        step = [0]

        def mark(ind=""):
            if use_ev:
                step[0] = step[0] % 9 + 1
                self.ev(step[0], ind)

        for _ in range(self.r.randint(2, 7)):
            k = self.r.randint(0, 9)
            kk = lit(self.int_lit(ty) or 2, ty)
            if k == 0:
                self.body.append("{")
                g = self.local("g")
                self.body.append("    let mut %s = %s.lock()" % (g, m))
                self.body.append("    *%s.get_mut() = (*%s.get()).wrapping_add(%s)" % (g, g, kk))
                mark("    ")
                self.show("blk", "*%s.get()" % g, ty, ind="    ")
                self.body.append("}")
            elif k == 1:
                g, v = self.local("g"), self.local("v")
                self.body.append("let mut %s = %s.lock()" % (g, m))
                self.body.append("let %s = *%s.get()" % (v, g))
                self.body.append("*%s.get_mut() = %s.wrapping_mul(%s) ^ %s" % (g, v, kk, lit(self.r.randint(1, 127), ty)))
                mark()
                self.body.append("core.mem.drop(%s)" % g)
                self.show("dr", v, ty)
            elif k == 2:
                self.show("bump", "%s(%s)" % (bump, kk), ty)
            elif k == 3:
                i = self.local("i")
                n = self.r.randint(0, 6)
                self.body.append("let mut %s = 0u32" % i)
                self.body.append("while %s < %du32 {" % (i, n))
                self.body.append("    core.mem.drop(%s(%s))" % (bump, kk))
                mark("    ")
                self.body.append("    %s = %s + 1u32" % (i, i))
                self.body.append("}")
            elif k == 4:
                y = self.local("y")
                self.body.append("match %s(%s) {" % (tryf, kk))
                self.body.append("    Some(%s) => {" % y)
                self.show("try", y, ty, ind="        ")
                self.body.append("    }")
                self.body.append("    None => {")
                self.show("none", "0u64", ind="        ")
                self.body.append("    }")
                self.body.append("}")
            elif k == 5 and other:
                # 2 つを同時に持ち、離す順を変え、離したあとで逆の順に取り直す
                ga, gb = self.local("ga"), self.local("gb")
                first = [(ga, m, ty), (gb, other, "u64")]
                if self.r.random() < 0.5:
                    first.reverse()
                for g, mm, _t in first:
                    self.body.append("let mut %s = %s.lock()" % (g, mm))
                self.body.append("*%s.get_mut() = (*%s.get()).wrapping_add(%s)" % (gb, gb, lit(self.r.randint(1, 99), "u64")))
                self.body.append("*%s.get_mut() = (*%s.get()).wrapping_sub(%s)" % (ga, ga, kk))
                rel = [ga, gb]
                self.r.shuffle(rel)
                for g in rel:
                    self.body.append("core.mem.drop(%s)" % g)
                    mark()
                gb2 = self.local("gb")
                self.body.append("let %s = %s.lock()" % (gb2, other))
                self.show("oth", "*%s.get()" % gb2)
                ga2 = self.local("ga")
                self.body.append("let %s = %s.lock()" % (ga2, m))
                self.show("cur", "*%s.get()" % ga2, ty)
                self.body.append("core.mem.drop(%s)" % ga2)
                self.body.append("core.mem.drop(%s)" % gb2)
            elif k == 6:
                # 同じ名前で取り直す (前のガードは drop 済み)
                g = self.local("g")
                self.body.append("let %s = %s.lock()" % (g, m))
                self.show("rd", "*%s.get()" % g, ty)
                self.body.append("core.mem.drop(%s)" % g)
                g2 = self.local("g")
                self.body.append("let %s = %s.lock()" % (g2, m))
                self.show("rd2", "*%s.get()" % g2, ty)
                self.body.append("core.mem.drop(%s)" % g2)
            elif k == 7:
                # if の枝の中でガードを取る
                g = self.local("g")
                self.body.append("if %s(%s) %% 2%s == 0%s {" % (bump, lit(0, ty), ty, ty))
                self.body.append("    let mut %s = %s.lock()" % (g, m))
                self.body.append("    *%s.get_mut() = (*%s.get()).wrapping_add(1%s)" % (g, g, ty))
                mark("    ")
                self.body.append("} else {")
                mark("    ")
                self.show("odd", "1u64", ind="    ")
                self.body.append("}")
            elif k == 9 and ty == "u8" and self.r.random() < 0.4:
                # まれに溢れうる + (ガードを持ったままの panic。panic の文言と終了コードを比べる)
                g = self.local("g")
                self.body.append("let mut %s = %s.lock()" % (g, m))
                self.body.append("*%s.get_mut() = *%s.get() + %s" % (g, g, lit(self.r.randint(100, 255), ty)))
                self.show("pl", "*%s.get()" % g, ty)
                self.body.append("core.mem.drop(%s)" % g)
            else:
                # ガードを持ったまま、別の関数経由で別の static を読む
                g = self.local("g")
                self.body.append("let %s = %s.lock()" % (g, m))
                if other:
                    peek = "t.%s_%s" % (self.uid, self.fresh("peek"))
                    self.defs.append("fn %s() -> u64 uses [] panics may\n    let h = %s.lock()\n    *h.get()\nend %s"
                                     % (peek, other, peek))
                    self.show("o", "%s()" % peek)
                self.show("held", "*%s.get()" % g, ty)
                self.body.append("core.mem.drop(%s)" % g)
        g = self.local("g")
        self.body.append("let %s = %s.lock()" % (g, m))
        self.show("fin", "*%s.get()" % g, ty)
        self.body.append("core.mem.drop(%s)" % g)
        self.show_log()

    # ---- sync: RwLock<整数> ----
    def rwlock_int(self):
        ty = self.r.choice(["u64", "u32", "i64"])
        m = "t.%s_%s" % (self.U, self.fresh("RW"))
        self.defs.append("static %s: std.sync.RwLock<%s> = std.sync.RwLock.new(%s)" % (m, ty, lit(self.int_lit(ty), ty)))
        for _ in range(self.r.randint(1, 5)):
            k = self.r.randint(0, 2)
            if k == 0:
                r1, r2 = self.local("r"), self.local("r")
                self.body.append("let %s = %s.read()" % (r1, m))
                self.body.append("let %s = %s.read()" % (r2, m))
                self.show("r1", "*%s.get()" % r1, ty)
                self.show("r2", "*%s.get()" % r2, ty)
                order = [r1, r2]
                self.r.shuffle(order)
                for x in order:
                    self.body.append("core.mem.drop(%s)" % x)
            elif k == 1:
                w = self.local("w")
                self.body.append("{")
                self.body.append("    let mut %s = %s.write()" % (w, m))
                self.body.append("    let %s_old = *%s.get()" % (w, w))
                self.body.append("    *%s.get_mut() = %s_old.wrapping_mul(%s).wrapping_add(%s)" % (
                    w, w, lit(self.r.randint(2, 9), ty), lit(self.r.randint(1, 1000), ty)))
                self.show("wo", "%s_old" % w, ty, ind="    ")
                self.body.append("}")
            else:
                w = self.local("w")
                self.body.append("let mut %s = %s.write()" % (w, m))
                self.body.append("*%s.get_mut() = *%s.get() ^ %s" % (w, w, lit(self.r.randint(1, 255), ty)))
                self.show("wg", "*%s.get()" % w, ty)
                self.body.append("core.mem.drop(%s)" % w)
        r = self.local("r")
        self.body.append("let %s = %s.read()" % (r, m))
        self.show("rfin", "*%s.get()" % r, ty)
        self.body.append("core.mem.drop(%s)" % r)

    # ---- sync: アトミック ----
    def atomics(self):
        kind = self.r.choice(["AtomicU64", "AtomicUsize", "AtomicBool"])
        a = "t.%s_%s" % (self.U, self.fresh("AT"))
        if kind == "AtomicBool":
            cur = self.r.random() < 0.5
            L = lambda v: "true" if v else "false"
        else:
            ty = "u64" if kind == "AtomicU64" else "usize"
            cur = self.r.randint(0, 50)
            L = lambda v: "%d%s" % (v, ty)
        self.defs.append("static %s: core.sync.%s = core.sync.%s.new(%s)" % (a, kind, kind, L(cur)))
        conv = {"AtomicUsize": lambda e: "u64.from_usize(%s)" % e, "AtomicU64": lambda e: e}.get(kind)
        mask = (1 << 64) - 1

        def out(label, e):
            if conv is None:
                self.body.append("if %s {" % e)
                self.show(label + "T", "1u64", ind="    ")
                self.body.append("} else {")
                self.show(label + "F", "0u64", ind="    ")
                self.body.append("}")
            else:
                self.show(label, conv(e))

        for _ in range(self.r.randint(2, 7)):
            ops = ["load", "store", "swap", "cx"] + ([] if kind == "AtomicBool" else ["add", "add"])
            op = self.r.choice(ops)
            if kind == "AtomicBool":
                nv = self.r.random() < 0.5
            else:
                nv = self.r.choice([self.r.randint(0, 100), mask if kind == "AtomicU64" else self.r.randint(0, 1000)])
            if op == "load":
                out("ld", "%s.load(%s)" % (a, self.ordn(ORD_LOAD)))
            elif op == "store":
                self.body.append("%s.store(%s, %s)" % (a, L(nv), self.ordn(ORD_STORE)))
                cur = nv
            elif op == "swap":
                out("sw", "%s.swap(%s, %s)" % (a, L(nv), self.ordn(ORD_RMW)))
                cur = nv
            elif op == "add":
                out("fa", "%s.fetch_add(%s, %s)" % (a, L(nv), self.ordn(ORD_RMW)))
                cur = (cur + nv) & mask
            else:
                exp = cur if self.r.random() < 0.6 else (not cur if kind == "AtomicBool" else (cur + 1) & mask)
                p = self.local("p")
                self.body.append("match %s.compare_exchange(%s, %s, %s) {" % (a, L(exp), L(nv), self.ordn(ORD_RMW)))
                for arm in ("Ok", "Err"):
                    self.body.append("    %s(%s) => {" % (arm, p))
                    if conv is None:
                        self.body.append("        if %s {" % p)
                        self.show("cx" + arm + "T", "1u64", ind="            ")
                        self.body.append("        }")
                        self.show("cx" + arm, "0u64", ind="        ")
                    else:
                        self.show("cx" + arm, conv(p), ind="        ")
                    self.body.append("    }")
                self.body.append("}")
                if exp == cur:
                    cur = nv
        out("afin", "%s.load(core.sync.Ordering.SeqCst)" % a)

    # ---- sync (まれ): 構造体 + Vec の Mutex / RwLock ----
    def agg_lock(self):
        ty = "t.%sReg%d" % (self.T, self.n)
        self.n += 1
        mk = "t.%s_%s" % (self.uid, self.fresh("empty"))
        self.defs.append("type %s\n    items: std.vec.Vec<u64>\n    n: u32\nend %s" % (ty, ty))
        self.defs.append("fn %s() -> %s const uses [] panics may\n    %s {\n        items: std.vec.Vec.new()\n"
                         "        n: %s\n    }\nend %s" % (mk, ty, ty, lit(self.r.randint(0, 9), "u32"), mk))
        rw = self.r.random() < 0.5
        s = "t.%s_%s" % (self.U, self.fresh("REG"))
        kind = "RwLock" if rw else "Mutex"
        self.defs.append("static %s: std.sync.%s<%s> = std.sync.%s.new(%s())" % (s, kind, ty, kind, mk))
        acq_w = "write" if rw else "lock"
        acq_r = "read" if rw else "lock"
        for _ in range(self.r.randint(1, 3)):
            g, p = self.local("g"), self.local("s")
            self.body.append("{")
            self.body.append("    let mut %s = %s.%s()" % (g, s, acq_w))
            self.body.append("    let %s = %s.get_mut()" % (p, g))
            for _ in range(self.r.randint(0, 4)):
                self.body.append("    core.mem.drop(%s.items.push(%s))" % (p, lit(self.r.randint(0, 999), "u64")))
            self.body.append("    %s.n = %s.n.wrapping_add(%s)" % (p, p, lit(self.r.randint(1, 5), "u32")))
            self.body.append("}")
        g, p, i, acc = self.local("g"), self.local("s"), self.local("i"), self.local("acc")
        e = self.local("e")
        self.body += [
            "let %s = %s.%s()" % (g, s, acq_r),
            "let %s = %s.get()" % (p, g),
            "let mut %s = 0u64" % acc,
            "let mut %s = 0usize" % i,
            "while %s < %s.items.len() {" % (i, p),
            "    if let Some(%s) = %s.items.get(%s) {" % (e, p, i),
            "        %s = %s.wrapping_mul(31u64).wrapping_add(*%s)" % (acc, acc, e),
            "    }",
            "    %s = %s + 1usize" % (i, i),
            "}",
        ]
        self.show("rh", acc)
        self.show("rn", "%s.n" % p, "u32")
        self.show("rl", "u64.from_usize(%s.items.len())" % p)
        self.body.append("core.mem.drop(%s)" % g)

    def finish(self):
        self.defs.append("\n".join([
            "fn t.%s_show(k: &str, v: u64) -> () uses [] panics may" % self.uid,
            "    let mut s = std.string.String.new()",
            "    core.mem.drop(s.push_str(k))",
            '    core.mem.drop(s.push_str("="))',
            "    core.mem.drop(s.push_u64(v))",
            "    core.mem.drop(std.io.print_line(s.as_str()))",
            "end t.%s_show" % self.uid]))
        if self.need_showi:
            self.defs.append("\n".join([
                "fn t.%s_showi(k: &str, v: i64) -> () uses [] panics may" % self.uid,
                "    let mut s = std.string.String.new()",
                "    core.mem.drop(s.push_str(k))",
                '    core.mem.drop(s.push_str("="))',
                "    core.mem.drop(s.push_i64(v))",
                "    core.mem.drop(std.io.print_line(s.as_str()))",
                "end t.%s_showi" % self.uid]))
        return {"defs": "\n\n".join(self.defs), "body": self.body, "unsafe": False}


def gen(rng, uid):
    s = Snip(rng, uid)
    # pure の関数呼び出しは、状態 static のある断片と組み合わさると VM / native の拒否になるので控えめに
    pure = rng.random() < 0.25
    if pure:
        calls = rng.random() < 0.6
        parts = [lambda: s.chain("const", calls), lambda: s.chain("static", calls), s.agg_const]
        if calls:
            parts += [s.const_fn, s.struct_const]
    else:
        parts = [lambda: s.chain("const", False), lambda: s.chain("static", False), s.agg_const, s.static_place,
                 s.mutex_int, s.mutex_int, s.rwlock_int, s.atomics, s.atomics, s.eval_order]
    for p in rng.sample(parts, rng.randint(2, min(4, len(parts)))):
        p()
    if not pure and rng.random() < 0.08:
        s.agg_lock()
    return s.finish()


if __name__ == "__main__":
    # 自己検査: 生成が例外なく終わり、名前の接頭辞が守られていること
    import random
    import re
    for seed in range(300):
        out = gen(random.Random(seed), "q%d" % (seed % 7))
        uid = "q%d" % (seed % 7)
        for m in re.finditer(r"^(?:fn|const|static|type) (t\.[A-Za-z0-9_]+)", out["defs"], re.M):
            n = m.group(1)[2:]
            assert n.lower().startswith(uid), n
    print("ok")
