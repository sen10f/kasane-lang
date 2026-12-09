# w/e1s6: 段 6 の検証 E1 (2026-12-09)

- 起点 dev cdaf13f1、release ビルド ~/kasane/stage0/target/release/ksn (KSN_BENCH_EXE)。
- 条件は前回 e1-2b と同じ: 26 課題・nemotron 1 回・max_tokens 32000・jobs 3・timeout 1800・LiteLLM。札 e1-s6。結果は bench/結果.md の末尾と bench/e1.csv。
- 結果: pass@1 7→12/26 (+19.3 pt)、pass@4 22→21、正規形 6→8/25、残る診断 1.385→1.385、1 回目の E4004 7→13、E4003 0→2、効果の誤り率 3/6→3/6、E2076〜E2078 は 0 件。
- 読み: 回数 1 で標準誤差およそ 9 pt。差は誤差の内。課題が範囲型・契約・B4 の対象 API を使わないので、それらの影響は読めない。段 6 の変更で合格率が誤差を超えて落ちてはいない、までが言える。
- 道具の注記: run_bench.py の結果 JSON は札だけの名前 (`...-full-e1-s6.json`) で出るので、e1_csv.py が読めるよう `-<モデル>-r1` を付けて改名した (結果 JSON は gitignore)。
- 残り: 範囲型・契約を使う課題が無いと B4・範囲型の効きは測れない (課題の追加が要る)。
