// SPDX-License-Identifier: GPL-3.0-or-later
//
// logos.json：LogoManager::loadLogos() 讀 mlogos.dat 後建出的 logo 貼圖（每排 32 個、每個 32×32）。
// 參考版只有一份 32×32 資料。所謂「大 logo」是 draw(big=true) 時由 SDL 把同一份放大兩倍，沒有另外的像素資料，
// 所以這裡每個 logo 只有一個雜湊。
#include <cstdio>
#include <string>

#include "fs-engine/gfx/logomanager.h"
#include "oracle_common.h"

namespace oracle {

int dumpLogos(const std::string &outDir) {
    // 管理器是 Singleton，這個函式內只建一個
    fs_eng::LogoManager lm;
    fs_eng::Palette palette{};
    lm.loadLogos(palette);
    auto atlas = g_mock->lastTexture();
    if (!atlas || atlas->surfaceCalls != 1) {
        std::fprintf(stderr, "logos：貼圖擷取失敗\n");
        return 1;
    }

    const int n = lm.numLogos();
    const int lw = 32;
    const int perRow = 32;
    if (ppmDir()) {  // 目視檢查：用灰階調色盤
        fs_eng::Palette gray{};
        for (int i = 0; i < 256; ++i) gray[size_t(i)] = {uint8_t(i), uint8_t(i), uint8_t(i), 0xFF};
        writePpm("logos", atlas->width, atlas->height, atlas->pixels.data(), gray);
    }
    JsonObject json;
    json.addInt("count", n);
    for (int i = 0; i < n; ++i) {
        const int col = i % perRow;
        const int row = i / perRow;
        if ((row + 1) * lw > atlas->height) {
            std::fprintf(stderr, "logos：第 %d 個超出貼圖高度 %d\n", i, atlas->height);
            return 1;
        }
        Sha256 s;
        for (int y = 0; y < lw; ++y) {
            s.update(atlas->pixels.data() + size_t(row * lw + y) * size_t(atlas->width) + size_t(col * lw), size_t(lw));
        }
        json.addString(std::to_string(i), s.finalHex());
    }

    std::printf("logos: %d 個，貼圖 %dx%d\n", n, atlas->width, atlas->height);
    return json.write(outDir + "/logos.json") ? 0 : 1;
}

}  // namespace oracle
