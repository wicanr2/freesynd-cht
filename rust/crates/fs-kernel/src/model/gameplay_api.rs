// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲層（fs-game 第二段）呼叫、kernel 尚未提供的任務 API。Rust 版新增的模組，沒有單一對應的 C++ 檔。
//!
//! 分三類：
//!
//! | 類別 | 函式 | 說明 |
//! |---|---|---|
//! | 存取子 | [`Mission::sfx_object_mut`]、[`Mission::get_minimap_mut`] | C++ 回傳非 const 指標，戰場選單改 sfx 物件的動畫與位置、小地圖改目標 |
//! | 設定目前任務 | [`MissionManager::set_mission`] | 把 `create_mission` 建立、沒有地表的任務設為目前任務，遊戲層的測試用 |
//! | 行人到幹員的轉移 | [`Mission::ped_transfer_weapons`] | `WeaponHolder::transferWeapons` 的行人版，任務結束時把武器交回冷凍艙 |

use crate::mgr::mission_manager::MissionManager;
use crate::model::ids::PedId;
use crate::model::map::MiniMap;
use crate::model::mission::{Mission, SimEnv};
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
}

impl MissionManager {
    /// 直接設定目前任務。C++ 沒有對應函式：任務只由 `loadMission` 建立。
    ///
    /// 給遊戲層在地表（`set_surfaces`）移植前測試戰場畫面：以 `create_mission` 建立任務後放進來。
    pub fn set_mission(&mut self, mission: Option<Mission>) {
        self.mission = mission;
    }
}
