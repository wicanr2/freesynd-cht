// SPDX-License-Identifier: GPL-3.0-or-later
//
// sounds-<tab>.json：SoundManager::loadSounds(tab, dat, 向量) 逐筆送進混音器（Sound::loadSound）的樣本。
// 假的 Audio 回傳會記錄 loadSound 收到位元組的假 Sound，因此雜湊包含參考版對樣本 13、24、25 的取樣率修補。
//
// 編號規則：SoundManager 把 SOUND-0 與 SOUND-1 載入同一個向量（InGameSample 的值就是這個向量的索引），
// ISNDS-0 與 ISNDS-1 同理載入 introSounds_。所以 sounds-sound-1.json 的編號接在 sounds-sound-0.json 之後。
// 參考版略過大小 <= 144 的樣本，所以編號與 tab 內的筆序不同；skipped 列出被略過的 tab 筆序（從 0 起）。
//
// json 欄位：
//   count    這個 tab 實際載入的樣本數
//   entries  載入迴圈走過的 tab 筆數（含被略過的）
//   base     這個 tab 第一個樣本在向量內的索引
//   skipped  被略過的 tab 筆序，陣列
//   "<k>"    k = base + 本檔內順序，值 "<樣本位元組數>:<SHA-256>"
#include <cctype>
#include <cstdio>
#include <memory>
#include <string>
#include <vector>

#include "fs-engine/sound/audio.h"
#include "fs-engine/sound/soundmanager.h"
#include "fs-utils/io/file.h"
#include "oracle_common.h"

namespace oracle {

namespace {

struct LoadedSample {
    uint32_t size;
    std::string hash;
    int byte1e;  // 樣本第 0x1e 位元組（參考版對部分樣本會改寫這個取樣率位元組），-1 表示樣本不到 31 位元組
};

class CaptureSound : public fs_eng::Sound {
public:
    explicit CaptureSound(std::vector<LoadedSample> *log) : log_(log) {}
    void play(int, int) const override {}
    void stop(int) const override {}
    bool setVolume(int) override { return true; }
    bool loadSound(uint8_t *soundData, uint32_t size) override {
        log_->push_back({size, sha256Hex(soundData, size), size > 0x1e ? int(soundData[0x1e]) : -1});
        return true;
    }

private:
    std::vector<LoadedSample> *log_;
};

class CaptureAudio : public fs_eng::Audio {
public:
    std::vector<LoadedSample> log;

    bool init(EFrequency, EFormat, EChannel, int) override { return true; }
    bool isInitialized() override { return true; }
    bool quit() override { return true; }
    int getMaxVolume() override { return 128; }
    void setMusicVolume(int) override {}
    int getMusicVolume() override { return 0; }
    void setSoundVolume(int, int) override {}
    int getSoundVolume(int) override { return 0; }
    void stopSound(int) override {}
    std::unique_ptr<fs_eng::Sound> createSound() override { return std::make_unique<CaptureSound>(&log); }
    bool openFile(std::string) override { return true; }
    void playMusic(int, bool) override {}
    void stopMusic() override {}
    void pauseMusic() override {}
    void resumeMusic() override {}
};

// 取出 protected 的載入函式與兩個向量。
class ProbeSoundMgr : public fs_eng::SoundManager {
public:
    void attach(fs_eng::Audio *a) { audio_ = a; }
    void loadTab(const std::string &tab, const std::string &dat, bool intro) {
        loadSounds(tab, dat, intro ? introSounds_ : sounds_);
    }
};

struct TabSpec {
    const char *tab;
    const char *dat;
    bool intro;
};

// 與 SoundManager::loadSounds(SampleSet) 的呼叫順序相同：遊戲 0、1，然後 intro 0、1。
const TabSpec kTabs[] = {
    {"SOUND-0.TAB", "SOUND-0.DAT", false},
    {"SOUND-1.TAB", "SOUND-1.DAT", false},
    {"ISNDS-0.TAB", "ISNDS-0.DAT", true},
    {"ISNDS-1.TAB", "ISNDS-1.DAT", true},
};

}  // namespace

int dumpSounds(const std::string &outDir) {
    CaptureAudio audio;
    ProbeSoundMgr mgr;
    mgr.attach(&audio);

    size_t baseGame = 0, baseIntro = 0;
    for (const auto &spec : kTabs) {
        size_t before = audio.log.size();
        mgr.loadTab(spec.tab, spec.dat, spec.intro);
        const size_t loaded = audio.log.size() - before;

        // tab 筆數與被略過的筆序，只為了對應編號。迴圈界限與 SoundManager::loadSounds 相同。
        size_t tabSize = 0, datSize = 0;
        std::unique_ptr<uint8_t[]> tab(fs_utl::File::loadOriginalFile(spec.tab, tabSize));
        std::unique_ptr<uint8_t[]> dat(fs_utl::File::loadOriginalFile(spec.dat, datSize));
        if (!tab || !dat) return 1;
        std::vector<int> skipped;
        uint64_t total = 0;
        int entries = 0;
        for (int i = 0, n = 0; i < int(tabSize) - 32; i += 32, ++n) {
            uint32_t sz = fs_utl::READ_LE_UINT32(tab.get() + 58 + size_t(i));
            if (sz <= 144) skipped.push_back(n);
            total += sz;
            entries++;
        }

        size_t &base = spec.intro ? baseIntro : baseGame;
        JsonObject json;
        json.addInt("count", int64_t(loaded));
        json.addInt("entries", entries);
        json.addInt("base", int64_t(base));
        std::string arr = "[";
        for (size_t i = 0; i < skipped.size(); ++i) arr += (i ? "," : "") + std::to_string(skipped[i]);
        json.addRaw("skipped", arr + "]");
        for (size_t k = 0; k < loaded; ++k) {
            const LoadedSample &s = audio.log[before + k];
            json.addString(std::to_string(base + k), std::to_string(s.size) + ":" + s.hash);
        }

        std::string name = spec.tab;
        name = name.substr(0, name.find('.'));
        for (auto &c : name) c = char(std::tolower(static_cast<unsigned char>(c)));
        std::printf("sounds-%s: tab %zu 位元組、%d 筆、載入 %zu、略過 %zu、base=%zu；樣本總長 %llu，dat %zu 位元組%s\n",
                    name.c_str(), tabSize, entries, loaded, skipped.size(), base, (unsigned long long)total, datSize,
                    total > datSize ? "（樣本總長超過 dat，memcpy 會越界讀）" : "");
        // 參考版以「向量內第 13、24、25 個樣本」為條件改寫第 0x1e 位元組（0x9c、0x9c、0x38），這個條件對遊戲與 intro 兩個向量都成立
        for (size_t ord : {size_t(13), size_t(24), size_t(25)}) {
            if (ord > base && ord <= base + loaded) {
                std::printf("    向量內第 %zu 個樣本（編號 %zu）第 0x1e 位元組 = 0x%02x\n", ord, ord - 1, audio.log[before + (ord - 1 - base)].byte1e);
            }
        }
        base += loaded;
        if (!json.write(outDir + "/sounds-" + name + ".json")) return 1;
    }
    return 0;
}

}  // namespace oracle
