#!/usr/bin/env python3
"""参照実行器 kir_exec と `--engine=vm` (KIR → VM) の、標準出力・終了コード (と panic 行) を比べる (信頼の変換 5.6。基準は木走査ではなく kir_exec)。
kir_exec は feature `test-hooks` の ksn の隠しの `KSN_REF_ENGINE=kir_exec` つき `ksn run --engine=vm` で走らせる (`--ref-ksn`。既定は `--ksn`)。
使い方: python3 -I tests/engine_compare.py [--ksn PATH] [--ref-ksn PATH] [--groups linear_ok,check_ok,data,examples,perf,bench] [--jobs 6] [--extra DIR ...] [--legs build,release,noattr]
  `--legs`: 比べる組に足す脚 (kir_exec 対 ...)。build = `ksn build` (デバッグ。O1)、release = `ksn build --release`、noattr = release に隠しの `KSN_LLVM_NO_ATTRS=1` (`--ref-ksn` の ksn で作る)。
  実行ファイルは `target/<debug|release>/<パッケージ名>` を走らせる。
  `--extra DIR`: DIR の下の `*.ksn` (入口 `t.main`) と、`kasane.toml` を持つパッケージも対象に足す (生成器の出力など)。
VM が退避した (stderr に `vm engine skipped`) ものは `skip` として数え、理由を集計する。不一致があれば終了コード 1。
VM は走ったが kir_exec が下ろせない・Rust で落ちた・「参照実行器 (`ksn kir --run`) 未対応」と止めた (rc 3) ものは `ref_skip` (基準なし。理由を集計)、kir_exec だけが時間切れで VM が終わったものは `ref_timeout` として別に数え、不一致にしない。
  `--floor FILE`: 退避の上限 (JSON: `skip` 件数・`ref_timeout` 件数 (古い `tree_timeout` の名前も読む)・`reasons` 理由の一覧・任意で `ref_skip` 件数)。件数が上回るか、一覧にない理由で
  退避したら終了コード 1 (黙って退避が増えるのを止める)。下回ったら上限を下げるよう note を出すだけで、ファイルは書き換えない。
"""
import argparse, collections, concurrent.futures as cf, glob, json, os, re, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TOML = '[package]\nname = "t"\nversion = "0.1.0"\nedition = 1\nentry = "t.main"\n\n[dependencies]\n'
ap = argparse.ArgumentParser()
ap.add_argument('--ksn', default=os.path.join(ROOT, 'stage0/target/release/ksn'))
ap.add_argument('--ref-ksn', default='', help='feature test-hooks の ksn (kir_exec 用。既定は --ksn)')
ap.add_argument('--legs', default='', help='足す脚: build,release,noattr (カンマ区切り)')
ap.add_argument('--groups', default='linear_ok,check_ok,data,examples,perf,bench')
ap.add_argument('--jobs', type=int, default=6)
ap.add_argument('--timeout', type=int, default=60)
ap.add_argument('--extra', nargs='*', default=[])
ap.add_argument('--floor', default='')
ap.add_argument('--engine-env', default='', help='VM 側にだけ足す環境変数 (K=V,K=V)')
a = ap.parse_args()
refksn = a.ref_ksn or a.ksn
LEGS = [x for x in a.legs.split(',') if x]
if set(LEGS) - {'build', 'release', 'noattr'}:
    sys.exit('--legs は build,release,noattr のどれか: ' + a.legs)
env = dict(os.environ)
venv = dict(env)
for kv in filter(None, a.engine_env.split(',')):
    k, v = kv.split('=', 1)
    venv[k] = v


def run(cmd, cwd, e):
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=a.timeout, stdin=subprocess.DEVNULL, env=e)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return 'timeout', b'', b''


def panic_lines(err):
    # kir_exec の extern の失敗は `panic: extern <名>: <理由>`、ネイティブ・VM は `panic: <理由>` (見つからない記号など)。名前の接頭辞は外して比べる。
    return [re.sub(r'^panic: extern [\w.]+: ', 'panic: ', l) for l in err.decode('utf-8', 'replace').splitlines() if l.startswith('panic:') or l.startswith('Error:')]


def reason(line):
    """退避の行から、入口名・行番号・後ろの `; (not) falling back ...` を除いた理由 (上限の一覧と照らす形)。"""
    r = line.split('skipped:', 1)[-1].split('; falling back', 1)[0].split('; not falling back', 1)[0].strip()
    r = re.sub(r'^[\w.]+ を KIR に下ろせない \((.*)\)$', r'\1', r)
    return re.sub(r'^[\w.]+: 行 \d+: ', '', r)


def pkg_name(w):
    m = re.search(r'(?m)^name\s*=\s*"([^"]+)"', open(os.path.join(w, 'kasane.toml')).read())
    return m.group(1) if m else 't'


def leg(name, w):
    """脚 `name` の (rc, stdout, stderr)。ビルドに失敗したら ('build', ...)。"""
    flags = [] if name == 'build' else ['--release']
    e = dict(env, KSN_LLVM_NO_ATTRS='1') if name == 'noattr' else env
    b = run([refksn if name == 'noattr' else a.ksn, 'build'] + flags, w, e)
    if b[0] != 0:
        return 'build', b[1], b[2]
    exe = os.path.join(w, 'target', 'debug' if name == 'build' else 'release', pkg_name(w))
    return run([exe], w, e)


def job(j):
    grp, name, src = j
    d = tempfile.mkdtemp(prefix='s6kir_cmp_')
    try:
        w = os.path.join(d, 'p')
        if os.path.isdir(src):
            shutil.copytree(src, w, ignore=shutil.ignore_patterns('target', 'results'))
        else:
            os.makedirs(w + '/src')
            open(w + '/kasane.toml', 'w').write(TOML)
            open(w + '/kasane.lock', 'w').write('version = 1\n')
            shutil.copy(src, w + '/src/t.ksn')
        rt = run([refksn, 'run', '--engine=vm'], w, dict(env, KSN_REF_ENGINE='kir_exec'))
        rv = run([a.ksn, 'run', '--engine=vm'], w, venv)
        if rt[0] == 'timeout' and rv[0] != 'timeout':
            return grp, name, 'ref_timeout', f'ref=timeout vm={rv[0]}'
        if rt[0] == 'timeout' or rv[0] == 'timeout':
            return grp, name, ('skip' if rt[0] == 'timeout' and rv[0] == 'timeout' else 'mismatch'), f'timeout ref={rt[0]} vm={rv[0]}'
        skipped = [l for l in rv[2].decode('utf-8', 'replace').splitlines() if 'vm engine skipped' in l]
        if skipped:
            return grp, name, 'skip', reason(skipped[0])
        # VM は走ったが kir_exec が下ろせない・Rust で落ちた: 基準が無い (理由を集計して上限で見る)。
        rerr = rt[2].decode('utf-8', 'replace')
        rsk = [l for l in rerr.splitlines() if 'vm engine skipped' in l]
        if rsk:
            return grp, name, 'ref_skip', reason(rsk[0])
        # kir_exec が決まった文言で「未対応」と止めた (std.process・FFI のコールバックなど。VM とネイティブは対応): 基準が無いので不一致にしない。
        unsup = [l for l in rerr.splitlines() if rt[0] == 3 and '参照実行器 (`ksn kir --run`) 未対応' in l]
        if unsup:
            return grp, name, 'ref_skip', re.sub(r'^ksn: kir_exec: 内部エラー: ', '', unsup[0])
        if 'panicked at src/kir_exec.rs' in rerr:
            return grp, name, 'ref_skip', 'kir_exec が Rust で落ちた: ' + rerr.split('panicked at ', 1)[1].splitlines()[0].split(':')[0:2][0] + ' ' + (rerr.split('panicked at ', 1)[1].splitlines() + [''])[1][:60]
        if (rt[0], rt[1]) != (rv[0], rv[1]) or panic_lines(rt[2]) != panic_lines(rv[2]):
            return grp, name, 'mismatch', f'rc {rt[0]} vs {rv[0]}; out {rt[1][:80]!r} vs {rv[1][:80]!r}; err {rt[2][-100:]!r} vs {rv[2][-100:]!r}'
        legskip = []
        for lg in LEGS:
            rl = leg(lg, w)
            if rl[0] == 'build':
                # `ksn run` が通した入力でも `ksn build` は fmt・lint・E9040 (ネイティブに下ろせない) で止めることがある。
                # 診断の符号つきの失敗は、その脚では比べられないだけ (数えて出す)。符号の無い失敗は不一致。
                if re.search(rb'E\d{4}', rl[1] + rl[2]):
                    legskip.append(lg)
                    continue
                return grp, name, 'mismatch', f'{lg}: build に失敗: {(rl[1] + rl[2])[-150:]!r}'
            if (rl[0], rl[1]) != (rt[0], rt[1]) or panic_lines(rl[2]) != panic_lines(rt[2]):
                return grp, name, 'mismatch', f'{lg}: rc {rt[0]} vs {rl[0]}; out {rt[1][:80]!r} vs {rl[1][:80]!r}; err {rt[2][-100:]!r} vs {rl[2][-100:]!r}'
        return grp, name, 'ok', 'legskip:' + ','.join(legskip) if legskip else ''
    finally:
        shutil.rmtree(d, ignore_errors=True)


# 木走査で走らせられなかった大きさの入力 (木走査はタスクごとに OS のスレッドを作るので 10 万タスクで EAGAIN になった。
# 小さい版は net_async_mt.rs の interp_stress_small_sum_is_exact が、大きい版の VM とネイティブの一致は vm_task_mt.rs が見る)。
# 基準を kir_exec に替えても外さない (kir_exec のタスクの実装は別なので、外すかは取り込み側が測って決める)。
TREE_TOO_BIG = {'net_async_mt_stress.ksn'}


def single(g, files):
    return [(g, os.path.basename(f), f) for f in sorted(files)
            if 'fn t.main' in open(f, errors='replace').read() and os.path.basename(f) not in TREE_TOO_BIG]


jobs = []
for g in a.groups.split(','):
    if g in ('linear_ok', 'check_ok'):
        jobs += single(g, glob.glob(f'{ROOT}/stage0/tests/data/{g}/*.ksn'))
    elif g == 'data':
        jobs += single(g, glob.glob(f'{ROOT}/stage0/tests/data/*.ksn'))
    elif g == 'bench':
        jobs += single(g, glob.glob(f'{ROOT}/bench/tasks/*/reference.ksn'))
    else:
        for d in sorted(glob.glob(f'{ROOT}/{g}/*/kasane.toml')):
            if 'entry' in open(d).read():
                jobs.append((g, os.path.basename(os.path.dirname(d)), os.path.dirname(d)))
for x in a.extra:
    jobs += single('extra', glob.glob(f'{x}/**/*.ksn', recursive=True))
    jobs += [('extra', os.path.basename(os.path.dirname(t)), os.path.dirname(t)) for t in sorted(glob.glob(f'{x}/*/kasane.toml'))]

cnt = collections.Counter()
why = collections.Counter()
ref_why = collections.Counter()
leg_skip = collections.Counter()
bad = 0
with cf.ThreadPoolExecutor(a.jobs) as ex:
    for grp, name, st, w in ex.map(job, jobs):
        cnt[(grp, st)] += 1
        if st == 'mismatch':
            bad += 1
            print('MISMATCH', grp, name, w, flush=True)
        elif st == 'ok' and w.startswith('legskip:'):
            for lg in w[8:].split(','):
                leg_skip[lg] += 1
        elif st == 'ref_timeout' and os.environ.get('V'):
            print('REF_TIMEOUT', grp, name, w, flush=True)
        elif st == 'ref_skip':
            ref_why[w] += 1
            if os.environ.get('V'):
                print('REF_SKIP', grp, name, w, flush=True)
        elif st == 'skip':
            why[w] += 1
            if os.environ.get('V'):
                print('SKIP', grp, name, w, flush=True)
for k in sorted(cnt):
    print(k, cnt[k])
for w, n in why.most_common(15):
    print(f'  skip {n:4d}  {w}')
for w, n in ref_why.most_common(15):
    print(f'  ref_skip {n:4d}  {w}')
for lg, n in sorted(leg_skip.items()):
    print(f'  leg_skip {n:4d}  {lg} (ksn build が診断で止めた。この脚は比べていない)')
print('mismatches:', bad)
if a.floor:
    fl = json.load(open(a.floor, encoding='utf-8'))
    n_skip = sum(why.values())
    n_tt = sum(v for (g, st), v in cnt.items() if st == 'ref_timeout')
    fl.setdefault('ref_timeout', fl.get('tree_timeout', 0))  # 古い名前
    # ref_skip (kir_exec が基準になれない件数) は、floor に書いてあれば上限として見る。無ければ数を出すだけ。
    if 'ref_skip' in fl:
        n_rs = sum(ref_why.values())
        if n_rs > fl['ref_skip']:
            print(f"FLOOR: ref_skip が上限を超えた: {n_rs} > {fl['ref_skip']}")
            bad += 1
    else:
        print(f'note: ref_skip {sum(ref_why.values())} 件 (上限なし。{a.floor} に ref_skip を書くと上限になる)')
    new = sorted(set(why) - set(fl['reasons']))
    for r in new:
        print(f'FLOOR: 一覧にない理由で退避した: {r}')
        bad += 1
    for key, n in (('skip', n_skip), ('ref_timeout', n_tt)):
        if n > fl[key]:
            print(f'FLOOR: {key} が上限を超えた: {n} > {fl[key]}')
            bad += 1
        elif n < fl[key]:
            print(f'note: {key} が上限より少ない ({n} < {fl[key]})。{a.floor} を下げてよい')
    gone = sorted(set(fl['reasons']) - set(why))
    if gone:
        print(f'note: 一覧の理由のうち {len(gone)} 件はもう退避しない。{a.floor} から外してよい')
sys.exit(1 if bad else 0)
