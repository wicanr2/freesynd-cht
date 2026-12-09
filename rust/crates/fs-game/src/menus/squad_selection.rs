// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/squadselection.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/squadselection.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 戰場中的幹員選取：哪些小隊欄位被選取、誰是隊長，以及對所有選取幹員下達的指令。
//! 選取至少有一人；隊長是第一個選取的幹員，加選其他幹員時不變。
//!
//! 與 C++ 的差異：
//!
//! - C++ 持有 `Squad *`，迭代器回傳 `PedInstance *`；Rust 版不持有任務，需要時傳入 [`Mission`]，
//!   迭代改成 [`SquadSelection::selected_slots`] 回傳選取的欄位。
//! - 武器、行人、車輛以 arena 編號（`WeaponId`、`PedId`、`VehicleId`）傳入。

use std::sync::Arc;

use fs_kernel::model::ids::{ObjRef, PedId, VehicleId, WeaponId};
use fs_kernel::model::map_object::{MapObject, MovableMapObject, ShootableMapObject};
use fs_kernel::model::mission::{Mission, SimEnv};
use fs_kernel::model::position::{TilePoint, WorldPoint};
use fs_kernel::model::squad::Squad;
use fs_kernel::model::weapon::Weapon;
use fs_kernel::model::weapon_holder::MAX_HELD_WEAPONS;

/// 對應 C++ `SquadSelection`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SquadSelection {
    /// 位元欄位：第 n 個位元表示第 n 個小隊欄位被選取。
    selected_agents: usize,
    /// 隊長的欄位。
    leader: usize,
}

impl SquadSelection {
    pub fn new() -> SquadSelection {
        SquadSelection::default()
    }

    /// 第 `agent_no` 個欄位是否被選取，對應 `isAgentSelected`。
    pub fn is_agent_selected(&self, agent_no: usize) -> bool {
        (self.selected_agents & (1 << agent_no)) != 0
    }

    /// 選取的欄位，依序由小到大。取代 C++ 的 `Iterator`。
    pub fn selected_slots(&self) -> Vec<usize> {
        (0..Squad::MAX_SLOT).filter(|&i| self.is_agent_selected(i)).collect()
    }

    /// 選取的幹員，依欄位排序。C++ 迭代器解參考 `pSquad_->member(idx)`。
    pub fn selected_agents(&self, mission: &Mission) -> Vec<PedId> {
        self.selected_slots().into_iter().filter_map(|i| mission.get_squad().member(i)).collect()
    }

    /// 換新的小隊並選取第一個可選的幹員，對應 `setSquad`。
    pub fn set_squad(&mut self, mission: &Mission) {
        self.clear();
        for i in Squad::SLOT1..Squad::MAX_SLOT {
            // 選取成功就停
            if self.select_agent(mission, i, false) {
                break;
            }
        }
    }

    /// 清除選取，對應 `clear`。
    pub fn clear(&mut self) {
        self.selected_agents = 0;
    }

    /// 選取的人數，對應 `size`。
    pub fn size(&self) -> usize {
        (Squad::SLOT1..Squad::MAX_SLOT).filter(|&i| self.is_agent_selected(i)).count()
    }

    /// 選取或取消選取第 `agent_no` 格。`add_to_group` 為真時切換這一格，否則只選這一格並設為隊長。
    /// 選取有變時回傳 true。對應 `selectAgent`。
    pub fn select_agent(&mut self, mission: &Mission, agent_no: usize, add_to_group: bool) -> bool {
        if !Self::is_agent_selectable(mission, agent_no) {
            return false;
        }
        // 記下原本的選取，看有沒有改變
        let old_selection = self.selected_agents;
        if add_to_group {
            // 加入或移出群組
            self.selected_agents ^= 1 << agent_no;
            // 隊長被取消時換人
            self.check_leader(mission, agent_no);
        } else {
            self.selected_agents = 1 << agent_no;
            self.leader = agent_no;
        }
        old_selection != self.selected_agents
    }

    /// 強制取消選取（幹員陣亡時），對應 `deselectAgent`。
    pub fn deselect_agent(&mut self, mission: &Mission, ped: PedId) {
        for i in Squad::SLOT1..Squad::MAX_SLOT {
            if mission.get_squad().member(i) == Some(ped) {
                self.selected_agents &= !(1 << i);
                // 隊長被取消時換人
                self.check_leader(mission, i);
                return;
            }
        }
    }

    /// 全選，或取消隊長以外的選取。對應 `selectAllAgents`。
    pub fn select_all_agents(&mut self, mission: &Mission, select_all: bool) {
        if select_all {
            for i in Squad::SLOT1..Squad::MAX_SLOT {
                if Self::is_agent_selectable(mission, i) {
                    self.selected_agents |= 1 << i;
                }
            }
        } else {
            // 只留隊長
            self.selected_agents = 1 << self.leader;
        }
    }

    /// 隊長的欄位，對應 `getLeaderSlot`。
    pub fn get_leader_slot(&self) -> usize {
        self.leader
    }

    /// 隊長，對應 `leader()`（`pSquad_->member(leader_)`）。
    pub fn leader(&self, mission: &Mission) -> Option<PedId> {
        mission.get_squad().member(self.leader)
    }

    /// 欄位有人而且活著才能選取，對應 `isAgentSelectable`。
    fn is_agent_selectable(mission: &Mission, agent_no: usize) -> bool {
        mission.get_squad().member(agent_no).is_some_and(|p| mission.ped(p).shootable().is_alive())
    }

    /// 隊長被取消時從其他可選的幹員中找新隊長，對應 `checkLeader`。
    fn check_leader(&mut self, mission: &Mission, agent_no: usize) {
        if agent_no == self.leader {
            for i in Squad::SLOT1..Squad::MAX_SLOT {
                if Self::is_agent_selectable(mission, i) && self.leader != i {
                    self.leader = i;
                    break;
                }
            }
        }
    }

    // ---- 對所有選取的幹員下指令 ----

    /// 取消隊長選取的武器；其他幹員依隊長的武器決定是否取消。對應 `deselectWeaponOfSameCategory`。
    pub fn deselect_weapon_of_same_category(
        &self,
        mission: &mut Mission,
        weapon_from_leader: &Arc<Weapon>,
        env: &mut SimEnv<'_>,
    ) {
        let category_shooting = weapon_from_leader.can_shoot();
        let leader = self.leader(mission);
        for pid in self.selected_agents(mission) {
            let Some(to_deselect) = mission.ped(pid).selected_weapon() else {
                continue;
            };
            let w = mission.weapon(to_deselect);
            if Some(pid) == leader
                || (category_shooting && w.get_class().can_shoot())
                || w.is_instance_of(weapon_from_leader.get_type())
            {
                mission.ped_stop_using_weapon(pid, env);
                mission.ped_deselect_weapon(pid, env);
            }
        }
    }

    /// 隊長選取第 `weapon_idx` 把武器，其他選取的幹員跟著選同類武器；醫療包與護盾在 `apply_selection_to_all`
    /// 時全部一起用。對應 `selectWeaponFromLeader`。
    pub fn select_weapon_from_leader(
        &self,
        mission: &mut Mission,
        weapon_idx: u8,
        apply_selection_to_all: bool,
        env: &mut SimEnv<'_>,
    ) {
        let Some(leader) = self.leader(mission) else { return };
        let Some(leader_weapon) = mission.ped(leader).weapon(usize::from(weapon_idx)) else {
            return;
        };
        let leader_class = mission.weapon(leader_weapon).get_class().clone();
        for ped in self.selected_agents(mission) {
            mission.ped_stop_using_weapon(ped, env);
            if ped == leader {
                // 隊長一定選這把
                mission.ped_select_weapon_at(leader, usize::from(weapon_idx), env);
            } else if mission.weapon(leader_weapon).can_shoot() {
                mission.ped_select_shooting_weapon_with_same_type_first(ped, leader_weapon, env);
            } else if apply_selection_to_all {
                mission.ped_select_medikit_or_shield(ped, leader_class.get_type(), env);
            }
        }
    }

    /// 第一個背包還有空位的選取幹員去撿武器，對應 `pickupWeapon`。
    pub fn pickup_weapon(&self, mission: &mut Mission, weapon: WeaponId, add_action: bool, env: &mut SimEnv<'_>) {
        for agent in self.selected_agents(mission) {
            if mission.ped(agent).num_weapons() < usize::from(MAX_HELD_WEAPONS) {
                let action = mission.ped_create_action_pickup(agent, weapon);
                mission.ped_add_movement_action(agent, Some(action), add_action, env);
                break;
            }
        }
    }

    /// 不在車上的選取幹員跟著 `ped` 走，取代原本的所有動作。對應 `followPed`。
    pub fn follow_ped(&self, mission: &mut Mission, ped: PedId, env: &mut SimEnv<'_>) {
        for agent in self.selected_agents(mission) {
            if mission.ped(agent).in_vehicle().is_none() {
                mission.ped_add_action_follow_ped(agent, ped, env);
            }
        }
    }

    /// 選取的幹員上車或下車。在這輛車上的先讓車停下再下車（只有汽車；火車會自己放乘客），
    /// 其他人上車。對應 `enterOrLeaveVehicle`。
    pub fn enter_or_leave_vehicle(
        &self,
        mission: &mut Mission,
        vehicle: VehicleId,
        add_action: bool,
        env: &mut SimEnv<'_>,
    ) {
        for agent in self.selected_agents(mission) {
            if mission.vehicle(vehicle).is_car() && mission.ped(agent).in_vehicle() == Some(vehicle) {
                // 先讓車停下
                if mission.vehicle(vehicle).movable().speed() != 0 {
                    mission.vehicle_mut(vehicle).clear_destination();
                    if let Some(driver) = mission.vehicle(vehicle).get_driver() {
                        mission.ped_destroy_all_actions(driver, true);
                    }
                }
                // 再下車
                mission.vehicle_drop_passenger(vehicle, agent);
                mission.ped_drop_persuaded_from_car(agent, vehicle, env);
            } else {
                // 在車外
                let action = mission.ped_create_action_enter_vehicle(agent, vehicle);
                mission.ped_add_movement_action(agent, Some(action), add_action, env);
                mission.ped_inform_persuaded_to_enter_vehicle(agent, vehicle, env);
            }
        }
    }

    /// 駕駛把車開往 `map_pt` 的目的地：依車所在高度修正 tile 座標。對應 `moveTo` 與 `moveAndShoot` 中相同的計算。
    fn drive_destination(map_pt: &TilePoint, vehicle_tile_z: i32) -> TilePoint {
        let stx = (map_pt.tx * 256 + map_pt.ox + 128 * (vehicle_tile_z - 1)) / 256;
        let sty = (map_pt.ty * 256 + map_pt.oy + 128 * (vehicle_tile_z - 1)) / 256;
        TilePoint::with_offset(stx, sty, 0, 128, 128, 0)
    }

    /// 選取的幹員前往 `map_pt`：在汽車上的駕駛開車，其他人走路；多人時依隊形分散。對應 `moveTo`。
    pub fn move_to(&self, mission: &mut Mission, map_pt: &TilePoint, add_action: bool, env: &mut SimEnv<'_>) {
        let n = self.size();
        for (i, agent) in self.selected_agents(mission).into_iter().enumerate() {
            if let Some(v) = mission.ped(agent).in_vehicle() {
                let veh = mission.vehicle(v);
                // 在可駕駛的車上，而且是駕駛
                if veh.is_car() && veh.is_driver(agent) {
                    let pos_t = Self::drive_destination(map_pt, veh.base().tile_z());
                    mission.ped_add_action_drive_vehicle(agent, v, &pos_t, add_action, env);
                }
            } else {
                let mut tmp_pos_t = *map_pt;
                if n > 1 {
                    mission.get_squad().get_position_in_squad_formation(i, &mut tmp_pos_t);
                }
                mission.ped_add_action_walk(agent, &tmp_pos_t, add_action, env);
            }
        }
    }

    /// 每個選取的幹員朝 `aimed_loc_w` 開火（有武器且準備好時）。對應 `shootAt`。
    pub fn shoot_at(&self, mission: &mut Mission, aimed_loc_w: &WorldPoint) {
        for agent in self.selected_agents(mission) {
            mission.ped_add_action_shoot_at(agent, aimed_loc_w);
        }
    }

    /// 攻擊性移動：先開火再走，移動中持續射擊。對應 `moveAndShoot`。
    pub fn move_and_shoot(
        &self,
        mission: &mut Mission,
        map_pt: &TilePoint,
        aimed_loc_w: &WorldPoint,
        env: &mut SimEnv<'_>,
    ) {
        let n = self.size();
        for (i, agent) in self.selected_agents(mission).into_iter().enumerate() {
            // 先開火（武器動作與移動並行）
            mission.ped_add_action_shoot_at(agent, aimed_loc_w);

            // 再移動（移動不會取消射擊）
            if let Some(v) = mission.ped(agent).in_vehicle() {
                let veh = mission.vehicle(v);
                if veh.is_car() && veh.is_driver(agent) {
                    let pos_t = Self::drive_destination(map_pt, veh.base().tile_z());
                    mission.ped_add_action_drive_vehicle(agent, v, &pos_t, false, env);
                }
            } else {
                let mut tmp_pos_t = *map_pt;
                if n > 1 {
                    mission.get_squad().get_position_in_squad_formation(i, &mut tmp_pos_t);
                }
                mission.ped_add_action_walk(agent, &tmp_pos_t, false, env);
            }
        }
    }

    /// 至少一個選取的武裝幹員打得到 `target` 時回傳 true。對應 `isTargetInRange`。
    pub fn is_target_in_range(&self, mission: &Mission, target: ObjRef) -> bool {
        for agent in self.selected_agents(mission) {
            let p = mission.ped(agent);
            if p.is_armed() {
                let shooter_pos_w = WorldPoint::from_tile_point(p.base().position());
                let range = p.selected_weapon().map_or(0, |w| mission.weapon(w).range());
                let mut t = Some(target);
                let block_res = mission.check_if_blockers_in_shooting_line(
                    &shooter_pos_w,
                    &mut t,
                    None,
                    false,
                    false,
                    f64::from(range),
                    None,
                    Some(ObjRef::Ped(agent)),
                );
                if block_res == 1 {
                    return true;
                }
            }
        }
        false
    }
}
