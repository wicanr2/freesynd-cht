// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/fstexture.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/system/sdl/fstexture_sdl.cpp`。
//!
//! C++ 版把 8 位元 surface（索引像素加調色盤加 color key）轉成 SDL texture 後才能繪製，
//! 換調色盤要再呼叫一次 `loadTextureFromSurface`。Rust 版保留同樣的兩段式 API：
//! [`Texture::set_palette`] 只改 surface，[`Texture::load_texture_from_surface`] 才更新可繪製的 RGBA 內容。
//!
//! 縮放一律最近鄰，取樣點在目的像素中心，與 SDL GPU renderer 在 scale quality "0" 下的結果相同。

use crate::common::{Color, PALETTE_MAX_COLOR, Palette, Point2D};
use crate::gfx::canvas::Canvas;

/// 8 位元 surface：索引像素、調色盤、color key。
#[derive(Clone)]
struct Surface {
    pixels: Vec<u8>,
    palette: Palette,
    color_key: Option<u8>,
}

/// 可繪製的貼圖，對應 C++ `FSTexture`。
#[derive(Clone)]
pub struct Texture {
    width: i32,
    height: i32,
    surface: Option<Surface>,
    rgba: Option<Canvas>,
    color_mod: Color,
}

impl Default for Texture {
    fn default() -> Self {
        Texture::new()
    }
}

impl Texture {
    pub fn new() -> Texture {
        Texture { width: 0, height: 0, surface: None, rgba: None, color_mod: Color::WHITE }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// 對應 `createStreamingTexture`。
    pub fn create_streaming_texture(&mut self, width: i32, height: i32) -> bool {
        self.width = width;
        self.height = height;
        self.rgba = Some(Canvas::new(width, height));
        true
    }

    /// 對應 `updateStreamingTexture`：以調色盤把索引像素轉成 RGBA，alpha 取調色盤的值。
    pub fn update_streaming_texture(&mut self, pixels: &[u8], palette: &Palette) -> bool {
        let Some(canvas) = self.rgba.as_mut() else {
            return false;
        };
        let n = (self.width * self.height) as usize;
        if pixels.len() < n {
            return false;
        }
        for (dst, &idx) in canvas.pixels_mut().iter_mut().zip(pixels.iter()).take(n) {
            *dst = palette[idx as usize].to_pixel();
        }
        true
    }

    /// 對應 `createRenderTargetTexture`：建立可在上面繪圖的透明畫布。
    pub fn create_render_target_texture(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.rgba = Some(Canvas::new(width, height));
    }

    /// 取得 render target 畫布，對應 C++ 的 `setAsRenderTarget` 之後的繪圖。
    pub fn target_mut(&mut self) -> Option<&mut Canvas> {
        self.rgba.as_mut()
    }

    pub fn canvas(&self) -> Option<&Canvas> {
        self.rgba.as_ref()
    }

    /// 8 位元 surface 的索引像素（列優先，無填補）。尚未建立 surface 時為 `None`。
    /// C++ 沒有對應函式；對拍與測試用來取得送進 `create8bitsSurfaceFromData` 的內容。
    pub fn surface_pixels(&self) -> Option<&[u8]> {
        self.surface.as_ref().map(|s| s.pixels.as_slice())
    }

    /// 8 位元 surface 的 color key 索引。尚未建立 surface 時為 `None`。
    pub fn surface_color_key(&self) -> Option<u8> {
        self.surface.as_ref().and_then(|s| s.color_key)
    }

    /// 對應 `create8bitsSurfaceFromData`。調色盤初始為全黑，C++ 版同樣建立空調色盤。
    pub fn create_8bits_surface_from_data(&mut self, src: &[u8], width: i32, height: i32, color_key: u8) -> bool {
        let n = (width.max(0) * height.max(0)) as usize;
        if src.len() < n {
            return false;
        }
        self.width = width;
        self.height = height;
        self.surface = Some(Surface {
            pixels: src[..n].to_vec(),
            palette: [Color::BLACK; PALETTE_MAX_COLOR],
            color_key: Some(color_key),
        });
        true
    }

    /// 對應 `loadTextureFromSurface`：依目前調色盤與 color key 重建 RGBA 內容。
    pub fn load_texture_from_surface(&mut self) -> bool {
        let Some(s) = self.surface.as_ref() else {
            return false;
        };
        let mut c = Canvas::new(self.width, self.height);
        for (dst, &idx) in c.pixels_mut().iter_mut().zip(s.pixels.iter()) {
            *dst = if Some(idx) == s.color_key {
                0
            } else {
                let mut col = s.palette[idx as usize];
                col.a = 255;
                col.to_pixel()
            };
        }
        self.rgba = Some(c);
        true
    }

    /// 對應 `setPalette`。只改 surface；alpha 一律 0xFF（與 C++ 相同）。
    pub fn set_palette(&mut self, palette: &Palette) -> bool {
        let Some(s) = self.surface.as_mut() else {
            return false;
        };
        for (d, c) in s.palette.iter_mut().zip(palette.iter()) {
            *d = Color { a: 255, ..*c };
        }
        true
    }

    /// 對應 `setColorInPalette`。
    pub fn set_color_in_palette(&mut self, index: usize, color: Color) {
        if let Some(s) = self.surface.as_mut()
            && index < PALETTE_MAX_COLOR
        {
            s.palette[index] = color;
        }
    }

    /// 對應 `getColorFromPalette`。
    pub fn get_color_from_palette(&self, index: usize) -> Option<Color> {
        self.surface.as_ref().and_then(|s| s.palette.get(index).copied())
    }

    /// 對應 `setColorModulation`：繪製時每個色版乘上 color/255。
    pub fn set_color_modulation(&mut self, color: Color) {
        self.color_mod = color;
    }

    /// 對應 `render`：1:1 複製一塊到目的畫布。
    pub fn render(&self, dst_canvas: &mut Canvas, src: Point2D, dst: Point2D, width: i32, height: i32) {
        self.render_scaled(dst_canvas, src, width, height, dst, width, height, false);
    }

    /// 對應 `renderStretch`：整數倍放大。
    pub fn render_stretch(
        &self,
        dst_canvas: &mut Canvas,
        src: Point2D,
        dst: Point2D,
        width: i32,
        height: i32,
        ratio: i32,
    ) {
        self.render_scaled(dst_canvas, src, width, height, dst, width * ratio, height * ratio, false);
    }

    /// 對應 `renderExtended`：整數倍放大，可水平翻轉。
    pub fn render_extended(
        &self,
        dst_canvas: &mut Canvas,
        src: Point2D,
        dst: Point2D,
        width: i32,
        height: i32,
        ratio: i32,
        flipped: bool,
    ) {
        self.render_scaled(dst_canvas, src, width, height, dst, width * ratio, height * ratio, flipped);
    }

    /// 對應 `renderFullTextureStrech`：整張貼到 (0,0)，拉伸到 dest_width × dest_height。
    pub fn render_full_texture_stretch(&self, dst_canvas: &mut Canvas, dest_width: i32, dest_height: i32) {
        self.render_scaled(
            dst_canvas,
            Point2D::new(0, 0),
            self.width,
            self.height,
            Point2D::new(0, 0),
            dest_width,
            dest_height,
            false,
        );
    }

    /// 通用縮放繪製：來源矩形 (src, sw, sh) 映射到目的矩形 (dst, dw, dh)。
    /// 取樣點為目的像素中心：sx = src.x + floor((dx + 0.5) * sw / dw)。
    pub fn render_scaled(
        &self,
        dst_canvas: &mut Canvas,
        src: Point2D,
        sw: i32,
        sh: i32,
        dst: Point2D,
        dw: i32,
        dh: i32,
        flipped: bool,
    ) {
        let Some(tex) = self.rgba.as_ref() else {
            return;
        };
        if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
            return;
        }
        let m = self.color_mod;
        let modulate = m != Color::WHITE;
        let tw = tex.width();
        let th = tex.height();
        let px = tex.pixels();
        for dy in 0..dh {
            // (2*dy+1)*sh / (2*dh) 等於 floor((dy+0.5)*sh/dh)，全程整數。
            let sy = src.y + ((2 * dy + 1) * sh) / (2 * dh);
            if sy < 0 || sy >= th {
                continue;
            }
            for dx in 0..dw {
                let ox = ((2 * dx + 1) * sw) / (2 * dw);
                let sx = if flipped { src.x + sw - 1 - ox } else { src.x + ox };
                if sx < 0 || sx >= tw {
                    continue;
                }
                let mut c = Color::from_pixel(px[(sy * tw + sx) as usize]);
                if c.a == 0 {
                    continue;
                }
                if modulate {
                    c.r = modulate_channel(c.r, m.r);
                    c.g = modulate_channel(c.g, m.g);
                    c.b = modulate_channel(c.b, m.b);
                }
                dst_canvas.blend(dst.x + dx, dst.y + dy, c);
            }
        }
    }
}

/// 一個色版的色彩調變：`round(c * m / 255)`。
///
/// C++ 以 `SDL_RENDERER_ACCELERATED` 繪製，貼圖色乘上頂點色後由 GPU 轉回 8 位元，轉換時取最近整數。
/// 255 是奇數，`c * m / 255` 不會剛好落在 .5，`(c * m + 127) / 255` 就是四捨五入。
/// 例：戰場任務提示的中文字，C++ 截圖的藍色版是 40，捨去算法得 39（`rust/oracle/gameplay-pixels.sh`）。
pub(crate) fn modulate_channel(c: u8, m: u8) -> u8 {
    ((c as u32 * m as u32 + 127) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette() -> Palette {
        let mut p = [Color::BLACK; PALETTE_MAX_COLOR];
        p[1] = Color::rgb(255, 0, 0);
        p[2] = Color::rgb(0, 255, 0);
        p
    }

    #[test]
    fn modulate_channel_rounds_to_nearest() {
        // 06-gameplay-success 的任務提示：C++ 截圖藍色版是 40，捨去會得 39
        assert_eq!(modulate_channel(254, 40), 40);
        assert_eq!(modulate_channel(254, 60), 60);
        assert_eq!(modulate_channel(254, 8), 8);
        assert_eq!(modulate_channel(255, 226), 226);
        assert_eq!(modulate_channel(0, 255), 0);
        assert_eq!(modulate_channel(255, 255), 255);
        for c in 0..=255u8 {
            for m in 0..=255u8 {
                let exact = c as f64 * m as f64 / 255.0;
                assert_eq!(modulate_channel(c, m), exact.round() as u8, "{c} * {m}");
            }
        }
    }

    #[test]
    fn colorkey_and_palette_two_step() {
        let mut t = Texture::new();
        assert!(t.create_8bits_surface_from_data(&[0, 1, 2, 1], 2, 2, 0));
        t.set_palette(&palette());
        assert!(t.load_texture_from_surface());
        let mut c = Canvas::new(2, 2);
        t.render(&mut c, Point2D::new(0, 0), Point2D::new(0, 0), 2, 2);
        assert_eq!(c.get(0, 0), Some(Color::TRANSPARENT));
        assert_eq!(c.get(1, 0), Some(Color::rgb(255, 0, 0)));
        // 只換調色盤不重建，畫面不變。
        let mut p2 = palette();
        p2[1] = Color::rgb(0, 0, 255);
        t.set_palette(&p2);
        let mut c2 = Canvas::new(2, 2);
        t.render(&mut c2, Point2D::new(0, 0), Point2D::new(0, 0), 2, 2);
        assert_eq!(c2.get(1, 0), Some(Color::rgb(255, 0, 0)));
        t.load_texture_from_surface();
        t.render(&mut c2, Point2D::new(0, 0), Point2D::new(0, 0), 2, 2);
        assert_eq!(c2.get(1, 0), Some(Color::rgb(0, 0, 255)));
    }

    #[test]
    fn stretch_400_to_480_center_sampling() {
        // 5 列拉成 6 列：dy=0..5 → sy = floor((dy+0.5)*5/6) = 0,1,2,2,3,4
        let mut t = Texture::new();
        let rows: Vec<u8> = (1..=5).collect();
        t.create_8bits_surface_from_data(&rows, 1, 5, 0);
        let mut p = [Color::BLACK; PALETTE_MAX_COLOR];
        for i in 1..=5u8 {
            p[i as usize] = Color::rgb(i, 0, 0);
        }
        t.set_palette(&p);
        t.load_texture_from_surface();
        let mut c = Canvas::new(1, 6);
        t.render_full_texture_stretch(&mut c, 1, 6);
        let got: Vec<u8> = (0..6).map(|y| c.get(0, y).unwrap().r).collect();
        assert_eq!(got, [1, 2, 3, 3, 4, 5]);
    }

    #[test]
    fn flip_horizontal() {
        let mut t = Texture::new();
        t.create_8bits_surface_from_data(&[1, 2], 2, 1, 0);
        t.set_palette(&palette());
        t.load_texture_from_surface();
        let mut c = Canvas::new(2, 1);
        t.render_extended(&mut c, Point2D::new(0, 0), Point2D::new(0, 0), 2, 1, 1, true);
        assert_eq!(c.get(0, 0), Some(Color::rgb(0, 255, 0)));
        assert_eq!(c.get(1, 0), Some(Color::rgb(255, 0, 0)));
    }
}
