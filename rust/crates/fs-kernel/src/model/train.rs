// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/train.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/train.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 火車：車頭（`TrainHead`）帶著以 `next` 串起來的車身（`TrainBody`）。資料在 [`VehicleKind`]，方法寫在 `impl Mission`。
//!
//! 與 C++ 的差異：`changeTrainAndPassengersPosition` 的遞迴改成沿 `next` 迴圈，順序相同。

use super::cpp_cast::{f64_to_i32, f64_to_u32};
use super::ids::VehicleId;
use super::mission::{Mission, SimEnv};
use super::position::{TilePoint, WorldPoint};
use super::vehicle::{Vehicle, VehicleKind};
use crate::ia::actions::ActionSource;

impl Vehicle {
    /// 火車的下一節。不是火車時為 `None`。
    pub fn train_next(&self) -> Option<VehicleId> {
        match self.kind {
            VehicleKind::TrainBody { next, .. } | VehicleKind::TrainHead { next, .. } => next,
            VehicleKind::GenericCar { .. } => None,
        }
    }

    fn set_train_next(&mut self, n: Option<VehicleId>) {
        if let VehicleKind::TrainBody { next, .. } | VehicleKind::TrainHead { next, .. } = &mut self.kind {
            *next = n;
        }
    }

    /// `isMovementOnXAxis()`。不是火車時為 `false`。
    pub fn is_movement_on_x_axis(&self) -> bool {
        match self.kind {
            VehicleKind::TrainBody { move_on_x_axis, .. } | VehicleKind::TrainHead { move_on_x_axis, .. } => {
                move_on_x_axis
            }
            VehicleKind::GenericCar { .. } => false,
        }
    }
}

impl Mission {
    /// 對應 `TrainHead::appendTrainBody`：接在最後一節後面。
    pub fn train_append_body(&mut self, head: VehicleId, body: VehicleId) {
        let mut cur = head;
        let mut guard = 0usize;
        while let Some(n) = self.vehicles[cur.index()].train_next() {
            cur = n;
            guard += 1;
            if guard > self.vehicles.len() {
                log::error!(target: "TrainHead", "train chain loops");
                return;
            }
        }
        self.vehicles[cur.index()].set_train_next(Some(body));
    }

    /// 對應 `TrainHead::initMovementToDestination`：火車只走直線，目的地直接放進路徑。
    pub fn train_head_init_movement_to_destination(&mut self, vid: VehicleId, destination_pt: &TilePoint) -> bool {
        let v = &mut self.vehicles[vid.index()];
        v.clear_destination();
        v.movable.dest_path.push_front(*destination_pt);
        v.set_speed_to_max();
        true
    }

    /// 對應 `TrainHead::doMove`。
    pub fn train_head_do_move(&mut self, vid: VehicleId, elapsed: u32) -> bool {
        let mut updated = false;
        let mut remaining_time = elapsed;

        while remaining_time != 0 {
            let v = &self.vehicles[vid.index()];
            let Some(front) = v.movable.dest_path.front() else { break };
            let destination = WorldPoint::from_tile_point(front);
            let distance_to_next_node = v.base.distance_to_position(&destination);
            let speed = v.movable.speed() as f64;
            let mut available_time_to_next_node = (distance_to_next_node / speed) * 1000.0;
            if available_time_to_next_node > remaining_time as f64 {
                available_time_to_next_node = remaining_time as f64;
            }

            let current_pos = WorldPoint::from_tile_point(&v.base.pos);
            let mut distance_x = 0;
            let mut distance_y = 0;
            if v.is_movement_on_x_axis() {
                let diffx = destination.x - current_pos.x;
                distance_x =
                    f64_to_i32((diffx as f64 * (speed * available_time_to_next_node) / distance_to_next_node) / 1000.0);
            } else {
                let diffy = destination.y - current_pos.y;
                distance_y =
                    f64_to_i32((diffy as f64 * (speed * available_time_to_next_node) / distance_to_next_node) / 1000.0);
            }
            remaining_time = remaining_time.wrapping_sub(f64_to_u32(available_time_to_next_node));
            self.train_change_position(vid, distance_x, distance_y);
            self.train_stop_if_destination_reached(vid, &destination);
            updated = true;
        }
        updated
    }

    fn train_stop_if_destination_reached(&mut self, vid: VehicleId, destination_pt: &WorldPoint) {
        let v = &mut self.vehicles[vid.index()];
        let current_pos = WorldPoint::from_tile_point(&v.base.pos);
        let do_stop = if v.is_movement_on_x_axis() {
            (destination_pt.x - current_pos.x).abs() < 4
        } else {
            (destination_pt.y - current_pos.y).abs() < 4
        };
        if do_stop {
            v.movable.dest_path.pop_front();
            v.movable.stop();
        }
    }

    /// 對應 `changeTrainAndPassengersPosition`：移動這一節與它的乘客，再移動下一節。
    fn train_change_position(&mut self, vid: VehicleId, distance_x: i32, distance_y: i32) {
        let mut cur = Some(vid);
        let mut guard = 0usize;
        while let Some(c) = cur {
            let v = &mut self.vehicles[c.index()];
            v.base.add_offset_to_position(distance_x, distance_y);
            let pos = v.base.pos;
            for p in v.passengers.clone() {
                self.peds[p.index()].base.set_position_tp(&pos);
            }
            cur = self.vehicles[c.index()].train_next();
            guard += 1;
            if guard > self.vehicles.len() {
                log::error!(target: "TrainBody", "train chain loops");
                break;
            }
        }
    }

    /// 對應 `TrainBody::dropAllPassengers`：所有乘客在 `drop_pos` 下車；
    /// 我方幹員走到月台上的隊形位置，其他行人恢復劇本動作。
    pub fn train_drop_all_passengers(&mut self, vid: VehicleId, drop_pos: &TilePoint, env: &mut SimEnv<'_>) {
        while let Some(&pid) = self.vehicles[vid.index()].passengers.first() {
            self.ped_leave_vehicle(pid);
            self.peds[pid.index()].base.set_position_tp(drop_pos);
            if self.peds[pid.index()].is_our_agent() {
                let mut move_pos = *drop_pos;
                if self.vehicles[vid.index()].is_movement_on_x_axis() {
                    move_pos.ty += 2;
                } else {
                    move_pos.tx += 2;
                }
                // 月台比鐵軌高一層
                move_pos.tz += 1;
                let slot = self.peds[pid.index()].base.id() as usize;
                self.squad.get_position_in_squad_formation(slot, &mut move_pos);
                self.ped_add_action_walk(pid, &move_pos, false, env);
            } else {
                self.ped_set_current_action_with_source(pid, ActionSource::Default, env);
            }
            self.vehicles[vid.index()].passengers.remove(0);
        }
    }
}
