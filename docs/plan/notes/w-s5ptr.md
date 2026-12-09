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
