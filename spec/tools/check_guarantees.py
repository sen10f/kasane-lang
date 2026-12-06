#!/usr/bin/env python3
"""保証の台帳 spec/guarantees.toml を照らす (F1、設計_信頼の変換.md 1.3)。

使い方: python -I spec/tools/check_guarantees.py [台帳のパス]  (既定は spec/guarantees.toml)

1. G1〜G14 が 1 行ずつそろい、空欄が無い。
2. 段ごとの強さが 0 章の 7 つの語で始まる (" + " でつないだ各部分も)。
3. status が 済・一部・未 のどれかで、済でなければ reason がある。tests が空なら status は未。
4. tests の名前が実在する。"ファイル.rs::関数" は stage0/tests/ファイル.rs に #[test] の付いた fn があること、
   それ以外はリポジトリの根からのパスのファイルがあること。
5. G11 の取っ手の型の表 [handles]: linear の型は spec/stdlib で linear と宣言され、excluded の型は linear でなく理由がある。
   linear の型には、self を値で受ける (消費する) メソッドが spec/stdlib に 1 つ以上ある (KIR の消費の注釈はそこから作る。段 1c の H3)。
失敗があれば FAIL 行を出して終了コード 1。
"""
import os
import re
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TESTS = os.path.join(ROOT, 'stage0', 'tests')
STRENGTHS = ('検算', '証明', '前段', '構文', 'fail-stop', '申告', '未')
STAGES = ('now', 'stage3', 'stage5', 'stage6')
STATUSES = ('済', '一部', '未')
TEXT_FIELDS = ('name', 'scope', 'not_guaranteed')


def test_exists(name, cache):
    if '::' not in name:
        return os.path.isfile(os.path.join(ROOT, name))
    file, fn = name.split('::', 1)
    path = os.path.join(TESTS, file)
    if path not in cache:
        cache[path] = open(path, encoding='utf-8').read().splitlines() if os.path.isfile(path) else None
    lines = cache[path]
    if lines is None:
        return False
    pat = re.compile(r'^\s*(?:pub\s+)?(?:async\s+)?fn\s+' + re.escape(fn) + r'\s*[(<]')
    for i, line in enumerate(lines):
        if pat.match(line):
            # fn の直前の属性の並びに #[test] があること (補助の fn の名前では通さない)
            j = i - 1
            while j >= 0 and (lines[j].strip().startswith('#[') or lines[j].strip().startswith('///')):
                if lines[j].strip() == '#[test]':
                    return True
                j -= 1
    return False


def stdlib_types():
    """spec/stdlib の型の宣言 {名前: linear か}。"""
    out = {}
    pat = re.compile(r'^type\s+([\w.]+)(?:\[[^\]]*\])?\s+(.*)$')
    for d, _, fs in os.walk(os.path.join(ROOT, 'spec', 'stdlib')):
        for f in fs:
            if f.endswith(('.sig', '.ksnl', '.ksnh')):
                for line in open(os.path.join(d, f), encoding='utf-8'):
                    m = pat.match(line)
                    if m:
                        out[m.group(1)] = out.get(m.group(1), False) or 'linear' in m.group(2).split()
    return out


def by_value_methods():
    """spec/stdlib の、self を値で受けるメソッドの {型: {メソッド}}。"""
    out = {}
    pat = re.compile(r'^fn\s+([\w.]+)\.(\w+)(?:\[[^(]*\])?\(self:\s*([^,)]+)')
    for d, _, fs in os.walk(os.path.join(ROOT, 'spec', 'stdlib')):
        for f in fs:
            if f.endswith(('.sig', '.ksnl', '.ksnh')):
                for line in open(os.path.join(d, f), encoding='utf-8'):
                    m = pat.match(line)
                    if m and not m.group(3).lstrip().startswith('&'):
                        out.setdefault(m.group(1), set()).add(m.group(2))
    return out


def check_handles(h, types, consumers=None):
    consumers = by_value_methods() if consumers is None else consumers
    errs = []
    if not h.get('linear'):
        errs.append('handles: empty linear')
    for t in h.get('linear', []):
        if t not in types:
            errs.append(f'handles: {t} is not declared in spec/stdlib')
        elif not types[t]:
            errs.append(f'handles: {t} must be linear')
        elif not consumers.get(t):
            errs.append(f'handles: {t} has no method taking self by value (nothing consumes it)')
    for t, why in h.get('excluded', {}).items():
        if t not in types or types[t] or not str(why).strip():
            errs.append(f'handles: excluded {t} must be a declared non-linear type with a reason')
    return errs


def check(data):
    errs = check_handles(data.get('handles', {}), stdlib_types())
    rows = data.get('guarantee', [])
    ids = [r.get('id') for r in rows]
    want = [f'G{i}' for i in range(1, 15)]
    if ids != want:
        errs.append(f'ids must be {want} in order, got {ids}')
    cache = {}
    for r in rows:
        g = r.get('id', '?')
        for k in TEXT_FIELDS:
            if not str(r.get(k, '')).strip():
                errs.append(f'{g}: empty {k}')
        st = r.get('strength', {})
        for s in STAGES:
            v = st.get(s, '')
            parts = [p.strip() for p in v.split(' + ')] if v else []
            if not parts or any(not p.split(' ')[0] in STRENGTHS for p in parts):
                errs.append(f'{g}: strength.{s} = {v!r} must start with one of {STRENGTHS}')
        extra = set(st) - set(STAGES)
        if extra:
            errs.append(f'{g}: unknown stages {sorted(extra)}')
        status, why, tests = r.get('status'), str(r.get('reason', '')).strip(), r.get('tests')
        if status not in STATUSES:
            errs.append(f'{g}: status {status!r} must be one of {STATUSES}')
        if status != '済' and not why:
            errs.append(f'{g}: status {status} needs reason')
        if not isinstance(tests, list):
            errs.append(f'{g}: tests must be a list')
            continue
        if not tests and status != '未':
            errs.append(f'{g}: tests = [] needs status = "未"')
        for t in tests:
            if not test_exists(t, cache):
                errs.append(f'{g}: test not found: {t}')
    return errs


def self_test():
    # 実在しない試験の名前・補助の fn の名前・ファイルは、どれも失敗にならなければならない。
    with open(os.path.join(ROOT, 'spec', 'guarantees.toml'), 'rb') as f:
        data = tomllib.load(f)
    for bad in ('check_diag.rs::no_such_test_xyz', 'no_such_file.rs::f', 'unsafe_gate.rs::pkg', 'tests/no_such.py'):
        data['guarantee'][0]['tests'] = [bad]
        assert any('test not found' in e for e in check(data)), bad
    # 取っ手の表: linear でない型・無い型・理由の無い除外は失敗にならなければならない。
    types = stdlib_types()
    for bad in ({'linear': ['std.io.Stdin']}, {'linear': ['std.fs.NoSuch']}, {'linear': ['std.fs.File'], 'excluded': {'std.fs.Dir': 'x'}}):
        assert check_handles(bad, types), bad
    # 消費するメソッドの無い linear の型は失敗にならなければならない。
    consumers = by_value_methods()
    assert consumers.get('std.fs.File') == {'close'} and 'join' in consumers.get('std.thread.JoinHandle', set()), consumers
    assert check_handles({'linear': ['std.fs.File']}, types, dict(consumers, **{'std.fs.File': set()}))


def main():
    sys.stdout.reconfigure(encoding='utf-8')
    path = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, 'spec', 'guarantees.toml')
    with open(path, 'rb') as f:
        data = tomllib.load(f)
    self_test()
    errs = check(data)
    for e in errs:
        print('FAIL ' + e)
    n = sum(len(r.get('tests', [])) for r in data.get('guarantee', []))
    print(f'{len(data.get("guarantee", []))} guarantees, {n} test names checked' if not errs else f'{len(errs)} problem(s)')
    sys.exit(1 if errs else 0)


if __name__ == '__main__':
    main()
