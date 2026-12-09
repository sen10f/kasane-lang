# w/s4heap: 段 4 F9 のうち入口の `heap M`

## 何をなぜ

G5 の「入口の `heap M` を超えたら AllocError (panic ではなく値)」(信頼の変換 G5・2.4「ヒープ。」・8 章の決定 19) を実現した。入口 (`kasane.toml` の `entry` が指す関数) のヘッダに、`depth M` と同じ形で任意に `heap M` (ヒープの合計の上限。単位はバイト) を書ける。省けば上限なし。

- 字面: `fn t.main() -> Result<(), E> uses [..] panics .. stack N depth M heap K`。正規形は `stack`・`depth`・`heap` の順 (`ksn fmt` が並べ替える。`impls`・`pub` の前)。`heap` は文脈キーワード (識別子としても使える)。
- 診断: 入口以外に書くと E4014 (文面を `depth`・`heap` の両方に広げた)、`heap 0` は E4015 (1 以上。上限なしは省く)。新しい符号は足していない。
- 意味: 入口から使う `alloc.raw.Buf` の確保 (`Buf.with_capacity`・`Buf.grow`・`std.alloc.System` の `alloc`/`realloc`) の「生きている要求バイトの合計」が M を超えるときは、確保せず `Err(AllocError)` を返す (旧い領域は生きたまま)。解放した分は戻る。サイズ 0 は 1 バイトと数える (どの実行系も 0 を 1 に直して確保するため)。
- 数え方はプロセス全体 (スレッドを跨ぐ。`spawn` したスレッドの確保も入口の `heap M` の同じ合計に足す)。入口ごと・スレッドごとにはしない: 実行系のヒープ (VM の arena・libc の malloc) がプロセスで 1 つで、最小で済むため。
- VM・ネイティブで同じ規則 (要求バイトで数えるので、境界も一致する。試験 `exactly_the_limit_is_allowed_and_one_more_byte_is_not`)。VM は予約した仮想領域の大きさではなく割り当ての合計で数える (設計の注意どおり)。

## 実装の置き場

- 文法・字面: `spec/grammar.ebnf` (`heap_attr`)、`lexer.rs` (`is_contextual`)、`headers.rs`・`program.rs` (`Def.heap`)、`stdcache.rs` (キャッシュの版を `KSNSTD05` に)、`fmt.rs` (正規形の並び)、`contract_fns.rs`・`fixes.rs` (ヘッダの区切り語)、`doc.rs` (`ksn doc` のタグ)、`check.rs`・`explain.rs` (E4014・E4015)、VS Code の文法。
- `.ksnr`: `#[heap(N)]` (depth と同じ属性)。`ksnr.rs` (入力) と `ksnr_rev.rs` (逆変換)。往復の試験の道具 `tests/ksnr_roundtrip.py` は、単体のファイルが `fn <モジュール>.main` を持つときに入口にして manifest を作る (入口にしか書けない `depth`・`heap` の単体を通すため)。
- KIR: `Module.heap` (文面の先頭の `heap N` の行。0 のときは出さないので既存の KIR の文面・hash は変わらない)、新しい命令 `HeapAllocL`・`HeapReallocL` (文面 `heap.alloc.lim`・`heap.realloc.lim`)。`alloc.raw.Buf` の下ろし (`kir_lower_buf.rs`) だけがこれを出す。`HeapFree` はそのまま。借用検査・効果 (`alloc`)・検算器・最適化は `HeapRealloc` と同じに扱う。
- VM: `vm/arena.rs` (`alloc_lim`・`realloc_lim`。見出し 16 バイトの 2 語目に数えた要求バイトを持つ。合計は原子的な `HEAP_USED`)、`vm/run.rs`・`vm/compile.rs`・`vm/bc.rs`。VM の起動時 (`Vm::new`) に上限を決めて合計を 0 に戻す。
- 参照実行器: `kir_exec.rs` の `ByteMem` (`alloc_lim`・`realloc_lim`)。
- ネイティブ: `kir_llvm.rs`。上限があるモジュールだけ、すべてのヒープ命令を `@ksn.heap.alloc`・`realloc`・`free` (IR で出す。16 バイトの見出し。先頭の 8 バイトに数えた要求バイト、数えない確保は 0) に通す。上限なしのモジュールの IR は従来のまま (`malloc`・`realloc`・`free` を直接呼ぶ)。C ランタイム (`kir_rt.c`・`sysrt.c`) は変えていない (Kasane の確保を C 側で realloc・free する所は無いのを確かめた。`ksn_rt_sys_read_to_end` は呼び出し元が無い)。
- 試験: `stage0/tests/heap_limit.rs` (7 本)、適合試験 `spec/conformance/H1/heap_limit.{ksn,ksnr,expect.toml}`、台帳 `spec/guarantees.toml` の G5。

## 決めたこと (設計が決めていなかった所は最小を選んだ)

1. **単位はバイト**。設計は「合計」としか書いていない。`alloc.raw.Buf` の確保の要求バイトの合計で数えるのが VM・ネイティブで揃えやすい (見出し・区分の丸めを数えない)。
2. **数えるのは `alloc.raw.Buf` の確保の入口だけ** (設計の「数えるのは alloc.raw.Buf の割り当ての入口」どおり)。`Vec`・`String`・チャネル・クロージャ・dyn などの組み込みの下ろしの確保 (`HeapAlloc`・`HeapRealloc`) は、null を `Err(AllocError)` にする経路を持たないので数えない (数えて失敗させると null を書いて落ちる)。そのため新しい命令 `HeapAllocL`・`HeapReallocL` で Buf の確保だけを区別した。残り: `Vec.push` などが確保の失敗を値で返せる形になったら、それも `L` の命令に移す (台帳 G5 の reason に書いた)。
3. **入口は `kasane.toml` の `entry` の関数だけ** (depth と同じ。E4014)。`ksn test` のテスト関数・`spawn` の閉包の入口には書けない (spawn したスレッドも入口の合計に足す)。`spawn_deep` のように引数で上限を渡す口は作らない (最小。必要なら将来)。
4. **lock・kasane.cert・`ksn doc`**: 設計は heap を lock・証明書に載せるとは書いていない (表の「入口のヒープ」の行のみ) ので載せない。`depth` は cert の G12 の欄に載るが、それは静的な上界の値で、heap は実行時の上限で上界の主張ではないため。`ksn doc` は `depth` の隣にタグを足した (ヘッダの宣言なので)。
5. **木走査 (`--engine=tree`) は強制しない**: 廃止予定のため。ヘッダは通る。
6. **ネイティブで上限ありのときは全ヒープ命令が見出しつき**: 数えない確保も `free` で見出しを読むため。見出しを付ける・付けないの混在は `free` で判別できない。16 バイトで整列を保つ。wasm でも同じ IR (原子的な操作は単一スレッドでは普通の操作に落ちる)。
7. **適合試験の置き場は `spec/conformance/H1/`**: 設計_意味の基準.md の表にまだ資源の規則が無く、`tests/engine_matrix.py` は表に無い規則の番号を拒む (`適合試験の規則の番号が設計に無い`)。下の表の行を設計に足すまで `engine_matrix.py` は止まる (本枝では設計書を触らないので写しで足す)。

## 通した試験

- `heap_limit` 7 本 (dev-fast。VM・ネイティブ debug/release)、適合試験 `H1/heap_limit` (VM・ネイティブ release)。結果は下の「最終の結果」。

## 触っていない・残り

- `Vec`・`String`・チャネルなどの確保を数える (上の 2)。
- 参照実行器 (`kir_exec.rs`) の `heap` は単体の試験が無い (`interp_parity`・`kir_check_roots` は `test-hooks` が要る)。VM・ネイティブは試験あり。
- `ksn lock`・`kasane.cert` には載せていない (上の 4)。

## 各文書へ書く文面 (写し先と文面)

- `docs/design/設計_意味の基準.md` の表に 1 行 (番号 H1。規則): 「入口の `heap M` を超える `alloc.raw.Buf` の確保 (`with_capacity`・`grow`・`std.alloc.System.alloc`/`realloc`) は、全実行系で panic ではなく `Err(AllocError)` を返す。合計は生きている要求バイトで、解放した分は戻り、プロセス全体 (スレッドを跨ぐ) で数える。`heap` を省けば上限なし」。変更の欄: 「VM・ネイティブで揃えた (適合試験 H1)。木走査は強制しない」。その後 `python3 -I tests/engine_matrix.py --write`。
- `docs/design/設計_信頼の変換.md` 2.4 の「ヒープ。」の末尾: 「(済) 入口の `heap M` (バイト) を `stack N depth M` の次に書ける。数えるのは alloc.raw.Buf の確保 (`HeapAllocL`・`HeapReallocL`) の生きた要求バイトの合計で、プロセス全体。VM・ネイティブで揃う。Vec・String などの組み込みの確保はまだ数えない」。決定 19 に「済 (枝 `w/s4heap`)」。表 (:605) の行はそのまま。
- `docs/design/設計_改修計画.md` F9 の行・段 4: 「`heap M` は済 (2026-12-09、枝 `w/s4heap`)」。
- `spec/language.md` 3 章 (:31) の fn の並び: 「`const` → `uses` → `panics` → `stack` → `depth` → `heap` → `impls` → `pub`」。`heap` は入口のみ (入口以外は E4014、`heap 0` は E4015)。5.3 の深さの上限の段落の後に: 「ヒープの上限を決める書き方は 1 つだけ: 入口のヘッダに `heap M` (`depth M` の次。`M` は 1 以上のバイト数、0 は E4015)。入口から使う `alloc.raw.Buf` の確保の、生きている要求バイトの合計 (プロセス全体。スレッドを跨ぐ) が `M` を超える確保は `Err(AllocError)` を返す (panic しない。G5)。解放した分は戻る。省けば上限なし。VM が予約する仮想領域の大きさは数えない」。文脈キーワードの一覧 (:210) に `heap` を足す。
- `docs/known-limitations.md` (日英): 「`heap M` が数えるのは `alloc.raw.Buf` の確保だけで、`Vec`・`String`・チャネル・クロージャなどの組み込みの確保は数えません。木走査 (`--engine=tree`) は `heap` を強制しません。」 英: "`heap M` counts only `alloc.raw.Buf` allocations; allocations made by built-in lowerings (`Vec`, `String`, channels, closures, ...) are not counted. The tree interpreter (`--engine=tree`) does not enforce `heap`."
- `docs/engine-matrix.md` の表: 行「ヒープの上限 (`heap M`)」: VM ok (`vm/arena.rs`)・参照実行器 ok (単体の試験なし)・LLVM ok (`ksn.heap.*`)・木走査 未対応 (廃止予定)・wasm 未確認。
- `docs/checker-rule-map.md`: E4014・E4015 の行に `heap` を併記。
- CHANGELOG (日): 「入口のヘッダに `heap M` (ヒープの合計の上限。バイト) を書けるようにした。入口から使う `alloc.raw.Buf` の確保の生きた要求バイトの合計が `M` を超えると `Err(AllocError)` を返す (VM・ネイティブで同じ。プロセス全体で数える)。省けば上限なし。E4014・E4015 は `heap` にも使う。`.ksnr` は `#[heap(N)]`。」
- CHANGELOG (英): "Added `heap M` (total heap limit in bytes) to the entry header, like `depth M`. When the live requested bytes of `alloc.raw.Buf` allocations exceed `M` (counted process-wide, across threads), the allocation returns `Err(AllocError)` instead of panicking; the same on the VM and native code. Omitted means no limit. E4014/E4015 also cover `heap`. `.ksnr` spells it `#[heap(N)]`."
- ALPHA (日英) の既知の制限: 上の known-limitations と同文。
