// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/vehicle.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/vehicle.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 車輛。C++ 的 `Vehicle`、`GenericCar`、`TrainBody`、`TrainHead` 合併成 [`Vehicle`]，
//! 子類別資料放在 [`VehicleKind`]；火車的部分在 `train.rs`。
//! 需要讀寫行人或任務的方法寫在本檔的 `impl Mission`。
//!
//! 與 C++ 的差異：
//!
//! - 乘客清單 `std::list<PedInstance *>` 改成 `Vec<PedId>`，順序相同。
//! - `initMovementToDestination` 的 `std::map<TilePoint, …>`／`std::set<TilePoint>` 以 `TilePoint::operator<`
//!   （只比 `tx | ty << 16`）排序；Rust 版以同一個鍵的 `BTreeMap` 重現，鍵相同時保留第一次插入的 `TilePoint`，與 `std::map` 相同。
//! - `doMove` 的浮點數轉整數用 `cpp_cast`，重現 C++ 在除以 0 等情況的結果。

use std::collections::{BTreeMap, BTreeSet};

use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::animation_player::AnimationMode;
use fs_engine::gfx::canvas::Canvas;
use fs_engine::gfx::tile::TILE_HEIGHT;

use super::cpp_cast::f64_to_i32;
use super::damage::{DamageToInflict, DamageType};
use super::ids::{ObjRef, ObjectNature, PedId, VehicleId};
use super::map::Map;
use super::map_object::{MapObject, MapObjectBase, MovableData, MovableMapObject, ShootableData, ShootableMapObject};
use super::mission::{Mission, SimEnv};
use super::position::TilePoint;

pub const VEHICLE_TYPE_LARGE_ARMORED: u8 = 0x01;
pub const VEHICLE_TYPE_LARGE_ARMORED_DAMAGED: u8 = 0x04;
pub const VEHICLE_TYPE_TRAIN_HEAD: u8 = 0x05;
pub const VEHICLE_TYPE_TRAIN_BODY: u8 = 0x09;
pub const VEHICLE_TYPE_REGULAR_CAR: u8 = 0x0D;
pub const VEHICLE_TYPE_FIRE_FIGHTER: u8 = 0x11;
pub const VEHICLE_TYPE_SMALL_ARMORED: u8 = 0x1C;
pub const VEHICLE_TYPE_POLICE: u8 = 0x24;
pub const VEHICLE_TYPE_MEDICS: u8 = 0x28;

/// 各子類別的資料。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VehicleKind {
    /// C++ `GenericCar`。
    GenericCar { driver: Option<PedId> },
    /// C++ `TrainBody`。
    TrainBody { next: Option<VehicleId>, move_on_x_axis: bool },
    /// C++ `TrainHead`（繼承 `TrainBody`）。
    TrainHead { next: Option<VehicleId>, move_on_x_axis: bool },
}

/// 對應 C++ `Vehicle` 與其子類別。
#[derive(Debug, Clone, PartialEq)]
pub struct Vehicle {
    pub(crate) base: MapObjectBase,
    pub(crate) shootable: ShootableData,
    pub(crate) movable: MovableData,
    pub(crate) passengers: Vec<PedId>,
    regular_animation: u16,
    burning_animation: u16,
    burnt_animation: u16,
    vtype: u8,
    pub(crate) kind: VehicleKind,
}

impl MapObject for Vehicle {
    fn base(&self) -> &MapObjectBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MapObjectBase {
        &mut self.base
    }
}

impl ShootableMapObject for Vehicle {
    fn shootable(&self) -> &ShootableData {
        &self.shootable
    }

    fn shootable_mut(&mut self) -> &mut ShootableData {
        &mut self.shootable
    }
}

impl MovableMapObject for Vehicle {
    fn movable(&self) -> &MovableData {
        &self.movable
    }

    fn movable_mut(&mut self) -> &mut MovableData {
        &mut self.movable
    }
}

impl Vehicle {
    /// 對應 `Vehicle(id, type, pMap, maxSpeed)`。
    fn with_kind(id: u16, vtype: u8, max_speed: i32, kind: VehicleKind) -> Vehicle {
        Vehicle {
            base: MapObjectBase::new(id, ObjectNature::Vehicle),
            shootable: ShootableData::default(),
            movable: MovableData::new(max_speed),
            passengers: Vec::new(),
            regular_animation: 0,
            burning_animation: 0,
            burnt_animation: 0,
            vtype,
            kind,
        }
    }

    /// 對應 `GenericCar(id, type, pMap, maxSpeed)`。
    pub fn new_generic_car(id: u16, vtype: u8, max_speed: i32) -> Vehicle {
        let mut v = Vehicle::with_kind(id, vtype, max_speed, VehicleKind::GenericCar { driver: None });
        v.movable.hold_on.way_free = 0;
        v
    }

    /// 對應 `TrainBody(id, type, pMap, startHp, isMoveOnXAxis, maxSpeed = 0)`。
    pub fn new_train_body(id: u16, vtype: u8, start_hp: i32, is_move_on_x_axis: bool, max_speed: i32) -> Vehicle {
        let mut v = Vehicle::with_kind(
            id,
            vtype,
            max_speed,
            VehicleKind::TrainBody { next: None, move_on_x_axis: is_move_on_x_axis },
        );
        v.shootable.set_health(start_hp);
        v.shootable.set_start_health(start_hp, false);
        v
    }

    /// 對應 `TrainHead(id, type, pMap, startHp, isMoveOnXAxis, maxSpeed)`。
    pub fn new_train_head(id: u16, vtype: u8, start_hp: i32, is_move_on_x_axis: bool, max_speed: i32) -> Vehicle {
        let mut v = Vehicle::new_train_body(id, vtype, start_hp, is_move_on_x_axis, max_speed);
        v.kind = VehicleKind::TrainHead { next: None, move_on_x_axis: is_move_on_x_axis };
        v
    }

    pub fn regular_animation(&self) -> u16 {
        self.regular_animation
    }

    pub fn burnt_animation(&self) -> u16 {
        self.burnt_animation
    }

    pub fn get_type(&self) -> u8 {
        self.vtype
    }

    /// 不是火車的車輛。
    pub fn is_car(&self) -> bool {
        self.vtype != VEHICLE_TYPE_TRAIN_HEAD && self.vtype != VEHICLE_TYPE_TRAIN_BODY
    }

    pub fn kind(&self) -> &VehicleKind {
        &self.kind
    }

    pub fn passengers(&self) -> &[PedId] {
        &self.passengers
    }

    /// C++ 比較行人的 `id()`；行人 id 不重複，比較 arena 索引結果相同。
    pub fn contains_ped(&self, p: PedId) -> bool {
        self.passengers.contains(&p)
    }

    /// `GenericCar::getDriver`。不是一般車輛時為 `None`。
    pub fn get_driver(&self) -> Option<PedId> {
        match self.kind {
            VehicleKind::GenericCar { driver } => driver,
            _ => None,
        }
    }

    pub fn is_driver(&self, p: PedId) -> bool {
        self.get_driver() == Some(p)
    }

    pub(crate) fn set_driver_field(&mut self, d: Option<PedId>) {
        if let VehicleKind::GenericCar { driver } = &mut self.kind {
            *driver = d;
        }
    }

    pub fn set_animations(&mut self, base_sprite_animation_id: u16) {
        let a = &mut self.base.anim;
        self.regular_animation = a.add_animation_with(base_sprite_animation_id, AnimationMode::Single, 8, 0);
        self.burning_animation =
            a.add_animation_with(base_sprite_animation_id.wrapping_add(8), AnimationMode::Loop, 8, 10000);
        self.burnt_animation =
            a.add_animation_with(base_sprite_animation_id.wrapping_add(12), AnimationMode::Single, 8, 0);
    }

    pub fn draw(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D) {
        let mut pos_with_offs = *screen_pos;
        pos_with_offs.y += TILE_HEIGHT / 3;
        pos_with_offs = self.base.add_offs(&pos_with_offs);

        // 車子在畫面外時不畫
        if pos_with_offs.y < -20 {
            return;
        }
        // C++ 的 kScreenHeight 是畫布高度，HD 設定檔下為 480，這裡直接取畫布高度
        if pos_with_offs.x < 90 && pos_with_offs.y < canvas.height() {
            return;
        }

        let mut offset_anim = self.base.get_discrete_direction(4) as u16;
        if self.base.anim.is_current_animation(self.regular_animation) {
            offset_anim *= 2;
        }
        self.base.anim.draw(canvas, anim_mgr, &pos_with_offs, offset_anim);
    }

    pub(crate) fn handle_animation_ended(&mut self, anim_mgr: &AnimationManager) {
        if self.base.anim.is_current_animation(self.burning_animation) {
            self.base.play(anim_mgr, self.burnt_animation);
        }
    }

    pub(crate) fn play_burning_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.burning_animation);
    }

    /// 對應 `setSpeedToMax()`：車輛的 `applySpeedModifier` 不修正速度。
    pub fn set_speed_to_max(&mut self) {
        let m = self.movable.max_speed;
        self.movable.set_speed(m);
    }

    /// 對應 `clearDestination()`。
    pub fn clear_destination(&mut self) {
        self.movable.clear_destination();
    }
}

/// 對應 `GenericCar::tileDir`：一格道路允許的行駛方向，四個半位元組各代表一個方向。
pub fn tile_dir(map: &Map, x: i32, y: i32, z: i32) -> u16 {
    let mut dir: u16 = 0x0;
    let t = |dx: i32, dy: i32| map.tile_at(x + dx, y + dy, z);
    match map.tile_at(x, y, z) {
        80 => {
            if t(1, 0) == 80 {
                dir = 0xFFF0;
            }
            if t(-1, 0) == 80 {
                dir = (4 << 8) | 0xF0FF;
            }
        }
        81 => {
            if t(0, -1) == 81 {
                dir = (2 << 4) | 0xFF0F;
            }
            if t(0, 1) == 81 {
                dir = (6 << 12) | 0x0FFF;
            }
        }
        106 => {
            dir = (2 << 4) | (6 << 12) | 0x0F00;
            if t(1, -1) != 118 {
                dir |= 0x0FF0;
            }
            if t(1, 1) != 118 {
                dir |= 0xFF00;
            }
            let near_tile = t(1, 0);
            if near_tile == 108 || near_tile == 109 {
                dir = (dir & 0x0FFF) | 0x6000;
            }
        }
        107 => {
            dir = (2 << 4) | (4 << 8) | (6 << 12) | 0x000F;
            if t(-1, -1) != 118 {
                dir |= 0x00FF;
            }
            if t(-1, 1) != 118 {
                dir |= 0xF00F;
            }
            let near_tile = t(-1, 0);
            if near_tile == 108 || near_tile == 109 {
                dir = (dir & 0xFF0F) | 0x0020;
            }
        }
        108 => {
            dir = (2 << 4) | (4 << 8) | 0xF000;
            if t(1, -1) != 118 {
                dir |= 0xF00F;
            }
            if t(-1, -1) != 118 {
                dir |= 0xFF00;
            }
            let near_tile = t(0, -1);
            if near_tile == 106 || near_tile == 107 {
                dir &= 0xFFF0;
            }
        }
        109 => {
            dir = (4 << 8) | (6 << 12) | 0x00F0;
            if t(1, 1) != 118 {
                dir |= 0x00FF;
            }
            if t(-1, 1) != 118 {
                dir |= 0x0FF0;
            }
            let near_tile = t(0, 1);
            if near_tile == 106 || near_tile == 107 {
                dir = (dir & 0xF0FF) | 0x0400;
            }
        }
        110 => dir = (2 << 4) | 0xFF00,
        111 => dir = (6 << 12) | 0x0FF0,
        112 => dir = (2 << 4) | (4 << 8) | 0xF00F,
        113 => dir = (4 << 8) | (6 << 12) | 0x00FF,
        120 => dir = (2 << 4) | 0xFF00,
        121 => dir = (6 << 12) | 0x0FF0,
        122 => dir = (4 << 8) | (6 << 12) | 0x00FF,
        123 => dir = (2 << 4) | (4 << 8) | 0xF00F,
        225 => {
            dir = 0xFFFF;
            let near_tile = t(0, 1);
            if near_tile == 106 || near_tile == 107 || near_tile == 80 || near_tile == 225 {
                dir = (dir & 0xF0FF) | 0x0400;
            }
            let near_tile = t(0, -1);
            if near_tile == 106 || near_tile == 107 || near_tile == 80 || near_tile == 225 {
                dir &= 0xFFF0;
            }
            let near_tile = t(1, 0);
            if near_tile == 108 || near_tile == 81 {
                dir = (dir & 0xFF0F) | 0x0020;
            }
            let near_tile = t(-1, 0);
            if near_tile == 109 || near_tile == 81 {
                dir = (dir & 0x0FFF) | 0x6000;
            }
            if dir == 0xFFFF {
                dir = 0x0;
            }
        }
        226 => {
            dir = 0xFFFF;
            let near_tile = t(0, 1);
            if near_tile == 106 || near_tile == 80 {
                dir = (dir & 0xF0FF) | 0x0400;
            }
            let near_tile = t(0, -1);
            if near_tile == 107 || near_tile == 80 {
                dir &= 0xFFF0;
            }
            let near_tile = t(1, 0);
            if near_tile == 108 || near_tile == 109 || near_tile == 81 || near_tile == 226 {
                dir = (dir & 0xFF0F) | 0x0020;
            }
            let near_tile = t(-1, 0);
            if near_tile == 108 || near_tile == 109 || near_tile == 81 || near_tile == 226 {
                dir = (dir & 0x0FFF) | 0x6000;
            }
            if dir == 0xFFFF {
                dir = 0;
            }
        }
        _ => dir = 0xFFFF,
    }
    dir
}

/// 對應 `GenericCar::dirWalkable`：能否從 `p` 開到 (x, y, z)。
pub fn dir_walkable(map: &Map, p: &TilePoint, x: i32, y: i32, z: i32) -> bool {
    if !map.is_tile_walkable_by_car(x, y, z) {
        return false;
    }
    let dir_start = tile_dir(map, p.tx, p.ty, p.tz);
    let dir_end = tile_dir(map, x, y, z);
    if dir_start == 0x0 || dir_end == 0x0 {
        return false;
    }
    if dir_start == 0xFFFF || dir_end == 0xFFFF {
        return true;
    }
    for mask in [0xF000u16, 0x0F00, 0x00F0, 0x000F] {
        if ((dir_start & mask) != mask || (dir_end & mask) != mask) && (dir_start & mask) == (dir_end & mask) {
            return true;
        }
    }
    false
}

/// `TilePoint::operator<` 的排序鍵。
fn tp_key(p: &TilePoint) -> i32 {
    p.tx | (p.ty << 16)
}

/// 以 `TilePoint::operator<` 排序的 `std::map<TilePoint, V>`：鍵只看 `tx | ty << 16`，保留第一次插入的 `TilePoint`。
#[derive(Debug, Default)]
struct TpMap<V> {
    m: BTreeMap<i32, (TilePoint, V)>,
}

impl<V: Copy> TpMap<V> {
    fn new() -> Self {
        TpMap { m: BTreeMap::new() }
    }

    /// `insert(pair)`：鍵已存在時不動。
    fn insert(&mut self, k: TilePoint, v: V) {
        self.m.entry(tp_key(&k)).or_insert((k, v));
    }

    /// `operator[](k) = v`：鍵已存在時保留原鍵、換值。
    fn set(&mut self, k: TilePoint, v: V) {
        self.m.entry(tp_key(&k)).and_modify(|e| e.1 = v).or_insert((k, v));
    }

    fn contains(&self, k: &TilePoint) -> bool {
        self.m.contains_key(&tp_key(k))
    }

    fn get(&self, k: &TilePoint) -> Option<V> {
        self.m.get(&tp_key(k)).map(|e| e.1)
    }
}

impl Mission {
    /// 對應 `Vehicle::animate`：`doUpdateState`（活著時 `doMove`）後更新動畫。
    pub(crate) fn vehicle_animate(&mut self, vid: VehicleId, elapsed: u32, env: &mut SimEnv<'_>) {
        if self.vehicles[vid.index()].shootable.health > 0 {
            self.vehicle_do_move(vid, elapsed);
        }
        let v = &mut self.vehicles[vid.index()];
        if v.base.anim.handle_tick(elapsed) {
            v.handle_animation_ended(env.anim_mgr);
        }
    }

    /// 對應虛擬函式 `doMove`。
    pub fn vehicle_do_move(&mut self, vid: VehicleId, elapsed: u32) -> bool {
        match self.vehicles[vid.index()].kind {
            VehicleKind::GenericCar { .. } => self.car_do_move(vid, elapsed),
            VehicleKind::TrainHead { .. } => self.train_head_do_move(vid, elapsed),
            VehicleKind::TrainBody { .. } => false,
        }
    }

    /// 對應虛擬函式 `initMovementToDestination`。
    pub fn vehicle_init_movement_to_destination(&mut self, vid: VehicleId, destination_pt: &TilePoint) -> bool {
        match self.vehicles[vid.index()].kind {
            VehicleKind::GenericCar { .. } => self.car_init_movement_to_destination(vid, destination_pt),
            VehicleKind::TrainHead { .. } => self.train_head_init_movement_to_destination(vid, destination_pt),
            VehicleKind::TrainBody { .. } => false,
        }
    }

    /// 對應 `Vehicle::addPassenger`（一般車輛另外指定駕駛）。
    pub fn vehicle_add_passenger(&mut self, vid: VehicleId, pid: PedId) {
        self.vehicle_base_add_passenger(vid, pid);
        if let VehicleKind::GenericCar { driver: None } = self.vehicles[vid.index()].kind
            && !self.peds[pid.index()].is_persuaded()
        {
            self.vehicles[vid.index()].set_driver_field(Some(pid));
        }
    }

    /// `Vehicle::addPassenger`（基底類別版本）。
    fn vehicle_base_add_passenger(&mut self, vid: VehicleId, pid: PedId) {
        if !self.vehicles[vid.index()].contains_ped(pid) {
            self.vehicles[vid.index()].passengers.push(pid);
            self.peds[pid.index()].put_in_vehicle(vid);
        }
    }

    /// 對應 `Vehicle::dropPassenger`（一般車輛另外重選駕駛）。
    pub fn vehicle_drop_passenger(&mut self, vid: VehicleId, pid: PedId) {
        self.vehicle_base_drop_passenger(vid, pid);
        let v = &mut self.vehicles[vid.index()];
        if let VehicleKind::GenericCar { driver } = v.kind
            && driver == Some(pid)
        {
            v.set_driver_field(None);
            v.clear_destination();
            let new_driver = v.passengers.iter().copied().find(|p| !self.peds[p.index()].is_persuaded());
            self.vehicles[vid.index()].set_driver_field(new_driver);
        }
    }

    fn vehicle_base_drop_passenger(&mut self, vid: VehicleId, pid: PedId) {
        if let Some(pos) = self.vehicles[vid.index()].passengers.iter().position(|p| *p == pid) {
            self.ped_leave_vehicle(pid);
            self.vehicles[vid.index()].passengers.remove(pos);
        }
    }

    /// 對應 `GenericCar::setDriver(pPed, forceDriver = true)`。
    pub fn car_set_driver(&mut self, vid: VehicleId, pid: PedId, force_driver: bool) {
        let v = &mut self.vehicles[vid.index()];
        if v.get_driver().is_none() || force_driver {
            v.set_driver_field(Some(pid));
        }
        if !self.vehicles[vid.index()].contains_ped(pid) {
            self.vehicle_base_add_passenger(vid, pid);
        }
    }

    pub fn vehicle_contains_our_agents(&self, vid: VehicleId) -> bool {
        self.vehicles[vid.index()].passengers.iter().any(|p| self.peds[p.index()].is_our_agent())
    }

    /// 對應 `containsHostilesForPed`：乘客中是否有 `pid` 的敵人。
    pub fn vehicle_contains_hostiles_for_ped(&mut self, vid: VehicleId, pid: PedId, hostile_desc_alt: u32) -> bool {
        let passengers = self.vehicles[vid.index()].passengers.clone();
        passengers.into_iter().any(|p| self.ped_is_hostile_to(pid, ObjRef::Ped(p), hostile_desc_alt))
    }

    /// 對應 `GenericCar::initMovementToDestination`：在道路上找一條到目的地的路線。
    pub fn car_init_movement_to_destination(&mut self, vid: VehicleId, destination_pt: &TilePoint) -> bool {
        let map = std::sync::Arc::clone(&self.map);
        let car = &mut self.vehicles[vid.index()];
        let pos = car.base.pos;
        let mut open: TpMap<u16> = TpMap::new();
        let mut closed: BTreeSet<i32> = BTreeSet::new();
        let mut parent: TpMap<TilePoint> = TpMap::new();
        let mut basex = pos.tx;
        let mut basey = pos.ty;
        let mut path2add: Vec<TilePoint> = Vec::with_capacity(16);

        let mut x = destination_pt.tx;
        let mut y = destination_pt.ty;
        let mut z = destination_pt.tz;
        let ox = destination_pt.ox;
        let oy = destination_pt.oy;

        map.adj_xyz(&mut x, &mut y, &mut z);
        // 目前的實作：z 以車子所在層減 1 計算
        z = pos.tz - 1;

        car.clear_destination();
        if !car.base.is_drawable() || car.shootable.is_dead() || !map.is_tile_walkable_by_car(x, y, z) {
            return false;
        }

        if !map.is_tile_walkable_by_car(pos.tx, pos.ty, z) {
            let current_pos = TilePoint::with_offset(pos.tx, pos.ty, z, pos.ox, pos.oy, 0);
            if !find_path_to_nearest_walkable_tile(&map, &pos, &current_pos, &mut basex, &mut basey, &mut path2add) {
                return false;
            }
        }

        let mut closest = TilePoint::default();
        let mut closest_dist: f32 = 100000.0;

        let mut wrong_dir: u16 = car.base.get_discrete_direction(4) as u16;
        wrong_dir = match wrong_dir {
            0 => 0x0400,
            1 => 0x6000,
            2 => 0x0,
            3 => 0x0020,
            other => other,
        };
        open.insert(TilePoint::with_offset(basex, basey, z, pos.ox, pos.oy, 0), wrong_dir);
        let mut watch_dog = 1000;
        let dest_path = &mut car.movable.dest_path;
        while !open.m.is_empty() {
            watch_dog -= 1;
            let mut dist: f32 = 100000.0;
            let mut p = TilePoint::default();
            let mut pit: Option<i32> = None;
            for (k, (tp, v)) in open.m.iter() {
                let dx = (x - tp.tx) as f32;
                let dy = (y - tp.ty) * (y - tp.ty);
                let d = (dx * (x - tp.tx) as f32 + dy as f32).sqrt();
                if d < dist {
                    dist = d;
                    p = *tp;
                    pit = Some(*k);
                    wrong_dir = *v;
                }
            }
            if dist < closest_dist {
                closest = p;
                closest_dist = dist;
            }
            if let Some(k) = pit {
                open.m.remove(&k);
            }
            closed.insert(tp_key(&p));
            if (p.tx == x && p.ty == y && p.tz == z) || watch_dog < 0 {
                if watch_dog < 0 {
                    p = closest;
                    dest_path.push_front(TilePoint::with_offset(p.tx, p.ty, p.tz, ox, oy, 0));
                } else {
                    dest_path.push_front(TilePoint::with_offset(x, y, z, ox, oy, 0));
                }
                while let Some(pp) = parent.get(&p) {
                    p = pp;
                    if p.tx == pos.tx && p.ty == pos.ty && p.tz == z {
                        break;
                    }
                    dest_path.push_front(p);
                }
                break;
            }
            let mut neighbours: TpMap<u16> = TpMap::new();
            let good_dir = tile_dir(&map, p.tx, p.ty, p.tz);
            if wrong_dir != 0x6000
                && p.tx > 0
                && dir_walkable(&map, &p, p.tx - 1, p.ty, p.tz)
                && ((good_dir & 0xF000) == 0x6000 || good_dir == 0xFFFF)
            {
                neighbours.set(TilePoint::new(p.tx - 1, p.ty, p.tz), 0x0020);
            }
            if wrong_dir != 0x0020
                && p.tx < map.max_x()
                && dir_walkable(&map, &p, p.tx + 1, p.ty, p.tz)
                && ((good_dir & 0x00F0) == 0x0020 || good_dir == 0xFFFF)
            {
                neighbours.set(TilePoint::new(p.tx + 1, p.ty, p.tz), 0x6000);
            }
            if wrong_dir != 0x0400
                && p.ty > 0
                && dir_walkable(&map, &p, p.tx, p.ty - 1, p.tz)
                && ((good_dir & 0x0F00) == 0x0400 || good_dir == 0xFFFF)
            {
                neighbours.set(TilePoint::new(p.tx, p.ty - 1, p.tz), 0x0);
            }
            if wrong_dir != 0x0000
                && p.ty < map.max_y()
                && dir_walkable(&map, &p, p.tx, p.ty + 1, p.tz)
                && ((good_dir & 0x000F) == 0x0 || good_dir == 0xFFFF)
            {
                neighbours.set(TilePoint::new(p.tx, p.ty + 1, p.tz), 0x0400);
            }

            for (tp, v) in neighbours.m.values() {
                if dir_walkable(&map, &p, tp.tx, tp.ty, tp.tz) && !open.contains(tp) && !closed.contains(&tp_key(tp)) {
                    parent.set(*tp, p);
                    open.insert(*tp, *v);
                }
            }
        }

        if !car.movable.dest_path.is_empty() {
            car.set_speed_to_max();
            let mut curox = pos.ox;
            let mut curoy = pos.oy;
            for it in car.movable.dest_path.iter_mut() {
                match tile_dir(&map, it.tx, it.ty, it.tz) {
                    0xFFF0 | 0xFF20 => {
                        it.ox = 200;
                        it.oy = 32;
                    }
                    0xF4FF => {
                        it.ox = 32;
                        it.oy = 200;
                    }
                    0xFF2F | 0xF42F => {
                        it.ox = 32;
                        it.oy = 32;
                    }
                    0x6FFF | 0x64FF => {
                        it.ox = 32;
                        it.oy = 200;
                    }
                    0x6FF0 => {
                        it.ox = 200;
                        it.oy = 200;
                    }
                    _ => {
                        it.ox = curox;
                        it.oy = curoy;
                    }
                }
                curox = it.ox;
                curoy = it.oy;
                it.tz = pos.tz;
            }
        }

        if !path2add.is_empty() && !car.movable.dest_path.is_empty() {
            for it in path2add.iter_mut().rev() {
                it.tz = pos.tz;
                car.movable.dest_path.push_front(*it);
            }
        }

        !car.movable.dest_path.is_empty()
    }

    /// 對應 `GenericCar::doMove`：沿路徑移動，乘客跟著車子。
    pub fn car_do_move(&mut self, vid: VehicleId, elapsed: u32) -> bool {
        let car = &mut self.vehicles[vid.index()];
        let mut updated = false;
        let mut used_time = elapsed as i32;

        while !car.movable.dest_path.is_empty() && used_time != 0 {
            if car.movable.hold_on.way_free == 1 {
                // 等待
                return updated;
            } else if car.movable.hold_on.way_free == 2 {
                car.clear_destination();
                return updated;
            }
            let front = *car.movable.dest_path.front().unwrap();
            let pos = &mut car.base.pos;
            let adx = front.tx * 256 + front.ox;
            let ady = front.ty * 256 + front.oy;
            let atx = pos.tx * 256 + pos.ox;
            let aty = pos.ty * 256 + pos.oy;
            let diffx = adx - atx;
            let diffy = ady - aty;

            if diffx.abs() < 16 && diffy.abs() < 16 {
                pos.oy = front.oy;
                pos.ox = front.ox;
                pos.ty = front.ty;
                pos.tx = front.tx;
                car.movable.dest_path.pop_front();
                if car.movable.dest_path.is_empty() {
                    car.movable.stop();
                }
                updated = true;
            } else {
                car.base.set_direction_xy(diffx, diffy);
                let speed = car.movable.speed();
                let mut dx = 0;
                let mut dy = 0;
                let d = ((diffx.wrapping_mul(diffx).wrapping_add(diffy.wrapping_mul(diffy))) as f64).sqrt();
                let mut avail_time_use = (d / speed as f64) * 1000.0;
                if avail_time_use > used_time as f64 {
                    avail_time_use = used_time as f64;
                }
                if diffx.abs() > 0 {
                    dx = f64_to_i32((diffx as f64 * (speed as f64 * avail_time_use) / d) / 1000.0);
                }
                if diffy.abs() > 0 {
                    dy = f64_to_i32((diffy as f64 * (speed as f64 * avail_time_use) / d) / 1000.0);
                }
                if dx != 0 || dy != 0 {
                    let prv_time = used_time;
                    if dx != 0 {
                        used_time = used_time
                            .wrapping_sub(f64_to_i32((dx as f64 * 1000.0 * d) / (diffx.wrapping_mul(speed)) as f64));
                    } else {
                        used_time = used_time
                            .wrapping_sub(f64_to_i32((dy as f64 * 1000.0 * d) / (diffy.wrapping_mul(speed)) as f64));
                    }
                    if used_time < 0 || prv_time == used_time {
                        used_time = 0;
                    }
                } else {
                    used_time = 0;
                }

                car.base.add_offset_to_position(dx, dy);

                let pos = car.base.pos;
                if let Some(f) = car.movable.dest_path.front()
                    && f.tx == pos.tx
                    && f.ty == pos.ty
                    && f.ox == pos.ox
                    && f.oy == pos.oy
                {
                    car.movable.dest_path.pop_front();
                }
                if car.movable.dest_path.is_empty() {
                    car.movable.stop();
                }
                updated = true;
            }
        }

        if car.movable.dest_path.is_empty() && car.movable.is_moving() {
            log::debug!(target: "GenericCar", "Destination Unknown, full speed driving = {} ... doing full stop", car.movable.speed());
            car.movable.stop();
        }

        let pos = car.base.pos;
        let passengers = car.passengers.clone();
        for p in passengers {
            self.peds[p.index()].base.set_position_tp(&pos);
        }
        updated
    }

    /// 對應 `GenericCar::handleHit`。車輛被打爆時燒毀、放下所有乘客並爆炸；
    /// 被我方幹員打到時，非我方的駕駛會下車步行離開。
    pub fn car_handle_hit(&mut self, vid: VehicleId, d: &DamageToInflict, env: &mut SimEnv<'_>) {
        if self.vehicles[vid.index()].shootable.health <= 0 {
            return;
        }
        self.vehicles[vid.index()].shootable.decrease_health(d.dvalue);
        if self.vehicles[vid.index()].shootable.health == 0 {
            let v = &mut self.vehicles[vid.index()];
            v.clear_destination();
            if matches!(d.dtype, DamageType::Bullet | DamageType::Laser | DamageType::Burn | DamageType::Explosion) {
                v.play_burning_animation(env.anim_mgr);
            }
            v.set_driver_field(None);
            while let Some(&p) = self.vehicles[vid.index()].passengers.first() {
                self.vehicle_drop_passenger(vid, p);
            }
            self.create_explosion(env, ObjRef::Vehicle(vid), 512.0, 16);
        } else if let Some(driver) = self.vehicles[vid.index()].get_driver()
            && !self.peds[driver.index()].is_our_agent()
        {
            let shooter_is_our_agent =
                d.d_owner.and_then(ObjRef::as_ped).is_some_and(|s| self.peds[s.index()].is_our_agent());
            if shooter_is_our_agent {
                self.vehicle_drop_passenger(vid, driver);
                self.ped_destroy_all_actions(driver, true);
                self.ped_add_to_default_actions_walk_to_direction(driver);
            }
        }
    }
}

/// 對應 `GenericCar::findPathToNearestWalkableTile`：車子不在道路上時，往四個方向找最近的道路格。
fn find_path_to_nearest_walkable_tile(
    map: &Map,
    pos: &TilePoint,
    start_pt: &TilePoint,
    basex: &mut i32,
    basey: &mut i32,
    path2add: &mut Vec<TilePoint>,
) -> bool {
    let mut d_best = 100000;
    let mut path2wtile: Vec<TilePoint> = Vec::with_capacity(16);

    // 四個方向：(x 增量, y 增量)，順序照 C++
    for (sx, sy) in [(1i32, 0i32), (-1, 0), (0, -1), (0, 1)] {
        path2wtile.clear();
        let mut pntile = *start_pt;
        for k in 1..16 {
            let i = k * (sx + sy);
            let (nx, ny) = (pos.tx + i * sx.abs(), pos.ty + i * sy.abs());
            if (sx > 0 && nx >= map.max_x())
                || (sx < 0 && nx < 0)
                || (sy < 0 && ny < 0)
                || (sy > 0 && ny >= map.max_y())
            {
                break;
            }
            if sx != 0 {
                pntile.tx = nx;
            } else {
                pntile.ty = ny;
            }
            path2wtile.push(pntile);
            if map.is_tile_walkable_by_car(nx, ny, start_pt.tz) {
                let d_cur = i * i;
                if d_cur < d_best {
                    d_best = d_cur;
                    path2add.clear();
                    path2add.extend_from_slice(&path2wtile);
                    *basex = nx;
                    *basey = ny;
                    break;
                }
            }
        }
    }
    d_best != 100000
}
