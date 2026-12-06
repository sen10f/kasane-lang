#!/usr/bin/env python3
"""段 2a の EF12 (ヘッダと KIR の効果の結び付け) をコーパス全体で確かめる。使い方: python3 tests/effect_link.py

対象: apps/・ui/・selfhost/・examples/ の下で kasane.toml を持つ全パッケージ (target/・broken/・tests/・third_party/ は除く)。
各パッケージで `ksn check` を `KSN_DECL_STATS=1` で回す。check は利用者の関数を KIR に下ろし、pub の関数のヘッダの効果と
KIR の効果の表を照らして、食い違えば E9065 (処理系の不具合) で止まる。ここでは E9065 が 0 件であることと (段 2a の終わりの条件)、
総称の pub の関数の宣言 (`DECL<TAB>ファイル<TAB>FQN<TAB>インスタンスの数`) のうちインスタンスの無いものの件数を出す。
1 つの宣言は群の中で 1 回だけ数え、どれかのパッケージ (依存として読んだ側を含む) でインスタンスがあれば「インスタンスあり」とする。
E9065 か異常終了があれば終了コード 1。件数は知らせるだけで合否に使わない。
前提: `cd stage0 && cargo build --release` 済み。実行体は環境変数 KSN で変えられる。
"""
import os
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KSN = os.environ.get('KSN') or os.path.join(ROOT, 'stage0', 'target', 'release', 'ksn' + ('.exe' if os.name == 'nt' else ''))
GROUPS = ['apps', 'ui', 'selfhost', 'examples']
SKIP_DIRS = ('target', 'broken', 'tests', 'third_party')
ENV = dict(os.environ, KSN_DECL_STATS='1', KSN_CHECK_CACHE='0')


def packages(group):
    pkgs = []
    for dp, dns, fns in os.walk(os.path.join(ROOT, group)):
        dns[:] = sorted(d for d in dns if d not in SKIP_DIRS)
        if 'kasane.toml' in fns:
            pkgs.append(dp)
    return sorted(pkgs)


def main():
    if not os.path.isfile(KSN):
        print(f'effect link: ksn が無い ({KSN})。先に cd stage0 && cargo build --release')
        return 2
    bad = []
    for g in GROUPS:
        decls = {}
        for d in packages(g):
            r = subprocess.run([KSN, 'check'], cwd=d, capture_output=True, text=True, encoding='utf-8', errors='replace', env=ENV)
            if 'E9065' in r.stderr or 'panicked at' in r.stderr or r.returncode < 0:
                bad.append(f'{os.path.relpath(d, ROOT)}: rc={r.returncode}\n{r.stderr[-1500:]}')
            for ln in r.stderr.splitlines():
                f = ln.split('\t')
                if len(f) == 4 and f[0] == 'DECL':
                    k = (os.path.normpath(os.path.join(d, f[1])), f[2])
                    decls[k] = max(decls.get(k, 0), int(f[3]))
        none = sum(1 for n in decls.values() if n == 0)
        print(f'decl: {g}: 宣言 {len(decls)}、インスタンスの無い宣言 {none}')
    for x in bad:
        print('E9065 または異常終了: ' + x)
    print(f'E9065: {len(bad)}')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
