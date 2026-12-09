// SPDX-License-Identifier: GPL-3.0-or-later
//
// animations.json：OriginalFilesAnimationLoader 讀 HELE-0.ANI、HFRA-0.ANI、HSTA-0.ANI 後
// AnimationManager 內的三張表。遊戲啟動時的 checkLoadIsOk() 也照樣呼叫一次，用來確認參考版自己的一致性檢查通過。
//
// tables 的編碼：先 firstFramePerAnim_（u16 擴成 i32），再 frames_ 每筆 firstElement、width、height、flags、nextFrame，
// 再 elements_ 每筆 sprite（已除以 6）、off_x、off_y、flipped（0/1）、nextElement，全部小端序 i32 串接。
// table_anims、table_frames、table_elements 是三段各自的雜湊，只為了定位差異。
#include <cstdio>
#include <exception>
#include <memory>

#include "fs-engine/gfx/animationloader.h"
#include "fs-engine/gfx/animationmanager.h"
#include "fs-utils/io/file.h"
#include "oracle_common.h"

namespace oracle {

namespace {

// AnimationManager 的三張表是 protected，衍生一層取出。
class ProbeAnimMgr : public fs_eng::AnimationManager {
public:
    const std::vector<uint16_t> &anims() const { return firstFramePerAnim_; }
    const std::vector<fs_eng::GameSpriteFrame> &frames() const { return frames_; }
    const std::vector<fs_eng::GameSpriteFrameElement> &elements() const { return elements_; }
};

}  // namespace

int dumpAnimations(const std::string &outDir) {
    ProbeAnimMgr am;
    fs_eng::OriginalFilesAnimationLoader loader;
    loader.loadAnimations(am);

    bool checkOk = true;
    try {
        am.checkLoadIsOk();  // 內部會用 SpriteManager 載入 hspr-0（假 System 接住貼圖）
    } catch (const std::exception &e) {
        checkOk = false;
        std::fprintf(stderr, "checkLoadIsOk 丟出例外：%s\n", e.what());
    }

    Sha256 all, hAnims, hFrames, hElements;
    auto put = [&](Sha256 &part, int32_t v) {
        all.updateLeI32(v);
        part.updateLeI32(v);
    };
    for (uint16_t a : am.anims()) put(hAnims, int32_t(a));
    for (const auto &f : am.frames()) {
        put(hFrames, int32_t(f.firstElement));
        put(hFrames, int32_t(f.width));
        put(hFrames, int32_t(f.height));
        put(hFrames, int32_t(f.flags));
        put(hFrames, int32_t(f.nextFrame));
    }
    int maxSprite = 0;
    for (const auto &e : am.elements()) {
        put(hElements, int32_t(e.sprite));
        put(hElements, int32_t(e.off_x));
        put(hElements, int32_t(e.off_y));
        put(hElements, e.flipped ? 1 : 0);
        put(hElements, int32_t(e.nextElement));
        if (e.sprite > maxSprite) maxSprite = e.sprite;
    }

    // 載入器裡的 assert（sprite 為 6 的倍數）在 Release 不執行，這裡直接檢查原始檔，只印不寫入 json。
    {
        size_t size = 0;
        std::unique_ptr<uint8_t[]> raw(fs_utl::File::loadOriginalFile("HELE-0.ANI", size));
        int notMul6 = 0;
        for (size_t i = 0; raw && i + 10 <= size; i += 10) {
            if (fs_utl::READ_LE_UINT16(raw.get() + i) % 6 != 0) notMul6++;
        }
        std::printf("animations: HELE-0.ANI 內 sprite 欄位不是 6 的倍數的筆數 = %d\n", notMul6);
    }

    JsonObject json;
    json.addInt("anims", int64_t(am.anims().size()));
    json.addInt("frames", int64_t(am.frames().size()));
    json.addInt("elements", int64_t(am.elements().size()));
    json.addString("tables", all.finalHex());
    json.addString("table_anims", hAnims.finalHex());
    json.addString("table_frames", hFrames.finalHex());
    json.addString("table_elements", hElements.finalHex());

    std::printf("animations: anims=%zu frames=%zu elements=%zu 最大 sprite 編號=%d checkLoadIsOk=%s\n", am.anims().size(),
                am.frames().size(), am.elements().size(), maxSprite, checkOk ? "通過" : "失敗");
    return json.write(outDir + "/animations.json") ? 0 : 1;
}

}  // namespace oracle
