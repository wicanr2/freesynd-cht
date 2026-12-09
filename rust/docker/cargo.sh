#!/usr/bin/env bash
# 在 docker 內執行 cargo。主機不裝 Rust。
#
# 用法：rust/docker/cargo.sh [選項] <cargo 參數...>
#   --net          開網路（cargo fetch、新增相依時用）。預設 --network none 加 --offline。
#   --tgt NAME     使用獨立 target 目錄（並行代理各用一個，避免 cargo 檔案鎖互等）。預設 main。
#   --xvfb         以 Xvfb 包住指令（headless 視窗測試）。
#   --sh           第一個參數改當 shell 指令執行，不自動加 cargo。
#   --mount H:C    額外把主機目錄 H 掛到容器 C（可重複）。H 必須是已存在的目錄。
#   --env K=V      把環境變數傳進容器（可重複）。
#
# 環境變數：
#   FSR_CACHE      快取根目錄，預設 <freesynd-cht 上一層>/.rs-cache
#   SYND_DATA      原版資料目錄，唯讀掛到 /synd-data。預設 ~/syndicates/freesynd/synd-data
#   FSR_CPUS / FSR_MEM / FSR_TIMEOUT  資源與時間上限，預設 4 / 12g / 3600 秒
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)            # freesynd-cht 或它的 worktree
# 快取與原版資料以主 repo 為準，worktree 內執行也共用同一份。
MAIN=$(dirname "$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
SYND_DATA=${SYND_DATA:-$(cd "$MAIN/.." && pwd)/freesynd/synd-data}
NET=none
TGT=main
XVFB=0
SH=0
EXTRA_MOUNT=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --net) NET=bridge; shift ;;
        --tgt) TGT=$2; shift 2 ;;
        --xvfb) XVFB=1; shift ;;
        --sh) SH=1; shift ;;
        --env) EXTRA_MOUNT+=(-e "$2"); shift 2 ;;
        --mount) EXTRA_MOUNT+=(-v "$2"); test -d "${2%%:*}" || { echo "--mount 來源不是目錄：${2%%:*}" >&2; exit 2; }; shift 2 ;;
        *) break ;;
    esac
done

test -d "$ROOT/rust" || { echo "找不到 $ROOT/rust" >&2; exit 2; }
mkdir -p "$CACHE/cargo" "$CACHE/target-$TGT" "$CACHE/home"

DATA_MOUNT=()
if [[ -d "$SYND_DATA" ]]; then
    DATA_MOUNT=(-v "$SYND_DATA":/synd-data:ro -e FSR_SYND_DATA=/synd-data)
fi

OFFLINE=()
if [[ $NET == none ]]; then
    OFFLINE=(-e CARGO_NET_OFFLINE=true)
fi

if [[ $SH == 1 ]]; then
    CMD=(bash -c "$*")
else
    CMD=(cargo "$@")
fi
if [[ $XVFB == 1 ]]; then
    # xvfb-run 在本映像內等不到 Xvfb 的 SIGUSR1 就緒訊號而卡住，改成自行背景啟動並等 socket 出現。
    CMD=(sh -c 'Xvfb :77 -screen 0 1280x960x24 -nolisten tcp >/dev/null 2>&1 &
        for i in $(seq 100); do [ -e /tmp/.X11-unix/X77 ] && break; sleep 0.1; done
        DISPLAY=:77 exec "$@"' sh "${CMD[@]}")
fi

exec timeout -s KILL "${FSR_TIMEOUT:-3600}" docker run --rm \
    --network "$NET" \
    -u "$(id -u):$(id -g)" \
    --memory "${FSR_MEM:-12g}" --cpus "${FSR_CPUS:-4}" --pids-limit 2048 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e HOME=/cache/home -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/cache/target \
    -e PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    -e RUSTUP_HOME=/usr/local/rustup \
    "${OFFLINE[@]}" \
    -v "$ROOT":/src \
    -v "$CACHE/cargo":/cache/cargo \
    -v "$CACHE/target-$TGT":/cache/target \
    -v "$CACHE/home":/cache/home \
    "${DATA_MOUNT[@]}" \
    "${EXTRA_MOUNT[@]}" \
    -w /src/rust \
    freesynd-rs-build:latest "${CMD[@]}"
