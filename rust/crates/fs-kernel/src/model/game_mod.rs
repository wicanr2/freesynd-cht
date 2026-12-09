// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/mod.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/mod.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 義肢改造。模組名不用 `mod`：那是 Rust 關鍵字，而 `mod.rs` 又是目錄的根檔名，所以 C++ 的 `mod.h` 對應 `game_mod.rs`。
//!
//! C++ 的 `Mod*` 指向 `ModManager` 擁有的物件，建立後不再變動。Rust 的 [`Mod`] 是值型別（`Clone`），
//! 幹員的改造欄位持有一份複本；兩個 `Mod` 相同與否以 `(mod_type, version)` 判斷。

/// 對應 C++ `Mod::EModType`，數值相同（存檔直接寫這個數值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(i32)]
pub enum ModType {
    Legs = 0,
    Arms = 1,
    Chest = 2,
    Heart = 3,
    Eyes = 4,
    Brain = 5,
    Unknown = 6,
}

impl ModType {
    /// 六種有效的改造類型，順序同 `ModManager::reset` 的 `types[]`。
    pub const ALL: [ModType; 6] = [
        ModType::Legs,
        ModType::Arms,
        ModType::Chest,
        ModType::Heart,
        ModType::Eyes,
        ModType::Brain,
    ];

    /// 對應各 `loadFromFile` 的 `switch (type)`：0 到 5 轉成對應類型，其餘為 `Unknown`。
    pub fn from_i32(v: i32) -> ModType {
        match v {
            0 => ModType::Legs,
            1 => ModType::Arms,
            2 => ModType::Chest,
            3 => ModType::Heart,
            4 => ModType::Eyes,
            5 => ModType::Brain,
            _ => ModType::Unknown,
        }
    }

    /// 在 `ModOwner` 欄位陣列的索引；`Unknown` 沒有欄位（C++ 會越界）。
    pub fn slot_index(self) -> Option<usize> {
        match self {
            ModType::Unknown => None,
            t => Some(t as usize),
        }
    }
}

/// 對應 C++ `Mod::EModVersion`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(i32)]
pub enum ModVersion {
    V1 = 0,
    V2 = 1,
    V3 = 2,
}

impl ModVersion {
    pub const ALL: [ModVersion; 3] = [ModVersion::V1, ModVersion::V2, ModVersion::V3];

    /// 對應各 `loadFromFile` 的 `switch (ver)`：0 到 2 轉成對應版本，其餘為 `V1`。
    pub fn from_i32(v: i32) -> ModVersion {
        match v {
            0 => ModVersion::V1,
            1 => ModVersion::V2,
            2 => ModVersion::V3,
            _ => ModVersion::V1,
        }
    }
}

/// 對應 C++ `Mod`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mod {
    name: String,
    desc: String,
    mod_type: ModType,
    ver: ModVersion,
    cost: i32,
    icon: i32,
    icon_f: i32,
}

impl Mod {
    /// 對應 `Mod(name, type, version, cost, desc, icon, iconF = 0)`：`icon_f` 為 0 時沿用 `icon`。
    pub fn new(
        mod_name: &str,
        mod_type: ModType,
        version: ModVersion,
        mod_cost: i32,
        mod_desc: &str,
        mod_icon: i32,
        mod_icon_f: i32,
    ) -> Mod {
        let mut icon_f = mod_icon_f;
        if icon_f == 0 {
            icon_f = mod_icon;
        }
        Mod {
            name: mod_name.to_string(),
            desc: mod_desc.to_string(),
            mod_type,
            ver: version,
            cost: mod_cost,
            icon: mod_icon,
            icon_f,
        }
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }

    /// 改造類型。
    pub fn get_type(&self) -> ModType {
        self.mod_type
    }

    /// 改造版本。
    pub fn get_version(&self) -> ModVersion {
        self.ver
    }

    pub fn cost(&self) -> i32 {
        self.cost
    }

    pub fn desc(&self) -> &str {
        &self.desc
    }

    /// 男性用 `icon`，女性用 `icon_f`。
    pub fn icon(&self, is_male: bool) -> i32 {
        if is_male { self.icon } else { self.icon_f }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_f_defaults_to_icon() {
        let m = Mod::new("HEART V1", ModType::Heart, ModVersion::V1, 4500, "d", 54, 0);
        assert_eq!(m.icon(true), 54);
        assert_eq!(m.icon(false), 54);
        let m = Mod::new("LEGS V1", ModType::Legs, ModVersion::V1, 6000, "d", 33, 37);
        assert_eq!((m.icon(true), m.icon(false)), (33, 37));
        assert_eq!((m.cost(), m.get_name(), m.desc()), (6000, "LEGS V1", "d"));
    }

    #[test]
    fn enum_conversions_match_file_switches() {
        assert_eq!(ModType::from_i32(0), ModType::Legs);
        assert_eq!(ModType::from_i32(5), ModType::Brain);
        assert_eq!(ModType::from_i32(6), ModType::Unknown);
        assert_eq!(ModType::from_i32(-1), ModType::Unknown);
        assert_eq!(ModVersion::from_i32(2), ModVersion::V3);
        assert_eq!(ModVersion::from_i32(3), ModVersion::V1);
        assert_eq!(ModType::Unknown.slot_index(), None);
        assert_eq!(ModType::Brain.slot_index(), Some(5));
        assert!(ModVersion::V1 < ModVersion::V3);
    }
}
