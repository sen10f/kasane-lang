# bench: LLM ベンチ

LLM が Kasane を書けるかを測る。`run_bench.py` が OpenAI 互換 API (`/v1/chat/completions`) でモデルに課題 (`tasks.py`, `tasks_hard.py`) を解かせ、`ksn check` と評価側が追記した `ksn test` で採点する。失敗したら診断を返して `--repairs` 回まで書き直させる。

`results/`・`agent_prompts*`・`*.log`・`work/` は gitignore 済み。ハーネス自体のテストは `python -I bench/test_harness.py` (外部に接続しない)。

## 実行

ローカル (LM Studio など。鍵なし。既定は `http://127.0.0.1:1234` と `gemma-4-12b-it`):

```
cd stage0 && cargo build --release && cd ..
python bench/run_bench.py --docs full --repairs 3
```

NVIDIA NIM (モデルは NVIDIA 側で動く。クラウド開発環境でもローカルでも同じ):

```
export NVIDIA_API_KEY=...   # クラウドならシークレットの環境変数として登録する
python bench/run_bench.py --provider nim
```

`--provider nim` は、ベース `https://integrate.api.nvidia.com`、モデル `nvidia/nemotron-3.5-lightning-30b-a3b`、鍵の環境変数 `NVIDIA_API_KEY`、並列数 2 を既定にする。個別に上書きできる。

| オプション | 意味 |
| --- | --- |
| `--provider {local,nim}` | 既定値の組。省略は `local` |
| `--base URL` / `--model NAME` | ベース URL とモデルの上書き |
| `--api-key-env NAME` | 鍵を読む環境変数の名前。指定すると `Authorization: Bearer <鍵>` を送る |
| `--jobs N` | 課題の並列数 (`local` 1、`nim` 2) |
| `--max-attempts N` | 1 リクエストの最大試行回数 (初回 + リトライ、既定 6) |
| `--retry-base SEC` | バックオフの基準秒 (既定 2) |
| `--out-dir DIR` | 結果の出力先 (既定 `bench/results`) |
| `--docs`, `--repairs`, `--max-tokens`, `--timeout`, `--tag` | 従来どおり |
| `--tasks ID,...` | 回す課題。省略すると雛形 (`fixture/`) の無い課題すべて (E1 の比べ合わせの 26 課題)。雛形のある FFI の課題 `ffi_tags` は名指ししたときだけ回す |
| `--split {tune,heldout}` | 課題の分け (task.json の `split`)。`heldout` は判定用の課題 (opt_in でも回る)、`tune` は調整用 (既定の 26 題)。`--tasks` が先 |
| `--no-tools` | モデルの答案に `ksn fmt` / `ksn fix` を当てずに採点する (道具の効き目の比較用)。既定では当てる。fmt が構文の誤りで失敗したときは、先に fix を当ててからもう一度 fmt する |
| `--large` | `bench/tasks_large` の大規模課題を対象にする。`verify_reference.py` / `run_bench.py` で指定。既定は `bench/tasks` |

## API キーの扱い

- キーは必ず環境変数で渡す (クラウドではシークレット)。コマンドライン引数・ファイル・リポジトリに書かない。コミットしない。
- ハーネスはキーを標準出力・結果 JSON・ログ・エラーメッセージのどこにも出さない。結果に残るのは環境変数の名前だけ。HTTP エラーはステータスコードだけを報告する。
- `--api-key-env` / `nim` で指定した環境変数が未設定なら、API を呼ぶ前に停止する。

## リトライ

HTTP 429・500・502・503・504、接続エラー、タイムアウト、壊れた応答をリトライする。待ち時間は `--retry-base * 2^n` (上限 60 秒) に 0.5〜1.0 倍のジッタを掛けたもの。`Retry-After` ヘッダ (秒数または HTTP 日付) があればそれを優先する (上限 120 秒)。それ以外の 4xx (401 など) はリトライしない。1 リクエストの試行は最大 `--max-attempts` 回で、尽きたら API エラーとして扱う。

## `--large`: 大規模課題を対象にする

`--large` を指定すると、通常の `bench/tasks/*` の代わりに `bench/tasks_large/*` (レベル `large` の 5 課題: discount, expr, inventory, table, vending) を対象にする。`python3 -I bench/verify_reference.py --large` で全件 pass を確かめ、`python bench/run_bench.py --large` でベンチを実行する。既定動作は変更しない。

## `--lang rust`: Rust の基準線

`--lang rust` は同じ課題を Rust で解かせる (E1 の基準線)。対象は `bench/tasks/<id>/rust/` のある課題 (今は basic・hard の 27 本で、E1 の課題すべてと FFI の課題 `ffi_tags`。回帰用だけの課題には無い。`ffi_tags` は Kasane と同じく名指ししたときだけ回し、依存 cmix の代わりの `mod cmix` を `rust/tests.rs` に置く)。`rust/decl.rs` は宣言を Rust の型に写したもの (課題文の spec はそのまま渡し、Kasane の名前は Rust のものに読み替えるよう前置きで言う)、`rust/tests.rs` は `mod bench_tests` の試験、`rust/reference.rs` は参照解。採点は答案に試験を足して `rustc --edition 2021 --test` で組み立てて走らせ、組み立てが通らなければ `check`、試験が落ちれば `test` の段にする。fmt / fix は当てないので正規形は記録しない (`canonical` は null)。`--repairs`・pass@1 / pass@n の数え方・結果の JSON は Kasane と同じで、JSON に `lang` が入り、ファイル名に `rust` の札が付く。`--docs` は効かず、`--large` とは組まない。

rustc は `KSN_BENCH_RUSTC` (既定 `rustc`) で、rustc と試験の実行体の前に付ける包みは `KSN_BENCH_RUST_EXEC` で差し替える。Windows の Python から WSL の rustc を呼ぶときは、`wsl.exe -d Ubuntu-24.04 --cd "%CD%" --exec %*` の 1 行の .cmd を `KSN_BENCH_RUST_EXEC` に、`KSN_BENCH_RUSTC` に WSL 側の rustc の絶対パス (`--exec` はシェルの PATH を読まない) を渡す。参照解が全部通ることは `python3 -I bench/verify_rust_reference.py` で確かめる。

## 整形の扱い

モデルのコードは、採点の前に `ksn fmt` を通す (人がエディタで保存するのと同じ。定義の並びや空白を LLM が正規形に打つ必要はない)。整形の前後でファイルが変わらなければ `canonical: true` (1 回目から正規形)、変わったら `false`、構文の誤りで `fmt` が失敗したら `false` (その出力は `check` の段の失敗として返す)。集計の `first_canonical` / `first_answers` は、1 回目がコードブロックだった答案のうち正規形だった数と、その総数 (表示の「1回目の答案が正規形」)。
2026-11-20 から、`ksn fmt` の後に `ksn fix` (効果の宣言の書き足し・冗長な注釈・`get` から `get_str` などの機械的な直し) も当て、もう一度 `ksn fmt` してから検査する (利用者の決定。Kasane は道具が直せるものを道具に任せる考え方)。記録の「1 回目の答案が正規形」は、fmt と fix の前後でファイルが変わらなかった数。段 1b の C2b (2026-12-08) から、`ksn fix` は効果と panics を広げる直し (E4001・E4002 の宣言の書き足し) を `--weaken` のときだけ当てる。ベンチは `--weaken` を付けないので、広げる直しは答案に当たらない (これが測る対象)。

## 結果の分類

課題ごとの `final`:

- `pass`: どれかの試行がテストに通った。
- `fail`: モデルの失敗 (診断が残る、コードブロックが無い、テスト不合格、`ksn` のタイムアウト)。
- `invalid`: インフラの失敗で結論が出なかった。リトライ後も API がエラー (`api-error`)、または `ksn` がシグナルで落ち続けた (`infra`。同じ呼び出しを 3 回までやり直してから判定)。モデルの失敗には数えない。

集計の `pass_at_1` / `pass_at_n` は `invalid` を除いた課題数 (`valid_tasks`) を分母にする。`invalid` が 1 件でもあれば、実行の最後に `INVALID RUN` を表示して終了コード 3 で終わる。invalid の課題だけ `--tasks` で再実行する。

試行ごとに、所要秒・prompt / completion トークン・推論トークン (API が返す場合)・リトライ回数を記録し、集計にも合計 (`retries`, `prompt_tokens`, `completion_tokens`, `reasoning_tokens`) が入る。

## 推論モデル

`reasoning_content` / `reasoning` フィールドと、本文中の `<think>...</think>` (閉じ忘れ・開始タグ無しも) は推論として分け、コードブロックの抽出は最終回答だけから行う。推論トークン数は `usage.completion_tokens_details.reasoning_tokens` から記録する。推論で `--max-tokens` を使い切ると最終回答が空になり `no-code` になるので、そのときは `--max-tokens` を上げる。

## ローカル機の注意

開発機の CPU コアの 1 つが不安定で、負荷時に無関係なプロセスが segfault することがある (`docs/plan/実装計画.md` 7 章)。回避として、不安定なコアを避けて実行する:

```
taskset -c 0-9,12-31 python bench/run_bench.py --provider nim
```

それでも `ksn` が落ちた場合は `infra` / `invalid` として分類されるので、モデルの成績には混ざらない。

## その他のスクリプト

- `eval_files.py`, `verify_reference.py`: 保存済みの解・参照解の採点。
- `run_selfdriven.py`: `claude -p` に `ksn` を回させる自走型。OpenAI 互換 API は使わないので、上のオプションは関係ない。
- `rescore.py`: E1 の 1 回目の答案 (結果の JSON の `attempts[0].code`) を、LLM を呼ばずに今の ksn で段 1b の規則 (`KSN_1B`) の切と入で採点し直す (段 1b の 1bM)。結果は e1_csv.py が読む形の JSON (`rescore`・`ksn_1b` つき) で書き、規則ごとの pass@1 と残る診断の表を出す。使い方は先頭の説明。
- `KSN_1B=<規則,…>` を付けて `run_bench.py` を回すと、チートシートの規則ごとの文 (`run_bench.SHEET_1B`) をその規則の入の文に差し替えて渡し、結果の JSON に `ksn_1b` を残す。付けなければ今のチートシートのまま。

## 調整用 (tune) と判定用 (heldout)

診断を課題に合わせて直しながら同じ課題で測ると過適合する。そこで課題を `task.json` の `split` で分ける。

- `tune` (調整用): 診断・文書を直すのに見てよい課題。既定の 26 題と、印の無い課題はすべてこちら (付け忘れが判定用に紛れない向き)。
- `heldout` (判定用): 診断の調整に使わない課題。`opt_in` にして既定の分母 26 題を変えない。`python3 bench/run_bench.py --split heldout` で回し、`--lang rust` の基準線も同じ課題で取れる (`rust/` を持つ)。課題の文面は Kasane の診断や仕様に寄せず、Rust 利用者が普通に書ける問題にする。判定用の課題で診断が落ちた原因を見て規則を直したくなったら、その課題を tune に移し (`split` を消す)、新しい判定用の課題で測り直す。

集計は `python3 -I bench/e1_ci.py` (使い方は先頭の説明): `ci` は split ごとの pass@1 と課題を単位にした 2 段ブートストラップの区間、`diff BASE NEW` は課題で対応づけた差の区間と閾値 (5 ポイント) の判定 (悪化 / 閾値内 / 判定不能)、`power` は閾値を判定するのに要る課題数と反復数の表。門の判定は `--split heldout` の列だけで行う。

## 課題の追加

新しい課題は `bench/tasks/<id>/` ディレクトリに置く:

- `task.json`: `{"id", "title", "spec", "decl", "level": "basic" | "hard", "order"}` (任意で `"opt_in": true` と `"split": "tune" | "heldout"`)。
  `order` は `TASKS` 全体での位置 (0 始まり)。`bench/tasks.py` のローダが
  `bench/tasks/*/task.json` を読んで `order` 順に `TASKS` (各辞書のキーは
  `id, title, spec, decl, tests, fixture, opt_in, split` の 8 つ) を組み立てる。
- `tests.ksn`: Kasane の `test` 定義の文字列 (課題があるものだけ)。
- `reference.ksn`: 参照解 (あるものだけ)。`python3 -I bench/verify_reference.py` が、課題のあるものはテストで採点し、回帰用だけのものは `ksn check` の診断 0 件と `ksn fmt --check` を確かめる (フル検証 `tests/run_tests.py` にも入っている)。

- `fixture/`: 評価の一時パッケージの雛形 (あるものだけ)。`run_bench.make_pkg` が丸ごと写し、中の `bench/` を根のパッケージにして
  答案を `bench/src/bench.ksn` に書く。隣に依存のパッケージを置ける。雛形のある課題は `run_bench.py` の既定の課題に入らない
  (`--tasks` で名指しする。E1 の比べ合わせの分母を変えないため)。

FFI の課題 `ffi_tags` の雛形は、`[trusted]` の依存 `fixture/cmix/` (C の `native/cmix.c` を `[native] dynamic` で引き、
`cmix.tag` で包む) と、それを使う根 `fixture/bench/` (`[trusted]` と `kasane.lock`) である。C には鍵の定数を隠した変換を置くので、
答案は std で書き直せず cmix.tag を呼ぶしかない。共有ライブラリ `native/libcmix.so` は `cmix/build.sh` で作る (Linux では
`make_pkg` が評価の前に回す。Windows の Python から WSL の ksn で測るときは先に WSL で回す)。dynamic なので lock と
`[trusted]` の hash には入らない。cmix の `kasane.toml`・`src/`・`[native]` を変えたら、根の lock と `[trusted]` を作り直す
(bench の雛形に限り、利用者の承認 Q7 により AI が書いてよい。作り直したら差分を CHANGELOG に書く):

```
sh bench/tasks/ffi_tags/fixture/cmix/build.sh
cd bench/tasks/ffi_tags/fixture/bench
# kasane.toml の [trusted] の行を承認待ちの `cmix = { link = {}, native = {}, unsafe = {} }` に戻してから
rm -f kasane.lock && ksn update
ksn lock --diff                    # 面を見て、最後の行のトークンを使う
ksn lock --accept cmix@<トークン>  # [trusted] の hash と lock を書く
ksn check && rm -rf target
python3 -I bench/verify_reference.py ffi_tags && python3 -I bench/vm_reference.py ffi_tags
```

G4 が有効な機械 (`/etc/ksn/policy.toml` の `approvals = "root"`) では、この `[trusted]` に人の承認の記録が無いので
`ffi_tags` は check で止まる (docs/known-limitations.md)。

回帰用だけの課題 (テストも無く、回帰検査だけの参照解)は
`{"id", "title", "level": "reference-only"}` の `task.json` と `reference.ksn` のみ。
`bench/tasks.py` は回帰用 id の一覧 `REFERENCE_ONLY` も出す。

## 静かなマシンでの計測 (`bench/quiet_run.py`)

他の作業で CPU が詰まっているときの数字は使えない。`python3 bench/quiet_run.py` は、1 分の負荷平均が閾値 (`--load`、既定 4) 未満の状態が
`--quiet-min` 分 (既定 2) 続くまで待ち、`--give-up-hours` (既定 6) で諦める (終了コード 3)。静かになったら xlang の計算ベンチ
(Kasane / Rust / C clang / Go (あれば) / Node) と `perf/` の Kasane の課題を、各 `--runs` 回 (既定 7) の最小値で測り、
`bench/results/quiet_<日付>.md|json` に uptime・ksn の commit・CPU 機種つきで書く (測定中に負荷が閾値の 2 倍を超えた行には `~`)。
前提: `cargo build --release` 済み (`--ksn` で別のバイナリも可)。例: `python3 bench/quiet_run.py --only nbody,vecsum --no-wait`。
`bench/results/` は gitignore 済み。

## 属性の差分試験 (`tests/attr_diff.py`)

`kir_llvm.rs` が LLVM に渡す最適化の約束 (`noalias` `readonly` `nonnull` `dereferenceable` `memory(..)` `nounwind` `alwaysinline` `align`>1) を
`KSN_LLVM_NO_ATTRS=1` で全部外せる (debug か feature `test-hooks` のビルドだけ。配布の release では効かない)。
`python3 tests/attr_diff.py --ksn <test-hooks 付きの ksn> [--fast]` は同じプログラムを release で 2 回ビルドして標準出力と終了コードを比べる。
差があれば約束が誤っている。`--fast` は数百本で 3 分以内 (`run_tests.py` に入っている)。

結果の JSON (`bench/results/`、追跡の外) は `python3 bench/e1_csv.py [札の前置き]` で 1 回 1 行の `bench/e1.csv` (追跡する) にまとめる。E1 の前後比較の数はこの列 (`pass1`・`pass4`・`canon1`・`diag_per_task` など) で数える。
