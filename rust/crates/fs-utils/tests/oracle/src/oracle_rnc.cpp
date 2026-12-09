// RNC 差分比對：對一個封包檔呼叫 C++ rnc::unpack，印出 `ok:<長度>:<fnv1a64>` 或 `err:<回傳碼>`。
// 輸入緩衝區剛好與檔案一樣大、輸出緩衝區剛好等於標頭宣稱的長度，搭配 ASan／UBSan 找出 C++ 的越界與未定義行為
// （C++ 不檢查標頭長度與資料，遇到壞封包會越界；這類案例由呼叫端略過，不拿來比對）。
#include <cstdint>
#include <cstdio>
#include <vector>
#include "fs-utils/io/dernc.h"

static uint64_t fnv1a64(const uint8_t *p, size_t n) {
    uint64_t h = 0xcbf29ce484222325ULL;
    for (size_t i = 0; i < n; i++) {
        h ^= p[i];
        h *= 0x100000001b3ULL;
    }
    return h;
}

int main(int argc, char **argv) {
    if (argc != 2) return 2;
    FILE *f = fopen(argv[1], "rb");
    if (!f) return 2;
    fseek(f, 0, SEEK_END);
    long sz = ftell(f);
    fseek(f, 0, SEEK_SET);
    // 輸入後面補 8 個 0：C++ 的預取會多讀封包尾端之後的 1 到 2 個位元組（見 bitAdvance），Rust 版對越界讀取補 0，
    // 這裡用同樣的假設，其餘越界仍由 ASan 抓出。
    std::vector<uint8_t> in(sz + 8, 0);
    if (fread(in.data(), 1, sz, f) != (size_t)sz) return 2;
    fclose(f);
    size_t out_len = 0;
    auto rc = rnc::unpackedLength(in.data(), out_len);
    if (rc != rnc::kOk) { printf("err:%d\n", (int)rc); return 0; }
    if (out_len > (1u << 26)) { printf("skip\n"); return 0; }
    std::vector<uint8_t> out(out_len ? out_len : 1);
    size_t real = out_len;
    rc = rnc::unpack(in.data(), out.data(), real);
    if (rc != rnc::kOk) { printf("err:%d\n", (int)rc); return 0; }
    printf("ok:%zu:%016llx\n", real, (unsigned long long)fnv1a64(out.data(), real));
    return 0;
}
