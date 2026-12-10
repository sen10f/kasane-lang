# w/s3s6: 段 3 の項目の照合 (A) と段 6 の証明器の拡張 (B)

枝 `w/s3s6` (起点 `a7fd7752`)。CHANGELOG・設計書・stage3-audit.md・計画の表は未更新 (このメモを取り込み側が写す)。起点は w/s5kv (検算器の別クレート化 788ce8c5) より前: `stage0/src/kverify/` は今の起点では `stage0` の 1 モジュール (取り込み後の別クレートでも `kverify/arith.rs` の差分は `crate::kir` の参照だけなので、そのまま載るはず。**未検証**)。

## (A) 段 3 の項目の照合

stage3-audit.md の各行を、起点のコード・試験・docs/decisions・CHANGELOG の記録に照らした。全コーパスでの再実行 (W0020 の 0 件・`fmt(s)==s`・食い違い 0 など) はしていない (**未検証**。ファイルとコードの有無の確認だけ)。直すものは (A) では見つからなかった (小さく直せる未は無く、残りは cli.rs・設計の決定・段 5 の中身)。

| 項目 | 今の状態 | 差分・根拠 |
|---|---|---|
| 3.3 の信頼のビルドで深さの省略を 0 | 済 (変更なし) | `kir_llvm.rs` の `DEPTHSKIP`・`kir_term.rs` の `KSN_DEPTH_STATS`・`tests/kir_inline_depth.rs` が残る |
| const の評価の照合 (S3-6、`const_xcheck.rs`・E9066) | **段 5 に移った (置き換え済み)** | 21e857aa (D4・決定 41): 評価を木走査から `kir_exec` へ置き換え、`const_xcheck.rs`・E9066 は評価ごと消えた。試験は `stage0/tests/const_eval.rs`。stage3-audit.md の行は「済」でなく「段 5 の D4 で置き換え、照合は不要になり消えた」と書き直す。G7 の「const の照合の外の数」の欄 (cert.rs) は残る |
| MemLoad・MemStore の測定 (型つきの Ptr を入れるか) | 済 (測定) + **決定済み** | 入れる (docs/decisions/README.md の 2026-12-08 の行。段 5 で `Ty::Ptr(u32)`・区域の表・PtrAdd の型付け)。「決定が未」は外す。実装は枝 w/s5ptr |
| 検算器の部品置き場・SCC・depth・term・dom・unlowered | 済 (変更なし) | `kverify/{callgraph,depth,term,dom,lowered}.rs` |
| 検算器が下ろしと型推論を参照しない | 済。別クレート化は w/s5kv (788ce8c5、起点の後) | 起点では `verify_func`・`verify_module` が `kverify/verify.rs`、閉包の `crate::` は許可の 5 つ。取り込み後は依存なしの別クレート ksn-verify |
| VEC_REFS を KIR の属性に / kir_borrowck の Unknown | 一部 (変更なし) | `VEC_REFS` は無い。`kir_borrowck.rs` の `Outcome::Unknown` は残り、所有の注記 (設計_所有の注記.md、段 5 の後) が要る |
| origin を文面に・stdlib の hash・公理の表・信頼の表 | 一部 → **前進** | `spec/rules/axioms.toml` は存在する (「未整備」でなくなった)。公理の表と intrinsic の表の hash を証明書の前提にし、申告した syscall を記録と照らす (252b6163・1c53c089、段 5 D4・CONS-1)。標準ライブラリ KIR の関数ごとの hash の固定・信頼の表との照合 (user の帰属) は残り |
| 検算器の行数 (決定 39) | 済 (測定、古い) | 起点の `kverify/*.rs` 全体 (試験込み) 3,064 行 (arith 960・verify 1,023・term 293・dom 182・memstats 183・callgraph 138・depth 126・lowered 101・mod 58)。K12・K13・契約が入ったので前回の約 1,770 行 (本体) より増えた。試験を除く本体の数え直しはしていない (**未検証**)。1 万行の上限には余裕 |
| lock と証明書の効果を検算器の受理した KIR から取る | 一部 (変更なし) | G2 は `Func.uses` から。総称の pub の関数の宣言 (決定 41) と、ヘッダと表の照合は残り |
| F6 ruleset・F4 証明書の初版 | 済 (変更なし) | `spec/rules/` は 6 表 (axioms・canon・effects・kverify・proof・ruleset)、`cert.rs`・E9067・E9068 |
| fail-closed の条件 | 一部 → **ほぼ済** | 55758380 (`cli.rs` の `trust_gate`・E9070): 根の `fmt(s)==s`・依存の写し直しの不動点・const の打ち切りが受理の条件になり、G1・G4・G7 (uncertain の数・根と依存の `.ksn` の数・const の照合の外の数)・G9 (lock の照合)・G14 の欄が `cert.rs` にある。`panics never` の示せない関数の扱いは G4 の欄 (D5 の uncertain E4035 を数えるだけで止めない設計) |
| lock 版 4 の段 3 のキー (ruleset・api.kir・panic_points・props) | 未 → **済 (書き始め)** | `lockapi.rs` の `REC_KEYS` に `panic_points`・`props`、`API_KIR = "api_kir"`、`project.rs` が lock の `ruleset` を今の ksn と照らし (無くても E9048)、`api.kir` の hash の版を照らす。「既存の lock は書き直さない」(55758380) |
| G10 (hash の埋め込み・verify-bin) | 済 (一部) (変更なし) | `provenance.rs`・`tests/verify_bin.rs`・`tests/repro_check.py`。`--verify-reproducible`・`ksn audit`・musl の静的リンクは `cli.rs` に無く未 (cli.rs はこの枝で触らない) |
| 所有の注記の設計文書 | 済 (変更なし) | `docs/design/設計_所有の注記.md` |
| B3 | 一部 (変更なし) | `tests/oneway_ledger.py`・`oneway_ledger.json`・`--kir-hash`。rephrase.rs での台帳は未 |
| B5 の残り (len の影を TAST へ) / B2 の最終形 | 一部 (変更なし) | `fmt.rs` の `own_len` の引数・`own_len_method` が残る。見送り 0 の再測定はしていない (**未検証**) |
| B6 | 一部 (変更なし) | `spec/rules/canon.toml`・check_all の 10・11。fix の TAST 化・.sig を規則 O に・.orig の削除は未 (surface_fix.rs・rustisms.rs は `.ksnr` が置き換える予定) |
| B4 | 一部 (変更なし) | E2076〜E2078 は全面禁止 (台帳 0)。メソッドを値として渡す形・廃止 API の印は残り |
| 数え上げの while を for に (E2070) | 済 (変更なし) | `tast_rules/oneway.rs` |
| 証明: 段 A0・A-1・A-2 | 一部 → **前進** | 範囲型の `.get()` の区間 (範囲型の欄の読み出しを K12 が事実にする = w/s6ix) と、`x.get() ± 定数` の前段 (下の (B1))、契約の `len()` の項 (下の (B2)) が入った。除数 (NonZero)・配列の添字 (Below) の K12 の義務も w/s6ix で入った。残り: 一般の `v.len() - 1`・Vec・スライスの添字 (E4003、長さの同一性の証拠 E4 = 段 5 の型つきの Ptr の後)、`*`・単項 `-`・2 変数の `x.get() + y.get()` (今は型検査が整数と決めず W9040、`--release` で E9040)、前段と検算器の食い違いの TAST 位置への引き戻し (枝 w/s5ivl)、fuzz の判定・bench の取り直し |
| `.ksnr` 全体・`.ksnh` 0 本 | 別の枝 | 触らない |
| E1 の検証 | 未 → **一部** | w/e1s6 (0543b417): nemotron 26 課題で pass@1 7→12/26・E2076〜E2078 は 0 件・誤差の内 (回数 1)。「前段が通して検算器が拒んだ件数」(E9072 の件数) の集計は未。範囲型・契約を使う課題が無いので範囲型・契約の効きは測れていない |

「段 3 を閉じるのに残るもの」の更新案: 台帳 (B3)・B6 の fix の TAST 化・B2/B5 の見送り 0 の再測定・G10 の残り (`--verify-reproducible`・`ksn audit`・musl)・VEC_REFS/Unknown (所有の注記、段 5 の後)・標準ライブラリ KIR の関数ごとの hash・総称の pub の関数の宣言・lock の `effects` のヘッダ照合・E1 の E9072 件数。型つきの Ptr の決定は済 (入れる)。`.ksnr`・`.ksnh` は別の枝。

## (B1) 証明器が範囲型の `.get()` の区間を使う

### 何を入れたか (w/s6ix で検算器側は入っていた。前段が使っていなかった)

`panics never` の関数で、範囲型 `x` (区間 `[lo, hi]`) の `x.get() + k` / `k + x.get()` / `x.get() - k` (`k` は 0 以上の整数リテラル。接尾辞つき) が、`hi + k <= 型の最大` (`-` は `lo - k >= 型の最小`) のとき E4004 にならず `Trap` のまま下ろす。

- 判定は `kir_lower.rs::range_get_fits` の 1 つ (純関数)。検査 `check.rs::range_get_fits` (`tc_expr` の E4004 の判定の直前) と下ろし (`kir_lower.rs` の `+` `-` の `proven`) が共有する。`x.get()` の受け手の区間の引き方だけが違う (検査は型の環境、下ろしは `range_of_recv`)。
- 型は 64 ビット以下の整数だけ。128 ビットは対象外 (K12 の `proven` と同じ)。範囲型の区間が基の型に収まらない場合は偽。
- `x.get()` の型は検査の `ty_of` が決めないことがあるので、型は接尾辞つきのリテラルの側から取る。
- 検算器 K12 は変更なし: `range_of_val` が範囲型の欄の読み出しを `v >= lo`・`v <= hi` の事実にし (`Cx::new` の `rfacts`)、`proven()` が `x ± k` を確かめる。前段が通す形は K12 の部分集合 (リテラル k ≥ 0 の加減算だけ)。E9072 を新しく出す道は設計上無い。
- 例: `type t.Pct = u8 range 0..=100 pub` で `p.get() + 155u8`・`1u8 + p.get()` が通り、`p.get() + 156u8`・`p.get() - 1u8` は E4004 (区間が足りない)。`type t.Pos = u32 range 1..=50 pub` の `p.get() - 1u32` は通る。

### 入れていないもの

- 2 つの `get()` の加減算 (`p.get() + q.get()`): 型検査が整数と決めず E4004 でなく W9040 (`--release` で E9040) で止まる (既存の動作。受理されない)。K12 の `proven` は片方が定数の形だけ。
- 乗算・単項 `-`・`x.get() * k`。`k - x.get()` (左がリテラルの引き算)。
- `let y = p.get(); y + 1u8` のように局所に束縛し直す形 (区間の事実が名前に付かない)。

### 試験

- `stage0/tests/range_type.rs`: `range_get_arithmetic_is_proven_from_the_interval_and_agrees_on_vm_and_native` (check・`test --both` 1 通過・`build --release` = K12 が通る)、`range_get_arithmetic_needs_the_interval_to_fit` (6 形が E4004 / W9040 のまま)。
- `kverify::arith::tests::range_field_bounds_add_and_sub_of_a_literal` (範囲を落とした KIR・広い区間では証拠なし)。

## (B2) 契約の静的な証明に `len()` の項を足す

### 何を入れたか

共有の `&[T]` の引数 `v` の `v.len()` (契約の `pre v.len() >= 1`・`pre i < v.len()`・`post result < v.len()`) を、前段と K12 の両方が値として読む。

- 根拠: `&[T]` は KIR では `fat` 集成体 (`ptr@0`・`len@8`) の値で渡り、`v.len()` は `field v, +8` (純粋な読み出し)。入口の引数は関数の間ずっと同じ値 (入口へ戻る辺が無い) なので、同じ引数の `field v, +8` はどこで読んでも同じ数。`&Vec<T>` (長さは `load`・書き換わりうる)・`&mut`・入口の値でない参照は対象外 (従来どおり示せず E4043)。
- 共有: `kir.rs` の `CTerm::len_as_param(np)` が `Len(i, a)` を引数の並びの後ろの仮の引数 `Param(np + i, a)` に写す (`result.len()` の `usize::MAX` は写さない)。前段・K12 とも既存の `entry_facts` の導出を変えずにそのまま使う。
- K12 (`kverify/arith.rs`): `Cx` に `lenv` (入口の `fat` の引数 → 仮の値番号)・`canon` (その引数の `field v, +8` → 仮の値番号) を足し、比較の事実 (`val_facts` の `Cmp`) の値番号を `cn()` でそろえる。呼ぶ前の `pre` の `Len(k, a)` は `args[k]` が入口の `fat` の引数のときだけ値になり、`post` の `Len`・自分の `pre` の `Len` (`len_as_param` + 仮の引数の表) も同じ。`&&` の合流で事実を残す条件 (`retain`) には仮の値番号を通す (入口の引数の長さは作り直されない)。
- 前段 (`arith_proof.rs`): `W.slices` (共有の `&[T]` の引数の名前)、事実の鍵 `v.len()` (`Facts::remove_key` が `v` を消すとき `v.len()` も消す。`is_local_key` は `v` が閉包に触られていないことも見る)。`len_key` が `v.len()` の式 (`Call` の経路 `v.len` と `MCall`) を鍵にし、`rel` (比較の事実)・`call_pre_proven` (呼び先の `pre` の `Len`)・`exit` (`post` の `Len`)・`run` の `pre` の導入 (`len_as_param`) で使う。`v` が入口のまま (`ent`) のときだけ。`+` / `-` の証明 (`prove`・`wrapping_*`) は従来の `key()` のままで `v.len()` を項にしない (AR2 は `+`/`-` では維持)。

### 示せるようになった形・示せない形

通る: `if v.len() >= 1usize { f(v) }` (`pre v.len() >= 1`)、`if i < v.len() { get(v, i) }` (`pre i < v.len()`)、自分の `pre i < v.len()` から同じ項の呼び先へ、`post result < v.len()` (自分の `pre v.len() > 2` から)。
E4043 のまま: `i <= v.len()` の条件・別のスライスの長さ・`v` を書き換えた後・`&Vec<u8>` の引数・事実の持ち出し (自分の `pre` が無い)・`let v = ..` で隠した後。

### 試験

- `stage0/tests/contract.rs`: `slice_len_terms_are_proven_and_run_on_vm_and_native` (check・`test --both`・`build --release` で K12 が通る)、`unprovable_len_forms_keep_their_codes` (6 形が E4043)。
- `kverify::arith::tests::slice_len_of_an_entry_parameter_is_one_value` (別の読み出しの値でも同じ・条件なし・弱い比較・作り直した `fat`・自分の `pre` の偽造を拒む)。
- 通した: `cargo test --profile dev-fast` の `contract` 12・`range_type` 11・`arith_proof` 4・`distinct_type` 4・`kverify` 34 (bin の単体)。`cargo check --release` と `--no-default-features --bins` は通る。ほかの試験一式は回していない。

### 決めたこと

1. 仮の値番号は `consts` と同じ `u32::MAX` から降順の空き番号。`vty` に `usize` を入れる。
2. 入口の引数だけを対象にした (`incoming[0]` が空の関数)。入口へ戻る辺がある関数・ブロック引数の `fat` は事実を作らない (長さがループで変わる経路の健全性の議論を避ける)。
3. `&str` も KIR では `fat` だが、前段の対象は型の字面が `&[T]` のものだけ (`&str` の `len()` は未対応。足すのは `len_name` の `slices` の条件だけ)。K12 は `fat` なら通す (前段より強くてよい)。
4. 契約の `Len` を持つ呼び先を `&Vec<T>` で宣言するのは従来どおり書ける (`E0074` は所有の引数だけ)。その呼び出しは示せず E4043 (呼ぶ側が `panics may` なら実行時の確かめ)。

### 文面の案 (取り込み側が写す)

- docs/known-limitations.md・ALPHA.md (日英) の「契約の静的な証明は限られた形だけ」: 「`v.len()` の項・メソッド呼び出し・関数値は示せず E4043」を「`&[T]` の入口の引数の `v.len()` の項 (`pre v.len() >= 1`・`pre i < v.len()`) は示せる。`&Vec`・`&mut`・`&str`・書き換えた後の `v`・メソッド呼び出し・関数値は示せず E4043」に直す。範囲型の算術: 「範囲型の値の算術の証明は基の型の全範囲」を「`x.get() ± 整数リテラル` は範囲型の区間から示せる (`p.get() + 155u8`)。ほかの形は基の型の全範囲」に直す。
- docs/design/設計_証明の導入.md 2.3: 「証明器が `.get()` の区間を範囲から取る」を実装済みに (K12 は `AggDef.range` の欄 0 の読み出しを事実にする = w/s6ix、前段は `x.get() ± k`)。2.4: 「`len()` の項は取り下げ (AR2)」を「`&[T]` の入口の引数の `len()` だけ入れた」に。
- 設計_改修計画.md 段 6: 証明器の範囲型の利用・契約の `len()` の項を入れた (範囲は `x.get() ± 定数`、`len()` は `&[T]` の入口の引数だけ)。
- CHANGELOG の案: 「証明器が範囲型の `.get()` の区間を使い、契約の静的な証明に `&[T]` の引数の `len()` の項を足した (段 6)。`panics never` の関数で範囲型 `x` の `x.get() + k` / `k + x.get()` / `x.get() - k` を区間から溢れないと言えるとき受理し、検算器 K12 が範囲型の欄の区間から確かめ直す。契約の `pre v.len() >= 1`・`pre i < v.len()`・`post .. v.len()` を、入口のままの共有の `&[T]` の引数について呼ぶ直前の条件・自分の `pre` から示せるようにし、K12 は同じ引数の `field v, +8` を 1 つの値として確かめ直す。`&Vec`・`&mut` は従来どおり E4043。」
- spec/rules/kverify.toml: K12 の文面に「範囲型の欄の区間から `x ± k`」と「`&[T]` の入口の引数の長さを 1 つの値として契約の `len()` の項に使う」を足す (check_all の kverify の項の整合は **未検証**。この枝では spec/rules に触っていない)。

## 残り・未検証

- ほかの試験一式 (`par_test --tier fast`・`run_tests.py`・`check_all.py`・`doc_examples.py`・`engine_compare`) は回していない。`spec/rules/kverify.toml` の文面を変えていないので check_all の hash 検査は変わらないはず (**未検証**)。
- 契約の `Len` が `fat` 以外の型 (`&Vec`) の引数に付く表を K12 が読むとき、`lenv` に無いので値にならず拒む (安全側)。
- w/s5ivl (TAST と KIR の区間の突き合わせ)・w/s4wrap (Wrapping 周り)・w/s5ptr (`ptrcheck.rs`・`kir.rs` の型) と同じファイルを触った所: `arith_proof.rs` (W・Facts・run)、`kverify/arith.rs` (Cx・val_facts・unproven)、`kir.rs` (`impl CTerm` に 1 関数と CSide の注釈)、`check.rs` (E4004 の判定に 1 条件と 1 関数)、`kir_lower.rs` (`range_get_fits` と `+`/`-` の 1 行)。衝突があれば `range_get_fits` の呼び出し 2 か所と `len_as_param` の呼び出し (K12 の `Cx::new`・前段の `run`) を足し直せばよい。
