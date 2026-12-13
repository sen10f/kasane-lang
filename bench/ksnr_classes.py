#!/usr/bin/env python3
"""--lang ksnr の結果 (bench/results/*-full-ksnr-<札>-*.json) の失敗の分類の内訳を数える。
1 回目の答案 (pass@1 の対象) と最終 (修正の後) の両方について、モデルごとに ksnr_class の件数を出す。
no-code (コードブロック無し) は stage で区別する。invalid の課題は別に数える。使い方: python3 -I bench/ksnr_classes.py [札の前置き]"""
import collections
import glob
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def cls(a):
    return 'no_code' if a.get('stage') == 'no-code' else a.get('ksnr_class') or a.get('stage')


def main():
    pre = sys.argv[1] if len(sys.argv) > 1 else ''
    first, last = collections.defaultdict(collections.Counter), collections.defaultdict(collections.Counter)
    inv, tot = collections.Counter(), collections.Counter()
    for p in sorted(glob.glob(os.path.join(ROOT, 'bench', 'results', '*-full-ksnr-*.json'))):
        d = json.load(open(p, encoding='utf-8'))
        if pre and f'-ksnr-{pre}' not in os.path.basename(p):
            continue
        m = d['model']
        for r in d['results']:
            tot[m] += 1
            if r['final'] == 'invalid':
                inv[m] += 1
                continue
            if not r['attempts']:
                continue
            first[m][cls(r['attempts'][0])] += 1
            last[m][cls(r['attempts'][-1]) if r['final'] != 'pass' else 'pass'] += 1
    for m in sorted(tot):
        print(f'{m}: 課題 x 回 {tot[m]}、invalid {inv[m]}')
        print('  1 回目:', dict(first[m].most_common()))
        print('  最終  :', dict(last[m].most_common()))


if __name__ == '__main__':
    main()
