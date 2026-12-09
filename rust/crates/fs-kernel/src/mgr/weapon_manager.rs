// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/weaponmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/weaponmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 武器類別的管理者。C++ 的單例 `g_weaponMgr` 改成一般結構，由 `GameSession` 持有並以參數傳入。
//!
//! 與 C++ 的結構差異：
//!
//! - `all_game_weapons_` 與 `preFetch_` 合併成 `all_game_weapons`。`preFetch_` 只是讓 `getWeapon` 回傳的指標一直有效的快取，
//!   `Weapon` 建立後不變，用 `Arc<Weapon>` 共用，不需要這一層。
//! - `Weapon::submittedToSearch_` 旗標放在這裡（[`WeaponManager::was_submitted_to_search`] 等），
//!   見 [`crate::model::weapon`] 的說明。
//! - `availableWeapons_` 是 `VectorModel<Weapon*>`；Rust 的元素是 [`WeaponListItem`]（類型加顯示名稱），
//!   需要 `Weapon` 本身時用 [`WeaponManager::get_weapon`] 依類型查。
//! - C++ 的 `getWeapon` 找不到武器時回 NULL，`enableWeapon`、`loadFromFile` 之後解參考 NULL 當機；
//!   Rust 回 `None`，`enable_weapon` 記錄錯誤後略過。

use std::sync::Arc;

use fs_engine::app_context::AppContext;
use fs_utils::io::config_file::ConfigFile;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::seq_model::{Labeled, SequenceModel, VectorModel};

use crate::model::weapon::{Weapon, WeaponType};

/// 可用武器清單的元素。比較只看武器類型，對應 C++ 比較 `Weapon*`。
#[derive(Debug, Clone)]
pub struct WeaponListItem {
    pub weapon_type: WeaponType,
    /// 武器的顯示名稱。
    pub name: String,
}

impl PartialEq for WeaponListItem {
    fn eq(&self, other: &Self) -> bool {
        self.weapon_type == other.weapon_type
    }
}

impl Labeled for WeaponListItem {
    fn label(&self) -> String {
        self.name.clone()
    }
}

/// 對應 C++ `WeaponManager::reset` 建立武器的順序。
const ALL_WEAPONS_IN_RESET_ORDER: [WeaponType; 14] = [
    WeaponType::Persuadatron,
    WeaponType::Pistol,
    WeaponType::Shotgun,
    WeaponType::Uzi,
    WeaponType::Scanner,
    WeaponType::MediKit,
    WeaponType::Minigun,
    WeaponType::Flamer,
    WeaponType::LongRange,
    WeaponType::EnergyShield,
    WeaponType::Laser,
    WeaponType::GaussGun,
    WeaponType::AccessCard,
    WeaponType::TimeBomb,
];

/// 對應 C++ `WeaponManager`。
pub struct WeaponManager {
    /// 遊戲內全部的武器類別（含尚未開放的）。
    all_game_weapons: Vec<Arc<Weapon>>,
    /// 已送去研究加速的武器類型，對應 `Weapon::submittedToSearch_`。
    submitted_to_search: Vec<WeaponType>,
    /// 玩家目前可用的武器，依武器類型排序。
    available_weapons: VectorModel<WeaponListItem>,
}

impl Default for WeaponManager {
    fn default() -> Self {
        WeaponManager::new()
    }
}

impl WeaponManager {
    pub fn new() -> Self {
        WeaponManager {
            all_game_weapons: Vec::with_capacity(18),
            submitted_to_search: Vec::new(),
            available_weapons: VectorModel::new(),
        }
    }

    /// 清空可用武器清單。
    pub fn destroy(&mut self) {
        self.available_weapons.clear();
    }

    /// 重新載入全部武器並開放預設的五種。
    pub fn reset(&mut self, ctx: &AppContext) {
        self.destroy();

        self.all_game_weapons.clear();
        // `Weapon::submittedToSearch_` 隨 Weapon 物件重建而歸零
        self.submitted_to_search.clear();
        for wt in ALL_WEAPONS_IN_RESET_ORDER {
            // 載入失敗時 C++ 的 loadWeapon 回 NULL（之後會當機），Rust 略過該武器
            if let Some(w) = Self::load_weapon(ctx, wt) {
                self.all_game_weapons.push(Arc::new(w));
            }
        }

        // 開放預設武器
        self.enable_weapon(WeaponType::Persuadatron);
        self.enable_weapon(WeaponType::Pistol);
        self.enable_weapon(WeaponType::Shotgun);
        self.enable_weapon(WeaponType::Scanner);
        self.enable_weapon(WeaponType::MediKit);
    }

    /// 作弊：開放全部武器。
    pub fn cheat_enable_all_weapons(&mut self) {
        self.enable_weapon(WeaponType::Persuadatron);
        self.enable_weapon(WeaponType::Pistol);
        self.enable_weapon(WeaponType::Shotgun);
        self.enable_weapon(WeaponType::Uzi);
        self.enable_weapon(WeaponType::Scanner);
        self.enable_weapon(WeaponType::MediKit);
        self.enable_weapon(WeaponType::Minigun);
        self.enable_weapon(WeaponType::Flamer);
        self.enable_weapon(WeaponType::LongRange);
        self.enable_weapon(WeaponType::EnergyShield);
        self.enable_weapon(WeaponType::Laser);
        self.enable_weapon(WeaponType::GaussGun);
        self.enable_weapon(WeaponType::AccessCard);
        self.enable_weapon(WeaponType::TimeBomb);
    }

    /// 開放指定類型的武器，依武器類型的順序插入可用清單。已開放的不重複加入。
    pub fn enable_weapon(&mut self, wt: WeaponType) {
        // 先確認還沒開放
        if self.is_available_type(wt) {
            return;
        }

        // 取得武器
        let Some(weapon) = self.get_weapon(wt) else {
            log::error!(target: "WeaponManager", "enableWeapon: 找不到武器 {wt:?}");
            return;
        };
        let item = WeaponListItem {
            weapon_type: weapon.get_type(),
            name: weapon.get_name().to_string(),
        };

        // 開放：依武器類型常數的順序插入
        for i in 0..self.available_weapons.size() {
            let Ok(other) = self.available_weapons.get(i as u32) else {
                continue;
            };
            if item.weapon_type < other.weapon_type {
                // 清單內有 i 個元素，i < size 時 insert_at 一定成功
                let _ = self.available_weapons.insert_at(i as u32, item);
                return;
            }
        }
        // 新武器排在清單最後
        self.available_weapons.add(item);
    }

    /// 玩家目前可用的武器清單，供列表框使用。
    pub fn get_available_weapons(&self) -> &VectorModel<WeaponListItem> {
        &self.available_weapons
    }

    /// 同上，可變版本（登記監聽者用）。
    pub fn get_available_weapons_mut(&mut self) -> &mut VectorModel<WeaponListItem> {
        &mut self.available_weapons
    }

    /// 指定類型的武器類別，不論是否已開放。找不到（尚未 `reset`，或類型是 `Unknown`）回 `None`。
    pub fn get_weapon(&self, wt: WeaponType) -> Option<&Arc<Weapon>> {
        self.all_game_weapons.iter().find(|w| w.get_type() == wt)
    }

    /// 這個武器類型是否已開放。
    fn is_available_type(&self, wt: WeaponType) -> bool {
        (0..self.available_weapons.size()).any(|i| {
            self.available_weapons
                .get(i as u32)
                .is_ok_and(|item| item.weapon_type == wt)
        })
    }

    /// 這把武器是否已開放給幹員使用。
    pub fn is_available(&self, weapon: &Weapon) -> bool {
        self.is_available_type(weapon.get_type())
    }

    /// 指定類型的武器若已開放就回傳，否則 `None`。
    pub fn get_available(&self, wpn: WeaponType) -> Option<&Arc<Weapon>> {
        if self.is_available_type(wpn) {
            self.get_weapon(wpn)
        } else {
            None
        }
    }

    /// 已開放武器中，傷害類型與 `dmg_type` 遮罩有交集的武器，依可用清單的順序。
    pub fn get_available_for_dmg_type(&self, dmg_type: u32) -> Vec<Arc<Weapon>> {
        let mut wpns = Vec::new();
        for i in 0..self.available_weapons.size() {
            let Ok(item) = self.available_weapons.get(i as u32) else {
                continue;
            };
            if let Some(w) = self.get_weapon(item.weapon_type)
                && (w.dmg_type().bits() & dmg_type) != 0
            {
                wpns.push(Arc::clone(w));
            }
        }
        wpns
    }

    /// 這個武器是否已送去研究加速（對應 `Weapon::wasSubmittedToSearch`）。
    pub fn was_submitted_to_search(&self, wt: WeaponType) -> bool {
        self.submitted_to_search.contains(&wt)
    }

    /// 標記已送去研究加速（對應 `Weapon::submitToSearch`）。
    pub fn submit_to_search(&mut self, wt: WeaponType) {
        if !self.submitted_to_search.contains(&wt) {
            self.submitted_to_search.push(wt);
        }
    }

    /// 清除標記（對應 `Weapon::resetSubmittedToSearch`）。
    pub fn reset_submitted_to_search(&mut self, wt: WeaponType) {
        self.submitted_to_search.retain(|&t| t != wt);
    }

    /// 從 `ref/weapons.dat` 載入一種武器。檔案讀不到或缺必要鍵時記錄錯誤並回 `None`。
    fn load_weapon(ctx: &AppContext, wt: WeaponType) -> Option<Weapon> {
        // 小圖示 27 存在（N 加箭頭），對應的大圖示其實是選單的「全部」按鈕。
        // 看來 Bullfrog 本來要在這裡放另一種武器，後來取消，把大圖示的位置拿去做「全部」按鈕。
        let filename = ctx.paths.get_freesynd_data_full_path("ref/weapons.dat");
        let conf = match ConfigFile::from_file(&filename) {
            Ok(c) => c,
            Err(_) => {
                log::error!(target: "WeaponManager", "loadWeapon: File {} cannot be read", filename.display());
                return None;
            }
        };
        match Weapon::new(wt, &conf, ctx) {
            Ok(w) => Some(w),
            Err(e) => {
                log::error!(target: "Weapon", "initFromConfig: {e}");
                None
            }
        }
    }

    /// 寫入存檔：可用武器數量與各武器類型。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        file.write32(self.available_weapons.size() as u32);

        for i in 0..self.available_weapons.size() {
            if let Ok(item) = self.available_weapons.get(i as u32) {
                file.write32(item.weapon_type as i32 as u32);
            }
        }

        true
    }

    /// 讀取存檔：依序開放檔內的武器類型。不認得的類型當作 `Unknown`，找不到武器就略過。
    pub fn load_from_file(&mut self, infile: &mut PortableFile, _v: &FormatVersion) -> bool {
        let nb_weap = infile.read32() as i32;

        for _ in 0..nb_weap {
            let wt = WeaponType::from_i32(infile.read32() as i32);
            // 開放武器
            self.enable_weapon(wt);
            // 壞檔案：串流失敗後每次都讀到 0，不再繼續
            if !infile.good() {
                break;
            }
        }

        true
    }

    /// 傷害類型恰為 `dmg` 的武器是否存在，以及其中是否有能射擊的。回傳 `(found, can_shoot)`。
    pub fn check_dmg_type_can_shoot_strict(&self, dmg: u32) -> (bool, bool) {
        let mut found = false;
        let mut can_shoot = false;

        for w in &self.all_game_weapons {
            if w.dmg_type().bits() == dmg {
                found = true;
                if (w.shot_property() & crate::model::weapon::SPE_CAN_SHOOT) != 0 {
                    can_shoot = true;
                }
            }
        }

        (found, can_shoot)
    }

    /// 傷害類型與 `dmg` 遮罩有交集的武器是否存在，以及其中是否有能射擊的。回傳 `(found, can_shoot)`。
    pub fn check_dmg_type_can_shoot_non_strict(&self, dmg: u32) -> (bool, bool) {
        let mut found = false;
        let mut can_shoot = false;

        for w in &self.all_game_weapons {
            if (w.dmg_type().bits() & dmg) != 0 {
                found = true;
                if w.can_shoot() {
                    can_shoot = true;
                }
            }
        }

        (found, can_shoot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{save_bytes, test_ctx_en};
    use crate::model::damage::DamageType;
    use crate::model::weapon::SPE_CAN_SHOOT;

    fn reset_manager() -> (WeaponManager, AppContext) {
        let ctx = test_ctx_en();
        let mut wm = WeaponManager::new();
        wm.reset(&ctx);
        (wm, ctx)
    }

    fn available_types(wm: &WeaponManager) -> Vec<WeaponType> {
        let list = wm.get_available_weapons();
        (0..list.size())
            .map(|i| list.get(i as u32).unwrap().weapon_type)
            .collect()
    }

    #[test]
    fn nothing_is_available_before_reset() {
        let wm = WeaponManager::new();
        assert!(wm.get_weapon(WeaponType::Pistol).is_none());
        assert_eq!(wm.get_available_weapons().size(), 0);
    }

    #[test]
    fn reset_loads_all_weapons_and_enables_defaults_in_type_order() {
        let (wm, _ctx) = reset_manager();
        for t in ALL_WEAPONS_IN_RESET_ORDER {
            assert_eq!(wm.get_weapon(t).map(|w| w.get_type()), Some(t));
        }
        assert!(wm.get_weapon(WeaponType::Unknown).is_none());
        // 預設開放五種，依武器類型的數值排序
        assert_eq!(
            available_types(&wm),
            [
                WeaponType::Pistol,
                WeaponType::Shotgun,
                WeaponType::Scanner,
                WeaponType::MediKit,
                WeaponType::Persuadatron
            ]
        );
        let list = wm.get_available_weapons();
        assert_eq!(
            list.get(0).unwrap().name,
            wm.get_weapon(WeaponType::Pistol).unwrap().get_name()
        );
    }

    #[test]
    fn enable_inserts_in_order_and_ignores_duplicates() {
        let (mut wm, _ctx) = reset_manager();
        wm.enable_weapon(WeaponType::Uzi);
        assert_eq!(
            available_types(&wm),
            [
                WeaponType::Pistol,
                WeaponType::Shotgun,
                WeaponType::Uzi,
                WeaponType::Scanner,
                WeaponType::MediKit,
                WeaponType::Persuadatron
            ]
        );
        wm.enable_weapon(WeaponType::Uzi);
        wm.enable_weapon(WeaponType::Pistol);
        assert_eq!(wm.get_available_weapons().size(), 6);
        // 不存在的武器類型：C++ 解參考 NULL 當機，Rust 略過
        wm.enable_weapon(WeaponType::Unknown);
        assert_eq!(wm.get_available_weapons().size(), 6);

        wm.enable_weapon(WeaponType::GaussGun);
        assert_eq!(available_types(&wm)[1], WeaponType::GaussGun);
    }

    #[test]
    fn cheat_enables_everything() {
        let (mut wm, _ctx) = reset_manager();
        wm.cheat_enable_all_weapons();
        let types = available_types(&wm);
        assert_eq!(types.len(), 14);
        assert!(types.windows(2).all(|p| p[0] < p[1]));
    }

    #[test]
    fn availability_queries() {
        let (mut wm, _ctx) = reset_manager();
        let uzi = Arc::clone(wm.get_weapon(WeaponType::Uzi).unwrap());
        assert!(!wm.is_available(&uzi));
        assert!(wm.get_available(WeaponType::Uzi).is_none());
        assert!(wm.get_available(WeaponType::Pistol).is_some());
        wm.enable_weapon(WeaponType::Uzi);
        assert!(wm.is_available(&uzi));
        assert_eq!(
            wm.get_available(WeaponType::Uzi).map(|w| w.get_type()),
            Some(WeaponType::Uzi)
        );
    }

    #[test]
    fn available_weapons_by_damage_type() {
        let (mut wm, _ctx) = reset_manager();
        let bullets = |wm: &WeaponManager| -> Vec<WeaponType> {
            wm.get_available_for_dmg_type(DamageType::Bullet.bits())
                .iter()
                .map(|w| w.get_type())
                .collect()
        };
        assert_eq!(bullets(&wm), [WeaponType::Pistol, WeaponType::Shotgun]);
        wm.cheat_enable_all_weapons();
        assert_eq!(
            bullets(&wm),
            [
                WeaponType::Pistol,
                WeaponType::Shotgun,
                WeaponType::Uzi,
                WeaponType::Minigun,
                WeaponType::LongRange
            ]
        );
        // 遮罩可以含多種傷害類型
        let mask = DamageType::Laser.bits() | DamageType::Burn.bits();
        let types: Vec<_> = wm
            .get_available_for_dmg_type(mask)
            .iter()
            .map(|w| w.get_type())
            .collect();
        assert_eq!(types, [WeaponType::Laser, WeaponType::Flamer]);
        assert!(wm.get_available_for_dmg_type(0).is_empty());
    }

    #[test]
    fn dmg_type_can_shoot_checks() {
        let (wm, _ctx) = reset_manager();
        // 子彈傷害有能射擊的武器
        assert_eq!(
            wm.check_dmg_type_can_shoot_strict(DamageType::Bullet.bits()),
            (true, true)
        );
        // 說服傷害（說服器）存在，但不能射擊
        assert_eq!(
            wm.check_dmg_type_can_shoot_strict(DamageType::Persuasion.bits()),
            (true, false)
        );
        // 沒有武器是這個傷害類型
        assert_eq!(wm.check_dmg_type_can_shoot_strict(0x0100), (false, false));
        // 非嚴格：遮罩有交集即可
        assert_eq!(
            wm.check_dmg_type_can_shoot_non_strict(
                DamageType::Bullet.bits() | DamageType::Persuasion.bits()
            ),
            (true, true)
        );
        assert_eq!(
            wm.check_dmg_type_can_shoot_non_strict(DamageType::Persuasion.bits()),
            (true, false)
        );
        assert_eq!(
            wm.check_dmg_type_can_shoot_non_strict(0x0100),
            (false, false)
        );
        assert_ne!(
            wm.get_weapon(WeaponType::Pistol).unwrap().shot_property() & SPE_CAN_SHOOT,
            0
        );
    }

    #[test]
    fn submitted_to_search_flag_lives_in_the_manager() {
        let (mut wm, ctx) = reset_manager();
        assert!(!wm.was_submitted_to_search(WeaponType::Uzi));
        wm.submit_to_search(WeaponType::Uzi);
        wm.submit_to_search(WeaponType::Uzi);
        assert!(wm.was_submitted_to_search(WeaponType::Uzi));
        assert!(!wm.was_submitted_to_search(WeaponType::Laser));
        wm.reset_submitted_to_search(WeaponType::Uzi);
        assert!(!wm.was_submitted_to_search(WeaponType::Uzi));
        // reset 重建武器，旗標歸零
        wm.submit_to_search(WeaponType::Laser);
        wm.reset(&ctx);
        assert!(!wm.was_submitted_to_search(WeaponType::Laser));
    }

    #[test]
    fn save_layout_and_round_trip() {
        let (mut wm, ctx) = reset_manager();
        wm.enable_weapon(WeaponType::Uzi);
        let bytes = save_bytes(|f| {
            wm.save_to_file(f);
        });
        // 數量加上各武器類型，大端序
        assert_eq!(bytes.len(), 4 + 4 * 6);
        assert_eq!(&bytes[..4], &6u32.to_be_bytes());
        assert_eq!(&bytes[4..8], &(WeaponType::Pistol as u32).to_be_bytes());

        let mut fresh = WeaponManager::new();
        fresh.reset(&ctx);
        fresh.destroy();
        let mut f = PortableFile::from_bytes(bytes.clone());
        assert!(fresh.load_from_file(&mut f, &FormatVersion::new(1, 3)));
        assert_eq!(available_types(&fresh), available_types(&wm));
        assert_eq!(
            save_bytes(|f| {
                fresh.save_to_file(f);
            }),
            bytes
        );
    }

    #[test]
    fn loading_unknown_types_and_truncated_files_is_safe() {
        let (mut wm, _ctx) = reset_manager();
        let mut data = Vec::new();
        data.extend_from_slice(&3u32.to_be_bytes());
        data.extend_from_slice(&99u32.to_be_bytes()); // 不認得
        data.extend_from_slice(&(WeaponType::Laser as u32).to_be_bytes());
        // 第三個類型被截斷
        let mut f = PortableFile::from_bytes(data);
        assert!(wm.load_from_file(&mut f, &FormatVersion::new(1, 3)));
        assert!(available_types(&wm).contains(&WeaponType::Laser));
        assert_eq!(wm.get_available_weapons().size(), 6);

        // 宣稱 40 億把武器的壞檔案
        let mut f = PortableFile::from_bytes(u32::MAX.to_be_bytes().to_vec());
        assert!(wm.load_from_file(&mut f, &FormatVersion::new(1, 3)));
    }

    #[test]
    fn available_list_notifies_listeners_on_change() {
        let (mut wm, _ctx) = reset_manager();
        let before = wm.get_available_weapons_mut().listeners().change_count();
        wm.enable_weapon(WeaponType::Uzi);
        let after = wm.get_available_weapons_mut().listeners().change_count();
        assert!(after > before);
        // 重複開放不通知
        wm.enable_weapon(WeaponType::Uzi);
        assert_eq!(
            wm.get_available_weapons_mut().listeners().change_count(),
            after
        );
    }
}
