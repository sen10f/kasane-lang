# w/s5m6: 段 5 M6 バンドルの廃止 (退避ごと捨てる)

決定 (利用者 2026-12-11): LLVM に下ろせない形は今 0 なので、VM 同梱の実行体 (バンドル) への退避をやめ、下ろせない形は E9040 で止める。案は `w-s5m56.md` の M6 の節の「差し替えずに捨てる」。起点は dev (51219206)。文書 (CHANGELOG・設計書・known-limitations・engine-matrix) は未更新で、下の「写す文面」を取り込み側が写す。

## 消したもの (stage0/src/cli.rs ほか)

- `run_in_bundle` (`ksn test --both` の `bundle` 退避)・`exe_name`・`n_bundle` と出力 `compared with: llvm N, bundle fallback M` の後半。
- `ksn build` のバンドルの組み立て一式: キャッシュ entry への `ksn` の写し (ハードリンク `ksn-<識別子>`)・`stdlib/`・`pkg/`・`vendor/` の複製、`copy_entry`・`link_or_copy`・`is_self`・`self_id`・`set_exec`、起動スクリプト `LAUNCHER_SH` と `<名前>.cmd`、`.ksn-artifact` (`ARTIFACT_MARK`)、`.build-key` (`BUILD_STAMP`)。キャッシュ entry は `.used`・`.manifest`・`artifact/` だけになった (`bundle_skip` → `entry_skip`、`entry_intact` はマニフェストの照合だけ)。
- 旗 `--allow-bundle` (`ksn build`) と `--native-required` (`ksn test`。`--both` が常に同じ厳しさになったので不要)。
- 信頼の印 `.ksn-trust` の理由 `bundle`・`allow-bundle` (`untrusted_reason` の `native_ok`・`allow_bundle` 引数ごと。残る理由は `wasm`・`untrusted-toolchain`・`debug`)。
- `cli_help.rs` の `--allow-bundle`。
- 試験の `test_support` の `.ksn-artifact` 判定とバンドルの起動スクリプトの返却 (`native_or_launcher`・`build_native` は、作れなければ失敗にする)。

## 新しい挙動

- `ksn build` (debug・`--release`・`--target`): ネイティブ実行ファイルが作れなければ (KIR に下ろせない・clang が無い・clang の失敗) `target/<kind>` を消して E9040 (終了コード 1)。文面は `ksn: E9040: `ksn build[ --release]` cannot make a native executable: <理由>. There is no interpreter bundle to fall back to; fix the cause`、`--target` つきは従来どおり `... for target <三つ組>: <理由>`。E9042・E9067 は従来どおり。成功時の最後の行は `built <dir> (<kind>, target <t>; native executable only)` と `built: <exe> (native)` (クロスは `cross-compiled, not run here`)。
- `ksn test --both`: LLVM に下ろせないテストはそのテストだけ `FAILED: E9040: cannot make a native executable for this test: <理由>` (終了コード 1)。VM の結果とは比べない。E9042 は従来どおり理由だけ。出力の最後は `compared with: llvm N`。
- 手書きの `Drop` を持つパッケージも同じ経路 (以前は debug でも退避せず止めていた)。
- ライブラリ (`entry` なし) の `ksn build`: 実行ファイルは作らず `native backend skipped: library package (no executable to build)` を出して終了コード 0。`target/<kind>` は作らない (前のビルドの証明書は消す)。
- `ksn build --allow-bundle` / `ksn test --native-required`: `ksn: E9040: `<旗>` was removed: ...` で終了コード 2 (`--backend clif`・`--no-strict-types` と同じ、黙って無視しない止め方)。`main_cli` の先頭で判定する。
- `ksn explain E9040`: 説明からバンドルの退避の話を外し、廃止した旗と `--both` の扱いを足した。

## Windows の VM (`std.process` の実行時 Unsupported)

手を付けていない。Windows のホスト開発は対象外 (CLAUDE.md) で、診断にするには検査器側で対象 OS を見る規則が要り、cli.rs と explain.rs だけの小さな変更では済まない。VM が実行時に `io::Error` (Unsupported) を返す現状のまま。

## 試験

- 新しい挙動の試験: `bundle_copy.rs` (中身を差し替え。native だけが `target/debug` に置かれ `pkg`・`stdlib`・`ksn`・`t.cmd`・`.ksn-artifact` が無い。キャッシュが package 内でも入れ子に膨らまない)、`cache_incremental.rs` の `build_stops_with_e9040_instead_of_bundling_in_debug_and_release` (debug・release とも E9040・`target/<kind>` を残さない・`--allow-bundle` は終了コード 2)、`release_build_without_clang_fails_instead_of_bundling` (clang 無しも debug で E9040)、`build_reasons.rs`・`toolchain_trust.rs` (下ろせない形 → E9040・`.ksn-trust` なし)、`tooling.rs` の `test_both_stops_with_e9040_*` (下ろせない 128 ビット・`i128.successor` など)。
- 消した試験: `bundle_launcher_is_executable_and_location_independent`・`the_bundle_fallback_builds_the_bundle_only_once_for_many_fallback_tests`・`a_tampered_shared_ksn_is_not_used` (バンドルの起動スクリプト・共有 ksn が無いので対象が消えた)。
- 期待を書き換えた試験: `--allow-bundle` を外した (float_nan・rt_sync・kverify_stack・chan_bounded・threads・depth_explicit・depth_limit・heap_limit・kir_inline_depth・cache_incremental・toolchain_trust・test_support)、`bundle fallback 0` を外した (scope_test・range_type・enum_named・distinct_type・arith_proof・kir_native_gaps6・tooling・cache_incremental)、`.ksn-artifact` の判定を `exists()` に (fs_more・kir_dep_types・derive_drop・net_async_mt・fs_rooted・if_let・packages・process・bindgen_c・slice_sort)、`cache_stays_under_the_cap_and_stores_no_ksn_copy` (ksn の写しが無いこと・上限 1 バイトで最新 1 本だけ)、`native_executable_works_via_symlink` (旧 `launcher_works_via_symlink`)。
- `--both` でバンドルに落ちていたテストの扱い: 下ろせない形を試す試験は E9040 の期待に直し (tooling の 128 ビット・列挙子の順序・`Option<Result>` の cmp など)、VM の結果の正しさを見たい試験 (scalar_display・fmt_edges・i128 の checked) は `ksn test` (VM) の結果の確認 + `--both` の E9040 の確認に分けた。
- 下ろせない形が試験に残っていた (バンドルが隠していた)。`cache_incremental` の `derive_try_clone_runs_and_builds_alike` (`Vec<W>` の `try_clone`)・`the_llvm_backend_compiles_mutex_lock_and_guard` (`std.sync.Mutex.new`)・`derive_json_round_trips_and_builds_alike` (`std.json.to_string<t.Doc>` の `Option<u8>` の `T` が決まらない) は今の dev で LLVM に下りない。いまは E9040 で止まることを確かめる試験にしてある。「今 0」の確認 (`native_ratio.py`) の対象外 (試験の入力)。下ろせるようにしたら、実行ファイルの出力が `ksn run` と同じことの確認に戻す。

## 試験の未確認・環境の理由

- lock の E9048 (kasane.lock が別の前提 = stdlib・ruleset の hash が今の ksn と違う) で落ちる試験はこの worktree では確かめられない: `packages::two_package_example_and_shortener_pass_all_commands`・`cache_incremental::kvapp_test_both_is_llvm_not_bundle`・`llvm_builds_of_real_packages_match_run` (examples/kvapp)・`ui_parity` (ui.layout)。kasane.lock は書き換えていない (約束)。いずれも build/test の経路は E9048 の前 (`run`/`check`) で止まっていて、バンドルの変更とは無関係。
- 残す: `prune_shared` / `KEEP_SHARED_OTHER` (古い版が作った `ksn-<識別子>` の掃除)。今の ksn は作らないので、古いキャッシュが消えた頃に外してよい (試験 `shared_ksn_of_other_builds_*`・`old_shared_ksn_copies_are_evicted_*` が対象)。`evict` の `ksn-` の除外と `prune_hashes` の `ksn-` の生存判定も同じ。
- `tests/vm_fallback_floor.json`・`tests/native_ratio.py` の floor・`docs/` は触っていない。

## 写す文面 (取り込み側)

- CHANGELOG (実装計画の段 5 M6): 「バンドル (VM 同梱の実行体) への退避を廃止した。`ksn build` (debug・release・`--target`) は、ネイティブに下ろせない形・clang の失敗を E9040 で止め、`ksn test --both` は下ろせないテストを E9040 で失敗にする。`--allow-bundle`・`--native-required` と `.ksn-artifact`・信頼の印の理由 `bundle`/`allow-bundle` を消し、キャッシュ entry は成果物だけにした。ライブラリのパッケージは成果物なしで成功する。」
- known-limitations (日英): 「下ろせない形は `ksn build` / `ksn test --both` で E9040 になる (インタプリタ同梱の実行体への退避は無い)。」と、バンドルの項の削除。`--allow-bundle`・`--native-required` の記述を消す (docs/known-limitations.md・docs/en/known-limitations.md・ALPHA.md・docs/en/cheatsheet.md・docs/design/設計_信頼の変換.md・設計_改修計画.md・docs/plan/実装計画.d/{test-both-strict,stage1bc-steps}.md・apps/csvtool/README.md・selfhost/README.md に言及あり)。
- engine-matrix.md: 「ネイティブに下ろせない場合の退避先 (バンドル)」の列・行を「E9040」に。設計_VM一本化.md: M6 を済みに、バンドルが VM 同梱になる案は不要 (差し替えず捨てた)。
- 設計_VM一本化の「Windows の VM」: 診断にしていない (実行時 Unsupported のまま)。

## 検証の結果

- cargo check (`--release`・`--release --no-default-features --bins`) 通過。
- fast (dev-fast, jobs 4): 1560 通過・7 失敗。うち ui_parity は lock の E9048 (環境)。残り 6 (kir_native_float_fmt・tast_side・test_both_strict) は直して個別に再実行して通過。直した後の fast 全体の再実行はしていない。kir_native・cache_incremental・packages・tooling なども個別に回し、E9048 の 4 件 (`two_package_example...`・`kvapp_test_both...`・`llvm_builds_of_real_packages...`・`ui_parity`) 以外は通過。slow tier は未実施。
