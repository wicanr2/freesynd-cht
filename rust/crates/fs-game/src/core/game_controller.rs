// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/core/gamecontroller.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/core/gamecontroller.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 遊戲控制器：持有 kernel 的 Manager 與玩家資料，處理時間流逝、作弊碼、存讀檔。
//!
//! C++ 的單例 `g_gameCtrl`、`g_Session` 與各 Manager 改成本結構的欄位，由 game 層狀態持有，
//! 選單經 `ctx.game.ctrl` 取得。kernel 發出的事件（研究完成）推進 [`GameController::events`]，
//! 呼叫端在 kernel 呼叫返回後取出派送（ADR 0004）。
//!
//! 依賴任務模擬（`Mission`、`PedInstance`、`MissionManager`）的部分由 game-b 移植：
//! `loadBriefing`、`loadSelectedMission`、`handle_mission_end` 中同步隊員的 `transferAgentToCryoChamber`，
//! 以及 `reset` 開頭的 `g_missionCtrl.destroyMission()`。各處註明「game-b 待移植」。

use fs_engine::app_context::AppContext;
use fs_engine::gfx::logo_manager::LogoManager;
use fs_engine::gfx::tile_manager::TileManager;
use fs_kernel::events::EventQueue;
use fs_kernel::mgr::agent_manager::{AgentManager, MAX_AGENT, SQUAD_MAX_SLOT};
use fs_kernel::mgr::mod_manager::ModManager;
use fs_kernel::mgr::weapon_manager::WeaponManager;
use fs_kernel::model::game_mod::{ModType, ModVersion};
use fs_kernel::model::id_counters::IdCounters;
use fs_kernel::model::weapon::{WeaponInstance, WeaponType};
use fs_utils::io::file::FilePaths;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::rng::GameRng;

use crate::core::game_session::{GameSession, MAX_SYNDICATE, NB_MISSION, StatusBlk};

/// 存檔格式版本。
pub const SAVE_VERSION_MAJOR: u8 = 1;
pub const SAVE_VERSION_MINOR: u8 = 3;
/// 存檔名稱長度（NUL 補齊）。
pub const SAVE_NAME_LEN: usize = 31;

/// 對應 C++ `GameController`。
pub struct GameController {
    agents: AgentManager,
    weapon_mgr: WeaponManager,
    mods: ModManager,
    /// 任務用的 tile；`initialize` 載入。任務管理器（game-b 待移植）會用到。
    tile_mgr: TileManager,
    session: GameSession,
    /// kernel 物件的 id 計數器（C++ 的靜態計數器）。
    pub counters: IdCounters,
    /// `rand()` 與 `GameSession::rng_`。
    pub rng: GameRng,
    /// kernel 發出、尚未派送的事件。
    pub events: EventQueue,
}

impl GameController {
    /// 對應建構子。Manager 都是空的，要呼叫 [`GameController::initialize`]。
    pub fn new(rng: GameRng) -> GameController {
        GameController {
            agents: AgentManager::new(),
            weapon_mgr: WeaponManager::new(),
            // C++ 的 ModManager 在 reset 時才讀語言檔；Rust 版在建構時讀，所以 initialize 再建一次
            mods: ModManager::new(&AppContext::new()),
            tile_mgr: TileManager::new(),
            session: GameSession::new(),
            counters: IdCounters::default(),
            rng,
            events: EventQueue::new(),
        }
    }

    /// 載入 tile 並重設遊戲資料。
    pub fn initialize(&mut self, ctx: &AppContext) -> bool {
        log::debug!(target: "GameController", "loading game tileset...");
        if let Err(e) = self.tile_mgr.load_tiles(&ctx.paths) {
            log::error!(target: "GameController", "{}", e.0);
            return false;
        }

        log::debug!(target: "GameController", "Loading game data...");
        self.mods = ModManager::new(ctx);
        self.reset(ctx)
    }

    /// 刪除所有幹員。
    pub fn destroy(&mut self) {
        log::debug!(target: "GameController", "Destruction...");
        self.agents.destroy();
    }

    /// 重設成新遊戲：預設改造、武器、幹員、玩家資料與研究。
    pub fn reset(&mut self, ctx: &AppContext) -> bool {
        // game-b 待移植：g_missionCtrl.destroyMission()（目前沒有任務物件可刪）
        self.mods.reset();
        self.weapon_mgr.reset(ctx);
        // C++ 的 TODO：只有女性幹員的作弊碼參數
        self.agents.reset(false, &self.weapon_mgr, &mut self.counters);

        self.session.reset(&mut self.rng, ctx, &self.weapon_mgr, &mut self.counters)
    }

    pub fn agents(&self) -> &AgentManager {
        &self.agents
    }

    pub fn agents_mut(&mut self) -> &mut AgentManager {
        &mut self.agents
    }

    pub fn weapon_manager(&self) -> &WeaponManager {
        &self.weapon_mgr
    }

    pub fn weapon_manager_mut(&mut self) -> &mut WeaponManager {
        &mut self.weapon_mgr
    }

    pub fn mods(&self) -> &ModManager {
        &self.mods
    }

    pub fn mods_mut(&mut self) -> &mut ModManager {
        &mut self.mods
    }

    pub fn tile_manager(&self) -> &TileManager {
        &self.tile_mgr
    }

    /// 對應 `g_Session`。
    pub fn session(&self) -> &GameSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut GameSession {
        &mut self.session
    }

    /// 同時取得幹員（可變）、武器與 id 計數器，供隊伍裝備選單買賣武器。
    pub fn agents_weapons_counters(&mut self) -> (&mut AgentManager, &WeaponManager, &mut IdCounters, &mut GameSession) {
        (&mut self.agents, &self.weapon_mgr, &mut self.counters, &mut self.session)
    }

    /// 同時取得幹員（可變）、改造與玩家資料，供隊伍裝備選單購買改造。
    pub fn agents_mods_session(&mut self) -> (&mut AgentManager, &ModManager, &mut GameSession) {
        (&mut self.agents, &self.mods, &mut self.session)
    }

    /// 取出尚未派送的 kernel 事件。
    pub fn take_events(&mut self) -> EventQueue {
        std::mem::take(&mut self.events)
    }

    /// 啟用作弊碼。不認得的名稱不做事。
    ///
    /// - `DO IT AGAIN`：可重玩已完成的任務
    /// - `NUK THEM`：全部任務可玩，復活幹員
    /// - `OWN THEM`：全部地區歸玩家
    /// - `ROB A BANK`：資金一億
    /// - `TO THE TOP`：資金一億，全部任務可玩
    /// - `COOPER TEAM`：女性幹員、資金一億、全部任務、全部武器與改造
    /// - `STACKED`：資金一億、全部武器與改造、迷你機槍
    /// - `WATCH THE CLOCK`：加速時間
    pub fn set_cheat_code(&mut self, name: &str) {
        match name {
            "DO IT AGAIN" => self.cheat_repeat_or_complete_mission(),
            "NUK THEM" => {
                self.cheat_any_mission();
                self.cheat_resurrect_agents();
            }
            "OWN THEM" => self.cheat_own_all_countries(),
            "ROB A BANK" => self.cheat_funds(),
            "TO THE TOP" => {
                self.cheat_funds();
                self.cheat_any_mission();
            }
            "COOPER TEAM" => {
                self.cheat_female_recruits();
                self.cheat_funds();
                self.cheat_any_mission();
                self.cheat_weapons_and_mods();
                self.cheat_equip_all_mods();
                self.cheat_equip_fancy_weapons();
            }
            "STACKED" => {
                self.cheat_funds();
                self.cheat_weapons_and_mods();
                self.cheat_equip_all_mods();
                self.cheat_equip_miniguns();
            }
            "WATCH THE CLOCK" => self.cheat_accelerate_time(),
            _ => {}
        }
    }

    /// 改玩家資料。
    pub fn change_user_infos(&mut self, company_name: &str, player_name: &str, new_logo: i32, new_color: i32) {
        self.session.set_company_name(company_name);
        self.session.set_user_name(player_name);
        self.session.set_logo(new_logo);
        self.session.set_logo_colour(new_color);
    }

    /// 經過 `elapsed` 毫秒：每過一天更新地區並收稅，再推進研究並扣研究經費。回傳時間是否改變（小時數非 0）。
    ///
    /// 研究完成時 `ResearchEnded` 推進 [`GameController::events`]，由呼叫端派送。
    pub fn update_time(&mut self, ctx: &AppContext, elapsed: u32) -> bool {
        let previous_time = self.session.current_time();
        let hours = self.session.add_elapsed_time(elapsed);

        // 先更新地區收稅
        let days_elapsed = self.session.current_time().diff_in_days(&previous_time);
        for _ in 0..days_elapsed {
            let amount = self.session.update_countries(&mut self.rng);
            self.session.increase_money(amount);
        }

        // 再推進研究；C++ 把 uint32_t 的小時與金錢傳給 int 參數
        let money = self.session.money();
        let spent = self.session.research_manager_mut().process(
            hours as i32,
            money as i32,
            ctx,
            &mut self.weapon_mgr,
            &mut self.mods,
            &mut self.counters,
            &mut self.events,
        );
        self.session.decrease_money(spent as u32);

        hours != 0
    }

    /// 對應 `loadBriefing(n)`。
    pub fn load_briefing(&mut self, _n: i32) {
        unimplemented!("game-b 待移植：MissionManager::loadBriefing");
    }

    /// 依地圖上選取的地區載入任務。對應 `loadSelectedMission`。
    pub fn load_selected_mission(&mut self) -> bool {
        unimplemented!("game-b 待移植：MissionManager::loadMission(block.mis_id, block.paletteId)");
    }

    /// `handle_mission_end` 中不依賴 `Mission` 物件的部分：以任務耗時更新時間；任務成功時地區歸玩家、
    /// 開放後續地區並模擬敵對財團的行動。
    ///
    /// game-b 待移植：C++ 在 `updateTime` 與檢查成功之間呼叫 `transferAgentToCryoChamber(p_mission)`，
    /// 把任務中的隊員武器同步回冷凍艙、移除陣亡幹員、加入說服來的幹員。game-b 在呼叫本函式前後補上。
    pub fn handle_mission_end_without_mission(&mut self, ctx: &AppContext, mission_duration: u32, completed: bool) {
        self.update_time(ctx, mission_duration);

        // game-b 待移植：transferAgentToCryoChamber(p_mission)

        if completed {
            self.session.mark_selected_block_completed();

            // 開放後續任務
            if let Some(next) = self.session.selected_block().next {
                // strtok 略過空字串；atoi 讀不到數字時為 0
                for token in next.split(':').filter(|t| !t.is_empty()) {
                    let id = atoi(token);
                    let next_blk = self.session.block_mut(id as usize);
                    if next_blk.status == StatusBlk::Unavail {
                        // 只開放尚未完成的任務
                        next_blk.status = StatusBlk::Avail;
                    }
                }
            }

            // 模擬敵對財團的行動
            self.simulate_enemy_moves();
        }
    }

    /// 敵對財團之間隨機轉手地區，次數依仍擁有地區的財團數而定。
    pub fn simulate_enemy_moves(&mut self) {
        let mut nb_active_synds = 0;
        // 每個財團擁有的地區
        let mut blocks_per_synd: [Vec<usize>; MAX_SYNDICATE - 1] = Default::default();
        for i in 0..NB_MISSION {
            let blk = self.session.block(i);
            if blk.status == StatusBlk::Avail || blk.status == StatusBlk::Unavail {
                let owner = blk.syndicate_owner as usize;
                if blocks_per_synd[owner].is_empty() {
                    // 找到一個不屬於玩家的地區：它的擁有者算作活動中的財團
                    nb_active_synds += 1;
                }
                blocks_per_synd[owner].push(i);
            }
        }

        let mut nb_mvt = self.get_nb_mvt_for_active_synds(nb_active_synds);

        // 已轉手過的地區，避免重複
        let mut used_block: Vec<usize> = Vec::new();
        while nb_mvt > 0 {
            nb_mvt -= 1;
            let mut move_done = false;
            while !move_done {
                // 隨機選一個失去地區的財團
                let synd_from_id = GameSession::random_enemy_syndicate_id(&mut self.rng) as usize;
                let from = &blocks_per_synd[synd_from_id];
                if !from.is_empty() {
                    // 隨機選它的一個地區
                    let m_pos = self.rng.uniform_usize(0, from.len() - 1);
                    let blk_id = from[m_pos];
                    if !used_block.contains(&blk_id) {
                        // 找另一個仍擁有地區的財團
                        let synd_to_id = loop {
                            let id = GameSession::random_enemy_syndicate_id(&mut self.rng) as usize;
                            if id != synd_from_id && !blocks_per_synd[id].is_empty() {
                                break id;
                            }
                        };
                        // 轉手
                        self.session.block_mut(blk_id).syndicate_owner = synd_to_id as u8;
                        used_block.push(blk_id);
                        move_done = true;
                    }
                }
            }
        }
    }

    /// 依活動中的財團數隨機決定轉手次數。
    fn get_nb_mvt_for_active_synds(&mut self, nb_active_synds: i32) -> i32 {
        match nb_active_synds {
            7 => self.rng.rand() % 9 + 2, // 2 到 10 次
            6 => self.rng.rand() % 7 + 2, // 2 到 8 次
            5 => self.rng.rand() % 6 + 2, // 2 到 7 次
            4 => self.rng.rand() % 5 + 1, // 1 到 5 次
            3 => self.rng.rand() % 4 + 1, // 1 到 4 次
            2 => self.rng.rand() % 2 + 1, // 1 到 2 次
            _ => 0,
        }
    }

    /// 存檔到 `file_slot`。檔案開不了時回傳 false。
    pub fn save_game_to_file(&self, paths: &FilePaths, file_slot: i32, name: &str) -> bool {
        log::debug!(target: "GameController", "Saving {name} in slot {file_slot}");
        let path = paths.get_full_path_for_save_slot(file_slot);
        log::debug!(target: "GameController", "Saving to file {}", path.display());

        let mut outfile = PortableFile::new();
        if outfile.open_to_overwrite(&path).is_err() || !outfile.good() {
            return false;
        }
        self.write_save(&mut outfile, name);
        outfile.flush().is_ok()
    }

    /// 存檔內容：版本、名稱、玩家資料、武器、改造、幹員、研究。
    pub fn write_save(&self, outfile: &mut PortableFile, name: &str) {
        // 格式版本
        outfile.write8(SAVE_VERSION_MAJOR);
        outfile.write8(SAVE_VERSION_MINOR);
        // 存檔名稱 31 個字元，NUL 補齊
        outfile.write_string(name.as_bytes(), SAVE_NAME_LEN);
        self.session.save_to_file(outfile);
        self.weapon_mgr.save_to_file(outfile);
        self.mods.save_to_file(outfile);
        // C++ 的 TODO：移進 session 的 saveToFile
        self.agents.save_to_file(outfile);
        self.session.research_manager().save_to_file(outfile);
    }

    /// 讀取 `file_slot` 的存檔。檔案開不了或版本高於 1.3 時回傳 false。
    pub fn load_game_from_file(&mut self, ctx: &AppContext, logos: &LogoManager, file_slot: i32) -> bool {
        let path = ctx.paths.get_full_path_for_save_slot(file_slot);
        let mut infile = PortableFile::new();
        if infile.open_to_read(&path).is_err() || !infile.good() {
            return false;
        }
        self.read_save(ctx, logos, &mut infile)
    }

    /// 讀存檔內容。先 `reset` 再依序讀各段落。
    pub fn read_save(&mut self, ctx: &AppContext, logos: &LogoManager, infile: &mut PortableFile) -> bool {
        // C++ 的 FIXME：辨識原版遊戲的存檔
        let v_maj = infile.read8();
        let v_min = infile.read8();
        let v = FormatVersion::new(v_maj, v_min);

        if v.gt(SAVE_VERSION_MAJOR, SAVE_VERSION_MINOR) {
            log::error!(target: "GameController", "Cannot load file, unsupported version {v_maj}.{v_min}");
            return false;
        }

        if v == 0x0100 {
            // 1.0 版用機器位元組序
            infile.set_system_endian();
        }

        self.reset(ctx);

        // 存檔名稱：原版 20 字元；1.0 版 25 字元；1.1 版起 31 字元
        let _slot_name = infile.read_string_n_lossy(if v == 0x0100 { 25 } else { SAVE_NAME_LEN as i32 }, true);

        self.session.load_from_file(infile, &v, logos);
        self.weapon_mgr.load_from_file(infile, &v);
        self.mods.load_from_file(infile, &v);
        self.agents.load_from_file(infile, &v, &self.weapon_mgr, &self.mods, &mut self.counters);
        self.session.research_manager_mut().load_from_file(infile, &v, ctx, &self.weapon_mgr, &mut self.counters);

        true
    }

    fn cheat_funds(&mut self) {
        self.session.set_money(100000000);
    }

    /// 可重玩已完成的任務。
    fn cheat_repeat_or_complete_mission(&mut self) {
        self.session.cheat_replay_mission();
    }

    fn cheat_weapons_and_mods(&mut self) {
        self.weapon_mgr.cheat_enable_all_weapons();
        self.mods.cheat_enable_all_mods();
    }

    fn cheat_equip_all_mods(&mut self) {
        for i in 0..MAX_AGENT {
            if let Some(agent) = self.agents.agent_mut(i) {
                agent.mods.clear_slots();
                for mt in [ModType::Legs, ModType::Arms, ModType::Eyes, ModType::Brain, ModType::Chest, ModType::Heart] {
                    agent.mods.add_mod(self.mods.get_mod(mt, ModVersion::V3));
                }
            }
        }
    }

    /// 全部任務可玩。
    fn cheat_any_mission(&mut self) {
        self.session.cheat_enable_all_mission();
    }

    /// C++ 未實作（TODO）。
    fn cheat_resurrect_agents(&mut self) {}

    /// C++ 未實作（TODO）。
    fn cheat_own_all_countries(&mut self) {}

    fn cheat_accelerate_time(&mut self) {
        self.session.cheat_accelerate_time();
    }

    fn cheat_female_recruits(&mut self) {
        self.agents.reset(true, &self.weapon_mgr, &mut self.counters);
        for i in 0..SQUAD_MAX_SLOT {
            let id = self.agents.agent(i).map(|a| a.get_id());
            self.agents.set_squad_member(i, id);
        }
    }

    /// 每位幹員清空武器後依序加入的武器（C++ 非 `_DEBUG` 建置的清單）。
    fn equip_all_agents(&mut self, list: &[WeaponType]) {
        for i in 0..MAX_AGENT {
            if self.agents.agent(i).is_none() {
                continue;
            }
            if let Some(agent) = self.agents.agent_mut(i) {
                agent.destroy_all_weapons();
            }
            for &wt in list {
                let Some(class) = self.weapon_mgr.get_weapon(wt) else {
                    continue;
                };
                let w = WeaponInstance::create_instance(class, -1, &mut self.counters);
                if let Some(agent) = self.agents.agent_mut(i) {
                    agent.weapons.add_weapon(w);
                }
            }
        }
    }

    fn cheat_equip_fancy_weapons(&mut self) {
        self.equip_all_agents(&[
            WeaponType::Minigun,
            WeaponType::Minigun,
            WeaponType::Persuadatron,
            WeaponType::TimeBomb,
            WeaponType::EnergyShield,
            WeaponType::EnergyShield,
            WeaponType::Laser,
            WeaponType::Laser,
        ]);
    }

    fn cheat_equip_miniguns(&mut self) {
        self.equip_all_agents(&[WeaponType::Minigun, WeaponType::MediKit]);
    }
}

/// C 的 `atoi`：略過前導空白，讀可選正負號與十進位數字，其餘忽略；沒有數字為 0。
pub(crate) fn atoi(s: &str) -> i32 {
    let t = s.trim_start();
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let mut v: i32 = 0;
    for b in t.bytes() {
        if !b.is_ascii_digit() {
            break;
        }
        v = v.wrapping_mul(10).wrapping_add(i32::from(b - b'0'));
    }
    if neg { v.wrapping_neg() } else { v }
}
