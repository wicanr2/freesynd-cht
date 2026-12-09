// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/mapobject.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/mapobject.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 的 `MapObject` → `ShootableMapObject` → `ShootableMovableMapObject` 繼承鏈依 ADR 0002 拆成三塊資料：
//!
//! | C++ 類別 | Rust | 內容 |
//! |---|---|---|
//! | `MapObject` | [`MapObjectBase`] | id、種類、位置、尺寸、方向、動畫播放器、可繪製旗標 |
//! | `ShootableMapObject` | [`ShootableData`] | 生命值 |
//! | `ShootableMovableMapObject` | [`MovableData`] | 速度、目的地路徑、`hold_on_` |
//!
//! 各物件型別以欄位持有需要的部分，並實作 [`MapObject`]、[`ShootableMapObject`]、[`MovableMapObject`] 取得它們。
//! 虛擬函式（`animate`、`draw`、`doUpdateState`、`handleHit` 等）改成 `impl Mission` 上依 [`ObjRef`] 分派的方法。
//!
//! 與 C++ 的差異：
//!
//! - `MapObject::pMap_` 不存；需要地圖的地方經由 `Mission::map()`。
//! - `playAnimation` 多一個 `&AnimationManager` 參數（見 `fs_engine::gfx::animation_player`）。
//! - `isCloseTo`、`distanceToPosition` 的整數平方在 C++ 溢位時是未定義行為；這裡用二補數繞回，與 GCC 實際結果相同。

use std::collections::VecDeque;

use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::animation_player::AnimationPlayer;
use fs_engine::gfx::tile::{TILE_HEIGHT, TILE_WIDTH};

use super::cpp_cast::f64_to_i32;
use super::ids::{ObjRef, ObjectNature};
use super::position::{TilePoint, WorldPoint};

/// 對應 C++ `MapObject::FreeWay`：行進路線被門等物件擋住時的資訊。
///
/// `way_free`：0 = 可通行，1 = 等待，2 = 停止並清除目的地（C++ 型別是 `char`）。
/// C++ 建構時只有行人與一般車輛把 `wayFree` 設 0，其餘欄位未初始化；Rust 全部取零值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FreeWay {
    pub way_free: i8,
    pub tilex: i32,
    pub tiley: i32,
    pub tilez: i32,
    pub xadj: i32,
    pub yadj: i32,
    /// 擋路的物件（C++ `MapObject *pathBlocker`）。
    pub path_blocker: Option<ObjRef>,
}

/// 對應 C++ `MapObject` 的資料成員。
#[derive(Debug, Clone)]
pub struct MapObjectBase {
    pub(crate) id: u16,
    pub(crate) nature: ObjectNature,
    /// 物件在地圖上的位置。
    pub(crate) pos: TilePoint,
    pub(crate) size_x: i32,
    pub(crate) size_y: i32,
    pub(crate) size_z: i32,
    /// 方向，256 等分的角度。
    pub(crate) dir: i32,
    /// 動畫播放器（C++ `std::unique_ptr<AnimationPlayer> animationPlayer_`）。
    pub(crate) anim: AnimationPlayer,
    drawable: bool,
}

impl PartialEq for MapObjectBase {
    /// `AnimationPlayer` 沒有實作 `PartialEq`；這裡比較它對外可見的狀態（已登記動畫數、目前動畫、影格、是否播放中）。
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.nature == other.nature
            && self.pos == other.pos
            && (self.size_x, self.size_y, self.size_z) == (other.size_x, other.size_y, other.size_z)
            && self.dir == other.dir
            && self.drawable == other.drawable
            && self.anim.num_animations() == other.anim.num_animations()
            && self.anim.current_animation_id() == other.anim.current_animation_id()
            && self.anim.current_animation() == other.anim.current_animation()
            && self.anim.frame() == other.anim.frame()
            && self.anim.is_playing() == other.anim.is_playing()
    }
}

impl MapObjectBase {
    /// 對應 C++ `MapObject(id, pMap, nature)`：尺寸 (1, 1, 2)，方向 0，可繪製，位置全部為 0。
    pub fn new(id: u16, nature: ObjectNature) -> MapObjectBase {
        MapObjectBase {
            id,
            nature,
            pos: TilePoint::default(),
            size_x: 1,
            size_y: 1,
            size_z: 2,
            dir: 0,
            anim: AnimationPlayer::new(),
            drawable: true,
        }
    }

    pub fn nature(&self) -> ObjectNature {
        self.nature
    }

    pub fn is(&self, nature: ObjectNature) -> bool {
        self.nature == nature
    }

    /// 對應 `natureName()`。
    pub fn nature_name(&self) -> &'static str {
        match self.nature {
            ObjectNature::Ped => "Ped",
            ObjectNature::Weapon => "Weapon",
            ObjectNature::Static => "Static",
            ObjectNature::Vehicle => "Vehicle",
            ObjectNature::Undefined => "Undefined",
        }
    }

    pub fn id(&self) -> u16 {
        self.id
    }

    pub fn position(&self) -> &TilePoint {
        &self.pos
    }

    pub fn set_position(&mut self, tile_x: i32, tile_y: i32, tile_z: i32, off_x: i32, off_y: i32, off_z: i32) {
        self.pos = TilePoint::with_offset(tile_x, tile_y, tile_z, off_x, off_y, off_z);
    }

    pub fn set_position_tp(&mut self, pos: &TilePoint) {
        self.pos.init_from(pos);
    }

    /// 對應 `setPosition(const WorldPoint &)`：整數除法與取餘向零截斷。
    pub fn set_position_wp(&mut self, pos: &WorldPoint) {
        self.set_position(pos.x / 256, pos.y / 256, pos.z / 128, pos.x % 256, pos.y % 256, pos.z % 128);
    }

    /// 依階梯的類型（`mtsurfaces_` 的值）調整 z 偏移。
    pub fn offz_on_stairs(&mut self, twd: u8) {
        self.pos.oz = match twd {
            0x01 => 127 - (self.pos.oy >> 1),
            0x02 => self.pos.oy >> 1,
            0x03 => self.pos.ox >> 1,
            0x04 => 127 - (self.pos.ox >> 1),
            _ => 0,
        };
    }

    pub fn tile_x(&self) -> i32 {
        self.pos.tx
    }

    pub fn tile_y(&self) -> i32 {
        self.pos.ty
    }

    pub fn tile_z(&self) -> i32 {
        self.pos.tz
    }

    pub fn set_tile_x(&mut self, x: i32) {
        self.pos.tx = x;
    }

    pub fn set_tile_y(&mut self, y: i32) {
        self.pos.ty = y;
    }

    pub fn set_tile_z(&mut self, z: i32) {
        self.pos.tz = z;
    }

    pub fn off_x(&self) -> i32 {
        self.pos.ox
    }

    pub fn off_y(&self) -> i32 {
        self.pos.oy
    }

    pub fn off_z(&self) -> i32 {
        self.pos.oz
    }

    /// 設定 x 偏移，超出 0..=255 時調整 tile。
    pub fn set_off_x(&mut self, n: i32) {
        self.pos.ox = n;
        while self.pos.ox < 0 {
            self.pos.ox += 256;
            self.pos.tx -= 1;
        }
        while self.pos.ox > 255 {
            self.pos.ox -= 256;
            self.pos.tx += 1;
        }
    }

    /// 設定 y 偏移，超出 0..=255 時調整 tile。
    pub fn set_off_y(&mut self, n: i32) {
        self.pos.oy = n;
        while self.pos.oy < 0 {
            self.pos.oy += 256;
            self.pos.ty -= 1;
        }
        while self.pos.oy > 255 {
            self.pos.oy -= 256;
            self.pos.ty += 1;
        }
    }

    /// 設定 z 偏移，超出 0..=127 時調整 tile。
    pub fn set_off_z(&mut self, n: i32) {
        self.pos.oz = n;
        while self.pos.oz < 0 {
            self.pos.oz += 128;
            self.pos.tz -= 1;
        }
        while self.pos.oz > 127 {
            self.pos.oz -= 128;
            self.pos.tz += 1;
        }
    }

    /// 對應 `ShootableMovableMapObject::addOffsetToPosition`：加上偏移並調整 tile，tile 有變時回傳 `true`。
    pub fn add_offset_to_position(&mut self, n_off_x: i32, n_off_y: i32) -> bool {
        self.pos.ox = self.pos.ox.wrapping_add(n_off_x);
        self.pos.oy = self.pos.oy.wrapping_add(n_off_y);
        let mut changed = false;
        while self.pos.ox < 0 {
            self.pos.ox += 256;
            self.pos.tx -= 1;
            changed = true;
        }
        while self.pos.ox > 255 {
            self.pos.ox -= 256;
            self.pos.tx += 1;
            changed = true;
        }
        while self.pos.oy < 0 {
            self.pos.oy += 256;
            self.pos.ty -= 1;
            changed = true;
        }
        while self.pos.oy > 255 {
            self.pos.oy -= 256;
            self.pos.ty += 1;
            changed = true;
        }
        changed
    }

    pub fn size_x(&self) -> i32 {
        self.size_x
    }

    pub fn size_y(&self) -> i32 {
        self.size_y
    }

    pub fn size_z(&self) -> i32 {
        self.size_z
    }

    pub fn set_size(&mut self, size_x: i32, size_y: i32, size_z: i32) {
        self.size_x = size_x;
        self.size_y = size_y;
        self.size_z = size_z;
    }

    /// 兩物件位置相同（`TilePoint::equals`，C++ 原樣不比 `ox`）。
    pub fn same_position(&self, other: &MapObjectBase) -> bool {
        self.pos.equals(&other.pos)
    }

    /// 是否在同一個 tile。
    pub fn same_tile(&self, pos_t: &TilePoint) -> bool {
        pos_t.tx == self.pos.tx && pos_t.ty == self.pos.ty && pos_t.tz == self.pos.tz
    }

    /// 對應 `isCloseTo(MapObject *, distance)`。
    pub fn is_close_to_object(&self, other: &MapObjectBase, distance: i32) -> bool {
        self.is_close_to(&WorldPoint::from_tile_point(&other.pos), distance)
    }

    /// 與 `loc` 的距離小於 `distance`（比較平方，不開根號）。
    pub fn is_close_to(&self, loc: &WorldPoint, distance: i32) -> bool {
        let (cx, cy, cz) = self.diff_to(loc, 0);
        sq_sum(cx, cy, cz) < distance.wrapping_mul(distance)
    }

    pub fn distance_to_position(&self, pos: &WorldPoint) -> f64 {
        let (cx, cy, cz) = self.diff_to(pos, 0);
        (sq_sum(cx, cy, cz) as f64).sqrt()
    }

    /// 同上，但以物件高度的中點計算。
    pub fn distance_to_pos_sz(&self, pos: &WorldPoint) -> f64 {
        let (cx, cy, cz) = self.diff_to(pos, self.size_z >> 1);
        (sq_sum(cx, cy, cz) as f64).sqrt()
    }

    fn diff_to(&self, loc: &WorldPoint, add_z: i32) -> (i32, i32, i32) {
        let p = &self.pos;
        let cx = p.tx.wrapping_mul(256).wrapping_add(p.ox).wrapping_sub(loc.x);
        let cy = p.ty.wrapping_mul(256).wrapping_add(p.oy).wrapping_sub(loc.y);
        let cz = p.tz.wrapping_mul(128).wrapping_add(p.oz).wrapping_add(add_z).wrapping_sub(loc.z);
        (cx, cy, cz)
    }

    /// 在同一個 tile 上，本物件是否在 `other` 後方（繪製順序用）。
    pub fn is_behind_object_on_same_tile(&self, other: &MapObjectBase) -> bool {
        self.pos.ox < other.pos.ox || self.pos.oy < other.pos.oy
    }

    pub fn set_direction(&mut self, dir: i32) {
        debug_assert!(dir >= 0);
        self.dir = dir;
    }

    /// 對應 `setDirection(posx, posy, NULL)`：依向量設定方向，(0, 0) 時不變。
    pub fn set_direction_xy(&mut self, posx: i32, posy: i32) {
        if let Some(d) = compute_direction(posx, posy) {
            self.dir = d;
        }
    }

    pub fn set_direction_toward_object(&mut self, object: &MapObjectBase) {
        let object_pos = WorldPoint::from_tile_point(&object.pos);
        self.set_direction_toward_position(&object_pos);
    }

    pub fn set_direction_toward_position(&mut self, pos: &WorldPoint) {
        let this_pos = WorldPoint::from_tile_point(&self.pos);
        self.set_direction_xy(pos.x - this_pos.x, pos.y - this_pos.y);
    }

    pub fn direction(&self) -> i32 {
        self.dir
    }

    /// 把方向換成 `num_directions` 個離散方向之一（0 為南）。
    pub fn get_discrete_direction(&self, num_directions: i32) -> u8 {
        debug_assert!(num_directions > 0);
        let mut direction_index: u8 = 0;
        let sector_size = 256 / num_directions;
        let half_sector = sector_size / 2;
        loop {
            let sector_center = direction_index as i32 * sector_size;
            if direction_index == 0 {
                if (256 - half_sector) <= self.dir || (sector_center + half_sector) > self.dir {
                    break;
                }
            } else if (sector_center - half_sector) <= self.dir && (sector_center + half_sector) > self.dir {
                break;
            }
            direction_index = direction_index.wrapping_add(1);
            if (direction_index as i32) >= num_directions {
                break;
            }
        }
        debug_assert!((direction_index as i32) < num_directions);
        direction_index
    }

    /// 對應 `isBlocker`：線段 `start`–`end`（方向增量 `inc_xyz`）是否穿過本物件的範圍。
    /// 穿過時把 `start`、`end` 改成線段在物件內的那一段並回傳 `true`。
    ///
    /// C++ 原樣：z 軸的除數判斷誤用 `inc_xyz[0]`（見下方註記），照搬。
    pub fn is_blocker(&self, start: &mut WorldPoint, end: &mut WorldPoint, inc_xyz: &[f64; 3]) -> bool {
        // 演算法：先檢查物件是否在範圍內，再找出在物件內的路徑長度，
        // 用最短的那段計算新的起點與終點，再用它們算出交集。
        let mut range_x_h = self.pos.tx * 256 + self.pos.ox;
        let mut range_x_l = range_x_h - self.size_x;
        range_x_h += self.size_x;
        range_x_h -= 1;

        let mut low_num = start.x;
        let mut high_num = end.x;
        let mut flipped_x = false;
        if start.x > end.x {
            high_num = start.x;
            low_num = end.x;
            flipped_x = true;
        }

        if range_x_l > high_num || range_x_h < low_num {
            return false;
        }

        let mut range_y_h = self.pos.ty * 256 + self.pos.oy;
        let mut range_y_l = range_y_h - self.size_y;
        range_y_h += self.size_y;
        range_y_h -= 1;
        let mut flipped_y = false;
        if start.y > end.y {
            high_num = start.y;
            low_num = end.y;
            flipped_y = true;
        } else {
            low_num = start.y;
            high_num = end.y;
        }
        if range_y_l > high_num || range_y_h < low_num {
            return false;
        }

        let mut range_z_l = self.pos.tz * 128 + self.pos.oz;
        let mut range_z_h = range_z_l + self.size_z;
        range_z_h -= 1;
        let mut flipped_z = false;
        if start.z > end.z {
            high_num = start.z;
            low_num = end.z;
            flipped_z = true;
        } else {
            low_num = start.z;
            high_num = end.z;
        }
        if range_z_l > high_num || range_z_h < low_num {
            return false;
        }

        let mut d_l = [0.0f64; 3];
        let mut d_h = [0.0f64; 3];
        if inc_xyz[0] != 0.0 {
            d_l[0] = (range_x_l - start.x) as f64 / inc_xyz[0];
            d_h[0] = (range_x_h - start.x) as f64 / inc_xyz[0];
        }
        if inc_xyz[1] != 0.0 {
            d_l[1] = (range_y_l - start.y) as f64 / inc_xyz[1];
            d_h[1] = (range_y_h - start.y) as f64 / inc_xyz[1];
        }
        // C++ 原樣：這裡檢查的是 inc_xyz[0] 而不是 inc_xyz[2]
        if inc_xyz[0] != 0.0 {
            d_l[2] = (range_z_l - start.z) as f64 / inc_xyz[2];
            d_h[2] = (range_z_h - start.z) as f64 / inc_xyz[2];
        }
        let d_s: [f64; 3] = std::array::from_fn(|k| if d_l[k] > d_h[k] { d_h[k] } else { d_l[k] });

        let mut indx: usize = 0;
        if d_s[0] != 0.0 {
            if d_s[1] != 0.0 {
                if d_s[0] > d_s[1] {
                    if d_s[2] != 0.0 && d_s[0] < d_s[2] {
                        indx = 2;
                    }
                } else {
                    indx = 1;
                    if d_s[2] != 0.0 && d_s[1] < d_s[2] {
                        indx = 2;
                    }
                }
            }
        } else if d_s[1] != 0.0 {
            indx = 1;
            if d_s[2] != 0.0 && d_s[1] < d_s[2] {
                indx = 2;
            }
        } else {
            indx = 2;
        }

        let clip = |inc: f64, origin: i32| -> (i32, i32) {
            let g_l = f64_to_i32(d_l[indx] * inc + origin as f64);
            let g_h = f64_to_i32(d_h[indx] * inc + origin as f64);
            if g_h < g_l { (g_h, g_l) } else { (g_l, g_h) }
        };

        let (lo, hi) = clip(inc_xyz[0], start.x);
        if lo > range_x_h || hi < range_x_l {
            return false;
        }
        if range_x_l < lo {
            range_x_l = lo;
        }
        if range_x_h > hi {
            range_x_h = hi;
        }

        let (lo, hi) = clip(inc_xyz[1], start.y);
        if lo > range_y_h || hi < range_y_l {
            return false;
        }
        if range_y_l < lo {
            range_y_l = lo;
        }
        if range_y_h > hi {
            range_y_h = hi;
        }

        let (lo, hi) = clip(inc_xyz[2], start.z);
        if lo > range_z_h || hi < range_z_l {
            return false;
        }
        if range_z_l < lo {
            range_z_l = lo;
        }
        if range_z_h > hi {
            range_z_h = hi;
        }

        if flipped_x {
            start.x = range_x_h;
            end.x = range_x_l;
        } else {
            start.x = range_x_l;
            end.x = range_x_h;
        }
        if flipped_y {
            start.y = range_y_h;
            end.y = range_y_l;
        } else {
            start.y = range_y_l;
            end.y = range_y_h;
        }
        if flipped_z {
            start.z = range_z_h;
            end.z = range_z_l;
        } else {
            start.z = range_z_l;
            end.z = range_z_h;
        }
        true
    }

    /// 把 tile 內的偏移換算成螢幕偏移，加到 `screen_pos`。
    pub fn add_offs(&self, screen_pos: &Point2D) -> Point2D {
        let p = &self.pos;
        let x = ((p.ox - p.oy) * (TILE_WIDTH / 2)) / 256 + screen_pos.x;
        let mut y = ((p.ox + p.oy) * (TILE_HEIGHT / 3)) / 256 + screen_pos.y;
        y -= (p.oz * (TILE_HEIGHT / 3)) / 128;
        Point2D { x, y }
    }

    /// 對應 `playAnimation(id, startFrame = 0, newMaxPlayTime = 0)`。
    pub fn play_animation(
        &mut self,
        anim_mgr: &AnimationManager,
        map_object_animation_id: u16,
        start_frame: u8,
        new_max_play_time: u32,
    ) -> bool {
        self.anim.play(anim_mgr, map_object_animation_id, start_frame, new_max_play_time)
    }

    /// 對應 `playAnimation(id)`：從第一個影格開始，使用動畫預設的播放時間。
    pub fn play(&mut self, anim_mgr: &AnimationManager, map_object_animation_id: u16) -> bool {
        self.anim.play(anim_mgr, map_object_animation_id, 0, 0)
    }

    pub fn reset_animation(&mut self) {
        self.anim.reset_animation();
    }

    pub fn animation_player(&self) -> &AnimationPlayer {
        &self.anim
    }

    pub fn set_drawable(&mut self, drawable: bool) {
        self.drawable = drawable;
    }

    pub fn is_drawable(&self) -> bool {
        self.drawable
    }
}

/// 對應 `setDirection(posx, posy, int *dir)` 中算出新方向的部分。向量為 (0, 0) 時回傳 `None`。
pub fn compute_direction(mut posx: i32, mut posy: i32) -> Option<i32> {
    use fs_utils::common::PI;
    let new_direction;
    if posx == 0 {
        if posy < 0 {
            new_direction = 128;
        } else if posy > 0 {
            new_direction = 0;
        } else {
            return None;
        }
    } else if posy == 0 {
        if posx > 0 {
            new_direction = 64;
        } else {
            new_direction = 192;
        }
    } else if posx < 0 {
        if posy > 0 {
            posx = -posx;
            new_direction = f64_to_i32((128.0 * (posy as f64 / posx as f64).atan()) / PI + 192.0);
        } else {
            let swapx = -posx;
            posx = -posy;
            posy = swapx;
            new_direction = f64_to_i32((128.0 * (posy as f64 / posx as f64).atan()) / PI + 128.0);
        }
    } else if posx > 0 && posy < 0 {
        posy = -posy;
        new_direction = f64_to_i32((128.0 * (posy as f64 / posx as f64).atan()) / PI + 64.0);
    } else {
        // posx > 0 && posy > 0
        std::mem::swap(&mut posx, &mut posy);
        new_direction = f64_to_i32((128.0 * (posy as f64 / posx as f64).atan()) / PI);
    }
    Some(new_direction)
}

fn sq_sum(cx: i32, cy: i32, cz: i32) -> i32 {
    cx.wrapping_mul(cx).wrapping_add(cy.wrapping_mul(cy)).wrapping_add(cz.wrapping_mul(cz))
}

/// 對應 C++ `ShootableMapObject` 的生命值。C++ 建構時兩者都是 0。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShootableData {
    pub(crate) health: i32,
    pub(crate) start_health: i32,
}

impl ShootableData {
    pub fn health(&self) -> i32 {
        self.health
    }

    /// 設定生命值，限制在 -1 到 255。
    pub fn set_health(&mut self, n: i32) {
        self.health = n.clamp(-1, 255);
    }

    pub fn start_health(&self) -> i32 {
        self.start_health
    }

    /// 設定初始生命值，限制在 -1 到 255；`set_health` 為真時同時把目前生命值設成它。
    pub fn set_start_health(&mut self, n: i32, set_health: bool) {
        self.start_health = n.clamp(-1, 255);
        if set_health {
            self.health = self.start_health;
        }
    }

    /// 增加生命值，不超過初始值。回傳是否已回滿。
    pub fn increase_health(&mut self, amount: i32) -> bool {
        self.health = self.health.wrapping_add(amount);
        if self.health > self.start_health {
            self.health = self.start_health;
        }
        self.health == self.start_health
    }

    /// 減少生命值，最低為 0。
    pub fn decrease_health(&mut self, amount: i32) {
        self.health = self.health.wrapping_sub(amount);
        if self.health <= 0 {
            self.health = 0;
        }
    }

    pub fn reset_health(&mut self) {
        self.health = self.start_health;
    }

    pub fn is_alive(&self) -> bool {
        self.health > 0
    }

    pub fn is_dead(&self) -> bool {
        self.health <= 0
    }
}

/// 對應 C++ `ShootableMovableMapObject` 的移動資料。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MovableData {
    pub(crate) speed: i32,
    pub(crate) max_speed: i32,
    pub(crate) dist_to_pos: i32,
    /// 目的地路徑（C++ `std::list<TilePoint> dest_path_`）。
    pub(crate) dest_path: VecDeque<TilePoint>,
    /// C++ 的公開成員 `hold_on_`。
    pub hold_on: FreeWay,
}

impl MovableData {
    /// 對應建構子 `ShootableMovableMapObject(id, pMap, nature, maxSpeed)`：速度 0。
    pub fn new(max_speed: i32) -> MovableData {
        MovableData { speed: 0, max_speed, dist_to_pos: 0, dest_path: VecDeque::new(), hold_on: FreeWay::default() }
    }

    pub fn speed(&self) -> i32 {
        self.speed
    }

    /// 對應 `setSpeedToMax()` 的寫入部分：`speed_ = applySpeedModifier(maxSpeed_)`。
    /// 修正量依物件型別而定（行人另有算法），由呼叫端算好傳入。
    pub fn set_speed(&mut self, speed: i32) {
        self.speed = speed;
    }

    pub fn max_speed(&self) -> i32 {
        self.max_speed
    }

    pub fn stop(&mut self) {
        self.speed = 0;
    }

    /// 清除目的地並停止。
    pub fn clear_destination(&mut self) {
        self.dest_path.clear();
        self.speed = 0;
    }

    pub fn is_moving(&self) -> bool {
        self.speed != 0
    }

    pub fn has_destination(&self) -> bool {
        !self.dest_path.is_empty()
    }

    pub fn dest_path(&self) -> &VecDeque<TilePoint> {
        &self.dest_path
    }

    pub fn dist_to_pos(&self) -> i32 {
        self.dist_to_pos
    }
}

/// 有 [`MapObjectBase`] 的物件。
pub trait MapObject {
    fn base(&self) -> &MapObjectBase;
    fn base_mut(&mut self) -> &mut MapObjectBase;
}

/// 可被射擊的物件（C++ `ShootableMapObject`）。
pub trait ShootableMapObject: MapObject {
    fn shootable(&self) -> &ShootableData;
    fn shootable_mut(&mut self) -> &mut ShootableData;
}

/// 可被射擊又會移動的物件（C++ `ShootableMovableMapObject`）。
pub trait MovableMapObject: ShootableMapObject {
    fn movable(&self) -> &MovableData;
    fn movable_mut(&mut self) -> &mut MovableData;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_wrap_into_tiles() {
        let mut b = MapObjectBase::new(1, ObjectNature::Ped);
        b.set_position(10, 10, 2, 0, 0, 0);
        b.set_off_x(-1);
        b.set_off_y(513);
        b.set_off_z(130);
        assert_eq!(*b.position(), TilePoint::with_offset(9, 12, 3, 255, 1, 2));
        assert!(b.add_offset_to_position(1, 0));
        assert_eq!((b.tile_x(), b.off_x()), (10, 0));
        assert!(!b.add_offset_to_position(3, 3));
    }

    #[test]
    fn direction_from_vector() {
        assert_eq!(compute_direction(0, 0), None);
        assert_eq!(compute_direction(0, 5), Some(0));
        assert_eq!(compute_direction(0, -5), Some(128));
        assert_eq!(compute_direction(5, 0), Some(64));
        assert_eq!(compute_direction(-5, 0), Some(192));
        // 對角線：各象限 + 32
        assert_eq!(compute_direction(5, 5), Some(32));
        assert_eq!(compute_direction(5, -5), Some(96));
        assert_eq!(compute_direction(-5, -5), Some(160));
        assert_eq!(compute_direction(-5, 5), Some(224));
    }

    #[test]
    fn discrete_direction_sectors() {
        let mut b = MapObjectBase::new(1, ObjectNature::Ped);
        for (dir, expected8, expected4) in
            [(0, 0, 0), (15, 0, 0), (16, 1, 0), (250, 0, 0), (64, 2, 1), (128, 4, 2), (200, 6, 3)]
        {
            b.set_direction(dir);
            assert_eq!(b.get_discrete_direction(8), expected8, "dir {dir}");
            assert_eq!(b.get_discrete_direction(4), expected4, "dir {dir}");
        }
    }

    #[test]
    fn health_is_clamped() {
        let mut s = ShootableData::default();
        s.set_start_health(300, true);
        assert_eq!((s.health(), s.start_health()), (255, 255));
        s.decrease_health(400);
        assert_eq!(s.health(), 0);
        s.set_health(-7);
        assert_eq!(s.health(), -1);
        assert!(!s.increase_health(3));
        assert_eq!(s.health(), 2);
    }

    #[test]
    fn blocker_clips_segment() {
        let mut b = MapObjectBase::new(1, ObjectNature::Static);
        b.set_position(1, 1, 0, 128, 128, 0);
        b.set_size(32, 32, 64);
        let mut s = WorldPoint { x: 0, y: 384, z: 10 };
        let mut e = WorldPoint { x: 511, y: 384, z: 10 };
        assert!(b.is_blocker(&mut s, &mut e, &[1.0, 0.0, 0.0]));
        assert_eq!((s.x, e.x), (352, 415));
        let mut s = WorldPoint { x: 0, y: 0, z: 10 };
        let mut e = WorldPoint { x: 100, y: 0, z: 10 };
        assert!(!b.is_blocker(&mut s, &mut e, &[1.0, 0.0, 0.0]));
    }
}
