// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/pathsurfaces.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 尋路用的節點描述。方向遮罩的值在 C++ 定義於 `pedpathfinding.cpp` 開頭，這裡一併放進來。

use fs_utils::common::is_bits_on_with_mask;

use super::position::WorldPoint;

/// 對應 C++ `floodPointDesc`：地圖上一個點的尋路描述。
///
/// `bf_node_desc` 是 [`MapFloodDesc`] 的位元組合；`dirh`、`dirm`、`dirl` 分別是往上一層、同層、下一層可走的方向：
/// 0x01 = (x, y + 1)；0x02 = (x + 1, y + 1)；0x04 = (x + 1, y)；0x08 = (x + 1, y - 1)；
/// 0x10 = (x, y - 1)；0x20 = (x - 1, y - 1)；0x40 = (x - 1, y)；0x80 = (x - 1, y + 1)，可以組合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FloodPointDesc {
    pub bf_node_desc: u8,
    pub dirh: u8,
    pub dirm: u8,
    pub dirl: u8,
    /// C++ `unsigned short`。
    pub lvl: u16,
}

impl FloodPointDesc {
    /// 尋路方向：北。
    pub const BMASK_DIR_NORTH: u8 = 0x10;
    /// 尋路方向：東北。
    pub const BMASK_DIR_NORTH_EAST: u8 = 0x08;
    /// 尋路方向：東。
    pub const BMASK_DIR_EAST: u8 = 0x04;
    /// 尋路方向：南。
    pub const BMASK_DIR_SOUTH: u8 = 0x01;
    /// 尋路方向：東南。
    pub const BMASK_DIR_SOUTH_EAST: u8 = 0x02;
    /// 尋路方向：西南。
    pub const BMASK_DIR_SOUTH_WEST: u8 = 0x80;
    /// 尋路方向：西。
    pub const BMASK_DIR_WEST: u8 = 0x40;
    /// 尋路方向：西北。
    pub const BMASK_DIR_NORTH_WEST: u8 = 0x20;

    pub fn is_direction_up_contains(&self, bm_direction: u8) -> bool {
        is_bits_on_with_mask(self.dirh, bm_direction)
    }

    pub fn is_direction_ground_contains(&self, bm_direction: u8) -> bool {
        is_bits_on_with_mask(self.dirm, bm_direction)
    }

    pub fn is_direction_down_contains(&self, bm_direction: u8) -> bool {
        is_bits_on_with_mask(self.dirl, bm_direction)
    }
}

/// 對應 C++ `mapFloodDesc`（位元值）。`m_fdDefReq` 與 `m_fdSafeWalk` 同值：地表定義完成後同一個位元改當「安全地面」。
pub mod map_flood_desc {
    pub const NOT_DEFINED: u8 = 0;
    pub const BASE_POINT: u8 = 1;
    pub const TARGET_POINT: u8 = 2;
    pub const LINK: u8 = 4;
    pub const WALKABLE: u8 = 8;
    pub const CONSTANT: u8 = 16;
    pub const NON_WALKABLE: u8 = 32;
    pub const DEF_REQ: u8 = 64;
    pub const SAFE_WALK: u8 = 64;
}

/// 對應 C++ `toSetDesc`。C++ 的 `floodPointDesc *pNode` 指向 `Mission::mdpoints_` 內的元素，Rust 改存索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToSetDesc {
    pub coords: WorldPoint,
    /// 節點在 `mdpoints`（或尋路時的複本）中的索引。
    pub node: usize,
}

/// 對應 C++ `lvlNodesDesc`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LvlNodesDesc {
    pub indxs: u16,
    pub n: u16,
}
