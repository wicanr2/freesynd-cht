// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 FreeSynd `kernel/src/model/pedpathfinding.cpp`：行人的尋路與移動。
//!
//! 本檔目前只有空殼，由 kernel-sim 第二段（地表與尋路）移植；移植時在本檔加上 `pedpathfinding.cpp` 的來源行。
//! 尋路用的暫存結構在 `path_surfaces.rs`，地表資料在 `Mission::mtsurfaces`、`Mission::mdpoints`、`Mission::mdpoints_cp`。

use super::ids::PedId;
use super::mission::{Mission, SimEnv};
use super::path::DirMoveType;
use super::position::TilePoint;

impl Mission {
    /// 對應 `PedInstance::initMovementToDestination(m, destinationPt)`：計算到目的地的路徑，放進 `movable.dest_path`。
    pub fn ped_init_movement_to_destination(&mut self, _pid: PedId, _destination_pt: &TilePoint) -> bool {
        unimplemented!("kernel-sim 第二段：地表與尋路")
    }

    /// 對應 `PedInstance::doMove(elapsed, pMission)`：沿路徑前進。
    pub fn ped_do_move(&mut self, _pid: PedId, _elapsed: u32, _env: &mut SimEnv<'_>) -> bool {
        unimplemented!("kernel-sim 第二段：地表與尋路")
    }

    /// 對應 `PedInstance::moveToDir(m, elapsed, dir_move, dir, t_posx, t_posy, dist, set_dist)`：往一個方向移動。
    /// C++ 的 `int* dist` 可為空，改成 `Option<&mut i32>`。
    #[allow(clippy::too_many_arguments)]
    pub fn ped_move_to_dir(
        &mut self,
        _pid: PedId,
        _elapsed: u32,
        _dir_move: &mut DirMoveType,
        _dir: i32,
        _t_posx: i32,
        _t_posy: i32,
        _dist: Option<&mut i32>,
        _set_dist: bool,
    ) -> u8 {
        unimplemented!("kernel-sim 第二段：地表與尋路")
    }
}
