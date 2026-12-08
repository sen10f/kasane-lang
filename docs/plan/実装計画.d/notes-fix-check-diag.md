# check_diag の 2 本の失敗の修正 (CHANGELOG へ移す材料)

- 標準ライブラリ `spec/stdlib/std/env.ksn`・`net.ksn` を `ksn fmt` の正規形に直した (`len() > 0usize` は `!..is_empty()`、`65535usize` は `65_535usize`、`||` の中の `&&` の余分な括弧の除去)。`net.ksn` の `scope_code` の 100 文字を超える `if` は `let lo_a`・`lo_b`・`lo_c` と入れ子の `if` に分けた (`os_own_port` は元と同じく条件が揃ったときだけ呼ぶ)。`stdlib_bodies_have_no_diagnostics` と `spec/tools/check_all.py` が通る。
- `bare_names_in_fn_bound_effect_arguments_are_rejected`: 試験の期待が古かった。効果を広げる E4001 の直しは段 1b の C2b で `ksn fix --weaken` のときだけ当たる仕様 (E4001 の文面にもそう出る) なので、試験に `ksn fix --weaken` の段を足した。a8ab44dc の変更 (宣言の無い大文字の名前には E4001 の直しを当てない) は小文字の `process.exit` などには効かず無関係。実装は変えていない。
- stdlib の本文が変わるので、stdlib の hash を記録する lock があれば `ksn lock --upgrade` が要る可能性がある (Tier 0 では未確認)。
