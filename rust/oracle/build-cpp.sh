#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# 在 freesynd-build 映像內，從 C++ repo 的 commit 6f34330 建 C++ 參考版與 dump 工具（oracle_dump）。
# 原始碼副本套上 cpp/patches/*.patch（對拍用的亂數種子補丁），C++ repo 本身不動。
#
# 用法：rust/oracle/build-cpp.sh [--asan] [--game]
#   --asan   另外建一份 AddressSanitizer 版（build-asan/，帶 -fsanitize-recover=address），run-dump.sh --asan 用它找越界讀取。
#   --game   另外建遊戲本體 build/game/freesynd（menu-pixels.sh 用）。對拍補丁只影響亂數種子與戰場動畫，不影響選單畫面。
#
# 環境變數：
#   CPP_REPO       C++ repo，預設 <syndicates>/freesynd。只讀，只用 git archive 取原始碼。
#   ORACLE_COMMIT  要建的 commit，預設 6f34330。HD 分支的畫面對照用 hd/640x480（另設 ORACLE_CACHE，見 menu-pixels.sh）
#   ORACLE_CACHE   建置根目錄，預設 <syndicates>/.rs-cache/cpp-oracle
#   BUILD_IMAGE    建置映像，預設 freesynd-build:latest（沿用既有映像，不新建）
#   CONAN_REFRESH  設 1 強制重跑 conan install（需要網路）
#   ORACLE_PATCHES 只套列出的補丁，以空白分隔的編號，例如 "0001 0003 0004"。預設套 cpp/patches/ 全部。
#                  推廣片拍 C++ 原本的錯誤時用（rust/tools/promo/capture.sh），對拍一律用預設
#   FSR_CPUS / FSR_MEM / FSR_TIMEOUT  資源與時間上限，預設 4 / 8g / 3600 秒
#
# 輸出：
#   $ORACLE_CACHE/src/          git archive 解開的原始碼加對拍補丁（.oracle-patches 記補丁的 SHA-256；建置時 configure_file 會寫入 game/version.h）
#   $ORACLE_CACHE/conan-home/   conan 快取
#   $ORACLE_CACHE/conan-out/    CMakeDeps 產生的 find 檔
#   $ORACLE_CACHE/build/        Release 建置，dump 工具在 build/oracle/oracle_dump
#   $ORACLE_CACHE/build-asan/   --asan 的建置
#
# 網路：只有 conan install（下載 cli11、crcpp、utfcpp 三個純標頭套件）開 bridge，其餘一律 --network none。
set -euo pipefail

COMMIT=${ORACLE_COMMIT:-6f34330}
HERE=$(cd "$(dirname "$0")" && pwd)
# 主 repo 的上一層。worktree 內執行時以 git common dir 找回主 repo（與 rust/docker/cargo.sh 相同）。
MAIN=$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")
SYNDICATES=$(cd "$MAIN/.." && pwd)
CPP_REPO=${CPP_REPO:-$SYNDICATES/freesynd}
CACHE=${ORACLE_CACHE:-$SYNDICATES/.rs-cache/cpp-oracle}
IMAGE=${BUILD_IMAGE:-freesynd-build:latest}
CPUS=${FSR_CPUS:-4}
MEM=${FSR_MEM:-8g}
TMO=${FSR_TIMEOUT:-3600}

ASAN=0
GAME=0
for a in "$@"; do
    case "$a" in
        --asan) ASAN=1 ;;
        --game) GAME=1 ;;
        *) echo "未知參數 $a" >&2; exit 2 ;;
    esac
done

test -d "$CPP_REPO/.git" || { echo "找不到 C++ repo：$CPP_REPO" >&2; exit 2; }
FULL=$(git -C "$CPP_REPO" rev-parse --verify "$COMMIT^{commit}")
echo "C++ 參考版 commit：$FULL"

mkdir -p "$CACHE/conan-home" "$CACHE/conan-out" "$CACHE/conan-req" "$CACHE/home"

# --- 1. 取原始碼（唯讀 git archive，不碰 C++ repo 的工作樹與分支）---
# cpp/patches/*.patch 是對拍用補丁（固定亂數種子），只套在這份副本。補丁內容變了就重新解開再套。
SRC=$CACHE/src
shopt -s nullglob
PATCHES=("$HERE"/cpp/patches/*.patch)
if [[ -n "${ORACLE_PATCHES:-}" ]]; then
    PATCHES=()
    for n in $ORACLE_PATCHES; do
        m=("$HERE"/cpp/patches/"$n"-*.patch)
        [[ ${#m[@]} -eq 1 ]] || { echo "ORACLE_PATCHES 的 $n 要剛好對到一個補丁" >&2; exit 2; }
        PATCHES+=("${m[0]}")
    done
fi
shopt -u nullglob
PATCH_SUM=$(cat "${PATCHES[@]}" /dev/null | sha256sum | cut -d' ' -f1)
NEED_PATCH=0
if [[ "$(cat "$SRC/.oracle-commit" 2>/dev/null || true)" != "$FULL" ||
      "$(cat "$SRC/.oracle-patches" 2>/dev/null || true)" != "$PATCH_SUM" ]]; then
    rm -rf "${SRC:?}"
    mkdir -p "$SRC"
    git -C "$CPP_REPO" archive "$FULL" | tar -x -C "$SRC"
    echo "$FULL" > "$SRC/.oracle-commit"
    echo "已解開原始碼到 $SRC"
    NEED_PATCH=1
fi

# --- 1b. libADLMIDI 原始碼 ---
# C++ 參考版的 engine/extern 用 FetchContent 從 GitHub 抓固定 commit 的 libADLMIDI。
# 建置階段不開網路，所以先備好同一個 commit 的原始碼，設 FETCHCONTENT_SOURCE_DIR_LIBADL 讓它不再下載。
# 來源優先序：已備好的 $CACHE/libadl-src > LIBADL_REPO（本機已有的 clone，只讀 git archive）。
# 兩者都沒有時只有在 ORACLE_ALLOW_NET_FETCH=1 才會開網路 clone。
PIN=$(grep -oE 'GIT_TAG +[0-9a-f]{40}' "$SRC/engine/extern/CMakeLists.txt" | awk '{print $2}')
test -n "$PIN" || { echo "讀不到 libADLMIDI 的固定 commit" >&2; exit 2; }
LIBADL_SRC=$CACHE/libadl-src
LIBADL_REPO=${LIBADL_REPO:-$CPP_REPO/build/docker-linux-x64-release/_deps/libadl-src}
if [[ "$(cat "$LIBADL_SRC/.oracle-commit" 2>/dev/null || true)" != "$PIN" ]]; then
    rm -rf "${LIBADL_SRC:?}"
    mkdir -p "$LIBADL_SRC"
    if git -c safe.directory='*' -C "$LIBADL_REPO" cat-file -e "$PIN^{commit}" 2>/dev/null; then
        git -c safe.directory='*' -C "$LIBADL_REPO" archive "$PIN" | tar -x -C "$LIBADL_SRC"
    elif [[ "${ORACLE_ALLOW_NET_FETCH:-0}" == "1" ]]; then
        echo "== 從 GitHub 取得 libADLMIDI $PIN（需要網路）"
        timeout "$TMO" docker run --rm -u "$(id -u):$(id -g)" --memory "$MEM" --cpus "$CPUS" --pids-limit 2048 \
            --log-opt max-size=10m --log-opt max-file=3 --network bridge -e HOME=/cache/home \
            -v "$CACHE":/cache -w /cache "$IMAGE" bash -c '
                set -euo pipefail
                rm -rf /cache/libadl-clone
                git clone https://github.com/Wohlstand/libADLMIDI.git /cache/libadl-clone
                git -C /cache/libadl-clone archive '"$PIN"' | tar -x -C /cache/libadl-src
                rm -rf /cache/libadl-clone'
    else
        echo "找不到 libADLMIDI $PIN 的本機來源（LIBADL_REPO=$LIBADL_REPO）。" >&2
        echo "指定 LIBADL_REPO，或設 ORACLE_ALLOW_NET_FETCH=1 允許從 GitHub 取得。" >&2
        exit 2
    fi
    echo "$PIN" > "$LIBADL_SRC/.oracle-commit"
    echo "已備好 libADLMIDI $PIN"
fi

# --- 2. docker 共用參數 ---
run_docker() {  # run_docker <network> <指令...>
    local net=$1; shift
    for d in "$CACHE" "$HERE"; do test -d "$d" || { echo "掛載來源不存在：$d" >&2; exit 2; }; done
    timeout "$TMO" docker run --rm \
        -u "$(id -u):$(id -g)" \
        --memory "$MEM" --cpus "$CPUS" --pids-limit 2048 \
        --log-opt max-size=10m --log-opt max-file=3 \
        --network "$net" \
        -e HOME=/cache/home -e CONAN_HOME=/cache/conan-home \
        -v "$CACHE":/cache \
        -v "$HERE":/oracle:ro \
        -w /cache \
        "$IMAGE" "$@"
}

# --- 2b. 套對拍補丁（容器內的 patch，無網路）。全部套成功才寫 .oracle-patches，失敗時下次會重新解開 ---
if [[ $NEED_PATCH == 1 ]]; then
    if [[ ${#PATCHES[@]} -gt 0 ]]; then
        echo "== 套用對拍補丁：${PATCHES[*]##*/}"
        run_docker none bash -c '
            set -euo pipefail
            cd /cache/src
            for p in "$@"; do
                patch -p1 --forward --batch < "/oracle/cpp/patches/$p"
            done
        ' _ "${PATCHES[@]##*/}"
    fi
    echo "$PATCH_SUM" > "$SRC/.oracle-patches"
fi

# --- 3. conan：只裝純標頭相依（版本與 C++ repo 的 conanfile.py 相同）---
# libpng 沿用映像的系統版（C++ repo 既有建置的 CMakeCache 也是用系統 libpng），Catch2 只在 BUILD_TESTING 才用，這裡關掉。
cat > "$CACHE/conan-req/conanfile.txt" <<'EOF'
[requires]
cli11/2.4.2
crcpp/1.2.0.0
utfcpp/4.0.8

[generators]
CMakeDeps
EOF

if [[ "${CONAN_REFRESH:-0}" == "1" || ! -f "$CACHE/conan-out/CLI11Config.cmake" ]]; then
    echo "== conan install（需要網路，只下載三個純標頭套件）"
    run_docker bridge bash -c '
        set -euo pipefail
        conan profile detect --force >/dev/null
        conan install /cache/conan-req --output-folder=/cache/conan-out --build=missing -s build_type=Release
    '
fi

# --- 4. cmake 設定與建置（無網路）---
build_one() {  # build_one <目錄名> <額外 cmake 旗標...>
    local dir=$1; shift
    echo "== cmake 設定與建置：$dir"
    local targets=""
    [[ $GAME == 1 && $dir == build ]] && targets=freesynd
    local start=$SECONDS
    run_docker none bash -c '
        set -euo pipefail
        dir=$1; shift
        cmake -S /cache/src -B "/cache/$dir" -G Ninja \
            -DCMAKE_BUILD_TYPE=Release \
            -DCMAKE_PREFIX_PATH=/cache/conan-out \
            -DUSE_SYSTEM_SDL=ON -DUSE_SDL_MIXER=ON -DFREESYND_ARCH=x64 \
            -DBUILD_TESTING=OFF \
            -DFETCHCONTENT_SOURCE_DIR_LIBADL=/cache/libadl-src -DFETCHCONTENT_FULLY_DISCONNECTED=ON \
            -DORACLE_CPP_DIR=/oracle/cpp \
            -DCMAKE_PROJECT_FreeSynd_INCLUDE=/oracle/cpp/oracle_include.cmake \
            "$@"
        cmake --build "/cache/$dir" --target oracle_dump '"$targets"' -j '"$CPUS"'
        "/cache/$dir/oracle/oracle_dump" --selftest
    ' _ "$dir" "$@"
    echo "建置耗時 $((SECONDS - start)) 秒（$dir）"
}

build_one build
if [[ $ASAN == 1 ]]; then
    build_one build-asan \
        "-DCMAKE_C_FLAGS=-fsanitize=address -fsanitize-recover=address -fno-omit-frame-pointer -g" \
        "-DCMAKE_CXX_FLAGS=-fsanitize=address -fsanitize-recover=address -fno-omit-frame-pointer -g" \
        "-DCMAKE_EXE_LINKER_FLAGS=-fsanitize=address"
fi

echo "完成：$CACHE/build/oracle/oracle_dump"
