// SPDX-License-Identifier: GPL-3.0-or-later
//
// fli-<檔名>.json：遊戲用到的每個 FLI 檔，逐影格雜湊。
//
// 流程與 FliMenu::handleTick 相同：只要 hasFrames() 為真就呼叫 FliPlayer::decodeFrame()，
// 回傳 -1 就停。每次 decodeFrame 成功後，FliPlayer 會把「索引畫面加調色盤」交給 FSTexture::updateStreamingTexture，
// 假的 FSTexture 在那一刻算 SHA-256（索引畫面 寬×高 位元組，接 RGBA 1024 位元組）。
//
// json 欄位：
//   frames   FLI 檔頭的影格數
//   width/height  FLI 檔頭
//   decoded  decodeFrame 實際成功的次數
//   end      "exhausted" 表示 hasFrames() 變成假而停；"invalid_chunk" 表示某次 decodeFrame 回傳 -1 而停
//   "<n>"    decodeFrame 回傳的影格編號（從 0 起）對應的雜湊
//
// 啟動前把 FliPlayer 的調色盤預設成不透明黑，並由 ORACLE_FILL 控制 new 出來的 offscreen_ 初值；
// 兩種填值輸出相同，才代表雜湊不依賴未初始化記憶體。
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>

#include "fs-engine/menus/fliplayer.h"
#include "fs-utils/io/file.h"
#include "oracle_common.h"

namespace oracle {

namespace {

struct FliInfoTag {
    using type = fs_eng::FliHeader fs_eng::FliPlayer::*;
};

// 遊戲內會用到的 FLI（gamemenufactory.cpp 的 addFliDesc 與 getShowAnimation／getLeaveAnimation）。
const char *const kFliFiles[] = {
    // addFliDesc
    "intro.dat", "mtitle.dat", "mscrenup.dat", "mgamewin.dat", "mendlose.dat", "mlosegam.dat",
    // getShowAnimation
    "moption.dat", "mbrief.dat", "mconfup.dat", "mdebrief.dat", "mresrch.dat", "mselect.dat", "mlosa.dat", "mmap.dat",
    // getLeaveAnimation
    "moptout.dat", "mbrieout.dat", "mconfout.dat", "mdeout.dat", "mresout.dat", "mselout.dat", "mlosaout.dat",
    "mmapout.dat",
};

// 只為診斷：直接走一遍檔案的影格結構，數影格與子區塊種類，不參與雜湊。
// 檔頭 12 位元組，之後是 0xF1FA 影格標頭（16 位元組）與各子區塊。
struct WalkInfo {
    size_t fileSize = 0;
    uint32_t headerSize = 0;
    int frameChunks = 0;     // 走完得到的 0xF1FA 數量
    uint32_t firstFrameSizeField = 0;  // 第一個 F1FA 標頭的 size 欄位
    bool exactEnd = false;   // 走到剛好等於檔案長度
    int chunkCount[32] = {};  // 子區塊類型（< 32）計數
    int otherChunks = 0;
    int zeroChunkFrames = 0;  // 子區塊數為 0 的影格
    int badNumChunks = 0;     // 影格標頭的 numChunks 與實際不符
    int maxPalComp = 0;       // 類型 4（COLOR_256）區塊內調色盤分量的最大值（6 位元調色盤應 <= 63）
    int partialPalChunks = 0; // 只更新部分色彩的類型 4 區塊數（FliPlayer::setPalette 的 else 分支）
};

WalkInfo walk(const uint8_t *d, size_t size) {
    WalkInfo w;
    w.fileSize = size;
    if (size < 12) return w;
    w.headerSize = fs_utl::READ_LE_UINT32(d);
    size_t pos = 12;
    bool inFrame = false;
    int actual = 0;
    uint16_t nchunks = 0;
    auto closeFrame = [&]() {
        if (!inFrame) return;
        if (actual == 0) w.zeroChunkFrames++;
        if (actual != nchunks) w.badNumChunks++;
    };
    // 與 FliPlayer::decodeFrame 相同的走法：F1FA 只佔 16 位元組標頭，子區塊接在後面各自依 size 前進。
    while (pos + 6 <= size) {
        uint32_t csz = fs_utl::READ_LE_UINT32(d + pos);
        uint16_t ctype = fs_utl::READ_LE_UINT16(d + pos + 4);
        if (ctype == 0xF1FA) {
            if (pos + 16 > size) break;
            closeFrame();
            inFrame = true;
            actual = 0;
            nchunks = fs_utl::READ_LE_UINT16(d + pos + 6);
            if (w.frameChunks == 0) w.firstFrameSizeField = csz;
            w.frameChunks++;
            pos += 16;
            continue;
        }
        if (ctype == 4 && pos + 8 <= size) {
            uint16_t npk = fs_utl::READ_LE_UINT16(d + pos + 6);
            if (pos + 10 <= size && fs_utl::READ_LE_UINT16(d + pos + 8) != 0) w.partialPalChunks++;
            size_t p = pos + 8;
            for (uint16_t k = 0; k < npk && p + 2 <= size; ++k) {
                size_t n = d[p + 1] == 0 ? 256 : d[p + 1];
                p += 2;
                for (size_t i = 0; i < n * 3 && p + i < size; ++i) {
                    if (d[p + i] > w.maxPalComp) w.maxPalComp = d[p + i];
                }
                p += n * 3;
            }
        }
        if (ctype < 32) w.chunkCount[ctype]++; else w.otherChunks++;
        actual++;
        if (csz < 6) break;
        pos += csz;
    }
    closeFrame();
    w.exactEnd = (pos == size);
    return w;
}

int dumpOne(const char *fname, const std::string &outDir) {
    // 原始位元組只為了診斷
    size_t rawSize = 0;
    std::unique_ptr<uint8_t[]> raw(fs_utl::File::loadOriginalFile(fname, rawSize));
    WalkInfo wi;
    if (raw) wi = walk(raw.get(), rawSize);

    fs_eng::FliPlayer player;
    for (auto &c : player.getPalette()) c = {0, 0, 0, 0xFF};
    auto tex = g_mock->lastTexture();  // FliPlayer 建構時建的貼圖
    if (!tex) return 1;

    if (!player.loadFliData(fname)) {
        std::fprintf(stderr, "%s：loadFliData 失敗\n", fname);
        return 1;
    }
    const fs_eng::FliHeader hdr = player.*Robbed<FliInfoTag>::ptr;

    int decoded = 0;
    int calls = 0;  // decodeFrame 被呼叫的次數
    const char *end = "exhausted";
    int firstColors = -1;
    int idxMismatch = 0;  // decodeFrame 回傳值不等於 0 起的連續編號
    JsonObject json;
    json.addInt("frames", hdr.numFrames);
    json.addInt("width", hdr.width);
    json.addInt("height", hdr.height);
    while (player.hasFrames()) {
        int nbColor = 0;
        int idx = player.decodeFrame(nbColor);
        calls++;
        if (idx == -1) {
            end = "invalid_chunk";
            break;
        }
        if (decoded == 0) firstColors = nbColor;
        if (size_t(decoded) >= tex->frameHashes.size()) {
            std::fprintf(stderr, "%s：decodeFrame 回傳 %d 但沒有送出畫面\n", fname, idx);
            return 1;
        }
        if (idx != decoded) idxMismatch++;
        decoded++;
    }
    if (decoded > 0 && hdr.width == 320 && hdr.height == 200) {
        writePpm(std::string("fli-") + fname + "-last", hdr.width, hdr.height, tex->lastFramePixels.data(), tex->lastFramePalette);
    }
    json.addInt("decoded", decoded);
    json.addString("end", end);
    for (int i = 0; i < decoded; ++i) json.addString(std::to_string(i), tex->frameHashes[size_t(i)]);

    std::string base = fname;
    base = base.substr(0, base.find('.'));
    const std::string path = outDir + "/fli-" + base + ".json";

    std::printf("fli-%s: 檔頭 frames=%d %dx%d，decodeFrame 成功 %d 次（呼叫 %d 次，%s），首張調色盤色數=%d，編號不連續 %d\n",
                base.c_str(), hdr.numFrames, hdr.width, hdr.height, decoded, calls, end, firstColors, idxMismatch);
    int otherTypes = wi.otherChunks;
    for (int t = 0; t < 32; ++t) {
        if (t != 4 && t != 7 && t != 15) otherTypes += wi.chunkCount[t];
    }
    std::printf("    結構：檔頭 size=%u 實際 %zu，首個 F1FA 的 size 欄位=%u，F1FA 影格 %d，走到檔尾=%s，子區塊 4:%d 7:%d 15:%d 其他:%d，"
                "零區塊影格 %d，numChunks 不符 %d，調色盤最大分量 %d，部分更新的調色盤區塊 %d\n",
                wi.headerSize, wi.fileSize, wi.firstFrameSizeField, wi.frameChunks, wi.exactEnd ? "是" : "否",
                wi.chunkCount[4], wi.chunkCount[7], wi.chunkCount[15], otherTypes, wi.zeroChunkFrames, wi.badNumChunks, wi.maxPalComp, wi.partialPalChunks);
    return json.write(path) ? 0 : 1;
}

}  // namespace

// 明確具現化要在包含 Rob 樣板的 namespace 內，不能放進匿名 namespace
template struct Rob<FliInfoTag, &fs_eng::FliPlayer::fli_info_>;

int dumpFli(const std::string &outDir) {
    int rc = 0;
    for (const char *f : kFliFiles) rc |= dumpOne(f, outDir);
    return rc;
}

}  // namespace oracle
