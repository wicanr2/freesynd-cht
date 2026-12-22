// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/enginecommon.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 版的 `kScreenHeight` 是編譯期常數：base 分支為 400，`hd/640x480` 與 `hd/1024x768` 都是 480（兩者只差視窗大小與縮放取樣）。
//! Rust 版改成啟動時設定一次的 [`DisplayProfile`]，取代三條分支。

use std::sync::OnceLock;

/// 支援的語言。0 到 4 的數值與 C++ `FS_Lang` 相同。`Japanese`、`ChineseSc` 是 Rust 自有，C++ 沒有。
///
/// `user.conf` 的 `language` 欄另有一套編號，見 [`Lang::from_conf_id`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Lang {
    English = 0,
    French = 1,
    Italian = 2,
    German = 3,
    /// 繁體中文。
    ChineseTc = 4,
    /// 日文（Rust 自有）。
    Japanese = 5,
    /// 簡體中文（Rust 自有）。
    ChineseSc = 6,
}

impl Lang {
    /// 全部語言，依 [`Lang`] 的數值排列。
    pub const ALL: [Lang; 7] =
        [Lang::English, Lang::French, Lang::Italian, Lang::German, Lang::ChineseTc, Lang::Japanese, Lang::ChineseSc];

    pub fn from_i32(v: i32) -> Option<Lang> {
        Some(match v {
            0 => Lang::English,
            1 => Lang::French,
            2 => Lang::Italian,
            3 => Lang::German,
            4 => Lang::ChineseTc,
            5 => Lang::Japanese,
            6 => Lang::ChineseSc,
            _ => return None,
        })
    }

    /// `user.conf` 的 `language` 值：1 法文、2 義大利文、3 德文、4 英文、5 繁體中文（以上同 C++），
    /// 6 日文、7 簡體中文（Rust 自有）。0 與其他值表示跟隨系統語言，回傳 `None`。
    pub fn from_conf_id(id: i32) -> Option<Lang> {
        Some(match id {
            1 => Lang::French,
            2 => Lang::Italian,
            3 => Lang::German,
            4 => Lang::English,
            5 => Lang::ChineseTc,
            6 => Lang::Japanese,
            7 => Lang::ChineseSc,
            _ => return None,
        })
    }

    /// [`from_conf_id`](Self::from_conf_id) 的反向。
    pub fn conf_id(self) -> i32 {
        match self {
            Lang::French => 1,
            Lang::Italian => 2,
            Lang::German => 3,
            Lang::English => 4,
            Lang::ChineseTc => 5,
            Lang::Japanese => 6,
            Lang::ChineseSc => 7,
        }
    }

    /// 語言檔，相對於 FreeSynd 自有資料夾。
    pub fn lang_file(self) -> &'static str {
        match self {
            Lang::English => "lang/english.lng",
            Lang::French => "lang/french.lng",
            Lang::Italian => "lang/italian.lng",
            Lang::German => "lang/german.lng",
            Lang::ChineseTc => "lang/chinese-tw.lng",
            Lang::Japanese => "lang/japanese.lng",
            Lang::ChineseSc => "lang/chinese-cn.lng",
        }
    }

    /// 以 CJK 點陣字型包繪製的語言（繁中、簡中、日文）：選單載入 [`cjk_font_files`](Self::cjk_font_files)，
    /// 非 ASCII 字走 CJK 圖集。其他語言的非 ASCII 字走原版字型的 CP437 對照。
    pub fn is_cjk(self) -> bool {
        match self {
            Lang::ChineseTc | Lang::Japanese | Lang::ChineseSc => true,
            Lang::English | Lang::French | Lang::Italian | Lang::German => false,
        }
    }

    /// CJK 字型包（16 像素、12 像素），相對於 FreeSynd 自有資料夾。字形取自 Noto Sans CJK 對應語言的字面：
    /// 繁中 TC、日文 JP、簡中 SC，同一個碼位在三種語言的字形不同（例如「直」「骨」）。
    ///
    /// 非 CJK 語言回傳繁中字型包：選單不載入它，觸控覆蓋層用它的 ASCII 字形畫英文標籤。
    pub fn cjk_font_files(self) -> (&'static str, &'static str) {
        match self {
            Lang::Japanese => ("fonts/japanese-16.fnt", "fonts/japanese-12.fnt"),
            Lang::ChineseSc => ("fonts/chinese-cn-16.fnt", "fonts/chinese-cn-12.fnt"),
            Lang::ChineseTc | Lang::English | Lang::French | Lang::Italian | Lang::German => {
                ("fonts/chinese-16.fnt", "fonts/chinese-12.fnt")
            }
        }
    }

    /// 本地化簡報的資料夾（`<資料夾>/missNN.txt`，UTF-8），相對於 FreeSynd 自有資料夾。
    /// 只有中日文有；其他語言讀原版的 `missNN.dat` 系列。
    pub fn briefing_dir(self) -> Option<&'static str> {
        match self {
            Lang::ChineseTc => Some("lang/chinese-tw"),
            Lang::Japanese => Some("lang/japanese"),
            Lang::ChineseSc => Some("lang/chinese-cn"),
            Lang::English | Lang::French | Lang::Italian | Lang::German => None,
        }
    }
}

/// 調色盤的色數。
pub const PALETTE_MAX_COLOR: usize = 256;
/// 畫布寬度（像素）。
pub const SCREEN_WIDTH: i32 = 640;
/// 原版選單版面的高度。HD 設定檔下，選單 Y 座標由此高度映射到 [`screen_height`]。
pub const LEGACY_SCREEN_HEIGHT: i32 = 400;

/// 顯示設定檔，取代 C++ 的三條分支。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayProfile {
    /// 上游原樣：640×400 畫布，顯示時拉成 4:3，整數倍縮放，最近鄰取樣。
    Classic,
    /// `hd/640x480`：640×480 畫布（方形像素），選單經 `map_y` 映射，最近鄰取樣。
    HdCrisp,
    /// `hd/1024x768`：同 HdCrisp 的 640×480 畫布，視窗預設 1024×768，填滿視窗並線性取樣。
    HdSmooth,
}

impl DisplayProfile {
    /// 選單模式的畫布高度。
    pub fn screen_height(self) -> i32 {
        match self {
            DisplayProfile::Classic => 400,
            DisplayProfile::HdCrisp | DisplayProfile::HdSmooth => 480,
        }
    }

    /// 呈現時是否用線性取樣。
    pub fn smooth(self) -> bool {
        matches!(self, DisplayProfile::HdSmooth)
    }

    /// 設定檔字串（`user.conf` 的 `display_profile`）。
    pub fn from_name(s: &str) -> Option<DisplayProfile> {
        match s.trim() {
            "classic" => Some(DisplayProfile::Classic),
            "hd" | "hd-crisp" => Some(DisplayProfile::HdCrisp),
            "hd-smooth" => Some(DisplayProfile::HdSmooth),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DisplayProfile::Classic => "classic",
            DisplayProfile::HdCrisp => "hd-crisp",
            DisplayProfile::HdSmooth => "hd-smooth",
        }
    }
}

static PROFILE: OnceLock<DisplayProfile> = OnceLock::new();

/// 啟動時設定一次顯示設定檔。重複設定會被忽略並回傳 false。
pub fn set_display_profile(p: DisplayProfile) -> bool {
    PROFILE.set(p).is_ok()
}

/// 目前的顯示設定檔。未設定時視為 [`DisplayProfile::HdCrisp`]（極道梟雄推薦版）。
pub fn display_profile() -> DisplayProfile {
    *PROFILE.get().unwrap_or(&DisplayProfile::HdCrisp)
}

/// 選單模式畫布高度，對應 C++ `kScreenHeight`。
pub fn screen_height() -> i32 {
    display_profile().screen_height()
}

/// 把原版 640×400 版面的 Y 座標映射到目前畫布高度，對應 HD 分支的 `Menu::mapY`。
/// Classic 設定檔下為恆等映射。
pub fn map_y(y: i32) -> i32 {
    let h = screen_height();
    if h == LEGACY_SCREEN_HEIGHT { y } else { y * h / LEGACY_SCREEN_HEIGHT }
}

/// 顏色，對應 C++ `FSColor`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);

    /// 打包成畫布像素（記憶體順序 R、G、B、A，可直接上傳成 `Rgba8Unorm`）。
    #[inline]
    pub const fn to_pixel(self) -> u32 {
        u32::from_le_bytes([self.r, self.g, self.b, self.a])
    }

    #[inline]
    pub const fn from_pixel(p: u32) -> Color {
        let b = p.to_le_bytes();
        Color { r: b[0], g: b[1], b: b[2], a: b[3] }
    }
}

/// 256 色調色盤，對應 C++ `Palette`。
pub type Palette = [Color; PALETTE_MAX_COLOR];

/// 選單調色盤的常用色索引，對應 C++ `PaletteMenuColorIndex`。
pub mod menu_color {
    pub const BROWN: u8 = 5;
    pub const RED: u8 = 6;
    pub const BLUE_GREY: u8 = 7;
    pub const GREY: u8 = 10;
    pub const ORANGE: u8 = 14;
    pub const LIGHT_ORANGE: u8 = 3;
    pub const YELLOW: u8 = 11;
    pub const WHITE_BLUE: u8 = 12;
    pub const LIGHT_BROWN: u8 = 13;
    pub const DARK_BLUE: u8 = 15;
    pub const DARK_GREEN: u8 = 16;
    pub const LIGHT_GREEN: u8 = 252;
    pub const WHITE: u8 = 204;
}

/// 遊戲調色盤的常用色索引，對應 C++ `PaletteGameColorIndex`。
pub mod game_color {
    pub const BLACK: u8 = 0;
    pub const LIGHT_GREEN: u8 = 3;
    pub const LIGHT_GREY: u8 = 4;
    pub const DARK_BROWN: u8 = 5;
    pub const DARK_RED: u8 = 6;
    pub const BLUE_GREY: u8 = 7;
    pub const YELLOW: u8 = 11;
    pub const WHITE: u8 = 12;
    pub const LIGHT_BROWN: u8 = 13;
    pub const LIGHT_RED: u8 = 14;
    pub const BLUE: u8 = 15;
}

/// 二維整數點，對應 C++ `Point2D`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Point2D {
    pub x: i32,
    pub y: i32,
}

impl Point2D {
    pub const fn new(x: i32, y: i32) -> Point2D {
        Point2D { x, y }
    }
    pub const fn add(self, offset_x: i32, offset_y: i32) -> Point2D {
        Point2D { x: self.x + offset_x, y: self.y + offset_y }
    }
}

/// 初始化失敗，對應 C++ `InitializationFailedException`。
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct InitializationFailed(pub String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_roundtrip() {
        let c = Color::rgba(1, 2, 3, 4);
        assert_eq!(Color::from_pixel(c.to_pixel()), c);
        assert_eq!(c.to_pixel().to_le_bytes(), [1, 2, 3, 4]);
    }

    #[test]
    fn lang_ids_round_trip() {
        for l in Lang::ALL {
            assert_eq!(Lang::from_i32(l as i32), Some(l));
            assert_eq!(Lang::from_conf_id(l.conf_id()), Some(l));
        }
        // 0 到 5 與 C++ 相同，6、7 是 Rust 自有
        let ids: Vec<_> = (0..=8).map(Lang::from_conf_id).collect();
        assert_eq!(
            ids,
            [
                None,
                Some(Lang::French),
                Some(Lang::Italian),
                Some(Lang::German),
                Some(Lang::English),
                Some(Lang::ChineseTc),
                Some(Lang::Japanese),
                Some(Lang::ChineseSc),
                None
            ]
        );
        let cjk: Vec<_> = Lang::ALL.into_iter().filter(|l| l.is_cjk()).collect();
        assert_eq!(cjk, [Lang::ChineseTc, Lang::Japanese, Lang::ChineseSc]);
        assert!(cjk.iter().all(|l| l.briefing_dir().is_some()));
    }

    #[test]
    fn map_y_profiles() {
        assert_eq!(DisplayProfile::Classic.screen_height(), 400);
        assert_eq!(DisplayProfile::HdCrisp.screen_height(), 480);
        // 未設定時預設 HdCrisp：400 → 480。
        assert_eq!(map_y(400), 480);
        assert_eq!(map_y(100), 120);
    }
}
