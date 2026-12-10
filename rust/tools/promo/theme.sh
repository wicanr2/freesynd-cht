# SPDX-License-Identifier: GPL-3.0-or-later
# 推廣片設計 token。assets.sh、compose.sh 以 source 載入（freesynd-rs-video 容器內）。
#
# 色票萃取自本作實機畫面（capture.sh 的 cap/sync/cpp：m/f00330 簡報、m/f00500 載入畫面、g/f02800 戰場），方法：
#   magick <畫面> -resize 100x100 -colors 8 -depth 8 -format %c histogram:info:- | sort -rn   取深端、淺端
#   magick <畫面> -format %c histogram:info:- | sort -rn                                      取原色的強調色
# assets.sh theme-check 會重跑這兩條指令，印出目前畫面的結果以便核對。

THEME_NAME="綠磷光終端：黑綠底、螢光綠線、掃描線"

# 簡報與選單的底色（像素數最多且最暗）與次深的綠
BG_DEEP="#051A00"
BG_LITE="#154F05"
# 選單框線的螢光綠（原色像素數前 20 名中飽和度最高）
ACCENT="#60FF25"
# 畫面上最亮的非白文字色
TEXT="#DFFFFF"
# 次要文字：戰場面板的淺綠
DIM="#82AA34"
# 戰場文字的黃（C++ 標籤）、戰場紅（標示錯誤處）
AMBER="#E3DB28"
ALERT="#FF3C08"

# 字型：科幻、賽博題材用無襯線；標題用 Black 字重，讀數與標籤用等寬
FONT_TITLE="Noto-Sans-CJK-TC-Black"
FONT_BODY="Noto-Sans-CJK-TC-Medium"
FONT_MONO="Noto-Sans-Mono-CJK-TC-Bold"
# ffmpeg drawtext 的幀號讀數
FONTFILE_MONO="/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"

# 節奏（秒）：實機影格照遊戲速度播放（25 fps 對應每 2 幀 dump 一次）。章節字卡 3 秒、標題與結尾 8 秒、
# Rust 自有的格狀畫面 8 秒；差異的靜止畫面依字幕長短 4.5 到 6 秒，在 compose.sh 個別給
PACE_CARD=3
PACE_TITLE=8
PACE_STILL=8

# 版面母題：CRT 掃描線（每 3 像素一條）、HUD 四角括號、等寬讀數、左右分割的中線
MOTIF="crt-scanline hud-bracket mono-readout split-divider"

# 轉場 dip 色用深端色
DIP="$BG_DEEP"

W=1280
H=720
FPS=25
