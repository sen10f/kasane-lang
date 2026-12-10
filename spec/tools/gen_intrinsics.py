#!/usr/bin/env python3
"""標準ライブラリの intrinsic (本体の無い関数 = .sig の fn) の印から .sig と公理の表を作る (段 5 の D4・CONS-1)。

入力: spec/stdlib/**/*.sigx。.sig と同じ書式で、fn の行の末尾に印 `//@ sys=<システムコール,...>` を付けられる
(`sys=none` は「葉は持つが OS の操作は無い」)。.sigx の無い .sig (core.num など。gen_num_sig.py で作るものを含む) は印なしの入力として読む。
出力:
  1. .sigx から印を外した .sig (spec/stdlib/**/*.sig)。手書きの .sig との食い違いはここで出なくなる (--check で照合)。
  2. stage0/src/kverify/kir_intrinsics.rs: 全 fn の行 (鍵・署名の hash・uses・panics・書き込む引数・返す生ポインタ・システムコール) と表の hash。
     検算器 (ksn-verify) が名前でなく、この表と hash で intrinsic を信頼する (設計_信頼の変換.md 2.2 の 2・4.3)。

使い方: python3 -I spec/tools/gen_intrinsics.py [--check]
--check は書かずに、生成物が今のファイルと一致するかだけ照らす (食い違えば 1 で終わる)。
"""
import hashlib
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
STD = ROOT / 'spec/stdlib'
OUT = ROOT / 'stage0/src/kverify/kir_intrinsics.rs'
MARK = re.compile(r'\s*//@ (.*)$')

# OS に触る葉 (ここの葉を持つ fn は sys の印が要る。alloc・state・suspend・E は実行時の基本表か効果の変数)。
OS_LEAF = re.compile(r'^(io\.|process\.|rand$|env\.|time\.|thread$)')


def split_top(s, sep=','):
    out, depth, cur = [], 0, ''
    for c in s:
        if c in '([<{':
            depth += 1
        elif c in ')]>}':
            depth -= 1 if not (c == '>' and cur.endswith('-')) else 0
        if c == sep and depth == 0:
            out.append(cur)
            cur = ''
        else:
            cur += c
    if cur.strip():
        out.append(cur)
    return [x.strip() for x in out]


def parse_fn(line):
    """fn の行 → (鍵, 署名の文面, uses, panics, 書き込む引数の添字, 返す型が生ポインタか)。fn でなければ None。"""
    t = line.strip()
    if not t.startswith('fn '):
        return None
    head, sep, tail = t.rpartition(' uses [')
    if not sep:
        raise SystemExit(f'uses が無い fn: {t}')
    uses_s, _, after = tail.partition(']')
    uses = [u.strip() for u in uses_s.split(',') if u.strip()]
    pm = re.match(r'\s*panics (\S+)', after)
    if not pm:
        raise SystemExit(f'panics が無い fn: {t}')
    panics = pm.group(1)
    i = 3
    while i < len(head) and head[i] not in '([':
        i += 1
    key = head[3:i]
    if head[i] == '[':  # 型引数を括弧の深さで読み飛ばす
        d = 0
        while True:
            d += head[i] == '['
            d -= head[i] == ']'
            i += 1
            if d == 0:
                break
    assert head[i] == '(', t
    d, j = 0, i
    while True:
        d += head[j] == '('
        d -= head[j] == ')'
        j += 1
        if d == 0:
            break
    params = split_top(head[i + 1:j - 1])
    writes = [n for n, p in enumerate(params) if re.match(r'^[A-Za-z_]\w*: (&(\'\w+ )?mut |\*mut )', p)]
    ret = head[j:].strip()
    ret_ptr = ret.startswith('-> *')
    return key, head, uses, panics, writes, ret_ptr


def sources():
    """(.sig のパス, 印つきの文面) の列。.sigx があればそれ、なければ .sig。"""
    out = []
    for p in sorted(STD.glob('*/*.sig')):
        x = p.with_suffix('.sigx')
        out.append((p, x.read_text(encoding='utf-8') if x.exists() else p.read_text(encoding='utf-8')))
    return out


def build():
    sigs, rows, errs = {}, [], []
    for p, text in sources():
        plain = []
        for n, line in enumerate(text.split('\n'), 1):
            m = MARK.search(line)
            plain.append(MARK.sub('', line) if m else line)
            r = parse_fn(plain[-1])
            if r is None:
                if m:
                    errs.append(f'{p.name}:{n}: fn でない行に印がある')
                continue
            key, head, uses, panics, writes, ret_ptr = r
            sys_ = None
            if m:
                sm = re.fullmatch(r'sys=([a-z0-9_,]+)', m.group(1))
                if not sm:
                    errs.append(f'{p.name}:{n}: 印の書式が違う: {m.group(1)}')
                    continue
                sys_ = [] if sm.group(1) == 'none' else sm.group(1).split(',')
            os_bound = [u for u in uses if OS_LEAF.match(u)]
            if os_bound and sys_ is None:
                errs.append(f'{p.name}:{n}: {key}: OS の葉 {os_bound} があるのに sys の印が無い')
            if sys_ and not os_bound and 'E' not in uses:
                errs.append(f'{p.name}:{n}: {key}: OS の葉が無いのに sys の印がある')
            rows.append((key, hashlib.sha256(head.encode()).hexdigest()[:16], sorted(uses), panics, writes, ret_ptr, sorted(set(sys_ or []))))
        sigs[p] = '\n'.join(plain)
    keys = [r[0] for r in rows]
    for k in sorted({k for k in keys if keys.count(k) > 1}):
        errs.append(f'鍵が重複: {k}')
    return sigs, sorted(rows), errs


def canon(r):
    key, sig, uses, panics, writes, ret_ptr, sys_ = r
    return '|'.join([key, sig, ','.join(uses), panics if panics in ('never', 'may') else 'P', ','.join(map(str, writes)), 'p' if ret_ptr else '-', ','.join(sys_)])


def rust(rows):
    h = hashlib.sha256(''.join(canon(r) + '\n' for r in rows).encode()).hexdigest()
    o = ['//! 自動生成 (spec/tools/gen_intrinsics.py)。手で書かない。標準ライブラリの intrinsic (本体の無い fn = .sig の fn) の公理の表。',
         '//! 元は spec/stdlib/**/*.sigx の fn の行と印 (`//@ sys=`)。`kir_axioms::Intrinsic` の行を 1 つ 1 行で持ち、表全体の hash を `TABLE_HASH` に置く',
         '//! (`kir_axioms::table_hash` が同じ文面から再計算して照らす)。書き込む引数は `&mut`・`*mut` の引数の添字、`sys` は Linux x86_64 のシステムコール名。',
         '',
         'use crate::kir_axioms::{IPanic, Intrinsic};',
         '',
         'macro_rules! ix {',
         '    ($key:expr, $sig:expr, [$($u:expr),*], $pan:expr, [$($w:expr),*], $rp:expr, [$($s:expr),*]) => {',
         '        Intrinsic { key: $key, sig: $sig, uses: &[$($u),*], panics: $pan, writes: &[$($w),*], ret_ptr: $rp, sys: &[$($s),*] }',
         '    };',
         '}',
         '',
         f'pub const TABLE_HASH: &str = "{h}";',
         '',
         'pub const INTRINSICS: &[Intrinsic] = &[']
    pm = {'never': 'IPanic::Never', 'may': 'IPanic::May'}
    q = lambda s: '"%s"' % s
    for key, sig, uses, panics, writes, ret_ptr, sys_ in rows:
        pn = pm.get(panics, 'IPanic::Param')
        o.append('    ix!(%s, %s, [%s], %s, [%s], %s, [%s]),' % (
            q(key), q(sig), ', '.join(map(q, uses)), pn, ', '.join(map(str, writes)), 'true' if ret_ptr else 'false', ', '.join(map(q, sys_))))
    o.append('];')
    return '\n'.join(o) + '\n'


def main():
    check = '--check' in sys.argv
    sigs, rows, errs = build()
    if errs:
        print('\n'.join(errs), file=sys.stderr)
        return 1
    want = dict(sigs)
    want[OUT] = rust(rows)
    bad = []
    for p, t in want.items():
        if p.suffix == '.sig' and not p.with_suffix('.sigx').exists():
            continue  # .sigx の無い .sig は入力そのもの
        have = p.read_text(encoding='utf-8') if p.exists() else None
        if have != t:
            bad.append(p)
            if not check:
                p.write_text(t, encoding='utf-8', newline='\n')
    if bad and check:
        print('生成物が古い (python3 -I spec/tools/gen_intrinsics.py で作り直す):', *[str(p.relative_to(ROOT)) for p in bad], sep='\n  ', file=sys.stderr)
        return 1
    print(f'intrinsic {len(rows)} 行、印つき {sum(1 for r in rows if r[6])}、書き換え {0 if check else len(bad)}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
