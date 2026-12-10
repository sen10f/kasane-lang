# w/s5f7: F7 の残り (kir_llvm の関数ごとの照合の初版)

## 何をなぜ

信頼の変換 5.2 (関数ごとの照合) を、決定 37 の絞り (未定義動作に関わる命令だけ) の最小形で入れた。IR の構文解析器は作らず、既存の `ir_check.rs` (出した IR の文面の行ごとの検査) に `per_function` を足し、`kir_llvm::emit_with_attrs` の `ir_check::check` の直後で呼ぶ。違反は E9042。

1. 呼び出しの規約: 同じモジュールの `define` を直接呼ぶ `call` は、引数の個数・型と戻り値の型が `define` と同じ。ABI の取り違えは未定義動作になるのに、`verify_module` を通る前の手書き文字列の IR では誰も見ていなかった。可変長 `...`・間接呼び出しは見ない。
2. 除算の予算: KIR の各関数が持つ `Op::Arith { Div | Rem }` の数を、その関数の define (`k.<key>`・`.d`・`.slow`・`.w`) の `sdiv`・`udiv`・`srem`・`urem` の数の上限にする。KIR に無い除算が IR に現れたら止める (5.3 の「除数が守られているか」と合わせ、除算の出どころを KIR に結びつける)。

文面 (E9042): `the emitted LLVM IR does not match the KIR function by function (a bug in ksn; please report it)`。

## 残り (この枝では未実施)

- シフト・変換・メモリの読み書きの KIR 命令との対応 (シフトは集成体の詰め替えでも使うので 1 対 1 でなく、型板の引き戻しが要る)。
- pure_region・mem_effects・depth_sccs を検算器の事実の表から引く (`kir_llvm.rs` の 856 行付近。検算器の事実の表の形が決まってから)。
- C ランタイムの公開関数の表と build.rs での照合、Kasane への移行、stdlib の intrinsic を公理の一覧に。
- 決定 37 の「全命令に広げるか」は差分の網の件数を見てから。

## 未検証

- cargo check (既定・`--no-default-features --bins`) と ir_check の単体試験・kir_native 系 1〜2 本だけ。フル検証 (`run_tests.py`・par_test fast) は未実施。偽陽性 (予算超過の誤検出) が examples・apps・ui・perf で 0 かは未確認。
- CHANGELOG・設計書は未更新 (取り込み側で)。
