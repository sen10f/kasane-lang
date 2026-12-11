#!/usr/bin/env python3
"""適合試験 (spec/conformance): 意味の基準の規則ごとの `<名>.ksn` を VM (`ksn run --engine=vm`) とネイティブ (`ksn build --release` の実行ファイル) で走らせ、
`<名>.expect.toml` (stdout・exit・stderr_line) と照らす。wasm は対象に入れない (承認 Q9)。期待値は仕様書の例とは共有しない。
使い方: python3 -I tests/conformance.py [--ksn PATH] [--ref-ksn PATH (test-hooks の ksn。kir_exec の脚を足す)] [--only P4] [--jobs 8] [--json FILE]
  `--json FILE`: 結果 ({ "P4/div_zero": {"vm": "ok", "native": "ok"}, .. }。値は ok / xfail / FAIL / XPASS) を書く。docs/engine-matrix.md の生成 (tests/engine_matrix.py) の入力
期待値の欄: reject = "E2086" (拒否の項目。`ksn check` が失敗しその符号が出る。実行はしない)、stdout (全体が一致)、exit (終了コード)、stderr_line (stderr の診断の行 (`panic: `・`Error: ` で始まる行) がちょうどこの 1 行。
省けば見ない)、unsafe = true (t を unsafe のモジュールにする)、
xfail = "理由" (意味の基準で決めたが処理系がまだ直していない期待値。両実行系とも合わないことを要求し、合ってしまったら XPASS で失敗にする = 直ったら xfail を外す)。知らない欄は誤り。VM は `--engine=vm` で走らせ、木走査への退避は失敗にする
(環境の KSN_ENGINE は外す)。1 件でも合わなければ、また照らす入力が 0 件なら終了コード 1。
"""
import argparse, concurrent.futures as cf, glob, json, os, shutil, subprocess, sys, tempfile, tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOML = '[package]\nname = "t"\nversion = "0.1.0"\nedition = 1\nentry = "t.main"\n\n{unsafe}[dependencies]\n'
ap = argparse.ArgumentParser()
ap.add_argument('--ksn', default=os.path.join(ROOT, 'stage0/target/release/ksn'))
ap.add_argument('--ref-ksn', default='', help='feature test-hooks の ksn。渡すと、参照実行器 kir_exec (隠しの KSN_REF_ENGINE) の脚も足して期待値と照らす (信頼の変換 5.6)')
ap.add_argument('--only', default='', help='規則の番号 (ディレクトリ名) をカンマ区切りで')
ap.add_argument('--jobs', type=int, default=8)
ap.add_argument('--timeout', type=int, default=120)
ap.add_argument('--json', default='')
a = ap.parse_args()
ksn = os.path.abspath(a.ksn)
refksn = os.path.abspath(a.ref_ksn) if a.ref_ksn else ''
ENV = {k: v for k, v in os.environ.items() if k != 'KSN_ENGINE'}
KEYS = {'stdout', 'exit', 'stderr_line', 'unsafe', 'xfail', 'reject'}


def run(cmd, cwd, env=None):
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=a.timeout, stdin=subprocess.DEVNULL, env=dict(ENV, **env) if env else ENV)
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
    if 'E9040' in err:
        bad.append('VM が下ろせず E9040 で止まった')
    return [f'{engine}: {b}' for b in bad]


def job(src):
    name = os.path.relpath(src, os.path.join(ROOT, 'spec/conformance'))
    exp = tomllib.load(open(src[:-4] + '.expect.toml', 'rb'))
    if set(exp) - KEYS:
        return name, [f'.expect.toml に知らない欄: {sorted(set(exp) - KEYS)}'], {}
    d = tempfile.mkdtemp(prefix='ksn_conf_')
    try:
        os.makedirs(os.path.join(d, 'src'))
        open(os.path.join(d, 'kasane.toml'), 'w').write(TOML.format(unsafe='[unsafe]\nmodules = ["t"]\n\n' if exp.get('unsafe') else ''))
        open(os.path.join(d, 'kasane.lock'), 'w').write('version = 1\n')
        shutil.copy(src, os.path.join(d, 'src', 't.ksn'))
        if 'reject' in exp:
            # 拒否の項目: `ksn check` が失敗し、診断にこの符号が出ること (実行系は関係しない。状態の欄は check)。
            rc, out, err = run([ksn, 'check'], d)
            bad = [] if rc not in (0, 'timeout') and exp['reject'] in out + err else [f'check: {exp["reject"]} で拒まれるはず (終了 {rc}): {(out + err)[-300:]!r}']
            return name, bad, {'check': 'FAIL' if bad else 'ok'}
        res = {'vm': compare('vm', run([ksn, 'run', '--engine=vm'], d), exp)}
        if refksn:
            res['ref'] = compare('ref', run([refksn, 'run', '--engine=vm'], d, {'KSN_REF_ENGINE': 'kir_exec'}), exp)
        b = run([ksn, 'build', '--release'], d)
        exe = os.path.join(d, 'target', 'release', 't.exe' if os.name == 'nt' else 't')
        if b[0] != 0 or not os.path.exists(exe):
            res['native'] = [f'native: build に失敗 ({b[0]}): {b[2][-300:]!r}']
        else:
            res['native'] = compare('native', run([exe], d), exp)
        status, bad = {}, []
        for e, bs in res.items():
            if 'xfail' in exp:
                status[e] = 'xfail' if bs else 'XPASS'
                if not bs:
                    bad.append(f'{e}: xfail ({exp["xfail"]}) なのに通った。xfail を外す')
            else:
                status[e] = 'FAIL' if bs else 'ok'
                bad += bs
        return name, bad, status
    finally:
        shutil.rmtree(d, ignore_errors=True)


only = set(filter(None, a.only.split(',')))
srcs = sorted(s for s in glob.glob(os.path.join(ROOT, 'spec/conformance/*/*.ksn'))
              if not only or os.path.basename(os.path.dirname(s)) in only)
missing = [s for s in srcs if not os.path.exists(s[:-4] + '.expect.toml')]
if not srcs:
    sys.exit('照らす入力が 0 件 (--only の誤り?)')
if missing:
    sys.exit('期待値 (.expect.toml) が無い: ' + ', '.join(os.path.relpath(m, ROOT) for m in missing))
fails = 0
allres = {}
with cf.ThreadPoolExecutor(a.jobs) as ex:
    for name, bad, st in ex.map(job, srcs):
        allres[name[:-4]] = st
        print(('ok   ' if not bad else 'FAIL ') + name + ('  (xfail)' if 'xfail' in st.values() else ''))
        for b in bad:
            print('     ' + b)
        fails += bool(bad)
if a.json:
    json.dump(allres, open(a.json, 'w'), indent=1, sort_keys=True, ensure_ascii=False)
print(f'conformance: {len(srcs) - fails}/{len(srcs)} ok')
sys.exit(1 if fails else 0)
