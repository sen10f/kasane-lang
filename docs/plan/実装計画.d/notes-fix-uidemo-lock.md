# lock の循環 (--upgrade と --accept が互いを求める) の修正メモ

CHANGELOG へ移す材料。

- 症状: L5 より前の記録 (full_power・effects・externs・unsafe_blocks の無い版 4) の path 依存のソースが記録の後に変わっていると、`ksn lock --upgrade` は「依存が変わった」ので何も書かず (rc=0)、`ksn lock --accept <依存>@<token>` は「前提が違う、`--upgrade` を」と E9048 で拒み、詰んだ (examples/ui_demo)。`ksn update` も同じ E9048 で止まる。
- 直し (stage0/src/cli.rs の `ksn lock`・`write_lock`): 版 4 の lock の前提・記録の鍵の欠け (版 1〜3 の移行でないもの) は、`--accept` を拒まない。トークンの門はそのまま (名前だけ・`--all` は拒む)。`--accept` は `--upgrade` と同じく、名指ししない依存のうち変わっていないものの記録を埋める。承認した依存の hash は今のものを書く (トークンは今の署名と記録の差分に結ばれる。承認しない依存は従来どおり hash を保つ)。
- 版 1〜3 の lock は従来どおり `--upgrade` が先。
- 回帰試験: stage0/tests/lock_v4.rs の `pre_l5_record_with_changed_source_and_widened_scope_is_accepted_by_token`。
- 利用者の手順 (examples/ui_demo): `ksn lock --accept ui@<token> demo@<token>` の後、承認しなかった同じ repo 内の path 依存 (ui_event など) の hash は `ksn update` で進める。
