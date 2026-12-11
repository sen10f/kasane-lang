# 設計: 木走査を捨てて VM に一本化する

決定 (2026-11-26、利用者): 実行系は VM と LLVM の 2 つだけにする。木走査 (`interp.rs` / `natives.rs` / `value.rs`) とインタプリタ同梱のバンドルは最後に消す。この章は計画で、2026-12-12 時点で M-last まで済んだ (木走査は削除済み。2 章)。`docs/engine-matrix.md` (ブランチ `docs/engine-matrix`) の表と opus-stab の報告 (`~/kasane-verify/agents/opus-stab/report.md`) を前提にする。

## 1. 木走査が今も要る箇所の一覧と方針

方針の記号: 移す = VM に実装、下ろす = KIR/下ろしの段を直す、捨てる = 機能ごと廃止。

| # | 箇所 | 今の依存 | 方針 | 順 | 等価性を守る試験 |
|---|---|---|---|---|---|
| 1 | デバッガ `ksn debug` / `ksn dap` (`debug.rs`、`cli.rs` `load_for_debug`) | 木走査の評価ループに差し込み。手書き Drop は E9031 (`cli.rs:1738`) | 移す。VM の命令ごとに行表 (関数・ファイル・行) を引く。ブレーク・ステップ・局所変数・呼び出しスタックを VM のフレームから出す。Drop は VM が走らせるので E9031 を外す | M1 | 既存のデバッガ試験 (tooling.rs の debug/dap) を `--engine=vm` でも同じ期待で回す。Drop 付きパッケージの新規試験 |
| 2 | ホットリロード `--watch` (`vm/reload.rs`) | VM 側は実装済み。`--engine=vm` の明示が要る箇所と、木走査側の `spawn_watcher` | 移す (VM 既定で通す) | M2 | `tests/` のホットリロードの実動作テスト (`run_tests.py` の段) を既定の engine で回す |
| 3 | `--engine=tree` / `KSN_ENGINE=tree` / `--engine=both` | `cli.rs` の選択 | 済 (M-last)。`tree` は廃止を告げて終了 2、`vm` は何もしない、`ksn test --engine=both` は `--both` (VM 対 LLVM) と同じ、`ksn run --engine=both` は終了 2 | M-last | `engine_compare.py` を VM 対 LLVM にする |
| 4 | VM の退避 (`cli.rs:1964`、`cli.rs:2232` の `vm engine skipped ... falling back to the tree walker`) | VM に下ろせない形の退避 | 理由ごとに塞ぐ (下の 2 章)。塞ぎ終えたら退避の枝を消し、下ろせない形は診断で止める。済 (M-last): 退避は無く、下ろせない形は `ksn run` が `E9040` (終了コード 1)、`ksn test` は下ろせないテストだけ `FAILED: E9040` | M3〜M5 | `engine_compare.py` の skip 0 件を回帰基準にする |
| 5 | `ksn test --both` のバンドル退避 | 下ろせない形は木走査同梱のバンドルで走らせる | 下ろす (理由の解消後は退避なし)。その後 `--both` は VM と LLVM | M5 | `kir_native.rs` の `--both` 系、`tooling.rs` |
| 6 | `ksn build` の下ろし失敗時のインタプリタ同梱バンドル (`run_in_bundle` 近辺、デバッグのみ) | LLVM に下ろせない形の退避 | 当面は VM を同梱するバンドルに差し替える (木走査は載せない)。LLVM へ下ろせない形を塞ぎ切ったら退避ごと捨て、E9040 で止める | M6 | `bundle_copy.rs`、`build_reasons.rs`、`cache_incremental.rs` |
| 7 | `interp_parity` 系の試験 (interp == native) | 木走査が基準 | 基準を VM に替える (VM == native)。`run_interp.rs` は `run_vm.rs` 相当に改名 | M3 から段階的 | 置き換え前後で件数が減らないこと (削除行を見る) |
| 8 | `KSN_TEST_SPAWN_FAIL` (`natives.rs:818`、`threads.rs:1189`) | 木走査だけ。VM・ネイティブは失敗で panic | 捨てる。spawn の失敗は全実行系で panic (101) にし、`spawn` は `JoinHandle` をそのまま返す (`設計_意味の基準.md` の T2 が決定 (10) を置き換えた、2026-12-02)。旗と `SpawnError` を取り除く | M4 | `threads.rs` の spawn 失敗の試験を panic の期待に直す |
| 9 | `std.task.block_on_threads` | 木走査は ok、VM は要確認、KIR は `kir_lower_task.rs` で実装済み | VM を確かめて足りなければ移す。取り消しは次の中断点で止まる (仕様直し済み) | M4 | `task` 系の試験を VM でも (`threads.rs`、`async` 系) |
| 10 | `std.tls` (`net.rs`) | 木走査は実 fd。VM・KIR は要確認 | 確かめて、足りなければ VM の native 表に載せる。wasm は未対応のまま | M4 | `net` 系の試験 |
| 11 | 構造体を値で受け渡す extern (`vm/compile.rs:625` ほか) | VM 未対応、`ffi_interp.rs` が木走査側 | 移す。VM に構造体の値渡し (ABI 分類を LLVM と共有) を足す。難しければ ffi 経路だけ LLVM へ回す (診断で案内) | M5 | `ffi_native.rs`、`ffi_userdata.rs` を VM でも |
| 12 | extern 関数のアドレス (`fnaddr`、`compile.rs:638` `857`) | VM 未対応 | 移す (トランポリン経由) | M5 | 同上 |
| 13 | クロージャ (KIR に閉包値がない) | 下ろしの段で環境と呼び先に展開。展開できない形は退避 | 下ろす: 展開できない形 (取り込みの間の保存・返す閉包・欄に持つ閉包) を理由ごとに数え、`kir_lower` に閉包値 (環境 + 関数ポインタ) を足して VM・LLVM で共有する。E2074 など検査の規則は変えない | M3 | `closure` 系の試験と `engine_compare.py` の退避理由の件数 |
| 14 | 大きな配列・Option の配列 | スロット数の上限 (`MAX_SLOTS`、`compile.rs:335`)・領域の余白 | 下ろす: 大きな値はスロットに載せず領域 (arena) に置く。`ulimit -v` で縮む件は既知の制限のまま | M3 | `arena` 系、`kir_*` の大配列の試験 |
| 15 | `std.process` の Windows (`vm/run.rs:1514`) | VM 未対応 | Windows の VM は対象外とし、診断で止める | M6 | `windows_target.rs` |
| 16 | `mem.load` / `store` の型が読めない形 (`compile.rs:676` `756` `764` `781` `802`) | 一部の型で退避 | 型の種類を足して塞ぐ | M4 | `engine_compare.py` |
| 17 | デバッガの Drop 拒否・`ksn debug` 同梱 UI | 木走査前提 | 1 に含める | M1 | — |

実際に残る退避理由は、M3 の最初に `engine_compare.py` を回して理由ごとの件数 (この表の 13〜16 以外にあるもの) を `docs/plan/実装計画.d/vm-unify-plan.md` に書き足す。ここまでの表は読み取りで作ったもので、件数は測っていない。

## 2. 順序

- M0 本書。
- M1 デバッガ (`ksn debug` / DAP) を VM に。木走査版は `--engine=tree` の裏に残す。
- M2 `--watch` を VM 既定で通す。
- M3 クロージャ・大きな値の下ろし (退避理由の最大のもの)。済 (取り込みのある閉包の値は `alloc.closure.pack`、const パラメータの単相化 `t.fill::<2>`、配列の戻り値。枝 w/s5clo・w/s5d3・w/s5m56)。
- M4 spawn 失敗・`block_on_threads`・`std.tls`・`mem.load` 型。済 (`spawn` は `JoinHandle` をそのまま返し、失敗は全実行系で panic 101。枝 w/s5m4)。
- M5 extern の値渡し・アドレス、`ksn test --both` の退避なし。済 (extern の値渡しは `vm/cabi.rs`、関数のアドレスは検査器が E5003 で拒むので届かない。`--both` の退避は M6 で無くなった)。
- M6 ビルドのバンドルを VM 同梱にし、さらに退避ごと捨てる。Windows の扱い。**済 (2026-12-11、枝 w/s5m6・w/m6lower)。** VM を同梱するバンドルへの差し替えはせず、退避ごと捨てた: `ksn build` は下ろせない形を E9040 で止め、`ksn test --both` は下ろせないテストだけを E9040 で失敗にする。`--allow-bundle`・`--native-required`・`.ksn-artifact`・信頼の印の理由 `bundle` / `allow-bundle` は消えた。E9040 になる形を減らすために、`Result` / `Option` で終わるテスト・`cmp`・反復子の値・局所の `Mutex`・`Vec<Box<dyn Trait>>`・128 ビットの `Option` / `Result` のペイロードなどを LLVM に下ろし、`VecDeque` は `alloc.vec.Vec` の上に Kasane で書いた。Windows の VM の `std.process` は実行時の `Unsupported` のままで、診断にはしていない (ホスト開発は対象外)。
- M-last 木走査 (`interp.rs`・`natives.rs`・`value.rs` の木走査固有部・`ffi_interp.rs`・デバッガの木走査版)・`--engine=tree`・バンドルを削除。`engine_compare.py` を VM 対 LLVM に。**済 (2026-12-12、枝 w/mlast・w/mlast2)。** コーパス (examples・perf・bench の参照解・engine_compare の全群) の VM の退避が 0 件 (`tests/vm_fallback_floor.json` の `skip` は 0) なので、退避せず E9040 で止める形にして木走査を消した。`interp.rs`・`value.rs`・`task.rs`・`net.rs`・`process.rs`・`ffi_interp.rs` と、`debug.rs` の木走査版 (1643 行のうち入口・`Target`・式の許可リスト・DAP の入出力の 267 行だけ残した)、内部コマンド `_exec`・`dev-run`・`dev-test`、`perf/vm_compare.py`・`perf/vm_readiness.py` を削除。`natives.rs` は検査器・KIR が使う部分 (`NATIVE_NAMES`・`known_num`・`os_random`・`DEADLOCK_*` の文言・`parse_int` ほか) だけを残した。木走査を基準にしていた試験は、VM の結果を期待値とネイティブに照らす形にした (VM と kir_exec の一致は `tests/engine_compare.py` が全群で見る)。
  - 木走査へ退避していた形のうち、VM へ下ろすようにしたもの: `mem.load` / `mem.store` の集成体 (`LoadAgg` / `StoreAgg`)、`derive [PartialOrd]` だけの構造体・列挙型の比較と `partial_cmp`、派生の Ord の `min` / `max`、構造体・列挙型・Option / Result・タプルの `hash` と `eq` (構造体を HashMap の鍵にできる)、`Box` の利用者メソッド、`Result` を欄に持つ構造体、クロージャ内の `?`、`move` で取り込んだ値を本体が変える閉包 (`CapHow::State`)、u128 / i128 の `checked_shl` / `checked_shr`、添字の要素の配列の欄、参照の先・添字の要素の配列の欄を受け手にするメソッド (`self.arr.sort()` など。受け手の欄を枠の領域へ写して `fat` を作り、`&mut` なら書き戻す。結果が写しを指しうる `first()` などは下ろさない)、`Option<MutexGuard<T>>`・`Result<MutexGuard<T>, E>` を返す呼び出しとガードの値渡し (ガードを構造体 `std.sync.MutexGuard<T>` にする)。`spawn_deep` の深さは VM も守る (スレッドの項目の `+24` に `depth + 1` を置く。ネイティブの `pthread_t` の `+16` と重ならないよう項目の先頭 `HDR` を 24 から 32 バイトにした)。
  - 下ろさず E9040 のまま残した形 (理由つきで止まる): `from_mut` / `from_ref` のピンが 2 つ以上・型引数のない `core.ptr.cast` (VM のピンは番地でしか引けない。ピンごとに区域を持つ設計の作り直しと `kverify/ptrcheck.rs` の変更が要る。1 週間規模)、ガードを `move` で取り込むクロージャ・RwLock のガード・局所の `Mutex` を返す関数のガード、`std.task.await_js` (wasm 専用。意図した停止)、char の `display_fmt` を `uses alloc` のない関数から呼ぶ形、Drop を持つ値を持つ閉包を Vec へ逃がす形、所有物の `Option<&T>` の unwrap・構造体パターン・入れ子の集成体の clone (設計上の拒否)、連鎖した `std.io.stdout().flush()` (意図して下ろさない)。
各段は「VM が受け持つ範囲を広げ、木走査との出力が一致」を条件に進め、木走査側は M-last まで消さない。

## 3. 仕様に反映する変更

- 仕様 8 章: 「インタプリタ (木走査) == ネイティブ」の同一性を「VM == ネイティブ」に替える。
- 仕様 3.2 (`ksn test` の `?`): VM・ネイティブで同一。
- `ksn run`/`test` の `--engine`: 実行系は VM だけ (`vm` は何もしない)。`tree` は廃止を告げて終了 2、`ksn test --engine=both` は `--both` と同じ、`ksn run --engine=both` は終了 2 (M-last で反映済み)。
- spawn の失敗は全実行系で panic (101) にし、`spawn` は `JoinHandle` を返す (`設計_意味の基準.md` の T2、決定 (10) を取り消し)。木走査の `Err(SpawnError<F>)` と旗は M4 で取り除く。
- 手書き Drop: 実行系は VM と LLVM のどちらでも走る。E9031 は M1 で廃止する (`explain` と `tests/data/diag/E9031.*` も整理)。
- `docs/engine-matrix.md` から木・バンドル・デバッガの列を消す (M-last)。済 (2026-12-12): 木の列を消した。デバッガの列は VM の上で動くので残した。

## 4. 危険と対策

- VM と木走査で食い違う挙動 (整数のオーバーフロー、深さ 102、出力のフラッシュ): `engine_compare.py` の不一致 0 を各段の条件にする。
- テストの入力・期待値は書き換えない。基準を替える試験は、新しい名前で足してから古い名前を M-last に消す。
- 木走査を消す前に `examples/` と `bench/tasks/*/reference.ksnl` が VM で 0 退避であること。

## 5. M1 のデバッガの制限 (M-later)

VM 版デバッガ (M1) の後回しは、2026-12-11 に次のとおり埋めた (枝 w/s5dbg)。木走査版は M-last (2026-12-12) で消えた。残るのは最後の 2 項目だけ。
- 式の評価でメソッド呼び出しが使える: 組み込み (`len` など) と、利用者のメソッド (`p.sum()`)。値渡しの `self`・構造体の引数も使え、`&mut self` は写しの上で走る (元の値は変わらない)。プログラムが呼ばないメソッドも、デバッグ時は下ろしの根に足すので使える (総称は不可)。
- `Vec<スカラー>` は `[7, 8]`、`HashMap` は `{k: v}` (どちらも最大 64 個)。`String` の中身は従来どおり。
- `unsafe` を含むパッケージもデバッグできる (VM の意味で止める。木走査への退避は M-last で無くなったので、`ksn run` と同じ VM の結果になる。ピンの判定が割れる形は `Ins::PtrCheck` が内部エラーで止まる)。
- スレッド一覧は `block_on_threads` の協調ワーカーを出し、`stopped` に止まったワーカーの番号を載せる。`std.thread.spawn` は協調実行 (join まで走る) なのでスレッドは増えない。端末版は止まっているワーカー以外のスタックを読めない (未対応)。
- DAP の `column` は構文木の桁 (記さない行だけ字下げ + 1)。クロージャの本体の関数にも行表を登録するので、`std.thread.spawn` の閉包の中にもブレークが付く。`std.task` の閉包の中にもブレークが付く。

## 6. 線 3: 閉包値と関数値 (`vm/lane-closure`)

【2026-12-09 の状態 (枝 `w/s5clo`・`w/s5d3`)】型を消した関数値 (`fn(..)`) は、`alloc.closure.pack` を使うプログラムでは {関数の番地, 環境の番地} の組 (環境はヒープ。包んだ値は所有の専用の型 `alloc.closure.Closure<fn(..)>` で Copy でも Clone でもなく、複製は明示の `try_clone`、最後の持ち主が環境を解放する)。取り込みのない閉包は値の位置 (ブロック・if・match) で関数の番地として下りる。クロージャの引数の種類の結び付け・`self` が参照の総称関数を経路で呼ぶ形・所有物を持つ Option の map / unwrap_or・参照型の定数・static を下ろした。参照を要素に持つ配列と、総称の `T` を通って呼び出しの外へ出る参照取り込みの閉包は検査器が E3060 で拒む。退避は 2 件 (`t.fill` の const パラメータ・`t.pair(f)`)、理由は 2 種 (`tests/vm_fallback_floor.json` も同じ)。全プログラムで型を消した関数値を組にするのは、FFI のコールバックを分けてからの残り。以下は 2026-11-26 の測定。

測った退避の理由 (2026-11-26、`engine_compare.py`): 関数値が総称の型引数 (`t.id(t.eff)`)・戻り値 (`t.mk`)・閉包の引数 / 戻り値・変数への代入 (`g = t.say`) に出る 5 本、取り込みを持つ閉包の保存 (`let c = fn .. capture [move g]`) 1 本、`Box::into_dyn` 2 本。
表現: 値は 2 種類。
- 関数値 `fn(A) -> R` (取り込みなし) = `ptr` (`Op::FnAddr`、`CallIndirect`)。インダイレクトコールの対象は欄だけだったので、`sig_ty` / 戻り値 / 総称の単相化 / 可変の局所 / Option・タプルの要素にも `ptr` として通す。取り込みなしの閉包リテラルが `fn(..)` 型の位置に来たら、本体を合成関数に下ろして `FnAddr` にする。
- 取り込みありの閉包 (型は式ごとの固有型) = 環境ブロック `{code: ptr, 取り込み...}` を指す `ptr`。呼び出しは `CallIndirect(code, [env, 引数...])`、本体は環境を第 1 引数に取る合成関数。環境は定義した関数の枠 (alloca) に置き、検査器の取り込みの意味 (move / 参照の借用期間) は変えない。move で取り込んだ線形の値は環境ブロックが持ち主になり、閉包を使い切る (`core.mem.drop(c)`・呼び出し) 所で手書き Drop を含めて取り込みを解放する (規則は `docs/known-limitations.md` と `docs/plan/実装計画.d/user-drop.md`)。
- `Box::into_dyn`: 既存の `dyn` の表 (kir_lower_dyn) の単相化で `into_dyn` を `Box<dyn T>` の作成として扱う。
段階: (1) 関数値を `ptr` として全位置に通す (2) 環境ブロックの閉包 (3) into_dyn。各段で VM・LLVM・木走査の出力を比べる。

### 6.1 段階 2 の残り (2026-11-26 時点)
未対応: 取り込みを持つ閉包を変数に持ち、呼ばずに `core.mem.drop(c)` する形 (`lock_guard_closure_called_before_suspend`)。参照の変数 (ロックのガード) の `move` の取り込みを素通しにすると、ガードが `drop(c)` で外れずにデッドロックする (試して確かめた)。直すには、閉包の値に「取り込み済みの所有物の印 (旗)」を持たせ、呼び出し (本体が消費) と `drop(c)` / スコープの終わりで、旗の立っているものだけを破棄する。`once_flags` (FnOnce + 手書き Drop) と `guard_slots` の仕組みを閉包の種類に統合する作業になる。対応前は従来どおり木走査へ退避する (診断の文面も変えていない)。

## 7. 複数スレッドの実行器と非同期の入出力を VM に (線 5、2026-11-26)

対象: `std.task.block_on_threads` + `spawn` と、`std.net` の `accept_async` / `read_async` / `write_async` (`std.task.wait_io`)。これまで VM は退避していた (実行器の核 `ksn.mt.*` が KIR では空の殻で、`ksn.io.*` はリアクターがなく、止まった)。

### 7.1 選択肢

- 案 R (実スレッド): ワーカーごとに別の `Vm` を持ち、アリーナを共有して走らせる。`kir_llvm.rs` の `thread_override` が持つ約 40 個の補助 (mutex の futex・チャネルごとの cond・全員待ちの数え上げ・rwlock・原子操作) を Rust で書き直す必要があり、TSan で確かめる範囲も広い。アリーナの確保・`dead` 印の検査・`static` の領域など VM の共有状態に同期を足すことになる。
- 案 C (協調、1 本のスレッド): VM は今の 1 本のスレッドのまま、`sysrt.c` の `ksn_rt_sys_mt_*` と `ksn_rt_sys_io_*` を Rust に移植して VM の組み込み (`Ins::Rt`) にする。ワーカーは呼び出しスレッド 1 本だけ (補助のワーカーは起こさない)。実行器の KIR (`kir_suspend_exec*.kir`、LLVM と共有) はそのまま走る。

選ぶのは案 C。理由: (1) 取り消し (次の中断点で止まる)・panic の伝わり方・入れ子の拒否・`Send` の要求・セッション番号は実行器の KIR と核の状態機械 (注入列・state 0/1/2/3・cancel の印) が決めており、案 C はそれを同じ規則で動かす。(2) 順序が決定的 (注入列の先頭から)。(3) 同期が要らない。

### 7.2 意味

- `ksn.mt.begin(n)`: `n > 1` なら `on` を立てて 1 を返す (呼び出し側の「補助ワーカーを足す個数」は 0)。核の全員待ちの数は 1。`n <= 1` は `block_on` と同じ (on しない)。
- `ksn.mt.sleep(seen)`: 世代が進んでいなければ「二度と起きない」ので 3 (全員待ち = deadlock、実行器の KIR が `deadlock: every std.task task is waiting ...` で panic、終了 101)。止めの旗なら 2。
- `ksn.task.session`: `on` の間は核のセッション番号 (根もタスクも同じ)。それ以外は KIR の本体と同じ。
- `ksn.io.*`: `sysrt.c` と同じ状態機械 (park → epoll 端起こし ONESHOT ではなく EPOLLET で読み書きを両方載せる・`rdy` で端の取りこぼしを防ぐ・期限は `set_*_deadline` と `set_*_timeout`)。`poll(block)` は block != 0 のとき最も近い期限まで `epoll_wait` で待つ (他のワーカーがいないので、待っても他の仕事を止めない)。VM のソケットは仮想の記述子なので、`socks` から実際の fd を引いて登録する。`close` は `forget` で記録を消す。
- `listen` の待ち行列は 1024 (ネイティブと同じ。標準の 128 だと 256 本の同時接続で `connect` が詰まる)。

### 7.3 既知の差 (ネイティブとの)

- 本物の並列はしない。ワーカーが 2 本以上いることに頼る書き方 (あるタスクが同期のチャネルの `recv` / `Mutex` で別のワーカーのタスクを待つ) は、VM では全員待ちの deadlock (101) になる。`async` の `join_task` / `spawn` / `cancel` は問題ない。
- 順序は注入列の順で決まる (ネイティブは非決定)。比べる試験は順序に依存しない出力だけを比べる。

### 7.4 協調ワーカー (2026-11-26 午後の改訂。6.1 の案 C を、1 ワーカーから n 本の協調ワーカーへ広げた)

ワーカーを OS スレッドではなく VM 内のコルーチンにした (`vm/run/cosched.rs`)。`block_on_threads(_, n, ..)` は n 本のワーカー (呼び出しスレッド + n-1 本) を作り、それぞれが自分のフレーム列・レジスタ・領域・スレッドごとの大域 (`ksn.task.*`・`ksn.wrap.pend`。切り替えで入れ替える) を持つ。メモリは実メモリなので共有はそのまま。

- 切り替え点 (`Ins::Sched`、直後の呼び出しの名前で決まる): `ksn.time.sleep` (期限まで眠り、0 は譲る)・空のチャネルの `recv` / 満杯の `send` の待ち (`ksn.chan.rt.wait` / `waitsend`: 状態が変わるまで)・持たれた `Mutex` / `RwLock` の取得・`ksn.thr.join`・実行器の眠り (`ksn.mt.sleep`)・`io.poll` (ほかに走れる者がいれば待たずに譲る)。回転 (Mutex の取得 16 回ごと・原子操作と時計 64 回ごと) でも譲るので、`while !flag {}` のポーリングでも相手が進む。切り替えはこの点だけ (命令の途中では切り替えない) ので、KIR の補助の原子性 (原子操作・チャネルの内部) は保たれる。
- 「状態が変わった」の印 (`progress`): `unlock`・チャネルの `unlock1` / `unlockall` / `unlockrecv`・眠りの起床・ワーカーの終わり。待っている者はこの印が進むまで再開しない。
- deadlock: 走れる者も眠りもなければ、実行器の眠りがあればそれに 3 (全員待ち、実行器の KIR が panic、終了 101)、なければ待っている者に本来の呼び出しを実行させて (従来の文言の panic、101) 終わる。
- I/O: epoll は 1 本、待ちは置いたワーカーごとに数え (`io.pending`)、準備完了は置いたワーカーの列に積む。全員が待つときは眠りの期限まで epoll で待つ。
- `ksn.thr.start` は `block_on_threads` のワーカー入口 (タグ一致) のときだけコルーチンを作る。`std.thread.spawn` の協調実行 (join まで走る) は従来のまま。

試験: `vm_task_mt` の `blocking_sleep_*` (待つ間に別のタスクが進む)・`mutex_spin_poll_*` (`while` で回る)・`many_waiters_*` (複数の待ち手) がネイティブと一致。

### 7.5 残る差

- 本物の並列はしない (ワーカーの切り替えは上の点だけ)。命令を回し続けるだけの計算とポーリングの間に切り替え点がなければ譲らない (例: 中で `Mutex`・原子操作・時計・`sleep` を一切呼ばない `loop {}` で別のタスクの変更を待つ形は止まる。ネイティブではメモリの可視性が許せば動く)。
- チャネルの端 (`Sender` / `Receiver`) をタスクの閉包に取り込む形は、VM の下ろし (M3 の閉包の取り込み) が済んだので、VM でも下りる (木走査への退避は M-last で無くなった)。チャネルの切り替え点 (`wait` / `waitsend` / `progress`) は VM に入っている。
