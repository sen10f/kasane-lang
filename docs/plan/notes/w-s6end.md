# w/s6end: 段 6 の終わりの条件の照合 (起点 dev の f45258c9)

CHANGELOG・設計書は未更新 (取り込み側が写す)。段 6 の行の照合は `docs/plan/実装計画.d/trust-overhaul.md` の段の表に書いた。

## 足したもの

- `tests/conformance.py`: 期待値の欄 `reject = "E...."` を足した (拒否の項目。`ksn check` が失敗し、その符号が出る。実行はせず、結果 (`--json`) の状態の欄は `check`)。
- 適合試験 (`spec/conformance/`、仕様は `spec/language.md` 3.1):
  - **R1** (範囲型・区別型・NonZero・Below。受理と VM・ネイティブの一致): `range_basic`・`int_range_match`・`distinct_basic`・`nonzero`・`below_index`。
  - **R2** (拒否): `new_out_of_range`・`new_variable` (E2086)、`match_missing`・`int_match_missing` (E2021)、`match_overlap` (E2052)、`pattern_bound_outside` (E2087)、`bad_bounds`・`half_open` (E0063)、`distinct_field` (E1122)、`distinct_mix`・`distinct_arith` (E2020)、`index_out_of_range` (E4003)、`div_by_plain_int` (E4004)。
  - **C1** (契約の実行時の確かめ): `contract_ok`・`pre_violated`・`post_violated`・`never_pre_checked_by_caller` (違反は `pre violated in ..` / `post violated in ..` の panic・101。VM・ネイティブで一致)。
  - **C2** (契約の拒否): E0074 (`pre_call`・`pre_product`・`pre_result`)・E0075 (`private`)・E0076 (`const_range`)・E4043 (`never_caller`)・E4044 (`never_post`)・E4045 (`fn_value`)。
- `stage0/tests/lock_v2.rs`: `range_type_is_recorded_migrated_from_an_old_lock_and_gated`。版 1 の lock (範囲型の前) から `--upgrade` で版 4 に移り、範囲型の定義が署名として載る。範囲が狭まる・広がる → E9060、範囲を外す → E9061。契約の弱化 (post を外す・pre を足す = E9060、pre を外す = E9062) は既存の `contract_changes_are_gated_by_direction`、範囲の向きの判定の単体は `lockapi.rs`。

## 取り込み側への依頼

- `tests/engine_matrix.py` は適合試験の規則の番号を `docs/design/設計_意味の基準.md` の表の行から読み、無い番号 (孤児) を失敗にする。R1・R2・C1・C2 の行をその表に足すまで `engine_matrix.py` は孤児で止まる (`run_tests.py` には未接続なので他は通る)。行の案: R1 = 範囲型・区別型・NonZero・Below は VM とネイティブで同じ値、R2 = 範囲型・区別型の拒否の符号、C1 = 契約違反は決まった文言の panic (101)、C2 = 契約の拒否の符号。拒否の項目 (状態 `check`) は `engine_matrix.py` の表の VM・LLVM の列には出ないので、必要なら `cell()` に `check` を足す。
- 契約の式の `order` (post の後の pre) の E0075 は `ksn fmt` が pre を先に並べ直すので適合試験にできない (`stage0/tests/contract.rs` の `unwritable_forms_and_places_are_rejected` が見ている)。

## 照合結果と残り

- 終わりの条件: 仕様の節 ✓・適合試験 ✓・check_all ✓・doc_examples ✓・lock の版の移行の試験 ✓・契約の決定の記録 ✓ (`docs/decisions/README.md`)。
- 英語版: 仕様書 (`spec/language.md`) は日本語だけ (既存どおり)。足した文書は無い。
- 残り: E1 (LLM ベンチでの E4004 の件数と pass@1) は別に回す。IxVec は入れない・Below は固定長配列だけ・証明器の拡張は w-s6ix・w-s6contract の「残り」のとおり。
