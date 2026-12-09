// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/map.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/map.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務地圖與小地圖。
//!
//! 與 C++ 的差異：
//!
//! - C++ 存 `Tile*` 陣列並保留 `TileManager*`。Rust 版每格存 tile 編號（`u8`），另存一份 256 格的 [`Tile`] 複本表；
//!   `Tile` 是 `Copy`，地圖載入後不再需要 `TileManager`。畫 tile 時由呼叫端提供 `TileManager`（C++ `getTileManager()`）。
//! - `TileManager` 尚未載入某個編號的 tile 時（C++ 得到 `NULL`，之後解參考會當機），
//!   複本表放一個類型為 `EType::None`、編號相同的 tile 並記錄錯誤。
//! - 地圖資料比檔頭宣告的短時，C++ 會越界讀取；Rust 版把缺的位元組當 0，並記錄錯誤。
//! - `MiniMap::p_target_` 在 C++ 建構時未初始化；Rust 版初始為 `None`。

use fs_engine::common::Point2D;
use fs_engine::gfx::tile::{EType, Tile, TILE_HEIGHT, TILE_WIDTH};
use fs_engine::gfx::tile_manager::{TileManager, NUM_OF_TILES};
use fs_utils::common::read_le_uint32;

use super::cpp_cast::f32_to_i32;
use super::ids::ObjRef;
use super::position::TilePoint;

/// 對應 C++ `Map`。
#[derive(Debug, Clone)]
pub struct Map {
    id: u16,
    max_x: i32,
    max_y: i32,
    /// 載入後已加上最上層的空白層（C++ `max_z_++`）。
    max_z: i32,
    /// 每格的 tile 編號，索引 `(y * max_x + x) * max_z + z`。
    tiles: Vec<u8>,
    /// tile 編號 → tile。
    tile_table: Vec<Tile>,
    map_width: i32,
    map_height: i32,
}

impl Map {
    /// 對應 `Map(tileManager, id)`：從 `tile_manager` 複製 256 個 tile。
    pub fn new(tile_manager: &TileManager, id: u16) -> Map {
        let tile_table = (0..NUM_OF_TILES)
            .map(|n| match tile_manager.get_tile(n as u8) {
                Some(t) => *t,
                None => {
                    log::error!(target: "Map", "tile {n} is not loaded");
                    Tile::new(n as i32, false, EType::None, Point2D::default())
                }
            })
            .collect();
        Map { id, max_x: 0, max_y: 0, max_z: 0, tiles: Vec::new(), tile_table, map_width: 0, map_height: 0 }
    }

    /// 由 `mapNN.dat` 的內容載入。C++ 版永遠回傳 `true`；Rust 版在檔頭不足 12 位元組或尺寸為負時回傳 `false`。
    pub fn load_map(&mut self, map_data: &[u8]) -> bool {
        log::debug!(target: "Map", "Loading Map {}.", self.id);
        if map_data.len() < 12 {
            log::error!(target: "Map", "map {} : data too short ({} bytes)", self.id, map_data.len());
            return false;
        }
        let byte = |i: usize| -> u8 { map_data.get(i).copied().unwrap_or(0) };
        let le32 = |i: usize| -> u32 { u32::from_le_bytes([byte(i), byte(i + 1), byte(i + 2), byte(i + 3)]) };
        self.max_x = read_le_uint32(&map_data[0..4]) as i32;
        self.max_y = read_le_uint32(&map_data[4..8]) as i32;
        self.max_z = read_le_uint32(&map_data[8..12]) as i32;
        log::debug!(target: "Map", "Map size in tiles: max_x = {}, max_y = {}, max_z = {}.", self.max_x, self.max_y, self.max_z);
        if self.max_x < 0 || self.max_y < 0 || self.max_z < 0 {
            log::error!(target: "Map", "map {} : negative size", self.id);
            return false;
        }

        let nb_xy = (self.max_x * self.max_y) as usize;
        let z_real = (self.max_z + 1) as usize;
        let needed = 12 + nb_xy * 4;
        if map_data.len() < needed {
            log::error!(target: "Map", "map {} : lookup table truncated", self.id);
        }
        let lookup: Vec<u32> = (0..nb_xy).map(|i| le32(12 + i * 4)).collect();
        self.tiles = vec![0u8; nb_xy * z_real];
        for h in 0..self.max_y as usize {
            for w in 0..self.max_x as usize {
                let idx = h * self.max_x as usize + w;
                for z in 0..self.max_z as usize {
                    let tile_num = byte(12 + lookup[idx] as usize + z);
                    self.tiles[idx * z_real + z] = tile_num;
                }
            }
        }

        // 最上層補一層空白 tile
        self.max_z += 1;
        let z = (self.max_z - 1) as usize;
        for idx in 0..nb_xy {
            self.tiles[idx * self.max_z as usize + z] = 0;
        }

        self.map_width = (self.max_x + self.max_y) * (TILE_WIDTH / 2);
        self.map_height = (self.max_x + self.max_y + self.max_z) * TILE_HEIGHT / 3;
        log::debug!(target: "Map", "Map size in pixels: width = {}, height = {}.", self.map_width, self.map_height);
        true
    }

    pub fn id(&self) -> u16 {
        self.id
    }

    /// 地圖的像素寬度。
    pub fn width(&self) -> i32 {
        self.map_width
    }

    /// 地圖的像素高度。
    pub fn height(&self) -> i32 {
        self.map_height
    }

    /// 對應 `mapDimensions(&x, &y, &z)`。
    pub fn map_dimensions(&self) -> (i32, i32, i32) {
        (self.max_x, self.max_y, self.max_z)
    }

    /// 把座標限制在地圖內；z 越界時設為 0。
    pub fn adj_xyz(&self, x: &mut i32, y: &mut i32, z: &mut i32) {
        if *x < 0 {
            *x = 0;
        }
        if *y < 0 {
            *y = 0;
        }
        if *z < 0 || *z >= self.max_z {
            *z = 0;
        }
        if *x >= self.max_x {
            *x = self.max_x - 1;
        }
        if *y >= self.max_y {
            *y = self.max_y - 1;
        }
    }

    /// 對應 `clip(Point2D *)`。C++ 原樣：超出時夾到 `maxX()`／`maxY()`，不是 `- 1`。
    pub fn clip_point(&self, point: &mut Point2D) {
        if point.x < 0 {
            point.x = 0;
        } else if point.x >= self.max_x {
            point.x = self.max_x;
        }
        if point.y < 0 {
            point.y = 0;
        } else if point.y >= self.max_y {
            point.y = self.max_y;
        }
    }

    /// 對應 `clip(TilePoint *)`。
    pub fn clip_tile(&self, point: &mut TilePoint) {
        if point.tx < 0 {
            point.tx = 0;
        } else if point.tx >= self.max_x {
            point.tx = self.max_x - 1;
        }
        if point.ty < 0 {
            point.ty = 0;
        } else if point.ty >= self.max_y {
            point.ty = self.max_y - 1;
        }
        if point.tz < 0 || point.tz >= self.max_z {
            point.tz = 0;
        }
    }

    /// 地圖座標換成螢幕座標（以 `float` 計算，照 C++）。
    pub fn tile_to_screen_point(&self, t_pt: &TilePoint) -> Point2D {
        let fx = t_pt.tx as f32 + t_pt.ox as f32 / 256.0f32;
        let fy = t_pt.ty as f32 + t_pt.oy as f32 / 256.0f32;
        let x = (self.max_x * TILE_WIDTH / 2) as f32 + (fx - fy) * TILE_WIDTH as f32 / 2.0 + (TILE_WIDTH / 2) as f32;
        let y = ((self.max_z + 1) * TILE_HEIGHT / 3) as f32 + (fx + fy) * TILE_HEIGHT as f32 / 3.0;
        Point2D { x: f32_to_i32(x), y: f32_to_i32(y) }
    }

    /// 螢幕座標換成地圖座標。z 與 z 偏移為 0。
    pub fn screen_to_tile_point(&self, mut x: i32, mut y: i32) -> TilePoint {
        let mut mtp = TilePoint::default();
        x -= (self.max_x + 1) * (TILE_WIDTH / 2);
        y -= (self.max_z + 1) * (TILE_HEIGHT / 3);
        let dx = x as f32 / (TILE_WIDTH / 2) as f32;
        let dy = y as f32 / (TILE_HEIGHT / 3) as f32;
        let f_tx = (dx + dy) / 2.0;
        mtp.tx = f32_to_i32(f_tx);
        mtp.ox = f32_to_i32((f_tx - mtp.tx as f32) * 256.0);
        let f_ty = (dy - dx) / 2.0;
        mtp.ty = f32_to_i32(f_ty);
        mtp.oy = f32_to_i32((f_ty - mtp.ty as f32) * 256.0);
        mtp
    }

    pub fn max_x(&self) -> i32 {
        self.max_x
    }

    pub fn max_y(&self) -> i32 {
        self.max_y
    }

    pub fn max_z(&self) -> i32 {
        self.max_z
    }

    pub fn max_z_at(&self, x: i32, y: i32) -> i32 {
        debug_assert!(x < self.max_x);
        debug_assert!(y < self.max_y);
        self.max_z - 1
    }

    /// 某格的 tile。x、y 越界時：z < 2 得 tile 6，否則 tile 0；z 越界得 tile 0。
    pub fn get_tile_at(&self, x: i32, y: i32, z: i32) -> &Tile {
        &self.tile_table[self.tile_num_at(x, y, z) as usize]
    }

    /// 某格的 tile 編號，越界規則同 [`get_tile_at`](Self::get_tile_at)。
    pub fn tile_at(&self, x: i32, y: i32, z: i32) -> i32 {
        self.get_tile_at(x, y, z).id()
    }

    fn tile_num_at(&self, x: i32, y: i32, z: i32) -> u8 {
        if x < 0 || x >= self.max_x || y < 0 || y >= self.max_y {
            return if z < 2 { 6 } else { 0 };
        }
        if z < 0 || z >= self.max_z {
            return 0;
        }
        self.tiles[((y * self.max_x + x) * self.max_z + z) as usize]
    }

    /// 修正地圖資料錯誤用。
    pub fn patch_map(&mut self, x: i32, y: i32, z: i32, tile_num: u8) {
        assert!(
            (x >= 0 && x < self.max_x) && (y >= 0 && y < self.max_y) && (z >= 0 && z < self.max_z),
            "patchMap out of bound"
        );
        self.tiles[((y * self.max_x + x) * self.max_z + z) as usize] = tile_num;
    }

    /// 車輛能否開上這一格。
    pub fn is_tile_walkable_by_car(&self, x: i32, y: i32, z: i32) -> bool {
        let tile = self.get_tile_at(x, y, z);
        let tile_id = tile.id();
        let is_road_side_or_cross = |t: EType| -> bool {
            !((t < EType::RoadSideEW || t > EType::RoadSideNS) && t != EType::RoadPedCross)
        };
        if tile_id == 80 {
            return is_road_side_or_cross(self.get_tile_at(x, y - 1, z).type_())
                && is_road_side_or_cross(self.get_tile_at(x, y + 1, z).type_());
        }
        if tile_id == 81 {
            return is_road_side_or_cross(self.get_tile_at(x - 1, y, z).type_())
                && is_road_side_or_cross(self.get_tile_at(x + 1, y, z).type_());
        }
        if tile_id == 72 || tile_id == 119 {
            return false;
        }
        tile.is_road()
    }
}

/// 對應 C++ `MiniMap`：每格一個顏色，取自 z = 0 那層 tile 的類型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MiniMap {
    colours: Vec<u8>,
    mmax_x: i32,
    mmax_y: i32,
    target: Option<ObjRef>,
}

impl MiniMap {
    pub const OVERLAY_NONE: u8 = 0;
    pub const OVERLAY_OUR_AGENT: u8 = 1;
    pub const OVERLAY_ENEMY_AGENT: u8 = 2;

    /// 對應 `MiniMap(Map *)`。
    pub fn new(map: &Map) -> MiniMap {
        const MINIMAP_COLOURS: [u8; 20] = [8, 7, 7, 7, 7, 7, 10, 10, 10, 10, 0, 10, 15, 15, 10, 10, 0, 0, 0, 0];
        let mmax_x = map.max_x();
        let mmax_y = map.max_y();
        let mut colours = vec![0u8; (mmax_x.max(0) * mmax_y.max(0)) as usize];
        // C++ 以 unsigned short 走迴圈
        for y in 0..mmax_y {
            let yadd = y * mmax_x;
            for x in 0..mmax_x {
                let t = map.get_tile_at(x, y, 0).type_();
                colours[(x + yadd) as usize] = MINIMAP_COLOURS[t.value() as usize];
            }
        }
        MiniMap { colours, mmax_x, mmax_y, target: None }
    }

    pub fn max_x(&self) -> i32 {
        self.mmax_x
    }

    pub fn max_y(&self) -> i32 {
        self.mmax_y
    }

    /// 某格的顏色，越界時為 0。
    pub fn get_colour_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.mmax_x || y >= self.mmax_y {
            return 0;
        }
        self.colours[(x + y * self.mmax_x) as usize]
    }

    pub fn set_target(&mut self, target: Option<ObjRef>) {
        self.target = target;
    }

    pub fn target(&self) -> Option<ObjRef> {
        self.target
    }

    pub fn clear_target(&mut self) {
        self.target = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2 x 2 x 2 的小地圖，tile 編號 = 1 + x + 2y + 10z。
    fn small_map() -> Map {
        let tm = TileManager::new();
        let mut m = Map::new(&tm, 7);
        let mut data = Vec::new();
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        let base = 4 * 4;
        for i in 0..4u32 {
            data.extend_from_slice(&(base + i * 2).to_le_bytes());
        }
        for idx in 0..4u8 {
            let x = idx % 2;
            let y = idx / 2;
            data.push(1 + x + 2 * y);
            data.push(11 + x + 2 * y);
        }
        assert!(m.load_map(&data));
        m
    }

    #[test]
    fn load_and_access() {
        let m = small_map();
        assert_eq!(m.map_dimensions(), (2, 2, 3));
        assert_eq!(m.tile_at(1, 0, 0), 2);
        assert_eq!(m.tile_at(0, 1, 1), 13);
        assert_eq!(m.tile_at(1, 1, 2), 0);
        assert_eq!(m.tile_at(-1, 0, 1), 6);
        assert_eq!(m.tile_at(5, 0, 2), 0);
        assert_eq!(m.tile_at(0, 0, 3), 0);
        assert_eq!(m.width(), 4 * 32);
        assert_eq!(m.height(), 7 * 16);
        let mut x = 9;
        let mut y = -3;
        let mut z = 3;
        m.adj_xyz(&mut x, &mut y, &mut z);
        assert_eq!((x, y, z), (1, 0, 0));
    }

    #[test]
    fn screen_round_trip() {
        let m = small_map();
        let p = m.tile_to_screen_point(&TilePoint::with_offset(1, 0, 0, 128, 0, 0));
        // x = 2 * 32 + 1.5 * 32 + 32，y = 4 * 16 + 1.5 * 16
        assert_eq!(p, Point2D { x: 144, y: 88 });
        let t = m.screen_to_tile_point(p.x, p.y);
        assert_eq!((t.tx, t.ox, t.ty, t.oy), (1, 128, 0, 0));
    }
}
