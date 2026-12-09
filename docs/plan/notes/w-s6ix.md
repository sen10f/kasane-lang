# w/s6ix: NonZero・Below・IxVec (段 6 の残り・設計_証明の導入 2.3)

枝 `w/s6ix` (起点 `dev` の 31b1d0aa)。CHANGELOG・設計書は未更新 (このメモを取り込み側が写す)。

## 結論 (先に)

- **NonZero (入れた)**: 標準ライブラリの `core.num.NonZeroU8` / `NonZeroU16` / `NonZeroU32` / `NonZeroU64` / `NonZeroUsize` (範囲型 `u32 range 1..=4_294_967_295 pub` など。`spec/stdlib/core/num.ksn`・`.ksnr`)。`panics never` の関数で、下端が 1 以上の範囲型の値 `n` に対する `a / n.get()`・`a % n.get()` が書ける (E4004 が出ない)。自分で `type app.Parts = u32 range 1..=64 pub` と書いた範囲型でも同じ。
- **Below (入れた。ただし固定長配列だけ)**: 新しい型は足さず、範囲型 `type app.Slot = usize range 0..=7 pub` を Below<8> として使う。`a: &[u8; 8]` を `a[i.get()]` と引く添字が `panics never` で書ける (上端が N 未満の範囲型のときだけ。E4003 の例外)。`Vec`・スライスは書けないまま。
- **IxVec (入れない)**: 理由は下の「IxVec を入れない理由」。固定長配列 + Below が「長さが型で決まる添字」の役を担う (`[T; N]` に push・pop・truncate は無いので、添字が長さの変化で無効にならない)。
- **証明器・K12 との関係**: 検算器 K12 が、範囲型の欄の読み出しを区間の事実にし (`range_of_val`)、その裏づけとして範囲型の値を作る所すべてが区間に収まることを確かめる (K13: `range_unproven`)。除数 (`/` `%`) と配列の添字の境界検査 (`index.check`) は K12 の義務に足した。前段は K12 が確かめ直せる形の部分集合だけを通す。E9072 を新しく出す道は設計上無い (前段が通して K12 が拒むのは処理系の不具合のときだけ)。

## 規則

### KIR (kir.rs)

- `AggDef` に `range: Option<(i128, i128)>` (範囲型の欄 0 の閉区間) を足した。文面は集成体の行の `range=<lo>:<hi>` (`agg#0 struct core.num.NonZeroU32 size=4 align=4 range=1:4294967295 {value:u32@0}`)。読み戻しは lo <= hi を確かめる。範囲型でない型の文面は 1 バイトも変わらない。
- 下ろしは範囲型 (整数 1 欄の構造体) のときだけ `range` を持たせる (`kir_lower_agg.rs`)。
- 範囲型の `x.get()` は呼び出しにせず `fieldaddr` + `load` に下ろす (`kir_lower_method.rs::call_method`)。検算器が `load (fieldaddr (ref<範囲型>, +0))` を区間の事実にできる形にするため。`Field` (集成体の値の欄の読み出し) も同じ事実。

### 検算器 K12 (kverify/arith.rs)

1. **事実 (`range_of_val`)**: 値が範囲型の欄 0 の読み出し (`field a, +0` で `a` が範囲型の集成体、または `load` した `fieldaddr a, +0` で `a` が範囲型への参照) なら `v >= lo`・`v <= hi` を事実にする (どのブロックでも成り立つ。事実の定数は仮の値番号)。64 ビット以下の整数だけ。
2. **作る側の確かめ K13 (`range_unproven`、全関数)**: 範囲型の集成体を作る `make`・`setfield`、範囲型の欄の番地 (`fieldaddr`) への `store` の値が、定数・範囲型の欄の読み出し・支配する分岐の比較から `[lo, hi]` に収まると言えること。範囲型の欄の番地を `load` と `store` 以外 (呼び出しの引数・ブロックの引数・戻り値・別の値の中身) に使うのは拒む (番地を渡した先で区間の外を書かれうるため)。
3. **除数**: `panics never` の関数の `Trap` の `/` `%` は、除数が 1 以上と読み取れること (`term_holds(Gt, 除数, 0)`)。符号つきの `MIN / -1` の溢れも除ける。定数の除数 (> 0) は従来どおり検証側で通る。`verify.rs` は `/` `%` を `+` `-` と同じ「後で K12 が確かめる」側に移した。
4. **添字**: `panics never` の関数の `index.check i, len` は、`len` が定数で `i < len` と読み取れること。`verify.rs` は `panics never` の関数の `index.check` を構造上は許し、証拠は K12 が確かめる (確かめられなければ関数を拒む)。`len` が定数でない (`Vec`・スライス) 添字は示せない。
5. `new` と `try_from_<基>` の本体 (`program.rs::distinct_fns`) を、K12 が読める形 (比較 1 つずつの `if` + `make`) に直した。`new` は範囲外の枝を `lo` にする (リテラルだけを受けるので到達しない。E2086。`panics never` のまま)。`try_from_<基>` は `||` をやめて `if v < lo` と `if v > hi` の 2 つにした (`||` の合流は条件が 1 つの bool のブロック引数になり、`make` の前の事実が弱くなるため)。
6. 試験: `kverify::arith::tests` に `range_make_needs_the_value_inside_the_interval`・`range_field_is_a_fact_for_division_and_other_values_are_not`・`range_field_address_may_only_be_loaded_or_stored_inside_the_interval`・`range_agg_line_round_trips_and_bad_ranges_are_rejected`・`index_check_needs_a_constant_length_and_a_bound_below_it` (範囲の偽造 = 範囲を落とした KIR・区間が 0 を含む・上端が長さに届く・長さが引数・支配しない比較・偽の枝・番地の持ち出し・`setfield` と `store` で区間外)。

### 前段 (前段が通す形は K12 の部分集合)

- E4004 (整数の `/` `%`): 除数が `x.get()` (`x` が局所の名前か式) で `x` の型が下端 1 以上の範囲型なら通す (`check.rs::nonzero_get`・`kir_lower.rs::nonzero_get`・`effects_exact.rs`)。`x.get()` は構文木では `x.get` という経路の呼び出しなので、`kir_lower.rs::get_recv` が `MCall` と合わせて受け手を取り出す。
- E4003 (添字): `visit` には型が無いので、添字が `x.get()` の形のときは `visit` では出さず、型の分かる `tc_expr` の `Index` で `check.rs::index_below` が決める (基が `[T; N]` で N が整数リテラル、`x` が下端 0 以上・上端 N 未満の範囲型)。TAST 側 (`effects_exact.rs`) も同じ判定。外れたときの E4003 の文面は従来に括弧書きの案内を足したもの。
- `ksnr.rs`: `#[panics(never)]` の関数の `a[i.get()]` を E0072 にしない (上端の判定は Kasane 側)。

### 標準ライブラリ・spec

- `spec/stdlib/core/num.ksn`・`num.ksnr`: `NonZeroU8` `NonZeroU16` `NonZeroU32` `NonZeroU64` `NonZeroUsize`。`.ksnr` は `#[range(1, 255)] pub struct NonZeroU8(u8);` の形。`num.sig` は生成物 (`gen_num_sig.py`) なので触れていない (1 行の型は `.ksn` に書く)。
- `spec/tools/xref.py`: 1 行の型 (`kw = distinct`) も型の集合に入れる (標準ライブラリに初めて入った 1 行の型が `unknown type` になっていた)。
- `spec/rules/kverify.toml`: K12 の文面に除数・添字を足し、K13 (範囲型の値の確かめ) を足した。
- spec の例: `spec/examples/ok/app/nonzero.ksn(r)`・`below.ksn(r)`。fail の例は文法 (構文) の拒否だけを集めたディレクトリなので足していない (意味の拒否は下の unsound)。
- `explain.rs`: E4003・E4004 に例外の形を足した。新しい符号は無い。

### 反例 (`stage0/tests/data/unsound/`)

- `nonzero_new_zero` (0 を NonZero に入れる = E2086)・`nonzero_div_zero_range` (0 を含む範囲型の `get()` で割る = E4004)・`below_new_out_of_range` (範囲外のリテラルを Below に偽造 = E2086)・`below_wide_range` (上端が N に届く範囲型で引く = E4003)・`below_vec_stale_index` (`Vec` を Below で引く。push の後の古い添字の入口を塞ぐ = E4003)。
- 前段をすり抜ける偽造 (KIR を書き換えたもの) は K12 の単体試験 (上の 6) で拒むことを確かめた。

## 決めたこと (設計に照らして最小の形を選んだもの)

1. **NonZero は範囲型で書く (標準ライブラリの型)**: 符号なしだけ。`1..=MAX` が 1 つの区間になるので新しい仕組みは要らない。符号つきの `NonZeroI32` は `-MAX..=-1` と `1..=MAX` の 2 区間で、範囲型の閉区間 1 つでは書けないので入れない (除数は 1 以上だけを通す。負の除数も要る形は `checked_div` を使う)。`u128` の NonZero も入れない (範囲型の上端が `i128::MAX` まで。K12 は 64 ビット以下だけ)。
2. **Below は新しい型にしない**: 範囲型は定義ごとに区間が決まる (総称の N を取れない) ので、`Below<N>` という 1 つの総称の型は作れない。`usize range 0..=N-1` を利用者が書く (必要な N が少なく、名前が付く方が読みやすい)。標準ライブラリに総称の `Below<N>` を足すには const 総称の範囲が要り、型の設計 (別の話) になる。
3. **添字の形は `a[i.get()]` の 1 通り**: `a[i]` に範囲型を直接書けるようにすると、範囲型の算術と添字の規則が増える (範囲型は `.get()` で基の型に戻す決まりに反する)。`.get()` は欄の読み出しに下りるので、K12 が読む形が 1 つで済む。
4. **配列だけ**: 長さが定数 (KIR の `const`) で、K12 が `i < N` を `Const` と区間の比較だけで言える。`Vec`・スライスの長さは実行時の値 (`load` した欄) で、長さの同一性の証拠 (設計 E4) がまだ無い。
5. **`new` の本体は範囲外を `lo` に倒す**: 範囲外の枝が要る理由は K12 が `make` の前の事実を比較から読むため。`new` は E2086 でリテラルだけを受けるので枝は実行されない。panic にすると `panics never` を保てない。
6. **番地の持ち出しを拒む**: 範囲型の欄の番地 (`&mut p.value`) は構文で書けない (E1122) が、KIR の偽造・下ろしの不具合で現れても、K12 は `load` と `store` 以外に使う関数を拒む。
7. **`unsafe` と FFI は確かめの外**: 範囲型の値が `unsafe` の生ポインタの読み書き・FFI・生のバイト列からの読み戻しで作られる場合は K12 の確かめ (`make`・`setfield`・`store`) を通らない。標準ライブラリの `Vec` などは型どおりの値しか書かない前提。範囲型の値を `unsafe` で作る関数は、その本体の `unsafe` の確かめの責任になる (「証明の導入 2.3」の範囲型は人が作るという前提と同じ)。
8. **KIR の `range` は仕様として読む**: 契約の表と同じく、K12 は KIR の集成体の行を仕様として読む。KIR の `range` を広げる偽造は K12 だけでは見破れない (定義の範囲と KIR の突き合わせは入れていない。lock の `api` に載る署名は別の層)。範囲を広げても、`make` の確かめは広げた範囲に対して通るだけで、範囲型が小さい前提の事実 (除数 1 以上など) は広がった側から取る (除数は 0 を含めば拒まれる)。

## IxVec を入れない理由

設計 (改修計画 段 6・証明の導入 2.3) は「長さに縛られた添字 (Vec の長さより小さいことが型で分かる添字)」を `IxVec` として挙げるが、入れない。

- `Vec` の長さは実行時の値で、`i < len` の根拠は「この `len` は `i` を確かめた時の `len` と同じ値」である必要がある。これは設計の証拠 E4 (同じ長さの証拠: 2 つの読み出しの間に呼び出しも書き込みも無いこと、所有の注記で書かれないと示せること) で、今の K12 には無い (呼び出しの結果は項にしない決まり AR2 もある)。入れるなら検算器にメモリ模型 (設計 2.1 の「KIR で Vec やスライスの長さを扱う模型」) を足す大きな変更で、段 6 の範囲を超える。
- 型だけで防ぐ案 (長さを変える操作を持たない `IxVec<T>` と、その長さを持つ添字 `Ix`) は、添字と `IxVec` の対応 (どの `IxVec` の長さか) を型に持たせる必要がある。別の `IxVec` に添字を使い回すと範囲外になる。この対応を型で示すには、添字に値の同一性を結びつける仕組み (ブランド付きの総称・ライフタイム。Kasane に無い) が要る。
- 固定長配列 `[T; N]` + 範囲型 (Below) は、対応が型 `[T; N]` と区間 `0..=N-1` の数 N で決まり、長さが変わる操作も無いので、この 2 点を満たす。長さが実行時に決まる列には Below は使えない (`.get(i)` を `match` する従来の書き方のまま)。
- push・pop・truncate の後の古い添字: `Vec` に範囲型の添字を使う道を作らない (`a[i.get()]` は配列だけ、`Vec` は E4003) ことで、長さの変化で添字が無効になる形が書けない。

## 入れていないもの・残り

- `IxVec` (上記)。`Vec`・スライスの添字の静的な証明 (設計 E4 とメモリ模型の後)。
- 符号つきの NonZero (`NonZeroI*`)・`u128`。
- 範囲型の算術の証明 (`n.get() - 1` の溢れを区間から消す) は前段 (`arith_proof.rs`) が名前の事実しか持たないので入れていない。K12 側は区間を使えるので、前段を足せば通る。
- 範囲型の `.get()` 以外の取り出し (`let x = n.get()` してから `a / x`) は、`x` が局所の名前なので前段が型を持たず E4004 のまま。`a / n.get()` と書く。
- K12 の範囲型の事実は、範囲型の集成体を値で渡した先の関数 (別の関数) の中の読み出しにも効く (引数の型から)。ただし関数を越えて区間を運ぶ (戻り値が範囲に収まる) のは契約 `post` の仕事で、この枝では入れていない。
- `types.rs`・`infer.rs` の効果推論 (クロージャの本体・宣言を省いた関数の推論) は、`x / n.get()` と `a[i.get()]` を従来どおり `panics may` と数える (保守側。型が無い段で決めるため)。
- 木走査 (`--engine=tree`) の挙動は変えていない (`get` は従来の呼び出し)。

## 各文書の文面 (日英)

### spec/language.md (3.1 の範囲型の小節の続き。日本語)

> **NonZero と Below。** 下端が 1 以上の範囲型 (標準ライブラリの `core.num.NonZeroU8` `NonZeroU16` `NonZeroU32` `NonZeroU64` `NonZeroUsize`、自分で書く `type app.Parts = u32 range 1..=64 pub`) の値 `n` で割る `a / n.get()`・`a % n.get()` は、`panics never` の関数で書ける (0 除算が起きないことを検算器が範囲から確かめ直す)。固定長配列 `[T; N]` を、上端が N 未満の範囲型 (`type app.Slot = usize range 0..=7 pub` と `[u8; 8]`) の `i.get()` で引く `a[i.get()]` も `panics never` で書ける (E4003 の例外)。`Vec`・スライスの添字は従来どおり書けない。

> **NonZero and Below.** A division `a / n.get()` or `a % n.get()` by a range type whose lower bound is at least 1 (`core.num.NonZeroU8`, `NonZeroU16`, `NonZeroU32`, `NonZeroU64`, `NonZeroUsize` in the standard library, or your own `type app.Parts = u32 range 1..=64 pub`) is allowed in a `panics never` function (the checker of the lowered code re-proves from the range that the divisor is not zero). Indexing a fixed-length array `[T; N]` with `i.get()` of a range type whose upper bound is below N (`type app.Slot = usize range 0..=7 pub` with `[u8; 8]`) is also allowed in a `panics never` function, as an exception to E4003. Indexing a `Vec` or a slice is still not allowed.

### docs/design/設計_証明の導入.md 2.3 (追記案)

- 「入れた (`w/s6ix`)」: NonZero は範囲型 (標準ライブラリ `core.num.NonZero{U8,U16,U32,U64,Usize}`) と K12 の除数の義務、Below は範囲型 + 固定長配列の添字 (E4003 の例外) と K12 の `index.check` の義務、K12 の範囲型の事実 (欄の読み出しの区間) とその裏づけ K13 (範囲型の値を作る所の確かめ)。KIR の集成体の行に `range=<lo>:<hi>` (文面の追加。範囲型の無い文面は不変)。
- 「IxVec は入れない」: 理由は上の節。設計 E4 とメモリ模型が入るまで保留。
- 設計の 2.3 が「検算器の証拠は E1 に『範囲型の `.get()` の結果は範囲に収まる』を足す (この性質は try_from の本体を検算して得るので、公理は増えない)」と書いた形の実装は、`try_from_<基>` の本体の検算ではなく、「範囲型の値を作る所 (`make`・`setfield`・`store`) が区間に収まると K12 が確かめる」(K13) で行った (`new` と `try_from_<基>` は処理系が足す関数で、本体は比較 1 つずつの `if` + `make`)。公理は増えていない。

### docs/design/設計_改修計画.md

- 段 6 の NonZero は入れた (`w/s6ix`)。Below は固定長配列だけ、IxVec は見送り (理由は 2.3 に)。

### docs/known-limitations.md / ALPHA.md (日英)

- NonZero は符号なしだけ (`NonZeroU8` `NonZeroU16` `NonZeroU32` `NonZeroU64` `NonZeroUsize`)。符号つきと `u128` は無い。
- Below は固定長配列 `[T; N]` だけ。`Vec`・スライスの添字は `panics never` で書けない (IxVec は未実装)。
- 範囲型の `.get()` を直接 `/` の除数・`[ ]` の添字に書く形だけが通る (`let x = n.get()` を経由すると通らない)。
- 範囲型の値を `unsafe`・FFI で作る場合は、検算器の確かめの外。

### CHANGELOG.md (実装計画の番号は取り込み側で付ける)

> 範囲型の値を使う静的な証明を入れた (改修計画 段 6)。KIR の集成体の行に範囲型の区間 `range=lo:hi` を持たせ、検算器 K12 が範囲型の欄の読み出しを区間の事実にし、その裏づけとして範囲型の値を作る `make`・`setfield`・欄の番地への `store` が区間に収まることを確かめる (欄の番地は `load` と `store` 以外に使えない)。標準ライブラリに `core.num.NonZeroU8`・`NonZeroU16`・`NonZeroU32`・`NonZeroU64`・`NonZeroUsize` を足し、下端が 1 以上の範囲型の `n.get()` で割る `/` `%` を `panics never` で書けるようにした。固定長配列 `[T; N]` を上端が N 未満の範囲型の `i.get()` で引く `a[i.get()]` も `panics never` で書ける (Below)。`Vec`・スライスの添字 (IxVec) は長さの同一性の証拠が要るので見送り。`new` / `try_from_<基>` の本体は K12 が読める比較 1 つずつの `if` に直した。

## 通した試験

- 単体: `kverify::arith` 16+ の追加 5 件を含む `cargo test --bin ksn` 273 通過。`par_test --profile dev-fast`: range_type (9)・check_diag (336)・fmt_fix・distinct_type・contract・kverify_lowered・kverify_depth・arith_proof・ksnr_translate・doc・doc_links 全通過。
- `--tier fast`: 1496 通過・失敗 4 (doc・doc_links・ksn の 2 件は、字面に無い定義が挟まる `cli.rs::doc_items` の対応づけと、kir の単体試験の期待を直して通過。`ui_parity` は stdlib を変えたことによる `kasane.lock` の E9048 で想定内)。
- `spec/tools/check_all.py` 全通過、`tests/doc_examples.py` 失敗 0、`tests/oneway_ledger.py` 実行可、`tests/engine_compare.py` 不一致 0、`ksnr_roundtrip.py --strict` は新しい例が一致 (`num.ksnr` は `--write` で作り直した形に合わせた。残る不一致は枝の前から)。
- `ksn build --release` (最適化後の検算) も NonZero・Below の例で通る。
- 未実行: `cargo check --no-default-features --bins`・`run_tests.py` 全体 (枝の区切りの 1 回に回す)。
- 付随の直し: `cli.rs::doc_items` は、区別型・範囲型の `new`・`get` (行 0) が定義の間に登録されるため対応がずれる既存の不具合を、行 0 を読み飛ばして直した。
