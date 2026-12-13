#!/usr/bin/env python3
"""E1 の結果 (bench/results/*.json) を 1 回 1 行で bench/e1.csv に書く (手順書 stage1bc-steps.md の 0C)。
この文書の系統の E1 の数え方はすべてこの列に従う。使い方: python3 bench/e1_csv.py [札の前置き ...]

- 札は結果のファイル名 `<日時>-full-<札>-<モデル>-r<回>.json` の札 (`e1b`・`e1-1a` など)。前置きを渡すとその札だけを書く
  (既定は `e1` で始まる札すべて)。`base`・`api_key_env` は書かない。
- `diag_per_task`: 1 回目の答案に `ksn fmt` と `ksn fix` を当てた後に残る診断の符号の数の、課題あたりの平均 (決定 9 の門の値)。
- `codes1`: 1 回目の失敗の符号の分布 (`E0002:3 E4004:2` の形、多い順)。
- `rescore`・`ksn_1b`・`ksn_2a`・`ffi_used` は結果の JSON にあれば写す (採点し直しと段 1b・2a の切り替え、FFI の課題)。
- `shadow1`: 段 2a の影の採点し直し (影の切り替えは EF4 で消した。過去の結果の JSON にだけある) で、1 回目の答案の
  最初の check が出した出るはずの符号の分布 (attempts[0].shadow。無ければ空)。
- `effect_err1`: 効果の宣言の誤り率。io・thread・net・time・FFI の課題 (EFFECT_TASKS) のうち、1 回目の答案の符号
  (codes と、あれば shadow) に E4001・E4025・E4032 のどれかがある課題の数 / その課題の数 (stage2-steps.md の 2aM)。
"""
import csv
import glob
import json
import os
import re
import sys
from collections import Counter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'bench', 'e1.csv')
NAME = re.compile(r'^(\d{8}-\d{6})-full-(.+)-r(\d+)\.json$')
COLS = ['date', 'tag', 'run', 'lang', 'model', 'tasks', 'pass1', 'pass4', 'canon1', 'answers1', 'diag_per_task', 'codes1',
        'prompt_tokens', 'completion_tokens', 'reasoning_tokens', 'rescore', 'ksn_1b', 'ffi_used', 'ksn_2a', 'shadow1', 'effect_err1']
EFFECT_TASKS = {'fs_append', 'fs_count_lines', 'net_loopback', 'process_status', 'thread_sum', 'time_sleep', 'ffi_tags'}
EFFECT_CODES = {'E4001', 'E4025', 'E4032'}


def row(path, d):
    m = NAME.match(os.path.basename(path))
    date, rest, run = m.groups()
    model = d['model']
    tag = rest[:-len(model) - 1] if rest.endswith('-' + model) else rest
    if tag.startswith('rust-'):
        tag = tag[len('rust-'):]
    elif tag.startswith('ksnr-'):
        tag = tag[len('ksnr-'):]
    first = [r['attempts'][0] for r in d['results'] if r.get('attempts')]
    codes = Counter(c for a in first for c in a.get('codes') or [])
    shadow = Counter(c for a in first for c in a.get('shadow') or [])
    eff = [r for r in d['results'] if r.get('attempts') and r['id'] in EFFECT_TASKS and r.get('final') != 'invalid']
    eff_bad = sum(1 for r in eff if EFFECT_CODES & set((r['attempts'][0].get('codes') or []) + (r['attempts'][0].get('shadow') or [])))
    n = d.get('valid_tasks') or len(d['results'])
    return {
        'date': date, 'tag': tag, 'run': run, 'lang': d.get('lang', 'kasane'), 'model': model, 'tasks': n,
        'pass1': d['pass_at_1'], 'pass4': d['pass_at_n'], 'canon1': d.get('first_canonical'), 'answers1': d.get('first_answers'),
        'diag_per_task': round(sum(len(a.get('codes') or []) for a in first) / n, 3) if n else '',
        'codes1': ' '.join(f'{k}:{v}' for k, v in codes.most_common()),
        'prompt_tokens': d.get('prompt_tokens'), 'completion_tokens': d.get('completion_tokens'), 'reasoning_tokens': d.get('reasoning_tokens'),
        'rescore': d.get('rescore', ''), 'ksn_1b': d.get('ksn_1b', ''), 'ffi_used': d.get('ffi_used', ''),
        'ksn_2a': d.get('ksn_2a', ''), 'shadow1': ' '.join(f'{k}:{v}' for k, v in shadow.most_common()),
        'effect_err1': f'{eff_bad}/{len(eff)}' if eff else '',
    }


def main():
    pre = tuple(sys.argv[1:]) or ('e1',)
    rows = []
    for p in sorted(glob.glob(os.path.join(ROOT, 'bench', 'results', '*.json'))):
        if not NAME.match(os.path.basename(p)):
            continue
        with open(p, encoding='utf-8') as f:
            r = row(p, json.load(f))
        if r['tag'].startswith(pre):
            rows.append(r)
    with open(OUT, 'w', encoding='utf-8', newline='') as f:
        w = csv.DictWriter(f, COLS, lineterminator='\n')
        w.writeheader()
        w.writerows(rows)
    for r in rows:
        print(f"{r['date']} {r['tag']} r{r['run']} {r['lang']} {r['model']}: pass@1 {r['pass1']}/{r['tasks']} pass@4 {r['pass4']} "
              f"canon {r['canon1']}/{r['answers1']} diag {r['diag_per_task']}")
    print(f'{len(rows)} rows -> bench/e1.csv')
    return 0


if __name__ == '__main__':
    sys.exit(main())
