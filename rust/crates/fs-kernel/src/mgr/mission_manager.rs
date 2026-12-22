// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/missionmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/missionmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 由 `gameNN.dat` 建立任務、由 `missNN.dat` 建立簡報。
//!
//! 與 C++ 的差異：
//!
//! - C++ 讀全域的 `g_Ctx`、`g_agentMgr`、`g_modMgr`、`g_weaponMgr`；Rust 版由 [`LoadEnv`] 傳入。`TileManager` 另外傳入。
//! - 載入失敗時 C++ 丟出 `LoadMissionException` 並刪除任務；Rust 版記錄錯誤並回傳 `None`。
//! - 任務的亂數由呼叫端給定（[`MissionManager::create_mission`] 的 `rng`），載入期間靜態物件已會用到 `rand()`。
//! - `DataIndex` 的陣列以任務資料中的值為索引，C++ 不檢查範圍（`pindx[offset_owner]`、`vindx[vin]`、`vindx[bindx]`
//!   在資料異常時越界讀取）；Rust 版越界視為「找不到」（0xFFFF）。
//! - `Cars::offset_of_driver` 在 C++ 是 `uint8`，`((o - 2) / 92 + 2) * 92 == o` 對 1 到 255 都不成立，所以
//!   `driverindx` 永遠不會設定，駕駛一律由 `addPassenger` 決定（第一個未被說服的乘客）。照搬。
//! - 簡報檔名照 C++：英法義德讀原版資料夾的 `missNN.dat` 系列，繁體中文讀 FreeSynd 資料夾的 `lang/chinese-tw/missNN.txt`。

use fs_engine::app_context::AppContext;
use fs_engine::common::Lang;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::tile_manager::TileManager;
use fs_utils::common::{read_le_int16, read_le_uint16, write_le_uint16};
use fs_utils::misc::rng::GameRng;

use crate::ia::actions::{ActionSource, MovementAction, WaitType};
use crate::mgr::agent_manager::AgentManager;
use crate::mgr::map_manager::MapManager;
use crate::mgr::mod_manager::ModManager;
use crate::mgr::ped_manager::PedManager;
use crate::mgr::weapon_manager::WeaponManager;
use crate::model::id_counters::IdCounters;
use crate::model::ids::{PedId, VehicleId, WeaponId};
use crate::model::level_data::{
    LevelDataAll, PEOPLE_LOC_IN_VEHICLE, PEOPLE_STATE_WALKING, SCENARIO_TYPE_ESCAPE, SCENARIO_TYPE_RESET,
    SCENARIO_TYPE_TRIGGER, SCENARIO_TYPE_USE_VEHICLE, Weapons, offsets,
};
use crate::model::mission::{Mission, SimEnv};
use crate::model::mission_briefing::MissionBriefing;
use crate::model::objective_desc::ObjectiveDesc;
use crate::model::ped::{OG_DM_AGENT, OG_DM_POLICE, PLAYER_GROUP_ID};
use crate::model::position::{TilePoint, WorldPoint};
use crate::model::sfx_object::{SfxObject, SfxType};
use crate::model::statics::Static;
use crate::model::vehicle::{VEHICLE_TYPE_TRAIN_BODY, VEHICLE_TYPE_TRAIN_HEAD, Vehicle, VehicleKind};
use crate::model::weapon::{WeaponInstance, WeaponType};

/// `kScenarioOffset`：劇本區段在 `gameNN.dat` 中的偏移。
pub const SCENARIO_OFFSET: usize = 97128;

const NO_INDEX: u16 = 0xFFFF;

/// 載入任務時需要、但不屬於任務的資源（C++ 的全域物件）。
pub struct LoadEnv<'a> {
    pub ctx: &'a AppContext,
    pub anim_mgr: &'a AnimationManager,
    pub weapon_mgr: &'a WeaponManager,
    pub mod_mgr: &'a ModManager,
    /// 我方幹員的武器會從這裡移出。
    pub agent_mgr: &'a mut AgentManager,
    /// `WeaponInstance` 與 `SFXObject` 的 id 計數器。
    pub counters: &'a mut IdCounters,
}

/// 對應 C++ `MissionManager::DataIndex`：任務資料中的索引到 arena 編號的對照。
struct DataIndex {
    vindx: [u16; 64],
    pindx: [u16; 256],
    driverindx: [u16; 256],
    weapons: [Option<WeaponId>; 512],
}

impl DataIndex {
    fn new() -> DataIndex {
        DataIndex { vindx: [NO_INDEX; 64], pindx: [NO_INDEX; 256], driverindx: [NO_INDEX; 256], weapons: [None; 512] }
    }

    /// `pindx[i]`，越界時視為找不到。
    fn pindx(&self, i: usize) -> u16 {
        self.pindx.get(i).copied().unwrap_or(NO_INDEX)
    }

    /// `vindx[i]`，越界時視為找不到。
    fn vindx(&self, i: usize) -> u16 {
        self.vindx.get(i).copied().unwrap_or(NO_INDEX)
    }
}

/// 對應 C++ `MissionManager`。
#[derive(Debug, Default)]
pub struct MissionManager {
    map_manager: MapManager,
    pub(crate) mission: Option<Mission>,
}

impl MissionManager {
    pub fn new() -> MissionManager {
        MissionManager::default()
    }

    pub fn map_manager(&self) -> &MapManager {
        &self.map_manager
    }

    pub fn map_manager_mut(&mut self) -> &mut MapManager {
        &mut self.map_manager
    }

    /// 對應 `mission()`。
    pub fn mission(&self) -> Option<&Mission> {
        self.mission.as_ref()
    }

    pub fn mission_mut(&mut self) -> Option<&mut Mission> {
        self.mission.as_mut()
    }

    /// 對應 `destroyMission()`。
    pub fn destroy_mission(&mut self) {
        self.mission = None;
    }

    /// 對應 `loadBriefing(n)`：讀目前語言的簡報，並以任務的地圖建立小地圖。
    ///
    /// 中日文讀 [`Lang::briefing_dir`] 下的 `missNN.txt`（UTF-8）。沒有這個檔時：
    ///
    /// - 繁體中文：由原版 DAT 加內嵌的公開譯文表產生（Rust 自有，見 `briefing_public`）。
    /// - 日文、簡體中文（Rust 自有語言）：沒有內嵌譯文，顯示原版英文簡報 `missNN.dat`。
    pub fn load_briefing(&mut self, n: i32, tile_manager: &TileManager, ctx: &AppContext) -> Option<MissionBriefing> {
        let paths = &ctx.paths;
        let lang = ctx.curr_language();
        let english = format!("miss{n:02}.dat");
        let localized = lang
            .briefing_dir()
            .and_then(|dir| std::fs::read(paths.get_freesynd_data_full_path(&format!("{dir}/miss{n:02}.txt"))).ok())
            .filter(|d| !d.is_empty());
        let (data, use_utf8_path) = match (lang, localized) {
            (_, Some(d)) => (d, true),
            (Lang::ChineseTc, None) => {
                let raw = paths.load_original_file(&english).ok()?;
                (crate::model::briefing_public::build_zh_briefing(u32::try_from(n).ok()?, &raw)?.into_bytes(), true)
            }
            (Lang::Japanese | Lang::ChineseSc | Lang::English, None) => {
                (paths.load_original_file(&english).ok()?, false)
            }
            (Lang::French, None) => (paths.load_original_file(&format!("miss1{n:02}.dat")).ok()?, false),
            (Lang::Italian, None) => (paths.load_original_file(&format!("miss2{n:02}.dat")).ok()?, false),
            (Lang::German, None) => (paths.load_original_file(&format!("miss3{n:02}.dat")).ok()?, false),
        };
        let mut mb = MissionBriefing::new();
        let ok = if use_utf8_path { mb.load_briefing_utf8(data) } else { mb.load_briefing(data) };
        if !ok {
            return None;
        }
        let level_data = Self::load_level_data(n, ctx)?;
        let map_id = read_le_uint16(&level_data.mapinfos.map);
        let map = self.map_manager.load_map(map_id, tile_manager, paths)?;
        mb.init_minimap(&map, &level_data);
        Some(mb)
    }

    /// 對應 `loadMission(missionId, paletteId)`：讀資料、建立任務、建立地表並換調色盤。成功時任務存在本物件中。
    ///
    /// 只建立任務、不建地表請用 [`Self::create_mission`]。
    pub fn load_mission(
        &mut self,
        mission_id: i32,
        palette_id: i32,
        tile_manager: &mut TileManager,
        rng: GameRng,
        env: &mut LoadEnv<'_>,
    ) -> Option<&mut Mission> {
        if let Some(level_data) = Self::load_level_data(mission_id, env.ctx)
            && let Some(mut m) = self.create_mission(&level_data, tile_manager, rng, env)
            && m.set_surfaces()
            && self.map_manager.load_palette(palette_id, tile_manager, &env.ctx.paths)
        {
            self.mission = Some(m);
            return self.mission.as_mut();
        }
        self.destroy_mission();
        None
    }

    /// 對應 `load_level_data(n, level_data)`：讀 `gameNN.dat`，套用 [`Self::hack_missions`] 後解析。
    pub fn load_level_data(n: i32, ctx: &AppContext) -> Option<LevelDataAll> {
        let filename = format!("game{n:02}.dat");
        let mut data = ctx.paths.load_original_file(&filename).ok()?;
        if data.len() < offsets::TOTAL {
            // C++ 以 memcpy 直接讀，檔案過短時越界；Rust 版補 0
            data.resize(offsets::TOTAL, 0);
        }
        Self::hack_missions(n, &mut data);
        Some(LevelDataAll::parse(&data))
    }

    /// 對應 `hackMissions`：修正第 10、22、40 關的劇本資料。
    pub fn hack_missions(mission_id: i32, data: &mut [u8]) {
        let scen = |i: usize| SCENARIO_OFFSET + 8 * i;
        match mission_id {
            10 => {
                // 第 8 個劇本的目的地
                let s = scen(8);
                data[s + 4] = 74;
                data[s + 5] = 120;
                data[s + 6] = 2;
            }
            22 => {
                let s = scen(7);
                data[s + 5] = 120;
                data[s + 6] = 3;
            }
            40 => {
                let s = scen(86);
                data[s + 4] = (data[s + 4] & 0xFE) | 1;
                data[s + 5] &= 0xFE;
                write_le_uint16(&mut data[scen(87)..], 90 * 8);
                let mut s = scen(90);
                write_le_uint16(&mut data[s..], 91 * 8);
                s += 4;
                data[s] = (72 << 1) | 1;
                data[s + 1] = (32 << 1) | 1;
                data[s + 3] = 1;
                s += 4;
                write_le_uint16(&mut data[s..], 92 * 8);
                s += 4;
                data[s] = (62 << 1) | 1;
                data[s + 1] = (57 << 1) | 1;
                data[s + 3] = 1;
                s += 4;
                write_le_uint16(&mut data[s..], 88 * 8);
                s += 4;
                data[s] = (42 << 1) | 1;
                data[s + 1] = 59 << 1;
                data[s + 3] = 1;
            }
            _ => {}
        }
    }

    /// 對應 `create_mission(level_data)`：依序建立車輛、行人、靜態物件、武器、任務目標與 8 個 sfx 物件。
    /// 不建立地表。
    pub fn create_mission(
        &mut self,
        level_data: &LevelDataAll,
        tile_manager: &TileManager,
        rng: GameRng,
        env: &mut LoadEnv<'_>,
    ) -> Option<Mission> {
        let map = self.map_manager.load_map(read_le_uint16(&level_data.mapinfos.map), tile_manager, &env.ctx.paths)?;
        let mut mission = Mission::new(&level_data.mapinfos, map, rng);
        mission.set_smart_ai(env.ctx.is_smart_ai());
        let mut di = DataIndex::new();

        let r: Result<(), &'static str> = (|| {
            Self::create_vehicles(level_data, &mut di, &mut mission, env);
            Self::create_peds(level_data, &mut di, &mut mission, env)?;
            for (i, sref) in level_data.statics.iter().enumerate() {
                if sref.desc == 0 {
                    continue;
                }
                if let Some(s) = Static::load_instance(sref, i as u16, env.anim_mgr, &mut mission.rng) {
                    mission.add_static(s);
                }
            }
            Self::create_weapons(level_data, &mut di, &mut mission, env);
            Self::create_objectives(level_data, &di, &mut mission, env.ctx);
            Ok(())
        })();
        if let Err(msg) = r {
            log::error!(target: "MissionManager", "Failed to load mission {msg}");
            return None;
        }

        for t in [SfxType::SelArrow, SfxType::SelArrow, SfxType::SelArrow, SfxType::SelArrow] {
            let so = SfxObject::new(t, false, 0, env.counters);
            mission.add_sfx_object(so, env.anim_mgr);
        }
        for t in [SfxType::AgentFirst, SfxType::AgentSecond, SfxType::AgentThird, SfxType::AgentFourth] {
            let so = SfxObject::new(t, true, 0, env.counters);
            mission.add_sfx_object(so, env.anim_mgr);
        }
        Some(mission)
    }

    /// 對應 `createWeapons`：裝備在行人身上的（`desc == 5`）交給持有者，其餘放在地上。
    /// 持有者不存在或是我方幹員時丟棄（id 計數器已經前進，同 C++）。
    fn create_weapons(level_data: &LevelDataAll, di: &mut DataIndex, mission: &mut Mission, env: &mut LoadEnv<'_>) {
        for (i, wref) in level_data.weapons.iter().enumerate() {
            if wref.desc == 0 {
                continue;
            }
            let Some(mut w) = Self::create_weapon_instance(wref, env) else { continue };
            if wref.desc == 0x05 {
                let mut offset_owner = read_le_uint16(&wref.offset_owner);
                if offset_owner != 0 {
                    // uint16_t = (int)(offset_owner - 2) / 92
                    offset_owner = ((offset_owner as i32 - 2) / 92) as u16;
                    let pi = di.pindx(offset_owner as usize);
                    if offset_owner > 7 && pi != NO_INDEX {
                        let pid = PedId(pi);
                        w.set_owner(Some(pid));
                        let wid = mission.add_weapon_instance(w);
                        mission.ped_add_weapon(pid, wid);
                        di.weapons[i] = Some(wid);
                    }
                }
            } else {
                w.set_drawable(true);
                let wid = mission.add_weapon_instance(w);
                di.weapons[i] = Some(wid);
                mission.add_weapon_to_ground(wid, env.anim_mgr);
            }
        }
    }

    /// 對應 `create_weapon_instance`：未知的子類型記錄錯誤並回傳 `None`（不消耗 id）。
    fn create_weapon_instance(gamdata: &Weapons, env: &mut LoadEnv<'_>) -> Option<WeaponInstance> {
        let w_type = match gamdata.sub_type {
            0x01 => WeaponType::Persuadatron,
            0x02 => WeaponType::Pistol,
            0x03 => WeaponType::GaussGun,
            0x04 => WeaponType::Shotgun,
            0x05 => WeaponType::Uzi,
            0x06 => WeaponType::Minigun,
            0x07 => WeaponType::Laser,
            0x08 => WeaponType::Flamer,
            0x09 => WeaponType::LongRange,
            0x0A => WeaponType::Scanner,
            0x0B => WeaponType::MediKit,
            0x0C => WeaponType::TimeBomb,
            0x0D => WeaponType::AccessCard,
            0x11 => WeaponType::EnergyShield,
            _ => {
                log::error!(target: "Mission", "create_weapon_instance: unknown weapon type : {}", gamdata.sub_type);
                return None;
            }
        };
        let class = env.weapon_mgr.get_weapon(w_type)?;
        let mut w = WeaponInstance::create_instance(class, -1, env.counters);
        w.base.set_position(
            gamdata.mapposx[1] as i32,
            gamdata.mapposy[1] as i32,
            (read_le_uint16(&gamdata.mapposz) >> 7) as i32,
            gamdata.mapposx[0] as i32,
            gamdata.mapposy[0] as i32,
            (gamdata.mapposz[0] & 0x7F) as i32,
        );
        Some(w)
    }

    /// 對應 `createVehicles`。第一個火車頭為主，之後的車頭與車廂依序接在它後面。
    fn create_vehicles(level_data: &LevelDataAll, di: &mut DataIndex, mission: &mut Mission, env: &mut LoadEnv<'_>) {
        let mut train_head: Option<VehicleId> = None;
        for (i, car) in level_data.cars.iter().enumerate() {
            if car.type_ == 0x0 {
                continue;
            }
            let v = Self::create_vehicle_instance(car, i as u16, env.anim_mgr);
            let vtype = v.get_type();
            let num = mission.num_vehicles() as u16;
            di.vindx[i] = num;
            let vid = mission.add_vehicle(v);
            let o = car.offset_of_driver as i32;
            if o != 0 && ((o - 2) / 92 + 2) * 92 == o {
                di.driverindx[((o - 2) / 92) as usize] = di.vindx[i];
            }
            if vtype == VEHICLE_TYPE_TRAIN_HEAD {
                match train_head {
                    None => train_head = Some(vid),
                    Some(h) => mission.train_append_body(h, vid),
                }
            } else if vtype == VEHICLE_TYPE_TRAIN_BODY {
                match train_head {
                    Some(h) => mission.train_append_body(h, vid),
                    // C++ 解參考空指標
                    None => log::error!(target: "MissionManager", "train body {i} has no train head"),
                }
            }
        }
    }

    /// 對應 `createVehicleInstance`。
    fn create_vehicle_instance(
        gamdata: &crate::model::level_data::Cars,
        id: u16,
        anim_mgr: &AnimationManager,
    ) -> Vehicle {
        let hp = read_le_int16(&gamdata.health) as i32;
        let dir = (gamdata.orientation >> 5) as i32;
        let mut cur_anim = (read_le_uint16(&gamdata.index_current_anim) as i32 - dir) as u16;
        let mut play_burn_animation = false;
        let mut v = if gamdata.sub_type == VEHICLE_TYPE_TRAIN_HEAD {
            Vehicle::new_train_head(id, VEHICLE_TYPE_TRAIN_HEAD, hp, gamdata.orientation == 192, 1024)
        } else if gamdata.sub_type == VEHICLE_TYPE_TRAIN_BODY {
            Vehicle::new_train_body(id, VEHICLE_TYPE_TRAIN_BODY, hp, gamdata.orientation == 192, 0)
        } else {
            let mut v = Vehicle::new_generic_car(id, gamdata.sub_type, 1024);
            v.shootable.set_health(hp);
            v.shootable.set_start_health(hp, false);
            match gamdata.sub_type {
                0x04 => {
                    cur_anim = (cur_anim as i32 - 12 + (dir >> 1)) as u16;
                    play_burn_animation = true;
                    v.shootable.set_start_health(0, false);
                    v.shootable.set_health(-1);
                }
                0x01 | 0x0D | 0x11 | 0x1C | 0x24 | 0x28 => {}
                t => log::error!(target: "Mission", "createVehicleInstance: Unknown Car subtype : {t}"),
            }
            v
        };
        let z = (read_le_uint16(&gamdata.mapposz) >> 7) as i32;
        v.base.set_size(256, 256, 192);
        let oz = (gamdata.mapposz[0] & 0x7F) as i32;
        v.base.set_position(
            gamdata.mapposx[1] as i32,
            gamdata.mapposy[1] as i32,
            z,
            gamdata.mapposx[0] as i32,
            gamdata.mapposy[0] as i32,
            oz,
        );
        v.base.set_direction(gamdata.orientation as i32);
        v.set_animations(cur_anim);
        let a = if play_burn_animation { v.burnt_animation() } else { v.regular_animation() };
        v.base.play(anim_mgr, a);
        v
    }

    /// 對應 `createPeds`：建立行人，放進車輛，我方幹員加入小隊，其他行人建立劇本動作。
    fn create_peds(
        level_data: &LevelDataAll,
        di: &mut DataIndex,
        mission: &mut Mission,
        env: &mut LoadEnv<'_>,
    ) -> Result<(), &'static str> {
        let peds = PedManager::new();
        for (i, pedref) in level_data.people.iter().enumerate() {
            let next_id = PedId(mission.num_peds() as u16);
            let Some(p) = peds.load_instance(pedref, i as u16, PLAYER_GROUP_ID, next_id, &mut mission.weapons, env)
            else {
                continue;
            };
            di.pindx[i] = mission.num_peds() as u16;
            let pid = mission.add_ped(p);
            if pedref.location == PEOPLE_LOC_IN_VEHICLE {
                let mut vid = NO_INDEX;
                let mut set_driver = false;
                if di.driverindx[i] != NO_INDEX {
                    vid = di.driverindx[i];
                    set_driver = true;
                } else {
                    let mut vin = read_le_uint16(&pedref.offset_of_vehicle);
                    if vin != 0 {
                        // uint16_t = (int)(vin - 0x5C02) / 42
                        vin = ((vin as i32 - 0x5C02) / 42) as u16;
                        vid = di.vindx(vin as usize);
                    }
                }
                if vid == NO_INDEX {
                    return Err("Vehicle not found");
                }
                let vid = VehicleId(vid);
                mission.vehicle_add_passenger(vid, pid);
                if set_driver {
                    if matches!(mission.vehicle(vid).kind(), VehicleKind::GenericCar { .. }) {
                        mission.car_set_driver(vid, pid, true);
                    } else {
                        // C++ 的 dynamic_cast 得到空指標後解參考
                        log::error!(target: "MissionManager", "ped {i} set as driver of a train");
                    }
                }
            }
            if mission.ped(pid).is_our_agent() {
                mission.get_squad_mut().set_member(i, Some(pid));
            } else {
                Self::create_scripted_actions_for_ped(mission, di, level_data, pid, env)?;
            }
        }
        Ok(())
    }

    /// 對應 `createScriptedActionsForPed`：把劇本鏈轉成預設動作。
    fn create_scripted_actions_for_ped(
        mission: &mut Mission,
        di: &DataIndex,
        level_data: &LevelDataAll,
        pid: PedId,
        env: &mut LoadEnv<'_>,
    ) -> Result<(), &'static str> {
        let people_data = &level_data.people[mission.ped(pid).id() as usize];
        let offset_start = read_le_uint16(&people_data.offset_scenario_start);
        let mut offset_nxt = offset_start;
        let mut v = mission.ped(pid).in_vehicle();
        let is_in_vehicle = v.is_some();

        while offset_nxt != 0 {
            let Some(sc) = level_data.scenarios.get((offset_nxt / 8) as usize) else {
                // C++ 越界讀取
                return Err("Bad scenario offset");
            };
            offset_nxt = read_le_uint16(&sc.next);
            if offset_nxt == offset_start {
                return Err("Bad scenario offset");
            }
            if sc.tilex != 0 && sc.tiley != 0 {
                let loc_t = TilePoint::with_offset(
                    (sc.tilex >> 1) as i32,
                    (sc.tiley >> 1) as i32,
                    sc.tilez as i32,
                    ((sc.tilex & 0x01) as i32) << 7,
                    ((sc.tiley & 0x01) as i32) << 7,
                    0,
                );
                let loc_w = WorldPoint::from_tile_point(&loc_t);
                if sc.type_ == SCENARIO_TYPE_TRIGGER {
                    Self::add_default(mission, pid, MovementAction::trigger(6 * 256, loc_w));
                }
                match v {
                    Some(vid) => {
                        let a = if mission.vehicle(vid).is_car() {
                            MovementAction::drive_vehicle(vid, loc_t)
                        } else {
                            // C++ 以 dynamic_cast<TrainHead *> 轉型，車廂會得到空指標
                            MovementAction::drive_train(vid, loc_t)
                        };
                        Self::add_default(mission, pid, a);
                    }
                    None => Self::add_default(mission, pid, MovementAction::walk(loc_t)),
                }
                if is_in_vehicle && offset_nxt == 0 {
                    Self::add_default(mission, pid, MovementAction::reset_scripted(ActionSource::Default));
                }
            } else if sc.type_ == SCENARIO_TYPE_USE_VEHICLE {
                if !is_in_vehicle {
                    let mut bindx = read_le_uint16(&sc.offset_object);
                    debug_assert!((0x5C02..0x6682).contains(&bindx));
                    bindx = bindx.wrapping_sub(0x5C02);
                    bindx /= 42;
                    let vi = di.vindx(bindx as usize);
                    if vi != NO_INDEX {
                        let vid = VehicleId(vi);
                        v = Some(vid);
                        let a = mission.ped_create_action_enter_vehicle(pid, vid);
                        mission.ped_add_to_default_actions(pid, a);
                    }
                } else if let Some(vid) = v
                    && mission.vehicle(vid).is_car()
                {
                    let pos = *mission.vehicle(vid).base.position();
                    Self::add_default(mission, pid, MovementAction::drive_vehicle(vid, pos));
                }
            } else if sc.type_ == SCENARIO_TYPE_ESCAPE {
                Self::add_default(mission, pid, MovementAction::escape());
            } else if sc.type_ == SCENARIO_TYPE_RESET {
                Self::add_default(mission, pid, MovementAction::reset_scripted(ActionSource::Default));
            } else if sc.type_ == 10 {
                Self::add_default(mission, pid, MovementAction::wait(WaitType::Time, 7000));
                if offset_nxt == 0 {
                    Self::add_default(mission, pid, MovementAction::reset_scripted(ActionSource::Default));
                }
            } else {
                log::debug!(target: "MissionManager", "createScriptedActionsForPed: unknown scenario type {}", sc.type_);
            }
        }

        let mut script_action = mission.ped(pid).default_action();
        if script_action.is_none() && people_data.state == PEOPLE_STATE_WALKING {
            let a = mission.ped_mut(pid).actions_mut().alloc(MovementAction::walk_to_direction());
            mission.ped_add_to_default_actions(pid, a);
            script_action = Some(a);
        }
        let mut sim = SimEnv { anim_mgr: env.anim_mgr, counters: env.counters };
        mission.ped_add_movement_action(pid, script_action, false, &mut sim);
        Ok(())
    }

    /// `pPed->addToDefaultActions(new XxxAction(...))`。
    fn add_default(mission: &mut Mission, pid: PedId, a: MovementAction) {
        let id = mission.ped_mut(pid).actions_mut().alloc(a);
        mission.ped_add_to_default_actions(pid, id);
    }

    /// 對應 `createObjectives`：最多 6 個任務目標，遇到無法建立的就停止。
    fn create_objectives(level_data: &LevelDataAll, di: &DataIndex, mission: &mut Mission, ctx: &AppContext) {
        let mut peds_evacuate: Vec<PedId> = Vec::new();
        for obj in &level_data.objectives {
            let bindx = read_le_uint16(&obj.offset) as u32;
            let otype = read_le_uint16(&obj.type_);
            // 0x01 到 0x03：行人的偏移
            let ped_target = |bindx: u32| -> Option<PedId> {
                if bindx > 0 && bindx < 0x5C02 {
                    let cindx = bindx.wrapping_sub(2) / 92;
                    if cindx.wrapping_mul(92).wrapping_add(2) == bindx && di.pindx(cindx as usize) != NO_INDEX {
                        return Some(PedId(di.pindx(cindx as usize)));
                    }
                    log::warn!(target: "Mission", "0x{otype:02X} incorrect offset");
                } else {
                    log::warn!(target: "Mission", "0x{otype:02X} type not matched");
                }
                None
            };
            // 0x0E、0x0F：車輛的偏移
            let vehicle_target = |bindx: u32| -> Option<VehicleId> {
                if (0x5C02..0x6682).contains(&bindx) {
                    let b = bindx - 0x5C02;
                    let cindx = b / 42;
                    if cindx * 42 == b && di.vindx(cindx as usize) != NO_INDEX {
                        return Some(VehicleId(di.vindx(cindx as usize)));
                    }
                    log::warn!(target: "Mission", "0x{otype:02X} incorrect offset");
                } else {
                    log::warn!(target: "Mission", "0x{otype:02X} type not matched");
                }
                None
            };
            let objd: Option<ObjectiveDesc> = match otype {
                0x01 => ped_target(bindx).map(|p| {
                    let o = ObjectiveDesc::new_persuade(ctx, p);
                    mission.ped_mut(p).set_panic_immuned();
                    peds_evacuate.push(p);
                    o
                }),
                0x02 => ped_target(bindx).map(|p| {
                    mission.ped_mut(p).set_panic_immuned();
                    ObjectiveDesc::new_assassinate(ctx, p)
                }),
                0x03 => ped_target(bindx).map(|p| {
                    mission.ped_mut(p).set_panic_immuned();
                    ObjectiveDesc::new_protect(ctx, p)
                }),
                0x05 => {
                    if (0x9562..0xDD62).contains(&bindx) {
                        let b = bindx - 0x9562;
                        let cindx = b / 36;
                        match di.weapons[cindx as usize] {
                            Some(w) if cindx * 36 == b => Some(ObjectiveDesc::new_take_weapon(ctx, w)),
                            _ => {
                                log::error!(target: "Mission", "Error creating Take Weapon objective(0x05) : incorrect offset {cindx}");
                                None
                            }
                        }
                    } else {
                        log::error!(target: "Mission", "Error creating Take Weapon objective(0x05) : type not matched {bindx:X}");
                        None
                    }
                }
                0x0A => Some(ObjectiveDesc::new_eliminate(ctx, OG_DM_POLICE)),
                0x0B => Some(ObjectiveDesc::new_eliminate(ctx, OG_DM_AGENT)),
                0x0E => vehicle_target(bindx).map(|v| ObjectiveDesc::new_destroy_vehicle(ctx, v)),
                0x0F => vehicle_target(bindx).map(|v| ObjectiveDesc::new_use_vehicle(ctx, v)),
                0x10 => Some(ObjectiveDesc::new_evacuate(
                    ctx,
                    read_le_int16(&obj.mapposx) as i32,
                    read_le_int16(&obj.mapposy) as i32,
                    read_le_int16(&obj.mapposz) as i32,
                    &peds_evacuate,
                )),
                // 0x00 與未知的類型
                _ => None,
            };
            match objd {
                Some(o) => mission.add_objective(o),
                None => break,
            }
        }
    }
}
