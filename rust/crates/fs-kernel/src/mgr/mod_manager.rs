// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/modmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/modmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 改造的管理者。C++ 的單例 `g_modMgr` 改成一般結構，由 `GameSession` 持有並以參數傳入。
//!
//! 與 C++ 的結構差異：
//!
//! - C++ 在第一次 `getMod` 才呼叫 `loadMod` 建立 `Mod`（名稱透過 `g_Ctx.getMessage`），並以 `preFetch_` 暫存。
//!   Rust 在 [`ModManager::new`] 一次建立 6 種類型 × 3 個版本共 18 個 `Mod`，之後 `get_mod` 不需要 `AppContext`。
//!   語言在遊戲啟動後不會改，所以名稱相同。
//! - `availableMods_` 是 `VectorModel<Mod*>`；Rust 的元素是 [`ModListItem`]（類型、版本、名稱）。
//! - C++ 的 `getMod` 對 `Unknown` 類型回 NULL，`enableMod` 之後解參考 NULL 當機；Rust 回 `None`，`enable_mod` 略過。

use fs_engine::app_context::AppContext;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::seq_model::{Labeled, SequenceModel, VectorModel};

use crate::model::game_mod::{Mod, ModType, ModVersion};

/// 可用改造清單的元素。比較只看類型與版本，對應 C++ 比較 `Mod*`。
#[derive(Debug, Clone)]
pub struct ModListItem {
    pub mod_type: ModType,
    pub version: ModVersion,
    /// 改造的顯示名稱。
    pub name: String,
}

impl PartialEq for ModListItem {
    fn eq(&self, other: &Self) -> bool {
        self.mod_type == other.mod_type && self.version == other.version
    }
}

impl Labeled for ModListItem {
    fn label(&self) -> String {
        self.name.clone()
    }
}

/// 對應 C++ `ModManager::loadMod` 的資料表：類型、版本、價格、男性圖示、女性圖示（0 表示與男性相同）。
const MOD_TABLE: [(ModType, ModVersion, i32, i32, i32); 18] = [
    (ModType::Legs, ModVersion::V1, 6000, 33, 37),
    (ModType::Legs, ModVersion::V2, 30000, 34, 38),
    (ModType::Legs, ModVersion::V3, 60000, 35, 39),
    (ModType::Arms, ModVersion::V1, 5000, 41, 45),
    (ModType::Arms, ModVersion::V2, 25000, 42, 46),
    (ModType::Arms, ModVersion::V3, 50000, 43, 47),
    (ModType::Chest, ModVersion::V1, 8000, 48, 51),
    (ModType::Chest, ModVersion::V2, 40000, 49, 52),
    (ModType::Chest, ModVersion::V3, 80000, 50, 53),
    (ModType::Heart, ModVersion::V1, 4500, 54, 0),
    (ModType::Heart, ModVersion::V2, 22500, 55, 0),
    (ModType::Heart, ModVersion::V3, 45000, 56, 0),
    (ModType::Eyes, ModVersion::V1, 4500, 60, 0),
    (ModType::Eyes, ModVersion::V2, 22500, 61, 0),
    (ModType::Eyes, ModVersion::V3, 45000, 62, 0),
    (ModType::Brain, ModVersion::V1, 4500, 57, 0),
    (ModType::Brain, ModVersion::V2, 22500, 58, 0),
    (ModType::Brain, ModVersion::V3, 45000, 59, 0),
];

/// 語言檔裡改造名稱的鍵前綴，例如 `MOD_LEGS_V1`。
fn message_key(mt: ModType, ver: ModVersion) -> String {
    let t = match mt {
        ModType::Legs => "LEGS",
        ModType::Arms => "ARMS",
        ModType::Chest => "CHEST",
        ModType::Heart => "HEART",
        ModType::Eyes => "EYES",
        ModType::Brain => "BRAIN",
        ModType::Unknown => "UNKNOWN",
    };
    let v = match ver {
        ModVersion::V1 => "V1",
        ModVersion::V2 => "V2",
        ModVersion::V3 => "V3",
    };
    format!("MOD_{t}_{v}")
}

/// 對應 C++ `ModManager`。
pub struct ModManager {
    /// 18 種改造（`loadMod` 的結果）。
    all_mods: Vec<Mod>,
    /// 玩家目前可用的改造，依類型排序。
    mods: VectorModel<ModListItem>,
}

impl ModManager {
    /// 建立 18 種改造，名稱與說明取自 `ctx` 的語言檔。可用清單是空的，要呼叫 [`ModManager::reset`]。
    pub fn new(ctx: &AppContext) -> Self {
        let all_mods = MOD_TABLE
            .iter()
            .map(|&(mt, ver, cost, icon, icon_f)| {
                let key = message_key(mt, ver);
                let desc_key = format!("{key}_DESC");
                Mod::new(
                    &ctx.get_message(&key),
                    mt,
                    ver,
                    cost,
                    &ctx.get_message(&desc_key),
                    icon,
                    icon_f,
                )
            })
            .collect();
        ModManager {
            all_mods,
            mods: VectorModel::new(),
        }
    }

    /// 清空可用清單。
    pub fn destroy(&mut self) {
        self.mods.clear();
    }

    /// 開放六種類型的第一版。
    pub fn reset(&mut self) {
        self.destroy();

        for t in ModType::ALL {
            self.enable_mod(t, ModVersion::V1);
        }
    }

    /// 作弊：開放全部改造。
    pub fn cheat_enable_all_mods(&mut self) {
        for t in ModType::ALL {
            for v in ModVersion::ALL {
                self.enable_mod(t, v);
            }
        }
    }

    /// 指定類型與版本的改造，不論是否已開放。類型是 `Unknown` 時回 `None`。
    pub fn get_mod(&self, mt: ModType, ver: ModVersion) -> Option<&Mod> {
        self.all_mods
            .iter()
            .find(|m| m.get_type() == mt && m.get_version() == ver)
    }

    /// 開放指定類型與版本的改造，依類型的順序插入可用清單。已開放的不重複加入。
    pub fn enable_mod(&mut self, mt: ModType, ver: ModVersion) {
        // 先確認還沒開放
        for i in 0..self.mods.size() {
            if let Ok(it) = self.mods.get(i as u32)
                && it.mod_type == mt
                && it.version == ver
            {
                return;
            }
        }

        // 取得改造
        let Some(p_mod) = self.get_mod(mt, ver) else {
            log::error!(target: "ModManager", "enableMod: 找不到改造 {mt:?} {ver:?}");
            return;
        };
        let item = ModListItem {
            mod_type: p_mod.get_type(),
            version: p_mod.get_version(),
            name: p_mod.get_name().to_string(),
        };

        // 開放：依類型的順序插入，同類型的新版本排在舊版本後面
        for i in 0..self.mods.size() {
            let Ok(other) = self.mods.get(i as u32) else {
                continue;
            };
            if item.mod_type < other.mod_type {
                // i < size 時 insert_at 一定成功
                let _ = self.mods.insert_at(i as u32, item);
                return;
            }
        }
        // 新改造排在清單最後
        self.mods.add(item);
    }

    /// 玩家目前可用的改造清單，供列表框使用（C++ 拼成 `getAvalaibleMods`）。
    pub fn get_available_mods(&self) -> &VectorModel<ModListItem> {
        &self.mods
    }

    /// 同上，可變版本（登記監聽者用）。
    pub fn get_available_mods_mut(&mut self) -> &mut VectorModel<ModListItem> {
        &mut self.mods
    }

    /// 寫入存檔：可用改造數量，及各改造的類型與版本。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        file.write32(self.mods.size() as u32);

        for i in 0..self.mods.size() {
            if let Ok(it) = self.mods.get(i as u32) {
                file.write32(it.mod_type as i32 as u32);
                file.write32(it.version as i32 as u32);
            }
        }
        true
    }

    /// 讀取存檔：依序開放檔內的改造。不認得的類型為 `Unknown`（略過），不認得的版本當作 V1。
    pub fn load_from_file(&mut self, infile: &mut PortableFile, _v: &FormatVersion) -> bool {
        let nb_mods = infile.read32() as i32;

        for _ in 0..nb_mods {
            let mt = ModType::from_i32(infile.read32() as i32);
            let mv = ModVersion::from_i32(infile.read32() as i32);
            // 開放改造
            self.enable_mod(mt, mv);
            // 壞檔案：串流失敗後每次都讀到 0，不再繼續
            if !infile.good() {
                break;
            }
        }
        true
    }

    /// 指定類型中，可用清單內版本最高的改造。沒有時回 `None`。
    pub fn get_highest_version(&self, mt: ModType) -> Option<&Mod> {
        let mut highest_ver: i32 = -1;
        let mut found: Option<ModVersion> = None;
        for i in 0..self.mods.size() {
            if let Ok(it) = self.mods.get(i as u32)
                && it.mod_type == mt
                && highest_ver < it.version as i32
            {
                highest_ver = it.version as i32;
                found = Some(it.version);
            }
        }
        found.and_then(|v| self.get_mod(mt, v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{fnv1a64, save_bytes, test_ctx_en};
    use std::fmt::Write as _;

    fn manager() -> ModManager {
        ModManager::new(&test_ctx_en())
    }

    fn listed(mm: &ModManager) -> Vec<(ModType, ModVersion)> {
        let list = mm.get_available_mods();
        (0..list.size())
            .map(|i| {
                let it = list.get(i as u32).unwrap();
                (it.mod_type, it.version)
            })
            .collect()
    }

    /// 對拍：C++ 參考版 `ModManager::loadMod` 產生的 18 個改造（名稱、說明取英文語言檔），加上 `getHighestVersion`
    /// 與依類型排序的結果，只比長度與 FNV-1a 64 雜湊。
    #[test]
    fn mod_table_matches_cpp_reference() {
        let mut mm = manager();
        let mut out = String::new();
        for t in ModType::ALL {
            for v in ModVersion::ALL {
                let m = mm.get_mod(t, v).unwrap();
                writeln!(
                    out,
                    "{} {} cost={} icon_m={} icon_f={} name={} desc={}",
                    m.get_type() as i32,
                    m.get_version() as i32,
                    m.cost(),
                    m.icon(true),
                    m.icon(false),
                    m.get_name(),
                    m.desc()
                )
                .unwrap();
            }
        }
        mm.reset();
        let highest = |mm: &ModManager| -> String {
            ModType::ALL.iter().fold(String::new(), |mut s, &t| {
                write!(
                    s,
                    " {}",
                    mm.get_highest_version(t)
                        .map_or(-1, |m| m.get_version() as i32)
                )
                .unwrap();
                s
            })
        };
        write!(out, "highest:{}", highest(&mm)).unwrap();
        mm.enable_mod(ModType::Legs, ModVersion::V3);
        mm.enable_mod(ModType::Legs, ModVersion::V2);
        mm.enable_mod(ModType::Brain, ModVersion::V2);
        write!(out, " |{}", highest(&mm)).unwrap();
        out.push_str("\nlist:");
        for (t, v) in listed(&mm) {
            write!(out, " {}.{}", t as i32, v as i32).unwrap();
        }
        out.push('\n');
        assert_eq!(out.len(), 2776);
        assert_eq!(fnv1a64(out.as_bytes()), 0xf155_3aaf_49de_ef50);
    }

    #[test]
    fn nothing_is_available_before_reset() {
        let mm = manager();
        assert_eq!(mm.get_available_mods().size(), 0);
        assert!(mm.get_highest_version(ModType::Legs).is_none());
        // 但改造定義已經可以查
        assert_eq!(
            mm.get_mod(ModType::Legs, ModVersion::V1).map(Mod::cost),
            Some(6000)
        );
        assert!(mm.get_mod(ModType::Unknown, ModVersion::V1).is_none());
    }

    #[test]
    fn reset_enables_first_version_of_each_type() {
        let mut mm = manager();
        mm.reset();
        assert_eq!(listed(&mm), ModType::ALL.map(|t| (t, ModVersion::V1)));
        let list = mm.get_available_mods();
        assert_eq!(
            list.get(0).unwrap().name,
            mm.get_mod(ModType::Legs, ModVersion::V1)
                .unwrap()
                .get_name()
        );
    }

    #[test]
    fn enable_orders_by_type_and_ignores_duplicates() {
        let mut mm = manager();
        mm.reset();
        mm.enable_mod(ModType::Chest, ModVersion::V2);
        mm.enable_mod(ModType::Chest, ModVersion::V2);
        mm.enable_mod(ModType::Legs, ModVersion::V3);
        let l = listed(&mm);
        assert_eq!(l.len(), 8);
        // 同類型的新版本排在舊版本之後、下一個類型之前
        assert_eq!(l[0], (ModType::Legs, ModVersion::V1));
        assert_eq!(l[1], (ModType::Legs, ModVersion::V3));
        assert_eq!(l[2], (ModType::Arms, ModVersion::V1));
        let chest: Vec<_> = l.iter().filter(|(t, _)| *t == ModType::Chest).collect();
        assert_eq!(chest.len(), 2);
        assert!(l.windows(2).all(|p| p[0].0 <= p[1].0));
        // 不存在的類型
        mm.enable_mod(ModType::Unknown, ModVersion::V1);
        assert_eq!(mm.get_available_mods().size(), 8);
    }

    #[test]
    fn cheat_enables_all_eighteen() {
        let mut mm = manager();
        mm.cheat_enable_all_mods();
        assert_eq!(mm.get_available_mods().size(), 18);
        assert_eq!(
            mm.get_highest_version(ModType::Eyes).map(Mod::get_version),
            Some(ModVersion::V3)
        );
    }

    #[test]
    fn destroy_clears_available_list() {
        let mut mm = manager();
        mm.reset();
        mm.destroy();
        assert_eq!(mm.get_available_mods().size(), 0);
    }

    #[test]
    fn save_layout_and_round_trip() {
        let mut mm = manager();
        mm.reset();
        mm.enable_mod(ModType::Heart, ModVersion::V2);
        let bytes = save_bytes(|f| {
            mm.save_to_file(f);
        });
        // 數量加上各改造的類型與版本
        assert_eq!(bytes.len(), 4 + 8 * 7);
        assert_eq!(&bytes[..4], &7u32.to_be_bytes());

        let mut fresh = manager();
        assert!(fresh.load_from_file(
            &mut PortableFile::from_bytes(bytes.clone()),
            &FormatVersion::new(1, 3)
        ));
        assert_eq!(listed(&fresh), listed(&mm));
        assert_eq!(
            save_bytes(|f| {
                fresh.save_to_file(f);
            }),
            bytes
        );
    }

    #[test]
    fn loading_unknown_types_and_versions() {
        let mut mm = manager();
        let mut data = Vec::new();
        data.extend_from_slice(&3u32.to_be_bytes());
        // 類型不明：略過（C++ 解參考 NULL 當機）
        data.extend_from_slice(&9u32.to_be_bytes());
        data.extend_from_slice(&1u32.to_be_bytes());
        // 版本不明：當作 V1
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(&7u32.to_be_bytes());
        // 被截斷
        data.extend_from_slice(&2u32.to_be_bytes());
        assert!(mm.load_from_file(
            &mut PortableFile::from_bytes(data),
            &FormatVersion::new(1, 3)
        ));
        assert_eq!(listed(&mm)[0], (ModType::Arms, ModVersion::V1));
        assert!(listed(&mm).contains(&(ModType::Chest, ModVersion::V1)));
    }
}
