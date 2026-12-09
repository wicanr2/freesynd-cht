// SPDX-License-Identifier: GPL-3.0-or-later
//
// sprites-<tab>.json：mspr-0、mfnt-0、hspr-0 三組 tab/dat。
//
// 每個 sprite 取兩份像素並比對：
//   主要值  Sprite::loadSprite(spritesData, entry, rle) 直接解出的 stride×高 緩衝區，裁成 寬×高。
//   對照值  SpriteManager::loadSprites 建好的 atlas 裡，該 sprite 位置的 寬×高 區塊。
//           這是參考版實際拿去畫的像素。兩者不同代表 atlas 打包有問題（stderr 會列出）。
// 建構參數與遊戲內相同：mspr-0 與 mfnt-0 為 RLE、atlas 512；hspr-0 為區塊格式、atlas 1024。
#include <cstdio>
#include <memory>
#include <string>

#include "fs-engine/gfx/spritemanager.h"
#include "fs-utils/io/file.h"
#include "oracle_common.h"

namespace oracle {

namespace {

struct SpriteSet {
    const char *name;  // 輸出檔名用
    const char *tab;
    const char *dat;
    bool rle;
    size_t atlasWidth;
};

const SpriteSet kSets[] = {
    {"mspr-0", "mspr-0.tab", "mspr-0.dat", true, fs_eng::SpriteManager::kMenuSpritesTextureWidth},
    {"mfnt-0", "mfnt-0.tab", "mfnt-0.dat", true, fs_eng::SpriteManager::kMenuSpritesTextureWidth},
    {"hspr-0", "hspr-0.tab", "hspr-0.dat", false, 1024},
};

int dumpOne(const SpriteSet &set, const std::string &outDir) {
    fs_eng::SpriteManager mgr(set.rle, set.atlasWidth);
    fs_eng::Palette palette{};
    mgr.loadSprites(set.tab, set.dat, palette);
    auto atlas = g_mock->lastTexture();
    if (!atlas || atlas->surfaceCalls != 1 || size_t(atlas->width) != set.atlasWidth) {
        std::fprintf(stderr, "%s：atlas 擷取失敗\n", set.name);
        return 1;
    }

    size_t tabSize = 0, datSize = 0;
    std::unique_ptr<uint8_t[]> tab(fs_utl::File::loadOriginalFile(set.tab, tabSize));
    std::unique_ptr<uint8_t[]> dat(fs_utl::File::loadOriginalFile(set.dat, datSize));
    if (!tab || !dat) return 1;

    const int count = mgr.spriteCount();
    if (ppmDir()) {  // 目視檢查：用灰階調色盤
        fs_eng::Palette gray{};
        for (int i = 0; i < 256; ++i) gray[size_t(i)] = {uint8_t(i), uint8_t(i), uint8_t(i), 0xFF};
        writePpm(std::string("sprites-") + set.name, int(set.atlasWidth), int(set.atlasWidth), atlas->pixels.data(), gray);
    }
    JsonObject json;
    json.addInt("count", count);

    int zeroSize = 0, atlasMismatch = 0, offAtlas = 0, overDat = 0;
    std::string zeroList;
    for (int i = 0; i < count; ++i) {
        fs_eng::Sprite *sp = mgr.sprite(i);
        const uint8_t *e = tab.get() + size_t(i) * fs_eng::Sprite::kTabEntrySize;
        fs_eng::SpriteTabEntry entry{size_t(i), fs_utl::READ_LE_UINT32(e), e[4], e[5]};
        const int w = sp->width();
        const int h = sp->height();

        std::string hash;
        if (w == 0 || h == 0) {
            // 參考版 loadSprite 對零尺寸回傳 nullptr，沒有像素。雜湊取空輸入。
            hash = sha256Hex(nullptr, 0);
            zeroSize++;
            zeroList += " " + std::to_string(i) + "(" + std::to_string(w) + "x" + std::to_string(h) + ")";
        } else {
            if (size_t(entry.spriteOffset) >= datSize) overDat++;
            fs_eng::Sprite direct(entry);
            std::unique_ptr<uint8_t[]> px(direct.loadSprite(dat.get(), entry, set.rle));
            Sha256 s;
            for (int y = 0; y < h; ++y) s.update(px.get() + size_t(y) * size_t(direct.stride()), size_t(w));
            hash = s.finalHex();

            // atlas 裡同位置的區塊
            const Point2D loc = sp->textureLocation();
            if (loc.x < 0 || loc.y < 0 || size_t(loc.x + w) > set.atlasWidth || size_t(loc.y + h) > set.atlasWidth) {
                offAtlas++;
            } else {
                Sha256 a;
                for (int y = 0; y < h; ++y) {
                    a.update(atlas->pixels.data() + size_t(loc.y + y) * set.atlasWidth + size_t(loc.x), size_t(w));
                }
                if (a.finalHex() != hash) {
                    atlasMismatch++;
                    if (atlasMismatch <= 10) {
                        std::fprintf(stderr, "%s #%d：atlas 區塊與直接解碼不同 (%dx%d @%d,%d)\n", set.name, i, w, h,
                                     loc.x, loc.y);
                    }
                }
            }
        }
        json.addString(std::to_string(i), std::to_string(w) + "x" + std::to_string(h) + ":" + hash);
    }

    std::printf("sprites-%s: %d 個 sprite，零尺寸 %d，超出 atlas %d，atlas 與直接解碼不同 %d，offset 超出 dat %d\n", set.name,
                count, zeroSize, offAtlas, atlasMismatch, overDat);
    if (!zeroList.empty()) std::printf("    寬或高為 0 的 sprite：%s\n", zeroList.c_str());
    return json.write(outDir + "/sprites-" + set.name + ".json") ? 0 : 1;
}

}  // namespace

int dumpSprites(const std::string &outDir) {
    int rc = 0;
    for (const auto &set : kSets) rc |= dumpOne(set, outDir);
    return rc;
}

}  // namespace oracle
