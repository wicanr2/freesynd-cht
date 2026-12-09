// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/ped.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 行人。本檔有 `PedInstance` 的完整欄位、建構、狀態機、動畫與簡單查詢，以及 `ped.cpp` 中只讀寫資料的部分
//! （群組定義、敵友判斷、速度修正、上下車）。`ped.cpp` 的行為邏輯由 kernel-sim 第二段移植：
//!
//! - 已有空殼（`unimplemented!`）、其他已移植程式會呼叫的：`doUpdateState`、`handleHit`、`Behaviour::handleBehaviourEvent`。
//! - 還沒有空殼的：`takeDamage`、`handleDeath`、`commitSuicide`、`handleSelectedWeaponHasNoAmmo`、`stopUsingWeapon`、
//!   `stopShooting`、`updateShootingTarget`、`adjustAimedPtWithRangeAndAccuracy`、`getAccuracy`（C++ 沒有呼叫者）、
//!   `dropWeapon`、`dropAllWeapons`、`wePickupWeapon`、`verifyHostilesFound`、`showPath`、說服一組（`getRequiredPointsToPersuade`、
//!   `canPersuade`、`handlePersuadedBy`、`addPersuaded`、`rmvPersuaded`、`updatePersuadedRelations`、`informPersuadedToEnterVehicle`、
//!   `dropPersuadedFromCar`）。
//!
//! C++ 的 `PedInstance` 繼承 `ShootableMovableMapObject`、`WeaponHolder`、`ModOwner`，Rust 版以欄位組合：
//! `base`、`shootable`、`movable`、`weapons`／`selected_weapon`（[`WeaponId`]）、`mods`。
//! 武器選取寫在 `ped_weapons.rs` 的 `impl Mission`。
//!
//! 與 C++ 的差異：
//!
//! - 以指標為鍵的 `hostiles_found_`、`friends_found_`、`friends_not_seen_`、`persuadedSet_` 改用 [`ObjRef`]／[`PedId`] 為鍵的
//!   `BTreeMap`／`BTreeSet`。C++ 的走訪順序是記憶體位址順序，每次執行都可能不同；Rust 版固定為種類加 arena 索引的順序。
//! - 動作鏈的節點放在每個行人自己的 [`ActionArena`]，`current_action`、`default_action`、`alt_action` 是節點編號。
//! - `Mmuu32_t::rm` 在走到 `end()` 時會先解參考再比較（未定義行為）；Rust 版走到尾端就停止。
//! - `Mmuu32_t::isIn_All` 在以 `equal_range` 找到相符值後沒有跳出迴圈，C++ 會無窮迴圈；Rust 版直接回傳 `true`。
//!   C++ 沒有任何呼叫路徑會走到這個函式（`isInEmulatedGroupDef(mm, false)` 沒有呼叫者）。

use std::collections::{BTreeMap, BTreeSet};

use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::animation_player::AnimationMode;
use fs_engine::gfx::canvas::Canvas;

use crate::ia::actions::{ActionArena, ActionId, ActionSource, ActionType, UseWeaponAction};
use crate::ia::behaviour::{Behaviour, BehaviourEventCtx, BehaviourEventType};

use super::cpp_cast::f32_to_i32;
use super::damage::DamageToInflict;
use super::ids::{ObjRef, ObjectNature, PedId, VehicleId, WeaponId};
use super::ipa_stim::{IPAStim, IPAType};
use super::map_object::{MapObject, MapObjectBase, MovableData, MovableMapObject, ShootableData, ShootableMapObject};
use super::mission::{Mission, SimEnv};
use super::mod_owner::ModOwner;
use super::game_mod::{ModType, ModVersion};
use super::weapon::{WeaponAnimIndex, WeaponInstance, WeaponType};

/// `kAgentMaxHealth`
pub const AGENT_MAX_HEALTH: i32 = 16;
/// `kDefaultShootReactionTime`
pub const DEFAULT_SHOOT_REACTION_TIME: i32 = 200;
/// `kPlayerGroupId`
pub const PLAYER_GROUP_ID: u32 = 1;
/// `kAgentMaxSpeedWithOverweight`
pub const AGENT_MAX_SPEED_WITH_OVERWEIGHT: i32 = 64;

// ---- pedActionStateMasks ----
pub const PA_SM_NONE: u32 = 0x0;
pub const PA_SM_STANDING: u32 = 0x0001;
pub const PA_SM_WALKING: u32 = 0x0002;
pub const PA_SM_HIT: u32 = 0x0004;
pub const PA_SM_FIRING: u32 = 0x0008;
pub const PA_SM_FOLLOWING: u32 = 0x0010;
pub const PA_SM_PICK_UP: u32 = 0x0020;
pub const PA_SM_PUT_DOWN: u32 = 0x0040;
pub const PA_SM_BURNING: u32 = 0x0080;
pub const PA_SM_DYING: u32 = 0x0100;
pub const PA_SM_IN_CAR: u32 = 0x0400;
pub const PA_SM_HIT_BY_PERSUADOTRON: u32 = 0x0800;
pub const PA_SM_DEAD: u32 = 0x1000;
pub const PA_SM_UNAVAILABLE: u32 = 0x2000;
pub const PA_SM_HIT_BY_LASER: u32 = 0x4000;
pub const PA_SM_WALKING_BURNING: u32 = 0x8000;
pub const PA_SM_CHECK_EXCLUDED: u32 = PA_SM_DEAD | PA_SM_UNAVAILABLE;
pub const PA_SM_ALL: u32 = 0xFFFF;

// ---- pedDescStateMasks ----
pub const PD_SM_UNDEFINED: u32 = 0x0;
pub const PD_SM_CONTROLLED: u32 = 0x0001;
pub const PD_SM_SHIELD_PROTECTED: u32 = 0x0010;
pub const PD_SM_ESCAPED: u32 = 0x0080;
pub const PD_SM_ALL: u32 = 0xFFFF;

// ---- objGroupDefMasks ----
pub const OG_DM_UNDEFINED: u32 = 0x0;
pub const OG_DM_PEDESTRIAN: u32 = 0x01;
pub const OG_DM_CIVILIAN: u32 = 0x01;
pub const OG_DM_AGENT: u32 = 0x02;
pub const OG_DM_POLICE: u32 = 0x04;
pub const OG_DM_GUARD: u32 = 0x08;
pub const OG_DM_CRIMINAL: u32 = 0x10;

/// 對應 C++ `PedInstance::PedType`，數值相同（也是 `objGroupDefMasks` 的值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum PedType {
    Civilian = 0x01,
    Agent = 0x02,
    Police = 0x04,
    Guard = 0x08,
    Criminal = 0x10,
}

/// `NUM_ANIMS`：每種姿勢依持有武器分 10 個動畫。
pub const NUM_ANIMS: usize = 10;

/// 對應 C++ `PedAnimations`：動畫播放器內的動畫編號。C++ 沒有初始化的欄位（例如 `base == 1` 時的
/// `standShootAnimations[Unarmed]`）在 `new` 配置的物件上是不確定值；Rust 版取 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PedAnimations {
    pub stand_animations: [u16; NUM_ANIMS],
    pub walk_animations: [u16; NUM_ANIMS],
    pub stand_shoot_animations: [u16; NUM_ANIMS],
    pub walk_shoot_animations: [u16; NUM_ANIMS],
    pub pick_animation: u16,
    pub hit_animation: u16,
    pub dying_animation: u16,
    pub dead_animation: u16,
    pub vaporize_animation: u16,
    pub dead_agent_animation: u16,
    pub walk_burn_animation: u16,
    pub dying_burn_animation: u16,
    pub smoke_burn_animation: u16,
    pub dead_burn_animation: u16,
    pub persuaded_animation: u16,
}

/// 對應 C++ `PedInstance::Mmuu32_t`（`std::multimap<uint32_t, uint32_t>`）。
///
/// 以鍵排序；同鍵的元素依插入順序排在後面，與 `std::multimap::insert` 相同。`find` 回傳同鍵的第一個元素。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mmuu32 {
    items: Vec<(u32, u32)>,
}

impl Mmuu32 {
    pub fn new() -> Mmuu32 {
        Mmuu32::default()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[(u32, u32)] {
        &self.items
    }

    /// `find(first)`：同鍵的第一個元素。
    fn find(&self, first: u32) -> Option<usize> {
        let i = self.items.partition_point(|e| e.0 < first);
        (i < self.items.len() && self.items[i].0 == first).then_some(i)
    }

    /// `insert(pair)`：放在同鍵範圍的尾端。
    fn insert(&mut self, first: u32, second: u32) {
        let i = self.items.partition_point(|e| e.0 <= first);
        self.items.insert(i, (first, second));
    }

    /// `rm(first, second = 0)`：`second` 為 0 時移除整個鍵，否則移除同鍵中第一個值相符的元素。
    pub fn rm(&mut self, first: u32, second: u32) {
        let Some(start) = self.find(first) else { return };
        if second == 0 {
            let mut end = start;
            while end < self.items.len() && self.items[end].0 == first {
                end += 1;
            }
            self.items.drain(start..end);
        } else {
            let mut it = start;
            while it < self.items.len() && self.items[it].0 == first {
                if self.items[it].1 == second {
                    self.items.remove(it);
                    break;
                }
                it += 1;
            }
        }
    }

    /// `add(first, second = 0)`。`second` 為 0 表示整個群組。
    pub fn add(&mut self, first: u32, second: u32) {
        match self.find(first) {
            Some(it) => {
                if second == 0 {
                    if self.items[it].1 != 0 {
                        self.rm(first, 0);
                        self.insert(first, second);
                    }
                } else {
                    let found = self.items[it..].iter().take_while(|e| e.0 == first).any(|e| e.1 == second);
                    if !found {
                        self.insert(first, second);
                    }
                }
            }
            None => self.insert(first, second),
        }
    }

    /// `isIn(first, second = 0)`。
    pub fn is_in(&self, first: u32, second: u32) -> bool {
        match self.find(first) {
            Some(it) => {
                if second == 0 || self.items[it].1 == 0 {
                    true
                } else {
                    self.items[it..].iter().take_while(|e| e.0 == first).any(|e| e.1 == second)
                }
            }
            None => false,
        }
    }

    /// `isIn_KeyOnly(mm)`：本表任一個鍵出現在 `mm`。
    pub fn is_in_key_only(&self, mm: &Mmuu32) -> bool {
        if mm.is_empty() || self.is_empty() {
            return false;
        }
        self.items.iter().any(|e| mm.find(e.0).is_some())
    }

    /// `isIn_All(mm)`：本表任一個 (鍵, 值) 出現在 `mm`，值為 0 視為整個群組。
    pub fn is_in_all(&self, mm: &Mmuu32) -> bool {
        if mm.is_empty() || self.is_empty() {
            return false;
        }
        for &(fv, sv) in &self.items {
            if let Some(i) = mm.find(fv) {
                if sv == 0 || mm.items[i].1 == 0 {
                    return true;
                }
                if mm.items[i..].iter().take_while(|e| e.0 == fv).any(|e| e.1 == sv) {
                    // C++ 在這裡不跳出迴圈而無窮迴圈
                    return true;
                }
            }
        }
        false
    }
}

/// 對應 C++ `PedInstance`。
#[derive(Debug, Clone, PartialEq)]
pub struct PedInstance {
    pub(crate) base: MapObjectBase,
    pub(crate) shootable: ShootableData,
    pub(crate) movable: MovableData,
    /// 改造（`ModOwner` 基底）。
    pub mods: ModOwner,
    /// 身上的武器（`WeaponHolder::weapons_`），依加入順序。
    pub(crate) weapons: Vec<WeaponId>,
    /// `WeaponHolder::selectedWeapon_`。
    pub(crate) selected_weapon: Option<WeaponId>,
    pub(crate) ped_type: PedType,
    pub(crate) behaviour: Behaviour,
    /// 動作鏈的節點。
    pub(crate) actions: ActionArena,
    pub(crate) current_action: Option<ActionId>,
    pub(crate) default_action: Option<ActionId>,
    pub(crate) alt_action: Option<ActionId>,
    /// `pUseWeaponAction_`，不在動作鏈上。
    pub(crate) use_weapon_action: Option<UseWeaponAction>,
    pub(crate) animations: PedAnimations,
    /// 動作狀態（`pa_sm*` 位元）。
    pub(crate) state: u32,
    /// 描述狀態（`pd_sm*` 位元）。
    pub(crate) desc_state: u32,
    pub(crate) hostile_desc: u32,
    pub(crate) enemy_group_defs: Mmuu32,
    pub(crate) emulated_group_defs: Mmuu32,
    pub(crate) friend_group_defs: Mmuu32,
    /// `hostiles_found_`：發現的敵人與距離。
    pub(crate) hostiles_found: BTreeMap<ObjRef, f64>,
    pub(crate) friends_found: BTreeSet<ObjRef>,
    pub(crate) friends_not_seen: BTreeSet<ObjRef>,
    pub(crate) obj_group_def: u32,
    pub(crate) old_obj_group_def: u32,
    pub(crate) obj_group_id: u32,
    pub(crate) old_obj_group_id: u32,
    pub(crate) tm_before_check: i32,
    pub(crate) base_mod_acc: f64,
    pub(crate) sight_range: i32,
    pub(crate) in_vehicle: Option<VehicleId>,
    is_our: bool,
    /// 說服這個行人的幹員。
    pub(crate) owner: Option<PedId>,
    pub(crate) total_persuasion_points: u16,
    pub(crate) persuaded_set: BTreeSet<PedId>,
    pub(crate) panic_immuned: bool,
    pub(crate) in_panic: bool,
    pub(crate) selected_weapon_before_medikit: Option<WeaponId>,
    pub(crate) adrenaline: IPAStim,
    pub(crate) perception: IPAStim,
    pub(crate) intelligence: IPAStim,
}

impl MapObject for PedInstance {
    fn base(&self) -> &MapObjectBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MapObjectBase {
        &mut self.base
    }
}

impl ShootableMapObject for PedInstance {
    fn shootable(&self) -> &ShootableData {
        &self.shootable
    }

    fn shootable_mut(&mut self) -> &mut ShootableData {
        &mut self.shootable
    }
}

impl MovableMapObject for PedInstance {
    fn movable(&self) -> &MovableData {
        &self.movable
    }

    fn movable_mut(&mut self) -> &mut MovableData {
        &mut self.movable
    }
}

impl PedInstance {
    /// 對應 `PedInstance(id, pMap, type, isOur, maxSpeed)`。`id` 是任務資料中的行人序號（0 到 255）。
    pub fn new(id: u16, ped_type: PedType, is_our: bool, max_speed: i32) -> PedInstance {
        PedInstance {
            base: MapObjectBase::new(id, ObjectNature::Ped),
            shootable: ShootableData::default(),
            movable: MovableData::new(max_speed),
            mods: ModOwner::new(),
            weapons: Vec::new(),
            selected_weapon: None,
            ped_type,
            behaviour: Behaviour::default(),
            actions: ActionArena::new(),
            current_action: None,
            default_action: None,
            alt_action: None,
            use_weapon_action: None,
            animations: PedAnimations::default(),
            state: PA_SM_NONE,
            desc_state: PD_SM_UNDEFINED,
            hostile_desc: PD_SM_UNDEFINED,
            enemy_group_defs: Mmuu32::new(),
            emulated_group_defs: Mmuu32::new(),
            friend_group_defs: Mmuu32::new(),
            hostiles_found: BTreeMap::new(),
            friends_found: BTreeSet::new(),
            friends_not_seen: BTreeSet::new(),
            obj_group_def: OG_DM_UNDEFINED,
            old_obj_group_def: OG_DM_UNDEFINED,
            obj_group_id: 0,
            old_obj_group_id: 0,
            tm_before_check: 1000,
            base_mod_acc: 0.1,
            sight_range: 0,
            in_vehicle: None,
            is_our,
            owner: None,
            total_persuasion_points: 0,
            persuaded_set: BTreeSet::new(),
            panic_immuned: false,
            in_panic: false,
            selected_weapon_before_medikit: None,
            adrenaline: IPAStim::with_defaults(IPAType::Adrenaline),
            perception: IPAStim::with_defaults(IPAType::Perception),
            intelligence: IPAStim::with_defaults(IPAType::Intelligence),
        }
    }

    // ---- 簡單查詢（ped.h 的 inline 函式） ----

    pub fn id(&self) -> u16 {
        self.base.id()
    }

    pub fn is_our_agent(&self) -> bool {
        self.is_our
    }

    pub fn ped_type(&self) -> PedType {
        self.ped_type
    }

    pub fn adrenaline(&self) -> &IPAStim {
        &self.adrenaline
    }

    pub fn adrenaline_mut(&mut self) -> &mut IPAStim {
        &mut self.adrenaline
    }

    pub fn intelligence(&self) -> &IPAStim {
        &self.intelligence
    }

    pub fn intelligence_mut(&mut self) -> &mut IPAStim {
        &mut self.intelligence
    }

    pub fn perception(&self) -> &IPAStim {
        &self.perception
    }

    pub fn perception_mut(&mut self) -> &mut IPAStim {
        &mut self.perception
    }

    pub fn behaviour(&self) -> &Behaviour {
        &self.behaviour
    }

    pub fn behaviour_mut(&mut self) -> &mut Behaviour {
        &mut self.behaviour
    }

    pub fn has_escaped(&self) -> bool {
        (self.desc_state & PD_SM_ESCAPED) == PD_SM_ESCAPED
    }

    pub fn escape(&mut self) {
        self.desc_state |= PD_SM_ESCAPED;
    }

    /// 被設為免疫、在車上或已被說服時不會恐慌。
    pub fn is_immuned_to_panic(&self) -> bool {
        self.panic_immuned || self.is_in_vehicle() || self.is_persuaded()
    }

    pub fn set_panic_immuned(&mut self) {
        self.panic_immuned = true;
    }

    pub fn is_panic_immuned(&self) -> bool {
        self.panic_immuned
    }

    pub fn is_in_panic(&self) -> bool {
        self.in_panic
    }

    pub fn set_in_panic(&mut self, val: bool) {
        self.in_panic = val;
    }

    pub fn set_sight_range(&mut self, new_sight_range: i32) {
        self.sight_range = new_sight_range;
    }

    pub fn sight_range(&self) -> i32 {
        self.sight_range
    }

    pub fn current_action(&self) -> Option<ActionId> {
        self.current_action
    }

    pub fn default_action(&self) -> Option<ActionId> {
        self.default_action
    }

    pub fn alt_action(&self) -> Option<ActionId> {
        self.alt_action
    }

    pub fn actions(&self) -> &ActionArena {
        &self.actions
    }

    pub fn actions_mut(&mut self) -> &mut ActionArena {
        &mut self.actions
    }

    pub fn is_current_action_of_type(&self, t: ActionType) -> bool {
        self.current_action.is_some_and(|a| self.actions[a].action_type == t)
    }

    pub fn is_current_action_from_source(&self, source: ActionSource) -> bool {
        self.current_action.is_some_and(|a| self.actions[a].source == source)
    }

    pub fn is_using_weapon(&self) -> bool {
        self.use_weapon_action.is_some()
    }

    pub fn is_energy_shield_activated(&self) -> bool {
        (self.desc_state & PD_SM_SHIELD_PROTECTED) == PD_SM_SHIELD_PROTECTED
    }

    pub fn set_energy_activated(&mut self, is_activated: bool) {
        if is_activated {
            self.desc_state |= PD_SM_SHIELD_PROTECTED;
        } else {
            self.desc_state &= PD_SM_ALL ^ PD_SM_SHIELD_PROTECTED;
        }
    }

    pub fn is_persuaded(&self) -> bool {
        (self.desc_state & PD_SM_CONTROLLED) == PD_SM_CONTROLLED
    }

    pub fn owner(&self) -> Option<PedId> {
        self.owner
    }

    pub fn in_vehicle(&self) -> Option<VehicleId> {
        self.in_vehicle
    }

    pub fn is_in_vehicle(&self) -> bool {
        self.in_vehicle.is_some()
    }

    pub fn set_desc_state_masks(&mut self, desc_state: u32) {
        self.desc_state = desc_state;
    }

    pub fn desc_state_masks(&self) -> u32 {
        self.desc_state
    }

    pub fn set_hostile_desc(&mut self, hostile_desc: u32) {
        self.hostile_desc = hostile_desc;
    }

    pub fn hostile_desc(&self) -> u32 {
        self.hostile_desc
    }

    pub fn set_obj_group_def(&mut self, obj_group_def: u32) {
        self.obj_group_def = obj_group_def;
    }

    pub fn obj_group_def(&self) -> u32 {
        self.obj_group_def
    }

    pub fn set_obj_group_id(&mut self, obj_group_id: u32) {
        self.obj_group_id = obj_group_id;
    }

    pub fn obj_group_id(&self) -> u32 {
        self.obj_group_id
    }

    pub fn set_time_before_check(&mut self, tm: i32) {
        self.tm_before_check = tm;
    }

    pub fn time_before_check(&self) -> i32 {
        self.tm_before_check
    }

    pub fn set_base_mod_acc(&mut self, mod_acc: f64) {
        self.base_mod_acc = mod_acc;
    }

    pub fn base_mod_acc(&self) -> f64 {
        self.base_mod_acc
    }

    pub fn state(&self) -> u32 {
        self.state
    }

    pub fn animations(&self) -> &PedAnimations {
        &self.animations
    }

    /// 身上的武器。
    pub fn weapons(&self) -> &[WeaponId] {
        &self.weapons
    }

    pub fn num_weapons(&self) -> usize {
        self.weapons.len()
    }

    /// `weapon(n)`。C++ 以 `assert(n < size)` 檢查。
    pub fn weapon(&self, n: usize) -> Option<WeaponId> {
        debug_assert!(n < self.weapons.len());
        self.weapons.get(n).copied()
    }

    pub fn selected_weapon(&self) -> Option<WeaponId> {
        self.selected_weapon
    }

    pub fn is_any_weapon_selected(&self) -> bool {
        self.selected_weapon.is_some()
    }

    /// `isArmed()`。
    pub fn is_armed(&self) -> bool {
        self.selected_weapon.is_some()
    }

    pub fn hostiles_found(&self) -> &BTreeMap<ObjRef, f64> {
        &self.hostiles_found
    }

    pub fn is_in_hostiles_found(&self, hostile_found: ObjRef) -> bool {
        self.hostiles_found.contains_key(&hostile_found)
    }

    pub fn persuaded_set(&self) -> &BTreeSet<PedId> {
        &self.persuaded_set
    }

    // ---- 群組定義 ----

    pub fn add_enemy_group_def(&mut self, eg_id: u32, eg_def: u32) {
        self.enemy_group_defs.add(eg_id, eg_def);
    }

    pub fn rm_enemy_group_def(&mut self, eg_id: u32, eg_def: u32) {
        self.enemy_group_defs.rm(eg_id, eg_def);
    }

    pub fn is_in_enemy_group_def(&self, eg_id: u32, eg_def: u32) -> bool {
        self.enemy_group_defs.is_in(eg_id, eg_def)
    }

    pub fn add_emulated_group_def(&mut self, eg_id: u32, eg_def: u32) {
        self.emulated_group_defs.add(eg_id, eg_def);
    }

    pub fn rm_emulated_group_def(&mut self, eg_id: u32, eg_def: u32) {
        self.emulated_group_defs.rm(eg_id, eg_def);
    }

    pub fn is_in_emulated_group_def(&self, eg_id: u32, eg_def: u32) -> bool {
        self.emulated_group_defs.is_in(eg_id, eg_def)
    }

    /// `isInEmulatedGroupDef(r_egd, id_only = true)`。
    pub fn is_in_emulated_group_defs(&self, r_egd: &Mmuu32, id_only: bool) -> bool {
        if id_only {
            self.emulated_group_defs.is_in_key_only(r_egd)
        } else {
            self.emulated_group_defs.is_in_all(r_egd)
        }
    }

    pub fn emulated_group_defs_empty(&self) -> bool {
        self.emulated_group_defs.is_empty()
    }

    pub fn enemy_group_defs(&self) -> &Mmuu32 {
        &self.enemy_group_defs
    }

    pub fn emulated_group_defs(&self) -> &Mmuu32 {
        &self.emulated_group_defs
    }

    pub fn friend_group_defs(&self) -> &Mmuu32 {
        &self.friend_group_defs
    }

    /// `cpyEnemyDefs(eg_defs)`。
    pub fn cpy_enemy_defs(&self, eg_defs: &mut Mmuu32) {
        *eg_defs = self.enemy_group_defs.clone();
    }

    // ---- IPA ----

    /// 依任務資料（0 到 255）設定一種 IPA 的三個數值。
    pub fn init_all_levels_for_ipa_type(&mut self, ipa_type: IPAType, amount: u8, depend: u8, effect: u8) {
        let s = match ipa_type {
            IPAType::Adrenaline => &mut self.adrenaline,
            IPAType::Perception => &mut self.perception,
            IPAType::Intelligence => &mut self.intelligence,
        };
        s.set_levels_256(amount as i32, depend as i32, effect as i32);
    }

    pub fn set_ipa_amount(&mut self, ipa_type: IPAType, percentage: u8) {
        match ipa_type {
            IPAType::Adrenaline => self.adrenaline.set_amount(percentage),
            IPAType::Perception => self.perception.set_amount(percentage),
            IPAType::Intelligence => self.intelligence.set_amount(percentage),
        }
    }

    pub fn update_all_ipa(&mut self, elapsed: u32) {
        self.adrenaline.process_ticks(elapsed);
        self.perception.process_ticks(elapsed);
        self.intelligence.process_ticks(elapsed);
    }

    /// 被說服的行人跟隨這個幹員時的速度倍數。
    pub fn get_speed_owner_boost(&self) -> i32 {
        if self.obj_group_def == OG_DM_AGENT {
            let ipa_adr = self.adrenaline.get_multiplier();
            if ipa_adr > 1.0 {
                return 4;
            } else if ipa_adr < 1.0 {
                return 1;
            }
        }
        2
    }

    /// `getTimeBetweenShoots(pWeapon)`：反應時間加武器裝填時間。
    pub fn get_time_between_shoots(&self, weapon: &WeaponInstance) -> i32 {
        let reaction = DEFAULT_SHOOT_REACTION_TIME as f64
            / self.adrenaline.get_multiplier() as f64
            / (1.0 + 0.2 * (self.intelligence.get_multiplier() as f64 - 1.0));
        super::cpp_cast::f64_to_i32(reaction).wrapping_add(weapon.get_class().reload_time())
    }

    // ---- 動作狀態 ----

    /// 對應 `switchActionStateTo`：回傳狀態是否改變。
    pub fn switch_action_state_to(&mut self, as_: u32) -> bool {
        let prev_state = self.state;
        match as_ {
            PA_SM_NONE => {}
            PA_SM_STANDING => {
                self.state &= PA_SM_ALL ^ (PA_SM_FOLLOWING | PA_SM_IN_CAR);
                self.state |= PA_SM_STANDING;
            }
            PA_SM_WALKING => {
                self.state &= PA_SM_ALL ^ (PA_SM_FOLLOWING | PA_SM_IN_CAR);
                self.state |= PA_SM_WALKING;
            }
            PA_SM_WALKING_BURNING => self.state = PA_SM_WALKING_BURNING,
            PA_SM_HIT => self.state = PA_SM_HIT,
            PA_SM_HIT_BY_LASER => self.state = PA_SM_HIT_BY_LASER,
            PA_SM_HIT_BY_PERSUADOTRON => self.state = PA_SM_HIT_BY_PERSUADOTRON,
            PA_SM_FIRING => self.state |= PA_SM_FIRING,
            PA_SM_FOLLOWING => {
                self.state &= PA_SM_ALL ^ (PA_SM_STANDING | PA_SM_WALKING);
                self.state |= PA_SM_FOLLOWING;
            }
            PA_SM_PICK_UP => self.state = PA_SM_PICK_UP,
            PA_SM_PUT_DOWN => self.state = PA_SM_PUT_DOWN,
            PA_SM_BURNING => self.state = PA_SM_BURNING,
            PA_SM_IN_CAR => self.state = PA_SM_STANDING | PA_SM_IN_CAR,
            PA_SM_DEAD => self.state = PA_SM_DEAD,
            PA_SM_DYING => self.state = PA_SM_DYING,
            PA_SM_UNAVAILABLE => self.state = PA_SM_UNAVAILABLE,
            _ => {}
        }
        prev_state != self.state
    }

    /// 對應 `switchActionStateFrom`：回傳狀態是否改變。
    pub fn switch_action_state_from(&mut self, as_: u32) -> bool {
        let prev_state = self.state;
        match as_ {
            PA_SM_NONE => {}
            PA_SM_STANDING => {
                log::warn!(target: "PedInstance", "switchActionStateFrom : Ped {} cannot leave standing state", self.base.id());
            }
            PA_SM_WALKING => {
                self.state &= PA_SM_ALL ^ PA_SM_WALKING;
                self.state |= PA_SM_STANDING;
            }
            PA_SM_HIT | PA_SM_HIT_BY_LASER | PA_SM_HIT_BY_PERSUADOTRON => self.state = PA_SM_STANDING,
            PA_SM_FIRING => self.state &= PA_SM_ALL ^ PA_SM_FIRING,
            PA_SM_FOLLOWING => {
                self.state &= PA_SM_ALL ^ (PA_SM_FOLLOWING | PA_SM_WALKING);
                self.state |= PA_SM_STANDING;
            }
            PA_SM_PICK_UP | PA_SM_PUT_DOWN => self.state = PA_SM_STANDING,
            PA_SM_BURNING => self.state &= PA_SM_ALL ^ PA_SM_BURNING,
            PA_SM_WALKING_BURNING => self.state = PA_SM_STANDING,
            PA_SM_IN_CAR => self.state &= PA_SM_ALL ^ (PA_SM_STANDING | PA_SM_IN_CAR),
            PA_SM_DEAD => self.state = PA_SM_DEAD,
            PA_SM_UNAVAILABLE => self.state = PA_SM_UNAVAILABLE,
            _ => self.state = PA_SM_STANDING,
        }
        prev_state != self.state
    }

    /// 對應 `synchDrawnAnimWithActionState`：依狀態播放對應的動畫。
    pub fn synch_drawn_anim_with_action_state(&mut self, anim_mgr: &AnimationManager, weapons: &[WeaponInstance]) {
        let s = self.state;
        if (s & PA_SM_UNAVAILABLE) != 0 {
        } else if (s & (PA_SM_WALKING | PA_SM_FOLLOWING)) != 0 {
            if (s & PA_SM_FIRING) == 0 {
                self.play_stand_or_walk_animation(anim_mgr, weapons);
            }
        } else if (s & PA_SM_STANDING) != 0 {
            if (s & PA_SM_FIRING) != 0 {
                self.play_stand_and_shoot_animation(anim_mgr, weapons);
            } else {
                self.play_stand_or_walk_animation(anim_mgr, weapons);
            }
        } else if (s & (PA_SM_PICK_UP | PA_SM_PUT_DOWN)) != 0 {
            self.play_pickup_or_drop_animation(anim_mgr);
        }
    }

    /// 對應 `goToState`。
    pub fn go_to_state(&mut self, as_: u32, anim_mgr: &AnimationManager, weapons: &[WeaponInstance]) {
        if self.switch_action_state_to(as_) {
            self.synch_drawn_anim_with_action_state(anim_mgr, weapons);
        }
    }

    /// 對應 `leaveState`。
    pub fn leave_state(&mut self, as_: u32, anim_mgr: &AnimationManager, weapons: &[WeaponInstance]) {
        if self.switch_action_state_from(as_) {
            self.synch_drawn_anim_with_action_state(anim_mgr, weapons);
        }
    }

    /// 對應 `isState`。
    pub fn is_state(&self, a_state: u32) -> bool {
        (self.state & a_state) != 0
    }

    // ---- 動畫 ----

    /// 對應 `setAnimations`：依基底動畫登記所有動畫。登記順序決定編號，照 C++。
    pub fn set_animations(&mut self, base: u16) {
        use AnimationMode::{Loop, Single};
        use WeaponAnimIndex as W;
        let p = &mut self.base.anim;
        let an = &mut self.animations;
        let mut add = |offset: u16, mode: AnimationMode| p.add_animation_with(base.wrapping_add(offset), mode, 8, 0);
        let i = |w: WeaponAnimIndex| w as usize;

        an.stand_animations[i(W::UnarmedAnim)] = add(0, Single);
        if base == 1 {
            an.stand_animations[i(W::EnergyShieldAnim)] = add(16, Loop);
            an.stand_animations[i(W::PistolAnim)] = add(24, Single);
            an.stand_animations[i(W::UziAnim)] = add(24, Single);
            an.stand_animations[i(W::ShotgunAnim)] = add(24, Single);
            an.stand_animations[i(W::GaussAnim)] = add(24, Single);
            an.stand_animations[i(W::MinigunAnim)] = add(32, Single);
            an.stand_animations[i(W::LaserAnim)] = add(24, Single);
            an.stand_animations[i(W::FlamerAnim)] = add(40, Loop);
            an.stand_animations[i(W::LongRangeAnim)] = add(48, Single);
            an.walk_animations[i(W::UnarmedAnim)] = add(8, Loop);
            an.walk_animations[i(W::EnergyShieldAnim)] = add(56, Loop);
            an.walk_animations[i(W::PistolAnim)] = add(64, Loop);
            an.walk_animations[i(W::UziAnim)] = add(64, Loop);
            an.walk_animations[i(W::ShotgunAnim)] = add(64, Loop);
            an.walk_animations[i(W::GaussAnim)] = add(64, Loop);
            an.walk_animations[i(W::MinigunAnim)] = add(72, Loop);
            an.walk_animations[i(W::LaserAnim)] = add(64, Loop);
            an.walk_animations[i(W::FlamerAnim)] = add(80, Loop);
            an.walk_animations[i(W::LongRangeAnim)] = add(88, Loop);
            an.stand_shoot_animations[i(W::PistolAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::UziAnim)] = add(104, Loop);
            an.stand_shoot_animations[i(W::ShotgunAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::GaussAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::MinigunAnim)] = add(112, Loop);
            an.stand_shoot_animations[i(W::LaserAnim)] = add(120, Single);
            an.stand_shoot_animations[i(W::FlamerAnim)] = add(128, Loop);
            an.stand_shoot_animations[i(W::LongRangeAnim)] = add(136, Single);
            an.walk_shoot_animations[i(W::PistolAnim)] = add(152, Single);
            an.walk_shoot_animations[i(W::UziAnim)] = add(152, Single);
            an.walk_shoot_animations[i(W::ShotgunAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::GaussAnim)] = add(152, Single);
            an.walk_shoot_animations[i(W::MinigunAnim)] = add(160, Single);
            an.walk_shoot_animations[i(W::LaserAnim)] = add(168, Single);
            an.walk_shoot_animations[i(W::FlamerAnim)] = add(176, Single);
            an.walk_shoot_animations[i(W::LongRangeAnim)] = add(184, Single);
        } else {
            an.stand_animations[i(W::EnergyShieldAnim)] = add(0, Loop);
            an.stand_animations[i(W::PistolAnim)] = add(24, Single);
            an.stand_animations[i(W::UziAnim)] = add(24, Single);
            an.stand_animations[i(W::ShotgunAnim)] = add(24, Single);
            an.stand_animations[i(W::GaussAnim)] = add(24, Single);
            an.stand_animations[i(W::MinigunAnim)] = add(24, Single);
            an.stand_animations[i(W::LaserAnim)] = add(24, Single);
            an.stand_animations[i(W::FlamerAnim)] = add(24, Loop);
            an.stand_animations[i(W::LongRangeAnim)] = add(24, Single);
            an.walk_animations[i(W::UnarmedAnim)] = add(8, Loop);
            an.walk_animations[i(W::EnergyShieldAnim)] = add(24, Loop);
            an.walk_animations[i(W::PistolAnim)] = add(64, Loop);
            an.walk_animations[i(W::UziAnim)] = add(64, Loop);
            an.walk_animations[i(W::ShotgunAnim)] = add(64, Loop);
            an.walk_animations[i(W::GaussAnim)] = add(64, Loop);
            an.walk_animations[i(W::MinigunAnim)] = add(64, Loop);
            an.walk_animations[i(W::LaserAnim)] = add(64, Loop);
            an.walk_animations[i(W::FlamerAnim)] = add(64, Loop);
            an.walk_animations[i(W::LongRangeAnim)] = add(64, Loop);
            an.stand_shoot_animations[i(W::PistolAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::UziAnim)] = add(104, Loop);
            an.stand_shoot_animations[i(W::ShotgunAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::GaussAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::MinigunAnim)] = add(104, Loop);
            an.stand_shoot_animations[i(W::LaserAnim)] = add(104, Single);
            an.stand_shoot_animations[i(W::FlamerAnim)] = add(104, Loop);
            an.stand_shoot_animations[i(W::LongRangeAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::PistolAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::UziAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::ShotgunAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::GaussAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::MinigunAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::LaserAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::FlamerAnim)] = add(104, Single);
            an.walk_shoot_animations[i(W::LongRangeAnim)] = add(104, Single);
        }
        an.pick_animation = add(192, Single);
        an.hit_animation = p.add_animation_with(base.wrapping_add(193), Single, 6, 0);
        an.vaporize_animation = p.add_animation_with(base.wrapping_add(197), Single, 6, 0);
        an.dying_animation = p.add_animation_with(base.wrapping_add(205), Single, 8, 0);
        an.dead_agent_animation = p.add_animation_with(205, Single, 2, 0);
        an.dead_animation = p.add_animation_with(base.wrapping_add(206), Single, 2, 0);
        an.walk_burn_animation = p.add_animation_with(209, Loop, 8, 0);
        an.dying_burn_animation = p.add_animation_with(210, Single, 6, 0);
        an.smoke_burn_animation = p.add_animation_with(211, Loop, 2, 7000);
        an.dead_burn_animation = p.add_animation_with(828, Single, 2, 0);
        an.persuaded_animation = p.add_animation_with(236, Single, 8, 0);
    }

    /// 選取武器的動畫索引，沒有選取時為空手。
    pub fn selected_weapon_anim_index(&self, weapons: &[WeaponInstance]) -> usize {
        self.selected_weapon.map_or(WeaponAnimIndex::UnarmedAnim, |w| weapons[w.index()].index()) as usize
    }

    pub fn play_stand_or_walk_animation(&mut self, anim_mgr: &AnimationManager, weapons: &[WeaponInstance]) {
        let idx = self.selected_weapon_anim_index(weapons);
        let a = if self.movable.is_moving() { self.animations.walk_animations[idx] } else { self.animations.stand_animations[idx] };
        self.base.play(anim_mgr, a);
    }

    pub fn play_stand_and_shoot_animation(&mut self, anim_mgr: &AnimationManager, weapons: &[WeaponInstance]) {
        let idx = self.selected_weapon_anim_index(weapons);
        self.base.play(anim_mgr, self.animations.stand_shoot_animations[idx]);
    }

    pub fn play_walk_and_shoot_animation(&mut self, anim_mgr: &AnimationManager, weapons: &[WeaponInstance]) {
        let idx = self.selected_weapon_anim_index(weapons);
        self.base.play(anim_mgr, self.animations.walk_shoot_animations[idx]);
    }

    pub fn play_pickup_or_drop_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.pick_animation);
    }

    pub fn play_hit_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.hit_animation);
    }

    pub fn play_dying_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.dying_animation);
    }

    pub fn play_dead_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.dead_animation);
    }

    pub fn play_vaporize_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.vaporize_animation);
    }

    pub fn play_dead_agent_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.dead_agent_animation);
    }

    pub fn play_walk_burn_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.walk_burn_animation);
    }

    pub fn play_dying_burn_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.dying_burn_animation);
    }

    pub fn play_smoke_burn_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.smoke_burn_animation);
    }

    pub fn play_dead_burn_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.dead_burn_animation);
    }

    pub fn play_persuaded_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.animations.persuaded_animation);
    }

    /// `draw` 與 `drawSelectorAnim` 共用：站立、行走、射擊動畫依 8 方向畫，被擊中與汽化依 4 方向畫，其餘不分方向。
    fn anim_offset_for_draw(&self, weapons: &[WeaponInstance]) -> u16 {
        let idx = self.selected_weapon_anim_index(weapons);
        let a = &self.base.anim;
        let an = &self.animations;
        if a.is_current_animation(an.stand_animations[idx])
            || a.is_current_animation(an.walk_animations[idx])
            || a.is_current_animation(an.stand_shoot_animations[idx])
            || a.is_current_animation(an.walk_shoot_animations[idx])
        {
            self.base.get_discrete_direction(8) as u16
        } else if a.is_current_animation(an.hit_animation) || a.is_current_animation(an.vaporize_animation) {
            self.base.get_discrete_direction(4) as u16
        } else {
            0
        }
    }

    /// 對應 `PedInstance::draw`。C++ 的 `kScreenHeight` 在 Rust 取畫布高度（HD 設定檔下為 480）。
    pub fn draw(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D, weapons: &[WeaponInstance]) {
        if screen_pos.y < 0 || !self.base.is_drawable() {
            return;
        }
        if screen_pos.x < 110 && screen_pos.y < canvas.height() {
            return;
        }
        let pos_with_offs = self.base.add_offs(screen_pos);
        let offset = self.anim_offset_for_draw(weapons);
        self.base.anim.draw(canvas, anim_mgr, &pos_with_offs, offset);
    }

    /// 對應 `drawSelectorAnim`：在選擇器上畫幹員，不加位置偏移。
    pub fn draw_selector_anim(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D, weapons: &[WeaponInstance]) {
        let offset = self.anim_offset_for_draw(weapons);
        self.base.anim.draw(canvas, anim_mgr, screen_pos, offset);
    }

    /// 對應 `inSightRange`。
    pub fn in_sight_range(&self, t: &MapObjectBase) -> bool {
        self.base.is_close_to_object(t, self.sight_range)
    }

    /// 對應 `putInVehicle`。
    pub fn put_in_vehicle(&mut self, vehicle: VehicleId) {
        self.base.set_drawable(false);
        self.in_vehicle = Some(vehicle);
        self.switch_action_state_to(PA_SM_IN_CAR);
    }

    /// 對應 `handleAnimationEnded`：等待動畫的動作改回執行中。
    pub(crate) fn handle_animation_ended(&mut self) {
        if let Some(a) = self.current_action
            && self.actions[a].is_waiting_for_animation()
        {
            self.actions[a].set_running();
        }
        if let Some(u) = &mut self.use_weapon_action
            && u.is_waiting_for_animation()
        {
            u.set_running();
        }
    }
}

impl Mission {
    /// 對應 `PedInstance::animate`（`MapObject::animate`）：`doUpdateState` 後更新動畫。
    pub(crate) fn ped_animate(&mut self, pid: PedId, elapsed: u32, env: &mut SimEnv<'_>) {
        self.ped_do_update_state(pid, elapsed, env);
        let p = &mut self.peds[pid.index()];
        if p.base.anim.handle_tick(elapsed) {
            p.handle_animation_ended();
        }
    }

    /// 對應 `PedInstance::leaveVehicle`：回到地圖上車輛的位置。
    pub fn ped_leave_vehicle(&mut self, pid: PedId) {
        let Some(vid) = self.peds[pid.index()].in_vehicle else {
            // C++ 解參考空指標
            log::error!(target: "PedInstance", "leaveVehicle: ped {} is not in a vehicle", self.peds[pid.index()].id());
            return;
        };
        let pos = *self.vehicles[vid.index()].base.position();
        let p = &mut self.peds[pid.index()];
        p.base.set_drawable(true);
        p.base.set_position_tp(&pos);
        p.in_vehicle = None;
        let s = p.state & PA_SM_IN_CAR;
        p.switch_action_state_from(s);
    }

    /// 對應 `PedInstance::isFriendWith`。被警察看到的模擬警察會加入 `friends_not_seen`。
    pub fn ped_is_friend_with(&mut self, pid: PedId, other: PedId) -> bool {
        let r = ObjRef::Ped(other);
        if self.peds[pid.index()].friends_found.contains(&r) {
            return true;
        }
        let (gid, gdef) = (self.peds[pid.index()].obj_group_id, self.peds[pid.index()].obj_group_def);
        if self.peds[other.index()].is_in_emulated_group_def(gid, gdef) {
            let p = &mut self.peds[pid.index()];
            if p.obj_group_def == OG_DM_POLICE && !p.is_persuaded() {
                p.friends_not_seen.insert(r);
            }
            return true;
        }
        let other_def = self.peds[other.index()].obj_group_def;
        if self.peds[pid.index()].friend_group_defs.find(other_def).is_some() {
            return true;
        }
        self.peds[other.index()].obj_group_id == gid
    }

    /// 對應 `PedInstance::isHostileTo(obj, hostile_desc_alt = 0)`。
    pub fn ped_is_hostile_to(&mut self, pid: PedId, obj: ObjRef, hostile_desc_alt: u32) -> bool {
        let mut is_hostile = false;
        match obj {
            ObjRef::Vehicle(vid) => {
                is_hostile = self.vehicle_contains_hostiles_for_ped(vid, pid, hostile_desc_alt);
            }
            ObjRef::Ped(other) => {
                if !self.ped_is_friend_with(pid, other) {
                    let me = &self.peds[pid.index()];
                    let p = &self.peds[other.index()];
                    if p.emulated_group_defs_empty() {
                        is_hostile = me.is_in_enemy_group_def(p.obj_group_id, p.obj_group_def);
                    } else {
                        is_hostile = p.is_in_emulated_group_defs(&me.enemy_group_defs, true);
                    }
                    if !is_hostile {
                        let alt = if hostile_desc_alt == PD_SM_UNDEFINED { me.hostile_desc } else { hostile_desc_alt };
                        is_hostile = (p.desc_state & alt) != 0;
                    }
                }
            }
            ObjRef::Static(_) | ObjRef::Weapon(_) => {}
        }
        is_hostile
    }

    /// 對應 `PedInstance::hasAccessCard`：選取了門禁卡且腦部改造為第 3 版。
    pub fn ped_has_access_card(&self, pid: PedId) -> bool {
        let p = &self.peds[pid.index()];
        let Some(wid) = p.selected_weapon else { return false };
        let Some(brain) = p.mods.slot_of_type(ModType::Brain) else { return false };
        self.weapons[wid.index()].is_instance_of(WeaponType::AccessCard) && brain.get_version() == ModVersion::V3
    }

    /// 對應 `PedInstance::applySpeedModifier`：依改造、負重、腎上腺素與說服者調整速度。浮點數用 `float`，同 C++。
    pub fn ped_apply_speed_modifier(&self, pid: PedId, speed: i32) -> i32 {
        let p = &self.peds[pid.index()];
        if p.is_in_panic() {
            return 256;
        }
        let min_speed = if p.is_in_vehicle() { 12 } else { 16 };
        let mut speed_new = speed as f32 * p.mods.get_speed_multiplier();
        let weight_max = p.mods.get_max_weight();
        let weight_inv = self.ped_get_inventory_weight(pid);
        if weight_inv > weight_max {
            if (weight_inv / weight_max) > 1 {
                speed_new = AGENT_MAX_SPEED_WITH_OVERWEIGHT as f32;
            } else {
                speed_new /= 2.0;
            }
        }
        if speed_new < min_speed as f32 {
            speed_new = min_speed as f32;
        }
        if p.obj_group_def == OG_DM_AGENT {
            speed_new *= p.adrenaline.get_multiplier();
        }
        if p.is_persuaded() {
            match p.owner {
                Some(o) => speed_new *= self.peds[o.index()].get_speed_owner_boost() as f32,
                None => log::error!(target: "PedInstance", "applySpeedModifier: persuaded ped {} has no owner", p.id()),
            }
        }
        if speed_new < min_speed as f32 {
            speed_new = min_speed as f32;
        }
        f32_to_i32(speed_new)
    }

    /// 對應行人的 `setSpeedToMax()`：`speed_ = applySpeedModifier(maxSpeed_)`。
    pub fn ped_set_speed_to_max(&mut self, pid: PedId) {
        let s = self.ped_apply_speed_modifier(pid, self.peds[pid.index()].movable.max_speed);
        self.peds[pid.index()].movable.set_speed(s);
    }

    /// 對應 `canAddUseWeaponAction(pWeapon = NULL)`：沒有獨佔動作、沒有使用中的武器動作，且武器有彈藥。
    pub fn ped_can_add_use_weapon_action(&self, pid: PedId, weapon: Option<WeaponId>) -> bool {
        let p = &self.peds[pid.index()];
        if let Some(a) = p.current_action
            && p.actions[a].is_exclusive
        {
            return false;
        }
        if p.use_weapon_action.is_some() {
            return false;
        }
        match weapon.or(p.selected_weapon) {
            Some(w) => {
                let wi = &self.weapons[w.index()];
                wi.uses_ammo() && wi.ammo_remaining() > 0
            }
            None => false,
        }
    }

    // ---- kernel-sim 第二段（行人行為）的空殼 ----

    /// 對應 `PedInstance::doUpdateState`：執行行為、動作鏈與武器動作。
    pub(crate) fn ped_do_update_state(&mut self, _pid: PedId, _elapsed: u32, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：行人行為")
    }

    /// 對應 `PedInstance::handleHit`。
    pub fn ped_handle_hit(&mut self, _pid: PedId, _d: &mut DamageToInflict, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：行人行為")
    }

    /// 對應 `behaviour_.handleBehaviourEvent(evtType, pCtxt)`。行為取出執行中時（ADR 0002 第 5 點）改排入
    /// `pending_behaviour_events`。
    pub fn ped_handle_behaviour_event(&mut self, _pid: PedId, _evt_type: BehaviourEventType, _ctxt: BehaviourEventCtx, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：行人行為")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multimap_add_rm_is_in() {
        let mut m = Mmuu32::new();
        m.add(2, 0);
        m.add(3, 0);
        assert!(m.is_in(2, 0) && m.is_in(2, 7) && !m.is_in(4, 0));
        m.add(4, 8);
        m.add(4, 2);
        m.add(4, 8);
        assert_eq!(m.items(), &[(2, 0), (3, 0), (4, 8), (4, 2)]);
        assert!(m.is_in(4, 2) && !m.is_in(4, 3));
        // 值 0 取代整個鍵
        m.add(4, 0);
        assert_eq!(m.items(), &[(2, 0), (3, 0), (4, 0)]);
        m.rm(3, 0);
        assert_eq!(m.items(), &[(2, 0), (4, 0)]);
        m.add(5, 1);
        m.add(5, 2);
        m.rm(5, 2);
        assert_eq!(m.items(), &[(2, 0), (4, 0), (5, 1)]);
        let mut other = Mmuu32::new();
        other.add(5, 9);
        assert!(m.is_in_key_only(&other));
        assert!(!m.is_in_all(&other));
        other.add(5, 1);
        assert!(m.is_in_all(&other));
    }

    #[test]
    fn action_state_transitions() {
        let mut p = PedInstance::new(9, PedType::Civilian, false, 128);
        assert!(p.switch_action_state_to(PA_SM_STANDING));
        assert!(!p.switch_action_state_to(PA_SM_STANDING));
        p.switch_action_state_to(PA_SM_FIRING);
        assert_eq!(p.state(), PA_SM_STANDING | PA_SM_FIRING);
        p.switch_action_state_to(PA_SM_IN_CAR);
        assert_eq!(p.state(), PA_SM_STANDING | PA_SM_IN_CAR);
        p.switch_action_state_from(PA_SM_IN_CAR);
        assert_eq!(p.state(), PA_SM_NONE);
        p.switch_action_state_to(PA_SM_WALKING);
        p.switch_action_state_from(PA_SM_WALKING);
        assert_eq!(p.state(), PA_SM_STANDING);
        // 未列出的值回到站立
        p.state = PA_SM_DYING;
        p.switch_action_state_from(PA_SM_DYING);
        assert_eq!(p.state(), PA_SM_STANDING);
    }

    #[test]
    fn animations_are_registered_in_cpp_order() {
        let mut p = PedInstance::new(0, PedType::Agent, true, 256);
        p.set_animations(1);
        let a = p.animations();
        assert_eq!(a.stand_animations[WeaponAnimIndex::UnarmedAnim as usize], 0);
        assert_eq!(a.stand_animations[WeaponAnimIndex::EnergyShieldAnim as usize], 1);
        assert_eq!(a.walk_animations[WeaponAnimIndex::UnarmedAnim as usize], 10);
        assert_eq!(a.stand_shoot_animations[WeaponAnimIndex::PistolAnim as usize], 20);
        assert_eq!(a.walk_shoot_animations[WeaponAnimIndex::LongRangeAnim as usize], 35);
        assert_eq!(a.persuaded_animation, 46);
        assert_eq!(p.base.anim.num_animations(), 47);
        // 空手的射擊動畫沒有登記
        assert_eq!(a.stand_shoot_animations[WeaponAnimIndex::UnarmedAnim as usize], 0);
    }

    #[test]
    fn desc_state_flags() {
        let mut p = PedInstance::new(9, PedType::Police, false, 160);
        assert!(!p.is_persuaded() && !p.is_immuned_to_panic());
        p.set_energy_activated(true);
        assert!(p.is_energy_shield_activated());
        p.set_energy_activated(false);
        assert!(!p.is_energy_shield_activated());
        p.escape();
        assert!(p.has_escaped());
        p.put_in_vehicle(VehicleId(3));
        assert!(p.is_immuned_to_panic() && !p.base.is_drawable());
        assert_eq!(p.state(), PA_SM_STANDING | PA_SM_IN_CAR);
    }
}
