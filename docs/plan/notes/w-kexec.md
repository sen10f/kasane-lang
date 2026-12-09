# w/kexec: 参照実行器 kir_exec の穴を直す (信頼の変換 5.6)

## 何をなぜ

kir_exec は const の初期化式の評価器 (w/s5d4) で、実行系どうしを比べる基準 (w/s5parity) でもある。ここで Rust が落ちる・VM とも ネイティブとも違う終わり方をすると `ksn check` が落ちる・基準が崩れるので、w/s5parity の notes「見つかったこと」の kir_exec の穴を直した。

- 起点は w/s5d4 (3128fa9d)。入口 `run_main` と `KSN_REF_ENGINE=kir_exec` (test-hooks) は w/s5parity の da2fa978 にあり、実行の再現に要るので cherry-pick した。s5d4 の `run_bounded` (const の評価の入口) と衝突したので、`run_bounded(.., agg_ret, main)` に両方の旗を持たせる形に合わせて解いた。w/s5parity と合流するときは、この 1 点 (`run_limited` / `run_const` / `run_main` と `run_bounded`) の解き方を採ればよい。

### 1. 32 バイト幅の値の読み書き (Rust の panic)

`Option` / `Result` の置き場 (`Op::Load` / `Store` / `MemLoad` / `MemStore` と、集成体の欄) の書き込みは、16 バイトの緩衝に `size_of` バイトを複写していて、24 バイトの集成体を持つ `Option` (`Option<String>`・`Option<{u64,u64,u64}>`。幅 32) で panic した。さらに `Result` の欄は集成体の項目の添字をそのままバイトに書いていて、入れ子の `Option` は添字 (8 バイト) を書いていた。
`encode_val` / `decode_val` (`write_val` / `read_val`、`mem_load` / `mem_store`) に一本化した: `Option` / `Result` は「枠 (`opt_slot_bits` ビットのペイロード) + 枠の上の 1 ビットのタグ (Some / Err = 1)」の整数を下位から並べた `size_of` バイト (LLVM の整数の並びと同じ。VM・ネイティブと同じ配置)。集成体のペイロードは中身のバイト、入れ子は入れ子のままの整数。読み戻しは新しい置き場の項目にする。`ByteMem::read` / `write` は 16 バイトを超える幅を `Err` にする (緩衝の外へ出ない)。
`Option<u128>` は今の下ろしが拒む (`Pay` に u128 が無い。W9040「型 u128 は Option / Result のペイロードに使えない」) ので、再現は幅 32 の `Option<String>`・`Option<{u64,u64,u64}>` と、欄に u128 を持つ構造体・`u128` の配列で足した。

### 2. 死んだ値の読み

VM は解放済みの領域・領域の外の読み書きを panic (終了コード 101) にする (`vm/run.rs` の `addr` / `bad_addr` と `run_entry` の `Outcome::Panic`)。kir_exec は `Err` で内部エラー (3) にしていた。
決めた意味: VM と同じ。文言も VM と同じに揃えた (解放済みの領域は `use after free: 解放済みの領域を読み書きした <番地> (<n> バイト)`、領域の外は `不正なメモリアクセス <番地> (<n> バイト)`、番地が 0x1000 未満なら `: 解放済みの値の可能性 (use after free)` を付ける)。`run_bounded` がこの 2 つの頭の `Err` を `Outcome::Panic` にする。const の評価では `Panic` が E4024「panics」になる。
参照実行器として: 5.6 の基準は「VM・ネイティブと同じ観測 (終了コードと出力)」なので、定義された panic に揃えるのが正しいと判断した (内部エラーだと engine_compare・fuzz3 が「基準なし」に数えてしまい、比べる意味が減る)。借用検査が通る入力では起きない (検査器の穴を網が見つけるための形)。

### 3. extern の記号が無い panic の文言

`extern_call` の `ffi::lookup` の失敗に付けていた `extern <名>: ` を外した (VM は同じ `extern_call` を呼ぶので VM も同じ文言になる。ネイティブの `kir_rt.c` / `sysrt.c` は `panic: symbol \`..\` was not found in \`..\``)。呼び出しの失敗 (`call_generic`) と集成体の戻り値 (未対応) の文言は変えていない。あわせて `extern_call` の `Err` を kir_exec の実行ループで内部エラー (3) にせず panic (101) にした (VM の `Ins::CallExt` と同じ)。`expect("extern 関数に link がない")` も `Err` にした。

### 4. 入力が原因で Rust が落ちうる所

- fat の ptr / len を `heap[h][0..8]` で読む 12 か所を `fat_parts` (項目が無い・短ければ `Err`) に、`Op::Tag` の `heap[h][0..4]`・`SetField` の `heap[h]`・`relocate` / `place` の項目の添字を範囲外なら `Err` (または語をそのまま残す) にした。
- 最後の網として `run_bounded` を `catch_unwind` で包み、Rust の panic は決まった内部エラー `Err(INTERNAL_ERR: ..)` (`kir_exec: 内部エラー (Rust の panic): <理由>`) にする。`const_eval` はこれを黙って数えず E4024 (「internal error of the constant evaluator」) にする (評価の結果を信じられないので fail-closed)。panic の標準の出力 (stderr の `panicked at`) は残る (理由の手がかり)。
- 残っている穴 (未対応): 値番号・ブロック番号の添字 (`vals[..]`・`blocks[..]`) は検証済みの KIR を前提にしたまま。上の網で Rust の panic にはならず内部エラーになる。

## 足した試験

- `stage0/tests/kir_exec_holes.rs`: 幅 32 の値 (const fn の中の const の評価・実行を VM と比べる)・死んだ値の読み (VM と同じ 101 と `use after free`)・extern の記号が無い panic の文言が VM と同じ。const の評価の対照 (期待を変えると E4024)。実行系の 3 件は `--features test-hooks`。足す前は 4 件とも落ちることを確かめた。
- `kir_exec` の単体: `option_and_result_bytes_round_trip` (入れ子の `Option`・`Result`・集成体つきの往復)。`out_of_bounds_access_is_an_internal_error` は意味を変えたので `out_of_bounds_access_is_a_panic_like_the_vm` に改めた。

## 未検証

- 試験一式 (`tests/run_tests.py`・`par_test.py` の fast / full)・engine_compare・fuzz3 の通し。動作確認は dev-fast の ksn で `kir_exec_holes` (4 件)・`const_eval`・`depth_limit`・`kir_inline_depth`・`certificate`・`interp_parity` (17 件。w/s5d4 の版) と、`cargo test --bin ksn kir_exec` (16 件)、`cargo check --no-default-features --bins` だけ。
- `tools/fuzz/fuzz3.py` の droporder・payloads を kir_exec で 120 本走らせ、Rust の panic が 0 になったことは見た (以前は半数以上で `range end index 32` )。w/s5parity の engine_compare の `ref_skip` の件数が減るはずだが測っていない。
- w/s5parity 側の `interp_parity.rs` は「kir_exec が止める = `use after free` の 101、または内部エラー 3」を許す書き方なので、この枝の後は 101 だけになる。厳しくしてよいが、ここでは触っていない。
- 設計書・CHANGELOG は書いていない (取り込み側で)。`docs/design/設計_信頼の変換.md` 5.6 に「基準の死んだ値の読みは VM と同じ panic」の 1 行を足すとよい。
