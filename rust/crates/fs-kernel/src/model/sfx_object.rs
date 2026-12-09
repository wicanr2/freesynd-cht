// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/sfxobject.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/sfxobject.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 特效物件（命中火花、煙、爆炸、選取箭頭、幹員標記）。
//!
//! 與 C++ 的差異：
//!
//! - id 計數器 `SFXObject::sfxIdCnt` 改由 [`IdCounters::next_sfx_id`] 提供。
//! - `sfxt_Unknown` 在 C++ 不設定 `animationId_`（未初始化）；Rust 版取 0。動畫清單是空的，播放任何編號的結果都一樣。
//! - `doUpdateState` 讀的 `pMap_->maxZ()` 改由呼叫端傳入。

use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::animation_player::AnimationMode;
use fs_engine::gfx::canvas::Canvas;

use super::id_counters::IdCounters;
use super::ids::ObjectNature;
use super::map_object::{MapObject, MapObjectBase};

/// 對應 C++ `SFXObject::SfxType`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum SfxType {
    #[default]
    Unknown = 0,
    BulletHit = 1,
    FlamerFire = 2,
    Smoke = 3,
    FireLongSmoke = 4,
    ExplosionFire = 5,
    ExplosionBall = 6,
    LargeFire = 7,
    SelArrow = 8,
    AgentFirst = 9,
    AgentSecond = 10,
    AgentThird = 11,
    AgentFourth = 12,
}

/// 對應 C++ `SFXObject`。
#[derive(Debug, Clone, PartialEq)]
pub struct SfxObject {
    pub(crate) base: MapObjectBase,
    sfx_type: SfxType,
    animation_id: u16,
    sfx_life_over: bool,
    elapsed_left: u32,
}

impl MapObject for SfxObject {
    fn base(&self) -> &MapObjectBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MapObjectBase {
        &mut self.base
    }
}

impl SfxObject {
    /// 對應 `SFXObject(pMap, type, drawable = true, addShow = 0)`。
    pub fn new(sfx_type: SfxType, drawable: bool, add_show: u32, counters: &mut IdCounters) -> SfxObject {
        let mut base = MapObjectBase::new(counters.next_sfx_id(), ObjectNature::Undefined);
        base.set_drawable(drawable);
        let mut sfx_life_over = false;
        let a = &mut base.anim;
        use AnimationMode::{Loop, Single};
        let animation_id = match sfx_type {
            SfxType::Unknown => {
                log::error!(target: "SFXObject", "Sfx object of type Unknown created");
                sfx_life_over = true;
                0
            }
            SfxType::BulletHit => a.add_animation_with(382, Single, 8, 0),
            SfxType::FlamerFire => a.add_animation_with(383, Loop, 12, 0),
            SfxType::Smoke => a.add_animation_with(244, Single, 8, 0),
            SfxType::FireLongSmoke => a.add_animation_with(389, Single, 8, 0),
            SfxType::ExplosionFire => a.add_animation_with(390, Single, 6, 0),
            SfxType::ExplosionBall => a.add_animation_with(391, Single, 6, 0),
            SfxType::LargeFire => a.add_animation_with(243, Loop, 8, 3000u32.wrapping_add(add_show)),
            SfxType::SelArrow => a.add_animation_with(601, Single, 6, 0),
            SfxType::AgentFirst => a.add_animation_with(1951, Loop, 4, 0),
            SfxType::AgentSecond => a.add_animation_with(1952, Loop, 4, 0),
            SfxType::AgentThird => a.add_animation_with(1953, Loop, 4, 0),
            SfxType::AgentFourth => a.add_animation_with(1954, Loop, 4, 0),
        };
        SfxObject { base, sfx_type, animation_id, sfx_life_over, elapsed_left: 0 }
    }

    pub fn sfx_type(&self) -> SfxType {
        self.sfx_type
    }

    pub fn sfx_life_over(&self) -> bool {
        self.sfx_life_over
    }

    pub fn force_end_of_life(&mut self) {
        self.sfx_life_over = true;
    }

    pub fn draw(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D) {
        self.base.anim.draw(canvas, anim_mgr, &self.base.add_offs(screen_pos), 0);
    }

    pub fn play_main_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.anim.play(anim_mgr, self.animation_id, 0, 0);
    }

    /// 爆炸火球往上移 512。
    pub fn correct_z(&mut self, map_max_z: i32) {
        if self.sfx_type == SfxType::ExplosionBall {
            let mut z = self.base.pos.tz * 128 + self.base.pos.oz;
            z += 512;
            if z > (map_max_z - 1) * 128 {
                z = (map_max_z - 1) * 128;
            }
            self.base.pos.tz = z / 128;
            self.base.pos.oz = z % 128;
        }
    }

    /// 對應 `MapObject::animate`：`doUpdateState` 後更新動畫，播完時 `handleAnimationEnded`。
    /// `map_max_z` 是 `pMap_->maxZ()`。
    pub fn animate(&mut self, elapsed: u32, map_max_z: i32) {
        self.do_update_state(elapsed, map_max_z);
        if self.base.anim.handle_tick(elapsed) {
            self.handle_animation_ended();
        }
    }

    fn do_update_state(&mut self, elapsed: u32, map_max_z: i32) {
        if self.sfx_type == SfxType::ExplosionBall {
            let mut z = self.base.pos.tz * 128 + self.base.pos.oz;
            // C++：int 加 uint32_t，以無號運算後轉回 int
            z = (z as u32).wrapping_add(elapsed.wrapping_add(self.elapsed_left) >> 2) as i32;
            self.elapsed_left = elapsed & 3;
            if z > (map_max_z - 1) * 128 {
                z = (map_max_z - 1) * 128;
            }
            self.base.pos.tz = z / 128;
            self.base.pos.oz = z % 128;
        }
    }

    fn handle_animation_ended(&mut self) {
        self.sfx_life_over = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_come_from_counter_and_ball_rises() {
        let mut c = IdCounters::default();
        let a = SfxObject::new(SfxType::SelArrow, false, 0, &mut c);
        let mut b = SfxObject::new(SfxType::ExplosionBall, true, 0, &mut c);
        let u = SfxObject::new(SfxType::Unknown, true, 0, &mut c);
        assert_eq!((a.base.id(), b.base.id(), u.base.id()), (0, 1, 2));
        assert!(!a.base.is_drawable());
        assert!(u.sfx_life_over());
        b.base.set_position(1, 1, 1, 0, 0, 100);
        b.correct_z(4);
        assert_eq!((b.base.tile_z(), b.base.off_z()), (3, 0));
        b.base.set_position(1, 1, 0, 0, 0, 0);
        b.do_update_state(10, 4);
        assert_eq!((b.base.off_z(), b.elapsed_left), (2, 2));
    }
}
