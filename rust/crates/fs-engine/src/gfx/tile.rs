// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/tile.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/tile.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 一個地圖 tile 的屬性：編號、類型、在 tileset 貼圖中的位置、是否有非透明像素。
//! 像素本身存在 [`TileManager`](crate::gfx::tile_manager::TileManager) 的 tileset 貼圖裡。
//!
//! `tile.cpp` 內被註解掉的 `Tile::drawTo` 不移植。

use crate::common::Point2D;

/// tile 的寬度。
pub const TILE_WIDTH: i32 = 64;
/// tile 的高度。
pub const TILE_HEIGHT: i32 = 48;
/// tile 子元件的寬度。
pub const SUB_TILE_WIDTH: i32 = 32;
/// tile 子元件的高度。
pub const SUB_TILE_HEIGHT: i32 = 16;

/// tile 類型，對應 C++ `Tile::EType`。數值與 `col01.dat` 的類型位元組相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum EType {
    /// 非地面、不可走（若上方是地面則可走）。
    None = 0x00,
    /// 沿 Y 軸由左往右爬升的階梯。
    SlopeSN = 0x01,
    /// 沿 Y 軸由右往左爬升的階梯。
    SlopeNS = 0x02,
    /// 沿 X 軸由左往右爬升的階梯。
    SlopeEW = 0x03,
    /// 沿 X 軸由右往左爬升的階梯。
    SlopeWE = 0x04,
    Ground = 0x05,
    RoadSideEW = 0x06,
    RoadSideWE = 0x07,
    RoadSideSN = 0x08,
    RoadSideNS = 0x09,
    Wall = 0x0A,
    RoadCurve = 0x0B,
    HandrailLight = 0x0C,
    Roof = 0x0D,
    RoadPedCross = 0x0E,
    RoadMark = 0x0F,
    /// 非地面、不可走，永遠在火車站上方。
    Unknown = 0x10,
}

/// 類型的數量，對應 C++ `Tile::kNbTypes`。
pub const NB_TYPES: usize = 0x11;

impl EType {
    /// 類型的數值。
    #[inline]
    pub fn value(self) -> u8 {
        self as u8
    }
}

/// 地圖 tile，對應 C++ `Tile`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    id: i32,
    not_alpha: bool,
    type_: EType,
    texture_location: Point2D,
}

impl Tile {
    pub const TILE_WIDTH: i32 = TILE_WIDTH;
    pub const TILE_HEIGHT: i32 = TILE_HEIGHT;
    pub const SUB_TILE_WIDTH: i32 = SUB_TILE_WIDTH;
    pub const SUB_TILE_HEIGHT: i32 = SUB_TILE_HEIGHT;

    pub fn new(id: i32, not_alpha: bool, type_: EType, texture_location: Point2D) -> Tile {
        Tile { id, not_alpha, type_, texture_location }
    }

    pub fn id(&self) -> i32 {
        self.id
    }

    pub fn type_(&self) -> EType {
        self.type_
    }

    /// 在 tileset 貼圖中的位置。
    pub fn texture_location(&self) -> Point2D {
        self.texture_location
    }

    /// 是不是道路類。
    pub fn is_road(&self) -> bool {
        let t = self.type_.value();
        self.type_ == EType::RoadCurve
            || self.type_ == EType::RoadPedCross
            || (t > EType::Ground.value() && t < EType::Wall.value())
    }

    /// 是不是階梯類。
    pub fn is_stairs(&self) -> bool {
        let t = self.type_.value();
        t > EType::None.value() && t < EType::Ground.value()
    }

    /// 走路資料。除了幾個特殊編號，就是 tile 的類型。
    ///
    /// 這個小修補讓地表描述完整並去掉多餘資料：
    /// 0x10 是非地面、不可走、永遠在火車站上方；0x11、0x12 是火車進站的地面。
    pub fn get_walk_data(&self) -> u8 {
        match self.id {
            0x80 => 0x11,
            0x81 => 0x12,
            0x8F => 0x00,
            0x93 => 0x00,
            _ => self.type_.value(),
        }
    }

    /// 是否至少有一個像素要畫。
    ///
    /// 這個旗標由 `TileManager::load_tile` 算出，而那裡的算式有 C++ 的索引 bug（見該處說明），
    /// 所以它不一定等於「確實有非透明像素」。
    #[inline]
    pub fn not_transparent(&self) -> bool {
        self.not_alpha
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: i32, t: EType) -> Tile {
        Tile::new(id, true, t, Point2D::new(0, 0))
    }

    #[test]
    fn type_values() {
        assert_eq!(EType::None.value(), 0);
        assert_eq!(EType::Ground.value(), 5);
        assert_eq!(EType::Unknown.value(), 0x10);
        assert_eq!(NB_TYPES, 0x11);
    }

    #[test]
    fn road_and_stairs() {
        assert!(tile(1, EType::RoadSideEW).is_road());
        assert!(tile(1, EType::RoadSideNS).is_road());
        assert!(tile(1, EType::RoadCurve).is_road());
        assert!(tile(1, EType::RoadPedCross).is_road());
        assert!(!tile(1, EType::Ground).is_road());
        assert!(!tile(1, EType::Wall).is_road());
        assert!(!tile(1, EType::RoadMark).is_road());
        assert!(tile(1, EType::SlopeSN).is_stairs());
        assert!(tile(1, EType::SlopeWE).is_stairs());
        assert!(!tile(1, EType::None).is_stairs());
        assert!(!tile(1, EType::Ground).is_stairs());
    }

    #[test]
    fn walk_data_special_ids() {
        assert_eq!(tile(0x80, EType::Ground).get_walk_data(), 0x11);
        assert_eq!(tile(0x81, EType::Ground).get_walk_data(), 0x12);
        assert_eq!(tile(0x8F, EType::Wall).get_walk_data(), 0x00);
        assert_eq!(tile(0x93, EType::Wall).get_walk_data(), 0x00);
        assert_eq!(tile(0x10, EType::Wall).get_walk_data(), 0x0A);
        assert_eq!(tile(0x82, EType::Unknown).get_walk_data(), 0x10);
    }
}
