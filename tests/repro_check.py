#!/usr/bin/env python3
"""再現の確かめ (G10・F8): 同じ入力を 2 つの作業ツリー (別の絶対パス) で作り、バイト一致を見る。

  tests/repro_check.py pkg <パッケージ> [--ksn <ksn>] [--target <三つ組>]
      パッケージを 2 つの別の場所に写し、別のキャッシュで `ksn build --release` して、バイナリ・kasane.cert・
      <バイナリ>.intoto.json が一致するかを見る (sysroot の hash が同じ機械の中だけの確かめ)。
  tests/repro_check.py ksn [--repo <リポジトリ>] [--rev <リビジョン>]
      ksn 自身 (信頼の変換 4.4 の 1): 同じリビジョンを 2 つの別のパスへ `git worktree` で出し、それぞれ
      `cargo build --release --locked` (別の CARGO_TARGET_DIR、パスは --remap-path-prefix で消す) して実行体を比べる。
      環境も変える (TZ・LANG・USER・SOURCE_DATE_EPOCH・並列数・パスの深さ)。--target-dir で置き場を 1 つに、--keep で写しを残す。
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


def cargo_home():
    return os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo")


def cmd_ksn(a):
    """同じリビジョンを 2 つの別の場所・別の環境で作り、実行体のバイト一致を見る (段 5。信頼の変換 4.4)。

    環境 A と B で変えるもの: 作業ツリーの絶対パス (深さも)・TZ・LANG/LC_ALL・USER/LOGNAME・HOSTNAME・cargo の並列数・
    SOURCE_DATE_EPOCH (A は固定、B は別の値)。変えないもの: rustc・clang・LLVM・lld・crt/libc (同じ機械、または同じ CI の像)。
    パスは --remap-path-prefix で消す (build.rs は remap の値を KSN_BUILD_ID に混ぜない)。
    --target-dir を渡すと、2 本を同じ CARGO_TARGET_DIR で順に作る (置き場を増やさない。間に `cargo clean --release` する)。
    """
    repo = os.path.abspath(a.repo)
    hashes, keep = [], []
    envs = [
        dict(TZ="UTC", LANG="C", LC_ALL="C", USER="repro-a", LOGNAME="repro-a", HOSTNAME="host-a", SOURCE_DATE_EPOCH="1700000000", jobs=a.jobs),
        dict(TZ="Asia/Tokyo", LANG="C.UTF-8", LC_ALL="C.UTF-8", USER="repro-b", LOGNAME="repro-b", HOSTNAME="host-b", SOURCE_DATE_EPOCH="1800000000", jobs=max(1, a.jobs - 1)),
    ]
    with tempfile.TemporaryDirectory(prefix="repro_ksn_") as base:
        wts = []
        for n, e in zip(("a", os.path.join("deeper", "bb")), envs):
            wt = os.path.join(base, n, "src")
            tgt = a.target_dir or os.path.join(base, n, "target")
            os.makedirs(os.path.dirname(wt))
            if subprocess.run(["git", "-C", repo, "worktree", "add", "--detach", wt, a.rev]).returncode != 0:
                return 2
            wts.append(wt)
            flags = f"--remap-path-prefix={wt}=/ksn-src --remap-path-prefix={cargo_home()}=/cargo --remap-path-prefix={os.path.expanduser('~/.rustup')}=/rustup" + (" " + a.rustflags if a.rustflags else "")
            env = dict(os.environ, CARGO_TARGET_DIR=tgt, RUSTFLAGS=flags, CARGO_BUILD_JOBS=str(e["jobs"]))
            env.update({k: v for k, v in e.items() if k != "jobs"})
            if a.target_dir:
                subprocess.run(["cargo", "clean", "--release"], cwd=os.path.join(wt, "stage0"), env=env)
            cmd = ["cargo", "build", "--release", "--locked"] + a.cargo_args
            if subprocess.run(cmd, cwd=os.path.join(wt, "stage0"), env=env).returncode != 0:
                return 2
            exe = os.path.join(tgt, "release", "ksn")
            hashes.append(sha(exe))
            if a.keep:  # 同じ target-dir は次のビルドで消えるので、不一致の調べ用に写す (2 本だけ)
                os.makedirs(a.keep, exist_ok=True)
                dst = os.path.join(a.keep, f"ksn-{len(hashes)}")
                shutil.copyfile(exe, dst)
                keep.append(dst)
        for wt in wts:
            subprocess.run(["git", "-C", repo, "worktree", "remove", "--force", wt])
    same = hashes[0] == hashes[1]
    print(f"repro_check ksn: A={hashes[0]} B={hashes[1]}")
    print("repro_check ksn: " + ("一致" if same else "不一致 (cmp -l で調べる: " + " ".join(keep) + ")"))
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
    k.add_argument("--target-dir", help="2 本とも同じ CARGO_TARGET_DIR で順に作る (間に cargo clean --release)")
    k.add_argument("--rustflags", default="", help="RUSTFLAGS に足す旗 (RUSTFLAGS は ~/.cargo/config.toml の rustflags を置き換えるので、リンカの旗などをここへ)")
    k.add_argument("--keep", help="実行体の写しを置く場所 (不一致の調べ用)")
    k.add_argument("--jobs", type=int, default=4, help="A の cargo 並列数 (B は 1 少ない)")
    k.add_argument("--cargo-args", nargs=argparse.REMAINDER, default=[], help="cargo build の追加の引数 (例: --no-default-features)")
    args = p.parse_args()
    sys.exit(cmd_pkg(args) if args.mode == "pkg" else cmd_ksn(args))


if __name__ == "__main__":
    main()
