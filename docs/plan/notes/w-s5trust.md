# w/s5trust: user の関数の帰属の照合と証明書の欄 (段 5 の終わりの条件)

## 何をなぜ

信頼の変換 2.2 の 2 の「user のパッケージの帰属を確かめる」を入れた。前段 (下ろし) が `origin = user X` と付ける X は信じるしかなかったので、`[trusted]` の項目を持つ依存 X の関数が根の関数の取り違えで全権の扱いを受けないよう、検算器が hash の一覧と照らす。

- KIR (kir.rs): Module に `trust` (パッケージ → X だけを下ろしたときの総称でない関数の hash の一覧) と `owners` (前段が付けた鍵 → パッケージ)。文面は `trust <パッケージ> <hash>,..` (空は `-`)・`owner <鍵> <パッケージ>`。gen の行の後・scope の行の前。部分モジュール (`reachable`) は owners を残る関数に絞り、trust は残す。
- 検算器 (kverify/trust.rs、新規。dev で検算器が別クレート ksn-verify (依存 0) になったので、hash は自前の kverify/sha256.rs の `hex` で取る (sha2 は使わない)。閉包の試験の一覧に足した):
  - `func_hash` = lock の `api.kir` と同じ取り方 (`stable_text` + sha256。lockapi の `stable_kir` を移して共有)。
  - `standing(m)`: owners の関数ごとに `Trusted` (一覧と一致) / `Instance` (総称のインスタンス。hash で照らせない) / `Demoted` (一覧に無い。trust = none の user として扱う。誤りにはしない)。owners に無い関数は trust = none。
  - `check(m)`: 表の形の誤り (owner の関数が無い・origin が user でない・持ち主に trust の行が無い) を `verify_module` の誤りにする。
- 前段 (lockapi.rs `attach_trust`): 行のあるパッケージの定義の FQN (インスタンスは `<` の前) で owners を作り、X だけを下ろした KIR (None なら一覧が空 = 全部格下げ) から一覧を作る。cli の `ksn build --release` の経路から呼ばれる (下の「cli.rs の配線」)。
- 証明書 (cert.rs): `c.trusted` の全パッケージが信頼の表の行を持てば「帰属は照合済み」。G2 の facts に行数・一致・格下げ・総称のインスタンスの数。前提は `exemption: user のパッケージの帰属` を `user_generic_instance_origin` (総称のインスタンスの本数) に置き換える。行が無い依存があれば従来の前提 (未照合) を残す。性質の欄は、照合済みで `ksn.static.*` の関数 (STATIC_FN の免除を使う) が無いモジュールの G2・G6 だけ台帳の stage5 の列で出す (2.0.1 の「段 5 の後」と同じ文字列)。それ以外は stage3 の列のまま。STATIC_FN を使うモジュールは前提 `exemption STATIC_FN` も従来どおり載る。

## cli.rs の配線 (済み)

`ksn build` の `Some(e)` の枝 (cli.rs): 信頼のビルド (`cert_job` あり) のとき、`crate::policy::trusted` の名前に当たる依存ごとに、その依存の定義だけを `lower_user_lazy` で下ろした KIR を作り (`alone`)、`build_llvm` に渡す。`build_llvm` が全体の `lo.module` に `lockapi::attach_trust` を付けてから `llvm_exe` へ進むので、`print_module`・検算・証明書の前に trust・owners が入る。信頼のビルドでない呼び出しは `alone` が空で何もしない (従来の経路)。

## 強さの根拠 (`[trusted]` の無いビルドで G2・G6 が段 5 の列)

設計_信頼の変換.md 2.0.1 の「段 5 の後」の列は、(1) user の関数のパッケージの帰属が照合済み、(2) STATIC_FN の免除を使わない、の 2 つで書ける。`[trusted]` が無ければ全権の印のパッケージが無く、帰属を取り違えて全権の扱いを受ける関数もそもそも無いので、(1) は空虚に成り立つ (cert.rs の `attributed` は c.trusted の全パッケージが信頼の表の行を持つこと)。(2) は stage5 の条件に入れてあり、static を使うモジュールでは従来どおり段 3 の列と前提の `exemption STATIC_FN` が残る。`[trusted]` のあるビルドは attach_trust で全パッケージに行が付くので同じ条件で段 5 の列になる。総称のインスタンスは hash で照らせないので前提 `user_generic_instance_origin` に本数を載せる (強さは前提つき)。条件を満たさない (行が無い依存がある・STATIC_FN) ときは上げない。

## 試験

- `lockapi::tests::attach_trust_lists_hashes_of_the_dependency_alone` (単体): 持ち主は定義の FQN で決まる・全体の本体が違えば一覧に無く格下げ・X が下ろせなければ (`None`) 一覧が空で全部格下げ・`kverify::trust::check` が通る。
- `tests/trust_attribution.rs` (実ビルド): unsafe の面を持つ依存を根の `[trusted]` で承認した 2 パッケージを `ksn build --release` し、G2 の事実が「信頼の表 1 行・格下げ 0」、前提から `exemption: user のパッケージの帰属` が消え `user_generic_instance_origin` が載り、G2 の強さが台帳の stage5 になることを見る。
- 格下げの実ビルドでの試験は無い: 信頼の表は同じビルドの中で X 単独の下ろしから作るので、依存の本体を書き換えても一覧と全体が一緒に変わり、格下げは単独と全体の下ろしが食い違ったときにしか起きない (下の測定は 0 件)。格下げは単体の試験 (attach_trust・kverify::trust) で見ている。

## X 単独の下ろしと全体の下ろしの hash の食い違い (測定)

`[trusted]` を持つ examples・apps は無い。path 依存を持つ examples を scratch に写し、根の kasane.toml に `[trusted]` (`{ unsafe = {} }`) を足して `ksn build --release` し、証明書の G2 の事実を読んだ。

| 試料 | 依存 | 入口から届く総称でない関数 | 一覧と一致 | 格下げ | 総称のインスタンス |
|---|---|---|---|---|---|
| examples/kvapp | kvlib | 4 | 4 | 0 | 0 |
| examples/ui_demo | ui (ui/kasane。lock は scratch で作り直した) | 19 | 19 | 0 | 0 |
| tests/trust_attribution.rs | dep | 2 (one・twice) | 2 | 0 | 0 |

食い違い 0/25 (0%)。ただし数えたのは入口から届いて全体の KIR に残る関数だけ (reachable)。試料が小さく、X の外の総称を単相化した呼び先や関数値の署名を持つ依存は含まない (ui の届く関数にも総称のインスタンスは 0)。食い違いが出れば格下げ (安全側) になるだけ。

## 衝突・懸念

- w/s5ptr: kir.rs の Module の定義・print/parse の gen の周り・`reachable` の Module 構築・kir_lower の Module の 2 か所のリテラルに 1〜3 行ずつ足した (取り込み側で `trust: vec![], owners: vec![]` の足し忘れに注意)。印の属性 (`origin` の全権の版) は触っていない。w/s5ptr が「全権の扱い」を決めるときは `kverify::trust::standing` の `Trusted | Instance` だけを全権として引ける。
- lock の形: `api.kir` の hash は `func_hash` に移しただけで値は同じ (lock は変わらない)。信頼の表の一覧は lock にも証明書にも書いていない (KIR の文面の `trust` の行は kir_hash に入る)。X だけを下ろす経路を cli に足すと、lock に非公開の関数まで広げた一覧を持たせるかは未決 (今は KIR の文面だけ)。
- ハッシュが、全体の下ろしと X だけの下ろしで食い違う形 (関数値の署名 `sig#N` の添字、X の外の総称を単相化した呼び先の鍵) は `agg#N` の振り直し以外は正していない。食い違えば格下げ (安全側) になるだけだが、割合は未測定。
- 総称の判定は鍵に `<` を含むか。impl の総称のメソッドの鍵の形は未確認。

## 取り込み・未検証

- 取り込み (dev の ksn-verify 切り出し): kverify/mod.rs は dev で消えたので trust は kverify/lib.rs に載せ、`kverify` の別名にも足した。cert.rs の衝突は dev の公理の表の行 (`stdlib_axiom`・`stdlib_certificate`) と、この枝の STATIC_FN・帰属の条件つきの行を両方残した。
- spec/tools/check_all.py の「kverify の部品に規則の行がある」の例外に `trust` を足した。K の行を足すと ruleset の hash が変わり、依存を持つ lock (selfhost など) が E9048 になって作り直しになるので、行は lock を書き直す段で足す。
- 未検証: 総称のインスタンスを持つ依存・X の外の総称を単相化した呼び先を持つ依存での食い違いの割合 (試料に無かった)。実ビルドでの格下げの試験。
