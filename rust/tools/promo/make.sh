#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 推廣片總控：擷取 → 素材 → 合成，從頭重跑。說明與分鏡表見 docs/rust-remake/promo-video.md。
#
# 用法：rust/tools/promo/make.sh [capture|assets|compose ...]   不給參數時三段依序全跑
#
#   capture  rust/tools/promo/capture.sh（全部步驟；只跑部分步驟時直接呼叫 capture.sh）
#   assets   freesynd-rs-video 容器內跑 assets.sh
#   compose  freesynd-rs-video 容器內跑 compose.sh
#
# 輸出在 $PROMO_DIR（預設 <syndicates>/.rs-cache/promo）：cap/ 擷取、work/ 素材與中間檔、out/ 成品：
# out/極道梟雄-rust-vs-cpp.mp4、out/contact-sheet.png、out/storyboard.tsv、out/check.txt。全部含原版素材，不進 repo。
#
# 映像：freesynd-rs-video:1（本目錄的 Dockerfile，不存在時自動建置，apt 需要網路）。
# 資源：每個容器 --cpus 2（FSR_CPUS），ffmpeg 一律 -threads 2 -preset veryfast。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
export PROMO_DIR=${PROMO_DIR:-$SYNDICATES/.rs-cache/promo}
export FSR_CPUS=${FSR_CPUS:-2} FSR_MEM=${FSR_MEM:-6g}
IMAGE=${PROMO_VIDEO_IMAGE:-freesynd-rs-video:1}

case "$PROMO_DIR" in "$MAIN"/*|"$HERE"/*) echo "輸出目錄要在 repo 外：$PROMO_DIR" >&2; exit 2 ;; esac
mkdir -p "$PROMO_DIR/cap" "$PROMO_DIR/work"

if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    echo "== 建置 $IMAGE"
    timeout 1800 docker build --network host -t "$IMAGE" "$HERE"
fi

# in_video <腳本>：/cap 唯讀，/work 可寫
in_video() {
    for d in "$HERE" "$PROMO_DIR/cap" "$PROMO_DIR/work"; do test -d "$d" || { echo "掛載來源不是目錄：$d" >&2; exit 2; }; done
    timeout 3600 docker run --rm --network none -u "$(id -u):$(id -g)" --name "fsr-promo-video-$$" \
        --cpus "$FSR_CPUS" --memory 4g --pids-limit 256 --log-opt max-size=10m --log-opt max-file=3 \
        -e HOME=/tmp -v "$HERE":/tools:ro -v "$PROMO_DIR/cap":/cap:ro -v "$PROMO_DIR/work":/work \
        "$IMAGE" bash "/tools/$1"
}

STAGES=("$@")
[[ ${#STAGES[@]} -gt 0 ]] || STAGES=(capture assets compose)
for s in "${STAGES[@]}"; do
    echo "######## $s"
    case "$s" in
        capture) "$HERE/capture.sh" ;;
        assets) in_video assets.sh ;;
        compose) in_video compose.sh ;;
        *) echo "未知階段 $s" >&2; exit 2 ;;
    esac
done
if [[ -f "$PROMO_DIR/work/out/極道梟雄-rust-vs-cpp.mp4" ]]; then
    mkdir -p "$PROMO_DIR/out"
    cp "$PROMO_DIR/work/out/"* "$PROMO_DIR/out/"
    echo "成品：$PROMO_DIR/out/極道梟雄-rust-vs-cpp.mp4"
fi
