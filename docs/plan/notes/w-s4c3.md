写し済み (w/docs6)

# w-s4c3: 境界の fail-closed (C3・決定 30) と閉じたトレイト core.num.Int (C5・決定 31)

## 今の実装に穴が残っていたか
| 設計の言う穴 | 結果 |
|---|---|
| 基本型は core・alloc・std のトレイトを全部満たすとみなす (bounds.rs の `Ty::Prim`) | 残っていた。`range(f64)`・`range(bool)` が W9040 だけで通った。塞いだ |
| 宣言の無い型は実装あり (`types.get(n)?`) | 残っていた。宣言の無い名前は満たさないに変えた |
| タプル・配列は中身で決める | 残る。基本型の表で決まるので、中身の判定は表を通る。`Display` だけはタプル・配列・スライスに無い |
| 関数型・dyn・閉包・`()` は満たす | 残っていた。閉包は Copy・Clone・TryClone・Fn*・Debug だけ、`()`・生ポインタは比較・複製・Debug だけ、dyn はそのトレイト自身と requires だけにした |
| derive の検査が欄の基本型を見ない | 残っていた。f32・f64 を (参照・配列・タプル・型引数を含めて) 含む欄の derive Eq・Ord・Hash を E2036 で拒む |
| 浮動小数のリテラルのパターン | 残っていた。E2023 (`is` の中も)。直し方は `==`・`total_cmp` の if |
| 関数型の鍵 (`T: Ord` に関数) | 残っていた (上の閉包の行)。反例 s4c3_key_fn |
| ord_provides の特別扱い | 基本型は .sig の `impl core.cmp.Ord for ..` を見るようにした (bool・char・str。整数・浮動小数の min・max は num.sig の関数が先に解く) |
| E1122 の案内が「pub を付けよ」 | 「その型のモジュールが公開する作る関数・読む関数を使う。pub は不変条件を壊す」に変えた (check.rs の 2 か所と explain.rs) |
| 実装の対象が基本型のとき p.impls の鍵が "prim" になる | 副産物のバグ。program.rs で型名にした (`impl core.iter.Step for i32` が表に入っていなかった) |

## 変えたもの
- `spec/stdlib/core/prim.sig` (新): 基本型 × トレイトの表。整数 12・f32・f64・bool・char・str に Debug・Display・Clone・Copy・TryClone・PartialEq・PartialOrd、浮動小数以外に Eq・Ord・Hash。整数 12 型に `core.num.Int`。Step は従来どおり num.sig (生成物なので触らない)、ToJson・FromJson は std/json.ksn の既存の impl。
- `spec/stdlib/core/num.ksn`: `trait core.num.Int requires core.cmp.Ord, core.ops.Copy pub` (閉じたトレイト。利用者の `impl` は E2034)。
- `stage0/src/tast_rules/bounds.rs`・`check.rs`・`types.rs`・`program.rs`・`tast_rules/type_eq.rs`・`explain.rs`。
- 試験: `stage0/tests/data/unsound/s4c3_*` 8 件 (range_f64・range_bool・key_fn・derive_f64・pattern_f64・int_user_impl・int_bound_f64)、`stage0/tests/s4c3_closed_bounds.rs`。

## コーパスで新しく拒まれた件数と直し方
- examples・apps・selfhost・bench の参照解: 0 件 (範囲の整数・str・bool の check.eq などは表に入れて通した)。
- ui/kasane の ui.platform_test.ksn: 浮動小数のリテラルのパターン 5 件 (`got is Some(Event.PointerDown(10.0f32, ..))`)。`if let Some(Event.X(x, y, b)) = got` で束ねて `==` で比べる形に直した。
- stage0/tests/kir_native_gaps6.rs の `match x { 1.5f32 => .. }` 1 件: if の連鎖に直した。
- stdlib: 0 件。

## 決めてほしいこと
1. Closure に Debug を通した理由: `std.thread.SpawnError<F>` を `.unwrap()` する形 (net_async_mt の 3 試験) が `F: Debug` を要る。SpawnError の Debug が F を要らない形に直せるなら Closure の Debug を外せる (下ろし側 kir_lower* の仕事。触っていない)。
2. 生ポインタ・`()` に比較・Hash・Debug を認めた表 (bounds.rs の UNIT_TRAITS) が実装と合っているか。
3. 基本型の ToJson・FromJson: 今ある impl は bool・整数 (i128・u128 を除く)・String。f32・f64・char・str の impl は無いので、`T: ToJson` に f64 を入れると E2030 になる (以前は通って下ろしで困った)。足すかは別件。

## 文書に書く文面 (日英)
- 仕様 4.3 / 5.1 (トレイトの境界): 「基本型が満たすトレイトは `spec/stdlib/core/prim.sig` の `impl` の表で決まる。表に無い組 (`range(f64)`・`f32: Hash`) と宣言の無い型は E2030」。EN: "The traits a primitive type satisfies are exactly the `impl` rows in `spec/stdlib/core/prim.sig`; a pair not in the table, or an undeclared type, is E2030."
- E2036 (derive): 「f32・f64 を欄に持つ型は Eq・Ord・Hash を derive できない」。EN: "A type with an f32 / f64 field cannot derive Eq, Ord or Hash."
- E2023 (パターン): 「浮動小数のリテラルはパターンに書けない (-0.0 に当たり NaN に当たらない)。`==` か `total_cmp` で比べる」。EN: "A float literal cannot be a pattern (it matches -0.0 and never NaN); compare with `==` or `total_cmp`."
- E2034: 「`core.num.Int` は閉じたトレイト (整数 12 型だけ、標準ライブラリだけが実装)」。EN: "`core.num.Int` is a closed trait: the 12 integer types, implemented only by the standard library."
- E1122: 「非 pub の欄は、その型のモジュールが公開する関数で作る・読む。pub を足すと不変条件を誰でも壊せる」。EN: "Build or read a private field through a function the type's module exposes; adding `pub` lets any module break the invariant."
- CHANGELOG: C3 (境界の fail-closed・浮動小数の抜け)・C5 (core.num.Int・E1122 の文面)。known-limitations: 下の残りを参照。

## 残り・意図して入れなかったもの
- TotalF64 (全順序の浮動小数の型) は今回入れない (利用者の決定)。
- `core.num.Int` は Ord・Copy を requires に持つだけでメソッドを持たない。演算子 (`+` など) を型パラメータに使える型検査の拡張は入れていない (`a < b` は Ord 経由で通る。算術は演算子の多重定義を入れない決定 31 のとおり別の段)。整数の総称の算術は `T: Int` でも書けない。
- `ToJson`・`FromJson` の derive の判定 (derive_json.rs) は従来どおり別の規則。
- 浮動小数の範囲パターン (`0.0f32..1.0f32` があれば) は見ていない (grammar に無ければ不要。parser.rs は触らない)。
- stdlib を変えたので、依存を持つパッケージの lock が E9048 になる (取り込み側で `ksn lock --upgrade`)。
- 既存の失敗 (この枝とは無関係): check_diag の `nested_block_on_via_fn`・`task_threads_*`・`recursion_through_a_fn_bounded_parameter_requires_a_stack_declaration`、net_more の `net_scope_with_only_cidrs_refuses_names` (この環境の UDP で `os` エラー)、selfhost/emit の E9072。
