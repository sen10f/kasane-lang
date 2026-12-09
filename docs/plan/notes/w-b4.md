写し済み (w/docs6)

# w/b4: 書き方の正規形 (B4)

CHANGELOG・設計書は取り込み側が書く。この文書は「何をなぜ」・各文書の文言案・書き換えの件数・lock への影響。

## 決定 (利用者)

1. Option/Result のコンビネータ (`map`・`and_then`・`unwrap_or`・`ok_or`・`map_err`) と core.iter の `map`・`filter`・`enumerate`・`take`・`fold`・`count` を利用者のコードで禁止する。書き方は `match` / `if let` / `for`。`unwrap`・`expect`・`is_some` 系・`Result.ok()` は対象外。
2. 捨てる束縛は `let _ = e` の 1 通り。`let _名前 = e` を禁止する。

## 新しい診断

| 符号 | 内容 | ksn fix |
|---|---|---|
| E2076 | Option/Result のコンビネータ (map・and_then・unwrap_or・ok_or・map_err) | 受け手と引数が 1 行の unwrap_or・ok_or・map_err (`?` つきは `return Err(..)` の腕)・関数名を渡す map・and_then を match に直す。`*r.get(i).unwrap_or(&d)` は `Some(v) => *v / None => d`。引数が閉包・複数行・捨てる値の破棄が目に見える型 (メッセージに `(manual`) は直さない |
| E2077 | core.iter の map・filter・enumerate・take・fold・count | 直さない (for への書き換えは形が多い。メッセージに for の例) |
| E2078 | `let _名前 = e` (破棄が目に見える型・線形かもしれない型は対象外) | `let _ = e` |

- E2041 は `let _ = 場所` (Path・Field・Index・`*`) だけに狭めた。メッセージは core.mem.drop を案内。
- E4004 の案内 (`e4004_one_way`) の Result の例を match に変えた。
- D3 の fix の行 147・149 (と書き換え規則) は消した (d3_table の 11 → 9 行)。
- 隠しの切り替え `KSN_ALLOW_B4=1` (試験用): 標準ライブラリに残したコンビネータ・アダプタ自身の検査・下ろしの試験で E2076・E2077 を出さない。`0` なら出す。利用者向けではない。

## 標準ライブラリ

- `.sig`・`.ksn`・`.ksnr` の定義は残した (E2063 `then_some` と同じ扱い)。理由: 下ろし (KIR・VM・LLVM) と検査の試験がこれらの定義を使う。消すと下ろしの層まで巻き込む。利用者のコードからは診断で使えなくした。
- 標準ライブラリの本体 (spec/stdlib の fmt・slice・json ほか) はコンビネータ無しに書き換えた (`stdlib_bodies_have_no_diagnostics` が通る)。
- 後続案: 使われなくなった定義を消すのは別の項目 (下ろしの試験を for・match に移してから)。

## 書き換えの件数 (台帳 tests/oneway_ledger.json)

opt_map・opt_unwrap_or・opt_ok_or・iter_map_filter・iter_fold_count・let_underscore_name・let_underscore_try を 0 に下げた。`--update` で台帳を書いた。誤りの見本 (stage0/tests/data/diag の E2076・E2077・E2078・E3003b と b4_banned/) は数えない。

書き換えの手順: `ksn fix` (`KSN_FIX_ONLY=E2076,E2078,E2041`) をパッケージごとに、単体の `.ksn` は一時パッケージで。直せない形は手で match・for に書いた。.ksnr は `tests/ksnr_roundtrip.py --write` で作り直した (人のコメントが消えたもの 2 か所は手で戻した)。

## 試験の扱い

- コンビネータ・アダプタの下ろしの試験 (kir_native_gaps3/4/5・kir_m4_lowering・threads・check_diag の一部) は `KSN_ALLOW_B4=1` を試験の先頭で立てる。
- Drop の記録を eager 評価に頼る試験 (option_map_unwrap_or) は stage0/tests/data/b4_banned/ に移した。
- `fix_does_not_narrow_may_over_an_undetermined_call` ほかは E4035 の入力に `core.iter.map` が要るので `KSN_ALLOW_B4=1`。
- 新しい診断の見本: stage0/tests/data/diag/E2076・E2077・E2078.ksn。

## 文書の文言案 (取り込み側が書く)

- spec/language.md (書き方は 1 通りの節): 「Option/Result の変換は `match` / `if let` で書く。`map`・`and_then`・`unwrap_or`・`ok_or`・`map_err` は E2076。反復は `for` で書く。core.iter の `map`・`filter`・`enumerate`・`take`・`fold`・`count` は E2077。捨てる束縛は `let _ = e` だけ (`let _名前 = e` は E2078)。」
- チートシート・docs/tutorial.md・docs/en/*: コードブロックは書き換え済み (`tests/doc_examples.py` 0 失敗)。本文の「map・and_then が使える」旨の記述が残っていれば取り込み側で削る。
- 英語: "Option/Result are handled with `match` / `if let` (the combinators `map`, `and_then`, `unwrap_or`, `ok_or`, `map_err` are E2076); iteration is `for` (iterator adapters are E2077); a discarded binding is always `let _ = e` (`let _name = e` is E2078)."
- CHANGELOG: B4 の項 (実装計画の番号どおり)。docs/design/設計_書き方は1通り.md の B4 の項に決定を移す。docs/checker-rule-map.md に E2076・E2077・E2078 を足す。

## lock への影響 (kasane.lock は書き換えていない・ksn lock --accept は実行していない)

標準ライブラリの本体を書き換えたので stdlib の hash が変わる → 依存を持つ全パッケージで E9048 (`ksn lock --upgrade` で直る)。path 依存の中身を書き換えたパッケージ (ui の各部・examples/ui_demo・selfhost 内の依存) は E9022。公開関数の KIR が変わるもの (E9071) は、コンビネータを match・for に書き換えた公開関数:

- apps/todo (router・store・wire・config・http)、apps/notes (store)、apps/csvtool (cmd)、apps/shortener_https (store ほか)、apps/wiki (router)、examples/shortener (http・store・wire)、examples/demo・features・realtime・threads・ui_demo、selfhost/emit・lower の各段、ui/kasane/layout・tree
- 書き換えは「コンビネータ → match」「`let _名前` → `let _`」で、公開関数のうち KIR の hash が変わる組は `ksn lock --diff` で確かめて人が受け入れる。

## 既知の残り (B4 と無関係)

- `spec/stdlib/alloc/closure.sig` が 100 字超の行で `spec/tools/check_all.py` の parse・fmtsig が落ちる (w/s5clo の取り込みで入ったもの。この枝の変更ではない)。
- `tests/fmt_fix_diff.py` の新しい差: `unsound/sec_closure_return_borrowing`・`sec_closure_returned_spawn` (fix のあとで E2044 が増える。入力は alloc.closure.pack より前の古い形で、w/s5clo 側の差)。表 `tests/fmt_fix_diff_known.json` にはまだ無い。
- ui_parity ほかは lock の E9048 で落ちるのが期待どおり。
