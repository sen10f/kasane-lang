# ui

Kasane の UI の枠組み (実験的。Edition 1 の範囲外)。

- `kasane/`: 枠組みの本体 (パッケージ `ui` と `event`・`layout`・`tree`)。安全な Kasane だけで書かれ、`[unsafe]`・`[native]` を持たない。窓・事象・IME・クリップボード・GPU・文字の成形とラスタは標準ライブラリの `std.display` を呼ぶ。
- `kasane/golden/`: 金色画像の 5 シーン (rect・round_border・clip・text・alpha) を描くパッケージ。`kasane/smoke/` は GPU と文字の道をひととおり通す小さな確かめ。
- `golden/linux-llvmpipe/`: 金色画像 (llvmpipe/lavapipe で描いたもの)。
- `tools/`: `run_golden.sh` (金色画像の照合。VM とネイティブ)、`golden.py` (PNG の比較)、`fetch_wgpu.sh` (wgpu-native の取得)。

## 描くのに要るもの

`std.display` の C の橋 (stage0/src/display_rt.c) は ksn に埋め込まれ、外部ライブラリを初めて要るときに系の名前で dlopen する。ksn のビルドにはどれも要らない。無いものがあると、作る関数が `Err(Unavailable)` か 0 を返す (panic はしない)。Linux x86_64 だけ。

| ライブラリ | 使う所 | 入れ方 |
|---|---|---|
| libwgpu_native.so | GPU (`std.display.Gpu`) | `bash ui/tools/fetch_wgpu.sh` がピンした v29.0.1.1 を SHA-256 で確かめて `~/ksn-deps/wgpu-native-29.0.1.1/` に置き、`LD_LIBRARY_PATH` に足す行を出す。Vulkan の実装 (GPU のドライバか lavapipe) も要る |
| libfreetype.so.6・libharfbuzz.so.0 | 文字の成形とラスタ | 配布物のパッケージ (Debian・Ubuntu は libfreetype6・libharfbuzz0b) |
| libSDL3.so.0 | 窓・事象・IME・クリップボード | 配布物のパッケージか SDL3 のソースから |

金色画像の text は `/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc` (Debian・Ubuntu の fonts-noto-cjk) を使う。

```bash
eval "$(bash ui/tools/fetch_wgpu.sh)"
(cd ui/kasane/golden && ksn build --release)
(cd examples/ui_demo && ksn build --release)
bash ui/tools/run_golden.sh
```
