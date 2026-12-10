// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/ia/actions.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/ia/actions.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 行人動作。C++ 以雙向鏈結的 `MovementAction*` 串成動作鏈，`currentAction_`、`defaultAction_`、`altAction_` 指向同一批節點。
//! Rust 版把每個行人的節點放進 [`ActionArena`]，以 [`ActionId`] 互相連結：
//!
//! | C++ | Rust |
//! |---|---|
//! | `new XxxAction(...)` | `arena.alloc(MovementAction::xxx(...))` |
//! | `delete pAction` | `arena.free(id)` |
//! | `pAction->next()`、`previous()` | `arena[id].next`、`arena[id].previous` |
//! | `pAction->link(pNext)` | `arena.link(id, Some(next))` |
//! | 子類別（`WalkAction`、`TriggerAction`…） | [`MovementActionKind`] 的變體，欄位同 C++ 成員 |
//! | 虛擬函式 `execute`、`doStart`、`doExecute`、`suspend`、`resume` | `impl Mission` 的 `movement_action_*`，依變體分派 |
//! | `UseWeaponAction` 子類別 | [`UseWeaponKind`]，由 `use_weapon_action_execute`／`use_weapon_action_stop` 執行 |
//!
//! 釋放的節點編號會被重用。C++ 留著已刪除節點的指標是懸置指標，Rust 留著舊的 `ActionId` 則會指到別的節點，兩者都是錯誤用法。
//!
//! 與 C++ 的差異：
//!
//! - 動作持有的 `PedInstance*`、`WeaponInstance*`、`Vehicle*` 改成 id。
//! - `EventManager::fire<PoliceWarningEmittedEvent>` 改成推入 `Mission::events`，`g_SoundMgr.play` 改成推入 `Mission::sounds`。
//! - `ShootAction`／`AutomaticShootAction` 在行人移動中開槍時暫停 `currentAction()`；C++ 沒有目前動作時解參考空指標，
//!   Rust 版略過暫停並記錄錯誤。`PutdownWeaponAction` 丟不到武器、`PersuadedHitAction` 的 `d_owner` 不是行人時同樣記錄錯誤後繼續。
//! - `DriveTrainAction::dropAgents` 沿 `next` 走到下一個車頭為止；C++ 走到鏈尾（`next` 為空）時解參考空指標，Rust 版停止。
//! - `ProjectileShot` 等的 `incX_` 未初始化之類的情形不在本檔。本檔照搬的 C++ 行為：
//!   `WalkToDirectionAction` 判斷抵達時用 `tileX() * 256 - offX()`（減號）；`WalkBurnHitAction` 在等待動畫時也會推進燃燒階段；
//!   `WalkAction::resume` 的 `doStart` 失敗後狀態被 `savedStatus_` 蓋回；`FollowAction`、`FollowToShootAction` 在 `doStart`
//!   改掉的 `targetState_` 在 `reset` 後保留。

use std::ops::{Index, IndexMut};

use fs_engine::sound::sound::InGameSample;
use fs_utils::misc::timer::Timer;

use crate::events::KernelEvent;
use crate::model::cpp_cast::f64_to_i32;
use crate::model::damage::{DamageToInflict, DamageType};
use crate::model::ids::{ObjRef, PedId, VehicleId, WeaponId};
use crate::model::mission::{Mission, SimEnv};
use crate::model::path::DirMoveType;
use crate::model::ped::{
    PA_SM_DYING, PA_SM_FIRING, PA_SM_HIT, PA_SM_HIT_BY_LASER, PA_SM_HIT_BY_PERSUADOTRON, PA_SM_NONE, PA_SM_PICK_UP,
    PA_SM_PUT_DOWN, PA_SM_STANDING, PA_SM_WALKING, PA_SM_WALKING_BURNING, PedType,
};
use crate::model::position::{TilePoint, WorldPoint};
use crate::model::vehicle::VehicleKind;
use crate::model::weapon::WeaponType;
use crate::model::weapon_holder::MAX_HELD_WEAPONS;

/// `FollowAction::kFollowDistance`：跟隨時與目標保持的最近距離。
pub const FOLLOW_DISTANCE: i32 = 192;
/// `FollowToShootAction::kMeleeAvoidDistance`：太靠近目標時後退的距離。
pub const MELEE_AVOID_DISTANCE: i32 = 128;
/// `WalkBurnHitAction::kTimeToWalkBurning`（毫秒）。
pub const TIME_TO_WALK_BURNING: u32 = 1000;
/// `ShootAction::kShootActionNotAdded`
pub const SHOOT_ACTION_NOT_ADDED: u8 = 0;
/// `ShootAction::kShootActionAutomaticShoot`
pub const SHOOT_ACTION_AUTOMATIC_SHOOT: u8 = 1;
/// `ShootAction::kShootActionSingleShoot`
pub const SHOOT_ACTION_SINGLE_SHOOT: u8 = 2;

/// 行人動作在 [`ActionArena`] 內的編號。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(pub u32);

/// 對應 C++ `Action::ActionSource`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum ActionSource {
    /// 臨時加入的動作，執行完就刪除。
    #[default]
    NotScripted = 0,
    /// 任務腳本的預設動作，會重複執行。
    Default = 1,
    /// 任務腳本的替代動作。
    Alt = 2,
}

/// 對應 C++ `Action::ActionType`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum ActionType {
    Follow = 0,
    Hit,
    Reset,
    Switch,
    Shoot,
    Walk,
    WaitShoot,
    Wait,
    FollowToShoot,
    Fire,
    ReplaceCurrent,
    PickUp,
    Drop,
    #[default]
    Undefined,
}

/// 對應 C++ `Action::ActionStatus`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum ActionStatus {
    #[default]
    NotStarted = 0,
    Running,
    WaitForAnim,
    WaitForTime,
    Succeeded,
    Failed,
    Suspended,
}

/// 對應 C++ `WaitAction::WaitEnum`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaitType {
    Time,
    Weapon,
}

/// 對應 C++ `WalkBurnHitAction::BurnPhase`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BurnPhase {
    #[default]
    Walk,
    Dying,
    Dead,
}

/// `HitAction` 的子類別。`WalkBurn` 帶著 `WalkBurnHitAction` 的成員；C++ 在 `doStart` 前未初始化，Rust 取零值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitKind {
    FallDead,
    Recoil,
    Laser,
    WalkBurn { phase: BurnPhase, move_dirdesc: DirMoveType, walked_dist: i32, move_direction: i32, burn_timer: Timer },
    Persuaded,
}

impl HitKind {
    /// `WalkBurnHitAction(d)`：燃燒計時器 [`TIME_TO_WALK_BURNING`]。
    pub fn walk_burn() -> HitKind {
        HitKind::WalkBurn {
            phase: BurnPhase::Walk,
            move_dirdesc: DirMoveType::default(),
            walked_dist: 0,
            move_direction: 0,
            burn_timer: Timer::new(TIME_TO_WALK_BURNING),
        }
    }
}

/// `MovementAction` 各子類別的資料，欄位對應 C++ 成員。
#[derive(Debug, Clone, PartialEq)]
pub enum MovementActionKind {
    /// `WalkAction`
    Walk { dest_loc_t: TilePoint },
    /// `WalkToDirectionAction`。`dest_loc_w` 為 (-1, -1, -1) 表示沿目前方向走。
    WalkToDirection { dest_loc_w: WorldPoint, move_dirdesc: DirMoveType, dist_walked: i32, max_distance_to_walk: i32 },
    /// `TriggerAction`
    Trigger { center_loc: WorldPoint, range: i32 },
    /// `EscapeAction`
    Escape,
    /// `ResetScriptedAction`
    ResetScripted { source_to_reset: ActionSource },
    /// `ReplaceCurrentAction`
    ReplaceCurrent { target_action: ActionId },
    /// `FollowAction`
    Follow { target: PedId, target_last_pos: TilePoint },
    /// `FollowToShootAction`
    FollowToShoot { target: PedId, target_last_pos_w: WorldPoint, follow_distance: i32 },
    /// `PutdownWeaponAction`
    PutdownWeapon { weapon_idx: u8 },
    /// `PickupWeaponAction`
    PickupWeapon { weapon: WeaponId },
    /// `EnterVehicleAction`
    EnterVehicle { vehicle: VehicleId },
    /// `DriveVehicleAction`
    DriveVehicle { vehicle: VehicleId, dest: TilePoint },
    /// `DriveTrainAction`
    DriveTrain { train: VehicleId, dest: TilePoint },
    /// `WaitAction`
    Wait { wait_type: WaitType, wait_timer: Timer },
    /// `WaitBeforeShootingAction`
    WaitBeforeShooting { target: PedId, wait_timer: Timer },
    /// `FireWeaponAction`。`shoot_type` 在 C++ 的 `doStart` 前未初始化，Rust 取 0。
    FireWeapon { target: PedId, shoot_type: u8 },
    /// `HitAction` 與其子類別。
    Hit { hit_kind: HitKind, damage: DamageToInflict },
}

/// 對應 C++ `MovementAction`（含 `Action` 基底的欄位）。
#[derive(Debug, Clone, PartialEq)]
pub struct MovementAction {
    pub kind: MovementActionKind,
    pub action_type: ActionType,
    pub source: ActionSource,
    pub status: ActionStatus,
    /// 執行中不能被其他動作打斷。
    pub is_exclusive: bool,
    /// 行人在車上時也能執行。
    pub can_exec_in_vehicle: bool,
    /// 動作開始時行人要進入的狀態（`pa_sm*`）。
    pub target_state: u32,
    pub previous: Option<ActionId>,
    pub next: Option<ActionId>,
    /// 暫停前的狀態。C++ 建構時沒有初始化，Rust 取 `NotStarted`。
    pub saved_status: ActionStatus,
    /// 動作結束時通知行為元件。
    pub warn_behaviour: bool,
}

impl MovementAction {
    /// 對應 `MovementAction(type, isExclusive = false, canExecVehicle = false)`。
    pub fn new(
        kind: MovementActionKind,
        action_type: ActionType,
        is_exclusive: bool,
        can_exec_in_vehicle: bool,
    ) -> MovementAction {
        MovementAction {
            kind,
            action_type,
            source: ActionSource::NotScripted,
            status: ActionStatus::NotStarted,
            is_exclusive,
            can_exec_in_vehicle,
            target_state: PA_SM_NONE,
            previous: None,
            next: None,
            saved_status: ActionStatus::NotStarted,
            warn_behaviour: false,
        }
    }

    /// `WalkAction(locT)`，也用於 `WalkAction(smo)`：C++ 在建構時取目標物件的位置。
    pub fn walk(dest_loc_t: TilePoint) -> MovementAction {
        let mut a = MovementAction::new(MovementActionKind::Walk { dest_loc_t }, ActionType::Walk, false, false);
        a.target_state = PA_SM_WALKING;
        a
    }

    /// `WalkToDirectionAction()`：沿目前方向走。
    pub fn walk_to_direction() -> MovementAction {
        MovementAction::walk_to_direction_towards(WorldPoint::new(-1, -1, -1))
    }

    /// `WalkToDirectionAction(destLocW)`。
    pub fn walk_to_direction_towards(dest_loc_w: WorldPoint) -> MovementAction {
        let kind = MovementActionKind::WalkToDirection {
            dest_loc_w,
            move_dirdesc: DirMoveType::default(),
            dist_walked: 0,
            max_distance_to_walk: 0,
        };
        let mut a = MovementAction::new(kind, ActionType::Walk, false, false);
        a.target_state = PA_SM_WALKING;
        a
    }

    /// `WalkToDirectionAction()` 後接 `setMaxDistanceToWalk(distance)`。
    pub fn walk_to_direction_for(distance: i32) -> MovementAction {
        let mut a = MovementAction::walk_to_direction();
        if let MovementActionKind::WalkToDirection { max_distance_to_walk, .. } = &mut a.kind {
            *max_distance_to_walk = distance;
        }
        a
    }

    /// `TriggerAction(range, loc)`。
    pub fn trigger(range: i32, center_loc: WorldPoint) -> MovementAction {
        MovementAction::new(MovementActionKind::Trigger { center_loc, range }, ActionType::Undefined, false, true)
    }

    /// `EscapeAction()`。
    pub fn escape() -> MovementAction {
        MovementAction::new(MovementActionKind::Escape, ActionType::Undefined, false, true)
    }

    /// `ResetScriptedAction(source)`。
    pub fn reset_scripted(source_to_reset: ActionSource) -> MovementAction {
        MovementAction::new(MovementActionKind::ResetScripted { source_to_reset }, ActionType::Reset, false, true)
    }

    /// `ReplaceCurrentAction(newAction)`。
    pub fn replace_current(target_action: ActionId) -> MovementAction {
        MovementAction::new(
            MovementActionKind::ReplaceCurrent { target_action },
            ActionType::ReplaceCurrent,
            false,
            true,
        )
    }

    /// `FollowAction(pTarget)`。`targetLastPos_` 在 `doStart` 才設定。
    pub fn follow(target: PedId) -> MovementAction {
        let kind = MovementActionKind::Follow { target, target_last_pos: TilePoint::default() };
        let mut a = MovementAction::new(kind, ActionType::Follow, false, false);
        a.target_state = PA_SM_WALKING;
        a
    }

    /// `FollowToShootAction(pTarget)`。
    pub fn follow_to_shoot(target: PedId) -> MovementAction {
        let kind =
            MovementActionKind::FollowToShoot { target, target_last_pos_w: WorldPoint::default(), follow_distance: 0 };
        let mut a = MovementAction::new(kind, ActionType::FollowToShoot, false, false);
        a.target_state = PA_SM_WALKING;
        a
    }

    /// `PutdownWeaponAction(weaponIdx)`。
    pub fn putdown_weapon(weapon_idx: u8) -> MovementAction {
        let mut a =
            MovementAction::new(MovementActionKind::PutdownWeapon { weapon_idx }, ActionType::Drop, true, false);
        a.target_state = PA_SM_PUT_DOWN;
        a
    }

    /// `PickupWeaponAction(pWeapon)`。
    pub fn pickup_weapon(weapon: WeaponId) -> MovementAction {
        let mut a = MovementAction::new(MovementActionKind::PickupWeapon { weapon }, ActionType::PickUp, true, false);
        a.target_state = PA_SM_PICK_UP;
        a
    }

    /// `EnterVehicleAction(pVehicle)`。
    pub fn enter_vehicle(vehicle: VehicleId) -> MovementAction {
        MovementAction::new(MovementActionKind::EnterVehicle { vehicle }, ActionType::Undefined, true, false)
    }

    /// `DriveVehicleAction(pVehicle, dest)`。
    pub fn drive_vehicle(vehicle: VehicleId, dest: TilePoint) -> MovementAction {
        MovementAction::new(MovementActionKind::DriveVehicle { vehicle, dest }, ActionType::Undefined, false, true)
    }

    /// `DriveTrainAction(pTrain, dest)`。
    pub fn drive_train(train: VehicleId, dest: TilePoint) -> MovementAction {
        MovementAction::new(MovementActionKind::DriveTrain { train, dest }, ActionType::Undefined, false, true)
    }

    /// `WaitAction(waitFor, duration)`；`WaitAction(waitFor)` 的時間為 0。
    pub fn wait(wait_type: WaitType, duration: u32) -> MovementAction {
        MovementAction::new(
            MovementActionKind::Wait { wait_type, wait_timer: Timer::new(duration) },
            ActionType::Wait,
            true,
            true,
        )
    }

    /// `WaitBeforeShootingAction(pPed)`：等 2 秒。
    pub fn wait_before_shooting(target: PedId) -> MovementAction {
        let kind = MovementActionKind::WaitBeforeShooting { target, wait_timer: Timer::new(2000) };
        MovementAction::new(kind, ActionType::WaitShoot, true, false)
    }

    /// `FireWeaponAction(pPed)`。
    pub fn fire_weapon(target: PedId) -> MovementAction {
        MovementAction::new(MovementActionKind::FireWeapon { target, shoot_type: 0 }, ActionType::Fire, false, false)
    }

    /// `HitAction(d)` 與子類別的建構子。C++ 只複製 `aimedLocW`、`dtype`、`dvalue`、`d_owner`、`originLocW`、`pWeapon`，
    /// 其餘欄位未初始化，Rust 取零值。`PersuadedHitAction` 結束時通知行為元件。
    pub fn hit(hit_kind: HitKind, d: &DamageToInflict) -> MovementAction {
        let damage = DamageToInflict {
            aimed_loc_w: d.aimed_loc_w,
            dtype: d.dtype,
            dvalue: d.dvalue,
            d_owner: d.d_owner,
            origin_loc_w: d.origin_loc_w,
            weapon: d.weapon,
            ..Default::default()
        };
        let mut a = MovementAction::new(MovementActionKind::Hit { hit_kind, damage }, ActionType::Hit, false, false);
        if matches!(hit_kind, HitKind::Persuaded) {
            a.warn_behaviour = true;
        }
        a
    }

    pub fn is_running(&self) -> bool {
        self.status == ActionStatus::Running
    }

    pub fn is_waiting_for_animation(&self) -> bool {
        self.status == ActionStatus::WaitForAnim
    }

    pub fn is_finished(&self) -> bool {
        self.status == ActionStatus::Succeeded || self.status == ActionStatus::Failed
    }

    pub fn is_suspended(&self) -> bool {
        self.status == ActionStatus::Suspended
    }

    pub fn set_running(&mut self) {
        self.status = ActionStatus::Running;
    }

    pub fn set_waiting_for_animation(&mut self) {
        self.status = ActionStatus::WaitForAnim;
    }

    pub fn set_waiting_for_time(&mut self) {
        self.status = ActionStatus::WaitForTime;
    }

    pub fn set_succeeded(&mut self) {
        self.status = ActionStatus::Succeeded;
    }

    pub fn set_failed(&mut self) {
        self.status = ActionStatus::Failed;
    }

    /// 對應 `Action::reset()`。沒有子類別覆寫。
    pub fn reset(&mut self) {
        self.status = ActionStatus::NotStarted;
    }
}

/// 一個行人的動作節點。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActionArena {
    nodes: Vec<Option<MovementAction>>,
    free_list: Vec<u32>,
}

impl ActionArena {
    pub fn new() -> ActionArena {
        ActionArena::default()
    }

    /// 對應 `new`：放入節點並回傳編號，優先重用已釋放的編號。
    pub fn alloc(&mut self, action: MovementAction) -> ActionId {
        if let Some(i) = self.free_list.pop() {
            self.nodes[i as usize] = Some(action);
            ActionId(i)
        } else {
            self.nodes.push(Some(action));
            ActionId((self.nodes.len() - 1) as u32)
        }
    }

    /// 對應 `delete`。
    pub fn free(&mut self, id: ActionId) {
        if let Some(slot) = self.nodes.get_mut(id.0 as usize)
            && slot.take().is_some()
        {
            self.free_list.push(id.0);
        }
    }

    pub fn get(&self, id: ActionId) -> Option<&MovementAction> {
        self.nodes.get(id.0 as usize).and_then(Option::as_ref)
    }

    pub fn get_mut(&mut self, id: ActionId) -> Option<&mut MovementAction> {
        self.nodes.get_mut(id.0 as usize).and_then(Option::as_mut)
    }

    /// 存活的節點數。
    pub fn len(&self) -> usize {
        self.nodes.len() - self.free_list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 對應 `MovementAction::link(pNext)`：設定 `next`，並把 `next` 的 `previous` 指回來。
    pub fn link(&mut self, id: ActionId, next: Option<ActionId>) {
        self[id].next = next;
        if let Some(n) = next {
            self[n].previous = Some(id);
        }
    }

    /// 對應 `MovementAction::unlinkNext()`。
    pub fn unlink_next(&mut self, id: ActionId) {
        if let Some(n) = self[id].next {
            self[n].previous = None;
            self[id].next = None;
        }
    }

    /// 對應 `MovementAction::insertNext(pAction)`：把 `action` 插在 `id` 之後。
    pub fn insert_next(&mut self, id: ActionId, action: ActionId) {
        if let Some(n) = self[id].next {
            self.link(action, Some(n));
        }
        self.link(id, Some(action));
    }

    /// 對應 `MovementAction::insertPrevious(pAction)`：把 `action` 插在 `id` 之前。
    pub fn insert_previous(&mut self, id: ActionId, action: ActionId) {
        if let Some(p) = self[id].previous {
            self.link(p, Some(action));
        }
        self.link(action, Some(id));
    }

    /// 對應 `MovementAction::removeAndJoinChain()`：把節點從鏈上拿掉，前後節點相接。
    pub fn remove_and_join_chain(&mut self, id: ActionId) {
        let prev = self[id].previous;
        let next = self[id].next;
        self.unlink_next(id);
        if let Some(p) = prev {
            self.unlink_next(p);
            self.link(p, next);
        }
        self[id].previous = None;
        self[id].next = None;
    }

    /// 從 `start` 沿 `next` 走到最後一個節點。
    pub fn last_of_chain(&self, start: ActionId) -> ActionId {
        let mut cur = start;
        while let Some(n) = self[cur].next {
            cur = n;
        }
        cur
    }

    /// 從 `start` 沿 `next` 列出整條鏈。
    pub fn chain(&self, start: Option<ActionId>) -> Vec<ActionId> {
        let mut out = Vec::new();
        let mut cur = start;
        while let Some(c) = cur {
            out.push(c);
            cur = self[c].next;
        }
        out
    }
}

impl Index<ActionId> for ActionArena {
    type Output = MovementAction;

    fn index(&self, id: ActionId) -> &MovementAction {
        self.get(id).expect("ActionId 指向已釋放的動作")
    }
}

impl IndexMut<ActionId> for ActionArena {
    fn index_mut(&mut self, id: ActionId) -> &mut MovementAction {
        self.get_mut(id).expect("ActionId 指向已釋放的動作")
    }
}

/// `UseWeaponAction` 各子類別的資料。`time_to_wait` 在 C++ 進入等待前未初始化，Rust 取 0。
#[derive(Debug, Clone, PartialEq)]
pub enum UseWeaponKind {
    /// `ShootAction`
    Shoot { aimed_at: WorldPoint, time_to_wait: i32 },
    /// `AutomaticShootAction`
    AutomaticShoot { aimed_at: WorldPoint, time_to_wait: i32, fire_rate_timer: Timer },
    /// `UseMedikitAction`
    UseMedikit { time_to_wait: i32 },
    /// `UseEnergyShieldAction`
    UseEnergyShield,
}

/// 對應 C++ `UseWeaponAction`（行人的 `pUseWeaponAction_`，不在動作鏈上）。
#[derive(Debug, Clone, PartialEq)]
pub struct UseWeaponAction {
    pub kind: UseWeaponKind,
    pub action_type: ActionType,
    pub source: ActionSource,
    pub status: ActionStatus,
    pub weapon: WeaponId,
}

impl UseWeaponAction {
    fn new(kind: UseWeaponKind, action_type: ActionType, weapon: WeaponId) -> UseWeaponAction {
        UseWeaponAction {
            kind,
            action_type,
            source: ActionSource::NotScripted,
            status: ActionStatus::NotStarted,
            weapon,
        }
    }

    /// `ShootAction(aimedAt, pWeapon)`。
    pub fn shoot(aimed_at: WorldPoint, weapon: WeaponId) -> UseWeaponAction {
        UseWeaponAction::new(UseWeaponKind::Shoot { aimed_at, time_to_wait: 0 }, ActionType::Shoot, weapon)
    }

    /// `AutomaticShootAction(aimedAt, pWeapon)`：射速計時器取武器的 `fireRate()`。
    pub fn automatic_shoot(aimed_at: WorldPoint, weapon: WeaponId, fire_rate: i32) -> UseWeaponAction {
        let kind =
            UseWeaponKind::AutomaticShoot { aimed_at, time_to_wait: 0, fire_rate_timer: Timer::new(fire_rate as u32) };
        UseWeaponAction::new(kind, ActionType::Shoot, weapon)
    }

    /// `UseMedikitAction(pMedikit)`。
    pub fn use_medikit(weapon: WeaponId) -> UseWeaponAction {
        UseWeaponAction::new(UseWeaponKind::UseMedikit { time_to_wait: 0 }, ActionType::Undefined, weapon)
    }

    /// `UseEnergyShieldAction(pEnergyShield)`。
    pub fn use_energy_shield(weapon: WeaponId) -> UseWeaponAction {
        UseWeaponAction::new(UseWeaponKind::UseEnergyShield, ActionType::Undefined, weapon)
    }

    pub fn is_running(&self) -> bool {
        self.status == ActionStatus::Running
    }

    pub fn is_finished(&self) -> bool {
        self.status == ActionStatus::Succeeded || self.status == ActionStatus::Failed
    }

    pub fn is_waiting_for_animation(&self) -> bool {
        self.status == ActionStatus::WaitForAnim
    }

    pub fn set_running(&mut self) {
        self.status = ActionStatus::Running;
    }

    /// `ShootAction::setAimedAt`。不是射擊動作時不做事。
    pub fn set_aimed_at(&mut self, aimed: &WorldPoint) {
        if let UseWeaponKind::Shoot { aimed_at, .. } | UseWeaponKind::AutomaticShoot { aimed_at, .. } = &mut self.kind {
            *aimed_at = *aimed;
        }
    }
}

// ---- 動作的執行（actions.cpp 的虛擬函式） ----

impl Mission {
    fn act(&self, pid: PedId, aid: ActionId) -> &MovementAction {
        &self.peds[pid.index()].actions[aid]
    }

    fn act_mut(&mut self, pid: PedId, aid: ActionId) -> &mut MovementAction {
        &mut self.peds[pid.index()].actions[aid]
    }

    /// 對應虛擬函式 `execute(elapsed, pMission, pPed)`：`MovementAction::execute`，`HitAction` 另有覆寫。
    /// 回傳畫面是否需要更新。
    pub(crate) fn movement_action_execute(
        &mut self,
        pid: PedId,
        aid: ActionId,
        elapsed: u32,
        env: &mut SimEnv<'_>,
    ) -> bool {
        if matches!(self.act(pid, aid).kind, MovementActionKind::Hit { .. }) {
            return self.hit_action_execute(pid, aid, elapsed, env);
        }
        if self.act(pid, aid).status == ActionStatus::NotStarted {
            self.act_mut(pid, aid).status = ActionStatus::Running;
            if self.peds[pid.index()].is_in_vehicle() && !self.act(pid, aid).can_exec_in_vehicle {
                self.act_mut(pid, aid).set_failed();
            } else {
                self.movement_action_do_start(pid, aid, env);
            }
            if self.act(pid, aid).status == ActionStatus::Failed {
                return false;
            }
            let ts = self.act(pid, aid).target_state;
            self.ped_go_to_state(pid, ts, env);
        }
        let mut update = false;
        if !self.act(pid, aid).is_finished() {
            update = self.movement_action_do_execute(pid, aid, elapsed, env);
        }
        if self.act(pid, aid).is_finished() {
            let ts = self.act(pid, aid).target_state;
            self.ped_leave_state(pid, ts, env);
        }
        update
    }

    /// 對應虛擬函式 `suspend(pPed)`：`FireWeaponAction` 與 `HitAction` 不能暫停；走路類先停下。
    pub(crate) fn movement_action_suspend(&mut self, pid: PedId, aid: ActionId, env: &mut SimEnv<'_>) -> bool {
        match self.act(pid, aid).kind {
            MovementActionKind::FireWeapon { .. } | MovementActionKind::Hit { .. } => return false,
            MovementActionKind::Walk { .. } | MovementActionKind::WalkToDirection { .. } => {
                self.peds[pid.index()].movable.stop();
            }
            _ => {}
        }
        if self.act(pid, aid).status != ActionStatus::NotStarted {
            let ts = self.act(pid, aid).target_state;
            self.ped_leave_state(pid, ts, env);
            let a = self.act_mut(pid, aid);
            a.saved_status = a.status;
            a.status = ActionStatus::Suspended;
        }
        true
    }

    /// 對應虛擬函式 `resume(pMission, pPed)`。`WalkAction` 先重算路徑（`doStart`），再回復狀態。
    pub(crate) fn movement_action_resume(&mut self, pid: PedId, aid: ActionId, env: &mut SimEnv<'_>) {
        if matches!(self.act(pid, aid).kind, MovementActionKind::Walk { .. }) {
            self.movement_action_do_start(pid, aid, env);
        }
        let a = self.act_mut(pid, aid);
        a.status = a.saved_status;
        let ts = a.target_state;
        self.ped_go_to_state(pid, ts, env);
    }

    /// 對應各子類別的 `doStart`。
    fn movement_action_do_start(&mut self, pid: PedId, aid: ActionId, env: &mut SimEnv<'_>) {
        let kind = self.act(pid, aid).kind.clone();
        match kind {
            MovementActionKind::Walk { dest_loc_t } => {
                if !self.ped_init_movement_to_destination(pid, &dest_loc_t) {
                    self.act_mut(pid, aid).set_failed();
                }
            }
            MovementActionKind::WalkToDirection { .. } => {
                if let MovementActionKind::WalkToDirection { move_dirdesc, .. } = &mut self.act_mut(pid, aid).kind {
                    move_dirdesc.clear();
                    move_dirdesc.bounce = true;
                }
                self.ped_set_speed_to_max(pid);
                if let MovementActionKind::WalkToDirection { dist_walked, .. } = &mut self.act_mut(pid, aid).kind {
                    *dist_walked = 0;
                }
            }
            MovementActionKind::Follow { target, .. } => {
                // updateLastTargetPos()
                let target_pos = *self.peds[target.index()].base.position();
                if let MovementActionKind::Follow { target_last_pos, .. } = &mut self.act_mut(pid, aid).kind {
                    *target_last_pos = target_pos;
                }
                let close =
                    self.peds[pid.index()].base.is_close_to_object(&self.peds[target.index()].base, FOLLOW_DISTANCE);
                if !close {
                    if !self.ped_init_movement_to_destination(pid, &target_pos) {
                        self.act_mut(pid, aid).set_failed();
                    }
                } else {
                    // 留在原地。execute() 隨後以 targetState_ 呼叫 goToState()，所以改成站立
                    self.act_mut(pid, aid).target_state = PA_SM_STANDING;
                }
            }
            MovementActionKind::FollowToShoot { target, .. } => {
                let Some(w) = self.peds[pid.index()].selected_weapon else {
                    self.act_mut(pid, aid).set_failed();
                    return;
                };
                let fd = (self.weapons[w.index()].range() / 3) * 2;
                let target_pos = *self.peds[target.index()].base.position();
                if let MovementActionKind::FollowToShoot { target_last_pos_w, follow_distance, .. } =
                    &mut self.act_mut(pid, aid).kind
                {
                    *follow_distance = fd;
                    target_last_pos_w.convert_from_tile_point(&target_pos);
                }
                if !self.peds[pid.index()].base.is_close_to_object(&self.peds[target.index()].base, fd) {
                    if !self.ped_init_movement_to_destination(pid, &target_pos) {
                        self.act_mut(pid, aid).set_failed();
                    }
                } else {
                    self.act_mut(pid, aid).target_state = PA_SM_NONE;
                }
            }
            MovementActionKind::PutdownWeapon { .. } => {
                self.act_mut(pid, aid).set_waiting_for_animation();
            }
            MovementActionKind::PickupWeapon { weapon } => {
                // 動作加入後武器可能已被撿走，這裡再檢查一次
                let w = &self.weapons[weapon.index()];
                let p = &self.peds[pid.index()];
                if w.has_owner()
                    || w.shootable.is_dead()
                    || p.num_weapons() == usize::from(MAX_HELD_WEAPONS)
                    || !p.base.same_position(&w.base)
                {
                    self.act_mut(pid, aid).set_failed();
                } else {
                    // 先播動畫，播完才撿起
                    self.act_mut(pid, aid).set_waiting_for_animation();
                }
            }
            MovementActionKind::EnterVehicle { vehicle } => {
                if self.vehicles[vehicle.index()].shootable.is_dead() {
                    self.act_mut(pid, aid).set_failed();
                }
            }
            MovementActionKind::DriveVehicle { vehicle, dest } => {
                let v = &self.vehicles[vehicle.index()];
                if v.shootable.is_dead() || !v.contains_ped(pid) {
                    self.act_mut(pid, aid).set_failed();
                }
                if !self.vehicle_init_movement_to_destination(vehicle, &dest) {
                    self.act_mut(pid, aid).set_failed();
                }
            }
            MovementActionKind::DriveTrain { train, dest } => {
                if !self.vehicles[train.index()].contains_ped(pid) {
                    self.act_mut(pid, aid).set_failed();
                }
                if !self.vehicle_init_movement_to_destination(train, &dest) {
                    self.act_mut(pid, aid).set_failed();
                }
            }
            MovementActionKind::Wait { .. } => {
                if let MovementActionKind::Wait { wait_timer, .. } = &mut self.act_mut(pid, aid).kind {
                    wait_timer.reset();
                }
            }
            MovementActionKind::WaitBeforeShooting { target, .. } => {
                if self.peds[target.index()].shootable.is_dead() {
                    self.act_mut(pid, aid).set_failed();
                } else {
                    if let MovementActionKind::WaitBeforeShooting { wait_timer, .. } = &mut self.act_mut(pid, aid).kind
                    {
                        wait_timer.reset();
                    }
                    self.peds[pid.index()].movable.clear_destination();
                    self.ped_select_shooting_weapon_with_ammo(pid, env);
                }
            }
            MovementActionKind::FireWeapon { target, .. } => {
                let t = &self.peds[target.index()];
                let p = &self.peds[pid.index()];
                if t.shootable.is_dead() || t.is_state(PA_SM_DYING | PA_SM_WALKING_BURNING) {
                    self.act_mut(pid, aid).set_failed();
                } else if p.is_state(PA_SM_HIT) {
                    // 射手還在受擊硬直，等硬直結束再開始
                    self.act_mut(pid, aid).set_failed();
                } else if p.ped_type() == PedType::Police && t.selected_weapon.is_none() {
                    // 警察不射沒掏槍的人
                    self.act_mut(pid, aid).set_failed();
                } else if t.is_energy_shield_activated() {
                    // 目標開著護盾時不射
                    self.act_mut(pid, aid).set_failed();
                } else {
                    let target_loc_w = WorldPoint::from_tile_point(t.base.position());
                    // 開槍前先面向目標
                    self.peds[pid.index()].base.set_direction_toward_position(&target_loc_w);
                    let st = self.ped_add_action_shoot_at(pid, &target_loc_w);
                    let a = self.act_mut(pid, aid);
                    if let MovementActionKind::FireWeapon { shoot_type, .. } = &mut a.kind {
                        *shoot_type = st;
                    }
                    if st == SHOOT_ACTION_NOT_ADDED {
                        // 武器沒有彈藥，無法射擊
                        a.set_failed();
                    }
                }
            }
            MovementActionKind::Trigger { .. }
            | MovementActionKind::Escape
            | MovementActionKind::ResetScripted { .. }
            | MovementActionKind::ReplaceCurrent { .. }
            | MovementActionKind::Hit { .. } => {}
        }
    }

    /// 對應各子類別的 `doExecute`。
    fn movement_action_do_execute(&mut self, pid: PedId, aid: ActionId, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        let kind = self.act(pid, aid).kind.clone();
        match kind {
            MovementActionKind::Walk { .. } => {
                let updated = self.ped_do_move(pid, elapsed, env);
                if !self.peds[pid.index()].movable.has_destination() {
                    // 抵達目的地
                    self.act_mut(pid, aid).set_succeeded();
                }
                updated
            }
            MovementActionKind::WalkToDirection { dest_loc_w, mut move_dirdesc, dist_walked, max_distance_to_walk } => {
                let mut end_action = false;
                let mut new_dist_walked = dist_walked;
                if dest_loc_w.x != -1 {
                    let b = &self.peds[pid.index()].base;
                    let diffx = dest_loc_w.x - b.tile_x() * 256 - b.off_x();
                    let diffy = dest_loc_w.y - b.tile_y() * 256 - b.off_y();
                    // 這裡的距離是行人到目的地的距離
                    let mut distance_to_walk =
                        f64_to_i32(f64::from(diffx.wrapping_mul(diffx).wrapping_add(diffy.wrapping_mul(diffy))).sqrt());
                    if distance_to_walk > 0 {
                        self.ped_move_to_dir(
                            pid,
                            elapsed,
                            &mut move_dirdesc,
                            -1,
                            dest_loc_w.x,
                            dest_loc_w.y,
                            Some(&mut distance_to_walk),
                            false,
                        );
                        let b = &self.peds[pid.index()].base;
                        // C++ 原樣：以 tileX() * 256 - offX() 比較（減號）
                        if b.tile_x() * 256 - b.off_x() == dest_loc_w.x && b.tile_y() * 256 - b.off_y() == dest_loc_w.y
                        {
                            end_action = true;
                        }
                    } else {
                        end_action = true;
                    }
                } else if max_distance_to_walk != 0 {
                    let mut distance_to_walk = max_distance_to_walk - dist_walked;
                    self.ped_move_to_dir(
                        pid,
                        elapsed,
                        &mut move_dirdesc,
                        -1,
                        -1,
                        -1,
                        Some(&mut distance_to_walk),
                        true,
                    );
                    new_dist_walked += distance_to_walk;
                    end_action = new_dist_walked >= max_distance_to_walk;
                } else {
                    // 一直走
                    self.ped_move_to_dir(pid, elapsed, &mut move_dirdesc, -1, -1, -1, None, false);
                }
                if let MovementActionKind::WalkToDirection { move_dirdesc: md, dist_walked: dw, .. } =
                    &mut self.act_mut(pid, aid).kind
                {
                    *md = move_dirdesc;
                    *dw = new_dist_walked;
                }
                if end_action {
                    self.act_mut(pid, aid).set_succeeded();
                    self.peds[pid.index()].movable.clear_destination();
                }
                true
            }
            MovementActionKind::Trigger { center_loc, range } => {
                let hit =
                    self.squad.alive(&self.peds).any(|a| self.peds[a.index()].base.is_close_to(&center_loc, range));
                if hit {
                    self.act_mut(pid, aid).set_succeeded();
                    return true;
                }
                false
            }
            MovementActionKind::Escape => {
                self.act_mut(pid, aid).set_succeeded();
                self.peds[pid.index()].escape();
                true
            }
            MovementActionKind::ResetScripted { .. } | MovementActionKind::ReplaceCurrent { .. } => true,
            MovementActionKind::Follow { target, target_last_pos } => {
                let mut updated = false;
                if self.peds[target.index()].shootable.is_dead() {
                    // 目標死了：停下並結束
                    self.peds[pid.index()].movable.clear_destination();
                    self.act_mut(pid, aid).set_failed();
                } else {
                    if self.peds[pid.index()].movable.speed() != 0 {
                        if self.peds[pid.index()]
                            .base
                            .is_close_to_object(&self.peds[target.index()].base, FOLLOW_DISTANCE)
                        {
                            // 追到了，暫時停下
                            self.peds[pid.index()].movable.clear_destination();
                            let ts = self.act(pid, aid).target_state;
                            self.ped_leave_state(pid, ts, env);
                        } else {
                            updated = self.ped_do_move(pid, elapsed, env);
                        }
                    }
                    // 目標換了格子：只比 tile，讓行人有時間走開，不然動畫會亂
                    if !self.peds[target.index()].base.same_tile(&target_last_pos) {
                        let target_pos = *self.peds[target.index()].base.position();
                        if let MovementActionKind::Follow { target_last_pos, .. } = &mut self.act_mut(pid, aid).kind {
                            *target_last_pos = target_pos;
                        }
                        if self.ped_init_movement_to_destination(pid, &target_pos) {
                            self.act_mut(pid, aid).target_state = PA_SM_WALKING;
                            self.ped_go_to_state(pid, PA_SM_WALKING, env);
                        } else {
                            self.act_mut(pid, aid).set_failed();
                        }
                    }
                }
                updated
            }
            MovementActionKind::FollowToShoot { target, mut target_last_pos_w, follow_distance } => {
                let mut updated = false;
                if self.peds[target.index()].shootable.is_dead() {
                    self.peds[pid.index()].movable.clear_destination();
                    self.act_mut(pid, aid).set_failed();
                } else if self.peds[pid.index()]
                    .base
                    .is_close_to_object(&self.peds[target.index()].base, MELEE_AVOID_DISTANCE)
                {
                    // 太近了：往反方向退
                    self.peds[pid.index()].movable.clear_destination();
                    let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
                    let target_pos_w = WorldPoint::from_tile_point(self.peds[target.index()].base.position());
                    self.peds[pid.index()]
                        .base
                        .set_direction_xy(ped_pos_w.x - target_pos_w.x, ped_pos_w.y - target_pos_w.y);
                    self.ped_set_speed_to_max(pid);
                    self.act_mut(pid, aid).target_state = PA_SM_WALKING;
                    self.ped_go_to_state(pid, PA_SM_WALKING, env);
                    updated = true;
                } else {
                    // 目標移動了：離上次的位置超過 128 才重算，讓行人有時間走開，不然動畫會亂
                    if !self.peds[target.index()].base.is_close_to(&target_last_pos_w, 128) {
                        let target_pos = *self.peds[target.index()].base.position();
                        target_last_pos_w.convert_from_tile_point(&target_pos);
                        self.set_follow_to_shoot_last_pos(pid, aid, target_last_pos_w);
                        if !self.ped_init_movement_to_destination(pid, &target_pos) {
                            self.act_mut(pid, aid).set_failed();
                            return true;
                        }
                        // 之前若在射程內站著，這裡要恢復走路動畫
                        if self.act(pid, aid).target_state != PA_SM_WALKING {
                            self.act_mut(pid, aid).target_state = PA_SM_WALKING;
                            self.ped_go_to_state(pid, PA_SM_WALKING, env);
                        }
                    }
                    let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
                    // 目標在射程內且沒有東西擋住時停下（checkBlockedByTile 會更新 targetLastPosW_）
                    let in_range = self.peds[pid.index()]
                        .base
                        .is_close_to_object(&self.peds[target.index()].base, follow_distance);
                    let clear = in_range && {
                        let r = self.check_blocked_by_tile(
                            &ped_pos_w,
                            &mut target_last_pos_w,
                            true,
                            f64::from(follow_distance),
                            None,
                        ) == 1;
                        self.set_follow_to_shoot_last_pos(pid, aid, target_last_pos_w);
                        r
                    };
                    if clear {
                        self.act_mut(pid, aid).set_succeeded();
                        self.peds[pid.index()].movable.clear_destination();
                    } else {
                        updated = self.ped_do_move(pid, elapsed, env);
                    }
                }
                updated
            }
            MovementActionKind::PutdownWeapon { weapon_idx } => {
                if self.act(pid, aid).status != ActionStatus::WaitForAnim {
                    match self.ped_drop_weapon(pid, usize::from(weapon_idx), env) {
                        Some(w) => {
                            // 丟下時限炸彈就是啟動它
                            if self.weapons[w.index()].is_instance_of(WeaponType::TimeBomb) {
                                self.weapons[w.index()].activate();
                            }
                        }
                        // C++ 解參考空指標
                        None => {
                            log::error!(target: "PutdownWeaponAction", "ped {} has no weapon at index {weapon_idx}", pid.index())
                        }
                    }
                    self.act_mut(pid, aid).set_succeeded();
                }
                true
            }
            MovementActionKind::PickupWeapon { weapon } => {
                if self.act(pid, aid).status != ActionStatus::WaitForAnim {
                    self.weapons[weapon.index()].set_owner(Some(pid));
                    self.weapons[weapon.index()].deactivate();
                    self.ped_add_weapon(pid, weapon);
                    self.remove_weapon_on_ground(weapon);
                    self.act_mut(pid, aid).set_succeeded();
                }
                true
            }
            MovementActionKind::EnterVehicle { vehicle } => {
                // 要在車子的位置才能上車；行人狀態由 addPassenger 設定
                if self.peds[pid.index()].base.same_position(&self.vehicles[vehicle.index()].base) {
                    self.vehicle_add_passenger(vehicle, pid);
                }
                // 無論如何都結束
                self.act_mut(pid, aid).set_succeeded();
                true
            }
            MovementActionKind::DriveVehicle { dest, .. } => {
                if self.peds[pid.index()].base.same_tile(&dest) {
                    self.act_mut(pid, aid).set_succeeded();
                }
                true
            }
            MovementActionKind::DriveTrain { train, .. } => {
                if !self.vehicles[train.index()].movable.has_destination() {
                    self.act_mut(pid, aid).set_succeeded();
                    self.drive_train_drop_agents(train, env);
                }
                true
            }
            MovementActionKind::Wait { wait_type, mut wait_timer } => {
                let done = match wait_type {
                    WaitType::Time => wait_timer.update(elapsed),
                    WaitType::Weapon => !self.peds[pid.index()].is_using_weapon(),
                };
                if let MovementActionKind::Wait { wait_timer: t, .. } = &mut self.act_mut(pid, aid).kind {
                    *t = wait_timer;
                }
                if done {
                    self.act_mut(pid, aid).set_succeeded();
                    return true;
                }
                false
            }
            MovementActionKind::WaitBeforeShooting { target, mut wait_timer } => {
                // 面向目標
                let tb = self.peds[target.index()].base.clone();
                self.peds[pid.index()].base.set_direction_toward_object(&tb);
                let fired = wait_timer.update(elapsed);
                if let MovementActionKind::WaitBeforeShooting { wait_timer: t, .. } = &mut self.act_mut(pid, aid).kind {
                    *t = wait_timer;
                }
                if fired {
                    if self.peds[pid.index()].ped_type() == PedType::Police && self.peds[target.index()].is_our_agent()
                    {
                        // 警察要求玩家幹員放下武器
                        self.events.push(KernelEvent::PoliceWarningEmitted);
                    }
                    self.act_mut(pid, aid).set_succeeded();
                    return true;
                }
                false
            }
            MovementActionKind::FireWeapon { target, .. } => self.fire_weapon_do_execute(pid, aid, target, env),
            MovementActionKind::Hit { .. } => true,
        }
    }

    fn set_follow_to_shoot_last_pos(&mut self, pid: PedId, aid: ActionId, pos: WorldPoint) {
        if let MovementActionKind::FollowToShoot { target_last_pos_w, .. } = &mut self.act_mut(pid, aid).kind {
            *target_last_pos_w = pos;
        }
    }

    /// `FireWeaponAction::doExecute`。
    fn fire_weapon_do_execute(&mut self, pid: PedId, aid: ActionId, target: PedId, env: &mut SimEnv<'_>) -> bool {
        let t = &self.peds[target.index()];
        if !self.peds[pid.index()].is_using_weapon() {
            self.act_mut(pid, aid).set_succeeded();
        } else if t.shootable.is_dead() || t.is_state(PA_SM_DYING | PA_SM_WALKING_BURNING) {
            self.ped_stop_shooting(pid, env);
            self.act_mut(pid, aid).set_succeeded();
        } else if t.is_state(PA_SM_HIT) {
            self.ped_stop_shooting(pid, env);
            return true;
        } else if self.peds[pid.index()].is_state(PA_SM_HIT) {
            // 射手受擊硬直中不能開槍
            self.ped_stop_shooting(pid, env);
            return true;
        } else {
            // 目標在車上時改瞄準車子
            let target_loc_w = match t.in_vehicle {
                Some(v) => WorldPoint::from_tile_point(self.vehicles[v.index()].base.position()),
                None => WorldPoint::from_tile_point(t.base.position()),
            };
            let Some(w) = self.peds[pid.index()].selected_weapon else {
                self.ped_stop_shooting(pid, env);
                self.act_mut(pid, aid).set_succeeded();
                return true;
            };
            let follow_distance = (self.weapons[w.index()].range() / 3) * 2;
            let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
            // 目標跑出射程或躲到掩體後就停火
            let out_of_range =
                !self.peds[pid.index()].base.is_close_to_object(&self.peds[target.index()].base, follow_distance);
            let blocked = out_of_range || {
                let mut tl = target_loc_w;
                self.check_blocked_by_tile(&ped_pos_w, &mut tl, false, f64::from(follow_distance), None) != 1
            };
            if blocked {
                self.ped_stop_shooting(pid, env);
                self.act_mut(pid, aid).set_succeeded();
            } else {
                // 目標仍在射程內且看得到：持續面向目標並更新瞄準點
                let tb = self.peds[target.index()].base.clone();
                self.peds[pid.index()].base.set_direction_toward_object(&tb);
                if self.peds[pid.index()].is_using_weapon() {
                    self.ped_update_shooting_target(pid, &target_loc_w);
                }
            }
        }
        true
    }

    /// `DriveTrainAction::dropAgents`：在中間那節（車頭往後第二節）的位置放下各節車身的乘客。
    fn drive_train_drop_agents(&mut self, train: VehicleId, env: &mut SimEnv<'_>) {
        // 火車固定五節
        let Some(second) =
            self.vehicles[train.index()].train_next().and_then(|b| self.vehicles[b.index()].train_next())
        else {
            log::error!(target: "DriveTrainAction", "train {} is shorter than 3 elements", train.index());
            return;
        };
        let drop_pos = *self.vehicles[second.index()].base.position();
        // 只有車身會有乘客
        let mut body = self.vehicles[train.index()].train_next();
        while let Some(b) = body {
            if matches!(self.vehicles[b.index()].kind, VehicleKind::TrainHead { .. }) {
                break;
            }
            self.train_drop_all_passengers(b, &drop_pos, env);
            body = self.vehicles[b.index()].train_next();
        }
        if body.is_none() {
            // C++ 在鏈尾解參考空指標
            log::error!(target: "DriveTrainAction", "train {} chain ends without another head", train.index());
        }
    }

    // ---- HitAction ----

    /// `HitAction::execute`：開始後即使動作沒有在執行中也會呼叫 `doExecute`（等待動畫時也是）。
    fn hit_action_execute(&mut self, pid: PedId, aid: ActionId, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        if self.act(pid, aid).status == ActionStatus::NotStarted {
            self.act_mut(pid, aid).set_running();
            self.hit_action_do_start(pid, aid, env);
            if !self.act(pid, aid).is_running() {
                // 失敗或等下一次
                return true;
            }
        }
        self.hit_action_do_execute(pid, aid, elapsed, env);
        true
    }

    fn hit_parts(&self, pid: PedId, aid: ActionId) -> (HitKind, DamageToInflict) {
        match &self.act(pid, aid).kind {
            MovementActionKind::Hit { hit_kind, damage } => (*hit_kind, *damage),
            _ => unreachable!("不是 HitAction"),
        }
    }

    fn set_hit_kind(&mut self, pid: PedId, aid: ActionId, k: HitKind) {
        if let MovementActionKind::Hit { hit_kind, .. } = &mut self.act_mut(pid, aid).kind {
            *hit_kind = k;
        }
    }

    fn hit_action_do_start(&mut self, pid: PedId, aid: ActionId, env: &mut SimEnv<'_>) {
        let (kind, damage) = self.hit_parts(pid, aid);
        let anim = env.anim_mgr;
        match kind {
            HitKind::FallDead => {}
            HitKind::Recoil => {
                // 被打中而轉向
                self.peds[pid.index()].base.set_direction_toward_position(&damage.origin_loc_w);
                self.peds[pid.index()].play_hit_animation(anim);
                self.ped_go_to_state(pid, PA_SM_HIT, env);
                self.act_mut(pid, aid).set_waiting_for_animation();
            }
            HitKind::Laser => {
                self.peds[pid.index()].base.set_direction_toward_position(&damage.origin_loc_w);
                self.peds[pid.index()].play_vaporize_animation(anim);
                self.ped_go_to_state(pid, PA_SM_HIT_BY_LASER, env);
                self.act_mut(pid, aid).set_waiting_for_animation();
            }
            HitKind::WalkBurn { mut move_dirdesc, burn_timer, .. } => {
                move_dirdesc.clear();
                // C++ rand() % 256
                let move_direction = self.rng.rand() % 256;
                self.set_hit_kind(
                    pid,
                    aid,
                    HitKind::WalkBurn {
                        phase: BurnPhase::Walk,
                        move_dirdesc,
                        walked_dist: 0,
                        move_direction,
                        burn_timer,
                    },
                );
                self.ped_set_speed_to_max(pid);
                self.peds[pid.index()].play_walk_burn_animation(anim);
                self.ped_go_to_state(pid, PA_SM_WALKING_BURNING, env);
            }
            HitKind::Persuaded => {
                self.ped_go_to_state(pid, PA_SM_HIT_BY_PERSUADOTRON, env);
                self.peds[pid.index()].play_persuaded_animation(anim);
                self.sounds.push(InGameSample::Persuade);
                self.act_mut(pid, aid).set_waiting_for_animation();
            }
        }
    }

    fn hit_action_do_execute(&mut self, pid: PedId, aid: ActionId, elapsed: u32, env: &mut SimEnv<'_>) {
        let (kind, damage) = self.hit_parts(pid, aid);
        let anim = env.anim_mgr;
        let running = self.act(pid, aid).is_running();
        match kind {
            HitKind::FallDead => {
                if running {
                    self.ped_take_damage(pid, &damage);
                    // C++ 先播死亡動畫再 handleDeath；handleDeath 掉落選取中的射擊武器時，取消選取會改播站姿，
                    // 行人倒地後畫成站著。這裡先 handleDeath 再播死亡動畫，對拍的 C++ 副本以補丁 0008 改成同樣順序
                    // （docs/rust-remake/known-differences.md「刻意不照做」）
                    self.ped_handle_death(pid, &damage, env);
                    self.peds[pid.index()].play_dying_animation(anim);
                    self.act_mut(pid, aid).set_succeeded();
                }
            }
            HitKind::Recoil => {
                if running {
                    if self.peds[pid.index()].is_state(PA_SM_HIT) {
                        if self.ped_take_damage(pid, &damage) {
                            self.peds[pid.index()].play_dying_animation(anim);
                            self.ped_go_to_state(pid, PA_SM_DYING, env);
                            self.act_mut(pid, aid).set_waiting_for_animation();
                        } else {
                            self.ped_leave_state(pid, PA_SM_HIT, env);
                            self.act_mut(pid, aid).set_succeeded();
                        }
                    } else if self.peds[pid.index()].is_state(PA_SM_DYING) {
                        self.ped_handle_death(pid, &damage, env);
                        self.peds[pid.index()].play_dead_animation(anim);
                        self.act_mut(pid, aid).set_succeeded();
                    }
                }
            }
            HitKind::Laser => {
                if running {
                    if self.ped_take_damage(pid, &damage) {
                        self.ped_handle_death(pid, &damage, env);
                        if self.peds[pid.index()].is_our_agent() {
                            self.peds[pid.index()].play_dead_agent_animation(anim);
                        } else {
                            self.peds[pid.index()].base.set_drawable(false);
                        }
                    }
                    self.act_mut(pid, aid).set_succeeded();
                }
            }
            HitKind::WalkBurn { phase, mut move_dirdesc, walked_dist, move_direction, mut burn_timer } => match phase {
                BurnPhase::Walk => {
                    let mut walk_dist_diff = 0;
                    self.ped_move_to_dir(
                        pid,
                        elapsed,
                        &mut move_dirdesc,
                        move_direction,
                        -1,
                        -1,
                        Some(&mut walk_dist_diff),
                        true,
                    );
                    let walked_dist = walked_dist + walk_dist_diff;
                    let mut new_phase = BurnPhase::Walk;
                    let burnt = burn_timer.update(elapsed);
                    if burnt {
                        new_phase = BurnPhase::Dying;
                    }
                    self.set_hit_kind(
                        pid,
                        aid,
                        HitKind::WalkBurn { phase: new_phase, move_dirdesc, walked_dist, move_direction, burn_timer },
                    );
                    if burnt {
                        self.ped_take_damage(pid, &damage);
                        self.peds[pid.index()].play_dying_burn_animation(anim);
                        self.act_mut(pid, aid).set_waiting_for_animation();
                    }
                }
                BurnPhase::Dying => {
                    self.set_hit_kind(
                        pid,
                        aid,
                        HitKind::WalkBurn {
                            phase: BurnPhase::Dead,
                            move_dirdesc,
                            walked_dist,
                            move_direction,
                            burn_timer,
                        },
                    );
                    self.peds[pid.index()].play_smoke_burn_animation(anim);
                    self.act_mut(pid, aid).set_waiting_for_animation();
                }
                BurnPhase::Dead => {
                    self.ped_handle_death(pid, &damage, env);
                    self.peds[pid.index()].play_dead_burn_animation(anim);
                    self.act_mut(pid, aid).set_succeeded();
                }
            },
            HitKind::Persuaded => {
                if running {
                    match damage.d_owner.and_then(|o| o.as_ped()) {
                        Some(agent) => self.ped_handle_persuaded_by(pid, agent),
                        // C++ 以 static_cast 轉成 PedInstance*
                        None => {
                            log::error!(target: "PersuadedHitAction", "persuader of ped {} is not a ped", pid.index())
                        }
                    }
                    self.ped_leave_state(pid, PA_SM_HIT_BY_PERSUADOTRON, env);
                    self.act_mut(pid, aid).set_succeeded();
                }
            }
        }
    }

    // ---- UseWeaponAction ----

    fn uwa_mut(&mut self, pid: PedId) -> &mut UseWeaponAction {
        self.peds[pid.index()].use_weapon_action.as_mut().expect("行人沒有武器動作")
    }

    /// 行人移動中開槍時暫停目前動作（`pPed->currentAction()->suspend(pPed)`）。
    fn suspend_current_action_if_moving(&mut self, pid: PedId, env: &mut SimEnv<'_>) {
        if self.peds[pid.index()].movable.is_moving() {
            match self.peds[pid.index()].current_action {
                Some(cur) => {
                    self.movement_action_suspend(pid, cur, env);
                }
                // C++ 解參考空指標
                None => log::error!(target: "ShootAction", "ped {} is moving without current action", pid.index()),
            }
        }
    }

    /// 目前動作被暫停時恢復它。
    fn resume_current_action_if_suspended(&mut self, pid: PedId, env: &mut SimEnv<'_>) {
        if let Some(cur) = self.peds[pid.index()].current_action
            && self.peds[pid.index()].actions[cur].is_suspended()
        {
            self.movement_action_resume(pid, cur, env);
        }
    }

    /// 對應 `pUseWeaponAction_->execute(elapsed, pMission, this)`。回傳畫面是否需要更新。
    pub(crate) fn use_weapon_action_execute(&mut self, pid: PedId, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        let Some(u) = self.peds[pid.index()].use_weapon_action.clone() else { return false };
        let wid = u.weapon;
        match u.kind {
            UseWeaponKind::Shoot { aimed_at, time_to_wait } => {
                match u.status {
                    ActionStatus::NotStarted => {
                        // C++ 的 TODO：只在射擊方向與移動方向不同時才停下
                        self.suspend_current_action_if_moving(pid, env);
                        // 轉向目標並開槍
                        self.peds[pid.index()].base.set_direction_toward_position(&aimed_at);
                        let mut dmg = self.shoot_fill_damage_desc(pid, wid, &aimed_at);
                        self.weapon_play_sound(wid);
                        self.weapon_fire(wid, &mut dmg, elapsed, env);
                        self.ped_go_to_state(pid, PA_SM_FIRING, env);
                        // 等射擊動畫播完
                        self.uwa_mut(pid).status = ActionStatus::WaitForAnim;
                    }
                    ActionStatus::Running => {
                        // 射擊動畫播完了
                        self.ped_leave_state(pid, PA_SM_FIRING, env);
                        self.resume_current_action_if_suspended(pid, env);
                        // 過一段時間（裝填與反應時間）動作才結束
                        let t = self.peds[pid.index()].get_time_between_shoots(&self.weapons[wid.index()]);
                        let a = self.uwa_mut(pid);
                        if let UseWeaponKind::Shoot { time_to_wait, .. } = &mut a.kind {
                            *time_to_wait = t;
                        }
                        a.status = ActionStatus::WaitForTime;
                    }
                    ActionStatus::WaitForTime => {
                        // C++ int -= uint32_t：以無號數相減後轉回 int
                        let t = time_to_wait.wrapping_sub(elapsed as i32);
                        let a = self.uwa_mut(pid);
                        if let UseWeaponKind::Shoot { time_to_wait, .. } = &mut a.kind {
                            *time_to_wait = t;
                        }
                        if t <= 0 {
                            a.status = ActionStatus::Succeeded;
                        }
                    }
                    _ => {}
                }
                true
            }
            UseWeaponKind::AutomaticShoot { aimed_at, time_to_wait, mut fire_rate_timer } => {
                let mut first_time = false;
                let mut status = u.status;
                if status == ActionStatus::NotStarted {
                    self.uwa_mut(pid).set_running();
                    status = ActionStatus::Running;
                    self.ped_go_to_state(pid, PA_SM_FIRING, env);
                    // 移動中開槍時停下（C++ 的 TODO：只在方向不同時才停）
                    self.suspend_current_action_if_moving(pid, env);
                    self.weapons[wid.index()].base.set_direction(0);
                    first_time = true;
                }
                if status == ActionStatus::Running {
                    if self.peds[pid.index()].shootable.is_dead() || self.weapons[wid.index()].ammo_remaining() == 0 {
                        self.use_weapon_action_stop(pid, env);
                    } else {
                        let fire = first_time || fire_rate_timer.update(elapsed);
                        if let UseWeaponKind::AutomaticShoot { fire_rate_timer: t, .. } = &mut self.uwa_mut(pid).kind {
                            *t = fire_rate_timer;
                        }
                        if fire {
                            self.peds[pid.index()].base.set_direction_toward_position(&aimed_at);
                            let mut dmg = self.shoot_fill_damage_desc(pid, wid, &aimed_at);
                            self.weapon_play_sound(wid);
                            self.weapon_fire(wid, &mut dmg, elapsed, env);
                        }
                    }
                } else if status == ActionStatus::WaitForTime {
                    let t = time_to_wait.wrapping_sub(elapsed as i32);
                    let a = self.uwa_mut(pid);
                    if let UseWeaponKind::AutomaticShoot { time_to_wait, .. } = &mut a.kind {
                        *time_to_wait = t;
                    }
                    if t <= 0 {
                        a.status = ActionStatus::Succeeded;
                    }
                }
                true
            }
            UseWeaponKind::UseMedikit { time_to_wait } => {
                let mut update = false;
                if u.status == ActionStatus::NotStarted {
                    // 設定動作結束前的等待時間
                    let t = self.peds[pid.index()].get_time_between_shoots(&self.weapons[wid.index()]);
                    let a = self.uwa_mut(pid);
                    a.status = ActionStatus::WaitForTime;
                    a.kind = UseWeaponKind::UseMedikit { time_to_wait: t };
                    if !self.weapons[wid.index()].is_instance_of(WeaponType::MediKit) {
                        self.uwa_mut(pid).status = ActionStatus::Failed;
                    } else {
                        self.weapon_play_sound(wid);
                        let mut dmg = DamageToInflict { d_owner: Some(ObjRef::Ped(pid)), ..Default::default() };
                        self.weapon_fire(wid, &mut dmg, elapsed, env);
                        update = true;
                    }
                } else if u.status == ActionStatus::WaitForTime {
                    let t = time_to_wait.wrapping_sub(elapsed as i32);
                    let a = self.uwa_mut(pid);
                    a.kind = UseWeaponKind::UseMedikit { time_to_wait: t };
                    if t <= 0 {
                        a.status = ActionStatus::Succeeded;
                        update = true;
                    }
                }
                update
            }
            UseWeaponKind::UseEnergyShield => {
                if u.status == ActionStatus::NotStarted {
                    self.uwa_mut(pid).status = ActionStatus::Running;
                    if !self.weapons[wid.index()].is_instance_of(WeaponType::EnergyShield) {
                        self.uwa_mut(pid).status = ActionStatus::Failed;
                        return false;
                    }
                    // C++ 註解掉了 playSound()
                    let mut dmg = DamageToInflict::default();
                    self.weapon_fire(wid, &mut dmg, elapsed, env);
                } else if u.status == ActionStatus::Running
                    && self.weapons[wid.index()].consume_ammo_for_energy_shield(elapsed)
                {
                    // 沒有彈藥了
                    self.peds[pid.index()].set_energy_activated(false);
                    self.uwa_mut(pid).status = ActionStatus::Succeeded;
                }
                true
            }
        }
    }

    /// 對應虛擬函式 `UseWeaponAction::stop()`：`ShootAction`、`UseMedikitAction` 不做事。
    /// `AutomaticShootAction` 與 `UseEnergyShieldAction` 以武器的持有者（`pWeapon_->owner()`）為對象，同 C++。
    pub(crate) fn use_weapon_action_stop(&mut self, pid: PedId, env: &mut SimEnv<'_>) {
        let Some(u) = self.peds[pid.index()].use_weapon_action.as_ref() else { return };
        if u.status != ActionStatus::Running {
            return;
        }
        let wid = u.weapon;
        let is_auto = matches!(u.kind, UseWeaponKind::AutomaticShoot { .. });
        let is_shield = matches!(u.kind, UseWeaponKind::UseEnergyShield);
        if !is_auto && !is_shield {
            return;
        }
        let Some(owner) = self.weapons[wid.index()].owner() else {
            // C++ 解參考空指標
            log::error!(target: "UseWeaponAction", "stop: weapon {} has no owner", wid.index());
            return;
        };
        if is_auto {
            // 射擊動畫結束
            self.ped_leave_state(owner, PA_SM_FIRING, env);
            // 目前的移動動作被我們暫停時恢復它；不只走路，也包括敵方 AI 的 FireWeaponAction
            self.resume_current_action_if_suspended(owner, env);
            // 過一段時間（裝填與反應時間）動作才結束
            let t = self.peds[owner.index()].get_time_between_shoots(&self.weapons[wid.index()]);
            let a = self.uwa_mut(pid);
            if let UseWeaponKind::AutomaticShoot { time_to_wait, .. } = &mut a.kind {
                *time_to_wait = t;
            }
            a.status = ActionStatus::WaitForTime;
        } else {
            self.peds[owner.index()].set_energy_activated(false);
            self.uwa_mut(pid).status = ActionStatus::Succeeded;
        }
    }

    /// `ShootAction::fillDamageDesc`：射擊的傷害描述。火焰槍的起點在射手半身高、依面向往前偏移。
    fn shoot_fill_damage_desc(&self, pid: PedId, wid: WeaponId, aimed_at: &WorldPoint) -> DamageToInflict {
        let w = &self.weapons[wid.index()];
        let shooter = &self.peds[pid.index()];
        let class = w.get_class();
        let mut dmg = DamageToInflict {
            weapon: Some(wid),
            dtype: class.dmg_type(),
            dvalue: class.damage_per_shot(),
            range: f64::from(class.range()),
            d_owner: Some(ObjRef::Ped(pid)),
            aimed_loc_w: *aimed_at,
            origin_loc_w: WorldPoint::from_tile_point(shooter.base.position()),
            ..Default::default()
        };
        if w.is_instance_of(WeaponType::Flamer) {
            // 武器在射手一半高的位置
            let o = &mut dmg.origin_loc_w;
            o.z += shooter.base.size_z() >> 1;
            match shooter.base.get_discrete_direction(8) {
                0 => o.y += 200,
                1 => {
                    o.x += 100;
                    o.y += 100;
                }
                2 => o.x += 200,
                3 => {
                    o.x += 130;
                    o.y -= 120;
                }
                4 => o.y -= 200,
                5 => {
                    o.x -= 100;
                    o.y -= 100;
                }
                6 => o.x -= 200,
                7 => {
                    o.x -= 130;
                    o.y += 120;
                }
                _ => {}
            }
        }
        dmg
    }

    /// `Weapon::dmgType() & mask`：傷害種類是否在遮罩內。
    pub(crate) fn dmg_type_in(t: DamageType, mask: u32) -> bool {
        (t.bits() & mask) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_links_and_reuses_ids() {
        let mut a = ActionArena::new();
        let w = a.alloc(MovementAction::walk(TilePoint::new(1, 2, 3)));
        let e = a.alloc(MovementAction::escape());
        a.link(w, Some(e));
        assert_eq!(a[e].previous, Some(w));
        assert_eq!(a.last_of_chain(w), e);
        assert_eq!(a.chain(Some(w)), vec![w, e]);
        a.free(e);
        assert_eq!(a.len(), 1);
        let t = a.alloc(MovementAction::wait(WaitType::Time, 7000));
        assert_eq!(t, e);
        assert_eq!(a[t].action_type, ActionType::Wait);
        assert!(a[t].is_exclusive && a[t].can_exec_in_vehicle);
        assert_eq!(a[w].target_state, PA_SM_WALKING);
    }

    #[test]
    fn constructors_match_cpp_flags() {
        let p = PedId(3);
        let w = WeaponId(1);
        let cases = [
            (MovementAction::follow(p), ActionType::Follow, false, false, PA_SM_WALKING),
            (MovementAction::follow_to_shoot(p), ActionType::FollowToShoot, false, false, PA_SM_WALKING),
            (MovementAction::putdown_weapon(0), ActionType::Drop, true, false, PA_SM_PUT_DOWN),
            (MovementAction::pickup_weapon(w), ActionType::PickUp, true, false, PA_SM_PICK_UP),
            (MovementAction::wait_before_shooting(p), ActionType::WaitShoot, true, false, PA_SM_NONE),
            (MovementAction::fire_weapon(p), ActionType::Fire, false, false, PA_SM_NONE),
            (
                MovementAction::hit(HitKind::Recoil, &DamageToInflict::default()),
                ActionType::Hit,
                false,
                false,
                PA_SM_NONE,
            ),
        ];
        for (a, t, excl, veh, ts) in cases {
            assert_eq!(
                (a.action_type, a.is_exclusive, a.can_exec_in_vehicle, a.target_state),
                (t, excl, veh, ts),
                "{:?}",
                a.kind
            );
            assert!(!a.warn_behaviour);
        }
        assert!(MovementAction::hit(HitKind::Persuaded, &DamageToInflict::default()).warn_behaviour);
        let d = DamageToInflict { range: 5.0, ddir: 3, dvalue: 7, ..Default::default() };
        let MovementActionKind::Hit { damage, .. } = MovementAction::hit(HitKind::FallDead, &d).kind else { panic!() };
        // range、ddir 不複製
        assert_eq!((damage.range, damage.ddir, damage.dvalue), (0.0, 0, 7));
        let s = UseWeaponAction::automatic_shoot(WorldPoint::new(1, 2, 3), w, 100);
        assert_eq!(s.action_type, ActionType::Shoot);
        assert_eq!(UseWeaponAction::use_medikit(w).action_type, ActionType::Undefined);
    }

    #[test]
    fn fill_damage_desc_offsets_flamer_origin_by_direction() {
        use crate::model::id_counters::IdCounters;
        use crate::model::ped::PedInstance;
        use crate::model::test_support::{test_ctx_en, tiny_mission, weapon};
        use crate::model::weapon::WeaponInstance;

        let ctx = test_ctx_en();
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let pid = m.add_ped(PedInstance::new(0, PedType::Agent, true, 256));
        m.ped_mut(pid).base.set_position(1, 1, 0, 128, 128, 0);
        let origin = WorldPoint::from_tile_point(m.ped(pid).base.position());
        let aimed = WorldPoint::new(10, 20, 30);
        let pistol = m.add_weapon_instance(WeaponInstance::create_instance(
            &weapon(&ctx, WeaponType::Pistol),
            -1,
            &mut counters,
        ));
        let d = m.shoot_fill_damage_desc(pid, pistol, &aimed);
        let c = m.weapon(pistol).get_class().clone();
        assert_eq!((d.dtype, d.dvalue, d.range), (c.dmg_type(), c.damage_per_shot(), f64::from(c.range())));
        assert_eq!(
            (d.d_owner, d.weapon, d.aimed_loc_w, d.origin_loc_w),
            (Some(ObjRef::Ped(pid)), Some(pistol), aimed, origin)
        );

        let flamer = m.add_weapon_instance(WeaponInstance::create_instance(
            &weapon(&ctx, WeaponType::Flamer),
            -1,
            &mut counters,
        ));
        let half = m.ped(pid).base.size_z() >> 1;
        let expected = [(0, 200), (100, 100), (200, 0), (130, -120), (0, -200), (-100, -100), (-200, 0), (-130, 120)];
        for (dir8, (dx, dy)) in expected.into_iter().enumerate() {
            m.ped_mut(pid).base.set_direction(dir8 as i32 * 32);
            assert_eq!(m.ped(pid).base.get_discrete_direction(8), dir8 as u8);
            let d = m.shoot_fill_damage_desc(pid, flamer, &aimed);
            assert_eq!(d.origin_loc_w, WorldPoint::new(origin.x + dx, origin.y + dy, origin.z + half), "{dir8}");
        }
    }
}
