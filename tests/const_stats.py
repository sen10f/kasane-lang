#!/usr/bin/env python3
"""段 3 の const の評価の照合 (設計_信頼の変換.md 5.5 の 1、stage0/src/const_xcheck.rs) を全コーパスで数える。
使い方: python3 tests/const_stats.py

対象の群は tests/term_stats.py と同じ (apps/・examples/・ui/・selfhost/ の下の全パッケージと、E1 の課題の参照解)。
`KSN_CONST_STATS=1` のとき検査器が stderr に出す `CONSTX same=.. mismatch=.. agg=.. outside=.. unlowered=.. limit=..` を
群ごとに足し、照らせなかった初期化式 (`CONSTX- 名前 理由`) の理由を種類ごとに数える。食い違い (E9066) が 1 件でもあれば 1 で終わる。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import os
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import term_stats as ts  # noqa: E402

ENV = dict(ts.ENV, KSN_CONST_STATS='1')
del ENV['KSN_TERM_STATS']
KEYS = ['same', 'mismatch', 'agg', 'outside', 'unlowered', 'limit']


def run(cwd, tot, why):
    r = subprocess.run([ts.KSN, 'check'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'const stats: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    for ln in r.stderr.splitlines():
        if ln.startswith('CONSTX '):
            for kv in ln.split()[1:]:
                k, n = kv.split('=')
                tot[k] += int(n)
        elif ln.startswith('CONSTX- '):
            f = ln.split(' ', 3)
            kind = f[2].rstrip(':') + (' ' + f[3].split(' ')[0] if len(f) > 3 and f[2] == 'outside:' else '')
            why[kind] = why.get(kind, 0) + 1
    if 'E9066' in r.stdout + r.stderr:
        print(f'const stats: {cwd} で食い違い (E9066):')
        print((r.stdout + r.stderr)[-1500:])


def main():
    if not os.path.isfile(ts.KSN):
        print(f'const stats: ksn が無い ({ts.KSN})')
        return 2
    bad = 0
    for g in ['apps', 'examples', 'ui', 'selfhost', 'bench']:
        tot, why = dict.fromkeys(KEYS, 0), {}
        if g == 'bench':
            for t in ts.TASKS:
                ref = os.path.join(ts.ROOT, 'bench', 'tasks', t['id'], 'reference.ksnl')
                if not os.path.isfile(ref):
                    continue
                with tempfile.TemporaryDirectory() as tmp:
                    td = ts.rb.make_pkg(tmp, t.get('fixture'))
                    src = open(ref, encoding='utf-8').read().rstrip('\n') + '\n'
                    if t.get('tests'):
                        src += '\n' + t['tests'].rstrip('\n') + '\n'
                    open(os.path.join(td, 'src', 'bench.ksnl'), 'w', newline='\n', encoding='utf-8').write(src)
                    run(td, tot, why)
        else:
            for d in ts.uf.packages(g):
                run(d, tot, why)
        bad += tot['mismatch']
        print(f"const: {g}: " + ' '.join(f'{k} {tot[k]}' for k in KEYS) + ('; 照らせなかった理由: ' + ', '.join(f'{k} {n}' for k, n in sorted(why.items())) if why else ''))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
