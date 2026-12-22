#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 桌面封包的啟動驗證：Linux AppImage 與 Windows zip 各以輸入腳本走一段玩家路徑，存下畫布，
# 再與開發版（rust/docker/play.sh）同一份腳本的畫布逐像素比對。
#
# 用法：rust/packaging/verify-desktop.sh [--full] <repo 外的輸出目錄>
#
#   --full    驗內附原版資料的完整版（--with-data 建的 *-完整版-x86_64.AppImage 與 *-full-win64.zip）。容器不掛
#             原版資料，也不寫 data_dir，封包要靠自己帶的資料跑完。沒給時驗一般版，原版資料由外部提供
#
#   linux/    AppImage 在 freesynd-rs-build 內以 Xvfb 加 mesa lavapipe 執行（APPIMAGE_EXTRACT_AND_RUN=1）
#   windows/  zip 解開後在 freesynd-wine（Wine 9）內以 Xvfb 加 lavapipe 執行 zip 附的 play-wine.sh
#   dev/      rust/docker/play.sh 跑同一份腳本
#   report.txt  每張畫布對 dev/ 的 AE（不同像素數）與兩個封包的結束碼
#
# 腳本是 rust/tests/play/04-accept-mission.txt（主選單、地圖、簡報、隊伍、載入、戰場、放棄任務、結算、主選單），
# 以 FSR_SCRIPT、FSR_FIXED_DT=20、FSR_SEED=1 執行，畫布與時間無關，三邊應逐像素相同。
# 前置：rust/packaging/linux-appimage.sh、windows-zip.sh 已輸出到 <freesynd-cht 上一層>/.rs-cache/dist/。
# 輸出目錄含原版畫面，不進 repo。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
SYND_DATA=${SYND_DATA:-$(cd "$MAIN/.." && pwd)/freesynd/synd-data}
DIST=$CACHE/dist
SCRIPT=$RUST/tests/play/04-accept-mission.txt

FULL=0
if [[ "${1:-}" == --full ]]; then FULL=1; shift; fi
[[ $# -eq 1 ]] || { sed -n 4,17p "$0" >&2; exit 2; }
mkdir -p "$1"
OUT=$(cd "$1" && pwd)
case "$OUT" in "$MAIN"/*) echo "輸出目錄要在 repo 外：$OUT" >&2; exit 2 ;; esac
if [[ $FULL == 1 ]]; then
    APPIMAGE=$(ls "$DIST"/*-完整版-x86_64.AppImage | head -1)
    ZIP=$(ls "$DIST"/*-full-win64.zip | head -1)
    DATA_MOUNT=()
else
    APPIMAGE=$(ls "$DIST"/*-x86_64.AppImage | grep -v -- "-完整版-" | head -1)
    ZIP=$(ls "$DIST"/*-win64.zip | grep -v -- "-full-" | head -1)
    DATA_MOUNT=(-v "$SYND_DATA":/synd-data:ro)
fi
echo "封包：$(basename "$APPIMAGE")、$(basename "$ZIP")"
for f in "$APPIMAGE" "$ZIP" "$SCRIPT"; do test -f "$f" || { echo "找不到 $f" >&2; exit 2; }; done
test -d "$SYND_DATA" || { echo "找不到原版資料 $SYND_DATA" >&2; exit 2; }
rm -rf "${OUT:?}/linux" "$OUT/windows" "$OUT/dev"
mkdir -p "$OUT/linux" "$OUT/windows" "$OUT/dev" "$OUT/in"
cp "$APPIMAGE" "$OUT/in/app.AppImage"
cp "$ZIP" "$OUT/in/win.zip"
cp "$SCRIPT" "$OUT/in/script.txt"
DUMP_DIRS=$(grep -oE 'dump +[^ ]+' "$SCRIPT" | awk '{print $2}' | xargs -n1 dirname | sort -u | tr '\n' ' ')

USER_CONF='fullscreen = 0
play_intro = 0
test_data = 0
sound_volume = 0
music_volume = 0
language = 5
display_profile = hd-crisp'

echo "== 開發版（play.sh）"
"$RUST/docker/play.sh" --profile hd-crisp "$SCRIPT" "$OUT/dev" | tail -1

echo "== Linux AppImage"
timeout -s KILL 900 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 3g --cpus 2 --pids-limit 512 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e HOME=/tmp/home -e APPIMAGE_EXTRACT_AND_RUN=1 -e USER_CONF="$USER_CONF" -e DUMP_DIRS="$DUMP_DIRS" \
    -v "$OUT/in":/in:ro -v "$OUT/linux":/out "${DATA_MOUNT[@]}" -e FULL="$FULL" \
    freesynd-rs-build:latest bash -c '
set -u
mkdir -p "$HOME/.config/freesynd-zhtw" /tmp/run && cd /tmp/run
for d in $DUMP_DIRS; do mkdir -p "$d"; done
[ "$FULL" = 1 ] || printf "data_dir = /synd-data\n" > "$HOME/.config/freesynd-zhtw/freesynd.ini"
printf "%s\n" "$USER_CONF" > "$HOME/.config/freesynd-zhtw/user.conf"
cp /in/app.AppImage /tmp/app.AppImage && chmod +x /tmp/app.AppImage
Xvfb :77 -screen 0 1280x960x24 -nolisten tcp >/dev/null 2>&1 &
for _ in $(seq 1 50); do [ -S /tmp/.X11-unix/X77 ] && break; sleep 0.1; done
DISPLAY=:77 FSR_SCRIPT=/in/script.txt FSR_FIXED_DT=20 FSR_SEED=1 RUST_LOG=info \
    timeout -s KILL 600 /tmp/app.AppImage > /out/log.txt 2>&1
echo "exit=$?" >> /out/log.txt'
tail -1 "$OUT/linux/log.txt"

echo "== Windows zip（Wine）"
timeout -s KILL 1200 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 3g --cpus 2 --pids-limit 512 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e HOME=/tmp/home -e WINEDEBUG=-all -e USER_CONF="$USER_CONF" -e DUMP_DIRS="$DUMP_DIRS" \
    -v "$OUT/in":/in:ro -v "$OUT/windows":/out "${DATA_MOUNT[@]}" -e FULL="$FULL" \
    freesynd-wine:latest bash -c '
set -u
mkdir -p "$HOME" /tmp/w && cd /tmp/w
for d in $DUMP_DIRS; do mkdir -p "$d"; done
python3 -c "import zipfile; zipfile.ZipFile(\"/in/win.zip\").extractall(\".\")" 2>/dev/null || unzip -q /in/win.zip
TOP=$(ls -d */ | head -1)
cd "$TOP"
[ "$FULL" = 1 ] || { rm -rf synd-data && ln -s /synd-data synd-data; }
printf "%s\n" "$USER_CONF" | sed "s/\$/\r/" > user.conf
Xvfb :78 -screen 0 1280x960x24 -nolisten tcp >/dev/null 2>&1 &
for _ in $(seq 1 50); do [ -S /tmp/.X11-unix/X78 ] && break; sleep 0.1; done
export DISPLAY=:78 FSR_SCRIPT=/in/script.txt FSR_FIXED_DT=20 FSR_SEED=1 RUST_LOG=info
wineboot -i >/dev/null 2>&1 || true
timeout -s KILL 900 bash ./play-wine.sh > /out/log.txt 2>&1
echo "exit=$?" >> /out/log.txt'
tail -1 "$OUT/windows/log.txt"

echo "== 比對"
timeout 600 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 64 \
    --log-opt max-size=10m --log-opt max-file=3 -e HOME=/tmp -v "$OUT":/w freesynd-build:latest bash -c '
cd /w
{
echo "# 結束碼"
echo "linux $(tail -1 linux/log.txt)"
echo "windows $(tail -1 windows/log.txt)"
echo "# 畫布：名稱、AppImage 對開發版的 AE、Windows 對開發版的 AE"
for d in $(cd dev && find . -name "*.png" | sort); do
    n=${d#./}
    l=$(compare -metric AE "dev/$n" "linux/$n" null: 2>&1 || true); [ -f "linux/$n" ] || l=缺圖
    w=$(compare -metric AE "dev/$n" "windows/$n" null: 2>&1 || true); [ -f "windows/$n" ] || w=缺圖
    echo "$n $l $w"
done
} > report.txt
cat report.txt'
