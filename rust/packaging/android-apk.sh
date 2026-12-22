#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 極道梟雄 Rust remake 的 Android APK（arm64-v8a、x86_64，debug 簽章）。
#
# 用法：rust/packaging/android-apk.sh [--net] [--with-data <原版資料目錄>] [--name <名稱>]
#
#   --net        開網路。第一次執行要下載 Gradle 相依（AGP、AndroidX、GameActivity），快取在 .rs-cache/gradle；
#                之後不加，以 --network none 加 Gradle --offline 建置。
#   --with-data  把玩家自有的原版資料放進 APK 的 assets/synd-data/，只供個人使用，不得散布。建置時依
#                ref/original_data.crc 檢核（android-bundle-data.py），第一次啟動由 ImportActivity 直接安裝，
#                不經匯入畫面。沒給時 APK 不含原版資料，玩家在匯入畫面選資料夾或 zip。
#
# 前置：映像 freesynd-rs-android:latest（rust/docker/Dockerfile.android）。
#
# 流程（全部在容器內）：
#   1. cargo 以 release 編 libfreesynd.so，目標 aarch64-linux-android、x86_64-linux-android，
#      連結器用 NDK 的 <triple>26-clang（minSdk 26），android-activity 的 C++ 膠合層也用同一組 clang。
#   2. 在建置目錄（預設 .rs-cache/android-build/）產生 jniLibs/<abi>/libfreesynd.so 與 assets/（rust/assets 加上
#      fsr-assets.list、fsr-assets.stamp），把 Gradle 專案複製到同一處建置，不在原始碼目錄留下 build/。
#   3. gradle :app:assembleDebug，-PfsJniLibs、-PfsAssets 指向第 2 步的目錄。
#   4. 靜態檢查，任何一項不過就失敗：apksigner 簽章、aapt2 badging（套件、minSdk、targetSdk、啟動 Activity）、
#      Java 字串的英文、b+zh+Hans、b+zh+Hant、ja 四組語系（各語系的鍵與英文相同）、兩個 ABI 的 .so 都在、
#      原版資料檔名（沒給 --with-data 時一個都不能有，給了時只能在 assets/synd-data/ 且數量等於 CRC 清單）、
#      .so 的 NEEDED 只有系統程式庫、LOAD 區段 16 KB 對齊、
#      zipalign 16 KB 頁面對齊、JNI 進入點有匯出。
#
# 輸出：$FSR_DIST_DIR/<名稱>-android.apk，檢查紀錄在同目錄 <名稱>-android-checks.txt。
#
# 環境變數：
#   FSR_CACHE           快取根目錄，預設 <freesynd-cht 上一層>/.rs-cache
#   FSR_ANDROID_TARGET  cargo target 目錄，預設 $FSR_CACHE/target-android
#   FSR_ANDROID_WORK    建置目錄（jniLibs、assets、Gradle 專案的副本），預設 $FSR_CACHE/android-build
#   FSR_DIST_DIR        輸出目錄，預設 $FSR_CACHE/dist（正式交付目錄；試建置時指到別處，不覆蓋交付檔）
#   FSR_CPUS / FSR_MEM / FSR_TIMEOUT  資源與時間上限，預設 4 / 12g / 3600 秒
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
ROOT=$(cd "$RUST/.." && pwd)
MAIN=$(dirname "$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
NAME="極道梟雄-rust"
NET=none
WITH_DATA=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --net) NET=bridge; shift ;;
        --with-data) WITH_DATA=$(cd "$2" && pwd); shift 2 ;;
        --name) NAME=$2; shift 2 ;;
        *) echo "未知參數：$1" >&2; exit 2 ;;
    esac
done

TARGET_DIR=${FSR_ANDROID_TARGET:-$CACHE/target-android}
WORK_DIR=${FSR_ANDROID_WORK:-$CACHE/android-build}
DIST_DIR=${FSR_DIST_DIR:-$CACHE/dist}
mkdir -p "$CACHE/cargo" "$CACHE/home" "$CACHE/gradle" "$CACHE/android-user" "$WORK_DIR" "$DIST_DIR" "$TARGET_DIR"
for d in "$ROOT" "$CACHE/cargo" "$CACHE/home" "$CACHE/gradle" "$CACHE/android-user" "$WORK_DIR" "$DIST_DIR" \
    "$TARGET_DIR"; do
    test -d "$d" || { echo "掛載來源不是目錄：$d" >&2; exit 2; }
done
DATA_MOUNT=()
if [[ -n "$WITH_DATA" ]]; then
    test -d "$WITH_DATA" || { echo "原版資料目錄不存在：$WITH_DATA" >&2; exit 2; }
    DATA_MOUNT=(-v "$WITH_DATA":/synddata:ro)
fi

# versionCode 用 commit 數，versionName 用 workspace 版本加短 SHA
VERSION_CODE=$(git -C "$ROOT" rev-list --count HEAD)
VERSION_NAME="$(sed -n 's/^version = "\(.*\)"/\1/p' "$RUST/Cargo.toml" | head -1)-$(git -C "$ROOT" rev-parse --short HEAD)"

exec timeout -s KILL "${FSR_TIMEOUT:-3600}" docker run --rm \
    --network "$NET" \
    -u "$(id -u):$(id -g)" \
    --memory "${FSR_MEM:-12g}" --cpus "${FSR_CPUS:-4}" --pids-limit 4096 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e HOME=/cache/home -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/cache/target \
    -e GRADLE_USER_HOME=/cache/gradle -e ANDROID_USER_HOME=/cache/android-user \
    -e NAME="$NAME" -e NET="$NET" -e VERSION_CODE="$VERSION_CODE" -e VERSION_NAME="$VERSION_NAME" \
    -e WITH_DATA="${WITH_DATA:+1}" "${DATA_MOUNT[@]}" \
    -v "$ROOT":/src:ro \
    -v "$CACHE/cargo":/cache/cargo \
    -v "$TARGET_DIR":/cache/target \
    -v "$CACHE/home":/cache/home \
    -v "$CACHE/gradle":/cache/gradle \
    -v "$CACHE/android-user":/cache/android-user \
    -v "$WORK_DIR":/work \
    -v "$DIST_DIR":/out \
    -w /src/rust \
    freesynd-rs-android:latest bash -euo pipefail -c '
OFFLINE=(); GOFF=()
if [ "$NET" = none ]; then OFFLINE=(--offline); GOFF=(--offline); fi
NDK_BIN=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin

echo "== 1. cargo build --release（aarch64、x86_64）"
TRIPLES="aarch64-linux-android x86_64-linux-android"
for T in $TRIPLES; do
    U=$(echo "$T" | tr "a-z-" "A-Z_"); L=$(echo "$T" | tr "-" "_")
    export "CARGO_TARGET_${U}_LINKER=$NDK_BIN/${T}26-clang"
    # NDK r28 起預設 16 KB 對齊，這裡再明確指定一次
    export "CARGO_TARGET_${U}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
    export "CC_${L}=$NDK_BIN/${T}26-clang" "CXX_${L}=$NDK_BIN/${T}26-clang++" "AR_${L}=$NDK_BIN/llvm-ar"
done
cargo build --release --locked "${OFFLINE[@]}" -p freesynd-android \
    --target aarch64-linux-android --target x86_64-linux-android

echo "== 2. 產生 jniLibs 與 assets"
rm -rf /work/jniLibs /work/assets /work/project
mkdir -p /work/jniLibs/arm64-v8a /work/jniLibs/x86_64
cp /cache/target/aarch64-linux-android/release/libfreesynd.so /work/jniLibs/arm64-v8a/
cp /cache/target/x86_64-linux-android/release/libfreesynd.so /work/jniLibs/x86_64/
cp -r /src/rust/assets /work/assets
# 日文與簡中的任務簡報譯文是玩家自備、只供個人使用的內容，沒給 --with-data 的包不收
if [ "$WITH_DATA" != 1 ]; then rm -rf /work/assets/lang/{japanese,chinese-cn}; fi
if [ "$WITH_DATA" = 1 ]; then python3 /src/rust/packaging/android-bundle-data.py /synddata /work/assets; fi
(cd /work/assets && find . -type f ! -name "fsr-assets.*" | sed "s|^\./||" | LC_ALL=C sort > fsr-assets.list)
(cd /work/assets && xargs -d "\n" sha256sum < fsr-assets.list | sha256sum | cut -c1-16 > fsr-assets.stamp)
echo "APK 資料 $(wc -l < /work/assets/fsr-assets.list) 個檔，戳記 $(cat /work/assets/fsr-assets.stamp)"
cp -r /src/rust/apps/freesynd-android/android /work/project
# Java 字串的語系資料夾只有這三組，鍵都與 values/ 相同（app_name 不翻譯，只在 values/）。
# 中文一律標文字（b+zh+Hans、b+zh+Hant），理由見 values-b+zh+Hans/strings.xml 開頭
RES=/work/project/app/src/main/res
LOCALES="values-b+zh+Hans values-b+zh+Hant values-ja"
FOUND=$(ls -d "$RES"/values-* | sed "s|.*/||" | LC_ALL=C sort | tr "\n" " ")
[ "$FOUND" = "$LOCALES " ] || { echo "失敗：res/ 的語系資料夾是 $FOUND，應為 $LOCALES" >&2; exit 1; }
keys() { grep -o "<string name=\"[a-z_]*\"" "$1" | grep -v "\"app_name\"" | LC_ALL=C sort; }
keys "$RES/values/strings.xml" > /work/strings-keys.txt
for v in $LOCALES; do
    keys "$RES/$v/strings.xml" | cmp -s - /work/strings-keys.txt \
        || { echo "失敗：$v/strings.xml 的鍵與 values/ 不同" >&2; exit 1; }
done

echo "== 3. gradle :app:assembleDebug（${NET}）"
cd /work/project
gradle --no-daemon --console=plain -q "${GOFF[@]}" \
    -PfsJniLibs=/work/jniLibs -PfsAssets=/work/assets \
    -PfsVersionCode="$VERSION_CODE" -PfsVersionName="$VERSION_NAME" \
    :app:assembleDebug
APK=/work/project/app/build/outputs/apk/debug/app-debug.apk
test -f "$APK"

echo "== 4. 靜態檢查"
LOG=/work/checks.txt
: > "$LOG"
fail() { echo "失敗：$*" | tee -a "$LOG" >&2; exit 1; }
ok() { echo "通過：$*" | tee -a "$LOG"; }

apksigner verify --print-certs "$APK" > /work/apksigner.txt 2>&1 || { cat /work/apksigner.txt; fail "apksigner verify"; }
ok "apksigner verify（$(grep -m1 "Signer #1 certificate DN" /work/apksigner.txt)）"

aapt2 dump badging "$APK" > /work/badging.txt
grep -E "^(package|minSdkVersion|sdkVersion|targetSdkVersion|launchable-activity|native-code)" /work/badging.txt | tee -a "$LOG"
grep -q "^package: name=.io.github.wicanr2.freesyndcht." /work/badging.txt || fail "套件名稱"
grep -qE "^(minSdkVersion|sdkVersion):.26.$" /work/badging.txt || fail "minSdk 26"
grep -q "^targetSdkVersion:.36.$" /work/badging.txt || fail "targetSdk 36"
grep -q "^launchable-activity: name=.io.github.wicanr2.freesyndcht.ImportActivity." /work/badging.txt || fail "啟動 Activity"
ok "aapt2 badging"

aapt2 dump resources "$APK" > /work/resources.txt
awk "/ string\\/import_title\$/{f=1; next} / resource |^ *type /{f=0} f" /work/resources.txt > /work/import_title.txt
for cfg in "()" "(b+zh+Hans)" "(b+zh+Hant)" "(ja)"; do
    grep -qF "      $cfg " /work/import_title.txt || fail "string/import_title 缺少 $cfg 語系"
done
[ "$(wc -l < /work/import_title.txt)" -eq 4 ] || fail "string/import_title 不是四組語系：$(cat /work/import_title.txt)"
ok "Java 字串有預設（英文）、b+zh+Hans、b+zh+Hant、ja 四組，三個語系的鍵與英文相同"

unzip -Z1 "$APK" > /work/entries.txt
for so in lib/arm64-v8a/libfreesynd.so lib/x86_64/libfreesynd.so; do
    grep -qx "$so" /work/entries.txt || fail "缺少 $so"
done
ok "兩個 ABI 的 libfreesynd.so 都在"

awk "NF && \$1 !~ /^[#;]/{print tolower(\$1)}" /src/rust/assets/ref/original_data.crc | LC_ALL=C sort -u > /work/orig-names.txt
sed "s|.*/||" /work/entries.txt | tr "A-Z" "a-z" | LC_ALL=C sort -u > /work/apk-names.txt
if [ "$WITH_DATA" = 1 ]; then
    # 完整版：原版資料只能出現在 assets/synd-data/，數量等於 CRC 清單，且附檢核標記
    OUTSIDE=$(grep -v "^assets/synd-data/" /work/entries.txt | sed "s|.*/||" | tr "A-Z" "a-z" | LC_ALL=C sort -u \
        | LC_ALL=C comm -12 /work/orig-names.txt - || true)
    [ -z "$OUTSIDE" ] || fail "assets/synd-data/ 以外有原版資料檔名：$OUTSIDE"
    N_DATA=$(grep -c "^assets/synd-data/" /work/entries.txt || true)
    N_CRC=$(wc -l < /work/orig-names.txt)
    grep -qx "assets/synd-data/fsr-verified" /work/entries.txt || fail "缺少 assets/synd-data/fsr-verified"
    [ "$N_DATA" -eq $((N_CRC + 1)) ] || fail "assets/synd-data/ 有 $N_DATA 個項目，應為 CRC 清單 $N_CRC 個加標記檔"
    ok "完整版：內附原版資料 $N_CRC 個檔與檢核標記，只在 assets/synd-data/（個人使用，不得散布）"
else
    LEAK=$(LC_ALL=C comm -12 /work/orig-names.txt /work/apk-names.txt)
    [ -z "$LEAK" ] || fail "APK 內有原版資料檔名：$LEAK"
    ok "APK 內沒有原版資料檔名（比對 $(wc -l < /work/orig-names.txt) 個名稱，APK $(wc -l < /work/entries.txt) 個項目）"
fi

ALLOWED="libandroid.so liblog.so libc.so libm.so libdl.so libaaudio.so libEGL.so libGLESv2.so libGLESv3.so libvulkan.so libnativewindow.so libOpenSLES.so libmediandk.so"
for abi in arm64-v8a x86_64; do
    SO=/work/so-$abi.so
    unzip -p "$APK" "lib/$abi/libfreesynd.so" > "$SO"
    NEEDED=$($NDK_BIN/llvm-readelf -d "$SO" | sed -n "s/.*(NEEDED).*\[\(.*\)\]/\1/p" | tr "\n" " ")
    for n in $NEEDED; do
        case " $ALLOWED " in *" $n "*) ;; *) fail "$abi 的 NEEDED 有非系統程式庫 $n" ;; esac
    done
    ok "$abi NEEDED：$NEEDED"
    ALIGNS=$($NDK_BIN/llvm-readelf -lW "$SO" | awk "\$1==\"LOAD\"{print \$NF}" | sort -u | tr "\n" " ")
    for a in $ALIGNS; do
        [ $((a)) -ge 16384 ] || fail "$abi 的 LOAD 對齊 $a 小於 0x4000"
    done
    ok "$abi LOAD 對齊：$ALIGNS"
    SYMS=$($NDK_BIN/llvm-nm -D --defined-only "$SO")
    for s in Java_com_google_androidgamesdk_GameActivity_initializeNativeCode \
             Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnTextPromptResult \
             Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnInsets \
             Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnBackPressed \
             Java_io_github_wicanr2_freesyndcht_MainActivity_nativeOnDestroy; do
        grep -q " T $s\$" <<< "$SYMS" || fail "$abi 沒有匯出 $s"
    done
    ok "$abi JNI 進入點已匯出，.so 大小 $(stat -c %s "$SO") 位元組"
done

zipalign -c -P 16 4 "$APK" || fail "zipalign 16 KB 頁面對齊"
ok "zipalign -c -P 16 4"

cp "$APK" "/out/$NAME-android.apk"
cp "$LOG" "/out/$NAME-android-checks.txt"
echo "== 完成：/out/$NAME-android.apk（$(stat -c %s "$APK") 位元組）"
'
