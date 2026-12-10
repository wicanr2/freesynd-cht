// SPDX-License-Identifier: GPL-3.0-or-later
//
// kernel 對拍：任務載入摘要與逐 tick 模擬軌跡。
//
// kernel-missions.json：新遊戲狀態下逐關 MissionManager::loadMission(n)（含 setSurfaces），在 Mission::start 之前取樣。
// kernel-ticks-missionNN.json：同樣載入後 start，不給玩家指令，照 GameplayMenu::handleTick 以固定的 elapsed 反覆跑 tick（任務統計與目標、
// Mission::handleTick、小隊標記、IPA）。
// kernel-ticks-all.json：同上，50 關各跑一條較稀疏取樣的軌跡，每個取樣點六類合成一個雜湊。
// kernel-scenario-<名稱>.json：同上，另在指定 tick 對我方幹員下指令（rust/oracle/kernel-scenarios.txt），觸發戰鬥。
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
#include "fs-engine/events/event.h"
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
        } else if (auto *fo = dynamic_cast<FollowAction *>(a)) {
            k = "Follow(P" + optIdx(pedIdx(fo->pTarget_)) + ")";
        } else if (auto *fs = dynamic_cast<FollowToShootAction *>(a)) {
            k = "FollowToShoot(P" + optIdx(pedIdx(fs->pTarget_)) + ")";
        } else if (auto *pd = dynamic_cast<PutdownWeaponAction *>(a)) {
            k = fmt("PutdownWeapon(%u)", static_cast<unsigned>(pd->weaponIdx_));
        } else if (auto *pu = dynamic_cast<PickupWeaponAction *>(a)) {
            k = "PickupWeapon(W" + (pu->pWeapon_ ? std::to_string(pu->pWeapon_->id()) : std::string("-")) + ")";
        } else if (auto *wb = dynamic_cast<WaitBeforeShootingAction *>(a)) {
            k = "WaitBeforeShooting(P" + optIdx(pedIdx(wb->pTarget_)) + ")";
        } else if (auto *fw = dynamic_cast<FireWeaponAction *>(a)) {
            k = "FireWeapon(P" + optIdx(pedIdx(fw->pTarget_)) + ")";
        } else if (dynamic_cast<FallDeadHitAction *>(a)) {
            k = "Hit(FallDead)";
        } else if (dynamic_cast<RecoilHitAction *>(a)) {
            k = "Hit(Recoil)";
        } else if (dynamic_cast<LaserHitAction *>(a)) {
            k = "Hit(Laser)";
        } else if (dynamic_cast<WalkBurnHitAction *>(a)) {
            k = "Hit(WalkBurn)";
        } else if (dynamic_cast<PersuadedHitAction *>(a)) {
            k = "Hit(Persuaded)";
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
        // 說服點數（totalPersuasionPoints_）與說服者（owner_）
        s += fmt(" pp=%u owner=%s", static_cast<unsigned>(p->totalPersuasionPoints_), optIdx(pedIdx(p->owner_)).c_str());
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
        } else if (cat == "mission") {
            // 逐 tick 軌跡專用（不在 kCategories）：任務狀態、目前目標索引與目標數、MissionStats 全部欄位，
            // 小隊標記（sfx 第 4 到 7 個，GameplayMenu::updateMarkersPosition 移動）的位置
            MissionStats *st = m_->stats();
            std::string markers;
            for (size_t i = 4; i < 8; ++i) {
                if (i > 4) markers += '/';
                markers += i < m_->sfx_objects_.size() ? tp(m_->sfx_objects_[i]->position()) : std::string("-");
            }
            s += fmt("mission status=%d cur=%u/%zu dur=%u agents=%zu captured=%zu killed=%d,%d,%d,%d,%d convinced=%d shots=%d "
                     "hits=%d markers=%s\n",
                     static_cast<int>(m_->status_), static_cast<unsigned>(m_->cur_objective_), m_->objectives_.size(),
                     st->missionDuration(), st->nbAgents(), st->nbAgentCaptured(), st->enemyKilled(), st->criminalKilled(),
                     st->civilKilled(), st->policeKilled(), st->guardKilled(), st->convinced(), st->nbOfShots_, st->nbOfHits_,
                     markers.c_str());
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
// 逐 tick 軌跡取樣的類別（tick_tests.rs 的 TICK_CATEGORIES）。objectives 與 kernel-missions 同格式；mission 只在軌跡取樣
const std::array<const char *, 6> kTickCategories = {"peds", "vehicles", "statics", "weapons", "objectives", "mission"};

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
        // AnimWindow 0x24（第 32、34 關）的消失動畫編號 1975、1976 超出 HSTA 的 1970 個，原版照樣播放，
        // AnimationManager::lastFrame 讀 firstFramePerAnim_ 的尾端之外（未定義行為）。對拍補丁
        // patches/0002-oracle-animwindow-0x24.patch 讓它不播放（與 Rust 相同）。這裡另把容量內、大小之外的部分清成 0
        // （不重新配置），萬一還有別處讀到表外，結果也固定為「讀到 0」，不隨 ORACLE_FILL 改變。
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
    if (m->getStatus() == Mission::kMissionStatusAborted) return "aborted";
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
// 逐 tick 軌跡：kernel-ticks、kernel-ticks-all、kernel-scenarios 共用。
//
// 每條軌跡：新遊戲狀態、srand(種子)、oracleSeedMissionRng(種子)、loadMission(n, 1)、start，再照 GameplayMenu::handleBeforeShow
// 登記 GameplayListeners（遊戲 GameplayMenu 改 kernel 狀態的兩個事件處理）、updateMarkersPosition。
// 第 t 個 tick（t 從 0 起）依序做：t > 0 時照 GameplayMenu::handleTick 跑一個 tick（gameplayTick）；執行排在 t 的情境指令；
// t 是取樣間隔的倍數時取樣。與 Rust 測試 crates/fs-kernel/src/mgr/tick_tests.rs 的 run_trace 逐步相同。
// ---------------------------------------------------------------------------
namespace {

constexpr uint32_t kTickElapsed = 40;  // handleTick(elapsed, diff) 兩個參數都用它

// 情境指令（kernel-scenarios.txt 的一行 `<tick> <欄位|all> <動詞> [<參數>]`）
struct ScenarioCmd {
    int tick = 0;
    int slot = -1;  // -1 表示小隊 4 欄依序
    std::string verb;
    int arg = 0;
    int arg2 = 0;  // 第二個參數（ipa 的百分比）
};

struct Scenario {
    std::string name;
    int mission = 0;
    int ticks = 0;
    int interval = 0;
    std::vector<ScenarioCmd> cmds;
    std::string text;  // 本段原文（去掉行首尾空白與註解行，每行接 '\n'），其雜湊寫進對拍檔
};

std::string trim(const std::string &s) {
    size_t b = s.find_first_not_of(" \t\r");
    if (b == std::string::npos) return std::string();
    size_t e = s.find_last_not_of(" \t\r");
    return s.substr(b, e - b + 1);
}

// 讀情境檔。格式錯誤時丟例外。tick 欄可寫 `A-B/S`（A、A+S、…、不超過 B），展開後依 tick 穩定排序，
// 同一 tick 的指令照檔案順序執行。
std::vector<Scenario> parseScenarios(const std::string &path) {
    std::ifstream in(path);
    if (!in) throw std::runtime_error("讀不到情境檔 " + path);
    std::vector<Scenario> out;
    Scenario *cur = nullptr;
    std::string raw;
    int lineNo = 0;
    static const std::set<std::string> kVerbs = {"give",     "select", "putdown",  "stop",      "shoot",
                                                 "walk",     "follow", "pickup",   "entercar",  "drive",
                                                 "shootcar", "bring",  "shootfeet", "entertrain", "ipa"};
    while (std::getline(in, raw)) {
        ++lineNo;
        std::string line = trim(raw);
        if (line.empty() || line[0] == '#') continue;
        std::istringstream ss(line);
        std::string first;
        ss >> first;
        auto bad = [&](const char *why) {
            return std::runtime_error(fmt("%s 第 %d 行：%s", path.c_str(), lineNo, why));
        };
        if (first == "scenario") {
            if (cur) throw bad("上一段沒有 end");
            out.emplace_back();
            cur = &out.back();
            if (!(ss >> cur->name >> cur->mission >> cur->ticks >> cur->interval) || cur->interval <= 0) throw bad("scenario 行格式");
        } else if (first == "end") {
            if (!cur) throw bad("end 前沒有 scenario");
            cur->text += line + "\n";
            std::stable_sort(cur->cmds.begin(), cur->cmds.end(),
                             [](const ScenarioCmd &a, const ScenarioCmd &b) { return a.tick < b.tick; });
            cur = nullptr;
            continue;
        } else {
            if (!cur) throw bad("指令不在 scenario 段內");
            ScenarioCmd c;
            std::string slot;
            if (!(ss >> slot >> c.verb)) throw bad("指令行格式");
            c.slot = slot == "all" ? -1 : std::atoi(slot.c_str());
            std::string arg;
            if (ss >> arg) c.arg = static_cast<int>(std::strtol(arg.c_str(), nullptr, 0));
            if (ss >> arg) c.arg2 = static_cast<int>(std::strtol(arg.c_str(), nullptr, 0));
            if (!kVerbs.count(c.verb)) throw bad("未知的動詞");
            int from = 0, to = 0, step = 1;
            if (std::sscanf(first.c_str(), "%d-%d/%d", &from, &to, &step) == 3) {
                if (step <= 0 || to < from) throw bad("tick 範圍格式");
            } else if (first.find_first_not_of("0123456789") == std::string::npos) {
                from = to = std::atoi(first.c_str());
            } else {
                throw bad("tick 格式");
            }
            for (int t = from; t <= to; t += step) {
                c.tick = t;
                cur->cmds.push_back(c);
            }
        }
        cur->text += line + "\n";
    }
    if (cur) throw std::runtime_error(path + "：最後一段沒有 end");
    return out;
}

int64_t dist2(const WorldPoint &a, const WorldPoint &w) {
    int64_t dx = w.x - a.x, dy = w.y - a.y, dz = w.z - a.z;
    return dx * dx + dy * dy + dz * dz;
}

// 離 pAgent 最近、類型落在 typeMask 內的行人：不是我方幹員、活著、不在車上、沒被說服。
// 距離為世界座標差的平方和（int64），相同時取索引小者。找不到回 nullptr。
PedInstance *nearestPed(Mission *m, PedInstance *pAgent, int typeMask) {
    WorldPoint a(pAgent->position());
    PedInstance *best = nullptr;
    int64_t bestDist = 0;
    for (PedInstance *p : m->peds_) {
        if (p == pAgent || p->isOurAgent() || p->isDead() || p->inVehicle() || p->isPersuaded()) continue;
        if ((static_cast<int>(p->type()) & typeMask) == 0) continue;
        int64_t d = dist2(a, WorldPoint(p->position()));
        if (!best || d < bestDist) {
            best = p;
            bestDist = d;
        }
    }
    return best;
}

// 離 pAgent 最近、還沒毀壞的車輛（onlyCars 時不含火車），相同時取索引小者。
Vehicle *nearestVehicle(Mission *m, PedInstance *pAgent, bool onlyCars) {
    WorldPoint a(pAgent->position());
    Vehicle *best = nullptr;
    int64_t bestDist = 0;
    for (Vehicle *v : m->vehicles_) {
        if (v->isDead() || (onlyCars && !v->isCar())) continue;
        int64_t d = dist2(a, WorldPoint(v->position()));
        if (!best || d < bestDist) {
            best = v;
            bestDist = d;
        }
    }
    return best;
}

// 離 pAgent 最近、還沒毀壞的火車車廂（類型 kVehicleTypeTrainBody，不含車頭），相同時取索引小者。
// DriveTrainAction::dropAgents 只讓車廂的乘客下車，所以情境以車廂為對象。
Vehicle *nearestTrainBody(Mission *m, PedInstance *pAgent) {
    WorldPoint a(pAgent->position());
    Vehicle *best = nullptr;
    int64_t bestDist = 0;
    for (Vehicle *v : m->vehicles_) {
        if (v->isDead() || v->getType() != Vehicle::kVehicleTypeTrainBody) continue;
        int64_t d = dist2(a, WorldPoint(v->position()));
        if (!best || d < bestDist) {
            best = v;
            bestDist = d;
        }
    }
    return best;
}

// 離 pAgent 最近的地上武器（weaponsOnGround_ 中沒有持有者、沒毀壞），相同時取清單中較前者。
WeaponInstance *nearestGroundWeapon(Mission *m, PedInstance *pAgent) {
    WorldPoint a(pAgent->position());
    WeaponInstance *best = nullptr;
    int64_t bestDist = 0;
    for (WeaponInstance *w : m->weaponsOnGround_) {
        if (w->hasOwner() || w->isDead()) continue;
        int64_t d = dist2(a, WorldPoint(w->position()));
        if (!best || d < bestDist) {
            best = w;
            bestDist = d;
        }
    }
    return best;
}

// 瞄準點：物件位置再加半個高度，同 GameplayMenu::getAimedAt 對準物件時的算法。
WorldPoint aimAt(MapObject *t) {
    WorldPoint w(t->position());
    w.z += t->sizeZ() >> 1;
    return w;
}

// 第一把類型為 wt 的武器在 weapons_ 中的索引，沒有時 -1。
int weaponIndexOfType(PedInstance *p, int wt) {
    for (size_t i = 0; i < p->weapons_.size(); ++i) {
        if (static_cast<int>(p->weapons_[i]->getClass()->getType()) == wt) return static_cast<int>(i);
    }
    return -1;
}

// 一個指令。幹員已死、找不到對象時略過。玩家介面上的對應操作在 game/menus/squadselection.cpp。
void execCmd(WeaponManager &weapons, Mission *m, const ScenarioCmd &c) {
    std::vector<size_t> slots;
    if (c.slot < 0) {
        slots = {0, 1, 2, 3};
    } else {
        slots = {static_cast<size_t>(c.slot)};
    }
    for (size_t slot : slots) {
        PedInstance *a = m->getSquad()->member(slot);
        if (!a || a->isDead()) continue;
        if (c.verb == "give") {
            Weapon *cls = weapons.getWeapon(static_cast<Weapon::WeaponType>(c.arg));
            if (!cls) continue;
            WeaponInstance *wi = WeaponInstance::createInstance(cls);
            a->addWeapon(wi);
            wi->setOwner(a);
        } else if (c.verb == "select") {
            int i = weaponIndexOfType(a, c.arg);
            if (i >= 0) a->selectWeapon(a->weapons_[static_cast<size_t>(i)]);
        } else if (c.verb == "putdown") {
            int i = weaponIndexOfType(a, c.arg);
            if (i >= 0) a->addActionPutdown(static_cast<uint8_t>(i), false);
        } else if (c.verb == "stop") {
            a->stopShooting();
        } else if (c.verb == "pickup") {
            // SquadSelection::pickupWeapon
            WeaponInstance *w = nearestGroundWeapon(m, a);
            if (w && a->numWeapons() < WeaponHolder::kMaxHoldedWeapons) a->addMovementAction(a->createActionPickup(w), false);
        } else if (c.verb == "entercar") {
            // SquadSelection::enterOrLeaveVehicle 的上車分支
            Vehicle *v = nearestVehicle(m, a, true);
            if (v && !a->inVehicle()) {
                a->addMovementAction(a->createActionEnterVehicle(v), false);
                a->informPersuadedToEnterVehicle(v);
            }
        } else if (c.verb == "drive") {
            // SquadSelection::moveTo 的駕駛分支，目的地為最近的符合行人
            Vehicle *v = a->inVehicle();
            PedInstance *t = nearestPed(m, a, c.arg);
            if (!v || !v->isCar() || !t) continue;
            GenericCar *pCar = dynamic_cast<GenericCar *>(v);
            if (!pCar || !pCar->isDriver(a)) continue;
            const TilePoint &mapPt = t->position();
            int stx = (mapPt.tx * 256 + mapPt.ox + 128 * (v->tileZ() - 1)) / 256;
            int sty = (mapPt.ty * 256 + mapPt.oy + 128 * (v->tileZ() - 1)) / 256;
            a->addActionDriveVehicle(pCar, TilePoint(stx, sty, 0, 128, 128), false);
        } else if (c.verb == "entertrain") {
            // SquadSelection::enterOrLeaveVehicle：火車不是汽車，不論是否已在車上都走上車分支
            Vehicle *v = nearestTrainBody(m, a);
            if (v) {
                a->addMovementAction(a->createActionEnterVehicle(v), false);
                a->informPersuadedToEnterVehicle(v);
            }
        } else if (c.verb == "ipa") {
            // GameplayMenu::setIPAForAgent：以欄位取行人（mission_->ped(slot)），死亡時略過，再 setIPAAmount。
            // 50 關的小隊都是行人 0 到 3，欄位與行人索引相同
            PedInstance *p = m->ped(slot);
            if (!p->isDead()) p->setIPAAmount(static_cast<IPAStim::IPAType>(c.arg), static_cast<uint8_t>(c.arg2));
        } else if (c.verb == "shootcar") {
            Vehicle *v = nearestVehicle(m, a, false);
            if (v) a->addActionShootAt(aimAt(v));
        } else {
            PedInstance *t = nearestPed(m, a, c.arg);
            if (!t) continue;
            if (c.verb == "shoot") {
                a->addActionShootAt(aimAt(t));
            } else if (c.verb == "shootfeet") {
                // 瞄準腳底（行人位置本身，與 sim_tests 單元測試的瞄準點相同）
                a->addActionShootAt(WorldPoint(t->position()));
            } else if (c.verb == "bring") {
                if (c.arg2 == 0) {
                    // 把對象移到幹員 x 方向隔一格（同 tz 與格內位移，世界座標差 256）
                    TilePoint p = a->position();
                    p.tx += 1;
                    t->setPosition(p);
                } else {
                    // 第二個參數：x 方向的世界座標位移（例如 64，進入說服器的範圍 100 內）
                    WorldPoint w(a->position());
                    w.x += c.arg2;
                    t->setPosition(w);
                }
            } else if (c.verb == "walk") {
                a->addActionWalk(t->position(), false);
            } else if (c.verb == "follow") {
                a->addActionFollowPed(t);
            }
        }
    }
}

// 全部武器（地上的、身上的）以 id 為鍵的彈藥量
std::map<uint16_t, int> ammoSnapshot(Mission *m) {
    std::map<uint16_t, int> r;
    for (WeaponInstance *w : m->weaponsOnGround_) r[w->id()] = w->ammo_remaining_;
    for (PedInstance *p : m->peds_) {
        for (WeaponInstance *w : p->weapons_) r[w->id()] = w->ammo_remaining_;
    }
    return r;
}

struct TraceSpec {
    std::string prefix;  // 除錯文字檔的檔名字首
    int mission = 0;
    uint32_t seed = 0;
    int ticks = 0;
    int interval = 0;
    bool combined = false;  // 每個取樣點各類合成一個值（kernel-ticks-all）
    const std::vector<ScenarioCmd> *cmds = nullptr;
};

struct TraceResult {
    std::vector<std::pair<std::string, std::string>> samples;
    // 軌跡結束時的統計：死亡、受傷未死、被說服的行人數，全部武器減少的彈藥合計，期間新建的 sfx 數，
    // MissionStats 的我方射擊與命中數。Rust 測試算同樣的值比對。
    std::string summary;
    Mission *mission = nullptr;
};

// 遊戲的 GameplayMenu 在任務期間收聽的事件中，會改 kernel 狀態的兩個處理函式，照 game/menus/gameplaymenu.cpp
// （套補丁 0009 後）逐行抄。
// Rust 版把這兩段放在 kernel 內（ped_fire_shooting_weapon_selected、全隊陣亡時 end_with_status），所以對拍時 C++ 端
// 也要有。只改介面的部分（updateSelectionForDeadAgent、音效）不抄。GameplayMenu 在 start 之後的 handleShow 才登記。
class GameplayListeners {
public:
    explicit GameplayListeners(Mission *m) : m_(m) {
        weaponSelected_ = EventManager::listen<ShootingWeaponSelectedEvent>(this, &GameplayListeners::onShootingWeaponSelected);
        agentDied_ = EventManager::listen<AgentDiedEvent>(this, &GameplayListeners::onAgentDied);
    }
    ~GameplayListeners() {
        EventManager::remove_listener(weaponSelected_);
        EventManager::remove_listener(agentDied_);
    }
    GameplayListeners(const GameplayListeners &) = delete;
    GameplayListeners &operator=(const GameplayListeners &) = delete;

private:
    // GameplayMenu::onShootingWeaponSelectedEvent
    void onShootingWeaponSelected(ShootingWeaponSelectedEvent *pEvt) {
        PedInstance *pPedSource = pEvt->pPed;
        if (pEvt->isSelected) {
            m_->addArmedPed(pPedSource);
            for (size_t i = 0; i < m_->numPeds(); i++) {
                PedInstance *pPed = m_->ped(i);
                if (pPed != pPedSource) pPed->behaviour().handleBehaviourEvent(Behaviour::kBehvEvtWeaponOut, pPedSource);
            }
        } else {
            m_->removeArmedPed(pPedSource);
            for (size_t i = 0; i < m_->numPeds(); i++) {
                PedInstance *pPed = m_->ped(i);
                if (pPed != pPedSource) pPed->behaviour().handleBehaviourEvent(Behaviour::kBehvEvtWeaponCleared, pPedSource);
            }
        }
    }

    // GameplayMenu::onAgentDiedEvent 的任務結束判斷，加上補丁 0009 的條件：任務已結束時不再結束一次
    void onAgentDied([[maybe_unused]] AgentDiedEvent *pEvt) {
        if (m_->isRunning() && m_->getSquad()->isAllDead()) m_->endWithStatus(Mission::kMissionStatusFailed);
    }

    Mission *m_;
    ListenerHandle weaponSelected_;
    ListenerHandle agentDied_;
};

// GameplayMenu::updateMarkersPosition（game/menus/gameplaymenu.cpp）：小隊標記（sfx 第 4 到 7 個）移到活著的幹員頭上
void updateMarkersPosition(Mission *m) {
    for (size_t i = 0; i < Squad::kMaxSlot; i++) {
        if (m->sfxObjects(i + 4)->isDrawable()) {
            PedInstance *pAgent = m->getSquad()->member(i);
            if (pAgent != NULL && pAgent->isAlive()) {
                TilePoint agentPos = pAgent->position();
                agentPos.ox -= 16;
                agentPos.oz += 256;

                m->sfxObjects(i + 4)->setPosition(agentPos);
            }
        }
    }
}

// GameplayMenu::updateIPALevelMeters：小隊每個活著的成員 updateAllIPA
void updateIPALevelMeters(Mission *m, uint32_t elapsed) {
    for (auto it = m->getSquad()->alive_begin(); it != m->getSquad()->alive_end(); ++it) {
        (*it)->updateAllIPA(elapsed);
    }
}

// GameplayMenu::handleTick（game/menus/gameplaymenu.cpp 第 273 到 351 行）中改 kernel 狀態的四步，順序與條件照抄。
// elapsed 固定 40，大於 33，所以每次都走 handleTick 的分支，diff 也是 40。捲動、小地圖、提示只改介面，不抄。
// ammoUsed 累計 handleTick 前後減少的彈藥。
void gameplayTick(Mission *m, int64_t &ammoUsed) {
    if (m->isRunning()) {
        // Update stats
        m->stats()->incrMissionDuration(kTickElapsed);
        m->checkObjectives();
    }

    std::map<uint16_t, int> before = ammoSnapshot(m);
    m->handleTick(kTickElapsed, kTickElapsed);
    for (const auto &[id, ammo] : ammoSnapshot(m)) {
        auto it = before.find(id);
        if (it != before.end() && it->second > ammo) ammoUsed += it->second - ammo;
    }

    updateMarkersPosition(m);

    updateIPALevelMeters(m, kTickElapsed);
}

TraceResult runTrace(KernelWorld &world, const TraceSpec &spec) {
    TraceResult res;
    Mission *m = world.load(spec.mission, spec.seed, spec.seed);
    if (!m) throw std::runtime_error(fmt("第 %d 關載入失敗", spec.mission));
    m->start(world.weapons);
    // GameplayMenu::handleBeforeShow：start 之後 highlightLeaderMarker（只改標記的動畫，不取樣）、updateMarkersPosition，
    // 再登記事件處理
    updateMarkersPosition(m);
    GameplayListeners listeners(m);
    res.mission = m;
    const uint16_t sfxStart = SFXObject::sfxIdCnt;
    int64_t ammoUsed = 0;
    size_t nextCmd = 0;
    for (int t = 0; t <= spec.ticks; ++t) {
        if (t > 0) gameplayTick(m, ammoUsed);
        if (spec.cmds) {
            while (nextCmd < spec.cmds->size() && (*spec.cmds)[nextCmd].tick <= t) {
                if ((*spec.cmds)[nextCmd].tick == t) execCmd(world.weapons, m, (*spec.cmds)[nextCmd]);
                ++nextCmd;
            }
        }
        if (t % spec.interval != 0) continue;
        Dumper d(m);
        std::string all;
        std::vector<std::string> counts;
        for (const char *c : kTickCategories) {
            const std::string text = d.category(c);
            writeDebugText(fmt("%s.tick%03d.%s.txt", spec.prefix.c_str(), t, c), text);
            if (spec.combined) {
                all += text;
                counts.push_back(std::to_string(std::count(text.begin(), text.end(), '\n')));
            } else {
                res.samples.emplace_back(fmt("tick%03d.%s", t, c), linesHash(text));
            }
        }
        if (spec.combined) {
            res.samples.emplace_back(fmt("tick%03d", t),
                                     list(counts) + ":" + sha256Hex(reinterpret_cast<const uint8_t *>(all.data()), all.size()));
        }
    }
    size_t dead = 0, hurt = 0, persuaded = 0;
    for (PedInstance *p : m->peds_) {
        if (p->isDead()) {
            ++dead;
        } else if (p->health_ < p->start_health_) {
            ++hurt;
        }
        if (p->isPersuaded()) ++persuaded;
    }
    std::vector<std::string> goals;
    for (ObjectiveDesc *o : m->objectives_) goals.push_back(std::to_string(static_cast<int>(o->status)));
    res.summary = fmt("dead=%zu hurt=%zu persuaded=%zu ammo=%lld sfx=%u shots=%d hits=%d status=%s obj=%u/%zu goals=%s dur=%u",
                      dead, hurt, persuaded, static_cast<long long>(ammoUsed),
                      static_cast<unsigned>(static_cast<uint16_t>(SFXObject::sfxIdCnt - sfxStart)), m->stats_.nbOfShots_,
                      m->stats_.nbOfHits_, missionStatusName(m), static_cast<unsigned>(m->cur_objective_), m->objectives_.size(),
                      list(goals).c_str(), m->stats_.missionDuration());
    return res;
}

// 環境變數的整數值，沒設時回傳 def
int envInt(const char *name, int def) {
    const char *v = std::getenv(name);
    return v ? static_cast<int>(std::strtol(v, nullptr, 0)) : def;
}

std::vector<int> envMissions(const char *name, std::vector<int> def) {
    const char *env = std::getenv(name);
    if (!env) return def;
    std::vector<int> out;
    std::stringstream ss(env);
    std::string item;
    while (std::getline(ss, item, ',')) {
        if (!item.empty()) out.push_back(std::atoi(item.c_str()));
    }
    return out;
}

void logTrace(FILE *log, const char *what, const TraceSpec &spec, const TraceResult &r) {
    Mission *m = r.mission;
    std::fprintf(log, "%s：rand 種子 %u、mt19937 種子 %u、elapsed=diff=%u、%d tick、每 %d tick 取樣；"
                 "結束時任務 %s，行人 %zu，地上武器 %zu，sfx %zu，飛行物 %zu；%s；未對應的動作種類 %d\n",
                 what, spec.seed, spec.seed, kTickElapsed, spec.ticks, spec.interval, missionStatusName(m), m->numPeds(),
                 m->numWeaponsOnGround(), m->numSfxObjects(), m->projectileShots_.size(), r.summary.c_str(), g_unmappedActions);
}

}  // namespace

// ---------------------------------------------------------------------------
// kernel-ticks：第 1、2、10 關各 600 tick，每 10 tick 取樣六類。
// ---------------------------------------------------------------------------
int dumpKernelTicks(const std::string &dataDir, const std::string &outDir, FILE *log) {
    // 環境變數 ORACLE_KERNEL_TICK_MISSIONS（以逗號分隔的關卡編號）可另指關卡，ORACLE_KERNEL_TICK_SEED 可改成固定種子
    // （只供實驗，expected/ 一律用預設）
    const std::vector<int> missions = envMissions("ORACLE_KERNEL_TICK_MISSIONS", {1, 2, 10});
    const char *seedEnv = std::getenv("ORACLE_KERNEL_TICK_SEED");

    StdoutToFile redirect(outDir + "/kernel-lib.log");
    KernelWorld world;
    if (!world.init(dataDir, freesyndDataDir(), outDir + "/kernel-work")) return 1;

    int rc = 0;
    for (int n : missions) {
        g_unmappedActions = 0;
        TraceSpec spec;
        spec.prefix = fmt("mission%02d", n);
        spec.mission = n;
        spec.seed = seedEnv ? static_cast<uint32_t>(std::strtoul(seedEnv, nullptr, 0)) : static_cast<uint32_t>(n);
        spec.ticks = 600;
        spec.interval = 10;
        TraceResult r = runTrace(world, spec);

        JsonObject json;
        json.addInt("mission", n);
        json.addInt("seed_rand", spec.seed);
        json.addInt("seed_mt", spec.seed);
        json.addInt("elapsed", kTickElapsed);
        json.addInt("diff", kTickElapsed);
        json.addInt("ticks", spec.ticks);
        json.addInt("interval", spec.interval);
        for (auto &[k, v] : r.samples) json.addString(k, v);
        json.addString("summary", r.summary);
        if (!json.write(fmt("%s/kernel-ticks-mission%02d.json", outDir.c_str(), n))) return 1;
        logTrace(log, fmt("kernel-ticks mission%02d", n).c_str(), spec, r);
        if (g_unmappedActions != 0) rc = 1;
    }
    world.missions.destroyMission();
    return rc;
}

// ---------------------------------------------------------------------------
// kernel-ticks-all：50 關各一條軌跡（預設 600 tick、每 20 tick 取樣），每個取樣點六類合成一個值，寫在同一個檔。
// ---------------------------------------------------------------------------
int dumpKernelTicksAll(const std::string &dataDir, const std::string &outDir, FILE *log) {
    std::vector<int> all;
    for (int n = 1; n <= 50; ++n) all.push_back(n);
    // 除錯用：ORACLE_KERNEL_ALL_MISSIONS、ORACLE_KERNEL_ALL_TICKS、ORACLE_KERNEL_ALL_INTERVAL 可改關卡、長度與間隔
    const std::vector<int> missions = envMissions("ORACLE_KERNEL_ALL_MISSIONS", all);
    const int ticks = envInt("ORACLE_KERNEL_ALL_TICKS", 600);
    const int interval = envInt("ORACLE_KERNEL_ALL_INTERVAL", 20);

    StdoutToFile redirect(outDir + "/kernel-lib.log");
    KernelWorld world;
    if (!world.init(dataDir, freesyndDataDir(), outDir + "/kernel-work")) return 1;

    JsonObject json;
    {
        std::vector<std::string> ms;
        for (int n : missions) ms.push_back(std::to_string(n));
        json.addString("missions", list(ms));
    }
    json.addInt("elapsed", kTickElapsed);
    json.addInt("diff", kTickElapsed);
    json.addInt("ticks", ticks);
    json.addInt("interval", interval);
    int rc = 0;
    for (int n : missions) {
        g_unmappedActions = 0;
        TraceSpec spec;
        spec.prefix = fmt("all-mission%02d", n);
        spec.mission = n;
        spec.seed = static_cast<uint32_t>(n);
        spec.ticks = ticks;
        spec.interval = interval;
        spec.combined = true;
        TraceResult r = runTrace(world, spec);
        for (auto &[k, v] : r.samples) json.addString(fmt("mission%02d.%s", n, k.c_str()), v);
        json.addString(fmt("mission%02d.summary", n), r.summary);
        logTrace(log, fmt("kernel-ticks-all mission%02d", n).c_str(), spec, r);
        if (g_unmappedActions != 0) rc = 1;
    }
    world.missions.destroyMission();
    if (!json.write(outDir + "/kernel-ticks-all.json")) return 1;
    return rc;
}

// ---------------------------------------------------------------------------
// kernel-scenarios：情境檔（ORACLE_KERNEL_SCENARIOS，預設 /oracle/kernel-scenarios.txt）的每段各一條軌跡，
// 每段寫一個 kernel-scenario-<名稱>.json。
// ---------------------------------------------------------------------------
int dumpKernelScenarios(const std::string &dataDir, const std::string &outDir, FILE *log) {
    const char *path = std::getenv("ORACLE_KERNEL_SCENARIOS");
    const std::vector<Scenario> scenarios = parseScenarios(path ? path : "/oracle/kernel-scenarios.txt");
    // 除錯用：ORACLE_KERNEL_SCENARIO_ONLY 只跑指定名稱，ORACLE_KERNEL_SCENARIO_INTERVAL 改取樣間隔
    const char *only = std::getenv("ORACLE_KERNEL_SCENARIO_ONLY");
    const int intervalOverride = envInt("ORACLE_KERNEL_SCENARIO_INTERVAL", 0);

    StdoutToFile redirect(outDir + "/kernel-lib.log");
    KernelWorld world;
    if (!world.init(dataDir, freesyndDataDir(), outDir + "/kernel-work")) return 1;

    int rc = 0;
    for (const Scenario &sc : scenarios) {
        if (only && sc.name != only) continue;
        g_unmappedActions = 0;
        TraceSpec spec;
        spec.prefix = "scenario-" + sc.name;
        spec.mission = sc.mission;
        spec.seed = static_cast<uint32_t>(sc.mission);
        spec.ticks = sc.ticks;
        spec.interval = intervalOverride > 0 ? intervalOverride : sc.interval;
        spec.cmds = &sc.cmds;
        TraceResult r = runTrace(world, spec);

        JsonObject json;
        json.addString("scenario", sc.name);
        json.addString("scenario_sha256", sha256Hex(reinterpret_cast<const uint8_t *>(sc.text.data()), sc.text.size()));
        json.addInt("mission", sc.mission);
        json.addInt("seed_rand", spec.seed);
        json.addInt("seed_mt", spec.seed);
        json.addInt("elapsed", kTickElapsed);
        json.addInt("diff", kTickElapsed);
        json.addInt("ticks", spec.ticks);
        json.addInt("interval", spec.interval);
        for (auto &[k, v] : r.samples) json.addString(k, v);
        json.addString("summary", r.summary);
        if (!json.write(fmt("%s/kernel-scenario-%s.json", outDir.c_str(), sc.name.c_str()))) return 1;
        logTrace(log, ("kernel-scenario " + sc.name).c_str(), spec, r);
        if (g_unmappedActions != 0) rc = 1;
    }
    world.missions.destroyMission();
    return rc;
}

}  // namespace oracle
