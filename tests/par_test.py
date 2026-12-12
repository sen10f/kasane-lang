#!/usr/bin/env python3
"""Rust 版 ksn の cargo の試験を、試験のバイナリ単位で並列に回す (`cargo test --release` の代わり)。

使い方 (stage0 の中でも、リポジトリのどこからでも可):
  python3 tests/par_test.py [--tier fast|slow|full] [--jobs N]

- 試験のバイナリの一覧は `cargo test --release --features test-hooks --no-run --message-format=json` で取る (feature test-hooks が要る試験を 0 件で通さないため。外すのは `--no-test-hooks`)。
- `--jobs N` 本ずつ並列に走らせ、各バイナリには `--test-threads = CPU の数 / N` を渡す。
  既定の N は CPU の数の 1/4 (最小 2)。cargo-nextest は使わない。
- `--tier fast` は tests/slow_tests.txt の遅いバイナリを除く。`--tier slow` はその遅いバイナリだけ。`--tier full` は全部 (既定)。
- 各バイナリの時間は stage0/target/par_test_times.json に書き、遅い順の上位 10 を出す。
- 失敗があれば、失敗したバイナリと試験の名前を最後に出し、終了コード 1。
"""
import argparse
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STAGE0 = os.path.join(ROOT, 'stage0')
SLOW_LIST = os.path.join(ROOT, 'tests', 'slow_tests.txt')
TIMES = os.path.join(STAGE0, 'target', 'par_test_times.json')
sys.stdout.reconfigure(encoding='utf-8')

RESULT_RE = re.compile(r'test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored')
FAILED_RE = re.compile(r'^test (.+) \.\.\. FAILED$')


def read_slow():
    names = []
    if not os.path.exists(SLOW_LIST):
        return names
    for ln in open(SLOW_LIST, encoding='utf-8'):
        ln = ln.split('#', 1)[0].strip()
        if ln:
            names.append(ln)
    return names


def list_binaries(profile='release', no_llvm=False, only_tests=None, hooks=True):
    """試験のバイナリ (name, exe) の一覧。ビルドに失敗したら (None, 出力)。"""
    cmd = ['cargo', 'test']
    if profile == 'release':
        cmd.append('--release')
    elif profile != 'dev':
        cmd.extend(['--profile', profile])
    if no_llvm:
        cmd.append('--no-default-features')
    # 隠しの切り替え (feature test-hooks) が要る試験 (interp_parity・kir_check_roots ほか) は、feature なしだと 0 件で通ってしまう。既定で付ける。
    if hooks:
        cmd.extend(['--features', 'kasane-lang/test-hooks'])
    if only_tests:
        for t in only_tests:
            cmd.extend(['--test', t])
    else:
        # 検算器 (別クレート ksn-verify) の単体の試験も回す。--test で絞るときは ksn の統合試験だけ。
        cmd.extend(['-p', 'kasane-lang', '-p', 'ksn-verify'])
    cmd.extend(['--no-run', '--message-format=json'])
    env = dict(os.environ)
    if no_llvm and 'CARGO_TARGET_DIR' not in env:
        env['CARGO_TARGET_DIR'] = os.path.join(STAGE0, 'target', 'nodef')
    r = subprocess.run(cmd, cwd=STAGE0, env=env, capture_output=True, text=True, encoding='utf-8', errors='replace')
    if r.returncode != 0:
        return None, (r.stdout + r.stderr)[-3000:]
    bins = {}
    for ln in r.stdout.splitlines():
        try:
            m = json.loads(ln)
        except ValueError:
            continue
        if m.get('reason') != 'compiler-artifact' or not m.get('executable'):
            continue
        if not m.get('profile', {}).get('test'):
            continue
        bins[m['target']['name']] = m['executable']
    return bins, ''


def run_one(name, exe, threads):
    t0 = time.monotonic()
    r = subprocess.run([exe, f'--test-threads={threads}'], cwd=STAGE0, capture_output=True,
                       text=True, encoding='utf-8', errors='replace')
    dt = time.monotonic() - t0
    out = r.stdout + r.stderr
    passed = failed = ignored = 0
    for m in RESULT_RE.finditer(out):
        passed += int(m.group(1))
        failed += int(m.group(2))
        ignored += int(m.group(3))
    fails = [m.group(1) for m in (FAILED_RE.match(l) for l in out.splitlines()) if m]
    ok = r.returncode == 0 and failed == 0
    return {'name': name, 'ok': ok, 'rc': r.returncode, 'secs': dt, 'passed': passed,
            'failed': failed, 'ignored': ignored, 'fails': fails, 'out': out}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--tier', choices=['fast', 'slow', 'full'], default='full')
    ap.add_argument('--jobs', type=int, default=None)
    ap.add_argument('--profile', choices=['release', 'dev-fast', 'dev'], default='release')
    ap.add_argument('--no-llvm', action='store_true', help='--no-default-features でビルド (CARGO_TARGET_DIR=stage0/target/nodef)')
    ap.add_argument('--no-test-hooks', action='store_true', help='feature test-hooks を付けずにビルド (既定は付ける。隠しの切り替えが要る試験が 0 件で通るのを防ぐ)')
    ap.add_argument('--test', action='append', default=[], help='対象バイナリ名を限定 (複数回またはカンマ区切り)')
    args = ap.parse_args()

    only_tests = []
    for item in args.test:
        only_tests.extend([x.strip() for x in item.split(',') if x.strip()])

    cpu = os.cpu_count() or 4
    jobs = args.jobs if args.jobs else max(2, cpu // 4)
    threads = max(1, cpu // jobs)

    t_all = time.monotonic()
    bins, err = list_binaries(profile=args.profile, no_llvm=args.no_llvm, only_tests=only_tests or None, hooks=not args.no_test_hooks)
    build_dt = time.monotonic() - t_all
    if bins is None:
        print('FAIL cargo test --no-run (ビルド)')
        print(err)
        return 1

    if only_tests:
        todo = bins
        print(f'selected ({args.profile}{", no-llvm" if args.no_llvm else ""}): {len(todo)} バイナリ (ビルド {build_dt:.1f}s)')
    else:
        slow = read_slow()
        bad_slow = [n for n in slow if n not in bins]
        if bad_slow:
            print(f'FAIL tests/slow_tests.txt に試験のバイナリが無い名前: {bad_slow}')
            return 1
        if args.tier == 'fast':
            skipped = sorted(n for n in bins if n in slow)
            todo = {n: e for n, e in bins.items() if n not in slow}
            print(f'tier fast ({args.profile}{", no-llvm" if args.no_llvm else ""}): {len(todo)} バイナリ (除外 {len(skipped)}: {", ".join(skipped)}, ビルド {build_dt:.1f}s)')
        elif args.tier == 'slow':
            # fast の残り (run_tests.py が fast を先に回し、通ったときだけこちらを回す。2026-11-23)。
            todo = {n: e for n, e in bins.items() if n in slow}
            print(f'tier slow ({args.profile}{", no-llvm" if args.no_llvm else ""}): {len(todo)} バイナリ (ビルド {build_dt:.1f}s)')
        else:
            todo = bins
            print(f'tier full ({args.profile}{", no-llvm" if args.no_llvm else ""}): {len(todo)} バイナリ (ビルド {build_dt:.1f}s)')
    print(f'jobs={jobs} test-threads={threads}')

    results = []
    with ThreadPoolExecutor(max_workers=jobs) as ex:
        # 前回の時間 (TIMES) の長い順に始める (長いものが最後に始まると、全体の壁の時間がそれで決まる)。初めてのものは先頭。
        try:
            prev = json.load(open(TIMES, encoding='utf-8'))
        except (OSError, ValueError):
            prev = {}
        order = sorted(todo.items(), key=lambda kv: (-prev.get(kv[0], 1e9), kv[0]))
        futs = [ex.submit(run_one, n, e, threads) for n, e in order]
        for f in futs:
            res = f.result()
            results.append(res)
            mark = 'ok  ' if res['ok'] else 'FAIL'
            print(f'{mark} {res["name"]:<28} {res["secs"]:7.1f}s  {res["passed"]} passed'
                  + (f', {res["failed"]} failed' if res['failed'] else '')
                  + (f' (rc={res["rc"]})' if not res['ok'] and not res['failed'] else ''))

    os.makedirs(os.path.dirname(TIMES), exist_ok=True)
    # 速い段だけを回したときも、遅い段の前回の時間は残す (次の full の並びに使う)。
    try:
        merged = json.load(open(TIMES, encoding='utf-8'))
    except (OSError, ValueError):
        merged = {}
    merged.update({r['name']: round(r['secs'], 2) for r in results})
    with open(TIMES, 'w', encoding='utf-8') as fh:
        json.dump(merged, fh, ensure_ascii=False, indent=1)

    wall = time.monotonic() - t_all
    tot = {k: sum(r[k] for r in results) for k in ('passed', 'failed', 'ignored')}
    print()
    print('遅い順の上位 10:')
    for r in sorted(results, key=lambda r: -r['secs'])[:10]:
        print(f'  {r["name"]:<28} {r["secs"]:7.1f}s')
    print(f'合計: {tot["passed"]} passed, {tot["failed"]} failed, {tot["ignored"]} ignored'
          f' ({len(results)} バイナリ), 壁の時間 {wall:.1f} 秒')

    failed_bins = [r for r in results if not r['ok']]
    if not failed_bins:
        print('ALL TESTS PASSED (par_test)')
        return 0
    print()
    print(f'失敗したバイナリ: {[r["name"] for r in failed_bins]}')
    for r in failed_bins:
        print(f'--- {r["name"]} (rc={r["rc"]})')
        for n in r['fails']:
            print(f'test {n} ... FAILED')
        for ln in r['out'].splitlines():
            if 'panicked at' in ln:
                print('     ' + ln)
        if not r['fails'] and not any('panicked at' in ln for ln in r['out'].splitlines()):
            print('\n'.join('     ' + ln for ln in r['out'].splitlines()[-15:]))
    return 1


if __name__ == '__main__':
    sys.exit(main())
