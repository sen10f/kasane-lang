# w-ovf: 外部レビュー指摘 42 (`panics never` を通すための wrapping 逃げ)

利用者の決定 (2026-12-12): 「溢れを証明させる」。

## 監査の出どころと数え直し

- 旧監査: `docs/wrapping-audit.md` / `.tsv` (決定 29 の前、`wrapping_*` 1029 件・(c) 無防備 497 件)。文面照合のスクリプトは残っておらず、tsv だけがある。(c) は上限値。
- 決定 29 で `wrapping_*` は `core.num.Wrapping<T>` の式に機械的に直された (E2093 の `ksn fix`)。つまり (c) 497 件は意味を変えず Wrapping に化けただけで、黙って回り込む点は残っていた。
- 数え直しの道具: `tests/wrapping_audit.py count` (関数単位。`core.num.Wrapping` を含む行を 1 件)。意図 (a) は、パス・関数名が hash/rng/crc/adler/fnv 等、または本体の Wrapping 行に `<< >> ^ rotate_*`・単項 `-` がある関数。残りを候補とする。
- `tests/wrapping_audit.py rewrite --ksn K`: 候補の関数ごと Wrapping を外して素の算術にし (`.new()` 除去・`.get()` 除去・型 `Wrapping<T>` → `T`)、`ksn fmt` + `ksn check` で E4004 (証明できない)・型の誤りが出た関数だけ元に戻す。つまり「戻せる (b)」は検査器の証明が決める。`rewrite-std` は spec/stdlib 用 (実行体に埋め込みなので build を挟む)。

## 設計

1. `panics never` の関数で素の `+ - *` が使えるのは、既存の証明 (E4004: 条件の支配・範囲型・契約) で溢れないと示せる所だけ。新しい証明は足さない (既存のまま)。
2. 示せない所は `checked_*` (失敗を値で返す。E4004 の診断は戻り値の型で 1 つの直しを示す: 決定 17) か、回り込みが意図なら Wrapping を明示。
3. 診断と fix:
   - E2093 (`wrapping_add` など): 文面を「溢れが誤りなら素の演算子 (範囲の証明) か `checked_*`、ハッシュ・乱数・チェックサムのときだけ Wrapping」に変更。
   - `ksn fix` の E2093: 機械的な Wrapping への書き換えは、意図と読める所 (行に `wrapping_mul`/`_shl`/`_shr`/`_neg`、パス・囲む関数名が hash/rng 等) だけにする。`wrapping_add`/`wrapping_sub` だけの所は直しを出さない。`saturating_*` は意図が明示なので従来どおり。
   - E4004 の文面: Wrapping は「意図のとき」と明記し、範囲を示せるなら素の演算子でよいと添える。explain の E2093 も同じ。
4. 書き方は 1 通り: 回り込みは Wrapping<T> の 1 通り (wrapping_* は E2093)。素の算術に戻すのは、意味を「溢れは panic」(または証明で溢れない) に一本化する方向で、1 通りの原則と整合する。

## 仕分け (前 → 後)


数え方は `tests/wrapping_audit.py count` (`core.num.Wrapping` を含む行 = 1 件)。旧監査の 497 件 (c) は決定 29 で全部 Wrapping に直されたので、今の対応は「Wrapping 全 1268 件のうち意図 (a) でないもの 1028」。

| 場所 | 前: 全 | 前: a 意図 | 前: 候補 | 後: 全 | 後: 候補 (c) | 戻した (b) |
|---|---|---|---|---|---|---|
| spec/stdlib | 392 | 193 | 199 | 392 | 199 | 0 |
| selfhost | 486 | 1 | 485 | 329 | 328 | 157 |
| apps | 68 | 8 | 60 | 67 | 59 | 1 |
| ui | 56 | 2 | 54 | 46 | 44 | 10 |
| examples | 141 | 24 | 117 | 124 | 100 | 17 |
| bench | 88 | 0 | 88 | 57 | 57 | 31 |
| perf | 36 | 12 | 24 | 21 | 9 | 15 |
| docs/tutorial | 1 | 0 | 1 | 1 | 1 | 0 |
| 合計 | 1268 | 240 | 1028 | 1037 | 797 | 231 |

- (a) 240: そのまま (ハッシュ・乱数・シフトの関数。utf-8 の組み立てなど)。
- (b) 231: 素の算術に戻した (corpus 200 + bench 31)。条件は (1) `ksn fmt` + `ksn check` が通る (panics never は E4004 の証明、panics may は溢れが panic)、(2) 元から下ろせた関数が `ksn kir <FQN>` (KIR の検算器 kverify) でも通る、(3) bench は `verify_reference.py` が通る。
  - 注意: 検査器 (TAST) の証明が通っても KIR の検算器が K12 で拒む形がある (例: `char` の比較で守った `c.to_u32() - '0'.to_u32()` は E9040 で VM に下ろせない)。そこで (2) を足した。TAST の証明と KIR の検算器の食い違いは別件 (下の残り)。
- (c) 797: 戻せなかった。範囲を検査器が示せない (`len - 1`・ハンドル +1 の `get_val(..) - 1`・`pos + n` など)。一覧は `docs/plan/notes/w-ovf-left.tsv` (corpus 500 件 / 201 関数)。stdlib 199 件は Vec/String の長さ・容量計算で、不変条件 (長さは実メモリ以下) が検査器に見えないため。関数単位で、1 件でも示せない所があると関数全体が残る (上限値)。
- checked_* への書き換え (c → c'): 未実施。戻り値の型 (Result/Option) の設計と呼び出し側の伝播が要り、selfhost の公開関数 (E9071) を広く動かす。tsv を元に次の枝で。

## 診断・fix の変更

- E2093 の文面 (types.rs `removed_int_method`) と explain: `wrapping_*` を勧める文面から、素の演算子 (範囲の証明) / `checked_*` を先に勧め、意図のときだけ Wrapping を書く形に。`saturating_*` は変えない。
- `ksn fix` (fixes.rs `wrapping_fix`): 意図が読めない `wrapping_add`/`wrapping_sub` には直しを出さない (行に `wrapping_mul/shl/shr/neg`、またはパス・囲む関数名が hash/rng/crc 等のときだけ従来の Wrapping への書き換え)。試験 `ksn_fix_leaves_plain_wrapping_add_for_a_human_decision` (wrapping_types.rs) を追加。tools/fuzz の wrapconv.py は触っていない (生成器の正規化は mul を含む形が主)。
- E4004 の文面 (check.rs): 範囲を示せれば素の演算子でよいこと、Wrapping は意図 (ハッシュ・乱数・チェックサム) のときだけ、を添えた。

## 規則の表 (spec/rules/*.toml)

変更なし。

## E9071 / lock への影響

公開関数の KIR hash が変わった結果、lock の受け入れ (`ksn lock --accept`) が要るパッケージ (`ksn check` が E9022/E9071 を出す): `selfhost/driver` (依存 borrow・emit・lower の公開関数が変わった。`borrow.walk.captures` など)、`examples/ui_demo` (依存 ui)。他のパッケージ (apps・ui・examples・perf の自分自身) は check が通る。kasane.lock は書き換えていない。標準ライブラリは変更なし (stdlib_kir_pins は変わらない)。

## 検証

- cargo check (`--release`・`--release --no-default-features --bins`・`-p ksn-verify`) OK。試験: wrapping_types・check_diag・fmt_fix OK。`spec/tools/check_all.py` OK。`engine_compare.py --floor ... --ref-ksn` (全群) mismatches 0。bench の `verify_reference.py` (通常・--large) 全通過。
- selfhost/emit の compare.py は、基準の ksn との比較をしていないので参考 (「unsupported type in KIR」は元からの制限)。

- `par_test --tier full --profile dev-fast --jobs 4` (コミット 74cc9a3a): 2503 passed、2 failed。失敗は `ksn fix` の仕様変更に伴う試験の期待 2 本 (arith_proof `fix_rewrites_only_proven_wrapping`、ksnr_translate `basic_translates_checks_and_runs` の入力 basic.ksnr の fib の `wrapping_add`) で、期待と入力を直して 2 本とも通した (全体の再実行はしていない)。
- `tests/native_ratio.py`: examples 17/19 (下限 18) は `examples/ui_demo` の lock (E9022、ui の公開関数の hash 変更) が原因で、lock の受け入れ後に戻る見込み。
- selfhost/lower の compare.py・emit の compare.py は負荷で時間切れ/参考のみ (上記)。

## 残り

1. (c) の checked_* 化 (tsv の 201 関数。特に selfhost/lower の `get_val(..) - 1` は `Option<Handle>` 化が筋)。
2. TAST の証明が通って KIR の検算器 K12 が拒む形 (char 比較の守り) の食い違いの調査。
3. 入れ子の関数 (impl 内) と stdlib の戻し。
4. E9071 のパッケージの lock 受け入れ (利用者)。
