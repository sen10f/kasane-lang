# w/s2sock: UDP・UNIX ソケットの宛先 (段 2 の直後の残り)

## 何をなぜ
- UDP はすでに std.net の入口 (`UdpSocket.bind` = io.net.listen、`send_to` = io.net.connect。呼び出しごとに `[scope]` を照合) が VM・ネイティブ共通の Kasane 本体で照合している。OS の層 (Landlock ABI 4 は TCP のポートだけ、seccomp は sockaddr を見られない) では宛先を絞れないので、UDP の宛先の強制は新しい ABI が無い限り増やせない。ここでは変えていない。
- 残りは UNIX ソケット。std に口が無かったので足した。設計に無い新しい葉は作らず、最小の形を選んだ。
  - 葉: 新設しない。`connect` は io.net.connect、`listen` は io.net.listen のまま (UNIX ソケットも「外への接続」「受け口を開く」であり、細分化 3 章の葉の定義に収まる。io.fs.* にすると「ファイルを読む・書く」と混ざって範囲の意味が変わる)。
  - 書式: `std.net.connect("unix:/run/app.sock")` / `std.net.listen("unix:/run/app.sock")`。新しい型・関数・KIR の演算・`.sig` の変更は無し (戻りは既存の `TcpStream` / `TcpListener`。read・write・close・accept・期限・shutdown はそのまま使える。`local_port`・`peer_addr` は Err、`set_nodelay` は OS の Err、`connect_timeout`・`UdpSocket` に `unix:` は使えない)。
  - `[scope]` の項目: `"io.net.connect" = ["unix:/run/app.sock"]` (listen も同じ)。絶対パスだけ。字面で畳む (`.`・`..`・重なった `/`。symlink は辿らない)。根 `/`・相対・抽象ソケットは書けない。照合は字面の完全一致 (ディレクトリで広げない。TCP の項目とは覆い合わない)。
  - 実行時の入口 (`std.net.scope_addr` → `scope_unix`): `unix:` の後ろが正規形でない (相対・`//`・`.`・`..`・末尾の `/`・NUL) と InvalidInput (code 22)、表に無いと PermissionDenied (code 13)。範囲のキーが無い葉は今までどおり照合しない。
  - 範囲の表 (`net_table`): 行 `cu00000000/パス` (種類 `u`)。TCP の照合 (`line_hit`) は `u` の行を飛ばす。
  - G14 (confine.rs): 範囲に `unix:` を書いた葉があれば `sock unix` (AF_UNIX の socket の拒否) を出さない (出すと接続自体が EPERM になる)。ポートの表には入れない。UDP の拒否 (`sock udp`) は IP・CIDR・`unix:` だけのとき。confine_version は上げない (既存の範囲の表は同じ字面)。
  - 実行系: ネイティブ (`sysrt.c` の `ksn_rt_sys_connect`・`ksn_rt_sys_listen` が `unix:` を AF_UNIX の connect / bind+listen に分ける。Windows は `fail_net`)、VM (`vm/run.rs` の NetListen・NetConnect・NetAccept、`netsys.rs` の accept_timeout。接続は `TcpStream::from_raw_fd` に包み直して共通の読み書きにつなぐ。待ち受けは `NetSock::UListener`)。
  - 木走査・`ksn kir --run` (kir_exec)・wasm・Windows は未対応 (`unix:` は誤りの Err)。

## OS の層で強制しないこと (文書に明記)
- UNIX ソケットの宛先のパスは Landlock ABI 4・seccomp とも見られない (RESOLVE_UNIX は ABI 9、下限 ABI 4 は上げない)。`unix:` を範囲に書いた実行体は AF_UNIX の socket を拒めないので、extern の C などが入口を通らずに任意の UNIX ソケットへつなぐのは防げない (入口の照合だけが守る)。範囲に `unix:` を書かなければ従来どおり AF_UNIX は拒む。
- bind はソケットのファイルを作るので、ネイティブでは io.fs.write の範囲 (Landlock の MAKE_SOCK を含む書きの権利) にその置き場が要る。connect はファイルを書かないので fs の範囲は要らない。
- 受理した接続は symlink を辿る (照合はパスの字面)。許したパス自体が symlink に差し替わる心配は、置き場の書き権を持つ側の話として範囲の外。

## 決めてほしいこと
1. 型名: UNIX の接続が `TcpStream`・`TcpListener` で返る。`UnixStream` を足すなら G11 の取っ手の表・.sig・KIR の消費の表が増える。推奨: このまま (最小)。
2. 抽象ソケット (`unix:@name`) は書けない。要るなら Landlock ABI 6 の LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET と合わせて設計し直し。

## 文書の文面 (未反映。日英)
- known-limitations (日): 「`io.net.connect`・`io.net.listen` の範囲には `unix:/絶対パス` の項目も書けます (UNIX ソケット。`std.net.connect("unix:/run/app.sock")`・`listen("unix:…")`)。字面の完全一致で、相対・`..`・末尾の `/`・抽象ソケットは `InvalidInput`、範囲の外は `PermissionDenied` です。OS の層では宛先のパスを絞れない (Landlock ABI 4 と seccomp は見られない) ので、範囲に `unix:` を書いた実行体は AF_UNIX の socket を拒みません。接続は `TcpStream`・`TcpListener` で返り、`local_port`・`peer_addr` は `Err` です。VM と Linux のネイティブだけで、木走査・wasm・Windows は `Err` です。」
- known-limitations (英): "The scope of io.net.connect / io.net.listen also accepts `unix:/absolute/path` entries (UNIX domain sockets: `std.net.connect(\"unix:/run/app.sock\")`, `listen(\"unix:…\")`). They match by exact path; relative paths, `..`, a trailing `/` and abstract sockets are InvalidInput, anything else is PermissionDenied. The OS layer cannot restrict the destination path (Landlock ABI 4 and seccomp cannot see it), so an executable whose scope has a `unix:` entry no longer has AF_UNIX sockets rejected. Connections are returned as TcpStream/TcpListener (`local_port` and `peer_addr` return Err). VM and Linux native only; the tree interpreter, wasm and Windows return Err."
- チートシート (日英) の `[scope]` の行に `unix:/path` を 1 行。guarantees.toml G14 の not_guaranteed の「宛先のホストと IP・UDP・UNIX ソケット」に「(UNIX は入口の照合だけ)」。設計_エフェクトの細分化 4.2 の io.net.connect・io.net.listen の範囲の欄に `unix:/絶対パス`。CHANGELOG に段 2 の直後の項で 1 行。

## 検証してほしい試験 (未検証)
- `cargo test --profile dev-fast --test net_more net_scope_unix` (VM とネイティブ。1 本だけ手元で通した)
- `cargo test --profile dev-fast --bin ksn confine` と `allow_scope` (単体。手元で通した)
- `net_more`・`confine`・`scope_test` 全体、`tests/ksnr_roundtrip.py --strict` (net.ksnr は `--write` で作り直し済み)、`cargo check --no-default-features --bins` (通した)、`spec/guarantees.toml` の G14 の文面の整合 (check_guarantees)。
- `tests/data/net_unix.ksn` は /tmp のパスを使う (試験が pid つきの名前に置き換える)。
