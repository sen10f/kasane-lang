#!/bin/sh
# 依存 cmix の C を共有ライブラリにする (VM は [native] の search の下の libcmix.so を引き、ネイティブはこれにリンクする)。
# run_bench.make_pkg が Linux では評価の前に回す。Windows の Python から WSL の ksn で測るときは、先に WSL でこれを回しておく。
# libcmix.so は dynamic なので lock と [trusted] の hash には入らない (作り直しても lock は変わらない)。
set -e
cd "$(dirname "$0")"
cc -shared -fPIC -O2 -o native/libcmix.so native/cmix.c
