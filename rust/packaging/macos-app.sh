#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 極道梟雄 Rust remake 的 macOS .app（universal：x86_64 + arm64），在 Linux 以 osxcross 交叉編譯。
#
# 用法：rust/packaging/macos-app.sh [--with-data <原版資料目錄>] [--name <名稱>]
#
# 流程：
#   1. 映像 freesynd-rs-macos（rust/docker/Dockerfile.macos；不存在時先建）內，兩個架構各編一次，lipo 合併。
#      RUSTUP_TOOLCHAIN 蓋過 rust-toolchain.toml，避免 rustup 想補裝映像內沒有的 clippy、rustfmt。
#   2. 靜態驗收：雙架構、arm64 有 LC_CODE_SIGNATURE（ld64 自動加 ad-hoc 簽章）、最低系統版本、只連系統框架。
#   3. 組 .app：Contents/MacOS/freesynd、Contents/Resources/ 放 FreeSynd 自有資料，原版資料放 Contents/Resources/data/。
#   4. 打成 tar.gz（保留執行權限），附「啟用.command」讓玩家在 Mac 上清除隔離屬性並重新 ad-hoc 簽整個封包。
#
# Linux 上執行不了 macOS 執行檔：靜態驗收全過只代表結構正確，功能要在 Mac 上確認。
# --with-data：把玩家自有的原版資料放進封包，只供個人使用，不得散布。
# 設定與存檔在 ~/.freesynd/（與 C++ 版相同）。語言預設跟系統偏好語言（fs-platform 的 language_from_locales：
# 日文進日文，中文依文字與地區進繁體或簡體中文，認不得的語言進英文），~/.freesynd/user.conf 的 language 可改。
#
# 輸出：<freesynd-cht 上一層>/.rs-cache/dist/<名稱>-mac-universal.tar.gz
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
ROOT=$(cd "$RUST/.." && pwd)
MAIN=$(dirname "$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
IMAGE=freesynd-rs-macos:latest
NAME="極道梟雄-rust"
WITH_DATA=""
MIN_MACOS=11.0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --with-data) WITH_DATA=$(cd "$2" && pwd); shift 2 ;;
        --name) NAME=$2; shift 2 ;;
        *) echo "未知參數：$1" >&2; exit 2 ;;
    esac
done

if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    timeout 1800 docker build -t "$IMAGE" -f "$RUST/docker/Dockerfile.macos" "$RUST/docker"
fi

OUT="$CACHE/dist"
STAGE="$CACHE/mac-stage"
mkdir -p "$OUT" "$CACHE/cargo" "$CACHE/target-mac" "$CACHE/home"
rm -rf "$STAGE" && mkdir -p "$STAGE"

DATA_MOUNT=()
if [[ -n "$WITH_DATA" ]]; then
    test -d "$WITH_DATA" || { echo "原版資料目錄不存在：$WITH_DATA" >&2; exit 2; }
    DATA_MOUNT=(-v "$WITH_DATA":/synddata:ro)
fi

timeout -s KILL 3600 docker run --rm --network none \
    -u "$(id -u):$(id -g)" --memory 10g --cpus "${FSR_CPUS:-4}" --pids-limit 2048 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e HOME=/cache/home -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/cache/target -e CARGO_NET_OFFLINE=true \
    -e RUSTUP_TOOLCHAIN=1.100.1 \
    -e NAME="$NAME" -e MIN_MACOS="$MIN_MACOS" -e WITH_DATA="${WITH_DATA:+1}" \
    -v "$ROOT":/src:ro \
    -v "$CACHE/cargo":/cache/cargo -v "$CACHE/target-mac":/cache/target -v "$CACHE/home":/cache/home \
    -v "$STAGE":/stage -v "$OUT":/out \
    "${DATA_MOUNT[@]}" \
    -w /src/rust "$IMAGE" bash -euo pipefail -c '
eval "$(osxcross-conf)"
export SDKROOT="$OSXCROSS_SDK" MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"
echo "== osxcross：$OSXCROSS_TARGET，SDK $OSXCROSS_SDK"
for arch in x86_64 aarch64; do
    tool=$([ $arch = aarch64 ] && echo arm64 || echo x86_64)-apple-$OSXCROSS_TARGET
    triple=$arch-apple-darwin
    up=$(echo "$triple" | tr "a-z-" "A-Z_")
    low=$(echo "$triple" | tr "-" "_")
    env "CARGO_TARGET_${up}_LINKER=$tool-clang" "CC_${low}=$tool-clang" "CXX_${low}=$tool-clang++" "AR_${low}=$tool-ar" \
        cargo build --release --locked --target "$triple" -p freesynd
done
T=x86_64-apple-$OSXCROSS_TARGET
BIN=/stage/freesynd
$T-lipo -create /cache/target/x86_64-apple-darwin/release/freesynd /cache/target/aarch64-apple-darwin/release/freesynd -output $BIN

# 靜態驗收
echo "== $($T-lipo -info $BIN)"
fail=0
for a in arm64 x86_64; do
    $T-lipo -thin $a $BIN -output /stage/thin-$a
    minos=$($T-otool -l /stage/thin-$a | awk "/LC_BUILD_VERSION/{f=1} f&&/minos/{print \$2; exit}")
    sig=$($T-otool -l /stage/thin-$a | grep -c LC_CODE_SIGNATURE || true)
    extra=$($T-otool -L /stage/thin-$a | tail -n +2 | awk "{print \$1}" | grep -vE "^(/usr/lib/|/System/Library/)" || true)
    echo "== $a：minos $minos，LC_CODE_SIGNATURE $sig，非系統函式庫：${extra:-無}"
    [ -n "$extra" ] && fail=1
    [ $a = arm64 ] && [ "$sig" = 0 ] && fail=1
    rm -f /stage/thin-$a
done
[ $fail = 0 ] || { echo "靜態驗收失敗" >&2; exit 1; }

# 組 .app
APP="/stage/$NAME.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/data"
mv $BIN "$APP/Contents/MacOS/freesynd"
cp -r /src/rust/assets/. "$APP/Contents/Resources/"
# 日文與簡中的任務簡報譯文是玩家自備、只供個人使用的內容，沒給 --with-data 的包不收
if [ -z "$WITH_DATA" ]; then rm -rf "$APP/Contents/Resources/lang/"{japanese,chinese-cn}; fi
if [ -n "$WITH_DATA" ]; then cp -rL /synddata/. "$APP/Contents/Resources/data/"; fi
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh_TW</string>
  <key>CFBundleExecutable</key><string>freesynd</string>
  <key>CFBundleIdentifier</key><string>io.github.wicanr2.freesynd-cht.rust</string>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
cat > "/stage/啟用.command" <<"CMD"
#!/bin/bash
# 第一次使用前執行一次：清除下載隔離屬性，並以 ad-hoc 簽章重新簽整個封包。
# 放進原版資料等於改動封包內容，改完也要再執行一次，否則 Apple Silicon 會拒絕啟動。
cd "$(dirname "$0")"
for app in *.app; do
    xattr -cr "$app"
    codesign --force --deep -s - "$app" && echo "已啟用：$app"
done
CMD
chmod +x "/stage/啟用.command" "$APP/Contents/MacOS/freesynd"
cd /stage && tar -czf "/out/$NAME-mac-universal.tar.gz" "$NAME.app" "啟用.command"
ls -la "/out/$NAME-mac-universal.tar.gz"
'
rm -rf "$STAGE"
