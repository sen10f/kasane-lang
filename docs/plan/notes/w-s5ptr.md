# w/s5ptr: 段 5 の型つきの Ptr (基盤と検算。下ろしの型付けは未着手)

起点は w/s5kv (788ce8c5)。利用者の決定 (docs/decisions/README.md の 4 章、2026-12-08): 型つきの Ptr を入れる。所有の注記はこの枝では入れない。

## 何を入れたか

1. **KIR の型**: `Ty::Ptr(u32)` (stage0/src/kverify/kir.rs)。0 は型なし (文面 `ptr`)、k ≥ 1 は区域つき (文面 `ptr#k`)。`==` は区域の番号まで比べる。型の流れは `Ty::flows_to(to)`: 同じ型か、`ptr#k` を `ptr` へ忘れる向きだけ。型なしの `ptr` から型つきへは流れない (区域を偽れない)。`Pointee::Ptr`・`Pay::Ptr` (ref<ptr>・Option<ptr> の中身) は型なしのまま (入るとき忘れる)。
2. **区域の表**: `Module::areas: Vec<Area>` (k の行は `areas[k-1]`)。`Area::Rec { size, fields: [(位置, 型)] }` (見出し {ptr,len,cap}・集成体の置き場)、`Area::Elems { elem, len_off }` (Buf の要素の列。`len_off` はこの番地を読んだ入れ物の、ptr の欄から長さの欄までのバイト)、`Area::One(ty)` (型 ty の値 1 つ)。`prune_aggs` は区域の行の集成体も使われているものとして残し、番号を振り直す。
3. **文面**: 版の行を `kir 2` に上げた。`kir 1` は読まずに拒む (設計_KIR.md 7 章 18 の既存の規則どおり)。追加は型 `ptr#k` と、`sig#` の後ろの行 `area#k rec <大きさ> <位置>:<型>,..` / `area#k elems <型> <len_off>` / `area#k one <型>` (k は 1 から連番)。`kir 1` を書く試験・文字列は `kir 2` に置換した。
4. **検算 (stage0/src/kverify/ptrcheck.rs、verify_module が各関数の verify_func の後に呼ぶ)**:
   - 表の整合 (`check_areas`): 欄の型の集成体・区域の番号が表にあること、欄が位置の順で重ならず大きさに収まること、`Elems` の要素の大きさが 0 でなく len_off が 8 の倍数であること。型に現れる `ptr#k` の k が表にあること (`check_agg_ids`)。
   - MemLoad: 番地が `ptr#k` なら、区域の (off, 型) の欄があること。`Rec` は欄の型で読み、`ptr#j` の欄は `ptr#j` のまま (または `ptr` へ忘れて) 読む。`One(t)` は off = 0 で t。`Elems` は直には読めない。
   - MemStore: 同じ欄に、値の型が欄の型へ流れること (型なしの `ptr` を型つきの欄へは書けない)。
   - PtrAdd: 結果が `ptr#k` (k ≥ 1) のとき、番地が `Elems { elem, len_off }` の区域で k が `One(elem)`、番地が入れ物の位置 po の欄 (`mem.load` か `field`) から読んだ値、位置が `i * size_of(elem)` (size 1 なら i)、i と「同じ入れ物の po + len_off の usize の欄」の長さを照らす証拠がその PtrAdd を支配すること。証拠は `index.check i, len` か、`icmp.lt i, len` (と等価な向き) の分岐の、その辺だけから入るブロック (for 文が出す `while i < len` の本体)。結果が `ptr` なら忘れるだけ。
   - bitcast: `ref<T>` と `ptr#k` の相互変換は区域 k が `One(T)` のとき。
   - 間接呼び出し (calli・C のコールバック) は引数の区域を照らせない (署名の表 `sig#` は効果だけ) ので、`fnaddr` / `fnptr` の呼び先は引数・戻り値に型つきの `ptr#k` を持てない (verify.rs)。
   - 型の流れ (`flows_to`) を、引数・戻り値・ブロック引数・make/setfield・store・Some/Ok/Err の値に入れた。
5. **前提 (証明書に名前で載せる材料)**: `ptrcheck::PREMISE_BUF` = 「Buf の長さの不変条件 (alloc.raw.Buf と、その上の総称の std の関数: 見出しの長さ ≤ 容量 ≤ 確保した要素の数)」。見出しを作り保つ std のインスタンス (区域 0) は検算しない。前提に含まれるもの (検算器が見ないもの): ptr 欄・長さ欄への書き込みの組が保たれること、`i * size` が溢れないこと (i < 長さ ≤ 確保した個数から)、確保が生きていること (時間の安全は所有の注記の仕事)。
6. **型なしの Ptr の命令**: `ptrcheck::check` が数える (型なしの番地の MemLoad・MemStore・PtrAdd、型なしの ptr からの ref への bitcast、型なし → 型つきの bitcast)。`untyped_ops(m, f)` で関数ごとに引ける。`raw_allowed(f)` は origin が user でない (公理・下ろしの補助・std のインスタンス)。`DENY_UNTYPED_IN_USER` が true なら、利用者の関数に 1 つでもあると `UNTYPED_MARK` で始まる誤りで拒む。**今は false** (下ろしが利用者の関数を型つきで出していないので、true にすると全部落ちる)。符号 (E9073 などで拒む) への対応づけは cli.rs (触らない決まり) にあるので未配線。`全権の印` の関数は KIR に印がまだ無く (関数の帰属を持たない)、`Func` へ足す設計は未決定。

## 未着手 (下ろしが型つきで出す) と理由・案

利用者の承認が要る大きさなので、ここで区切った。測った事実 (`ksn kir` で `for x in v` を下ろした KIR): ヘッダの欄の読み (`mem.load.usize hdr +8`・`mem.load.ptr hdr +0`) と `mul.usize.wrap i, 8` の位置と `ptr.add` と `mem.load.u64` が並ぶ。今の検算の形 (見出しの欄 + while i < len) にそのまま合う。足りないのは「ヘッダの番地・要素の番地が型つきで流れてくる」こと。

必要な下ろしの変更と、決めてほしいこと:
- `lower_ty` / `conv_ref` (Vec・String・`&Vec`・`&mut Vec`・`&String`) を `ptr#H(T)` (H(T) = Rec{24: (0, ptr#E(T)), (8, usize), (16, usize)}、E(T) = Elems{T, 8}、O(T) = One(T)) にする。区域は `AggTab` に `areas` を持たせ、`Module { areas }` へ渡す (今は `areas: vec![]` を 2 か所で渡している)。
- 集成体 `fat` ({ptr, len}) と `vec` (値渡しの 24 バイト) は今は要素の型によらず 1 つで、ptr の欄が型なし。スライス (`for p in s.split(sep)`) の要素の読み書きを検算に入れるには、`fat` / `vec` を要素の型ごとの集成体に分ける必要がある (`m.aggs[..].name == "fat"` を見る箇所が検算器にも下ろしにも多い: `fat_ty`・Write・Net・Fs・Proc の検査など)。**これが一番大きい決定。** 代案: `fat` を分けず、ptr の欄は型なしのまま、読む側で `fat` の欄から作る番地を「型なし → 型つきの bitcast」(型なしの Ptr の命令) として数える (検算にならない形に残る)。
- `frame.bytes` (局所の Vec のヘッダ) の結果を型つき (`ptr#H`) にし、欄の読み書きが区域の欄に合うことを検算させる (今は frame.bytes の結果は `ptr` のみと verify が見ている)。Vec.new・push など std のインスタンスの戻り値・引数は、署名を型つきにして本体の中で型なし → 型つきの bitcast (std のインスタンスは `raw_allowed`) を置く。
- 型なしの命令を 1 関数ずつ減らす進め方にできる (関数ごとの数が指標。`untyped_ops`)。全部減ったら `DENY_UNTYPED_IN_USER` を true、G1 の欄を「検算 (前提つき: 区域 0・Buf の長さの不変条件)」に、guarantees.toml を直す (今は直していない。直すと嘘になる)。
- 全権の印の関数の印 (`Func` の属性) を KIR に足すか、パッケージの帰属を持たせるか。

## lock・hash

KIR の文面の版の行が `kir 1` → `kir 2` になったので、KIR の hash を持つ lock (`api.kir` など) は全部変わり、E9071 が広く出る (想定内。kasane.lock は書き換えていない)。

規則表 (spec/rules/kverify.toml) に ptrcheck の規則 (K14) はまだ載せていない。載せると `cert.rs` の `rules_hash` が変わり、全パッケージの kasane.lock が E9048 (規則の集合が違う) になる。検算を有効にする (`DENY_UNTYPED_IN_USER` を true にする) ときに載せ、lock の作り直しと合わせる。それまでは `spec/tools/check_all.py` の「規則を持たない kverify の部品」の例外に ptrcheck を入れてある。

## 検算器の行数

`python3 tests/kverify_lines.py`: 6,768 物理行 (起点 6,360 → +408。ptrcheck.rs 約 280、kir.rs の区域の型・文面・prune、verify.rs の流れ)。上限 1 万行。

## 検証

- 通した (dev-fast、slot2。ksn を直前に作り直してから): `cargo check` (既定・`--no-default-features --bins`・`--tests`)、`cargo test -p ksn-verify` (83 件。ptrcheck の試験 8 件を含む)、`spec/tools/check_all.py` (ptrcheck は検算を有効にするまで規則表に載せない例外にした。下の「lock・hash」)、certificate・kverify_parity・kverify_lowered・kverify_depth・lock_gate3 (全部通る)、examples/demo の `ksn test --both`・`ksn build --release` (証明書つき)、apps/shortener_https の `ksn build --release`、apps/csvtool の `ksn check`。
- kir_lower の `*_match_tree_walker` 4 件は落ちる。試験の入力 (CHECK_SRC など) が 2 つ以上の名前なしペイロードの列挙子を使い、検査器が E2088 で止まるため (C4 の移行漏れ。区域とは無関係。起点での再現は未確認)。kir_lower2・kir_native・kir_native_gaps の結果は本文の返り値を参照。
- **罠 (slot2 の共有)**: `ksn` の実行体は `~/ksn-target/slot2/dev-fast/ksn` を他の枝の cargo も上書きする。cargo は自分の木では最新と見て作り直さないので、par_test / cargo test が他の枝の ksn (E2093 など、この木に無い診断を出す) を使って大量に落ちる。`touch stage0/src/main.rs` して作り直した直後に回すと通る。
- **未検証**: 一式の par_test / run_tests.py、ui・apps・selfhost・examples の全 `check`・lock (E9071 は想定内)、`engine_compare`、docs (設計_KIR.md 7 章の版 `kir 1`・設計_信頼の変換.md の記述は直していない)、explain.rs の符号 (E9073 未定義)。ptrcheck の規則を満たす実プログラムは無く (下ろしが型を付けない)、試験は手書きの KIR (`ksn kir` が出す for 文の形を写したもの) だけ。

## 続き (2026-12-10): `fat`・`vec` を要素の型ごとに分け、ptr の欄を型つきにした

利用者の決定 (2026-12-10): 下ろしが型つきの ptr を出すために `fat`・`vec` を要素の型ごとの集成体に分ける (読む側で型なし → 型つきの bitcast を置く案は採らない)。この回で入れたもの:

1. **集成体の分割 (stage0/src/kir_lower_agg.rs)**: `fat` (`&str`・スライスの値) は `fat` = u8 の列 (`&str`・`&[u8]`)、`fat<i32>` などスカラーの要素ごと、`fat<?>` = 集成体・配列の要素 (ptr の欄は型なし)。`vec` (Vec・String のヘッダ) も同じく `vec` = u8 (`String` を含む)、`vec<u32>` など、`vec<?>` = 集成体の要素 (所有物を持つ要素は従来どおり `vec<#N>`)。型つきのものは ptr の欄が `ptr#k` (区域 k = `Elems { elem, len_off: 8 }`)。名前を見る箇所は `is_fat_name` / `is_vec_name` (`fat<`・`vec<` の頭) にし、`Lw::is_fat` / `fat_of_elem` / `fat_of_elem_src` を足した。「そのスライスの要素の型」が下ろしの側で分かる所 (配列・`sub`・`as_slice`・`&[T; N]`・static の配列・Debug / 等しさの補助関数) は要素の型から作り、文字列の補助は u8 の `fat` のまま。VM・LLVM・kir_exec の配置と意味は変えていない (名前でしか見ていない dbg.rs・ext.rs だけ直した)。
2. **型づけの後処理 (stage0/src/kir_ptrtype.rs、`legalize`)**: 下ろしは番地の命令を従来どおり `ptr` で出し、モジュールを作った直後 (中断する関数の変換・検査の前) にこの後処理が型を付ける。信頼しない (結果は検算器がもう一度見る)。
   - `field` の結果を欄の型に、`mem.load` の結果を見出しの区域 (`Rec`) の欄の型に、`borrow` の結果を元の型に合わせる。要素の列の番地への `ptr.add` の結果は `ptr#(要素 1 つ)` と推測し、検算器 (`ptrcheck::scan`、最初の誤りで止まらない版) が通さない推測は取り下げる。通らない読み書きは番地の区域を忘れる (`bitcast ptr#k → ptr`。型の流れと同じ向きで検算器は数えない)。
   - 型つきの値が型なしの引数・欄へ流れるのは型の流れで通る。型なしの値が型つきの欄・引数・戻り値・ブロック引数に入る所には `bitcast ptr → ptr#k` を置く (型なしの Ptr の命令として数える。これが下ろしがまだ型を付けていない所の目録)。型つきの値は、流れを許す命令 (make・setfield・call・ret・br・some/ok/err・field・ptr.add・mem.load/store・own/scope.end/carry/borrow) の外では先に忘れる。所有・借用の注釈の相手は値のまま (忘れると注釈が追う局所の値の名前が変わる)。
   - 局所の見出し (`frame.bytes` で +0 に型つきの要素の列の ptr を書くもの) は見出しの区域 `Rec {ptr#k, len, cap}` の番地に、1 つのスカラーだけ置く局所 (+0 を同じ型で読み書きするだけ) は `One(t)` の番地にする。`for x in v` (局所の Vec) の読みは、`mem.load` した len と ptr から `ptr.add` が `One(要素)` になり、`while i < len` の辺で検算を通る。
   - 区域の表は下ろし全体の `AggTab::areas` が持ち (`Module::areas` はその写し)、後処理が足した行は別のモジュールにも引き継ぐ。
3. **検算器の変更 (stage0/src/kverify)**: `ptrcheck::scan` (最初の誤りで止まらない版)・`make` の規則 (`slice_pair`)・`frame.bytes` の型つき (区域の配置がフレームの大きさに収まること)・bitcast の「区域を忘れる向き」(`ptr#k → ptr` を許す。数えない)・「大きさの分かる領域 (static.bytes・frame.bytes・null) の先頭を要素の列にする bitcast」を数えない。
   - **`make` の規則**: 型つきの要素の列の ptr (+0) と usize の欄 (長さ・cap) を持つ構造体 (`fat`・`vec` の形) を作る `make` は、(1) 大きさの分かる領域 (static.bytes・frame.bytes・null) の先頭と、それに収まる定数の長さ (と cap)、(2) 同じ値の欄を読み直した組 (複写)、のどちらかでないと型なしの Ptr の命令 1 つと数える。この規則が無いと、型つきの ptr と任意の長さの組が作れて、後の `ptr.add` の範囲の検算 (同じ入れ物の長さを使う) の前提が崩れる。

## 検証の結果 (2026-12-10 続き)

- 通した試験: `cargo test -p ksn-verify` (84)、fast 帯 (184 バイナリ、1539 通過)、kir_ptrtype・kir_lower・kir_lower2・kir_lower3・kir_native・kverify_*・certificate・check_borrow・check_diag の個別、`cargo check --release --no-default-features --bins`、`spec/tools/check_all.py`。
- 通らないもの (この枝の変更によらない): `ui_parity` は `kasane.lock` の ui_event のソースの hash 食い違い (E9022)。kir_lower・kir_lower2・kir_lower3・kir_native の数本は試験のソースが dev の E2088 (2 個以上の payload は名前つき) で `ksn run` から落ちる (kir_check_eq_and_is_true_match_tree_walker など)。
- 直した後始末: `[]` の空配列の fat を文脈の要素型にした (`&[]`・`[&str; 0]`)、`core.ptr.from_mut` と fs・net・dbg の `fat` の名前の照合を `fat<T>` に広げた、スライスの受け手 (`sort_by` など) の fat を要素型つきにした、枠の形 (`.poll`) にした後にもう一度 legalize する、借用の複製は型つきの番地の型を持ち越す (コピーの伝播が型を変えない)、型つきの null の bitcast を借用検査が null として読む。
- 試験の期待を新しい形に合わせた (kir_lower の `kir 2` 後の area 行、kir_lower3 の `struct vec<u32>`)。
- 検算器の行数 (tests/kverify_lines.py): 物理行 約 6.9 千 (上限 10000)。
- 影響: 全関数の KIR の文面に `ptr#k` が入るので、公開関数の KIR の hash が全部変わる (kasane.lock は書いていない。E9071・E9022 になる)。規則表 K14 は載せていない (rules_hash が変わるため)。
- 残り: 切り出し (`ptr.add(from)` と `len = end - from`) の証明、`&Vec`・`&String` の引数と参照の型つき化、集成体の要素の配列・Vec (`fat<?>`・`vec<?>`)、std の本体の型つき化、static.bytes から参照への bitcast、全権の印の属性、explain.rs の符号と cli の配線。ユーザー関数の型なし命令は 0 にならず、`DENY_UNTYPED_IN_USER` は false のまま (G1 も据え置き)。

## 続き (2026-12-10 その 2): 切り出し・事実の鎖・`&Vec`/`&String`・集成体の要素・全権の印・符号

起点は dev 9c768c60 を統合した 29e21463 (衝突は kir_exec の試験・kir_suspend の別名表・run_tests.py の 3 つ。両方の意味を残した)。

### 入れたもの

1. **大小の事実の鎖 (ptrcheck `Ctx::reach`)**: `index.check i, len` と条件分岐の辺 (usize の `<` `≤` `==`、`and` の真・`or` の偽の分解) から事実 `x ≤ y` / `x < y` を集め、`i < 同じ入れ物の長さ` を鎖 (`i < n ≤ len` など) で言う。辺の事実は、辺の先のブロックがその辺だけから (戻る辺を除いて) 入られるとき、その支配する範囲で成り立つ (従来の「入る辺が 1 本」より広い。事実に出る値は範囲の外で定義されるので範囲の中で変わらない)。`starts_with`・`ends_with` の形 (添字 j < n ≤ len) が通る。
2. **切り出し (`cut_ptradd`)**: 要素の列のまま `ptr.add(p, from * size)` する (結果の区域 = 元の区域) には、結果の使い道が `make(ptr, end - from)` の 1 つだけで、`from ≤ end ≤ 入れ物の長さ` が支配する分岐で言えること。この組は `slice_pair` が証拠として受ける。オフセット 0 の `ptr.add` は同じ番地 (添字の基点・組の複写を通り抜ける)。`s.sub(a, b)` が通る。
3. **見出しの複写**: 同じ見出しの記憶から、間に書き込み・呼び出しを挟まずに読んだ ptr と長さ (と cap) の組を `make` の証拠に足した (`as_str` の形)。
4. **static.bytes → 参照の bitcast**: 領域が参照先の型の大きさ以上なら範囲の内 (数えない)。`&b'-'` などのリテラルの参照。
5. **局所の枠の型づけ (`kir_ptrtype::type_frames`)**: 読み書きがすべて定数の位置のスカラー・型なしの ptr で、重ならず枠に収まるなら、その配置の `Rec` の番地にする (タプル・複数の変数をまとめた枠)。csvtool の `mem.load/store<-frame` 約 700 が消えた。
6. **`&Vec<T>`/`&mut Vec<T>`/`&String` の引数 (item 2)**: T が型つきにできる要素 (スカラー・構造体・タプル・列挙。配列の要素は除く) なら、引数の型を見出しの区域の番地 `ptr#H` にした (`kir_lower_coll::sig_ty`・`AggTab::hdr_ptr`)。呼び出しの引数の型の照合は番地どうしを許し (`ty_ok`)、区域の食い違いは後処理 (`coerce`) が揃える。番地を取る関数 (fnaddr・fnptr の呼び先) は型つきの引数を持てないので、入口で `bitcast ptr → ptr#k` に直す (`forget_address_taken_params`。その関数で数える)。
7. **集成体の要素の fat/vec (item 3)**: `typable_elem` に、大きさのある構造体・タプル・列挙 (配列を除く) を足した。`fat<名前>`・`vec<名前>` の ptr の欄が要素の列の区域になり、`ptr.add` の結果は `One(agg)`、`bitcast ptr#k → ref<agg>` が通る。所有物を持つ要素の `vec<#N>` は従来どおり型なし。
8. **全権の印の属性 (item 5)**: `Func::full_power` (文面 `power=full`)。`unsafe` のブロックを持つ利用者の関数に下ろしが付ける (`const_eval::has_unsafe`)。`raw_allowed(f)` は `origin != user || full_power`。`origin != user` の代用をやめた。印は申告 (検算器は信じる)。証明書の前提の欄への載せ方は未着手。
9. **符号 (item 6)**: explain.rs に E9073 (利用者の関数に型なしの Ptr の命令が残る。処理系の不具合として報告を求める)、cli.rs の `lowering_report` で `UNTYPED_MARK` を含む理由を E9073 にする。`DENY_UNTYPED_IN_USER` が false の間は出ない。
10. **目録**: `KSN_UNTYPED_STATS=1` 関数ごとの数、`=2` 利用者の関数の本体、`=3` 命令ごとの内訳 (`UOP <起源> <関数> <命令> <-番地の出どころ>`)。`ptrcheck::scan_ex` が内訳の材料。

### 続き (2026-12-10 その 3: 仕上げと残り)

- 追加: 所有する要素の vec<#N> の ptr 欄を型つきに、type_ref_casts と rec_is_agg (ref<構造体> と Rec の区域の相互の bitcast)、ブロック引数の型づけ、型つき ptr から ref への coerce、見出し複写の組 (ptr/len/cap を同じヘッダから間に書き込みなしで読む) の規則。
- 型つき化で壊れた下ろしを直した: 同じ区域の ptr#k どうしの bitcast を検算器で許す、kir_debug・メソッドの受け手・fs/proc の出力・クロージャの引数・core.mem の &mut を ptr#k に対応 (is_ptr / ty_ok)、fat<fat> と fat<?> の食い違いは typable_elem から fat 系を外して揃えた。asshared の診断に型と集成体名を足した。
- DENY_UNTYPED_IN_USER は false のまま。K14 は未追加 (追加すると rules_hash が変わり全 lock が E9048)。G1 も未変更。理由: 利用者の関数に型なしの命令が 1252 関数に残る (窓の探索ループ find/split/contains の不変量・桁あふれなし、trim の x-1<x と phi 帰納、heap.alloc の緩衝の型づけ、型の混ざったブロック引数、std 関数の型づけ未着手)。csvtool の最後の測定: mem.load<-ptr.add 270、mem.load<-param:ptr 250、mem.store<-param:ptr 205、make<-Bitcast 170 ほか。全パッケージの再測定は未実施。
- 試験: ksn-verify 89 通過、kir_ptrtype 3、kverify_depth/lowered/parity 通過、kir_native_gaps6 他の fast の失敗は直して再実行で通過。残る失敗は既知: E2088 の試験入力 (kir_native の llvm_build_debug…、kir_lower の ieq、kir_lower2 の kir_agg* 系)、ui_parity は kasane.lock の stdlib 前提 (E9048。lock は書き換えない指示のため未更新)。

## 続き (2026-12-10 その 4): 全パッケージの再走査と根の撤去 (a)〜(e) の一部

### 目録の取り方

`KSN_UNTYPED_STATS=3 ksn build` (build が通らないパッケージは `ksn test`) をパッケージごとに新しい `KSN_CACHE_DIR` で走らせ、`UNTYPED <起源> <関数> <数>` と `UOP <起源> <関数> <形>` を集計した (`cache hit` だと目録が出ないので、キャッシュ置き場を毎回消す)。走査の対象は apps・examples・ui・selfhost・stage0/tests/data (kasane.toml のあるもの) の 69 パッケージ。bench の参照解 (kasane.toml が無い .ksn) と stdlib (origin = std。利用者の関数ではない) は数えていない。`rc 1` のパッケージ (selfhost/fmt・resolve・types・lower 系の一部、ui の一部、stage0/tests/data の多く) は kasane.lock の stdlib 前提 (E9048) などで build が止まり、止まる前に下ろせた分の数しか出ない (過小)。同じ ui の関数が ui/kasane 系の複数パッケージに重ねて出るので、数は「関数×パッケージ」の延べ。

### 基準 (この回の最初。先端 3901c389)

利用者の関数 862 本、型なしの命令 5092 個。形ごと (上位):

| 数 | 形 |
|---|---|
| 1035 | mem.load<-ptr.add (要素・窓の探索ループの読み。添字 < 長さが言えない) |
| 694 | make<-Bitcast (型なしの ptr から作る組。String の複製・切り出し・trim) |
| 425 | mem.load<-field (チャネルの状態 `Sender`/`Receiver` の `ptr` 欄の先の欄の読み。todo・shortener の pool) |
| 282 | bitcast ptr->ptr#k <-ptr.add |
| 239 | ptr.add<-mem.load |
| 192 | mem.store<-ptr.add |
| 176 | bitcast ptr->ptr#k <-borrow |
| 174 | mem.load<-Bitcast |
| 163+163 | ptr.add<-HeapAlloc / bitcast ptr->ptr#k <-HeapAlloc (確保した緩衝のコピーのループ) |
| 155 | make<-field |
| 145 | bitcast ptr->ptr#k <-mem.load |
| 140+133 | bitcast ptr->ref<agg> <-field / <-ptr.add |
| 76+69 | mem.load / mem.store <-param:ptr (ブロック引数が型なしに落ちたもの) |

パッケージ別の上位: selfhost/driver 1299、apps/todo 635、examples/shortener 454、selfhost/emit 372、apps/wiki 305、apps/csvtool 290。

### 直した根

1. **(c) ブロック引数の型 (kir_ptrtype `retype`)**: ループで持ち回す見出しの番地は、引数どうしが輪になるので「どの入り口も同じ型」を求める従来の判定が自分自身で食い違って型なしに落ちていた。型なしの引数を「未定」から始めて、入り口の型の合流 (一致か食い違い) を変わらなくなるまで回す形にした。信頼しない側の推測で、検算器が型の流れを見直す。
2. **集成体 1 つの区域 (`One(agg)`) の読み書き**: `Vec<String>` などの要素への `ptr.add` の結果は `One(agg)` だが、そこから欄を読むには見出しの区域 (`Rec`) が要る。`One(agg)` ⇔ 同じ配置の `Rec` の bitcast を検算器 (ptrcheck `one_rec_pair`・verify.rs の bitcast) が、欄ごとの型が同じと確かめたときだけ通す。下ろしの側 (`rec_views`) は読み書きの前にその見方を置き、同じブロックの同じ番地は使い回す (読んだ ptr と長さの組が同じ入れ物からと分かるように)。型つき化した後の `retype` を毎回走らせ、借用の複製・読みの結果の型を行き渡らせる (`type_ref_casts` の後の再推測)。
3. **(d) 窓の探索・走査ループ (kir_lower_for / kir_lower_str)**: `for c in s.chars()` を `i == len` で抜ける形から `i < len` で続ける形にし、2〜4 バイトの読みと chars の `next`・`split_once`・`starts_with`・`ends_with`・`find`・`split_at`・`split` の窓の比較の読みは `load_byte_checked` (添字 < 長さを分岐で確かめてから読む。外れたら 0 で、正しい UTF-8・`i ≤ len` の下では起きない) にした。`checked_slice` (`from ≤ end ≤ len` を分岐で確かめてから `ptr.add(from)` と `len = end - from` を作る。外れたら空) を `trim`・`trim_start`・`trim_end`・`strip_prefix`・`strip_suffix`・`split_once`・`split_at`・`split` の片に使った。分岐の辺の事実が、検算器の「添字 < 長さ」「切り出し」の規則 (`reach`・`cut_ptradd`) をそのまま満たす。
4. **(e) trim の `x - 1 < x`**: 末尾を削るループは `j - 1 < len` が帰納でしか言えないので、`load_byte_checked` の確かめで読む形にした (算術の証明を足さない)。長さ 0 (と cap 0) の組は、どの番地とでも組める証拠として `slice_pair` が受ける (`checked_slice` の「外れたら空」の側。要素が 1 つも範囲に入らない)。
5. **(b) `heap.alloc` の緩衝**: 確保したばかりの 1 バイト要素 (u8・i8) の列 (`heap.alloc n` / `heap.alloc.lim n` の結果を要素の列にする `bitcast ptr → ptr#k`) は、どのビット列も正しい要素なので型なしの Ptr の命令に数えない (検算器 `fresh_alloc_elems`)。範囲は `ptr.add` の添字 < n (確保のバイト数。分岐の辺の事実)・`make` の長さ (と cap) ≤ n で見る。切り出しは通さない。下ろしの側 (`type_allocs`) は、`coerce` が組の ptr の欄へ置く型つきの番地を確保の直後に置き直し、コピーの書き込み先の `ptr.add` の基点にする。`String::from`・`clone`・`try_clone` のコピーのループが通る。
6. 検算器の試験: `one_agg_and_its_rec_cast_both_ways`・`fresh_alloc_copy_needs_the_size_fact` を足した (`-p ksn-verify` 91)。

### 再走査 (この回の最後。split・chars_next・checked_prefix を入れた実行体)

利用者の関数 289 本 (基準 862)、型なしの命令 1254 個 (基準 5092。25%)。**0 には届かない。`DENY_UNTYPED_IN_USER` は false のまま。** 形ごと:

| 数 | 形 | 次の手 |
|---|---|---|
| 425 | mem.load<-field (チャネルの状態。todo・shortener・threads の pool の `send`/`recv`/`drop_end` の展開) | 下の「チャネル」 |
| 140 | bitcast ptr->ref<agg> <-field (`Box<T>`・`Option<Box<T>>` の中身。selfhost の木、ui) | `Box<T>` の欄を `ptr#One(T)` にする (`lower_ty` の Box) |
| 124 | mem.load<-Bitcast | `fat<?>`・`vec<?>` (配列・fat・vec を要素に持つ列) の読み。下の「要素が fat / vec / 配列」 |
| 80 | bitcast ptr->ref<agg> <-ptr.add | 同上 (要素の番地 → 参照) |
| 74 | bitcast ptr->ptr#k <-Bitcast | 同上 |
| 70 | ptr.add<-mem.load | 同上 (`ptr` 欄が型なしの列からの `ptr.add`) |
| 49 | make<-Bitcast | 同上 (型なしの ptr から作る組) |
| 45 | bitcast ptr->ptr#k <-mem.load | 同上 |
| 40+29+16 | mem.store<-HeapAlloc / mem.store<-ptr.add / bitcast ← HeapRealloc | クロージャ・スレッドの環境 (`heap.alloc` した環境へ捕捉値を書く)・`Vec` の再確保 |
| 33 | ptr.add<-frame | 局所の配列の要素 (frame.bytes の枠に配列を置く形)。枠を `Elems` にして長さを持つ入れ物を作る必要がある |
| 11+5 | ptr.add / mem.store<-call:ksn.thr.ent | スレッドの入口の環境 |

パッケージ別 (基準 → 最後): selfhost/driver 1299 → 167、apps/todo 635 → 288、examples/shortener 454 → 281、selfhost/emit 372 → 約 30、apps/wiki 305 → 11、apps/csvtool 290 → 6、selfhost/effects・borrow・lower 各 204 → 16、apps/notes 169 → 14。0 本のパッケージ: csvtool 以外にも selfhost/probes 系・examples/realtime など。

### 残り (次の手)

1. **チャネル (425 個、最大の根)**: `kir_lower_chan.rs` の `send`・`recv`・`drop_end` はチャネルの状態 (ヒープ 184 バイト) を利用者の関数の中で `mem.load/store` の定数オフセットで読み書きする。案 A: `Sender`/`Receiver` の欄 `state` を状態の `Rec` の区域の番地 (`ptr#C`) にして、`channel()` の `heap.alloc 184` の直後の bitcast (確保のバイト数が `Rec` の大きさ以上で、欄が bool 以外のスカラー・型なしの ptr だけなら、確保したばかりの記憶はどの欄も正しいので数えない規則を `ptrcheck` に足す) で作る。緩衝 (`buf` @0) は `ptr` のまま (要素の枠の幅が 8 の倍数で型がまちまちなので、`ptr.add buf` は型なしで 1〜2 個/操作残る)。案 B (確実に 0 にできる): `send`/`recv`/`drop_end` を要素の型ごとの補助の関数 (`ksn.chan.send.<T>` など、origin = rt の gen 関数) へ出し、利用者の関数は `call` だけにする。補助は `raw_allowed`。`ksn.chan.grow`・`ksn.chan.rt.*` と同じ置き場 (kir_lower_chan.rs 末尾の「補助の関数」) に足せる。案 B の方が軽く、健全性の説明も要らない (補助は公理として申告される。G2 の葉に chan を足す必要の有無は要確認)。
2. **要素が fat / vec / 配列の列 (`fat<?>`・`vec<?>`。約 500 個)**: `typable_elem` (kir_lower_agg.rs) が配列・fat 系の要素を型つきにしない (置き場ごとに幅が違う・名前の食い違いで 1 度外した)。`Vec<&str>`・`Vec<String>` (String は構造体なので型つき)・`&[&str]` が主。`fat` を要素にする列は `fat<fat>`、`vec` を要素にする列は `vec<vec>` とし、`conv(e)` がスカラーだけ返す呼び出し元 (`Src::Slice(e) => conv(e)` の形、`slice_sub`・`kir_lower_coll.rs` の `fat_of_elem` の None の経路) を洗って、同じ要素の型に対して常に同じ名前になるようにする。食い違いが 1 か所でもあると `fat<fat>` と `fat<?>` が混ざって「型の食い違い」になる (前の回に外した理由)。
3. **`Box<T>`・`Option<Box<T>>` の中身 (140+)**: 欄を `ptr#One(T)` (T が `Rec` にできる構造体なら `rec_views` が見方を足す) にする。`Box::new` の確保 (`heap.alloc size_of(T)` → bitcast) は「確保したばかりの記憶に `One(T)` を置く」規則 (確保のバイト数 ≥ T の大きさで、T の欄がスカラー・型なしの ptr だけ。T が所有物を持つ欄 (型つきの ptr) を持つ場合は確保直後は未初期化なので `One` にできない → 先に store する形が要る) を `ptrcheck` に足す。
4. **ptr.add<-frame (33)**: 局所の固定長配列 (`[T; N]`) を frame.bytes に置く形。`Area::Elems` は長さを入れ物の欄から読む前提なので、定数長の枠用の区域 (`Fixed { elem, n }`) を足して、`ptr.add` の添字 < n (定数) を辺の事実から言う。
5. **クロージャ・スレッドの環境 (40+16+16)**: `heap.alloc` した環境へ捕捉値を `mem.store` する形。環境の配置から `Rec` を作り (欄 = 捕捉値の型)、確保直後の bitcast を「確保したばかりの `Rec`」(1 の案 A と同じ規則) にする。入口側 (`ksn.thr.ent` の戻り値) は環境の型つきの番地を受ける署名にする。
6. **build が止まるパッケージの数え直し**: selfhost の一部 (fmt・resolve・types)・stage0/tests/data の多くは kasane.lock の stdlib 前提 (E9048) で build が止まり、数が過小。lock の更新後にもう一度走らせる (走査の手順は上の「目録の取り方」)。bench の参照解 (kasane.toml が無い .ksn) は `ksn check --json` の下ろし経路に載せていない。

### 規則表・保証台帳に入れる文面 (入れていない。lock の更新段で)

`DENY_UNTYPED_IN_USER` を true にするとき、spec/rules/kverify.toml の末尾に次の行を足す (rules_hash が変わるので、全 lock が E9048 になる。lock の作り直しと同じ段で):

```toml
[[rule]]
id = "K14"
name = "型つきの Ptr (ptr#k) の mem.load・mem.store・ptr.add・参照との bitcast・要素の列の組を作る make は、区域の表 (Module::areas) の欄の型と範囲に合う。範囲は index.check と分岐の辺の事実の鎖 (添字 < 同じ入れ物の長さ。確保したばかりの 1 バイト要素の列は添字 < 確保のバイト数) で読み取れる。型なしの Ptr の命令は、公理 (下ろしの補助・標準ライブラリのインスタンス) と全権の印 (power=full) の利用者の関数にしか置けない"
code = "E9073"
file = "stage0/src/kverify/ptrcheck.rs"
sym = "pub fn check"
```

spec/guarantees.toml の G1 の `strength.stage5` は、`DENY_UNTYPED_IN_USER = true` になった後の値「検算 (前提つき: 区域 0・Buf の長さの不変条件。型と範囲だけ) + 前段 (借用の時間の安全とデータ競合)」のまま (今の文面が既にその値。「型つきの Ptr を入れない場合は前段のまま」の句は、true にする段で外す)。`spec/tools/check_all.py` の「規則を持たない kverify の部品」の例外から ptrcheck を外す。

### この回の検算器の規則の追加 (健全性の覚え書き)

- `One(agg)` ⇔ `Rec`: 区域の欄の位置・型が集成体の定義と一致するときだけ (`rec_is_agg`)。
- 確保したばかりの 1 バイト要素の列: 要素が u8・i8 のときだけ。bool・列挙は不正なビット列があるので対象外。ptr の欄を持つ要素は対象外 (1 バイトなので持てない)。`heap.alloc n` の n は確保の要求バイト数なので、要素数 = n。失敗 (null) は他の ptr と同じく実行時に落ちる (型は範囲の内の読み書きしか言わない)。
- 先頭の組 (`checked_prefix`): ptr は入れ物自身の ptr (オフセット 0)、長さは `n ≤ 同じ入れ物の長さ` が辺の事実から言えるもの (長さの欄の読みそのものは複写の規則 = 間に書き込みがないことで見る)。cap を持つ組には使わない。
- 長さ 0 (と cap 0) の組: どの番地とでも組める。

## 続き (2026-12-10 その 5): dev の取り込み・切り出しの外れの意味・チャネルの補助への切り出し

### 取り込み (dev 21d36f5f)

衝突は Module のリテラル (dev の `trust`・`owners` と、この枝の `areas` の両方を残す)・kverify/lib.rs の `pub use` (`ptrcheck` と `trust`)・spec/tools/check_all.py の部品の例外 (`kir_intrinsics`・`trust` と `ptrcheck`)・tests/run_tests.py (dev の並びに合わせた)。dev 側の試験の kir 文面 (`kir 1`) は、この枝の版 2 の読みに合わせて直した (arith.rs・trust.rs・lockapi.rs の試験)。kir_exec の `Ty::Ptr` の合わせは `Ty::Ptr(_)` にした。

### 切り出しの確かめが外れたとき (0 を読む・空の組を返す) の意味

`load_byte_checked` (外れたら 0) と `checked_slice`・`checked_prefix` (外れたら空) を使う所を全部見直した (kir_lower_for.rs・kir_lower_str.rs)。結論: 意味は変わらない。外れる入力が利用者から入る所は無い。

- 添字・範囲はどれも下ろしが走査の中で作る値で、利用者が渡すものではない。`trim` 系の `start`/`end` は `i < len` / `j > start` の走査で決まるので `start ≤ end ≤ len`。`strip_prefix`/`strip_suffix` は `starts_with`/`ends_with` が真 (= `pat.len ≤ len`) のときだけ切る。`split_once`・`split`・`find` は `i + sep.len ≤ len` を確かめた上で `k < sep.len` の間だけ読む。`chars` の 2〜4 バイトの読みは先頭バイトが示す幅に対して、`&str` の不変条件 (正しい UTF-8) の下で `len` 以内。
- `&str` は安全なコードでは `core.str.from_utf8` の検査を通ったバイト列からしか作れない (spec/stdlib に from_utf8_unchecked 相当は無い)。正しい UTF-8 では先頭バイトの幅だけ後ろに続きがある。
- 利用者が渡す添字を取るのは `split_at(m)` だけ。これは `m ≤ len` (`&str` は境界も) を先に分岐で確かめて、外れたら `None` を返す (元からの仕様)。その確かめの後で `checked_prefix`・`checked_slice`・`load_byte_checked` を呼ぶので、中の外れの枝は到達しない (`m ≠ len` かつ `m ≤ len` なら `m < len`)。利用者の添字が黙って 0/空になる道は無い。`s[a..b]` の添字つきの切り出しはこの片を使っていない (従来の添字検査 = panic のまま)。
- 万一外れても (到達しない枝)、メモリは範囲内のままで、0 を読む・空を返すだけ。以前は範囲外を読んでいた所なので、安全側に変わる。

### 直した根 (その 5)

1. **(a) チャネル**: `kir_lower_chan.rs` の `send`・`recv`・`drop_end`・`clone`・`close`・`channel()` を、補助の関数 (origin = rt、gen の表には載せない非 gen の通常の関数。uses・panic は元の利用者の関数が直に呼んでいた公理・gen の補助 (`ksn.chan.rt.*`・`wait`) と同じ扱いで、`new` だけ `uses [alloc]`) への `call` にした。要素の型ごと: `ksn.chan.send.<T>(st, v)`・`ksn.chan.recv.<T>(st)`・`ksn.chan.slot.<T>(st, i)` (所有物の残りを 1 つずつ解放するための読み)。型によらない: `dec.s`/`dec.r` (本数を減らして「両方 0 か」を返す。待っている受け手を起こしてロックを外す)・`inc.s`/`inc.r`・`head`・`len`・`closeq` (ロックを取り、ほかに受信側があるかキューが空かを返す。ロックは持ったまま)・`new(limit)`。本体は元の `Lw` の命令列を `Fb` へ移しただけで、ロック・待ち・起こしの順序は同じ。補助は呼ばれたものだけ `finish` が作る (`SPECS` に登録した仕様から)。起点の `std.sync` の効果・panic の申告は元のまま (補助は gen でないので、呼び出し元の uses・panics の包含は呼び先の宣言どおりに検算器が見る: 補助の uses は `[]`、`new` は `[alloc]`)。型なしの記憶域の命令は補助の中にだけ残る (origin = rt。`raw_allowed`)。
2. **ptrtype の見方の取りこぼし**: `rec_views` (`One(agg)` の番地の読み書きを同じ配置の `Rec` の見方へ移す) が、型が行き渡った後に `One(agg)` になった番地を見逃していた (最後の `retype` の後に 1 回だけ見直す。`Vec<String>` の要素を `as_slice().get(i)` で読んで `&str` にする形などで、`mem.load<-Bitcast`・`make<-Bitcast`・`ptr#k<-mem.load` が連鎖して残っていた)。型を忘れるだけの `bitcast ptr → ptr` の元の型つきの番地から見る分も足した (忘れる向きは範囲の内で、型は強くなるだけ)。
3. **(c) `Box<T>`**: 中身が構造体・タプル・列挙型 (Vec・配列・fat・dyn でない) の箱は ptr の欄を `ptr#One(T)` にし、`Box.new` は補助 `ksn.box.new.<T>(v)` (確保して書き、`ptr#One(T)` を返す。`uses [alloc]`) にした。参照にする bitcast は型つきの番地からなので型なしの命令にならない。ただし再走査の数では箱の寄与はごく小さかった (後述の bref の方が大きい)。

### 再走査 (その 5。dev-fast の実行体、67 パッケージ)

| | 利用者の関数 | 型なしの命令 (全パッケージの延べ) | 関数の鍵で重複を除いた形の数 |
|---|---|---|---|
| 前回の最後 | 289 | 1254 | - |
| (a) チャネル後 | 277 | 667 | 428 |
| (a)+Box 後 | 275 | 663 | 424 |
| rec_views の見直し後 | 234 | 443 | 284 |

形ごと (重複を除いた 284 の内訳、上位):

| 数 | 形 | 次の手 |
|---|---|---|
| 80 | bitcast ptr->ref<agg> <-field | `Option<&T>` の `bref` (番地 1 つの組。pointee ごとの型が無い)。`bref<#T>` を `ptr#One(T)` にする。作る所 (`kir_lower_agg.rs` の `bref()` 2 か所・`kir_lower_enum.rs` の `Some(&x)`・`match_ref_option`・`kir_lower_coll.rs` の `pick_elem`)・名前で見る所 6 か所 (`== "bref"`) が要る。Vec・String・スカラー・組を指す bref は従来どおり型なし。 |
| 33+27+19+8+8+4 | ptr.add<-frame / mem.store<-ptr.add / bitcast ptr->mutref<agg> <-ptr.add / ref<usize>・ref<f32> | 局所の固定長配列 (frame.bytes の枠)。`Area::Fixed { elem, n }` が要る。 |
| 14+12 | ptr.add<-Bitcast / ptr#N<-Bitcast (ui の `Tree`・`batch_rects`) | 配列・fat を要素にする列 (`fat<fat>`)。下を参照。 |
| 11 | bitcast ptr->ptr#N <-HeapRealloc (`read_text` 系) | `std.fs.read_to_end` の下ろし (`kir_lower_fs.rs` の `read_fd_to_end`・`own::reserve`) が利用者の関数に展開される。子の `Lw` で補助の関数に出す (`trampoline` の `Lw::new` の形が使える) か、`Fb` で書く。 |
| 11+5+6+4 | ptr.add<-call:ksn.thr.ent 他 | スレッドの環境 (確保した環境へ捕捉値を書く)。 |
| 9+8 | ptr.add<-field 他 (json.write) | json の木 (`Vec` の要素が enum)。bref と同根。 |

0 には届かない。`DENY_UNTYPED_IN_USER` は false のまま。

### 試したが外したこと

- 配列・fat を要素にする列 (`fat<fat>`・`vec<fat>`): `typable_elem` から `!is_fat_name` を外すと、`[[u64; 2]; 2]` の配列の配列 (`vm_lower_arrays::array_copy_into_nested_elements`) で `asshared の被演算子は mutref で、指す先が同じはず (mutref<fat<fat<u64>>> と ref<fat<?>>)` の食い違いが出る。配列の値は `fat` (`{ptr, len}`) で、要素の型の側 (`lower_ty` の `[T; N]` = `Array` の集成体) と式の側 (局所の配列 = `fat`) で同じ要素が別の名前になる。直すには配列の要素の写し (`fat_of_elem_src`・`lower_ty` の `&[T; N]`・`Src::Array`) を「配列の要素 = その配列の fat」にそろえる必要がある。取り入れていない (前回と同じ理由)。

### 規則表・保証台帳 (K14・G1)

入れていない (rules_hash が変わり全 lock が E9048 になるため)。文面は上の「規則表・保証台帳に入れる文面」のまま。

### 順序の注意 (チャネルの補助)

補助の組み立て (`chan_lower::pre_finish`) は `thread_lower::finish` より前に呼ぶ。スレッドの補助 (`ksn.thr.run_one` など) は、呼び先に `ksn.chan.rt.*` が見えたときだけ作られる。補助へ出したあとは、`ksn.chan.rt.wait` を呼ぶのが補助の中だけになるので、順序を逆にすると `run_one` が無いままネイティブの下ろしが「呼び先 ksn.thr.run_one は未対応」で退避する (rt_semantics・lock_v4 の `recv` の試験で出て、直した)。

### 検証 (その 5)

`--tier fast --profile dev-fast` の 1 回: 1582 passed、失敗は lock_v4・rt_semantics (上の順序の不具合。直して再実行して通った)・ui_parity (lock 待ち。直さない)。cargo check (既定・`--no-default-features --bins`・`-p ksn-verify`)・`-p ksn-verify` の単体 100・`spec/tools/check_all.py` は通った。

## 続き (2026-12-10 その 6): bref の型つき化・固定長配列・スレッドの環境・realloc

### 数え方の変更

`KSN_UNTYPED_STATS` の目録は、unsafe を持つ全権の関数 (`full_power`。型なしの Ptr の命令を置ける) を `UserFull` と出し、`User` に数えない。前回までの「利用者の関数」の数はこれを含んでいたので、下の表の最初の行 (443) はそのまま、2 行目以降は全権の関数を除く (除いた分は ffi.ascending の `core.ptr.read` など数個)。走査は 67 パッケージ・dev-fast の実行体。

### 再走査の推移 (利用者の関数の型なしの命令 延べ / 関数 / 関数の鍵で重複を除いた形の数)

| | 命令 | 関数 | 形 |
|---|---|---|---|
| 開始 (前回の最後) | 443 | 234 | 331 |
| bref#N (構造体・タプル・列挙型を指す Option<&T>) | 316 | 135 | 231 |
| Area::Fixed (局所の固定長配列) | 250 | 116 | 165 |
| 全権の関数を除く + 枠への直の読み書き | 228 | 111 | 143 |
| スレッドの補助・大域の Rec・Vec ヘッダの bref・realloc | 173 | 90 | 91 |
| One(agg)⇔Rec の flow 直結 | 99 | 46 | 65 |

最後の 99 個・46 関数・65 形が今の残り。`DENY_UNTYPED_IN_USER` は false のまま。

### 直した根 (その 6)

1. **bref の型つき化**: `Option<&T>` の `bref` を、指す先が構造体・タプル・列挙型・Vec/String のヘッダのとき `bref#N` (番地の欄 `ptr#One(T)`) にした (`AggTab::bref_to`・`is_bref_name`)。作る所 (`lower_ty` の `Option<&T>` と `pay_of`・`pick_elem`・`Some(&x)`) と名前で見る所 (`is_bref_name`) をそろえた。`Some(&x)` は参照から欄の型へ直に bitcast する。`match_ref_option` の bref (Option 自身の番地) とスカラー・`&str` を指す bref は型なし (`bref`) のまま。
2. **局所の固定長配列**: 区域 `Area::Fixed { elem, n }` (kverify/kir.rs。文面は `area#K fixed <型> <個数>`)。検算器 (ptrcheck): `frame.bytes` の大きさ ≥ n × 要素の大きさ。`ptr.add` の結果は `One(elem)` で、位置が定数なら要素の大きさの倍数で n 個の内、定数でなければ `index_of` で添字を取り添字 < n (分岐の辺の事実。上限は定数 ≤ n)。直の読み書き (`field_of`) は定数の位置が要素の大きさの倍数で n 個の内。先頭の要素への参照 (bitcast)・同じ要素の列 (`fat` の ptr の欄) への読み替え (`fixed_elems_pair`。領域の先頭のときだけ、verify.rs と ptrcheck の両方) を通す。型づけ (`kir_ptrtype::type_fixed_frames`) は枠の使い道が「定数・変数の位置の ptr.add とその結果の要素への参照・読み書き」「先頭の要素への参照」「fat の組を作る make」「枠そのものへの定数の位置の読み書き」だけのものに付ける。通らない所は `repair` が取り下げる。`coerce` は make の ptr の欄へ Fixed → Elems を直に bitcast する (忘れて作り直すと型なしの命令になる)。単体の試験 `fixed_frame_array_needs_const_in_range_or_a_branch_fact`。
3. **realloc**: `fresh_alloc_elems` を `heap.realloc`・`heap.realloc.lim` の結果にも掛けた (要求バイト数 size までのどのビット列も正しい 1 バイト要素の列。範囲は heap.alloc と同じく添字 < size)。`reserve` が広げた緩衝を見出しの ptr 欄へ書く bitcast が型なしにならず、read_text 系 (`read_to_end`) が 0 になった。補助の関数へは出していない。
4. **スレッド**: 項目の書き込み (tag・取り込み値・深さ) を `ksn.thr.fill.<key>[.d]`、結果の読みを `ksn.thr.res.<型>` (どちらも origin = rt の補助。uses は `[]`・panic なし。呼び先は `ksn.thr.ent`) に出した。呼ぶ側は call だけ。
5. **大域の領域 (static の Atomic・Mutex)**: `global.bytes` を、読み書きの欄が決まる関数 (origin ≠ rt) で `Rec` の番地にし、`ptr.add` の定数の位置の結果 (欄 1 つの `One`) を検算器 (`elem_ptradd` の Rec の枝) が通す。`global.bytes` の型は `ptr#k` でもよい (verify.rs・kir の文面の読み)。origin = rt の補助の本体は公理の表の hash に入っているので型づけで書き換えない (書き換えると `ksn.thr.release` の hash が合わず、ネイティブの下ろしが退避して VM の束に落ちる。chan_bounded の `drop_receiver_while_blocked` が VM の協調実行で止まらなくなって見つかった。直して通った)。
6. **flow の直結**: `kir_ptrtype::flow` が、`One(agg)` ⇔ 同じ配置の `Rec` の間は忘れる bitcast を挟まず直に読み替える (ブロック引数・戻り値・呼び出しの引数。`one_rec_pair` が検算器と同じ判定)。Vec のヘッダの番地を渡す形が 0 になった。

### 残り (99 個・46 関数・65 形)

| 数 | 形 | 次の手 |
|---|---|---|
| 12+8+8+… | 列挙型のペイロードの欄への参照 (`ptr.add` で欄の番地 → `bitcast ref<T>`): json.write・ui.event.route/replay・ui.render.batch_* | **判断が要る**。検算器だけで型つきにするには、番地を作る所が「その列挙子の tag を確かめた枝の中」であることを言う規則 (tag を読んだ値と欄の読みが同じ入れ物か、間に書き込みがないか) が要る。重なる欄がすべて int/float なら tag なしでも範囲の内だが、json の `Bool(bool)` のように +8 に bool の列挙子がある型は通らない。もう 1 つは補助の関数 (`ksn.pay.ref.<型>.<位置>` で origin = rt) に出す案: 呼ぶ側の raw は 0 になるが、tag の確かめは下ろしの責任のまま公理に移るだけ。今回は入れていない (ユーザーの判断待ち)。 |
| 7 | `Vec<Option<T>>` の要素 (ui.state.Arena.get_mut・Tree.commit): 要素が `Option` で区域の要素にできない | `typable_elem` に Option を足す (Option の配置を `Rec` にする) か、`Arena` を Kasane 側で書き換える |
| 4+2+1.. | `csvtool.agg.parse_num` ・`parse.lex.number`・`parse.lex.last`・`parse.cur.peek`・`fmt.def_range` などの切り出し・窓 (`make<-param:ptr#1`・`mem.load<-Bitcast`) | ブロック引数で持ち回した ptr と長さの組の `make`・読みの証拠 (`slice_pair`・`load_byte_checked` の形) を、`strip_prefix` の下ろしにも広げる |
| 3 | `make<-ptr.add` (wire.read_request・todo_spa.app.text_of) | `cut_ptradd` の形に合わない切り出し |
| 数個 | todo.store の `Store.add*` (`ptr.add` の要素の番地が `ptr#15` 等に忘れるもの)・tour.main | 個別 |

### 規則表・保証台帳 (K14・G1)

入れていない (rules_hash が変わり全 lock が E9048 になるため)。K14 の文面に、今回の規則を足す: 「`Area::Fixed` は frame.bytes・static.bytes の先頭の n 個分に収まる領域にだけ置け、`ptr.add` の位置が定数で n 個の内か添字 < n、`Rec` の欄の番地は定数の位置の欄 (位置・型が一致) だけ `One(欄の型)`、`heap.realloc` の結果も確保したばかりの 1 バイト要素の列」。

### 検証 (その 6)

- cargo check 3 通り (既定・`--no-default-features --bins`・`-p ksn-verify`) と `-p ksn-verify` の単体 (101) は通った。
- `--tier fast --profile dev-fast` 1582 通り・失敗は sec_deps の ef11 (下) と ui_parity (lock 待ち。直さない)。ef11: spawn の補助 (`ksn.thr.fill`) へ tag を出したので、`unsafe_report::fn_marks` の「tag の定数 → 入口」の辺が切れて process.spawn の印が spawn した関数に付かなくなっていた。`fill` の呼び出しから入口への辺を張って直した (sec_deps 28 通過)。
- kir_ptrtype・kverify_lowered・kverify_stack・kir_native_gaps5/6・vm_lower_arrays・threads・chan_bounded・rt_semantics・lock_v4・kir_rand_optvec は通った。

## 続き (2026-12-11 その 7): 列挙型の tag の規則・Option のペイロード・窓の証拠

### 再走査の推移 (67 パッケージ・利用者の関数の型なしの命令 延べ / 関数)

| | 命令 | 関数 |
|---|---|---|
| 開始 (その 6 の最後。dev を取り込んだ後も同じ) | 99 | 46 |
| 列挙型の tag の規則 (検算器 `ptrcheck`) | 65 | 42 |
| Vec・スライスの要素に Option・オフセット 0 の ptr.add を要素 1 つに・ブロック引数の組・定数の引き算 | 25 | 24 |
| Option のペイロード (`match_ref_option` の型つき bref) + json.write の腕の順 | 0 | 0 |

### 検算器に足した規則 (`stage0/src/kverify/ptrcheck.rs`。行数は `tests/kverify_lines.py` で 9 千行台前半、上限 10000 の内)

1. **列挙型のペイロードの欄の tag の規則** (`enum_payload`)。区域 `One(列挙型 E)` の番地 `p` への定数の位置 `o` の `ptr.add` の結果は、次が全部言えるときだけ「変種 k の位置 `o` の欄の型」の区域 `One(T)` にしてよい。
   - (1) `load r` (`r: ref<E>`) で読んだ値の `tag` を、変種の添字の定数 k と等しいと比べた分岐の辺 (`tag == k` が成り立つ側。`and` の真・`or` の偽・`not`・ブロック引数を通す。ブロック引数は成り立たない定数の入り口を除いた全入り口が同じ事実を言うときだけ) が、この `ptr.add` を支配する (辺の事実が成り立つ範囲は既存の `edge_scoped`)。
   - (2) 比べた定数 k が E の変種の数の内 (判別値 = 変種の添字)。
   - (3) 変種 k に位置 `o` の欄があり、結果の区域がその欄の型の `One`。
   - (4) `r` と `p` が同じ番地 (`same_addr`: bitcast・借用・複製を通り抜けて同じ値、または同じ位置の `field` / `fieldaddr` で元が同じ番地) で、tag を読んでから `ptr.add` までに通りうる道 (CFG の上。tag の読みをもう一度通る道は読み直しなので数えない) に主記憶へ書きうる命令がない (`no_write_between`。書かないと言える命令の一覧にないものは書くとみなす。呼び出しも書くとみなす)。
   - tag の事実がない所・別の変種の tag の所・間に書き込みがある所は型なしのまま (`Bool(bool)` のように同じ位置の型が変種ごとに違う場合も)。最後の腕は tag を確かめない (網羅性に頼る) ので、その腕が番地を作ると型が付かない。
2. **Option のペイロード** (`opt_payload_ptr`)。`ref<Option<P>>` → `ptr#One(P)` の bitcast を、同じ番地の `Option` の値の tag (bool) が `true` と言える辺が支配し間に書き込みがないときだけ通す (枠は Option の先頭)。下ろしの `match_ref_option` は P が集成体で `bref#N` にできるとき、番地を型つきの欄に入れる。通らなければ `kir_ptrtype::repair` が型なしの番地へ戻す。
3. **組の証拠** (`slice_pair`): 組の ptr と長さがブロック引数なら、そのブロックへの全入り口の組が入り口のブロックの終わりで証拠を持つときだけ通す (`param_pair`。深さ 3 まで、輪で持ち回す引数は数える側に倒れる)。
4. **添字・長さの鎖** (`Ctx::reach`): `n = a - k` (k は定数) を、k = 0 なら `n = a`、k ≥ 1 なら `n < a` として辿る (検査つきの引き算、または `k ≤ a` を言う支配する事実があるとき)。`s[len - 1]` と `s[..n - 0]` の形。

単体の試験 (`ptrcheck::tests`): `enum_payload_needs_the_tag_of_that_variant` (正しい形・別の変種の tag・欄のない変種・変種の数を超える定数・tag を確かめない形・偽の辺・別の番地)、`enum_payload_rejects_a_write_between_tag_and_address` (store を挟む形・書き込みでない命令は通る)、`enum_payload_tag_through_block_param` (json.write の形)、`enum_payload_loop_rereads_the_tag_each_round` (輪で毎回読み直す形は通り、輪の外で 1 回だけ読む形は通らない)、`option_payload_address_needs_the_some_tag`、`slice_pair_through_block_params_needs_evidence_on_every_edge`、`last_element_index_len_minus_one_needs_nonempty_fact`。

### 下ろし側 (`kir_ptrtype`・`kir_lower_agg`・`kir_lower_enum`)

- `type_enum_payloads`: 列挙型への参照から作る型なしの番地 (使い道が定数の `ptr.add` だけのもの) を `One(列挙型)` にし、検算器の手がかり `ptrcheck::payload_types` (どの `ptr.add` の結果が tag の証拠つきで何の型になるか。信頼しない。結果は検算器がもう一度見る) で結果の区域を決める。
- `typable_elem` に `Option` を足した (`Vec<Option<T>>` の見出し・`fat<Option<T>>`)。
- `retype`: 読み書きの番地・参照への bitcast に使うオフセット 0 の `ptr.add` は、要素の列のままにせず要素 1 つの番地にする。

### examples/json の変更

`json.write` の腕の順を変え、`Some(json.Node.Bool(false))` の腕を最後に置いた (判定が互いに排他なので意味は同じ)。最後の腕は tag を確かめないので、番地を作る腕 (Object) を最後に置くと型が付かなかった。`Bool(false)` は番地でなく値で読むので型の問題がない。`ksn test`・`ksn fmt --check` は通った。

### DENY_UNTYPED_IN_USER の試し (2026-12-11) と残り

67 パッケージの走査は 0 個・0 関数になったが、`DENY_UNTYPED_IN_USER = true` にして `--tier fast --profile dev-fast` を回すと 1463 通り・131 失敗 (42 バイナリ) だった。失敗は試験が書く単体のプログラム (`t.main` など) が型なしの命令を持つため (E9073)。走査の対象 (apps・examples・selfhost・ui) には無い形で、**DENY は false に戻した** (`kir.rs` の `memory_ops_print_parse_and_verify` は `DENY_UNTYPED_IN_USER` の値で期待を変える形にした)。DENY = true の失敗の内訳 (`KSN_UNTYPED_STATS=3` で失敗した試験を再実行して数えた。延べ):

| 形 | 主な試験 | 次の手 |
|---|---|---|
| 非同期のタスク: `mem.load<-call:ksn.task.fp` / `<-call:ksn.task.spawn_any`・`spawn_local` / `<-param:ptr` / `ptr.add<-param:ptr` / `ptr.add<-call:ksn.task.fp` (タスクの枠の欄の読み書き・結果の読み)。最大 (数百) | net_async・net_async_mt・suspend_native・certificate・debug・vm_task_mt・wasm_await | **タスクの枠 (`ksn.task.fp` の戻り値と枠を引数に取る本体) に区域 (`Rec`) を付ける**。スレッドの補助 (`ksn.thr.fill`・`ksn.thr.res`) と同じく、枠の書き込み・読みを rt の補助へ出すか、枠を `Rec` の番地として返す |
| `alloc.raw.Buf` を直に使う利用者のジェネリクス (`Kvec.push/insert/reserve`、`t.run`): `mem.store<-ptr.add`・`bitcast ptr->mutref<..> <-ptr.add`・`bitcast ptr->ptr#k <-HeapReallocL/HeapAllocL`・`make<-Bitcast` | raw_buf・map_kasane (`scr.HashMap`・`scr.BtreeMap`) | 利用者の単相インスタンスの Buf の型づけ (std の Vec と同じ見出しの区域) を、`Buf` を使う利用者のコードにも広げる |
| `static` の Mutex・Atomic・RwLock (`ptr.add<-GlobalBytes`・`mem.load/store<-GlobalBytes`) を利用者の関数が直に使う形 (スレッドの補助へ出していないもの) | rt_static_shared | 大域の領域の欄の読み書きを `Rec` で型づける (その 6 の「大域の Rec」の残り: `ptr.add` の結果を欄 1 つの `One` にする所が利用者の関数に届いていない) |
| 局所の固定長配列の i128/u128 (`ptr.add<-frame`・`mem.store<-ptr.add`) と `const` の中の配列 | kir_array_scalar・kir_exec_holes | `Area::Fixed` の要素に 128 ビット整数 (`memable` の外) を許すか、128 ビットは rt の補助へ |
| 枠の局所 (`mem.load/store<-frame`、`ptr.add<-frame`) の rt_sync・kir_m4_lowering・kir_map_kasane | 同左 | `type_frames` が付けられない使い方 (見出しでも固定長配列でもない枠) の個別確認 |
| `bitcast ptr->mutref<u32> <-field`・`ref<agg> <-field` (`kir_native_gaps4` の Box の木、`arena`・`stdlib_gaps`) | arena・kir_native_gaps3/4/7・kir_string_keys・range_type・ffi_native・arr_ref_local | その 6 で直した `bref#N` の経路に乗らない形 (`Option<&u32>` の `get`・`Box` の連鎖など) の個別確認 |

走査の作業物: `/tmp/claude-1000/s/479079261808/scratchpad/uop2.py` (失敗したバイナリを `KSN_UNTYPED_STATS=3` で直に再実行して `UOP User` 行を数える。入力は `par_test` の出力)。

### 規則表・保証台帳 (K14・G1) の文面 (入れていない。rules_hash が変わるため)

K14 の name に足す文: 「列挙型のペイロードの欄 (`One(列挙型)` の番地への定数の位置の `ptr.add`) は、同じ番地から読んだ列挙型の値の tag を変種 k の添字と比べた分岐の辺が支配し、tag を読んでからの間に主記憶へ書きうる命令がなく、位置・型が変種 k の欄の定義と一致するときだけ、その欄の型の `One` にできる。`ref<Option<P>>` から `One(P)` の番地への bitcast は、同じ番地の Some の tag を確かめた辺が支配し間に書き込みがないときだけ。組の ptr と長さがブロック引数なら全入り口の組が証拠を持つ。添字・長さの鎖に定数の引き算 (`n = a - k`) を含む」。G1 は変更なし (DENY が false のため据え置き)。

### 検証 (その 7)

- cargo check 3 通り (既定・`--no-default-features --bins`・`-p ksn-verify`) と `-p ksn-verify` の単体 (108) は通った。`spec/tools/check_all.py` も通った。
- kir_ptrtype・kverify_lowered・kverify_stack・kir_native_gaps5/6・vm_lower_arrays・kir_rand_optvec・threads・chan_bounded・sec_deps は DENY = false で通った (DENY = true の試しは上の表のとおり失敗)。

## 型なしの命令の残り (DENY_UNTYPED_IN_USER を true にした fast の失敗の推移)

DENY=true で fast を回したときの E9073 の失敗試験数: 131 → 134 (dev 取り込み後) → 40 (非同期の枠・Buf を補助関数へ) → 35 (Box.new・i128 配列・構造体の値の枠) → 27 (集成体の欄の中のスカラーの読み・再帰型の Box・split の反復子・Option<&スカラー> の bref)。0 には届かなかったので DENY は false のまま。

### 直した形
- 非同期のタスクの枠の読み書き、Buf の push/insert/swap_remove/truncate/grow/append_str の見出しの記憶の読み書き: 利用者の関数に置かず origin = rt の補助関数へ出した (ksn.thr.fill・ksn.chan.* と同じやり方)。
- i128/u128 の固定長配列の局所、集成体の欄を持つ局所・大域の領域 (検算器は集成体の欄の中のスカラーの読みを通す。書きは範囲型の不変条件を壊すので通さない)。
- match の最後の腕: 判定が定数でなければ偽の辺を到達しない先へ向ける。腕の並びによらず enum_payload の tag の事実が言えるので、examples/json の json.write の腕の順の入れ替えは元に戻した (腕の順への依存は下ろし側で解消)。
- Box.new の補助は箱を値で返す (kir_exec の漏れの検査は型つきの ptr の戻り値を根に数えない。検査は緩めていない)。
- split の反復子 split_it は残りと区切りを fat の値の欄にし、片と残りは checked_prefix・checked_slice で切る。

### 残り (DENY=true で失敗する 27 試験の型)
- ネストした配列の枠 (&[[u8;3];3] など) の ptr.add<-frame: 36 個 (arr_const_len・kir_m4_lowering・kir_map_kasane・kir_native_gaps5)。配列の要素の幅が置き場ごとに違うので型なし。
- HeapAlloc 直後の bitcast と mem.store (kir_native_gaps6・kir_native_gaps5・raw_buf): 利用者が直に raw 確保を書く形。
- Box/参照の欄の bitcast (ptr->mutref<u32> <-field。arena・stdlib_gaps・kir_map_kasane)。
- パラメータの ptr (t.at の ptr.add<-param:ptr。定数長配列への参照の引数。arr_const_len・range_type・certificate)。
- 静的な値の読み (const_eval の mem.load<-call:ksn.static.*)・FFI の trampoline の引数 (ffi_native)。
- 正しい型の付かない正しいプログラムとして残す。試験の入力は書き換えていない。

### K14 / G1 の文言案 (spec/rules/kverify.toml・spec/guarantees.toml には入れていない。rules_hash が変わるため)
- K14 案: 集成体の欄の中のスカラーの読みは、その欄の集成体の定義と相対位置・型が一致するときだけ通す (inner_field)。書きは通さない。大域の bytes 領域は同名で大きさが一致すること、ptr.add の定数オフセットの先の領域の大きさは元の大きさから引いた値であること。
- G1 案: 利用者の関数に型なしの ptr の命令が残らない (DENY_UNTYPED_IN_USER = true) のは、0 になった時点の段階 5 の保証。それまでは補助関数 (origin = rt) と全権の関数だけが持てる。

### 検証
- engine_compare (kir_exec) の dyn Box の漏れ 3 件: Box.new の補助を値で返す形にして下ろし側で直した (kir_exec は変更なし)。フルの engine_compare は最終統合で回す。

## 続き (2026-12-10 その 8): DENY=true の fast の失敗の再計測と減らした形

### 数え方と推移 (DENY=true の一時の状態で `--tier fast --profile dev-fast` を回した E9073 などの失敗)

| | 失敗した試験 | バイナリ |
|---|---|---|
| 開始 (a019cc8d + dev。前回の「27」は数え漏れで、vm_lower_* 系・fmt_fix・kir_indirect_call が入っていなかった) | 61 | 29 |
| bref (Option<&スカラー>・Option<&&str>)・スカラーの Box.new を補助へ (fat を要素にする案は戻した) | 54 | 26 |

ui_parity (lock 待ち。直さない) は 54 に含む。fast に入らない slow の試験 (kir_lower3 の `kir` コマンドなど) も DENY=true では落ちる (Box<String> の確保が利用者の関数に残る)。

### 直した形 (検算器は変更なし。既存の規則で通る)

1. `Option<&mut スカラー>`・`Option<&&str>` の `bref` を `bref#N` (番地の欄 `ptr#One(T)`) にした (`bref_for`・`bref_to`)。arena・stdlib_gaps・kir_map_kasane・vm_lower_refs・vm_lower_mono・kir_native_gaps3 が 0 になった (前回の (c))。
2. (試して戻した) `typable_elem` に fat を許すと `&[[u8;3];3]` の引数の型 (`fat<?>`) と局所の配列の配列 (`fat<fat>`) が食い違い、検算の型の誤りになる (vm_lower_arrays・kir_m4_lowering)。引数側も fat にそろえる必要があるので戻した。`bref_to` が fat を許すのは残した (`&&str`)。
3. スカラーの `Box<u32>` などの `Box.new` は `ksn.box.new.<T>` (origin = rt) へ出し、箱の ptr の欄を `ptr#One(スカラー)` にした (`typable_box_elem` にスカラーを足した)。

### 試して戻した形

- `&String`・`&Vec<スカラー>` のタプル・構造体の欄を `hdr_ptr` (型つき) にする案は、欄から取り出した値に `len` などのメソッドが付かなくなり (種類の結び付けが ptr 型を前提にしている) ネイティブへ下ろせなくなったので戻した。HashMap の `iter()` の `(k, v)` (kir_string_keys・kir_native_gaps7) が残る。

### 残り (26 バイナリ。形と、設計上の理由)

| 形 | 試験 | 理由・次の手 |
|---|---|---|
| 配列の値の写し (`let a = x`・`drop(l)`)・配列を値で持つ局所と static の読み書き | vm_lower_arrays・vm_lower_static・fmt_fix・vm_close_reasons・arr_const_len ほか | 写しは `fat` の ptr 欄 (Elems) から配列の集成体 `[T;N]` を読む `bitcast ptr -> ref<[T;N]>` で、N 個の要素が長さの内にあることを検算器が言えない (長さは fat の欄で、定数 N との関係の証拠が無い)。次の手: 写し元が `Fixed` の枠なら Fixed → `ref<[T;N]>` の bitcast を検算器に足す (領域の大きさ ≥ N × 要素)。写し元が参照の引数のときは、入口で `len ≥ N` を確かめる分岐 (abort) を下ろしが置き、検算器が支配する事実として読む |
| `&[T;N]`・`&[[T;N];M]` の引数 (`ptr`) の `ptr.add` (t.at・t.find・t.set) | arr_const_len・range_type・kir_m4_lowering・certificate | 引数の型が型なし ptr。上と同じく入口の `len ≥ N` の確かめが要る。ABI (引数の ptr だけを渡す) を変えずに、呼ぶ側が `bitcast ptr#Elems -> ptr#Fixed` を作るには、呼ぶ側の `len ≥ N` の事実が要る |
| static・const の読み (`ksn.static.*`・`ksn.const.*` の本体と、呼ぶ側の `bitcast ptr -> mutref<..> <-call:ksn.static.*`) | vm_lower_static・vm_lower_constinit・const_eval・vm_lower_s5d3 | static の関数は利用者の初期化式を含み (origin = user)、戻り値が型なし ptr。補助 (origin = rt) に移すと利用者の式を公理に入れることになる。型づけは static ごとの区域 (Rec・One・Fixed) を戻り値の型にするのが正道で、`GlobalBytes` の区域づけ (その 6 の 5) の延長 |
| 所有物を捕らえる閉包 (`$pc`・`$pk`・`$pd` の環境の確保・読み) | vm_lower_closures・certificate・vm_clone | 環境は閉包ごとに配置が違う `Rec` で、確保・読み書きを `ksn.thr.fill` のような補助へ出すか、環境の `Rec` を戻り値・引数の型にする |
| `alloc.raw.Buf<T>` を使う利用者のジェネリクス (`Kvec.push/insert`、`heap.alloc.lim` → 要素の列) | raw_buf・kir_native_gaps6・kir_native_gaps5 (HeapAlloc) | Buf の要素の列の確保は未初期化なので、集成体の要素 (String など) の列としては検算器が正しいと言えない (前提 `PREMISE_BUF`)。std の総称のインスタンスは区域 0 の前提に入るが、利用者のジェネリクスは入らない。次の手: Buf の操作を補助へ出す (a019cc8d で所有物の要素はその場に下ろす形にした経緯があり E3010 を避ける設計が要る) |
| HashMap の `iter()` の `(&K, &V)` 組の `&String` の欄 | kir_string_keys・kir_native_gaps7 | 上の「試して戻した形」 |
| `Box<String>` 等の確保 (typable でない箱) | kir_native_gaps5 (const_param_fill)・slow の kir_lower3 | `Box<Vec/String/配列>` は ptr の欄が型なし。`typable_box_elem` に Vec を足すには見出しの `Rec` の区域づけが要る |
| 関数ポインタ・trampoline の引数 | ffi_native・kir_indirect_call | 未調査 (kir_indirect_call は UOP 行が出ない: 後段の変換で現れる型なしの命令) |

(b) の「利用者が unsafe で直に書く確保」: `full_power` は `const_eval::has_unsafe(body)` (kir_lower.rs:1077) で関数ごとに付き、`raw_allowed` はそれを通すので DENY の対象外になっている。今回の失敗にこの形は無かった。(b) と呼んでいたものは、実際は `Vec.try_clone`・`Buf` 操作・`Box.new` などの下ろしが利用者の関数にその場で出す確保・書き込みだった (unsafe は無い)。これは G1 の範囲 (全権の印の無いパッケージ。生成された補助も利用者のパッケージに属す) に入るので、対象から外さず、型づけるか補助 (origin = rt) へ出す。

### 判断

DENY_UNTYPED_IN_USER は false のまま (0 に届かない)。上の表の形は、緩めて入れず、型づけまたは補助への移しの設計が要る。K14・G1 は入れていない (文面は前回のまま。今回は検算器の規則を足していないので K14 の文面の追加は無い)。

### 検証 (その 8)

cargo check 3 通り・`-p ksn-verify` の単体 108・`tests/kverify_lines.py` (8600 行)・`spec/tools/check_all.py` は通った。

## その 9 (配列の値の写し・`&[T;N]` の引数・static/const の配列)

### 選んだ案 ((a)(d))

「下ろしが配列の型が保つ長さ N の確かめ (`index.check N-1, len`。定数 N が保つので失敗しない) を置き、検算器はそれを支配する事実として読む」案を主にし、検算器には狭い規則だけを足した。
- 要素の列 → `[T; N]` への参照・要素の列 → 固定長の列の bitcast は、同じ長さの値に対する `len >= N` の確かめが支配するときだけ通す (`elems_to_fixed`・`len_covers`。`make(p, 定数)` の定数が N 以上ならそれも証拠)。固定長の列 → `[T; m]` (m <= n) も通す。単体試験 `elems_to_fixed_needs_a_dominating_length_fact` を足した。
- `&[T;N]` の引数 (スカラー要素・定数 N) は `ptr#Fixed` の型にし、呼ぶ側が `fixed_len_check` を置いて渡す。`fixed_to_elems` の条件は緩めていない。
- 理由: 検算器側の規則だけ (入口の長さを仮定する案) は、呼び出し元ごとの長さを知らないので健全にならない。下ろしの確かめは既存の事実の読み (index.check) に乗るので検算器の追加が小さい。
- static/const の配列: 初期化済みの領域 (`GlobalBytes`) を宣言の型から `Rec` / `Fixed` にし、`&t.A` の値には要素の領域の番地 (`fixed_refs`) を覚えて `&[T;N]` の引数・戻り値にそのまま渡す (fat を読み直した長さの確かめは `panics never` で E9072 になるため)。

### K14・G1 の文面案 (spec は未変更)

- K14: 「型なしの Ptr の命令は、利用者の関数 (origin != rt かつ full_power でない) に置けない。要素の列から固定長の列・`[T;N]` への参照への変換は、同じ長さの値に対する `len >= N` の確かめが支配する場合に限る。」
- G1: 同じ趣旨 (配列の長さは型から来る定数で、確かめは失敗しない)。

### 計測 (その 9)

DENY=true の fast 全体: 失敗 54 → 29 試験・26 → 17 バイナリ (配列・static の形が解消)。DENY_UNTYPED_IN_USER は 0 に届かないので false のまま。

### 残り

closures の環境 (`$pc`・`$pk`・`$pd`)・Buf を使う利用者のジェネリクス (raw_buf・gaps5/6)・HashMap iter の組・`Box<String>`・FFI trampoline・kir_indirect_call (vec に fn 値を入れる形で `t.main` に型なしが 2 個)・静的な `&str` の配列 (`static_str_array_agrees`)・入れ子の配列。

## その 10 (閉包の環境・trampoline・Buf の確保・fmt の一時領域。dev 8576d931 (M6 取り込み済み) から)

### 数え直し (DENY=true の一時の状態で `--tier fast --profile dev-fast --jobs 4`)

dev (M6 込み) の開始: 失敗 37 試験 / 22 バイナリ (ui_parity 1 を含む)。前回の 29 / 17 は、M6 で `ffi_userdata`・`kir_wiki_bugs`・`threads`・`tooling` が加わって増えた。

| 時点 | 失敗した試験 | バイナリ |
|---|---|---|
| 開始 (dev 8576d931) | 37 | 22 |
| 閉包の環境 (pf・クローン・解放・橋を rt)・ヘッダの引数型・trampoline・Buf.with_capacity・fmt の一時領域 (fast 全体) | 28 | 18 |
| FnPtr の要素・slice_next の分岐の事実・128 ビット 1 つの局所 (失敗していたバイナリだけ再実行) | 24 | 16 |

ui_parity (lock 待ち。直さない) は各行に 1 試験・1 バイナリ含む。heap_limit は途中で壊れた (補助の効果が呼び元の関数ごとに食い違った) が、`aux_call_pure` で直した。

### 直した形 (検算器は変更なし。stage0/src/kverify は 8659 行のまま)

1. **閉包の環境 (`pack_closure`・`try_clone_closure`・`drop_value` の関数値)**: 環境の確保と取り込みの書き込みを補助 `<鍵>$pf` (origin = rt、`ksn.thr.fill.*` と同じやり方)、環境の複製の呼び出しを `ksn.clo.clone`、解放の橋の呼び出しを `ksn.clo.drop` に出した。橋 `<鍵>$pd`・`$pc`・`$pk` は利用者の式を含まない下ろしの生成物なので origin = rt にした (`$pk` は取り込みを環境から読んで本体を呼ぶだけ)。取り込んだ所有物のヘッダ (`cap_owned_hdr`) と局所の Vec・String の借用の取り込みは、本体の引数の型を借用の引数と同じ見出しの区域の番地 (`hdr_ptr`) にし、`$pk` が環境の中の番地を `bitcast ptr -> ptr#H` で渡す (区域を作る型なしの命令は rt の橋に移る)。certificate・vm_clone が 0 に、vm_lower_closures は 5 → 1 (`capture [&ra]` で `ra = &w.a` の `&String` の欄の参照だけ残る)。
2. **FFI の trampoline (`core.ffi.trampoline`)**: `<鍵>$tramp` は環境の番地を型に直して本体を呼ぶだけの生成物なので origin = rt。ffi_native・ffi_userdata が 0 に。
3. **`Buf.with_capacity`**: 確保と見出しの組み立てを補助 `ksn.buf.with_cap.<型>` (origin = rt) に出した。
4. **fmt の一時領域 (`scalar_fmt_call`・`user_fmt_sink`)**: 一時の `String` の見出しの確保・書き込みと `Formatter` の確保を補助 `ksn.fmt.tmp.*`・`ksn.fmt.user.*` (origin = rt。効果に `alloc` を足す `aux_call_uses`) に出した。fmt_fix・tooling の `test_fmt_edges`・`test_scalar_display`・`user_fmt_impl_native` が 0 に。
5. **`slice_next` (`it.next()`・`it.count()` の局所の反復子)**: 空かの判定を `0 < len` と `1 <= len` の分岐 (and) にし、先頭の読みを `ptr.add 0`、残りを `ptr.add 要素の幅` にして、検算器が分岐の辺の事実で範囲を言えるようにした。
6. **128 ビットの 1 つの局所 (`type_frames` の One)**: `i128`/`u128` を 1 つ置く枠も `One(t)` にした (検算器の `memable` は 128 ビットを含む)。

### 型づけしなかった形 (健全に型づけられない / 設計が要る。緩めて入れていない)

| 形 | 試験 | 理由・次の手 |
|---|---|---|
| 配列の配列・`&str` の配列 (`[&str; N]`・`[[T; N]; M]`) の局所と `static`・`&[[T;N];M]` の引数 | vm_lower_arrays 6・vm_lower_static・kir_m4_lowering・kir_native_gaps5 (string_join)・kir_native_gaps3 (extend_from_slice)・kir_wiki_bugs (`[0u32; 0]`)・vm_lower_mono | 要素が `fat` (16 バイト) でも配列の配列の要素 (置き場ごとに幅が違う `fat`) でも同じ `fat` の型なので、`typable_elem` に fat を許せない (前回の試し)。要素の型 `fat<?>` を区別する印 (配列の配列でない `&str` の要素だけ) を型に足すか、配列の配列の要素を `fat` でなく置き場の幅で持つ形に直す設計が要る |
| `Buf` を使う利用者のジェネリクス (`Kvec.push/insert`) と集成体の要素の Buf | raw_buf 2・kir_native_gaps6 (`HeapAlloc` 直後の `ptr.add`・`mem.store`。原因の詳細は未調査) | 集成体の要素の列は未初期化の確保で、検算器が正しいと言えない (`PREMISE_BUF`)。`System.alloc` を利用者が直に呼ぶ形 (kir_native_gaps6) は、確保した番地への書き込みが利用者の式そのもので、補助へ出すと利用者の式を公理にする (不可) |
| HashMap/BtreeMap の `iter()` の `(&K, &V)` 組の `&String` の欄 | kir_string_keys・kir_native_gaps7・kir_map_kasane | 組の欄を `hdr_ptr` にすると種類の結び付けが ptr 型を前提にしていて下ろせなくなる (前回) |
| `capture [&ra]` (`ra = &w.a` の `&String` の欄の参照) | vm_lower_closures | 欄の番地は構造体の `Rec` の番地で、`String` の見出しの区域にできない (型なしの bitcast) |
| spawn の閉包の本体で `move` した Vec を反復する | threads・(heap_limit は直った) | 未調査 (`t.main#c63` の `mem.load<-ptr.add`。本体の中の反復で見出しの番地が型なしの推定) |
| 128 ビットの narrowing (`u128` を枠に store して `u8` で load する型の読み替え) | tooling (clif_128)・kir_native_gaps6 (layout_c_array_sizeof_const_pattern・atomics・vec_try_clone は直の確保) | `mem.store.u128` した枠を `mem.load.u8` で読む型の読み替えが残る (`try_from_u128` の下ろし元は未特定)。`conv` 命令で縮める形へ直す案 |
| `Option<&&str>`・static の `&str` 配列 (`ksn.static.t.NAMES`) | vm_lower_mono・vm_lower_static | 配列の fat の要素 (上の 1 行目) |
| ui_parity | - | 直さない |

### K14 / G1 の文面案 (入れていない。rules_hash が変わるため)

- K14: 「環境の確保・読み書き (閉包の環境・trampoline の環境・Buf の確保・fmt の一時領域) は、下ろしが作る補助の関数 (origin = rt) の中にだけ置く。利用者の関数が環境へ渡す番地は、見出しの区域の番地 (ptr#H) か値で、型なしの `ptr` の命令を置かない。」
- G1: 前回の案のまま (DENY が false の間は据え置き)。

### 判断

DENY_UNTYPED_IN_USER は false のまま (24 試験 / 16 バイナリが残り、0 に届かない。残りの形は上の表。緩めて入れていない)。

### 検証 (その 10)

cargo check 3 通り・`-p ksn-verify` 単体 109・`tests/kverify_lines.py` (8659 行)・`spec/tools/check_all.py` は通った。engine_compare (全群。ref は test-hooks ビルド) は不一致 0。最終状態 (DENY=false) の fast は 1610 通り、ui_parity 1 件だけ失敗 (lock 待ち。直さない)。

## その 11 (fat を要素に持つ列・配列の欄・Buf の容量・128 ビットの縮め。a0bee9d0 から)

### fat の要素の設計 (最小に広げた型の表現)

前回 `typable_elem` に fat を許すと `fat<?>` (要素の型の分からない fat) と `fat<fat>` が食い違った。原因は、同じ配列の配列に対して置き場ごとに別の要素の型を作っていたこと (`&[[T;N];M]` の引数は詰めた配列の集成体 `[T;N]` → 型なしの `fat<?>`、局所の配列の配列は内側の列の `fat<T>` を要素にした `fat<fat<T>>`)。型の文面 (kir.rs の `Ty` の印字・読み戻し) は広げず、既存の区域 (`Elems` / `Fixed` / `One` の要素 `Ty::Agg(fat<T>)`) の要素に fat を入れるだけにした。

1. `typable_elem`: 名前が `fat<?>` でない fat (= ptr の欄が型つきの `fat` / `fat<T>`) を許す。`fat<?>` は従来どおり型なし (型のない要素の fat を要素にした区域は作らない)。要素の型の区別は fat の名前 (`fat<要素の型>`) がそのまま担うので、別の印 (`fat#N`) は足さない: 内側の要素の型が違えば名前が違い、型表の添字も違う。
2. 配列の配列の要素の型を 1 つの規則に集めた: 局所の配列の配列・`&[[T;N];M]` の引数・`kind_of` の要素の型は、どれも内側の要素 T の `fat<T>` (`arr_elem_ty` / `sig_ty` / `lower_ty` の `&[[..]]` の腕)。詰めた配列の集成体 `[[T;N];M]` (layout c・欄) は従来どおり別物で、型づけの対象にしない。
3. `&[T;N]` の引数は `ptr#Fixed { T, N }`。T がスカラーに加えて `fat` (`&str` の配列) と `fat<スカラー>` (配列の配列) を許す。要素の読みは `Fixed` の `ptr.add` (添字 < N の分岐か定数) → `One(fat<T>)` → `ref<fat<T>>` の bitcast で、検算器の既存の規則だけで通る (検算器の変更なし)。
4. 配列の配列の行への `get`・`first`・`last` は、行の借用の番地ではなく行の `fat` の値 (長さは値が持つ) を `Option` のペイロードにする。行の `get(i)` の添字検査は fat の長さに照らすので、`Fixed` への読み替えに要る「行の長さ ≥ M」の確かめ (`panics never` の関数では置けない) を要らなくした。行を `&[T;M]` の引数に渡すところは `fixed_len_check` を呼び側が置く。
5. 往復: 区域の行の文面は既存の `area#k fixed agg#j n` / `elems`・`one agg#j` で、fat の要素はこの `agg#j` が `fat<T>` を指すだけ。単体試験 `fat_elements_in_a_fixed_frame_round_trip_and_are_range_checked` (ksn-verify) で、印字 → 読み戻しの一致と、添字の分岐が無いと通らないことを押さえた。

### E9073 の推移 (DENY_UNTYPED_IN_USER = true の fast 全体。`--tier fast --profile dev-fast --jobs 4`)

| 時点 | 失敗した試験 | バイナリ |
|---|---|---|
| 開始 (a0bee9d0。前回の「24 / 16」を DENY=true で数え直し) | 24 | 16 |
| fat の要素・配列の配列・大きな配列の写しの分岐 | 14 (うち ui_parity 1) | 10 |
| 構造体の欄の配列・配列への参照・長さ 0 の配列・Rec への集成体の丸ごとの読み書き・try_clone・Buf の容量・spawn の Vec の要素の型・128 ビットの縮め・`&String` の欄 | 下の「最終」を参照 | |

### 直した形

- 構造体の欄の配列 (`s.arr[i]`、`self.inner.arr[i]`): 固定長の枠の型づけ (`type_fixed_frames`) が `ref<[T;n]>` を要素 T の固定長の列として見る (n ≥ 配列の長さ)。参照からの番地 (`ref<[T;n]>` → ptr) は `Fixed { T, n }` の番地にする (`type_ref_casts`)。構造体の局所は `agg_rec` が値だけの集成体の欄 (`plain`) を持てる `Rec` にし、検算器は `Rec` の欄の中の定数の位置の `ptr.add` を、値だけ (範囲型・番地・列挙型・`Option` を含まない) の集成体の中のスカラーの位置に限って `One(スカラー)` にする (`plain_at`)。範囲型の欄・番地の欄の書き込みは通さない。集成体 1 つをその配置の `Rec` の +0 へ丸ごと読み書きするのは、範囲型でないときだけ通す (Atomic の `new`)。
- 大きな配列の写しのループ: 添字 < 長さの分岐を足す (`i < N` から `i < 長さ` は検算器が引けない)。長さ 0 の配列 `[x; 0]` は書き込みのループを置かない。
- `Vec.try_clone`: 確保と複製を補助 `ksn.vec.try_clone.*` (origin = rt。`ksn.buf.with_cap.*` と同じ。利用者の式を含まない) へ出した。
- Buf を使う利用者の総称 (`Kvec.push/insert`): `push` / `insert` の書き込み先 (見出しの +16 の容量の内の要素の番地) は、結果が書き込み (`mem.store`・`store`) にだけ使われるときに限り、長さでなく容量の内でよい。前提 `PREMISE_BUF` (容量 ≤ 確保した要素の数) の範囲で、未初期化の要素は読めない。`insert` の右への詰めのループは、読む側 `j-1 < len`・書く側 `j < cap`・挿入の位置 `i < cap` の分岐を足した (どれも不変条件から必ず真)。
- spawn の閉包が `move` で取り込む `Vec<T>` の見出しの要素の型を、T でなく u8 と誤って決めていた (`Kind::Vec(e)` を見ず `or(Some(U8))` に落ちていた。型の誤りで、検算器は rt の橋を信頼するので通っていた)。種類から決めるよう直した。
- 128 ビットの縮め (`try_from_u128`): 128 ビット 1 つの局所を下位の幅の整数で読む形を `One(128 ビット)` にし、検算器は `One(i128|u128)` の +0 の、より狭い整数での読みだけ (リトルエンディアン。書きは通さない) を通す。
- `&String` の組・構造体の欄は見出しの区域の番地 (`ptr#H`) にした (HashMap・BtreeMap の `iter()` の `(&K, &V)`)。前回戻した原因は 2 つ: for の束縛が `Ty::Ptr(0)` だけを借用のヘッダとして種類を結び付けていた (型つきの ptr を許した)、組の構成が型なしの値を型つきの欄へ流せなかった (標準ライブラリの単相インスタンスの中だけ区域を作る bitcast を置く)。

### 最終 (DENY_UNTYPED_IN_USER = true のまま)

- fast 全体 (193 バイナリ): 1614 passed / 1 failed。失敗は ui_parity だけ (E9073 ではない。DENY=false でも落ちる既存の失敗。直さない指示)。E9073 は 0。
- `capture [&ra]` (`let ra = &w.a`): `capture [&x]` だけで番地を取られる名前 (`cap_only`) は、`Ty::Ptr` の値ならスロットに置かない (取り込みは借用のヘッダの番地の値を読むだけ)。借用の Vec・String の取り込みの型は、見出しの区域の番地 (`hdr_ptr`) にした。Pointee を広げずに済んだ。
- 型づけできず DENY を入れられない形: なし (確認した範囲)。
- engine_compare (全グループ、参照 = test-hooks の ksn): 不一致 0。ref_timeout が上限より 1 少ない (floor を下げてよい。触っていない)。
- 検算器の行数: 8732 (上限 10000)。ksn-verify の単体試験 113 通る。check_all 通る。cargo check 3 通り 0 エラー。

### K14・G1 の文面案 (spec は未変更)

- K14: 「型なしの Ptr の命令は、利用者の関数 (origin != rt かつ full_power でない) に置けない。要素の列から固定長の列・`[T;N]` への参照への変換は、同じ長さの値に対する `len >= N` の確かめが支配する場合に限る。」
- G1: 同じ趣旨 (配列の長さは型から来る定数で、確かめは失敗しない)。

### 計測 (その 9)

DENY=true の fast 全体: 失敗 54 → 29 試験・26 → 17 バイナリ (配列・static の形が解消)。DENY_UNTYPED_IN_USER は 0 に届かないので false のまま。

### 残り

closures の環境 (`$pc`・`$pk`・`$pd`)・Buf を使う利用者のジェネリクス (raw_buf・gaps5/6)・HashMap iter の組・`Box<String>`・FFI trampoline・kir_indirect_call (vec に fn 値を入れる形で `t.main` に型なしが 2 個)・静的な `&str` の配列 (`static_str_array_agrees`)・入れ子の配列。

## その 10 (閉包の環境・trampoline・Buf の確保・fmt の一時領域。dev 8576d931 (M6 取り込み済み) から)

### 数え直し (DENY=true の一時の状態で `--tier fast --profile dev-fast --jobs 4`)

dev (M6 込み) の開始: 失敗 37 試験 / 22 バイナリ (ui_parity 1 を含む)。前回の 29 / 17 は、M6 で `ffi_userdata`・`kir_wiki_bugs`・`threads`・`tooling` が加わって増えた。

| 時点 | 失敗した試験 | バイナリ |
|---|---|---|
| 開始 (dev 8576d931) | 37 | 22 |
| 閉包の環境 (pf・クローン・解放・橋を rt)・ヘッダの引数型・trampoline・Buf.with_capacity・fmt の一時領域 (fast 全体) | 28 | 18 |
| FnPtr の要素・slice_next の分岐の事実・128 ビット 1 つの局所 (失敗していたバイナリだけ再実行) | 24 | 16 |

ui_parity (lock 待ち。直さない) は各行に 1 試験・1 バイナリ含む。heap_limit は途中で壊れた (補助の効果が呼び元の関数ごとに食い違った) が、`aux_call_pure` で直した。

### 直した形 (検算器は変更なし。stage0/src/kverify は 8659 行のまま)

1. **閉包の環境 (`pack_closure`・`try_clone_closure`・`drop_value` の関数値)**: 環境の確保と取り込みの書き込みを補助 `<鍵>$pf` (origin = rt、`ksn.thr.fill.*` と同じやり方)、環境の複製の呼び出しを `ksn.clo.clone`、解放の橋の呼び出しを `ksn.clo.drop` に出した。橋 `<鍵>$pd`・`$pc`・`$pk` は利用者の式を含まない下ろしの生成物なので origin = rt にした (`$pk` は取り込みを環境から読んで本体を呼ぶだけ)。取り込んだ所有物のヘッダ (`cap_owned_hdr`) と局所の Vec・String の借用の取り込みは、本体の引数の型を借用の引数と同じ見出しの区域の番地 (`hdr_ptr`) にし、`$pk` が環境の中の番地を `bitcast ptr -> ptr#H` で渡す (区域を作る型なしの命令は rt の橋に移る)。certificate・vm_clone が 0 に、vm_lower_closures は 5 → 1 (`capture [&ra]` で `ra = &w.a` の `&String` の欄の参照だけ残る)。
2. **FFI の trampoline (`core.ffi.trampoline`)**: `<鍵>$tramp` は環境の番地を型に直して本体を呼ぶだけの生成物なので origin = rt。ffi_native・ffi_userdata が 0 に。
3. **`Buf.with_capacity`**: 確保と見出しの組み立てを補助 `ksn.buf.with_cap.<型>` (origin = rt) に出した。
4. **fmt の一時領域 (`scalar_fmt_call`・`user_fmt_sink`)**: 一時の `String` の見出しの確保・書き込みと `Formatter` の確保を補助 `ksn.fmt.tmp.*`・`ksn.fmt.user.*` (origin = rt。効果に `alloc` を足す `aux_call_uses`) に出した。fmt_fix・tooling の `test_fmt_edges`・`test_scalar_display`・`user_fmt_impl_native` が 0 に。
5. **`slice_next` (`it.next()`・`it.count()` の局所の反復子)**: 空かの判定を `0 < len` と `1 <= len` の分岐 (and) にし、先頭の読みを `ptr.add 0`、残りを `ptr.add 要素の幅` にして、検算器が分岐の辺の事実で範囲を言えるようにした。
6. **128 ビットの 1 つの局所 (`type_frames` の One)**: `i128`/`u128` を 1 つ置く枠も `One(t)` にした (検算器の `memable` は 128 ビットを含む)。

### 型づけしなかった形 (健全に型づけられない / 設計が要る。緩めて入れていない)

| 形 | 試験 | 理由・次の手 |
|---|---|---|
| 配列の配列・`&str` の配列 (`[&str; N]`・`[[T; N]; M]`) の局所と `static`・`&[[T;N];M]` の引数 | vm_lower_arrays 6・vm_lower_static・kir_m4_lowering・kir_native_gaps5 (string_join)・kir_native_gaps3 (extend_from_slice)・kir_wiki_bugs (`[0u32; 0]`)・vm_lower_mono | 要素が `fat` (16 バイト) でも配列の配列の要素 (置き場ごとに幅が違う `fat`) でも同じ `fat` の型なので、`typable_elem` に fat を許せない (前回の試し)。要素の型 `fat<?>` を区別する印 (配列の配列でない `&str` の要素だけ) を型に足すか、配列の配列の要素を `fat` でなく置き場の幅で持つ形に直す設計が要る |
| `Buf` を使う利用者のジェネリクス (`Kvec.push/insert`) と集成体の要素の Buf | raw_buf 2・kir_native_gaps6 (`HeapAlloc` 直後の `ptr.add`・`mem.store`。原因の詳細は未調査) | 集成体の要素の列は未初期化の確保で、検算器が正しいと言えない (`PREMISE_BUF`)。`System.alloc` を利用者が直に呼ぶ形 (kir_native_gaps6) は、確保した番地への書き込みが利用者の式そのもので、補助へ出すと利用者の式を公理にする (不可) |
| HashMap/BtreeMap の `iter()` の `(&K, &V)` 組の `&String` の欄 | kir_string_keys・kir_native_gaps7・kir_map_kasane | 組の欄を `hdr_ptr` にすると種類の結び付けが ptr 型を前提にしていて下ろせなくなる (前回) |
| `capture [&ra]` (`ra = &w.a` の `&String` の欄の参照) | vm_lower_closures | 欄の番地は構造体の `Rec` の番地で、`String` の見出しの区域にできない (型なしの bitcast) |
| spawn の閉包の本体で `move` した Vec を反復する | threads・(heap_limit は直った) | 未調査 (`t.main#c63` の `mem.load<-ptr.add`。本体の中の反復で見出しの番地が型なしの推定) |
| 128 ビットの narrowing (`u128` を枠に store して `u8` で load する型の読み替え) | tooling (clif_128)・kir_native_gaps6 (layout_c_array_sizeof_const_pattern・atomics・vec_try_clone は直の確保) | `mem.store.u128` した枠を `mem.load.u8` で読む型の読み替えが残る (`try_from_u128` の下ろし元は未特定)。`conv` 命令で縮める形へ直す案 |
| `Option<&&str>`・static の `&str` 配列 (`ksn.static.t.NAMES`) | vm_lower_mono・vm_lower_static | 配列の fat の要素 (上の 1 行目) |
| ui_parity | - | 直さない |

### K14 / G1 の文面案 (入れていない。rules_hash が変わるため)

- K14: 「環境の確保・読み書き (閉包の環境・trampoline の環境・Buf の確保・fmt の一時領域) は、下ろしが作る補助の関数 (origin = rt) の中にだけ置く。利用者の関数が環境へ渡す番地は、見出しの区域の番地 (ptr#H) か値で、型なしの `ptr` の命令を置かない。」
- G1: 前回の案のまま (DENY が false の間は据え置き)。

### 判断

DENY_UNTYPED_IN_USER は false のまま (24 試験 / 16 バイナリが残り、0 に届かない。残りの形は上の表。緩めて入れていない)。

### 検証 (その 10)

cargo check 3 通り・`-p ksn-verify` 単体 109・`tests/kverify_lines.py` (8659 行)・`spec/tools/check_all.py` は通った。engine_compare (全群。ref は test-hooks ビルド) は不一致 0。最終状態 (DENY=false) の fast は 1610 通り、ui_parity 1 件だけ失敗 (lock 待ち。直さない)。

## その 11 (fat を要素に持つ列・配列の欄・Buf の容量・128 ビットの縮め。a0bee9d0 から)

### fat の要素の設計 (最小に広げた型の表現)

前回 `typable_elem` に fat を許すと `fat<?>` (要素の型の分からない fat) と `fat<fat>` が食い違った。原因は、同じ配列の配列に対して置き場ごとに別の要素の型を作っていたこと (`&[[T;N];M]` の引数は詰めた配列の集成体 `[T;N]` → 型なしの `fat<?>`、局所の配列の配列は内側の列の `fat<T>` を要素にした `fat<fat<T>>`)。型の文面 (kir.rs の `Ty` の印字・読み戻し) は広げず、既存の区域 (`Elems` / `Fixed` / `One` の要素 `Ty::Agg(fat<T>)`) の要素に fat を入れるだけにした。

1. `typable_elem`: 名前が `fat<?>` でない fat (= ptr の欄が型つきの `fat` / `fat<T>`) を許す。`fat<?>` は従来どおり型なし (型のない要素の fat を要素にした区域は作らない)。要素の型の区別は fat の名前 (`fat<要素の型>`) がそのまま担うので、別の印 (`fat#N`) は足さない: 内側の要素の型が違えば名前が違い、型表の添字も違う。
2. 配列の配列の要素の型を 1 つの規則に集めた: 局所の配列の配列・`&[[T;N];M]` の引数・`kind_of` の要素の型は、どれも内側の要素 T の `fat<T>` (`arr_elem_ty` / `sig_ty` / `lower_ty` の `&[[..]]` の腕)。詰めた配列の集成体 `[[T;N];M]` (layout c・欄) は従来どおり別物で、型づけの対象にしない。
3. `&[T;N]` の引数は `ptr#Fixed { T, N }`。T がスカラーに加えて `fat` (`&str` の配列) と `fat<スカラー>` (配列の配列) を許す。要素の読みは `Fixed` の `ptr.add` (添字 < N の分岐か定数) → `One(fat<T>)` → `ref<fat<T>>` の bitcast で、検算器の既存の規則だけで通る (検算器の変更なし)。
4. 配列の配列の行への `get`・`first`・`last` は、行の借用の番地ではなく行の `fat` の値 (長さは値が持つ) を `Option` のペイロードにする。行の `get(i)` の添字検査は fat の長さに照らすので、`Fixed` への読み替えに要る「行の長さ ≥ M」の確かめ (`panics never` の関数では置けない) を要らなくした。行を `&[T;M]` の引数に渡すところは `fixed_len_check` を呼び側が置く。
5. 往復: 区域の行の文面は既存の `area#k fixed agg#j n` / `elems`・`one agg#j` で、fat の要素はこの `agg#j` が `fat<T>` を指すだけ。単体試験 `fat_elements_in_a_fixed_frame_round_trip_and_are_range_checked` (ksn-verify) で、印字 → 読み戻しの一致と、添字の分岐が無いと通らないことを押さえた。

### E9073 の推移 (DENY_UNTYPED_IN_USER = true の fast 全体。`--tier fast --profile dev-fast --jobs 4`)

| 時点 | 失敗した試験 | バイナリ |
|---|---|---|
| 開始 (a0bee9d0。前回の「24 / 16」を DENY=true で数え直し) | 24 | 16 |
| fat の要素・配列の配列・大きな配列の写しの分岐 | 14 (うち ui_parity 1) | 10 |
| 構造体の欄の配列・配列への参照・長さ 0 の配列・Rec への集成体の丸ごとの読み書き・try_clone・Buf の容量・spawn の Vec の要素の型・128 ビットの縮め・`&String` の欄 | 下の「最終」を参照 | |

### 直した形

- 構造体の欄の配列 (`s.arr[i]`、`self.inner.arr[i]`): 固定長の枠の型づけ (`type_fixed_frames`) が `ref<[T;n]>` を要素 T の固定長の列として見る (n ≥ 配列の長さ)。参照からの番地 (`ref<[T;n]>` → ptr) は `Fixed { T, n }` の番地にする (`type_ref_casts`)。構造体の局所は `agg_rec` が値だけの集成体の欄 (`plain`) を持てる `Rec` にし、検算器は `Rec` の欄の中の定数の位置の `ptr.add` を、値だけ (範囲型・番地・列挙型・`Option` を含まない) の集成体の中のスカラーの位置に限って `One(スカラー)` にする (`plain_at`)。範囲型の欄・番地の欄の書き込みは通さない。集成体 1 つをその配置の `Rec` の +0 へ丸ごと読み書きするのは、範囲型でないときだけ通す (Atomic の `new`)。
- 大きな配列の写しのループ: 添字 < 長さの分岐を足す (`i < N` から `i < 長さ` は検算器が引けない)。長さ 0 の配列 `[x; 0]` は書き込みのループを置かない。
- `Vec.try_clone`: 確保と複製を補助 `ksn.vec.try_clone.*` (origin = rt。`ksn.buf.with_cap.*` と同じ。利用者の式を含まない) へ出した。
- Buf を使う利用者の総称 (`Kvec.push/insert`): `push` / `insert` の書き込み先 (見出しの +16 の容量の内の要素の番地) は、結果が書き込み (`mem.store`・`store`) にだけ使われるときに限り、長さでなく容量の内でよい。前提 `PREMISE_BUF` (容量 ≤ 確保した要素の数) の範囲で、未初期化の要素は読めない。`insert` の右への詰めのループは、読む側 `j-1 < len`・書く側 `j < cap`・挿入の位置 `i < cap` の分岐を足した (どれも不変条件から必ず真)。
- spawn の閉包が `move` で取り込む `Vec<T>` の見出しの要素の型を、T でなく u8 と誤って決めていた (`Kind::Vec(e)` を見ず `or(Some(U8))` に落ちていた。型の誤りで、検算器は rt の橋を信頼するので通っていた)。種類から決めるよう直した。
- 128 ビットの縮め (`try_from_u128`): 128 ビット 1 つの局所を下位の幅の整数で読む形を `One(128 ビット)` にし、検算器は `One(i128|u128)` の +0 の、より狭い整数での読みだけ (リトルエンディアン。書きは通さない) を通す。
- `&String` の組・構造体の欄は見出しの区域の番地 (`ptr#H`) にした (HashMap・BtreeMap の `iter()` の `(&K, &V)`)。前回戻した原因は 2 つ: for の束縛が `Ty::Ptr(0)` だけを借用のヘッダとして種類を結び付けていた (型つきの ptr を許した)、組の構成が型なしの値を型つきの欄へ流せなかった (標準ライブラリの単相インスタンスの中だけ区域を作る bitcast を置く)。

### 型づけできなかった形 (緩めて入れていない)

- `capture [&ra]` (`let ra = &w.a`、`w` は構造体の局所で `a: String`): 欄の番地 `ra` はスロット (`alloca`) に置かれ、スロットの `Pointee` は型なしの ptr だけで、見出しの区域の番地を入れるとスロットの読みの型が食い違う (`load の結果の型が指す先の型と合わない`)。閉包の本体の引数を型つきにしても、呼ぶ側のスロットからの読みが型なしの ptr になるので、型なしの命令が呼ぶ側 (利用者の関数) に移るだけ。次の手: スロットの `Pointee` に区域つきの ptr を持たせる (`kir.rs`・`kverify/kir.rs` の `Pointee` を広げる。型の文面の読み書きと `load`/`store` の検算が要る)。

### K14・G1 の文面案 (入れていない。rules_hash が変わるため)

- K14 に足す文: 「固定の配置 (`Rec`) の欄の中の定数の位置の `ptr.add` は、値だけの集成体 (範囲型・番地・列挙型・`Option` を含まない) の中の、その位置ちょうどのスカラーの型の 1 つの値の区域のときだけ。集成体 1 つを `Rec` の +0 へ丸ごと読み書きするのは、範囲型でなく、`Rec` の欄がその集成体の欄と一致するときだけ。見出し {要素の列, 長さ, 容量} の容量の内の要素の番地 (長さの内でない) は、結果が書き込みにだけ使われるときだけ (`PREMISE_BUF`)。128 ビット整数 1 つの区域は +0 を狭い整数で読める (書けない)。」
- G1: DENY が true のときは「利用者の関数に型なしの ptr の命令が残らない」を段階 5 の保証にする (前回の案のまま)。
