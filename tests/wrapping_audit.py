#!/usr/bin/env python3
"""Wrapping<T> の使用の監査と、素の算術へ戻す試み (w/ovf)。

  python3 tests/wrapping_audit.py count            # 数え直す (関数ごとに意図 a / 候補)
  python3 tests/wrapping_audit.py rewrite --ksn K  # 候補の関数を素の算術に直し、ksn check が通る関数だけ残す

分類 (関数単位。`core.num.Wrapping` を含む行を 1 件と数える):
  a  意図した回り込み: 関数名・パスがハッシュ・乱数・チェックサム等、または `<< >> ^ rotate_*`・単項 `-` を使う
  b  証明で素の算術に戻せる (rewrite が ksn check で確かめる。panics never なら E4004 の証明、panics may なら溢れは panic)
  c  戻せない: 範囲を示せない (checked_* か範囲型・契約が要る)。rewrite の後に残った候補
決定 29 の前の監査 (docs/wrapping-audit.md) の `wrapping_*` 1029 件・(c) 497 件は文面照合の上限値で、今は `Wrapping<T>` に直っている。
"""
import argparse, os, re, subprocess, sys, shutil, json, collections

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GROUPS = ["spec/stdlib", "selfhost", "apps", "ui", "examples", "bench", "perf", "docs/tutorial"]
INTENT_NAME = re.compile(r"hash|rng|rand|crc|adler|fnv|djb|lcg|seed|mix|checksum|digest|sha\d|md5|xorshift|splitmix|murmur|rot(l|r|ate)", re.I)
INTENT_OPS = re.compile(r"<<|>>|\^|rotate_|\(-core\.num\.Wrapping|=\s*-core\.num\.Wrapping")
FN = re.compile(r"^(\s*)(?:pub )?fn (\S+?)[\[(]")
WRAP = "core.num.Wrapping"


def ksn_files():
    for g in GROUPS:
        for d, ds, fs in os.walk(os.path.join(ROOT, g)):
            ds[:] = [x for x in ds if x not in ("target", ".git", "node_modules")]
            for f in fs:
                if f.endswith(".ksn"):
                    yield os.path.join(d, f)


def functions(lines):
    """(開始行 0 起点, 終了行, 名前, panics never か) の列。"""
    out, i = [], 0
    while i < len(lines):
        m = FN.match(lines[i])
        if m:
            ind, name = m.group(1), m.group(2)
            hdr = " ".join(lines[i:i + 4])
            pn = bool(re.search(r"panics never", hdr.split("\n")[0] if "panics" in lines[i] else hdr))
            j = i + 1
            while j < len(lines) and not (lines[j].startswith(ind + "end ") and lines[j].strip() == "end " + name):
                j += 1
            out.append((i, min(j, len(lines) - 1), name, pn))
            i = j
        i += 1
    return out


def classify(path, lines, fn):
    s, e, name, pn = fn
    body = lines[s:e + 1]
    sites = [l for l in body if WRAP in l]
    if not sites:
        return None
    intent = bool(INTENT_NAME.search(name) or INTENT_NAME.search(os.path.basename(path)) or any(INTENT_OPS.search(l) for l in sites))
    return ("a" if intent else "cand", len(sites), pn)


def count():
    rows = collections.defaultdict(lambda: collections.Counter())
    for p in ksn_files():
        lines = open(p, encoding="utf-8").read().split("\n")
        rel = os.path.relpath(p, ROOT)
        g = next(g for g in GROUPS if rel.startswith(g))
        for fn in functions(lines):
            c = classify(p, lines, fn)
            if c:
                k, n, pn = c
                rows[g][f"{k}{'_never' if pn else '_may'}"] += n
                rows[g]["total"] += n
    tot = collections.Counter()
    print("group\ttotal\ta(intent)\tcand/never\tcand/may")
    for g in GROUPS:
        r = rows[g]
        print(f"{g}\t{r['total']}\t{r['a_never'] + r['a_may']}\t{r['cand_never']}\t{r['cand_may']}")
        tot.update(r)
    print(f"TOTAL\t{tot['total']}\t{tot['a_never'] + tot['a_may']}\t{tot['cand_never']}\t{tot['cand_may']}")


# ---- 素の算術への書き換え ----

def close_of(s, i):
    """s[i] == '(' の対応する ')' の位置。"""
    d, k, instr = 0, i, False
    while k < len(s):
        ch = s[k]
        if instr:
            if ch == "\\":
                k += 1
            elif ch == '"':
                instr = False
        elif ch == '"':
            instr = True
        elif ch == "(":
            d += 1
        elif ch == ")":
            d -= 1
            if d == 0:
                return k
        k += 1
    return -1


def simple(inner):
    d, instr = 0, False
    for ch in inner:
        if instr:
            if ch == '"':
                instr = False
            continue
        if ch == '"':
            instr = True
        elif ch in "([":
            d += 1
        elif ch in ")]":
            d -= 1
        elif d == 0 and ch in " +-*/%&|^<>=!?":
            return False
    return True


def drop_parens(text):
    """`(a + b).get()` が式の頭 (`= `・`(`・`, `・`return `・行頭) にあり、直後が行末・`,`・`)`・` {` なら、`.get()` と一緒に括弧も外す (fmt の正規形)。"""
    i = 0
    while True:
        i = text.find(").get()", i)
        if i < 0:
            return text
        d, o = 0, i
        while o >= 0:
            if text[o] == ")":
                d += 1
            elif text[o] == "(":
                d -= 1
                if d == 0:
                    break
            o -= 1
        before, after = text[:o], text[i + 7:]
        if o >= 0 and re.search(r"(= |\(|, |return |if |while |^\s*)$", before.split("\n")[-1] if "\n" in before else before) is not None \
                and (after == "" or after[0] in "\n,)" or after.startswith(" {")):
            inner = text[o + 1:i]
            text = before + inner + after
            i = o
        else:
            i += 1


def strip_wrapping(text):
    new = WRAP + ".new("
    while True:
        i = text.find(new)
        if i < 0:
            break
        o = i + len(new) - 1
        c = close_of(text, o)
        if c < 0:
            return None
        inner = text[o + 1:c]
        text = text[:i] + (inner if simple(inner) else "(" + inner + ")") + text[c + 1:]
    text = re.sub(re.escape(WRAP) + r"<([^<>]*)>", r"\1", text)
    text = drop_parens(text)
    text = text.replace(".get()", "")
    return None if WRAP in text else text


def run_check(ksn, pkg):
    subprocess.run([ksn, "fmt"], cwd=pkg, capture_output=True, text=True, timeout=1800)
    r = subprocess.run([ksn, "check"], cwd=pkg, capture_output=True, text=True, timeout=1800)
    errs = re.findall(r"^(\S+?\.ksn):(\d+):\d+: (E\d+)", r.stdout + r.stderr, re.M)
    return r.returncode, errs, r.stdout + r.stderr


def kir_ok(ksn, pkg, fqn):
    """`ksn kir FQN` が下ろせるか (KIR の検算器 kverify まで通るか。TAST の証明だけでは E9040 になる形がある)。"""
    r = subprocess.run([ksn, "kir", fqn], cwd=pkg, capture_output=True, text=True, timeout=300)
    return r.returncode == 0, (r.stdout + r.stderr)[:200]


def rewrite(ksn, groups, only):
    res = collections.Counter()
    pkgs = []
    for g in groups:
        for d, ds, fs in os.walk(os.path.join(ROOT, g)):
            ds[:] = [x for x in ds if x not in ("target", ".git")]
            if "kasane.toml" in fs:
                pkgs.append(d)
    for pkg in sorted(pkgs):
        rel = os.path.relpath(pkg, ROOT)
        if only and only not in rel:
            continue
        rc, errs, out = run_check(ksn, pkg)
        if rc != 0 and "E9022" in out:
            # 依存を書き換えたあとの lock の hash 不一致。作業中だけ更新する (終わりに lock は git checkout で戻す)。
            subprocess.run([ksn, "update"], cwd=pkg, capture_output=True, text=True)
            rc, errs, out = run_check(ksn, pkg)
        if rc != 0:
            print(f"SKIP {rel}: ベースの check が通らない: {out[:200]}")
            continue
        orig, cand = {}, {}  # path -> lines, path -> [(s, e, name, pn, new_lines)]
        for d, ds, fs in os.walk(pkg):
            # 入れ子のパッケージはそれ自身の回で扱う (親の check では確かめられない)。
            ds[:] = [x for x in ds if x != "target" and not os.path.exists(os.path.join(d, x, "kasane.toml"))]
            for f in fs:
                if not f.endswith(".ksn"):
                    continue
                p = os.path.join(d, f)
                lines = open(p, encoding="utf-8").read().split("\n")
                orig[p] = lines
                for fn in functions(lines):
                    c = classify(p, lines, fn)
                    # 入れ子の (impl の) 関数は FQN が分からず KIR の確かめができないので触らない。
                    if c and c[0] == "cand" and not lines[fn[0]].startswith(" "):
                        new = strip_wrapping("\n".join(lines[fn[0]:fn[1] + 1]))
                        if new is not None:
                            cand.setdefault(p, []).append((fn, new.split("\n"), c[1]))
        if not cand:
            continue
        base_ok = {t[0][2] for v in cand.values() for t in v if kir_ok(ksn, pkg, t[0][2])[0]}
        alive = {p: list(v) for p, v in cand.items()}
        failed = collections.defaultdict(list)
        for _ in range(12):
            for p, lines in orig.items():
                out = list(lines)
                for (fn, new, _n) in alive.get(p, []):
                    out[fn[0]:fn[1] + 1] = new
                open(p, "w", encoding="utf-8").write("\n".join(out))
            rc, errs, out = run_check(ksn, pkg)
            bad = set()
            if rc == 0:
                # check は通った。KIR まで下ろせるかを、元は下ろせた関数について確かめる。
                kres = {t[0][2]: kir_ok(ksn, pkg, t[0][2]) for v in alive.values() for t in v if t[0][2] in base_ok}
                fails = {n for n, (ok, _m) in kres.items() if not ok}
                own = {n for n in fails if "呼び先" not in kres[n][1]} or fails
                if not own:
                    break
                for p, v in alive.items():
                    for t in v:
                        if t[0][2] in own:
                            bad.add((p, t[0][0], "KIR"))
                errs = []
            else:
                pass
            for f, ln, code in errs:
                p = f if os.path.isabs(f) else os.path.join(pkg, f)
                p = os.path.normpath(p)
                for (fn, new, n) in alive.get(p, []):
                    if fn[0] + 1 <= int(ln) <= fn[1] + 1:
                        bad.add((p, fn[0], code))
            if not bad:
                print(f"WARN {rel}: 関数に帰せないエラー。全部戻す: {out[:300]}")
                alive = {}
                continue
            for p, s, code in bad:
                for t in alive[p]:
                    if t[0][0] == s:
                        failed[p].append((t[0][2], code, t[2]))
                alive[p] = [t for t in alive[p] if t[0][0] != s]
        else:
            alive = {}
        for p, lines in orig.items():
            out = list(lines)
            for (fn, new, _n) in alive.get(p, []):
                out[fn[0]:fn[1] + 1] = new
            open(p, "w", encoding="utf-8").write("\n".join(out))
        rc, _e, out = run_check(ksn, pkg)
        if rc != 0:
            print(f"ERR {rel}: 最終 check 失敗。全部戻す: {out[:300]}")
            for p, lines in orig.items():
                open(p, "w", encoding="utf-8").write("\n".join(lines))
            continue
        done = sum(t[2] for v in alive.values() for t in v)
        left = collections.Counter()
        for p, v in failed.items():
            for (name, code, n) in v:
                left[code] += n
                print(f"  残す {os.path.relpath(p, ROOT)} {name} {code} ({n})")
        print(f"{rel}: 戻した {done} 件 / 残した {sum(left.values())} 件 {dict(left)}")
        res["done"] += done
        res["left"] += sum(left.values())
    print("TOTAL", dict(res))


def rewrite_std(ksn):
    """spec/stdlib は実行体に埋め込まれるので、書き換え → cargo build → `ksn check-stdlib` を繰り返す。"""
    env = dict(os.environ)
    def check():
        b = subprocess.run(["cargo", "build", "--profile", "dev-fast", "--quiet"], cwd=os.path.join(ROOT, "stage0"), env=env, capture_output=True, text=True)
        if b.returncode != 0:
            return None, b.stderr[-300:]
        r = subprocess.run([ksn, "check-stdlib"], capture_output=True, text=True)
        return re.findall(r"^(\S+?\.ksn):(\d+):\d+: (E\d+)", r.stdout + r.stderr, re.M), r.stdout + r.stderr
    base, out = check()
    if base:
        print("ベースの check-stdlib が通らない", base[:3]); return
    orig, alive = {}, {}
    for p in ksn_files():
        rel = os.path.relpath(p, ROOT)
        if not rel.startswith("spec/stdlib"):
            continue
        lines = open(p, encoding="utf-8").read().split("\n")
        orig[p] = lines
        for fn in functions(lines):
            c = classify(p, lines, fn)
            if c and c[0] == "cand":
                new = strip_wrapping("\n".join(lines[fn[0]:fn[1] + 1]))
                if new is not None:
                    alive.setdefault(p, []).append((fn, new.split("\n"), c[1]))
    left = collections.Counter()
    for _ in range(14):
        for p, lines in orig.items():
            out = list(lines)
            for (fn, new, _n) in alive.get(p, []):
                out[fn[0]:fn[1] + 1] = new
            open(p, "w", encoding="utf-8").write("\n".join(out))
        errs, out = check()
        if errs is None:
            print("build 失敗", out); return
        if not errs:
            break
        bad = set()
        for f, ln, code in errs:
            for p in alive:
                if p.endswith(f) or f.endswith(os.path.relpath(p, os.path.join(ROOT, "spec/stdlib"))):
                    for (fn, new, n) in alive[p]:
                        if fn[0] + 1 <= int(ln) <= fn[1] + 1:
                            bad.add((p, fn[0], code))
        if not bad:
            print("帰せないエラー", out[:500]); return
        for p, s0, code in bad:
            for t in alive[p]:
                if t[0][0] == s0:
                    left[code] += t[2]
                    print(f"  残す {os.path.relpath(p, ROOT)} {t[0][2]} {code} ({t[2]})")
            alive[p] = [t for t in alive[p] if t[0][0] != s0]
    for p, lines in orig.items():
        out = list(lines)
        for (fn, new, _n) in alive.get(p, []):
            out[fn[0]:fn[1] + 1] = new
        open(p, "w", encoding="utf-8").write("\n".join(out))
    errs, out = check()
    print("最終 check-stdlib:", "通った" if errs == [] else out[:300])
    done = sum(t[2] for v in alive.values() for t in v)
    print("stdlib: 戻した", done, "残した", dict(left))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["count", "rewrite", "rewrite-std"])
    ap.add_argument("--ksn")
    ap.add_argument("--groups", default=",".join(GROUPS[1:]))
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    if a.cmd == "count":
        count()
    elif a.cmd == "rewrite-std":
        rewrite_std(a.ksn)
    else:
        rewrite(a.ksn, a.groups.split(","), a.only)
