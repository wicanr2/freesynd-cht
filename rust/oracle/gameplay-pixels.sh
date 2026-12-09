#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 戰場畫面與 C++ 參考版逐像素對照。同一份輸入腳本，兩邊都以每幀 20 毫秒的虛擬時鐘、種子 1 執行，比對每個 dump 的畫布。
#
# 用法：rust/oracle/gameplay-pixels.sh <腳本> <輸出目錄>
#
#   腳本    rust/tests/play/ 的格式。C++ 端支援 move、down、up、click、key、keydown、keyup、mods、quit、dump、exit，
#           其餘指令略過並記在 cpp/cpp-game.log。
#   輸出    放在 repo 外（畫面含原版素材）：rs/（Rust 的 dump 與日誌）、cpp/（C++ 的 dump，PPM 轉成 PNG）、
#           diff/（compare 的差異圖）、report.txt（每張 dump 的 AE，0 表示逐像素相同）。
#
# 先決條件：rust/oracle/build-cpp.sh --game 建出 $ORACLE_CACHE/build/game/freesynd，補丁含
# cpp/patches/0004-oracle-script-driver.patch（FSR_SCRIPT 腳本驅動、虛擬時鐘、dump 讀回遊戲貼圖）。
#
# 環境變數：
#   ORACLE_CACHE  C++ 建置根目錄，預設 <syndicates>/.rs-cache/cpp-oracle-hd480（ORACLE_COMMIT=3370af7，hd/640x480 分支）
#   SYND_DATA     原版資料，預設 <syndicates>/freesynd/synd-data
#   BUILD_IMAGE   跑 C++ 與比對的映像，預設 freesynd-build:latest
#
# 畫面設定：Rust 用 play.sh --profile hd-crisp，C++ 用 hd/640x480 分支，畫布都是 640 × 480。rust/tests/play/ 的座標是這個
# 版面；classic（640 × 400）的選單座標不同，不走這支腳本（classic 選單由 menu-pixels.sh 對照）。
#
# 時間與種子：Rust 端 play.sh 的 FSR_FIXED_DT=20、FSR_SEED=1；C++ 端 FSR_FIXED_DT=20、FSR_ORACLE_RAND_SEED=1、
# FSR_ORACLE_MT_SEED=1。兩邊的音效都關（Rust 容器沒有音訊裝置，C++ 加 -n）。hd-smooth 的 C++ 分支（hd/1024x768）只差
# 視窗大小與縮放濾鏡，不另外對照。
# 兩邊都把游標畫進畫布（C++ 畫進遊戲貼圖），不遮罩。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle-hd480}
SYND_DATA=${SYND_DATA:-$SYNDICATES/freesynd/synd-data}
IMAGE=${BUILD_IMAGE:-freesynd-build:latest}

[[ $# -eq 2 ]] || { sed -n 4,26p "$0" >&2; exit 2; }
SCRIPT=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
mkdir -p "$2"
OUT=$(cd "$2" && pwd)
BIN=$CACHE/build/game/freesynd
test -f "$SCRIPT" || { echo "找不到腳本：$SCRIPT" >&2; exit 2; }
test -x "$BIN" || { echo "找不到 $BIN（先跑 build-cpp.sh --game）" >&2; exit 2; }
for d in "$CACHE/build" "$CACHE/src/data" "$SYND_DATA"; do test -d "$d" || { echo "找不到目錄 $d" >&2; exit 2; }; done
case "$OUT" in "$MAIN"/*) echo "輸出目錄要在 repo 外（畫面含原版素材）：$OUT" >&2; exit 2 ;; esac
rm -rf "$OUT/rs" "$OUT/cpp" "$OUT/diff"
mkdir -p "$OUT/rs" "$OUT/cpp" "$OUT/diff"
NAME=$(basename "$SCRIPT")

echo "== Rust（hd-crisp）"
"$RUST/docker/play.sh" --profile hd-crisp "$SCRIPT" "$OUT/rs" | tail -1

echo "== C++ 參考版"
timeout 900 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 2g --cpus 2 --pids-limit 256 \
    --log-opt max-size=10m --log-opt max-file=3 -e HOME=/tmp -e NAME="$NAME" \
    -v "$CACHE/build":/cpp:ro -v "$CACHE/src/data":/fsdata:ro -v "$SYND_DATA":/synddata:ro \
    -v "$(dirname "$SCRIPT")":/script:ro -v "$OUT/cpp":/out \
    "$IMAGE" bash -c '
set -uo pipefail
mkdir -p /tmp/conf /tmp/saves
grep -oE "dump +[^ ]+" "/script/$NAME" | awk "{print \$2}" | xargs -r -n1 dirname | sort -u | xargs -r mkdir -p
cat > /tmp/conf/freesynd.ini <<EOF
freesynd_data_dir = /fsdata
data_dir = /synddata
EOF
cat > /tmp/conf/user.conf <<EOF
fullscreen = 0
play_intro = 0
test_data = 0
language = 5
save_data_dir = /tmp/saves
ai_smart = 1
EOF
Xvfb :99 -screen 0 1600x1000x24 -nolisten tcp 2>/dev/null & XVFB=$!
trap "kill $XVFB 2>/dev/null" EXIT
export DISPLAY=:99
sleep 1
cd /out
SDL_AUDIODRIVER=dummy FSR_ORACLE_RAND_SEED=1 FSR_ORACLE_MT_SEED=1 FSR_SCRIPT="/script/$NAME" FSR_FIXED_DT=20 \
    timeout -s KILL 600 /cpp/game/freesynd -i /tmp/conf -u /tmp/conf -n > /out/cpp-game.log 2>&1
rc=$?
echo "exit=$rc" >> /out/cpp-game.log
echo "C++：結束碼 $rc，日誌 cpp/cpp-game.log"
'

echo "== 比對"
timeout 600 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 64 \
    --log-opt max-size=10m --log-opt max-file=3 -e HOME=/tmp -e NAME="$NAME" \
    -v "$OUT":/w -v "$(dirname "$SCRIPT")":/script:ro "$IMAGE" bash -c '
set -uo pipefail
cd /w
{
echo "# 腳本 $NAME：dump 路徑、AE（不同的像素數，0 表示相同）"
grep -oE "dump +[^ ]+" "/script/$NAME" | awk "{print \$2}" | sed "s#^/out/##" | while read -r p; do
    r=rs/$p
    c=cpp/$p
    if [ -f "$c.ppm" ]; then convert "$c.ppm" "$c" && rm -f "$c.ppm"; fi
    if [ ! -f "$r" ]; then echo "$p Rust 缺圖"; continue; fi
    if [ ! -f "$c" ]; then echo "$p C++ 缺圖"; continue; fi
    mkdir -p "diff/$(dirname "$p")"
    ae=$(compare -metric AE "$r" "$c" "diff/$p" 2>&1 >/dev/null || true)
    echo "$p $ae"
done
} > report.txt
cat report.txt
'

# 每張 dump 的 AE 都是 0 才以 0 結束
awk 'NR > 1 && $NF != "0" { bad = 1 } END { exit bad }' "$OUT/report.txt"
