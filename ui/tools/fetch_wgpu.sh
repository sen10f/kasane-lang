#!/usr/bin/env bash
# ui/tools/fetch_wgpu.sh: std.display が実行時に dlopen する wgpu-native を、ピンした版と SHA-256 でホームの下に取ってくる。
# ksn のビルドには要らない (display_rt.c は見出しを使わない)。描くときに libwgpu_native.so が LD_LIBRARY_PATH か系の探し先にあればよい。
# 置き場: ${KSN_DEPS:-$HOME/ksn-deps}/wgpu-native-<版>/{lib,include}。最後に LD_LIBRARY_PATH に足す行を出す。
set -euo pipefail

WGPU_VER="29.0.1.1"
WGPU_SHA256="95a4d90c071005a98d03eab348beaa6b07e16eb00d1dcdb9f8348f75eb97ec5a"
WGPU_URL="https://github.com/gfx-rs/wgpu-native/releases/download/v${WGPU_VER}/wgpu-linux-x86_64-release.zip"
DEST="${KSN_DEPS:-$HOME/ksn-deps}/wgpu-native-${WGPU_VER}"
ZIP="$DEST.zip"

if [ ! -f "$DEST/lib/libwgpu_native.so" ]; then
    mkdir -p "$(dirname "$DEST")"
    if [ ! -f "$ZIP" ] || [ "$(sha256sum "$ZIP" | cut -d' ' -f1)" != "$WGPU_SHA256" ]; then
        echo "downloading wgpu-native v${WGPU_VER} ..." >&2
        curl -fsSL -o "$ZIP" "$WGPU_URL"
    fi
    actual="$(sha256sum "$ZIP" | cut -d' ' -f1)"
    if [ "$actual" != "$WGPU_SHA256" ]; then
        echo "sha256 mismatch: expected $WGPU_SHA256, got $actual" >&2
        rm -f "$ZIP"
        exit 1
    fi
    rm -rf "$DEST"
    mkdir -p "$DEST"
    unzip -o -q "$ZIP" -d "$DEST"
fi
echo "export LD_LIBRARY_PATH=\"$DEST/lib\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}\""
