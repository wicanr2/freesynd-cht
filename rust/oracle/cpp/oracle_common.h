// SPDX-License-Identifier: GPL-3.0-or-later
//
// dump 工具共用：JSON 輸出、擷取用的假 System／FSTexture／Audio。
//
// 設計重點：不重寫任何解碼邏輯。C++ 參考版的 SpriteManager、TileManager、LogoManager、
// FliPlayer、SoundManager 都照原樣執行，只把「送去顯示或送進混音器的緩衝區」從假的
// System／Audio 攔下來算雜湊。因此雜湊對應的是參考版實際交給 SDL 的位元組。
#pragma once

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "fs-engine/enginecommon.h"
#include "fs-engine/gfx/fstexture.h"
#include "fs-engine/sound/audio.h"
#include "fs-engine/system/system.h"
#include "sha256.h"

namespace oracle {

// ---------------------------------------------------------------------------
// JSON 輸出：鍵值依加入順序寫出，一個鍵一行。
// ---------------------------------------------------------------------------
class JsonObject {
public:
    void addInt(const std::string &key, int64_t value) { items_.emplace_back(key, std::to_string(value)); }
    void addString(const std::string &key, const std::string &value) {
        items_.emplace_back(key, "\"" + value + "\"");  // 值只有十六進位、數字、x、冒號，不需跳脫
    }
    void addRaw(const std::string &key, const std::string &raw) { items_.emplace_back(key, raw); }

    bool write(const std::string &path) const {
        FILE *fp = std::fopen(path.c_str(), "wb");
        if (!fp) {
            std::fprintf(stderr, "無法寫入 %s\n", path.c_str());
            return false;
        }
        std::fputs("{\n", fp);
        for (size_t i = 0; i < items_.size(); ++i) {
            std::fprintf(fp, "  \"%s\": %s%s\n", items_[i].first.c_str(), items_[i].second.c_str(),
                         i + 1 < items_.size() ? "," : "");
        }
        std::fputs("}\n", fp);
        std::fclose(fp);
        return true;
    }

    size_t size() const { return items_.size(); }

private:
    std::vector<std::pair<std::string, std::string>> items_;
};

// ---------------------------------------------------------------------------
// 調色盤：轉成 RGBA 1024 位元組。alpha 一律 0xFF，原因與 fs_eng::FSTextureSDL::setPalette 相同
// （參考版 Palette 物件的 alpha 在 mselect.pal、hpal0N.dat 路徑沒有初始化，SDL 端才補 0xFF）。
// ---------------------------------------------------------------------------
inline std::array<uint8_t, 1024> paletteRgba(const fs_eng::Palette &pal) {
    std::array<uint8_t, 1024> out{};
    for (size_t i = 0; i < pal.size(); ++i) {
        out[i * 4 + 0] = pal[i].r;
        out[i * 4 + 1] = pal[i].g;
        out[i * 4 + 2] = pal[i].b;
        out[i * 4 + 3] = 0xFF;
    }
    return out;
}

inline std::string paletteHash(const fs_eng::Palette &pal) {
    auto rgba = paletteRgba(pal);
    return sha256Hex(rgba.data(), rgba.size());
}

// ---------------------------------------------------------------------------
// 目視檢查用：環境變數 ORACLE_PPM_DIR 有設時，把解出的畫面以 PPM 寫到該資料夾。
// 只在本機偵錯時用，輸出含原版圖像，不可放進 repo。
// ---------------------------------------------------------------------------
inline const char *ppmDir() { return std::getenv("ORACLE_PPM_DIR"); }

inline void writePpm(const std::string &name, int w, int h, const uint8_t *idx, const fs_eng::Palette &pal) {
    const char *dir = ppmDir();
    if (!dir) return;
    std::string path = std::string(dir) + "/" + name + ".ppm";
    FILE *fp = std::fopen(path.c_str(), "wb");
    if (!fp) return;
    std::fprintf(fp, "P6\n%d %d\n255\n", w, h);
    for (int i = 0; i < w * h; ++i) {
        const auto &c = pal[idx[i]];
        uint8_t rgb[3] = {c.r, c.g, c.b};
        std::fwrite(rgb, 1, 3, fp);
    }
    std::fclose(fp);
}

// ---------------------------------------------------------------------------
// 擷取用的 FSTexture：記下 8 位元表面、調色盤、串流影格。
// ---------------------------------------------------------------------------
struct TexState {
    // create8bitsSurfaceFromData 收到的索引像素
    int width = 0;
    int height = 0;
    std::vector<uint8_t> pixels;
    uint8_t colorKey = 0;
    int surfaceCalls = 0;

    // setPalette 最後一次收到的調色盤
    fs_eng::Palette palette{};
    int paletteCalls = 0;

    // createStreamingTexture / updateStreamingTexture：每次更新算一筆雜湊（索引畫面加調色盤 RGBA）
    int streamW = 0;
    int streamH = 0;
    std::vector<std::string> frameHashes;
    // 最後一次更新的畫面，只給 ORACLE_PPM_DIR 目視檢查用
    std::vector<uint8_t> lastFramePixels;
    fs_eng::Palette lastFramePalette{};
};

class CaptureTexture : public fs_eng::FSTexture {
public:
    explicit CaptureTexture(std::shared_ptr<TexState> st) : st_(std::move(st)) {}

    bool createStreamingTexture(int width, int height) override {
        st_->streamW = width;
        st_->streamH = height;
        return true;
    }
    bool updateStreamingTexture(const uint8_t *pixels, const fs_eng::Palette &colorPalette) override {
        Sha256 s;
        s.update(pixels, size_t(st_->streamW) * size_t(st_->streamH));
        auto rgba = paletteRgba(colorPalette);
        s.update(rgba.data(), rgba.size());
        st_->frameHashes.push_back(s.finalHex());
        st_->lastFramePixels.assign(pixels, pixels + size_t(st_->streamW) * size_t(st_->streamH));
        st_->lastFramePalette = colorPalette;
        return true;
    }
    void createRenderTargetTexture(int, int) override {}
    bool setAsRenderTarget() override { return true; }
    bool create8bitsSurfaceFromData(const uint8_t *srcPixels, int width, int height, uint8_t colorKey) override {
        st_->width = width;
        st_->height = height;
        st_->pixels.assign(srcPixels, srcPixels + size_t(width) * size_t(height));
        st_->colorKey = colorKey;
        st_->surfaceCalls++;
        return true;
    }
    bool loadTextureFromSurface() override { return true; }
    void render(Point2D, Point2D, int, int) override {}
    void renderStretch(Point2D, Point2D, int, int, int) override {}
    void renderExtended(Point2D, Point2D, int, int, int, bool) override {}
    void renderFullTextureStrech(int, int) override {}
    bool getColorFromPalette(const int index, fs_eng::FSColor &color) override {
        if (index < 0 || index >= fs_eng::kPaletteMaxColor) return false;
        color = st_->palette[size_t(index)];
        color.a = 0xFF;
        return true;
    }
    bool setPalette(const fs_eng::Palette &palette) override {
        st_->palette = palette;
        st_->paletteCalls++;
        return true;
    }
    void setColorInPalette(int index, fs_eng::FSColor color) override {
        if (index >= 0 && index < fs_eng::kPaletteMaxColor) st_->palette[size_t(index)] = color;
    }
    void setColorModulation(fs_eng::FSColor) override {}

private:
    std::shared_ptr<TexState> st_;
};

// ---------------------------------------------------------------------------
// 假的 System：只實作 createTexture，其餘都是空殼。
// ---------------------------------------------------------------------------
class MockSystem : public fs_eng::System {
public:
    // 最近一次 createTexture 建出的狀態。管理器載入完成後立刻取走。
    std::shared_ptr<TexState> lastTexture() const { return created_.empty() ? nullptr : created_.back(); }
    size_t textureCount() const { return created_.size(); }

    std::unique_ptr<fs_eng::FSTexture> createTexture() override {
        auto st = std::make_shared<TexState>();
        created_.push_back(st);
        return std::make_unique<CaptureTexture>(st);
    }

    void initialize(bool) override {}
    void showError(const char *) override {}
    bool clearScreen() override { return true; }
    void updateScreen() override {}
    bool resetRenderTarget() override { return true; }
    bool setViewport(int, int, int, int) override { return true; }
    bool resetViewport() override { return true; }
    void setNativeAspectRatio(bool) override {}
    int getGameHeight() const override { return fs_eng::kScreenHeight; }
    int getGameWidth() const override { return fs_eng::kScreenWidth; }
    bool pumpEvents(fs_eng::FS_Event &) override { return false; }
    void delay(uint32_t) override {}
    uint32_t getTicks() override { return 0; }
    void drawPoint(Point2D, fs_eng::FSColor) override {}
    void drawVLine(Point2D, int, fs_eng::FSColor) override {}
    void drawDashedVLine(Point2D, int, int, int, fs_eng::FSColor) override {}
    void drawHLine(Point2D, int, fs_eng::FSColor) override {}
    void drawDashedHLine(Point2D, int, int, int, fs_eng::FSColor) override {}
    void drawLine(Point2D, Point2D, fs_eng::FSColor) override {}
    void drawRect(Point2D, int, int, fs_eng::FSColor) override {}
    void drawFillRect(Point2D, int, int, fs_eng::FSColor) override {}
    uint32_t getMousePos(Point2D &) override { return 0; }
    void hideCursor() override {}
    void showCursor() override {}
    void useMenuCursor() override {}
    void usePointerCursor() override {}
    void usePointerYellowCursor() override {}
    void useTargetCursor() override {}
    void useTargetRedCursor() override {}
    void usePickupCursor() override {}
    int getKeyModState() override { return 0; }
    bool isKeyModStatePressed(const int) override { return false; }
    bool isKeyDown(fs_eng::FS_KeyCode) const override { return false; }
    void startReceiveText() override {}
    void stopReceiveText() override {}
    fs_eng::FS_Lang getLanguageFromSystem() override { return fs_eng::ENGLISH; }

private:
    std::vector<std::shared_ptr<TexState>> created_;
};

// ---------------------------------------------------------------------------
// 存取私有成員（明確具現化模板時不檢查存取權限，這是標準允許的寫法）。
// 只用在 fli_info_ 與 MenuManager::loadMenuPalette，兩者參考版都沒有公開介面。
// ---------------------------------------------------------------------------
template <typename Tag>
struct Robbed {
    static typename Tag::type ptr;
};
template <typename Tag>
typename Tag::type Robbed<Tag>::ptr;

template <typename Tag, typename Tag::type P>
struct Rob {
    Rob() { Robbed<Tag>::ptr = P; }
    static Rob instance;
};
template <typename Tag, typename Tag::type P>
Rob<Tag, P> Rob<Tag, P>::instance;

// ---------------------------------------------------------------------------
// 各子命令。資料夾已由 main 設給 fs_utl::File::setOriginalDataFolder。
// 回傳 0 表示成功。
// ---------------------------------------------------------------------------
extern MockSystem *g_mock;  // main 建立，所有子命令共用

int dumpPalettes(const std::string &outDir);
int dumpSprites(const std::string &outDir);
int dumpTiles(const std::string &outDir);
int dumpAnimations(const std::string &outDir);
int dumpLogos(const std::string &outDir);
int dumpFli(const std::string &outDir);
int dumpSounds(const std::string &outDir);
// kernel 的子命令另外收原版資料夾（AppContext 的 freesynd.ini 要寫）與 kernel.log 的檔案指標
int dumpKernelMissions(const std::string &dataDir, const std::string &outDir, FILE *log);
int dumpKernelSurfaces(const std::string &dataDir, const std::string &outDir, FILE *log);
int dumpKernelTicks(const std::string &dataDir, const std::string &outDir, FILE *log);
int dumpKernelTicksAll(const std::string &dataDir, const std::string &outDir, FILE *log);
int dumpKernelScenarios(const std::string &dataDir, const std::string &outDir, FILE *log);

}  // namespace oracle
