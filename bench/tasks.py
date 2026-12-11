"""ベンチの課題。bench/tasks/<id>/task.json から読み込む。

各課題は bench/tasks/<id>/ に置く:

  task.json    {"id", "title", "spec", "decl", "level": "basic" | "hard", "order"}
               (order は元の TASKS での位置、0 始まり。TASKS はこの順に並ぶ)
  tests.ksn   今の tests 文字列そのまま (課題があるものだけ)
  reference.ksn 参照解 (あるものだけ。git mv で bench/reference/ から移した)
  fixture/     評価の一時パッケージの雛形 (あるものだけ)。中の bench/ が根のパッケージで、答案は bench/src/bench.ksn に書く。
               隣に依存のパッケージを置ける (run_bench.make_pkg)

回帰用だけの課題 (テストも無く、回帰検査だけの参照解)は
  task.json    {"id", "title", "level": "reference-only"}
  reference.ksn 参照解

課題の追加の仕方は bench/README.md の「課題の追加」を参照。

TASKS は order 順に並んだ課題(subset)のみ。各辞書のキーは id, title, spec, decl, tests, fixture, opt_in, split の 8 つ
(task.json の "opt_in": true の課題は --tasks か --split で名指ししたときだけ回す。E1 の分母 26 課題を変えないため)
split は "tune" (調整用: 診断・文書を直すのに見てよい) か "heldout" (判定用: 診断の調整に使わない)。task.json の
"split" が無ければ "tune" (既に見ている課題と、印を付け忘れた課題が判定用に紛れ込まない向きに倒す)。
(fixture は fixture/ のパス、無ければ None)。
REFERENCE_ONLY は回帰用だけの id の一覧。
"""
import json
import os

TASKS_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'tasks')


def _load():
    entries = []
    reference_only = []
    for name in sorted(os.listdir(TASKS_DIR)):
        d = os.path.join(TASKS_DIR, name)
        tj = os.path.join(d, 'task.json')
        if not os.path.isdir(d) or not os.path.exists(tj):
            continue
        with open(tj, encoding='utf-8') as fh:
            meta = json.load(fh)
        if meta.get('level') == 'reference-only':
            reference_only.append(meta['id'])
            continue
        with open(os.path.join(d, 'tests.ksn'), encoding='utf-8') as fh:
            tests = fh.read()
        entries.append((meta['order'], {
            'id': meta['id'],
            'title': meta['title'],
            'spec': meta['spec'],
            'decl': meta['decl'],
            'tests': tests,
            'fixture': os.path.join(d, 'fixture') if os.path.isdir(os.path.join(d, 'fixture')) else None,
            'opt_in': bool(meta.get('opt_in')),
            'split': meta.get('split', 'tune'),
        }))
    entries.sort(key=lambda x: x[0])
    return [t for _, t in entries], reference_only


SPLITS = ('tune', 'heldout')
TASKS, REFERENCE_ONLY = _load()
assert all(t['split'] in SPLITS for t in TASKS), 'task.json の split は tune か heldout'
