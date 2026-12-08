# w/s5clo: 取り込みつき閉包を値として扱う (M3 本体) の着手

## 何をなぜ (済み)

- 総称の型引数 `T` を通して、参照を取り込む閉包 (`capture [&x]` / `[&mut x]`) が呼び出しの外へ出る形 (`t.pair(f)` が `(T, T)` を返す) を E3060 で拒む。型付き木の規則ではなく `types.rs` の呼び出しの型付け (`note_closure_generic_escape`、`note_static_args` の隣) に置いた。理由: 閉包の取り込みの種類 (`closure_caps`) と引数の型 (`id: Some` の閉包型) が揃うのがここで、`tast_rules/` へ持ち込むと取り込み表を運ぶ必要がある。規則は「引数の宣言の型が型パラメータ `P` を含み、戻り値の宣言の型も `P` を含み、実引数が (タプルの中も含め) 参照を取り込む閉包」。引数で渡してその場で呼ぶ形 (`t.apply(f)` の `-> u32`) は戻り値に `T` が出ないので通る。試験は `check_borrow.rs` の `closure_capturing_a_reference_cannot_be_stored_or_returned` に `clos_generic_pair` を足した。

## 止めた点 (決めてほしい。字面の選択が大きいので区切った)

利用者の決定は「型を消した閉包値 (`fn(..) -> T` として返す・総称 `T` に入れて外へ出す・if/match/ブロックの値) の環境はヒープ、確保の失敗は `Result<閉包, alloc.alloc.AllocError>` で `?` に渡す」。この字面を実装前に選ぶ必要があり、調べて次の事実が分かった。

1. 現在の型検査では、閉包リテラルの型は `Ty::Closure { id: Some(node) }` (閉包ごとに別の型)、書かれた `fn(..) -> T` は `id: None`。`id: Some` から `id: None` への暗黙の変換が「型を消す」点で、`return` / 本体の最後の式・`T` の束縛・if/match の合流・ブロックの値の全部で起こる。暗黙のまま `Result` にはできない (式の型が文脈で変わる。「書き方は 1 通り」と相性が悪い)。
2. 案 A (推奨): 型を消すことを明示の関数にする。`alloc.closure.pack(f) -> Result<fn(..) -> R, alloc.alloc.AllocError> uses [alloc] panics never` (署名はコンパイラ組み込み。`F` から `id: None` の同じ引数・戻り・効果の関数型を作る)。使い方は `alloc.boxed.Box.new(alloc, v)?` と同じ形 (`pack(f)?`)。利用者が書く閉包リテラルの文法は変えない。効果 `alloc` は `pack` の署名から自然に要求され (既存の効果の違反の診断と `ksn fix` の alloc 追加がそのまま効く)、新しい符号が要るのは「環境を持つ閉包 (取り込みが空でない) を `pack` を通さず型を消す暗黙の変換」を拒む 1 つだけ (E3xxx、直し方は `alloc.closure.pack(f)?` を通す)。取り込みの空な閉包・関数の項目は従来どおり `pack` なしで `fn(..)` に変換できる (環境がなく確保がいらないため)。`Box.new` の `allocator` 引数は付けない (YAGNI。KIR は `System` だけを持つ)。
3. 案 B: リテラルの型を、型を消す位置だけ `Result<..>` にする。却下 (1)。
4. 影響範囲 (grep): 取り込みつき閉包を返す・`T` に通す入力は `stage0/tests/data/{check_ok/sec_closure_ok,check_ok/copy_clone_shared_ok,...}` と `check_borrow.rs` / `vm_lower_closures.rs` の数件だけ。`apps/` `ui/` `selfhost/` `examples/` に `-> fn(` は無い。

## KIR の調べた事実 (3 の着手前提)

- 閉包の本体は `closure_lit` (`kir_lower_coll.rs`) で別関数 (`Func`、鍵は `closure_key`) に下ろされ、取り込みは先頭の追加の引数 (`cap_tys`) になる。呼び出し側の「閉包の値」は `Kind::Closure { key, caps, .. }` というスロットの種類 (実行時の値は unit) で、呼び先ごとに展開して消える。実行時の値になるのは `Ty::FnPtr(sig)` (番地だけ。`sig` は uses/panics の署名の添字で引数の型は持たない) の捕獲なし・関数の項目だけ。
- 環境を持つ値にするには、型を消した関数型 (`Src::Closure { id: None }`) の実行時表現を全部 `{FnPtr, env ptr}` の集成体にそろえる必要がある (関数の項目・捕獲なしの閉包も、環境を第 1 引数に取る薄い橋を挟んで env = null)。`Src::Closure{id:None}` は捕獲つきも捕獲なしも受けるので、一部だけ別表現にすると `fn(..)` 型の引数・欄・戻り値で区別が付かない。触る所: `kir_lower.rs` の `fnptr_tys`・`CallIndirect` の呼び (1935〜1990 行)、`FnAddr` (1207)、`coerce_fn` (`kir_lower_refs.rs`)、`kir_lower_agg.rs` の欄の関数値 (1050)、`kir_lower_ffi.rs` (extern のコールバックは `FnPtr` のまま残す)。
- 環境へ入れる取り込みの種類 (`CapHow`) ごとに所有の扱いが違う: `Plain` (スカラー・Copy 集成体) はそのまま、`Borrow(Vec/String)` で `move` したヘッダは今はフレーム上のヘッダの番地を渡している (環境に移すにはヘッダ 24 バイトを環境へ複製し、本体へは環境内の番地を渡す)、`Guard`・`SharedScalar`・`Closure` (入れ子) は `pack` では拒む (理由を出す) のが最初の範囲として妥当。破棄は `drop_closure_caps` を環境の型の破棄に移す。
- 検証の順序: `sec_closure_ok.ksn` の `t.owned` (`String` の `move` 取り込み) → 三者一致 (`vm_lower_closures.rs` に新規) → `vm_close_reasons`/`vm_lower_closures` の拒む 3 件 (block/if/match の値) を `pack` つきの下りる形へ → `t.pair(f)` の退避を消し `tests/vm_fallback_floor.json` を skip 1 / 理由 1 種へ。ASan の漏れ検査で環境の解放を見る。

## 通した試験

- check_borrow (`closure_capturing_a_reference_cannot_be_stored_or_returned`)。KIR・effects は未着手のため他は触っていない。

## 残り

- 案 A (または別案) の決定 → effects・型付けの `pack` と暗黙の変換の拒否 (診断の符号と `explain.rs`)、KIR の閉包値、試験の書き換え、退避の件数の更新、各文書 (日英・`spec/language.md` の閉包の節)・CHANGELOG・設計書。

- 副作用: `linear_ok/flow_default_ok.ksn` の `t.closure_after` は `capture [&x]` の閉包を `t.pair` に通していたので `capture [move x]` に書き換えた (決定どおり)。check_borrow は 124 件通る。`--tier fast` ・閉包系の他の試験 (vm_lower_closures・engine_compare など) は未実行。
