# w-fix10: dev 31b1d0aa のフル検証の失敗の直し

## 1. cargo test slow の失敗 (試験の入力が B4 に追いついていなかった。処理系の誤りは無し)

- 原因はすべて B4 (E2076・E2077 のコンビネータ禁止、E2078 の `let _名前 = x` 禁止) と E2041 (`let _ = 場所` 禁止)。`kir_lower2` 11・`kir_lower3` 5・`kir_native` 7・`refactor` 2。
- (a) 書き換えた: `let _x = e` → `let _ = e` (引数の参照だけ `core.mem.drop(e)`)、`test_support` の入力の `unwrap_or` (checked_rem・checked_div・リングの 2 か所) と `map_err` (`t.push_oom`) を `match` に、`kir_native` の `lit_src` の `unwrap_or(255)` を `match` に。`refactor` の fixture (`util.ksn`) は `map_err(net.fail)` が B4 で呼び出しに替わって関数値の試験の意味が消えていたので、`let f = net.fail` の関数値の束縛にした (最初に `Fn` 境界の総称関数を足したが、型の移動の試験が E4033 で止まったので止めた。refactor が `E` を宣言の無い名前として扱う疑い。未調査)。
- (b) test-hooks にした: `kir_closure_capture_by_mut_ref_writes_through`・`kir_closure_environment_is_passed_as_leading_arguments`・`kir_closure_captures_and_iter_pipes_match_tree_walker` (`core.iter.fold`・`map`・`filter`・`count` が入力そのもの)、`the_llvm_backend_compiles_slices_and_for_loops` (enumerate)・`the_llvm_backend_inlines_closures_and_fuses_iterator_pipelines`・`the_llvm_backend_runs_user_defined_iterators`・`owned_ok_or_frees_the_receiver_when_the_argument_returns_early` (ok_or)。`kir_closure_reports_unsupported_captures_with_a_reason` は `t.chars` の事例 (`core.iter.count`) だけ test-hooks のときに足す。`tests/run_tests.py` の 2b の組に 8 名と 3 バイナリ (kir_lower2・kir_lower3・kir_native) を足した。
- 確認: slot3 (dev-fast) で 4 バイナリ全部、slot4 (dev-fast + test-hooks) で上の 8 試験が通る。

## 2. native ratio

- examples の kvapp・tutorial_ui・ui_demo は `ksn build` が今の dev (lock を `--upgrade` した後) で native を作れた。「error: | ^」は lock の E9048 (ruleset の hash が古い) の表示の切れ端で、直接の原因は lock の前提のずれ。処理系の誤りではなく、lock は触っていない。
- tutorial_bindgen の `-ldemo` は従来どおり (下限 18 は 19 本中 18 本を含めて満たせる見込み)。

## 3. term stats (G13)

- 基準 (2026-12-07、58298ecc): examples 121/326、bench 8/26。今: examples 117/322 (36.3%)、bench 7/25 (28.0%)。apps は 80/420 で同じ。
- total 以外の区分 (loop・via-loop・recursion・wait など) の件数は 3 群とも基準と一字も違わない。減ったのは total の関数だけで、examples で 4・bench で 1。
- 原因: B4 (29e77470) が `core.iter.fold`・`map`・`filter` の連鎖とそれに渡すクロージャを `for` に書き換えた。クロージャ 1 つが 1 関数 (total) だったので、examples/demo の fold の 1 つ・examples/features の map・filter・fold の 3 つ (計 4)・bench/tasks/fold_squares の fold の 1 つ (計 1) が消えた。`for` の本体は元の関数に入るので関数が増えず、loop の区分は増えていない。処理系の後退ではない (前段と最終の KIR の total の一致は 420/420・322/322・25/25)。
- 基準を下げるかは決めていない (利用者の承認が要る)。下げるなら examples を 117/322、bench を 7/25 に取り直す (`python3 tests/term_stats.py --update`)。

## 4. bench

- `bench/verify_reference.py` は 26 件すべて ok (bad 0)、`bench/test_harness.py` は FAIL なし。原因は lock の E9048 で、`--upgrade` で直っていた。

## 5. 想定内の失敗

- ui_parity と selfhost・ui の check は lock の E9071 (利用者の受け入れ待ち)。
