# 検査の規則の地図

どの診断コードをどのファイルのどの関数が出すか。`stage0/src/` を grep して作った表です (規則を動かすと変わる)。

## 検査の流れ

1. `check.rs` (旧い検査の残り。宣言・トレイト・効果の宣言・線形の消費義務・unsafe の表面) と `types.rs` (型推論。型の規則の一部もここで報告) が走る。
2. `tast_check.rs::check` が `types::TypeCk` で型を決め、`tast::build` で TAST を作り、`tast_rules/*.rs` の規則を順に走らせる。**借用・ライフタイム・移動・可変性・効果の判断の本体は TAST**。
3. `kir_borrowck.rs` は KIR 上の借用検査 (`ksn kir --borrowck` 相当、`cli.rs:1210`)。通常の `ksn check` の判断には使わない (照らし合わせの補助)。
4. `borrowck.rs` は括弧・カンマの文面の補助だけ (診断なし)。`refs_check.rs` は字句と推論済みの型だけで E3060 などを出す。`with_check.rs` は `with` の E3043 など (大部分は TAST へ移した)。

## TAST の規則 (`tast_rules/`)

| ファイル | 出す診断 |
|---|---|
| `moves.rs` | E3002 E3003 E3005 E3006 E3040 E3041 E3042 (移動・線形・`with`。Copy でない static からの move も E3002 (`t.S.m()` の `self` を値で受けるメソッドも)、static の受け手への `&mut self` のメソッドは E3005、意味の基準 V4) |
| `borrows.rs` | E2074 E3010 E3050 (借用の重なり・スレッド越し) |
| `lifetimes.rs` | E2037 E3010 E3020 E3030 E3043 (領域・持ち出し) |
| `mutability.rs` | E3031 |
| `effects_exact.rs` / `effects_inst.rs` / `effects_conv.rs` / `captures.rs` | E4020 E4025 / E4001 E4002 (効果の厳密・実体化ごと・変換・閉包の取り込み) |
| `impl_sig.rs` | E1112 E1122 E2046 E4021 E4025 |
| `type_eq.rs` / `ref_levels.rs` | E2020 E2023 E2024 |
| `exhaustive.rs` | E2021 E2052 |
| `bounds.rs` | E2030 |
| `discard.rs` | E2042 |
| `oneway.rs` | E2055〜E2073 (書き方は 1 通り系。E2056 は破棄の見える所有物 (利用者の `Drop`・`derive [Drop]`・ロックのガードと、それらを欄・型引数・標準の入れ物に持つ型。match の腕では型引数も) を `_名前` で受ける束縛 (D6)。E2069 は線形な値を値で持つ `Option` には出さない (`if let` の暗黙の `_` が E3003 になるため)) |
| `unsafe_calls.rs` | E5001 E5003 E5005 (`core.ffi.trampoline` の閉包) |

## 旧いパスに残る規則 (`check.rs` / `types.rs` / `infer.rs`)

| 系 | コード | 出す場所 (関数) | 残る理由 |
|---|---|---|---|
| 型推論 | E2001 E2022 E2025〜E2029 E2044 E2045 E2049 E2053 E2054 | `types.rs` (`infer_inner`・`finish_literals`・`report_undetermined`・`check_try_err` ほか)、`infer.rs` (`annotate_int_lits`) | TAST を作るための型決めそのもの。TAST の前段なので移せない |
| 型の一致・境界 (旧側) | E2020 E2023 E2024 E2030 E2037 | `types.rs` | TAST の規則と二重。型決め中の報告が残る (TAST 版が主) |
| 可変性 (旧側) | E3031 | `types.rs` (`need_mut`) | 型決め中の判断。TAST 版 `mutability.rs` と併存 |
| ぶら下がり | E3030 | `types.rs::check_dangling` | 型の位置に依る旧い判断 |
| const の型 | E2075 | `types.rs::check_def` (`interior_mut`) | 内部可変の型 (Atomic・Mutex・RwLock とそれを欄・要素に持つ型) の const を拒む (意味の基準 V3)。static の E2031 と同じ場所で宣言の型だけを見る |
| 初期化式の純粋さ | E4026 | `cli.rs::stateful_inits` | 初期化式から届きうる定義 (名前・関数値・const/static・メソッド (利用者のコードは `call_res` の解決先、標準ライブラリと依存の本体は同じ名前の実装)・`for` の next・演算子のトレイトの実装・名指しで作る値の Drop、評価しない枝も) を辿り、状態を持つ static (内部可変の型、`types.rs::interior_mut`) への言及を拒む (意味の基準 V5)。依存パッケージの初期化式も見る。値の位置の `&t.S` と関数値は除く |
| 予約の名前 | E1001 E1103 E9004 | `cli.rs::package_name_rule`、`project.rs` (`RESERVED_NAMES`・`validate_manifest`) | パッケージ名・依存名に `core` / `alloc` / `std` / `ksn` と予約語を使えない (E9004)。定義の FQN とモジュールの先頭が `core` / `alloc` / `std` / `ksn` の形を拒む (E1001。`impl` / `import` / `test` / `link` はモジュールだけ見る)。`ksn.*` は処理系が生成する補助の鍵で、KIR の検査 (`kir.rs::verify_module`) は名前ではなく公理の表 (`kir_axioms.rs`) と生成の補助の表 (`Module::gen`) を鍵と `origin = rt` の組で引いて扱う。中断する関数 F の枠の補助の鍵 (`F.new`・`F.poll`・`F.resume`・`F.pending`、下ろしが生成する) と同じ FQN の定義は重複の定義 (E1103、`check.rs` の `run`) |
| 標準ライブラリの内部 | E1124 | `check.rs` (`check_visibility`・`check_visibility_members`) | `std.sys.*` の参照と import、`pub` の無い標準の型のメソッド (`.sig` の `TcpStream.fd`・`read_try`・`write_try` を含む) を `x.m()` の形で `core` / `alloc` / `std` の外から呼ぶ形を拒む。名前の道と型推論が記録した受け手の型で決まる (構文 `pub(std)` は無い) |
| 宣言・トレイト・impl | E1021〜E1126 E2031〜E2043 E2047〜E2051 | `check.rs` (`check_declarations`・`check_impls`・`check_derive`・`check_dyn_types`・`check_static*`・`visit`) | 定義の構造だけを見る検査で TAST 不要 |
| 線形の消費義務 | E2032 E3001 E3004 E3005 E3021 | `check.rs` (`check_linear`・`tc_stmt`・`visit`・`count_lifetime`) | 文の並びの走査に結び付く。移動の規則 (`moves.rs`) とは別に残る |
| 参照は二級 | E3060 | `check.rs::typeck`、`refs_check.rs` | 型の宣言と使用の位置の字句検査 |
| 効果・再帰 | E4003 E4004 E4010〜E4016 E4022 E4023 | `check.rs` (`app`・`visit`・`check_declarations`・`check_nested_block_on`) | 呼び出し図の走査 (効果の宣言と `stack N`)。厳密版は `effects_exact.rs` |
| unsafe・FFI・Send | E5001〜E5011 | `check.rs` (`check_unsafe_surface`・`check_extern_sig`・`check_callback_args`・`check_layout_c`・`check_send_sync_site`) | 宣言・署名の形の検査 |
| 依存の unsafe の承認 | E5001 (文面) E9063 | `cli.rs::unsafe_grants` (`project::trusted_of`・`project::surface_hashes`) | 許可の組を作る所 1 か所で、依存の `[unsafe] modules` を根の `[trusted]` の hash と照らす。E5001 の 4 か所の文面は、依存のファイルなら `full_check_loaded` が承認の状態を足す |
| 依存の `[native]` の承認 | E9024 (根の承認の文面) E9063 | `cli.rs::native_grants` (`full_check_loaded` から。`project::trusted_of`・`project::surface_hashes`) | 依存の `[native]` を根の `[trusted]` の `native` の hash (native の面) と照らす。依存自身の `[unsafe] native = true` は `project::validate_manifest` の E9024 のまま |
| 枠による承認 (G3) | (E5001・E9024 に枠からはみ出した所を添える) | `policy.rs::trusted` (`cli.rs::unsafe_grants`・`cli.rs::native_grants`・`unsafe_report::full_power` から)・`policy.rs::note`・`policy.rs::approvals` | `/etc/ksn/policy.toml` を root の持ち物か確かめて読み (`policy.rs::unguarded`)、効果と根の `[trusted]` に無い全権の依存の面の hash がすべて枠の中なら、その依存の項目を承認の表に足す。人が `[trusted]` に書いた依存には効かせない |
| root の持ち物の承認の記録 (G4) | E9064 | `approvals.rs::check` (`cli.rs::check_lock` から。増分検査でも足し直す)・`approvals.rs::gate` (`cli.rs::cmd_lock_as` の差分とトークンにも入る)・`cli.rs::cmd_approve` | 枠に `approvals = "root"` があるときだけ、依存の今の lock の項目と根の `[trusted]` の面の hash を `/etc/ksn/approvals/` の記録 (root の持ち物か `policy.rs::read_guarded` で確かめる) と G1 と同じ門の判定で比べる。`ksn lock --accept` は門に掛かる承認を拒み、`sudo ksn approve` (実効 uid が root) だけが記録を書く |
| `[trusted]` の hash を書く承認 | (E9063・承認待ちの `{}` をトークンで承認) | `cli.rs::cmd_lock` → `cli.rs::write_trusted` (`tomlstrict::emit_manifest_from`) | 門 (G1) を通ったトークンの承認だけが、人が書いた `[trusted]` の項目に今の面の hash を正規形・原子的に書く。名前と項目は足さない。`ksn fix`・LSP は書かない |
| extern の link の書き方 (T7) | E1031 E1032 (E1030) | `check.rs::check_declarations` (`ffi::link_rule`)、名前は `cli.rs::link_libs` (`project::NativeLibs::link_names`) | lib の無い `link "記号"` は E1031。ライブラリが `c`・`m`・宣言したパッケージの `[native]` の名前 (static のアーカイブ名・dynamic の名前) でなければ E1032 (`env:`・`msvcrt` は制限の外)。実行系の形への読み替えは `project.rs::native_link` |
| 依存の extern の link の承認 | E5001 (link の文面) E9063 | `cli.rs::unsafe_grants` が作る `Checker::unlinked`、`check.rs::check_declarations` | unsafe の許可が効いた依存の extern の宣言を、根の `[trusted]` の `link` の hash (link の面) と照らす |
| 依存の lock の記録 | E9020 E9021 E9022 E9060 E9061 E9062 | `project.rs::verify_lock`、`lockapi.rs` (`api_of`・`compare`)、`cli.rs::write_lock_v2` | `git`・`registry`・`path` の 3 種とも hash と公開の署名・効果・`[unsafe] modules`・`[native]` を記録して照らす (段 1a の L2。path の依存も同じ作業ツリーにあることを信頼の理由にしない) |
| lock の承認の門 (G1) | 診断なし (`ksn lock --accept` が終了コード 2 で拒み、何も書かない) | `cli.rs::cmd_lock`・`lock_marks`、`lockapi.rs::compare` の文面 | `ksn lock --diff` が依存ごとに差分と今の記録の hash から作るトークン `依存@<8桁>` を出す。E9060・E9063・全権の印や経由の増加 (前は lock の記録から求める) の依存は、今の差分のトークンを添えた `--accept` でしか承認できない。E9061・E9062 だけなら名前と `--all` で通る。出力は依存ごとの見出しの下に、承認した面の中身 (`project.rs::stored_surface`。保存は `surface_hashes`、hash を求め直して合うものだけ) と今の中身の部品ごとの unified diff (`cli.rs::surface_body`。無ければ今の全文。表示と hash は面の 1 回の読み `cli.rs::surface_read` から作る。G4 では差分の基準を root の持ち物の記録の hash にする。根の `[trusted]` にも枠にも承認の無い面は `[unapproved]` の行と全文 (トークンなし)。保存庫は通常のファイルだけを上限まで読む `project.rs::read_store`。依存の中身の見えない文字は `cli.rs::invisible`・`shown` が `\u{XXXX}` にし、行末の CR は別の 1 行)。check の E9063 は変わった部品の名前だけ (`cli.rs::surface_changed`) |
| 全権の印 (M1) | 診断なし (`ksn check` の `note: full power` の行、`--json` の `full_power`・`via_full_power`、`ksn unsafe`) | `unsafe_report.rs::full_power`・`summary` | 効いている unsafe・link の許可 (unsafe_grants と同じ照らし方) か `[native]` を持つパッケージに印、推移的な依存で経由。合否は変えない |
| 関数単位の全権の印 (EF11) | 診断なし (`ksn check` の `note: full power through process.spawn`・`note: functions that reach full-power dependencies` の行と `--json` の `fn_full_power`、既定の `ksn lock --diff` の `note: dependency functions:` の行) | `unsafe_report.rs::fn_marks`・`fn_summary`、`cli.rs::fn_power_marks`・`dep_fn_power`、TAST の辺は `leaves_v2.rs::graph_record` | KIR の呼び出し図 (`Call`・`FnPtr`・`FnAddr`。節点は単相インスタンスの鍵のままで、定義の名前にまとめるのは出力のとき。スレッドの閉包は spawn した関数が `ksn.thr.start` の前に書く tag から入口 `ksn.thr.site.<閉包>` への辺、`std.task` の閉包は `<閉包>.new` から閉包・`.poll` への辺にし、実行器 `ksn.thr.*`・`ksn.task.*` からの辺は数えない) で、全権のパッケージの関数を推移的に呼ぶ関数に経由の印、版 2 の命令の表で process.spawn を要る命令 (Spawn・Output) か版 2 の行が process.spawn の std の関数に届く関数に全権の印。KIR に無い関数 (インスタンスの無い総称・下ろせない関数) は TAST の辺 (呼び出しと、関数の項目を値として渡す `Path`) で数えて「宣言 (検算なし)」。そのうち関数の値・dyn 越しの呼び出しに届くものは、印が無くても「決まらない」の行に出す。check は根の関数、lock --diff は対象の依存の公開の関数だけを出す。門とトークンには入れない (前の印との比べは lock 版 4 の L5)。合否は変えない |
| 効果の名前 (EF1・EF4、表の版 2 の 22 葉) | E4032 (親の名前) E4033 (表に無い名前) E4034 (欄の無い extern。例外は `core.panic.rt_panic`) | `effects.rs` (表・`EFFECT_TABLE_VERSION`・`check_name`・`covers`・`reduce`・KIR の命令ごとの `op_rule`・test の入口の `entry_effects`)、`tast_rules/effects_exact.rs::name_checks`・`decl_checks`、`fixes.rs` の E4032・E4033 | `uses [..]`・`<[..]`・`Fn*` 境界の効果実引数の名前を表で引く。`ksn fix` は関数の見出しの親を本体の葉ちょうど (E4025 の直し) で、それ以外の親を親の下の葉で、候補が 1 つの E4033 を置き換える。直すまでの間、親の名前は旧い意味で覆う (`ksn fix --weaken` の移行のため) |
| `Fn*` 境界の効果実引数の省略 (EF9、A8) | E4036 (版 2 の EF4 から既定で拒む。前の版で受け付けた省略形) | `effects_exact.rs::decl_checks` (E4036)、`program.rs::elide_fn_effects` (読み替え)、`surface_fix.rs::fn_bound_effects` (`ksn fix` の書き出し。`cli.rs::cmd_fix` がほかの直しの後に、E4010 の関数を除いて当てる。検査が本体まで進まず E4010 の有無が分からないときは当てない) | fix は境界の型パラメータの名前から `EF`・`PF` を決め、境界・型パラメータ列・`uses`・`panics never` を書き換える (検査器の読み替えと同じ形なので KIR は変わらない)。関数自身の欄は最後の ` uses [` (引数・戻り値の fn ポインタ型の欄は見ない)。省略が 2 つ・`panics` が変数・名前のぶつかり・`uses` の無い関数・トレイトの impl のメソッド (E1122 になる)・`stack` を持つ関数・E4010 の関数は触らない (読み替えた `P$F` は E4010・E4011 で `never` と同じに数えるが `PF` は数えないので、判定が変わる) |
| ヘッダと KIR の効果の結び付け (EF12、信頼の変換 2.2 の 7) | E9065 (処理系の不具合。退避せずに止まる) | `kir_lower.rs::link_effects` (下ろしの終わりに毎回)、`kir.rs::effect_table`・`kir.rs::verify_decls`、宣言は `kir_lower.rs::decls_of`・実引数は `kir_lower.rs::note_inst` | verify の後の関数ごとの効果の表を pub の関数のヘッダと照らす。総称の pub の関数は署名を KIR の `decl` の行に写し、各インスタンスが宣言に `inst` の行の実引数を当てはめたものに含まれることを verify が照らす。インスタンスの無い宣言は隠しの `KSN_DECL_STATS` の行で数える (tests/effect_link.py) |
| const の評価の照合 (段 3、信頼の変換 5.5 の 1・改修計画の決定 41) | E9066 (処理系の不具合。退避せずに止まる) | `cli.rs::eval_const_inits` (木走査が値を出した後) → `const_xcheck.rs::check`、下ろしは `kir_lower.rs::lower_consts_lazy`、評価は `kir_exec.rs::run_limited` | 利用者の初期化式を `ksn.const.<名前>` に下ろして kir_exec で評価し、スカラーの値を木走査の値と照らす。extern・利用者の unsafe・`std.process.exit` に届くもの・集成体・下ろせないもの・手数の上限 (1,000 万) を超えたものは照らさず数える (`KSN_CONST_STATS=1`、tests/const_stats.py)。CONST_FN・STATIC_FN の検証の免除はこの一致を前提にする |
| 効果の決まらない呼び出し (EF17、A2・Q20) | E4035 (依存として読まれるパッケージで誤り、根で警告。根ではその呼び出しを除いて縮めた E4025 も出す。除いた呼び出しは panic しうると数え、`panics may` を `never` に縮める案は出さない) | `tast_rules/effects_exact.rs::actual` (呼び出しごとの `sites`)・`def_call` (効果変数の当てはめ)・`check` (E4035 と縮めた E4025)、`cli.rs::full_check_loaded` (根の判定) | 効果変数は境界の impl (`Program::bound_effects`)・型に書いた効果実引数 (`effects_inst::targ_binds`。`Rgs` の 2 つ目に書いた実引数を持つ)・関数とクロージャの値・`Iterator` の impl (`effects_inst::call_binds`)・呼び出し元の型パラメータの境界 (`param_flow_binds`)・明示型引数・引数の型に現れない自由な変数で当てはめる。`dyn Tr<..>` と型パラメータの受け手 (`effects_inst::trait_method_effects`・`bound_recv_effects`)、組み込みの比較・複製 (`builtin_call`)、式の関数値も決める。効果変数を持つ宣言は具体名だけ比べる (省略形の `E$F` の関数は比べない)。`KSN_D5_STATS` は調べた関数の数の `D5N` の行も出す |
| 効果変数で総称にした型のメソッド (EF9b、A8・決定 40) | E4001 E4002 (当てはめた効果で。値を移す所の効果実引数の食い違いも) | `tast_rules/effects_inst.rs::targ_binds` (`bind` から。呼び出し元の変数だけを使う)・`effects_exact.rs::param_flow_binds` (呼び出し元の境界を流す形。D5 と E4001 で同じ)、`tast_rules/effects_inst.rs::trust_of`・`bind_ty` (当てはめに使うのは仮引数と注釈つきの let の束縛をそのまま使う値の型だけ)・`flows` (そこへ入る値を比べ、E4001 / E4002 は effects_conv.rs、分からない値は D5 の決まらない呼び出し effect-arg-unknown)、`types.rs::from_v` (`Rgs` に書いた効果実引数を持つ)、`surface_fix.rs::dyn_field_effects` と `cli.rs::dyn_field_targets` (`ksn fix` の展開。ほかの直しの前に当てる) | 受け手・実引数の型に書いた効果実引数 (`&app.Router<[io.console.out], may>`) と `&dyn Tr<..>` の実引数から、仮引数の型の効果変数を当てはめる。`panics may` の呼び出し元は panic 変数の呼び出し先を覆う。fix は欄の `dyn Tr` (型パラメータがすべて効果・panic の変数のトレイト) に `<E, P>`、型・impl 行・その型のメソッドの署名に `[E: uses, P: panics]` と `<E, P>`、型を引数に受けるメソッド (impl のメソッドを除く) の `uses` に `E`・`panics never` を `P` にする |
| fmt の見送り (段 1b の B2) | W0020 (非致命) | `fmt.rs` (`fix_syntax` が `fmt_hoist::can_shrink` で縮められない 100 文字超えの書き換えを `fold_skip` に記録)、`cli/check_text.rs` (lint と一緒に check のキャッシュに載せる) | 文字列・文字のある行はリテラルの中身を伏せて字句の規則を当てる (`fmt.rs::mask_lits`・`on_masked`)。件数は `tests/fold_floor.py` が理由ごとに見る |
| 下ろせない形 (段 1b の D3) | E9041 W9040 | `cli.rs::lowering_diags`・`lowering_report` (借用検査の遅延の下ろし `kir_lower::lower_user_lazy` の `unsupported`。試験の本体は根にしない: Q10 の判断待ち)、分類は `d3_table.rs::classify`、直しは `fixes.rs` (`ksn fix` は致命の診断が無い回だけ下ろす) | 書き換え先のある fix・正規形の分類は E9041 (`--allow-unlowerable` で W9040)、下ろしの分類と表に無い理由は W9040。根のパッケージの定義だけ。件数は `tests/d3_tally.py` |
| 呼び出しの引数 | E2040 E2041 E2048 | `check.rs::visit`、`types.rs::check_spawn_captures` | 式の形の走査 |

そのほか: `kir_lower_check.rs` は E2036、`program.rs` は E0002・E0067・E1126・E2053・E3020・E4014 (構築時)、`parser.rs` は E0002・E0020・E2021・E2042・E3003 の一部 (構文の段) を出す。

## KIR の検査

`kir_borrowck.rs` (`check`・`check_func`) が E3002 E3003 E3010 E3030 を KIR の上で判断する。`Outcome::Unknown` のときは判断しない。

段 3 の検算器の部品は `kverify/` に置く (`crate::kir` だけに依存し、下ろし・型推論・TAST を参照しない)。`kverify/callgraph.rs` (`calls`・`cycles`・`recursive_keys`) は KIR の呼び出しの木と輪 (Tarjan の強連結成分) で、インライン化の再帰の判定 (`kir_opt.rs`)、深さを引数で渡す輪 (`kir_llvm.rs::depth_sccs`。候補の部分グラフの絞り込みは呼び側)、停止の判定の recursion (`kverify/term.rs::judge`) が共有する (G12・G13)。診断の符号は出さない。 `kverify/depth.rs` (`bounds`) は G12 の (d) で、根ごとに深さの上界 D(r) (根を含む鎖の関数の数。実行時の `ksn.depth` と同じ数え方) か上界の無い理由 (recursion・indirect・extern・missing) を出す。今は隠しの計測 `KSN_DEPTH_STATS` (`kir_term.rs::depth_stats_hidden`、`tests/depth_stats.py`) だけが使う。 `kverify/term.rs` (`judge`・`loop_reasons`・`dominators`・`waits`) は G13 の停止の判定 (2.13 の規則 1〜5。規則 1 の再帰は `callgraph` の強連結成分) で、`kir_term.rs` は lock の `term` (`dep_terms`) と隠しの計測からこれを呼ぶだけ。`KSN_TERM_STATS` は前段 (`lower_user` の直後) の判定に加えて、最終の KIR (`kir_opt` の後に文面から読み直したもの) の判定を `TERMV` の行に出し、`tests/term_stats.py` が関数ごとの total の一致を数える (`--check` は extern 以外の食い違いで落ちる)。既知の穴: KIR の文面は extern の `link` を持たないので、最終の KIR では extern が仮の本体 (`unreachable`) の total に見え、理由が extern・via-extern だけの関数 (apps 35・examples 41・bench 3) が食い違う。 `kverify/memstats.rs` (`count`) は型つきの Ptr を入れるかの測定 (2.1 の 1) で、MemLoad・MemStore・PtrAdd・番地から参照への bitcast を番地の基で slot・field・param (区域の表で型と範囲まで検算になる形)・slot-dyn・buf・opaque に分ける。隠しの計測 `KSN_MEM_STATS` (`kir_term.rs::mem_stats_hidden`、`tests/mem_stats.py`) だけが使う。

`kir.rs::verify_module` (下ろしの終わりと最適化の各パスの後) は効果と panic の包含も見る。診断の符号は出さず、落ちた関数は理由つきで退避する。免除は名前の前置きでなく表引きで決める (F3d): 公理の表 (`kir_axioms.rs`) の鍵の `origin = rt` の関数は行 (署名・本体の hash・uses・panic) と照らし、呼び出し元では行の前提の印 (panic、`ksn.chan.grow` の uses) だけを免除する。生成の補助の表 (`Module::gen`) の関数は、本体の効果を命令 `eff.note` の和と照らし、それを呼ぶ関数では包含を見ない。`eff.note` はそれを含む関数の uses と panics に含まれなければならない。名前の免除は `ksn.const.`・`ksn.static.` (CONST_FN・STATIC_FN) だけが残る (`spec/tools/check_all.py` の 7 が grep で見る)。
