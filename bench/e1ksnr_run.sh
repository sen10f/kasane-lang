#!/bin/bash
# w/e1ksnr の本測定を 1 本で回す (切り離して起動する): ksnr と Rust の再測定を 2 モデル各 5 回。
# 終わったら e1.csv へ追記して ci・diff・分類を bench/results/e1ksnr-report.txt に書く。
# 鍵は環境変数 LITELLM_API_KEY だけ (出力しない)。使い方: setsid nohup bash bench/e1ksnr_run.sh > /dev/null 2>&1 < /dev/null &
cd "$(dirname "$0")/.." || exit 1
export PATH=$HOME/.cargo/bin:$PATH KSN_BENCH_EXE=$HOME/ksn-target/slot4/release/ksn
export LITELLM_API_KEY=$(grep -oE 'sk-[A-Za-z0-9_-]+' ~/.claude/projects/-home-yukki-kasane/memory/bench-llm-endpoint.md | head -1)
mkdir -p bench/results/logs
chain() {  # lang tag model
  for r in 1 2 3 4 5; do
    python3 bench/run_bench.py --lang "$1" --base http://192.168.0.180:4000 --model "$3" --api-key-env LITELLM_API_KEY \
      --split heldout --max-tokens 32000 --jobs 3 --timeout 1800 --tag "$2-$3-r$r" > "bench/results/logs/$1-$3-r$r.log" 2>&1
  done
}
for m in nemotron-3.5-lightning-30b-a3b inkling-2-small; do
  chain ksnr e1h-ksnr "$m" &
  chain rust e1h-rs2 "$m" &
done
wait
{
  python3 -I bench/ksnr_append.py e1h-ksnr e1h-rs2
  python3 -I bench/e1_ci.py ci --split heldout
  for m in nemotron inkling; do
    python3 -I bench/e1_ci.py diff "e1h-rs2:rust:$m" "e1h-ksnr:ksnr:$m" --split heldout
  done
  python3 -I bench/ksnr_classes.py e1h-ksnr
} > bench/results/e1ksnr-report.txt 2>&1
