#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 極道梟雄 Rust remake 的 Linux AppImage（x86_64）。
#
# 用法：rust/packaging/linux-appimage.sh [--with-data <原版資料目錄>] [--name <名稱>]
#
# 流程：
#   1. 在 freesynd-rs-build（Debian bookworm）建 release 執行檔。執行檔只需要 GLIBC_2.34 與 libasound，
#      Vulkan、EGL、X11、Wayland 都在執行時 dlopen，用主機的驅動。
#   2. 在 freesynd-dist（Ubuntu 22.04，含 appimagetool）組 AppDir 並封裝，--network none。
#
# --with-data：把玩家自有的原版資料封進 AppImage，只供個人使用，不得散布。
# 沒給時，第一次執行會在 ~/.config/freesynd-zhtw/freesynd.ini 寫範本，玩家填 data_dir 後再啟動。
# 設定與存檔都在 ~/.config/freesynd-zhtw/，與 C++ 版共用同一個資料夾與存檔格式。
#
# 輸出：<freesynd-cht 上一層>/.rs-cache/dist/<名稱>-x86_64.AppImage
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
ROOT=$(cd "$RUST/.." && pwd)
MAIN=$(dirname "$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
NAME="極道梟雄-rust"
WITH_DATA=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --with-data) WITH_DATA=$(cd "$2" && pwd); shift 2 ;;
        --name) NAME=$2; shift 2 ;;
        *) echo "未知參數：$1" >&2; exit 2 ;;
    esac
done

"$RUST/docker/cargo.sh" --tgt main build --release -p freesynd
BIN="$CACHE/target-main/release/freesynd"
test -f "$BIN" || { echo "找不到 $BIN" >&2; exit 1; }

OUT="$CACHE/dist"
STAGE="$CACHE/appdir-stage"
# AppImage type2 runtime。容器不開網路，appimagetool 不能自己下載，事先放在 $CACHE/appimage/。
# 取得方式：從既有的 AppImage 擷取（`<AppImage> --appimage-offset` 之前的位元組），或開網路從
# github.com/AppImage/type2-runtime 下載一次。
RUNTIME="$CACHE/appimage/runtime-x86_64"
test -f "$RUNTIME" || { echo "找不到 AppImage runtime：$RUNTIME" >&2; exit 1; }
mkdir -p "$OUT"
rm -rf "$STAGE" && mkdir -p "$STAGE"

DATA_MOUNT=()
if [[ -n "$WITH_DATA" ]]; then
    test -d "$WITH_DATA" || { echo "原版資料目錄不存在：$WITH_DATA" >&2; exit 2; }
    DATA_MOUNT=(-v "$WITH_DATA":/synddata:ro)
fi

timeout -s KILL 900 docker run --rm --network none \
    -u "$(id -u):$(id -g)" --memory 2g --cpus 2 --pids-limit 256 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e NAME="$NAME" -e WITH_DATA="${WITH_DATA:+1}" \
    -e APPIMAGE_EXTRACT_AND_RUN=1 -e ARCH=x86_64 -e HOME=/stage \
    -v "$BIN":/in/freesynd:ro \
    -v "$RUNTIME":/in/runtime:ro \
    -v "$RUST/assets":/in/assets:ro \
    -v "$STAGE":/stage \
    -v "$OUT":/out \
    "${DATA_MOUNT[@]}" \
    freesynd-dist:latest bash -euo pipefail -c '
APP=/stage/AppDir
mkdir -p "$APP/usr/bin" "$APP/usr/share/freesynd"
cp /in/freesynd "$APP/usr/bin/freesynd"
cp -r /in/assets "$APP/usr/share/freesynd/data"
# 日文與簡中的任務簡報譯文是玩家自備、只供個人使用的內容，沒給 --with-data 的包不收
if [ -z "$WITH_DATA" ]; then rm -rf "$APP/usr/share/freesynd/data/lang/"{japanese,chinese-cn}; fi
if [ -n "$WITH_DATA" ]; then cp -rL /synddata "$APP/synd-data"; fi
echo "== 執行檔需要的最高 glibc：$(objdump -T "$APP/usr/bin/freesynd" | grep -oE "GLIBC_[0-9.]+" | sort -uV | tail -1)"

cat > "$APP/AppRun" <<"AR"
#!/bin/bash
HERE="$(dirname "$(readlink -f "$0")")"
CFG="${XDG_CONFIG_HOME:-$HOME/.config}/freesynd-zhtw"
mkdir -p "$CFG"
if [ -d "$HERE/synd-data" ]; then
    DATA="$HERE/synd-data"
elif [ -f "$CFG/freesynd.ini" ] && grep -q "^data_dir" "$CFG/freesynd.ini"; then
    DATA=$(sed -n "s/^data_dir *= *//p" "$CFG/freesynd.ini" | tail -1)
else
    DATA="$CFG/synd-data"
fi
cat > "$CFG/freesynd.ini" <<EOF
freesynd_data_dir = $HERE/usr/share/freesynd/data
data_dir = $DATA
time_for_click = 80
EOF
[ -f "$CFG/user.conf" ] || cat > "$CFG/user.conf" <<EOF
fullscreen = 0
play_intro = 1
test_data = 0
sound_volume = 100
scale_factor = 0
language = 5
display_profile = hd-crisp
EOF
if [ ! -d "$DATA" ]; then
    echo "找不到原版遊戲資料：$DATA" >&2
    echo "把 Syndicate 原版的資料檔（HSPR-0.DAT 等）放到該目錄，或編輯 $CFG/freesynd.ini 的 data_dir。" >&2
    exit 1
fi
exec "$HERE/usr/bin/freesynd" -i "$CFG" -u "$CFG" "$@"
AR
chmod +x "$APP/AppRun"

cat > "$APP/freesynd.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$NAME
Exec=AppRun
Icon=freesynd
Categories=Game;
Terminal=false
EOF
python3 - "$APP/freesynd.png" <<"PY"
import sys
from PIL import Image, ImageDraw
im = Image.new("RGBA", (256, 256), (10, 30, 12, 255)); d = ImageDraw.Draw(im)
d.ellipse((48, 60, 208, 200), fill=(40, 180, 60, 255))
d.ellipse((86, 96, 116, 126), fill=(10, 30, 12, 255)); d.ellipse((140, 96, 170, 126), fill=(10, 30, 12, 255))
im.save(sys.argv[1])
PY
cd /stage && appimagetool --no-appstream --runtime-file /in/runtime "$APP" "/out/${NAME}-x86_64.AppImage" >/dev/null
ls -la "/out/${NAME}-x86_64.AppImage"
'
rm -rf "$STAGE"
