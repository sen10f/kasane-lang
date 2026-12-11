# w/own: 所有の注記の実装 (段 5。2026-12-11 の利用者の決定「全部入れる」)

決定は `docs/decisions/README.md` (2026-12-11 の 3 行)。設計は `docs/design/設計_所有の注記.md`、測定は `w-own-measure.md`。この文書は実装の段取りと結果で、取り込み側が CHANGELOG・設計書・規則の表へ写す材料 (本枝は CHANGELOG・設計書の本文・`spec/rules/*.toml`・`spec/guarantees.toml`・`kasane.lock` を変えていない)。

## 1. できたこと (本枝 `w/own`)

| 項目 | 状態 |
|---|---|
| 決定の記録 (決定 39 の改訂・所有の注記を全部入れる・型つきの Ptr の追認) | 済 (`docs/decisions/README.md`)。`tests/kverify_lines.py` は行数を報告するだけ (上限なし)、`run_tests.py` の呼び方も合わせた |
| 署名の注記 (A) | 済。KIR の文面 `own ..`、下ろしが出す (`kir_borrowck::signature_notes`)、検算器が読む |
| frozen の印 | 済 (印の出し方と本体・呼び出しの検算)。E4 の (iii) への利用は未 (下の 4 章) |
| 出どころ・無効化・排他・署名との照合の検算 | 済。`kverify/borrow.rs` (新設)。`kir_borrowck.rs` の `check_func` の独立の複製 (設計 D7 の (a)) で、`Program` を引かず注記だけを読む |
| `own buf` (確保の注記) | 入れていない。持ち主 (`owners`) は `kir_borrowck` と同じ規則で検算器が本体から推す。下ろしの出す注記にするのは後の仕事 (4 章) |
| 規則の表の行 | 足していない (3 章に文面) |

## 2. KIR の文面の変化と lock への影響

追加は **モジュール先頭の表の行** `own <FQN> ..` だけ (`contract` の行の後ろ、`agg#` の前。関数の本体の行は変えていない):

```
own <FQN> ret <has_ref><amp><tp_only><multi> <戻り値の領域|->
own <FQN> fact <領域> <領域>                 # 見出しの 'a: 'b
own <FQN> p<i> <flows><mut><ref><carries><frozen> <outer> <inner,..|-> <tps|-> <lts|-> <off:end:領域;..|-> <sfo,..|-> <引数の文面 (%XX の逃がし)>
```

領域は `static` / `n:<名前>` / `e:<引数の添字>` (省略) / `local`。FQN の順・重複なし。`Module::own` (`OwnSig`・`OwnParam`) が持ち、`print_module` と `parse_module` が往復する (`reachable_from` は残る関数の注記だけを残す)。版の行は `kir 2` のまま: 注記が無い KIR は有効で、注記の無い関数の借用の確かめは前段のまま (検算外)。**版を上げなかった理由**: 上げると `MEM_TEXT` など固定の文面・全証明書が変わる一方、注記は任意で fail-soft なので版で分ける利点が小さい。上げるなら `VERSION_LINE` と試験の文面の置換だけ。

- **公開関数の KIR の hash (E9071・`api.kir`) は変わらない**: `trust::func_hash` は `print_func` (関数 1 つの文面) だけを hash するので、モジュールの表の行は入らない。依頼文の「変わることは避けられない」は、注記を関数の本体の行にした場合の話で、表の行にしたこの形では **影響するパッケージは無し・lock の受け入れ不要** (`ksn lock --diff` に出ない。全 36 パッケージの `ksn check` で E9071 なし)。
- 注記は関数の本体と独立に検算器が整合を見る (本体を注記と照らす)。注記の改ざんは「署名と本体の食い違い」か「注記が緩い (検算が弱くなる)」で、**弱い注記で通る** 余地は 4 章の (2) に書いた。
- モジュールの文面が大きくなる: examples/demo で `own` の行は 975 行 (std・core の関数を含む。使われる関数の注記だけ)。

## 3. 検算器の新しい規則の案 (規則の表 `spec/rules/kverify.toml`・`spec/guarantees.toml` には足していない)

次の行を後でまとめて入れる (rules_hash が変わり全 lock の受け入れが要る)。`file = "stage0/src/kverify/borrow.rs"`。`spec/tools/check_all.py` の「kverify の部品に規則の行がある」検査は `borrow` を除外して通している (行を入れるときに除外を外す)。

| id (案) | sym | 内容 |
|---|---|---|
| K16 | `shape` | 署名の注記の形: 注記の関数が KIR にある・領域の名前が読める・FQN の順 (パース) |
| K17 | `check_func` (出どころ) | 値ごとの出どころ `Loan` の前向きの不動点 (`Slot`・`Buf`・`Param`・`ParamIn`・`ParamFld`)。借用の入り口は `alloca` / `frame.bytes` / 注記の引数 / 呼び先の注記の `flows` |
| K18 | `check_func` (無効化) | `heap.free` / `heap.realloc` / move (ヌル書き込み) / `scope.end` の後に、無効になった `Buf` / `Slot` の出どころを持つ値が生きていてはならない |
| K19 | `check_func` (排他) | 同じ場所の独立した借用の同時生存で一方が可変なら誤り。場所の読み書きは生きている可変の借用 (書き込みなら共有も) と衝突すれば誤り |
| K20 | `check_func` (署名) | 戻り値と引数経由の書き込みの出どころは、注記の `ret` の領域・`outlives` の事実で説明できること (`solve`)。局所の借用の持ち出しは誤り |
| K21 | `check_func` (frozen) | 注記の `frozen` の引数は、番地の由来 (引数・再借用・欄・加算・bitcast・指す先から読んだ番地) への書き込み・解放・可変の借用・呼び先の `&mut` の引数への受け渡しが無い。`frozen` の印は共有参照にだけ付く |

誤りの文面は `BORROW_MARK` (`借用の検算 (所有の注記):`) で始まり、`cli.rs` の `lowering_report` が E9072 (処理系の不具合: 前段が通して検算器が止めた) にする。利用者向けの E3010・E3030 は出さない (設計 D2 の (b))。検算は `verify_module` の中 (`kverify::verify`) で `origin = user` の関数だけに掛け、誤りの関数は「下ろしの検査に失敗」で `lo.unsupported` に入る (VM では退避、check・`--release` では E9072)。判断できない形 (注記なし・引数の数の食い違い・戻り値の借用が値になる形) は誤りにせず見送り、`Stats` に数える。

## 4. 前段 (kir_borrowck) との関係・独立性・残る穴

1. **独立性の水準**: 検算器 `kverify/borrow.rs` は `kir_borrowck.rs` を呼ばず `Program`・AST を引かない (`ksn-verify` は依存なしのまま、`check_all.py` の 7b が通る)。ただし解析そのものは `check_func` の写し (設計 D7 の (a)) なので、**前段と同じ規則の誤りは検算器も共有する** (独立のコードだが独立の設計ではない)。独立のレビュー (決定 39 の改訂) で、規則そのものの健全性を見る観点: (a) 出どころの粗い近似 (`ELEMS` セル・`ParamIn`)、(b) `owners` の推定 (解放する値がスロットからの読み出しそのもの)、(c) move の検出 (同じブロックの load + null 書き込み)、(d) 呼び先の注記の `flows`・`writes_into` の型引数の近似。
2. **注記を信じる範囲**: 検算器は署名の注記を信じて本体と呼び出しを照らす。注記は下ろしが `parse_hdr` で出すので、前段の見出しの読みの誤り (`flows` の取りこぼしなど) は検算器に届く。注記の `frozen` は下ろしの保守的な型の判定 (D4 の (a): 基本型・`str`・配列・`std.vec.Vec`・`std.string.String` の共有参照だけ) を信じる。**注記の無い呼び先 (公理の補助・intrinsic) は frozen の引数を書かないとみなす** (それらの本体は公理の表・intrinsic の表が別に見る)。間接呼び出し (`CallIndirect`) は frozen を見ない。
3. **E3002・E3003 (所有: move 済みの再使用・線形の消費漏れ) は検算器に移していない**: 依頼の範囲は借用で、`check_func` の所有の部分は E9072 にしない (複製の中には残してあるが結果を捨てる)。移すなら `own.*` の前向きの解析を K22 として足す。
4. **E4 の (iii) への frozen の利用は未実装**: `arith.rs` の (i)(ii) の証明が、呼び出しを挟んだ `xs[i]` の `i < xs.len()` を、frozen の根からの `MemLoad` を「同じ長さの読み」として使う拡張をまだ持たない。必要な部品は揃っている (frozen の印・有効性の検算・番地の由来 `fz`)。次の作業: `arith.rs` の長さの事実の無効化 (呼び出しで消える) に、「frozen の引数の `len` の読みは呼び出しで消えない」を足し、呼び出し側の約束 (呼び出しの間 frozen の引数の指す先を誰も書かない) は K19 の排他で確かめる。試験: `設計_書き方の想定例.md` の添字の節の例が `panics never` で通る。
5. **`own buf` (確保の注記) 未実装**: 今は `owners` を本体から推す (`kir_borrowck` と同じ)。注記にすると検算器の推定が減るが、下ろしが確保ごとに持ち主のスロットを知る必要があり (`kir_lower_buf.rs`)、`kir_lower*` の変更が増えるので `w/mlast` の取り込みの後に。
6. **(b) の原因 (`kir_borrowck.rs:1845` の引数の数の食い違い)**: 測った結果、原因は **関数値の型引数 (`F: core.ops.Fn<..>`) を取る総称の関数で、閉包の引数が KIR では 2 つ (関数と環境) になる** こと (linear_ok の `fn_effects_bound_var_ok`・`fnbound_named_fn_matches`・`inferred_generic_fn_bound_pure` の 3 本・5 関数。36 パッケージでは 0 件)。見出しは 1 引数。直し方は、注記に引数ごとの KIR 上の幅 (`F: Fn` なら 2) を持たせて `Param(i)` の添字を KIR の引数の添字に写すこと。インスタンスごとに幅が変わりうる (関数の定数と閉包) ので、注記は FQN ごとでなくインスタンスの鍵ごとにする必要がある。今は検算器・`kir_borrowck` とも見送り (Unknown) で、`Stats::arity_mismatch` に数えている。(a)(c) の Unknown は検算器では「注記が無い」「型引数のインスタンスが無い」として見送りに一本化 (誤りにしない)。
7. **E9072 が正しいプログラムで新しく出ないこと**: 36 パッケージ (examples・apps・ui・selfhost)・`linear_ok/` 190 本で検算器の拒否 0、検算できた関数は計 4,385 (パッケージ 3,798 + linear_ok 587)。`stage0/tests/kverify_borrow.rs` の `verifier_never_refuses_correct_code` が見張る。拒否の既定の経路は前段の `kir_borrowck_union` (既定の `ksn check` ですでに KIR の E3010・E3030 を足している) が先に止めるので、検算器だけが止める形は前段との食い違い (不具合) だけ。

## 5. 検算器が自力で止める件数の推移 (unsound/ の借用の誤り 332 件、E3010・E3030 期待)

測り方 (`KSN_VERIFY_BORROW_PROBE=1`): AST の借用診断だけが致命でも下ろして、検算器の拒否の有無を数える (前段の診断とは別。`kir-only` は今は上位集合に変わっていて AST の診断を外せないため、依頼文の「今 79 件 / 24%」とは測り方が違う)。下ろせた 332 件中 269 件。

| 区切り | 内容 | 検算器が自力で止める件数 |
|---|---|---|
| (依頼文の起点) | `kir-only` の KIR の検査 | 79 / 332 (24%) |
| 縮小案 (署名の注記 + frozen) | 戻り値・書き込み先の領域の照合と frozen のみ | 24 / 332 (7%) |
| + 無効化 | free・realloc・move・`scope.end` の後の生存 | 60 / 332 (18%) |
| + 排他 (出どころは基盤として毎回) | 同じ場所の可変の借用と読み書きの衝突 | **85 / 332 (25.6%)** |

(区切りごとの内訳は、検算器の拒否メッセージの種別で数えた: 署名・frozen 29 ファイルに出現 / 無効化 36 / 排他 25。同じファイルが複数に出るので合計は 85 でない。表の累積は「その種別だけで止まるファイル数」を段ごとに数えた値。)

残りの 247 件は前段の取りこぼし (規則) か、下ろし側の未対応 (a)(c)(d) で、注記を足しても検算器は止められない (`w-own-measure.md` の見立てのとおり)。**1 つの区切りごとにコミットしてはいない** (4 章の 1 のとおり複製で一度に入ったため、内訳は拒否の種別から事後に数えた)。

## 6. 検証した範囲

- `cargo check` (`--profile dev-fast` の ksn、`--release --no-default-features --bins`、`-p ksn-verify` の単体 129 件) 通過。
- 新しい試験: `ksn-verify` の `borrow::tests` 12 件 (署名の照合の正しい形と誤りの形・局所の返却・可変の二重借用・frozen・形・往復・パースの拒否)、`stage0/tests/kverify_borrow.rs` 4 件 (注記が文面に出る・linear_ok の拒否 0・unsound の自力の停止の下限 80 (今 85)・代表の誤り)。
- `spec/tools/check_all.py` 通過 (`borrow` を規則の行の検査から除外)。
- 36 パッケージの `ksn check`: E9072 なし。
- `tests/engine_compare.py --floor tests/vm_fallback_floor.json` (`--ref-ksn` は test-hooks のビルドの写し、全群): 不一致 0 (check_ok 73・data 38・examples 18・linear_ok 189・perf 8 が一致、ref_skip 3・ref_timeout 2 は床どおり)。参照実行器 kir_exec と VM の一致は崩れていない (注記は実行系が読まない)。
- 注記の作る位置: 中断する関数の変換 (`kir_suspend::transform`) の後に作る (変換が関数を落とすと、落ちた関数の注記が形の検査 (`shape`) で残って落とし直しが進まなくなるため)。

## 7. 残り (この枝に収まらなかったもの)

1. E4 の (iii) への frozen の利用 (4 章の 4)。
2. `own buf` の下ろし側の注記 (4 章の 5)・E3002/E3003 の移植 (4 章の 3)。
3. (b) の直し (関数値の引数の幅。4 章の 6)。
4. 規則の表の行 K16〜K21 と `spec/guarantees.toml` の G1 の欄の更新 (「前段」→「検算 (前提つき)」)、`docs/checker-rule-map.md`・CHANGELOG・設計書の本文・explain への E9072 の説明の追記。
5. 独立のレビュー (決定 39 の改訂: 段の区切りごとに必須)。4 章の 1 の観点で `kverify/borrow.rs` を外部に見てもらう。
6. 全 `tests/` の検証 (`tests/run_tests.py`・`engine_compare.py`) は取り込み側の統合で。

## 8. 内部レビュー (サブエージェント 1 回。独立の外部レビューの代わりにはならない)

指摘 (未対応。外部レビューの入力にする):
1. 見送りが黙って検算外になる: 注記なし・壊れた注記・arity 不一致・`ret_lost` (戻りの検査だけでよいのに関数全体) ・`origin`/`link=` の属性で User 関数を外せる。直し: 本体のある User 関数に注記が無ければ誤りにする (「前段のまま」を証明書に出す形へ)、origin と本体・鍵の整合を見る、注記の `mut_ref`/`ref_param` を KIR の引数の型 (`Ref`/`MutRef`) と照らす。
2. frozen の番地の由来 `fz` の穴: `Field`/`Payload`/`Make`/`Select`/`Carry`・呼び出しの戻り値・別スロット経由・`Conv`・`FsRead` などの書き込み先の命令。frozen は今は E4 の (iii) に使っていないので実害は無いが、使う前に閉じる (閉じた命令の一覧にする)。
3. 誤拒否の余地: `fz` がフロー非依存 (ブロック引数の合流で片方が fz なら fz)。frozen 引数から読んだ Ptr を解放・再確保する inline 展開。
4. パース: `print_own` が FQN を escape しない (空白を含む FQN で欄がずれる)、`tps`/`lts`/`inner`/`sfo` の `,` を含む要素、`e:<i>` の範囲検査・`fld` の整合 (off < end・重複) が無い。

## 9. fast 層で見つかった誤拒否と直し

`par_test --tier fast` の 1 回目で 2 本落ちた (`vm_lower_uiapp`・`map_kasane`)。どちらも前段 (`kir_borrowck`) が Unknown で検査していなかった関数を検算器が検査して見つけた、`kir_borrowck` の複製が持つ近似の誤拒否:
1. 二段階の借用 `a.apply(a.get())` (可変の再借用が呼び出しまで活性化しない)。`Pairs` に two-phase の例外を足した (可変の再借用の使いが全部同じブロックの呼び出しの被演算子で、共有の借用の使いがその最初の呼び出しより前なら衝突にしない)。派生した借用の生存は見ない近似。
2. 型引数を持つ引数の関数 (`HashMap<K, V>::insert` の利用者の複製) の戻り値・書き込み先の領域の照合。型引数の借用の流れの近似が粗く正しい形を拒むので、注記に型引数を持つ引数がある関数では `cannot store` / `cannot return a borrow` を見送る (shortcut。出どころ・無効化・排他は掛ける)。外すには型引数の流れを注記に持たせる。
どちらも直した後の自力の停止は 85 件のまま。教訓: 検算器は前段より多くの関数を検査する (前段は Unknown で関数ごとに見送る)ので、誤拒否の洗い出しは全 tier で回すこと。

## 10. 検算器の拒否は関数を落とさない (kir_lower3 で見つかった)

最初の形 (拒否した関数を「下ろしの検査に失敗」で落とす) は、前段の `kir_borrowck` が落ちた関数を見て Unknown になり、`KSN_BORROWCK=kir` 系の試験 5 本 (kir_lower3) が診断を失って落ちた。拒否は `Lowered::borrow_rejects` (鍵, 理由) に別に持ち、関数は `module` に残す。`cli::lowering_report` が E9072 にする (処理系の不具合)。VM は拒否された関数も動かす (前段の借用検査が止めるのが本線で、検算器の拒否は報告用)。

## 11. 健全性の穴を塞いだ (取り込み前の追加)

内部レビュー (8 章) の穴のうち、検算器の層を外せるものを塞いだ。

1. fail-closed: 利用者の関数 (origin = user と、公理の表にも生成の補助の表にも無い origin = rt) で、署名の注記が無い・領域の名前が読めない・引数の数が合わないものは、外さずに E9072 にする (`borrow::exempt` だけが外れる: `link=`・標準ライブラリ・表にある rt)。注記を丸ごと外した KIR は証明書の出口 (`borrow::require_notes`) が止める。`origin=rt` の偽りは、表に無い鍵なら利用者の関数として検算に掛かる。`link=` の関数が本体を持てば `verify_module` が拒む。署名の照合ができない関数 (閉包・見出しが読めない関数型の引数・引数の数が合わない総称のインスタンス・導出の補助) は、下ろしが「弱い注記」(`ret` 行の 5 つ目の旗) を出し、出どころ・無効化・排他は検算する。弱い注記の数は証明書の G1 の欄に出す。見出しの読みで `->` の `>` を括弧の閉じと数える誤りは直さなかった (直すと前段が `fn(&u32) -> &'static u32` の引数を持つ正しい関数を拒み、kir_lower3 の下限 (linear_ok の下ろせた数) も割る。前段の精度の課題)。
2. frozen: 検算器が frozen の事実を使うのは「有効」と確かめられた引数だけ。由来が追えない形 (番地のメモリへの書き出し・注記の無い呼び先や間接呼び出しへ渡す・欄や包みなど番地を運びうる値への写し) や書き込みが見つかる引数は「事実を使わない」側に落とし、`Stats::frozen_demoted` に数えて証明書に出す。
3. `print_own` は FQN・領域・型引数・説明文を逃がし (空・`,`・`;`・空白・`%` を含む)、読み戻しと一致する。単体の試験 `arbitrary_fqn_and_items_round_trip`。欄 (`fld`・`sfo`・省略領域の添字) の形は shape が見る。
4. 型引数を持つ引数の関数の領域照合の見送りは外せなかった (`HashMap<K, V>::insert` の正しい形を拒む。前段の近似の精度)。見送った関数は `Stats::generic_sig_skipped` に数え、証明書の G1 の欄に「未検算」と出す。

ただし `ksn.` 頭の rt は外す (build・wasm が下ろしの後に足す補助が注記を持たないため。偽りの残る前提)。型の照合は単相でない鍵にだけ掛ける。

試験: ksn-verify 135 本 (追加 8 本)。測定: 36 パッケージ・linear_ok とも拒否 0。検算 4348 本のうち弱い注記 547・戻り値の照合なし 3・領域の照合を見送り 3。注記なし・引数の数の不一致は 0。unsound/ の自力の停止は 85 件のまま。
