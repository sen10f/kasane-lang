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
