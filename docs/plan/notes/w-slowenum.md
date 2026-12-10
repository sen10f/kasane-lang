# w/slowenum: 遅い層の試験に残った位置の複数ペイロード列挙子を名前付きへ

状態: 遅い層 15 バイナリを `cargo test --profile dev-fast --test <名>` で回し、E2088・E2089 で落ちるものは 0。lock は書き換えていない。

## 直したもの (旧 → 新)

- `kir_native` `llvm_build_debug_covers_structs_enums_ints_bool_char_and_str`: `Kind.Pair(i32, bool)` → `Pair { n, flag }`、期待の Debug は `Pair { n: -7, flag: false }`
- `kir_lower2`: `Shape.Rect(i32, i32)` → `Rect { w, h }`、`Sh.Rect(i64, i64)` → `Rect { w, h }`、`Sh.Tag(bool, i64)` → `Tag { on, n }` (構築・パターンとも)
- `kir_lower`: `Sh.Rect(i32, bool)` → `Rect { w, ok }`、期待の失敗文は `right: Rect { w: 3, ok: true }`
- `kir_lower3`: `E.One(u8, bool)` → `One { n, flag }`
- `check_diag` `gap_recursive_type_needs_drop`: `List.Cons(u8, &List)` → `Cons { head, tail }`
- `tests/data/unsound` (check_diag・check_borrow が回す): `copy_bound_mut_ref`・`copy_bound_option_mut_ref`・`copy_option_mut_clone` の `Num(u64, u64)` → `Num { hi, lo }`
- `unsound/arity_variant_ctor_user`・`pat_variant_arity` は、元が「位置の列挙子の個数違い」を見る試験で、名前付きにすると別の診断になるので、宣言を 1 ペイロード `A(i32)` にして呼び出し・パターンの側を 2 個にし、期待の符号 (E2001・E2023) と意図を保った (`.expect` の note も直した)

## 直さなかったもの

- `data/ui_parity/drv_event/kasane.lock` の位置の形は lock なので触らない。
- `enum_named.rs` の位置の形は E2088・E2089 の試験そのもの。

## 結果 (dev-fast、slot4 共有)

通った: kir_native・kir_lower2・check_borrow・windows_target・windows_ffi_struct・wasm_wasi・cross_target・refactor・wasm32 (summary で 0)。

他の理由で落ちたもの (直していない):
- `kir_lower3` 3 件 (`kir_borrowck_has_no_false_positives`・`kir_only_rejects_floor`・`kir_own_linearity_agreement_floor`): `bench/tasks` が公開用の木に無く `read_dir` が NotFound。
- `kir_lower` 2 件 (`kir_lower_examples_and_perf_functions_match_tree_walker`・`kir_optres_examples_features_match_tree_walker`): perf/ など公開用の木に無いパッケージ (E9001 no kasane.toml・spawn ksn NotFound)。
- `check_diag` 1 件 (`unsound_programs_are_rejected`): `spawn_err_loses_linear` が E3003 でなく E4001 (spawn の形の変更の追随漏れ)。
- `rephrase` 2 件 (`rephrase_valid_stay_accepted`・`rephrase_unsound_stay_rejected`): spawn 系の台帳 (`ok_spawn_*`・`spawn_err_loses_linear`) の食い違い。
- `cache_incremental` 2 件 (`kvapp_test_both_is_llvm_not_bundle`・`llvm_builds_of_real_packages_match_run`)・`packages` 1 件 (`two_package_example_and_shortener_pass_all_commands`): examples/kvapp の kasane.lock が別の stdlib の hash (E9048)。lock は触らない。

注意: 共有 slot の `dev-fast/ksn` は他の作業が上書きするので、他の木の ksn で回ると E9044・`core.num.Wrapping` などで偽の失敗が出る。各試験の直前に `cargo build --bin ksn` して回した結果だけを採った。
