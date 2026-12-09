// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/tilemanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/tilemanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 載入並保存全部 256 個地圖 tile。像素來自 `hblk01.dat`，類型來自 `col01.dat`，調色盤由關卡決定。
//! [`TileManager::load_tiles`] 建出整套 tile 的 tileset 貼圖（16 × 16 個 tile，1024 × 768），
//! 之後要先呼叫 [`TileManager::set_palette`] 才有可繪製的內容。
//!
//! 每個 tile 由 2 × 3 個子 tile（32 × 16）組成。子 tile 的列在原檔中由下往上存，
//! 子 tile 的行序（`j`）也由下往上；`copyTilePixelsToBuffer` 再把整個 tile 上下翻轉，
//! 所以最後第 `r` 列、第 `(i, j)` 個子 tile 落在 tileset 的 `(32 i + c, 16 j + r)`。
//!
//! 與 C++ 的差異：
//! - 子 tile 或類型資料超出檔案長度時，超出的位元組讀成 0（C++ 越界讀取）。
//! - `load_tiles` 的 `create8bitsSurfaceFromData` 失敗時回傳 `Err`（C++ 回傳 `false`）。
//!
//! 照搬的 C++ 行為：
//! - `Tile::notTransparent()` 的旗標以 `tilePixels[h * kTileHeight + w]` 計算（應為 `h * kTileWidth + w`），
//!   所以只檢查緩衝區前 2320 個位元組。目前的原版資料上，結果與「確實有非透明像素」一致。

use crate::common::{InitializationFailed, Palette, Point2D};
use crate::gfx::byte_at;
use crate::gfx::canvas::Canvas;
use crate::gfx::palette::{empty_palette, palette_from_6bit};
use crate::gfx::texture::Texture;
use crate::gfx::tile::{EType, TILE_HEIGHT, TILE_WIDTH, Tile};
use fs_utils::io::file::FilePaths;

/// tile 的總數。
pub const NUM_OF_TILES: usize = 256;
/// 一個 tile 在水平方向有幾個子 tile。
pub const SUB_TILE_PER_WIDTH: i32 = 2;
/// 一個 tile 在垂直方向有幾個子 tile。
pub const SUB_TILE_PER_HEIGHT: i32 = 3;
/// 一個 tile 有幾個子 tile。
pub const SUB_TILE_PER_TILE: i32 = 6;
/// tileset 貼圖每一排有幾個 tile。
pub const NUM_OF_TILES_PER_ROW: i32 = 16;
/// tileset 貼圖有幾排。
pub const NUM_OF_TILES_PER_COL: i32 = 16;
/// 檔頭中每個 tile 的子 tile 索引大小：6 個子 tile，每個 4 位元組。
pub const TILE_INDEX_SIZE: i32 = 6 * 4;
/// 檔頭長度：256 個 tile。
pub const TILE_HEADER_LENGTH: i32 = 256 * TILE_INDEX_SIZE;
/// 子 tile 一列有幾個 8 像素區塊（`SUBTILE_WIDTH / PIXELS_PER_BLOCK`）。
pub const BLOCKS_PER_SUB_TILE_ROW: i32 = 32 / 8;
/// 子 tile 一列的位元組數：每區塊 4 位元組顏色加 1 位元組透明。
pub const SUB_TILE_ROW_LENGTH: i32 = (4 + 1) * BLOCKS_PER_SUB_TILE_ROW;
/// 透明色在調色盤中的索引。
const TILE_COLOR_KEY_INDEX: u8 = 255;

/// 解 32 個像素（4 組 8 像素）的區塊：前 4 個位元組是透明遮罩，後面 4 組各 4 個位元組是顏色索引的 4 個位元平面。
fn unpack_blocks4(data: &[u8], base: usize, pixels: &mut [u8]) {
    let b = |i: usize| byte_at(data, base + i);
    for j in 0..4 {
        for i in 0..8 {
            let bit = 7 - i as u32;
            pixels[j * 8 + i] = if (b(j) >> bit) & 1 != 0 {
                255
            } else {
                ((b(4 + j) >> bit) & 1)
                    | (((b(8 + j) >> bit) & 1) << 1)
                    | (((b(12 + j) >> bit) & 1) << 2)
                    | (((b(16 + j) >> bit) & 1) << 3)
            };
        }
    }
}

/// 全部地圖 tile，對應 C++ `TileManager`。
pub struct TileManager {
    tiles: Vec<Option<Tile>>,
    tiles_texture: Option<Texture>,
    palette: Palette,
}

impl Default for TileManager {
    fn default() -> Self {
        TileManager::new()
    }
}

impl TileManager {
    pub fn new() -> TileManager {
        TileManager { tiles: vec![None; NUM_OF_TILES], tiles_texture: None, palette: empty_palette() }
    }

    /// 從 `col01.dat` 與 `hblk01.dat` 載入全部 tile。
    ///
    /// 讀檔失敗、或 tileset 貼圖建立失敗時回傳 `Err`。
    pub fn load_tiles(&mut self, paths: &FilePaths) -> Result<(), InitializationFailed> {
        use crate::io::resources::{TILE_SET, TILE_TYPES};
        // 先讀 tile 類型
        let types_data = paths
            .load_original_file(TILE_TYPES)
            .map_err(|_| InitializationFailed(format!("Could not read file {TILE_TYPES}")))?;
        // 再讀 tile 像素
        let tiles_data = paths
            .load_original_file(TILE_SET)
            .map_err(|_| InitializationFailed(format!("Failed to load tiles data in file {TILE_SET}")))?;

        if self.load_tiles_from_data(&types_data, &tiles_data) {
            Ok(())
        } else {
            Err(InitializationFailed("Could not create tiles texture".to_string()))
        }
    }

    /// 從記憶體中的類型與像素資料載入。`load_tiles` 讀檔後呼叫它。
    pub fn load_tiles_from_data(&mut self, types_data: &[u8], tiles_data: &[u8]) -> bool {
        // 全部 tile 的像素先放進暫存的 tileset 緩衝區
        let tw = (NUM_OF_TILES_PER_ROW * TILE_WIDTH) as usize;
        let th = (NUM_OF_TILES_PER_COL * TILE_HEIGHT) as usize;
        let mut tiles_pixels = vec![TILE_COLOR_KEY_INDEX; tw * th];
        for i in 0..NUM_OF_TILES {
            self.load_tile(i as i32, tiles_data, types_data, &mut tiles_pixels);
        }

        // 然後用緩衝區建貼圖
        let mut tex = Texture::new();
        let res = tex.create_8bits_surface_from_data(&tiles_pixels, tw as i32, th as i32, TILE_COLOR_KEY_INDEX);
        self.tiles_texture = Some(tex);
        res
    }

    /// 載入一個 tile。
    fn load_tile(&mut self, id: i32, tiles_data: &[u8], types_data: &[u8], tileset_buffer: &mut [u8]) {
        let offset = (id * TILE_INDEX_SIZE) as usize;
        let mut tile_pixels = vec![255u8; (TILE_WIDTH * TILE_HEIGHT) as usize];

        for i in 0..SUB_TILE_PER_WIDTH {
            for j in 0..SUB_TILE_PER_HEIGHT {
                let o = offset + ((i * SUB_TILE_PER_HEIGHT + j) * 4) as usize;
                let sub_tile_offset = i32::from_le_bytes([
                    byte_at(tiles_data, o),
                    byte_at(tiles_data, o + 1),
                    byte_at(tiles_data, o + 2),
                    byte_at(tiles_data, o + 3),
                ]);
                Self::load_sub_tile(
                    tiles_data,
                    sub_tile_offset,
                    (SUB_TILE_PER_HEIGHT - 1 - j) * Tile::SUB_TILE_HEIGHT * TILE_WIDTH + i * Tile::SUB_TILE_WIDTH,
                    TILE_WIDTH,
                    &mut tile_pixels,
                );
            }
        }

        Self::copy_tile_pixels_to_buffer(id, &tile_pixels, tileset_buffer);

        // 只要有一個像素不透明，not_alpha 就為真，tile 就會被畫出來。
        // 索引寫成 h * kTileHeight + w 是 C++ 的 bug（應為 kTileWidth），照搬。
        let mut not_alpha = false;
        for h in 0..TILE_HEIGHT {
            for w in 0..TILE_WIDTH {
                if tile_pixels[(h * TILE_HEIGHT + w) as usize] != TILE_COLOR_KEY_INDEX {
                    not_alpha = true;
                    break;
                }
            }
        }

        let texture_loc =
            Point2D::new((id % NUM_OF_TILES_PER_ROW) * TILE_WIDTH, (id / NUM_OF_TILES_PER_COL) * TILE_HEIGHT);
        let type_ = to_tile_type(byte_at(types_data, id as usize));
        self.tiles[id as usize] = Some(Tile::new(id, not_alpha, type_, texture_loc));
    }

    /// 載入一個子 tile。偏移落在檔頭內時整個子 tile 留為透明。
    fn load_sub_tile(data: &[u8], sub_tile_offset: i32, index: i32, stride: i32, pixels: &mut [u8]) {
        if sub_tile_offset < TILE_HEADER_LENGTH {
            return;
        }
        let mut base = sub_tile_offset as usize;
        for i in 0..Tile::SUB_TILE_HEIGHT {
            let dst = (index + (Tile::SUB_TILE_HEIGHT - 1 - i) * stride) as usize;
            unpack_blocks4(data, base, &mut pixels[dst..dst + 32]);
            base += SUB_TILE_ROW_LENGTH as usize;
        }
    }

    /// 把一個 tile 的像素上下翻轉後複製到 tileset 緩衝區（16 × 16 個 tile，依編號排列）。
    fn copy_tile_pixels_to_buffer(id: i32, tile_pixels: &[u8], tileset_buffer: &mut [u8]) {
        if !(0..NUM_OF_TILES as i32).contains(&id) {
            return;
        }
        // 目的 surface 中的座標
        let row = id / NUM_OF_TILES_PER_ROW;
        let col = id % NUM_OF_TILES_PER_COL;
        // tile 左上角在目的 surface 中的位置
        let tile_offset_dest = (col * TILE_WIDTH) + (row * NUM_OF_TILES_PER_ROW * TILE_WIDTH * TILE_HEIGHT);

        // 逐列複製
        for j in 0..TILE_HEIGHT {
            let line_offset_dest = j * TILE_WIDTH * NUM_OF_TILES_PER_ROW;
            let line_offset_src = (TILE_HEIGHT - 1 - j) * TILE_WIDTH;
            let d = (tile_offset_dest + line_offset_dest) as usize;
            let s = line_offset_src as usize;
            tileset_buffer[d..d + TILE_WIDTH as usize].copy_from_slice(&tile_pixels[s..s + TILE_WIDTH as usize]);
        }
    }

    /// 載入編號為 `palette_id` 的調色盤（檔名 `hpal0<編號>.dat`）並重建 tileset 貼圖。
    ///
    /// 讀檔失敗、或尚未 `load_tiles` 時回傳 `false`。
    pub fn set_palette(&mut self, paths: &FilePaths, palette_id: i32) -> bool {
        let fname = format!("hpal0{palette_id}.dat");

        log::debug!(target: "TileManager", "Setting palette : {fname}");
        let Ok(palette_data) = paths.load_original_file(&fname) else {
            log::error!(target: "TileManager", "Could not read file {fname}");
            return false;
        };
        self.set_palette_from_data(&palette_data)
    }

    /// 以記憶體中的 6 位元調色盤資料設定調色盤並重建 tileset 貼圖。
    pub fn set_palette_from_data(&mut self, palette_data: &[u8]) -> bool {
        self.palette = palette_from_6bit(palette_data);
        match self.tiles_texture.as_mut() {
            Some(tex) => tex.set_palette(&self.palette) && tex.load_texture_from_surface(),
            None => false,
        }
    }

    /// 這個管理器使用的調色盤。
    pub fn get_palette(&self) -> &Palette {
        &self.palette
    }

    /// 指定編號的 tile。尚未載入時為 `None`。`Tile` 可直接複製，kernel 可以保存複本或只保存編號。
    pub fn get_tile(&self, tile_num: u8) -> Option<&Tile> {
        self.tiles[tile_num as usize].as_ref()
    }

    /// tileset 貼圖，尚未載入時為 `None`。
    pub fn texture(&self) -> Option<&Texture> {
        self.tiles_texture.as_ref()
    }

    /// 把 tile 畫在 `(x, y)`。C++ 標註 `TODO : to be complemented`，這裡照搬現狀：不做裁切以外的任何事。
    pub fn draw_tile(&self, canvas: &mut Canvas, tile: &Tile, x: i32, y: i32) -> bool {
        if let Some(tex) = self.tiles_texture.as_ref() {
            tex.render(canvas, tile.texture_location(), Point2D::new(x, y), TILE_WIDTH, TILE_HEIGHT);
        }
        true
    }
}

/// 由 `col01.dat` 的類型位元組得到 [`EType`]，不認得的值為 `None`。
pub fn to_tile_type(data: u8) -> EType {
    match data {
        0x01 => EType::SlopeSN,
        0x02 => EType::SlopeNS,
        0x03 => EType::SlopeEW,
        0x04 => EType::SlopeWE,
        0x05 => EType::Ground,
        0x06 => EType::RoadSideEW,
        0x07 => EType::RoadSideWE,
        0x08 => EType::RoadSideSN,
        0x09 => EType::RoadSideNS,
        0x0A => EType::Wall,
        0x0B => EType::RoadCurve,
        0x0C => EType::HandrailLight,
        0x0D => EType::Roof,
        0x0E => EType::RoadPedCross,
        0x0F => EType::RoadMark,
        0x10 => EType::Unknown,
        _ => EType::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::Color;

    /// 把子 tile 的 16 列（每列 32 個像素，255 透明，否則 0 到 15）編成原檔格式。
    fn encode_sub_tile(rows: &[[u8; 32]; 16]) -> Vec<u8> {
        let mut out = Vec::new();
        for row in rows {
            let mut b = [0u8; 20];
            for (x, &px) in row.iter().enumerate() {
                let (j, i) = (x / 8, x % 8);
                let bit = 7 - i;
                if px == 255 {
                    b[j] |= 1 << bit;
                } else {
                    for k in 0..4 {
                        b[4 + 4 * k + j] |= ((px >> k) & 1) << bit;
                    }
                }
            }
            out.extend_from_slice(&b);
        }
        out
    }

    /// 一個 tile 的 6 個子 tile（索引為 `i * 3 + j`），None 表示偏移指向檔頭內（透明）。
    type SubTiles = [Option<[[u8; 32]; 16]>; 6];

    /// 組出 hblk 資料。
    fn build_hblk(tiles: &[(usize, SubTiles)]) -> Vec<u8> {
        let mut data = vec![0u8; TILE_HEADER_LENGTH as usize];
        for (id, subs) in tiles {
            for (k, sub) in subs.iter().enumerate() {
                let off = match sub {
                    Some(rows) => {
                        let o = data.len() as i32;
                        data.extend(encode_sub_tile(rows));
                        o
                    }
                    None => (*id as i32) * 4, // 小於 6144，視為透明
                };
                let at = id * 24 + k * 4;
                data[at..at + 4].copy_from_slice(&off.to_le_bytes());
            }
        }
        data
    }

    fn pattern(seed: u8) -> [[u8; 32]; 16] {
        let mut rows = [[0u8; 32]; 16];
        for (r, row) in rows.iter_mut().enumerate() {
            for (c, px) in row.iter_mut().enumerate() {
                *px = if (r + c) % 7 == 0 { 255 } else { ((r * 3 + c + seed as usize) % 16) as u8 };
            }
        }
        rows
    }

    #[test]
    fn constants() {
        assert_eq!(TILE_HEADER_LENGTH, 6144);
        assert_eq!(SUB_TILE_ROW_LENGTH, 20);
        assert_eq!(NUM_OF_TILES, 256);
    }

    #[test]
    fn sub_tile_geometry_in_tileset() {
        // tile 3 的六個子 tile 各用不同圖樣，驗證落點 (32 i + c, 16 j + r)。
        let subs: Vec<[[u8; 32]; 16]> = (0..6).map(|k| pattern(k as u8 * 5)).collect();
        let mut arr: [Option<[[u8; 32]; 16]>; 6] = Default::default();
        for k in 0..6 {
            arr[k] = Some(subs[k]);
        }
        let hblk = build_hblk(&[(3, arr)]);
        let mut types = vec![0u8; 256];
        types[3] = 0x05;
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&types, &hblk));
        let ts = tm.texture().unwrap().surface_pixels().unwrap();
        let tw = 1024usize;
        let t = tm.get_tile(3).unwrap();
        assert_eq!(t.texture_location(), Point2D::new(3 * 64, 0));
        assert_eq!(t.type_(), EType::Ground);
        for i in 0..2usize {
            for j in 0..3usize {
                let sub = &subs[i * 3 + j];
                for r in 0..16 {
                    for c in 0..32 {
                        let got = ts[(16 * j + r) * tw + 3 * 64 + 32 * i + c];
                        assert_eq!(got, sub[r][c], "子 tile ({i},{j}) r={r} c={c}");
                    }
                }
            }
        }
        assert!(t.not_transparent());
    }

    #[test]
    fn missing_sub_tiles_are_transparent() {
        let hblk = build_hblk(&[(5, [None, None, None, None, None, None])]);
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&[0u8; 256], &hblk));
        let ts = tm.texture().unwrap().surface_pixels().unwrap();
        assert!(ts.iter().all(|&p| p == 255));
        assert!(!tm.get_tile(5).unwrap().not_transparent());
        assert_eq!(tm.texture().unwrap().surface_color_key(), Some(255));
    }

    #[test]
    fn tile_placement_in_tileset_grid() {
        // tile 17 在第 1 排第 1 欄：位置 (64, 48)。
        let sub = [[7u8; 32]; 16];
        let mut arr: [Option<[[u8; 32]; 16]>; 6] = Default::default();
        arr[0] = Some(sub); // i=0, j=0
        let hblk = build_hblk(&[(17, arr)]);
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&[0u8; 256], &hblk));
        let ts = tm.texture().unwrap().surface_pixels().unwrap();
        assert_eq!(tm.get_tile(17).unwrap().texture_location(), Point2D::new(64, 48));
        assert_eq!(ts[48 * 1024 + 64], 7);
        assert_eq!(ts[(48 + 15) * 1024 + 64 + 31], 7);
        assert_eq!(ts[(48 + 16) * 1024 + 64], 255);
        assert_eq!(ts[48 * 1024 + 64 + 32], 255);
    }

    #[test]
    fn not_alpha_uses_cpp_index_bug() {
        // 唯一的不透明像素在 tileset 最上列（tilePixels 最下列的 index 3008，超過 2319），
        // C++ 的 h * 48 + w 檢查不到，旗標為假。
        let mut rows = [[255u8; 32]; 16];
        rows[0][0] = 4;
        let mut arr: [Option<[[u8; 32]; 16]>; 6] = Default::default();
        arr[0] = Some(rows); // i=0, j=0：tileset (0,0)
        let hblk = build_hblk(&[(1, arr)]);
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&[0u8; 256], &hblk));
        let ts = tm.texture().unwrap().surface_pixels().unwrap();
        assert_eq!(ts[64], 4, "像素確實存在");
        assert!(!tm.get_tile(1).unwrap().not_transparent());

        // 反過來：不透明像素在 tileset 最下列（tilePixels 列 0，index 0 到 63）會被檢查到。
        let mut rows = [[255u8; 32]; 16];
        rows[15][0] = 4;
        let mut arr: [Option<[[u8; 32]; 16]>; 6] = Default::default();
        arr[2] = Some(rows); // i=0, j=2：tileset y = 32 + 15 = 47
        let hblk = build_hblk(&[(2, arr)]);
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&[0u8; 256], &hblk));
        assert!(tm.get_tile(2).unwrap().not_transparent());
    }

    #[test]
    fn types_and_unknown_values() {
        let mut types = vec![0u8; 256];
        types[0] = 0x10;
        types[1] = 0x0B;
        types[2] = 0x11;
        types[3] = 0xFF;
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&types, &vec![0u8; 6144]));
        assert_eq!(tm.get_tile(0).unwrap().type_(), EType::Unknown);
        assert_eq!(tm.get_tile(1).unwrap().type_(), EType::RoadCurve);
        assert_eq!(tm.get_tile(2).unwrap().type_(), EType::None);
        assert_eq!(tm.get_tile(3).unwrap().type_(), EType::None);
        // 類型資料不足 256 位元組：不足的讀成 0。
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&[0x05], &vec![0u8; 6144]));
        assert_eq!(tm.get_tile(0).unwrap().type_(), EType::Ground);
        assert_eq!(tm.get_tile(200).unwrap().type_(), EType::None);
    }

    #[test]
    fn truncated_tile_data_does_not_panic() {
        // 偏移指到檔尾之外，讀成 0（不透明、索引 0）。
        let mut hblk = vec![0u8; 6144];
        hblk[0..4].copy_from_slice(&1_000_000i32.to_le_bytes());
        let mut tm = TileManager::new();
        assert!(tm.load_tiles_from_data(&[0u8; 256], &hblk));
        let ts = tm.texture().unwrap().surface_pixels().unwrap();
        assert_eq!(ts[0], 0);
    }

    #[test]
    fn palette_and_draw() {
        let sub = [[7u8; 32]; 16];
        let mut arr: [Option<[[u8; 32]; 16]>; 6] = Default::default();
        arr[0] = Some(sub);
        let hblk = build_hblk(&[(1, arr)]);
        let mut tm = TileManager::new();
        assert!(!tm.set_palette_from_data(&[0u8; 768]), "還沒載入 tile");
        assert!(tm.load_tiles_from_data(&[0u8; 256], &hblk));
        let mut pal = vec![0u8; 768];
        pal[7 * 3] = 63; // 索引 7 的 R
        assert!(tm.set_palette_from_data(&pal));
        assert_eq!(tm.get_palette()[7], Color::rgb(255, 0, 0));
        let mut c = Canvas::new(100, 60);
        let tile = *tm.get_tile(1).unwrap();
        assert!(tm.draw_tile(&mut c, &tile, 10, 5));
        assert_eq!(c.get(10, 5), Some(Color::rgb(255, 0, 0)));
        assert_eq!(c.get(10 + 31, 5 + 15), Some(Color::rgb(255, 0, 0)));
        assert_eq!(c.get(10 + 32, 5), Some(Color::TRANSPARENT));
        assert_eq!(c.get(10, 5 + 16), Some(Color::TRANSPARENT));
    }

    #[test]
    fn unpack_blocks4_matches_plane_layout() {
        let mut data = [0u8; 20];
        // 像素 0：不透明，索引 0b1010 = 10；像素 9：透明。
        data[4] = 0; // 位元平面 0 的第 0 位元組
        data[8] |= 0x80; // 平面 1
        data[16] |= 0x80; // 平面 3
        data[1] |= 0x40; // 第 2 組的像素 9（j=1, i=1）透明
        let mut px = [0u8; 32];
        unpack_blocks4(&data, 0, &mut px);
        assert_eq!(px[0], 0b1010);
        assert_eq!(px[9], 255);
        assert_eq!(px[1], 0);
    }

    #[test]
    fn to_tile_type_table() {
        assert_eq!(to_tile_type(0x01), EType::SlopeSN);
        assert_eq!(to_tile_type(0x0F), EType::RoadMark);
        assert_eq!(to_tile_type(0x10), EType::Unknown);
        assert_eq!(to_tile_type(0x00), EType::None);
        assert_eq!(to_tile_type(0x77), EType::None);
    }
}
