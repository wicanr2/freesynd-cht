// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/research.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/research.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 單一研究項目（武器或改造）的資金、進度與存檔。`ResearchEndEvent` 對應 `KernelEvent::ResearchEnded`，見 `events.rs`。
//!
//! 數值型別照 C++：`hours`、`coeffId`、`coeffInd_` 是 `short`，進度百分比與倍率表是 `float`，
//! 經費與預估小時是 `int`。進度由 `float` 算式推得，運算順序照抄。
//!
//! 與 C++ 的差異（登記在 known-differences）：
//!
//! - `decrFunding` 把倍率索引減到 -1 之後，C++ 讀 `g_CoeffsFund[-1]` 越界；Rust 的 `curr_funding` 取 0。
//!   索引為 -1 時 `getCurrFunding`、`updateProgression` 都不使用 `currFunding_`，只有存檔會寫出這個欄位。
//! - 從存檔讀到範圍外的 `coeffInd_`（不是 -1 到 9）時，C++ 會越界讀倍率表；Rust 的倍率與預估都不更新、經費取 0。
//! - `updateProgression` 的 `fundPerHour` 為 0 時，C++ 在 `budget / fundPerHour` 除以零當機；Rust 取 0 小時。
//! - 研究名稱以 13 或 15 位元組存檔，截在多位元組字元中間時，Rust 讀回的 `String` 以 U+FFFD 取代壞位元組。

use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;

use super::game_mod::{ModType, ModVersion};
use super::id_counters::IdCounters;
use super::weapon::{Weapon, WeaponType};

/// 各倍率索引對應的經費倍數。
const COEFFS_FUND: [i16; 10] = [1, 2, 4, 6, 10, 15, 30, 50, 75, 100];

/// 各倍率索引對應的進度倍率（每小時增加的百分比）。
const COEFFS_PROG: [f32; 10] = [
    0.416, 0.83, 1.25, 1.666, 2.083, 2.5, 2.941, 3.333, 3.846, 4.166,
];

/// 存檔中研究名稱的長度。
const NAME_LEN: usize = 15;

/// 對應 C++ `Research::EResType`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ResType {
    Equips = 0,
    Mods = 1,
}

/// 對應 C++ `Research::EResStatus`，數值相同（存檔直接寫這個數值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ResStatus {
    NotStarted = 0,
    Started = 1,
    Suspended = 2,
    Finished = 3,
}

/// 進度曲線上的一點。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressPoint {
    pub percentage: f32,
    pub hours: i16,
    pub coeff_id: i16,
}

/// 倍率索引對應的經費倍數。索引在 0 到 9 以外（C++ 越界）時回 0。
fn coeff_fund(ind: i16) -> i32 {
    usize::try_from(ind)
        .ok()
        .and_then(|i| COEFFS_FUND.get(i))
        .map_or(0, |&c| i32::from(c))
}

/// 倍率索引對應的進度倍率。索引在 0 到 9 以外時回 `None`。
fn coeff_prog(ind: i16) -> Option<f32> {
    usize::try_from(ind)
        .ok()
        .and_then(|i| COEFFS_PROG.get(i))
        .copied()
}

/// 對應 C++ `Research`。
#[derive(Debug, Clone, PartialEq)]
pub struct Research {
    /// 唯一 id，來自 `IdCounters::research_cnt`。
    id: i32,
    res_type: ResType,
    /// 研究武器時才有意義。
    weapon: WeaponType,
    /// 這項研究完成後的下一項武器研究。
    next_weapon: WeaponType,
    /// 研究改造時才有意義。
    mod_type: ModType,
    mod_version: ModVersion,
    name: String,
    min_funding: i32,
    curr_funding: i32,
    status: ResStatus,
    /// 經費與進度的倍率索引，-1 表示沒有經費。
    coeff_ind: i16,
    /// 預估還要幾小時完成。
    projected_hour: i32,
    progress_list: Vec<ProgressPoint>,
}

impl Research {
    /// 對應 `Research(wType, name, min, nextWeapon)`。
    pub fn new_weapon(
        w_type: WeaponType,
        name: &str,
        min: i32,
        next_weapon: WeaponType,
        counters: &mut IdCounters,
    ) -> Research {
        let mut r = Research::init(name, min, counters);
        r.weapon = w_type;
        r.res_type = ResType::Equips;
        r.next_weapon = next_weapon;
        r
    }

    /// 對應 `Research(mType, ver, name, min)`。
    pub fn new_mod(
        m_type: ModType,
        ver: ModVersion,
        name: &str,
        min: i32,
        counters: &mut IdCounters,
    ) -> Research {
        let mut r = Research::init(name, min, counters);
        r.res_type = ResType::Mods;
        r.mod_type = m_type;
        r.mod_version = ver;
        r
    }

    /// 對應 `Research::init`。
    fn init(name: &str, min: i32, counters: &mut IdCounters) -> Research {
        Research {
            id: counters.next_research_id(),
            res_type: ResType::Equips,
            weapon: WeaponType::Unknown,
            next_weapon: WeaponType::Unknown,
            mod_type: ModType::Unknown,
            mod_version: ModVersion::V1,
            name: name.to_string(),
            min_funding: min,
            curr_funding: min,
            status: ResStatus::NotStarted,
            coeff_ind: 0,
            // 倍率 1 時研究要 10 天，共 240 小時
            projected_hour: 240,
            // 進度清單的第一個點
            progress_list: vec![ProgressPoint {
                percentage: 0.0,
                hours: 0,
                coeff_id: 0,
            }],
        }
    }

    pub fn get_id(&self) -> i32 {
        self.id
    }

    pub fn get_type(&self) -> ResType {
        self.res_type
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }

    pub fn get_min_funding(&self) -> i32 {
        self.min_funding
    }

    pub fn get_max_funding(&self) -> i32 {
        self.min_funding * 100
    }

    /// 目前經費。倍率索引為 -1 時是 0。
    pub fn get_curr_funding(&self) -> i32 {
        if self.coeff_ind == -1 {
            0
        } else {
            coeff_fund(self.coeff_ind) * self.min_funding
        }
    }

    pub fn get_status(&self) -> ResStatus {
        self.status
    }

    /// 被研究的武器。
    pub fn get_search_weapon(&self) -> WeaponType {
        self.weapon
    }

    /// 下一項武器研究。
    pub fn get_next_weapon_res(&self) -> WeaponType {
        self.next_weapon
    }

    /// 被研究的改造類型。
    pub fn get_search_mod_type(&self) -> ModType {
        self.mod_type
    }

    /// 被研究的改造版本。
    pub fn get_search_mod_version(&self) -> ModVersion {
        self.mod_version
    }

    /// 倍率索引。
    pub fn coeff_ind(&self) -> i16 {
        self.coeff_ind
    }

    /// 提高經費一級。回傳經費是否改變。
    pub fn incr_funding(&mut self) -> bool {
        if self.coeff_ind < 9 {
            self.coeff_ind += 1;
            self.update_projection();
            self.curr_funding = self.min_funding * coeff_fund(self.coeff_ind);
            return true;
        }
        false
    }

    /// 降低經費一級，最低到 -1（沒有經費）。回傳經費是否改變。
    pub fn decr_funding(&mut self) -> bool {
        if self.coeff_ind >= 0 {
            self.coeff_ind -= 1;
            self.update_projection();
            // 索引為 -1 時 C++ 越界讀取，Rust 取 0
            self.curr_funding = self.min_funding * coeff_fund(self.coeff_ind);
            return true;
        }
        false
    }

    /// 開始研究。
    pub fn start(&mut self) {
        self.status = ResStatus::Started;
    }

    /// 暫停研究。
    pub fn suspend(&mut self) {
        self.status = ResStatus::Suspended;
    }

    pub fn get_projected_hour(&self) -> i32 {
        self.projected_hour
    }

    pub fn get_progress_list(&self) -> &[ProgressPoint] {
        &self.progress_list
    }

    /// 依最後一個進度點與目前倍率重算完成的小時。
    fn update_projection(&mut self) {
        if self.coeff_ind != -1
            && let Some(coeff) = coeff_prog(self.coeff_ind)
            && let Some(last) = self.progress_list.last()
        {
            let x = (100.0_f32 - last.percentage + coeff * f32::from(last.hours)) / coeff;
            self.projected_hour = x as i32;
        }
    }

    /// 推進研究 `hour_elapsed` 小時，`budget` 是可用經費。回傳這段時間花掉的錢。
    pub fn update_progression(&mut self, hour_elapsed: i16, budget: i32) -> i32 {
        let mut hour_elapsed = hour_elapsed;
        let mut cost: i32 = 0;
        if self.coeff_ind != -1 && self.status == ResStatus::Started {
            // 進度清單至少有一個點（init 與 load 後的 update_projection 假設如此）
            let Some(&last_pt) = self.progress_list.last() else {
                return 0;
            };
            let Some(coeff) = coeff_prog(self.coeff_ind) else {
                return 0;
            };
            let mut new_pt = ProgressPoint {
                percentage: 0.0,
                hours: 0,
                coeff_id: self.coeff_ind,
            };

            // 經過的小時不能超過預估
            if i32::from(last_pt.hours) + i32::from(hour_elapsed) > self.projected_hour {
                hour_elapsed = (self.projected_hour - i32::from(last_pt.hours)) as i16;
            }

            // 檢查付不付得起
            let fund_per_hour = self.curr_funding / 24;
            let max_cost = fund_per_hour * i32::from(hour_elapsed);
            if max_cost > budget {
                hour_elapsed = budget.checked_div(fund_per_hour).unwrap_or(0) as i16;
            }

            if i32::from(last_pt.hours) + i32::from(hour_elapsed) >= self.projected_hour {
                // 經過的小時達到預估，研究完成
                new_pt.percentage = 100.0;
                new_pt.hours = self.projected_hour as i16;
                self.status = ResStatus::Finished;
                cost = (self.projected_hour - i32::from(last_pt.hours)) * fund_per_hour;
            } else {
                new_pt.hours = (i32::from(last_pt.hours) + i32::from(hour_elapsed)) as i16;
                new_pt.percentage = coeff
                    * ((i32::from(new_pt.hours) - i32::from(last_pt.hours)) as f32)
                    + last_pt.percentage;
                cost = i32::from(hour_elapsed) * fund_per_hour;
            }

            if self.coeff_ind == last_pt.coeff_id {
                // 進度速率相同，把最後一點換成新的點
                self.progress_list.pop();
            }
            self.progress_list.push(new_pt);
        }

        cost
    }

    /// 用已有的武器加速研究：進度加 25%，名稱改成該武器的名字。只對武器研究有效。
    pub fn improve(&mut self, weapon: &Weapon) {
        if self.res_type == ResType::Equips {
            self.name = weapon.get_name().to_string();

            let Some(&last_pt) = self.progress_list.last() else {
                return;
            };
            // update_progression 在 coeffInd_ == lastPt.coeffId 時會把最後一點換掉，
            // 為了避免這個加成點被換掉，把它的 coeffId 設成 -1
            let new_pt = ProgressPoint {
                coeff_id: -1,
                hours: last_pt.hours,
                // 研究加成
                percentage: last_pt.percentage + 25.0_f32,
            };

            // 加進清單
            self.progress_list.push(new_pt);

            if new_pt.percentage < 100.0_f32 {
                // 研究未完成，更新預估
                self.update_projection();
            } else {
                self.status = ResStatus::Finished;
            }
        }
    }

    /// 寫入存檔。武器研究先寫武器類型；改造研究先寫改造類型與版本。
    /// 之後依序是 id、名稱（15 位元組）、目前經費、狀態、倍率索引、進度點數量與各點。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        if self.res_type == ResType::Equips {
            // 武器專屬資訊
            file.write32(self.weapon as i32 as u32);
        } else {
            // 改造專屬資訊
            file.write32(self.mod_type as i32 as u32);
            file.write32(self.mod_version as i32 as u32);
        }

        file.write32(self.id as u32);
        file.write_string(self.name.as_bytes(), NAME_LEN);
        file.write32(self.curr_funding as u32);
        file.write32(self.status as i32 as u32);
        file.write16(self.coeff_ind as u16);

        file.write32(self.progress_list.len() as u32);
        for pt in &self.progress_list {
            file.write_float(pt.percentage);
            file.write16(pt.hours as u16);
            file.write16(pt.coeff_id as u16);
        }

        true
    }

    /// 讀取存檔中 id 以後的欄位（武器或改造類型已由呼叫端讀走）。`res_type` 與 `v` 在 C++ 也沒有使用。
    pub fn load_from_file(
        &mut self,
        infile: &mut PortableFile,
        _res_type: ResType,
        _v: &FormatVersion,
    ) -> bool {
        self.id = infile.read32() as i32;
        self.name = infile.read_string_n_lossy(NAME_LEN as i32, true);
        self.curr_funding = infile.read32() as i32;
        // 狀態：不認得的值保留原狀態
        let status = infile.read32() as i32;
        match status {
            0 => self.status = ResStatus::NotStarted,
            1 => self.status = ResStatus::Started,
            2 => self.status = ResStatus::Suspended,
            3 => self.status = ResStatus::Finished,
            _ => {}
        }
        self.coeff_ind = infile.read16() as i16;

        // 進度清單：先清空
        self.progress_list.clear();
        let nb = infile.read32();
        for _ in 0..nb {
            let percentage = infile.read_float();
            let hours = infile.read16() as i16;
            let coeff_id = infile.read16() as i16;
            self.progress_list.push(ProgressPoint {
                percentage,
                hours,
                coeff_id,
            });
            // 檔案被截斷時串流失敗，之後每次都讀到 0。C++ 仍會照點數補滿零值的點，Rust 就此停止，不讓壞檔的點數撐爆記憶體
            if !infile.good() {
                break;
            }
        }

        // 算預估
        self.update_projection();

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{save_bytes, test_ctx_en, weapon};

    fn uzi_research(counters: &mut IdCounters) -> Research {
        Research::new_weapon(WeaponType::Uzi, "UZI", 96, WeaponType::GaussGun, counters)
    }

    #[test]
    fn initial_values() {
        let mut c = IdCounters::default();
        let r = uzi_research(&mut c);
        let r2 = Research::new_mod(ModType::Legs, ModVersion::V2, "LEGS", 5000, &mut c);
        assert_eq!((r.get_id(), r2.get_id()), (1, 2));
        assert_eq!(c.research_cnt, 3);
        assert_eq!(r.get_type(), ResType::Equips);
        assert_eq!(r2.get_type(), ResType::Mods);
        assert_eq!(r.get_search_weapon(), WeaponType::Uzi);
        assert_eq!(r.get_next_weapon_res(), WeaponType::GaussGun);
        assert_eq!(
            (r2.get_search_mod_type(), r2.get_search_mod_version()),
            (ModType::Legs, ModVersion::V2)
        );
        assert_eq!(
            (
                r.get_min_funding(),
                r.get_max_funding(),
                r.get_curr_funding()
            ),
            (96, 9600, 96)
        );
        assert_eq!(r.get_status(), ResStatus::NotStarted);
        assert_eq!(r.get_projected_hour(), 240);
        assert_eq!(
            r.get_progress_list(),
            &[ProgressPoint {
                percentage: 0.0,
                hours: 0,
                coeff_id: 0
            }]
        );
        assert_eq!(r.get_name(), "UZI");
    }

    #[test]
    fn funding_levels_have_limits() {
        let mut c = IdCounters::default();
        let mut r = uzi_research(&mut c);
        assert!(r.incr_funding());
        assert_eq!((r.get_curr_funding(), r.get_projected_hour()), (192, 120));
        for _ in 0..8 {
            assert!(r.incr_funding());
        }
        assert_eq!((r.coeff_ind(), r.get_curr_funding()), (9, 9600));
        assert!(!r.incr_funding());

        let mut r = uzi_research(&mut c);
        // 降到沒有經費
        assert!(r.decr_funding());
        assert_eq!((r.coeff_ind(), r.get_curr_funding()), (-1, 0));
        assert!(!r.decr_funding());
        // 沒有經費時不會推進
        r.start();
        assert_eq!(r.update_progression(10, 1_000_000), 0);
        assert_eq!(r.get_progress_list().len(), 1);
        // 再提高一級回到倍率 0
        assert!(r.incr_funding());
        assert_eq!((r.coeff_ind(), r.get_curr_funding()), (0, 96));
    }

    #[test]
    fn progression_requires_started_status() {
        let mut c = IdCounters::default();
        let mut r = uzi_research(&mut c);
        assert_eq!(r.update_progression(10, 1_000_000), 0);
        r.start();
        r.suspend();
        assert_eq!(r.get_status(), ResStatus::Suspended);
        assert_eq!(r.update_progression(10, 1_000_000), 0);
        assert_eq!(r.get_progress_list().len(), 1);
    }

    #[test]
    fn progression_advances_and_completes() {
        let mut c = IdCounters::default();
        let mut r = uzi_research(&mut c);
        r.incr_funding(); // 倍率 1：每小時 8 元，預估 120 小時
        r.start();

        assert_eq!(r.update_progression(10, 1_000_000), 80);
        let last = *r.get_progress_list().last().unwrap();
        assert_eq!((last.hours, last.coeff_id), (10, 1));
        assert_eq!(last.percentage, 0.83_f32 * 10.0_f32);
        assert_eq!(r.get_status(), ResStatus::Started);

        // 同一倍率再推進：最後一點被換掉而不是新增
        let len = r.get_progress_list().len();
        assert_eq!(r.update_progression(10, 1_000_000), 80);
        assert_eq!(r.get_progress_list().len(), len);
        assert_eq!(r.get_progress_list().last().unwrap().hours, 20);

        // 超過預估的小時被截到預估：只付剩下的錢
        assert_eq!(r.update_progression(500, 1_000_000), 8 * 100);
        assert_eq!(r.get_status(), ResStatus::Finished);
        let last = *r.get_progress_list().last().unwrap();
        assert_eq!((last.percentage, last.hours), (100.0, 120));
    }

    #[test]
    fn progression_limited_by_budget() {
        let mut c = IdCounters::default();
        let mut r = uzi_research(&mut c); // 倍率 0：每小時 4 元
        r.start();
        // 預算只夠 5 小時
        assert_eq!(r.update_progression(10, 20), 20);
        let last = *r.get_progress_list().last().unwrap();
        assert_eq!(last.hours, 5);
        assert_eq!(last.percentage, 0.416_f32 * 5.0_f32);
        // 預算為 0：沒有進展也不花錢
        assert_eq!(r.update_progression(10, 0), 0);
        assert_eq!(r.get_progress_list().last().unwrap().hours, 5);
    }

    #[test]
    fn improve_adds_twenty_five_percent_and_renames() {
        let ctx = test_ctx_en();
        let pistol = weapon(&ctx, WeaponType::Pistol);
        let mut c = IdCounters::default();
        let mut r = uzi_research(&mut c);
        r.improve(&pistol);
        assert_eq!(r.get_name(), pistol.get_name());
        let last = *r.get_progress_list().last().unwrap();
        assert_eq!((last.percentage, last.hours, last.coeff_id), (25.0, 0, -1));
        // 預估：(100 - 25) / 0.416
        assert_eq!(r.get_projected_hour(), 180);
        assert_eq!(r.get_status(), ResStatus::NotStarted);

        // 加成點的 coeffId 是 -1，之後第一次推進不會把它換掉
        r.start();
        r.update_progression(10, 1_000_000);
        assert_eq!(r.get_progress_list().len(), 3);

        // 累計到 100% 就完成
        let mut r = uzi_research(&mut c);
        for _ in 0..4 {
            r.improve(&pistol);
        }
        assert_eq!(r.get_status(), ResStatus::Finished);
    }

    #[test]
    fn improve_ignores_mod_research() {
        let ctx = test_ctx_en();
        let pistol = weapon(&ctx, WeaponType::Pistol);
        let mut c = IdCounters::default();
        let mut r = Research::new_mod(ModType::Arms, ModVersion::V2, "ARMS", 4000, &mut c);
        r.improve(&pistol);
        assert_eq!(r.get_name(), "ARMS");
        assert_eq!(r.get_progress_list().len(), 1);
    }

    #[test]
    fn save_and_load_round_trip() {
        let ctx = test_ctx_en();
        let pistol = weapon(&ctx, WeaponType::Pistol);
        let mut c = IdCounters::default();
        let mut r = uzi_research(&mut c);
        r.improve(&pistol);
        r.incr_funding();
        r.incr_funding();
        r.start();
        r.update_progression(7, 1_000_000);

        let bytes = save_bytes(|f| {
            r.save_to_file(f);
        });
        // 武器類型 4、id 4、名稱 15、經費 4、狀態 4、倍率 2、點數 4，之後每點 8 位元組
        assert_eq!(
            bytes.len(),
            4 + 4 + 15 + 4 + 4 + 2 + 4 + 8 * r.get_progress_list().len()
        );
        // 檔案是大端序：開頭是武器類型 4（Uzi）
        assert_eq!(&bytes[..4], &[0, 0, 0, 4]);

        let mut f = PortableFile::from_bytes(bytes);
        assert_eq!(f.read32(), WeaponType::Uzi as u32);
        let mut loaded =
            Research::new_weapon(WeaponType::Uzi, "x", 96, WeaponType::GaussGun, &mut c);
        assert!(loaded.load_from_file(&mut f, ResType::Equips, &FormatVersion::new(1, 3)));
        assert_eq!(loaded.get_id(), r.get_id());
        assert_eq!(loaded.get_name(), r.get_name());
        assert_eq!(loaded.get_curr_funding(), r.get_curr_funding());
        assert_eq!(loaded.get_status(), ResStatus::Started);
        assert_eq!(loaded.coeff_ind(), r.coeff_ind());
        assert_eq!(loaded.get_progress_list(), r.get_progress_list());
        assert_eq!(loaded.get_projected_hour(), r.get_projected_hour());
    }

    #[test]
    fn mod_research_saves_type_and_version_first() {
        let mut c = IdCounters::default();
        let r = Research::new_mod(ModType::Eyes, ModVersion::V3, "EYES", 4500, &mut c);
        let bytes = save_bytes(|f| {
            r.save_to_file(f);
        });
        assert_eq!(&bytes[..8], &[0, 0, 0, 4, 0, 0, 0, 2]);
        assert_eq!(bytes.len(), 4 + 4 + 4 + 15 + 4 + 4 + 2 + 4 + 8);
    }

    #[test]
    fn truncated_file_does_not_blow_up() {
        // 點數宣稱 4 十億個，檔案只有一個點
        let mut c = IdCounters::default();
        let r = uzi_research(&mut c);
        let mut bytes = save_bytes(|f| {
            r.save_to_file(f);
        });
        let n = bytes.len();
        bytes[n - 12..n - 8].copy_from_slice(&u32::MAX.to_be_bytes());
        let mut f = PortableFile::from_bytes(bytes);
        f.read32();
        let mut loaded = uzi_research(&mut c);
        loaded.load_from_file(&mut f, ResType::Equips, &FormatVersion::new(1, 3));
        assert!(loaded.get_progress_list().len() <= 3);
    }
}
