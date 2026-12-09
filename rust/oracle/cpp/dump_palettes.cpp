// SPDX-License-Identifier: GPL-3.0-or-later
//
// palettes.json：參考版把調色盤檔轉成 fs_eng::Palette 之後的 RGBA 雜湊。
//   mselect.pal   MenuManager::loadMenuPalette()（私有，用 Rob 取得成員函式指標）
//   hpal01..05    TileManager::setPalette(id)
#include <cstdio>

#include "fs-engine/gfx/tilemanager.h"
#include "fs-engine/menus/menumanager.h"
#include "oracle_common.h"

namespace oracle {

namespace {

struct LoadMenuPaletteTag {
    using type = void (fs_eng::MenuManager::*)();
};
template struct Rob<LoadMenuPaletteTag, &fs_eng::MenuManager::loadMenuPalette>;

// MenuManager 要一個 MenuFactory；這裡不會建任何選單。
class NullFactory : public fs_eng::MenuFactory {
protected:
    fs_eng::Menu *createCustomMenu(const int) override { return nullptr; }
};

}  // namespace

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

    std::printf("palettes: %zu 項\n", json.size());
    return json.write(outDir + "/palettes.json") ? 0 : 1;
}

}  // namespace oracle
