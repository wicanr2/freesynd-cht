// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/position.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。

use std::fmt;

/// 以 tile 加 tile 內偏移表示的位置。一個 tile 為 256×256×128 世界單位。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TilePoint {
    pub tx: i32,
    pub ty: i32,
    pub tz: i32,
    pub ox: i32,
    pub oy: i32,
    pub oz: i32,
}

impl TilePoint {
    /// 對應 C++ `TilePoint(tile_x, tile_y, tile_z)`：偏移預設 (128, 128, 0)。
    pub const fn new(tx: i32, ty: i32, tz: i32) -> TilePoint {
        TilePoint { tx, ty, tz, ox: 128, oy: 128, oz: 0 }
    }

    pub const fn with_offset(tx: i32, ty: i32, tz: i32, ox: i32, oy: i32, oz: i32) -> TilePoint {
        TilePoint { tx, ty, tz, ox, oy, oz }
    }

    pub fn reset(&mut self) {
        *self = TilePoint::default();
    }

    pub fn init_from(&mut self, tp: &TilePoint) {
        *self = *tp;
    }

    /// 對應 C++ `TilePoint::equals`。C++ 原樣：不比較 `ox`。
    pub fn equals(&self, other: &TilePoint) -> bool {
        other.tx == self.tx && other.ty == self.ty && other.tz == self.tz && other.oy == self.oy && other.oz == self.oz
    }

    /// 對應 C++ `operator<`：只比 tx 與 ty 組成的鍵。
    pub fn less_than(&self, other: &TilePoint) -> bool {
        let a = self.tx | (self.ty << 16);
        let b = other.tx | (other.ty << 16);
        a < b
    }
}

impl fmt::Display for TilePoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {}, {} - {}, {}, {})", self.tx, self.ty, self.tz, self.ox, self.oy, self.oz)
    }
}

/// 世界座標。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct WorldPoint {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl WorldPoint {
    pub const fn new(x: i32, y: i32, z: i32) -> WorldPoint {
        WorldPoint { x, y, z }
    }

    pub fn from_tile_point(tp: &TilePoint) -> WorldPoint {
        WorldPoint { x: tp.tx * 256 + tp.ox, y: tp.ty * 256 + tp.oy, z: tp.tz * 128 + tp.oz }
    }

    pub fn convert_from_tile_point(&mut self, tp: &TilePoint) {
        *self = WorldPoint::from_tile_point(tp);
    }

    /// 對應 C++ `convertToTilePoint`：整數除法與取餘向零截斷，與 C++ 相同。
    pub fn convert_to_tile_point(&self, tp: &mut TilePoint) {
        tp.tx = self.x / 256;
        tp.ty = self.y / 256;
        tp.tz = self.z / 128;
        tp.ox = self.x % 256;
        tp.oy = self.y % 256;
        tp.oz = self.z % 128;
    }

    pub fn to_tile_point(&self) -> TilePoint {
        let mut tp = TilePoint::default();
        self.convert_to_tile_point(&mut tp);
        tp
    }

    pub fn equals(&self, other: &WorldPoint) -> bool {
        self == other
    }
}

impl From<TilePoint> for WorldPoint {
    fn from(tp: TilePoint) -> Self {
        WorldPoint::from_tile_point(&tp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_cpp_quirks() {
        let tp = TilePoint::with_offset(3, 4, 1, 10, 20, 30);
        let wp = WorldPoint::from_tile_point(&tp);
        assert_eq!(wp, WorldPoint::new(3 * 256 + 10, 4 * 256 + 20, 128 + 30));
        assert_eq!(wp.to_tile_point(), tp);
        // C++ 原樣：equals 不看 ox。
        let mut other = tp;
        other.ox = 99;
        assert!(tp.equals(&other));
        // 負座標向零截斷。
        let n = WorldPoint::new(-10, -300, -1).to_tile_point();
        assert_eq!((n.tx, n.ox, n.ty, n.oy), (0, -10, -1, -44));
    }
}
