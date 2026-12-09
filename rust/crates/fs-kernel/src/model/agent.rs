// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/agent.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/agent.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 冷凍艙裡的幹員：名字、性別、武器庫存與改造。C++ 的 `Agent` 繼承 `WeaponHolder` 與 `ModOwner`，
//! Rust 版以欄位 [`Agent::weapons`]、[`Agent::mods`] 組合。
//!
//! `Agent::loadFromFile` 只讀 id、名字、性別、啟用旗標與生命值；改造與武器由 `AgentManager::loadFromFile` 接著讀，
//! 因為建立武器實體需要 `WeaponManager`、取得改造需要 `ModManager`。

use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;

use super::id_counters::IdCounters;
use super::mod_owner::ModOwner;
use super::weapon_holder::WeaponHolder;

/// 存檔中名字欄位的長度（格式 1.0 為 15，之後為 13）。
const NAME_LEN: usize = 13;

/// 對應 C++ `Agent`。
#[derive(Debug, Clone, PartialEq)]
pub struct Agent {
    /// 武器庫存（`WeaponHolder` 基底）。
    pub weapons: WeaponHolder,
    /// 改造欄位（`ModOwner` 基底）。
    pub mods: ModOwner,
    /// 每個 Agent 實例的唯一 id，來自 `IdCounters::agent_cnt`。
    id: i32,
    name: String,
    male: bool,
    active: bool,
    is_alive: bool,
}

impl Agent {
    /// 對應 `Agent(agent_name, male)`：id 取自 `counters` 並加一。
    pub fn new(agent_name: &str, male: bool, counters: &mut IdCounters) -> Agent {
        Agent {
            weapons: WeaponHolder::new(),
            mods: ModOwner::new(),
            id: counters.next_agent_id(),
            name: agent_name.to_string(),
            male,
            active: true,
            is_alive: true,
        }
    }

    pub fn get_id(&self) -> i32 {
        self.id
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }

    pub fn is_male(&self) -> bool {
        self.male
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, a: bool) {
        self.active = a;
    }

    pub fn is_alive(&self) -> bool {
        self.is_alive
    }

    pub fn set_dead(&mut self) {
        self.is_alive = false;
    }

    /// 取消選取並清掉庫存裡的全部武器。
    pub fn destroy_all_weapons(&mut self) {
        // 冷凍艙的幹員沒有選取中的武器，C++ 先呼叫的 deselectWeapon() 在這裡沒有對應
        while self.weapons.num_weapons() > 0 {
            self.weapons.remove_weapon_at_index(0);
        }
    }

    /// 寫入存檔：id、名字（13 位元組，NUL 補齊）、性別（男 1 女 0）、啟用旗標、生命值（不使用，寫 0）、
    /// 改造（數量，每項類型與版本）、武器（數量，每項類型與剩餘彈藥）。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        file.write32(self.id as u32);
        file.write_string(self.name.as_bytes(), NAME_LEN);
        file.write8b(self.male);
        file.write8b(self.active);
        // 生命值：不使用
        file.write32(0);

        // 改造
        let nb = (0..6).filter(|&i| self.mods.slot(i).is_some()).count();
        file.write32(nb as u32);
        for m_index in 0..6 {
            if let Some(m) = self.mods.slot(m_index) {
                file.write32(m.get_type() as i32 as u32);
                file.write32(m.get_version() as i32 as u32);
            }
        }

        // 武器
        file.write32(self.weapons.num_weapons() as u32);
        for w in self.weapons.weapons() {
            file.write32(w.get_class().get_type() as i32 as u32);
            file.write32(w.ammo_remaining() as u32);
        }
        true
    }

    /// 讀取 id、名字、性別、啟用旗標與生命值。先清空改造與武器。
    ///
    /// 讀到的 id 若不小於 `counters.agent_cnt`，計數器設為 id + 1。
    pub fn load_from_file(
        &mut self,
        infile: &mut PortableFile,
        v: &FormatVersion,
        counters: &mut IdCounters,
    ) -> bool {
        // 這個實例已經有內容時先重設
        self.mods.clear_slots();
        self.destroy_all_weapons();
        // id
        self.id = infile.read32() as i32;
        // 更新計數器
        if counters.agent_cnt <= self.id {
            counters.agent_cnt = self.id.wrapping_add(1);
        }
        // 名字
        let name_len = if *v == 0x0100 { 15 } else { NAME_LEN as i32 };
        self.name = infile.read_string_n_lossy(name_len, true);
        // 性別
        self.male = infile.read8b();
        // 啟用旗標
        self.active = infile.read8b();
        // 生命值：不使用
        let _health = infile.read32();

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::game_mod::{Mod, ModType, ModVersion};
    use crate::model::test_support::{save_bytes, test_ctx_en, weapon};
    use crate::model::weapon::{WeaponInstance, WeaponType};

    #[test]
    fn creation_assigns_increasing_ids() {
        let mut c = IdCounters::default();
        let a = Agent::new("AFSHAR", true, &mut c);
        let b = Agent::new("ARNOLD", false, &mut c);
        assert_eq!((a.get_id(), b.get_id()), (1, 2));
        assert_eq!(c.agent_cnt, 3);
        assert_eq!(
            (a.get_name(), a.is_male(), a.is_active(), a.is_alive()),
            ("AFSHAR", true, true, true)
        );
        assert!(!b.is_male());
    }

    #[test]
    fn inventory_weight_and_destroy_all_weapons() {
        let ctx = test_ctx_en();
        let mut c = IdCounters::default();
        let mut a = Agent::new("BAIRD", true, &mut c);
        assert_eq!(a.weapons.get_inventory_weight(), 0);
        for t in [
            WeaponType::Pistol,
            WeaponType::EnergyShield,
            WeaponType::Scanner,
        ] {
            let w = WeaponInstance::create_instance(&weapon(&ctx, t), -1, &mut c);
            assert!(a.weapons.add_weapon(w));
        }
        // 手槍 1、護盾 8、掃描器 1
        assert_eq!(a.weapons.get_inventory_weight(), 10);
        a.destroy_all_weapons();
        assert_eq!(a.weapons.num_weapons(), 0);
        assert_eq!(a.weapons.get_inventory_weight(), 0);
    }

    #[test]
    fn state_flags() {
        let mut c = IdCounters::default();
        let mut a = Agent::new("BALDWIN", true, &mut c);
        a.set_active(false);
        a.set_dead();
        assert!(!a.is_active() && !a.is_alive());
    }

    #[test]
    fn save_layout_and_header_round_trip() {
        let ctx = test_ctx_en();
        let mut c = IdCounters::default();
        let mut a = Agent::new("BLACK", false, &mut c);
        a.set_active(false);
        let legs = Mod::new("LEGS", ModType::Legs, ModVersion::V2, 30000, "d", 34, 38);
        a.mods.add_mod(Some(&legs));
        a.weapons.add_weapon(WeaponInstance::create_instance(
            &weapon(&ctx, WeaponType::Uzi),
            50,
            &mut c,
        ));

        let bytes = save_bytes(|f| {
            a.save_to_file(f);
        });
        // id 4、名字 13、性別 1、啟用 1、生命值 4、改造數 4、改造 8、武器數 4、武器 8
        assert_eq!(bytes.len(), 4 + 13 + 1 + 1 + 4 + 4 + 8 + 4 + 8);
        assert_eq!(&bytes[..4], &1u32.to_be_bytes());
        assert_eq!(&bytes[4..9], b"BLACK");
        assert!(bytes[9..17].iter().all(|&b| b == 0));
        assert_eq!(&bytes[17..19], &[0, 0]); // 女性、停用
        assert_eq!(&bytes[19..23], &[0, 0, 0, 0]);
        assert_eq!(&bytes[23..27], &1u32.to_be_bytes());
        assert_eq!(&bytes[27..35], &[0, 0, 0, 0, 0, 0, 0, 1]); // 腿部 V2
        assert_eq!(&bytes[35..39], &1u32.to_be_bytes());
        assert_eq!(&bytes[39..47], &[0, 0, 0, 4, 0, 0, 0, 50]); // Uzi、彈藥 50

        let mut loaded = Agent::new("", true, &mut c);
        loaded.mods.add_mod(Some(&legs));
        let mut f = PortableFile::from_bytes(bytes);
        assert!(loaded.load_from_file(&mut f, &FormatVersion::new(1, 3), &mut c));
        assert_eq!(
            (
                loaded.get_id(),
                loaded.get_name(),
                loaded.is_male(),
                loaded.is_active()
            ),
            (1, "BLACK", false, false)
        );
        // 載入先清掉原有的改造與武器
        assert!(loaded.mods.slot(0).is_none());
        // 剩下的改造與武器資料由 AgentManager 讀
        assert_eq!(f.read32(), 1);
    }

    #[test]
    fn load_raises_counter_past_loaded_id() {
        let mut c = IdCounters::default();
        let mut a = Agent::new("", true, &mut c);
        let mut data = Vec::new();
        data.extend_from_slice(&40u32.to_be_bytes());
        data.extend_from_slice(b"SOMEONE\0\0\0\0\0\0");
        data.extend_from_slice(&[1, 1, 0, 0, 0, 0]);
        let mut f = PortableFile::from_bytes(data);
        a.load_from_file(&mut f, &FormatVersion::new(1, 3), &mut c);
        assert_eq!((a.get_id(), c.agent_cnt), (40, 41));
        // id 比計數器小時計數器不變
        let mut data = Vec::new();
        data.extend_from_slice(&5u32.to_be_bytes());
        data.extend_from_slice(b"OTHER\0\0\0\0\0\0\0\0");
        data.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut f = PortableFile::from_bytes(data);
        a.load_from_file(&mut f, &FormatVersion::new(1, 3), &mut c);
        assert_eq!((a.get_id(), c.agent_cnt), (5, 41));
    }

    #[test]
    fn long_names_are_cut_to_thirteen_bytes() {
        let mut c = IdCounters::default();
        let a = Agent::new("ABCDEFGHIJKLMNOP", true, &mut c);
        let bytes = save_bytes(|f| {
            a.save_to_file(f);
        });
        let mut b = Agent::new("", true, &mut c);
        b.load_from_file(
            &mut PortableFile::from_bytes(bytes),
            &FormatVersion::new(1, 3),
            &mut c,
        );
        assert_eq!(b.get_name(), "ABCDEFGHIJKLM");
    }

    /// 格式 1.0：原生位元組序、名字 15 位元組。與 C++ 對拍程式（`agent_v10`）讀同一份位元組的結果相同。
    #[test]
    fn format_1_0_uses_native_endian_and_fifteen_byte_names() {
        let mut c = IdCounters::default();
        let mut a = Agent::new("X", false, &mut c);
        let mut data = Vec::new();
        data.extend_from_slice(&40u32.to_ne_bytes());
        data.extend_from_slice(b"FIFTEENCHARNAM\0");
        data.extend_from_slice(&[1, 0]);
        data.extend_from_slice(&77u32.to_ne_bytes());
        let mut f = PortableFile::from_bytes(data);
        f.set_system_endian();
        assert!(a.load_from_file(&mut f, &FormatVersion::new(1, 0), &mut c));
        assert_eq!(
            (a.get_id(), a.get_name(), a.is_male(), a.is_active()),
            (40, "FIFTEENCHARNAM", true, false)
        );
        assert_eq!(c.agent_cnt, 41);
    }
}
