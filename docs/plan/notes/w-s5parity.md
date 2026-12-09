# w/s5parity: parity・fuzz3・engine_compare の基準を木走査から kir_exec と期待値に替える (信頼の変換 5.6)

## 何をなぜ

木走査 (`--engine=tree`・interp.rs) の取り除き (M-last) の前提として、木走査が「基準」「比べる相手」だった試験・道具を、期待値つきの適合試験と参照実行器 kir_exec に替えた。木走査そのものは消していない。

### kir_exec の入口 (cli.rs は触らない)

- `stage0/src/kir_exec.rs`: `run_main(m, key)` を足した。`run_limited` の中身を `run_inner(.., main)` に出し、`main` のときだけ入口の戻り値が `Result<_, E>` (集成体) でもよいことにし、`Err(e)` なら同じ実行の中で `ksn.entry.debug` を走らせて `Error: <e の Debug 表示>` を診断 1 行で出し、`Outcome::Exit(1)` にする (VM の `vm::run_entry` と同じ形)。`run` / `run_limited` の挙動は変えていない。
- `stage0/src/vm/mod.rs`: `run_entry` に隠しの切り替え `KSN_REF_ENGINE=kir_exec` (feature `test-hooks` だけで効く) を足した。`ksn run --engine=vm` が VM の代わりに `run_ref` (kir_exec) で走る。出力・終了コード (0 / 101 panic / 101 Abort / Exit / 102 stack overflow / 1 Err) は VM と同じ形。下ろせない入力は VM と同じ `vm engine skipped` 文言で失敗する (下ろしは共通)。cli.rs を触らずに済むよう、cli の入口ではなく vm 側に置いた。
- 既存の `ksn kir <FQN> --run` は整数の引数・戻り値だけで、`Result` を返す `t.main` を扱えないので使えなかった。

### 置き換えた基準と比べる組

| 道具 | 前 | 後 |
|---|---|---|
| `stage0/tests/interp_parity.rs` (17 件。test-hooks) | `--engine=tree` で 101 と `use after free` | 死んだ値の読みは kir_exec が止めること (`use after free` の 101、または kir_exec の「不正なメモリアクセス」の内部エラー 3) と既定の実行系 (VM) の 101。生きた値の 6 件は VM と kir_exec の終了コード・stdout の一致 + 各試験の期待値 |
| `tools/fuzz/fuzz3.py` | tree 基準で tree・vm・native | `ref` (kir_exec) 基準で ref・vm・native。`--legs build,noattr` で `ksn build` (デバッグ) と属性なし (`KSN_LLVM_NO_ATTRS=1` の release) を足せる。`--ref-ksn` (test-hooks の ksn)。`tree_timeout` は `ref_timeout` に改名 |
| `tests/engine_compare.py` | tree 対 vm | kir_exec 対 vm。`--legs build,release,noattr` で kir_exec 対 ksn build / build --release / 属性なし。VM は走ったが kir_exec が下ろせない・Rust で落ちたものは `ref_skip` (理由を集計。floor に `ref_skip` を書けば上限) |
| `tests/conformance.py` | 期待値と vm・native | `--ref-ksn` を渡すと期待値と kir_exec の脚 (`ref`) も照らす (46 件とも ref で通った) |
| `tests/run_tests.py` | -- | 0b に `cargo build --release --features test-hooks` (`target/hooks`、2a と同じ置き場) を足し、conformance・engine_compare・fuzz3 に `--ref-ksn` を渡す。engine_compare に `--legs build,release,noattr`、fuzz3 (80 本) に `--legs build,noattr` |

比べる組は、kir_exec 対 {vm, build (デバッグ O1), build --release, 属性なし} の 4 つ (設計 5.6)。

### 件数の増減

- interp_parity: 17 件のまま (減らしていない)。kir_exec にも下ろせない 2 件 (b4・for_binding_dies_each_iteration) は kir_exec の脚を飛ばし、既定の実行系 (VM。下ろせないときは木走査へ退避) の 101 の確かめだけが残る。
- conformance: 46 件のまま (脚が 1 つ増えた)。
- engine_compare: 件数は同じ (対象は同じ入力)。脚が増えた分だけ比較が増えた。
- fuzz3: 80 本・100 本のまま。

## 文書の文面 (取り込み側で反映)

- `docs/design/設計_VM一本化.md` の M-last の行: 「`engine_compare.py` を VM 対 LLVM にする」は、実装は「kir_exec 対 {vm, build, build --release, 属性なし}」にした (木走査の取り除きの前提は満たした)。`tests/vm_fallback_floor.json` の `tree_timeout` は読み替えで `ref_timeout` として読める (ファイルは書き換えていない)。
- `docs/design/設計_信頼の変換.md` 5.6 の「差分」の段落: 「基準を kir_exec に替え」は入れた (隠しの入口 `KSN_REF_ENGINE=kir_exec`、test-hooks)。生成器に `panics never` の関数を足す・食い違いの自動縮小の `stage0/tests/data/` への回帰化・夜間の実行は未。
- `docs/design/設計_信頼の変換.md` 5.5 の「sig_impl_parity・vm_natives_parity・engine_compare を 5.6 の基準に替える」のうち engine_compare は済み。sig_impl_parity・vm_natives_parity は未 (この枝の範囲外)。
- `tools/fuzz/README.md` は書き換えた (fuzz3 の節)。

## 見つかったこと (kir_exec の穴。直していない)

- kir_exec が i128 の語に収まらない型 (32 バイト幅。`Option<u128>` など) の置き場の書き込みで Rust の panic (`kir_exec.rs:285`・`:300` 付近、`range end index 32 out of range for slice of length 16`)。fuzz3 の droporder・payloads の一部で出る。fuzz3・engine_compare は「基準なし」の断り (`ref_skip`) に数える。直したら断りが減る。
- 死んだ値の読み (借用検査を外した入力) は kir_exec では終了コード 3 の内部エラー「不正なメモリアクセス」で止まり、VM の panic `use after free` (101) とは形が違う。
- extern の記号が見つからない panic の文言が、kir_exec は `panic: extern <名>: ...`、VM・ネイティブは `panic: ...`。engine_compare は比較のとき接頭辞を外す。
- `ksn run` が通す入力でも `ksn build` は fmt・lint (E9040 以外の診断) で止まることがある。engine_compare の脚はそのとき `leg_skip` に数えて比べない (data・examples で build 19・release 20・noattr 20 件。linear_ok・check_ok は未測定)。

## 未検証

- `tests/run_tests.py` の通し (0b の追加を含む)・engine_compare の全群・fuzz3 の 80 本/100 本の release での結果、`--floor` の値の見直し (`ref_timeout`・`ref_skip` の上限の書き込み)。
- 動作確認したのは dev-fast の ksn で、interp_parity (17 件 ok)・conformance (`--ref-ksn` つき 46/46)・engine_compare (linear_ok・check_ok と、data・examples の `--legs build,release,noattr`)・fuzz3 (`--legs build,noattr` を 40 本。食い違い 0)・fuzz3 `--self-test` だけ。
- `cargo check --profile dev-fast` (既定・`--features test-hooks --tests`・`--no-default-features --bins`) は通した。
- 木走査固有の `TREE_TOO_BIG` (net_async_mt_stress) は kir_exec 基準でも外したまま (kir_exec が大きいタスク数で走るかは未測定)。
- `tools/fuzz/fuzz.py` (kir と kir_opt の比べ) は木走査を基準にしていないので触っていない。
