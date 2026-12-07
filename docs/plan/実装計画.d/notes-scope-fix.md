# scope-fix の CHANGELOG 用の覚え書き (親が CHANGELOG.md へ移す)

- stage2after (R1〜R5) のレビュー指摘の直しの続きを入れた: std.display (line_height・png_write・raster_glyph・shape_text) と std.tls (TlsAcceptor.load・connect_with の ca_file) は C の側がパスを開くので、io.fs の範囲があれば開かずに拒む (閉じた側)。R5 の自分の口への接続は TCP と UDP の空間を分け (own_port の鍵に 65536 + port で UDP)、bind 先が 127.0.0.1 か全アドレスの口だけを数える。macOS 向けのネイティブも Windows と同じく範囲つきの io.fs.* は作らない (ランタイムに special_fs と readdirat が無い)。
- dev の fast 試験で落ちた scope 系 13 件は、stage2b-rest の L5 の門 (根の [scope] の拡大は lock の承認が要る、E9060) を stage2after の試験が知らなかったため。門は弱めず、試験の側が一時パッケージの中で `ksn lock --diff` のトークンを拾って `ksn lock --accept` する (test_support の accept_root_scope に集約。allow_scope.rs の ksn() は従来の形のまま)。process.rs の child_gets_the_scope_env_vars_names は R4 で範囲つきの木走査が止まるようになったので、範囲を書くときは VM だけで確かめる。
