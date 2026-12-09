// SPDX-License-Identifier: GPL-3.0-or-later
//! 6 位元調色盤檔轉成 [`Palette`]。
//!
//! 轉換邏輯取自 FreeSynd 兩處相同的迴圈：`MenuManager::loadMenuPalette`（讀 `mselect.pal`，在
//! `engine/src/menus/menumanager.cpp`）與 `TileManager::setPalette`（讀 `hpal0?.dat`，在
//! `engine/src/gfx/tilemanager.cpp`）。選單框架還沒移植，所以 `menumanager.cpp` 的其餘內容不在這裡。

use crate::common::{Color, PALETTE_MAX_COLOR, Palette};
use crate::gfx::byte_at;

/// 6 位元調色盤檔的長度：256 色，每色 R、G、B 各一個位元組。
pub const PALETTE_FILE_SIZE: usize = PALETTE_MAX_COLOR * 3;

/// 把 6 位元色值（0 到 63）展開成 8 位元：高 6 位元左移 2，再把最高 2 位元補到最低 2 位元。
///
/// C++ 寫成 `(r << 2) | (r >> 4)`，運算在 `int` 上進行再存回 `uint8_t`，所以輸入超過 63 時只留低 8 位元。
#[inline]
pub fn expand_6bit(v: u8) -> u8 {
    (((v as u32) << 2) | ((v as u32) >> 4)) as u8
}

/// 把調色盤檔（每色三個位元組 R、G、B，6 位元色值）轉成 [`Palette`]。
///
/// - 資料不足 768 位元組時，不足的位元組讀成 0（C++ 越界讀取）。
/// - alpha 一律為 255。C++ 的 `Palette` 在這條路徑不設 alpha，`FSTextureSDL::setPalette` 再補 0xFF，
///   對拍工具（`rust/oracle/cpp/oracle_common.h` 的 `paletteRgba`）也以 0xFF 計算，兩者結果相同。
pub fn palette_from_6bit(data: &[u8]) -> Palette {
    let mut palette = [Color::BLACK; PALETTE_MAX_COLOR];
    for (i, c) in palette.iter_mut().enumerate() {
        c.r = expand_6bit(byte_at(data, i * 3));
        c.g = expand_6bit(byte_at(data, i * 3 + 1));
        c.b = expand_6bit(byte_at(data, i * 3 + 2));
    }
    palette
}

/// 對應 C++ 的 `fs_eng::Palette emptyPalette;`（未初始化的調色盤，之後會被 `setPalette` 取代）。
/// Rust 版是全黑、不透明。
pub fn empty_palette() -> Palette {
    [Color::BLACK; PALETTE_MAX_COLOR]
}

/// 調色盤轉成 RGBA 位元組（每色 4 位元組，alpha 取調色盤的值），對拍雜湊用。
pub fn palette_to_rgba_bytes(palette: &Palette) -> Vec<u8> {
    let mut out = Vec::with_capacity(PALETTE_MAX_COLOR * 4);
    for c in palette {
        out.extend_from_slice(&[c.r, c.g, c.b, c.a]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_matches_cpp_formula() {
        assert_eq!(expand_6bit(0), 0);
        assert_eq!(expand_6bit(63), 255);
        assert_eq!(expand_6bit(32), 130);
        assert_eq!(expand_6bit(1), 4);
        // 輸入超過 6 位元：高位元被 uint8_t 截掉。
        assert_eq!(expand_6bit(0xFF), ((0xFFu32 << 2 | 0xFF >> 4) & 0xFF) as u8);
        for v in 0..=255u32 {
            assert_eq!(expand_6bit(v as u8) as u32, ((v << 2) | (v >> 4)) & 0xFF);
        }
    }

    #[test]
    fn palette_conversion() {
        let mut data = vec![0u8; PALETTE_FILE_SIZE];
        data[3] = 63;
        data[4] = 32;
        data[5] = 1;
        let p = palette_from_6bit(&data);
        assert_eq!(p[0], Color::rgb(0, 0, 0));
        assert_eq!(p[1], Color::rgb(255, 130, 4));
        assert!(p.iter().all(|c| c.a == 255));
    }

    #[test]
    fn short_data_reads_as_zero() {
        let p = palette_from_6bit(&[63, 63]);
        assert_eq!(p[0], Color::rgb(255, 255, 0));
        assert_eq!(p[255], Color::rgb(0, 0, 0));
    }

    #[test]
    fn rgba_bytes() {
        let p = palette_from_6bit(&[63, 0, 0]);
        let b = palette_to_rgba_bytes(&p);
        assert_eq!(b.len(), 1024);
        assert_eq!(&b[..4], &[255, 0, 0, 255]);
    }
}
