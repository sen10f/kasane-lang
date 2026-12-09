写し済み (w/docs6)

# w/s6contract・w/s6contract2: 関数の前後条件 `pre` / `post` (C5・設計_証明の導入 2.4〜2.6・段 6)

枝 `w/s6contract` (起点 `w/s6range` の 7f15e8c5) が構文・実行時の確かめ・lock の門を入れ、枝 `w/s6contract2` (`w/s6contract` から分岐、`dev` の 6c12b2b3 を取り込み済み) が符号の付け替えと静的な証明 (前段 + 検算器 K12)・案・反例を入れた。CHANGELOG・設計書は未更新 (このメモを取り込み側が写す)。利用者が「設計どおり入れる」と決めたもの。

## 結論 (先に)

- **字面・規則・実行時の意味・lock・.ksnr・fmt・LSP・doc・explain は入れた** (w/s6contract)。
- **符号を付け替えた** (w/s6contract2): 契約の E4040・E4041・E4042 → **E4043 (呼ぶ側が `pre` を示せない)・E4044 (`panics never` の関数の `post` を示せない)・E4045 (`pre` を持つ `panics never` の関数を関数値にした)**。dev の E4040 (取り込みのある閉包) は変えない。E4041・E4042 は空き (dev も使っていない) だが、契約の 3 つを連番にするため付け替えた。以下この表記。
- **静的に示す側を入れた** (w/s6contract2。下の「証明器・検算器との関係」): `panics never` の呼ぶ側の `pre` は、呼ぶ直前に支配する条件か呼ぶ側自身の `pre` から名前の比較として言えれば通る。`panics never` の関数の `post` は、全部の出口 (最後の式・`return`・`if`/`else` の枝) で示せれば通る。本体は `pre` を事実として使える (E6)。**前段が示す形は検算器 (K12) が KIR だけから確かめ直せる形の部分集合**で、E9072 を新しく出す道は設計上無い (前段が示して K12 が示せないときだけ E9072 = 処理系の不具合の合図)。
- 示せない形は従来の符号 (E4043・E4044) で止める。E4043 には「呼ぶ側の引数の名前に置き換えた `pre` を足せば示せる」案を文面で添える (自動では書き換えない)。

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
- 新しい符号: E0074 (書けない形)・E0075 (置き場: `pub` でない・総称・`post` の後の `pre`)・E0076 (定数の範囲)・E4043 (`panics never` の呼ぶ側が `pre` を示せない)・E4044 (`panics never` の関数の `post` を示せない)・E4045 (`pre` を持つ `panics never` の関数を関数値にした)。いずれも `explain.rs` に日英の文面。

## 実行時の意味 (debug と release で同じ)

述語を字面から作る関数 `<名>__pre` / `<名>__post` にする (`contract_fns.rs`。値は `i128.from_<型>` で広げて数学上の整数で比べ、`wrapping_add/sub` で定数を足す。述語自体は `panics never`)。

- **`panics may` の関数**: 入口で `pre`、出口で `post` を確かめる。`post` があるときは元の本体を `<名>__body` に移し、本体を「`pre` の確かめ → `__body` の呼び出し → `post` の確かめ → 結果」に差し替える (`return`・`?` を含むあらゆる出口を通すため)。`pre` だけなら本体の先頭に確かめを足す。関数値・dyn を通した呼び出しでも守られる。違反は `pre violated in t.f: x < n - 1 && v.len() >= 1` / `post violated in ..` の panic (終了コード 101)。
- **`panics never` の関数の `pre`**: 本体は panic できないので確かめを足さない。呼ぶ側の `panics may` の関数が、呼ぶ直前に述語を呼んで確かめる (`kir_lower.rs::call_def`。VM・ネイティブとも下ろしが同じ)。呼ぶ側の効果は「panic しうる」と数える (`effects_exact.rs`。でないと E4025)。
- 木走査のインタプリタ (`--engine=tree`・バンドルへの退避) は、`panics may` の関数では述語が普通の関数なので同じに確かめるが、`panics never` の呼び先の `pre` の確かめは KIR の下ろしにあるので木走査では確かめない (廃止予定の実行系。`docs/engine-matrix.md` に 1 行足す案)。

## 証明器 (arith_proof.rs)・検算器 (kverify/、K12) との関係

設計は `panics never` の呼ぶ側に静的な義務を課し、本体は `pre` を事実として使い、`post` を示す義務を負う (証拠 E5・E6)。w/s6contract2 で次のように入れた。

### KIR の契約の表 (kir.rs)

- `Module.contracts: Vec<Contract { key, pre, post }>` (鍵の順)。`panics never` で `pre` / `post` を持つ関数 (下ろしがモジュールを作るとき `kir_lower.rs::contracts_of`。`contract::Term::to_kir` が `contract::Term` を KIR の項にする)。
- 項 `CTerm { cc, l, r }`、片辺 `CSide::{Param(引数の添字, ±k), Result(±k), Len(引数の添字, ±k), Const(k)}`。文面は `contract <鍵> pre|post <比較 eq/ne/lt/le/gt/ge> <左> <右>` の行 (片辺は `p0+0`・`r-2`・`l1+0`・`#5`)。鍵の順・`pre` は `post` の前。読み戻しは試験 (`kverify::arith::tests::contract_lines_round_trip_and_bad_lines_are_rejected`)。
- 共有の純関数 (`kir.rs`): `cc_bounds`・`cc_holds`・`cc_flip` と、`pre` を入口の事実にする導出 `CTerm::entry_facts` (引数どうしは `x - y` の区間、引数と定数は `x` の区間から、オフセットなしの `Lt`/`Le`/`Gt`/`Ge`/`Ne` に弱める。`Result`・`Len` を含む項は事実にしない)。前段と検算器が**同じ導出**を使うので、入口の事実が食い違わない。
- `kir_opt::inline_small` は契約のある関数を展開しない (展開すると呼ぶ側から入口の `pre` が消え、K12 が証拠を失うため)。

### 検算器 (kverify/arith.rs の `unproven(m, f)`)

`panics never` の関数だけ。もとの `Trap` 付き `+`/`-` の溢れの確かめ (A-1) に、次を足した。クレート境界 (`check_all` の kverify 項・`kverify::tests::verifier_closure_depends_only_on_kir_tables`) は `crate::kir` だけを参照するので守っている。

1. **呼ぶ直前の `pre`**: 契約の表に `pre` を持つ関数への `Call` ごとに、`pre` の各項の `Param(i, a)` を実引数の SSA の値 (定数なら定数) で置き換え、呼び出しのブロックで支配する分岐の辺の事実 (A-1 と同じ `facts_at`) と呼ぶ側自身の入口の事実から言えるかを確かめる。値どうしは `x - y` の区間 (同じ値は 0、事実の `x cc y` または `y cc x`)、片方が定数なら `x` の型の範囲と定数と比べる事実の区間 (と `x != d` の事実)。`Len`・`Result` を含む項は示さない。
2. **各 `ret` の `post`**: 返す値を数学上の式に直す (溢れの無い `Trap` の `x ± 定数`・定数・それ以外は値そのもの。`Wrap`/`Sat` は読まない) 。`Param(i, a)` は入口の引数の値。入口の `pre` と支配する分岐の辺の事実から各項が言えるか。全部の到達できる `ret` で確かめる。
3. **入口の事実 (E6)**: 自分の `pre` を `facts_at` の事実に足す (入口のブロックへ戻る辺があるときは足さない)。`x < n - 1` が `x + 1` の溢れの証拠になる。定数の右辺は `consts` に仮の値番号 (`u32::MAX` から降順) を足して持つ。
4. 拒否の文面は従来の K12 の印 (`K12_MARK`) つき。前段が示して K12 が示せない形は E9072 になる (処理系の不具合。前段は K12 の部分集合として作ったので出ない設計)。

### 前段 (arith_proof.rs)

- `prove(p, d)` (旧 `prove(d)`。`Program` を取る) が、`+`/`-` の節点に加えて「呼び先の `pre` を全部示せた `Call` 節点」を同じ表 (`Site`) に入れる。下ろしは、この表にある呼び出しには実行時の `pre` の確かめを足さない (`kir_lower.rs::call_def`)。`panics never` と書いた関数 (推論の `inferred` でない) だけ。
- 事実 (`Facts`) に名前どうしの関係 (`lt_rel`・`le_rel`)、名前の上限 (`hi`)・`x != k` (`ne`)・入口の値のままの引数 (`ent`) を足した。条件 (`if`・`while`・`&&`・早期 return の後) と入口の `pre` (`CTerm::entry_facts`) から作り、名前への代入・同名の束縛・`&mut`・閉包の捕獲で消える (既存の `kills`・`poison` の規則に乗る)。
- 呼び出しの引数は局所の名前か整数リテラル (接尾辞なし) だけ。`Call` で呼び先が経路 (`t.f(..)`) のもの。メソッド呼び出し・関数値・計算した引数は示せない。
- `post` (`post_proven`): 出口 = 最後の式・`if`/`else` の枝の値・`return` の値。出口の値は、入口のままの引数 (`ent`)・`引数 ± 整数`・整数のリテラルだけ読む。`?`・`match` の枝の値・`let` した値・引数の代入や同名の束縛の後は示せない。全出口で全項が言えれば真。
- 前段が示す形は K12 の部分集合: 条件の事実は K12 でも支配する分岐の辺に出る。前段の `x - y` の区間は K12 の事実 (`x cc y`) の部分、定数側は `ge`・`hi`・`ne` が K12 の `x cc 定数` の事実の部分。K12 の方が強い (型の範囲を使う・事実を足し合わせる) 点はあってよい (K12 は前段より強くてよく、弱くてはならない)。

### 限界 (示せず E4043・E4044 のまま)

- `len()` の項 (`pre v.len() >= 1`) は検算器が `v.len()` を項にしない (AR2) ので示せない。呼ぶ側が `panics may` なら従来どおり実行時に確かめる。
- 弱める導出が情報を落とす: `pre x < n - 1` は `x < n` まで (`x + 2 < n` は示せない)。`post result < n` を `pre x < n - 1` と `x + 1` から示す形は示せない (`result <= n` は示せる)。
- 範囲の事実 (`x < 100` の定数の上限) は呼び先の `pre` が単独の定数範囲を書けない (E0076) ので、主に `!=` と `ge` の事実。符号付きで `x != 0` から `x - 1` の溢れは前段が符号なしだけ (既存の `ge_u`)。
- 入口へ戻る辺・中断する関数・閉包が触る名前では事実を作らない。
- KIR の `contract` の表は KIR の文面の一部で、K12 は表を仕様として読む。表を改ざんして `pre` を弱める (消す) ことは K12 だけでは見破れない (署名の文字列 = lock の `api` と KIR の表の突き合わせは入れていない。lock は公開面の変化の門で、K12 とは別の層)。反例の「K12 側の偽造」は本体の印 (分岐の向き・引数の取り違え・`ret` の値・`wrap` の足し算・表の項の欠落) を書き換えた入力。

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
5. **`panics never` の関数の `pre` を関数値にするのは E4045**。呼ぶ側が見えず、確かめも静的な義務も効かなくなる。
6. **lock の版は上げない・鍵を足さない**。署名の文字列の拡張で済み、契約のない既存の lock は変わらない。
7. **範囲の変化を E9060 に**: 向きの判定は引数と戻り値で逆なので、決められない側 = 安全側 = 門。
8. **`ksn fix` の案 (w/s6contract2)**: E4043 の文面に「呼ぶ側の引数の名前に置き換えた `pre` を足せば示せる」案を添える (`contract_call.rs::suggest`。呼ぶ側が `pub` で総称でなく、実引数がすべて呼ぶ側の引数の名前で、`len()` の項が無いときだけ。自動では書き換えない。`Fix` は出さないので `ksn fix` の差分は変わらない)。E4003 (添字) と E4004 (`x - k` は `pre x >= k` が E0076 の単独の定数範囲、`x + 1` は上限の名前が決まらない) への案は入れていない: 添字の証明が無く、`pre` を足しても通らない (E4003 の案が成り立たない)。
9. **符号**: 契約の 3 つを E4043・E4044・E4045 に連番で付け替えた (E4041・E4042 は dev と衝突しないが、3 つをまとめて動かす方が読み手に素直)。dev の E4040 は変えない。
10. **前段が示す形を K12 の部分集合にする**: 前段が示す形を絞り (局所の名前・リテラル・上の事実の種類だけ)、K12 は入口の事実と呼び出し・`ret` の義務を持つ。E9072 を新しく出さないための決め。
11. **`panics never` の関数だけ表に載せる**: `panics may` の契約は実行時の確かめ (入口・出口) で K12 は見ない。呼ぶ側が `panics never` で呼び先が `panics may` なら E4002 が先に止める。
12. **契約のある関数はインライン展開しない**: 入口の事実が消えるのを避けるため (最適化の損失は小さい)。

## 入れていないもの・残り

- `len()` の項の静的な証明 (AR2 の解消が先)・弱める導出が捨てるオフセットの保持 (`x < n - 1`)・メソッド呼び出しと関数値の呼び先の `pre` の静的な証明。
- E4003・E4004 への「この `pre` を足せば示せる」案 (決めたこと 8)。
- `result.len()`・総称の関数の契約・`type_def` の `invariant` (設計 2.4 は C5 と一緒に決めるとした。この枝は入れない)・`impl` の関数の `pub` でないメソッド。
- `panics never` の呼び先の `pre` の確かめは KIR の下ろしだけ (木走査の `--engine=tree` では確かめない)。
- 実行時の確かめを外す最適化 (段 B の後に限る)。
- 標準ライブラリの `.sig` に契約は書いていない (文法は受ける。`stdcache.rs` は契約を直列化しない: 標準ライブラリに契約を足すときに足す)。
- 契約の違反の panic の文言を `core.panic` の型付きの形にする案 (今は文字列)。
- KIR の `contract` の表と lock の `api` の突き合わせ (上の限界の最後)。

## 各文書の文面 (日英)

### spec/language.md (3.1 の範囲型の小節の続き。日本語)

> **前後条件。** 公開 (`pub`) で総称でない関数のヘッダの直後に、字下げ 2 桁の継続行で `pre` / `post` を 1 行 1 項で書ける (`pre` が先)。項は比較 (`<` `<=` `>` `>=` `==` `!=`) 1 つで、引数の名前・`&T` の引数の `x.len()`・`result` (`post` だけ)・接尾辞のない整数定数の線形式 (`x`・`x + 1`・`n - 2`・`3`) を使う。外れた式は E0074、1 つの値の定数の範囲 (`pre x < 100`) は E0076 で範囲型を案内する。正規形は `ksn fmt` が決める (定数は右、`>`・`>=` は `<`・`<=` に向きをそろえる)。意味は debug と release で同じ: `panics may` の関数は入口で `pre` を、return の直前に `post` を実行時に確かめ、違反は `pre violated in <関数>: <式>` の panic にする。`panics never` の関数の `pre` は、`panics may` の呼ぶ側が呼ぶ直前に確かめる。`panics never` の呼ぶ側の `pre` と `panics never` の関数の `post` は静的に示す義務だが、示す仕組みがまだ無いので E4043・E4044 になる。契約は公開 API の署名として lock に載り、`pre` が強まる・`post` が弱まる変化は承認の門 (E9060) に掛かる。

> **Contracts.** A `pub`, non-generic function can carry `pre` / `post` conditions on continuation lines two columns deep right after its header, one term per line, `pre` lines first. A term is one comparison (`<` `<=` `>` `>=` `==` `!=`) over argument names, `x.len()` of a `&T` argument, `result` (`post` only) and suffix-free integer constants combined linearly (`x`, `x + 1`, `n - 2`, `3`). Other expressions are E0074; a constant range of a single value (`pre x < 100`) is E0076 and points to range types. `ksn fmt` fixes the canonical form (constant on the right, `>`/`>=` turned into `<`/`<=`). Semantics are the same in debug and release: a `panics may` function checks `pre` on entry and `post` just before returning and panics with `pre violated in <fn>: <expr>` on violation; the `pre` of a `panics never` function is checked by a `panics may` caller right before the call. A `panics never` caller must prove the callee's `pre`, and a `panics never` function must prove its `post`; there is no prover for this yet, so these are E4043 / E4044. Contracts are part of the public signature in `kasane.lock`; strengthening `pre` or weakening `post` is gated (E9060).

### spec/grammar の説明: `contract_line` を `fn_def`・`sig_fn` の見出しの後に足した (上の文法)。

### docs/design/設計_証明の導入.md 2.4

- 「入れた (`w/s6contract`)」: 字面 (継続行・正規形・E0074〜E0076)・実行時の確かめ (`panics may` は入口と出口、`panics never` の呼び先の `pre` は呼ぶ側)・lock の向き (E9060/E9062)・.ksnr の属性。
- 「検算器の証拠 E5・E6」は入れた (`w/s6contract2`): E5 = 呼ぶ直前に `pre` が支配する条件・自分の `pre` から言える (前段 `arith_proof` + K12 の `Call` の確かめ)、E6 = 入口で `pre` を事実として使う (`CTerm::entry_facts`)、`post` は K12 が各 `ret` で確かめる。前段の事実は名前どうしの関係・名前と定数の関係で、`len()` の項は取り下げ (AR2)。残りは「入れていないもの・残り」。
- 2.4 の「意味は debug と release で分けない」の `panics may` の `pre` は「呼ぶ直前」でなく「入口」(決めたこと 4)。観測できる違いは panic の位置だけ。
- 2.5 の表の「pre に書くと E。範囲型を案内する」を E0076 として実装済みに。

### docs/design/設計_改修計画.md

- C5: 契約を入れた (`w/s6contract`)。語は `pre`/`post`・ヘッダの直後の継続行・式は線形・量化子なし。静的に示す側 (証明器と検算器) は未実装 (fail-closed)。`type_def` の `invariant` は入れない。
- 段 6: 「契約を入れるかの決定が記録されている」を満たす: 入れる (利用者の決定。2026-12-09)。

### docs/design/設計_信頼の変換.md 3.5

- lock の版は上げない。契約は `api` の署名の文字列 (ヘッダの継続行) として載る。契約の強まり・弱まりは E9060 (門)、緩み・強まり (post) は E9062。範囲型の範囲の変化は E9060。

### CHANGELOG.md (実装計画の番号は取り込み側で付ける)

> 関数の前後条件 `pre` / `post` を入れた (改修計画 C5・段 6)。公開で総称でない関数のヘッダの直後の継続行に 1 行 1 項で書く (比較・`&&`・引数・`x.len()`・`result`・接尾辞なしの整数の線形式。外れた式は E0074、1 つの値の定数の範囲は E0076 で範囲型を案内、置き場の誤りは E0075)。`ksn fmt` が正規形にする。`panics may` の関数は入口で `pre`・return の直前で `post` を実行時に確かめ (違反は決まった形の panic。debug と release で同じ)、`panics never` の関数の `pre` は `panics may` の呼ぶ側が呼ぶ直前に確かめる。`panics never` の呼ぶ側の `pre` と `panics never` の関数の `post` は、検算器が確かめ直せる証明がまだ無いので E4043・E4044 (前段だけが信じる事実は作らない)。lock は契約を署名に含め、`pre` が強まる・`post` が弱まる変化を E9060、逆向きを E9062 にする (範囲型の範囲の変化も E9060)。`.ksnr` は `#[pre(..)]`・`#[post(..)]` に写る。

### docs/known-limitations.md / ALPHA.md (日英)

- 契約の静的な証明は限られた形だけ: `panics never` の関数から `pre` を持つ関数を呼べるのは、呼ぶ直前に支配する条件か自分の `pre` から局所の名前・リテラルの比較として言えるときだけ (`v.len()` の項・メソッド呼び出し・関数値は示せず E4043)。`post` は全出口で引数 ± 整数が返るときだけ示せる (E4044)。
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

### w/s6contract2 で通した試験

- `par_test --tier fast --profile dev-fast`: 1515 通過・1 失敗 (ui_parity。lock 由来で想定内)。check_diag は 345 通過 (反例 8 件を含む)。contract 10 件 (静的な証明の通る・示せない形の 2 件を足した)・`kverify::arith` 12 件 (K12 の契約の確かめ・偽造の 5 件を足した)。
- `spec/tools/check_all.py`: ALL CHECKS PASSED (kverify の閉包の項を含む)。`doc_examples.py`: 失敗 0。`oneway_ledger.py`: 実行できた。`ksnr_roundtrip.py --strict`: 終了コード 0。`engine_compare.py`: 不一致 0。`cargo check --release --no-default-features --bins`: 通過。
