// 以 C++ 版的 fs_utl::File 載入原版資料夾的每個檔案（RNC 自動解壓），輸出檔案內容到 /out/unpacked，
// 並執行 File::testOriginalData()。
#include <dirent.h>
#include <sys/stat.h>
#include <algorithm>
#include <cstdio>
#include <string>
#include <vector>
#include "fs-utils/io/file.h"
#include "fs-utils/io/dernc.h"

int main() {
    fs_utl::File::setFreesyndDataFolder("/assets");
    fs_utl::File::setOriginalDataFolder("/synd-data");

    std::vector<std::string> names;
    DIR *d = opendir("/synd-data");
    while (dirent *e = readdir(d)) {
        std::string n = e->d_name;
        if (n == "." || n == "..") continue;
        names.push_back(n);
    }
    closedir(d);
    std::sort(names.begin(), names.end());
    mkdir("/out/unpacked", 0755);

    for (const auto &n : names) {
        std::string lower = n;
        std::transform(lower.begin(), lower.end(), lower.begin(), [](unsigned char c) { return std::tolower(c); });
        size_t raw_sz = 0;
        uint8 *raw = fs_utl::File::loadOriginalFileToMem(lower, raw_sz);
        bool rnc_flag = raw && rnc::isRncCompressed(raw);
        size_t sz = 0;
        uint8 *data = fs_utl::File::loadOriginalFile(lower, sz);
        if (!data) { printf("LOADFAIL %s\n", n.c_str()); continue; }
        std::string out = "/out/unpacked/" + n;
        FILE *f = fopen(out.c_str(), "wb");
        fwrite(data, 1, sz, f);
        fclose(f);
        printf("FILE %s %s %zu\n", n.c_str(), rnc_flag ? "RNC" : "RAW", sz);
    }
    bool ok = fs_utl::File::testOriginalData();
    printf("TESTRESULT %d\n", ok ? 1 : 0);
    return 0;
}
