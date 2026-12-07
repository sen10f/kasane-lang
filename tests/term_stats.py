#!/usr/bin/env python3
"""G13 (停止の一部) の段 0 の基準線: 単相化の後の KIR で total と判定される関数の割合と、may_diverge の理由ごとの件数を数える
(設計_信頼の変換.md 2.13 の「未確認」、手順書 stage1bc-steps.md の 0T3)。使い方: python3 tests/term_stats.py [--update]

対象の群: apps/・examples/ の下で kasane.toml を持つ全パッケージ (`ksn check`) と、E1 の課題の参照解 (bench/tasks/*/reference.ksnl
を課題の試験と一緒に一時パッケージに置いて `ksn check`)。`KSN_TERM_STATS=1` のとき検査器が stderr に出す
`TERM<TAB>ファイル<TAB>鍵<TAB>total|理由,..` を読み、1 つの関数は群の中で 1 回だけ数える。理由は種類 (`:` の前) でまとめる。
`--update` で tests/term_baseline.json に書く。`--check` は門 (段 2b の L7 から run_tests.py が呼ぶ): 群ごとの total の割合が
基準線の割合を下回ったら終了コード 1 (判定を弱めたり total の形を壊したりした変更を止める。上がったら `--update` で基準線を上げる)。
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
        with tempfile.TemporaryDirectory() as tmp:
            td = rb.make_pkg(tmp, t.get('fixture'))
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
    if '--check' in sys.argv[1:]:
        base = json.load(open(OUT, encoding='utf-8'))
        bad = []
        for g, b in base.items():
            bt, bn = b['counts']['total'], b['counts']['functions']
            c = res.get(g, {}).get('counts', {'total': 0, 'functions': 0})
            # 割合の比較を整数で: total / functions < bt / bn。関数が 0 件になったのも退行 (対象を読めなくなった)。
            if c['functions'] == 0 or c['total'] * bn < bt * c['functions']:
                bad.append(f"{g}: total {c['total']}/{c['functions']} < baseline {bt}/{bn}")
        if bad:
            print('term stats: total の割合が tests/term_baseline.json を下回った:')
            for x in bad:
                print('  ' + x)
            return 1
        print('term stats: total の割合は基準線以上')
    if '--update' in sys.argv[1:]:
        with open(OUT, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(res, f, ensure_ascii=False, indent=2)
            f.write('\n')
        print('updated: tests/term_baseline.json')
    return 0


if __name__ == '__main__':
    sys.exit(main())
