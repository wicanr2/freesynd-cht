// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 C++ `kernel/include/fs-kernel/model/` 與 `kernel/src/model/`。
//!
//! 任務外資料層（kernel-meta）：
//!
//! | C++ | Rust |
//! |---|---|
//! | `agent.h`、`agent.cpp` | [`agent`] |
//! | `ipastim.h`、`ipastim.cpp` | [`ipa_stim`] |
//! | `mod.h`、`mod.cpp` | [`game_mod`]（`mod` 是 Rust 關鍵字） |
//! | `modowner.h` | [`mod_owner`] |
//! | `research.h`、`research.cpp` | [`research`] |
//! | `time.h`、`time.cpp` | [`time`] |
//! | `weapon.h`、`weapon.cpp` | [`weapon`] |
//! | `weaponholder.h`、`weaponholder.cpp` 的庫存部分 | [`weapon_holder`] |
//! | 無（C++ 的靜態計數器） | [`id_counters`] |
//!
//! 任務模擬層（kernel-sim）：
//!
//! | C++ | Rust |
//! |---|---|
//! | `mapobject.h`、`mapobject.cpp` | [`map_object`] |
//! | `map.h`、`map.cpp` | [`map`] |
//! | `leveldata.h` | [`level_data`] |
//! | `damage.h` | [`damage`] |
//! | `path.h` | [`path`] |
//! | `pathsurfaces.h` | [`path_surfaces`] |
//! | `static.h`、`static.cpp` | [`statics`]（`static` 是 Rust 關鍵字） |
//! | `vehicle.h`、`vehicle.cpp` | [`vehicle`] |
//! | `train.h`、`train.cpp` | [`train`] |
//! | `sfxobject.h`、`sfxobject.cpp` | [`sfx_object`] |
//! | `squad.h`、`squad.cpp` | [`squad`] |
//! | `objectivedesc.h`、`objectivedesc.cpp` | [`objective_desc`] |
//! | `missionbriefing.h`、`missionbriefing.cpp` | [`mission_briefing`] |
//! | `mission.h`、`mission.cpp` 到 `isStairs` | [`mission`] |
//! | `mission.cpp` 的 `setSurfaces` 到檔尾 | [`mission_surfaces`]（第二段，目前是空殼） |
//! | `ped.h`、`ped.cpp` 的資料部分 | [`ped`] |
//! | `weaponholder.h`、`weaponholder.cpp` 的行人部分 | [`ped_weapons`] |
//! | `pedactions.cpp` | [`ped_actions`]（載入用的鏈結操作；其餘第二段） |
//! | `pedpathfinding.cpp` | [`ped_pathfinding`]（第二段，目前是空殼） |
//! | `shot.h`、`shot.cpp` | [`shot`]（第二段，目前是占位型別與空殼） |
//! | 無（C++ 的整數與浮點數轉型） | [`cpp_cast`] |
//! | 無（載入後的欄位摘要，對拍用） | [`mission_dump`] |
//! | 無（遊戲層需要的存取子、行人到幹員的武器轉移、第二段函式的空殼） | [`gameplay_api`] |
//!
//! ## 擁有權
//!
//! - [`mission::Mission`] 擁有任務中的全部物件（ADR 0002 的 arena），物件之間以 [`ids`] 的編號互相參照。
//!   C++ 的虛擬函式改成 `impl Mission` 的方法，第一個參數是物件編號，例如 `mission.ped_select_weapon(pid, wid, env)`。
//! - 地圖由 [`crate::mgr::map_manager::MapManager`] 快取，以 `Arc<map::Map>` 分給 `Mission` 與 `MissionBriefing`。
//!   地圖載入（含修補）後不再變動，所以共用不需要內部可變性。C++ 也是 `MapManager` 擁有、其他物件持裸指標。
//! - `AnimationManager`、`IdCounters` 不屬於任務，tick 時以 [`mission::SimEnv`] 傳入，載入時以
//!   [`crate::mgr::mission_manager::LoadEnv`] 傳入。
//!
//! ## 以指標排序的容器
//!
//! C++ 有幾個以物件指標為鍵的 `std::set`／`std::map`（行人的 `hostiles_found_`、`friends_found_`、`persuadedSet_` 等），
//! 走訪順序是記憶體位址順序。Rust 版改以 [`ids::ObjRef`]／[`ids::PedId`] 為鍵，順序為種類（行人、車輛、靜態物件、武器）
//! 再依 arena 索引。C++ 的位址順序每次執行都可能不同，這個差異不影響對拍的可重現性，但第二段移植依賴走訪順序的邏輯
//! （例如「找最近的敵人」在距離相同時取哪一個）時要留意。

pub mod agent;
pub mod briefing_public;
pub mod cpp_cast;
pub mod damage;
pub mod game_mod;
pub mod gameplay_api;
pub mod id_counters;
pub mod ids;
pub mod ipa_stim;
pub mod level_data;
pub mod map;
pub mod map_object;
pub mod mission;
pub mod mission_briefing;
pub mod mission_dump;
pub mod mission_surfaces;
pub mod mod_owner;
pub mod objective_desc;
pub mod path;
pub mod path_surfaces;
pub mod ped;
pub mod ped_actions;
pub mod ped_pathfinding;
pub mod ped_weapons;
pub mod position;
pub mod research;
pub mod sfx_object;
pub mod shot;
pub mod squad;
pub mod statics;
pub mod time;
pub mod train;
pub mod vehicle;
pub mod weapon;
pub mod weapon_holder;

#[cfg(test)]
pub(crate) mod test_support;
