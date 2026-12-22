// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/core/gamesession.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/core/gamesession.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 玩家資料：公司與玩家名稱、logo、金錢、遊戲時間、50 個地區（任務）的狀態、研究。
//!
//! C++ 的全域陣列 `g_Blocks` 與 `g_syndicate_color_id` 改成本結構的欄位。`GameSession::rng_`（`mt19937`）
//! 與 `rand()` 都改由呼叫端傳入的 [`GameRng`] 提供：`mt19937` 用它內部的那一個，`rand()` 用它的 glibc 版。
//!
//! 照搬的 C++ 行為：
//! - `loadFromFile` 以 `currentTime_.setTime(read32(), read32(), read32())` 讀時間。GCC 由右至左求值引數
//!   （見 `rust/oracle/kmeta/evalorder.cpp`），所以檔案的年、日、時依序成為小時、日、年；年份（85 以上）
//!   當小時不合法，`setTime` 什麼都不做，讀檔後的時間停在 `reset` 的 85 年第 1 日 0 時。
//! - `currentTime()` 回傳複本，`cheatAccelerateTime` 改的是複本，作弊無效。

use fs_engine::app_context::AppContext;
use fs_engine::gfx::logo_manager::{LogoManager, MAX_COLOUR};
use fs_kernel::mgr::research_manager::ResearchManager;
use fs_kernel::mgr::weapon_manager::WeaponManager;
use fs_kernel::model::id_counters::IdCounters;
use fs_kernel::model::time::GameTime;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::rng::GameRng;

/// 居民滿意度，數值同 C++ `Status_Pop`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum StatusPop {
    VeryHappy = 5,
    Happy = 4,
    Content = 3,
    Unhappy = 2,
    Discontent = 1,
    Rebel = 0,
}

/// 地區狀態，數值同 C++ `Status_Blk`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum StatusBlk {
    Unavail = 0,
    Avail = 1,
    Finished = 2,
    Rebel = 3,
}

/// 一個地區，對應 C++ `Block`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// 語言檔鍵，例如 `#CNTRY_17`。
    pub name: &'static str,
    /// 預設人口。
    pub def_population: i32,
    /// 目前人口。
    pub population: i32,
    pub mis_id: i32,
    pub tax: i32,
    /// 當天累積的稅率變動，每天結束時加到 `tax`。
    pub add_to_tax: i32,
    pub pop_status: StatusPop,
    /// 再過幾天改變滿意度。
    pub days_to_next_status: i32,
    /// 目前滿意度已經過的天數。
    pub days_status_elapsed: i32,
    pub status: StatusBlk,
    /// 完成這個任務後開放的地區索引，以 `:` 分隔。
    pub next: Option<&'static str>,
    /// 擁有這個地區的敵對財團（`syndicate_color_id` 的索引）。地區狀態為未開放或可玩時才有意義。
    pub syndicate_owner: u8,
    /// 簡報的情報等級。
    pub info_level: u8,
    /// 簡報的強化等級。
    pub enhance_level: u8,
    /// 調色盤檔 `hpal0X.dat` 的 X。
    pub palette_id: u8,
}

/// 任務總數，對應 `GameSession::NB_MISSION`。
pub const NB_MISSION: usize = 50;
/// 使用者與公司名稱的最大長度（UTF-8 位元組，輸入欄位與存檔欄位相同），對應 `GameSession::kNameMaxSize`。
pub const NAME_MAX_SIZE: usize = 16;
/// 財團總數（含玩家），對應 `kMaxSyndicate`。
pub const MAX_SYNDICATE: usize = 8;

const fn blk(
    name: &'static str,
    def_population: i32,
    mis_id: i32,
    next: Option<&'static str>,
    palette_id: u8,
) -> Block {
    Block {
        name,
        def_population,
        population: def_population,
        mis_id,
        tax: 30,
        add_to_tax: 0,
        pop_status: StatusPop::VeryHappy,
        days_to_next_status: 0,
        days_status_elapsed: 0,
        status: StatusBlk::Unavail,
        next,
        syndicate_owner: 0,
        info_level: 0,
        enhance_level: 0,
        palette_id,
    }
}

/// `g_Blocks` 的初值。
const BLOCKS: [Block; NB_MISSION] = [
    blk("#CNTRY_17", 46000000, 17, None, 3),            // 0 - ALASKA
    blk("#CNTRY_39", 56000000, 39, None, 5),            // 1 - NORTHWEST TERRITORIES
    blk("#CNTRY_08", 58000000, 8, None, 4),             // 2 - NORTHEAST TERRITORIES
    blk("#CNTRY_16", 40000000, 16, None, 2),            // 3 - GREENLAND
    blk("#CNTRY_20", 54000000, 20, Some("10"), 1),      // 4 - Scandinavia
    blk("#CNTRY_18", 40000000, 18, Some("6:12:13"), 4), // 5 - Ural
    blk("#CNTRY_22", 54000000, 22, Some("7:13"), 3),    // 6 - Siberia
    blk("#CNTRY_12", 56000000, 12, Some("0"), 3),       // 7 - KAMCHATKA
    blk("#CNTRY_21", 58000000, 21, None, 2),            // 8 - YUKON
    blk("#CNTRY_01", 48000000, 1, Some("4"), 2),        // 9 - West Eur.
    blk("#CNTRY_15", 50000000, 15, Some("11"), 1),      // 10 - Central Eur.
    blk("#CNTRY_10", 52000000, 10, Some("5"), 1),       // 11 - Eastern Eur.
    blk("#CNTRY_09", 42000000, 9, Some("23:24"), 5),    // 12 - KAZAKHSTAN
    blk("#CNTRY_03", 52000000, 3, Some("14"), 4),       // 13 - MONGOLIA
    blk("#CNTRY_02", 42000000, 2, None, 3),             // 14 - FAR EAST
    blk("#CNTRY_42", 44000000, 42, None, 3),            // 15 - New found land
    blk("#CNTRY_05", 46000000, 5, None, 1),             // 16 - California
    blk("#CNTRY_23", 56000000, 23, None, 4),            // 17 - Rockies
    blk("#CNTRY_34", 58000000, 34, None, 5),            // 18 - Midwest
    blk("#CNTRY_29", 40000000, 29, None, 5),            // 19 - New England
    blk("#CNTRY_28", 50000000, 28, None, 4),            // 20 - Algeria
    blk("#CNTRY_35", 40000000, 35, None, 1),            // 21 - Lybia
    blk("#CNTRY_06", 50000000, 6, None, 2),             // 22 - Irak
    blk("#CNTRY_04", 52000000, 4, None, 5),             // 23 - Iran
    blk("#CNTRY_50", 54000000, 50, None, 1),            // 24 - China
    blk("#CNTRY_32", 40000000, 32, None, 3),            // 25 - Colorado
    blk("#CNTRY_24", 42000000, 24, None, 5),            // 26 - Southern state
    blk("#CNTRY_37", 44000000, 37, None, 3),            // 27 - Atlantic Accelerator
    blk("#CNTRY_41", 58000000, 41, None, 2),            // Mauritania
    blk("#CNTRY_33", 44000000, 33, None, 4),            // Sudan
    blk("#CNTRY_38", 54000000, 38, None, 4),            // Arabia
    blk("#CNTRY_07", 56000000, 7, None, 1),             // India
    blk("#CNTRY_48", 58000000, 48, None, 4),            // Pacific Rim
    blk("#CNTRY_26", 44000000, 26, None, 2),            // Mexico
    blk("#CNTRY_44", 46000000, 44, None, 5),            // Colombia
    blk("#CNTRY_45", 48000000, 45, None, 1),            // Nigeria
    blk("#CNTRY_27", 58000000, 27, None, 3),            // Zaire
    blk("#CNTRY_40", 48000000, 40, None, 1),            // Kenya
    blk("#CNTRY_14", 58000000, 14, None, 5),            // Peru
    blk("#CNTRY_36", 40000000, 36, None, 2),            // Venezuela
    blk("#CNTRY_46", 42000000, 46, None, 2),            // Brazil
    blk("#CNTRY_31", 48000000, 31, None, 2),            // South Africa
    blk("#CNTRY_13", 46000000, 13, None, 4),            // Mozambique
    blk("#CNTRY_11", 48000000, 11, None, 2),            // Western Australia
    blk("#CNTRY_19", 42000000, 19, None, 5),            // Northern Territories
    blk("#CNTRY_43", 48000000, 43, None, 4),            // New South Wales
    blk("#CNTRY_49", 58000000, 49, None, 5),            // Paraguay
    blk("#CNTRY_30", 40000000, 30, None, 1),            // Argentina
    blk("#CNTRY_47", 58000000, 47, None, 3),            // Uruguay
    blk("#CNTRY_25", 48000000, 25, None, 1),            // Indonesia
];

/// 玩家資料，對應 C++ `GameSession`。
pub struct GameSession {
    logo: i32,
    /// logo 顏色編號（`LogoManager` 的顏色索引）。
    logo_colour: i32,
    money: u32,
    company_name: String,
    username: String,
    current_time: GameTime,
    /// 地圖選單目前選取的地區。
    selected_blck: u8,
    /// 作弊：全部任務可玩。
    enable_all_mis: bool,
    /// 作弊：可重玩已完成的任務。
    replay_mission: bool,
    research_man: ResearchManager,
    blocks: [Block; NB_MISSION],
    /// 七個敵對財團的 logo 顏色編號，對應 `g_syndicate_color_id`。
    syndicate_color_id: [i32; MAX_SYNDICATE - 1],
}

impl Default for GameSession {
    fn default() -> Self {
        GameSession::new()
    }
}

impl GameSession {
    /// 對應建構子。資料未初始化，要呼叫 [`GameSession::reset`]。
    pub fn new() -> GameSession {
        GameSession {
            logo: 0,
            logo_colour: 0,
            money: 0,
            company_name: String::new(),
            username: String::new(),
            current_time: GameTime::new(),
            selected_blck: 0,
            enable_all_mis: false,
            replay_mission: false,
            research_man: ResearchManager::new(),
            blocks: BLOCKS,
            // 全域陣列零初始化
            syndicate_color_id: [0; MAX_SYNDICATE - 1],
        }
    }

    /// 重設所有資料，最後重設研究。研究載入失敗時回傳 false。
    ///
    /// C++ 的研究管理器以建構時傳入的指標取得武器管理器；Rust 版由呼叫端傳入 `weapons` 與 `counters`。
    pub fn reset(
        &mut self,
        rng: &mut GameRng,
        ctx: &AppContext,
        weapons: &WeaponManager,
        counters: &mut IdCounters,
    ) -> bool {
        self.reset_without_research(rng);
        self.research_man.reset(ctx, weapons, counters)
    }

    fn reset_without_research(&mut self, rng: &mut GameRng) {
        // 敵對財團的預設顏色
        self.syndicate_color_id = [1, 2, 3, 4, 5, 6, 7];

        // 玩家的預設值
        self.logo = 0;
        self.logo_colour = 0;
        self.company_name.clear();
        self.username.clear();
        self.money = 30000;

        // 每個敵對財團一開始擁有的地區數
        let mut map_count: [i32; 7] = [7, 7, 7, 7, 7, 7, 8];
        for b in self.blocks.iter_mut() {
            b.status = if self.enable_all_mis { StatusBlk::Avail } else { StatusBlk::Unavail };
            b.tax = 30;
            b.add_to_tax = 0;
            b.pop_status = StatusPop::VeryHappy;
            b.population = b.def_population;
            b.days_to_next_status = 0;
            b.days_status_elapsed = 0;

            // 找一個敵對財團當擁有者
            loop {
                let index = Self::random_enemy_syndicate_id(rng);
                if map_count[index as usize] > 0 {
                    b.syndicate_owner = index;
                    map_count[index as usize] -= 1;
                    break;
                }
            }

            // 簡報資訊歸零
            b.info_level = 0;
            b.enhance_level = 0;
        }

        // 預設第一個可玩的任務是西歐
        self.selected_blck = 9;
        self.blocks[self.selected_blck as usize].status = StatusBlk::Avail;

        self.current_time.reset();
    }

    /// 對應 `getRandomEnemySyndicateId`：`uniform_int_distribution<int>(0, kMaxSyndicate - 2)(rng_)`。
    pub fn random_enemy_syndicate_id(rng: &mut GameRng) -> u8 {
        rng.uniform_int(0, MAX_SYNDICATE as i32 - 2) as u8
    }

    pub fn logo(&self) -> i32 {
        self.logo
    }

    pub fn set_logo(&mut self, new_logo: i32) {
        self.logo = new_logo;
    }

    pub fn logo_colour(&self) -> i32 {
        self.logo_colour
    }

    /// 改玩家 logo 顏色。新顏色已被某個敵對財團使用時，兩者對調。
    pub fn set_logo_colour(&mut self, new_colour: i32) {
        if let Some(c) = self.syndicate_color_id.iter_mut().find(|c| **c == new_colour) {
            *c = self.logo_colour;
        }
        self.logo_colour = new_colour;
    }

    pub fn company_name(&self) -> &str {
        &self.company_name
    }

    pub fn set_company_name(&mut self, name: &str) {
        self.company_name = name.to_string();
    }

    pub fn user_name(&self) -> &str {
        &self.username
    }

    pub fn set_user_name(&mut self, name: &str) {
        self.username = name.to_string();
    }

    pub fn money(&self) -> u32 {
        self.money
    }

    pub fn set_money(&mut self, m: u32) {
        self.money = m;
    }

    /// C++ 以 `uint32_t` 相加，溢位時繞回。
    pub fn increase_money(&mut self, amount: u32) {
        self.money = self.money.wrapping_add(amount);
    }

    /// 最多扣到 0。
    pub fn decrease_money(&mut self, amount: u32) {
        let amount = amount.min(self.money);
        self.money -= amount;
    }

    pub fn can_afford(&self, amount: u32) -> bool {
        self.money >= amount
    }

    pub fn research_manager(&self) -> &ResearchManager {
        &self.research_man
    }

    pub fn research_manager_mut(&mut self) -> &mut ResearchManager {
        &mut self.research_man
    }

    /// 目前時間的複本，對應 `currentTime()`（C++ 也回傳複本）。
    pub fn current_time(&self) -> GameTime {
        self.current_time.clone()
    }

    /// 第 `index` 個地區。
    pub fn block(&self, index: usize) -> &Block {
        &self.blocks[index]
    }

    pub fn block_mut(&mut self, index: usize) -> &mut Block {
        &mut self.blocks[index]
    }

    /// 全部地區。
    pub fn blocks(&self) -> &[Block; NB_MISSION] {
        &self.blocks
    }

    pub fn selected_block_id(&self) -> u8 {
        self.selected_blck
    }

    pub fn selected_block(&self) -> &Block {
        &self.blocks[self.selected_blck as usize]
    }

    pub fn selected_block_mut(&mut self) -> &mut Block {
        &mut self.blocks[self.selected_blck as usize]
    }

    /// 設定選取的地區；`index` 不小於 50 時不變。
    pub fn set_selected_block_id(&mut self, index: u8) {
        if (index as usize) < NB_MISSION {
            self.selected_blck = index;
        }
    }

    /// 地區顏色（選單調色盤索引）：已完成或叛亂的地區屬於玩家，其餘依擁有的敵對財團。
    pub fn get_owner_color(&self, blk: &Block, logos: &LogoManager) -> u8 {
        match blk.status {
            StatusBlk::Finished | StatusBlk::Rebel => logos.get_color_at_index(self.logo_colour),
            _ => logos.get_color_at_index(self.syndicate_color_id[blk.syndicate_owner as usize]),
        }
    }

    /// 完成目前任務：地區歸玩家。
    pub fn mark_selected_block_completed(&mut self) {
        let b = &mut self.blocks[self.selected_blck as usize];
        b.status = StatusBlk::Finished;
        b.pop_status = StatusPop::VeryHappy;
        b.syndicate_owner = 0;
    }

    /// 作弊：全部任務可玩。
    pub fn cheat_enable_all_mission(&mut self) {
        self.enable_all_mis = true;
        for b in self.blocks.iter_mut() {
            if b.status == StatusBlk::Unavail {
                b.status = StatusBlk::Avail;
            }
        }
    }

    /// 作弊：可重玩已完成的任務。
    pub fn cheat_replay_mission(&mut self) {
        self.replay_mission = true;
    }

    pub fn can_replay_mission(&self) -> bool {
        self.replay_mission
    }

    /// 作弊：加速時間。C++ 對 `currentTime()` 的複本呼叫，所以沒有效果（照搬）。
    pub fn cheat_accelerate_time(&mut self) {
        let mut copy = self.current_time();
        copy.cheat_accelerate_time();
    }

    /// 把選取地區當天的稅率變動加上 `amount`；結果在 0 到 100 之間才接受，回傳是否改變。
    pub fn add_to_tax_rate(&mut self, amount: i32) -> bool {
        let b = &mut self.blocks[self.selected_blck as usize];
        let new_rate = b.tax + b.add_to_tax + amount;
        if (0..=100).contains(&new_rate) {
            b.add_to_tax += amount;
            return true;
        }
        false
    }

    /// 給定人口與稅率的稅收。
    pub fn get_tax_revenue(population: i32, rate: i32) -> i32 {
        // 與原版的公式不完全相同（C++ 註解）
        ((population / 1000000 + 1) * 1375 * rate) / 1000
    }

    /// 經過 `elapsed` 毫秒，回傳經過的小時數。
    pub fn add_elapsed_time(&mut self, elapsed: u32) -> u32 {
        self.current_time.update_time(elapsed)
    }

    /// 再過幾天改變滿意度。
    fn get_days_before_change(status: StatusPop, tax: i32, rng: &mut GameRng) -> i32 {
        if tax <= 30 {
            // 30% 以下慢慢變好：每 15 天
            return 15;
        } else if tax >= 90 {
            // 90% 以上每 1 或 2 天變差
            return 1 + (rng.rand() % 2);
        }

        // 30% 到 90% 之間：基本天數的百分比加上 -1 到 +1 天的變化
        let base = 12;
        let delta = 1 - (rng.rand() % 2);
        let mut days = (100 - tax) * base / 100 + delta;

        // 不能是 0 天
        if days <= 0 {
            days = 1;
        }

        // 「普通」到「不滿」之間多停 1 到 2 天
        if status == StatusPop::Content {
            days = days + 1 + (rng.rand() % 2);
        }

        days
    }

    /// 新的人口數：每天變動 100 到 300 人，2/5 機率減少。
    fn get_new_population(default_pop: i32, curr_pop: i32, rng: &mut GameRng) -> i32 {
        let mut add = 100 + (rng.rand() % 200);
        let op = if (rng.rand() % 5) > 1 { 1 } else { -1 };
        add *= op;

        if (default_pop + 2000) < (curr_pop + add) || (default_pop - 1000) > (curr_pop + add) {
            // 超出範圍就反向
            curr_pop - add
        } else {
            curr_pop + add
        }
    }

    /// 每天更新所有地區的人口與滿意度，回傳收到的稅金。
    pub fn update_countries(&mut self, rng: &mut GameRng) -> u32 {
        let mut amount: i32 = 0;

        for b in self.blocks.iter_mut() {
            // 人口
            b.population = Self::get_new_population(b.def_population, b.population, rng);

            if b.status == StatusBlk::Finished {
                // 滿意度
                if b.days_status_elapsed < b.days_to_next_status {
                    b.days_status_elapsed += 1;

                    if b.days_status_elapsed == b.days_to_next_status {
                        // 到期：改變滿意度並重設計數
                        b.days_status_elapsed = 0;
                        b.days_to_next_status = Self::get_days_before_change(b.pop_status, b.tax, rng);

                        // 30% 以上變差
                        let down = b.tax > 30;

                        match b.pop_status {
                            StatusPop::VeryHappy => {
                                if down {
                                    b.pop_status = StatusPop::Happy;
                                }
                            }
                            StatusPop::Happy => {
                                if down {
                                    b.pop_status = StatusPop::Content;
                                } else {
                                    b.pop_status = StatusPop::VeryHappy;
                                    // 已到最高，不再變化
                                    b.days_to_next_status = 0;
                                }
                            }
                            StatusPop::Content => {
                                b.pop_status = if down { StatusPop::Unhappy } else { StatusPop::Happy };
                            }
                            StatusPop::Unhappy => {
                                b.pop_status = if down { StatusPop::Discontent } else { StatusPop::Content };
                            }
                            StatusPop::Discontent => {
                                if down {
                                    b.pop_status = StatusPop::Rebel;
                                    b.status = StatusBlk::Rebel;
                                    b.days_to_next_status = 0;
                                } else {
                                    b.pop_status = StatusPop::Unhappy;
                                }
                            }
                            StatusPop::Rebel => {}
                        }
                    }
                }

                // 狀態沒變成叛亂才收稅
                if b.status == StatusBlk::Finished {
                    amount = amount.wrapping_add(Self::get_tax_revenue(b.population, b.tax));
                }

                // 把當天的稅率變動加進稅率並重算變化
                if b.add_to_tax != 0 {
                    let new_tax = b.tax + b.add_to_tax;

                    if new_tax <= 30 {
                        if b.tax > 30 {
                            // 降到 30 以下：停止變差，開始慢慢變好
                            b.days_status_elapsed = 0;
                            // 每升一級都要 15 天
                            b.days_to_next_status = 15;
                        }
                    } else if b.tax <= 30 {
                        // 升到 30 以上：停止變好，開始變差
                        b.days_status_elapsed = 0;
                        b.days_to_next_status = Self::get_days_before_change(b.pop_status, new_tax, rng);
                    } else {
                        // 原本就在 30 以上
                        b.days_to_next_status = Self::get_days_before_change(b.pop_status, new_tax, rng);
                        if b.days_to_next_status <= b.days_status_elapsed {
                            // 新期限已過：把經過天數設在期限前一天
                            b.days_status_elapsed = b.days_to_next_status - 1;
                        }
                    }

                    b.tax = new_tax;
                    b.add_to_tax = 0;
                }
            }
        }

        amount as u32
    }

    /// 寫入存檔的玩家段落。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        // 公司名稱、使用者名稱
        file.write_string(self.company_name.as_bytes(), NAME_MAX_SIZE);
        file.write_string(self.username.as_bytes(), NAME_MAX_SIZE);
        file.write32(self.logo as u32);
        file.write32(self.logo_colour as u32);
        file.write32(self.money);
        // 時間
        file.write32(self.current_time.current_year());
        file.write32(self.current_time.current_day());
        file.write32(self.current_time.current_hour());

        // 任務
        for b in &self.blocks {
            file.write32(b.population as u32);
            file.write32(b.tax as u32);
            file.write32(b.pop_status as i32 as u32);
            file.write32(b.days_to_next_status as u32);
            file.write32(b.days_status_elapsed as u32);
            file.write32(b.status as i32 as u32);
            // 1.2 版之前存的是顏色
            file.write8(b.syndicate_owner);
            file.write8(b.info_level);
            // 1.0 版的 bug 在這裡又寫了一次 infoLevel
            file.write8(b.enhance_level);
        }

        true
    }

    /// 讀取存檔的玩家段落。`logos` 只在 1.3 版之前（顏色存成數值）用來換算顏色編號。
    pub fn load_from_file(&mut self, infile: &mut PortableFile, v: &FormatVersion, logos: &LogoManager) -> bool {
        let name_len = if *v == 0x0100 { 17 } else { NAME_MAX_SIZE as i32 };
        self.company_name = infile.read_string_n_lossy(name_len, true);
        self.username = infile.read_string_n_lossy(name_len, true);

        self.logo = infile.reads32();
        // 1.3 版之前存的是顏色數值，換成編號
        if v.major_version() == 1 && v.minor_version() < 3 {
            let color = infile.reads32();
            for i in 0..MAX_COLOUR {
                if i32::from(logos.get_color_at_index(i)) == color {
                    self.logo_colour = i;
                    break;
                }
            }
        } else {
            self.logo_colour = infile.reads32();
        }

        self.money = infile.read32();
        // 時間：C++ 的 setTime(read32(), read32(), read32()) 由右至左求值（模組說明）
        let first = infile.read32();
        let second = infile.read32();
        let third = infile.read32();
        self.current_time.set_time(third, second, first);

        for i in 0..NB_MISSION {
            let population = infile.reads32();
            let tax = infile.reads32();
            let pop_status = match infile.reads32() {
                0 => StatusPop::Rebel,
                1 => StatusPop::Discontent,
                2 => StatusPop::Unhappy,
                3 => StatusPop::Content,
                4 => StatusPop::Happy,
                _ => StatusPop::VeryHappy,
            };
            let days_to_next_status = infile.reads32();
            let days_status_elapsed = infile.reads32();
            let status = match infile.reads32() {
                1 => StatusBlk::Avail,
                2 => StatusBlk::Finished,
                3 => StatusBlk::Rebel,
                _ => StatusBlk::Unavail,
            };

            // 擁有者（1.2 版之前是顏色）
            let value = infile.read8();
            let mut owner = 0u8;
            if v.major_version() == 1 && v.minor_version() < 2 {
                if status != StatusBlk::Finished && status != StatusBlk::Rebel {
                    // 不屬於玩家：找顏色相同的財團（C++ 找到後不中斷，取最後一個）
                    for (s_idx, &c) in self.syndicate_color_id.iter().enumerate() {
                        if i32::from(value) == c {
                            owner = s_idx as u8;
                        }
                    }
                }
            } else {
                owner = value;
            }
            let info_level = infile.read8();
            let enhance_level = infile.read8();

            let b = &mut self.blocks[i];
            b.population = population;
            b.tax = tax;
            b.pop_status = pop_status;
            b.days_to_next_status = days_to_next_status;
            b.days_status_elapsed = days_status_elapsed;
            b.status = status;
            b.syndicate_owner = owner;
            b.info_level = info_level;
            b.enhance_level = enhance_level;
        }

        true
    }

    /// 敵對財團的顏色編號，對應 `g_syndicate_color_id`。
    pub fn syndicate_color_ids(&self) -> &[i32; MAX_SYNDICATE - 1] {
        &self.syndicate_color_id
    }
}
