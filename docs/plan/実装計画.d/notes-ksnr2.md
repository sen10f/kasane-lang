# notes-ksnr2: `.ksnr` 手順 2 (ソースマップの核) と手順 1 の残りの記録

親が CHANGELOG (実装計画の番号の新しい順) と設計書へ移す内容。

## CHANGELOG 案

`.ksnr` の写し (`stage0/src/ksnr.rs`) に、設計 6.2 のソースマップの 1 段目 (`.ksnr` ⇔ 生の正規形) の行単位の核を足した。`Translation.map` が生の正規形の各行 → `.ksnr` の (行, 列) を持ち、`Translation::ksnr_pos(生の行)` で引ける。文・項目 (fn・struct・enum・trait・const・impl のメソッド・試験 fn)・match の腕の頭に位置の印を付けて写し、最後に印を取り除いて表にする (印の無い行 = 閉じの `}`・`end` などは直前の印を引き継ぐ)。隠しの入口 `ksn ksnr-translate <file.ksnr> <module> --map` が `map 生の行 行:列` を標準エラーへ出し、生の正規形の診断の行 (`ksn check` の出力) を `.ksnr` の行へ戻せる。

手順 1 の残り: (1) 同じトレイトの複数メソッドの impl が、impl 行を各 fn の前に繰り返して E1114 (duplicate impl) になる不具合を直した (impl 行は 1 つの impl につき最初の fn の前に 1 回だけ。2 本目以降は `impls` だけ)。通し試験 `basic.ksnr` に 2 メソッドのトレイトを足して `fix`→`check`→`run`→`fmt --check` を通した。(2) `explain.rs` に E0070・E0072・E0073 を登録した。(3) トレイト impl のメソッド名の確認: spec/stdlib の `.sig` は `fn core.iter.Range.next[..](self: ..) .. impls core.iter.Iterator<..>` の形、つまり `モジュール.型.メソッド` + `impls トレイト` で、`Trait.Type.method` の形ではない。写しの出力 (`fn m.T.m(self: &m.T) .. impls m.Tr`) は既にこの形なので変更なし。同じ型が 2 つのトレイトで同名のメソッドを持つと FQN が衝突するが、これは正規形そのものの制限で、写しでは扱わない。

## 範囲を絞った点

- 設計 6.2 の 1 段目のうち行単位だけ。トークン単位の対応 (1 行が複数行に広がる箇所の列の精密化)・2 段目 (生の正規形 ⇔ `.ksn`。`ksn fix`・`ksn fmt` が行を組み替えるので位置ではなくトークン列で作る) は未着手。いま `--map` が戻せるのは `ksn fix` 前の生の正規形の行まで。
- `.ksnr` を `check`・`run` の入口に繋ぐ件は繋いでいない。設計 6.5 は「`.ksnr` があり `.ksn` が無いとき `check`・`run`・`test` は写して進む」だが、これは意味の段 (uses・panics・接尾辞の推論、閉包の型と capture) と書き出し・照合 (6.2 の 3〜6) が先に要る。手順 2 の核だけで繋ぐと推論の無い生の正規形を検査にかけることになるので止めた。
- 診断・LSP・デバッガへの配線 (`Diag{file,line,col}` の `.ksnr` 化、`ksn_line` 欄、`Def.line` の書き換え、lexer を自前で呼ぶ検査の洗い出し) は未着手。
- `//` コメントの保存・閉包・種類 3 の対応表・逆変換は notes-ksnr.md の未了のまま。

## 試験

- `stage0/src/ksnr/tests.rs`: `source_map_points_at_ksnr_lines`・`multi_method_trait_impl_has_one_impl_line` を追加 (単体 20 本)。
- `stage0/tests/ksnr_translate.rs`: `check_diagnostic_lines_map_back_to_ksnr` を追加 (`--map` で診断の行を戻す)。`basic.ksnr` は複数メソッドの impl を含む。
