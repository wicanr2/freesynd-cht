// SPDX-License-Identifier: GPL-3.0-or-later
//! 戰場手勢（設計文件 6.1、6.2、9.6、9.8 節）。
//!
//! 地圖區狀態機，以第一根落在 `MapView` 的手指為主：
//!
//! | 狀態 | 事件 | 條件 | 動作 | 下一狀態 |
//! |---|---|---|---|---|
//! | Idle | 按下 | 開火模式 Off | 記錄起點與時間 | Pending |
//! | Idle | 按下 | 開火模式 Hold 或 Latched | 開火開始 | Aim |
//! | Pending | 放開 | 位移 < slop，且未超過 `TAP_MAX_MS` | 地圖點一下 | Idle |
//! | Pending | 放開 | 超過 `TAP_MAX_MS` | 無 | Idle |
//! | Pending | 移動 | 位移 ≥ slop | 捲動開始 | Pan |
//! | Pending | 第二指按下 | 無 | 捲動開始 | Pan |
//! | Pending | 計時 | 滿 `MAP_LONG_PRESS_MS`，長按開火開啟 | 開火開始，震動 | Aim |
//! | Pending | 開火鈕按下 | 無（本 crate 補） | 開火開始 | Aim |
//! | Pan | 移動 | 無 | 捲動中 | Pan |
//! | Pan | 按下 | 新手指落在地圖（本 crate 補） | 以全部手指重設基準點 | Pan |
//! | Pan | 放開 | 還有手指在地圖上 | 以剩下的手指重設基準點 | Pan |
//! | Pan | 放開 | 最後一指 | 捲動結束 | Idle |
//! | Aim | 移動 | 瞄準的手指 | 開火中移動 | Aim |
//! | Aim | 第二指按下後放開 | 位移 < slop | 突擊 | Aim |
//! | Aim | 第二指移動 | 位移 ≥ slop（本 crate 補） | 開火結束、捲動開始 | Pan |
//! | Aim | 放開 | 瞄準的手指 | 開火結束 | Idle |
//! | Aim | 開火模式變 Off | 開火鈕放開，或鎖定中再按（後者本 crate 補） | 開火結束，瞄準的手指到放開前不再產生事件 | Idle |
//! | 任意 | 強制歸零 | 無 | 按住中的鍵依序放開，`Mods(空)` | Idle |
//!
//! 「本 crate 補」的列是設計文件 9.8 節沒有、依 6.1 節原則補上的轉移。

use crate::consts::{
    FIRE_LATCH_TAP_MS, IPA_ROW_PITCH_PX, K_MOUSE_PAN_SPEED, MAP_LONG_PRESS_MS, MARKER_MS, PAN_GAIN, TAP_MAX_MS,
    TARGET_SNAP_DP, TOUCH_SLOP_DP,
};
use crate::input::{BTN_RIGHT, EngineInput, MouseButton};
use crate::overlay::{HapticKind, Marker, MarkerColor};
use crate::snapshot::{Rect, TargetKind, TouchSnapshot, ZoneKind};
use crate::translator::{Capture, FireMode, HitArea, PressAct, SliderTrack, TouchTranslator};

const EPS: f64 = 1e-9;

/// Aim 狀態下的第二指（突擊候選）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Second {
    pub id: u64,
    pub start: (f64, f64),
}

/// 地圖區手勢的狀態。位置都是觸控的實體像素。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MapState {
    Idle,
    Pending {
        id: u64,
        start: (f64, f64),
        pos: (f64, f64),
        start_ms: u64,
    },
    /// `base` 是上一次送出位移時的手指中點。
    Pan {
        fingers: Vec<(u64, (f64, f64))>,
        base: (f64, f64),
    },
    Aim {
        id: u64,
        pos: (f64, f64),
        second: Option<Second>,
    },
}

/// 從 `start` 往 `pos` 方向、距 `start` 為 `slop`（實體像素）的點。`pos` 距門檻不到 1e-6 px 時回傳 `pos`。
fn slop_point(start: (f64, f64), pos: (f64, f64), slop: f64) -> (f64, f64) {
    let (dx, dy) = (pos.0 - start.0, pos.1 - start.1);
    let d = (dx * dx + dy * dy).sqrt();
    if d - slop <= 1e-6 {
        return pos;
    }
    let k = slop / d;
    (start.0 + dx * k, start.1 + dy * k)
}

fn centroid(fingers: &[(u64, (f64, f64))]) -> (f64, f64) {
    let n = fingers.len().max(1) as f64;
    let (sx, sy) = fingers.iter().fold((0.0, 0.0), |a, f| (a.0 + f.1.0, a.1 + f.1.1));
    (sx / n, sy / n)
}

/// 直接點面板時 IPA 條的觸控區：擴成整個行距（設計文件 6.2 節），右緣含 `x + w`（C++ `scanCoordsForIPA` 用 `<=`）。
pub(crate) fn ipa_hit_rect(r: Rect) -> Rect {
    let h = IPA_ROW_PITCH_PX.max(r.h);
    Rect::new(r.x, r.y - (h - r.h) / 2, r.w + 1, h)
}

impl TouchTranslator {
    /// 戰場畫布上的按下。
    pub(crate) fn battle_press(
        &mut self,
        id: u64,
        pos: (f64, f64),
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) -> Capture {
        let l = self.vp.to_logical(pos);
        let direct = self.vp.panel_direct();
        for z in &snap.zones {
            let r = match z.kind {
                ZoneKind::IpaBar { .. } => ipa_hit_rect(z.rect),
                _ => z.rect,
            };
            if r.is_empty() || !r.contains(l) {
                continue;
            }
            let press = |act| Capture::Press { hit: HitArea::Canvas(r), act, long_done: false };
            return match z.kind {
                ZoneKind::MapView => self.map_press(id, pos, snap, out),
                ZoneKind::Minimap => press(PressAct::Minimap(z.rect)),
                ZoneKind::AgentSlot(_) if direct => press(PressAct::Slot(z.rect.center())),
                ZoneKind::IpaBar { .. } if direct => self.slider_press(z.rect, SliderTrack::Canvas, pos, out),
                ZoneKind::SelectAll if direct => press(PressAct::Click(z.rect.center())),
                ZoneKind::WeaponCell(i) if direct => {
                    press(PressAct::Weapon { i, center: z.rect.center(), in_panel: false })
                }
                // 停靠模式且縮放不足：原版面板改用放大面板，不直接點（設計文件 4.2 節）。
                ZoneKind::AgentSlot(_) | ZoneKind::IpaBar { .. } | ZoneKind::SelectAll | ZoneKind::WeaponCell(_) => {
                    Capture::Dead
                }
                _ => press(PressAct::Click(self.vp.clamp(l))),
            };
        }
        Capture::Dead
    }

    /// 夾進 `MapView`（設計文件 9.6 節 `in_map`）。快照沒有 `MapView` 時原樣。
    pub(crate) fn in_map(&self, p: (i32, i32)) -> (i32, i32) {
        match self.cache.map_view {
            Some(r) => r.clamp(p),
            None => p,
        }
    }

    /// 目標吸附（設計文件 6.1 節 `snap`）：落點在命中框內就用原座標；否則取 20 dp 內最近的命中框中心，
    /// 同距離依路人、車輛、武器。回傳座標與「是否落在目標上」。
    pub(crate) fn snap_point(&self, p: (i32, i32), snap: &TouchSnapshot) -> ((i32, i32), bool) {
        let targets = snap.battle.as_ref().map(|b| &b.targets[..]).unwrap_or(&[]);
        if targets.iter().any(|t| !t.rect.is_empty() && t.rect.contains(p)) {
            return (p, true);
        }
        let mut best: Option<(i64, TargetKind, Rect)> = None;
        for t in targets {
            if t.rect.is_empty() {
                continue;
            }
            let d2 = t.rect.distance_sq(p);
            if self.vp.logical_to_dp((d2 as f64).sqrt()) > TARGET_SNAP_DP + EPS {
                continue;
            }
            if best.is_none_or(|(bd, bk, _)| (d2, t.kind) < (bd, bk)) {
                best = Some((d2, t.kind, t.rect));
            }
        }
        match best {
            Some((_, _, r)) => (self.in_map(r.center()), true),
            None => (p, false),
        }
    }

    fn map_point(&self, pos: (f64, f64), snap: &TouchSnapshot) -> ((i32, i32), bool) {
        self.snap_point(self.in_map(self.vp.to_canvas(pos)), snap)
    }

    pub(crate) fn map_press(
        &mut self,
        id: u64,
        pos: (f64, f64),
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) -> Capture {
        let st = std::mem::replace(&mut self.map, MapState::Idle);
        let (next, cap) = match st {
            MapState::Idle => {
                if self.fire == FireMode::Off {
                    (MapState::Pending { id, start: pos, pos, start_ms: self.now }, Capture::Map)
                } else {
                    (self.start_fire(id, pos, snap, out), Capture::Map)
                }
            }
            MapState::Pending { id: first, pos: p1, .. } => {
                // 第二指落下：雙指捲動。
                let pl = self.vp.to_canvas(p1);
                self.pending_abs = None;
                self.mouse_down(MouseButton::Middle, pl, out);
                let fingers = vec![(first, p1), (id, pos)];
                let base = centroid(&fingers);
                (MapState::Pan { fingers, base }, Capture::Map)
            }
            MapState::Pan { mut fingers, mut base } => {
                self.pan_emit(&fingers, &mut base, true, out);
                fingers.push((id, pos));
                let base = centroid(&fingers);
                (MapState::Pan { fingers, base }, Capture::Map)
            }
            MapState::Aim { id: aid, pos: ap, second: None } => {
                (MapState::Aim { id: aid, pos: ap, second: Some(Second { id, start: pos }) }, Capture::Map)
            }
            st @ MapState::Aim { .. } => (st, Capture::Dead),
        };
        self.map = next;
        cap
    }

    pub(crate) fn map_move(&mut self, id: u64, pos: (f64, f64), snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let st = std::mem::replace(&mut self.map, MapState::Idle);
        self.map = match st {
            MapState::Pending { id: pid, start, start_ms, .. } if pid == id => {
                if self.vp.dist_dp(start, pos) >= TOUCH_SLOP_DP {
                    // 單指捲動開始。基準點取起點往目前位置方向、距起點 TOUCH_SLOP_DP 的點：門檻內的位移不補，
                    // 超過門檻的部分在下一次捲動時送出。快速拖曳時第一個移動事件可能已離起點很遠，基準點若取
                    // 目前位置，這段位移整段遺失，畫面落後手指。
                    let pl = self.vp.to_canvas(pos);
                    self.pending_abs = None;
                    self.mouse_down(MouseButton::Middle, pl, out);
                    let base = slop_point(start, pos, self.vp.dp_to_px(TOUCH_SLOP_DP));
                    MapState::Pan { fingers: vec![(id, pos)], base }
                } else {
                    MapState::Pending { id, start, pos, start_ms }
                }
            }
            MapState::Pan { mut fingers, mut base } => {
                if let Some(f) = fingers.iter_mut().find(|f| f.0 == id) {
                    f.1 = pos;
                    self.pan_emit(&fingers, &mut base, false, out);
                }
                MapState::Pan { fingers, base }
            }
            MapState::Aim { id: aid, second, .. } if aid == id => {
                let (p, _) = self.map_point(pos, snap);
                self.aim = p;
                self.move_throttled(p, out);
                MapState::Aim { id: aid, pos, second }
            }
            MapState::Aim { id: aid, pos: ap, second: Some(s) } if s.id == id => {
                if self.vp.dist_dp(s.start, pos) >= TOUCH_SLOP_DP {
                    // 開火中改用雙指捲動：先停火再捲動（設計文件 6.1 節「此時用雙指捲動」）。
                    self.end_fire(out);
                    let pl = self.vp.to_canvas(ap);
                    self.mouse_down(MouseButton::Middle, pl, out);
                    let fingers = vec![(aid, ap), (s.id, pos)];
                    let base = centroid(&fingers);
                    MapState::Pan { fingers, base }
                } else {
                    MapState::Aim { id: aid, pos: ap, second: Some(s) }
                }
            }
            other => other,
        };
    }

    pub(crate) fn map_end(
        &mut self,
        id: u64,
        pos: (f64, f64),
        cancel: bool,
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) {
        let st = std::mem::replace(&mut self.map, MapState::Idle);
        self.map = match st {
            MapState::Pending { id: pid, start, start_ms, .. } if pid == id => {
                if !cancel
                    && self.vp.dist_dp(start, pos) < TOUCH_SLOP_DP
                    && self.now.saturating_sub(start_ms) <= TAP_MAX_MS
                {
                    self.map_tap(start, snap, out);
                }
                MapState::Idle
            }
            MapState::Pan { mut fingers, mut base } if fingers.iter().any(|f| f.0 == id) => {
                if let Some(f) = fingers.iter_mut().find(|f| f.0 == id) {
                    f.1 = pos;
                }
                self.pan_emit(&fingers, &mut base, true, out);
                fingers.retain(|f| f.0 != id);
                if fingers.is_empty() {
                    let pl = self.vp.to_canvas(pos);
                    self.mouse_up(MouseButton::Middle, pl, out);
                    MapState::Idle
                } else {
                    let base = centroid(&fingers);
                    MapState::Pan { fingers, base }
                }
            }
            MapState::Aim { id: aid, second, .. } if aid == id => {
                if !cancel {
                    let (p, _) = self.map_point(pos, snap);
                    self.aim = p;
                    self.move_throttled(p, out);
                }
                self.end_fire(out);
                if let Some(s) = second {
                    self.muted.push(s.id);
                }
                MapState::Idle
            }
            MapState::Aim { id: aid, pos: ap, second: Some(s) } if s.id == id => {
                if !cancel && self.vp.dist_dp(s.start, pos) < TOUCH_SLOP_DP {
                    self.assault(s.start, snap, out);
                }
                MapState::Aim { id: aid, pos: ap, second: None }
            }
            other => other,
        };
    }

    /// 地圖長按開火的計時。
    pub(crate) fn map_timer(&mut self, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let MapState::Pending { id, start, pos, start_ms } = self.map else { return };
        if self.settings().long_press_fire
            && self.now.saturating_sub(start_ms) >= MAP_LONG_PRESS_MS
            && self.vp.dist_dp(start, pos) < TOUCH_SLOP_DP
        {
            self.map = self.start_fire(id, pos, snap, out);
            self.haptic(HapticKind::LongPress);
        }
    }

    /// 開火開始：`Move(snap(p))`、`MouseDown(Right, snap(p))`。
    fn start_fire(&mut self, id: u64, pos: (f64, f64), snap: &TouchSnapshot, out: &mut Vec<EngineInput>) -> MapState {
        let (p, _) = self.map_point(pos, snap);
        self.pending_abs = None;
        self.emit_move(p, out);
        self.mouse_down(MouseButton::Right, p, out);
        self.aim = p;
        if let FireMode::Hold { aimed, .. } = &mut self.fire {
            *aimed = true;
        }
        MapState::Aim { id, pos, second: None }
    }

    /// 開火結束：`MouseUp(Right, 最後瞄準點)`。
    fn end_fire(&mut self, out: &mut Vec<EngineInput>) {
        self.flush_motion(out);
        if self.buttons & BTN_RIGHT != 0 {
            let a = self.aim;
            self.mouse_up(MouseButton::Right, a, out);
        }
    }

    /// 開火模式變 Off 時結束 Aim，瞄準的手指改為靜音直到放開。
    fn end_fire_by_button(&mut self, out: &mut Vec<EngineInput>) {
        let st = std::mem::replace(&mut self.map, MapState::Idle);
        match st {
            MapState::Aim { id, second, .. } => {
                self.end_fire(out);
                self.muted.push(id);
                if let Some(s) = second {
                    self.muted.push(s.id);
                }
            }
            other => self.map = other,
        }
    }

    /// 地圖點一下：接續關 `Click(Left, snap(p))`；接續開 `Ctrl{ Click(Left, snap(p)) }`。
    fn map_tap(&mut self, start: (f64, f64), snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let (p, on_target) = self.map_point(start, snap);
        if self.queue_on {
            self.ctrl_click(MouseButton::Left, p, out);
            self.queue_seq += 1;
            let seq = self.queue_seq;
            self.add_marker(p, MarkerColor::Yellow, Some(seq));
        } else {
            self.click(MouseButton::Left, p, out);
            self.add_marker(p, if on_target { MarkerColor::Yellow } else { MarkerColor::Green }, None);
        }
    }

    /// 突擊：`Move(q)`、`MouseDown(Left, q)`、`MouseUp(Left, q)`、`Move(最後瞄準點)`。
    fn assault(&mut self, start: (f64, f64), snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let (q, _) = self.map_point(start, snap);
        self.flush_motion(out);
        let last = self.aim;
        self.emit_move(q, out);
        self.mouse_down(MouseButton::Left, q, out);
        self.mouse_up(MouseButton::Left, q, out);
        self.emit_move(last, out);
        self.add_marker(q, MarkerColor::Red, None);
    }

    /// 捲動中：`MouseMotionRel { dx: −Δlogical.x × PAN_GAIN / K_MOUSE_PAN_SPEED, … }`，雙指取中點。
    fn pan_emit(
        &mut self,
        fingers: &[(u64, (f64, f64))],
        base: &mut (f64, f64),
        force: bool,
        out: &mut Vec<EngineInput>,
    ) {
        let c = centroid(fingers);
        if c == *base || (!force && !self.motion_allowed()) {
            return;
        }
        let s = self.vp.scale_px;
        let dl = ((c.0 - base.0) / s, (c.1 - base.1) / s);
        let dx = -(dl.0 as f32) * PAN_GAIN / K_MOUSE_PAN_SPEED;
        let dy = -(dl.1 as f32) * PAN_GAIN / K_MOUSE_PAN_SPEED;
        out.push(EngineInput::MouseMotionRel { dx, dy, buttons: self.buttons });
        // 引擎把相對模式的游標回報成畫布中心加位移，與翻譯層記的位置不同。
        self.cursor_valid = false;
        self.last_motion_ms = Some(self.now);
        *base = c;
    }

    /// 節流期滿時送出累積的捲動位移。
    pub(crate) fn pan_flush(&mut self, force: bool, out: &mut Vec<EngineInput>) {
        let mut st = std::mem::replace(&mut self.map, MapState::Idle);
        if let MapState::Pan { fingers, base } = &mut st {
            self.pan_emit(fingers, base, force, out);
        }
        self.map = st;
    }

    fn add_marker(&mut self, p: (i32, i32), color: MarkerColor, seq: Option<u32>) {
        let at = self.vp.pixel_center_px(p);
        self.markers.push(Marker { at, color, seq, expires_ms: self.now + MARKER_MS });
    }

    /// 開火鈕按下（設計文件 9.8 節開火模式表）。
    pub(crate) fn fire_press(&mut self, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        match self.fire {
            FireMode::Off => {
                self.fire = FireMode::Hold { pressed_ms: self.now, aimed: false };
                if let MapState::Pending { id, pos, .. } = self.map {
                    // 先碰地圖再按開火鈕：立刻開火。
                    self.map = self.start_fire(id, pos, snap, out);
                }
            }
            FireMode::Latched => {
                self.fire = FireMode::Off;
                self.haptic(HapticKind::Toggle);
                self.end_fire_by_button(out);
            }
            FireMode::Hold { .. } => {}
        }
    }

    /// 開火鈕放開。按住 < 250 ms 且期間沒有進入 Aim 才鎖定；其餘回 Off 並停火。
    pub(crate) fn fire_release(&mut self, cancel: bool, out: &mut Vec<EngineInput>) {
        if let FireMode::Hold { pressed_ms, aimed } = self.fire {
            if !cancel && !aimed && self.now.saturating_sub(pressed_ms) < FIRE_LATCH_TAP_MS {
                self.fire = FireMode::Latched;
                self.haptic(HapticKind::Toggle);
            } else {
                self.fire = FireMode::Off;
                self.end_fire_by_button(out);
            }
        }
    }
}
