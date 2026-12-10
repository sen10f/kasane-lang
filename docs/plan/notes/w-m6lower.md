# w/m6lower: 段 5 M6 の前段 (E9040 になる形を LLVM へ下ろす)

決定 (利用者 2026-12-11): w/s5m6 (バンドルの廃止) を取り込む前に、試験の入力でバンドルに退避していた形を LLVM へ下ろし、E9040 になる形を試験でも減らす。起点は dev (fb8a746c)。作業の都合で w/s5m6 (2ca1a816) は先に取り込んだ (最終の木は「終わりに merge」と同じ。E9040 の試験の書き換えが先に見えるので、下ろせた形を元の期待へ戻しやすい)。文書 (CHANGELOG・設計書・known-limitations・engine-matrix) は未更新で、下の「写す文面」を取り込み側が写す。

## 1. 一覧 (退避理由ごとの入力の数)

測り方: w/s5m6 を取り込んだ ksn で、w/s5m6 が期待を書き換えた 38 本の試験バイナリを回し、E9040 を出す箇所 (`ksn build` の理由・`test --both` の失敗) を一時的に記録して (環境変数で書き出す仕掛けを cli.rs に入れて回し、commit していない)、理由の最も内側の文面で分類した。数は「入力 (試験のパッケージ) の数」(debug と release の二重は 1)。bench の参照解は `bench/tasks*/<課題>/reference.ksn` に課題の試験を足して `ksn test --both` (`fmt`・`fix` を通したあと)。

| 退避の理由 (KIR に下ろせない文面) | 前 | 後 | 備考 |
|---|---|---|---|
| テストが `Result` / `Option` の値で終わる (`本体の値の型が戻り値の型と合わない (Result<unit,..> / unit)`) | 5 参照解 (tasks_large の全 5 本、46 試験) | 0 | 試験の入力ではなく bench の参照解。下ろした |
| `String` の `==` が局所でない場所 (`*n == probe`・`p.name == probe`。`比較の両辺の型が違う`・`参照を通したフィールドの移動`) | 2 参照解 (inventory・vending) | 0 | 下ろした (VM の木走査への退避も減る) |
| 局所の構造体の `Vec` の欄への添字 `bag.items[i]` (`添字・for の対象は…`) | 1 (clif_vec) | 0 | 下ろした |
| 総称の型のインスタンスの `==` / Debug (`core.check.eq` の `型 A (bool)`) | 1 (clif_gen) | 0 | 下ろした |
| `spawn` の本体が値で取り込んだ `id` の番地 `&id` を取る (`move で取り込んだ id を本体が変更する形`) | 1 (print_line_threads) | 0 | 下ろした (変更しないスカラーだけ) |
| extern のコールバックにクロージャ式を渡す (`extern の関数ポインタ引数には関数名を指定してください`) | 2 (ffi_qsort・ffi_many) | 0 | 下ろした |
| `Vec<Option<u8>>` の `std.json.to_string` (`Option.to_json の型引数 T が決まらない`) | 1 (derive_json) | 0 | 下ろした |
| `core.ptr.add_const` | 1 | 0 | 下ろした |
| 所有物を持たない構造体・列挙型の `try_clone` (`try_clone の要素の型 … (入れ子の所有物か構造体)`・`メソッド try_clone`) | 1 (derive_try_clone) | 0 | 下ろした |
| `Option<i128>`・`Option<u128>` のペイロード (`型 i128 は Option / Result のペイロードに使えない`)、`u8.try_from_u128`、`successor` の受け手が 128 ビット | 9 | 9 | 残る (下の見積もり) |
| `Vec<Box<dyn Trait>>` (`alloc.vec.Vec.push の要素の型 cannot be laid out`) | 6 (box_dyn の周回 4 本・limit・g35_d) | 6 | 残る |
| `cmp` (`Option` / `Result` / 列挙型 / 利用者の `Ord`) | 3 | 3 | 残る |
| スカラーの `display_fmt(&mut f)` | 2 (fmt_edges・scalar_display) | 2 | 残る |
| `v.iter().count()`・反復子の値 (`メソッド count`) | 2 | 2 | 残る (`cmp` の入力と重なる) |
| `VecDeque.new` (`呼び出し alloc.collections.VecDeque.new`) | 2 (clif_deque の debug・release) | 2 | 残る |
| `std.sync.Mutex.new` (局所の Mutex。static だけ下りる) | 1 (clif_sync) | 1 | 残る |
| bindgen の `extern raw_sample_each` の引数の型が合わない (構造体の値渡し + コールバック) | 1 (bindgen_c_run) | 1 | 残る |
| 連鎖した `std.io.stdout().flush()` | 2 (test_both_strict・e9040_user_terms) | 2 | 意図して残す。E9040 の試験の「下ろせない形」の見本 (回避策つきの文面の試験が使う) |
| `abs` の重複シンボル (`ffi_dup_symbol`)・clang 無し (`release_build_without_clang...`) | 1 + 1 | 1 + 1 | 設計どおり E9040 (形の問題ではない) |

試験の入力ではない群 (ksn build が `native build was skipped` / `untrusted output: bundle` を出すもの。w/s5m6 取り込み後は E9040):

| 群 | 入力数 | 前 | 後 |
|---|---|---|---|
| stage0/tests/data (linear_ok 190 本ほか、`kasane.toml` を持つ dir) | 197 | 0 | 0 |
| examples | 18 | 0 (tutorial_bindgen は `libdemo` が無く lld の失敗。ライブラリの kvlib は実行ファイルなし) | 0 |
| perf | 8 | 0 | 0 |
| apps・selfhost・ui・examples の path 依存つき (kvapp・ui_demo・tutorial_ui・selfhost/*・apps/*) | 約 25 | lock の E9048 (この worktree の stdlib hash が lock と違う) で `ksn build` に届かず測れない。`native_ratio.py` の下限 (dev で 0) を信じる | 同左 |
| bench/tasks の参照解 (試験つき `test --both`) | 20 (fixture 付き・参照解のみの 12 は対象外) | 0 | 0 |
| bench/tasks_large の参照解 | 5 | 5 (全 46 試験が E9040) | 0 |

## 2. 下ろした形 (どれも `stage0/tests/m6lower.rs` と既存試験の期待の復元で VM との一致を確かめた)

- テストの末尾が `Result` / `Option` の値: `Err` / `None` ならそのテストだけ失敗 (`?` と同じ経路。`kir_lower_enum.rs` の `test_abort_on_failure` に切り出し、`kir_lower.rs` の本体の値の確認の前で呼ぶ)。
- `String` の `==` / `!=` の左右が `*x`・`&x`・`p.name` (局所から始まる欄): ヘッダの番地を読むだけで渡す (`kir_lower_check.rs` の `string_place_hdr`)。
- extern のコールバックに取り込みなしのクロージャ式 (`kir_lower_ffi.rs` の `fn_ptr_arg`。本体の関数の `FnPtr`。取り込みがあれば理由つきで断る)。
- `core.ptr.add_const` (`add` と同じ)。
- `bag.items[i]` (パーサが 2 段の名前を `Path` で出すので `vec_place` で `Path` も見る)。
- 総称の中で `Some(x)` で取り出した `&Option<u8>` の受け手の型を `recv_src` が戻す (`kir_lower_method.rs`)。`Vec<Option<T>>` の `to_json` の型引数が決まる。
- 総称の型のインスタンス (`Pair<bool,u32>`) の derive Debug・PartialEq: 欄の型パラメータを型引数で置き換え、関数の鍵をインスタンスごとにする (`kir_debug.rs`。以前は同じ名前の関数を使い回しうる形だった)。`core.check.eq` の型表の型が総称のまま残る欄は値の型から戻す。
- 入れ子の型引数を持つ集成体の名前に空白が入り (`Pair<Maybe<u8>, Pair<..>>`)、KIR のテキストが読み戻せなかった (E9067) のを直した (`kir_lower_agg.rs` の `intern_generic`)。
- `spawn` の本体 (値で取り込んだスカラーを `&id` で読むだけ。代入も `&mut` もない) (`kir_lower_coll.rs` の `closure_lit`、`scan_mut_borrows`)。
- 所有物を持たない構造体・列挙型の `try_clone` (値のコピーを `Ok` に。利用者が `try_clone` を書いた型は下ろさない)。

健全性: 下ろした形はどれも既存の IR の検査 (E9042)・検算器の経路を通る。E9040 を出さなくなっただけで、新しい命令・新しい型は足していない。

## 3. まだ E9040 に残る形と見積もり (手を付けていない)

1. `Option<i128>` / `Option<u128>` などの 128 ビットのペイロード (9 入力、`checked_*`・`try_from_*`・`successor`・`i128` の除算): `Pay` が 64 ビットの枠に tag を 1 bit 入れる表現で、128 ビットは入らない。`kir.rs` の `Pay` / `Ty::Opt`・`Res` の配置・`kir_llvm.rs`・検算器 (`kverify/`)・VM の値の表現を広げる必要がある。見積もり: 大 (1 枝。検算器の証明の見直しを含む)。
2. `Vec<Box<dyn Trait>>` (6 入力): `Box<dyn>` (2 語) を `Vec` の要素にできず (`elem_size`)、`self.items[i].grow()`・`for b in self.items.iter() { b.tag() }` の dyn 呼び出しの下ろしも要る。見積もり: 大 (`kir_lower_dyn.rs`・`kir_lower_coll.rs`)。
3. `cmp` (3 入力): `Option` / `Result` / 列挙型 / 利用者の `Ord` の `cmp`。`kir_debug.rs` の `need_eq` と同じ形の `need_cmp` (タグ → 欄、利用者の `cmp` の呼び出し) と、メソッド `cmp` の振り分けが要る。見積もり: 中 (1〜2 日)。
4. スカラーの `display_fmt(&mut f)` (2 入力): 既存の `push_display` (`Gen::new_sink`) で一時の `String` に書いてから `Formatter.push_bytes` へ渡す形が自然。一時の `String` の解放が要る。見積もり: 小〜中。
5. `v.iter().count()`・反復子の値 `let mut it = v.iter(); it.next()` (2 入力): 反復子は for・連なりの融合でしか下りず、値としては持たない。値の反復子の表現 (添字 + 範囲) が要る。見積もり: 中。
6. `VecDeque` (2 入力): `spec/stdlib/alloc/collections.sig` だけで Kasane の実装がなく (木走査の組み込み)、VM も木走査へ退避する。リングバッファを `alloc.raw.Buf` の上の Kasane で書く (`Vec` と同じ道)。見積もり: 中〜大 (stdlib 150 行ほど + sig + 試験)。
7. 局所の `std.sync.Mutex.new` (1 入力): static の Mutex だけ下りる (`kir_lower_sync.rs`)。局所は置き場 (フレームかヒープか。スレッドへ渡すとき番地が生きること) の設計が要る。見積もり: 中〜大。
8. bindgen の `raw_sample_each` (構造体の値渡し + コールバック + `*mut u8`) の引数の型の食い違い (1 入力): 原因は未調査 (`kir_lower_ffi.rs` の `vty != pt` の検査)。見積もり: 小〜中。
9. 連鎖した `std.io.stdout().flush()`: 回避策つきの E9040 の見本として意図して残す (`test_both_strict`・`e9040_user_terms`)。下ろすなら、E9040 の試験の見本を別の形へ替える。

## 4. 試験の戻し (w/s5m6 が E9040 に書き換えたもののうち、元の「動いて一致する」期待に戻したもの)

- `kir_native.rs`: `the_llvm_backend_compiles_vec_and_str`・`the_llvm_backend_monomorphizes_generic_types_and_functions` (下りないと失敗)、ffi の `ffi_both_ok` 系 3 本 (`ffi_structs`・`ffi_many`・`ffi_qsort`) は下りないと失敗。
- `kir_native_float_fmt.rs`: `native_print_line_threads_do_not_tear` (下りないと失敗)。
- `cache_incremental.rs`: `derive_json_round_trips_and_builds_alike` (`test --both` が 2 本通る・ビルドの出力が `ksn run` と同じ)・`derive_try_clone_runs_and_builds_alike` (同)。
- `tooling.rs`: `ptr_add_const_and_cast_const_keep_const_and_run_in_both` (`ok (both: llvm)`)。
- 新規 `m6lower.rs` 5 本 (Result で終わるテスト・String の `==`・Vec の欄の添字・Vec<Option<u8>> の json・総称の `check.eq` と spawn)。
- 残している E9040 の期待: 上の「残る形」(`i128` 系の `tooling.rs`・`kir_native.rs` の `clif_deque`・`box_dyn`・`cache_incremental.rs` の `clif_sync` (Mutex.new)・`bindgen_c.rs`・`tooling.rs` の `cmp`・`display_fmt`・`count` の各試験)。下ろせたら、それぞれの E9040 の期待を「動いて一致する」へ戻す (コメントの「下ろせるようになったら…」の位置)。

## 5. 確かめ

- `cargo check --release` / `--release --no-default-features --bins`: 通る。
- `tests/engine_compare.py --floor tests/vm_fallback_floor.json`: 不一致 0 (ref_timeout は上限より少ない旨の注記のみ)。
- `par_test.py --tier fast --profile dev-fast --jobs 4`: 1579 passed, 3 failed。ui_parity は既知 (対象外)。`wrapping_types` は下りるようになって期待の文言 (`bundle fallback 0`) が合わなくなっていたので `both: llvm` に直した (直後 8 passed)。`net_async` の windows_and_wasm は単体で通る (並列時の揺れ)。
- 対象外の既知の失敗: cache_incremental の kvapp_test_both_is_llvm_not_bundle・llvm_builds_of_real_packages_match_run、packages の two_package_example...、ui_parity (lock E9048・path 依存。この worktree の環境要因)。

## 6. 第 2 次 (w/m6lower の続き。dev 取り込みは済み = 既に最新)

決定 (利用者): E9040 になる形を試験でも 0 にしてから dev へ取り込む。小さい順 (8・4・3・5・7・6) に進めた結果。

### 6.1 形ごとの前 → 後

| 形 | 前 | 後 | 下ろし方 |
|---|---|---|---|
| 8. bindgen の `raw_sample_each` (包みが関数引数をコールバックへ転送) | E9040 (`extern raw_sample_each の引数の型が合わない (Unit / FnPtr)`) | 下りる | 原因: 関数項目 `sample.main.cb` を渡された包み `sample.sample_each(r, f, user)` の引数 `f` は、呼び先が静的に決まる局所 (`Kind::Closure`、値は Unit) として単相化されており、`fn_ptr_arg` が局所を値 (`lw.expr`) で読んで Unit になっていた。取り込みが無ければ `Op::FnPtr { callee: key }` を渡す (`kir_lower_ffi.rs` の `fn_ptr_arg`)。取り込みがあれば理由つきで断る |
| 4. スカラーの `display_fmt(&mut f)` / `debug_fmt(&mut f)` | E9040 (メソッド display_fmt は対象外) | 下りる (整数・bool・char。浮動小数は `need_display` / `need` が許す範囲) | 一時の `String` ヘッダ (24 バイト) へ `push_display` と同じ表示の関数 (`Gen::new_sink`) で書き、`core.fmt.Formatter.push_bytes(&mut f, bytes)` へ渡す。結果は `push_bytes` の `Result<(), core.fmt.Error>` (収まらなければ Err で何も書かない。VM と同じ)。一時のバッファとヘッダは解放。char の Display は `String.push` (`string_push_char` に `own_rt` を足した)。受け手の型 (char と u32 の区別) は呼び先の欄の型表から (`kir_lower_scalar.rs` の `recv_local_src`)。`kir_lower_check.rs` の `scalar_fmt_call` |
| 3. `Option` / `Result` / 列挙型 / 利用者の型の `cmp`・`partial_cmp`、整数の `partial_cmp` | E9040 | 下りる | `kir_debug.rs` の `Gen::need_cmp`: 型ごとの順序の関数 `(a, b) -> usize` (0 小・1 等・2 大。`ksn.bs.cmp` と同じ表現)。整数・bool・char・`&str`・`String` (`ksn.bs.cmp`)・`Option` / `Result` (タグが偽の枝が小さい。同じ枝ならペイロード)・派生の `Ord` (構造体は欄順、列挙型は宣言順の変種のあと欄順)・手書きの `cmp` (枠のバイトへ値を置いて参照で呼び、戻りの `Ordering` のタグを 0/1/2 へ)。`agg_eq` も手書きの `eq` を呼ぶ形に (入れ子の `Option<t.P>` の `==`)。呼び出し側は `agg_cmp_call` (`kir_lower_check.rs`) が 0/1/2 を `Ordering` (`partial_cmp` は `Some`) にする。所有物を持つ型は値渡しで所有が移るので対象外のまま |
| 5. `v.iter().count()` と局所の値の反復子 (`let it = v.iter(); it.next(); it.count()`) | E9040 | 下りる | `core.slice.Iter<T>` を「残りの要素の fat `{ptr, len}`」(スライスと同じ表現。`Kind::Slice`) にし、`iter()` は `as_slice` と同じ、`count()` は len、`next()` は先頭の値を `Some` に包んで ptr を要素幅だけ・len を 1 つ進める (`kir_lower_str.rs` の `slice_next`。`Option<&T>` のペイロードは参照先の値 = T のスカラー)。`for` と `core.iter.*` の連なりは従来の経路 (影響なし) |
| 6. `VecDeque` | E9040 (`alloc.collections.VecDeque.new`) | 下りる | `alloc.vec.Vec` の上に Kasane で書いた (`spec/stdlib/alloc/collections.ksn` / `.ksnr`。型の欄は `items: Vec<T, A>` 1 つに変更、sig の関数宣言を本体へ移した、`natives.rs` の `VecDeque.new` を外した、`stage0/src/kverify/kir_intrinsics.rs` を `spec/tools/gen_intrinsics.py` で作り直した)。先頭の出し入れは O(n) (木走査の組み込みと同じ)。リングバッファ化は性能の話で、必要になってからでよい |
| 7. 局所の `std.sync.Mutex.new` | E9040 | **残る** (未着手) | 下の 6.2 |
| 2. `Vec<Box<dyn Trait>>` | E9040 | **残る** (未着手) | 下の 6.2 |
| 1. 128 ビットの `Option` / `Result` ペイロード | E9040 | **残る** (未着手) | 下の 6.2 |

### 6.2 残る形 (E9040 のまま) と見積もり・設計メモ

- 7. 局所の `Mutex.new` (clif_sync): static の `Mutex` の置き場 (`kir_lower_sync.rs` の大域のバイト列: 旗 + `pthread_mutex_t` (+16) + 値 (+8 または +80)) と同じ並びのブロックを局所に持つ形が自然。設計の分かれ目は置き場: (a) フレーム (`FrameBytes`) ならスレッドへ参照で渡せるが、`m` の値渡し (返す・構造体に入れる) で番地がぶら下がる。(b) ヒープなら Mutex の `Drop` (`pthread_mutex_destroy` + `HeapFree`) を `m` のスコープの終わりへ足す必要がある。局所の型 `std.sync.Mutex<T>` を `conv_t` が `Ty::Ptr` に写す (`Kind::Mutex` 新設) ところから要る。見積もり: 中〜大 (1 日)。(a) を「`m` の使い道が `m.lock()` の受け手と `&m` だけ」に限る走査つきで始めるのが最小。
- 2. `Vec<Box<dyn Trait>>` (box_dyn の周回 4 本・limit・g35_d、6 入力): `Box<dyn>` は 2 語 (データ番地 + vtable) で、`Vec` の要素の幅 (`elem_size`) が 8 までのスカラー/集成体の前提。`Vec<(ptr, ptr)>` として 16 バイトの要素を持つ道 (`Kind::Vec(Some(Ty::Agg(box_dyn)))`) と、`self.items[i].grow()` / `for b in self.items.iter() { b.tag() }` の dyn 呼び出し (要素の場所から `{data, vtable}` を読んで `kir_lower_dyn.rs` の呼び出しへ) と、`Vec` の drop が各 `Box<dyn>` の drop (vtable の drop スロット) を呼ぶ形が要る。見積もり: 大 (`kir_lower_dyn.rs`・`kir_lower_coll.rs`・drop の生成。1 枝)。
- 1. 128 ビットのペイロード (9 入力): `Pay` は 64 ビットの枠に tag を 1 bit 入れる表現 (`kir.rs` の `Pay` / `Ty::Opt`・`Res` の配置)。128 ビットを入れるには `Ty::Opt` の表現を「tag バイト + 16 バイトの値 (24 バイト)」のような集成体へ広げ、`kir_llvm.rs`・VM (`vm/compile.rs` の `opt_shape`・`LoadOpt` / `StoreOpt`)・検算器 (`kverify/` の Opt の規則と E9072 の証明)・`kir_exec.rs` を同時に直す必要がある。値の表現を広げるので検算器の証明の見直しを含み、この枝では手を付けない。見積もり: 大 (専用の 1 枝、検算器の再証明つき)。
- 9. 連鎖した `std.io.stdout().flush()` は意図して残す (E9040 の見本)。`abs` の重複シンボル・clang 無しも設計どおり。

### 6.3 試験の戻し (第 2 次)

- `bindgen_c.rs`: `bindgen_c_calls_the_c_library_the_same_in_run_and_native` を、実行ファイルができて出力が `run` と一致することを必須にした (E9040 を許す緩みを外した)。
- `fmt_fix.rs` の `formatter_edge_cases_run_natively` と `tooling.rs` の `scalar_display_and_derived_methods_run_in_both`: `test --both` が通り `(both: llvm)`。
- `tooling.rs`: `str_slice_option_result_sig_methods_run_in_both`・`derived_cmp_and_iter_count_boundaries_run_native`・`derived_comparisons_use_nested_user_impls_and_declared_variant_order` を `(both: llvm)` の一致に戻した。
- `kir_native.rs` の `the_llvm_backend_runs_vecdeque_like_the_interpreter`: ネイティブの出力が VM と一致することを必須に (debug・release)。
- まだ E9040 を期待する試験 (残る形の分): `cache_incremental.rs` の `the_llvm_backend_compiles_mutex_lock_and_guard` (局所の Mutex)、box_dyn 系、128 ビット系 (`tooling.rs` の `i128_u128_checked_and_wrapping_native`・`test_both_stops_with_e9040_when_llvm_cannot_build_128_bit_integers`・`test_both_stops_with_e9040_when_llvm_cannot_lower_a_test`・`clif_128_bit_integers_are_native_only_where_supported`、`kir_native.rs` の `test_i128`)、連鎖した `flush` の見本 (`test_both_strict`・`e9040_user_terms`)。
- `spec/tools/check_all.py` の G8 (`cache_incremental.rs::release_build_does_not_fall_back_to_the_bundle_but_debug_does` が無い) はこの枝の前からの失敗 (w/s5m6 の書き換えで試験名が変わったのに guarantees.toml が古い。取り込み側で直す)。

## 7. 第 3 次 (dev 取り込み後。7・2・1 の 3 つ)

### 7.1 取り込み後の宿題

- dev (a019cc8d、w/s5ptr の型つきの Ptr) の取り込み: 衝突は `kir_lower_coll.rs` (Slice / `core.slice.Iter` / `iter()` / `count()` は `fat_of_elem`・`hdr_view_of` に合わせて両方の意味を残した) と `kir_lower_strord.rs` (`cmp_fn` を `pub(super)` にして `Ty::Ptr(0)`)。バンドル廃止側が書いた `Ty::Ptr` (untyped の旧形) は `Ty::Ptr(0)` に直した (`kir_debug.rs`・`kir_lower_check.rs`・`kir_lower_str.rs`)。
- (i) `spec/tools/check_all.py` の G8: `spec/guarantees.toml` が指す `cache_incremental.rs::release_build_does_not_fall_back_to_the_bundle_but_debug_does` は w/s5m6 が `build_stops_with_e9040_instead_of_bundling_in_debug_and_release` (デバッグ・リリースの両方で E9040) へ書き換えて名前が変わっていた。指す先を今の試験にした (保証の中身は強くなっている: 退避の廃止)。`ALL CHECKS PASSED`。
- (ii) `tests/ksnr_roundtrip.py --strict`: 古い `.ksnr` は `spec/stdlib/alloc/collections.ksnr` の 1 本だけ (VecDeque を Kasane で書いたあと)。`--write` で作り直し、`--strict` は通る。
- (iii) `python3 -I spec/tools/gen_intrinsics.py --check`: 通る (書き換え 0)。

### 7.2 前 → 後

| 形 | 前 | 後 | 下ろし方 |
|---|---|---|---|
| 7. 局所の `std.sync.Mutex.new` | E9040 | 下りる (debug・release とも VM と同じ出力) | `let m = std.sync.Mutex.new(v)` を、フレームの `[旗 8][値 +8 / +80][mutex +16]` (static の Mutex と同じ並び) のブロックへ値を置き `ksn.thr.minit` で初期化する **値なしの局所** (`Kind::Mutex { blk, elem, val_off }`、`kir_lower_sync.rs` の `local_mutex_let`) にした。`m.lock()` の受け手だけに使える (`local_mutex_call`: `MLOCK` → 値の場所の `&mut T`、ガードは static と同じ `register_unlock`)。局所の値は Unit なので、返す・構造体へ入れる・`&m` を渡す・スレッドへ渡す形は型が合わず下ろせず E9040 のまま = 番地はフレームの寿命の中だけで、ぶら下がらない。`Drop` (`pthread_mutex_destroy`) は要らない (フレームの領域は関数を出れば消える)。値は 64 ビット以下のスカラーか所有物を持たない構造体 |
| 2. `Vec<Box<dyn Trait>>` | E9040 (`Vec.push の要素の型 cannot be laid out`) | 下りる (box_dyn の周回・limit・ASan とも) | 原因は 2 つだけだった: (a) `elem_src` (`kir_lower_ext.rs`) が `dynbox<Tr>` を型表の型へ戻せず、Kasane 版 `Vec.push` / `len` の単相化で要素の型が決まらなかった → `Box<dyn Tr + 'static, System>` へ戻す。(b) 単相化の鍵に `dyn Tr + 'static` の空白が入り、release の KIR のテキストが読み戻せず E9067 → 鍵の空白を `_` にした (`kir_lower_mono.rs`)。`Box<dyn>` は既に 16 バイトの集成体 `dynbox<Tr>` `{ptr, vt}` なので `Vec` の要素にそのまま置け、`self.items[i].grow()`・`for b in self.items.iter() { b.tag() }` の dyn 呼び出しと drop の補助関数 (`dyn.call.*`・`dyn.drop`) は変えていない |
| 1. 128 ビットの `Option` / `Result` ペイロード | E9040 (`型 i128 は Option / Result のペイロードに使えない`) | 下りる (`checked_*`・`successor`・`try_from_u128`・Debug・`==`・`unwrap`・`match`・`map` など。VM と機械語が一致) | 下の 7.3 |

### 7.3 128 ビットのペイロード (設計と健全性)

方針: `Pay`・`Ty::Opt` / `Res` の値の表現 (64 ビットの枠 + タグ 1 ビット) は広げない。広げると kir_exec・VM・kverify の値 (i128 1 個) が 129 ビット以上を持てず全部を直すことになる。代わりに、ペイロードを 16 バイトの包み集成体 `{ v: i128 }` (`i128w`) / `{ v: u128 }` (`u128w`) (`AggTab::wide128`) にする。集成体のペイロードは既に全実行系が持てる (kir_exec・VM は「置き場の添字」、LLVM は枠 `i129`)。つまり `Option<i128>` は `Option<i128w>`。

- 型: `pay_of` (`kir_lower_agg.rs`) が `i128` / `u128` を包みへ写す。`AggTab::wide_inner` が包みなら中身の型を返す。
- 値: `Lw::emit` (`kir_lower.rs`) が `Some` / `Ok` / `Err` の前で `wide_in` (`Make` で包む)、`Payload` の後で `wide_out` (`Field` で中身) を自動で入れる。`unwrap`・`match`・`map`・`and_then` などの個々の下ろしは変更なしに 128 ビットの値として扱える。
- 演算: `Op::Checked` は 64 ビットの枠なので使わず、`checked_wide` (`kir_lower_enum.rs`) が折り返し (`Mode::Wrap`) と比較で溢れを判定する。add/sub は符号付きなら b の符号で結果の動く向きを見る、mul は `a == 0` / 符号付きで `a == -1` を先に分けて `(a*b)/a == b`、div/rem は `b == 0` と符号付きの `MIN / -1` を先に分岐で除いてから `Mode::Trap` の除算 (検算器は div/rem の Wrap を拒む)。`successor` は `checked_wide(Add, x, 1)`。
- 表示・比較: `kir_debug.rs` の `need` / `need_eq` に包みの腕を足した (中身を `Field` で取り出して整数の関数へ。キーは `.wide` — `.w` は LLVM が付ける補助の名前と衝突した)。
- 変換: `u8.try_from_u128(x)` などの 128 ビット元から 64 ビット以下の宛先は `Op::Conv` が無いので、範囲内を確かめてからフレームの 16 バイトへ書いて宛先の型で読み直す (リトルエンディアン。u128 の上限は i128 の定数に入らず -1 になるので宛先の最大をそのまま使う)。
- 健全性: 新しい命令・型は足していない。包みは通常の構造体なので、検算器 (E9042・E9072・型つきの Ptr の規則) の既存の規則を通る。Option<集成体> の読み書きは既存の `Load` / `Store` / `Some` / `Payload`。kir_exec との一致は engine_compare で確かめた。
- 試験: `m6lower.rs::checked_128_bit_ops_agree_at_the_overflow_edges_in_vm_and_native` (符号付き・符号なしの add/sub/mul/div/rem の溢れの境界 24 通り + unwrap・match・successor) と、E9040 を期待していた `tooling.rs` (3 本)・`kir_native.rs::min_rem_*` を「VM と機械語が一致」に戻した。`kir_lower.rs` の拒否の例は `checked_abs` (128 ビットは対象外のまま) に替えた。

### 7.4 まだ 128 ビットで下りない形

`checked_neg` / `checked_abs` / `checked_shl` / `checked_shr` (`checked_extra` が 64 ビット以下に限る)、宛先が 128 ビットの `try_from_*` (`Result<u128, _>`)、`parse` の 128 ビット (`ParseInt` が 64 ビットまで)、Vec の要素・構造体の欄の `Option<i128>` の Display/Debug の入れ子の深い形。いずれも E9040 (理由つき) のまま。

### 7.5 Mutex の残り

スレッドへ `&m` を渡す形・`Arc<Mutex<T>>`・返す形は局所の値なしの設計では下りない。必要になったらヒープに置く (`Drop` で `pthread_mutex_destroy` + 解放) 設計へ広げる (見積もり: 中。`Kind::Mutex` を所有の値 (`Owned::Val`) にして `drop_value` に足す)。

### 7.6 dev 取り込みで出た退行 (未解決。fast の結果)

`par_test --tier fast --profile dev-fast` の失敗のうち、試験の見本が下りるようになっただけのもの (`build_reasons`・`kverify_lowered`・`toolchain_trust`) は、連鎖した `std.io.stdout().flush()` の見本へ替えて直した。残る失敗は dev の型つきの Ptr (w/s5ptr) との取り込みで出た退行で、128 ビット・Mutex・Box<dyn> とは無関係:

- `tooling.rs::derived_cmp_and_iter_count_boundaries_run_native` (局所の反復子 `let mut it = v.iter(); it.next()`): `slice_next` (`kir_lower_str.rs`) が ptr を要素幅だけ進めた組を `Make` し直すと、`kir_ptrtype::legalize` が `ptr.add` の結果を `One` の区域 (`ptr#3`) と推測して別の `fat` (agg#7) を作り、スロットの `fat<u32>` (agg#9) への store が「store の被演算子の型が合わない」になる。直し方の候補: 反復子の値を `{ptr (動かさない), len, pos}` にして、`next` は `index.check pos < len` つきの要素の番地 (Vec の添字と同じ型つきの道) で読む。見積もり: 小〜中。`KSN_DUMP_BAD=1 ksn kir <fn>` で検査に落ちた関数の KIR を stderr に出せる (この枝で足した診断用)。
- `kir_notes_native.rs` の `struct_field_vec_ref_return_works_in_native`・`json_and_vec_ref_together_in_native` (`fn all(self: &Store) -> &Vec<String> { &self.notes }`): `本体の値の型が戻り値の型と合わない (ptr / ptr#3)`。dev では通る形なので、取り込みの解決 (または dev との差分) のどこかで戻り値の型が型つきになる。未調査。
- `ui_parity` は指示どおり直さない。
