// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 FreeSynd `kernel/include/fs-kernel/model/shot.h` 與 `kernel/src/model/shot.cpp`：射擊、爆炸與投射物。
//!
//! 本檔目前只有占位型別與空殼，內容由 kernel-sim 第二段（射擊）移植；移植時在本檔加上 `shot.h`、`shot.cpp` 的來源行。
//!
//! C++ 的 `Shot` 類別階層（`InstantImpactShot`、`Explosion`、`GaussGunShot`、`FlamerShot`）改成：
//!
//! - 立即命中與爆炸不留在任務中，寫成 `impl Mission` 方法（[`Mission::inflict_instant_impact`]、[`Mission::create_explosion`]）。
//! - 投射物存在 `Mission::projectile_shots`，以 [`ProjectileShot`] 加 [`ProjectileKind`] 表示，每個 tick 由
//!   [`Mission::projectile_animate`] 推進，`life_over` 為真時由 `handle_tick` 移除。

use super::damage::DamageToInflict;
use super::ids::ObjRef;
use super::mission::{Mission, SimEnv};
use super::position::WorldPoint;

/// 投射物的種類與各自的欄位。
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectileKind {
    /// `GaussGunShot`。`last_anim_dist` 是上一個軌跡動畫的位置。
    GaussGun { last_anim_dist: f64 },
    /// `FlamerShot`。C++ 的 `pFlame_` 指向任務擁有的 `SFXObject`；Rust 版記 sfx 物件的 id，
    /// 第二段可改成其他穩定的參照（`sfx_objects` 會在 `handle_tick` 中移除元素，索引不穩定）。
    Flamer { flame: Option<u16> },
}

/// 對應 C++ `ProjectileShot` 的欄位。
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectileShot {
    pub dmg: DamageToInflict,
    pub life_over: bool,
    pub start_move: bool,
    pub speed: f64,
    pub cur_pos_w: WorldPoint,
    pub target_loc_w: WorldPoint,
    pub inc_x: f64,
    pub inc_y: f64,
    pub inc_z: f64,
    pub distance_max: f64,
    pub current_distance: f64,
    pub draw_impact: bool,
    pub shootable_hit: Option<ObjRef>,
    pub kind: ProjectileKind,
}

impl ProjectileShot {
    /// 對應 `isLifeOver()`。
    pub fn is_life_over(&self) -> bool {
        self.life_over
    }
}

// ---- kernel-sim 第二段（射擊）的空殼 ----

impl Mission {
    /// 對應 `Explosion::createExplosion(pMission, pOwner, range, dmgValue = 16)`：在 `owner` 的位置爆炸。
    pub fn create_explosion(&mut self, _env: &mut SimEnv<'_>, _owner: ObjRef, _range: f64, _dmg_value: i32) {
        unimplemented!("kernel-sim 第二段：射擊")
    }

    /// 對應 `Explosion::createExplosion(pMission, pOwner, location, range, dmgValue)`：在指定位置爆炸。
    pub fn create_explosion_at(
        &mut self,
        _env: &mut SimEnv<'_>,
        _owner: Option<ObjRef>,
        _location: &WorldPoint,
        _range: f64,
        _dmg_value: i32,
    ) {
        unimplemented!("kernel-sim 第二段：射擊")
    }

    /// 對應 `InstantImpactShot shot(dmg); shot.inflictDamage(pMission);`。
    pub fn inflict_instant_impact(&mut self, _dmg: &DamageToInflict, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：射擊")
    }

    /// 對應 `addProjectileShot(std::make_unique<GaussGunShot>(dmg))`。
    pub fn add_gauss_gun_shot(&mut self, _dmg: &DamageToInflict, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：射擊")
    }

    /// 對應 `addProjectileShot(std::make_unique<FlamerShot>(pMission, dmg))`。建構時會產生火焰的 sfx 物件。
    pub fn add_flamer_shot(&mut self, _dmg: &DamageToInflict, _env: &mut SimEnv<'_>) {
        unimplemented!("kernel-sim 第二段：射擊")
    }

    /// 對應 `ProjectileShot::animate(elapsed, pMission)`：推進第 `idx` 個投射物。
    pub(crate) fn projectile_animate(&mut self, _idx: usize, _elapsed: u32, _env: &mut SimEnv<'_>) -> bool {
        unimplemented!("kernel-sim 第二段：射擊")
    }
}
