#!/usr/bin/env python3
"""docs/engine-matrix.md の「意味の基準の適合試験」の節を、適合試験 (spec/conformance) の結果から作る (D2)。
行は docs/design/設計_意味の基準.md の規則 (V1・D1・P6・N1 ... の行)、列は VM とネイティブ (LLVM)。試験の無い規則は「試験なし」と出す。
使い方:
  python3 -I tests/engine_matrix.py [--ksn PATH] [--results FILE] [--write | --check]
  --results FILE: tests/conformance.py --json の出力を使う (無ければ適合試験を走らせる)。
  --write: engine-matrix.md の <!-- conformance:begin --> と <!-- conformance:end --> の間を書き換える。
  --check: 書き換えると差が出るなら終了コード 1 (表が今の結果と合っているかの確かめ)。どちらも無ければ標準出力へ。
"""
import argparse, glob, json, os, re, subprocess, sys, tempfile, tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MD = os.path.join(ROOT, 'docs/engine-matrix.md')
DESIGN = os.path.join(ROOT, 'docs/design/設計_意味の基準.md')
BEGIN, END = '<!-- conformance:begin (tests/engine_matrix.py が生成。手で書かない) -->', '<!-- conformance:end -->'
ap = argparse.ArgumentParser()
ap.add_argument('--ksn', default=os.path.join(ROOT, 'stage0/target/release/ksn'))
ap.add_argument('--results', default='')
ap.add_argument('--write', action='store_true')
ap.add_argument('--check', action='store_true')
a = ap.parse_args()

if a.results:
    results = json.load(open(a.results))
else:
    with tempfile.TemporaryDirectory() as d:
        f = os.path.join(d, 'r.json')
        p = subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tests/conformance.py'), '--ksn', a.ksn, '--json', f],
                           capture_output=True, text=True)
        if not os.path.exists(f):
            sys.exit('適合試験が結果を出さなかった:\n' + p.stdout[-800:] + p.stderr[-400:])
        results = json.load(open(f))

# 規則の一覧: 設計_意味の基準.md の表の行 (先頭の欄が `P6` のような番号)
rules = []
for line in open(DESIGN, encoding='utf-8'):
    m = re.match(r'\|\s*([A-Z]\d+)\s*\|\s*(.*?)\s*\|', line)
    if m and m.group(1) not in [r[0] for r in rules]:
        text = re.sub(r'\\?`', '', m.group(2))
        rules.append((m.group(1), text if len(text) <= 48 else text[:47] + '…'))
if not rules:
    sys.exit('設計_意味の基準.md から規則の行を読めなかった')
known = {r[0] for r in rules}
orphan = sorted({k.split('/')[0] for k in results} - known)
if orphan:
    sys.exit(f'適合試験の規則の番号が設計に無い: {orphan}')

CELL = {'ok': 'ok', 'FAIL': '**不一致**', 'xfail': '未修正 (期待値のみ)', 'XPASS': '**xfail が通った**'}


def cell(rule, eng):
    sts = [v.get(eng, '?') for k, v in results.items() if k.split('/')[0] == rule]
    if not sts:
        return '試験なし'
    for s in ('FAIL', 'XPASS', 'xfail'):
        if s in sts:
            return CELL[s]
    return 'ok'


def n(rule):
    return sum(1 for k in results if k.split('/')[0] == rule)


rows = ['| 規則 | 意味 (要約) | 試験数 | VM | LLVM (`build --release`) |', '|---|---|---|---|---|']
for r, t in rules:
    rows.append(f'| {r} | {t.replace("|", "/")} | {n(r)} | {cell(r, "vm")} | {cell(r, "native")} |')
body = '\n'.join([
    BEGIN,
    '',
    '`spec/conformance/` の適合試験 (期待値つき。`tests/conformance.py`) を VM と LLVM で実際に走らせた結果です。wasm は対象外 (承認 Q9。木走査インタプリタは M-last で削除済み)。'
    '「未修正 (期待値のみ)」は設計で決めた期待値 (`xfail`) を置いたが処理系が未対応で、直ると `xfail が通った` で気づきます。',
    '',
    *rows,
    '',
    END])

md = open(MD, encoding='utf-8').read()
if BEGIN in md and END in md:
    new = md[:md.index(BEGIN)] + body + md[md.index(END) + len(END):]
else:
    new = md.replace('\n## 補足', '\n## 意味の基準の適合試験 (生成)\n\n' + body + '\n\n## 補足', 1)
    if new == md:
        sys.exit('engine-matrix.md に「## 補足」が無い')
if a.write:
    open(MD, 'w', encoding='utf-8').write(new)
elif a.check:
    if new != md:
        sys.exit('docs/engine-matrix.md の適合試験の節が結果と違う: python3 -I tests/engine_matrix.py --write')
    print('engine-matrix: 適合試験の節は結果と一致')
else:
    print(body)
