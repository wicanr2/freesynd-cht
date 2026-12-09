// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單畫面的畫布手勢（設計文件 5.1、9.5 節）。
//!
//! 第一根落在畫布內的手指負責整段手勢，其他手指忽略。按下送 `Move(resolve(p))`，
//! 移動跟著送（受節流），放開才送左鍵，因為 C++ 選單在 `MouseDown` 就執行動作（`Menu::mouseDownEvent`），
//! 先移動再放開可以讓玩家在放手前換項目。
//!
//! 依按下點所在的可點區決定手勢種類：
//!
//! | 可點區 | 手勢 |
//! |---|---|
//! | `List`，行距不足 48 dp | 清單精選 |
//! | `PageText` | 橫向滑動 ≥ 48 dp 翻頁，未滑動則同一般 |
//! | 帶 `REPEAT` | 按下立即點一次，400 ms 後每 80 ms 再點；帶 `CTRL_VARIANT` 時長按後改送 Ctrl 版本 |
//! | 帶 `RIGHT_DRAG` | 長按 400 ms 送右鍵按下，之後拖曳，放開送右鍵放開 |
//! | 帶 `RIGHT_CLICK` | 長按 400 ms 送右鍵點擊 |
//! | 帶 `CTRL_VARIANT` | 長按 400 ms 送 `Ctrl{ 左鍵點擊 }` |
//! | 其他 | 一般：放開時左鍵點擊 |
//!
//! 長按在手指移動超過 `TOUCH_SLOP_DP` 後取消；按住重複同樣在移動超過門檻後停止。

use crate::consts::{
    LIST_CANCEL_DP, LIST_ROW_TARGET_DP, REPEAT_DELAY_MS, REPEAT_INTERVAL_MS, SWIPE_PAGE_DP, TOUCH_SLOP_DP,
    UI_LONG_PRESS_MS, ZONE_SLOP_DP,
};
use crate::geometry::Viewport;
use crate::input::{EngineInput, KeyMods, MouseButton};
use crate::overlay::{HapticKind, Magnifier};
use crate::snapshot::{Rect, TouchSnapshot, TouchZone, ZoneFlags, ZoneKind};
use crate::translator::{Capture, TouchTranslator};
use fs_engine::io::keys::KeyCode;

const EPS: f64 = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum MenuKind {
    Normal,
    ListFine { x0: i32, y0: i32, rect: Rect, pitch: i32, cancelled: bool },
    Swipe { done: bool },
    Repeat { next_ms: Option<u64>, ctrl_started: bool },
    RightDrag { origin: (i32, i32) },
    /// 長按已送出，放開不再點擊。
    Done,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MenuGesture {
    pub id: u64,
    pub start: (f64, f64),
    pub pos: (f64, f64),
    pub start_ms: u64,
    pub flags: ZoneFlags,
    /// 最後一次 `Move` 的座標。
    pub q: (i32, i32),
    pub kind: MenuKind,
    pub long_armed: bool,
    /// 位移曾達 `TOUCH_SLOP_DP`。
    pub moved: bool,
}

impl MenuGesture {
    /// 清單精選中，放大鏡顯示目前反白的那一行。
    pub(crate) fn magnifier(&self) -> Option<Magnifier> {
        match self.kind {
            MenuKind::ListFine { rect, pitch, cancelled: false, .. } if pitch > 0 => {
                let row = (self.q.1 - rect.y) / pitch;
                Some(Magnifier { src: Rect::new(rect.x, rect.y + row * pitch, rect.w, pitch), finger: self.pos })
            }
            _ => None,
        }
    }
}

/// 第一個包含 `p` 的可點區。
pub(crate) fn zone_at(snap: &TouchSnapshot, p: (i32, i32)) -> Option<&TouchZone> {
    snap.zones.iter().find(|z| !z.rect.is_empty() && z.rect.contains(p))
}

/// 落點容錯（設計文件 9.5 節 `resolve`）：落在可點區內就用原座標；否則找 `ZONE_SLOP_DP` 內最近、
/// 沒有 `NO_SNAP` 的可點區，把座標夾進該區；都沒有就用原座標。同距離取快照中較前的區。
pub(crate) fn resolve(vp: &Viewport, snap: &TouchSnapshot, p: (i32, i32)) -> (i32, i32) {
    if zone_at(snap, p).is_some() {
        return p;
    }
    let mut best: Option<(i64, Rect)> = None;
    for z in &snap.zones {
        if z.rect.is_empty() || z.flags.contains(ZoneFlags::NO_SNAP) {
            continue;
        }
        let d2 = z.rect.distance_sq(p);
        if vp.logical_to_dp((d2 as f64).sqrt()) > ZONE_SLOP_DP + EPS {
            continue;
        }
        if best.is_none_or(|(bd, _)| d2 < bd) {
            best = Some((d2, z.rect));
        }
    }
    best.map(|(_, r)| r.clamp(p)).unwrap_or(p)
}

/// 清單精選取消時游標移去的點：清單左側一格，清單貼著畫布左緣時改右側一格。
fn list_outside(vp: &Viewport, rect: Rect, y: i32) -> (i32, i32) {
    let x = if rect.x > 0 { rect.x - 1 } else { rect.x + rect.w };
    vp.clamp((x, y))
}

impl TouchTranslator {
    pub(crate) fn menu_press(
        &mut self,
        id: u64,
        pos: (f64, f64),
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) -> Capture {
        if self.menu.is_some() {
            return Capture::Dead;
        }
        let p = self.vp.to_canvas(pos);
        let q = resolve(&self.vp, snap, p);
        let zone = zone_at(snap, q).map(|z| (z.kind, z.rect, z.flags));
        self.pending_abs = None;
        self.emit_move(q, out);
        let flags = zone.map(|z| z.2).unwrap_or_default();
        let kind = match zone {
            Some((ZoneKind::List { pitch, .. }, rect, _))
                if pitch > 0 && self.vp.logical_to_dp(pitch as f64) + EPS < LIST_ROW_TARGET_DP =>
            {
                MenuKind::ListFine { x0: q.0, y0: q.1, rect, pitch: pitch as i32, cancelled: false }
            }
            Some((ZoneKind::PageText, _, _)) => MenuKind::Swipe { done: false },
            _ if flags.contains(ZoneFlags::REPEAT) => {
                self.down_up(MouseButton::Left, q, out);
                MenuKind::Repeat { next_ms: Some(self.now + REPEAT_DELAY_MS), ctrl_started: false }
            }
            _ => MenuKind::Normal,
        };
        let long_armed = kind == MenuKind::Normal
            && flags.intersects(ZoneFlags::RIGHT_CLICK | ZoneFlags::RIGHT_DRAG | ZoneFlags::CTRL_VARIANT);
        self.menu = Some(MenuGesture {
            id,
            start: pos,
            pos,
            start_ms: self.now,
            flags,
            q,
            kind,
            long_armed,
            moved: false,
        });
        Capture::Menu
    }

    pub(crate) fn menu_move(&mut self, id: u64, pos: (f64, f64), snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let Some(mut g) = self.menu.take() else { return };
        if g.id != id {
            self.menu = Some(g);
            return;
        }
        g.pos = pos;
        if self.vp.dist_dp(g.start, pos) >= TOUCH_SLOP_DP {
            g.moved = true;
            g.long_armed = false;
        }
        let p = self.vp.to_canvas(pos);
        let dx_dp = self.vp.px_to_dp(pos.0 - g.start.0);
        let dy_dp = self.vp.px_to_dp(pos.1 - g.start.1);
        match &mut g.kind {
            MenuKind::ListFine { cancelled: true, .. } | MenuKind::Swipe { done: true } => {}
            MenuKind::ListFine { x0, y0, rect, pitch, cancelled } => {
                if dx_dp.abs() > LIST_CANCEL_DP + EPS {
                    // 橫向滑出：游標移到清單外，放開不點擊。
                    *cancelled = true;
                    let o = list_outside(&self.vp, *rect, g.q.1);
                    g.q = o;
                    self.pending_abs = None;
                    self.emit_move(o, out);
                } else {
                    let dy = (dy_dp * *pitch as f64 / LIST_ROW_TARGET_DP) as i32;
                    let y = (*y0 + dy).clamp(rect.y, rect.y + rect.h - 1);
                    g.q = (*x0, y);
                    self.move_throttled(g.q, out);
                }
            }
            MenuKind::Swipe { done } => {
                if dx_dp.abs() + EPS >= SWIPE_PAGE_DP {
                    // 向左滑看下一頁（Right），向右滑看上一頁（Left）。
                    *done = true;
                    self.pending_abs = None;
                    self.key(if dx_dp < 0.0 { KeyCode::Right } else { KeyCode::Left }, out);
                } else {
                    g.q = resolve(&self.vp, snap, p);
                    self.move_throttled(g.q, out);
                }
            }
            MenuKind::RightDrag { .. } => {
                // 右鍵拖曳中不做容錯。
                g.q = p;
                self.move_throttled(p, out);
            }
            MenuKind::Repeat { next_ms, .. } => {
                if g.moved {
                    *next_ms = None;
                }
                g.q = resolve(&self.vp, snap, p);
                self.move_throttled(g.q, out);
            }
            MenuKind::Normal | MenuKind::Done => {
                g.q = resolve(&self.vp, snap, p);
                self.move_throttled(g.q, out);
            }
        }
        self.menu = Some(g);
    }

    pub(crate) fn menu_timer(&mut self, _snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let Some(mut g) = self.menu.take() else { return };
        let now = self.now;
        if g.long_armed && !g.moved && now.saturating_sub(g.start_ms) >= UI_LONG_PRESS_MS {
            g.long_armed = false;
            let q = g.q;
            if g.flags.contains(ZoneFlags::RIGHT_DRAG) {
                self.mouse_down(MouseButton::Right, q, out);
                g.kind = MenuKind::RightDrag { origin: q };
            } else if g.flags.contains(ZoneFlags::RIGHT_CLICK) {
                self.down_up(MouseButton::Right, q, out);
                g.kind = MenuKind::Done;
            } else {
                self.set_mods(KeyMods::CTRL, out);
                self.down_up(MouseButton::Left, q, out);
                self.set_mods(KeyMods::NONE, out);
                g.kind = MenuKind::Done;
            }
            self.haptic(HapticKind::LongPress);
        }
        if let MenuKind::Repeat { next_ms, ctrl_started } = &mut g.kind {
            let ctrl_variant = g.flags.contains(ZoneFlags::CTRL_VARIANT);
            while let Some(t) = *next_ms
                && t <= now
            {
                let ctrl = ctrl_variant && t - g.start_ms >= UI_LONG_PRESS_MS;
                if ctrl && !*ctrl_started {
                    *ctrl_started = true;
                    self.haptic(HapticKind::LongPress);
                }
                if ctrl {
                    self.set_mods(KeyMods::CTRL, out);
                    self.down_up(MouseButton::Left, g.q, out);
                    self.set_mods(KeyMods::NONE, out);
                } else {
                    self.down_up(MouseButton::Left, g.q, out);
                }
                *next_ms = Some(t + REPEAT_INTERVAL_MS);
            }
        }
        self.menu = Some(g);
    }

    pub(crate) fn menu_end(
        &mut self,
        id: u64,
        pos: (f64, f64),
        cancel: bool,
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) {
        match &self.menu {
            Some(g) if g.id == id => {}
            _ => return,
        }
        if cancel {
            let g = self.menu.take();
            self.pending_abs = None;
            if let Some(MenuGesture { kind: MenuKind::RightDrag { origin }, .. }) = g {
                // 拖曳取消：右鍵放開在起點。C++ 版放在幹員格以外會把武器放回原幹員。
                self.mouse_up(MouseButton::Right, origin, out);
            }
            return;
        }
        // 放開點當作最後一次移動。
        self.menu_move(id, pos, snap, out);
        let Some(g) = self.menu.take() else { return };
        match g.kind {
            MenuKind::Normal | MenuKind::Swipe { done: false } | MenuKind::ListFine { cancelled: false, .. } => {
                self.down_up(MouseButton::Left, g.q, out);
            }
            MenuKind::RightDrag { .. } => {
                self.flush_motion(out);
                self.mouse_up(MouseButton::Right, g.q, out);
            }
            _ => self.flush_motion(out),
        }
    }
}
