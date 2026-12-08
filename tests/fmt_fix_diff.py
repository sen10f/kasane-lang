#!/usr/bin/env python3
"""fmt と fix が判定を変えないことの差分試験 (段 1b の B5a、手順書 stage1bc-steps.md)。使い方: python3 -I tests/fmt_fix_diff.py [--jobs N] [--only 部分文字列]

入力
- stage0/tests/data/{diag,linear_ok,unsound,check_ok}/*.ksn の生のファイル (1 本を 1 パッケージにする。fmt はしない)。
  `ksn fix` (fix は fmt も当てる) の前後で次を比べる。
  (1) `check --json` の符号ごとの件数 (同じ符号の増減も差にする)。fix の前に直しの付いていた符号と E0020 (fmt と fix が消すもの) は除く。
  (2) `KSN_DUMP_KIR` の KIR。値の番号と閉包の番号を振り直して比べ、それでも違えば `ksn run` の結果 (終了コードと出力) で比べる。
      fix の前の致命の診断が E0020 と E9041 (D3-2 が書き換える下ろせない形。`ksn run` は止めない) だけのときも比べる。
  (3) 「kir: 未対応」の件数が増えないこと。
- apps/・ui/・selfhost/・examples/ の全パッケージと E1 の課題の参照解は、写しに `ksn fix` を当ててソースが 1 バイトも変わらないこと
  (正規形で、直す所が無い)。これは既定 (全部が切) でだけ見る (b2 などの規則は既定にするまでコーパスの書き換えを求めるため)。
- 既定 (全部が切) と `KSN_1B=<全部>` の 2 通りで回す。キャッシュは使わない (`KSN_CHECK_CACHE=0`)。

既知の差は tests/fmt_fix_diff_known.json (`<通り>|<入力>|<種類>` → {"diff": 差の中身, "why": 理由}) に置く。
表に無い差と、表にあっても中身 (符号の件数の前後・未対応の件数・実行の結果) が違う差があれば終了コード 1
(同じ入力で別の符号の差が起きても、鍵だけ合って黙って吸われないように)。
表にあるのに差が無くなったものは note を出す (表から消す。減る向きにしか変えない)。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tests'))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
import uncertain_floor as uf  # noqa: E402
import run_bench as rb  # noqa: E402
from tasks import TASKS  # noqa: E402

KSN = uf.KSN
KNOWN = os.path.join(ROOT, 'tests', 'fmt_fix_diff_known.json')
NL = '\n'
TOML = NL.join(['[package]', 'name = "t"', 'version = "0.1.0"', 'edition = 1', 'entry = "t.main"', '', '[dependencies]', ''])
SUBS = ['diag', 'linear_ok', 'unsound', 'check_ok']
GROUPS = ['apps', 'ui', 'selfhost', 'examples']
ALL_RULES = 'd3'
MODES = {'off': None, 'all': ALL_RULES}
DETAIL = {}  # (通り, 入力, 種類) -> 差の中身 (既知の表の diff と比べる)
TIMEOUT = 120


def env_of(mode):
    e = dict(os.environ, KSN_CHECK_CACHE='0')
    e.pop('KSN_1B', None)
    if MODES[mode]:
        e['KSN_1B'] = MODES[mode]
    return e


def ksn(args, cwd, env, extra=None):
    e = dict(env, **(extra or {}))
    try:
        r = subprocess.run([KSN] + args, cwd=cwd, env=e, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=TIMEOUT)
        return r.returncode, r.stdout, r.stderr
    except subprocess.TimeoutExpired:
        return 'timeout', '', ''


def norm_kir(err):
    """KIR のダンプ (stderr) から、値と閉包の番号を関数ごとに振り直した本文と、未対応の件数を返す。"""
    body, unsup = [], 0
    vals = {}
    for ln in err.splitlines():
        if ln.startswith('kir: 未対応 '):
            unsup += 1
            body.append(re.sub(r'#c\d+', '#c', ln))
            continue
        if ln.startswith('fn '):
            vals = {}
        ln = re.sub(r'%\d+', lambda m: vals.setdefault(m.group(0), f'%{len(vals)}'), ln)
        body.append(re.sub(r'#c\d+', '#c', ln))
    return NL.join(body), unsup


def check(d, env):
    rc, out, err = ksn(['check', '--json'], d, env, {'KSN_DUMP_KIR': '1'})
    codes, fixable = Counter(), Counter()
    for ln in out.splitlines():
        if ln.startswith('{'):
            try:
                it = json.loads(ln)
            except ValueError:
                continue
            # W9040 (KSN_1B=d3 で出る非致命の下ろせない形) は、致命の診断が消えて下ろしまで進んだかで出たり消えたりする。
            # 判定は変えず、下ろしの差は (3) の「未対応」で見るので比べない。
            if it.get('code') in (None, 'W9040'):  # code の無い行は全権の印などの note (段 2a の EF4 で既定になった)
                continue
            (fixable if it.get('fix') else codes)[it['code']] += 1
    kir, unsup = norm_kir(err)
    crashed = rc == 'timeout' or (isinstance(rc, int) and rc < 0) or 'panicked at' in err
    return {'rc': rc, 'codes': codes, 'fixable': fixable, 'kir': kir, 'unsup': unsup, 'crashed': crashed}


def run_out(d, env):
    rc, out, err = ksn(['run'], d, env)
    # 木走査への退避の知らせは実行の結果ではない (D3-2 の書き換えは退避していた形を VM に下ろすので、前後で必ず違う)。
    err = re.sub(r'(?m)^vm engine skipped: .*\n?', '', err)
    return rc, out, re.sub(r'/tmp/\S+', '<tmp>', err)


def one_data(job):
    """tests/data の 1 本。差の種類の一覧を返す。"""
    mode, name, d = job
    env = env_of(mode)
    a = check(d, env)
    rc, _, err = ksn(['fix'], d, env)
    if rc == 'timeout' or 'panicked at' in err:
        return mode, name, ['fix-crash']
    b = check(d, env)
    diffs = []
    if b['crashed'] and not a['crashed']:
        diffs.append('crash')
    # fmt と fix が消す符号: 直しの付いていた診断・E0020・E4036 (fix が省略形を明示の形に書き出す。診断に直しの印は付かない)・
    # E4037 (fix が溢れないと証明できる wrapping_* を + / - に書き換える。arith_proof::wrap_fixes で、診断に直しの印は付かない)・
    # fix の後に消えた字句と書き方の誤り (E00xx。fmt が直す)。
    b_all = b['codes'] + b['fixable']
    drop = set(a['fixable']) | {'E0020', 'E4036', 'E4037'} | {c for c in a['codes'] if c.startswith('E00') and c not in b_all}
    # 符号ごとの件数で比べる (集合だと、同じ符号の診断が増えたり減ったりしても見えない)。
    before = sorted(c for c in a['codes'].elements() if c not in drop)
    after = sorted(c for c in b_all.elements() if c not in drop)
    if before != after:
        diffs.append('codes')
        DETAIL[(mode, name, 'codes')] = f'{before} -> {after}'
    if b['unsup'] > a['unsup']:
        diffs.append('unsupported')
        DETAIL[(mode, name, 'unsupported')] = f'未対応 {a["unsup"]} -> {b["unsup"]}'
    # E9041 は check の致命だが `ksn run` は止めないので、D3-2 の書き換えの前後は実行の結果で比べられる。
    fatal_before = (set(a['codes']) | set(a['fixable'])) - {'E0020', 'E9041'}
    if a['kir'] != b['kir'] and 'codes' not in diffs and not fatal_before and a['kir']:
        # KIR が違うときは実行の結果で比べる (fix の前の写しが要るので、元の入力から作り直す)
        pre = d + '_pre'
        if not os.path.isdir(pre):
            shutil.copytree(d + '_orig', pre)
        ra, rb_ = run_out(pre, env), run_out(d, env)
        if ra != rb_:
            diffs.append('run')
            DETAIL[(mode, name, 'run')] = f'run {ra[0]} {ra[1][-80:]!r} {ra[2][-200:]!r} -> {rb_[0]} {rb_[1][-80:]!r} {rb_[2][-200:]!r}'
    return mode, name, diffs


def tree_sum(d):
    h = hashlib.sha256()
    for dp, dns, fns in os.walk(d):
        dns[:] = sorted(x for x in dns if x != 'target')
        for f in sorted(fns):
            if f.endswith(('.ksn', '.ksnh', '.sig')):
                p = os.path.join(dp, f)
                h.update(os.path.relpath(p, d).encode())
                h.update(open(p, 'rb').read())
    return h.hexdigest()


def one_pkg(job):
    """リポジトリのパッケージの写し。fix の後にソースが変わったら差。"""
    mode, name, d = job
    s = tree_sum(d)
    rc, _, err = ksn(['fix'], d, env_of(mode))
    if rc == 'timeout' or 'panicked at' in err:
        return mode, name, ['fix-crash']
    return mode, name, ([] if tree_sum(d) == s else ['changed'])


def pkg_dir(d, src, fname):
    os.makedirs(os.path.join(d, 'src'))
    open(os.path.join(d, 'kasane.toml'), 'w', encoding='utf-8', newline=NL).write(TOML if fname == 't.ksn' else rb.TOML)
    open(os.path.join(d, 'kasane.lock'), 'w', encoding='utf-8', newline=NL).write('version = 1' + NL)
    open(os.path.join(d, 'src', fname), 'w', encoding='utf-8', newline=NL).write(src)


def jobs(work, only):
    data, pkgs = [], []
    for mode in MODES:
        for sub in SUBS:
            src_dir = os.path.join(ROOT, 'stage0', 'tests', 'data', sub)
            for f in sorted(os.listdir(src_dir)):
                name = f'{sub}/{f}'
                if not f.endswith('.ksn') or (only and only not in name):
                    continue
                d = os.path.join(work, mode, sub, f[:-4])
                src = open(os.path.join(src_dir, f), encoding='utf-8', newline='').read()
                pkg_dir(d, src, 't.ksn')
                pkg_dir(d + '_orig', src, 't.ksn')
                data.append((mode, name, d))
    # リポジトリのパッケージは既定でだけ。path の依存 (../../ui/kasane など) のため群の木ごと写す。
    for g in GROUPS:
        dst = os.path.join(work, 'repo', g)
        shutil.copytree(os.path.join(ROOT, g), dst, ignore=shutil.ignore_patterns('target', '__pycache__'))
        for p in uf.packages(g):
            name = os.path.relpath(p, ROOT).replace(os.sep, '/')
            if not only or only in name:
                pkgs.append(('off', name, os.path.join(dst, os.path.relpath(p, os.path.join(ROOT, g)))))
    for t in TASKS:
        ref = os.path.join(ROOT, 'bench', 'tasks', t['id'], 'reference.ksn')
        name = f'bench/{t["id"]}'
        if not os.path.isfile(ref) or (only and only not in name):
            continue
        d = rb.make_pkg(os.path.join(work, 'repo', 'bench', t['id']), t.get('fixture'))
        open(os.path.join(d, 'src', 'bench.ksn'), 'w', encoding='utf-8', newline=NL).write(open(ref, encoding='utf-8', newline='').read())
        pkgs.append(('off', name, d))
    return data, pkgs


def main():
    if not os.path.isfile(KSN):
        print(f'fmt_fix_diff: ksn が無い ({KSN})')
        return 2
    args = sys.argv[1:]
    n = int(args[args.index('--jobs') + 1]) if '--jobs' in args else (os.cpu_count() or 4)
    only = args[args.index('--only') + 1] if '--only' in args else None
    known = json.load(open(KNOWN, encoding='utf-8')) if os.path.isfile(KNOWN) else {}
    work = tempfile.mkdtemp(prefix='fmt_fix_diff_')
    try:
        data, pkgs = jobs(work, only)
        with ThreadPoolExecutor(n) as ex:
            res = list(ex.map(one_data, data)) + list(ex.map(one_pkg, pkgs))
    finally:
        shutil.rmtree(work, ignore_errors=True)
    found = {f'{m}|{name}|{k}': DETAIL.get((m, name, k), '') for m, name, ks in res for k in ks}
    new = sorted(k for k, v in found.items() if k not in known or known[k]['diff'] != v)
    for k in new:
        print(f'差: {k}  {found[k]}' + (f'  (表の中身: {known[k]["diff"]})' if k in known else ''))
    if not only:
        for k in sorted(set(known) - set(found)):
            print(f'note: 既知の差が無くなった (tests/fmt_fix_diff_known.json から消す): {k}')
    print(f'fmt_fix_diff: {len(data)} 本のデータと {len(pkgs)} のパッケージ、差 {len(found)} (既知 {len(found) - len(new)}、新しい差 {len(new)})')
    return 1 if new else 0


if __name__ == '__main__':
    sys.exit(main())
