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

## 続き (残りの穴の実装。実装だけ、全試験は未実行)

### 1. `std.task` の閉包の中のブレーク・step・局所変数 (済)

suspend の状態機械変換 (`kir_suspend::lower_func`) が作る `.poll` は、元の関数の命令の `dst` を改名しない (改名するのは辺の外から受ける値だけ、ブロックごと)。そこで:

- 行表: 元の `FnLines` を `<鍵>.poll` に写す (`kir_lower::carry_lines`)。変換が足した命令 (中断点の `EffNote` / `.new` / `.poll` 呼び出し) は `FnLines::alias` (足した値 → 元の呼び出しの値) で元の行へ寄せる。`vm::compile::mark` が alias を引く。`Ins::Line` の `vid` も元の値番号にするので、局所変数の履歴の時刻 (`at`) の比較が元のまま効く。
- 局所変数: 各 `poll` ブロックで見える名前を、そのブロックで作られた値か、辺で受け取った値 (`Cv::rn`) へ写し、`DbgEv::blk` / `VEv::blk` にブロック番号を付ける。`VFunc::blk_starts` (ブロックの先頭の命令番号。`blk` 付きがあるときだけ) で、`fr_vars` が今のブロックの分だけ見る。中断点より後で使われない変数は受け取られないので出ない (`a` や `base` が join 後に消える)。
- 中断する関数は元の鍵が包み (`F` → `F.new` / `F.poll`) になるが、元の行表は消さない (変換は `settle_round` で繰り返されるため)。包みの値番号は元と重ならないので無害。`compile` の `evs` は `fc.slot` に無い値を落とす。
- 生成されるコードは変えていない (デバッグ情報だけ)。`std.task` の枠の `.poll` のフレームは `t.main#c6.poll` のように出る (`.poll` つき)。見せ方は未調整。
- 副作用: join の後の再開で、中断点の行 (`let got = a.join_task()`) に再入するたびにその行でも止まる (W ブロックの `.poll` 呼び出しが元の呼び出しの行に寄るため)。`step` では 1 回余分に止まりうる。

### 2. 式のメソッド呼び出し (済)

- 値渡しの `self`: 受け手の局所変数の生のバイト列 (集成体のスロット = 8 バイト境界で詰めた配置と同じ) を語にして渡す。`&self` / `&mut self`: 領域 (arena) の写しの番地を渡す。`&mut self` は写しの上で走るので、変数は書き換わらない (結果の値だけ出る。写しの書き換え後の姿は出さない)。
- 構造体の引数: 局所変数 (または `&変数`) だけ。値渡しは語、参照は写しの番地。それ以外の式は拒否。
- 候補の絞り込み: 同名の `uses [] panics never` のメソッドのうち、先頭引数の集成体 (参照でも値でも) が受け手の型と同じもの。1 つに決まらなければ拒否。
- 遅延下ろしで VM に無かった問題: `ksn debug` (`DBG_VARS` が立つとき) は、`debug::debug_callable_def` を満たす利用者の関数を下ろしの根に足す (`kir_lower` の `entry_only`)。`vm::prepare_roots` が `reachable_from` の根にも足す。下ろせなかった・総称のメソッドは「実行中のプログラムに無い」旨の文言で断る。`debug_callable_def` = `pure_def` か、`uses [] panics never` で先頭引数が `self` の関数。
- 他ワーカーのフレームでは呼び出しを拒否する (ネストの VM が現在のワーカーのレジスタを前提にするため)。
- 副作用の可能性 (未検証): 根が増えるのでデバッグ時の下ろし・コンパイルが少し重くなる。`pure` の集合に `&mut self` のメソッドが入るので、`check_calls` (条件式の検査) も通る (呼べるのは上の条件を満たすときだけ)。

### 3. `HashMap` の `{k: v}` (済) と `slots: 0` の読み方

- `slots: 0` は読み方の間違いではなく、記録の穴だった。`let mut m = HashMap.new()` の後、`m.insert(..)` で `&mut` を取る最初の呼び出しで、`kir_lower_method.rs` の「所有物の印を持つ局所は永続のスタックスロットへ昇格」が `slots[s]` を `(ptr, ty)` に替えるが、デバッガの履歴 (`dbg_slot_changed`) を更新しておらず、`new()` 直後の (空の) 値のレジスタを読み続けていた。昇格の所で `dbg_slot_changed(s)` を足した (デバッグ時だけの記録)。ほかに `slots[s] = ..` で替える所 (`kir_lower_sync.rs:315`) は未確認。
- 表示: `DV::Map` を足し、`from_bytes` の構造体の分岐で `alloc.collections.HashMap<K, V, A>` なら `HashCell<K, V>` の型を型表から名前で探し、`cells` の `slots / 4` 個目以降の `Entry` を最大 64 個読む。ハッシュの順 (挿入順でない)。`Index` の格子は飛ばす。DAP の子 (`children_of`) はキーの表示 → 値。キーが構造体のときの表示は未確認。
- 型名の短縮 (`short`) が総称の実引数の `.` で切れて `System>` と出ていたのを直した。

### 4. 他ワーカーのスタック・局所変数・ワーカー単位の step (DAP のみ済)

- `Fr` に持ち主のワーカー `co` を足し、レジスタは `regs_for` (止まっているワーカー以外は `cos[co].regs`) から読む。止まっていないワーカーの呼び出し列は `dbg_frames_co` が `Co::cur` (切り替え点の位置) と `Co::frames` から作る。始まっていない・終わったワーカーは空。
- DAP: `stackTrace` の `threadId` ごとに返し、フレームの id は `(co << 20) + i + 1` (ワーカー 0 は従来どおり `i + 1`)。`scopes` / `variables` / `evaluate` は id から持ち主を引く。
- step: `Dbg::step_co` (段を数えるワーカー)。`next` / `stepIn` / `stepOut` / `continue` の `threadId` を `req_co` に取り、そのワーカーの深さで `Over` / `Out` を数える。ほかのワーカーの行では止まらない (ブレークポイントは別)。`threadId` が別のワーカーなら、止まっているワーカーも含めて全員が進み、指したワーカーが次の行に来たとき止まる。
- 未対応: 端末版 (`threads` の後にワーカーを選ぶコマンド・他ワーカーの `bt`)。他ワーカーのフレームでの式の中の関数呼び出し (拒否)。`std.thread.spawn` は協調実行 (join まで走る) なので増えない。

## 追加で足した試験 (手元で debug.rs 全 19 本、vm_task_mt 9 本通した)

- `stage0/tests/debug.rs`: `breakpoint_inside_task_closures` (task の閉包の中のブレーク・局所・join 後の局所)、`print_user_method_by_value_mut_and_struct_args` (値渡し・`&mut self`・構造体の引数・呼ばれないメソッド)、`print_hash_map_contents`、`dap_reads_other_workers_and_steps_by_thread`。

## 文書の文面 (追記分。取り込み側が写す)

- `docs/design/設計_VM一本化.md` 5 章の上の置き換え案のうち「値渡しの self・&mut self・構造体の引数は使えない」を「値渡しの `self`・`&mut self` (写しの上で走る)・構造体の引数 (局所変数) も使える。プログラムが呼ばないメソッドも、デバッグ時は下ろしの根に足すので使える (総称は不可)」に、「`HashMap` の中身は構造体の欄のまま」を「`HashMap` は `{k: v}` (最大 64 個)」に、「止まっているワーカー以外のスタックは読めず、std.task の閉包の中にはブレークが付かない」を「DAP は止まっていないワーカーのスタック・局所変数も読め、`next` などの `threadId` でワーカー単位に進める (端末版は止まったワーカーだけ)。`std.task` の閉包の中にもブレーク・step・局所変数が付く (中断点より後で使われない変数は出ない)」に。
- `docs/engine-matrix.md` 37 行: VM 列の括弧を「(メソッドは値渡し・`&mut self` の写し・構造体引数も可、`Vec<スカラー>`・`HashMap` の `{k: v}`、unsafe 可、task の閉包の中も可、DAP は他ワーカーも可)」に。
- `docs/known-limitations.md`: 上の 5 章の未対応 2 件 (task の閉包・HashMap) を外し、残りは「端末版は他ワーカーを読めない」「式の中の関数呼び出しは他ワーカーのフレームでは不可」「`&mut self` の呼び出しは写しの上で走る」。

## 未検証 (追記)

- `cargo check --profile dev-fast` と `--no-default-features --bins` は通した。par_test・run_tests・check_all は未実行。
- 状態機械の `poll` 以外の生成物 (`.resume` など) の行・局所変数は引き継いでいない (`.resume` は JS の完了待ちの入口だけ)。
- DAP 実接続 (VS Code) でのワーカー切り替えの見え方。
- `std.task` の枠の frame 名 `…#cN.poll` の見せ方 (`.poll` を落とす・`async` として出す等)。
