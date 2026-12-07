# notes-ksnr: `.ksnr` 入力言語 手順 1 (写しの核・種類 1・種類 2) の記録

親が CHANGELOG (実装計画の番号の新しい順) と設計書へ移す内容。

## CHANGELOG 案

段 3 の `.ksnr` 入力言語の手順 1 の核を、新しいモジュール `stage0/src/ksnr.rs` として入れた。`syn` 2 (`full`・`parsing`・`printing`・`clone-impls`・`derive`) と `proc-macro2` (`span-locations`) を本体の直接の依存に足し (オフラインの registry にある版。`--no-default-features` でも通る)、`.ksnr` (Rust の部分集合) を「生の正規形」(`uses`・`panics`・整数の接尾辞を省いた内部だけの形) へ写す `ksnr::translate(src, module)` を作った。診断は `.ksnr` の行・列で出す。隠しの入口 `ksn ksnr-translate <file.ksnr> <module>` (cli.rs に 1 行) と、単体試験 13 本 (`stage0/src/ksnr/tests.rs`)・通し試験 `stage0/tests/ksnr_translate.rs` (写した結果を `ksn fix` → `check` → `run` → `fmt --check` に通す。入力は `stage0/tests/data/ksnr/basic.ksnr`) を足した。既存の `rustisms.rs`・`surface_fix.rs` は移し終えていないので消していない。

- 種類 1 (表面): FQN と `end`・`;` と腕の `,` を消す・1 行ブロックの展開・`::` → `.`・`impl T { fn m(&self) }` → `fn m.T.m(self: &m.T)`・`impl Tr for T` → impl 行 + `impls`・トレイト・`#[derive]`・`#[repr(C)]`・`#[linear]`・`#[stack(N)]`・`x += y` → `x = x + y` (左辺が名前と欄の連鎖のときだけ)・`matches!`・`.is_some()` 等 → `is`・`while let` → `loop` + `match`・構造体リテラルの省略形・or パターンの腕の複製・`where` の引き上げ・`-> ()` の補い・`let else` → `match`・`use crate::..` → `import`・`assert_eq!`・`assert!`・`panic!("固定")`・`todo!`・`unreachable!`。`#[panics]`・`#[uses]` の上限は生の正規形に書かず `Translation.bounds` (横の表) に持つ。
- 種類 2 (型が字面から分かる範囲): `for x in a..b` → `core.iter.range(a, b)`・`for x in &v` → `v.iter()`・広げる `as` → `u64.from_u32(x)` (元の型が引数・注釈つき `let`・接尾辞つきリテラルから分かるときだけ)。接尾辞・uses・panics は書かず、後ろの段 (現状は既存の `ksn fix` の E2028・E4020・E4025) が埋める。
- 新しい符号 (explain.rs には未登録。配線の段で登録する): E0070 (部分集合の外・一覧に無い属性とマクロ・型の別名・シャドーイング・ガード・`unsafe {}`・syn の構文エラーなど)、E0072 (意味の選択: `<<`・`>>`・狭める `as`・`println!` 等・呼び出しや添字を含む左辺の複合代入。主案つき)、E0073 (型が字面から決まらず推論の段へ回す: 元の型が分からない `as`・引数の `mut`・パターンの `mut`・fn ポインタ型・閉包)。E3060・E0065 は既存の符号をそのまま使う。

## 未了 (次の手順・次の人へ)

- 閉包 (型と capture を型検査で求める。設計 6.2 の 3・内部向けの読み方が要る)、ソースマップ (手順 2)、`//` コメントの保存 (`///`・`//!` は検査だけして `.ksn` には書かない。E0059)、`extern` ブロック、`unsafe { }` (`safety!` の対応)、種類 3 の対応表、逆変換 (手順 4)。
- 型が要る種類 2 (`T::m(&x)` → `x.m()`・`Some(mut v)`・引数の `mut`・`Result` を捨てる文・整数の既定幅) は意味の段 (型検査) の仕事で、ここでは E0073 で止めるか既存の `ksn fix` に任せている。
- 診断は syn の仕様で最初の構文エラーの 1 件だけ (項目ごとの回復は未実装)。
- 同じトレイトの複数メソッドは impl 行を各 fn の前に繰り返して出す (`fn_group = [impl_line] fn_def`)。複数メソッドの impl の通し試験はまだ無い。
- ファイルの場所からのモジュール名の決定 (`src/demo/shape.ksnr` → `demo.shape`)・`mod x;` の存在確認は未実装 (module を引数で受けるだけ)。
- `rustisms.rs`・`surface_fix.rs` の書き換えは、移し終えて全コーパスの往復試験が通るまで消さない (手順 1 の「移してから消す」の後半)。
- `Cargo.lock`: `syn` 2.0.117 と `proc-macro2`・`quote` の版 (1.0.106・1.0.45) が足された (serde_derive 用の syn 3 の項は据え置き)。
- レビュー指摘 5 件の根本修正: (1) `use std::..`・外部クレートの `use` を黙って落とさず、std の名前は imports に入れず STD_TYPES で FQN に写し (表に無い std 名・外部クレートは E0070)、`use self::..` を import に写す。(2) impl の総称引数を fn の総称引数の前に足し、FQN の持ち主から型引数を外す (`fn t.Stack.len[T: ..](self: &t.Stack<T>)`)。(3) 局所 (引数・let) が同名の fn・const に当たる時は局所を指し、`let` の初期化式は束縛を足す前の幕で写す。(4) `.is_some()` 等・`matches!` の `is` 形は単項・二項 (`&&`・`||` 以外)・受け手・欄・添字・`?` の位置で括弧で囲み、`matches!` の左辺も弱い式は括弧で囲む。(5) `#[cfg(..)]` は `#[cfg(test)] mod tests` だけ受け、他の cfg は E0070。`mod tests` の補助 fn は通常の fn に写し、試験 fn の `#[should_panic]`・`#[ignore]` などと const の未知の属性は E0070 で拒む。
