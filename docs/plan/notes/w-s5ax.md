# w/s5ax: intrinsic の印と .sig の生成・公理の表の拡張・システムコールの照合 (段 5 の D4 の残り・CONS-1)

起点は w/s5kv (788ce8c5)。実装だけの役。cli.rs・kasane.lock・CHANGELOG・設計書は触っていない。

## 何をなぜ

- **intrinsic の印**: stdlib の本体の無い fn (`spec/stdlib/**/*.sig` の fn の行。895 行) が intrinsic。OS に触る std の 9 ファイル (env・fs・io・net・process・rand・task・thread・time) を `.sigx` に移した。`.sigx` は `.sig` と同じ書式で、fn の行の末尾に `//@ sys=<Linux x86_64 のシステムコール,...>` (OS の操作が無いが OS の葉を持つ行は `sys=none`) を付けられる。印つきの行は 80。
- **.sig の生成**: `python3 -I spec/tools/gen_intrinsics.py` が `.sigx` から印を外して `.sig` を作る (今の `.sig` とバイト一致のまま。`.sigx` の無い `.sig` は印なしの入力そのもの。`gen_num_sig.py` の `num.sig` もそのまま)。`--check` は `spec/tools/check_all.py` の 5b から呼ぶ。`.sig` を手で直すと check_all が落ちる (二重に持たれない)。
- **公理の表**: 同じスクリプトが `stage0/src/kverify/kir_intrinsics.rs` (自動生成) を作る。895 行、各行は 鍵・署名の文面の SHA-256 の先頭 16 桁・uses・panics (never / may / 変数 P)・書き込む引数の添字 (`&mut`・`*mut` の引数)・返す生ポインタか・システムコール。表の全体の hash を `TABLE_HASH` に置く。`kir_axioms.rs` に `Intrinsic`・`IPanic`・`intrinsic(key)`・`intrinsics_hash()`・`axioms_hash()`・`check_intrinsic(f)` を足した。
- **既存の `ksn.*` の公理 (38 行) に記憶域の前提**: `Axiom.mem: Mem { args, global, alloc }` (ロック・Atomic の書き込み・通路は引数 0 の先、`thr.new` は大域の表と確保、`chan.grow`・`free` は引数 0 と確保、`ptr.*` と読むだけの行は無し)。`ksn.atm.*` を `state` にする規則を名前の前置き (`starts_with("ksn.atm.")`) から行の列挙 (`STATE_V2`) に直した。
- **検算器が表で信頼する**: `verify_module` に、`origin = stdlib` の extern の関数が表に行を持てば uses ⊆ 行の uses (行が `E` を持てば何でも)・行が `panics never` なら never を求める照合を足した (`check_intrinsic`)。現状の KIR では intrinsic はほとんど Op に下りて Func にならない (extern は `core.panic.rt_panic` だけで表に無い) ので、この照合は今は実質動かず、段 5 の型つきの Ptr や stdlib 証明書が intrinsic の Func を作るときの受け口。
- **システムコールの照合**: `stage0/src/confine_sys.rs` (試験だけ)。(A) 申告したシステムコールは、行の葉が許す表 `LEAF_SYS` か基本表 `BASE_SYS` に入る。(B) `confine::ALWAYS_DENY` を申告しない。(C) `confine::DENY_WITHOUT` (葉が無いと seccomp が拒む組。`DENY_WITHOUT` を `pub(crate)` にした) の拒むシステムコールを申告する行はその葉を持つ。(D) `LEAF_SYS` 自体が G14 の拒む組と矛盾しない。(E) 葉の無い行は申告を持たない。最初に書いた印の `os_listen` が `connect` を持っていて (A) で落ち、直した (本物の過大申告の発見)。
- **実際のシステムコールの記録**: `stage0/tests/intrinsic_syscalls.rs`。基準のプログラム (print_line だけ) の `strace -f` の記録を引いた残りが、申告 + 基本表に入ることを見る (rand・fs.exists・時計の 3 例)。`KSN_SYSCALL_TRACE=1` かつ `strace` がある Linux だけで動く opt-in (この環境に strace が無い)。
- **名前による免除**: `kir_axioms.rs` の試験 `name_exemptions_are_static_fn_only` が、`verify.rs`・`kir.rs`・`kir_axioms.rs` の試験より前で `starts_with(...)` が `ksn.`・`std.`・`core.`・`alloc.`・`*_FN`・`exempt` を引くのを、`STATIC_FN` と (w/s5d4 が外すまでの) `CONST_FN` の定数だけに限る。`check_all.py` の 7 (リテラルの前置きが 0) と合わせて 2 重。CONST_FN が外れたら試験の `ALLOWED` から消す。`term.rs` の `ksn.atm.`・`ksn.thr.` の前置きは停止の解析 (G13) が待つ補助かを見る読みで、効果・panic の免除ではないので範囲外 (残り)。
- **証明書・規則の一覧**: `spec/rules/axioms.toml` を `status = "一部"` にして `[[axiom]]` の 2 行 (X1: `AXIOMS`、X2: `INTRINSICS`) を足し、`check_all.py` が file・sym の実在を照らす。`cert.rs` の前提 `stdlib_axiom` を「ksn.* 38 行・intrinsic 895 行」と 2 つの表の hash に直し、まだ無い stdlib の証明書を前提 `stdlib_certificate` (未整備) に分けた。

## 想定内の変化 (取り込み側)

- `spec/rules/axioms.toml` の文面が変わったので、規則の一覧の hash (`ruleset`) が変わる。`kasane.lock` を持つパッケージ (examples/kvapp・tutorial_ui・ui_demo など) は `ksn lock --upgrade` が要る。この枝では lock を書き換えていない。
- stdlib の hash: `.sig` はバイト一致なので stdlib の中身の hash は変わらない。`stage0/src/` の hash (build_id) は変わる。

## 文書の文面 (取り込み側が書く)

- 設計_信頼の変換 4.3: 「本体の無い関数は `[intrinsic]` として 1 か所に置き」を、実装は `.sigx` の印 (`//@ sys=`) から `.sig` と公理の表 (`kir_intrinsics.rs`) を生成する形で満たした、と書く。`.ksn` への `[intrinsic]` 属性の導入は取らず、.sig が本体の無い宣言の置き場である現状を `.sigx` に広げた (理由: 構文・パーサを触らず、.sig と .ksn の二重を作らない)。
- 同 4.3 の (1) システムコールの記録の試験: `intrinsic_syscalls.rs` (opt-in、strace 要)。(2) 戻り値の性質の VM とネイティブでの照合は未。
- 改修計画 D4 の「intrinsic の印と .sig の生成、システムコールの照合」と CONS-1 の「公理の表を intrinsic 全体に広げる」を済 (一部) に。公理の件数: `ksn.*` 38 + intrinsic 895。
- stage3-audit.md の公理の項: 名前による免除は STATIC_FN と CONST_FN のみ (CONST_FN は w/s5d4)。

## 未検証・残り

- 動かしたのは: `cargo check --profile dev-fast --bins`・`--release --no-default-features --bins`、`-p ksn-verify` の単体 79 本 (通る)、`--bin ksn confine_sys`・`axioms_match_the_lowered_helpers`、`--test certificate assumptions_are_listed_by_name`・`kverify_parity`・`kverify_lowered`、`spec/tools/check_all.py` (全通過)、`tests/kverify_lines.py` (7,390 行 <= 1 万)。`intrinsic_syscalls` は偽の strace (起動して空の記録を返す) で 3 例のプログラムが下りて走るところまでだけ。
- **未検証**: 本物の `strace` での記録の照合 (記録の読み取り・申告の過不足)。申告したシステムコールの中身 (特に net の名前解決・process の spawn・thread の `RES`・`SPAWN` の列) は glibc の実装と `sysrt.c` の読みで書いた過大申告で、Linux の記録で確かめていない。全部の行を strace に掛ける道具 (各 intrinsic を呼ぶ最小のプログラム) は 3 例だけ。
- 全部の試験 (`tests/run_tests.py`・`par_test.py`)・LLVM ネイティブ比較・`--release` のフルビルドは走らせていない。
- 残り: (a) `extern "C"` の stdlib (display の `ksn_rt_display_*`・tls の `libssl`) は intrinsic の表に載せていない (`.ksn` の extern で、A1 の extern の `uses` の枠)。(b) `origin = stdlib` の関数ごとの KIR の hash を持つ stdlib の証明書。(c) `kir_axioms::check_intrinsic` を効かせる、intrinsic を Func にする下ろし (型つきの Ptr との合流、w/s5ptr)。(d) `term.rs` の名前の前置き (G13 の待つ補助の判定) を表の列に置き換える。(e) CONST_FN の免除の削除 (w/s5d4)。(f) `Mem` の前提を検算器が使う (今は申告と hash だけ)。(g) 表の `writes` は署名の字面から取るので、`&mut` を含む型の別名や `&` の中の `Cell` 相当は拾わない。
- 競合: `verify.rs` に 7 行 (check_intrinsic の呼び出し) だけ足した。w/s5ptr が `verify.rs` の同じ所 (`verify_module` の関数ごとの照合の並び) を触ると衝突しうるが、機械的に解ける。
