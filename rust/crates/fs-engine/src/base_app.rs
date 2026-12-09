// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/base_app.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/base_app.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 應用程式骨架：命令列參數、設定讀取、選單初始化與主迴圈。
//!
//! C++ `BaseApp` 是抽象基底類別，game 層的 `App` 繼承它並實作 `doInitialize`、`getStartMenuId` 等。
//! Rust 版的 [`BaseApp<G>`] 是一般結構，game 層狀態 `G` 實作 [`AppHooks`] 提供這些鉤子；
//! `BaseApp<G>` 實作 [`Application`]，交給 `fs_platform::run` 執行。
//!
//! # 執行流程
//!
//! C++ 的 `BaseApp::run(argc, argv)` 一次做完所有步驟。Rust 版要在開視窗前決定顯示設定檔
//! （`set_display_profile` 只能設一次，視窗大小依它而定），所以拆成主程式依序呼叫的幾步：
//!
//! ```text
//! let mut app = BaseApp::new(Box::new(MyFactory), my_game);
//! match app.parse_command_line(std::env::args()) {       // CliParam::parseCommandLine
//!     CliOutcome::Help => return,                         // C++ 回傳 0
//!     CliOutcome::Error => std::process::exit(1),
//!     CliOutcome::Run => {}
//! }
//! app.initialize_log();                                   // Log::initialize(mask, "game.log")
//! app.read_configuration(system_language)?;               // initialize() 的設定與原版檔檢查
//! set_display_profile(app.context.display_profile());
//! fs_platform::run(app, cfg)                              // init() 其餘步驟與主迴圈
//! ```
//!
//! `Application::init` 做 C++ `initialize` 其餘的步驟（選單資源、動畫與音效交給 [`AppHooks::initialize_engine`]、
//! `doInitialize`），再做 C++ `run()` 開頭的 `gotoMenu(getStartMenuId())`。每幀的
//! `updtSinceMouseDown`、事件分派、`clearScreen`、`handleTick`、`renderMenu` 分別在
//! `on_mouse_down_timer`、`on_event`、`on_frame` 執行，順序與 C++ 迴圈相同。
//!
//! C++ 以 `EventManager::listen<QuitEvent>` 註冊 `onQuitHandler`；Rust 版在每幀 `handle_tick` 與繪製之後
//! 檢查 [`Navigation::take_quit_request`](crate::menus::Navigation::take_quit_request)（ADR 0004）。
//! `fs_platform::run` 取得 App 的所有權，結束時不會回到主程式，所以 `destroy` 在 `Drop` 執行
//! （C++ 主程式在 `run` 之後呼叫 `destroy`）。

use std::io;

use fs_utils::io::file::FilePaths;

use crate::app::Application;
use crate::app_context::AppContext;
use crate::common::{Color, InitializationFailed, Lang, SCREEN_WIDTH, screen_height};
use crate::gfx::canvas::Canvas;
use crate::menus::{MenuAudio, MenuFactory, MenuHost, MenuManager, MenuResources};
use crate::sound::SharedAudio;
use crate::system::{Event, System};

/// 命令列選項的說明，供 [`CliExtension`] 宣告額外的選項。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliOptionSpec {
    /// 短選項字母，例如 `'m'` 對應 `-m`。
    pub short: Option<char>,
    /// 長選項名稱，例如 `"mission"` 對應 `--mission`。
    pub long: &'static str,
    /// 有值的選項在說明中顯示的值名稱，例如 `"<path>"`；`None` 表示旗標。
    pub value_name: Option<&'static str>,
    /// 說明文字。
    pub help: &'static str,
}

/// 子類別加入的命令列選項，對應 C++ `CliParam::addOptions`。
pub trait CliExtension {
    /// 額外的選項。
    fn options(&self) -> Vec<CliOptionSpec> {
        Vec::new()
    }

    /// 收到選項 `long`（旗標時 `value` 為 `None`）。值無效時回傳錯誤訊息。
    fn set_option(&mut self, long: &str, _value: Option<&str>) -> Result<(), String> {
        Err(format!("The following argument was not expected: --{long}"))
    }
}

/// 沒有額外選項。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoCliExtension;

impl CliExtension for NoCliExtension {}

/// 解析命令列的結果，對應 `parseCommandLine` 的回傳值。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliOutcome {
    /// 參數正確，繼續執行（C++ 回傳 0）。
    Run,
    /// 顯示了說明（C++ 回傳 -1，主程式以 0 結束）。
    Help,
    /// 參數有誤（C++ 回傳 1）。
    Error,
}

impl CliOutcome {
    /// C++ `parseCommandLine` 的回傳值。
    pub fn code(self) -> i32 {
        match self {
            CliOutcome::Run => 0,
            CliOutcome::Help => -1,
            CliOutcome::Error => 1,
        }
    }
}

/// 引擎層的命令列參數，對應 C++ `CliParam`。C++ 以 CLI11 解析，Rust 版自己解析同樣的寫法：
/// `-i path`、`-ipath`、`--ini path`、`--ini=path`，以及 `-h`、`--help`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliParam {
    /// 關閉音效（`-n`）。
    disable_sound: bool,
    /// 日誌遮罩，預設全開（`-l`，只有除錯版有）。
    log_mask: String,
    /// `freesynd.ini` 所在的資料夾（`-i`）。
    ini_path: String,
    /// `user.conf` 所在的資料夾（`-u`）。
    user_conf_path: String,
}

impl Default for CliParam {
    fn default() -> Self {
        CliParam::new()
    }
}

/// 解析過程的錯誤。
enum CliError {
    Help,
    Msg(String),
}

impl CliParam {
    pub fn new() -> CliParam {
        CliParam {
            disable_sound: false,
            log_mask: "ALL".to_string(),
            ini_path: String::new(),
            user_conf_path: String::new(),
        }
    }

    /// 對應 `isSoundDisabled`。
    pub fn is_sound_disabled(&self) -> bool {
        self.disable_sound
    }

    /// 對應 `getLogMask`。
    pub fn log_mask(&self) -> &str {
        &self.log_mask
    }

    /// 對應 `getIniPath`。
    pub fn ini_path(&self) -> &str {
        &self.ini_path
    }

    /// 對應 `getUserConfDir`。
    pub fn user_conf_dir(&self) -> &str {
        &self.user_conf_path
    }

    fn user_desc() -> &'static str {
        if cfg!(windows) {
            "Specify the directory where to find the user.conf file. (default: freesynd.ini in the same folder as freesynd.exe)"
        } else if cfg!(target_os = "macos") {
            "Specify the directory where to find the user.conf file. (default: $HOME/Library/Application Support/FreeSynd/freesynd.ini)"
        } else {
            "Specify the directory where to find the user.conf file. (default: $HOME/.freesynd/freesynd.ini)"
        }
    }

    /// 引擎層的選項（不含 `-h`）。
    fn base_options() -> Vec<CliOptionSpec> {
        let mut v = vec![
            CliOptionSpec { short: Some('n'), long: "nosound", value_name: None, help: "Disable sound" },
            CliOptionSpec {
                short: Some('i'),
                long: "ini",
                value_name: Some("<path>"),
                help: "Specify the directory where to find the freesynd.ini config file.",
            },
            CliOptionSpec { short: Some('u'), long: "user", value_name: Some("<path>"), help: Self::user_desc() },
        ];
        if cfg!(debug_assertions) {
            v.push(CliOptionSpec {
                short: Some('l'),
                long: "log",
                value_name: Some("<flag>"),
                help: "Apply the specified log flags separated by colon.",
            });
        }
        v
    }

    /// 說明文字。
    pub fn help_text(program: &str, ext: &dyn CliExtension) -> String {
        let mut all = vec![CliOptionSpec {
            short: Some('h'),
            long: "help",
            value_name: None,
            help: "Print this help message and exit",
        }];
        all.extend(Self::base_options());
        all.extend(ext.options());
        let mut out = format!("Usage: {program} [OPTIONS]\n\nOptions:\n");
        let cols: Vec<String> = all
            .iter()
            .map(|o| {
                let mut s = String::new();
                if let Some(c) = o.short {
                    s.push_str(&format!("-{c},"));
                }
                s.push_str(&format!("--{}", o.long));
                if let Some(v) = o.value_name {
                    s.push(' ');
                    s.push_str(v);
                }
                s
            })
            .collect();
        let width = cols.iter().map(|c| c.len()).max().unwrap_or(0) + 2;
        for (c, o) in cols.iter().zip(&all) {
            out.push_str(&format!("  {c:<width$}{}\n", o.help));
        }
        out
    }

    /// 解析命令列，對應 `parseCommandLine`。`args` 的第一個元素是程式名稱。
    /// 說明輸出到標準輸出，錯誤輸出到標準錯誤（與 CLI11 的 `app.exit(e)` 相同）。
    pub fn parse_command_line<I: IntoIterator<Item = String>>(
        &mut self,
        args: I,
        ext: &mut dyn CliExtension,
    ) -> CliOutcome {
        let mut it = args.into_iter();
        let program = it.next().unwrap_or_else(|| "freesynd".to_string());
        let rest: Vec<String> = it.collect();
        match self.parse_args(&rest, ext) {
            Ok(()) => CliOutcome::Run,
            Err(CliError::Help) => {
                print!("{}", Self::help_text(&program, ext));
                CliOutcome::Help
            }
            Err(CliError::Msg(m)) => {
                eprintln!("{m}\nRun with --help for more information.");
                CliOutcome::Error
            }
        }
    }

    fn parse_args(&mut self, args: &[String], ext: &mut dyn CliExtension) -> Result<(), CliError> {
        let base = Self::base_options();
        let extra = ext.options();
        let mut i = 0;
        while i < args.len() {
            let arg = &args[i];
            i += 1;
            if arg == "-h" || arg == "--help" {
                return Err(CliError::Help);
            }
            if let Some(body) = arg.strip_prefix("--") {
                if body.is_empty() {
                    return Err(CliError::Msg(format!(
                        "The following arguments were not expected: {}",
                        args[i..].join(" ")
                    )));
                }
                let (name, inline) = match body.split_once('=') {
                    Some((n, v)) => (n, Some(v.to_string())),
                    None => (body, None),
                };
                let spec = base
                    .iter()
                    .chain(extra.iter())
                    .find(|o| o.long == name)
                    .copied()
                    .ok_or_else(|| CliError::Msg(format!("The following argument was not expected: {arg}")))?;
                let value = if spec.value_name.is_some() {
                    match inline {
                        Some(v) => Some(v),
                        None => {
                            let v = args.get(i).cloned().ok_or_else(|| {
                                CliError::Msg(format!(
                                    "--{name}: 1 required {} missing",
                                    spec.value_name.unwrap_or("value")
                                ))
                            })?;
                            i += 1;
                            Some(v)
                        }
                    }
                } else {
                    if inline.is_some() {
                        return Err(CliError::Msg(format!("--{name}: unexpected value")));
                    }
                    None
                };
                self.apply(&base, spec, value.as_deref(), ext)?;
            } else if let Some(cluster) = arg.strip_prefix('-').filter(|c| !c.is_empty()) {
                let chars: Vec<char> = cluster.chars().collect();
                let mut k = 0;
                while k < chars.len() {
                    let c = chars[k];
                    k += 1;
                    if c == 'h' {
                        return Err(CliError::Help);
                    }
                    let spec = base
                        .iter()
                        .chain(extra.iter())
                        .find(|o| o.short == Some(c))
                        .copied()
                        .ok_or_else(|| CliError::Msg(format!("The following argument was not expected: -{c}")))?;
                    if spec.value_name.is_some() {
                        // 同一個參數剩下的字元就是值，否則取下一個參數
                        let value = if k < chars.len() {
                            let v: String = chars[k..].iter().collect();
                            k = chars.len();
                            v
                        } else {
                            let v = args.get(i).cloned().ok_or_else(|| {
                                CliError::Msg(format!(
                                    "-{c}: 1 required {} missing",
                                    spec.value_name.unwrap_or("value")
                                ))
                            })?;
                            i += 1;
                            v
                        };
                        self.apply(&base, spec, Some(&value), ext)?;
                    } else {
                        self.apply(&base, spec, None, ext)?;
                    }
                }
            } else {
                return Err(CliError::Msg(format!("The following argument was not expected: {arg}")));
            }
        }
        Ok(())
    }

    fn apply(
        &mut self,
        base: &[CliOptionSpec],
        spec: CliOptionSpec,
        value: Option<&str>,
        ext: &mut dyn CliExtension,
    ) -> Result<(), CliError> {
        if base.iter().any(|b| b.long == spec.long) {
            let v = value.unwrap_or_default().to_string();
            match spec.long {
                "nosound" => self.disable_sound = true,
                "ini" => self.ini_path = v,
                "user" => self.user_conf_path = v,
                "log" => self.log_mask = v,
                _ => {}
            }
            Ok(())
        } else {
            ext.set_option(spec.long, value).map_err(CliError::Msg)
        }
    }
}

/// game 層提供給 [`BaseApp`] 的鉤子，對應 C++ `BaseApp` 的虛擬函式。實作者通常是 game 層的狀態型別
/// （也是選單的 `G`），它同時持有 `SoundManager`、`MusicManager` 與 `AnimationManager`。
pub trait AppHooks: MenuAudio {
    /// 子類別的命令列選項，對應 `getCliParam()` 回傳子類別時的 `addOptions`。
    fn cli_extension(&mut self) -> Option<&mut dyn CliExtension> {
        None
    }

    /// 選單資源載入後呼叫：載入動畫並檢查、初始化音效與音樂。對應 `initialize` 中
    /// `OriginalFilesAnimationLoader::loadAnimations`、`checkLoadIsOk`、`soundManager_.initialize`、
    /// `music_.initialize` 四步。`disable_sound` 是 `-n`，`load_intro` 是 [`is_load_intro_resources`](Self::is_load_intro_resources)。
    fn initialize_engine(
        &mut self,
        _app: &mut AppContext,
        _disable_sound: bool,
        _load_intro: bool,
    ) -> Result<(), InitializationFailed> {
        Ok(())
    }

    /// 子類別的初始化，對應 `doInitialize`。回傳假時程式不進入主迴圈。
    fn do_initialize(&mut self, _app: &mut AppContext, _res: &mut MenuResources) -> bool {
        true
    }

    /// 啟動時顯示的選單，對應 `getStartMenuId`。
    fn start_menu_id(&mut self, app: &mut AppContext) -> i32;

    /// 是否載入 intro 資源，對應 `isLoadIntroResources`。
    fn is_load_intro_resources(&self, app: &AppContext) -> bool {
        app.is_play_intro()
    }

    /// 子類別的清理，對應 `doDestroy`。
    fn do_destroy(&mut self) {}

    /// 給平台音訊回呼的混音來源。
    fn audio(&mut self) -> Option<SharedAudio> {
        None
    }

    /// 平台層開啟音訊裝置的結果，在 [`initialize_engine`](Self::initialize_engine) 之前呼叫。
    /// 見 [`Application::on_audio_device`]。
    fn on_audio_device(&mut self, _opened: bool) {}

    /// 程式被切到背景（Android）。
    fn on_suspend(&mut self, _app: &mut AppContext, _sys: &mut dyn System) {}
}

/// 應用程式骨架，對應 C++ `BaseApp`。
pub struct BaseApp<G: AppHooks> {
    /// 設定與語言檔，對應 `context_`。
    pub context: AppContext,
    /// 選單管理器，對應 `menus_`。
    pub menus: MenuManager<G>,
    /// game 層狀態。
    pub game: G,
    /// 命令列參數。
    pub cli: CliParam,
    canvas: Canvas,
    running: bool,
    destroyed: bool,
}

impl<G: AppHooks> std::fmt::Debug for BaseApp<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BaseApp")
            .field("menus", &self.menus)
            .field("cli", &self.cli)
            .field("running", &self.running)
            .finish()
    }
}

impl<G: AppHooks> BaseApp<G> {
    /// 對應 `BaseApp(pMenuFactory)`。
    pub fn new(factory: Box<dyn MenuFactory<G>>, game: G) -> BaseApp<G> {
        BaseApp {
            context: AppContext::new(),
            menus: MenuManager::new(factory),
            game,
            cli: CliParam::new(),
            canvas: Canvas::new(SCREEN_WIDTH, screen_height()),
            running: false,
            destroyed: false,
        }
    }

    /// 解析命令列，包含 game 層的額外選項。對應 `getCliParam().parseCommandLine(argc, argv)`。
    pub fn parse_command_line<I: IntoIterator<Item = String>>(&mut self, args: I) -> CliOutcome {
        let mut none = NoCliExtension;
        let ext: &mut dyn CliExtension = match self.game.cli_extension() {
            Some(e) => e,
            None => &mut none,
        };
        self.cli.parse_command_line(args, ext)
    }

    /// 以命令列的遮罩開日誌檔 `game.log`，對應 `Log::initialize(getLogMask(), "game.log")`。
    pub fn initialize_log(&self) -> io::Result<()> {
        fs_utils::log::initialize(self.cli.log_mask(), "game.log")
    }

    /// 讀 `freesynd.ini` 與 `user.conf`，需要時檢查原版檔案。對應 `initialize` 開頭的
    /// `readConfiguration` 與 `testOriginalData`。
    pub fn read_configuration(&mut self, system_language: Lang) -> Result<(), InitializationFailed> {
        log::info!(target: "BaseApp", "App initialization started...");
        let ini = self.cli.ini_path().to_string();
        let user = self.cli.user_conf_dir().to_string();
        self.context.read_configuration(&ini, &user, system_language)?;
        self.check_original_data()
    }

    /// 同 [`read_configuration`](Self::read_configuration)，但直接指定資料夾（Android 與測試用）。
    pub fn read_configuration_with_paths(
        &mut self,
        paths: FilePaths,
        user_conf_folder: &str,
        system_language: Lang,
    ) -> Result<(), InitializationFailed> {
        self.context.read_configuration_with_paths(paths, user_conf_folder, system_language)?;
        self.check_original_data()
    }

    fn check_original_data(&mut self) -> Result<(), InitializationFailed> {
        if self.context.is_test_files() {
            if !self.context.paths.test_original_data() {
                return Err(InitializationFailed("Original files are not correct. Check logs for details".into()));
            }
            // 之後不再檢查
            self.context.deactivate_test_flag();
        }
        Ok(())
    }

    /// 進入主迴圈：由 game 層決定第一個選單，對應 `run()` 進入迴圈前的 `gotoMenu(getStartMenuId())` 與
    /// `running_ = true`。`init` 成功後呼叫；以合成資源測試時可直接呼叫。
    pub fn start(&mut self) {
        self.canvas = Canvas::new(SCREEN_WIDTH, screen_height());
        let start = self.game.start_menu_id(&mut self.context);
        self.menus.goto_menu(start);
        self.running = true;
    }

    /// 主迴圈是否在執行，對應 `isRunning`。
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// 本幀的畫布。
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// 收到結束要求：存音量，停止主迴圈。對應 `onQuitHandler`。
    pub fn on_quit_handler(&mut self) {
        log::info!(target: "BaseApp", "Received Quit Evt : quitting");
        let volume = self.game.sound_volume();
        self.context.update_sound_volume(volume);
        self.running = false;
    }

    /// 刪除所有選單並關閉日誌，對應 `destroy`。只執行一次；沒有呼叫時在 `Drop` 執行。
    pub fn destroy(&mut self) {
        if self.destroyed {
            return;
        }
        self.destroyed = true;
        self.menus.destroy();
        self.game.do_destroy();
        // 關閉日誌
        fs_utils::log::close();
    }
}

impl<G: AppHooks> Drop for BaseApp<G> {
    fn drop(&mut self) {
        self.destroy();
    }
}

impl<G: AppHooks> Application for BaseApp<G> {
    /// 對應 `initialize` 中讀設定之後的步驟，以及 `run()` 開頭的 `gotoMenu(getStartMenuId())`。
    fn init(&mut self, _sys: &mut dyn System) -> Result<(), InitializationFailed> {
        let load_intro = self.game.is_load_intro_resources(&self.context);
        self.menus.initialize(&self.context, load_intro)?;
        self.game.initialize_engine(&mut self.context, self.cli.is_sound_disabled(), load_intro)?;
        if !self.game.do_initialize(&mut self.context, &mut self.menus.res) {
            // C++ 的 initialize 回傳假，主程式不進入迴圈、不顯示錯誤
            log::info!(target: "Main", "----- Initializing application failed");
            self.running = false;
            return Ok(());
        }
        log::info!(target: "BaseApp", "App initialized with success");
        self.start();
        Ok(())
    }

    fn on_mouse_down_timer(&mut self, _sys: &mut dyn System, diff_ticks: u32) {
        self.menus.res.updt_since_mouse_down(diff_ticks);
    }

    fn on_event(&mut self, sys: &mut dyn System, ev: Event) {
        if !self.running {
            return;
        }
        let mut host = MenuHost { app: &mut self.context, game: &mut self.game, sys, canvas: &mut self.canvas };
        self.menus.handle_event(&mut host, &ev);
    }

    fn on_frame(&mut self, sys: &mut dyn System, diff_ticks: u32) {
        // 對應 system_->clearScreen()：不透明黑
        self.canvas.clear(Color::BLACK);
        {
            let mut host = MenuHost { app: &mut self.context, game: &mut self.game, sys, canvas: &mut self.canvas };
            self.menus.handle_tick(&mut host, diff_ticks);
            self.menus.render_menu(&mut host);
        }
        if self.menus.nav_mut().take_quit_request() {
            self.on_quit_handler();
        }
    }

    fn canvas_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    fn is_running(&self) -> bool {
        self.running
    }

    fn audio(&mut self) -> Option<SharedAudio> {
        self.game.audio()
    }

    fn on_audio_device(&mut self, opened: bool) {
        self.game.on_audio_device(opened);
    }

    fn on_suspend(&mut self, sys: &mut dyn System) {
        self.game.on_suspend(&mut self.context, sys);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct GameCli {
        mission: i32,
        cheats: String,
    }

    impl CliExtension for GameCli {
        fn options(&self) -> Vec<CliOptionSpec> {
            vec![
                CliOptionSpec {
                    short: Some('m'),
                    long: "mission",
                    value_name: Some("<mission>"),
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
                    self.mission = value
                        .unwrap_or_default()
                        .parse()
                        .map_err(|_| format!("--mission: Value {} could not be converted", value.unwrap_or_default()))?
                }
                "cheat" => self.cheats = value.unwrap_or_default().to_string(),
                _ => unreachable!(),
            }
            Ok(())
        }
    }

    fn args(a: &[&str]) -> Vec<String> {
        std::iter::once("freesynd").chain(a.iter().copied()).map(String::from).collect()
    }

    #[test]
    fn parses_engine_and_extension_options() {
        let mut p = CliParam::new();
        let mut ext = GameCli::default();
        assert_eq!(
            p.parse_command_line(args(&["-n", "-i", "/a", "--user=/b", "-m12", "--cheat", "DO IT"]), &mut ext),
            CliOutcome::Run
        );
        assert!(p.is_sound_disabled());
        assert_eq!((p.ini_path(), p.user_conf_dir(), p.log_mask()), ("/a", "/b", "ALL"));
        assert_eq!((ext.mission, ext.cheats.as_str()), (12, "DO IT"));
    }

    #[test]
    fn help_and_errors() {
        let mut ext = GameCli::default();
        assert_eq!(CliParam::new().parse_command_line(args(&["--help"]), &mut ext), CliOutcome::Help);
        assert_eq!(CliOutcome::Help.code(), -1);
        assert_eq!(CliParam::new().parse_command_line(args(&["-x"]), &mut ext), CliOutcome::Error);
        assert_eq!(CliParam::new().parse_command_line(args(&["-i"]), &mut ext), CliOutcome::Error);
        assert_eq!(CliParam::new().parse_command_line(args(&["-m", "abc"]), &mut ext), CliOutcome::Error);
        assert_eq!(CliParam::new().parse_command_line(args(&["stray"]), &mut ext), CliOutcome::Error);
        assert_eq!(CliParam::new().parse_command_line(args(&["-m", "1"]), &mut NoCliExtension), CliOutcome::Error);
        let help = CliParam::help_text("freesynd", &ext);
        assert!(help.contains("-m,--mission <mission>"));
        assert!(help.contains("-i,--ini <path>"));
    }
}
