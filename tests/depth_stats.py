#!/usr/bin/env python3
"""G12 の (d) の計測: 根 (入口・試験・spawn の本体) のうち、呼び出しの深さの上界 D(r) が示せた割合と、上界の無い理由の種類ごとの件数を数える
(設計_信頼の変換.md 2.12)。使い方: python3 tests/depth_stats.py

対象の群は tests/term_stats.py と同じ (apps/・examples/ の下で kasane.toml を持つ全パッケージと、E1 の課題の参照解)。
`KSN_DEPTH_STATS=1` のとき検査器が stderr に出す `DEPTH<TAB>ファイル<TAB>根<TAB>entry|test|spawn<TAB>D|unbounded:理由,..` を読む。
理由は種類 (recursion・indirect・extern・missing・unlowered) でまとめ、1 つの根で同じ種類は 1 回だけ数える。証明書と lock の depth_bound はまだ無いので、門ではなく報告だけ。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import os
import re
import subprocess
import sys

import term_stats as ts

ENV = dict(ts.ENV, KSN_DEPTH_STATS='1')
del ENV['KSN_TERM_STATS']


def run(cwd):
    """{(ファイル, 根): (種類, 値)}。"""
    r = subprocess.run([ts.KSN, 'check'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'depth stats: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    out = {}
    for ln in r.stderr.splitlines():
        f = ln.split('\t')
        if len(f) == 5 and f[0] == 'DEPTH':
            out[(os.path.normpath(os.path.join(cwd, f[1])), f[2])] = (f[3], f[4])
    return out


def main():
    if not os.path.isfile(ts.KSN):
        print(f'depth stats: ksn が無い ({ts.KSN})')
        return 2
    ts.run = run  # 参照解の群は term_stats の bench() をそのまま使い、行の読み方だけ替える
    got = {}
    for g in ['apps', 'examples']:
        found = {}
        for d in ts.uf.packages(g):
            found.update(run(d))
        got[g] = found
    got['bench'] = ts.bench()
    if not any(got.values()):
        print('depth stats: DEPTH の行が 1 つも出ない (KSN_DEPTH_STATS の無い古い ksn か)')
        return 2
    for g, found in got.items():
        for kind in ['entry', 'test', 'spawn']:
            vals = [v for k, v in found.values() if k == kind]
            if not vals:
                continue
            ds = [int(v) for v in vals if v.isdigit()]
            why = {}
            for v in vals:
                if v.startswith('unbounded:'):
                    # 鍵そのものに `,` が入る (総称の引数) ので、理由の種類は語で拾う。
                    for w in sorted(set(re.findall(r'(?:^|,)(recursion|indirect|extern|missing|unlowered)', v[len('unbounded:'):]))):
                        why[w] = why.get(w, 0) + 1
            top = f', 最大の D {max(ds)}' if ds else ''
            print(f"depth: {g} {kind}: bounded {len(ds)}/{len(vals)} ({100 * len(ds) / len(vals):.1f}%){top}; " + ', '.join(f'{k} {n}' for k, n in sorted(why.items(), key=lambda kv: -kv[1])))
    return 0


if __name__ == '__main__':
    sys.exit(main())
