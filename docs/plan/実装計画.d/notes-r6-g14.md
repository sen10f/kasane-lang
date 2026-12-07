# R6 G14 の表を作る: CHANGELOG に移す内容

- stage0/src/confine.rs を新設した。効果の和 (根と依存の fn・extern の uses の葉。lock の effects と同じ材料で非公開の入口も含める)・根の `[scope]` (`allow_scope::fs_table`・`spawn_table`・`scope_of` を再利用)・基本表と葉が含む操作の表から、Landlock の規則 (io.fs.read・io.fs.write の根ごとの権利、io.net.connect・listen の TCP のポート範囲)・seccomp の拒否表 (常に拒む 13 個と、葉が無いときの execve・execveat・socket)・起動時の消去 (argv・environ・fd 0・1) を作る純粋な関数 `plan` と、正規の文面 `render`・hash を置いた。許可表の方式は採らない。
- 規則の読み方: 葉があって `[scope]` のキーが無ければ絞らない (Q18)。process.spawn は範囲があればビルド時に解決した絶対パスにだけ x、無ければ全体に rx。process.spawn の葉は子の共有ライブラリの道 (/lib・/lib64・/usr/lib・/usr/lib64) に rx。io.display は /dev/dri・/dev/shm・/tmp/.X11-unix・/run/user などを粗く開け、socket を拒まない。io.fs.write の範囲の根 (`/` 以外) は `mkdir` として表に載せる (R7 が起動時に作る)。
- `ksn build` が Linux のネイティブで `target/<kind>/.ksn-trust` に `confine = "sha256:<hash>"`・`confine_abi = 4`・`confine_version = 1` を足す (段 3 で証明書へ移す)。
- 差し込み (R7 の `.preinit_array`)・Landlock と seccomp の実際の呼び出しはこのトラックでは作っていない。
- shortcut: link のライブラリが標準の道の外 (絶対パスの dlopen) にあると読めない。R7 で lock の link の道を表に足す。
- 試験: stage0/src/confine.rs の単体 5 本 (`cargo test --bin ksn confine`)・toolchain_trust.rs の `.ksn-trust` の confine の欄。
- 既知の失敗 (この枝の変更と無関係): stage0/tests/process.rs の 3 本 (`child_gets_the_scope_env_vars_names`・`spawn_scope_*` 2 本) が kasane.lock の範囲の広がり (E9060) で止まる。
