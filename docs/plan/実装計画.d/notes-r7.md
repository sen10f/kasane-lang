# R7 `.preinit_array` での差し込み (G14 の強制) の記録

段 2 の直後の R7 (stage2-steps.md 3 章)。枝 `w/r7`。CHANGELOG へ移す材料と、設計との差、残りをここに書く。

## CHANGELOG へ移す材料

- Linux のネイティブの実行体は、main の前に `.preinit_array` の `ksn_rt_confine` (stage0/src/kir_rt.c) が G14 の表 (R6 の `confine::render` の文面そのもの。`@ksn_rt_confine_tab` として下ろしの時に埋め込む) を読み、次の順に掛ける: Landlock の ABI の確かめ → argv (env.args が無いとき) と環境変数 (env.vars が無いとき) を消去 → io.console.in・out が無ければ fd 0・1 を /dev/null → io.fs.write の根を `mkdir -p` → no_new_privs → Landlock (io.fs.* の根ごとの権利・TCP の connect/bind のポート) → seccomp (拒否表。execve・socket と常に拒む表)。起動時に無い根には規則を置かない (決定 49)。
- ABI が表の下限 (4) に足りない・Landlock が無い・seccomp が掛からないときは、`panic: cannot confine this program (G14): ...` を出して終了コード 101。実行時の環境変数で外す口は無い。ABI を偽る口 (`KSN_TEST_FAKE_LANDLOCK_ABI`) は `--features test-hooks` のビルド (`-DKSN_TEST_HOOKS` で kir_rt.c のビットコードを作る) だけにある。
- 掛かるのは `ksn build` の Linux のネイティブ (x86_64・aarch64) の既定と、`ksn test --both` のネイティブ。Windows・macOS・wasm・VM・バンドルの退避は掛からない。`--emit-llvm`・`--emit obj` は表を足さない (実行体にならない)。
- R6 の shortcut の解消: 根の `[native] dynamic` の探索先 (`search`。根からの絶対パス) の読みと実行を表に足した (`confine::add_native_dirs`)。
- 表の版を 2 にした (`CONFINE_VERSION`。`keep-env` の行と権利の写しの変更)。`.ksn-trust` の `confine_version = 2`。ビルドのキャッシュの鍵に表の hash を入れた。

## 設計との差 (決めたこと)

1. `.preinit_array` の登録は kir_llvm でなく kir_rt.c の側 (`__attribute__((section(".preinit_array"), used))`)。kir_llvm は表の定数 `@ksn_rt_confine_tab` を足すだけ (`kir_llvm::embed_confine`。足した IR は `needs_runtime` が kir_rt を必ずリンクさせる)。表の定数が無い道 (`ksn kir --native` など) では弱い宣言が NULL で、何もしない。
2. `.preinit_array` の時点では libc の `environ` がまだ NULL なので、環境変数は関数の引数 `envp` で読み・消す。env.vars が無くても、子へ渡す基本の組 (PATH・HOME・LANG・LC_ALL・LC_CTYPE・TZ・TMPDIR・TERM。sysrt.c の `ksn_child_env_base` と同じ) と、根の `[scope]` の env.vars の名前・前置きは残す (`keep-env` の行。子に渡る・libc が読むため。消すと process の試験が壊れた)。
3. execve は起動する実行ファイルの READ_FILE も要る (Linux 6.18 の実測。x だけでは EACCES)。R6 の「根は x だけ」は、process.spawn に範囲が無いとき「根は x、標準の置き場 (/bin /usr/bin /usr/local/bin /sbin /usr/sbin) は rx」に、範囲があるとき「範囲の絶対パスは rx」に改めた。根を rx にすると io.fs.read の `[scope]` が無効になるので根は x のまま。
4. 書きの権利 (`w`) に READ_DIR を足した。根の Dir を O_RDONLY で開く実行時 (sysrt.c の beneath_open) が要るため。ディレクトリの一覧は読めるが、ファイルの中身 (READ_FILE) は読めない。
5. `ksn test` のネイティブは、試験の本体が `uses` を持たず効果が本体から求まるので、葉を全部あるものとして表を作る。強制が残るのは `[scope]` のキーがある io.fs.* の根・io.fs.write の mkdir・常に拒む表。網の Landlock は、試験が自分で listen した口へ接続する (R5) ので `Any` にし、照合は R2 の実行時に任せる。
6. 強制ありのネイティブでは io.fs.write の根が起動前に作られるので、根そのものの `create_dir` は AlreadyExists になる (VM は根が無ければ作る)。scope_fs.rs の `native_run` で `create root`・`mkdir root` の `os` を `ok` に直して比べる。
7. aarch64 を qemu-user で動かす試験 (cross_target・no_clang・ffi_native) は、qemu-user が Landlock の系を転送せず ABI 0 → 101 になるので、その 101 の文面を見て skip する。本物のカーネルでは掛かる。

## R0a の記録 (WSL2、2026-12-08 に再確認)

- カーネル 6.18.58.1-microsoft-standard-WSL2。Landlock の ABI 7 (下限 4 を満たす)。seccomp の filter・`.preinit_array` が使える (g14-measure.md の続き)。`stage0/tests/confine.rs` は実際にこのカーネルで範囲の外の open・connect を EACCES に、execve・socket を EPERM にした (強制なしなら 0)。
- CI (ubuntu-latest) と Debian 12 (カーネル 6.1) は測っていない。Q22 は開発の環境では止まらず、CI と Debian 12 の測定を残す。

## 試験

- 新しい `stage0/tests/confine.rs`: 全権の依存の extern (`uses []` と、`[scope]` つきの io.fs.read・io.net.connect) の C が範囲の外を open・connect・execve・socket すると EACCES・EPERM、範囲の中は通る、env.vars なしの環境変数が見えない、safe なコードは VM と同じ出力。ABI を偽ると 101 は `--features test-hooks` のときだけ走る (`cargo test --profile dev-fast --features test-hooks --test confine`)。
- 強制ありで壊れないことを確かめた: process・net_more・scope_fs・scope_env・scope_test・fs_rooted・ffi_native・ffi_relative_link・native_link・threads・kir_native・kir_lower・packages・tooling・cross_target・no_clang・toolchain_trust・suspend_native・net_async 系ほか。examples と apps の `ksn build` の実行体 (demo・tour・json・threads・features・ffi・native・more_*・kvapp・http・shortener・realtime・plugins・notes・todo・wiki) も強制ありで動いた。apps/todo_spa は `env` の共有ライブラリが無く 101 (R7 の前から同じ)。

## 残り

- R0b (apps・examples・selfhost/driver・E1 の OS の課題 6 本を強制ありで全部回す) は未実施。selfhost/driver は spawn と env.var の範囲を根に書くまで動かない見込み。
- 実行時に clang で kir_rt.c をコンパイルする退避の道 (ビットコードが無いとき) は test-hooks の定義を渡さない。
- UDP と UNIX ソケットの宛先は Landlock の網の規則の外 (ABI 4 は TCP だけ)。
- 承認が要る lock の変更は無い (`ksn lock --accept` は当てていない)。

## 指摘の反映 (R7 レビュー)

- keep-env: 基本の組 (PATH・HOME・LANG・LC_ALL・LC_CTYPE・TZ・TMPDIR・TERM) は process.spawn がある時だけ残す。env.vars が無く process.spawn も無い全権の extern からは HOME・PATH も getenv で見えない。試験 extern_without_leaves_gets_nothing に base_env_probe を足した。
- io.fs.write の根: ネイティブは Landlock のため起動前に根を作る。VM との不一致を出力の文字列置換で消さず、「根は起動時に在る」を仕様として試験の準備 (pkg()) で VM 側にも根を作り、根そのものの create_dir は両実行系で AlreadyExists (os) と固定した。置換は削除。
