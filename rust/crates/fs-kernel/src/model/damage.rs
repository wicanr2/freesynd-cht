// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/damage.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 武器造成的傷害種類與一次傷害的描述。C++ 的 `ShootableMapObject *d_owner`、`WeaponInstance *pWeapon`
//! 改成 [`ObjRef`] 與 [`WeaponId`]。

use super::ids::{ObjRef, WeaponId};
use super::position::WorldPoint;

/// 對應 C++ `DamageType`，位元遮罩，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
pub enum DamageType {
    #[default]
    None = 0x0000,
    Bullet = 0x0001,
    Laser = 0x0002,
    Burn = 0x0004,
    Explosion = 0x0008,
    /// 車輛或門造成的碰撞。
    Collision = 0x0010,
    Persuasion = 0x0020,
}

impl DamageType {
    /// 遮罩值，`WeaponManager::get_available_for_dmg_type` 等用來做位元比對。
    pub const fn bits(self) -> u32 {
        self as u32
    }
}

/// 對應 C++ `DamageToInflict`：對一個可射擊物件造成的傷害。
///
/// C++ 以 `DamageToInflict d;` 宣告時欄位未初始化，各呼叫點只設用得到的欄位；Rust 的 `Default` 全部取零值。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DamageToInflict {
    /// 傷害種類。
    pub dtype: DamageType,
    /// 傷害範圍。
    pub range: f64,
    /// 傷害值。
    pub dvalue: i32,
    /// 傷害來的方向，256 等分的角度。
    pub ddir: i32,
    /// 瞄準點。
    pub aimed_loc_w: WorldPoint,
    /// 射擊的起點。
    pub origin_loc_w: WorldPoint,
    /// 造成傷害的物件（C++ `d_owner`）。
    pub d_owner: Option<ObjRef>,
    /// 產生這次傷害的武器（C++ `pWeapon`）。
    pub weapon: Option<WeaponId>,
}
