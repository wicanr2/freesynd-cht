// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/font.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/font.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 字型把 cp437 字元對應到 sprite 集裡的一段 sprite，加上選用的 CJK 字形（來自另一張圖集）。
//! 三種字型：[`Font`]（intro 字型）、[`MenuFont`]（選單與 widget，有暗與亮兩組 sprite）、
//! [`GameFont`]（戰場提示，以色彩調變上色）。`MenuFont` 與 `GameFont` 以 `Deref` 繼承 `Font` 的 `text_width` 等函式。
//!
//! # 所有權與傳參
//!
//! C++ 的字型各持有 `SpriteManager*`，指向選單 sprite 集、遊戲字型 sprite 集、intro 字型 sprite 集與 CJK 圖集。
//! Rust 版的字型只記編號與偏移，不持有 sprite 集；繪製與量寬的函式以參數接
//! 主 sprite 集 `sprites` 與選用的 CJK 圖集 `cjk`。呼叫端通常經由 [`FontManager`](crate::gfx::font_manager::FontManager)
//! 的包裝函式，它知道每個字型該配哪些 sprite 集。
//! 每個字型以 [`CjkAtlasId`] 記錄自己綁定的 CJK 圖集（16 像素或 12 像素）。
//!
//! # 與 C++ 的差異
//!
//! - 文字是 Rust `&str`，一定是合法的 UTF-8。C++ 的 `utf8::next` 遇到壞序列時不前進，`catch` 之後 `continue`，
//!   實際會無窮迴圈；這個情況在 Rust 不會發生。
//! - 碼位 1600 時，C++ 的 `codePoint > sizeof(unicodeToCp437)` 讀陣列外一格；Rust 視為沒有對應。
//! - 色彩調變是 sprite 集的持久狀態。[`MenuFont::draw_text_tinted`] 結束時還原成白色，
//!   [`GameFont::draw_text`] 結束時把 CJK 圖集還原成白色。C++ 的 `GameFont::drawText` 不還原，共用同一張
//!   16 像素 CJK 圖集的選單字型與 intro 字型會沿用戰場提示的顏色，任務結束後結算標題與主選單的中文因此變暗
//!   甚至看不見；Rust 版刻意修正（見 known-differences「刻意不照做」）。ASCII 字形用自己的 sprite 集，不受影響。
//! - [`MenuFont::draw_text_tinted`] 結束時 C++ 無條件對 `cjkSprites_` 設白色，沒載入 CJK 字型時是空指標，會當機；
//!   Rust 版沒有 CJK 圖集時略過。
//! - `Font::setPalette` 屬於 sprite 集的操作，由 `FontManager` 提供。
//! - `FontRange` 的範圍上限是 255 時，C++ 的 `unsigned char` 迴圈變數繞回而無窮迴圈；Rust 版到 255 即停。

use crate::common::{Color, InitializationFailed};
use crate::gfx::canvas::Canvas;
use crate::gfx::cp437::UNICODE_TO_CP437;
use crate::gfx::sprite::Sprite;
use crate::gfx::sprite_manager::SpriteManager;
use std::collections::HashMap;

/// 字型綁定的 CJK 圖集。16 像素用於大選單字型、戰場字型與 intro 字型，12 像素用於小選單字型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CjkAtlasId {
    Px16,
    Px12,
}

/// 8 位元字元集的字型範圍，對應 C++ `FontRange`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontRange {
    char_present: [u32; 8], // 256 位元
}

/// `strtol(s, &endptr, 0)`：回傳值與消耗的位元組數（沒有任何數字時消耗 0）。
///
/// 略過前導空白，可有正負號；`0x`（後面接 16 進位數字）為 16 進位，`0` 開頭為 8 進位，否則 10 進位。
/// 溢位時飽和到 `i64::MAX` 或 `i64::MIN`。
fn strtol_base0(s: &[u8]) -> (i64, usize) {
    let mut p = 0;
    while p < s.len() && matches!(s[p], b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') {
        p += 1;
    }
    let mut neg = false;
    if p < s.len() && (s[p] == b'+' || s[p] == b'-') {
        neg = s[p] == b'-';
        p += 1;
    }
    let mut base: u32 = 10;
    if p + 2 < s.len() && s[p] == b'0' && (s[p + 1] | 0x20) == b'x' && (s[p + 2] as char).is_ascii_hexdigit() {
        base = 16;
        p += 2;
    } else if p < s.len() && s[p] == b'0' {
        base = 8;
    }
    let digits_start = p;
    let mut v: u128 = 0;
    let mut overflow = false;
    while p < s.len() {
        let Some(d) = (s[p] as char).to_digit(base) else { break };
        v = v * base as u128 + d as u128;
        if v > i64::MAX as u128 + 1 {
            overflow = true;
            v = i64::MAX as u128 + 1;
        }
        p += 1;
    }
    if p == digits_start {
        return (0, 0);
    }
    let value = if neg {
        if overflow || v > i64::MAX as u128 { i64::MIN } else { -(v as i64) }
    } else if overflow || v > i64::MAX as u128 {
        i64::MAX
    } else {
        v as i64
    };
    (value, p)
}

impl FontRange {
    /// 解析範圍描述，例如 `"0x21-0x5a,0x80-0x90,0x60"`：以逗號分隔的區段，每段是單一數字或 `起-迄`，
    /// 數字可為 10 進位或 `0x` 開頭的 16 進位。
    ///
    /// 格式錯誤時印出錯誤並停止解析，已解析的區段保留。
    /// 照搬的 C++ 行為：數字以 `strtol` 讀取後截成 `uint8_t`；空區段（例如結尾多一個逗號）讀成數字 0。
    pub fn new(valid_chars: &str) -> FontRange {
        let mut char_present = [0u32; 8];
        let vc = valid_chars.as_bytes();
        let mut set = |value: u8| char_present[value as usize / 32] |= 1u32 << (value as usize % 32);
        let mut pos = 0usize;
        while pos < vc.len() {
            // 略過逗號
            while pos < vc.len() && vc[pos] == b',' {
                pos += 1;
            }

            let next_pos = vc[pos..].iter().position(|&c| c == b',').map_or(vc.len(), |i| pos + i);

            // 每一段是單一數字或一段範圍。
            let section = &vc[pos..next_pos];

            match section.iter().position(|&c| c == b'-') {
                None => {
                    // 單一值
                    let (v, used) = strtol_base0(section);
                    if used != section.len() {
                        eprintln!("Invalid font range specified: {valid_chars}");
                        return FontRange { char_present };
                    }
                    set(v as u8);
                }
                Some(it) => {
                    // 範圍
                    let (start, used) = strtol_base0(section);
                    if used >= section.len() || section[used] != b'-' {
                        eprintln!("Invalid font range specified: {valid_chars}");
                        return FontRange { char_present };
                    }
                    let rest = &section[it + 1..];
                    let (end, used) = strtol_base0(rest);
                    if used != rest.len() {
                        eprintln!("Invalid font range specified: {valid_chars}");
                        return FontRange { char_present };
                    }
                    for value in (start as u8)..=(end as u8) {
                        set(value);
                    }
                }
            }

            pos = next_pos;
        }
        FontRange { char_present }
    }

    /// 字元 `c` 是否在範圍內。
    #[inline]
    pub fn in_range(&self, c: u8) -> bool {
        (self.char_present[c as usize / 32] & (1u32 << (c as usize % 32))) != 0
    }
}

/// Unicode 碼位對應的 cp437 字元。碼位超出對照表（前 1600 個）時為 `None`。
pub(crate) fn unicode_to_cp437(code_point: u32) -> Option<u8> {
    UNICODE_TO_CP437.get(code_point as usize).copied()
}

/// 字型，對應 C++ `Font`。
#[derive(Debug, Clone)]
pub struct Font {
    /// sprite 集內的偏移，已扣掉 `base`（C++ `offset_`）。
    offset: i32,
    range: FontRange,
    /// 這個字型的預設寬度（取 `A` 的寬度）。
    default_width: i32,
    /// 這個字型的預設高度（取 `A` 的高度）。
    default_height: i32,
    /// CJK 碼位對應到 CJK 圖集內的 sprite 編號。沒有載入中文字型包時為空。
    cjk_sprite_map: HashMap<u32, i32>,
    /// 綁定的 CJK 圖集。
    cjk_atlas: Option<CjkAtlasId>,
}

impl Font {
    /// `offset` 是字型在 sprite 集中的第一個 sprite，`base` 是它對應的第一個字元，`valid_chars` 是可顯示的字元範圍。
    ///
    /// 預設寬高取 `A` 的 sprite；sprite 集裡找不到時回傳 `InitializationFailed`（C++ 對空指標取值）。
    pub fn new(
        sprites: &SpriteManager,
        offset: i32,
        base: u8,
        valid_chars: &str,
    ) -> Result<Font, InitializationFailed> {
        let mut f = Font {
            offset: offset - base as i32,
            range: FontRange::new(valid_chars),
            default_width: 0,
            default_height: 0,
            cjk_sprite_map: HashMap::new(),
            cjk_atlas: None,
        };
        let def = f
            .get_sprite_for_codepoint(sprites, 0x0041)
            .ok_or_else(|| InitializationFailed("Font: sprite for 'A' not found".to_string()))?;
        f.default_height = def.height();
        f.default_width = def.width();
        Ok(f)
    }

    /// 這個字型的預設寬度。
    pub fn default_width(&self) -> i32 {
        self.default_width
    }

    /// 登記一個 CJK 字形：碼位對應到 CJK 圖集內的 sprite 編號。
    /// 以這個對照表畫出的非 ASCII 碼位完全不經過 CP437。
    pub fn register_cjk_glyph(&mut self, code_point: u32, sprite_id: i32) {
        self.cjk_sprite_map.insert(code_point, sprite_id);
    }

    /// 指定這個字型的 CJK 字形在哪一張圖集。圖集的生命週期由 `FontManager` 管理。
    pub fn set_cjk_sprites(&mut self, atlas: Option<CjkAtlasId>) {
        self.cjk_atlas = atlas;
    }

    /// 這個字型綁定的 CJK 圖集。
    pub fn cjk_atlas(&self) -> Option<CjkAtlasId> {
        self.cjk_atlas
    }

    /// 已登記的 CJK 字形數。
    pub fn cjk_glyph_count(&self) -> usize {
        self.cjk_sprite_map.len()
    }

    /// 取得碼位對應的 sprite（不分暗亮）。字元不在範圍內時改用 `?`，`?` 也不在範圍內就是 `None`（略過，不佔寬度）。
    pub(crate) fn get_sprite_for_codepoint(&self, sprites: &SpriteManager, code_point: u32) -> Option<Sprite> {
        // CJK 的查詢在 draw_text／text_width 的呼叫處進行，因為它在另一個 SpriteManager。
        let char_cp437 = unicode_to_cp437(code_point)?;

        if !self.range.in_range(char_cp437) {
            // 預設用 '?'。
            if self.range.in_range(b'?') { sprites.sprite(b'?' as i32 + self.offset).copied() } else { None }
        } else {
            sprites.sprite(char_cp437 as i32 + self.offset).copied()
        }
    }

    /// 取得 CJK 字形的 sprite。碼位小於 0x80、沒有登記字形、或沒有 CJK 圖集時為 `None`。
    pub(crate) fn get_cjk_sprite_for_codepoint(&self, cjk: Option<&SpriteManager>, code_point: u32) -> Option<Sprite> {
        if code_point < 0x80 || self.cjk_sprite_map.is_empty() {
            return None;
        }
        let cjk = cjk?;
        let id = *self.cjk_sprite_map.get(&code_point)?;
        cjk.sprite(id).copied()
    }

    /// 以這個字型畫 UTF-8 文字。`x2` 為真時放大 2 倍。
    ///
    /// 換行符把游標移回起始 x，並下移 `text_height(true) - sc`：C++ 呼叫 `textHeight()` 時用預設引數
    /// `x2 = true`，不管 `x2` 參數是什麼，照搬。
    pub fn draw_text(
        &self,
        canvas: &mut Canvas,
        sprites: &SpriteManager,
        cjk: Option<&SpriteManager>,
        x: i32,
        y: i32,
        text: &str,
        x2: bool,
    ) {
        let sc = if x2 { 2 } else { 1 };
        let ox = x;
        let (mut x, mut y) = (x, y);

        for ch in text.chars() {
            let code_point = ch as u32;

            if code_point == 0x0020 {
                // 空白只移動繪圖原點。
                x += self.default_width * sc - sc;
                continue;
            }
            if code_point == 0x000A {
                // 換行只移到下一行。
                x = ox;
                y += self.text_height(true) - sc;
                continue;
            }

            // CJK 字形在另一張圖集：用那張圖集畫，游標前進字形自己的寬度。
            if let Some(g) = self.get_cjk_sprite_for_codepoint(cjk, code_point) {
                if let Some(cjk) = cjk {
                    cjk.draw_sprite(canvas, g.id() as i32, x, y, false, x2);
                }
                x += g.width() * sc; // 全形前進：CJK 字格相接
                continue;
            }

            if let Some(sprite) = self.get_sprite_for_codepoint(sprites, code_point) {
                let y_offset = if code_point == b':' as u32 {
                    sc
                } else if code_point == b'.' as u32 || code_point == b',' as u32 {
                    4 * sc
                } else if code_point == b'-' as u32 {
                    2 * sc
                } else {
                    0
                };

                sprites.draw_sprite(canvas, sprite.id() as i32, x, y + y_offset, false, x2);

                x += sprite.width() * sc - sc;
            }
        }
    }

    /// 文字畫出來的寬度（像素）。
    pub fn text_width(&self, sprites: &SpriteManager, cjk: Option<&SpriteManager>, text: &str, x2: bool) -> i32 {
        self.text_width_scaled(sprites, cjk, text, x2, x2)
    }

    /// 同 [`text_width`](Self::text_width)，CJK 字形另以 `cjk_x2` 決定是否放大。C++ 沒有這個分別（Rust 版新增）。
    pub fn text_width_scaled(
        &self,
        sprites: &SpriteManager,
        cjk: Option<&SpriteManager>,
        text: &str,
        x2: bool,
        cjk_x2: bool,
    ) -> i32 {
        let sc = if x2 { 2 } else { 1 };
        let csc = if cjk_x2 { 2 } else { 1 };
        let mut x = 0;

        for ch in text.chars() {
            let code_point = ch as u32;

            if code_point == b' ' as u32 {
                x += self.default_width * sc - sc;
                continue;
            }
            if let Some(g) = self.get_cjk_sprite_for_codepoint(cjk, code_point) {
                x += g.width() * csc; // 全形前進：CJK 字格相接
                continue;
            }
            if let Some(s) = self.get_sprite_for_codepoint(sprites, code_point) {
                x += s.width() * sc - sc;
            }
        }

        x
    }

    /// 文字畫出來的高度（像素）。
    pub fn text_height(&self, x2: bool) -> i32 {
        let sc = if x2 { 2 } else { 1 };
        self.default_height * sc
    }

    /// 這個字型能不能印出該碼位：登記過的 CJK 字形，或在 cp437 對照表中且在字元範圍內。
    pub fn is_printable(&self, code_point: u32) -> bool {
        // 登記過的 CJK 字形都算可印。
        if code_point >= 0x80 && self.cjk_sprite_map.contains_key(&code_point) {
            return true;
        }
        // 查 cp437 對照表
        match unicode_to_cp437(code_point) {
            Some(c) => self.range.in_range(c),
            None => false,
        }
    }
}

/// 選單與 widget 用的字型，文字可以是亮或暗，對應 C++ `MenuFont`。
#[derive(Debug, Clone)]
pub struct MenuFont {
    font: Font,
    /// 亮色那組 sprite 的偏移，已扣掉 `base`。
    light_offset: i32,
}

impl std::ops::Deref for MenuFont {
    type Target = Font;
    fn deref(&self) -> &Font {
        &self.font
    }
}

impl std::ops::DerefMut for MenuFont {
    fn deref_mut(&mut self) -> &mut Font {
        &mut self.font
    }
}

/// 畫文字時依字元調整 y 的偏移，`MenuFont` 與 `GameFont` 共用。
/// `underscore` 為真時 `_` 也算（只有 `MenuFont` 有）。
fn menu_style_y_offset(font: &Font, code_point: u32, sc: i32, sprite: &Sprite, underscore: bool) -> i32 {
    let is = |c: u8| code_point == c as u32;
    if is(b':') {
        sc
    } else if is(b'.') || is(b',') || is(b'-') || (underscore && is(b'_')) {
        font.default_height * sc - sprite.height() * sc
    } else if is(b'/') {
        (font.default_height * sc) / 2 - (sprite.height() * sc) / 2
    } else {
        0
    }
}

impl MenuFont {
    /// `dark_offset` 與 `light_offset` 是暗、亮兩組 sprite 的起點。
    pub fn new(
        sprites: &SpriteManager,
        dark_offset: i32,
        light_offset: i32,
        base: u8,
        valid_chars: &str,
    ) -> Result<MenuFont, InitializationFailed> {
        Ok(MenuFont {
            font: Font::new(sprites, dark_offset, base, valid_chars)?,
            light_offset: light_offset - base as i32,
        })
    }

    /// 取得碼位對應的 sprite，`highlighted` 選亮或暗那組。
    fn get_sprite_for_codepoint_hl(
        &self,
        sprites: &SpriteManager,
        code_point: u32,
        highlighted: bool,
    ) -> Option<Sprite> {
        let char_cp437 = unicode_to_cp437(code_point)?;
        let off = if highlighted { self.light_offset } else { self.font.offset };

        if !self.font.range.in_range(char_cp437) {
            // 預設用 '?'。
            if self.font.range.in_range(b'?') { sprites.sprite(b'?' as i32 + off).copied() } else { None }
        } else {
            sprites.sprite(char_cp437 as i32 + off).copied()
        }
    }

    /// 畫 UTF-8 文字。`highlighted` 為真時用亮色那組，`x2` 為真時放大 2 倍。
    ///
    /// CJK 字形只有一種，沒有暗亮之分（亮暗由選單的選取列底色表達）。
    pub fn draw_text(
        &self,
        canvas: &mut Canvas,
        sprites: &SpriteManager,
        cjk: Option<&SpriteManager>,
        x: i32,
        y: i32,
        text: &str,
        highlighted: bool,
        x2: bool,
    ) {
        self.draw_text_scaled(canvas, sprites, cjk, x, y, text, highlighted, x2, x2);
    }

    /// 同 [`draw_text`](Self::draw_text)，CJK 字形另以 `cjk_x2` 決定是否放大，ASCII 字形照 `x2`。
    /// C++ 的 `x2` 同時決定兩者（Rust 版新增）。`cjk_x2 == x2` 時與 `draw_text` 相同。
    pub fn draw_text_scaled(
        &self,
        canvas: &mut Canvas,
        sprites: &SpriteManager,
        cjk: Option<&SpriteManager>,
        x: i32,
        y: i32,
        text: &str,
        highlighted: bool,
        x2: bool,
        cjk_x2: bool,
    ) {
        let sc = if x2 { 2 } else { 1 };
        let csc = if cjk_x2 { 2 } else { 1 };
        let ox = x;
        let (mut x, mut y) = (x, y);

        for ch in text.chars() {
            let code_point = ch as u32;

            if code_point == 0x0020 {
                // 空白只移動繪圖原點。
                x += self.font.default_width * sc - sc;
                continue;
            }
            if code_point == 0x000A {
                // 換行只移到下一行。
                x = ox;
                y += self.font.text_height(true) - sc;
                continue;
            }

            if let Some(g) = self.font.get_cjk_sprite_for_codepoint(cjk, code_point) {
                if let Some(cjk) = cjk {
                    cjk.draw_sprite(canvas, g.id() as i32, x, y, false, cjk_x2);
                }
                x += g.width() * csc; // 全形前進：CJK 字格相接
                continue;
            }

            if let Some(sprite) = self.get_sprite_for_codepoint_hl(sprites, code_point, highlighted) {
                let y_offset = menu_style_y_offset(&self.font, code_point, sc, &sprite, true);
                sprites.draw_sprite(canvas, sprite.id() as i32, x, y + y_offset, false, x2);

                x += sprite.width() * sc - sc;
            }
        }
    }

    /// 同 [`draw_text`](Self::draw_text)，但每個字形都以 `to_color` 上色。用來把按鈕標籤變灰：
    /// CJK 字形沒有暗亮兩組，只能這樣上色。ASCII 字形用亮色那組。
    /// 結束時把色彩調變還原成白色（不調色），讓後面假設沒有色調的選單文字照常繪製。
    pub fn draw_text_tinted(
        &self,
        canvas: &mut Canvas,
        sprites: &mut SpriteManager,
        cjk: Option<&mut SpriteManager>,
        x: i32,
        y: i32,
        text: &str,
        to_color: Color,
        x2: bool,
    ) {
        self.draw_text_tinted_scaled(canvas, sprites, cjk, x, y, text, to_color, x2, x2);
    }

    /// 同 [`draw_text_tinted`](Self::draw_text_tinted)，CJK 字形另以 `cjk_x2` 決定是否放大（Rust 版新增）。
    pub fn draw_text_tinted_scaled(
        &self,
        canvas: &mut Canvas,
        sprites: &mut SpriteManager,
        mut cjk: Option<&mut SpriteManager>,
        x: i32,
        y: i32,
        text: &str,
        to_color: Color,
        x2: bool,
        cjk_x2: bool,
    ) {
        let sc = if x2 { 2 } else { 1 };
        let csc = if cjk_x2 { 2 } else { 1 };
        let ox = x;
        let (mut x, mut y) = (x, y);

        for ch in text.chars() {
            let code_point = ch as u32;

            if code_point == 0x0020 {
                x += self.font.default_width * sc - sc;
                continue;
            }
            if code_point == 0x000A {
                x = ox;
                y += self.font.text_height(true) - sc;
                continue;
            }

            if let Some(g) = self.font.get_cjk_sprite_for_codepoint(cjk.as_deref(), code_point) {
                if let Some(cjk) = cjk.as_deref_mut() {
                    cjk.set_color_modulation(to_color);
                    cjk.draw_sprite(canvas, g.id() as i32, x, y, false, cjk_x2);
                }
                x += g.width() * csc;
                continue;
            }

            if let Some(sprite) = self.get_sprite_for_codepoint_hl(sprites, code_point, true) {
                let y_offset = menu_style_y_offset(&self.font, code_point, sc, &sprite, true);
                sprites.set_color_modulation(to_color);
                sprites.draw_sprite(canvas, sprite.id() as i32, x, y + y_offset, false, x2);
                x += sprite.width() * sc - sc;
            }
        }

        // 還原成預設（白色 = 不調色），讓下一次選單繪製正常。
        let white = Color::rgba(255, 255, 255, 255);
        sprites.set_color_modulation(white);
        if let Some(cjk) = cjk {
            cjk.set_color_modulation(white);
        }
    }
}

/// 戰場中顯示提示用的字型，對應 C++ `GameFont`。
///
/// 用與選單字型相同的 sprite，但只有大小 3，並以指定顏色上色。輸入只接受 UTF-8。
#[derive(Debug, Clone)]
pub struct GameFont {
    font: Font,
}

impl std::ops::Deref for GameFont {
    type Target = Font;
    fn deref(&self) -> &Font {
        &self.font
    }
}

impl std::ops::DerefMut for GameFont {
    fn deref_mut(&mut self) -> &mut Font {
        &mut self.font
    }
}

impl GameFont {
    pub fn new(
        sprites: &SpriteManager,
        offset: i32,
        base: u8,
        valid_chars: &str,
    ) -> Result<GameFont, InitializationFailed> {
        Ok(GameFont { font: Font::new(sprites, offset, base, valid_chars)? })
    }

    /// 在 `(x, y)` 畫文字，顏色為 `to_color`。
    ///
    /// 畫完把 CJK 圖集的色彩調變還原成白色（C++ 不還原，見模組說明）。
    pub fn draw_text(
        &self,
        canvas: &mut Canvas,
        sprites: &mut SpriteManager,
        mut cjk: Option<&mut SpriteManager>,
        x: i32,
        y: i32,
        text: &str,
        to_color: Color,
    ) {
        let sc = 1;
        let ox = x;
        let (mut x, mut y) = (x, y);

        for ch in text.chars() {
            let code_point = ch as u32;

            if code_point == 0x0020 {
                // 空白只移動繪圖原點。
                x += self.font.default_width * sc - sc;
                continue;
            }
            if code_point == 0x000A {
                // 換行只移到下一行。
                x = ox;
                y += self.font.text_height(true) - sc;
                continue;
            }

            // CJK：與 ASCII 字形一樣以色彩調變上色。
            if let Some(g) = self.font.get_cjk_sprite_for_codepoint(cjk.as_deref(), code_point) {
                if let Some(cjk) = cjk.as_deref_mut() {
                    cjk.set_color_modulation(to_color);
                    cjk.draw_sprite(canvas, g.id() as i32, x, y, false, false);
                }
                x += g.width() * sc; // 全形前進：CJK 字格相接
                continue;
            }

            // 取得字元的 sprite
            if let Some(sprite) = self.font.get_sprite_for_codepoint(sprites, code_point) {
                // 特殊字元 ':' '.' ',' '-' 要修正位置
                let y_offset = menu_style_y_offset(&self.font, code_point, sc, &sprite, false);

                sprites.set_color_modulation(to_color);
                sprites.draw_sprite(canvas, sprite.id() as i32, x, y + y_offset, false, false);

                x += sprite.width() * sc - sc;
            }
        }
        // Rust 版修正：共用的 CJK 圖集還原成不調色，避免戰場提示的顏色外洩到選單與 intro 字型。
        if let Some(cjk) = cjk {
            cjk.set_color_modulation(Color::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::PALETTE_MAX_COLOR;
    use crate::gfx::sprite_manager::GlyphBitmap;
    use crate::gfx::testutil::{SyntheticSprites, test_palette};

    fn bits(r: &FontRange) -> Vec<u8> {
        (0..=255u8).filter(|&c| r.in_range(c)).collect()
    }

    #[test]
    fn strtol_semantics() {
        assert_eq!(strtol_base0(b"0x21"), (0x21, 4));
        assert_eq!(strtol_base0(b"0X7f"), (0x7f, 4));
        assert_eq!(strtol_base0(b"42"), (42, 2));
        assert_eq!(strtol_base0(b"017"), (15, 3));
        assert_eq!(strtol_base0(b"08"), (0, 1), "8 不是 8 進位數字");
        assert_eq!(strtol_base0(b"  -5x"), (-5, 4));
        assert_eq!(strtol_base0(b"0x"), (0, 1), "0x 後面沒有數字：只讀 0");
        assert_eq!(strtol_base0(b"0xg"), (0, 1));
        assert_eq!(strtol_base0(b""), (0, 0));
        assert_eq!(strtol_base0(b"abc"), (0, 0));
        assert_eq!(strtol_base0(b"99999999999999999999999"), (i64::MAX, 23));
        assert_eq!(strtol_base0(b"-99999999999999999999999"), (i64::MIN, 24));
    }

    #[test]
    fn font_range_parsing() {
        let r = FontRange::new("0x27,0x2c-0x2f,0x41-0x5a,0x5c,0x60,0x80-0x90,0x93-0x9a,0xa0-0xa7");
        let b = bits(&r);
        assert!(b.contains(&0x27) && b.contains(&0x2c) && b.contains(&0x2f) && b.contains(&0x41) && b.contains(&0x5a));
        assert!(!b.contains(&0x28) && !b.contains(&0x2b) && !b.contains(&0x5b) && !b.contains(&0x5d));
        assert!(b.contains(&0x5c) && b.contains(&0x60) && b.contains(&0x80) && b.contains(&0x90));
        assert!(!b.contains(&0x91) && !b.contains(&0x92) && b.contains(&0x93) && b.contains(&0x9a));
        assert!(b.contains(&0xa7) && !b.contains(&0xa8));
        assert_eq!(b.len(), 1 + 4 + 26 + 1 + 1 + 17 + 8 + 8);
        assert!(!r.in_range(0));
    }

    #[test]
    fn font_range_decimal_and_quirks() {
        assert_eq!(bits(&FontRange::new("65-67,100")), [65, 66, 67, 100]);
        // 結尾多一個逗號：空區段讀成 0
        assert_eq!(bits(&FontRange::new("0x21,")), [0, 0x21]);
        // 空字串：沒有任何字元
        assert!(bits(&FontRange::new("")).is_empty());
        // 格式錯誤：停止解析，前面的保留
        assert_eq!(bits(&FontRange::new("0x21,zz,0x30")), [0x21]);
        assert_eq!(bits(&FontRange::new("0x21,5-x,0x30")), [0x21]);
        // 範圍的迄為空字串：strtol 讀不到數字，值為 0 且 endptr 指向結尾，C++ 不視為錯誤；範圍 0x30 到 0 是空的，後面的區段照常解析
        assert_eq!(bits(&FontRange::new("0x30-,0x31")), [0x31]);
        // 反向範圍沒有任何字元
        assert!(bits(&FontRange::new("0x40-0x30")).is_empty());
        // 上限 255 不會無窮迴圈
        assert_eq!(bits(&FontRange::new("0xfe-0xff")), [0xfe, 0xff]);
        // 超過 255 的值截成 uint8_t
        assert_eq!(bits(&FontRange::new("0x141")), [0x41]);
    }

    /// 128 個 sprite：編號 i 的寬度 `4 + i % 3`、高度 8；暗組索引色 `1 + i % 14`，亮組（編號 + 128）索引色 15。
    fn font_sprites() -> (SpriteManager, SyntheticSprites) {
        let mut syn = SyntheticSprites::default();
        for i in 0..128 {
            let w = 4 + i % 3;
            syn.push_raw(w, 8, &vec![(1 + i % 14) as u8; (w * 8) as usize], true);
        }
        for i in 0..128 {
            let w = 4 + i % 3;
            syn.push_raw(w, 8, &vec![15u8; (w * 8) as usize], true);
        }
        let mut m = SpriteManager::new(true, 256);
        assert!(m.load_sprites_from_data(&syn.tab, &syn.dat, &test_palette()));
        (m, syn)
    }

    fn width_of(i: i32) -> i32 {
        4 + i % 3
    }

    #[test]
    fn font_new_reads_default_size_from_a() {
        let (m, _) = font_sprites();
        let f = Font::new(&m, 0, 0, "0x21-0x5a").unwrap();
        assert_eq!(f.default_width(), width_of(65));
        assert_eq!(f.text_height(false), 8);
        assert_eq!(f.text_height(true), 16);
        // 沒有 A 的 sprite 集
        let empty = SpriteManager::new(true, 64);
        assert!(Font::new(&empty, 0, 0, "0x21-0x5a").is_err());
    }

    #[test]
    fn text_width_and_space_and_missing() {
        let (m, _) = font_sprites();
        let f = Font::new(&m, 0, 0, "0x21-0x5a").unwrap();
        // 'A'(65) 寬 6、'B'(66) 寬 4、'C'(67) 寬 5
        assert_eq!(f.text_width(&m, None, "ABC", false), (6 - 1) + (4 - 1) + (5 - 1));
        assert_eq!(f.text_width(&m, None, "ABC", true), (12 - 2) + (8 - 2) + (10 - 2));
        // 空白：預設寬度（A 的寬度）
        assert_eq!(f.text_width(&m, None, " ", false), 6 - 1);
        // 小寫對應成大寫的 sprite
        assert_eq!(f.text_width(&m, None, "abc", false), f.text_width(&m, None, "ABC", false));
        // 不在範圍的字元用 '?'(63)：寬 4 + 0 = 4
        assert_eq!(f.text_width(&m, None, "\u{00e9}", false), width_of(63) - 1); // é → cp437 0x82，不在範圍
        // 超出對照表：略過，不佔寬度
        assert_eq!(f.text_width(&m, None, "\u{4e2d}", false), 0);
        // 範圍內沒有 '?' 時，範圍外字元略過
        let g = Font::new(&m, 0, 0, "0x41-0x5a").unwrap();
        assert_eq!(g.text_width(&m, None, "!", false), 0);
        assert_eq!(g.text_width(&m, None, "A!A", false), 2 * (6 - 1));
    }

    #[test]
    fn is_printable_follows_range_and_cjk() {
        let (m, _) = font_sprites();
        let mut f = Font::new(&m, 0, 0, "0x21-0x5a").unwrap();
        assert!(f.is_printable('A' as u32));
        assert!(f.is_printable('a' as u32), "小寫經對照表成為大寫");
        assert!(!f.is_printable('!' as u32 - 1));
        assert!(!f.is_printable('{' as u32));
        assert!(!f.is_printable(0x4e2d));
        f.register_cjk_glyph(0x4e2d, 0);
        assert!(f.is_printable(0x4e2d));
        // 碼位 1600 以上、也不是已登記的 CJK：不可印
        assert!(!f.is_printable(1600));
        assert!(!f.is_printable(100_000));
    }

    fn pixel_color(m: &SpriteManager, idx: u8) -> Color {
        m.texture().unwrap().get_color_from_palette(idx as usize).unwrap()
    }

    #[test]
    fn draw_text_positions_and_special_offsets() {
        let (m, _) = font_sprites();
        let f = Font::new(&m, 0, 0, "0x21-0x7e").unwrap();
        let mut c = Canvas::new(80, 40);
        // 'A'(65, 寬 6, 色 1+65%14=10) 在 (2,3)，之後 'B' 在 x = 2 + 6 - 1
        f.draw_text(&mut c, &m, None, 2, 3, "AB", false);
        assert_eq!(c.get(2, 3), Some(pixel_color(&m, 10)));
        assert_eq!(c.get(7, 3), Some(pixel_color(&m, 1 + 66 % 14)), "B 從 x=7 起");
        // x2：放大 2 倍，原點相同
        let mut c = Canvas::new(80, 40);
        f.draw_text(&mut c, &m, None, 0, 0, "A", true);
        assert_eq!(c.get(11, 15), Some(pixel_color(&m, 10)));
        assert_eq!(c.get(12, 0), Some(Color::TRANSPARENT));
        // ':' 下移 sc、'.' 與 ',' 下移 4 sc、'-' 下移 2 sc
        for (ch, dy) in [(':', 1), ('.', 4), (',', 4), ('-', 2)] {
            let mut c = Canvas::new(40, 40);
            f.draw_text(&mut c, &m, None, 0, 10, &ch.to_string(), false);
            let want = pixel_color(&m, 1 + (ch as i32 % 14) as u8);
            assert_eq!(c.get(0, 10 + dy), Some(want), "{ch}");
            assert_eq!(c.get(0, 10 + dy - 1), Some(Color::TRANSPARENT), "{ch} 上緣");
        }
    }

    #[test]
    fn draw_text_newline_uses_text_height_true() {
        let (m, _) = font_sprites();
        let f = Font::new(&m, 0, 0, "0x21-0x7e").unwrap();
        let mut c = Canvas::new(40, 60);
        // x2 = false：換行下移 textHeight(true) - 1 = 16 - 1 = 15（C++ 預設引數）
        f.draw_text(&mut c, &m, None, 3, 2, "A\nA", false);
        assert_eq!(c.get(3, 2 + 15), Some(pixel_color(&m, 10)));
        assert_eq!(c.get(3, 2 + 8), Some(Color::TRANSPARENT));
        // x2 = true：16 - 2 = 14
        let mut c = Canvas::new(40, 60);
        f.draw_text(&mut c, &m, None, 3, 2, "A\nA", true);
        assert_eq!(c.get(3, 2 + 14), Some(pixel_color(&m, 10)));
    }

    #[test]
    fn menu_font_dark_light_and_offsets() {
        let (m, _) = font_sprites();
        // 暗組偏移 0，亮組偏移 128，base 0
        let f = MenuFont::new(&m, 0, 128, 0, "0x21-0x7e").unwrap();
        let mut c = Canvas::new(40, 40);
        f.draw_text(&mut c, &m, None, 0, 0, "A", false, false);
        assert_eq!(c.get(0, 0), Some(pixel_color(&m, 10)));
        let mut c = Canvas::new(40, 40);
        f.draw_text(&mut c, &m, None, 0, 0, "A", true, false);
        assert_eq!(c.get(0, 0), Some(pixel_color(&m, 15)));
        // '.'：y 偏移 = 預設高度 * sc - sprite 高度 * sc = 0（高度都是 8）
        let mut c = Canvas::new(40, 40);
        f.draw_text(&mut c, &m, None, 0, 5, ".", true, false);
        assert_eq!(c.get(0, 5), Some(pixel_color(&m, 15)));
        // ':' 下移 sc
        let mut c = Canvas::new(40, 40);
        f.draw_text(&mut c, &m, None, 0, 5, ":", true, true);
        assert_eq!(c.get(0, 5 + 2), Some(pixel_color(&m, 15)));
        // 寬度與 Font 一致（繼承）
        assert_eq!(f.text_width(&m, None, "ABC", false), 5 + 3 + 4);
    }

    #[test]
    fn menu_font_underscore_offset_with_shorter_sprite() {
        // '_'(95) 的 sprite 高度 4，預設高度 8：y 偏移 = 8*sc - 4*sc。
        let mut syn = SyntheticSprites::default();
        for i in 0..128 {
            let h = if i == 95 { 4 } else { 8 };
            syn.push_raw(5, h, &vec![9u8; (5 * h) as usize], true);
        }
        let mut m = SpriteManager::new(true, 256);
        assert!(m.load_sprites_from_data(&syn.tab, &syn.dat, &test_palette()));
        let f = MenuFont::new(&m, 0, 0, 0, "0x21-0x7e").unwrap();
        let mut c = Canvas::new(20, 30);
        f.draw_text(&mut c, &m, None, 0, 0, "_", false, false);
        assert_eq!(c.get(0, 3), Some(Color::TRANSPARENT));
        assert_eq!(c.get(0, 4), Some(pixel_color(&m, 9)));
        // '/'：置中 (8*sc)/2 - (h*sc)/2；這裡 '/' 高 8 → 0
        let mut c = Canvas::new(20, 30);
        f.draw_text(&mut c, &m, None, 0, 0, "_", false, true);
        assert_eq!(c.get(0, 7), Some(Color::TRANSPARENT));
        assert_eq!(c.get(0, 8), Some(pixel_color(&m, 9)));
    }

    /// CJK 圖集：兩個 16×16 字形（U+4E2D 滿格、U+6587 只有左上角一點）和一個 12×12。
    fn cjk_atlas() -> SpriteManager {
        let full: Vec<u8> = vec![252; 256];
        let mut dot: Vec<u8> = vec![255; 256];
        dot[0] = 252;
        let small: Vec<u8> = vec![252; 144];
        let glyphs = [
            GlyphBitmap { width: 16, height: 16, pixels: &full },
            GlyphBitmap { width: 16, height: 16, pixels: &dot },
            GlyphBitmap { width: 12, height: 12, pixels: &small },
        ];
        let mut pal = test_palette();
        pal[252] = Color::rgb(254, 254, 254);
        let mut m = SpriteManager::new(true, 128);
        assert!(m.load_glyph_sprites(&glyphs, &pal));
        m
    }

    fn cjk_font(m: &SpriteManager) -> Font {
        let mut f = Font::new(m, 0, 0, "0x21-0x7e").unwrap();
        f.register_cjk_glyph(0x4e2d, 0);
        f.register_cjk_glyph(0x6587, 1);
        f.register_cjk_glyph(0x5c0f, 2);
        f.set_cjk_sprites(Some(CjkAtlasId::Px16));
        f
    }

    #[test]
    fn cjk_glyphs_are_full_width_and_bypass_cp437() {
        let (m, _) = font_sprites();
        let atlas = cjk_atlas();
        let f = cjk_font(&m);
        assert_eq!(f.cjk_atlas(), Some(CjkAtlasId::Px16));
        assert_eq!(f.cjk_glyph_count(), 3);
        // 寬度：16 / 12，不扣 sc
        assert_eq!(f.text_width(&m, Some(&atlas), "\u{4e2d}", false), 16);
        assert_eq!(f.text_width(&m, Some(&atlas), "\u{4e2d}", true), 32);
        assert_eq!(f.text_width(&m, Some(&atlas), "\u{5c0f}", false), 12);
        assert_eq!(f.text_width(&m, Some(&atlas), "\u{4e2d}\u{6587}", false), 32);
        // 沒有 CJK 圖集時，這些碼位超出 cp437 對照表，不佔寬度
        assert_eq!(f.text_width(&m, None, "\u{4e2d}", false), 0);
        // 繪製：第二個字形從 x = 16
        let mut c = Canvas::new(60, 20);
        f.draw_text(&mut c, &m, Some(&atlas), 1, 2, "\u{4e2d}\u{6587}", false);
        assert_eq!(c.get(1, 2), Some(Color::rgb(254, 254, 254)));
        assert_eq!(c.get(16, 17), Some(Color::rgb(254, 254, 254)));
        assert_eq!(c.get(1 + 16, 2), Some(Color::rgb(254, 254, 254)), "第二個字形的左上點");
        assert_eq!(c.get(1 + 17, 2), Some(Color::TRANSPARENT));
        assert_eq!(c.get(1 + 16, 3), Some(Color::TRANSPARENT));
        // CJK 與 ASCII 混排：'A' 接在 CJK 字形後面
        let mut c = Canvas::new(60, 20);
        f.draw_text(&mut c, &m, Some(&atlas), 0, 0, "\u{4e2d}A", false);
        assert_eq!(c.get(16, 0), Some(pixel_color(&m, 10)));
    }

    #[test]
    fn tinted_menu_text_restores_white_but_game_font_does_not() {
        let (mut m, _) = font_sprites();
        let mut atlas = cjk_atlas();
        let f = MenuFont::new(&m, 0, 128, 0, "0x21-0x7e").unwrap();
        // 把 cjk 綁到字型上。
        let mut mf = f.clone();
        mf.register_cjk_glyph(0x4e2d, 0);
        mf.set_cjk_sprites(Some(CjkAtlasId::Px16));
        let grey = Color::rgb(104, 124, 104);

        let mut c = Canvas::new(40, 20);
        mf.draw_text_tinted(&mut c, &mut m, Some(&mut atlas), 0, 0, "\u{4e2d}", grey, false);
        // CJK 白字 254：254 * 104 / 255 = 103.6、254 * 124 / 255 = 123.5，四捨五入
        assert_eq!(c.get(0, 0), Some(Color::rgb(104, 124, 104)));
        // 之後選單字型畫 CJK 不再有色調
        let mut c = Canvas::new(40, 20);
        mf.draw_text(&mut c, &m, Some(&atlas), 0, 0, "\u{4e2d}", false, false);
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 254, 254)));
        // ASCII 以亮組著色：亮組索引 15，色 test_palette()[15]
        let mut c = Canvas::new(40, 20);
        mf.draw_text_tinted(&mut c, &mut m, Some(&mut atlas), 0, 0, "A", grey, false);
        let base = pixel_color(&m, 15);
        let want = Color::rgb(
            crate::gfx::texture::modulate_channel(base.r, 104),
            crate::gfx::texture::modulate_channel(base.g, 124),
            crate::gfx::texture::modulate_channel(base.b, 104),
        );
        assert_eq!(c.get(0, 0), Some(want));
        let mut c = Canvas::new(40, 20);
        mf.draw_text(&mut c, &m, None, 0, 0, "A", true, false);
        assert_eq!(c.get(0, 0), Some(base), "還原成白色");
        // 沒有 CJK 圖集也不會 panic
        mf.draw_text_tinted(&mut c, &mut m, None, 0, 0, "A", grey, false);

        // GameFont：畫完把 CJK 圖集還原成白色（C++ 不還原，Rust 刻意修正）。
        let gf = {
            let mut g = GameFont::new(&m, 0, 0, "0x21-0x7e").unwrap();
            g.register_cjk_glyph(0x4e2d, 0);
            g.set_cjk_sprites(Some(CjkAtlasId::Px16));
            g
        };
        let red = Color::rgb(255, 0, 0);
        let mut c = Canvas::new(40, 20);
        gf.draw_text(&mut c, &mut m, Some(&mut atlas), 0, 0, "\u{4e2d}", red);
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 0, 0)));
        let mut c = Canvas::new(40, 20);
        mf.draw_text(&mut c, &m, Some(&atlas), 0, 0, "\u{4e2d}", false, false);
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 254, 254)), "戰場字型的顏色不外洩到選單字型");
    }

    #[test]
    fn game_font_ascii_offsets() {
        let (mut m, _) = font_sprites();
        let g = GameFont::new(&m, 0, 0, "0x21-0x7e").unwrap();
        let mut c = Canvas::new(40, 30);
        g.draw_text(&mut c, &mut m, None, 0, 0, "A", Color::WHITE);
        assert_eq!(c.get(0, 0), Some(pixel_color(&m, 10)));
        // ':' 下移 1
        let mut c = Canvas::new(40, 30);
        g.draw_text(&mut c, &mut m, None, 0, 4, ":", Color::WHITE);
        assert_eq!(c.get(0, 5), Some(pixel_color(&m, 1 + 58 % 14)));
        // '_' 在 GameFont 沒有特別處理
        let mut c = Canvas::new(40, 30);
        g.draw_text(&mut c, &mut m, None, 0, 4, "_", Color::WHITE);
        assert_eq!(c.get(0, 4), Some(pixel_color(&m, 1 + 95 % 14)));
        // 換行用 textHeight(true) - 1 = 15
        let mut c = Canvas::new(40, 40);
        g.draw_text(&mut c, &mut m, None, 0, 0, "A\nA", Color::WHITE);
        assert_eq!(c.get(0, 15), Some(pixel_color(&m, 10)));
    }

    #[test]
    fn question_mark_fallback_uses_matching_offset() {
        let (m, _) = font_sprites();
        // 亮組的 '?' 用亮組偏移
        let f = MenuFont::new(&m, 0, 128, 0, "0x21-0x5a").unwrap();
        let mut c = Canvas::new(20, 20);
        f.draw_text(&mut c, &m, None, 0, 0, "\u{00e9}", true, false); // 不在範圍
        assert_eq!(c.get(0, 0), Some(pixel_color(&m, 15)));
        let mut c = Canvas::new(20, 20);
        f.draw_text(&mut c, &m, None, 0, 0, "\u{00e9}", false, false);
        assert_eq!(c.get(0, 0), Some(pixel_color(&m, 1 + 63 % 14)));
    }

    #[test]
    fn palette_len_sanity() {
        assert_eq!(test_palette().len(), PALETTE_MAX_COLOR);
    }
}
