// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲層（fs-game 第二段）呼叫、kernel 尚未提供的任務 API。Rust 版新增的模組，沒有單一對應的 C++ 檔。
//!
//! 分四類：
//!
//! | 類別 | 函式 | 說明 |
//! |---|---|---|
//! | 存取子 | [`Mission::sfx_object_mut`]、[`Mission::get_minimap_mut`] | C++ 回傳非 const 指標，戰場選單改 sfx 物件的動畫與位置、小地圖改目標 |
//! | 設定目前任務 | [`MissionManager::set_mission`] | 把 `create_mission` 建立、沒有地表的任務設為目前任務，遊戲層的測試用 |
//! | 行人到幹員的轉移 | [`Mission::ped_transfer_weapons`] | `WeaponHolder::transferWeapons` 的行人版，任務結束時把武器交回冷凍艙 |
//! | kernel-sim 第二段的空殼 | `ped_stop_using_weapon` 等 | `ped.cpp`、`pedactions.cpp` 的函式，由行人線移植 |
//!
//! 空殼在「什麼都不用做」的情況照 C++ 直接返回（例如沒有使用中的武器時 `stopUsingWeapon` 不做事），
//! 其餘情況 `unimplemented!("kernel-sim 第二段：…")`。行人線合併時若出現同名函式，刪掉本檔的版本，
//! 簽名不同時改遊戲層的呼叫處。

use crate::ia::actions::{ActionId, ActionType};
use crate::mgr::mission_manager::MissionManager;
use crate::model::ids::{PedId, VehicleId, WeaponId};
use crate::model::map::MiniMap;
use crate::model::mission::{Mission, SimEnv};
use crate::model::position::WorldPoint;
use crate::model::sfx_object::SfxObject;
use crate::model::weapon::WeaponType;
use crate::model::weapon_holder::WeaponHolder;

impl Mission {
    /// 對應非 const 的 `sfxObjects(i)`。
    pub fn sfx_object_mut(&mut self, i: usize) -> &mut SfxObject {
        &mut self.sfx_objects[i]
    }

    /// 對應非 const 的 `getMiniMap()`。
    pub fn get_minimap_mut(&mut self) -> &mut MiniMap {
        &mut self.minimap
    }

    /// 對應 `WeaponHolder::transferWeapons(anotherHolder)`，持有者是行人：依序移除第一把武器（選取中的先取消選取），
    /// 停用，手槍補滿，再加入 `another_holder`。對方放不下的武器就此消失（同 C++）。
    ///
    /// 任務的武器 arena 保留原本的實例，交給幹員的是複本（id 相同）；任務隨後就被刪除。
    pub fn ped_transfer_weapons(&mut self, pid: PedId, another_holder: &mut WeaponHolder, env: &mut SimEnv<'_>) {
        while self.peds[pid.index()].num_weapons() > 0 {
            let Some(wid) = self.ped_remove_weapon_at_index(pid, 0, env) else {
                break;
            };
            let w = &mut self.weapons[wid.index()];
            w.deactivate();
            // 手槍自動補滿
            if w.is_instance_of(WeaponType::Pistol) {
                w.reload();
            }
            another_holder.add_weapon(w.clone());
        }
    }

    /// 對應 `PedInstance::stopUsingWeapon`：結束使用中的武器動作。沒有使用中的武器時不做事。
    pub fn ped_stop_using_weapon(&mut self, pid: PedId, _env: &mut SimEnv<'_>) {
        if !self.peds[pid.index()].is_using_weapon() {
            return;
        }
        unimplemented!("kernel-sim 第二段：UseWeaponAction::stop")
    }

    /// 對應 `PedInstance::stopShooting`：使用中的武器動作是射擊時結束它。
    pub fn ped_stop_shooting(&mut self, pid: PedId, _env: &mut SimEnv<'_>) {
        let p = &self.peds[pid.index()];
        if !p.use_weapon_action.as_ref().is_some_and(|a| a.action_type == ActionType::Shoot) {
            return;
        }
        unimplemented!("kernel-sim 第二段：UseWeaponAction::stop")
    }

    /// 對應 `PedInstance::updateShootingTarget(aimedPt)`：射擊動作改瞄準 `aimed_pt`。
    pub fn ped_update_shooting_target(&mut self, pid: PedId, _aimed_pt: &WorldPoint) {
        let p = &self.peds[pid.index()];
        if !p.use_weapon_action.as_ref().is_some_and(|a| a.action_type == ActionType::Shoot) {
            return;
        }
        unimplemented!("kernel-sim 第二段：ShootAction::setAimedAt")
    }

    /// 對應 `PedInstance::commitSuicide`。
    pub fn ped_commit_suicide(&mut self, _pid: PedId, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：PedInstance::commitSuicide")
    }

    /// 對應 `PedInstance::addActionShootAt(aimedLocW)`。
    pub fn ped_add_action_shoot_at(&mut self, _pid: PedId, _aimed_loc_w: &WorldPoint, _env: &mut SimEnv<'_>) -> u8 {
        unimplemented!("kernel-sim 第二段：PedInstance::addActionShootAt")
    }

    /// 對應 `PedInstance::createActionPickup(pWeapon)`。
    pub fn ped_create_action_pickup(&mut self, _pid: PedId, _weapon: WeaponId) -> ActionId {
        unimplemented!("kernel-sim 第二段：PedInstance::createActionPickup")
    }

    /// 對應 `PedInstance::addActionFollowPed(pPed)`。
    pub fn ped_add_action_follow_ped(&mut self, _pid: PedId, _target: PedId, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：PedInstance::addActionFollowPed")
    }

    /// 對應 `PedInstance::addActionPutdown(weaponIndex, appendAction)`。
    pub fn ped_add_action_putdown(&mut self, _pid: PedId, _weapon_index: u8, _append_action: bool, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：PedInstance::addActionPutdown")
    }

    /// 對應 `PedInstance::informPersuadedToEnterVehicle(pVehicle)`：通知被說服的行人上車。沒有被說服的行人時不做事。
    pub fn ped_inform_persuaded_to_enter_vehicle(&mut self, pid: PedId, _vehicle: VehicleId, _env: &mut SimEnv<'_>) {
        if self.peds[pid.index()].persuaded_set.is_empty() {
            return;
        }
        unimplemented!("kernel-sim 第二段：Behaviour::handleBehaviourEvent(kBehvEvtEnterVehicle)")
    }

    /// 對應 `PedInstance::dropPersuadedFromCar(pCar)`：被說服的行人一起下車。沒有被說服的行人時不做事。
    pub fn ped_drop_persuaded_from_car(&mut self, pid: PedId, _car: VehicleId, _env: &mut SimEnv<'_>) {
        if self.peds[pid.index()].persuaded_set.is_empty() {
            return;
        }
        unimplemented!("kernel-sim 第二段：PedInstance::dropPersuadedFromCar")
    }
}

impl MissionManager {
    /// 直接設定目前任務。C++ 沒有對應函式：任務只由 `loadMission` 建立。
    ///
    /// 給遊戲層在地表（`set_surfaces`）移植前測試戰場畫面：以 `create_mission` 建立任務後放進來。
    pub fn set_mission(&mut self, mission: Option<Mission>) {
        self.mission = mission;
    }
}
