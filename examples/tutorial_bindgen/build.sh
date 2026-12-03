#!/bin/sh
# C ライブラリを共有ライブラリにする。`ksn run` / `ksn test` はこのディレクトリ
# (kasane.toml のあるところ) を作業ディレクトリにして動かす
# (link "demo:..." は [native] の search の下の libdemo.so を引く)。
set -e
cd "$(dirname "$0")"
cc -shared -fPIC -O2 -o libdemo.so c/demo.c
