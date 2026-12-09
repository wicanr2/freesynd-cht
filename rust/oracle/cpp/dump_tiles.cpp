// SPDX-License-Identifier: GPL-3.0-or-later
//
// tiles.json：TileManager::loadTiles() 讀 col01.dat 與 hblk01.dat 後建出的 16×16 tileset。
// 每個 tile 取 tileset 內 64×48 的區塊，列序與參考版拿去畫的相同（copyTilePixelsToBuffer 已上下翻轉，
// 第 0 列是畫面最上方）。
// 另附 not_alpha：每個 tile 一個字元 '0'/'1'，是 Tile::notTransparent()。參考版這個旗標的算式
// 用 `h * kTileHeight + w` 當索引（應為 kTileWidth），所以它不等於「有非透明像素」，Rust 若要用得照抄。
#include <cstdio>
#include <string>

#include "fs-engine/gfx/tilemanager.h"
#include "oracle_common.h"

namespace oracle {

int dumpTiles(const std::string &outDir) {
    fs_eng::TileManager tm;
    if (!tm.loadTiles()) {
        std::fprintf(stderr, "TileManager::loadTiles 失敗\n");
        return 1;
    }
    auto atlas = g_mock->lastTexture();
    const int tw = fs_eng::Tile::kTileWidth;
    const int th = fs_eng::Tile::kTileHeight;
    if (!atlas || atlas->surfaceCalls != 1 || atlas->width != tw * fs_eng::TileManager::kNumOfTilesPerRow ||
        atlas->height != th * fs_eng::TileManager::kNumOfTilesPerCol) {
        std::fprintf(stderr, "tiles：atlas 擷取失敗\n");
        return 1;
    }

    if (ppmDir() && tm.setPalette(1)) {  // 目視檢查：套用 hpal01
        writePpm("tiles", atlas->width, atlas->height, atlas->pixels.data(), tm.getPalette());
    }
    JsonObject json;
    json.addInt("count", fs_eng::TileManager::kNumOfTiles);
    std::string notAlpha;
    int typeHist[fs_eng::Tile::kNbTypes] = {};
    int allTransparent = 0;
    int notAlphaDiffers = 0;  // Tile::notTransparent() 與「真的有非透明像素」不一致的 tile 數
    for (int id = 0; id < fs_eng::TileManager::kNumOfTiles; ++id) {
        fs_eng::Tile *t = tm.getTile(static_cast<uint8_t>(id));
        const int col = id % fs_eng::TileManager::kNumOfTilesPerRow;
        const int row = id / fs_eng::TileManager::kNumOfTilesPerRow;
        Sha256 s;
        bool anyOpaque = false;
        for (int y = 0; y < th; ++y) {
            const uint8_t *p = atlas->pixels.data() + size_t(row * th + y) * size_t(atlas->width) + size_t(col * tw);
            s.update(p, size_t(tw));
            for (int x = 0; x < tw; ++x) anyOpaque = anyOpaque || p[x] != 255;
        }
        if (!anyOpaque) allTransparent++;
        if (anyOpaque != t->notTransparent()) notAlphaDiffers++;
        typeHist[int(t->type())]++;
        json.addString(std::to_string(id), std::to_string(int(t->type())) + ":" + s.finalHex());
        notAlpha.push_back(t->notTransparent() ? '1' : '0');
    }
    json.addString("not_alpha", notAlpha);

    std::printf("tiles: %d 個 tile，全透明 %d，notTransparent() 與實際不一致 %d；類型數量：", fs_eng::TileManager::kNumOfTiles,
                allTransparent, notAlphaDiffers);
    for (int i = 0; i < fs_eng::Tile::kNbTypes; ++i) std::printf("%d:%d ", i, typeHist[i]);
    std::printf("\n");
    return json.write(outDir + "/tiles.json") ? 0 : 1;
}

}  // namespace oracle
