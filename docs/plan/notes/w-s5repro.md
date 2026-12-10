# w/s5repro: 段 5 の再現の CI (ksn 自身を 2 つの作業ツリー・2 つの環境で作って一致を見る)

起点 dev a7fd7752。実装と release の 1 回の測定 (下に結果)。取り込み側で CHANGELOG・設計書・台帳へ写す。

## 何をなぜ

1. `stage0/build.rs`: `KSN_BUILD_ID` に混ぜる `CARGO_ENCODED_RUSTFLAGS` から `--remap-path-prefix*` の旗を除いた。remap の値は作業ツリーの絶対パスなので、混ぜると置き場が違うだけで識別子が変わり、識別子を埋め込んだ実行体 (証明書の `build_id`・check_cache の鍵) が 2 つの作業ツリーで必ず違った (前の `repro_check.py ksn` はこのせいで一致しえなかった)。ほかの旗は従来どおり混ぜる。
2. `tests/repro_check.py ksn`: 環境を変えて 2 本作る。A / B で変えるもの = 作業ツリーの絶対パス (深さも: `.../a/src` と `.../deeper/bb/src`)・TZ (UTC / Asia/Tokyo)・LANG/LC_ALL・USER/LOGNAME/HOSTNAME・SOURCE_DATE_EPOCH (固定 / 別の値)・cargo の並列数 (`--jobs` と その 1 少ない値。ビルドの並列の順序)。remap は作業ツリー・CARGO_HOME・~/.rustup。`--target-dir` で 2 本とも同じ CARGO_TARGET_DIR を順に使い (間に `cargo clean --release`、置き場を増やさない)、`--keep` で実行体の写しを残す (不一致の `cmp -l` 用)。出力に両方の SHA-256 を出す。終了コード 0 一致 / 1 不一致 / 2 作れず。
3. `tests/run_tests.py` に段 13 を足した (足すだけ): `repro_check.py pkg examples/demo` (ネイティブを作れない環境は返り値 2 で skip)、環境変数 `KSN_REPRO_KSN=1` のときだけ `repro_check.py ksn` (cargo build 2 回で重い)。
4. CI (`ci.yml` に `repro` ジョブを足した。手動起動のみは従来どおり): ubuntu-24.04 に LLVM 20 を入れ、`repro_check.py ksn --target-dir $RUNNER_TEMP/repro-target --keep ...`。不一致なら実行体を artifact に残す。

## すでに決定的だった元 (コードで確認)

- build.rs: ファイルの走査は `files.sort()`・`headers.sort()` で順序固定。stdlib.bin は相対パス順。ビットコードの C は `current_dir(src)` で相対パスを渡し (source_filename に絶対パスが残らない)、`-ffile-prefix-map` も付く。時刻・乱数・ホスト名は使っていない。`KSN_BUILD_ID` の材料は src・Cargo.toml/lock・rustc -vV・PROFILE 等で、置き場に依らない。
- `env!("CARGO_MANIFEST_DIR")` は試験 (`#[cfg(test)]`) の中だけ。`env!("OUT_DIR")` は include の中だけ (実行体に文字列は残らない)。
- 実行体への絶対パス (依存クレート CARGO_HOME・rustup の std) は remap で消す。`strip = "symbols"` は既存。

## 測った結果

2026-12-10、コミット 8ccb6f65、`python3 tests/repro_check.py ksn --repo . --rev HEAD --target-dir ~/ksn-target/slot3 --rustflags="-C link-arg=-fuse-ld=/usr/lib/llvm-20/bin/ld.lld"` (CARGO_BUILD_JOBS は A=4・B=3、`cargo clean --release` 後の全部作り直しを 2 回): **一致**。
A = B = `452ccf4eaf32a21fb7c588f4fb8971c84aec72c958ca69e9a63c2fac586020c1` (stage0/target 相当の release/ksn、組み込み LLVM 20 + lld、既定 feature)。
補足: (1) 1 回目の実行は RUSTFLAGS 指定が `~/.cargo/config.toml` の `target.*.rustflags` (lld の旗) を置き換えてリンク失敗 → `--rustflags` を足して通した (道具の問題で ksn の非決定ではない)。CI の像では config.toml が無いので不要。(2) build.rs の remap 除外の有無で不一致→一致になることの対照 (除外前に不一致を出す) は測っていない (除外前は識別子が置き場で変わるのがコードから明らか)。(3) A→B で cargo の並列数が違っても一致した。

## 残り・未検証

- 「別のユーザー・別の機械・コンテナ」では未検証 (同じ機械・同じユーザーの HOME で、パス・TZ・LANG・USER の環境変数・SOURCE_DATE_EPOCH・並列数だけ変えた)。rustc・clang・LLVM 20・lld・crt/libc は 2 本で同じ前提 (台帳に書く: 同じ道具のときに限る)。docker/podman はこの機械に無い。
- 依存クレートの再ビルド: `--target-dir` 同一のとき `cargo clean --release` で全部作り直すので、依存の rlib の決定性も含めて測っている。
- 組み込み LLVM の静的ライブラリ (`KSN_LLVM_PREFIX`/llvm-config の libLLVM*.a) は同じものを使うので、LLVM 自体のビルドの決定性は範囲外。`scripts/build_llvm.sh` で作る LLVM の再現は未。
- DDC (多様な二重コンパイル) はしていない。台帳 (guarantees.toml G10 や信頼の土台) に「再現と署名の範囲で信頼する。DDC はしていない」の 1 行を取り込み側で。
- `cargo check --no-default-features` の `--cargo-args` 付きの再現 (LLVM 無し) は測っていない。
- `ksn build --verify-reproducible` は未 (cli.rs。w-s5f8.md の記述どおり)。
- 取り込みで直す文書: 設計_改修計画.md の F8 の行 (再現の CI を済に)、設計_信頼の変換.md 4.4 と 5.6 (e)、known-limitations.md:177 (「ksn 自身の再現の CI は未」を「手動の CI で確かめる。同じ道具のとき」に)、実装計画.d/stage3-audit.md の G10 の行、CHANGELOG。
