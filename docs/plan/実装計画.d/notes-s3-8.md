# S3-8 (下ろしきりの検算) の CHANGELOG へ移す内容

利用者の決定 (2026-12-08) の案 1 を実装した。下ろせなかった関数 (`Lowered.unsupported`・バンドルへの退避の対象) を KIR の文面の中に `unlowered <鍵> <理由>` の行 (`gen`・`scope` の次、`agg#` の前。鍵の順・重複なし・理由は 1 行) として書く (`kir::Module::unlowered`。印字と読み戻しは往復し、空なら何も出さないので既存の文面は変わらない)。検算器の部品 `kverify/lowered.rs` が KIR の文面を読み戻した `Module` だけを入力にして、(1) 印と本体・呼び先の食い違い (本体のある関数への印 = `both`、本体も印も組み込みでもない呼び先 = `missing`。印を消した/偽った文面) と、(2) 根ごとに届く未下ろしの関数 (`unlowered:<鍵>`)・本体のない呼び先 (`missing:<鍵>`) を出す。根の結果が空なら、その根は下ろしきり (退避 0)。`Unsupported` の命令は KIR に無く (下ろせない形は関数ごとの印になる)、数えない。

出力は S3-3 の深さと同じ所 (`depth_stats_hidden`。根は入口・試験・spawn の本体) に、隠しの計測 `KSN_LOWERED_STATS=1` の `LOWERED	<ファイル>	<根>	<種類>	<ok|理由>`・`LOWERED_FN	<鍵>	<理由>`・`LOWERED_MISMATCH	<詳細>` として出す (合否は変えない)。`--release` の E9040・VM への退避の実行・native_ratio の数え方 (`Lowered.unsupported` のまま) は変えていない。

試験: kverify/lowered.rs の単体 3 本 (往復・印を消した/偽った文面・不正な行の拒否)、tests/kverify_lowered.rs の 2 本 (未下ろしの関数を含むパッケージで KSN_DUMP_KIR の文面に印が出て検算器が数える / 全部下ろせるパッケージで 0)。kir_lower・kir_lower2・kir_lower3・kverify_depth・kir_check_roots と bin の kir 単体 75 本が通る。native_ratio.py (release ビルドが要る) は回していない。

残り: 証明書の前段の記録 (lock・証明書) への「下ろしきり」の欄は、証明書の段で決める (今は隠しの計測だけ)。
