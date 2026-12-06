#!/usr/bin/env python3
"""fmt が畳めずに書き換えを見送った件数 (W0020) を、見送りの理由ごとに数える (段 1b の B2-2、手順書 stage1bc-steps.md)。
使い方: python3 -I tests/fold_floor.py [--update] [--jobs N]

`KSN_1B=b2` で `ksn check --json` を回し、W0020 の文面の `(理由)` を数える。群は apps/・ui/・selfhost/・examples/ の全パッケージと、
E1 の課題の参照解 (課題の試験と一緒に一時パッケージで)。同じ (ファイル・行) は群の中で 1 回だけ数える。
表は tests/fold_floor.json (理由 → 件数)。どれかの理由の件数が表より増えたら終了コード 1 (減る向きにしか変えない)。
減ったら note を出す (書き換えは --update のときだけ)。理由は fold の見送りの分岐 (fmt.rs の FOLD_* の場所) ごとに 1 つで、
行を消すのは fold がその分岐を畳めるようにしたときだけで、コーパスに無いだけの理由は 1 で残す (決定 16・Q4)。
run_tests.py に入れるのは b2 を既定にするとき (B2-3)。前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import json
import os
import re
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
FLOOR = os.path.join(ROOT, 'tests', 'fold_floor.json')
ENV = dict(os.environ, KSN_1B='b2', KSN_CHECK_CACHE='0', KSN_STDLIB=os.path.join(ROOT, 'spec', 'stdlib'))
REASON = re.compile(r'left the rewrite undone \(([^)]*)\)')
NL = '\n'


def run(cwd):
    r = subprocess.run([KSN, 'check', '--json'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'fold floor: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    out = {}
    for ln in r.stdout.splitlines():
        if '"W0020"' not in ln:
            continue
        d = json.loads(ln)
        m = REASON.search(d['message'])
        out[(os.path.normpath(os.path.join(cwd, d['file'] or '?')), d['line'])] = m.group(1) if m else '?'
    return out


def main():
    if not os.path.isfile(KSN):
        print(f'fold floor: ksn が無い ({KSN})')
        return 2
    n = int(sys.argv[sys.argv.index('--jobs') + 1]) if '--jobs' in sys.argv else (os.cpu_count() or 4)
    found = {}
    with tempfile.TemporaryDirectory() as work:
        dirs = [d for g in ['apps', 'ui', 'selfhost', 'examples'] for d in uf.packages(g)]
        for t in TASKS:
            ref = os.path.join(ROOT, 'bench', 'tasks', t['id'], 'reference.ksnl')
            if not os.path.isfile(ref):
                continue
            d = os.path.join(work, t['id'])
            os.makedirs(os.path.join(d, 'src'))
            open(os.path.join(d, 'kasane.toml'), 'w', newline=NL).write(rb.TOML)
            open(os.path.join(d, 'kasane.lock'), 'w', newline=NL).write('version = 1' + NL)
            src = open(ref, encoding='utf-8').read().rstrip(NL) + NL
            if t.get('tests'):
                src += NL + t['tests'].rstrip(NL) + NL
            open(os.path.join(d, 'src', 'bench.ksnl'), 'w', newline=NL, encoding='utf-8').write(src)
            dirs.append(d)
        with ThreadPoolExecutor(n) as ex:
            for r in ex.map(run, dirs):
                found.update(r)
    got = {}
    for why in found.values():
        got[why] = got.get(why, 0) + 1
    floor = json.load(open(FLOOR, encoding='utf-8')) if os.path.isfile(FLOOR) else {}
    print('fold floor: ' + (', '.join(f'{k} {v}' for k, v in sorted(got.items())) or 'W0020 は 0 件'))
    bad = 0
    for k, v in sorted(got.items()):
        if v > floor.get(k, 0):
            bad += 1
            print(f'  増えた: {k}: {floor.get(k, 0)} -> {v}')
    for k, v in sorted(floor.items()):
        if got.get(k, 0) < v and v > 1:
            print(f'  note: 減った: {k}: {v} -> {got.get(k, 0)} (--update で表を下げる)')
    if '--update' in sys.argv[1:]:
        # コーパスに無いだけの理由は 1 で残す (0 にすると誤りへ切り替える対象になる。Q4)。
        new = {k: max(1, min(v, got.get(k, 0))) for k, v in floor.items()}
        for k, v in got.items():
            new.setdefault(k, v)
        with open(FLOOR, 'w', encoding='utf-8', newline=NL) as f:
            json.dump(dict(sorted(new.items())), f, ensure_ascii=False, indent=2)
            f.write(NL)
        print('updated: tests/fold_floor.json')
        return 0
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
