#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 以輸入腳本在 Xvfb 下跑桌面版，存下畫布 PNG。自動化試玩與畫面驗收用。
#
# 用法：rust/docker/play.sh [選項] <腳本檔> <輸出目錄>
#   --profile P   顯示設定檔 classic、hd-crisp（預設）、hd-smooth
#   --intro       播片頭（預設不播，腳本從標題畫面開始）
#   --dt MS       固定每幀毫秒數（預設 20），幀號對應確定的遊戲時間
#   --seed N      GameRng 種子（預設 1）
#   --release     用 release 建置
#   --tgt NAME    cargo 目標目錄（預設 main）
#   --language N  user.conf 的 language：0 跟隨系統、1 法文、2 義大利文、3 德文、4 英文、5 繁體中文、6 日文、7 簡體中文（預設 5）
#
# 腳本格式見 crates/fs-platform/src/runner.rs 開頭。腳本內 `dump` 的路徑以 /out 為根，
# 例如 `100 dump /out/run1/010-main.png`；需要的子目錄由本腳本先建立。
# 輸出目錄另有 conf/（user.conf）、saves/（存檔）、game.log、log-<腳本名>.txt（stderr 與結束碼）。
# 原版資料由 cargo.sh 唯讀掛上（SYND_DATA）。
# 觸控模擬：環境變數 FSR_TOUCH_SIM、FSR_TOUCH_SIM_SIZE、FSR_TOUCH_SIM_DP、FSR_TOUCH_SIM_INSETS 有設就轉給遊戲
# （見 crates/fs-platform/src/touch.rs 的 TouchSimConfig::from_env），腳本可用 tap、wtap、stap、back、wdump 等觸控指令。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
PROFILE=hd-crisp
INTRO=false
DT=20
SEED=1
PROFILE_DIR=debug
BUILD_FLAGS=""
TGT=main
LANGUAGE=5

while [[ $# -gt 0 ]]; do
    case "$1" in
        --profile) PROFILE=$2; shift 2 ;;
        --intro) INTRO=true; shift ;;
        --dt) DT=$2; shift 2 ;;
        --seed) SEED=$2; shift 2 ;;
        --release) PROFILE_DIR=release; BUILD_FLAGS=--release; shift ;;
        --tgt) TGT=$2; shift 2 ;;
        --language) LANGUAGE=$2; shift 2 ;;
        -*) echo "未知選項：$1" >&2; exit 2 ;;
        *) break ;;
    esac
done
[[ $# -eq 2 ]] || { sed -n 4,19p "$0" >&2; exit 2; }
SCRIPT=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
OUT=$(cd "$2" && pwd)
test -f "$SCRIPT" || { echo "找不到腳本：$SCRIPT" >&2; exit 2; }
NAME=$(basename "$SCRIPT" .txt)
TOUCH_ENV=()
for v in FSR_TOUCH_SIM FSR_TOUCH_SIM_SIZE FSR_TOUCH_SIM_DP FSR_TOUCH_SIM_INSETS; do
    if [[ -n "${!v:-}" ]]; then TOUCH_ENV+=(--env "$v=${!v}"); fi
done

exec "$HERE/cargo.sh" --tgt "$TGT" --xvfb ${TOUCH_ENV[@]+"${TOUCH_ENV[@]}"} \
    --mount "$(dirname "$SCRIPT")":/script:ro --mount "$OUT":/out \
    --sh "set -eu
cargo build -q $BUILD_FLAGS -p freesynd
mkdir -p /out/conf /out/saves
cd /out   # game.log 寫在目前目錄
grep -oE 'dump +[^ ]+' /script/$(basename "$SCRIPT") | awk '{print \$2}' | xargs -r -n1 dirname | sort -u | xargs -r mkdir -p
cat > /out/conf/user.conf <<CONF
fullscreen = false
play_intro = $INTRO
test_data = false
language = $LANGUAGE
save_data_dir = /out/saves
sound_volume = 100
ai_smart = true
display_profile = $PROFILE
CONF
set +e
FSR_SCRIPT=/script/$(basename "$SCRIPT") FSR_FIXED_DT=$DT FSR_SEED=$SEED RUST_LOG=info \
    timeout -s KILL 600 /cache/target/$PROFILE_DIR/freesynd -u /out/conf > /out/log-$NAME.txt 2>&1
rc=\$?
echo \"exit=\$rc\" >> /out/log-$NAME.txt
echo \"$NAME：結束碼 \$rc，日誌 /out/log-$NAME.txt\"
exit \$rc"
