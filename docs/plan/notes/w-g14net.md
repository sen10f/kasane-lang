写し済み (w/docs6)

# w/g14net: G14 の UDP・UNIX ソケットの強制

## 何をなぜ
- Landlock ABI 4 は TCP の bind・connect のポートしか絞れず、UDP と UNIX ソケットの宛先は見ない (パス名の UNIX ソケットの connect を絞る fs の権利 RESOLVE_UNIX は新しい ABI で、下限 ABI 4 では使えない)。seccomp は sockaddr (指したメモリ) を見られないので、sendto・connect の宛先では絞れない。
- そこで socket(domain, type, protocol) の引数 (レジスタなので見られる) で絞る fail-closed の形にした。表に `sock unix` / `sock udp` の行を足す (`Plan.deny_sock`、`CONFINE_VERSION` 2 → 3)。
- 条件: io.net.connect・io.net.listen の葉があり、それらがすべて `[scope]` の範囲つき (1 つでも範囲なし = 絞らないなら何も足さない)。
  - `sock unix`: io.display の葉が無いとき AF_UNIX の socket を拒む (EPERM)。
  - `sock udp`: 範囲がすべて IP・CIDR のとき、AF_INET・AF_INET6 で type が SOCK_STREAM 以外 (UDP・RAW など。SCTP・MPTCP は protocol で) を拒む。範囲に名前があると getaddrinfo が UDP の DNS を使うので拒めない (UDP を通す)。
- 網の葉が無いときは従来どおり socket ごと拒む。弱くなる変更は無い (足すだけ)。
- seccomp の飛び先は組み終えてから直す方式に変えた (kir_rt.c の fix[])。

## 決めてほしいこと
1. 名前の範囲 (example.com:443) のとき UDP は拒めない (DNS が要る)。推奨: 文書に明記して残す。代案: 名前を実行前に IP へ解決する仕組み (大改修)。
2. io.display があると UNIX を拒めない (表示サーバへの接続に使う)。パス名の UNIX の絞りは Landlock の RESOLVE_UNIX (新しい ABI) を要する。推奨: 下限 ABI は上げず「粗く絞る」のまま。
3. (直した) SCTP・MPTCP: `sock udp` は SOCK_STREAM でも protocol が 0・IPPROTO_TCP(6) 以外なら拒む (seccomp の arg2 を照らす)。
4. (直した) io.display だけで網の葉が無いとき `sock inet` で AF_INET・AF_INET6 の socket を全部拒む。
   - 壊れうる環境: DISPLAY=host:0 の X11 (TCP 経由の表示)、Wayland・ローカル X11 の UNIX ソケットは通る。この場合は網の葉 (io.net.connect) を足す必要がある。文書に明記すること。

## 台帳の G14
status は「一部」のまま。UDP・UNIX は「socket の型で絞る」形で入ったが、宛先のホストと IP (UDP の宛先・名前の範囲の UDP・display ありの UNIX のパス) は強制しない。reason の「UDP と UNIX ソケットが未」をこの範囲に直すだけにする。

## 文書の文面 (日英)
- 日: 「範囲つきの io.net.connect・io.net.listen だけを網の葉に持つ実行体は、AF_UNIX の socket (io.display が無いとき) と、範囲がすべて IP・CIDR のときの TCP 以外の AF_INET・AF_INET6 の socket (UDP など) を seccomp で拒む。宛先は見ない (sockaddr は seccomp から見えない)。範囲に名前を書くと UDP (DNS) は通る。」
- 英: "An executable whose network leaves are all scoped io.net.connect/io.net.listen has AF_UNIX sockets (when io.display is absent) and, when every scope entry is an IP or CIDR, non-TCP AF_INET/AF_INET6 sockets (UDP etc.) rejected by seccomp on socket(). Destinations are not inspected (seccomp cannot read sockaddr). A hostname in the scope keeps UDP (DNS) open."
- known-limitations / ALPHA / guarantees.toml の G14 reason: 「UDP と UNIX ソケットが未」を上の範囲に直す。設計_信頼の変換.md 2.14 の「強制しないのは…宛先のホストと IP・UDP」を「宛先のホストと IP (UDP・UNIX は socket の型でだけ)」に。CHANGELOG に confine_version 3。

## 検証してほしい試験
- `cargo test --release --bin ksn confine` (単体: scoped_net_denies_unix_and_udp_sockets、hash_is_stable)
- `cargo test --release --test confine` (scoped_net_denies_udp_and_unix_sockets を追加。既存の試験も)
- confine_version が 3 になったので、hash・版の固定値を持つ試験・fixture があれば更新が要る。
- 文面の追加: 「io.display だけで網の葉が無い実行体は AF_INET・AF_INET6 の socket を拒む (TCP 経由の X11 は使えない)」。表の `sock inet` 行 (confine_version 3 のまま。未公開なので版は上げない)。
- 追加試験: 単体の scoped_net_denies_unix_and_udp_sockets に inet、tests/confine.rs の do_sctp (IP の範囲で EPERM)。
- 作業の worktree は /tmp/claude-1000/s/479079261808/scratchpad/g14net2 (指定の場所は agent の制約で作れなかった。取り込み後に `git worktree remove` で消す)。
- 試験の直し: 範囲なしは E9046 で書けない (全部を許すときは "0.0.0.0/0:1-65535" と "::/0:1-65535" と明示)。この明示の字面は IP の範囲なので unix・udp とも拒まれる。試験は confine_sock_all に置き換え、toolchain_trust の confine_version を 3 に更新。
