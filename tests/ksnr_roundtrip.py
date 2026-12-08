#!/usr/bin/env python3
"""全コーパス (git 追跡の全 .ksn) で「.ksn → .ksnr (逆変換) → .ksn (写し直し) がバイト一致するか」を数える。

設計_入力言語と拡張子 9.2 の往復の試験。道具は stage0 の隠しの入口を使う:
  ksn ksnr-reverse <file.ksn> <module|-> --roots ...   (.ksn → .ksnr)
  ksn ksnr-translate <file.ksnr> <module>              (.ksnr → 生の正規形)
写し直した生の正規形には uses・panics・接尾辞が無いので、全リポジトリの作業用の複製の上で `ksn fix` と `ksn fmt`
(推論の段の代わり) を当ててから、元の .ksn とバイトで比べる。リポジトリの作業木は変えない。

段階 (各ファイルは最初に落ちた段で数える):
  reverse     逆変換が .ksnr を出せない
  translate   .ksnr が ksnr::translate を通らない (診断の符号ごと)
  mismatch    写し直して fix・fmt をかけた結果が元とバイト一致しない (推論の差・構造の差などに分類)
  match       バイト一致
  skipped     fix・fmt を当てられない (標準ライブラリの単体ファイルなど。translate までは通った)

使い方: python3 tests/ksnr_roundtrip.py [--ksn BIN] [--jobs N] [--only 部分文字列] [--report FILE] [--strict]
  --strict: 一致率が 100% でなければ終了コード 1 (run_tests.py に入れるのは 100% になってから)
"""
import argparse, collections, concurrent.futures as cf, json, os, re, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KSN_RE = re.compile(r'^(?:fn|type|enum|trait|const|static|test|extern) ([a-z_][A-Za-z0-9_]*)\.', re.M)
IMP_RE = re.compile(r'^import ([a-z_][A-Za-z0-9_]*)[.\n]', re.M)


def sh(cmd, cwd=None, timeout=300):
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=timeout)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return 124, '', 'timeout'


def tracked():
    out = subprocess.run(['git', 'ls-files', '-z'], cwd=ROOT, capture_output=True, text=True).stdout
    return [f for f in out.split('\0') if f]


def pkg_of(rel, tomls):
    d = os.path.dirname(rel)
    while True:
        if os.path.join(d, 'kasane.toml') in tomls:
            return d
        if not d:
            return None
        d = os.path.dirname(d)


def norm_infer(t):
    t = re.sub(r' uses \[[^\]]*\] panics \w+', '', t)
    t = re.sub(r' capture \[[^\]]*\]', '', t)
    t = re.sub(r'\b(\d[\d_]*(?:\.\d+)?)(?:[iu](?:8|16|32|64|128|size)|f32|f64)\b', r'\1', t)
    return t


def classify(orig, got):
    if norm_infer(orig) == norm_infer(got):
        return 'uses/panics/接尾辞/capture だけの差'
    a = [l for l in orig.splitlines() if l.strip()]
    b = [l for l in got.splitlines() if l.strip()]
    if [l.strip() for l in a] == [l.strip() for l in b]:
        return '字下げ・空行だけの差'
    sa, sb = set(norm_infer(l) for l in a), set(norm_infer(l) for l in b)
    if len(a) == len(b):
        return '行数同じ・内容の差'
    if sa == sb:
        return '行の並べ替え・重複の差'
    return '構造の差 (行数が違う)'


def first_diff(orig, got):
    a, b = norm_infer(orig).splitlines(), norm_infer(got).splitlines()
    for i in range(max(len(a), len(b))):
        x = a[i] if i < len(a) else '<無し>'
        y = b[i] if i < len(b) else '<無し>'
        if x != y:
            return f'{i + 1}: 元 `{x.strip()[:90]}` / 写し直し `{y.strip()[:90]}`'
    return ''


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--ksn', default=os.environ.get('KSN_BIN') or os.path.join(ROOT, 'stage0/target/release/ksn'))
    ap.add_argument('--jobs', type=int, default=8)
    ap.add_argument('--only', default='')
    ap.add_argument('--report', default='')
    ap.add_argument('--strict', action='store_true')
    ap.add_argument('--keep', action='store_true')
    a = ap.parse_args()
    ksn = os.path.abspath(a.ksn)
    files = tracked()
    ksns = [f for f in files if f.endswith('.ksn')]
    tomls = set(f for f in files if f.endswith('kasane.toml'))
    scratch = tempfile.mkdtemp(prefix='ksnr_rt_')
    work = os.path.join(scratch, 'repo')
    for f in files:
        src = os.path.join(ROOT, f)
        if not os.path.isfile(src) or os.path.getsize(src) > 2_000_000:
            continue
        dst = os.path.join(work, f)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copy2(src, dst)
    roots = set(['core', 'alloc', 'std'])
    for f in ksns:
        t = open(os.path.join(ROOT, f), encoding='utf-8').read()
        roots.update(KSN_RE.findall(t))
        roots.update(IMP_RE.findall(t))
    for tm in tomls:
        m = re.search(r'^name\s*=\s*"([^"]+)"', open(os.path.join(ROOT, tm)).read(), re.M)
        if m:
            roots.add(m.group(1).replace('-', '_'))
    roots_arg = ','.join(sorted(roots))
    sel = [f for f in ksns if a.only in f]

    # 単位の振り分け。
    units = {}  # key -> (cwd, [(rel, module, dest)])
    lone_i = 0
    results = {}  # rel -> dict
    stages = {}
    kdir = os.path.join(scratch, 'ksnr')

    def stage1(rel):
        """逆変換と写し (.ksnr → 生の正規形)。戻り (module, raw, notes, fail)。"""
        src = os.path.join(ROOT, rel)
        pkg = pkg_of(rel, tomls)
        module = None
        if pkg is not None and rel.startswith(pkg + '/src/' if pkg else 'src/'):
            sub = rel[len(pkg) + 1 + 4:] if pkg else rel[4:]
            module = sub[:-4].replace('/', '.')
        elif pkg == '' and rel.startswith('src/'):
            module = rel[4:-4].replace('/', '.')
        marg = module or '-'
        rc, out, err = sh([ksn, 'ksnr-reverse', src, marg, '--roots', roots_arg])
        m = re.search(r'^module (\S+)', err, re.M)
        module = m.group(1) if m else module
        notes = re.findall(r'^note (\S+)', err, re.M)
        if rc != 0:
            e = re.search(r'^error: (.*)$', err, re.M)
            return module, None, notes, ('reverse', (e.group(1) if e else err.strip())[:80])
        kp = os.path.join(kdir, rel + 'r')
        os.makedirs(os.path.dirname(kp), exist_ok=True)
        open(kp, 'w', encoding='utf-8').write(out)
        rc, raw, err = sh([ksn, 'ksnr-translate', kp, module])
        if rc != 0:
            m = re.search(r': (E\d{4}) (.{0,70})', err)
            return module, None, notes, ('translate', (m.group(1) + ' ' + m.group(2)) if m else err.strip()[:80])
        return module, raw, notes, None

    with cf.ThreadPoolExecutor(a.jobs) as ex:
        s1 = dict(zip(sel, ex.map(stage1, sel)))

    # 単位ごとに fix・fmt。
    pk_units = collections.defaultdict(list)
    lone_units = []
    for rel in sel:
        module, raw, notes, fail = s1[rel]
        results[rel] = {'notes': notes}
        if fail:
            results[rel].update(stage=fail[0], why=fail[1])
            continue
        pkg = pkg_of(rel, tomls)
        in_src = pkg is not None and rel.startswith((pkg + '/' if pkg else '') + 'src/')
        if in_src and module and not module.split('.')[0] in ('core', 'alloc', 'std'):
            pk_units[pkg].append((rel, raw))
        else:
            lone_units.append((rel, module, raw))

    pristine = {}

    def run_pkg(pkg, items):
        cwd = os.path.join(work, pkg)
        # 対照: 元の .ksn のまま fix・fmt を当てた結果 (元が不動点か)。当てた後で複製を元に戻す。
        sh([ksn, 'fix'], cwd=cwd)
        sh([ksn, 'fmt'], cwd=cwd)
        for rel, _ in items:
            pristine[rel] = open(os.path.join(work, rel), encoding='utf-8').read()
        for f in files:
            if (pkg == '' or f.startswith(pkg + '/')) and os.path.isfile(os.path.join(ROOT, f)) and os.path.getsize(os.path.join(ROOT, f)) <= 2_000_000:
                shutil.copy2(os.path.join(ROOT, f), os.path.join(work, f))
        for rel, raw in items:
            open(os.path.join(work, rel), 'w', encoding='utf-8').write(raw)
        sh([ksn, 'fix'], cwd=cwd)
        sh([ksn, 'fmt'], cwd=cwd)
        out = {}
        for rel, _ in items:
            out[rel] = open(os.path.join(work, rel), encoding='utf-8').read()
        return out

    def lone_dir(d, module, text):
        p = os.path.join(d, 'src', module.replace('.', '/') + '.ksn')
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(os.path.join(d, 'kasane.toml'), 'w').write(f'[package]\nname = "{module.split(".")[0]}"\nversion = "0.1.0"\nedition = 1\n\n[dependencies]\n')
        open(p, 'w', encoding='utf-8').write(text)
        sh([ksn, 'fix'], cwd=d)
        sh([ksn, 'fmt'], cwd=d)
        return open(p, encoding='utf-8').read()

    def run_lone(i, rel, module, raw):
        if module.split('.')[0] in ('core', 'alloc', 'std'):
            return rel, None
        pristine[rel] = lone_dir(os.path.join(scratch, 'lone0', str(i)), module, open(os.path.join(ROOT, rel), encoding='utf-8').read())
        d = os.path.join(scratch, 'lone', str(i))
        p = os.path.join(d, 'src', module.replace('.', '/') + '.ksn')
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(os.path.join(d, 'kasane.toml'), 'w').write(f'[package]\nname = "{module.split(".")[0]}"\nversion = "0.1.0"\nedition = 1\n\n[dependencies]\n')
        open(p, 'w', encoding='utf-8').write(raw)
        sh([ksn, 'fix'], cwd=d)
        sh([ksn, 'fmt'], cwd=d)
        return rel, open(p, encoding='utf-8').read()

    got = {}
    # 実パッケージは依存先が同じ複製を読むので直列、単独のファイルは並列。
    for pkg, items in pk_units.items():
        got.update(run_pkg(pkg, items))
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for rel, g in ex.map(lambda t: run_lone(t[0], *t[1]), enumerate(lone_units)):
            got[rel] = g
    for rel in sel:
        r = results[rel]
        if 'stage' in r:
            continue
        g = got.get(rel)
        if g is None:
            r.update(stage='skipped', why='標準ライブラリの単体ファイル (fix・fmt を当てられない)')
            continue
        orig = open(os.path.join(ROOT, rel), encoding='utf-8').read()
        p0 = pristine.get(rel)
        r['fixed_point'] = (p0 == orig)
        if g == orig:
            r.update(stage='match', why='')
        elif p0 is not None and p0 != orig and g == p0:
            r.update(stage='nonfixed', why='元の .ksn が fix・fmt の不動点でない (写しの差ではない。元を fmt した形とは一致)', diff=first_diff(orig, g))
        else:
            r.update(stage='mismatch', why=classify(orig, g), diff=first_diff(orig, g))

    n = len(sel)
    cnt = collections.Counter(r['stage'] for r in results.values())
    print(f'往復 (.ksn → .ksnr → .ksn): 対象 {n} 本')
    for k in ('match', 'nonfixed', 'mismatch', 'translate', 'reverse', 'skipped'):
        print(f'  {k:9} {cnt[k]:5} ({100.0 * cnt[k] / max(n, 1):.1f}%)')
    fp = [r for r in results.values() if r.get('fixed_point')]
    if fp:
        print(f'元が fix・fmt の不動点のファイル {len(fp)} 本のうちバイト一致 {sum(1 for r in fp if r["stage"] == "match")} 本 ({100.0 * sum(1 for r in fp if r["stage"] == "match") / len(fp):.1f}%)')
    print(f'バイト一致率 {100.0 * cnt["match"] / max(n, 1):.1f}%  (translate まで通った {100.0 * (cnt["match"] + cnt["mismatch"] + cnt["skipped"] + cnt["nonfixed"]) / max(n, 1):.1f}%)')
    for st in ('reverse', 'translate', 'mismatch', 'nonfixed', 'skipped'):
        c = collections.Counter(r['why'] for r in results.values() if r['stage'] == st)
        if not c:
            continue
        print(f'\n[{st}] の分類:')
        for why, k in c.most_common(25):
            print(f'  {k:5}  {why}')
    nt = collections.Counter(x for r in results.values() if r['stage'] != 'match' for x in set(r['notes']))
    if nt:
        print('\n不一致のファイルが使う未対応の形の印 (逆変換が付ける):', dict(nt))
    ex_diff = [(f, r['diff']) for f, r in results.items() if r['stage'] == 'mismatch' and r.get('diff')]
    for f, d in ex_diff[:8]:
        print(f'  例 {f}: {d}')
    if a.report:
        json.dump(results, open(a.report, 'w'), ensure_ascii=False, indent=1, sort_keys=True)
    if a.keep:
        print('作業ディレクトリ:', scratch)
    else:
        shutil.rmtree(scratch, ignore_errors=True)
    return 0 if (not a.strict or cnt['match'] == n) else 1


if __name__ == '__main__':
    sys.exit(main())
