#!/usr/bin/env bash
# ui/tools/run_golden.sh: Z10 ヘッドレスレンダリングの金色画像テスト。
#
# ui/kasane/golden の 5 シーン (rect, round_border, clip, text, alpha) と examples/ui_demo の demo を
#   (1) ksn run (VM)
#   (2) ネイティブビルド (ui/kasane/golden/target/release/golden。demo は examples/ui_demo/target/release/demo)
# で描き, ui/tools/golden.py で ui/golden/linux-llvmpipe/*.png と比較する.
# 描画は std.display (ksn に埋め込んだ display_rt.c) が libwgpu_native.so などを系の名前で dlopen して行う。
#
# 使い方:
#   ui/tools/run_golden.sh              # 比較のみ (全一致で終了コード 0)
#   GOLDEN_UPDATE=1 ui/tools/run_golden.sh  # 金色画像を現在のネイティブ描画で更新
#
# 環境変数:
#   KSN             ksn バイナリのパス (既定: リポジトリの stage0/target/release/ksn)
#   GOLDEN_TMP      一時ディレクトリ (既定: mktemp)
#   KSN_DEPS        ui/tools/fetch_wgpu.sh の置き場 (既定: ~/ksn-deps)。そこの wgpu-native を LD_LIBRARY_PATH に足す
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
KSNS="${KSN:-$(cd "$(dirname "$0")/../.." && pwd)/stage0/target/release/ksn}"
WGPU_LIB="${KSN_DEPS:-$HOME/ksn-deps}/wgpu-native-29.0.1.1/lib"
GOLDEN_DIR="$ROOT/ui/golden/linux-llvmpipe"
PKG="$ROOT/ui/kasane/golden"
TMP="${GOLDEN_TMP:-$(mktemp -d)}"
SCENES="rect round_border clip text alpha demo"
NATIVE_BIN="$PKG/target/release/golden"
DEMO_BIN="$ROOT/examples/ui_demo/target/release/demo"

trap 'rm -rf "$TMP"' EXIT

if [ ! -x "$KSNS" ]; then
    echo "SKIP: ksn バイナリがない ($KSNS)" >&2
    exit 0
fi

if [ -d "$WGPU_LIB" ]; then
    export LD_LIBRARY_PATH="$WGPU_LIB${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
# wgpu-native が無ければスキップする (明確なメッセージ付き)。
found=0
IFS=: read -r -a lib_dirs <<<"${LD_LIBRARY_PATH:-}:"
for d in "${lib_dirs[@]}"; do
    if [ -n "$d" ] && [ -f "$d/libwgpu_native.so" ]; then
        found=1
    fi
done
# ldconfig の出力は変数に取ってから照らす (pipefail の下で grep -q が先に終わると ldconfig が SIGPIPE で失敗に見える)。
ld_cache="$(ldconfig -p 2>/dev/null || true)"
if [ "$found" = 0 ] && [[ "$ld_cache" != *libwgpu_native.so* ]]; then
    echo "SKIP: libwgpu_native.so が見つからない ($ROOT/ui/tools/fetch_wgpu.sh で取ってこられる)"
    exit 0
fi

fail=0
n=0
for scene in $SCENES; do
    n=$((n + 1))
    expected="$GOLDEN_DIR/$scene.png"
    if [ ! -f "$expected" ]; then
        echo "ERROR: 金色画像がない: $expected" >&2
        fail=1
        continue
    fi

    # --- (1) ksn run (インタプリタ) ---
    actual="$TMP/run-$scene.png"
    log="$TMP/run-$scene.log"
    if [ "$scene" = "demo" ]; then
        # demo は --headless-frames / --output フラグを受け取る (golden.main と引数形式が異なる)。
        if ! (cd "$ROOT/examples/ui_demo" && "$KSNS" run demo.main -- --headless-frames 6 --output "$actual" >"$log" 2>&1); then
            echo "FAIL: ksn run の demo が終了エラー (log: $log)" >&2
            cat "$log" >&2
            fail=1
            continue
        fi
    else
        if ! (cd "$PKG" && "$KSNS" run golden.main "$scene" "$actual" >"$log" 2>&1); then
            echo "FAIL: ksn run の $scene が終了エラー (log: $log)" >&2
            cat "$log" >&2
            fail=1
            continue
        fi
    fi
    if ! python3 "$ROOT/ui/tools/golden.py" "$actual" "$expected" "$TMP/diff-run-$scene.png" >>"$log" 2>&1; then
        echo "FAIL: ksn run の $scene が金色画像と一致しない (diff: $TMP/diff-run-$scene.png)" >&2
        fail=1
    fi

    # --- (2) ネイティブビルド ---
    bin="$NATIVE_BIN"
    args=("$scene")
    if [ "$scene" = "demo" ]; then
        bin="$DEMO_BIN"
        args=(--headless-frames 6 --output)
    fi
    if [ ! -x "$bin" ]; then
        echo "WARN: $bin がない (そのパッケージで ksn build --release してください); ネイティブ比較をスキップ" >&2
        continue
    fi
    actual="$TMP/native-$scene.png"
    if ! "$bin" -- "${args[@]}" "$actual" >"$log" 2>&1; then
        echo "FAIL: ネイティブの $scene が終了エラー (log: $log)" >&2
        cat "$log" >&2
        fail=1
        continue
    fi
    if ! python3 "$ROOT/ui/tools/golden.py" "$actual" "$expected" "$TMP/diff-native-$scene.png" >>"$log" 2>&1; then
        echo "FAIL: ネイティブの $scene が金色画像と一致しない (diff: $TMP/diff-native-$scene.png)" >&2
        fail=1
    fi

    # 金色画像の更新 (ネイティブ出力を基準にする)
    if [ "${GOLDEN_UPDATE:-0}" = "1" ]; then
        cp "$actual" "$expected"
        echo "UPDATE: $expected をネイティブ出力で更新"
    fi
done

if [ "$fail" = 0 ]; then
    echo "run_golden: 全 $n シーン 一致 (ui/golden/linux-llvmpipe)"
    exit 0
fi
echo "run_golden: 不一致あり" >&2
exit 1
