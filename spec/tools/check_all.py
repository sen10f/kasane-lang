#!/usr/bin/env python3
"""spec/ の全検査を一括実行する。使い方: python -I spec/tools/check_all.py (どのディレクトリからでも可)。

1. 文法の規則参照 (未定義・未使用ルール)
2. 文法の実パース (examples/ok と stdlib の .ksn/.sig は導出できる / examples/fail は拒否される)
3. lint (ok は違反なし / examples/lint_fail は期待コードの違反を報告)
4. 相互参照 (stdlib は整合 / examples/xref_fail は期待コードを報告)
5. 生成物のドリフト
6. 保証の台帳 (spec/guarantees.toml の試験の名前が実在する)
7. KIR の検査が名前の前置きで免除しない (F3d)
8. 「仕様 n.m」の参照が spec/language.md の節を指す (D1)
9. 文法の effect_name が効果の表 (stage0/src/effects.rs) と一致する (EF1)
10. spec/rules/ の規則の表が実装 (explain.rs の符号・kverify の検査・葉の表) と過不足なく一致する (信頼の変換 3.4)
11. 案内の文面 (explain.rs と診断の文字列) が示す完全修飾名が標準ライブラリに実在し、「`ksn fix` が直す」と書いた符号を直す実装があり、正規形の表の各符号を名指しする試験がある (B6)
"""
import glob
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = os.path.dirname(HERE)
os.chdir(SPEC)
sys.path.insert(0, HERE)
PY = [sys.executable, '-I']
sys.stdout.reconfigure(encoding='utf-8')


def run(args):
    r = subprocess.run(PY + args, capture_output=True, text=True, encoding='utf-8')
    return r.returncode, r.stdout + r.stderr


def files(*pats):
    out = []
    for p in pats:
        out += sorted(glob.glob(p, recursive=True))
    return out


failures = []


def step(name, ok, detail=''):
    print(f'{"ok  " if ok else "FAIL"} {name}')
    if not ok:
        failures.append(name)
        if detail:
            print('     ' + detail.strip().replace('\n', '\n     '))


def only(prefix, out, rc=None):
    hit = '\n'.join(l for l in out.splitlines() if l.startswith(prefix))
    # 失敗したのに FAIL 行がない (下位のツールが異常終了した) ときは、終了コードと出力の末尾を見せる。
    if not hit and rc not in (None, 0):
        tail = '\n'.join(out.splitlines()[-15:])
        return f'exit code {rc}, no {prefix} line; last output:\n{tail}'
    return hit


stdlib_src = files('stdlib/**/*.ksn', 'stdlib/**/*.sig')
ok_src = files('examples/ok/**/*.ksn')
fail_src = files('examples/fail/*.ksn')
lint_fail = files('examples/lint_fail/**/*.ksn')
xref_fail = files('examples/xref_fail/*.ksn')

# 1. 文法の規則参照
import ebnfcheck  # noqa: E402

rules = ebnfcheck.load_grammar('grammar.ebnf')
used = set()
for r in rules.values():
    stack = [r]
    while stack:
        x = stack.pop()
        if x[0] == 'ref':
            used.add(x[1])
        elif x[0] in ('seq', 'alt'):
            stack += x[1]
        elif x[0] in ('opt', 'rep'):
            stack.append(x[1])
lex = {'NL', 'LF', 'BLANK', 'MDOC', 'INDENT', 'INDENT_BACK', 'CONT_INDENT', 'CLOSE_INDENT', 'text', 'char_any', 'ascii',
       'lower', 'upper', 'letter', 'digit', 'hex', 'bin', 'oct'}
undefined = sorted(w for w in used if w not in rules and w not in lex)
unused = sorted(n for n in rules if n not in used and n not in ('file', 'sig_file'))
step(f'grammar references ({len(rules)} rules)', not undefined and not unused, f'undefined={undefined} unused={unused}')

# 2. 実パース
srcs = stdlib_src + ok_src
rc, out = run(['tools/ebnfcheck.py', 'grammar.ebnf', 'ok'] + srcs)
step(f'parse: {len(srcs)} valid sources derive', rc == 0, only('FAIL', out, rc))
rc, out = run(['tools/ebnfcheck.py', 'grammar.ebnf', 'fail'] + fail_src)
step(f'parse: {len(fail_src)} invalid sources rejected for the intended reason', rc == 0, only('FAIL', out, rc))
neg = lint_fail + xref_fail
rc, out = run(['tools/ebnfcheck.py', 'grammar.ebnf', 'ok'] + neg)
step(f'parse: {len(neg)} lint/xref negative examples are grammatical', rc == 0, only('FAIL', out, rc))

# 3. lint
for root, pats in (('stdlib', stdlib_src), ('examples/ok', ok_src)):
    rc, out = run(['tools/ksnlint.py', root, 'ok'] + pats)
    step(f'lint: {len(pats)} sources under {root} are clean', rc == 0, '\n'.join(l for l in out.splitlines() if not l.startswith('PASS')))
rc, out = run(['tools/ksnlint.py', 'examples/lint_fail', 'fail'] + lint_fail)
step(f'lint: {len(lint_fail)} violations each reported with the expected code', rc == 0, only('FAIL', out, rc))

# 4. xref
rc, out = run(['tools/xref.py', '.'] + stdlib_src)
step('xref: standard library is consistent', rc == 0, out)
bad = []
for f in xref_fail:
    key = os.path.basename(f).split('_')[0]
    rc, out = run(['tools/xref.py', '.'] + stdlib_src + [f])
    if not re.search(r'\[' + key + r'\] ' + re.escape(f.replace(os.sep, '/')), out.replace(chr(92), '/')):
        bad.append(f'{f}: expected [{key}] not reported:\n{out}')
step(f'xref: {len(xref_fail)} violations each reported with the expected code', not bad, '\n'.join(bad))

# 4b. .sig の整形が冪等 (fmtsig を一時コピーに適用して差分が無い)
import shutil
import tempfile
sigs = files('stdlib/**/*.sig')
drift = []
with tempfile.TemporaryDirectory() as tmp:
    for sg in sigs:
        dst = os.path.join(tmp, sg.replace('/', '__').replace(os.sep, '__'))
        shutil.copyfile(sg, dst)
        rc, out = run(['tools/fmtsig.py', dst])
        if open(dst, encoding='utf8', newline='').read() != open(sg, encoding='utf8', newline='').read():
            drift.append(sg)
step(f'fmtsig: {len(sigs)} .sig files are already formatted', not drift, ', '.join(drift))

# 5. 生成物のドリフト (core/num.sig は gen_num_sig.py の出力と一致する)
rc, out = run(['tools/gen_num_sig.py'])
cur = open('stdlib/core/num.sig', encoding='utf8', newline='').read()
step('generated: stdlib/core/num.sig matches tools/gen_num_sig.py output', rc == 0 and out.replace('\r\n', '\n') == cur)

# 5b. intrinsic の印 (.sigx の `//@ sys=`) から作る .sig と公理の表 (kverify/kir_intrinsics.rs) のドリフト (段 5 の D4・CONS-1)
rc, out = run(['tools/gen_intrinsics.py', '--check'])
step('generated: spec/stdlib/**/*.sig and kverify/kir_intrinsics.rs match tools/gen_intrinsics.py (the .sigx marks)', rc == 0, out.strip())

# 6. 保証の台帳 (guarantees.toml の語彙と、書いた試験の名前が実在すること)
rc, out = run(['tools/check_guarantees.py'])
step('guarantees: spec/guarantees.toml names existing tests', rc == 0, only('FAIL', out, rc))

# 7. KIR の検査に名前の前置きによる免除が無い (F3d。残すのは CONST_FN・STATIC_FN の定数だけ)
src = open('../stage0/src/kverify/verify.rs', encoding='utf8').read()
names = re.findall(r'(?:starts_with|ends_with)\("[^"]*"\)', src.split('#[cfg(test)]')[0])
names += [p for p in files('../stage0/src/**/*.rs') if 'exempt_uses' in open(p, encoding='utf8').read()]
step('kir: the verifier exempts no callee or caller by a name prefix', not names, ', '.join(names))

# 7b. 検算器 (別クレート stage0/src/kverify = ksn-verify) が依存なしで、ksn の内部 (下ろし・型推論・TAST など) を参照しない (段 3・段 5。同じ検査を lib.rs の試験も持つ)。
#     境界はクレートの境界そのもの (Cargo.toml に依存が 0 本)。加えて、`crate::` の頭がクレート内のモジュールだけであることを文面でも見る。
import tomllib
cm = tomllib.load(open('../stage0/src/kverify/Cargo.toml', 'rb'))
bad = [f'{k}: {sorted(cm[k])}' for k in ('dependencies', 'dev-dependencies', 'build-dependencies', 'target') if cm.get(k)]
lib = open('../stage0/src/kverify/lib.rs', encoding='utf8').read()
allowed = set(re.findall(r'pub mod (\w+)\b', lib)) | set(re.findall(r'^mod (\w+);', lib, re.M))
for p in files('../stage0/src/kverify/*.rs') + ['../stage0/src/effects.rs']:
    code = open(p, encoding='utf8').read().split('#[cfg(test)]')[0]
    code = '\n'.join(l.split('//')[0] for l in code.split('\n'))
    for m_ in re.finditer(r'crate::(?:\{([^}]*)\}|(\w+))', code):
        heads = [h.strip().split('::')[0] for h in m_.group(1).split(',')] if m_.group(1) is not None else [m_.group(2)]
        bad += [f'{os.path.basename(p)}: crate::{h}' for h in heads if h and h not in allowed]
    bad += [f'{os.path.basename(p)}: {m_.group(0)}' for m_ in re.finditer(r'\b(?:serde_json|sha2|regex|toml|libc|syn)::|extern crate', code)]
step('kverify: the verifier crate has no dependencies and refers to no ksn internals (no lowering, inference or TAST)', not bad, ', '.join(bad))

# 8. 「仕様 n.m」の参照が spec/language.md の実在する節を指す (段 0 の D1)
rc, out = run(['tools/spec_refs.py'])
step('spec: every "仕様 n.m" reference points to a section of spec/language.md', rc == 0, only('FAIL', out, rc))

# 9. 文法の effect_name が効果の表 (stage0/src/effects.rs) の今の版の名前と一致する (段 2a の EF1)
eff = open('../stage0/src/effects.rs', encoding='utf8').read()
ver = int(re.search(r'pub const EFFECT_TABLE_VERSION: u32 = (\d+);', eff).group(1))
col = 1 if ver == 1 else 2
table = [m.group(1) for m in re.finditer(r'row!\("([a-z.]+)", (\w+), (\w+),', eff) if m.group(1 + col) != 'No']
gram = open('grammar.ebnf', encoding='utf8').read()
m = re.search(r'effect_name\s*=(.*?);', gram, re.S)
in_gram = re.findall(r'"([a-z.]+)"', m.group(1)) if m else []
step(f'grammar: effect_name matches the effect table version {ver} ({len(table)} names)', sorted(in_gram) == sorted(table) and len(table) > 0,
     f'grammar={sorted(in_gram)} table={sorted(table)}')

# 10. 規則の表 spec/rules/ (信頼の変換 3.4) が実装の符号・検査・葉の表と過不足なく一致する
import tomllib  # noqa: E402

ROOT = os.path.dirname(SPEC)


def rules_problems():
    bad = []

    def rd(p):
        return open(os.path.join(ROOT, p), encoding='utf8').read()

    def load(n):
        return tomllib.loads(rd('spec/rules/' + n))

    def isf(p):
        return os.path.isfile(os.path.join(ROOT, p))

    idx = load('ruleset.toml')
    ondisk = sorted(os.path.basename(p) for p in glob.glob('rules/*.toml') if not p.endswith('ruleset.toml'))
    if sorted(idx['tables']) != ondisk:
        bad.append(f'ruleset.toml tables {sorted(idx["tables"])} != files {ondisk}')
    all_codes = set(re.findall(r'^\s*\("(E\d{4})"', rd('stage0/src/explain.rs'), re.M))
    for n in ('proof.toml', 'kverify.toml'):
        for r in load(n)['rule']:
            if r.get('code') and r['code'] not in all_codes:
                bad.append(f'{n} {r["id"]}: code {r["code"]} not in explain.rs')
            if not (isf(r['file']) and r['sym'] in rd(r['file'])):
                bad.append(f'{n} {r["id"]}: {r["sym"]!r} not in {r["file"]}')
    canon = load('canon.toml')
    ids = [r['id'] for n in ('proof.toml', 'kverify.toml') for r in load(n)['rule']] + [r['id'] for r in canon['rule']]
    if len(ids) != len(set(ids)):
        bad.append('duplicate rule id')
    # kverify の部品 (測定だけの memstats 以外) が、検算器の表に 1 つ以上ある
    # ptrcheck (型つきの Ptr。段 5) は、下ろしが利用者の関数を型つきで出して検算を有効にするとき (ptrcheck::DENY_UNTYPED_IN_USER) に K14 として載せる。
    # 載せると規則の一覧の hash (cert.rs の rules_hash) が変わり、全パッケージの kasane.lock が E9048 になるので、それまでは載せない。
    mods = set(re.findall(r'pub mod (\w+);', rd('stage0/src/kverify/lib.rs'))) - {'memstats', 'kir', 'kir_axioms', 'kir_intrinsics', 'ptrwidth', 'sha256', 'effects', 'trust', 'ptrcheck'}  # trust: 規則の行 (K) を足すと ruleset の hash が変わり lock が作り直しになるので、行は lock を書き直す段で足す (docs/plan/notes/w-s5trust.md)
    used = {os.path.basename(r['file'])[:-3] for r in load('kverify.toml')['rule']}
    if not mods <= used:
        bad.append(f'kverify modules without a rule: {sorted(mods - used)}')
    seen = list(canon['excluded'])
    for r in canon['rule']:
        seen += r['codes']
        if r.get('retired'):
            continue
        for f in r['files']:
            if not isf(f):
                bad.append(f'canon.toml {r["id"]}: no file {f}')
        for c in r['codes']:
            if not any(c in rd(f) for f in r['files'] if isf(f)):
                bad.append(f'canon.toml {r["id"]}: {c} not in its files')
    want = {c for c in all_codes if c.startswith('E00')}
    if sorted(seen) != sorted(want):
        bad.append(f'canon.toml codes differ from explain.rs E00xx: only table={sorted(set(seen) - want)} only explain={sorted(want - set(seen))} (or a code is listed twice)')
    ef = load('effects.toml')
    leaves = sorted(m.group(1) for m in re.finditer(r'row!\("([a-z.]+)", \w+, Leaf, ', eff))
    if ef['version'] != ver:
        bad.append(f'effects.toml version {ef["version"]} != EFFECT_TABLE_VERSION {ver}')
    if sorted(ef['leaves']) != leaves:
        bad.append(f'effects.toml leaves differ from effects.rs: {sorted(set(ef["leaves"]) ^ set(leaves))}')
    if load('axioms.toml')['status'] != '未整備' and not load('axioms.toml').get('axiom'):
        bad.append('axioms.toml: status 整備 without axiom rows')
    for a in load('axioms.toml').get('axiom', []):
        if not isf(a['file']) or a['sym'] not in rd(a['file']):
            bad.append(f'axioms.toml {a["id"]}: {a["sym"]} not in {a["file"]}')
    return bad


_p = rules_problems()
step('rules: spec/rules/ tables match explain.rs codes, kverify checks, effect table', not _p, '\n'.join(_p))


def guidance_problems():
    root = os.path.dirname(SPEC)

    def rd(p):
        with open(os.path.join(root, p), encoding='utf8') as f:
            return f.read()

    names, mods = set(), set()
    for f in files('stdlib/**/*.sig', 'stdlib/**/*.ksn'):
        pkg = f.replace(os.sep, '/').split('/')
        mods.add(pkg[1] + '.' + os.path.splitext(pkg[-1])[0])
        mods.add(pkg[1])
        for m in re.finditer(r'^\s*(?:pub\s+)?(?:extern\s+)?(?:fn|struct|enum|trait|type|const|static|sig|mod)\s+([A-Za-z_][\w.]*)', open(f, encoding='utf8').read(), re.M):
            names.add(m.group(1))
    # パーサが正式名に直す短縮名 (stage0/src/types.rs の ALLOC_ALIASES)。std.sys は stdlib/ に宣言の無い内部の名前空間で、E1124 がそれを禁じる文面。
    alias = dict(re.findall(r'\("(std\.[\w.]+)", "(alloc\.[\w.]+)", \d\)', rd('stage0/src/types.rs')))
    mods.add('std.sys')
    ex = rd('stage0/src/explain.rs')
    snippets = []  # (符号か場所, 本文)
    for m in re.finditer(r'^\s*\("(E\d{4})",\s*r#"(.*?)"#\)', ex, re.M | re.S):
        snippets.append((m.group(1), m.group(2)))
    for f in ('stage0/src/rustisms.rs', 'stage0/src/check.rs', 'stage0/src/types.rs'):
        for m in re.finditer(r'"((?:[^"\\\n]|\\.)*)"', rd(f)):
            snippets.append((f, m.group(1)))
    bad = []
    for where, txt in snippets:
        for sn in re.findall(r'`([^`]+)`', txt):
            for p in re.findall(r'\b(?:core|std|alloc)(?:\.[A-Za-z_]\w*)+', sn):
                for a, b in alias.items():
                    if p == a or p.startswith(a + '.'):
                        p = b + p[len(a):]
                parts = p.split('.')
                if not any('.'.join(parts[:k]) in names or '.'.join(parts[:k]) in mods for k in range(len(parts), 1, -1)) and '.'.join(parts) not in mods:
                    bad.append(f'{where}: `{p}` is not a name in stdlib')
    fixers = ''.join(rd(f) for f in ('stage0/src/fixes.rs', 'stage0/src/surface_fix.rs', 'stage0/src/rustisms.rs', 'stage0/src/cli.rs', 'stage0/src/canon.rs')) + ''.join(rd(os.path.join('stage0/src', os.path.basename(f))) for f in glob.glob(os.path.join(root, 'stage0/src/fmt*.rs')))
    # E4004: 算術の証明はアルファで切ってある (arith_proof::ENABLED=false) ので、wrapping_* を直す fix は今は無い。
    for code, txt in snippets:
        if code.startswith('E') and code != 'E4004' and re.search(r'`ksn fix` が|`ksn fix`[^。]*直す', txt) and f'"{code}"' not in fixers:
            bad.append(f'{code}: explain says `ksn fix` repairs it but no fix producer mentions the code')
    # 正規形の表の各符号 (廃止を除く) を名指しする試験が stage0/tests/ にある。E0021・E0030・E0031 は E0020 の分類名 (cli.rs) で出る符号で、試験は分類名で見ている。
    tests = ''.join(open(f, encoding='utf8').read() for f in glob.glob(os.path.join(root, 'stage0/tests/*.rs')))
    unnamed = {'E0021', 'E0030', 'E0031'}
    import tomllib
    for r in tomllib.loads(rd('spec/rules/canon.toml'))['rule']:
        for c in ([] if r.get('retired') else r['codes']):
            if c not in tests and c not in unnamed:
                bad.append(f'canon.toml {r["id"]}: no test in stage0/tests/ names {c}')
    return bad


_p = guidance_problems()
step('guidance: names in explain/diagnostic text exist in stdlib, "ksn fix repairs" claims have a fixer, canon codes have a test', not _p, '\n'.join(_p))

print()
print('ALL CHECKS PASSED' if not failures else f'{len(failures)} CHECK(S) FAILED')
sys.exit(1 if failures else 0)
