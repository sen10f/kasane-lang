# 段 3 の項目の照合 (2026-12-08、枝 w/s3rest)

改修計画 (docs/design/設計_改修計画.md 4 章の段 3) と trust-overhaul.md の段 3 の項目を、実装と試験に照らした表。「済」は根拠のコードか試験がある、「一部」は一部だけある、「未」は痕跡が無い (この照合では実装の有無を grep と CHANGELOG で見ただけで、全コーパスでの再実行はしていない)。`.ksnr` の項目と証明書の fail-closed・lock のキー・G7 は別の枝が進めているので、ここでは状態だけ書く。

| 項目 | 状態 | 根拠 |
|---|---|---|
| 信頼のビルドで pure_region による深さの検査の省略を使わず、省いた関数を 0 にする (3.3) | 済 | `kir_llvm::emit_program(.., trusted)` が `pure_h` を空にする。隠しの計測 `KSN_DEPTH_STATS=1` が `DEPTHSKIP omitted=<数> trusted=<真偽>` を出し、試験 `kir_inline_depth.rs::the_trusted_build_omits_zero_depth_checks` が信頼のビルド 0・`--untrusted-toolchain` 1 以上を確かめる。IR に `.w`/`.slow` が無い `the_trusted_build_has_no_dispatched_region` |
| const の評価の照合 (5.5 の 1、決定 41) | 段 5 の置き換えで消えた | 段 3 では `const_xcheck.rs` (S3-6)・E9066・試験 `const_xcheck.rs` で照合していたが、段 5 の D4 (枝 w/s5d4) で評価そのものを木走査から kir_exec に置き換えたので、照合は不要になり `const_xcheck.rs`・E9066 とともに消えた。評価は `const_eval.rs` (試験 `stage0/tests/const_eval.rs`)。`CONST_FN` の免除は撤廃、`STATIC_FN` は残る |
| MemLoad・MemStore を origin ごとに数え、型つきの Ptr で検算になる割合を測る (決定 26・45) | 済 (測定) | `kverify/memstats.rs`・`KSN_MEM_STATS`・`tests/mem_stats.py` (S3-5)。数は設計_信頼の変換.md 2.1 の 1 の「測った数」と docs/decisions/README.md に記録: MemLoad・MemStore は user 94.5%・総称でない std 77.6%・std のインスタンス 95.3%・rt 68.1% が検算になる形、PtrAdd と要素の bitcast は数 %。入れるかの決定は閾値が無いので未決 (段 5 の前に利用者が決める) |
| 検算器の部品置き場・呼び出しの木と SCC (G12・G13 で共有) | 済 | `kverify/callgraph.rs` (S3-1)。kir_opt の recursive_keys・kir_llvm の depth_sccs を寄せた |
| G12 の (d) 根ごとの深さの上界 D(r) か上界の無い理由 | 済 | `kverify/depth.rs` (S3-3) |
| G13 の total の判定 (検算器) | 済 | `kverify/term.rs` (S3-4)。前段の判定との全コーパスの一致は CHANGELOG の S3-4 |
| 検算器が下ろしと型推論を参照しない | 済 | `verify_func`・`verify_module` を `kverify/verify.rs` へ移した (w/kvsplit)。段 5 で検算器を依存なしの別クレート `ksn-verify` にした (w/s5kv)。閉包の `crate::` が許可のモジュールだけで依存 0 であることを `lib.rs` の `crate_has_no_dependencies` と check_all.py の 7b で固定 |
| 静的な支配木の検査 | 済 | `kverify/dom.rs` (S3-7) |
| 下ろしきりの検算 (G8) | 済 | `unlowered` の行 (S3-8) |
| VEC_REFS を KIR の属性にする・kir_borrowck の Unknown を検算器で誤りにする | 一部 | VEC_REFS は無い (段 1c で noalias などの属性を外し、`kir_llvm.rs` の `FnFacts` は nounwind だけ。KIR の外の表から属性を決める経路は消えた)。kir_borrowck の Unknown は型つきの木 (`Program`・ヘッダ) を引くので検算器の閉包に入れられず、所有の注記が要るため段 3 では未だった。段 5 で入れた (2026-12-11 の決定、枝 w/own): 署名の注記と出どころ・無効化・排他の検算を `kverify/borrow.rs` に置いた (規則の表の行 K16〜K21 と E4 の (iii) への利用は残り。`設計_所有の注記.md`)。段 3 の時点の記述: 未 |
| KIR の Func の origin を文面に書き、stdlib の hash・公理の表・信頼の表と照らす | 一部 | origin は文面にあり、検算器が鍵の頭と照合する (K8)。公理の表の行との照合 (`kir_axioms::check`) と生成の補助の表の照合は済。標準ライブラリの KIR の hash の照合 (標準ライブラリの証明書。単相化・集成体の番号が入力で変わるので関数ごとの hash を固定できるのは段 5)・`spec/rules/axioms.toml` (未整備)・信頼の表との照合 (user の帰属) は段 5 |
| 検算器の行数の実測 (決定 39) | 済 (測定) | 切り出し後 (w/kvsplit)。kverify の試験を除く本体 約 1,770 行 (うち verify.rs 1,010。設計 2.0.1 の verify_func 約 1,030 行と同じ)、KIR の文面の書き 約 330・読み 約 910 (見積もり 約 830 の合計に対し 約 1,240)、引く表 effects 525・kir_axioms 173・ptrwidth 39。核の合計は約 3,750 行で、証拠 E1〜E4・型つきの Ptr を足す前の見積もりの下側に収まる (1 万行の上限まで余裕あり) |
| lock と証明書の効果を検算器の受理した KIR から取る | 一部 | 証明書の G2 の「検証した葉の和」は受理した KIR の `Func.uses` から取る (cert.rs)。lock の `effects` キーは lock 版 4 の段 3 のキー (別の枝) の中、ヘッダと表の照合 (内部エラー) は設計 2.2 の 7 (b) の前段側の作業で、ヘッダと `Func.uses` が下ろしの中で同じ源から出るため今は照らす差が出ない。総称の pub の関数の宣言 (決定 41) も未 |
| F6 ruleset と `spec/rules/` | 済 | `spec/rules/` 5 表 + `ruleset.toml`、`cert::check_ruleset`、E9068 |
| F4 証明書の初版 (G1〜G14 の欄) | 済 | `cert.rs`、E9067、`stage0/tests/certificate.rs` |
| fail-closed の条件 (`fmt(s)==s` の受理、依存の写し直し、const の打ち切り、`panics never` の示せない関数、G7 の件数) | 一部 | 検算器の拒否・退避は済。ほかは別の枝 (trust-overhaul.md の証明書の記録) |
| lock 版 4 の段 3 のキー (ruleset・api.kir・panic_points・props) | 未 | 別の枝 |
| G10 (バイナリへの hash の埋め込み・`ksn verify-bin`) | 済 (一部) | `provenance.rs`、`stage0/tests/verify_bin.rs`。sysroot の識別子 (中身の hash)・`--rebuild`・`tests/repro_check.py` は済 (枝 w/s5f8)。ksn 自身の再現の CI (`tests/repro_check.py ksn`・`ci.yml` の `repro` ジョブ。手動起動。同じ機械・同じ道具での一致は 2026-12-10 に確認、枝 w/s5repro) も済。`--verify-reproducible`・`ksn audit`・musl の静的リンクは未 |
| 所有の注記の設計文書 | 済 | `docs/design/設計_所有の注記.md` (状態は設計案。段 5 で実装が入ったら「実装済み」へ) |
| B3 (揺れの台帳と KIR の hash の一覧。台帳に無い受理で CI が落ちる) | 一部 (枝 w/b3) | 形の件数の台帳 `tests/oneway_ledger.py`・`oneway_ledger.json` と run_tests の照合 (10d2)、`--kir-hash` の一覧。rephrase.rs の変換での台帳は未 |
| B5 の残り (len の影を TAST へ・fmt を単体の関数に) / B2 の最終形 (`fmt(s)==s` を受理の条件に。見送り分岐 0) | 一部 | 見送り (W0020) は全コーパス (git 追跡の `.ksn` 全部) で 0 件 (2026-12-08、枝 w/fmtclo): 閉包が最後の引数の呼び出しの折り返し (規則 C9) と、1 文のブロックの腕を外すと 100 文字を超えるときは元のブロックの形が正規形、で閉じた。引用符のある行の分岐 (:1319 など) は字句を伏せて照らす形に済。残り: len の影を TAST へ移して fmt をファイル単体で決まる関数にする (`own_len` の引数が残る)、`fold_skip` の分岐そのもの (到達する形は見つかっていない) |
| B6 (正規形の表・案内の文面の検査・fix の TAST 化・.sig を規則 O に) | 一部 | `spec/rules/canon.toml` (正規形 8 行) と check_all.py の 10 番・11 番 (案内の文面の完全修飾名の実在・「fix が直す」の裏づけ・正規形の各符号の試験) は済 (枝 w/b6)。fix の TAST 化 (fixes.rs の行単位の正規表現を TAST の位置の書き換えへ。副作用のある式を let に括り出す共通部品) と .sig を規則 O に・.orig の削除は未。surface_fix.rs・rustisms.rs は `.ksnr` が置き換える予定なので手を入れていない |
| B4 (コンビネータの全面禁止・`let _名前`・E2073 の拡張・メソッドを値として渡す形) | 一部 (枝 w/b4) | E2076 (Option/Result のコンビネータ)・E2077 (core.iter のアダプタ)・E2078 (`let _名前`) を利用者のコードで全面禁止 (利用者の決定 2026-12-09)、台帳の対応する組は 0。E2073 は引数なし・総称関数を包む閉包へ拡張済 (枝 w/b6)。メソッドを値として渡す形・廃止 API の印は残り |
| 証明: 数え上げの while を for にする規則 | 済 | `tast_rules/oneway.rs:475` (E2070) |
| 証明: 段 A0・A-1・A-2 | 一部 (枝 w/proofA、2026-12-08) | A0 (影の測定と置き場の決定)・A-1 (KIR の検算器の証拠の確かめ `kverify/arith.rs`、K12)・A-2 (`ENABLED = true`・AR1 直し・AR2 の項を取り下げ・AR4 は `Trap` のまま下ろして検算器が確かめる・`PROVEN_WRAPPING_IS_ERROR = true` = E4037) は済。残り: `v.len() - 1` と添字 (E4003) の証明 (呼び出しの結果の同一性と「間に書き込みが無い」の証拠 E4。段 5 の型つきの Ptr・所有の注記の後)、`*`・`/`・`%`・単項 `-`、前段 (TAST) と検算器の食い違いの位置の対応 (今は関数単位の下ろしの失敗)、fuzz の判定・bench の取り直し。G4 の強さは台帳のまま「構文」 (算術の `+` `-` の一部だけ検算)。詳細は arith-range-proof.md の「段 A の実施」 |
| `.ksnr` (E2) 全体・`.ksnh` 0 本 | 別の枝 | 触らない。trust-overhaul.md の対象の範囲の決定のとおり |
| E1 の検証 (fix 後に残る診断・前段が通して検算器が拒んだ件数) | 未 | |

## 段 3 を閉じるのに残るもの

- 改修計画の終わりの条件のうち: 台帳 (B3)・正規形の表の全行の試験と案内の文面の検査 (B6)・全コーパスで `fmt(s)==s` と見送り分岐 0 (B2・B5)・証明の段 A の条件・fail-closed の全条件・G7 の件数・lock 版 4 のキー・検算器が下ろしに依らない切り出し (verify_func・VEC_REFS・origin の照合)・型つきの Ptr を入れるかの決定の記録 (測定は済、決定が未)。
- `.ksnr` の全パッケージの写し直しの一致と `.ksnh` 0 本は別の枝。

## 段 4〜6 の実施の記録 (2026-12-09 に作業の記録を写した)

- 段 4: 区別型 (C1・w/s4c1)・境界の fail-closed と `core.num.Int` (C3・C5・w/s4c3)・`Secret` と `HashMap.with_seed` (F9・w/s4f9)・列挙型の強化 (C4・w/s4c4)・入口の `heap M` (G5・w/s4heap)・`Wrapping<T>`・`Saturating<T>` (決定 29・w/s4wrap)。
- 段 5: 取り込みのある閉包の値 `alloc.closure.pack` / `Closure` (M3・w/s5clo)・D3 後半の退避の解消 (w/s5d3)・D2 の適合試験と engine-matrix の生成 (w/s5d2)・N1・N3 の直し (w/s5n13)・F8 の残り (w/s5f8)・検算器の別クレート化 (決定 39・w/s5kv)・intrinsic の印と公理の表 (D4・w/s5ax)・const の評価の kir_exec への置き換え (D4・w/s5d4)・参照実行器の穴 (w/kexec・w/ecfix)・差分の基準の kir_exec 化 (5.6・w/s5parity)・意味の基準 T2 と M4 (w/s5m4)・M3 の残り (w/s5m56・w/s5cgen・w/constlen・w/arrref)・VM のデバッガ (w/s5dbg)・G12 の実測 (w/s5g12)・TAST と KIR の区間の突き合わせ (w/s5ivl)・F7 の関数ごとの照合の初版 (w/s5f7)・ksn 自身の再現の CI (w/s5repro)・型つきの Ptr (F5・決定 26・w/s5ptr)・user の関数の帰属の照合 (2.2 の 2・w/s5trust)・バンドルの廃止 (M6・w/s5m6・w/m6lower)・lock の更新の段 (K14・K15・G1・w/lock)。
- 段 6: 範囲型 (C1・w/s6range)・契約 `pre` / `post` (C5・w/s6contract・w/s6contract2)・NonZero と Below (w/s6ix)・証明器の範囲型の区間と契約の `len()` の項 (w/s3s6)・終わりの条件の照合 (w/s6end)。
- 段 A: `+` / `-` の証明の戻しの訂正 (w/proofA): K12 の穴 2 つ (bool 引数の合流で閉路の中の値の事実が残る・範囲外の整数定数)、check でも K12 の不一致を E9072 で致命にする、前段が閉包の触る名前・`uses [suspend]` の関数で事実を作らない、標準ライブラリの証明できる `wrapping_*` 約 40 箇所を書き換え。残りは添字 (E4003)・`v.len() - 1`・`* / %`・単項 `-` の証明、前段と検算器の食い違いの TAST 位置への引き戻し。
