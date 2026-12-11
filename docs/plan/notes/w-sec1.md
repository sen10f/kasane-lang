# w-sec1: 信頼境界の穴 3 件

枝 `w/sec1`。CHANGELOG・設計書は未更新 (取り込み側で写す)。

## 1. `is_stdlib_file` の部分一致

- 穴: `project.rs` の `is_stdlib_file` が `file.contains("/stdlib/")` でも真。道に `/stdlib/` を含む利用者・依存のファイル (`~/stdlib/pkg/`、`src/foo/stdlib/x.ksn`) が `Origin::Stdlib` になり、全権の印・lock の KIR hash・const 評価の unsafe 拒否 (E4024) を外れた。
- 到達性: 前段 (E5001) は `[unsafe] modules` を書けば通る。再現: const の初期化式が `unsafe` ブロックを持つ関数を呼ぶ形が、普通の道では E4024、`stdlib/` の下では `ksn check` が通った (`ksn run` は E9040 で止まる)。
- 直し: `is_stdlib_file` は `in_stdlib_dir` だけ。ほかに `/stdlib/` の部分一致に頼る箇所は無かった (grep 済み)。
- 公開関数の KIR hash (E9071): 標準ライブラリの置き場の外の道は元から User 扱いだったはずの正しい配置では変わらない。`/stdlib/` を含む道に置いた依存だけが、origin が User になって hash の対象に入る (影響は実在する依存では見つからなかった)。

## 2. 展開した標準ライブラリの再利用

- 穴: `embedded_stdlib_dir` が `.done` があれば中身を見ずに使った。HOME が無いと共有の `/tmp/stdlib-<id>` に落ちた。
- 直し: 再利用のたびに (プロセスごとに 1 度) `stdlib_matches_embedded` で埋め込みとバイト列まで照合 (約 1MB)。食い違えば警告 (stderr) して消して作り直す。rename の競合の後も照合する。置き場は `KSN_CACHE_DIR` > `~/.cache/ksn` > `XDG_RUNTIME_DIR/ksn`、どれも無ければ `$TMPDIR` の下に新しい名前 (`ksn-stdlib.<pid>.<nanos>.<i>`) の 0700 のディレクトリを `create_dir` で作る (所有者・権限を確かめる)。この一時の場所は終了時に消さない (残る)。
- E9048 (lock の前提の食い違い) の文面: stdlib の hash が食い違うときだけ、改竄・置き場の破損の可能性と「盲目的に `--upgrade` しない」案内を足した ("other premises" と `ksn lock --upgrade` の語は残す)。

## 3. `block_body` の波括弧

- 穴: `lockapi.rs` の `block_body` が文字の `{` `}` を数えていた。`unsafe` ブロックの中の文字列 `"}"` で本体が途中で切れ、その後ろの変更が lock の `unsafe_blocks` の `body` hash に出なかった。
- 直し: 本体を `lexer::lex` に通し、`op` の字句 `{` `}` だけを数える。字句に直せなければ従来の範囲 (関数の終わりまで) に落とす。波括弧が文字列に無い通常のコードでは、書く本体の文字列は変わらない (hash 不変、既存の lock は壊れない)。
- 影響: 文字列・文字に波括弧を持つ `unsafe` ブロックを持つ依存の `body` hash だけが変わりうる (lock の再承認が要る)。

## 試験

`stage0/tests/sec1_trust.rs` (5 本。直す前は項目ごとの確認で、項目 1 の 2 本・項目 2 の 2 本・項目 3 の 1 本がそれぞれ落ち、直した後は全部通る)。
