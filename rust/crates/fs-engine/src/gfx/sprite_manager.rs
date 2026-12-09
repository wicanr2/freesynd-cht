// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/spritemanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/spritemanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 一組 `.tab`／`.dat` 的 sprite 集。載入時把所有 sprite 依高度由大到小、同高時寬度由小到大排序，
//! 用 [`SpriteManager::get_insert_point`] 的堆疊演算法排進一張 8 位元圖集，再交給 [`Texture`] 轉成可繪製的貼圖。
//! 這個圖集排法與 C++ 逐步相同（包含每個 sprite 複製 `stride` 而非 `width` 個位元組的細節），所以畫出來的像素一致。
//!
//! 與 C++ 的差異：
//! - 一般 sprite 集的圖集緩衝區 C++ 沒有初始化，空白處的內容不確定；Rust 填 255（透明）。繪製只取 sprite 自己的矩形，不受影響。
//! - [`SpriteManager::load_glyph_sprites`] 在字形排不進圖集時回傳 `false`；C++ 會寫到緩衝區外。
//! - 沒有 `setColorModulation` 以外的 SDL 狀態；繪圖函式多一個 `&mut Canvas` 參數。

use crate::common::{Color, InitializationFailed, Palette, Point2D};
use crate::gfx::sprite::{Sprite, SpriteTabEntry};
use crate::gfx::texture::Texture;
use fs_utils::io::file::FilePaths;

/// 記錄一個 sprite 在圖集中的位置，排版用。對應 C++ `SpriteInsert`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteInsert {
    /// sprite 的位置。
    pub inserted_at: Point2D,
    pub width: i32,
    pub height: i32,
}

/// 已解碼的 8 位元字形，供 [`SpriteManager::load_glyph_sprites`] 使用。對應 C++ `SpriteManager::GlyphBitmap`。
#[derive(Debug, Clone, Copy)]
pub struct GlyphBitmap<'a> {
    pub width: i32,
    pub height: i32,
    /// `width × height` 個調色盤索引，列與列之間沒有填補。
    pub pixels: &'a [u8],
}

/// 一組 sprite，對應 C++ `SpriteManager`。
#[derive(Clone)]
pub struct SpriteManager {
    sprites: Vec<Sprite>,
    sprite_count: i32,
    is_rle: bool,
    spriteset_texture: Option<Texture>,
    texture_width: usize,
}

impl std::fmt::Debug for SpriteManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpriteManager")
            .field("sprite_count", &self.sprite_count)
            .field("is_rle", &self.is_rle)
            .field("texture_width", &self.texture_width)
            .field("has_texture", &self.spriteset_texture.is_some())
            .finish()
    }
}

/// 依高度由大到小、同高時寬度由小到大排序（穩定）。
///
/// C++ 逐筆以插入排序放進 `std::list`：插在第一個「高度較小，或高度相同但寬度較大」的項目前面。
/// 這等於以 (高度降冪、寬度升冪) 為鍵的穩定排序。
fn sort_entries(entries: &mut [SpriteTabEntry]) {
    entries.sort_by_key(|e| (std::cmp::Reverse(e.height), e.width));
}

impl SpriteManager {
    /// 選單 sprite 集貼圖的邊長。選 512 是因為它是 2 的次方，又足以放下所有 sprite。
    pub const MENU_SPRITES_TEXTURE_WIDTH: usize = 512;

    /// `rle` 表示原檔以 RLE 儲存；`texture_width` 是圖集貼圖的邊長。
    pub fn new(rle: bool, texture_width: usize) -> SpriteManager {
        SpriteManager { sprites: Vec::new(), sprite_count: 0, is_rle: rle, spriteset_texture: None, texture_width }
    }

    /// 清除已載入的 sprite（貼圖保留，與 C++ 相同）。
    pub fn clear(&mut self) {
        self.sprites.clear();
        self.sprite_count = 0;
    }

    /// 從 `.tab`／`.dat` 檔載入。
    ///
    /// 讀檔失敗或圖集貼圖建立失敗時回傳 `InitializationFailed`。
    pub fn load_sprites(
        &mut self,
        paths: &FilePaths,
        tab_file: &str,
        dat_file: &str,
        palette: &Palette,
    ) -> Result<(), InitializationFailed> {
        log::debug!(target: "SpriteManager", "Loading sprites from files {tab_file}");
        let tab_data = paths
            .load_original_file(tab_file)
            .map_err(|_| InitializationFailed(format!("Failed reading file {tab_file}")))?;
        let data = paths
            .load_original_file(dat_file)
            .map_err(|_| InitializationFailed(format!("Failed reading file {dat_file}")))?;

        if self.load_sprites_from_data(&tab_data, &data, palette) {
            log::debug!(target: "SpriteManager", "{} sprites loaded", tab_data.len() / Sprite::TAB_ENTRY_SIZE);
            Ok(())
        } else {
            Err(InitializationFailed("Failed loading menu sprites".to_string()))
        }
    }

    /// 從記憶體中的 `.tab`／`.dat` 內容載入（C++ 的 protected 多載）。sprite 數量為 `tab_data.len() / 6`。
    pub fn load_sprites_from_data(&mut self, tab_data: &[u8], sprite_data: &[u8], palette: &Palette) -> bool {
        self.sprite_count = (tab_data.len() / Sprite::TAB_ENTRY_SIZE) as i32;
        let count = self.sprite_count as usize;

        // 依大小排序，大的先放。
        let mut sprite_list = self.read_and_sort_tab_entries(tab_data);

        self.sprites = vec![Sprite::new(); count];
        let tw = self.texture_width;
        let mut sprite_buffer = vec![255u8; tw * tw];

        // 這個堆疊記錄同一排已放進去的 sprite。
        let mut sprite_stack: Vec<SpriteInsert> = Vec::new();

        for entry in sprite_list.drain(..) {
            if entry.sprite_id < count {
                let sprite =
                    self.read_sprite_data_and_copy_to_buffer(sprite_data, entry, &mut sprite_stack, &mut sprite_buffer);
                self.sprites[entry.sprite_id] = sprite;
            }
        }

        self.build_texture(&sprite_buffer, palette)
    }

    /// 由 `sprite_buffer`（邊長 `texture_width`，透明索引 255）建立圖集貼圖並套上調色盤。
    fn build_texture(&mut self, sprite_buffer: &[u8], palette: &Palette) -> bool {
        let tw = self.texture_width as i32;
        let mut tex = Texture::new();
        let mut res = tex.create_8bits_surface_from_data(sprite_buffer, tw, tw, 255);
        if res {
            res = tex.set_palette(palette);
            if res {
                res = tex.load_texture_from_surface();
            }
        }
        self.spriteset_texture = Some(tex);
        res
    }

    /// 從已解碼的 8 位元字形載入，供 CJK 字型使用。對應 C++ `loadGlyphSprites`。
    ///
    /// 排版與一般 sprite 集相同（高度由大到小，再寬度由小到大）。字形的索引要在 0 到 254 之間，255 是透明。
    /// 字形寬高先轉成 `u8` 再排版，與 C++ 的 `static_cast<uint8_t>` 相同。
    /// 沒有字形、或字形排不進圖集（超出邊長）時回傳 `false`。
    pub fn load_glyph_sprites(&mut self, glyphs: &[GlyphBitmap], palette: &Palette) -> bool {
        if glyphs.is_empty() {
            return false;
        }

        let mut sprite_list: Vec<SpriteTabEntry> = glyphs
            .iter()
            .enumerate()
            .map(|(i, g)| SpriteTabEntry {
                sprite_id: i,
                sprite_offset: 0,
                width: (g.width as u8) as i32,
                height: (g.height as u8) as i32,
            })
            .collect();
        sort_entries(&mut sprite_list);

        self.sprite_count = glyphs.len() as i32;
        self.sprites = vec![Sprite::new(); glyphs.len()];
        let tw = self.texture_width;
        let mut sprite_buffer = vec![255u8; tw * tw]; // 255 = 透明

        let mut sprite_stack: Vec<SpriteInsert> = Vec::new();
        for entry in sprite_list {
            let mut sprite = Sprite::from_entry(entry);
            self.get_insert_point(&mut sprite, &mut sprite_stack);

            // 直接把已解碼的像素複製進圖集，不經 Sprite::copy_to_buffer（那個函式吃原版格式解出的 stride 緩衝區）。
            let src = glyphs[entry.sprite_id].pixels;
            let pos = sprite.texture_location();
            let (w, h) = (sprite.width() as usize, sprite.height() as usize);
            for row in 0..h {
                let y = pos.y as usize + row;
                let d = y * tw + pos.x as usize;
                let s = row * w;
                if y >= tw || pos.x as usize + w > tw || s + w > src.len() {
                    log::error!(target: "SpriteManager", "loadGlyphSprites: glyph {} does not fit in the {tw}x{tw} atlas", entry.sprite_id);
                    return false;
                }
                sprite_buffer[d..d + w].copy_from_slice(&src[s..s + w]);
            }

            sprite_stack.push(SpriteInsert { inserted_at: pos, width: sprite.width(), height: sprite.height() });
            self.sprites[entry.sprite_id] = sprite;
        }

        self.build_texture(&sprite_buffer, palette)
    }

    /// 是否已載入 sprite。
    pub fn loaded(&self) -> bool {
        self.sprite_count != 0
    }

    /// 已載入的 sprite 數量。
    pub fn sprite_count(&self) -> i32 {
        self.sprite_count
    }

    /// 圖集貼圖。尚未載入時為 `None`。
    pub fn texture(&self) -> Option<&Texture> {
        self.spriteset_texture.as_ref()
    }

    /// 換調色盤並重建貼圖。尚未載入時回傳 `false`（C++ 會對空指標呼叫）。
    pub fn set_palette(&mut self, new_palette: &Palette) -> bool {
        match self.spriteset_texture.as_mut() {
            Some(tex) => tex.set_palette(new_palette) && tex.load_texture_from_surface(),
            None => false,
        }
    }

    /// 設定繪製時的色彩調變，對應 `setColorModulation`。白色 `(255,255,255,255)` 表示不調色。
    pub fn set_color_modulation(&mut self, color: Color) {
        if let Some(tex) = self.spriteset_texture.as_mut() {
            tex.set_color_modulation(color);
        }
    }

    /// 取得指定編號的 sprite。編號超出範圍時記錄錯誤並回傳 `None`。
    pub fn sprite(&self, sprite_num: i32) -> Option<&Sprite> {
        if sprite_num >= self.sprite_count || sprite_num < 0 {
            log::error!(target: "SpriteManager", "spriteNum {sprite_num} is out of bound!");
            return None;
        }
        self.sprites.get(sprite_num as usize)
    }

    /// 在 `(x, y)` 畫出 sprite，可水平翻轉、可放大 2 倍。編號無效時不畫，仍回傳 `true`（與 C++ 相同）。
    pub fn draw_sprite(
        &self,
        canvas: &mut crate::gfx::canvas::Canvas,
        sprite_num: i32,
        x: i32,
        y: i32,
        flipped: bool,
        x2: bool,
    ) -> bool {
        let ratio = if x2 { 2 } else { 1 };
        if let (Some(sp), Some(tex)) = (self.sprite(sprite_num), self.spriteset_texture.as_ref()) {
            tex.render_extended(
                canvas,
                sp.texture_location(),
                Point2D::new(x, y),
                sp.width(),
                sp.height(),
                ratio,
                flipped,
            );
        }
        true
    }

    /// 除錯用：不經 sprite 位置，直接畫圖集貼圖的一塊。
    pub fn draw_texture(
        &self,
        canvas: &mut crate::gfx::canvas::Canvas,
        src: Point2D,
        dst: Point2D,
        width: i32,
        height: i32,
    ) -> bool {
        if let Some(tex) = self.spriteset_texture.as_ref() {
            tex.render(canvas, src, dst, width, height);
        }
        true
    }

    /// 讀 `.tab` 的每一筆並排序。
    fn read_and_sort_tab_entries(&self, tab_data: &[u8]) -> Vec<SpriteTabEntry> {
        let mut list: Vec<SpriteTabEntry> =
            (0..self.sprite_count as usize).map(|i| Sprite::read_tab_entry(tab_data, i)).collect();
        sort_entries(&mut list);
        list
    }

    /// 解出 sprite 像素並複製進圖集緩衝區，回傳初始化 sprite 陣列用的 `Sprite`。
    fn read_sprite_data_and_copy_to_buffer(
        &self,
        sprites_data: &[u8],
        entry: SpriteTabEntry,
        sprite_stack: &mut Vec<SpriteInsert>,
        sprite_buffer: &mut [u8],
    ) -> Sprite {
        let mut sprite = Sprite::from_entry(entry);

        self.get_insert_point(&mut sprite, sprite_stack);
        let sprite_pixels = sprite.load_sprite(sprites_data, &entry, self.is_rle);
        if let Some(pixels) = &sprite_pixels {
            sprite_stack.push(SpriteInsert {
                inserted_at: sprite.texture_location(),
                width: sprite.width(),
                height: sprite.height(),
            });
            let tw = self.texture_width as i32;
            sprite.copy_to_buffer(pixels, sprite_buffer, tw, tw);
        }
        sprite
    }

    /// 找出 sprite 在圖集貼圖中的位置。
    ///
    /// sprite 已依大小排序，大的先放。先試著接在最後放進去的 sprite 右邊；放不下時，
    /// 從堆疊往回找第一個夠高、可以放在它下方的位置，找不到就換新的一排。
    /// 呼叫會改動堆疊（放不下時彈出），即使 sprite 沒有像素也一樣。
    pub fn get_insert_point(&self, sprite: &mut Sprite, sprite_stack: &mut Vec<SpriteInsert>) {
        let mut insert_at = Point2D::new(0, 0);
        if let Some(&last) = sprite_stack.last() {
            let mut top_sprite = last;
            // 看最後放進去的 sprite，檢查能不能接在同一排。
            insert_at.x = top_sprite.inserted_at.x + top_sprite.width;
            insert_at.y = top_sprite.inserted_at.y;
            if (insert_at.x + sprite.stride()) as i64 >= self.texture_width as i64 {
                // 放不下：往下找第一個夠高的 sprite，或換新的一排。
                while !sprite_stack.is_empty() {
                    let current_height = top_sprite.height;
                    insert_at.y = top_sprite.inserted_at.y + current_height;
                    loop {
                        // do { ... } while (!empty && top.height == currentHeight)
                        top_sprite = *sprite_stack.last().expect("堆疊非空");
                        insert_at.x = top_sprite.inserted_at.x;
                        sprite_stack.pop();
                        match sprite_stack.last() {
                            Some(t) if t.height == current_height => {}
                            _ => break,
                        }
                    }

                    match sprite_stack.last() {
                        None => {
                            // 堆疊空了，換行。
                            break;
                        }
                        Some(&t) => {
                            top_sprite = t;
                            if top_sprite.inserted_at.y + top_sprite.height > insert_at.y + sprite.height() {
                                break;
                            }
                        }
                    }
                }
            }
        }

        sprite.set_texture_location(insert_at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::PALETTE_MAX_COLOR;
    use crate::gfx::canvas::Canvas;
    use crate::gfx::testutil::{Lcg, SyntheticSprites, test_palette};

    #[test]
    fn sort_is_height_desc_then_width_asc_stable() {
        let mk = |id, w, h| SpriteTabEntry { sprite_id: id, sprite_offset: 0, width: w, height: h };
        let mut v = vec![mk(0, 5, 3), mk(1, 9, 8), mk(2, 4, 8), mk(3, 5, 3), mk(4, 4, 8), mk(5, 1, 1)];
        sort_entries(&mut v);
        let ids: Vec<usize> = v.iter().map(|e| e.sprite_id).collect();
        assert_eq!(ids, [2, 4, 1, 0, 3, 5]);
    }

    #[test]
    fn sort_matches_cpp_insertion_algorithm() {
        // C++ 的插入排序，逐字照抄做對照。
        fn cpp_insert(list: &mut Vec<SpriteTabEntry>, entry: SpriteTabEntry) {
            let mut pos = list.len();
            for (i, it) in list.iter().enumerate() {
                if it.height < entry.height || (it.height == entry.height && it.width > entry.width) {
                    pos = i;
                    break;
                }
            }
            list.insert(pos, entry);
        }
        let mut rng = Lcg::new(7);
        let entries: Vec<SpriteTabEntry> = (0..300)
            .map(|i| SpriteTabEntry {
                sprite_id: i,
                sprite_offset: 0,
                width: rng.below(12) as i32,
                height: rng.below(9) as i32,
            })
            .collect();
        let mut expected = Vec::new();
        for e in &entries {
            cpp_insert(&mut expected, *e);
        }
        let mut got = entries.clone();
        sort_entries(&mut got);
        assert_eq!(got, expected);
    }

    fn sprite_with(w: i32, h: i32) -> Sprite {
        Sprite::from_entry(SpriteTabEntry { sprite_id: 0, sprite_offset: 0, width: w, height: h })
    }

    #[test]
    fn insert_point_walkthrough() {
        let mgr = SpriteManager::new(true, 64);
        let mut stack = Vec::new();
        let place = |stack: &mut Vec<SpriteInsert>, w, h| {
            let mut s = sprite_with(w, h);
            mgr.get_insert_point(&mut s, stack);
            let p = s.texture_location();
            stack.push(SpriteInsert { inserted_at: p, width: w, height: h });
            (p.x, p.y)
        };
        // 寬 20（stride 24）高 10 的 sprite：第 1、2 個放在第一排，第 3 個放不下（40+24 >= 64）換排。
        assert_eq!(place(&mut stack, 20, 10), (0, 0));
        assert_eq!(place(&mut stack, 20, 10), (20, 0));
        assert_eq!(place(&mut stack, 20, 10), (0, 10));
        assert_eq!(place(&mut stack, 20, 10), (20, 10));
        assert_eq!(place(&mut stack, 20, 10), (0, 20));
    }

    #[test]
    fn insert_point_reuses_gap_under_shorter_sprites() {
        // 第一排：高 10 的 sprite 後面接高 4 的 sprite。第二個高 4 的 sprite 放不下時，
        // 彈出同高的項目，下方空間（y=4 起算）夠高就放在高 4 的 sprite 下方。
        let mgr = SpriteManager::new(true, 64);
        let mut stack = vec![
            SpriteInsert { inserted_at: Point2D::new(0, 0), width: 30, height: 10 },
            SpriteInsert { inserted_at: Point2D::new(30, 0), width: 20, height: 4 },
        ];
        let mut s = sprite_with(16, 4); // stride 16：50+16 >= 64 放不下
        mgr.get_insert_point(&mut s, &mut stack);
        // currentHeight=4 → y=0+4；彈出 (30,0)；下一個 top 高度 10 != 4，停止彈出。
        // 堆疊不空，top=(0,0,30,10)：0+10 > 4+4 → break。位置 (30, 4)。
        assert_eq!(s.texture_location(), Point2D::new(30, 4));
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn insert_point_new_row_when_stack_runs_out() {
        let mgr = SpriteManager::new(true, 32);
        let mut stack = vec![SpriteInsert { inserted_at: Point2D::new(0, 0), width: 30, height: 5 }];
        let mut s = sprite_with(8, 5);
        mgr.get_insert_point(&mut s, &mut stack);
        assert_eq!(s.texture_location(), Point2D::new(0, 5));
        assert!(stack.is_empty());
    }

    fn load_synthetic(rle: bool, tw: usize, n: usize, seed: u64) -> (SpriteManager, SyntheticSprites) {
        let syn = SyntheticSprites::generate(n, rle, seed);
        let mut mgr = SpriteManager::new(rle, tw);
        assert!(mgr.load_sprites_from_data(&syn.tab, &syn.dat, &test_palette()));
        (mgr, syn)
    }

    #[test]
    fn atlas_regions_equal_direct_decode_rle() {
        let (mgr, syn) = load_synthetic(true, 256, 150, 11);
        check_atlas(&mgr, &syn, true, 256);
    }

    #[test]
    fn atlas_regions_equal_direct_decode_blocks() {
        let (mgr, syn) = load_synthetic(false, 256, 150, 12);
        check_atlas(&mgr, &syn, false, 256);
    }

    fn check_atlas(mgr: &SpriteManager, syn: &SyntheticSprites, rle: bool, tw: usize) {
        assert_eq!(mgr.sprite_count() as usize, syn.expected.len());
        let atlas = mgr.texture().unwrap().surface_pixels().unwrap();
        assert_eq!(atlas.len(), tw * tw);
        let mut nonzero = 0;
        for (i, exp) in syn.expected.iter().enumerate() {
            let sp = mgr.sprite(i as i32).unwrap();
            assert_eq!((sp.width(), sp.height()), (exp.width, exp.height), "尺寸 #{i}");
            // 直接解碼
            let e = Sprite::read_tab_entry(&syn.tab, i);
            let direct = sp.load_sprite(&syn.dat, &e, rle);
            if exp.width == 0 || exp.height == 0 {
                assert!(direct.is_none());
                continue;
            }
            nonzero += 1;
            let direct = direct.unwrap();
            let stride = sp.stride() as usize;
            let loc = sp.texture_location();
            for y in 0..exp.height as usize {
                for x in 0..exp.width as usize {
                    let want = exp.pixels[y * exp.width as usize + x];
                    assert_eq!(direct[y * stride + x], want, "直接解碼 #{i} ({x},{y})");
                    let got = atlas[(loc.y as usize + y) * tw + loc.x as usize + x];
                    assert_eq!(got, want, "圖集 #{i} ({x},{y}) @({},{})", loc.x, loc.y);
                }
            }
        }
        assert!(nonzero > 100);
    }

    #[test]
    fn sprites_do_not_overlap_in_atlas() {
        let (mgr, _) = load_synthetic(true, 256, 150, 21);
        let mut rects = Vec::new();
        for i in 0..mgr.sprite_count() {
            let s = mgr.sprite(i).unwrap();
            if s.width() > 0 && s.height() > 0 {
                let l = s.texture_location();
                rects.push((i, l.x, l.y, l.x + s.width(), l.y + s.height()));
            }
        }
        for a in 0..rects.len() {
            for b in a + 1..rects.len() {
                let (_, ax0, ay0, ax1, ay1) = rects[a];
                let (_, bx0, by0, bx1, by1) = rects[b];
                let overlap = ax0 < bx1 && bx0 < ax1 && ay0 < by1 && by0 < ay1;
                assert!(!overlap, "sprite {} 與 {} 重疊", rects[a].0, rects[b].0);
            }
        }
    }

    #[test]
    fn draw_sprite_flip_and_x2() {
        // 2×2 的 sprite：索引 1 2 / 3 4，透明為 255。
        let mut syn = SyntheticSprites::default();
        syn.push_raw(2, 2, &[1, 2, 3, 4], true);
        let mut mgr = SpriteManager::new(true, 64);
        let mut pal = test_palette();
        for i in 1..=4u8 {
            pal[i as usize] = Color::rgb(i * 10, 0, 0);
        }
        assert!(mgr.load_sprites_from_data(&syn.tab, &syn.dat, &pal));
        let mut c = Canvas::new(8, 8);
        assert!(mgr.draw_sprite(&mut c, 0, 1, 1, false, false));
        assert_eq!(c.get(1, 1).unwrap().r, 10);
        assert_eq!(c.get(2, 1).unwrap().r, 20);
        assert_eq!(c.get(1, 2).unwrap().r, 30);
        // 翻轉
        let mut c = Canvas::new(8, 8);
        mgr.draw_sprite(&mut c, 0, 0, 0, true, false);
        assert_eq!(c.get(0, 0).unwrap().r, 20);
        assert_eq!(c.get(1, 0).unwrap().r, 10);
        // 放大 2 倍
        let mut c = Canvas::new(8, 8);
        mgr.draw_sprite(&mut c, 0, 0, 0, false, true);
        assert_eq!(c.get(0, 0).unwrap().r, 10);
        assert_eq!(c.get(1, 1).unwrap().r, 10);
        assert_eq!(c.get(2, 0).unwrap().r, 20);
        assert_eq!(c.get(3, 3).unwrap().r, 40);
        // 無效編號：不畫、回傳 true
        let mut c = Canvas::new(8, 8);
        assert!(mgr.draw_sprite(&mut c, 5, 0, 0, false, false));
        assert!(mgr.draw_sprite(&mut c, -1, 0, 0, false, false));
        assert!(c.pixels().iter().all(|&p| p == 0));
    }

    #[test]
    fn set_palette_rebuilds_texture_and_modulation_applies() {
        let mut syn = SyntheticSprites::default();
        syn.push_raw(1, 1, &[7], true);
        let mut mgr = SpriteManager::new(true, 32);
        let mut pal = test_palette();
        pal[7] = Color::rgb(200, 100, 50);
        assert!(mgr.load_sprites_from_data(&syn.tab, &syn.dat, &pal));
        let mut c = Canvas::new(2, 2);
        mgr.draw_sprite(&mut c, 0, 0, 0, false, false);
        assert_eq!(c.get(0, 0), Some(Color::rgb(200, 100, 50)));
        pal[7] = Color::rgb(1, 2, 3);
        assert!(mgr.set_palette(&pal));
        let mut c = Canvas::new(2, 2);
        mgr.draw_sprite(&mut c, 0, 0, 0, false, false);
        assert_eq!(c.get(0, 0), Some(Color::rgb(1, 2, 3)));
        // 色彩調變
        mgr.set_color_modulation(Color::rgb(255, 0, 0));
        let mut c = Canvas::new(2, 2);
        mgr.draw_sprite(&mut c, 0, 0, 0, false, false);
        assert_eq!(c.get(0, 0), Some(Color::rgb(1, 0, 0)));
    }

    #[test]
    fn unloaded_manager_is_safe() {
        let mut m = SpriteManager::new(true, 64);
        assert!(!m.loaded());
        assert!(!m.set_palette(&test_palette()));
        let mut c = Canvas::new(4, 4);
        assert!(m.draw_sprite(&mut c, 0, 0, 0, false, false));
        assert!(m.sprite(0).is_none());
    }

    #[test]
    fn glyph_sprites_pack_and_draw() {
        let g0: Vec<u8> = (0..16 * 16).map(|i| if i % 2 == 0 { 252 } else { 255 }).collect();
        let g1: Vec<u8> = vec![252; 12 * 12];
        let g2: Vec<u8> = vec![253; 16 * 16];
        let glyphs = [
            GlyphBitmap { width: 16, height: 16, pixels: &g0 },
            GlyphBitmap { width: 12, height: 12, pixels: &g1 },
            GlyphBitmap { width: 16, height: 16, pixels: &g2 },
        ];
        let mut mgr = SpriteManager::new(true, 64);
        let mut pal = test_palette();
        pal[252] = Color::rgb(254, 254, 254);
        pal[253] = Color::rgb(0, 0, 253);
        assert!(mgr.load_glyph_sprites(&glyphs, &pal));
        assert_eq!(mgr.sprite_count(), 3);
        // 排序：高 16 寬 16 的 0、2 在前，12×12 在後。
        assert_eq!(mgr.sprite(0).unwrap().texture_location(), Point2D::new(0, 0));
        assert_eq!(mgr.sprite(2).unwrap().texture_location(), Point2D::new(16, 0));
        assert_eq!(mgr.sprite(1).unwrap().texture_location(), Point2D::new(32, 0));
        let mut c = Canvas::new(40, 20);
        mgr.draw_sprite(&mut c, 0, 0, 0, false, false);
        assert_eq!(c.get(0, 0), Some(Color::rgb(254, 254, 254)));
        assert_eq!(c.get(1, 0), Some(Color::TRANSPARENT));
        mgr.draw_sprite(&mut c, 2, 20, 0, false, false);
        assert_eq!(c.get(20, 0), Some(Color::rgb(0, 0, 253)));
    }

    #[test]
    fn glyph_sprites_reject_empty_and_overflow() {
        let mut mgr = SpriteManager::new(true, 32);
        assert!(!mgr.load_glyph_sprites(&[], &test_palette()));
        // 邊長 32 的圖集放不下 5 個 16×16 字形（只放得下 4 個）。
        let px = vec![252u8; 256];
        let glyphs: Vec<GlyphBitmap> = (0..5).map(|_| GlyphBitmap { width: 16, height: 16, pixels: &px }).collect();
        assert!(!mgr.load_glyph_sprites(&glyphs, &test_palette()));
    }

    #[test]
    fn palette_size_constant() {
        assert_eq!(test_palette().len(), PALETTE_MAX_COLOR);
    }
}
