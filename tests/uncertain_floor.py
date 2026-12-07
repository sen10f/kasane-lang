#!/usr/bin/env python3
"""D5 (効果の宣言と本体の完全一致) が「決まらない」(uncertain) として黙る関数を、理由ごとに数える
(設計_改修計画.md の A2、段 0)。使い方: python3 tests/uncertain_floor.py [--update]

対象: 標準ライブラリ (`ksn check-stdlib`) と、apps/・ui/・selfhost/・examples/ の下で kasane.toml を持つ全パッケージ
(`ksn check`。target/・broken/・tests/・third_party/ は除く)。`KSN_D5_STATS=1` のとき検査器が stderr に出す
`D5U<TAB>ファイル<TAB>関数<TAB>理由,理由..` の行を読む。1 つの関数は、群 (stdlib・apps・ui・selfhost・examples) の中で
1 回だけ数える (旧い検査と新しい検査の両方が同じ関数を出すのと、依存として読まれたパッケージの重複を除く)。
理由が複数ある関数は、各理由に 1 ずつ数える (`functions` は関数の数)。

表は tests/uncertain_floor.json (群 → 理由 → 件数)。どれかの件数が表より増えたら終了コード 1。
減ったら表を下げるよう note を出す (書き換えは --update のときだけ。増えた件数で表を上げることはしない)。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import json
import os
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KSN = os.environ.get('KSN') or os.path.join(ROOT, 'stage0', 'target', 'release', 'ksn' + ('.exe' if os.name == 'nt' else ''))
FLOOR_FILE = os.path.join(ROOT, 'tests', 'uncertain_floor.json')
GROUPS = ['stdlib', 'apps', 'ui', 'selfhost', 'examples']
SKIP_DIRS = ('target', 'broken', 'tests', 'third_party')
# 標準ライブラリは実行体に埋め込んだものではなく木の spec/stdlib を読む (再ビルドを忘れても今の木を数える)。
ENV = dict(os.environ, KSN_D5_STATS='1', KSN_CHECK_CACHE='0', KSN_STDLIB=os.path.join(ROOT, 'spec', 'stdlib'))


def packages(group):
    pkgs = []
    for dp, dns, fns in os.walk(os.path.join(ROOT, group)):
        dns[:] = sorted(d for d in dns if d not in SKIP_DIRS)
        if 'kasane.toml' in fns:
            pkgs.append(dp)
    return sorted(pkgs)


def parse(err):
    """{(ファイル, 関数): {理由}}。"""
    out = {}
    for ln in err.splitlines():
        f = ln.split('\t')
        if len(f) == 4 and f[0] == 'D5U':
            out.setdefault((f[1], f[2]), set()).update(x for x in f[3].split(',') if x)
    return out


def run(args, cwd, need_stats=False):
    r = subprocess.run([KSN] + args, cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    # 検査器が落ちると行が出ず件数が 0 に見えて通ってしまうので、異常終了はここで止める。
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'uncertain floor: ksn {" ".join(args)} が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    # 検査器は KSN_D5_STATS のとき、調べた関数の数の `D5N` の行を必ず出す (決まらない関数が 0 でも)。無ければ古い ksn。
    if need_stats and not any(ln.startswith('D5N\t') for ln in r.stderr.splitlines()):
        print(f'uncertain floor: ksn {" ".join(args)} が D5N の行を出さない (KSN_D5_STATS の無い古い ksn か)')
        sys.exit(2)
    return parse(r.stderr)


def count(found):
    c = {'functions': len(found)}
    for reasons in found.values():
        for x in reasons:
            c[x] = c.get(x, 0) + 1
    return dict(sorted(c.items()))


def main():
    if not os.path.isfile(KSN):
        print(f'uncertain floor: ksn が無い ({KSN})。先に cd stage0 && cargo build --release')
        return 2
    got = {'stdlib': count(run(['check-stdlib'], ROOT, need_stats=True))}
    for g in GROUPS[1:]:
        found = {}
        for d in packages(g):
            # ファイルの名前はパッケージからの相対なので、絶対パスにして依存 (`../kvlib` など) の重複を除く。
            for (f, fn), rs in run(['check'], d).items():
                found.setdefault((os.path.normpath(os.path.join(d, f)), fn), set()).update(rs)
        got[g] = count(found)
    floor = {}
    if os.path.isfile(FLOOR_FILE):
        with open(FLOOR_FILE, encoding='utf-8') as f:
            floor = json.load(f)
    fails, notes = [], []
    for g in GROUPS:
        fl, now = floor.get(g, {}), got[g]
        for k in sorted(set(fl) | set(now)):
            a, b = fl.get(k, 0), now.get(k, 0)
            if b > a:
                fails.append(f'{g}.{k}: {b} は表の {a} より多い (A2: D5 の決まらない形を増やさない。型の注釈か完全修飾で決まる形にする)')
            elif b < a:
                notes.append(f'{g}.{k} が {b} に減った (表 {a})。tests/uncertain_floor.json を下げる (--update)')
        print(f'uncertain: {g}: ' + ', '.join(f'{k} {v}' for k, v in now.items()))
    for x in fails:
        print('above floor: ' + x)
    for x in notes:
        print('note: ' + x)
    if '--update' in sys.argv[1:]:
        # 増えた行は上げない (下げる向きにしか書き換えない)。表に無い群は今の値で作る。
        new = {g: ({k: min(v, floor[g].get(k, 0)) for k, v in got[g].items() if floor[g].get(k, 0) > 0 and v > 0} if g in floor else got[g]) for g in GROUPS}
        with open(FLOOR_FILE, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(new, f, ensure_ascii=False, indent=2)
            f.write('\n')
        print('updated: tests/uncertain_floor.json')
    return 1 if fails else 0


if __name__ == '__main__':
    sys.exit(main())
