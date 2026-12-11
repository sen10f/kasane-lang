写し未済 (w/mlast)

# w-mlast: M-last 木走査インタプリタの削除

## 何をなぜ

設計_VM一本化.md の M-last を 1 つの枝で済ませた。木走査 (`--engine=tree`) の最後の利用者は `ksn run` / `ksn test` の退避だったので、設計書の方針 (行 4: 塞ぎ終えたら退避の枝を消し、下ろせない形は診断で止める) に従い、「下ろしてから廃止」はコーパス (examples・perf・bench 参照解・engine_compare の全群) で VM の退避が 0 件 (`tests/vm_fallback_floor.json` の `skip` は 0) なので済んでいるとし、退避せず止める形にした。

### 退避が起き得た形の扱い
- 退避の原因は VM / KIR に下ろせない形 (`d3_table.rs` の理由の表の 178 行はこの下ろしの理由の分類で、木走査とは無関係。`ksn check --native` の W9040・E9041 の分類に使われ続ける)。下ろせない形は `ksn run` が `ksn: E9040: this program does not lower to the VM engine, so it cannot run: <理由>` で終了コード 1、`ksn test` は下ろせないテストだけを `FAILED: E9040: ...` にして残りは走る。`ksn build` の E9040 (M6) と同じ理由の文面。
- 退避の形で試験が残していたもの (`&mut &mut u32`・`sub` の要素が配列・配列の配列の写し・`move` で取り込んだ c・ピンが 2 つ以上の static・型の違う cast の後の add など) は、「木走査では走るが VM は断る」の試験を、「VM が理由つきで E9040 で止める (走らせない)」の試験に直した。
- 手書き `Drop` のパッケージを `--engine=tree` で拒む特例 (`has_user_drop`) は不要になり消した。

### 木走査に依存していた機能
- 実行: `cli.rs` の `cmd_run` / `cmd_test` から木走査の枝を削除。`--engine=tree`・`KSN_ENGINE=tree` は廃止を告げて終了 2。`--engine=vm` は何もしない。`--engine=both` (`ksn test` だけ) は `--both` と同じ (VM 対 LLVM)。`ksn run --engine=both` は終了 2。
- 内部コマンド `_exec` (バンドル廃止後の死んだ道)、`dev-run` / `dev-test` (試験用の開発コマンド) を削除。
- デバッガ: `debug.rs` (1643 行) の木走査版 (`Debugger`・`Frontend`・`Term`・`Dap` の木走査用の部分) を削除し、VM 版 (`vm/run/dbg.rs`) への入口・`Target`・式の構文の許可リスト (`check_pure`)・`debug_callable_def`・DAP の入出力だけが残った (267 行)。`ksn debug --engine=tree` は終了 2。
- const の評価は先に kir_exec に置き換え済み (CONST_FN の免除は撤廃済み、STATIC_FN の免除は残るまま)。木走査側の const 評価の定数 (`STEP_LIMIT_MSG` など) は参照が無く消えた。
- `interp.rs`・`value.rs`・`task.rs`・`net.rs`・`process.rs`・`ffi_interp.rs` を削除。`natives.rs` は検査器・KIR が使う部分だけを残した: `NATIVE_NAMES` (検査器の組み込み名の表)・`known_num`・`os_random`・`ENTROPY_FAILED`・`io_kind_name`・`DEADLOCK_*` の文言 (KIR の下ろしと LLVM のランタイムが使う。`rt_semantics.rs` が固定)・`py_float`・`py_float32`・`unhex`・`parse_int`・`ptr_tag`・`KASANE_VEC_BASE`・`KASANE_STRING_BASE`。
- `ffi.rs` の木走査用のコールバックの入口 (`set_callback_handler`・`HANDLER`) を削除 (VM のスロットだけ)。
- perf/vm_compare.py・perf/vm_readiness.py は基準 (木走査) が無くなったので削除 (どちらも CI・run_tests.py から呼ばれていない)。

### 試験
- `--engine=tree` を基準に VM を比べていた試験は、`--engine=vm` の結果を期待値 (assert の値) とネイティブの結果に照らす形にした (緩めていない: ネイティブとの一致・期待値の assert は残る。VM と木走査の一致の行は VM どうしの比較になるので実質消えた)。VM と kir_exec の一致は `tests/engine_compare.py` が全群で見る (木走査ではなく kir_exec が基準)。
- `vm_parity.rs` (木走査との一致を examples・perf・試験ファイルから取り出した 150 本超で見るもの) は、examples・perf が VM で停止せず通ること・`--engine=both` が VM 対 LLVM で一致すること・std.net の VM 実行に縮めた (試験ファイルから取り出す部分は kir_exec との照合が engine_compare にあるので消した)。
- 範囲 (`[scope]`) の「木走査は照合なしでは走らない」試験 4 本 (scope_fs・scope_env・net_more・process の各 1。範囲の照合は VM とネイティブの試験が残る) は対象 (木走査) が無いので削除。
- `vm_fallback.rs` は退避の試験から E9040 で止まる試験に作り直した。
- `tests/engine_compare.py`・`tests/conformance.py` の退避検出を `vm engine skipped` から `E9040` に変えた。

## 残り (この枝で書き換えていない文書)
CHANGELOG・設計書・日英の文書には手を付けていない。取り込み側で次を直す:
- `docs/engine-matrix.md`: 「木」「デバッガの木走査版」の列と注、行 89 の `--engine=tree`・`--engine=both` の説明、`[scope]` の行の「木走査」の欄。
- `docs/design/設計_VM一本化.md`: M-last を済に。M3〜M6 の表の行 3・4 (退避・`--engine=tree`) の「M-last」を済に。5 章の「木走査版を消す前に残るのは最後の 2 項目」。
- `README.md`・`README.en.md`・`ALPHA.md`・`ALPHA.en.md`・`CLAUDE.md` (アーキテクチャの「木走査インタプリタ (`interp.rs` / `natives.rs` / `value.rs`、`--engine=tree`) は廃止予定」の行と `natives.rs` の説明)・`チートシート.md`・`docs/en/cheatsheet.md`・`docs/known-limitations.md`・`docs/en/known-limitations.md`・`spec/language.md` の `--engine=tree` / `KSN_ENGINE` / 退避の記述。
- `docs/design/設計_意味の基準.md`: 「インタプリタ (木走査) == ネイティブ」を「VM == ネイティブ」に (設計書 3 章の仕様反映)。
- ソースの注釈に「木走査」と書いた箇所が約 150 か所残る (動作には関係しない。歴史的な説明)。

## 検証
- `cargo check --release`・`--release --no-default-features --bins`: 通る。
- `par_test.py --tier fast` / `--tier slow`: 報告に記載。
