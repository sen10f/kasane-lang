# notes-s3-kverify (親が CHANGELOG へ移す)

## 段 3 の S3-7 (KIR の支配の検査、検算器の型と SSA の規則の 1 つ目)
新しい stage0/src/kverify/dom.rs が支配の木 (Cooper-Harvey-Kennedy、出入りの番号で O(1) の支配の問い) と check (入口から辿れるブロックで、使う値の定義がその使いを支配する。同じブロックなら前で定義) を持ち、kir::verify_module の最後から関数ごとに常に走らせる。verify_func は定義の有無しか見ていなかった。kverify/term.rs の閉路の支配も dom を使う形に寄せた (自前の dominators を除いた)。試験は dom.rs の単体 1 本と kir.rs の a_use_not_dominated_by_its_definition_is_rejected、既存の KIR 試験 2 本は定義順を支配に合う形に直した。docs/checker-rule-map.md と設計_信頼の変換.md 3.3 に記した。

## 試験の結果
kir_lower・kir_lower2・kir_lower3・kir_m4_lowering・kir_inline・kir_inline_depth・kverify_depth・const_xcheck・kir_map_kasane・kir_dep_types・kir_indirect_call と lib の kir 単体 75 本が通る。check_diag の stdlib_bodies_have_no_diagnostics (spec/stdlib/std/env.ksnl・net.ksnl の ksn fmt 差と 100 文字超え E0020/E0055) と bare_names_in_fn_bound_effect_arguments_are_rejected は失敗。支配の検査 (「支配しない」) は出ておらず、dev の状態に由来するとみられる (未確認)。

## S3-8
S3-8 の定義は計画・設計・decisions のどこにも見つからなかった。信頼の変換 3.3 の検算する規則の残りで次の自然な項目は「下ろしきり: 退避・Unsupported の命令が無い」だが、退避の一覧 (Lowered.unsupported) は KIR の文面の外にあり、入力を KIR の文面だけにする決定 (SOUND-9) と合わせて決める要るため、今回は実装しなかった。
