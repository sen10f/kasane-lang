#!/usr/bin/env python3
"""bench/tasks/*/rust/reference.rs の Rust の参照解を、run_bench.py --lang rust と同じ採点 (rustc --test で
試験 tests.rs を足して組み立てて走らせる) にかけ、全部 pass することを確かめる。どれか 1 本でも落ちたら終了コード 1。

使い方: python3 -I bench/verify_rust_reference.py [gcd,fib]
rustc は KSN_BENCH_RUSTC、包みは KSN_BENCH_RUST_EXEC で差し替えられる (run_bench.py と同じ)。
"""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
import run_bench as rb  # noqa: E402
from tasks import TASKS  # noqa: E402


def main():
    want = set(sys.argv[1].split(',')) if len(sys.argv) > 1 else None
    bad = total = 0
    for t in rb.rust_tasks(TASKS):
        if want and t['id'] not in want:
            continue
        total += 1
        code = open(os.path.join(ROOT, 'bench', 'tasks', t['id'], 'rust', 'reference.rs'), encoding='utf-8').read()
        stage, out, _, _ = rb.evaluate_rust(code, t['tests'])
        print(f"{t['id']}: {stage}")
        if stage != 'pass':
            bad += 1
            print('   ' + out[:900].replace('\n', '\n   '))
    print(f'total {total}, bad {bad}')
    sys.exit(1 if bad or not total else 0)


if __name__ == '__main__':
    main()
