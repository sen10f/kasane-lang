# w/e1ksnr: .ksnr 経路の測定 (2026-12-13、利用者の決定の案 A)

問い: LLM に Rust の部分集合 (.ksnr) で書かせ、Kasane へ変換して Kasane の検査と試験にかけたら、Rust に近い合格率が出るか。

## 経路の作り (bench/run_bench.py `--lang ksnr`)

- 課題の文面 = Rust 版と同じ (spec + rust/decl.rs)。試験は Kasane の tests.ksn のまま (課題の文面・期待は変えない)。
- LLM への説明 (INTRO_KSNR): .ksnr の書ける形・書けない形の短い一覧、効果は書かない (任意で `#[panics(..)]`・`#[uses(..)]` の上限)、ライブラリは Kasane の標準ライブラリ。
  チートシート (Kasane 記法) と書き方の見本は渡していない (Kasane 経路は渡している)。ここが条件の差。
- 評価: `ksn ksnr-translate <file> bench --apply-bounds --map` → 生の正規形 → 既存 evaluate_full (fmt・fix・fmt・check・試験追記・test)。
  `ksn ksnr-translate` は隠しの入口で、`ksn check`・`ksn test` が .ksnr を直接読む配線は無い。よって変換は評価側が呼ぶ。
- 診断の位置: check の診断 `src/bench.ksn:L:C` は、行の字面 (uses・panics・接尾辞を除く) が生の正規形の 1 行にだけ一致するとき `--map` の対応で `src/bench.ksnr:l:c` に書き換える。一致しない (fix・fmt が行を変えた、重複行) 位置は .ksn のまま渡す。試験の段 (tests.ksn 追記部分) の位置は .ksn のまま。
- 修正の回数・形は Kasane の経路と同じ (repairs 3、診断を返して完全な内容を要求)。
- 失敗の分類 (attempts[].ksnr_class): out_of_range (syn が読めない・E0071)、translate_E0070、translate_other (E0072・E0073)、ksn_check、test_fail、infra、(no-code は stage で区別)。
- 検証: heldout 75 題の reference.ksnr を新しい経路に通すと 75/75 pass (経路自体の天井)。

## 注意

- 予備の課題の指定で、tune の課題でない 3 題 (account・best_row・bit_runs。heldout) を混ぜた。その答案を見て INTRO_KSNR を直すことはしない (判定用の汚染を避ける)。

## 予備 (tune、nemotron 1 回、26 題のうち回収できた分)

- 経路は動いた。1 回目の答案 18 題の段: pass 12・check 14 件 (全試行の数)・test 3 件。失敗の例: E0070 (シャドーイング)、E0073 (`as` の元の型が決まらない)、E0072、E0002 (変換後の .ksn が文法に合わない = ksn_check に数える)、E1108 (`str.get`・`chars().nth` など Rust の std の API)、E2044・E2092・E2027 (Kasane の検査)、E9040 (`&` パターンが下ろせない = test_fail)。
- 分類 5 種のうち out_of_range (syn の読み取り失敗・E0071) は予備では出なかった。
- 予備の途中で止めた (測定の時間が長いため)。

## 本測定の運び方

- 比べる Rust (札 e1h-rs) の課題ごとの JSON は、前回の worktree (w/e1h) が消えていて残っていない (bench/results は gitignore)。
  課題ごとの対応のある diff ができないので、同じ条件で Rust を取り直した (札 e1h-rs2、`--lang rust`、各 5 回)。Kasane (e1h-ksn) の課題ごとの結果も無いので、ksnr − ksn は結果.md の点推定と区間からの近似になる。
- bench/e1ksnr_run.sh が 2 モデル × (ksnr・rust) の 4 本の連鎖を並列に回し (連鎖の中は 5 回を順に)、終わったら bench/ksnr_append.py で e1.csv に追記し、bench/results/e1ksnr-report.txt に ci・diff・分類を書く。
