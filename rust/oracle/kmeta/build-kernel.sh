#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 在 freesynd-build 映像內，以 commit 6f34330 的原始碼副本建 fs_kernel（含 fs_utils、fs_engine）。
# 只寫 $KMETA_WORK（預設 ~/syndicates/.rs-cache/kmeta-oracle）的 w/ 目錄；.rs-cache/cpp-oracle 唯讀掛載。
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
S=${KMETA_WORK:-$HOME/syndicates/.rs-cache/kmeta-oracle}
mkdir -p "$S/w/home"
test -d /home/anr2/syndicates/.rs-cache/cpp-oracle/src || exit 2
# 對拍補丁的指紋（build-cpp.sh 寫的 .oracle-patches）不同時重新複製，補丁改了才不會沿用舊副本
SRC=/home/anr2/syndicates/.rs-cache/cpp-oracle/src
if [[ ! -d "$S/w/src" || "$(cat "$S/w/src/.oracle-patches" 2>/dev/null || true)" != "$(cat "$SRC/.oracle-patches")" ]]; then
  rm -rf "$S/w/src"
  cp -r "$SRC" "$S/w/src"
fi
timeout -s KILL 3000 docker run --rm -u "$(id -u):$(id -g)" --memory 8g --cpus 4 --pids-limit 2048 \
  --log-opt max-size=10m --log-opt max-file=3 --network none \
  -e HOME=/w/home \
  -v /home/anr2/syndicates/.rs-cache/cpp-oracle:/cache:ro \
  -v "$S/w":/w -w /w freesynd-build:latest bash -c '
    set -euo pipefail
    cmake -S /w/src -B /w/build -G Ninja -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_PREFIX_PATH=/cache/conan-out -DUSE_SYSTEM_SDL=ON -DUSE_SDL_MIXER=ON -DFREESYND_ARCH=x64 \
      -DBUILD_TESTING=OFF -DFETCHCONTENT_SOURCE_DIR_LIBADL=/cache/libadl-src -DFETCHCONTENT_FULLY_DISCONNECTED=ON
    cmake --build /w/build --target fs_kernel fs_engine fs_utils -j4
  '
