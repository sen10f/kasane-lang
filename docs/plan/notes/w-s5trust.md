# w/s5trust: user の関数の帰属の照合と証明書の欄 (段 5 の終わりの条件)

## 何をなぜ

信頼の変換 2.2 の 2 の「user のパッケージの帰属を確かめる」を入れた。前段 (下ろし) が `origin = user X` と付ける X は信じるしかなかったので、`[trusted]` の項目を持つ依存 X の関数が根の関数の取り違えで全権の扱いを受けないよう、検算器が hash の一覧と照らす。

- KIR (kir.rs): Module に `trust` (パッケージ → X だけを下ろしたときの総称でない関数の hash の一覧) と `owners` (前段が付けた鍵 → パッケージ)。文面は `trust <パッケージ> <hash>,..` (空は `-`)・`owner <鍵> <パッケージ>`。gen の行の後・scope の行の前。部分モジュール (`reachable`) は owners を残る関数に絞り、trust は残す。
- 検算器 (kverify/trust.rs、新規。sha2 は kir_axioms が既に使うので依存は増えていない。閉包の試験の一覧に足した):
  - `func_hash` = lock の `api.kir` と同じ取り方 (`stable_text` + sha256。lockapi の `stable_kir` を移して共有)。
  - `standing(m)`: owners の関数ごとに `Trusted` (一覧と一致) / `Instance` (総称のインスタンス。hash で照らせない) / `Demoted` (一覧に無い。trust = none の user として扱う。誤りにはしない)。owners に無い関数は trust = none。
  - `check(m)`: 表の形の誤り (owner の関数が無い・origin が user でない・持ち主に trust の行が無い) を `verify_module` の誤りにする。
- 前段 (lockapi.rs `attach_trust`): 行のあるパッケージの定義の FQN (インスタンスは `<` の前) で owners を作り、X だけを下ろした KIR (None なら一覧が空 = 全部格下げ) から一覧を作る。cli からはまだ呼ばれない (下の「cli.rs に要る配線」)。
- 証明書 (cert.rs): `c.trusted` の全パッケージが信頼の表の行を持てば「帰属は照合済み」。G2 の facts に行数・一致・格下げ・総称のインスタンスの数。前提は `exemption: user のパッケージの帰属` を `user_generic_instance_origin` (総称のインスタンスの本数) に置き換える。行が無い依存があれば従来の前提 (未照合) を残す。性質の欄は、照合済みで `ksn.static.*` の関数 (STATIC_FN の免除を使う) が無いモジュールの G2・G6 だけ台帳の stage5 の列で出す (2.0.1 の「段 5 の後」と同じ文字列)。それ以外は stage3 の列のまま。STATIC_FN を使うモジュールは前提 `exemption STATIC_FN` も従来どおり載る。

## cli.rs に要る配線 (この枝では触っていない)

1. 信頼のビルドで、`crate::policy::trusted` が返す依存ごとに、その依存だけを下ろした KIR を作る (`lock` の add_stage3 に渡す KIR とは別。X だけの下ろし)。
2. 全体を下ろした `module` に `crate::lockapi::attach_trust(&mut module, &rows)` を、`print_module` して検算・証明書にかける前に呼ぶ。`rows: &[(&Package, Option<&Module>)]`。
3. 呼ぶまでは `m.trust` が空なので、`[trusted]` の依存があるビルドの証明書は従来どおり未照合 (stage3 の列) で出る。`[trusted]` が無いビルドは今から G2・G6 が stage5 の列になる (これは cli を触らずに出る)。

## 衝突・懸念

- w/s5ptr: kir.rs の Module の定義・print/parse の gen の周り・`reachable` の Module 構築・kir_lower の Module の 2 か所のリテラルに 1〜3 行ずつ足した (取り込み側で `trust: vec![], owners: vec![]` の足し忘れに注意)。印の属性 (`origin` の全権の版) は触っていない。w/s5ptr が「全権の扱い」を決めるときは `kverify::trust::standing` の `Trusted | Instance` だけを全権として引ける。
- lock の形: `api.kir` の hash は `func_hash` に移しただけで値は同じ (lock は変わらない)。信頼の表の一覧は lock にも証明書にも書いていない (KIR の文面の `trust` の行は kir_hash に入る)。X だけを下ろす経路を cli に足すと、lock に非公開の関数まで広げた一覧を持たせるかは未決 (今は KIR の文面だけ)。
- ハッシュが、全体の下ろしと X だけの下ろしで食い違う形 (関数値の署名 `sig#N` の添字、X の外の総称を単相化した呼び先の鍵) は `agg#N` の振り直し以外は正していない。食い違えば格下げ (安全側) になるだけだが、割合は未測定。
- 総称の判定は鍵に `<` を含むか。impl の総称のメソッドの鍵の形は未確認。

## 未検証

- 試験は kverify::trust の 2 本 (格下げと表の誤り・文面の往復) と、certificate.rs の 2 本の期待の更新だけ。`[trusted]` の依存を持つ実ビルドでの帰属の照合は cli の配線が無いので動かしていない。
- attach_trust は単体の試験なし (Package の構築が重い)。
