// SPDX-License-Identifier: GPL-3.0-or-later
//! C++ 靜態計數器的集中處，由 `GameSession` 持有，以 `&mut IdCounters` 傳進建立函式。見 `docs/adr/0002-kernel-arena-model.md` 的補充一節。
//!
//! C++ 對應：
//!
//! | 欄位 | C++ | 初值 |
//! |---|---|---|
//! | `weapon_id_cnt` | `WeaponInstance::weaponIdCnt`（`uint16_t`） | 0 |
//! | `agent_cnt` | `Agent::agentCnt`（`int`） | 1 |
//! | `research_cnt` | `Research::researchCnt`（`int`） | 1 |
//! | `sfx_id_cnt` | `SFXObject::sfxIdCnt`（`uint16_t`） | 0 |
//!
//! 三個計數器在 C++ 都是行程內的靜態變數，跨任務不歸零；對拍時兩邊要從同一個值開始。

/// 物件與項目 id 的計數器。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdCounters {
    /// 下一個 `WeaponInstance::obj_id`。`uint16_t`，超過 65535 後繞回 0。
    pub weapon_id_cnt: u16,
    /// 下一個 `Agent` id。
    pub agent_cnt: i32,
    /// 下一個 `Research` id。
    pub research_cnt: i32,
    /// 下一個 `SfxObject` 的 id。`uint16_t`，繞回 0。
    pub sfx_id_cnt: u16,
}

impl Default for IdCounters {
    fn default() -> Self {
        IdCounters {
            weapon_id_cnt: 0,
            agent_cnt: 1,
            research_cnt: 1,
            sfx_id_cnt: 0,
        }
    }
}

impl IdCounters {
    pub fn new() -> Self {
        IdCounters::default()
    }

    /// 對應 `weaponIdCnt++`：回傳目前值並加一。
    pub fn next_weapon_id(&mut self) -> u16 {
        let id = self.weapon_id_cnt;
        self.weapon_id_cnt = self.weapon_id_cnt.wrapping_add(1);
        id
    }

    /// 對應 `agentCnt++`。
    pub fn next_agent_id(&mut self) -> i32 {
        let id = self.agent_cnt;
        self.agent_cnt = self.agent_cnt.wrapping_add(1);
        id
    }

    /// 對應 `researchCnt++`。
    pub fn next_research_id(&mut self) -> i32 {
        let id = self.research_cnt;
        self.research_cnt = self.research_cnt.wrapping_add(1);
        id
    }

    /// 對應 `sfxIdCnt++`。
    pub fn next_sfx_id(&mut self) -> u16 {
        let id = self.sfx_id_cnt;
        self.sfx_id_cnt = self.sfx_id_cnt.wrapping_add(1);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_values_and_increment() {
        let mut c = IdCounters::new();
        assert_eq!(c.next_weapon_id(), 0);
        assert_eq!(c.next_weapon_id(), 1);
        assert_eq!(c.next_agent_id(), 1);
        assert_eq!(c.next_research_id(), 1);
        assert_eq!(c.next_research_id(), 2);
    }

    #[test]
    fn weapon_id_wraps_like_uint16() {
        let mut c = IdCounters::new();
        c.weapon_id_cnt = u16::MAX;
        assert_eq!(c.next_weapon_id(), u16::MAX);
        assert_eq!(c.next_weapon_id(), 0);
    }
}
