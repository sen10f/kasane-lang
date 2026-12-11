# 段 0 の残り・段 1b・段 1c の実装の手順書

自走の計画 (trust-overhaul.md) の段 0 の残り (D1 を除く)・段 1b・段 1c を作業に割ったもの。2026-12-06 に、柱ごとの下調べ 5 本 (段 0 の残り、1b の B2・D3、1b の C2・証明の下ごしらえ・B5・from_entropy、1c の信頼のビルド、1c の G11) をまとめ、批評 23 項目を実物で確かめて当てて作った。書き方は stage1a-steps.md と同じである。行番号は HEAD 9544af76 で照らした (stage0/src は 00632e8d から変わっていない)。着手するときにもう一度照らす。止まる条件 (6 章) は approval-queue.md に積み、答えを待つ間もその項目に依らない作業は進める。

前提にする利用者の決定 (2026-12-06、decisions/README.md の 4 章):
- 仕様書は作り直して `spec/language.md` を正本にする。英語版は段 3 の後。D1 (仕様書の作り直し) は別の流れで作業中なので、この手順書は `spec/language.md` と `spec/tools/check_all.py`・`spec/tools/spec_refs.py` に触らない。
- UI は ui の C の橋を std へ移して `std.display` にする (段 2a)。1c の IR の検査の declare の一覧は、この移動の前後どちらでも通る形にする (IR を見る)。

## 0. 待つ必要

待たずに着手する。待つのは次の 4 つだけ。
- **段 1a の締めの E1** (`--tag e1-1a`)。2026-12-06 に始め、今回っている。次の 2 つはこれが済んでから始める。
  - 0F2 (FFI の課題)。27 本目を足すと 1a の門の分母が変わるため。
  - 1bM (1b の規則ごとの測定)。1a の 1 回目の答案を採点し直すため。
- **6 章の承認**に当たる部分。それぞれ他の部分は進める。
- **1c の締めの E1**。1b の規則の既定化 (B2-3・D3-3・各規則の既定化) が済んでから回し、1b の全部入りと比べる。
- 1c の作業そのものは受理を変えないので、1b と並べて始めてよい (4 章の並べ方)。

### 0.1 全体で守ること

- **1 作業 = 1 コミット**。回帰試験を先に足し、直す前に落ちることを確かめる。CHANGELOG と guarantees.toml は同じコミットで直す。
- **試験の回し方**: 関係する試験のバイナリを回してから `par_test --tier full` を回す。スレッド数はこの目標の間 32 (approval-queue.md:8。利用者の決定 2026-12-06。柱の下調べにある jobs 2 は古い)。
- **段 1b の切り替えは 1 つにまとめる**。
  - 隠しの環境変数 `KSN_1B=<規則,…>` と、`rule_on("<名前>")` の関数を 1 つ置く。既定の表もそこに持つ。
  - 名前は b2・d3・c2diag・noweaken・divlit・rn・constsize の 7 つ。
  - **`KSN_1B` の値を check のキャッシュの鍵に混ぜる** (check_cache.rs の file_key。E0020 と lint の結果は鍵が同じなら前の結果を返すので、混ぜないと切と入が混ざる。check_cache.rs:6・:75-82、cli/check_text.rs:145-194)。
  - **fmt.rs の新しい書き換えはすべて `rule_on("b2")` の下に置く**。切のときは fmt の出力が 1 バイトも変わらない (フル検証の `fmt --check` と E0020 を守るため)。
  - 測る間だけの道で、文書には出さない。既定にしたコミットでその規則を表から消す。既定にした後に旧い挙動へ戻す道は残さない。
  - 下調べには `KSN_1B` と `KSN_RULE_<名前>` の 2 案があった。WSLENV で渡す変数が 1 つで済むので、`KSN_1B` を採る。
- **全部を切にしたときの不変条件**: 1bS の後のどのコミットでも、`KSN_1B` を付けないビルドで `python3 -I tests/check_diff.py <1a の ksn> <新しい ksn>` が 1 バイトも違わない。受理や const の値を変える作業 (CK を含む) は、すべて rule_on の下に置く。
- **診断の符号の割り当て** (explain.rs で空きを確かめた。E90xx は E9001〜E9008・E9010〜E9024・E9030・E9040・E9050・E9060〜E9064 と W9040 がある。E9043 は docs/plan/実装計画.d/user-drop.md:27 が手書き Drop の下ろせない診断に予約している)。

| 符号 | 使う所 | 中身 |
|---|---|---|
| E9041 | D3-1 | 下ろせない形 (fix と正規形の分類)。致命 |
| E9042 | IR | 出した IR の検査の違反。処理系の不具合 |
| E9044 | U1 | `--untrusted-toolchain` なしでの外の道具の環境変数 (6 章の Q6 の答えの後) |
| W0020 | B2-2 | fmt が畳めずに書き換えを見送った |

- **WSL の ksn を呼ぶとき**: Windows の Python から `KSN_BENCH_EXE` の包みで呼ぶときは、`WSLENV=KSN_1B/u:KSN_CHECK_CACHE/u` で渡す。どの測定も、最初に 1 課題で診断が変わることを確かめてから回す。渡っていないと、切と入が同じ測定になる。測定と d3_tally・check_diff は `KSN_CHECK_CACHE=0` でも回す。

### 0.2 柱どうしの食い違いの解き方

1. **切り替えの名前**: 上のとおり `KSN_1B` にする。
2. **E9041 の取り合い**: 下調べでは D3 と U1 が E9041 を取り合っていた。上の表のとおり分ける (U1 は E9043 が予約済みなので E9044)。
3. **作業の名前のぶつかり**: K1・C1・D1〜D3・S0・P1 は柱ごとに同じ名前があった。この文書では段と柱の接頭で付け直した (0x・1b の B2/D3/C2/DV/RN/CK/FZ/B5・1c の CF/CB/U/T/A/IR/CT/PL/N/MG/H)。
4. **1c の E1 で差が出たとき**: G11 の柱は「1c の不具合とみなす」、信頼のビルドの柱は「panic の文言の切り詰めが原因とみなす」と書いていた。採点し直し (5 章) で PL の文言が変わった課題だけを許し、それ以外の差は不具合として扱う。
5. **E1 の残る診断の数え方**: 柱によって `attempts[0].codes` と `attempts[].codes` が混在していた。0C の e1_csv.py の列 (段 1a の締めと同じ集計) に 1 つに決め、すべての測定でそれを使う。
6. **from_entropy の移行のコマンド**: C2b (`--weaken`) の後に RN を置く。移行は `ksn fix --weaken` の 1 通りにする。

## 裁定 (実物で確かめた前提)

下調べ 5 本の裁定から、作業の形を決めるものだけを残した。【推】は grep の見積もりで、ksn を動かしていない。

### 段 0
1. **E1 の課題と Rust 版**
   - E1 は 26 課題。新しい 6 本の `rust/` は commit 1918ba77 で入り、26 本すべてに Rust 版がある (verify_rust_reference.py で 6 本とも pass)。bench/README.md の本数も同じコミットで直った。
   - Rust の基準線は結果.md にまだ 1 行も無い (測定は 1a の E1 が LiteLLM を使い終えてから)。
2. **FFI の課題の形**
   - 信頼の変換 :657 の「`[trusted]` の依存を使う側」を 1.1 で採る。
   - 保留の理由だった「評価の kasane.toml に `[unsafe]` が無い」(trust-overhaul.md:117) は、依存の側に extern を置けば当たらない。
   - **libm の cbrt を包むだけでは答案から迂回できる**。core/num.sig に `f64.exp` (:108)・`ln` (:125)・`powi` (:129)・`sqrt` (:133) があり、Newton 法や exp(ln x / 3) で書ける。std では書けない変換 (隠した定数を持つ C の関数) を fixture に置く (0F2)。
   - 手本は examples/ffi/src/ffi.ksnl:1 (`link "m:cbrt"`)。VM とネイティブの両方で通る (cache_incremental.rs:418)。
3. **評価の一時パッケージを作る所は 3 か所**: run_bench.py:192-195、vm_reference.py:21-24、run_selfdriven.py:50-54。
4. **全権の印の要約と G4 が無効の注記は `note:` の行**で、E 符号を持たない (unsafe_report.rs:187-203、approvals.rs:323-328)。ベンチの診断の数は変わらない。
5. **KSN_TERM_STATS は 0 件**。部品は次のとおり。
   - D5 の隠し: stage0/src/tast_rules/effects_exact.rs:261-265。数える道具は tests/uncertain_floor.py、試験は check_diag.rs:5336-5350。
   - 輪の検出: recursive_keys (kir_opt.rs:404-437、非公開)。
   - 数え上げの for の下ろし: kir_lower_coll.rs:3937-4030。2.13 の規則 2 の形である。
   - suspend の変換: kir_lower.rs:2861 と Module::gen (:166)。
   - 下ろしの入口: lower_user (kir_lower.rs:2507)。
   - check への差し込み場所: cmd_check_opts の full_check の閉包 (cli.rs:1895-1916)。
6. **段 0 の終わりの条件 (改修計画.md:444) で残るもの**
   - CSV が無い (bench/results/ は .gitignore:8 で追跡の外)。
   - FFI を含む測定が無い。1a の E1 も FFI の課題なしで回っている (設計からの逸脱。6 章の Q8)。
   - G13 の基準線が無い。
   - Rust の基準線が無い (道と 26 本の Rust 版はある)。
7. **B1 の章** (設計_書き方は1通り.md:195) は「承認待ち」のまま。決定 8 に推奨があるので、1.1 で既定として採る (6.2)。

### 段 1b
8. **fmt の見送りの分岐**: fix_lists (fmt.rs:258)、fix_syntax の 100 文字 (:884-889)、fix_forms の `"`・`'`・`//` の行 (:1324)、let_tail (:1368)、unused_arm_binding (:1385。ガードのある腕も)。
   - check は E0020 (cli/check_text.rs:169-189) でしか揺れを拾わない。fmt が見送った形はそのまま受理される。
   - E0020 と lint の結果は check のキャッシュに載る (cli/check_text.rs:145-194)。キャッシュから再利用した回は `None =>` の枝を通らない。
9. **B2 で実際に当たるのはほぼ unused_arm_binding だけ【推】**
   - 文字列のある腕の `Err(_e) => …".."` の数は次のとおり。
     - apps 101、ui 22、selfhost 24、examples 60、bench の参照解 15
     - tests/data 236
     - 文書 3
     - LLM の答案 7
   - 破棄の見える型の `_d` は E2056 が先に誤りにする。そのため `_` に直しても意味は変わらず、`ksn fmt` で機械的に移せる。
10. **D3 の下ろしは既定の check で既に走っている**
    - kir_borrowck_union (cli.rs:1800-1822) が遅延の `lo` (lower_user_lazy、:1809) を作るが、`lo.unsupported` は捨てている。
    - kir_borrowck_union は `KSN_BORROWCK` (`--borrowck=`) が `ast`・`kir`・`kir,own`・`kir-only` のときは呼ばれない (cli.rs:1886-1910)。
    - W9040 は `--native` のときだけで、遅延でない lower_user で下ろしを作り直している (cli.rs:1849-1880、:1854)。
    - 理由の文は `行 N: …` の文字列 (kir_lower.rs:511 の err) で、関数ごとに最初の 1 つだけが残る。
    - lazy で入口のないときの根は、総称でない利用者の fn だけ (kir_lower.rs:2700-2721)。試験の本体は根に入っていない。
    - ベンチは答案に tests.ksnl を足してから `ksn check` を回す (run_bench.py:238-252)。試験の本体を根に足すと、試験の中の形も D3 と KIR の借用検査に掛かる。
    - cmd_fix (cli.rs:2244-) と LSP (cli.rs:1572-) は下ろしを回さない。
    - native_lowering_warn.rs の既存の試験は 5 本 (`#[test]` の数)。
11. **d3-unsupported.md の 12 行の今の場所**
    - agg.rs:980 (52)
    - coll.rs:1317・:1320 (83・84)、:3648 (124。表は 3647)
    - enum.rs:419 (147)・:473 (149)・:559 (150)・:1175 (163)・:1362 (168)
    - panic.rs:121 (198)・:144 (199)
    - static.rs:274 (215)
    - **行 150 (所有物を持つ ok_or) は下ろしを直して消す** (D3-0)。kir_lower_enum.rs:558-559 は `owns(recv) || owns(rt)` で止めるので、C2a の主案 `ok_or(E)?` は E が String などを持つと下ろせない。正規形を下ろしに合わせず下ろしを直す (矛盾 8) 向きに合う。
    - 直した後は、誤りにする候補が 11 行 (fix 5・正規形 6)、そのうち機械で移せないものが 5 行 (52・163・168・199・215。Q2)。
12. **E4004 を出すのは 1 か所**: check.rs:3446-3484 (int_op_may_panic)。
    - 呼ぶ所は単項の :4909-4913 と二項の :4920-4929。
    - 文面は 3〜4 案を並べている (:3469-3476)。
    - ret は `self.def(self.d).ret`、列挙子は `Def.variants` で引ける。
    - std.io.Error は構造体である (io.sig:1-4)。
13. **fix は今、効果と panics を広げる**
    - E4001 (fixes.rs:716-737) と E4002 (:740-751)。対象は pub でない関数だけ。
    - ベンチは毎回 `ksn fix` を当てる (run_bench.py:210・:222)。
14. **正のリテラルでの `/ %`**
    - 下ろし (kir_lower.rs:1332-1337) と検算器 (kir.rs:2717-2718) は既に通す。
    - 止めているのは検査 (check.rs:4920-4929) と D5 (stage0/src/tast_rules/effects_exact.rs:87-91) だけ。
15. **const の size_of**
    - 木走査 (natives.rs:2323-2373) と `kir::size_of` (kir.rs:1299-1337) は、列挙型と Option/Result で値が違う。
    - そのため、検査を通った never の関数が実行時に 101 になりうる (G4 の穴の疑い。CK で試験にして確かめる)。
16. **from_entropy**
    - rand.sig:5 は never だが、下ろしは `RandFill{fatal:true}` を出す (kir_lower_sync.rs:402-414)。
    - 検算器はそれを never の関数でも拒まない (kir.rs:3248-3258。Abort は :3335 で拒む)。
    - 使っている所: リポジトリ 0 本、ベンチの答案 427 本中 0 件。
    - 改修計画の段 1b (:459) は「受理を減らす規則の 1 つとして E1 で切と入の差を測る」と明記している。切り替え rn で測る。
17. **fuzz と B5 の足場**
    - run_tests.py が回すのは tools/fuzz/fuzz3.py (木走査・VM・ネイティブの一致、種 7・80 本。run_tests.py:99-110)。生成器は tools/fuzz/gen3/ にあり、`panics never` の関数を作るものもある (gen3/arrays.py:43)。
    - fuzz.py は全部の関数を may で作り (tools/fuzz/fuzz.py:458・:482)、木走査と比べる (:626)。run_tests.py からは呼ばれない。
    - B5 の足場: `KSN_DUMP_KIR` (kir_lower.rs:2964-2974)、tests/check_diff.py、tests/kir_dump_diff.py。
18. **E1 の答案は results の JSON に残る**: `attempts[].code` (run_bench.py:377)。pass@1 は 1 回目の答案だけで決まり、1 回目の答案はチートシートが同じなら規則に依らない。eval_files.py と同じ形で、LLM を呼ばずに今の ksn で採点し直せる。

### 段 1c
19. **C バックエンド**: cnative.rs (447 行)。呼ぶのは cli.rs:5931 だけ。
    - 分岐: cli.rs:5638・:5659・:5663・:5882。clif の削除の文面 (:5635) も `--backend c` を案内している。
    - 試験 3 か所: cache_incremental.rs:802-806、cross_target.rs:142-148、kir_native.rs:2420-2422。
    - 公開の文書 (docs/tutorial.md と en、engine-matrix.md、perf/README.md、bench/http/README.md) が `--backend c` を書いている。
20. **外の道具の環境変数**
    - 実行時に読むもの: KSN_CLANG (cli.rs:5533・:6210・:6402)・KSN_CODEGEN (:6343 ほか)・KSN_CLANG_ARGS (:6390、kir_llvm.rs:1176・:1231)・KSN_LINKER (native/lld.rs:9)・KSN_SYSROOT (cli.rs:6136・:6469・:6546)・KSN_WASM_LD (:6211)・KSN_THREAD_MAIN (kir_llvm.rs:1232)。KSN_THREAD_MAIN は設計の一覧に無いのに IR を変える。
    - 設定する所: 試験 17 か所、fuzz.py:558、native_vs_interp.py:17、release.sh:58 (aarch64 のクロスビルドは `KSN_SYSROOT=/usr/aarch64-linux-gnu` が必須)。
    - 公開の文書 (docs/tutorial.md と en、チートシート.md と en) が書いている。
    - KSN_BUILD_CLANG は cargo のビルド時に読むので、実行時の旗の対象ではない。
21. **`.ksn-artifact` は 10 本の試験が `== "native"` で読む**。信頼の印は別のファイルにする。`ksn publish` が配るのはソースだけなので、publish の拒否は記録だけにする。
22. **LLVM の属性**
    - 名前の前置きで付けている所: kir_llvm.rs:3799・:3801・:3931。
    - 型名の部分文字列で付けている所: :3949。
    - memory(..) は mem_effects (:3990-4052)。
    - IR には nsw・undef などが 0 件。
    - 手書きの define 25 本のうち 19 本に null_pointer_is_valid が無い。
    - :2315 の Wrap の Div・Rem はガードの無い形に見える (届くかは未確認)。
    - 利用者の extern (`link "m:cbrt"`、examples/ffi/src/ffi.ksnl:1、ui/native の C) は任意の名前で declare される。
23. **panic の書き出しは文言を切り詰めていない**
    - ネイティブ: kir_llvm.rs:2700-2730・:1117-1145・:1310-1330・:953-958 と、C の側。
    - VM: vm/mod.rs:96-114・run.rs:47・:406。
    - 木走査: interp.rs:2179・:2190。
    - Op::Eprint は panic の文言にしか使っていない。
24. **適合試験 spec/conformance は無い**。期待値を持つのは rt_semantics.rs だけ。
25. **意味の基準の 6 番から 1c に上げる 2 つ** (改修計画 段 1c の入るもの :465、設計_意味の基準.md:8・:23)
    - N2: 浮動小数の `min`・`max` で、ネイティブだけ -0.0 と 0.0 の符号が違い、定数畳み込みでも変わる。
    - `Option<MutexGuard>` を返す関数で `ksn check` が内部 panic する (kir_lower.rs の「候補は本体を持つ」)。
    - trust-overhaul.md の段 1c (:133-135) にはこの 2 つが無い (trust-overhaul-open.md:26)。
26. **G11 の消費の表の今の場所**
    - kir_lower.rs:1571-1573 (net の close)・:1582-1585 (process)・:1592-1594 (fs の close)・:1621-1629 (スレッドの `join`。own_emit は :1627)。:1609-1613 の `join_task` は消費を出さないので対象の外。設計の :1545-1571 は古い。
    - .sig の「self を値で受ける取っ手のメソッド」は、この手の表とちょうど同じ。
    - TLS の close は本体を持ち、署名から既に Consume になっている。
    - 記述子の試験は、ネイティブの fs と net の 2 本だけ (check_diag.rs:3039・:3070)。
    - 線形のコーパスに絞った床が無い (今の床は kir_lower3.rs:2942 の集計だけ)。

## 1. 段 0 の残り (D1 を除く)

量は S (〜百行) / M (数百行) / L (それ以上)。新しい 6 課題の Rust 版 (下調べの 0R) は commit 1918ba77 で済んだ。

**0P 文書を合わせる (文書だけ。S。いつでもよい)**
- trust-overhaul.md:115 (G13) と :117 (段 0 の進み具合) の行と、4 章の表を今に合わせる (Rust 版は済、E1 の条件は 32000 に固定、範囲の章は承認済み)。
- decisions/README.md の 2 章に次を書く。
  - FFI の課題は `[trusted]` の依存を使う形にした (信頼の変換:657 を 1.1 で採った)。
  - 27 本目の分母の扱い (下の 0F2)。
  - G13 の基準線は記録だけにする。
  - B1 の章は決定 8 の推奨を既定として採る (設計_書き方は1通り.md:195 の「承認待ち」を、決定 8 の範囲で「既定として採った」に直す。決定 8 を超える所は段 3 の B3 の前に見直す)。

**0F1 評価の一時パッケージに fixture を置ける道 (S)**
- tasks.py の項目 (:40-46) に `'fixture'` を足す。`bench/tasks/<id>/fixture/` があればそのパス、無ければ None。
- run_bench.py に `make_pkg(td, fixture)` (〜10 行) を足す。
  - None なら今の TOML (:36) と `version = 1` の lock を書く。
  - あれば copytree して `td/bench` を返す。
- 3 か所 (裁定 3) と呼び出し元にこれを使わせる。呼び出し元は run_bench.py:376・:452、verify_reference.py:61、vm_reference、eval_files.py:24、make_feedback.py:24、run_selfdriven.py:85・:123 で、`t.get('fixture')` を渡す。
- 確かめ方: verify_reference.py が今と同じ (bad 0)。挙動は変えない。

**0F2 FFI の課題 (S〜M。0F1 の後、1a の締めの E1 の後。fixture のコミットは Q7 の答えの後)**
- 先に確かめること: 依存の `[native]` の C のソース (段 1a の S3 の決定で、パッケージの中でアーカイブを作る形) が、根から使ったときに VM とネイティブの両方でリンクされるか。examples/ffi と ui_demo の形で 1 本試す。
- 依存 `fixture/cmix/` (リンクされる場合。主案)
  - `[native]` に C のソース 1 本。中身は隠した定数を持つ整数の変換 (例: 鍵つきの 64 ビットの混ぜ合わせ)。std では書けず、答案から迂回できない。
  - kasane.toml に `[unsafe] modules = ["cmix"]`。`extern cmix.c_tag(x: u64) -> u64 link "<[native] の名前>:cmix_tag"` と、`pub fn cmix.tag(x: u64) -> u64 uses [] panics never` (unsafe で包む)。
  - 結果は整数にする (浮動小数の等しさを libm に依らせない)。
- リンクされない場合の代わり: libm の関数を包む依存にし、答案が依存の関数を呼んだかを e1_csv の列 `ffi_used` に記録する (迂回した答案を FFI の測定から外せるようにする)。結果は整数に丸めて比べる。
- 根 `fixture/bench/`
  - kasane.toml に `[dependencies] cmix = { path = "../cmix" }` と `[trusted] cmix = {unsafe, link, native}` の hash。節の順は tomlstrict の正規形に合わせる。
  - `[trusted]` の項目と kasane.lock を誰が書くかは Q7。答えまでは fixture をコミットしない。
- task.json: hard、order 26。
  - decl: `fn bench.tags(xs: &[u64]) -> std.vec.Vec<u64>`。
  - spec には「依存 cmix の `cmix.tag` を使う」と「unsafe は書けない」を書く。
- tests.ksnl: 3〜5 個の入力と期待値 (C の関数で計算した値) と、空の入力。
- Rust 版: tests.rs の mod の外に `pub mod cmix { … }` を置き、同じ変換を Rust で書く (答案には見えない)。evaluate_rust は変えない。
- 試験・確かめ方
  - verify_reference・vm_reference・verify_rust_reference が通る。
  - fixture の lock を 1 文字変えると check が E9022 か E9063 で落ちる。
  - README の「課題の追加」に、fixture と lock の作り直しのコマンドを書く。
- 危険
  - 段 2b (lock 版 4・`.ksn` への改名) で fixture の lock と hash は必ず作り直しになる → 7 章の移行の表に入れた。
  - G4 が有効な機械 (`/etc/ksn/policy.toml`) では承認の記録が無く止まる。今の WSL には無いことは確かめた。README と known-limitations に書く。
- 分母: 1a・1b の比べ合わせは 26 本で行う (`--tasks` で FFI の課題を外す)。FFI の課題は別に測る。
- 当たりうる止まる条件: Q7 (fixture を AI が書くこと)・Q8 (1a の門に FFI が無いこと)。

**0T1 G13 の判定の部品 `kir_term.rs` (M)**
- `pub fn judge(m: &Module) -> HashMap<String, Vec<String>>` を置く。空の Vec は total を意味する。
- 直接の理由
  - `recursion`: recursive_keys を `pub(crate)` にして使う。段 3 で G12 と 1 つの部品に寄せるので、複製しない。
  - `loop`: DFS の後ろ向きの辺で閉路を見つけ、2.13 の規則 2 の形 (頭の `BrIf(Cmp{Lt, 引数0, e})`、e はループの外、戻る辺は `Add Wrap 引数0 1`) でなければ付ける。
  - `loop-iter:<呼び先>`: 形の外れたループの中に `.next` の呼び出しがあるとき。
  - `indirect`、`extern`、`wait:<op>` (Net*・Fs*・Write・Eprint・Proc{Wait,Output,Spawn})、`suspend`。
- 推移の理由: `via-<理由>` を固定点で回す。
- 支配の木は作らない。`// shortcut: 支配を見ずに DFS の後ろ向きの辺で閉路を取る。段 2b で前段の判定にするときに支配の検査に替える` と書く。
- 試験: 単体の試験を中に置く。手で組んだ Module で、数え上げのループ・while・自己再帰・CallIndirect を判定する。

**0T2 隠しの `KSN_TERM_STATS` (S。0T1 の後)**
- cmd_check_opts の full_check の閉包 (cli.rs:1895-1916) に足す。致命の診断が無く、環境変数があるときだけ lower_user で下ろす。
- Origin::User の関数ごとに `TERM\t<ファイル>\t<鍵>\t<total|理由,…>` を stderr に出す。下ろせなかった関数は `unlowered` にする。
- 試験: check_diag.rs:5336 の隣に `term_stats_classifies_functions` を足す。
  - range の for → total、while → loop、自己再帰 → recursion、閉包 → indirect、net の read → wait、その呼び出し元 → via-wait。
  - 環境変数が無ければ TERM の行が出ない。
- 注意: D3-1 も同じ cli.rs の流れを直すので、0T2 と D3-1 は直列に当てる。

**0T3 基準線 `tests/term_stats.py` と記録 (S。0T2 の後)**
- uncertain_floor.py の `packages()`・`run()` を使う。群は apps・examples・bench の参照解。FFI の課題は 0F2 の後に群へ足す (0T は 0F2 に依らない)。
- `KSN_TERM_STATS=1 KSN_CHECK_CACHE=0` で回す。群ごとに total の割合と理由の件数を出す。
- `--update` で tests/term_baseline.json に書く。run_tests.py には入れない (門にするのは段 2b)。
- 数は CHANGELOG と新しい g13-term-stats.md に書き、次の 3 つに答える。
  - Map・Filter の閉包が直接の呼び出しになるか。
  - suspend に閉路が残るか。
  - 標準の反復子の内訳。
- 当たりうる止まる条件: 2.13 の「今の状態」と違う結果 (例: range の for が total でない) なら、「設計の主張が実物で成り立たない」に当たる (Q13)。他は進める。

**0C 結果の CSV `bench/e1_csv.py` (S)**
- bench/results/*.json を 1 回 1 行で `bench/e1.csv` (コミットする) に書く。
- 列: 日時・札・lang・モデル・課題の数・pass@1・pass@4・1 回目の正規形・1 回目の符号の分布・fix の後に残る診断の課題あたり平均 (決定 9 の門の値)・トークン・採点し直しか (5 章)・`KSN_1B` の値・`ffi_used` (FFI の課題だけ)。
- `base`・`api_key_env` は書かない。
- 12-03 の e1b の 6 回分を流し込み、結果.md の表と一致することを確かめる。
- **この文書のすべての E1 の数え方はこの列に従う** (0.2 の 5)。

**0M Rust の基準線と FFI の課題の測定 (LiteLLM。0F2・0C の後、1a の締めの E1 の後)**
- `--lang rust` の 26 本 (FFI の課題の Rust 版ができていれば 27 本) を、max_tokens 32000・2 モデル × 3 回で回す。
- FFI の課題を 1a のバイナリで 2 × 3 回回し、この課題の基準線にする (1a の前のバイナリは `[trusted]` を読めないので、段 0 の側の値は取れない。Q8)。
- 結果.md と e1.csv に記録する。これで段 0 の終わりの条件の「FFI を含む」を満たす。

**段 0 の終わりの条件の照合 (改修計画.md:444)**

| 条件 | 状態 | 満たす作業 |
|---|---|---|
| 固定の条件の測定と CSV (io・thread・net・FFI を含む) | 26 本は済。CSV と FFI は無い | 0F1・0F2・0C・0M |
| 仕様書と「仕様 n.m」の照合 | 作業中 | D1 (別の流れ。spec/language.md が正本) |
| uncertain・台帳・攻撃の見本・2 回ビルド・範囲の章・AR1/AR2 | 済 | — |
| G13 の基準線 | 未 | 0T1〜0T3 |
| Rust の基準線 | 26 本の Rust 版は済。測定は未 | 0M |

## 2. 段 1b (受理を減らす規則。規則ごとに測ってから既定に)

**1bP 下の文書の食い違いを直す (文書だけ。S)**
- trust-overhaul-open.md の D3 の major 3 件 (:14・:20・:31。信頼の変換 2.7 :239 と 7.3 :659 が、下ろせない形をすべて誤りと読める件) → Q1 に積む。実装は両方の読みに共通の部分なので止めない。
- Option の主案は 1.1 で match の `return None` に決める。上の 3 本 (信頼の変換 :185・:659、改修計画 :281・:559、証明の導入 :192) がそろっている。下の文書 (想定例 :420・:424・U8 :1096) を直す。input の行は入力言語 :284 を 3 通りにそろえる。trust-overhaul-open.md:32 を消す。
- d3-unsupported.md を直す。
  - 行 150 を「下ろしを直して消す」にする (裁定 11、D3-0)。
  - :3647 → :3648。
  - 件数を fix 5・正規形 6・下ろし 213 (計 224) にする。
- decisions/ の 2 章に、6.2 の項目を書く。

**1bS 切り替えの補助と D3 の分類の表 (振る舞いは変えない。S)**
- `rule_on` と `KSN_1B` を置く (0.1)。`KSN_1B` の値を check_cache の file_key に混ぜる。
- `stage0/src/d3_table.rs` を置く。中身は `(理由の文の部分文字列, 分類, 表の行, 書き換え先の文)` の 11 行と、下ろしの行。
  - 単体の試験: 各行の部分文字列が `include_str!` した kir_lower*.rs のどれかに現れること。
  - `shortcut: 文字列で照合する。理由に番号を振るとき (D3 の後半) に番号の照合へ移す` と書く。
- `ksn check --native --json` の W9040 に、分類と表の行を載せる。試験は native_lowering_warn.rs に 1 本足す。
- `tests/d3_tally.py` を作る。
  - apps・ui・selfhost・examples・bench の参照解・linear_ok を `KSN_CHECK_CACHE=0` で回し、分類ごとに数える。
  - 表に無い理由があれば失敗にする。run_tests.py へ入れるのは D3-3。
- **コーパスで誤りになる件数をここで初めて実測し**、CHANGELOG に書く。grep の上限は `.unwrap_or(` が計 35 である。
- 試験: `KSN_1B` を付け外しした 2 回の check で、2 回目にも 1 回目と違う設定の結果が出ない (キャッシュの鍵)。
- 確かめ方: `KSN_1B` を付けないビルドで check_diff が 1 バイトも違わない (0.1 の不変条件)。

### 2.1 B2 (fmt の見送りを無くす。切り替え b2)

**B2-1 リテラルの中身を伏せて字句の規則を当てる (S)**
- fmt.rs に `mask_lits(line)` を足す。
  - lex_line (:155) で文字列と文字のトークンを見つけ、中身を同じバイト長の埋め字にする。寿命の `'a` は残す。
  - 照合は伏せた行でし、置き換えは同じ位置で元の行に当てる。
- 伏せた照合は `rule_on("b2")` のときだけ使う。切のときは今の分岐を通る (fmt の出力が変わると、apps・ui・selfhost・examples・文書の ksnl ブロックの `fmt --check` (run_tests.py:62・:255-290) と E0020 が即座に変わる)。
- 消す見送り
  - fix_forms :1324 の `"`・`'` (`//` は残す)。
  - let_tail :1368。
  - unused_arm_binding :1385。ガードの中で名前を使っていない腕は直す。
  - fix_lists :258。
- 試験 (fmt_fix.rs。`KSN_1B=b2` で、どれも E0020 になり、fmt で正規形になり、2 回当てても変わらない。切では今と同じ)
  - `if name == "admin" { true } else { false }`
  - `Err(_e) => core.panic.panic("x")`
  - 文字列の右辺を持つ let_tail
  - 寿命を書いた行の bool_if
  - `link ".."` を持つ extern の `uses [b, a]`
- 反対の試験: 文字列の中の `if c {true} else {false}` と `*&x` を書き換えない。`Some(_n) if f(_n) => ".."` も書き換えない。

**B2-2 100 文字の見送りを fold に渡す (M。B2-1 の後)**
- fmt.rs:884-889 を直す (`rule_on("b2")` の下)。
  - 結果が 100 文字を超えるときは fmt_hoist.rs の hoist_line (:204) を `pub(crate) can_shrink` として呼ぶ。縮められるなら書き換えを採り、後の hoist_long_lines (定義は fmt_hoist.rs:733、呼ぶのは fmt.rs:1015) に畳ませる。
  - 縮められないときだけ見送り、止めた fold の条件を thread_local に記録する。
- check_file が、その記録を非致命の W0020 として出す。W0020 は check_cache の FileCheck の lint に入れて保存する (キャッシュから再利用した回にも出るように)。explain に W0020 を足す (日英)。
- `tests/fold_floor.json` に理由ごとの件数を置く。減る向きにしか変えられないようにする。理由は fold の見送りの分岐 (コードの場所) ごとに置く。
- 件数が 0 になった理由を誤りに切り替える所 (改修計画の段 1b の終わりの条件・決定 16) は Q4 の答えまで作らない。警告と fold_floor は先に進める。
- 試験
  - 書き換えると 101 文字以上になるが畳める行は、E0020 になり、fmt の後は 100 文字以内に収まる。
  - 閉包を引数に持つ畳めない行は、W0020 だけで exit 0。
  - 同じ入力で check を 2 回回し、2 回目 (キャッシュの命中) にも W0020 が出る。
- 当たりうる止まる条件: Q4。

**B2-3 既定にして移行する (M。1bM の後)**
- 閾値以内なら次をする。
  - 表から b2 を消す。
  - `ksn fmt` を当てる。対象は apps・ui・selfhost・examples・bench/tasks と bench/tasks_large の reference.ksnl (約 222 行)、spec/stdlib (埋め込みの .ksnl と .sig)、perf/ のパッケージ。
  - 文書の ksnl ブロック (tests/doc_examples.py が見るもの) と docs/borrow_rules.md の日英の例を直す。
  - tests/data は、par_test で落ちた入力だけを直す。unsound/・diag/ には一括で当てない。
- 文書: E2056 の explain (日英)、想定例 1.3 の「残りの穴」(:66-71)、checker-rule-map、CHANGELOG。
- 確かめ
  - run_tests.py の `fmt --check`・doc_examples・verify_reference が緑。
  - fmt.rs から見送りの分岐が消えていることを grep で確かめる。
- 当たりうる止まる条件: Q11 (閾値を 2 回超えた)。

### 2.2 D3 の前半 (下ろせない形を既定の check で分類して出す。切り替え d3)

**D3-0 所有物を持つ ok_or を下ろす (S〜M。受理は変えない。C2a より前)**
- kir_lower_enum.rs:558-559 の止めを外し、行 147 (unwrap_or、:419) と同じ形にする。引数 e を先に評価し、`Some` の腕で e を drop して `Ok(x)`、`None` の腕で `Err(e)`。
- 試験 (kir_native・rt_semantics): String を持つ列挙型の E と String の E で、`o.ok_or(E.Missing(s))?` が VM とネイティブで同じ結果になり、valgrind 相当の漏れの試験 (既存の解放の試験の形) で漏れない。
- 確かめ方: native_ratio が下がらない。W9040 の行 150 の理由が d3_tally から消える。

**D3-1 既定の check で出す (M。1bS の後。0T2 とは直列)**
- kir_borrowck_union (cli.rs:1800) を、作った `lo` を返す形にする。
- `lowering_diags(rep, prog, user, lo: Option<&Lowered>, allow)` を置く。
  - native_lowering_warnings (:1849) の照合 (`呼び先 ` を除く、`名前<` の帰属、`行 N:`) を移す。
  - **借用検査の道とは別に呼ぶ**。kir_borrowck_union が走ったときはその `lo` を使い、`--borrowck` の値で走らなかったときは自分で lower_user_lazy を 1 回呼ぶ。D3 の診断が `--borrowck` の値で出たり消えたりしないようにする。
  - 下ろしは 2 回走らせない。`--native` は同じ動きの別名にする。今の `--native` は遅延でない lower_user (:1854) で下ろしているので、遅延の `lo` に替えると W9040 の集合が変わりうる。native_lowering_warn.rs の既存の 5 本を回帰として先に回し、変わったら差を CHANGELOG に書く。
- 出し方: fix・正規形の分類は E9041 (致命。理由と書き換え先を書く)。下ろしの分類は W9040 (非致命)。
  - Q2 の 5 行 (52・163・168・199・215) は、答えが出るまで W9040 のまま出す。
- 対象は根のパッケージの定義だけ。依存と stdlib は誤りにしない。最終のバイナリは E9040 と 1c の `trusted = false` が守る。
- インスタンスの無い総称の関数は、println で「N 個は下ろしを確かめていない (例 …)」と知らせるだけにする。json では出さない。
- 試験の本体を根に足す (kir_lower.rs:2700-2721 に、TEST_SET の仕組み :2535-2542 を使う)。**根の追加は `rule_on("d3")` の下に置く**。根を足すと同じ `lo` を使う KIR の借用検査も試験の本体に掛かり、新しい E3xxx が出うる。
- `ksn check --allow-unlowerable` (旗だけ。環境変数は作らない) で E9041 を W9040 に下げる。`build --release` の E9040 は変えない。
- cmd_fix は、致命の診断が無く、当てる直しも無くなった回にだけ lowering_diags を呼ぶ。
- explain: E9041 を足す。W9040 の「--native のときだけ」(:210) を直す (日英)。
- 試験 (native_lowering_warn.rs)
  - 残る 6 行 (fix の 5 と 198) のそれぞれで、E9041 と書き換え先が出る。
  - 書き換え先のとおりに直した入力が、check で 0 件になり、`build --release` でネイティブになり、`test --both` で結果が同じになる。下りない行は「下ろし」へ移して文書を直す (止めない)。
  - vm_fallback_floor の 4 種は W9040 だけで exit 0。
  - 依存の中の fix の形は E9041 にならない。
  - 総称だけの lib で知らせる行が出る。
  - 試験の本体の中の形は E9041 になる (`KSN_1B=d3`)。
  - `--borrowck=ast` と `--borrowck=kir` でも同じ E9041 が出る。
  - `--allow-unlowerable` で exit 0。
- 1bM の前提: `KSN_1B=<各規則> python3 -I bench/verify_reference.py` を規則ごとと全部入りで回し、bad 0 を確かめる (課題の tests.ksnl が試験の本体として D3 と借用検査に掛かるため。今の tests.ksnl の `unwrap()` は max_of の 1 か所で、Option の unwrap だけ)。

**D3-2 fix で直せる行の `ksn fix` (M。D3-1 の後)**
- fixes_for に E9041 を足し、表の行で分ける。直すのは、その形が行に 1 つだけのときだけにする (下ろしは列を持たない)。
  - 83・84・124: `match a.f {` / `for x in a.f {` を `let f = a.f` に括り出す。名前は fmt_hoist (:185-200) で作る。
  - 147: 1 行の `let v = e.unwrap_or(d)` を、`let d_ = d` と match にする。Some の腕で drop する。
  - 149: 閉包のリテラルで、`return`・`?`・move の取り込みが無いときだけ、match に直す。
  - 198: unwrap の panic の文言そのままの match に直す。これで機械で移せない行は 5 になる。
- 試験
  - fix の前後で check の判定と VM の実行結果が同じ (B5a の網と同じ形)。
  - fix の後はネイティブに下りる。
  - 2 つ目の当てはまりがある行には直しを付けない。

**D3-3 既定にする (S〜M。1bM の後)**
- 閾値以内なら次をする。
  - 表から d3 を消す。
  - d3_tally.py を run_tests.py に入れる。
  - 1bS で数えたコーパスの E9041 を `ksn fix` で直す。直しの無い行は手で直す。
- 文書: engine-matrix、ALPHA (日英)、known-limitations (日英。関数ごとに最初の理由だけ・LSP は出さない)、チートシートの実行系の注記、checker-rule-map、guarantees.toml の G8 の tests。
- check の時間の増え幅を、試験を根に足した前後で linear_ok と apps で測り、記録する。1 割以上なら Q10。
- 当たりうる止まる条件: Q2 (5 行)・Q10 (時間)・Q11 (閾値)。

### 2.3 C2 の前半と証明の下ごしらえの残り

**DV 正のリテラルの `/ %` を E4004 から外す (S〜M。切り替え divlit。C2a の前)**
- 判定は kir_lower.rs:1333-1336 と同じ形の関数 1 つにする。check.rs:4920-4929 と stage0/src/tast_rules/effects_exact.rs:87-91 の両方から、`rule_on("divlit")` のときに呼ぶ。
- 合わせる所: explain.rs:156、チートシート.md:9・:150 と en、設計_KIR.md:31、selfhost の walk.ksnl・.ksnh の bin_at。チートシートの文は 1bM の測定のために、規則の切と入の 2 つの文を run_bench が差し替えられる形で持つ (5 章)。
- 試験
  - check_diag: `x / 2u32`・`x % 8usize` は never で通る。`/ 0u32`・`/ y`・const 項目の除数は E4004 のまま。
  - rt_semantics: VM とネイティブで同じ結果。
  - D5: 正のリテラルで割るだけの may の関数は E4025 になる。
- 移行 (既定にするコミットで)
  - stdlib・apps・ui・selfhost・examples・参照解の E4025 を数え、`KSN_FIX_ONLY=E4025 ksn fix` で狭める。
  - pub の stdlib 関数が狭まったら .sig も直す。path の依存を持つ lock は `ksn lock` で記録し直す。
  - 件数は CHANGELOG に書く。
- 確かめ方: verify_reference・native_ratio・uncertain_floor・par_test full。

**C2a E4004 の主案を戻り値の型で 1 つにする (S〜M。切り替え c2diag。DV と D3-0 の後)**
- check.rs:3446-3484。入のときは ret で 1 つを選ぶ。
  - (a) `Result<_, E>` で E が列挙型: `a.checked_add(b).ok_or(E.<先頭の列挙子>)?` を主案にし、列挙子の一覧を添える。
  - (b) Option: `match a.checked_add(b) { Some(v) => v, None => return None }`。
  - (c) それ以外: `panics may` を宣言する。
  - div・rem は checked_div・checked_rem、単項は checked_neg にする。saturating と wrapping は出さない。(a)(b) では may も出さない。
- 列挙型でない Result (std.io.Error・String) は Q3。答えまでは (c) を主案にする。
- 閉包の本体の中の演算は (c) に落とす。先に、閉包の中で今 E4004 が出るかを確かめる。
- 文書: explain.rs:156、チートシート.md:150 と en (戻り値の型の表にする。切と入の 2 つの文を持つ)、checker-rule-map。
- 試験 (check_diag)
  - 戻り値ごとに 3 本。どれも saturating・wrapping を含まない。
  - :4311-4326 を入と切の両方で通す。
  - enum と Option の主案をそのまま当てると check が通る。
  - 所有物を持つ E (String を持つ列挙子) の主案をそのまま当てると、check が通り、`build --release` でネイティブに下りる (D3-0 の網)。
- 当たりうる止まる条件: Q3。

**C2b fix が効果と panics を広げないようにする (M。切り替え noweaken)**
- cmd_fix (cli.rs:2244) が `--weaken` を受ける。`rule_on("noweaken")` で `--weaken` が無いときは E4001・E4002 の fix を当てない。fixes_for は変えない (JSON と LSP の案は残す)。
- 合わせる所: cli_help.rs、E4002 の文面の末尾 (`ksn fix --weaken` の案内)、bench/README.md の fix の説明。ベンチの `ksn fix` には `--weaken` を付けない。これが測る対象である。
- 試験
  - fmt_fix.rs:582-622 の 2 本を `--weaken` で通す。
  - `ksn fix` だけでは E4001・E4002 が残り、ヘッダが変わらない試験を 2 本足す。
  - `ksn fix` を呼ぶ試験 20 本のうち、広げに頼るものを直す。
- 危険: 閾値を超えやすい。超えたら決定 9 のとおり、まず C2a の主案と `--weaken` の案内を E4002 の文面に付けて測り直す。2 回超えたら Q11。

**RN `std.rand.Rng.from_entropy` を `panics may` にする (S。C2b の後。切り替え rn)**
- 切り替え: `rule_on("rn")` のときだけ、.sig を読んだ後に from_entropy の panics を may に読み替える (数行)。kir.rs の検算器の新しい拒み (下) も同じ切り替えの下に置く。.sig そのものは既定にするコミットで直す。
- 既定にするコミットで直す所
  - rand.sig:5 を may にし、読み替えを消す。
  - kir.rs:3248-3258: fatal の RandFill を never の関数で拒む (:3335 と同じ形)。
  - コメント (kir.rs:1027-1030、kir_lower_sync.rs:403) と、チートシート.md:669-677 と en。
  - G4 の reason に「除外は 102 だけ」と書く。
- 試験
  - check_diag: `KSN_1B=rn` で never の関数から呼ぶと E4002。`ksn fix --weaken` で直る。
  - kir.rs の単体: never の関数の `rand.fill.fatal` を拒む。
  - G4 の tests に足す。
- 移行: リポジトリの利用は 0 本なので、CHANGELOG と known-limitations の日英にコマンドを書くだけ。1bM の採点し直しで測る (答案の利用は 0 件なので差は 0 と見込むが、測った値で決める)。

**CK const の検査時の評価を KIR の大きさにそろえる (M。切り替え constsize)**
- 先に試験 (rt_semantics・engine_compare)
  - `size_of::<Option<u32>>()`・`size_of::<enum>()`・`size_of::<String>()`。
  - `10usize / (size_of::<E>() - 8usize)` を never で使う形。
  - 今、食い違いと 101 になることを確かめる。G4 の穴なら guarantees.toml の G4 の status を直す。
- 直す (どちらも `rule_on("constsize")` の下。const の値が変わると検査の結果が変わり、0.1 の check_diff の不変条件を崩すため)
  - 第 1 案: natives.rs の size_of_ty・align_of_ty を `kir::size_of` から引く。
  - 第 2 案: 一致を保証できない型 (列挙型・Option・Result とそれらを欄に持つ型) は、評価できないとして E4024 にする (fail-closed。受理を減らす)。
- どちらの案でも、apps・ui・examples の size_of を使う const を grep で数えて CHANGELOG に書く。1bM の採点し直しで測ってから既定にする。
- guarantees.toml の前提に「const の初期化式は木走査で確かめた (段 5 まで)」と書く。

**FZ fuzz の `panics never` の判定 (S〜M。RN の後)**
- tools/fuzz/fuzz3.py と gen3 に `--never` を足す (run_tests.py が回すのは fuzz3.py なので、足せばそのまま CI の網になる)。
  - 関数を never で作る (main は `?` だけ)。from_entropy と unsafe は作らない。総称の `panics PF` の形も作る。
  - check を通ったのに 101 で終わったものを健全性の不具合として found3/ に書く。102 は数えない。
- 確かめ方: 固定の種で数百本回して 0 件を記録する。run_tests.py の fuzz3 の回 (:99-110) に `--never` の回を時間を見て足す (100 本程度)。
- 当たりうる止まる条件: 同じ回帰を 3 回直せない (2.3)。

**B5a fmt・fix の差分試験 (M。受理を変えない。早く入れて他の網にする)**
- `tests/fmt_fix_diff.py` を run_tests.py から呼ぶ。
- 入力
  - tests/data の diag・linear_ok・unsound・check_ok の生のファイル。
  - examples・apps・ui・selfhost・参照解 (fmt と fix が何もしないこと)。
  - fmt_fix.rs の実行できる数本。
  - 手元の答案 (任意)。
- 比べるもの
  - (1) `check --json` の符号の集合。fmt と fix が消す符号は除く。
  - (2) `KSN_DUMP_KIR` の KIR。違えば番号を振り直し、行の情報を除いて比べる。それでも違えば VM の実行結果で比べる。
  - (3)「kir: 未対応」の件数が増えないこと。
- `KSN_CHECK_CACHE=0` で回す。既定 (全部が切) と `KSN_1B=<全部>` の 2 通りで回す。
- 既知の差は、理由つきの表として tests/ に置く。減る向きにしか変えられないようにする。

**B5b 見つかった「判定を変える書き換え」を fmt から外す (S〜L)**
- 1 件ごとに試験を足して直す。最初の候補は実装計画.md:868 の `let p = *&s`。
- fold_floor と E0020 の件数が動くので、B2 と同じ時期に当てない (B2-3 の後にする)。

### 2.4 1bM E1 の測定 (規則ごと)

規則の効き目は、LLM を呼ばない採点し直しで決定的に測る。LLM を呼ぶ測定は、文面が効く所 (c2diag と divlit のチートシート・診断の文、修理の回、pass@4) と全部入りのためだけにする。

**採点し直し `bench/rescore.py` (S。0C の後)**
- 入力は 1a の締めの E1 の results の JSON (2 モデル × 3 回 = 6 本、計 156 の 1 回目の答案。`attempts[0].code`)。
- eval_files.py と同じ形で、答案ごとに evaluate_full を `KSN_1B` を変えて回す (fmt・fix・check・test。fix と fmt の規則も効く)。
- 出すもの: 規則ごとの pass@1 と、fix の後に残る診断の課題あたり平均。e1.csv に「採点し直し」の印で書く。
- 雑音が無いので、決定 9 の閾値をそのまま当てる。

| 測るもの | 切の側 | 入の側 | 測り方 |
|---|---|---|---|
| b2・d3・divlit・noweaken・rn・constsize | 1a の答案を新しい ksn (切) で採点 | 同じ答案を `KSN_1B=<規則>` で採点 | 採点し直し |
| c2diag | 下の LLM の切の測定 | `KSN_1B=divlit,c2diag` (C2a は DV の上に作るため) | LLM (26 課題 × 2 モデル × 3 回) |
| 全部入り | 採点し直しの切と LLM の切の両方 | 既定にする予定の規則を全部 | 採点し直しと LLM の両方。1b の締めの基準 |

- **LLM の切の側は取り直す**。DV と C2a がチートシート (.md:9・:150) を変えるので、1a の測定 (古いチートシート) は切の側に使えない。チートシートの規則ごとの文は、run_bench が `KSN_1B` を見て切と入の文を差し替える (どちらの側も新しいチートシートの規則以外の部分は同じにする)。
- **条件**: max_tokens 32000・LiteLLM (`--base` と `--api-key-env LITELLM_API_KEY`)・nemotron-3.5-lightning-30b-a3b と inkling-2-small。FFI の課題は外す (別に測る)。
- **前提**: 規則ごとと全部入りで verify_reference が bad 0 (D3-1)。全部が切のビルドで check_diff が 1 バイト一致 (0.1)。測定と採点し直しの間は、測っている ksn のバイナリを作り直さない。
- **記録**: bench/結果.md と e1.csv。規則ごとに pass@1、fix の後に残る診断、E4004 の 1 回目の直り率 (c2diag) を書く。
- **閾値** (決定 9): pass@1 が 5 ポイント以上下がるか、残る診断が課題あたり 0.5 件以上増えたら、その規則は既定にしない。全部入りにも同じ閾値を当てる (各規則が内側でも和が超えうる)。超えた規則は診断の文面か fix を直して測り直し、2 回直しても超えたら Q11。
- **予想**
  - ベンチは check の前に fmt と fix を当てるので、b2 の差は小さいはず。
  - d3 の当たりは答案の grep で 0〜1 件。
  - noweaken が最も危ない。

**段 1b の終わりの条件の照合 (改修計画.md:460)**

| 条件 | 作業 |
|---|---|
| 文字列を含む行の非正規形が拒まれ、畳めない形は fold_floor で減るだけ。件数 0 の理由から誤り | B2-1〜B2-3 (誤りへの切り替えは Q4) |
| 書き換え先のある下ろせない形が誤り、理由の表に無い形が 0 | D3-0〜D3-3・d3_tally (5 行は Q2) |
| E4004 の直し方が 1 つ | C2a (Q3 の分を除く) |
| fix が効果を広げない | C2b |
| fmt・fix の差分試験が通る | B5a・B5b |
| fuzz の never の判定が 0 件 | FZ |
| from_entropy が may で、G4 の除外が 102 だけ | RN |
| 正のリテラルの `/ %` と const の size_of の回帰試験 | DV・CK |
| uncertain が段 0 より増えない | DV・C2b の後に uncertain_floor.py |
| 規則ごとの E1 が結果.md にある | 1bM |

## 3. 段 1c (受理を変えない固め)

### 3.1 信頼のビルド

**1cP 下の文書を合わせる (文書だけ。S)**
- trust-overhaul.md の段 1c に N2 と Option<MutexGuard> の内部 panic を足す (裁定 25)。trust-overhaul-open.md:26 を消す。
- trust-overhaul.md:134 と 設計_信頼の変換.md:280-284 の古い行番号 (裁定 26) を直す。
- decisions/ に 6.2 の 1c の項目を書く。

**CF C ランタイムの旗 (S)**
- build.rs の 4 つの jobs (:240・:259・:268-277・:279-283) に共通の定数を足す。
  - `-fwrapv -fno-delete-null-pointer-checks -ftrivial-auto-var-init=zero -fno-strict-aliasing -Wall -ffile-prefix-map=<src>=.`
  - `CI` のときだけ -Werror を足す。
- 実行時に C をコンパイルする所 (cli.rs:6176 付近・:6531-6538 付近) にも同じ定数を渡す。
- 試験 (embed_llvm.rs の単体): rt_bc に ` nsw ` が無く、関数が null_pointer_is_valid を持つ。
- 確かめ方: kir_native・rt_semantics・engine_compare。2 回ビルドの比較を取り直す。

**CB C バックエンドの廃止 (S。Q5 の答えの後)**
- cnative.rs と mod を消す。`--backend c` は clif と同じ形で E9040「removed」にし、`--backend llvm` (既定) を案内する。
- 試験 (裁定 19)
  - kir_native.rs:2420 は「c は拒まれる」に直す。
  - cache_incremental の c の鍵を消す。
  - cross_target.rs:142-148 を消す。
- 文書: cli_help.rs:10、clif の削除の文面 (cli.rs:5635)、explain.rs:209 の E9040 の説明、docs/tutorial.md と en、実装計画.md:143、engine-matrix、perf/README.md、bench/http/README.md、信頼の変換 4.1 の表。CHANGELOG に廃止を書く。
- 当たりうる止まる条件: Q5 (公開アルファの CLI を壊し、機械の移行が無い)。

**U1 `--untrusted-toolchain` (M)**
- build・test・`kir --native` が旗を受け、AtomicBool に立てる。
- 裁定 20 の環境変数はすべて 1 つの補助 `tool_env(name)` から読む。
  - 旗が無いのに変数が設定されていれば、変数の名前と旗を 1 行で案内する。Q6 の答えまでは**警告を出して今どおり読む** (読まなくすることそのものが、公開の文書にある使い方を壊すため)。答えの後は、Q6 で決めた形 (無視するか E9044 で止める) に切り替える。
- release で旗が無いとき、埋め込みの LLVM・lld・ビットコードのどれかが使えなければ止める (cli.rs:6411・:6497-6509・:6526 付近・`--no-default-features`)。debug は退避を許す。
- build_key (cli.rs:5530) に旗を入れる。explain に E9044 を足す (日英。Q6 で止める形になったとき)。
- 試験 (新しい toolchain_trust.rs)
  - 旗なしの KSN_CLANG_ARGS で案内の行が出る (Q6 の後は E9044 か無視)。
  - 旗ありなら通る。
  - 旗の有無で鍵が変わる。
- 移行: 試験 17 か所・fuzz.py・native_vs_interp.py・release.sh・macos_target.rs に旗を足す (同じコミットで)。release.sh の aarch64 のクロスビルドは KSN_SYSROOT を設定するので、旗が要り、その成果物は常に `trusted = false` になる (T1 と 6.2 に書く)。KSN_SYSROOT を使わず既定の sysroot (`/usr/aarch64-linux-gnu` など) から crt・libc を取るクロスビルドは、ホスト向けがシステムの libc を使うのと同じ扱いで、旗は要らず `trusted = true` になりうる (段 1c の検証の直し: 前は「クロスの成果物は常に false」と読めた)。
- 当たりうる止まる条件: Q6。

**T1 退避の成果物の `trusted = false` (S。U1 の後)**
- (2026-12-11 の注記: バンドルの廃止で `.ksn-artifact` と、`.ksn-trust` の理由 `bundle` / `allow-bundle` は消えた。残る理由は `wasm`・`untrusted-toolchain`・`debug`。)
- `.ksn-artifact` は残す。隣に `.ksn-trust` (`trusted` と `reason = bundle|debug|allow-bundle|untrusted-toolchain|wasm|external-tool`) を書く。
- trusted = true は、release・native・埋め込みの道具だけ・wasm でない・旗なし、のときだけ。KSN_SYSROOT を使うクロスビルド (release.sh の aarch64) は常に false。
- `untrusted output: <reason>` の 1 行を出す。キャッシュを再利用したときも同じ値になる。
- 試験: release native なら true。debug・バンドル・`--allow-bundle`・wasm・旗のときは false。
- G8 の tests に足す。publish の分は記録だけにする (裁定 21)。

**A1 LLVM の属性を事実の表に (M)**
- kir_llvm.rs に `FnFacts` を置き、:3796-3839 の属性はそこからだけ作る。
- 1c で載せるのは構成上の事実だけ: nounwind と、alloca・global の align。
- noalias・readonly・nonnull・dereferenceable・memory(..) は外す。名前で決める所 (:3799・:3801・:3931) と型名の判定 (:3943-3971) は消す。VEC_REFS の作り手は残す。
- strip_attrs と attr_diff.py は、事実を足すときの関門として残す。
- 試験 (llvm_attrs_argmem.rs): `--emit-llvm` の利用者の関数に noalias・readonly・dereferenceable・`memory(` が無い。
- 性能の差は perf/run_perf.py の前後で測り、perf/README に記録する (6.2。決定 18 の推奨どおりで止めない)。

**IR 出した IR の検査 (M。A1 の後、PL2 の前)**
- 新しい `stage0/src/ir_check.rs` を、emit_program (kir_llvm.rs:752) の最後の文面に毎回かける。
- 規則
  - c"…" とコメントの外に、nsw・nuw・exact・inbounds・undef・poison が無い。
  - fptosi・fptoui が無い。
  - 除算の除数は、正の定数か、trap の分岐の後か、select の値。
  - シフトの量は、幅未満の定数か urem の値。
  - すべての define が null_pointer_is_valid を持つ (手書きの 19 本を直す)。
  - declare の名前は「固定の実行時の名前の一覧 + KIR の Module の extern の表から作る名前」の中にある。利用者の extern (`link "m:cbrt"` や ui の C) は任意の名前なので、固定の一覧だけにするとすべて落ちる。
- 違反は E9042 (処理系の不具合) で止める。BuildFail に Internal を足し、debug でも退避させない。
- 試験
  - 単体: 規則ごとに通る形と落ちる形。
  - test-hooks の `KSN_IR_CHECK_INJECT` で、build が E9042 になる。
  - examples/ffi・ui のパッケージ・FFI の課題の参照解 (0F2 の後) で違反 0。
  - :2315 の Wrap の Div に届くなら、落ちる試験にして直す。
- 確かめ方: フル検証で違反 0。G3 の reason を直す。

**N2 浮動小数の min・max の -0.0 (S〜M)**
- 先に試験: rt_semantics と engine_compare に、`(-0.0f64).min(0.0)`・`(0.0f64).max(-0.0)`・NaN と組んだ形を、定数と実行時の値の両方で置く。VM とネイティブで符号が違うことを確かめる。
- 直す: ネイティブ (kir_llvm.rs の min・max の下ろしと定数畳み込み) を VM と意味の基準 N2 (minimumNumber・maximumNumber、-0 < +0、NaN は他方を返す) に合わせる。
- 同じ期待値を spec/conformance/N2 に置く (CT の後)。

**MG Option<MutexGuard> を返す関数の内部 panic (S〜M)**
- 先に再現: check_diag に `fn f(m: &Mutex<u32>) -> Option<MutexGuard<u32>>` の形を置き、今 `ksn check` が内部 panic することを確かめる。
- 直す: kir_lower.rs の「候補は本体を持つ」の前提が崩れる所を、内部 panic ではなく診断 (下ろせる形なら下ろす。下ろせないなら W9040 の理由つき) にする。
- 確かめ方: 同じ形の Result 版と、借用を返す形でも内部 panic しない。

**CT 適合試験の骨組み (D2。M)**
- `spec/conformance/<規則の番号>/<名>.ksnl` と `<名>.expect.toml` (stdout・exit・stderr_line) を置く。番号は意味の基準の V・D・T・U・P・N。
- `tests/conformance.py` が vm・tree・native で回し、期待値と照らす。run_tests.py に入れる。番号の実在の照合 (check_all.py) は、D1 が spec/tools を触り終えてからその流れに合わせて足す (今は触らない)。
- 種: U1・P3・P4・P6・N2・0 除算と MIN/-1。
- 期待値の正本と wasm を対象に含めるかは Q9。答えまでは適合試験を正本にして仕様書の例とは共有せず、wasm は入れない (後から共有・追加できる形)。
- G3 の tests に足す。

### 3.2 panic と入口の Err の書き出しの上限

**PL0 上限の形を決める (文書と測定。S)**
- tests・参照解・答案・examples・check.eq の文言の長さの分布を測り、256 を確かめる。
- 形
  - 数えるのは、逃がした後のバイト数。文字の境目で切り、` ...[truncated]` を付ける。
  - 逃がす対象 (`\xNN` にする): 制御文字・0x7F・不正な UTF-8・C1・bidi・ゼロ幅。印字できる非 ASCII はそのまま。
  - 2 件目以降は固定の 1 行にして、101 で終える。
  - `ksn test` は試験 1 本を 1 回の実行と数える。DAP は外す。
- decisions/ に記録する。

**PL1 Rust の側 (M)**: 新しい `stage0/src/diag.rs` (escape_cap・AtomicBool・上限つきの書き手)。VM と木走査の書き出しを、裁定 23 の所とすべてこれに通す。単体の試験を置く。

**PL2 ネイティブの側 (M〜L。IR の後)**
- kir_rt.c に `ksn_rt_diag_begin`・`_put`・`_end` を置く。once は atomic xchg、規則は PL1 と同じ。
- 次をすべてこれに通す: Op::Panic・`@ksn.panic.*`・`@ksn.eprint`・入口の Err・deadlock・kir_rt.c と sysrt.c の fprintf の panic。
- KIR と Op は変えない。

**PL3 3 つの実行系で固定する (S)**
- rt_semantics.rs に木走査を足す。VM・ネイティブ・木走査で次を確かめる。
  - 300 バイトの panic と check.eq。
  - 制御文字と ESC の逃がし。
  - 2 つのスレッドの panic。
  - 長い入口の Err。
- 同じ期待値を spec/conformance/P3・P4 に置く。common/mod.rs:1742 が緑のままであることを見る。

### 3.3 G11 の後半 (資源の漏れなし)

**H0 基準を取る (測定だけ。S)**: 今のバイナリで次の 3 つを scratchpad に残す。
- `KSN_DUMP_KIR` の全件。
- uncertain_floor.py の結果。
- `KSN_BORROWCK=kir,own` の線形のコーパスの、ファイルごとの結果。
- あわせて、hello の VM の実行の `/proc/<pid>/fd` を数える (H4〜H7 の ulimit の値)。

**H1 KIR の消費の表を .sig から作る (S)**
- kir_lower_method.rs に `sig_takes_self_by_value(rt, m)` を足す。
  - 集成体の名前の `<` から後を落とし、`p.sigs` を引く。
  - params の先頭が `Src::Ref` でなければ真。
- kir_lower.rs の 4 か所の own_emit の条件 (:1571 net の close、:1583 process、:1592 fs の close、:1621-1629 のスレッドの `join` の道の :1627) をこれに置き換える。:1609 の `join_task` の道は消費を出さないので触らない。振り分けの名前の列 (:1569・:1591・:2006) は変えない。
- 確かめ方
  - H0 の KIR のダンプとバイト単位で同じ。違えばその差を CHANGELOG に書く。
  - kir_lower3.rs:2942・:2749 が緑。
- 危険: `JoinHandle<T, A>` の名前の形と、sigs の鍵の形。

**H2 .sig の網羅の試験 (S〜M)**
- kir_lower3.rs に `kir_own_consumes_every_by_value_handle_method_in_the_sig` を足す。
  - `[handles].linear` の型ごとに、値で受けるメソッドを .sig と tls.ksnl から列挙する。
  - 手本が無ければ落とす。
  - 各手本で `kir-borrowck: checked` が出て E3002・E3003 が無いこと、2 回消費した写しで E3002 になることを確かめる。
- linear_ok には置かない。G11 の tests に足す。

**H3 check_guarantees.py で消費の有無を照らす (S)**: 型ごとに、値で受けるメソッドが 1 つ以上あることを照らす。自己試験を足し、G11 の reason を直す。

**H4〜H7 記述子の試験を広げる (各 S〜M)**。ネイティブは退避を失敗にする (fs_rooted.rs:206-216 の形)。ulimit はネイティブで 40、VM は H0 で決めた値。

| 作業 | 試験の置き場 | 中身 |
|---|---|---|
| H4 | fs_rooted.rs、check_diag.rs:3039・:3070 の VM 版 | Dir・WriteDir を 3000 回 |
| H5 | net_more.rs | TcpListener・UdpSocket を 600 回 |
| H6 | process.rs | 300 回。piped・wait の道・kill・output・cancel・Err の道 |
| H7 | http_tls.rs (`tls_tools()` で守る) | TlsStream と TlsAcceptor を 200 回 |

- 漏れが見つかったら実行時を直す (sysrt.c:2130-2160・vm/run.rs:1858-1930)。
- 当たりうる止まる条件: 閉じる順や意味を変えないと直せない漏れ (Q12)。

**H8 線形のコーパスの食い違いを床にする (M)**
- `kir_own_linear_corpus_disagreement_floor` を足す。対象は unsound/linear_* の 182 本と linear_ok。
- 食い違いの一覧を `stage0/tests/data/kir_own_disagree.txt` に置き、「下げるだけ」の形にする。下ろせた数の下限を持ち、linear_ok の誤検出は 0 を保つ。
- 初めの一覧は H0 で作る。H1 の後に変わらないことを確かめる。既存の床が上がっていれば下限を上げる。

**H9 締め (文書だけ。S)**
- G11 の tests と reason を直す。全部入れば status を「済」にし、Windows は範囲の外と書く (決定 50 を既定として採る)。決定 44 も既定として採る。
- 合わせる文書: CHANGELOG・known-limitations (日英)・engine-matrix。
- uncertain_floor.py の件数が H0 と同じであることを確かめる。

### 3.4 1cV 段の区切り (S)

- 攻撃の見本.md 2 章の 2 回ビルドの比較を取り直す。
- 1b の締めの全部入りの 1 回目の答案を、1c の ksn で採点し直す (5 章)。結果が違ってよいのは PL で文言が変わった課題だけ。それ以外の差は 1c の不具合として探す (0.2 の 4)。
- E1 を 1 回 (`--tag e1-1c`、26 課題) 回し、関門 1.3 のとおり 1b の全部入りとの差を結果.md に記録する (判定は上の採点し直しで行う。LLM の測定どうしの差は雑音を含む)。
- guarantees.toml の G2 の (d)・G3・G8・G11 の tests と reason を直す。
- 文書を合わせる: チートシート・known-limitations・engine-matrix・explain の日英。
- フル検証を回す (既知の失敗は git_tags の 4 件だけ)。

**段 1c の終わりの条件の照合 (改修計画.md:465-466)**

| 条件 | 作業 |
|---|---|
| 退避の成果物が `trusted = false` | T1 |
| 外の道具は旗の下だけ | U1 (Q6) |
| C ランタイムの旗と 2 回ビルドの一致 | CF・1cV |
| 出した IR の検査で違反 0 | IR |
| 確かめられない属性を付けない | A1 |
| C バックエンドが無い | CB (Q5) |
| N2 (-0.0 の符号) をネイティブで VM に合わせる | N2 |
| Option<MutexGuard> を返す関数で内部 panic しない | MG |
| panic と入口の Err の上限が 3 実行系で同じ | PL0〜PL3 |
| 適合試験の骨組み | CT |
| G11 の消費の表が .sig から作られ、記述子の試験が全取っ手と VM に広がり、食い違いが床にある | H1〜H8 |
| uncertain を増やさない | H9 |

## 4. 順番と並べ方

- **段 0**
  - 流れ 0B: 0F1 → [1a の締めの E1] → 0F2 (Q7 の後) → 0C → 0M
  - 流れ 0T: 0T1 → 0T2 → 0T3
  - 0P はいつでもよい。
- **段 1b**
  - 1bP、1bS (最初) → B5a (早く)。そのあと次の 3 つの流れ。
    - 流れ B2: B2-1 → B2-2
    - 流れ D3: D3-0 → D3-1 (0T2 の後) → D3-2
    - 流れ C: DV → C2a (D3-0 の後) → C2b → RN → CK → FZ
  - 全部入ったら rescore.py (0C の後) → 1bM (1a の締めの E1 の後)。
  - 1bM の後: B2-3 → D3-3 → 各規則の既定化 → B5b (B2-3 の後)。
- **段 1c**
  - 流れ T: 1cP → CF → CB (Q5 の後) → U1 → T1 → A1 → IR → PL2 → PL3
  - 流れ P: PL0 → PL1 (PL2 の前)
  - 流れ CT: CT (PL3・N2 の期待値を置く前)
  - 流れ N: N2・MG (いつでもよい。N2 の期待値は CT の後に spec/conformance へ写す)
  - 流れ H: H0 → H1 → H2 → H3 → H4〜H7 → H8 → H9
  - 最後に 1cV (1b の既定化の後)。
- **並べ方**
  - 段 0 の流れ・1b・1c は、触るファイルが主に別である。並べてよいのは、別の worktree と別の CARGO_TARGET_DIR のときだけ。
  - 次は直列に当てる。
    - cli.rs の check の流れ (0T2・D3-1・U1)
    - kir_llvm.rs (A1・IR・N2・PL2)
    - 共有の文書 (CHANGELOG・guarantees.toml・チートシートの日英・engine-matrix・explain・decisions/)
  - 1 つの作業ツリーなら全部を直列にする。
  - 1bM の最中 (ksn のバイナリを固定している間) は、測っているバイナリを作り直さない。
  - spec/language.md・spec/tools/ は D1 の流れが触っているので、この手順書の作業では触らない。

## 5. E1 の計画のまとめ

| 段 | 測定 | 比べる元 | 判定 |
|---|---|---|---|
| 0 | Rust 26 本 (または 27 本)・FFI の課題 (0M) | — | 基準線の記録だけ |
| 1b | 採点し直し: 規則ごと 6 本 + 全部入り。LLM: 切・c2diag (divlit つき)・全部入りの 3 回 | 採点し直しは同じ答案の切。LLM は取り直した切 | 閾値 (決定 9) を規則ごとと全部入りに当てる |
| 1c | 採点し直し 1 本 + LLM 1 回 (1cV) | 1b の全部入り | 採点し直しで、差は PL の文言だけを許す |

- すべて max_tokens 32000・26 課題 (FFI の課題は別)・2 モデル × 3 回で、数え方は e1_csv.py の列に従う。
- LLM の 1 回の測定は 26 × 2 × 3 = 156 本の答案で、修理 (`--repairs 3`) があるので呼び出しは最大 156 × 4 = 624 回になる。LLM の測定は 0M の Rust 1 回・1b の 3 回・1c の 1 回で計 5 回、最大 3120 回の呼び出しに、FFI の課題の 6 本 (最大 24 回) が加わる。採点し直しは LLM を呼ばない。
- pass@1 の標準誤差は、156 本の 1 回の測定でおよそ 4 ポイントある。別の日の LLM の測定どうしを 5 ポイントの閾値で比べないため、判定は採点し直しで行う。

## 6. 止まる条件と承認 (approval-queue.md に積む)

判定の決まり: 設計文書に推奨があって既定として採れるもの (1.1) は承認を求めず、6.2 に書いて decisions/ の 2 章に記録する。承認を求めるのは、2.2 の項目、推奨の無い決定、推奨どうしが両立しない決定 (上の文書を変えるものを含む)、公開アルファの利用者を壊して `ksn fix` の機械の移行が書けない変更、設計の主張が実物で成り立たないこと、同じ回帰を 3 回直せないこと (2.3) だけである。

### 6.1 承認を求めるもの

Q1〜Q9 は 2026-12-06 に利用者がすべて推奨どおりに承認した (docs/decisions/README.md の 4 章)。

| 番号 | 項目 | 推奨 | 止めている作業 |
|---|---|---|---|
| Q1 | 信頼の変換 2.7 :239・7.3 :659 は、下ろせない形をすべて誤りと読める。改修計画の決定 10 (:552) と自走の計画 :129 は、書き換え先のある 2 分類だけを誤りにする。上の文書を下の文書に合わせて直してよいか (1.1 では上の文書が勝つ) | 上の文書を決定 10 に合わせる。書き換え先の無い形を誤りにしても、弱い LLM には直す道が無い (LLM-7) | なし。11 行を誤りにし、残りを警告に留める実装はどちらの読みでも共通。「下ろし」の分類を誤りにする方向には進めない |
| Q2 | 正規形の 5 行 (52・163・168・199・215) は意味の選択 (panic の文言・解放の時点・腕の組み直し) が要り、`ksn fix` で移せない。既定の check の誤り (E9041) にしてよいか | 誤りにする。今も `build --release` では E9040、VM では退避している。文面は書き換え先の正確な形を示す。件数は 1bS の実測を添える | この 5 行を E9041 にすること (それまでは W9040) |
| Q3 | 戻り値が Result で、誤りの型が列挙型でない (std.io.Error などの構造体・String) ときの E4004 の主案。設計 (決定 17) は「誤りの列挙子があれば」としか書いておらず、推奨が無い | Result なら誤りの型によらず `checked_*(..).ok_or(<E の値>)?` を主案にし、列挙型のときだけ列挙子の名前を添える | C2a のこの場合だけ (それまでは `panics may` を主案にする) |
| Q4 | 決定 16 は「件数 0 の理由から誤りに切り替える」と「手で分ける診断は出さない」を両方書く。コーパスに無いだけで件数 0 の理由を誤りにすると、新しい答案で手で分けさせる誤りになりうる | 文のとおり、fold_floor で件数 0 の理由は誤りにする。fold_floor の理由は fold の見送りの分岐ごとに置き、行を消すのは fold がその分岐を畳めるようにしたときだけにする (コーパスに無いだけの理由は 1 以上で残す) | B2-2 の「件数 0 の理由を誤りにする」切り替えだけ (W0020 と fold_floor は進める) |
| Q5 | C バックエンド (`--backend c`) の廃止。公開の文書 (tutorial の日英・engine-matrix など) にある CLI を壊し、機械の移行が無い | 設計 (改修計画 段 1c の F8・決定 18) どおり消し、`--backend c` は E9040 で `--backend llvm` を案内する。CHANGELOG に廃止を書く | CB |
| Q6 | 旗 `--untrusted-toolchain` なしの外の道具の環境変数 (KSN_CLANG・KSN_CLANG_ARGS・KSN_CODEGEN・KSN_LINKER・KSN_SYSROOT・KSN_WASM_LD・KSN_THREAD_MAIN) を効かなくする。公開の文書 (tutorial・チートシートの日英) にある使い方を壊し、`ksn fix` で移せない。効かなくする形は、警告して無視するか、E9044 で止めるか。macOS 向けは段 5 で sysroot を固定するまで常に旗が要る | E9044 で止め、文面で変数の名前と旗を案内する (黙って無視すると ASan などの試験が素通りで通る)。リポジトリの使い手 (試験 17 か所・fuzz.py・native_vs_interp.py・release.sh・macos_target.rs) は同じコミットで直す | U1 の切り替え (それまでは警告して今どおり読む)。段 1c の終わりの条件「外の道具は旗の下だけ」 |
| Q7 | FFI の課題の fixture の `[trusted]` の項目と hash・lock を、AI が書いて (`ksn lock --accept`) コミットしてよいか。設計は名前と項目を人だけが書くとする (チートシートの lock の説明、approvals.rs:2、想定例 :572) | bench の fixture に限って認める。効くのは評価の一時パッケージの中だけで、利用者のコードに届かない。作り直したら差分を CHANGELOG に書く。人が承認したい場合は、利用者が fixture の中で項目を書き、`ksn lock --diff` と `--accept` を打つ | 0F2 の fixture のコミット (それまでは 0F1 だけを進める) |
| Q8 | 設計 (改修計画 段 0、trust-overhaul.md:113) は FFI の課題を段 1a・2a の測定の前にあるものとしているが、1a の締めの E1 は FFI の課題なしで回っている。1a の門をこの 26 課題で閉じてよいか | 閉じる。1a の前の ksn は `[trusted]` を読めないので、FFI の課題の段 0 の側の値はどのみち取れない。FFI の課題は 1a のバイナリで基準線を取り (0M)、1b から比べる | なし (1a の締めの判定は 26 課題で出し、答えで注記を変える) |
| Q9 | 適合試験 (spec/conformance) の期待値の正本を、仕様書 (spec/language.md) の例と共有するか。wasm を対象に含めるか (改修計画 D2 の利用者が決めること。推奨が無い。C は CB で消える) | 今は共有せず、適合試験を期待値の正本にする。仕様書の例は doc_examples.py で通るかだけを見る。wasm は今は入れない。D1 の仕様書が入ったときに決め直す | なし (推奨の形で進め、後から共有・追加できる) |
| Q10 | (条件つき) 試験の本体を D3 の根に足して、check の時間が 1 割以上延びた場合 (改修計画 D3 の利用者が決めること「check の時間の増え方を許すか」。推奨が無い) | 測った数を添えて許すかを聞く | D3-3 の根の追加だけ |
| Q11 | (条件つき) 1bM で、文面か fix を 2 回直しても閾値を超えた規則 (決定 9 の「2 回直しても超えるなら利用者に戻す」。noweaken が最も当たりやすい) | 既定にしない。規則と測った数を添えて聞く | その規則の既定化だけ |
| Q12 | (条件つき) H4〜H7 で、閉じる順や意味を変えないと直せない漏れが見つかった場合 (設計の主張が実物で成り立たない) | 見つかった時点で中身を添えて聞く | その漏れの直しだけ |
| Q13 | (済、2026-12-06) 0T3 の結果が信頼の変換 2.13 の「今の状態」と違った場合 | 違いは無かった (g13-term-stats.md) | なし |

### 6.2 承認を求めずに既定として採ったもの (decisions/ の 2 章に書く)

- B1 の章 (設計_書き方は1通り.md:195) は、決定 8 の推奨 (名前付けと抽象化だけを自由にする) を既定として採る。決定 8 を超える所は段 3 の B3 の前に見直す。
- Option の E4004 の主案は 1.1 で match の `return None` にした (上の 3 本がそろっている)。下の文書 (想定例 :420・:424・U8) を直す。`?` にするなら上の文書を変えることになるので、そのときだけ聞く。E2079 (☆) を入れるときに見直す。
- from_entropy は切り替え rn で他の規則と同じく測る (改修計画 段 1b :459 のとおり。下調べの「切り替えなしの例外」は採らない)。
- noweaken が閾値を超えたときは、決定 9 のとおり文面と fix を直して測り直す。2 回超えたときだけ Q11。
- 行 150 (所有物を持つ ok_or) は、正規形を下ろしに合わせず下ろしを直す (決定 10・矛盾 8)。
- 1b の切り替えは `KSN_1B` の 1 つにした。符号は E9041 (D3)・E9042 (IR)・E9044 (道具)・W0020 (fold)。E9043 は user-drop.md の予約。
- 依存の関数は D3 で誤りにしない。総称の関数は知らせるだけ (決定 10)。`--allow-unlowerable` は旗だけで、環境変数は作らない。
- fixes_for は E4001・E4002 の案を LSP と JSON に残す (人が選ぶ明示の操作と読む)。EXPW の行は作らない。
- E1 の規則ごとの判定は、1a の 1 回目の答案の採点し直しで行う。LLM の測定は文面が効く規則と全部入りだけにし、切の側は新しいチートシートで取り直す。
- A1 で属性を外したことによる性能の差は、決定 18 の推奨どおり受け、perf/README に記録する。段 3・5 で検算した事実から付け直す。
- debug の native も `trusted = false`。KSN_SYSROOT を使うクロスビルドの成果物も常に `trusted = false`。publish の拒否は記録だけ (配るのはソースだけ)。KSN_THREAD_MAIN も旗の下に置く。
- 決定 44 (panic・102・exit の経路は G11 から除く) と決定 50 (G11 は Linux の VM とネイティブで確かめた範囲を主張し、Windows は台帳の status に「未」と書く) を既定として採った。
- 1c の E1 の差は PL の文言だけを許す。FFI の課題の分母は 26 と 27 を分ける。
- 1c の N2 と Option<MutexGuard> は改修計画 段 1c :465 のとおり 1c で直す (trust-overhaul.md に写す)。

## 7. 移行の表

| 変更 | 壊れるもの | 移し方 | 機械で移せるか |
|---|---|---|---|
| B2 | 文字列のある行の `_名前` の腕など (約 222 行 + tests/data 236 行【推】)。spec/stdlib・bench/tasks_large・perf・文書の ksnl ブロックも | `ksn fmt` | 移せる |
| B2-2 | 畳めない長い行 | W0020 だけ (受理は変えない。誤りへの切り替えは Q4) | — |
| D3 (fix の 5 行と 198) | コーパスの件数は 1bS で実測 | `ksn fix` (D3-2) | 移せる |
| D3 (正規形の 5 行) | 同上 | 文面の書き換え先を手で当てる | 移せない (Q2) |
| D3-0 | 無し (受理を増やす下ろし) | — | — |
| DV | 正のリテラルで割るだけの may の関数が E4025 | `KSN_FIX_ONLY=E4025 ksn fix`、.sig、`ksn lock` | 移せる |
| C2a | 文面だけ | — | — |
| C2b | `ksn fix` が効果と panics を広げなくなる | `ksn fix --weaken` | 移せる |
| RN | from_entropy を never の関数から呼ぶ所 (リポジトリ 0 本) | `ksn fix --weaken` | 移せる |
| CK | size_of を使う const の値が変わる (第 2 案なら E4024 になりうる) | 件数を数えて手で直す | 件数次第 (1bM で測る) |
| CB | `--backend c` | `--backend llvm` か既定 | 移せない (CLI。Q5) |
| U1 | 外の道具の環境変数を使うビルド | `--untrusted-toolchain` を足す | 移せない (Q6) |
| T1・A1・IR・N2・MG・H | 無し (A1 は性能だけ。N2 はネイティブの -0.0 の符号が VM に合う) | — | — |
| PL | 256 バイトを超える panic・check.eq の文言を照らす試験 | 期待値を直す | 試験だけ |
| 0F2 | fixture の lock と hash (段 2b の lock 版 4・`.ksn` への改名で) | `ksn lock --diff` / `--accept` で作り直す (Q7 の答えの形で) | 段 2b の移行の表に入れる |

## 8. 批評で当てなかったもの

批評 23 項目は HEAD 9544af76 の実物で確かめ、次の 3 つを除いて当てた。

- **批評 8 の「警告を出して無視するのは設計どおりで承認が要らない」**: 当てなかった。KSN_CLANG・KSN_SYSROOT などは公開の文書 (docs/tutorial.md と en、チートシートの日英) に書いてあり、無視するだけでもそれを使う利用者のビルドが変わり、`ksn fix` で移せない (2.3 の止まる条件)。設計が決めていても止まる条件は外れないので、答えまでは警告して今どおり読み、Q6 は「無視か E9044 で止めるか」に絞ったうえで、効かなくすることそのものの承認も含めた。批評 8 の残り (Q6 の問いの絞り方、release.sh の aarch64 のクロスビルドが常に `trusted = false` になることを T1 と 6.2 に書く) は当てた。批評 16 (CB) も同じ扱いにそろえた。
- **批評 17 の「native_lowering_warn.rs の既存の 6 本」**: 数を当てなかった。`#[test]` は 5 本である。回帰として回す手順は当てた。
- **批評 3 の参照「trust-overhaul-open.md の run :122」**: 場所を当てなかった。指摘の行は trust-overhaul-open.md:26 にあり、そこが引く trust-overhaul.md:122 は今は段 1a の行である (段 1c は :131-135)。実装の作業 (N2・MG) を足すことと照合表の行は当てた。

批評 12 は、直し (std では書けない C の関数を fixture に置く) を当てたうえで、依存の `[native]` が根からリンクされるかを先に確かめ、されない場合の代わり (使ったかを記録する) を足した。段 1a の裁定 1 で「依存の `[native]` はリンクされない」と確かめてあり、そのままでは置けないことがあるためである。

---
確かめていないこと: この文書を作る間、ビルド・試験・ksn は 1 度も動かしていません。件数は grep の見積もりで、B2・D3 のコーパスでの実数は 1bS と B2-2 で初めて測れます。次の点もまだ確かめていません。
- 依存の `[native]` の C のソースが、根から使ったときに VM とネイティブでリンクされるか (0F2 の最初に確かめる)。
- 閉包の中の演算で E4004 が出るか。
- KIR の型の下ろしを Lw なしで呼べるか (CK の第 1 案)。
- `KSN_DUMP_KIR` の文面に行の情報が載るか。
- 1a の E1 をどのチートシートで取ったか (1a の CHANGELOG とコミット文からの推定では、DV・C2a の前の文)。
- kir_llvm.rs:2315 の Wrap の除算に実際に届くか。
- 256 バイトを超える panic を照らしている既存の試験の数。
- -Wall で C ランタイムに警告が出るか。
- 属性を外したときの性能の差。
- VM が ulimit の下で使う記述子の数。
- `p.sigs` の鍵の形。
- N2 のネイティブの min・max の下ろしの場所と、Option<MutexGuard> の内部 panic の正確な場所。
- 1c の行番号のうち cli.rs:6176・:6497-6509・:6526-6538 は「付近」までしか照らしていない。

E9041・E9042・E9044 と W0020 が空いていることは、explain.rs と docs・spec・bench・tests の grep で確かめました (E9043 は user-drop.md:27 の予約)。
