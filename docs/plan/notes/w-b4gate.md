写し済み (w/docs6)

# w-b4gate: 隠しの KSN_ALLOW_B4 を試験用のビルドだけで効かせる

- `stage0/src/tast_rules/oneway.rs` の `combinator` は、`cfg!(any(debug_assertions, feature = "test-hooks"))` のときだけ `KSN_ALLOW_B4=1` を読む (`KSN_TEST_APPROVALS` と同じ作法)。配布の実行体 (release・test-hooks なし) では E2076・E2077 を出し続ける。
- 試験: release・test-hooks なしで落ちる 29 試験 (check_diag 9・fmt_fix 2・kir_m4_lowering 2・kir_native_gaps3 1・gaps4 10・gaps5 2・threads 3) は、標準ライブラリに残したコンビネータ・アダプタ自身の検査・下ろしを試すので、同じファイルのまま `#[cfg(feature = "test-hooks")]` を付けた (別ファイルへ移すと局所の補助関数の複製が要るため)。(a) の書き換えに当たる試験は無かった (落ちたものはどれも `core.iter.map` / `Option.map` 等そのものを試す)。
- 落ちなかった試験の `set_var("KSN_ALLOW_B4", "1")` 6 か所 (user_drop・check_diag など) は不要なので外した。`user_drop` の `b4_banned/option_map_unwrap_or.ksn` は `ksn run` を使うだけでそのまま通る。
- `tests/run_tests.py` に 2b を足し、test-hooks の target (stage0/target/hooks) で上の 29 試験を名前で絞って回す。`tests/par_test.py` は test-hooks を回さない (従来どおり。cfg で外れた試験は数に入らない)。
- 新しい試験 `allow_b4_env_is_ignored_in_a_release_build` (check_diag.rs、`not(any(debug_assertions, feature = "test-hooks"))` のときだけ): release の ksn で `KSN_ALLOW_B4=1 ksn check` が E2076 を出し続けることを確かめる。
