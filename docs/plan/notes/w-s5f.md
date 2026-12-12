# w/s5f: 段 5 の入るものの未 2 件 (pure_region・depth_sccs の事実の表、C ランタイムの表の照合)

## 何をなぜ

1. **深さの検査の省略を検算器の事実の表から引く (F7 の残り)。** `pure_region`・`depth_sccs`・`bare_base_insts` と、枠の見積もりが使う型の幅 (`vbits`・`agg_bits`・`slot_bits`)・`wasm_export_name`・`kasane_base_inst` を `kir_llvm.rs` から `stage0/src/kverify/depth.rs` (別クレート ksn-verify) へ移した。`depth::facts(m, entry, elide) -> Facts { pure_h, dscc, bare }` が KIR だけから表を作る。`kir_llvm::emit_program` は `trusted: bool` をやめ `Option<&Facts>` を受け取る。`None` なら純粋域・輪の表・基本メソッドの省略を全部空にして何も省かない (fail-closed)。`cli.rs` の 3 か所は `facts(.., untrusted_reason(..).is_some())` を渡す (信頼のビルドは従来どおり純粋域を空にする。SOUND-9)。`emit(m, entry)` (`ksn kir --llvm`・試験) は `facts(.., true)`。kir_llvm の中に省略の計算は無い。
2. **C ランタイムの公開関数の表と照合。** `kir_axioms.rs` に `RT_ABI` (名前・戻り値・引数、95 行。型は `void/i32/i64/sz/float/double/ptr`、`sz` はポインタ幅) を置いた。`stage0/tests/rt_abi.rs` が (a) 各行を `kir_rt.c`・`sysrt.c` の非 static の定義と、(b) kir_llvm.rs の `declare ... @ksn_*` すべてと (名前が表に無ければ落ちる・表の行が宣言されていなくても落ちる)、(c) kir_llvm.rs の `call <型> @ksn_*` の戻り値の型と照合する。

## 見つかった食い違い

- `ksn_parse_int` の C の長さの引数と添字が `long` (LLP64 の Windows では 32 ビット) なのに、kir_llvm はポインタ幅の整数 (i64) で渡していた。2 GiB 以上の文字列で上位が落ちる。`ptrdiff_t` に直した (`kir_rt.c`)。ほかの 94 行は一致。

## 検算器の行の置き場 (規則の表の行を増やさないため)

新しい検算器のモジュールを足すと `spec/tools/check_all.py` の rules が「規則の行が無いモジュール」で落ち、`spec/rules/kverify.toml` の行を足すと rules_hash が変わる。そのため事実の表は既存の `depth.rs` (G12 の行の範囲) に、`RT_ABI` は既存の `kir_axioms.rs` (公理 X1 の行) に置いた。**後でまとめて直す候補** (rules_hash が変わる): `spec/rules/axioms.toml` に X3「C ランタイムの公開関数の表」(file = `stage0/src/kverify/kir_axioms.rs`、sym = `pub const RT_ABI`)、`spec/rules/kverify.toml` の G12 の行 (または新しい行) に `depth::facts` (純粋域・輪の表) の説明、`docs/checker-rule-map.md` の対応。今回は表を変えていない。

## 限界・残り

- 信頼のビルドは純粋域を使わない (SOUND-9 のまま)。「上界が示せた根では信頼のビルドでも省略を許す」(G12 の (s) の後半) は、枠の表 (`.stack_sizes`) の結果を `facts` に渡す配線が要るので未。`facts` の純粋域は今も KIR の枠の見積もり (`frame_of`) と名前の接頭辞 (`ksn.`・`alloc.vec.Vec.`・`alloc.string.String.`) を読む。接頭辞を `origin` の読みに替えるのは別項目 (stage5-exit.md の B の 3)。`mem_effects` は未着手。
- RT_ABI の照合は kir_llvm の `declare` と `call` の戻り値まで。`call` の引数の型・個数は、書式の置き換えが多く文面の照合では見ない (IR を `ir_check::per_function` が見るのは同じモジュールの `define` への呼び出しだけ)。wasm の C (`wasm/` の rt.c・wasi.c) は対象外 (表に載せていない関数がある)。
- 出す IR は変えていない (計算の移動のみ)。性能の再測定はしていない。
- CHANGELOG・設計書は未更新 (取り込み側で)。
