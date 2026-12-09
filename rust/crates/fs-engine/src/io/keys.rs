// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/io/keys.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。

/// 遊戲用到的按鍵碼，數值與 C++ `FS_KeyCode` 相同。
///
/// 文字輸入時 [`KeyCode::Text`] 搭配 [`Key::code_point`] 傳 Unicode 碼位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum KeyCode {
    Unknown = 0,
    Escape = 1,
    Backspace = 2,
    Space = 3,
    Return = 4,
    Up = 11,
    Down = 12,
    Right = 13,
    Left = 14,
    Insert = 15,
    Home = 16,
    End = 17,
    PageUp = 18,
    PageDown = 19,
    Delete = 20,
    F1 = 21,
    F2 = 22,
    F3 = 23,
    F4 = 24,
    F5 = 25,
    F6 = 26,
    F7 = 27,
    F8 = 28,
    F9 = 29,
    F10 = 30,
    F11 = 31,
    F12 = 32,
    A = 33,
    B = 34,
    C = 35,
    D = 36,
    E = 37,
    F = 38,
    G = 39,
    H = 40,
    I = 41,
    J = 42,
    K = 43,
    L = 44,
    M = 45,
    N = 46,
    O = 47,
    P = 48,
    Q = 49,
    R = 50,
    S = 51,
    T = 52,
    U = 53,
    V = 54,
    W = 55,
    X = 56,
    Y = 57,
    Z = 58,
    Key0 = 59,
    Key1 = 60,
    Key2 = 61,
    Key3 = 62,
    Key4 = 63,
    /// C++ 未指定數值，接在 `kKeyCode_4` 之後，為 64。
    Plus = 64,
    /// C++ 未指定數值，為 65。
    Minus = 65,
    Text = 99,
    Ctrl = 100,
    Tab = 109,
}

impl KeyCode {
    /// F1..F12 依序。
    pub fn function(n: u8) -> Option<KeyCode> {
        use KeyCode::*;
        const FKEYS: [KeyCode; 12] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
        FKEYS.get(n.checked_sub(1)? as usize).copied()
    }

    /// 'a'..'z'（不分大小寫）。
    pub fn letter(c: char) -> Option<KeyCode> {
        use KeyCode::*;
        const LETTERS: [KeyCode; 26] = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() { Some(LETTERS[(c as u8 - b'a') as usize]) } else { None }
    }

    /// '0'..'4'。C++ 版只定義到 4。
    pub fn digit(c: char) -> Option<KeyCode> {
        use KeyCode::*;
        match c {
            '0' => Some(Key0),
            '1' => Some(Key1),
            '2' => Some(Key2),
            '3' => Some(Key3),
            '4' => Some(Key4),
            _ => None,
        }
    }

    /// A..Z 的字母索引（A=0）。
    pub fn letter_index(self) -> Option<u8> {
        let v = self as i32;
        if (KeyCode::A as i32..=KeyCode::Z as i32).contains(&v) { Some((v - KeyCode::A as i32) as u8) } else { None }
    }

    /// F1..F12 的序號（F1=1）。
    pub fn function_index(self) -> Option<u8> {
        let v = self as i32;
        if (KeyCode::F1 as i32..=KeyCode::F12 as i32).contains(&v) {
            Some((v - KeyCode::F1 as i32 + 1) as u8)
        } else {
            None
        }
    }

    /// 0..4 的數字值。
    pub fn digit_value(self) -> Option<u8> {
        let v = self as i32;
        if (KeyCode::Key0 as i32..=KeyCode::Key4 as i32).contains(&v) {
            Some((v - KeyCode::Key0 as i32) as u8)
        } else {
            None
        }
    }
}

/// 修飾鍵位元，數值與 C++ `FS_KeyMod` 相同。
pub mod key_mod {
    pub const NONE: i32 = 0x0000;
    pub const LSHIFT: i32 = 0x0001;
    pub const RSHIFT: i32 = 0x0002;
    pub const LCTRL: i32 = 0x0040;
    pub const RCTRL: i32 = 0x0080;
    pub const LALT: i32 = 0x0100;
    pub const RALT: i32 = 0x0200;
    pub const CTRL: i32 = LCTRL | RCTRL;
    pub const SHIFT: i32 = LSHIFT | RSHIFT;
    pub const ALT: i32 = LALT | RALT;
}

/// 一次按鍵，對應 C++ `FS_Key`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub key_code: KeyCode,
    /// `key_code == KeyCode::Text` 時為 Unicode 碼位，否則為 0。
    pub code_point: u32,
}

impl Key {
    pub const fn code(key_code: KeyCode) -> Key {
        Key { key_code, code_point: 0 }
    }
    pub const fn text(code_point: u32) -> Key {
        Key { key_code: KeyCode::Text, code_point }
    }
}

/// 滑鼠按鍵編號，與 SDL 相同（C++ 版直接沿用 SDL 的 button 值）。
pub mod mouse_button {
    pub const LEFT: u8 = 1;
    pub const MIDDLE: u8 = 2;
    pub const RIGHT: u8 = 3;
    pub const WHEEL_UP: u8 = 4;
    pub const WHEEL_DOWN: u8 = 5;
    /// 按住狀態的位元遮罩（SDL_BUTTON_LMASK 等）。
    pub const LMASK: u32 = 1 << (LEFT - 1);
    pub const MMASK: u32 = 1 << (MIDDLE - 1);
    pub const RMASK: u32 = 1 << (RIGHT - 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_match_cpp() {
        assert_eq!(KeyCode::Plus as i32, 64);
        assert_eq!(KeyCode::Minus as i32, 65);
        assert_eq!(KeyCode::letter('q'), Some(KeyCode::Q));
        assert_eq!(KeyCode::function(10), Some(KeyCode::F10));
        assert_eq!(KeyCode::Z.letter_index(), Some(25));
        assert_eq!(KeyCode::Key3.digit_value(), Some(3));
    }
}
