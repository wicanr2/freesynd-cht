// SPDX-License-Identifier: GPL-3.0-or-later
//! 翻譯層的輸出 [`EngineInput`]，以及把它換成 `fs_engine::system::Event` 的 [`EngineEventConverter`]。
//!
//! 鍵碼、修飾鍵位元、滑鼠鍵編號都用 fs-engine 的定義（數值同 C++ `FS_KeyCode`、`FS_KeyMod`、SDL 按鍵）。

use fs_engine::io::keys::{Key, KeyCode, key_mod, mouse_button};
use fs_engine::system::Event;

/// 滑鼠按鍵，數值同 SDL 與 `fs_engine::io::keys::mouse_button`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MouseButton {
    Left = mouse_button::LEFT,
    Middle = mouse_button::MIDDLE,
    Right = mouse_button::RIGHT,
}

impl MouseButton {
    /// 按住狀態的位元，同 `SDL_BUTTON(n)`。
    pub const fn mask(self) -> u8 {
        1 << (self as u8 - 1)
    }
}

/// 左鍵按住，`SDL_BUTTON(1)`。
pub const BTN_LEFT: u8 = 0x01;
/// 中鍵按住，`SDL_BUTTON(2)`，同 C++ `Menu::kMouseMiddleButtonMask`。
pub const BTN_MIDDLE: u8 = 0x02;
/// 右鍵按住，`SDL_BUTTON(3)`。
pub const BTN_RIGHT: u8 = 0x04;

/// 修飾鍵狀態，位元同 `fs_engine::io::keys::key_mod`。
///
/// 翻譯層合成的 Ctrl、Shift 用左側的位元，等同玩家按住左 Ctrl、左 Shift。
/// 引擎以 `isKeyModStatePressed(KMD_CTRL)` 查詢，左右任一位元都算按住。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct KeyMods(pub i32);

impl KeyMods {
    pub const NONE: KeyMods = KeyMods(key_mod::NONE);
    pub const CTRL: KeyMods = KeyMods(key_mod::LCTRL);
    pub const SHIFT: KeyMods = KeyMods(key_mod::LSHIFT);

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// 送進引擎的輸入，語意對應 C++ 的 `FS_Event`（設計文件 9.1 節）。座標都是畫布邏輯像素。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineInput {
    /// 絕對座標的滑鼠移動。`buttons` 是按住中的鍵的位元遮罩（[`BTN_LEFT`] 等）。
    MouseMotion {
        x: i32,
        y: i32,
        buttons: u8,
    },
    /// 相對移動，只在中鍵捲動時使用。引擎以 `last_mouse_rel_delta()` 讀取。
    MouseMotionRel {
        dx: f32,
        dy: f32,
        buttons: u8,
    },
    MouseDown {
        x: i32,
        y: i32,
        button: MouseButton,
    },
    MouseUp {
        x: i32,
        y: i32,
        button: MouseButton,
    },
    KeyDown {
        key: KeyCode,
    },
    KeyUp {
        key: KeyCode,
    },
    /// 文字欄位用，對應 `kKeyCode_Text` 加 `codePoint`。
    Text {
        ch: char,
    },
    /// 設定修飾鍵狀態，對應 `isKeyModStatePressed()` 的查詢結果。
    Mods {
        mods: KeyMods,
    },
    /// 應用程式指令，換成 `Event::App`。C++ 沒有對應，代號見 `fs_engine::system::app_cmd`。
    App {
        cmd: u32,
    },
}

/// 把 [`EngineInput`] 換成 `fs_engine::system::Event`，並持有平台層要回報給引擎的狀態。
///
/// 換算規則：
///
/// | 輸入 | 事件 | 狀態 |
/// |---|---|---|
/// | `MouseMotion` | `Event::MouseMotion`，`state` 用輸入的 `buttons` | 無 |
/// | `MouseMotionRel` | `Event::MouseMotion`，座標為畫布中心加位移 | `last_rel_delta` 設為位移 |
/// | `MouseDown`、`MouseUp` | 同名事件 | 更新按鍵遮罩 |
/// | `KeyDown`、`KeyUp` | 同名事件 | 無 |
/// | `Text` | `Event::KeyDown`，鍵為 `Key::text(碼位)` | 無 |
/// | `Mods` | Ctrl 由按住變放開時送 `KeyUp(Ctrl)`，其餘不送 | 更新修飾鍵 |
/// | `App` | `Event::App` | 無 |
///
/// `MouseMotionRel` 的座標與 `Mods` 的 `KeyUp(Ctrl)` 都照 fs-platform 處理實體滑鼠鍵盤的方式
/// （`InputState::on_raw_motion`、`on_keyboard`），引擎收到的序列與桌面版相同。
/// 每個事件的 `key_mods` 欄位帶目前的修飾鍵狀態。
///
/// 平台層的 `System::key_mod_state()` 要回報 [`Self::key_mods`]，
/// `System::last_mouse_rel_delta()` 要回報 [`Self::last_rel_delta`]。
#[derive(Debug, Clone, Default)]
pub struct EngineEventConverter {
    key_mods: i32,
    buttons: u32,
    canvas: (i32, i32),
    last_rel: (f32, f32),
}

impl EngineEventConverter {
    pub fn new(canvas_w: i32, canvas_h: i32) -> EngineEventConverter {
        EngineEventConverter { canvas: (canvas_w, canvas_h), ..Default::default() }
    }

    /// 畫布大小改變時呼叫（戰場與選單的畫布不同）。
    pub fn set_canvas(&mut self, canvas_w: i32, canvas_h: i32) {
        self.canvas = (canvas_w, canvas_h);
    }

    pub fn key_mods(&self) -> i32 {
        self.key_mods
    }

    /// 按住中的滑鼠鍵，`mouse_button::LMASK` 等的組合。
    pub fn buttons(&self) -> u32 {
        self.buttons
    }

    pub fn last_rel_delta(&self) -> (f32, f32) {
        self.last_rel
    }

    /// 換算一筆輸入，產生 0 或 1 個事件。
    pub fn convert(&mut self, input: &EngineInput, out: &mut Vec<Event>) {
        let key_mods = self.key_mods;
        match *input {
            EngineInput::MouseMotion { x, y, buttons } => {
                out.push(Event::MouseMotion { x, y, state: buttons as u32, key_mods });
            }
            EngineInput::MouseMotionRel { dx, dy, buttons } => {
                self.last_rel = (dx, dy);
                let x = self.canvas.0 / 2 + dx as i32;
                let y = self.canvas.1 / 2 + dy as i32;
                out.push(Event::MouseMotion { x, y, state: buttons as u32, key_mods });
            }
            EngineInput::MouseDown { x, y, button } => {
                self.buttons |= button.mask() as u32;
                out.push(Event::MouseDown { x, y, button: button as u8, key_mods });
            }
            EngineInput::MouseUp { x, y, button } => {
                self.buttons &= !(button.mask() as u32);
                out.push(Event::MouseUp { x, y, button: button as u8, key_mods });
            }
            EngineInput::KeyDown { key } => out.push(Event::KeyDown { key: Key::code(key), key_mods }),
            EngineInput::KeyUp { key } => out.push(Event::KeyUp { key: Key::code(key), key_mods }),
            EngineInput::Text { ch } => out.push(Event::KeyDown { key: Key::text(ch as u32), key_mods }),
            EngineInput::Mods { mods } => {
                let had_ctrl = self.key_mods & key_mod::CTRL != 0;
                self.key_mods = mods.0;
                if had_ctrl && mods.0 & key_mod::CTRL == 0 {
                    out.push(Event::KeyUp { key: Key::code(KeyCode::Ctrl), key_mods: self.key_mods });
                }
            }
            EngineInput::App { cmd } => out.push(Event::App { cmd }),
        }
    }

    /// 換算一串輸入。
    pub fn convert_all(&mut self, inputs: &[EngineInput], out: &mut Vec<Event>) {
        for i in inputs {
            self.convert(i, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_masks_match_engine() {
        assert_eq!(MouseButton::Left.mask(), BTN_LEFT);
        assert_eq!(MouseButton::Middle.mask(), BTN_MIDDLE);
        assert_eq!(MouseButton::Right.mask(), BTN_RIGHT);
        assert_eq!(BTN_LEFT as u32, mouse_button::LMASK);
        assert_eq!(BTN_MIDDLE as u32, mouse_button::MMASK);
        assert_eq!(BTN_RIGHT as u32, mouse_button::RMASK);
        assert_eq!(MouseButton::Right as u8, mouse_button::RIGHT);
    }

    #[test]
    fn converts_every_variant() {
        let mut c = EngineEventConverter::new(640, 400);
        let mut out = Vec::new();
        c.convert_all(
            &[
                EngineInput::Mods { mods: KeyMods::CTRL },
                EngineInput::MouseMotion { x: 10, y: 20, buttons: 0 },
                EngineInput::MouseDown { x: 10, y: 20, button: MouseButton::Left },
                EngineInput::MouseUp { x: 10, y: 20, button: MouseButton::Left },
                EngineInput::Mods { mods: KeyMods::NONE },
                EngineInput::KeyDown { key: KeyCode::P },
                EngineInput::KeyUp { key: KeyCode::P },
                EngineInput::Text { ch: '梟' },
                EngineInput::App { cmd: 7 },
            ],
            &mut out,
        );
        let ctrl = key_mod::LCTRL;
        assert_eq!(
            out,
            vec![
                Event::MouseMotion { x: 10, y: 20, state: 0, key_mods: ctrl },
                Event::MouseDown { x: 10, y: 20, button: 1, key_mods: ctrl },
                Event::MouseUp { x: 10, y: 20, button: 1, key_mods: ctrl },
                Event::KeyUp { key: Key::code(KeyCode::Ctrl), key_mods: 0 },
                Event::KeyDown { key: Key::code(KeyCode::P), key_mods: 0 },
                Event::KeyUp { key: Key::code(KeyCode::P), key_mods: 0 },
                Event::KeyDown { key: Key::text('梟' as u32), key_mods: 0 },
                Event::App { cmd: 7 },
            ]
        );
        assert_eq!(c.key_mods(), 0);
    }

    #[test]
    fn rel_motion_reports_delta_and_centre() {
        let mut c = EngineEventConverter::new(640, 400);
        let mut out = Vec::new();
        c.convert(&EngineInput::MouseDown { x: 300, y: 200, button: MouseButton::Middle }, &mut out);
        assert_eq!(c.buttons(), mouse_button::MMASK);
        c.convert(&EngineInput::MouseMotionRel { dx: -2.5, dy: 1.25, buttons: BTN_MIDDLE }, &mut out);
        assert_eq!(c.last_rel_delta(), (-2.5, 1.25));
        assert_eq!(out[1], Event::MouseMotion { x: 318, y: 201, state: mouse_button::MMASK, key_mods: 0 });
        c.convert(&EngineInput::MouseUp { x: 300, y: 200, button: MouseButton::Middle }, &mut out);
        assert_eq!(c.buttons(), 0);
    }

    #[test]
    fn shift_release_sends_nothing() {
        let mut c = EngineEventConverter::new(640, 400);
        let mut out = Vec::new();
        c.convert(&EngineInput::Mods { mods: KeyMods::SHIFT }, &mut out);
        c.convert(&EngineInput::KeyDown { key: KeyCode::Plus }, &mut out);
        c.convert(&EngineInput::Mods { mods: KeyMods::NONE }, &mut out);
        assert_eq!(out, vec![Event::KeyDown { key: Key::code(KeyCode::Plus), key_mods: key_mod::LSHIFT }]);
    }
}
