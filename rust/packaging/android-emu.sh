#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Android 執行期驗證用的模擬器。在 freesynd-rs-android 容器內以 KVM 執行 Android 模擬器，不另建映像。
#
# 用法：
#   rust/packaging/android-emu.sh setup          下載 emulator、platform-tools 與系統映像到 $FSR_EMU_SDK（要網路）
#   rust/packaging/android-emu.sh start          以背景容器 fsr-emu 啟動模擬器，等到開機完成
#   rust/packaging/android-emu.sh adb <參數...>  在容器內執行 adb，例如 adb install -r /apk/<檔名>
#   rust/packaging/android-emu.sh sh <指令>      在容器內執行 shell 指令（adb 在 PATH 上）
#   rust/packaging/android-emu.sh stop           關閉模擬器（adb emu kill），再移除容器 fsr-emu
#
# 環境變數：
#   FSR_EMU_SDK    emulator、platform-tools、系統映像的位置，預設 /dev/shm/fsr-android-sdk（磁碟空間不足，放記憶體）
#   FSR_EMU_AVD    AVD 與模擬器的使用者資料，預設 /dev/shm/fsr-android-avd
#   FSR_EMU_IMAGE  系統映像，預設 system-images;android-36;google_apis;x86_64。
#                  16 KB 分頁用 system-images;android-35;google_apis_ps16k;x86_64，AVD 另給一個 FSR_EMU_AVD
#   FSR_EMU_SHARE  掛到容器 /share 的資料夾（唯讀以外的交換用），預設 /dev/shm/fsr-android-share
#   FSR_EMU_NET    設為 1 時模擬器容器開網路（bridge），例如讓 Gboard 下載注音資料。預設不開
#
# 寫進 tmpfs 的檔案算在容器的記憶體用量，所以 setup（系統映像解壓後約 4 GB）與模擬器容器的記憶體上限都留得寬。
# 容器內固定掛載：/sdk、/avd、/apk（.rs-cache/dist，唯讀）、/share。模擬器以 -no-window、swiftshader_indirect
# 執行，預設 --network none。KVM 以 --device /dev/kvm 加 kvm 群組取得。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
MAIN=$(dirname "$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
SDK=${FSR_EMU_SDK:-/dev/shm/fsr-android-sdk}
AVD=${FSR_EMU_AVD:-/dev/shm/fsr-android-avd}
SHARE=${FSR_EMU_SHARE:-/dev/shm/fsr-android-share}
IMG=${FSR_EMU_IMAGE:-system-images;android-36;google_apis;x86_64}
IMAGE=freesynd-rs-android:latest
NET=none
[[ ${FSR_EMU_NET:-0} == 1 ]] && NET=bridge
NAME=fsr-emu
LOGOPT=(--log-opt max-size=10m --log-opt max-file=3)

cmd=${1:-}
[[ -n "$cmd" ]] || { sed -n 4,18p "$0" >&2; exit 2; }
shift

case "$cmd" in
setup)
    mkdir -p "$SDK"
    timeout 3600 docker run --rm --network bridge -u "$(id -u):$(id -g)" -e HOME=/tmp \
        --memory 12g --cpus 4 --pids-limit 512 "${LOGOPT[@]}" \
        -v "$SDK":/sdk -e IMG="$IMG" "$IMAGE" bash -euo pipefail -c '
SM=$(ls -d /opt/android-sdk/cmdline-tools/*/bin | head -1)/sdkmanager
mkdir -p /sdk/licenses
cp -n /opt/android-sdk/licenses/* /sdk/licenses/
yes | "$SM" --sdk_root=/sdk --licenses > /dev/null || true
"$SM" --sdk_root=/sdk --install "emulator" "platform-tools" "$IMG"
"$SM" --sdk_root=/sdk --list_installed
'
    du -sh "$SDK"
    ;;
start)
    test -x "$SDK/emulator/emulator" || { echo "先跑 $0 setup" >&2; exit 2; }
    test -d "$CACHE/dist" || { echo "找不到 $CACHE/dist" >&2; exit 2; }
    mkdir -p "$AVD" "$SHARE"
    sysdir=$(echo "$IMG" | tr ';' '/')/
    test -d "$SDK/$sysdir" || { echo "找不到系統映像 $SDK/$sysdir" >&2; exit 2; }
    api=$(echo "$IMG" | cut -d';' -f2)
    tag=$(echo "$IMG" | cut -d';' -f3)
    # AVD 直接寫設定檔：avdmanager 以自身位置決定 SDK 根目錄，會指回映像內的 /opt/android-sdk
    mkdir -p "$AVD/fsr.avd"
    cat > "$AVD/fsr.ini" <<EOF
avd.ini.encoding=UTF-8
path=/avd/fsr.avd
path.rel=fsr.avd
target=$api
EOF
    # 手機規格：1080x2400、420 dpi、沒有實體鍵盤。有實體鍵盤時軟鍵盤預設不出現，Gboard 的注音也不接受點按組字
    cat > "$AVD/fsr.avd/config.ini" <<EOF
AvdId=fsr
avd.ini.displayname=fsr
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=4
image.sysdir.1=$sysdir
tag.id=$tag
hw.ramSize=3072
disk.dataPartition.size=2G
hw.lcd.width=1080
hw.lcd.height=2400
hw.lcd.density=420
hw.keyboard=no
hw.mainKeys=no
hw.gpu.enabled=yes
hw.gpu.mode=swiftshader_indirect
hw.audioInput=no
hw.audioOutput=no
fastboot.forceColdBoot=yes
EOF
    docker rm -f "$NAME" > /dev/null 2>&1 || true
    # 上次的模擬器沒有正常結束時留下的鎖，不清掉會被當成同一個 AVD 開第二個
    rm -f "$AVD"/fsr.avd/*.lock
    docker run -d --rm --name "$NAME" --network "$NET" -u "$(id -u):$(id -g)" \
        --device /dev/kvm --group-add "$(getent group kvm | cut -d: -f3)" \
        --memory 8g --cpus 4 --pids-limit 2048 "${LOGOPT[@]}" \
        -e HOME=/avd/home -e ANDROID_SDK_ROOT=/sdk -e ANDROID_HOME=/sdk -e ANDROID_AVD_HOME=/avd \
        -e ANDROID_EMULATOR_HOME=/avd/home/.android -e PATH=/sdk/platform-tools:/sdk/emulator:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
        -v "$SDK":/sdk -v "$AVD":/avd -v "$CACHE/dist":/apk:ro -v "$SHARE":/share \
        "$IMAGE" bash -c 'mkdir -p /avd/home/.android; exec emulator -avd fsr -no-window -no-audio -no-boot-anim \
            -gpu swiftshader_indirect -no-snapshot -no-metrics > /avd/emulator.log 2>&1' > /dev/null
    echo "等模擬器開機（log：$AVD/emulator.log）"
    for _ in $(seq 1 180); do
        if ! docker inspect "$NAME" > /dev/null 2>&1; then
            echo "模擬器容器已結束" >&2; tail -30 "$AVD/emulator.log" >&2; exit 1
        fi
        if [[ $(docker exec "$NAME" adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r') == 1 ]]; then
            echo "開機完成"; exit 0
        fi
        sleep 5
    done
    echo "15 分鐘內沒有開機完成" >&2; tail -30 "$AVD/emulator.log" >&2; exit 1
    ;;
adb)
    exec docker exec "$NAME" adb "$@"
    ;;
sh)
    exec docker exec "$NAME" bash -c "$*"
    ;;
stop)
    if docker inspect "$NAME" > /dev/null 2>&1; then
        docker exec "$NAME" adb emu kill > /dev/null 2>&1 || true
        for _ in $(seq 1 30); do
            docker inspect "$NAME" > /dev/null 2>&1 || break
            sleep 2
        done
    fi
    docker rm -f "$NAME" > /dev/null 2>&1 || true
    ;;
*)
    sed -n 4,18p "$0" >&2; exit 2
    ;;
esac
