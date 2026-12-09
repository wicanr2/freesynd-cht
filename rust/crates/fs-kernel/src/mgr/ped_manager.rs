// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/pedmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/pedmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 由任務資料建立行人。C++ 讀全域的 `g_agentMgr`、`g_modMgr`、`g_weaponMgr`、`g_Ctx`，Rust 版由 [`LoadEnv`] 傳入。
//!
//! 我方幹員的武器在 C++ 是把 `WeaponInstance *` 從 `Agent` 移到 `PedInstance`；Rust 版把實例推進任務的武器 arena，
//! 所以 [`PedManager::load_instance`] 需要新行人將取得的 [`PedId`] 與武器 arena。

use fs_utils::common::{read_le_int16, read_le_uint16};

use crate::ia::behaviour::{BehaviourComponent, BehaviourComponentKind};
use crate::mgr::mission_manager::LoadEnv;
use crate::model::game_mod::ModType;
use crate::model::ids::{PedId, WeaponId};
use crate::model::ipa_stim::IPAType;
use crate::model::level_data::{PEOPLE_LOC_ABOVE_WALK_SURF, PEOPLE_LOC_NOT_VISIBLE, PEOPLE_STATE_DEAD, People};
use crate::model::ped::{
    AGENT_MAX_HEALTH, OG_DM_AGENT, OG_DM_CIVILIAN, OG_DM_CRIMINAL, OG_DM_GUARD, OG_DM_POLICE, PA_SM_DEAD,
    PA_SM_STANDING, PedInstance, PedType,
};
use crate::model::squad::Squad;
use crate::model::weapon::{WeaponInstance, WeaponType};

/// 對應 C++ `PedManager`。沒有狀態。
#[derive(Debug, Clone, Copy, Default)]
pub struct PedManager;

impl PedManager {
    pub fn new() -> PedManager {
        PedManager
    }

    /// 對應 `loadInstance(gamdata, ped_idx, pMap, playerGroupId)`。不在地圖上、未啟用的小隊欄位、
    /// 以及索引 4 到 7 的行人回傳 `None`。
    ///
    /// `ped_id` 是行人加入任務後的編號（`mission.num_peds()`），`weapons` 是任務的武器 arena：
    /// 我方幹員的武器會移進 `weapons`，並以 `ped_id` 為持有者。
    #[allow(clippy::too_many_arguments)]
    pub fn load_instance(
        &self,
        gamdata: &People,
        ped_idx: u16,
        player_group_id: u32,
        ped_id: PedId,
        weapons: &mut Vec<WeaponInstance>,
        env: &mut LoadEnv<'_>,
    ) -> Option<PedInstance> {
        if gamdata.type_ == 0x0
            || gamdata.location == PEOPLE_LOC_NOT_VISIBLE
            || gamdata.location == PEOPLE_LOC_ABOVE_WALK_SURF
        {
            return None;
        }
        let is_our_agent = (ped_idx as usize) < Squad::MAX_SLOT;
        if is_our_agent && !env.agent_mgr.is_squad_slot_active(ped_idx as usize) {
            return None;
        }
        if (4..8).contains(&ped_idx) {
            return None;
        }

        let ped_type = Self::get_type_from_value(gamdata.type_ped);
        let mut newped = PedInstance::new(ped_idx, ped_type, is_our_agent, Self::get_default_speed(ped_type));
        newped.set_animations(read_le_uint16(&gamdata.index_base_anim));
        let mut hp = read_le_int16(&gamdata.health) as i32;
        if is_our_agent {
            hp = AGENT_MAX_HEALTH;
        } else if hp <= 0 {
            hp = 2;
        }
        newped.shootable.set_start_health(hp, false);
        newped.base.set_direction(gamdata.orientation as i32);

        if gamdata.state == PEOPLE_STATE_DEAD {
            newped.play_dead_animation(env.anim_mgr);
            newped.shootable.set_health(-1);
            newped.switch_action_state_to(PA_SM_DEAD);
        } else {
            newped.shootable.set_health(hp);
            // 剛建立的行人沒有武器
            newped.go_to_state(PA_SM_STANDING, env.anim_mgr, &[]);
        }

        let z = (read_le_uint16(&gamdata.mapposz) >> 7) as i32;
        let oz = (gamdata.mapposz[0] & 0x7F) as i32;
        newped.base.set_size(32, 32, 256);
        newped.base.set_position(
            gamdata.mapposx[1] as i32,
            gamdata.mapposy[1] as i32,
            z,
            gamdata.mapposx[0] as i32,
            gamdata.mapposy[0] as i32,
            oz,
        );

        newped.init_all_levels_for_ipa_type(
            IPAType::Adrenaline,
            gamdata.adrena_amount,
            gamdata.adrena_dependency,
            gamdata.adrena_effect,
        );
        newped.init_all_levels_for_ipa_type(
            IPAType::Intelligence,
            gamdata.inteli_amount,
            gamdata.inteli_dependency,
            gamdata.inteli_effect,
        );
        newped.init_all_levels_for_ipa_type(
            IPAType::Perception,
            gamdata.percep_amount,
            gamdata.percep_dependency,
            gamdata.percep_effect,
        );

        if is_our_agent {
            self.init_our_agent(ped_idx as usize, player_group_id, &mut newped, ped_id, weapons, env);
        } else {
            let mt = newped.ped_type() as u32;
            newped.set_obj_group_def(mt);
            match mt {
                OG_DM_AGENT => self.init_enemy_agent(&mut newped, env),
                OG_DM_GUARD => self.init_guard(&mut newped, env),
                OG_DM_POLICE => self.init_police(&mut newped),
                OG_DM_CIVILIAN => self.init_civilian(&mut newped),
                OG_DM_CRIMINAL => self.init_criminal(&mut newped),
                _ => {}
            }
            newped.set_sight_range(7 * 256);
        }
        Some(newped)
    }

    /// 對應 `getTypeFromValue`：未知值當作平民。
    pub fn get_type_from_value(value: u8) -> PedType {
        match value {
            0x01 => PedType::Civilian,
            0x02 => PedType::Agent,
            0x04 => PedType::Police,
            0x08 => PedType::Guard,
            0x10 => PedType::Criminal,
            _ => PedType::Civilian,
        }
    }

    /// 對應 `getDefaultSpeed`。
    pub fn get_default_speed(ped_type: PedType) -> i32 {
        match ped_type {
            PedType::Civilian => 128,
            PedType::Agent => 256,
            PedType::Police => 160,
            PedType::Guard => 192,
            PedType::Criminal => 128,
        }
    }

    /// 對應 `initOurAgent`：取走幹員的武器與改造，設定群組與行為。
    fn init_our_agent(
        &self,
        slot: usize,
        obj_group_id: u32,
        ped: &mut PedInstance,
        ped_id: PedId,
        weapons: &mut Vec<WeaponInstance>,
        env: &mut LoadEnv<'_>,
    ) {
        log::debug!(target: "PedManager", "Create player agent with id {}", ped.id());
        // C++ 以 squadMember(ped_idx) 取得幹員，欄位已由 isSquadSlotActive 確認
        let agent = env.agent_mgr.squad_member_mut(slot).expect("isSquadSlotActive 已確認幹員存在");
        while agent.weapons.num_weapons() > 0 {
            let Some(mut wi) = agent.weapons.remove_weapon_at_index(0) else { break };
            // WeaponHolder::addWeapon：最多 8 把，加入時設為不可繪製。C++ 在加不進去時仍呼叫 setOwner（實例外洩）
            if ped.weapons.len() < usize::from(crate::model::weapon_holder::MAX_HELD_WEAPONS) {
                wi.set_drawable(false);
                wi.set_owner(Some(ped_id));
                weapons.push(wi);
                ped.weapons.push(WeaponId((weapons.len() - 1) as u16));
            }
        }
        ped.mods = agent.mods.clone();
        ped.set_obj_group_id(obj_group_id);
        ped.set_obj_group_def(OG_DM_AGENT);
        ped.add_enemy_group_def(2, 0);
        ped.add_enemy_group_def(3, 0);
        // static_cast<int>(7 * 256 * float)：int 乘 float 以 float 計算
        ped.set_sight_range(crate::model::cpp_cast::f32_to_i32((7 * 256) as f32 * ped.perception().get_multiplier()));
        ped.set_time_before_check(400);
        ped.set_base_mod_acc(0.5);
        let regen = ped.mods.get_health_regeneration_period();
        ped.behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::CommonAgent {
            health_regeneration_period: regen,
        }));
        let range =
            env.weapon_mgr.get_weapon(WeaponType::Persuadatron).expect("g_weaponMgr.getWeapon(Persuadatron)").range();
        ped.behaviour_mut()
            .add_component(BehaviourComponent::new(BehaviourComponentKind::Persuader { persuadotron_range: range }));
        ped.behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::AgentDefense));
    }

    /// 對應 `initEnemyAgent`：裝上每種最高版本的改造（腿部兩次，同 C++）。
    fn init_enemy_agent(&self, ped: &mut PedInstance, env: &LoadEnv<'_>) {
        log::debug!(target: "PedManager", "Create enemy agent with id {}", ped.id());
        ped.set_obj_group_id(2);
        ped.add_enemy_group_def(1, 0);
        for t in
            [ModType::Legs, ModType::Legs, ModType::Arms, ModType::Chest, ModType::Heart, ModType::Eyes, ModType::Brain]
        {
            ped.mods.add_mod(env.mod_mgr.get_highest_version(t));
        }
        ped.set_time_before_check(400);
        ped.set_base_mod_acc(0.5);
        ped.behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::PlayerHostile));
    }

    /// 對應 `initGuard`：聰明 AI 時看守區域，否則與敵方幹員相同。
    fn init_guard(&self, ped: &mut PedInstance, env: &LoadEnv<'_>) {
        log::debug!(target: "PedManager", "Create guard with id {}", ped.id());
        ped.set_obj_group_id(3);
        ped.add_enemy_group_def(1, 0);
        ped.set_time_before_check(300);
        ped.set_base_mod_acc(0.45);
        let kind = if env.ctx.is_smart_ai() {
            BehaviourComponentKind::GuardArea
        } else {
            BehaviourComponentKind::PlayerHostile
        };
        ped.behaviour_mut().add_component(BehaviourComponent::new(kind));
    }

    fn init_police(&self, ped: &mut PedInstance) {
        log::debug!(target: "PedManager", "Create police with id {}", ped.id());
        ped.set_obj_group_id(4);
        ped.set_time_before_check(400);
        ped.set_base_mod_acc(0.4);
        ped.behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::Police));
    }

    fn init_civilian(&self, ped: &mut PedInstance) {
        log::debug!(target: "PedManager", "Create civilian with id {}", ped.id());
        ped.set_obj_group_id(5);
        ped.add_enemy_group_def(6, 0);
        ped.set_time_before_check(600);
        ped.set_base_mod_acc(0.2);
        ped.behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::Panic));
    }

    fn init_criminal(&self, ped: &mut PedInstance) {
        log::debug!(target: "PedManager", "Create criminal with id {}", ped.id());
        ped.set_obj_group_id(6);
        ped.set_time_before_check(500);
        ped.set_base_mod_acc(0.2);
    }
}
