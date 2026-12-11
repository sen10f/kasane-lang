日本語 | [English](README.en.md)

# Kasane (`ksn`)

Kasane は、弱いLLMがまともにコーディングできる事を目指した実験的なシステム言語とその処理系です。
Rustの構文をベースにKokaからエフェクトシステムとAdaから型システムをパクってきています。

基本的に書き方が 1 通りで、診断が直し方まで示し、`ksn fix` / `ksn fmt` が機械的に直すので、LLM が書いて機械が検証する使い方が主です。

ぶっちゃけ人間がまともに書くことを想定していないのでありえないぐらい冗長で読みにくいです。

処理系は Rust 製で、LLVM と lld を組み込んだ単体の `ksn` が Linux (x86_64・aarch64)・Windows・WASM（実験的）のネイティブを作ります。ソースの拡張子は `.ksn`、人がコメントを書く形式は `.ksnr` (Rust の部分集合の入力言語。`.ksnh` は非推奨で、`.ksnr` を配る版の次の版で廃止する) です。

これは将来的なライブラリ、パッケージ検証性を重視した形で、LLMが生成したモジュールに意図しない実装が入るのを防いだり、第三者によるマルウェア混入を防ぐための措置です。
原則として`.ksn`のみをパッケージとして配布できます。

最初のアルファ版は `0.1.0-alpha.1` として配布しています。

## 必要な環境

アルファ版をソースからビルドして使う場合、次の環境が必要です。

| 項目 | 内容 |
| --- | --- |
| ホスト OS | Linux（x86_64） |
| Rust | Cargo と Rust 2021 edition 対応ツールチェーン |
| C・C++ ビルド道具 | `clang`（または `gcc`）、`c++`、`ar` |
| LLVM | 既定の組み込み LLVM ビルド用に LLVM 20 の開発ファイル、zlib、zstd の開発ファイル |
| Python | 3.10 以上（仕様検証と統合試験用） |
| Git | ソースの取得と、`git` 型の依存パッケージ用 |

`ksn build --release` で作った実行体は、起動時に Landlock ABI 4 を要るので Linux 6.7 以降でだけ動きます (満たさないと終了コード 101 で止まり、Debian 12・Ubuntu 22.04 では起動しません。`ksn` 本体はそれらでも動きます)。

macOS でのホスト実行は未対応です。Windows バイナリは Linux からクロスコンパイルできますが、Windows 上のホスト開発環境も未対応です。詳細は [既知の制限](docs/known-limitations.md) を参照してください。

## 導入

### ビルド済みバイナリ

配布用のビルド済みバイナリは GitHub の Release から `ksn-<版>-x86_64-linux-gnu.tar.gz` を取得します（ALPHA.md「3. 導入」）。標準ライブラリは実行体に埋め込まれており、`stdlib/` ディレクトリは同梱しません。

### ソースからビルド

```bash
git clone https://github.com/sen10f/kasane-lang.git
cd kasane-lang
bash scripts/setup.sh
```

`scripts/setup.sh` は必要な道具を確認し、`stage0/target/release/ksn` をビルドして、`examples/demo` の動作確認まで行います。LLVM 20 の開発ファイルと zlib・zstd の開発ファイルも入っていないと、既定の組み込み LLVM 付きビルドは失敗します。ベンチ用の API キーを使う場合だけ、先に `.env.example` を `.env` へコピーして `NVIDIA_API_KEY` を設定してください。

## クイックスタート

ビルドした `ksn` を PATH へ追加します。すべての `ksn` コマンドは、`kasane.toml` があるパッケージ直下で実行します。

```bash
export PATH="$PWD/stage0/target/release:$PATH"
cd docs/tutorial/1
ksn --version
ksn fmt
ksn check
ksn run
```

`ksn fmt` はソースを Kasane の正規形へ整え、`ksn check` は診断を検査します。診断がなければ `ksn check` は何も表示しません。最後の `ksn run` は次の出力を表示します。

```text
こんにちは、Kasane!
```

3つの実行例と詳しい説明は [チュートリアル](docs/tutorial.md) にあります。

## 主なコマンド

| コマンド | 内容 |
| --- | --- |
| `new` / `check` / `fix` | パッケージの作成、型・借用・効果などの検査、自動修正 |
| `fmt` / `fmt --check` | 正規形への整形、整形済みかの検査 |
| `run` / `test` / `test --both` | 実行とテスト（既定は VM。`--engine=tree` で木走査）、LLVM のネイティブとの結果比較 |
| `build` | LLVM によるネイティブ実行ファイルの作成 |
| `debug` / `dap` | VM の上のデバッガ、Debug Adapter Protocol サーバ（`--engine=tree` で木走査版） |
| `lsp` | Language Server Protocol サーバ |
| `doc` / `index` / `context` / `explain` | API 文書、索引、定義の文脈、診断の説明 |
| `refs` / `rename` | 参照の列挙、定義と参照の改名 |
| `get` / `sig` / `update` / `vendor` / `lock` | 依存パッケージとロックファイルの管理 |

## エディタ対応

一応公式の VS Code 拡張が `editors/vscode/` にあります。`editors/vscode/` で

```sh
npm install && npm run compile
```

とすると `.vsix` が作れるので、VS Code の「拡張機能: VSIX からインストール...」からインストールします（`ksn` 実行ファイルは `PATH` に通すか、設定 `kasane.ksnPath` でパスを指定します）。`.ksn` / `.ksnr` の構文強調と、`ksn lsp` による診断・補完・ホバー・定義・参照・リネーム・整形・クイックフィックス、保存時の整形を利用できます。

他のエディタでは、処理系に組み込まれた LSP と DAP を、LSP 対応クライアントまたは DAP 対応クライアントから利用できます。

- `ksn lsp` は標準入出力で LSP を話します。診断、ホバー、定義、参照、リネーム、整形、シンボル、クイックフィックスに対応します。
- `ksn dap` は標準入出力で DAP を話します。VM の上のソースレベルデバッグとして、ブレークポイント、ステップ実行、呼び出し履歴、局所変数に対応します。ネイティブ機械語の DWARF デバッグではありません。

エディタ側の具体的な接続手順は、利用するクライアントの文書に従ってください。

## 文書

- [チュートリアル](docs/tutorial.md)
- [既知の制限](docs/known-limitations.md)
- [変更履歴](CHANGELOG.md)
- [実装計画](docs/plan/実装計画.md)
- [チートシート](チートシート.md)

## 開発時の検証

```bash
python3 tests/run_tests.py
```

このコマンドは、仕様の機械検証、参照解、Rust のテスト、ビルド、ホットリロード、キャッシュの動作をまとめて検証します。

## ライセンス

MIT License ([LICENSE-MIT](LICENSE-MIT)) と Apache License 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) の併用です。使う人がどちらかを選べます。

とくに断りが無い限り、このリポジトリへの寄稿は、同じく MIT と Apache-2.0 の併用で提供されたものとみなします。
