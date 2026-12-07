# notes-m2a (CHANGELOG へ移す内容)

- 2aM の判定を採点し直しだけで出した (LLM は呼ばない)。材料は 1c の答案が無いため最新の `e1-1b-all` (nemotron r1〜r3・inkling r1、101 課題) で代用。EF4 版 2 既定の ksn (dev-fast、dev 953d65ca) の採点し直しは pass@1 48/101 → 46/101 (-2.0 pt)、fix の後に残る診断は課題あたり 1.257 → 1.307 (+0.050)、効果の宣言の誤り率 5/21 → 7/21。決定 9 の閾値の中。
- 変化は 2 本の答案 (inkling r1 の process_status: E4001 `alloc`、nemotron r3 の thread_sum: E4001 `state`)。`--weaken` なしの fix が版 2 の細分化された効果名を呼び出し元の `uses` に広げないため (推定)。直しは別作業。
- 記録: bench/e1.csv (札 `e1-1b-all-rescore-m2a`)、bench/結果.md の「段 2a の 2aM」。
