// SPDX-License-Identifier: GPL-3.0-or-later
//! winit 事件轉成引擎事件。移植自 FreeSynd `engine/src/system/sdl/system_sdl.cpp` 的
//! `pumpEvents` 與 `fillKeyEvent`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 保留 C++ 的語意：
//! - 修飾鍵按下或放開只更新修飾鍵狀態，不送事件；兩側 Ctrl 都放開時送 `KeyUp(Ctrl)`。
//! - 文字輸入開啟時，一般按鍵先送 `KeyDown(鍵碼)`，再送 `KeyDown(Text)`（SDL 的 KEYDOWN 與 TEXTINPUT 順序）。
//! - 滑鼠座標換算成畫布座標並夾在畫布內。

use fs_engine::io::keys::{Key, KeyCode, key_mod, mouse_button};
use fs_engine::system::Event;
use winit::event::{ElementState, Ime, KeyEvent, MouseButton};
use winit::keyboard::{Key as WKey, KeyCode as PKey, NamedKey, PhysicalKey};

use crate::viewport::Layout;

/// 輸入狀態：修飾鍵、按住的字母鍵、滑鼠、文字輸入。
#[derive(Debug, Default)]
pub struct InputState {
    pub key_mods: i32,
    /// 以實體鍵位記錄按住的 A..Z，對應 C++ `isKeyDown` 讀 scancode。
    pub letters_down: [bool; 26],
    /// 視窗座標（實體像素）。
    pub window_mouse: (f64, f64),
    /// 畫布座標，對應 C++ `cursor_x_`、`cursor_y_`。
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub buttons: u32,
    pub text_enabled: bool,
    /// IME 啟用中：文字改由 `Ime::Commit` 提供，忽略按鍵附帶的文字，避免重複。
    pub ime_active: bool,
    pub relative: bool,
    pub last_rel: (f32, f32),
}

fn modifier_bit(k: PhysicalKey) -> Option<i32> {
    match k {
        PhysicalKey::Code(PKey::ShiftLeft) => Some(key_mod::LSHIFT),
        PhysicalKey::Code(PKey::ShiftRight) => Some(key_mod::RSHIFT),
        PhysicalKey::Code(PKey::ControlLeft) => Some(key_mod::LCTRL),
        PhysicalKey::Code(PKey::ControlRight) => Some(key_mod::RCTRL),
        PhysicalKey::Code(PKey::AltLeft) => Some(key_mod::LALT),
        PhysicalKey::Code(PKey::AltRight) => Some(key_mod::RALT),
        _ => None,
    }
}

fn physical_letter(k: PhysicalKey) -> Option<usize> {
    use PKey::*;
    const L: [PKey; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS,
        KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    match k {
        PhysicalKey::Code(c) => L.iter().position(|&x| x == c),
        PhysicalKey::Unidentified(_) => None,
    }
}

/// 對應 `fillKeyEvent` 的鍵碼對照。字母依鍵盤配置（SDL keysym.sym），數字鍵盤的 +／− 依實體鍵位。
pub fn map_key(ev: &KeyEvent) -> KeyCode {
    match ev.physical_key {
        PhysicalKey::Code(PKey::NumpadAdd) => return KeyCode::Plus,
        PhysicalKey::Code(PKey::NumpadSubtract) => return KeyCode::Minus,
        _ => {}
    }
    match &ev.logical_key {
        WKey::Named(n) => match n {
            NamedKey::Escape => KeyCode::Escape,
            NamedKey::Backspace => KeyCode::Backspace,
            NamedKey::Space => KeyCode::Space,
            NamedKey::Enter => KeyCode::Return,
            NamedKey::Delete => KeyCode::Delete,
            NamedKey::ArrowUp => KeyCode::Up,
            NamedKey::ArrowDown => KeyCode::Down,
            NamedKey::ArrowRight => KeyCode::Right,
            NamedKey::ArrowLeft => KeyCode::Left,
            NamedKey::Insert => KeyCode::Insert,
            NamedKey::Home => KeyCode::Home,
            NamedKey::End => KeyCode::End,
            NamedKey::PageUp => KeyCode::PageUp,
            NamedKey::PageDown => KeyCode::PageDown,
            NamedKey::Tab => KeyCode::Tab,
            NamedKey::F1 => KeyCode::F1,
            NamedKey::F2 => KeyCode::F2,
            NamedKey::F3 => KeyCode::F3,
            NamedKey::F4 => KeyCode::F4,
            NamedKey::F5 => KeyCode::F5,
            NamedKey::F6 => KeyCode::F6,
            NamedKey::F7 => KeyCode::F7,
            NamedKey::F8 => KeyCode::F8,
            NamedKey::F9 => KeyCode::F9,
            NamedKey::F10 => KeyCode::F10,
            NamedKey::F11 => KeyCode::F11,
            NamedKey::F12 => KeyCode::F12,
            _ => KeyCode::Unknown,
        },
        WKey::Character(s) => {
            let mut it = s.chars();
            match (it.next(), it.next()) {
                (Some(c), None) => KeyCode::letter(c).or_else(|| KeyCode::digit(c)).unwrap_or(KeyCode::Unknown),
                _ => KeyCode::Unknown,
            }
        }
        _ => KeyCode::Unknown,
    }
}

impl InputState {
    /// 處理鍵盤事件，產生 0 到多個引擎事件。
    pub fn on_keyboard(&mut self, ev: &KeyEvent, out: &mut Vec<Event>) {
        if let Some(l) = physical_letter(ev.physical_key) {
            self.letters_down[l] = ev.state == ElementState::Pressed;
        }
        if let Some(bit) = modifier_bit(ev.physical_key) {
            match ev.state {
                ElementState::Pressed => self.key_mods |= bit,
                ElementState::Released => {
                    self.key_mods &= !bit;
                    if bit & key_mod::CTRL != 0 && self.key_mods & key_mod::CTRL == 0 {
                        out.push(Event::KeyUp { key: Key::code(KeyCode::Ctrl), key_mods: self.key_mods });
                    }
                }
            }
            return;
        }
        let code = map_key(ev);
        match ev.state {
            ElementState::Pressed => {
                out.push(Event::KeyDown { key: Key::code(code), key_mods: self.key_mods });
                if self.text_enabled
                    && !self.ime_active
                    && let Some(text) = &ev.text
                {
                    for c in text.chars().filter(|c| !c.is_control()) {
                        out.push(Event::KeyDown { key: Key::text(c as u32), key_mods: self.key_mods });
                    }
                }
            }
            ElementState::Released => {
                out.push(Event::KeyUp { key: Key::code(code), key_mods: self.key_mods });
            }
        }
    }

    /// 處理 IME 事件。C++ 版只取 SDL_TEXTINPUT 的第一個字；Rust 版逐字送出，
    /// 以免中文輸入法一次提交多字時被截斷（登記於 known-differences）。
    pub fn on_ime(&mut self, ime: &Ime, out: &mut Vec<Event>) {
        match ime {
            Ime::Enabled => self.ime_active = true,
            Ime::Disabled => self.ime_active = false,
            Ime::Preedit(..) => {}
            Ime::Commit(s) => {
                if self.text_enabled {
                    for c in s.chars().filter(|c| !c.is_control()) {
                        out.push(Event::KeyDown { key: Key::text(c as u32), key_mods: self.key_mods });
                    }
                }
            }
        }
    }

    /// 處理游標移動（非相對模式）。
    pub fn on_cursor_moved(&mut self, x: f64, y: f64, layout: &Layout, out: &mut Vec<Event>) {
        self.window_mouse = (x, y);
        if self.relative {
            return;
        }
        let (gx, gy) = layout.window_to_game(x as i32, y as i32);
        self.cursor_x = gx;
        self.cursor_y = gy;
        out.push(Event::MouseMotion { x: gx, y: gy, state: self.buttons, key_mods: self.key_mods });
    }

    /// 相對滑鼠模式的位移，對應 C++ 在 relative mode 回報「畫布中心 + 縮放後位移」。
    pub fn on_raw_motion(&mut self, dx: f64, dy: f64, layout: &Layout, out: &mut Vec<Event>) {
        if !self.relative {
            return;
        }
        let v = layout.viewport;
        let sx = if v.w > 0 { layout.game_w as f32 / v.w as f32 } else { 1.0 };
        let sy = if v.h > 0 { layout.game_h as f32 / v.h as f32 } else { 1.0 };
        self.last_rel = (dx as f32 * sx, dy as f32 * sy);
        let x = layout.game_w / 2 + self.last_rel.0 as i32;
        let y = layout.game_h / 2 + self.last_rel.1 as i32;
        out.push(Event::MouseMotion { x, y, state: self.buttons, key_mods: self.key_mods });
    }

    /// 處理滑鼠按鍵。
    pub fn on_mouse_button(&mut self, state: ElementState, button: MouseButton, layout: &Layout, out: &mut Vec<Event>) {
        let b = match button {
            MouseButton::Left => mouse_button::LEFT,
            MouseButton::Middle => mouse_button::MIDDLE,
            MouseButton::Right => mouse_button::RIGHT,
            _ => return,
        };
        let mask = 1u32 << (b - 1);
        let (gx, gy) = layout.window_to_game(self.window_mouse.0 as i32, self.window_mouse.1 as i32);
        self.cursor_y = gy;
        match state {
            ElementState::Pressed => {
                self.buttons |= mask;
                out.push(Event::MouseDown { x: gx, y: gy, button: b, key_mods: self.key_mods });
            }
            ElementState::Released => {
                self.buttons &= !mask;
                out.push(Event::MouseUp { x: gx, y: gy, button: b, key_mods: self.key_mods });
            }
        }
    }

    /// 對應 `isKeyDown`：只支援 A..Z（與 C++ 相同）。
    pub fn is_key_down(&self, key: KeyCode) -> bool {
        key.letter_index().map(|i| self.letters_down[i as usize]).unwrap_or(false)
    }
}
