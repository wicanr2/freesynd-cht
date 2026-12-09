# SPDX-License-Identifier: GPL-3.0-or-later
# music-volume.sh 在 freesynd-build 容器內執行的部分：Xvfb 下啟動 C++ 參考版走到第 1 關戰場，錄音 8 秒，
# 按音樂音量鍵（MODE=vol：Shift+- 十次；MODE=f9：F9 一次），再錄 8 秒。標記檔記下各時間點的錄音檔大小。
set -uo pipefail
mkdir -p /tmp/conf /tmp/saves
printf 'freesynd_data_dir = /fsdata\ndata_dir = /synddata\n' > /tmp/conf/freesynd.ini
printf 'fullscreen = 0\nplay_intro = 0\ntest_data = 0\nlanguage = 5\nsave_data_dir = /tmp/saves\n' > /tmp/conf/user.conf
Xvfb :99 -screen 0 1600x1000x24 -nolisten tcp 2>/dev/null & XVFB=$!
trap "kill $XVFB 2>/dev/null" EXIT
export DISPLAY=:99
sleep 1
SDL_AUDIODRIVER=disk SDL_DISKAUDIOFILE=/out/audio.raw FSR_ORACLE_RAND_SEED=1 FSR_ORACLE_MT_SEED=1 \
  /cpp/game/freesynd -i /tmp/conf -u /tmp/conf > /out/game.log 2>&1 &
GAME=$!
for _ in $(seq 1 40); do sleep 0.5; WIN=$(xdotool search --onlyvisible --pid "$GAME" 2>/dev/null | head -1); [ -n "$WIN" ] && break; done
eval "$(xdotool getwindowgeometry --shell "$WIN")"
xdotool windowfocus --sync "$WIN" 2>/dev/null || xdotool windowfocus "$WIN"
px() { echo $((X + (2 * $1 + 1) * WIDTH / 1280)) $((Y + (2 * $2 + 1) * HEIGHT / 800)); }
click() { xdotool mousemove $(px $1 $2); sleep 0.1; xdotool click 1; }
mark() { echo "$1 $(date +%s.%N) $(stat -c %s /out/audio.raw)" >> /out/marks.txt; }
sleep 3; xdotool key space; sleep 3
xdotool key F2; sleep 4
click 80 358; sleep 4        # 地圖 → 簡報
click 80 358; sleep 4        # 簡報 → 隊伍
click 80 358; sleep 10       # 接受 → 載入 → 戰場
import -window root /out/gameplay.png
mark before
sleep 8
mark presses
if [ "${MODE:-vol}" = f9 ]; then xdotool key F9; sleep 0.5; else for i in $(seq 1 10); do xdotool key shift+minus; sleep 0.3; done; fi
mark after
sleep 8
mark end
import -window root /out/end.png
kill -TERM $GAME; wait $GAME 2>/dev/null
