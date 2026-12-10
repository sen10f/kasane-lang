# w/constlen: 長さが定数名の配列型を検査器で扱う

## 直し方
- `types.rs`: 整数リテラルで初期化した const (`const t.N: usize = 3usize`) の FQN → 値の表 `ITEM_CONSTS` (thread_local) を足し、`array_len` が定数名 (`cname`) を const パラメータの束縛 (`CONST_ARGS`) の次にここで引く。`Program::add_def_one` が const を足すとき `note_item_const` で更新する (整数リテラルでなければ前の値を消す)。
- 下ろしの `Lw::const_len` は `types::array_len` へ寄せた (定数の値の読み方は 1 か所)。
- `kir_lower_agg.rs`: (a) `Src::Array` の要素に `Option<P>` (`Ty::Opt`) を許す (`[Option<u32>; 3]` を集成体にできる)。(b) `tuple_e` が欄の値を `fat_to_array` で読み替える (局所の配列 `{ptr, len}` → 欄の `[T; N]`)。
- `kir_lower.rs` `ty_of`: 対象外の理由 (`conv_t_why`) を診断の末尾に付ける (フォールバックの理由が追える)。

## 境界の証明
- 添字の証明は `index_below` (範囲型の `i.get()` と配列の長さ) だけが長さを使う。`&[u8; t.N]` + `usize range 0..=3` が通るようになった (N=4)。範囲が足りなければ E4003。検算器は KIR の集成体の大きさを見るので一致 (`test --both` で確認)。E9072 の新しい道なし。
- リテラルの添字 (`a[1usize]`) は長さが分かっても従来どおり E4003 (リテラル長の配列でも同じ。この枝では変えない)。
- 検査器が長さを知ったので `let b: [u8; t.N] = [4u8; t.N]` は E2053 (冗長な注釈) になる。

## 整数リテラル以外で初期化した const
`const t.N: usize = t.K` / `= 2usize + 2usize`: 長さは従来どおり `None`。検査は通り、添字の Below は E4003、下ろしは「配列の長さはリテラルか整数リテラルの定数だけ段階 1 の対象外」で VM へ退避する (従来どおり)。

## 残り・注意
- 試験入力 `check_ok/arrays_patterns_ok.ksn` は `drop((.., pr, r))` を `drop((.., pr))` + `drop(r)` に分けた。タプルの欄に `Result` を入れると「Result のフィールドは段階 1 の対象外」(`field_ty`) で下ろせない (別の制限。この枝では直さない)。
- 配列を要素に持つタプルの分解 (`let (x, y) = tp` のあと `x[2]`) は「`[u32;3]` に +8 の usize のフィールドがない」で下ろしの検査に落ちる (未対応のまま)。
- `ITEM_CONSTS` は thread_local で、`Program` を作り直しても消えない (同じ FQN は上書き・非リテラルは削除)。LSP などで 1 スレッドに複数の `Program` が来ても、定義を足すたびに更新される。
- 試験: `stage0/tests/arr_const_len.rs` (検査・VM・ネイティブ debug/release、Below の証明と負例)。floor は skip 1 → 0、理由は空。
