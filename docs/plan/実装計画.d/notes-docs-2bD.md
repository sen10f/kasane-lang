# notes-docs-2bD (2bD。CHANGELOG へ移す材料)

- ALPHA.md・ALPHA.en.md の 6 章に「既存のパッケージの移行の順 (信頼の変換)」を足した。順は、(1) unsafe・native を使う依存は `[trusted]` の行が無いと止まる (E5001・E9063・E9024。`ksn fix` は書かない)、(2) `ksn fix` で `.ksnl` を `.ksn` に改名 (E9049)、(3) 人が `[trusted]`・`[allow]`・`[scope]` を書く (E9045〜E9047。`[scope.<依存>]` は予約だけ)、(4) `ksn lock --upgrade` (E9048) と `ksn lock --diff` を見て人が `--accept`。
- チートシート (日英) に旧拡張子の E9049 を足した (`[allow]`・`[scope]`・`.ksn` は既にあった)。
- explain は E9045〜E9049 が日英併記で既に揃っていたので変更なし。known-limitations (日英) の `[scope.<依存>]` が予約だけである記述も既にあり変更なし。
- 確認: 一時パッケージで `.ksnl` を置くと `ksn check` が E9049、`ksn fix` が `.ksn` に改名して通ることを実行して確かめた。
