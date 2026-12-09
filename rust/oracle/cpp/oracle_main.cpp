// SPDX-License-Identifier: GPL-3.0-or-later
//
// oracle_dump：C++ 參考版（FreeSynd commit 6f34330）解碼結果與 kernel 狀態的雜湊傾印工具。
//
// 用法：oracle_dump <原版資料夾> <輸出資料夾> [子命令...]
//   子命令：palettes sprites tiles animations logos fli sounds kernel-missions kernel-surfaces kernel-ticks kernel-ticks-all
//           kernel-scenarios all（預設 all）
//   kernel 子命令的統計寫到 <輸出資料夾>/kernel.log；執行期間參考版程式庫印到 stdout 的訊息
//   轉到 kernel-lib.log，stdout（dump.log）只留解碼子命令的統計。
//
// 環境變數：
//   ORACLE_FILL  全域 operator new 配出的記憶體先填這個位元組（預設 0）。
//                參考版有幾處 new 之後沒初始化就讀（FLI 的 offscreen_、sprite atlas 的空白處），
//                run-dump.sh 用兩種填值各跑一次，輸出不同就代表雜湊依賴未初始化記憶體。
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <new>
#include <string>
#include <vector>

#include "fs-utils/io/file.h"
#include "oracle_common.h"

// ---------------------------------------------------------------------------
// 全域 operator new 取代：配置後先填固定位元組。
// ---------------------------------------------------------------------------
static unsigned char g_fill = 0;

void *operator new(std::size_t n) {
    void *p = std::malloc(n ? n : 1);
    if (!p) throw std::bad_alloc();
    std::memset(p, g_fill, n);
    return p;
}
void *operator new[](std::size_t n) { return operator new(n); }
void operator delete(void *p) noexcept { std::free(p); }
void operator delete[](void *p) noexcept { std::free(p); }
void operator delete(void *p, std::size_t) noexcept { std::free(p); }
void operator delete[](void *p, std::size_t) noexcept { std::free(p); }
// nothrow 版也要取代（std::stable_sort 的暫存緩衝區用它）。只取代一半時，ASan 版的 nothrow new 走 ASan 自己的配置器，
// 再由上面的 delete 以 free 釋放，回報 alloc-dealloc-mismatch。一般版的預設 nothrow new 本來就呼叫上面的 operator new。
void *operator new(std::size_t n, const std::nothrow_t &) noexcept {
    void *p = std::malloc(n ? n : 1);
    if (p) std::memset(p, g_fill, n);
    return p;
}
void *operator new[](std::size_t n, const std::nothrow_t &t) noexcept { return operator new(n, t); }
void operator delete(void *p, const std::nothrow_t &) noexcept { std::free(p); }
void operator delete[](void *p, const std::nothrow_t &) noexcept { std::free(p); }

namespace oracle {

MockSystem *g_mock = nullptr;

// SHA-256 自測：FIPS 180-4 附錄的標準向量。
static bool selfTest() {
    const std::string abc = "abc";
    bool ok = sha256Hex(reinterpret_cast<const uint8_t *>(abc.data()), abc.size()) ==
              "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const std::string two = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    ok = ok && sha256Hex(reinterpret_cast<const uint8_t *>(two.data()), two.size()) ==
                   "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";
    ok = ok && sha256Hex(nullptr, 0) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    Sha256 s;  // 一百萬個 'a'，分段餵入以覆蓋跨區塊路徑
    std::vector<uint8_t> chunk(1000, 'a');
    for (int i = 0; i < 1000; ++i) s.update(chunk.data(), chunk.size());
    ok = ok && s.finalHex() == "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0";
    return ok;
}

}  // namespace oracle

int main(int argc, char **argv) {
    if (argc >= 2 && std::strcmp(argv[1], "--selftest") == 0) {
        bool ok = oracle::selfTest();
        std::printf("sha256 selftest: %s\n", ok ? "ok" : "FAILED");
        return ok ? 0 : 1;
    }
    if (argc < 3) {
        std::fprintf(stderr,
                     "用法：%s <原版資料夾> <輸出資料夾> "
                     "[palettes|sprites|tiles|animations|logos|fli|sounds|kernel-missions|kernel-surfaces|kernel-ticks|kernel-ticks-all|kernel-scenarios|all]...\n",
                     argv[0]);
        return 2;
    }
    if (const char *fill = std::getenv("ORACLE_FILL")) {
        g_fill = static_cast<unsigned char>(std::strtoul(fill, nullptr, 0));
    }
    if (!oracle::selfTest()) {
        std::fprintf(stderr, "SHA-256 自測失敗\n");
        return 1;
    }

    const std::string dataDir = argv[1];
    const std::string outDir = argv[2];
    std::vector<std::string> cmds;
    for (int i = 3; i < argc; ++i) cmds.push_back(argv[i]);
    if (cmds.empty()) cmds.push_back("all");

    fs_utl::File::setOriginalDataFolder(dataDir);

    oracle::MockSystem mock;
    oracle::g_mock = &mock;

    auto want = [&](const char *name) {
        for (auto &c : cmds) {
            if (c == "all" || c == name) return true;
        }
        return false;
    };

    int rc = 0;
    try {
        if (want("palettes")) rc |= oracle::dumpPalettes(outDir);
        if (want("sprites")) rc |= oracle::dumpSprites(outDir);
        if (want("tiles")) rc |= oracle::dumpTiles(outDir);
        if (want("animations")) rc |= oracle::dumpAnimations(outDir);
        if (want("logos")) rc |= oracle::dumpLogos(outDir);
        if (want("fli")) rc |= oracle::dumpFli(outDir);
        if (want("sounds")) rc |= oracle::dumpSounds(outDir);
        if (want("kernel-missions") || want("kernel-surfaces") || want("kernel-ticks") || want("kernel-ticks-all") ||
            want("kernel-scenarios")) {
            FILE *klog = std::fopen((outDir + "/kernel.log").c_str(), "wb");
            if (!klog) {
                std::fprintf(stderr, "無法寫入 %s/kernel.log\n", outDir.c_str());
                return 1;
            }
            if (want("kernel-missions")) rc |= oracle::dumpKernelMissions(dataDir, outDir, klog);
            if (want("kernel-surfaces")) rc |= oracle::dumpKernelSurfaces(dataDir, outDir, klog);
            if (want("kernel-ticks")) rc |= oracle::dumpKernelTicks(dataDir, outDir, klog);
            if (want("kernel-ticks-all")) rc |= oracle::dumpKernelTicksAll(dataDir, outDir, klog);
            if (want("kernel-scenarios")) rc |= oracle::dumpKernelScenarios(dataDir, outDir, klog);
            std::fclose(klog);
        }
    } catch (const std::exception &e) {
        std::fprintf(stderr, "例外：%s\n", e.what());
        return 1;
    }
    oracle::g_mock = nullptr;
    return rc;
}
