// SPDX-License-Identifier: GPL-3.0-or-later
//! 邏輯畫布與繪圖基本操作。
//!
//! 對應 C++ 版 `SystemSDL` 的繪圖函式（`drawPoint`、`drawHLine`、`drawRect`…）與
//! `setViewport`／`resetViewport`。C++ 版畫在 SDL render target 上，Rust 版畫在記憶體中的
//! RGBA8 畫布，平台層每幀把它上傳顯示。

use crate::common::{Color, Point2D};

/// 繪圖區（viewport）：繪圖座標以 `(x, y)` 為原點，並裁切在 `w × h` 之內。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// RGBA8 畫布。像素以 [`Color::to_pixel`] 打包，記憶體順序 R、G、B、A。
#[derive(Clone)]
pub struct Canvas {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
    viewport: Viewport,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Canvas")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("viewport", &self.viewport)
            .finish()
    }
}

impl Canvas {
    /// 建立全透明畫布。
    pub fn new(width: i32, height: i32) -> Canvas {
        let width = width.max(1);
        let height = height.max(1);
        Canvas {
            width,
            height,
            pixels: vec![0; (width * height) as usize],
            viewport: Viewport { x: 0, y: 0, w: width, h: height },
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// 改變大小並清成黑色不透明。viewport 重設為整張。
    pub fn resize(&mut self, width: i32, height: i32) {
        let width = width.max(1);
        let height = height.max(1);
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.pixels = vec![0; (width * height) as usize];
        }
        self.viewport = Viewport { x: 0, y: 0, w: width, h: height };
    }

    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }

    /// 以位元組檢視像素（RGBA8），供上傳或存 PNG。
    pub fn as_rgba_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.pixels)
    }

    /// 清成指定顏色（忽略 viewport），對應 `clearScreen`。
    pub fn clear(&mut self, c: Color) {
        let p = c.to_pixel();
        self.pixels.fill(p);
    }

    /// 設定繪圖區，對應 `setViewport`。超出畫布的部分會被裁掉。
    pub fn set_viewport(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.viewport = Viewport { x, y, w: w.max(0), h: h.max(0) };
    }

    /// 繪圖區恢復成整張，對應 `resetViewport`。
    pub fn reset_viewport(&mut self) {
        self.viewport = Viewport { x: 0, y: 0, w: self.width, h: self.height };
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// 繪圖區內的裁切矩形，換算成畫布絕對座標：(x0, y0, x1, y1)，右下不含。
    #[inline]
    fn clip(&self) -> (i32, i32, i32, i32) {
        let v = self.viewport;
        let x0 = v.x.max(0);
        let y0 = v.y.max(0);
        let x1 = (v.x + v.w).min(self.width);
        let y1 = (v.y + v.h).min(self.height);
        (x0, y0, x1, y1)
    }

    /// 讀取畫布絕對座標的像素；超出範圍回傳 None。
    pub fn get(&self, x: i32, y: i32) -> Option<Color> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        Some(Color::from_pixel(self.pixels[(y * self.width + x) as usize]))
    }

    /// 在繪圖區座標 (x, y) 寫入一個像素（已裁切，不混色）。
    #[inline]
    pub fn put(&mut self, x: i32, y: i32, c: Color) {
        let ax = x + self.viewport.x;
        let ay = y + self.viewport.y;
        let (x0, y0, x1, y1) = self.clip();
        if ax < x0 || ay < y0 || ax >= x1 || ay >= y1 {
            return;
        }
        self.pixels[(ay * self.width + ax) as usize] = c.to_pixel();
    }

    /// 在繪圖區座標 (x, y) 以 alpha 混色寫入（SDL_BLENDMODE_BLEND）。
    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: Color) {
        if c.a == 0 {
            return;
        }
        if c.a == 255 {
            self.put(x, y, c);
            return;
        }
        let ax = x + self.viewport.x;
        let ay = y + self.viewport.y;
        let (x0, y0, x1, y1) = self.clip();
        if ax < x0 || ay < y0 || ax >= x1 || ay >= y1 {
            return;
        }
        let idx = (ay * self.width + ax) as usize;
        let d = Color::from_pixel(self.pixels[idx]);
        let a = c.a as u32;
        let ia = 255 - a;
        let mix = |s: u8, d: u8| ((s as u32 * a + d as u32 * ia + 127) / 255) as u8;
        let out = Color {
            r: mix(c.r, d.r),
            g: mix(c.g, d.g),
            b: mix(c.b, d.b),
            a: (a + (d.a as u32 * ia + 127) / 255).min(255) as u8,
        };
        self.pixels[idx] = out.to_pixel();
    }

    /// 對應 `drawPoint`。
    pub fn draw_point(&mut self, p: Point2D, c: Color) {
        self.blend(p.x, p.y, c);
    }

    /// 對應 `drawHLine`：`SDL_RenderDrawLine(x, y, x + length, y)`，兩端點都畫，共 `length + 1` 個像素。
    /// `length` 為負時往左畫。
    pub fn draw_hline(&mut self, start: Point2D, length: i32, c: Color) {
        for i in length.min(0)..=length.max(0) {
            self.blend(start.x + i, start.y, c);
        }
    }

    /// 對應 `drawVLine`：`SDL_RenderDrawLine(x, y, x, y + length)`，兩端點都畫，共 `length + 1` 個像素。
    /// `length` 為負時往上畫。
    pub fn draw_vline(&mut self, start: Point2D, length: i32, c: Color) {
        for i in length.min(0)..=length.max(0) {
            self.blend(start.x, start.y + i, c);
        }
    }

    /// 從 start 向右畫恰好 `n` 個像素（外框與虛線用）。
    fn span_h(&mut self, start: Point2D, n: i32, c: Color) {
        for i in 0..n.max(0) {
            self.blend(start.x + i, start.y, c);
        }
    }

    /// 從 start 向下畫恰好 `n` 個像素（外框與虛線用）。
    fn span_v(&mut self, start: Point2D, n: i32, c: Color) {
        for i in 0..n.max(0) {
            self.blend(start.x, start.y + i, c);
        }
    }

    /// 對應 `drawDashedHLine`，見 [`dash_segments`]。
    pub fn draw_dashed_hline(&mut self, start: Point2D, length: i32, dash_length: i32, dash_offset: i32, c: Color) {
        if dash_length <= 0 {
            self.span_h(start, length, c);
            return;
        }
        for (a, b) in dash_segments(length, dash_length, dash_offset) {
            for i in a.min(b)..=a.max(b) {
                self.blend(start.x + i, start.y, c);
            }
        }
    }

    /// 對應 `drawDashedVLine`，見 [`dash_segments`]。
    pub fn draw_dashed_vline(&mut self, start: Point2D, length: i32, dash_length: i32, dash_offset: i32, c: Color) {
        if dash_length <= 0 {
            self.span_v(start, length, c);
            return;
        }
        for (a, b) in dash_segments(length, dash_length, dash_offset) {
            for i in a.min(b)..=a.max(b) {
                self.blend(start.x, start.y + i, c);
            }
        }
    }

    /// 對應 `drawLine`：Bresenham，含兩端點。
    pub fn draw_line(&mut self, start: Point2D, end: Point2D, c: Color) {
        let (mut x0, mut y0) = (start.x, start.y);
        let (x1, y1) = (end.x, end.y);
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.blend(x0, y0, c);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    /// 對應 `drawRect`：外框。
    pub fn draw_rect(&mut self, pos: Point2D, width: i32, height: i32, c: Color) {
        if width <= 0 || height <= 0 {
            return;
        }
        self.span_h(pos, width, c);
        self.span_h(pos.add(0, height - 1), width, c);
        if height > 2 {
            self.span_v(pos.add(0, 1), height - 2, c);
            self.span_v(pos.add(width - 1, 1), height - 2, c);
        }
    }

    /// 對應 `drawFillRect`。
    pub fn draw_fill_rect(&mut self, pos: Point2D, width: i32, height: i32, c: Color) {
        if width <= 0 || height <= 0 {
            return;
        }
        if c.a == 255 {
            let ax0 = pos.x + self.viewport.x;
            let ay0 = pos.y + self.viewport.y;
            let (cx0, cy0, cx1, cy1) = self.clip();
            let x0 = ax0.max(cx0);
            let y0 = ay0.max(cy0);
            let x1 = (ax0 + width).min(cx1);
            let y1 = (ay0 + height).min(cy1);
            if x0 >= x1 || y0 >= y1 {
                return;
            }
            let p = c.to_pixel();
            for y in y0..y1 {
                let row = (y * self.width) as usize;
                self.pixels[row + x0 as usize..row + x1 as usize].fill(p);
            }
        } else {
            for y in 0..height {
                for x in 0..width {
                    self.blend(pos.x + x, pos.y + y, c);
                }
            }
        }
    }

    /// 把另一張畫布的一塊複製（alpha 混色）到本畫布繪圖區座標 dst。
    pub fn blit(&mut self, src: &Canvas, src_pos: Point2D, dst: Point2D, w: i32, h: i32) {
        for y in 0..h {
            let sy = src_pos.y + y;
            if sy < 0 || sy >= src.height {
                continue;
            }
            for x in 0..w {
                let sx = src_pos.x + x;
                if sx < 0 || sx >= src.width {
                    continue;
                }
                let c = Color::from_pixel(src.pixels[(sy * src.width + sx) as usize]);
                self.blend(dst.x + x, dst.y + y, c);
            }
        }
    }

    /// 存成 PNG（除錯與對拍用）。
    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        let file = std::fs::File::create(path)?;
        let w = std::io::BufWriter::new(file);
        let mut enc = png::Encoder::new(w, self.width as u32, self.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(std::io::Error::other)?;
        writer.write_image_data(self.as_rgba_bytes()).map_err(std::io::Error::other)?;
        Ok(())
    }
}

/// 虛線各段的起點與終點（相對線的起點，兩端都含），照 C++ `SystemSDL::drawDashedHLine`／`drawDashedVLine`：
///
/// - 相位取 `dash_offset % (2 * dash_length)`（C++ 的餘數，負值保留）。
/// - 第一段：相位不超過 `dash_length` 時為 `[0, 相位]`，否則為 `[相位 - dash_length, 相位]`。
/// - 之後每段從上一段終點加 `dash_length` 起，到起點加 `dash_length` 為止（超過線尾就截到線尾）；
///   上一段終點加 `dash_length` 超過線尾時停止，最多再畫 100 段。
///
/// 每段由 `SDL_RenderDrawLine` 畫，兩端都含，所以一段是 `dash_length + 1` 像素、間隔 `dash_length - 1` 像素。
/// 線尾 `length` 本身也可能畫到（C++ 同樣如此）。
pub fn dash_segments(length: i32, dash_length: i32, dash_offset: i32) -> Vec<(i32, i32)> {
    let off = dash_offset % (2 * dash_length);
    let (mut seg_start, mut seg_end) = if off <= dash_length { (0, off) } else { (off - dash_length, off) };
    let mut out = vec![(seg_start, seg_end)];
    let mut distance_done = off;
    let mut i = 0;
    while distance_done < length && i < 100 {
        if seg_end + dash_length > length {
            break;
        }
        seg_start = seg_end + dash_length;
        seg_end = (seg_start + dash_length).min(length);
        out.push((seg_start, seg_end));
        distance_done += dash_length + (seg_end - seg_start);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_offsets_and_clips() {
        let mut c = Canvas::new(10, 10);
        c.set_viewport(2, 3, 4, 4);
        c.draw_fill_rect(Point2D::new(-1, -1), 20, 20, Color::WHITE);
        assert_eq!(c.get(1, 3), Some(Color::TRANSPARENT));
        assert_eq!(c.get(2, 3), Some(Color::WHITE));
        assert_eq!(c.get(5, 6), Some(Color::WHITE));
        assert_eq!(c.get(6, 6), Some(Color::TRANSPARENT));
    }

    #[test]
    fn hline_vline_include_both_ends() {
        // SDL_RenderDrawLine 畫兩端點：長度 3 是 4 個像素
        let mut c = Canvas::new(8, 8);
        c.draw_hline(Point2D::new(1, 1), 3, Color::WHITE);
        assert_eq!((0..8).filter(|&x| c.get(x, 1) == Some(Color::WHITE)).count(), 4);
        assert_eq!(c.get(4, 1), Some(Color::WHITE));
        assert_eq!(c.get(5, 1), Some(Color::TRANSPARENT));
        c.draw_vline(Point2D::new(6, 2), 2, Color::WHITE);
        assert_eq!((0..8).filter(|&y| c.get(6, y) == Some(Color::WHITE)).count(), 3);
        // 負長度往回畫
        c.draw_vline(Point2D::new(0, 7), -1, Color::WHITE);
        assert_eq!(c.get(0, 6), Some(Color::WHITE));
        assert_eq!(c.get(0, 7), Some(Color::WHITE));
        // 外框維持 SDL_RenderDrawRect 的大小
        let mut r = Canvas::new(8, 8);
        r.draw_rect(Point2D::new(0, 0), 3, 3, Color::WHITE);
        assert_eq!(r.get(2, 2), Some(Color::WHITE));
        assert_eq!(r.get(3, 0), Some(Color::TRANSPARENT));
        assert_eq!(r.get(0, 3), Some(Color::TRANSPARENT));
    }

    #[test]
    fn dashed_line_phase() {
        // 相位 0：第一段只有起點一個像素，之後每段 3 像素（兩端都含）、間隔 1 像素
        let mut c = Canvas::new(8, 1);
        c.draw_dashed_hline(Point2D::new(0, 0), 8, 2, 0, Color::WHITE);
        let on: Vec<bool> = (0..8).map(|x| c.get(x, 0).unwrap().a == 255).collect();
        assert_eq!(on, [true, false, true, true, true, false, true, true]);
        assert_eq!(dash_segments(8, 2, 0), [(0, 0), (2, 4), (6, 8)]);
    }

    #[test]
    fn dash_segments_follow_cpp() {
        // 選取框的參數（線長 57 與 65、段長 8）：相位 5 從起點畫到 5，之後 [13, 21]、[29, 37]…
        assert_eq!(dash_segments(57, 8, 5), [(0, 5), (13, 21), (29, 37), (45, 53)]);
        // 相位超過段長：第一段從 相位 - 段長 起
        assert_eq!(dash_segments(20, 8, 12), [(4, 12), (20, 20)]);
        // reverseOffset = 16 時取餘數為 0
        assert_eq!(dash_segments(65, 8, 16), dash_segments(65, 8, 0));
        assert_eq!(dash_segments(65, 8, 0), [(0, 0), (8, 16), (24, 32), (40, 48), (56, 64)]);
    }

    #[test]
    fn line_endpoints() {
        let mut c = Canvas::new(5, 5);
        c.draw_line(Point2D::new(0, 0), Point2D::new(4, 4), Color::WHITE);
        for i in 0..5 {
            assert_eq!(c.get(i, i), Some(Color::WHITE));
        }
    }
}
