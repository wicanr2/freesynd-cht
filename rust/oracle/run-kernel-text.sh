#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# kernel 對拍除錯：執行一次 oracle_dump 的 kernel 子命令，把 json 與每個取樣點的摘要文字（ORACLE_KERNEL_TEXT_DIR）
# 寫到指定的本機暫存資料夾，給 Rust 測試的 FSR_ORACLE_EXPECTED、FSR_KERNEL_DUMP_DIR 對照。不寫 expected/。
# 摘要文字含任務資料（座標等），輸出資料夾不可放進 repo。
#
# 用法：rust/oracle/run-kernel-text.sh <輸出資料夾> <子命令...>
#   子命令：kernel-ticks kernel-ticks-all kernel-scenarios（可多個）
#   輸出資料夾下會有 json/（對拍檔、kernel.log）與 text/（摘要文字）。
#
# 環境變數：以 ORACLE_KERNEL_ 開頭的都傳進容器（例如 ORACLE_KERNEL_ALL_MISSIONS、ORACLE_KERNEL_ALL_INTERVAL、
#   ORACLE_KERNEL_SCENARIO_ONLY、ORACLE_KERNEL_SCENARIO_INTERVAL、ORACLE_KERNEL_TICK_MISSIONS）。
#   ORACLE_FILL 預設 0。其餘同 run-dump.sh（SYND_DATA、ORACLE_CACHE、BUILD_IMAGE、FSR_CPUS、FSR_MEM、FSR_TIMEOUT）。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle}
IMAGE=${BUILD_IMAGE:-freesynd-build:latest}
SYND_DATA=$(readlink -f "${SYND_DATA:-$SYNDICATES/freesynd/synd-data}")
CPUS=${FSR_CPUS:-2}
MEM=${FSR_MEM:-8g}
TMO=${FSR_TIMEOUT:-1800}

[[ $# -ge 2 ]] || { sed -n 7,10p "$0" >&2; exit 2; }
OUT=$1
shift
mkdir -p "$OUT/json" "$OUT/text"
OUT=$(cd "$OUT" && pwd)
case "$OUT" in "$MAIN"/*|"$HERE"/*) echo "輸出資料夾不可在 repo 內：$OUT" >&2; exit 2 ;; esac
test -x "$CACHE/build/oracle/oracle_dump" || { echo "尚未建置：請先跑 build-cpp.sh" >&2; exit 2; }
for d in "$SYND_DATA" "$CACHE" "$HERE" "$OUT/json" "$OUT/text"; do test -d "$d" || { echo "掛載來源不存在：$d" >&2; exit 2; }; done

ENVS=(-e ORACLE_FILL="${ORACLE_FILL:-0}" -e ORACLE_KERNEL_TEXT_DIR=/text)
while IFS='=' read -r k _; do
    [[ $k == ORACLE_KERNEL_* && $k != ORACLE_KERNEL_TEXT_DIR ]] && ENVS+=(-e "$k")
done < <(env)

timeout "$TMO" docker run --rm \
    -u "$(id -u):$(id -g)" \
    --memory "$MEM" --cpus "$CPUS" --pids-limit 2048 \
    --log-opt max-size=10m --log-opt max-file=3 \
    --network none \
    "${ENVS[@]}" \
    -v "$SYND_DATA":/synd-data:ro \
    -v "$CACHE":/cache:ro \
    -v "$HERE":/oracle:ro \
    -v "$OUT/json":/out \
    -v "$OUT/text":/text \
    -w /out \
    "$IMAGE" \
    /cache/build/oracle/oracle_dump /synd-data /out "$@" > "$OUT/json/dump.log" 2> "$OUT/json/dump.err" || {
        echo "oracle_dump 失敗，stderr 末段：" >&2
        tail -30 "$OUT/json/dump.err" >&2
        exit 1
    }
cat "$OUT/json/kernel.log"
