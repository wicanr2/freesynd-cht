// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/fontmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/fontmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 管理遊戲用到的所有字型：四種大小的選單字型、戰場字型、intro 字型，以及 CJK 字形圖集。
//!
//! # 所有權
//!
//! C++ 的字型各持有 `SpriteManager*`。Rust 版由 [`FontManager`] 擁有戰場字型與 intro 字型的 sprite 集，
//! 以及兩張 CJK 圖集（16 像素與 12 像素）；選單 sprite 集由呼叫端（選單管理器）擁有，
//! 繪製與量寬時以參數傳入。字型本身只記編號與偏移（見 [`crate::gfx::font`]），
//! 所以這裡提供一組包裝函式，替每種字型配上正確的 sprite 集與 CJK 圖集。
//!
//! # 與 C++ 的差異
//!
//! - C++ 讀 `.fnt` 時，`loadGlyphSprites` 失敗會讓圖集指標變空，而字型還握著舊指標。
//!   Rust 版任何失敗都保留原本的圖集與字型綁定。
//! - 12 像素字型包缺失而退回 16 像素包時，C++ 以同一個檔案再建一張圖集給小字型使用；Rust 版照做（兩張獨立圖集）。
//! - 選單 sprite 集、戰場 sprite 集的調色盤複本與 C++ 相同：戰場字型的調色盤 `[252] = {254,254,254,255}`、`[18] = {0,0,0,0}`。
//! - `.fnt` 的檔頭檢查、數量上限（0 或超過 65536 視為失敗）與像素解碼與 C++ 相同。
//!   讀不到完整資料時回傳 `false`（C++ 以 `fread` 的回傳值判斷）。

use crate::common::{Color, InitializationFailed, Palette};
use crate::gfx::canvas::Canvas;
use crate::gfx::font::{CjkAtlasId, Font, FontRange, GameFont, MenuFont, unicode_to_cp437};
use crate::gfx::sprite_manager::{GlyphBitmap, SpriteManager};
use fs_utils::io::file::FilePaths;
use std::path::Path;

/// 字型大小。1 最小。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSize {
    /// 最小的字型。
    Size1 = 0,
    /// 一般按鈕與標籤。
    Size2 = 1,
    /// 主選單的大按鈕。
    Size3 = 2,
    /// 選單標題。
    Size4 = 3,
}

impl FontSize {
    /// 四種大小，由小到大。
    pub const ALL: [FontSize; 4] = [FontSize::Size1, FontSize::Size2, FontSize::Size3, FontSize::Size4];
}

/// 有效字元範圍，戰場字型與 SIZE_3 相同。
const GAME_FONT_CHARS: &str = "0x21-0x5a,0x80-0x90,0x93-0x9a,0xa0-0xa8";
/// 戰場字型在選單 sprite 集中的起點（與 SIZE_3 的亮組相同）。
const GAME_FONT_OFFSET: i32 = 665;
/// intro 字型的有效字元範圍。
const INTRO_FONT_CHARS: &str = "0x21-0x60,0x80-0xa8";

/// CJK 字型包的圖集邊長。2048 × 2048 可放約 16384 個 16×16 字形。
const CJK_ATLAS_WIDTH: usize = 2048;
/// 字型包的字形上限數。
const CJK_MAX_GLYPHS: u32 = 65536;

/// 解析完成的 `.fnt` 字型包。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CjkPack {
    /// 字形邊長（16 或 12）。
    pub glyph_size: i32,
    /// 每個字形的碼位。
    pub codepoints: Vec<u32>,
    /// 每個字形的像素，`glyph_size * glyph_size` 個索引：前景 252，背景 255。
    pub pixels: Vec<Vec<u8>>,
}

impl CjkPack {
    /// 解析 `FSCJK16\0`／`FSCJK12\0` 格式。檔頭不符、數量不合理或資料不足時回傳 `None`。
    ///
    /// 格式：8 位元組檔頭、`u32` 字形數、字形數個 `u32` 碼位（小端）、每個字形 `2 * 邊長` 位元組
    /// （每列 2 位元組，高位元在左；最左邊的像素在位元 `邊長 - 1`）。
    pub fn parse(data: &[u8]) -> Option<CjkPack> {
        let magic = data.get(0..8)?;
        let glyph_size: i32 = if &magic[..7] == b"FSCJK16" {
            16
        } else if &magic[..7] == b"FSCJK12" {
            12
        } else {
            log::error!(target: "FontManager", "Bad magic in CJK font pack");
            return None;
        };

        let count = fs_utils::common::read_le_uint32(data.get(8..12)?);
        if count == 0 || count > CJK_MAX_GLYPHS {
            return None;
        }

        let mut pos = 12usize;
        let mut codepoints = Vec::with_capacity(count as usize);
        for _ in 0..count {
            codepoints.push(fs_utils::common::read_le_uint32(data.get(pos..pos + 4)?));
            pos += 4;
        }

        let size = glyph_size as usize;
        let packed_size = 2 * size;
        let mut pixels = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let packed = data.get(pos..pos + packed_size)?;
            pos += packed_size;
            let mut pix = vec![255u8; size * size];
            for row in 0..size {
                let bits = ((packed[row * 2] as u16) << 8) | packed[row * 2 + 1] as u16;
                for col in 0..size {
                    // 最左邊的像素在位元 (邊長 - 1)：16 像素用位元 15，12 像素用位元 11。
                    if bits & (1 << (size - 1 - col)) != 0 {
                        pix[row * size + col] = 252; // 前景
                    }
                }
            }
            pixels.push(pix);
        }
        Some(CjkPack { glyph_size, codepoints, pixels })
    }
}

/// 管理所有字型，對應 C++ `FontManager`。
#[derive(Debug, Default)]
pub struct FontManager {
    /// 四種大小的選單字型，以 [`FontSize`] 為索引。
    menu_fonts: [Option<MenuFont>; 4],
    /// 戰場字型的 sprite 集。
    game_font_sprites: Option<SpriteManager>,
    game_font: Option<GameFont>,
    /// intro 字型的 sprite 集。
    intro_font_sprites: Option<SpriteManager>,
    intro_font: Option<Font>,
    /// 16 像素 CJK 圖集（SIZE_3、SIZE_4、戰場、intro）。
    cjk_sprites: Option<SpriteManager>,
    /// 12 像素 CJK 圖集（SIZE_1、SIZE_2）。
    cjk_sprites12: Option<SpriteManager>,
}

/// 選單小字型（SIZE_1、SIZE_2）的有效字元，CP437。名稱欄位用 SIZE_2。
const SMALL_MENU_FONT_CHARS: &str = "0x21-0x60,0x80-0xa8";

/// 名稱欄位（選單 SIZE_2 字型）收得下的字，供觸控翻譯層在送進引擎前過濾，與 `Font::is_printable` 相同：
/// 原版字型的 CP437 字元，中日文再加該語言字型包（`pack`）的非 ASCII 字。
pub fn typeable_charset(lang: crate::common::Lang, pack: Option<&[u8]>) -> std::collections::HashSet<u32> {
    let range = FontRange::new(SMALL_MENU_FONT_CHARS);
    let mut set: std::collections::HashSet<u32> =
        (0x20..1600).filter(|&cp| unicode_to_cp437(cp).is_some_and(|c| range.in_range(c))).collect();
    if lang.is_cjk() {
        let pack = pack.and_then(CjkPack::parse);
        set.extend(pack.into_iter().flat_map(|p| p.codepoints).filter(|&cp| cp >= 0x80));
    }
    set
}

impl FontManager {
    pub fn new() -> FontManager {
        FontManager::default()
    }

    /// 建立所有字型。選單字型使用 `menu_sprites`（呼叫端擁有）；戰場字型與 intro 字型各自從 `mspr-0`、`mfnt-0` 載入。
    ///
    /// 載入有問題時回傳 `InitializationFailed`。
    pub fn load_fonts(
        &mut self,
        paths: &FilePaths,
        menu_sprites: &SpriteManager,
        menu_palette: &Palette,
        load_intro_font: bool,
    ) -> Result<(), InitializationFailed> {
        // 戰場字型用自訂調色盤，讓字型顏色是白色，用色彩調變改色比較容易。
        let mut game_font_palette = *menu_palette;
        game_font_palette[252] = Color::rgba(254, 254, 254, 255);
        game_font_palette[18] = Color::rgba(0, 0, 0, 0);
        log::debug!(target: "FontManager", "Creating Game Font ...");
        let mut game_sprites = SpriteManager::new(true, SpriteManager::MENU_SPRITES_TEXTURE_WIDTH);
        game_sprites.load_sprites(paths, "mspr-0.tab", "mspr-0.dat", &game_font_palette)?;

        let intro_sprites = if load_intro_font {
            log::debug!(target: "FontManager", "Creating Intro font ...");
            let mut s = SpriteManager::new(true, SpriteManager::MENU_SPRITES_TEXTURE_WIDTH);
            s.load_sprites(paths, "mfnt-0.tab", "mfnt-0.dat", &crate::gfx::palette::empty_palette())?;
            Some(s)
        } else {
            None
        };

        self.load_fonts_from_sprites(menu_sprites, game_sprites, intro_sprites)
    }

    /// 以建好的 sprite 集建立字型：`game_sprites` 是戰場字型的 sprite 集（`mspr-0` 加上白色前景的調色盤），
    /// `intro_sprites` 是 intro 字型的 sprite 集（`mfnt-0`），為 `None` 時不建立 intro 字型。
    /// 測試以合成資料呼叫這個函式；`load_fonts` 讀檔後也走這裡。
    pub fn load_fonts_from_sprites(
        &mut self,
        menu_sprites: &SpriteManager,
        game_sprites: SpriteManager,
        intro_sprites: Option<SpriteManager>,
    ) -> Result<(), InitializationFailed> {
        // 有效字元：' , - / A-Z 反斜線(0x5c) ` 0x80-DCS
        let size4 = MenuFont::new(
            menu_sprites,
            1076,
            939,
            b'A',
            "0x27,0x2c-0x2f,0x41-0x5a,0x5c,0x60,0x80-0x90,0x93-0x9a,0xa0-0xa7",
        )?;
        let size3 = MenuFont::new(menu_sprites, 802, 665, b'A', "0x21-0x5a,0x80-0x90,0x93-0x9a,0xa0-0xa8")?;
        let size2 = MenuFont::new(menu_sprites, 528, 391, b'A', SMALL_MENU_FONT_CHARS)?;
        let size1 = MenuFont::new(menu_sprites, 254, 117, b'A', SMALL_MENU_FONT_CHARS)?;

        let game_font = GameFont::new(&game_sprites, GAME_FONT_OFFSET, b'A', GAME_FONT_CHARS)?;
        let intro_font = match intro_sprites.as_ref() {
            Some(s) => Some(Font::new(s, 1, b'!', INTRO_FONT_CHARS)?),
            None => None,
        };

        self.menu_fonts = [Some(size1), Some(size2), Some(size3), Some(size4)];
        self.game_font_sprites = Some(game_sprites);
        self.game_font = Some(game_font);
        if intro_sprites.is_some() {
            self.intro_font_sprites = intro_sprites;
            self.intro_font = intro_font;
        }
        Ok(())
    }

    /// 載入中文（或其他 CJK）點陣字型包，並接到選單與戰場字型上。
    ///
    /// 用兩個字型包：小字（簡報、標籤、清單，SIZE_1 與 SIZE_2）用 12 像素字形，比較接近原版拉丁字型；
    /// 大選單標題與按鈕（SIZE_3、SIZE_4）、戰場字型與 intro 字型用較清楚的 16 像素字形。
    /// `palette` 的索引 252 要是前景色（通常是白色），現有的色彩調變才能替字形上色。
    ///
    /// 12 像素包載入失敗時，小字型改用 16 像素包（字會比較大），仍然回傳這次載入 16 像素包的結果。
    /// 回傳 `true` 表示成功。
    pub fn load_cjk_font(&mut self, path16: impl AsRef<Path>, path12: impl AsRef<Path>, palette: &Palette) -> bool {
        // 16 像素包：大選單標題與按鈕 + 戰場 + intro。
        if !self.load_cjk_atlas(path16.as_ref(), palette, CjkAtlasId::Px16) {
            return false;
        }

        // 12 像素包：密集的小字 UI，中文比較接近原版拉丁字型的大小。
        if !self.load_cjk_atlas(path12.as_ref(), palette, CjkAtlasId::Px12) {
            // 退回 16 像素包，文字仍然可以顯示。
            log::error!(
                target: "FontManager",
                "12px pack {} unavailable; reusing 16px pack for small fonts",
                path12.as_ref().display()
            );
            return self.load_cjk_atlas(path16.as_ref(), palette, CjkAtlasId::Px12);
        }
        true
    }

    /// 讀 `.fnt` 檔，建立字形圖集，並把每個字形登記到 `target` 對應的字型。
    fn load_cjk_atlas(&mut self, path: &Path, palette: &Palette, target: CjkAtlasId) -> bool {
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(_) => {
                log::error!(target: "FontManager", "Cannot open CJK font pack: {}", path.display());
                return false;
            }
        };
        self.install_cjk_pack(&data, palette, target, &path.display().to_string())
    }

    /// 解析字型包內容、建立圖集並綁定字型。`name` 只用於記錄。
    pub fn install_cjk_pack(&mut self, data: &[u8], palette: &Palette, target: CjkAtlasId, name: &str) -> bool {
        let Some(pack) = CjkPack::parse(data) else {
            log::error!(target: "FontManager", "Invalid CJK font pack: {name}");
            return false;
        };

        let bitmaps: Vec<GlyphBitmap> = pack
            .pixels
            .iter()
            .map(|p| GlyphBitmap { width: pack.glyph_size, height: pack.glyph_size, pixels: p })
            .collect();

        // 確保調色盤索引 252 是不透明白色，色彩調變才會得到想要的色調。只改複本，不動呼叫端的調色盤。
        let mut cjk_palette = *palette;
        cjk_palette[252] = Color::rgba(254, 254, 254, 255);

        // 容納數千個字形需要比預設 512 × 512 更大的圖集。
        let mut atlas = SpriteManager::new(true, CJK_ATLAS_WIDTH);
        if !atlas.load_glyph_sprites(&bitmaps, &cjk_palette) {
            log::error!(target: "FontManager", "loadGlyphSprites failed for {name}");
            return false;
        }

        // 把每個字形登記到要用這張圖集的字型。
        match target {
            CjkAtlasId::Px16 => {
                for size in [FontSize::Size3, FontSize::Size4] {
                    if let Some(f) = self.menu_fonts[size as usize].as_mut() {
                        Self::wire(f, &pack, target);
                    }
                }
                if let Some(g) = self.game_font.as_mut() {
                    Self::wire(g, &pack, target);
                }
                if let Some(i) = self.intro_font.as_mut() {
                    Self::wire(i, &pack, target);
                }
                self.cjk_sprites = Some(atlas);
            }
            CjkAtlasId::Px12 => {
                for size in [FontSize::Size1, FontSize::Size2] {
                    if let Some(f) = self.menu_fonts[size as usize].as_mut() {
                        Self::wire(f, &pack, target);
                    }
                }
                self.cjk_sprites12 = Some(atlas);
            }
        }

        log::debug!(target: "FontManager", "Loaded {} CJK glyphs ({}px) from {name}", pack.codepoints.len(), pack.glyph_size);
        true
    }

    /// 把圖集與字形登記到一個字型。
    fn wire(font: &mut Font, pack: &CjkPack, target: CjkAtlasId) {
        font.set_cjk_sprites(Some(target));
        for (i, &cp) in pack.codepoints.iter().enumerate() {
            font.register_cjk_glyph(cp, i as i32);
        }
    }

    /// 選單字型。尚未 `load_fonts` 時為 `None`。
    pub fn menu_font(&self, size: FontSize) -> Option<&MenuFont> {
        self.menu_fonts[size as usize].as_ref()
    }

    /// 戰場字型。
    pub fn game_font(&self) -> Option<&GameFont> {
        self.game_font.as_ref()
    }

    /// intro 字型。沒有以 `load_intro_font` 載入時為 `None`。
    pub fn intro_font(&self) -> Option<&Font> {
        self.intro_font.as_ref()
    }

    /// 某張 CJK 圖集。
    pub fn cjk_atlas(&self, id: CjkAtlasId) -> Option<&SpriteManager> {
        match id {
            CjkAtlasId::Px16 => self.cjk_sprites.as_ref(),
            CjkAtlasId::Px12 => self.cjk_sprites12.as_ref(),
        }
    }

    /// 某張 CJK 圖集（可變）。
    pub fn cjk_atlas_mut(&mut self, id: CjkAtlasId) -> Option<&mut SpriteManager> {
        match id {
            CjkAtlasId::Px16 => self.cjk_sprites.as_mut(),
            CjkAtlasId::Px12 => self.cjk_sprites12.as_mut(),
        }
    }

    /// 以選單字型畫文字。`menu_sprites` 是載入字型時用的選單 sprite 集。字型尚未載入時回傳 `false`。
    pub fn draw_menu_text(
        &self,
        canvas: &mut Canvas,
        menu_sprites: &SpriteManager,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        highlighted: bool,
        x2: bool,
    ) -> bool {
        self.draw_menu_text_scaled(canvas, menu_sprites, size, x, y, text, highlighted, x2, x2)
    }

    /// 同 [`draw_menu_text`](Self::draw_menu_text)，CJK 字形另以 `cjk_x2` 決定是否放大（Rust 版新增）。
    pub fn draw_menu_text_scaled(
        &self,
        canvas: &mut Canvas,
        menu_sprites: &SpriteManager,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        highlighted: bool,
        x2: bool,
        cjk_x2: bool,
    ) -> bool {
        let Some(font) = self.menu_font(size) else { return false };
        let cjk = font.cjk_atlas().and_then(|id| self.cjk_atlas(id));
        font.draw_text_scaled(canvas, menu_sprites, cjk, x, y, text, highlighted, x2, cjk_x2);
        true
    }

    /// 以選單字型畫文字並以 `to_color` 上色（用於灰化的按鈕標籤）。結束時色彩調變還原為白色。
    pub fn draw_menu_text_tinted(
        &mut self,
        canvas: &mut Canvas,
        menu_sprites: &mut SpriteManager,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        to_color: Color,
        x2: bool,
    ) -> bool {
        self.draw_menu_text_tinted_scaled(canvas, menu_sprites, size, x, y, text, to_color, x2, x2)
    }

    /// 同 [`draw_menu_text_tinted`](Self::draw_menu_text_tinted)，CJK 字形另以 `cjk_x2` 決定是否放大（Rust 版新增）。
    pub fn draw_menu_text_tinted_scaled(
        &mut self,
        canvas: &mut Canvas,
        menu_sprites: &mut SpriteManager,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        to_color: Color,
        x2: bool,
        cjk_x2: bool,
    ) -> bool {
        let Some(font) = self.menu_fonts[size as usize].as_ref() else { return false };
        let cjk = match font.cjk_atlas() {
            Some(CjkAtlasId::Px16) => self.cjk_sprites.as_mut(),
            Some(CjkAtlasId::Px12) => self.cjk_sprites12.as_mut(),
            None => None,
        };
        font.draw_text_tinted_scaled(canvas, menu_sprites, cjk, x, y, text, to_color, x2, cjk_x2);
        true
    }

    /// 選單字型的文字寬度。字型尚未載入時為 0。
    pub fn menu_text_width(&self, menu_sprites: &SpriteManager, size: FontSize, text: &str, x2: bool) -> i32 {
        self.menu_text_width_scaled(menu_sprites, size, text, x2, x2)
    }

    /// 同 [`menu_text_width`](Self::menu_text_width)，CJK 字形另以 `cjk_x2` 決定是否放大（Rust 版新增）。
    pub fn menu_text_width_scaled(
        &self,
        menu_sprites: &SpriteManager,
        size: FontSize,
        text: &str,
        x2: bool,
        cjk_x2: bool,
    ) -> i32 {
        let Some(font) = self.menu_font(size) else { return 0 };
        let cjk = font.cjk_atlas().and_then(|id| self.cjk_atlas(id));
        font.text_width_scaled(menu_sprites, cjk, text, x2, cjk_x2)
    }

    /// 以戰場字型畫文字，顏色為 `to_color`。色彩調變畫完不還原（見 [`crate::gfx::font`]）。
    pub fn draw_game_text(&mut self, canvas: &mut Canvas, x: i32, y: i32, text: &str, to_color: Color) -> bool {
        let (Some(font), Some(sprites)) = (self.game_font.as_ref(), self.game_font_sprites.as_mut()) else {
            return false;
        };
        let cjk = match font.cjk_atlas() {
            Some(CjkAtlasId::Px16) => self.cjk_sprites.as_mut(),
            Some(CjkAtlasId::Px12) => self.cjk_sprites12.as_mut(),
            None => None,
        };
        font.draw_text(canvas, sprites, cjk, x, y, text, to_color);
        true
    }

    /// 戰場字型的文字寬度。字型尚未載入時為 0。
    pub fn game_text_width(&self, text: &str, x2: bool) -> i32 {
        let (Some(font), Some(sprites)) = (self.game_font.as_ref(), self.game_font_sprites.as_ref()) else { return 0 };
        let cjk = font.cjk_atlas().and_then(|id| self.cjk_atlas(id));
        font.text_width(sprites, cjk, text, x2)
    }

    /// 以 intro 字型畫文字。字型尚未載入時回傳 `false`。
    pub fn draw_intro_text(&self, canvas: &mut Canvas, x: i32, y: i32, text: &str, x2: bool) -> bool {
        let (Some(font), Some(sprites)) = (self.intro_font.as_ref(), self.intro_font_sprites.as_ref()) else {
            return false;
        };
        let cjk = font.cjk_atlas().and_then(|id| self.cjk_atlas(id));
        font.draw_text(canvas, sprites, cjk, x, y, text, x2);
        true
    }

    /// intro 字型的文字寬度。字型尚未載入時為 0。
    pub fn intro_text_width(&self, text: &str, x2: bool) -> i32 {
        let (Some(font), Some(sprites)) = (self.intro_font.as_ref(), self.intro_font_sprites.as_ref()) else {
            return 0;
        };
        let cjk = font.cjk_atlas().and_then(|id| self.cjk_atlas(id));
        font.text_width(sprites, cjk, text, x2)
    }

    /// 換 intro 字型 sprite 集的調色盤（播放 FLI 時用影片的調色盤），對應 C++ `introFont()->setPalette(...)`。
    /// intro 字型尚未載入時回傳 `false`。
    pub fn set_intro_palette(&mut self, palette: &Palette) -> bool {
        match self.intro_font_sprites.as_mut() {
            Some(s) => s.set_palette(palette),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::testutil::{SyntheticSprites, freesynd_paths, original_paths, test_palette};

    /// 合成的選單 sprite 集：1200 個 5×8 的 sprite，編號 i 的索引色為 `1 + i % 14`。
    fn synthetic_menu_sprites() -> (SpriteManager, Palette) {
        let mut syn = SyntheticSprites::default();
        for i in 0..1200 {
            syn.push_raw(5, 8, &[(1 + i % 14) as u8; 40], true);
        }
        let pal = test_palette();
        let mut m = SpriteManager::new(true, 512);
        assert!(m.load_sprites_from_data(&syn.tab, &syn.dat, &pal));
        (m, pal)
    }

    fn synthetic_fonts(with_intro: bool) -> (FontManager, SpriteManager, Palette) {
        let (menu, pal) = synthetic_menu_sprites();
        let (game, _) = synthetic_menu_sprites();
        let intro = if with_intro {
            let mut syn = SyntheticSprites::default();
            for i in 0..100 {
                syn.push_raw(6, 8, &[(1 + i % 14) as u8; 48], true);
            }
            let mut m = SpriteManager::new(true, 512);
            assert!(m.load_sprites_from_data(&syn.tab, &syn.dat, &pal));
            Some(m)
        } else {
            None
        };
        let mut fm = FontManager::new();
        fm.load_fonts_from_sprites(&menu, game, intro).unwrap();
        (fm, menu, pal)
    }

    /// 組一個 `.fnt`：`glyphs` 為（碼位，每列 16 位元的位元圖）。
    fn build_pack(magic: &[u8; 8], size: usize, glyphs: &[(u32, Vec<u16>)]) -> Vec<u8> {
        let mut v = magic.to_vec();
        v.extend_from_slice(&(glyphs.len() as u32).to_le_bytes());
        for (cp, _) in glyphs {
            v.extend_from_slice(&cp.to_le_bytes());
        }
        for (_, rows) in glyphs {
            assert_eq!(rows.len(), size);
            for r in rows {
                v.extend_from_slice(&r.to_be_bytes());
            }
        }
        v
    }

    const MAGIC16: &[u8; 8] = b"FSCJK16\0";
    const MAGIC12: &[u8; 8] = b"FSCJK12\0";

    #[test]
    fn pack_parse_decodes_pixels_msb_first() {
        // 16 像素：第 0 列最左與最右像素，第 1 列只有第 3 欄。
        let mut rows = vec![0u16; 16];
        rows[0] = 0x8001;
        rows[1] = 1 << (15 - 3);
        let p = CjkPack::parse(&build_pack(MAGIC16, 16, &[(0x4e2d, rows)])).unwrap();
        assert_eq!(p.glyph_size, 16);
        assert_eq!(p.codepoints, [0x4e2d]);
        let px = &p.pixels[0];
        assert_eq!(px.len(), 256);
        assert_eq!((px[0], px[15], px[1], px[16 + 3], px[16 + 2]), (252, 252, 255, 252, 255));
        assert_eq!(px.iter().filter(|&&c| c == 252).count(), 3);

        // 12 像素：最左的像素在位元 11，位元 15 到 12 不用。
        let mut rows = vec![0u16; 12];
        rows[0] = 0x0800 | 0x0001; // 欄 0 與欄 11
        rows[2] = 0xf000; // 未使用的高位元，不應該出現
        let p = CjkPack::parse(&build_pack(MAGIC12, 12, &[(0x6587, rows)])).unwrap();
        assert_eq!(p.glyph_size, 12);
        let px = &p.pixels[0];
        assert_eq!(px.len(), 144);
        assert_eq!((px[0], px[11], px[1]), (252, 252, 255));
        assert!(px[24..36].iter().all(|&c| c == 255));
    }

    #[test]
    fn pack_parse_rejects_bad_data() {
        let good = build_pack(MAGIC16, 16, &[(0x41, vec![0u16; 16])]);
        assert!(CjkPack::parse(&good).is_some());
        // 檔頭錯誤
        let mut bad = good.clone();
        bad[0] = b'X';
        assert!(CjkPack::parse(&bad).is_none());
        let mut bad = good.clone();
        bad[5] = b'8';
        assert!(CjkPack::parse(&bad).is_none());
        // 第 8 個位元組（結尾 \0）不檢查，與 C++ 只比較前 7 個位元組相同
        let mut ok = good.clone();
        ok[7] = b'!';
        assert!(CjkPack::parse(&ok).is_some());
        // 數量 0
        let mut zero = good.clone();
        zero[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert!(CjkPack::parse(&zero).is_none());
        // 數量超過上限
        let mut big = good.clone();
        big[8..12].copy_from_slice(&65537u32.to_le_bytes());
        assert!(CjkPack::parse(&big).is_none());
        // 截斷：碼位表與字形資料不足
        assert!(CjkPack::parse(&good[..good.len() - 1]).is_none());
        assert!(CjkPack::parse(&good[..13]).is_none());
        assert!(CjkPack::parse(&good[..10]).is_none());
        assert!(CjkPack::parse(&good[..4]).is_none());
        assert!(CjkPack::parse(&[]).is_none());
    }

    #[test]
    fn load_fonts_from_sprites_creates_all_fonts() {
        let (fm, menu, _) = synthetic_fonts(true);
        for s in FontSize::ALL {
            assert!(fm.menu_font(s).is_some());
        }
        assert!(fm.game_font().is_some());
        assert!(fm.intro_font().is_some());
        // 預設寬度取 'A' 的寬度（5）：空白前進 5 - 1
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size1, " ", false), 4);
        // 沒有 intro
        let (fm, _, _) = synthetic_fonts(false);
        assert!(fm.intro_font().is_none());
        assert_eq!(fm.intro_text_width("A", false), 0);
        let mut c = Canvas::new(10, 10);
        assert!(!fm.draw_intro_text(&mut c, 0, 0, "A", false));
    }

    #[test]
    fn unloaded_manager_is_safe() {
        let mut fm = FontManager::new();
        let (menu, _) = synthetic_menu_sprites();
        let mut c = Canvas::new(10, 10);
        assert!(!fm.draw_menu_text(&mut c, &menu, FontSize::Size1, 0, 0, "A", false, false));
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size4, "A", false), 0);
        assert!(!fm.draw_game_text(&mut c, 0, 0, "A", Color::WHITE));
        assert_eq!(fm.game_text_width("A", false), 0);
        assert!(!fm.set_intro_palette(&test_palette()));
        assert!(fm.cjk_atlas(CjkAtlasId::Px16).is_none());
    }

    #[test]
    fn fonts_fail_when_sprite_a_is_missing() {
        let menu = SpriteManager::new(true, 64);
        let (game, _) = synthetic_menu_sprites();
        let mut fm = FontManager::new();
        assert!(fm.load_fonts_from_sprites(&menu, game, None).is_err());
    }

    #[test]
    fn install_pack_wires_the_right_fonts() {
        let (mut fm, menu, pal) = synthetic_fonts(true);
        let pack16 = build_pack(MAGIC16, 16, &[(0x4e2d, vec![0xffffu16; 16]), (0x6587, vec![0x8000u16; 16])]);
        let pack12 = build_pack(MAGIC12, 12, &[(0x4e2d, vec![0x0fffu16; 12])]);
        assert!(fm.install_cjk_pack(&pack16, &pal, CjkAtlasId::Px16, "p16"));
        assert!(fm.install_cjk_pack(&pack12, &pal, CjkAtlasId::Px12, "p12"));

        assert_eq!(fm.menu_font(FontSize::Size1).unwrap().cjk_atlas(), Some(CjkAtlasId::Px12));
        assert_eq!(fm.menu_font(FontSize::Size2).unwrap().cjk_atlas(), Some(CjkAtlasId::Px12));
        assert_eq!(fm.menu_font(FontSize::Size3).unwrap().cjk_atlas(), Some(CjkAtlasId::Px16));
        assert_eq!(fm.menu_font(FontSize::Size4).unwrap().cjk_atlas(), Some(CjkAtlasId::Px16));
        assert_eq!(fm.game_font().unwrap().cjk_atlas(), Some(CjkAtlasId::Px16));
        assert_eq!(fm.intro_font().unwrap().cjk_atlas(), Some(CjkAtlasId::Px16));
        assert_eq!(fm.menu_font(FontSize::Size3).unwrap().cjk_glyph_count(), 2);
        assert_eq!(fm.menu_font(FontSize::Size1).unwrap().cjk_glyph_count(), 1);

        // 12 像素字型：中 = 12 寬；16 像素字型：中 = 16 寬
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size1, "\u{4e2d}", false), 12);
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size2, "\u{4e2d}", true), 24);
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size3, "\u{4e2d}\u{6587}", false), 32);
        assert_eq!(fm.game_text_width("\u{4e2d}", false), 16);
        assert_eq!(fm.intro_text_width("\u{4e2d}", false), 16);
        // 12 像素包沒有「文」：字不在字型內，超出 cp437 對照表，不佔寬度
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size1, "\u{6587}", false), 0);

        // 兩張圖集大小
        assert_eq!(fm.cjk_atlas(CjkAtlasId::Px16).unwrap().sprite_count(), 2);
        assert_eq!(fm.cjk_atlas(CjkAtlasId::Px12).unwrap().sprite_count(), 1);

        // 繪製：前景是 [252]=(254,254,254)，並且 12 像素包的字形 (0x0fff) 在 12 欄全亮
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_menu_text(&mut c, &menu, FontSize::Size1, 3, 2, "\u{4e2d}", false, false));
        assert_eq!(c.get(3, 2), Some(Color::rgb(254, 254, 254)));
        assert_eq!(c.get(3 + 11, 2 + 11), Some(Color::rgb(254, 254, 254)));
        assert_eq!(c.get(3 + 12, 2), Some(Color::TRANSPARENT));
        // 16 像素包的「文」只有最左一欄
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_menu_text(&mut c, &menu, FontSize::Size3, 0, 0, "\u{6587}", false, false));
        assert_eq!(c.get(0, 15), Some(Color::rgb(254, 254, 254)));
        assert_eq!(c.get(1, 15), Some(Color::TRANSPARENT));
        // 呼叫端的調色盤沒被改
        assert_eq!(pal[252], test_palette()[252]);
    }

    #[test]
    fn failed_install_keeps_previous_state() {
        let (mut fm, _, pal) = synthetic_fonts(false);
        let pack16 = build_pack(MAGIC16, 16, &[(0x4e2d, vec![0xffffu16; 16])]);
        assert!(fm.install_cjk_pack(&pack16, &pal, CjkAtlasId::Px16, "ok"));
        assert!(!fm.install_cjk_pack(b"garbage-data-here", &pal, CjkAtlasId::Px16, "bad"));
        assert_eq!(fm.cjk_atlas(CjkAtlasId::Px16).unwrap().sprite_count(), 1);
        assert_eq!(fm.menu_font(FontSize::Size3).unwrap().cjk_atlas(), Some(CjkAtlasId::Px16));
    }

    #[test]
    fn tinted_menu_draw_resets_modulation() {
        let (mut fm, mut menu, pal) = synthetic_fonts(false);
        let pack16 = build_pack(MAGIC16, 16, &[(0x4e2d, vec![0xffffu16; 16])]);
        assert!(fm.install_cjk_pack(&pack16, &pal, CjkAtlasId::Px16, "p16"));
        let grey = Color::rgb(104, 124, 104);
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_menu_text_tinted(&mut c, &mut menu, FontSize::Size3, 0, 0, "\u{4e2d}", grey, false));
        // 254 * m / 255 四捨五入
        assert_eq!(c.get(0, 0), Some(Color::rgb(104, 124, 104)));
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_menu_text(&mut c, &menu, FontSize::Size3, 0, 0, "\u{4e2d}", false, false));
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 254, 254)));
    }

    #[test]
    fn game_font_does_not_leak_modulation_into_shared_16px_atlas() {
        // GameFont 與選單 SIZE_3/4 及 intro 字型共用同一張 16 像素圖集。C++ 畫完 CJK 不還原色調，Rust 刻意修正。
        let (mut fm, menu, pal) = synthetic_fonts(true);
        let pack16 = build_pack(MAGIC16, 16, &[(0x4e2d, vec![0xffffu16; 16])]);
        assert!(fm.install_cjk_pack(&pack16, &pal, CjkAtlasId::Px16, "p16"));
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_game_text(&mut c, 0, 0, "\u{4e2d}", Color::rgb(255, 0, 0)));
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 0, 0)));
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_menu_text(&mut c, &menu, FontSize::Size4, 0, 0, "\u{4e2d}", false, false));
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 254, 254)));
        let mut c = Canvas::new(40, 20);
        assert!(fm.draw_intro_text(&mut c, 0, 0, "\u{4e2d}", false));
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 254, 254)));
    }

    #[test]
    fn set_intro_palette_recolours_intro_sprites() {
        let (mut fm, _, _) = synthetic_fonts(true);
        let mut pal = test_palette();
        pal[5] = Color::rgb(1, 2, 3);
        assert!(fm.set_intro_palette(&pal));
        // intro 字型偏移為 1 - 0x21，字元 c 對應 sprite c - 32；sprite i 的索引為 1 + i % 14。
        // 索引 5 要 i = 4，即字元 0x24（'$'）。
        let mut c = Canvas::new(20, 20);
        assert!(fm.draw_intro_text(&mut c, 0, 0, "$", false));
        assert_eq!(c.get(0, 0), Some(Color::rgb(1, 2, 3)));
    }

    // 以下用 rust/assets/fonts 下 FreeSynd 自有的字型包。

    fn asset(name: &str) -> std::path::PathBuf {
        freesynd_paths().get_freesynd_data_full_path(&format!("fonts/{name}"))
    }

    /// 繁中、日文、簡中三組字型包。每組檢查一個該語言的字：繁中「中」、日文「メ」、簡中「菜」。
    #[test]
    fn freesynd_font_packs_parse() {
        use crate::common::Lang;
        for (lang, ch) in [(Lang::ChineseTc, '中'), (Lang::Japanese, 'メ'), (Lang::ChineseSc, '菜')] {
            let (f16, f12) = lang.cjk_font_files();
            for (path, size) in [(f16, 16), (f12, 12)] {
                check_pack(path.trim_start_matches("fonts/"), size, ch as u32);
            }
        }
    }

    fn check_pack(name: &str, size: i32, lang_cp: u32) {
        let data = std::fs::read(asset(name)).unwrap_or_else(|e| panic!("讀不到 {name}：{e}"));
        let p = CjkPack::parse(&data).unwrap_or_else(|| panic!("{name} 解析失敗"));
        assert_eq!(p.glyph_size, size, "{name}");
        assert!(p.codepoints.len() > 500, "{name} 字形數 {}", p.codepoints.len());
        assert!(p.codepoints.windows(2).all(|w| w[0] < w[1]), "{name} 碼位遞增");
        assert_eq!(p.pixels.len(), p.codepoints.len());
        // 該語言的字與 ASCII 'A' 都要有，而且有前景像素
        for cp in [lang_cp, 0x41] {
            let i = p.codepoints.binary_search(&cp).unwrap_or_else(|_| panic!("{name} 缺 U+{cp:04X}"));
            assert!(p.pixels[i].contains(&252), "{name} U+{cp:04X} 全空");
        }
        // 檔案大小完全吻合：8 + 4 + 4n + 2sn
        assert_eq!(data.len(), 12 + 4 * p.codepoints.len() + 2 * size as usize * p.codepoints.len(), "{name}");
    }

    #[test]
    fn freesynd_font_packs_load_into_manager() {
        let (mut fm, menu, pal) = synthetic_fonts(true);
        assert!(fm.load_cjk_font(asset("chinese-16.fnt"), asset("chinese-12.fnt"), &pal));
        let a16 = fm.cjk_atlas(CjkAtlasId::Px16).unwrap().sprite_count();
        let a12 = fm.cjk_atlas(CjkAtlasId::Px12).unwrap().sprite_count();
        assert!(a16 > 1000 && a12 > 1000);
        // 「中文」在小字型 24、大字型 32
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size1, "中文", false), 24);
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size4, "中文", false), 32);
        assert!(fm.menu_font(FontSize::Size2).unwrap().is_printable('中' as u32));
        assert!(fm.game_font().unwrap().is_printable('文' as u32));
        // 圖集貼圖存在，是 2048 方形
        let tex = fm.cjk_atlas(CjkAtlasId::Px16).unwrap().texture().unwrap();
        assert_eq!(tex.width(), 2048);
    }

    #[test]
    fn missing_12px_pack_falls_back_to_16px() {
        let (mut fm, menu, pal) = synthetic_fonts(false);
        let missing = std::env::temp_dir().join(format!("fs-engine-no-such-{}.fnt", std::process::id()));
        assert!(fm.load_cjk_font(asset("chinese-16.fnt"), &missing, &pal));
        // 小字型改用 16 像素字形：寬度 16
        assert_eq!(fm.menu_text_width(&menu, FontSize::Size1, "中", false), 16);
        assert_eq!(
            fm.cjk_atlas(CjkAtlasId::Px12).unwrap().sprite_count(),
            fm.cjk_atlas(CjkAtlasId::Px16).unwrap().sprite_count()
        );
        // 16 像素包缺失：失敗，不動任何東西
        let (mut fm, _, pal) = synthetic_fonts(false);
        assert!(!fm.load_cjk_font(&missing, asset("chinese-12.fnt"), &pal));
        assert!(fm.cjk_atlas(CjkAtlasId::Px16).is_none());
        assert!(fm.cjk_atlas(CjkAtlasId::Px12).is_none());
    }

    #[test]
    fn original_data_fonts_load() {
        let Some(paths) = original_paths() else {
            eprintln!("略過：沒有設定 FSR_SYND_DATA");
            return;
        };
        let pal = {
            let data = paths.load_original_file("mselect.pal").unwrap();
            crate::gfx::palette::palette_from_6bit(&data)
        };
        let mut menu = SpriteManager::new(true, SpriteManager::MENU_SPRITES_TEXTURE_WIDTH);
        menu.load_sprites(&paths, "mspr-0.tab", "mspr-0.dat", &pal).unwrap();
        let mut fm = FontManager::new();
        fm.load_fonts(&paths, &menu, &pal, true).unwrap();
        for s in FontSize::ALL {
            assert!(fm.menu_text_width(&menu, s, "SYNDICATE", false) > 0, "{s:?}");
        }
        assert!(fm.game_text_width("MISSION", false) > 0);
        assert!(fm.intro_text_width("HELLO", false) > 0);
    }
}
