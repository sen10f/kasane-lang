# w/s5clo: 取り込みつき閉包を値として扱う (M3 本体) の着手

## 何をなぜ (済み)

- 総称の型引数 `T` を通して、参照を取り込む閉包 (`capture [&x]` / `[&mut x]`) が呼び出しの外へ出る形 (`t.pair(f)` が `(T, T)` を返す) を E3060 で拒む。型付き木の規則ではなく `types.rs` の呼び出しの型付け (`note_closure_generic_escape`、`note_static_args` の隣) に置いた。理由: 閉包の取り込みの種類 (`closure_caps`) と引数の型 (`id: Some` の閉包型) が揃うのがここで、`tast_rules/` へ持ち込むと取り込み表を運ぶ必要がある。規則は「引数の宣言の型が型パラメータ `P` を含み、戻り値の宣言の型も `P` を含み、実引数が (タプルの中も含め) 参照を取り込む閉包」。引数で渡してその場で呼ぶ形 (`t.apply(f)` の `-> u32`) は戻り値に `T` が出ないので通る。試験は `check_borrow.rs` の `closure_capturing_a_reference_cannot_be_stored_or_returned` に `clos_generic_pair` を足した。

## 決定 (利用者): 字面は `alloc.closure.pack(f)?`

案 A を採った。署名は `spec/stdlib/alloc/closure.sig` の `fn alloc.closure.pack[F](f: F) -> Result<F, alloc.alloc.AllocError> uses [alloc] panics never pub` で、検査器 (`types.rs` の `call_def`) が戻り値の `Result` の中を `f` と同じ引数・戻り値・効果の型を消した `fn(..)` (`id: None`) に置き換える。利用者の閉包リテラルの文法は変えない。

- 診断: pack を通さず、取り込みを持つ閉包が型を消される形 (戻り値の宣言が `fn(..)`・`return`・総称の `T` を通って呼び出しの外へ出る・別々の閉包の if/match の合流・ブロックの値) は新しい **E4040** (explain.rs に文面)。取り込みのない閉包・関数の項目、引数に渡してその場で呼ぶ形は対象外。参照を取り込む閉包は pack しても E3060。符号は E4027〜E4031 が想定例の仮の番号 (stage2-steps.md) なので避け、空きの E4040 にした。`uses [alloc]` は pack の署名から既存の E4001 / E4020 が求める (`ksn fix` は alloc を足す)。
- `ksn fix` による pack の自動挿入 (戻り値を Result にして `?` を足す書き換え) は未実装 (戻り値の型と呼び出し側の両方を変える。診断の文面が直し方を示す)。
- 別々のクロージャの if/match の合流 (`join_arm`) の型は、取り込みのない閉包どうしでも `id: None` (型を消した fn 型) にした。以前は先頭の閉包の型になり、KIR が後の枝を取り違えうる形だった。

## 済み (KIR)

- 取り込みのない閉包を値の位置 (ブロックの最後・`match` の腕・`if` の枝) で関数の番地として下ろす (`closure_value`)。`ブロック・if の値になるクロージャ` / `match の腕の値になるクロージャ` の下ろせない理由は、取り込みのない形では消えた。`value_ty` は型を消した `fn(..)` を `fn#` に (従来は unit)。
- `alloc.closure.pack` を呼ぶプログラムだけ、型を消した関数値を `{関数の番地, 環境の番地}` の組 (`clo#署名`、`AggTab::clo_pair`) で持つ。呼び出しは環境の番地の null で分岐し、null でなければ環境を先頭の引数に足す (`indirect_call_with`)。関数の項目・取り込みのない閉包は環境 null の組 (`wrap_fn`)。使わないプログラムの下ろしは変えていない (退行を避けるため。全面移行は FFI のコールバックなど `fn#` を C へ渡す形の整理が要る)。
- `pack(f)` (`pack_closure`): 環境をヒープへ確保して取り込み (スカラー・`&str`/スライスの {ptr,len}・`move` した Vec/String のヘッダ 3 語。元のヘッダは null にして取り込み側の解放を止める) を移し、環境から読んで本体を呼ぶ橋 `<鍵>$pk` を作る。本体と橋の効果は関数値の署名にそろえる。確保の失敗は `Err` を返せるが、いまの KIR は `Box.new` と同じく失敗を起こさない (`Ok` だけ)。
- **環境は解放しない** (shortcut)。型を消した関数値は検査器上 `Copy` (`fn(..)` は常に Copy) で、`t.pair[T: Copy]` のような複製を下ろしの側で数えられない。解放を足すと二重解放になりうるため、メモリを返さない (リークする) 代わりに安全な側へ倒した。環境の寿命を持つなら、型を消した関数値のうち環境を持つものを `Copy` にしない (検査器の規則) か、環境に参照数を持たせる必要がある。ASan の漏れ検査には引っかかる。

## 通した試験

- check_borrow (`closure_capturing_a_reference_cannot_be_stored_or_returned`)。KIR・effects は未着手のため他は触っていない。

## 残り

- 案 A (または別案) の決定 → effects・型付けの `pack` と暗黙の変換の拒否 (診断の符号と `explain.rs`)、KIR の閉包値、試験の書き換え、退避の件数の更新、各文書 (日英・`spec/language.md` の閉包の節)・CHANGELOG・設計書。

- 副作用: `linear_ok/flow_default_ok.ksn` の `t.closure_after` は `capture [&x]` の閉包を `t.pair` に通していたので `capture [move x]` に書き換えた (決定どおり)。check_borrow は 124 件通る。`--tier fast` ・閉包系の他の試験 (vm_lower_closures・engine_compare など) は未実行。

## 各文書に書く文面 (取り込み側が写す)

- `spec/language.md` の閉包の節 (「関数型 `fn(T) -> U uses [E] panics P` は環境を持たない関数ポインタ型で、…」の後ろ) に追記: 「環境を持つクロージャ (`capture` が空でない) を、型を消した関数値 (`fn(..) -> R`) として関数から返す・総称の型引数に束縛して呼び出しの外へ出す・`if` / `match` の枝やブロックの値にする形は、`alloc.closure.pack(f)?` で包む (E4040)。`pack` は環境をヒープへ置き、`Result<fn(..) -> R, alloc.alloc.AllocError>` を返す (`uses [alloc] panics never`。`alloc.boxed.Box.new` と同じ形)。包む関数は署名に `uses [alloc]` を持ち、`?` で失敗を渡す。取り込みのない閉包と関数の項目は環境がないので包まない。引数に渡してその場で呼ぶ形も包まない。参照を取り込む閉包 (`capture [&x]`) は `pack` しても E3060 (二級の値): `move` で取り込む。」英語版 (`spec/language.en.md` 相当、`docs/en/`) も同じ内容。
- E3060 の節 (`spec/language.md` の参照は二級の値): 「(3) の参照を取り込んだクロージャは、総称の型引数 `T` に束縛されて呼び出しの戻り値へ出る形 (`t.pair(f)`) も拒む」。`docs/borrow_rules.md` の K4 にも同じ一文。explain.rs の E3060 の (3) にも足す (今回は触っていない)。
- `docs/checker-rule-map.md`: E4040 (`types.rs` の `check_erase` / `join_arm` / `Block` の値 / `note_closure_generic_escape`) と、E3060 の総称経由 (`note_closure_generic_escape`) の行。
- `docs/design/設計_VM一本化.md` 表 13 (クロージャ): 「型を消した関数値は、`alloc.closure.pack` を使うプログラムでは {関数の番地, 環境の番地} の組。取り込みのない閉包は値の位置 (ブロック・if・match) で関数の番地として下りる。残りは環境の解放 (下の既知の制限)」。表 4: 退避の理由の件数は退避の節に。
- `docs/design/設計_KIR.md`: 型を消した関数値の組 `clo#署名`・橋 `$pk`・環境の配置 (8 バイトの境、スカラー / fat / ヘッダ 3 語)・null 分岐の呼び出し。
- `docs/known-limitations.md` (日英) と `ALPHA.md`: `alloc.closure.pack` の環境は解放されない (漏れる)。型を消した関数値が `Copy` で複製を数えられないため。ASan の漏れ検査に出る。取り込みの型はスカラー・`&str`・`move` した `Vec` / `String` に限る (ほかは下ろせない理由を出して木走査へ退避)。`ksn fix` は pack を自動では足さない。
- `docs/en/cheatsheet.md` / `チートシート.md`: `pack(f)?` の例を 1 つ。
- `CHANGELOG.md` (段 5): 上の「何をなぜ」「済み (KIR)」を 1 項目にまとめる。
