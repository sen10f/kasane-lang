写し済み (w/docs6)

# w/fix8: dev a0483098 のフル検証 (full_dev8.log) で落ちた段の直し

起点 a0483098。段ごとに「何をなぜ」を書く。

## 1. selfhost/emit の E9072 (検算器 K12)

`emit.util.dec` の `while going && i < b.len() { .. i = i + 1usize .. }` で、前段 (arith_proof.rs) は `i + 1usize` が溢れないと示したが、
検算器 (kverify/arith.rs の K12) が確かめられなかった。KIR では `going && i < b.len()` の右辺 (`i < %12`、`%12 = field %0, +8`) が
短絡の合流ブロック `b4` の引数 (bool) の辺のうち、右辺のブロック `b3` を通る 1 本だけが真になりうる。`val_facts` は合流の辺の事実に現れる値を
「定義が合流先を真に支配するもの」だけに絞っていたが、`%12` は `b3` (右辺) で定義され `b4` を支配しない (偽の辺 `b1 -> b4` が直接入る) ので
事実ごと捨てられた。

直し: 残す値の条件を「合流先 `jb` に支配されない (jb 自身も含めない)」に変えた。`jb` の最後の通過より後に定義 `db` を通るには、
`jb` を通らずに `db` へ着く道が要る。`jb` は使いを支配する (SSA の規則) ので、そういう `db` は `jb` に支配される値に限られる。
よって `jb` に支配されない値は最後の通過の時点のものがそのまま使いに届く。従来の条件 (jb を真に支配する値) は新しい条件に含まれる。
合流先自身の引数・合流先の中の定義・合流先に支配される閉路の本体の値は従来どおり捨てる (既存の反例の単体試験 2 本が通ったまま)。
単体試験 `facts_with_values_defined_on_one_edge_of_a_short_circuit_join_survive` を足した。健全性は弱めていない (ゲートの E9072 は残る)。
selfhost・apps・ui・examples・bench・perf を `ksn check` して E9072 / E4037 が残っていないことを確かめた。

## 2. docs の ksn ブロックの E2073

E2073 (引数なしの閉包も、関数を呼ぶだけなら関数値で書く) の拡張で、`spawn` / `spawn_local` の例の `fn() -> u32 capture [] { t.worker() }` が当たった。
`t.worker` をそのまま渡す形に直した: チートシート.md・docs/borrow_rules.md (と docs/borrow_rules/K10_ok.ksn)・docs/en/borrow_rules.md・docs/en/cheatsheet.md。

## 3. spec/tools/check_all.py の guidance

E4037 の説明が「`ksn fix` が直す」と言うのに、直しの生産者 (cli.rs・fixes.rs など) が `"E4037"` を名指ししていなかった。
直しの生産者 (`arith_proof::wrap_fixes`) は cli.rs の fix に接続済みだが、`KSN_FIX_ONLY` で E4037 を選べなかった。
`KSN_FIX_ONLY=E4037` のときもその書き換えを当てるようにして、cli.rs が E4037 を名指しするようにした (指定なしの挙動は同じ)。check_all.py は変えていない。

## 4. oneway_ledger の opt_unwrap 92 -> 94

増やしたのは w/s5d2 の適合試験 `spec/conformance/P6/unwrap_err*.ksn` (unwrap の panic の文面そのものを確かめる入力で、unwrap が題材)。
書き方の揺れではないので、数える対象から外し (`REJECT_DIRS` に追加)、台帳を実数の 91 へ下げた (台帳は増やしていない)。

## 5. fmt_fix_diff の nested_block_on*

`ksn fix` が E2073 で `block_on(fn() -> () capture [] { t.inner() })` を `block_on(t.inner)` に書き換えると、E4023 (入れ子の `block_on`) が消えた。
本物の検査器の穴: `check_nested_block_on` は `block_on` の引数が閉包のときだけ中を見ていた。関数値 (`block_on(t.inner)`、閉包の中の
`spawn_local(t.inner)` の引数の関数値) も調べるようにした (check.rs)。新しい誤りの見本 `unsound/nested_block_on_fn_value.ksn` を足した。
残りの「未対応 0 -> 1」は `block_on(std.task.yield_now)` が KIR に下りない (「std.task の引数は引数のない閉包でなければならない」) ため。
`std.task.*` は下ろしが呼びの形でだけ扱う中断点なので、E2073 の対象から外した (tast_rules/oneway.rs)。閉包のままが正。

fmt_fix_diff.py: E4037 は `ksn fix` (arith_proof::wrap_fixes) が消す符号だが診断に直しの印が付かないので、E4036 と同じに「fix が消す符号」へ数えた (表 tests/fmt_fix_diff_known.json は変えていない)。

E2073 は戻り値の型も閉包と関数が同じときだけにした (tast_rules/oneway.rs `same_ret`)。`diag/E2040` (`fn() -> t.Raw capture [] { core.panic.todo() }`) は、`!` を返す
`core.panic.todo` を関数値にすると閉包に書いた戻り値の型 (`t.Raw`) が消えて spawn の `T` が決まらず、E2040 (Send 違反) が E2044 に変わっていた (拒否は変わらないが診断が変わる)。

## 6. native ratio

`linear_ok/closure_call_effects_match.ksn`・`fn_type_effects_contained.ksn` は、試験の入力そのものが E2073 に当たって `ksn build` が止まっていた。
閉包の呼び先に引数を足して (`t.noisy(_x: u8)`・`t.quiet_n(n: u32)`) 閉包の形のまま通るようにした (`let r = e; r` に二文にすると `ksn fmt` が戻す)。
`examples/tutorial_ui`・`examples/ui_demo` は lock の E9022 / E9071 (項 9) で止まっていただけ。`tutorial_bindgen` は ld.lld の `-ldemo` で従来から退避 (下限 18 の中の 1 件)。下限は下げていない。

## 7. cargo test (fast)

- net_more `net_scope_with_only_cidrs_refuses_names`: 退行ではなく w/g14net の設計どおりの差。範囲が IP・CIDR だけだと、ネイティブは seccomp で UDP の socket
  そのものを拒む (`sock udp`) ので `udp bind loopback` が `os` の誤りになり、VM は宛先で照合するので `ok` のまま。試験は VM == ネイティブを要求していた (w/g14net が
  名前つきの範囲の試験だけ直し、IP だけの範囲の試験を見落とした)。UDP の行以外は同じと確かめ、ネイティブの UDP 行 (`udp bind loopback: os`・`udp bind any: denied`) を明示する形に直した。
  VM 側でも UDP の socket を拒んで揃える案もある (決めてほしい。VM の挙動を変える)。
- ui_parity: lock の E9022 (項 9 の E9071 の手前の状態)。この枝では扱わない。

## 8. cargo test (slow)

- 試験の入力の `wrapping_*` のうち溢れないと証明できる所が E4037 になって落ちていた (kir_lower2・kir_lower3 の多数、kir_lower の `t.count`)。`kir_*` の入力定数 (METHOD_SRC・KIR_AGG_SRC・REFS_FNS・
  KIR_COLL_FNS・KIR_LETGET_FNS・KIR_BORROW_FNS・KIR_OWNFOR_FNS) の該当行を `+` / `-` に書き換えた (検査器が示した所だけ。意味は同じで trap が付くだけ)。
- kir_lower `spawn_and_frame_new_carry_effect_notes`: 入力の `spawn_local(fn() -> u32 capture [] { t.work() })` が E2073 で関数値に直されて、閉包の枠の数の期待が崩れた。`t.work(n: u32)` にして閉包の形を保った。
- check_diag `recursion_through_a_fn_bounded_parameter_requires_a_stack_declaration`: 同じ理由 (E2073 の直しで閉包が `t.spin` になり E4010 が消える)。`t.spin(n: u8)` にして閉包の形を保った。
  **本物の穴 (直した)**: `fn t.spin() .. { t.gen(t.spin) }` (Fn 境界の引数に関数値を渡す再帰) は、閉包の節の辺しか呼び出しグラフに足していなかったので E4010 が出ずに受理されていた。
  `ksn fix` が E2073 で閉包を関数値にすると E4010 が消える (fmt_fix_diff の diag/E4010c)。関数値の型の効果の名前から関数を求める補助 `fn_item_name` (types.rs) で、閉包と同じに辺と候補へ足した。
  check_diag に関数値の試験を追加 (閉包の試験は元のまま)。unsound の見本にすると rephrase が `t.gen` から別の総称関数 (`t.rp_gen(f)`) へ f を転送する言い換えで E4010 を落とす (転送した Fn 境界の呼びは辺が付かない既存の弱さ)ので、見本にはしていない。
- unsound `task_threads_*_nonsend` (check_diag `unsound_programs_are_rejected`・fmt_fix_diff の E2074 の差): `std.task.spawn(t.work)` の関数値が E2074 の根にならず非 Send の局所が素通りしていた本物の穴。直した (types.rs `call_def`・tast_rules/borrows.rs `frame_send`)。
  関数値の型から関数名を取る所は効果の名前 (`` `t.work` ``) を使う shortcut (`fn_item_name`。Ty に関数名を持たせたら置き換える)。
- rephrase `rephrase_valid_stay_accepted`: linear_ok の `closure_call_effects_match` を直したあと、引数 `_x` が改名で E1020 の偽陽性になったので、引数を使う形にした。

## 9. E9071 (人の承認が要る。accept していない)

全部 proofA のコーパス書き換え (`wrapping_*` → `+` / `-`) による公開関数の KIR の hash の変化。006174be..a0483098 のコーパスの .ksn の差で、
消えた行は全部 `wrapping_` を含む (そうでない行の変更は無い)。`ksn lock --diff` で見た変更 (パッケージ: 関数):

- selfhost/parse: parse.tok.push_code_name
- selfhost/resolve: resolve.scope.find
- selfhost/borrow: borrow.cx.alive・borrow.cx.find_text・borrow.cx.tail_from
- selfhost/effects: effects.walk.key_of・effects.walk.reaches
- selfhost/emit: emit.util.dec・emit.util.digit_of・emit.util.lit_i128
- selfhost/fmt: fmt.def_range・fmt.def_text・fmt.is_end_line・fmt.is_kw_line・fmt.mechanical・fmt.name_of・fmt.scan_defs・fmt.sort_def_indices
- ui/kasane/event: ui.event.hit_test
- ui/kasane/tree: ui.tree.Tree.commit・ui.tree.Tree.find_key・ui.tree.Tree.parent_of
- ui/kasane/layout: ui.layout.Tree.layout_at
- ui/kasane (platform・render・text): ui.platform.text_of・ui.render.batch_glyphs・batch_rects・emit_glyph・emit_image・emit_rect・ui.text.pack_atlas

これらを依存する側 (selfhost/driver・fmt・lower・types・borrow・effects・resolve、ui/kasane の各部、examples/tutorial_ui・ui_demo) が E9071 で受ける。
承認は `ksn lock --accept <名前>@<token>` (token は `ksn lock --diff` が出す)。
