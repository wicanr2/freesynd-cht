// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/src/system/sdl/system_sdl.cpp` 的 `calculateGameViewport` 與
//! `windowToGame`（Copyright (C) FreeSynd 作者群，見 AUTHORS），含 `hd/1024x768` 分支的浮點填滿。

use fs_engine::common::{DisplayProfile, SCREEN_WIDTH};

/// 視窗內的矩形（實體像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 畫面配置：畫布大小與它在視窗內的呈現矩形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub game_w: i32,
    pub game_h: i32,
    pub viewport: Rect,
}

/// 依視窗大小計算畫面配置。
///
/// - `native`：戰場模式（`setNativeAspectRatio(true)`）。
/// - `scale_factor`：對應 `g_Ctx.getScaleFactor()`，0 或負數表示自動。
pub fn calculate(win_w: i32, win_h: i32, profile: DisplayProfile, native: bool, scale_factor: i32, fullscreen: bool) -> Layout {
    let win_w = win_w.max(1);
    let win_h = win_h.max(1);
    let screen_h = profile.screen_height();
    if native {
        let mut n = scale_factor;
        if n <= 0 {
            n = if fullscreen {
                (win_w / (SCREEN_WIDTH * 3 / 2)).min(win_h / (screen_h * 3 / 2))
            } else {
                2
            };
        }
        if n < 1 {
            n = 1;
        }
        let game_w = win_w / n;
        let game_h = win_h / n;
        Layout { game_w, game_h, viewport: Rect { x: 0, y: 0, w: n * game_w, h: n * game_h } }
    } else if profile == DisplayProfile::HdSmooth {
        let scale = (win_w as f32 / SCREEN_WIDTH as f32).min(win_h as f32 / screen_h as f32);
        let scaled_w = (SCREEN_WIDTH as f32 * scale) as i32;
        let scaled_h = (screen_h as f32 * scale) as i32;
        Layout {
            game_w: SCREEN_WIDTH,
            game_h: screen_h,
            viewport: Rect { x: (win_w - scaled_w) / 2, y: (win_h - scaled_h) / 2, w: scaled_w, h: scaled_h },
        }
    } else {
        // 選單：原版 320×200 在 4:3 CRT 上顯示，等於加倍座標下的 640×480。
        let target_h = SCREEN_WIDTH * 3 / 4;
        let mut n = (win_w / SCREEN_WIDTH).min(win_h / target_h);
        if n < 1 {
            n = 1;
        }
        let scaled_w = n * SCREEN_WIDTH;
        let scaled_h = n * target_h;
        Layout {
            game_w: SCREEN_WIDTH,
            game_h: screen_h,
            viewport: Rect { x: (win_w - scaled_w) / 2, y: (win_h - scaled_h) / 2, w: scaled_w, h: scaled_h },
        }
    }
}

impl Layout {
    /// 視窗座標換算成畫布座標並夾在畫布內，對應 `windowToGame`。
    pub fn window_to_game(&self, x: i32, y: i32) -> (i32, i32) {
        let v = self.viewport;
        if v.w <= 0 || v.h <= 0 {
            return (0, 0);
        }
        let gx = (x - v.x) * self.game_w / v.w;
        let gy = (y - v.y) * self.game_h / v.h;
        (gx.clamp(0, self.game_w - 1), gy.clamp(0, self.game_h - 1))
    }

    /// 畫布座標換算成視窗座標，對應 `warpMouseTo`。
    pub fn game_to_window(&self, gx: i32, gy: i32) -> (i32, i32) {
        let v = self.viewport;
        (gx * v.w / self.game_w + v.x, gy * v.h / self.game_h + v.y)
    }
}

/// 各設定檔的預設視窗大小，對應 `createWindow`。
pub fn default_window_size(profile: DisplayProfile) -> (u32, u32) {
    match profile {
        DisplayProfile::HdSmooth => (1024, 768),
        _ => ((SCREEN_WIDTH * 2) as u32, (SCREEN_WIDTH * 3 / 2) as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_menu_stretches_400_to_480() {
        let l = calculate(1280, 960, DisplayProfile::Classic, false, 0, false);
        assert_eq!((l.game_w, l.game_h), (640, 400));
        assert_eq!(l.viewport, Rect { x: 0, y: 0, w: 1280, h: 960 });
        assert_eq!(l.window_to_game(1279, 959), (639, 399));
    }

    #[test]
    fn hd_crisp_menu_is_square() {
        let l = calculate(1300, 1000, DisplayProfile::HdCrisp, false, 0, false);
        assert_eq!((l.game_w, l.game_h), (640, 480));
        assert_eq!(l.viewport, Rect { x: 10, y: 20, w: 1280, h: 960 });
    }

    #[test]
    fn hd_smooth_fills_1024x768() {
        let l = calculate(1024, 768, DisplayProfile::HdSmooth, false, 0, false);
        assert_eq!(l.viewport, Rect { x: 0, y: 0, w: 1024, h: 768 });
    }

    #[test]
    fn gameplay_native_windowed_uses_2x() {
        let l = calculate(1280, 960, DisplayProfile::HdCrisp, true, 0, false);
        assert_eq!((l.game_w, l.game_h), (640, 480));
        let l = calculate(1921, 1080, DisplayProfile::Classic, true, 0, false);
        assert_eq!((l.game_w, l.game_h), (960, 540));
        assert_eq!(l.viewport.w, 1920);
    }
}
