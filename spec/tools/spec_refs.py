#!/usr/bin/env python3
"""リポジトリの「仕様 n.m」「仕様 n 章」の参照が、言語仕様 spec/language.md に実在する節を指すかを照らす (段 0 の D1)。

使い方: python -I spec/tools/spec_refs.py (どのディレクトリからでも可)。指す先の無い参照を `FAIL ファイル:行: 仕様 n.m` で出し、
1 件でもあれば終了コード 1。`仕様 0.10.x` の形は仕様の版 (変更の記録) を指すので照らさない。
"""
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
SPEC = os.path.join(ROOT, 'spec', 'language.md')
sys.stdout.reconfigure(encoding='utf-8')

# 節の見出し: `## 3. 構文`・`### 3.2 定義種別…`・`#### 5.4.1 …`
HEAD = re.compile(r'^#{2,4} (\d+(?:\.\d+)*)\.? ')
# 参照: `仕様 4.1`・`仕様 7 章`・`仕様 8`。先頭の数が 0 のもの (版) は除く。
REF = re.compile(r'仕様 ([1-9]\d?(?:\.\d+)*)(?![\d.]*\d)')


def sections(path):
    out = set()
    with open(path, encoding='utf-8') as f:
        for line in f:
            m = HEAD.match(line)
            if m:
                out.add(m.group(1))
    return out


def main():
    if not os.path.exists(SPEC):
        print(f'FAIL {SPEC} が無い')
        return 1
    secs = sections(SPEC)
    files = subprocess.run(['git', 'ls-files', '-z'], cwd=ROOT, capture_output=True, check=True).stdout.decode('utf-8').split('\0')
    bad = 0
    n = 0
    for rel in files:
        if not rel or not rel.endswith(('.md', '.rs', '.py', '.ksnl', '.sig', '.toml', '.example')):
            continue
        p = os.path.join(ROOT, rel)
        try:
            text = open(p, encoding='utf-8').read()
        except (OSError, UnicodeDecodeError):
            continue
        for i, line in enumerate(text.split('\n'), 1):
            for m in REF.finditer(line):
                n += 1
                if m.group(1) not in secs:
                    bad += 1
                    print(f'FAIL {rel}:{i}: 仕様 {m.group(1)} (spec/language.md に節が無い)')
    print(f'{n} references, {bad} dangling')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
