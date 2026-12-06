#!/usr/bin/env python3
"""G13 (停止の一部) の段 0 の基準線: 単相化の後の KIR で total と判定される関数の割合と、may_diverge の理由ごとの件数を数える
(設計_信頼の変換.md 2.13 の「未確認」、手順書 stage1bc-steps.md の 0T3)。使い方: python3 tests/term_stats.py [--update]

対象の群: apps/・examples/ の下で kasane.toml を持つ全パッケージ (`ksn check`) と、E1 の課題の参照解 (bench/tasks/*/reference.ksnl
を課題の試験と一緒に一時パッケージに置いて `ksn check`)。`KSN_TERM_STATS=1` のとき検査器が stderr に出す
`TERM<TAB>ファイル<TAB>鍵<TAB>total|理由,..` を読み、1 つの関数は群の中で 1 回だけ数える。理由は種類 (`:` の前) でまとめる。
`--update` で tests/term_baseline.json に書く。門ではない (run_tests.py からは呼ばない。門にするのは段 2b)。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import json
import os
import subprocess
import sys
import tempfile

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tests'))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
import uncertain_floor as uf  # noqa: E402
import run_bench as rb  # noqa: E402
from tasks import TASKS  # noqa: E402

KSN = uf.KSN
OUT = os.path.join(ROOT, 'tests', 'term_baseline.json')
ENV = dict(os.environ, KSN_TERM_STATS='1', KSN_CHECK_CACHE='0', KSN_STDLIB=os.path.join(ROOT, 'spec', 'stdlib'))


def run(cwd):
    """{(ファイル, 鍵): 理由の文字列}。"""
    r = subprocess.run([KSN, 'check'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'term stats: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    out = {}
    for ln in r.stderr.splitlines():
        f = ln.split('\t')
        if len(f) == 4 and f[0] == 'TERM':
            out[(os.path.normpath(os.path.join(cwd, f[1])), f[2])] = f[3]
    return out


def bench():
    found = {}
    for t in TASKS:
        ref = os.path.join(ROOT, 'bench', 'tasks', t['id'], 'reference.ksnl')
        if not os.path.isfile(ref):
            continue
        with tempfile.TemporaryDirectory() as td:
            os.makedirs(os.path.join(td, 'src'))
            open(os.path.join(td, 'kasane.toml'), 'w', newline='\n').write(rb.TOML)
            open(os.path.join(td, 'kasane.lock'), 'w', newline='\n').write('version = 1\n')
            src = open(ref, encoding='utf-8').read().rstrip('\n') + '\n'
            if t.get('tests'):
                src += '\n' + t['tests'].rstrip('\n') + '\n'
            open(os.path.join(td, 'src', 'bench.ksnl'), 'w', newline='\n', encoding='utf-8').write(src)
            for (_, k), w in run(td).items():
                found[(t['id'], k)] = w
    return found


def count(found):
    c = {'functions': len(found), 'total': 0}
    iters = {}
    for w in found.values():
        if w == 'total':
            c['total'] += 1
            continue
        for x in w.split(','):
            kind = x.split(':')[0]
            c[kind] = c.get(kind, 0) + 1
            if kind == 'loop-iter':
                iters[x[len('loop-iter:'):]] = iters.get(x[len('loop-iter:'):], 0) + 1
    return dict(sorted(c.items())), dict(sorted(iters.items(), key=lambda kv: -kv[1]))


def main():
    if not os.path.isfile(KSN):
        print(f'term stats: ksn が無い ({KSN})')
        return 2
    got = {}
    for g in ['apps', 'examples']:
        found = {}
        for d in uf.packages(g):
            found.update(run(d))
        got[g] = found
    got['bench'] = bench()
    if not any(got.values()):
        print('term stats: TERM の行が 1 つも出ない (KSN_TERM_STATS の無い古い ksn か)')
        return 2
    res = {}
    for g, found in got.items():
        c, iters = count(found)
        res[g] = {'counts': c, 'loop_iter': iters}
        n = c['functions'] or 1
        print(f"term: {g}: total {c['total']}/{c['functions']} ({100 * c['total'] / n:.1f}%) " + ', '.join(f'{k} {v}' for k, v in c.items() if k not in ('functions', 'total')))
        for k, v in list(iters.items())[:8]:
            print(f'  loop-iter {k}: {v}')
    if '--update' in sys.argv[1:]:
        with open(OUT, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(res, f, ensure_ascii=False, indent=2)
            f.write('\n')
        print('updated: tests/term_baseline.json')
    return 0


if __name__ == '__main__':
    sys.exit(main())
