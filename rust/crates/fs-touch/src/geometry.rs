// SPDX-License-Identifier: GPL-3.0-or-later
//! 座標換算（設計文件 4.1 節畫布擺放、4.4 節安全區、9.2 節換算式）。
//!
//! ```text
//! usable   = window − insets（只扣左右瀏海）
//! scale_px = min(usable.w / canvas.w, usable.h / canvas.h)      實體像素 / 邏輯像素
//! origin   = usable.origin + (usable.size − canvas.size × scale_px) / 2
//! logical  = floor((touch_px − origin) / scale_px)
//! dp       = px / dp_scale
//! ```
//!
//! 畫布以方形像素擺放。Android 呈現層要用同一個 [`Viewport::canvas_rect`] 畫畫布，觸控座標才對得上。

use crate::consts::{DOCK_MIN_BAR_DP, EDGE_GUARD_DP, PANEL_DIRECT_MIN_SCALE};
use crate::snapshot::Rect;

/// 浮點比較的容許誤差，讓剛好等於門檻的值依文件歸類（例如黑邊剛好 88 dp 算停靠）。
const EPS: f64 = 1e-9;

/// 瀏海與系統列的 inset，實體像素。翻譯層只用左右兩側（設計文件 9.2 節）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Insets {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// 實體像素的矩形，`[x, x + w) × [y, y + h)`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PxRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl PxRect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> PxRect {
        PxRect { x, y, w, h }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, p: (f64, f64)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }

    /// 以 `area` 的垂直中線鏡射（左右手對調用）。
    pub fn mirrored_in(&self, area: &PxRect) -> PxRect {
        PxRect { x: area.x + area.right() - self.right(), ..*self }
    }
}

/// 視窗、安全區與畫布的對應。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub window: (u32, u32),
    pub insets: Insets,
    /// 實體像素 / dp，即 `Window::scale_factor()`。
    pub dp_scale: f64,
    pub canvas: (u16, u16),
    /// 扣掉左右 inset 的可用矩形。
    pub usable: PxRect,
    /// 實體像素 / 邏輯像素。
    pub scale_px: f64,
    /// 畫布在視窗中的位置。
    pub canvas_rect: PxRect,
}

impl Viewport {
    pub fn new(window_px: (u32, u32), insets: Insets, dp_scale: f32, canvas: (u16, u16)) -> Viewport {
        let dp_scale = if dp_scale.is_finite() && dp_scale > 0.0 { dp_scale as f64 } else { 1.0 };
        let ww = window_px.0 as f64;
        let wh = window_px.1 as f64;
        let left = (insets.left as f64).min(ww);
        let right = (insets.right as f64).min(ww - left);
        let usable = PxRect::new(left, 0.0, ww - left - right, wh);
        let cw = canvas.0.max(1) as f64;
        let ch = canvas.1.max(1) as f64;
        let mut scale_px = (usable.w / cw).min(usable.h / ch);
        if scale_px.is_nan() || scale_px <= 0.0 {
            // 視窗尚未就緒（大小為 0）時避免除以 0；此時沒有觸控會落在畫布內。
            scale_px = f64::MIN_POSITIVE;
        }
        let cwp = cw * scale_px;
        let chp = ch * scale_px;
        let canvas_rect = PxRect::new(usable.x + (usable.w - cwp) / 2.0, usable.y + (usable.h - chp) / 2.0, cwp, chp);
        Viewport { window: window_px, insets, dp_scale, canvas, usable, scale_px, canvas_rect }
    }

    /// 觸控座標換成邏輯座標，保留小數。
    pub fn to_logical_f(&self, px: (f64, f64)) -> (f64, f64) {
        ((px.0 - self.canvas_rect.x) / self.scale_px, (px.1 - self.canvas_rect.y) / self.scale_px)
    }

    /// 觸控座標換成邏輯座標，向下取整，不夾。
    pub fn to_logical(&self, px: (f64, f64)) -> (i32, i32) {
        let (x, y) = self.to_logical_f(px);
        (x.floor() as i32, y.floor() as i32)
    }

    pub fn in_canvas(&self, l: (i32, i32)) -> bool {
        l.0 >= 0 && l.1 >= 0 && l.0 < self.canvas.0 as i32 && l.1 < self.canvas.1 as i32
    }

    /// 夾進 `[0, canvas.w − 1] × [0, canvas.h − 1]`。
    pub fn clamp(&self, l: (i32, i32)) -> (i32, i32) {
        (l.0.clamp(0, (self.canvas.0 as i32 - 1).max(0)), l.1.clamp(0, (self.canvas.1 as i32 - 1).max(0)))
    }

    /// 觸控座標換成夾過的邏輯座標。
    pub fn to_canvas(&self, px: (f64, f64)) -> (i32, i32) {
        self.clamp(self.to_logical(px))
    }

    /// 邏輯座標（像素左上角）換成實體像素。
    pub fn logical_to_px(&self, l: (f64, f64)) -> (f64, f64) {
        (self.canvas_rect.x + l.0 * self.scale_px, self.canvas_rect.y + l.1 * self.scale_px)
    }

    /// 邏輯像素中心的實體座標，給標記與準星用。
    pub fn pixel_center_px(&self, l: (i32, i32)) -> (f64, f64) {
        self.logical_to_px((l.0 as f64 + 0.5, l.1 as f64 + 0.5))
    }

    pub fn logical_rect_to_px(&self, r: Rect) -> PxRect {
        let (x, y) = self.logical_to_px((r.x as f64, r.y as f64));
        PxRect::new(x, y, r.w as f64 * self.scale_px, r.h as f64 * self.scale_px)
    }

    pub fn px_to_dp(&self, px: f64) -> f64 {
        px / self.dp_scale
    }

    pub fn dp_to_px(&self, dp: f64) -> f64 {
        dp * self.dp_scale
    }

    /// 邏輯長度換成 dp。
    pub fn logical_to_dp(&self, l: f64) -> f64 {
        l * self.scale_px / self.dp_scale
    }

    /// 畫布縮放，dp / 邏輯像素（設計文件 2.3、4.1 節表中的「縮放 dp/px」）。
    pub fn canvas_dp_per_px(&self) -> f64 {
        self.scale_px / self.dp_scale
    }

    /// 單側黑邊寬，實體像素。
    pub fn bar_px(&self) -> f64 {
        ((self.usable.w - self.canvas_rect.w) / 2.0).max(0.0)
    }

    pub fn bar_dp(&self) -> f64 {
        self.px_to_dp(self.bar_px())
    }

    /// 停靠模式：`bar ≥ 88 dp`（設計文件 4.2 節）。
    pub fn is_docked(&self) -> bool {
        self.bar_dp() + EPS >= DOCK_MIN_BAR_DP
    }

    /// 原版左側面板是否接受直接點：浮動模式一律接受；停靠模式要畫布縮放達 1.5 dp/px。
    pub fn panel_direct(&self) -> bool {
        !self.is_docked() || self.canvas_dp_per_px() + EPS >= PANEL_DIRECT_MIN_SCALE
    }

    /// 起點在螢幕左右邊緣 16 dp 內（設計文件 4.4 節）。量的是視窗邊緣，不是可用矩形。
    /// 這類觸控除非落在覆蓋層元件上，否則不進翻譯層。
    pub fn in_edge_guard(&self, px: (f64, f64)) -> bool {
        let g = self.dp_to_px(EDGE_GUARD_DP);
        px.0 < g || px.0 > self.window.0 as f64 - g
    }

    /// 兩點的距離，dp。
    pub fn dist_dp(&self, a: (f64, f64), b: (f64, f64)) -> f64 {
        let dx = a.0 - b.0;
        let dy = a.1 - b.1;
        self.px_to_dp((dx * dx + dy * dy).sqrt())
    }
}
