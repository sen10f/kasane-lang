# w/bench2: E1 の門に判定能力を持たせる (2026-12-12)

外部レビューの指摘 (利用者が対応を決定): 26 題・1 回の pass@1 は nemotron で 7/26〜12/26 と振れ、標準誤差が約 9 ポイントで閾値 5 ポイントより大きい。診断を課題に合わせて直しながら同じ課題で測っている (過適合)。課題は gcd・fib 級で、inkling は天井 (95% 超)、nemotron は 27〜47%。LLM の測定は回していない (鍵も使っていない)。Rust 対照 (札 e1-0m) には触れていない。`bench/e1.csv` は書き換えていない。

## 1. 検定力の設計

### 閾値の定義 (探した所)

決定 9 (`docs/plan/実装計画.d/stage1bc-steps.md` 495 行): pass@1 が 5 ポイント以上下がる、または fix の後に残る診断が課題あたり 0.5 件以上増えたら、その規則は既定にしない。同 746 行に「別の日の LLM の測定どうしを 5 ポイントの閾値で比べない。判定は採点し直しで行う」とある (156 本の 1 回の標準誤差が約 4 ポイント)。つまり今の門は、LLM の測定を判定に使えないので、決定的な採点し直し (同じ答案を今の ksn で採点) で 5 ポイントを見ている。採点し直しは答案が固定なので規則の効き目は測れるが、答案の分布そのものが変わる効果 (診断の文面が書き直しを変える・文書を変える) は測れない。

### 今のデータから出せること

`bench/results/` は gitignore で、このチェックアウトに課題ごとの結果は無い。課題ごとの pass 率の差の分散は直接出せないので、`bench/e1.csv` の集計値 (同じ札・モデル・課題数の反復どうしの pass1 の分散) から、反復の揺れだけを見積もった。

- nemotron の同条件の反復 (e1b・e1-1a・e1-1b-all・e1-1b-c2・e1-1b-off など、採点し直しを除く、自由度 21) の pass1 の件数の分散から s_w = Σp(1-p)/課題数 = 0.086。二項 (p=0.4) なら 0.24 なので、課題の成否はかなり二極化している (通る課題は毎回通り、通らない課題は毎回通らない)。
- 1 回の測定の反復由来の標準偏差は約 5.8 ポイント (課題を固定したとき)。指摘の約 9〜10 ポイントは、課題の抽出も揺れに含めた二項の値 (√(0.4×0.6/26) = 9.6)。課題の組が違えば pass@1 は揺れる、という意味で、課題をまたぐ区間で判定する必要がある。
- 課題ごとの差の真のばらつき τ (課題 × 条件の交互作用) は、課題ごとの結果が無いので推定できない。想定の幅で表にした: 同じ言語で規則だけ変える比べ τ≈0.10、モデル・言語・文書が変わる比べ (Kasane と Rust) τ≈0.20〜0.30。`e1_ci.py diff` が測定の後にこの τ を見積もって出す。

### 式と数

対応のある差 (同じ課題で 2 条件) の平均の分散 = (τ² + 2·s_w/r) / N (N = 課題数、r = 1 課題あたりの反復)。margin 5 ポイント・片側 α=0.05・検出力 0.8 なら N = (1.645+0.842)² × 分散 / 0.05² = 6.18 × 分散 / 0.0025。

要る課題数 N (s_w=0.086):

| τ \ 反復 r | 1 | 3 | 5 | 10 | 20 | r→∞ |
|---|---|---|---|---|---|---|
| 0.00 (採点し直し並み) | 424 | 142 | 85 | 43 | 22 | 1 |
| 0.10 (同じ言語で規則だけ) | 449 | 166 | 110 | 68 | 46 | 25 |
| 0.20 | 523 | 241 | 184 | 142 | 121 | 99 |
| 0.30 (Kasane と Rust) | 647 | 364 | 308 | 265 | 244 | 223 |

課題数 N・反復 r から検出できる最小の差 MDE (ポイント、80% 検出力・片側 5%)。判定用は 75 題を前提にする (利用者の決定 2026-12-12。最初に足した 25 題は参考の行):

| N | τ=0.10 (r=5/10/20) | τ=0.20 | τ=0.30 |
|---|---|---|---|
| 25 (最初の判定用) | 10.5 / 8.2 / 6.8 | 13.6 / 11.9 / 11.0 | 17.5 / 16.3 / 15.6 |
| 50 | 7.4 / 5.8 / 4.8 | 9.6 / 8.4 / 7.8 | 12.4 / 11.5 / 11.0 |
| **75 (今の判定用)** | **6.0 / 4.7 / 3.9** | **7.8 / 6.9 / 6.3** | **10.1 / 9.4 / 9.0** |

### 結論と案 (75 題の前提)

1. 5 ポイントを LLM の測定で判定するのに要る課題数は、τ=0.10 で 反復 10 なら 約 68 題、反復 5 なら 約 110 題、反復 20 なら 約 46 題。75 題 × 反復 10 でちょうど届く (MDE 4.7)。反復 5 では届かない (MDE 6.0)。Kasane と Rust の比べ (τ 0.2〜0.3) は 反復 10 でも 142〜265 題が要り、75 題では MDE が 7〜9 ポイント。課題数が支配的で、反復を増やしても τ の項が残る (表の r→∞)。
2. そこで 5 ポイントの門は、同じ言語・同じ課題で規則だけ変える比べ (τ≈0.1) を 75 題 × 反復 10 で測れば LLM の測定でも判定できる。Kasane と Rust の比べは 5 ポイント差を判定できないので、点推定と区間 (`e1_ci.py ci`) を報告するだけにし、門にしない。判定は 3 つに分ける (`e1_ci.py diff`): 区間の上端が -5 より下なら悪化 (止める)、下端が -5 より上なら閾値内 (採る)、またぐなら判定不能。判定不能が出るのは正しい動作 (点推定の 7/26 vs 12/26 のような揺れで門を開閉しない)。
3. τ は課題ごとの結果が無く推定できていない。最初の測定の後に `diff` が出す τ̂ が 0.10 を大きく超えたら、反復 10 でも 75 題では足りない (τ=0.2 で MDE 6.9)。そのときは、決定的な採点し直し (答案を固定。τ=0 に当たる) を主にし、LLM の測定は大きな悪化の検出に使う。判定不能のときの既定 (採らない側に倒すか) は利用者が決める。
4. LLM の呼び出し量は 75 題 × 反復 10 × (1 + 修理 3) = 最大 3000 回 / 条件 / モデル (nemotron の今の 1 回 26 題 × 4 = 約 100 回の約 30 倍)。反復 5 に減らすと半分で、MDE は 6.0 ポイント。段階の案: まず反復 5 で τ̂ を見て、届かなければ反復を足す (`-r6`〜 を同じ札で足せば `e1_ci.py` は 1 群として読む)。Rust 対照も同じ 75 題で取れる (全題に `rust/` がある)。
5. inkling は天井 (95% 超) の見込みで、区間はほぼ幅が無く判別が効かない。判定用は中程度の難しさを狙ったが、実測は未 (LLM を回していない)。最初に回したとき、nemotron・inkling とも課題ごとの pass 率が 0 や 1 に張り付く課題が多ければ、その課題は区間に寄与しないので差し替える (`e1_ci.py` の `diff` の τ・s_w の出力で見る)。

## 2. 課題の分離 (tune / heldout)

- `bench/tasks/<id>/task.json` に `"split": "tune" | "heldout"` を足せる。印が無ければ `tune` (既に見ている 26 題と、付け忘れが判定用に紛れない向きに倒した)。ローダ (`bench/tasks.py`) は `split` キーを辞書に入れ、tune・heldout 以外の値は起動時に落とす。既存 26 題と opt_in の 9 題は印を書かずに tune (既定)。
- `run_bench.py --split heldout` で判定用 (opt_in でも回る)、`--split tune` で既定の 26 題 (opt_in 以外)。`--tasks` があればそちらが先。結果の JSON に `split` を残す。既定の分母は 26 題のまま (確認済み)。
- 集計 (`bench/e1_ci.py`) は split ごとに別の行を出し、`diff` の既定は heldout。tune の数字は診断を直すのに見たものなので門の判定に使わない。
- 運用の決まり (bench/README に書いた): 判定用の課題で落ちた原因を見て規則を直したくなったら、その課題を tune に移し、新しい判定用の課題で測り直す。判定用は診断の調整に使わない。

## 3. 判定用の課題 (75 題、すべて opt_in・heldout)

課題の文面は Kasane の診断・仕様に寄せない (Rust 利用者が普通に書ける問題。宣言の行だけ Kasane の記法)。各課題に Kasane の参照解・試験 (`tests.ksn`) と Rust の `decl.rs`・`reference.rs`・`tests.rs` がある。75 題すべてを、`python3 -I bench/verify_reference.py <id>` (ksn は dev-fast の slot1・slot3 のものを読み取りで使用) と `python3 -I bench/verify_rust_reference.py <id>` (rustc 1.100) で個別に確かめて pass。最初の 25 題の後に足した 50 題は、中立の事例の表 (引数・期待値) から Kasane と Rust の試験を生成して揃えた (生成器はコミットしていない。出力の `tests.ksn`・`rust/tests.rs` がそのまま課題の一部)。

最初の 25 題 (文字列・小さなパーサ・エラー・括弧・状態機械・集計・構造体):

| 種類 | 課題 |
|---|---|
| 文字列処理 | longest_word, is_identifier, count_code_lines, wrap_line_count, is_anagram, version_cmp |
| 小さなパーサ (Option) | parse_hex, roman_to_u32, luhn_valid, parse_duration, rle_decoded_len, sum_numbers_in_text |
| エラーを返す解析 (Result + enum) | parse_i32, sum_csv, eval_rpn, eval_infix |
| 括弧・引用符 | max_nesting, csv_field_count |
| 状態機械 | turnstile |
| 集計 | mode_of, max_subarray_sum, second_largest, count_above_mean |
| 構造体 | account, ring_buffer |

足した 50 題 (分野を最初の 25 題と重ねないように広げた):

| 分野 | 課題 |
|---|---|
| 日付・時刻 (6) | is_leap_year, days_in_month, day_of_year, weekday, parse_hms, minutes_until |
| 行列・格子 (7) | matrix_trace, is_symmetric, best_row, neighbor_sum, count_islands, min_path_sum, life_next |
| グラフ・木 (5) | reachable (有向の到達)、shortest_hops (BFS)、count_components (union-find)、is_dag、tree_depth |
| スタック・キュー (5) | min_stack, fifo_queue, visible_buildings, days_until_warmer, path_depth |
| 探索・整列の変形 (6) | lower_bound, count_in_range, rotated_min, kth_smallest, lis_len, merge_distinct_count |
| ビット演算 (5) | reverse_bits, is_power_of_two, gray_to_binary, highest_bit, bit_runs |
| 暗号・テキスト整形 (7) | caesar, title_case, collapse_spaces, to_snake_case, is_pangram, count_sentences, longest_line |
| エラー処理の連鎖 (5) | parse_range_len, parse_kv_sum, run_commands, check_password, parse_ipv4 |
| 列挙型の状態遷移 (4) | order_status, classify_token, door_state, traffic_after |

HashMap の集計は入れていない (整数・文字の頻度は配列と二重ループで書けるため。mode_of が二重ループ)。難しさの見立ては作者の見積りで、LLM では未測。ceiling を避けるためエラーの判定順・オーバーフロー・端の入力 (空・0・上限) を試験に入れた。判定用に Kasane の癖が効く課題 (範囲型・panics never・効果) は入れていない (それは tune の側の課題)。Kasane 側で書き方に癖が出る箇所 (整数の `<<` `>>` は使えない、タプルの `.0` は使えない、Result の `unwrap_or` は E2076 など) は、課題文には書かず、参照解だけが従っている。

## 4. 使い方

- 判定用を回す: `python3 bench/run_bench.py --split heldout --provider nim ...` (鍵が要る。今回は回していない)。Rust は `--lang rust` を足す。
- 区間: `python3 -I bench/e1_ci.py ci --tag e1`。差: `python3 -I bench/e1_ci.py diff BASE NEW [--split heldout] [--threshold 5]` (NEW - BASE。BASE・NEW は `札[:言語[:モデル]]`。Kasane の Rust に対する差は `diff e1r:rust e1` のように Rust を BASE にする)。表: `python3 -I bench/e1_ci.py power [--model nemotron] [--sw 0.086] [--margin 5]`。自己点検: `python3 -I bench/e1_ci.py selftest` (run_tests.py に追加)。
- 反復の独立性: 採点し直し (`rescore` つき) の JSON は読まない。同じ札で `-r1`〜`-rN` の反復を取る (札 + モデル + 言語が 1 群)。

## 5. 残り・未確認

- LLM の測定は未実施。判定用 75 題の実際の pass 率 (天井・床に張り付かないか) と τ は最初の測定で確かめる。
- τ・課題ごとの分散は課題ごとの結果が無く推定できなかった (e1.csv は集計値のみ)。表の τ は想定の幅。
- 既存 e1.csv の他の指標 (diag_per_task の 0.5 件の閾値) の区間は未対応 (pass@1 のみ)。診断の件数にも同じ 2 段ブートストラップを当てるなら e1_ci.py に列を足す。
- 並走の e1-0m (Rust 基準線) は触っていない。判定用の課題で Rust を測るなら、基準線の測定が終わってからにする。

## 6. 参照解の整備 (全体の試験で落ちた 3 件の直し)

判定用 75 題 (と range_grade など前からの opt_in 課題) を足したとき、参照解が `ksn fmt` / `ksn fix` の正規形・書き方の台帳に合っていなかった。参照解 (と range_grade の tests.ksn の書き方 1 行) だけを直し、task.json の prompt・テストの期待・bench/results は変えていない。

- `fmt_fix_diff.py` の「差 46」(`off|bench/<課題>|changed`): 46 課題の reference.ksn に `ksn fix` を当てて正規形にした。中身は (1) `x.len() == 0usize` → `x.is_empty()`、`len() > 0usize` → `!x.is_empty()`、(2) `&&` の中の `(a && b) || (c && d)` の余計な括弧、(3) `else { if }` → `else if`、`match { None => match .. }` → `if let`、(4) 桁区切り (`4_294_967_295`)、(5) 関数の並び (呼ばれる側を後ろへ)、(6) `panics may` → `panics never` (is_identifier)。fix 後に `verify_reference.py` (110 本 bad 0)・`verify_rust_reference.py` (102 本 bad 0) とも通り、fmt/fix で判定・KIR・実行が変わったものは無く、fmt/fix の不具合の疑いは無い。b4_noncomb・contract_avg も同じ (fn の並びと桁区切りが正規形でなかっただけ。参照解の作成後に fix の正規形 (関数の並び・桁区切り) の規則が増えたため今になって差が出たと見るが、規則の入った版までは遡っていない)。差は 0 になった。
- `oneway_ledger.py`: 台帳へ戻した (opt_is 9、let_underscore_name 0、while_counter 333)。opt_is は range_grade/tests.ksn の `.is_none()` 2 行を `is None` に、`arg.is_some()` は fix が `is Some(_)` にした。let_underscore_name は fix が `let _m = ..` を直した。while_counter は新しい参照解の 12 本を for にした。数える while (count_components・is_dag の 2 本・reachable・shortest_hops の内側・is_identifier・parse_i32・days_until_warmer) は `for .. in core.iter.range(..)` へ。for で書きにくかった 4 本は、回数の上限が分かるので上限つきの for + break にした: lower_bound・rotated_min (二分探索、上限 `xs.len()` 回)、merge_distinct_count (1 回に 1 要素を消費するので `a.len() + b.len()` 回)、shortest_hops の幅優先の先頭 (各頂点は 1 度しか積まれないので `n` 回)。この 4 本は読みやすさは少し落ちる (while の形が自然な課題)。
- `ksnr_roundtrip.py --strict`: `--write` で新しい課題の reference.ksnr を作り、古い .ksnr を作り直した (参照解を直したので全課題の分を再生成)。
