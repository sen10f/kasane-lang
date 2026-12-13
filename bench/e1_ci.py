#!/usr/bin/env python3
"""E1 の判定に区間を付ける集計の道具 (bench/e1_csv.py の隣。外部の依存なし)。

26 題・1 回の pass@1 は課題のばらつきだけで標準誤差が約 9 ポイントあり、閾値 5 ポイントを点推定で判定できない。
そこで課題を単位に 2 段のブートストラップ (課題を復元抽出し、選んだ課題の中で反復を復元抽出) で区間を出し、
課題の分け (task.json の split: tune = 調整用、heldout = 判定用) ごとに別に集計する。判定は heldout の列だけで行う。
tune の課題は診断を直すのに見ているので、その数字は参考で、門の判定に使わない。

使い方 (python3 -I bench/e1_ci.py ...):
  ci   [--tag 前置き] [--split tune|heldout|both]   札・言語・モデルごとの pass@1 と区間 (既定は全札・両方の split)
  diff BASE NEW [--split heldout] [--threshold 5]   NEW - BASE の差 (課題で対応づけ) の区間と判定
  power [--model 部分文字列]                         閾値を判定するのに要る課題数・反復数の表 (e1.csv の反復の揺れから s_w を推定)
  selftest                                          合成データでの自己点検 (LLM も ksn も使わない)
BASE・NEW は `札[:言語[:モデルの部分文字列]]` (言語の既定は kasane)。Kasane と Rust の比べは `e1r:rust` のように言語を変える。
結果は bench/results/<日時>-full-<札>-<モデル>-r<回>.json (gitignore 済み)。採点し直し (rescore) の JSON は答案が同じで
独立な反復ではないので読まない。--results-dir で置き場を変えられる。

diff の判定 (threshold = t ポイント、水準 level の両側区間 = 片側 (1-level)/2):
  区間の上端が -t より下 → 悪化 (閾値を超えた。止める側)
  区間の下端が -t より上 → 閾値内 (悪化が t ポイント未満と言える。採る側)
  どちらでもない → 判定不能 (測定が足りない。区間の幅から、要る課題数の見当を出す)
"""
import argparse
import glob
import json
import math
import os
import random
import sys
import tempfile
from statistics import NormalDist

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'bench'))
import e1_csv  # noqa: E402
from tasks import TASKS  # noqa: E402

SPLIT = {t['id']: t['split'] for t in TASKS}
BOOT = 4000


def load(results_dir):
    """結果の JSON を (札, 言語, モデル) ごとに {課題: [反復ごとの 0/1]} に直す。invalid の課題は反復から外す。"""
    groups = {}
    for p in sorted(glob.glob(os.path.join(results_dir, '*.json'))):
        m = e1_csv.NAME.match(os.path.basename(p))
        if not m:
            continue
        with open(p, encoding='utf-8') as f:
            d = json.load(f)
        if d.get('rescore'):
            continue
        rest = m.group(2)
        model = d['model']
        tag = rest[:-len(model) - 1] if rest.endswith('-' + model) else rest
        if tag.startswith('rust-'):
            tag = tag[len('rust-'):]
        elif tag.startswith('ksnr-'):
            tag = tag[len('ksnr-'):]
        g = groups.setdefault((tag, d.get('lang', 'kasane'), model), {})
        for r in d['results']:
            if r['final'] == 'invalid' or not r.get('attempts'):
                continue
            g.setdefault(r['id'], []).append(1 if r['attempts'][0].get('stage') == 'pass' else 0)
    return groups


def pick(groups, spec):
    """`札[:言語[:モデル]]` に合う群をちょうど 1 つ返す。"""
    parts = spec.split(':')
    tag, lang, model = parts[0], (parts[1] if len(parts) > 1 and parts[1] else 'kasane'), (parts[2] if len(parts) > 2 else '')
    hit = [k for k in groups if k[0] == tag and k[1] == lang and model in k[2]]
    if len(hit) != 1:
        sys.exit(f'{spec}: 合う群が {len(hit)} 個 ({sorted(k for k in groups if k[0] == tag)})。言語・モデルを足して絞る')
    return groups[hit[0]]


def restrict(g, split):
    return {t: v for t, v in g.items() if split == 'both' or SPLIT.get(t, 'tune') == split}


def _mean(xs):
    return sum(xs) / len(xs)


def _q(xs, p):
    xs = sorted(xs)
    i = p * (len(xs) - 1)
    lo = int(math.floor(i))
    hi = min(lo + 1, len(xs) - 1)
    return xs[lo] + (xs[hi] - xs[lo]) * (i - lo)


def boot_ci(sample, level, seed=1):
    """sample() を BOOT 回呼んだ値の両側区間 (パーセンタイル)。"""
    rng = random.Random(seed)
    vals = [sample(rng) for _ in range(BOOT)]
    return _q(vals, (1 - level) / 2), _q(vals, 1 - (1 - level) / 2)


def resample(runs, rng):
    return _mean([runs[rng.randrange(len(runs))] for _ in runs])


def pass_ci(g, level):
    """課題を単位とした pass@1 (課題ごとの反復の平均を、課題で平均) と 2 段ブートストラップの区間。"""
    ids = sorted(g)
    est = _mean([_mean(g[t]) for t in ids])
    lo, hi = boot_ci(lambda rng: _mean([resample(g[ids[rng.randrange(len(ids))]], rng) for _ in ids]), level)
    return est, lo, hi


def diff_ci(a, b, level):
    """b - a (課題で対応づけ)。課題は共通の抽出、反復は両側で別々に復元抽出する。"""
    ids = sorted(set(a) & set(b))
    if not ids:
        sys.exit('共通の課題が無い')
    est = _mean([_mean(b[t]) - _mean(a[t]) for t in ids])

    def one(rng):
        pick_ = [ids[rng.randrange(len(ids))] for _ in ids]
        return _mean([resample(b[t], rng) - resample(a[t], rng) for t in pick_])

    lo, hi = boot_ci(one, level)
    return ids, est, lo, hi


def noise_parts(a, b, ids):
    """反復の揺れ s_w (課題ごとの p(1-p) の平均、不偏) と、課題ごとの差の真のばらつき τ の見積り。反復が 2 回未満なら None。"""
    sw, n = [], 0
    for g in (a, b):
        for t in ids:
            v = g[t]
            if len(v) >= 2:
                p = _mean(v)
                sw.append(p * (1 - p) * len(v) / (len(v) - 1))
    if not sw:
        return None, None
    s = _mean(sw)
    d = [_mean(b[t]) - _mean(a[t]) for t in ids]
    r = _mean([len(a[t]) for t in ids] + [len(b[t]) for t in ids])
    m = _mean(d)
    var_d = sum((x - m) ** 2 for x in d) / max(len(d) - 1, 1)
    tau2 = max(var_d - 2 * s / r, 0.0)
    return s, math.sqrt(tau2)


def pts(x):
    return f'{100 * x:+.1f}'


def cmd_ci(a):
    groups = load(a.results_dir)
    splits = ['tune', 'heldout'] if a.split == 'both' else [a.split]
    shown = 0
    for (tag, lang, model), g in sorted(groups.items()):
        if not tag.startswith(a.tag):
            continue
        for sp in splits:
            h = restrict(g, sp)
            if not h:
                continue
            est, lo, hi = pass_ci(h, a.level)
            runs = sorted({len(v) for v in h.values()})
            print(f'{tag} {lang} {model[:24]} [{sp}] 課題 {len(h)} 反復 {runs}: pass@1 {100 * est:.1f}% '
                  f'({int(a.level * 100)}% 区間 {100 * lo:.1f}〜{100 * hi:.1f}、幅 ±{50 * (hi - lo):.1f})')
            shown += 1
    if not shown:
        print('該当なし')


def cmd_diff(a):
    groups = load(a.results_dir)
    base, new = restrict(pick(groups, a.base), a.split), restrict(pick(groups, a.new), a.split)
    ids, est, lo, hi = diff_ci(base, new, a.level)
    t = a.threshold / 100
    print(f'{a.new} - {a.base} [{a.split}] 課題 {len(ids)}: 差 {pts(est)} ポイント ({int(a.level * 100)}% 区間 {pts(lo)}〜{pts(hi)})')
    if hi < -t:
        verdict = f'悪化 (閾値 -{a.threshold} ポイントを超えた)'
    elif lo > -t:
        verdict = f'閾値内 (悪化は {a.threshold} ポイント未満と言える)'
    else:
        half = (hi - lo) / 2
        need = math.ceil(len(ids) * (half / t) ** 2) if t else 0
        verdict = f'判定不能 (区間が閾値 -{a.threshold} をまたぐ。半幅 {100 * half:.1f} を {a.threshold} 以下にするには課題 約 {need} 題)'
    print('判定:', verdict)
    s, tau = noise_parts(base, new, ids)
    if s is not None:
        print(f'見積り: 反復の揺れ s_w = {s:.3f} (課題ごとの p(1-p) の平均)、課題ごとの差の真のばらつき τ = {tau:.3f}')
    if a.split != 'heldout':
        print('注意: heldout 以外は診断の調整に使った課題を含む。門の判定は --split heldout で行う')


def estimate_sw(csv_path, model=''):
    """e1.csv の、同じ札・モデル・言語・課題数の反復 (採点し直しを除く) の pass1 の分散から s_w = Σp(1-p)/課題数 を見積もる。
    課題数 n の 1 回の pass@1 の件数の分散は、課題の p が決まっていれば Σ p(1-p) (二項より小さい)。"""
    import csv
    groups = {}
    with open(csv_path, encoding='utf-8') as f:
        for r in csv.DictReader(f):
            if r['rescore'] or model not in r['model'] or not r['pass1']:
                continue
            groups.setdefault((r['tag'], r['lang'], r['model'], r['tasks']), []).append(int(r['pass1']))
    num = den = 0.0
    for (_, _, _, n), v in groups.items():
        if len(v) >= 2:
            m = _mean(v)
            num += sum((x - m) ** 2 for x in v) / int(n)
            den += len(v) - 1
    return (num / den if den else None), int(den)


def need_tasks(tau, sw, r, margin, alpha, power):
    z = NormalDist().inv_cdf(1 - alpha) + NormalDist().inv_cdf(power)
    return math.ceil(z * z * (tau ** 2 + 2 * sw / r) / margin ** 2)


def mde(n, tau, sw, r, alpha, power):
    z = NormalDist().inv_cdf(1 - alpha) + NormalDist().inv_cdf(power)
    return z * math.sqrt((tau ** 2 + 2 * sw / r) / n)


def cmd_power(a):
    sw = a.sw
    if sw is None:
        sw, dof = estimate_sw(os.path.join(ROOT, 'bench', 'e1.csv'), a.model)
        if sw is None:
            sys.exit('e1.csv から s_w を見積もれない (--sw で渡す)')
        print(f's_w = {sw:.3f} (e1.csv の {a.model or "全モデル"} の反復の揺れ、自由度 {dof}。二項 p=0.4 なら 0.24 なので課題の成否はかなり二極化している)')
    else:
        print(f's_w = {sw:.3f} (指定)')
    m = a.margin / 100
    print(f'\n式: 対応のある差の平均の分散 = (τ² + 2·s_w/r) / N。N = (z_α + z_β)² · 分散 / margin² (α={a.alpha} 片側、検出力 {a.power}、margin {a.margin} ポイント)')
    print('τ = 課題ごとの差 (対比べの 2 つの条件の pass 率の差) の真のばらつき。同じ答案群を同じ課題で採点し直す比べなら 0 に近い。')
    print('    同じ言語で規則だけ変える比べ 0.10、モデル・言語・文書が変わる比べ (Kasane と Rust など) 0.20〜0.30 を見込む。\n')
    taus = [0.0, 0.10, 0.20, 0.30]
    reps = [1, 3, 5, 10, 20]
    print(f'要る課題数 N (margin {a.margin} ポイント)')
    print('  τ \\ 反復 r  ' + ''.join(f'{r:>7}' for r in reps) + '   (r→∞)')
    for tau in taus:
        print(f'  {tau:<11.2f}' + ''.join(f'{need_tasks(tau, sw, r, m, a.alpha, a.power):>7}' for r in reps)
              + f'   {need_tasks(tau, sw, 10 ** 9, m, a.alpha, a.power):>5}')
    print('\n検出できる最小の差 MDE (ポイント) = 課題数 N と反復 r から')
    for n in (20, 26, 46, 60, 100):
        print(f'  N={n:<4}' + '  '.join(f'τ={tau:.2f}:' + '/'.join(f'{100 * mde(n, tau, sw, r, a.alpha, a.power):.1f}' for r in (3, 5, 10))
                                       for tau in taus[1:]) + '   (r=3/5/10)')


def selftest():
    rng = random.Random(7)
    # 1. 区間が真の値を含む: 課題の p を 0/1 に近く二極化させた 40 題 x 5 反復
    ps = [0.1 if i % 2 else 0.9 for i in range(40)]
    g = {f't{i}': [1 if rng.random() < p else 0 for _ in range(5)] for i, p in enumerate(ps)}
    est, lo, hi = pass_ci(g, 0.90)
    assert lo < 0.5 < hi and hi - lo < 0.25, (est, lo, hi)
    # 2. 差の判定 3 通り (合成の差 -0.2 / 0 / 0 だが課題が少ない)
    a = {f't{i}': [1] * 5 for i in range(30)}
    b = {f't{i}': [0 if i < 6 else 1] * 5 for i in range(30)}  # 30 題中 6 題が 1→0 = -20 ポイント
    _, est, lo, hi = diff_ci(a, b, 0.90)
    assert abs(est + 0.2) < 1e-9 and hi < -0.05, (est, lo, hi)
    _, est, lo, hi = diff_ci(a, dict(a), 0.90)
    assert est == 0 and lo == 0 and hi == 0
    c = {f't{i}': [0 if i < 1 else 1] * 5 for i in range(30)}  # 1 題だけ悪化: 区間が -5 をまたぐ
    _, est, lo, hi = diff_ci(a, c, 0.90)
    assert lo < -0.05 < hi or lo > -0.05, (est, lo, hi)
    # 3. 検出力の式: N 題あれば MDE が margin 以下、1 題少なければ超える
    n = need_tasks(0.1, 0.1, 5, 0.05, 0.05, 0.8)
    assert mde(n, 0.1, 0.1, 5, 0.05, 0.8) <= 0.05 < mde(n - 1, 0.1, 0.1, 5, 0.05, 0.8), n
    # 4. 読み込み: 結果の JSON を 2 本 (+ 採点し直し 1 本は無視) 書いて群に直る
    with tempfile.TemporaryDirectory() as td:
        def w(name, passes, **extra):
            res = [{'id': i, 'final': 'pass', 'attempts': [{'stage': 'pass' if ok else 'test'}]} for i, ok in passes]
            with open(os.path.join(td, name), 'w', encoding='utf-8') as f:
                json.dump(dict(model='m', lang='kasane', results=res, **extra), f)
        w('20261201-000000-full-x-m-r1.json', [('gcd', 1), ('fib', 0)])
        w('20261201-000100-full-x-m-r2.json', [('gcd', 1), ('fib', 1)])
        w('20261201-000200-full-x-rescore-off-m-r1.json', [('gcd', 0), ('fib', 0)], rescore='a.json')
        gr = load(td)
        assert gr == {('x', 'kasane', 'm'): {'gcd': [1, 1], 'fib': [0, 1]}}, gr
        assert pick(gr, 'x') == gr[('x', 'kasane', 'm')]
    assert SPLIT['gcd'] == 'tune' and all(SPLIT[t['id']] == 'heldout' for t in TASKS if t['split'] == 'heldout')
    print('selftest ok')


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest='cmd', required=True)
    for name in ('ci', 'diff'):
        p = sub.add_parser(name)
        p.add_argument('--results-dir', default=os.path.join(ROOT, 'bench', 'results'))
        p.add_argument('--level', type=float, default=0.90, help='両側区間の水準 (0.90 = 片側 5%%)')
        if name == 'ci':
            p.add_argument('--tag', default='')
            p.add_argument('--split', default='both', choices=['tune', 'heldout', 'both'])
        else:
            p.add_argument('base')
            p.add_argument('new')
            p.add_argument('--split', default='heldout', choices=['tune', 'heldout', 'both'])
            p.add_argument('--threshold', type=float, default=5.0, help='ポイント')
    p = sub.add_parser('power')
    p.add_argument('--model', default='nemotron', help='s_w を見積もる e1.csv の行のモデル (部分文字列)')
    p.add_argument('--sw', type=float, default=None)
    p.add_argument('--margin', type=float, default=5.0, help='判定したい差 (ポイント)')
    p.add_argument('--alpha', type=float, default=0.05)
    p.add_argument('--power', type=float, default=0.80)
    sub.add_parser('selftest')
    a = ap.parse_args()
    if a.cmd == 'selftest':
        selftest()
    else:
        {'ci': cmd_ci, 'diff': cmd_diff, 'power': cmd_power}[a.cmd](a)


if __name__ == '__main__':
    main()
