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

## 残り (この枝ではやっていない)

- 配列の要素が参照 (4 件): KIR は「参照は集成体のフィールドに来ない」と決めている (`kir.rs` の `size_of` の注)。参照を領域に置く設計の決定が要る (アドレスを持つ `ptr` として置く案と、検査器側で拒む案)。決めてほしい。
- `t.fill[const M]`: `kir_lower_mono.rs` の shortcut どおり、木走査が `[x; M]` の M を解決できず、VM だけ通すと食い違うので止めている。木走査の削除 (後の段) と同時に外すのが安い。
- `t.pair(f)` (閉包の値を総称の型引数 `T` に値で渡す・タプルに詰めて返す): M3 の本体 (KIR に閉包値 = 環境 + 関数ポインタを足す)。調整役が挙げた「総称関数に閉包の型を実引数で渡す」は、`self` が参照の形と捕獲なしの形は直したが、捕獲つきの閉包の値を `T` に束縛して複製・返す形は残る。
- `static X: &u32 = &10u32` / `const Y: &i32 = &(..)` の参照型の定数を `*t.X` で読む形、`t.A.len()` (定数のスライス): `const_val` が `&[T]`・参照の定数を持てない。`static_literal_ref_promotion.ksn` がこれで残る。
- M4 (spawn の署名・`KSN_TEST_SPAWN_FAIL`・`SpawnError` の除去、`block_on_threads`、tls、`mem.load` の型)、M5 (extern の値渡し・アドレス)、M6 (バンドルの廃止)、大きな値のスロット上限 (表 14): 今回は手を付けていない。参照解のヘッダの書き換えを伴う M4 は枝を分ける。
- 木走査の削除: 手を付けていない。

## 各文書に書く文面 (取り込み側が写す)

- `docs/design/設計_VM一本化.md` 表 13 (クロージャ): 「引数の種類の結び付け、`self` が参照の総称関数を経路で呼ぶ形、所有物を持つ Option の map / unwrap_or を下ろした (段 5 D3)。残りは捕獲つきの閉包を総称の型引数へ値で渡す形 (`t.pair(f)`)」。表 4: 退避の理由は 4 種・7 件 (`engine_compare.py`)。
- `docs/known-limitations.md`: 変更なし (退避はアルファの既知の制限の「VM が木走査へ退避する形」の件数だけ 7 件に更新)。
- `CHANGELOG.md` (段 5 D3): 上の「何をなぜ」の 1〜5 を 1 項目にまとめる。
- `docs/engine-matrix.md`: 生成表は変わらない (適合試験は触っていない)。
