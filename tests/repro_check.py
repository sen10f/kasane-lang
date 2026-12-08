#!/usr/bin/env python3
"""再現の確かめ (G10・F8): 同じ入力を 2 つの作業ツリー (別の絶対パス) で作り、バイト一致を見る。

  tests/repro_check.py pkg <パッケージ> [--ksn <ksn>] [--target <三つ組>]
      パッケージを 2 つの別の場所に写し、別のキャッシュで `ksn build --release` して、バイナリ・kasane.cert・
      <バイナリ>.intoto.json が一致するかを見る (sysroot の hash が同じ機械の中だけの確かめ)。
  tests/repro_check.py ksn [--repo <リポジトリ>] [--rev <リビジョン>]
      ksn 自身 (信頼の変換 4.4 の 1): 同じリビジョンを 2 つの別のパスへ `git worktree` で出し、それぞれ
      `cargo build --release --locked` (別の CARGO_TARGET_DIR、パスは --remap-path-prefix で消す) して実行体を比べる。
      時間とディスクが要る (1 本 約 3.5 GB)。ksn の実行体の出どころの確かめなので、日常の run_tests.py には入れない。

終了コード: 0 一致 / 1 不一致 / 2 作れなかった。
"""
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOOL_ENV = ["KSN_CLANG", "KSN_CLANG_ARGS", "KSN_CODEGEN", "KSN_LINKER", "KSN_SYSROOT", "KSN_WASM_LD", "KSN_THREAD_MAIN", "KSN_STDLIB"]


def sha(p):
    with open(p, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def build_pkg(ksn, src, work, target):
    dst = os.path.join(work, "pkg")
    shutil.copytree(src, dst, ignore=shutil.ignore_patterns("target", ".git", ".cache", "__pycache__"))
    env = {k: v for k, v in os.environ.items() if k not in TOOL_ENV}
    env["KSN_CACHE_DIR"] = os.path.join(work, "cache")
    cmd = [ksn, "build", "--release"] + (["--target", target] if target else [])
    r = subprocess.run(cmd, cwd=dst, env=env, capture_output=True, text=True)
    if r.returncode != 0:
        print(r.stdout[-1500:] + r.stderr[-1500:])
        return None
    exe = next((l.split(": ", 1)[1].strip() for l in r.stdout.splitlines() if l.startswith("native executable: ")), None)
    if not exe:
        print("native executable の行が無い:\n" + r.stdout[-800:])
        return None
    exe = os.path.join(dst, exe)
    return {"binary": exe, "cert": os.path.join(dst, "kasane.cert"), "attestation": exe + ".intoto.json"}


def compare(a, b):
    bad = []
    for k in a:
        if not (os.path.isfile(a[k]) and os.path.isfile(b[k])):
            bad.append(f"{k}: 片方が無い")
        elif sha(a[k]) != sha(b[k]):
            bad.append(f"{k}: {sha(a[k])[:12]} != {sha(b[k])[:12]}")
    return bad


def cmd_pkg(a):
    ksn = os.path.abspath(a.ksn)
    outs = []
    with tempfile.TemporaryDirectory(prefix="repro_a_") as wa, tempfile.TemporaryDirectory(prefix="repro_bb_") as wb:
        for w in (wa, wb):
            o = build_pkg(ksn, os.path.abspath(a.package), w, a.target)
            if o is None:
                return 2
            outs.append(o)
        bad = compare(*outs)
    print("repro_check pkg: " + ("一致" if not bad else "不一致: " + "; ".join(bad)))
    return 1 if bad else 0


def cmd_ksn(a):
    repo = os.path.abspath(a.repo)
    outs = []
    with tempfile.TemporaryDirectory(prefix="repro_ksn_") as base:
        wts = []
        for n in ("a", "bb"):
            wt = os.path.join(base, n, "src")
            tgt = os.path.join(base, n, "target")
            os.makedirs(os.path.dirname(wt))
            if subprocess.run(["git", "-C", repo, "worktree", "add", "--detach", wt, a.rev]).returncode != 0:
                return 2
            wts.append(wt)
            flags = f"--remap-path-prefix={wt}=/ksn-src --remap-path-prefix={os.path.expanduser('~/.cargo')}=/cargo"
            env = dict(os.environ, CARGO_TARGET_DIR=tgt, RUSTFLAGS=flags)
            if subprocess.run(["cargo", "build", "--release", "--locked"], cwd=os.path.join(wt, "stage0"), env=env).returncode != 0:
                return 2
            outs.append(os.path.join(tgt, "release", "ksn"))
        same = sha(outs[0]) == sha(outs[1])
        for wt in wts:
            subprocess.run(["git", "-C", repo, "worktree", "remove", "--force", wt])
    print("repro_check ksn: " + ("一致" if same else "不一致"))
    return 0 if same else 1


def main():
    p = argparse.ArgumentParser()
    sp = p.add_subparsers(dest="mode", required=True)
    a = sp.add_parser("pkg")
    a.add_argument("package")
    a.add_argument("--ksn", default=os.path.join(ROOT, "stage0", "target", "release", "ksn"))
    a.add_argument("--target")
    k = sp.add_parser("ksn")
    k.add_argument("--repo", default=ROOT)
    k.add_argument("--rev", default="HEAD")
    args = p.parse_args()
    sys.exit(cmd_pkg(args) if args.mode == "pkg" else cmd_ksn(args))


if __name__ == "__main__":
    main()
