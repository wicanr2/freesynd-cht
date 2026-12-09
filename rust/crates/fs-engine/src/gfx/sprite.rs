// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/sprite.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/sprite.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! sprite 的尺寸、圖集位置與原版 `.dat` 像素解碼。像素有兩種存法：
//!
//! - 區塊格式：每 8 個像素一組，5 個位元組。第 1 個位元組的位元 1 表示透明，後 4 個位元組各提供顏色索引的一個位元。
//! - RLE：每列以帶號的長度位元組開頭，正數接那麼多個像素，負數是那麼多個透明像素，0 結束該列。
//!
//! 透明像素的索引是 255。解碼結果的列寬是 `stride`（寬度進位到 8 的倍數），不是 `width`。
//!
//! 沒有移植的部分：`loadSpriteFromPNG`、`loadSprite(tabData, spriteData, offset, rle)` 與 `data()`。
//! 這三個函式只存取 `sprite_data_`，那個成員在 C++ 已標 `TODO : remove`，遊戲內沒有任何呼叫端
//! （`loadSpriteFromPNG` 只在被註解掉的程式碼裡出現）。

use crate::common::Point2D;
use crate::gfx::byte_at;

/// `.tab` 檔的一筆紀錄，對應 C++ `SpriteTabEntry`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpriteTabEntry {
    /// 編號，等於在檔案中出現的順序。
    pub sprite_id: usize,
    /// 在 `.dat` 中的位移。
    pub sprite_offset: u32,
    pub width: i32,
    pub height: i32,
}

/// 一個 sprite，對應 C++ `Sprite`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sprite {
    id: usize,
    width: i32,
    height: i32,
    stride: i32,
    location: Point2D,
}

/// 把 `v` 進位到 8 的倍數；`v <= 0` 回傳 0。
fn ceil8(v: i32) -> i32 {
    if v <= 0 {
        return 0;
    }
    if v % 8 != 0 { (v / 8 + 1) * 8 } else { v }
}

/// 解 8 個像素的區塊（5 個位元組），對應 `unpackBlocks1`。
fn unpack_blocks1(data: &[u8], pixels: &mut [u8]) {
    for (i, px) in pixels.iter_mut().enumerate().take(8) {
        let bit = 7 - i as u32;
        *px = if (data[0] >> bit) & 1 != 0 {
            255
        } else {
            ((data[1] >> bit) & 1)
                | (((data[2] >> bit) & 1) << 1)
                | (((data[3] >> bit) & 1) << 2)
                | (((data[4] >> bit) & 1) << 3)
        };
    }
}

impl Sprite {
    /// 一組像素有幾個（C++ `kPixelPerBlock`）。
    pub const PIXEL_PER_BLOCK: i32 = 8;
    /// 區塊格式中，一組 8 個像素佔的位元組數（C++ `kBlockLength`）。
    pub const BLOCK_LENGTH: i32 = Self::PIXEL_PER_BLOCK / 2 + Self::PIXEL_PER_BLOCK / 8;
    /// `.tab` 檔一筆紀錄的位元組數（C++ `kTabEntrySize`）。
    pub const TAB_ENTRY_SIZE: usize = 6;
    /// 選單 sprite 集中的編號。
    pub const MSPR_SELECT_1: i32 = 1;
    pub const MSPR_SELECT_2: i32 = 2;
    pub const MSPR_SELECT_3: i32 = 3;
    pub const MSPR_SELECT_4: i32 = 4;
    pub const MSPR_LEFT_ARROW_D: i32 = 5;
    pub const MSPR_LEFT_ARROW_L: i32 = 8;
    pub const MSPR_RIGHT_ARROW_D: i32 = 6;
    pub const MSPR_RIGHT_ARROW_L: i32 = 9;
    pub const MSPR_BULLET_D: i32 = 7;
    pub const MSPR_BULLET_L: i32 = 10;
    pub const MSPR_TAX_DECR: i32 = 11;
    pub const MSPR_TAX_INCR: i32 = 12;
    pub const MSPR_LEFT_ARROW2_D: i32 = 82;
    pub const MSPR_LEFT_ARROW2_L: i32 = 80;
    pub const MSPR_RIGHT_ARROW2_D: i32 = 81;
    pub const MSPR_RIGHT_ARROW2_L: i32 = 79;

    /// 空 sprite（尺寸 0）。
    pub fn new() -> Sprite {
        Sprite::default()
    }

    /// 由 `.tab` 紀錄建立，只讀入編號與尺寸。
    pub fn from_entry(entry: SpriteTabEntry) -> Sprite {
        Sprite {
            id: entry.sprite_id,
            width: entry.width,
            height: entry.height,
            stride: ceil8(entry.width),
            location: Point2D::default(),
        }
    }

    /// 在 `.tab` 資料中讀第 `index` 筆紀錄。資料不足時讀成 0。
    pub fn read_tab_entry(tab_data: &[u8], index: usize) -> SpriteTabEntry {
        let o = index * Self::TAB_ENTRY_SIZE;
        SpriteTabEntry {
            sprite_id: index,
            sprite_offset: u32::from_le_bytes([
                byte_at(tab_data, o),
                byte_at(tab_data, o + 1),
                byte_at(tab_data, o + 2),
                byte_at(tab_data, o + 3),
            ]),
            width: byte_at(tab_data, o + 4) as i32,
            height: byte_at(tab_data, o + 5) as i32,
        }
    }

    pub fn id(&self) -> usize {
        self.id
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// 寬度進位到 8 的倍數。
    pub fn stride(&self) -> i32 {
        self.stride
    }

    /// sprite 在圖集貼圖中的位置。
    pub fn texture_location(&self) -> Point2D {
        self.location
    }

    /// 設定 sprite 在圖集貼圖中的位置。
    pub fn set_texture_location(&mut self, insert_at: Point2D) {
        self.location = insert_at;
    }

    /// 從 `sprites_data`（整個 `.dat`）依 `entry` 解出像素，回傳 `stride × height` 個位元組，透明為 255。
    /// 寬或高為 0 時回傳 `None`。
    ///
    /// 尺寸取自本物件，所以 `self` 必須由同一筆 `entry` 建立。
    ///
    /// 對 C++ 行為的照搬與修補：
    /// - RLE 的像素與透明區段只以整個緩衝區的結尾截斷，不以列尾截斷，所以壞資料可以寫進下一列。截斷後仍只消耗截斷後的來源位元組數。
    /// - 讀取超出 `sprites_data` 的位元組時讀成 0（C++ 越界讀取）。0 對 RLE 是列結束。
    pub fn load_sprite(&self, sprites_data: &[u8], entry: &SpriteTabEntry, rle: bool) -> Option<Vec<u8>> {
        if entry.width == 0 || entry.height == 0 {
            return None;
        }
        let stride = self.stride.max(0) as usize;
        let height = self.height.max(0) as usize;
        let total = stride * height;
        let mut pixels = vec![255u8; total];
        let mut src = entry.sprite_offset as usize;
        let mut next = || {
            let b = byte_at(sprites_data, src);
            src += 1;
            b
        };

        if rle {
            for i in 0..height {
                let mut cur = i * stride;
                let mut b = next();
                let mut run_length = if b < 128 { b as i32 } else { -(256 - b as i32) };
                while run_length != 0 {
                    if run_length > 0 {
                        let mut len = run_length as usize;
                        if cur + len > total {
                            len = total - cur;
                        }
                        for _ in 0..len {
                            pixels[cur] = next();
                            cur += 1;
                        }
                    } else {
                        let mut len = (-run_length) as usize;
                        if cur + len > total {
                            len = total - cur;
                        }
                        pixels[cur..cur + len].fill(255);
                        cur += len;
                    }
                    b = next();
                    run_length = if b < 128 { b as i32 } else { -(256 - b as i32) };
                }
            }
        } else {
            for j in 0..height {
                let mut cur = j * stride;
                let mut i = 0;
                while i < self.width {
                    let block = [next(), next(), next(), next(), next()];
                    unpack_blocks1(&block, &mut pixels[cur..cur + 8]);
                    cur += Self::PIXEL_PER_BLOCK as usize;
                    i += Self::PIXEL_PER_BLOCK;
                }
            }
        }
        Some(pixels)
    }

    /// 把 `load_sprite` 解出的像素逐列複製到圖集緩衝區的 `texture_location()` 處，每列複製 `stride` 個位元組。
    /// 放不下（右邊或下邊超出）時什麼都不做，與 C++ 相同。
    pub fn copy_to_buffer(
        &self,
        sprite_pixels: &[u8],
        sprite_buffer: &mut [u8],
        buffer_width: i32,
        buffer_height: i32,
    ) {
        if self.location.x + self.stride > buffer_width || self.location.y + self.height > buffer_height {
            return;
        }
        let stride = self.stride.max(0) as usize;
        let dest = (self.location.y as isize * buffer_width as isize + self.location.x as isize) as usize;
        for j in 0..self.height.max(0) as usize {
            let d = dest + j * buffer_width as usize;
            let s = j * stride;
            sprite_buffer[d..d + stride].copy_from_slice(&sprite_pixels[s..s + stride]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::testutil::{encode_blocks_row, encode_rle_row};

    fn entry(w: i32, h: i32, off: u32) -> SpriteTabEntry {
        SpriteTabEntry { sprite_id: 0, sprite_offset: off, width: w, height: h }
    }

    #[test]
    fn ceil8_values() {
        assert_eq!(ceil8(-3), 0);
        assert_eq!(ceil8(0), 0);
        assert_eq!(ceil8(1), 8);
        assert_eq!(ceil8(8), 8);
        assert_eq!(ceil8(9), 16);
        assert_eq!(ceil8(30), 32);
    }

    #[test]
    fn constants() {
        assert_eq!(Sprite::BLOCK_LENGTH, 5);
        assert_eq!(Sprite::TAB_ENTRY_SIZE, 6);
    }

    #[test]
    fn tab_entry_read() {
        let tab = [0x78, 0x56, 0x34, 0x12, 30, 33, 1, 0, 0, 0, 0, 0];
        let e = Sprite::read_tab_entry(&tab, 0);
        assert_eq!(e, SpriteTabEntry { sprite_id: 0, sprite_offset: 0x1234_5678, width: 30, height: 33 });
        let e1 = Sprite::read_tab_entry(&tab, 1);
        assert_eq!((e1.sprite_id, e1.sprite_offset, e1.width, e1.height), (1, 1, 0, 0));
        // 超出資料讀成 0
        assert_eq!(Sprite::read_tab_entry(&tab, 5).width, 0);
    }

    #[test]
    fn from_entry_sets_stride() {
        let s = Sprite::from_entry(entry(13, 4, 0));
        assert_eq!((s.width(), s.height(), s.stride(), s.id()), (13, 4, 16, 0));
    }

    #[test]
    fn block_format_decode() {
        // 寬 10 → stride 16，兩個區塊一列，兩列。
        let row0: Vec<u8> = (0..16).map(|i| if i >= 10 { 255 } else { (i % 16) as u8 }).collect();
        let row1: Vec<u8> = (0..16).map(|i| if i % 3 == 0 { 255 } else { (15 - i % 16) as u8 }).collect();
        let mut data = Vec::new();
        data.extend(encode_blocks_row(&row0));
        data.extend(encode_blocks_row(&row1));
        let e = entry(10, 2, 0);
        let s = Sprite::from_entry(e);
        let px = s.load_sprite(&data, &e, false).unwrap();
        assert_eq!(px.len(), 32);
        assert_eq!(&px[..16], &row0[..]);
        assert_eq!(&px[16..], &row1[..]);
    }

    #[test]
    fn block_format_respects_offset() {
        let row: Vec<u8> = vec![1, 2, 3, 4, 5, 6, 7, 8];
        let mut data = vec![0xEE; 7];
        data.extend(encode_blocks_row(&row));
        let e = entry(8, 1, 7);
        let px = Sprite::from_entry(e).load_sprite(&data, &e, false).unwrap();
        assert_eq!(px, row);
    }

    #[test]
    fn rle_decode_with_transparent_runs() {
        // 第 1 列：2 個透明、3 個像素、結束。第 2 列：只有結束（全透明）。第 3 列：5 個像素。
        let mut data = Vec::new();
        data.extend(encode_rle_row(&[None, None, Some(1), Some(2), Some(3)]));
        data.extend(encode_rle_row(&[]));
        data.extend(encode_rle_row(&[Some(9), Some(8), Some(7), Some(6), Some(5)]));
        let e = entry(5, 3, 0);
        let px = Sprite::from_entry(e).load_sprite(&data, &e, true).unwrap();
        assert_eq!(px.len(), 24);
        assert_eq!(&px[0..8], &[255, 255, 1, 2, 3, 255, 255, 255]);
        assert_eq!(&px[8..16], &[255; 8]);
        assert_eq!(&px[16..24], &[9, 8, 7, 6, 5, 255, 255, 255]);
    }

    #[test]
    fn rle_run_crossing_row_end_spills_into_next_row() {
        // 寬 4（stride 8），單列的像素段長度 10 超過列寬，C++ 只以整個緩衝區截斷：一列 8 個位元組，截成 8 個。
        // 這裡用兩列：第 1 列寫 10 個像素，會寫進第 2 列的前 2 個位置。
        let mut data = vec![10u8];
        data.extend(1..=10u8);
        data.push(0); // 第 1 列結束
        data.push(0); // 第 2 列結束
        let e = entry(4, 2, 0);
        let px = Sprite::from_entry(e).load_sprite(&data, &e, true).unwrap();
        assert_eq!(&px[0..10], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        assert_eq!(&px[10..], &[255; 6]);
    }

    #[test]
    fn rle_run_longer_than_buffer_is_clamped_and_consumes_clamped_bytes() {
        // 寬 8 高 1，緩衝區 8 位元組。第一段 100 超過 127 不能表示，用 120 的像素段：截到 8，只讀 8 個來源位元組。
        // 之後的位元組從截斷處接續：下一個長度位元組是原本第 9 筆資料。
        let mut data = vec![120u8];
        data.extend((1..=8u8).map(|v| v + 10));
        data.push(0); // 被當成下一個長度位元組：0 → 列結束
        let e = entry(8, 1, 0);
        let px = Sprite::from_entry(e).load_sprite(&data, &e, true).unwrap();
        assert_eq!(px, [11, 12, 13, 14, 15, 16, 17, 18]);
    }

    #[test]
    fn truncated_data_reads_zero() {
        let e = entry(8, 2, 0);
        let s = Sprite::from_entry(e);
        let px = s.load_sprite(&[], &e, true).unwrap();
        assert_eq!(px, vec![255; 16]);
        let px = s.load_sprite(&[], &e, false).unwrap();
        // 區塊格式：全 0 → 位元 7 到 0 都不透明，顏色索引 0。
        assert_eq!(px, vec![0; 16]);
    }

    #[test]
    fn zero_size_has_no_pixels() {
        let e = entry(0, 5, 0);
        assert!(Sprite::from_entry(e).load_sprite(&[1, 2, 3], &e, true).is_none());
        let e = entry(5, 0, 0);
        assert!(Sprite::from_entry(e).load_sprite(&[1, 2, 3], &e, false).is_none());
    }

    #[test]
    fn copy_to_buffer_copies_stride_bytes_and_checks_bounds() {
        let e = entry(5, 2, 0);
        let mut s = Sprite::from_entry(e);
        let px: Vec<u8> = (0..16).collect();
        let mut buf = vec![0xAAu8; 32 * 4];
        s.set_texture_location(Point2D::new(3, 1));
        s.copy_to_buffer(&px, &mut buf, 32, 4);
        assert_eq!(&buf[32 + 3..32 + 3 + 8], &px[..8]);
        assert_eq!(&buf[64 + 3..64 + 3 + 8], &px[8..]);
        assert_eq!(buf[32 + 2], 0xAA);
        assert_eq!(buf[32 + 11], 0xAA);
        // 右邊放不下：不動。
        let mut buf2 = vec![0xAAu8; 32 * 4];
        s.set_texture_location(Point2D::new(25, 0));
        s.copy_to_buffer(&px, &mut buf2, 32, 4);
        assert!(buf2.iter().all(|&b| b == 0xAA));
        // 下邊放不下：不動。
        s.set_texture_location(Point2D::new(0, 3));
        s.copy_to_buffer(&px, &mut buf2, 32, 4);
        assert!(buf2.iter().all(|&b| b == 0xAA));
    }
}
