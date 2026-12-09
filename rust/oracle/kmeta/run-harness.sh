#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 在 freesynd-build 映像內編譯並執行 golden.cpp。只寫 $KMETA_WORK（預設 ~/syndicates/.rs-cache/kmeta-oracle）的 w/out；其餘唯讀。
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
S=${KMETA_WORK:-$HOME/syndicates/.rs-cache/kmeta-oracle}
mkdir -p "$S/w/out" "$S/w/home"
timeout -s KILL 900 docker run --rm -u "$(id -u):$(id -g)" --memory 4g --cpus 2 --pids-limit 512 \
  --log-opt max-size=10m --log-opt max-file=3 --network none \
  -e HOME=/w/home \
  -v /home/anr2/syndicates/.rs-cache/cpp-oracle:/cache:ro \
  -v "$S/w":/w -v "$HERE":/h:ro -w /w freesynd-build:latest bash -c '
    set -euo pipefail
    INC="-I/w/src/kernel/include -I/w/src/utils/include -I/w/src/engine/include -isystem /cache/conan-home/p/cli1176dd194db6a54/p/include -isystem /cache/conan-home/p/utfcp9623dc1133b21/p/include -isystem /cache/conan-home/p/utfcp9623dc1133b21/p/include/utf8cpp"
    g++ -std=c++20 -O1 -DNDEBUG -w $INC /h/golden.cpp -o /w/out/golden \
      -Wl,--start-group /w/build/kernel/libfs_kernel.a /w/build/engine/libfs_engine.a /w/build/engine/libfs_engine_sdl.a \
      /w/build/engine/libfs_engine_sdlmixer.a /w/build/libADLMIDI.a /w/build/utils/libfs_utils.a -Wl,--end-group \
      $(pkg-config --libs sdl2 SDL2_mixer 2>/dev/null || echo "-lSDL2 -lSDL2_mixer") -lpng -lz -lpthread -ldl
    /w/out/golden /w/out /w/src
  '
