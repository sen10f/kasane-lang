# 段 2a・段 2b・段 2 の直後の実装の手順書

自走の計画 (trust-overhaul.md) の段 2a (細分化の 22 葉)・段 2b (`[allow]`・`[scope]`・lock 版 4・`.ksnl` → `.ksn` の改名)・段 2 の直後 (範囲の実行時の強制と G14) を作業に割ったもの。2026-12-06 に、設計 6 本 (信頼の変換 2.2・2.13・2.14・3.5・7.3・8 章、改修計画 A1〜A8・段 2a・2b・段 2 の直後・5 章、エフェクトの細分化 0〜7・11 章、入力言語と拡張子 7 章) と、実物の下調べ 3 本 (効果の表と推論・lock と toml と全権の印・実行時と ui と G14) から作った。書き方は stage1a-steps.md・stage1bc-steps.md と同じである。

行番号は HEAD a5f4fc0f で照らした (stage0/src は cc7e4ff6 と同じ。a5f4fc0f は文書だけのコミット)。この文書を書いている間も、同じ作業ツリーで段 1b (1bS の `rule1b.rs`・`d3_table.rs`、cli.rs・check_cache.rs の変更) が進んでいる。cli.rs・check_cache.rs・effects_exact.rs・fixes.rs の行番号は 1b・1c の後に必ず照らし直す。止まる条件 (6 章) は approval-queue.md に積み、答えを待つ間もその項目に依らない作業は進める。

前提にする利用者の決定:
- 2026-12-03: 保証を G11〜G14 に広げ、G14 (能力の実行時の強制、Linux) を段 6 から段 2 の直後に前へ出す (信頼の変換 8 章の 43)。
- 2026-12-06: ui の C の橋 (ウィンドウ・入力・IME・GPU・フォント) を std へ移して `std.display` にし、ui は safe な Kasane だけにする。GUI のアプリは `io.display` を宣言するだけで全権の依存を経ない (decisions/README.md の 4 章)。この手順書では段 2a の EF16 に置く。
- 2026-12-06: 段 0 の残り・1b・1c の Q1〜Q9 をすべて推奨どおりに承認 (同上)。とくに Q6 (外の道具の環境変数は E9044) と Q9 (適合試験は仕様書と期待値を共有しない) は、この段の網に効く。
- 2026-12-06: ビルドと試験のスレッド数はこの目標の間 32 (approval-queue.md:8)。

## 0. 待つ必要

段 2a の実装は、**段 1c の区切り (1cV) が済んでから**始める。理由は 3 つある。
- 1 つの作業ツリーでは全部を直列にする (stage1bc-steps.md の 4 章)。2a は cli.rs・effects_exact.rs・fixes.rs・spec/stdlib・kir.rs を広く触り、1b・1c の作業と同じファイルに当たる。
- 段 2 の網を 1b・1c が作る。「KIR を変えない束」の網は 1b の B5a (fmt・fix の差分試験)、「KIR・出力を変える束」の網は 1c の CT (適合試験) と engine_compare である (信頼の変換 7.3 の段 2 の網)。
- 2a の E1 の比べる元は 1c の締めの E1 (`--tag e1-1c`) である。

待たずに始めてよいもの (触るのは文書と測定だけ):
- 2P (下の文書を直す)。
- R0a (カーネルの Landlock の ABI と LSM の有効を測ること。コードを足さない。WSL2 と CI で 1 行の C か python で確かめる)。結果が Q22 に当たるかを早く知るためである。
- EF16 の下調べ (ui の C の 22 関数を std の名前に写す表を作る。ファイルは書かない)。

段の中の待ち:
- **段 2b は 2a の区切り (2aV) の後**。lock の効果の欄は 2a の EF12 (KIR の効果の表) から作り、比べ方 (L4) は 2a の葉の表の版を使う。
- **段 2 の直後は作業ごとに待つ**。R0 のカーネルの測定はいつでも、R1〜R5 は 2b の L2 (`[scope]` の書式) の後 (範囲の表を lock に頼らず根の kasane.toml から作る間)、R6・R7 は L5 (lock の `effects`) の後、R0 の強制ありの実測は R7 の後、R8 は 2bV (`e1-2b` の答案) の後。段 3 と並べてよいが、段 3 の受理を変える作業 (段 A・`.ksnr`) と同じ PR にしない (改修計画 :490)。
- 6 章の承認に当たる部分。それぞれ他の部分は進める。

### 0.1 全体で守ること

- **1 作業 = 1 コミット**。回帰試験を先に足し、直す前に落ちることを確かめる。CHANGELOG と guarantees.toml は同じコミットで直す。コミットの前に `git branch --show-current` を確かめ、`CLAUDE.md` は含めない。
- **束を分ける** (改修計画 段 2a の網、信頼の変換 7.3)。各作業の見出しに【不変】(KIR を変えない束) か【変】(KIR・出力を変える束) を付けた。
  - 【不変】の網: B5a の差分試験で「uses の欄と効果の注釈を伏せた KIR が前後で一致する」、`ksn test --both` と engine_compare が前後で一致する、効果の差分が細分化 6.3 の旧い表と新しい表の対応で全件説明できる。
  - 【変】の網: 作業ごとに「意図した差の一覧」(どの試験のどの出力がどう変わるか) を先にコミットの本文に書き、コーパスの VM とネイティブの実行結果 (標準出力・終了コード・panic の行) の前後の差を照らし、一覧に無い差を 0 にする。適合試験 (1c の CT) と engine_compare も回す。
- **影で回してから既定にする** (改修計画 段 2a の入れ方)。
  - 隠しの環境変数 `KSN_2A=shadow` を 1 つ置く。立てると、新しい表 (版 2) の葉の推論を走らせ、関数ごとに `D2A\t<ファイル>\t<鍵>\t<版 2 の葉>\t<出るはずの符号,…>` を stderr に出す。ヘッダ・診断・受理は変えない。
  - `KSN_2A` の値を check のキャッシュの鍵に混ぜる (1b の `KSN_1B` と同じ所。rule1b.rs の作りに合わせ、同じ関数で混ぜる)。
  - 測る間だけの道で、文書には出さない。既定にするコミット (EF4) で消す。旧い表へ戻す道は残さない。
  - WSL の ksn を Windows の Python から呼ぶときは `WSLENV=KSN_2A/u:KSN_1B/u:KSN_CHECK_CACHE/u` で渡し、最初に 1 課題で D2A の行が出ることを確かめる。
- **葉の表の版**: 今の 11 個の名前を版 1、22 葉を版 2 とする。版は 1 つの定数 `EFFECT_TABLE_VERSION` に置き、lock 版 4 の `effect_table` に書く (2b)。
- **移行は一度に移る** (細分化 6.5)。stdlib・apps・ui・selfhost・examples・tests/data・bench の参照解を、EF4 の 1 つの束で新しい葉に書き直す。少しずつ足さない。
- **診断の符号の割り当て** (explain.rs とリポジトリ全体の grep で空きを確かめた。stage0/src の E40xx は E4001〜E4026 が使用中。E4027〜E4031 は 設計_書き方の想定例.md の U18 (:1113) が同じ中身に仮に置いた番号で src には無いが、混同を避けて使わず、下の割り当てを採る (想定例の番号は 2P で直す)。E90xx は E9045〜E9049・E9065〜E9069 が空き。E9041〜E9044 は 1b・1c が使う)。

| 符号 | 使う所 | 中身 |
|---|---|---|
| E4032 | EF1・EF5 | uses・効果の並びに親の名前 (`io.fs` など) を書いた。fix は本体から葉を求め直して置き換える |
| E4033 | EF1 | 未知の効果名。表から近い名前を候補に出す |
| E4034 | EF10 | `uses .. panics ..` の欄の無い extern。fix は埋めない。link 名・記号名と 22 葉の一覧を示す |
| E4035 | EF17 | 効果の決まらない呼び出し (D5 の uncertain)。依存として読まれるパッケージで誤り、根の `ksn check` では警告 |
| E4036 | EF9 | 省略形の `Fn*` 境界 (効果実引数の省略。今は E0002 の制限つきで受理)。fix が `EF`・`PF` を書き出す (想定例の仮 E4030) |
| E9045 | L3 | `[allow]` の上限を超えた依存。`--accept` でも通らない |
| E9046 | L2 | 範囲を付ける葉を `[allow]` で許したのに `[scope]` に同じキーが無い |
| E9047 | L2 | `[allow]` に性質の葉か未知の葉を書いた。fix が消す (性質の葉) |
| E9048 | L1・L5 | lock の版が 1〜3、または lock の ksn の版・stdlib の hash・葉の表の版が今と違う。`ksn lock --upgrade` に案内する |
| E9049 | L10 | `.ksnl` が残っている、または同じモジュールの `.ksnl` と `.ksn` が両方ある。fix が改名する |
| E9065 | EF12 | pub の関数のヘッダの効果と KIR の検査が出した効果が食い違う (処理系の不具合) |

- 全権の印の行と、`[scope.<依存>]` の「段 5 の後で強制」の知らせは、今の unsafe_report.rs と同じ `note:` の行にし、符号を持たない (ベンチの診断の数を変えない)。
- `~` と `~/tmp` の直下に `kasane.toml` を作らない。

### 0.2 上の文書どうしの食い違いの解き方

1. **移行の fix と C2b (`--weaken`)**: 1b の C2b の後、`ksn fix` は `--weaken` なしに効果を広げない。葉の移行では、親を葉に写す E4032 の直しは広げではない (同じ能力を細かく書くだけ) ので `--weaken` なしで当てる。新しい表で初めて要る性質の葉 (Atomic の `state`、ビルダーの `alloc`) は E4001 になり、`--weaken` が要る。リポジトリの移行 (EF4) と公開の利用者の移行の案内は、どちらも `ksn fix --weaken` を 1 回打つ形にする (人が打つ明示の操作)。ベンチの `ksn fix` には今どおり `--weaken` を付けない。
2. **全権の印の関数単位の推移をどこで数えるか**: 細分化 7.6 は「D5 で来た葉に申告の印が移る」と書き、信頼の変換 2.2 の 7 は効果の正を検算した KIR に置く。KIR (origin の属性がある) の呼び出し図で数え、インスタンスの無い総称の pub の関数だけは TAST の解決 (effects_exact と同じ) で数えて「宣言 (検算なし)」の印を付ける (EF11)。
3. **spawn の子の環境の `[scope]` の名前**: 細分化 4.4 と改修計画 :163 は段 2a で基本の組と `[scope]` の env.vars の名前を渡すとするが、`[scope]` は 2b で入る。2a の EF13 は基本の組だけを入れ、`[scope]` の名前を子に渡すのは `[scope]` を読めるようになる L2 と同じ段の L2b で足す (R4 の getenv の照合とは分け、名前が子に渡らない期間を 2a の区切りから 2b の L2 までに限る)。
4. **G14 の表の置き場**: 信頼の変換 2.14 は表の hash を証明書に載せるが、証明書は段 3 で入る。段 3 までは 1c の T1 の `.ksn-trust` に `confine = "<表の hash>"` と `confine_abi = <n>` を書き、段 3 で証明書へ移す (R6)。
5. **abort の終了コード** (細分化 5.5): 木走査 134 と LLVM 101 が違う。木走査は段 5 で消えるので、VM とネイティブの 101 にそろえる (EF15)。

## 裁定 (実物で確かめた前提)

【推】は grep の見積もりで、ksn を動かしていない。

### 段 2a
1. **効果名の一覧は 3 か所、名前の直書きは約 20 か所あり、検査する表は無い。**
   - 一覧: spec/grammar.ebnf:61-62 (`effect_name`、11 個)、kir_lower.rs:2551 (`ALL_EFFECTS`、9 個。suspend と io が無い。使う所は :841)、lsp/feat.rs:283 (補完、8 個。rand・env・suspend が無い)。
   - parser.rs:463 の `effect_set` は名前を検証しない。**未知の効果名は今どこでも拒まれない**。
   - 直書き: kir_lower_task.rs:77、kir_lower_sync.rs:753・:773、kir_suspend.rs:683・:693-694・:796・:799・:836、kir_axioms.rs:48・:51・:71、kir_debug.rs:175、check.rs:745・:5377、tast_rules/borrows.rs:1344、types.rs:6213・:6215、kir_term.rs:79・:126-134、kir_lower_thread.rs:281 (`sites_uses` が suspend を外す)。policy.rs:119 の枠の `effects` も名前を検証しない。
2. **包含の前方一致は 2 か所、約めは 2 か所に写しがある。**
   - check.rs:406-411 の `covers` (呼び出し元 14 か所: check.rs:1284、infer.rs:148、tast_rules の captures.rs:107・:145・:193・:219、effects_conv.rs:33・:239、effects_exact.rs:24・:279、effects_inst.rs:32・:261、impl_sig.rs:538、types.rs:6177) と lockapi.rs:95-97 の `covered`。
   - effects_exact.rs:21 の `reduce` と、infer.rs:148 の同じ処理。
   - 表に包含 (io.handle) を入れるときは、この 4 つをすべて表の 1 つの関数に寄せる。
3. **uncertain (D5)** は effects_exact.rs:71-216 で 16 種類。extern は :117-120。`KSN_D5_STATS` は :263-264、E4025 は :296。tests/uncertain_floor.json の今の数は stdlib 50 (extern 22・callee-unresolved 23・effect-var-callee 5・同 type-param 5・ambiguous-methods 2)、apps 31 (extern 16・effect-var-callee 14・同 fn-value 14・ambiguous 1)、ui 48 (extern 46・dyn-method-missing 2)、selfhost 0、examples 47 (extern 38・effect-var-callee 6・同 fn-value 6 ほか)。**extern が 122 件で最大**。EF10 と EF16 で消え、残りは A8 (EF9) と解決できない呼び出し。
4. **効果多相の省略形**: program.rs:118 の `elide_fn_effects` (呼ぶのは :292)。:148 で `E$F`・`P$F` を作り、:152-163 で境界・総称・uses・panics に足す。
5. **extern**: 構文 grammar.ebnf:48-49 に uses が無い。headers.rs:230 の extern_header、program.rs:475-490 で Def を作るが uses は空、登録は :804。check.rs:65-66 の `is_unsafe_only` が extern の呼び出しに unsafe を求め (E5003/E5001)、types.rs:5759-5764 で extern の呼び出しの効果検査を黙らせている。
6. **診断と直し**: E4001 は tast_rules の captures.rs・effects_conv.rs・effects_inst.rs (一覧は tast_check.rs:78・:92)。E4021 は check.rs:1311・impl_sig.rs:539・:546。E4025 は check.rs:1314・impl_sig.rs:551・effects_exact.rs:296。fixes.rs の E4025/E4020 は :620 (:624 の正規表現で `uses [..] panics ..` を書き換える)、E4001 は :716、E4002 は :740。
7. **KIR の効果の検査** (kir.rs)
   - Func は :1140-1158、`origin` は :1155 (段 1a で入った)。生成の補助の表は Module.gen (:1228)、`is_gen` (:1237)。下ろし側は kir_lower.rs:162 の `GEN`。
   - verify_func は :2589。命令ごとの照合は `f.uses` を直に見る 19 か所: HeapAlloc・Realloc→alloc (:2990・:2998)、Write→io.console (:3033)、Net*→io.net (:3045・:3057・:3139・:3302)、Proc→process (:3091)、FsCreate/Open/Exists/Remove/Close/Flush/Sync→io.fs か process (:3116・:3128・:3185・:3223)、FsSys→io.fs (:3197)、FsRead/FsWrite→io.fs か process か io.console (:3235-3237)、RandFill→rand (:3248)、Env*→env (:3260・:3268)、TimeNowNs→time (:3294)、Exit→process (:3327)。
   - Call は :3388-3416。CallIndirect は :896 に `uses`・`may` の注釈を持ち、:3417-3430 で照らす。FnPtr (:891)・FnAddr (:893) の結果は Ty::Ptr。
8. **stdlib の効果の数** (spec/stdlib の .sig 33 本・.ksnl 24 本。ほかに .ksnh 8 本): alloc 20/104、io.net 28/18、io.fs 26/15、process 24/0、thread 11/0、io.console 7/5、time 4/9、suspend 4/3、env 3/0、rand 2/0、裸の io 0。効果の欄の外の `<[io.*]>` は 25 個 (std/io.sig 8・fs.sig 5・net.sig 5・tls.ksnl 5・http.ksnl 2)。lockapi の比較はこれらを効果として見ない (裁定 14)。
   - core/sync.sig のアトミック 17 個はすべて `uses []`。std/process.sig:24-38 の Command のビルダーはすべて `uses [process]`。std/fs.sig の Dir・WriteDir (:13-15・:23-26・:32-33) は型は分かれているが、効果はすべて `[io.fs]`。
   - core/ffi.sig:1 の trampoline は、返す関数ポインタが `uses [] panics never` で、関数自体は `uses [E] panics P`。細分化 7.5 の「返す型に uses [E] panics P を残す」は EF8 で直す。
   - std/tls.ksnl:284-288 の `ctx_default_ca` は `uses []` のまま :52 の extern (SSL_CTX_set_default_verify_paths) を呼ぶ。SSL_CERT_FILE の getenv はリポジトリに無く、OpenSSL の中で読まれる【推】。io.fs.read と env.vars の漏れである (EF14)。
9. **利用側の uses の今の名前の延べ数**【推、1 行の正規表現】: apps (alloc 273・io.fs 117・time 39・io.net 37・io.console 36・rand 32・env 23・thread 10)、ui (alloc 218 ほか。`Read/Write<[io.*]>` 25)、selfhost (alloc 684・io.console 100・process 76・io.fs 32・env 20)、examples (alloc 1435・io.net 266・io.fs 226・io.console 112・time 99・suspend 33・thread 28・env 7。`Read/Write<[io.*]>` 275)、bench の参照解 36 課題で 29 関数。裸の io は 0。
10. **全権の印は今パッケージ単位だけ**: unsafe_report.rs:136-185 の `full_power` (Mark は :124、`note:` の行は :201、report は :215-217)。関数単位の推移と process.spawn の印は無い (stage0/src に `process.spawn` の語が無い)。
11. **spawn の子の環境**: sysrt.c:2013-2030 の build_env は clear でなければ environ を全部写す (proc_cmd :1964、clear は :1996)。posix_spawnp は :2130。Windows は build_wenv :2230・spawn :2308。VM は vm/run.rs:1780 の proc_op (env_clear :1840、spawn :1871)。
12. **ui の C の橋** (ui/kasane/native/)
    - ksnui_gpu.c 922 行 (wgpu。PNG は自前の書き出し :134-277)、ksnui_plat.c 165 行 (SDL3)、ksnui_text.c 121 行 (FreeType・HarfBuzz)、ヘッダ 4 本。公開の C の関数は 22 個 (plat 9・gpu と png 10・text 3)。ksnui_plat.h:69-80 で clipboard_get・clipboard_set・cursor_set の宣言が二重。
    - extern は ui.gpu.ksnl:28-46 (10)・ui.plat.ksnl:44-54 (6)・ui.platform.ksnl:37-49 (7。plat と 3 つ重なる)・ui.text.ksnl:35-39 (3) の 26 個。ほかに golden/src/golden.ksnl と smoke/src/smoke.ksnl に 11 個ずつ。
    - ui/kasane/kasane.toml は `[unsafe] modules` 6 個・`native = true`・`[native] static = ["native/libksnui.a"]`・dynamic 9 個 (wgpu_native・vulkan・dl・m・pthread・ksnui・SDL3・freetype・harfbuzz)。アーカイブは ui/kasane/native/build.sh だけが作る (wgpu-native 29.0.1.1 を sha256 で固定して取る)。ksn はアーカイブを作らない。
    - ui (C の橋を持つ本体 ui/kasane) を引くのは examples/ui_demo (`[trusted]` に ui の 3 項目の hash を持つ、リポジトリで唯一の `[trusted]`) だけ。stage0/tests/data/ui_parity/drv_* と examples/tutorial_ui は小パッケージ (ui_event・ui_layout・ui_tree) だけを引く。apps は ui を引かない。
    - `[unsafe] modules` は ui.gpu・ui.plat・ui.platform・ui.platform_test・ui.render・ui.text の 6 個で、ui.platform_test.ksnl:14 にも unsafe ブロックがある。
    - 試験: stage0/tests/ui_parity.rs:38-50、packages.rs:633。ui/tools/run_golden.sh (6 場面を VM とネイティブで描いて ui/golden/linux-llvmpipe と比べる) は CI からもスクリプトからも呼ばれていない。
13. **std が C を使う形は 2 つ**: (a) extern で共有ライブラリを直に引く (std/tls.ksnl:34-80 の 24 個。link は `libssl.so.3:…` と `libcrypto.so.3:…`。std だけに許す例外は check.rs:853。stdlib の extern はほかに core/panic.sig:1 の rt_panic だけ)、(b) .sig の intrinsic を kir_lower_*.rs が `@ksn_rt_sys_*` に下ろし、sysrt.c に実体を置く。build.rs:222-299 は kir_rt.c と sysrt.c をビットコードにして埋め込むだけで、ネイティブでは cli.rs:6167-6188 が `.rt.c`・`.sys.c` を書き出す (IR に `@ksn_rt_sys_` があるときだけ sysrt)。VM は sysrt.c を使わず、extern は vm/cabi.rs:50-51 → ffi.rs:83 → ffi.rs:56-77 の dlopen で引く。

### 段 2b
14. **lockapi の効果の比べ方** (lockapi.rs)
    - `split_effects` (:67-81) はヘッダの 1 行目の ` uses [..]` とその直後の `panics X` だけを切り出す。`effect_change` (:107-120) は残りの字面・行数・2 行目以降のどれかが違えば None (= E9061)。uses の無いヘッダも E9061。
    - そのため、細分化 6.3 の指摘どおり、`impls std.io.Write<[io.fs]>` を `[io.handle]` に書き換えると E9060 の手前で E9061 になる。
    - compare (:137-191): E9060 は :151・:158・:170・:171・:184、E9061 は :166・:173、E9062 は :154・:161・:165・:172・:186。`covered` は :95-97、`lock_marks` (前の全権の印を lock から求める) は :233。
15. **lock の版**
    - tomlstrict.rs:71 で正規形にする版は 1〜3。[[package]] のキー (L1) は :418 の 9 個 (name・source・registry・repository・version・hash・deps・unsafe_modules・native_libs)、知らないキーは :430-437 で E9007。emit_lock は :496 (順のコメント :510-511)。
    - 版を決める式は cli.rs:4268・:4619・:4752 の 3 か所に同じ形で重複している (git か registry の依存があれば 3、無ければ 2)。版 4 にするときは 1 つの関数に寄せる。write_lock_v2 は :4287-4336。
    - リポジトリの kasane.lock は 79 本: 版 1 が 57 本 (hash なし)、版 2 が 22 本 (hash あり)。版 3 は 0 本。
    - 試験: lock_v2.rs (`version_1_locks_are_read_and_upgraded` :345、G1・G2 の門 :245・:395・:429)、lock_v3.rs (:121〜:334 の 12 本)、tomlstrict.rs の中の `version_2_lock_is_canonical_and_a_fixpoint` (:590)。
16. **kasane.toml**
    - 最上位の表は project.rs:585 の `["package","dependencies","unsafe","native","trusted"]` だけ (:583-588)。
    - tomlstrict.rs:174 (コメントの割り当てで知っている節)・:181-188 (キーの表)・:239 (節の順: package・unsafe・native・trusted・dependencies)。`[allow]`・`[scope]` を足すにはこの 5 か所と validate_manifest (project.rs:357-) を同じコミットで直す。
    - **`reviewed_from` は今、明示で拒まれる** (project.rs:571 の E9012、tomlstrict.rs:644-650 の試験)。L6 でこの分岐を外す。
    - `trusted_of` は project.rs:300-311。`write_trusted` (承認が hash を書く) は cli.rs:4627 付近。
17. **cmd_lock** (cli.rs:4344-): `--accept` :4361・`--all` :4362・`--diff` :4363・`--upgrade` :4364 はある。トークンは :4577-4579、門に掛かるのは E9060・E9063・E9064・pending (:4580)、全権の印の増加の E9060 は :4428-4440。
18. **`.ksnl` の改名の規模**: 追跡されている `.ksnl` 2334 本・`.ksnh` 146 本・`.ksn` 0 本。stage0/src で `ksnl` を含む行 223 行 (うち `.ksnl` を含む行 156 行。`ksnl` での内訳は cli.rs 49・project.rs 34・lsp.rs 29・ksnh_sync.rs 14・refactor.rs 13・bindgen.rs 13・ksnh.rs 12・cli/check_text.rs 9・bindgen_c.rs 7)、拡張子の字句 `"ksnl"` 18 行。stage0/tests は `ksnl` で 109 ファイル 791 行 (`.ksnl` で 106 ファイル 711 行)。読む集合とハッシュする集合は今も別々の場所にある (project.rs:622・:633 の walk_files、:1039 の try_package_hash、:1222 の unsafe の面、cli.rs:5073-5081 の copy_distributed)。`Source.ksnl` という欄の名前 (project.rs:124) も対象。入力言語 7.1 の数 (2,302 本) は古い。
19. **G13 の部品は段 0 で入っている**: kir_term.rs (`judge` :49、`KSN_TERM_STATS` :10-11)、`recursive_keys` は kir_opt.rs:405 で `pub(crate)`。閉路は DFS の後ろ向きの辺で取っていて、支配を見ない (段 0 の 0T1 の shortcut。2b で支配の検査に替える)。基準線は tests/term_baseline.json (門は 2b)。

### 段 2 の直後
20. **実行時の取得の実体**
    - sysrt.c: open :178 (:186 で O_CREAT|O_TRUNC・O_APPEND・O_RDONLY)、remove :205、rename :221、mkdir :238、rmdir :253。beneath_open :362 は :379 で RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS を付けて openat2 (:380)、入口は openbeneath :391・writebeneath :400。connect :709、listen :728、connect_timeout :969、resolve :1078 (getaddrinfo :1089)、udp_bind :1112、host:port を解く共通の関数 :646-689。init_net :632 の SIGPIPE :640。getenv は ksn_rt_sys_var :1211-1216。
    - VM (vm/run.rs): EnvVar :1347、NetListen・NetConnect :1359-1369、Proc :1451、FsOpen :1474-1479、FsRemove :1494、FsSys :1501。Rust の beneath は fs_beneath.rs:85-110 (openat2)。
    - wasm (wasm/wasi.c): path_open :43、open :299 (:315 で LOOKUP_FOLLOW)、readdir :402、getenv :194。
21. **ネイティブの入口**: kir_llvm.rs:1212 (main の頭)、:1235・:1238 (mmap・makecontext の宣言)、:1248 (mmap→makecontext→swapcontext の main)、:1255 (pthread_create の main)、ほかに :1268・:1688。信頼の変換 2.14 の「:1245・:1252」は 3 行ずれている。dlopen の失敗で止めるのは kir_rt.c:444-462 (:452・:458 で exit(101))。
22. **`.preinit_array`・landlock・seccomp・prctl・no_new_privs はコードに無い**。`.init_array` は vm/run.rs:1714-1725 (fd 0〜2 の fcntl) だけ。
23. **強制ありで動くかを測る対象**: net の listen・connect は apps/{shortener_https, todo, wiki}・examples/{http, shortener}、fs の書き込みは apps/{csvtool, notes, shortener_https, todo, wiki}・examples/shortener、env.args は csvtool・notes。std.env.var と process の spawn は apps・examples には無いが、selfhost/driver が使う (Command.new で ksn・clang・rm・mkdir を起動: build.ksnl:2・:12・:20・:39・:46、clang.ksnl:76、kbuild.ksnl:22・:47。子へ `cmd.env` で明示するのは build.ksnl:56-60 の 5 個で、ほかは親の環境を暗に継いでいる。std.env.var は tool.ksnl:66・:91・:117・:154 (KSNC_KSN・KSNC_ROOT・KSN_STDLIB など)。E1 の OS の課題 process_status の参照解も spawn する (reference.ksnl:2・:6)。E1 の OS の課題 6 本は bench/tasks/{fs_append, fs_count_lines, net_loopback, process_status, thread_sum, time_sleep}。
24. **Landlock の ABI** (R0a で WSL2 は測った。下の【推】のうち WSL2 の部分は外れで、今の WSL2 のカーネル 6.18 は ABI 7。g14-measure.md)【推】: TCP のポートを絞れる ABI 4 は Linux 6.7 から。WSL2 の今の既定のカーネル (6.6 系) は ABI 3 まで、かつ LSM の一覧に landlock が入っているかは確かめていない。決定 46 の下限 (ABI 4) を開発の環境で満たさない見込みが高い (Q22)。

## 1. 段 2a (細分化の 22 葉。影で回してから既定に)

量は S (〜百行) / M (数百行) / L (それ以上)。

**2P 下の文書を合わせる (文書だけ。S。いつでもよい)**
- trust-overhaul-open.md の段 2 に当たる残りを 1.1 の優先で直し、解いた行を消す。行番号は 1b の作業でずれるので鍵で引く: 「input 設計_入力言語と拡張子.md:3…(14 章の行 35)」(段の引用)、「effect 設計_エフェクトの細分化.md:77 (0 章の一緒に入れる手当て)」(process.spawn の印 (2a) と /proc の `[scope]` の印 (2b) の段を足す)、「examples 設計_書き方の想定例.md:1106 (U18)」(E9063 を段 1a に)、「plan 設計_改修計画.md:571 (決定 23 の `[trusted]` の値の形)」(信頼の変換 3.5 (:426) に合わせ、`[trusted]` の unsafe の項目と lock の `trusted.unsafe` に `modules = [..]` を持たせる。決定 23 と想定例 :803 をこの形に直す。L1・L6 の書式に入れる)。
- 想定例の仮の符号 (U18 の E4027〜E4031。:166・:189・:697・:991・:1006-1009・:1043・:1084-1085・:1113) を 0.1 の割り当て (E4032・E9045・E4034・E4036・E9046) に直す。
- decisions/README.md 4 章の 2026-12-03 の行「段 1a の S3 ui の C の部分」(ui のパッケージの中でアーカイブを作る) に、2026-12-06 の std.display の決定で置き換わり段 2a の EF16 で消すと書き足す。
- 信頼の変換 2.14 の kir_llvm.rs の行 (裁定 21)、細分化 3.6 の ui の行と「ui は全権の印のまま」(:298) を std.display の決定に合わせる (ui の extern の行は std.display の行に移り、ui は全権の印でなくなる)。細分化 11 章の 19 の「もう 1 つの案 (extern を std の中に閉じる)」が採られたことを書く。入力言語 7.1 の件数を裁定 18 に直す。
- decisions/README.md の 2 章に 6.2 の項目を書く。

**2aS 影の切り替えと数える道具 (振る舞いは変えない。S)**
- `KSN_2A` を rule1b.rs と同じ作りで置き (0.1)、check のキャッシュの鍵に混ぜる。
- `tests/leaf_shadow.py` を作る。uncertain_floor.py の `packages()`・`run()` を使い、apps・ui・selfhost・examples・bench の参照解・tests/data/linear_ok を `KSN_2A=shadow KSN_CHECK_CACHE=0` で回し、出るはずの符号の件数を群ごとに出す。run_tests.py には入れない (EF4 で消す)。
- e1_csv.py に列 `ksn_2a`・影の出るはずの符号の分布・効果の宣言の誤り率を足し、rescore.py と run_bench.py が `KSN_2A` を結果の JSON に書く (2aM の記録の正本)。
- 試験: check のキャッシュに入るのは lint と文法だけで効果の推論は毎回やり直す (check_cache.rs:3-5) ので、キャッシュが温まった状態 (KSN_CHECK_CACHE 既定) で `KSN_2A=shadow` の check を 2 回回し、D2A の行が 2 回とも同じ件数で出ることを確かめる (鍵に混ぜる意味があるのは E4032・E4033 を lint の層に置く場合だけ)。付けないビルドで check_diff (1b の tests/check_diff.py) が 1 バイトも違わない。

**EF1 効果の表を 1 つにする【不変】(M)**
- 新しい `stage0/src/effects.rs` に表を置く。各行は名前・版 (1 か 2)・要承認か性質か・範囲を付けるか・親・包含 (版 2 では io.handle 以外の io.* の葉と process.spawn が io.handle を含む)・その葉が含む OS 操作 (細分化 5.3)。版 1 の 11 名と版 2 の 22 葉の両方を持ち、細分化 6.3 の展開表 (a)(b) も持つ。
- 表から引く関数を 3 つにする: `covers(set, eff)` (包含と前方一致)、`reduce(set)` (約め)、`check_name(name, ver) -> Ok | Parent | Unknown(候補)`。
- 裁定 1・2 の所をすべてこれに寄せる: check.rs:406-411 と呼び出し元 14 か所、lockapi.rs:95-97、effects_exact.rs:21、infer.rs:148、kir_lower.rs:2551 (`ALL_EFFECTS` は表の今の版の全葉から作る。EF4 で版 2 に切り替わることを意図した差の一覧に入れる)、lsp/feat.rs:283 (補完は表の今の版の葉)、policy.rs:119 (名前の検証を表で)。直書きの約 20 か所は、効果名の定数 (`effects::ALLOC` など) に置き換える。
- 文法の effect_name と表が一致することを spec/tools/check_all.py の検査に足す (D1 は済んでいるので spec/tools を触ってよい)。grammar.ebnf:61-62 の effect_name を 22 葉に書き換えるのは EF4 の手順 1。
- 版 1 のままでは受理を変えない。E4032・E4033 は版 2 でだけ出す (版 1 で未知の名前を拒むのも受理を減らすので、EF4 の移行と同じ回にする)。
- 試験: effects.rs の単体の試験 (包含・約め・展開 (a)(b)・候補)。`KSN_2A` なしで check_diff が一致、par_test full。
- 危険: covers の呼び出し元のどれかが前方一致の別の意味 (`io` が `io.fs` を覆う) に頼っている。表の版 1 の covers を今と同じ前方一致にして差を 0 にしてから進める。

**EF2 葉の推論を影で回す【不変】(L。EF1・2aS の後)**
- std の API の版 2 の葉は、細分化 3 章の 106 件を `spec/stdlib/leaves_v2.toml` (一時のファイル。EF4 で .sig に移して消す) に fqn ごとに置く。単体の試験で、`uses` が空でない pub の std の関数がすべて行を持つことを確かめる (網羅)。
- 推論は今の D5 の推論 (effects_exact) を表の版で引数にする形にする。呼び先が std なら leaves_v2 の行、利用者の関数なら推移、extern は宣言 (EF10 の前は uncertain)、包含で約める。
- `KSN_2A=shadow` のときだけ D2A の行を出す。出るはずの符号は E4032 (親を書いている)・E4033 (未知の名前。候補が 1 つに決まるかも出す。Q25 の材料)・E4001 (足りない葉)・E4025 (広すぎる)・E4034 (欄の無い extern)・E4036 (省略形。EF9 の後)。
- 1bS と同じく、**コーパスで出るはずの件数をここで初めて実測し**、CHANGELOG に書く。
- 試験 (check_diag): 影の行が、細分化 8 章の例 (wc は `[alloc, env.args, io.console.out, io.fs.read]`、File を受ける関数は `[io.handle]`、`&AtomicU64` を読むだけの関数は `[state]`) と一致する。
- 危険: leaves_v2 の行の誤りがそのまま EF4 の .sig に写る。行ごとに細分化 3 章の根拠の行と照らす単体の試験を置く。

**EF3 KIR の命令ごとの葉の表【不変】(M。EF1 の後)**
- kir.rs の 19 か所 (裁定 7) を、effects.rs の「命令 → 版ごとの葉」の表を引く 1 つの関数に置き換える。版 1 の列は今の判定 (FsRead/FsWrite を io.fs・process・io.console のどれでも通す、など) をそのまま写し、差を 0 にする。
- 版 2 の列 (命令と種類ごと。FsOpen に旗は無く、作成は FsCreate、追記は FsSys の OpenAppend: kir.rs:993-998・:690-712・:598-625): FsOpen・FsExists は io.fs.read、FsCreate・FsRemove は io.fs.write。FsSys は種類ごとに Rename・CreateDir・RemoveDir・OpenAppend が io.fs.write、Stat・ReadDir・OpenDir が io.fs.read、OpenBeneath・CreateBeneath・AppendBeneath・FStat が io.handle。FsRead/FsWrite/FsClose/Flush/Sync・Write (fd)・NetRead/Write/Accept/Flush/Close/LocalPort は io.handle、NetConnect・resolve・send_to は io.net.connect、NetListen・udp_bind は io.net.listen。ProcFn はビルダー (New・Arg・EnvRemove・Dir・Env・EnvClear・In*/Out*/Err*・Cancel) が alloc、Spawn・Output が process.spawn、Wait・Kill が io.handle。Exit は process.exit、EnvArg* は env.args、EnvVar は env.vars、RandFill は rand、HeapAlloc・Realloc は alloc。
- TimeNowNs は時計の種類を持たず、実時刻 (kir_lower_env.rs:19 の system_nanos) と単調時計 (kir_lower_sync.rs:749) が同じ命令を使う。時計の種類 (mono・wall) を命令に足すのは KIR の命令の形の変更なので、EF15 の【変】の束で行い、版 2 の列は time.mono・time.wall に分ける。
- KIR にアトミックの命令は無い (`ksn.atm.*` の公理を呼ぶだけ)。kir_axioms.rs の公理の行の uses (:48・:51・:71 と `ksn.chan.*`・`ksn.atm.*`) に版 2 の列を足す (`ksn.atm.*`・チャネル・ロック・join は state)。
- 試験: kir.rs の単体の試験で、版 2 の列の各命令が、葉の無い関数で拒まれ、葉 (または包含する葉) のある関数で通る。
- 当たりうる止まる条件: 標準出力の取得 (std.io.stdout) は命令を持たない (fd の値を作るだけ) ので、KIR では io.console.out を確かめられない。std の宣言 (公理 (e)) として申告の強さで扱う (信頼の変換 2.2 の閉じ方の 1 のとおりで、止めない)。

**EF6 state を操作に付ける【変】(M。EF2・EF3 の後)**
- 信頼の変換 :664 は state の付与と Command のビルダーの alloc を「KIR・出力を変える束」に入れているので【変】にする (EF4 の手順 1b)。
- leaves_v2 で core/sync.sig のアトミック 17 個・Mutex.lock・RwLock・Sender.send・Receiver.recv・JoinHandle.join を state にする。`ksn.atm.*` などの公理の行は EF3 で済む。
- 試験 (check_diag、影で): `fn f(a: &AtomicU64) -> u64 uses [] panics never` が版 2 で E4001 (state が足りない) になる (段 2a の終わりの条件)。局所と欄のアトミックも同じ。

**EF10 extern の `uses .. panics ..`【不変】(M。EF1 の後。既定化は Q15)**
- grammar.ebnf:48-49 に欄を足し (A1 の後半)、spec/language.md の extern の節も同じコミットで直す。headers.rs:230 の extern_header と program.rs:475-490 で Def の uses・panics に入れる。
- 欄があれば: effects_exact.rs:117-120 で uncertain にせず、宣言の葉を普通の呼び出しと同じく推移させる。types.rs:5759-5764 の黙りを消す。check.rs:65-66 の `is_unsafe_only` (extern の呼び出しに unsafe を求める) は変えない。extern を使うことによる全権は全権の印 (EF11) で数える。
- std.task.await_js (task.sig:7、今は `uses [suspend]`) の宿主の import も extern と同じく申告の葉を必須にし、uncertain と全権の扱いを extern にそろえる (細分化 7.5 の :533・3.4 の :258)。leaves_v2 の行も細分化 3.4 の葉にする。
- 欄が無ければ E4034。fix は埋めない (fixes.rs に足さない)。文面に link 名・記号名・22 葉の一覧を出し、要承認の葉を選んだら使う側の `[allow]` に承認が要ると添える。
- 例外は `core.panic.rt_panic ... link "ksn_rt_panic"` の 1 件だけ (信頼の変換 2.2 の 4)。
- bindgen の既定は葉を書かない形にし、同じ E4034 に回す (bindgen.rs・bindgen_c.rs)。
- 移行の範囲: std/tls.ksnl:34-80 の extern 24 個 (libssl.so.3 と libcrypto.so.3。std の例外は check.rs:853。std の extern にも欄を書く)、examples/ffi、ui の 26 個 (EF16 で std へ移るので、ui では EF16 の後に消える)、golden・smoke の 22 個、bench の FFI の課題の依存 (0F2 の fixture)、tests/data の extern。
- 版 1 の間は E4034 を影の行にだけ出し、既定は EF4 の回にする (Q15 の答えの後)。
- 試験: 欄のある extern を呼ぶ関数の葉が宣言から推移する。欄の無い extern は E4034 で、`ksn fix` の後も残る。rt_panic は通る。bindgen の出力が E4034 になる。uncertain_floor の extern の 122 件が 0 になる (EF16 の後)。
- 当たりうる止まる条件: Q15 (公開の利用者の extern が止まり、fix で移せない)。

**EF13 spawn の子の環境の基本の組【変】(S〜M。既定化は Q16)**
- 基本の組 (PATH・HOME・LANG・LC_ALL・LC_CTYPE・TZ・TMPDIR・TERM) を版つきの定数にし (effects.rs か sysrt.c の表。Rust と C で同じ表を build.rs から生成する)、sysrt.c:2013-2030 の build_env と vm/run.rs の proc_op (:1780-1871) と Windows の build_wenv (:2230) で、clear でないときに親の environ の代わりにこの組だけを渡す。`Command.env` は今どおり足す。`env_clear` は基本の組も消す。
- `[scope]` の env.vars の名前を渡すのは L2b (0.2 の 3)。
- 意図した差の一覧: process.rs の試験で、親の環境に置いた変数が子に見えなくなる所。selfhost/driver の子 (ksn・clang・rm・mkdir。裁定 23) が親の環境を暗に継いでいる所 (KSN_STDLIB など build.ksnl:56-60 の 5 個以外) を洗い出し、要るものは `cmd.env` で明示に直す。bench/tasks/process_status の参照解が通ること。
- 試験 (process.rs、VM とネイティブ): 親の `KSN_SECRET_X` が子に無い。PATH は子にある。`env("A","1")` は子にある。env_clear で PATH も無い。
- 当たりうる止まる条件: Q16。

**EF14 tls の系の CA を固定パスで読む【変】(S。Q17 の後)**
- std/tls.ksnl:284-288 の `ctx_default_ca` を、固定パスの一覧 (Debian・Ubuntu の `/etc/ssl/certs/ca-certificates.crt`、Fedora・RHEL の `/etc/pki/tls/certs/ca-bundle.crt`、Alpine・macOS の `/etc/ssl/cert.pem` など) の最初にあるものを `SSL_CTX_load_verify_locations` で読む形にする。無ければ Err。
- これで tls.connect の葉は io.net.connect だけになり (細分化 5.3)、io.net.connect の「含む操作」に CA の固定パスの読みを足す。
- 試験: http_tls.rs (`tls_tools()` で守る) で既存の接続が通る。`SSL_CERT_FILE` を変えても使う CA が変わらない。connect_with の ca_file は今どおり効く。
- 当たりうる止まる条件: Q17。

**EF15 実行時の基本表・含む操作の表と不整合の直し【変】(S〜M)**
- 細分化 5.1 の基本表と 5.3 の含む操作の表を effects.rs に版つきの定数で置く (G14 の R6 と証明書の材料)。
- 細分化 5.5 の直し: init_net の SIGPIPE (sysrt.c:640) を消して入口の 1 か所にする。write_atomic の一時名を乱数と O_EXCL にする (std/fs.ksnl の write_atomic。行は着手のときに照らす)。VM の Command.output の一時ファイルをパイプにする (1c の H6 が同じ所を試験しているので、H6 の後にする)。abort の終了コードを 101 にそろえる (0.2 の 5)。TimeNowNs に時計の種類 (mono・wall) を足す (EF3。KIR の文面の print/parse と kir_llvm・VM を合わせる)。
- 試験: rt_semantics に abort の終了コード、kir.rs の単体で TimeNowNs の種類の print/parse の往復、fs の試験に write_atomic を 2 つ同時に呼んでも壊れない形。

**EF8 関数値の効果つきの署名の表【変】(M〜L。EF3 の後)**
- kir.rs: Module に効果つきの署名の表を置き、`Ty::FnPtr(u32)` で引く (信頼の変換 2.2 の 3)。FnPtr (:891)・FnAddr (:893) の結果をこの型にし、CallIndirect (:896・:3417-3430) は命令の注釈ではなく署名の表の uses・panics で照らす。文面の print と parse に表を入れる。kir_llvm は FnPtr を ptr として下ろす。
- core/ffi.sig:1 の trampoline の返す型に `uses [E] panics P` を残す (細分化 7.5)。
- 意図した差の一覧: KIR の文面の型と表の行だけ。実行結果の差は 0。
- 試験: kir.rs の単体で print/parse の往復、表の uses を超える CallIndirect を拒む。kir_native・rt_semantics・engine_compare が緑。
- 危険: FnPtr を Ptr と同じに扱っていた所 (kir_opt・kir_llvm・vm) の見落とし。`Ty::Ptr` の match を grep で全部当たる。
- 実施の記録 (2026-12-07): 署名の表と `Ty::FnPtr` は入れた。core/ffi.sig の返す型を `uses [E] panics P` にするのは、検査器が返す型の関数値の効果変数を当てはめず spawn の閉包で `uses effect E` の E4001 が出て既定の check の出力が変わる (unsound/sendsync_ffi_callback_user_to_thread) ので残した (検査器の直しと合わせる。今は E5005 が閉包を `uses [] panics never` に限るので洗浄は起きない)。続けて、単相化で境界の効果変数を impl の効果実引数から当てはめる直し (`Program::bound_effects`。KIR の単相化と D5) を入れ、EF9 の std/http.ksnl の `Read<[E]>`・`Write<[E]>` をここで行った。

**EF9 効果多相を明示だけに・dyn の効果の実引数【不変】(M。EF2 の後)**
- program.rs:118-163 の elide_fn_effects を、fix が `EF`・`PF` (境界の型パラメータの名前から機械で決める) を書き出す直しに置き換え、省略形は E4036 で拒む (今の E0002 (program.rs:292) は省略形の使い方の誤りの符号なので流用しない)。spec/language.md:270 の省略形の規則を消し、明示の形に直す。
- 型の欄の dyn は効果変数で総称にするのを既定にし、fix が型の定義・impl・その型を受けるメソッドの署名まで E・P を展開する (決定 40)。dyn の位置の効果の実引数を必須にする。
- std/http.ksnl の `R: Read<[io.net]>`・`W: Write<[io.net]>` (:914・:1115 付近) を `Read<[E]>`・`Write<[E]>` にする (細分化 6.4)。
- 試験: 省略形の関数を fix が展開し、check が通り、KIR が前後で同じ。改修計画 A8 の `app.Router` の形を fix が展開して check を通る (段 2a の終わりの条件)。uncertain の effect-var-callee 系 (stdlib 10・apps 28・examples 12) が減る。
- (実装で変えた所) 省略形を既定で E4036 で拒むのは EF4 に回し、段 2a の間は影 (`KSN_2A=shadow` の D2A の行) で数えるだけにする。段 1b の既定化 (測定待ち) の検証は「切り替えなしの check の出力が段 1a と同じ」(tests/check_diff.py) を頼りにしており、それより先に既定の診断を変えると比べられなくなるため。fix の書き出しは既定で動く (書き出した明示の形は今の検査器も受ける)。spec/language.md の省略形の規則は消さず、廃止の予定を書き足した。
- (止めた所。承認待ち) 型の欄の dyn の展開と `app.Router` の試験: 手で展開した形 (`type app.Router[E: uses, P: panics]`・欄 `dyn app.Handler<E, P>`・`fn app.Router.run[E: uses, P: panics](self: &app.Router<E, P>, ..) uses [E] panics P`) を今の検査器は通さない。型の効果の実引数が型から落ち (`app.Router<effect, effect>`)、呼び出し側で `r: app.Router<[io.console], may>` の `r.run(..)` の `P` が当てはまらず E4002 になる。fix だけでは終わりの条件を満たせず、検査器に「受け手の型の効果の実引数からメソッドの効果変数を当てはめる」を足す必要がある (受理を変える)。なお今は欄の dyn の効果実引数を省いても受け付け、呼び出しで `E` が宣言されていないという E4001 になる。
- (止めた所。承認待ち) std/http.ksnl の `Read<[E]>`・`Write<[E]>`: 書き換えると check は通るが、KIR の単相化 (kir_lower.rs の `uses` は効果の型パラメータを落とすだけ) が境界の `E` を実引数の型の impl から当てはめないので、`std.http.read_request<std.tls.TlsStream>` が下ろしの検査で落ち (`TlsStream.read の uses io.net が呼び出し元にない`)、http_tls の --release のネイティブが E9040 になる。apps の D5 の決まらない関数も 4 つ増える。先に単相化で「境界 `X: Tr<.., E>` の `E` を `X` の impl の効果実引数で当てはめて `uses` に足す」を入れる必要がある (KIR を変える)。
- 実施の記録 (EF9b、2026-12-07): 上の 1 つ目の止めた所は、検査器が受け手・実引数の型に書いた効果実引数 (`Rgs` に持たせた構文) と `&dyn Tr<..>` の実引数からメソッドの効果変数を当てはめるようにし (effects_inst.rs の `targ_binds`)、`panics may` の呼び出し元が panic 変数の呼び出し先を覆うようにして解いた。`ksn fix` は欄の `dyn` の展開 (型の定義・impl 行・その型のメソッドの署名) を診断の直しの前に当てる (surface_fix.rs の `dyn_field_effects`)。A8 の `app.Router` の形は fix の後に check を通る (fmt_fix.rs の ksn_fix_expands_dyn_fields_into_effect_generic_types)。欄の dyn の効果実引数の必須化は EF4 に回す。2 つ目 (std/http.ksnl) は EF8 の続きで済んでいる。効果・panic の型パラメータを持つ型が KIR に下りないのは前からの制限で、そのまま (known-limitations に書いた)。

**EF11 全権の印の関数単位の推移と process.spawn の印【不変】(M。EF3 の後)**
- unsafe_report.rs のパッケージ単位の判定 (:136-185) の上に、関数単位の推移を足す (0.2 の 2)。KIR の呼び出し図で、origin が `user X` (X は全権のパッケージ) の関数を推移的に呼ぶ関数に「全権の依存 X を経由 (申告)」の印を付ける。process.spawn の葉に届く関数 (版 2 の推論で process.spawn を持つ関数) には「全権 (process.spawn 経由)」の印を付ける。インスタンスの無い総称の pub の関数は TAST の解決で数え、「宣言 (検算なし)」と添える。
- 出し方: check の `note:` の行 (unsafe_report.rs:201 の形) と `ksn lock --diff` の表示だけ。今の lock (版 1〜3) には関数単位の印の記録が無く、前の印はパッケージ単位で lock から求めている (lockapi.rs:230-233、キーは足さない: 決定 23) ので、比べる「前」が無い。「新しく全権の依存を経由するようになった公開の関数」を lock の門 (cli.rs:4428-4440) に足すのは、lock 版 4 の `full_power` が入る L5 で行う。
- 試験: spawn を呼ぶ関数とその呼び出し元に印が出る試験。`--diff` に関数単位の印が出る試験。
- (実装で変えた所) check の `note:` の行は、段 1b の既定化の検証 (tests/check_diff.py の「切り替えなしの check の出力が段 1a と同じ」) を崩さないため、段 2a の間は影 (`KSN_2A=shadow`) でだけ出し、EF4 で既定にする。`ksn lock --diff` の行は既定で出す。

**EF12 ヘッダと KIR の効果の結び付け【変】(M。EF3・EF8 の後。KIR の文面に `decl` の行が増える)**
- verify の後に、関数ごとの効果の表 (総称でない関数は Func.uses と may_panic) を出す関数を置く。前段が pub の関数ごとにヘッダ (D5 で本体と一致したもの) と照らし、食い違えば E9065 (処理系の不具合、報告を) で止める (信頼の変換 2.2 の 7)。
- 総称の pub の関数の署名 (型・効果・panics の変数つき) を KIR の文面に `decl` の行として写す (EF8 の署名の表と同じ表)。検算は各インスタンスが「宣言に実引数を当てはめたもの ⊆」であること。インスタンスの無い宣言の件数を数える (`KSN_D5_STATS` と同じ形の隠しの行)。
- 試験: test-hooks で KIR の uses を 1 つ広げて下ろすと E9065。総称の pub 関数のインスタンスが宣言を超えると verify が拒む。全コーパスで E9065 が 0 (段 2a の終わりの条件)。
- 実施の記録 (2026-12-07): 宣言は関数値の署名の表 (`sigs`。効果だけを持ち intern する) と同じ並びの別の表 `Module::decls` に置いた (宣言は FQN・総称の引数・インスタンスを持つため)。「実引数」は KIR の鍵に効果の実引数が無いので、下ろしが当てはめた効果を宣言の下の `inst` の行に書き、verify はそれで照らす (下ろしが宣言の外の効果を足さないことの照合で、検査器の当てはめそのものは照らさない)。宣言の文面は引数と戻り値の型を持たない (shortcut。L5 で要れば足す)。E9065 は診断ではなく panic で止める。インスタンスの無い宣言の隠しの行は `KSN_DECL_STATS`、数えるのは tests/effect_link.py。

**EF16 std.display【変】(L。EF10 の後。Q14 の後)**
- decisions/README.md 4 章の段 1a の S3 (ui のパッケージの中でアーカイブを作る) を、2026-12-06 の std.display の決定で置き換える (2P で記録する)。
- **先に表を作る**: ui の C の 22 関数を std の API に写す表を手順の本文に置く。名前は `std.display.Window`・`std.display.poll_events`・`std.display.TextInput`・`std.display.clipboard_get/set`・`std.display.Gpu`・`std.display.shape_text` など。葉は細分化 3.6 の表のとおり (ウィンドウ・入力・IME・カーソル・GPU は io.display、clipboard は io.clipboard.read/write、png_write は io.fs.write、text の raster・shape はフォントを読むので io.fs.read と alloc)。ksnui_plat.h:69-80 の二重の宣言は 1 つにする。
- **写しの表** (2026-12-07。C の実体は `stage0/src/display_rt.c` の `ksn_rt_display_*`、std の extern は `link "ksn_rt_display_*"` で欄は `uses [] panics never`。版 1 には io.display・io.clipboard.* の名前が無いので、窓・GPU・クリップボードの版 1 のヘッダは今の ui と同じ `uses []` (Vec を作る所だけ alloc) のままにし、版 2 の葉は leaves_v2.toml に置いて EF4 で写す。ファイルを書く png_write は版 1 の `io.fs`、フォントを開く shape_text・raster_glyph・line_height は `alloc, io.fs` を宣言する (版 1 にある名前で書ける効果は消さない。2026-12-07 のレビューで直した))。文字列の引数は C の側が長さつきで受けて NUL 終端の写しを作る (ui の今の形は `as_bytes()` のポインタを NUL 終端と仮定していた)。切れ端の長さ (rgba・atlas の画素・読み戻しの先・グリフの出力・事象の出力・文字の溜め) は std の側が C に渡す前に確かめるか、上限を C に渡す。

| # | ui の C の関数 (ksnui_*.h) | std.display の名前 | C の実体 | 版 2 の葉 | 備考 |
|---|---|---|---|---|---|
| 1 | ksnui_window_create | `Window.open(title: &str, w, h) -> Result<Window, Error>` | ksn_rt_display_window_create | io.display | title は長さつき |
| 2 | ksnui_window_destroy | `Window.close(self)` | ksn_rt_display_window_destroy | io.display | Window は linear |
| 3 | ksnui_poll_events | `poll_events(win: &Window, out: &mut [Event], pool: &mut [u8]) -> usize` | ksn_rt_display_poll_events | io.display | Event は ksnui_Event と同じ layout c |
| 4 | ksnui_text_input_start | `Window.text_input_start(&self, x, y, w, h)` | ksn_rt_display_text_input_start | io.display | IME |
| 5 | ksnui_text_input_stop | `Window.text_input_stop(&self)` | ksn_rt_display_text_input_stop | io.display | IME |
| 6 | ksnui_display_scale | `Window.display_scale(&self) -> f32` | ksn_rt_display_display_scale | io.display | |
| 7 | ksnui_clipboard_get | `clipboard_get(win: &Window, buf: &mut [u8]) -> usize` | ksn_rt_display_clipboard_get | io.clipboard.read | ksnui_plat.h の二重の宣言は 1 つに |
| 8 | ksnui_clipboard_set | `clipboard_set(win: &Window, text: &[u8]) -> bool` | ksn_rt_display_clipboard_set | io.clipboard.write | 同上。text は長さつき |
| 9 | ksnui_cursor_set | `Window.cursor_set(&self, shape: i32) -> bool` | ksn_rt_display_cursor_set | io.display | 同上 |
| 10 | ksnui_gpu_create | `Gpu.create(w, h) -> Result<Gpu, Error>` | ksn_rt_display_gpu_create | io.display | 画面なしだけ (window の引数は除く)。装置は 1 つだけで、2 つ目は Err |
| 11 | ksnui_gpu_destroy | `Gpu.close(self)` | ksn_rt_display_gpu_destroy | io.display | Gpu は linear |
| 12 | ksnui_gpu_resize | `Gpu.resize(&mut self, w, h) -> Result<(), Error>` | ksn_rt_display_gpu_resize | io.display | |
| 13 | ksnui_gpu_begin | `Gpu.begin(&mut self, r, g, b, a) -> Result<(), Error>` | ksn_rt_display_gpu_begin | io.display | |
| 14 | ksnui_gpu_draw_rects | `Gpu.draw_rects(&mut self, rects: &[Rect])` | ksn_rt_display_gpu_draw_rects | io.display | Rect は ksnui_Rect と同じ layout c |
| 15 | ksnui_gpu_atlas_upload | `Gpu.atlas_upload(&mut self, w, h, pixels: &[u8]) -> Result<(), Error>` | ksn_rt_display_gpu_atlas_upload | io.display | w*h と 1024 の上限を std が確かめる |
| 16 | ksnui_gpu_draw_glyphs | `Gpu.draw_glyphs(&mut self, quads: &[GlyphQuad])` | ksn_rt_display_gpu_draw_glyphs | io.display | GlyphQuad は ksnui_GlyphQuad と同じ |
| 17 | ksnui_gpu_end | `Gpu.finish(&mut self)` | ksn_rt_display_gpu_end | io.display | `end` は予約語 |
| 18 | ksnui_gpu_readback | `Gpu.readback(&mut self, out: &mut [u8]) -> usize` | ksn_rt_display_gpu_readback | io.display | |
| 19 | ksnui_png_write | `png_write(path: &str, w, h, rgba: &[u8]) -> Result<(), Error>` | ksn_rt_display_png_write | io.fs.write | w*h*4 を std が確かめる。外のライブラリを使わない |
| 20 | ksnui_text_shape | `shape_text(font_path: &str, face, size_px, text: &str, out: &mut [ShapedGlyph]) -> usize` | ksn_rt_display_text_shape | io.fs.read・alloc | ShapedGlyph は ksnui_ShapedGlyph と同じ |
| 21 | ksnui_text_raster | `raster_glyph(font_path: &str, face, size_px, glyph_id, buf: &mut [u8]) -> Result<GlyphBitmap, Error>` | ksn_rt_display_text_raster | io.fs.read・alloc | GlyphBitmap は w・h・left・top |
| 22 | ksnui_text_line_height | `line_height(font_path: &str, face, size_px) -> f32` | ksn_rt_display_text_line_height | io.fs.read・alloc | |

  - 外部ライブラリは display_rt.c が初めて要るときに系の名前で dlopen する (libSDL3.so.0・libwgpu_native.so・libfreetype.so.6・libharfbuzz.so.0。vulkan は wgpu-native が自分で引く)。そのため display_rt.c は外部ライブラリの見出しを使わず、使う型と関数の型だけを自分で宣言する (wgpu は webgpu.h v29.0.1.1 から写す)。ksn のビルドに SDL3 などの開発ファイルは要らず、ネイティブの実行ファイルもこれらを DT_NEEDED に持たない。開けなければ Window.open・Gpu.create などが Err を返し、プログラムは panic しない。
  - ui の公開の高い層 (ui.platform・ui.render・ui.text の名前と振る舞い) は保つ。ui.gpu・ui.plat の生のポインタの層と ui.text の `ksnui_text_*` は safe に書けないので消し、ui.gpu.KsnuiRect・KsnuiGlyphQuad・ui.text.KsnuiShapedGlyph・ui.plat.KsnuiEvent は std.display の型に置き換える (別名の仕組みが無いため)。
- C の置き場と外部ライブラリは Q14 の答えに従う。推奨の形: ksnui_gpu.c・ksnui_plat.c・ksnui_text.c を `stage0/src/display_rt.c` (1 つの単位) にまとめ、build.rs が sysrt.c と同じくビットコードを埋め込み、ネイティブは IR に `@ksn_rt_display_*` があるときだけ書き出す (cli.rs:6167-6188 の sysrt の扱いと同じ)。SDL3・FreeType・HarfBuzz・wgpu-native・vulkan は利用者の系の共有ライブラリを名前で引く (std/tls.ksnl の `libssl.so.3` と同じ形)。VM は display_rt.c の関数を Rust の側に持たないので、`libksn_display.so` を ksn が書き出して dlopen する (Q14 の推奨。VM で io.display を Unsupported にする案は、ksn run の既定が VM で ui の `ksn test --both` がフル検証に入るので、利用者の決定「io.display を宣言するだけで動く」と食い違い、採らない)。
- std 側: `spec/stdlib/std/display.sig` (と要るなら display.ksnl)。extern には EF10 の欄を書く。std だけに許す例外 (check.rs:853) に display を足す。1c の IR の検査の declare の一覧に display_rt の名前を足す (stage1bc-steps.md の前提)。
- ui 側: ui.plat・ui.platform・ui.platform_test・ui.gpu・ui.text・ui.render の extern と unsafe ブロックを std.display の呼び出しに置き換える。ui/kasane/kasane.toml から `[unsafe] modules`・`native = true`・`[native]` を消す。ui/kasane/native/ (build.sh を含む) を消す。golden・smoke も std.display に移す。examples/ui_demo の `[trusted]` と `[native]` を消す。
- 試験: ui_parity.rs・packages.rs:633・ui の `ksn test --both`。ui/tools/run_golden.sh の 6 場面を VM とネイティブで回して ui/golden/linux-llvmpipe と一致することを記録する (CI に無いので手で回し、結果を CHANGELOG に書く)。uncertain_floor の ui の extern 46 が 0。unsafe_report で ui と ui_demo に全権の印が出ない。
- 危険: wgpu-native の取り寄せ (build.sh が sha256 で固定して取っていた) が無くなるので、開発の環境に wgpu-native の共有ライブラリを入れる手順を scripts/setup.sh と ui の README に書く。llvmpipe の画像の一致はドライバの版で揺れうる (golden の比べ方は今のまま)。
- 当たりうる止まる条件: Q14。

**EF17 D5 を呼び出し 1 つ分に縮め、決まらない形を誤りにする【不変】(A2。L。EF9・EF10・EF16 の後)**
- effects_exact.rs (:71-216・:256-296) を、宣言の具体名と本体から確実に求まる具体名の比較と、効果変数の部分 (本体がその変数を流しているか) の比較に分ける。決まらない呼び出しはその 1 つだけを除外し、関数全体を黙らせない。impl 行は、その impl の全メソッドの本体の和と比べる。
- 残った決まらない呼び出しは E4035。依存として読まれるパッケージ (stdlib・apps・ui・selfhost・examples) で誤り、根のパッケージの `ksn check` だけは警告 (決定 15)。
- 移行: uncertain_floor.json の全群が 0 になるまで、型の注釈か完全修飾で直す (stdlib の callee-unresolved 23 が最大)。
- 試験: 改修計画 A2 の「起きる問題」の 2 例 (わざと決まらない呼び出しを 1 つ置いた広い宣言、閉包を受ける `uses [io.net]` の関数) が E4025 になる。根では警告、依存として読むと E4035。
- 当たりうる止まる条件: Q20 (公開の依存が使えなくなる)。
- 実施の記録 (2026-12-07): D5 は決まらない呼び出しを行ごとに除いて比べ、呼び出しごとに E4035 を出す。依存として読まれるパッケージで誤り、根で警告。ただし根の警告は tests/data の unsound・diag の 46 関数に出て段 1a の ksn との check_diff が崩れるので、段 2a の間は影 (`KSN_2A=shadow`) でだけ出し、既定ではその関数の縮めた E4025 も出さない (EF4 で既定にする。手順書から外れた所)。決まらない形の多く (関数の項目を渡す `map_err`・型パラメータの受け手のメソッド・`dyn` の実引数・組み込みの比較など) は、型の注釈で直す前に検査器が当てはめて決めるようにした。残った欄の無い extern は包みの宣言と同じ欄を書いて直し、uncertain_floor を examples の 3 (C の bindgen の生成物 tutorial_bindgen の欄の無い extern) を除いて 0 にした。欄の無い extern の呼び出しは E4035 にせず、それを呼ぶ関数は今どおり黙る (依存の extern に欄を書くと E9063 の承認が要り、bench/tasks/ffi_tags の fixture と sec_deps の試験の依存がそれに当たるので、EF4 の E4034 と同じ回にする。手順書から外れた所)。境界から決まる効果より宣言の狭い呼び出し元を検査器が見逃す穴 (EF8 の続きの報告) も、E4001 の検査が境界の impl から当てはめて塞いだ。impl 行を impl の全メソッドの本体の和と比べることと、効果変数の部分 (本体がその変数を流しているか) の比較はまだ入れていない。 レビュー (2026-12-07) の直し: 型に書いた効果実引数を値を移す所で比べ (E4001 / E4002)、呼び出し元の変数だけを書いた型と境界を流す形も E4001 で当てはめ、根の E4035 が初期化式の検査を飛ばす件を直した (CHANGELOG の「EF9b・EF17 の直し」)。 再レビューで照らす所の漏れと合流の誤検出が出たので、型の効果実引数を当てはめに使うのを仮引数と注釈つきの let の値に限る fail-closed にした (CHANGELOG の「EF9b・EF17 の直しの直し」。型の同一性に入れる案は、core.iter.Map などの効果で総称にした型の単一化を変えるので EF4 へ)。 再々レビューで信じる束縛を書き換える道 (`&mut` の別名・総称の `&mut T`・`&mut self` のメソッド) が出たので、信じるのを `let mut` でなく型に `&mut` を含まない束縛に限り、同じ効果変数の食い違う当てはめはしない。A8 の Router の `add` のような `&mut self` のメソッドの受け手からは当てはめず決まらない呼び出し (根は影) になる。これは EF4 で型の効果実引数を型の同一性・単一化に入れる案 (a) で解く。

**EF4 版 2 への一度の移行 (L。EF1〜EF3・EF6・EF8〜EF12・EF16 の後。1 つの枝で作り、2aM の判定の後に既定にする)**
- 枝 `stage2a-leaves` で次の順にコミットを積む。
  1. 表の今の版を 2 にし、E4032・E4033・E4034・E4036 (EF9 で影に置いた省略形の `Fn*` 境界。spec/language.md の省略形の規則もここで消す。移行の手当て: 再帰の `stack` の判定 (E4010・E4011) は読み替えた `P$F` だけを `never` と数え、利用者の書いた `PF` は数えないので、EF9 の fix は `stack` を持つ省略形と E4010 の出る省略形を書き出さない。そのまま E4036 を既定にすると、`stack` つきの再帰の省略形に判定を変えずに移せる書き方が無い。EF4 では先に E4010・E4011 の判定を `Fn*` 境界の panic の実引数の変数 (`PF`) にも広げてから fix で移す。ただし広げると標準ライブラリの `core.slice.symmerge_by` (明示の `P` の再帰、`stack` なし) が E4010 になる (EF9 のレビューの直しで確かめた) ので、同じ回にその `stack` を決める (または広げる対象を省略形を移したものに限る形を選ぶ) を既定にし、EF11 の関数単位の全権の印の check の行を影の外に出し、leaves_v2.toml を spec/stdlib の .sig と .ksnl に写して消し、**同じコミットで KIR の版 2 の列 (EF3) と `ALL_EFFECTS` (EF1) を版 2 にする** (kir.rs:3117・:3236 の命令ごとの照合と :3411 の Call は字面の一致で比べ、Func.uses は宣言の写しなので、.sig だけを先に版 2 にすると verify と test の入口が落ちる)。印は【変】で、意図した差の一覧は「KIR の uses の欄と test の入口の uses だけ」。写す中身: exit・abort は process.exit、Dir.open は io.fs.read・WriteDir.open は io.fs.write・open_file_beneath は io.handle、std.io.stdin/stdout/stderr を取得点に、Instant は time.mono・SystemTime は time.wall、効果の欄の外の `<[io.*]>` 25 個を `<[io.handle]>` か `<[E]>` に。spec/grammar.ebnf:61-62 の effect_name を 22 葉にし (check_all.py で表と突き合わせる)、spec/language.md の効果の節 (:266・:293 の `uses [io.fs]` など) を直す。
  1b. 【変】state の付与 (Atomic・ロック・チャネル・join) と Command のビルダーの alloc を別のコミットにする (信頼の変換 :664 の束の分け方)。意図した差の一覧を先に書き、適合試験と engine_compare を当てる。
  2. 【不変】`ksn fix --weaken` (0.2 の 1) を apps・ui・selfhost・examples・tests/data・bench の参照解と bench/tasks_large・perf・文書の ksnl ブロックに当てる。fix が直せない所 (extern の欄、trait の既定の効果引数) は手で直す。tests/data は par_test で落ちた入力だけを直し、unsound/・diag/ には一括で当てない。
  3. `KSN_2A` と leaf_shadow.py を消す。
- 枝の途中のコミット (1 の後、2 の前) では apps などが E4032 で落ちるのを許す。緑を求めるのは手順 2 の後の各コミット。
- 文書: spec/grammar.ebnf・spec/language.md (手順 1)、チートシート (日英。効果の節を 22 葉に、取っ手を受ける形の案内、`ksn fix --weaken` の移行)、explain (E4032〜E4035・E9065 を日英で、E4001・E4021・E4025 の文面の効果名)、checker-rule-map、engine-matrix、known-limitations (日英)、ALPHA (日英。移行のコマンド)、CHANGELOG、guarantees.toml の G2・G6・G7。
- 確かめ: フル検証、B5a の差分試験 (【不変】のコミットで KIR が uses を伏せて一致)、engine_compare、uncertain_floor、native_ratio、verify_reference、tests/doc_examples.py。
- 当たりうる止まる条件: Q15 (extern)・Q23 (閾値)・Q25 (未知の効果名)。

### 1.1 2aM E1 の測定 (影と既定)

- 1 回の LLM の測定の pass@1 の標準誤差はおよそ 4 ポイントあるので (stage1bc-steps.md:745)、別の日の LLM の測定どうしを決定 9 の 5 ポイントで比べない。判定の主は決定的に測れる採点し直しにする。
- **影の採点し直し (LLM を呼ばない。EF6・EF10・EF9 の後、E4034 と state の影の行が出そろってから)**: 1c の締めの E1 の 1 回目の答案 (6 本、156 答案) を `KSN_2A=shadow` で採点し直し、D2A の行から答案ごとの出るはずの符号の件数だけを出す (影は診断を変えないので fix の後の件数は測れない)。e1.csv に「採点し直し・影」の印で書く。
- **判定の採点し直し (LLM を呼ばない)**: 同じ答案を EF4 の枝のビルド (版 2 が既定) で、ベンチと同じ `--weaken` なしの `ksn fix` の後に採点し直し、e1-1c の採点と比べる。e1.csv に「採点し直し・枝」の印で書く。
- **LLM の測定 (記録)**: 同じ日に、EF4 の枝のビルドと新しいチートシート、1cV のビルドと古いチートシートの両方で、26 課題 × 2 モデル × 3 回 (max_tokens 32000・LiteLLM・nemotron-3.5-lightning-30b-a3b と inkling-2-small)。タグは `--tag e1-2a` と `--tag e1-2a-off` (測り直しは `e1-2a-r1` など)。原因の符号は枝の答案を枝のビルドで採点した codes1 で分ける。
- **FFI の課題**: 別に 2 × 3 回 (枝のビルド)。比べる元は stage1bc の 0M の FFI の測定。判定には使わず記録だけにし、ffi_used と 1 回目の E4034 の件数を Q15 の材料として出す。
- **記録**: pass@1、fix の後に残る診断の課題あたり平均、1 回目の符号の分布 (影と既定の後)、**効果の宣言の誤り率** (io・thread・net・time・FFI の課題の、1 回目の E4001・E4025・E4032 の件数。改修計画 段 2a の検証で初めて測る)。
- **判定**: 判定の採点し直しと、同じ日の LLM の測定の切と入の差に決定 9 の閾値 (pass@1 が 5 ポイント以上下がるか、残る診断が 0.5 件以上増える) を当てる。超えたら診断の文面と fix を直して枝で測り直す。決定 9 のとおり、2 回直しても (3 回目の測定でも) 超えたら Q23。
- 予想: 葉の名前の誤り (E4032) は fix が吸う。新しい表で初めて要る性質の葉 (state・ビルダーの alloc) の E4001 は `--weaken` が要るので、ベンチの fix の後にも残る。ほかに差が出るなら E4034 (FFI の課題) と、チートシートの変わった所 (取っ手を受ける形)。
- 実施の記録 (2026-12-08): 2aM の判定は採点し直しだけで出した (材料は `e1-1b-all` で代用)。pass@1 -2.0 pt、残る診断 +0.050 で、決定 9 の閾値の中。

### 1.2 2aV 段 2a の区切り (S)

- 枝を master の流れ (今の作業の枝) に入れる。フル検証 (既知の失敗は git_tags の 4 件だけ)、2 回ビルドの比較。
- guarantees.toml の G2 (葉・KIR の命令ごとの葉・関数値の署名・ヘッダと KIR の結び付け)・G6 (state)・G7 (uncertain 0) の tests と reason を直す。

**段 2a の終わりの条件の照合 (改修計画 :478・自走の計画 :142)**

| 条件 | 作業 |
|---|---|
| 効果名がどこでも 1 つの表から引かれ、親の名前と未知の名前が候補つきで拒まれる | EF1・EF4 |
| ksn fix で stdlib・apps・ui・selfhost が葉の宣言に移り、フル検証が通る | EF4 |
| `&AtomicU64` を受けて読むだけの `uses []` の関数が拒まれる | EF6 |
| 欄の無い extern が拒まれ、fix が葉を埋めない | EF10 (Q15) |
| 依存として読まれるパッケージの uncertain が 0 で、決まらない形が誤り (根は警告) | EF17 (Q20) |
| 全権の印の関数単位の推移と process.spawn の印が lock --diff と check に出る | EF11 |
| 欄に dyn を持つ型を A8 の fix が型・impl・メソッドまで展開し、check を通る | EF9 |
| pub のヘッダの効果と KIR の効果の表が全コーパスで食い違わず、総称の宣言が KIR にあり、インスタンスのあるものが検算され、無いものが数えられる | EF12 |
| 関数値の署名の表・spawn の子の環境の基本の組・tls の CA の固定パス・基本表 | EF8・EF13 (Q16)・EF14 (Q17)・EF15 |
| ui が safe な Kasane だけになり、GUI のアプリが全権の依存を経ない | EF16 (Q14) |
| E1 の影と既定の測定が結果.md と e1.csv にある | 2aM |

## 2. 段 2b (`[allow]`・`[scope]`・lock 版 4・改名)

**L1 lock 版 4 の書式【不変】(M)**
- cli.rs:4268・:4619・:4752 の版の式を 1 つの関数 `lock_version()` に寄せる (まず 3 のまま寄せて差 0 を確かめ、次のコミットで 4 にする)。
- tomlstrict.rs:71 の正規形にする版に 4 を足す。:418 の L1 の表に、信頼の変換 3.5 の表の段 2 のキー (`trusted`・`full_power`・`effects`・`allow_expand`・`externs`・`unsafe_blocks`、api の `term` と効果の並び) を足し、版 4 では `unsafe_modules` を拒む。モジュール名は `trusted` の `unsafe` の項目の `modules = [..]` に移す (信頼の変換 3.5 の :426。2P で決定 23 を合わせる)。最上位に `ksn`・`stdlib`・`effect_table`。段 3 のキー (`ruleset`・`api.kir`・`panic_points`・`props`) は予約し、書かれていれば受ける (省いたことと空を区別する)。emit_lock (:496) の順を決める。
- 版 1〜3 の lock は読むが、check は E9048 で止めて `ksn lock --upgrade` に案内する (決定 7)。
- 試験: 新しい lock_v4.rs。`version_4_lock_is_canonical_fixpoint`、`version_3_lock_stops_with_upgrade_hint`、`version_1_and_2_locks_are_upgraded_through_the_gate`、`unknown_key_in_v4_is_e9007`、`reserved_stage3_keys_are_accepted`。lock_v2.rs・lock_v3.rs (12 本) の試験を版を書くものと読むものに分け、版を書く試験は版 4 に直す (版 1〜3 を読む試験は残す)。`trusted.unsafe` の `modules` が書かれる試験。
- 当たりうる止まる条件: Q19 (公開の利用者の lock の移行)。

**L2 kasane.toml の `[allow]`・`[scope]` (M。Q18 の後)**
- project.rs:585 に `allow`・`scope` を足し、validate_manifest で検査する。tomlstrict.rs:174・:181-188・:239 (節の順は package・unsafe・native・trusted・allow・scope・dependencies) と emit_manifest。
- `[allow]`: 依存・モジュールの名前 → 要承認の葉の配列。親の略記は展開 (a) で読み、展開を lock の `allow_expand` に固定する。性質の葉は E9047 で止め、fix が消す。未知の葉も E9047 (候補つき)。
- `[scope]`: 6 葉のキー → 範囲の配列。字面の決まり (細分化 4.2): パスの成分単位の正規化 (パッケージの根から、symlink は辿らない)、`host:port`・`CIDR:port`・ポートの範囲、listen は IP の字面だけ、`:0`、コマンドの名前か絶対パス、env.vars は名前か `{ prefix = "…" }`。字面を正規形にする関数を 1 つ置き、lock と後の証明書が同じ形を使う (細分化 11 章の 20)。
- `[scope.<依存>]` は書式だけ受け、`note:` で「段 5 の後で強制する。今は全体の和で照合する」と知らせる。依存の範囲が根の範囲の外なら止める。
- 範囲を付ける葉を `[allow]` で許したのに `[scope]` に同じキーが無ければ E9046。文面に、本体から静的に分かるパスの字面 (std.fs.open のリテラルなど) を候補として出す。根の `[allow]` の行が無いときの扱いは Q18。
- 試験 (toml_strict.rs と新しい allow_scope.rs): 正規形の不動点、節の順、親の展開、E9046・E9047、字面の正規化の表 (`./data` と `./database`、`::ffff:10.0.0.1`、末尾の `.`、`{ prefix = "" }`)。

**L2b spawn の子に `[scope]` の env.vars の名前を渡す【変】(S。L2・EF13 の後)**
- EF13 の基本の組に、根の `[scope]` の env.vars の名前 (前置きを含む) を足して子に渡す (細分化 4.4、改修計画 :163。0.2 の 3)。範囲の表は下ろしが根の kasane.toml から作る定数にし、R1 の範囲の表と同じ置き場を使う。getenv の照合は R4。
- 試験 (process.rs、VM とネイティブ): `[scope]` に書いた名前が子に渡り、書いていない親の変数は渡らない。

**L3 `[allow]` の照合と門 (M。L2・EF11 の後)**
- 依存ごとの要承認の葉の和 (版 2 の推論から。uncertain の残る関数は上限を超えたものとして扱う) が `[allow]` の行に含まれなければ E9045。`--accept` でもトークンでも通らない。行を書き換えるのは kasane.toml の差分。
- 根のモジュールの行も同じ表で照らし、fix は上限の中でしか uses を書かない (LLM-5)。
- 試験: 上限を超える依存が `--accept` で通らない (段 2b の終わりの条件)。fix が上限を超える葉を書かない。

**L4 lock の比べ方を細分化 6.3 の形にする (L。L1 の後)**
- lockapi.rs の split_effects (:67-81) と effect_change (:107-120) を、署名の中のすべての効果の並び (`uses`・`impls T<[..]>`・`impl T<[..]> for`・境界の `<[..]>`・関数値の型の `uses [..]`) を切り出して比べる形にする。残りの字面が同じで効果の並びだけが違えば E9061 にしない。covered (:95-97) は effects.rs の包含と lock に固定した展開で見る。
- 葉の表の版が lock と違うとき: 旧 lock の指す旧いソース (lock の hash で引く。手元に無ければ取り寄せを案内して止める) を、宣言の効果を捨てて本体から新しい表で数え直し (EF2 の推論を記憶の中で)、新の依存と比べる。本体から決まらない位置は版 1 の写し (b) で写して印を付け、違えば止めて手で承認させる。
- E9062 を分ける (信頼の変換の決定 31): 精密化 (依存のソースが同じで、版の更新で狭まった) は知らせて `ksn lock` が門なしに書き直す。依存の版上げによる狭まり・公開の定義の追加・unsafe と native の減少は今どおり E9062 で止め、トークンなしの `--accept`。表の版上げで初めて見えた要承認の葉は E9060 で止め、文面で分ける。性質の葉の追加は知らせるだけ (time.wall は目立たせる)。
- 試験 (lock_v4.rs): 細分化 6.3 の例 (`impls std.io.Write<[io.fs]>` の書き換え、stdlib の付け替えで生えた state・alloc) で依存が変わっていなければ止まらない。ui を使う依存の io.display が初めて見えた形は止まり、文面が分かれる。性質の葉の追加は止まらない。依存の版上げで狭まったら E9062。

**L5 lock の記録 (M。L1・EF11・EF12 の後)**
- `effects` (葉の和。検証・申告の印と親の要約。値は EF12 の KIR の効果の表から)、`externs` (link 名・記号・申告の葉・panics・強制の範囲「プロセス全体 / なし」)、`unsafe_blocks` (fqn・タグ・理由・本体の hash)、`full_power` (EF11 の印と理由)、`trusted` (根の `[trusted]` の行の写し)、最上位の `ksn`・`stdlib`・`effect_table`。lock の ksn の版・stdlib の hash・表の版が今と違えば E9048 (信頼の変換の決定 15。ksn の版上げのたびに止まることは Q19)。
- 関数単位の全権の印の門 (EF11 から移した): 前の lock の `full_power` と比べ、依存の pub 関数が新しく全権の依存を経由するようになったら lock の門 (cli.rs:4428-4440) に掛ける。
- `[scope]` の範囲の拡大の門 (信頼の変換 :445、改修計画の決定 14): L2 の正規形の関数で正規化した根の `[scope]` の字面を lock に写し、前の lock より広がったら (根の追加・前置きの短縮・ポートの範囲の拡大) `ksn lock --diff` のトークンを求める。狭まりは知らせるだけ。
- `ksn lock --diff` の先頭に前提の一覧の差分を 1 行ずつ出し、まず親の単位で見せる (細分化 6.6)。
- 試験: 各キーが書かれる。extern が増えると `externs` の差分が門に掛かる。ksn の版を変えたビルドで E9048。lock_v2.rs の `g1_a_new_full_power_mark_is_gated` (:429) の隣に、依存の pub 関数が新しく全権の依存を呼ぶようになると門に掛かる試験。lock_v4.rs に「`[scope]` の根を足すと門に掛かり、狭めると掛からない」。

**L6 `reviewed_from`【不変】(S。L1 の後)**
- project.rs:571 の E9012 と tomlstrict.rs:644-650 の試験を外し、`{ hash = "…", reviewed_from = "…" }` を受ける。書くのは `ksn lock --diff` の後の承認 (cli.rs の write_trusted、:4627 付近) だけで、初めての承認では書かない。lock の `trusted` にも写す。
- 試験: 面を変えて `--diff` の後に承認すると `reviewed_from` が前の hash になる。初めての承認では無い。`ksn fix` と LSP の直しの候補が `[trusted]` と `reviewed_from` を書かない (段 2 の終わりの条件)。

**L7 G13 の total の判定と lock の term (M。L1 の後)**
- kir_term.rs の閉路の判定を支配の検査に替える (段 0 の shortcut を外す)。2.13 の規則 2 の形 (頭の `p < e`、e がループの外で頭を支配、戻る辺はどれも p + 1) を支配の木で確かめる。
- lock 版 4 の `[[package.api]] term` に総称でない pub の関数の印を書く。依存の total → may_diverge は E9060 の門。逆向きは L4 の E9062 の扱い。
- 支配の検査に替えるコミットで tests/term_baseline.json を取り直し (段 0 の基準線は旧い判定で取ったもの)、理由ごとの件数の差を CHANGELOG に書く。その次のコミットで tests/term_stats.py を run_tests.py に入れ、取り直した基準線の total の割合を下げられない門にする (decisions/README.md の 2 章のとおり段 2b)。
- 試験: 再帰・相互再帰・while・loop・dyn・extern・join・recv が may_diverge、range と Vec の for が total。lock の term の差分の 2 方向 (段 2b の終わりの条件)。

**L8 初めての依存の承認と依存の .a (S〜M。L1 の後)**
- 初めての依存も承認の門を通す (決定 24)。git・registry の依存の `[native] static` は拒み、C のライブラリは根の `[native]` で指定させる。path の依存は今どおり (根と同じ作業ツリーの C は根の `[native]` に寄せる形を案内する)。
- 試験: 新しい git の依存を足すと `--diff` のトークンが要る。git の依存の static は止まる。
- 当たりうる止まる条件: Q19。

**L9 /proc などを覆う io.fs.write の `[scope]` の全権の印 (S。L2・EF11 の後)**
- 正規化した io.fs.write の範囲が `/proc`・`/sys`・`/dev` かその下を明示で覆う (`"/"` は覆わない。細分化 4.3) なら、process.spawn と同じ全権の印を check と lock に付ける。
- 試験: `"io.fs.write" = ["/proc/self"]` で印が出る。`"/"` では出ない (その代わり E9046 の文面と同じ注意を出す)。

**L10 `.ksnl` → `.ksn` の改名【不変】(L。L1〜L9 の後。lock の作り直しと同じ回)**
- 入力言語 7.2 の手順。数は裁定 18。
  1. `distributed_files(root)` を 1 つ置き、load_dir_sources (project.rs:620-633)、try_package_hash (:1036-1039)、unsafe の面 (:1222)、copy_distributed (cli.rs:5073-5081)、依存のキャッシュの掃除が使う。判定は `Path::extension()`。先に `.ksnl` のまま寄せて差 0 を確かめる。
  2. 拡張子の字句 (18 行) と `.ksnh` ⇔ `.ksn` の組 (ksnh.rs・ksnh_sync.rs・cli.rs の `ksnh_line` と `format!("{}.ksnl", ..)`・E9050・refactor.rs の組・project.rs の attach_ksnl と :107・:123-131・:172-175、`Source.ksnl` の欄)、bindgen_c.rs のドットなしの `trim_end_matches("ksnl")`、bindgen の書式の鍵、explain の E0059・E9016・E9050、LSP の languageId、stdcache.rs、kir_lower_agg.rs・check_cache.rs の試験のパス、selfhost/resolve の load.ksnl:10・:29、tests/doc_examples.py、tools/linear_native.sh、editors/vscode (syntaxes/kasane.tmLanguage.json:6 の `"ksnl"` など)。ドットなしの字句 `'ksnl'`・`"ksnl"` は Rust の外も全件当たる (入力言語 7.2。`grep -rnE "['\"]ksnl['\"]"` で探す。bench/run_bench.py:340 の `ext`、Python の検証スクリプトの `*.ksnl` の glob: spec/tools/check_all.py:59-60・tests/native_ratio.py・tests/engine_compare.py ほか)。
  3. `git mv` の 2334 本、`\.ksnl\b` の置換 (`ksnlint` を壊さない)、.gitattributes の 2 行。
  4. `.ksnl` があれば E9049 で止め、`ksn fix` が改名する (中身は変えない)。依存の `.ksnl` は読まない。
  5. 全パッケージの lock を版 4 で作り直す (79 本。版 2 の 22 本は hash を持つ)。bench の FFI の課題の fixture の lock と `[trusted]` の hash も作り直し、差分を CHANGELOG に書く (Q7 で認められた形)。
- 意味が変わるスクリプト (selfhost の compare.py 9 本、bench の読み込み、fuzz) は段 3 で `.ksnr` を入れるときに作り直すので、ここでは拡張子だけを直す。
- 試験: 改名の前後で全試験の件数が同じ (vendor の直し忘れでパッケージが空になるのを捕まえる)。run_tests.py が呼ぶスクリプト (check_all・engine_compare・native_ratio・doc_examples・verify_reference・term_stats) の対象の件数も前後で同じ (check_all の files() は glob が空でも誤りにしないので、直し忘れると 0 件のまま黙って通る)。ベンチのプロンプトのファイル名 (run_bench.py:40・:45 の `src/bench.ksnl`) が変わることを 2bV の E1 の記録に注記する。`.ksn` と `.ksnl` の両方がある依存は E9049。`.ksnr` だけを書き換えた依存は hash が変わらず読まれない。B5a の差分試験で KIR が同じ。
- 履歴の文書 (CHANGELOG の過去の項・結果.md の過去の結果・実装計画の済の項) は置換しない。
- 当たりうる止まる条件: Q19。
- 実施の記録 (2026-12-08): 済 (他の枝の取り込み後に `scripts/rename_ksnl_to_ksn.py all` で作り直し、`.ksnl` 0 本。lock は `ksn lock --upgrade` と `ksn update` で書き直し、承認が要るものは利用者の承認のとおり `--accept` した)。L11 は廃止 API が無く何もしなかった。

**L11 廃止 API の削除 (S)**: B4 で廃止と決めた API があればこの移行に乗せる (改修計画 段 2b)。無ければ何もしない。

**2bD 利用者向けの移行の文書 (文書だけ。S。L10 の後)**
- 改修計画 段 2b の「公開アルファの利用者向けの移行 (決定 7)」。ALPHA (日英) と CHANGELOG に移行の順を書く。最初に「unsafe・native を使う依存は `[trusted]` の行が無いと止まる (fix はこの行を書かない)」(決定 7)、次に `ksn fix` で改名 → `[trusted]`・`[allow]`・`[scope]` を人が書く → `ksn lock --upgrade` と承認。
- explain (日英) に E9045〜E9049、チートシート (日英) に `[allow]`・`[scope]` と `.ksn`、known-limitations (日英) に `[scope.<依存>]` が予約だけであること。
- 実施の記録 (2026-12-08): 済。ALPHA (日英) の 6 章に移行の順、チートシート (日英) に旧拡張子の E9049 を足した。explain の E9045〜E9049 と known-limitations (日英) の `[scope.<依存>]` の記述は既に揃っていた。

**2bV 段 2b の区切り (S)**
- フル検証・2 回ビルドの比較。guarantees.toml の G2 (lock の効果の欄)・G9 (path を含む全依存の hash と版 4)・G13 (status を「前段」に) の tests と reason。
- E1 を 1 回 (`--tag e1-2b`) 回して結果.md に記録する (根に `[allow]` の行が無ければ上限なしと読む Q18 の推奨が採られれば受理は変えないので、判定はせず、ベンチの道具が `.ksn` で動くことの確かめを兼ねる。Q18 が推奨と違う答えなら決定 9 の閾値で判定する)。比べる元は 2a で既定にした最後の測定 (`e1-2a` か測り直しの `e1-2a-rN`)。

**段 2b の終わりの条件の照合 (改修計画 :485・自走の計画 :150)**

| 条件 | 作業 |
|---|---|
| リポジトリに `.ksnl` が 0 本 | L10 |
| 全パッケージの lock が版 4 で、3.5 の段 2 のキーを持ち、tomlstrict が新しいキーを知っている | L1・L5・L10 |
| 上限を超える依存が `--accept` で通らない | L3 |
| /proc などを覆う `[scope]` に全権の印 | L9 |
| 性質の葉の追加が門に掛からず知らせるだけ | L4 |
| ksn の版・stdlib の hash・表の版が違うと止まり `--upgrade` に案内 | L5 |
| 表の版を上げても依存が同じなら差分が出ず、初めて見えた要承認の葉は分けた文面で止まる | L4 |
| 版 1〜3 の lock の試験 | L1 |
| lock に term、may_diverge と total の試験、term の差分の 2 方向 | L7 |
| `reviewed_from` を書くのが lock の承認だけ (fix と LSP は書かない) | L6 |
| `[scope]` の範囲の拡大と、関数単位の全権の印の増加が門に掛かる | L5 |
| 公開アルファの利用者向けの移行の案内 (決定 7) | 2bD |

## 3. 段 2 の直後 (範囲の実行時の強制と G14)

段 3 と並べてよい (別の worktree と CARGO_TARGET_DIR のときだけ)。段 2 の測定で終わらないときは段 6 へ下げてよく、それまで証明書 (段 3) の G2 の範囲は「強制なし」、G14 は「未」と書く (信頼の変換 7.3・決定 17)。

**R0 測る (測定だけ。S。2 つに割る)**
- R0a (最初に。段 2a の前でもよい): WSL2・CI (GitHub の ubuntu-latest)・Debian 12 で、Landlock の ABI (`landlock_create_ruleset(NULL, 0, LANDLOCK_CREATE_RULESET_VERSION)`)、`/sys/kernel/security/lsm` に landlock があるか、seccomp の filter が使えるか。試作の C (scratchpad) で `.preinit_array` の関数が共有ライブラリの初期化子より先に走るかを確かめる。
- R0b (R7 の後): apps と examples と selfhost/driver (裁定 23) と E1 の OS の課題 6 本を強制ありで回し、動かないものを数える。
- 結果を新しい docs/plan/実装計画.d/g14-measure.md と CHANGELOG に書く。
- 当たりうる止まる条件: Q22 (ABI が足りない)・Q24 (動かないものが残る)。

**R1 fs の範囲の照合 (L)**
- 照合は Kasane で書いた std の入口の本体 1 つ (決定 17): 字面の正規化 (L2 と同じ関数の規則)・成分単位で最も長く一致する根の選択・根の Dir を最初の取得のときに開く遅延の preopen・io.fs.write の根に限り無い根を mkdirat で作る。範囲の表は、下ろしが根の kasane.toml と lock から作る定数 (KIR の global) にする。
- カーネルの呼び出しの層: sysrt.c の beneath_open (:362-380) を、読みは RESOLVE_BENEATH だけ、書きは RESOLVE_BENEATH|RESOLVE_NO_SYMLINKS にする。書きの側に openat O_CREAT・unlinkat・renameat・mkdirat の beneath 版をそろえる。開いた後に fstatfs で PROC_SUPER_MAGIC・SYSFS_MAGIC、/dev の st_dev を見て Err にする。VM は fs_beneath.rs (:85-110) に同じものを足す。
- wasm は wasi.c の path_open (:299-315) の前で読み書きの別と成分単位の前方一致を客の側で確かめる。Windows は範囲つきの io.fs.* を起動時に Unsupported で止める。木走査も Unsupported。
- 試験 (fs_rooted.rs と新しい scope_fs.rs、VM とネイティブ): 範囲の外の open・create・remove・rename が同じ Err。`..` と木の外への symlink での脱出が Err。`"/"` でも /proc/self/environ が Err。起動時に無い `./out` を後から作って書ける。

**R2 net の範囲の照合 (M)**
- 名前は解決の前に照合、範囲が CIDR だけなら解決を許さない、解決の後は IP を照合、IPv4 を写した IPv6 は IPv4 に戻す、listen は IP の字面だけで名前は InvalidInput、send_to と resolve は呼び出しごと。sysrt.c:646-689 の共通の関数で listen の側は AI_NUMERICHOST。VM は vm/run.rs:1359-1369。
- 試験 (net_more.rs): 範囲の外の connect・listen・send_to が Err。apps/wiki・examples/http の `:0` の待ち受けが通る。

**R3 spawn の範囲の照合 (M。Q21 の後)**
- 実行時が自分で絶対パスに解決し (`/` を含む名前は current_dir か cwd から、含まない名前は PATH)、範囲の絶対パスと完全一致で比べてから posix_spawn (p なし) に渡す (sysrt.c:2130 を改める。VM の proc_op も)。絶対パスをどこに持つかは Q21。
- 試験 (process.rs): PATH の先頭に置いた別の同名の道具が通らない。範囲の外のコマンドが Err。selfhost/driver (ksn・clang・rm・mkdir を名前と変数のパスで起動する) と bench/tasks/process_status の参照解が、範囲を書けば通る。

**R4 env.vars の範囲の照合と子の環境 (S)**
- getenv の前に名前を照合し、範囲の外は None (sysrt.c:1211-1216・vm/run.rs:1347-1349・wasi.c:194)。子に範囲の名前を渡すのは L2b で済んでいる。
- 試験: 範囲の外の変数が None。`{ prefix = "MYAPP_" }` が前置きで通る。selfhost/driver の tool.ksnl の std.env.var (KSNC_KSN・KSNC_ROOT・KSN_STDLIB など) が範囲を書けば読める。

**R5 `ksn test` の自動の範囲 (S)**: 試験ごとの一時ディレクトリ (読み書き)・`127.0.0.1:0` の listen・自分が listen した口への connect を自動で足す (細分化 4.6)。試験: 範囲を書いていないパッケージの `ksn test` で、一時ディレクトリと loopback の試験が通る。

**R6 G14 の表を作る (M。EF15・L5 の後)**
- 効果の和 (L5 の `effects`)・`[scope]`・基本表 (5.1)・含む操作の表 (5.3) から、Landlock の規則 (io.fs.read・io.fs.write の根ごとの読み書きの権利、io.net.* の TCP のポート) と seccomp の拒否表 (葉ごとの拒否と、常に拒む表: ptrace・process_vm_readv/writev・io_uring_setup・bpf・mount・unshare・setns・kexec・init_module・perf_event_open) を作る。許可表の方式は採らない (信頼の変換 2.14)。process.spawn が無ければ execve を拒み、あれば Q21 の答えの置き場 (推奨では `.ksn-trust`) の絶対パスにだけ EXECUTE し、process.spawn の葉が含む操作に子の共有ライブラリの道の読み・EXECUTE を足す (改修計画 :490)。io.display は粗く絞る (細分化 5.3 の表の /dev/dri・表示サーバのソケットなど。信頼の変換 :327)。
- 表は版つきで、hash を `.ksn-trust` に `confine` として書く (0.2 の 4)。
- 試験: 表の生成の単体の試験 (葉ごとに規則と拒否が出る、範囲の根が規則になる)。
- 実施の記録 (2026-12-08): 済 (`stage0/src/confine.rs`。差し込みは R7)。レビュー指摘で、process.spawn に範囲が無いときの根の規則を rx から x に狭め、R7 で「根は x、標準の置き場は rx」に改めた。

**R7 `.preinit_array` での差し込み (M。R6 の後)**
- kir_rt.c に `ksn_rt_confine` を置き、kir_llvm が `.preinit_array` に入れる (ネイティブの Linux だけ)。順は ABI の確かめ → env.args・env.vars が無ければ argv と environ を消す → io.console.in・out が無ければ fd 0・1 を /dev/null に差し替える → io.fs.write の根を作り、起動時に無い io.fs.read の根には規則を置かない (決定 49。R1 の遅延の preopen はこの後に開くだけで、書きの根を mkdirat で作る所は Landlock の前のこの段と同じ規則にそろえる) → no_new_privs → Landlock → seccomp。ABI が下限に足りなければ kir_rt.c:444-462 と同じ形で 101。違反は EACCES・EPERM で今の Result の Err に入る。
- 切り替えはビルド時の 1 か所 (`ksn build` の既定で掛け、`ksn test` のネイティブも含む)。保証に数えるのは `--release` だけ。実行時の環境変数で外す口は作らない (決定 46)。下限の ABI の試験のためだけに、test-hooks の機能の下に ABI を偽る口を置く (リリースのビルドには無い)。
- 試験 (新しい confine.rs、Linux のネイティブ): 全権の依存の extern の C が範囲の外を open・connect・execve すると EACCES・EPERM (攻撃の見本)。ABI を偽ると 101。safe なコードの試験は強制ありで今と同じ結果。
- 当たりうる止まる条件: Q22。
- 実施の記録 (2026-12-08): 済 (枝 w/r7。CHANGELOG の段 2 の直後を参照)。残りは R0b・CI と Debian 12 のカーネルの測定 (Q22)・UDP と UNIX ソケットの宛先 (ABI 4 は TCP だけ)。取り込み後に、`KSN_CLANG_ARGS` に `-fsanitize*` を含むビルド (LeakSanitizer が `/proc/<pid>/task` と ptrace を要る) は G14 の強制の対象から外した (`--untrusted-toolchain` が要り信頼しない印が付くので保証は弱まらない)。

**R8 G14 の区切り (S)**
- E1 の OS の課題 6 本 (参照解と e1-2b の 1 回目の答案) を Linux のネイティブで強制ありとなしで回し、食い違いを数える。目標は spawn を除いて 0 (LLM は呼ばない)。
- 範囲の攻撃の見本 (範囲の外のパス・宛先・コマンド・環境変数、symlink と `..` での脱出) を攻撃の見本.md に足す。
- E1 で範囲の誤り・書き忘れの件数を測る (改修計画 :492)。OS の課題の評価のパッケージの根に `[allow]` と `[scope]` を置く雛形で LLM を 1 回 (26 課題 × 2 × 3 回) 回し、範囲の外の Err・E9046 などの件数を e1.csv と結果.md に記録する (判定はせず記録だけ)。
- 子に要る道が範囲に無いときの EACCES の診断の文面 (`[scope]` に足させる案内。決定 49) を足す。
- guarantees.toml の G2 (範囲の強制の有無を実行系ごとに)・G14 (status と strength を「fail-stop (Linux のネイティブ)」に。env.args・env.vars は OS の拒否ではなく「実行時の消去」と分けて書く (信頼の変換 :327))。docs の engine-matrix・known-limitations (日英。Windows・macOS・VM・wasm は範囲の外) を合わせる。
- 当たりうる止まる条件: Q24。
- 実施の記録 (2026-12-08): 済 (枝 w/r8。R0b を含む。CHANGELOG の段 2 の直後を参照)。強制ありとなしの食い違いは 0 (apps・examples・selfhost/driver 27 パッケージ、E1 の OS の課題 6 本の参照解。g14-measure.md)。e1-2b の 1 回目の答案が無いので参照解だけで比べ、E1 の範囲の誤り・書き忘れの件数は LLM を呼ぶので未測定。Q24 には当たらなかった。

**段 2 の直後の終わりの条件の照合 (改修計画 :491)**

| 条件 | 作業 |
|---|---|
| 範囲の外の取得が VM・ネイティブで同じ Err | R1〜R4 |
| 範囲を付ける葉を許したのに `[scope]` のキーが無いと止まる | L2 (2b で済) |
| 全権の依存の extern が範囲の外を open・connect・execve すると EACCES・EPERM | R7 |
| ABI が足りないカーネルで 101 | R7 (Q22) |
| 証明書の G14 の欄が「fail-stop (Linux のネイティブ)」 | R8 (証明書は段 3。それまで台帳と `.ksn-trust`) |
| E1 の OS の課題の強制ありとなしの食い違いが spawn を除いて 0 | R8 |
| E1 の範囲の誤り・書き忘れの件数 (改修計画 :492) | R8 |

## 4. 順番と並べ方

- **前**: 1cV が済むまでは 2P・R0a (カーネルの測定)・EF16 の下調べだけ。
- **段 2a**
  - 2aS → EF1 → (EF2・EF3) → EF6 → EF10 → EF9 → (影の採点し直し) → EF8 → EF11 → EF12 → EF16 (Q14 の後) → EF17 → EF4 (枝) → 2aM → 2aV。
  - EF13 (Q16)・EF14 (Q17)・EF15 は【変】の束で、EF3 の後ならいつでもよい。EF4 の前に入れる。
- **段 2b**: L1 → L6 → L2 (Q18) → L2b → L3 → L4 → L5 → L7 → L8 → L9 → L10 → L11 → 2bD → 2bV。
- **段 2 の直後**: R0a → (L2 の後) R1 → R2 → R4 → R5 → R3 (Q21) → (L5 の後) R6 → R7 → R0b → (2bV の後) R8。
- **直列に当てるもの**: cli.rs の check と lock の流れ (EF11・EF12・L1・L3〜L6・L10)、kir.rs (EF3・EF8・EF12)、effects_exact.rs (EF2・EF9・EF10・EF17)、kir_llvm.rs (EF8・R7)、sysrt.c (EF13・EF15・R1〜R4)、共有の文書 (CHANGELOG・guarantees.toml・チートシートの日英・engine-matrix・explain・decisions/)。1 つの作業ツリーなら全部を直列にする。
- 2aM の最中 (ksn のバイナリを固定している間) は、測っているバイナリを作り直さない。

## 5. E1 の計画のまとめ

| 段 | 測定 | 比べる元 | 判定 |
|---|---|---|---|
| 2a | 採点し直し (影と枝): 1c の 1 回目の答案 156 本。LLM: 同じ日に枝 (`e1-2a`) と 1cV のビルド (`e1-2a-off`) で 26 課題 × 2 × 3 回ずつ + FFI の課題 2 × 3 回 | 採点し直しは e1-1c、LLM は同じ日の `e1-2a-off`、FFI は 0M | 決定 9 の閾値。2 回直しても超えたら Q23。FFI は記録だけ |
| 2b | LLM 1 回 (26 課題) | 2a で既定にした最後の測定 (`e1-2a` か `e1-2a-rN`) | 記録だけ (Q18 が推奨どおりなら受理を変えない。違えば決定 9) |
| 2 の直後 | OS の課題 6 本を強制ありとなしで (LLM なし)。範囲を書かせる雛形で LLM 1 回 (26 課題) | 強制なし | spawn を除いて食い違い 0。範囲の誤り・書き忘れの件数は記録だけ |

- 条件は max_tokens 32000・LiteLLM (`--base`・`--api-key-env LITELLM_API_KEY`)・nemotron-3.5-lightning-30b-a3b と inkling-2-small。数え方は bench/e1_csv.py の列に従う。チートシートは 2a で 22 葉の文に変わるので、2a の LLM の測定は入の側を新しいチートシート、切の側を古いチートシートで同じ日に取り直す (stage1bc-steps.md:491 と同じ考え方。2a は「一度に移る」ので、1b のような規則ごとの切と入はしない)。判定の主は採点し直し (標準誤差がおよそ 4 ポイントある別の日の LLM の測定どうしを 5 ポイントで比べない。stage1bc-steps.md:745)。
- LLM の呼び出しは 1 回の測定で最大 624 回 (修理 3 回)。2a は切と入で 1 回 1248 回、測り直しは最大 2 回 (決定 9 の「2 回直しても」) なので最大 3744 回。2b の 1 回 624 回、2 の直後の 1 回 624 回、FFI の課題の最大 24 回 × 3。

## 6. 止まる条件と承認 (approval-queue.md に積む)

判定の決まりは stage1bc-steps.md の 6 章と同じ。設計文書に推奨があって既定として採れるもの (1.1) は 6.2 に書いて decisions/ の 2 章に記録する。承認を求めるのは、2.2 の項目、推奨の無い決定、推奨どうしが両立しない決定、公開アルファの利用者を壊して `ksn fix` の機械の移行が書けない変更、設計の主張が実物で成り立たないこと、同じ回帰を 3 回直せないことだけである。番号は stage1bc-steps.md の Q13 の続きにする。

### 6.1 承認を求めるもの

Q14〜Q21 は 2026-12-06 に利用者がすべて推奨どおりに承認した (docs/decisions/README.md の 4 章)。

| 番号 | 項目 | 推奨 | 止めている作業 |
|---|---|---|---|
| Q14 | std.display の C (ui の 1,208 行と SDL3・wgpu-native・FreeType・HarfBuzz) を std に移すと、処理系の C ランタイムと信頼の土台が大きくなる。利用者の決定 (std に移す) と信頼の変換 5.7 (C ランタイムを縮める) の推奨がぶつかり、外部ライブラリの扱い (今は build.sh が wgpu-native を取り寄せる) と VM での呼び方の推奨も無い | display_rt.c という別の埋め込みの単位にし、io.display を使うプログラムだけに書き出す。5.7 の表と信頼の土台の表に行を足し、ライブラリは利用者の系の共有ライブラリを名前で引いて証明書の前提に名前と版で載せる (std.tls の libssl.so.3 と同じ形)。ksn は取り寄せない。VM は ksn が書き出した共有ライブラリを dlopen する (VM で io.display を Unsupported にする代案は、ksn run の既定が VM で ui の test --both がフル検証に入るので、利用者の決定と食い違う) | EF16 (下調べと表は進める) |
| Q15 | extern に `uses .. panics ..` を必須にする (E4034)。設計どおり fix は埋めないので、公開の利用者の extern はすべて手で葉を選ぶまで止まる | 設計 (決定 13・細分化 7.1) どおり必須にする。文面に link 名・記号名・22 葉の一覧を出し、ALPHA と CHANGELOG に移し方を書く | EF10 の既定化 (影と実装は進める) |
| Q16 | spawn の子に渡す環境を基本の組だけにする。親の環境に頼っていた利用者の子 (たとえば子に渡したつもりの API キー) が黙って変わり、fix で移せない。リポジトリでも selfhost/driver の子 (ksn・clang) が KSN_STDLIB などを暗に継いでいる (裁定 23) | 細分化の決定 4・26 どおり絞る。selfhost/driver は `cmd.env` で明示に直し、`Command.env` での明示を CHANGELOG・ALPHA (日英) に書く | EF13 |
| Q17 | tls の CA を固定パスの一覧で読む。`SSL_CERT_FILE`・`SSL_CERT_DIR` で CA を差し替える使い方が効かなくなり、fix で移せない | 細分化の決定 12 どおり固定パスにし、connect_with の ca_file を案内する | EF14 |
| Q18 | 根のパッケージに `[allow]` の行が無いときの意味。設計は依存の行が無いときだけを決めていて (要承認の葉なし)、根の扱いに推奨が無い。「要承認の葉なし」と読むと、既存のアプリがすべて止まり、fix で書かせることもできない (承認は人だけが書く) | 根は行が無ければ上限なしと読み (今と同じ)、`[scope]` も求めない。lock と後の証明書に「根の上限なし・範囲なし」と書き、G14 の表もその葉を絞らない。根に行を書けば上限と範囲が効く | L2・L3 の根の扱いだけ |
| Q19 | lock 版 4 への移行で人の手が要るもの: 依存の `[allow]` の行を書く、初めての依存の承認、git・registry の依存の `.a` の禁止、`.ksnl` のまま公開された依存を読まない (再公開が要る)。`ksn lock --upgrade` と人の承認で移るが、`ksn fix` では移せない。さらに版 4 の後も、ksn の版上げ (stdlib の hash の変化) のたびに全利用者の check が E9048 で止まり、`ksn lock --upgrade` が要る (信頼の変換の決定 15) | 改修計画の決定 7・24・43 と信頼の変換の決定 15 どおり。`ksn lock --upgrade` の文面に、最初に `[trusted]` と `[allow]` が要ることを書く。ksn の版・stdlib の hash だけが違い依存の効果と面が同じなら、--upgrade はトークンなしで書き直す (依存が変わったときだけ門に掛ける) | L1 の版 4 を書くコミット・L5 の E9048・L8・L10 |
| Q20 | 依存として読まれるパッケージで D5 の決まらない形を E4035 の誤りにする。公開の依存は、型の注釈か完全修飾を足すまで使えなくなり、fix で移せない形が残りうる | 決定 15 どおり誤りにする。EF9・EF10 の後に残った理由ごとの件数を添え、fix で直せる理由は fix に入れてから切り替える | EF17 の誤りへの切り替えだけ (縮めることと警告は進める) |
| Q21 | 信頼の変換 2.14 (:327)・細分化 4.1・4.2 (:325・:345)・11 章の 20 は、process.spawn の範囲の名前を `ksn lock` が絶対パスに解決して lock に書き、その絶対パスにだけ EXECUTE を許すと推す。しかし lock はリポジトリに入るので機械ごとに違うものになり (`/usr/bin/git` と `/opt/homebrew/bin/git`)、設計の主張が実物で成り立たない。推奨案は最上位の信頼の変換を直すことになる | lock には `[scope]` の字面を書き、絶対パスへの解決は `ksn build` の時に行って成果物 (段 3 までは `.ksn-trust`、段 3 から証明書) に書き、実行時と G14 の EXECUTE はそれと照らす。承認されたら信頼の変換 2.14・細分化 4.2・11 章の 20 を直す (stage1bc の Q1 と同じ形)。影響する使用はリポジトリでは selfhost/driver (ksn・clang・rm・mkdir) と bench/tasks/process_status | R3・R6 の EXECUTE |
| Q22 | G14 を Linux のネイティブに既定で掛け、Landlock の ABI 4 に足りなければ 101 で止める (信頼の変換の決定 46) と、Linux 6.7 より前のカーネル (Debian 12・Ubuntu 22.04 など【推】) では公開の利用者の実行体と `ksn test` のネイティブが 101 になり、`ksn fix` では移せない。開発と CI (WSL2・ubuntu-latest) が当たるかは R0a の結果で補う。**R0a (2026-12-07)**: WSL2 (カーネル 6.18) は ABI 7 で Landlock も seccomp の filter も有効、開発の環境は当たらない。CI と Debian 12 は未測定 (g14-measure.md) | 測った ABI を添えて聞く。案は (a) 下限を実測に合わせて列ごとに強制の有無を書き (網は ABI 4 のときだけ)、足りない列は証明書で「強制なし」にする、(b) G14 を段 6 へ下げる (決定 17 の逃げ道) | R7 の 101 の既定と R8 |
| Q23 | (条件つき) 2aM で、文面と fix を 2 回直しても (3 回目の測定でも) 決定 9 の閾値を超えた場合 | 22 葉への移行を既定にしない。測った数と、超えた符号 (枝の採点し直しの codes1 で分けたもの) を添えて聞く | EF4 の既定化 |
| Q24 | (条件つき) R0b・R8 で、apps・examples・selfhost/driver・E1 の OS の課題が強制ありで動かない (spawn 以外の食い違い) 場合。信頼の変換 2.14 の「safe なコードの実行時の違いは 0」が成り立たない | 見つかった時点で中身を添えて聞く | R8 の区切り |
| Q25 | (条件つき。2aS の影の件数による) 版 2 で未知の効果名を E4033 で拒むのは受理を減らす。今は parser が名前を検証しないので、公開の利用者のコードに誤字の効果名が通ったまま残りうる。fix は候補が 1 つに決まるときだけ当て、それ以外は移せない。コーパスで fix が当てられない E4033 が 0 件でなかった場合 | 件数と例を添えて聞く。推奨は版 2 で拒み、候補が 1 つの場合は fix が当て、残りは文面の候補で人が直す | EF4 の E4033 の既定化 |

### 6.2 承認を求めずに既定として採ったもの (decisions/ の 2 章に書く)

- 決定の番号は文書名を付けて引く (「改修計画の決定 15」(D5 を誤りにする) と「信頼の変換の決定 15」(ksn の版で止める) のように、同じ番号が別の決定を指すため)。
- 22 葉 (要承認 13・性質 9)、取っ手の操作は io.handle、state は操作に付ける (局所・欄の Atomic も)、process.exit は性質、env.args は要承認、io.console.err を分ける、io.handle は読み書きに分けない (細分化の決定 1〜3・7・10・22・23、改修計画の決定 21)。
- uses には葉だけ、ワイルドカードなし、`[allow]` に限り親の略記を受けて展開を lock に固定 (改修計画の決定 20、細分化の決定 6)。
- 効果多相は明示の E・P だけで名前は EF・PF、欄の dyn は効果変数で総称にし fix が展開 (改修計画の決定 22、信頼の変換の決定 40)。省略形は E4036。
- 総称の pub の関数は KIR に宣言を写して検算し、インスタンスの無いものは「宣言 (検算なし)」と数える (信頼の変換の決定 41)。
- extern の葉は fix が埋めず、bindgen の既定も葉を書かない (改修計画の決定 13)。std.task.await_js の宿主の import も extern と同じに扱う (細分化 7.5)。必須にする所だけ Q15。
- 移行は一度に移り、リポジトリと公開の利用者の移行は `ksn fix --weaken` を人が 1 回打つ形にする。親を葉に写す E4032 の直しは広げではないので `--weaken` なしで当てる (0.2 の 1)。ベンチの fix には `--weaken` を付けない。
- state の付与と Command のビルダーの alloc は信頼の変換 7.3 (:664) のとおり【変】の束 (EF6・EF4 の 1b)。
- 全権の印の関数単位の推移は KIR の呼び出し図で数え、インスタンスの無い総称の pub の関数だけ TAST で数える (0.2 の 2)。process.spawn の印は 2a、/proc の `[scope]` の印は 2b (信頼の変換 7.3)。関数単位の印の lock の門は lock 版 4 の `full_power` が入る L5。
- 依存として読まれるパッケージの uncertain を 0 にし、根の `ksn check` は警告 (改修計画の決定 15)。誤りへの切り替えだけ Q20。
- 門に掛ける変化と E9062 の分け方 (信頼の変換の決定 9・31、改修計画の決定 14。`[scope]` の範囲の拡大と関数単位の全権の印の増加を含む)、lock 版 4 のキーは信頼の変換 3.5 の表で段 3 のキーは予約 (信頼の変換の決定 30)、`unsafe_modules` のモジュール名は `trusted.unsafe` の `modules` に移す (信頼の変換 3.5 の :426)、ksn の版・stdlib の hash の違いで止める (信頼の変換の決定 15。版上げごとに止まる扱いは Q19)、`reviewed_from` は lock の承認だけが書く (改修計画の決定 37)。
- `[scope]` の 6 葉・字面の決まり・キーが無ければ止める・Windows で範囲つきの io.fs.* は Unsupported・wasm は客の側の照合・`ksn test` の自動の範囲・`[scope.<依存>]` は予約して知らせるだけ・証明書に載せる範囲の字面・env.vars の前置きの表・spawn の子の基本の組の中身・旧いソースの数え直し (細分化の決定 9・13〜16・20・21・26・27)。子に `[scope]` の env.vars の名前を渡すのは L2b (0.2 の 3)。
- G13 は 2.13 の 7 つの規則、待つ io は may_diverge、標準の反復子は段 5 で決める、term は lock と証明書だけ (信頼の変換の決定 18・47)。term_stats の門は 2b で、支配の検査に替えた後に基準線を取り直してから。
- G14 は保証を `--release` だけに数え、ABI 4、実行時の環境変数で外す口なし、子は継承、Linux だけ、io.display は粗く絞る、env.args・env.vars は「実行時の消去」と分けて書く、io.fs.write の根は起動時に作り無い io.fs.read の根には規則を置かない、子に要る道は EACCES の診断で `[scope]` に足させる (信頼の変換の決定 46・49・50、:327)。既定で掛けて古いカーネルで 101 にすることは Q22。
- 改名は段 2b で lock 版 4 と同じ回、移行の期間なし、読む集合とハッシュする集合を 1 つの関数から (改修計画の決定 43、入力言語 7.3・7.4)。
- 影の切り替えは `KSN_2A` の 1 つ。符号は E4032〜E4036・E9045〜E9049・E9065 (想定例 U18 の仮の番号 E4027〜E4031 は使わない)。
- G14 の表の hash は段 3 まで `.ksn-trust` に書く (0.2 の 4)。abort の終了コードは 101 にそろえる (0.2 の 5)。
- 2a の E1 は「一度に移る」ので規則ごとの切と入は取らず、判定の主は採点し直し (枝のビルドで e1-1c の答案を採点し直す) にし、LLM の測定は同じ日に切と入を取る (stage1bc-steps.md:745 の方針)。FFI の課題は 0M と比べて記録だけ。
- 段 2 の直後の E1 では、範囲を書かせる雛形で範囲の誤り・書き忘れの件数を記録する (改修計画 :492)。

## 7. 移行の表

| 変更 | 壊れるもの | 移し方 | 機械で移せるか |
|---|---|---|---|
| EF1・EF4 (22 葉) | 親の名前を書いた uses・効果引数 (apps 約 280 関数・selfhost 約 700・examples 約 3000【推】と公開の利用者のすべて) | `ksn fix --weaken` | 移せる |
| EF1・EF4 (E4033) | 未知の効果名 (今は拒まれないので誤字が残りうる) | 候補が 1 つなら `ksn fix`、ほかは文面の候補で人が直す | 一部 (件数は 2aS の影で数える。fix で当てられないものが 0 件でなければ Q25) |
| EF6 (state)・ビルダーの alloc | Atomic・ロック・チャネル・join を使う関数のヘッダ | `ksn fix --weaken` | 移せる |
| EF9 (A8、E4036) | 省略形の `Fn` 境界、欄の dyn | `ksn fix` | 移せる |
| EF10 (extern の欄) | すべての extern | 手で葉を選ぶ (文面が一覧を出す) | 移せない (Q15) |
| EF13 (子の環境) | 親の環境に頼る子 | `Command.env` を足す | 移せない (Q16) |
| EF14 (CA) | `SSL_CERT_FILE`・`SSL_CERT_DIR` の差し替え | connect_with の ca_file | 移せない (Q17) |
| EF16 (std.display) | ui の内部 (公開の API は変えない)。ui_demo の `[trusted]`・`[native]` | 手で消す (リポジトリの中だけ) | — |
| EF17 (D5) | 依存として読まれるパッケージの決まらない呼び出し | 型の注釈か完全修飾 | 一部 (Q20) |
| L1・L5 (lock 版 4) | すべての lock。版 4 の後も ksn の版上げのたびに E9048 | `ksn lock --upgrade` と承認 (依存が同じならトークンなし) | 承認つきで移せる (Q19) |
| L2・L3 (`[allow]`・`[scope]`) | 要承認の葉を使う依存 | 人が `[allow]`・`[scope]` を書く | 移せない (Q18・Q19) |
| L8 (依存の .a) | git・registry の依存の static | 根の `[native]` に移す | 移せない (Q19) |
| L10 (改名) | すべての `.ksnl` と、`.ksnl` のまま公開された依存 | `ksn fix` (自分のもの)。依存は再公開 | 自分のものは移せる (Q19) |
| L6・L7・L9・L4 | 無し (記録と門が増えるだけ) | — | — |
| R1〜R7 | 範囲の外を使う形 (範囲は新しいので既存は無いが、selfhost/driver の spawn と env.var は根に範囲を書くまで Err)。Linux 6.7 より前のカーネルで公開の利用者の実行体が 101 | 範囲を書く。カーネルを上げるか Q22 の答え | 移せない (Q22) |
| 0F2 の fixture | FFI の課題の lock と `[trusted]` の hash | L10 で作り直す (Q7 の形) | 移せる |

---
確かめていないこと: この文書を作る間、ビルド・試験・ksn は 1 度も動かしていません。行番号は HEAD a5f4fc0f (stage0/src は cc7e4ff6) で下調べが照らしたもので、同じ作業ツリーで 1b の変更 (cli.rs・check_cache.rs など) が未コミットで進んでいるため、cli.rs の行は着手のときに必ず照らし直します。次の点もまだ確かめていません。
- 利用側の uses の件数 (1 行の正規表現の概数。複数行の uses と期待値のファイルを除いていない)。
- WSL2・CI のカーネルの Landlock の ABI と LSM の有効 (R0 で測る。ABI 4 は 6.7 からという点は記憶による)。
- `.preinit_array` が共有ライブラリの初期化子より先に走るか。
- SDL3・wgpu-native・FreeType・HarfBuzz を利用者の系の共有ライブラリとして引けるか (wgpu-native はふつう系に入っていない)。
- OpenSSL が `SSL_CTX_load_verify_locations` だけを使ったとき環境変数を読まないか。
- 細分化 3 章の 106 件が今の stdlib の pub の関数を網羅しているか (EF2 の網羅の試験で確かめる)。
- std/fs.ksnl の write_atomic と std/http.ksnl の境界の今の行。
- 批評の後: cli.rs の行番号は作業ツリーでは 1b の未コミットの変更で一様に +7 ずれている。kir_suspend.rs・project.rs:107-175 の行、ksnui_gpu.c の PNG の範囲、利用側の uses の延べ数 (裁定 9)、kasane.lock 79 本と `.ksnl` 2334 本が追跡されているか (git を使わずに照らしたので作業ツリーの数)、SDL3 が DISPLAY 以外 (WAYLAND_DISPLAY・XDG_RUNTIME_DIR) を読むときに R7 の environ の消去で io.display が動くか、VM の今の abort の終了コード。

## 批評で当てなかったもの

- 4 つの観点の批評 (facts・design・approvals・order) の指摘はすべて実物で確かめて当てた。重なる指摘 (trust-overhaul-open.md の行番号は facts と design、決定の記録の S3 は design と approvals、E1 の範囲の誤りの測定は design と approvals) は 1 つにまとめて当てた。当てなかった指摘は無い。
