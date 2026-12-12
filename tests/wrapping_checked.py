#!/usr/bin/env python3
"""Wrapping<T> の候補を `checked_*` に書き換える (w/ovf2)。

  python3 tests/wrapping_checked.py --ksn K [--only PATH] [--groups selfhost,apps,...]

wrapping_audit.py の候補の関数ごと、(1) Wrapping を外して素の算術にし (strip_wrapping)、(2) `ksn check` の E4004 が指す式のうち
`let x = A op B` / `x = A op B` / `return Ok(A op B)` / `Ok(A op B)` / `Some(A op B)` の形を
`match A.checked_op(B) { Some(v) => v  None => return Err(溢れ) }` にする。関数の戻り値が
`Result<_, E>` (E は alloc.alloc.AllocError か、`Alloc(alloc.alloc.AllocError)` 変種のある列挙型) か `Option<_>` のときだけ。
形が合わない・check や KIR が通らない関数は元の Wrapping に戻す (関数単位)。溢れは AllocError コード 2 (標準ライブラリの算術溢れの約束)。
"""
import argparse, collections, os, re, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wrapping_audit as wa

OPS = {"+": "checked_add", "-": "checked_sub", "*": "checked_mul"}
ALLOC = "alloc.alloc.AllocError { code: 2u32 }"


def ret_type(header):
    m = re.search(r"\) -> (.*?) uses ", header)
    return m.group(1) if m else None


def split_result(t):
    """`Result<T, E>` の E (最後の最上位のカンマの右)。"""
    if not t.startswith("Result<") or not t.endswith(">"):
        return None
    inner, d, last = t[7:-1], 0, -1
    for i, ch in enumerate(inner):
        if ch in "<(":
            d += 1
        elif ch in ">)":
            d -= 1
        elif ch == "," and d == 0:
            last = i
    return inner[last + 1:].strip() if last >= 0 else None


def split_ops(e):
    """最上位の `+ - *` で割った (被演算子の列, 演算子の列)。ほかの演算子・括弧だけの項があれば None。"""
    d, cuts = 0, []
    for i, ch in enumerate(e):
        if ch in "([{":
            d += 1
        elif ch in ")]}":
            d -= 1
        elif d == 0 and ch == ",":
            return None
        elif d == 0 and ch in "+-*" and i > 0 and e[i - 1] == " " and e[i + 1:i + 2] == " ":
            cuts.append(i)
    if not cuts or re.search(r"[<>&|^%/!]|==", re.sub(r"->", "", re.sub(r"\([^()]*\)", "", e))):
        return None
    ops, xs, last = [], [], 0
    for i in cuts:
        xs.append(e[last:i].strip())
        ops.append(e[i])
        last = i + 1
    xs.append(e[last:].strip())
    if any(not x or x.startswith("-") or x.startswith("(") or re.search(r"[:=]|\b(let|return|if|match)\b", x) for x in xs):
        return None
    return xs, ops


def steps_of(xs, ops):
    """優先順位 (`*` が先) に従う (式, 演算子, 式) の手順。最後の項が結果。"""
    st, n = [], [0]

    def tmp():
        n[0] += 1
        return f"ck{n[0]}"

    xs, ops = list(xs), list(ops)
    for pri in ("*", "+-"):
        i = 0
        while i < len(ops):
            if ops[i] in pri:
                t = tmp()
                st.append((t, xs[i], ops[i], xs[i + 1]))
                xs[i:i + 2] = [t]
                del ops[i]
            else:
                i += 1
    return st, xs[0]


def convert(line, err):
    """1 行の文を checked 形にした複数行。できなければ None。"""
    m = re.match(r"^(\s*)(let mut \w+ = |let \w+ = |\w[\w.]* = |return Ok\(|return Some\(|Ok\(|Some\(|)(.+?)(\)?)$", line)
    if not m:
        return None
    ind, head, expr, tail = m.groups()
    wrapped = head.endswith("(")
    if wrapped and tail != ")":
        return None
    if not wrapped and tail == ")":
        expr, tail = expr + ")", ""
    if expr.startswith("(") and expr.endswith(")") and split_ops(expr[1:-1]):
        expr = expr[1:-1]
    sp = split_ops(expr)
    if not sp:
        return None
    st, final = steps_of(*sp)
    none = "return None" if err == "None" else f"return {err}"
    out = []
    if len(st) == 1 and not wrapped:
        t, a, op, b = st[0]
        return [f"{ind}{head}match {a}.{OPS[op]}({b}) {{", f"{ind}    Some(ck) => ck", f"{ind}    None => {none}", f"{ind}}}"]
    for t, a, op, b in st:
        out += [f"{ind}let {t} = match {a}.{OPS[op]}({b}) {{", f"{ind}    Some(ck) => ck", f"{ind}    None => {none}", f"{ind}}}"]
    out.append(f"{ind}{head}{final}{tail}" + (")" if wrapped and not tail else ""))
    return out


CK = [0]


def operand_extent(line, col):
    """col (1 起点) から始まる `A op B ...` の式の終わり (最上位の `,` `)` `]` `{`・比較・論理演算子の手前)。"""
    i, d = col - 1, 0
    while i < len(line):
        ch = line[i]
        if ch in "([":
            d += 1
        elif ch in ")]":
            if d == 0:
                break
            d -= 1
        elif ch == "{":
            if d == 0:
                break
            d += 1
        elif ch == "}":
            if d == 0:
                break
            d -= 1
        elif d == 0 and (ch == "," or re.match(r" (<=|>=|<|>|==|!=|&&|\|\||=>)", line[i:])):
            break
        i += 1
    return line[col - 1:i].rstrip()


def hoist(lines, ln, col, err):
    """行 ln の col から始まる式を、直前の行の `let ckN = match ..checked..` に出す。挿入した行数 (できなければ None)。"""
    line = lines[ln - 1]
    if re.search(r"&&|\|\||^\s*(while|\}|else)\b", line) or re.match(r"^\s*\} else", line):
        return None
    e = operand_extent(line, col)
    sp = split_ops(e)
    if not sp:
        return None
    st, final = steps_of(*sp)
    CK[0] += 1
    ren = {t: f"ck{CK[0]}x{t[2:]}" for t, *_ in st}
    final = ren.get(final, final)
    ind = re.match(r"\s*", line).group(0)
    none = "return None" if err == "None" else f"return {err}"
    out = []
    for t, a, op, b in st:
        a, b = ren.get(a, a), ren.get(b, b)
        out += [f"{ind}let {ren[t]} = match {a}.{OPS[op]}({b}) {{", f"{ind}    Some(ck) => ck", f"{ind}    None => {none}", f"{ind}}}"]
    lines[ln - 1] = line[:col - 1] + final + line[col - 1 + len(e):]
    at = statement_start(lines, ln - 1)
    ind2 = re.match(r"\s*", lines[at]).group(0)
    out = [ind2 + o[len(ind):] for o in out]
    lines[at:at] = out
    return at, len(out)


def statement_start(lines, idx):
    """lines[idx] が括弧・配列・構造体リテラルの途中なら、その式を始める行の添字 (そうでなければ idx)。"""
    top = idx
    while top > 0 and not lines[top].startswith("fn "):
        top -= 1
    stack = []  # (行の添字, ブロックの `{` か)
    for i in range(top, idx):
        t = re.sub(r'"(\\.|[^"\\])*"|' + "'(\\\\.|[^'\\\\])'", '""', lines[i])
        for k, ch in enumerate(t):
            if ch in "([{":
                head = t[:k + 1]
                block = ch == "{" and bool(re.search(r"(^\s*(\} else |else |if |while |for |loop|match |unsafe )|=> *\{$|\) *(uses|->).*$|panics .*$)", head))
                stack.append((i, block))
            elif ch in ")]}" and stack:
                stack.pop()
    for i, block in stack:
        if not block:
            return i
    return idx


def cur_index(ins, ln):
    """元の行 ln (1 起点) の今の添字。ins は適用順の (その時の添字, 増えた行数)。"""
    idx = ln - 1
    for cp, n in ins:
        if cp <= idx:
            idx += n
    return idx


def convert_at(lines, ln, col, err, ins):
    """行 ln の E4004 を直す。文の形ならその場で、そうでなければ文の頭へ持ち上げる (下の行から直す)。"""
    idx = cur_index(ins, ln)
    new = convert(lines[idx], err)
    if new is not None:
        lines[idx:idx + 1] = new
        ins.append((idx, len(new) - 1))
        return True
    r = hoist(lines, idx + 1, col, err)
    if r is None:
        return False
    ins.append(r)
    return True


def err_expr(header, allocs):
    rt = ret_type(header)
    if rt is None:
        return None
    if rt.startswith("Option<"):
        return "None"
    e = split_result(rt)
    if e is None:
        return None
    if e == "alloc.alloc.AllocError":
        return f"Err({ALLOC})"
    if e == "std.io.Error":
        return "Err(std.io.Error { kind: std.io.ErrorKind.InvalidInput, code: 0i32 })"
    if e == "std.datetime.Error":
        return "Err(std.datetime.Error.OutOfRange(0usize))"
    if e in allocs:
        return f"Err({e}.Alloc({ALLOC}))"
    return None


def alloc_enums(pkg):
    out = set()
    for root in {pkg, os.path.dirname(pkg), wa.ROOT}:
        for d, ds, fs in os.walk(root):
            ds[:] = [x for x in ds if x not in ("target", ".git", "node_modules", "bench", "docs", "tests")]
            if d.count(os.sep) - root.count(os.sep) > 3:
                ds[:] = []
            for f in fs:
                if f.endswith(".ksn"):
                    t = open(os.path.join(d, f), encoding="utf-8").read()
                    for m in re.finditer(r"^enum (\S+) .*?\n((?:    .*\n)+)end ", t, re.M):
                        if "Alloc(alloc.alloc.AllocError)" in m.group(2):
                            out.add(m.group(1))
        if root == wa.ROOT:
            break
    return out


def run_check(ksn, pkg):
    subprocess.run([ksn, "fmt"], cwd=pkg, capture_output=True, text=True, timeout=1800)
    r = subprocess.run([ksn, "check"], cwd=pkg, capture_output=True, text=True, timeout=1800)
    errs = re.findall(r"^(\S+?\.ksn):(\d+):(\d+): (E\d+)", r.stdout + r.stderr, re.M)
    return r.returncode, errs, r.stdout + r.stderr


def region(lines, name):
    for fn in wa.functions(lines):
        if fn[2] == name:
            return fn
    return None


def run(ksn, pkg):
    rel = os.path.relpath(pkg, wa.ROOT)
    rc, errs, out = run_check(ksn, pkg)
    # E9022 (依存の hash 不一致) は `ksn update` で作業中だけ直す (終わりに lock は git checkout で戻す)。E9062/E9071 の受け入れは利用者の仕事なので自動化しない: 依存の公開関数を変えたあとの下流は、依存される側を最後に直す順で回す。
    for _ in range(4):
        if rc == 0 or not re.search(r"E9022|E9048", out):
            break
        subprocess.run([ksn, "update"], cwd=pkg, capture_output=True, text=True)
        rc, errs, out = run_check(ksn, pkg)
    if rc != 0:
        print(f"SKIP {rel}: ベースの check が通らない: {out[:120]}")
        return 0, 0
    allocs = alloc_enums(pkg)
    origs, cur = {}, {}  # path -> 元の行 / 今の行
    cands = {}  # (path, name) -> (元の本体, 件数)
    for d, ds, fs in os.walk(pkg):
        ds[:] = [x for x in ds if x != "target" and not os.path.exists(os.path.join(d, x, "kasane.toml"))]
        for f in fs:
            if not f.endswith(".ksn"):
                continue
            p = os.path.join(d, f)
            lines = open(p, encoding="utf-8").read().split("\n")
            origs[p] = lines
            for fn in wa.functions(lines):
                c = wa.classify(p, lines, fn)
                if c and c[0] == "cand" and not lines[fn[0]].startswith(" "):
                    if err_expr(lines[fn[0]], allocs) is None:
                        continue
                    cands[(p, fn[2])] = ("\n".join(lines[fn[0]:fn[1] + 1]), c[1])
    if not cands:
        return 0, 0
    base_ok = {n for (_, n) in cands if wa.kir_ok(ksn, pkg, n)[0]}
    alive = set(cands)
    for p in origs:
        cur[p] = list(origs[p])
    # 初期: 候補を素の算術に
    for (p, n) in list(alive):
        new = wa.strip_wrapping(cands[(p, n)][0])
        r = region(cur[p], n)
        if new is None or r is None:
            alive.discard((p, n))
            continue
        cur[p][r[0]:r[1] + 1] = new.split("\n")

    def write():
        for p, ls in cur.items():
            open(p, "w", encoding="utf-8").write("\n".join(ls))

    def revert(p, n):
        r = region(cur[p], n)
        cur[p][r[0]:r[1] + 1] = cands[(p, n)][0].split("\n")
        alive.discard((p, n))

    for _round in range(14):
        write()
        rc, errs, out = run_check(ksn, pkg)
        for p in cur:  # fmt 後の行を読み直す
            cur[p] = open(p, encoding="utf-8").read().split("\n")
        if rc == 0:
            bad = [(p, n) for (p, n) in alive if n in base_ok and not wa.kir_ok(ksn, pkg, n)[0]]
            if not bad:
                break
            for p, n in bad:
                revert(p, n)
            continue
        if not errs:
            print(f"WARN {rel}: 帰せないエラー。全部戻す: {out[:200]}")
            alive.clear()
            for p in list(cur):
                cur[p] = list(origs[p])
            break
        touched = set()
        by_fn = collections.defaultdict(list)
        for f, ln, col, code in errs:
            p = os.path.normpath(f if os.path.isabs(f) else os.path.join(pkg, f))
            if p not in cur:
                continue
            hit = next(((p, fn[2]) for fn in wa.functions(cur[p]) if fn[0] + 1 <= int(ln) <= fn[1] + 1 and (p, fn[2]) in alive), None)
            if hit is None:
                print(f"WARN {rel}: 候補の外のエラー {f}:{ln} {code}")
                continue
            by_fn[hit].append((int(ln), int(col), code))
        if not by_fn:
            alive.clear()
            for p in list(cur):
                cur[p] = list(origs[p])
            break
        dead = set()
        for (p, n), es in by_fn.items():
            if any(code != "E4004" for _, _, code in es):
                bad = [c for _, _, c in es if c != "E4004"][0]
                print(f"    断念 {n}: {bad} {next((l[:150] for l in out.split(chr(10)) if bad + ':' in l), '')}")
                dead.add((p, n))
        # 行番号がずれないよう、ファイルごとに下の行から直す。
        work = sorted(((p, ln, col, n) for (p, n), es in by_fn.items() if (p, n) not in dead for ln, col, _ in set(es)), key=lambda t: (t[0], -t[1], -t[2]))
        ins = collections.defaultdict(list)
        for p, ln, col, n in work:
            if (p, n) in dead:
                continue
            r = region(cur[p], n)
            ee = err_expr(cur[p][r[0]], allocs)
            if not convert_at(cur[p], ln, col, ee, ins[p]):
                print(f"    断念 {n}: {cur[p][cur_index(ins[p], ln)].strip()[:90]}")
                dead.add((p, n))
        for p, n in dead:
            revert(p, n)
    else:
        for (p, n) in list(alive):
            revert(p, n)
    write()
    rc, errs, out = run_check(ksn, pkg)
    if rc != 0:
        print(f"ERR {rel}: 最終 check 失敗。全部戻す: {out[:200]}")
        for p, ls in origs.items():
            open(p, "w", encoding="utf-8").write("\n".join(ls))
        return 0, 0
    done = sum(cands[k][1] for k in alive)
    print(f"{rel}: checked 化 {done} 件 ({len(alive)} 関数) / 候補 {sum(v[1] for v in cands.values())} 件")
    for k in sorted(set(cands) - alive):
        print(f"  残す {os.path.relpath(k[0], wa.ROOT)} {k[1]}")
    return done, len(alive)


def run_std(ksn):
    """spec/stdlib 用。書き換え → cargo build --release → `ksn check-stdlib` (E0020 は `--fix` の結果を写す) を繰り返す。"""
    import glob, shutil
    env = dict(os.environ)
    stage0 = os.path.join(wa.ROOT, "stage0")
    root = os.path.join(wa.ROOT, "spec/stdlib")

    def check():
        b = subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=stage0, env=env, capture_output=True, text=True)
        if b.returncode != 0:
            print("build 失敗", b.stderr[-300:])
            return None
        for _ in range(3):
            r = subprocess.run([ksn, "check-stdlib"], capture_output=True, text=True, cwd=wa.ROOT)
            out = r.stdout + r.stderr
            if "E0020" not in out:
                break
            subprocess.run([ksn, "check-stdlib", "--fix"], capture_output=True, text=True, cwd=wa.ROOT)
            hit = re.findall(r"(/\S*?/stdlib-[0-9a-f]+/(\S+?\.ksn)):\d+:\d+: E0020", out)
            for cache, rel in set(hit):
                shutil.copyfile(cache, os.path.join(root, rel))
            return "fmt"
        return re.findall(r"stdlib-[0-9a-f]+/(\S+?\.ksn):(\d+):(\d+): (E\d+)", out), out

    origs, cur, cands = {}, {}, {}
    for p in wa.ksn_files():
        if not os.path.relpath(p, wa.ROOT).startswith("spec/stdlib"):
            continue
        lines = open(p, encoding="utf-8").read().split("\n")
        origs[p] = lines
        cur[p] = list(lines)
        for fn in wa.functions(lines):
            c = wa.classify(p, lines, fn)
            if c and c[0] == "cand" and not lines[fn[0]].startswith(" ") and err_expr(lines[fn[0]], set()) is not None:
                cands[(p, fn[2])] = ("\n".join(lines[fn[0]:fn[1] + 1]), c[1])
    alive = set(cands)
    for (p, n) in list(alive):
        new = wa.strip_wrapping(cands[(p, n)][0])
        r = region(cur[p], n)
        if new is None or r is None:
            alive.discard((p, n))
            continue
        cur[p][r[0]:r[1] + 1] = new.split("\n")

    def write():
        for p, ls in cur.items():
            open(p, "w", encoding="utf-8").write("\n".join(ls))

    def revert(p, n):
        r = region(cur[p], n)
        cur[p][r[0]:r[1] + 1] = cands[(p, n)][0].split("\n")
        alive.discard((p, n))

    for _round in range(10):
        write()
        subprocess.run([ksn, "fmt", root], capture_output=True, text=True)  # パッケージ外の指定モード (spec/stdlib を正規形に)
        for p in cur:
            cur[p] = open(p, encoding="utf-8").read().split("\n")
        res = check()
        print(f"  round {_round}: " + ("fmt" if res == "fmt" else "build 失敗" if res is None else f"{len(res[0])} errors {sorted({c for _, _, _, c in res[0]})}"), flush=True)
        if res is None:
            return
        if res == "fmt":
            for p in cur:
                cur[p] = open(p, encoding="utf-8").read().split("\n")
            continue
        errs, out = res
        if not errs:
            break
        by_fn = collections.defaultdict(list)
        for f, ln, col, code in errs:
            p = os.path.join(root, f)
            hit = next(((p, fn[2]) for fn in wa.functions(cur[p]) if fn[0] + 1 <= int(ln) <= fn[1] + 1 and (p, fn[2]) in alive), None) if p in cur else None
            if hit is None:
                print(f"WARN 候補の外のエラー {f}:{ln} {code}")
                continue
            by_fn[hit].append((int(ln), int(col), code))
        if not by_fn:
            print(out[:500])
            break
        dead = set()
        for (p, n), es in by_fn.items():
            if any(code != "E4004" for _, _, code in es):
                print(f"    断念 {n}: {[c for _, _, c in es if c != 'E4004'][0]}")
                dead.add((p, n))
        work = sorted(((p, ln, col, n) for (p, n), es in by_fn.items() if (p, n) not in dead for ln, col, _ in set(es)), key=lambda t: (t[0], -t[1], -t[2]))
        ins = collections.defaultdict(list)
        for p, ln, col, n in work:
            if (p, n) in dead:
                continue
            r = region(cur[p], n)
            if not convert_at(cur[p], ln, col, err_expr(cur[p][r[0]], set()), ins[p]):
                print(f"    断念 {n}: {cur[p][cur_index(ins[p], ln)].strip()[:90]}")
                dead.add((p, n))
        for p, n in dead:
            revert(p, n)
    else:
        for (p, n) in list(alive):
            revert(p, n)
    write()
    print("stdlib: checked 化", sum(cands[k][1] for k in alive), "件 /", len(alive), "関数; 残す:")
    for k in sorted(set(cands) - alive):
        print("  ", os.path.relpath(k[0], root), k[1])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ksn", required=True)
    ap.add_argument("--groups", default=",".join(wa.GROUPS[1:]))
    ap.add_argument("--only", default="")
    ap.add_argument("--std", action="store_true", help="spec/stdlib を直す (ksn は release ビルドの写しではなく target/release/ksn)")
    a = ap.parse_args()
    if a.std:
        return run_std(a.ksn)
    pkgs = []
    for g in a.groups.split(","):
        for d, ds, fs in os.walk(os.path.join(wa.ROOT, g)):
            ds[:] = [x for x in ds if x not in ("target", ".git")]
            if "kasane.toml" in fs:
                pkgs.append(d)
    tot = [0, 0]
    order = ["selfhost/borrow", "selfhost/effects", "selfhost/lower", "selfhost/emit", "selfhost/fmt", "selfhost/types", "selfhost/resolve", "selfhost/parse"]
    def key(d):
        rel = os.path.relpath(d, wa.ROOT)
        g = 2 if rel.startswith("selfhost") else 1 if rel.startswith("ui") else 0  # 利用する側 (examples・apps) から、ui、selfhost の順
        r = next((i for i, o in enumerate(order) if rel == o), -1)
        return (g, r, -rel.count("/"), rel)
    for pkg in sorted(pkgs, key=key):
        if a.only and a.only not in os.path.relpath(pkg, wa.ROOT):
            continue
        d, f = run(a.ksn, pkg)
        tot[0] += d
        tot[1] += f
    print("TOTAL checked 化", tot[0], "件 /", tot[1], "関数")


if __name__ == "__main__":
    main()
