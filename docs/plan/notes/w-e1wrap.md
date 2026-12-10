# w/e1wrap: 決定 29 の前の基準測定 (2026-12-09)

- 起点 dev ac3e80b0、release ビルド ~/kasane/stage0/target/release/ksn (KSN_BENCH_EXE)。
- 課題 5 本を bench/tasks/ に追加: fnv1a・djb2・lcg32・volume (saturating)・adler32 (対照)。参照解は今の素の wrapping_*・saturating_* で書き、`python3 bench/verify_reference.py fnv1a,djb2,lcg32,volume,adler32` で通る。B4 (E2076〜E2078) は使っていない。.ksnr と rust/ は足していない。
- 5 本は task.json の `"opt_in": true` (bench/tasks.py が読み、run_bench.py の既定の課題から外す) で、E1 の分母 26 課題を変えない。`--tasks` で名指しすると回る。
- 条件: nemotron-3.5-lightning-30b-a3b・4 回・jobs 5・timeout 1800・max_tokens 32000・LiteLLM。札 e1-wrap-base。
- 結果 (詳細は bench/結果.md の末尾): pass@1 11/20 = 55%、pass@4 20/20、正規形 3/20、残る診断 平均 1.25 / 課題。1 回目の符号 E4004 8・E2023 8・E2024 4・E4003 2、E2020 0。選んだ書き方 (1 回目の答案): wrapping_* 15・saturating_* 2・checked_* 1・素の演算だけ 2。巻き戻しが要る 3 課題は 12 中 11 が wrapping_*。
- 道具の注記: run_bench.py の結果 JSON は札だけの名前で出るので `-<モデル>-r<N>` を付けて改名した (結果 JSON は gitignore)。`python3 bench/e1_csv.py <札>` は e1.csv を丸ごと書き直し、既存の行を消すので、使わず、出た新 4 行だけを元の e1.csv に追記した (93 行 → 97 行)。
- Wrapping<T> 実装後に測り直す手順:
  1. dev を実装後の ksn の release ビルドにする。参照解を Wrapping<T>・Saturating<T> の書き方に直し、`python3 bench/verify_reference.py fnv1a,djb2,lcg32,volume,adler32` で通す。
  2. 同じ条件で 4 回: `LITELLM_API_KEY=... python3 bench/run_bench.py --base http://192.168.0.180:4000 --model nemotron-3.5-lightning-30b-a3b --api-key-env LITELLM_API_KEY --tasks fnv1a,djb2,lcg32,volume,adler32 --jobs 5 --timeout 1800 --max-tokens 32000 --tag e1-wrap-after` (1 回ごとに結果 JSON を `...-e1-wrap-after-nemotron-3.5-lightning-30b-a3b-r<N>.json` に改名)。
  3. e1.csv は追記だけ (e1_csv.py は全行を書き直すので、実行前に cp で退避し、新しい行だけを戻した e1.csv に足す)。
  4. 比べる: pass@1 (基準 55%)、E4004・E2023・E2024・E2020 の件数、1 回目の答案の wrapping_*・saturating_*・checked_*・Wrapping 型・素の演算の件数 (答案の `code` を数える)。
