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
template struct Rob<FliInfoTag, &fs_eng::FliPlayer::fli_info_>;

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
// 檔頭 12 位元組，之後每個影格是 0xF1FA 區塊，其 size 涵蓋整個影格。
struct WalkInfo {
    size_t fileSize = 0;
    uint32_t headerSize = 0;
    int frameChunks = 0;     // 走完得到的 0xF1FA 數量
    bool exactEnd = false;   // 走到剛好等於檔案長度
    int chunkCount[32] = {};  // 子區塊類型（< 32）計數
    int otherChunks = 0;
    int zeroChunkFrames = 0;  // 子區塊數為 0 的影格
    int badNumChunks = 0;     // 影格標頭的 numChunks 與實際不符
};

WalkInfo walk(const uint8_t *d, size_t size) {
    WalkInfo w;
    w.fileSize = size;
    if (size < 12) return w;
    w.headerSize = fs_utl::READ_LE_UINT32(d);
    size_t pos = 12;
    while (pos + 16 <= size) {
        uint32_t fsz = fs_utl::READ_LE_UINT32(d + pos);
        uint16_t ftype = fs_utl::READ_LE_UINT16(d + pos + 4);
        if (ftype != 0xF1FA || fsz < 16) break;
        uint16_t nchunks = fs_utl::READ_LE_UINT16(d + pos + 6);
        w.frameChunks++;
        size_t sub = pos + 16;
        size_t end = pos + fsz;
        int actual = 0;
        while (sub + 6 <= end && sub + 6 <= size) {
            uint32_t csz = fs_utl::READ_LE_UINT32(d + sub);
            uint16_t ctype = fs_utl::READ_LE_UINT16(d + sub + 4);
            if (ctype < 32) w.chunkCount[ctype]++; else w.otherChunks++;
            actual++;
            if (csz < 6) break;
            sub += csz;
        }
        if (actual == 0) w.zeroChunkFrames++;
        if (actual != nchunks) w.badNumChunks++;
        pos += fsz;
    }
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
    json.addInt("decoded", decoded);
    json.addString("end", end);
    for (int i = 0; i < decoded; ++i) json.addString(std::to_string(i), tex->frameHashes[size_t(i)]);

    std::string base = fname;
    base = base.substr(0, base.find('.'));
    const std::string path = outDir + "/fli-" + base + ".json";

    std::printf("fli-%s: 檔頭 frames=%d %dx%d，decodeFrame 成功 %d 次（呼叫 %d 次，%s），首張調色盤色數=%d，編號不連續 %d\n",
                base.c_str(), hdr.numFrames, hdr.width, hdr.height, decoded, calls, end, firstColors, idxMismatch);
    std::printf("    結構：檔頭 size=%u 實際 %zu，0xF1FA 影格 %d，走到檔尾=%s，區塊 4:%d 7:%d 15:%d 其他類型:%d，零區塊影格 %d，numChunks 不符 %d\n",
                wi.headerSize, wi.fileSize, wi.frameChunks, wi.exactEnd ? "是" : "否", wi.chunkCount[4], wi.chunkCount[7],
                wi.chunkCount[15],
                wi.otherChunks + wi.chunkCount[11] + wi.chunkCount[12] + wi.chunkCount[13] + wi.chunkCount[16] +
                    wi.chunkCount[18],
                wi.zeroChunkFrames, wi.badNumChunks);
    return json.write(path) ? 0 : 1;
}

}  // namespace

int dumpFli(const std::string &outDir) {
    int rc = 0;
    for (const char *f : kFliFiles) rc |= dumpOne(f, outDir);
    return rc;
}

}  // namespace oracle
