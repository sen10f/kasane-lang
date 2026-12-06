#!/usr/bin/env python3
"""段 2a の影 (`KSN_2A=shadow`) で、効果の葉の表を版 2 (22 葉) にしたら出るはずの診断の符号を群ごとに数える
(docs/plan/実装計画.d/stage2-steps.md の 2aS)。使い方: python3 -I tests/leaf_shadow.py

対象: 標準ライブラリ (`ksn check-stdlib`)、apps/・ui/・selfhost/・examples/ の下で kasane.toml を持つ全パッケージ
(uncertain_floor.py の packages()・run() と同じ選び方)、bench の参照解 (bench/tasks/<id>/reference.ksnl を 1 本ずつ
一時パッケージにする)、stage0/tests/data/linear_ok の入力 (1 本ずつ一時パッケージにする)。
検査器が `KSN_2A=shadow` のとき stderr に出す `D2A<TAB>ファイル<TAB>鍵<TAB>版 2 の葉<TAB>符号,符号..` の行を読む。
1 つの関数は群の中で 1 回だけ数える。符号は関数ごとに 1 つずつ数え、`functions` は行の出た関数の数、`clean` は
そのうち出るはずの符号が無い関数の数、`uncertain` は版 2 の葉が決まらない (`?`) 関数の数 (名前の検査の符号だけが出る)。E4033 (未知の名前) は、候補が 1 つに決まるもの (`E4033=1`) と決まらないもの
(`E4033=0`) に分けて数える (Q25 の材料)。

run_tests.py には入れない (版 2 を既定にする EF4 で消す)。WSL の ksn を Windows の Python から呼ぶときは
`WSLENV=KSN_2A/u:KSN_CHECK_CACHE/u` を渡し、最初に 1 題で D2A の行が出ることを確かめる (出なければ止める)。
"""
import collections
import glob
import os
import shutil
import subprocess
import sys
import tempfile

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tests'))
import uncertain_floor as uf  # noqa: E402

ENV = dict(uf.ENV, KSN_2A='shadow', KSN_CHECK_CACHE='0')
uf.ENV = ENV
TOML = '[package]\nname = "{n}"\nversion = "0.1.0"\nedition = 1\n\n[dependencies]\n'
PROBE = 'fn t.f() -> () uses [io.console] panics never\n    std.io.print_line("x")\nend t.f\n'


def parse(err):
    """{(ファイル, 鍵): [符号]}。"""
    out = {}
    for ln in err.splitlines():
        f = ln.split('\t')
        if len(f) == 5 and f[0] == 'D2A':
            out[(f[1], f[2])] = [x for x in f[4].split(',') if x] + (['?'] if f[3] == '?' else [])
    return out


def run(args, cwd):
    r = subprocess.run([uf.KSN] + args, cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'leaf shadow: ksn {" ".join(args)} が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    return parse(r.stderr)


def single(name, src, tmp, pkg='t'):
    """1 本のソースを一時パッケージ `pkg` にして check し、影の行を返す。"""
    d = os.path.join(tmp, name)
    os.makedirs(os.path.join(d, 'src'))
    open(os.path.join(d, 'kasane.toml'), 'w', newline='\n').write(TOML.format(n=pkg))
    open(os.path.join(d, 'kasane.lock'), 'w', newline='\n').write('version = 1\n')
    open(os.path.join(d, 'src', pkg + '.ksnl'), 'w', newline='\n', encoding='utf-8').write(src)
    subprocess.run([uf.KSN, 'fmt'], cwd=d, capture_output=True, env=ENV)
    return {(name + '/' + f, k): v for (f, k), v in run(['check'], d).items()}


def count(found):
    c = collections.Counter(functions=len(found))
    for codes in found.values():
        if not [x for x in codes if x != '?']:
            c['clean'] += 1
        for x in codes:
            c['uncertain' if x == '?' else x] += 1
    return dict(sorted(c.items()))


def main():
    if not os.path.isfile(uf.KSN):
        print(f'leaf shadow: ksn が無い ({uf.KSN})')
        return 2
    tmp = tempfile.mkdtemp(prefix='leaf_shadow_')
    try:
        if not single('probe', PROBE, tmp):
            print('leaf shadow: KSN_2A=shadow で D2A の行が出ない (古い ksn か、WSL なら WSLENV=KSN_2A/u を渡していない)')
            return 2
        got = {'stdlib': count(run(['check-stdlib'], ROOT))}
        for g in uf.GROUPS[1:]:
            found = {}
            for d in uf.packages(g):
                for (f, k), codes in run(['check'], d).items():
                    found[(os.path.normpath(os.path.join(d, f)), k)] = codes
            got[g] = count(found)
        found = {}
        for p in sorted(glob.glob(os.path.join(ROOT, 'bench', 'tasks', '*', 'reference.ksnl'))):
            tid = os.path.basename(os.path.dirname(p))
            if os.path.isdir(os.path.join(os.path.dirname(p), 'fixture')):
                continue  # 依存の雛形を要る課題 (FFI) は一時パッケージ 1 本では検査できない
            found.update(single('bench_' + tid, open(p, encoding='utf-8').read(), tmp, 'bench'))
        got['bench'] = count(found)
        found = {}
        for p in sorted(glob.glob(os.path.join(ROOT, 'stage0', 'tests', 'data', 'linear_ok', '*.ksnl'))):
            found.update(single('lin_' + os.path.basename(p)[:-5], open(p, encoding='utf-8').read(), tmp))
        got['linear_ok'] = count(found)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    total = collections.Counter()
    for g, c in got.items():
        total.update(c)
        print(f'shadow: {g}: ' + ', '.join(f'{k} {v}' for k, v in c.items()))
    print('shadow: total: ' + ', '.join(f'{k} {v}' for k, v in sorted(total.items())))
    return 0


if __name__ == '__main__':
    sys.exit(main())
