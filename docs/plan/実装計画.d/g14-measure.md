# G14 (能力の実行時の強制) の測定

段 2 の直後の R0 (docs/plan/実装計画.d/stage2-steps.md の 3 章) の記録。R0a の測定のあと R6・R7 が入り、R0b・R8 は強制ありで回した記録を後ろに足した。測ったのは開発の環境 (WSL2) だけで、CI (GitHub の ubuntu-latest) と Debian 12 は測っていない。

## R0a カーネルの Landlock・LSM・seccomp と `.preinit_array` (2026-12-07、WSL2)

試作の C (scratchpad。リポジトリには入れない) を clang でビルドして走らせた。

| 項目 | 結果 |
|---|---|
| カーネル | 6.18.58.1-microsoft-standard-WSL2 (Ubuntu 24.04.3 LTS、glibc 2.39) |
| Landlock の ABI (`landlock_create_ruleset(NULL, 0, LANDLOCK_CREATE_RULESET_VERSION)`) | **7** (決定 46 の下限 ABI 4 を満たす。TCP のポートを絞る ABI 4 の規則が使える) |
| LSM の一覧 | `/sys/kernel/security/lsm` は読めない (securityfs が mount されていない)。カーネルの設定 (`/proc/config.gz`) は `CONFIG_SECURITY_LANDLOCK=y`・`CONFIG_LSM="landlock,lockdown,yama,loadpin,safesetid,integrity,selinux,apparmor,tomoyo,bpf"` で、上の呼び出しが ABI を返す (Landlock が無効なら EOPNOTSUPP) ので、Landlock は有効 |
| seccomp の filter | `CONFIG_SECCOMP_FILTER=y`。`PR_SET_NO_NEW_PRIVS` の後に `SECCOMP_SET_MODE_FILTER` で getppid を EPERM にする filter を入れると、入れた後の getppid は -1・EPERM になった。`SECCOMP_GET_ACTION_AVAIL` で `SECCOMP_RET_ERRNO` も使える |
| `.preinit_array` と共有ライブラリの初期化子の順 | 実行体の `.preinit_array` の関数 → 依存の共有ライブラリの `constructor` → 実行体の `constructor` の順に走った (各関数で fd 2 に書いて確かめた)。R7 の `ksn_rt_confine` を `.preinit_array` に置けば、`[native]` の共有ライブラリの初期化子より先に絞れる |

注: 最初の 1 回は各関数の中で静的な数を数えるだけで順を取り、順が逆に見えた (実行体の constructor が先)。fd 2 に書く形で取り直した値を正とした。静的な数の読み違いの原因は調べていない。

## Q22 の材料

- 開発の環境 (WSL2 の今の既定のカーネル 6.18) は ABI 7 で、決定 46 の下限 ABI 4 を満たす。手順書の裁定 24 の「WSL2 の既定のカーネル (6.6 系) は ABI 3 まで」は今の環境には当たらない。
- CI (ubuntu-latest) と Debian 12 (カーネル 6.1 系。ABI 4 は Linux 6.7 から【推】) は測っていない。Debian 12・Ubuntu 22.04 の利用者の実行体が 101 になりうること (Q22 の中身) は変わらない。
- R0b (apps・examples・selfhost/driver・E1 の OS の課題を強制ありで回す) は R7 の後 (下に記録した)。

## R0b 強制ありとなしの比較 (2026-12-08、WSL2、`dev-fast` の ksn)

環境は R0a と同じ (カーネル 6.18.58.1、Landlock の ABI 7)。強制あり = 既定の `ksn test --both`・`ksn build` (組み込みの LLVM と lld。`.preinit_array` で Landlock・seccomp を掛ける)。強制なし = `KSN_CLANG_ARGS=-fsanitize-recover=all` と `--untrusted-toolchain` で作る (`confine_target` が sanitizer のビルドを対象から外すので、`.ksn-trust` に `confine` の行が付かず、実行体は何も掛けない。examples/demo で、強制ありは 3 行、強制なしは 0 行を確かめた)。ほかに正しい外し方は無い (実行時の環境変数で外す口は決定 46 で作らない)。

### apps・examples・selfhost/driver (27 パッケージ)

各パッケージの根で、(1) `ksn test --both` を強制あり・なしで走らせ、(2) `ksn build` で作った実行体を引数なし・標準入力なしで 8 秒まで走らせ、(1)(2) の終了コードと出力 (時刻と ms は正規化) を比べた。

| 項目 | 結果 |
|---|---|
| パッケージ数 | 27 (apps 6、examples 20、selfhost/driver 1) |
| `ksn test --both` が強制ありで落ちるもの、強制なしと違うもの | 0・0 (`examples/tutorial_ffi` の 2 本は強制なしでも「`rect_from` が `libffi.so` に無い」で落ちたが、測定のやり方の誤り。下の行) |
| 実行体の終了コード・出力が強制ありとなしで違うもの | 0 (最初の測定で `apps/shortener_https` が違うと出たのは、1 行の JSON の時刻の差だった。正規化して同じ) |
| 強制なしでも動かないもの (強制と無関係) | 4 つとも処理系・例の誤りではなく測定のやり方の側。`examples/tutorial_ffi`・`examples/tutorial_bindgen` は先に各ディレクトリの `sh build.sh` で C の共有ライブラリ (`libffi.so`・`libdemo.so`) を作る前提で、作らずに走らせたため落ちた (tutorial_ffi は `search = ["."]` に libffi.so が無く、システムの別の `libffi.so` が引かれて `rect_from` が無いと出た)。build.sh の後は `ksn test` 2 本・`ksn run` とも通る。`apps/todo_spa` は wasm 用 (`web/` の boot.mjs が `env` を差す) でネイティブでは `env` を読めず 101 になるのが仕様。`examples/kvlib` は `entry` の無いライブラリで、`ksn build` は「ライブラリなので bundle」を作り、実行体を引数なしで走らせると 2 で終わるのが仕様 (`ksn test` は 4 本通る)。どれも強制ありと同じ結果。`run_tests.py` は apps の `check`・`fmt --check` (todo_spa を含む) を回すが、`examples/tutorial_*`・`kvlib` の `test` は含まない |
| 引数なしで使い方を出して 1 で終わるもの (同じ) | `apps/csvtool`、`apps/shortener_https`、`selfhost/driver` |
| 8 秒で時間切れ (サーバー。同じ) | `apps/wiki` (124) |

結論: 強制ありで動かなくなったものは 0。食い違いも 0 (spawn を含む。selfhost/driver は試験を持たず、引数なしの使い方の表示までを比べた。ksn・clang・rm・mkdir を起動する経路の実走は比べていない)。

注意: 実行体は引数なしで走らせたので、各アプリの本来の動き (サーバーの待ち受け・ファイルの書き・子の起動) は、`ksn test --both` の試験の中の分と引数なしの起動までしか比べていない。範囲を書いたときの拒否は confine.rs・scope_fs.rs・net_more.rs・process.rs が確かめる。

### E1 の OS の課題 6 本の参照解 (bench/tasks。LLM は呼ばない)

fs_append・fs_count_lines・net_loopback・process_status・thread_sum・time_sleep の `reference.ksn` と `tests.ksn` から、bench と同じ一時パッケージを作り、`ksn test --both` を強制あり・なしで走らせた。

| 雛形 | 強制あり | 強制なし | 食い違い |
|---|---|---|---|
| 今の bench の雛形 (`[allow]`・`[scope]` なし) 6 本 | 6 本とも rc 0 | 6 本とも rc 0 | 0 (出力も同じ) |
| `[allow]` と `[scope]` を置いた雛形 4 本 (fs_append・fs_count_lines は `io.fs.read`・`io.fs.write` を `./`、net_loopback は connect を `127.0.0.1:1-65535`・listen を `127.0.0.1:0`、process_status は `process.spawn` を `/bin/true`・`/bin/false`。thread_sum・time_sleep は範囲を付ける葉が無い) | 4 本とも rc 0 | 4 本とも rc 0 | 0 (出力も同じ) |

結論: 食い違いは spawn を含めて 0 (目標は spawn を除いて 0 なので満たす)。代用の明記: e1-2b の 1 回目の答案は無いので参照解だけで行った。LLM の答案には、範囲に使う道具の絶対パス・範囲の書き忘れなどの誤りが入りうるので、答案での食い違いは測っていない。

### 未測定

- **E1 で範囲の誤り・書き忘れの件数 (改修計画 :492)**: 未測定。LLM を呼ぶ測定 (26 課題 × 2 × 3 回。OS の課題の評価のパッケージの根に `[allow]` と `[scope]` を置く雛形) で、範囲の外の Err・E9046 などの件数を e1.csv と結果.md に記録する作業で、この枝では行わなかった。
- CI (ubuntu-latest) と Debian 12 のカーネルの ABI (Q22)。
- UDP・UNIX ソケットの宛先の強制 (ABI 4 は TCP だけ)。

## R8 で足した診断

子の起動 (`std.process`) が EACCES で拒まれると、ネイティブの実行時 (sysrt.c) が標準エラーに `ksn: process.spawn of <絶対パス> was refused (EACCES). The program or a path its child needs is outside [scope]; add it to [scope] "process.spawn" (programs) or "io.fs.read" (libraries and data) in kasane.toml.` を 1 行出す (決定 49)。範囲の照合の拒否 (R3) と、Landlock・seccomp が execve を拒んだ場合の両方。戻り値は今までどおり `Err` (EACCES)。子の中で共有ライブラリが開けず落ちる場合は、親からは子の終了コードしか見えないので案内は出ない。試験は process.rs の `spawn_scope_matches_absolute_paths_and_ignores_a_shadowing_path`。
