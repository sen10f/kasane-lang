# w/s5m4: 意味の基準 T2 (spawn は JoinHandle をそのまま返す) と設計_VM一本化 M4

状態: **未検証** (方針の変更で、実装と機械的なコーパスの書き換えだけを済ませた。`cargo build --profile dev-fast`・`cargo check --release --no-default-features --bins` は通る。通した試験は `threads` (25 本)・`spawn_send`・`conformance --only T2` (2/2)・`doc_examples.py` だけで、`--tier fast`・`run_tests.py`・`check_all.py`・`ksnr_roundtrip.py --strict`・`engine_compare.py`・`kir_native` 系・`check_diag`・`fmt_fix` は未実行)。

## 何をなぜ

- `std.thread.spawn` / `spawn_deep` の署名を `-> std.thread.JoinHandle<T, A> uses [alloc, thread, E] panics may` に変えた (旧: `-> Result<JoinHandle<T, A>, SpawnError<F>> ... panics P`)。失敗はどの実行系でも `spawn failed: ...` の panic (101)。VM・ネイティブはもともと KIR の `ksn.thr.start` が失敗で 101 だったので、下ろしを `Result` で包まなくした (`kir_lower_thread.rs`)。木走査 (`natives.rs`) は失敗しない。Rust の `thread::spawn` と同じ形 (T2)。
- `panics P` を `panics may` にした理由: spawn 自体が失敗で panic しうるので、閉包の panic `P` をそのまま写せない。閉包の panic は join したスレッド側 (T1 でプロセスごと 101) で起きる。型パラメータ `P` は `FnOnce<(), T, E, P>` の境界にだけ残る。
- 取り除いたもの: `std.thread.SpawnError` (`thread.sig`・`kir_lower_agg.rs` の `STD_TYPES`/`spawn_err`/型の下ろし、`kir_lower_panic.rs` の Debug の特例、`kir_lower.rs` の「SpawnError から取り出した閉包の呼び出し」を `unreachable` にする特例 → 下ろせない形として退避する従来の経路だけにした)、`KSN_TEST_SPAWN_FAIL` (`natives.rs`・`threads.rs` の試験 `threads_spawn_failure_hands_the_closure_back`・`stage0/tests/data/threads/spawn_fail.ksn`)。試験用の切り替えは新設していない (w/b4gate の作法に従う必要が出たら debug / test-hooks だけに作る)。
- B4 (コンビネータ禁止): 書き換えは `Ok(h) => h` の `match` を外して束縛へ直すだけで、`map`/`and_then` 等は使っていない。

## 書き換え

- `.ksn`: 87 本 (テスト入力 `stage0/tests/data/**`・`docs/borrow_rules/K10_*`・`apps/todo`・`examples/{threads,shortener}`・`bench/tasks/thread_sum`)。`match spawned { Ok(h) => … Err(…) => … }` を `let h = spawned` や本文の直書きに、`.unwrap()` を外し、`panics never` の呼び出し元を `panics may` に広げた (E4002 を `ksn fix --weaken` 相当で。unsound の入力は期待の診断が変わらないよう `fix` を使わず該当の関数の宣言だけ手で広げた)。
- `.ksnr`: `examples/threads`・`examples/shortener`・`apps/todo` を手で、`bench/tasks/thread_sum`・`spec/conformance/T2` は `tests/ksnr_roundtrip.py --write` で。`bench/tasks/thread_sum/task.json` の「スレッドを作れなかったら 0 を返す」を外した (`rust/` 側の参照解は `Builder::spawn` のままで、言語間の対応は未確認)。
- Rust 試験の埋め込み文字列: `threads.rs`・`sec_deps.rs`・`spawn_send.rs`・`suspend.rs`・`suspend_native.rs`・`process.rs`・`vm_lower_static.rs`・`kir_native_float_fmt.rs`・`kir_lower3.rs`・`kir_inline_depth.rs`・`kverify_depth.rs`・`heap_limit.rs`・`depth_explicit.rs`。`sec_deps.rs` の `a.start` / `a.waiter`、`suspend.rs` の `suspend_thread_join_ok` は `panics never` を `may` に直した。
- 文書: `spec/language.md`・`チートシート.md`・`docs/en/cheatsheet.md`・`docs/borrow_rules.md` (日英)・`ALPHA.md` / `ALPHA.en.md`・`docs/known-limitations.md` / `docs/en/known-limitations.md`・`docs/engine-matrix.md` を書き換えた。`docs/spec-provisional.md` (2026-11-25 の履歴の行)・`docs/design/*`・`CHANGELOG.md` は触っていない。
- 書き換えは機械的な変換器 (一時のスクリプト、リポジトリには入れていない) で行い、`ksn fix` には足していない。`match` の `Err` の腕は利用者の意図 (消費・退避) を持つので、機械で外すと意味が変わる場合がある。fix 化するなら「`Ok` の腕だけが `h` を使う / `Err` が panic か閉包の呼び出しだけ」の形に限る。

## 適合試験

`spec/conformance/T2/spawn_join` (join の結果が受け取れる)・`spawn_linear` (線形値を閉包が消費)。dev-fast の VM とネイティブで 2/2 ok を確認した。spawn 失敗の panic そのものの試験は、失敗を起こす手段 (表を満杯にする・rlimit) が重いので未作成。

## 設計_意味の基準.md の表の行 (取り込み側が写す)

T2 の「今との違い」の欄 → `直した: spawn は JoinHandle をそのまま返し、失敗は全実行系で panic (101)。SpawnError・KSN_TEST_SPAWN_FAIL は取り除いた。`
設計_VM一本化.md の表 8 → 「済み (M4)」。決定 (10) は取り消し済み。

## 各文書の文面 (CHANGELOG・設計書に取り込むもの)

- CHANGELOG (日): 「`std.thread.spawn` / `spawn_deep` の署名を `JoinHandle<T, A>` を直接返す形にした (`Result`・`SpawnError` を廃止)。失敗は全実行系で `spawn failed: ...` の panic (101)。宣言は `panics may`。木走査の試験用の旗 `KSN_TEST_SPAWN_FAIL` を取り除いた。意味の基準 T2・VM 一本化 M4。」
- CHANGELOG (英): "`std.thread.spawn` / `spawn_deep` now return `JoinHandle<T, A>` directly (no `Result` / `SpawnError`). A failure to create a thread panics (exit 101) on every engine; the declaration is `panics may`. The tree walker's test flag `KSN_TEST_SPAWN_FAIL` is removed. Semantic baseline T2, VM unification M4."
- 設計_改修計画.md 段 5: T2 を済みに。設計_書き方の想定例.md 517 行の `SpawnError<F>` の記述は古くなった (未更新)。

## 公開 API・lock の変化

- `std.thread.spawn` / `spawn_deep` の署名と `std.thread.SpawnError` の削除は stdlib の hash を変える。全パッケージの `kasane.lock` の `premise stdlib` が変わる (`ksn lock --diff` で 80 本中 23 本が表示)。lock は書き換えていない・accept していない。取り込み側は `ksn lock --upgrade` が要る。
- `ksn lock --diff` に出る E9060〜E9071 (起点 c6cdf967 の時点から出ていたものと区別していない。spawn に無関係の型が多く、他の枝・起点の状態の可能性が高い): E9061 `parse.Outcome` / `parse.err.Error` (selfhost の 7 本)、E9061 `ui.event.Event` (ui/kasane・examples/ui_demo・tutorial_ui ほか 6 本)、E9071 `ui.tree.Tree.{parent_of,find_key,commit}`・`ui.layout.Tree.layout_at`、E9060 `extern:dep.write` (リンク名)。spawn の署名の変化に由来する公開 API の変化は、spawn を公開 API に出すパッケージ (`apps/todo`・`examples/shortener`・`examples/threads`) が無いので、lock の記録には出ない。

## 残り・要確認

- 未検証の試験の一式 (上記)。特に `threads`・`kir_native*`・`engine_compare`・`ksnr_roundtrip --strict` (unsound の入力は `.ksnr` が無いので対象外のはず)・`fmt_fix` (書き換えた test data が整形の不動点か。`let h = spawned` の形は冗長だが fmt は通る見込み)。
- `threads` は最初 4 本失敗 (`let X = match … Err(…) { …複数行… }` の変換漏れ) だったが、手で直して 25 本通った。
- `docs/spec-provisional.md` の 2026-11-25 の行・`設計_書き方の想定例.md` の `SpawnError` の記述は未更新。
- `ksn fix` による `Result` の `match` の自動除去は足していない。
- tree-walk の `Val::Join` の返し方 (`ok(...)` を外した) は `natives.rs` だけ。`interp.rs` 側の `Err` の分岐は無いことを grep で確認したのみ。
