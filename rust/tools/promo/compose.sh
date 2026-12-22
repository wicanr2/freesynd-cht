#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 推廣片第三段：合成。每個分鏡段落各自編成 1280 × 720、25 fps 的無聲 H.264，串接後鋪上配樂，輸出成品、
# 分鏡表與 contact sheet。在 freesynd-rs-video 容器內執行，由 make.sh 呼叫：
#   掛載 /tools（rust/tools/promo，唯讀）、/cap（capture.sh 的輸出，唯讀）、/work（assets.sh 的輸出與本段輸出）
#   bash /tools/compose.sh
#
# 輸出：/work/segs/NN-名稱.mp4、/work/out/極道梟雄-rust-vs-cpp.mp4、/work/out/storyboard.tsv（每段起訖秒數）、
#       /work/out/contact-sheet.png（8 格）、/work/out/check.txt（ffprobe 長度與 volumedetect）
#
# 段落長度一律以幀數計，串接後的總長就是各段幀數和除以 25。實機影格段落的幀數等於擷取的張數。
# ffmpeg 一律 -threads 2 -preset veryfast。不用 zoompan；靜止畫面以 -loop 1 加 -frames:v 收尾。
set -euo pipefail
# shellcheck source=theme.sh
source /tools/theme.sh
A=/work/assets
S=/work/segs
O=/work/out
C=/cap
T=/tmp/promo-compose
OUT_NAME=極道梟雄-rust-vs-cpp.mp4
mkdir -p "$S" "$O" "$T"
rm -f "$S"/*.mp4
ENC=(-c:v libx264 -preset veryfast -crf 18 -pix_fmt yuv420p -r "$FPS" -threads 2 -an)
FF=(ffmpeg -hide_banner -loglevel error -y -threads 2)
FADE=0.4
LIST=$T/list.txt
: > "$LIST"
: > "$T/board.tsv"
SEQ=0

sec() { awk -v n="$1" -v f="$FPS" 'BEGIN { printf "%.2f", n / f }'; }
fades() {  # fades <幀數>：開頭與結尾各 FADE 秒，dip 到深端色
    local d
    d=$(sec "$1")
    echo "fade=t=in:st=0:d=$FADE:color=$DIP,fade=t=out:st=$(awk -v d="$d" -v f="$FADE" 'BEGIN { print d - f }'):d=$FADE:color=$DIP"
}
# add <名稱> <幀數> <內容說明>：登記一段
add() {
    SEQ=$((SEQ + 1))
    local file
    file=$(printf '%02d-%s.mp4' "$SEQ" "$1")
    echo "file '$S/$file'" >> "$LIST"
    printf '%s\t%s\t%s\n' "${file%.mp4}" "$2" "$3" >> "$T/board.tsv"
    CUR=$S/$file
}
nframes() { ls $1 2>/dev/null | wc -l; }

# still <名稱> <png> <幀數> <說明>
still() {
    add "$1" "$3" "$4"
    "${FF[@]}" -loop 1 -framerate "$FPS" -i "$2" -vf "$(fades "$3"),format=yuv420p" -frames:v "$3" "${ENC[@]}" "$CUR"
}

# footage <名稱> <左 glob> <右 glob> <字幕 png> <起始幀> <間隔> <說明> [裁切 寬:高:x:y] [最多幀數]
# 左右兩串實機影格各 640 × 480，以 1:1 放在 (0, 80)、(640, 80)，右上角是遊戲幀號讀數。給了裁切就從畫布裁一塊，
# 最近鄰放大回 640 × 480；給了最多幀數就只用排序後的前幾張。
footage() {
    local name=$1 lg=$2 rg=$3 subp=$4 f0=$5 step=$6 crop=${8:-} max=${9:-} n nr pre=""
    n=$(nframes "$lg")
    nr=$(nframes "$rg")
    [[ $n -gt 0 && $n -eq $nr ]] || { echo "$name：左 $n 張、右 $nr 張，數量不符" >&2; exit 1; }
    [[ -z $max ]] || (( n <= max )) || n=$max
    [[ -z $crop ]] || pre="crop=$crop,scale=640:480:flags=neighbor,"
    add "$name" "$n" "$7"
    cat > "$T/fg.txt" <<EOF
[1:v]${pre}format=rgb24[l];[2:v]${pre}format=rgb24[r];
[0:v][l]overlay=0:80:shortest=1[a];
[a][r]overlay=640:80:shortest=1[b];
[b]drawbox=x=639:y=80:w=2:h=480:color=$DIM:t=fill[c];
[c][3:v]overlay=0:560:shortest=1[d];
[d]drawtext=fontfile=$FONTFILE_MONO:text='FRAME %{eif\:n*$step+$f0\:d\:5}':x=w-tw-28:y=30:fontsize=22:fontcolor=$TEXT,$(fades "$n"),format=yuv420p[v]
EOF
    "${FF[@]}" -loop 1 -framerate "$FPS" -i "$A/split-base.png" \
        -framerate "$FPS" -pattern_type glob -i "$lg" -framerate "$FPS" -pattern_type glob -i "$rg" \
        -loop 1 -framerate "$FPS" -i "$subp" \
        -/filter_complex "$T/fg.txt" -map "[v]" -frames:v "$n" "${ENC[@]}" "$CUR"
}

# music <名稱> <cpp|rs> <wav> <字幕 png> <幀數> <說明>
# 兩邊放同一幀的戰場畫面，播放中的一邊框線加亮、疊上即時波形，另一邊壓暗。波形先混成單聲道、加 6 dB 只為看得清楚，
# draw=full 讓每條線都是滿色（預設的 scale 會依取樣數與聲道數把顏色調暗）。聲音在最後鋪配樂時放進同一個時間點。
music() {
    local name=$1 side=$2 wav=$3 subp=$4 n=$5 ax ix col dur
    add "$name" "$n" "$6"
    dur=$(sec "$n")
    if [[ $side == cpp ]]; then ax=0; ix=640; col=$AMBER; else ax=640; ix=0; col=$ACCENT; fi
    cat > "$T/mg.txt" <<EOF
[0:v][1:v]overlay=0:80[a];
[a][2:v]overlay=640:80[b];
[b]drawbox=x=$ix:y=80:w=640:h=480:color=black@0.72:t=fill,drawbox=x=$ax:y=80:w=640:h=480:color=black@0.35:t=fill,drawbox=x=$ax:y=80:w=640:h=480:color=$col:t=5,drawbox=x=639:y=80:w=2:h=480:color=$DIM:t=fill[c];
[4:a]atrim=0:$dur,asetpts=PTS-STARTPTS,aformat=channel_layouts=mono,volume=6dB,showwaves=s=600x260:mode=cline:rate=$FPS:scale=sqrt:draw=full:colors=$col,format=rgba[w];
[c][w]overlay=$((ax + 20)):190:shortest=1[d];
[d][3:v]overlay=0:560,$(fades "$n"),format=yuv420p[v]
EOF
    "${FF[@]}" -loop 1 -framerate "$FPS" -i "$A/split-base-music.png" \
        -loop 1 -framerate "$FPS" -i "$T/music-l.png" -loop 1 -framerate "$FPS" -i "$T/music-r.png" \
        -loop 1 -framerate "$FPS" -i "$subp" -i "$wav" \
        -/filter_complex "$T/mg.txt" -map "[v]" -frames:v "$n" "${ENC[@]}" "$CUR"
}

# clip <名稱> <mp4> <字幕 png> <說明>：Android 錄影整段，縮到 1064 × 478 放在底圖的 (108, 80)
clip() {
    local name=$1 src=$2 subp=$3 n
    n=$(awk -v d="$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$src")" -v f="$FPS" 'BEGIN { print int(d * f) }')
    add "$name" "$n" "$4"
    "${FF[@]}" -loop 1 -framerate "$FPS" -i "$A/android-base.png" -i "$src" -loop 1 -framerate "$FPS" -i "$subp" \
        -filter_complex "[1:v]fps=$FPS,scale=1064:478:flags=lanczos,tpad=stop=-1:stop_mode=clone,format=rgb24[v1];[0:v][v1]overlay=108:80[a];[a][2:v]overlay=0:560,$(fades "$n"),format=yuv420p[v]" \
        -map "[v]" -frames:v "$n" "${ENC[@]}" "$CUR"
}

# ---------- 分鏡 ----------
MUSIC_LEN=215        # 每邊 8.6 秒
magick "$C/sync/cpp/g/f02790.png.ppm" "$T/music-l.png"
cp "$C/sync/rs/g/f02790.png" "$T/music-r.png"

still title "$A/card-title.png" $((PACE_TITLE * FPS)) "標題卡"
footage sync-menu "$C/sync/cpp/m/f*.png.ppm" "$C/sync/rs/m/f*.png" "$A/sub-sync-menu.png" 2 2 \
    "同步並排：標題、主選單、地圖、簡報、隊伍、載入、進戰場（第 2 到 590 幀）"
footage sync-game "$C/sync/cpp/g/f*.png.ppm" "$C/sync/rs/g/f*.png" "$A/sub-sync-game.png" 2790 2 \
    "同步並排：置中、上下車、開槍、任務完成（第 2790 到 3270 幀）"
footage sync-fli "$C/sync/cpp/p/f*.png.ppm" "$C/sync/rs/p/f*.png" "$A/sub-sync-fli.png" 3272 2 \
    "同步並排：成功動畫到結算畫面（第 3272 到 3800 幀）"
still stat "$A/card-stat.png" 125 "數據卡：逐像素相同"
still diff "$A/card-diff.png" $((PACE_CARD * FPS)) "字卡：差異"
still debrief "$A/still-d1a.png" 112 "差異 1：結算畫面的中文列"
still debrief-zoom "$A/still-d1b.png" 112 "差異 1：放大兩倍"
still tint "$A/still-d2.png" 150 "差異 2：任務後主選單的中文色調"
still tint-debrief "$A/still-d2b.png" 125 "差異 2：失敗結算的標題近乎黑色"
# 第 3519 幀起按空白鍵進失敗動畫，只取第 3360 到 3516 幀；裁幹員倒地處 320 × 240 放大兩倍
footage suicide "$C/fail/cpp/k/f*.png.ppm" "$C/fail/rs/k/f*.png" "$A/sub-suicide.png" 3360 1 \
    "差異 3：開槍自盡的死亡動畫（第 3360 到 3516 幀，放大兩倍、0.5 倍速）" 320:240:300:180 157
MUSIC_AT=$(awk -F'\t' '{ s += $2 } END { print s }' "$T/board.tsv")
music music-cpp cpp "$C/audio/cpp-game.wav" "$A/sub-music-cpp.png" "$MUSIC_LEN" "差異 4：配樂，C++ libADLMIDI 8.6 秒"
music music-rs rs "$C/audio/rs-game.wav" "$A/sub-music-rs.png" "$MUSIC_LEN" "差異 4：配樂，Rust fs-opl 8.6 秒"
still rust "$A/card-rust.png" $((PACE_CARD * FPS)) "字卡：Rust 版自有"
still profiles "$A/still-profiles.png" $((PACE_STILL * FPS)) "三種顯示設定檔"
still platforms "$A/still-platforms.png" $((PACE_STILL * FPS)) "四平台"
clip android-menu "$C/android/menu.mp4" "$A/sub-android-menu.png" "Android 觸控：選單到戰場（模擬器錄影）"
clip android-battle "$C/android/battle.mp4" "$A/sub-android-battle.png" "Android 觸控：戰場（模擬器錄影）"
still lang "$A/still-lang.png" $((PACE_STILL * FPS)) "介面語言：繁中、英文、日文、簡中"
still end "$A/card-end.png" $((PACE_TITLE * FPS)) "結尾卡"

# ---------- 串接 ----------
TOTAL=$(awk -F'\t' '{ s += $2 } END { print s }' "$T/board.tsv")
DUR=$(sec "$TOTAL")
"${FF[@]}" -f concat -safe 0 -i "$LIST" -c copy "$T/silent.mp4"

# ---------- 配樂 ----------
# 全片配樂是 Rust 版錄到的第 1 關戰場音樂，從曲首連續播放、不循環（錄音 150 秒，不夠長就中止）。差異 4 的兩段改放 C++ 與 Rust 各自的錄音（同一首、從曲首起），
# 三者套同一個增益，讓兩版的音量差照實呈現；最後以 alimiter 壓在 -1 dBFS 以下。
T1=$(sec "$MUSIC_AT")
LM=$(sec "$MUSIC_LEN")
REST=$(awk -v d="$DUR" -v t="$T1" -v l="$LM" 'BEGIN { printf "%.3f", d - t - 2 * l }')
MEAN=$(ffmpeg -hide_banner -nostats -i "$C/audio/rs-game.wav" -af volumedetect -f null - 2>&1 | awk '/mean_volume/ { print $5 }')
GAIN=$(awk -v m="$MEAN" 'BEGIN { printf "%.1f", -17 - m }')
BGM_LEN=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$C/audio/rs-game.wav")
if awk -v b="$BGM_LEN" -v d="$DUR" -v l="$LM" 'BEGIN { exit !(b < d - 2 * l) }'; then
    echo "rs-game.wav 只有 $BGM_LEN 秒，不夠鋪 $DUR 秒的片子（capture.sh audio 重錄）" >&2; exit 1
fi
cat > "$T/ag.txt" <<EOF
[1:a]aresample=44100,volume=${GAIN}dB,asplit=2[b1][b2];
[b1]atrim=0:$T1,asetpts=PTS-STARTPTS,afade=t=in:st=0:d=2,afade=t=out:st=$(awk -v t="$T1" 'BEGIN { print t - 0.8 }'):d=0.8[p1];
[2:a]aresample=44100,volume=${GAIN}dB,atrim=0:$LM,asetpts=PTS-STARTPTS,afade=t=in:st=0:d=0.15,afade=t=out:st=$(awk -v l="$LM" 'BEGIN { print l - 0.5 }'):d=0.5[p2];
[3:a]aresample=44100,volume=${GAIN}dB,atrim=0:$LM,asetpts=PTS-STARTPTS,afade=t=in:st=0:d=0.15,afade=t=out:st=$(awk -v l="$LM" 'BEGIN { print l - 0.5 }'):d=0.5[p3];
[b2]atrim=$T1:$(awk -v t="$T1" -v r="$REST" 'BEGIN { print t + r }'),asetpts=PTS-STARTPTS,afade=t=in:st=0:d=0.8,afade=t=out:st=$(awk -v r="$REST" 'BEGIN { print r - 3 }'):d=3[p4];
[p1][p2][p3][p4]concat=n=4:v=0:a=1,aformat=sample_rates=44100:channel_layouts=stereo,alimiter=limit=0.89:level=false,apad,atrim=0:$DUR[a]
EOF
"${FF[@]}" -i "$T/silent.mp4" -i "$C/audio/rs-game.wav" -i "$C/audio/cpp-game.wav" -i "$C/audio/rs-game.wav" \
    -/filter_complex "$T/ag.txt" -map 0:v -map "[a]" -c:v copy -c:a aac -b:a 192k -movflags +faststart "$O/$OUT_NAME"

# ---------- 分鏡表、驗收 ----------
awk -F'\t' -v f="$FPS" 'BEGIN { OFS = "\t"; print "段落", "起", "迄", "秒數", "內容" }
    { s = t / f; t += $2; printf "%s\t%.2f\t%.2f\t%.2f\t%s\n", $1, s, t / f, $2 / f, $3 }' "$T/board.tsv" > "$O/storyboard.tsv"
{
    echo "分鏡總長 $DUR 秒（$TOTAL 幀）、配樂增益 ${GAIN} dB（rs-game.wav 平均 $MEAN dB）、差異 4（配樂）從 $T1 秒開始"
    for st in v:0 a:0; do
        echo "$st $(ffprobe -v error -select_streams "$st" -show_entries stream=codec_name,width,height,r_frame_rate,sample_rate,duration -of compact=p=0 "$O/$OUT_NAME")"
    done
    ffmpeg -hide_banner -nostats -i "$O/$OUT_NAME" -map 0:a -af volumedetect -f null - 2>&1 | grep -E "mean_volume|max_volume"
} > "$O/check.txt"
cat "$O/check.txt"

# contact sheet：8 個時間點，各取分鏡中段
mapfile -t PICK < <(awk -F'\t' -v f="$FPS" '{ s = t / f; t += $2; mid[NR] = s + $2 / f / 2; name[NR] = $1 }
    END { split("1 3 7 11 13 16 18 19", k, " "); for (i = 1; i <= 8; i++) printf "%.2f %s\n", mid[k[i]], name[k[i]] }' "$T/board.tsv")
args=()
for p in "${PICK[@]}"; do
    t=${p%% *}
    "${FF[@]}" -ss "$t" -i "$O/$OUT_NAME" -frames:v 1 "$T/cs-$t.png"
    args+=(-label "${t}s ${p#* }" "$T/cs-$t.png")
done
montage "${args[@]}" -tile 4x2 -geometry 640x360+6+6 -background "#000000" -fill white -pointsize 20 "$O/contact-sheet.png"
echo "完成：$O/$OUT_NAME"
