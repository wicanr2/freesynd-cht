// SPDX-License-Identifier: GPL-3.0-or-later
//! 行人動作的占位型別，對應 C++ `ia/actions.h` 的類別階層。`execute`、`suspend`、`resume` 等邏輯由
//! kernel-sim 第二段移植，移植完成時在本檔加上 `actions.h`、`actions.cpp` 的來源行。
//!
//! C++ 以雙向鏈結的 `MovementAction*` 串成動作鏈，`currentAction_`、`defaultAction_`、`altAction_` 指向同一批節點。
//! Rust 版把每個行人的節點放進 [`ActionArena`]，以 [`ActionId`] 互相連結：
//!
//! | C++ | Rust |
//! |---|---|
//! | `new XxxAction(...)` | `arena.alloc(MovementAction::xxx(...))` |
//! | `delete pAction` | `arena.free(id)` |
//! | `pAction->next()`、`previous()` | `arena[id].next`、`arena[id].previous` |
//! | `pAction->link(pNext)` | `arena.link(id, Some(next))` |
//! | 子類別（`WalkAction`、`TriggerAction`…） | [`MovementActionKind`] 的變體，欄位同 C++ 成員 |
//!
//! 釋放的節點編號會被重用。C++ 留著已刪除節點的指標是懸置指標，Rust 留著舊的 `ActionId` 則會指到別的節點，兩者都是錯誤用法。
//!
//! 載入任務時用到的動作（`MissionManager::createScriptedActionsForPed`）已有建構函式，數值照 C++ 建構子。

use std::ops::{Index, IndexMut};

use fs_utils::misc::timer::Timer;

use crate::model::damage::DamageToInflict;
use crate::model::ids::{PedId, VehicleId, WeaponId};
use crate::model::path::DirMoveType;
use crate::model::ped::{PA_SM_NONE, PA_SM_WALKING};
use crate::model::position::{TilePoint, WorldPoint};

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

/// `HitAction` 的子類別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitKind {
    FallDead,
    Recoil,
    Laser,
    WalkBurn,
    Persuaded,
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
    /// `FireWeaponAction`
    FireWeapon { target: PedId, shoot_type: u8 },
    /// `HitAction` 與其子類別。`WalkBurnHitAction` 的燃燒階段等欄位由第二段補上。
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
    pub fn new(kind: MovementActionKind, action_type: ActionType, is_exclusive: bool, can_exec_in_vehicle: bool) -> MovementAction {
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
        MovementAction::new(MovementActionKind::ReplaceCurrent { target_action }, ActionType::ReplaceCurrent, false, true)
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
        MovementAction::new(MovementActionKind::Wait { wait_type, wait_timer: Timer::new(duration) }, ActionType::Wait, true, true)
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

    pub fn set_succeeded(&mut self) {
        self.status = ActionStatus::Succeeded;
    }

    pub fn set_failed(&mut self) {
        self.status = ActionStatus::Failed;
    }

    /// 對應 `Action::reset()`。子類別的覆寫由第二段補上。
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

/// `UseWeaponAction` 各子類別的資料。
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
    pub fn is_finished(&self) -> bool {
        self.status == ActionStatus::Succeeded || self.status == ActionStatus::Failed
    }

    pub fn is_waiting_for_animation(&self) -> bool {
        self.status == ActionStatus::WaitForAnim
    }

    pub fn set_running(&mut self) {
        self.status = ActionStatus::Running;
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
}
