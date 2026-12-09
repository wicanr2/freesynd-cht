// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/system/system.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/system/system.cpp`：`createSystem` 工廠由平台層的 `PlatformSystem` 取代。
//!
//! C++ 版的 `System` 同時負責視窗、事件、繪圖與音訊。Rust 版拆開：
//! - 繪圖改畫在 [`crate::gfx::canvas::Canvas`]，平台層每幀呈現。
//! - 事件由平台層轉成 [`Event`] 推給引擎，不再由引擎 `pumpEvents` 拉取（winit 由事件迴圈回呼驅動）。
//! - 其餘服務（時間、游標、修飾鍵、文字輸入、畫面比例）留在 [`System`] trait。

use crate::common::{Lang, Point2D};
use crate::io::keys::{Key, KeyCode};

/// 輸入事件，對應 C++ `FS_Event`。座標一律已換算成畫布座標。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// 對應 `EVT_QUIT`。
    Quit,
    /// 對應 `EVT_MSE_MOTION`。`state` 為按住的按鍵遮罩（`mouse_button::LMASK` 等）。
    MouseMotion { x: i32, y: i32, state: u32, key_mods: i32 },
    /// 對應 `EVT_MSE_UP`。`button` 見 `mouse_button`。
    MouseUp { x: i32, y: i32, button: u8, key_mods: i32 },
    /// 對應 `EVT_MSE_DOWN`。
    MouseDown { x: i32, y: i32, button: u8, key_mods: i32 },
    /// 對應 `EVT_KEY_DOWN`。修飾鍵本身不產生事件，只更新修飾鍵狀態（與 C++ 相同）。
    KeyDown { key: Key, key_mods: i32 },
    /// 對應 `EVT_KEY_UP`。放開 Ctrl（兩側都放開）時送 `KeyCode::Ctrl`。
    KeyUp { key: Key, key_mods: i32 },
    /// 應用程式指令，C++ 沒有對應（Rust 版新增）。觸控覆蓋層用它要求選單做按鍵表達不了的動作，
    /// 指令代號見 [`app_cmd`]。選單以 `Menu::handle_app_command` 接收。
    App { cmd: u32 },
}

/// [`Event::App`] 的指令代號。
pub mod app_cmd {
    /// 讀入自動存檔 `auto.fsg` 並接續（Android 冷啟動時的詢問，設計文件 8.3 節）。
    pub const RESUME_AUTO_SAVE: u32 = 1;
}

impl Event {
    pub fn key_down(code: KeyCode, key_mods: i32) -> Event {
        Event::KeyDown { key: Key::code(code), key_mods }
    }
}

/// 游標種類，對應 C++ `useMenuCursor`、`usePointerCursor` 等。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    Menu,
    Pointer,
    PointerYellow,
    Target,
    TargetRed,
    Pickup,
}

/// 平台服務，對應 C++ `System` 中與繪圖無關的部分。
///
/// 實作：`fs-platform` 的 winit 後端，以及測試用的 [`HeadlessSystem`]。
pub trait System {
    /// 程式啟動後的毫秒數，對應 `getTicks`。
    fn ticks(&self) -> u32;
    /// 顯示錯誤訊息，對應 `showError`。
    fn show_error(&self, msg: &str);
    /// 切換「選單 4:3 拉伸」與「戰場原生比例」，對應 `setNativeAspectRatio`。
    fn set_native_aspect_ratio(&mut self, native: bool);
    /// 目前畫布寬度，對應 `getGameWidth`。
    fn game_width(&self) -> i32;
    /// 目前畫布高度，對應 `getGameHeight`。
    fn game_height(&self) -> i32;
    /// 滑鼠位置（畫布座標）與按住的按鍵遮罩，對應 `getMousePos`。
    fn mouse_pos(&self) -> (Point2D, u32);
    fn hide_cursor(&mut self);
    fn show_cursor(&mut self);
    fn set_cursor(&mut self, kind: CursorKind);
    /// 對應 `warpMouseToCenter`。
    fn warp_mouse_to_center(&mut self) {}
    /// 對應 `setRelativeMouseMode`。
    fn set_relative_mouse_mode(&mut self, _enabled: bool) {}
    /// 對應 `warpMouseTo`。
    fn warp_mouse_to(&mut self, _game_x: i32, _game_y: i32) {}
    /// 對應 `getLastMouseRelDelta`。
    fn last_mouse_rel_delta(&self) -> (f32, f32) {
        (0.0, 0.0)
    }
    /// 對應 `getKeyModState`。
    fn key_mod_state(&self) -> i32;
    /// 對應 `isKeyModStatePressed`。
    fn is_key_mod_state_pressed(&self, key_mod: i32) -> bool {
        self.key_mod_state() & key_mod != 0
    }
    /// 對應 `isKeyDown`（輪詢）。
    fn is_key_down(&self, key: KeyCode) -> bool;
    /// 對應 `startReceiveText`：開啟文字輸入（桌面 IME、Android 軟鍵盤）。
    fn start_receive_text(&mut self);
    /// 對應 `stopReceiveText`。
    fn stop_receive_text(&mut self);
    /// 對應 `getLanguageFromSystem`。
    fn language_from_system(&self) -> Lang;
    /// 要求結束程式。
    fn request_quit(&mut self);
}

/// 無視窗的 System，供測試與 headless 對拍使用。時間由呼叫端推進。
#[derive(Debug, Clone)]
pub struct HeadlessSystem {
    pub now: u32,
    pub native: bool,
    pub game_w: i32,
    pub game_h: i32,
    pub mouse: Point2D,
    pub buttons: u32,
    pub key_mods: i32,
    pub cursor: CursorKind,
    pub cursor_visible: bool,
    pub receiving_text: bool,
    pub quit_requested: bool,
    pub lang: Lang,
    pub keys_down: Vec<KeyCode>,
}

impl HeadlessSystem {
    pub fn new() -> HeadlessSystem {
        HeadlessSystem {
            now: 0,
            native: false,
            game_w: crate::common::SCREEN_WIDTH,
            game_h: crate::common::screen_height(),
            mouse: Point2D::default(),
            buttons: 0,
            key_mods: 0,
            cursor: CursorKind::Menu,
            cursor_visible: true,
            receiving_text: false,
            quit_requested: false,
            lang: Lang::ChineseTc,
            keys_down: Vec::new(),
        }
    }
}

impl System for HeadlessSystem {
    fn ticks(&self) -> u32 {
        self.now
    }
    fn show_error(&self, msg: &str) {
        log::error!("{msg}");
    }
    fn set_native_aspect_ratio(&mut self, native: bool) {
        self.native = native;
        if !native {
            self.game_w = crate::common::SCREEN_WIDTH;
            self.game_h = crate::common::screen_height();
        }
    }
    fn game_width(&self) -> i32 {
        self.game_w
    }
    fn game_height(&self) -> i32 {
        self.game_h
    }
    fn mouse_pos(&self) -> (Point2D, u32) {
        (self.mouse, self.buttons)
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
    fn key_mod_state(&self) -> i32 {
        self.key_mods
    }
    fn is_key_down(&self, key: KeyCode) -> bool {
        self.keys_down.contains(&key)
    }
    fn start_receive_text(&mut self) {
        self.receiving_text = true;
    }
    fn stop_receive_text(&mut self) {
        self.receiving_text = false;
    }
    fn language_from_system(&self) -> Lang {
        self.lang
    }
    fn request_quit(&mut self) {
        self.quit_requested = true;
    }
}
