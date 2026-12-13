#!/usr/bin/env python3
"""bench/results の指定した札の結果を e1_csv.row() で bench/e1.csv に追記する (既存の行は変えない。e1_csv の main は走らせない)。
使い方: python3 -I bench/ksnr_append.py 札 [札 ...]  (札は e1_csv.row が出す札。同じ日時・札・回・モデルの行は足さない)"""
import csv
import glob
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e1_csv  # noqa: E402

tags = set(sys.argv[1:])
have = {(r['date'], r['tag'], r['run'], r['model']) for r in csv.DictReader(open(e1_csv.OUT, encoding='utf-8'))}
rows = []
for p in sorted(glob.glob(os.path.join(e1_csv.ROOT, 'bench', 'results', '*.json'))):
    if not e1_csv.NAME.match(os.path.basename(p)):
        continue
    r = e1_csv.row(p, json.load(open(p, encoding='utf-8')))
    if r['tag'] in tags and (r['date'], r['tag'], r['run'], r['model']) not in have:
        rows.append(r)
with open(e1_csv.OUT, 'a', encoding='utf-8', newline='') as f:
    csv.DictWriter(f, e1_csv.COLS, lineterminator='\n').writerows(rows)
print(len(rows), 'rows appended')
