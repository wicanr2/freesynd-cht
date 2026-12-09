// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/researchmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/researchmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 研究項目的管理者。`ResearchManager` 不再持有 `WeaponManager`、`ModManager` 的指標，需要時以參數傳入。
//!
//! 與 C++ 的結構差異：
//!
//! - 研究項目放在 manager 內的 arena（`Vec<Research>`），[`ResearchId`] 是 arena 索引。
//!   C++ 完成研究後 `delete pResearch`，Rust 保留在 arena 內，因為事件佇列在 kernel 呼叫返回後才派送，
//!   接收端（`ResearchMenu`、`DebriefMenu`）還要依 id 讀取研究的 id、類型、名稱與武器。
//!   `destroy`／`reset`／`load_from_file` 會清空 arena，此前發出的 `ResearchId` 失效。
//! - 兩份清單（`availableModsSearch_`、`availableWeaponsSearch_`）的元素是 [`ResearchListItem`]（arena 索引加顯示名稱）。
//!   研究改名（`improve`）後，以 `set_at` 換成新元素通知監聽者，同 C++「Replace with the same element to refresh listeners」。
//! - 研究完成事件推進呼叫端傳入的 `EventQueue`（`KernelEvent::ResearchEnded`），見 ADR 0004。
//!
//! 與 C++ 的行為差異（登記在 known-differences）：
//!
//! - `loadFromFile` 遇到 `loadResearch` 回 NULL（改造類型不明、`research.dat` 缺項）時，C++ 先對 NULL 呼叫
//!   `loadFromFile` 才檢查，必定當機；Rust 回傳 false。

use fs_engine::app_context::AppContext;
use fs_utils::io::config_file::ConfigFile;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::seq_model::{Labeled, SequenceModel, VectorModel};

use crate::events::{EventQueue, KernelEvent, ResearchId};
use crate::mgr::mod_manager::ModManager;
use crate::mgr::weapon_manager::WeaponManager;
use crate::model::game_mod::{ModType, ModVersion};
use crate::model::id_counters::IdCounters;
use crate::model::research::{ResStatus, ResType, Research};
use crate::model::weapon::WeaponType;

/// 研究清單的元素。比較只看 [`ResearchId`]，對應 C++ 比較 `Research*`。
#[derive(Debug, Clone)]
pub struct ResearchListItem {
    pub research: ResearchId,
    /// 研究的顯示名稱（武器研究被 `improve` 後是該武器的名字）。
    pub name: String,
}

impl PartialEq for ResearchListItem {
    fn eq(&self, other: &Self) -> bool {
        self.research == other.research
    }
}

impl Labeled for ResearchListItem {
    fn label(&self) -> String {
        self.name.clone()
    }
}

/// 對應 C++ `ResearchManager`。
pub struct ResearchManager {
    /// 所有曾建立的研究項目。
    arena: Vec<Research>,
    /// 目前可做的改造研究。
    available_mods_search: VectorModel<ResearchListItem>,
    /// 目前可做的武器研究。
    available_weapons_search: VectorModel<ResearchListItem>,
    /// 同一時間只有一項進行中的研究。
    curr_research: Option<ResearchId>,
}

impl Default for ResearchManager {
    fn default() -> Self {
        ResearchManager::new()
    }
}

impl ResearchManager {
    pub fn new() -> Self {
        ResearchManager {
            arena: Vec::new(),
            available_mods_search: VectorModel::new(),
            available_weapons_search: VectorModel::new(),
            curr_research: None,
        }
    }

    fn destroy(&mut self) {
        self.available_mods_search.clear();
        self.available_weapons_search.clear();
        self.arena.clear();
        self.curr_research = None;
    }

    /// 重設成新遊戲的研究清單：四項武器研究（Uzi、雷射、火焰槍、通行證）與六項改造研究（第二版）。
    /// 任何一項載入失敗就回傳 false。
    pub fn reset(
        &mut self,
        ctx: &AppContext,
        weapons: &WeaponManager,
        counters: &mut IdCounters,
    ) -> bool {
        self.destroy();

        let def_weapons = [
            WeaponType::Uzi,
            WeaponType::Laser,
            WeaponType::Flamer,
            WeaponType::AccessCard,
        ];

        for wt in def_weapons {
            let Some(id) = self.load_research_weapon(ctx, weapons, counters, wt) else {
                return false;
            };
            self.add_weapon_search(id);
        }

        for mt in ModType::ALL {
            let Some(id) = self.load_research_mod(ctx, counters, mt, ModVersion::V2) else {
                return false;
            };
            self.add_mod_search(id);
        }

        true
    }

    /// 目前可做的改造研究清單，供列表框使用。
    pub fn get_available_mods_search(&self) -> &VectorModel<ResearchListItem> {
        &self.available_mods_search
    }

    pub fn get_available_mods_search_mut(&mut self) -> &mut VectorModel<ResearchListItem> {
        &mut self.available_mods_search
    }

    /// 目前可做的武器研究清單，供列表框使用。
    pub fn get_available_weapons_search(&self) -> &VectorModel<ResearchListItem> {
        &self.available_weapons_search
    }

    pub fn get_available_weapons_search_mut(&mut self) -> &mut VectorModel<ResearchListItem> {
        &mut self.available_weapons_search
    }

    /// 進行中的研究，沒有時回 `None`。
    pub fn get_active_search(&self) -> Option<ResearchId> {
        self.curr_research
    }

    /// 依 id 取研究項目。完成的研究仍可取得，直到 manager 重設。
    pub fn research(&self, id: ResearchId) -> Option<&Research> {
        self.arena.get(usize::from(id.0))
    }

    pub fn research_mut(&mut self, id: ResearchId) -> Option<&mut Research> {
        self.arena.get_mut(usize::from(id.0))
    }

    fn alloc(&mut self, r: Research) -> ResearchId {
        self.arena.push(r);
        ResearchId((self.arena.len() - 1) as u16)
    }

    fn list_item(&self, id: ResearchId) -> ResearchListItem {
        let name = self
            .research(id)
            .map(|r| r.get_name().to_string())
            .unwrap_or_default();
        ResearchListItem { research: id, name }
    }

    fn add_weapon_search(&mut self, id: ResearchId) {
        let item = self.list_item(id);
        self.available_weapons_search.add(item);
    }

    fn add_mod_search(&mut self, id: ResearchId) {
        let item = self.list_item(id);
        self.available_mods_search.add(item);
    }

    /// 讀取 `ref/research.dat`。檔案讀不到時記錄錯誤並回 `None`。
    fn read_research_conf(ctx: &AppContext) -> Option<ConfigFile> {
        let filename = ctx.paths.get_freesynd_data_full_path("ref/research.dat");
        match ConfigFile::from_file(&filename) {
            Ok(c) => Some(c),
            Err(_) => {
                log::error!(target: "ResearchManager", "loadResearch: File {} cannot be read", filename.display());
                None
            }
        }
    }

    /// 載入指定武器的研究項目。已送去研究加速的武器會立刻 `improve`。
    fn load_research_weapon(
        &mut self,
        ctx: &AppContext,
        weapons: &WeaponManager,
        counters: &mut IdCounters,
        wt: WeaponType,
    ) -> Option<ResearchId> {
        let conf = Self::read_research_conf(ctx)?;

        let wt_int = wt as i32;
        // C++ 以 readInto 讀取：缺鍵時變數維持原值（C++ 未初始化，Rust 取 0 與空字串）
        let mut name = String::new();
        let mut fund: i32 = 0;
        let mut next: i32 = 0;
        conf.read_into(&mut name, &format!("res.weap.{wt_int}.name"));
        let name = ctx.get_message(&name);
        conf.read_into(&mut fund, &format!("res.weap.{wt_int}.minFund"));
        conf.read_into(&mut next, &format!("res.weap.{wt_int}.next"));

        // 檔案中的常數換成遊戲內的常數
        let next_weap = match next {
            2 => WeaponType::GaussGun,
            4 => WeaponType::Uzi,
            5 => WeaponType::Minigun,
            6 => WeaponType::Laser,
            7 => WeaponType::Flamer,
            8 => WeaponType::LongRange,
            11 => WeaponType::TimeBomb,
            12 => WeaponType::AccessCard,
            13 => WeaponType::EnergyShield,
            _ => WeaponType::Unknown,
        };

        // 建立研究
        let mut res = Research::new_weapon(wt, &name, fund, next_weap, counters);

        // 檢查被研究的武器是否已經發現過
        if let Some(w) = weapons.get_weapon(wt)
            && weapons.was_submitted_to_search(wt)
        {
            res.improve(w);
        }

        Some(self.alloc(res))
    }

    /// 載入指定改造類型與版本的研究項目。缺資料或經費為 0 時記錄錯誤並回 `None`。
    fn load_research_mod(
        &mut self,
        ctx: &AppContext,
        counters: &mut IdCounters,
        mt: ModType,
        version: ModVersion,
    ) -> Option<ResearchId> {
        let conf = Self::read_research_conf(ctx)?;

        let mt_int = mt as i32;
        let ver_int = version as i32;
        let mut name = String::new();
        conf.read_into(&mut name, &format!("res.mod.{mt_int}.{ver_int}.name"));
        let name = ctx.get_message(&name);
        let min: i32 = conf.read_or(&format!("res.mod.{mt_int}.{ver_int}.minFund"), 0);

        if min == 0 || name.is_empty() {
            log::error!(target: "ResearchManager", "loadResearch: Cannot load mod research {mt_int}, version {ver_int}");
            return None;
        }
        Some(self.alloc(Research::new_mod(mt, version, &name, min, counters)))
    }

    /// 開始指定的研究，並暫停目前進行中的研究。
    pub fn start(&mut self, id: ResearchId) {
        // 已有進行中的研究就先暫停
        if let Some(cur) = self.curr_research
            && let Some(r) = self.research_mut(cur)
        {
            r.suspend();
        }

        // 開始研究
        self.curr_research = Some(id);
        if let Some(r) = self.research_mut(id) {
            r.start();
        }
    }

    /// 結束指定的研究：開放研究出的武器或改造，若有下一項研究就換上去，沒有就從清單移除。
    /// 完成事件推進 `events`。
    fn complete(
        &mut self,
        id: ResearchId,
        ctx: &AppContext,
        weapons: &mut WeaponManager,
        mods: &mut ModManager,
        counters: &mut IdCounters,
        events: &mut EventQueue,
    ) {
        let Some(r) = self.research(id) else {
            return;
        };
        let (res_type, search_weapon, next_weapon, mod_type, mod_version) = (
            r.get_type(),
            r.get_search_weapon(),
            r.get_next_weapon_res(),
            r.get_search_mod_type(),
            r.get_search_mod_version(),
        );

        let mut next_res: Option<ResearchId> = None;
        // 開放新武器或改造
        if res_type == ResType::Equips {
            weapons.enable_weapon(search_weapon);
            // 載入下一項研究
            if next_weapon != WeaponType::Unknown {
                next_res = self.load_research_weapon(ctx, weapons, counters, next_weapon);
            }
        } else {
            mods.enable_mod(mod_type, mod_version);
            // 載入下一項研究
            if mod_version == ModVersion::V2 {
                next_res = self.load_research_mod(ctx, counters, mod_type, ModVersion::V3);
            }
        }

        // 同領域有新的研究
        if let Some(next) = next_res {
            // 換成新的研究
            self.replace_search(id, next);
        } else {
            // 這個領域已經沒有研究了
            self.remove_search(id);
        }

        // 通知有變化
        events.push(KernelEvent::ResearchEnded { research: id });

        if self.curr_research == Some(id) {
            self.curr_research = None;
        }
        // C++ 在這裡 delete 研究；Rust 留在 arena 供事件接收端讀取
    }

    /// 推進進行中的研究，回傳這段時間花掉的錢。研究完成時推送 `ResearchEnded`。
    ///
    /// `hour_elapsed` 在 C++ 是 `int`，傳進 `Research::updateProgression` 時隱含轉成 `short`。
    pub fn process(
        &mut self,
        hour_elapsed: i32,
        money_left: i32,
        ctx: &AppContext,
        weapons: &mut WeaponManager,
        mods: &mut ModManager,
        counters: &mut IdCounters,
        events: &mut EventQueue,
    ) -> i32 {
        let mut amount = 0;

        if let Some(cur) = self.curr_research
            && let Some(r) = self.research_mut(cur)
            && r.get_status() == ResStatus::Started
        {
            amount = r.update_progression(hour_elapsed as i16, money_left);

            if r.get_status() == ResStatus::Finished {
                self.complete(cur, ctx, weapons, mods, counters, events);
            }
        }

        amount
    }

    /// 清單中 `old` 所在的位置，依 Research 的 `id`（計數器值）比對。
    fn find_in_list(&self, list: &VectorModel<ResearchListItem>, old: ResearchId) -> Option<usize> {
        let old_id = self.research(old)?.get_id();
        (0..list.size()).find(|&i| {
            list.get(i as u32)
                .ok()
                .and_then(|it| self.research(it.research))
                .is_some_and(|r| r.get_id() == old_id)
        })
    }

    fn replace_search(&mut self, old: ResearchId, new: ResearchId) {
        let is_equips = self
            .research(old)
            .is_some_and(|r| r.get_type() == ResType::Equips);
        let list = if is_equips {
            &self.available_weapons_search
        } else {
            &self.available_mods_search
        };
        if let Some(i) = self.find_in_list(list, old) {
            let item = self.list_item(new);
            let list = if is_equips {
                &mut self.available_weapons_search
            } else {
                &mut self.available_mods_search
            };
            let _ = list.set_at(i as u32, item);
        }
    }

    /// 這個領域已經沒有研究了。
    fn remove_search(&mut self, old: ResearchId) {
        let is_equips = self
            .research(old)
            .is_some_and(|r| r.get_type() == ResType::Equips);
        let list = if is_equips {
            &self.available_weapons_search
        } else {
            &self.available_mods_search
        };
        if let Some(i) = self.find_in_list(list, old) {
            let list = if is_equips {
                &mut self.available_weapons_search
            } else {
                &mut self.available_mods_search
            };
            let _ = list.remove(i as u32);
        }
    }

    /// 任務中撿到了未知的武器，用它加速對應的研究。第一次送出這種武器時回傳 true。
    /// 研究因加成而完成時推送 `ResearchEnded`。
    pub fn handle_weapon_discovered(
        &mut self,
        weapon_type: WeaponType,
        ctx: &AppContext,
        weapons: &mut WeaponManager,
        mods: &mut ModManager,
        counters: &mut IdCounters,
        events: &mut EventQueue,
    ) -> bool {
        let Some(weapon) = weapons.get_weapon(weapon_type).cloned() else {
            return false;
        };
        if weapons.was_submitted_to_search(weapon_type) {
            return false;
        }

        // 第一次送出這種武器
        weapons.submit_to_search(weapon_type);
        // 找有沒有這種武器的研究
        for i in 0..self.available_weapons_search.size() {
            let Ok(item) = self.available_weapons_search.get(i as u32) else {
                continue;
            };
            let rid = item.research;
            if self
                .research(rid)
                .is_some_and(|r| r.get_search_weapon() == weapon_type)
            {
                // 目前就有這種武器的研究
                if let Some(r) = self.research_mut(rid) {
                    r.improve(&weapon);
                }

                if self
                    .research(rid)
                    .is_some_and(|r| r.get_status() == ResStatus::Finished)
                {
                    // 加成後研究完成
                    self.complete(rid, ctx, weapons, mods, counters, events);
                } else {
                    // 換成同一個項目（名稱可能已改），讓監聽者更新
                    let refreshed = self.list_item(rid);
                    let _ = self.available_weapons_search.set_at(i as u32, refreshed);
                }
                break;
            }
        }

        true
    }

    /// 寫入存檔：改造研究清單、武器研究清單，最後是進行中研究的 id（沒有為 0）。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        // 改造研究
        file.write32(self.available_mods_search.size() as u32);
        for i in 0..self.available_mods_search.size() {
            if let Ok(item) = self.available_mods_search.get(i as u32)
                && let Some(r) = self.research(item.research)
            {
                r.save_to_file(file);
            }
        }

        // 武器研究
        file.write32(self.available_weapons_search.size() as u32);
        for i in 0..self.available_weapons_search.size() {
            if let Ok(item) = self.available_weapons_search.get(i as u32)
                && let Some(r) = self.research(item.research)
            {
                r.save_to_file(file);
            }
        }

        // 進行中的研究
        let cur_id = self
            .curr_research
            .and_then(|c| self.research(c))
            .map_or(0, |r| r.get_id());
        file.write32(cur_id as u32);

        true
    }

    /// 讀取存檔。先清空現有研究。
    pub fn load_from_file(
        &mut self,
        infile: &mut PortableFile,
        v: &FormatVersion,
        ctx: &AppContext,
        weapons: &WeaponManager,
        counters: &mut IdCounters,
    ) -> bool {
        // 清掉現有的研究
        self.destroy();

        // 改造研究
        let nb_res = infile.read32();
        for _ in 0..nb_res {
            let mt = ModType::from_i32(infile.read32() as i32);
            let mv = ModVersion::from_i32(infile.read32() as i32);

            // C++ 對 NULL 呼叫 loadFromFile 後才檢查，必定當機
            let Some(id) = self.load_research_mod(ctx, counters, mt, mv) else {
                return false;
            };
            if let Some(r) = self.research_mut(id) {
                r.load_from_file(infile, ResType::Mods, v);
            }
            self.add_mod_search(id);
            // 壞檔案：串流失敗後每次都讀到 0，不再繼續
            if !infile.good() {
                break;
            }
        }

        // 武器研究
        let nb_res = infile.read32();
        for _ in 0..nb_res {
            let wt = WeaponType::from_i32(infile.read32() as i32);

            let Some(id) = self.load_research_weapon(ctx, weapons, counters, wt) else {
                return false;
            };
            if let Some(r) = self.research_mut(id) {
                r.load_from_file(infile, ResType::Equips, v);
            }
            self.add_weapon_search(id);
            if !infile.good() {
                break;
            }
        }

        let id = infile.read32() as i32;
        if id != 0 {
            for i in 0..self.available_mods_search.size() {
                if let Ok(item) = self.available_mods_search.get(i as u32)
                    && self
                        .research(item.research)
                        .is_some_and(|r| r.get_id() == id)
                {
                    self.curr_research = Some(item.research);
                    return true;
                }
            }

            for i in 0..self.available_weapons_search.size() {
                if let Ok(item) = self.available_weapons_search.get(i as u32)
                    && self
                        .research(item.research)
                        .is_some_and(|r| r.get_id() == id)
                {
                    self.curr_research = Some(item.research);
                    return true;
                }
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{save_bytes, test_ctx_en};
    use std::sync::Arc;

    struct Env {
        ctx: AppContext,
        counters: IdCounters,
        wm: WeaponManager,
        mm: ModManager,
        rm: ResearchManager,
        events: EventQueue,
    }

    fn env() -> Env {
        let ctx = test_ctx_en();
        let mut wm = WeaponManager::new();
        wm.reset(&ctx);
        let mut mm = ModManager::new(&ctx);
        mm.reset();
        let mut counters = IdCounters::default();
        let mut rm = ResearchManager::new();
        assert!(rm.reset(&ctx, &wm, &mut counters));
        Env {
            ctx,
            counters,
            wm,
            mm,
            rm,
            events: Vec::new(),
        }
    }

    impl Env {
        fn weapon_research(&self, t: WeaponType) -> ResearchId {
            let list = self.rm.get_available_weapons_search();
            (0..list.size())
                .map(|i| list.get(i as u32).unwrap().research)
                .find(|&id| self.rm.research(id).unwrap().get_search_weapon() == t)
                .expect("武器研究")
        }

        fn process(&mut self, hours: i32, money: i32) -> i32 {
            self.rm.process(
                hours,
                money,
                &self.ctx,
                &mut self.wm,
                &mut self.mm,
                &mut self.counters,
                &mut self.events,
            )
        }

        fn discover(&mut self, t: WeaponType) -> bool {
            self.rm.handle_weapon_discovered(
                t,
                &self.ctx,
                &mut self.wm,
                &mut self.mm,
                &mut self.counters,
                &mut self.events,
            )
        }
    }

    fn weapon_types(rm: &ResearchManager) -> Vec<WeaponType> {
        let list = rm.get_available_weapons_search();
        (0..list.size())
            .map(|i| {
                rm.research(list.get(i as u32).unwrap().research)
                    .unwrap()
                    .get_search_weapon()
            })
            .collect()
    }

    #[test]
    fn reset_creates_four_weapon_and_six_mod_researches() {
        let e = env();
        assert_eq!(
            weapon_types(&e.rm),
            [
                WeaponType::Uzi,
                WeaponType::Laser,
                WeaponType::Flamer,
                WeaponType::AccessCard
            ]
        );
        let mods = e.rm.get_available_mods_search();
        assert_eq!(mods.size(), 6);
        for (i, t) in ModType::ALL.into_iter().enumerate() {
            let r = e.rm.research(mods.get(i as u32).unwrap().research).unwrap();
            assert_eq!(
                (r.get_search_mod_type(), r.get_search_mod_version()),
                (t, ModVersion::V2)
            );
            assert!(r.get_min_funding() > 0);
        }
        // id 依建立順序：4 項武器研究、6 項改造研究
        assert_eq!(e.counters.research_cnt, 11);
        assert!(e.rm.get_active_search().is_none());
        // 顯示名稱取自語言檔，列表元素帶同一個名稱
        let first = e.rm.get_available_weapons_search().get(0).unwrap();
        assert_eq!(
            first.name,
            e.rm.research(first.research).unwrap().get_name()
        );
        assert_ne!(first.name, "?");
    }

    #[test]
    fn start_suspends_the_current_research() {
        let mut e = env();
        let uzi = e.weapon_research(WeaponType::Uzi);
        let laser = e.weapon_research(WeaponType::Laser);
        e.rm.start(uzi);
        assert_eq!(e.rm.get_active_search(), Some(uzi));
        assert_eq!(e.rm.research(uzi).unwrap().get_status(), ResStatus::Started);
        e.rm.start(laser);
        assert_eq!(e.rm.get_active_search(), Some(laser));
        assert_eq!(
            e.rm.research(uzi).unwrap().get_status(),
            ResStatus::Suspended
        );
        assert_eq!(
            e.rm.research(laser).unwrap().get_status(),
            ResStatus::Started
        );
    }

    #[test]
    fn process_only_advances_a_started_research() {
        let mut e = env();
        // 沒有進行中的研究
        assert_eq!(e.process(10, 1_000_000), 0);
        let uzi = e.weapon_research(WeaponType::Uzi);
        e.rm.start(uzi);
        let spent = e.process(10, 1_000_000);
        assert!(spent > 0);
        assert!(e.events.is_empty());
        // 暫停後不再推進
        e.rm.research_mut(uzi).unwrap().suspend();
        assert_eq!(e.process(10, 1_000_000), 0);
    }

    #[test]
    fn completion_enables_weapon_replaces_entry_and_pushes_event() {
        let mut e = env();
        let uzi = e.weapon_research(WeaponType::Uzi);
        assert!(!e.wm.is_available(e.wm.get_weapon(WeaponType::Uzi).unwrap()));
        e.rm.start(uzi);
        let pistol = Arc::clone(e.wm.get_weapon(WeaponType::Pistol).unwrap());
        for _ in 0..3 {
            e.rm.research_mut(uzi).unwrap().improve(&pistol);
        }
        let spent = e.process(1000, 100_000_000);
        assert!(spent > 0);
        // 完成：新武器開放、事件推進、沒有進行中的研究
        assert!(e.wm.get_available(WeaponType::Uzi).is_some());
        assert_eq!(e.events, [KernelEvent::ResearchEnded { research: uzi }]);
        assert!(e.rm.get_active_search().is_none());
        // 完成的研究仍可讀取，狀態是已完成
        let done = e.rm.research(uzi).unwrap();
        assert_eq!(
            (done.get_status(), done.get_search_weapon()),
            (ResStatus::Finished, WeaponType::Uzi)
        );
        // 清單第一格換成下一項武器研究（Uzi 的下一項不是未知），總數不變
        let types = weapon_types(&e.rm);
        assert_eq!(types.len(), 4);
        assert!(!types.contains(&WeaponType::Uzi));
        assert_eq!(types[0], done.get_next_weapon_res());
    }

    #[test]
    fn completion_of_a_mod_research_enables_the_mod_and_chains_to_v3() {
        let mut e = env();
        let first = e.rm.get_available_mods_search().get(0).unwrap().research;
        assert!(e.mm.get_available_mods().size() == 6);
        e.rm.start(first);
        // 倍率拉到最高，一次給足時間與預算
        for _ in 0..9 {
            e.rm.research_mut(first).unwrap().incr_funding();
        }
        e.process(10_000, i32::MAX);
        assert_eq!(e.events, [KernelEvent::ResearchEnded { research: first }]);
        assert_eq!(e.mm.get_available_mods().size(), 7);
        // 第二版研究完成後，同一格換成第三版研究
        let replaced = e.rm.get_available_mods_search().get(0).unwrap().research;
        let r = e.rm.research(replaced).unwrap();
        assert_eq!(
            (r.get_search_mod_type(), r.get_search_mod_version()),
            (ModType::Legs, ModVersion::V3)
        );
        // 第三版研究完成後沒有下一項，該項從清單移除
        e.rm.start(replaced);
        for _ in 0..9 {
            e.rm.research_mut(replaced).unwrap().incr_funding();
        }
        e.process(10_000, i32::MAX);
        assert_eq!(e.rm.get_available_mods_search().size(), 5);
        assert_eq!(e.mm.get_available_mods().size(), 8);
        assert_eq!(e.events.len(), 2);
    }

    #[test]
    fn discovered_weapon_boosts_matching_research_once() {
        let mut e = env();
        let uzi = e.weapon_research(WeaponType::Uzi);
        assert!(e.discover(WeaponType::Uzi));
        // 第二次送同一種武器沒有效果
        assert!(!e.discover(WeaponType::Uzi));
        let r = e.rm.research(uzi).unwrap();
        assert_eq!(r.get_progress_list().last().unwrap().percentage, 25.0);
        assert_eq!(r.get_progress_list().len(), 2);
        assert_ne!(r.get_name(), "?");
        // 清單項目的名稱同步更新成武器名稱
        let item = e.rm.get_available_weapons_search().get(0).unwrap();
        assert_eq!(
            item.name,
            e.wm.get_weapon(WeaponType::Uzi).unwrap().get_name()
        );
        assert!(e.wm.was_submitted_to_search(WeaponType::Uzi));
        // 沒有對應研究的武器：標記已送出，清單不變
        assert!(e.discover(WeaponType::Pistol));
        assert_eq!(weapon_types(&e.rm).len(), 4);
        // 不存在的武器
        assert!(!e.discover(WeaponType::Unknown));
    }

    #[test]
    fn discovery_that_reaches_one_hundred_percent_completes_the_research() {
        let mut e = env();
        let uzi = e.weapon_research(WeaponType::Uzi);
        let pistol = Arc::clone(e.wm.get_weapon(WeaponType::Pistol).unwrap());
        for _ in 0..3 {
            e.rm.research_mut(uzi).unwrap().improve(&pistol);
        }
        assert!(e.discover(WeaponType::Uzi));
        assert_eq!(e.events, [KernelEvent::ResearchEnded { research: uzi }]);
        assert!(e.wm.get_available(WeaponType::Uzi).is_some());
    }

    #[test]
    fn research_loaded_after_discovery_is_improved_immediately() {
        let mut e = env();
        e.wm.submit_to_search(WeaponType::GaussGun);
        let id =
            e.rm.load_research_weapon(&e.ctx, &e.wm, &mut e.counters, WeaponType::GaussGun)
                .unwrap();
        let r = e.rm.research(id).unwrap();
        assert_eq!(r.get_progress_list().last().unwrap().percentage, 25.0);
    }

    #[test]
    fn save_and_load_round_trip_restores_active_research() {
        let mut e = env();
        let laser = e.weapon_research(WeaponType::Laser);
        e.rm.start(laser);
        e.process(20, 10_000_000);
        let bytes = save_bytes(|f| {
            e.rm.save_to_file(f);
        });
        // 改造研究 6 項、武器研究 4 項：各項的大小固定部分加上進度點
        let mut fresh = ResearchManager::new();
        let mut counters = IdCounters::default();
        let ok = fresh.load_from_file(
            &mut PortableFile::from_bytes(bytes.clone()),
            &FormatVersion::new(1, 3),
            &e.ctx,
            &e.wm,
            &mut counters,
        );
        assert!(ok);
        let active = fresh.get_active_search().expect("進行中的研究");
        let r = fresh.research(active).unwrap();
        assert_eq!(
            (r.get_search_weapon(), r.get_status()),
            (WeaponType::Laser, ResStatus::Started)
        );
        assert_eq!(r.get_id(), e.rm.research(laser).unwrap().get_id());
        assert_eq!(
            save_bytes(|f| {
                fresh.save_to_file(f);
            }),
            bytes
        );
    }

    #[test]
    fn load_clears_existing_researches_first() {
        let mut e = env();
        let empty = save_bytes(|f| {
            ResearchManager::new().save_to_file(f);
        });
        assert_eq!(empty.len(), 12);
        let ok = e.rm.load_from_file(
            &mut PortableFile::from_bytes(empty),
            &FormatVersion::new(1, 3),
            &e.ctx,
            &e.wm,
            &mut e.counters,
        );
        assert!(ok);
        assert_eq!(e.rm.get_available_mods_search().size(), 0);
        assert_eq!(e.rm.get_available_weapons_search().size(), 0);
        // 舊的 ResearchId 失效
        assert!(e.rm.research(ResearchId(0)).is_none());
    }

    #[test]
    fn load_with_unknown_mod_type_fails_instead_of_crashing() {
        let mut e = env();
        let mut data = Vec::new();
        data.extend_from_slice(&1u32.to_be_bytes()); // 一項改造研究
        data.extend_from_slice(&9u32.to_be_bytes()); // 類型不明
        data.extend_from_slice(&1u32.to_be_bytes());
        let ok = e.rm.load_from_file(
            &mut PortableFile::from_bytes(data),
            &FormatVersion::new(1, 3),
            &e.ctx,
            &e.wm,
            &mut e.counters,
        );
        assert!(!ok);
    }

    #[test]
    fn load_with_unknown_active_id_leaves_no_active_research() {
        let mut e = env();
        let mut data = Vec::new();
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&77u32.to_be_bytes());
        let ok = e.rm.load_from_file(
            &mut PortableFile::from_bytes(data),
            &FormatVersion::new(1, 3),
            &e.ctx,
            &e.wm,
            &mut e.counters,
        );
        assert!(ok);
        assert!(e.rm.get_active_search().is_none());
    }
}
