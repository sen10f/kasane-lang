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

(後の節に数を書く)
