// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/core/gamecontroller.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/core/gamecontroller.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 遊戲控制器：持有 kernel 的 Manager 與玩家資料，處理時間流逝、作弊碼、存讀檔、任務的載入與結算。
//!
//! C++ 的單例 `g_gameCtrl`、`g_Session`、`g_missionCtrl` 與各 Manager 改成本結構的欄位，由 game 層狀態持有，
//! 選單經 `ctx.game.ctrl` 取得。kernel 發出的事件（研究完成）推進 [`GameController::events`]，
//! 呼叫端在 kernel 呼叫返回後取出派送（ADR 0004）。
//!
//! ## 任務的亂數
//!
//! C++ 的 `rand()` 是全域的，遊戲層（地區收稅、敵對財團、新幹員的名字）與任務模擬共用同一串；`mission.cpp` 另有
//! 一個 `thread_local std::mt19937`，與 `GameSession::rng_` 分開。Rust 版的任務自己持有 [`GameRng`]，所以：
//!
//! - 載入任務時把 [`GameController::rng`] 移進任務，其中的 mt19937 換成 [`GameController`] 保存的任務專用產生器。
//! - 任務結算（[`GameController::handle_mission_end`]）或刪除任務時移回來，`rand()` 從任務用到的地方接著往下。
//!
//! 任務專用的 mt19937 以建構時的種子衍生（C++ 用 `std::random_device`），固定種子時結果可重現。
//!
//! ## 聰明 AI
//!
//! `AppContext::is_smart_ai` 經 [`LoadEnv::ctx`] 交給 kernel：`MissionManager::create_mission` 呼叫
//! `Mission::set_smart_ai(ctx.is_smart_ai())`。遊戲層只在 [`GameController::load_selected_mission`] 這一處建立 `LoadEnv`。

use fs_engine::app_context::AppContext;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::logo_manager::LogoManager;
use fs_engine::gfx::tile_manager::TileManager;
use fs_kernel::events::EventQueue;
use fs_kernel::mgr::agent_manager::{AgentManager, MAX_AGENT, SQUAD_MAX_SLOT};
use fs_kernel::mgr::mission_manager::{LoadEnv, MissionManager};
use fs_kernel::mgr::mod_manager::ModManager;
use fs_kernel::mgr::weapon_manager::WeaponManager;
use fs_kernel::model::game_mod::{ModType, ModVersion};
use fs_kernel::model::id_counters::IdCounters;
use fs_kernel::model::ids::PedId;
use fs_kernel::model::map_object::ShootableMapObject;
use fs_kernel::model::mission::{Mission, SimEnv};
use fs_kernel::model::mission_briefing::MissionBriefing;
use fs_kernel::model::ped::OG_DM_AGENT;
use fs_kernel::model::squad::Squad;
use fs_kernel::model::weapon::{WeaponInstance, WeaponType};
use fs_utils::io::file::FilePaths;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::rng::{GameRng, Mt19937};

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
    /// 任務用的 tile；`initialize` 載入。載入任務時換成任務的調色盤。
    tile_mgr: TileManager,
    session: GameSession,
    /// 任務與簡報的載入，對應 `missionMgr_`（也就是 `g_missionCtrl`）。
    mission_mgr: MissionManager,
    /// kernel 物件的 id 計數器（C++ 的靜態計數器）。
    pub counters: IdCounters,
    /// `rand()` 與 `GameSession::rng_`。任務進行中移在任務裡（見模組說明）。
    pub rng: GameRng,
    /// `mission.cpp` 的 `thread_local std::mt19937`。任務進行中與任務的 mt19937 對調。
    mission_mt: Mt19937,
    /// [`GameController::rng`] 是否在任務裡。
    rng_in_mission: bool,
    /// kernel 發出、尚未派送的事件。
    pub events: EventQueue,
}

impl GameController {
    /// 對應建構子。Manager 都是空的，要呼叫 [`GameController::initialize`]。
    pub fn new(rng: GameRng) -> GameController {
        // 任務專用 mt19937 的種子取自 rng 的複本，不消耗 rng 本身
        let mission_seed = rng.clone().mt19937();
        GameController {
            agents: AgentManager::new(),
            weapon_mgr: WeaponManager::new(),
            // C++ 的 ModManager 在 reset 時才讀語言檔；Rust 版在建構時讀，所以 initialize 再建一次
            mods: ModManager::new(&AppContext::new()),
            tile_mgr: TileManager::new(),
            session: GameSession::new(),
            mission_mgr: MissionManager::new(),
            counters: IdCounters::default(),
            rng,
            mission_mt: Mt19937::new(mission_seed),
            rng_in_mission: false,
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

    /// 重設成新遊戲：刪除任務，預設改造、武器、幹員、玩家資料與研究。
    pub fn reset(&mut self, ctx: &AppContext) -> bool {
        self.destroy_mission();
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
    pub fn agents_weapons_counters(
        &mut self,
    ) -> (&mut AgentManager, &WeaponManager, &mut IdCounters, &mut GameSession) {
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

    /// 對應 `loadBriefing(n)`：讀第 `n` 關的簡報與小地圖。讀不到時為 `None`。
    pub fn load_briefing(&mut self, ctx: &AppContext, n: i32) -> Option<MissionBriefing> {
        self.mission_mgr.load_briefing(n, &self.tile_mgr, ctx)
    }

    /// 依地圖上選取的地區載入任務。對應 `loadSelectedMission`。
    ///
    /// 呼叫 `MissionManager::load_mission`（含地表與任務調色盤）。成功時 [`GameController::rng`] 移進任務。
    pub fn load_selected_mission(&mut self, ctx: &AppContext, anim_mgr: &AnimationManager) -> bool {
        let block = self.session.selected_block();
        let (mis_id, palette_id) = (block.mis_id, i32::from(block.palette_id));
        // 載入失敗時任務連同亂數一起被丟掉，所以先留一份
        let backup = self.rng.clone();
        let rng = self.take_rng_for_mission();
        let mut env = LoadEnv {
            ctx,
            anim_mgr,
            weapon_mgr: &self.weapon_mgr,
            mod_mgr: &self.mods,
            agent_mgr: &mut self.agents,
            counters: &mut self.counters,
        };
        let loaded = self.mission_mgr.load_mission(mis_id, palette_id, &mut self.tile_mgr, rng, &mut env).is_some();
        if !loaded {
            self.give_back_rng(backup);
        }
        loaded
    }

    /// 以 `create_mission` 建立選取地區的任務並換成任務調色盤，不建立地表（`set_surfaces` 由 kernel-sim 第二段移植）。
    /// C++ 沒有對應函式；測試戰場畫面用。
    #[cfg(test)]
    pub(crate) fn create_selected_mission_without_surfaces(
        &mut self,
        ctx: &AppContext,
        anim_mgr: &AnimationManager,
    ) -> bool {
        let block = self.session.selected_block();
        let (mis_id, palette_id) = (block.mis_id, i32::from(block.palette_id));
        let Some(level_data) = MissionManager::load_level_data(mis_id, ctx) else {
            return false;
        };
        let backup = self.rng.clone();
        let rng = self.take_rng_for_mission();
        let mut env = LoadEnv {
            ctx,
            anim_mgr,
            weapon_mgr: &self.weapon_mgr,
            mod_mgr: &self.mods,
            agent_mgr: &mut self.agents,
            counters: &mut self.counters,
        };
        let m = self.mission_mgr.create_mission(&level_data, &self.tile_mgr, rng, &mut env);
        let ok = m.is_some() && self.mission_mgr.map_manager().load_palette(palette_id, &mut self.tile_mgr, &ctx.paths);
        if ok {
            self.mission_mgr.set_mission(m);
        } else {
            self.give_back_rng(backup);
        }
        ok
    }

    /// 取出要交給任務的亂數：`rand()` 的狀態照舊，mt19937 換成任務專用的產生器。
    fn take_rng_for_mission(&mut self) -> GameRng {
        let mut r = std::mem::replace(&mut self.rng, GameRng::with_seed(0));
        // r 帶走任務專用的 mt19937，GameSession::rng_ 暫存在 mission_mt
        std::mem::swap(r.mt(), &mut self.mission_mt);
        self.rng_in_mission = true;
        r
    }

    /// 把任務用過的亂數移回來，對調回 mt19937。
    fn give_back_rng(&mut self, mut r: GameRng) {
        if !self.rng_in_mission {
            return;
        }
        std::mem::swap(r.mt(), &mut self.mission_mt);
        self.rng = r;
        self.rng_in_mission = false;
    }

    /// 任務還持有亂數時移回來。任務之後不再推進（結算或刪除前呼叫）。
    fn reclaim_rng_from_mission(&mut self) {
        if !self.rng_in_mission {
            return;
        }
        if let Some(m) = self.mission_mgr.mission_mut() {
            let r = std::mem::replace(&mut m.rng, GameRng::with_seed(0));
            self.give_back_rng(r);
        } else {
            // 任務已經不在（不應發生）：維持目前的亂數
            self.rng_in_mission = false;
        }
    }

    /// 目前的任務，對應 `g_missionCtrl.mission()`。
    pub fn mission(&self) -> Option<&Mission> {
        self.mission_mgr.mission()
    }

    pub fn mission_mut(&mut self) -> Option<&mut Mission> {
        self.mission_mgr.mission_mut()
    }

    /// 同時取得任務（可變）、武器與 id 計數器，供戰場選單推進任務。
    pub fn mission_weapons_counters(&mut self) -> (Option<&mut Mission>, &WeaponManager, &mut IdCounters) {
        (self.mission_mgr.mission_mut(), &self.weapon_mgr, &mut self.counters)
    }

    pub fn mission_manager(&self) -> &MissionManager {
        &self.mission_mgr
    }

    pub fn mission_manager_mut(&mut self) -> &mut MissionManager {
        &mut self.mission_mgr
    }

    /// 刪除目前的任務，對應 `g_missionCtrl.destroyMission()`。亂數若還在任務裡先移回來。
    pub fn destroy_mission(&mut self) {
        self.reclaim_rng_from_mission();
        self.mission_mgr.destroy_mission();
    }

    /// 任務結束後的結算，對應 `handle_mission_end(p_mission)`：以任務耗時更新時間，把隊員同步回冷凍艙，
    /// 任務成功時地區歸玩家、開放後續地區並模擬敵對財團的行動。沒有任務時不做事。
    ///
    /// 研究因時間推進而完成時，`ResearchEnded` 推進 [`GameController::events`]。
    pub fn handle_mission_end(&mut self, ctx: &AppContext, anim_mgr: &AnimationManager) {
        let Some(m) = self.mission_mgr.mission() else {
            return;
        };
        let elapsed = m.stats().mission_duration();
        // 之後的 rand() 接在任務用到的地方之後
        self.reclaim_rng_from_mission();
        self.update_time(ctx, elapsed);

        // 把任務中的隊員同步回冷凍艙
        self.transfer_agent_to_cryo_chamber(anim_mgr);

        let completed = self.mission_mgr.mission().is_some_and(Mission::completed);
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

    /// 把任務中的隊員同步回冷凍艙，對應 `transferAgentToCryoChamber(pMission)`：
    /// 陣亡的幹員從冷凍艙刪除，活著的只同步武器；任務成功且有俘虜時，每個敵方幹員都建立一名新幹員並帶走武器與改造。
    ///
    /// C++ 原樣：新幹員取自小隊之後所有 `objGroupDef` 為敵方幹員的行人，不檢查是否被說服或已死亡。
    pub fn transfer_agent_to_cryo_chamber(&mut self, anim_mgr: &AnimationManager) {
        let Some(m) = self.mission_mgr.mission_mut() else {
            return;
        };
        let mut env = SimEnv { anim_mgr, counters: &mut self.counters };

        // 小隊
        for i in Squad::SLOT1..Squad::MAX_SLOT {
            let Some(pid) = m.get_squad().member(i) else {
                continue;
            };
            if m.ped(pid).shootable().is_dead() {
                // 幹員陣亡：從冷凍艙刪除
                self.agents.destroy_agent_slot(i);
            } else if let Some(agent) = self.agents.squad_member_mut(i) {
                // 只同步武器
                m.ped_transfer_weapons(pid, &mut agent.weapons, &mut env);
            }
        }

        // 只有任務成功時才加入說服來的幹員
        if m.stats().nb_agent_captured() > 0 && m.completed() {
            for i in m.get_squad().size()..m.num_peds() {
                let pid = PedId(i as u16);
                if m.ped(pid).obj_group_def() == OG_DM_AGENT
                    && let Some(agent) = self.agents.create_agent(false, &mut self.rng, env.counters)
                {
                    m.ped_transfer_weapons(pid, &mut agent.weapons, &mut env);
                    m.ped(pid).mods.transfer_mods(&mut agent.mods);
                }
            }
        }
    }

    /// 任務中撿到尚未取得的武器時加速對應的研究，對應 `g_Session.researchManager().handleWeaponDiscovered(pWeapon)`。
    /// 第一次送出這種武器時回傳 true。研究因此完成時 `ResearchEnded` 推進 [`GameController::events`]。
    pub fn handle_weapon_discovered(&mut self, ctx: &AppContext, weapon_type: WeaponType) -> bool {
        self.session.research_manager_mut().handle_weapon_discovered(
            weapon_type,
            ctx,
            &mut self.weapon_mgr,
            &mut self.mods,
            &mut self.counters,
            &mut self.events,
        )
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
        self.save_game_to_path(&paths.get_full_path_for_save_slot(file_slot), name)
    }

    /// 存檔到指定路徑，內容同 [`Self::save_game_to_file`]。Android 的自動存檔用（C++ 版沒有）。
    pub fn save_game_to_path(&self, path: &std::path::Path, name: &str) -> bool {
        log::debug!(target: "GameController", "Saving to file {}", path.display());

        let mut outfile = PortableFile::new();
        if outfile.open_to_overwrite(path).is_err() || !outfile.good() {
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
        self.load_game_from_path(ctx, logos, &ctx.paths.get_full_path_for_save_slot(file_slot))
    }

    /// 讀取指定路徑的存檔，規則同 [`Self::load_game_from_file`]。Android 的自動存檔用（C++ 版沒有）。
    pub fn load_game_from_path(&mut self, ctx: &AppContext, logos: &LogoManager, path: &std::path::Path) -> bool {
        let mut infile = PortableFile::new();
        if infile.open_to_read(path).is_err() || !infile.good() {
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
                for mt in [ModType::Legs, ModType::Arms, ModType::Eyes, ModType::Brain, ModType::Chest, ModType::Heart]
                {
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
