# 変更履歴

このファイルは Kasane のリリースごとの変更を記録します。形式は Keep a Changelog と Semantic Versioning に基づきます。

## [0.1.0-alpha.1] - 未リリース

### 信頼の変換 段 1b

- fmt の 100 文字の見送りを fold に渡し、畳めないときだけ非致命の W0020 を出す (stage1bc-steps.md の B2-2。切り替え b2 の下だけで、既定の fmt と check の出力は変えない): fix_syntax の書き換え (1 文のブロックの腕を 1 行にするなど) の結果が 100 文字を超えると今は書き換えを見送り、その形は正規形として受理されていた。`KSN_1B=b2` では、長くなる行がどれも括り出し・引数 1 つ 1 行の畳みで縮められるか (`fmt_hoist::can_shrink`) を見て、縮められるなら書き換えて後の hoist_long_lines に畳ませ、縮められないときだけ見送って記録する。check はその記録を非致命の W0020 (理由つき) にし、lint と一緒に check のキャッシュに載せるので、再利用した回にも出る。explain に W0020 を足した。理由ごとの件数を数える `tests/fold_floor.py` と表 `tests/fold_floor.json` (減る向きにしか変えない。コーパスに無いだけの理由は 1 で残す。run_tests.py に入れるのは B2-3) を足した。今のコーパス (apps・ui・selfhost・examples・E1 の参照解) の W0020 は 0 件。件数 0 の理由を誤りに切り替える所 (決定 16・Q4) は作っていない。試験は fmt_fix.rs の `b2_rewrite_over_100_columns_is_folded` (104 文字になる腕が畳まれて E0020、fmt の後は 100 文字以内で通る) と `b2_unfoldable_rewrite_is_skipped_with_w0020` (閉包の頭で畳めない行は W0020 だけで exit 0、キャッシュから再利用した 2 回目にも出る)。どちらも直す前に落ちることを確かめた。`KSN_1B` なしの check は段 1a のバイナリと 1 バイトも違わない (check_diff 1717 件)。
- fmt の字句の規則を、文字列・文字のある行にもリテラルの中身を伏せて当てる (stage1bc-steps.md の B2-1。切り替え b2 の下だけで、既定の fmt の出力は変えない): fmt.rs に `mask_lits` (字句で文字列と文字のリテラルを見つけ、中身を同じ文字数の埋め字にする。寿命の `'a` は残す) と `on_masked` (伏せた行で照らし、結果のリテラルを数と形を確かめて元に戻す。合わなければ書き換えない) を足し、`KSN_1B=b2` のときは fix_forms (bool_if・no-op の参照・使わない腕の束縛)、let_tail、fix_lists (uses などの並び) が `"`・`'` を理由に見送らない。使わない腕の束縛は、文字列の中の同じ名前を使いと数えなくなった。b2 では、今は fmt が直せずに E0002 で残る 1 行の `if name == "admin" { true } else { false }` や、`link ".."` のある extern の uses の並びも fmt が直す。試験は fmt_fix.rs の `b2_*` 6 本 (文字列の bool_if・`Err(_e) => core.panic.panic("x")`・文字列の右辺の let_tail・文字のリテラルの bool_if・link のある extern・リテラルの中の形を書き換えない反対の試験。直す前に 5 本が落ちることを確かめた)。手順書の「寿命を書いた行の bool_if」は、本体の行の寿命が E3021 で拒まれるので文字のリテラルで確かめた。Kasane の match にガードは無い (文法 175 行) ので、手順書のガードの腕の項目は反対の試験 (fmt が触らない) だけにした。fmt_fix_diff の `KSN_1B=<全部>` に、b2 で `Err(_e)` が `Err(_)` になる linear_ok の 5 本を既知の差として足した (fix の前は E0020 で実行を比べられない)。`KSN_1B` なしの check は段 1a のバイナリと 1 バイトも違わない (check_diff 1717 件)。
- fmt と fix が判定を変えないことの差分試験 `tests/fmt_fix_diff.py` を足し、run_tests.py から回す (stage1bc-steps.md の B5a。受理は変えない): stage0/tests/data の diag・linear_ok・unsound・check_ok の生のファイル (計 1772 本) に `ksn fix` (fmt も当てる) を当て、前後で (1) `check --json` の符号の集合 (直しの付いていた診断・E0020・fix の後に消えた E00xx を除く)、(2) `KSN_DUMP_KIR` の KIR (値と閉包の番号を振り直す。違えば `ksn run` の結果)、(3)「kir: 未対応」の件数を比べる。apps・ui・selfhost・examples の全パッケージと E1 の参照解 (計 68) は、写しに `ksn fix` を当ててソースが変わらないことを見る。既定と `KSN_1B=<全部>` の 2 通りで、キャッシュなしで回す (16 並列で約 6 分)。初めて回して出た差 33 件 (各通り) は理由つきで `tests/fmt_fix_diff_known.json` に置いた (表に無い差は失敗、無くなった差は note)。中身: fix の E4001・E4002 の直しが効果と panics を広げて判定を変えるもの 24 件 (E4004 が消える 1・呼び出し元の uses を広げて E4025 になる 8・E4002 が残る 15。C2b・B5b で見直す)、fmt が型注釈の別名を正規の名前にして E2053 が出るもの 4 件、致命の字句の誤りに隠れていた診断が現れるもの 3 件、同じ原因の後追いの E2044 が消えるもの 1 件、`while true` を `loop` に直して KIR が違い、fix の前は E0020 で走らせて比べられないもの 1 件。fmt_fix.rs の実行できる例と手元の答案は入力に入れていない。
- 段 1b の規則の切り替えと D3 の分類の表を置いた (stage1bc-steps.md の 1bS。振る舞いは変えない): 隠しの `KSN_1B=<規則,…>` (b2・d3・c2diag・noweaken・divlit・rn・constsize) と `rule1b::rule_on` を置き、値を check のキャッシュのファイル全体の鍵 (`file_key`) に混ぜた (E0020 と lint の結果は鍵が同じなら前の結果を返すので、混ぜないと切と入の結果が混ざる。全部が切なら鍵は今までと同じ)。`stage0/src/d3_table.rs` に d3-unsupported.md の表 (同じ文をまとめた 180 行。fix と正規形は 10 行) を理由の文で引ける形で置き、`ksn check --native --json` の W9040 に `d3_class` (fix・canon・lower) と `d3_row` (表の行) を足した (人の読む形は変えない)。コーパスを数える `tests/d3_tally.py` を足し (run_tests.py に入れるのは D3-3)、初めて実測した: apps・ui・selfhost・examples・E1 の参照解は W9040 が 0 件、linear_ok は「下ろし」18 件で、誤りにする候補 (fix・正規形) はコーパスに 0 件だった (grep の上限は `.unwrap_or(` の 35)。表に無い理由が 3 種類 (下ろしの検査に失敗・配列を値で回す for・Vec / String の借用の置き場。どれも「対象外」の語を使わない) 出たので、226〜228 の「下ろし」として表に足した。試験は `cache_incremental.rs::check_cache_key_includes_ksn_1b` (直す前に落ちることを確かめた)・`native_lowering_warn.rs::json_w9040_carries_d3_class_and_table_row` と、d3_table・rule1b の単体の試験 (表の各行の文が kir_lower*.rs に現れること)。`KSN_1B` を付けない check の出力は段 1a のバイナリと 1 バイトも違わない (check_diff、1717 件)。
- 下の文書の食い違いを直した (stage1bc-steps.md の 1bP、文書だけ): 利用者の承認 Q1 (2026-12-06) により、設計_信頼の変換.md の 2.7 の「LLM の負担」・5 章の退避の行・7.3 の段 1b の D3 の前半を、改修計画の決定 10 (書き換え先のある 2 分類だけを誤りにし、「下ろしを直すしかない」形は警告と `trusted = false`) に合わせた (改訂 7)。E4004 の Option の主案を上の 3 本 (信頼の変換 2.3・改修計画の決定 17・証明の導入 2.1) にそろえて match の `return None` にし、書き方の想定例 3.3 の診断と fix の例・U8、入力言語と拡張子 4.2 の算術の行 (戻り値の型で決まる 3 通り) を直した。d3-unsupported.md は行 150 (所有物を持つ ok_or) を D3-0 で下ろしを直して消す行にし、行 124 の場所を :3648 に、件数を fix 5・正規形 6・下ろし 213 (計 224、誤りにする対象 11) に直した。解いた 5 件を trust-overhaul-open.md から消した。

### 信頼の変換 段 1a

- `ksn lock --diff` と `sudo ksn approve` に、人が速くレビューするための 2 つを足した (利用者の指示「何が違うのか視覚的にわかる」「人間が高速でレビューするには」の 1 と 2): (1) 端末では、行の一部が変わった `-`・`+` の行の、変わった語だけを太字の反転にする (similar の `inline`。丸ごと足した・消した行は行の色だけ。語ごとに `shown` を掛けてから囲む)。(2) 依存の見出しのすぐ下に「できることの変化」の要約を出す: C の関数 (extern) の追加・変更・削除、extern を使う回数 (extern の FQN そのものの道の呼び出しと関数の値を字句で数え、文字列の中の名前・`extern`・`fn` の宣言・`x.名` のメソッドは数えない)、unsafe のモジュールの増減と `unsafe` の数、native の表と C のソースの変化、変わった unsafe のソースの行の増減、最後に `=> NEW: …` (新しい C の関数・その初めての使用・unsafe のモジュール・`unsafe` の増加・native) か、`=> no new …; read the changes in the diff below` か、面がまったく同じで門の他の行 (E9060・E9064) も無いときだけの緑の `=> no change in what it can do`。要約は lock の記録 (AI も書ける) からではなく、差分の本文と同じ基準の承認した面 (hash を照らした保存庫の中身。今と同じ hash なら今の中身、初めての承認と新しく全権になった面は空、本文を出さない項目は今の中身) と今の面から ksn がその場で作る (確認役が、要約が `[trusted]` の hash で比べていて、新しく全権になった依存の全文の上に緑の「変化なし」を出すことと、消しただけの変更も緑になることを見つけたので直した)。承認した中身がこの機械に無ければ、比べられないと言って今の力だけを出す。トークンは今まで通り要約と色を含まない。試験 `trust_policy.rs::capability_summary_says_what_the_change_adds`・`capability_summary_uses_the_same_base_as_the_body` (要約の基準を `[trusted]` に戻した写しで落ちることを確かめた) を足し、`diff_is_colored_on_a_terminal_only` を語の反転に合わせた。数え方の限界は known-limitations の日英に書いた。
- `ksn lock --diff` と `sudo ksn approve` の表示に色を付けた (利用者の指示「シンタックスハイライト的な色を付けるべき」): サンドボックスの実機で、色の無い unified diff は承認する人に読みにくかった。標準出力が端末のとき (`CLICOLOR_FORCE` が 0 以外なら常に、`NO_COLOR` が空でなければ付けない)、diff の `-` を赤・`+` を緑・`@@` を水色・ファイルの見出しと依存の見出しを太字、全文表示の行番号を薄く、門に掛かる `[E9060]`・`[E9063]`・`[E9064]`・`[pending]`・`[unapproved]` を太字の赤 (他のコードは黄)、承認のコマンドを緑にする。行の色は行を作った所 (similar の diff の見出し・`@@`・変更の行、全文の見出しと行番号) で決め、中身の文字の形からは決めない (中身が `++ ` で始まる追加行を見出しの色にしない、非 ASCII の文脈行で落ちない)。依存の中身は今まで通り見えない文字と ESC を `\u{XXXX}` にしてから色を付けるので、中身は色の符号を偽れない。トークンは色の無い文面から作るので変わらない。確認で、`[E9060]` などの見出しの下の文面が lock の記録 (AI も書ける) の署名・モジュール名・ライブラリ名をそのまま端末に出しており、ESC で上の差分を消せた (色を付ける前からの穴) ので、その文面と依存の source・部品の名前にも同じ置き換えを掛けた。試験 `trust_policy.rs::diff_is_colored_on_a_terminal_only` (色の符号を除くと端末でないときと同じ文面とトークン、`NO_COLOR` で色が消える、依存の中身と lock の記録の ESC は `\u{001B}`) を足し、lock の記録の置き換えを外した写しで落ちることを確かめた。試験の補助 `lock_token::tokens` は外の `CLICOLOR_FORCE` で色が付いてもトークンを取り出す。`sudo` は既定で `NO_COLOR` を落とすので、`sudo ksn approve` の色は `| cat` で消す。
- `sudo ksn approve` の画面も差分を出す: 承認した面の中身は利用者のキャッシュにしか無かったので、HOME が root のものに変わる `sudo` では root から見えず、`ksn lock --diff` で人が見た差分が `sudo ksn approve` では全文表示に変わっていた (サンドボックスの実機で確かめた)。`sudo ksn approve` (と `--baseline`) は、承認した面の中身を root の持ち物の記録の隣 `/etc/ksn/approvals/surfaces/<hash>.surface` (0644) にも置き、`project::stored_surface` はキャッシュの次にそこを読む (読むときに hash と照らすのはキャッシュと同じ)。試験 `trust_policy.rs::g4_approve_shows_the_diff_from_the_record_without_the_user_cache` (空のキャッシュで打つ approve と次の lock --diff が記録の隣の中身から差分を出す) を足し、置かない写しで落ちることを確かめた。
- `ksn lock --diff` の読める形の確認で見つかった弱い所を直した: G4 が有効でも差分の基準が根の `[trusted]` (AI も書ける) の hash だったので、AI が保存庫に入れた偽の基準に `[trusted]` を向けて差分を小さく見せられた (`[trusted]` を今の hash にすると差分そのものが出なかった) → G4 では root の持ち物の記録の hash を基準にし、`[trusted]` が今の hash でも記録からの差を出し、基準の hash もトークンに入れる。保存庫の名前に FIFO を置くと `ksn lock --diff`・check・LSP が止まった → 通常のファイルだけを O_NOFOLLOW・O_NONBLOCK で 64 MiB まで読む。表示と hash を面の別々の読みから作っていた → 1 回の読み (`surface_read`) から作る。`ksn update` の後の初めての承認で `ksn lock --diff` が何も出さなかった → 根の `[trusted]` にも枠にも承認の無い面は `[unapproved]` の行と全文と承認待ちの書き方を出す (終了コードは 0 のまま)。枠が承認する面は門に掛からない変化で全文を出さない。合成した部品 (`[unsafe] modules` の一覧・extern のヘッダ) の偽の `-`・`+` の行と "No newline" を出さない。行ごとの名前だけの accept の案内を落とし、最後のトークンの行だけが案内する。見えない文字の置き換えを一般カテゴリ Cf の全部・異体字セレクタ・ハングルの埋め字に広げ、行末の CR は警告ではなく別の 1 行で言う。E5001 の `[trusted]` の行の案内に `ksn lock --diff` で全文を見ることを足した。試験 `trust_policy.rs` に 6 本を足した。

- `ksn lock --diff` を人が読める形にした (利用者の指示「もっと人間が読みやすい形式で出力する」): 以前は E9063 (承認の失効) が面の hash の新旧と lock の記録 (モジュール名・extern のヘッダ・native の名前) の差しか出さず、unsafe のモジュールの本文の変更 (unsafe の理由の文字列など) は何が変わったか読めないので、人が中身を見ずに承認することになっていた (lock と承認の記録には hash しか無く、前の中身がどこにも無かった)。面の hash を求めるとき (`project.rs::surface_hashes`。check・`lock --diff`・`lock --accept`・`approve`) に、hash を作った部品を中身の番地の保存庫 `<KSN_CACHE_DIR>/surfaces/<hash>.surface` に書き (中身は hash したバイト列そのもの。部品は `surface_parts` の 1 か所で作る。root では書かない)、読むときは hash を求め直して名前と合うものだけを使う (`stored_surface`。AI がキャッシュに書いた偽物は使わない)。`ksn lock --diff` (と `lock --accept`・`sudo ksn approve` の表示) は依存ごとの見出し (名前と取得元) の下に、起きたことを平易な英文で (コードは `[E9063]` の形、hash は先頭 12 桁)、面の説明を 1 行、承認した中身と今の中身の部品ごとの unified diff を出し、最後にトークンの行を置く。保存が無い・合わないとき、承認待ちの `{}`、根の `[trusted]` に hash の無い面と新しく全権になる依存の面は、今の全文を行番号付きで出す。依存の中身の制御文字 (ESC を含む)・双方向の書き換え・幅の無い文字は `\u{XXXX}` にして警告を 1 行出す (Trojan Source のように見える差分と中身を食い違わせない)。check の E9063 は差分の本文を出さず (LSP にも出るため)、変わった部品の名前と `ksn lock --diff` を案内する。トークンは面の hash を含むので見せた中身に結び付く (表示の本文そのものは保存庫の有無で利用者ごとに変わり、`sudo` の root では HOME が変わって差分が全文表示になるので入れない)。試験 `trust_policy.rs` の `surface_change_is_shown_as_a_file_diff`・`forged_or_missing_surface_store_falls_back_to_the_whole_text`・`bidi_and_control_characters_are_escaped_in_the_diff`・`pending_and_first_approval_show_the_whole_surface` を足して直す前に落ちることを確かめ、`lock_v2.rs::g2_accept_writes_the_trusted_hash` の承認待ちの全文の照合を新しい形に合わせた。
- G4 の確認: `sudo ksn approve` は root で走るので、依存を vendor とキャッシュからだけ読み、git もネットワークも使わないことを試験 `trust_policy.rs::g4_approve_never_fetches_dependencies` で固定した (取得されていない依存は E9010 で止まり、先に普通の利用者で `ksn update` を打つ)。挙動の変更は無い。
- G4 の確認: 記録の無い依存は、根の `[trusted]` に無い全権の依存を枠が承認するときだけ通していたので、基準 (`sudo ksn approve --baseline`) の後に足した全権でない依存は記録が無いまま通り、その後の効果の広がりを AI が lock に書いても比べる元が無く止まらなかった。手順書の「記録の無い依存は、枠が覆えば枠による承認、覆わなければ止める」に合わせ、記録の無い依存は枠が根と依存の全体を覆う (`policy::outside` が空) ときだけ通し、ほかは E9064 (`dep: the dependency is not in the approval record`) で止める (`ksn lock --diff` にも入るので、名前だけの `ksn lock --accept` では通らず `sudo ksn approve <依存>@<トークン>` で記録する)。あわせて E9064 を `check_lock` に移し、LSP の増分検査 (前回の kasane.lock の診断を捨てて `check_lock` だけを足し直す) でも消えないようにした。試験 `trust_policy.rs::g4_dependency_added_after_the_baseline_needs_a_record` を足した。
- G4: root の持ち物の承認の記録を入れた (利用者の決定 2026-12-04「人の承認を AI が代わりに打てない形」)。以前は G1 のトークンを `ksn lock --diff` の出力から AI も読め、`kasane.lock` と `[trusted]` も AI が書けるので、人の承認を AI が代わりに打てた。枠 `/etc/ksn/policy.toml` に `approvals = "root"` があるときだけ有効で、門に掛かる承認は人が `sudo ksn approve <依存>@<トークン>` で `/etc/ksn/approvals/<根の正規の絶対パスの sha256 の先頭 16 桁>.toml` に書いた記録 (依存ごとの lock の項目と `[trusted]` の面の hash。root の持ち物・0644、一時ファイルからの rename) でしか効かない。`ksn approve` は実効 uid が root でなければ終了コード 2 で拒み、トークンの門は `ksn lock --accept` と同じで、lock と `[trusted]` を書いた後に記録を書く (書いた kasane.toml・kasane.lock は根のディレクトリの持ち主に戻す)。有効なとき `ksn lock --accept` は門に掛かる依存を終了コード 2 で拒んで `sudo ksn approve` を案内し、`ksn lock --diff` は記録からの差も差分とトークンに入れる。check・build・run・test は、今の lock と `[trusted]` を記録と G1 と同じ判定で比べ、門に掛かる差を新しい E9064 で止める (手で書き換えた広がりも止まる。狭まりは止めない。記録の無い依存は、根の `[trusted]` に無く枠が承認するものだけ通す)。有効にした直後は `sudo ksn approve --baseline` が今の状態を全部記録する。記録と置き場の確かめは枠と同じで、満たさない記録は警告を出して無いものとする。無効なときは今どおりで、根の `[trusted]` に人の承認があれば check の要約に人の承認は AI の手で偽れることを 1 行出す。試験は test-hooks の差し替え (`KSN_TEST_APPROVALS`) の下で回し、uid と mode の確かめは単体試験で引数を渡す。

- T7: lib の無い extern を禁じ、`link` に書けるライブラリを制限した (決定 S1・S5)。以前は `link "記号"` が VM でホストのどの共有ライブラリの記号でも (`dlsym(RTLD_DEFAULT)` と `[native] dynamic` を順に) 引け、ネイティブではリンク時に何にでも解決し、`link "./libx.so:記号"` のようなパスやファイル名も書けたので、宣言からどのライブラリに触るかが分からなかった。今は `link "<ライブラリ>:記号"` が必須で、ライブラリは論理名 `c` (libc)・`m` (libm) か、宣言したパッケージの `[native]` に挙げた名前 (static のアーカイブ `native/libfoo.a` なら `foo`、dynamic の名前) だけ。lib の無い形は E1031、パス・ファイル名・`[native]` に無い名前は E1032 (wasm の `env:` と Windows の `msvcrt` は制限の外。標準ライブラリのファイル (rt_panic・tls) は検査の対象外)。static の名前はリンク時に解決し (VM は `[native] dynamic` の同じ名前から引く)、dynamic の名前は search の下の共有ライブラリの絶対パスから実行時に引く (`project.rs::native_link`)。ELF のネイティブは `[native]` のライブラリを `--as-needed` でつなぎ、実行時に引くだけのライブラリを DT_NEEDED に載せない。E1030 (`ksn_rt_`) はライブラリを添えた形でも記号で見る。`ksn bindgen --c` は `--link <名前>` を必須にし、パスやファイル名を拒む。ui の 48 個の extern を `link "ksnui:…"` に移し (examples/ui_demo の `[trusted]` と lock を承認し直した)、examples の ffi・shapes・tutorial_ffi・tutorial_bindgen を `[native] dynamic` の名前に、試験・文書の ksnl の lib の無い extern を `c:`・`m:` に移した。試験 check_diag.rs::t7_extern_link_names_c_m_or_a_native_library と diag の E1031・E1032 を足し、パスで共有ライブラリを引いていた FFI の試験 (ffi_native・kir_native・kir_native_gaps8・ffi_userdata・ffi_relative_link・native_link・http_tls・bindgen_c・windows_ffi_struct・windows_interp_struct_cb) を `[native] dynamic` の名前に直した。

- G3: 枠 (人が置く全体の許可) による承認を入れた。枠は `/etc/ksn/policy.toml` の 1 か所だけで (環境変数・`~/.config`・パッケージの中からの上書きは無い。Linux 以外では無い)、ksn は読む前にファイルと `/etc/ksn`・`/etc` が root の持ち物で group と other が書けないことを確かめ、満たさなければ枠を無視して警告を 1 行出す。書式は効果の上限 `effects = [...]` と、根の `[trusted]` と同じ形の `[trusted]` (全権の依存の名前と面の hash) だけ。根と依存の関数の効果 (`uses`) が上限の中で、根の `[trusted]` に無い全権の依存の面の hash がすべて枠に載っていれば、それらの依存を承認済みとして扱う (check・build・run のたびに計算し直す)。外れたら E5001・E9024 に枠からはみ出した所だけを添える。人が `[trusted]` に書いた依存 (失効・承認待ちを含む) には枠を効かせないので、人の承認からの広がりは枠の中でも E9063 と lock の E9060 で止まる。check の要約と `ksn lock --diff` は枠が承認したとき `note: approved by: dep (policy sha256:…)` を出す。lock に承認の種類のキーは足していない (決定 23)。試験 `trust_policy.rs` (枠の場所の差し替え `KSN_TEST_POLICY` は feature `test-hooks` の下だけで効く) の 4 本と `policy.rs` の単体試験 2 本 (持ち主と書き込みの権・書式) を足し、承認を外した写しで 2 本が落ちることを確かめた。前提: AI のアカウントに sudo が無く、ksn の実行体を AI が書けないこと。WSL は Windows の側から `wsl -u root` で root になれるので、そこでは OS の守りは効かない。

- G2: `ksn lock --accept 依存@<トークン>` (G1 の門を通った承認) が、根の `kasane.toml` の `[trusted]` の人が書いた項目 (承認待ちの `{}`・面が変わって失効した hash) に今の面の hash を書くようにした。以前は承認しても `[trusted]` は変わらず、人が E5001・E9024・E9063 の示す hash を書き写す必要があり、承認待ちの `{}` は `ksn lock --diff` に何も出ないので承認の道が無かった。承認待ちの項目は `ksn lock --diff` に面の全文 (extern のヘッダ・`[unsafe] modules`・native のライブラリ) とトークンを出し、門に掛ける (名前だけと `--all` は拒む)。依存の名前と項目は足さず (人だけが書く)、kasane.toml は tomlstrict の正規形でコメントを保ち、一時ファイルからの rename で書く。`reviewed_from` は段 2b まで受けないので書かない。E9063 と承認待ちの文面はトークンでの承認を案内する。試験 `lock_v2.rs::g2_accept_writes_the_trusted_hash` (直す前は落ちた) と、`ksn fix` と LSP が `[trusted]` を書かないことを固定する `lsp.rs::g2_fix_and_lsp_do_not_write_trusted` を足し、`removed_extern_is_e9062_and_a_changed_link_name_is_e9060` はトークンの承認だけで通る形に直した。`sec_deps.rs` の lock を記録し直す補助は、人の書いた `[trusted]` を見る試験のため kasane.toml を戻す。
- `ksn fmt` が、同じ行の `alloc.` より前に ASCII でない文字があると panic していた (`end ` の判定が文字の位置でバイトを切っていた)。文字で比べるようにし、単体試験 `fmt.rs::rewrite_alloc_tests` を足した。
- 試験 `cache_incremental::a_tampered_shared_ksn_is_not_used` が、キャッシュの共有の ksn (走っている ksn のハードリンク) にその場で書き足して、試験の ksn 本体 (`target/release/ksn`) の末尾を壊していた。これがフル検証の「既知の失敗」とバイナリの作り直しの原因だった。改ざんは別の inode の写しで作り、ソースを変えて新しいエントリで共有実体が使われないことを確かめる形にした。

- R1: 名前 `ksn` を処理系の予約にした。パッケージ名・依存名の `ksn` は E9004、別の名前のパッケージでも定義の FQN やモジュールの道 (`src/ksn/`) が `ksn` で始まる形は E1001 (`test` / `impl` もモジュールの先頭で拒む)。以前は `name = "ksn"` のパッケージが処理系の生成する補助と同じ鍵 `ksn.thr.*` の関数を定義でき、KIR の効果の包含の検査の名前による免除に当てられた (攻撃の見本 4b、再現は `stage0/tests/data/unsound/name_ksn/`)。`ksn new ksn` と `ksn refactor rename` で `ksn` を名前の部分に使う形も拒む。利用者の関数 `X.new` による免除 (見本 4a) はこれでは塞がらない (F3 で扱う)。
- V1: `std.net.TcpStream` の `fd`・`read_try`・`write_try` を std の中だけにした。以前は `fd` が `pub` で、`read_try` / `write_try` は `pub` が無いのに、メソッドの可視性の検査が `.sig` のメソッドを引かず利用者のコードから呼べた (fd を取り出して閉じた後に使う・期限を飛ばして読み書きする道)。`net.sig` の `fd` の `pub` を外し、検査が `.sig` のメソッドも見るようにして、std の外からの呼び出しを E1124 にした (構文 `pub(std)` は足さない)。std の `.ksnl` の非 `pub` なメソッドの呼び出し (`std.http.Decoder.consume` など) も、利用者が `pub` を足せないので E1119 から E1124 に変わる (道の形 `std.x.f(..)` の非 `pub` は今までどおり E1119)。std の中 (`std.tls`・`std.net` の `read` / `write`) は今までどおり使える。
- L1: `kasane.lock` の依存の api の記録に、`pub` に関係なくすべての `extern` を鍵 `extern:<FQN>` と `link` 名つきのヘッダで載せた。以前は `pub` の無い `extern` が記録されず、依存の版上げで C の関数の入口が増えても、`link` 名が替わって呼ぶ C の関数が替わっても止まらなかった。`extern` が増えた・`link` 名が変わったのは E9060、消えたのは E9062。旧い記録 (公開の `extern` を FQN の鍵で持つ) は読むときに `extern:` の鍵に読み替えるので、lock の版は上げず、公開の `extern` だけの依存はそのまま通る。非公開の `extern` を持つ git 依存は一度 E9060 で止まるので、差分を見て `ksn lock --accept <依存>` で受け入れる。
- T1: 根の `kasane.toml` の `[trusted]` (`dep = { unsafe = { hash = "sha256:…" }, link = { … }, native = { … } }`) を受けるようにした (以前は E9007 の知らない表)。項目は `unsafe`・`link`・`native` だけ (他は E9007)、各項目は `hash` (`sha256:` と 64 桁の小文字の 16 進) を持つか、承認待ちの `{}` (止まる条件 S5 の決定。承認ではないので効かない) にする。項目の無い行・中身があるのに `hash` の無い項目・`reviewed_from` (段 2b まで) は E9012。`ksn fmt` の正規形では節の順を `package, unsafe, native, trusted, dependencies` にする。この段では受けるだけで、依存の許可にはまだ効かない (T3 以降)。依存の `kasane.toml` の `[trusted]` は読んでも効かせない。
- U1: ui の C の橋 (`ksnui_*.c` / `.h`・`build.sh`) を `ui/native/` から `ui/kasane/native/` (ui のパッケージの中) へ移し、`libksnui.a` / `.so` と取ってきた部品 (`third_party/`) もそこに作るようにした (利用者の決定 S3)。以前は `ui/kasane/kasane.toml` の `[native] static` が `../native/libksnui.a` とパッケージの外を指し、ui を依存として hash すると E9016 で止まった。`ui/kasane` の `[native]` は `static = ["native/libksnui.a"]`・`search = ["native", "native/third_party/lib"]` になり、パッケージの外を指すものは無い。`ui/kasane/golden`・`ui/kasane/smoke`・`examples/ui_demo` の `[native]`、`ui/tools/run_golden.sh`、ui の試験の libksnui の有無の判定も新しい場所に合わせた。既にビルドした人は `ui/kasane/native/build.sh` を回し直す (古い `ui/native/` の生成物は git の外に残る)。
- T3: 依存が自分の `[unsafe] modules` に挙げたモジュールの許可を、根の `kasane.toml` の `[trusted]` の `unsafe` の hash が今の面の hash (依存の `[unsafe] modules` の文面とそのモジュールの `src/` の `.ksnl`) と一致するときだけ効かせるようにした (攻撃の見本 2a・5 の依存の自己許可を塞ぐ)。以前は依存が自分の kasane.toml だけで unsafe・extern・`core.ptr` を使えた。行が無い・承認待ちの `{}` は承認なしとして E5001 で止まり、文面は依存のファイルなら「根の [trusted] に無い」「承認待ち」「承認が失効した」を言い分け、書くべき行と今の面の hash を示す (`ksn fix` は書かない)。承認の後に面が変わると E9063 (承認の失効。新しい符号) で止まり、旧 → 新の hash と `kasane.lock` が記録した `[unsafe] modules` の差を出す。面に触らない版上げでは承認が続く。依存の許可は依存の `tests/` には効かせない (読まれない)。移行: `examples/ui_demo` に `[trusted] ui = { unsafe = { hash = … } }` を足した (ui の unsafe のモジュールを変えたら hash を書き直す)。
- T4: 依存の extern の宣言を、根の `kasane.toml` の `[trusted]` の `link` の hash が今の link の面の hash (extern の正規のヘッダを link 名ごと fqn の順に並べたもの) と一致するときだけ受けるようにした (信頼の変換 3.1 の 3 項目の 2 つ目)。以前は依存の unsafe を承認すると、その中の extern が名指すホストのライブラリの読み込みと記号の引き当ても黙って認められた。link は unsafe を前提にし、unsafe の承認だけ・承認待ちの `link = {}` は extern ごとに E5001 (link の文面) で止まり、link だけを認めても依存の `[unsafe] modules` は効かない。extern のヘッダ (link 名) を変えた版上げは link の承認を失効させ (E9063、`kasane.lock` の extern の記録の差を添える)、unsafe の本体だけの編集は link の承認を切らない。E5001・E9063 の文面は今の面の hash を正規形の順 (`link`・`unsafe`) に並べた書くべき 1 行を示す。移行として `examples/ui_demo` の `[trusted]` に `ui` の `link` の hash を足した。
- M1: パッケージ単位の全権の印と「全権の依存を経由」の印を付けた。印は、効いている許可 (根は自分の `[unsafe] modules`、依存は根の `[trusted]` の `unsafe`・`link` の承認が今の面の hash と一致するもの。link は unsafe を前提にするので、link だけの承認には付けない) か `[native]` を持つパッケージ (std・core・alloc を除く) に付き、経由は依存のグラフを推移的にたどって求める。以前は extern・core.ptr・`[native]` で何でもできるパッケージ (攻撃の見本 6 の取っ手の偽造、見本 5 の関数値の読み替えを含む) とそれに依存するパッケージが、`ksn check` でも `ksn unsafe` でも他と見分けられなかった。`ksn check` は印があるとき 1 行の要約 (`note: full power (…): ui [unsafe, link, native]; via full power: demo via ui`) を出し、`--json` では `full_power`・`via_full_power` の 1 行を出す。`ksn unsafe` は各パッケージに `full power:` の行 (JSON は `full_power`・`via_full_power`) を足した。印は表示 (と後の G1 の門) にだけ使い、check の合否は変えない。関数単位の推移 (葉の「申告」の印) は段 2 から。
- L2: `path` と `registry` の依存も、`git` と同じく `kasane.lock` に `hash` と公開の署名・効果 (`[[package.api]]`・`unsafe_modules`・`native_libs`) を記録して照らすようにした (信頼の変換 2.8・決定 29、改修計画の決定 12)。以前は `path` の依存は名前と取り出し元だけで hash も署名も記録されず (同じ作業ツリーにあることを信頼の理由にしていた)、`registry` の依存は hash だけで、版上げで効果が広がっても止まらなかった。`ksn update`・`ksn lock` が 3 種とも同じ形で書き、check の照合 (`project::verify_lock`) も 3 種を共通に比べる: `path` の依存の本体を編集すると E9022 (`ksn update` で記録し直す)、効果が広がれば `ksn update` の後も E9060〜E9062 で止まり `ksn lock --accept <依存>` が要る (`ksn lock --accept` は `path` の依存も受ける)。依存があるのに版 1 の lock は `path` の依存だけでも拒む (版 1 は api を記録しない)。`kasane.lock` の正規形の検査は `path` の依存の `hash` と記録を受けるようにした。試験 `lock_v3.rs::path_dependencies_are_recorded_and_compared`・`deps_registry.rs::registry_dependency_api_is_recorded_and_widening_is_e9060`・`toml_strict.rs::lock_hash_of_path_deps_is_checked` を足し、`lock_v2.rs` の「path は記録されない」試験を逆にした (直す前はどれも落ちた)。確認で、推移的な path の依存の記録と照合、path の依存だけの lock の版 1 の拒否を固定する試験 `lock_v3.rs::transitive_path_dependencies_are_recorded_and_version_1_is_refused` を足した (版 1 の拒否を path の依存に掛けない形に戻すと落ちる)。手で書いた path の lock を使う試験は `ksn update` で書く形に直し、試験が使う `examples/kvapp`・`ui/kasane/tree`・`ui/kasane/event`・`stage0/tests/data` の path の依存の lock を作り直した (残りのリポジトリの lock は L3)。explain の E9022、チートシートの日英、known-limitations の日英、チュートリアルの日英、checker-rule-map、保証 G9 を合わせた。
- L3: L2 で版 1 のまま残っていたリポジトリの `kasane.lock` (`examples/tutorial_ui`・`examples/ui_demo`、`selfhost` の borrow・driver・effects・fmt・lower・resolve・types、`ui/kasane` とその app・scroll・widgets の 13 本) を `ksn update` で版 2 に作り直し、`path` の依存の `hash` と公開の署名・効果を記録した (L2 の後は依存があるのに版 1 の lock は拒まれ、これらのパッケージの `ksn check` が止まっていた)。これで `path` の依存を持つ追跡下のパッケージ 21 本の lock がすべて版 2 で `path` の依存ごとに `hash` を持ち、`ksn update` をもう一度回しても変わらない。確認で、`ui/kasane/event/README.md` に残っていた「lock は版 1 に固定し `ksn update` を回さない」という L2 より前の案内を、版 2 で path の依存 (推移的な `ui_layout` を含む) を記録し、依存を編集したら E9022 の後に `ksn update` で記録し直す形に直した。挙動の変更は無い。
- T5: 依存の `[native]` (static・dynamic・search の C のライブラリ。起動時にコードを走らせうる) を、根の `kasane.toml` の `[trusted]` の `native` の hash が今の native の面の hash (`[native]` の表と static のアーカイブの横の C のソースと作る手順) と一致するときだけ受けるようにした (信頼の変換 3.1 の 3 項目の 3 つ目、攻撃の見本 2b)。以前は依存自身の `[unsafe] native = true` だけで受理され、根が名指しせずに lock に載った。承認が無い・承認待ちの `native = {}`・失効した依存は E9024 (根の承認の文面) で止まり、`[native]` の表を変えた版上げは E9063 (`kasane.lock` の `native_libs` の差を添える) になる。依存自身の `native = true` は依存の宣言として残す (無ければ今どおり E9024) が承認には数えない。依存の `[native]` は今もリンクされない (根の manifest だけ)。E5001・E9024・E9063 が示す書くべき 1 行は `link`・`native`・`unsafe` の順に今の面の hash を並べる。全権の印の依存の `native` も承認が効いているときだけ付ける。試験 `sec_deps.rs::t5_dependency_native_needs_the_root_native_approval`・`t5_self_native_dependency_needs_root_trust` (見本 2b を `stage0/tests/data/unsound/self_native` に置いた) を足し (直す前は両方落ちた)、M1 の試験と `native_link.rs` の依存の `[native]` の試験は根の承認を書く形に直した。移行として `examples/ui_demo` の `[trusted]` に `ui` の `native` の hash (ksn check が示した値) を足した。確認で、照らす所を `check_lock` の中から `full_check_loaded` へ移した: LSP の増分検査 (`analyze_slice`) は `check_lock` を足し直す一方で `kasane.toml` の前回の診断も残すので、E9024 が 2 つ重なり全体検査と一致しなかった (試験 `cache_incremental.rs::lsp_incremental_does_not_repeat_the_native_e9024`、直す前は落ちた)。
- G1: `ksn lock --accept` に承認の門 (改修計画 A6) を入れた。以前は E9060 の広がりも `ksn lock --accept <依存>` や `--accept --all` で確認なしに通り、診断の案内どおりに打てば門を抜けられた。`ksn lock --diff` は依存ごとに、差分の文面と今の記録 (署名・`unsafe_modules`・`native_libs`・面の hash) の hash から作るトークン `依存@<8桁>` を出し、門に掛かる依存 (E9060、根の `[trusted]` の面の hash と今の面の食い違い E9063、全権の印や「経由」の増加。前の印は lock の記録の `unsafe_modules`・extern・`native_libs`・`deps` から求め、キーは足さない) は、今の差分と一致するトークンを添えた `--accept 依存@<トークン>` でしか承認できない。名前だけ・`--all`・違うトークン・古い差分のトークンは終了コード 2 で拒み、何も書かない。E9061・E9062 だけの依存は今どおり名前と `--all` で通る。check の E9060 の文面もトークンでの承認を案内する。トークンは `--diff` の出力から AI も読めるので、人の承認の偽造は止めない (G3 の後で決める)。試験 lock_v2.rs の g1_gated_changes_need_the_token_of_the_current_diff・g1_a_new_full_power_mark_is_gated を足し (直す前は落ちた)、広がりを承認していた lock_v2・lock_v3・native_link・deps_registry・sec_deps の試験をトークンで承認する形に直した (補助 tests/common/lock_token.rs)。explain の E9060〜E9063、cli のヘルプ、チートシートの日英、known-limitations の日英、checker-rule-map、保証 G2 の tests と reason を合わせた。
- F3a: KIR の関数 (`Func`) に出どころ `origin` (`user`・`stdlib`・`rt`) を持たせた。下ろしは、埋め込みの標準ライブラリで定義された関数 (総称のインスタンスと extern を含む) を `stdlib`、下ろしが作る補助 (`ksn.*`・派生の `$eq` などの生成の関数・async の枠の `.new`・`.poll`・`.resume`・`.pending`・`dyn` の補助・実行器の KIR) を `rt`、ほかを `user` にする。KIR の文面では関数の見出しの末尾に `origin=stdlib` / `origin=rt` を書き、`user` は省く (`origin=user` と書けば読み込みで拒む。版は `kir 1` のまま)。以前の KIR は fqn・key・uses などしか持たず、`ksn.` や `std.` で始まる関数が本当に処理系の補助や標準ライブラリなのかを KIR だけでは区別できなかった (SOUND-2)。今回は印を付けて表示と往復で保つだけで、検査の免除はまだ名前の前置きで決まる (F3b〜F3d で表引きに置き換える)。試験 `kir_lower.rs::kir_functions_carry_their_origin` と単体試験 `kir.rs::origin_prints_parses_and_omits_user` を足した。
- F3b: 公理の表の初版 `stage0/src/kir_axioms.rs` を足した。下ろしが作る実行時の補助のうち本体がプログラムによらないもの (`ksn.ptr.check_*`・`ksn.ptr.pin`、`ksn.thr` の固定の補助 (new・release・ent・start・has_pending・lock・unlock・minit・mlock・munlock・rwrd・rwwr・rwunlock)、`ksn.chan.rt` の固定の補助と `ksn.chan.grow`・`free`、`ksn.atm.*`) の 43 行を、名前・署名・本体の hash (KIR の文面の SHA-256)・uses・panic で持つ。panic する行は前提の印を持ち、スレッドの表の満杯とロックの deadlock・null の検査を G4 の除外として名前で書く (決定 S2。`JoinHandle.join` などは panics never のまま)。以前はこれらの補助と生成の補助 (`ksn.thr.exec`・`run_one`・`join`・`wait`、`ksn.chan.rt.wait`・`waitsend`、async の worker の入口) が、9 個の効果を全部並べた偽の uses と panics may を持っていた (`kir_lower_thread.rs`・`kir_lower_chan.rs`・`kir_lower_task.rs`)。固定の補助は表の uses と panics を付け (例: lock は `uses=[] panics=never`、new は `[alloc]`、start は `[thread]`、`ksn.chan.free` は `[]`)、生成の補助はプログラムの入口 (`ksn.thr.site.*`) の効果の和 (`suspend` を除く。持たせると状態機械の変換に掛かる)、worker の入口は `ksn.task.worker_main` と同じ `[alloc]` にした。検査の免除はまだ名前の前置きで決まり、表は照合に使わない (F3d で表引きに置き換える。生成の補助の表は F3c)。試験 `kir_lower.rs::fixed_runtime_helpers_carry_their_real_effects` (直す前は落ちた) と、表の各行が下ろしの本体と合い表に無い固定の補助が無いことを見る単体試験 `kir_lower.rs::axiom_tests::axioms_match_the_lowered_helpers` を足した。
- F3c: KIR のモジュールに生成の補助の表 `gen` を足し、命令 `eff.note` (効果の注釈) を足した。下ろしがプログラムごとに作る補助 (`ksn.thr.exec`・`run_one`・`join`・`wait`・`ksn.thr.site.*`、`ksn.chan.rt.wait`・`waitsend`、async の実行器 `ksn.task.*`、枠の `.new`・`.poll`) の鍵を表に載せ、鍵の完全一致と `origin = rt` の組で引く (`Module::is_gen`。同じ鍵の関数が `origin = rt` でなければ下ろしの検査が落とす)。文面では版の行の後に `gen <鍵>` の行を鍵の順に書く。`std.thread.spawn` の spawn の命令と、閉包・タスク・中断する関数の枠の new (`K.new`) の直前に `%n:unit = eff.note uses[..] may|never` を置き、走らせる閉包 (定義の関数の効果を持つ) や中断する関数の効果を値で持たせる (実行・VM・LLVM は何もせず、最適化でも消さない)。以前の KIR は閉包・タスクの効果を命令に持たず、生成の補助が何の効果の和なのかを KIR だけでは照らせなかった (SOUND-2・FEAS-1)。また、中断する関数 `t.work` の枠の補助の鍵 `t.work.new` に利用者の関数を置く形が check・run を通り、下ろしは鍵の重複で退避していたので、中断する関数 F の `F.new`・`F.poll`・`F.resume`・`F.pending` と同じ FQN の定義を重複の定義 (E1103) として止める (段 1a の検証「利用者の関数を生成の補助の鍵と同じ名前にした形」。`ksn.thr.*` などは R1 の E1001 で止まる)。免除の判定はまだ名前の前置きで、表と注釈はまだ照合に使わない (F3d)。見本を `stage0/tests/data/unsound/name_gen_collision/` に置き、試験 `sec_deps.rs::f3c_user_function_on_a_frame_helper_key_is_rejected` と `kir_lower.rs::spawn_and_frame_new_carry_effect_notes` を足した (直す前は両方落ちた)。
- F3d: KIR の検査 (`kir.rs::verify_module`) の名前の前置きによる免除を表引きに置き換えた。以前は鍵が `.new`・`.poll` で終わる関数と `ksn.thr.`・`ksn.chan.`・`ksn.atm.`・`ksn.task.` で始まる関数を、呼ばれる側としても呼び出し元としても効果 (と一部は panic) の包含から外していた (kir.rs の呼び出しの腕と kir_suspend.rs の `exempt_uses`)。利用者の関数 `app.Evil.new` (攻撃の見本 4a) や `origin = rt` でも表に無い `ksn.thr.*` は、前段を抜ければ KIR の検査を素通りした。今は (1) 公理の表 (F3b) の鍵の `origin = rt` の関数は行 (署名・本体の hash・uses・panic) と照らし、呼び出し元で免除するのは行の前提の印だけ (panic: スレッドの表の満杯・ロックの deadlock・null の検査。uses: `ksn.chan.grow` の `alloc`。通路の伸長は `std.sync.channel` (`uses [alloc]`) で受けた割り当て器を使い、`std.sync.Sender.send` の宣言 `uses [thread]` は alloc を申告しないので、表の `USES_PREMISE` に前提として書いた)、(2) 生成の補助の表 (F3c) の関数は本体の効果を命令 `eff.note` の和と照らし、それを呼ぶ関数では関数単位の包含を見ず、`eff.note` はそれを含む関数の uses と panics に含まれなければならない (設計の (i)〜(iii))。名前の免除は `ksn.const.`・`ksn.static.` だけが残る。`ksn kir <関数>` やネイティブのビルドが使う部分モジュール (`Module::reachable_from`) は、生成の補助を含むなら、落とした関数の `eff.note` の和を 1 つの関数 `ksn.notes` (`origin = rt`、本体は注釈だけ) に移す (`ksn.thr.exec` や実行器は呼ばれない spawn の site や枠も呼ぶので、注釈の和を全体と同じに保たないと照らせない。検査は名前を見ない)。下ろしの退避は、入れる前後で linear_ok・examples・apps・ui・selfhost・perf・stage0/tests/data の全パッケージの `KSN_S5_METER` の未対応の行が一致した (差 0)。単体試験 `kir.rs` の `f3d_user_new_and_poll_keys_are_not_exempt`・`f3d_runtime_prefixes_without_a_table_row_are_not_exempt`・`f3d_generated_helpers_are_checked_against_the_effect_notes`・`f3d_premises_come_from_the_axiom_table` を足し (名前の免除を戻すと前の 3 本が落ちる)、見本 4a を `stage0/tests/data/unsound/name_new/` に置いて `sec_deps.rs::f3d_user_new_key_does_not_hide_effects` を足し、`spec/tools/check_all.py` に検査の名前の免除が無いことを grep で見る段を足した。
- V2a: 根つきの書きの Dir `std.fs.WriteDir` (linear) を足した (細分化 3.1、信頼の変換 2.11)。以前は根つきで開けるのは読みの `std.fs.Dir.open_file_beneath` だけで、書くには `std.fs.create` などにパスを連結して渡すしかなく、根の外へ出る `..`・symlink を拒めなかった。`WriteDir.open(path)` で開き、`create_beneath(rel)` (作る・切り詰める)・`append_beneath(rel)` (追記) が、読みと同じ規則 (`..`・絶対パス・NUL を拒み、Linux は openat2 の RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS、無ければ成分ごとの O_NOFOLLOW) で `File` を返す。読みの `Dir` から書く道は型で無い (E1108)。Dir から WriteDir へ変える関数は置かない。効果は `io.fs` のまま (葉の細分化は段 2a)。KIR は `fs.create_beneath`・`fs.append_beneath` を足し、VM・参照実行器・木走査・LLVM (`ksn_rt_sys_writebeneath`) に下ろした。Windows と wasm は `Err`。試験 `fs_rooted.rs` の 2 本 (VM・木走査・ネイティブで根の中だけに書き symlink を拒む、Dir に書くと E1108・偽造は E1122・捨てると E3006) と単体試験を足した。保証 G11 の取っ手の型の表 `[handles]` を台帳に置き、`check_guarantees.py` が `spec/stdlib` の `linear` と照らす。

### 信頼の変換 段 0 (基準線と台帳)

- 文書を今に合わせた (stage1bc-steps.md の 0P): 自走の計画の段 0 の G13 の行を済に、進み具合を 2026-12-06 の状態 (26 課題の Rust 版・D1・G13・範囲の章は済、E1 は max_tokens 32000 に固定、残りは FFI の課題・CSV・測定) に直した。決定の記録の 2 章に、FFI の課題は `[trusted]` の依存を使う側の形にする・その分母は 26 と別にする・G13 の基準線は記録だけ・B1 の章 (設計_書き方は1通り.md 13 章) は決定 8 の範囲で既定として採る、の 4 つを書き、13 章の「承認待ち」を外した。
- E1 の結果を 1 回 1 行で `bench/e1.csv` (コミットする) に書く `bench/e1_csv.py` を足した (bench/results/ は追跡の外なので、前後比較の数が残らなかった)。列は札・モデル・pass@1・pass@4・1 回目の正規形・fix の後に残る診断の課題あたり平均 (決定 9 の門の値)・1 回目の符号の分布・トークンなどで、以後の E1 の数え方はこの列に従う。12-03 の e1b の 6 回分は 結果.md の表と一致した。
- G13 (停止の一部) の基準線: 判定の部品 `stage0/src/kir_term.rs` と隠しの `KSN_TERM_STATS=1` (`ksn check` が利用者の関数ごとに total か may_diverge の理由を stderr に出す)、数える道具 `tests/term_stats.py` と表 `tests/term_baseline.json` を足した。total は apps 19%・examples 32%・E1 の参照解 35%。閉包は単相化で直接の呼び出しになり (`indirect` 0 件)、2.13 の「今の状態」と違う結果は無かった (`docs/plan/実装計画.d/g13-term-stats.md`)。合否は変えない。
- D1: 言語仕様を作り直して `spec/language.md` に入れ、正本にした (利用者の決定 2026-12-06。英語版は段 3 の後)。旧い仕様書の章立て (1〜10 章) を保ち、各章を今の実装と照らして書き直し、確認役の指摘 27 件を当てた。`spec/tools/spec_refs.py` (check_all.py の 8 番目) が、リポジトリの「仕様 n.m」の参照がすべて spec/language.md の見出しを指すかを照らす (今は 214 件)。`tests/doc_examples.py` は既定で spec/language.md の例も ksn で検査する。
- 保証 G1〜G10 の台帳 `spec/guarantees.toml` を置き、`spec/tools/check_guarantees.py` (check_all.py から呼ぶ) が、各行の試験の名前が実在する `#[test]` の関数かを照らす。
- D5 が決まらないで黙る件数を理由ごとに数える隠しの環境変数 `KSN_D5_STATS=1` を足し (判定は変えない)、`tests/uncertain_floor.py` が `tests/uncertain_floor.json` の下限を超えないかを run_tests.py で照らす (stdlib 50・apps 31・ui 48・selfhost 0・examples 47 関数)。
- E1 に io.fs・io.net・thread・time・process を使う課題を 6 本足した (fs_append・fs_count_lines・net_loopback・thread_sum・time_sleep・process_status)。FFI の課題は評価の kasane.toml が `[unsafe] modules` を持たないので保留。
- `bench/run_bench.py --lang rust` で同じ課題を Rust で解かせる基準線の道を足した (課題 20 本に `rust/` の宣言・試験・参照解、`bench/verify_rust_reference.py`)。
- 新しい 6 課題 (fs_append・fs_count_lines・net_loopback・thread_sum・time_sleep・process_status) にも `rust/` の宣言・試験・参照解を足した。`--lang rust` の対象はこれで E1 の 26 課題すべてになり、Kasane と同じ課題の集合で比べられる。
- 範囲の証明 (切ってある) の AR1・AR2 は取りこぼしではなく誤った証明だったので、再現を `unsound/` に足した (今の既定では E4004)。深さ 102 をバンドルへの退避なしにネイティブで確かめる試験を足した。
- KIR の自前の線形検査 (`KSN_BORROWCK=kir,own`) が、`std.process` の値の受け手のメソッド (`Command.spawn`・`output`・`cancel`・`Child.wait`) を消費と見ず、正しいコードを E3003 で拒んでいた (新しい課題 process_status の参照解で見つかった)。下ろしで受け手の消費を注釈するようにし、`linear_ok/process_methods_ok` を足した。
- 文書: D3 の「対象外」225 か所の 3 分けの表 (`docs/plan/実装計画.d/d3-unsupported.md`)、攻撃の見本と 2 回ビルドの比較 (`docs/design/攻撃の見本.md`)、「同じ実装の範囲」の章 (設計_書き方は1通り.md 13 章、承認待ち)、設計_SendSyncとunsafe.md の穴 H1〜H7 を済に。

### 信頼の変換 段 −1 (G4: panic 変数の関数の本体)

- panic 変数の関数 (`panics P`、および `Fn` 境界の効果を省いた `panics never` を読み替えた `P$F`) の本体を `panics never` と同じ規則で検査する。P は `never` で実体化されうるので、本体で panic してよいのは P で実体化される呼び出しだけである。以前は添字 (E4003)・整数の演算子 (E4004)・`panics may` の関数や閉包の呼び出し (E4002) が `ksn check` を通り、`panics never` の入口から呼ぶと KIR に下ろせず木走査に退避して実行時に 101 で止まっていた。標準ライブラリの `core.slice.symmerge_by` の `/ 2usize` は `wrapping_shr(1u32)` にした。回帰試験は `stage0/tests/data/unsound/` の `panic_var_*`・`fn_bound_never_index_in_body`。

### 意味の一本化 (実行系を黙って切り替えない)

- `ksn run` / `ksn test` の既定 (VM) が下ろせずに木走査で走らせるときは、必ず stderr に `vm engine skipped: <理由>; falling back to the tree walker` を 1 行出す (以前は `--engine=vm` を付けたときだけ)。
- `--engine=vm` / `KSN_ENGINE=vm` は木走査へ退避しない。`ksn run` は理由を出して終了コード 1、`ksn test` はそのテストを `FAILED` にする。`--engine=both` は従来どおり (下ろせないテストは木走査だけで走らせ `vm skipped` と数える)。
- `ksn test` の VM で、テストを走らせ始めた後の VM の内部エラーは、木走査でやり直さずにそのテストの失敗にする (副作用と出力が 2 回起きていた)。
- `ksn test` で全テストの共有のバイトコードが作れないとき、全テストを木走査へ回さず、テストごとに VM のバイトコードを作り直す。その経路で、テストごとのバイトコードの文字列リテラルと `static` が確保領域の巻き戻しで消える不具合を直した。
- KIR に下ろせる形を広げた (VM とネイティブの両方): 構造体の `()` の欄、`&enum` の `match` / `if let` で束縛した `Vec` / `String` のペイロード、集成体の要素の `sub`、効果の型引数を明示した呼び出しの単相化、`Option<&&str>`、`&String` の借用の変数の `&` 取り込み、`&mut` の構造体のパターンの欄への書き込み、`&mut self` で参照を返すメソッドの受け手の局所、`&T` と `T` の `core.check.eq`、定数・`static` の初期化式、`unsafe` の生ポインタの検査 (null・`from_mut` のピンの幅。`unsafe` を含むパッケージを丸ごと木走査へ回すのをやめた)。examples・apps・ui の 499 本のテストは VM で退避 0。
- 木走査と結果を合わせられない形は、黙って違わずに理由を出して下ろさない: ロックのガードを `move` で取り込むクロージャ (木走査はクロージャを捨ててもガードを外さない)、ブロック・`if`・`match` の値になるクロージャ (以前は VM が内部エラー、ネイティブが暴走)、要素が配列の `sub`、状態を持ちうる `static` があるときの関数を呼ぶ `const` の初期化式、ピンが 2 つ以上できうる `from_mut` / `from_ref`、`move` で取り込んだ局所を参照を返すメソッドの受け手にするクロージャ。

### 意味の基準 1 (配列の写し V1・static の場所 V2・const と static の検査 V3/V4)

- 配列 `[T; N]` を値として読む所 (`let`・代入・`capture [move x]`・`for v in x`・`*r`・構造体の欄への出し入れ) は、木走査・VM・ネイティブのどれでも写しになる。以前は 3 実行系とも局所の配列の写しが元と記憶を共有していた (`let mut a = x; a[0] = 9` で `x[0]` も 9)。KIR の写し先は読む式の場所ごとに関数の入口で 1 回取る (ループで回しても増えない)。64 バイトを超える配列は小さなループで写す (集成体として丸ごと読むと、VM はスロットの上限で退避し、LLVM は不正な IR になるため)。
- 構造体の欄の配列の取り出し (`let a = s.arr`) と欄への代入 (`s.arr = x`) を KIR に下ろす。番地を持たない局所の欄への添字の書き込み (`s.arr[i] = v`) が欄の写しへ書いて捨てていた不具合、`&[T; N]` の引数の `*p` で下ろしが内部 panic していた不具合も直した。
- 木走査で、配列の中の構造体の欄の配列への書き込み (`os[1].inner.arr[0] = v`)、`&mut self` のメソッドの中の `self.inner.arr[1] = v` / `self.inner.arr.sort()`、添字を通る受け手のメソッド (`ss[0].arr.reverse()`) が写しへ行かないよう、場所の土台を値として読まずに辿る。
- 局所の配列の配列の丸ごとの写し (`let bb = aa`) は、中の配列を共有してしまうので理由を出して下ろさない (VM は退避、`ksn build --release` は E9040。以前は下ろせて、書き換えない使い方なら正しかった)。
- fuzz3 の配列の生成器に写しの形 (`f_alias`) を足し、Rust の意味で真になるはずの条件を `_oracle<n>=1` で出す。fuzz3 は `=0` を食い違いとして数える (3 実行系が揃って誤るときも見つける)。
- static は 1 つの場所 (意味の基準 V2): Atomic・Mutex・RwLock そのもの以外の `static` (タプル・配列・構造体・欄に Atomic や Vec を持つ型など) を、KIR が大域の領域 `ksn.static.<名前>` に置き、最初に使うとき 1 度だけ初期化する (VM とネイティブで同じ KIR。別のスレッドが初期化中なら待つ)。以前は `const` と同じく使うたびに初期化式から一時の値を作り直していたので、`&t.S` を `&'static` で返すと VM は use after free、ネイティブは黙って壊れた値になり、`ksn check` だけが E3030 で拒んでいた (検査器の側は正しく下ろせば通る)。`&t.S` は何度とっても同じ番地で、欄の Atomic は `&t.S`・返した参照・`&t.S` を受ける関数のどれからでも同じセルに届く (`r.f.fetch_add(..)`・`f().c.fetch_add(..)` も下ろす)。`static` の初期化式が関数を呼ぶ形の断りは外した (1 度だけの評価は木走査と同じ)。`const` は今のまま使うたびに評価する。Copy でない `static` を値で取り出す形 (V4) は理由を出して下ろさない。Atomic の static の `&t.C` も下ろす。`&[T; N]` を返す関数とその戻り値の添字も下ろす。試験 `vm_lower_static`、fuzz3 の statics に static の場所の形を足した。検証の指摘を受けて: 欄の Atomic を参照から呼ぶ下ろしが `const` にも効き、木走査と VM・ネイティブが黙って違っていた (書き込みが残らない) ので、内部可変の値を持つ `const` は理由を出して下ろさない。単一スレッドの wasm32 では大域のロック・待ち・アトミックを協調実行の本体のままにし、スレッドを使わないプログラムの `&t.S` と Atomic の static がスレッドの理由で拒まれなくなった。配列の static を値で読む形 (`let a = t.A`) は、KIR の検証で落ちていたのを写しとして下ろす。`&str` の配列の static を下ろし、配列への参照・配列を要素に持つタプル・配列の配列の static は理由を出して断る。
- 意味の基準 V3・V4 (docs/design/設計_意味の基準.md) を検査器に入れた: 内部可変の型 (`core.sync.Atomic*`・`std.sync.Mutex`・`RwLock` とそれらを持つ型) の `const` は E2075。Copy でない `static` から値で取り出す形 (`let v = t.S`・値渡し・構造体に入れる・`self` を値で受けるメソッド `t.S.m()`) は E3002、`&mut self` のメソッドを static に呼ぶのは E3005。木走査は `const` を使うたびに新しい値にする (1 度評価した値を共有して、書き換えが次の使用に残っていた)。

### 意味の基準 2 (初期化式の純粋さ V5)

- `const` / `static` の初期化式が状態を持つ `static` (型が内部可変: Atomic・Mutex・RwLock とそれを欄・要素に持つ型) を読み書きする形を、新しい診断 E4026 で拒む。直接 (`t.HITS.load(..)`・`fetch_add`) でも、`const fn` やメソッドを通しても同じ。初期化式から届きうる関数 (名前・関数値・他の `const` / `static`・型検査が解決したメソッド (解決の無い標準ライブラリ・依存の本体は同じ名前の実装)・`for` の `next`・演算子のトレイトの実装・名指しで作る値の `Drop`) を辿り (評価しない枝も、依存パッケージの初期化式も見る。検査時の評価は通った枝しか見ず、木走査の `size_of` がネイティブと違うと枝が分かれるため)、状態を持つ `static` への言及を拒む。初期化式の値として番地 (`&t.C`) を置くだけと、関数を値として持つだけは通す。内部可変の型の判定は `core.sync.Atomic` で始まる名前だけにした (利用者の `t.sync.AtomicPlan` を誤って内部可変と見て E2075 にしていた)。以前は `const fn` 越し・メソッド越し・直接の `fetch_add` が検査を通り、木走査 (1 度だけ評価) と VM・ネイティブ (使うたびに評価) で値が分かれうるので、KIR はプログラムに状態を持ちうる `static` があるだけで関数を呼ぶ `const` の初期化式を下ろさなかった。この断りを外したので、`static` の Atomic・Mutex と関数を呼ぶ `const` を同じプログラムに置いても VM・ネイティブに下りる。fuzz3 の statics も 2 つを混ぜて出す。

### 意味の基準 5 (検査と API P3・P5・N4)

- 入口 (`kasane.toml` の `entry`) の戻り値は `()` か `Result<(), E>` だけにした (P3)。`i32` などを返す入口は E4016 で拒む (以前は値を黙って捨てて終了コード 0)。値を見せるなら `std.io.print_line`、終了コードは `std.process.exit(n)`。文書・試験の入力の入口を書き直した。
- `core.panic.unreachable()` を `core.panic.todo()` と同じく廃止した (P5)。E2057 で拒み、`ksn fix` が `core.panic.panic("unreachable")` に直す (以前は KIR に下ろせず木走査だけが動いた)。`todo`・`unreachable` を呼ばずに値として使う形 (`let f = core.panic.unreachable`) も E2057 にした (以前はすり抜けた)。
- 浮動小数は `Ord` を持たない (N4): `Vec<f64>.sort()`・配列・スライスの `sort`・`binary_search` など、`f32`・`f64` を `T: Ord` の型引数にする呼び出しを E2030 で拒み、`a.total_cmp(b)` を案内する (要素が浮動小数そのものの `sort` には `sort_by` の閉包の形も)。構造体リテラルの型引数も型の宣言のすべての境界を見る (以前は Send・Sync だけで、`type S[T: core.cmp.Ord]` に `f64` を入れる形が通った)。以前は検査を通り、NaN があると木走査で並びが壊れた。メソッドの呼び出しの境界は、候補が同じ名前の定義 (宣言と本体) だけのときも見るようにした。`f32.total_cmp`・`f64.total_cmp` (IEEE 754 の全順序: -NaN < -∞ < … < -0 < +0 < … < +∞ < NaN) を足し、VM・ネイティブ・木走査で同じ順になる。

### 意味の基準 4 (実行時 U1・P1・P2・T3)

- null の生ポインタの `core.ptr.read`・`write` は、ネイティブでも SIGSEGV (139) で落ちず、VM・木走査と同じ `panic: core.ptr.read: null pointer dereference` (101) で止まる (U1)。
- 標準入出力の失敗を Err で返す (P1): ネイティブは入口で SIGPIPE を無視し (以前は `std.net` を使ったときだけ)、読み手が閉じた管への `print_line` などは 141 で落ちず `Err(BrokenPipe)`。VM は `print_line`・`Stdout.write`・`write_stderr` の失敗を捨てて Ok を返していたのを Err にし、`Stdout.write` は溜めずにその呼び出しで書く。起動時に閉じていた fd 0〜2 は /dev/null で開き直さず EBADF (Linux の VM・ネイティブ)。木走査の `print_line`・`Stdout.write` も失敗を Err で返す。
- VM の `std.time.Instant` を壁時計から単調時計にした (P2。ネイティブ・木走査はもとから単調時計)。
- VM・参照実行器のスレッドの表は、join した項目を解放して使い回す (T3)。以前は join 済みも含めて通算 1024 本目の spawn で `thread table full` の panic だった。

### 意味の基準 3 (Drop の規則 D1〜D4・D6)

- 一時値の寿命 (D3・D4): 一時値の欄を読む形 (`t.mk().id`) の一時値を文の終わりまで持つ。match・`if let` の対象の一時値と、束縛する腕で束縛しなかった部分は、腕の束縛の後、match の終わり (else の腕・腕の中からの return・break を含む) に捨てる (以前は VM・ネイティブが欄を読んだ直後や腕の本体の前に捨てていた)。局所の値を対象にした match の束縛しない腕で局所を使い直すと二重に捨てていた (VM はメモリ違反、ネイティブは double free) のを直し、手書き Drop の型をリテラルの部分パターンで当てたときに Drop が走らなかったのを直した。回帰試験は tests/data/user_drop/temp_life.ksnl。
- 持ち主が手放した時点で捨てる (D1・D2): ロックのガードを別の束縛へ move すると、元の束縛のスコープまでロックを離さなかった (3 実行系とも。同じ Mutex をもう 1 度 lock すると deadlock) ので、移った先のスコープの終わりで離す。move で取り込んだ手書き Drop の値は、`core.mem.drop(c)` ならその場、クロージャを値で渡したら呼び出しの後 (呼ばない FnOnce の境界も) に捨てる (以前は作ったスコープの終わりまで残っていた)。木走査はガードを値で渡す・取り込む形でも手放した時点で離す。呼び先がクロージャをさらに渡す・取り込む・返す形と、必ず呼ぶとは限らない FnOnce の境界へ渡す形は、呼び出しの後では時点が合わないので理由を出して断る。回帰試験は tests/drop_owner.rs。

- `_` と `_名前` (D6): 破棄の見える所有物 (利用者の型で `Drop` を手書き・`derive [Drop]` したもの、ロックのガード、それらを欄・タプル・型引数・標準の入れ物に値で持つ型。match の腕では型引数 `T` も) を `_名前` で受ける束縛を、新しい診断 E2056 で拒む。`ksn fmt` が 1 行の match の腕の `_x` だけを `_` に書き換え if let では残すので、同じ書き方で破棄やロックを放す時が形によって食い違っていた。`ksn fix` は match・if let の腕を `_` に直し、let (入れ子も)・引数・for は直すと破棄の時が変わるので、使う名前と `core.mem.drop` を示すだけにする。既存の試験の入力 (tests/data/user_drop) の `let _a = ..` は `let a = ..` と `core.mem.drop(&a)` (捨てるのはスコープの終わりのまま) に、標準ライブラリの `Vec.insert` の `Err(_lost)` は `Err(_)` に直した。

### 実装計画 2.10系（新しい順）

- 性能: 整形の `rewrite_alloc` が `alloc.` を含まない行をそのまま返し、文字の位置ごとに別名の `Vec<char>` を作らない。出力は変えずに整形がおよそ半分の時間になる (全 .ksnl / .ksnh の `ksn fmt` 11.05→5.46 s、キャッシュなしの check の lint 段 selfhost/lower 4.1→3.2 s。perf/README.md)
- 2.10dl 性能: KIR の下ろしで、単相インスタンス (`Vec.push<u8,..>` など) の下ろし済みの印を上位の関数どうしで共有する。以前は呼び出し元ごとに下ろし直して最後に重複を捨てていた (selfhost/lower の check で 577 回 → 59 回)。上位の関数の下ろしが Ok のときだけ印を確定する。出力の KIR は全 62 パッケージで同じ。`ll_fns` は 1〜2 割減るが、check 全体では数 % (perf/README.md)
- 性能: 検査 (`ksn check` / `run` / `test` / `build`) の、ファイルごとの文面の検査 (改行・文法・正規形・lint・字句の規則) を、ファイルが 3 本以上のときスレッドに分けて並べる (`stage0/src/cli/check_text.rs`)。診断の順と中身は逐次のときと同じ。キャッシュの効かない検査で、この段は selfhost/lower 2.2→0.57 s・ui/kasane 0.35→0.08 s・apps/wiki 0.47→0.11 s (`perf/README.md`)
- 2.10dl テスト本体の `?` が Err / None を返したら、そのテストを失敗にする (理由は `returned Err(..)` / `returned None`。木走査・VM・`--both` と `--json` で同じ)。仕様 3.2 に追記。以前は黙って成功だった (`apps/notes` の 3 件が実は失敗)
- 2.10dl `[native]` は `[unsafe] native = true` で認める (無ければ E9024。依存も同じ)。`ksn unsafe` が `[native]` を列挙し、`[native] static` のアーカイブをパッケージの hash に含める (O-10、`check/native-needs-unsafe-2`)
- 2.10dl `std.thread.spawn` / `spawn_deep` の失敗は閉包を返す: `Err(std.thread.SpawnError<F>)` (`code: i32`・`closure: F`)。線形の値を取り込んだ閉包を失敗で捨てて消費の義務が消える穴 (O-08) を塞ぐ。`Err(_)` で捨てると E3003。呼び出し側の `Err` の腕は `closure` を取り出して消費する (署名の変更)。試験用の旗 `KSN_TEST_SPAWN_FAIL` は木走査だけ。

- 2.10dk 実行ファイルの名前を `<名前>` (Windows は `<名前>.exe`) にする。旧 `<名前>.native` は作り直しで消す。バンドルの起動スクリプトと同名のため、`target/<kind>/.ksn-artifact` (`native` / `bundle`) で区別する

- 2.10dj 中断の穴: E4022 が閉包の中の束縛・一時値の型を見る (線形の局所・引数の位置の線形の一時値)、ロックのガードが中断点をまたぐ形は E3050 (hunt3 の D1・C1・A1・A2・E1)
- 2.10dk 型検査の逃げ道を廃止: E2044 は常に有効。`--no-strict-types` と `KSN_STRICT_TYPES=0` は終了 2 で止まる (`--strict-types` / `KSN_STRICT_TYPES=1` は 1 リリースだけ受け付けて何も変えない) (`check/remove-no-strict-types`、2026-11-24)
- 2.10di S4C: 効果の型引数・E3010 の残りと、残りの old_only の振り分け (`tast_rules/effects_inst.rs`・`lifetimes.rs`)
- 2.10dh 標準ライブラリの欠け: `&str` での辞書の検索・`String.try_clone`・`Vec` の `Debug` (2026-11-19、G54、a113 の 6・8・13)
- 2.10dg Windows ターゲット x86_64-windows-gnu (N1w、native/n1w-windows、2026-11-19)
- 2.10df 規則 E / F・一時値と欄ごとの借用 (S4B、`tast_rules/effects_inst.rs`・`effects_conv.rs`・`captures.rs`・`lifetimes.rs`)
- 2.10de 書き方は 1 通り: D11 の対称な形 (literal の左右・`!=`、G56)
- 2.10dd LSP: メソッド呼び出し `x.m()` の定義・ホバーを受け手の型で決める (G55、2026-11-19)
- 2.10dc 書き方は 1 通り: 書き換えを伴う構文の揺れ (段 3、G45)
- 2.10db L2: 実行時の C を埋め込み、ネイティブのビルドから clang を外す (native/l1-embed-llvm、2026-11-19)
- 2.10da LLVM を実行体に埋め込む (L1: IR → 目的ファイルをプロセス内で、native/l1-embed-llvm、2026-11-19)
- 2.10cz `ksn fmt` が構文の誤りで止まるときの診断 (G53)
- 2.10cy L3 組み込みの lld (feature `embedded-llvm`、`stage0/src/native/`)
- 2.10cw 規則 B: 配列の定数添字の要素への強い更新 (S4A、`tast_rules/borrows.rs`)
- 2.10cv 冗長な型の注釈を誤りにする (E2053、docs/design/設計_書き方は1通り.md の D17 / S4、2026-11-18)
- 2.10cu 閉包の寿命・効果を TAST の上で (S3C2、`tast_rules/captures.rs`・`lifetimes.rs`)
- 2.10cp `kasane.lock` 版 2: 依存の公開の署名と効果の記録 (P4)
- 2.10cq TAST の上の借用の重なり (S3E、`docs/design/設計_型付き検査.md` 4 章の S3 の一部)
- 2.10cr 規則 L: 借用の寿命と出どころを型の領域で (S3D、`tast_rules/lifetimes.rs`)
- 2.10ct S4 (新しい検査を既定にする) の前に満たす条件
- 2.10co 呼び出しの深さの上限を入口の `depth M` と `spawn_deep` で変える (G44)
- 2.10 閉包の取り込みの規則 (S3C、`docs/design/設計_型付き検査.md` 4 章の S3 の一部)
- 2.10cn TAST の上の移動と線形の規則 (S3B、`docs/design/設計_型付き検査.md` 4 章の S3 の一部)
- 2.10cx 効果の完全一致 (P1、D5・D13、`tast_rules/effects_exact.rs`)
- 2.10cm 型の領域 (S3A、docs/design/設計_型付き検査.md 9 章)
- 2.10cl 呼び出しの深さの実行系どうしの既知の差 (利用者の決定 2026-11-19: 記録だけ、後で直す)
- 2.10ck `ksn sync` (P3): LLM が変えた `.ksnl` へのコメントの付け直し
- 2.10cj `.ksnh` の核 (P2、docs/design/設計_ksnhとロック.md)
- 2.10ci 書き方は 1 通り: 整形で直せる揺れを check の誤りに (段 2、G42)
- 2.10ch 規則 T (型の一致) を TAST の上に (S2C、`tast_rules/type_eq.rs`)
- 2.10cg 配列リテラルの要素の `f32` / `f64` / `i128` / `u128` で KIR の下ろしが内部 panic (G41)
- 2.10cf 'static の戻り値を `?` と `match` の分解越しに保つ (G40)
- 2.10ce 規則 I・D を TAST の上に (S2B、`tast_rules/impl_sig.rs`)
- 2.10cd 参照の段数の規則を TAST の上に (S2A)
- 2.10cc 字句の書き方は 1 通り (G38)
- 2.10cb 呼び出しの深さの上限を 100000 に (G36)
- 2.10ca `Box<T>` の受け手のメソッド (G35)
- 2.10bz 利用者が書いた `panics P` の再帰が `stack` を要求されない (G33)
- 2.10by 値を運ぶブロックでも移動・線形・`&mut` の追跡が切れない (G31)
- 2.10bx 旧新の検査の並走 (shadow、G29)
- 2.10bw 言い換えの生成器 (G30、docs/design/設計_型付き検査.md 4.1 / 5 章 #9)
- 2.10bv 演算子の被演算子の暗黙の参照外し (G24、2026-11-18)
- 2.10bu 総称関数 (`Fn*` 境界) の再帰が再帰と認識されない (G27)
- 2.10bt 呼び先が読めない呼び出しは借用が流れる (G25、C6 級 1、docs/design/設計_型付き検査.md の S0)
- 2.10bs 列挙子の腕の束縛が借用を持たない型なら、scrutinee の借用を配らない (G23)
- 2.10br `capture [&k]` で取り込んだ名前の本体での型 (G21)
- 2.10bq トレイトの実装のメソッドの署名が宣言と照らされていない (G19)
- 2.10bn 実装の無い型の `&dyn` への変換 (G16)
- 2.10bo 構造体リテラルの欄・列挙型の変種のペイロードで参照の段数を透過しない (G17)
- 2.10bp `const` / `static` の初期化式どうしの循環で `ksn check` が落ちる (G18、2026-11-17、a105 の穴)
- 2.10bm 共有の参照を返す式越しの書き込みと、型パラメータの引数への参照 (G15)
- 2.10bl 閉包の戻り値の位置と総称の呼び出し (G14)
- 2.10bk 標準ライブラリの宣言と木走査の実装の食い違い (2026-11-17、G10)
- 2.10bj core.fmt.Formatter を KIR の型表に入れる (G12)
- 2.10bh 検査器の小さな残り (2026-11-17、G11)
- 2.10bi 線形の値を値のまま分解したら、パターンに依らず消費 (2026-11-17、G9。利用者の決定 (a)。仕様 4.4)
- 2.10be const 評価のステップ上限 (E4024 の下位)
- 2.10bf 借用の流れの残りの穴 (2026-11-17、G2)
- 2.10bg 書きやすさの報告の確認: `BtreeMap` の反復と `import` の E0002 (2026-11-17、検証 a108 の報告 / G13)
- 2.10bd 参照越しの分解で得た名前の型 (2026-11-17、G1。利用者の決定: 厳格な言語)
- 2.10ba 取り出し元を辿る束縛の借用 (G3、F11 の残り)
- 2.10bb 正しいコードを拒む誤検出 2 件と、分解の move の取りこぼし (2026-11-17、G5 の安全側の誤り)
- 2.10bc `const` / `static` の初期化式の評価中の panic (E4024)
- 2.10ax KIR の借用検査: 型が借用を持ち得ない `payload` / `field` は親の借用を運ばない (G8)
- 2.10ay 参照の段数が確かでない束縛にも `*` を検査する (2026-11-17、G4)
- 2.10aw 値を捨てる式文をすべて E2042 に (2026-11-17、F13。利用者の決定: 厳格な言語)
- 2.10av 型引数・要素の中の参照の段数を区別する (2026-11-17、穴探し F12)
- 2.10au 境界の `Fn` の効果と未使用の束縛の lint (2026-11-17、穴探し a103 / a106)
- 2.10at 局所の束縛の借用を返す形 (E3030、穴探し a112)
- 2.10ao 既定の `ksn check` で AST と KIR の借用検査を両方走らせる (2026-11-16、レビュー round4 A2・A3)
- 2.10ap 線形の値を消費する閉包・省いた欄・`*b` の move-out (2026-11-16、穴探し a106 の穴 2 件 + 追加 1 件)
- 2.10aq 配列・型引数の数・リテラルのパターン (2026-11-16、穴探し a108・a109)
- 2.10ar 木走査: 参照越しの分解の束縛を欄への参照にする (2026-11-16、docs/design/設計_インタプリタ一致.md 段 2 の A3。検証 a108)
- 2.10as 木走査: drop を伴わない死 (スコープの終わり・`for`・`match` の腕・`Vec` の再確保) (2026-11-17、docs/design/設計_インタプリタ一致.md 段 2。検証 a112 の unsound スキャン)
- 2.10aa 参照外し・条件・演算子・`const`/`static` の初期化式の型、一時値への参照の寿命 (2026-11-16、F6)
- 2.10ab `with` の本体での入れ子の `with` への move (2026-11-16、穴探し a96)
- 2.10ac `with` の本体での束縛の `match` / `if let` による分解 (2026-11-16、穴探し a99)
- 2.10ad `with` の本体の値・外への代入が束縛の借用を運ぶ閉包などの場合 (2026-11-16、穴探し a98)
- 2.10ae 省略した型の領域・別名を通した欄の読み出しの欄の領域 (2026-11-16、穴 3・6)
- 2.10af KIR の借用検査 (`kir-only`) の見逃しと、拒む側の試験 (2026-11-16、レビュー第 3 回 弱 1・参考)
- 2.10ag 総称の関数の戻り値への借用の流れ: タプルの先頭の型引数・`Some(構造体リテラル)`・`core.mem.replace` の戻り値 (2026-11-16、レビュー round3 の穴 2・穴 4)
- 2.10ah `with` の検査を構文の照合から一般の借用・move の規則へ (2026-11-16、レビュー round3 の穴 1・穴 5・誤 1・誤 2・弱 2)
- 2.10ai 省略した戻り値の領域を決める引数以外の借用を拒む (2026-11-16、レビュー round4 の B1)
- 2.10aj `Fn` 境界と名前付きの関数の効果、`&str` と `&String` の区別 (2026-11-16、レビュー round4 の B2・B3・C2)
- 2.10ak 木走査: `core.mem.drop` した所有する値を借用越しに読んだら panic (2026-11-16、批判的レビュー round4 の E1。docs/design/設計_インタプリタ一致.md 段 1)
- 2.10al 借用の流れの既定を「読めない形は流れる」へ (2026-11-16、批判的レビュー round4 B4・B5・C6)
- 2.10am 変更できない場所の変更を E3031 に一本化 (2026-11-16、F10)
- 2.10an 参照は二級の値 (中間型): 型の欄・容れ物・チャネルに参照を置けない (2026-11-16、批判的レビュー round4 Q2、利用者の決定)
- 2.10z `capture [move x]` / `[&x]` も、`x` の欄・要素に隠した借用を引き継ぐ (2026-11-16、穴探し a93)
- 2.10y 閉包の取り込みが、取り込んだ変数の運ぶ借用を引き継ぐ (2026-11-16、穴探し第 4 回 a89)
- 2.10v 反復子を消費する呼び出しの効果・`?` の変換の参照・リテラルのパターンの型 (2026-11-16、穴探し第 4 回 a74・a75・a78)
- 2.10v 欄の領域を何段でもたどる (2026-11-16、穴探し a67)
- 2.10w 小さな穴 2 件 (2026-11-16、穴探し a69・a61)
- 2.10t `&mut` の局所の move を値の位置すべてに (2026-11-16、穴探し a65・a66)
- 2.10u 標準ライブラリの非 `pub` な関数・メソッドの可視性（2026-11-16、穴探し a64）
- 2.10p `match` の網羅性をパターン行列にした (2026-11-16、穴探し a60)
- 2.10q 型検査の第 6 ラウンド（2026-11-16、穴探し a52・a59）
- 2.10s `with ... close` の全経路の消費（2026-11-16、穴探し a56）
- 2.10r 欄の領域と省略の書き方（2026-11-16、穴探し a53・a55）
- 2.10o 借用検査の残りの穴の第 5 ラウンド（2026-11-16、穴探し a32・a42・a43）
- 2.10n 型の境界と `dyn` の効果引数（2026-11-16、穴探し a41・a42・a50）
- 2.10j `'static`・アダプタの効果・値の参照注釈（2026-11-16、2.10d / 2.10h の残り）
- 2.10k 借用検査の残りの穴（2026-11-16、2.10f・2.10g・2.10i の「残る穴」）
- 2.10l 厳しすぎる検査の緩和（2026-11-16、review3 の O1・O2）
- 2.10m 入れ子の block_on と if let の反駁できないパターン（2026-11-16、穴探し a46・a47）
- 2.10i 線形と中断の一般化（2026-11-16、review1 の 25〜29 節・review3 の U6・U7）
- 2.10h 効果・panic の契約の抜け (2026-11-16、review1 の 22〜24 節)
- 2.10g 省略したライフタイムの規則の一般化（2026-11-16、review3 の U2・S1）
- 2.10f 借用検査の局所の流れ（2026-11-15、review1 の 6〜14 節）
- 2.10e 借用検査のメソッド解決（2026-11-15、review1 の 2〜4 節）
- 2.10d 一致の穴の第 2 ラウンド（2026-11-15、Fable レビュー round2 findings 1〜6・10・13）
- 2.10c 型の一致の抜け（2026-11-15、P0-4、Fable レビュー R1#18〜21）
- 2.10b 参照の可変性（2026-11-15）
- 2.10 中断のネイティブ化（2026-11-15、修正プラン 4-1 の第 2 段、0.10.18）
