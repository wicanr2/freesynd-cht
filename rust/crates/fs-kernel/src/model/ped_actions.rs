// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 FreeSynd `kernel/src/model/pedactions.cpp` 的一部分：行人動作鏈的管理。
//!
//! 已有的部分是載入任務與上下車需要的鏈結操作（`addMovementAction`、`addToDefaultActions`、`addToAltActions`、
//! `destroyAllActions`、`destroyUseWeaponAction`、`resetActions`、`setCurrentActionWithSource`、`addActionWalk`、
//! `createActionEnterVehicle`、`addActionDriveVehicle`）。動作的執行（`executeAction`、`executeUseWeaponAction`）、
//! 受擊與射擊動作（`insertHitAction`、`addActionShootAt` 等）由 kernel-sim 第二段移植，完成時在本檔加上 `pedactions.cpp` 的來源行。
//!
//! C++ 的 `currentAction_` 等指標改成 `PedInstance::actions` 內的 [`ActionId`]，見 `ia/actions.rs`。

use crate::ia::actions::{ActionId, ActionSource, MovementAction};
use crate::model::ids::{PedId, VehicleId, WeaponId};
use crate::model::position::TilePoint;

use super::mission::{Mission, SimEnv};

impl Mission {
    /// 對應 `addMovementAction(pActionToAdd, appendAction)`。
    ///
    /// 沒有目前動作時直接設為目前動作；`append_action` 時接在鏈尾；否則暫停目前動作並以新動作取代，
    /// 目前動作不能暫停時插入 `ReplaceCurrentAction` 延後取代。
    pub fn ped_add_movement_action(&mut self, pid: PedId, action: Option<ActionId>, append_action: bool, env: &mut SimEnv<'_>) {
        let Some(new_action) = action else { return };
        let Some(cur) = self.peds[pid.index()].current_action else {
            self.peds[pid.index()].current_action = Some(new_action);
            return;
        };
        if append_action {
            let p = &mut self.peds[pid.index()];
            let last = p.actions.last_of_chain(cur);
            p.actions.link(last, Some(new_action));
        } else if self.ped_action_suspend(pid, cur, env) {
            self.ped_destroy_all_actions(pid, false);
            self.peds[pid.index()].current_action = Some(new_action);
        } else {
            let p = &mut self.peds[pid.index()];
            let replace = p.actions.alloc(MovementAction::replace_current(new_action));
            p.actions.insert_next(cur, replace);
        }
    }

    /// 對應 `addToDefaultActions(pToAdd)`：接在預設動作鏈的尾端，新加入的節點來源都設為預設。
    pub fn ped_add_to_default_actions(&mut self, pid: PedId, to_add: ActionId) {
        let p = &mut self.peds[pid.index()];
        match p.default_action {
            None => p.default_action = Some(to_add),
            Some(head) => {
                let last = p.actions.last_of_chain(head);
                p.actions.link(last, Some(to_add));
            }
        }
        for a in p.actions.chain(Some(to_add)) {
            p.actions[a].source = ActionSource::Default;
        }
    }

    /// 對應 `addToAltActions(pToAdd)`。
    pub fn ped_add_to_alt_actions(&mut self, pid: PedId, to_add: ActionId) {
        let p = &mut self.peds[pid.index()];
        match p.alt_action {
            None => p.alt_action = Some(to_add),
            Some(head) => {
                let last = p.actions.last_of_chain(head);
                p.actions.link(last, Some(to_add));
            }
        }
        for a in p.actions.chain(Some(to_add)) {
            p.actions[a].source = ActionSource::Alt;
        }
    }

    /// 對應 `destroyAllActions(includeScripted = true)`：刪除目前鏈上的臨時動作；`include_scripted` 時連預設與替代動作一起刪除。
    pub fn ped_destroy_all_actions(&mut self, pid: PedId, include_scripted: bool) {
        let p = &mut self.peds[pid.index()];
        while let Some(cur) = p.current_action {
            let next = p.actions[cur].next;
            if p.actions[cur].source == ActionSource::NotScripted {
                p.actions.remove_and_join_chain(cur);
                p.actions.free(cur);
            }
            p.current_action = next;
        }
        if include_scripted {
            while let Some(d) = p.default_action {
                let next = p.actions[d].next;
                p.actions.unlink_next(d);
                p.actions.free(d);
                p.default_action = next;
            }
            while let Some(a) = p.alt_action {
                let next = p.actions[a].next;
                p.actions.unlink_next(a);
                p.actions.free(a);
                p.alt_action = next;
            }
        }
    }

    /// 對應 `destroyUseWeaponAction()`。
    pub fn ped_destroy_use_weapon_action(&mut self, pid: PedId) {
        self.peds[pid.index()].use_weapon_action = None;
    }

    /// 對應 `resetActions(source)`：以預設或替代動作鏈為目前動作，並重設鏈上每個動作。
    pub fn ped_reset_actions(&mut self, pid: PedId, source: ActionSource) {
        let p = &mut self.peds[pid.index()];
        p.current_action = if source == ActionSource::Default { p.default_action } else { p.alt_action };
        for a in p.actions.chain(p.current_action) {
            p.actions[a].reset();
        }
    }

    /// 對應 `setCurrentActionWithSource(source)`。
    pub fn ped_set_current_action_with_source(&mut self, pid: PedId, source: ActionSource, env: &mut SimEnv<'_>) {
        let Some(cur) = self.peds[pid.index()].current_action else {
            self.ped_reset_actions(pid, source);
            return;
        };
        let action = self.peds[pid.index()].actions.alloc(MovementAction::reset_scripted(source));
        if self.ped_action_suspend(pid, cur, env) {
            let p = &mut self.peds[pid.index()];
            p.actions.insert_previous(cur, action);
            p.current_action = Some(action);
        } else {
            self.peds[pid.index()].actions.insert_next(cur, action);
        }
    }

    /// 對應 `addActionWalk(destPosT, appendAction)`。
    pub fn ped_add_action_walk(&mut self, pid: PedId, dest_pos_t: &TilePoint, append_action: bool, env: &mut SimEnv<'_>) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::walk(*dest_pos_t));
        self.ped_add_movement_action(pid, Some(a), append_action, env);
    }

    /// 對應 `createActionEnterVehicle(pVehicle)`：先走到車子的位置，再上車。回傳鏈頭。
    pub fn ped_create_action_enter_vehicle(&mut self, pid: PedId, vehicle: VehicleId) -> ActionId {
        let pos = *self.vehicles[vehicle.index()].base.position();
        let p = &mut self.peds[pid.index()];
        let walk = p.actions.alloc(MovementAction::walk(pos));
        let enter = p.actions.alloc(MovementAction::enter_vehicle(vehicle));
        p.actions.link(walk, Some(enter));
        walk
    }

    /// 對應 `addActionDriveVehicle(pVehicle, destination, appendAction)`。
    pub fn ped_add_action_drive_vehicle(&mut self, pid: PedId, vehicle: VehicleId, destination: &TilePoint, append_action: bool, env: &mut SimEnv<'_>) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::drive_vehicle(vehicle, *destination));
        self.ped_add_movement_action(pid, Some(a), append_action, env);
    }

    /// `addToDefaultActions(new WalkToDirectionAction())`：被逐出車外的駕駛改為往前走。
    pub fn ped_add_to_default_actions_walk_to_direction(&mut self, pid: PedId) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::walk_to_direction());
        self.ped_add_to_default_actions(pid, a);
    }

    // ---- kernel-sim 第二段（行人動作）的空殼 ----

    /// 對應虛擬函式 `MovementAction::suspend(pPed)`：可以暫停時回傳 `true`。
    pub fn ped_action_suspend(&mut self, _pid: PedId, _action: ActionId, _env: &mut SimEnv<'_>) -> bool {
        unimplemented!("kernel-sim 第二段：行人動作")
    }

    /// 對應 `addActionUseMedikit(pMedikit)`。
    pub fn ped_add_action_use_medikit(&mut self, _pid: PedId, _medikit: WeaponId, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：行人動作")
    }

    /// 對應 `addActionUseEnergyShield(pEnergyShield)`。
    pub fn ped_add_action_use_energy_shield(&mut self, _pid: PedId, _shield: WeaponId, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：行人動作")
    }
}

#[cfg(test)]
mod tests {
    use fs_engine::gfx::animation_manager::AnimationManager;

    use super::*;
    use crate::ia::actions::MovementActionKind;
    use crate::model::id_counters::IdCounters;
    use crate::model::ped::{PedInstance, PedType};
    use crate::model::test_support::tiny_mission;

    #[test]
    fn default_actions_chain_and_destroy() {
        let anim = AnimationManager::new();
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let pid = m.add_ped(PedInstance::new(9, PedType::Civilian, false, 128));
        let a = m.ped_mut(pid).actions_mut().alloc(MovementAction::walk(TilePoint::new(1, 1, 0)));
        let b = m.ped_mut(pid).actions_mut().alloc(MovementAction::escape());
        m.ped_mut(pid).actions_mut().link(a, Some(b));
        m.ped_add_to_default_actions(pid, a);
        m.ped_add_to_default_actions_walk_to_direction(pid);
        let p = m.ped(pid);
        let chain = p.actions().chain(p.default_action());
        assert_eq!(chain.len(), 3);
        assert!(chain.iter().all(|c| p.actions()[*c].source == ActionSource::Default));
        assert!(matches!(p.actions()[chain[2]].kind, MovementActionKind::WalkToDirection { .. }));

        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        let head = m.ped(pid).default_action();
        m.ped_add_movement_action(pid, head, false, &mut env);
        assert_eq!(m.ped(pid).current_action(), Some(a));

        // 臨時動作接在目前的鏈尾
        m.ped_add_action_walk(pid, &TilePoint::new(2, 2, 0), true, &mut env);
        let p = m.ped(pid);
        let cur_chain = p.actions().chain(p.current_action());
        assert_eq!(cur_chain.len(), 4);
        assert_eq!(p.actions()[cur_chain[3]].source, ActionSource::NotScripted);

        // 只刪臨時動作：預設鏈恢復原狀
        m.ped_destroy_all_actions(pid, false);
        let p = m.ped(pid);
        assert_eq!(p.current_action(), None);
        assert_eq!(p.actions().chain(p.default_action()), chain);

        m.ped_reset_actions(pid, ActionSource::Default);
        assert_eq!(m.ped(pid).current_action(), Some(a));
        m.ped_destroy_all_actions(pid, true);
        let p = m.ped(pid);
        assert_eq!((p.current_action(), p.default_action(), p.alt_action()), (None, None, None));
        // 節點全部回收，下一次配置重用
        let n = m.ped_mut(pid).actions_mut().alloc(MovementAction::escape());
        assert!(n.0 < 4);
    }

    #[test]
    fn enter_vehicle_walks_to_vehicle_first() {
        let mut m = tiny_mission();
        let pid = m.add_ped(PedInstance::new(9, PedType::Civilian, false, 128));
        let mut car = crate::model::vehicle::Vehicle::new_generic_car(0, 1, 1024);
        car.base.set_position(2, 1, 0, 10, 20, 0);
        let vid = m.add_vehicle(car);
        let a = m.ped_create_action_enter_vehicle(pid, vid);
        let p = m.ped(pid);
        let chain = p.actions().chain(Some(a));
        assert_eq!(chain.len(), 2);
        assert!(matches!(p.actions()[chain[0]].kind, MovementActionKind::Walk { dest_loc_t } if dest_loc_t == TilePoint::with_offset(2, 1, 0, 10, 20, 0)));
        assert!(matches!(p.actions()[chain[1]].kind, MovementActionKind::EnterVehicle { vehicle } if vehicle == vid));
    }
}
