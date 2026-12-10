# w/s5d4: const・static の初期化式の評価を kir_exec へ置き換える (D4 の (2)、決定 41、信頼の変換 5.5 の 2)

状態: **未検証** (`cargo check` 2 通りと const_eval・certificate の const_cut・rt_semantics の constsize だけ動かした。tier fast・check_all・doc_examples・conformance・engine_compare・unsound・kir_native・vm 系・check_diag の全体は未実行)。

## 何をなぜ

- 検査の後・下ろしの前の木走査の評価 (cli.rs の eval_const_inits の interp ループ) をやめ、`stage0/src/const_eval.rs` (旧 const_xcheck.rs) が `lower_consts_lazy` で初期化式を `ksn.const.<名前>` に下ろし (依る const fn は呼ばれる先の閉包だけ)、`kir_exec::run_const` で評価する。木走査の `Interp::const_value` は検査の経路から消えた (`--engine=tree` の実行時の評価は M-last まで残る)。
- スカラー (整数・浮動小数・bool・char) の `const` の値は `Program::const_vals` に置き、`kir_lower::const_val` が `Const` 命令にする。panics never の関数からの `ksn.const.*` の実行時の呼び出しは無くなり、kverify の CONST_FN の名前による免除を撤廃した。
- 上限: 手数 1,000 万命令 (`const_eval::STEP_LIMIT`。隠しの `KSN_CONST_KIR_STEP_LIMIT` で下げられる)、確保量 累計 64 MiB (`ALLOC_LIMIT`。kir_exec の `ByteMem::alloc` が数え、超えたら `ALLOC_LIMIT_ERR`)。超過・panic・中断・循環・extern/unsafe/std.process に届く初期化式はすべて E4024 (新しい符号は足していない)。
- 段 3 の照合 (S3-6) を消した: E9066 (explain から削除)・`KSN_TEST_CONST_MISMATCH`・`LAST_LIMIT`・E9070 の「KIR の手数の打ち切り」の条件 (打ち切りは検査の E4024 が先に止める)。
- `core.mem.size_of` の「検査時と実行時で値が違う型は E4024」(natives.rs の CK) は、検査時の評価が KIR で的の配置になったので不要になった (rt_semantics の constsize の 2 試験は 0 除算の E4024 で通る。文言の検査だけ直した)。natives.rs 側の CK は木走査の実行時のために残してある。

## 残り・既知の穴

- **STATIC_FN の免除は残した**。static は実行時に 1 度だけ初期化する場所 (kir_lower_static.rs) で、初期化式を Const の値にできない (集成体・場所)。免除の撤廃は static の場所の初期値を評価した値から作る形にしてから (cert の exemption の行は「STATIC_FN」だけにした)。
- 集成体の const・static は評価して panic だけを見る。値は使い場所で式を下ろす従来のまま (戻り値が集成体の入口は `run_const` だけが許す)。
- KIR に下ろせない初期化式・参照実行器が扱えない形は評価されず、黙って数える (`const_eval::LAST_UNCHECKED` → 証明書の前提 const_unchecked)。以前は木走査が評価して E4024 を出せた。
- 集成体の戻り値の blob (kir_exec の `heap`) は確保量に数えていない (手数の上限が抑える)。
- 手数は式ではなく KIR の命令で数えるので、E4024 の閾値は以前の木走査の「式」と少し違う。
- コーパスの const が extern・unsafe・std.process に届くと新たに E4024 になる。`python3 tests/const_stats.py` の rejected が 0 であることを取り込み側で確かめる (0 でなければ設計の判断が要る)。
- const_vals は `eval_const_inits` が走った Program にだけ入る (他の診断があるときは評価せず入らない。その場合は下ろさないので問題なし)。panics never の関数が使う scalar const で値が無いものは、使い場所に式を下ろす (免除なしで検証される)。
- 検査のキャッシュ (check_cache) に評価の結果を入れるかは未確認 (const_vals は run・build・test の full_check_loaded でだけ入る)。

## 文書の文面 (取り込み側が写す。日英)

- 信頼の変換 5.5 の 2 / 改修計画 D4 の (2): 「実装した。`const_eval.rs`。評価は検査の後・下ろしの前、kir_exec、手数 1,000 万命令・確保量 64 MiB、E4024。CONST_FN の免除は撤廃、STATIC_FN は static の場所の初期化を値にするまで残す。」
- known-limitations (日英): E9066 と「段 3 の照合」の記述を消し、「const の評価は KIR の参照実行 (下ろせない初期化式は評価されない)」「STATIC_FN の免除が残る」を書く。checker-rule-map.md の 66 行目 (const の評価の照合の行) を const_eval.rs の行に直す。lock の props の strength の文字列 (`CONST_FN・STATIC_FN の免除`) は lock の hash に載るので触っていない。変えるなら全 lock を `ksn lock --upgrade` で作り直す。
- explain の E4024 を書き換え済み (英文はそのまま)。E9066 は削除。
- CHANGELOG: 「const・static の初期化式の評価を木走査から kir_exec へ。スカラーの const は Const 命令、CONST_FN の免除を撤廃、E9066 を廃止」。
- docs/decisions/README.md: 2026-12-08 の行の「段 5 の置き換え」を実施済みにし、「手数は命令数、確保量は累計 64 MiB、extern/unsafe/process は E4024 で拒む」を決めたこととして足す。

## 試験の変更

- `stage0/tests/const_xcheck.rs` → `const_eval.rs` (scalar の件数・panic・手数の上限・Const 命令の 4 本。確保量の上限の試験は未作成)。run_tests.py の cargo test の一覧と guarantees.toml の参照も改名。
- certificate.rs の const_cut は E9070 から E4024 へ (止めたビルドが古い証明書を消す確認は、E9070 の関門に依っていたので外した)。rt_semantics.rs の constsize は size_of の文字列を要求しない形に直した。
- tests/const_stats.py の列を scalar/agg/rejected/unlowered/failed に替えた。

## 検証で落ちた 2 件の直し

- 巨大配列反復 (`static X: [u64; 4_000_000_000] = [0u64; 4_000_000_000]`) が E4024 にならず W9040 だけで通っていた: 型が大きすぎて KIR に下ろせず (`配列が大きすぎる`・`は大きすぎる`)、評価されない道 (unlowered) に入っていたため。`const_eval::eval` で、下ろせない理由が「大きすぎる」のものは確保量の上限を確実に超えるので E4024 にした (確保せずに止まる)。const・static の両方が対象。
- unlowered の残り 1 件 (`tests/const_stats.py` の examples): `examples/threads` の `static threads.TOTAL: std.sync.Mutex<u64> = std.sync.Mutex.new(0u64)`。`Mutex.new` が段階 1 の対象外で下ろせない。評価の失敗ではなく実行時に初期化される正当な static なので E4024 にしない (fail-closed にすると正しい例が通らなくなる)。理由が「大きさ」以外の unlowered は従来どおり黙って数える (const_unchecked の前提に載る)。Mutex.new を下ろせるようにするのは別の項目。
- kir_opt の試験 `inline_keeps_may_panic_callee_out_of_never_caller`: `ksn.const.*` は評価専用の Module にだけ現れ、出力の KIR に残らない (実行時の呼び出しも免除も無い。集成体・static も同じ。STATIC_FN の免除だけ残る)。前半 (panics never が panics may の `ksn.const.t.K` を呼ぶ形) は免除が無いと検証が先に落ちる無意味な形なので消し、dyn の後半だけ残した。
