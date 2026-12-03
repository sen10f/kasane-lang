# 段 1a (信頼の境界) の実装の手順書

自走の計画 (trust-overhaul.md) の段 1a を作業に割ったもの。2026-12-03 に 6 つの柱の下調べ・まとめ・批評のワークフローで作った。行番号は作った時点のもの。止まる条件 (4 章) は利用者に聞いてから解く。

## 0. 待つ必要

待たずに着手する。待つのは次の 2 つだけ。
- 最後の E1 の測定。前提が 2 つある。
  - 基準線を 33b3d30b の条件 (max_tokens 32000・26 課題・2 モデル × 3 回) で取り直す (trust-overhaul.md:115・:122、改修計画.md:455)。
  - LiteLLM の接続先を利用者に確かめる。
- 止まる条件 S1・S3・S5 に当たる作業: T7 (全体)、L2 の ui_demo の分、T2・T5 の native の面。S2 は F3d を止めない。

## 裁定 (実物で確かめた前提)

1. **依存の `[native]` はリンクされない【確】**
   - 根の manifest だけがリンクされる (cli.rs:251・:2399・:5137)。
   - 穴は、承認なしに受理され lock に載らないこと。1a はリンクの挙動を変えない。
   - 見本 2b の文 (攻撃の見本.md:99) は、ldd で確かめてから P1 で直す。
2. **lib の無い extern の数**: ui 48、examples 1、stdlib 1 (rt_panic)、tests/data 12、docs 3。ほかに .rs の埋め込みが約 23【推】。
3. **ネイティブでの意味**: `lib:sym` は dlopen、lib の無い `sym` はリンク時に解決する (kir_llvm.rs:862-874)。wasm の `env:` は import。設計の「lib の無い extern は dlsym(RTLD_DEFAULT)」(改修計画.md:126) はネイティブでは当たらない → S1。
4. **E9016**: try_package_hash は、パッケージの外の static アーカイブで E9016 を返す (project.rs:941-946)。ui は `../native/libksnui.a` を持つ。影響は ui_demo と native_ratio の examples の下限。フル検証の ui の各パッケージは影響を受けない (run_tests.py:278-289)。
5. **`pub(std)`**
   - std の非 pub は、関数の道では既に std の中だけで見える (check.rs:1723-1728)。メソッドの道 (check.rs:1722 付近の `p.funcs` だけを引く所) が `.sig` のメソッドを見ない。
   - 穴は read_try・write_try・fd。実行で通ることを確かめた。
   - 構文は足さず、仕様に書き、decisions/ に記録する。
6. **全権の印は 1a で付ける**: 正本は信頼の変換 :658 と改修計画.md:453。decisions/README.md:33 を直す。印は表示と門だけに使い、check の合否は変えない。
7. **path の依存の編集の重さ**: 改修計画.md:706-708 の提案 1 は採らない。止まらずに知らせるだけ。
8. **E9063 は 1a**: 想定例 :1102 を直し、trust-overhaul-open.md:35 を消す。
9. **thread の panic**: join は panics never (thread.sig:14) だが、下ろしは満杯と deadlock で panic する (kir_lower_thread.rs:9・:13)。表の行の印で持ち、G4 の扱いを利用者に聞く (S2)。
10. **決定 11**: 全権の印の面の定義として M1 で扱う。見本 5 は F2 の承認に閉じ込め、印を付けて終える。
11. **名前で決めている所はほかにもある**: kir_llvm.rs:902-943 の本体の差し替えと kir_opt.rs:361。これらは R1 が守るので、R1 を最初に置く。
12. **依存の tests/ は読まれない** (project.rs:545・:561-563)。cli.rs:661 の依存の tests の組は消すだけ。

## 1. 作業 (1 作業 = 1 コミット。先に回帰試験を足し、直す前に落ちることを確かめる。CHANGELOG と guarantees.toml を同じコミットで直す)

量は S (〜百行) / M (数百行) / L (それ以上か移行が重い)。

**P1 下の文書の食い違いを直す (文書だけ。S)**
- trust-overhaul-open.md の :6・:11・:23・:25・:28・:30・:35・:37 を優先の規則で解いて消す。:34 は 2b に回す。
- あわせて直す: decisions/README.md:33、想定例 :1102、細分化 :197・:453・:639 (裁定 5)。

**R1 `ksn` の予約 (S)**
- 触る所
  - project.rs:10-17 の RESERVED_NAMES に `ksn` を足す (:324 と cli.rs:1111 に効く)。
  - project.rs:355 に `|| dn == "ksn"` を足す (BUNDLED には足さない)。
  - cli.rs:731 の package_name_rule の matches に `ksn` を足す。
  - explain.rs の E9004・E1001。
- 試験 (sec_deps.rs)
  - `name = "ksn"` が E9004 になる。
  - `src/ksn/thr.ksnl` が E1001 になる。
  - `fn ksn.thr.exec` が E1001 になる。
  - impl・test の種類から `ksn.` の鍵が入らない。
  - unsound/name_ksn (見本 4b)。
- refactor.rs:384 で名前 `ksn` が拒まれるようになることを文書に書く。

**V1 TcpStream の std の中だけの定義 (S)**
- 触る所
  - net.sig:33 の `pub` を外す。
  - check.rs のメソッドの可視性の検査を `p.funcs.get(..).or_else(|| p.sigs.get(..))` にする。
  - std の非 pub への違反は、E1124 の説明を広げて使う (refactor.rs:1422 の自動 pub に掛からない)。
- 試験 (check_diag.rs): `s.fd()`・`s.read_try(..)`・`s.write_try(..)` が E1124 になる。http_tls.rs が通る。
- 移行
  - stage0/tests/data/unsound/linear_task_branch_leak.ksnl:5 を、消費しない別の呼び出しに替える。
  - チートシート.md:521・docs/en/cheatsheet.md:521・設計_多重化したネット.md:9。
  - decisions/。

**L1 extern を api の記録に (S)**
- lockapi.rs:17-44 の api_of は、extern なら pub を見ずに `extern:<fqn>` と link 名つきのヘッダで記録する。
- compare で、`extern:` が増えたら E9060、消えたら E9062、link 名が変わったら E9060。
- 試験: lock_v2.rs:156 を、本当に extern を足して E9060 になる形に直す (G2 の tests の名前と合わせる)。extern を消して E9062 になることを足す。

**T1 `[trusted]` を受ける (S)**
- validate_manifest (project.rs:498-503 の E9007) に trusted を足す。形は `依存名 → {unsafe, link, native} → {hash, reviewed_from?}` (決定 23)。`reviewed_from` は 2b まで拒む。
- tomlstrict.rs の節の許可と正規形の順 (`package, unsafe, native, trusted, dependencies`)。
- `trusted_of(root)` を足す。依存の kasane.toml の `[trusted]` は効かせない。
- 承認前の行の形は S5。

**T2 面の hash (S)**
- project.rs に `surface_hashes(dp)` を足す。
  - unsafe: `[unsafe] modules` の正規の文面と、module_allows_unsafe (check.rs:282-291) と同じ一致の src の下のファイル。
  - link: L1 の extern の正規の文面と link 名を fqn の順に並べたもの。
  - native: `[native]` の表の正規の文面と、static のアーカイブのバイト列。
- 連結の形は try_package_hash (project.rs:932-962) に合わせる。
- native の面のパッケージの外のアーカイブは S3 を待つ (その間はパッケージの中のものだけ)。
- 単体試験を付ける。

**T3 unsafe の面を根の承認で効かせる + E9063 (M)**
- 触る所
  - cli.rs:656-667: 依存の組は、根の `[trusted]` の unsafe の hash が一致するときだけ、src の下だけに作る。
  - E5001 の 4 か所 (check.rs:2754・:2776・:4325、tast_rules/unsafe_calls.rs:87) で、依存のファイルなら「根の [trusted] に無い」と言い、安全な標準 API の候補を出す (想定例 :1010-1016)。
  - E9063 を explain.rs に足す。1a の表示は、lock の記録の差と hash の旧 → 新 (S6 の案。止まらない)。
- 試験
  - sec_deps.rs:90 を 4 本に分ける (無いと止まる、hash が合えば通る、面を変えた版上げで E9063、面に触らない版上げで承認が続く)。
  - unsound/self_unsafe・依存に置いた fn_cast (見本 2a・5)。
- 移行: examples/ui_demo に `[trusted] ui unsafe` を足す。

**T4 link の面を効かせる (S〜M)**
- check.rs:804 の check_declarations で、依存の extern は根の link の承認が無ければ E5001 (link の文面) にする。
- 試験: unsafe と link の交差。
- 移行: ui_demo に `[trusted] ui link` を足す。

**M1 全権の印 (パッケージ単位) と「経由」(S〜M)**
- 判定: 効いている許可 (根の `[unsafe] modules`、依存なら根の `[trusted]` の unsafe・link) か、native_libs が空でないものに印を付ける。std・core・alloc を除き、根にも付ける。依存のグラフを推移的にたどって「経由」を求める。
- 出す所: cmd_check_opts の 1 行の要約、JSON の `full_power`・`via_full_power`、unsafe_report。
- 試験: native だけ・extern だけ・core.ptr だけ (見本 6)・経由・std だけ (付かない)。
- decisions/ に記録する。

**L2 registry・path の依存を lock に記録して比べる (M〜L。S3 の答えの後)**
- write_lock_v2: api を registry にも書き、path に hash・api を足す。path の依存が引く依存も書く (決定 12)。
- cmd_lock の git の限定を外す。verify_lock (project.rs:972-1125) で 3 種を共通に比べる。
- tomlstrict.rs の :458・:467・:529 の限定を外す。
- 試験: registry_sig・path_sig (E9060)、path の本体だけの編集が E9022。
- 逆にする試験: lock_v2.rs:204・lock_v3.rs:253 (G9 の reason)。
- 最初に path の依存の試験を grep し (14 本・約 28 か所【確】)、壊れるものを同じコミットで直す。

**L3 リポジトリの lock の作り直し (S〜M)**
- path の依存を持つ 19 本を `ksn update` で作り直す。
- 確かめ方: run_tests.py に加えて、examples の全パッケージの `ksn check` を手で回し、native_ratio を見る。

**T5 native の面を効かせる (S〜M。S3 の後)**
- cli.rs:341 の check_lock で、依存の `[native]` に根の `[trusted]` の native を要求する。依存の `[unsafe] native = true` (project.rs:495-497) は依存自身の宣言として残すが、承認には数えない。
- 試験: native_link.rs の DEP_LIB の根に `[trusted]` を足す。unsound/self_native (見本 2b)。
- 移行: ui_demo に `[trusted] ui native` を足す。

**G1 A6 の承認のトークンと門 (M)**
- `ksn lock --diff` が依存ごとに `dep@<8桁>` を出す。`--accept dep@tok` は今の差分と一致したときだけ通す。
- 門に掛かる依存 (E9060・E9063・印の増加・経由の増加。信頼の変換 :443-448) には、名前だけの `--accept` と `--all` を拒む。E9061・E9062 はトークンなしで通す。
- 前の印は lock 版 3 の記録から計算する (キーは足さない。決定 23)。
- explain.rs:198-200 の E9060・E9063 の文面と cli_help.rs:30 を直す。
- 試験: `--accept` の 12 か所にトークンを付ける。トークンが違う・古い・`--all` なら拒む。

**G2 承認が `[trusted]` の hash を書く (M)**
- `--accept dep@tok` が根の kasane.toml の hash と reviewed_from を書く。名前と項目は人だけが書く (想定例 :572)。
- tomlstrict の正規形で、原子的に書く。
- 試験: `ksn fix` と LSP が `[trusted]` を書かない。

**G3 枠 (人が置く全体の許可) による承認 (M。G1・G2 の後。利用者の決定 2026-12-03、decisions/ の 4 章)**
- 枠の場所は `/etc/ksn/policy.toml` の 1 か所だけ。環境変数・`~/.config`・パッケージの中からの上書きは作らない。Linux 以外では枠は無いものとする (ホストの開発は Linux だけ)。
- ksn は読む前に、ファイルと親のディレクトリ (`/etc/ksn`・`/etc`) が root の持ち物で、group と other に書き込みの権が無いことを確かめる。満たさなければ枠を無いものとして扱い、警告を 1 行出す (fail-closed)。
- 枠の中身: 根が宣言してよい効果の葉の上限 (`[scope]` の範囲を含む) と、`[trusted]` なしで使ってよい全権の依存 (名前と unsafe・link・native の面の hash)。正規の文面は tomlstrict で読む。
- 判定: 根の宣言・依存の効果・全権の印・使う全権の依存の面の hash がすべて枠の中なら、承認済みと扱う (「枠による承認」)。判定は check・build・run のたびに計算し直し、lock の記録 (承認の種類と枠の hash) は表示にだけ使う。
- 自動で承認するのは、lock に人の承認の記録が無いものだけ。人が承認済みの状態からの広がりは、枠の中でも G1 の門に掛ける。
- `ksn lock --diff` と check の要約に、承認が人か枠 (と枠の hash) かを出す。
- 試験: 枠の中の新しいパッケージが通る。枠の外の葉・全権の依存で止まり、はみ出した所だけを示す。root 以外が書ける枠は無視される。人が承認済みの lock からの広がりは枠の中でも門で止まる。試験は枠の場所を差し替える隠しの切り替え (test-hooks) で回す (製品の ksn には差し替えの道を作らない)。
- 前提として書くこと (チートシートの日英・known-limitations): AI のアカウントに sudo が無い。判定に使う ksn の実行体を AI が書けない。WSL は Windows の側から `wsl -u root` で root になれるので OS の守りは効かない。AI のプラグインの書き込みの禁止 (例: Claude Code の deny) は守りではなく案内である (コマンドの文字列の照合なので `sh -c` やスクリプトで抜けられ、普通の設定は AI が書き換えられる。利用者の決定 2026-12-04)。
- 残る問題 (G3 では解かない): G1 のトークンは `ksn lock --diff` の出力から AI も読めるので、人の承認を AI が代わりに打つことは止まらない。G4 で解く (利用者の決定 2026-12-04)。
- 実行時の強制は G14 (段 2 の直後) で、枠を Landlock・seccomp に下ろす。

**G4 root の持ち物の承認の記録 (M。G3 の後。利用者の決定 2026-12-04、decisions/ の 4 章)**
- 目的: 門に掛かる承認 (G1 のトークンの承認と G2 の `[trusted]` の hash の書き込み) を、AI のアカウントが書けない所に人が置いた記録でしか効かないようにする。リポジトリの `kasane.toml`・`kasane.lock` と `ksn lock --accept` は AI が書け・打てるので、それだけでは人の承認と数えない。
- 有効にする道: 枠 `/etc/ksn/policy.toml` (G3 と同じ確かめ方の root の持ち物) に `approvals = "root"` があるときだけ効く。無いとき・枠が無いときは今どおりで、check の要約に「人の承認は AI の手で偽れる (G4 が無効)」を 1 行出す。製品の ksn に、枠のほかから有効・無効を切り替える道を作らない。
- 承認のコマンド: `sudo ksn approve <依存>@<トークン>`。実効 uid が 0 でなければ終了コード 2 で拒む。トークンの門は G1 と同じ判定を使い、通れば今の `ksn lock --accept` と同じく lock と `[trusted]` を書いたうえで、承認の記録を書く。G4 が有効なとき、`ksn lock --accept` は門に掛かる依存を終了コード 2 で拒み、`sudo ksn approve` を案内する (門に掛からない E9061・E9062 だけの依存は今どおり名前で通る)。
- 承認の記録: `/etc/ksn/approvals/<根のパッケージの正規の絶対パスの sha256 の先頭 16 桁>.toml`。中身は根の正規の絶対パスと、依存ごとに承認した時点の lock の項目 (署名・unsafe_modules・native_libs・面の hash など門の判定に使うもの) と `[trusted]` の面の hash。root の持ち物・0644、`/etc/ksn/approvals` も root の持ち物で group と other が書けない。書くのは一時ファイルからの rename。読む前の確かめは枠と同じ (O_NOFOLLOW で開いた fd の持ち主と権、親のディレクトリ)。満たさない記録は無いものとして扱い、警告を 1 行出す (fail-closed)。
- 判定: G4 が有効なとき、check・build・run・test は、各依存の今の lock の項目と根の `[trusted]` の面の hash を、記録の承認済みの状態と G1 と同じ門の判定で比べ、門に掛かる差 (広がり・面の hash の食い違い・全権の印の増加) があれば新しい診断 (空いている E90xx。案内は `ksn lock --diff` と `sudo ksn approve`) で止める。AI が `kasane.lock` や `[trusted]` を手で書き換えた広がりもここで止まる。狭まりは止めない。
- 基準: 有効にした直後は記録が無いので、`sudo ksn approve --baseline` が今の状態を全部記録する (人が今の状態を見たうえで打つ前提を cli のヘルプに書く)。記録の無い依存は、G3 の枠が覆えば枠による承認 (今どおり)、覆わなければ止める。
- 試験: test-hooks の下だけで効く差し替え (枠の場所と承認の置き場、実効 uid の判定) で回す。見ること: 有効なとき `ksn lock --accept` の門に掛かる承認が拒まれる。差し替えた root の下の `approve` で通る。lock を手で書き換えた広がりが止まる。書ける記録は無視される。無効なときは今どおり。uid と mode の確かめは単体試験で引数を渡して確かめる。
- 前提として書くこと (チートシートの日英・known-limitations・explain): AI のアカウントに sudo が無い (パスワードなしの sudo や、人が直前に打った sudo の記憶でも崩れるので、AI は sudo の無い専用のユーザーで動かすのが確実)。`sudo` で走らせる ksn の実行体を AI が書けない所 (root の持ち物) に置く。WSL は `wsl -u root` で破れる。承認はリポジトリと一緒に動かない (機械ごと・CI ごとに承認する。動かすには人だけが持つ鍵の署名が要り、チームで使う段で決める)。プラグインやフックの禁止は案内であって守りではない。

**F3a KIR の Func に `origin` (M。振る舞いは変えない)**
- kir.rs:1116 に `origin` を足す。文面では user を省き、`stdlib`・`rt` だけを書く。版は上げない。
- Func の構造体リテラルを直す (kir_opt.rs・kir_debug.rs・kir.rs・debug.rs・vm/run/dbg.rs・kir_suspend.rs ほか)。
- 確かめ方: `ksn kir` の往復、kir_dump_diff.py、attr_diff.py。

**F3b 公理の表 (M)**
- 新しく kir_axioms.rs を作り、各行に名前・署名・本体の hash・uses・panic を持たせる。panic の行には前提の印を付けられる (S2)。
- 対象: `ksn.ptr.check_*`・`ksn.thr` の固定の補助・`ksn.chan.rt` の固定の補助・`ksn.atm.*`。
- 偽の「9 個すべて」(kir_lower_thread.rs:282-286・kir_lower_chan.rs:496・kir_lower_task.rs:75) を本当の効果に直す。

**F3c 生成の補助の表と効果の注釈 (M〜L)**
- Module に `gen` の表を足し、`origin = rt` との組で引く。利用者の関数の鍵と重なったら下ろしで止める (枠の `F.new`・`F.poll` は `ksn.` の外)。
- `Op::EffNote{uses, may}` を、spawn と枠の new の前に置く。Op を網羅する match をすべて直す。DCE で消さない。
- 試験: unsound/name_gen_collision。

**F3d 名前による免除を表引きに置き換える (M)**
- kir.rs:3271-3285 と kir_suspend.rs:57-59 を消す。残すのは CONST_FN・STATIC_FN だけ。
- (i)・(ii)・(iii) を見る。panic は表の行の印で扱う (S2 を待たない)。
- 試験: kir.rs の単体試験 4 本、unsound/name_new (見本 4a)、check_all.py の grep。
- 確かめ方: 入れる前後で退避の件数の差を 0 にする。native_ratio・engine_compare・threads・suspend・spawn_send・interp_parity・ui の `test --both`。

**V2a WriteDir の型 (M)**
- 触る所: fs.sig、FsK (kir.rs:690-721)、kir_lower_fs.rs、kir_lower.rs:1569、vm/run.rs、kir_exec.rs、kir_llvm.rs、fs_beneath.rs、sysrt.c、wasi.c。
- 書きは RESOLVE_BENEATH|NO_SYMLINKS。Windows は Unsupported。uses は io.fs のまま。
- 試験: fs_rooted.rs (作る・追記、`..`・絶対パス・symlink を拒む、Dir に書くと E1108、偽造が E3006、`--both` で一致)。

**T7 lib の無い extern の禁止と link の制限 (L。S1・S5 の後)**
- E1031・E1032 を足す。例外は stdlib のファイルの rt_panic だけで、ファイルで判定する。
- bindgen の `--link` を必須にする。
- 移行は裁定 2 の件数のとおり。想定例 :569 の `libc.so.6:time` の形と整合させる。

**(段 2 の直後に回す) V2b** remove・rename・make_dir。

## 2. 順番

- **流れ S**: R1 → V1 → L1 → T1 → T2 → T3 → T4 → M1 → [S3 の答え] → L2 → L3 → T5 → G1 → G2 → G3 → [S1・S5 の答え] → T7 → G4
- **流れ K**: F3a → F3b → F3c → F3d → V2a
- **P1**: いつでもよい。
- **並べ方**
  - 流れ S と K を並べるのは、別の worktree と別の CARGO_TARGET_DIR のときだけ。
  - CHANGELOG・guarantees.toml・チートシートの日英・engine-matrix・decisions/ は、合わせるときに直列に当てる。
  - 1 つの作業ツリーなら全部を直列にする。

## 3. E1 と移行

- **作業ごと**
  - 答案に届きうるのは R1 と V1 だけ (ベンチは `[unsafe]` が無い。run_bench.py:36)。
  - コミットの前に、verify_reference.py と、段 0 の答案の `.fd(`・`read_try`・`write_try`・`ksn.` の grep の件数を見る。
- **段の最後に 1 回**
  - 前提: 基準線を 32000・26 課題で取り直し、LiteLLM の接続先を利用者に確かめる。
  - 1a の commit を WSL でビルドし、同じ条件 (`--tag e1-1a`) で測る。pass@1 は 6 回の平均。fix の後に残る診断は `attempts[].codes` から集計する。
  - 悪化した課題で 1a の符号が出ているかを見る。閾値を超えたら R1・V1 のコミットを revert して測り直す。2 回超えたら利用者に戻す。
  - チートシートの変更は、測る前にすべて入れる。
- **移行の表**: 元の表のとおり。ただし次を直す。
  - ui_demo は T3・T4・T5 の各コミットで `[trusted]` の行を足す。
  - examples は手で check する (run_tests.py は回さない)。
  - stage0/tests は、path の依存の約 28 か所を L2 で直す。

## 4. 止まる条件 (まとめて 1 回だけ聞く)

| 項目 | 止まる作業 | 内容と案 |
|---|---|---|
| S1 | T7 | 静的アーカイブの記号の書き方。設計の前提 (dlsym) がネイティブでは違う |
| S2 | F3d は止めない | panic の前提を G4 の除外にするか、join を may にするか (後者は 1b) |
| S3 | L2・T5・T2 の native | パッケージの外のアーカイブ。案 (a) 名前とパスだけを面に入れる、(b) ui の C の部分をパッケージの中に移す |
| S5 | T7・T1 の細部 | wasm の `env:` と msvcrt の扱い、承認前の `{}` を受けるか |

- **知らせるだけ (decisions/ に書く)**
  - S4 (path の依存の編集のたびに E9022)
  - S6・S6' (移行は lock --diff と承認。fix は `[trusted]` を書かない)
  - `pub(std)` は構文にしない
  - 印は許可で判定し、根にも付ける
  - E9061 はトークンなし
  - link 名の変化は E9060
  - E9063 は 1a
  - `ksn.chan.rt.wait` は生成の側
  - link のパス形は拒む
  - std.display は 1a を止めない

## 5. 終わりの条件の照合表 (改修計画.md:454-455)

- 元の表のとおりで、次の 4 行を直す。
  - 「registry・path の E9060」の作業は L2 (S3 の後)。
  - 「`ksn.` の鍵の拒否」に impl・test の道の試験を足す。
  - 「名前の前置きの免除が無い」は、panic を表の行の印にした F3d で満たす。
  - 「生成の補助の鍵との衝突」の試験は F3c に置く。
- 「読みの Dir から書けない」は今もう成り立っている (fs_beneath.rs:81・:105 の O_RDONLY)。V2a の E1108 の試験で固定する。

---
確かめていないこと: 実行したのは read_try・write_try・fd と `name = "ksn"` の check だけです。どちらも通りました。次の点は試していません。L2 で壊れる試験の実数、F3c で直す Op の match の数、native_ratio が ui_demo の失敗で落ちるか、F3a の印字がダンプの比較を揺らすか、見本 2b のリンクの有無。手順書の行番号は、本文で触れたもののほかは照らしていません。

重要な危険が 1 つあります。今の検査の免除 kir_suspend.rs:58 は、`.new` で終わる鍵をすべて免除しています。そのため、`ksn` を予約する R1 だけでは見本 4a は塞がりません。塞ぐには F3c・F3d が要ります。