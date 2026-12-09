# w/s4c4: 列挙型を強くする (C4・TYP-7・TYP-8)

枝 `w/s4c4` (起点 dev ac3e80b0)。CHANGELOG・設計書は未更新 (このメモを取り込み側が写す)。

## 何を入れたか

1. **名前付きの列挙子**: ペイロードが 2 つ以上の列挙子は欄に名前を付けた形だけ。1 つは位置のまま `Circle(i32)`。

   ```
   enum t.Shape derive [Debug] pub
       Circle(i32)
       Rect {
           w: i32
           h: i32
       }
   end t.Shape
   ```

   構築 `t.Shape.Rect { w: 3, h: 4 }`・パターン `t.Shape.Rect { w: a, h: b }` (構造体と同じ字面。パターンは欄を省ける。`{ w, h }` の省略形と `..` は構造体と同じく無い)。
2. **`ksn fix`**: 位置の複数ペイロードは宣言 E2088、構築・パターンの位置の使用 E2089 で拒み、`ksn fix` が欄の名前を付けて宣言と使用の全部を書き直す (複数行の呼び出しは機械では直さない)。
3. **`derive [Variants]`** (ペイロードの無い・型パラメータの無い列挙型だけ。違反 E2090): `T.count()`・`T.nth(i) -> Option<T>`・`x.ordinal()` (トレイト `core.enums.Variants`)。`T.variants() -> [T; N]` は KIR が配列リテラルを値で返せないため `nth` にした。
4. **列挙子ごとの値の表 `std.variant_map.VariantMap[K, V]`**: `from_fn(K.nth, 初期値の関数)` で作り、`get`・`set`・`len`。初期値の関数の `match` が列挙子を数えるので、列挙子を足すと E2021 になる。名前は `core.iter.Enumerate` と紛らわしくならないよう `VariantMap` (`EnumMap` は避けた)。

## 内部の作り

内部表現は位置のまま (`Def.variants`)。名前は `Def.variant_fields` (名前付きだけの並行表)。`enum_named::run` が 1 回の書き換えで名前付きの構築 (`StructLit`) とパターン (`PStruct`) を宣言の欄の順の位置の形 (`Call(Path)`・`PVariant`、省いた欄は `PWild`) に下ろすので、型・借用・網羅性・KIR・VM・ネイティブは無変更。宣言は `merge_variant_blocks` が 1 行に畳んで読む。Debug は `Rect { w: 1, h: 2 }`、ToJson/FromJson は `{"Rect":{"w":2,"h":3}}` (位置の複数ペイロードの旧形 `{"V":[..]}` からの変更)。`.ksnr` は Rust の struct-like variant と往復し、タプル形で 2 欄以上は E0070。headers の dump・stdcache (KSNSTD05)・lint (欄の行 8・`}` 4)・fmt・lsp の行番号 (`Def::variant_line`) も揃えた。新しい符号: E0077 (宣言の形・欄の重複)・E2088・E2089・E2090。

## fix の名前の付け方と理由

基本型は `<型名>_<番号>` (常に番号。素の `u32` などは予約語)、名前付きの型はその型名の最後の語の snake_case (重なれば `_1` `_2`)、`ref`・`ptr` は指す型の名前、配列・スライスは `items`、それ以外は `value`、キーワードと衝突したら `_value` を付ける。理由: 手作業 (fix なし) にすると corpus を機械で移せず、意味のある名前は型からは決められない。付けた名前は人が後で付け直す仮の名前。

## 制限・後続

- 構築の評価順は書いた順ではなく宣言の順。
- `{ .. }` (欄を全部無視) のパターンが無いので「どの欄でも良い列挙子」は欄の数だけ `_` を書く (構造体と同じ制約)。後続で検討。
- `VariantMap` の `K` は型の上の印だけ (中身は `Vec<V>`)。`V: 'static` は `from_fn` にだけ要る。

## corpus の書き換え

`KSN_FIX_ONLY=E2088,E2089 ksn fix` (隠しの環境変数) と `ksn fmt` で: examples (demo・json・tour・ui_demo・tutorial_ui)、selfhost (borrow・parse・types・resolve)、ui/kasane (event・scroll・widgets・本体)、stdlib の 6 列挙子 (`alloc.arena.Slot`・`alloc.collections.HashCell`・`std.json.Node`)、spec の例・適合試験 (P6 `unwrap_err_enum`)、stage0/tests/data、bench の `shape`、文書 (チートシート日英)。`.ksnr` は再生成。

## 公開定義の変更 (lock の E9060〜E9071 の見込み)

stdlib の `Slot`・`HashCell`・`json.Node`、examples/json の `Node`、ui/kasane の event・widgets・scroll の公開列挙型、selfhost の parse・types・resolve・borrow、examples の demo・tour・ui_demo・tutorial_ui。利用者の `ksn lock --accept` が要る。

## 文書の写し先

CHANGELOG (実装計画の番号 C4 の新しい順)、設計_改修計画の C4 の項、spec/language.md (3.2 の `enum` の本体・4.3 の derive。済み)、チートシート日英 (済み)、docs/known-limitations.md (上の制限)。
