#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 推廣片的 Android 錄影，在模擬器容器內執行（adb 在 PATH 上）。先以 android-emu.sh 啟動 phone 裝置、裝好完整版 APK
# 並啟動過一次，再把本檔複製到 $FSR_EMU_SHARE，執行 rust/packaging/android-emu.sh sh /share/android-clips.sh。
# 輸出 /share/clips/menu.mp4（主選單走到戰場）與 battle.mp4（移動、捲動、選槍、長按開火），繁體中文。
# 之後以 rust/tools/promo/capture.sh android 收進 cap/android/。座標是 2400 × 1080、420 dpi 的停靠版面。
set -u
P=io.github.wicanr2.freesyndcht
O=/share/clips
mkdir -p "$O"
t() { adb shell input tap "$1" "$2"; sleep "$3"; }
rec() {
    adb shell rm -f /sdcard/c.mp4
    adb shell screenrecord --size 1600x720 --bit-rate 12000000 --time-limit 60 /sdcard/c.mp4 &
    RP=$!
    sleep 1.5
}
fin() { sleep 1; adb shell pkill -INT screenrecord; wait "$RP"; sleep 1; adb pull /sdcard/c.mp4 "$O/$1.mp4"; }

adb shell am force-stop "$P"
adb shell run-as "$P" rm -rf files/save
adb shell cmd locale set-app-locales "$P" --locales zh-TW
adb shell am start -W -n "$P/.ImportActivity" > /dev/null
sleep 16
t 1200 540 11
rec
t 2158 225 3.2                       # 開始任務
t 2158 225 0.9                       # 下一個領地
t 2158 84 0.9                        # 上一個領地
t 2158 365 3.2                       # 簡報
t 2158 84 1.2                        # 下一頁
t 2158 225 3.2                       # 接受
t 2158 84 6                          # 接受隊伍，載入戰場
fin menu
sleep 3
rec
t 136 672 0.8                        # 全選
t 1700 640 1.4                       # 點地面移動
adb shell input swipe 1700 700 1100 400 500; sleep 0.6
adb shell input swipe 1100 400 1500 650 500; sleep 0.8
t 2262 548 1.2                       # 武器面板
t 960 380 1.0                        # 手槍，面板自動關閉
adb shell "input motionevent DOWN 1500 330; sleep 0.9; for x in 1560 1620 1680 1740 1800; do input motionevent MOVE \$x 380; sleep 0.15; done; sleep 0.6; input motionevent UP 1800 380"
sleep 1
fin battle
