# 段 5 の終わりの条件の照合 (backlog-pre-stage7.md の 33)

2026-12-12、dev = d2b60f87 の時点。文書だけの照合で、ビルドも測定もしていない。根拠は `docs/design/設計_改修計画.md` 段 5 の「終わりの条件」、`w-mlast.md`・`w-own.md`・`w-own-measure.md`・`w-s5c.md`・`w-s5d.md`・`w-g12.md`・`w-s5repro.md`・`w-s5ivl.md`、`spec/guarantees.toml`、`docs/decisions/README.md`、`git log`。数は各ノートに書かれたもので、ここで取り直してはいない。

## 結果

終わりの条件 16 項目: 満 9 / 一部 7 / 未 0。「入るもの」の残り (B) に未が 2 つ。

## A. 終わりの条件

| # | 条件 | 状態 | 根拠と残り |
|---|---|---|---|
| 1 | `vm_fallback_floor.json` と段 1 の理由の表が 0 | 一部 | floor は `skip 0`・`reasons []` (`ref_skip 3`・`ref_timeout 3` は参照側)。理由の表 `d3_table.rs` は 178 行のまま (w-s5d: 行を消すには「到達しない」ことを示す道具が無く、残る行は下ろしの欠けそのもの。全試験 2498 本とコーパスで、コーパスで到達する行は 9)。木走査が消えたので表は退避の理由でなく `ksn check --native` の W9040・E9041 の分類になった。条件の文面を「退避 0」に改めるか、表の縮小を段 7 の前に残すかを決める。 |
| 2 | check を通ったコーパスが全部 VM と LLVM に下りる | 一部 | VM は skip 0 (78be3b31 で木走査を消した後も engine_compare 全群 mismatch 0)。LLVM は W9040 が到達しない関数・テスト・ui の外部連携に出る (実行は止まらない)。`--release` は E9040 で止まる。ネイティブ割合の下限は `tests/native_ratio_floor.json`。「全部」の数は今回取り直していない。 |
| 3 | 初期化式の評価が木走査に依らない | 満 | const の評価は kir_exec。STATIC_FN の免除の撤廃 (94d0e2f6・ab87a085・f6c642b2・add9a0b8)。集成体の static は畳み込み、畳めない形は E9040 (既知の制限として試験あり)。 |
| 4 | 期待値つきの適合試験が VM と LLVM で通る | 満 | `tests/conformance.py` 49/49 (w-mlast の検証)。engine-matrix はこの結果から作る (2fde7a4f・cdaf13f1)。 |
| 5 | 木走査のコードが消えている | 満 | 78be3b31。`interp.rs`・`value.rs` は無く、`natives.rs` (172 行) は検査器・KIR 実行系が共有する名前の表と乱数だけ。`ksn run` / `ksn test` は下ろせない形を E9040 で止める。退避していた形のうち多数を後続で下ろした (98938da9・18ebd8c9・e965e0ef・a8038741・ff7e42e5)。残る E9040: ガードを `move` で取り込むクロージャ・RwLock のガード・局所 `Mutex` を返す関数のガード。 |
| 6 | KIR の検査に名前による免除が 0 | 満 | CONST_FN と STATIC_FN の免除を撤廃 (w-s5d で完了。w-s5c の「一部」は解消)。`borrow::exempt` の `ksn.` 頭は閉じた補助の一覧 + `ksn.notes` の形の縛りに替えた (5f86b07f)。検算器の外れる補助 (`link=`・標準ライブラリ・表にある rt) は表の行で、名前の接頭辞ではない。kir_llvm 側の `pure_region` の名前の読みは別項目 (B の 3)。 |
| 7 | 検算器が別クレートで、行数が決定 39 の上限に収まる | 一部 | 別クレート `ksn-verify` (依存 0) は済。上限は 2026-12-11 の決定で外し、段の区切りごとの独立レビューを必須にした (1251aab8)。独立レビューは未実施 (`w-own.md` 7 の 5)。内部レビューの指摘は塞いだ分と残りがある (w-own 8・11)。 |
| 8 | 型つきの Ptr を入れ、safe な利用者の関数の記憶域の読み書きが型と範囲まで検算される。型なしの Ptr の命令が公理と全権の印の関数の外に無い | 満 | K14・E9073・`DENY_UNTYPED_IN_USER = true`。決定は 2026-12-11 に追認。`guarantees.toml` G1 の `stage5` は「検算 (前提つき: 区域 0・Buf の長さの不変条件)」。 |
| 9 | 所有の注記を入れるかの決定が測定つきで記録されている | 満 | 測定 56b0b05b (`w-own-measure.md`。推奨は入れない)、決定 1251aab8 (利用者が全部入れると決めた)、実装 ccca0281・537b9e93 ほか (`w-own.md`。unsound の借用の誤り 332 件中 85 件を検算器が自力で止める)。条件は「決定の記録」なので満。実装の残りは B の 4。 |
| 10 | `[trusted]` の項目を持つパッケージの総称でない関数が信頼の表の hash の一覧と照らされ、一覧に無い関数が trust = none の `user` として検算される | 満 | K15 (改修計画の段 5「状態」欄)。標準ライブラリの公開関数 184 本の KIR hash も `spec/stdlib_kir.pins` に固定 (5834002d、試験 `stdlib_kir_pins.rs`)。 |
| 11 | 証明書の性質の欄が 2.0.1 の「段 5 の後」の列と同じ強さで出る | 一部 | G2・G6 は STATIC_FN の撤廃で段 5 の列。G12 は深さとバイト数が載る (3fbef014)。ただし `spec/guarantees.toml` の G1 の欄・G12 の reason・G4 の scope を更新する案が未適用 (w-own 7 の 4、w-g12 の「規則の表」。rules_hash が変わるため取り込み側が決める)。G4 の E4 の (iii) は未 (B の 4)。型引数を持つ引数の関数の領域照合は見送りで、証明書の G1 の欄に「未検算」と出る。 |
| 12 | 2 つの作業ツリーで作ったバイナリが一致する (sysroot の hash が同じとき) | 満 | `tests/repro_check.py pkg` (`run_tests.py` の 13。sysroot の hash は中身の SHA-256、F8)。 |
| 13 | 2 つの環境で作った ksn が一致する | 一部 | `repro_check.py ksn`・CI の repro ジョブ・`build.rs` の remap 除外は入り、2026-12-10 に同じ機械で 2 つの作業ツリー・環境変数違いで一致 (sha256 452ccf4e…。w-s5repro)。残り: 別の機械・別ユーザー・コンテナは未検証、LLVM 自体の再現 (`scripts/build_llvm.sh`) は未、DDC はしていない (台帳に 1 行書く)。CI は手動起動のみ (外部レビューの指摘。backlog 48)。 |
| 14 | TAST の判定と KIR の区間の食い違いが全試験と fuzz で 0 件 | 一部 | 数える網は入った (w/s5ivl: `KSN_IVL_STATS=1`・`tests/ivl_stats.py`・`run_tests.py` の段)。AR1〜AR4 範囲の証明をアルファでは切った (573e3593。`arith_proof::ENABLED=false`) ので、突き合わせの片側 (TAST の証明) が空になる範囲がある。証明を戻すときに取り直す。 |
| 15 | 意味の基準の文書 (7 番) と日英の文書が 1 章に合う | 満 (規則の表を除く) | 意味の基準の表と engine-matrix は更新済 (2fde7a4f・cdaf13f1)。w/docsync (2026-12-12) で w-mlast・w-own・w-own-measure・w-s5c・w-s5d・w-g12・w-sec1・w-bench2 の写しを CHANGELOG・設計_VM一本化・設計_意味の基準・設計_所有の注記・設計_信頼の変換・設計_改修計画・engine-matrix (`木` の列と生成部の文)・既知の制限・ALPHA・README・チートシート・spec/language.md (日英) に写した。未: 規則の表 (`spec/rules/*.toml`・`spec/guarantees.toml`。rules_hash が動く別作業)・CLAUDE.md (下の一覧)・`docs/spec-provisional.md` (暫定の仕様。木走査の記述が残る)・ソース注釈の「木走査」約 150 か所。 |
| 16 | Linux のネイティブで、上界が示せた根の S(r) が実測のスタックの使用以上 (G12) | 満 | 3fbef014・67ea04f6。`kverify_stack.rs` が実測 ≤ S(r) + C を見る。G4 の 102 の除外: examples/features 6→0・tour 6→0・more_coll 1→0・demo 3→3 (再帰)。限界: x86-64 Linux のみ、spawn の閉包・タスクの poll の根は対象外、C ランタイム・赤域・シグナルは申告の前提。`guarantees.toml` の G12 を「済」にはしない (推奨)。 |

検証の欄: 適合試験の全件は満。「木走査を消す前後で試験の件数が減らない」は削除行の確認の記録が見つからない (w-mlast は fast 層の試験を VM の E9040 の試験に直した記録のみ) ので一部。再現の CI は入ったが手動起動。

## B. 「入るもの」の残り (終わりの条件に文面の無いもの)

| # | 項目 | 状態 | 根拠と残り |
|---|---|---|---|
| 1 | T2 (spawn が `JoinHandle` を返す)・バンドル廃止・差分の基準の kir_exec 化・VM のデバッガの後回し | 満 | 改修計画段 5 の「状態」欄。 |
| 2 | 設計_VM一本化.md の 7.5 のチャネルの退避・デバッガの穴 | 一部 | デバッガは後回しの決定。チャネルの退避の扱いは今回確認していない。 |
| 3 | `pure_region`・`depth_sccs` を検算器の事実の表から引く (F7 の残り) | 未 | `kir_llvm.rs:876` は今も信頼でないビルドで `pure_region` を自分で求める。信頼のビルドは深さの検査の省略を使わない (SOUND-9) ので G4 の除外を外す根拠は足りた (w-g12)。引く変更は kir_llvm の翻訳を変える。 |
| 4 | 所有の注記の残り | 一部 | E4 の (iii) への frozen の利用・`own buf` の下ろし側の注記・E3002/E3003 の移植・規則の表の行 K16〜K21 が未 (w-own 7)。独立レビュー未。 |
| 5 | C ランタイムの公開関数の表と build.rs の照合・kir_llvm の関数ごとの照合・stdlib の intrinsic を公理の一覧に | 未 | 完了の記述が枝の記録に見つからない。 |
| 6 | 証明の段 B (区間解析で TAST の判定を確かめ直す) | 後回し | AR1〜AR4 をアルファで切ったため、組 D の 17・35 の後。 |

## C. CLAUDE.md で直すべき箇所 (w/docsync。リポジトリ直下の CLAUDE.md は利用者が編集中なので触っていない)

- 「アーキテクチャ」の「実行系」の行: 「木走査インタプリタ (`interp.rs` / `natives.rs` / `value.rs`、`--engine=tree`) は廃止予定で、VM へ一本化中 (`docs/design/設計_VM一本化.md`)。下ろせない形は理由を出してバンドルへ退避するか、`--release` では E9040 で止まる。」を、「木走査インタプリタ (`interp.rs`・`value.rs` ほか) は削除済み (VM 一本化 M-last、`docs/design/設計_VM一本化.md`)。`natives.rs` は検査器・KIR が使う名前の表や文言だけが残る。バンドルへの退避も無く、VM に下ろせない形は `ksn run` が理由つきの E9040 (`ksn build` も同じ) で止まり、`--engine=tree` は廃止を告げて終了コード 2。」に。
- 「ビルドと試験」の `interp_parity`・`kir_check_roots` の行: `interp_parity` は木走査との一致の試験ではなくなっている (名前が残るだけか要確認)。基準は「VM == ネイティブ」と、`tests/engine_compare.py` (VM・LLVM・参照実行器 kir_exec を全群で比べる。木走査ではなく kir_exec が基準) と `tests/conformance.py` (期待値つきの適合試験。VM と LLVM)。「`tests/engine_compare.py` (VM と LLVM の一致)」の行に kir_exec を足す。
- 「アーキテクチャ」: 検算器は別クレート `ksn-verify` (`stage0/src/kverify/`、依存なし。`borrow.rs`・`ptrcheck.rs`・`depth.rs`・`trust.rs` ほか) になっているので、「処理系は単一の Rust クレート」の記述に 1 行足す。所有の注記 (`kir_borrowck::signature_notes` と `kverify/borrow.rs`、E9072) と証明書 (`cert.rs`) の置き場も書くとよい。
- 「ビルドと試験」の検証スクリプトの列: `tests/ivl_stats.py`・`tests/repro_check.py`・`bench/e1_ci.py selftest` が `run_tests.py` から呼ばれる (w/s5ivl・w/s5repro・w/bench2)。
- 「その他のディレクトリ」の `bench/`: 課題に `split` (tune / heldout。判定用 75 題) と `bench/e1_ci.py` (区間・差・検定力の表) が入った。
