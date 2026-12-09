// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/weaponholder.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/weaponholder.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! `WeaponHolder` 中**行人**的一半：任務中以 [`WeaponId`] 操作身上武器的增刪與選取，依 ADR 0002 補充第 4 點寫成 `impl Mission`。
//! 幹員庫存的一半（任務外的 `Vec<WeaponInstance>`）在 `weapon_holder.rs`。
//!
//! `PedInstance` 覆寫的三個虛擬函式（`canSelectWeapon`、`handleWeaponSelected`、`handleWeaponDeselected`，在 `ped.cpp`）
//! 也在本檔，因為選取流程直接呼叫它們。`ShootingWeaponSelectedEvent` 的接收端（C++ `GameplayMenu`）會改 kernel 狀態，
//! 所以改由 kernel 直接處理（`ped_fire_shooting_weapon_selected`，見 `ped.rs`），事件仍推入佇列。
//!
//! 與 C++ 的差異：C++ 以指標辨識同一把武器，Rust 以 `WeaponId` 辨識。`selectWeapon(NULL)` 在 C++ 會解參考空指標，
//! Rust 版的 [`WeaponSelectCriteria`] 找不到武器時不選取。

use crate::ia::behaviour::{BehaviourEventCtx, BehaviourEventType};

use super::ids::{PedId, WeaponId};
use super::mission::{Mission, SimEnv};
use super::ped::{OG_DM_POLICE, PedType};
use super::weapon::WeaponType;
use super::weapon_holder::MAX_HELD_WEAPONS;

/// 對應 C++ `WeaponHolder::WeaponSelectCriteria`。C++ 的 union 改成帶資料的列舉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponSelectCriteria {
    /// `kCritWeaponType`：指定類型，用彈藥的要有彈藥。找到第一把就停。
    WeaponType { wpn_type: WeaponType, use_ranks: bool },
    /// `kCritPlayerSelection`：玩家（隊長）選的武器。優先選同類型，否則所有有彈藥的射擊武器。
    PlayerSelection { wi: WeaponId, use_ranks: bool },
    /// `kCritLoadedShoot`：所有有彈藥的射擊武器。
    LoadedShoot { use_ranks: bool },
}

impl Mission {
    /// 對應 `WeaponHolder::addWeapon`：最多 8 把，同一把不重複加入，加入後不可繪製。
    pub fn ped_add_weapon(&mut self, pid: PedId, w: WeaponId) {
        let p = &mut self.peds[pid.index()];
        if p.weapons.len() < usize::from(MAX_HELD_WEAPONS) && !p.weapons.contains(&w) {
            self.weapons[w.index()].set_drawable(false);
            p.weapons.push(w);
        }
    }

    /// 對應 `WeaponHolder::removeWeaponAtIndex`。
    pub fn ped_remove_weapon_at_index(&mut self, pid: PedId, n: usize, env: &mut SimEnv<'_>) -> Option<WeaponId> {
        let w = *self.peds[pid.index()].weapons.get(n)?;
        self.ped_remove_weapon(pid, w, env);
        Some(w)
    }

    /// 對應 `WeaponHolder::removeWeapon`：選取中的先取消選取，再移除並清除持有者。
    pub fn ped_remove_weapon(&mut self, pid: PedId, w: WeaponId, env: &mut SimEnv<'_>) {
        if self.ped_is_weapon_selected(pid, Some(w)) {
            self.ped_deselect_weapon(pid, env);
        }
        let p = &mut self.peds[pid.index()];
        let before = p.weapons.len();
        p.weapons.retain(|x| *x != w);
        if p.weapons.len() != before {
            self.weapons[w.index()].set_owner(None);
        }
    }

    /// 對應 `WeaponHolder::hasWeapon`。
    pub fn ped_has_weapon(&self, pid: PedId, weapon_type: WeaponType) -> bool {
        self.peds[pid.index()].weapons.iter().any(|w| self.weapons[w.index()].is_instance_of(weapon_type))
    }

    /// 對應 `WeaponHolder::getInventoryWeight`。
    pub fn ped_get_inventory_weight(&self, pid: PedId) -> i32 {
        self.peds[pid.index()].weapons.iter().map(|w| self.weapons[w.index()].get_weight()).sum()
    }

    /// 對應 `WeaponHolder::isWeaponSelected`。
    pub fn ped_is_weapon_selected(&self, pid: PedId, w: Option<WeaponId>) -> bool {
        w.is_some() && self.peds[pid.index()].selected_weapon == w
    }

    /// 對應 `WeaponHolder::selectWeapon(size_t n)`。
    pub fn ped_select_weapon_at(&mut self, pid: PedId, n: usize, env: &mut SimEnv<'_>) {
        if let Some(&w) = self.peds[pid.index()].weapons.get(n) {
            self.ped_select_weapon(pid, w, env);
        }
    }

    /// 對應 `WeaponHolder::selectWeapon(pWeaponToSelect)`。
    pub fn ped_select_weapon(&mut self, pid: PedId, w: WeaponId, env: &mut SimEnv<'_>) {
        if !self.ped_is_weapon_selected(pid, Some(w)) && self.ped_can_select_weapon(pid, w) {
            let prev = self.ped_deselect_weapon(pid, env);
            self.peds[pid.index()].selected_weapon = Some(w);
            self.ped_handle_weapon_selected(pid, w, prev, env);
        }
    }

    /// 對應 `WeaponHolder::deselectWeapon`：回傳原本選取的武器。
    pub fn ped_deselect_weapon(&mut self, pid: PedId, env: &mut SimEnv<'_>) -> Option<WeaponId> {
        let wi = self.peds[pid.index()].selected_weapon.take()?;
        self.ped_handle_weapon_deselected(pid, wi, env);
        Some(wi)
    }

    /// 對應 `WeaponHolder::selectRequiredWeapon`。依條件找出候選，`use_ranks` 時選等級最高（嚴格大於，同等級取先找到的），
    /// 否則選最後一個候選。有候選時回傳 `true`。
    pub fn ped_select_required_weapon(
        &mut self,
        pid: PedId,
        criteria: &WeaponSelectCriteria,
        env: &mut SimEnv<'_>,
    ) -> bool {
        let mut found: Vec<WeaponId> = Vec::new();
        let ws = &self.weapons;
        let held = &self.peds[pid.index()].weapons;
        let use_ranks = match *criteria {
            WeaponSelectCriteria::WeaponType { wpn_type, use_ranks } => {
                for &w in held {
                    let wi = &ws[w.index()];
                    if wi.is_instance_of(wpn_type) && (!wi.uses_ammo() || wi.ammo_remaining() != 0) {
                        found.push(w);
                        break;
                    }
                }
                use_ranks
            }
            WeaponSelectCriteria::PlayerSelection { wi: leader, use_ranks } => {
                let leader_wi = &ws[leader.index()];
                if leader_wi.can_shoot() {
                    for &w in held {
                        let wi = &ws[w.index()];
                        if wi.can_shoot() && wi.ammo_remaining() > 0 {
                            if wi.has_same_type_as(leader_wi) {
                                found.clear();
                                found.push(w);
                                break;
                            } else {
                                found.push(w);
                            }
                        }
                    }
                }
                use_ranks
            }
            WeaponSelectCriteria::LoadedShoot { use_ranks } => {
                for &w in held {
                    let wi = &ws[w.index()];
                    if wi.can_shoot() && wi.ammo_remaining() > 0 {
                        found.push(w);
                    }
                }
                use_ranks
            }
        };

        if found.is_empty() {
            return false;
        }
        let mut best_rank = -1;
        let mut weapon_to_select: Option<WeaponId> = None;
        for &w in &found {
            if use_ranks {
                let r = self.weapons[w.index()].rank();
                if best_rank < r {
                    best_rank = r;
                    weapon_to_select = Some(w);
                }
            } else {
                weapon_to_select = Some(w);
            }
        }
        match weapon_to_select {
            Some(w) => self.ped_select_weapon(pid, w, env),
            None => log::error!(target: "WeaponHolder", "selectRequiredWeapon: no weapon with rank above -1"),
        }
        true
    }

    /// 對應 `selectShootingWeaponWithAmmo()`：沒有選取武器時，選等級最高、有彈藥的射擊武器。
    pub fn ped_select_shooting_weapon_with_ammo(&mut self, pid: PedId, env: &mut SimEnv<'_>) {
        if !self.peds[pid.index()].is_any_weapon_selected() {
            self.ped_select_required_weapon(pid, &WeaponSelectCriteria::LoadedShoot { use_ranks: true }, env);
        }
    }

    /// 對應 `selectShootingWeaponWithSameTypeFirst(pLeaderWeapon)`。
    pub fn ped_select_shooting_weapon_with_same_type_first(
        &mut self,
        pid: PedId,
        leader_weapon: WeaponId,
        env: &mut SimEnv<'_>,
    ) {
        self.ped_select_required_weapon(
            pid,
            &WeaponSelectCriteria::PlayerSelection { wi: leader_weapon, use_ranks: true },
            env,
        );
    }

    /// 對應 `selectMedikitOrShield(weaponType)`：只接受醫療包與護盾。
    pub fn ped_select_medikit_or_shield(&mut self, pid: PedId, weapon_type: WeaponType, env: &mut SimEnv<'_>) {
        if weapon_type == WeaponType::MediKit || weapon_type == WeaponType::EnergyShield {
            self.ped_select_required_weapon(
                pid,
                &WeaponSelectCriteria::WeaponType { wpn_type: weapon_type, use_ranks: false },
                env,
            );
        }
    }

    // ---- PedInstance 的覆寫（ped.cpp） ----

    /// 對應 `PedInstance::canSelectWeapon`：醫療包要受傷且能加武器動作，護盾要能加武器動作，其餘看 `isSelectable`。
    pub fn ped_can_select_weapon(&self, pid: PedId, w: WeaponId) -> bool {
        let wi = &self.weapons[w.index()];
        if wi.is_instance_of(WeaponType::MediKit) {
            let s = &self.peds[pid.index()].shootable;
            s.health() != s.start_health() && self.ped_can_add_use_weapon_action(pid, Some(w))
        } else if wi.is_instance_of(WeaponType::EnergyShield) {
            self.ped_can_add_use_weapon_action(pid, Some(w))
        } else {
            wi.is_selectable()
        }
    }

    /// 對應 `PedInstance::handleWeaponDeselected`。
    pub fn ped_handle_weapon_deselected(&mut self, pid: PedId, wi: WeaponId, env: &mut SimEnv<'_>) {
        let w = &self.weapons[wi.index()];
        let (is_card, is_persuadatron, can_shoot) =
            (w.is_instance_of(WeaponType::AccessCard), w.is_instance_of(WeaponType::Persuadatron), w.can_shoot());
        if is_card {
            self.peds[pid.index()].rm_emulated_group_def(4, OG_DM_POLICE);
        }
        let p = &self.peds[pid.index()];
        let not_police = p.ped_type() != PedType::Police || p.is_persuaded();
        if is_persuadatron {
            self.ped_handle_behaviour_event(
                pid,
                BehaviourEventType::PersuadotronDeactivated,
                BehaviourEventCtx::None,
                env,
            );
        } else if can_shoot && not_police {
            self.ped_fire_shooting_weapon_selected(pid, false, env);
        }
        self.peds[pid.index()].play_stand_or_walk_animation(env.anim_mgr, &self.weapons);
    }

    /// 對應 `PedInstance::handleWeaponSelected`。
    pub fn ped_handle_weapon_selected(
        &mut self,
        pid: PedId,
        wi: WeaponId,
        previous_weapon: Option<WeaponId>,
        env: &mut SimEnv<'_>,
    ) {
        match self.weapons[wi.index()].get_class().get_type() {
            WeaponType::EnergyShield => {
                self.ped_add_action_use_energy_shield(pid, wi, env);
                self.peds[pid.index()].play_stand_or_walk_animation(env.anim_mgr, &self.weapons);
            }
            WeaponType::AccessCard => {
                self.peds[pid.index()].add_emulated_group_def(4, OG_DM_POLICE);
            }
            WeaponType::MediKit => {
                if let Some(prev) = previous_weapon {
                    let pw = &self.weapons[prev.index()];
                    if pw.get_class().can_shoot() && pw.ammo_remaining() > 0 {
                        self.peds[pid.index()].selected_weapon_before_medikit = Some(prev);
                    }
                }
                self.ped_add_action_use_medikit(pid, wi, env);
            }
            WeaponType::Persuadatron => {
                self.ped_handle_behaviour_event(
                    pid,
                    BehaviourEventType::PersuadotronActivated,
                    BehaviourEventCtx::None,
                    env,
                );
            }
            _ => {
                if self.weapons[wi.index()].can_shoot() {
                    self.peds[pid.index()].play_stand_or_walk_animation(env.anim_mgr, &self.weapons);
                }
            }
        }
        let p = &self.peds[pid.index()];
        if p.ped_type() != PedType::Police || p.is_persuaded() {
            let prev_can_shoot = previous_weapon.map(|w| self.weapons[w.index()].can_shoot());
            // C++ 在這裡解參考 selectedWeapon()，為空時當機；Rust 版視為不能射擊
            let selected_can_shoot = p.selected_weapon.is_some_and(|w| self.weapons[w.index()].can_shoot());
            if prev_can_shoot != Some(true) && selected_can_shoot {
                self.ped_fire_shooting_weapon_selected(pid, true, env);
            } else if prev_can_shoot == Some(true) && !selected_can_shoot {
                self.ped_fire_shooting_weapon_selected(pid, false, env);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use fs_engine::gfx::animation_manager::AnimationManager;

    use super::*;
    use crate::events::KernelEvent;
    use crate::model::id_counters::IdCounters;
    use crate::model::ped::PedInstance;
    use crate::model::test_support::{test_ctx_en, tiny_mission, weapon};
    use crate::model::weapon::WeaponInstance;

    #[test]
    fn select_by_rank_and_emit_shooting_events() {
        let ctx = test_ctx_en();
        let anim = AnimationManager::new();
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let pid = m.add_ped(PedInstance::new(0, PedType::Agent, true, 256));
        let mut ids = Vec::new();
        for wt in [WeaponType::Pistol, WeaponType::Minigun, WeaponType::Scanner, WeaponType::Uzi] {
            let w = WeaponInstance::create_instance(&weapon(&ctx, wt), -1, &mut counters);
            let wid = m.add_weapon_instance(w);
            m.ped_add_weapon(pid, wid);
            m.weapon_mut(wid).set_owner(Some(pid));
            ids.push(wid);
        }
        // 重複加入不算
        m.ped_add_weapon(pid, ids[0]);
        assert_eq!(m.ped(pid).num_weapons(), 4);
        assert!(m.ped_has_weapon(pid, WeaponType::Scanner));
        let total: i32 = ids.iter().map(|w| m.weapon(*w).get_weight()).sum();
        assert_eq!(m.ped_get_inventory_weight(pid), total);

        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        m.ped_select_shooting_weapon_with_ammo(pid, &mut env);
        let best = *ids
            .iter()
            .filter(|w| m.weapon(**w).can_shoot())
            .max_by_key(|w| (m.weapon(**w).rank(), std::cmp::Reverse(w.index())))
            .unwrap();
        assert_eq!(m.ped(pid).selected_weapon(), Some(best));
        assert_eq!(m.events, vec![KernelEvent::ShootingWeaponSelected { ped: pid, is_selected: true }]);

        // 掃描器不能選
        m.ped_select_weapon(pid, ids[2], &mut env);
        assert_eq!(m.ped(pid).selected_weapon(), Some(best));

        // 同類型優先
        m.events.clear();
        m.ped_select_shooting_weapon_with_same_type_first(pid, ids[3], &mut env);
        assert_eq!(m.ped(pid).selected_weapon(), Some(ids[3]));
        // 射擊武器換射擊武器：取消選取時發 false，選取時因前一把也能射擊而不發 true（C++ 原樣）
        assert_eq!(m.events, vec![KernelEvent::ShootingWeaponSelected { ped: pid, is_selected: false }]);
        m.events.clear();

        m.ped_remove_weapon(pid, ids[3], &mut env);
        assert_eq!(m.ped(pid).selected_weapon(), None);
        assert_eq!(m.weapon(ids[3]).owner(), None);
        assert_eq!(m.events, vec![KernelEvent::ShootingWeaponSelected { ped: pid, is_selected: false }]);
        assert_eq!(m.ped_remove_weapon_at_index(pid, 0, &mut env), Some(ids[0]));
        assert_eq!(m.ped(pid).weapons(), &[ids[1], ids[2]]);
    }

    #[test]
    fn access_card_emulates_police_while_selected() {
        let ctx = test_ctx_en();
        let anim = AnimationManager::new();
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let pid = m.add_ped(PedInstance::new(0, PedType::Agent, true, 256));
        let w = WeaponInstance::create_instance(&weapon(&ctx, WeaponType::AccessCard), -1, &mut counters);
        let wid = m.add_weapon_instance(w);
        m.ped_add_weapon(pid, wid);
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        m.ped_select_weapon_at(pid, 0, &mut env);
        assert!(m.ped(pid).is_in_emulated_group_def(4, OG_DM_POLICE));
        // 沒有腦部改造，門禁卡無效
        assert!(!m.ped_has_access_card(pid));
        assert_eq!(m.ped_deselect_weapon(pid, &mut env), Some(wid));
        assert!(m.ped(pid).emulated_group_defs_empty());
        assert!(m.events.is_empty());
    }
}
