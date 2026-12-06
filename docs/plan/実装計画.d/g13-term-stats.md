# G13 の段 0 の基準線 (KSN_TERM_STATS)

2026-12-06。手順書 stage1bc-steps.md の 0T1〜0T3。設計_信頼の変換.md 2.13 の「未確認」に答えるための計測で、合否も lock も変えない。

- 判定の部品は `stage0/src/kir_term.rs` (`judge`)。2.13 の 7 つの規則を、単相化の後の KIR (`lower_user`。最適化の前) に当てる。輪は `kir_opt::recursive_keys`、制御の閉路は DFS の後ろ向きの辺で取り、数え上げの形 (頭の `p < e`、e はループの外、戻る辺はどれも p + 1) だけを認める。支配は見ない (段 2b で替える)。
- 隠しの `KSN_TERM_STATS=1` で `ksn check` が利用者の関数ごとに `TERM<TAB>ファイル<TAB>鍵<TAB>total|理由,..` を stderr に出す。試験は `check_diag.rs::term_stats_classifies_functions` と `kir_term` の単体の試験。
- 数えるのは `python3 tests/term_stats.py [--update]` (表は `tests/term_baseline.json`)。門ではない。

## 結果 (2026-12-06 の木)

| 群 | 関数 | total | may_diverge の理由 (関数ごとに種類ごと 1 回) |
|---|---|---|---|
| apps | 420 | 80 (19%) | extern 16、loop 136、recursion 8、via-extern 46、via-loop 236、via-loop-iter 12、via-recursion 40、via-wait 116、wait 49 |
| examples | 378 | 121 (32%) | extern 41、loop 79、loop-iter 1、recursion 17、via-extern 60、via-loop 109、via-recursion 25、via-wait 43、wait 49 |
| bench | 26 | 8 (31%) | extern 1、loop 9、recursion 1、via-extern 2、via-loop 4、wait 7 |

bench は Kasane の参照解 (`reference.ksnl`) のある課題だけ (basic の 11 課題には参照解が無い)。0F2 で FFI の課題 `ffi_tags` (依存 cmix を雛形ごと数える) を足して 16 課題になり、関数が 3 つ (extern 1・via-extern 2) 増えた。足す前は 23 関数・total 8 (35%) で、他の理由の数は変わらない。

## 2.13 の「未確認」への答え

1. **Map・Filter の閉包は単相化の後に直接の呼び出しになるか**: なる。examples/features の `core.iter.map(core.iter.filter(..), 閉包)` を使う main に `indirect` は出ず、閉包の本体 (`features.main#c111` など) は total と判定された。どの群にも `indirect` は 0 件。ただし Filter の next は条件に合うまで回す while なので、Filter を使う関数は `via-loop` になる。
2. **suspend の状態機械に閉路が残るか**: 答えが出ない。apps・examples・bench の参照解に利用者の suspend の関数が無く、`suspend` は 0 件だった。段 2b で前段の判定にするときに、suspend を使う試験の入力 (stage0/tests/data) で測り直す。今の規則 6 (suspend はすべて may_diverge) のまま進める。
3. **標準の反復子の内訳**: `loop-iter` (ループの中に `.next` の呼び出しがある) は examples の 1 件 (利用者の `features.Upto.next`) と apps の `via-loop-iter` 12 件だけだった。標準の反復子 (Chars など) で回す for は、下ろしで next が直接の命令列になり `.next` の呼び出しが残らないので、`loop-iter` ではなく `loop` に数えられる。内訳を取るには下ろしの側で for の出どころを印にする必要があり、段 5 の公理の表の判断 (8 章の 47) のときに足す。

## 2.13 の「今の状態」との違い

無い。range と配列・スライスの for は total (試験の入力と手元の見本で確かめた)、while・再帰・extern・待つ io は may_diverge になり、2.13 の記述どおりだった。total の割合が低いのは主に `via-loop` (呼び先の while) と `via-wait` (端末やファイルへの書き込み) で、規則のとおりの fail-closed の結果である。
