#!/usr/bin/env python3
"""L10: 拡張子 .ksnl -> .ksn の機械的な一括改名 (再実行できる)。

  python3 scripts/rename_ksnl_to_ksn.py tools   # 処理系・道具・スクリプトの参照だけ書き換える
  python3 scripts/rename_ksnl_to_ksn.py all     # tools + 試験・文書・例の参照の書き換え + 全 .ksnl の git mv

履歴の文書 (CHANGELOG.md・bench/結果.md・docs/plan/・docs/design/・docs/decisions/) と kasane.lock は触らない
(lock は改名のあと ksn lock で作り直す)。`ksnlint` など別の語は壊さない。何度流しても同じ結果になる。
"""
import re, subprocess, sys, os

SKIP_PREFIX = ("CHANGELOG.md", "bench/結果.md", "docs/plan/", "docs/design/", "docs/decisions/", "docs/spec-provisional.md",
               "scripts/rename_ksnl_to_ksn.py", "docs/known-limitations-history")
TOOL_PREFIX = ("stage0/src/", "stage0/test_support/", "scripts/", "tests/", "spec/tools/", "editors/", "tools/",
               "bench/", "perf/", ".gitattributes")
WORD = re.compile(r"(?<![A-Za-z0-9])ksnl(?![A-Za-z0-9])")

def git(*a):
    return subprocess.run(["git", *a], check=True, capture_output=True, text=True).stdout

def main():
    phase = sys.argv[1] if len(sys.argv) > 1 else "all"
    files = git("-c", "core.quotepath=off", "ls-files").splitlines()
    for f in files:
        if f.endswith("kasane.lock") or f.startswith(SKIP_PREFIX) or not os.path.isfile(f):
            continue
        if phase == "tools" and not f.startswith(TOOL_PREFIX):
            continue
        if phase == "tools" and (f.endswith(".ksnl") or f.startswith("stage0/tests/data")):
            continue
        try:
            s = open(f, encoding="utf-8", newline="").read()
        except (UnicodeDecodeError, OSError):
            continue
        # `ksnl-keep` を含む行 (E9049 など旧拡張子そのものを扱う処理系の行) は書き換えない。
        t = "".join(l if "ksnl-keep" in l else WORD.sub("ksn", l) for l in s.splitlines(keepends=True))
        if t != s:
            open(f, "w", encoding="utf-8", newline="").write(t)
    if phase == "all":
        for f in files:
            if f.endswith(".ksnl"):
                dst = f[:-1]
                if os.path.exists(dst):
                    sys.exit(f"{dst} が既にある")
                git("mv", f, dst)

main()
