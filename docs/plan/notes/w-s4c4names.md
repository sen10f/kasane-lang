# w/s4c4names: 列挙型の名前付きペイロードの仮の欄名の付け直し

状態: 未検証 (付け直しと `.ksnr` の再生成まで。tier fast・check_all・doc_examples・ksnr_roundtrip --strict・各パッケージの check/fmt は取り込み側で回す)。lock は書き換えていない・accept していない。

## 付け直した名前 (旧 → 新)

公開 API (lock の E9060〜E9071 の見込み):

- `ui.event.Event.PointerMove`: `f32_1` → `x`、`f32_2` → `y`
- `ui.event.Event.PointerDown` / `PointerUp`: `f32_1` → `x`、`f32_2` → `y`、`u8_1` → `button`
- `ui.event.Event.Wheel`: `f32_1` → `x`、`f32_2` → `y`、`f32_3` → `dx`、`f32_4` → `dy` (`ui.platform` の `ev.wheel_x`・`ev.wheel_y` と `scroll.on_wheel` の使い方から)
- `ui.event.Event.KeyDown` / `KeyUp`: `u32_1` → `key` (`modifiers` は元から)
- `ui.event.Event.Resize`: `f32_1` → `w`、`f32_2` → `h`
- `parse.err.Error.Syntax` と `parse.Outcome.Syntax` (selfhost/parse): `usize_1` → `line`、`usize_2` → `pos`、`u32_1` → `code`、`u32_2` → `want` (コメント「Syntax (行, バイト位置, 符号, 期待)」と `error_text` の引数順から)
- examples/json `Node`: `Array` は `usize_1` → `first`・`usize_2` → `count`、`Object` は `first`・`pairs`、`Number` / `Str` は `start`・`stop` (`end` は予約語なので避けた)

公開でない (examples・試験の入力):

- examples/demo・examples/tour の `Shape.Rect`: `i32_1` → `w`、`i32_2` → `h`
- stage0/tests/data: `E2050b` と `if_let_prog` の `Pair` は `left`・`right`、`native_ref_string_payload` の `Entry` は `u32_1` → `id`、`user_drop/misc` の `E.B` は `tag`・`log`
- stage0/tests/if_let.rs の置換前の文字列も合わせた

直さなかったもの: stdlib の `Slot`・`HashCell`・`json.Node`、spec の例・適合試験、docs の ksn ブロック、bench は取り込み時点で既に意味のある名前 (`generation`・`next`・`hash`・`key`・`value`・`first`・`count` など) だった。`stage0/tests/enum_named.rs` の `i32_1` は `ksn fix` が付ける名前そのものの試験なので残した。

## 名前付きの列挙子の構築の評価順 (調べ)

- `stage0/src/enum_named.rs` 冒頭: 「欄の評価順は、書いた順ではなく宣言の順になる (構造体のリテラルは書いた順)」。つまり現状は構造体と違う。
- `spec/language.md` 103 行目: 「構築は `t.Shape.Rect { w: 3, h: 4 }` ... (構造体と同じ。欄は宣言の順に評価され、パターンは欄を省ける ...)」。仕様の文は列挙型の評価順を宣言順と明記する一方で「構造体と同じ」とも書き、構造体は書いた順の実装なので文が自己矛盾に読める。
- `spec/language.md` 618 行目: 一般則は「評価順は左から右」。`docs/design/設計_意味の基準.md` の N6 は代入の右辺先行の話で、欄の順には触れていない。
- 構造体の値の保持順 (kir_native.rs 2578 行) は宣言順だが、これは格納の話で評価順ではない。
- 判断材料: 書いた順に揃えるなら一般則 (左から右) と構造体に合う。宣言順のままなら仕様 103 行目の文の「構造体と同じ」を直す必要がある。副作用を持つ式を欄に書いたときだけ差が出る。この枝では直していない。

名前付きの列挙子の構築 `E.V { b: f(), a: g() }` は位置の形へ下ろすとき欄を宣言の順に並べていたため、副作用のある欄が宣言の順に評価され、構造体のリテラル (書いた順) と一般則 (左から右) に反していた。`enum_named.rs` の下ろしを、書いた順が宣言の順と違い、リテラル以外の欄が 2 つ以上あるときだけ、書いた順の一時の `let` を束ねた `Block` の中で位置の `Call` を組む形に直した (順が同じ・リテラルだけの構築は従来どおりの `Call`)。借用・移動・網羅性は位置の形のままで変わらない。spec/language.md の「欄は宣言の順に評価され」を「書いた順に」へ直した (docs/en に対応の文は無い)。試験は `stage0/tests/enum_named.rs` の `named_variant_fields_are_evaluated_in_written_order_in_vm_and_native`。
