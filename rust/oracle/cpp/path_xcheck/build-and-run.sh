# 容器內執行：由 run.sh 呼叫，/cache 為 cpp-oracle 快取（唯讀），/xcheck 為本目錄，/work 為建置，/xc 為情境與輸出。
set -euo pipefail
mkdir -p /work/home
if [ ! -d /work/src ]; then cp -r /cache/src /work/src; fi
cmake -S /work/src -B /work/build -G Ninja \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_PREFIX_PATH=/cache/conan-out \
    -DUSE_SYSTEM_SDL=ON -DUSE_SDL_MIXER=ON -DFREESYND_ARCH=x64 \
    -DBUILD_TESTING=OFF \
    -DFETCHCONTENT_SOURCE_DIR_LIBADL=/cache/libadl-src -DFETCHCONTENT_FULLY_DISCONNECTED=ON \
    -DXCHECK_DIR=/xcheck \
    -DCMAKE_PROJECT_FreeSynd_INCLUDE=/xcheck/oracle_include.cmake > /work/cmake.log 2>&1 || { tail -40 /work/cmake.log; exit 1; }
cmake --build /work/build --target path_xcheck -j 4 > /work/build.log 2>&1 || { grep -E "error|FAILED" -A3 /work/build.log | grep -v "unused parameter" | head -60; exit 1; }
timeout 600 /work/build/xcheck/path_xcheck /xc/scenarios.txt > /xc/cpp.txt
wc -l /xc/cpp.txt
