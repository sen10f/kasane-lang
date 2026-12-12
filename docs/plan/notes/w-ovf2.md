# w-ovf2: 溢れを証明させる (残る (c) 797 件の checked_* 化)

前の枝 w/ovf (docs/plan/notes/w-ovf.md・w-ovf-left.tsv) の続き。利用者の決定 (2026-12-12): 示せない算術は `checked_*` (失敗を型で返す) か、意図なら明示の回り込み。数え方は `tests/wrapping_audit.py count` (`core.num.Wrapping` を含む行 = 1 件、関数単位)。

## 数 (前 → 後)

`tests/wrapping_audit.py count` の「残る候補」(関数単位の一覧は w-ovf2-left.tsv):

| 群 | 前 (w-ovf) 件 | 後 件 | 後 関数 |
|---|---|---|---|
| corpus (selfhost・apps・ui・examples・perf・docs) | 500 (201 関数) | 304 | 123 |
| stdlib | 199 | 119 | 23 |
| bench の参照解 | 57 | 51 | 19 |

(a) 意図 (240 → 239 件) は変えていない。count 全体は 713 件 (a 239、候補 447 + 27 may)。

## 4. TAST の証明が通るのに KIR が拒む食い違いの原因と直し

再現: `fn digit(c: char) -> u32 panics never { if c >= '0' && c <= '9' { return c.to_u32() - '0'.to_u32() } 0 }` は `ksn check` が通るのに、`ksn kir` / VM への下ろしは「panics never の関数に整数演算子 (溢れの検査が要る)」で断る (E9040 / W9040)。

原因は **証明が通っていたのではなく、型検査 (check.rs の `ty_of`) が `c.to_u32()` の戻り値の型を読めず、`-` の両辺が型不明のまま E4004 の判定を飛ばしていた** こと。`ty_of` の MCall は利用者の型のメソッドしか戻り値を返さず、整数・char の組み込みメソッド (`to_u32` など) は `Nil` (不明) だった。`c.to_u32() - 48u32` のようにリテラルで型が分かる側があると E4004 が出るので、両辺がメソッド呼び出しのときだけ穴が空いていた。下ろし側 (`kir_lower` の `arith_proven` = arith_proof の証明) は「示されていない」と正しく断っており、検算器 (K12) は緩めていない。

直し: `ty_of` の MCall に、受け手が整数・char のとき、そのメソッドが標準ライブラリで一意に決まり戻り値が整数ならその型を返す枝を足した (check.rs)。これで両者の判定が揃い、`c.to_u32() - '0'.to_u32()` は check の時点で E4004 になる (試験 `builtin_int_method_operands_get_e4004`)。corpus の全パッケージで新しい E4004 は出なかった (元から下ろせなかった形が check で見つかるようになっただけ)。

守りからの証明 (`c >= '0'` から `c.to_u32() - '0'.to_u32()`) そのものを通す方向は、arith_proof が項にできるのは局所の名前だけ (AR2) で、char 比較から u32 へのキャストを跨ぐ事実の受け渡し (検算器側にも同じ区間の事実が要る) は設計から。今回は入れず、`c.to_u32().checked_sub('0'.to_u32())` (または u8 なら下の `b'0'` の守り) に書く形に寄せた。

## 前段 (arith_proof) に足した証明 (どれも検算器 K12 が同じ事実を確かめ直す。--release で証明書が出る。試験 `range_loop_byte_literal_and_lt_guard_proofs_lower_and_run`)

1. `for i in core.iter.range(a, b)` の本体の `i` は `i < b` なので `i + 1` は溢れない (while の `i < n` と同じ事実)。
2. バイトリテラル `b'0'` を整数リテラルとして読み、`c >= b'0'` の守りから `c - b'0'` を示す。
3. 符号なしの `a < b` から `b >= 1` を示し、`j - 1` を示す (`ge_u`。符号なしの型でだけ)。

規則の表 (spec/rules/*.toml) は変えていない。

## 道具

- `tests/wrapping_checked.py`: 候補の関数ごと Wrapping を外し (strip_wrapping)、`ksn check` の E4004 の位置から `let x = A op B` などを `match A.checked_op(B) { Some(v) => v  None => return Err(..) / None }` に書き換える。括弧・構造体リテラルの途中の式は文の頭へ持ち上げる。戻り値が `Result<_, E>` (E は AllocError か `Alloc(AllocError)` 変種のある列挙型、`std.io.Error`、`std.datetime.Error`) か `Option<_>` の関数だけ。形が合わない・check や KIR の検算 (`ksn kir`) が通らない関数は元の Wrapping に戻す (関数単位)。溢れの値は `AllocError { code: 2 }` (標準ライブラリの算術溢れの既存の約束。code 1 は確保の失敗)。
- 下流の lock が合わなくなる (E9071/E9062) ので、依存される側を最後に直す順 (examples・apps → ui → selfhost の borrow・effects・lower・emit・fmt・types・resolve・parse) で回した。E9022 は `ksn update` で作業中だけ直し、終わりに lock は戻した。`ksn lock --accept/--upgrade` は使っていない。

## (a) に移したもの

なし。意図の回り込みと判断した関数は無く、残りは「checked にできる形でない」もの (下の残り)。stdlib の Wrapping.get / new の定義そのもの、sort 内部、arena の世代の加算は前の枝の分類のまま (a)。

## 回り込みに依存していた箇所 (checked 化で挙動が変わりかけた例)

selfhost/types `structlit`: `it` (0 は未解決) から `it - 1` を先に計算し、`it != 0` の守りの後でだけ使っていた。checked_sub にすると it == 0 で溢れの Err になり、types を examples/demo + stdlib にかけると `Alloc(AllocError { code: 2 })` で止まった。守りの後に使う形 (`match it.checked_sub(1) { Some(w) => item_kind(w) == TypeDef  None => false }`) に直して元の出力と一致。同じ型の「引いてから守る」は他の関数にもあり得る。parse・resolve・fmt・effects・borrow・types は元の枝と同じ入力 (examples/demo・json・http、apps/todo、stdlib) で出力が一致することだけ確かめた (全入力の確認ではない)。

## stdlib の判断

- vec: 成長量 `cap * 2 + 4` は `grow_target` (checked_mul / checked_add、None は呼び元へ AllocError コード 2 または `want` にする)。
- string・fmt・str・path・net・http・time・datetime・fs・log・variant_map: 長さ・添字の足し引きを checked_* にし、溢れは AllocError コード 2 (io.Error・datetime.Error は対応する変種) で返す。
- 戻した (Wrapping のまま): datetime.parse_rfc3339 (範囲を型で書けず乗算の溢れを証明できない)、fs.create_temp_raw (検査が通らなかった)。ほか左の tsv の stdlib 23 関数 (戻り値が素の整数・bool で誤りを載せる型が無い、公開の型が変わる)。
- spec/stdlib_kir.pins を `KSN_ACCEPT_STD_KIR=1` で更新: core.str.rfind、std.fs.create_dir_all・read_dir、std.log.emit、std.net.resolve、std.path.extension・file_name、std.time.div_floor・rem_floor の 9 件。理由は上の checked 化だけ。

## bench

table (separator) と vending (add_product) の参照解 2 関数 (6 件) を checked にした。残り 51 件 (19 関数) は、課題の型に溢れの変種が無い (inventory・expr の誤りの列挙型、素の整数を返す課題) ので、課題の仕様を変えずには直せない。`verify_reference.py` は通常 110 中 1 (ffi_tags、lock E9048)、`--large` 5/5。

## E9071 / E9048 の影響

stdlib を変えたので、lock が標準ライブラリの前提の hash (E9048) で合わなくなる (最初の誤りが E9048 で、その下の E9071 は見えない)。`ksn lock --upgrade` が要るパッケージ: examples/kvapp・tutorial_ui・ui_demo、selfhost/borrow・driver・effects・fmt・lower・resolve・types、ui/kasane と app・event・scroll・tree・widgets、bench の ffi_tags。selfhost/parse・emit は lock が通る (parse は公開関数の KIR が変わるが依存側の lock の記録を持つ側が見る)。E9071 (公開関数の本体の KIR が変わった) が出る見込み: selfhost の parse・resolve・types・fmt・effects・borrow・lower (cx の lt など) の公開関数、ui/kasane (app・focus)、apps/csvtool・notes・shortener_https・todo、examples/http・json・realtime・shortener。kasane.lock は書き換えていない。

## 残り

w-ovf2-left.tsv に corpus 123 関数 (304 件)・stdlib 23 関数 (119 件)・bench 19 関数 (51 件)。主な理由は (1) 戻り値が素の整数・bool・() で、失敗を載せる型が無い (呼び元ごと型を変える必要。selfhost/types・borrow・parse の字句・位置計算、ui の描画の座標計算)、(2) 誤りの型に溢れの変種が無い。次の手: 範囲型・契約で上限を書ける値 (位置・長さ) は証明に回し (arith_proof の足し引きの事実を足す)、それ以外は呼び元を Result にする型の変更を関数群ごとにまとめて行う。

