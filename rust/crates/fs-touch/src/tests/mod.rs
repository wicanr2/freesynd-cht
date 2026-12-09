// SPDX-License-Identifier: GPL-3.0-or-later
//! 桌面單元測試。時間由參數傳入，不睡眠。
//!
//! 兩種裝置設定沿用設計文件 4.1 節的表：
//!
//! | 設定 | 視窗 | dp_scale | 瀏海 | 畫布 640×400 時 |
//! |---|---|---|---|---|
//! | `phone` | 1600×720 px（800×360 dp） | 2.0 | 左側 64 px（32 dp） | 縮放 1.8 px/px（0.9 dp/px），黑邊 96 dp，停靠 |
//! | `tablet` | 2560×1600 px（1280×800 dp） | 2.0 | 無 | 縮放 4.0 px/px（2.0 dp/px），黑邊 0，浮動 |
//!
//! 測試以畫布邏輯座標指定觸控點，換成該像素中心的實體座標再送進翻譯層。

mod battle;
mod layout;
mod menu;
mod misc;
mod state;

use fs_engine::io::keys::KeyCode;

use crate::geometry::Insets;
use crate::input::{EngineInput, KeyMods, MouseButton};
use crate::overlay::{PlatformRequest, WidgetKind};
use crate::snapshot::{BattleSnapshot, Rect, ScreenId, TouchSnapshot, TouchZone, ZoneFlags, ZoneKind};
use crate::translator::{TouchEvent, TouchPhase, TouchSettings, TouchTranslator};

pub(crate) struct Rig {
    pub t: TouchTranslator,
    pub snap: TouchSnapshot,
    pub now: u64,
}

impl Rig {
    pub fn new(window: (u32, u32), insets: Insets, dp: f32, snap: TouchSnapshot, settings: TouchSettings) -> Rig {
        let mut t = TouchTranslator::new(settings);
        t.set_viewport(window, insets, dp, snap.canvas);
        let mut r = Rig { t, snap, now: 0 };
        let _ = r.tick();
        r
    }

    pub fn phone(snap: TouchSnapshot) -> Rig {
        Rig::new((1600, 720), Insets { left: 64, ..Default::default() }, 2.0, snap, TouchSettings::default())
    }

    pub fn tablet(snap: TouchSnapshot) -> Rig {
        Rig::new((2560, 1600), Insets::default(), 2.0, snap, TouchSettings::default())
    }

    pub fn with_settings(mut self, s: TouchSettings) -> Rig {
        self.t.set_settings(s);
        self
    }

    /// 邏輯像素中心的實體座標。
    pub fn px(&self, l: (i32, i32)) -> (f64, f64) {
        self.t.viewport().pixel_center_px(l)
    }

    pub fn dp(&self, v: f64) -> f64 {
        self.t.viewport().dp_to_px(v)
    }

    pub fn at(&mut self, ms: u64) -> &mut Rig {
        self.now = ms;
        self
    }

    fn touch(&mut self, id: u64, phase: TouchPhase, px: (f64, f64)) -> Vec<EngineInput> {
        let mut out = Vec::new();
        self.t.on_touch(TouchEvent { id, phase, x: px.0, y: px.1 }, self.now, &self.snap, &mut out);
        out
    }

    pub fn down_px(&mut self, id: u64, px: (f64, f64)) -> Vec<EngineInput> {
        self.touch(id, TouchPhase::Started, px)
    }
    pub fn move_px(&mut self, id: u64, px: (f64, f64)) -> Vec<EngineInput> {
        self.touch(id, TouchPhase::Moved, px)
    }
    pub fn up_px(&mut self, id: u64, px: (f64, f64)) -> Vec<EngineInput> {
        self.touch(id, TouchPhase::Ended, px)
    }
    pub fn cancel_px(&mut self, id: u64, px: (f64, f64)) -> Vec<EngineInput> {
        self.touch(id, TouchPhase::Cancelled, px)
    }

    pub fn down(&mut self, id: u64, l: (i32, i32)) -> Vec<EngineInput> {
        let p = self.px(l);
        self.down_px(id, p)
    }
    pub fn mv(&mut self, id: u64, l: (i32, i32)) -> Vec<EngineInput> {
        let p = self.px(l);
        self.move_px(id, p)
    }
    pub fn up(&mut self, id: u64, l: (i32, i32)) -> Vec<EngineInput> {
        let p = self.px(l);
        self.up_px(id, p)
    }

    pub fn tick(&mut self) -> Vec<EngineInput> {
        let mut out = Vec::new();
        self.t.on_tick(self.now, &self.snap, &mut out);
        out
    }

    pub fn back(&mut self) -> Vec<EngineInput> {
        let mut out = Vec::new();
        self.t.on_back(self.now, &self.snap, &mut out);
        out
    }

    pub fn text(&mut self, s: Option<&str>) -> Vec<EngineInput> {
        let mut out = Vec::new();
        self.t.on_text_result(s.map(Into::into), &self.snap, &mut out);
        out
    }

    pub fn reset(&mut self) -> Vec<EngineInput> {
        let mut out = Vec::new();
        self.t.force_reset(&mut out);
        out
    }

    /// 元件中心的實體座標。
    pub fn widget(&self, kind: WidgetKind) -> (f64, f64) {
        self.t.overlay().widget(kind).unwrap_or_else(|| panic!("沒有元件 {kind:?}")).rect.center()
    }

    pub fn has_widget(&self, kind: WidgetKind) -> bool {
        self.t.overlay().widget(kind).is_some()
    }

    /// 按下元件並在同一時間放開。
    pub fn tap_widget(&mut self, id: u64, kind: WidgetKind) -> Vec<EngineInput> {
        let p = self.widget(kind);
        let mut v = self.down_px(id, p);
        v.extend(self.up_px(id, p));
        v
    }

    /// 按下並放開實體座標。
    pub fn tap_px(&mut self, id: u64, p: (f64, f64)) -> Vec<EngineInput> {
        let mut v = self.down_px(id, p);
        v.extend(self.up_px(id, p));
        v
    }

    pub fn requests(&mut self) -> Vec<PlatformRequest> {
        self.t.take_requests()
    }

    /// 快照換成另一個，並以 tick 讓翻譯層看到。
    pub fn set_snap(&mut self, snap: TouchSnapshot) -> Vec<EngineInput> {
        self.snap = snap;
        self.tick()
    }
}

// ---- 事件序列的寫法（設計文件 9.4 節） ----

pub(crate) fn mv(x: i32, y: i32, buttons: u8) -> EngineInput {
    EngineInput::MouseMotion { x, y, buttons }
}
pub(crate) fn md(b: MouseButton, x: i32, y: i32) -> EngineInput {
    EngineInput::MouseDown { x, y, button: b }
}
pub(crate) fn mu(b: MouseButton, x: i32, y: i32) -> EngineInput {
    EngineInput::MouseUp { x, y, button: b }
}
pub(crate) fn mods(m: KeyMods) -> EngineInput {
    EngineInput::Mods { mods: m }
}
/// 斷言 `v` 只有一筆相對移動，位移與預期差在 1e-4 內，帶中鍵。
pub(crate) fn assert_rel(v: &[EngineInput], dx: f64, dy: f64) {
    match v {
        [EngineInput::MouseMotionRel { dx: a, dy: b, buttons }] => {
            assert!((*a as f64 - dx).abs() < 1e-4 && (*b as f64 - dy).abs() < 1e-4, "{v:?} 預期 ({dx}, {dy})");
            assert_eq!(*buttons, crate::input::BTN_MIDDLE);
        }
        _ => panic!("{v:?} 不是一筆相對移動"),
    }
}
/// `Key(k)`。
pub(crate) fn key(k: KeyCode) -> Vec<EngineInput> {
    vec![EngineInput::KeyDown { key: k }, EngineInput::KeyUp { key: k }]
}
/// `Click(B, p)`，`held` 是按下前已按住的鍵。
pub(crate) fn click(b: MouseButton, x: i32, y: i32, held: u8) -> Vec<EngineInput> {
    vec![mv(x, y, held), md(b, x, y), mu(b, x, y)]
}
/// `Ctrl{ … }`。
pub(crate) fn ctrl(v: Vec<EngineInput>) -> Vec<EngineInput> {
    let mut r = vec![mods(KeyMods::CTRL)];
    r.extend(v);
    r.push(mods(KeyMods::NONE));
    r
}
pub(crate) fn cat(parts: Vec<Vec<EngineInput>>) -> Vec<EngineInput> {
    parts.into_iter().flatten().collect()
}

// ---- 快照 ----

pub(crate) fn zone(id: u32, rect: Rect, kind: ZoneKind, flags: ZoneFlags) -> TouchZone {
    TouchZone { id, rect, kind, flags, label: None }
}

/// 設計文件 9.7 節的戰場面板可點區（640×400）。
pub(crate) fn battle_zones() -> Vec<TouchZone> {
    let mut v = Vec::new();
    let mut id = 100;
    let mut add = |rect, kind| {
        v.push(zone(id, rect, kind, ZoneFlags::NONE));
        id += 1;
    };
    for n in 0..4u8 {
        add(Rect::new((n as i32 & 1) * 64, (n as i32 >> 1) * 100, 64, 46), ZoneKind::AgentSlot(n));
    }
    for agent in 0..4u8 {
        let x = if agent & 1 == 0 { 4 } else { 68 };
        let y = if agent < 2 { 48 } else { 148 };
        for ipa in 0..3u8 {
            add(Rect::new(x, y + 14 * ipa as i32, 56, 10), ZoneKind::IpaBar { agent, ipa });
        }
    }
    add(Rect::new(0, 90, 128, 10), ZoneKind::SelectAll);
    for i in 0..8u8 {
        add(Rect::new(32 * (i as i32 % 4), 207 + 32 * (i as i32 / 4), 32, 32), ZoneKind::WeaponCell(i));
    }
    add(Rect::new(0, 271, 128, 129), ZoneKind::Minimap);
    add(Rect::new(128, 0, 512, 400), ZoneKind::MapView);
    v
}

pub(crate) fn battle_snap() -> TouchSnapshot {
    let mut s = TouchSnapshot::new(ScreenId::Gameplay, (640, 400));
    s.zones = battle_zones();
    s.battle =
        Some(BattleSnapshot { selected: 0b0001, alive: 0b1111, paused: false, ended: false, targets: Vec::new() });
    s
}

pub(crate) fn menu_snap(screen: ScreenId) -> TouchSnapshot {
    TouchSnapshot::new(screen, (640, 400))
}

/// 震動請求的數目。
pub(crate) fn count_haptics(reqs: &[PlatformRequest]) -> usize {
    reqs.iter().filter(|r| matches!(r, PlatformRequest::Haptic(_))).count()
}
