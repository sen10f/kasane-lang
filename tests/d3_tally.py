#!/usr/bin/env python3
"""D3 (下ろせない形) をコーパスで分類ごとに数える (手順書 stage1bc-steps.md の 1bS)。使い方: python3 tests/d3_tally.py [--jobs N]

`ksn check --native --json` の W9040 に載る `d3_class` (fix・canon・lower。d3-unsupported.md の 3 分け) と `d3_row` (表の行) を数える。
群: apps/・ui/・selfhost/・examples/ の下で kasane.toml を持つ全パッケージ、E1 の課題の参照解 (課題の試験と一緒に一時パッケージで)、
stage0/tests/data/linear_ok の 1 本ずつ。同じ (ファイル・行・文) は群の中で 1 回だけ数える (依存として読まれた分の重複を除く)。
表に無い理由 (`d3_class` が unknown) があれば終了コード 1。run_tests.py に入れるのは D3-3 (既定にするとき)。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tests'))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
import uncertain_floor as uf  # noqa: E402
import run_bench as rb  # noqa: E402
from tasks import TASKS  # noqa: E402

KSN = uf.KSN
ENV = dict(os.environ, KSN_CHECK_CACHE='0', KSN_STDLIB=os.path.join(ROOT, 'spec', 'stdlib'))
# 切で数える (d3 が入だと fix・canon の行は E9041 になり、W9040 だけを拾う run() から落ちる)。
ENV.pop('KSN_1B', None)
NL = '\n'
LIN_TOML = NL.join(['[package]', 'name = "t"', 'version = "0.1.0"', 'edition = 1', 'entry = "t.main"', '', '[dependencies]', ''])


def run(cwd):
    """[(ファイル, 行, 文, 分類, 表の行)]。"""
    r = subprocess.run([KSN, 'check', '--native', '--json'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'd3 tally: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    out = []
    for ln in r.stdout.splitlines():
        if not ln.startswith('{'):
            continue
        try:
            d = json.loads(ln)
        except ValueError:
            continue
        if d.get('code') == 'W9040':
            f = os.path.normpath(os.path.join(cwd, d.get('file') or '?'))
            out.append((f, d['line'], d['message'], d.get('d3_class', 'missing'), d.get('d3_row', 0)))
    return out


def pkg(td, toml, src, name):
    os.makedirs(os.path.join(td, 'src'))
    open(os.path.join(td, 'kasane.toml'), 'w', newline=NL, encoding='utf-8').write(toml)
    open(os.path.join(td, 'kasane.lock'), 'w', newline=NL, encoding='utf-8').write('version = 1' + NL)
    open(os.path.join(td, 'src', name), 'w', newline=NL, encoding='utf-8').write(src)


def jobs(work):
    js = [(g, d) for g in ['apps', 'ui', 'selfhost', 'examples'] for d in uf.packages(g)]
    for t in TASKS:
        ref = os.path.join(ROOT, 'bench', 'tasks', t['id'], 'reference.ksnl')
        if not os.path.isfile(ref):
            continue
        src = open(ref, encoding='utf-8').read().rstrip(NL) + NL
        if t.get('tests'):
            src += NL + t['tests'].rstrip(NL) + NL
        d = rb.make_pkg(os.path.join(work, 'bench', t['id']), t.get('fixture'))
        open(os.path.join(d, 'src', 'bench.ksnl'), 'w', newline=NL, encoding='utf-8').write(src)
        js.append(('bench', d))
    lin = os.path.join(ROOT, 'stage0', 'tests', 'data', 'linear_ok')
    for f in sorted(os.listdir(lin)):
        if f.endswith('.ksnl'):
            d = os.path.join(work, 'linear_ok', f[:-5])
            pkg(d, LIN_TOML, open(os.path.join(lin, f), encoding='utf-8').read(), 't.ksnl')
            js.append(('linear_ok', d))
    return js


def main():
    if not os.path.isfile(KSN):
        print(f'd3 tally: ksn が無い ({KSN})')
        return 2
    n = int(sys.argv[sys.argv.index('--jobs') + 1]) if '--jobs' in sys.argv else (os.cpu_count() or 4)
    work = tempfile.mkdtemp(prefix='d3_tally_')
    try:
        js = jobs(work)
        with ThreadPoolExecutor(n) as ex:
            res = list(ex.map(lambda j: (j[0], run(j[1])), js))
    finally:
        shutil.rmtree(work, ignore_errors=True)
    seen = {}
    for g, ws in res:
        for w in ws:
            seen.setdefault(g, {})[w[:3]] = w
    bad = 0
    tot = {}
    for g in ['apps', 'ui', 'selfhost', 'examples', 'bench', 'linear_ok']:
        ws = list(seen.get(g, {}).values())
        c = {}
        rows = {}
        for (f, line, msg, cls, row) in ws:
            c[cls] = c.get(cls, 0) + 1
            tot[cls] = tot.get(cls, 0) + 1
            if cls in ('fix', 'canon'):
                rows[f'{cls}:{row}'] = rows.get(f'{cls}:{row}', 0) + 1
            if cls not in ('fix', 'canon', 'lower'):
                bad += 1
                print(f"  表に無い理由: {os.path.relpath(f, ROOT) if f.startswith(ROOT) else f}:{line}: {msg}")
        print(f'd3: {g}: ' + (', '.join(f'{k} {v}' for k, v in sorted(c.items())) or '0') + ('  (' + ', '.join(f'{k} {v}' for k, v in sorted(rows.items())) + ')' if rows else ''))
    print('d3: total: ' + (', '.join(f'{k} {v}' for k, v in sorted(tot.items())) or '0'))
    if bad:
        print(f'd3 tally: 表に無い理由が {bad} 件 (d3-unsupported.md と stage0/src/d3_table.rs に足す)')
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
