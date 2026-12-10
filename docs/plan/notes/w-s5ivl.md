# w/s5ivl: TAST の判定と KIR の区間の突き合わせ (段 5 の終わりの条件)

## 何をなぜ

段 5 の終わりの条件「TAST の判定と KIR の区間の食い違いが全試験と fuzz で 0 件」を数える網を足した。判定・検算器の本体は変えていない (E9072 も新設していない)。

- `stage0/src/kir_term.rs` に隠しの計測 `KSN_IVL_STATS=1` (`ivl_stats_hidden`)。最終の KIR (kir_opt の後に文面から読み直したもの) の関数ごとに
  `IVL<TAB>ファイル<TAB>鍵<TAB>origin<TAB>never|may<TAB>kir_ok=,kir_bad=,tast=,why=` を stderr に出す。
  kir_ok/kir_bad は `kverify::arith::unproven` が証拠を読めた/読めなかった義務 (`+` `-` の溢れ・`/` `%` の除数・index.check・契約の pre/post)、
  tast は `arith_proof::prove` が示した `+` `-`・契約の呼び出しの節点数 (利用者の総称でない関数だけ。`wrapping_*` の節点は除く)。
  cli.rs を触らないため、呼び出しは既存の `stats_hidden` の先頭から出す。
- `tests/ivl_stats.py`: apps・examples・ui・selfhost・stage0/tests/data の全パッケージ、bench の参照解、`--fuzz N` (tools/fuzz/fuzz.py の生成器。そのまま `panics may` と、全部を `panics never` に替えて check が通ったもの) を数える。`--check` は食い違いがあれば 1。
  - (a) never の関数で kir_bad > 0 (前段が通したのに検算器が読めない。ネイティブでは E9072 の形)。
  - (b) tast > kir_ok (前段の過大な主張か、下ろしで消えた節点)。逆向き (KIR だけが示せた分) は「余り」として数えるだけで食い違いにしない (KIR が強いのは健全)。
- `tests/run_tests.py` に段を 1 つ足した (fuzz なし。fuzz は `--fuzz N` で別に回す)。

## 数えた結果 (release、a7fd7752 + この枝)

| 群 | 関数 | 検算が通った義務 | (a) | (b) | may の読めない義務 | 余り |
|---|---|---|---|---|---|---|
| apps | 1132 | 27 | 0 | 0 | 8 | 4 |
| examples | 2919 | 121 | 0 | 0 | 10 | 5 |
| ui | 1514 | 56 | 0 | 0 | 35 | 0 |
| selfhost | 2809 | 235 | 0 | 0 | 181 | 47 |
| stage0/tests/data | 1469 | 28 | 0 | 0 | 0 | 0 |
| bench 参照解 | 1932 | 24 | 0 | 0 | 8 | 3 |
| stdlib (鍵ごと 1 回) | 598 | 39 | 0 | 0 | 0 | 0 |

食い違い 0 件なので、直した所は無い (分類する対象が出なかった)。may の関数の読めない義務は前段が何も言っていない義務で、食い違いではない。

fuzz: --fuzz 30 --seed 1 (生成 30 本のうち check が通った 7 本分の may/never 版): 食い違い 0 件 ((a) 0・(b) 0)、検算が通った義務 1496 (std のインスタンスを含む)、余り 476。1 本の生成が遅いので N を大きくした回しは未実施。

## 未検証 / 残り

- 試験一式 (cargo test・run_tests.py) は回していない。`ivl_stats.py` を単体で回しただけ。
- 義務が少ない (前段が示す形は `i + 1`・`x - k`・契約に限られる) ので、0 件は「その形の数が小さい」ことにも依る。fuzz の生成器は算術の形が偏っているため、前段が示す形の網羅は arith_proof の試験 (stage0/tests/arith_proof.rs) 側に頼る。
- 節点の対応は関数ごとの数 (tast と kir_ok) で、節点ごとの 1 対 1 ではない。ある節点が kir_opt で消え、別の節点が余りで足りて数が合う、という取りこぼしはありうる。
- 総称関数のインスタンスと std の関数は tast を持たない (a だけで見る)。
- gen3 (fuzz3.py) の生成物は対象外。
