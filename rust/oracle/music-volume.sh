#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# C++ 參考版的音樂音量鍵是否改變實際輸出（worklist 的 ver-music-volume，結論見 docs/rust-remake/known-differences.md）。
# SDL 的 disk 音訊驅動把混音結果寫成原始檔；戰場音樂播放中按 Shift+- 十次或 F9 一次，比較按鍵前後 8 秒的 RMS。
#
# 用法：rust/oracle/music-volume.sh <repo 外的輸出目錄>
# 先決條件：rust/oracle/build-cpp.sh --game。錄音檔含原版音樂，留在輸出目錄，不入庫。
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle}
SYND_DATA=${SYND_DATA:-$SYNDICATES/freesynd/synd-data}
IMAGE=${BUILD_IMAGE:-freesynd-build:latest}
[[ $# -eq 1 ]] || { sed -n 4,8p "$0" >&2; exit 2; }
mkdir -p "$1"
OUT=$(cd "$1" && pwd)
case "$OUT" in "$MAIN"/*) echo "輸出目錄要在 repo 外：$OUT" >&2; exit 2 ;; esac
test -f "$CACHE/build/game/freesynd" || { echo "先跑 build-cpp.sh --game" >&2; exit 2; }
for d in "$CACHE/src/data" "$SYND_DATA" "$HERE/music-volume"; do test -d "$d" || { echo "找不到 $d" >&2; exit 2; }; done
for mode in vol f9; do
    rm -rf "${OUT:?}/$mode"; mkdir -p "$OUT/$mode"
    echo "== $mode"
    timeout 300 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 2g --cpus 2 --pids-limit 256 \
        --log-opt max-size=10m --log-opt max-file=3 -e HOME=/tmp -e MODE=$mode \
        -v "$CACHE/build":/cpp:ro -v "$CACHE/src/data":/fsdata:ro -v "$SYND_DATA":/synddata:ro \
        -v "$HERE/music-volume":/scripts:ro -v "$OUT/$mode":/out "$IMAGE" bash /scripts/run.sh >/dev/null 2>&1 || true
    timeout 300 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 32 \
        --log-opt max-size=10m --log-opt max-file=3 -v "$OUT/$mode":/out:ro -v "$HERE/music-volume":/scripts:ro \
        python:3.12-slim python3 -I /scripts/rms.py
done
