#!/usr/bin/env python3
"""全コーパス (git 追跡の全 .ksn) で「.ksn → .ksnr (逆変換) → .ksn (写し直し) がバイト一致するか」を数える。

設計_入力言語と拡張子 9.2 の往復の試験。道具は stage0 の隠しの入口を使う:
  ksn ksnr-reverse <file.ksn> <module|-> --roots ...   (.ksn → .ksnr)
  ksn ksnr-translate <file.ksnr> <module>              (.ksnr → 生の正規形)
写し直した生の正規形には uses・panics・接尾辞が無いので、全リポジトリの作業用の複製の上で `ksn fix` と `ksn fmt`
(推論の段の代わり) を当ててから、元の .ksn とバイトで比べる。リポジトリの作業木は変えない。

分母は「検査器が受け入れる不動点の .ksn」(利用者の決定 2026-12-08。trust-overhaul.md 段 3): 元の .ksn に fix・fmt を当てても変わらず、
かつ fix・fmt の後の `ksn check` がそのファイルに E の診断を出さないもの。それ以外 (わざと壊した入力・寿命つきの型宣言 E3060 など
検査器が拒むもの、fix・fmt の不動点でないもの) は `excluded` (対象外) に数え、分母に入れない。標準ライブラリの単体ファイルは
fix・fmt を当てられないので写しの結果を元と直接比べ、一致すれば分母に入れる。違うものは `skipped` (分母に入れない)。

段階 (各ファイルは最初に落ちた段で数える。excluded・skipped はこの段階の前に分ける):
  excluded    対象外 (検査器が拒む入力・不動点でない入力)
  reverse     逆変換が .ksnr を出せない
  translate   .ksnr が ksnr::translate を通らない (診断の符号ごと)
  mismatch    写し直して fix・fmt をかけた結果が元とバイト一致しない (推論の差・構造の差などに分類)
  match       バイト一致
  skipped     fix・fmt を当てられず、直接比べても違う (標準ライブラリの単体ファイル。分母に入れない)

使い方: python3 tests/ksnr_roundtrip.py [--ksn BIN] [--jobs N] [--only 部分文字列] [--report FILE] [--strict] [--write]
  --strict: 一致率 (分母は対象外を除いたもの) が 100% 未満か、リポジトリの .ksnr が今の .ksn から作り直した形と違う (無い) なら終了コード 1
  --write: 無い .ksnr を作り (横に .ksnh があればコメントごと逆変換する)、コードが古い .ksnr は人が足したコメントを残して作り直した形に合わせる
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


ERR_RE = re.compile(r'^(\S+?):\d+:\d+: (E\d{4}):', re.M)


def err_files(ksn, cwd):
    """`ksn check` を cwd (パッケージ直下) で回し、E の診断が出たファイル (cwd からの相対) の集合を返す。"""
    rc, out, err = sh([ksn, 'check'], cwd=cwd)
    return set(m.group(1) for m in ERR_RE.finditer(out + err))


HDR_RE = re.compile(r'^fn (\S+?)[(\[].* uses \[([^\]]*)\] panics (\S+)', re.M)


def hdr_eff(text):
    """見出しの fn の FQN → (uses, panics)。"""
    return {m.group(1): (m.group(2), m.group(3)) for m in HDR_RE.finditer(text)}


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


def no_cm(t):
    """コメントの行 (`//` で始まる行) を除く。コメントは人が足すので、作り直した形との比べには入れない。"""
    return [l for l in t.splitlines() if not l.strip().startswith('//')]


def merge_comments(old, new):
    """作り直した形 new (コメント無し) に、人が足した old のコメントの行を戻す。コメントは、直後のコードの行に付ける (属性 `#[..]` の行の前へ)。"""
    import difflib
    ol = old.splitlines()
    oc = [i for i, l in enumerate(ol) if not l.strip().startswith('//')]
    nl = [l for l in new.splitlines() if not l.strip().startswith('//')]
    sm = difflib.SequenceMatcher(None, [ol[i] for i in oc], nl, autojunk=False)
    pos = {}  # old のコード行の番号 → nl の番号
    for a, b, n in sm.get_matching_blocks():
        for k in range(n):
            pos[oc[a + k]] = b + k
    before = collections.defaultdict(list)  # nl の番号 → その前に置くコメント
    pend = []
    for i, l in enumerate(ol):
        if l.strip().startswith('//'):
            pend.append(l)
        else:
            if pend and i in pos:
                j = pos[i]
                while j > 0 and nl[j - 1].lstrip().startswith('#['):
                    j -= 1
                before[j].extend(pend)
            pend = []
    out = []
    for j, l in enumerate(nl):
        out.extend(before.get(j, []))
        out.append(l)
    out.extend(pend)
    return '\n'.join(out) + '\n'


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--ksn', default=os.environ.get('KSN_BIN') or os.path.join(ROOT, 'stage0/target/release/ksn'))
    ap.add_argument('--jobs', type=int, default=8)
    ap.add_argument('--only', default='')
    ap.add_argument('--report', default='')
    ap.add_argument('--strict', action='store_true')
    ap.add_argument('--keep', action='store_true')
    ap.add_argument('--write', action='store_true', help='一致したファイルの .ksnr (横に .ksnh があればコメントつき) をリポジトリの横に書く')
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
    pkg_name = {}
    for tm in tomls:
        m = re.search(r'^name\s*=\s*"([^"]+)"', open(os.path.join(ROOT, tm)).read(), re.M)
        if m:
            roots.add(m.group(1).replace('-', '_'))
            pkg_name[os.path.dirname(tm)] = m.group(1).replace('-', '_')
    roots_arg = ','.join(sorted(roots))
    sel = [f for f in ksns if a.only in f]

    # 単位の振り分け。
    units = {}  # key -> (cwd, [(rel, module, dest)])
    lone_i = 0
    results = {}  # rel -> dict
    stages = {}
    kdir = os.path.join(scratch, 'ksnr')
    ksnr_ok = set()  # 逆変換と写しが通った .ksnr (kdir の下に最後の版がある)

    def stage1(rel, effects=''):
        """逆変換と写し (.ksnr → 生の正規形)。戻り (module, raw, notes, fail)。effects は推論で戻らない関数 (FQN のコンマ区切り)。"""
        src = os.path.join(ROOT, rel)
        if os.path.isfile(src + 'h') and not rel.startswith('stage0/tests/data/'):  # 横に .ksnh があれば、コメントごと逆変換する (設計 9.3)
            src += 'h'
        pkg = pkg_of(rel, tomls)
        module = None
        if pkg is not None and rel.startswith(pkg + '/src/' if pkg else 'src/'):
            sub = rel[len(pkg) + 1 + 4:] if pkg else rel[4:]
            module = sub[:-4].replace('/', '.')
        elif pkg == '' and rel.startswith('src/'):
            module = rel[4:-4].replace('/', '.')
        elif pkg is not None and pkg in pkg_name and rel.startswith((pkg + '/' if pkg else '') + 'tests/'):
            # パッケージの tests/ の module は <パッケージ名>.tests.<パス>。
            module = pkg_name[pkg] + '.' + rel[len(pkg) + 1 if pkg else 0:-4].replace('/', '.')
        marg = module or '-'
        rc, out, err = sh([ksn, 'ksnr-reverse', src, marg, '--roots', roots_arg] + (['--effects', effects] if effects else []))
        m = re.search(r'^module (\S+)', err, re.M)
        module = m.group(1) if m else module
        notes = re.findall(r'^note (\S+)', err, re.M)
        if rc != 0:
            e = re.search(r'^error: (.*)$', err, re.M)
            return module, None, notes, ('reverse', (e.group(1) if e else err.strip())[:80])
        if src.endswith('.ksnh'):
            want = [l.strip() for l in open(src, encoding='utf-8') if l.strip().startswith('//')]
            got = [l.strip() for l in out.splitlines() if l.strip().startswith('//')]
            norm = lambda ls: sorted(re.sub(r'^//[/!]?', '', l).strip() for l in ls)
            if norm(want) != norm(got):
                return module, None, notes, ('reverse', f'コメントが落ちた・増えた ({len(want)} 行 → {len(got)} 行)')
        kp = os.path.join(kdir, rel + 'r')
        os.makedirs(os.path.dirname(kp), exist_ok=True)
        open(kp, 'w', encoding='utf-8').write(out)
        rc, raw, err = sh([ksn, 'ksnr-translate', kp, module, '--apply-bounds'])
        if rc != 0:
            m = re.search(r': (E\d{4}) (.{0,70})', err)
            return module, None, notes, ('translate', (m.group(1) + ' ' + m.group(2)) if m else err.strip()[:80])
        ksnr_ok.add(rel)
        return module, raw, notes, None

    with cf.ThreadPoolExecutor(a.jobs) as ex:
        s1 = dict(zip(sel, ex.map(stage1, sel)))

    # 単位の振り分け (逆変換が落ちた module 不明のファイルは仮の名前の単独ファイルとして対象外の判定だけ受ける)。
    pk_all = collections.defaultdict(list)
    lone_all = []
    for rel in sel:
        module, raw, notes, fail = s1[rel]
        results[rel] = {'notes': notes}
        pkg = pkg_of(rel, tomls)
        in_src = pkg is not None and rel.startswith(((pkg + '/' if pkg else '') + 'src/', (pkg + '/' if pkg else '') + 'tests/'))
        if module is None:
            module = 'rtprobe'
        if in_src and not module.split('.')[0] in ('core', 'alloc', 'std'):
            pk_all[pkg].append(rel)
        else:
            lone_all.append((rel, module))

    pristine = {}
    rejected = {}

    def lone_dir(d, module, text):
        p = os.path.join(d, 'src', module.replace('.', '/') + '.ksn')
        os.makedirs(os.path.dirname(p), exist_ok=True)
        # 入口 (`fn <モジュール>.main`) を持つ単体は入口にする (入口だけに書ける `depth M`・`heap M` を通すため)。
        entry = f'entry = "{module}.main"\n' if f'\nfn {module}.main(' in '\n' + text else ''
        open(os.path.join(d, 'kasane.toml'), 'w').write(f'[package]\nname = "{module.split(".")[0]}"\nversion = "0.1.0"\nedition = 1\n{entry}\n[dependencies]\n')
        open(p, 'w', encoding='utf-8').write(text)
        sh([ksn, 'fix'], cwd=d)
        sh([ksn, 'fmt'], cwd=d)
        return open(p, encoding='utf-8').read(), bool(err_files(ksn, d))

    def pass_a_lone(t):
        i, (rel, module) = t
        if module.split('.')[0] in ('core', 'alloc', 'std'):
            return rel, None
        return rel, lone_dir(os.path.join(scratch, 'lone0', str(i)), module, open(os.path.join(ROOT, rel), encoding='utf-8').read())

    def restore(pkg):
        for f in files:
            if (pkg == '' or f.startswith(pkg + '/')) and os.path.isfile(os.path.join(ROOT, f)) and os.path.getsize(os.path.join(ROOT, f)) <= 2_000_000:
                shutil.copy2(os.path.join(ROOT, f), os.path.join(work, f))

    # A: 元の .ksn に fix・fmt・check を当てて、不動点か・検査器が受け入れるかを全ファイルで決める。実パッケージは依存先が同じ複製を読むので直列。
    for pkg, rels in pk_all.items():
        cwd = os.path.join(work, pkg)
        sh([ksn, 'fix'], cwd=cwd)
        sh([ksn, 'fmt'], cwd=cwd)
        bad = err_files(ksn, cwd)
        for rel in rels:
            pristine[rel] = open(os.path.join(work, rel), encoding='utf-8').read()
            rejected[rel] = os.path.relpath(os.path.join(work, rel), cwd) in bad
        restore(pkg)
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for rel, g in ex.map(pass_a_lone, enumerate(lone_all)):
            if g is not None:
                pristine[rel], rejected[rel] = g

    # 分母に入るのは「不動点で検査器が受け入れる」ファイルだけ。
    pk_units = collections.defaultdict(list)
    lone_units = []
    for rel in sel:
        module, raw, notes, fail = s1[rel]
        r = results[rel]
        if rel not in pristine:
            orig = open(os.path.join(ROOT, rel), encoding='utf-8').read()
            if rel.startswith('spec/stdlib/') and (fail is None or fail[0] == 'reverse'):
                # 標準ライブラリの単体ファイルには fix・fmt を当てられない (core・alloc・std の名前のパッケージは作れない) ので、
                # 写しの結果 (`--apply-bounds`) を元とそのまま比べる。差が uses・panics だけなら、全関数の宣言を `#[uses]`・`#[panics]` に残して逆変換し直す。
                # 基本型・別モジュールの型の impl (`core.num.f32.total_cmp`・`std.json.ToJson.bool.to_json`) も、写しが名前を決めるので往復に入る。
                if not fail and raw == orig:
                    r.update(stage='match', why='標準ライブラリの単体 (写しの結果を直接比べた)')
                    continue
                if not fail or fail[0] == 'reverse':
                    keep = sorted(hdr_eff(orig))
                    m2, raw2, n2, f2 = stage1(rel, ','.join(keep))
                    if not f2 and raw2 == orig:
                        r.update(stage='match', why='標準ライブラリの単体 (写しの結果を直接比べた)', effects_kept=len(keep))
                        continue
            if fail:
                r.update(stage='reverse' if fail[0] == 'reverse' else 'translate', why=fail[1])
            else:
                r.update(stage='skipped', why='標準ライブラリの単体ファイル (fix・fmt を当てられない)')
            continue
        orig = open(os.path.join(ROOT, rel), encoding='utf-8').read()
        r['fixed_point'] = pristine[rel] == orig
        if rejected[rel] or not r['fixed_point']:
            r.update(stage='excluded', why=('検査器が拒む入力' if rejected[rel] else 'fix・fmt の不動点でない入力'))
            if fail:
                r['why'] += f' ({fail[0]}: {fail[1]})'
            continue
        if fail:
            r.update(stage=fail[0], why=fail[1])
            continue
        pkg = pkg_of(rel, tomls)
        if any(rel in v for v in [pk_all.get(pkg, [])]):
            pk_units[pkg].append((rel, raw))
        else:
            lone_units.append((rel, module, raw))

    def run_pkg(pkg, items):
        cwd = os.path.join(work, pkg)
        for rel, raw in items:
            open(os.path.join(work, rel), 'w', encoding='utf-8').write(raw)
        sh([ksn, 'fix'], cwd=cwd)
        sh([ksn, 'fmt'], cwd=cwd)
        out = {}
        for rel, _ in items:
            out[rel] = open(os.path.join(work, rel), encoding='utf-8').read()
        restore(pkg)
        return out

    def run_lone(i, rel, module, raw, tag='lone'):
        d = os.path.join(scratch, tag, str(i))
        p = os.path.join(d, 'src', module.replace('.', '/') + '.ksn')
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(os.path.join(d, 'kasane.toml'), 'w').write(f'[package]\nname = "{module.split(".")[0]}"\nversion = "0.1.0"\nedition = 1\n\n[dependencies]\n')
        open(p, 'w', encoding='utf-8').write(raw)
        sh([ksn, 'fix'], cwd=d)
        sh([ksn, 'fmt'], cwd=d)
        return rel, open(p, encoding='utf-8').read()

    got = {}
    for pkg, items in pk_units.items():
        got.update(run_pkg(pkg, items))
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for rel, g in ex.map(lambda t: run_lone(t[0], *t[1]), enumerate(lone_units)):
            got[rel] = g
    for rel in sel:
        r = results[rel]
        if 'stage' in r:
            continue
        g = got[rel]
        orig = open(os.path.join(ROOT, rel), encoding='utf-8').read()
        if g == orig:
            r.update(stage='match', why='')
        else:
            r.update(stage='mismatch', why=classify(orig, g), diff=first_diff(orig, g))
            r['got'] = g

    # 2 周目: 見出しの uses・panics だけが違う関数は、推論で戻らない所 (設計 9.1 の表の uncertain・決定 4) なので、
    # その関数の宣言を `#[uses(..)]`・`#[panics(..)]` に残して逆変換し直し、もう一度写して確かめる (直せたものは effects_kept に数える)。
    for rnd in (1, 2):
        retry = {}
        for rel in sel:
            r = results[rel]
            if r['stage'] != 'mismatch' or 'got' not in r:
                continue
            orig = open(os.path.join(ROOT, rel), encoding='utf-8').read()
            a_eff, b_eff = hdr_eff(orig), hdr_eff(r['got'])
            diffs = sorted(k for k in a_eff if k in b_eff and a_eff[k] != b_eff[k])
            if rnd == 2 and classify(orig, r['got']).startswith('uses/panics'):
                # 3 周目: まだ uses・panics の差だけなら、推論の順序に依る (uncertain の組) ので、そのファイルの全関数の宣言を残す。
                diffs = sorted(a_eff)
            if diffs:
                retry[rel] = diffs
        s2 = {}
        with cf.ThreadPoolExecutor(a.jobs) as ex:
            for rel, res in zip(retry, ex.map(lambda rel: stage1(rel, ','.join(retry[rel])), retry)):
                s2[rel] = res
        pk2 = collections.defaultdict(list)
        lone2 = []
        for rel, (module, raw, notes, fail) in s2.items():
            if fail:
                continue
            pkg = pkg_of(rel, tomls)
            if rel in pk_all.get(pkg, []):
                pk2[pkg].append((rel, raw))
            else:
                lone2.append((rel, module, raw))
        got2 = {}
        for pkg, items in pk2.items():
            got2.update(run_pkg(pkg, items))
        with cf.ThreadPoolExecutor(a.jobs) as ex:
            for rel, g in ex.map(lambda t: run_lone(t[0], *t[1], tag='lone2'), enumerate(lone2)):
                got2[rel] = g
        for rel, g in got2.items():
            r = results[rel]
            orig = open(os.path.join(ROOT, rel), encoding='utf-8').read()
            if g == orig:
                r.update(stage='match', why='', effects_kept=len(retry[rel]))
            else:
                r.update(why=classify(orig, g), diff=first_diff(orig, g), got=g)
    for rel, r in results.items():
        g = r.pop('got', None)
        if g is not None and a.report:  # 不一致の写し直しの結果は、報告の隣の <report>.d/ に置く (差を見る用)
            gp = os.path.join(a.report + '.d', rel)
            os.makedirs(os.path.dirname(gp), exist_ok=True)
            open(gp, 'w', encoding='utf-8').write(g)

    # 置く対象: 一致したファイルと、標準ライブラリの単体 (fix・fmt を当てられないが .ksnh のコメントの行き先が要る) と、
    # 横に .ksnh があって .ksnr が写せるもの (対象外でもコメントを失わない)。
    want = [rel for rel in sel if rel in ksnr_ok and not rel.startswith('stage0/tests/data/') and (results[rel]['stage'] in ('match', 'skipped') or os.path.isfile(os.path.join(ROOT, rel + 'h')))]
    stale = []
    for rel in want:
        dst = os.path.join(ROOT, rel + 'r')
        new_text = open(os.path.join(kdir, rel + 'r'), encoding='utf-8').read()
        if not os.path.isfile(dst):
            if a.write:
                shutil.copyfile(os.path.join(kdir, rel + 'r'), dst)
            else:
                stale.append((rel, '.ksnr が無い'))
        elif no_cm(open(dst, encoding='utf-8').read()) != no_cm(new_text) and a.write:
            # 人が足したコメントを残して、コードだけ作り直した形に合わせる。
            old_text = open(dst, encoding='utf-8').read()
            open(dst, 'w', encoding='utf-8').write(merge_comments(old_text, new_text))
        elif no_cm(open(dst, encoding='utf-8').read()) != no_cm(new_text):
            # 
            stale.append((rel, '.ksnr のコードが今の .ksn から作り直した形と違う'))
    n_all = len(sel)
    cnt = collections.Counter(r['stage'] for r in results.values())
    n = n_all - cnt['excluded'] - cnt['skipped']  # 分母: 検査器が受け入れる不動点の .ksn
    print(f'往復 (.ksn → .ksnr → .ksn): 全 {n_all} 本のうち対象外 {cnt["excluded"]} 本 (検査器が拒む・不動点でない)・標準ライブラリの単体 {cnt["skipped"]} 本を除く {n} 本が分母')
    for k in ('match', 'mismatch', 'translate', 'reverse'):
        print(f'  {k:9} {cnt[k]:5} ({100.0 * cnt[k] / max(n, 1):.1f}%)')
    kept = [r for r in results.values() if r.get('effects_kept')]
    print(f'  (一致のうち、推論で戻らず `#[uses]`・`#[panics]` を残した関数を持つ {len(kept)} 本 / 残した関数 {sum(r["effects_kept"] for r in kept)} 個。残さない一致 {cnt["match"] - len(kept)} 本 = {100.0 * (cnt["match"] - len(kept)) / max(n, 1):.1f}%)')
    print(f'バイト一致率 {100.0 * cnt["match"] / max(n, 1):.1f}%  (translate まで通った {100.0 * (cnt["match"] + cnt["mismatch"]) / max(n, 1):.1f}%)')
    for st in ('reverse', 'translate', 'mismatch', 'excluded', 'skipped'):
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
    for rel, why in stale[:20]:
        print(f'  古い .ksnr: {rel}r ({why})')
    if stale:
        print(f'.ksnr が古い・無いもの {len(stale)} 本: `python3 tests/ksnr_roundtrip.py --write` で作る・合わせ直す (人が足したコメントは残る)')
    return 0 if (not a.strict or (cnt['match'] == n and not stale)) else 1


if __name__ == '__main__':
    sys.exit(main())
