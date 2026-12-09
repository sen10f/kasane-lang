写し済み (w/docs6)

# w/s4c1: 区別型 (C1・決定 28)

枝 `w/s4c1` (起点 dev の f7c08a91)。範囲型は入れていない (段 6)。CHANGELOG・設計書は未更新 (このメモを取り込み側が写す)。

## 何を入れたか

字面: `type app.NodeId = usize pub` (1 行・`end` なし・`pub` は省略可)。基の型は整数 12 型 (`i8`〜`i128`・`isize`・`u8`〜`u128`・`usize`) だけ。

規則:

- 元の型とは別の型。暗黙の変換なし (`a: NodeId` に `5usize`、`usize` の戻り値に `a` はどちらも既存の E2020)。
- 作るのは `app.NodeId.new(v)`、取り出しは `a.get()` の 1 通り (どちらも処理系が足す。`pub` なら `pub`)。
- 使える演算は同じ区別型どうしの比較だけ (`==` `!=` `<` `<=` `>` `>=`)。足し算などは `a.get()` を取り出してから。違う区別型どうしの比較は E2024、区別型の `+` は E2020 (既存の診断がそのまま出る)。
- 欄 `value` は同じモジュールからも書けない (`t.NodeId { value: .. }`・`a.value` は E1122。文面は区別型用)。`new`・`get` だけが触れる。
- 暗黙の derive: `Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash` (基が整数だけなので全部成り立つ)。
- 基の型が整数以外・`derive` などの属性・総称 (`type X[T] = ..`) は E0063 (文面を区別型の案内に改めた。`type X = f64` など別名にしか見えない形)。

## 実装の形 (なぜこの形か)

区別型は「欄 `value: T` が 1 つの構造体 + 行 0 の `new`・`get`」として Program の中で扱う。検査・単相化・借用・効果・KIR の下ろしを新しく書かずに済み、`Copy` の整数 1 欄の集成体として VM・LLVM が既存の経路で動く (最小の差分、ponytail の「再利用」)。

- `defs.rs::is_distinct_header`: 見出しが `type <名前> =` なら 1 行の定義 (scan が `end` を探さない)。grammar.rs・lint.rs・surface_fix.rs (ensure_end)・spec/tools の ebnfcheck.py・ksnlint.py も同じ判定を使う。
- `program.rs`: `Def.distinct`。構文解析で欄・derive を作る。`new`・`get` は `Program::add_def` が `distinct_fns` で足す (行 0 の定義。fmt・refs・doc・lsp の記号は読み飛ばす既存の行 0 の約束)。ソースの `Source.defs` には入れない (fmt・fix が重複して書かないため)。利用者・依存の定義の番号 (`user`・`dep_idx`) には `Program::synthetic_since` で足す (cli.rs・main.rs の 3 か所)。
- `kir_lower.rs` (下ろしの入口の最小の変更): 比較の両辺が区別型の集成体なら、中の整数の `Op::Field` を取って整数どうしの `Cmp` にする (構造体の `<` は集成体に無く、`==` は `eq_by_call` を避けて 1 命令にした)。VM と LLVM の結果は `ksn test --both` で一致。
- `check.rs`: 欄の可視性の検査で、区別型は同じモジュールでも行 0 以外の書き手を E1122 にする。
- `stdcache.rs`: `Def.distinct` を直列化に足した (標準ライブラリには区別型は無い)。
- `lockapi.rs` は変更なし。区別型の定義の 1 行 (`type app.NodeId = usize pub`) が公開 API の署名としてそのまま lock に載り、`new`・`get` の署名も `pub` なら載る。基の型を変えると署名が変わるので既存の関門 (E906x) が働く。関門の判定は触っていない。

## 文法 (範囲型への空け方)

`spec/grammar.ebnf`: `distinct_def = lead , "type" , fqn , "=" , distinct_base , [ "pub" ] , NL ;` と `distinct_base` (整数 12 型)。file の群 (`type_def | distinct_def | enum_def | trait_def`) と sig_item に足した。段 6 の範囲型は `distinct_base` と `[ "pub" ]` の間に `[ "range" , int_lit , ".." , "=" , int_lit ]` を足すだけ (字面 `type t.Percent = u8 range 0..=100 pub`)。`defs.rs::is_distinct_header` は `=` の有無だけを見るので範囲の部分が増えても変えなくてよい。構文解析 (`program.rs` の `type` の枝) は `= <基の型>` の後に `range` を受ける分岐を足し、`Def` に区間を持たせる (範囲型を入れる枝の仕事)。

## .ksnr

- 逆変換 (.ksn → .ksnr): `type X = T [pub]` を整数 1 つのタプル構造体 `[pub] struct X(T);` に写す (ksnr_rev.rs)。
- 順変換 (.ksnr → .ksn): 総称・属性 (derive など) の無い、整数 1 つのタプル構造体 `struct X(T);` を `type app.X = T [pub]` に写す (ksnr.rs)。`.0` の直接の使い方・`impl X { fn new .. }` の手書きは写さない (`new`・`get` は処理系が足し、手書きは重複になる。タプル構造体のその他の形は従来どおり E0070 で、整数 1 つなら区別型への案内を出す)。設計 9 章の「元の Rust の newtype」との完全な対応 (`.0` の読み書き、`impl` 内のメソッド) は未対応。
- Rust の型の別名 `type X = T;` は従来どおり E0063 (別名と区別型は意味が違い、機械で写すと意味が変わる)。

## 利用者の決定の反映

- 比較だけ許し、算術は許さない: derive の `PartialEq/PartialOrd` だけで足りた。足す演算を許す案 (加減算の derive) は入れていない。
- 作る関数の名前 `new`・取り出し `get`: 設計 (決定 28 / 証明の導入 2.3 の `.get()`) のとおり。`try_from_*` は範囲型 (段 6) のもの。
- derive との関係: 区別型に `derive [..]` は書かせず (書くと E0063)、既定で全部持つ。書き方が 1 通りで、基が整数だけなので省く理由が無い。

## 入れていないもの・残り

- 1 欄の構造体の包み (`struct X { v: usize }`) を区別型に直す `ksn fix`: 使い方 (`X { v: e }`・`x.v`・欄の書き換え) の全部を `new`・`get` に書き直す必要があり、型検査の結果に依る (型の推論が要る)。この枝では入れず、案内だけ (.ksnr のタプル構造体の E0070 の文面)。改修計画 C1 の「fix が区別型に直す (2 通りにしない)」は残りの項目。入れるなら `ksn fix --weaken` のような別の段階にする案を推す (今の構造体を勝手に区別型に変えると、欄への直接アクセスのある既存コード (apps・selfhost・ui) が壊れる)。
- bindgen (`bindgen*.rs`): 変更なし。C の `typedef uint32_t X_id;` は今どおり基の型に展開し、区別型にはしない。FFI の境界は素の整数のまま (区別型は `extern` の引数・戻り値に使えるかを決めていない。構造体の `layout c` を持たないので現状は使えない)。C の型を区別型に写す案は必要が出てから決める。
- LSP: hover は定義の見出しの行 (`type app.NodeId = usize pub`) が出る (`new`・`get` の呼び出しの上でも型の定義に飛ぶ・hover する)。記号の一覧には出ない。補完は未対応。
- 範囲型 (段 6) との接続: 上の「文法」。`new` が基の型のまま (総称でも検査でもない) ことが範囲型では `try_from_*` に変わる点は、範囲型の枝で決める。
- `Hash`・`Debug` の出力: `Debug` は構造体の既定 (`NodeId { value: 3 }`) のまま。区別型専用の見せ方 (`NodeId(3)`) にするかは未決定。
- `HashMap` のキーにした区別型 (`Hash` 派生) は、他の派生 `Hash` の構造体と同じく KIR に下ろせず木走査 (バンドル) に退避する (W9040。意味は同じ)。派生 `Hash` の下ろしは別の仕事。
- 単位 (m と s の掛け算) は扱わない (利用者の決定: 比較だけ)。

## 各文書の文面 (日英)

### spec/language.md (3.1 定義の形に新しい小節。日本語)

> **区別型。** `type app.NodeId = usize pub` は、`usize` と同じ表現で、`usize` とは別の型を作る (区別型)。1 行で `end` を持たず、`= ` の後ろの基の型は整数 12 型のどれかで、後ろに書けるのは `pub` だけ。元の型との暗黙の変換は無い。値は `app.NodeId.new(v)` で作り、`.get()` で基の型の値を取り出す。同じ区別型どうしの比較 (`==` `!=` `<` `<=` `>` `>=`) だけが書け、算術は `.get()` で取り出してから行う。区別型は `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`PartialOrd`・`Ord`・`Hash` を持つ。欄は同じモジュールからも書けない (E1122)。型の別名は無い (`type X = f64` などは E0063)。

(英語: spec 英語版・docs/en 用)

> **Distinct types.** `type app.NodeId = usize pub` declares a type that has the same representation as `usize` but is a different type. It is one line with no `end`; the base type after `=` is one of the 12 integer types, and only `pub` may follow. There is no implicit conversion to or from the base type. Make a value with `app.NodeId.new(v)` and read it back with `.get()`. Only comparisons between the same distinct type (`==`, `!=`, `<`, `<=`, `>`, `>=`) are allowed; do arithmetic on the value returned by `.get()`. A distinct type has `Debug`, `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`, `Ord` and `Hash`. Its field cannot be written even inside the same module (E1122). There are no type aliases (`type X = f64` is E0063).

### 文法の節 (spec/language.md の文法の説明があれば): `distinct_def` を type_def の隣に足す。

### docs/design/設計_改修計画.md

- C1 の「現状」: 区別型を入れた (`w/s4c1`)。「区別型どうしの比較と許す演算」: 比較だけ (利用者の決定)。1 欄の構造体の包みを直す fix は未実装 (上の「入れていないもの」)。
- 決定 28: 入れる・比較だけ許す・加減算は `.get()` 経由、で確定。
- 設計_書き方の想定例.md 641 行目の `type kinds.NodeId = usize pub` の備考「今は型の別名として E0063 で拒まれる」を「区別型 (入れた)」に直す。
- 設計_入力言語と拡張子.md 98 行目の「型の別名 (`type X = ..`) → E0063 → 展開して書く」に「整数の区別型は `struct X(T);`」を足す。
- 設計_証明の導入.md 2.3: 字面は区別型 (range なし) と範囲型 (range あり) が 1 つの文法 (`distinct_def`) の枠に乗ることを注記。

### CHANGELOG.md (実装計画の番号は取り込み側で付ける)

> 区別型 `type app.NodeId = usize pub` を入れた (改修計画 C1・決定 28)。整数 12 型を基に、元の型と暗黙に変換されない別の型を 1 行で宣言する。作るのは `app.NodeId.new(v)`、取り出しは `.get()`、同じ区別型どうしの比較だけが書け、算術は取り出してから。KIR は中の整数の比較に下ろす (VM・LLVM で一致)。E0063 の文面を区別型の形に改め、整数 1 つのタプル構造体を `.ksnr` から区別型に写す。範囲型 (段 6) の字面を受けられる文法の枠にした。

### docs/known-limitations.md / ALPHA.md (日英)

- 区別型の基の型は整数 12 型だけ (浮動小数・`bool`・`char`・構造体は不可)。
- 1 欄の構造体の包みを区別型に直す fix は未実装。
- FFI (`extern`)・`bindgen` では区別型を使わない。
- 区別型は `Debug` の出力が `NodeId { value: 3 }` になる。

### チートシート.md

- `Vec<usize>` の添字に区別型を使う書き方 (`type app.NodeId = usize pub` を定義し、`NodeId.new(i)` / `.get()`) を 1 例足す。

## 通した試験

- `tests/par_test.py --profile dev-fast --jobs 4` で `check_diag` (342 通過。2 件は枝の前からの失敗: `stdlib_bodies_have_no_diagnostics` = spec/stdlib/alloc/collections.ksn の並び順、`stdlib_injected_type_error_is_reported` = `spec/stdlib/std/log.ksnh` が無い)、`fmt_fix`、`ksnr_translate`、`lsp`、新しい `distinct_type` (4 件)。
- `spec/tools/check_all.py`: 区別型の例 (ok 1・fail 2) は通る。残る失敗 (stdlib/core/prim.sig の長い行・並び、collections.ksn の並び) は枝の前から。
