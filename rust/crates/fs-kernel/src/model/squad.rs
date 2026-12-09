// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/squad.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/squad.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務中的小隊：四個欄位，各放一名幹員（行人）或空。
//! 需要讀取行人狀態的方法（`hasScanner`、`isAllDead`、存活幹員的迭代）收 `&[PedInstance]` 等參數。

use super::ids::PedId;
use super::ped::PedInstance;
use super::position::TilePoint;
use super::weapon::{WeaponInstance, WeaponType};

/// 對應 C++ `Squad`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Squad {
    members: [Option<PedId>; 4],
    size: usize,
}

impl Squad {
    pub const MAX_SLOT: usize = 4;
    pub const SLOT1: usize = 0;
    pub const SLOT2: usize = 1;
    pub const SLOT3: usize = 2;
    pub const SLOT4: usize = 3;

    pub fn new() -> Squad {
        Squad::default()
    }

    pub fn clear(&mut self) {
        self.members = [None; 4];
        self.size = 0;
    }

    /// 設定欄位並重算人數。
    pub fn set_member(&mut self, slot_id: usize, ped_agent: Option<PedId>) {
        assert!(slot_id < Self::MAX_SLOT);
        self.members[slot_id] = ped_agent;
        self.size = self.members.iter().filter(|m| m.is_some()).count();
    }

    pub fn member(&self, slot_id: usize) -> Option<PedId> {
        assert!(slot_id < Self::MAX_SLOT);
        self.members[slot_id]
    }

    /// 人數（不論死活）。
    pub fn size(&self) -> usize {
        self.size
    }

    /// 是否有活著的幹員帶著掃描器。
    pub fn has_scanner(&self, peds: &[PedInstance], weapons: &[WeaponInstance]) -> bool {
        self.members.iter().flatten().any(|p| {
            let ped = &peds[p.index()];
            ped.shootable.is_alive()
                && ped.weapons.iter().any(|w| weapons[w.index()].is_instance_of(WeaponType::Scanner))
        })
    }

    /// 全隊陣亡（空欄位不算）。
    pub fn is_all_dead(&self, peds: &[PedInstance]) -> bool {
        !self.members.iter().flatten().any(|p| peds[p.index()].shootable.is_alive())
    }

    /// 依欄位決定隊形中的 tile 內偏移。
    pub fn get_position_in_squad_formation(&self, slot_id: usize, position: &mut TilePoint) {
        position.ox = 63 + 128 * (slot_id as i32 % 2);
        position.oy = 63 + 128 * (slot_id as i32 >> 1);
    }

    /// `begin()`／`end()`：依欄位順序列出所有幹員。
    pub fn iter(&self) -> impl Iterator<Item = PedId> + '_ {
        self.members.iter().flatten().copied()
    }

    /// `alive_begin()`／`alive_end()`：依欄位順序列出活著的幹員。
    pub fn alive<'a>(&'a self, peds: &'a [PedInstance]) -> impl Iterator<Item = PedId> + 'a {
        self.iter().filter(move |p| peds[p.index()].shootable.is_alive())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_formation() {
        let mut s = Squad::new();
        s.set_member(2, Some(PedId(0)));
        s.set_member(0, Some(PedId(1)));
        assert_eq!(s.size(), 2);
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![PedId(1), PedId(0)]);
        s.set_member(2, None);
        assert_eq!(s.size(), 1);
        let mut t = TilePoint::default();
        s.get_position_in_squad_formation(3, &mut t);
        assert_eq!((t.ox, t.oy), (191, 191));
        s.get_position_in_squad_formation(2, &mut t);
        assert_eq!((t.ox, t.oy), (63, 191));
    }
}
