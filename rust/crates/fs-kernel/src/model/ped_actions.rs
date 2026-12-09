// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/src/model/pedactions.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 行人動作鏈的管理與執行。C++ 的 `currentAction_` 等指標改成 `PedInstance::actions` 內的 [`ActionId`]，見 `ia/actions.rs`。
//!
//! 與 C++ 的差異：
//!
//! - `destroyUseWeaponAction` 呼叫 `leaveState` 要用到動畫管理器，所以多一個 `env` 參數。
//! - `addActionShootAt` 依序通知被說服者開槍；C++ 的 `std::set<PedInstance *>` 以指標位址排序，Rust 以行人編號排序。
//!   這段不用亂數，每個被說服者的動作也各自獨立，順序不影響結果。

use crate::ia::actions::{
    ActionId, ActionSource, ActionStatus, ActionType, HitKind, MovementAction, MovementActionKind,
    SHOOT_ACTION_AUTOMATIC_SHOOT, SHOOT_ACTION_NOT_ADDED, SHOOT_ACTION_SINGLE_SHOOT, UseWeaponAction,
};
use crate::ia::behaviour::{BehaviourEventCtx, BehaviourEventType};
use crate::model::damage::{DamageToInflict, DamageType};
use crate::model::game_mod::{ModType, ModVersion};
use crate::model::ids::{ObjRef, PedId, VehicleId, WeaponId};
use crate::model::ped::{PA_SM_FIRING, PA_SM_HIT};
use crate::model::position::{TilePoint, WorldPoint};

use super::mission::{Mission, SimEnv};

impl Mission {
    /// 對應 `addMovementAction(pActionToAdd, appendAction)`。
    ///
    /// 沒有目前動作時直接設為目前動作；`append_action` 時接在鏈尾；否則暫停目前動作並以新動作取代，
    /// 目前動作不能暫停時插入 `ReplaceCurrentAction` 延後取代。
    pub fn ped_add_movement_action(
        &mut self,
        pid: PedId,
        action: Option<ActionId>,
        append_action: bool,
        env: &mut SimEnv<'_>,
    ) {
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

    /// 對應 `destroyUseWeaponAction()`：刪除前先離開射擊狀態，平常這一步在動作的 `stop()` 或 `execute()` 內完成。
    pub fn ped_destroy_use_weapon_action(&mut self, pid: PedId, env: &mut SimEnv<'_>) {
        if self.peds[pid.index()].use_weapon_action.is_some() {
            self.ped_leave_state(pid, PA_SM_FIRING, env);
            self.peds[pid.index()].use_weapon_action = None;
        }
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
    pub fn ped_add_action_walk(
        &mut self,
        pid: PedId,
        dest_pos_t: &TilePoint,
        append_action: bool,
        env: &mut SimEnv<'_>,
    ) {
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
    pub fn ped_add_action_drive_vehicle(
        &mut self,
        pid: PedId,
        vehicle: VehicleId,
        destination: &TilePoint,
        append_action: bool,
        env: &mut SimEnv<'_>,
    ) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::drive_vehicle(vehicle, *destination));
        self.ped_add_movement_action(pid, Some(a), append_action, env);
    }

    /// `addToDefaultActions(new WalkToDirectionAction())`：被逐出車外的駕駛改為往前走。
    pub fn ped_add_to_default_actions_walk_to_direction(&mut self, pid: PedId) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::walk_to_direction());
        self.ped_add_to_default_actions(pid, a);
    }

    /// 對應虛擬函式 `MovementAction::suspend(pPed)`：可以暫停時回傳 `true`。
    pub fn ped_action_suspend(&mut self, pid: PedId, action: ActionId, env: &mut SimEnv<'_>) -> bool {
        self.movement_action_suspend(pid, action, env)
    }

    /// 對應 `addActionUseMedikit(pMedikit)`：不檢查是否已有武器動作，同 C++。
    pub fn ped_add_action_use_medikit(&mut self, pid: PedId, medikit: WeaponId, _env: &mut SimEnv<'_>) {
        self.peds[pid.index()].use_weapon_action = Some(UseWeaponAction::use_medikit(medikit));
    }

    /// 對應 `addActionUseEnergyShield(pEnergyShield)`。
    pub fn ped_add_action_use_energy_shield(&mut self, pid: PedId, shield: WeaponId, _env: &mut SimEnv<'_>) {
        self.peds[pid.index()].use_weapon_action = Some(UseWeaponAction::use_energy_shield(shield));
    }

    /// 對應 `canTakeAction(type)`：目前只有受擊動作會檢查，活著且不在受擊硬直中才能受擊。
    pub fn ped_can_take_action(&self, pid: PedId, action_type: ActionType) -> bool {
        let p = &self.peds[pid.index()];
        action_type == ActionType::Hit && p.shootable.is_alive() && !p.is_state(PA_SM_HIT)
    }

    /// 對應 `executeAction(elapsed, pMission)`：盡量往前執行動作鏈。回傳畫面是否需要更新。
    pub(crate) fn ped_execute_action(&mut self, pid: PedId, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        let mut updated = false;
        while let Some(cur) = self.peds[pid.index()].current_action {
            if !self.peds[pid.index()].actions[cur].is_suspended() {
                updated |= self.movement_action_execute(pid, cur, elapsed, env);
            }
            // 執行中可能換了目前動作（例如受擊插入），以下沿用 C++ 重新讀 currentAction_ 的寫法
            let Some(cur) = self.peds[pid.index()].current_action else { break };
            let a = &self.peds[pid.index()].actions[cur];
            if a.is_finished() {
                if self.peds[pid.index()].shootable.health() == 0 {
                    // 行人可能在受擊動作中死亡
                    self.ped_destroy_all_actions(pid, true);
                    self.ped_destroy_use_weapon_action(pid, env);
                } else {
                    let warn_behaviour = a.warn_behaviour;
                    let action_type = a.action_type;
                    // 目前動作結束，換下一個
                    let next = a.next;
                    if a.source == ActionSource::NotScripted {
                        let p = &mut self.peds[pid.index()];
                        p.actions.remove_and_join_chain(cur);
                        p.actions.free(cur);
                        p.current_action = None;
                    }
                    if warn_behaviour {
                        self.ped_handle_behaviour_event(
                            pid,
                            BehaviourEventType::ActionEnded,
                            BehaviourEventCtx::ActionType(action_type),
                            env,
                        );
                    }
                    // 下一個動作被暫停過就恢復它
                    if let Some(n) = next
                        && self.peds[pid.index()].actions[n].is_suspended()
                    {
                        self.movement_action_resume(pid, n, env);
                    }
                    self.peds[pid.index()].current_action = next;
                }
            } else if a.action_type == ActionType::Reset {
                let MovementActionKind::ResetScripted { source_to_reset } = a.kind else {
                    unreachable!("kActTypeReset 一定是 ResetScriptedAction")
                };
                if a.source == ActionSource::NotScripted {
                    let p = &mut self.peds[pid.index()];
                    p.actions.remove_and_join_chain(cur);
                    p.actions.free(cur);
                }
                self.ped_reset_actions(pid, source_to_reset);
                break;
            } else if a.action_type == ActionType::ReplaceCurrent {
                let MovementActionKind::ReplaceCurrent { target_action } = a.kind else {
                    unreachable!("kActTypeReplaceCurrent 一定是 ReplaceCurrentAction")
                };
                self.ped_destroy_all_actions(pid, false);
                self.peds[pid.index()].current_action = Some(target_action);
                break;
            } else {
                // 目前動作還在執行，下一個 tick 再繼續
                break;
            }
        }
        updated
    }

    /// 對應 `executeUseWeaponAction(elapsed, pMission)`：執行武器動作，結束後刪除；選取的武器沒彈藥時換武器。
    pub(crate) fn ped_execute_use_weapon_action(&mut self, pid: PedId, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        let mut updated = false;
        if self.peds[pid.index()].use_weapon_action.is_some() {
            updated |= self.use_weapon_action_execute(pid, elapsed, env);
            if self.peds[pid.index()].use_weapon_action.as_ref().is_some_and(UseWeaponAction::is_finished) {
                self.peds[pid.index()].use_weapon_action = None;
                if let Some(w) = self.peds[pid.index()].selected_weapon
                    && self.weapons[w.index()].ammo_remaining() == 0
                {
                    self.ped_handle_selected_weapon_has_no_ammo(pid, env);
                }
            }
        }
        updated
    }

    /// 對應 `addActionFollowPed(pPed)`。
    pub fn ped_add_action_follow_ped(&mut self, pid: PedId, target: PedId, env: &mut SimEnv<'_>) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::follow(target));
        self.ped_add_movement_action(pid, Some(a), false, env);
    }

    /// 對應 `setNewOwner(pNewOwner)`：原主人死亡時改跟新主人。
    pub fn ped_set_new_owner(&mut self, pid: PedId, new_owner: PedId) {
        self.ped_add_persuaded(new_owner, pid);
        let p = &mut self.peds[pid.index()];
        p.owner = Some(new_owner);
        // 跟隨新主人
        if let Some(d) = p.default_action
            && p.actions[d].action_type == ActionType::Follow
            && let MovementActionKind::Follow { target, .. } = &mut p.actions[d].kind
        {
            *target = new_owner;
        }
    }

    /// 對應 `addActionPutdown(weaponIndex, appendAction)`。
    pub fn ped_add_action_putdown(&mut self, pid: PedId, weapon_index: u8, append_action: bool, env: &mut SimEnv<'_>) {
        let a = self.peds[pid.index()].actions.alloc(MovementAction::putdown_weapon(weapon_index));
        self.ped_add_movement_action(pid, Some(a), append_action, env);
    }

    /// 對應 `createActionPickup(pWeapon)`：先走到武器的位置，再撿起來。回傳鏈頭。
    pub fn ped_create_action_pickup(&mut self, pid: PedId, weapon: WeaponId) -> ActionId {
        let pos = *self.weapons[weapon.index()].base.position();
        let p = &mut self.peds[pid.index()];
        let walk = p.actions.alloc(MovementAction::walk(pos));
        let pick = p.actions.alloc(MovementAction::pickup_weapon(weapon));
        p.actions.link(walk, Some(pick));
        walk
    }

    /// 對應 `insertHitAction(d)`：依傷害種類建立受擊動作，放在動作鏈最前面，並暫停目前動作。
    pub fn ped_insert_hit_action(&mut self, pid: PedId, d: &DamageToInflict, env: &mut SimEnv<'_>) {
        let hit_kind = if d.d_owner == Some(ObjRef::Ped(pid)) {
            // 自殺
            if d.dtype == DamageType::Bullet {
                // 立刻死亡
                Some(HitKind::FallDead)
            } else {
                // 爆炸：邊走邊燒
                Some(HitKind::walk_burn())
            }
        } else if d.dtype == DamageType::Explosion {
            if self.peds[pid.index()].mods.has_minimum_version_of_mod(ModType::Chest, ModVersion::V2) {
                Some(HitKind::Recoil)
            } else {
                Some(HitKind::walk_burn())
            }
        } else if Self::dmg_type_in(d.dtype, DamageType::Bullet.bits() | DamageType::Collision.bits()) {
            // 被子彈或碰撞打中時被擊退
            Some(HitKind::Recoil)
        } else if d.dtype == DamageType::Burn {
            Some(HitKind::walk_burn())
        } else if d.dtype == DamageType::Laser {
            // 被雷射打中時氣化
            Some(HitKind::Laser)
        } else if d.dtype == DamageType::Persuasion {
            Some(HitKind::Persuaded)
        } else {
            None
        };
        let Some(hit_kind) = hit_kind else { return };
        let hit = self.peds[pid.index()].actions.alloc(MovementAction::hit(hit_kind, d));
        // 有動作在執行時先暫停它（不管能不能暫停，同 C++）
        if let Some(cur) = self.peds[pid.index()].current_action {
            self.ped_action_suspend(pid, cur, env);
            self.peds[pid.index()].actions.insert_previous(cur, hit);
        }
        // 受擊成為目前動作
        self.peds[pid.index()].current_action = Some(hit);
    }

    /// 對應 `addActionShootAt(aimedLocW)`：建立射擊動作，並讓被說服者朝同一點開槍。
    /// 回傳 [`SHOOT_ACTION_NOT_ADDED`]（見 `canAddUseWeaponAction`）、[`SHOOT_ACTION_AUTOMATIC_SHOOT`] 或 [`SHOOT_ACTION_SINGLE_SHOOT`]。
    pub fn ped_add_action_shoot_at(&mut self, pid: PedId, aimed_loc_w: &WorldPoint) -> u8 {
        if !self.ped_can_add_use_weapon_action(pid, None) {
            return SHOOT_ACTION_NOT_ADDED;
        }
        let w = self.peds[pid.index()].selected_weapon.expect("canAddUseWeaponAction 已確認有選取武器");
        // 加上射程與精準度的修正
        let mut adj_aimed_loc_w = *aimed_loc_w;
        let class = self.weapons[w.index()].get_class().clone();
        self.ped_adjust_aimed_pt_with_range_and_accuracy(pid, &class, &mut adj_aimed_loc_w);
        let res = if class.is_automatic() {
            self.peds[pid.index()].use_weapon_action =
                Some(UseWeaponAction::automatic_shoot(adj_aimed_loc_w, w, class.fire_rate()));
            SHOOT_ACTION_AUTOMATIC_SHOOT
        } else {
            self.peds[pid.index()].use_weapon_action = Some(UseWeaponAction::shoot(adj_aimed_loc_w, w));
            SHOOT_ACTION_SINGLE_SHOOT
        };
        // 通知被說服者開槍
        let persuaded: Vec<PedId> = self.peds[pid.index()].persuaded_set.iter().copied().collect();
        for p in persuaded {
            self.ped_add_action_shoot_at(p, aimed_loc_w);
        }
        res
    }

    /// 測試與除錯用：武器動作的狀態。
    pub fn ped_use_weapon_action_status(&self, pid: PedId) -> Option<ActionStatus> {
        self.peds[pid.index()].use_weapon_action.as_ref().map(|u| u.status)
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
        assert!(
            matches!(p.actions()[chain[0]].kind, MovementActionKind::Walk { dest_loc_t } if dest_loc_t == TilePoint::with_offset(2, 1, 0, 10, 20, 0))
        );
        assert!(matches!(p.actions()[chain[1]].kind, MovementActionKind::EnterVehicle { vehicle } if vehicle == vid));
    }
}
