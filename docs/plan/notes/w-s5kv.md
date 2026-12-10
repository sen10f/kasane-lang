# w/s5kv: 検算器を別クレートにする (段 5・決定 39)

## 何をなぜ

- 検算器を依存なしの別クレート `ksn-verify` (置き場 `stage0/src/kverify/`、`lib.rs`) にした。`stage0/Cargo.toml` に `[workspace] members = ["src/kverify", "test_support"]` と `ksn-verify = { path = "src/kverify" }` を足した。`Cargo.lock` に 1 行増える (依存 0)。
- クレートの中身: `kir` (KIR の型と文面の読み書き。もと `stage0/src/kir.rs`)・`kir_axioms`・`ptrwidth`・`effects` (葉の表)・検算の部品 (`verify`・`dom`・`arith`・`term`・`depth`・`callgraph`・`lowered`・`memstats`)・`sha256` (下記)。`kir.rs`・`kir_axioms.rs`・`ptrwidth.rs` は `git mv` (履歴が残る)、`kverify/mod.rs` は `lib.rs` に。
- KIR の読み手は別の共有クレートにせず検算器のクレートに置いた。理由: 設計 (信頼の変換 3.3) の「検算器の規模の見積もり」は KIR の定義と文面の読み書きを 1 万行の核に数えており、読み書きを外に出すと検算器が信じる入力の読み手が上限の外に出てしまう。型だけの小クレートに分けても読み書きの信頼は同じ所に残る。
- 境界の保証: `Cargo.toml` に `[dependencies]` が無い (cargo が ksn の内部と外部クレートを引けない)。`lib.rs` の試験 `crate_has_no_dependencies` と `spec/tools/check_all.py` の 7b (依存 0 + `crate::` の頭がクレート内のモジュールだけ + 外部クレート名の不在) と `tests/run_tests.py` の `cargo check -p ksn-verify` (単独ビルド) が固定する。
- ksn 側: `main.rs` の `mod kir; mod kir_axioms; mod kverify; mod effects; mod ptrwidth;` を `pub use ksn_verify::{effects, kir, kir_axioms, kverify, ptrwidth};` に替えた。呼び手の `crate::kir::…` などは変えていない。クレートの `lib.rs` の `pub mod kverify { pub use crate::{arith, …}; }` が旧名前空間 (`crate::kverify::verify::…`) の別名で、`verify.rs`・`term.rs`・`kir.rs` の本文は 1 字も変えていない (w/s5d4 の CONST_FN の免除の削除と衝突しない)。
- `cli.rs` は触っていない。

## 依存を外すために変えたもの (挙動は同じ)

- `effects.rs` の `child_env` (build.rs が sysrt.c から OUT_DIR に作る `CHILD_ENV_*`) を `main.rs` の `mod child_env` へ移し、使い手 2 箇所 (`vm/run.rs`・`process.rs`) を `crate::child_env::…` に。コメントの 3 箇所 (`sysrt.c`・`build.rs`) の名指しも直した (sysrt.c はコメントだけの変更)。
- `kir_axioms::body_hash` の sha2 を自前の `sha256.rs` (FIPS 180-4、約 50 行) に。設計は「ハッシュは検算器の外で取る」だが、`kir_axioms::check` が `verify` から呼ばれる形を変えるのは範囲外なので、まず依存だけ切った。外で取る形への移行は残り。
- `kir.rs` の `scope` 行の serde_json を自前の `json_strings`・`parse_json_strings` (約 90 行) に。
- `pub(crate)` だった `fmt_inst`・`memable`・`operands`・`MEM_TEXT` (`#[cfg(test)]` も外した。ksn の試験が使う)・`kir_axioms::stamp` を `pub` に。
- 照合の試験 `stage0/tests/kverify_parity.rs` (sha256 と scope 行を sha2・serde_json と突き合わせる)。

## 規則の一覧の hash を変えないための置き場

`spec/rules/kverify.toml` が `stage0/src/kverify/*.rs`、`spec/rules/effects.toml` が `stage0/src/effects.rs` を名指しており、規則の一覧の hash (`ruleset`) が lock に入る。ファイルの場所を `stage0/kverify/` に動かすとその文面が変わり、全パッケージの lock の作り直しになる。そこでクレートを `stage0/src/kverify/` に置き (`[lib] path = "lib.rs"`)、`effects.rs` は動かさず `#[path = "../effects.rs"] pub mod effects;` で取り込んだ。`stage0/kverify/` に動かしたければ、toml の file・source の文面を直して `ksn lock --upgrade` を各 lock に回す (段 4c4 の取り込みと同じ手順)。

## 行数 (`python3 tests/kverify_lines.py`)

試験を除く物理行 (最初の `#[cfg(test)]` より前) で合計 6,360 行 (空行・コメントを除くと 5,414)。上限 1 万行に収まる。内訳: kir 3,387・verify 1,023・arith 580・effects 363・term 219・dom 164・kir_axioms 150・memstats 124・callgraph 91・depth 82・lowered 64・sha256 46・ptrwidth 39・lib 28。移した後でも s5d4 のぶんは verify.rs が減るだけ。

## 構成の変更

- `tests/run_tests.py`: `cargo check --release -p ksn-verify` と `tests/kverify_lines.py` の段を足した (走らせていない)。
- `tests/par_test.py`: `--test` で絞らないとき `-p kasane-lang -p ksn-verify` を渡し、ksn-verify の単体試験 (75 本、バイナリ名 `ksn_verify`) も回す。`--test` で絞ると ksn の統合試験だけ。
- `spec/tools/check_all.py`: 7b を上記に置き換え、`kverify/mod.rs` を `lib.rs` に、モジュール一覧から kir・kir_axioms・ptrwidth・sha256・effects を除いた。
- `stage0/tests/size_of_parity.rs` のコメントの path。
- 変えていない: `build.rs` (`src/` 全体を hash するので新クレートも入る)・features・CI・setup.sh・cloud-setup.sh・release.sh・repro_check.py (どれも `cd stage0 && cargo build --release [--locked]` で root だけ作る。`Cargo.lock` はコミットした)。F8 の verify-bin・provenance は `src/` のパスを個別に名指さない。

## 文書の文面 (取り込み側が書く)

- 設計_信頼の変換 3.3「作り方」: 「依存なしの Rust の別クレートにする」→ 済 (`ksn-verify`、`stage0/src/kverify/`)。sha2・serde_json への依存を切った。ハッシュを外で取る形は未。
- stage3-audit.md の kverify の項: 閉包の許可表の試験は `lib.rs` の `crate_has_no_dependencies` と check_all.py の 7b に替わった。行数は 6,360 行 (物理) / 5,414 行 (コード)。
- 実装計画・CHANGELOG: 段 5 の「検算器を別クレートに」を済にする。終わりの条件「検算器が別クレートで、行数が決定 39 の上限に収まる」の確かめは `tests/kverify_lines.py`。
- `docs/checker-rule-map.md`・設計文書の `kir.rs:…` の行番号の参照は `stage0/src/kverify/kir.rs` に読み替え。

## 未検証

- 動かしたのは: `cargo check --profile dev-fast` の既定・`--features test-hooks`・`--no-default-features --bins`、`cargo check --tests`、`-p ksn-verify` の単体 75 本 (通る)、`--test kverify_parity` 3 本 (通る)、`--test kverify_lowered`・`--bin ksn kir_exec` (通る)、`spec/tools/check_all.py` (通る)、`tests/kverify_lines.py`。
- `--test certificate` は 8 本落ちる。原因は検査器の `u64 has no method wrapping_mul` (E1108) で、この変更の前から (stdlib に wrapping_* が無い dev の状態の試験) のはず。この枝の前の状態では走らせていない。
- 走らせていない: `tests/run_tests.py` 全体 (足した 2 段を含む)・`--release` ビルド・LLVM 組み込みのネイティブ比較・`tests/par_test.py` の新しい `-p` の組 (`--no-run` の列挙だけ確かめた)・`cloud-setup.sh` の `cargo fetch --locked`・F8 の再現ビルド。
- `--no-default-features` の `-p` の組 (`par_test.py --no-llvm` で `-p kasane-lang -p ksn-verify --no-default-features`) は未確認。
