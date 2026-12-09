// SPDX-License-Identifier: GPL-3.0-or-later
//
// kernel 對拍：任務載入摘要與逐 tick 模擬軌跡。
//
// kernel-missions.json：新遊戲狀態下逐關 MissionManager::loadMission(n)（含 setSurfaces），在 Mission::start 之前取樣。
// kernel-ticks-missionNN.json：同樣載入後 start，不給玩家指令，以固定的 elapsed 反覆呼叫 Mission::handleTick。
//
// 每個類別的欄位摘要文字與 rust/crates/fs-kernel/src/model/mission_dump.rs 逐字相同。文字含任務資料
// （座標、群組、動畫編號），只算行數與 SHA-256，不寫進任何檔案。
//
// 參考版的成員多為 private／protected，本檔在引入 FreeSynd 標頭前把兩者定義成 public（與 kmeta/golden.cpp 相同做法），
// 直接讀成員，不改參考版原始碼。
#include <algorithm>
#include <array>
#include <cassert>
#include <cmath>
#include <concepts>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <filesystem>
#include <format>
#include <fstream>
#include <functional>
#include <iostream>
#include <list>
#include <map>
#include <memory>
#include <queue>
#include <random>
#include <set>
#include <sstream>
#include <stack>
#include <stdexcept>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

#include <fcntl.h>
#include <unistd.h>

#define private public
#define protected public
#include "fs-utils/io/file.h"
#include "fs-utils/misc/timer.h"
#include "fs-engine/appcontext.h"
#include "fs-engine/gfx/animationloader.h"
#include "fs-engine/gfx/animationmanager.h"
#include "fs-engine/gfx/tilemanager.h"
#include "fs-engine/sound/soundmanager.h"
#include "fs-kernel/ia/actions.h"
#include "fs-kernel/ia/behaviour.h"
#include "fs-kernel/mgr/agentmanager.h"
#include "fs-kernel/mgr/missionmanager.h"
#include "fs-kernel/mgr/modmanager.h"
#include "fs-kernel/mgr/weaponmanager.h"
#include "fs-kernel/model/agent.h"
#include "fs-kernel/model/mission.h"
#include "fs-kernel/model/objectivedesc.h"
#include "fs-kernel/model/ped.h"
#include "fs-kernel/model/research.h"
#include "fs-kernel/model/sfxobject.h"
#include "fs-kernel/model/squad.h"
#include "fs-kernel/model/static.h"
#include "fs-kernel/model/train.h"
#include "fs-kernel/model/vehicle.h"
#include "fs-kernel/model/weapon.h"
#undef private
#undef protected

#include "oracle_common.h"

namespace oracle {

namespace {

using namespace fs_knl;

// ---------------------------------------------------------------------------
// 文字工具，對應 mission_dump.rs 的 tp／opt／b／list。
// ---------------------------------------------------------------------------
std::string fmt(const char *f, ...) __attribute__((format(printf, 1, 2)));
std::string fmt(const char *f, ...) {
    char buf[512];
    va_list ap;
    va_start(ap, f);
    int n = std::vsnprintf(buf, sizeof buf, f, ap);
    va_end(ap);
    if (n < 0) return std::string();
    if (static_cast<size_t>(n) < sizeof buf) return std::string(buf, static_cast<size_t>(n));
    std::string big(static_cast<size_t>(n) + 1, '\0');
    va_start(ap, f);
    std::vsnprintf(big.data(), big.size(), f, ap);
    va_end(ap);
    big.resize(static_cast<size_t>(n));
    return big;
}

std::string tp(const TilePoint &p) { return fmt("%d,%d,%d,%d,%d,%d", p.tx, p.ty, p.tz, p.ox, p.oy, p.oz); }

int b(bool v) { return v ? 1 : 0; }

std::string list(const std::vector<std::string> &items) {
    if (items.empty()) return "-";
    std::string s;
    for (size_t i = 0; i < items.size(); ++i) {
        if (i) s += ',';
        s += items[i];
    }
    return s;
}

// Rust 的 `{:#x}`：一律帶 0x，0 寫成 0x0（printf 的 %#x 對 0 不加前綴，所以不用它）
std::string hex(uint32_t v) { return fmt("0x%x", v); }

// 容器索引。找不到時回傳 -1，輸出時寫成 "-"。
template <typename T, typename P>
long indexOf(const std::vector<T> &v, P *p) {
    if (!p) return -1;
    for (size_t i = 0; i < v.size(); ++i) {
        if (&*v[i] == p) return static_cast<long>(i);
    }
    return -1;
}

std::string optIdx(long i) { return i < 0 ? "-" : std::to_string(i); }

// 摘要中出現 Rust 端用 `{:?}` 輸出的動作種類時累計，對拍會不一致，記到 kernel.log 方便定位。
int g_unmappedActions = 0;

class Dumper {
public:
    explicit Dumper(Mission *m) : m_(m) {}

    long pedIdx(PedInstance *p) const { return indexOf(m_->peds_, p); }
    long vehIdx(Vehicle *v) const { return indexOf(m_->vehicles_, v); }
    long staIdx(Static *s) const { return indexOf(m_->statics_, s); }

    std::string objRef(MapObject *o) const {
        if (auto *p = dynamic_cast<PedInstance *>(o)) return "P" + optIdx(pedIdx(p));
        if (auto *v = dynamic_cast<Vehicle *>(o)) return "V" + optIdx(vehIdx(v));
        if (auto *s = dynamic_cast<Static *>(o)) return "S" + optIdx(staIdx(s));
        if (auto *w = dynamic_cast<WeaponInstance *>(o)) return "W" + std::to_string(w->id());
        return "?";
    }

    std::string actionText(MovementAction *a) const {
        std::string k;
        if (auto *w = dynamic_cast<WalkAction *>(a)) {
            k = "Walk(" + tp(w->destLocT_) + ")";
        } else if (auto *wd = dynamic_cast<WalkToDirectionAction *>(a)) {
            k = fmt("WalkToDirection(%d,%d,%d;%d)", wd->destLocW_.x, wd->destLocW_.y, wd->destLocW_.z, wd->maxDistanceToWalk_);
        } else if (auto *t = dynamic_cast<TriggerAction *>(a)) {
            k = fmt("Trigger(%d,%d,%d;%d)", t->centerLoc_.x, t->centerLoc_.y, t->centerLoc_.z, static_cast<int>(t->range_));
        } else if (dynamic_cast<EscapeAction *>(a)) {
            k = "Escape";
        } else if (auto *r = dynamic_cast<ResetScriptedAction *>(a)) {
            k = fmt("ResetScripted(%d)", static_cast<int>(r->sourceToReset_));
        } else if (dynamic_cast<ReplaceCurrentAction *>(a)) {
            k = "ReplaceCurrent";
        } else if (auto *e = dynamic_cast<EnterVehicleAction *>(a)) {
            k = "EnterVehicle(V" + optIdx(vehIdx(e->pVehicle_)) + ")";
        } else if (auto *d = dynamic_cast<DriveVehicleAction *>(a)) {
            k = "DriveVehicle(V" + optIdx(vehIdx(d->pVehicle_)) + ";" + tp(d->dest_) + ")";
        } else if (auto *dt = dynamic_cast<DriveTrainAction *>(a)) {
            k = "DriveTrain(V" + optIdx(vehIdx(dt->pTrain_)) + ";" + tp(dt->dest_) + ")";
        } else if (auto *wt = dynamic_cast<WaitAction *>(a)) {
            k = wt->waitType_ == WaitAction::kWaitTime ? "Wait(time)" : "Wait(weapon)";
        } else {
            // Rust 以 Debug 格式輸出其他種類，無法逐字重現
            ++g_unmappedActions;
            k = "?unmapped";
        }
        switch (a->source_) {
            case Action::kActionNotScripted:
                return k + "@ns";
            case Action::kActionDefault:
                return k;
            case Action::kActionAlt:
                return k + "@alt";
        }
        return k;
    }

    std::string behaviourText(BehaviourComponent *c) const {
        if (auto *ca = dynamic_cast<CommonAgentBehaviourComponent *>(c)) return fmt("CommonAgent(%u)", ca->healthTimer_.i_max_);
        if (auto *pe = dynamic_cast<PersuaderBehaviourComponent *>(c)) return fmt("Persuader(%d)", pe->persuadotronRange_);
        if (dynamic_cast<PersuadedBehaviourComponent *>(c)) return "Persuaded";
        if (dynamic_cast<PanicComponent *>(c)) return fmt("Panic(%d)", b(c->enabled_));
        if (dynamic_cast<PoliceBehaviourComponent *>(c)) return "Police";
        if (dynamic_cast<AgentDefenseBehaviourComponent *>(c)) return "AgentDefense";
        if (dynamic_cast<PlayerHostileBehaviourComponent *>(c)) return "PlayerHostile";
        if (dynamic_cast<GuardAreaBehaviourComponent *>(c)) return "GuardArea";
        return "?";
    }

    std::string pedLine(size_t i, PedInstance *p) const {
        std::string s = fmt("ped i=%zu id=%u type=%u our=%d pos=%s size=%d,%d,%d dir=%d hp=%d/%d state=%s desc=%s og=%u/%u", i,
                            static_cast<unsigned>(p->id()), static_cast<unsigned>(p->type_), b(p->is_our_), tp(p->pos_).c_str(),
                            p->size_x_, p->size_y_, p->size_z_, p->dir_, p->health_, p->start_health_, hex(p->state_).c_str(),
                            hex(p->desc_state_).c_str(), p->obj_group_id_, p->obj_group_def_);
        std::vector<std::string> enemy;
        for (const auto &kv : p->enemy_group_defs_) enemy.push_back(fmt("%u:%u", kv.first, kv.second));
        s += fmt(" enemy=%s sight=%d tm=%d acc=%.4f speed=%d/%d veh=%s panicimm=%d", list(enemy).c_str(), p->sight_range_,
                 static_cast<int>(p->tm_before_check_), p->base_mod_acc_, p->speed_, p->maxSpeed_,
                 optIdx(vehIdx(p->in_vehicle_)).c_str(), b(p->panicImmuned_));
        std::vector<std::string> wpn;
        for (WeaponInstance *w : p->weapons_) wpn.push_back(std::to_string(w->id()));
        s += " wpn=" + list(wpn) + " sel=" + (p->selectedWeapon_ ? std::to_string(p->selectedWeapon_->id()) : std::string("-"));
        for (IPAStim *ipa : {&p->adrenaline_, &p->intelligence_, &p->perception_}) {
            s += fmt(" ipa=%u,%u,%u", static_cast<unsigned>(ipa->amount()), static_cast<unsigned>(ipa->dependency()),
                     static_cast<unsigned>(ipa->effect()));
        }
        std::vector<std::string> mods;
        for (int t = Mod::MOD_LEGS; t <= Mod::MOD_BRAIN; ++t) {
            Mod *pm = p->slots_[t];
            mods.push_back(std::to_string(pm ? static_cast<int>(pm->getVersion()) + 1 : 0));
        }
        std::vector<std::string> beh;
        for (BehaviourComponent *c : p->behaviour_.compLst_) beh.push_back(behaviourText(c));
        std::vector<MovementAction *> chain;
        for (MovementAction *a = p->defaultAction_; a && chain.size() < 10000; a = a->pNext_) chain.push_back(a);
        std::string cur = "-";
        if (p->currentAction_) {
            auto it = std::find(chain.begin(), chain.end(), p->currentAction_);
            cur = it == chain.end() ? std::string("x") : std::to_string(it - chain.begin());
        }
        std::vector<std::string> acts;
        for (MovementAction *a : chain) acts.push_back(actionText(a));
        s += " mods=" + list(mods) + " beh=" + list(beh) + " cur=" + cur + " acts=" + list(acts) +
             fmt(" anim=%u", static_cast<unsigned>(p->animationPlayer_->currentAnimationId()));
        return s;
    }

    // 類別 cat 的摘要文字，每個物件一行、行尾 '\n'。
    std::string category(const std::string &cat) const {
        std::string s;
        if (cat == "map") {
            std::vector<std::string> squad;
            for (size_t i = 0; i < 4; ++i) squad.push_back(optIdx(pedIdx(m_->getSquad()->member(i))));
            s += fmt("map id=%u dims=%d,%d,%d wh=%d,%d min=%d,%d max=%d,%d squad=%s\n", static_cast<unsigned>(m_->mapId()),
                     m_->mmax_x_, m_->mmax_y_, m_->mmax_z_, m_->mapWidth(), m_->mapHeight(), m_->minX(), m_->minY(),
                     m_->maxX(), m_->maxY(), list(squad).c_str());
        } else if (cat == "peds") {
            for (size_t i = 0; i < m_->peds_.size(); ++i) s += pedLine(i, m_->peds_[i]) + "\n";
        } else if (cat == "vehicles") {
            for (size_t i = 0; i < m_->vehicles_.size(); ++i) {
                Vehicle *v = m_->vehicles_[i];
                const char *kind = "car";
                long next = -1, driver = -1;
                bool xaxis = false;
                if (auto *h = dynamic_cast<TrainHead *>(v)) {
                    kind = "head";
                    next = vehIdx(h->pNextBody_);
                    xaxis = h->moveOnXaxis_;
                } else if (auto *tb = dynamic_cast<TrainBody *>(v)) {
                    kind = "body";
                    next = vehIdx(tb->pNextBody_);
                    xaxis = tb->moveOnXaxis_;
                } else if (auto *car = dynamic_cast<GenericCar *>(v)) {
                    driver = pedIdx(car->pDriver_);
                }
                std::vector<std::string> pass;
                for (PedInstance *pp : v->passengers_) pass.push_back(optIdx(pedIdx(pp)));
                s += fmt("veh i=%zu id=%u type=%u kind=%s pos=%s dir=%d hp=%d/%d speed=%d/%d next=%s xaxis=%d driver=%s pass=%s "
                         "reg=%u burnt=%u anim=%u\n",
                         i, static_cast<unsigned>(v->id()), static_cast<unsigned>(v->type_), kind, tp(v->pos_).c_str(), v->dir_,
                         v->health_, v->start_health_, v->speed_, v->maxSpeed_, optIdx(next).c_str(), b(xaxis),
                         optIdx(driver).c_str(), list(pass).c_str(), static_cast<unsigned>(v->regularAnimation_),
                         static_cast<unsigned>(v->burntAnimation_),
                         static_cast<unsigned>(v->animationPlayer_->currentAnimationId()));
            }
        } else if (cat == "statics") {
            for (size_t i = 0; i < m_->statics_.size(); ++i) {
                Static *st = m_->statics_[i].get();
                std::string door = "-";
                if (auto *d = dynamic_cast<Door *>(st)) door = std::to_string(static_cast<int>(d->state_));
                if (auto *ld = dynamic_cast<LargeDoor *>(st)) door = std::to_string(static_cast<int>(ld->state_));
                s += fmt("sta i=%zu id=%u type=%d pos=%s size=%d,%d,%d ori=%d dir=%d hp=%d/%d excl=%d door=%s draw=%d anim=%u\n", i,
                         static_cast<unsigned>(st->id()), static_cast<int>(st->type_), tp(st->pos_).c_str(), st->size_x_,
                         st->size_y_, st->size_z_, st->orientation_, st->dir_, st->health_, st->start_health_,
                         b(st->excludedFromBlockers_), door.c_str(), b(st->isDrawable_),
                         static_cast<unsigned>(st->animationPlayer_->currentAnimationId()));
            }
        } else if (cat == "weapons") {
            // 與 Rust 相同：先列地上的（weaponsOnGround_ 的順序），再依行人順序列身上的
            std::vector<std::pair<WeaponInstance *, bool>> order;
            for (WeaponInstance *w : m_->weaponsOnGround_) order.emplace_back(w, true);
            for (PedInstance *p : m_->peds_) {
                for (WeaponInstance *w : p->weapons_) order.emplace_back(w, false);
            }
            for (auto &[w, ground] : order) {
                s += fmt("wpn oid=%u type=%d ground=%d pos=%s owner=%s ammo=%d draw=%d hp=%d/%d anim=%u\n",
                         static_cast<unsigned>(w->id()), static_cast<int>(w->pWeaponClass_->getType()), b(ground),
                         tp(w->pos_).c_str(), optIdx(pedIdx(w->pOwner_)).c_str(), w->ammo_remaining_, b(w->isDrawable_),
                         w->health_, w->start_health_, static_cast<unsigned>(w->animationPlayer_->currentAnimationId()));
            }
        } else if (cat == "sfx") {
            for (size_t i = 0; i < m_->sfx_objects_.size(); ++i) {
                SFXObject *so = m_->sfx_objects_[i].get();
                s += fmt("sfx i=%zu id=%u type=%d draw=%d anim=%u\n", i, static_cast<unsigned>(so->id()), static_cast<int>(so->type_),
                         b(so->isDrawable_), static_cast<unsigned>(so->animationPlayer_->currentAnimationId()));
            }
        } else if (cat == "objectives") {
            for (size_t i = 0; i < m_->objectives_.size(); ++i) {
                ObjectiveDesc *o = m_->objectives_[i];
                const char *kind = "?";
                std::string extra;
                if (auto *el = dynamic_cast<ObjEliminate *>(o)) {
                    kind = "Eliminate";
                    extra = fmt("grp=%u", el->groupDefMask_);
                } else if (dynamic_cast<ObjPersuade *>(o)) {
                    kind = "Persuade";
                } else if (dynamic_cast<ObjAssassinate *>(o)) {
                    kind = "Assassinate";
                } else if (dynamic_cast<ObjProtect *>(o)) {
                    kind = "Protect";
                } else if (dynamic_cast<ObjDestroyVehicle *>(o)) {
                    kind = "DestroyVehicle";
                } else if (dynamic_cast<ObjUseVehicle *>(o)) {
                    kind = "UseVehicle";
                } else if (dynamic_cast<ObjTakeWeapon *>(o)) {
                    kind = "TakeWeapon";
                } else if (auto *ev = dynamic_cast<ObjEvacuate *>(o)) {
                    kind = "Evacuate";
                    std::vector<std::string> peds;
                    for (PedInstance *p : ev->pedsToEvacuate) peds.push_back(optIdx(pedIdx(p)));
                    extra = fmt("loc=%d,%d,%d peds=%s", ev->objectiveLocw_.x, ev->objectiveLocw_.y, ev->objectiveLocw_.z,
                                list(peds).c_str());
                }
                std::string target = "-";
                if (auto *to = dynamic_cast<TargetObjective *>(o)) target = to->p_target_ ? objRef(to->p_target_) : "-";
                s += fmt("obj i=%zu kind=%s status=%d target=%s %s msg=%s\n", i, kind, static_cast<int>(o->status), target.c_str(),
                         extra.c_str(), o->msg.c_str());
            }
        } else {
            throw std::runtime_error("unknown dump category " + cat);
        }
        return s;
    }

private:
    Mission *m_;
};

// "<行數>:<SHA-256>"。每行以 '\n' 結尾，行數即換行數（Rust 端為 str::lines().count()）。
std::string linesHash(const std::string &text) {
    size_t lines = static_cast<size_t>(std::count(text.begin(), text.end(), '\n'));
    if (!text.empty() && text.back() != '\n') ++lines;
    return std::to_string(lines) + ":" + sha256Hex(reinterpret_cast<const uint8_t *>(text.data()), text.size());
}

size_t lineCount(const std::string &v) { return static_cast<size_t>(std::strtoul(v.c_str(), nullptr, 10)); }

const std::array<const char *, 7> kCategories = {"map", "peds", "vehicles", "statics", "weapons", "sfx", "objectives"};
// 逐 tick 軌跡取樣的類別（mission_dump.rs 的順序）
const std::array<const char *, 4> kTickCategories = {"peds", "vehicles", "statics", "weapons"};

// ---------------------------------------------------------------------------
// 參考版的單例與新遊戲狀態。
// ---------------------------------------------------------------------------

// SoundManager 單例：kernel 在模擬中會呼叫 g_SoundMgr.play，這裡停用音效（canUseAudio() 為假，不碰 Audio）。
class SilentSoundMgr : public fs_eng::SoundManager {
public:
    SilentSoundMgr() {
        audio_ = nullptr;
        disabled_ = true;
    }
};

struct KernelWorld {
    fs_eng::AppContext ctx;
    fs_eng::AnimationManager anim;
    SilentSoundMgr sound;
    fs_eng::TileManager tiles;
    WeaponManager weapons;
    ModManager mods;
    AgentManager agents;
    MissionManager missions;

    KernelWorld() : missions(&tiles) {
        agents.setWeaponManager(&weapons);
        agents.setModManager(&mods);
    }

    // freesynd.ini 指向參考版自己的 data/ 與原版資料；user.conf 設英文（language = 4）、聰明 AI 照預設。
    bool init(const std::string &dataDir, const std::string &freesyndData, const std::string &workDir) {
        namespace fs = std::filesystem;
        fs::create_directories(workDir + "/conf");
        fs::create_directories(workDir + "/user");
        {
            std::ofstream ini(workDir + "/conf/freesynd.ini");
            ini << "freesynd_data_dir = " << freesyndData << "\n";
            ini << "data_dir = " << dataDir << "\n";
            std::ofstream uc(workDir + "/user/user.conf");
            uc << "language = 4\n";
            uc << "save_data_dir = " << workDir << "/save\n";
        }
        ctx.readConfiguration(workDir + "/conf", workDir + "/user");
        if (ctx.currLanguage() != fs_eng::ENGLISH) {
            std::fprintf(stderr, "kernel：語言不是英文\n");
            return false;
        }
        if (!tiles.loadTiles()) {
            std::fprintf(stderr, "kernel：TileManager::loadTiles 失敗\n");
            return false;
        }
        fs_eng::OriginalFilesAnimationLoader loader;
        loader.loadAnimations(anim);
        // AnimWindow 0x24（第 32、34 關）播放編號 1975、1976 的動畫，HSTA 只有 1970 個，AnimationManager::lastFrame
        // 讀 firstFramePerAnim_ 的尾端之外（未定義行為）。push_back 建出的向量容量大於大小，讀到的是容量內未初始化的部分，
        // 結果隨 ORACLE_FILL 改變（0xAA 時越界當機）。這裡把容量內、大小之外的部分清成 0（不重新配置），
        // 讓結果固定為「讀到 0」，與記憶體初值為 0 的執行相同。
        const size_t n = anim.firstFramePerAnim_.size();
        if (anim.firstFramePerAnim_.capacity() <= 1976) {
            std::fprintf(stderr, "kernel：firstFramePerAnim_ 容量 %zu，編號 1976 在配置之外\n", anim.firstFramePerAnim_.capacity());
        }
        anim.firstFramePerAnim_.resize(anim.firstFramePerAnim_.capacity());
        anim.firstFramePerAnim_.resize(n);
        return true;
    }

    // 新遊戲：靜態計數器回到行程初值，依序 WeaponManager::reset、ModManager::reset、AgentManager::reset(false)
    // （與 Rust 測試的 IdCounters::default() 加同樣順序的 reset 相同）。
    void newGame() {
        WeaponInstance::weaponIdCnt = 0;
        Agent::agentCnt = 1;
        Research::researchCnt = 1;
        SFXObject::sfxIdCnt = 0;
        weapons.reset();
        mods.reset();
        agents.reset(false);
    }

    // 播種後載入第 n 關（loadMission 含 setSurfaces 與調色盤）。
    Mission *load(int n, uint32_t randSeed, uint32_t mtSeed) {
        missions.destroyMission();
        newGame();
        srand(randSeed);
        oracleSeedMissionRng(mtSeed);
        return missions.loadMission(n, kPaletteId);
    }

    static constexpr int kPaletteId = 1;
};

// 參考版的 FSERR／FSINFO 與 createObjectives 的 printf 直接寫 stdout。kernel 子命令執行期間把 stdout 轉到
// 輸出資料夾的 kernel-lib.log（不收進 expected/），讓 dump.log 只含解碼子命令的統計。
class StdoutToFile {
public:
    explicit StdoutToFile(const std::string &path) {
        std::fflush(stdout);
        saved_ = dup(1);
        int fd = open(path.c_str(), O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (fd >= 0) {
            dup2(fd, 1);
            close(fd);
        }
    }
    ~StdoutToFile() {
        std::fflush(stdout);
        if (saved_ >= 0) {
            dup2(saved_, 1);
            close(saved_);
        }
    }

private:
    int saved_ = -1;
};

const char *missionStatusName(Mission *m) {
    if (m->isRunning()) return "running";
    if (m->completed()) return "completed";
    if (m->failed()) return "failed";
    return "other";
}

// 除錯：環境變數 ORACLE_KERNEL_TEXT_DIR 有設時，把摘要文字寫到該資料夾（與 Rust 測試的 FSR_KERNEL_DUMP_DIR 同名同格式）。
// 文字含任務資料，只寫到本機暫存資料夾，不可放進 repo。
void writeDebugText(const std::string &name, const std::string &text) {
    const char *dir = std::getenv("ORACLE_KERNEL_TEXT_DIR");
    if (!dir) return;
    std::ofstream out(std::string(dir) + "/" + name, std::ios::binary);
    out.write(text.data(), static_cast<std::streamsize>(text.size()));
}

std::string freesyndDataDir() {
    const char *d = std::getenv("ORACLE_FREESYND_DATA");
    return d ? d : "/cache/src/data";
}

}  // namespace

// ---------------------------------------------------------------------------
// kernel-missions：50 關的載入摘要。
// ---------------------------------------------------------------------------
int dumpKernelMissions(const std::string &dataDir, const std::string &outDir, FILE *log) {
    StdoutToFile redirect(outDir + "/kernel-lib.log");
    KernelWorld world;
    if (!world.init(dataDir, freesyndDataDir(), outDir + "/kernel-work")) return 1;

    JsonObject json;
    std::array<size_t, kCategories.size()> totals{};
    std::string table;
    g_unmappedActions = 0;
    for (int n = 1; n <= 50; ++n) {
        // srand(n)：與 Rust 測試的 GameRng::with_seed(n) 相同（rand() 與 mt19937 都以 n 播種）
        Mission *m = world.load(n, static_cast<uint32_t>(n), static_cast<uint32_t>(n));
        if (!m) {
            std::fprintf(stderr, "kernel-missions：第 %d 關載入失敗\n", n);
            return 1;
        }
        Dumper d(m);
        for (size_t k = 0; k < kCategories.size(); ++k) {
            const std::string text = d.category(kCategories[k]);
            writeDebugText(fmt("mission%02d.%s.txt", n, kCategories[k]), text);
            std::string v = linesHash(text);
            totals[k] += lineCount(v);
            json.addString(fmt("mission%02d.%s", n, kCategories[k]), v);
        }
        size_t carried = 0, inVehicle = 0;
        for (PedInstance *p : m->peds_) {
            carried += p->weapons_.size();
            if (p->in_vehicle_) ++inVehicle;
        }
        // 與 Rust 測試的每關計數表逐字相同
        table += fmt("%02d map=%02u %dx%dx%d peds=%zu veh=%zu sta=%zu gw=%zu cw=%zu obj=%zu inveh=%zu\n", n,
                     static_cast<unsigned>(m->mapId()), m->mmax_x_, m->mmax_y_, m->mmax_z_, m->numPeds(), m->numVehicles(),
                     m->numStatics(), m->numWeaponsOnGround(), carried, m->objectives_.size(), inVehicle);
    }
    world.missions.destroyMission();

    std::vector<std::string> tot;
    for (size_t t : totals) tot.push_back(std::to_string(t));
    json.addString("totals", list(tot));
    json.addString("table", sha256Hex(reinterpret_cast<const uint8_t *>(table.data()), table.size()));
    if (!json.write(outDir + "/kernel-missions.json")) return 1;

    std::fprintf(log, "kernel-missions：50 關，各類別行數 %s = %s\n", "map,peds,vehicles,statics,weapons,sfx,objectives",
                 list(tot).c_str());
    std::fputs(table.c_str(), log);
    std::fprintf(log, "未對應的動作種類：%d\n", g_unmappedActions);
    return g_unmappedActions == 0 ? 0 : 1;
}

// ---------------------------------------------------------------------------
// kernel-surfaces：50 關 setSurfaces 的結果（mtsurfaces_、mdpoints_）。取樣點與前置狀態同 kernel-missions。
// ---------------------------------------------------------------------------
namespace {

// 與 Rust mission_surfaces.rs 的 histogram 相同：出現過的值寫成 `xx=個數`（兩位小寫十六進位），依值排序，以 `,` 連接；
// 沒有值時為 `-`。
std::string histogram(const std::array<size_t, 256> &counts) {
    std::vector<std::string> parts;
    for (size_t v = 0; v < counts.size(); ++v) {
        if (counts[v]) parts.push_back(fmt("%02zx=%zu", v, counts[v]));
    }
    return list(parts);
}

}  // namespace

int dumpKernelSurfaces(const std::string &dataDir, const std::string &outDir, FILE *log) {
    StdoutToFile redirect(outDir + "/kernel-lib.log");
    KernelWorld world;
    if (!world.init(dataDir, freesyndDataDir(), outDir + "/kernel-work")) return 1;

    JsonObject json;
    std::array<size_t, 256> surfaceTotals{}, nodeTotals{};
    size_t walkableTotal = 0;
    // listing：與 Rust 測試 surfaces_of_all_fifty_missions 的 listing 逐字相同（每關兩行 `missionNN.<項目> <值>`）
    std::string listing, table;
    for (int n = 1; n <= 50; ++n) {
        Mission *m = world.load(n, static_cast<uint32_t>(n), static_cast<uint32_t>(n));
        if (!m) {
            std::fprintf(stderr, "kernel-surfaces：第 %d 關載入失敗\n", n);
            return 1;
        }
        const size_t all = static_cast<size_t>(m->mmax_x_) * m->mmax_y_ * m->mmax_z_;
        std::array<size_t, 256> surfaces{}, nodes{};
        for (size_t i = 0; i < all; ++i) ++surfaces[m->mtsurfaces_[i]];
        // 每點 bfNodeDesc、dirh、dirm、dirl；不含 lvl 與 mdpoints_cp_
        std::vector<uint8_t> nodeBytes;
        nodeBytes.reserve(all * 4);
        size_t walkable = 0;
        for (size_t i = 0; i < all; ++i) {
            const floodPointDesc &p = m->mdpoints_[i];
            nodeBytes.insert(nodeBytes.end(), {p.bfNodeDesc, p.dirh, p.dirm, p.dirl});
            ++nodes[p.bfNodeDesc];
            if ((p.bfNodeDesc & m_fdWalkable) == m_fdWalkable) ++walkable;
        }
        for (size_t v = 0; v < 256; ++v) {
            surfaceTotals[v] += surfaces[v];
            nodeTotals[v] += nodes[v];
        }
        walkableTotal += walkable;

        const std::string sv = histogram(surfaces) + ":" + sha256Hex(m->mtsurfaces_, all);
        const std::string nv = histogram(nodes) + ":" + sha256Hex(nodeBytes.data(), nodeBytes.size());
        json.addString(fmt("mission%02d.mtsurfaces", n), sv);
        json.addString(fmt("mission%02d.mdpoints", n), nv);
        listing += fmt("mission%02d.mtsurfaces %s\n", n, sv.c_str());
        listing += fmt("mission%02d.mdpoints %s\n", n, nv.c_str());
        // 與 Rust 測試印出的表逐字相同
        table += fmt("%02d %dx%dx%d walkable=%zu nodes=%s\n", n, m->mmax_x_, m->mmax_y_, m->mmax_z_, walkable,
                     histogram(nodes).c_str());
    }
    world.missions.destroyMission();

    json.addInt("walkable", static_cast<int64_t>(walkableTotal));
    json.addString("mtsurfaces_totals", histogram(surfaceTotals));
    json.addString("mdpoints_totals", histogram(nodeTotals));
    json.addString("listing", sha256Hex(reinterpret_cast<const uint8_t *>(listing.data()), listing.size()));
    if (!json.write(outDir + "/kernel-surfaces.json")) return 1;

    std::fprintf(log, "kernel-surfaces：50 關，可走點合計 %zu\n", walkableTotal);
    std::fputs(table.c_str(), log);
    std::fprintf(log, "mtsurfaces 合計 %s\n", histogram(surfaceTotals).c_str());
    std::fprintf(log, "mdpoints 合計 %s\n", histogram(nodeTotals).c_str());
    return 0;
}

// ---------------------------------------------------------------------------
// kernel-ticks：載入第 n 關、start、不給玩家指令，以固定 elapsed 呼叫 handleTick，定期取樣。
// ---------------------------------------------------------------------------
int dumpKernelTicks(const std::string &dataDir, const std::string &outDir, FILE *log) {
    // 預設第 1、2、10 關；環境變數 ORACLE_KERNEL_TICK_MISSIONS（以逗號分隔的關卡編號）可另指
    std::vector<int> missions = {1, 2, 10};
    if (const char *env = std::getenv("ORACLE_KERNEL_TICK_MISSIONS")) {
        missions.clear();
        std::stringstream ss(env);
        std::string item;
        while (std::getline(ss, item, ',')) {
            if (!item.empty()) missions.push_back(std::atoi(item.c_str()));
        }
    }
    static constexpr uint32_t kElapsed = 40;  // handleTick(elapsed, diff) 兩個參數都用它
    static constexpr int kTicks = 600;
    static constexpr int kInterval = 10;

    StdoutToFile redirect(outDir + "/kernel-lib.log");
    KernelWorld world;
    if (!world.init(dataDir, freesyndDataDir(), outDir + "/kernel-work")) return 1;

    // 種子預設為關卡編號（rand() 與 mt19937 相同）；環境變數 ORACLE_KERNEL_TICK_SEED 可改成固定值，只供實驗，
    // expected/ 一律用預設。
    const char *seedEnv = std::getenv("ORACLE_KERNEL_TICK_SEED");

    int rc = 0;
    for (int n : missions) {
        g_unmappedActions = 0;
        const uint32_t seed = seedEnv ? static_cast<uint32_t>(std::strtoul(seedEnv, nullptr, 0)) : static_cast<uint32_t>(n);
        Mission *m = world.load(n, seed, seed);
        if (!m) {
            std::fprintf(stderr, "kernel-ticks：第 %d 關載入失敗\n", n);
            return 1;
        }
        m->start(world.weapons);

        JsonObject json;
        json.addInt("mission", n);
        json.addInt("seed_rand", seed);
        json.addInt("seed_mt", seed);
        json.addInt("elapsed", kElapsed);
        json.addInt("diff", kElapsed);
        json.addInt("ticks", kTicks);
        json.addInt("interval", kInterval);
        auto sample = [&](int tick) {
            Dumper d(m);
            for (const char *c : kTickCategories) {
                const std::string text = d.category(c);
                writeDebugText(fmt("mission%02d.tick%03d.%s.txt", n, tick, c), text);
                json.addString(fmt("tick%03d.%s", tick, c), linesHash(text));
            }
        };
        sample(0);
        for (int t = 1; t <= kTicks; ++t) {
            m->handleTick(kElapsed, kElapsed);
            if (t % kInterval == 0) sample(t);
        }
        if (!json.write(fmt("%s/kernel-ticks-mission%02d.json", outDir.c_str(), n))) return 1;

        size_t dead = 0, onGround = m->numWeaponsOnGround();
        for (PedInstance *p : m->peds_) {
            if (p->isDead()) ++dead;
        }
        std::fprintf(log, "kernel-ticks mission%02d：rand 種子 %u、mt19937 種子 %u、elapsed=diff=%u、%d tick、每 %d tick 取樣；"
                     "結束時任務 %s，行人 %zu（死亡 %zu），地上武器 %zu，sfx %zu，飛行物 %zu；未對應的動作種類 %d\n",
                     n, seed, seed, kElapsed, kTicks, kInterval, missionStatusName(m), m->numPeds(), dead, onGround,
                     m->numSfxObjects(), m->projectileShots_.size(), g_unmappedActions);
        if (g_unmappedActions != 0) rc = 1;
    }
    world.missions.destroyMission();
    return rc;
}

}  // namespace oracle
