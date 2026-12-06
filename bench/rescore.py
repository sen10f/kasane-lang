#!/usr/bin/env python3
"""E1 の 1 回目の答案を、LLM を呼ばずに今の ksn で採点し直す (手順書 stage1bc-steps.md の 2.4 の 1bM)。

段 1b の規則の効き目を決定的に測るための道具。入力は E1 の結果の JSON (bench/results/<日時>-full-<札>-<モデル>-r<回>.json) で、
各課題の 1 回目の答案 (attempts[0].code) を run_bench.evaluate_full (fmt・fix・check・test。fix と fmt の規則も効く) に掛ける。
規則ごとに環境の KSN_1B を変えて回し、切 (KSN_1B なし) と並べる。

- 札 `<札>-fill` の結果があれば、同じモデル・回の invalid の課題をその結果で置き換える (無効だった課題を回し直した補い)。
  置き換えても invalid の課題は分母から外す (run_bench.py の valid_tasks と同じ)。
- 1 回目にコードの無い答案 (no-code・api-error) は採点できないので、どの規則でも pass でない・診断なしとして数える。
- 規則ごと・回ごとに結果の JSON を --out-dir (既定 bench/results) に `<日時>-full-<札>-rescore-<規則|off>-<モデル>-r<回>.json`
  の名前で書く。中身は run_bench.py の結果と同じ形で、`rescore` (元の結果のファイル名) と `ksn_1b` を持ち、修理の回は無いので
  pass_at_n は null。e1_csv.py がそのまま 1 行にする (札は e1 で始まる)。
- 最後に、規則ごとの pass@1 と fix の後に残る診断の課題あたり平均 (e1_csv.py の diag_per_task) を切と並べて出し、
  決定 9 の閾値 (pass@1 が 5 ポイント以上下がる・残る診断が 0.5 件以上増える) を超えた規則に印を付ける。

段 2a の影 (stage2-steps.md の 2aM): 環境に `KSN_2A=shadow` を置いて回すと、答案ごとに最初の check の D2A の行の
出るはずの符号を attempts[0].shadow に書き、結果の JSON に `ksn_2a` を持たせる (e1_csv.py の列 ksn_2a・shadow1)。
WSL の ksn には `WSLENV=KSN_2A/u` も渡す。

ksn は KSN_BENCH_EXE (run_bench.py と同じ)。Windows の Python から WSL の ksn を呼ぶときは `WSLENV=KSN_1B/u` (キャッシュを
切るなら `KSN_1B/u:KSN_CHECK_CACHE/u`) を渡す。KSN_1B が ksn に届いていないと切と入が同じ測定になるので、最初に 1 題
(正のリテラルで割る panics never の関数) で `KSN_1B=divlit` が診断を変えることを確かめ、変わらなければ止める。

使い方: python3 -I bench/rescore.py [--tag e1-1a] [--rules b2 d3 divlit noweaken rn constsize] [--jobs 8] [--out-dir DIR]
  --rules の 1 つは KSN_1B の値そのもの (`b2,d3` のように組にもできる)。測定と採点し直しの間は ksn を作り直さない。
"""
import argparse
import glob
import json
import os
import re
import sys
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
import e1_csv  # noqa: E402
import run_bench as rb  # noqa: E402
from tasks import TASKS  # noqa: E402

RULES = ['b2', 'd3', 'divlit', 'noweaken', 'rn', 'constsize']  # 手順書 2.4 の表で採点し直しで測る規則
PROBE = 'fn bench.half(x: u32) -> u32 uses [] panics never\n    x / 2u32\nend bench.half\n'


def runs(results_dir, tag):
    """(モデル, 回) → (元のファイル名, 結果の JSON)。札 `<tag>-fill` の有効な課題で invalid の課題を置き換える。"""
    def load(t):
        out = {}
        for p in sorted(glob.glob(os.path.join(results_dir, f'*-full-{t}-*.json'))):
            m = e1_csv.NAME.match(os.path.basename(p))
            d = json.load(open(p, encoding='utf-8'))
            if m and m.group(2) == f"{t}-{d['model']}":
                out[(d['model'], int(m.group(3)))] = (os.path.basename(p), d)
        return out
    main, fill = load(tag), load(tag + '-fill')
    for key, (_, d) in main.items():
        if key not in fill:
            continue
        better = {r['id']: r for r in fill[key][1]['results'] if r['final'] != 'invalid'}
        d['results'] = [better.get(r['id'], r) if r['final'] == 'invalid' else r for r in d['results']]
    return main


def rescore_one(r, fixtures):
    """1 課題の 1 回目の答案を採点し直した attempts[0] (codes・canonical・stage)。"""
    a = (r.get('attempts') or [{}])[0]
    if not a.get('code'):
        return {'stage': a.get('stage', 'no-code'), 'codes': [], 'canonical': None}
    t = fixtures[r['id']]
    rb.SHADOW.codes = None
    stage, out, codes, canonical = rb.evaluate_full(a['code'], t['tests'], t.get('fixture'))
    res = {'stage': stage, 'codes': codes, 'canonical': canonical, 'detail': out[:600]}
    if os.environ.get('KSN_2A'):  # 段 2a の影: 最初の check の D2A の行の出るはずの符号 (e1_csv.py の列 shadow1)
        res['shadow'] = rb.SHADOW.codes or []
    return res


def summarize(src_name, d, rule, results):
    valid = [r for r in results if r['final'] != 'invalid']
    first = [r['attempts'][0] for r in valid if isinstance(r['attempts'][0].get('canonical'), bool)]
    return {
        'lang': d.get('lang', 'kasane'), 'model': d['model'], 'docs': d.get('docs'), 'repairs': 0,
        'rescore': src_name, 'ksn_1b': rule, **({'ksn_2a': os.environ['KSN_2A']} if os.environ.get('KSN_2A') else {}),
        'tasks': len(results), 'valid_tasks': len(valid), 'invalid_tasks': len(results) - len(valid),
        'invalid_ids': [r['id'] for r in results if r['final'] == 'invalid'],
        'pass_at_1': sum(1 for r in valid if r['attempts'][0]['stage'] == 'pass'), 'pass_at_n': None,
        'first_answers': len(first), 'first_canonical': sum(1 for x in first if x['canonical']),
        'results': results,
    }


def score(rule, runs_, tasks, jobs, out_dir):
    """KSN_1B=rule (空なら切) で全部の回を採点し直し、回ごとの結果の JSON を書いて (回の鍵, 結果) の一覧を返す。"""
    if rule:
        os.environ['KSN_1B'] = rule
    else:
        os.environ.pop('KSN_1B', None)
    out = []
    with ThreadPoolExecutor(jobs) as ex:
        for key, (name, d) in sorted(runs_.items()):
            valid = [r for r in d['results'] if r['final'] != 'invalid']
            firsts = list(ex.map(lambda r: rescore_one(r, tasks), valid))
            byid = dict(zip((r['id'] for r in valid), firsts))
            results = [{'id': r['id'], 'final': r['final'] if r['final'] == 'invalid' else
                        ('pass' if byid[r['id']]['stage'] == 'pass' else 'fail'),
                        'attempts': [byid.get(r['id'], {'stage': 'invalid', 'codes': [], 'canonical': None})]}
                       for r in d['results']]
            s = summarize(name, d, rule, results)
            m = e1_csv.NAME.match(name)
            src_tag = m.group(2)[:-len(d['model']) - 1]
            fn = f"{time.strftime('%Y%m%d-%H%M%S')}-full-{src_tag}-rescore-{rule.replace(',', '+') or 'off'}-{d['model']}-r{key[1]}.json"
            os.makedirs(out_dir, exist_ok=True)
            p = os.path.join(out_dir, fn)
            json.dump(s, open(p, 'w', encoding='utf-8'), ensure_ascii=False, indent=1)
            out.append((key, s, p))
    return out


def probe():
    """KSN_1B が ksn に届いて診断を変えるか (切は E4004、divlit は pass)。"""
    os.environ.pop('KSN_1B', None)
    off = rb.evaluate_full(PROBE, '')[0]
    os.environ['KSN_1B'] = 'divlit'
    on = rb.evaluate_full(PROBE, '')[0]
    os.environ.pop('KSN_1B', None)
    return off, on


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--tag', default='e1-1a', help='採点し直す E1 の札 (既定 e1-1a。<札>-fill があれば invalid の課題を補う)')
    ap.add_argument('--rules', nargs='*', default=RULES, help='KSN_1B の値の一覧 (切は常に回す)')
    ap.add_argument('--jobs', type=int, default=8)
    ap.add_argument('--results', default=os.path.join(ROOT, 'bench', 'results'), help='元の結果の JSON の置き場')
    ap.add_argument('--out-dir', default=os.path.join(ROOT, 'bench', 'results'), help='採点し直した結果の JSON の書き先')
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding='utf-8')
    rs = runs(a.results, a.tag)
    if not rs:
        sys.exit(f'札 {a.tag} の結果が {a.results} に無い')
    off, on = probe()
    if (off, on) != ('check', 'pass'):
        sys.exit(f'KSN_1B=divlit で診断が変わらない (切 {off}、入 {on})。WSL の ksn なら WSLENV=KSN_1B/u を渡す')
    tasks = {t['id']: t for t in TASKS}
    table = {}
    for rule in [''] + [r for r in a.rules if r]:
        t0 = time.time()
        for key, s, p in score(rule, rs, tasks, a.jobs, a.out_dir):
            row = e1_csv.row(p, s)
            table.setdefault(rule, {})[key] = row
            print(f"{rule or 'off'} {key[0]} r{key[1]}: pass@1 {row['pass1']}/{row['tasks']} diag {row['diag_per_task']} {row['codes1']}", flush=True)
        print(f"-- {rule or 'off'}: {time.time() - t0:.0f}s", flush=True)
    # 規則ごとのまとめ (回をまたいだ和)。pass@1 は % で、診断は課題あたり。
    def agg(rows, model=None):
        rows = [r for k, r in rows.items() if model is None or k[0] == model]
        n = sum(r['tasks'] for r in rows)
        p1 = 100 * sum(r['pass1'] for r in rows) / n if n else 0.0
        dg = sum(r['diag_per_task'] * r['tasks'] for r in rows) / n if n else 0.0
        return n, p1, dg
    models = sorted({k[0] for k in rs})
    orig = {k: (d['pass_at_1'], d['valid_tasks']) for k, (_, d) in rs.items()}
    on1 = sum(v[0] for v in orig.values())
    print(f"\n元の記録 (修理前の 1 回目): pass@1 {on1}/{sum(v[1] for v in orig.values())}")
    print('| KSN_1B | ' + ' | '.join(f'{m} pass@1 | {m} 診断' for m in models) + ' | 計 pass@1 | 計 診断 | 切との差 | 閾値 |')
    print('|---' * (2 * len(models) + 5) + '|')
    base = agg(table[''])
    for rule, rows in table.items():
        cells = []
        for m in models:
            n, p1, dg = agg(rows, m)
            cells += [f'{p1:.1f}% ({n})', f'{dg:.3f}']
        n, p1, dg = agg(rows)
        dp, dd = p1 - base[1], dg - base[2]
        over = rule and (dp <= -5.0 or dd >= 0.5)
        print(f"| {rule or '切'} | " + ' | '.join(cells) + f' | {p1:.1f}% ({n}) | {dg:.3f} | {dp:+.1f} pt / {dd:+.3f} | {"超え" if over else "-"} |')
    return 0


if __name__ == '__main__':
    sys.exit(main())
