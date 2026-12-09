# w/s6contract: 関数の前後条件 `pre` / `post` (C5・設計_証明の導入 2.4〜2.6・段 6)

枝 `w/s6contract` (起点 `w/s6range` の 7f15e8c5)。CHANGELOG・設計書は未更新 (このメモを取り込み側が写す)。利用者が「設計どおり入れる」と決めたもの。

## 結論 (先に)

- **字面・規則・実行時の意味・lock・.ksnr・fmt・LSP・doc・explain は入れた。**
- **静的に示す側 (証明器・検算器 K12 の証拠 E5・E6) は入れていない。** `panics never` の呼ぶ側の `pre` と `panics never` の関数の `post` は「示す義務」だが、検算器が KIR だけから確かめ直せる証明を今は作れないので、**示せない扱い (fail-closed) で E4040・E4041・E4042 にした**。前段だけが信じる事実は作っていないので、E9072 (前段は示せたが K12 が示せない) を新しく出す道は無い。`pre` を本体の事実として使う道 (E6) も入れていない (使わないので健全性に関わらない)。
- 理由と、入れるときの案は「証明器・検算器との関係」。

## 字面と規則

```
fn t.step(x: u32, n: u32, v: &[u8]) -> u32 uses [] panics may pub
  pre x < n - 1
  pre v.len() >= 1
  post x < result
    x + 1u32
end t.step
```

- ヘッダの直後の継続行 (字下げちょうど 2 桁)。`pre` が先、`post` が後。1 行 1 項 (`&&` で書いても `ksn fmt` が 1 行 1 項に割る)。`sig_fn` (`.sig`) も継続行を持てる (文法)。`lock` のヘッダの文字列は継続行まで含める。
- 書けるのは `pub` で総称でない関数だけ (E0075)。`uses` / `panics` を省いた関数は従来どおり E4020 (契約は効果を明記した関数で意味を持つ)。
- 項は比較 1 つ: `<` `<=` `>` `>=` `==` `!=`。片辺は原子 (引数の名前・`&T` の引数の `x.len()`・`result` (post だけ)) ± 接尾辞なしの整数定数、もう片辺は原子 ± 定数か定数。原子の引数は 64 ビット以下の整数。外れた式 (呼び出し・`*`・`||`・128 ビット・所有の引数の `len()`・接尾辞つきの定数・`result.len()`) は **E0074 (書けない形)**。
- 正規形 (`ksn fmt`): 定数は右、原子どうしは `>`・`>=` を `<`・`<=` に向きをそろえる、`a + 1 < b` は `a < b - 1` に寄せる、`==`・`!=` の原子どうしは名前順、`&&` は 1 行 1 項、`pre` を `post` の前に並べる。
- 1 つの値の定数の範囲 (`pre x < 100`・`post result >= 1`) は **E0076** で範囲型を案内する (2.5)。`x != 0` と `v.len() >= 1` は範囲ではないので書ける。
- 新しい符号: E0074 (書けない形)・E0075 (置き場: `pub` でない・総称・`post` の後の `pre`)・E0076 (定数の範囲)・E4040 (`panics never` の呼ぶ側が `pre` を示せない)・E4041 (`panics never` の関数の `post` を示せない)・E4042 (`pre` を持つ `panics never` の関数を関数値にした)。いずれも `explain.rs` に日英の文面。

## 実行時の意味 (debug と release で同じ)

述語を字面から作る関数 `<名>__pre` / `<名>__post` にする (`contract_fns.rs`。値は `i128.from_<型>` で広げて数学上の整数で比べ、`wrapping_add/sub` で定数を足す。述語自体は `panics never`)。

- **`panics may` の関数**: 入口で `pre`、出口で `post` を確かめる。`post` があるときは元の本体を `<名>__body` に移し、本体を「`pre` の確かめ → `__body` の呼び出し → `post` の確かめ → 結果」に差し替える (`return`・`?` を含むあらゆる出口を通すため)。`pre` だけなら本体の先頭に確かめを足す。関数値・dyn を通した呼び出しでも守られる。違反は `pre violated in t.f: x < n - 1 && v.len() >= 1` / `post violated in ..` の panic (終了コード 101)。
- **`panics never` の関数の `pre`**: 本体は panic できないので確かめを足さない。呼ぶ側の `panics may` の関数が、呼ぶ直前に述語を呼んで確かめる (`kir_lower.rs::call_def`。VM・ネイティブとも下ろしが同じ)。呼ぶ側の効果は「panic しうる」と数える (`effects_exact.rs`。でないと E4025)。
- 木走査のインタプリタ (`--engine=tree`・バンドルへの退避) は、`panics may` の関数では述語が普通の関数なので同じに確かめるが、`panics never` の呼び先の `pre` の確かめは KIR の下ろしにあるので木走査では確かめない (廃止予定の実行系。`docs/engine-matrix.md` に 1 行足す案)。

## 証明器 (arith_proof.rs)・検算器 (kverify/、K12) との関係

- 設計は `panics never` の呼ぶ側に静的な義務を課し、本体は `pre` を事実として使い、`post` を示す義務を負う。証拠は E5 (呼ぶ前に `pre` が E1〜E4 で示せる)・E6 (入口で `pre` を事実として使う)。
- **この枝は入れていない**: 今の前段 (`arith_proof.rs`) の事実は `lt: {x}` (「`x < 何か` が支配している」という名前の集合) と定数の下限だけで、`i < n` のような**関係**を持たない。呼び出しの `pre x < n` を示すには、名前の関係の事実を前段に足し、同じ事実を検算器が支配する分岐の辺から SSA の値で確かめ直す (K12 を `Call` まで広げる) 必要がある。さらに KIR の関数に `pre`/`post` を写す (文面の print → parse → verify の道に載せる) 必要がある。検算器だけを広げても前段だけを広げても、片方が示して片方が拒む (E9072 を新しく出す) 形になるので、**両方を同じ枝で入れるまで、示す側は fail-closed にした**。
- 入れる案 (次の枝): (1) `arith_proof::Facts` に `rel: HashSet<(String, String)>` (`a < b` の局所の名前の対) を足す。呼び出しでは callee の `pre` の各項を引数の式で置き換えた形が、局所の名前・リテラルどうしの `<`・`<=`・`!=`・定数の比較で、`rel`・`ge` の事実から言えるときだけ示せる。示せない形は E4040 のまま。(2) KIR の `Func` に `pre: Vec<(Cc, Term, Term)>` を持たせ、`kir.rs` の print / parse に載せる。(3) `kverify/arith.rs` に `Call` の確かめを足す (callee の `pre` の項を引数の SSA の値で置き換え、`Cmp` の支配する分岐の辺と callee の入口の事実から言えるか)。(4) E4040 を「示せる形だけ通す」に狭める。E5 の事実は (3) の確かめと同じ規則から作る。
- `post` を `panics never` の関数で示すのも同じ道 (return の値の SSA の事実から `result` の比較を示す)。今は E4041。
- `len()` を含む項は検算器が `v.len()` を項にしない (AR2) ので、静的には示せない (呼ぶ側が `panics may` の実行時の確かめだけ)。E5 に入れるときも `len()` は外す。
- `pre` を本体が事実として使う (E6) と、`+` `-` の溢れの証明 (`i < n` の `i + 1`) が `pre i < n` で通るようになる。今は使わない (使うと K12 が入口の事実を知る必要がある)。

## lock

- 関数の署名にヘッダの継続行 (`  pre ..` / `  post ..` の正規形) が入る。lock の鍵・版は変えない (署名の文字列が複数行になるだけ。型の定義が複数行なのと同じで、既存の lock の読み書きは通る。契約の無い関数の署名は 1 バイトも変わらない)。lock の版は上げない (3.5 の表に鍵を足さない。署名の文字列の中身の拡張) ので移行の試験は不要。契約を載せた lock を読み書きする end-to-end の試験は `lock_v2.rs::contract_changes_are_gated_by_direction`。
- `lockapi.rs` に `contract_change` を `effect_change` の隣に足した。比べるのは正規形の項どうしの含意だけ (左辺と右辺の原子が同じで、上限か下限の境界の定数の大小。`<` は k-1、`>` は k+1 に直す)。含意と言い切れない項は含意しない側に倒す。
  - `pre` に含意されない新しい項がある (強まった) か、`post` の古い項に含意されない (弱まった・消えた) → **E9060 (トークンの門)**。
  - 上のどちらでもなく契約が変わった (`pre` が緩んだ・`post` が強まった) → **E9062 (知らせて止める。名前で承認)**。
  - 契約があるときの効果の比べはヘッダの 1 行目だけで行い、契約の変化で効果の広がりを見落とさない。
- 範囲型の範囲の変化 (`range 0..=100` → `0..=50`・`0..=200`) は、向きが使われ方 (引数なら狭まり、戻り値なら広がりが呼ぶ側の前提を壊す) で決まるので、安全側に **E9060** に変えた (今までは E9061)。範囲をなくす・基の型を変えるのは従来どおり E9061。
- 関数の定義の `fn` 以外 (型・トレイト) の複数行の署名には契約の行が無いので `contract_change` は関数だけ。

## .ksnr

Rust に対応が無いので、範囲型と同じく属性: `#[pre(x < n)]`・`#[post(x < result)]` (1 属性 1 式。`&&` は 1 行 1 項に割る)。書ける式は contract.rs の形だけ (Rust の式 `x < n - 1`・`v.len() >= 1`・接尾辞なしの整数)。それ以外は E0070。逆変換は継続行を属性に出し、順変換は属性をヘッダの継続行にする (`ksnr.rs::contract_text` で式を作り、`contract::terms_of` で正規形にする)。`rustc` はこの属性を知らないので、`.ksnr` は Rust としては通らない (`#[linear]`・`#[range]` と同じ)。spec の例は `spec/examples/ok/app/contract.ksn(r)`。

## 他に直したもの

- `spec/grammar.ebnf`: `contract_line = INDENT , ( "pre" | "post" ) , expr , NL`。`fn_def` と `sig_fn` が継続行を持つ。`pre`/`post` は予約語にしない (文法の字面照合は文字列で、変数の名前の `pre`・`post` は従来どおり)。
- `lint.rs`・`spec/tools/ksnlint.py`: 継続行 (字下げ 2 桁) を本体の字下げの検査から外す。
- `fmt.rs::canon_contracts`: 正規形。`lsp.rs`: hover はヘッダの下に継続行。`doc.rs`: 「前提 (pre)」「保証 (post)」(効果の `contract_tags` と名前を分けた)。
- `docs/checker-rule-map.md` に規則 P (`contract_call.rs`) の行。

## 決めたこと (設計に照らして最小の形を選んだもの)

1. **述語は処理系が足す関数** (`distinct_fns` と同じ「行 0 の定義」)。型検査・単相化・VM・LLVM・木走査を新しく書かずに済む。契約の式は独自の小さな型 (`contract::Term`) で持ち、検査 (`E0074`) は構文だけで決める (式を TAST で型付けしない)。
2. **定数は接尾辞なし** (数学上の整数)。述語は `i128.from_<型>` で広げて比べ、型ごとの接尾辞の整合の検査を持たない。128 ビットの引数は原子にできない (E0074)。
3. **`len()` は `&T` の引数だけ** (`&mut` と所有は不可。述語に渡しても借用・移動を起こさない)。`result.len()` は未対応 (戻り値を述語に参照で渡す道が要る)。
4. **`panics may` の関数の `pre` は入口で確かめる** (設計は「呼ぶ側が呼ぶ直前」だが、`may` の呼び先は関数値・dyn でも守る必要があり、入口なら 1 か所で全部守れる。観測できる違いは panic の位置だけ。`panics never` の呼び先の `pre` は設計どおり呼ぶ側が確かめる)。
5. **`panics never` の関数の `pre` を関数値にするのは E4042**。呼ぶ側が見えず、確かめも静的な義務も効かなくなる。
6. **lock の版は上げない・鍵を足さない**。署名の文字列の拡張で済み、契約のない既存の lock は変わらない。
7. **範囲の変化を E9060 に**: 向きの判定は引数と戻り値で逆なので、決められない側 = 安全側 = 門。
8. `ksn fix` が E4003 などから「この `pre` を足せば示せる」を案として示す件は**入れていない**: 今は `pre` を示す側が無い (添字の証明も無いので E4003 の案が成り立たない)。示す側を入れるときに一緒に入れる。

## 入れていないもの・残り

- 示す側 (上の「入れる案」の (1)〜(4))。E5・E6・`panics never` の `post`。
- `ksn fix` の「この `pre` を足せば示せる」の案。
- `result.len()`・総称の関数の契約・`type_def` の `invariant` (設計 2.4 は C5 と一緒に決めるとした。この枝は入れない)・`impl` の関数の `pub` でないメソッド。
- `panics never` の呼び先の `pre` の確かめは KIR の下ろしだけ (木走査の `--engine=tree` では確かめない)。
- 実行時の確かめを外す最適化 (段 B の後に限る)。
- 標準ライブラリの `.sig` に契約は書いていない (文法は受ける。`stdcache.rs` は契約を直列化しない: 標準ライブラリに契約を足すときに足す)。
- 契約の違反の panic の文言を `core.panic` の型付きの形にする案 (今は文字列)。

## 各文書の文面 (日英)

### spec/language.md (3.1 の範囲型の小節の続き。日本語)

> **前後条件。** 公開 (`pub`) で総称でない関数のヘッダの直後に、字下げ 2 桁の継続行で `pre` / `post` を 1 行 1 項で書ける (`pre` が先)。項は比較 (`<` `<=` `>` `>=` `==` `!=`) 1 つで、引数の名前・`&T` の引数の `x.len()`・`result` (`post` だけ)・接尾辞のない整数定数の線形式 (`x`・`x + 1`・`n - 2`・`3`) を使う。外れた式は E0074、1 つの値の定数の範囲 (`pre x < 100`) は E0076 で範囲型を案内する。正規形は `ksn fmt` が決める (定数は右、`>`・`>=` は `<`・`<=` に向きをそろえる)。意味は debug と release で同じ: `panics may` の関数は入口で `pre` を、return の直前に `post` を実行時に確かめ、違反は `pre violated in <関数>: <式>` の panic にする。`panics never` の関数の `pre` は、`panics may` の呼ぶ側が呼ぶ直前に確かめる。`panics never` の呼ぶ側の `pre` と `panics never` の関数の `post` は静的に示す義務だが、示す仕組みがまだ無いので E4040・E4041 になる。契約は公開 API の署名として lock に載り、`pre` が強まる・`post` が弱まる変化は承認の門 (E9060) に掛かる。

> **Contracts.** A `pub`, non-generic function can carry `pre` / `post` conditions on continuation lines two columns deep right after its header, one term per line, `pre` lines first. A term is one comparison (`<` `<=` `>` `>=` `==` `!=`) over argument names, `x.len()` of a `&T` argument, `result` (`post` only) and suffix-free integer constants combined linearly (`x`, `x + 1`, `n - 2`, `3`). Other expressions are E0074; a constant range of a single value (`pre x < 100`) is E0076 and points to range types. `ksn fmt` fixes the canonical form (constant on the right, `>`/`>=` turned into `<`/`<=`). Semantics are the same in debug and release: a `panics may` function checks `pre` on entry and `post` just before returning and panics with `pre violated in <fn>: <expr>` on violation; the `pre` of a `panics never` function is checked by a `panics may` caller right before the call. A `panics never` caller must prove the callee's `pre`, and a `panics never` function must prove its `post`; there is no prover for this yet, so these are E4040 / E4041. Contracts are part of the public signature in `kasane.lock`; strengthening `pre` or weakening `post` is gated (E9060).

### spec/grammar の説明: `contract_line` を `fn_def`・`sig_fn` の見出しの後に足した (上の文法)。

### docs/design/設計_証明の導入.md 2.4

- 「入れた (`w/s6contract`)」: 字面 (継続行・正規形・E0074〜E0076)・実行時の確かめ (`panics may` は入口と出口、`panics never` の呼び先の `pre` は呼ぶ側)・lock の向き (E9060/E9062)・.ksnr の属性。
- 「検算器の証拠 E5・E6」は未実装として残し、上の「入れる案」を 2.4 の末尾に項目として足す。前段が `rel` の事実を持ち、検算器が同じ事実を確かめ直す、同じ枝で両方を入れる形。
- 2.4 の「意味は debug と release で分けない」の `panics may` の `pre` は「呼ぶ直前」でなく「入口」(決めたこと 4)。観測できる違いは panic の位置だけ。
- 2.5 の表の「pre に書くと E。範囲型を案内する」を E0076 として実装済みに。

### docs/design/設計_改修計画.md

- C5: 契約を入れた (`w/s6contract`)。語は `pre`/`post`・ヘッダの直後の継続行・式は線形・量化子なし。静的に示す側 (証明器と検算器) は未実装 (fail-closed)。`type_def` の `invariant` は入れない。
- 段 6: 「契約を入れるかの決定が記録されている」を満たす: 入れる (利用者の決定。2026-12-09)。

### docs/design/設計_信頼の変換.md 3.5

- lock の版は上げない。契約は `api` の署名の文字列 (ヘッダの継続行) として載る。契約の強まり・弱まりは E9060 (門)、緩み・強まり (post) は E9062。範囲型の範囲の変化は E9060。

### CHANGELOG.md (実装計画の番号は取り込み側で付ける)

> 関数の前後条件 `pre` / `post` を入れた (改修計画 C5・段 6)。公開で総称でない関数のヘッダの直後の継続行に 1 行 1 項で書く (比較・`&&`・引数・`x.len()`・`result`・接尾辞なしの整数の線形式。外れた式は E0074、1 つの値の定数の範囲は E0076 で範囲型を案内、置き場の誤りは E0075)。`ksn fmt` が正規形にする。`panics may` の関数は入口で `pre`・return の直前で `post` を実行時に確かめ (違反は決まった形の panic。debug と release で同じ)、`panics never` の関数の `pre` は `panics may` の呼ぶ側が呼ぶ直前に確かめる。`panics never` の呼ぶ側の `pre` と `panics never` の関数の `post` は、検算器が確かめ直せる証明がまだ無いので E4040・E4041 (前段だけが信じる事実は作らない)。lock は契約を署名に含め、`pre` が強まる・`post` が弱まる変化を E9060、逆向きを E9062 にする (範囲型の範囲の変化も E9060)。`.ksnr` は `#[pre(..)]`・`#[post(..)]` に写る。

### docs/known-limitations.md / ALPHA.md (日英)

- 契約を静的に示す仕組み (証明器・検算器) は無い: `panics never` の関数から `pre` を持つ関数を呼べず、`panics never` の関数に `post` は書けない。
- 契約は公開で総称でない関数だけ。`result.len()`・128 ビットの引数・`&mut`/所有の引数の `len()` は書けない。
- `panics never` の呼び先の `pre` の確かめは KIR の下ろしだけ (木走査・バンドルへの退避では確かめない)。

### チートシート.md

- 添字・差の前提を `pre x < n` として書き、呼ぶ側が `panics may` なら実行時に確かめられる 1 例。割合など 1 つの値の範囲は範囲型 (`pre` に書くと E0076)。

## 通した試験

- contract 8 件・lock_v2 15・lock_v3 12・lock_v4 13・lock_gate3 6・fmt_fix 137・ksnr_translate 5・lsp 24・range_type 5・distinct_type 4・check_borrow 122・kir_lower3 67・vm_parity 5: 通過。
- `par_test --tier fast --profile dev-fast`: 1496 通過・1 失敗 (ui_parity、枝の前から)。check_diag の 2 件 (stdlib_bodies_have_no_diagnostics・stdlib_injected_type_error_is_reported) も枝の前から。
- engine_compare --floor: 不一致 0。doc_examples: 失敗 0。`cargo check --release --no-default-features --bins`: 通過。
- check_all.py: 残る失敗は stdlib/core/prim.sig・collections の parse/lint/xref/fmtsig (枝の前から)。rules (canon.toml C10)・examples/ok の並びは直した。
- ksnr_roundtrip --strict: 古い 3 件の stale .ksnr のみ (枝の前から)。
- 注: 直しの試験 (ksn fix が継続行を残すか) は E4004 に直し手が無く足していない。

