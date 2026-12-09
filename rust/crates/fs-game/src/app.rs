// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/app.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/app.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 遊戲的應用程式：C++ `App` 繼承 `BaseApp`，Rust 版以 [`GameState`] 實作 [`AppHooks`]，
//! 交給 [`BaseApp<GameState>`] 執行（ADR 0005）。
//!
//! [`GameState`] 擁有 C++ 中散在各全域物件的狀態：`g_gameCtrl`（[`GameController`]，含 `g_Session`
//! 與 kernel 的各 Manager）、`g_AnimationMgr`、`g_SoundMgr`、`g_MusicMgr` 與平台音訊的混音器。
//!
//! 音訊：C++ 在 `System::initialize` 呼叫 `audio_->init()`，失敗時只記一筆日誌。Rust 版由平台層開啟
//! 音訊裝置後呼叫 [`AppHooks::on_audio_device`]，裝置開啟成功才初始化混音器；沒有裝置時
//! `SoundManager` 與 `MusicManager` 看到混音器未初始化，不出聲。

use std::sync::Arc;

use fs_engine::app_context::AppContext;
use fs_engine::base_app::{AppHooks, BaseApp, CliExtension, CliOptionSpec};
use fs_engine::common::InitializationFailed;
use fs_engine::gfx::animation_loader::{AnimationLoader, OriginalFilesAnimationLoader};
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::menus::audio::{MusicSongId, music_song_from_id};
use fs_engine::menus::{MenuAudio, MenuResources};
use fs_engine::sound::SharedAudio;
use fs_engine::sound::{Audio, AudioRef, EChannel, EFormat, EFrequency, MixerAudio, MusicManager, SoundManager};
use fs_utils::io::file::FilePaths;
use fs_utils::misc::rng::GameRng;

use crate::core::game_controller::GameController;
use crate::core::game_session::NB_MISSION;
use crate::menus::game_menu_factory::GameMenuFactory;
use crate::menus::game_menu_id::{MENU_ID_BRIEF, MENU_ID_FLI_INTRO, MENU_ID_FLI_TITLE};

/// 遊戲的命令列選項，對應 C++ `GameCliParam`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCliParam {
    /// 開發用：直接進入第幾個地區的任務簡報（`-m`，1 到 50）。值是 `g_Session` 地區表中的 `mis_id`。
    start_mission: i32,
    /// 以冒號分隔的作弊碼（`-c`），例如 `"DO IT AGAIN:NUK THEM"`。
    cheat_codes: String,
}

impl Default for GameCliParam {
    fn default() -> Self {
        GameCliParam { start_mission: -1, cheat_codes: String::new() }
    }
}

impl GameCliParam {
    pub fn new() -> GameCliParam {
        GameCliParam::default()
    }

    pub fn starting_mission(&self) -> i32 {
        self.start_mission
    }

    pub fn cheat_codes(&self) -> &str {
        &self.cheat_codes
    }

    /// 有沒有指定作弊碼。
    pub fn has_cheat_codes(&self) -> bool {
        !self.cheat_codes.is_empty()
    }
}

impl CliExtension for GameCliParam {
    fn options(&self) -> Vec<CliOptionSpec> {
        vec![
            CliOptionSpec {
                short: Some('m'),
                long: "mission",
                value_name: Some("<id>"),
                help: "Jump directly to the specified mission.",
            },
            CliOptionSpec {
                short: Some('c'),
                long: "cheat",
                value_name: Some("<codes>"),
                help: "Set the list of cheatcodes separated by colon.",
            },
        ]
    }

    fn set_option(&mut self, long: &str, value: Option<&str>) -> Result<(), String> {
        match long {
            "mission" => {
                let v = value.unwrap_or("");
                // CLI11 的 CLI::Range(1, 50)
                match v.trim().parse::<i32>() {
                    Ok(n) if (1..=50).contains(&n) => {
                        self.start_mission = n;
                        Ok(())
                    }
                    Ok(_) => Err(format!("--mission: Value {v} not in range [1 - 50]")),
                    Err(_) => Err(format!("--mission: Value {v} could not be converted")),
                }
            }
            "cheat" => {
                self.cheat_codes = value.unwrap_or("").to_string();
                Ok(())
            }
            _ => Err(format!("The following argument was not expected: --{long}")),
        }
    }
}

/// game 層狀態，對應 C++ `App` 的成員與 game 層用到的全域物件。
pub struct GameState {
    /// 遊戲邏輯，對應 `g_gameCtrl`。
    pub ctrl: GameController,
    /// 遊戲動畫，對應 `g_AnimationMgr`。
    pub anim: AnimationManager,
    /// 音效，對應 `g_SoundMgr`。
    pub sound: SoundManager,
    /// 音樂，對應 `g_MusicMgr`。
    pub music: MusicManager,
    /// 平台層的混音來源，對應 `system_->getAudio()`。
    mixer: Arc<MixerAudio>,
    /// 播放音樂時讀原版檔用。在 [`AppHooks::initialize_engine`] 從設定複製。
    paths: FilePaths,
    /// 命令列選項。
    pub cli: GameCliParam,
}

impl GameState {
    /// 以時間為亂數種子建立，對應 C++ `srand(time(NULL))`。
    pub fn new() -> GameState {
        GameState::with_rng(GameRng::new())
    }

    /// 指定亂數產生器（測試與決定性試玩）。
    pub fn with_rng(rng: GameRng) -> GameState {
        GameState {
            ctrl: GameController::new(rng),
            anim: AnimationManager::new(),
            sound: SoundManager::new(),
            music: MusicManager::new(),
            mixer: Arc::new(MixerAudio::new()),
            paths: FilePaths::default(),
            cli: GameCliParam::new(),
        }
    }

    /// 音訊介面，對應 `system_->getAudio()`。
    pub fn audio_ref(&self) -> AudioRef {
        self.mixer.clone()
    }

    /// 混音器是否已初始化（有音訊裝置）。
    pub fn is_audio_initialized(&self) -> bool {
        self.mixer.is_initialized()
    }
}

impl Default for GameState {
    fn default() -> Self {
        GameState::new()
    }
}

/// 建立遊戲的 App，對應 C++ `App::App()`。
pub fn new_app(game: GameState) -> BaseApp<GameState> {
    BaseApp::new(Box::new(GameMenuFactory::new()), game)
}

impl MenuAudio for GameState {
    fn play_sample(&mut self, sample: usize, channel: i32) {
        self.sound.play(sample, channel, 0);
    }

    fn play_intro_sample(&mut self, sample: usize, channel: i32) {
        self.sound.play_intro(sample, channel, 0);
    }

    fn stop_samples(&mut self) {
        self.sound.stop(-1);
    }

    fn toggle_sound(&mut self) {
        self.sound.toggle_sound();
    }

    fn increase_sound_volume(&mut self) {
        self.sound.increase_volume(10);
    }

    fn decrease_sound_volume(&mut self) {
        self.sound.decrease_volume(10);
    }

    fn sound_volume(&self) -> i32 {
        self.sound.volume()
    }

    fn play_song(&mut self, song: MusicSongId) {
        self.music.play_song(&self.paths, music_song_from_id(song), false);
    }

    fn stop_song(&mut self) {
        self.music.stop_current_song();
    }

    fn toggle_music(&mut self) {
        self.music.toggle_music();
    }

    fn increase_music_volume(&mut self) {
        self.music.increase_volume(10);
    }

    fn decrease_music_volume(&mut self) {
        self.music.decrease_volume(10);
    }
}

impl AppHooks for GameState {
    fn cli_extension(&mut self) -> Option<&mut dyn CliExtension> {
        Some(&mut self.cli)
    }

    /// 對應 `BaseApp::initialize` 中載入動畫、檢查、初始化音效與音樂四步。
    fn initialize_engine(
        &mut self,
        app: &mut AppContext,
        disable_sound: bool,
        load_intro: bool,
    ) -> Result<(), InitializationFailed> {
        self.paths = app.paths.clone();
        OriginalFilesAnimationLoader.load_animations(&app.paths, &mut self.anim)?;
        self.anim.check_load_is_ok(&app.paths)?;
        let audio = self.audio_ref();
        self.sound.initialize(app, audio.clone(), disable_sound, load_intro);
        self.music.initialize(disable_sound, audio);
        Ok(())
    }

    /// 對應 `App::doInitialize`。
    fn do_initialize(&mut self, app: &mut AppContext, _res: &mut MenuResources) -> bool {
        if !self.ctrl.initialize(app) {
            return false;
        }
        // 作弊碼
        if self.cli.has_cheat_codes() {
            let codes = self.cli.cheat_codes().to_string();
            // strtok 略過空的片段
            for token in codes.split(':').filter(|t| !t.is_empty()) {
                log::info!(target: "Main", "Cheat code activated : {token}");
                self.ctrl.set_cheat_code(token);
            }
        }
        true
    }

    /// 對應 `App::getStartMenuId`。
    fn start_menu_id(&mut self, app: &mut AppContext) -> i32 {
        let start = self.cli.starting_mission();
        if start == -1 {
            if app.is_play_intro() {
                // 下次不再播片頭
                app.update_intro_flag();
                MENU_ID_FLI_INTRO
            } else {
                // 進主選單前播標題
                MENU_ID_FLI_TITLE
            }
        } else {
            // 除錯用：直接進入指定任務的簡報。先找出任務所在的地區
            let session = self.ctrl.session_mut();
            if let Some(i) = (0..NB_MISSION).find(|&i| session.block(i).mis_id == start) {
                session.set_selected_block_id(i as u8);
            }
            MENU_ID_BRIEF
        }
    }

    /// 對應 `App::doDestroy`。
    fn do_destroy(&mut self) {
        self.ctrl.destroy();
    }

    fn audio(&mut self) -> Option<SharedAudio> {
        Some(self.mixer.shared())
    }

    /// 對應 `SystemSDL::initialize` 的 `audio_->init()`。
    fn on_audio_device(&mut self, opened: bool) {
        let ok = opened && self.mixer.init(EFrequency::Default, EFormat::Default, EChannel::Default, 1024);
        if !ok {
            log::info!(target: "SystemSDL", "Couldn't initialize Sound System : no sound will be played.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_options() {
        let mut p = GameCliParam::new();
        assert_eq!(p.starting_mission(), -1);
        assert!(p.set_option("mission", Some("51")).is_err());
        assert!(p.set_option("mission", Some("x")).is_err());
        p.set_option("mission", Some("12")).unwrap();
        assert_eq!(p.starting_mission(), 12);
        assert!(!p.has_cheat_codes());
        p.set_option("cheat", Some("DO IT AGAIN:NUK THEM")).unwrap();
        assert!(p.has_cheat_codes());
        assert!(p.set_option("other", None).is_err());
    }

    #[test]
    fn no_audio_device_keeps_mixer_uninitialized() {
        let mut g = GameState::with_rng(GameRng::with_seed(1));
        g.on_audio_device(false);
        assert!(!g.is_audio_initialized());
        g.on_audio_device(true);
        assert!(g.is_audio_initialized());
    }

    #[test]
    fn start_menu_with_mission_selects_block() {
        let mut g = GameState::with_rng(GameRng::with_seed(1));
        let mut app = AppContext::new();
        g.cli.set_option("mission", Some("5")).unwrap();
        assert_eq!(g.start_menu_id(&mut app), MENU_ID_BRIEF);
        let sel = g.ctrl.session().selected_block();
        assert_eq!(sel.mis_id, 5);
    }
}
