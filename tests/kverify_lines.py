#!/usr/bin/env python3
"""検算器 (別クレート ksn-verify = stage0/src/kverify) の行数を報告する (段 5・設計_改修計画.md の決定 39。上限は 2026-12-11 の利用者の決定で外した。代わりに段の区切りごとの独立のレビューが必須)。

数え方: クレートの .rs (stage0/src/kverify/*.rs と、lib.rs が取り込む stage0/src/effects.rs) の、最初の `#[cfg(test)]` より前の物理行
(空行・コメントも含む。試験は数えない)。報告するだけで落とさない。
使い方: python3 tests/kverify_lines.py
"""
import glob
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def count(path):
    code = open(path, encoding='utf-8').read().split('#[cfg(test)]')[0]
    lines = code.split('\n')
    if lines and lines[-1] == '':
        lines.pop()
    body = [l for l in lines if l.strip() and not l.strip().startswith('//')]
    return len(lines), len(body)


def main():
    files = sorted(glob.glob(os.path.join(ROOT, 'stage0', 'src', 'kverify', '*.rs'))) + [os.path.join(ROOT, 'stage0', 'src', 'effects.rs')]
    total = code = 0
    for p in files:
        n, b = count(p)
        total += n
        code += b
        print(f'{n:6d} {b:6d}  {os.path.relpath(p, ROOT)}')
    print(f'{total:6d} {code:6d}  計 (物理行 / 空行・コメントを除く行。上限なし)')
    return 0


if __name__ == '__main__':
    sys.exit(main())
