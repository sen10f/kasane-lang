写し済み (w/docs6)

# w/s5clo: 取り込みつき閉包を値として扱う (M3 本体) の着手

## 何をなぜ (済み)

- 総称の型引数 `T` を通して、参照を取り込む閉包 (`capture [&x]` / `[&mut x]`) が呼び出しの外へ出る形 (`t.pair(f)` が `(T, T)` を返す) を E3060 で拒む。型付き木の規則ではなく `types.rs` の呼び出しの型付け (`note_closure_generic_escape`、`note_static_args` の隣) に置いた。理由: 閉包の取り込みの種類 (`closure_caps`) と引数の型 (`id: Some` の閉包型) が揃うのがここで、`tast_rules/` へ持ち込むと取り込み表を運ぶ必要がある。規則は「引数の宣言の型が型パラメータ `P` を含み、戻り値の宣言の型も `P` を含み、実引数が (タプルの中も含め) 参照を取り込む閉包」。引数で渡してその場で呼ぶ形 (`t.apply(f)` の `-> u32`) は戻り値に `T` が出ないので通る。試験は `check_borrow.rs` の `closure_capturing_a_reference_cannot_be_stored_or_returned` に `clos_generic_pair` を足した。

## 決定 (利用者): 字面は `alloc.closure.pack(f)?`

案 A を採った。署名は `spec/stdlib/alloc/closure.sig` の `fn alloc.closure.pack[F](f: F) -> Result<F, alloc.alloc.AllocError> uses [alloc] panics never pub` で、検査器 (`types.rs` の `call_def`) が戻り値の `Result` の中を `f` と同じ引数・戻り値・効果の型を消した `fn(..)` (`id: None`) に置き換える。利用者の閉包リテラルの文法は変えない。

- 診断: pack を通さず、取り込みを持つ閉包が型を消される形 (戻り値の宣言が `fn(..)`・`return`・総称の `T` を通って呼び出しの外へ出る・別々の閉包の if/match の合流・ブロックの値) は新しい **E4040** (explain.rs に文面)。取り込みのない閉包・関数の項目、引数に渡してその場で呼ぶ形は対象外。参照を取り込む閉包は pack しても E3060。符号は E4027〜E4031 が想定例の仮の番号 (stage2-steps.md) なので避け、空きの E4040 にした。`uses [alloc]` は pack の署名から既存の E4001 / E4020 が求める (`ksn fix` は alloc を足す)。
- `ksn fix` の E4040 の直しは、閉包が `fn(..) .. {` で始まる行にあり、戻り値の位置か、関数が `Result<.., AllocError>` を返すときだけ。呼び出し側の `match` / `?` への書き換えは人が直す。
- 別々のクロージャの if/match の合流 (`join_arm`) の型は、取り込みのない閉包どうしでも `id: None` (型を消した fn 型) にした。以前は先頭の閉包の型になり、KIR が後の枝を取り違えうる形だった。

## 済み (KIR)

- 取り込みのない閉包を値の位置 (ブロックの最後・`match` の腕・`if` の枝) で関数の番地として下ろす (`closure_value`)。`ブロック・if の値になるクロージャ` / `match の腕の値になるクロージャ` の下ろせない理由は、取り込みのない形では消えた。`value_ty` は型を消した `fn(..)` を `fn#` に (従来は unit)。
- `alloc.closure.pack` を呼ぶプログラムだけ、型を消した関数値を `{関数の番地, 環境の番地}` の組 (`clo#署名`、`AggTab::clo_pair`) で持つ。呼び出しは環境の番地の null で分岐し、null でなければ環境を先頭の引数に足す (`indirect_call_with`)。関数の項目・取り込みのない閉包は環境 null の組 (`wrap_fn`)。使わないプログラムの下ろしは変えていない (退行を避けるため。全面移行は FFI のコールバックなど `fn#` を C へ渡す形の整理が要る)。
- `pack(f)` (`pack_closure`): 環境をヒープへ確保して取り込み (スカラー・`&str`/スライスの {ptr,len}・`move` した Vec/String のヘッダ 3 語。元のヘッダは null にして取り込み側の解放を止める) を移し、環境から読んで本体を呼ぶ橋 `<鍵>$pk` を作る。本体と橋の効果は関数値の署名にそろえる。確保の失敗は `Err` を返せるが、いまの KIR は `Box.new` と同じく失敗を起こさない (`Ok` だけ)。
- **環境の解放と所有・専用の型** (利用者の決定): `alloc.closure.pack(f)` の戻り値は `Result<alloc.closure.Closure<fn(..) -> R>, AllocError>`。`Closure<F>` は `spec/stdlib/alloc/closure.sig` の名義型で、検査器は `Ty::Closure { cap: Cap::Own, id: None }` として扱う (`from_v` が写す)。普通の `f(x)` で呼べ、Copy でも Clone でもなく (`moves.rs` copy()・`check.rs` is_copy_ty・KIR の `src_is_copy`・`marker_unsat`)、型を消した関数値同士では普通の `fn(..)` と相互に代入できない (E2023。`type_eq.rs` と `types.rs` の単一化)。普通の `fn(..)` と関数の項目は従来どおり Copy (プログラム単位の切り替えは無い)。移動と使用後の使用は既存の規則で、`t.pair[T: Copy]` へは渡せない。環境なしの閉包リテラルは `Closure` の位置へ直接入れてよい (環境が null の組)、関数の項目は `pack(t.f)` で包む。KIR では組 `clo#<署名>` を所有物として扱い、環境の先頭の 2 語に解放の橋 `<鍵>$pd` と複製の橋 `<鍵>$pc` の番地を置く。最後の持ち主が `$pd` を呼び、取り込んだ String / Vec のバッファと環境を解放する (環境が null の組は何もしない)。局所の関数値を呼ぶだけでは所有を移さない。複製は明示の `alloc.closure.try_clone(&f)` (`Result<F, AllocError>`、`uses [alloc]`)。所有物を要素に持つ Vec の取り込みは下ろせない (退避)。

## 通した試験・退避の件数

- 退避の件数 (`tests/engine_compare.py`、dev-fast ではなく release の ksn): skip 2 → 1、理由 2 種 → 1 種 (`t.pair(f)` が下りた。残りは `t.fill` の const パラメータ)。不一致 0。`tests/vm_fallback_floor.json` を `skip: 1` に下げた。
- `--tier fast` の前回の失敗 16 本のうち、E4040・E3060 の総称経由の規則が標準ライブラリの関数 (`std.thread.spawn` の `SpawnError<F>` など) に誤って当たったものを直し (threads・chan_bounded・rt_*・spawn_send・kir_native_*・net_async_mt・wasm_spa は通った)、`vm_lower_closures`・`check_borrow` (新規 `closure_with_env_becoming_a_value_needs_pack` を含む)・`vm_lower_static`・`d3_table` を通した。`user_drop` の `escape_ret` は E4040 で拒まれる形に試験を直した。
- 通っていない・取り込み側が見るもの: (1) `ui_parity` ほか lock を持つパッケージ: 標準ライブラリに `spec/stdlib/alloc/closure.sig` を足したので stdlib の hash が変わり、`kasane.lock` が E9048 になる。リポジトリの lock は書き換えていない (指示)。取り込み側で `ksn lock --upgrade` (ui・selfhost・examples/ui_demo など) が要る。(2) `net_more` の `net_scope_with_only_cidrs_refuses_names` は UDP の bind がこの環境で `os` エラーになる環境依存 (変更と無関係)。(3) `spec/tools/check_all.py` の guidance は E4037 の `ksn fix` の主張で失敗 (この変更と無関係の既存の失敗)。

## 残り (この枝でやっていない)

- ASan は環境に無く、漏れ検査は常駐メモリで代用した (300000 回の pack + 呼び出し + try_clone の繰り返しで 1.6 MB のまま。解放前は 39 MB)。
- `ksn fix` の E4040 の直しは、閉包が `fn(..) .. {` で始まる行にあり、戻り値の位置か、関数が `Result<.., AllocError>` を返すときだけ。呼び出し側の `match` / `?` への書き換えは人が直す。
- 全プログラムで型を消した関数値を組にする (FFI のコールバック `fn#` を C へ渡す形を分けてから)。いまは pack を使うプログラムだけ。
- pack できる取り込みの型の拡張 (集成体・入れ子の閉包・ガード)。いまはスカラー・`&str`・`move` した `Vec` / `String`。ほかは下ろせない理由を出して木走査へ退避。
- 上の「各文書に書く文面」の取り込み、CHANGELOG・設計書。

## 各文書に書く文面 (取り込み側が写す)

- `spec/language.md` の閉包の節 (「関数型 `fn(T) -> U uses [E] panics P` は環境を持たない関数ポインタ型で、…」の後ろ) に追記: 「環境を持つクロージャ (`capture` が空でない) を、型を消した関数値 (`fn(..) -> R`) として関数から返す・総称の型引数に束縛して呼び出しの外へ出す・`if` / `match` の枝やブロックの値にする形は、`alloc.closure.pack(f)?` で包む (E4040)。`pack` は環境をヒープへ置き、`Result<fn(..) -> R, alloc.alloc.AllocError>` を返す (`uses [alloc] panics never`。`alloc.boxed.Box.new` と同じ形)。包む関数は署名に `uses [alloc]` を持ち、`?` で失敗を渡す。取り込みのない閉包と関数の項目は環境がないので包まない。引数に渡してその場で呼ぶ形も包まない。参照を取り込む閉包 (`capture [&x]`) は `pack` しても E3060 (二級の値): `move` で取り込む。」英語版 (`spec/language.en.md` 相当、`docs/en/`) も同じ内容。
- E3060 の節 (`spec/language.md` の参照は二級の値): 「(3) の参照を取り込んだクロージャは、総称の型引数 `T` に束縛されて呼び出しの戻り値へ出る形 (`t.pair(f)`) も拒む」。`docs/borrow_rules.md` の K4 にも同じ一文。explain.rs の E3060 の (3) にも足す (今回は触っていない)。
- `docs/checker-rule-map.md`: E4040 (`types.rs` の `check_erase` / `join_arm` / `Block` の値 / `note_closure_generic_escape`) と、E3060 の総称経由 (`note_closure_generic_escape`) の行。
- `docs/design/設計_VM一本化.md` 表 13 (クロージャ): 「型を消した関数値は、`alloc.closure.pack` を使うプログラムでは {関数の番地, 環境の番地} の組。取り込みのない閉包は値の位置 (ブロック・if・match) で関数の番地として下りる。残りは環境の解放 (下の既知の制限)」。表 4: 退避の理由の件数は退避の節に。
- `docs/design/設計_KIR.md`: 型を消した関数値の組 `clo#署名`・橋 `$pk`・環境の配置 (8 バイトの境、スカラー / fat / ヘッダ 3 語)・null 分岐の呼び出し。
- `docs/known-limitations.md` (日英) と `ALPHA.md`: `alloc.closure.pack` で包んだ関数値は所有の値 (Copy / Clone でない。複製は `alloc.closure.try_clone`)。取り込みの型はスカラー・`&str`・`move` した `Vec` / `String` (要素が所有物でないもの) に限る (ほかは下ろせない理由を出して木走査へ退避)。`ksn fix` の E4040 は戻り値の位置などの限られた形だけ。
- `docs/en/cheatsheet.md` / `チートシート.md`: `pack(f)?` の例を 1 つ。
- `CHANGELOG.md` (段 5): 上の「何をなぜ」「済み (KIR)」を 1 項目にまとめる。
