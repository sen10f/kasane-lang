#!/usr/bin/env python3
"""段 5 の終わりの条件 (設計_改修計画.md 段 5、設計_証明の導入.md 2.2): TAST の判定 (`arith_proof`) と KIR の区間の検算 (`kverify::arith`) の食い違いが 0 件。
使い方: python3 tests/ivl_stats.py [--check] [--fuzz N [--seed S]]

対象: apps/・examples/・ui/・selfhost/・stage0/tests/data/ の下で kasane.toml を持つ全パッケージ (`ksn check`)、E1 の課題の参照解 (bench/tasks/*/reference.ksn)、
`--fuzz N` で tools/fuzz/fuzz.py の生成器が作る N 本 (そのまま `panics may` のものと、全部を `panics never` に替えて check が通ったもの)。
`KSN_IVL_STATS=1` のとき検査器が stderr に出す `IVL<TAB>ファイル<TAB>鍵<TAB>origin<TAB>never|may<TAB>kir_ok=,kir_bad=,tast=,why=` を読む
(stage0/src/kir_term.rs の ivl_stats_hidden)。同じ関数は鍵ごとに 1 回だけ数える。
食い違い:
  (a) never の関数で kir_bad > 0: 前段が通した義務を検算器が証拠から読めない (ネイティブのビルドでは E9072 になる形)。
  (b) tast > kir_ok (利用者の総称でない関数): 前段が示した加減・契約の節点が、最終の KIR の検算で足りない (前段の過大な主張か、下ろしで消えた節点)。
参考: may の関数の kir_bad は食い違いではない (前段が何も言っていない義務)。KIR だけが示せた分 (kir_ok - tast) は余りとして数える。
--check は食い違いが 1 件でもあれば終了コード 1。前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import os
import re
import subprocess
import sys
import tempfile

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tests'))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
sys.path.insert(0, os.path.join(ROOT, 'tools', 'fuzz'))
import uncertain_floor as uf  # noqa: E402

KSN = uf.KSN
ENV = dict(os.environ, KSN_IVL_STATS='1', KSN_CHECK_CACHE='0', KSN_STDLIB=os.path.join(ROOT, 'spec', 'stdlib'))


def parse(cwd, err):
    """{(ファイル, 鍵, origin): (never|may, ok, bad, tast, why)}。"""
    out = {}
    for ln in err.splitlines():
        f = ln.split('\t')
        if f[0] == 'IVLERR':
            print(f'ivl stats: {cwd}: 最終の KIR が作れない: {f[1][:200]}')
        if len(f) != 6 or f[0] != 'IVL':
            continue
        kv = dict(x.split('=', 1) for x in f[5].split(','))
        t = kv['tast']
        out[(os.path.normpath(os.path.join(cwd, f[1])), f[2], f[3])] = (f[4], int(kv['kir_ok']), int(kv['kir_bad']), None if t == '-' else int(t), kv['why'])
    return out


def run(cwd):
    r = subprocess.run([KSN, 'check'], cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
    if r.returncode < 0 or 'panicked at' in r.stderr:
        print(f'ivl stats: ksn check が {cwd} で異常終了した (rc={r.returncode})')
        print(r.stderr[-800:])
        sys.exit(2)
    return parse(cwd, r.stderr)


def bench():
    import run_bench as rb
    from tasks import TASKS
    found = {}
    for t in TASKS:
        ref = os.path.join(ROOT, 'bench', 'tasks', t['id'], 'reference.ksn')
        if not os.path.isfile(ref):
            continue
        with tempfile.TemporaryDirectory() as tmp:
            td = rb.make_pkg(tmp, t.get('fixture'))
            src = open(ref, encoding='utf-8').read().rstrip('\n') + '\n'
            if t.get('tests'):
                src += '\n' + t['tests'].rstrip('\n') + '\n'
            open(os.path.join(td, 'src', 'bench.ksn'), 'w', newline='\n', encoding='utf-8').write(src)
            for (_, k, o), v in run(td).items():
                found[(t['id'], k, o)] = v
    return found


def fuzz(n, seed):
    """fuzz.py の生成器の出力 (生成したまま / 全関数を panics never に替えたもの)。check が通らない生成は数えない。"""
    import fuzz as fz
    found = {}
    skipped = 0
    for pid in range(n):
        with tempfile.TemporaryDirectory() as tmp:
            res = fz.make_pkg(tmp, seed, pid)
            if res is None:
                skipped += 1
                continue
            root = res[0]
            fz.canonicalize(KSN, root)
            path = os.path.join(root, 'src', 'fuzz.ksn')
            src = open(path, encoding='utf-8').read()
            for tag, text in (('may', src), ('never', re.sub(r'(?m)^(fn \S.*) panics may$', r'\1 panics never', src))):
                if tag == 'never' and text == src:
                    continue
                open(path, 'w', encoding='utf-8').write(text)
                r = subprocess.run([KSN, 'check'], cwd=root, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
                if r.returncode < 0 or 'panicked at' in r.stderr:
                    print(f'ivl stats: fuzz {pid} {tag}: 異常終了\n' + r.stderr[-400:])
                    sys.exit(2)
                if r.returncode != 0:
                    skipped += 1
                    continue
                for (fl, k, o), v in parse(root, r.stderr).items():
                    found[(f'{tag}{pid}', k, o)] = v
    print(f'ivl fuzz: {n} 本、check が通らず数えなかった {skipped}')
    return found


def report(name, found, bad_out):
    """鍵ごとに 1 回数える (stdlib は群をまたいで呼び出し側で 1 回にする)。"""
    c = dict(fns=0, never=0, ok=0, bad_may=0, a=0, b=0, extra=0)
    for (fl, k, o), (mode, ok, bad, tast, why) in sorted(found.items()):
        c['fns'] += 1
        c['never'] += mode == 'never'
        c['ok'] += ok
        if mode == 'never' and bad:
            c['a'] += 1
            bad_out.append(f'(a) {name} {os.path.basename(fl)} {k}: 検算器が読めない {bad} 件 ({why})')
        elif mode == 'may':
            c['bad_may'] += bad
        if tast is not None:
            if tast > ok:
                c['b'] += 1
                bad_out.append(f'(b) {name} {os.path.basename(fl)} {k}: 前段 {tast} 節点 > 検算で足りる {ok}')
            else:
                c['extra'] += ok - tast
    print(f"ivl: {name}: 関数 {c['fns']} (never {c['never']})、検算が通った義務 {c['ok']}、(a) never で読めない {c['a']}、(b) 前段の過大 {c['b']}、"
          f"may の読めない義務 {c['bad_may']} (食い違いではない)、KIR だけが示せた余り {c['extra']}")
    return c['a'] + c['b']


def main():
    if not os.path.isfile(KSN):
        print(f'ivl stats: ksn が無い ({KSN})')
        return 2
    args = sys.argv[1:]
    nfuzz = int(args[args.index('--fuzz') + 1]) if '--fuzz' in args else 0
    seed = int(args[args.index('--seed') + 1]) if '--seed' in args else 1
    groups = {}
    for g in ['apps', 'examples', 'ui', 'selfhost', 'stage0/tests/data']:
        found = {}
        for d in uf.packages(g):
            found.update(run(d))
        groups[g] = found
    groups['bench'] = bench()
    if nfuzz:
        groups['fuzz'] = fuzz(nfuzz, seed)
    if not any(groups.values()):
        print('ivl stats: IVL の行が 1 つも出ない (KSN_IVL_STATS の無い古い ksn か)')
        return 2
    # std の関数は群をまたいで鍵ごとに 1 回。
    std = {(k, o): v for g in groups.values() for (_, k, o), v in g.items() if o.startswith('stdlib')}
    bad_out = []
    n = 0
    for g, found in groups.items():
        n += report(g, {k: v for k, v in found.items() if not k[2].startswith('stdlib')}, bad_out)
    n += report('stdlib', {('std', k, o): v for (k, o), v in std.items()}, bad_out)
    for x in bad_out[:40]:
        print('  ' + x)
    print(f'ivl stats: 食い違い {n} 件')
    return 1 if n and '--check' in args else 0


if __name__ == '__main__':
    sys.exit(main())
