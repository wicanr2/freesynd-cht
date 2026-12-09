// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/static.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/static.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 靜態物件：門、大門、樹、窗、號誌、霓虹招牌、動態窗與其他裝飾。模組名稱用 `statics`，因為 `static` 是關鍵字。
//!
//! C++ 的子類別（`Door`、`LargeDoor`、`Tree`、`WindowObj`、`EtcObj`、`NeonSign`、`Semaphore`、`AnimWindow`）
//! 合併成 [`Static`]，子類別特有的資料放在 [`StaticKind`]。需要讀寫其他物件的方法
//! （門的 `doUpdateState`、號誌的 `handleHit`）寫在本檔的 `impl Mission`。
//!
//! 與 C++ 的差異：
//!
//! - `AnimWindow` 的 `rand()` 改用 `Mission::rng`（`GameRng::rand`），呼叫次數與順序照 C++。
//! - 門的 `doUpdateState` 以 `char *i, *j` 指向 `inc_rel`／`rel_inc` 的寫法改成依方向換算座標的函式；
//!   方向不是 `kStaticOrientation1`／`2` 時 C++ 會解參考空指標，Rust 版記錄錯誤並略過。

use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::animation_player::AnimationMode;
use fs_engine::gfx::canvas::Canvas;
use fs_utils::common::read_le_uint16;
use fs_utils::misc::rng::GameRng;
use fs_utils::misc::timer::Timer;

use super::damage::{DamageToInflict, DamageType};
use super::ids::{ObjRef, ObjectNature, StaticId};
use super::level_data::Statics;
use super::map_object::{MapObject, MapObjectBase, ShootableData, ShootableMapObject};
use super::mission::{Mission, SimEnv};

pub const STATIC_ORIENTATION1: i32 = 0;
pub const STATIC_ORIENTATION2: i32 = 2;
const SEMAPHORE_MAX_COLOR_ANIM: u16 = 4;
const SEMAPHORE_DAMAGED_OFFSET: u16 = 4;

/// 對應 C++ `Static::StaticType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum StaticType {
    #[default]
    None = 0,
    Advertisement,
    Semaphore,
    Door,
    LargeDoor,
    Tree,
    Window,
    AnimatedWindow,
    NeonSign,
}

/// 對應 C++ `Static::StateDoors`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum StateDoors {
    #[default]
    Closed = 0,
    Closing,
    Open,
    Opening,
}

/// 對應 C++ `WindowObj::StateWindows`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StateWindows {
    Closed = 0,
    Open,
    Damaged,
}

/// 各子類別的資料。
#[derive(Debug, Clone, PartialEq)]
pub enum StaticKind {
    Door {
        closed_anim: u16,
        closing_anim: u16,
        opened_anim: u16,
        opening_anim: u16,
        state: StateDoors,
    },
    LargeDoor {
        closed_anim: u16,
        closing_anim: u16,
        opening_anim: u16,
        state: StateDoors,
    },
    Tree {
        idle_anim: u16,
        burning_anim: u16,
        burnt_anim: u16,
    },
    Window {
        breaking_anim: u16,
        damaged_anim: u16,
    },
    EtcObj {
        idle_anim: u16,
    },
    NeonSign,
    Semaphore {
        elapsed_left_smaller: i32,
        elapsed_left_bigger: i32,
        up_down: i32,
        color_timer: Timer,
        anim_offset: u16,
    },
    AnimWindow {
        anim_light_off: u16,
        anim_light_switching: u16,
        anim_light_on: u16,
        anim_ped_appears: u16,
        anim_show_ped: u16,
        anim_ped_disappears: u16,
    },
}

/// 對應 C++ `Static` 與其子類別。
#[derive(Debug, Clone, PartialEq)]
pub struct Static {
    pub(crate) base: MapObjectBase,
    pub(crate) shootable: ShootableData,
    stype: StaticType,
    orientation: i32,
    excluded_from_blockers: bool,
    pub(crate) kind: StaticKind,
}

impl MapObject for Static {
    fn base(&self) -> &MapObjectBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MapObjectBase {
        &mut self.base
    }
}

impl ShootableMapObject for Static {
    fn shootable(&self) -> &ShootableData {
        &self.shootable
    }

    fn shootable_mut(&mut self) -> &mut ShootableData {
        &mut self.shootable
    }
}

/// `AnimWindow::play*Animation` 需要的環境。
struct Play<'a> {
    anim_mgr: &'a AnimationManager,
}

impl Static {
    /// 對應 C++ `Static(id, pMap, type)`。
    fn with_kind(id: u16, stype: StaticType, kind: StaticKind) -> Static {
        Static {
            base: MapObjectBase::new(id, ObjectNature::Static),
            shootable: ShootableData::default(),
            stype,
            orientation: STATIC_ORIENTATION1,
            excluded_from_blockers: false,
            kind,
        }
    }

    /// 對應 `Door(id, pMap, baseAnim, initialState)`。
    fn new_door(id: u16, anim_mgr: &AnimationManager, base_anim: u16, initial_state: StateDoors) -> Static {
        let mut s = Static::with_kind(id, StaticType::Door, StaticKind::NeonSign);
        let a = &mut s.base.anim;
        let closed_anim = a.add_animation_with(base_anim, AnimationMode::Single, 8, 0);
        let opening_anim = a.add_animation_with(base_anim.wrapping_add(2), AnimationMode::Single, 8, 0);
        let opened_anim = a.add_animation_with(base_anim.wrapping_add(4), AnimationMode::Single, 8, 0);
        let closing_anim = a.add_animation_with(base_anim.wrapping_add(6), AnimationMode::Single, 8, 0);
        if initial_state == StateDoors::Closed {
            s.base.play(anim_mgr, closed_anim);
        } else if initial_state == StateDoors::Opening {
            s.base.play(anim_mgr, opening_anim);
        }
        s.kind = StaticKind::Door { closed_anim, closing_anim, opened_anim, opening_anim, state: initial_state };
        s
    }

    /// 對應 `LargeDoor(id, pMap, baseAnim)`。
    fn new_large_door(id: u16, anim_mgr: &AnimationManager, base_anim: u16) -> Static {
        let mut s = Static::with_kind(id, StaticType::LargeDoor, StaticKind::NeonSign);
        let a = &mut s.base.anim;
        let closed_anim = a.add_animation_with(base_anim, AnimationMode::Single, 8, 0);
        let closing_anim = a.add_animation_with(base_anim.wrapping_add(2), AnimationMode::Single, 8, 0);
        let opening_anim = a.add_animation_with(base_anim.wrapping_add(4), AnimationMode::Single, 8, 0);
        s.base.play(anim_mgr, closed_anim);
        s.kind = StaticKind::LargeDoor { closed_anim, closing_anim, opening_anim, state: StateDoors::Closed };
        s
    }

    /// 對應 `Tree(id, pMap, baseAnim)`。
    fn new_tree(id: u16, anim_mgr: &AnimationManager, base_anim: u16) -> Static {
        let mut s = Static::with_kind(id, StaticType::Tree, StaticKind::NeonSign);
        let a = &mut s.base.anim;
        let idle_anim = a.add_animation_with(base_anim, AnimationMode::Single, 8, 0);
        let burning_anim = a.add_animation_with(base_anim.wrapping_add(1), AnimationMode::Single, 8, 0);
        let burnt_anim = a.add_animation_with(base_anim.wrapping_add(2), AnimationMode::Single, 2, 10000);
        s.base.play(anim_mgr, idle_anim);
        s.kind = StaticKind::Tree { idle_anim, burning_anim, burnt_anim };
        s
    }

    /// 對應 `WindowObj(id, pMap, state, anim)`。
    fn new_window(id: u16, anim_mgr: &AnimationManager, state: StateWindows, anim: u16) -> Static {
        let mut s = Static::with_kind(id, StaticType::Window, StaticKind::NeonSign);
        if state == StateWindows::Open {
            let a = s.base.anim.add_animation_with(anim.wrapping_add(2), AnimationMode::Single, 8, 0);
            s.base.play(anim_mgr, a);
        } else if state == StateWindows::Closed {
            let a = s.base.anim.add_animation_with(anim, AnimationMode::Single, 8, 0);
            s.base.play(anim_mgr, a);
        }
        let breaking_anim = s.base.anim.add_animation_with(anim.wrapping_add(4), AnimationMode::Single, 6, 0);
        let damaged_anim = s.base.anim.add_animation_with(anim.wrapping_add(6), AnimationMode::Single, 8, 0);
        if state == StateWindows::Damaged {
            s.base.play(anim_mgr, damaged_anim);
        }
        s.kind = StaticKind::Window { breaking_anim, damaged_anim };
        s
    }

    /// 對應 `EtcObj(id, pMap, baseAnim, type = smt_None)`。
    fn new_etc_obj(id: u16, anim_mgr: &AnimationManager, base_anim: u16, stype: StaticType) -> Static {
        let mut s = Static::with_kind(id, stype, StaticKind::NeonSign);
        let mode = if stype == StaticType::Advertisement { AnimationMode::Loop } else { AnimationMode::Single };
        let idle_anim = s.base.anim.add_animation_with(base_anim, mode, 8, 0);
        s.base.play(anim_mgr, idle_anim);
        s.kind = StaticKind::EtcObj { idle_anim };
        s
    }

    /// 對應 `NeonSign(id, pMap, anim, currentFrame)`。
    fn new_neon_sign(id: u16, anim_mgr: &AnimationManager, anim: u16, current_frame: u16) -> Static {
        let mut s = Static::with_kind(id, StaticType::NeonSign, StaticKind::NeonSign);
        let animation = s.base.anim.add_animation_with(anim, AnimationMode::Loop, 8, 0);
        // C++ 把 int 傳給 uint8_t 參數，截斷
        let start = anim_mgr.get_frame_from_frame_indx(current_frame) as u8;
        s.base.anim.play(anim_mgr, animation, start, 0);
        s.excluded_from_blockers = true;
        s.base.set_size(32, 1, 48);
        s
    }

    /// 對應 `Semaphore(id, pMap, animationOffset)`。
    fn new_semaphore(id: u16, anim_mgr: &AnimationManager, animation_offset: u16) -> Static {
        let mut s = Static::with_kind(
            id,
            StaticType::Semaphore,
            StaticKind::Semaphore {
                elapsed_left_smaller: 0,
                elapsed_left_bigger: 0,
                up_down: 1,
                color_timer: Timer::new(700),
                anim_offset: animation_offset,
            },
        );
        let a = s.base.anim.add_animation_with(1040, AnimationMode::Single, 8, 0);
        s.base.play(anim_mgr, a);
        s
    }

    /// 對應 `AnimWindow(id, pMap, anim)`。
    fn new_anim_window(id: u16, anim: u16) -> Static {
        let mut s = Static::with_kind(id, StaticType::AnimatedWindow, StaticKind::NeonSign);
        s.excluded_from_blockers = true;
        let a = &mut s.base.anim;
        let anim_light_off = a.add_animation_with(anim, AnimationMode::Single, 8, 0);
        let anim_light_switching = a.add_animation_with(anim.wrapping_add(2), AnimationMode::Single, 8, 0);
        let anim_ped_appears = a.add_animation_with(anim.wrapping_add(4), AnimationMode::Single, 8, 0);
        let anim_show_ped = a.add_animation_with(anim.wrapping_add(6), AnimationMode::Single, 8, 0);
        let anim_ped_disappears = a.add_animation_with(anim.wrapping_add(8), AnimationMode::Single, 8, 0);
        let anim_light_on = a.add_animation_with(anim, AnimationMode::Single, 8, 0);
        s.kind = StaticKind::AnimWindow {
            anim_light_off,
            anim_light_switching,
            anim_light_on,
            anim_ped_appears,
            anim_show_ped,
            anim_ped_disappears,
        };
        s
    }

    /// 對應 `Static::loadInstance`：由任務資料建立靜態物件。不建立的子類型（0x0B、0x11、0x1C 與未知值）回傳 `None`。
    pub fn load_instance(gamdata: &Statics, id: u16, anim_mgr: &AnimationManager, rng: &mut GameRng) -> Option<Static> {
        let mut curanim = read_le_uint16(&gamdata.index_current_anim);
        let mut baseanim = read_le_uint16(&gamdata.index_base_anim);
        let curframe = read_le_uint16(&gamdata.index_current_frame);
        let ori = gamdata.orientation;
        let door_ori1 = ori == 0x00 || ori == 0x80 || ori == 0x7E || ori == 0xFE;
        let win_ori1 = ori == 0x00 || ori == 0x80;
        let mut s = match gamdata.sub_type {
            0x01 => {
                // 電話亭
                let mut s = Static::new_etc_obj(id, anim_mgr, curanim, StaticType::None);
                s.base.set_size(128, 128, 128);
                s
            }
            0x05..=0x08 => {
                // 紅綠燈
                let mut s = Static::new_semaphore(id, anim_mgr, (gamdata.sub_type - 0x05) as u16);
                s.base.set_size(48, 48, 48);
                s.shootable.set_health(1);
                s.shootable.set_start_health(1, false);
                s
            }
            0x0A => Static::new_neon_sign(id, anim_mgr, curanim, curframe),
            0x0C..=0x0F => {
                // 0x0C、0x0D 關著的門，0x0E、0x0F 打開中的門
                let initial = if gamdata.sub_type <= 0x0D { StateDoors::Closed } else { StateDoors::Opening };
                if door_ori1 {
                    let mut s = Static::new_door(id, anim_mgr, baseanim, initial);
                    s.set_orientation(STATIC_ORIENTATION1);
                    s.base.set_size(256, 1, 196);
                    s
                } else {
                    baseanim = baseanim.wrapping_add(1);
                    let mut s = Static::new_door(id, anim_mgr, baseanim, initial);
                    s.set_orientation(STATIC_ORIENTATION2);
                    s.base.set_size(1, 256, 196);
                    s
                }
            }
            0x12 | 0x13 => {
                // 0x12 開著的窗，0x13 關著的窗
                let mut s = if gamdata.sub_type == 0x12 {
                    curanim = curanim.wrapping_sub(2);
                    Static::new_window(id, anim_mgr, StateWindows::Open, curanim)
                } else {
                    Static::new_window(id, anim_mgr, StateWindows::Closed, curanim)
                };
                if win_ori1 {
                    s.set_orientation(STATIC_ORIENTATION1);
                    s.base.set_size(96, 4, 96);
                } else {
                    s.set_orientation(STATIC_ORIENTATION2);
                    s.base.set_size(4, 96, 96);
                }
                s.shootable.set_health(1);
                s.shootable.set_start_health(1, false);
                s
            }
            0x15 => {
                // 破掉的窗
                let mut s = Static::new_window(id, anim_mgr, StateWindows::Damaged, curanim.wrapping_sub(6));
                s.set_excluded_from_blockers(true);
                s.shootable.set_health(0);
                s.shootable.set_start_health(1, false);
                s
            }
            0x16 => {
                let mut s = Static::new_tree(id, anim_mgr, curanim);
                s.base.set_size(64, 64, 256);
                s.shootable.set_health(1);
                s.shootable.set_start_health(1, false);
                s
            }
            0x19 | 0x1A => {
                // 0x19 垃圾桶，0x1A 郵筒
                let mut s = Static::new_etc_obj(id, anim_mgr, curanim, StaticType::None);
                s.base.set_size(64, 64, 96);
                s
            }
            0x1F => {
                // 廣告看板
                let mut s = Static::new_etc_obj(id, anim_mgr, curanim, StaticType::Advertisement);
                s.set_excluded_from_blockers(true);
                s
            }
            0x20 => {
                let mut s = Static::new_anim_window(id, curanim);
                s.play_light_off_animation(&Play { anim_mgr }, rng);
                s
            }
            0x21 => {
                let mut s = Static::new_anim_window(id, curanim.wrapping_sub(2));
                s.play_light_switching_animation(&Play { anim_mgr }, rng);
                s
            }
            0x23 => {
                let mut s = Static::new_anim_window(id, 1959 + ((ori as u16 & 0x40) >> 6));
                s.play_show_ped_animation(&Play { anim_mgr }, rng);
                s
            }
            0x24 => {
                let base = 1959 + 8 + ((ori as u16 & 0x40) >> 6);
                let mut s = Static::new_anim_window(id, base);
                // 消失動畫是 base + 8（1975 或 1976），原版只有 1970 個動畫。C++ 以 assert 檢查，Release 建置讀到
                // 索引表之外（未定義行為）；Rust 記錄錯誤、不播放，窗戶停在未播放的狀態。第 32、34 關有這種窗戶。
                if usize::from(base + 8) < anim_mgr.get_num_anims() {
                    s.played_disappear_animation(&Play { anim_mgr });
                } else {
                    log::error!(target: "Static", "AnimWindow 0x24: animation {} is out of bound", base + 8);
                }
                s
            }
            0x25 => {
                let mut s = Static::new_anim_window(id, curanim);
                if ori == 0x40 || ori == 0x80 {
                    s.play_light_off_animation(&Play { anim_mgr }, rng);
                } else {
                    s.play_light_on_animation(&Play { anim_mgr }, rng);
                }
                s
            }
            0x26 => {
                let mut s = Static::new_large_door(id, anim_mgr, curanim);
                if win_ori1 {
                    s.set_orientation(STATIC_ORIENTATION1);
                    s.base.set_size(384, 64, 192);
                } else {
                    s.set_orientation(STATIC_ORIENTATION2);
                    s.base.set_size(64, 384, 192);
                }
                s
            }
            // 0x0B 公車站、0x11 不明、0x1C 救護車上的物件，以及未知值：不建立
            _ => {
                log::debug!(target: "Static", "unknown static object type {:02X}, {:02X}", gamdata.sub_type, ori);
                return None;
            }
        };

        let mut z = (read_le_uint16(&gamdata.mapposz) >> 7) as i32;
        let oz = (gamdata.mapposz[0] & 0x7F) as i32;
        if s.stype == StaticType::Advertisement {
            z += 1;
        }
        s.base.set_position(
            gamdata.mapposx[1] as i32,
            gamdata.mapposy[1] as i32,
            z,
            gamdata.mapposx[0] as i32,
            gamdata.mapposy[0] as i32,
            oz,
        );
        s.base.set_direction(ori as i32);
        Some(s)
    }

    pub fn static_type(&self) -> StaticType {
        self.stype
    }

    pub fn set_orientation(&mut self, an_orientation: i32) {
        self.orientation = an_orientation;
    }

    pub fn orientation(&self) -> i32 {
        self.orientation
    }

    pub fn is_excluded_from_blockers(&self) -> bool {
        self.excluded_from_blockers
    }

    pub fn set_excluded_from_blockers(&mut self, exclude: bool) {
        self.excluded_from_blockers = exclude;
    }

    pub fn kind(&self) -> &StaticKind {
        &self.kind
    }

    /// 門的狀態；不是門時為 `None`。
    pub fn door_state(&self) -> Option<StateDoors> {
        match self.kind {
            StaticKind::Door { state, .. } | StaticKind::LargeDoor { state, .. } => Some(state),
            _ => None,
        }
    }

    fn set_door_state(&mut self, new_state: StateDoors) {
        if let StaticKind::Door { state, .. } | StaticKind::LargeDoor { state, .. } = &mut self.kind {
            *state = new_state;
        }
    }

    /// 對應虛擬函式 `isPathBlocker`：只有門在沒有完全打開時擋路。
    pub fn is_path_blocker(&self) -> bool {
        match self.door_state() {
            Some(state) => state != StateDoors::Open,
            None => false,
        }
    }

    /// 對應各子類別的 `draw`。
    pub fn draw(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D) {
        let a = &self.base.anim;
        let pos = self.base.add_offs(screen_pos);
        match &self.kind {
            StaticKind::LargeDoor { state, .. } => {
                if *state != StateDoors::Open {
                    a.draw(canvas, anim_mgr, &pos, 0);
                }
            }
            StaticKind::Semaphore { anim_offset, .. } => a.draw(canvas, anim_mgr, &pos, *anim_offset),
            StaticKind::AnimWindow { anim_light_on, .. } => {
                if !a.is_current_animation(*anim_light_on) {
                    a.draw(canvas, anim_mgr, &pos, 0);
                }
            }
            _ => a.draw(canvas, anim_mgr, &pos, 0),
        }
    }

    fn anim_window_ids(&self) -> Option<[u16; 6]> {
        if let StaticKind::AnimWindow {
            anim_light_off,
            anim_light_switching,
            anim_light_on,
            anim_ped_appears,
            anim_show_ped,
            anim_ped_disappears,
        } = self.kind
        {
            Some([
                anim_light_off,
                anim_light_switching,
                anim_light_on,
                anim_ped_appears,
                anim_show_ped,
                anim_ped_disappears,
            ])
        } else {
            None
        }
    }

    fn play_light_off_animation(&mut self, p: &Play<'_>, rng: &mut GameRng) {
        if let Some(ids) = self.anim_window_ids() {
            let t = (30000 + rng.rand() % 30000) as u32;
            self.base.anim.play(p.anim_mgr, ids[0], 0, t);
        }
    }

    fn play_light_switching_animation(&mut self, p: &Play<'_>, rng: &mut GameRng) {
        if let Some(ids) = self.anim_window_ids() {
            let t = (1000 + rng.rand() % 1000) as u32;
            self.base.anim.play(p.anim_mgr, ids[1], 0, t);
        }
    }

    fn play_show_ped_animation(&mut self, p: &Play<'_>, rng: &mut GameRng) {
        if let Some(ids) = self.anim_window_ids() {
            let t = (15000 + rng.rand() % 5000) as u32;
            self.base.anim.play(p.anim_mgr, ids[4], 0, t);
        }
    }

    fn played_disappear_animation(&mut self, p: &Play<'_>) {
        if let Some(ids) = self.anim_window_ids() {
            self.base.anim.play(p.anim_mgr, ids[5], 0, 0);
        }
    }

    fn play_light_on_animation(&mut self, p: &Play<'_>, rng: &mut GameRng) {
        if let Some(ids) = self.anim_window_ids() {
            let t = (30000 + rng.rand() % 30000) as u32;
            self.base.anim.play(p.anim_mgr, ids[2], 0, t);
        }
    }

    /// 對應各子類別的 `handleAnimationEnded`。
    pub(crate) fn handle_animation_ended(&mut self, anim_mgr: &AnimationManager, rng: &mut GameRng) {
        match self.kind.clone() {
            StaticKind::Door { closed_anim, closing_anim, opened_anim, opening_anim, .. } => {
                if self.base.anim.is_current_animation(closing_anim) {
                    self.set_door_state(StateDoors::Closed);
                    self.set_excluded_from_blockers(false);
                    self.base.play(anim_mgr, closed_anim);
                } else if self.base.anim.is_current_animation(opening_anim) {
                    self.set_door_state(StateDoors::Open);
                    self.set_excluded_from_blockers(true);
                    self.base.play(anim_mgr, opened_anim);
                }
            }
            StaticKind::LargeDoor { closing_anim, opening_anim, .. } => {
                if self.base.anim.is_current_animation(closing_anim) {
                    self.set_door_state(StateDoors::Closed);
                    self.set_excluded_from_blockers(false);
                } else if self.base.anim.is_current_animation(opening_anim) {
                    self.set_door_state(StateDoors::Open);
                    self.set_excluded_from_blockers(true);
                }
            }
            StaticKind::Tree { burning_anim, burnt_anim, .. } => {
                if self.base.anim.is_current_animation(burning_anim) {
                    self.base.play(anim_mgr, burnt_anim);
                }
            }
            StaticKind::Window { breaking_anim, damaged_anim } => {
                if self.base.anim.is_current_animation(breaking_anim) {
                    self.base.play(anim_mgr, damaged_anim);
                }
            }
            StaticKind::AnimWindow {
                anim_light_off,
                anim_light_switching,
                anim_light_on,
                anim_ped_appears,
                anim_show_ped,
                anim_ped_disappears,
            } => {
                let p = Play { anim_mgr };
                let a = &self.base.anim;
                if a.is_current_animation(anim_light_off) {
                    if rng.rand() % 100 > 60 {
                        self.play_light_off_animation(&p, rng);
                    } else {
                        self.play_light_switching_animation(&p, rng);
                    }
                } else if a.is_current_animation(anim_light_switching) {
                    self.play_light_on_animation(&p, rng);
                } else if a.is_current_animation(anim_ped_appears) {
                    self.play_show_ped_animation(&p, rng);
                } else if a.is_current_animation(anim_show_ped) {
                    if rng.rand() % 100 > 50 {
                        self.play_show_ped_animation(&p, rng);
                    } else {
                        self.base.anim.play(anim_mgr, anim_ped_disappears, 0, 0);
                    }
                } else if a.is_current_animation(anim_ped_disappears) {
                    self.play_light_on_animation(&p, rng);
                } else if a.is_current_animation(anim_light_on) {
                    let rnd_v = rng.rand() % 100;
                    if rnd_v > 80 {
                        self.play_light_on_animation(&p, rng);
                    } else if rnd_v > 60 {
                        self.base.anim.play(anim_mgr, anim_ped_appears, 0, 0);
                    } else if rnd_v > 10 {
                        self.play_light_off_animation(&p, rng);
                    } else {
                        self.play_light_switching_animation(&p, rng);
                    }
                }
            }
            StaticKind::EtcObj { .. } | StaticKind::NeonSign | StaticKind::Semaphore { .. } => {}
        }
    }

    /// 號誌的 `doUpdateState`：上下浮動並輪換顏色；被打壞後掉到地面。不需要其他物件。
    fn semaphore_do_update_state(&mut self, elapsed: u32) {
        let pos = &mut self.base.pos;
        let dead = self.shootable.is_dead();
        let StaticKind::Semaphore { elapsed_left_smaller, elapsed_left_bigger, up_down, color_timer, anim_offset } =
            &mut self.kind
        else {
            return;
        };
        if dead {
            if *elapsed_left_bigger == 0 {
                return;
            }
            // C++：uint32_t 與 int 相加後右移，結果存回 int
            let mut chng = (elapsed.wrapping_add(*elapsed_left_smaller as u32) >> 1) as i32;
            *elapsed_left_smaller = (elapsed & 2) as i32;
            *elapsed_left_bigger -= chng;
            if *elapsed_left_bigger < 0 {
                chng += *elapsed_left_bigger;
                *elapsed_left_bigger = 0;
            }
            let z = pos.tz * 128 + pos.oz - chng;
            pos.tz = z / 128;
            pos.oz = z % 128;
            return;
        }

        let chng = (elapsed.wrapping_add(*elapsed_left_smaller as u32) >> 2) as i32;
        *elapsed_left_smaller = (elapsed & 4) as i32;
        if chng != 0 {
            let mut oz = pos.oz + chng * *up_down;
            if oz > 127 {
                oz = 127 - (oz & 0x7F);
                *up_down -= 2;
            } else if oz < 64 {
                oz = 64 + (64 - oz);
                *up_down += 2;
            }
            pos.oz = oz;
        }

        if color_timer.update(elapsed) {
            *anim_offset += 1;
            if *anim_offset >= SEMAPHORE_MAX_COLOR_ANIM {
                *anim_offset = 0;
            }
        }
    }
}

/// 門的 `char *i, *j` 寫法：方向 1 時 `i` 指向 `rel_inc`、`j` 指向 `inc_rel`，方向 2 時相反。
/// 回傳 `(inc_rel, rel_inc)`。
fn door_axes(orientation: i32, i: i32, j: i32) -> Option<(i32, i32)> {
    if orientation == STATIC_ORIENTATION1 {
        Some((j, i))
    } else if orientation == STATIC_ORIENTATION2 {
        Some((i, j))
    } else {
        None
    }
}

impl Mission {
    /// 對應 `Static::animate`（`MapObject::animate`）：`doUpdateState(elapsed)` 後更新動畫。
    pub(crate) fn static_animate(&mut self, sid: StaticId, elapsed: u32, env: &mut SimEnv<'_>) {
        self.static_do_update_state(sid, elapsed, env);
        let s = &mut self.statics[sid.index()];
        if s.base.anim.handle_tick(elapsed) {
            s.handle_animation_ended(env.anim_mgr, &mut self.rng);
        }
    }

    fn static_do_update_state(&mut self, sid: StaticId, elapsed: u32, env: &mut SimEnv<'_>) {
        match self.statics[sid.index()].kind {
            StaticKind::Door { .. } => self.door_do_update_state(sid, env.anim_mgr),
            StaticKind::LargeDoor { .. } => self.large_door_do_update_state(sid, env),
            StaticKind::Semaphore { .. } => self.statics[sid.index()].semaphore_do_update_state(elapsed),
            _ => {}
        }
    }

    /// 門的 `doUpdateState`：旁邊有活著的行人時開門並讓行人等待；沒有人時關門。
    fn door_do_update_state(&mut self, sid: StaticId, anim_mgr: &AnimationManager) {
        let s = &self.statics[sid.index()];
        let (x, y, z) = (s.base.tile_x(), s.base.tile_y(), s.base.tile_z());
        let orientation = s.orientation;
        let StaticKind::Door { closing_anim, opened_anim, opening_anim, state, .. } = s.kind else {
            return;
        };
        let mut found = false;
        match state {
            StateDoors::Open => {
                for iv in 0..2 {
                    let Some((inc_rel, rel_inc)) = door_axes(orientation, iv, 0) else {
                        log::error!(target: "Door", "invalid orientation {orientation}");
                        return;
                    };
                    let mut si = 0usize;
                    loop {
                        let p = self.find_object_with_nature_at_pos(
                            x + inc_rel,
                            y + rel_inc,
                            z,
                            ObjectNature::Ped,
                            &mut si,
                        );
                        let cur_state = self.statics[sid.index()].door_state();
                        match p.and_then(ObjRef::as_ped) {
                            None => {
                                if cur_state == Some(StateDoors::Open) && !found {
                                    let s = &mut self.statics[sid.index()];
                                    s.set_door_state(StateDoors::Closing);
                                    s.set_excluded_from_blockers(false);
                                    s.base.play(anim_mgr, closing_anim);
                                }
                                break;
                            }
                            Some(pid) => {
                                if self.peds[pid.index()].shootable.is_alive() {
                                    let s = &mut self.statics[sid.index()];
                                    s.set_door_state(StateDoors::Open);
                                    s.base.play(anim_mgr, opened_anim);
                                    s.set_excluded_from_blockers(true);
                                    found = true;
                                    self.peds[pid.index()].movable.hold_on.way_free = 0;
                                }
                            }
                        }
                    }
                }
            }
            StateDoors::Closed => {
                for iv in [1, 0] {
                    let Some((inc_rel, rel_inc)) = door_axes(orientation, iv, 0) else {
                        log::error!(target: "Door", "invalid orientation {orientation}");
                        return;
                    };
                    let mut si = 0usize;
                    while let Some(r) =
                        self.find_object_with_nature_at_pos(x + inc_rel, y + rel_inc, z, ObjectNature::Ped, &mut si)
                    {
                        let Some(pid) = r.as_ped() else { break };
                        if self.peds[pid.index()].shootable.is_alive() {
                            if !found {
                                let s = &mut self.statics[sid.index()];
                                s.set_door_state(StateDoors::Opening);
                                s.set_excluded_from_blockers(false);
                                found = true;
                                s.base.play(anim_mgr, opening_anim);
                            }
                            let h = &mut self.peds[pid.index()].movable.hold_on;
                            h.way_free = 1;
                            h.tilex = x;
                            h.tiley = y;
                            h.tilez = z;
                            h.xadj = 0;
                            h.yadj = 0;
                            h.path_blocker = Some(ObjRef::Static(sid));
                        }
                    }
                }
            }
            StateDoors::Closing | StateDoors::Opening => {}
        }
    }

    /// 大門的 `doUpdateState`：車輛靠近時開門；行人要有門禁卡才開，門關著時夾在中間的行人受到碰撞傷害。
    fn large_door_do_update_state(&mut self, sid: StaticId, env: &mut SimEnv<'_>) {
        let anim_mgr = env.anim_mgr;
        let s = &self.statics[sid.index()];
        let (x, y, z) = (s.base.tile_x(), s.base.tile_y(), s.base.tile_z());
        let orientation = s.orientation;
        let StaticKind::LargeDoor { closed_anim, closing_anim, opening_anim, state } = s.kind else {
            return;
        };
        let Some(_) = door_axes(orientation, 0, 0) else {
            log::error!(target: "LargeDoor", "invalid orientation {orientation}");
            return;
        };
        let axes = |i: i32, j: i32| door_axes(orientation, i, j).unwrap_or((0, 0));
        let mut found = false;
        let mut found_peds: Vec<crate::model::ids::PedId> = Vec::with_capacity(256);
        let mut found_peds_mid: Vec<crate::model::ids::PedId> = Vec::with_capacity(256);

        match state {
            StateDoors::Open => {
                for jv in [-1, 1] {
                    for iv in -2..3 {
                        let (inc_rel, rel_inc) = axes(iv, jv);
                        let mut si = 0usize;
                        let v = self.find_object_with_nature_at_pos(
                            x + inc_rel,
                            y + rel_inc,
                            z,
                            ObjectNature::Vehicle,
                            &mut si,
                        );
                        let s = &mut self.statics[sid.index()];
                        match v.and_then(ObjRef::as_vehicle) {
                            None => {
                                if !found {
                                    s.set_door_state(StateDoors::Closing);
                                    s.base.play(anim_mgr, closing_anim);
                                    s.set_excluded_from_blockers(false);
                                }
                            }
                            Some(vid) => {
                                s.set_door_state(StateDoors::Open);
                                s.base.play(anim_mgr, closed_anim);
                                s.set_excluded_from_blockers(true);
                                found = true;
                                self.vehicles[vid.index()].movable.hold_on.way_free = 0;
                            }
                        }
                    }
                }
                for jv in [-1, 1, 0] {
                    for iv in -1..=1 {
                        let (inc_rel, rel_inc) = axes(iv, jv);
                        let mut si = 0usize;
                        // C++ 原樣：行人座標是 (x + rel_inc, y + inc_rel)，與車輛相反
                        while let Some(pid) = self
                            .find_object_with_nature_at_pos(x + rel_inc, y + inc_rel, z, ObjectNature::Ped, &mut si)
                            .and_then(ObjRef::as_ped)
                        {
                            if jv == 0 {
                                found_peds_mid.push(pid);
                            } else {
                                found_peds.push(pid);
                            }
                            if !found && self.ped_has_access_card(pid) {
                                let s = &mut self.statics[sid.index()];
                                s.set_door_state(StateDoors::Open);
                                s.base.play(anim_mgr, closed_anim);
                                s.set_excluded_from_blockers(true);
                                found = true;
                            }
                        }
                    }
                }
                if self.statics[sid.index()].door_state() == Some(StateDoors::Open) {
                    for pid in found_peds.iter().chain(found_peds_mid.iter()) {
                        self.peds[pid.index()].movable.hold_on.way_free = 0;
                    }
                } else {
                    for pid in &found_peds {
                        self.set_large_door_hold_on(*pid, sid, 2, x, y, z, orientation);
                    }
                    for pid in found_peds_mid {
                        let mut d = DamageToInflict {
                            dtype: DamageType::Collision,
                            d_owner: None,
                            dvalue: 1024,
                            ddir: -1,
                            ..Default::default()
                        };
                        self.ped_handle_hit(pid, &mut d, env);
                    }
                }
            }
            StateDoors::Closed | StateDoors::Opening => {
                let sign = if orientation == STATIC_ORIENTATION1 { 1 } else { -1 };
                for (jv, iv) in [(-sign, -2), (sign, 2)] {
                    let (inc_rel, rel_inc) = axes(iv, jv);
                    let mut si = 0usize;
                    let v = self.find_object_with_nature_at_pos(
                        x + inc_rel,
                        y + rel_inc,
                        z,
                        ObjectNature::Vehicle,
                        &mut si,
                    );
                    if let Some(vid) = v.and_then(ObjRef::as_vehicle) {
                        if state == StateDoors::Closed && !found {
                            let s = &mut self.statics[sid.index()];
                            s.set_door_state(StateDoors::Opening);
                            s.base.play(anim_mgr, opening_anim);
                            s.set_excluded_from_blockers(false);
                            found = true;
                        }
                        let h = &mut self.vehicles[vid.index()].movable.hold_on;
                        h.way_free = 1;
                        h.path_blocker = Some(ObjRef::Static(sid));
                    }
                }
                for jv in [-1, 1] {
                    for iv in -1..=1 {
                        let (inc_rel, rel_inc) = axes(iv, jv);
                        let mut si = 0usize;
                        while let Some(pid) = self
                            .find_object_with_nature_at_pos(x + rel_inc, y + inc_rel, z, ObjectNature::Ped, &mut si)
                            .and_then(ObjRef::as_ped)
                        {
                            found_peds.push(pid);
                            if state == StateDoors::Closed && !found && self.ped_has_access_card(pid) {
                                let s = &mut self.statics[sid.index()];
                                s.set_door_state(StateDoors::Opening);
                                s.base.play(anim_mgr, opening_anim);
                                s.set_excluded_from_blockers(false);
                                found = true;
                            }
                        }
                    }
                }
                // 關著的門：依「此刻」的狀態決定；打開中的門：C++ 在檢查車輛前就決定了，那時狀態必為 Opening
                let set_way_free = if state == StateDoors::Opening
                    || self.statics[sid.index()].door_state() == Some(StateDoors::Opening)
                {
                    1
                } else {
                    2
                };
                for pid in &found_peds {
                    self.set_large_door_hold_on(*pid, sid, set_way_free, x, y, z, orientation);
                }
            }
            StateDoors::Closing => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn set_large_door_hold_on(
        &mut self,
        pid: crate::model::ids::PedId,
        sid: StaticId,
        way_free: i8,
        x: i32,
        y: i32,
        z: i32,
        orientation: i32,
    ) {
        let h = &mut self.peds[pid.index()].movable.hold_on;
        h.way_free = way_free;
        h.tilex = x;
        h.tiley = y;
        if orientation == STATIC_ORIENTATION1 {
            h.xadj = 1;
            h.yadj = 0;
        } else if orientation == STATIC_ORIENTATION2 {
            h.xadj = 0;
            h.yadj = 1;
        }
        h.tilez = z;
        h.path_blocker = Some(ObjRef::Static(sid));
    }

    /// 對應各靜態物件的 `handleHit`（樹、窗、號誌；其他靜態物件不受傷害）。
    pub fn static_handle_hit(&mut self, sid: StaticId, d: &DamageToInflict, anim_mgr: &AnimationManager) {
        let s = &mut self.statics[sid.index()];
        match s.kind.clone() {
            StaticKind::Tree { burning_anim, .. } => {
                if s.shootable.is_alive()
                    && matches!(d.dtype, DamageType::Laser | DamageType::Burn | DamageType::Explosion)
                {
                    s.shootable.decrease_health(d.dvalue);
                    if s.shootable.is_dead() {
                        s.base.play(anim_mgr, burning_anim);
                        s.set_excluded_from_blockers(true);
                    }
                }
            }
            StaticKind::Window { breaking_anim, .. } => {
                if s.shootable.is_alive() && matches!(d.dtype, DamageType::Bullet | DamageType::Explosion) {
                    s.shootable.decrease_health(d.dvalue);
                    if s.shootable.is_dead() {
                        s.set_excluded_from_blockers(true);
                        s.base.play(anim_mgr, breaking_anim);
                    }
                }
            }
            StaticKind::Semaphore { .. }
                if s.shootable.is_alive() && matches!(d.dtype, DamageType::Laser | DamageType::Explosion) =>
            {
                s.shootable.decrease_health(d.dvalue);
                if s.shootable.is_dead() {
                    let pos = s.base.pos;
                    let mut z = pos.tz;
                    let mut indx = pos.tx + pos.ty * self.mmax_x + pos.tz * self.mmax_m_xy;
                    let mut bigger = 0;
                    while z != 0 {
                        z -= 1;
                        indx -= self.mmax_m_xy;
                        let twd = self.mtsurfaces.get(indx as usize).copied().unwrap_or(0);
                        if twd == 0x0F {
                            bigger = (pos.tz - z) * 128 + pos.oz;
                            break;
                        }
                    }
                    let s = &mut self.statics[sid.index()];
                    if let StaticKind::Semaphore { anim_offset, elapsed_left_bigger, .. } = &mut s.kind {
                        *anim_offset = SEMAPHORE_DAMAGED_OFFSET;
                        *elapsed_left_bigger = bigger;
                    }
                    s.set_excluded_from_blockers(true);
                }
            }
            _ => {}
        }
    }
}
