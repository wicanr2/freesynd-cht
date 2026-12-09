#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 掛上玩家自備的原版資料執行 oracle_dump，寫 rust/oracle/expected/*.json、dump.log 與 kernel.log。
#
# 用法：rust/oracle/run-dump.sh [--asan] [子命令...]
#   預設做法：用兩種 ORACLE_FILL（0x00、0xAA）各跑一次，輸出完全相同才寫入 expected/。
#            不同代表雜湊依賴參考版未初始化的記憶體，會列出哪些檔不同並以 3 結束，不更新 expected/。
#   --asan   改用 build-asan/ 的 AddressSanitizer 版，遇到錯誤繼續執行（halt_on_error=0），在 stderr 回報全部越界讀取，不更新 expected/。
#   子命令   palettes sprites tiles animations logos fli sounds kernel-missions kernel-surfaces kernel-ticks kernel-ticks-all kernel-scenarios all，預設 all。
#            指定部分子命令時不清空 expected/，只覆蓋產生的 json；dump.log 只在跑了解碼子命令時更新，
#            kernel.log 只在跑了 kernel 子命令時更新。
#
# 環境變數：
#   SYND_DATA      原版資料夾，預設 <syndicates>/freesynd/synd-data（可為 symlink，會先解開）。唯讀掛載。
#   ORACLE_CACHE   建置根目錄，預設 <syndicates>/.rs-cache/cpp-oracle（要先跑 build-cpp.sh）
#   BUILD_IMAGE    執行映像，預設 freesynd-build:latest
#   FSR_CPUS / FSR_MEM / FSR_TIMEOUT  預設 2 / 8g / 1800 秒
#
# 容器 --network none，掛原版資料、建置快取、本目錄（讀 kernel-scenarios.txt）三處唯讀，另掛輸出資料夾。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
# 主 repo 的上一層。worktree 內執行時以 git common dir 找回主 repo（與 rust/docker/cargo.sh 相同）。
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle}
IMAGE=${BUILD_IMAGE:-freesynd-build:latest}
SYND_DATA=${SYND_DATA:-$SYNDICATES/freesynd/synd-data}
CPUS=${FSR_CPUS:-2}
MEM=${FSR_MEM:-8g}
TMO=${FSR_TIMEOUT:-1800}

ASAN=0
CMDS=()
for a in "$@"; do
    case "$a" in
        --asan) ASAN=1 ;;
        *) CMDS+=("$a") ;;
    esac
done

SYND_DATA=$(readlink -f "$SYND_DATA")
test -d "$SYND_DATA" || { echo "找不到原版資料夾：$SYND_DATA" >&2; exit 2; }
BIN_DIR=build
[[ $ASAN == 1 ]] && BIN_DIR=build-asan
test -x "$CACHE/$BIN_DIR/oracle/oracle_dump" || { echo "尚未建置：請先跑 build-cpp.sh${ASAN:+（ASan 版加 --asan）}" >&2; exit 2; }
mkdir -p "$HERE/expected"

# 單次執行：run_once <fill> <輸出子目錄名>
run_once() {
    local fill=$1 sub=$2
    local out=$CACHE/$sub
    rm -rf "${out:?}"
    mkdir -p "$out"
    for d in "$SYND_DATA" "$CACHE" "$out" "$HERE"; do test -d "$d" || { echo "掛載來源不存在：$d" >&2; exit 2; }; done
    timeout "$TMO" docker run --rm \
        -u "$(id -u):$(id -g)" \
        --memory "$MEM" --cpus "$CPUS" --pids-limit 2048 \
        --log-opt max-size=10m --log-opt max-file=3 \
        --network none \
        -e ORACLE_FILL="$fill" \
        -e ASAN_OPTIONS=detect_leaks=0:abort_on_error=0:halt_on_error=0 \
        -v "$SYND_DATA":/synd-data:ro \
        -v "$CACHE":/cache:ro \
        -v "$HERE":/oracle:ro \
        -v "$out":/out \
        -w /out \
        "$IMAGE" \
        /cache/$BIN_DIR/oracle/oracle_dump /synd-data /out "${CMDS[@]}" \
        > "$out/dump.log" 2> "$out/dump.err" || {
            echo "oracle_dump 失敗（fill=$fill），stderr 末段：" >&2
            tail -30 "$out/dump.err" >&2
            return 1
        }
}

if [[ $ASAN == 1 ]]; then
    run_once 0 run-asan || true
    echo "== ASan 版 stdout"; cat "$CACHE/run-asan/dump.log"
    echo "== ASan 版 stderr"; cat "$CACHE/run-asan/dump.err"
    exit 0
fi

run_once 0 run-fill00
run_once 170 run-fill-aa   # 0xAA

# 兩次輸出必須完全相同（含 dump.log、kernel.log 的統計，stderr 與 kernel-lib.log 不比）
status=0
for f in "$CACHE"/run-fill00/*.json "$CACHE"/run-fill00/dump.log "$CACHE"/run-fill00/kernel.log; do
    [[ -e "$f" ]] || continue
    b=$(basename "$f")
    if ! cmp -s "$f" "$CACHE/run-fill-aa/$b"; then
        echo "不同（依賴未初始化記憶體）：$b" >&2
        status=3
    fi
done
for f in "$CACHE"/run-fill-aa/*.json; do
    test -f "$CACHE/run-fill00/$(basename "$f")" || { echo "只在 0xAA 那次出現：$(basename "$f")" >&2; status=3; }
done
if [[ $status != 0 ]]; then
    echo "兩種填值的輸出不同，未更新 expected/。兩份輸出留在 $CACHE/run-fill00 與 $CACHE/run-fill-aa" >&2
    exit $status
fi

# 全部子命令才整批替換；部分子命令只覆蓋對應檔案
ALL=0
[[ ${#CMDS[@]} -eq 0 || " ${CMDS[*]} " == *" all "* ]] && ALL=1
want() {  # want <子命令>：這次有沒有跑
    [[ $ALL == 1 || " ${CMDS[*]} " == *" $1 "* ]]
}
DECODERS=0
for c in palettes sprites tiles animations logos fli sounds; do want "$c" && DECODERS=1; done
KERNEL=0
for c in kernel-missions kernel-surfaces kernel-ticks kernel-ticks-all kernel-scenarios; do want "$c" && KERNEL=1; done
if [[ $ALL == 1 ]]; then
    rm -f "$HERE"/expected/*.json "$HERE"/expected/dump.log "$HERE"/expected/kernel.log
fi
cp "$CACHE"/run-fill00/*.json "$HERE/expected/"
[[ $DECODERS == 1 ]] && cp "$CACHE/run-fill00/dump.log" "$HERE/expected/dump.log"
[[ $KERNEL == 1 ]] && cp "$CACHE/run-fill00/kernel.log" "$HERE/expected/kernel.log"
echo "已寫入 $HERE/expected/（$(ls "$HERE"/expected/*.json | wc -l) 個 json），兩種填值輸出相同"
[[ $DECODERS == 1 ]] && cat "$CACHE/run-fill00/dump.log"
[[ $KERNEL == 1 ]] && cat "$CACHE/run-fill00/kernel.log"
exit 0
