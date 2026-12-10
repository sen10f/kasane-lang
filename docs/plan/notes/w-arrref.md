# w/arrref: `&[T; K]` (長さが定数名) のパラメータの `len()` の panic

- 再現: dev (81f10d43) では、配列を返す関数が「本体の値の型が戻り値の型と合わない (fat / [u8;2])」で下ろせず退避するので、報告の形そのものは再現しない。w/s5cgen (fd8bca87) を取り込むと配列の戻り値が下ろせるようになる。取り込み後も `fn t.sum(a: &[u8; 2])` (リテラルの長さ) は `let f = t.fill::<2>(..); t.sum(&f)` で通る。panic するのは長さが定数名のとき (`const t.K: usize = 2usize` を `fn t.sum(a: &[u8; t.K])` と書き、本体で `a.len()`)。
- 原因: パラメータの `arr_len` (`kir_lower.rs` の束縛) を `coll::ref_array_len` が決めるが、長さを整数リテラルか const パラメータ名 (s5cgen で追加) としか読まず、定数名 (`cname` の `t.K`) は None になって `arr_len` が入らないまま `kir_lower_coll.rs` の `len()` の expect で panic した。配列の戻り値とは無関係 (`t.sum(&[1u8, 2u8])` でも同じ)。
- 直し: `[x; N]` の長さの読み (リテラル・const パラメータ・整数リテラルで初期化した定数名) を `Lw::const_len` (`kir_lower_array.rs`) に出して `array_rep` と `ref_array_len` の両方で使う。
- 試験: `stage0/tests/arr_ref_local.rs` (`ksn run` とネイティブ debug/release が一致)。
- 別件 (未対応、panic ではなく検証で退避): `let g = [1u8, 2u8]; let h = &g; h.len()` は「下ろしの検査に失敗: field の対象は集成体のはず」でネイティブに下ろせない。
- 注意: 共有の `~/ksn-target/slot4` は他のエージェントの worktree と同じ `dev-fast/ksn` を上書きし合うので、検証前にバイナリが自分の木のものか確かめること。
