#!/usr/bin/env bash
# 受け入れが要る差分 (E9060〜E9071) を持つパッケージの kasane.lock を、人が差分を確かめた上で受け入れる台本。
# 使い方: KSN=/path/to/ksn bash scripts/accept_locks.sh   (または bash scripts/accept_locks.sh /path/to/ksn)
# 各パッケージで `ksn lock --diff` の差分を表示し、出てきた `ksn lock --accept <dep>@<token>` を実行して、最後に `ksn check` で確かめる。
# 差分を読んでから走らせること (--accept は幅の拡大・全権の印・公開 API の変更を受け入れる)。一覧と理由は docs/plan/notes/w-lock.md。
set -euo pipefail

KSN="${1:-${KSN:-}}"
if [ -z "$KSN" ]; then
  echo "ksn の実行ファイルを KSN=... か第 1 引数で渡す" >&2
  exit 2
fi
KSN="$(readlink -f "$KSN")"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

# 依存される側 (path 依存の先) を先に。
PACKAGES=(
  ui/kasane/event
  ui/kasane/scroll
  ui/kasane/widgets
  ui/kasane
  examples/kvapp
  examples/tutorial_ui
  examples/ui_demo
  selfhost/borrow
  selfhost/driver
  selfhost/effects
  selfhost/fmt
  selfhost/lower
  selfhost/resolve
  selfhost/types
  stage0/tests/data/ui_parity/drv_event
  stage0/tests/data/ui_parity/drv_layout
  stage0/tests/data/ui_parity/drv_tree
  bench/tasks/ffi_tags/fixture/bench
)

accept_one() {
  local dir="$1" i cmds
  cd "$ROOT/$dir"
  for i in 1 2 3 4; do
    # path 依存の中身が変わっていたら (E9022) lock を依存の現状へ合わせ直す (受け入れではない)
    if "$KSN" check 2>&1 | grep -q 'E9022'; then "$KSN" update >/dev/null 2>&1 || true; fi
    cmds="$("$KSN" lock --diff 2>&1 | grep -o 'ksn lock --accept [A-Za-z0-9_.-]*@[0-9a-f]*' | sort -u || true)"
    [ -z "$cmds" ] && return 0
    echo "== $dir ($i)"
    "$KSN" lock --diff 2>&1 | head -80 || true  # 差分があると --diff は非 0 で終わる (pipefail で止めない)
    while read -r c; do
      echo "-- $c"
      "$KSN" ${c#ksn }
    done <<<"$cmds"
  done
}

for _round in 1 2; do
  for p in "${PACKAGES[@]}"; do accept_one "$p"; done
done

for p in "${PACKAGES[@]}"; do
  echo "== check $p"
  (cd "$ROOT/$p" && "$KSN" check)
done
echo "全パッケージ ksn check ✓"
