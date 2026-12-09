// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/logomanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/logomanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 公司 logo。`mlogos.dat` 解壓後是一串 32 × 32 的 8 位元 logo（原版有 40 個），
//! 載入時排成每排 32 個的貼圖（1024 × 64，透明色索引 254）。大 logo 不另存像素，
//! 繪製時把同一份放大兩倍。
//!
//! 與 C++ 的差異：
//! - [`LogoManager::draw`] 在 `colour_idx` 不在 0 到 7 時只記錄錯誤並返回。
//!   C++ 只擋 `colorId > kMaxColour`，`colorId == 8` 或負數時會讀陣列外。
//! - `logo_id` 超出範圍時同樣只記錄錯誤並返回（C++ 讀陣列外）。

use crate::common::{InitializationFailed, Palette, Point2D, menu_color};
use crate::gfx::canvas::Canvas;
use crate::gfx::texture::Texture;
use fs_utils::io::file::FilePaths;

/// 取自選單調色盤的 logo 底色索引，對應 C++ `g_Colours`。
pub const G_COLOURS: [u8; 8] = [
    menu_color::RED,
    menu_color::BLUE_GREY,
    menu_color::ORANGE,
    menu_color::LIGHT_ORANGE,
    menu_color::YELLOW,
    menu_color::WHITE_BLUE,
    menu_color::LIGHT_BROWN,
    menu_color::DARK_BLUE,
];

/// logo 的顏色數。
pub const MAX_COLOUR: i32 = 8;
/// 大 logo 的寬度（也是檔案中每個 logo 的邊長）。
pub const LOGO_BIG_WIDTH: i32 = 32;
/// 小 logo 的寬度。C++ 宣告了但沒有使用。
pub const LOGO_SMALL_WIDTH: i32 = 16;
/// 貼圖每一排有幾個 logo。
pub const NUM_OF_LOGOS_PER_ROW: i32 = 32;
/// 貼圖的高度。原版有 40 個 logo，用 64 像素高以湊 2 的次方。
const TEXTURE_HEIGHT: i32 = 64;
/// logo 貼圖的透明色索引。
const LOGO_COLOR_KEY: u8 = 254;

/// 管理 logo 與繪製，對應 C++ `LogoManager`。
#[derive(Default)]
pub struct LogoManager {
    number_logo: i32,
    logos_texture: Option<Texture>,
    logo_positions: Vec<Point2D>,
}

impl LogoManager {
    pub fn new() -> LogoManager {
        LogoManager::default()
    }

    /// 從 `mlogos.dat` 載入 logo。`palette` 是 logo 使用的調色盤，也就是選單調色盤。
    pub fn load_logos(&mut self, paths: &FilePaths, palette: &Palette) -> Result<(), InitializationFailed> {
        log::debug!(target: "LogoManager", "Loading logos...");
        let data = paths
            .load_original_file("mlogos.dat")
            .map_err(|_| InitializationFailed("Could not read mlogos.dat".to_string()))?;
        self.load_logos_from_data(&data, palette)
    }

    /// 從記憶體中的 logo 像素載入（每個 logo 32 × 32 位元組）。
    pub fn load_logos_from_data(&mut self, data: &[u8], palette: &Palette) -> Result<(), InitializationFailed> {
        self.number_logo = (data.len() / (LOGO_BIG_WIDTH * LOGO_BIG_WIDTH) as usize) as i32;

        // 全部 logo 先放進暫存緩衝區，再複製進貼圖。只用大 logo，縮放交給繪製。
        let texture_width = NUM_OF_LOGOS_PER_ROW * LOGO_BIG_WIDTH;
        let mut logos_buffer = vec![0u8; (texture_width * texture_width) as usize];
        self.copy_logos_pixels_to_buffer(data, &mut logos_buffer);

        let mut tex = Texture::new();
        let res = tex.create_8bits_surface_from_data(&logos_buffer, texture_width, TEXTURE_HEIGHT, LOGO_COLOR_KEY);
        if !res {
            return Err(InitializationFailed("Could not create logo texture".to_string()));
        }
        if !tex.set_palette(palette) {
            return Err(InitializationFailed("Could not set palette".to_string()));
        }
        if !tex.load_texture_from_surface() {
            return Err(InitializationFailed("Could not load texture".to_string()));
        }
        self.logos_texture = Some(tex);

        log::debug!(target: "LogoManager", "{} logos loaded", self.number_logo);
        Ok(())
    }

    /// 把每個 logo 複製到緩衝區（每排 32 個），並記下位置。
    fn copy_logos_pixels_to_buffer(&mut self, big_logos_data: &[u8], logos_buffer: &mut [u8]) {
        self.logo_positions.clear();
        let w = LOGO_BIG_WIDTH as usize;
        let per_row = NUM_OF_LOGOS_PER_ROW as usize;
        for i in 0..self.number_logo as usize {
            // 目的 surface 中的座標
            let row = i / per_row;
            let col = i - row * per_row;

            // logo 左上角在目的 surface 中的位置
            let logo_offset_dest = col * w + row * per_row * w * w;
            let logo_offset_src = i * w * w;

            // 逐列複製。排不進緩衝區的 logo（超過 32 排）略過，只是不能畫。
            for j in 0..w {
                let d = logo_offset_dest + j * w * per_row;
                let s = logo_offset_src + j * w;
                if d + w <= logos_buffer.len() {
                    logos_buffer[d..d + w].copy_from_slice(&big_logos_data[s..s + w]);
                }
            }

            self.logo_positions.push(Point2D::new((col * w) as i32, (row * w) as i32));
        }
    }

    /// 取得顏色編號對應的調色盤索引。編號不在 0 到 7 時當成 0。
    pub fn get_color_at_index(&self, colour_idx: i32) -> u8 {
        let idx = if !(0..MAX_COLOUR).contains(&colour_idx) { 0 } else { colour_idx };
        G_COLOURS[idx as usize]
    }

    /// logo 的數量。
    pub fn num_logos(&self) -> i32 {
        self.number_logo
    }

    /// 在 `pos` 畫 logo，底色由 `colour_idx` 決定。`big` 為真時畫成 64 × 64，否則 32 × 32。
    /// 先畫底色矩形，再在上面畫 logo。
    pub fn draw(&self, canvas: &mut Canvas, pos: Point2D, logo_id: i32, colour_idx: i32, big: bool) {
        let color = if (0..MAX_COLOUR).contains(&colour_idx) {
            self.logos_texture.as_ref().and_then(|t| t.get_color_from_palette(G_COLOURS[colour_idx as usize] as usize))
        } else {
            None
        };
        let Some(color) = color else {
            log::error!(target: "LogoManager", "Could not get color at index {colour_idx}");
            return;
        };
        let (Some(tex), Some(&logo_pos)) =
            (self.logos_texture.as_ref(), usize::try_from(logo_id).ok().and_then(|i| self.logo_positions.get(i)))
        else {
            log::error!(target: "LogoManager", "Logo {logo_id} is not loaded");
            return;
        };
        if big {
            canvas.draw_fill_rect(pos, LOGO_BIG_WIDTH * 2, LOGO_BIG_WIDTH * 2, color);
            tex.render_stretch(canvas, logo_pos, pos, LOGO_BIG_WIDTH, LOGO_BIG_WIDTH, 2);
        } else {
            canvas.draw_fill_rect(pos, LOGO_BIG_WIDTH, LOGO_BIG_WIDTH, color);
            tex.render(canvas, logo_pos, pos, LOGO_BIG_WIDTH, LOGO_BIG_WIDTH);
        }
    }

    /// 貼圖，尚未載入時為 `None`。
    pub fn texture(&self) -> Option<&Texture> {
        self.logos_texture.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::Color;
    use crate::gfx::testutil::test_palette;

    fn logo_data(n: usize) -> Vec<u8> {
        let mut d = Vec::new();
        for i in 0..n {
            for p in 0..1024usize {
                // 每個 logo 填 (i + 20)；(0,0) 設成透明色 254，(31,31) 設成 100 + i。
                d.push(match p {
                    0 => 254,
                    1023 => (100 + i) as u8,
                    _ => (i + 20) as u8,
                });
            }
        }
        d
    }

    #[test]
    fn colour_table_matches_menu_palette_indexes() {
        assert_eq!(G_COLOURS, [6, 7, 14, 3, 11, 12, 13, 15]);
        let m = LogoManager::new();
        assert_eq!(m.get_color_at_index(0), 6);
        assert_eq!(m.get_color_at_index(7), 15);
        assert_eq!(m.get_color_at_index(8), 6);
        assert_eq!(m.get_color_at_index(-3), 6);
    }

    #[test]
    fn load_positions_and_pixels() {
        let mut m = LogoManager::new();
        m.load_logos_from_data(&logo_data(40), &test_palette()).unwrap();
        assert_eq!(m.num_logos(), 40);
        let px = m.texture().unwrap().surface_pixels().unwrap();
        // 貼圖 1024 × 64；logo 33 在第 1 排第 1 欄：(32, 32)
        assert_eq!(px.len(), 1024 * 64);
        assert_eq!(px[32 * 1024 + 32 + 5], 33 + 20);
        assert_eq!(px[(32 + 31) * 1024 + 32 + 31], 100 + 33);
        assert_eq!(m.texture().unwrap().surface_color_key(), Some(254));
    }

    #[test]
    fn draw_small_and_big() {
        let mut m = LogoManager::new();
        let mut pal = test_palette();
        pal[6] = Color::rgb(10, 20, 30);
        pal[25] = Color::rgb(200, 0, 0); // logo 5 的像素 (5 + 20)
        pal[105] = Color::rgb(0, 200, 0); // logo 5 的 (31,31)
        m.load_logos_from_data(&logo_data(40), &pal).unwrap();

        let mut c = Canvas::new(100, 100);
        m.draw(&mut c, Point2D::new(10, 10), 5, 0, false);
        // (0,0) 是透明色，露出底色
        assert_eq!(c.get(10, 10), Some(Color::rgb(10, 20, 30)));
        assert_eq!(c.get(11, 10), Some(Color::rgb(200, 0, 0)));
        assert_eq!(c.get(10 + 31, 10 + 31), Some(Color::rgb(0, 200, 0)));
        assert_eq!(c.get(10 + 32, 10), Some(Color::TRANSPARENT));

        let mut c = Canvas::new(100, 100);
        m.draw(&mut c, Point2D::new(0, 0), 5, 0, true);
        assert_eq!(c.get(0, 0), Some(Color::rgb(10, 20, 30)));
        assert_eq!(c.get(1, 1), Some(Color::rgb(10, 20, 30)));
        assert_eq!(c.get(2, 0), Some(Color::rgb(200, 0, 0)));
        assert_eq!(c.get(63, 63), Some(Color::rgb(0, 200, 0)));
        assert_eq!(c.get(64, 0), Some(Color::TRANSPARENT));
    }

    #[test]
    fn draw_with_bad_arguments_does_nothing() {
        let mut m = LogoManager::new();
        let mut c = Canvas::new(40, 40);
        m.draw(&mut c, Point2D::new(0, 0), 0, 0, false); // 尚未載入
        m.load_logos_from_data(&logo_data(3), &test_palette()).unwrap();
        m.draw(&mut c, Point2D::new(0, 0), 3, 0, false); // logo 不存在
        m.draw(&mut c, Point2D::new(0, 0), -1, 0, false);
        m.draw(&mut c, Point2D::new(0, 0), 0, 8, false); // 顏色超出
        m.draw(&mut c, Point2D::new(0, 0), 0, -1, false);
        assert!(c.pixels().iter().all(|&p| p == 0));
    }

    #[test]
    fn empty_data_loads_zero_logos() {
        let mut m = LogoManager::new();
        m.load_logos_from_data(&[], &test_palette()).unwrap();
        assert_eq!(m.num_logos(), 0);
    }
}
