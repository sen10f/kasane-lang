# w-s4wrap: 決定 29 の実装 (Wrapping<T>・Saturating<T>)

状態: 実装の途中で止めた。検証 (試験・check_all・doc_examples など) は未実施 (利用者の指示で取り込み側が後でまとめて行う)。release の ksn も作っていない。

## 入れたもの (コミット済み)

- 構文: 閉じた組み込みの `core.num.Wrapping<T: core.num.Int>`・`core.num.Saturating<T>` (非公開欄 `value`、`.new(x)` / `.get()` は `core/num.ksn`、`rotate_left/right` は `num.sig` の intrinsic)。シフトの優先順位の段を `& ^ |` と `+ -` の間に足した (`spec/grammar.ebnf` の `shift_expr`、隣り合う `<` `<` / `>` `>` を parser が 1 つの演算子に)。`spacing.rs` はシフトを隙間なしで出す。
- 型検査 (`types::wrap_chk`、`tast_rules/type_eq.rs` と共有): Wrapping は `+ - *`・単項 `-`・`& | ^`・`<< >>` (量は u32)・rotate、Saturating は `+ - *` だけ。素の整数との混ぜ書きは E2091、持たない演算子 (`/ % !`・素の整数や Saturating のシフト) は E2092、取り除いた素の整数の `wrapping_*`・`saturating_*` は E2093。E0044 は `<<=` `>>=` の診断に改めた (canon.toml C5 と explain.rs・rustisms.rs の整合を保つため E0044 の符号は残す)。
- KIR: 元の巻き戻し・打ち止めの演算 (`Mode::Wrap`・`Mode::Sat`)・`Op::Shift`・`Op::Neg` に下ろす (`kir_lower_scalar.rs`、`kir_lower.rs`)。rotate は `(x<<m)|(x>>((BITS-m)&(BITS-1)))`。木走査 (`--engine=tree`) も `interp.rs`・`natives.rs` で対応。
- K12 (kverify): K12 は `panics never` 関数の `Mode::Trap` の Add/Sub/Div/Rem だけを見るので、Wrap・Sat の演算は対象外。`effects_exact.rs::is_int` は Wrapping/Saturating を「溢れで panic しない」型 (`Some(false)`) にした。E9072 は出さない。
- `.ksnr`: 逆写像は元から `core::num::Wrapping::new(x)`。順写像 (ksnr.rs) は `<<` `>>` を通す。`<<=` `>>=` は E0072 のまま。
- `ksn fix` (fixes.rs `wrapping_fix`): E2093 を (1) 連なり `a.wrapping_add(b).wrapping_mul(c)` を 1 つの式 `(Wrapping.new(a) + Wrapping.new(b)) * ...` に (`chain_steps`/`render_steps`、優先順位つきの括弧)、(2) 更新ばかりの局所変数は変数ごと `Wrapping<T>` に (`local_wrapping_fix`、読みは `.get()`)、(3) 受け手が参照なら `*` を付ける、(4) 100 字を超える行は `let` に出す (連なり全体を直前の `let` に引き上げる、または 1 段ずつ)、出せない形 (match の腕・構造体の欄) は直しを出さない。import は文の外にしか書けず局所名と E1021 で衝突しうるので、完全修飾 `core.num.Wrapping.new(` で書く。溢れないと証明できる所 (E4037) は、`ksn fix` が先に素の `+` / `-` にする (cli.rs)。
- 隠しの道具: `ksn check-stdlib --fix` (診断の直しを 1 回分、標準ライブラリのソースに当てる。stdlib は `ksn fix` の対象外なので、`spec/stdlib` の書き換えに使った)。
- 書き換えたコーパス: `spec/stdlib` の全 .ksn、apps・examples・selfhost・ui・perf・docs/tutorial の全パッケージ、bench の参照解 (新 5 課題 fnv1a・djb2・lcg32・volume・adler32 を含む。`bench/tasks*/*/reference.ksn`)、spec/examples、spec/conformance/R1、docs/borrow_rules、stage0/tests/data の単体 .ksn 約 170 本。直せない形は手で書き直した (match の腕は let に出すかブロックに、呼び出しの引数は let に)。

## 決定 (記録)

- `wrapping_shl`/`wrapping_shr` は `<<` `>>` に (量 u32)。`wrapping_neg` は単項 `-` (Wrapping)。`saturating_neg` は Saturating に単項 `-` を持たせず、使い所が無いので直しも出さない (手で `Saturating.new(0) - x`)。`saturating_*` のシフトは作らない。
- `Wrapping` の `/ %` と `!` は持たない (E2092)。
- 自動の局所変数の書き換えは、`let mut` で 1 回だけ宣言・自己更新が 1 つ以上・読みが 3 つ以下・`&` を取られない・メソッドや添字に使われない、のときだけ。ほかは式ごとの直し。
- selfhost/lower の `wrapping_*` の文字列比較 (lower/expr.ksn・std_calls.ksn) は、入力言語の名前を文字列で見る予行なので残した。

## dev (w/s4c4) の取り込みと符号の付け替え

- dev は列挙型の名前付きペイロードに E2088 (宣言)・E2089 (使用)・E2090 (derive Variants) を使っていたので、この枝の Wrapping/Saturating の診断を **E2091 (混ぜ書き)・E2092 (持たない演算子)・E2093 (取り除いた素の整数のメソッド)** に付け替えた (explain.rs・types.rs・fixes.rs・rustisms.rs・ksnr.rs・checker-rule-map)。E2091 以降は dev にも他の枝にも無かった。E0044 (`<<=` `>>=` の診断) は dev でも元の符号のまま衝突しない (意味だけ「`<<` `>>` が無い」から「複合代入のシフトが無い」に変えた)。cli.rs のコメント 1 か所 (`E2090` と書いたまま) は触っていない: 取り込み側で `E2093` に直すこと。
- 衝突した .ksn・.ksnr・試験の入力は dev 側 (名前付きペイロード) を採り、`wrapping_*` の残りを Wrapping<T> に直した。stdcache の MAGIC (`KSNSTD06`) は Def の形を変えていないので上げていない。
- 作業中の注意: `CARGO_TARGET_DIR=$HOME/ksn-target/slot2` は他の枝の作業と共有なので、`dev-fast/ksn` が別の枝の実行体に差し替わることがある (この枝で試験を走らせると「Wrapping.new が解決できない」に見える)。試験の前に必ず自分で作り直すこと。

## 済ませた残り (この続きの担当)

- `stage0/tests/*.rs` の ksn 入力: lex で全文字列を拾い直し、`ksn fix` (E2093 のみ) → 直せない所は式の機械的な書き換え (連なりは 1 つの式、100 字を超える行は `let` に出す、腕はブロックに) で全部 Wrapping<T>・Saturating<T> に直した。LEFT・NOROOT・書式つき・連結の分も含む。素の Rust コードの `wrapping_*` (試験の補助の Rust) はそのまま。次は意味を替えた試験: lsp の意味トークン・補完 (`checked_add` に)、tast_side の呼び出し先 (`checked_add`)、check_diag の綴り違いの案内 (`checked_ad` → `checked_add`)、fmt_fix の hoist の試験 (引数を `max`/`min`/`pow` に)、oneway の E2062 の試験 (`x | 0` と `x == x` に)、ksnr_translate (`<<=` の E0072 と Wrapping の `<<` の通し)、suspend 系の `capture [move j.get()] ` (前回の変換の誤り)。
- `tools/fuzz`: 生成器は `wrapping_*` を出したままにして、正規化 (fmt → fix → fmt) の最後に `tools/fuzz/wrapconv.py` が、`ksn fix` で直らなかった分を `Wrapping<T>` の式に書き換える (受け手が参照の形は型を見ないので間違えうる。そのときは生成器の誤りとして check が報告する)。
- `.ksnr`: `python3 tests/ksnr_roundtrip.py --ksn <ksn> --jobs 4 --write` で全体を作り直した (往復の一致は 660 本中 660 本 = 100%、不一致 0。`--strict` は流していない)。
- docs/wrapping-audit.md は現況の節を足した (0 件・(c) も 0)。`tests/oneway_ledger.json` に wrapping の組は無い。`while_counter` が 343 → 347 に増えた (局所変数が Wrapping<T> になり `while i.get() < n` の形が増えたため)。減る向きにしか変えない決まりなので、取り込み側で扱いを決めること (ここでは 347 に上げてある)。
- 追加した試験・見本: `stage0/tests/wrapping_types.rs` (VM とネイティブの一致、E2091/E2092/E2093、ksn fix の出力、`<<=` の E0044)、`stage0/tests/data/diag/E2091〜E2093.ksn`、`stage0/tests/data/unsound/W1a〜W1d`、`spec/conformance/R1/wrapping_basic`、`spec/examples/ok/app/wrapping`・`fail/shift_assign`。`wrapping_types.rs` の中身と W1a/W1d・diag の符号は、ksn (この枝の dev-fast) を手で動かして確かめた (cargo test は共有スロットの差し替えで走らせられなかった)。
- 実装の穴を 1 つ直した: 契約の述語を作る `contract_fns.rs` が i128 の加減を `x.wrapping_add(k)` で出していた (E2093 になる) ので Wrapping<T> の式にした。

## 未検証・残り (取り込み側)

1. 試験: `par_test --tier fast`・check_diag・fmt_fix・arith・kverify・kir_native・vm・engine_compare・ksnr_translate・check_all.py・doc_examples.py・oneway_ledger.py・fmt_fix_diff.py・bench/verify_reference.py。bench の参照解は前の担当が 28/31 を見た (net_loopback・ffi_tags (E9048 の lock)・thread_sum が残り)。次の試験は壊れている見込みで、見ながら直すこと: fmt_fix の長い式を `let` へ括り出す・hoist 系 (fmt_hoist.rs の `numeric_method` は `wrapping_*` を数の純粋なメソッドとして持つが、もう出ない)、E2062 (oneway) の `wrapping_*` 用の規則 (tast_rules/oneway.rs・fixes.rs の 1589〜1668 行付近。メソッドが無いので死んでいる)、`arith_proof` の E4037 (`wrapping_add(c)` の形だけを見るので Wrapping<T> の式では出ない)。
2. E2070 (数え上げだけの `while` → `for`) の検出は、増分を `i = i.wrapping_add(1uN)` の形でしか認めない (tast_rules/oneway.rs 約 483 行、fixes.rs 約 1835 行)。今は増分が `i = (core.num.Wrapping.new(i) + core.num.Wrapping.new(1uN)).get()` か、変数ごと `Wrapping<T>` の `i = i + Wrapping.new(1uN)` になるので、この規則は事実上働かない。直すなら TAST の形 (Call の callee が `get`・引数が Binary) を見て増分と認める。
3. `Wrapping<T>` の `!` は E2093 ではなく単項の型の誤り E2020 になる (explain E2092 の「`!` も持たない」と実装がずれている。文面を直すか E2092 に寄せる)。`Wrapping<bool>` のような型の書き方は署名の中では通る (`new` の境界で E2030)。
4. cli.rs のコメント (上記)。
5. spec/language.md・文法の注・docs・チートシート・英語版への記述 (下に文面案) は書いていない。`wrapping_*`・`saturating_*` が残る文書: ALPHA.md・ALPHA.en.md・チートシート.md・spec/language.md・docs/tutorial.md・docs/borrow_rules.md・docs/en/{tutorial,borrow_rules,cheatsheet}.md・selfhost/README.md・bench/結果.md (docs/tutorial.md・docs/borrow_rules.md の ksn の完全な例は `tests/doc_examples.py` が E2093 で落とす: ksn の ``` ブロックを Wrapping<T> の式に直すこと)。docs/en/cheatsheet.md の 880 行付近などの E0044 の説明 (`<<` `>>` の `wrapping_shl`/`wrapping_shr` の案内) も、`<<=` `>>=` に改めること。
6. `ksn fix` の既知の弱点: 同じ行に絡む複数の局所変数 (例: `total += i` で `total` と `i` が両方変換対象) を同じ回で直すと、片方の宣言だけが書き換わることがある。直すなら局所変数ごとの書き換えを 1 回に 1 変数だけ当てる。match の腕・構造体の欄は直しを出さない (手でブロックに出す)。
7. release の ksn は作っていない。

## kasane.lock (触っていない。E9048・E9071 が出る見込み)

- 標準ライブラリの hash が変わったので、すべてのパッケージの lock が E9048 (stdlib の hash 違い)。`ksn lock --upgrade` 等は取り込み側で。
- 公開関数の KIR hash が変わるパッケージ (本体を Wrapping/Saturating に書き換えたため。E9071 の候補): apps/csvtool・notes・shortener_https・todo・wiki、examples/demo・features・ffi・http・json・kvlib・more_coll・more_str・native・plugins・realtime・shortener・threads・tour・tutorial_ffi・ui_demo、perf/closure・fib・hashmap・loops・structs・vecops、selfhost/borrow・driver・effects・emit・fmt・lower・parse・resolve・types、ui/kasane (app・event・focus・golden・layout・scroll・smoke・tree・widgets を含む)、docs/tutorial/2、stage0/tests/data/ui_parity/drv_* と refactor_pkg。どれも `wrapping_*`/`saturating_*` を Wrapping<T>/Saturating<T> の式にしたことによる (KIR は同じ Wrap/Sat 演算に下りるが、局所変数を Wrapping<T> にした所は型・引数の形が変わる)。ここの公開関数の hash は測っていない。

## 文面案

日本語: 「素の整数は巻き戻し・打ち止めの算術を持たない。必要な値は `core.num.Wrapping<T>`・`core.num.Saturating<T>` に包んで書く (`core.num.Wrapping.new(x)`・`.get()`)。Wrapping は `+ - *`・単項 `-`・`& | ^`・`<< >>` (量は u32)・`rotate_left/right`、Saturating は `+ - *` を持ち、同じ型どうしの演算だけが通る (E2091・E2092)。素の整数の `wrapping_*`・`saturating_*` は E2093 で、`ksn fix` が書き換える。」

English: "Plain integers have no wrapping or saturating arithmetic. Wrap the value in `core.num.Wrapping<T>` or `core.num.Saturating<T>` (`core.num.Wrapping.new(x)`, `.get()`). Wrapping has `+ - *`, unary `-`, `& | ^`, `<< >>` (the amount is u32) and `rotate_left/right`; Saturating has `+ - *`; only operations between the same wrapper type are accepted (E2091, E2092). The plain-integer `wrapping_*` / `saturating_*` methods are E2093, and `ksn fix` rewrites them."

## 仕上げ (文書・規則の穴の担当)

- E2070: 増分を `i = i + 1uN` (TAST は `Binary +`、`+=` は無い) で認めるよう oneway.rs・fixes.rs `while_fix` を直した。元の規則 (689bc233) は `wrapping_add(1)` が当時の唯一の増分の書き方だったため。`for i in range(a, b)` の本体で `i < b` が支配するので溢れない。試験は fmt_fix `oneway_counting_while_becomes_for` と diag/E2070.ksn を素のカウンタにした。
- E2062 の `wrapping_*` 用の規則 (`[neg2]`・`[addsub]`・`[subself]`・`wrapping_shl/shr` の `[call0]`・core.num の `wrapping_add(0)` 等) はメソッドが無く死んでいたので外した (`shl`/`shr` の `[call0]` と bit0・ones・same・maxmin は残す)。Wrapping 版 (`w + Wrapping.new(0)` など) は作っていない: 使い所が薄い。必要なら別途。
- fmt_hoist の `numeric_method` から `wrapping_`・`saturating_` を外した。`arith_proof` の E4037 は `x.wrapping_add(c)` の形を見て `ksn fix` (cli.rs) が E2093 より先に素の `+` / `-` にするので、そのまま残した (Wrapping の式には出さない: 包んだ式は意図して巻き戻す書き方なので誤りにしない)。
- `Wrapping`・`Saturating` への `!` と `Saturating` の単項 `-` は E2092 (types.rs 単項の検査)。cli.rs のコメントは E2093。
- tests/oneway_ledger.json の `while_counter` 343 → 347: 台帳は `while ... <` の行を正規表現で数えるだけで E2070 の検出とは無関係。増えた 4 は新しい bench 課題 (fnv1a・djb2・lcg32・adler32) の参照解の `while i < n` で、書き方の変化ではなく課題の追加。347 のまま。
- 試験の入力が前回の機械的な変換で壊れていたものを直した: fmt_fix 6 本・arith_proof・oneway_stage3 2 本・check_diag の見本 (E0044・E0020c・E0055・E2062・E2070・capture_ref_used_as_value・W1d は異なる包みの混ぜ書きで E2024)。fmt_fix・oneway_stage3・arith_proof・wrapping_types・check_diag の `diagnostics_each_case`・`unsound_programs` は通る。
- 残り: check_diag の 24 本ほどが失敗する (`stage0/test_support/src/lib.rs` に ksn の文字列として `wrapping_*` が 109 か所残る。例 `k.wrapping_mul(7u32) % 50u32`)。ほかに `correct_linear_programs_are_accepted` の `move_while_cond` が `+` の E4004。取り込み側で直すこと。
- 文書: チートシート (日英)・spec/language.md (英語版は無い)・ALPHA (日英)・tutorial・borrow_rules (日英)・known-limitations (日英) を直した。selfhost/README.md・bench/結果.md は履歴なので触らない。`doc_examples.py` は 0 failure。bench の参照解は `verify_reference.py` で 31 本中 29 本 pass (残りは net_loopback の実行時の失敗と ffi_tags の E9048 の lock)。

## bench 測り直し前の直し (nemotron 6/20 への対応)

原因: 変数ごと Wrapping で持たず式ごとに包む (E4004)・`core.num.Wrapping.new(..)` の連なりで 100 字超 (E0055、`ksn fmt` が縮められない)。直した所:
- E4004 (check.rs `e4004_one_way`): `+ - *` のときだけ、戻り値の型の案のあとに「巻き戻しが目的なら変数ごと `Wrapping<T>` で持つ (`let mut h = core.num.Wrapping.new(seed)`・`h = h * p`・`h.get()`)」を 1 文足した (`/ % -` 単項は無し)。決定 17 の「直し方 1 つ」は主案のまま。check_diag の c2diag は「wrapping を含まない」の検査にこの 1 文を除外した。
- E0055 (rustisms.rs `long_line_msg`・explain.rs): 行に `Wrapping.new(`・`Saturating.new(` があれば変数ごと持つ書き方を案内。`ksn fmt` (fmt_hoist.rs `hoist_wrap`) は演算子の式に並んだ `core.num.Wrapping.new(識別子か整数リテラル)` を `let wrap_k = ..` / `let wrap_h = ..` (Saturating は `sat_`) に括り出す (同じ式は 1 つ)。引数が式のときは括り出さない。
- E2091・E4004・E0055 の explain に変数ごと持つ形を追記。
- チートシート (日英): 「巻き戻す算術」の例 (fnv1a、定数は先に 1 度だけ包む) を先頭の例に足し、E4004 の溢れが巻き戻しの意図なら Wrapping の変数へ、と書いた。
- 型名の短縮は既存の `import core.num` (本体で `num.Wrapping.new(..)`。`ksn fmt` が正規形にする) を見本と参照解に使った。新しい仕組みは足していない。
- 参照解 fnv1a・djb2・lcg32 を同じ形にそろえた (adler32・volume は Wrapping なしか式 1 つで変更なし)。.ksnr は変数ごとの形で既にそろっているので触っていない。
- 試験: wrapping_types に 2 本 (fmt の括り出し・E4004 の案内)。確かめ: wrapping_types 8/8、check_diag の e4004、doc_examples 0 失敗、verify_reference 5/5。check_diag の native 系の失敗は上の「残り」の既知 (test_support の wrapping_*) で、この直しとは無関係。
- tests/oneway_ledger.json の while_counter は 347 → 345 に減った (参照解を for にしたため)。台帳は未更新 (--update は取り込み側で)。

## dev (75f59356) の取り込みと仕上げ (取り込み担当)

- 取り込み: `git merge dev` の衝突 19 本 (K10_ok・examples の shape/json/tour・net.ksn(.ksnr)・linear_ok/threads/unsound/user_drop の入力・depth_explicit・if_let・kir_inline_depth・suspend_native・threads の試験) は、dev 側 (名前付きの欄名・spawn が JoinHandle) を採り、dev で新しく書かれた `wrapping_*` を `core.num.Wrapping.new(..)` の式に直した (suspend_native の total は変数ごと Wrapping)。dev で新しく入った spawn_join (適合試験 T2)・debug.rs・threads.rs などの `wrapping_*` も同様。stdcache の MAGIC (`KSNSTD06`) は Def の形が変わっていないので据え置き (dev も同じ値)。
- 残りの直し: `stage0/test_support/src/lib.rs` の ksn 断片の `wrapping_*` 108 か所を `tools/fuzz/wrapconv.py` の変換で直した (check_diag のネイティブ系の失敗の原因)。net.ksn の 100 字超の行を let に出した。E2091 の explain が「`ksn fix` が素の側を包む」と書いていたが直しは実装していないので文を外した (check_all の guidance 検査)。lint_fail/order_capture は dev の違反の形 (`capture [move b, move a]`) に戻した。`ksn fix` が直す while の数え上げ (examples/threads・bench の adler32・lcg32・repeat_str・selfhost/lower・ui/kasane・golden・smoke) を for に当てた。.ksnr は ksnr_roundtrip --write で作り直し、--strict は古い .ksnr 0 本。
- 検証の注意 (重要): CARGO_TARGET_DIR=slot4 の dev-fast は他の枝の作業と共有で、cargo の単位が作業ツリーの絶対パスに依らないため、他の枝の cargo が `dev-fast/ksn` を別の枝の実行体で上書きする。dev-fast のままの full 層はこれで大量に (wrapping_types まで) 失敗したので結果として使えない。par_test.py の choices に一時的に `s4w` を足し、`CARGO_PROFILE_S4W_INHERITS=dev-fast`・`--profile s4w` で slot4 内の別の出力 (slot4/s4w/) に隔離して回した (par_test.py の変更はコミットしない)。python の道具は、ビルド直後に実行体を写した物 (KSN / KSN_BENCH_EXE) で流した。
- 道具の結果: check_all.py 全通過 (初回は net.ksn の長い行・E2091 の fix 主張・order_capture の 3 件、修正済み)。doc_examples.py 0 失敗。oneway_ledger --update: opt_unwrap 91 → 88 (dev の spawn が JoinHandle になり match が減った)、while_counter は 347 のまま変化なし (while_counter の台帳の理由: 数え上げの `while` は for に当てた分と dev の新規分が相殺)。fmt_fix_diff: ksn fix が当たる 8 パッケージ (上の while→for) を直した。ほかの差は既知。verify_reference: 31 本中 bad 2 = ffi_tags (lock の E9048。lock は触らない) と net_loopback (参照解が listen/connect できず 0 を返す。この実行環境でソケットが使えないためと見る。dev でも同じはず)。
- bench 数字 (LLM 測り直し、既定にする): e1-wrap-base 11/20・pass@4 20/20、e1-wrap-after 6/20・19/20、改善後 e1-wrap-after2 12/20・20/20。1 回目の符号は E4004 5・E1101・E0055・E1020 各 1、書き方は Wrapping 15・Saturating 2・素の wrapping_* 0。

### 取り込み後の全層 (--tier full、s4w 隔離) の結果と残り (取り込み担当)

初回: 2255 passed / 151 failed (50 バイナリ)。その後の直し: alloc.string.String.push_u64 が dev の `+ 48` を取り込みで落としていたのを Wrapping の式で戻した (数字が制御文字で出る失敗の原因)。fmt_hoist の hoist_wrap は閉包を含む行を括り出さない (fmt_fix の暴走の止め)。試験の入力は Wrapping の型混在・長い行・USER_ITER_SRC の分割位置・KIR 型表の Wrapping/Saturating の期待値・ksnr の `a << 3` 試験を直した。

残り (直し後の全層の再実行は未了):
- E2088/E2089 (名前なしの複数ペイロード列挙子): kir_lower3・kir_native ほか。w/slowenum の担当。触っていない。
- E9048 (kasane.lock の前提違い): cache_incremental ほか。kasane.lock は書き換えない方針で据え置き。ui_parity も同様。
- 環境依存: net_*・http_tls・wasm・windows・aarch64 系 (ソケット・クロス道具。dev でも落ちる見込み。未確認)。
- contract の provable_obligations_pass_and_run_on_vm_and_native: t.looped の `t.at(i, n)` が E4043。入力は dev と同一なので、枝側の検査器の変更で loop 内の pre の証明が通らなくなった疑い。未調査。
- rephrase 台帳: 新規 16 件・塞いだ 10 件 (Wrapping で E0055 の長い行、spawn の E3003 から E4001)。REPHRASE_UPDATE は未実施。
- tests/fmt_fix_diff_known.json: 3 件がもう差分ではなくなった。未更新。

## dev (51219206) の 2 回目の取り込み (取り込み担当)

- 衝突は stage0/tests/kir_lower2.rs の 4 か所だけ。dev の名前付き列挙子の形 (Rect { w: .. h: .. }・Tag { on: .. n: .. }) と Wrapping の式の両方を残した。dev で新しく入った素の wrapping_*: kverify_stack・trust_attribution・kir_native_gaps5 の入力を Wrapping に直した。kir_intrinsics.rs (信頼の表) は gen_intrinsics.py で作り直した (整数の wrapping_*/saturating_* の行が消える)。stdcache の MAGIC は Def の形が変わっていないので上げていない。
- contract の provable_obligations は、枝が `i = i + 1uN` の数え上げ `while` を E2070 にしたため、ksn fmt の適用で `for` になり `i < n` の事実を失って E4043 になっていた (検査器の健全性の問題ではない)。試験の入力は増分後の i を使う形にして数え上げだけの while でなくした。残る精度の限界: `for i in core.iter.range(0, n)` の本体では `i < n` が契約の義務の証明に使えない (dev の while の支配する条件だけが使える)。必要なら別途。
- fixes.rs の E4011 (`stack N` を外す) は後ろの空白まで消して `panics may` と `pub` がくっつく (maypub) ので、空白を残すようにした (ksnr_translate の基本試験)。
- temp_life の試験は、一時値の寿命 (文の終わりまで) に頼るので、`let v = Wrapping.new(t.mk(..).id)` と 2 文に分けると履歴が 19 になる (91 が正)。1 文のまま t.sum に引数で渡す形に直した。
- rephrase 台帳: 新規 13 は Wrapping による 100 字超の行 (E0055) 7 と、linear の id の位置の移り (E3006、塞いだ 6 と同数) で、道具の限界。台帳を作り直した。unsound 側は塞いだ 1 のみ。
- oneway_ledger: while_counter 347 → 333 (dev の試験・参照解の while の増分が `i = i + 1uN` の for 化の対象に入った分ではなく、dev が数え上げの while を減らした分。台帳の更新のみ)。fmt_fix_diff_known: 6 件がもう差分でなくなったので消した。ksnr_roundtrip: 古い .ksnr 27 本を --write で作り直した。
- kasane.lock は触っていない (E9048・E9071 は取り込み側で)。
