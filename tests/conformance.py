#!/usr/bin/env python3
"""適合試験 (spec/conformance): 意味の基準の規則ごとの `<名>.ksnl` を VM (`ksn run --engine=vm`) とネイティブ (`ksn build --release` の実行ファイル) で走らせ、
`<名>.expect.toml` (stdout・exit・stderr_line) と照らす。wasm は対象に入れない (承認 Q9)。期待値は仕様書の例とは共有しない。
使い方: python3 -I tests/conformance.py [--ksn PATH] [--only P4] [--jobs 8]
期待値の欄: stdout (全体が一致)、exit (終了コード)、stderr_line (stderr の診断の行 (`panic: `・`Error: ` で始まる行) がちょうどこの 1 行。
省けば見ない)、unsafe = true (t を unsafe のモジュールにする)。知らない欄は誤り。VM は `--engine=vm` で走らせ、木走査への退避は失敗にする
(環境の KSN_ENGINE は外す)。1 件でも合わなければ、また照らす入力が 0 件なら終了コード 1。
"""
import argparse, concurrent.futures as cf, glob, os, shutil, subprocess, sys, tempfile, tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOML = '[package]\nname = "t"\nversion = "0.1.0"\nedition = 1\nentry = "t.main"\n\n{unsafe}[dependencies]\n'
ap = argparse.ArgumentParser()
ap.add_argument('--ksn', default=os.path.join(ROOT, 'stage0/target/release/ksn'))
ap.add_argument('--only', default='', help='規則の番号 (ディレクトリ名) をカンマ区切りで')
ap.add_argument('--jobs', type=int, default=8)
ap.add_argument('--timeout', type=int, default=120)
a = ap.parse_args()
ksn = os.path.abspath(a.ksn)
ENV = {k: v for k, v in os.environ.items() if k != 'KSN_ENGINE'}
KEYS = {'stdout', 'exit', 'stderr_line', 'unsafe'}


def run(cmd, cwd):
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=a.timeout, stdin=subprocess.DEVNULL, env=ENV)
        return p.returncode, p.stdout.decode('utf-8', 'replace'), p.stderr.decode('utf-8', 'replace')
    except subprocess.TimeoutExpired:
        return 'timeout', '', ''


def compare(engine, got, exp):
    rc, out, err = got
    bad = []
    if rc != exp['exit']:
        bad.append(f'exit {rc} != {exp["exit"]}')
    if out != exp.get('stdout', ''):
        bad.append(f'stdout {out[:200]!r} != {exp.get("stdout", "")!r}')
    # 1 回の実行で診断は 1 件 (PL0): 診断の行がちょうど期待の 1 行であること。
    diag = [l for l in err.splitlines() if l.startswith(('panic: ', 'Error: '))]
    if 'stderr_line' in exp and diag != [exp['stderr_line']]:
        bad.append(f'stderr の診断の行 {diag!r} が [{exp["stderr_line"]!r}] でない: {err[-300:]!r}')
    if 'vm engine skipped' in err:
        bad.append('木走査へ退避した')
    return [f'{engine}: {b}' for b in bad]


def job(src):
    name = os.path.relpath(src, os.path.join(ROOT, 'spec/conformance'))
    exp = tomllib.load(open(src[:-5] + '.expect.toml', 'rb'))
    if set(exp) - KEYS:
        return name, [f'.expect.toml に知らない欄: {sorted(set(exp) - KEYS)}']
    d = tempfile.mkdtemp(prefix='ksn_conf_')
    try:
        os.makedirs(os.path.join(d, 'src'))
        open(os.path.join(d, 'kasane.toml'), 'w').write(TOML.format(unsafe='[unsafe]\nmodules = ["t"]\n\n' if exp.get('unsafe') else ''))
        open(os.path.join(d, 'kasane.lock'), 'w').write('version = 1\n')
        shutil.copy(src, os.path.join(d, 'src', 't.ksnl'))
        bad = compare('vm', run([ksn, 'run', '--engine=vm'], d), exp)
        b = run([ksn, 'build', '--release'], d)
        exe = os.path.join(d, 'target', 'release', 't.exe' if os.name == 'nt' else 't')
        if b[0] != 0 or not os.path.exists(exe):
            bad.append(f'native: build に失敗 ({b[0]}): {b[2][-300:]!r}')
        else:
            bad += compare('native', run([exe], d), exp)
        return name, bad
    finally:
        shutil.rmtree(d, ignore_errors=True)


only = set(filter(None, a.only.split(',')))
srcs = sorted(s for s in glob.glob(os.path.join(ROOT, 'spec/conformance/*/*.ksnl'))
              if not only or os.path.basename(os.path.dirname(s)) in only)
missing = [s for s in srcs if not os.path.exists(s[:-5] + '.expect.toml')]
if not srcs:
    sys.exit('照らす入力が 0 件 (--only の誤り?)')
if missing:
    sys.exit('期待値 (.expect.toml) が無い: ' + ', '.join(os.path.relpath(m, ROOT) for m in missing))
fails = 0
with cf.ThreadPoolExecutor(a.jobs) as ex:
    for name, bad in ex.map(job, srcs):
        print(('ok   ' if not bad else 'FAIL ') + name)
        for b in bad:
            print('     ' + b)
        fails += bool(bad)
print(f'conformance: {len(srcs) - fails}/{len(srcs)} ok')
sys.exit(1 if fails else 0)
