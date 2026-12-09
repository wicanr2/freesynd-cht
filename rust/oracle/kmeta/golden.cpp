// SPDX-License-Identifier: GPL-3.0-or-later
// kmeta 對拍用 C++ 參考程式：只用 FreeSynd 自有資料（ref/*.dat、lang/*.lng），不碰原版資料。
// 產生 golden：IPA 軌跡、GameTime 軌跡、Weapon 欄位傾印、研究軌跡、存檔位元組。
#include <string>
#include <vector>
#include <list>
#include <map>
#include <set>
#include <memory>
#include <fstream>
#include <sstream>
#include <iostream>
#include <algorithm>
#include <functional>
#include <filesystem>
#include <cstdio>
#include <cstring>
#include <cstdlib>
#include <cstdint>
#include <cstdarg>
#include <cassert>

#define private public
#define protected public
#include "fs-utils/io/portablefile.h"
#include "fs-utils/io/formatversion.h"
#include "fs-utils/io/file.h"
#include "fs-engine/appcontext.h"
#include "fs-engine/events/event.h"
#include "fs-kernel/model/ipastim.h"
#include "fs-kernel/model/time.h"
#include "fs-kernel/model/weapon.h"
#include "fs-kernel/model/research.h"
#include "fs-kernel/mgr/weaponmanager.h"
#include "fs-kernel/mgr/modmanager.h"
#include "fs-kernel/mgr/researchmanager.h"
#include "fs-kernel/mgr/agentmanager.h"
#undef private
#undef protected

using namespace fs_knl;

static uint64_t fnv(const std::string &s) {
    uint64_t h = 14695981039346656037ULL;
    for (unsigned char c : s) { h ^= c; h *= 1099511628211ULL; }
    return h;
}
static std::string fmt(const char *f, ...) {
    char buf[1024];
    va_list ap; va_start(ap, f); vsnprintf(buf, sizeof buf, f, ap); va_end(ap);
    return buf;
}
static uint32_t lcg(uint32_t &s) { s = s * 1664525u + 1013904223u; return s >> 8; }
static void report(const std::string &key, const std::string &data) {
    printf("%s len=%zu fnv=%016llx\n", key.c_str(), data.size(), (unsigned long long)fnv(data));
}
static void dumpFile(const std::string &path, const std::string &data) {
    std::ofstream o(path, std::ios::binary); o.write(data.data(), (std::streamsize)data.size());
}
static std::string readFile(const std::string &path) {
    std::ifstream i(path, std::ios::binary); std::stringstream ss; ss << i.rdbuf(); return ss.str();
}
static uint32_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return u; }
static unsigned long long dbits(double d) { uint64_t u; memcpy(&u, &d, 8); return u; }

// ---------- IPA ----------
static std::string ipaTrace(IPAStim s, uint32_t seed, int steps) {
    std::string out;
    auto line = [&]() {
        out += fmt("%u %u %u %08x\n", s.amount(), s.effect(), s.dependency(), fbits(s.getMultiplier()));
    };
    line();
    uint32_t st = seed;
    for (int i = 0; i < steps; i++) {
        s.processTicks(lcg(st) % 1500);
        line();
    }
    return out;
}

static void partIpa(const std::string &outDir) {
    std::vector<std::pair<std::string, IPAStim>> cfgs;
    { IPAStim s(IPAStim::Adrenaline); s.setAmount(80); cfgs.push_back({"ipa0", s}); }
    cfgs.push_back({"ipa1", IPAStim(IPAStim::Perception, 70, 50)});
    cfgs.push_back({"ipa2", IPAStim(IPAStim::Intelligence, 20, 60)});
    { IPAStim s(IPAStim::Adrenaline); s.setLevels256(200, 100, 128); cfgs.push_back({"ipa3", s}); }
    { IPAStim s(IPAStim::Perception); s.setLevels256(0, 255, 30); cfgs.push_back({"ipa4", s}); }
    uint32_t seed = 4242;
    for (auto &c : cfgs) {
        std::string t = ipaTrace(c.second, seed++, 600);
        report(c.first, t);
        dumpFile(outDir + "/" + c.first + ".txt", t);
    }
}

// ---------- GameTime ----------
static void partTime(const std::string &outDir) {
    GameTime t;
    std::string out;
    uint32_t st = 99;
    auto step = [&](uint32_t e) {
        uint32_t r = t.updateTime(e);
        std::string s; t.getTimeAsStr(s);
        out += fmt("%u %u %u %u %s\n", r, t.currentYear(), t.currentDay(), t.currentHour(), s.c_str());
    };
    for (int i = 0; i < 2000; i++) step(lcg(st) % 20000);
    t.cheatAccelerateTime();
    for (int i = 0; i < 2000; i++) step(lcg(st) % 20000);
    GameTime a, b;
    a.setTime(1, 10, 5); b.setTime(2, 5, 3);
    out += fmt("diff %u %u\n", b.diffInDays(a), a.diffInDays(b));
    for (int i = 0; i < 30; i++) {
        uint32_t v = lcg(st) % 5000000, d = 0, h = 0;
        t.getDayHourFromPeriod(v, d, h);
        out += fmt("period %u -> %u %u\n", v, d, h);
    }
    report("time", out);
    dumpFile(outDir + "/time.txt", out);
}

// ---------- Weapon 欄位 ----------
static void partWeapons(const std::string &outDir) {
    ConfigFile conf(fs_utl::File::getFreesyndDataFullPath("ref/weapons.dat"));
    Weapon::WeaponType types[] = {Weapon::Persuadatron, Weapon::Pistol, Weapon::Shotgun, Weapon::Uzi, Weapon::Scanner,
        Weapon::MediKit, Weapon::Minigun, Weapon::Flamer, Weapon::LongRange, Weapon::EnergyShield, Weapon::Laser,
        Weapon::GaussGun, Weapon::AccessCard, Weapon::TimeBomb};
    std::string out;
    for (auto wt : types) {
        Weapon w(wt, conf);
        out += fmt("type=%d name=%s small=%d big=%d anim=%d cost=%d ammo=%d ammocost=%d range=%d dmg=%d aps=%d tfs=%u reload=%d rd=%d "
                   "angle=%016llx acc=%016llx speed=%d ipa=%d fr=%d rank=%d weight=%d sound=%d selector=%d idx=%d dmgtype=%d sp=%u "
                   "gh=%d oh=%d tr=%d rda=%d usesammo=%d auto=%d canshoot=%d cost_reload=[",
                   (int)w.getType(), w.getName(), w.getSmallIconId(), w.getBigIconId(), w.onGroundAnimationId(), w.cost(),
                   w.ammoCapacity(), w.ammoCost(), w.range(), w.damagePerShot(), w.ammoPerShot(), w.timeForShot(), w.reloadTime(),
                   w.rangeDmg(), dbits(w.shotAngle()), dbits(w.shotAcurracy()), w.shotSpeed(), w.impactsPerAmmo(), w.fireRate(),
                   w.rank(), w.weight(), (int)w.getSound(), w.selector(), (int)w.index(), (int)w.dmgType(), w.shotProperty(),
                   (int)w.impactAnims()->groundHit, (int)w.impactAnims()->objectHit, (int)w.impactAnims()->trace_anim,
                   w.impactAnims()->rd_anim, (int)w.usesAmmo(), (int)w.isAutomatic(), (int)w.canShoot());
        for (int a = 0; a <= w.ammoCapacity() + 2 && a < 40; a++) out += fmt("%d,", w.calculateReloadingCost(a));
        out += "]\n";
    }
    report("weapons", out);
    dumpFile(outDir + "/weapons.txt", out);
}

// ---------- Mod 表 ----------
static void partMods(const std::string &outDir) {
    ModManager mm;
    std::string out;
    for (int t = 0; t < 6; t++)
        for (int v = 0; v < 3; v++) {
            Mod *m = mm.getMod((Mod::EModType)t, (Mod::EModVersion)v);
            out += fmt("%d %d cost=%d icon_m=%d icon_f=%d name=%s desc=%s\n", (int)m->getType(), (int)m->getVersion(), m->cost(), m->icon(true), m->icon(false), m->getName(), m->desc());
        }
    mm.reset();
    auto highest = [&]() {
        std::string s;
        for (int t = 0; t < 6; t++) {
            Mod *h = mm.getHighestVersion((Mod::EModType)t);
            s += fmt(" %d", h ? (int)h->getVersion() : -1);
        }
        return s;
    };
    out += "highest:" + highest();
    mm.enableMod(Mod::MOD_LEGS, Mod::MOD_V3); mm.enableMod(Mod::MOD_LEGS, Mod::MOD_V2); mm.enableMod(Mod::MOD_BRAIN, Mod::MOD_V2);
    out += " |" + highest();
    out += "\nlist:";
    for (unsigned i = 0; i < mm.mods_.size(); i++) out += fmt(" %d.%d", (int)mm.mods_.get(i)->getType(), (int)mm.mods_.get(i)->getVersion());
    out += "\n";
    report("mods", out);
    dumpFile(outDir + "/mods.txt", out);
}

// ---------- 管理者、研究、存檔 ----------
struct Sections { std::string wm, mm, am, rm; std::string all() const { return wm + mm + am + rm; } };

static std::string saveOne(const std::string &path, std::function<void(fs_utl::PortableFile &)> fn) {
    {
        fs_utl::PortableFile f;
        f.open_to_overwrite(path.c_str());
        fn(f);
    }
    return readFile(path);
}

static Sections saveAll(const std::string &dir, WeaponManager &wm, ModManager &mm, AgentManager &am, ResearchManager &rm) {
    Sections s;
    s.wm = saveOne(dir + "/sec_wm.bin", [&](fs_utl::PortableFile &f) { wm.saveToFile(f); });
    s.mm = saveOne(dir + "/sec_mm.bin", [&](fs_utl::PortableFile &f) { mm.saveToFile(f); });
    s.am = saveOne(dir + "/sec_am.bin", [&](fs_utl::PortableFile &f) { am.saveToFile(f); });
    s.rm = saveOne(dir + "/sec_rm.bin", [&](fs_utl::PortableFile &f) { rm.saveToFile(f); });
    return s;
}

static std::string listState(WeaponManager &wm, ModManager &mm, ResearchManager &rm) {
    std::string o = "W[";
    for (unsigned i = 0; i < rm.availableWeaponsSearch_.size(); i++) {
        Research *r = rm.availableWeaponsSearch_.get(i);
        o += fmt("%d:%d:%d:%d,", r->getId(), (int)r->getSearchWeapon(), (int)r->getStatus(), r->coeffInd_);
    }
    o += "] M[";
    for (unsigned i = 0; i < rm.availableModsSearch_.size(); i++) {
        Research *r = rm.availableModsSearch_.get(i);
        o += fmt("%d:%d:%d:%d:%d,", r->getId(), (int)r->getSearchModType(), (int)r->getSearchModVersion(), (int)r->getStatus(), r->coeffInd_);
    }
    o += fmt("] aw=%zu am=%zu", wm.availableWeapons_.size(), mm.mods_.size());
    return o;
}

static void partManagers(const std::string &dir) {
    srand(777);
    WeaponManager wm;
    ModManager mm;
    ResearchManager rm(&wm, &mm);
    AgentManager am;
    am.setWeaponManager(&wm);
    am.setModManager(&mm);

    std::vector<int> events;
    auto handle = EventManager::listen<ResearchEndEvent>([&](ResearchEndEvent *e) {
        events.push_back(e->pResearch->getId());
    });
    (void)handle;

    wm.reset(); mm.reset(); am.reset(false);
    if (!rm.reset()) { printf("rm.reset FAILED\n"); return; }

    Sections s0 = saveAll(dir, wm, mm, am, rm);
    report("save_s0", s0.all());
    report("save_s0_wm", s0.wm); report("save_s0_mm", s0.mm); report("save_s0_am", s0.am); report("save_s0_rm", s0.rm);
    dumpFile(dir + "/s0.bin", s0.all());

    // ---- 研究軌跡 ----
    std::string trace;
    trace += "init " + listState(wm, mm, rm) + "\n";
    {
        bool r1 = rm.handleWeaponDiscovered(wm.getWeapon(Weapon::Uzi));
        bool r2 = rm.handleWeaponDiscovered(wm.getWeapon(Weapon::Uzi));
        bool r3 = rm.handleWeaponDiscovered(wm.getWeapon(Weapon::Pistol));
        bool r4 = rm.handleWeaponDiscovered(nullptr);
        trace += fmt("discover %d %d %d %d\n", (int)r1, (int)r2, (int)r3, (int)r4);
        trace += "after-discover " + listState(wm, mm, rm) + "\n";
        Research *u = nullptr;
        for (unsigned i = 0; i < rm.availableWeaponsSearch_.size(); i++)
            if (rm.availableWeaponsSearch_.get(i)->getSearchWeapon() == Weapon::Uzi) u = rm.availableWeaponsSearch_.get(i);
        if (u) {
            trace += fmt("uzi min=%d curr=%d proj=%d progress=[", u->getMinFunding(), u->getCurrFunding(), u->getProjectedHour());
            for (auto &p : u->getProgressList()) trace += fmt("(%08x,%d,%d)", fbits(p.percentage), p.hours, p.coeffId);
            trace += "]\n";
        }
    }
    auto findW = [&](Weapon::WeaponType t) -> Research * {
        for (unsigned i = 0; i < rm.availableWeaponsSearch_.size(); i++)
            if (rm.availableWeaponsSearch_.get(i)->getSearchWeapon() == t) return rm.availableWeaponsSearch_.get(i);
        return nullptr;
    };
    uint32_t st = 31337;
    auto startAndBoost = [&](Research *r) {
        rm.start(r);
        unsigned n = lcg(st) % 6;
        for (unsigned k = 0; k < n; k++) r->incrFunding();
    };
    size_t evSeen = 0;
    auto runSteps = [&](int from, int to) {
        for (int step = from; step < to; step++) {
            if (step == 25 && rm.availableModsSearch_.size() > 0) startAndBoost(rm.availableModsSearch_.get(0));
            if (step == 55) { Research *f = findW(Weapon::Flamer); if (f) startAndBoost(f); }
            if (rm.pCurrResearch_ == nullptr) {
                if (rm.availableWeaponsSearch_.size() > 0) startAndBoost(rm.availableWeaponsSearch_.get(0));
                else if (rm.availableModsSearch_.size() > 0) startAndBoost(rm.availableModsSearch_.get(0));
            }
            if (rm.pCurrResearch_) {
                if (step % 5 == 2) rm.pCurrResearch_->incrFunding();
                if (step % 9 == 4 && rm.pCurrResearch_->coeffInd_ > 0) rm.pCurrResearch_->decrFunding();
            }
            int hours = (int)(lcg(st) % 40);
            int money = (step % 13 == 0) ? (int)(lcg(st) % 3000) : 100000 + (int)(lcg(st) % 5000000);
            int cur = rm.pCurrResearch_ ? rm.pCurrResearch_->getId() : 0;
            int amount = rm.process(hours, money);
            trace += fmt("step %d h=%d m=%d cur=%d -> amount=%d active=%d", step, hours, money, cur, amount,
                         rm.pCurrResearch_ ? rm.pCurrResearch_->getId() : 0);
            if (rm.pCurrResearch_)
                trace += fmt(" st=%d fund=%d proj=%d", (int)rm.pCurrResearch_->getStatus(), rm.pCurrResearch_->getCurrFunding(), rm.pCurrResearch_->getProjectedHour());
            for (; evSeen < events.size(); evSeen++) trace += fmt(" END=%d", events[evSeen]);
            trace += " " + listState(wm, mm, rm) + "\n";
            if (step % 20 == 19) {
                std::string snap = saveOne(dir + "/snap_rm.bin", [&](fs_utl::PortableFile &f) { rm.saveToFile(f); });
                trace += fmt("snapshot rm step=%d len=%zu fnv=%016llx\n", step, snap.size(), (unsigned long long)fnv(snap));
            }
        }
    };
    startAndBoost(findW(Weapon::Laser));
    runSteps(0, 30);

    // ---- 其他設定 ----
    wm.enableWeapon(Weapon::Uzi);
    mm.enableMod(Mod::MOD_LEGS, Mod::MOD_V2);
    mm.enableMod(Mod::MOD_EYES, Mod::MOD_V3);

    // ---- 幹員 ----
    auto w = [&](Weapon::WeaponType t) { return wm.getWeapon(t); };
    am.agent(0)->addMod(mm.getMod(Mod::MOD_LEGS, Mod::MOD_V2));
    am.agent(1)->addMod(mm.getMod(Mod::MOD_ARMS, Mod::MOD_V1));
    am.agent(1)->addMod(mm.getMod(Mod::MOD_BRAIN, Mod::MOD_V1));
    am.agent(2)->removeWeaponAtIndex(0);
    am.agent(2)->addWeapon(WeaponInstance::createInstance(w(Weapon::Scanner)));
    am.agent(2)->addWeapon(WeaponInstance::createInstance(w(Weapon::Uzi), 50));
    am.agent(3)->setActive(false);
    am.agent(4)->set_dead();
    am.agent(5)->addWeapon(WeaponInstance::createInstance(w(Weapon::Shotgun), 7));
    am.agent(5)->addWeapon(WeaponInstance::createInstance(w(Weapon::MediKit)));
    am.agent(6)->addMod(mm.getMod(Mod::MOD_EYES, Mod::MOD_V3));
    am.agent(7)->addMod(mm.getMod(Mod::MOD_CHEST, Mod::MOD_V1));
    am.agent(7)->addMod(mm.getMod(Mod::MOD_HEART, Mod::MOD_V1));
    am.setSquadMember(0, am.agent(5));
    am.setSquadMember(1, am.agent(7));
    am.setSquadMember(3, am.agent(4));
    am.destroyAgentSlot(2);   // 冷凍艙第 2 格變空，小隊第 2 格變空
    am.setSquadMember(2, am.agent(6));
    Agent *c1 = am.createAgent(false);   // 補在第 2 格
    Agent *c2 = am.createAgent(false);   // 第 8 格
    Agent *c3 = am.createAgent(true);    // 第 9 格
    Agent *c4 = am.createAgent(false);   // 第 10 格
    std::string cr = fmt("create %s/%d/%d id=%d | %s/%d/%d id=%d | %s/%d/%d id=%d | %s/%d/%d id=%d\n",
        c1->getName(), (int)c1->isMale(), (int)c1->isActive(), c1->getId(), c2->getName(), (int)c2->isMale(), (int)c2->isActive(), c2->getId(),
        c3->getName(), (int)c3->isMale(), (int)c3->isActive(), c3->getId(), c4->getName(), (int)c4->isMale(), (int)c4->isActive(), c4->getId());
    printf("%s", cr.c_str());
    c1->addWeapon(WeaponInstance::createInstance(w(Weapon::Pistol), 3));
    c2->addWeapon(WeaponInstance::createInstance(w(Weapon::Minigun), 100));
    c2->addMod(mm.getMod(Mod::MOD_LEGS, Mod::MOD_V1));
    c3->addWeapon(WeaponInstance::createInstance(w(Weapon::Persuadatron)));
    c3->addMod(mm.getMod(Mod::MOD_BRAIN, Mod::MOD_V2));
    auto agentState = [&](bool detailed) {
        std::string ag;
        for (int i = 0; i < AgentManager::MAX_AGENT; i++) {
            Agent *a = am.agent((uint8_t)i);
            if (!a) { ag += fmt("slot %d empty\n", i); continue; }
            if (!detailed) { ag += fmt("slot %d id=%d name=%s weapons=%d\n", i, a->getId(), a->getName(), a->numWeapons()); continue; }
            ag += fmt("slot %d id=%d name=%s male=%d active=%d alive=%d weight=%d w=[", i, a->getId(), a->getName(), (int)a->isMale(),
                      (int)a->isActive(), (int)a->isAlive(), a->getInventoryWeight());
            for (int k = 0; k < a->numWeapons(); k++) ag += fmt("%d:%d:%d,", (int)a->weapon(k)->getClass()->getType(), a->weapon(k)->ammoRemaining(), (int)a->weapon(k)->id());
            ag += "] m=[";
            for (int k = 0; k < 6; k++) ag += a->slot(k) ? fmt("%d:%d,", (int)a->slot(k)->getType(), (int)a->slot(k)->getVersion()) : std::string("-,");
            ag += fmt("] maxw=%d speed=%08x regen=%u\n", a->getMaxWeight(), fbits(a->getSpeedMultiplier()), (unsigned)a->getHealthRegenerationPeriod());
        }
        for (int i = 0; i < 4; i++) ag += fmt("squad %d -> %d active=%d\n", i, am.squadMember((size_t)i) ? am.squadMember((size_t)i)->getId() : 0, (int)am.isSquadSlotActive((size_t)i));
        ag += fmt("slotFor(agent5)=%zu slotFor(null)=%zu slotFor(c4)=%zu nextName=%d\n", am.getSquadSlotForAgent(am.agent(5)), am.getSquadSlotForAgent(nullptr), am.getSquadSlotForAgent(c4), am.nextName_);
        return ag;
    };
    std::string ag = agentState(true);
    report("agents_state", ag);
    dumpFile(dir + "/agents_state.txt", ag);

    // ---- 存檔 S1 ----
    Sections s1 = saveAll(dir, wm, mm, am, rm);
    report("save_s1", s1.all());
    report("save_s1_wm", s1.wm); report("save_s1_mm", s1.mm); report("save_s1_am", s1.am); report("save_s1_rm", s1.rm);
    dumpFile(dir + "/s1.bin", s1.all());

    // ---- 讀檔後再存 S2（C++ 讀自己寫的檔，含已知 bug）----
    wm.reset(); mm.reset(); am.reset(false);
    rm.reset();
    {
        fs_utl::PortableFile f;
        f.open_to_read((dir + "/s1.bin").c_str());
        fs_utl::FormatVersion v(1, 3);
        wm.loadFromFile(f, v); mm.loadFromFile(f, v); am.loadFromFile(f, v); rm.loadFromFile(f, v);
    }
    Sections s2 = saveAll(dir, wm, mm, am, rm);
    report("save_s2", s2.all());
    report("save_s2_wm", s2.wm); report("save_s2_mm", s2.mm); report("save_s2_am", s2.am); report("save_s2_rm", s2.rm);
    dumpFile(dir + "/s2.bin", s2.all());
    std::string ag2 = agentState(false);
    report("agents_after_load", ag2);
    dumpFile(dir + "/agents_after_load.txt", ag2);
    trace += "after-load " + listState(wm, mm, rm) + fmt(" active=%d\n", rm.pCurrResearch_ ? rm.pCurrResearch_->getId() : 0);

    // ---- 讀檔後的研究繼續跑 ----
    runSteps(30, 160);
    report("research_trace", trace);
    dumpFile(dir + "/research_trace.txt", trace);
    printf("research_events=%zu\n", events.size());
    printf("counters agentCnt=%d researchCnt=%d weaponIdCnt=%u\n", Agent::agentCnt, Research::researchCnt, (unsigned)WeaponInstance::weaponIdCnt);

    // ---- 探測：小隊指標在原位覆寫後的語意，以及小隊欄位 1 空缺的讀檔 ----
    am.reset(false);
    Agent *ex = am.createAgent(false);
    am.setSquadMember(0, ex);
    am.destroyAgentSlot(1);
    std::string probeBytes = saveOne(dir + "/probe_am.bin", [&](fs_utl::PortableFile &f) { am.saveToFile(f); });
    am.reset(false);
    {
        fs_utl::PortableFile f;
        f.open_to_read((dir + "/probe_am.bin").c_str());
        am.loadFromFile(f, fs_utl::FormatVersion(1, 3));
    }
    std::string probe = "agents:";
    for (int i = 0; i < 10; i++) probe += am.agent((uint8_t)i) ? fmt(" %d", am.agent((uint8_t)i)->getId()) : std::string(" -");
    probe += " squad:";
    for (int i = 0; i < 4; i++) probe += fmt(" %d", am.squadMember((size_t)i) ? am.squadMember((size_t)i)->getId() : 0);
    printf("probe %s | saved=%zu\n", probe.c_str(), probeBytes.size());
}

// ---------- v1.0 格式的幹員（原生位元組序、名字 15 位元組）----------
static void partAgentV10(const std::string &dir) {
    std::string path = dir + "/agent_v10.bin";
    {
        fs_utl::PortableFile f;
        f.open_to_overwrite(path.c_str());
        f.set_system_endian();
        f.write32(40);
        f.write_string("FIFTEENCHARNAM", 15);
        f.write8b(true);
        f.write8b(false);
        f.write32(77);
    }
    fs_utl::PortableFile f;
    f.open_to_read(path.c_str());
    f.set_system_endian();
    Agent a("X", false);
    a.loadFromFile(f, fs_utl::FormatVersion(1, 0));
    printf("agent_v10 id=%d name=%s male=%d active=%d agentCnt=%d\n", a.getId(), a.getName(), (int)a.isMale(), (int)a.isActive(), Agent::agentCnt);
}

int main(int argc, char **argv) {
    std::string out = argc > 1 ? argv[1] : "/w/out";
    std::string src = argc > 2 ? argv[2] : "/w/src";
    std::filesystem::create_directories(out + "/conf");
    std::filesystem::create_directories(out + "/user");
    {
        std::ofstream ini(out + "/conf/freesynd.ini");
        ini << "freesynd_data_dir = " << src << "/data\n";
        ini << "data_dir = " << src << "/data\n";
        std::ofstream uc(out + "/user/user.conf");
        uc << "language = 4\n";
    }
    fs_eng::AppContext ctx;
    ctx.readConfiguration(out + "/conf", out + "/user");
    partIpa(out);
    partTime(out);
    partWeapons(out);
    partMods(out);
    partAgentV10(out);
    partManagers(out);
    return 0;
}
