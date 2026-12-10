# w/s5cgen: const パラメータを持つ関数の単相化 (段 5 の `t.fill[const M]`)

## 何をなぜ

`fn t.fill[const M: usize](x: u8) -> [u8; M]` のような const パラメータ付きの関数を、KIR の下ろしで単相化して VM・LLVM に下ろす。
従来は `mono_targs` が「`t.fill` は const のパラメータ (M) を持つので、単相化は対象外」で退避していた。

- `kir_lower_mono.rs`: const を単相の束縛に入れる (`Src::Const("2")`)。値は `::<2>` の整数リテラル、または引数・結果の型の `[T; M]` の長さ (`unify_const`) から決める。決まらなければ「const パラメータ M が決まらない」で退避。インスタンスの鍵にも入れる (`t.fill<2>`)。インスタンスの本体は `types::ConstScope` の間だけ下ろす。
- `types.rs`: `array_len` が const 名 (`cname`) を `ConstScope` の束縛で引く (スレッドローカル。入れ子可)。インスタンスの戻り値・引数の型 (`from_v`) と `[x; M]` (`array_rep`)、`&[T; M]` の長さ (`ref_array_len`) がこれで決まる。
- `kir_lower.rs`: `call_def` で呼び先の型を読む間も `ConstScope`。配列を返す関数の本体の値 (`{ptr, len}`、領域は関数のフレーム) を `fat_to_array` で戻る前に値へ読む (配列の戻り値は const に関係なく従来「本体の値の型が戻り値の型と合わない」で退避していた)。
- `kir_lower_array.rs`: `let a = t.f()` (呼び出しの結果が配列の集成体) も欄の読みと同じく局所の配列 (`{ptr, len}`) にする (`array_to_fat` の対象に `Call`/`MCall`)。

## 試験

- 足した: `stage0/tests/kir_native_gaps5.rs` の `native_g5_const_param_fill` (VM と LLVM の一致、release が退避しない)。動作確認済み (dev-fast ではなく release、1 本)。
- `tests/engine_compare.py --groups check_ok --legs release`: mismatch 0、`arrays_patterns_ok.ksn` の退避の理由が const から別の理由に変わった (下記)。

## 残り (未検証・未対応)

- `tests/vm_fallback_floor.json` の理由 (「t.fill は const のパラメータ (M) を持つので…」) は、今は出ない。`arrays_patterns_ok.ksn` は次の理由で退避する: 「型 (Array(..), .. , t.Pair<u32, u8>, Result<u32, u8>) は段階 1 の対象外」(`core.mem.drop((a, b, c, d, e, f, pr, r))` の、配列を含むタプル。const とは無関係)。floor の書き換えは w/s5m56 (退避の理由) と衝突するので触っていない。取り込み側で理由を差し替える。
- const の値は `::<N>` の整数リテラルか、引数・結果の型が `[T; N]` と長さが分かる場合だけ。`let g: [u8; 4] = t.fill(5u8)` (注釈だけから) は型表の `Src::Array` が長さを持たないので「決まらない」で退避する。const 名 (`::<t.N>`) の実引数は検査器が E1102 にするので扱わない。
- const のパラメータを式の中で値として使う形 (`while i < M`) は検査器が E1101 (unresolved name) で拒むので対象外。
- `&[u8; M]` を引数に取る総称の関数は `ref_array_len` で長さを読むが、そのような呼び出しを下ろす試験は足していない (非総称の `&[u8; 2]` の引数は `kir_lower_coll.rs:2681` の expect で panic する既存の問題を確認: `let f = t.fill(..); t.sum(&f)`。未調査)。
- 型の const 実引数 (`Buf<u8, 16>` 型の単相化) は触っていない。
- 決定 `docs/decisions/README.md` 87 行 (「t.fill[const M] は木走査の削除と同時に外す」) は、先に外した形になる。CHANGELOG・設計書・known-limitations・engine-matrix・d3-unsupported.md の 190 行は未更新 (取り込み側)。
