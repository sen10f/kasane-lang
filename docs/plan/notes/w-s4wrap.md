# w-s4wrap: 決定 29 の実装 (Wrapping<T>・Saturating<T>)

状態: 実装の途中で止めた。検証 (試験・check_all・doc_examples など) は未実施 (利用者の指示で取り込み側が後でまとめて行う)。release の ksn も作っていない。

## 入れたもの (コミット済み)

- 構文: 閉じた組み込みの `core.num.Wrapping<T: core.num.Int>`・`core.num.Saturating<T>` (非公開欄 `value`、`.new(x)` / `.get()` は `core/num.ksn`、`rotate_left/right` は `num.sig` の intrinsic)。シフトの優先順位の段を `& ^ |` と `+ -` の間に足した (`spec/grammar.ebnf` の `shift_expr`、隣り合う `<` `<` / `>` `>` を parser が 1 つの演算子に)。`spacing.rs` はシフトを隙間なしで出す。
- 型検査 (`types::wrap_chk`、`tast_rules/type_eq.rs` と共有): Wrapping は `+ - *`・単項 `-`・`& | ^`・`<< >>` (量は u32)・rotate、Saturating は `+ - *` だけ。素の整数との混ぜ書きは E2088、持たない演算子 (`/ % !`・素の整数や Saturating のシフト) は E2089、取り除いた素の整数の `wrapping_*`・`saturating_*` は E2090。E0044 は `<<=` `>>=` の診断に改めた (canon.toml C5 と explain.rs・rustisms.rs の整合を保つため E0044 の符号は残す)。
- KIR: 元の巻き戻し・打ち止めの演算 (`Mode::Wrap`・`Mode::Sat`)・`Op::Shift`・`Op::Neg` に下ろす (`kir_lower_scalar.rs`、`kir_lower.rs`)。rotate は `(x<<m)|(x>>((BITS-m)&(BITS-1)))`。木走査 (`--engine=tree`) も `interp.rs`・`natives.rs` で対応。
- K12 (kverify): K12 は `panics never` 関数の `Mode::Trap` の Add/Sub/Div/Rem だけを見るので、Wrap・Sat の演算は対象外。`effects_exact.rs::is_int` は Wrapping/Saturating を「溢れで panic しない」型 (`Some(false)`) にした。E9072 は出さない。
- `.ksnr`: 逆写像は元から `core::num::Wrapping::new(x)`。順写像 (ksnr.rs) は `<<` `>>` を通す。`<<=` `>>=` は E0072 のまま。
- `ksn fix` (fixes.rs `wrapping_fix`): E2090 を (1) 連なり `a.wrapping_add(b).wrapping_mul(c)` を 1 つの式 `(Wrapping.new(a) + Wrapping.new(b)) * ...` に (`chain_steps`/`render_steps`、優先順位つきの括弧)、(2) 更新ばかりの局所変数は変数ごと `Wrapping<T>` に (`local_wrapping_fix`、読みは `.get()`)、(3) 受け手が参照なら `*` を付ける、(4) 100 字を超える行は `let` に出す (連なり全体を直前の `let` に引き上げる、または 1 段ずつ)、出せない形 (match の腕・構造体の欄) は直しを出さない。import は文の外にしか書けず局所名と E1021 で衝突しうるので、完全修飾 `core.num.Wrapping.new(` で書く。溢れないと証明できる所 (E4037) は、`ksn fix` が先に素の `+` / `-` にする (cli.rs)。
- 隠しの道具: `ksn check-stdlib --fix` (診断の直しを 1 回分、標準ライブラリのソースに当てる。stdlib は `ksn fix` の対象外なので、`spec/stdlib` の書き換えに使った)。
- 書き換えたコーパス: `spec/stdlib` の全 .ksn、apps・examples・selfhost・ui・perf・docs/tutorial の全パッケージ、bench の参照解 (新 5 課題 fnv1a・djb2・lcg32・volume・adler32 を含む。`bench/tasks*/*/reference.ksn`)、spec/examples、spec/conformance/R1、docs/borrow_rules、stage0/tests/data の単体 .ksn 約 170 本。直せない形は手で書き直した (match の腕は let に出すかブロックに、呼び出しの引数は let に)。

## 決定 (記録)

- `wrapping_shl`/`wrapping_shr` は `<<` `>>` に (量 u32)。`wrapping_neg` は単項 `-` (Wrapping)。`saturating_neg` は Saturating に単項 `-` を持たせず、使い所が無いので直しも出さない (手で `Saturating.new(0) - x`)。`saturating_*` のシフトは作らない。
- `Wrapping` の `/ %` と `!` は持たない (E2089)。
- 自動の局所変数の書き換えは、`let mut` で 1 回だけ宣言・自己更新が 1 つ以上・読みが 3 つ以下・`&` を取られない・メソッドや添字に使われない、のときだけ。ほかは式ごとの直し。
- selfhost/lower の `wrapping_*` の文字列比較 (lower/expr.ksn・std_calls.ksn) は、入力言語の名前を文字列で見る予行なので残した。

## 未検証・残り

1. 試験: 1 度も回していない (`par_test --tier fast`・check_diag・fmt_fix・arith・kverify・kir_native・vm・engine_compare・ksnr_translate・check_all.py・doc_examples.py・oneway_ledger.py・fmt_fix_diff.py・bench/verify_reference.py)。bench の参照解は `verify_reference.py` で 28/31 通過を見た (残りは net_loopback = 試験環境のネットワークか未確認、ffi_tags = E9048 の lock、thread_sum は修正後に未再確認)。
2. `stage0/tests/*.rs` の中の ksn ソース (約 770 行に `wrapping_*`・`saturating_*`) は、raw 文字列のうち書式なしのものだけ `/tmp/.../rslit.py` で機械的に書き換えた (75 ファイルが変更済み・未検証)。残り: 書式つき (`format!`・`{}` を含む) 文字列、1 行ずつ連結して組み立てる文字列、`LEFT` 約 60 件 (入れ子の呼び出しの引数や match の腕で fix が出せなかったもの)、`NOROOT` 約 25 件 (関数の断片だけ)。試験の失敗を見ながら手で直す必要がある。`tools/fuzz` の生成器、`docs` (md・en)・`チートシート.md`・`tests/*.py`・`docs/wrapping-audit.md`/.tsv も未着手。
3. `.ksnr` の再生成 (`tests/ksnr_roundtrip.py --write` → `--strict`) は stdlib の途中の状態で一度流しただけ。全コーパスの書き換え後にもう一度流すこと (`KSN_BIN` に作った ksn を渡す)。`spec/stdlib/core/num.ksnr` も。
4. wrapping-audit の (c) 列を 0 に、`tests/oneway_ledger` の固定 (対があれば 0 に)。
5. 追加が要るもの: spec/examples の ok/fail (`range.ksn` の型)、spec/conformance の項目、`stage0/tests/data/unsound` の項目、E2088/E2089/E2090 と fix の出力・VM とネイティブの一致を見る Rust の試験、ksnr_translate の試験。
6. spec/language.md・文法の注・docs への Wrapping/Saturating の記述 (日本語・英語)。下に文面案。
7. `ksn fix` の既知の弱点: 同じ行に絡む複数の局所変数 (例: `total += i` で `total` と `i` が両方変換対象) を同じ回で直すと、片方の宣言だけが書き換わることがある。コーパスでは `dbl2.py` 相当 (E2030 の行で二重の包み `Wrapping.new(NAME)` を `NAME` に戻す) で後始末した。直すなら、局所変数ごとの書き換えを 1 回に 1 変数だけ当てる (fix の適用側で同じ関数内の別の局所の書き換えを次の回に回す)。
8. release の ksn: 作っていない (`CARGO_TARGET_DIR=$HOME/ksn-target/slot2 cargo build --release`)。

## kasane.lock (触っていない。E9048・E9071 が出る見込み)

- 標準ライブラリの hash が変わったので、すべてのパッケージの lock が E9048 (stdlib の hash 違い)。`ksn lock --upgrade` 等は取り込み側で。
- 公開関数の KIR hash が変わるパッケージ (本体を Wrapping/Saturating に書き換えたため。E9071 の候補): apps/csvtool・notes・shortener_https・todo・wiki、examples/demo・features・ffi・http・json・kvlib・more_coll・more_str・native・plugins・realtime・shortener・threads・tour・tutorial_ffi・ui_demo、perf/closure・fib・hashmap・loops・structs・vecops、selfhost/borrow・driver・effects・emit・fmt・lower・parse・resolve・types、ui/kasane (app・event・focus・golden・layout・scroll・smoke・tree・widgets を含む)、docs/tutorial/2、stage0/tests/data/ui_parity/drv_* と refactor_pkg。どれも `wrapping_*`/`saturating_*` を Wrapping<T>/Saturating<T> の式にしたことによる (KIR は同じ Wrap/Sat 演算に下りるが、局所変数を Wrapping<T> にした所は型・引数の形が変わる)。ここの公開関数の hash は測っていない。

## 文面案

日本語: 「素の整数は巻き戻し・打ち止めの算術を持たない。必要な値は `core.num.Wrapping<T>`・`core.num.Saturating<T>` に包んで書く (`core.num.Wrapping.new(x)`・`.get()`)。Wrapping は `+ - *`・単項 `-`・`& | ^`・`<< >>` (量は u32)・`rotate_left/right`、Saturating は `+ - *` を持ち、同じ型どうしの演算だけが通る (E2088・E2089)。素の整数の `wrapping_*`・`saturating_*` は E2090 で、`ksn fix` が書き換える。」

English: "Plain integers have no wrapping or saturating arithmetic. Wrap the value in `core.num.Wrapping<T>` or `core.num.Saturating<T>` (`core.num.Wrapping.new(x)`, `.get()`). Wrapping has `+ - *`, unary `-`, `& | ^`, `<< >>` (the amount is u32) and `rotate_left/right`; Saturating has `+ - *`; only operations between the same wrapper type are accepted (E2088, E2089). The plain-integer `wrapping_*` / `saturating_*` methods are E2090, and `ksn fix` rewrites them."
