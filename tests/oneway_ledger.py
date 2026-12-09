#!/usr/bin/env python3
"""1 本化の台帳 (改修計画 B3 / ONE-2): 同じ意味の複数の書き方 (書き方の揺れ) をコーパスで数える。
使い方:
  python3 -I tests/oneway_ledger.py                 # 台帳 tests/oneway_ledger.json と照らす (run_tests.py 用。増えたら終了コード 1)
  python3 -I tests/oneway_ledger.py --table         # 形ごとの件数の表 (B4 の材料。Markdown)
  python3 -I tests/oneway_ledger.py --update        # 台帳を現状に下げる (減った分だけ。新しい形は足さない)
  python3 -I tests/oneway_ledger.py --kir-hash [--ksn PATH] [--strict]   # 名前を消した KIR の hash が同じで名前の違う関数の組

「揺れ」は試験の flaky ではなく、同じ意味なのに受理される複数の書き方のこと (設計_改修計画 B3、設計_書き方は1通り)。
台帳は組 (同じ意味の形の集まり) ごとに、まだ受理されている非正規の側の件数を持つ。件数は git ls-files の .ksn のうち
受理されるコーパス (誤りの見本 stage0/tests/data/ の unsound 等を除く) の、コメントと文字列を除いた行を正規表現で数えた目安。
台帳に無い組・台帳より増えた件数は失敗 (fold_floor.json と同じ作法: 減る向きにしか変えない)。型は見ないので
`.map(` は Option/Result 共通、`core.iter.*` は呼び出しの名前で数える。
"""
import hashlib
import json
import os
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LEDGER = os.path.join(ROOT, 'tests', 'oneway_ledger.json')
NL = '\n'

# 誤りの見本 (受理されない入力) は数えない。適合試験のうち unwrap の panic の文面そのものを確かめる入力 (spec/conformance/P6/unwrap_err*) も、
# unwrap が題材なので書き方の揺れとして数えない。
REJECT_DIRS = ('stage0/tests/data/unsound/', 'stage0/tests/data/reject', 'stage0/tests/data/bad', 'docs/borrow_rules/', 'spec/conformance/P6/unwrap_err',
               'stage0/tests/data/b4_banned/', 'stage0/tests/data/diag/E3003b.ksn', 'stage0/tests/data/diag/E2076.ksn', 'stage0/tests/data/diag/E2077.ksn', 'stage0/tests/data/diag/E2078.ksn')
GROUPS = [('stdlib', 'spec/stdlib/'), ('bench', 'bench/'), ('apps', 'apps/'), ('ui', 'ui/'), ('selfhost', 'selfhost/'),
          ('examples', 'examples/'), ('spec', 'spec/'), ('tests-ok', 'stage0/tests/data/linear_ok/'),
          ('tests-other', 'stage0/tests/'), ('other', '')]

# 組: 同じ意味の形の集まり。noncanon が B4 で寄せ先を決める側 (台帳の対象)、canon は参考の件数。
# 正規形の決定は B4 (利用者の決定待ち)。ここでは「重なり」を表す。
M = r'\.(%s)\('
PAIRS = {
    'opt_map': ('Option/Result の map・and_then と match・if let', [M % 'map|and_then'], [r'\bif let (Some|Ok|Err)\b', r'\bmatch\b.*\{\s*$']),
    'opt_unwrap_or': ('unwrap_or と match', [M % 'unwrap_or'], [r'\bmatch\b.*\{\s*$']),
    'opt_ok_or': ('ok_or・map_err (E2076 で禁止。match と書く)', [M % 'ok_or|map_err'], [r'\w\)?\?(?!\w)']),
    'opt_ok': ('Result.ok()', [M % 'ok'], []),
    'opt_is': ('is_some・is_none・is_ok・is_err (is Some(_) との重なり)', [M % 'is_some|is_none|is_ok|is_err'], [r'\bis (Some|None|Ok|Err)\b']),
    'opt_unwrap': ('unwrap・expect (panics may)', [M % 'unwrap|expect'], []),
    'iter_map_filter': ('iter の map・filter・enumerate・take と for', [r'\b(core\.)?iter\.(map|filter|enumerate|take)\('], [r'^\s*for\b.*\bin\b']),
    'iter_fold_count': ('iter の fold・count と for の積み上げ', [r'\b(core\.)?iter\.(fold|count)\('], [r'^\s*for\b.*\bin\b']),
    'let_underscore_name': ('`let _名前 = e` ( `let _ = e` との重なり)', [r'\blet\s+(mut\s+)?_[A-Za-z0-9]\w*\b'], [r'\blet\s+_\s*=', r'\bcore\.mem\.drop\(']),
    'let_underscore_try': ('`let _名前 = e?` (? の結果の捨て方)', [r'\blet\s+(mut\s+)?_[A-Za-z0-9]\w*\s*=.*\?\s*$'], []),
    'deprecated_api': ('廃止予定の API (todo・sort_unstable・then_some。B4 で消す時期を決める)', [r'\b(todo|sort_unstable|then_some)\('], []),
    'while_counter': ('数え上げの while (for と重なる)', [r'^\s*while\b.*\s(<|<=)\s'], [r'^\s*for\b.*\bin\b']),
}


def mask(line):
    """文字列・文字リテラル・行コメントを空白にする (rephrase.rs の mask と同じ目的)。"""
    out, i, n = [], 0, len(line)
    while i < n:
        c = line[i]
        if c == '/' and line[i + 1:i + 2] == '/':
            out.append(' ' * (n - i))
            break
        if c == '"':
            j = i + 1
            while j < n and line[j] != '"':
                j += 2 if line[j] == '\\' else 1
            out.append(' ' * (min(j, n - 1) - i + 1))
            i = j + 1
            continue
        out.append(c)
        i += 1
    return ''.join(out)


def corpus():
    r = subprocess.run(['git', 'ls-files', '*.ksn'], cwd=ROOT, capture_output=True, text=True, encoding='utf-8', check=True)
    for p in r.stdout.split(NL):
        if p and not p.startswith(REJECT_DIRS) and '/unsound/' not in p:
            yield p


def group_of(p):
    for g, pre in GROUPS:
        if p.startswith(pre):
            return g


def count():
    """{pair: {'noncanon': {group: n}, 'canon': {group: n}}}"""
    pat = {k: ([re.compile(x) for x in nc], [re.compile(x) for x in c]) for k, (_, nc, c) in PAIRS.items()}
    res = {k: {'noncanon': {}, 'canon': {}} for k in PAIRS}
    for p in corpus():
        g = group_of(p)
        try:
            lines = open(os.path.join(ROOT, p), encoding='utf-8').read().split(NL)
        except OSError:
            continue
        for ln in lines:
            m = mask(ln)
            if not m.strip():
                continue
            for k, (nc, c) in pat.items():
                if any(x.search(m) for x in nc):
                    res[k]['noncanon'][g] = res[k]['noncanon'].get(g, 0) + 1
                if any(x.search(m) for x in c):
                    res[k]['canon'][g] = res[k]['canon'].get(g, 0) + 1
    return res


def total(d):
    return sum(d.values())


def table(res):
    gs = [g for g, _ in GROUPS]
    print('| 組 | 非正規の側 (台帳の対象) | 正規の側 (参考) | 非正規の内訳 |')
    print('|---|---:|---:|---|')
    for k, (desc, _, _) in PAIRS.items():
        nc, c = res[k]['noncanon'], res[k]['canon']
        det = ', '.join(f'{g} {nc[g]}' for g in gs if nc.get(g))
        print(f'| `{k}` {desc} | {total(nc)} | {total(c)} | {det} |')


def check(update):
    res = count()
    got = {k: total(v['noncanon']) for k, v in res.items()}
    floor = json.load(open(LEDGER, encoding='utf-8')) if os.path.isfile(LEDGER) else {}
    bad = 0
    for k, v in got.items():
        if k not in floor:
            if not update:
                print(f'  台帳に無い組: {k} ({v} 件)。台帳へ足すのは B4 の決定のあと (--update --add)')
                bad += 1
        elif v > floor[k]:
            print(f'  増えた: {k}: {floor[k]} -> {v}')
            bad += 1
        elif v < floor[k]:
            print(f'  note: 減った: {k}: {floor[k]} -> {v} (--update で台帳を下げる)')
    print('oneway ledger: ' + ', '.join(f'{k} {v}' for k, v in got.items()))
    if update:
        new = {k: min(v, got.get(k, v)) for k, v in floor.items()}
        if '--add' in sys.argv:
            for k, v in got.items():
                new.setdefault(k, v)
        with open(LEDGER, 'w', encoding='utf-8', newline=NL) as f:
            json.dump(dict(sorted(new.items())), f, ensure_ascii=False, indent=2)
            f.write(NL)
        print('updated: tests/oneway_ledger.json')
        return 0
    return 1 if bad else 0


# ---------------------------------------------------------------- KIR の hash の一覧 (補助の網)

def packages():
    for r in ('examples', 'apps', os.path.join('ui', 'kasane'), 'selfhost'):
        for d, dirs, files in os.walk(os.path.join(ROOT, r)):
            dirs[:] = sorted(x for x in dirs if x not in {'target', '.git', 'node_modules'})
            if 'kasane.toml' in files:
                yield d
                dirs[:] = []


def kir_funcs(ksn, pkg):
    """KSN_DUMP_KIR=1 ksn check の stderr から、利用者の関数 (origin 無し) の (名前, 名前を消した本体の hash)。"""
    env = dict(os.environ, KSN_DUMP_KIR='1', KSN_CHECK_CACHE='0')
    err = subprocess.run([ksn, 'check'], cwd=pkg, env=env, capture_output=True, text=True, encoding='utf-8', errors='replace').stderr
    out, name, body = [], None, []
    for ln in err.split(NL) + ['fn ']:
        if ln.startswith('fn ') or ln.startswith('gen '):
            if name and body:
                out.append((name, hashlib.sha256(NL.join(body).encode()).hexdigest()[:16]))
            name, body = None, []
            m = re.match(r'fn (\S+) key=\S+ (.*)$', ln)
            if m and ' origin=' not in ln:
                name = m.group(1)
                body.append(re.sub(r'key=\S+ ', '', m.group(2)))  # 署名の uses・panics・ret は残す
        elif name is not None and ln.startswith(' '):
            body.append(ln.replace(name, '_'))  # 自己再帰の名前も消す
    return out


def kir_hash(ksn, strict):
    groups = {}
    for pkg in packages():
        for name, h in kir_funcs(ksn, pkg):
            groups.setdefault((os.path.relpath(pkg, ROOT), h), []).append(name)
    dup = {k: v for k, v in groups.items() if len(v) > 1}
    for (pkg, h), names in sorted(dup.items()):
        print(f'{h} {pkg}: ' + ', '.join(sorted(names)))
    print(f'KIR hash が同じで名前の違う関数の組: {len(dup)}')
    return 1 if strict and dup else 0


def main():
    a = sys.argv[1:]
    if '--table' in a:
        table(count())
        return 0
    if '--kir-hash' in a:
        ksn = a[a.index('--ksn') + 1] if '--ksn' in a else os.environ.get('KSN', os.path.join(ROOT, 'stage0', 'target', 'release', 'ksn'))
        if not os.path.isfile(ksn):
            print(f'oneway ledger: ksn が無い ({ksn})')
            return 2
        return kir_hash(ksn, '--strict' in a)
    return check('--update' in a)


if __name__ == '__main__':
    sys.exit(main())
