#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 推廣片第一段：擷取。C++ 參考版與 Rust 版以同一份輸入腳本、同一個虛擬時鐘（每幀 20 毫秒）與種子 1 執行，
# 在腳本的每 1 或 2 幀插入 dump，得到兩串同步的影格；另錄兩邊的戰場音樂、Rust 的三種顯示設定檔、兩種介面語言、
# Linux AppImage 與 Windows zip 的畫布。輸出全部含原版素材，放在 repo 外。
#
# 用法：rust/tools/promo/capture.sh [步驟...]
#   步驟：cpp-build sync fail profiles lang platforms android audio ae（不給則依序全跑）
#
#   cpp-build  建 C++ 參考版副本 $PROMO_CPP_CACHE：commit 3370af7（hd/640x480），只套補丁 0001、0003、0004
#              （亂數種子與腳本驅動），不套 0005 到 0009，保留 C++ 原本的中文顯示錯誤與三個 bug
#   sync       rust/tests/play/06-gameplay-success.txt：選單到戰場、戰場到任務完成、成功動畫到結算、結算後的選單
#   fail       rust/tests/play/07-gameplay-failure.txt：開槍自盡（逐幀）與結算（繁體中文）
#   profiles   Rust classic（scripts/classic.txt）與 hd-smooth（06-gameplay-success-hd-smooth.txt）
#   lang       Rust 英文、繁體中文、日文、簡體中文（scripts/lang.txt）
#   platforms  .rs-cache/dist 的 AppImage 與 Windows zip（Wine）跑 04-accept-mission.txt
#   android    收模擬器錄影（scripts/android-clips.sh 錄的 menu.mp4、battle.mp4）：選單段 1.75 倍速，另抽一格給四平台
#   audio      兩邊跑 scripts/audio-game.txt 錄第 1 關戰場音樂：C++ 用 SDL disk 驅動，Rust 用 ALSA file 外掛
#   ae         sync 每對影格的 AE（不同像素數）寫進 cap/sync/ae.txt
#
# 輸出：$PROMO_DIR/cap/<步驟>/
# 環境變數：PROMO_DIR（預設 <syndicates>/.rs-cache/promo）、PROMO_CPP_CACHE（預設 <syndicates>/.rs-cache/cpp-oracle-promo）、
#   PROMO_ANDROID（模擬器錄影所在，預設 <syndicates>/.rs-cache/promo-src/android）、
#   PROMO_TGT（cargo 目標目錄名，預設 promo）、PROMO_SIDES（sync、fail、audio 只跑哪一邊，預設 "rs cpp"）、
#   SYND_DATA、FSR_CPUS／FSR_MEM（預設 2／6g）
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/../.." && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
PROMO=${PROMO_DIR:-$SYNDICATES/.rs-cache/promo}
CAP=$PROMO/cap
CPP_CACHE=${PROMO_CPP_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle-promo}
REF_CACHE=$SYNDICATES/.rs-cache/cpp-oracle-hd480
SYND_DATA=${SYND_DATA:-$SYNDICATES/freesynd/synd-data}
DIST=$SYNDICATES/.rs-cache/dist
TGT=${PROMO_TGT:-promo}
PLAY=$RUST/tests/play
VIDEO_IMAGE=${PROMO_VIDEO_IMAGE:-freesynd-rs-video:1}
export FSR_CPUS=${FSR_CPUS:-2} FSR_MEM=${FSR_MEM:-6g}
DOCKER_LIMITS=(--rm --network none -u "$(id -u):$(id -g)" --memory 3g --cpus "$FSR_CPUS" --pids-limit 512
    --log-opt max-size=10m --log-opt max-file=3)

case "$PROMO" in "$MAIN"/*|"$RUST"/*) echo "輸出目錄要在 repo 外：$PROMO" >&2; exit 2 ;; esac
test -d "$SYND_DATA" || { echo "找不到原版資料 $SYND_DATA" >&2; exit 2; }
mkdir -p "$CAP"

need_dir() { local x; for x in "$@"; do test -d "$x" || { echo "掛載來源不是目錄：$x" >&2; exit 2; }; done; }

# derive <基礎腳本> <輸出> <結束幀> <範圍...>
# 保留基礎腳本的輸入指令，去掉原有的 dump 與 exit，依範圍（起:迄:間隔:子目錄）每隔幾幀插入 dump，最後在結束幀 exit。
# dump 檔名以幀號命名（f01234.png），影片合成時以幀號對齊兩邊。
derive() {
    local base=$1 out=$2 end=$3 r a b s d f
    shift 3
    {
        echo "# 由 rust/tools/promo/capture.sh 從 $(basename "$base") 產生"
        grep -vE '^[[:space:]]*[0-9]+[[:space:]]+(dump|exit)([[:space:]]|$)' "$base"
        for r in "$@"; do
            IFS=: read -r a b s d <<<"$r"
            for ((f = a; f <= b; f += s)); do printf '%d dump /out/%s/f%05d.png\n' "$f" "$d" "$f"; done
        done
        echo "$end exit"
    } > "$out"
}

# run_rs <腳本> <輸出目錄> <profile> <language>：rust/docker/play.sh（每幀 20 毫秒、種子 1）
run_rs() {
    mkdir -p "$2"
    "$RUST/docker/play.sh" --tgt "$TGT" --profile "$3" --language "$4" "$1" "$2" | tail -1
}

# run_cpp <腳本> <輸出目錄> <language> [audio 0|1]
# C++ 參考版副本在 freesynd-build 的 Xvfb 內跑同一份腳本（補丁 0004：FSR_SCRIPT、虛擬時鐘、dump 存 PPM）。
# audio=1 時不加 -n，SDL disk 驅動以全速（SDL_DISKAUDIODELAY=0）把混音結果寫到 <輸出目錄>/audio.raw（44100 Hz、S16、立體聲）。
run_cpp() {
    local script=$1 out=$2 lang=$3 audio=${4:-0}
    mkdir -p "$out"
    need_dir "$CPP_CACHE/build" "$CPP_CACHE/src/data" "$SYND_DATA" "$(dirname "$script")" "$out"
    timeout -s KILL 1500 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-cpp-$$" \
        -e HOME=/tmp -e NAME="$(basename "$script")" -e LANG_ID="$lang" -e AUDIO="$audio" \
        -v "$CPP_CACHE/build":/cpp:ro -v "$CPP_CACHE/src/data":/fsdata:ro -v "$SYND_DATA":/synddata:ro \
        -v "$(dirname "$script")":/script:ro -v "$out":/out \
        freesynd-build:latest bash -c '
set -uo pipefail
mkdir -p /tmp/conf /tmp/saves
grep -oE "dump +[^ ]+" "/script/$NAME" | awk "{print \$2}" | xargs -r -n1 dirname | sort -u | xargs -r mkdir -p
printf "freesynd_data_dir = /fsdata\ndata_dir = /synddata\n" > /tmp/conf/freesynd.ini
printf "fullscreen = 0\nplay_intro = 0\ntest_data = 0\nlanguage = %s\nsave_data_dir = /tmp/saves\nai_smart = 1\n" "$LANG_ID" > /tmp/conf/user.conf
Xvfb :99 -screen 0 1600x1000x24 -nolisten tcp 2>/dev/null & XVFB=$!
trap "kill $XVFB 2>/dev/null" EXIT
export DISPLAY=:99
sleep 1
cd /out
if [ "$AUDIO" = 1 ]; then
    export SDL_AUDIODRIVER=disk SDL_DISKAUDIOFILE=/out/audio.raw SDL_DISKAUDIODELAY=0
    NOSND=
else
    export SDL_AUDIODRIVER=dummy
    NOSND=-n
fi
FSR_ORACLE_RAND_SEED=1 FSR_ORACLE_MT_SEED=1 FSR_SCRIPT="/script/$NAME" FSR_FIXED_DT=20 \
    timeout -s KILL 1200 /cpp/game/freesynd -i /tmp/conf -u /tmp/conf $NOSND > /out/cpp-game.log 2>&1
rc=$?
echo "exit=$rc" >> /out/cpp-game.log
echo "C++ $NAME：結束碼 $rc"
'
}

# run_rs_audio <腳本> <輸出目錄>：Rust 版在 cargo.sh 的 Xvfb 內跑，ALSA 預設裝置換成 file 外掛（slave 為 null），
# cpal 的輸出經 plug 轉成 S16 立體聲寫到 <輸出目錄>/audio.raw。取樣率固定 48000 Hz，等於 cpal 在 plug 上選的輸出率
# （日誌「音訊輸出 48000 Hz」），plug 只換格式、不重新取樣。null 不等待，音訊以全速產生。
run_rs_audio() {
    local script=$1 out=$2
    mkdir -p "$out/conf" "$out/saves"
    cat > "$out/asound.conf" <<'EOF'
</usr/share/alsa/alsa.conf>
pcm.!default {
    type plug
    slave {
        pcm {
            type file
            slave.pcm "null"
            file "/out/audio.raw"
            format "raw"
        }
        format S16_LE
        rate 48000
        channels 2
    }
}
EOF
    "$RUST/docker/cargo.sh" --tgt "$TGT" --xvfb --mount "$(dirname "$script")":/script:ro --mount "$out":/out \
        --env ALSA_CONFIG_PATH=/out/asound.conf --sh "set -eu
cargo build -q -p freesynd
cd /out
cat > /out/conf/user.conf <<CONF
fullscreen = false
play_intro = false
test_data = false
language = 5
save_data_dir = /out/saves
sound_volume = 100
ai_smart = true
display_profile = hd-crisp
CONF
set +e
FSR_SCRIPT=/script/$(basename "$script") FSR_FIXED_DT=20 FSR_SEED=1 RUST_LOG=info \
    timeout -s KILL 900 /cache/target/debug/freesynd -u /out/conf > /out/log.txt 2>&1
echo \"exit=\$?\" >> /out/log.txt
tail -1 /out/log.txt"
}

# both <腳本> <輸出根目錄> <language>：PROMO_SIDES（預設 "rs cpp"）列出的一邊或兩邊，各自輸出到 <根>/rs、<根>/cpp
both() {
    local side
    for side in ${PROMO_SIDES:-rs cpp}; do
        rm -rf "${2:?}/$side"
        case "$side" in
            rs) run_rs "$1" "$2/rs" hd-crisp "$3" ;;
            cpp) run_cpp "$1" "$2/cpp" "$3" ;;
        esac
    done
}

step_cpp_build() {
    # conan 的三個純標頭套件與 libADLMIDI 原始碼沿用對拍快取的副本，建置不必連網
    if [[ ! -f "$CPP_CACHE/conan-out/CLI11Config.cmake" && -f "$REF_CACHE/conan-out/CLI11Config.cmake" ]]; then
        mkdir -p "$CPP_CACHE"
        cp -a "$REF_CACHE/conan-home" "$REF_CACHE/conan-out" "$REF_CACHE/conan-req" "$REF_CACHE/libadl-src" "$CPP_CACHE/"
    fi
    ORACLE_COMMIT=3370af7 ORACLE_CACHE="$CPP_CACHE" ORACLE_PATCHES="0001 0003 0004" "$RUST/oracle/build-cpp.sh" --game
}

step_sync() {
    local d=$CAP/sync
    mkdir -p "$d/in"
    # m：標題到戰場開始；g：置中、上下車、射擊、任務完成；p：成功動畫到結算；s：結算後的地圖、存檔、主選單、讀檔
    derive "$PLAY/06-gameplay-success.txt" "$d/in/sync.txt" 4995 \
        2:590:2:m 2790:3270:2:g 3272:3800:2:p 3920:3920:1:s 4400:4400:1:s 4520:4520:1:s 4870:4870:1:s 4990:4990:1:s
    both "$d/in/sync.txt" "$d" 5
}

step_fail() {
    local d=$CAP/fail
    mkdir -p "$d/in"
    # k：Ctrl+D 前後逐幀；d：失敗動畫結束後的結算
    derive "$PLAY/07-gameplay-failure.txt" "$d/in/fail.txt" 5205 3360:3520:1:k 4900:5200:50:d
    both "$d/in/fail.txt" "$d" 5
}


step_profiles() {
    local d=$CAP/profiles
    rm -rf "$d"; mkdir -p "$d"
    run_rs "$HERE/scripts/classic.txt" "$d/classic" classic 5
    run_rs "$PLAY/06-gameplay-success-hd-smooth.txt" "$d/smooth" hd-smooth 5
}

step_lang() {
    local d=$CAP/lang
    rm -rf "$d"; mkdir -p "$d"
    run_rs "$HERE/scripts/lang.txt" "$d/en" hd-crisp 4
    run_rs "$HERE/scripts/lang.txt" "$d/zh" hd-crisp 5
    run_rs "$HERE/scripts/lang.txt" "$d/ja" hd-crisp 6
    run_rs "$HERE/scripts/lang.txt" "$d/sc" hd-crisp 7
}

# 模擬器錄影是可變幀率，轉成固定 25 fps。battle 的第 9.8 秒是長按開火
step_android() {
    local d=$CAP/android src=${PROMO_ANDROID:-$SYNDICATES/.rs-cache/promo-src/android}
    need_dir "$src"
    for f in menu.mp4 battle.mp4; do test -f "$src/$f" || { echo "找不到 $src/$f（先跑 scripts/android-clips.sh）" >&2; exit 2; }; done
    rm -rf "$d"; mkdir -p "$d"
    timeout 600 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-android-$$" -v "$src":/s:ro -v "$d":/d "$VIDEO_IMAGE" bash -euc '
E="-an -c:v libx264 -preset veryfast -crf 16 -pix_fmt yuv420p -threads 2"
ffmpeg -v error -y -i /s/menu.mp4 -vf "setpts=PTS/1.75,fps=25" $E /d/menu.mp4
ffmpeg -v error -y -i /s/battle.mp4 -vf "fps=25" $E /d/battle.mp4
ffmpeg -v error -y -ss 9.8 -i /s/battle.mp4 -frames:v 1 /d/tile.png'
}

# 與 rust/packaging/verify-desktop.sh 相同的執行方式，輸出改到 cap/platforms；開發版以 play.sh --tgt promo 跑，
# report.txt 記兩個封包對開發版的 AE
step_platforms() {
    local d=$CAP/platforms app zip
    rm -rf "$d"; mkdir -p "$d/in" "$d/linux" "$d/windows"
    app=$(ls "$DIST"/*-x86_64.AppImage | grep -v -- "-完整版-" | head -1)
    zip=$(ls "$DIST"/*-win64.zip | grep -v -- "-full-" | head -1)
    cp "$app" "$d/in/app.AppImage"
    cp "$zip" "$d/in/win.zip"
    cp "$PLAY/04-accept-mission.txt" "$d/in/script.txt"
    local dirs conf
    dirs=$(grep -oE 'dump +[^ ]+' "$d/in/script.txt" | awk '{print $2}' | xargs -n1 dirname | sort -u | tr '\n' ' ')
    conf='fullscreen = 0
play_intro = 0
test_data = 0
sound_volume = 0
music_volume = 0
language = 5
display_profile = hd-crisp'
    need_dir "$d/in" "$d/linux" "$d/windows"
    echo "== Linux AppImage"
    timeout -s KILL 900 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-appimage-$$" \
        -e HOME=/tmp/home -e APPIMAGE_EXTRACT_AND_RUN=1 -e USER_CONF="$conf" -e DUMP_DIRS="$dirs" \
        -v "$d/in":/in:ro -v "$d/linux":/out -v "$SYND_DATA":/synd-data:ro \
        freesynd-rs-build:latest bash -c '
set -u
mkdir -p "$HOME/.config/freesynd-zhtw" /tmp/run && cd /tmp/run
for x in $DUMP_DIRS; do mkdir -p "$x"; done
printf "data_dir = /synd-data\n" > "$HOME/.config/freesynd-zhtw/freesynd.ini"
printf "%s\n" "$USER_CONF" > "$HOME/.config/freesynd-zhtw/user.conf"
cp /in/app.AppImage /tmp/app.AppImage && chmod +x /tmp/app.AppImage
Xvfb :77 -screen 0 1280x960x24 -nolisten tcp >/dev/null 2>&1 &
for _ in $(seq 1 50); do [ -S /tmp/.X11-unix/X77 ] && break; sleep 0.1; done
DISPLAY=:77 FSR_SCRIPT=/in/script.txt FSR_FIXED_DT=20 FSR_SEED=1 RUST_LOG=info \
    timeout -s KILL 600 /tmp/app.AppImage > /out/log.txt 2>&1
echo "exit=$?" >> /out/log.txt'
    tail -1 "$d/linux/log.txt"
    echo "== Windows zip（Wine）"
    timeout -s KILL 1200 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-wine-$$" \
        -e HOME=/tmp/home -e WINEDEBUG=-all -e USER_CONF="$conf" -e DUMP_DIRS="$dirs" \
        -v "$d/in":/in:ro -v "$d/windows":/out -v "$SYND_DATA":/synd-data:ro \
        freesynd-wine:latest bash -c '
set -u
mkdir -p "$HOME" /tmp/w && cd /tmp/w
for x in $DUMP_DIRS; do mkdir -p "$x"; done
python3 -c "import zipfile; zipfile.ZipFile(\"/in/win.zip\").extractall(\".\")" 2>/dev/null || unzip -q /in/win.zip
TOP=$(ls -d */ | head -1)
cd "$TOP"
rm -rf synd-data && ln -s /synd-data synd-data
printf "%s\n" "$USER_CONF" | sed "s/\$/\r/" > user.conf
Xvfb :78 -screen 0 1280x960x24 -nolisten tcp >/dev/null 2>&1 &
for _ in $(seq 1 50); do [ -S /tmp/.X11-unix/X78 ] && break; sleep 0.1; done
export DISPLAY=:78 FSR_SCRIPT=/in/script.txt FSR_FIXED_DT=20 FSR_SEED=1 RUST_LOG=info
wineboot -i >/dev/null 2>&1 || true
timeout -s KILL 900 bash ./play-wine.sh > /out/log.txt 2>&1
echo "exit=$?" >> /out/log.txt'
    tail -1 "$d/windows/log.txt"
    rm -f "$d/in/app.AppImage" "$d/in/win.zip"
    echo "== 開發版"
    run_rs "$d/in/script.txt" "$d/dev" hd-crisp 5
    timeout 600 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-platcmp-$$" -v "$d":/w "$VIDEO_IMAGE" bash -c '
cd /w
{
echo "# 結束碼"
echo "linux $(tail -1 linux/log.txt)"
echo "windows $(tail -1 windows/log.txt)"
echo "# 畫布：名稱、AppImage 對開發版的 AE、Windows 對開發版的 AE"
for n in $(cd dev && find . -name "*.png" | sort); do
    n=${n#./}
    l=$(compare -metric AE "dev/$n" "linux/$n" null: 2>&1 || true); [ -f "linux/$n" ] || l=缺圖
    w=$(compare -metric AE "dev/$n" "windows/$n" null: 2>&1 || true); [ -f "windows/$n" ] || w=缺圖
    echo "$n $l $w"
done
} > report.txt
cat report.txt'
}

# 兩邊的原始錄音轉成 WAV，從戰場音樂起點（最後一段 2 秒以上靜音的結尾）取 150 秒（全片配樂不必循環）。
# 音訊以全速產生，與畫面時間無關；戰場段落沒有輸入，只有音樂。
step_audio() {
    local d=$CAP/audio side
    mkdir -p "$d"
    cp "$HERE/scripts/audio-game.txt" "$d/audio-game.txt"
    for side in ${PROMO_SIDES:-rs cpp}; do
        rm -rf "${d:?}/$side" "$d/$side-game.wav"
        case "$side" in
            cpp) run_cpp "$d/audio-game.txt" "$d/cpp" 5 1; to_wav "$d" cpp 44100 ;;
            rs) run_rs_audio "$d/audio-game.txt" "$d/rs"; to_wav "$d" rs 48000 ;;
        esac
    done
}

# to_wav <目錄> <cpp|rs> <取樣率>：<目錄>/<邊>/audio.raw（S16 立體聲）轉成 <目錄>/<邊>-game.wav
to_wav() {
    need_dir "$1"
    timeout 900 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-audio-$$" -e SIDE="$2" -e RATE="$3" -v "$1":/a \
        "$VIDEO_IMAGE" bash -c '
set -euo pipefail
side=$SIDE
raw=/a/$side/audio.raw
test -s "$raw" || { echo "$side 沒有錄到音訊" >&2; exit 1; }
secs=$(awk "BEGIN{printf \"%.1f\", $(stat -c %s "$raw") / ($RATE * 4)}")
# 最後一段靜音（-60 dB 以下、2 秒以上）的結尾即戰場音樂起點
start=$(ffmpeg -hide_banner -nostats -f s16le -ar "$RATE" -ac 2 -i "$raw" -af silencedetect=n=-60dB:d=2 -f null - 2>&1 \
        | awk "/silence_end/ {s=\$5} END {print s}")
test -n "$start" || { echo "$side 找不到音樂起點" >&2; exit 1; }
ffmpeg -hide_banner -loglevel error -y -f s16le -ar "$RATE" -ac 2 -ss "$start" -t 150 -i "$raw" "/a/$side-game.wav"
echo "$side：錄音 $secs 秒，音樂起點 $start 秒"
ffmpeg -hide_banner -nostats -i "/a/$side-game.wav" -af volumedetect -f null - 2>&1 | grep -E "mean_volume|max_volume"
rm -f "$raw"
'
}

step_ae() {
    local d=$CAP/sync
    need_dir "$d/rs" "$d/cpp"
    timeout 1800 docker run "${DOCKER_LIMITS[@]}" --name "fsr-promo-ae-$$" -v "$d":/s "$VIDEO_IMAGE" bash -c '
set -euo pipefail
cd /s
{
echo "# 子目錄/幀 AE（Rust 與 C++ 不同的像素數，0 表示逐像素相同）"
for r in $(cd rs && find . -name "f*.png" | sort); do
    n=${r#./}
    c=cpp/$n.ppm
    if [ ! -f "$c" ]; then echo "$n C++缺圖"; continue; fi
    echo "$n $(compare -metric AE "rs/$n" "$c" null: 2>&1 || true)"
done
} > ae.txt
awk "NR > 1 { split(\$1, p, \"/\"); n[p[1]]++; if (\$2 == \"0\") z[p[1]]++ } END { for (k in n) printf \"%s %d/%d 張 AE 為 0\n\", k, z[k], n[k] }" ae.txt | sort'
}

STEPS=("$@")
[[ ${#STEPS[@]} -gt 0 ]] || STEPS=(cpp-build sync fail profiles lang platforms android audio ae)
for s in "${STEPS[@]}"; do
    echo "==== $s"
    case "$s" in
        cpp-build) step_cpp_build ;;
        sync) step_sync ;;
        fail) step_fail ;;
        profiles) step_profiles ;;
        lang) step_lang ;;
        platforms) step_platforms ;;
        android) step_android ;;
        audio) step_audio ;;
        ae) step_ae ;;
        *) echo "未知步驟 $s" >&2; exit 2 ;;
    esac
done
