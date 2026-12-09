// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 FreeSynd `kernel/include/fs-kernel/model/weaponholder.h` 與 `kernel/src/model/weaponholder.cpp` 中**幹員庫存**的一半。
//!
//! `WeaponHolder` 在 C++ 是 `Agent` 與 `PedInstance` 共同的基底類別。依 ADR 0002 補充一節拆成兩半：
//!
//! - 本檔：庫存本身，`Vec<WeaponInstance>` 的增刪、查詢、轉移、重量，給 `Agent` 用（任務外）。
//! - kernel-sim：行人的武器選取（`selectedWeapon_`、`selectWeapon`、`selectShootingWeaponWithAmmo`、
//!   `selectShootingWeaponWithSameTypeFirst`、`selectMedikitOrShield`、`selectRequiredWeapon`、`canSelectWeapon` 與
//!   `handleWeapon*` 虛擬函式）以 `WeaponId` 操作，寫成 `impl Mission`。
//!
//! 因為選取邏輯不在這一半，本檔不宣告已移植 `weaponholder.cpp`（worklist 的 `mod-kernel-weaponholder` 由 kernel-sim 收尾）。
//! 幹員在冷凍艙內從不選取武器，所以 C++ `removeWeapon` 先取消選取的那一步在這裡不存在。
//!
//! C++ 以指標辨識同一把武器，Rust 以 `WeaponInstance::obj_id` 辨識。

use super::weapon::{WeaponInstance, WeaponType};

/// 幹員最多可攜帶的武器數（`kMaxHoldedWeapons`，`uint8_t`）。
pub const MAX_HELD_WEAPONS: u8 = 8;

/// 武器庫存。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WeaponHolder {
    weapons: Vec<WeaponInstance>,
}

impl WeaponHolder {
    pub fn new() -> Self {
        WeaponHolder::default()
    }

    pub fn num_weapons(&self) -> usize {
        self.weapons.len()
    }

    /// 第 `n` 把武器。C++ 以 `assert(n < size)` 檢查，超出範圍時 Rust 回 `None`。
    pub fn weapon(&self, n: usize) -> Option<&WeaponInstance> {
        debug_assert!(n < self.weapons.len());
        self.weapons.get(n)
    }

    pub fn weapon_mut(&mut self, n: usize) -> Option<&mut WeaponInstance> {
        debug_assert!(n < self.weapons.len());
        self.weapons.get_mut(n)
    }

    /// 全部武器，依加入順序。
    pub fn weapons(&self) -> &[WeaponInstance] {
        &self.weapons
    }

    /// 把武器加到庫存尾端並設為不可繪製。庫存已滿（8 把）或庫存內已有同 `obj_id` 的武器時不做事。
    /// 回傳是否加入；沒加入時 `w` 被丟棄，與 C++ 把指標留在呼叫端等價。
    pub fn add_weapon(&mut self, mut w: WeaponInstance) -> bool {
        if self.weapons.len() < usize::from(MAX_HELD_WEAPONS)
            && !self.weapons.iter().any(|x| x.obj_id == w.obj_id)
        {
            w.set_drawable(false);
            self.weapons.push(w);
            return true;
        }
        false
    }

    /// 移除第 `n` 把武器並清除持有者。超出範圍回 `None`。
    pub fn remove_weapon_at_index(&mut self, n: usize) -> Option<WeaponInstance> {
        if n < self.weapons.len() {
            let mut w = self.weapons.remove(n);
            w.set_owner(None);
            return Some(w);
        }
        None
    }

    /// 移除 `obj_id` 對應的武器並清除持有者。庫存內沒有時回 `None`。
    pub fn remove_weapon(&mut self, obj_id: u16) -> Option<WeaponInstance> {
        let pos = self.weapons.iter().position(|x| x.obj_id == obj_id)?;
        self.remove_weapon_at_index(pos)
    }

    /// 是否有指定類型的武器。
    pub fn has_weapon(&self, weapon_type: WeaponType) -> bool {
        self.weapons.iter().any(|w| w.is_instance_of(weapon_type))
    }

    /// 把全部武器移到另一個庫存：停用、手槍自動補滿，再依 `add_weapon` 的規則加入。
    /// 對方放不下的武器就此消失（C++ 同樣把指標移出後不再有人持有）。
    pub fn transfer_weapons(&mut self, another_holder: &mut WeaponHolder) {
        while self.num_weapons() > 0 {
            let Some(mut wi) = self.remove_weapon_at_index(0) else {
                break;
            };
            wi.deactivate();
            // 手槍自動補滿
            if wi.is_instance_of(WeaponType::Pistol) {
                wi.reload();
            }
            another_holder.add_weapon(wi);
        }
    }

    /// 庫存總重量，空庫存為 0。
    pub fn get_inventory_weight(&self) -> i32 {
        self.weapons.iter().map(WeaponInstance::get_weight).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::PedId;
    use crate::model::test_support::{test_ctx_en, weapon};
    use std::sync::Arc;

    use crate::model::weapon::Weapon;

    struct Fixture {
        scanner: WeaponInstance,
        energy: WeaponInstance,
        pistol1: WeaponInstance,
        pistol2: WeaponInstance,
        pistol_class: Arc<Weapon>,
    }

    /// 對應 C++ `weaponholdertest.cpp` 的測試物件：id 0 到 3。
    fn fixture() -> Fixture {
        let ctx = test_ctx_en();
        let scanner_class = weapon(&ctx, WeaponType::Scanner);
        let energy_class = weapon(&ctx, WeaponType::EnergyShield);
        let pistol_class = weapon(&ctx, WeaponType::Pistol);
        Fixture {
            scanner: WeaponInstance::new(scanner_class, 0, -1),
            energy: WeaponInstance::new(energy_class, 1, -1),
            pistol1: WeaponInstance::new(Arc::clone(&pistol_class), 2, -1),
            pistol2: WeaponInstance::new(Arc::clone(&pistol_class), 3, 0),
            pistol_class,
        }
    }

    #[test]
    fn add_and_remove_weapons() {
        let f = fixture();
        let mut holder = WeaponHolder::new();
        assert_eq!(holder.num_weapons(), 0);

        assert!(holder.add_weapon(f.pistol1.clone()));
        assert_eq!(holder.num_weapons(), 1);
        assert!(holder.add_weapon(f.energy.clone()));
        assert_eq!(holder.num_weapons(), 2);

        // 同一把武器不能重複加入
        assert!(!holder.add_weapon(f.energy.clone()));
        assert_eq!(holder.num_weapons(), 2);

        assert!(holder.remove_weapon(f.pistol1.obj_id).is_some());
        assert_eq!(holder.num_weapons(), 1);
        // 已經不在庫存內
        assert!(holder.remove_weapon(f.pistol1.obj_id).is_none());

        assert!(holder.remove_weapon_at_index(0).is_some());
        assert_eq!(holder.num_weapons(), 0);
        assert!(holder.remove_weapon_at_index(0).is_none());
    }

    #[test]
    fn has_weapon_by_type() {
        let f = fixture();
        let mut holder = WeaponHolder::new();
        assert!(!holder.has_weapon(WeaponType::Scanner));
        holder.add_weapon(f.pistol1.clone());
        assert!(!holder.has_weapon(WeaponType::Scanner));
        holder.add_weapon(f.scanner.clone());
        assert!(holder.has_weapon(WeaponType::Scanner));
        assert!(holder.has_weapon(WeaponType::Pistol));
    }

    #[test]
    fn inventory_weight_sums_class_weights() {
        let f = fixture();
        let mut holder = WeaponHolder::new();
        assert_eq!(holder.get_inventory_weight(), 0);
        holder.add_weapon(f.pistol1.clone());
        holder.add_weapon(f.energy.clone());
        holder.add_weapon(f.scanner.clone());
        holder.add_weapon(f.pistol2.clone());
        assert_eq!(holder.get_inventory_weight(), 11);
    }

    #[test]
    fn holds_at_most_eight_weapons() {
        let f = fixture();
        let mut holder = WeaponHolder::new();
        for id in 0..10u16 {
            let added = holder.add_weapon(WeaponInstance::new(
                Arc::clone(&f.pistol_class),
                100 + id,
                -1,
            ));
            assert_eq!(added, id < u16::from(MAX_HELD_WEAPONS));
        }
        assert_eq!(holder.num_weapons(), 8);
        assert_eq!(holder.weapon(7).map(|w| w.obj_id), Some(107));
    }

    #[test]
    fn added_weapon_is_not_drawable_and_removed_weapon_loses_owner() {
        let f = fixture();
        let mut holder = WeaponHolder::new();
        let mut w = f.pistol1.clone();
        w.set_owner(Some(PedId(3)));
        assert!(w.is_drawable());
        holder.add_weapon(w);
        assert!(!holder.weapon(0).unwrap().is_drawable());
        holder.weapon_mut(0).unwrap().set_owner(Some(PedId(4)));
        let removed = holder.remove_weapon_at_index(0).unwrap();
        assert!(!removed.has_owner());
    }

    #[test]
    fn transfer_deactivates_and_reloads_pistols() {
        let f = fixture();
        let mut from = WeaponHolder::new();
        let mut to = WeaponHolder::new();
        let mut energy = f.energy.clone();
        energy.activate();
        from.add_weapon(f.pistol2.clone()); // 彈藥 0 的手槍
        from.add_weapon(energy);
        assert_eq!(f.pistol2.ammo_remaining(), 0);

        from.transfer_weapons(&mut to);
        assert_eq!(from.num_weapons(), 0);
        assert_eq!(to.num_weapons(), 2);
        // 手槍補滿，護盾停用
        assert_eq!(to.weapon(0).unwrap().ammo_remaining(), 13);
        assert!(!to.weapon(1).unwrap().is_activated());
    }

    #[test]
    fn transfer_drops_weapons_that_do_not_fit() {
        let f = fixture();
        let mut from = WeaponHolder::new();
        let mut to = WeaponHolder::new();
        for id in 0..8u16 {
            to.add_weapon(WeaponInstance::new(
                Arc::clone(&f.pistol_class),
                200 + id,
                -1,
            ));
        }
        from.add_weapon(f.pistol1.clone());
        from.transfer_weapons(&mut to);
        assert_eq!(from.num_weapons(), 0);
        assert_eq!(to.num_weapons(), 8);
        assert!(to.weapons().iter().all(|w| w.obj_id != f.pistol1.obj_id));
    }
}
