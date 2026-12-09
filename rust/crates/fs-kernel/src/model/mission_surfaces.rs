// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 FreeSynd `kernel/src/model/mission.cpp` 從 `setSurfaces` 到檔尾的部分：地表、可走格、視線與遮擋判斷。
//!
//! 本檔目前只有空殼，由 kernel-sim 第二段（地表與尋路）移植；移植時在本檔加上 `mission.cpp` 的來源行。
//! 簽名照 C++，指標參數的對應：
//!
//! | C++ | Rust |
//! |---|---|
//! | `TilePoint &`、`TilePoint *`（非空） | `&mut TilePoint` |
//! | `WorldPoint *`（可為空） | `Option<&mut WorldPoint>` |
//! | `double *`（可為空） | `Option<&mut f64>` |
//! | `ShootableMapObject **pTarget` | `&mut Option<ObjRef>` |
//! | `const ShootableMapObject *pOrigin`、回傳的 `MapObject *` | `Option<ObjRef>` |
//! | `int &box`（`box` 是 Rust 關鍵字） | `box_: &mut i32` |

use super::ids::{ObjRef, PedId};
use super::mission::Mission;
use super::position::{TilePoint, WorldPoint};

/// 對應 C++ `enum class SurfaceType : uint8_t`。
///
/// C++ 以 `static_cast<SurfaceType>` 把任意 walkdata 位元組轉成這個型別，列舉以外的值也合法，
/// 所以 Rust 用 `u8` 的新型別，具名值為關聯常數。`Unknown` 是 `Type10 + 1 = 0x11`，與 walkdata 0x11 相同（C++ 原樣）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SurfaceType(pub u8);

impl SurfaceType {
    pub const EMPTY: SurfaceType = SurfaceType(0x00);
    pub const TYPE01: SurfaceType = SurfaceType(0x01);
    pub const TYPE02: SurfaceType = SurfaceType(0x02);
    pub const TYPE03: SurfaceType = SurfaceType(0x03);
    pub const TYPE04: SurfaceType = SurfaceType(0x04);
    pub const TYPE0C: SurfaceType = SurfaceType(0x0C);
    pub const TYPE10: SurfaceType = SurfaceType(0x10);
    pub const UNKNOWN: SurfaceType = SurfaceType(0x11);
}

/// 對應 `constexpr bool isSolidSurface(SurfaceType type)`。
pub fn is_solid_surface(_surface: SurfaceType) -> bool {
    unimplemented!("kernel-sim 第二段：地表")
}

// ---- kernel-sim 第二段（地表）的空殼 ----

impl Mission {
    /// 對應 `setSurfaces()`：建立 `mtsurfaces`、`mdpoints`、`mdpoints_cp`。
    pub fn set_surfaces(&mut self) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `clrSurfaces()`。
    pub fn clr_surfaces(&mut self) {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `getWalkable(TilePoint &mtp)`。
    pub fn get_walkable(&self, _mtp: &mut TilePoint) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `getWalkableClosestByZ(TilePoint &mtp)`。
    pub fn get_walkable_closest_by_z(&self, _mtp: &mut TilePoint) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `checkBlockedByObject(pStartPt, pEndPt, dist, pOrigin)`。
    pub fn check_blocked_by_object(
        &self,
        _start_pt: &mut WorldPoint,
        _end_pt: &mut WorldPoint,
        _dist: &mut f64,
        _origin: Option<ObjRef>,
    ) -> Option<ObjRef> {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `checkBlockedByTile(originPosW, pTargetPosW, updateLoc, distanceMax, pInitialDistance = NULL)`。
    pub fn check_blocked_by_tile(
        &self,
        _origin_pos_w: &WorldPoint,
        _target_pos_w: &mut WorldPoint,
        _update_loc: bool,
        _distance_max: f64,
        _initial_distance: Option<&mut f64>,
    ) -> u8 {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `checkIfBlockersInShootingLine(originLoc, pTarget, pTargetPosW = NULL, setBlocker = false,
    /// checkTileOnly = false, maxr = -1.0, distTo = NULL, pOrigin = NULL)`。
    #[allow(clippy::too_many_arguments)]
    pub fn check_if_blockers_in_shooting_line(
        &self,
        _origin_loc: &WorldPoint,
        _target: &mut Option<ObjRef>,
        _target_pos_w: Option<&mut WorldPoint>,
        _set_blocker: bool,
        _check_tile_only: bool,
        _maxr: f64,
        _dist_to: Option<&mut f64>,
        _origin: Option<ObjRef>,
    ) -> u8 {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `getPathLengthBetween(pPed, objectToReach, maxLength, length)`。
    pub fn get_path_length_between(&self, _ped: PedId, _object_to_reach: ObjRef, _max_length: f64, _length: &mut f64) -> u8 {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `surfaceAt(x, y, z) const`。
    pub fn surface_at(&self, _x: i32, _y: i32, _z: i32) -> SurfaceType {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `getShootableTile(TilePoint *pLocT)`。
    pub fn get_shootable_tile(&self, _loc_t: &mut TilePoint) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `tryShiftX(int &bx, int by, int bzm, int &box, int &boy, int shift, int newBox, int newBoy, SurfaceType expected)`。
    #[allow(clippy::too_many_arguments)]
    pub fn try_shift_x(
        &self,
        _bx: &mut i32,
        _by: i32,
        _bzm: i32,
        _box_: &mut i32,
        _boy: &mut i32,
        _shift: i32,
        _new_box: i32,
        _new_boy: i32,
        _expected: SurfaceType,
    ) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `tryShiftY(int bx, int &by, int bzm, int &box, int &boy, int shift, int newBox, int newBoy, SurfaceType expected)`。
    #[allow(clippy::too_many_arguments)]
    pub fn try_shift_y(
        &self,
        _bx: i32,
        _by: &mut i32,
        _bzm: i32,
        _box_: &mut i32,
        _boy: &mut i32,
        _shift: i32,
        _new_box: i32,
        _new_boy: i32,
        _expected: SurfaceType,
    ) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `tryNeighbourAdjustments(int &bx, int &by, int bzm, int &box, int &boy)`。
    pub fn try_neighbour_adjustments(&self, _bx: &mut i32, _by: &mut i32, _bzm: i32, _box_: &mut i32, _boy: &mut i32) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `finalizeTile(TilePoint tempTile, TilePoint *pLocT)`。
    pub fn finalize_tile(&self, _temp_tile: TilePoint, _loc_t: &mut TilePoint) {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `finalizeDefault(TilePoint &tempTile, TilePoint *pLocT)`。
    pub fn finalize_default(&self, _temp_tile: &mut TilePoint, _loc_t: &mut TilePoint) {
        unimplemented!("kernel-sim 第二段：地表")
    }

    /// 對應 `isTileSolid(x, y, z, ox, oy, oz)`。
    pub fn is_tile_solid(&self, _x: i32, _y: i32, _z: i32, _ox: i32, _oy: i32, _oz: i32) -> bool {
        unimplemented!("kernel-sim 第二段：地表")
    }
}
