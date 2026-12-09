#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 尋路對拍：Rust 測試 `cross_check_with_reference_version` 產生隨機合成地圖的情境，
# C++ 參考版的 path_xcheck 跑同樣情境，比對兩邊輸出逐位元組相同。
#
# 用法：rust/oracle/cpp/path_xcheck/run.sh <工作目錄>
#   前置：rust/oracle/build-cpp.sh 已建好 $ORACLE_CACHE（src、conan-out、libadl-src）。
#   工作目錄放 scenarios.txt、rust.txt、cpp.txt 與 C++ 建置（約 200 MB），用完可刪。
#   C++ 端以 `#define private public` 直接設定 Mission 欄位，不經 setSurfaces。
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/../../.." && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle}
IMAGE=${ORACLE_IMAGE:-freesynd-build:latest}
[[ $# -eq 1 ]] || { sed -n 3,9p "$0" >&2; exit 2; }
WORK=$(cd "$1" && pwd)
test -d "$CACHE/src" -a -d "$CACHE/conan-out" || { echo "先跑 rust/oracle/build-cpp.sh" >&2; exit 2; }
mkdir -p "$WORK/xc" "$WORK/work"

# 1. Rust 端產生情境與輸出
"$RUST/docker/cargo.sh" --tgt main --mount "$WORK/xc":/xc --env FSR_PATH_XCHECK_DIR=/xc \
    test -q -p fs-kernel cross_check_with_reference_version

# 2. C++ 端建置並重跑同樣情境
timeout -s KILL 1800 docker run --rm --network none \
    -u "$(id -u):$(id -g)" --memory 6g --cpus 4 --pids-limit 2048 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e HOME=/work/home \
    -v "$CACHE":/cache:ro -v "$HERE":/xcheck:ro -v "$WORK/work":/work -v "$WORK/xc":/xc \
    "$IMAGE" bash /xcheck/build-and-run.sh

# 3. 比對（C++ 起點不可走時多印兩行除錯訊息，以 grep 去掉）
grep -v -e "^==== unwalk pos: " -e "^moveToDir, Movement from nonwalkable postion\$" "$WORK/xc/cpp.txt" > "$WORK/xc/cpp.filtered.txt" || true
if cmp -s "$WORK/xc/rust.txt" "$WORK/xc/cpp.filtered.txt"; then
    echo "一致：$(wc -l < "$WORK/xc/rust.txt") 行"
else
    echo "不一致，見 diff $WORK/xc/rust.txt $WORK/xc/cpp.filtered.txt" >&2
    exit 1
fi
