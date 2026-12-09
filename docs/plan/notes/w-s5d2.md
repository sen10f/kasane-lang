写し済み (w/docs6)

# w/s5d2: 段 5 D2 の残り (P6・N1・N3 の適合試験と engine-matrix の生成)

## 何をなぜ

- 設計_意味の基準.md の 6 番 (P6・N1・N2・N3) のうち、適合試験が無かった P6 (String・enum の Err)・N1・N3 を `spec/conformance/` に足した (N2・P3・P4・P6 の u32・U1 は既存)。
  - `P6/unwrap_err_string.ksn`・`P6/unwrap_err_enum.ksn` (derive Debug のタプル形の列挙子 `Pair(7, true)`)。
  - `N1/str_debug.ksn` (str の Debug: タブ・CR・ESC・NUL・DEL・ゼロ幅空白。期待値は Rust の escape_debug)。
  - `N3/i64_to_f32.ksn` (2^56+2^32+1 を from_i64_nearest / from_u64_nearest に通す。f64 経由だと 2^56、1 回の丸めだと 2^56+2^33 = 0x5B800001。定数と実行時の両方、負の値も)。
- `tests/conformance.py` に `xfail = "理由"` 欄と `--json FILE` を足した。N1・N3 は設計で期待値を決めたが処理系が未修正 (下記) なので、両実行系とも合わないことを要求する。直って通ると XPASS で失敗にし、xfail を外す合図にする。
- `tests/engine_matrix.py` を新設。適合試験の結果 (`--results` か、無ければ conformance.py を走らせる) と 設計_意味の基準.md の規則の行から、`docs/engine-matrix.md` の `<!-- conformance:begin -->`〜`end` の節を `--write` で作り、`--check` で差を見る。

## 実測 (dev-fast の ksn、VM と `build --release`)

全 15 件が期待どおり (N1・N3 は xfail として両実行系で不一致を確認、他は ok)。VM とネイティブの差は出なかった。

## 見つけた食い違い (stage0 は直していない)

1. N1: VM・ネイティブとも str の Debug がタブ・CR・ESC・NUL・DEL・ゼロ幅空白 (U+200B) を素通し。設計どおり未修正。直すと xfail が XPASS になるので外す。
2. N3: VM・ネイティブとも f64 経由の二段の丸め (得た bits 0x5B800000、正は 0x5B800001)。定数 (畳み込み) と実行時で同じ。直すと XPASS。
3. 設計_意味の基準.md の P6 行「今との違い: String や enum の欄を持つ型の表示を下ろせない」は古い。VM・ネイティブとも String (`"boom"`)・derive Debug の列挙子 (`Pair(7, true)`) を正しく出す。P6 の「今との違い」を直す案: 「直した」へ。
4. 設計 (:60 の P6 は enum の名前つき欄の列挙子を想定していないが) 列挙子は名前つき欄を持てない (E0002) ので、試験はタプル形にした。
5. 手書きの engine-matrix.md の冒頭は「実測でなく、ソースと文書から起こした表」。新しい節だけが実測。

## 手書きの表との差

- 手書きの表は「機能 × 7 実行系 (木・VM・KIR・LLVM・wasm・バンドル・デバッガ)」で、要確認が多数。生成の節は「意味の基準の規則 × VM・LLVM」で軸が違う。置き換えず並べた (「## 意味の基準の適合試験 (生成)」を表と「補足」の間に追加)。
- 木走査・wasm・KIR (kir_exec)・バンドルの列は無い (承認 Q9 で適合試験は VM とネイティブだけ。木走査は取り除く予定)。KIR を足すなら `ksn kir --run` を conformance.py に足す必要がある (今は入口が無い)。
- 手書きの機能の行 (Drop・spawn・[scope] など) を適合試験で置き換えるのは残り: 行ごとに試験を足し、規則の番号と機能の対応表が要る (設計の V・D・T・U・P 行に試験が無いので、生成の節は「試験なし」が 23 行)。

## 各文書に書く文面 (取り込み側が写す)

- CHANGELOG (段 5 / D2): 「適合試験を P6 (String・列挙子の Err)・N1・N3 に広げ、`xfail` 欄 (期待値は決めたが処理系が未修正) と `--json` を足した。`tests/engine_matrix.py` が適合試験の結果から `docs/engine-matrix.md` の規則別の節を作る。N1 (str の Debug の逃がし)・N3 (f32 への二段の丸め) は両実行系とも未修正で xfail。」
- 設計_意味の基準.md の P6 の「今との違い」を「直した」に。N1・N3 の行末に「期待値は spec/conformance (xfail)」。
- docs/engine-matrix.md の冒頭 (実測でない) に「意味の基準の節だけは `tests/engine_matrix.py` が結果から作る」と 1 文 (今回は節の見出し以外の冒頭は変えていない)。
- 計画の表 (実装計画 D2): P6 の試験は済、N1・N3 は期待値のみ (処理系の修正待ち)、engine-matrix の生成は済 (規則別の節)。機能別の表の置き換えは残り。

## run_tests.py へのつなぎ

- 既に 9b で `tests/conformance.py` を呼んでいる (xfail は成功扱い、XPASS は失敗)。変更不要。
- 生成の節の鮮度は、9b の後に `python3 -I tests/engine_matrix.py --ksn <ksn> --check` を足す (conformance を 2 回走らせるのが重ければ、9b で `--json $TMP/r.json` を付け、`--results $TMP/r.json --check` を渡す)。例:
  `step('tests/engine_matrix.py --check', subprocess.run([sys.executable, '-I', .../engine_matrix.py, '--ksn', _ksn, '--check'], ...).returncode == 0, ...)`。
- 今回 run_tests.py は触っていない。

## 検証してほしい点

- `python3 -I tests/conformance.py --ksn <release の ksn>` が 15/15 (release ビルドでも N1・N3 が両方 xfail になるか)。
- `python3 -I tests/engine_matrix.py --ksn <ksn> --check` が一致 (docs の節は dev-fast の結果で書いた)。
- `ksn fmt` が conformance の .ksn を書き換えた分 (数値の `_` 区切り等) が `ksn fmt --check` で通ること。
