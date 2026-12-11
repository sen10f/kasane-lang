# 実行系の対応表

どの機能がどの実行系で動くかの一覧です。セルは `ok` / `退避: X` / `E****` / `未対応` のいずれかで、根拠はソースの場所 (または `docs/known-limitations.md`・仕様) を書きます。実機の小さな試験で確かめたものではなく、**ソースと既存文書から起こした表**です (確かめていない所は「要確認」)。食い違いを見つけたら、この表を直します。

実行系の略号: 木 = 木走査 (`interp.rs`、`--engine=tree`)、VM = `ksn run` / `ksn test` の既定 (`vm/`)、KIR = 参照実行器 `kir_exec.rs` (`ksn kir --run` で利用者から届く)、LLVM = `ksn build` の既定 (`kir_llvm.rs`)、wasm = `--target wasm32-unknown-unknown` / `wasm32-wasi`、デバッガ = `ksn debug` / `ksn dap` (`debug.rs`。VM の上で動き、`--engine=tree` の木走査版も残る)。インタプリタ同梱のバンドルへの退避は廃止した (段 5 M6。ネイティブに下ろせない形は `ksn build` も `ksn test --both` も E9040)。

| 機能 | 木 | VM | KIR | LLVM | wasm | デバッガ |
|---|---|---|---|---|---|---|
| 手書きの `Drop` | 非対応 (追跡しない。パッケージは VM へ送る) | ok | ok | ok | 要確認 | ok (VM。E9031 は廃止) |
| クロージャ (取り込み・返す・欄に持つ) | ok | ok | ok | ok (下ろせない形は E9040) | ok (単一スレッド) | ok |
| 関数値・関数ポインタ | ok | ok | ok | ok | ok | ok |
| 総称 (単相化) | ok | ok | ok | ok (`kir_lower_mono.rs`) | ok | ok |
| トレイトオブジェクト | ok | ok | ok | ok (`kir_lower_dyn.rs`) | ok | ok |
| `spawn` / `join` | ok (同じプロセスのスレッドを相手に待つ入出力は止まる。`docs/known-limitations.md`) | ok (協調。待つ入出力の中では切り替わらない。同左) | ok | ok | 未対応 (`kir_llvm.rs:566`、E9040) | ok |
| `spawn` の失敗 | 起きない (`SpawnError` と旗を取り除いた) | panic `spawn failed: ..` (101) | 同左 | 同左 | — | 木と同じ |
| チャネル・`Mutex` | ok | ok | ok | ok (`kir_lower_chan.rs`・`kir_lower_sync.rs`。局所の `Mutex` は `m.lock()` の受け手だけで、スレッドへ渡す形は E9040。チャネルの端を `block_on*` / `spawn` の閉包へ move で取り込む形は VM・ネイティブで下りる) | 未対応 (スレッドと同じ理由) | ok |
| `block_on` | ok | ok | ok | ok | ok (単一スレッド) | 要確認 |
| `block_on_threads` | ok (取り消しは次の中断点) | ok | 要確認 | ok (実スレッドは Linux のターゲットだけ。ほかは呼んだスレッドの上だけで走る、`kir_llvm.rs:304`) | 未対応 | 要確認 |
| テストの `?` (Err/None で失敗) | ok | ok (理由を自前で出す) | — | ok (`ksn test --both`) | — | — |
| FFI・`[native]` | ok (`ffi_interp.rs`) | ok | 要確認 | ok | E9040 (`cli.rs:4934`) | 要確認 |
| `std.display` (窓・GPU・文字、EF16) | 要確認 | ok (Linux。build.rs が作った libksn_display.so を memfd から開く、`ffi.rs` の `display_lib`) | 要確認 | ok (`display_rt.c` のビットコードを IR に `@ksn_rt_display_` があるときだけつなぐ) | 未対応 | 要確認 |
| `std.tls` | ok (`net.rs`。記述子は実 fd) | ok | 要確認 | ok | 未対応 | 要確認 |
| std の取っ手の記述子の解放 (G11) | 要確認 | ok (Linux。記述子を持つ取っ手を記述子の上限 40 で繰り返す試験。木走査への退避は失敗。JoinHandle と SSL の記憶は試験なし。G11 の tests) | 要確認 | ok (Linux。同左) | 未対応 | 要確認 |
| `std.net` の非同期 (`accept_async` ほか) | ok | ok | 要確認 | ok (`kir_lower_net.rs`) | 未対応 (`kir_llvm.rs:569`) | 要確認 |
| `[scope]` の `io.fs.read`・`io.fs.write` の照合 (R1) | 未対応 (起動時に 101、`interp.rs` の `run_entry`。入口を通らない `ksn test --engine=tree` などは照合の入口 `scope_table_raw` で panic、`natives.rs`) | ok (`fs_beneath.rs`) | 未対応 (`ksn kir --run`・`--native` は範囲を書いたパッケージでは 101、`cli.rs` の `cmd_kir`) | ok (Linux。`sysrt.c` の beneath の操作。Windows は `ksn build` が止める、`kir_llvm.rs`) | 照合の後の取得が `Err` (ENOSYS、`wasi.c`) | 未対応 (木走査。照合の入口で panic) |
| `[scope]` の `io.net.connect`・`io.net.listen` の照合 (R2) | 未対応 (起動時に 101。入口を通らない道は照合の入口 `std.net.scope_table_raw` で panic、`natives.rs`) | ok (照合は `net.ksn` の Kasane の本体) | 未対応 (`ksn kir --run`・`--native` は範囲を書いたパッケージでは 101) | ok (照合は同じ Kasane の本体) | 未対応 (std.net が wasm32 で未対応) | 未対応 (木走査。照合の入口で panic) |
| `[scope]` の `env.vars` の照合 (R4) | 未対応 (起動時に 101。入口を通らない道は照合の入口 `std.env.scope_table_raw` で panic、`natives.rs`) | ok (照合は `env.ksn` の Kasane の本体) | 未対応 (`ksn kir --run`・`--native` は範囲を書いたパッケージでは 101) | ok (照合は同じ Kasane の本体) | 要確認 (wasm32-wasi も同じ本体を通るが試験は無い) | 未対応 (木走査。照合の入口で panic) |
| `[scope]` の `process.spawn` の照合 (R3) | 未対応 (起動時に 101。入口を通らない道は spawn・output で panic、`process.rs`) | ok (`vm/run.rs` の `scope_cmd`。照合した絶対パスで Command を作り直す) | 未対応 (`ksn kir --run`・`--native` は範囲を書いたパッケージでは 101) | ok (Linux。`sysrt.c` の `spawn_resolve` と posix_spawn。Windows は `ksn build` が止める、`kir_llvm.rs`) | 未対応 (std.process が wasm32 で未対応) | 未対応 (木走査) |
| `ksn test` の自動の範囲 (R5。一時ディレクトリ・`127.0.0.1:0`・自分の口への接続) | 未対応 (範囲を書いたパッケージの木走査は照合の入口で panic) | ok (自分の口は VM のソケットの表、`vm/run/netsys.rs`) | 未対応 (`ksn kir --run` は範囲を書いたパッケージでは 101) | ok (`ksn test --both`。自分の口は記述子を getsockname で見る、`sysrt.c` の `ksn_rt_sys_net_own_port`。Windows は常に無し) | 未対応 (std.net が wasm32 で未対応) | 未対応 (木走査) |
| G14 の OS の強制 (R6・R7。Landlock・seccomp を `.preinit_array` で起動前に掛ける。env.args・env.vars は実行時の消去) | 未対応 | 未対応 (入口の照合だけで OS は拒まない) | 未対応 | ok (Linux のネイティブだけ。`confine.rs` の表と `kir_rt.c` の `ksn_rt_confine`。保証に数えるのは `--release`。Landlock の ABI 4 に足りないカーネルは 101。`KSN_CLANG_ARGS` の `-fsanitize*` のビルドは対象外で `--untrusted-toolchain` が要る。Windows・macOS は範囲の外) | 未対応 | 未対応 |
| 大きな配列 | ok | ok (領域の余白あり、`ulimit -v` で縮む) | ok | ok | ok | ok |
| `char` の Debug | ok | ok | ok | ok | ok | ok |
| NaN | 木・VM・KIR・LLVM で同じ表現 (メモリの NaN のビットは保証しない。仕様) | 同左 | 同左 | 同左 | 浮動小数の書式化は未対応 (`kir_llvm.rs:582`) | 同左 |
| 呼び出し深さ 102 | ok (`MAX_DEPTH` = 100000) | ok (`vm/run.rs`) | ok (`kir_exec.rs:145`) | ok (`kir_llvm.rs` の深さと残りのスタックの検査。信頼のビルド (`--release`、wasm でない、`--untrusted-toolchain` なし) は全関数で検査し (輪に入らないことを確かめた Vec/String の基本メソッドは展開して呼び出し側の検査に含める)、純粋域の省略 (`.w`/`.slow` の複製) は debug・wasm・`--untrusted-toolchain` (`ksn test --both`・`ksn kir --native` も debug 相当) だけ (段 3・SOUND-9、試験は `stage0/tests/kir_inline_depth.rs` の `the_trusted_build_has_no_dispatched_region`・`the_untrusted_release_keeps_the_dispatched_region`)。退避を許さない試験は `stage0/tests/depth_limit.rs` の `depth_limit_holds_in_native_code_without_bundle`) | 要確認 | ok |
| 標準出力のフラッシュ | ok | ok (行ごと。`vm/run.rs:248`) | 要確認 | ok | 標準出力のみ | ok |
| ホットリロード | 要確認 | ok (`vm/reload.rs`、`ksn run --watch` 相当) | 未対応 | 未対応 | 未対応 | 未対応 |
| デバッガ (`ksn debug` / `dap`) | ok | ok (メソッドは値渡し・`&mut self` の写し・構造体引数も可、`Vec<スカラー>`・`HashMap` の `{k: v}`、unsafe 可、タスクの閉包の中も可。端末版は他のワーカーのスタックを読めない) | 未対応 | 未対応 | 未対応 | — |

## 意味の基準の適合試験 (生成)

<!-- conformance:begin (tests/engine_matrix.py が生成。手で書かない) -->

`spec/conformance/` の適合試験 (期待値つき。`tests/conformance.py`) を VM と LLVM で実際に走らせた結果です。木走査・wasm は対象外 (承認 Q9。木走査は取り除く予定)。「未修正 (期待値のみ)」は設計で決めた期待値 (`xfail`) を置いたが処理系が未対応で、直ると `xfail が通った` で気づきます。

| 規則 | 意味 (要約) | 試験数 | VM | LLVM (`build --release`) |
|---|---|---|---|---|
| V1 | 配列 [T; N] (T が Copy) は Copy の値で、let a = x・代入・ca… | 0 | 試験なし | 試験なし |
| V2 | static はプログラムに 1 つの場所を持つ。&t.S は何度とっても同じ場所で、&'st… | 0 | 試験なし | 試験なし |
| V3 | const は使うたびに新しい値 (Rust と同じ)。const に内部可変の型 (Atom… | 0 | 試験なし | 試験なし |
| V4 | Copy でない static から値を move で取り出せない (検査で拒む。直し方は &… | 0 | 試験なし | 試験なし |
| V5 | const・static の初期化式は純粋でなければならない。状態を持つ static (At… | 0 | 試験なし | 試験なし |
| V6 | static の Mutex の初期値は最初の lock() で 1 度だけ作る | 0 | 試験なし | 試験なし |
| D1 | 値は最後の持ち主が手放した時点で捨てる。束縛はスコープの終わり、core.mem.drop(x… | 0 | 試験なし | 試験なし |
| D2 | move でクロージャに取り込んだ値はクロージャの値が所有する。drop(c) ならその場、ク… | 0 | 試験なし | 試験なし |
| D3 | 一時値は、それを含む文の終わりまで持つ。t.mk().id のように一時値の欄を読む形も同じ | 0 | 試験なし | 試験なし |
| D4 | match・if let の対象の一時値は match の終わり (else の腕を含む) ま… | 0 | 試験なし | 試験なし |
| D5 | ブロックの値になる式の一時値は、ブロックの局所より先に捨てる (Rust 2024 と同じ) | 0 | 試験なし | 試験なし |
| D6 | パターンの _ は束縛せず move しない。名前は束縛して move する。所有物 (Dro… | 0 | 試験なし | 試験なし |
| D7 | 捨てる順は、束縛は宣言の逆順、構造体の欄・Vec の要素は前から。早い脱出 (?・return… | 0 | 試験なし | 試験なし |
| D8 | panic は巻き戻さず、Drop を走らせない | 0 | 試験なし | 試験なし |
| T1 | どのスレッドの panic も、その場でプロセス全体を 101 で終える。そこまでの出力がどこ… | 0 | 試験なし | 試験なし |
| T2 | std.thread.spawn が失敗したら panic (101)。spawn は Joi… | 0 | 試験なし | 試験なし |
| T3 | spawn できる本数に通算の上限はない (同時に生きているスレッドの数で資源が尽きたら T2… | 0 | 試験なし | 試験なし |
| T4 | チャネルの送り手のスレッドが panic しても recv は Err を返さない (T1 で… | 0 | 試験なし | 試験なし |
| U1 | null の生ポインタの core.ptr.read・write は、全実行系で panic:… | 1 | ok | ok |
| U2 | null 以外の不正な番地 (ピンした値の範囲外、malloc の外、解放済み) の読み書きは… | 0 | 試験なし | 試験なし |
| P1 | 標準入出力の OS エラーは Err で返す。SIGPIPE は全実行系で無視し、読み手が閉じ… | 0 | 試験なし | 試験なし |
| P2 | std.time.Instant は単調な時計で、中身 (ticks) は見せない | 0 | 試験なし | 試験なし |
| P3 | main の戻り値は () か Result<(), E> (E は Debug) だけ。それ… | 3 | ok | ok |
| P4 | 実行時の panic は stderr に panic: <文言> の 1 行と 101。整数… | 5 | ok | ok |
| P5 | core.panic.unreachable() は core.panic.todo() と同… | 0 | 試験なし | 試験なし |
| P6 | Result.unwrap() が Err のときは called Result::unwra… | 3 | ok | ok |
| N1 | str の Debug は制御文字をエスケープし、char の Debug と同じ規則にする … | 1 | ok | ok |
| N2 | 浮動小数の min・max は IEEE 754-2019 の minimumNumber・m… | 1 | ok | ok |
| N3 | 整数から f32 への変換 (from_*_nearest) は 1 回で最も近い値に丸める | 1 | ok | ok |
| N4 | 浮動小数は Ord を持たない。sort などの T: Ord を浮動小数で使うと検査で拒み、… | 0 | 試験なし | 試験なし |
| N5 | 浮動小数の演算は IEEE 754 どおりで、a*b+c を fma に縮約しない。% は f… | 0 | 試験なし | 試験なし |
| N6 | 代入 place = value は右辺を先に評価する | 0 | 試験なし | 試験なし |
| R1 | 範囲型・区別型 (NonZero・usize range 0..=N-1 の添字を含む) の値… | 5 | ok | ok |
| R2 | 範囲外のリテラル・範囲型と区別型の演算・網羅の漏れ・示せない添字と除数は、実行の前に検査器が決… | 13 | ok | ok |
| C1 | panics may の関数の pre / post の違反は、全実行系で決まった文言の pa… | 4 | ok | ok |
| C2 | 書けない契約の式・置き場と、panics never の呼ぶ側で示せない pre・示せない p… | 8 | ok | ok |
| H1 | 入口の heap M を超える alloc.raw.Buf の確保 (with_capacit… | 1 | ok | ok |

<!-- conformance:end -->

## 補足

- `ksn run` / `ksn test` の既定は VM (`cli.rs:1817`)。`--engine=tree` か `KSN_ENGINE=tree` で木に戻る。`--engine=both` で比較する。手書きの `Drop` を持つパッケージは `--engine=tree` を明示しても VM で走る。
- `ksn build` の既定は LLVM。下ろせない・clang が無いときは、デバッグも `--release` も E9040 で失敗し、`target/<kind>` を残さない (バンドルへの退避と `--allow-bundle`・`--native-required` は廃止した)。`ksn test --both` は下ろせないテストだけを E9040 で失敗にする。ライブラリのパッケージ (`entry` なし) は実行ファイルを作らず終了コード 0。`--backend clif` と `--backend c` は廃止 (E9040。`--backend llvm` を案内する。C バックエンドは段 1c で削除)。
- 下ろせない形は `ksn check` が先に出す (段 1b の D3。`cli.rs::lowering_diags`): 書き換え先のある形は E9041 (致命)、それ以外は W9040 (非致命)。`--native` は同じ動きの別名。
- 対応する target は `x86_64-linux-gnu`・`aarch64-linux-gnu`・`x86_64-windows-gnu`・`wasm32-unknown-unknown`・`wasm32-wasi` (`cli.rs:1312` 近辺)。wasm の「未対応」は `kir_llvm.rs` の `wasm_unsupported` が理由つきで拒む。
- 効果の表の版 2 (段 2a の EF4。22 葉) は検査器と KIR の命令ごとの照合 (`effects::op_rule`) だけが使い、どの実行系でも実行の結果を変えない (`state` などの葉は実行時に何も強制しない)。
- 関連: `docs/known-limitations.md`、`docs/checker-rule-map.md`。
