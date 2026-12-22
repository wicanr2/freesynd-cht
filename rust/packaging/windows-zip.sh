#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 極道梟雄 Rust remake 的 Windows x64 zip（x86_64-pc-windows-gnu 交叉編譯）。
#
# 用法：rust/packaging/windows-zip.sh [--with-data <原版資料目錄>] [--name <ASCII 名稱>]
#
# 包內檔名一律 ASCII（繁中 Windows 的解壓工具會把無 UTF-8 旗標的中文檔名當 CP950，
# 解出亂碼或直接略過）。中文只放在檔案內容：
#   PLAY-ZHTW.bat   CP950、CRLF、無 BOM，開頭 chcp 950
#   README-CHT.txt  UTF-8 with BOM、CRLF
#   play-wine.sh    Linux 以 Wine 啟動，LF
# 啟動器帶 -i . -u .，設定與存檔留在遊戲資料夾，路徑為相對 ASCII。
#
# --with-data：把玩家自有的原版資料放進 synd-data/，只供個人使用，不得散布。
# 沒給時，玩家把原版資料檔放進解開後的 synd-data/ 資料夾。
#
# 輸出：<freesynd-cht 上一層>/.rs-cache/dist/<名稱>-win64.zip
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUST=$(cd "$HERE/.." && pwd)
ROOT=$(cd "$RUST/.." && pwd)
MAIN=$(dirname "$(cd "$ROOT" && cd "$(git rev-parse --git-common-dir)" && pwd)")
CACHE=${FSR_CACHE:-$(cd "$MAIN/.." && pwd)/.rs-cache}
NAME="FreeSynd-ZHTW-rust"
WITH_DATA=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --with-data) WITH_DATA=$(cd "$2" && pwd); shift 2 ;;
        --name) NAME=$2; shift 2 ;;
        *) echo "未知參數：$1" >&2; exit 2 ;;
    esac
done
[[ "$NAME" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "--name 只能用 ASCII 英數與 ._-" >&2; exit 2; }

"$RUST/docker/cargo.sh" --tgt win build --release --target x86_64-pc-windows-gnu -p freesynd
EXE="$CACHE/target-win/x86_64-pc-windows-gnu/release/freesynd.exe"
test -f "$EXE" || { echo "找不到 $EXE" >&2; exit 1; }

OUT="$CACHE/dist"
STAGE="$CACHE/win-stage"
mkdir -p "$OUT"
rm -rf "$STAGE" && mkdir -p "$STAGE/in"
cp "$EXE" "$STAGE/in/freesynd.exe"

# 1. 檢查 exe 匯入的 DLL：只允許 Windows 系統 DLL（Rust 的 windows-gnu 靜態連結 libgcc）。
#    combase.dll 由 windows-core 0.62 匯入（CoCreateFreeThreadedMarshaler、CoTaskMemFree），Windows 8 起內建；
#    Rust 的 x86_64-pc-windows-gnu 目標本身就要求 Windows 10 以上。
timeout -s KILL 300 docker run --rm --network none \
    -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 64 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -v "$STAGE/in":/in:ro freesynd-rs-build:latest \
    sh -c 'x86_64-w64-mingw32-objdump -p /in/freesynd.exe | awk "/DLL Name:/{print \$3}" | sort -u' > "$STAGE/dlls.txt"
echo "== 匯入的 DLL：$(tr '\n' ' ' < "$STAGE/dlls.txt")"
if grep -viE '^(kernel32|user32|gdi32|ntdll|advapi32|ole32|oleaut32|shell32|ws2_32|bcrypt|bcryptprimitives|userenv|uxtheme|dwmapi|imm32|winmm|opengl32|setupapi|cfgmgr32|propsys|msvcrt|api-ms-win-[a-z0-9-]+|comctl32|d3d12|dxgi|d3dcompiler_47|dcomp|version|hid|powrprof|winspool|comdlg32|shlwapi|crypt32|secur32|synchronization|mmdevapi|avrt|ksuser|combase)\.dll$' "$STAGE/dlls.txt"; then
    echo "有非系統 DLL，需要一起打包（見上列）" >&2
    exit 1
fi

DATA_MOUNT=()
if [[ -n "$WITH_DATA" ]]; then
    test -d "$WITH_DATA" || { echo "原版資料目錄不存在：$WITH_DATA" >&2; exit 2; }
    DATA_MOUNT=(-v "$WITH_DATA":/synddata:ro)
fi

# 2. 組包並寫 zip；編碼與換行在同一支 python 內一次寫對，寫完立即自檢。腳本從 stdin 餵入，docker 要帶 -i。
timeout -s KILL 600 docker run --rm -i --network none \
    -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 64 \
    --log-opt max-size=10m --log-opt max-file=3 \
    -e NAME="$NAME" -e WITH_DATA="${WITH_DATA:+1}" \
    -v "$STAGE/in":/in:ro -v "$RUST/assets":/assets:ro -v "$OUT":/out \
    "${DATA_MOUNT[@]}" \
    ghcr.io/astral-sh/uv:python3.12-bookworm-slim python3 -I - <<'PY'
import os, zipfile
from pathlib import Path

name = os.environ["NAME"]
with_data = os.environ.get("WITH_DATA") == "1"
top = name
out = Path("/out") / f"{name}-win64.zip"

bat = """@echo off
chcp 950 >nul
cd /d "%~dp0"
if not exist "synd-data\\HSPR-0.DAT" (
  echo 找不到原版遊戲資料。請把 Syndicate 原版的資料檔放進 synd-data 資料夾。
  pause
  exit /b 1
)
start "" freesynd.exe -i . -u .
"""
readme = """極道梟雄（Syndicate 1993）繁體中文版，Rust remake，Windows x64

啟動
  Windows：雙擊 PLAY-ZHTW.bat
  Linux 以 Wine 執行：./play-wine.sh

原版遊戲資料
  本程式不含原版遊戲資料。請把你自有的 Syndicate 原版資料檔（HSPR-0.DAT、MISS01.DAT 等）
  放進 synd-data 資料夾。

設定與存檔
  user.conf 與存檔都在本資料夾。display_profile 可設 classic、hd-crisp、hd-smooth。
  language 可設 0（跟隨系統）、4 英文、5 繁體中文、6 日文、7 簡體中文。

授權
  程式以 GPL-3.0-or-later 發布，移植自 FreeSynd。原版遊戲資料的著作權屬原權利人。
"""
wine = """#!/usr/bin/env bash
# 以 Wine 啟動，設定與存檔放本資料夾。
# 繪圖改走 Vulkan：Wine 9 的 d3d12 沒有實作 D3DCompile，wgpu 的 DX12 後端會在建立裝置時失敗。
cd "$(dirname "$(readlink -f "$0")")"
export WGPU_BACKEND="${WGPU_BACKEND:-vulkan}"
exec wine freesynd.exe -i . -u . "$@"
"""
ini = "freesynd_data_dir = data\ndata_dir = synd-data\ntime_for_click = 80\n"
conf = ("fullscreen = 0\nplay_intro = 1\ntest_data = 0\nsound_volume = 100\n"
        "scale_factor = 0\nlanguage = 5\ndisplay_profile = hd-crisp\n")

def crlf(s):
    return s.replace("\r\n", "\n").replace("\n", "\r\n")

with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.write("/in/freesynd.exe", f"{top}/freesynd.exe")
    # 日文與簡中的任務簡報譯文是玩家自備、只供個人使用的內容，沒給 --with-data 的包不收
    private = {Path("/assets/lang/japanese"), Path("/assets/lang/chinese-cn")}
    for p in sorted(Path("/assets").rglob("*")):
        if p.is_file() and (with_data or p.parent not in private):
            z.write(p, f"{top}/data/{p.relative_to('/assets').as_posix()}")
    if with_data:
        for p in sorted(Path("/synddata").rglob("*")):
            if p.is_file():
                z.write(p, f"{top}/synd-data/{p.relative_to('/synddata').as_posix()}")
    else:
        z.writestr(f"{top}/synd-data/", b"")
    z.writestr(f"{top}/PLAY-ZHTW.bat", crlf(bat).encode("cp950"))
    z.writestr(f"{top}/README-CHT.txt", b"\xef\xbb\xbf" + crlf(readme).encode("utf-8"))
    info = zipfile.ZipInfo(f"{top}/play-wine.sh")
    info.external_attr = 0o100755 << 16
    z.writestr(info, wine.encode("utf-8"))
    z.writestr(f"{top}/freesynd.ini", crlf(ini).encode("ascii"))
    z.writestr(f"{top}/user.conf", crlf(conf).encode("ascii"))

# 自檢
with zipfile.ZipFile(out) as z:
    for i in z.infolist():
        assert all(ord(c) < 128 for c in i.filename) or i.flag_bits & 0x800, i.filename
    raw = z.read(f"{top}/PLAY-ZHTW.bat")
    raw.decode("cp950")
    assert not raw.startswith(b"\xef\xbb\xbf")
    assert raw.count(b"\r\n") == raw.count(b"\n")
    raw = z.read(f"{top}/README-CHT.txt")
    assert raw[:3] == b"\xef\xbb\xbf" and raw.count(b"\r\n") == raw.count(b"\n")
    print(f"{out.name}: {len(z.infolist())} 項，{out.stat().st_size} 位元組，編碼自檢通過")
PY
rm -rf "$STAGE"
