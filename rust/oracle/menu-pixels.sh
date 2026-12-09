#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 選單畫面逐像素對照：Rust 版與 C++ 參考版（繁體中文）走同一份情境，
# 各存下情境裡的畫面，以 ImageMagick 的 AE（不同像素數）比對。
#
# 用法：rust/oracle/menu-pixels.sh [情境檔] <輸出目錄>
#   情境檔預設 rust/oracle/menu-pixels.txt。輸出目錄在 repo 外（內含原版畫面，不入庫）：
#     rs/      Rust 畫布（rust/docker/play.sh --profile $MP_PROFILE）
#     cpp/     C++ 視窗截圖，依視窗位置裁切後以最近鄰縮成畫布大小
#     diff/    單張畫面兩邊不同的像素標紅
#     report.txt  比對結果，結構同 rust/oracle/expected/menu-pixels.txt
#
# 環境變數 MP_PROFILE 選畫面設定：
#   classic   預設。C++ commit 6f34330，640 × 400 畫布，ORACLE_CACHE 預設 <syndicates>/.rs-cache/cpp-oracle
#   hd-crisp  C++ hd/640x480 分支，640 × 480 畫布，ORACLE_CACHE 預設 <syndicates>/.rs-cache/cpp-oracle-hd480
#             （建法：ORACLE_COMMIT=<hd/640x480 的 commit> ORACLE_CACHE=… build-cpp.sh --game）。
#             情境檔照舊寫 640 × 400 版面的座標，click 與 move 的 y 依 map_y 換成 y × 480 ÷ 400（取整）。
#   hd/1024x768 分支的畫布與 hd/640x480 相同，只差視窗大小與線性取樣，畫布內容由 hd-crisp 這組涵蓋。
#
# 情境檔格式同 rust/tests/play/，另加一個指令：
#   <幀號> burst <名稱> <Rust 張數> <間隔幀數> <C++ 張數>
#   給有動畫的畫面（虛線、閃爍）用。Rust 從該幀起每隔幾幀存一張，涵蓋動畫一整個週期；C++ 連拍幾張。
#   每張 C++ 截圖取它對所有 Rust 截圖的最小 AE，全為 0 表示 C++ 出現的每個動畫相位 Rust 都畫得出來。
#
# 先決條件：rust/oracle/build-cpp.sh --game 建出 $ORACLE_CACHE/build/game/freesynd。
# 亂數：Rust 以 play.sh 的種子 1，C++ 以對拍補丁 0001、0003 的 FSR_ORACLE_RAND_SEED=1、FSR_ORACLE_MT_SEED=1，
# 新遊戲時各辛迪加的顏色與地區分配因此相同。
# C++ 端的時間：情境的幀號以每幀 20 ms 換成秒數，再乘上 CPP_SLOWDOWN（預設 1.5）留餘裕。
# 遮罩：兩邊都把游標畫進畫面（C++ 的 SystemSDL 畫進遊戲材質，Rust 畫進畫布），位置相同時應該一致，所以不遮。
# 右上角的遊戲時鐘隨經過時間前進，兩邊時間基準不同，遮掉 (496, 0)–(639, map_y(24))。
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
PROFILE=${MP_PROFILE:-classic}
case "$PROFILE" in
    classic) H=400; CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle} ;;
    hd-crisp) H=480; CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle-hd480} ;;
    *) echo "MP_PROFILE 只支援 classic、hd-crisp：$PROFILE" >&2; exit 2 ;;
esac
MASK_Y=$((24 * H / 400))
SYND_DATA=${SYND_DATA:-$SYNDICATES/freesynd/synd-data}
IMAGE=${BUILD_IMAGE:-freesynd-build:latest}
SLOW=${CPP_SLOWDOWN:-1.5}

if [[ $# -eq 2 ]]; then SCEN=$1; OUTARG=$2
elif [[ $# -eq 1 ]]; then SCEN=$HERE/menu-pixels.txt; OUTARG=$1
else sed -n 4,19p "$0" >&2; exit 2; fi
SCEN=$(cd "$(dirname "$SCEN")" && pwd)/$(basename "$SCEN")
mkdir -p "$OUTARG"
OUT=$(cd "$OUTARG" && pwd)
case "$OUT" in "$MAIN"/*) echo "輸出目錄要在 repo 外：$OUT" >&2; exit 2 ;; esac
BIN=$CACHE/build/game/freesynd
for p in "$SCEN" "$BIN"; do test -f "$p" || { echo "找不到 $p（先跑 build-cpp.sh --game）" >&2; exit 2; }; done
for d in "$CACHE/src/data" "$SYND_DATA"; do test -d "$d" || { echo "找不到目錄 $d" >&2; exit 2; }; done
rm -rf "$OUT/rs" "$OUT/cpp" "$OUT/diff"
mkdir -p "$OUT/rs" "$OUT/cpp" "$OUT/diff"

# click、move 的 y 依 map_y 換到畫布高度；C++ 端讀換算後的情境
awk -v h=$H '($2 == "click" || $2 == "move") && h != 400 { $4 = int($4 * h / 400) } { print }' "$SCEN" > "$OUT/scenario-cpp.txt"

echo "== Rust（$PROFILE）"
# burst 展開成逐張 dump（play.sh 不認得 burst）
awk '/^[[:space:]]*(#|$)/ { print; next }
     $2 == "burst" { if ($4 !~ /^[0-9]+$/ || $5 !~ /^[0-9]+$/) { print "burst 參數不是數字：" $0 > "/dev/stderr"; exit 2 }
                      for (i = 0; i < $4; i++) printf "%d dump /out/%s-r%02d.png\n", $1 + i * $5, $3, i; next } { print }' \
    "$OUT/scenario-cpp.txt" > "$OUT/scenario-rs.txt"
"$RUST/docker/play.sh" --profile "$PROFILE" "$OUT/scenario-rs.txt" "$OUT/rs" | tail -1

echo "== C++ 參考版"
timeout 900 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 2g --cpus 2 --pids-limit 256 \
    --log-opt max-size=10m --log-opt max-file=3 -e HOME=/tmp -e H=$H \
    -v "$CACHE/build":/cpp:ro -v "$CACHE/src/data":/fsdata:ro -v "$SYND_DATA":/synddata:ro \
    -v "$OUT":/w:ro -v "$OUT/cpp":/out \
    "$IMAGE" bash -c '
set -uo pipefail
mkdir -p /tmp/conf /tmp/saves
cat > /tmp/conf/freesynd.ini <<EOF
freesynd_data_dir = /fsdata
data_dir = /synddata
EOF
cat > /tmp/conf/user.conf <<EOF
fullscreen = 0
play_intro = 0
test_data = 0
sound_volume = 0
music_volume = 0
language = 5
save_data_dir = /tmp/saves
EOF
Xvfb :99 -screen 0 1600x1000x24 -nolisten tcp 2>/dev/null & XVFB=$!
trap "kill $XVFB 2>/dev/null" EXIT
export DISPLAY=:99
sleep 1
SDL_AUDIODRIVER=dummy FSR_ORACLE_RAND_SEED=1 FSR_ORACLE_MT_SEED=1 /cpp/game/freesynd -i /tmp/conf -u /tmp/conf -n > /out/cpp-game.log 2>&1 &
GAME=$!
WIN=""
for _ in $(seq 1 40); do sleep 0.5; WIN=$(xdotool search --onlyvisible --pid "$GAME" 2>/dev/null | head -1 || true); [ -n "$WIN" ] && break; done
[ -n "$WIN" ] || { echo "C++ 視窗沒有出現" >&2; xdotool search --onlyvisible --name . getwindowname %@ >&2; ps -o pid,stat,cmd -p "$GAME" >&2; exit 3; }
sleep 2
eval "$(xdotool getwindowgeometry --shell "$WIN")"
echo "視窗 $WIN：${WIDTH}x${HEIGHT}+${X}+${Y}" | tee /out/window.txt
[ "$WIDTH" -ge 640 ] && [ "$HEIGHT" -ge 400 ] || { echo "視窗比畫布小" >&2; exit 3; }
# 沒有視窗管理員：直接設輸入焦點，之後送真實（非合成）事件，SDL 才會收
xdotool windowfocus --sync "$WIN" 2>/dev/null || xdotool windowfocus "$WIN"
# 畫布像素 (x, y) 的中心在視窗上的位置。兩種設定的視窗都是 1280 × 960：classic 縱向放大 2.4 倍（4:3 比例），
# hd-crisp 的 640 × 480 畫布縱橫都放大 2 倍
px() { echo $((X + (2 * $1 + 1) * WIDTH / 1280)) $((Y + (2 * $2 + 1) * HEIGHT / (2 * H))); }
shot() { import -window root /tmp/full.png && convert /tmp/full.png -crop "${WIDTH}x${HEIGHT}+${X}+${Y}" +repage -sample "640x${H}!" "$1"; }
prev=0
while read -r frame cmd a b c d; do
    case "$frame" in ""|\#*) continue ;; esac
    sleep "$(awk -v d=$((frame - prev)) -v s='"$SLOW"' "BEGIN{printf \"%.3f\", d*0.02*s}")"
    prev=$frame
    case "$cmd" in
        key) k=$a; case "$k" in Space) k=space ;; Escape) k=Escape ;; esac
             xdotool key "$k" ;;
        click) xdotool mousemove $(px "$a" "$b"); sleep 0.1
               xdotool click 1 ;;
        move) xdotool mousemove $(px "$a" "$b") ;;
        dump) shot "/out/$(basename "$a")"; echo "截 $(basename "$a")" ;;
        burst) for i in $(seq 0 $((d - 1))); do
                   shot "/out/$(printf "%s-c%02d.png" "$a" "$i")"
                   sleep "$(awk -v n="$c" "BEGIN{printf \"%.3f\", n*0.02}")"
               done
               prev=$((frame + b * c))
               echo "連拍 $a：$d 張" ;;
        exit) break ;;
        *) echo "C++ 端不支援的指令：$cmd" >&2; exit 3 ;;
    esac
done < /w/scenario-cpp.txt
kill -TERM $GAME 2>/dev/null; wait $GAME 2>/dev/null
exit 0
'

echo "== 比對"
timeout 600 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 64 \
    --log-opt max-size=10m --log-opt max-file=3 -e HOME=/tmp -e MASK_Y=$MASK_Y -v "$OUT":/w "$IMAGE" bash -c '
set -uo pipefail
cd /w
mask() { convert "$1" -fill black -draw "rectangle 496,0 639,$MASK_Y" "$2"; }
{
echo "# 單張畫面：名稱、AE、遮時鐘後的 AE"
for r in rs/*.png; do
    n=$(basename "$r" .png)
    case "$n" in *-r[0-9][0-9]) continue ;; esac
    c=cpp/$n.png
    if [ ! -f "$c" ]; then echo "$n C++缺圖"; continue; fi
    ae=$(compare -metric AE "$r" "$c" "diff/$n.png" 2>&1 >/dev/null || true)
    mask "$r" /tmp/r.png; mask "$c" /tmp/c.png
    echo "$n $ae $(compare -metric AE /tmp/r.png /tmp/c.png null: 2>&1 || true)"
done
echo "# 連拍：名稱、C++ 張數、每張 C++ 對所有 Rust 的最小 AE（遮時鐘）、C++ 相異畫面數、Rust 相異畫面數"
for name in $(ls cpp | sed -n "s/-c[0-9][0-9]\.png$//p" | sort -u); do
    mkdir -p /tmp/m; rm -f /tmp/m/*
    for f in rs/$name-r*.png cpp/$name-c*.png; do mask "$f" "/tmp/m/$(basename "$f")"; done
    mins=""
    for c in /tmp/m/$name-c*.png; do
        best=""
        for r in /tmp/m/$name-r*.png; do
            ae=$(compare -metric AE "$r" "$c" null: 2>&1 || true)
            if [ -z "$best" ] || [ "$ae" -lt "$best" ]; then best=$ae; fi
            [ "$best" = 0 ] && break
        done
        mins="$mins $best"
    done
    dc=$(identify -format "%#\n" /tmp/m/$name-c*.png | sort -u | wc -l)
    dr=$(identify -format "%#\n" /tmp/m/$name-r*.png | sort -u | wc -l)
    echo "$name $(ls /tmp/m/$name-c*.png | wc -l) [${mins# }] $dc $dr"
done
} > report.txt
cat report.txt
'
