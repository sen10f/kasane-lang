#!/usr/bin/env python3
"""fuzz3: 参照実行器 kir_exec・VM・ネイティブを比べる差分ファジング (信頼の変換 5.6。基準は木走査ではなく kir_exec)。

生成器は tools/fuzz/gen3/<area>.py に置き、gen(rng, uid) -> {'defs', 'body', 'unsafe'} を定義する。
1〜3 個の断片を t.main にまとめ、ksn fix → ksn fmt → ksn check を通ったものを
`ksn run --engine=vm` (隠しの `KSN_REF_ENGINE=kir_exec` つきなら参照実行器 kir_exec: `ref`) / `ksn run --engine=vm` (`vm`) /
`ksn build --release` の実行ファイル (`native`) で走らせ、終了コード・stdout・stderr の panic 行 ('panic:' / 'Error:') を比べる。基準は kir_exec。
`--legs build,noattr` で比べる組を足せる: `build` = `ksn build` (デバッグ。O1)、`noattr` = `build --release` に隠しの `KSN_LLVM_NO_ATTRS=1` (属性なし)。
kir_exec の隠しの切り替えと `noattr` は feature `test-hooks` の ksn だけで効くので、`--ref-ksn` にその ksn を渡す (既定は `--ksn`)。
--never (段 1b の FZ): unsafe の断片は使わず、main の core.check.eq を oracle の出力に替え、fix (効果を足す) の後で
main を `panics never` にして check する (先に生成器の関数も全部 never にして試し、通らなければ main だけ)。check を通ったのに実行系が 101 で終わったものを、G4 の健全性の不具合として
found3/ に書く (102 は深さの上限 G5 なので数えない)。
標準ライブラリのみ (python3 -I で動く)。
"""
import argparse
import importlib.util
import itertools
import json
import multiprocessing
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import traceback

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wrapconv  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
GEN_DIR = os.path.join(HERE, "gen3")
# CPU 10/11 は不安定なので避ける (fuzz.py と同じ)。taskset が無い環境ではそのまま起動する。
TASKSET = ["taskset", "-c", "0-9,12-31"] if shutil.which("taskset") else []
ENGINES = ["ref", "vm", "native"]  # `--legs` で build・noattr が足される (main)
LEGS = ("build", "noattr")
TOML = '[package]\nname = "t"\nversion = "0.1.0"\nedition = 1\nentry = "t.main"\n'
TOML_UNSAFE = '\n[unsafe]\nmodules = ["t"]\n'
# 手書き Drop があるのに KIR に下ろせないとき、ref も vm も KIR で走らせられず rc=1 で断る。
KIR_REFUSAL = "which only the KIR engine runs"
DIAG_RE = re.compile(r"\b([EW]\d{4})\b")
ORACLE_BAD = re.compile(r"(?m)_oracle\d+=0$")

# ワーカーごとの設定 (initializer で埋める)
CFG = {}
GENS = {}


def load_generators(gen_dir, want=None):
    """gen3/*.py を 1 本ずつ読み込む。1 本の失敗で他を止めない。(gens, errors) を返す。"""
    gens, errors = {}, {}
    if not os.path.isdir(gen_dir):
        return gens, errors
    for fn in sorted(os.listdir(gen_dir)):
        if not fn.endswith(".py") or fn.startswith("_"):
            continue
        area = fn[:-3]
        if want and area not in want:
            continue
        try:
            spec = importlib.util.spec_from_file_location("gen3_" + area, os.path.join(gen_dir, fn))
            mod = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(mod)
            if not callable(getattr(mod, "gen", None)):
                raise AttributeError("gen(rng, uid) がない")
            gens[area] = mod.gen
        except Exception as e:  # 作りかけの生成器もある
            errors[area] = "%s: %s" % (type(e).__name__, e)
    return gens, errors


def sh(cmd, cwd, timeout, env=None):
    """(rc, stdout, stderr) を返す。時間切れは rc=None。`env` は足す環境変数。"""
    try:
        p = subprocess.run(TASKSET + cmd, cwd=cwd, capture_output=True, timeout=timeout,
                           env=dict(os.environ, **env) if env else None)
    except subprocess.TimeoutExpired as e:
        return None, (e.stdout or b"").decode(errors="replace"), (e.stderr or b"").decode(errors="replace")
    return p.returncode, p.stdout.decode(errors="replace"), p.stderr.decode(errors="replace")


# ---- 断片 → プログラム ----

def split_defs(defs):
    """defs を空行で区切った最上位定義の並びにする。"""
    return [d.strip("\n") for d in re.split(r"\n\s*\n", defs or "") if d.strip()]


def make_snippets(seed, idx, areas):
    """(seed, idx) から断片を決める。断片ごとに別の乱数を使い、縮小で断片を消しても他は変わらない。"""
    rng = random.Random("%d-%d" % (seed, idx))
    snips = []
    for j in range(rng.randint(1, 3)):
        area = rng.choice(areas)
        uid = "%s%d" % ("abc"[j], idx % 1000)
        try:
            s = GENS[area](random.Random("%d-%d-%d" % (seed, idx, j)), uid)
            snips.append({"area": area, "uid": uid, "defs": split_defs(s.get("defs", "")),
                          "body": [l for l in s.get("body", []) if l.strip()],
                          "unsafe": bool(s.get("unsafe")), "droplog": bool(s.get("droplog"))})
        except Exception:
            snips.append({"area": area, "gen_error": traceback.format_exc(limit=3)})
    return snips


def never_line(l, n):
    """`core.check.eq(a, b)` (panic する) を `<n>` 番の oracle の出力 (行の並び) に替える。ほかの行はそのまま。"""
    m = re.match(r"core\.check\.eq\((.*)\)$", l)
    if not m:
        return [l]
    depth, args = 0, m.group(1)
    for i, ch in enumerate(args):
        depth += 1 if ch in "([{" else -1 if ch in ")]}" else 0
        if ch == "," and depth == 0:
            a, b = args[:i].strip(), args[i + 1:].strip()
            return ["if (%s) == (%s) {" % (a, b), '    std.io.print_line("never_oracle%d=1")?' % n, "} else {",
                    '    std.io.print_line("never_oracle%d=0")?' % n, "}"]
    return [l]


def render(snips):
    parts = [d for s in snips for d in s["defs"]]
    body = ["    " + l for s in snips for l in s["body"]]
    # 破棄の順を見る断片 (droplog) の履歴: drop は `uses []` で固定なので、main の局所を指す生のポインタ `drop_lg` を
    # 値に運んで書く。from_mut のピンが 2 つ以上できうるパッケージは KIR に下ろせないので、断片の間で 1 つを共有する。
    if any(s.get("droplog") for s in snips):
        body = ["    let mut drop_log = 0u64", '    let drop_lg = unsafe "drop" "the drop log of the fragments" {',
                "        core.ptr.from_mut(&mut drop_log)", "    }"] + body
    if CFG.get("never"):
        body = [l[:len(l) - len(l.lstrip())] + x for i, l in enumerate(body) for x in never_line(l.strip(), i)]
    main = ("fn t.main() -> Result<(), std.io.Error> uses [] panics may\n"
            + "".join(l + "\n" for l in body) + "    Ok(())\nend t.main\n")
    src = "\n\n".join(parts + [main])
    # 型・enum・trait・const・static の名前 t.a3_P は命名規則 (E0010) に通らないので t.A3P に直す。
    # uid は「英小文字 1 字 + 数字」なので、大文字にすると UpperCamelCase にも SCREAMING_SNAKE_CASE にもなる。
    for s in snips:
        src = re.sub(r"\bt\.%s_(?=[A-Z])" % s["uid"], "t." + s["uid"].upper(), src)
    toml = TOML + (TOML_UNSAFE if any(s["unsafe"] for s in snips) else "")
    return src, toml


# ---- 実行 ----

def panic_lines(err):
    # 番地 (0x...) は実行系ごと・実行ごとに違うので伏せて比べる
    return [re.sub(r"0x[0-9a-fA-F]+", "0x_", l.strip()) for l in err.splitlines()
            if l.strip().startswith(("panic:", "Error:"))]


def tail(s, n=40):
    return "\n".join(s.splitlines()[-n:])


def native_leg(ksn, root, to, flags, prof, env, tag=None):
    """`ksn build <flags>` して実行ファイルを走らせた結果 (`tag` があれば別の作業の木に写して作る: 同じ target を使い回さないため)。"""
    wd = root
    if tag:
        wd = root + "-" + tag
        shutil.copytree(root, wd, ignore=shutil.ignore_patterns("target"))
    try:
        brc, bout, berr = sh([ksn, "build"] + flags, wd, to * 4, env=env)
        if brc != 0:
            return {"rc": None, "stdout": "", "stderr": "", "build_rc": brc, "build_out": tail(bout + berr),
                    "refused": "E9040" in bout + berr, "build_error": "E9040" not in bout + berr}
        rc, out, err = sh([os.path.join(wd, "target", prof, "t")], wd, to)
        return {"rc": rc, "stdout": out, "stderr": err}
    finally:
        if tag:
            shutil.rmtree(wd, ignore_errors=True)


def run_program(snips):
    """断片から作ったパッケージを検査し ref・vm・native (と `--legs`) で走らせる。結果の dict を返す。"""
    ksn, to = CFG["ksn"], CFG["timeout"]
    src, toml = render(snips)
    root = tempfile.mkdtemp(prefix="fuzz3-", dir="/tmp" if os.path.isdir("/tmp") else None)
    try:
        os.makedirs(os.path.join(root, "src"))
        with open(os.path.join(root, "kasane.toml"), "w") as f:
            f.write(toml)
        with open(os.path.join(root, "kasane.lock"), "w") as f:
            f.write("version = 1\n")
        path = os.path.join(root, "src", "t.ksn")
        with open(path, "w") as f:
            f.write(src)
        for _ in range(4):  # fix は連鎖するので変化が無くなるまで繰り返す
            # 生成器は uses を書かないので、効果を広げる直しも当てる (`ksn fix` は段 1b の C2b から --weaken のときだけ広げる)。
            rc, out, err = sh([ksn, "fix", "--weaken"], root, to)
            sh([ksn, "fmt"], root, to)
            if "applied" not in out + err or "applied 0 " in out + err:
                break
        if wrapconv.fallback(path):  # fix が直せなかった wrapping_* (決定 29)
            sh([ksn, "fmt"], root, to)
        with open(path) as f:
            fixed = f.read()
        res = {"toml": toml}
        if CFG.get("never"):
            # fix に効果だけ足させた後で never にする (panics は広げさせない)。先に生成器の関数も全部 never にして check し、
            # 通らなければ main だけを never にする (生成器の may の関数は本体で panic しうるものが多く、全部だと網に残らない)。
            allnv = re.sub(r"(?m)^(fn t\.\S.*) panics may$", r"\1 panics never", fixed)
            mainnv = re.sub(r"(?m)^(fn t\.main\(\) .*) panics may$", r"\1 panics never", fixed)
            for cand in ([allnv, mainnv] if allnv != mainnv else [mainnv]):
                with open(path, "w") as f:
                    f.write(cand)
                rc, out, err = sh([ksn, "check"], root, to)
                if rc == 0:
                    break
            fixed = cand
            res["all_never"] = rc == 0 and cand == allnv
        else:
            rc, out, err = sh([ksn, "check"], root, to)
        res["src"] = fixed
        if rc != 0:
            m = DIAG_RE.search(out + err)
            res["check_fail"] = m.group(1) if m else ("timeout" if rc is None else "rc=%s" % rc)
            res["check_out"] = tail(out + err, 20)
            return res
        eng = {}
        refksn = CFG["ref_ksn"]
        rc, out, err = sh([refksn, "run", "--engine=vm"], root, to, env={"KSN_REF_ENGINE": "kir_exec"})
        # kir_exec の既知の穴 (i128 の語に収まらない 32 バイトの Option<u128> などの置き場で Rust が落ちる) は基準が無いので断りに数える。
        eng["ref"] = {"rc": rc, "stdout": out, "stderr": err,
                      "refused": rc == 1 and ("vm engine skipped" in err or KIR_REFUSAL in err) or "panicked at src/kir_exec.rs" in err}
        rc, out, err = sh([ksn, "run", "--engine=vm"], root, to)
        eng["vm"] = {"rc": rc, "stdout": out, "stderr": err,
                     "refused": rc == 1 and ("vm engine skipped" in err or KIR_REFUSAL in err)}
        eng["native"] = native_leg(ksn, root, to, ["--release"], "release", {})
        if "build" in ENGINES:
            eng["build"] = native_leg(ksn, root, to, [], "debug", {})
        if "noattr" in ENGINES:
            # 属性なしの release (隠しの KSN_LLVM_NO_ATTRS は test-hooks の ksn だけで効く)。別の target に作るため作業の木を分ける。
            eng["noattr"] = native_leg(refksn, root, to, ["--release"], "release", {"KSN_LLVM_NO_ATTRS": "1"}, tag="noattr")
        res["engines"] = eng
        res["verdict"] = judge(eng, CFG.get("never"))
        return res
    finally:
        shutil.rmtree(root, ignore_errors=True)


def judge(eng, never=False):
    """{'kind': ..., 'diffs': [(a, b, [欄...])]} を返す。kind は ok / ref_timeout / all_timeout / divergence。
    never: main が panics never で check を通ったので、101 で終わった実行系を不具合にする (102 は G5 の深さの上限で数えない)。"""
    ran = [e for e in ENGINES if e in eng and not eng[e].get("refused") and not eng[e].get("build_error")]
    bad = [[e, "never", ["rc=101"]] for e in ran if never and eng[e]["rc"] == 101]
    if bad:
        return {"kind": "divergence", "diffs": bad}
    for e in ENGINES[2:]:
        if e in eng and eng[e].get("build_error") and not eng["ref"].get("refused"):
            return {"kind": "divergence", "diffs": [["ref", e, ["build_error"]]]}
    timed = [e for e in ran if eng[e]["rc"] is None]
    if "ref" in timed:
        others = [e for e in ran if e != "ref"]
        if others and all(eng[e]["rc"] is not None for e in others):
            return {"kind": "ref_timeout", "diffs": []}
        return {"kind": "all_timeout", "diffs": []}
    diffs = []
    for a, b in itertools.combinations(ran, 2):
        fields = [k for k, f in (("rc", lambda x: x["rc"]), ("stdout", lambda x: x["stdout"]),
                                 ("panic", lambda x: panic_lines(x["stderr"])))
                  if f(eng[a]) != f(eng[b])]
        if fields:
            diffs.append([a, b, fields])
    # 生成器が Rust の意味で真になるはずと出した条件 (`..._oracle<n>=0`): 実行系が揃って誤っても見つける。
    for e in ran:
        if eng[e]["rc"] is not None and ORACLE_BAD.search(eng[e]["stdout"]):
            diffs.append([e, "oracle", ["stdout"]])
    return {"kind": "divergence" if diffs else "ok", "diffs": diffs}


def self_test():
    """judge の判定の確かめ (python3 -I fuzz3.py --self-test)。"""
    def e(rc, out="", err="", **kw):
        return dict(rc=rc, stdout=out, stderr=err, **kw)
    ok = e(0, "1\n")
    assert judge({"ref": ok, "vm": ok, "native": ok})["kind"] == "ok"
    assert judge({"ref": ok, "vm": e(1, "", "vm engine skipped: x", refused=True),
                  "native": e(None, refused=True)})["kind"] == "ok"
    assert judge({"ref": e(None), "vm": ok, "native": ok})["kind"] == "ref_timeout"
    assert judge({"ref": e(None), "vm": e(None), "native": e(None, refused=True)})["kind"] == "all_timeout"
    v = judge({"ref": e(101, "", "panic: a\nnoise"), "vm": e(101, "", "panic: b"), "native": e(101, "", "panic: a")})
    assert v["diffs"] == [["ref", "vm", ["panic"]], ["vm", "native", ["panic"]]], v
    assert judge({"ref": ok, "vm": e(0, "1\n", "warn"), "native": ok})["kind"] == "ok"
    assert judge({"ref": e(101, "", "panic: at 0x7f01"), "vm": e(101, "", "panic: at 0x6e"),
                  "native": e(101, "", "panic: at 0xA")})["kind"] == "ok"  # panic 行以外の stderr は見ない
    assert judge({"ref": ok, "vm": ok, "native": e(None, build_error=True)})["kind"] == "divergence"
    bad = e(0, "a_oracle3=0\n")
    assert judge({"ref": bad, "vm": bad, "native": bad})["diffs"] == [[x, "oracle", ["stdout"]] for x in ENGINES]
    assert never_line("core.check.eq(f(a, b), &c)", 3)[0] == "if (f(a, b)) == (&c) {"
    assert never_line("let x = 1u32", 3) == ["let x = 1u32"]
    p101, p102 = e(101), e(102)
    assert judge({"ref": p101, "vm": p101, "native": p101})["kind"] == "ok"
    assert judge({"ref": p101, "vm": p101, "native": p101}, True)["diffs"] == [[x, "never", ["rc=101"]] for x in ENGINES]
    assert judge({"ref": p102, "vm": p102, "native": p102}, True)["kind"] == "ok"
    good = e(0, "a_oracle3=1\n")
    assert judge({"ref": good, "vm": good, "native": good})["kind"] == "ok"
    kir = e(1, "", "ksn: ... " + KIR_REFUSAL + " ...", refused=True)
    assert judge({"ref": kir, "vm": kir, "native": ok})["kind"] == "ok"  # kir_exec が断ったら比べる相手がない
    # 足した比べる組 (build・noattr) も ref と比べる
    ENGINES[:] = ["ref", "vm", "native", "build", "noattr"]
    full = {"ref": ok, "vm": ok, "native": ok, "build": ok, "noattr": ok}
    assert judge(full)["kind"] == "ok"
    assert judge(dict(full, noattr=e(0, "2\n")))["diffs"] == [["ref", "noattr", ["stdout"]], ["vm", "noattr", ["stdout"]],
                                                              ["native", "noattr", ["stdout"]], ["build", "noattr", ["stdout"]]]
    assert judge(dict(full, build=e(None, build_error=True)))["diffs"] == [["ref", "build", ["build_error"]]]
    ENGINES[:] = ["ref", "vm", "native"]
    print("self-test ok")


def describe(v):
    return "; ".join("%s≠%s(%s)" % (a, b, ",".join(f)) for a, b, f in v["diffs"])


# ---- 縮小 ----

def same_divergence(res, key):
    v = res.get("verdict")
    return bool(v) and v["kind"] == "divergence" and key in v["diffs"]


def minimize(snips, key):
    """断片 → 本体の行 → 最上位定義の順に 1 つずつ消し、同じ 2 者の同じ食い違いが残る消し方だけ採る。"""
    best = snips
    tries = 0

    def attempt(cand):
        nonlocal best, tries
        tries += 1
        if tries > CFG["min_tries"] or not any(s["body"] or s["defs"] for s in cand):
            return False
        if same_divergence(run_program(cand), key):
            best = cand
            return True
        return False

    i = 0
    while len(best) > 1 and i < len(best):
        if not attempt(best[:i] + best[i + 1:]):
            i += 1
    changed = True
    while changed and tries <= CFG["min_tries"]:
        changed = False
        for field in ("body", "defs"):
            si = 0
            while si < len(best):
                li = len(best[si][field]) - 1
                while li >= 0:  # 後ろから消すと前の行に依存する行を先に落とせる
                    s = dict(best[si])
                    s[field] = s[field][:li] + s[field][li + 1:]
                    if attempt(best[:si] + [s] + best[si + 1:]):
                        changed = True
                    li -= 1
                si += 1
    return best, tries


# ---- 1 本の処理 ----

def save(dirname, res, extra):
    os.makedirs(dirname, exist_ok=True)
    with open(os.path.join(dirname, "program.ksn"), "w") as f:
        f.write(res["src"])
    with open(os.path.join(dirname, "kasane.toml"), "w") as f:
        f.write(res["toml"])
    eng = {k: {kk: (tail(vv) if isinstance(vv, str) else vv) for kk, vv in v.items()}
           for k, v in res["engines"].items()}
    with open(os.path.join(dirname, "result.json"), "w") as f:
        json.dump(dict(extra, engines=eng, verdict=res["verdict"]), f, ensure_ascii=False, indent=1)


def process(idx):
    seed = CFG["seed"]
    snips = make_snippets(seed, idx, CFG["areas"])
    out = {"idx": idx, "areas": [s["area"] for s in snips],
           "gen_errors": [(s["area"], s["gen_error"]) for s in snips if "gen_error" in s]}
    snips = [s for s in snips if "gen_error" not in s and not (CFG.get("never") and s.get("unsafe"))]
    if not snips:
        out["status"] = "gen_error"
        return out
    out["areas"] = [s["area"] for s in snips]
    res = run_program(snips)
    if "check_fail" in res:
        out.update(status="check_fail", code=res["check_fail"], check_out=res["check_out"])
        return out
    eng = res["engines"]
    out["all_never"] = bool(res.get("all_never"))
    out["ref_refused"] = bool(eng["ref"].get("refused"))
    out["vm_refused"] = bool(eng["vm"].get("refused"))
    out["native_refused"] = bool(eng["native"].get("refused"))
    v = res["verdict"]
    out["status"] = v["kind"]
    if v["kind"] == "divergence":
        d = os.path.join(CFG["out"], "%d-%d" % (seed, idx))
        out["dir"] = d
        out["desc"] = describe(v)
        save(d, res, {"seed": seed, "idx": idx, "areas": out["areas"], "snippets": snips})
        key = v["diffs"][0]
        small, tries = minimize(snips, key)
        r2 = run_program(small)
        if same_divergence(r2, key):
            with open(os.path.join(d, "min.ksn"), "w") as f:
                f.write(r2["src"])
            with open(os.path.join(d, "min.json"), "w") as f:
                json.dump({"key": key, "tries": tries, "snippets": small, "verdict": r2["verdict"]},
                          f, ensure_ascii=False, indent=1)
            out["min_lines"] = r2["src"].count("\n")
    return out


def init_worker(cfg):
    CFG.update(cfg)
    GENS.update(load_generators(cfg["gen_dir"], set(cfg["areas"]))[0])


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--ksn", required=True)
    ap.add_argument("--ref-ksn", default="", help="参照実行器 kir_exec (隠しの KSN_REF_ENGINE) と noattr を使う feature test-hooks の ksn (既定は --ksn)")
    ap.add_argument("--legs", default="", help="比べる組に足す脚 (build = デバッグのビルド, noattr = 属性なしの release。カンマ区切り)")
    ap.add_argument("--seed", type=int, required=True)
    ap.add_argument("--count", type=int, required=True)
    ap.add_argument("--start", type=int, default=0, help="最初の番号 (1 本を再現するときは --start i --count 1)")
    ap.add_argument("--jobs", type=int, default=1)
    ap.add_argument("--areas", default="")
    ap.add_argument("--out", default=os.path.join(HERE, "found3"))
    ap.add_argument("--gen-dir", default=GEN_DIR, help="生成器の置き場 (試験用)")
    ap.add_argument("--timeout", type=int, default=30)
    ap.add_argument("--min-tries", type=int, default=300, help="縮小で試す回数の上限")
    ap.add_argument("--keep-going", action="store_true", help="食い違いが出ても止めない")
    ap.add_argument("--never", action="store_true", help="main を panics never にし、101 で終わったものを不具合にする (段 1b の FZ)")
    ap.add_argument("--min-ran", type=int, default=0,
                    help="3 つの実行系まで走った本数の下限。下回れば終了コード 1 (検査の退行で網に何も掛からなくなったのを見落とさない)")
    a = ap.parse_args()
    ksn = os.path.abspath(a.ksn)
    if not os.access(ksn, os.X_OK):
        sys.exit("fuzz3: ksn が実行できない: " + ksn)
    ref_ksn = os.path.abspath(a.ref_ksn or a.ksn)
    if not os.access(ref_ksn, os.X_OK):
        sys.exit("fuzz3: --ref-ksn が実行できない: " + ref_ksn)
    for leg in filter(None, a.legs.split(",")):
        if leg not in LEGS:
            sys.exit("fuzz3: --legs は %s のどれか: %s" % ("・".join(LEGS), leg))
        ENGINES.append(leg)
    want = set(x for x in a.areas.split(",") if x)
    gens, errors = load_generators(a.gen_dir, want or None)
    for area, e in sorted(errors.items()):
        print("[import 失敗] %s: %s" % (area, e))
    for area in sorted(want - set(gens) - set(errors)):
        print("[見つからない] %s" % area)
    if not gens:
        sys.exit("fuzz3: 使える生成器がない (%s)" % a.gen_dir)
    cfg = {"ksn": ksn, "ref_ksn": ref_ksn, "seed": a.seed, "timeout": a.timeout, "out": os.path.abspath(a.out),
           "areas": sorted(gens), "gen_dir": a.gen_dir, "min_tries": a.min_tries, "never": a.never}
    print("areas: %s / seed %d / %d 本 (%d から) / jobs %d" % (",".join(cfg["areas"]), a.seed, a.count,
                                                            a.start, a.jobs))
    stats = {ar: dict.fromkeys(("generated", "gen_error", "check_fail", "ref_refused", "vm_refused", "native_refused",
                                "ran_all_three", "ref_timeout", "divergences"), 0) for ar in gens}
    codes = {ar: {} for ar in gens}
    divs, ref_to, gen_err_samples = [], [], []
    ran3 = 0  # 3 つの実行系まで走った本数 (領域ごとの表と違い、1 本を 1 回だけ数える)
    nv3 = 0  # --never で生成器の関数も全部 never にして check を通った本数
    pool = multiprocessing.Pool(a.jobs, initializer=init_worker, initargs=(cfg,))
    try:
        for r in pool.imap_unordered(process, range(a.start, a.start + a.count)):
            ran3 += r["status"] not in ("check_fail", "gen_error") and not (r["ref_refused"] or r["vm_refused"] or r["native_refused"])
            nv3 += r.get("all_never", False) and r["status"] not in ("check_fail", "gen_error")
            for ar in set(r["areas"]):
                st = stats[ar]
                st["generated"] += 1
                s = r["status"]
                if s == "check_fail":
                    st["check_fail"] += 1
                    codes[ar][r["code"]] = codes[ar].get(r["code"], 0) + 1
                    continue
                if s == "gen_error":
                    continue
                st["ref_refused"] += r["ref_refused"]
                st["vm_refused"] += r["vm_refused"]
                st["native_refused"] += r["native_refused"]
                st["ran_all_three"] += not (r["ref_refused"] or r["vm_refused"] or r["native_refused"])
                st["ref_timeout"] += s == "ref_timeout"
                st["divergences"] += s == "divergence"
            for ar, e in r["gen_errors"]:
                stats[ar]["gen_error"] += 1
                gen_err_samples.append((r["idx"], ar, e.strip().splitlines()[-1]))
            if r["status"] == "ref_timeout":
                ref_to.append(r["idx"])
            if r["status"] == "divergence":
                divs.append(r)
                print("[食い違い] %s: %s (%s)" % (r["dir"], r["desc"], ",".join(r["areas"])), flush=True)
                if not a.keep_going:
                    print("最初の食い違いで止める (--keep-going で続ける)")
                    pool.terminate()
                    break
    finally:
        pool.close()
        pool.join()

    print("\n%-14s %5s %5s %6s %6s %6s %6s %6s %6s %5s  %s" % (
        "area", "gen", "generr", "chkfail", "refref", "vmref", "natref", "all3", "refto", "div", "check_fail の診断"))
    for ar in sorted(stats):
        st = stats[ar]
        top = ", ".join("%s×%d" % kv for kv in sorted(codes[ar].items(), key=lambda kv: -kv[1])[:4])
        print("%-14s %5d %5d %6d %6d %6d %6d %6d %6d %5d  %s" % (
            ar, st["generated"], st["gen_error"], st["check_fail"], st["ref_refused"], st["vm_refused"], st["native_refused"],
            st["ran_all_three"], st["ref_timeout"], st["divergences"], top))
    for idx, ar, e in gen_err_samples[:5]:
        print("[gen 例外] idx %d %s: %s" % (idx, ar, e))
    if ref_to:
        print("ref_timeout (kir_exec だけ時間切れ、既知): idx %s" % ", ".join(map(str, sorted(ref_to))))
    print("食い違い: %d 件" % len(divs))
    for r in divs:
        print("  %s  %s  [%s]%s" % (r["dir"], r["desc"], ",".join(r["areas"]),
                                    "  min %d 行" % r["min_lines"] if "min_lines" in r else "  (縮小できず)"))
    print("3 つの実行系まで走った: %d 本 (下限 %d)" % (ran3, a.min_ran))
    if a.never:
        print("生成器の関数も全部 panics never で check を通った: %d 本" % nv3)
    sys.exit(1 if divs or ran3 < a.min_ran else 0)


if __name__ == "__main__":
    main()
