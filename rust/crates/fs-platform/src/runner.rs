// SPDX-License-Identifier: GPL-3.0-or-later
//! winit 事件迴圈與 [`System`] 實作。對應 C++ `SystemSDL` 與 `BaseApp::run`。
//!
//! # 啟動順序
//!
//! 建好視窗與繪圖後，先以 [`Application::audio`] 取得混音來源並開啟 cpal 音訊裝置，再以
//! [`Application::on_audio_device`] 告知是否成功，最後才呼叫 [`Application::init`]。C++ 的
//! `SystemSDL::initialize` 也是先 `audio_->init()`，`BaseApp::initialize` 之後才載入音效；
//! game 層據此決定要不要初始化混音器（沒有裝置時無聲略過）。
//!
//! # 自動化試玩（環境變數）
//!
//! [`RunConfig::apply_env`] 讀下列環境變數，給 headless 測試與試玩腳本用。桌面主程式在建好
//! `RunConfig` 後呼叫它。
//!
//! | 變數 | 意義 |
//! |---|---|
//! | `FSR_EXIT_AFTER=N` | 跑滿 N 幀後結束 |
//! | `FSR_DUMP=<檔>` | 在第 `FSR_EXIT_AFTER - 1` 幀（沒設時第 4 幀，至少第 1 幀）把畫布存成 PNG |
//! | `FSR_SCRIPT=<檔>` | 依輸入腳本在指定幀送出輸入事件、存畫布、結束 |
//! | `FSR_FIXED_DT=<毫秒>` | 固定每幀經過的時間，不看實際時鐘。腳本的幀號因此對應確定的遊戲時間 |
//!
//! 幀號從 1 起算，第 N 幀指第 N 次呼叫 [`Application::on_frame`]。
//!
//! # 觸控模式
//!
//! Android（[`run_android`]）與桌面的 `FSR_TOUCH_SIM=1` 走觸控模式，細節見 [`crate::touch`]：
//!
//! - 輸入經 `fs_touch::TouchTranslator` 換成引擎事件；畫布擺放改用 [`crate::touch::touch_layout`]；
//!   覆蓋層由 [`crate::touch_overlay`] 畫成視窗大小的影像疊在畫布上；不畫遊戲游標。
//! - 桌面模擬：滑鼠左鍵模擬單指觸控（代號 0），Esc 模擬 Android 返回鍵，其餘按鍵照常。視窗大小、dp 比例、
//!   瀏海 inset 由 `FSR_TOUCH_SIM_SIZE`、`FSR_TOUCH_SIM_DP`、`FSR_TOUCH_SIM_INSETS` 指定，見
//!   [`crate::touch::TouchSimConfig::from_env`]。`run_on` 沒有快照來源，用 [`crate::touch::fallback_snapshot`]；桌面主程式改呼叫 [`run_touch_sim`] 並給 game 層的快照。
//! - `FSR_FIXED_DT` 有設定時，翻譯層的時間是累計的幀時間，腳本的觸控序列可重現。
//!
//! # 輸入腳本格式
//!
//! 純文字 UTF-8，一行一個指令：`<幀號> <指令> [參數...]`。空行與 `#` 開頭的行略過。
//! 同一幀可以有多行，依檔案順序執行；幀號不必遞增排列（載入時依幀號穩定排序）。
//! 第 N 幀的輸入事件在該幀的 tick 之前送出（與真實輸入相同：C++ 迴圈先 `pumpEvents` 再 `handleTick`）；
//! `dump` 與 `exit` 在該幀繪製之後執行。
//!
//! 滑鼠座標一律是邏輯畫布座標（640 × 400、480 或 768，與顯示設定檔相同），不是視窗像素。
//!
//! 有腳本時輸入只來自腳本：視窗的滑鼠、鍵盤、文字輸入與觸控事件都不送進遊戲，畫面不受 Xvfb 指標位置等執行環境影響。
//! 游標從畫布中央開始，遊戲呼叫 `warp_mouse_to`、`warp_mouse_to_center` 時移動腳本的游標。C++ 對拍補丁
//! `rust/oracle/cpp/patches/0004-oracle-script-driver.patch` 的語意相同。
//!
//! | 指令 | 送出的引擎事件 |
//! |---|---|
//! | `move X Y` | `MouseMotion`（帶目前按住的按鈕） |
//! | `down X Y [left\|middle\|right]` | `MouseDown`，預設左鍵；先把游標位置設到 (X, Y)，不送 `MouseMotion` |
//! | `up X Y [left\|middle\|right]` | `MouseUp` |
//! | `click X Y [left\|middle\|right]` | 同一幀依序 `move`、`down`、`up` |
//! | `keydown 名稱` | `KeyDown`，名稱為 `KeyCode` 的變體名，例如 `Escape`、`Return`、`F1`、`A`、`Key3`、`PageUp` |
//! | `keyup 名稱` | `KeyUp` |
//! | `key 名稱` | 同一幀 `keydown`、`keyup` |
//! | `text 字串` | 每個字元一個 `KeyDown(Text)`（同 IME 提交）；只在遊戲開啟文字輸入時送出，否則記錄警告並略過。字串取指令之後到行尾，可含空白與中文 |
//! | `mods [shift] [ctrl] [alt]` | 設定之後事件帶的修飾鍵（`mods` 不帶參數表示全部放開）。只改狀態，不送事件 |
//! | `quit` | `Quit`（等同關閉視窗） |
//! | `dump 檔名` | 本幀繪製後把畫布（含游標）存成 PNG |
//! | `exit` | 本幀繪製後結束程式 |
//!
//! 以下只在觸控模式有效，否則記錄警告並略過。座標是視窗實體像素（浮點），`ID` 是指標代號，預設 0：
//!
//! | 指令 | 動作 |
//! |---|---|
//! | `tdown X Y [ID]`、`tmove X Y [ID]`、`tup X Y [ID]` | 一筆觸控事件（按下、移動、放開）交給翻譯層 |
//! | `tap X Y` | 同一幀 `tdown`、`tup` |
//! | `ctap X Y` | 在畫布邏輯座標 (X, Y) 的像素中心 `tap` |
//! | `wtap 名稱` | 在覆蓋層元件中心 `tap`。名稱：`System`、`Back`、`Input`、`SelectAll`、`Ipa`、`Pause`、`Weapons`、`Queue`、`Fire`、`Continue`、`Agent1` 到 `Agent4`、`Shortcut0` 起的快捷鈕 |
//! | `stap 名稱` | 在系統選單（含確認頁）項目中心 `tap`。名稱同 `SysAction`：`Resume`、`Confirm`、`Cancel`、`Abort`、`SelfDestruct`、`ToggleSound` 等 |
//! | `back` | Android 返回鍵 |
//! | `prompt 字串`、`prompt-cancel` | 回答最新一筆輸入對話框（確定或取消） |
//! | `wdump 檔名` | 本幀繪製後存視窗截圖：畫布縮放到呈現矩形，再疊上覆蓋層 |
//!
//! 範例：
//!
//! ```text
//! # 跳過片頭，F1 進公司設定
//! 30 key Space
//! 60 key Return
//! 120 key F1
//! 200 click 330 105
//! 205 text 極道Corp
//! 230 dump /out/conf.png
//! 231 exit
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use fs_engine::app::Application;
use fs_engine::common::{DisplayProfile, Lang, Point2D};
use fs_engine::io::keys::{Key, KeyCode, key_mod, mouse_button};
use fs_engine::system::{CursorKind, Event, System};
use fs_touch::{Insets, SysAction, TouchEvent, TouchPhase, WidgetKind};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::audio::{self, AudioOut};
use crate::cursor::Cursors;
use crate::input::InputState;
use crate::presenter::Presenter;
use crate::touch::{
    self, LogHost, Pending, SnapshotCtx, TouchRt, TouchSetup, TouchSimConfig, TouchSnapshotSource, fallback_snapshot,
    sim_data_dir,
};
use crate::touch_overlay::{OverlayFont, OverlayPainter, composite, save_rgba_png};
use crate::viewport::{self, Layout};

/// 執行設定。
pub struct RunConfig {
    pub title: String,
    pub profile: DisplayProfile,
    pub fullscreen: bool,
    /// 對應 `user.conf` 的 `scale_factor`，0 表示自動。
    pub scale_factor: i32,
    /// `cursors/cursors.png` 的內容；None 表示用系統游標（Android 也是 None）。
    pub cursor_png: Option<Vec<u8>>,
    /// 跑滿這麼多幀後結束（headless 測試用）。
    pub exit_after_frames: Option<u64>,
    /// 在第 N 幀（從 1 起算）把畫布存成 PNG（對拍用）。
    pub dump_canvas: Option<(u64, PathBuf)>,
    /// 輸入腳本，見模組說明。
    pub script: Option<InputScript>,
    /// 固定每幀經過的毫秒數；None 表示看實際時鐘。
    pub fixed_frame_ms: Option<u32>,
}

impl RunConfig {
    pub fn new(title: impl Into<String>, profile: DisplayProfile) -> RunConfig {
        RunConfig {
            title: title.into(),
            profile,
            fullscreen: false,
            scale_factor: 0,
            cursor_png: None,
            exit_after_frames: None,
            dump_canvas: None,
            script: None,
            fixed_frame_ms: None,
        }
    }

    /// 讀 `FSR_EXIT_AFTER`、`FSR_DUMP`、`FSR_SCRIPT`、`FSR_FIXED_DT`，見模組說明。腳本讀取或解析失敗時回傳錯誤。
    pub fn apply_env(&mut self) -> Result<(), String> {
        if let Some(n) = std::env::var("FSR_EXIT_AFTER").ok().and_then(|s| s.trim().parse::<u64>().ok()) {
            self.exit_after_frames = Some(n);
        }
        if let Ok(path) = std::env::var("FSR_DUMP") {
            let n = self.exit_after_frames.unwrap_or(5).saturating_sub(1).max(1);
            self.dump_canvas = Some((n, PathBuf::from(path)));
        }
        if let Some(ms) = std::env::var("FSR_FIXED_DT").ok().and_then(|s| s.trim().parse::<u32>().ok())
            && ms > 0
        {
            self.fixed_frame_ms = Some(ms);
        }
        if let Ok(path) = std::env::var("FSR_SCRIPT") {
            self.script = Some(InputScript::load(Path::new(&path))?);
        }
        Ok(())
    }
}

/// 腳本指令的滑鼠按鈕。
fn parse_button(s: Option<&str>) -> Result<u8, String> {
    match s {
        None | Some("left") => Ok(mouse_button::LEFT),
        Some("middle") => Ok(mouse_button::MIDDLE),
        Some("right") => Ok(mouse_button::RIGHT),
        Some(o) => Err(format!("不認得的滑鼠按鈕 `{o}`")),
    }
}

/// `KeyCode` 變體名轉回鍵碼。
pub fn key_code_from_name(name: &str) -> Option<KeyCode> {
    use KeyCode::*;
    let k = match name {
        "Unknown" => Unknown,
        "Escape" => Escape,
        "Backspace" => Backspace,
        "Space" => Space,
        "Return" => Return,
        "Up" => Up,
        "Down" => Down,
        "Right" => Right,
        "Left" => Left,
        "Insert" => Insert,
        "Home" => Home,
        "End" => End,
        "PageUp" => PageUp,
        "PageDown" => PageDown,
        "Delete" => Delete,
        "Plus" => Plus,
        "Minus" => Minus,
        "Ctrl" => Ctrl,
        "Tab" => Tab,
        _ => {
            if let Some(n) = name.strip_prefix('F').and_then(|d| d.parse::<u8>().ok()) {
                return KeyCode::function(n);
            }
            if let Some(d) = name.strip_prefix("Key") {
                let mut it = d.chars();
                return match (it.next(), it.next()) {
                    (Some(c), None) => KeyCode::digit(c),
                    _ => None,
                };
            }
            let mut it = name.chars();
            return match (it.next(), it.next()) {
                (Some(c), None) if c.is_ascii_uppercase() => KeyCode::letter(c),
                _ => None,
            };
        }
    };
    Some(k)
}

/// 一個腳本指令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptCommand {
    Move {
        x: i32,
        y: i32,
    },
    Down {
        x: i32,
        y: i32,
        button: u8,
    },
    Up {
        x: i32,
        y: i32,
        button: u8,
    },
    Click {
        x: i32,
        y: i32,
        button: u8,
    },
    KeyDown(KeyCode),
    KeyUp(KeyCode),
    Key(KeyCode),
    Text(String),
    Mods(i32),
    Quit,
    Dump(PathBuf),
    Exit,
    /// 觸控模式：一筆觸控事件，座標是視窗實體像素。
    Touch {
        phase: TouchPhase,
        x: i32,
        y: i32,
        id: u64,
    },
    /// 觸控模式：同一幀按下又放開。
    Tap {
        x: i32,
        y: i32,
    },
    /// 觸控模式：在畫布邏輯座標的像素中心點一下。
    CanvasTap {
        x: i32,
        y: i32,
    },
    /// 觸控模式：點覆蓋層元件的中心。
    WidgetTap(WidgetKind),
    /// 觸控模式：點系統選單（含確認頁）項目的中心。
    SysTap(SysAction),
    /// 觸控模式：Android 返回鍵。
    Back,
    /// 觸控模式：回答最新一筆輸入對話框，`None` 為取消。
    Prompt(Option<String>),
    /// 觸控模式：存視窗截圖。
    WindowDump(PathBuf),
}

/// `stap` 的系統選單項目名稱，同 [`SysAction`] 的變體名。
pub fn sys_action_from_name(name: &str) -> Option<SysAction> {
    Some(match name {
        "Resume" => SysAction::Resume,
        "ToggleSound" => SysAction::ToggleSound,
        "ToggleMusic" => SysAction::ToggleMusic,
        "SoundUp" => SysAction::SoundUp,
        "SoundDown" => SysAction::SoundDown,
        "MusicUp" => SysAction::MusicUp,
        "MusicDown" => SysAction::MusicDown,
        "Abort" => SysAction::Abort,
        "SelfDestruct" => SysAction::SelfDestruct,
        "Confirm" => SysAction::Confirm,
        "Cancel" => SysAction::Cancel,
        _ => return None,
    })
}

/// `wtap` 的元件名稱。
pub fn widget_from_name(name: &str) -> Option<WidgetKind> {
    let k = match name {
        "System" => WidgetKind::System,
        "Back" => WidgetKind::Back,
        "Input" => WidgetKind::Input,
        "SelectAll" => WidgetKind::SelectAll,
        "Ipa" => WidgetKind::Ipa,
        "Pause" => WidgetKind::Pause,
        "Weapons" => WidgetKind::Weapons,
        "Queue" => WidgetKind::Queue,
        "Fire" => WidgetKind::Fire,
        "Continue" => WidgetKind::Continue,
        _ => {
            if let Some(n) = name.strip_prefix("Agent").and_then(|d| d.parse::<u8>().ok()) {
                return (1..=4).contains(&n).then_some(WidgetKind::Agent(n - 1));
            }
            return name.strip_prefix("Shortcut").and_then(|d| d.parse::<u16>().ok()).map(WidgetKind::Shortcut);
        }
    };
    Some(k)
}

/// 輸入腳本：依幀號排序的指令。格式見模組說明。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputScript {
    steps: Vec<(u64, ScriptCommand)>,
    next: usize,
}

impl InputScript {
    /// 讀檔並解析。
    pub fn load(path: &Path) -> Result<InputScript, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("讀不到輸入腳本 {}：{e}", path.display()))?;
        InputScript::parse(&text).map_err(|e| format!("{}：{e}", path.display()))
    }

    /// 解析腳本文字。錯誤訊息帶行號。
    pub fn parse(text: &str) -> Result<InputScript, String> {
        let mut steps = Vec::new();
        for (ln, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: String| format!("第 {} 行：{m}", ln + 1);
            let (frame_s, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let frame: u64 = frame_s.parse().map_err(|_| err(format!("幀號 `{frame_s}` 不是正整數")))?;
            if frame == 0 {
                return Err(err("幀號從 1 起算".into()));
            }
            let rest = rest.trim_start();
            let (cmd, args_s) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let args: Vec<&str> = args_s.split_whitespace().collect();
            let xy = |args: &[&str]| -> Result<(i32, i32), String> {
                match (args.first().map(|s| s.parse::<i32>()), args.get(1).map(|s| s.parse::<i32>())) {
                    (Some(Ok(x)), Some(Ok(y))) => Ok((x, y)),
                    _ => Err(err(format!("`{cmd}` 需要兩個整數座標"))),
                }
            };
            let key = |args: &[&str]| -> Result<KeyCode, String> {
                let name = args.first().ok_or_else(|| err(format!("`{cmd}` 需要按鍵名稱")))?;
                key_code_from_name(name).ok_or_else(|| err(format!("不認得的按鍵 `{name}`")))
            };
            let c = match cmd {
                "move" => {
                    let (x, y) = xy(&args)?;
                    ScriptCommand::Move { x, y }
                }
                "down" | "up" | "click" => {
                    let (x, y) = xy(&args)?;
                    let button = parse_button(args.get(2).copied()).map_err(err)?;
                    match cmd {
                        "down" => ScriptCommand::Down { x, y, button },
                        "up" => ScriptCommand::Up { x, y, button },
                        _ => ScriptCommand::Click { x, y, button },
                    }
                }
                "keydown" => ScriptCommand::KeyDown(key(&args)?),
                "keyup" => ScriptCommand::KeyUp(key(&args)?),
                "key" => ScriptCommand::Key(key(&args)?),
                "text" => {
                    if args_s.is_empty() {
                        return Err(err("`text` 需要字串".into()));
                    }
                    ScriptCommand::Text(args_s.to_string())
                }
                "mods" => {
                    let mut m = key_mod::NONE;
                    for a in &args {
                        m |= match *a {
                            "shift" => key_mod::LSHIFT,
                            "ctrl" => key_mod::LCTRL,
                            "alt" => key_mod::LALT,
                            o => return Err(err(format!("不認得的修飾鍵 `{o}`"))),
                        };
                    }
                    ScriptCommand::Mods(m)
                }
                "quit" => ScriptCommand::Quit,
                "dump" => {
                    if args_s.is_empty() {
                        return Err(err("`dump` 需要檔名".into()));
                    }
                    ScriptCommand::Dump(PathBuf::from(args_s.trim()))
                }
                "exit" => ScriptCommand::Exit,
                "tdown" | "tmove" | "tup" => {
                    let (x, y) = xy(&args)?;
                    let id = match args.get(2) {
                        None => 0,
                        Some(s) => s.parse::<u64>().map_err(|_| err(format!("指標代號 `{s}` 不是非負整數")))?,
                    };
                    let phase = match cmd {
                        "tdown" => TouchPhase::Started,
                        "tmove" => TouchPhase::Moved,
                        _ => TouchPhase::Ended,
                    };
                    ScriptCommand::Touch { phase, x, y, id }
                }
                "tap" => {
                    let (x, y) = xy(&args)?;
                    ScriptCommand::Tap { x, y }
                }
                "ctap" => {
                    let (x, y) = xy(&args)?;
                    ScriptCommand::CanvasTap { x, y }
                }
                "wtap" => {
                    let name = args.first().ok_or_else(|| err("`wtap` 需要元件名稱".into()))?;
                    ScriptCommand::WidgetTap(
                        widget_from_name(name).ok_or_else(|| err(format!("不認得的元件 `{name}`")))?,
                    )
                }
                "stap" => {
                    let name = args.first().ok_or_else(|| err("`stap` 需要項目名稱".into()))?;
                    ScriptCommand::SysTap(
                        sys_action_from_name(name).ok_or_else(|| err(format!("不認得的系統選單項目 `{name}`")))?,
                    )
                }
                "back" => ScriptCommand::Back,
                "prompt" => {
                    if args_s.is_empty() {
                        return Err(err("`prompt` 需要字串；取消用 `prompt-cancel`".into()));
                    }
                    ScriptCommand::Prompt(Some(args_s.to_string()))
                }
                "prompt-cancel" => ScriptCommand::Prompt(None),
                "wdump" => {
                    if args_s.is_empty() {
                        return Err(err("`wdump` 需要檔名".into()));
                    }
                    ScriptCommand::WindowDump(PathBuf::from(args_s.trim()))
                }
                o => return Err(err(format!("不認得的指令 `{o}`"))),
            };
            steps.push((frame, c));
        }
        // 穩定排序：同一幀保持檔案順序
        steps.sort_by_key(|(f, _)| *f);
        Ok(InputScript { steps, next: 0 })
    }

    /// 全部指令（已依幀號排序）。
    pub fn steps(&self) -> &[(u64, ScriptCommand)] {
        &self.steps
    }

    /// 取出幀號不大於 `frame` 且尚未執行的指令。
    fn take_until(&mut self, frame: u64) -> Vec<ScriptCommand> {
        let mut out = Vec::new();
        while let Some((f, c)) = self.steps.get(self.next) {
            if *f > frame {
                break;
            }
            out.push(c.clone());
            self.next += 1;
        }
        out
    }

    /// 是否還有沒執行的指令。
    pub fn is_finished(&self) -> bool {
        self.next >= self.steps.len()
    }
}

/// 平台服務的 winit 實作。
pub struct PlatformSystem {
    window: Option<Arc<Window>>,
    start: Instant,
    pub layout: Layout,
    pub input: InputState,
    profile: DisplayProfile,
    native: bool,
    fullscreen: bool,
    scale_factor: i32,
    pub cursor: CursorKind,
    pub cursor_visible: bool,
    quit: bool,
    win_size: (i32, i32),
    /// 觸控模式的狀態；桌面滑鼠鍵盤模式為 `None`。
    touch: Option<TouchSys>,
    /// 有輸入腳本：輸入只來自腳本，不收視窗的滑鼠、鍵盤與文字輸入事件；游標由腳本與 warp 設定（見 [`Self::set_script_cursor`]）。
    scripted: bool,
}

/// 觸控模式下 `PlatformSystem` 回報給引擎的狀態。修飾鍵、游標與按鍵遮罩來自翻譯層，在每筆事件交給引擎前更新。
#[derive(Debug, Clone, Copy, PartialEq)]
struct TouchSys {
    insets: Insets,
    /// 實體像素 / dp。
    dp_scale: f32,
    mods: i32,
    cursor: (i32, i32),
    buttons: u32,
}

impl PlatformSystem {
    fn new(cfg: &RunConfig) -> PlatformSystem {
        let (w, h) = viewport::default_window_size(cfg.profile);
        PlatformSystem {
            window: None,
            start: Instant::now(),
            layout: viewport::calculate(w as i32, h as i32, cfg.profile, false, cfg.scale_factor, cfg.fullscreen),
            input: InputState::default(),
            profile: cfg.profile,
            native: false,
            fullscreen: cfg.fullscreen,
            scale_factor: cfg.scale_factor,
            cursor: CursorKind::Menu,
            cursor_visible: false,
            quit: false,
            win_size: (w as i32, h as i32),
            touch: None,
            scripted: cfg.script.is_some(),
        }
    }

    /// 腳本模式的游標：放到畫布座標 (x, y)（夾在畫布內），同時更新視窗座標，讓 `mouse_pos` 一致。回傳夾過的座標。
    fn set_script_cursor(&mut self, x: i32, y: i32) -> (i32, i32) {
        let l = self.layout;
        let gx = x.clamp(0, (l.game_w - 1).max(0));
        let gy = y.clamp(0, (l.game_h - 1).max(0));
        let (wx, wy) = l.game_to_window(gx, gy);
        self.input.window_mouse = (wx as f64, wy as f64);
        self.input.cursor_x = gx;
        self.input.cursor_y = gy;
        (gx, gy)
    }

    fn relayout(&mut self) {
        self.layout = match &self.touch {
            Some(t) => touch::touch_layout(
                (self.win_size.0.max(1) as u32, self.win_size.1.max(1) as u32),
                t.insets,
                t.dp_scale,
                self.profile,
                self.native,
                self.scale_factor,
            ),
            None => viewport::calculate(
                self.win_size.0,
                self.win_size.1,
                self.profile,
                self.native,
                self.scale_factor,
                self.fullscreen,
            ),
        };
    }

    /// 是否在觸控模式（Android 或 `FSR_TOUCH_SIM`）。
    pub fn is_touch(&self) -> bool {
        self.touch.is_some()
    }
}

/// 系統語言。對應 C++ `SystemSDL::getLanguageFromSystem`：依偏好順序逐一比對，第一個認得的語言勝出，都不認得回英文。
///
/// 偏好來源依序為環境變數 `LC_ALL`、`LC_MESSAGES`、`LANG`（`C`、`POSIX` 與空值略過），再來是作業系統的偏好語言清單
/// （`sys_locale::get_locales`，對應 C++ 的 `SDL_GetPreferredLocales`；Windows、macOS、Android 從 Finder 或桌面啟動時沒有環境變數）。
/// Rust 自有：`ja` 對應日文，`zh` 依文字與地區對應繁體或簡體中文（C++ 不認這兩種，回英文），見 known-differences。
pub fn system_language() -> Lang {
    let env = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX");
    language_from_locales(env.chain(sys_locale::get_locales()))
}

/// 由偏好語言標記（POSIX 的 `zh_TW.UTF-8`、BCP 47 的 `zh-Hant-TW`、`fr-FR` 等）決定遊戲語言。
///
/// `.編碼` 與 `@修飾` 之後不看。中文依 [`chinese_variant`] 分繁簡。
pub fn language_from_locales(locales: impl IntoIterator<Item = String>) -> Lang {
    for loc in locales {
        let tag = loc.to_ascii_lowercase();
        let tag = tag.split(['.', '@']).next().unwrap_or("");
        let mut subtags = tag.split(['_', '-']);
        match subtags.next().unwrap_or("") {
            "en" => return Lang::English,
            "fr" => return Lang::French,
            "it" => return Lang::Italian,
            "de" => return Lang::German,
            "ja" => return Lang::Japanese,
            "zh" => return chinese_variant(subtags),
            _ => {}
        }
    }
    Lang::English
}

/// `zh` 之後的子標記（已轉小寫）決定繁簡：文字（script）優先，`hant` 繁體、`hans` 簡體；
/// 其次地區，`tw`、`hk`、`mo` 繁體，`cn`、`sg`、`my` 簡體。Windows 舊式的 `chs`、`cht` 視同文字。
/// 只有 `zh`、或地區不在上列時為繁體中文。單一字母的子標記（BCP 47 的擴充，例如 `-u-`）之後不看。
fn chinese_variant<'a>(subtags: impl Iterator<Item = &'a str>) -> Lang {
    let mut by_region = None;
    for s in subtags {
        match s {
            _ if s.len() == 1 => break,
            "hant" | "cht" => return Lang::ChineseTc,
            "hans" | "chs" => return Lang::ChineseSc,
            "tw" | "hk" | "mo" => by_region = by_region.or(Some(Lang::ChineseTc)),
            "cn" | "sg" | "my" => by_region = by_region.or(Some(Lang::ChineseSc)),
            _ => {}
        }
    }
    by_region.unwrap_or(Lang::ChineseTc)
}

impl System for PlatformSystem {
    fn ticks(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn show_error(&self, msg: &str) {
        log::error!(target: "SystemSDL", "{msg}");
        eprintln!("極道梟雄 錯誤：{msg}");
    }

    fn set_native_aspect_ratio(&mut self, native: bool) {
        self.native = native;
        self.relayout();
    }

    fn game_width(&self) -> i32 {
        self.layout.game_w
    }

    fn game_height(&self) -> i32 {
        self.layout.game_h
    }

    fn mouse_pos(&self) -> (Point2D, u32) {
        if let Some(t) = &self.touch {
            return (Point2D::new(t.cursor.0, t.cursor.1), t.buttons);
        }
        let (x, y) = self.layout.window_to_game(self.input.window_mouse.0 as i32, self.input.window_mouse.1 as i32);
        (Point2D::new(x, y), self.input.buttons)
    }

    fn hide_cursor(&mut self) {
        self.cursor_visible = false;
    }

    fn show_cursor(&mut self) {
        self.cursor_visible = true;
    }

    fn set_cursor(&mut self, kind: CursorKind) {
        self.cursor = kind;
    }

    fn warp_mouse_to_center(&mut self) {
        if let Some(t) = &mut self.touch {
            t.cursor = (self.layout.game_w / 2, self.layout.game_h / 2);
            return;
        }
        if self.scripted {
            self.set_script_cursor(self.layout.game_w / 2, self.layout.game_h / 2);
            return;
        }
        let v = self.layout.viewport;
        if let Some(w) = &self.window {
            let _ = w.set_cursor_position(PhysicalPosition::new(v.x + v.w / 2, v.y + v.h / 2));
        }
    }

    fn set_relative_mouse_mode(&mut self, enabled: bool) {
        self.input.relative = enabled;
        if self.touch.is_some() {
            return;
        }
        if let Some(w) = &self.window {
            if enabled {
                if w.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                    let _ = w.set_cursor_grab(CursorGrabMode::Confined);
                }
            } else {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
            }
        }
    }

    fn warp_mouse_to(&mut self, game_x: i32, game_y: i32) {
        if let Some(t) = &mut self.touch {
            t.cursor = (game_x, game_y);
            return;
        }
        if self.scripted {
            self.set_script_cursor(game_x, game_y);
            return;
        }
        let (x, y) = self.layout.game_to_window(game_x, game_y);
        if let Some(w) = &self.window {
            let _ = w.set_cursor_position(PhysicalPosition::new(x, y));
        }
    }

    fn last_mouse_rel_delta(&self) -> (f32, f32) {
        self.input.last_rel
    }

    fn key_mod_state(&self) -> i32 {
        self.input.key_mods | self.touch.map_or(0, |t| t.mods)
    }

    fn is_key_down(&self, key: KeyCode) -> bool {
        self.input.is_key_down(key)
    }

    fn start_receive_text(&mut self) {
        self.input.text_enabled = true;
        // 觸控模式用輸入對話框，不叫出系統輸入法
        if self.touch.is_none()
            && let Some(w) = &self.window
        {
            w.set_ime_allowed(true);
        }
    }

    fn stop_receive_text(&mut self) {
        self.input.text_enabled = false;
        if self.touch.is_none()
            && let Some(w) = &self.window
        {
            w.set_ime_allowed(false);
        }
    }

    fn language_from_system(&self) -> Lang {
        system_language()
    }

    fn request_quit(&mut self) {
        self.quit = true;
    }
}

/// 觸控模式的 runner 狀態。
struct TouchState<A> {
    rt: TouchRt<A>,
    painter: OverlayPainter,
    /// 桌面模擬的設定；Android 為 `None`。
    sim: Option<TouchSimConfig>,
    /// `FSR_FIXED_DT` 有設定時的翻譯層時間：每繪製一幀加一次幀時間。
    vclock: u64,
    /// 視窗已銷毀（收到 `Suspended`），等 `Resumed`。
    suspended: bool,
    /// 覆蓋層影像有變動，下次呈現時要重新上傳。
    dirty: bool,
}

struct Runner<A: Application> {
    app: A,
    cfg: RunConfig,
    sys: PlatformSystem,
    instance: Option<wgpu::Instance>,
    presenter: Option<Presenter>,
    cursors: Option<Cursors>,
    audio: Option<AudioOut>,
    pending: Vec<Pending>,
    touch: Option<TouchState<A>>,
    last_tick: u32,
    initialized: bool,
    frames: u64,
    error: Option<String>,
}

/// winit 的觸控階段換成翻譯層的。
fn touch_phase(p: winit::event::TouchPhase) -> TouchPhase {
    match p {
        winit::event::TouchPhase::Started => TouchPhase::Started,
        winit::event::TouchPhase::Moved => TouchPhase::Moved,
        winit::event::TouchPhase::Ended => TouchPhase::Ended,
        winit::event::TouchPhase::Cancelled => TouchPhase::Cancelled,
    }
}

impl<A: Application> Runner<A> {
    fn fail(&mut self, el: &ActiveEventLoop, msg: String) {
        self.sys.show_error(&msg);
        self.error = Some(msg);
        el.exit();
    }

    /// 翻譯層的目前時間，毫秒。
    fn touch_now(&self) -> u64 {
        match (&self.touch, self.cfg.fixed_frame_ms) {
            (Some(t), Some(_)) => t.vclock,
            _ => self.sys.ticks() as u64,
        }
    }

    /// 把一筆事件交給 App。觸控事件先把換算當時的修飾鍵、游標、按鍵遮罩、相對位移寫進 `PlatformSystem`。
    fn deliver(&mut self, p: Pending) {
        if let (Some(m), Some(t)) = (p.touch, self.sys.touch.as_mut()) {
            t.mods = m.key_mods;
            t.buttons = m.buttons;
            if let Some(c) = m.cursor {
                t.cursor = c;
            }
            self.sys.input.last_rel = m.rel;
        }
        self.app.on_event(&mut self.sys, p.ev);
    }

    fn deliver_all(&mut self, q: Vec<Pending>) {
        for p in q {
            self.deliver(p);
        }
    }

    /// 呼叫翻譯層，產生的事件留到下一幀開頭送出。
    fn touch_queue(&mut self, f: impl FnOnce(&mut TouchRt<A>, u64, &mut Vec<Pending>)) {
        let now = self.touch_now();
        if let Some(t) = &mut self.touch {
            f(&mut t.rt, now, &mut self.pending);
        }
    }

    /// 呼叫翻譯層，產生的事件立即送出（腳本指令、切背景）。
    fn touch_now_deliver(&mut self, f: impl FnOnce(&mut TouchRt<A>, u64, &mut Vec<Pending>)) {
        let now = self.touch_now();
        let mut q = Vec::new();
        if let Some(t) = &mut self.touch {
            f(&mut t.rt, now, &mut q);
        }
        self.deliver_all(q);
    }

    /// 視窗大小、inset 或密度改變後，同步翻譯層與畫面配置。
    fn touch_geometry(&mut self, window: (u32, u32), insets: Insets, dp_scale: f32) {
        if let Some(t) = &mut self.touch {
            t.rt.set_geometry(window, insets, dp_scale);
            t.dirty = true;
        }
        if let Some(s) = &mut self.sys.touch {
            s.insets = insets;
            s.dp_scale = dp_scale;
        }
        self.sys.relayout();
    }

    /// 向 app 取新快照。
    fn touch_refresh(&mut self) {
        let ctx = SnapshotCtx {
            canvas: (
                self.sys.layout.game_w.clamp(1, u16::MAX as i32) as u16,
                self.sys.layout.game_h.clamp(1, u16::MAX as i32) as u16,
            ),
            native: self.sys.native,
            text_input: self.sys.input.text_enabled,
        };
        if let Some(t) = &mut self.touch {
            t.rt.refresh(&self.app, &ctx);
        }
    }

    /// 把游標放到畫布座標 (x, y)，同時更新視窗座標，讓 `mouse_pos` 一致。
    fn script_set_cursor(&mut self, x: i32, y: i32) -> (i32, i32) {
        self.sys.set_script_cursor(x, y)
    }

    /// 腳本的觸控點按：同一時間按下、放開。
    fn script_tap(&mut self, x: f64, y: f64) {
        self.touch_now_deliver(|rt, now, q| {
            rt.on_touch(TouchEvent { id: 0, phase: TouchPhase::Started, x, y }, now, q);
            rt.on_touch(TouchEvent { id: 0, phase: TouchPhase::Ended, x, y }, now, q);
        });
    }

    /// 執行一個腳本指令：輸入類立即送給 App，`dump`、`wdump` 與 `exit` 留到本幀繪製後。
    fn run_script_command(&mut self, c: ScriptCommand, post: &mut Vec<ScriptCommand>) {
        let mods = self.sys.input.key_mods;
        let touch_only = matches!(
            c,
            ScriptCommand::Touch { .. }
                | ScriptCommand::Tap { .. }
                | ScriptCommand::CanvasTap { .. }
                | ScriptCommand::WidgetTap(_)
                | ScriptCommand::SysTap(_)
                | ScriptCommand::Back
                | ScriptCommand::Prompt(_)
                | ScriptCommand::WindowDump(_)
        );
        if touch_only && self.touch.is_none() {
            log::warn!(target: "Runner", "腳本第 {} 幀的 {c:?} 被略過：不在觸控模式（FSR_TOUCH_SIM=1）", self.frames + 1);
            return;
        }
        match c {
            ScriptCommand::Move { x, y } => {
                let (x, y) = self.script_set_cursor(x, y);
                let state = self.sys.input.buttons;
                self.app.on_event(&mut self.sys, Event::MouseMotion { x, y, state, key_mods: mods });
            }
            ScriptCommand::Down { x, y, button } => {
                let (x, y) = self.script_set_cursor(x, y);
                self.sys.input.buttons |= 1u32 << (button - 1);
                self.app.on_event(&mut self.sys, Event::MouseDown { x, y, button, key_mods: mods });
            }
            ScriptCommand::Up { x, y, button } => {
                let (x, y) = self.script_set_cursor(x, y);
                self.sys.input.buttons &= !(1u32 << (button - 1));
                self.app.on_event(&mut self.sys, Event::MouseUp { x, y, button, key_mods: mods });
            }
            ScriptCommand::Click { x, y, button } => {
                self.run_script_command(ScriptCommand::Move { x, y }, post);
                self.run_script_command(ScriptCommand::Down { x, y, button }, post);
                self.run_script_command(ScriptCommand::Up { x, y, button }, post);
            }
            ScriptCommand::KeyDown(k) => {
                self.app.on_event(&mut self.sys, Event::KeyDown { key: Key::code(k), key_mods: mods });
            }
            ScriptCommand::KeyUp(k) => {
                self.app.on_event(&mut self.sys, Event::KeyUp { key: Key::code(k), key_mods: mods });
            }
            ScriptCommand::Key(k) => {
                self.run_script_command(ScriptCommand::KeyDown(k), post);
                self.run_script_command(ScriptCommand::KeyUp(k), post);
            }
            ScriptCommand::Text(s) => {
                if !self.sys.input.text_enabled {
                    log::warn!(target: "Runner", "腳本第 {} 幀的 text「{s}」被略過：遊戲沒有開啟文字輸入", self.frames + 1);
                    return;
                }
                for ch in s.chars().filter(|c| !c.is_control()) {
                    self.app.on_event(&mut self.sys, Event::KeyDown { key: Key::text(ch as u32), key_mods: mods });
                }
            }
            ScriptCommand::Mods(m) => self.sys.input.key_mods = m,
            ScriptCommand::Quit => self.app.on_event(&mut self.sys, Event::Quit),
            ScriptCommand::Touch { phase, x, y, id } => {
                let ev = TouchEvent { id, phase, x: x as f64, y: y as f64 };
                self.touch_now_deliver(|rt, now, q| rt.on_touch(ev, now, q));
            }
            ScriptCommand::Tap { x, y } => self.script_tap(x as f64, y as f64),
            ScriptCommand::CanvasTap { x, y } => {
                if let Some(t) = &self.touch {
                    let (px, py) = t.rt.translator.viewport().pixel_center_px((x, y));
                    self.script_tap(px, py);
                }
            }
            ScriptCommand::WidgetTap(kind) => {
                let at =
                    self.touch.as_ref().and_then(|t| t.rt.translator.overlay().widget(kind)).map(|w| w.rect.center());
                match at {
                    Some((x, y)) => self.script_tap(x, y),
                    None => log::warn!(target: "Runner", "腳本第 {} 幀：覆蓋層目前沒有元件 {kind:?}", self.frames + 1),
                }
            }
            ScriptCommand::SysTap(action) => {
                let at = self.touch.as_ref().and_then(|t| {
                    let menu = t.rt.translator.overlay().system_menu.as_ref()?;
                    menu.items.iter().find(|i| i.action == action).map(|i| i.rect.center())
                });
                match at {
                    Some((x, y)) => self.script_tap(x, y),
                    None => {
                        log::warn!(target: "Runner", "腳本第 {} 幀：系統選單目前沒有項目 {action:?}", self.frames + 1)
                    }
                }
            }
            ScriptCommand::Back => self.touch_now_deliver(|rt, now, q| rt.on_back(now, q)),
            ScriptCommand::Prompt(text) => {
                let mut answered = true;
                self.touch_now_deliver(|rt, _, q| answered = rt.answer_prompt(text, q));
                if !answered {
                    log::warn!(target: "Runner", "腳本第 {} 幀的 prompt 被略過：沒有待答的輸入對話框", self.frames + 1);
                }
            }
            ScriptCommand::Dump(_) | ScriptCommand::WindowDump(_) | ScriptCommand::Exit => post.push(c),
        }
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let now = self.sys.ticks();
        let diff = match self.cfg.fixed_frame_ms {
            Some(ms) => ms,
            None => now.wrapping_sub(self.last_tick),
        };
        // 觸控：先收 Java 端的事件，再讓翻譯層處理到期的計時（長按、按住重複、節流中的移動）
        let tnow = self.touch_now();
        let mut relayout = false;
        if let Some(t) = &mut self.touch {
            relayout = t.rt.poll_host(tnow, &mut self.pending);
            t.rt.tick(tnow, &mut self.pending);
        }
        if relayout && let Some(t) = &self.touch {
            let (w, i, d) = (t.rt.window, t.rt.insets, t.rt.dp_scale);
            self.touch_geometry(w, i, d);
        }
        self.app.on_mouse_down_timer(&mut self.sys, diff);
        let events = std::mem::take(&mut self.pending);
        self.deliver_all(events);
        // 腳本：只在本幀會繪製時取出第 frames + 1 幀的指令，避免 diff 為 0 的空轉吃掉指令
        let mut post = Vec::new();
        if diff != 0
            && let Some(mut script) = self.cfg.script.take()
        {
            for c in script.take_until(self.frames + 1) {
                self.run_script_command(c, &mut post);
            }
            self.cfg.script = Some(script);
        }
        if !self.app.is_running() || self.sys.quit {
            el.exit();
            return;
        }
        if diff == 0 {
            return;
        }
        let (gw, gh) = (self.sys.layout.game_w, self.sys.layout.game_h);
        {
            let c = self.app.canvas_mut();
            if c.width() != gw || c.height() != gh {
                c.resize(gw, gh);
            }
        }
        self.app.on_frame(&mut self.sys, diff);
        self.last_tick = now;
        self.frames += 1;
        if self.touch.is_none()
            && self.sys.cursor_visible
            && let Some(cur) = &self.cursors
        {
            let (x, y) = (self.sys.input.cursor_x, self.sys.input.cursor_y);
            cur.draw(self.app.canvas_mut(), self.sys.cursor, x, y);
        }
        if self.touch.is_some() {
            self.touch_refresh();
            if let Some(t) = &mut self.touch {
                t.vclock += diff as u64;
                t.rt.flush_requests();
                let canvas = self.app.canvas_mut();
                if t.painter.update(t.rt.translator.overlay(), t.rt.translator.viewport(), canvas) {
                    t.dirty = true;
                }
            }
        }
        if let Some((n, path)) = &self.cfg.dump_canvas
            && *n == self.frames
        {
            match self.app.canvas_mut().save_png(path) {
                Ok(()) => log::info!(target: "Runner", "畫布已存到 {}", path.display()),
                Err(e) => log::error!(target: "Runner", "存畫布失敗：{e}"),
            }
        }
        let mut exit = false;
        for c in post {
            match c {
                ScriptCommand::Dump(path) => match self.app.canvas_mut().save_png(&path) {
                    Ok(()) => log::info!(target: "Runner", "第 {} 幀畫布已存到 {}", self.frames, path.display()),
                    Err(e) => log::error!(target: "Runner", "存畫布 {} 失敗：{e}", path.display()),
                },
                ScriptCommand::WindowDump(path) => {
                    if let Some(t) = &self.touch {
                        let win = t.rt.window;
                        let rect = self.sys.layout.viewport;
                        let canvas = self.app.canvas_mut();
                        let shot = composite(win, canvas, rect, Some(&t.painter.image));
                        match save_rgba_png(&path, win.0.max(1), win.1.max(1), &shot) {
                            Ok(()) => {
                                log::info!(target: "Runner", "第 {} 幀視窗截圖已存到 {}", self.frames, path.display())
                            }
                            Err(e) => log::error!(target: "Runner", "存視窗截圖 {} 失敗：{e}", path.display()),
                        }
                    }
                }
                ScriptCommand::Exit => exit = true,
                _ => {}
            }
        }
        if let Some(p) = &mut self.presenter {
            let vp = self.sys.layout.viewport;
            match &mut self.touch {
                Some(t) => {
                    p.present_with_overlay(self.app.canvas_mut(), vp, Some((&t.painter.image, t.dirty)));
                    t.dirty = false;
                }
                None => p.present(self.app.canvas_mut(), vp),
            }
        }
        if exit {
            log::info!(target: "Runner", "腳本要求在第 {} 幀結束", self.frames);
            el.exit();
        }
        if let Some(max) = self.cfg.exit_after_frames
            && self.frames >= max
        {
            el.exit();
        }
    }
}

impl<A: Application> ApplicationHandler for Runner<A> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.sys.window.is_none() {
            let (w, h) = viewport::default_window_size(self.cfg.profile);
            let mut attrs = Window::default_attributes().with_title(self.cfg.title.clone()).with_resizable(false);
            match self.touch.as_ref().and_then(|t| t.sim) {
                // 觸控模擬：視窗大小即模擬的手機畫面（實體像素），不全螢幕
                Some(sim) => attrs = attrs.with_inner_size(PhysicalSize::new(sim.size.0, sim.size.1)),
                None => {
                    attrs = attrs.with_inner_size(LogicalSize::new(w, h));
                    if self.cfg.fullscreen {
                        attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
                    }
                }
            }
            let window = match el.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(e) => return self.fail(el, format!("無法建立視窗：{e}")),
            };
            if self.cursors.is_some() && self.touch.is_none() {
                window.set_cursor_visible(false);
            }
            self.sys.window = Some(window);
        }
        let window = self.sys.window.clone().expect("window");
        let size = window.inner_size();
        self.sys.win_size = (size.width as i32, size.height as i32);
        match &self.touch {
            Some(t) => {
                let (insets, dp) = match t.sim {
                    Some(sim) if !self.initialized => (sim.insets, sim.dp_scale),
                    Some(sim) => (t.rt.insets, sim.dp_scale),
                    None => (t.rt.insets, window.scale_factor() as f32),
                };
                log::info!(target: "Runner", "觸控模式：視窗 {}x{}，{dp} px/dp，inset {insets:?}", size.width, size.height);
                self.touch_geometry((size.width.max(1), size.height.max(1)), insets, dp);
            }
            None => self.sys.relayout(),
        }
        if self.instance.is_none() {
            let desc = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(el.owned_display_handle()));
            self.instance = Some(wgpu::Instance::new(desc));
        }
        let inst = self.instance.as_ref().expect("instance");
        if let Some(p) = &mut self.presenter
            && !p.has_surface()
            && let Err(e) = p.resume(inst, window.clone())
        {
            log::warn!(target: "Runner", "無法沿用繪圖裝置，重新建立：{e}");
            self.presenter = None;
        }
        if self.presenter.is_none() {
            match Presenter::new(inst, window.clone(), self.cfg.profile.smooth()) {
                Ok(p) => self.presenter = Some(p),
                Err(e) => return self.fail(el, format!("無法初始化繪圖：{e}")),
            }
            if let Some(t) = &mut self.touch {
                t.dirty = true;
            }
        }
        if !self.initialized {
            self.initialized = true;
            // 腳本模式的游標從畫布中央開始（C++ 對拍補丁 0004 相同）
            if self.sys.scripted && self.touch.is_none() {
                let (gw, gh) = (self.sys.layout.game_w, self.sys.layout.game_h);
                self.sys.set_script_cursor(gw / 2, gh / 2);
            }
            // 先開音訊裝置再 init，見模組說明的啟動順序
            if let Some(src) = self.app.audio() {
                self.audio = audio::start(src);
            }
            self.app.on_audio_device(self.audio.is_some());
            if let Err(e) = self.app.init(&mut self.sys) {
                if let Some(t) = &mut self.touch {
                    t.rt.init_failed(&e.0);
                }
                return self.fail(el, e.0);
            }
            self.last_tick = self.sys.ticks();
            self.touch_refresh();
        } else if self.touch.as_ref().is_some_and(|t| t.suspended) {
            if let Some(t) = &mut self.touch {
                t.suspended = false;
                t.dirty = true;
            }
            self.touch_now_deliver(|rt, now, q| rt.on_resume(now, q));
            if let Some(a) = &self.audio {
                a.resume();
            }
        }
        el.set_control_flow(ControlFlow::Poll);
        window.request_redraw();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Android 的 Activity 銷毀後 winit 不結束迴圈（見 TouchHost::destroyed）。在這裡結束，
        // android_main 隨後結束行程；否則迴圈綁著已銷毀的 Activity 空轉，而一個行程又不能建第二個事件迴圈。
        if self.touch.as_ref().is_some_and(|t| t.rt.host_destroyed()) {
            log::info!(target: "Runner", "宿主已銷毀，結束事件迴圈");
            el.exit();
        }
    }

    fn suspended(&mut self, _el: &ActiveEventLoop) {
        if self.touch.is_some() {
            // 設計文件 8.3 節：強制歸零（戰場未暫停時送 P）、通知 app、暫停音訊、丟棄 surface。
            // 回前景時在 resumed 以同一個 device 重建 surface。
            self.touch_now_deliver(|rt, now, q| rt.on_suspend(now, q));
            if let Some(t) = &mut self.touch {
                t.suspended = true;
            }
            self.app.on_suspend(&mut self.sys);
            if let Some(a) = &self.audio {
                a.pause();
            }
            if let Some(p) = &mut self.presenter {
                p.suspend();
            }
            return;
        }
        self.app.on_suspend(&mut self.sys);
        // Android 切背景時 surface 失效，回來時在 resumed 重建。
        self.presenter = None;
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // 腳本模式：輸入只來自腳本。Xvfb 的指標進入視窗、warp 產生的移動等真實事件不送進遊戲，畫面才不依賴執行環境
        if self.sys.scripted
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::ModifiersChanged(_)
                    | WindowEvent::Ime(_)
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorEntered { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::Touch(_)
            )
        {
            return;
        }
        let layout = self.sys.layout;
        let mut evs = Vec::new();
        let sim = self.touch.as_ref().map(|t| t.sim.is_some());
        match event {
            WindowEvent::CloseRequested => evs.push(Event::Quit),
            WindowEvent::Resized(size) => {
                self.sys.win_size = (size.width as i32, size.height as i32);
                match &self.touch {
                    Some(t) => {
                        let (i, d) = (t.rt.insets, t.rt.dp_scale);
                        self.touch_geometry((size.width.max(1), size.height.max(1)), i, d);
                    }
                    None => self.sys.relayout(),
                }
                if let Some(p) = &mut self.presenter {
                    p.resize(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } if sim == Some(false) => {
                if let Some(t) = &self.touch {
                    let (w, i) = (t.rt.window, t.rt.insets);
                    self.touch_geometry(w, i, scale_factor as f32);
                }
            }
            WindowEvent::Touch(t) if sim.is_some() => {
                let ev = TouchEvent { id: t.id, phase: touch_phase(t.phase), x: t.location.x, y: t.location.y };
                self.touch_queue(|rt, now, q| rt.on_touch(ev, now, q));
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                let back = match (&event.logical_key, sim) {
                    // 桌面模擬：Esc 當 Android 返回鍵
                    (WKey::Named(NamedKey::Escape), Some(true)) => true,
                    // Android：Java 端已攔截返回鍵（nativeOnBackPressed），這裡是保險
                    (WKey::Named(NamedKey::BrowserBack | NamedKey::GoBack), Some(false)) => true,
                    _ => false,
                };
                if back {
                    if event.state == ElementState::Pressed && !event.repeat {
                        self.touch_queue(|rt, now, q| rt.on_back(now, q));
                    }
                } else {
                    self.sys.input.on_keyboard(&event, &mut evs);
                }
            }
            WindowEvent::Ime(ime) => self.sys.input.on_ime(&ime, &mut evs),
            WindowEvent::CursorMoved { position, .. } => match sim {
                None => self.sys.input.on_cursor_moved(position.x, position.y, &layout, &mut evs),
                Some(true) => {
                    // 桌面模擬：左鍵按住時的滑鼠移動是單指拖曳
                    self.sys.input.window_mouse = (position.x, position.y);
                    if self.touch.as_ref().is_some_and(|t| t.rt.mouse_down) {
                        let ev = TouchEvent { id: 0, phase: TouchPhase::Moved, x: position.x, y: position.y };
                        self.touch_queue(|rt, now, q| rt.on_touch(ev, now, q));
                    }
                }
                Some(false) => {}
            },
            WindowEvent::MouseInput { state, button, .. } => match sim {
                None => self.sys.input.on_mouse_button(state, button, &layout, &mut evs),
                Some(true) if button == MouseButton::Left => {
                    let (x, y) = self.sys.input.window_mouse;
                    let down = state == ElementState::Pressed;
                    let phase = if down { TouchPhase::Started } else { TouchPhase::Ended };
                    let was_down = self.touch.as_ref().is_some_and(|t| t.rt.mouse_down);
                    if down != was_down {
                        if let Some(t) = &mut self.touch {
                            t.rt.mouse_down = down;
                        }
                        self.touch_queue(|rt, now, q| rt.on_touch(TouchEvent { id: 0, phase, x, y }, now, q));
                    }
                }
                Some(_) => {}
            },
            WindowEvent::Focused(false) => {
                // 失去焦點時修飾鍵的放開事件可能收不到，清掉以免卡住（C++ 版無此處理，登記為 Rust 自有）。
                self.sys.input.key_mods = 0;
                if self.initialized {
                    self.touch_queue(|rt, now, q| rt.on_focus_lost(now, q));
                }
            }
            WindowEvent::RedrawRequested => {
                self.frame(el);
                if let Some(w) = &self.sys.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
        self.pending.extend(evs.into_iter().map(Pending::plain));
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if self.touch.is_none()
            && !self.sys.scripted
            && let DeviceEvent::MouseMotion { delta } = event
        {
            let layout = self.sys.layout;
            let mut evs = Vec::new();
            self.sys.input.on_raw_motion(delta.0, delta.1, &layout, &mut evs);
            self.pending.extend(evs.into_iter().map(Pending::plain));
        }
    }
}

/// 觸控模式的啟動參數。
struct TouchStart<A> {
    setup: TouchSetup<A>,
    sim: Option<TouchSimConfig>,
}

fn run_inner<A: Application>(
    event_loop: EventLoop<()>,
    app: A,
    mut cfg: RunConfig,
    touch: Option<TouchStart<A>>,
) -> Result<(), String> {
    if touch.is_some() {
        // 觸控模式不畫遊戲游標
        cfg.cursor_png = None;
    }
    let cursors = match &cfg.cursor_png {
        Some(bytes) => match Cursors::from_png(bytes) {
            Ok(c) => Some(c),
            Err(e) => {
                log::error!(target: "SystemSDL", "無法載入游標圖：{e}");
                None
            }
        },
        None => None,
    };
    let mut sys = PlatformSystem::new(&cfg);
    let touch = touch.map(|TouchStart { setup, sim }| {
        let font = OverlayFont::from_bytes(setup.font16.as_deref(), setup.font12.as_deref());
        if font.is_none() {
            log::warn!(target: "Touch", "沒有可用的覆蓋層字型，元件不顯示標籤");
        }
        let charset = font.as_ref().map(|f| f.charset());
        sys.touch = Some(TouchSys {
            insets: sim.map(|s| s.insets).unwrap_or_default(),
            dp_scale: sim.map_or(1.0, |s| s.dp_scale),
            mods: 0,
            cursor: (0, 0),
            buttons: 0,
        });
        TouchState {
            rt: TouchRt::new(setup.source, setup.host, setup.settings, charset),
            painter: OverlayPainter::new(font),
            sim,
            vclock: 0,
            suspended: false,
            dirty: true,
        }
    });
    let mut runner = Runner {
        app,
        cfg,
        sys,
        instance: None,
        presenter: None,
        cursors,
        audio: None,
        pending: Vec::new(),
        touch,
        last_tick: 0,
        initialized: false,
        frames: 0,
        error: None,
    };
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())?;
    match runner.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// 桌面觸控模擬的設定：`FSR_TOUCH_SIM=1` 時回傳，快照用 [`fallback_snapshot`]，字型讀 [`sim_data_dir`]。
/// 平台層不知道遊戲語言，字型與覆蓋層文字同 [`fallback_snapshot`] 用繁體中文。
fn sim_touch<A: Application>() -> Result<Option<TouchStart<A>>, String> {
    let Some(sim) = TouchSimConfig::from_env()? else { return Ok(None) };
    let source = Box::new(|_: &A, ctx: &SnapshotCtx| fallback_snapshot(ctx));
    let setup = TouchSetup::new(source, Box::new(LogHost), &sim_data_dir(), Lang::ChineseTc);
    log::info!(target: "Runner", "觸控模擬：{sim:?}");
    Ok(Some(TouchStart { setup, sim: Some(sim) }))
}

/// 桌面觸控模擬，快照由呼叫端提供，例如桌面主程式給的 `fs_game::touch::touch_snapshot_for`（與 Android 版相同）。
///
/// 模擬參數照 `FSR_TOUCH_SIM_SIZE`、`FSR_TOUCH_SIM_DP`、`FSR_TOUCH_SIM_INSETS` 讀取；沒有設 `FSR_TOUCH_SIM`
/// 也一律模擬，參數取 [`TouchSimConfig::default`]。平台服務只寫日誌（[`LogHost`]），輸入對話框用腳本的
/// `prompt` 指令回答。`lang` 是遊戲語言，決定覆蓋層的字型包（[`TouchSetup::new`]）。
pub fn run_touch_sim<A: Application>(
    app: A,
    cfg: RunConfig,
    source: Box<dyn TouchSnapshotSource<A>>,
    lang: Lang,
) -> Result<(), String> {
    let sim = TouchSimConfig::from_env()?.unwrap_or_default();
    let setup = TouchSetup::new(source, Box::new(LogHost), &sim_data_dir(), lang);
    log::info!(target: "Runner", "觸控模擬（呼叫端快照）：{sim:?}");
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    run_inner(event_loop, app, cfg, Some(TouchStart { setup, sim: Some(sim) }))
}

/// 在既有的事件迴圈上執行。`FSR_TOUCH_SIM=1` 時走觸控模擬，見模組說明。
pub fn run_on<A: Application>(event_loop: EventLoop<()>, app: A, cfg: RunConfig) -> Result<(), String> {
    let touch = sim_touch::<A>()?;
    run_inner(event_loop, app, cfg, touch)
}

/// Android 進入點：`android_main` 以 `EventLoop::builder().with_android_app(app)` 建立迴圈後呼叫。
///
/// 一律走觸控模式。`touch.source` 每幀提供快照，`touch.host` 經 JNI 代辦震動、輸入對話框、Toast，
/// 並交回 Java 端的返回鍵、inset 與輸入結果。桌面也可呼叫（觸控螢幕），此時 inset 為 0、dp 比例取視窗的
/// `scale_factor`。
pub fn run_android<A: Application>(
    event_loop: EventLoop<()>,
    app: A,
    cfg: RunConfig,
    touch: TouchSetup<A>,
) -> Result<(), String> {
    run_inner(event_loop, app, cfg, Some(TouchStart { setup: touch, sim: None }))
}

/// 桌面版進入點。
pub fn run<A: Application>(app: A, cfg: RunConfig) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    run_on(event_loop, app, cfg)
}

#[cfg(test)]
mod script_tests {
    use super::*;

    #[test]
    fn parse_all_commands() {
        let s = InputScript::parse(
            "# 註解\n\n5 key Escape\n3 move 10 20\n3 click 1 2 right\n7 text 極道 Corp\n8 mods shift ctrl\n9 dump /out/a.png\n9 exit\n4 keydown F10\n4 keyup Key3\n2 down 5 6\n2 up 5 6 middle\n10 quit\n11 key A\n",
        )
        .unwrap();
        let st: Vec<_> = s.steps().to_vec();
        assert_eq!(
            st,
            vec![
                (2, ScriptCommand::Down { x: 5, y: 6, button: mouse_button::LEFT }),
                (2, ScriptCommand::Up { x: 5, y: 6, button: mouse_button::MIDDLE }),
                (3, ScriptCommand::Move { x: 10, y: 20 }),
                (3, ScriptCommand::Click { x: 1, y: 2, button: mouse_button::RIGHT }),
                (4, ScriptCommand::KeyDown(KeyCode::F10)),
                (4, ScriptCommand::KeyUp(KeyCode::Key3)),
                (5, ScriptCommand::Key(KeyCode::Escape)),
                (7, ScriptCommand::Text("極道 Corp".into())),
                (8, ScriptCommand::Mods(key_mod::LSHIFT | key_mod::LCTRL)),
                (9, ScriptCommand::Dump(PathBuf::from("/out/a.png"))),
                (9, ScriptCommand::Exit),
                (10, ScriptCommand::Quit),
                (11, ScriptCommand::Key(KeyCode::A)),
            ]
        );
    }

    #[test]
    fn take_until_consumes_once() {
        let mut s = InputScript::parse("1 key A\n3 key B\n3 key C\n").unwrap();
        assert_eq!(s.take_until(1), vec![ScriptCommand::Key(KeyCode::A)]);
        assert!(s.take_until(2).is_empty());
        assert_eq!(s.take_until(5).len(), 2);
        assert!(s.is_finished());
        assert!(s.take_until(9).is_empty());
    }

    #[test]
    fn parse_errors_carry_line_number() {
        let e = InputScript::parse("1 key A\nx key B\n").unwrap_err();
        assert!(e.contains("第 2 行"), "{e}");
        assert!(InputScript::parse("0 key A").is_err());
        assert!(InputScript::parse("1 key NoSuchKey").is_err());
        assert!(InputScript::parse("1 move 3").is_err());
        assert!(InputScript::parse("1 down 3 4 side").is_err());
        assert!(InputScript::parse("1 text").is_err());
        assert!(InputScript::parse("1 fly").is_err());
    }

    #[test]
    fn parse_touch_commands() {
        let s = InputScript::parse(
            "1 tdown 10 20\n1 tmove 11 22 3\n1 tup 12 24\n2 tap 100 200\n3 ctap 5 6\n4 wtap Back\n4 wtap Agent2\n4 wtap Shortcut0\n4 stap Confirm\n5 back\n6 prompt 極道 Corp\n6 prompt-cancel\n7 wdump /out/w.png\n",
        )
        .unwrap();
        assert_eq!(
            s.steps().to_vec(),
            vec![
                (1, ScriptCommand::Touch { phase: TouchPhase::Started, x: 10, y: 20, id: 0 }),
                (1, ScriptCommand::Touch { phase: TouchPhase::Moved, x: 11, y: 22, id: 3 }),
                (1, ScriptCommand::Touch { phase: TouchPhase::Ended, x: 12, y: 24, id: 0 }),
                (2, ScriptCommand::Tap { x: 100, y: 200 }),
                (3, ScriptCommand::CanvasTap { x: 5, y: 6 }),
                (4, ScriptCommand::WidgetTap(WidgetKind::Back)),
                (4, ScriptCommand::WidgetTap(WidgetKind::Agent(1))),
                (4, ScriptCommand::WidgetTap(WidgetKind::Shortcut(0))),
                (4, ScriptCommand::SysTap(SysAction::Confirm)),
                (5, ScriptCommand::Back),
                (6, ScriptCommand::Prompt(Some("極道 Corp".into()))),
                (6, ScriptCommand::Prompt(None)),
                (7, ScriptCommand::WindowDump(PathBuf::from("/out/w.png"))),
            ]
        );
        assert!(InputScript::parse("1 wtap Agent5").is_err());
        assert!(InputScript::parse("1 wtap Nope").is_err());
        assert!(InputScript::parse("1 stap Nope").is_err());
        assert!(InputScript::parse("1 tdown 1 2 -1").is_err());
        assert!(InputScript::parse("1 prompt").is_err());
        assert!(InputScript::parse("1 wdump").is_err());
    }

    #[test]
    fn key_names_cover_keycodes() {
        for (n, k) in [
            ("F1", KeyCode::F1),
            ("F12", KeyCode::F12),
            ("Z", KeyCode::Z),
            ("Key0", KeyCode::Key0),
            ("PageDown", KeyCode::PageDown),
            ("Return", KeyCode::Return),
            ("Plus", KeyCode::Plus),
        ] {
            assert_eq!(key_code_from_name(n), Some(k), "{n}");
        }
        assert_eq!(key_code_from_name("a"), None);
        assert_eq!(key_code_from_name("F13"), None);
        assert_eq!(key_code_from_name("Key5"), None);
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;

    fn langs(v: &[&str]) -> Lang {
        language_from_locales(v.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn first_known_language_wins() {
        assert_eq!(langs(&["zh_TW.UTF-8"]), Lang::ChineseTc);
        assert_eq!(langs(&["zh-Hant-TW", "en-US"]), Lang::ChineseTc);
        assert_eq!(langs(&["ko-KR", "fr-FR", "en"]), Lang::French);
        assert_eq!(langs(&["de_DE@euro"]), Lang::German);
        assert_eq!(langs(&["IT"]), Lang::Italian);
        assert_eq!(langs(&["ko-KR", "pt-BR"]), Lang::English);
        assert_eq!(langs(&[]), Lang::English);
    }

    #[test]
    fn japanese() {
        assert_eq!(langs(&["ja-JP", "fr-FR", "en"]), Lang::Japanese);
        assert_eq!(langs(&["ja_JP.UTF-8"]), Lang::Japanese);
        assert_eq!(langs(&["ja"]), Lang::Japanese);
        assert_eq!(langs(&["ko-KR", "ja-JP"]), Lang::Japanese);
    }

    /// `zh`：文字（script）優先，其次地區；只有 `zh` 或地區不認得時為繁體。
    #[test]
    fn chinese_script_and_region() {
        for t in ["zh-TW", "zh_HK.UTF-8", "zh-MO", "zh-Hant", "zh-Hant-TW", "zh-Hant-HK", "zh-Hant-CN", "zh_TW.Big5"] {
            assert_eq!(langs(&[t]), Lang::ChineseTc, "{t}");
        }
        for t in ["zh-CN", "zh_CN.UTF-8", "zh_CN.GB2312", "zh-SG", "zh-MY", "zh-Hans", "zh-Hans-CN", "zh-Hans-HK"] {
            assert_eq!(langs(&[t]), Lang::ChineseSc, "{t}");
        }
        for t in ["zh", "ZH", "zh-US", "zh.UTF-8", "zh-TW-u-nu-latn"] {
            assert_eq!(langs(&[t]), Lang::ChineseTc, "{t}");
        }
        assert_eq!(langs(&["zh-CN-u-ca-chinese"]), Lang::ChineseSc);
        // Windows 舊式代碼
        assert_eq!(langs(&["zh-CHS"]), Lang::ChineseSc);
        assert_eq!(langs(&["zh-CHT"]), Lang::ChineseTc);
        // Android 的 LocaleList.toLanguageTags：第一個認得的勝出
        assert_eq!(langs(&["zh-Hans-CN", "en-US"]), Lang::ChineseSc);
        assert_eq!(langs(&["en-US", "zh-Hans-CN"]), Lang::English);
    }
}
