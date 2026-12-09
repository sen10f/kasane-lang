写し済み (w/docs6)

# w-b3: 揺れの台帳と KIR の hash の一覧 (段 3 B3)

## 「揺れ」の意味
設計_改修計画 B3 の本文 (「まだ誰も挙げていない 2 つの形が黙って通り続け」「`o.map(f)` と `match o {...}`、fold と for」) のとおり、試験の flaky ではなく書き方の揺れ (同じ意味で複数の書き方が受理されること)。

## 作ったもの
- `tests/oneway_ledger.py`: `git ls-files '*.ksn'` のうち受理されるコーパス (stage0/tests/data/unsound/ ほか誤りの見本を除く) を、コメント・文字列を除いた行の正規表現で数える。組 (同じ意味の形の集まり) ごとに非正規の側の件数を `tests/oneway_ledger.json` と照らし、増えたか台帳に無い組があれば終了コード 1 (fold_floor.json と同じく減る向きにしか変えない)。`--table` で B4 用の表、`--update [--add]` で台帳を下げる (新しい組の追加は --add)、`--kir-hash [--strict]` で補助の網。
- `tests/oneway_ledger.json`: 初期値 (下の表の非正規の側)。
- `tests/run_tests.py` に 10d2 の 1 ステップ (fold_floor の次)。`--kir-hash` は ksn のビルドが要るので run_tests には入れていない (情報のみ。`--strict` で落とせる)。

## 件数の表 (2026-12-08、dev 80507c12 時点)
| 組 | 非正規の側 (台帳の対象) | 正規の側 (参考) | 非正規の内訳 |
|---|---:|---:|---|
| `opt_map` Option/Result の map・and_then と match・if let | 6 | 2858 | examples 1, spec 1, tests-other 4 |
| `opt_unwrap_or` unwrap_or と match | 60 | 2749 | stdlib 10, bench 5, apps 3, ui 6, selfhost 17, examples 4, spec 1, tests-ok 8, tests-other 6 |
| `opt_ok_or` ok_or・map_err (? と組む形。残す案) | 62 | 3995 | apps 17, examples 8, tests-ok 1, tests-other 36 |
| `opt_ok` Result.ok() | 26 | 0 | tests-ok 20, tests-other 6 |
| `opt_is` is_some・is_none・is_ok・is_err (is Some(_) との重なり) | 9 | 75 | stdlib 1, examples 4, spec 1, tests-ok 2, tests-other 1 |
| `opt_unwrap` unwrap・expect (panics may) | 92 | 0 | bench 1, apps 1, examples 13, spec 2, tests-ok 6, tests-other 69 |
| `iter_map_filter` iter の map・filter・enumerate・take と for | 3 | 606 | examples 2, spec 1 |
| `iter_fold_count` iter の fold・count と for の積み上げ | 3 | 606 | bench 1, examples 2 |
| `let_underscore_name` `let _名前 = e` ( `let _ = e` との重なり) | 63 | 2186 | bench 3, ui 1, selfhost 38, examples 4, spec 2, tests-ok 4, tests-other 11 |
| `let_underscore_try` `let _名前 = e?` (? の結果の捨て方) | 29 | 0 | bench 3, selfhost 25, tests-other 1 |
| `deprecated_api` 廃止予定の API (todo・sort_unstable・then_some。B4 で消す時期を決める) | 5 | 0 | tests-other 5 |
| `while_counter` 数え上げの while (for と重なる) | 343 | 606 | stdlib 42, bench 37, apps 49, ui 45, selfhost 74, examples 18, spec 1, tests-ok 1, tests-other 69, other 7 |

注: 型を見ない目安。`.map(` は Option・Result 共通、正規の側の `match` は全 match の数 (Some/Ok の腕に限らない) で参考値。`let _名前` は全コーパス (unsound 含む) で 114、受理されるコーパスで 63 (stage3-audit の 154 とは数え方が違う)。

## B4 への要点
- iter の連鎖は受理コーパスにほぼ無い (map・filter・enumerate・take 3、fold・count 3、全て examples/bench/spec)。iter の map・filter を残すかは、件数上は消しても影響が小さい。
- Option/Result の `.map`・`.and_then` は 6、`unwrap_or` は 60、`ok_or`・`map_err` は 62 (examples/apps が主。`?` と組む形で残す案と整合)。コンビネータの実質の山は unwrap_or と ok_or・map_err。
- `let _名前`: 63 (selfhost 38 が大半)。うち `= e?` 形が 29 (selfhost 25)。`core.mem.drop(` への寄せは selfhost の機械的な直しで済む規模。
- 廃止 API (todo・sort_unstable・then_some) は受理コーパスで stage0/tests に 5 件だけ (拒否の確認用の試験と思われる。要確認)。実コーパスでは 0 で、消す時期はいつでも可。
- `unwrap`・`expect` 92、`.ok()` 26 は B4 の対象外だが重なりとして計上。
- 数え上げ `while` 343 (for への寄せの規模感。B4 の外だが同じ表にある)。
- 展開の前後の行数と fix・写しが直せなかった件数は、この道具では測っていない (B4 の「測ってから決める」の残り)。

## KIR hash の一覧
`ksn check` の `KSN_DUMP_KIR=1` の stderr (cli.rs:7100・kir_lower.rs:3203 の隠し出力) から、origin の付かない利用者の関数について header の名前・key を消した本体の sha256 を取り、同じ hash の組を出す。examples・apps・ui/kasane・selfhost で 40 組 (大半は selfhost の別モジュールの同形の補助関数。署名の ret・uses・panics は残す)。「ソースの形の違い」までは機械で判定せず、hash が同じで名前が違う組を出すだけ (人が見る)。stage0/src は触っていない。

## 各文書に書く文面 (取り込み側へ)
- 設計_改修計画 B3 の「案と推奨」の後ろ: 「初版は rephrase.rs の変換ではなく、コーパスの形を数える `tests/oneway_ledger.py` と台帳 `tests/oneway_ledger.json` で入れた (件数が増えると run_tests.py が落ちる)。変換を当てて check を通るものを載せる rephrase.rs のモード (コンビネータ↔match、fold↔for、? ↔match、腕のブロック化、構造体パターン↔欄の読み出し) は残り。」
- stage3-audit.md の B3 の行: 「一部 (形の件数の台帳と run_tests の照合、KIR hash の一覧。rephrase.rs の変換での台帳は未)」。
- CHANGELOG: 「B3: 書き方の揺れの台帳 tests/oneway_ledger.py を追加 (組ごとの非正規の側の件数が台帳より増えると run_tests.py が失敗。KIR の hash の一覧 --kir-hash つき)。」

## 残り
- rephrase.rs に「1 本化の台帳」モード (変換を当てて fmt 後に元と違うのに check を通るものを `data/oneway_known.txt` へ。B1 の自由/禁止の分類が前提)。
- 台帳を組の追加で広げる (E2073 の拡張、メソッドを値として渡す形)。B4 の正規形の決定後、正規形でない側の組は 0 を目標にして誤りへ切り替える。
- stage0 は未変更なので cargo check は不要。
