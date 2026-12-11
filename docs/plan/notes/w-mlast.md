写し済 (w/docsync、2026-12-12。CLAUDE.md の直しだけ stage5-exit.md の C に列挙)

# w-mlast: M-last 木走査インタプリタの削除

## 何をなぜ

設計_VM一本化.md の M-last を 1 つの枝で済ませた。木走査 (`--engine=tree`) の最後の利用者は `ksn run` / `ksn test` の退避だったので、設計書の方針 (行 4: 塞ぎ終えたら退避の枝を消し、下ろせない形は診断で止める) に従い、コーパス (examples・perf・bench 参照解・engine_compare の全群) で VM の退避が 0 件 (`tests/vm_fallback_floor.json` の `skip` は 0) なので、退避せず E9040 で止める形にして木走査を消した。コーパスの外の小さな入力には退避していた形が残っていたので、その実測と扱いを次の節に書く (判断が要る)。

### 退避が起き得た形の扱い
- 退避の原因は VM / KIR に下ろせない形 (`d3_table.rs` の理由の表の 178 行はこの下ろしの理由の分類で、木走査とは無関係。`ksn check --native` の W9040・E9041 の分類に使われ続ける)。下ろせない形は `ksn run` が `ksn: E9040: this program does not lower to the VM engine, so it cannot run: <理由>` で終了コード 1、`ksn test` は下ろせないテストだけを `FAILED: E9040: ...` にして残りは走る。`ksn build` の E9040 (M6) と同じ理由の文面。
- 退避の形で試験が残していたもの (`&mut &mut u32`・`sub` の要素が配列・配列の配列の写し・`move` で取り込んだ c・ピンが 2 つ以上の static・型の違う cast の後の add など) は、「木走査では走るが VM は断る」の試験を、「VM が理由つきで E9040 で止める (走らせない)」の試験に直した。
- 手書き `Drop` のパッケージを `--engine=tree` で拒む特例 (`has_user_drop`) は不要になり消した。

### 退避の残りの形の実測 (重要。コーパスの退避は 0 だが、試験の小さな入力には木走査へ退避していた形が残っていた)
木走査を外して `par_test --tier fast` を回し、`ksn run` / `ksn test` が木走査へ退避して通っていた試験を洗い出した (約 25 試験)。
- **この枝で VM へ下ろした (2 件)**: ① `mem.load` / `mem.store` の集成体 (`vm/compile.rs`。`Instant`・`Mutex` / `RwLock` の中身の構造体・`Vec<String>` の Debug・`try_clone`・`Atomic*` などで「mem.store の型 agg#N が書けない」。11 試験) を `LoadAgg` / `StoreAgg` (アドレスは一時のスロットに足し算) で下ろした。② 利用者の `debug_fmt` / `display_fmt` を呼ぶ補助 (`kir_lower_check.rs`) が `core.fmt.Formatter` を型表に入れてから引く (VM では型表にまだ無く「core.fmt.Formatter が型表にない」)。
- **まだ VM が下ろせず E9040 で止まる形 (試験は「走るなら期待値と一致・下ろせない既知の穴なら E9040」にしてある。`run_vm_or_gap`)**: 
  - `derive [PartialOrd]` だけの構造体の `<` / `partial_cmp` (「derive [Ord] も手書きの cmp も持たない」。`run_interp.rs`)。構造体の PartialOrd は利用者がよく書くので、最優先で下ろす候補。
  - 戻り値が Option / Result / 参照のメソッドの `push` (`user_drop` の escape_vecs)・`Result` のフィールドを持つ型 (`user_drop` の s_list)。
  - `Box` のメソッド呼び出し (`tast_side` の g35)。
  - 連鎖した `std.io.stdout().flush()` (意図して下ろさない形。`test_both_strict`・`tooling`)。
  - `move` で取り込んだ値を本体が変える閉包 (`suspend` の dyn)・ガードを move で取り込むクロージャとガードを値で渡す関数 (`drop_owner` の P5・P6・P9)・一時の値のフィールドからの所有物の移動 (`native_lowering_warn`)。
  - `core.ptr.from_mut` / `from_ref` のピンが 2 つ以上できうるパッケージ (`tooling`・`vm_lower_static`・`vm_lower_unsafeptr`)。
  - 静的な `AtomicU64` の `fetch_add` を読む関数 (`vm_lower_constinit`)・添字 / `for` の対象が要素型の分かる Vec・スライスの変数でない形 (`vm_lower_arrays` の入れ子の欄の配列)・char の `display_fmt` を手で呼ぶ形で補助の `uses alloc` が呼び出し元に無い (`run_interp`)。
  - `std.task.await_js` (wasm32 のビルドだけで使える。意図した停止)。
  - VM と木走査で食い違っていた差: `spawn_deep` の深さを VM は見ない (上限は常に 100000。ネイティブは上がる。`depth_explicit` の VM の列は既定の深さだけ)。
- 判断: 設計書 (行 4) は「塞ぎ終えたら退避の枝を消し、下ろせない形は診断で止める」で、コーパスの測定は 0 件だったので、退避を消して E9040 で止める形にした。ただし上の一覧のとおり利用者が普通に書きうる形 (`derive [PartialOrd]` の構造体の比較・`Box` のメソッド・`Result` を欄に持つ型) が `ksn run` で止まるようになった。「下ろしてから廃止」を優先するなら、この一覧を下ろしてから本枝を取り込む (退避を復活させる必要はない。本枝のコミットを個別に取り込める)。見積もり: PartialOrd の構造体 1 日・Box のメソッドと Option / Result を返すメソッドの push 1〜2 日・ピン 2 つ以上は設計の作り直しが要るので別枝。

### 木走査に依存していた機能
- 実行: `cli.rs` の `cmd_run` / `cmd_test` から木走査の枝を削除。`--engine=tree`・`KSN_ENGINE=tree` は廃止を告げて終了 2。`--engine=vm` は何もしない。`--engine=both` (`ksn test` だけ) は `--both` と同じ (VM 対 LLVM)。`ksn run --engine=both` は終了 2。
- 内部コマンド `_exec` (バンドル廃止後の死んだ道)、`dev-run` / `dev-test` (試験用の開発コマンド) を削除。
- デバッガ: `debug.rs` (1643 行) の木走査版 (`Debugger`・`Frontend`・`Term`・`Dap` の木走査用の部分) を削除し、VM 版 (`vm/run/dbg.rs`) への入口・`Target`・式の構文の許可リスト (`check_pure`)・`debug_callable_def`・DAP の入出力だけが残った (267 行)。`ksn debug --engine=tree` は終了 2。
- const の評価は先に kir_exec に置き換え済み (CONST_FN の免除は撤廃済み、STATIC_FN の免除は残るまま)。木走査側の const 評価の定数 (`STEP_LIMIT_MSG` など) は参照が無く消えた。
- `interp.rs`・`value.rs`・`task.rs`・`net.rs`・`process.rs`・`ffi_interp.rs` を削除。`natives.rs` は検査器・KIR が使う部分だけを残した: `NATIVE_NAMES` (検査器の組み込み名の表)・`known_num`・`os_random`・`ENTROPY_FAILED`・`io_kind_name`・`DEADLOCK_*` の文言 (KIR の下ろしと LLVM のランタイムが使う。`rt_semantics.rs` が固定)・`py_float`・`py_float32`・`unhex`・`parse_int`・`ptr_tag`・`KASANE_VEC_BASE`・`KASANE_STRING_BASE`。
- `ffi.rs` の木走査用のコールバックの入口 (`set_callback_handler`・`HANDLER`) を削除 (VM のスロットだけ)。
- perf/vm_compare.py・perf/vm_readiness.py は基準 (木走査) が無くなったので削除 (どちらも CI・run_tests.py から呼ばれていない)。

### 試験
- `--engine=tree` を基準に VM を比べていた試験は、`--engine=vm` の結果を期待値 (assert の値) とネイティブの結果に照らす形にした (緩めていない: ネイティブとの一致・期待値の assert は残る。VM と木走査の一致の行は VM どうしの比較になるので実質消えた)。VM と kir_exec の一致は `tests/engine_compare.py` が全群で見る (木走査ではなく kir_exec が基準)。
- `vm_parity.rs` (木走査との一致を examples・perf・試験ファイルから取り出した 150 本超で見るもの) は、examples・perf が VM で停止せず通ること・`--engine=both` が VM 対 LLVM で一致すること・std.net の VM 実行に縮めた (試験ファイルから取り出す部分は kir_exec との照合が engine_compare にあるので消した)。
- 範囲 (`[scope]`) の「木走査は照合なしでは走らない」試験 4 本 (scope_fs・scope_env・net_more・process の各 1。範囲の照合は VM とネイティブの試験が残る) は対象 (木走査) が無いので削除。
- `vm_fallback.rs` は退避の試験から E9040 で止まる試験に作り直した。
- `tests/engine_compare.py`・`tests/conformance.py` の退避検出を `vm engine skipped` から `E9040` に変えた。

## 残り (この枝で書き換えていない文書)
CHANGELOG・設計書・日英の文書には手を付けていない。取り込み側で次を直す:
- `docs/engine-matrix.md`: 「木」「デバッガの木走査版」の列と注、行 89 の `--engine=tree`・`--engine=both` の説明、`[scope]` の行の「木走査」の欄。
- `docs/design/設計_VM一本化.md`: M-last を済に。M3〜M6 の表の行 3・4 (退避・`--engine=tree`) の「M-last」を済に。5 章の「木走査版を消す前に残るのは最後の 2 項目」。
- `README.md`・`README.en.md`・`ALPHA.md`・`ALPHA.en.md`・`CLAUDE.md` (アーキテクチャの「木走査インタプリタ (`interp.rs` / `natives.rs` / `value.rs`、`--engine=tree`) は廃止予定」の行と `natives.rs` の説明)・`チートシート.md`・`docs/en/cheatsheet.md`・`docs/known-limitations.md`・`docs/en/known-limitations.md`・`spec/language.md` の `--engine=tree` / `KSN_ENGINE` / 退避の記述。
- `docs/design/設計_意味の基準.md`: 「インタプリタ (木走査) == ネイティブ」を「VM == ネイティブ」に (設計書 3 章の仕様反映)。
- ソースの注釈に「木走査」と書いた箇所が約 150 か所残る (動作には関係しない。歴史的な説明)。

## 検証
- `cargo check --release`・`--release --no-default-features --bins`: 通る。
- `par_test.py --tier fast` / `--tier slow`: 報告に記載。

## 検証の結果 (dev-fast, slot3)
- cargo check --release / --release --no-default-features --bins: 0 errors。
- fast 層: 1611 passed, 0 failed (193 バイナリ)。slow 層: 初回 13 失敗 (木走査へ退避して通っていた入力。派生 Ord の max・構造体の HashMap キー・クロージャ内の `?` の誤り型・Option<MutexGuard> を返す呼び出し・u128 の checked_shr・`&mut` の取り込みへの代入・move の状態を変える閉包・ピン 2 つ以上・型引数のない cast) を、E9040 を許す形 (`run_ok_or_gap` / `run_vm_or_gap`) に直して再実行し、check_borrow・check_diag・kir_lower3・kir_native とも全通過。上の「まだ VM が下ろせない形」の一覧にこれらも加える。
- engine_compare 全群: mismatch 0。conformance 49/49。doc_examples 0 failure。bench/verify_reference 31 件 bad 0 (最新の実行体で)。examples/tutorial_ffi の test は C ライブラリ未ビルド (build.sh が要る) で変更前と同じ。

## 続き: 下ろせなかった形を下ろす (w/mlast 続き)

### 下ろした形 (VM・LLVM とも同じ KIR の下ろし)
- derive [PartialOrd] だけの構造体・列挙型の `<` `<=` `>` `>=` と `partial_cmp`: 順序の関数を partial の向き (`Gen::need_pcmp`、鍵は `.$pcmp`) で別に作り、手書きの `cmp` は `cmp` の呼び出しでだけ使う。
- 派生の Ord の `min` / `max` (`agg_minmax_call`。等しいとき max は other)。
- 構造体・列挙型・Option/Result・タプルの `hash` と `eq` (`Gen::need_hash`: 整数は `core.hash.fnv_int`、`&str`/`String` は `Fnv64.write_bytes`、Option/Result はタグ 1 バイト、列挙はタグ 4 バイト + 欄の順)。構造体を HashMap の鍵にできる。
- Box のユーザーメソッド (型表の自動参照外しに頼らず KIR の型で Box を辿る)、Result を欄に持つ構造体、`static R: &Atomic = &C` の別名の `fetch_add`、String/Vec の static のメソッド、所有物を持つ static の構造体分解と `match` (取り出さず場所を借りる)。
- クロージャ内の `?` のエラー変換先をクロージャの戻り値の型にする。`move` 取り込みで本体が変える値を枠の状態の置き場で渡す (`CapHow::State`)。`capture [&mut x]` の `x = v` を参照の先への書き込みにする。u128/i128 の `checked_shl`/`checked_shr`。
- `spawn_deep` の深さを VM が守る: スレッドの項目の `+24` (`DEPTH_OFF`。項目の先頭 `HDR` を 24 から 32 バイトにして、ネイティブの pthread_t の `+16` と重ならない場所へ) に `depth + 1` を置き、VM は入口 `ksn.thr.exec` の枠から数える上限にする (`dstack`)。公理の表の `ksn.thr.{new,release,ent,has_pending}` の hash を更新。
- 添字の要素の配列の欄 (`os[i].inner.arr[j]` の読み書き)。

### 下ろさないまま残した形 (E9040 で止まる。試験は E9040 と理由を確かめる)
- `Option<MutexGuard>` を返す呼び出し: KIR の `lock()` はガードを `&mut T` で持つが、`Option<MutexGuard>` は集成体で、ガードの解錠とフラグがフレームごとの追跡。ガードを集成体の欄に持てる設計 (ガードの値化と所有の追跡の変更) が要る。見積もり: 2〜3 日 (下ろし 1 日、所有・解錠の検算 1〜2 日)。
- `from_mut` / `from_ref` のピンが 2 つ以上、型引数のない `core.ptr.cast`: VM のピンは番地でしか引けないので、ピンごとに区域 (型つき Ptr) を持つ設計に変える必要がある。設計案: ピンを `Area::One(T)` の区域として frame.bytes の写しから作り、`cast` は型引数の無い形を静的な型から決める検査器側の規則 (E 番号を足す) にする。検算 (`kverify/ptrcheck.rs`) の変更を伴うので 1 週間規模で、この枝には入れない。文面 (`PINS_REASON` ほか) は「VM が下ろせない」に直した ("ピンが 2 つ以上" の部分文字列は保つ)。
- 参照の先・添字の要素の配列の欄を受け手にするメソッド (`self.arr.sort()`、`ss[i].arr.reverse()`): 配列の欄の先頭を型なしの番地から `fat` にするため型つき Ptr の検算が通らない (型なしの Ptr の命令が 2 個)。配列の欄の区域 (`Area::Fixed`) から `Elems` の `fat` を作る規則が要る。見積もり: 2 日。
- `std.task.await_js` (wasm 専用。意図して残す)、char の `display_fmt` を alloc なしの関数から呼ぶ形 (補助が alloc を要る)、Drop を持つ値を持つ閉包を Vec へ逃がす形 (`escape_vecs`)、所有物の `Option<&T>` の unwrap・構造体パターン・入れ子の集成体の clone (設計上の拒否)。

### 試験を元の厳しい形に戻したもの
- `run_ok_or_gap`・`run_vm_or_gap` を廃止 (E9040 を許さず、走って期待値と一致を見る)。kir_native の構造体の HashMap の鍵、user_drop の Result 欄、check_borrow の static 読み、tast_side、suspend、vm_lower_constinit、depth_explicit の spawn_deep (VM・ネイティブとも 150000 が通る)、vm_lower_arrays の配列の欄、check_diag の派生 Ord の max・クロージャ内の `?`、run_interp の派生の比較。

### 続きの検証の結果 (dev-fast, slot3)
- cargo check --release / --release --no-default-features --bins: error 0。
- engine_compare 全群 (test-hooks 版 ksn、floor 付き): mismatch 0。
- fast 層: 1612 passed, 0 failed (193 バイナリ)。slow 層: 852 passed、初回 1 失敗 (kir_lower3 の move 取り込みの変更の拒否の試験。下ろせるようになったので外して通した)。fast 層の初回 2 失敗 (user_drop の Result 欄をネイティブで、vm_lower_refs の move 取り込みの持ち越し) は、LLVM の Result の欄と試験の直しで通した。

## 続きの続き: 配列の欄のメソッドと Option<MutexGuard> (w/mlast2)

### 下ろした形 (検算器 `kverify/ptrcheck.rs` は変えていない。DENY_UNTYPED_IN_USER = true のまま)
- 参照の先・添字の要素の配列の欄を受け手にするメソッド (`self.arr.sort()`、`self.inner.arr.reverse()`、`ss[i].arr.reverse()`、`&self` の `contains` など)。前: 参照から作る要素の列 (`fat`) は検算器の規則で作れず、型なしの Ptr の命令が 2 個残って E9040。後: 受け手の欄を枠の領域 (大きさの分かる `frame.bytes`。区域の検算が範囲の内と言う) へ写してそこから `fat` を作り、欄が `&mut` なら呼び出しのあとに書き戻す (`kir_lower_coll.rs` の `place` と `try_mcall`、`CollCx::arr_ref` / `arr_wb`)。`&mut` の受け手は排他なので、呼び出しの間に欄を見る者はいない。
  - 制限 (shortcut): 結果が写しを指しうる形 (参照・スライス・集成体) のメソッド (`first()` など) は従来どおり下ろさない (理由つき E9040)。呼び出しの途中の panic では書き戻さない (`panics never` の `sort` / `reverse` では起きない)。要素が型つきにできない配列 (配列の配列など) の欄は従来どおり下ろさない。
  - 検算器に「固定長の列 (`Fixed`) から `Elems` の `fat` を作る規則」を足す案 (notes の元の見積もり) は、「検算器を緩めない」の指示と、欄の先頭の型づけが参照からの番地に及ぶ検算の変更になるので採らなかった。写す方式は余分な欄の写しが入るが、検算器は変わらない。
- `Option<MutexGuard<T>>`・`Result<MutexGuard<T>, E>` を返す呼び出し (`try_lock` 相当) と、ガードを値で渡す呼び出し (`t.take(g)`)。前: ガードは `lock()` の結果の `&mut T` (束縛や文の終わりの印で外す追跡) で、集成体の欄に置けず、宣言だけの `std.sync.MutexGuard.drop` が単相化の候補に来て E9040。後: ガードを構造体 `std.sync.MutexGuard<T>` `{ r: ptr#One(T), m: ptr, $live }` にする (`kir_lower_agg.rs` の `build_def_with`。T は 64 ビット以下のスカラーか構造体)。
  - 作る: `Some(t.M.lock())`・`Ok(..)`・束縛したガード `Some(g)`・値渡しの引数が `coerce_fn` を通るとき `guard_wrap` が `lock()` の結果から構造体を作り、元の印 (`stmt_guards` の登録・束縛の印) は落とす (持ち主が構造体の値に移る)。
  - 捨てる: 既存の手書き `Drop` の追跡 (移動の印 `Owned::Val`・束縛しなかった部分の解放・`Option` / `Result` の枝ごとの解放) にそのまま乗せる。`drop_value` が `m` に `ksn.thr.munlock` を 1 度だけ呼ぶ (本体の無い `drop` は呼ばない)。`if let Some(g)` / `match` / `let o = ..; core.mem.drop(o)` / 早い `return` / ループの中で、外れ漏れ・二重の外しは起きない。
  - 使う: 構造体のガード `g` の `get()` / `get_mut()` は `r` から参照にする (`kir_lower_sync.rs` の `guard_field`)。
  - 試験: `drop_owner.rs` の `option_and_result_of_a_guard_run_and_unlock_exactly_once` (各形のあとに `lock` し直す。漏れは deadlock になる。VM・ネイティブ)・`a_returned_guard_stays_held_by_the_caller` (返したガードは受け取った側で保たれる)・`a_guard_passed_by_value_runs_and_unlocks_in_the_callee` (前は E9040 と確かめていた P5)。`check_diag.rs` の `returning_an_option_of_a_mutex_guard_does_not_panic_the_checker` は `mg_option`・`mg_result` が実行・ネイティブとも通る形に直した (`mg_borrow` = static の Mutex の参照を返す形だけ E9040)。
  - 残り (E9040): ガードを `move` で取り込むクロージャ (`drop_owner` の P6・P9)・RwLock のガード (`read` / `write` の結果は従来どおり `&T` / `&mut T` の追跡)・局所の `Mutex` を返す関数のガード・欄にガードを持つ型 (言語が E3060 で拒む)。
