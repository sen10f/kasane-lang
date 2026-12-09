写し済み (w/docs6)

# w/s5d3: 段 5 D3 後半 (退避の解消、VM 一本化の M3 の一部)

## 何をなぜ

VM が木走査へ退避する形を、下ろしを直して減らした (正規形を下ろしに合わせる案は取らない。設計の推奨どおり)。直した形は 5 つ。木走査・VM・ネイティブの一致を試験で確かめた。

1. クロージャの引数に借用・所有物の種類を結び付ける (`kir_lower_coll.rs` の `closure_lit`: `bind_let` → `bind_param`)。`fn(a: &str, ..) { a.len() }` や `fn(s: String) { s.len() }` の本体が「メソッド len は段階 1 の対象外」で退避していた。
2. 両辺が整数リテラルで結果が型に収まる `+ - *` は `panics never` の関数でも下ろす (`kir_lower.rs` の算術)。定数の初期化子 `&(3i32 + 4i32)` を使い側 (`panics never`) へ下ろす形が「溢れの検査が要る」で退避していた。128 ビットは対象外 (i128 で溢れを見られない)。
3. `self: &S<T>` を持つ総称関数を経路で `t.expose(&s, fn ..)` と呼ぶ形 (`generic_call` の `is_method()` 拒否を外し、先頭の参照の引数を受け手にして `generic_call_with` へ)。調整役から回ってきた W9040「Closure は段階 1 の対象外」の形 (Secret の `expose`)。参照でない `self` (値で受ける) は従来どおり対象外。
4. 所有物を持つ `Option` の局所への `map` / `and_then` (`kir_lower_enum.rs` の `opt_map`)。局所を移し (path_read + `OwnKind::Consume`)、ペイロードは関数が所有する。型が所有物を持つ結果 (map が String を返す) は従来どおり対象外。
5. 所有物を持つ `Option` の `unwrap_or`: 局所を移し、値を持つ枝で使わない既定値を解放する。`Result` の `unwrap_or` は `Err` の欄の解放が要るので対象外のまま。

試験: `stage0/tests/vm_lower_s5d3.rs` (1・2・3 と d3_fix_rows。木走査・VM・ネイティブの出力が一致し VM が退避しないこと)、`stage0/tests/user_drop.rs` の `user_drop_owned_option_map_and_unwrap_or` と `data/user_drop/option_map_unwrap_or.ksn` (Drop の履歴で破棄の回数を見る。debug・release のネイティブ、ASan があれば漏れ検査つき)。`tests/vm_fallback_floor.json` を skip 10→7、理由 7 種→4 種に下げた。

## 退避の件数 (tests/engine_compare.py、dev-fast の ksn)

| 理由 | 前 | 後 |
|---|---|---|
| 配列の要素の型 (要素が参照 `[&mut x]`・`[&0u32]`) | 4 | 4 |
| `t.fill` の const パラメータ (M) の単相化 | 1 | 1 |
| 呼び先 `t.pair` の引数の型 (捕獲つきクロージャの値を総称の `T` に渡す) | 1 | 1 |
| メソッド `len` (クロージャの `&str` 引数) | 1 | 0 |
| 所有物を持つ Option の map | 1 | 0 |
| panics never の関数に整数演算子 | 1 | 0 |
| 定数のスライスのメソッド (`t.A.len`、`*t.X` の参照の定数) | 0 | 1 (上の整数演算子の先で露出。skip の件数は同じ) |
| ロックのガードを move で取り込むクロージャ | 0 (floor には残っていた) | 0 |
| 合計 (skip) | 9 (floor は 10) | 7 |

`tree_timeout` は 2 のまま (木走査だけが時間切れ。木走査の削除で消える)。`native_ratio` の下限は触っていない (測っていない)。

## D3 の表への影響 (要確認)

所有物を持つ Option の `unwrap_or` / `map` は下りるようになったので、`stage0/src/d3_table.rs` の fix の行 (行 147・149。E9041 と `ksn fix` の書き換え) は実際には当たらなくなった。表の行と `ksn fix` の書き換え規則は消していない (取り込み側で、行を外すか、規則を残すかを決めてほしい)。`stage0/tests/native_lowering_warn.rs` は、この 2 形を使っていた試験を、残っている正規形の行 (一時の値のフィールドからの所有物の移動) へ差し替えた。

## 試験の状況

`--tier fast` (174 バイナリ) は native_lowering_warn (上の差し替えで解決)、net_more の `net_scope_with_only_cidrs_refuses_names` (サンドボックスで udp bind が os error。VM とネイティブの差ではなく環境)、ui_parity (ui_layout の lock の hash 不一致 E9022。ui/ はこの枝で未変更で、起点から出ている) 以外が通った。`interp_parity` (test-hooks)・`vm_fallback`・`vm_close_reasons`・`vm_lower_*`・`user_drop` は通った。`cargo check --no-default-features --bins` も通った。`run_tests.py` の全体は回していない (枝の区切りの 1 回に回す)。

## 続き (利用者の決定を受けて同じ枝に積んだ分)

- 決定 (1) 参照を要素に持つ配列は検査器で拒む: `refs_check.rs` に、書かれた型 `[&T; N]` / `&mut [&T]` (直前が `:`・`->`・`&`・`mut` の `[`) と、推論で決まる `[&mut x]` / `[&x]` (`inferred_container_ref` の `Ty::Array`) を E3060 で拒む規則を足した。`&str` / `&[T]` の要素は fat の値なので除く (既存の `[&str; N]` の試験が通る)。該当の check_ok 4 件 (`ok_mem_replace_index_ends_borrow`・`ok_mem_replace_other_elem_ends_borrow`・`ok_mem_swap_index_ends_borrow`・`flow_region3_named_lifetime_store_ok`) は参照の配列を整数の配列と添字に書き換えた。拒む例は `check_borrow.rs` の `array_and_slice_elements_cannot_be_references`。参照の配列を前提にしていた `check_borrow.rs` の `[&x, &x]` は `[x, x]` に、`tast_borrows.rs` の `borrow_rule_conservative_on_alias_into_array_elem` (別名越しの慎重な拒否。前提が消えた) は削除した。apps・ui・selfhost・examples・perf の check と文書中の例 (doc_examples.py) に E3060 の新しい誤検出は無い。
- 決定 (3) `t.fill[const M]` は木走査の削除と同時に外す: 触らない (floor の理由に残す)。
- 参照型の定数・static: `static X: &u32 = &10u32` (`kir_lower_static.rs`: 場所に指す先の値を置き、読みは場所の番地を参照にする。参照は大域の領域に置けないため) と、定数のスライスの `A.len()` (`kir_lower_strord.rs`: 並べた個数に畳む。要素がリテラルのときだけ)。`const Y: &i32 = &(3i32 + 4i32)` は前段の整数リテラルの算術で下りる。試験は `vm_lower_s5d3.rs` の `ref_consts_and_statics` (木走査・VM・ネイティブ)。`static_literal_ref_promotion.ksn` の退避は消えた。

退避の件数 (最新): skip 2 (`t.fill` の const パラメータ、`t.pair(f)`)。理由は 2 種。floor は skip 2 / 理由 2 種。

## 決定 (参照を取り込む閉包は二級) の検査器側と、M3 の本体を再び見送った理由

- 検査器 (済み、`refs_check.rs`): 参照を取り込む閉包 (`capture [&x]`) を欄・容れ物・チャネルへ入れる・spawn する形は元から E3060。今回、関数から返す形 (`return fn ..` と本体の最後の式) も E3060 にした (従来は返すと E3030「ローカルへの参照」だけが出た。E3030 も併せて出る)。引数に渡してその場で呼ぶ形と、`capture [move ..]` の閉包を返す形は通る。試験は `check_borrow.rs` の `closure_capturing_a_reference_cannot_be_stored_or_returned`。取り込みを持つ閉包が総称の型引数 `T` に束縛されてタプルで返る形 (`t.pair(f)` の `capture [&n]`) は字句の規則では見えず、まだ拒まれない (型を見る規則が要る)。`copy_clone_shared_ok.ksn` は `capture [&n]` の閉包を `t.pair` に通す入力だが、この決定のもとでは `capture [move n]` に書き換えるのが筋 (本体は `n`。未着手)。
- KIR 化 (見送り): 調べて分かったこと。KIR は関数値を `Ty::FnPtr` + `CallIndirect` で持つが、これは捕獲なしの閉包・関数の項目 (`Cap::Fn`, `id: None`) だけ。取り込みを持つ閉包は実行時の値を持たず、下ろしの中の記号 (`Kind::Closure { caps }` と閉包の鍵) で、呼び先ごとに環境を展開して消す。そのため `t.pair(f)` のように閉包が (a) 総称の `T` に束縛されタプルで返る、(b) `fn() -> usize` 型の値として関数から返る (`sec_closure_ok.ksn` の `t.owned`。「ブロック・if の値になるクロージャ」で退避する)、(c) if・match の値になる、のどれも値として持ち運べない。
  - (a) だけなら、閉包ごとに別の型 (Rust と同じ静的な型) にして環境の集成体 + 閉包の鍵を型表に付ける案で足りる。ただし直るのは `t.pair` の 1 件だけで、触る範囲 (`closure_lit`・`capture_values`・`generic_call_with`・`call_closure`・`Kind::Closure` の全使用・`kir_lower_own.rs` の破棄・thread/task の取り込み) に対して効果が小さい。
  - (b)(c) は、異なる閉包が同じ `fn() -> T` 型を持つので型を消した値 (関数の番地 + 環境の番地) が要る。環境の置き場が問題になる: 返す閉包の環境は呼び出し元のフレームより長く生きるので、ヒープ (`uses [alloc]` が要る。`t.owned` は `uses []`) か、呼び出し元が確保した領域 (戻り値の ABI を変える) が要る。**effects の署名の決定が先に必要**。
  - このため、(a) は効果が小さく、(b)(c) は設計の決定待ちなので、この枝では着手しなかった。

## 決定 (型を消した閉包値の環境はヒープ + 署名に `uses [alloc]`) の着手状況

済み: `copy_clone_shared_ok.ksn` を `capture [move n]` (本体は `n`) に書き換えた (検査と木走査は通る。VM は `t.pair` で退避したまま)。

未着手 (1 枝に収まらないので区切って止めた)。順に必要な作業:

1. 検査器 (effects): 取り込みを持つ閉包を (a) 関数の値として返す、(b) 総称の `T` に束縛して関数の外へ出す (`t.pair` の戻り値のタプル)、(c) if / match / ブロックの値にする関数に `uses [alloc]` を要求する。診断は E4xxx の新しい符号 (`explain.rs` に文面、`ksn fix` は署名へ `alloc` を足す)。`sec_closure_ok.ksn` の `t.owned` は `uses [alloc]` に書き換える (`panics` も確保の失敗の扱いを決める要がある: 確保の失敗を panic にするなら `panics may`、`Result` なら署名が変わる。決めてほしい)。
2. 検査器 (E3060): `capture [&n]` の閉包が総称の `T` 経由で外へ出る形 (`t.pair(f)` で `f` が `capture [&n]`) を、呼び出しの型 (`T` に束縛された閉包の型が参照の取り込みを持つか) を見て拒む。いまの字句の規則 (`refs_check.rs`) では見えないので、型付き木の規則 (`tast_rules/`) へ足す。
3. KIR: 閉包値 = `{関数の番地 (FnPtr), 環境の番地 (ptr)}` の集成体。環境はヒープに確保した集成体 (取り込みの値の並び)。閉包の本体は、第 1 引数を環境の番地にして取り込みを読む形へ (いまは取り込みを先頭の引数に取る)。呼び出しは `CallIndirect` (署名は引数の型 + 環境の番地)。複製 (`Copy` の閉包の `(x, x)`) は環境を複製して別の確保にする。破棄は環境の取り込み (所有物・手書きの `Drop`) を破棄してから解放する (D2 の規則を環境の型の破棄へ移す)。`Kind::Closure` の記号 (下ろしの中だけの閉包) は、値として持ち運ぶ必要のある所 (返す・`T` に束縛・分岐の値) だけをこの値に置き換え、引数に渡してその場で呼ぶ形は従来の展開のまま残す (性能と、参照を取り込む閉包の扱いのため)。VM・LLVM は集成体・間接呼び・確保を既に持つので新しい命令は要らない見込み (要確認: `CallIndirect` の署名表が環境つきの値を許すか)。
4. 退避の理由の件数: これで `t.pair(f)` (1 件) と `vm_close_reasons.rs` / `vm_lower_closures.rs` の「ブロック・if・match の値になるクロージャ」の拒む試験 (3 件) が下りる側へ移る。試験は `refused` を三者一致の試験へ書き換える。

触る範囲が大きい (effects 検査・型付き木の規則・KIR の下ろし・破棄・試験の書き換え) ので、次の枝 (例: w/s5d3-closure) で 1 → 2 → 3 の順に区切ってコミットするのがよい。決めてほしいのは上の `panics` (確保の失敗の扱い) の 1 点。

## 残り (この枝ではやっていない)

- `t.fill[const M]`: 木走査の削除と同時 (決定済み)。
- M3 の本体 (値を取り込む閉包の KIR 化): 上の (a)(b)(c)。決めてほしいのは、型を消した閉包値 (`fn() -> T`) の環境の置き場 (ヒープなら `uses [alloc]` を署名に要求するか、呼び出し元の領域か)。(a) だけを先にやるなら `t.pair` の 1 件を減らす小さな枝になる。
- D3 の fix の行 147・149 と書き換え規則: B4 でコンビネータを全部禁止する決定なので B4 の枝で消す (この枝では触っていない)。
- M4 (spawn の署名・`KSN_TEST_SPAWN_FAIL`・`SpawnError` の除去、`block_on_threads`、tls、`mem.load` の型)、M5 (extern の値渡し・アドレス)、M6 (バンドルの廃止)、大きな値のスロット上限 (表 14): 手を付けていない。参照解のヘッダの書き換えを伴う M4 は枝を分ける。
- 木走査の削除: 手を付けていない。

## 各文書に書く文面 (取り込み側が写す)

- `docs/design/設計_VM一本化.md` 表 13 (クロージャ): 「引数の種類の結び付け、`self` が参照の総称関数を経路で呼ぶ形、所有物を持つ Option の map / unwrap_or を下ろした (段 5 D3)。残りは捕獲つきの閉包を総称の型引数へ値で渡す形 (`t.pair(f)`)」。表 4: 退避の理由は 2 種・2 件 (`engine_compare.py`)。参照を要素に持つ配列は検査器で拒む (E3060)。参照型の定数・static は場所に指す先の値を置いて下ろす。
- `docs/known-limitations.md`: 変更なし (退避はアルファの既知の制限の「VM が木走査へ退避する形」の件数だけ 2 件に更新。`docs/borrow_rules.md` の K4 (E3060) に「配列・スライスの要素にも参照は置けない (`&str` / `&[T]` を除く)」を足す)。
- `CHANGELOG.md` (段 5 D3): 上の「何をなぜ」の 1〜5 を 1 項目にまとめる。
- `docs/engine-matrix.md`: 生成表は変わらない (適合試験は触っていない)。
