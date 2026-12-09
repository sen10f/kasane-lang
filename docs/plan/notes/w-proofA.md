写し済み (w/docs6)

# w/proofA の取り込みメモ (証明の段 A: A0・A-1・A-2)

取り込み側が CHANGELOG・設計書・stage3-audit に写すための材料。この枝では文書本体 (CHANGELOG・設計・stage3-audit) を最後の整理で書き直していない。ただし 1 回目のコミットで書いた分 (CHANGELOG の「証明の段 A」項、stage3-audit の 1 行、arith-range-proof.md の「段 A の実施」節) が入っているので、下の「反証レビュー後の訂正」に合わせて直すこと。

## 何をなぜ

- 算術の範囲の証明 (`arith_proof::ENABLED`) を true に戻した。切っていた理由を解いた:
  - AR1 (else が抜ける if の then で変えた変数に条件の事実が残る): then の中で変えた名前の事実を捨てる。
  - AR2 (受け手の型を見ない `len`/`is_empty`): `v.len()` を項にする形を取り下げ (呼ぶたびに値が変わりうる)。
  - AR4 (証明した `+`/`-` を KIR が下ろせない): 前段が示した `+`/`-` を `Trap` のまま下ろし、検算器 `stage0/src/kverify/arith.rs` (規則 K12) が支配する分岐の辺の条件から溢れないことを SSA の値で確かめ直す。
- 前段 (TAST の文字列の事実) は受理の絞り込み、受理の根拠は検算器。前段が示して検算器が追えない形は、前段が事実を作らないように絞る (番地を取った名前・閉包が触る名前・`uses [suspend]` の関数)。それでも食い違えば E9072 (処理系の不具合、致命) で止める。
- 証明できる `wrapping_add(c)`/`wrapping_sub(k)` は E4037 (`PROVEN_WRAPPING_IS_ERROR = true`)。`ksn fix` が `+`/`-` に直す (後ろに `.m()` が続く形は括弧で包み、他の直しと同じ回には当てない)。コーパス・標準ライブラリ・perf・bench の参照解・試験の入力を書き換えた。

## 反証レビュー後の訂正 (2 回目のコミット)

1. K12 の穴 2 つを塞いだ。
   - bool のブロック引数の合流で、戻り辺が運ぶ事実のうち「合流先の中や、合流先に支配される閉路で定義された値」の事実が残っていた (反例は `arith.rs` の単体試験 `facts_about_values_defined_inside_the_loop_do_not_survive_the_back_edge`)。事実に現れる値は、定数か、定義が合流先を真に支配するものだけを残す。
   - 整数の定数の範囲を見ていなかった (`const.u8 300`・`const.u8 -5` を受けていた)。verify が `in_range` を課し (u128 はビットパターンなので除く)、`arith.rs` も範囲外の定数を事実に使わない。
2. check でも K12 の不一致を致命にした (E9072)。W9040 の退避ではない。`ksn run` の VM 退避 (`kir_lower` の下ろし失敗) は従来どおり退避で、`--release` は E9040。
3. 前段が K12 の追えない形で事実を作らないよう絞った (閉包が触る名前・`uses [suspend]` の関数)。試験 `arith_proof.rs::names_touched_by_a_closure_make_no_facts`・`suspending_functions_make_no_facts`。E4037 も前段の事実だけで出るので、絞れば出ない。
4. cert.rs の G4 の文言を台帳 (G4 の strength.now = 構文) を超えない形に直した。「上の panic の点の数がそのまま示せない点」は誤りだった (その数は panics may の関数の点。panics never で示せない点は拒まれるので 0)。
5. 標準ライブラリに証明できる `wrapping_*` が約 40 箇所あり、`stdlib_bodies_have_no_diagnostics` (slow tier の check_diag) で見つかった。`+`/`-` に書き換えた (alloc・core・std)。標準ライブラリの hash が変わる。

## 各文書に書くべきこと

- CHANGELOG (信頼の変換 段 3 の頭): 上の「何をなぜ」と訂正。E4037・E9072 の新設、`spec/rules` の変更 (proof.toml の P3 を欠番にして取り下げ、kverify.toml に K12)、標準ライブラリ・コーパスの書き換え。
- ruleset の hash と標準ライブラリの hash が変わるので、依存を持つ `kasane.lock` は取り込み側で `ksn lock --upgrade` (accept はしない)。ui_parity・bench の ffi 系などが E9048 で落ちるのはこのため。
- stage3-audit.md の「証明: 段 A0・A-1・A-2」の行: 「一部」。済は A0 (置き場の決定)・A-1 (K12)・A-2 の `+`/`-`。残りは添字 (E4003)・`v.len() - 1`・`* / %`・単項 `-` の証明、fuzz の判定・bench の取り直し・check 時間の上限 (決定 15) の確定、前段と検算器の食い違いの TAST 位置への引き戻し。
- 設計_証明の導入.md: 2.1 の「置き場の決め方」を「検算器の KIR 側に証拠を置く、前段は絞り込み」に。AR2 は項の取り下げで閉じた。E4 の (i)(ii) のうち `len` の同一性は未。A-2 の終わりの条件の `PROVEN_WRAPPING_IS_ERROR` 項は済。
- 設計_KIR.md: 1 回目で 31・133-134 行を直した (`Trap` の `+`/`-` だけは panics never にも残る)。
- 設計_信頼の変換.md 587 行 (と周辺): 「`+ - *` を構文で一律に拒む」という古い記述が残っている。今は証拠のある `+`/`-` が通る (G4 は台帳の「構文」のまま)。取り込み側で直す。
- docs/checker-rule-map.md・チートシート日英・explain (E4004・E4037・E9072): この枝で更新済み。

## 残り・未確認

- `attr_diff.py --fast` は未実行 (test-hooks 付きのビルドが別に要る)。
- 設計 2.3 の「示せたのに証拠を作れなければ内部エラー」は check で E9072 にした。VM の `ksn run` は退避のまま。
- 範囲外の定数を verify が拒むようにしたので、u64 の大きな定数をビット列 (負) で持つ下ろしがあれば壊れる。fast tier では出なかった。
