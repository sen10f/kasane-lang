#!/usr/bin/env python3
"""ローカルの LLM (OpenAI 互換 API) が Kasane を書けるかを測るベンチ。

使い方:
  python bench/run_bench.py [--docs full|none] [--repairs 3] [--tasks gcd,fib] [--model gemma-4-12b-it]
  python bench/run_bench.py --provider nim            # NVIDIA NIM (環境変数 NVIDIA_API_KEY)。詳細は bench/README.md

各課題で、モデルに実装を書かせ、`ksn check` と `ksn test` (評価側が追記したテスト) に通るかを見る。
失敗したら診断をモデルに返し、最大 --repairs 回まで書き直させる。結果は bench/results/ に保存する。
"""
import argparse
import json
import email.utils
import glob
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'bench'))

EXE = os.environ.get('KSN_BENCH_EXE') or os.path.join(ROOT, 'stage0', 'target', 'release', 'ksn' + ('.exe' if os.name == 'nt' else ''))  # KSN_BENCH_EXE はテスト用の差し替え
# Rust の基準線 (--lang rust)。KSN_BENCH_RUSTC は rustc、KSN_BENCH_RUST_EXEC は rustc と試験の実行体の前に付ける包み
# (例: WSL の rustc を Windows の Python から呼ぶ `wsl.exe -d Ubuntu-24.04 --cd "%CD%" --exec %*` の .cmd)。
RUSTC = os.environ.get('KSN_BENCH_RUSTC') or 'rustc'
RUST_EXEC = [os.environ['KSN_BENCH_RUST_EXEC']] if os.environ.get('KSN_BENCH_RUST_EXEC') else []
LANG = 'kasane'
TOML = ('[package]\nname = "bench"\nversion = "0.1.0"\nedition = 1\n\n[dependencies]\n')

INTRO = """あなたは Kasane というプログラミング言語のコードを書く。Kasane は Rust に似ているが別の言語で、規則が異なる。
以下の資料(チートシートと書き方の見本)の書き方に厳密に従うこと。資料にない Rust の機能や標準ライブラリの名前を推測で使わない。
出力は、`src/bench.ksnl` の完全な内容を ```kasane コードブロック1つだけで返す。テストは書かない(評価側が追記する)。
パッケージ名は bench なので、定義はすべて bench. で始まる完全修飾名で書く。"""


INTRO_NONE = """あなたは Kasane というプログラミング言語のコードを書く。Kasane は Rust に似た言語だが、資料は与えない。
出力は、`src/bench.ksnl` の完全な内容を ```kasane コードブロック1つだけで返す。テストは書かない(評価側が追記する)。
パッケージ名は bench なので、定義はすべて bench. で始まる完全修飾名で書く。"""


INTRO_RUST = """あなたは Rust のコードを書く。標準ライブラリだけを使い、外部クレートは使えない。
出力は、`src/lib.rs` の完全な内容を ```rust コードブロック1つだけで返す。テストは書かない(評価側が同じファイルに mod bench_tests として追記する)。
課題文の名前は Kasane という別の言語の書き方のことがある。bench.X は X、core.panic.panic は panic!、std.vec.Vec は Vec、
std.string.String は String、core.iter.fold と core.iter.range は Iterator::fold と範囲 0..n のように、Rust の対応するものに読み替える。
宣言の名前と型はそのまま守る。"""


PROVIDERS = {
    'local': {'base': 'http://127.0.0.1:1234', 'model': 'gemma-4-12b-it', 'key_env': None, 'jobs': 1},
    'nim': {'base': 'https://integrate.api.nvidia.com', 'model': 'nvidia/nemotron-3.5-lightning-30b-a3b',
            'key_env': 'NVIDIA_API_KEY', 'jobs': 2},
}
RETRY_STATUS = {429, 500, 502, 503, 504}
MAX_BACKOFF = 60.0
MAX_RETRY_AFTER = 120.0


class ApiError(Exception):
    """API 呼び出しの失敗 (リトライ後)。メッセージにリクエストヘッダや鍵は含めない。"""

    def __init__(self, msg, retries=0):
        super().__init__(msg)
        self.retries = retries


def parse_retry_after(v):
    if not v:
        return None
    v = v.strip()
    try:
        return max(0.0, float(v))
    except ValueError:
        pass
    try:
        dt = email.utils.parsedate_to_datetime(v)
        return max(0.0, dt.timestamp() - time.time())
    except (TypeError, ValueError):
        return None


def split_reasoning(msg):
    """応答メッセージから (最終回答, 推論テキスト) を取り出す。
    reasoning_content / reasoning フィールドと、content 内の <think>...</think> (閉じ忘れも) を推論として分ける。"""
    content = msg.get('content') or ''
    reasoning = msg.get('reasoning_content') or msg.get('reasoning') or ''
    if not isinstance(reasoning, str):
        reasoning = ''
    parts = []
    # 開始タグ無しで </think> だけが来る形式にも対応する。
    if '</think>' in content and '<think>' not in content:
        head, content = content.split('</think>', 1)
        parts.append(head)
    while '<think>' in content:
        head, rest = content.split('<think>', 1)
        if '</think>' in rest:
            think, tail = rest.split('</think>', 1)
            parts.append(think)
            content = head + tail
        else:  # 閉じる前に打ち切られた: 以降はすべて推論扱い
            parts.append(rest)
            content = head
    if parts:
        reasoning = (reasoning + '\n' if reasoning else '') + '\n'.join(parts)
    return content.strip(), reasoning


def chat(base, model, messages, max_tokens, timeout, api_key=None, max_attempts=6, backoff=2.0, sleep=time.sleep):
    """chat/completions を呼ぶ。429 / 5xx / 接続エラーは指数バックオフ + ジッタ (Retry-After 優先) でリトライする。
    戻り値は dict (content, reasoning, usage, secs, finish, retries)。失敗は ApiError (鍵やヘッダは載せない)。"""
    body = json.dumps({'model': model, 'messages': messages, 'temperature': 0.2, 'max_tokens': max_tokens}).encode()
    headers = {'Content-Type': 'application/json'}
    if api_key:
        headers['Authorization'] = 'Bearer ' + api_key
    last = ''
    for n in range(max_attempts):
        req = urllib.request.Request(base + '/v1/chat/completions', data=body, headers=headers)
        t = time.time()
        wait = None
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                r = json.load(resp)
            choice = r['choices'][0]
            content, reasoning = split_reasoning(choice['message'])
            usage = r.get('usage') or {}
            details = usage.get('completion_tokens_details') or {}
            return {'content': content, 'reasoning': reasoning, 'usage': usage, 'secs': time.time() - t,
                    'finish': choice.get('finish_reason'), 'retries': n,
                    'reasoning_tokens': details.get('reasoning_tokens') or usage.get('reasoning_tokens')}
        except urllib.error.HTTPError as e:
            last = f'HTTP {e.code}'
            if e.code not in RETRY_STATUS:
                raise ApiError(last, n) from None
            wait = parse_retry_after(e.headers.get('Retry-After') if e.headers else None)
        except (urllib.error.URLError, OSError, TimeoutError) as e:
            last = 'connection error: ' + type(e).__name__
        except (ValueError, KeyError, IndexError, TypeError):
            # 本文が壊れている / choices が無い。一過性の可能性があるのでリトライ対象にする。
            last = 'malformed response'
        if n + 1 >= max_attempts:
            break
        delay = min(MAX_BACKOFF, backoff * 2 ** n) * random.uniform(0.5, 1.0)
        if wait is not None:
            delay = min(MAX_RETRY_AFTER, wait)
        sleep(delay)
    raise ApiError(f'{last} (リトライ {max_attempts - 1} 回後も失敗)', max_attempts - 1)


def extract_code(text):
    m = re.findall(r'```(?:kasane|ksnl|rust|text)?\s*\n(.*?)```', text, re.S)
    if m:
        return max(m, key=len).rstrip() + '\n'
    return None


# 段 2a の影 (KSN_2A=shadow) の行 `D2A\t..` は出力から外し (LLM に渡さない)、スレッドごとに最初の `ksn check` の分だけを
# SHADOW.codes に残す (rescore.py が答案ごとの出るはずの符号として読む。stage2-steps.md の 2aS)。
SHADOW = threading.local()


def take_shadow(args, err):
    keep, codes = [], []
    for ln in err.splitlines(keepends=True):
        f = ln.rstrip('\n').split('\t')
        if len(f) == 5 and f[0] == 'D2A':
            codes += [x for x in f[4].split(',') if x]
        else:
            keep.append(ln)
    if args[:1] == ['check'] and getattr(SHADOW, 'codes', None) is None and os.environ.get('KSN_2A'):
        SHADOW.codes = codes
    return ''.join(keep)


def run_ksn(args, cwd, timeout=120):
    try:
        r = subprocess.run([EXE] + args, cwd=cwd, capture_output=True, text=True, encoding='utf-8', errors='replace',
                           timeout=timeout)
    except subprocess.TimeoutExpired:
        return 124, f'ksn {args[0]} が {timeout} 秒でタイムアウトした'
    return r.returncode, (r.stdout + take_shadow(args, r.stderr))


def run_ksn_retry(args, cwd, tries=3):
    """シグナルで落ちた (returncode < 0) ときは同じ呼び出しを数回やり直す。不安定な CPU コアの対策。"""
    rc, out = run_ksn(args, cwd)
    for _ in range(tries - 1):
        if rc >= 0:
            break
        rc, out = run_ksn(args, cwd)
    return rc, out


NO_TOOLS = False


_BUILT = set()
_BUILD_LOCK = threading.Lock()


def build_fixture(fixture):
    """雛形の依存の C (fixture/<依存>/build.sh) を 1 回の実行で 1 度だけ組み立てる。作るのは dynamic の共有ライブラリなので
    lock と [trusted] の hash には入らない。"""
    with _BUILD_LOCK:
        for sh in sorted(glob.glob(os.path.join(fixture, '*', 'build.sh'))):
            if sh in _BUILT:
                continue
            if os.name == 'nt':
                # shortcut: Windows のホストでは組み立てない (ksn は WSL で動く)。先に WSL で build.sh を回しておく前提で、できた .so があるかだけを見る。
                if not glob.glob(os.path.join(os.path.dirname(sh), '**', '*.so'), recursive=True):
                    raise RuntimeError(f'{sh} を WSL で先に回す (共有ライブラリが無い)')
            else:
                subprocess.run(['sh', sh], check=True)
            _BUILT.add(sh)


def make_pkg(td, fixture=None):
    """評価の一時パッケージを td に作り、根のパッケージ (答案を src/bench.ksnl に書く所) を返す。
    fixture (bench/tasks/<id>/fixture/) があれば丸ごと写して td/bench を根にする (依存のパッケージと lock は雛形のまま)。
    無ければ td を根にして、依存の無い TOML と lock を書く。"""
    if fixture:
        build_fixture(fixture)
        shutil.copytree(fixture, td, dirs_exist_ok=True)
        td = os.path.join(td, 'bench')
    os.makedirs(os.path.join(td, 'src'), exist_ok=True)
    if not fixture:
        open(os.path.join(td, 'kasane.toml'), 'w', newline='\n').write(TOML)
        open(os.path.join(td, 'kasane.lock'), 'w', newline='\n').write('version = 1\n')
    return td


def evaluate_full(code, tests, fixture=None):
    """コード + テストをパッケージにして採点する。(段階, 出力, コード一覧, 正規形か) を返す。
    段階: pass / check / test / infra (ksn がシグナルで落ち続けた: モデルの失敗ではない)。
    正規形か: モデルのコードを `ksn fmt` と `ksn fix` に通す前後でファイルが変わらなければ True。fmt が構文の誤りで
    失敗したときは False、infra のときは None。
    書き方は 1 通り (E0020) だが、LLM の作業の流れでは道具が先に `ksn fmt` を通す (人がエディタで保存するときと同じ)。
    だから採点は整形後の形で行い、整形の前後の差は記録だけする。"""
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:  # Windows では WSL の ksn が消す時点でまだ掴んでいることがある
        td = make_pkg(tmp, fixture)
        nl = chr(10)
        src = code.rstrip(nl) + nl
        path = os.path.join(td, 'src', 'bench.ksnl')
        open(path, 'w', newline='\n', encoding='utf-8').write(src)
        # 0. `--no-tools`: fmt も fix も当てず、モデルの答案をそのまま検査する (道具の効き目を測る比較用)。
        if NO_TOOLS:
            after = src
        # 1. モデルのコードを先に `ksn fmt` に通す。前後で変わったか = 最初から正規形だったか。
        #    構文の誤りで fmt が失敗したら、先に `ksn fix` (Rust 風の表面の形の書き直し) を当ててからもう一度 fmt
        #    (利用者の決定 2026-11-22)。それでも失敗するなら check の段の失敗として返す。
        rc, out = (0, '') if NO_TOOLS else run_ksn_retry(['fmt'], td)
        if rc < 0:
            return 'infra', f'ksn fmt がシグナル {-rc} で落ちた', [], None
        if rc != 0:
            rc, out = run_ksn_retry(['fix'], td)
            if rc < 0:
                return 'infra', f'ksn fix がシグナル {-rc} で落ちた', [], None
            rc, out = run_ksn_retry(['fmt'], td)
            if rc < 0:
                return 'infra', f'ksn fmt がシグナル {-rc} で落ちた', [], None
        if rc != 0:  # 構文の誤り。今と同じ形で check の段の失敗として返す。
            return 'check', out.strip(), re.findall(r'\b(E\d{4})\b', out), False
        # 1b. 続けて `ksn fix` (機械的に直せる診断: 効果の宣言の書き足し・冗長な注釈・get から get_str など) を当て、
        #     もう一度 `ksn fmt`。LLM の作業の流れでは道具が fmt と fix を先に当てる (利用者の決定 2026-11-20、
        #     Kasane の考え方そのもの)。fix が直せないもの (rc != 0) は次の check がそのまま知らせる。
        if not NO_TOOLS:
            rc, out = run_ksn_retry(['fix'], td)
            if rc < 0:
                return 'infra', f'ksn fix がシグナル {-rc} で落ちた', [], None
            rc, out = run_ksn_retry(['fmt'], td)
            if rc < 0:
                return 'infra', f'ksn fmt がシグナル {-rc} で落ちた', [], None
            if rc != 0:
                return 'check', out.strip(), re.findall(r'\b(E\d{4})\b', out), False
            after = open(path, encoding='utf-8').read()
        # 正規形か = fmt と fix を当てる前後でファイルが変わらなかったか (道具の前の、モデルの答案そのものの質)。
        canonical = after == src
        src = after
        # 2. 整形・直しの後のコードを検査する。
        rc, out = run_ksn_retry(['check'], td)
        if rc < 0:
            return 'infra', f'ksn check がシグナル {-rc} で落ちた', [], None
        if rc != 0:
            return 'check', out.strip(), re.findall(r'\b(E\d{4})\b', out), canonical
        if tests:
            # 3. テストを追記し、並びは `ksn fmt` に任せてから検査する (テストは採点側の組み立て)。
            src += nl + tests.rstrip(nl) + nl
            open(path, 'w', newline='\n', encoding='utf-8').write(src)
            rc, out = run_ksn_retry(['fmt'], td)
            if rc < 0:
                return 'infra', f'ksn fmt がシグナル {-rc} で落ちた', [], None
            if rc != 0:
                return 'check', out.strip(), re.findall(r'\b(E\d{4})\b', out), canonical
            rc, out = run_ksn_retry(['check'], td)
            if rc < 0:
                return 'infra', f'ksn check がシグナル {-rc} で落ちた', [], None
            if rc != 0:
                return 'check', out.strip(), re.findall(r'\b(E\d{4})\b', out), canonical
        # 4. テストを走らせる。
        rc, out = run_ksn_retry(['test'], td)
        if rc < 0:
            return 'infra', f'ksn test がシグナル {-rc} で落ちた', [], None
        if rc != 0:
            return 'test', out.strip(), [], canonical
        return 'pass', '', [], canonical


def evaluate(code, tests, fixture=None):
    """evaluate_full の段階・出力・コード一覧だけを返す (正規形の記録は要らない呼び出し側向け)。"""
    stage, out, codes, _ = evaluate_full(code, tests, fixture)
    return stage, out, codes


def run_cmd(argv, cwd, timeout=120):
    try:
        r = subprocess.run(RUST_EXEC + argv, cwd=cwd, capture_output=True, text=True, encoding='utf-8',
                           errors='replace', timeout=timeout)
    except subprocess.TimeoutExpired:
        return 124, f'{argv[0]} が {timeout} 秒でタイムアウトした'
    return r.returncode, (r.stdout + r.stderr)


def evaluate_rust(code, tests):
    """Rust の答案に試験 (mod bench_tests) を足して rustc --test で組み立て、走らせる。evaluate_full と同じ 4 つ組を返す。
    段階: pass / check (rustc が通らない) / test (試験が落ちた・時間切れ) / infra (rustc がシグナルで落ちた)。
    Rust には fmt / fix の道具を当てないので、正規形かは記録しない (None)。"""
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as td:  # Windows では WSL の ksn が消す時点でまだ掴んでいることがある
        nl = chr(10)
        src = code.rstrip(nl) + nl + (nl + tests.rstrip(nl) + nl if tests else '')
        open(os.path.join(td, 'lib.rs'), 'w', newline='\n', encoding='utf-8').write(src)
        exe = 'bench_test' + ('.exe' if os.name == 'nt' and not RUST_EXEC else '')
        rc, out = run_cmd([RUSTC, '--edition', '2021', '--test', '-A', 'warnings', '-o', exe, 'lib.rs'], td)
        if rc < 0:
            return 'infra', f'rustc がシグナル {-rc} で落ちた', [], None
        if rc != 0:
            return 'check', out.strip(), re.findall(r'\b(E\d{4})\b', out), None
        rc, out = run_cmd(['./' + exe if RUST_EXEC else os.path.join(td, exe)], td)
        if rc != 0:
            return 'test', out.strip(), [], None
        return 'pass', '', [], None


# 段 1b の規則ごとのチートシートの文 (手順書 stage1bc-steps.md の 2.4 の 1bM)。環境の KSN_1B に規則があれば、(切の文, 入の文) の
# 切の文 (チートシート.md の今の文そのもの) を入の文に差し替えて渡す。規則の外の部分は切と入で同じ。KSN_1B が無ければ何も変えない。
# 同じ段落の規則どうしは重ならない断片に分けてあるので、どの組み合わせでも差し替えられる。規則を既定にするコミットで、
# 入の文をチートシート.md (と英語版) に移してここから消す。
SHEET_1B = {
    'c2diag': [
        ('正: `a.checked_add(b).ok_or(app.Error.Overflow)?`（巻き戻しを意図するときだけ `a.wrapping_add(b)`、打ち止めは `saturating_add`。',
         '正: 直し方は関数の戻り値の型で 1 つに決まる。`Result<_, app.Error>` なら `a.checked_add(b).ok_or(app.Error.Overflow)?`、'
         '`Option<_>` なら `match` で `None => return None`、それ以外は `panics may`（`saturating_*`・`wrapping_*` は打ち止め・巻き戻しで意味が違うので使わない。'),
        ('`checked_add` / `checked_sub` / `checked_mul` などの `checked_*` に `ok_or(..)?`（または `match` で `Some/None` を扱う）を組み合わせ、'
         '巻き戻しを意図するときだけ `wrapping_*`、上端・下端で打ち止める意図のときだけ `saturating_*` を使う。',
         '直し方は関数の戻り値の型で 1 つに決まる（E4004 の診断も同じものを示す）: 戻り値が `Result<_, E>` なら '
         '`a.checked_add(b).ok_or(<E の値>)?`（E が列挙型なら列挙子。例 `app.Error.Overflow`）、`Option<_>` なら `checked_*` を `match` で受けて '
         '`None => return None`、それ以外は関数に `panics may` を宣言する。`/` `%` は `checked_div` / `checked_rem`、単項 `-` は `checked_neg`。'
         '`saturating_*`（打ち止め）と `wrapping_*`（巻き戻し）は意味が違うので、その意図が無いなら使わない。'),
    ],
    'divlit': [
        ('`/` `%` は `checked_div` / `checked_rem` か `panics may`）',
         '`/` `%` は正の整数リテラルで割るなら（`x / 2u32`）そのまま書け、それ以外は `checked_div` / `checked_rem` か `panics may`）'),
        ('`panics never` の関数では `+` `-` `*` `/` `%` と単項 `-` は溢れ・ゼロ除算で panic する（E4004）ので基本は使わない。',
         '`panics never` の関数では `+` `-` `*` `/` `%` と単項 `-` は溢れ・ゼロ除算で panic する（E4004）ので基本は使わない。'
         'ただし正の整数リテラルで割る `/` `%`（`x / 2u32`・`x % 8usize`）は panic しないので、そのまま書ける。'),
    ],
}


def rules_1b():
    """環境の KSN_1B (段 1b の規則の切り替え。ksn も同じ値を読む) の規則の組。"""
    return tuple(r for r in os.environ.get('KSN_1B', '').split(',') if r)


def sheet_for_rules(sheet, rules):
    """チートシートの規則ごとの文を、rules に入っている規則だけ入の文に差し替える。切の文が今のチートシートに
    ちょうど 1 つ無ければ止める (チートシートを直したのに表を直し忘れると、切と入が同じ測定になるため)。"""
    for r in SHEET_1B:
        if r not in rules:
            continue
        for off, on in SHEET_1B[r]:
            if sheet.count(off) != 1:
                raise ValueError(f'チートシート.md に規則 {r} の切の文がちょうど 1 つ無い: {off[:40]}')
            sheet = sheet.replace(off, on)
    return sheet


def build_docs(mode, rules=()):
    if mode == 'none':
        return INTRO_NONE
    sheet = sheet_for_rules(open(os.path.join(ROOT, 'チートシート.md'), encoding='utf-8').read(), rules)
    example = open(os.path.join(ROOT, 'bench', 'example.ksnl'), encoding='utf-8').read()
    return (INTRO + '\n\n# チートシート\n\n' + sheet + '\n\n# 書き方の見本 (別の課題の src/bench.ksnl の全体。この形式で書くが、答案には含めない。src/bench.ksnl は空から書く)\n\n```kasane\n'
            + example + '```\n')


def rust_tasks(tasks):
    """bench/tasks/<id>/rust/ のある課題を、decl と tests を Rust 版 (decl.rs・tests.rs) に差し替えて返す。spec はそのまま。"""
    out = []
    for t in tasks:
        d = os.path.join(ROOT, 'bench', 'tasks', t['id'], 'rust')
        if os.path.isdir(d):
            rd = lambda n: open(os.path.join(d, n), encoding='utf-8').read()  # noqa: E731
            out.append(dict(t, decl=rd('decl.rs').rstrip('\n'), tests=rd('tests.rs')))
    return out


def task_prompt(task):
    if LANG == 'rust':
        return (f"課題: {task['title']}\n\n{task['spec']}\n\n"
                f"次の宣言(名前と型)で実装すること:\n```rust\n{task['decl']}\n```\n"
                "試験は同じファイルに追記され、use super::*; で定義を参照する。")
    return (f"課題: {task['title']}\n\n{task['spec']}\n\n"
            f"次の宣言(名前と型)で実装すること。ヘッダの uses / panics は自分で正しく決める:\n```\n{task['decl']}\n```\n"
            "関数は pub にしなくてよい(テストは同じファイルに追記される)。")


def run_dir(a):
    """この実行の生成物を試行ごとに保存するディレクトリ。実行中でも中身を読める。"""
    if not hasattr(run_dir, 'path'):
        name = time.strftime('%Y%m%d-%H%M%S') + f"-{a.docs}{('-' + a.tag) if a.tag else ''}"
        run_dir.path = os.path.join(a.out_dir, name)
        os.makedirs(run_dir.path, exist_ok=True)
    return run_dir.path


def dump_attempt(a, task_id, n, code, stage, out, canonical=None):
    nl = chr(10)
    d = run_dir(a)
    ext = 'rs' if LANG == 'rust' else 'ksnl'
    open(os.path.join(d, f'{task_id}-{n}.{ext}'), 'w', encoding='utf-8', newline=nl).write(code)
    note = f'// stage: {stage}{nl}// canonical: {canonical}{nl}' + ''.join(f'// {l}{nl}' for l in out.splitlines()[:20])
    open(os.path.join(d, f'{task_id}-{n}.log'), 'w', encoding='utf-8', newline=nl).write(note)


def run_task(a, task, system, api_key, lock):
    msgs = [{'role': 'system', 'content': system}, {'role': 'user', 'content': task_prompt(task)}]
    rust = LANG == 'rust'
    fence, file = ('rust', 'src/lib.rs') if rust else ('kasane', 'src/bench.ksnl')
    attempts = []
    final = 'fail'

    def say(text):
        with lock:
            print(text, flush=True)

    for k in range(a.repairs + 1):
        try:
            r = chat(a.base, a.model, msgs, a.max_tokens, a.timeout, api_key, a.max_attempts, a.retry_base)
        except ApiError as e:
            attempts.append({'stage': 'api-error', 'detail': str(e)[:200], 'retries': e.retries})
            say(f"[{task['id']}] attempt {k + 1}: api-error ({e}) -> invalid")
            break
        content, usage = r['content'], r['usage']
        rec = {'secs': round(r['secs'], 1), 'completion_tokens': usage.get('completion_tokens'),
               'prompt_tokens': usage.get('prompt_tokens'), 'reasoning_tokens': r['reasoning_tokens'],
               'finish': r['finish'], 'retries': r['retries']}
        code = extract_code(content)
        if code is None:
            rec.update(stage='no-code', detail=content[:300])
            attempts.append(rec)
            say(f"[{task['id']}] attempt {k + 1}: no-code (finish {r['finish']}, {usage.get('completion_tokens')} tok)")
            msgs.append({'role': 'assistant', 'content': content or '(empty)'})
            msgs.append({'role': 'user', 'content': f'```{fence} コードブロックで {file} の完全な内容を返してください。'})
            continue
        stage, out, codes, canonical = evaluate_rust(code, task['tests']) if rust else evaluate_full(code, task['tests'], task.get('fixture'))
        rec.update(stage=stage, codes=codes, canonical=canonical, detail=out[:600], code=code)
        attempts.append(rec)
        dump_attempt(a, task['id'], k + 1, code, stage, out, canonical)
        form = {True: '正規形', False: '非正規形', None: '整形なし'}[canonical]
        say(f"[{task['id']}] attempt {k + 1}: {stage} {sorted(set(codes))} ({r['secs']:.0f}s, "
            f"{usage.get('completion_tokens')} tok, retries {r['retries']}, {form})")
        if stage == 'pass':
            final = 'pass'
            break
        if stage == 'infra':
            break
        msgs.append({'role': 'assistant', 'content': f'```{fence}\n' + code + '```'})
        tool = ('rustc', 'rustc --test') if rust else ('ksn check', 'ksn test')
        what = f'{tool[0]} の診断' if stage == 'check' else f'{tool[1]} の結果(テストは評価側が追記したもの)'
        msgs.append({'role': 'user', 'content': f'{what}:\n```\n{out[:1800]}\n```\n修正した {file} の完全な内容を返してください。'})
    # インフラの失敗 (API エラー / ksn の異常終了) で結論が出なかった課題は、モデルの失敗に数えず invalid とする。
    if final != 'pass' and any(x.get('stage') in ('api-error', 'infra') for x in attempts):
        final = 'invalid'
    return {'id': task['id'], 'final': final, 'attempts': attempts}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--provider', default='local', choices=sorted(PROVIDERS))
    ap.add_argument('--base', default=None, help='API のベース URL (既定は --provider による)')
    ap.add_argument('--model', default=None, help='モデル名 (既定は --provider による)')
    ap.add_argument('--api-key-env', default=None, metavar='NAME',
                    help='API キーを読む環境変数の名前 (キー自体は引数にしない。nim の既定は NVIDIA_API_KEY)')
    ap.add_argument('--jobs', type=int, default=None, help='課題の並列数 (local の既定 1, nim の既定 2)')
    ap.add_argument('--max-attempts', type=int, default=6, help='1 リクエストあたりの最大試行回数 (リトライ込み)')
    ap.add_argument('--retry-base', type=float, default=2.0, help='指数バックオフの基準秒')
    ap.add_argument('--out-dir', default=os.path.join(ROOT, 'bench', 'results'))
    ap.add_argument('--docs', default='full', choices=['full', 'none'])
    ap.add_argument('--repairs', type=int, default=3)
    ap.add_argument('--tasks', default='', help='回す課題 (既定は雛形の無い課題すべて。雛形のある FFI の課題 ffi_tags は名指ししたときだけ)')
    ap.add_argument('--max-tokens', type=int, default=32000)  # 12000 では推論の長いモデルが本文の前で打ち切られた (bench/結果.md の段 0)
    ap.add_argument('--timeout', type=int, default=900)
    ap.add_argument('--tag', default='')
    ap.add_argument('--no-tools', action='store_true', help='fmt / fix を当てずに採点する (道具の効き目の比較用)')
    ap.add_argument('--large', action='store_true', help='bench/tasks_large の大規模課題を対象にする')
    ap.add_argument('--lang', default='kasane', choices=['kasane', 'rust'],
                    help='rust は同じ課題を Rust で解かせる基準線 (bench/tasks/<id>/rust/ のある課題だけ。--docs は効かない)')
    a = ap.parse_args()
    global NO_TOOLS, LANG
    NO_TOOLS = a.no_tools
    LANG = a.lang
    if a.lang == 'rust':
        if a.large:
            sys.exit('--lang rust は --large に対応していない')
        a.tag = 'rust' + ('-' + a.tag if a.tag else '')
    sys.stdout.reconfigure(encoding='utf-8')

    # 大規模課題か通常課題かで TASKS を切り替える
    if a.large:
        from tasks_large import TASKS_LARGE as TASKS  # noqa: E402
    else:
        from tasks import TASKS  # noqa: E402
    if a.lang == 'rust':
        TASKS = rust_tasks(TASKS)

    p = PROVIDERS[a.provider]
    a.base = (a.base or p['base']).rstrip('/')
    a.model = a.model or p['model']
    key_env = a.api_key_env or p['key_env']
    a.jobs = max(1, a.jobs if a.jobs is not None else p['jobs'])
    api_key = None
    if key_env:
        api_key = os.environ.get(key_env)
        if not api_key:
            sys.exit(f'環境変数 {key_env} が設定されていない (API キーはシークレットの環境変数で渡す)')
    a.api_key_env = key_env  # 結果に残すのは変数名だけ

    # 資料の例が実際に通ることを確認する。
    if a.docs == 'full' and a.lang == 'kasane':
        ex = open(os.path.join(ROOT, 'bench', 'example.ksnl'), encoding='utf-8').read()
        st, out, _ = evaluate(ex, '')
        assert st == 'pass', f'example.ksnl does not pass: {st}\n{out}'

    want = set(a.tasks.split(',')) if a.tasks else None
    system = INTRO_RUST if a.lang == 'rust' else build_docs(a.docs, rules_1b())
    # 雛形のある課題 (FFI の課題) は --tasks で名指ししたときだけ回す。E1 の比べ合わせの分母 (26 課題) を変えないため (手順書の 0F2)。
    tasks = [t for t in TASKS if t['id'] in want] if want else [t for t in TASKS if not t.get('fixture')]
    run_dir(a)  # 並列実行の前に作っておく
    t0 = time.time()
    lock = threading.Lock()
    with ThreadPoolExecutor(max_workers=a.jobs) as ex:
        results = list(ex.map(lambda t: run_task(a, t, system, api_key, lock), tasks))
    valid = [r for r in results if r['final'] != 'invalid']
    atts = [x for r in results for x in r['attempts']]
    # 1 回目の答案 (コードブロックのあるもの) のうち、`ksn fmt` を通す前から正規形だった数。
    first = [r['attempts'][0] for r in results if r['attempts'] and isinstance(r['attempts'][0].get('canonical'), bool)]
    summary = {
        'lang': a.lang, 'model': a.model, 'provider': a.provider, 'base': a.base, 'api_key_env': a.api_key_env,
        'docs': a.docs, 'repairs': a.repairs, 'jobs': a.jobs, 'elapsed_s': round(time.time() - t0),
        'tasks': len(results),
        'valid_tasks': len(valid),
        'invalid_tasks': len(results) - len(valid),
        'invalid_ids': [r['id'] for r in results if r['final'] == 'invalid'],
        'pass_at_1': sum(1 for r in valid if r['attempts'] and r['attempts'][0].get('stage') == 'pass'),
        'pass_at_n': sum(1 for r in valid if r['final'] == 'pass'),
        'first_answers': len(first),
        'first_canonical': sum(1 for x in first if x['canonical']),
        'requests': sum(1 for x in atts if x.get('stage') != 'api-error'),
        'retries': sum(x.get('retries') or 0 for x in atts),
        'prompt_tokens': sum(x.get('prompt_tokens') or 0 for x in atts),
        'completion_tokens': sum(x.get('completion_tokens') or 0 for x in atts),
        'reasoning_tokens': sum(x.get('reasoning_tokens') or 0 for x in atts),
        'results': results,
    }
    if os.environ.get('KSN_1B'):  # 段 1b の規則の切り替え (e1_csv.py の列 ksn_1b)。無いときは今までの JSON のまま
        summary['ksn_1b'] = os.environ['KSN_1B']
    if os.environ.get('KSN_2A'):  # 段 2a の影 (e1_csv.py の列 ksn_2a)
        summary['ksn_2a'] = os.environ['KSN_2A']
    os.makedirs(a.out_dir, exist_ok=True)
    name = time.strftime('%Y%m%d-%H%M%S') + f"-{a.docs}{('-' + a.tag) if a.tag else ''}.json"
    path = os.path.join(a.out_dir, name)
    json.dump(summary, open(path, 'w', encoding='utf-8'), ensure_ascii=False, indent=1)
    print(f"\npass@1 {summary['pass_at_1']}/{summary['valid_tasks']}  pass@{a.repairs + 1} {summary['pass_at_n']}/{summary['valid_tasks']}"
          f"  1回目の答案が正規形 {summary['first_canonical']}/{summary['first_answers']}"
          f"  invalid {summary['invalid_tasks']}  retries {summary['retries']}  ({summary['elapsed_s']}s)  -> {path}")
    if summary['invalid_tasks']:
        print('INVALID RUN: インフラの失敗で結論が出なかった課題がある (モデルの失敗ではない): '
              + ','.join(summary['invalid_ids']))
        sys.exit(3)


if __name__ == '__main__':
    main()
