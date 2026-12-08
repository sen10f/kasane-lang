# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 概要

Kasane (`ksn`) は「弱い LLM がまともにコーディングできる」ことを狙った実験的なシステム言語とその処理系。Rust の構文に Koka 風のエフェクトと Ada 風の型システムを載せている。書き方は原則 1 通り (`docs/design/設計_書き方は1通り.md`)、診断は直し方まで示し、`ksn fix` / `ksn fmt` が機械的に直す。ソースは `.ksn`、人がコメントを書く形式は `.ksnr` (Rust の部分集合の入力言語。配布できるのは `.ksn` だけ。`.ksnh` は非推奨で、リポジトリには無い)。版は `0.1.0-alpha.1`。

文書・コメント・コミットメッセージはすべて日本語 (英語版は `README.en.md`・`ALPHA.en.md`・`docs/en/`)。コミットメッセージは「何をなぜ直したか」を 1 段落で書く既存の形に合わせる。

## ビルドと試験

ホスト開発環境は Linux x86_64 だけが対象 (Windows・macOS のホスト開発は未対応。Windows バイナリは Linux からのクロスコンパイル)。既定のビルドは LLVM 20 と lld を組み込むので、LLVM 20 の開発ファイルと zlib・zstd の開発ファイルが要る。

```bash
bash scripts/setup.sh                      # 道具の確認 + ビルド + examples/demo の確認
cd stage0 && cargo build --release         # stage0/target/release/ksn
cd stage0 && cargo check --release --no-default-features --bins   # 組み込み LLVM なし (これも通す必要がある)
```

- フル検証 (CI と同じ。push 前の統合の確かめはこれ。CI は手動起動のみ): `python3 tests/run_tests.py`
- cargo の試験は `cargo test` ではなく並列ランナーで回す: `python3 tests/par_test.py [--tier fast|slow|full] [--jobs N]`。遅いバイナリの一覧は `tests/slow_tests.txt`。
- 単体の試験バイナリ・試験: `cd stage0 && cargo test --release --test <ファイル名> <試験名>` (例: `--test check_borrow`)。
- `interp_parity`・`kir_check_roots` は隠しの切り替えが要る: `cargo test --release --features test-hooks --test interp_parity`。
- 試験は `env!("CARGO_BIN_EXE_ksn")` の実バイナリを起動する (`stage0/tests/common/mod.rs`)。一時ディレクトリを残すには `KSN_KEEP_TMP=1`。試験用の `.ksn` 入力は `stage0/tests/data/` (`linear_ok/`・`unsound/` など)。
- その他の検証スクリプト (どれも `run_tests.py` から呼ばれる): `spec/tools/check_all.py` (文法・仕様の機械検証)、`bench/verify_reference.py` (LLM ベンチ参照解が今の検査器で通るか)、`tests/doc_examples.py` (文書中の ksn ブロック)、`tests/native_ratio.py` (ネイティブに下ろせた割合。下限は `native_ratio_floor.json`)、`tests/attr_diff.py --fast`、`tests/engine_compare.py` (VM と LLVM の一致)。
- `ksn` のコマンドは `kasane.toml` のあるパッケージ直下で実行する: `ksn fmt` / `ksn check` / `ksn run` / `ksn test` / `ksn test --both` (VM とネイティブの結果比較) / `ksn build [--release] [--target ...]`。`apps/`・`ui/`・`selfhost/`・`examples/` 下のパッケージも `check`・`fmt --check` (ui は `test --both` も) がフル検証に含まれるので、言語や標準ライブラリを変えたらそれらも壊れていないか見る。

## アーキテクチャ

処理系は単一の Rust クレート `stage0/` (バイナリ `ksn`)。モジュールはほぼ平らに `stage0/src/` に並ぶ。

- **フロントエンド**: `lexer.rs` → `parser.rs` (構文木 `V`、文法は `spec/grammar.ebnf`) → `resolve.rs` → `types.rs` / `infer.rs` (型検査) → `tast.rs` + `tast_rules/` (型付き木の上の規則: 借用・移動・効果・ライフタイム・網羅性・unsafe など) と `borrowck.rs`。入口は `check.rs`、増分検査とキャッシュは `check_cache.rs`。診断の符号 (E****) と説明は `explain.rs`、自動修正は `fixes.rs` / `surface_fix.rs` / `rustisms.rs`、整形は `fmt*.rs` / `canon.rs` / `spacing.rs`。規則と実装の対応は `docs/checker-rule-map.md`。
- **中間表現 KIR**: 型付き・単相化済み・SSA。定義は `kir.rs`、ソースからの下ろしは `kir_lower.rs` と機能ごとの `kir_lower_*.rs` (単相化 `_mono`、dyn `_dyn`、スレッド `_thread`、async `_task` など)。最適化 `kir_opt.rs`、KIR 上の借用検査 `kir_borrowck.rs`、suspend の状態機械変換 `kir_suspend.rs`、参照実行器 `kir_exec.rs`。設計は `docs/design/設計_KIR.md`。
- **実行系**: `ksn run` / `ksn test` の既定は KIR バイトコード VM (`vm/`、ホットリロードは `vm/reload.rs`)。`ksn build` は LLVM (`kir_llvm.rs`、組み込み LLVM は `embed_llvm.rs`、リンクは `native/lld.rs`)。C ランタイムは `kir_rt.c` / `sysrt.c`、wasm は `wasm/`。木走査インタプリタ (`interp.rs` / `natives.rs` / `value.rs`、`--engine=tree`) は廃止予定で、VM へ一本化中 (`docs/design/設計_VM一本化.md`)。下ろせない形は理由を出してバンドルへ退避するか、`--release` では E9040 で止まる。どの機能がどの実行系で動くかは `docs/engine-matrix.md`。
- **ツール**: CLI の振り分けは `cli.rs` (ヘルプ `cli_help.rs`)、LSP `lsp.rs` + `lsp/`、デバッガ/DAP `debug.rs`、依存とロック `project.rs` / `deps_resolve.rs` / `registry.rs` / `lockapi.rs` / `semver.rs`、FFI と bindgen `ffi*.rs` / `bindgen*.rs`。
- **標準ライブラリ**: `spec/stdlib/{core,alloc,std}` に Kasane で書かれ、`build.rs` が実行体に埋め込む (配布物に `stdlib/` は無い)。`Vec` / `String` などは `alloc.raw.Buf` の上の Kasane 版に下ろす (`docs/design/設計_stdlib_kasane.md`)。
- **その他のディレクトリ**: `selfhost/` は Kasane で書いた Kasane の各段の予行 (`stage0/src` には依存しない別パッケージ群)、`ui/` は UI の枠組み (Kasane 部 `ui/kasane`、C 部 `ui/native`、画像の照合 `ui/tools/golden.py`)、`bench/` は LLM に書かせるベンチ (API キーは `.env` の `NVIDIA_API_KEY`、無くても `test_harness.py` はモックで動く)、`perf/` は性能計測、`tools/fuzz` はファジング、`editors/vscode` は VS Code 拡張。

## 計画と既知の制限

作業の前提になる計画・決定は `docs/plan/実装計画.md` とその分冊 `docs/plan/実装計画.d/`、設計メモは `docs/design/`。既知の制限は `docs/known-limitations.md` と `ALPHA.md`、変更は `CHANGELOG.md` (実装計画の番号ごとに新しい順) に記録する。挙動を変えたらこれらと日英の文書の整合も取る。

## 開発速度・運用ルール

実装・検証の待ち時間とレート制限消費を抑えるため、以下を既定の運用とする。

### 3 段階の検証ゲート

- **Tier 0 (編集ごと / 5〜15 秒)**: `python3 tests/par_test.py --profile dev-fast --test <関連試験>` (増分ビルド約 3 秒、`opt-level = 1` + `lld` + LLVM 20 込みでネイティブ比較試験もそのまま通る)。LLVM 無しの確認は `--no-llvm` を付ける。
- **Tier 1 (機能単位 / 1〜3 分)**: `python3 tests/par_test.py --tier fast --profile dev-fast`。
- **Tier 2 (マージ・push 前 1 回のみ)**: `python3 tests/run_tests.py` (`--release` + LLVM 20 組み込み) と 3 観点からの反証レビュー。項目ごとのフル検証や項目ごとの反証レビューは行わず、ブランチ / 段の区切りに 1 回へまとめる。

### エージェント運用

- **WSL ネイティブ上で実行**: リポジトリとビルドは Linux ext4 (`~/kasane`) 上で直接実行し、`/mnt/c` 経由の大量 I/O を避ける。
- **ビジーポーリング禁止**: `sleep` / `until grep` / `while` ループや `timeout tail -f` で完了待ちをしない。同期実行するか、バックグラウンド完了通知を待つ。
- **専用ツール優先**: ファイル検索・閲覧は `Bash` の `grep`/`sed`/`cat` ではなく `Grep` / `Read` / `Glob` を使う。
- **並列ブランチ上限**: 同時並行ブランチは最大 2 本まで。ホットファイル (`stage0/src/cli.rs`・`CHANGELOG.md`・`docs/design/`・`kasane.lock`) の同時編集を避け、`CHANGELOG.md` と設計書の更新はマージ前の仕上げ 1 回に集約する。
- **サブエージェントのモデル使い分け**: 探索・調査・文書整合チェックは `haiku` または `sonnet`、通常の実装・テスト修正・レビューは `sonnet` を既定とし、`opus` は難所の仕様設計・型/借用/証明の健全性監査・最終統合判断に絞る。
- **LLM ベンチの非同期化**: `1bM`/`2aM` の LLM 測定は実装クリティカルパスをブロックさせない。日常の回帰確認は `nemotron` 単体で別枠実行し、応答の遅いモデルは最終判定時のみ回す。
- **セッションの区切り**: 1 マイルストーン (または compaction 2〜3 回) を目安に新しいセッションへ切り替え、進捗は `docs/plan/` に残す。
