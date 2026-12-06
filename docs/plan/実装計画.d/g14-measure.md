# G14 (能力の実行時の強制) の測定

段 2 の直後の R0 (docs/plan/実装計画.d/stage2-steps.md の 3 章) の記録。強制のコードはまだ書いていない。測ったのは開発の環境 (WSL2) だけで、CI (GitHub の ubuntu-latest) と Debian 12 は測っていない。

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
- R0b (apps・examples・selfhost/driver・E1 の OS の課題を強制ありで回す) は R7 の後。
