#!/usr/bin/env python3
"""型つきの Ptr を段 5 で入れるかの材料 (設計_信頼の変換.md 2.1 の 1・8 章の 26、改修計画の決定 45): 最終の KIR の MemLoad・MemStore・PtrAdd (と番地を参照に変える bitcast、toref) を
出どころ (origin) と指す先の分類 (stage0/src/kverify/memstats.rs) ごとに数え、区域の表で型と範囲まで検算になる形 (slot・field・param) の割合を出す。
使い方: python3 tests/mem_stats.py

対象の群: apps/・examples/・ui/・selfhost/ の下で kasane.toml を持つ全パッケージ (`ksn check`)。`KSN_MEM_STATS=1` のとき検査器が stderr に出す
`MEM<TAB>ファイル<TAB>鍵<TAB>origin<TAB>命令.分類=数,..` を読む。群ごとに利用者の関数 (user) と下ろしの補助 (rt) を数え、標準ライブラリの関数
(stdlib・stdlib-inst) は全群を通して鍵ごとに 1 回だけ数えて stdlib の群にまとめる。門ではなく報告だけ。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import os
import subprocess
import sys

import term_stats as ts

ENV = dict(ts.ENV, KSN_MEM_STATS='1')
del ENV['KSN_TERM_STATS']
KINDS = ['slot', 'field', 'param', 'slot-dyn', 'buf', 'opaque']
OK = {'slot', 'field', 'param'}


def run(cwd):
    """{(ファイル, 鍵, origin): {(命令, 分類): 数}}。"""
    r = subprocess.run([ts.KSN, 'check'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'mem stats: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    out = {}
    for ln in r.stderr.splitlines():
        f = ln.split('\t')
        if f[0] == 'MEMERR':
            print(f'mem stats: {cwd}: 最終の KIR が作れない: {f[1][:200]}')
        if len(f) != 5 or f[0] != 'MEM':
            continue
        c = {}
        for x in f[4].split(','):
            k, n = x.rsplit('=', 1)
            op, kind = k.split('.', 1)
            c[(op, kind)] = int(n)
        out[(os.path.normpath(os.path.join(cwd, f[1])), f[2], f[3])] = c
    return out


def show(name, funcs):
    """funcs: [{(命令, 分類): 数}]。命令の種類ごとに分類の数と検算になる割合を出す。"""
    for ops in (('load', 'store'), ('ptradd',), ('toref',)):
        tot = {}
        for c in funcs:
            for (op, kind), n in c.items():
                if op in ops:
                    tot[kind] = tot.get(kind, 0) + n
        s = sum(tot.values())
        if not s:
            continue
        ok = sum(n for k, n in tot.items() if k in OK)
        cols = ', '.join(f'{k} {tot[k]}' for k in KINDS if k in tot)
        print(f"mem: {name} {'+'.join(ops)}: 検算になる {ok}/{s} ({100 * ok / s:.1f}%); {cols}")


def main():
    if not os.path.isfile(ts.KSN):
        print(f'mem stats: ksn が無い ({ts.KSN})')
        return 2
    std = {}
    any_line = False
    for g in ['apps', 'examples', 'ui', 'selfhost']:
        found = {}
        for d in ts.uf.packages(g):
            found.update(run(d))
        any_line = any_line or bool(found)
        for (_, key, o), c in found.items():
            if o.startswith('stdlib'):
                std[(key, o)] = c
        for o in ['user', 'rt']:
            # 下ろしの補助は同じ鍵がパッケージごとに出るので、群の中で鍵ごとに 1 回数える。利用者の関数はファイルと鍵で 1 回。
            fs = list({(key if o == 'rt' else (f, key)): c for (f, key, oo), c in found.items() if oo == o}.values())
            print(f'mem: {g} {o}: 関数 {len(fs)}')
            show(f'{g} {o}', fs)
    if not any_line:
        print('mem stats: MEM の行が 1 つも出ない (KSN_MEM_STATS の無い古い ksn か)')
        return 2
    for o in ['stdlib', 'stdlib-inst']:
        fs = [c for (_, oo), c in std.items() if oo == o]
        print(f'mem: {o}: 関数 {len(fs)}')
        show(o, fs)
    return 0


if __name__ == '__main__':
    sys.exit(main())
