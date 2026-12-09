// SPDX-License-Identifier: GPL-3.0-or-later
//
// palettes.json：參考版把調色盤檔轉成 fs_eng::Palette 之後的 RGBA 雜湊。
//   mselect.pal   MenuManager::loadMenuPalette()（私有，用 Rob 取得成員函式指標）
//   hpal01..05    TileManager::setPalette(id)
#include <cstdio>
#include <memory>

#include "fs-engine/gfx/tilemanager.h"
#include "fs-engine/menus/menumanager.h"
#include "fs-utils/io/file.h"
#include "oracle_common.h"

namespace oracle {

namespace {

struct LoadMenuPaletteTag {
    using type = void (fs_eng::MenuManager::*)();
};

// MenuManager 要一個 MenuFactory；這裡不會建任何選單。
class NullFactory : public fs_eng::MenuFactory {
protected:
    fs_eng::Menu *createCustomMenu(const int) override { return nullptr; }
};

}  // namespace

// 明確具現化要在包含 Rob 樣板的 namespace 內，不能放進匿名 namespace
template struct Rob<LoadMenuPaletteTag, &fs_eng::MenuManager::loadMenuPalette>;

int dumpPalettes(const std::string &outDir) {
    JsonObject json;

    {
        // MenuManager 的解構子會 delete 工廠
        auto *mm = new fs_eng::MenuManager(new NullFactory());
        (mm->*Robbed<LoadMenuPaletteTag>::ptr)();
        json.addString("mselect.pal", paletteHash(mm->getMenuPalette()));
        delete mm;
    }

    // setPalette 需要 loadTiles 先建好 tilesTexture_
    fs_eng::TileManager tm;
    if (!tm.loadTiles()) {
        std::fprintf(stderr, "TileManager::loadTiles 失敗\n");
        return 1;
    }
    for (int id = 1; id <= 5; ++id) {
        if (!tm.setPalette(id)) {
            std::fprintf(stderr, "TileManager::setPalette(%d) 失敗\n", id);
            return 1;
        }
        char name[32];
        std::snprintf(name, sizeof(name), "hpal%02d.dat", id);
        json.addString(name, paletteHash(tm.getPalette()));
    }

    // 診斷：原始檔解壓後長度與最大分量。分量超過 63 時，`(v << 2) | (v >> 4)` 存進 uint8_t 會被截斷。
    {
        std::string names = "mselect.pal";
        for (int id = 1; id <= 5; ++id) names += " hpal0" + std::to_string(id) + ".dat";
        size_t pos = 0;
        while (pos < names.size()) {
            size_t sp = names.find(' ', pos);
            std::string n = names.substr(pos, sp == std::string::npos ? std::string::npos : sp - pos);
            pos = sp == std::string::npos ? names.size() : sp + 1;
            size_t size = 0;
            std::unique_ptr<uint8_t[]> raw(fs_utl::File::loadOriginalFile(n, size));
            int maxv = 0;
            for (size_t i = 0; raw && i < size && i < 768; ++i) maxv = raw[i] > maxv ? raw[i] : maxv;
            std::printf("    %s 解壓後 %zu 位元組，前 768 位元組最大值 %d\n", n.c_str(), size, maxv);
        }
    }

    std::printf("palettes: %zu 項\n", json.size());
    return json.write(outDir + "/palettes.json") ? 0 : 1;
}

}  // namespace oracle
