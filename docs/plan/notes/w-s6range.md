写し済み (w/docs6)

# w/s6range: 範囲型 (C1 の段 6・設計_証明の導入 2.3)

枝 `w/s6range` (起点 `w/s4c1` の 622355fc)。CHANGELOG・設計書は未更新 (このメモを取り込み側が写す)。

## 何を入れたか

字面: `type t.Percent = u8 range 0..=100 pub` (区別型の `distinct_base` と `pub` の間に `range lo..=hi`)。閉区間・整数 12 型のみ・端は接尾辞のない整数 (負も可。`i16 range -40..=60`)。端は基の型に収まり lo <= hi でなければ E0063。`u128` の範囲の上端は `i128::MAX` まで (処理系の整数が i128 のため)。半開区間 `lo..hi`・浮動小数の基は E0063/E0002。

作り方と取り出し (処理系が足す。字面に無い行 0 の定義):

- `T.new(v)`: 範囲内の**整数リテラルだけ**を受ける。範囲外のリテラル・変数・式・関数値としての取り出し (`let f = t.Percent.new`) は E2086 (新しい規則 R、`tast_rules/range_lit.rs`)。
- `T.try_from_<基>(x) -> Result<T, core.num.TryFromIntError>` (`t.Percent.try_from_u8(x)`)。範囲外は `Err`。整数の `try_from_*` と同じ戻り値で、本体は `x < lo || x > hi` の比較 1 つ (Kasane で書いた定義を `distinct_fns` が足す)。
- `.get()`: 基の型の値を返す。区別型と同じく比較 (`==` `!=` `<` `<=` `>` `>=`) だけが同じ範囲型どうしで使え、算術は `.get()` で基の型に戻してから行う。範囲型に戻すときは再び `try_from_<基>` を通す。
- 欄 `value` は書けない (E1122。区別型と同じ)。範囲型の値が範囲を外れる道は `new` (リテラルの検査) と `try_from_<基>` (本体の比較) の 2 つだけ。`core.mem` に `zeroed`・`uninit` は無く、`derive` は `Default` を含まない。`unsafe` と生ポインタは従来どおり別の話。

範囲のパターン: `lo..=hi` (閉区間だけ。半開区間は無い)。整数の `match` と範囲型の値の `match` に書ける。範囲型の値には整数リテラルのパターンも書ける (中の `value` で比べる)。

- 網羅は値の区間で数える (`tast_rules/exhaustive.rs` の `range_cover`)。腕がすべて整数リテラル・`lo..=hi`・`_`・束縛で、対象が範囲型か範囲のパターンが 1 つでもあるときだけ。範囲型の領域は範囲、整数は型の最小〜最大 (`u128` だけは数えない)。足りない区間は E2021 (`pattern `51..=100` of `t.Percent` is not covered`)、前の腕の区間に含まれる腕は E2052。それ以外の形 (入れ子・タプルの中・列挙子の中) は従来のパターン行列に任せ、そこでは範囲のパターンは不透明なリテラルとして扱う (網羅とは数えない側に倒れる。健全)。
- 端が値の範囲の外・lo > hi は E2087 (`type_eq.rs` の `lit_pat`)。整数・範囲型以外への範囲のパターンは E2023。
- KIR: `PLit` の Lit に `range` (下端・上端・接尾辞) を足し、`lo <= v && v <= hi` の比較 2 つと `Bool And` に下ろす (`kir_lower_enum.rs` の `pat_test`、`kir_lower_agg.rs` の `pat`)。範囲型の値への整数・範囲のパターンは `Op::Field` で中の整数を取って同じ下ろしに回す。木走査 (`interp.rs`) も同じ意味。VM とネイティブの結果は `ksn test --both` で一致を確かめた。

## 証明器 (arith_proof.rs)・検算器 (kverify/arith.rs、K12) との関係

**入れていない**。設計 2.3 の「取り出した値の区間を範囲から取る (証拠 E1 に足す)」は、証明器が `.get()` の戻り値 `[lo, hi]` を事実として使うことを意味する。検算器 K12 はその事実を KIR だけから確かめ直す必要があるが、今の KIR には範囲型が残らない (中の整数 1 欄の構造体に下りる。`try_from_<基>` の本体の比較は関数単位の検算の対象外で、`.get()` の呼び先の事実を呼び出し側が使う道は K12 に無い)。K12 で確かめられない事実は前段で作らない (健全性を弱めない) ので、証明器は `.get()` を従来どおり基の型の全範囲として扱う。そのため `p.get() + 1u8` は範囲型 `Percent` でも `u8` の全範囲で証明され、範囲の恩恵はまだ無い (安全側)。

案 (取り込み側か段 D で決める): KIR の集成体の定義に `range: Option<(i128, i128)>` を持たせ (`AggDef` に 1 欄、`kir_lower_agg.rs` の集成体の登録で `Def.range` から写す)、`Op::Field` が範囲型の欄 `value` を読む所で kverify/arith.rs が「その値は [lo, hi]」を事実に足す。公理は増やさず、事実の出どころは「範囲型の値は `new` (リテラルの検査) と `try_from_<基>` (本体の比較) だけが作る」(上の 2 つ。KIR 側でも `Op::Agg` で範囲型を作る所は処理系が足した 2 関数の本体だけと、kverify が確かめる) になる。証明器側は `.get()` の呼び先 (`self.value` の読み) の区間をその範囲で切る 1 か所。検算器と証明器の両方の変更なので、この枝では入れない。

## 決めたこと (設計に照らして最小の形を選んだもの)

1. 戻り値は `Result<T, core.num.TryFromIntError>` (利用者の指示。設計 2.3 は `Option<T>` と書いていたが整数の `try_from_*` に合わせて `Result` にした。`E0042` の案内と同じ形)。
2. 範囲内のリテラルを作る道は区別型の `new` を使い回し、検査器 (規則 R) が引数をリテラルに限る (新しい構文を足さない)。リテラルの接尾辞付きの `-5i16` は字句が 1 つにまとめた形も `-` と整数の形も受ける。const 名・const 式は受けない (必要が出たら `const_eval` に繋ぐ)。
3. `try_from_<基>` は基の型 1 つだけ (他の整数型から直接は作らない。`u8.try_from_u32(x)` で `u8` に落としてから通す)。
4. 範囲のパターンは `PLit` の Lit の 1 種 (`range`) にした。`PRange` という新しい節点にすると `PLit` を数える十数か所に全部足す必要があるため。
5. lock: 範囲型の定義の全文 (`type t.Percent = u8 range 0..=100 pub`) が公開 API の署名として載る (区別型と同じ)。範囲の変化は署名の変化なので当面 E9061 (`lockapi.rs` の単体試験を足した。**関門の判定は変えていない**)。範囲が広がる・狭まる向きの区別 (呼び出し側の事実が壊れるか) は証明器が範囲を使い始める段と、段 D の契約と一緒に決める。
6. `.ksnr`: Rust に範囲型は無いので、整数 1 つのタプル構造体に属性 `#[range(lo, hi)]` を付けて運ぶ (`#[linear]` と同じ扱い。`.ksnr` では `#[range(0, 100)] pub struct Percent(u8);`)。逆変換 (`ksnr_rev.rs`) と順変換 (`ksnr.rs`) で往復し、範囲を付けた整数 1 つ以外のタプル構造体は E0070 (「`#[range]` は整数 1 つのタプル構造体だけ」)。`rustc` はこの属性を知らないので、`.ksnr` は Rust としては通らない (`#[linear]` と同じ)。
7. fmt: `lo..=hi` の `=` の後ろを詰める (`spacing.rs`。字句は `.` `.` `=`) と、`type` の見出しで `range` の直後の `-` を前置にする。パターンの `0..=49` は同じ詰め方で済む。
8. 新しい符号: E2086 (`new` の引数)・E2087 (範囲のパターンの端)。いずれも `explain.rs` に文面。E0063・E2021・E2052 の文面に範囲型・範囲のパターンを足した。

## 入れていないもの・残り

- 証明器・検算器の範囲の利用 (上の案)。
- const 名・const 式を `T.new(..)` に渡す (今は整数リテラルだけ)。
- 入れ子の範囲のパターン (`Some(0..=5)`) の網羅は従来のパターン行列のまま、リテラルと同じに不透明 (網羅とは数えない)。実行 (VM・ネイティブ) は動く。
- `u128` の整数の `match` は区間で数えない (`_` が要る)。`u128` 基の範囲型の上端は `i128::MAX` まで。
- FFI (`extern`)・bindgen は区別型と同じく範囲型を扱わない。
- 単位 (m と s) は扱わない。
- LSP: hover は範囲を含む定義の見出し (`type t.Pct = u8 range 0..=100 pub`)。補完は未対応。

## 各文書の文面 (日英)

### spec/language.md (3.1 の区別型の小節の続き。日本語)

> **範囲型。** 区別型の基の型と `pub` の間に閉区間 `range lo..=hi` を書くと範囲型になる (`type t.Percent = u8 range 0..=100 pub`)。端は接尾辞のない整数で、基の型に収まり lo <= hi。半開区間は無い。範囲型の値は、範囲内の整数リテラル `t.Percent.new(50u8)` (範囲外・変数・式は E2086) か、`t.Percent.try_from_u8(x)` (`Result<t.Percent, core.num.TryFromIntError>`。範囲外は `Err`) でだけ作れ、取り出しは `.get()`。区別型と同じく比較だけが書け、算術は `.get()` で基の型に戻してから行う。範囲型の値の `match` には整数リテラルと範囲のパターン `lo..=hi` (閉区間だけ) を書け、網羅は腕の区間の和が範囲を覆うかで数える (足りない区間は E2021、前の腕に含まれる腕は E2052、端が範囲の外・空は E2087)。整数の `match` にも範囲のパターンが書け、型の最小〜最大を同じに数える。

> **Range types.** Put a closed interval `range lo..=hi` between the base type and `pub` of a distinct type to get a range type (`type t.Percent = u8 range 0..=100 pub`). The bounds are integer literals without suffix, inside the base type, with lo <= hi; there is no half-open form. A range-type value can only be made by an integer literal inside the range, `t.Percent.new(50u8)` (a value outside the range, a variable or an expression is E2086), or by `t.Percent.try_from_u8(x)` (`Result<t.Percent, core.num.TryFromIntError>`, an `Err` when out of range); read it back with `.get()`. As with distinct types only comparisons are allowed; do arithmetic on the value returned by `.get()`. A `match` on a range-type value takes integer literals and range patterns `lo..=hi` (closed only); exhaustiveness is counted by whether the union of the arms' intervals covers the range (a missing interval is E2021, an arm inside earlier arms is E2052, a bound outside the range or an empty pattern is E2087). Range patterns also work in a `match` on an integer, counted over the type's minimum to maximum.

### spec/grammar の説明: `distinct_def` の `[ "range" , int_lit , "." , "." , "=" , int_lit ]` と `range_pat` を足した。

### docs/design/設計_証明の導入.md 2.3

- 「作り方は 2 通りだけ」の `try_from_u8 -> Option<t.Percent>` を `Result<t.Percent, core.num.TryFromIntError>` に直す (整数の `try_from_*` と同じ。利用者の指示)。
- 「入れた (`w/s6range`)」: 字面・`new` がリテラルだけ (E2086)・`try_from_<基>`・範囲のパターン `lo..=hi` と区間での網羅 (E2021・E2052・E2087)・lock は E9061。
- 「証明器が `.get()` の区間を範囲から取る」は未実装。上の案 (KIR の集成体の定義に範囲を写して K12 が `Op::Field` から事実を作る) を、段 D と一緒に決める項目として足す。

### docs/design/設計_改修計画.md

- C1: 範囲型を入れた (`w/s6range`)。範囲のパターンの区間の形は閉区間 `lo..=hi` だけ (利用者の決定)。範囲型の `match` の網羅は範囲で数える (利用者の決定)。
- 利用者が決めること: 「範囲のパターンの区間の形」は決定済み。

### CHANGELOG.md (実装計画の番号は取り込み側で付ける)

> 範囲型 `type t.Percent = u8 range 0..=100 pub` を入れた (改修計画 C1 の段 6)。区別型の基の型と `pub` の間に閉区間を書く。値は範囲内の整数リテラル `T.new(50u8)` (範囲外・変数・式は E2086) か `T.try_from_<基>(x)` (範囲外は `Err`) でだけ作り、取り出しは `.get()`。範囲のパターン `lo..=hi` (閉区間) を整数と範囲型の `match` に足し、網羅は腕の区間の和で数える (E2021・E2052・E2087)。lock では範囲の変化は署名の変化 (E9061)。`.ksnr` は `#[range(lo, hi)]` を付けた整数 1 つのタプル構造体に写る。証明器は範囲型の `.get()` の区間をまだ使わない (検算器 K12 で確かめられない事実は作らない)。

### docs/known-limitations.md / ALPHA.md (日英)

- 範囲型の `new` は整数リテラルだけ (const 名・式は `try_from_<基>` を通す)。
- 範囲型の値の算術の証明は基の型の全範囲で行う (範囲を使う証明は未実装)。
- 入れ子の範囲のパターンの網羅は数えない (`_` が要る)。`u128` の `match` も。
- `u128` 基の範囲型の上端は `i128::MAX` まで。

### チートシート.md

- `done * 100u32 / total` のような割合は `t.Percent.try_from_u32(..)` を通し、受け側で `match` する形を 1 例。

## 通した試験

- 新しい `range_type` (5 件: リテラル・try_from・VM とネイティブの一致、範囲外・変数・欄の偽造、半開区間などの見出し、網羅・到達不能・端の誤り) と、`unsound` の反例 4 本 (範囲外の `new`・変数の `new`・網羅の漏れ・欄の偽造)。`ksnr_translate` に 1 件、`lsp` に 1 件、`lockapi` の単体に範囲の変化 (E9061) を足した。
- `par_test --profile dev-fast --jobs 4`: `check_diag` (343 通過・失敗 2 は枝の前から: `stdlib_bodies_have_no_diagnostics`・`stdlib_injected_type_error_is_reported`)、`check_borrow`・`fmt_fix`・`distinct_type`・`ksnr_translate`・`lsp`・`range_type` は全通過。`--tier fast`: 1488 通過・1 失敗 (`ui_parity` は `ui/kasane/layout` の lock の hash 不一致 E9022 で、枝の前から。この枝は ui/ を触っていない)。
- `spec/tools/check_all.py`: 例 (ok 1・fail 3) は通る。失敗 (stdlib/core/prim.sig の長い行・alloc/collections.ksn の並び・xref) は枝の前から。`tests/doc_examples.py`: 失敗 0。`tests/ksnr_roundtrip.py --strict`: 新しい `range.ksn` は一致。strict は、この枝が触っていない古い .ksnr 3 本 (selfhost/emit/src/emit/func・util と spec/stdlib/core/hash) で終了コード 1 になる。`cargo check --release --no-default-features --bins` は通る。
- `ksn test --engine=tree` と `--both` で範囲型の `match` の結果が一致。
