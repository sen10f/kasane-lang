# w-s5dbg: VM デバッガの後回し (5 章) と 7.5 のチャネルの端の取り込み

枝 `w/s5dbg` (起点 c6cdf967)。実装だけ。全試験・par_test・check_all は回していない。

## 何をなぜ

### 7.5 チャネルの端をタスクの閉包に取り込む形 (`kir_lower_task.rs` の `closure_of`)

`std.task.spawn` の閉包は `spawn_arg = true` で下ろすので `move tx` / `move rx` を取り込めたが、`block_on` / `block_on_threads` の根の閉包は `false` で、`Receiver` を渡すと「capture の rx は解放の要る値を持つので段階 1 の対象外」(d3_table 行 133) で木走査へ退避していた。木走査は 1 本のワーカーなので、送り手と受け手が別タスクの形は「全員待ち」の 101 になっていた。根の閉包も一度だけ走り本体が取り込みを所有して落とすので、spawn と同じ扱い (`spawn_arg = true`) にした。`closure_of` の引数 `spawn` は「参照を取り込めない」検査だけに効く。

- 確認 (手元で 1 本): `cargo test --profile dev-fast --test vm_task_mt chan_ends` と `vm_task_mt` 全体 (9 本) が通る。VM・ネイティブとも 15。
- 副作用の可能性 (未検証): 根の閉包に手書き `Drop` を持つ値や Vec を `move` で渡す形も、これまで退避していたものが下りるようになる。`kir_native` / `engine_compare` / `vm_fallback_floor.json` (skip 件数) で、減る方向だけか確かめてほしい。`d3_table.rs` 行 133 の対応表の試験が「退避が起きること」を期待していれば直す。
- `std.thread.spawn` の ping_pong (job_rx / reply_tx を別スレッドへ) は 7.5 の対象外。協調実行が join まで走る方式のままなので、VM でも deadlock の 101 になる (退避ではなく VM 内で deadlock)。これは未対応のまま。

### 5 章 (VM 版デバッガ)

| 後回しの項目 | 今回 | 内容 |
|---|---|---|
| 式でメソッド呼び出し | 済 (純粋な `&self` のみ) | `p.sum()` / `p.scaled(10i32)`: 受け手の局所変数の値を arena に写し、先頭引数に番地を渡して VM をネストで走らせる (`Dbg::call_method`)。純粋 (`uses [] panics never`・`&mut` なし) だけ。型は先頭引数が指す集成体で決め、同名の候補が 1 つに決まらなければ拒否。値渡しの `self`・構造体の引数・`&mut self` は未対応。プログラムが呼ばないメソッドは遅延下ろしで VM に無いので使えない |
| `Vec` の中身 | 済 (`Vec<スカラー>`) | `DbgEv` / `VEv` に要素型 `elem` を足し (下ろしの終わりに `coll.kinds` の `Kind::Vec(Some(t))` から引く)、ヘッダ {ptr,len,cap} を T の列として読む。最大 64 個。従来の `<vec len=N>` は型が分からない形だけ |
| `HashMap` の中身 | 未 | 局所の HashMap は stdlib の構造体 (`cells`・`slots`・`dead`・`seed`) として出る。`{k: v}` 表示は未実装 (手元で `slots: 0` と出る場合があり、読み方が合っているかも未確認) |
| `unsafe` を含むパッケージ | 済 (拒否をやめた) | `vm::debug` の `unsafe_reason` の `Err` をやめ、「VM の意味 (ネイティブと同じ静的な型) で止める」注記を stderr に出す。`ksn run` は木走査へ退避する形でも、デバッガは退避先がないため。ピンの判定が割れる形は `Ins::PtrCheck` が内部エラーで止まる (黙って違う結果にはしない)。生ポインタの検査を VM に移す大改修はしていない |
| スレッドは main だけ | 一部 | `threads` (端末・DAP) に `block_on_threads` の協調ワーカーを出し、`stopped` の `thread` / `threadId` に止まったワーカーの番号を載せる。DAP の `stackTrace` は止まっているワーカー以外の `threadId` に空を返す (他のワーカーのフレームは `Co` の中で未読)。ワーカー単位のブレーク・step の切り替えは未対応。`std.thread.spawn` は協調実行 (join まで走る) なのでスレッドは増えない |
| DAP の `column` | 済 | 下ろしが構文木の位置 (`unpack_pos(check::nline(stmt))`) から文の行 → 桁を `FnLines.cols` → `VFunc.cols` に記す。無い行だけ従来の字下げ + 1 |

追加で見つけて直したもの: クロージャの本体の関数 (`child` の `Lw` が作る `#cN`) は `LINES` に行表を登録しておらず、`std.thread.spawn` などの閉包の中にブレークが付かなかった (次の行へずれた)。`kir_lower::record_lines` に切り出して閉包でも登録する。

未対応のまま (要判断): `std.task.spawn` / `block_on*` の閉包 (async / task) の中は、suspend の状態機械変換 (`kir_suspend.rs`) で行表の値番号が失われ、ブレーク・step が付かない。直すには変換が元の行と局所変数の表を引き継ぐ必要があり、DAP でタスクの中を見る要件の判断が要る。

## 足した試験 (未実行を除き手元で 1 回通した)

- `stage0/tests/vm_task_mt.rs` `chan_ends_in_task_closures_vm_matches_native` (データ `tests/data/vm_mt_chan_capture.ksn`): 通した
- `stage0/tests/debug.rs`: `print_pure_user_method_on_struct`・`print_scalar_vec_contents`・`threads_lists_cooperative_workers`: debug.rs 全 15 本通した

## 文書の文面 (取り込み側が写す)

### `docs/design/設計_VM一本化.md`

- 5 章の箇条を次に置き換える。
  - 式の評価でメソッド呼び出しは、組み込み (`len` など) と、利用者の純粋な `&self` メソッド (`p.sum()`) が使える。値渡しの `self`・`&mut self`・構造体の引数は使えない。
  - `Vec<スカラー>` の中身は出す (`[7, 8]`)。`HashMap` の中身は構造体の欄のまま (`{k: v}` 表示は未実装)。
  - `unsafe` を含むパッケージもデバッグできる (VM の意味で動く。`ksn run` が木走査へ退避する形では結果が割れうるので、stderr に注記を出す)。
  - スレッド一覧は `block_on_threads` の協調ワーカーを出し、`stopped` に止まったワーカーの番号を載せる。止まっているワーカー以外のスタックは読めず、`std.task` の閉包の中にはブレークが付かない (suspend の状態機械変換で行表が失われる)。
  - DAP の `column` は構文木の桁 (記さない行だけ字下げ + 1)。
- 1 章の表 17 番: 「木走査前提」のうち Drop 拒否は済 (M1)。残りは上の未対応 (task の閉包・HashMap)。
- 7.5 の 2 つ目の箇条: 「チャネルの端をタスクの閉包に取り込む形」は、根の閉包 (`block_on` / `block_on_threads`) も `spawn` と同じく取り込みを本体が所有して下ろす形にして退避しなくなった。`vm_task_mt` の `chan_ends_in_task_closures_vm_matches_native` がネイティブと一致。残る差は `std.thread.spawn` の協調実行 (join まで走る) で別スレッドの recv を待つ形 (VM でも deadlock の 101)。

### `docs/engine-matrix.md`

- 37 行 (デバッガ): VM 列を「ok (純粋な `&self` メソッド・`Vec<スカラー>`・unsafe 可・協調ワーカー一覧。task の閉包の中のブレークと HashMap の `{k: v}` 表示は未対応)」に。
- 16 行 (チャネル・Mutex): 注に「チャネルの端を `block_on*` / `spawn` の閉包へ move で取り込む形は VM・ネイティブで下りる」。

### `docs/known-limitations.md`

- 47 行付近の「デバッガ (`ksn debug` ...)」の文から unsafe の拒否の記述を外し、上の未対応 2 件 (task の閉包の中・HashMap 表示) と、他ワーカーのスタックが読めないことを足す。

### 退避の理由の表 (`d3_table.rs` 行 133 `capture の {} は解放の要る値を持つので段階 1 の対象外`)

- チャネルの端の move 取り込みのうち、根の閉包の分は下りるようになった。ほかの所有物 (Vec・手書き Drop を持つ値) を根の閉包へ move する形が同じ行で残っているかは未確認。`tests/vm_fallback_floor.json` は現状 skip 1・理由 1 (`t.fill` の const) で、この変更で増えない見込み (未検証)。

## 未検証

- par_test の fast / slow、`run_tests.py`、`check_all.py`、`engine_compare.py`、`kir_native`・`d3_table` 系の試験。
- `cargo check --profile dev-fast --no-default-features --bins` は通した。
- 根の閉包に `spawn_arg = true` を適用した影響 (上の副作用の可能性)。
- DAP の実接続 (VS Code) での `threads` / `column`。debug.rs の DAP 試験は通っている。
