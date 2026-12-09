// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲游標。移植自 FreeSynd `engine/src/system/sdl/system_sdl.cpp` 的 `loadCursorSprites` 與
//! `use*Cursor`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。游標圖是 FreeSynd 自有的 `cursors/cursors.png`。

use fs_engine::common::{Color, Point2D};
use fs_engine::gfx::canvas::Canvas;
use fs_engine::system::CursorKind;

/// 游標格的邊長，對應 `kCursorWidth`。
pub const CURSOR_WIDTH: i32 = 24;

/// 游標圖集。
pub struct Cursors {
    sheet: Canvas,
}

/// 游標種類對應的圖集位置與熱點：(x, y, hotspot)。
pub fn cell(kind: CursorKind) -> (i32, i32, i32) {
    match kind {
        CursorKind::Menu => (0, 0, 0),
        CursorKind::Pointer => (24, 0, 0),
        CursorKind::PointerYellow => (24, 24, 0),
        CursorKind::Target => (48, 0, 10),
        CursorKind::TargetRed => (72, 0, 10),
        CursorKind::Pickup => (0, 24, 2),
    }
}

impl Cursors {
    /// 從 PNG 位元組載入。
    pub fn from_png(bytes: &[u8]) -> Result<Cursors, String> {
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("png 太大")?];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let (w, h) = (info.width as i32, info.height as i32);
        let mut sheet = Canvas::new(w, h);
        let bpp = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            other => return Err(format!("不支援的 PNG 色彩格式 {other:?}")),
        };
        if info.bit_depth != png::BitDepth::Eight {
            return Err("只支援 8 位元 PNG".into());
        }
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * bpp) as usize;
                let a = if bpp == 4 { buf[i + 3] } else { 255 };
                sheet.put(x, y, Color::rgba(buf[i], buf[i + 1], buf[i + 2], a));
            }
        }
        Ok(Cursors { sheet })
    }

    /// 在畫布座標 (x, y) 畫出游標，對應 `updateScreen` 開頭的游標繪製。
    pub fn draw(&self, canvas: &mut Canvas, kind: CursorKind, x: i32, y: i32) {
        let (cx, cy, hs) = cell(kind);
        canvas.reset_viewport();
        canvas.blit(&self.sheet, Point2D::new(cx, cy), Point2D::new(x - hs, y - hs), CURSOR_WIDTH, CURSOR_WIDTH);
    }
}
