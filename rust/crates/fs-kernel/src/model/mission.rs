// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/mission.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/mission.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 本檔含 `mission.cpp` 從檔首到 `isStairs` 的部分（結構、開始、`handleTick`、物件增刪查、任務目標、統計）。
//! `setSurfaces` 之後的地表與視線函式在 `mission_surfaces.rs`。
//!
//! 任務擁有所有物件的 arena（見 ADR 0002）：`peds`、`vehicles`、`statics`、`weapons`、`sfx_objects`、`projectile_shots`。
//! 地上的武器另以 `weapons_on_ground` 登記（C++ 的 `weaponsOnGround_`），身上的武器登記在行人的 `weapons`。
//!
//! 與 C++ 的差異：
//!
//! - C++ 以 `EventManager::fire` 立即送出事件；Rust 版排入 [`Mission::events`]，由呼叫端在 tick 後取走。
//!   音效同理排入 [`Mission::sounds`]。
//! - `mission.cpp` 的 `thread_local std::mt19937` 與其他檔的 `rand()` 合併為 [`Mission::rng`]（[`GameRng`] 內含兩者），
//!   由建立任務的呼叫端給定種子。
//! - `mmax_m_xy` 在 C++ 到 `setSurfaces` 才設定；Rust 版建構時就設為 `mmax_x * mmax_y`（`setSurfaces` 設的也是這個值）。
//! - `MissionStats::precision` 在沒有射擊時 C++ 除以零；Rust 版回傳 0。

use std::sync::Arc;

use fs_engine::sound::sound::InGameSample;
use fs_utils::common::read_le_uint16;
use fs_utils::misc::rng::GameRng;

use crate::events::{EventQueue, KernelEvent, MissionStatus};
use crate::ia::behaviour::BehaviourEvent;
use crate::mgr::weapon_manager::WeaponManager;

use fs_engine::gfx::animation_manager::AnimationManager;

use super::damage::DamageType;
use super::id_counters::IdCounters;
use super::ids::{ObjRef, ObjectNature, PedId, StaticId, VehicleId, WeaponId};
use super::level_data::MapInfos;
use super::map::{Map, MiniMap};
use super::map_object::{MapObjectBase, ShootableData};
use super::objective_desc::{ObjectiveDesc, ObjectiveStatus};
use super::path_surfaces::FloodPointDesc;
use super::ped::{OG_DM_AGENT, PedInstance, PedType};
use super::position::TilePoint;
use super::sfx_object::SfxObject;
use super::shot::ProjectileShot;
use super::squad::Squad;
use super::statics::Static;
use super::vehicle::Vehicle;
use super::weapon::{Weapon, WeaponInstance, WeaponType};

/// `kBMaskBlockerTargetOutOfMap`
pub const BMASK_BLOCKER_TARGET_OUT_OF_MAP: u8 = 0x20;
/// `kBMaskBlockerTargetObjectUpdated`
pub const BMASK_BLOCKER_TARGET_OBJECT_UPDATED: u8 = 0x02;
/// `kBMaskBlockerTargetPosUpdated`
pub const BMASK_BLOCKER_TARGET_POS_UPDATED: u8 = 0x04;

/// 任務 tick 期間需要、但不屬於任務的資源。
pub struct SimEnv<'a> {
    pub anim_mgr: &'a AnimationManager,
    /// `WeaponInstance`、`SFXObject` 的 id 計數器。
    pub counters: &'a mut IdCounters,
}

/// 對應 C++ `MissionStats`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MissionStats {
    nb_agents: usize,
    mission_duration: u32,
    nb_agent_captured: usize,
    enemy_killed: i32,
    criminal_killed: i32,
    civil_killed: i32,
    police_killed: i32,
    guard_killed: i32,
    convinced: i32,
    nb_of_shots: i32,
    nb_of_hits: i32,
}

impl MissionStats {
    pub fn init(&mut self, nb_agents: usize) {
        *self = MissionStats { nb_agents, ..MissionStats::default() };
    }

    pub fn nb_of_shots(&self) -> i32 {
        self.nb_of_shots
    }

    pub fn nb_of_hits(&self) -> i32 {
        self.nb_of_hits
    }

    /// 命中率（百分比）。C++ 在 `nbOfShots_` 為 0 時除以零，Rust 版回傳 0。
    pub fn precision(&self) -> i32 {
        if self.nb_of_shots == 0 {
            return 0;
        }
        self.nb_of_hits.wrapping_mul(100) / self.nb_of_shots
    }

    pub fn enemy_killed(&self) -> i32 {
        self.enemy_killed
    }

    pub fn criminal_killed(&self) -> i32 {
        self.criminal_killed
    }

    pub fn civil_killed(&self) -> i32 {
        self.civil_killed
    }

    pub fn police_killed(&self) -> i32 {
        self.police_killed
    }

    pub fn guard_killed(&self) -> i32 {
        self.guard_killed
    }

    pub fn convinced(&self) -> i32 {
        self.convinced
    }

    pub fn mission_duration(&self) -> u32 {
        self.mission_duration
    }

    pub fn nb_agents(&self) -> usize {
        self.nb_agents
    }

    pub fn nb_agent_captured(&self) -> usize {
        self.nb_agent_captured
    }

    pub fn incr_shots(&mut self, shots: i32) {
        self.nb_of_shots = self.nb_of_shots.wrapping_add(shots);
    }

    pub fn incr_hits(&mut self, hits: i32) {
        self.nb_of_hits = self.nb_of_hits.wrapping_add(hits);
    }

    pub fn incr_enemy_killed(&mut self) {
        self.enemy_killed += 1;
    }

    pub fn incr_criminal_killed(&mut self) {
        self.criminal_killed += 1;
    }

    pub fn incr_civil_killed(&mut self) {
        self.civil_killed += 1;
    }

    pub fn incr_guard_killed(&mut self) {
        self.guard_killed += 1;
    }

    pub fn incr_police_killed(&mut self) {
        self.police_killed += 1;
    }

    pub fn incr_agent_captured(&mut self) {
        self.nb_agent_captured += 1;
    }

    pub fn incr_convinced(&mut self) {
        self.convinced += 1;
    }

    pub fn incr_mission_duration(&mut self, elapsed: u32) {
        self.mission_duration = self.mission_duration.wrapping_add(elapsed);
    }
}

/// 對應 C++ `Mission`。
#[derive(Debug, Clone)]
pub struct Mission {
    pub(crate) vehicles: Vec<Vehicle>,
    pub(crate) peds: Vec<PedInstance>,
    /// 任務中所有的武器實例，地上與身上的都在這裡。
    pub(crate) weapons: Vec<WeaponInstance>,
    /// `weaponsOnGround_`：地上的武器，依放下的順序。
    pub(crate) weapons_on_ground: Vec<WeaponId>,
    pub(crate) statics: Vec<Static>,
    pub(crate) sfx_objects: Vec<SfxObject>,
    pub(crate) projectile_shots: Vec<ProjectileShot>,
    /// `armedPedsVec_`
    pub(crate) armed_peds: Vec<PedId>,
    pub(crate) objectives: Vec<ObjectiveDesc>,
    pub(crate) cur_objective: u16,
    pub(crate) status: MissionStatus,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    i_map_id: u16,
    pub(crate) map: Arc<Map>,
    pub(crate) stats: MissionStats,
    pub(crate) minimap: MiniMap,
    pub(crate) squad: Squad,
    /// 每格的地表種類（`setSurfaces` 建立前為空）。索引 `x + y * mmax_x + z * mmax_m_xy`。
    pub mtsurfaces: Vec<u8>,
    pub mdpoints: Vec<FloodPointDesc>,
    pub mdpoints_cp: Vec<FloodPointDesc>,
    pub mmax_x: i32,
    pub mmax_y: i32,
    pub mmax_z: i32,
    pub mmax_m_xy: i32,
    /// 任務用的亂數，C++ 的 `rand()` 與 `mission.cpp` 的 `mt19937`。
    pub rng: GameRng,
    /// 本 tick 發出的事件。
    pub events: EventQueue,
    /// 本 tick 要播放的音效。
    pub sounds: Vec<InGameSample>,
    /// `g_Ctx.isSmartAI()`，載入時決定守衛的行為元件。
    pub(crate) smart_ai: bool,
    /// 行為被 `std::mem::take` 取出執行時送給它的事件（ADR 0002 第 5 點）。
    pub(crate) pending_behaviour_events: Vec<BehaviourEvent>,
}

impl Mission {
    /// 對應 `Mission(map_infos, pMap)`。
    pub fn new(map_infos: &MapInfos, map: Arc<Map>, rng: GameRng) -> Mission {
        let (mmax_x, mmax_y, mmax_z) = map.map_dimensions();
        let minimap = MiniMap::new(&map);
        Mission {
            vehicles: Vec::new(),
            peds: Vec::new(),
            weapons: Vec::new(),
            weapons_on_ground: Vec::new(),
            statics: Vec::new(),
            sfx_objects: Vec::new(),
            projectile_shots: Vec::new(),
            armed_peds: Vec::new(),
            objectives: Vec::new(),
            cur_objective: 0,
            status: MissionStatus::Running,
            min_x: read_le_uint16(&map_infos.min_x) as i32 / 2,
            min_y: read_le_uint16(&map_infos.min_y) as i32 / 2,
            max_x: read_le_uint16(&map_infos.max_x) as i32 / 2,
            max_y: read_le_uint16(&map_infos.max_y) as i32 / 2,
            i_map_id: read_le_uint16(&map_infos.map),
            map,
            stats: MissionStats::default(),
            minimap,
            squad: Squad::new(),
            mtsurfaces: Vec::new(),
            mdpoints: Vec::new(),
            mdpoints_cp: Vec::new(),
            mmax_x,
            mmax_y,
            mmax_z,
            mmax_m_xy: mmax_x * mmax_y,
            rng,
            events: Vec::new(),
            sounds: Vec::new(),
            smart_ai: false,
            pending_behaviour_events: Vec::new(),
        }
    }

    pub fn set_smart_ai(&mut self, smart_ai: bool) {
        self.smart_ai = smart_ai;
    }

    pub fn is_smart_ai(&self) -> bool {
        self.smart_ai
    }

    /// 取走行為執行期間排入、尚未投遞的事件（ADR 0002 第 5 點）。正常流程由 `restore_behaviour` 在行為放回時依序投遞，
    /// tick 之間這個佇列應為空；本函式供測試與除錯檢查。
    pub fn take_pending_behaviour_events(&mut self) -> Vec<BehaviourEvent> {
        std::mem::take(&mut self.pending_behaviour_events)
    }

    // ---- 狀態 ----

    pub fn failed(&self) -> bool {
        self.status == MissionStatus::Failed
    }

    pub fn completed(&self) -> bool {
        self.status == MissionStatus::Completed
    }

    pub fn is_running(&self) -> bool {
        self.status == MissionStatus::Running
    }

    pub fn get_status(&self) -> MissionStatus {
        self.status
    }

    /// 對應 `start(weaponMgr)`：初始化統計，並把可用的最好武器發給沒有武器的敵方幹員。
    pub fn start(&mut self, weapon_mgr: &WeaponManager, counters: &mut IdCounters) {
        log::info!(target: "Mission", "Start mission");
        self.stats.init(self.squad.size());
        self.cur_objective = 0;
        let available_weapons = weapon_mgr.get_available_for_dmg_type(DamageType::Bullet.bits());
        let bomb = weapon_mgr.get_available(WeaponType::TimeBomb).cloned();
        self.assign_weapons_to_enemy_agents(&available_weapons, bomb.as_ref(), counters);
    }

    /// 對應 `findTopTwoWeapons`：等級最高與次高的武器索引，沒有時為 -1。
    fn find_top_two_weapons(weapons: &[Arc<Weapon>]) -> (i32, i32) {
        let (mut index_best, mut index_second) = (-1i32, -1i32);
        let (mut rank_best, mut rank_second) = (-1i32, -1i32);
        for (i, w) in weapons.iter().enumerate() {
            let weapon_rank = w.rank();
            if weapon_rank > rank_best {
                rank_second = rank_best;
                index_second = index_best;
                rank_best = weapon_rank;
                index_best = i as i32;
            } else if weapon_rank > rank_second {
                rank_second = weapon_rank;
                index_second = i as i32;
            }
        }
        (index_best, index_second)
    }

    /// 對應 `assignWeaponsToEnemyAgents`。每個沒有武器的敵方幹員抽一次 `uniform_int(0, 255)`
    /// （只在有次佳武器時抽），大於 200 時拿次佳武器。
    fn assign_weapons_to_enemy_agents(
        &mut self,
        weapons: &[Arc<Weapon>],
        bomb: Option<&Arc<Weapon>>,
        counters: &mut IdCounters,
    ) {
        let (index_best, index_second) = Self::find_top_two_weapons(weapons);
        for i in self.squad.size()..self.peds.len() {
            let pid = PedId(i as u16);
            let p = &self.peds[i];
            if p.obj_group_def() == OG_DM_AGENT && p.num_weapons() == 0 {
                let mut index_to_give = index_best;
                if index_second != -1 && self.rng.uniform_int(0, 255) > 200 {
                    index_to_give = index_second;
                }
                if index_to_give != -1 && (index_to_give as usize) < weapons.len() {
                    let wi = WeaponInstance::create_instance(&weapons[index_to_give as usize], -1, counters);
                    let wid = self.add_weapon_instance(wi);
                    self.ped_add_weapon(pid, wid);
                    self.weapons[wid.index()].set_owner(Some(pid));
                }
                if let Some(b) = bomb {
                    let wi = WeaponInstance::create_instance(b, -1, counters);
                    let wid = self.add_weapon_instance(wi);
                    self.ped_add_weapon(pid, wid);
                    self.weapons[wid.index()].set_owner(Some(pid));
                }
            }
        }
    }

    /// 對應 `endWithStatus`：設定狀態、送出 `MissionEndedEvent` 並結算統計。
    pub fn end_with_status(&mut self, status: MissionStatus) {
        self.status = status;
        self.events.push(KernelEvent::MissionEnded { status });
        self.update_stats();
    }

    /// 對應 `handleTick(elapsed, diff)`：依 C++ 的順序推進 sfx、行人、車輛、地上武器、靜態物件與投射物。
    /// 靜態物件用 `elapsed`，其餘用 `diff`。
    pub fn handle_tick(&mut self, elapsed: u32, diff: u32, env: &mut SimEnv<'_>) {
        let max_z = self.mmax_z;
        self.sfx_objects.retain_mut(|sfx| {
            sfx.animate(diff, max_z);
            !sfx.sfx_life_over()
        });
        for i in 0..self.peds.len() {
            self.ped_animate(PedId(i as u16), diff, env);
        }
        for i in 0..self.vehicles.len() {
            self.vehicle_animate(VehicleId(i as u16), diff, env);
        }
        // 走訪中可能有武器被撿起而移出清單（C++ 的範圍 for 此時是未定義行為）；Rust 版以索引走訪
        let mut i = 0;
        while i < self.weapons_on_ground.len() {
            let wid = self.weapons_on_ground[i];
            self.weapon_animate(wid, diff, env);
            i += 1;
        }
        for i in 0..self.statics.len() {
            self.static_animate(StaticId(i as u16), elapsed, env);
        }
        let mut i = 0;
        while i < self.projectile_shots.len() {
            self.projectile_animate(i, diff, env);
            if self.projectile_shots[i].is_life_over() {
                self.projectile_shots.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// 對應 `checkObjectives`：檢查目前的任務目標，完成就換下一個，全部完成則任務成功，失敗則任務失敗。
    pub fn check_objectives(&mut self) {
        let idx = self.cur_objective as usize;
        if idx < self.objectives.len() {
            if self.objectives[idx].status == ObjectiveStatus::NotStarted {
                log::info!(target: "Mission", "Start objective : {}", self.cur_objective);
                self.objective_start(idx);
            }
            self.objective_evaluate(idx);
            if self.objectives[idx].is_terminated() {
                if self.objectives[idx].status == ObjectiveStatus::Failed {
                    self.end_with_status(MissionStatus::Failed);
                } else {
                    self.cur_objective += 1;
                    if self.cur_objective as usize >= self.objectives.len() {
                        self.end_with_status(MissionStatus::Completed);
                    }
                }
            }
        }
    }

    /// 對應 `updateStats`：統計死亡與被說服的非我方行人。
    fn update_stats(&mut self) {
        log::info!(target: "Mission", "calculate statistics for mission");
        for i in self.squad.size()..self.peds.len() {
            let p = &self.peds[i];
            if p.shootable.is_dead() {
                match p.ped_type() {
                    PedType::Agent => self.stats.incr_enemy_killed(),
                    PedType::Criminal => self.stats.incr_criminal_killed(),
                    PedType::Civilian => self.stats.incr_civil_killed(),
                    PedType::Guard => self.stats.incr_guard_killed(),
                    PedType::Police => self.stats.incr_police_killed(),
                }
            } else if p.is_persuaded() {
                if p.obj_group_def() == OG_DM_AGENT {
                    self.stats.incr_agent_captured();
                } else {
                    self.stats.incr_convinced();
                }
            }
        }
    }

    /// 對應 `objectiveMsg`：目前任務目標的訊息，沒有時為空字串。
    pub fn objective_msg(&self) -> String {
        match self.objectives.get(self.cur_objective as usize) {
            Some(o) => o.msg.clone(),
            None => String::new(),
        }
    }

    pub fn add_objective(&mut self, objective: ObjectiveDesc) {
        self.objectives.push(objective);
    }

    pub fn objectives(&self) -> &[ObjectiveDesc] {
        &self.objectives
    }

    pub fn cur_objective(&self) -> u16 {
        self.cur_objective
    }

    // ---- 地圖 ----

    pub fn get_map(&self) -> &Arc<Map> {
        &self.map
    }

    pub fn map_id(&self) -> u16 {
        self.i_map_id
    }

    pub fn map_width(&self) -> i32 {
        self.map.width()
    }

    pub fn map_height(&self) -> i32 {
        self.map.height()
    }

    pub fn min_x(&self) -> i32 {
        self.min_x
    }

    pub fn min_y(&self) -> i32 {
        self.min_y
    }

    pub fn max_x(&self) -> i32 {
        self.max_x
    }

    pub fn max_y(&self) -> i32 {
        self.max_y
    }

    pub fn get_minimap(&self) -> &MiniMap {
        &self.minimap
    }

    pub fn get_squad(&self) -> &Squad {
        &self.squad
    }

    pub fn get_squad_mut(&mut self) -> &mut Squad {
        &mut self.squad
    }

    pub fn stats(&self) -> &MissionStats {
        &self.stats
    }

    pub fn stats_mut(&mut self) -> &mut MissionStats {
        &mut self.stats
    }

    // ---- 物件 ----

    pub fn num_peds(&self) -> usize {
        self.peds.len()
    }

    pub fn ped(&self, i: PedId) -> &PedInstance {
        &self.peds[i.index()]
    }

    pub fn ped_mut(&mut self, i: PedId) -> &mut PedInstance {
        &mut self.peds[i.index()]
    }

    pub fn peds(&self) -> &[PedInstance] {
        &self.peds
    }

    /// 對應 `addPed`。回傳新行人的編號。
    pub fn add_ped(&mut self, p: PedInstance) -> PedId {
        self.peds.push(p);
        PedId((self.peds.len() - 1) as u16)
    }

    pub fn num_vehicles(&self) -> usize {
        self.vehicles.len()
    }

    pub fn vehicle(&self, i: VehicleId) -> &Vehicle {
        &self.vehicles[i.index()]
    }

    pub fn vehicle_mut(&mut self, i: VehicleId) -> &mut Vehicle {
        &mut self.vehicles[i.index()]
    }

    pub fn vehicles(&self) -> &[Vehicle] {
        &self.vehicles
    }

    /// 對應 `addVehicle`。
    pub fn add_vehicle(&mut self, v: Vehicle) -> VehicleId {
        self.vehicles.push(v);
        VehicleId((self.vehicles.len() - 1) as u16)
    }

    pub fn num_statics(&self) -> usize {
        self.statics.len()
    }

    pub fn statics(&self) -> &[Static] {
        &self.statics
    }

    /// 對應 `addStatic`。
    pub fn add_static(&mut self, s: Static) -> StaticId {
        self.statics.push(s);
        StaticId((self.statics.len() - 1) as u16)
    }

    pub fn weapon(&self, i: WeaponId) -> &WeaponInstance {
        &self.weapons[i.index()]
    }

    pub fn weapon_mut(&mut self, i: WeaponId) -> &mut WeaponInstance {
        &mut self.weapons[i.index()]
    }

    /// 所有武器實例（地上與身上）。
    pub fn weapons(&self) -> &[WeaponInstance] {
        &self.weapons
    }

    /// 把武器實例放進 arena（尚未放到地上，也不屬於任何人）。C++ 沒有對應，`new WeaponInstance` 後由指標持有。
    pub fn add_weapon_instance(&mut self, w: WeaponInstance) -> WeaponId {
        self.weapons.push(w);
        WeaponId((self.weapons.len() - 1) as u16)
    }

    pub fn num_weapons_on_ground(&self) -> usize {
        self.weapons_on_ground.len()
    }

    pub fn weapon_on_ground(&self, i: usize) -> WeaponId {
        self.weapons_on_ground[i]
    }

    pub fn weapons_on_ground(&self) -> &[WeaponId] {
        &self.weapons_on_ground
    }

    /// 對應 `addWeaponToGround`：不重複加入，加入後播放地上的動畫。
    pub fn add_weapon_to_ground(&mut self, w: WeaponId, anim_mgr: &AnimationManager) {
        if self.weapons_on_ground.contains(&w) {
            return;
        }
        self.weapons_on_ground.push(w);
        self.weapons[w.index()].play_on_ground_animation(anim_mgr);
    }

    /// 對應 `removeWeaponOnGround`。C++ 在迴圈中 `erase` 後不調整索引，連續兩個相同的元素只會移除第一個；
    /// 清單不會有重複（`addWeaponToGround` 擋掉），結果相同。
    pub fn remove_weapon_on_ground(&mut self, w: WeaponId) {
        let mut i = 0;
        while i < self.weapons_on_ground.len() {
            if self.weapons_on_ground[i] == w {
                self.weapons_on_ground.remove(i);
            }
            i += 1;
        }
        self.weapons[w.index()].base.anim.reset_animation();
    }

    pub fn num_sfx_objects(&self) -> usize {
        self.sfx_objects.len()
    }

    pub fn sfx_objects(&self) -> &[SfxObject] {
        &self.sfx_objects
    }

    /// 對應 `addSfxObject`：可繪製的先播放主動畫。
    pub fn add_sfx_object(&mut self, mut so: SfxObject, anim_mgr: &AnimationManager) {
        if so.base.is_drawable() {
            so.play_main_animation(anim_mgr);
        }
        self.sfx_objects.push(so);
    }

    /// 對應 `addProjectileShot`。
    pub fn add_projectile_shot(&mut self, shot: ProjectileShot) {
        self.projectile_shots.push(shot);
    }

    pub fn projectile_shots(&self) -> &[ProjectileShot] {
        &self.projectile_shots
    }

    /// 對應 `addArmedPed`。
    pub fn add_armed_ped(&mut self, p: PedId) {
        self.armed_peds.push(p);
    }

    pub fn num_armed_peds(&self) -> usize {
        self.armed_peds.len()
    }

    pub fn armed_ped_at_index(&self, i: usize) -> PedId {
        self.armed_peds[i]
    }

    /// 對應 `removeArmedPed`。
    pub fn remove_armed_ped(&mut self, p: PedId) {
        self.armed_peds.retain(|x| *x != p);
    }

    /// 對應 `findObjectWithNatureAtPos`：從 `*search_index` 起找第一個在該格上的行人或車輛，
    /// 找到時把 `*search_index` 設為下一個索引。其他種類記錄錯誤並回傳 `None`。
    pub fn find_object_with_nature_at_pos(
        &self,
        tilex: i32,
        tiley: i32,
        tilez: i32,
        nature: ObjectNature,
        search_index: &mut usize,
    ) -> Option<ObjRef> {
        let position = TilePoint::new(tilex, tiley, tilez);
        match nature {
            ObjectNature::Ped => {
                for (i, p) in self.peds.iter().enumerate().skip(*search_index) {
                    if p.base.same_tile(&position) {
                        *search_index = i + 1;
                        return Some(ObjRef::Ped(PedId(i as u16)));
                    }
                }
                None
            }
            ObjectNature::Vehicle => {
                for (i, v) in self.vehicles.iter().enumerate().skip(*search_index) {
                    if v.base.same_tile(&position) {
                        *search_index = i + 1;
                        return Some(ObjRef::Vehicle(VehicleId(i as u16)));
                    }
                }
                None
            }
            _ => {
                log::error!(target: "Mission", "findObjectWithNatureAtPos: Undefined nature {}", nature as i32);
                None
            }
        }
    }

    // ---- 依 ObjRef 分派（C++ 以基底類別指標呼叫的部分） ----

    /// 物件的 `MapObject` 共用資料。
    pub fn base(&self, r: ObjRef) -> &MapObjectBase {
        match r {
            ObjRef::Ped(i) => &self.peds[i.index()].base,
            ObjRef::Vehicle(i) => &self.vehicles[i.index()].base,
            ObjRef::Static(i) => &self.statics[i.index()].base,
            ObjRef::Weapon(i) => &self.weapons[i.index()].base,
        }
    }

    pub fn base_mut(&mut self, r: ObjRef) -> &mut MapObjectBase {
        match r {
            ObjRef::Ped(i) => &mut self.peds[i.index()].base,
            ObjRef::Vehicle(i) => &mut self.vehicles[i.index()].base,
            ObjRef::Static(i) => &mut self.statics[i.index()].base,
            ObjRef::Weapon(i) => &mut self.weapons[i.index()].base,
        }
    }

    /// 物件的 `ShootableMapObject` 資料。四種物件都可被射擊。
    pub fn shootable(&self, r: ObjRef) -> Option<&ShootableData> {
        Some(match r {
            ObjRef::Ped(i) => &self.peds[i.index()].shootable,
            ObjRef::Vehicle(i) => &self.vehicles[i.index()].shootable,
            ObjRef::Static(i) => &self.statics[i.index()].shootable,
            ObjRef::Weapon(i) => &self.weapons[i.index()].shootable,
        })
    }

    pub fn shootable_mut(&mut self, r: ObjRef) -> Option<&mut ShootableData> {
        Some(match r {
            ObjRef::Ped(i) => &mut self.peds[i.index()].shootable,
            ObjRef::Vehicle(i) => &mut self.vehicles[i.index()].shootable,
            ObjRef::Static(i) => &mut self.statics[i.index()].shootable,
            ObjRef::Weapon(i) => &mut self.weapons[i.index()].shootable,
        })
    }

    // ---- 地表判斷（mission.cpp 的 isStairs 為止） ----

    /// 對應 `sWalkable(thisTile, upperTile)`：本格是地面或樓梯，且上一格是空的或是 0x10。
    pub fn s_walkable(this_tile: u8, upper_tile: u8) -> bool {
        (Self::is_surface(this_tile) || Self::is_stairs(this_tile)) && (upper_tile == 0x00 || upper_tile == 0x10)
    }

    /// 對應 `isSurface`。
    pub fn is_surface(this_tile: u8) -> bool {
        (0x05..=0x09).contains(&this_tile)
            || this_tile == 0x0B
            || (0x0D..=0x0F).contains(&this_tile)
            || (this_tile == 0x11 || this_tile == 0x12)
    }

    /// 對應 `isStairs`。
    pub fn is_stairs(this_tile: u8) -> bool {
        this_tile > 0x00 && this_tile < 0x05
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_precision_and_init() {
        let mut s = MissionStats::default();
        assert_eq!(s.precision(), 0);
        s.incr_shots(8);
        s.incr_hits(3);
        assert_eq!(s.precision(), 37);
        s.incr_enemy_killed();
        s.init(4);
        assert_eq!(s, MissionStats { nb_agents: 4, ..MissionStats::default() });
    }

    #[test]
    fn surface_classification() {
        let walkable: Vec<u8> = (0u8..0x14).filter(|&t| Mission::s_walkable(t, 0)).collect();
        assert_eq!(walkable, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 0x0B, 0x0D, 0x0E, 0x0F, 0x11, 0x12]);
        assert!(Mission::s_walkable(5, 0x10));
        assert!(!Mission::s_walkable(5, 0x05));
        assert!(!Mission::is_surface(0x0C) && !Mission::is_stairs(0));
    }

    #[test]
    fn top_two_weapons_of_empty_list() {
        assert_eq!(Mission::find_top_two_weapons(&[]), (-1, -1));
    }

    use crate::model::objective_desc::ObjectiveKind;
    use crate::model::ped::{OG_DM_AGENT, PedInstance, PedType};
    use crate::model::sfx_object::{SfxObject, SfxType};
    use crate::model::test_support::{test_ctx_en, tiny_anim_mgr, tiny_mission, weapon};

    #[test]
    fn handle_tick_without_peds_removes_finished_sfx() {
        let ctx = test_ctx_en();
        let anim = tiny_anim_mgr(2048);
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        assert_eq!((m.mmax_x, m.mmax_y, m.mmax_z, m.mmax_m_xy), (4, 3, 3, 12));
        let w = WeaponInstance::create_instance(&weapon(&ctx, WeaponType::Pistol), -1, &mut counters);
        let wid = m.add_weapon_instance(w);
        m.add_weapon_to_ground(wid, &anim);
        m.add_weapon_to_ground(wid, &anim);
        assert_eq!(m.weapons_on_ground(), &[wid]);
        let mut sfx = SfxObject::new(SfxType::SelArrow, false, 0, &mut counters);
        sfx.force_end_of_life();
        m.add_sfx_object(sfx, &anim);
        m.add_sfx_object(SfxObject::new(SfxType::AgentFirst, false, 0, &mut counters), &anim);
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        m.handle_tick(30, 30, &mut env);
        assert_eq!(m.num_sfx_objects(), 1);
        assert_eq!(m.sfx_objects()[0].sfx_type(), SfxType::AgentFirst);
        m.remove_weapon_on_ground(wid);
        assert_eq!(m.num_weapons_on_ground(), 0);
    }

    #[test]
    fn objectives_complete_in_order_then_mission_ends() {
        let ctx = test_ctx_en();
        let mut m = tiny_mission();
        // 小隊全滅時任務目標失敗，所以放一位活著的幹員
        let mut agent = PedInstance::new(0, PedType::Agent, true, 256);
        agent.shootable.set_health(16);
        let a = m.add_ped(agent);
        m.get_squad_mut().set_member(0, Some(a));
        m.add_objective(ObjectiveDesc::new_eliminate(&ctx, OG_DM_AGENT));
        m.add_objective(ObjectiveDesc::new_eliminate(&ctx, OG_DM_AGENT));
        assert!(matches!(m.objectives()[0].kind, ObjectiveKind::Eliminate { .. }));
        assert_eq!(m.objective_msg(), m.objectives()[0].msg);
        m.check_objectives();
        assert_eq!(m.cur_objective(), 1);
        assert!(m.is_running());
        m.check_objectives();
        assert!(m.completed());
        assert_eq!(m.events, vec![KernelEvent::MissionEnded { status: MissionStatus::Completed }]);
        assert_eq!(m.objective_msg(), "");
    }

    #[test]
    fn start_arms_enemy_agents_without_weapons() {
        let ctx = test_ctx_en();
        let mut wm = WeaponManager::new();
        wm.reset(&ctx);
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let mut enemy = PedInstance::new(9, PedType::Agent, false, 256);
        enemy.set_obj_group_def(OG_DM_AGENT);
        let e = m.add_ped(enemy);
        let civ = m.add_ped(PedInstance::new(10, PedType::Civilian, false, 128));
        m.start(&wm, &mut counters);
        let held: Vec<WeaponType> = m.ped(e).weapons().iter().map(|w| m.weapon(*w).get_class().get_type()).collect();
        let best = Mission::find_top_two_weapons(&wm.get_available_for_dmg_type(DamageType::Bullet.bits())).0;
        assert!(best >= 0);
        assert_eq!(held.len(), 1 + usize::from(wm.get_available(WeaponType::TimeBomb).is_some()));
        assert_eq!(m.weapon(m.ped(e).weapons()[0]).owner(), Some(e));
        assert_eq!(m.ped(civ).num_weapons(), 0);
        assert_eq!(m.stats().nb_agents(), 0);
    }
}
