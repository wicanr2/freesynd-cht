#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 推廣片第二段：素材。背景、字卡、左右分割的框架層、字幕條，以及靜止段落的整張畫面（1280 × 720 PNG）。
# 在 freesynd-rs-video 容器內執行，由 make.sh 呼叫：
#   掛載 /tools（rust/tools/promo，唯讀）、/cap（capture.sh 的輸出，唯讀）、/work（輸出到 /work/assets）
#   bash /tools/assets.sh [theme-check]
# 字幕的數字（AE 為 0 的張數）讀 /cap/sync/ae.txt。實機畫面一律以最近鄰放大，不重繪任何遊戲美術。
set -euo pipefail
# shellcheck source=theme.sh
source /tools/theme.sh
A=/work/assets
T=/tmp/promo-assets
mkdir -p "$A" "$T"
C=/cap

if [[ "${1:-}" == theme-check ]]; then
    for f in m/f00330 m/f00500 g/f02800; do
        echo "== $f"
        magick "$C/sync/cpp/$f.png.ppm" -resize 100x100 -colors 8 -depth 8 -format %c histogram:info:- | sort -rn | head -4
        magick "$C/sync/cpp/$f.png.ppm" -format %c histogram:info:- | sort -rn | awk '{print $1, $3}' | head -20 | tr '\n' ' '
        echo
    done
    exit 0
fi

# ---------- 文字 ----------
# text <輸出> <字型> <點數> <顏色> <文字> [最大寬]：透明底單行字，超過最大寬就中止（避免字幕被裁）
text() {
    local out=$1 font=$2 size=$3 color=$4 s=$5 max=${6:-1220} w
    printf '%s' "$s" > "$T/text.txt"
    magick -background none -font "$font" -pointsize "$size" -fill "$color" label:@"$T/text.txt" -trim +repage "$out"
    w=$(magick identify -format %w "$out")
    if (( w > max )); then echo "文字太寬（$w > $max）：$s" >&2; exit 1; fi
}

# glow <檔>：在字的下面加一層同色模糊光暈（磷光）
glow() {
    magick "$1" -bordercolor none -border 16 \( +clone -blur 0x7 \) +swap -background none -layers merge +repage "$1"
}

# ---------- 背景 ----------
magick -size 1x3 xc:none -fill "#00000060" -draw "point 0,2" "$T/sl.png"
magick -size "${W}x${H}" tile:"$T/sl.png" "$A/scanlines.png"

# bg <輸出> [實機畫面]：深端色底，中央疊淺端色的放射光，掃描線，HUD 四角括號。給了實機畫面就以它當底：
# 最近鄰放大兩倍、裁中央 1280 × 720，再疊 68% 深端色壓暗
bg() {
    local base=(-size "${W}x${H}" xc:"$BG_DEEP")
    if [[ -n "${2:-}" ]]; then
        base=("$2" -filter point -resize 200% -gravity center -crop "${W}x${H}+0+0" +repage -gravity NorthWest
              -fill "$BG_DEEP" -colorize 68%)
    fi
    magick "${base[@]}" \
        \( -size "${W}x${H}" radial-gradient:"$BG_LITE"-"$BG_DEEP" \) -compose blend -define compose:args=35 -composite \
        "$A/scanlines.png" -compose over -composite \
        -fill none -stroke "$ACCENT" -strokewidth 3 \
        -draw "polyline 28,80 28,28 80,28" -draw "polyline 1200,28 1252,28 1252,80" \
        -draw "polyline 28,640 28,692 80,692" -draw "polyline 1252,640 1252,692 1200,692" \
        PNG32:"$1"
}
bg "$A/bg.png"

# put <底圖> <圖層> <x> <y> [gravity]：就地疊上
put() { magick "$1" -colorspace sRGB "$2" -gravity "${5:-NorthWest}" -geometry "+$3+$4" -compose over -composite PNG32:"$1"; }

# ---------- 字卡 ----------
# card <輸出> <標題> <標題色> <副標> <底註> [實機畫面]：左對齊，標題前一條標題色的豎條；給了實機畫面就壓暗當底
card() {
    local out=$1 title=$2 tcolor=$3 sub=$4 foot=$5
    if [[ -n "${6:-}" ]]; then bg "$out" "$6"; else cp "$A/bg.png" "$out"; fi
    text "$T/c1.png" "$FONT_TITLE" 104 "$tcolor" "$title"
    glow "$T/c1.png"
    text "$T/c2.png" "$FONT_BODY" 42 "$TEXT" "$sub"
    text "$T/c3.png" "$FONT_MONO" 24 "$DIM" "$foot"
    magick "$out" -fill "$tcolor" -draw "rectangle 96,214 108,396" "$out"
    put "$out" "$T/c1.png" 112 190
    put "$out" "$T/c2.png" 132 345
    put "$out" "$T/c3.png" 132 600
}

# ---------- 左右分割的框架 ----------
# split_base <輸出> <左大標> <左小標> <右大標> <右小標>
# 上方 0 到 80 標籤列、中間 80 到 560 放兩張 640 × 480 畫布（compose 疊上）、下方 560 到 720 字幕列
split_base() {
    local out=$1
    magick -size "${W}x${H}" xc:"$BG_DEEP" "$A/scanlines.png" -compose over -composite "$out"
    magick "$out" -fill "$AMBER" -draw "rectangle 24,16 32,64" -fill "$ACCENT" -draw "rectangle 664,16 672,64" \
        -fill "$DIM" -draw "rectangle 0,78 1279,79" -draw "rectangle 0,560 1279,561" "$out"
    text "$T/l1.png" "$FONT_BODY" 30 "$AMBER" "$2" 560
    text "$T/l2.png" "$FONT_MONO" 17 "$DIM" "$3" 560
    text "$T/r1.png" "$FONT_BODY" 30 "$ACCENT" "$4" 560
    text "$T/r2.png" "$FONT_MONO" 17 "$DIM" "$5" 560
    put "$out" "$T/l1.png" 46 12
    put "$out" "$T/l2.png" 46 52
    put "$out" "$T/r1.png" 686 12
    put "$out" "$T/r2.png" 686 52
}
split_base "$A/split-base.png" "C++ 版" "FreeSynd 中文化・參考版只加腳本驅動" "Rust 版" "Rust remake・hd-crisp"
split_base "$A/split-base-music.png" "C++ 版：libADLMIDI" "bank 19・Nuked OPL3" "Rust 版：fs-opl" "依 AIL V2.14 原始碼・Nuked OPL3"

# sub <輸出> <第一行> <第二行> [第二行顏色]：字幕列（1280 × 160 透明）
sub() {
    local out=$1
    magick -size "${W}x160" xc:none PNG32:"$out"
    text "$T/s1.png" "$FONT_BODY" 34 "$TEXT" "$2"
    put "$out" "$T/s1.png" 40 26
    if [[ -n "${3:-}" ]]; then
        text "$T/s2.png" "$FONT_MONO" 22 "${4:-$ACCENT}" "$3"
        put "$out" "$T/s2.png" 40 96
    fi
}

# canvas <輸出> <來源>：把一張 dump（PNG 或 PPM）轉成 640 × 480 的 PNG
canvas() { magick "$2" -filter point -resize 640x480\! "$1"; }

# split_still <輸出> <左畫布> <右畫布> <字幕 png> [框線色]
split_still() {
    local out=$1
    cp "$A/split-base.png" "$out"
    put "$out" "$2" 0 80
    put "$out" "$3" 640 80
    magick "$out" -fill "$DIM" -draw "rectangle 639,80 640,559" "$out"
    put "$out" "$4" 0 560
}

# zoom <輸出> <來源> <x> <y>：從畫布裁 320 × 240，最近鄰放大兩倍
zoom() { magick "$2" -crop "320x240+$3+$4" +repage -filter point -resize 640x480\! "$1"; }

# mark <檔> <x> <y> <寬> <高>：在畫布上框出重點（ALERT 色 3 像素框）
mark() { magick "$1" -fill none -stroke "$ALERT" -strokewidth 3 -draw "rectangle $2,$3 $(($2 + $4)),$(($3 + $5))" "$1"; }

# ---------- AE 統計 ----------
ae_count() {  # ae_count <子目錄>：印出「相同張數/總張數」
    awk -v d="$1" 'NR > 1 { split($1, p, "/"); if (p[1] == d) { n++; if ($2 == "0") z++ } } END { printf "%d/%d", z, n }' "$C/sync/ae.txt"
}
AE_M=$(ae_count m)
AE_G=$(ae_count g)
AE_P=$(ae_count p)
P_SAME=${AE_P%/*}
P_DIFF=$((${AE_P#*/} - P_SAME))
echo "AE 為 0：選單 $AE_M、戰場 $AE_G、成功動畫到結算 $AE_P"

# ---------- 字卡 ----------
F=$C/sync
card "$A/card-title.png" "極道梟雄" "$ACCENT" "C++ 版與 Rust 版，同一份輸入並排對照" \
    "> FreeSynd 中文化 × Rust remake　Linux・Windows・macOS・Android" "$F/rs/g/f02800.png"
card "$A/card-stat.png" "AE = 0" "$ACCENT" "對拍腳本 01 到 07：100 張畫面與 C++ 逐像素相同" \
    "> 本片擷取：選單 ${AE_M}、戰場 ${AE_G}、成功動畫 ${P_SAME} 幀 AE = 0"
card "$A/card-diff.png" "差異" "$ALERT" "C++ 版原本的顯示錯誤與 bug，Rust 版修正" \
    "> 左邊是未套修正補丁 0005 到 0009 的 C++ 參考版"
card "$A/card-rust.png" "Rust 版自有" "$ACCENT" "一支程式、三種畫面、四個平台、四種語言" \
    "> docs/rust-remake/platforms.md"
card "$A/card-end.png" "極道梟雄 Rust remake" "$ACCENT" "原版遊戲資料由玩家自備" \
    "> GPL-3.0-or-later　畫面與音樂取自實機執行" "$F/rs/g/f03200.png"

# ---------- 同步段落的字幕 ----------
sub "$A/sub-sync-menu.png" "同一份輸入腳本、同一個亂數種子、每幀 20 毫秒" "逐像素比對：${AE_M} 幀 AE = 0（不同的像素數）"
sub "$A/sub-sync-game.png" "進入戰場：置中、上車、下車、開槍，兩邊每一幀都相同" "逐像素比對：${AE_G} 幀 AE = 0"
sub "$A/sub-sync-fli.png" "任務完成：成功動畫 ${P_SAME} 幀逐像素相同" "最後 ${P_DIFF} 幀是結算畫面，中文列的差異在下一段"
sub "$A/sub-suicide.png" "開槍自盡（Ctrl+D）：C++ 手持武器的幹員死後畫成站姿" "Rust 先處理死亡再播倒地動畫・放大兩倍、0.5 倍速" "$AMBER"
sub "$A/sub-music-cpp.png" "同一首戰場配樂、同一份原版音色庫 SAMPLE.OPL" "現在播放：C++ 版 libADLMIDI" "$AMBER"
sub "$A/sub-music-rs.png" "同一首戰場配樂、同一份原版音色庫 SAMPLE.OPL" "現在播放：Rust 版 fs-opl（AIL 的聲部配置與事件順序）"

# ---------- Android 觸控錄影的底圖與字幕 ----------
# 下方 560 起是字幕條，蓋掉背景的角框
magick "$A/bg.png" -fill "$BG_DEEP" -draw "rectangle 0,560 $W,$H" PNG32:"$A/android-base.png"
text "$T/ah.png" "$FONT_BODY" 30 "$ACCENT" "Android 版"
text "$T/as.png" "$FONT_MONO" 18 "$DIM" "模擬器錄影・2400×1080・觸控覆蓋層"
put "$A/android-base.png" "$T/ah.png" 108 24
put "$A/android-base.png" "$T/as.png" 290 34
sub "$A/sub-android-menu.png" "選單：畫面旁的大按鈕對應遊戲裡的小按鈕" "看地圖、讀簡報、選隊伍、進戰場・1.75 倍速"
sub "$A/sub-android-battle.png" "戰場：點地面移動、拖曳捲動、長按開火" "左側選幹員，右側暫停、武器、接續、開火"

# ---------- 差異的靜止畫面 ----------
canvas "$T/d1-c.png" "$F/cpp/p/f03800.png.ppm"
canvas "$T/d1-r.png" "$F/rs/p/f03800.png"
sub "$T/sub-d1.png" "結算畫面：C++ 把中文放大成 24 像素、列距 14，字疊在一起" "Rust 中文維持 12 像素，西文照常放大兩倍" "$AMBER"
split_still "$A/still-d1a.png" "$T/d1-c.png" "$T/d1-r.png" "$T/sub-d1.png"
zoom "$T/d1z-c.png" "$T/d1-c.png" 8 110
zoom "$T/d1z-r.png" "$T/d1-r.png" 8 110
sub "$T/sub-d1z.png" "放大兩倍：任務統計的十列" "C++ 中文版三個解析度分支都這樣；英文畫面兩邊相同" "$AMBER"
split_still "$A/still-d1b.png" "$T/d1z-c.png" "$T/d1z-r.png" "$T/sub-d1z.png"

canvas "$T/d2-c.png" "$F/cpp/s/f04520.png.ppm"
canvas "$T/d2-r.png" "$F/rs/s/f04520.png"
sub "$T/sub-d2.png" "任務結束後的主選單：C++ 中文沿用戰場最後一則提示的顏色" "Rust 畫完戰場文字就把中文字形的色彩調變還原" "$AMBER"
split_still "$A/still-d2.png" "$T/d2-c.png" "$T/d2-r.png" "$T/sub-d2.png"

canvas "$T/d2b-c.png" "$C/fail/cpp/d/f04900.png.ppm"
canvas "$T/d2b-r.png" "$C/fail/rs/d/f04900.png"
sub "$T/sub-d2b.png" "全隊陣亡後的結算：C++ 標題沿用提示的顏色，近乎黑色" "同一個錯誤；中文列的重疊同差異 1" "$AMBER"
split_still "$A/still-d2b.png" "$T/d2b-c.png" "$T/d2b-r.png" "$T/sub-d2b.png"

# ---------- Rust 自有：三種顯示設定檔 ----------
# tile <輸出> <來源> <寬> <高> <標題> <小字>：畫面縮到寬 × 高，下方兩行標籤
tile() {
    local out=$1 w=$3 h=$4
    magick "$2" -resize "${w}x${h}"\! -bordercolor "$ACCENT" -border 2 "$T/tile-img.png"
    text "$T/tile-1.png" "$FONT_BODY" 28 "$TEXT" "$5" "$w"
    text "$T/tile-2.png" "$FONT_MONO" 18 "$DIM" "$6" "$w"
    magick -size "$((w + 4))x$((h + 84))" xc:none PNG32:"$out"
    put "$out" "$T/tile-img.png" 0 0
    put "$out" "$T/tile-1.png" 4 "$((h + 14))"
    put "$out" "$T/tile-2.png" 4 "$((h + 54))"
}
P=$C/profiles
tile "$T/p1.png" "$P/classic/classic/030-brief.png" 384 288 "classic" "640×400 畫布，顯示成 4:3"
tile "$T/p2.png" "$F/rs/g/f02800.png" 384 288 "hd-crisp" "640×480，銳利縮放"
tile "$T/p3.png" "$P/smooth/run6s/015-centered.png" 384 288 "hd-smooth" "戰場 512×384，平滑縮放"
cp "$A/bg.png" "$A/still-profiles.png"
text "$T/ph.png" "$FONT_TITLE" 44 "$ACCENT" "一支程式，三種顯示設定檔"
put "$A/still-profiles.png" "$T/ph.png" 60 52
put "$A/still-profiles.png" "$T/p1.png" 38 150
put "$A/still-profiles.png" "$T/p2.png" 448 150
put "$A/still-profiles.png" "$T/p3.png" 858 150
sub "$T/sub-prof.png" "user.conf 的 display_profile 執行時切換" "C++ 版是三條分支各自編譯（640×400、640×480、1024×768）" "$DIM"
put "$A/still-profiles.png" "$T/sub-prof.png" 30 522

# ---------- Rust 自有：四平台 ----------
# info_tile <輸出> <寬> <高> <大字> <小字...>：沒有實機畫面的平台用文字方塊
info_tile() {
    local out=$1 w=$2 h=$3 big=$4 y=110 line
    shift 4
    magick -size "${w}x${h}" xc:"#0A2A00" "$A/scanlines.png" -gravity NorthWest -compose over -composite \
        -bordercolor "$DIM" -border 2 "$out"
    text "$T/it.png" "$FONT_TITLE" 40 "$ACCENT" "$big" "$w"
    put "$out" "$T/it.png" 0 40 North
    for line in "$@"; do
        text "$T/il.png" "$FONT_BODY" 20 "$TEXT" "$line" "$((w - 20))"
        put "$out" "$T/il.png" 0 "$y" North
        y=$((y + 34))
    done
}
PF=$C/platforms
tile "$T/f1.png" "$PF/linux/run4/020-gameplay.png" 288 216 "Linux AppImage" "Xvfb・mesa lavapipe"
tile "$T/f2.png" "$PF/windows/run4/020-gameplay.png" 288 216 "Windows zip" "Wine 9・Vulkan"
info_tile "$T/f3i.png" 288 216 "macOS" "universal .app" "x86_64 + arm64" "Mac 實機待驗"
tile "$T/f3.png" "$T/f3i.png" 288 216 "macOS" "osxcross 交叉編譯・靜態檢查"
# 錄影一格 20:9，上下補底色成 4:3
magick "$C/android/tile.png" -resize 288x -background "$BG_DEEP" -gravity center -extent 288x216 "$T/f4i.png"
tile "$T/f4.png" "$T/f4i.png" 288 216 "Android APK" "模擬器・arm64-v8a、x86_64"
cp "$A/bg.png" "$A/still-platforms.png"
text "$T/fh.png" "$FONT_TITLE" 44 "$ACCENT" "四個平台，同一份程式碼"
put "$A/still-platforms.png" "$T/fh.png" 60 52
put "$A/still-platforms.png" "$T/f1.png" 40 170
put "$A/still-platforms.png" "$T/f2.png" 346 170
put "$A/still-platforms.png" "$T/f3.png" 652 170
put "$A/still-platforms.png" "$T/f4.png" 958 170
PN=$(awk '$1 ~ /\.png$/ { n++ } END { print n + 0 }' "$PF/report.txt")
PZ=$(awk '$1 ~ /\.png$/ && $2 == "0" && $3 == "0" { n++ } END { print n + 0 }' "$PF/report.txt")
sub "$T/sub-plat.png" "AppImage 與 Windows zip 跑同一份腳本，畫布與開發版比對" "本片重跑：${PZ}/${PN} 張兩個封包都是 AE = 0（verify-desktop.sh 的做法）" "$DIM"
put "$A/still-platforms.png" "$T/sub-plat.png" 30 522

# ---------- Rust 自有：介面語言 ----------
L=$C/lang
tile "$T/g1.png" "$L/zh/lang/040-select.png" 288 216 "繁體中文" "language = 5"
tile "$T/g2.png" "$L/en/lang/040-select.png" 288 216 "English" "language = 4"
tile "$T/g3.png" "$L/ja/lang/040-select.png" 288 216 "日本語" "language = 6"
tile "$T/g4.png" "$L/sc/lang/040-select.png" 288 216 "简体中文" "language = 7"
cp "$A/bg.png" "$A/still-lang.png"
text "$T/gh.png" "$FONT_TITLE" 44 "$ACCENT" "介面語言"
put "$A/still-lang.png" "$T/gh.png" 60 52
put "$A/still-lang.png" "$T/g1.png" 40 170
put "$A/still-lang.png" "$T/g2.png" 346 170
put "$A/still-lang.png" "$T/g3.png" 652 170
put "$A/still-lang.png" "$T/g4.png" 958 170
sub "$T/sub-lang.png" "同一個隊伍選擇畫面，切換 user.conf 的 language" "日文與簡體中文是 Rust 版新增；另有法、德、義文" "$DIM"
put "$A/still-lang.png" "$T/sub-lang.png" 30 522

echo "素材完成：$(ls "$A" | wc -l) 個檔"
