// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/modowner.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 能裝改造的物件（幹員、行人）共用的六個欄位，每種改造類型一格。C++ 的 `ModOwner` 是基底類別，
//! Rust 版是 `Agent::mods`、kernel-sim 行人的 `mods` 欄位。
//!
//! `Mod` 以值複製進欄位（見 [`crate::model::game_mod`]）。`ModType::Unknown` 沒有欄位：C++ 會讀寫 `slots_[6]`
//! 越界，Rust 版的 `add_mod` 略過、`can_have_mod` 與 `has_minimum_version_of_mod` 回 false。

use super::game_mod::{Mod, ModType, ModVersion};

/// 對應 C++ `ModOwner`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModOwner {
    slots: [Option<Mod>; 6],
}

impl ModOwner {
    pub fn new() -> Self {
        ModOwner::default()
    }

    /// 能否裝上這個改造：沒有同類型改造，或已裝的版本比新的低。`None` 回 false。
    pub fn can_have_mod(&self, new_mod: Option<&Mod>) -> bool {
        let Some(new_mod) = new_mod else {
            return false;
        };
        let Some(idx) = new_mod.get_type().slot_index() else {
            return false;
        };

        match &self.slots[idx] {
            // 已有同類型：新版本比已裝的高才能換
            Some(cur) => cur.get_version() < new_mod.get_version(),
            // 沒有同類型：可以裝
            None => true,
        }
    }

    /// 裝上改造，同類型的舊改造被取代。`None` 與 `Unknown` 類型不做事。
    pub fn add_mod(&mut self, new_mod: Option<&Mod>) {
        if let Some(m) = new_mod
            && let Some(idx) = m.get_type().slot_index()
        {
            self.slots[idx] = Some(m.clone());
        }
    }

    /// 第 `n` 格（0 到 5）的改造。C++ 以 `assert(n < 6)` 檢查。
    pub fn slot(&self, n: usize) -> Option<&Mod> {
        debug_assert!(n < 6);
        self.slots.get(n).and_then(Option::as_ref)
    }

    /// 指定類型的改造，對應 C++ 的 `slots_[Mod::MOD_xxx]`。
    pub fn slot_of_type(&self, t: ModType) -> Option<&Mod> {
        t.slot_index().and_then(|i| self.slots[i].as_ref())
    }

    /// 是否裝有指定類型、版本不低於 `version` 的改造。
    pub fn has_minimum_version_of_mod(&self, t: ModType, version: ModVersion) -> bool {
        self.slot_of_type(t)
            .is_some_and(|m| m.get_version() >= version)
    }

    /// 清空所有欄位。
    pub fn clear_slots(&mut self) {
        self.slots = Default::default();
    }

    /// 裝有胸部改造時回復生命的週期（毫秒），沒有回 0。C++ 的 TODO：各版本尚未區分時間。
    pub fn get_health_regeneration_period(&self) -> u16 {
        if let Some(m) = self.slot_of_type(ModType::Chest)
            && m.get_version() >= ModVersion::V1
        {
            return 4000;
        }
        0
    }

    /// 腿部改造的速度倍率，沒有改造為 1。
    pub fn get_speed_multiplier(&self) -> f32 {
        if let Some(m) = self.slot_of_type(ModType::Legs) {
            return match m.get_version() {
                ModVersion::V1 => 1.10_f32,
                ModVersion::V2 => 1.20_f32,
                ModVersion::V3 => 1.30_f32,
            };
        }
        1.0_f32
    }

    /// 最大負重。手臂決定基本值，腿部再加成。
    pub fn get_max_weight(&self) -> i32 {
        let mut capacity: i32 = 5; // 沒有改造時的基本值

        if let Some(m) = self.slot_of_type(ModType::Arms) {
            capacity = match m.get_version() {
                ModVersion::V1 => 10,
                ModVersion::V2 => 20,
                ModVersion::V3 => 200,
            };
        }

        if let Some(m) = self.slot_of_type(ModType::Legs) {
            match m.get_version() {
                ModVersion::V1 => capacity = capacity * 3 / 2, // 1.5 倍，整數運算
                ModVersion::V2 => capacity *= 2,
                ModVersion::V3 => capacity *= 3,
            }
        }

        capacity
    }

    /// 把自己的改造複製到另一個擁有者，只覆蓋有改造的欄位。
    pub fn transfer_mods(&self, mod_owner: &mut ModOwner) {
        for m in &self.slots {
            mod_owner.add_mod(m.as_ref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(t: ModType, v: ModVersion) -> Mod {
        Mod::new("m", t, v, 0, "d", 1, 2)
    }

    #[test]
    fn can_have_and_add_mod() {
        let mut o = ModOwner::new();
        let legs1 = m(ModType::Legs, ModVersion::V1);
        let legs2 = m(ModType::Legs, ModVersion::V2);
        assert!(!o.can_have_mod(None));
        assert!(o.can_have_mod(Some(&legs1)));
        o.add_mod(Some(&legs1));
        assert!(!o.can_have_mod(Some(&legs1)));
        assert!(o.can_have_mod(Some(&legs2)));
        o.add_mod(Some(&legs2));
        assert!(!o.can_have_mod(Some(&legs1)));
        assert_eq!(o.slot(0).map(Mod::get_version), Some(ModVersion::V2));
        assert!(o.slot(1).is_none());
        // Unknown 與 None 不做事
        let unknown = m(ModType::Unknown, ModVersion::V3);
        assert!(!o.can_have_mod(Some(&unknown)));
        o.add_mod(Some(&unknown));
        o.add_mod(None);
        assert_eq!(o, {
            let mut e = ModOwner::new();
            e.add_mod(Some(&legs2));
            e
        });
        o.clear_slots();
        assert_eq!(o, ModOwner::new());
    }

    #[test]
    fn minimum_version() {
        let mut o = ModOwner::new();
        assert!(!o.has_minimum_version_of_mod(ModType::Brain, ModVersion::V1));
        o.add_mod(Some(&m(ModType::Brain, ModVersion::V2)));
        assert!(o.has_minimum_version_of_mod(ModType::Brain, ModVersion::V1));
        assert!(o.has_minimum_version_of_mod(ModType::Brain, ModVersion::V2));
        assert!(!o.has_minimum_version_of_mod(ModType::Brain, ModVersion::V3));
        assert!(!o.has_minimum_version_of_mod(ModType::Unknown, ModVersion::V1));
    }

    #[test]
    fn derived_values() {
        let mut o = ModOwner::new();
        assert_eq!(o.get_health_regeneration_period(), 0);
        assert_eq!(o.get_speed_multiplier(), 1.0);
        assert_eq!(o.get_max_weight(), 5);

        o.add_mod(Some(&m(ModType::Chest, ModVersion::V1)));
        assert_eq!(o.get_health_regeneration_period(), 4000);

        o.add_mod(Some(&m(ModType::Legs, ModVersion::V1)));
        assert_eq!(o.get_speed_multiplier(), 1.10_f32);
        assert_eq!(o.get_max_weight(), 7); // 5 * 3 / 2 = 7（整數）
        o.add_mod(Some(&m(ModType::Legs, ModVersion::V2)));
        assert_eq!(o.get_speed_multiplier(), 1.20_f32);
        assert_eq!(o.get_max_weight(), 10);
        o.add_mod(Some(&m(ModType::Legs, ModVersion::V3)));
        assert_eq!(o.get_speed_multiplier(), 1.30_f32);
        assert_eq!(o.get_max_weight(), 15);

        o.add_mod(Some(&m(ModType::Arms, ModVersion::V1)));
        assert_eq!(o.get_max_weight(), 30); // 10 * 3
        o.add_mod(Some(&m(ModType::Arms, ModVersion::V2)));
        assert_eq!(o.get_max_weight(), 60);
        o.add_mod(Some(&m(ModType::Arms, ModVersion::V3)));
        assert_eq!(o.get_max_weight(), 600);
        o.add_mod(Some(&m(ModType::Legs, ModVersion::V1)));
        // 新版本較低時 add_mod 仍會直接覆蓋（C++ 不檢查，檢查在 can_have_mod）
        assert_eq!(o.get_max_weight(), 300); // 200 * 3 / 2
    }

    #[test]
    fn transfer_mods_only_overwrites_filled_slots() {
        let mut a = ModOwner::new();
        a.add_mod(Some(&m(ModType::Eyes, ModVersion::V3)));
        let mut b = ModOwner::new();
        b.add_mod(Some(&m(ModType::Eyes, ModVersion::V1)));
        b.add_mod(Some(&m(ModType::Heart, ModVersion::V2)));
        a.transfer_mods(&mut b);
        assert_eq!(
            b.slot_of_type(ModType::Eyes).map(Mod::get_version),
            Some(ModVersion::V3)
        );
        assert_eq!(
            b.slot_of_type(ModType::Heart).map(Mod::get_version),
            Some(ModVersion::V2)
        );
        assert!(b.slot_of_type(ModType::Legs).is_none());
    }
}
