// SPDX-License-Identifier: GPL-3.0-or-later
//! [`TouchTranslator`]：觸控路由、覆蓋層元件、系統選單、放大面板、文字輸入、返回鍵、強制歸零。
//!
//! 選單畫面的畫布手勢在 `menu.rs`，戰場在 `battle.rs`，都是 `impl TouchTranslator` 的延續。
//!
//! 觸控去向依覆蓋層模式（設計文件 9.8 節第三張表）：
//!
//! | 模式 | 按下時 |
//! |---|---|
//! | Normal | 元件優先；其餘落在畫布內的進選單或戰場手勢；畫布外不產生事件 |
//! | Panel | 只有面板項目收觸控；點面板外（含開啟它的按鈕）關閉面板 |
//! | SystemMenu | 只有選單項目收觸控 |
//! | TextPrompt、Suspended | 全部忽略 |
//!
//! 起點在螢幕左右邊緣 [`crate::consts::EDGE_GUARD_DP`] 內的觸控整段忽略，落在覆蓋層元件上的除外
//! （系統選單與放大面板開著時不例外）。
//!
//! 每根手指在按下時決定歸屬（[`Capture`]），之後的移動與放開都交給同一個處理者。
//! 強制歸零把當時所有手指標成失效：它們之後的事件一律忽略，直到放開。

use fs_engine::common::Lang;
use fs_engine::io::keys::KeyCode;
use fs_engine::system::app_cmd;

use crate::consts::{
    MOTION_MIN_INTERVAL_MS, OVERLAY_ALPHA_FADED, OVERLAY_ALPHA_IDLE, OVERLAY_ALPHA_PRESSED, REPEAT_DELAY_MS,
    REPEAT_INTERVAL_MS, TOUCH_SLOP_DP, UI_LONG_PRESS_MS,
};
use crate::geometry::{Insets, PxRect, Viewport};
use crate::input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, EngineInput, KeyMods, MouseButton};
use crate::layout::{BattleRects, LayoutCtx, hit, panel_view, place_widgets, system_menu_view};
use crate::menu::MenuGesture;
use crate::overlay::{
    FireState, HapticKind, Marker, OverlayFrame, OverlayMode, PanelItemKind, PanelKind, PlatformRequest, Shortcut,
    ShortcutAction, SysAction, SysPage, Widget, WidgetKind,
};
use crate::snapshot::{BattleSnapshot, Rect, ScreenId, TextCapture, TouchSnapshot, ZoneFlags, ZoneKind};
use crate::text;

/// 觸控階段，對應 winit `TouchPhase`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

/// 一筆觸控事件。平台層由 winit `WindowEvent::Touch` 轉來。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchEvent {
    /// 指標代號（winit `Touch::id`）。
    pub id: u64,
    pub phase: TouchPhase,
    /// 視窗實體像素（winit `Touch::location`）。
    pub x: f64,
    pub y: f64,
}

/// 覆蓋層設定，對應 `touch.toml`（設計文件 8.2 節）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchSettings {
    /// 地圖長按開火。ADR 0003：預設開啟。
    pub long_press_fire: bool,
    /// 左右手對調：主手側改為左側。
    pub swap_hands: bool,
    /// 震動。關閉時不送 [`PlatformRequest::Haptic`]。
    pub haptics: bool,
    /// 浮動元件閒置透明度。
    pub float_alpha_idle: f32,
}

impl Default for TouchSettings {
    fn default() -> TouchSettings {
        TouchSettings { long_press_fire: true, swap_hands: false, haptics: true, float_alpha_idle: OVERLAY_ALPHA_IDLE }
    }
}

/// 開火模式的內部狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FireMode {
    Off,
    /// 開火鈕按住中。`aimed`：期間進入過 Aim。
    Hold {
        pressed_ms: u64,
        aimed: bool,
    },
    Latched,
}

/// 元件按下的狀態。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WidgetPress {
    pub kind: WidgetKind,
    pub shortcut: Option<Shortcut>,
    pub rect: PxRect,
    /// 手指目前在元件內。
    pub inside: bool,
    pub long_done: bool,
    /// 帶 `REPEAT` 的快捷鈕：下一次重複的時間。
    pub next_repeat: Option<u64>,
    pub repeating: bool,
    pub ctrl_started: bool,
}

/// 點按的判定範圍。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HitArea {
    Canvas(Rect),
    Px(PxRect),
}

/// 點按放開或長按成立時的動作。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PressAct {
    /// 放開：`Click(Left, p)`。
    Click((i32, i32)),
    /// 面板幹員格：放開 `Click(Left, 中心)`，長按 `Ctrl{ Click(Left, 中心) }`。
    Slot((i32, i32)),
    /// 武器格：放開 `Click(Left, 中心)`，長按開動作表。
    Weapon {
        i: u8,
        center: (i32, i32),
        in_panel: bool,
    },
    IpaAgent(u8),
    IpaFull,
    Close,
    UseAll((i32, i32)),
    Drop((i32, i32)),
    Sys(SysAction),
    /// 小地圖：放開時在放開點（夾進小地圖）送 `Click(Left, p)`，不做捲動判定。
    Minimap(Rect),
}

/// IPA 滑桿的手指位置來源。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SliderTrack {
    /// 直接在畫布的 IPA 條上拖動。
    Canvas,
    /// 放大面板的滑桿列。
    Row(PxRect),
}

/// 一根手指的歸屬。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Capture {
    Dead,
    Widget(WidgetPress),
    /// 選單畫面的畫布手勢，狀態在 `TouchTranslator::menu`。
    Menu,
    /// 戰場地圖區，狀態在 `TouchTranslator::map`。
    Map,
    Press {
        hit: HitArea,
        act: PressAct,
        long_done: bool,
    },
    Slider {
        zone: Rect,
        track: SliderTrack,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pointer {
    pub id: u64,
    pub start: (f64, f64),
    pub pos: (f64, f64),
    pub start_ms: u64,
    /// 建立時的歸零代數。與目前代數不同表示已被強制歸零。
    pub epoch: u32,
    pub cap: Capture,
}

/// 快照中翻譯層每次都要用到的部分。
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Cache {
    pub battle: BattleSnapshot,
    pub text: Option<TextCapture>,
    pub shortcuts: Vec<Shortcut>,
    /// 遊戲自己的可點區，浮動元件不蓋住它們。世界地圖整塊的可點區（`NO_SNAP`）除外。
    pub game_zones: Vec<Rect>,
    pub rects: BattleRects,
    pub map_view: Option<Rect>,
}

impl Cache {
    fn from_snapshot(snap: &TouchSnapshot) -> Cache {
        let mut rects = BattleRects::default();
        let mut map_view = None;
        for z in &snap.zones {
            match z.kind {
                ZoneKind::AgentSlot(n) if n < 4 => rects.agent_slots[n as usize] = Some(z.rect),
                ZoneKind::IpaBar { agent, ipa } if agent < 4 && ipa < 3 => {
                    rects.ipa_bars[agent as usize][ipa as usize] = Some(z.rect)
                }
                ZoneKind::WeaponCell(i) if i < 8 => rects.weapon_cells[i as usize] = Some(z.rect),
                ZoneKind::MapView if map_view.is_none() => map_view = Some(z.rect),
                _ => {}
            }
        }
        Cache {
            battle: snap.battle.clone().unwrap_or_default(),
            text: snap.text_capture.clone(),
            shortcuts: build_shortcuts(snap),
            game_zones: snap.zones.iter().filter(|z| !z.flags.contains(ZoneFlags::NO_SNAP)).map(|z| z.rect).collect(),
            rects,
            map_view,
        }
    }
}

/// 情境快捷列：先列 `hotkeys`，再列帶 `PROMOTE`、且沒有被熱鍵指到的可點區（設計文件 5.1、9.5 節）。
/// 文字欄位有焦點時，字母熱鍵隱藏（4.3 節）。戰場沒有快捷列。
fn build_shortcuts(snap: &TouchSnapshot) -> Vec<Shortcut> {
    if snap.screen == ScreenId::Gameplay {
        return Vec::new();
    }
    let mut v = Vec::new();
    let text = snap.text_capture.is_some();
    for hk in &snap.hotkeys {
        if text && hk.key.letter_index().is_some() {
            continue;
        }
        let zone = hk.zone.and_then(|id| snap.zones.iter().find(|z| z.id == id)).map(|z| z.rect);
        v.push(Shortcut { action: ShortcutAction::Key(hk.key), label: hk.label.clone(), flags: hk.flags, zone });
    }
    for z in &snap.zones {
        if !z.flags.contains(ZoneFlags::PROMOTE) || snap.hotkeys.iter().any(|h| h.zone == Some(z.id)) {
            continue;
        }
        let (x, y) = z.rect.center();
        v.push(Shortcut {
            action: ShortcutAction::Click { x, y },
            label: z.label.clone().unwrap_or_default(),
            flags: ZoneFlags(z.flags.0 & !ZoneFlags::PROMOTE.0),
            zone: Some(z.rect),
        });
    }
    v
}

const DIGITS: [KeyCode; 4] = [KeyCode::Key1, KeyCode::Key2, KeyCode::Key3, KeyCode::Key4];

/// 觸控翻譯層。不碰視窗系統，時間由外部傳入。
///
/// 每個 `on_*` 先比對快照（畫面代號改變就強制歸零），再處理到期的計時（長按、按住重複、節流中的移動），
/// 最後處理事件本身。平台層每幀至少呼叫一次 [`Self::on_tick`]。
pub struct TouchTranslator {
    settings: TouchSettings,
    window: (u32, u32),
    insets: Insets,
    dp_scale: f32,
    pub(crate) vp: Viewport,
    pub(crate) now: u64,
    pub(crate) mode: OverlayMode,
    pub(crate) pointers: Vec<Pointer>,
    pub(crate) epoch: u32,

    // 送進引擎的狀態。
    pub(crate) cursor: (i32, i32),
    pub(crate) cursor_valid: bool,
    pub(crate) buttons: u8,
    mods: KeyMods,
    pub(crate) last_motion_ms: Option<u64>,
    pub(crate) pending_abs: Option<(i32, i32)>,

    pub(crate) menu: Option<MenuGesture>,

    pub(crate) map: crate::battle::MapState,
    pub(crate) fire: FireMode,
    pub(crate) queue_on: bool,
    pub(crate) queue_seq: u32,
    pub(crate) muted: Vec<u64>,
    /// 最後瞄準點。
    pub(crate) aim: (i32, i32),
    pub(crate) panel: Option<PanelKind>,
    pub(crate) ipa_agent: u8,
    pub(crate) sys_page: SysPage,
    pub(crate) paused_by_menu: bool,

    screen: Option<ScreenId>,
    had_text: bool,
    /// 已問過是否接續自動存檔。每次程式啟動只問一次。
    resume_asked: bool,
    /// 最近一次快照的遊戲語言，選覆蓋層自己的文字。
    lang: Lang,
    pub(crate) cache: Cache,
    frame: OverlayFrame,
    pub(crate) markers: Vec<Marker>,
    requests: Vec<PlatformRequest>,
    next_request: u32,
    charset: Option<Box<dyn Fn(char) -> bool>>,
}

impl TouchTranslator {
    pub fn new(settings: TouchSettings) -> TouchTranslator {
        let vp = Viewport::new((1, 1), Insets::default(), 1.0, (640, 400));
        TouchTranslator {
            settings,
            window: (1, 1),
            insets: Insets::default(),
            dp_scale: 1.0,
            vp,
            now: 0,
            mode: OverlayMode::Normal,
            pointers: Vec::new(),
            epoch: 0,
            cursor: (0, 0),
            cursor_valid: false,
            buttons: 0,
            mods: KeyMods::NONE,
            last_motion_ms: None,
            pending_abs: None,
            menu: None,
            map: crate::battle::MapState::Idle,
            fire: FireMode::Off,
            queue_on: false,
            queue_seq: 0,
            muted: Vec::new(),
            aim: (0, 0),
            panel: None,
            ipa_agent: 0,
            sys_page: SysPage::Root,
            paused_by_menu: false,
            screen: None,
            had_text: false,
            resume_asked: false,
            lang: Lang::ChineseTc,
            cache: Cache::default(),
            frame: OverlayFrame::default(),
            markers: Vec::new(),
            requests: Vec::new(),
            next_request: 0,
            charset: None,
        }
    }

    pub fn settings(&self) -> &TouchSettings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: TouchSettings) {
        self.settings = settings;
        self.rebuild_frame();
    }

    /// 視窗大小、安全區、密度改變時呼叫。`canvas` 之後以快照的 `canvas` 為準。
    pub fn set_viewport(&mut self, window_px: (u32, u32), insets_px: Insets, dp_scale: f32, canvas: (u16, u16)) {
        self.window = window_px;
        self.insets = insets_px;
        self.dp_scale = dp_scale;
        self.vp = Viewport::new(window_px, insets_px, dp_scale, canvas);
        self.rebuild_frame();
    }

    pub fn viewport(&self) -> &Viewport {
        &self.vp
    }

    pub fn mode(&self) -> OverlayMode {
        self.mode
    }

    /// 字型可顯示的字。設定後，文字輸入結果中不在字集內的字會被略過並要求顯示 Toast（設計文件 7 節第 5 步）。
    pub fn set_charset_filter(&mut self, f: Box<dyn Fn(char) -> bool>) {
        self.charset = Some(f);
    }

    /// 給繪製用：元件矩形、狀態、標記。
    pub fn overlay(&self) -> &OverlayFrame {
        &self.frame
    }

    /// 取出待辦的平台請求（震動、輸入對話框、Toast）。
    pub fn take_requests(&mut self) -> Vec<PlatformRequest> {
        std::mem::take(&mut self.requests)
    }

    pub fn on_touch(&mut self, ev: TouchEvent, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        // 節流中的移動不在這裡送：這筆事件若是同一指的移動，會直接帶出更新的位置。
        self.begin_with(now_ms, snap, out, false);
        let pos = (ev.x, ev.y);
        match ev.phase {
            TouchPhase::Started => {
                if let Some(i) = self.pointers.iter().position(|p| p.id == ev.id) {
                    // 漏掉結束事件的同一代號：先當作取消。
                    let p = self.pointers.remove(i);
                    if p.epoch == self.epoch {
                        self.pointer_end(p, true, snap, out);
                    }
                }
                let cap = self.touch_start(ev.id, pos, snap, out);
                self.pointers.push(Pointer { id: ev.id, start: pos, pos, start_ms: now_ms, epoch: self.epoch, cap });
            }
            TouchPhase::Moved => {
                if let Some(i) = self.pointers.iter().position(|p| p.id == ev.id) {
                    let mut p = self.pointers.remove(i);
                    p.pos = pos;
                    if p.epoch == self.epoch {
                        self.pointer_move(&mut p, snap, out);
                    }
                    let at = i.min(self.pointers.len());
                    self.pointers.insert(at, p);
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if let Some(i) = self.pointers.iter().position(|p| p.id == ev.id) {
                    let mut p = self.pointers.remove(i);
                    p.pos = pos;
                    self.muted.retain(|&m| m != p.id);
                    if p.epoch == self.epoch {
                        self.pointer_end(p, ev.phase == TouchPhase::Cancelled, snap, out);
                    }
                }
            }
        }
        self.rebuild_frame();
    }

    /// 每幀呼叫：處理長按、按住重複、節流中的移動、標記到期。
    pub fn on_tick(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        self.begin(now_ms, snap, out);
        self.rebuild_frame();
    }

    /// Android 返回（設計文件 5.1、6.3、9.5 節）。
    pub fn on_back(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        self.begin(now_ms, snap, out);
        self.back(snap, out);
        self.rebuild_frame();
    }

    /// 輸入對話框的結果。`None` 是取消（設計文件 7 節）。
    ///
    /// 送出 `Key(End)`、`Key(Backspace)` 重複舊字數次、每個字一個 `Text`。
    /// 控制字元略過；字集外的字略過並要求 Toast；從超過 `max_bytes`（UTF-8 位元組）的那個字起截掉（0 表示不限）。
    /// `Some("")` 視為清空欄位。快照已沒有文字焦點時不送。
    pub fn on_text_result(&mut self, text: Option<String>, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let now = self.now;
        self.begin(now, snap, out);
        if self.mode == OverlayMode::TextPrompt {
            self.mode = OverlayMode::Normal;
        }
        if let (Some(s), Some(tc)) = (text, snap.text_capture.as_ref()) {
            let old = tc.text.chars().count();
            let mut dropped = 0usize;
            let mut chars: Vec<char> = Vec::new();
            for c in s.chars().filter(|c| !c.is_control()) {
                if self.charset.as_ref().is_some_and(|f| !f(c)) {
                    dropped += 1;
                } else {
                    chars.push(c);
                }
            }
            if tc.max_bytes > 0 {
                let mut used = 0usize;
                let fit = chars.iter().take_while(|c| {
                    used += c.len_utf8();
                    used <= tc.max_bytes as usize
                });
                let n = fit.count();
                chars.truncate(n);
            }
            self.key(KeyCode::End, out);
            for _ in 0..old {
                self.key(KeyCode::Backspace, out);
            }
            for ch in chars {
                out.push(EngineInput::Text { ch });
            }
            if dropped > 0 {
                self.requests.push(PlatformRequest::Toast { dropped });
            }
        }
        self.rebuild_frame();
    }

    /// 強制歸零（設計文件 9.8 節）：按住中的右鍵、中鍵依序放開（另放開左鍵，維持按下與放開成對），
    /// 送 `Mods(空)`，地圖手勢回 Idle，開火模式回 Off。當時按著的手指之後都不再產生事件。
    /// 接續鈕不解除（6.1 節）。
    pub fn force_reset(&mut self, out: &mut Vec<EngineInput>) {
        self.force_reset_inner(out);
        self.rebuild_frame();
    }

    /// 視窗銷毀（winit `Suspended`）：強制歸零；戰場中遊戲未暫停時送 P（設計文件 8.3 節）。
    pub fn on_suspend(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        self.begin(now_ms, snap, out);
        self.force_reset_inner(out);
        if snap.screen == ScreenId::Gameplay && !self.paused_by_menu && !self.cache.battle.paused {
            self.key(KeyCode::P, out);
            self.paused_by_menu = true;
        }
        self.mode = OverlayMode::Suspended;
        self.rebuild_frame();
    }

    /// 視窗重建（winit `Resumed`）：戰場中顯示系統選單，維持暫停，由玩家按繼續。
    pub fn on_resume(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        self.begin(now_ms, snap, out);
        if self.mode == OverlayMode::Suspended {
            if snap.screen == ScreenId::Gameplay {
                self.open_system_menu(SysPage::Root, out);
            } else {
                self.mode = OverlayMode::Normal;
            }
        }
        self.rebuild_frame();
    }

    /// 失去焦點但視窗還在（winit `Focused(false)`）：戰場中開系統選單，未暫停時送 P。
    pub fn on_focus_lost(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        self.begin(now_ms, snap, out);
        if snap.screen == ScreenId::Gameplay && self.mode == OverlayMode::Normal {
            self.open_system_menu(SysPage::Root, out);
        }
        self.rebuild_frame();
    }

    // ---------------------------------------------------------------------------------------------
    // 快照與計時

    fn begin(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        self.begin_with(now_ms, snap, out, true);
    }

    fn begin_with(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>, flush: bool) {
        self.now = now_ms.max(self.now);
        self.sync(snap, out);
        if self.mode != OverlayMode::Suspended {
            self.advance(snap, out, flush);
        }
    }

    fn sync(&mut self, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        if snap.canvas != self.vp.canvas {
            self.vp = Viewport::new(self.window, self.insets, self.dp_scale, snap.canvas);
        }
        if let Some(prev) = self.screen
            && prev != snap.screen
        {
            self.force_reset_inner(out);
            if matches!(self.mode, OverlayMode::Panel | OverlayMode::SystemMenu) {
                self.mode = OverlayMode::Normal;
            }
            self.panel = None;
            self.sys_page = SysPage::Root;
            self.paused_by_menu = false;
            if prev == ScreenId::Gameplay {
                self.queue_on = false;
                self.queue_seq = 0;
            }
            self.markers.clear();
            self.cursor_valid = false;
            self.last_motion_ms = None;
        }
        self.screen = Some(snap.screen);
        self.cache = Cache::from_snapshot(snap);
        self.lang = snap.lang;
        let has_text = snap.text_capture.is_some();
        if has_text && !self.had_text && snap.screen == ScreenId::Conf && self.mode == OverlayMode::Normal {
            // 公司設定的命名子面板：進入時自動開輸入對話框（設計文件 7 節第 2 步）。
            self.open_prompt(out);
        }
        self.had_text = has_text;
        if snap.resume_offer && !self.resume_asked && snap.screen == ScreenId::Main && self.mode == OverlayMode::Normal
        {
            // 冷啟動時有較新的自動存檔：主選單第一次出現時詢問（設計文件 8.3 節）。
            self.resume_asked = true;
            self.open_system_menu(SysPage::ConfirmResume, out);
        }
    }

    fn advance(&mut self, snap: &TouchSnapshot, out: &mut Vec<EngineInput>, flush: bool) {
        let mut ps = std::mem::take(&mut self.pointers);
        for p in ps.iter_mut() {
            if p.epoch == self.epoch {
                self.pointer_timer(p, snap, out);
            }
        }
        ps.append(&mut self.pointers);
        self.pointers = ps;
        self.menu_timer(snap, out);
        self.map_timer(snap, out);
        if flush && self.motion_allowed() {
            self.flush_motion(out);
            self.pan_flush(false, out);
        }
        let now = self.now;
        self.markers.retain(|m| m.expires_ms > now);
    }

    // ---------------------------------------------------------------------------------------------
    // 觸控路由

    fn touch_start(&mut self, id: u64, pos: (f64, f64), snap: &TouchSnapshot, out: &mut Vec<EngineInput>) -> Capture {
        if matches!(self.mode, OverlayMode::Suspended | OverlayMode::TextPrompt) {
            return Capture::Dead;
        }
        let guarded = self.vp.in_edge_guard(pos);
        match self.mode {
            OverlayMode::SystemMenu | OverlayMode::Panel if guarded => Capture::Dead,
            OverlayMode::SystemMenu => self.sys_press(pos),
            OverlayMode::Panel => self.panel_press(pos, out),
            _ => {
                // 覆蓋層元件優先於邊緣保護：停靠欄與浮動元件離可用矩形邊緣只有 8 dp，與 16 dp 的保護帶重疊。
                // 從邊緣滑入的手指離開元件後放開，元件不動作（開火鈕見 widget_end）。
                if let Some((kind, rect)) = self.widget_at(pos) {
                    return self.widget_press(kind, rect, snap, out);
                }
                if guarded {
                    return Capture::Dead;
                }
                let l = self.vp.to_logical(pos);
                if !self.vp.in_canvas(l) {
                    return Capture::Dead;
                }
                if snap.screen == ScreenId::Gameplay {
                    self.battle_press(id, pos, snap, out)
                } else {
                    self.menu_press(id, pos, snap, out)
                }
            }
        }
    }

    fn pointer_move(&mut self, p: &mut Pointer, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        if self.muted.contains(&p.id) {
            return;
        }
        match &mut p.cap {
            Capture::Dead | Capture::Press { .. } => {}
            Capture::Widget(wp) => {
                wp.inside = hit_widget(wp, p.pos);
                if !wp.inside {
                    wp.next_repeat = None;
                }
            }
            Capture::Menu => self.menu_move(p.id, p.pos, snap, out),
            Capture::Map => self.map_move(p.id, p.pos, snap, out),
            Capture::Slider { zone, track } => {
                let b = self.slider_point(*zone, *track, p.pos);
                self.move_throttled(b, out);
            }
        }
    }

    fn pointer_end(&mut self, p: Pointer, cancel: bool, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        match p.cap {
            Capture::Dead => {}
            Capture::Widget(wp) => self.widget_end(wp, p.pos, cancel, snap, out),
            Capture::Menu => self.menu_end(p.id, p.pos, cancel, snap, out),
            Capture::Map => self.map_end(p.id, p.pos, cancel, snap, out),
            Capture::Press { hit, act, long_done } => {
                if !cancel && !long_done {
                    self.press_action(hit, act, p.pos, snap, out);
                }
            }
            Capture::Slider { zone, track } => {
                if cancel {
                    self.pending_abs = None;
                    let c = self.cursor;
                    self.mouse_up(MouseButton::Left, c, out);
                } else {
                    let b = self.slider_point(zone, track, p.pos);
                    if b != self.cursor || self.pending_abs.is_some() {
                        self.pending_abs = None;
                        self.emit_move(b, out);
                    }
                    self.mouse_up(MouseButton::Left, b, out);
                }
            }
        }
    }

    fn pointer_timer(&mut self, p: &mut Pointer, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        let now = self.now;
        let still = self.vp.dist_dp(p.start, p.pos) < TOUCH_SLOP_DP;
        let held = now.saturating_sub(p.start_ms);
        match &mut p.cap {
            Capture::Widget(wp) => self.widget_timer(wp, p.start_ms, still, snap, out),
            Capture::Press { hit, act, long_done } if !*long_done && still && held >= UI_LONG_PRESS_MS => {
                let inside = self.hit_area(*hit, p.pos);
                match *act {
                    PressAct::Slot(c) if inside => {
                        *long_done = true;
                        self.ctrl_click(MouseButton::Left, c, out);
                        self.haptic(HapticKind::LongPress);
                    }
                    PressAct::Weapon { i, .. } if inside => {
                        *long_done = true;
                        self.haptic(HapticKind::LongPress);
                        self.open_panel(PanelKind::WeaponActions(i), out);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------------
    // 覆蓋層元件

    fn widget_at(&self, pos: (f64, f64)) -> Option<(WidgetKind, PxRect)> {
        self.frame.widgets.iter().rev().find(|w| w.enabled && hit(w.shape, &w.rect, pos)).map(|w| (w.kind, w.rect))
    }

    fn widget_press(
        &mut self,
        kind: WidgetKind,
        rect: PxRect,
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) -> Capture {
        let mut wp = WidgetPress {
            kind,
            shortcut: None,
            rect,
            inside: true,
            long_done: false,
            next_repeat: None,
            repeating: false,
            ctrl_started: false,
        };
        match kind {
            WidgetKind::Fire => self.fire_press(snap, out),
            WidgetKind::Shortcut(i) => {
                let s = self.frame.shortcuts.get(i as usize).cloned();
                if let Some(s) = &s
                    && s.flags.contains(ZoneFlags::REPEAT)
                {
                    // 按住重複：首次立即送（設計文件 9.5 節）。
                    self.send_shortcut(s, false, out);
                    wp.next_repeat = Some(self.now + REPEAT_DELAY_MS);
                    wp.repeating = true;
                }
                wp.shortcut = s;
            }
            _ => {}
        }
        Capture::Widget(wp)
    }

    fn widget_timer(
        &mut self,
        wp: &mut WidgetPress,
        start_ms: u64,
        still: bool,
        _snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) {
        let now = self.now;
        if wp.repeating {
            let Some(s) = wp.shortcut.clone() else { return };
            let ctrl_variant = s.flags.contains(ZoneFlags::CTRL_VARIANT);
            while let Some(t) = wp.next_repeat
                && t <= now
            {
                let ctrl = ctrl_variant && t - start_ms >= UI_LONG_PRESS_MS;
                if ctrl && !wp.ctrl_started {
                    wp.ctrl_started = true;
                    self.haptic(HapticKind::LongPress);
                }
                self.send_shortcut(&s, ctrl, out);
                wp.next_repeat = Some(t + REPEAT_INTERVAL_MS);
            }
            return;
        }
        if wp.long_done || !wp.inside || !still || now.saturating_sub(start_ms) < UI_LONG_PRESS_MS {
            return;
        }
        match wp.kind {
            WidgetKind::Agent(n) => {
                wp.long_done = true;
                self.ctrl_key(DIGITS[n as usize & 3], out);
                self.haptic(HapticKind::LongPress);
            }
            WidgetKind::Shortcut(_) => {
                if let Some(s) = wp.shortcut.clone()
                    && s.flags.contains(ZoneFlags::CTRL_VARIANT)
                {
                    wp.long_done = true;
                    self.send_shortcut(&s, true, out);
                    self.haptic(HapticKind::LongPress);
                }
            }
            _ => {}
        }
    }

    fn widget_end(
        &mut self,
        wp: WidgetPress,
        pos: (f64, f64),
        cancel: bool,
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) {
        if wp.kind == WidgetKind::Fire {
            // 在鈕外放開不算短按，不鎖定：從螢幕邊緣滑過開火鈕的系統手勢不該切換鎖定。
            self.fire_release(cancel || !hit_widget(&wp, pos), out);
            return;
        }
        if cancel || wp.long_done || wp.repeating || !hit_widget(&wp, pos) {
            return;
        }
        match wp.kind {
            WidgetKind::System => self.open_system_menu(SysPage::Root, out),
            WidgetKind::Back => self.back(snap, out),
            WidgetKind::Input => self.open_prompt(out),
            WidgetKind::Shortcut(_) => {
                if let Some(s) = &wp.shortcut {
                    self.send_shortcut(s, false, out);
                }
            }
            WidgetKind::Agent(n) => self.key(DIGITS[n as usize & 3], out),
            WidgetKind::SelectAll => self.key(KeyCode::Key0, out),
            WidgetKind::Ipa => self.open_panel(PanelKind::Ipa, out),
            WidgetKind::Weapons => self.open_panel(PanelKind::Weapons, out),
            WidgetKind::Pause => self.key(KeyCode::P, out),
            WidgetKind::Queue => {
                self.queue_on = !self.queue_on;
                if !self.queue_on {
                    self.queue_seq = 0;
                }
            }
            WidgetKind::Continue => {
                // C++ 的 handleUnMappedKey 在暫停中吞掉 Space；先恢復再送。
                if self.cache.battle.paused {
                    self.key(KeyCode::P, out);
                }
                self.key(KeyCode::Space, out);
            }
            WidgetKind::Fire => {}
        }
    }

    pub(crate) fn send_shortcut(&mut self, s: &Shortcut, ctrl: bool, out: &mut Vec<EngineInput>) {
        match (s.action, ctrl) {
            (ShortcutAction::Key(k), false) => self.key(k, out),
            (ShortcutAction::Key(k), true) => self.ctrl_key(k, out),
            (ShortcutAction::Click { x, y }, false) => self.click(MouseButton::Left, (x, y), out),
            (ShortcutAction::Click { x, y }, true) => self.ctrl_click(MouseButton::Left, (x, y), out),
        }
    }

    // ---------------------------------------------------------------------------------------------
    // 點按、滑桿

    fn hit_area(&self, hit: HitArea, pos: (f64, f64)) -> bool {
        match hit {
            HitArea::Canvas(r) => r.contains(self.vp.to_logical(pos)),
            HitArea::Px(r) => r.contains(pos),
        }
    }

    fn press_action(
        &mut self,
        hit: HitArea,
        act: PressAct,
        pos: (f64, f64),
        snap: &TouchSnapshot,
        out: &mut Vec<EngineInput>,
    ) {
        if let PressAct::Minimap(r) = act {
            let p = r.clamp(self.vp.to_logical(pos));
            self.click(MouseButton::Left, p, out);
            return;
        }
        if !self.hit_area(hit, pos) {
            return;
        }
        match act {
            PressAct::Click(p) | PressAct::Slot(p) => self.click(MouseButton::Left, p, out),
            PressAct::Weapon { center, in_panel, .. } => {
                self.click(MouseButton::Left, center, out);
                if in_panel {
                    self.close_panel(out);
                }
            }
            PressAct::IpaAgent(n) => self.ipa_agent = n,
            PressAct::IpaFull => self.ipa_full(out),
            PressAct::Close => self.close_panel(out),
            PressAct::UseAll(c) => {
                self.ctrl_click(MouseButton::Left, c, out);
                self.close_panel(out);
            }
            PressAct::Drop(c) => {
                self.click(MouseButton::Right, c, out);
                self.close_panel(out);
            }
            PressAct::Sys(a) => self.sys_action(a, snap, out),
            PressAct::Minimap(_) => {}
        }
    }

    /// IPA 滑桿的點：`b = (rect.x + round(f × rect.w), rect.y + rect.h / 2)`（設計文件 9.6 節）。
    pub(crate) fn slider_point(&self, zone: Rect, track: SliderTrack, pos: (f64, f64)) -> (i32, i32) {
        let f = match track {
            SliderTrack::Canvas => (self.vp.to_logical_f(pos).0 - zone.x as f64) / zone.w.max(1) as f64,
            SliderTrack::Row(r) => (pos.0 - r.x) / r.w.max(1.0),
        }
        .clamp(0.0, 1.0);
        (zone.x + (f * zone.w as f64).round() as i32, zone.y + zone.h / 2)
    }

    /// IPA 滑桿按下：`Move(b)`、`MouseDown(Left, b)`。
    pub(crate) fn slider_press(
        &mut self,
        zone: Rect,
        track: SliderTrack,
        pos: (f64, f64),
        out: &mut Vec<EngineInput>,
    ) -> Capture {
        let b = self.slider_point(zone, track, pos);
        self.pending_abs = None;
        self.emit_move(b, out);
        self.mouse_down(MouseButton::Left, b, out);
        Capture::Slider { zone, track }
    }

    /// IPA 全開：三條各送 `Click(Left, (rect.x + rect.w, rect.y + rect.h / 2))`。
    fn ipa_full(&mut self, out: &mut Vec<EngineInput>) {
        let a = self.ipa_agent as usize & 3;
        for ipa in 0..3 {
            if let Some(r) = self.cache.rects.ipa_bars[a][ipa] {
                self.click(MouseButton::Left, (r.x + r.w, r.y + r.h / 2), out);
            }
        }
    }

    // ---------------------------------------------------------------------------------------------
    // 放大面板

    pub(crate) fn open_panel(&mut self, kind: PanelKind, out: &mut Vec<EngineInput>) {
        self.force_reset_inner(out);
        if kind == PanelKind::Ipa {
            let b = &self.cache.battle;
            let pick = |m: u8| (0..4u8).find(|n| m & (1 << n) != 0);
            self.ipa_agent = pick(b.selected & b.alive).or_else(|| pick(b.alive)).unwrap_or(0);
        }
        self.panel = Some(kind);
        self.mode = OverlayMode::Panel;
    }

    pub(crate) fn close_panel(&mut self, out: &mut Vec<EngineInput>) {
        self.force_reset_inner(out);
        self.panel = None;
        if self.mode == OverlayMode::Panel {
            self.mode = OverlayMode::Normal;
        }
    }

    fn panel_press(&mut self, pos: (f64, f64), out: &mut Vec<EngineInput>) -> Capture {
        let Some(view) = self.frame.panel.clone() else {
            self.close_panel(out);
            return Capture::Dead;
        };
        let Some(item) = view.items.iter().find(|it| it.rect.contains(pos)) else {
            if !view.rect.contains(pos) {
                // 點面板外，含開啟它的按鈕：關閉。
                self.close_panel(out);
            }
            return Capture::Dead;
        };
        let hit = HitArea::Px(item.rect);
        let r = &self.cache.rects;
        let press = |act| Capture::Press { hit, act, long_done: false };
        match item.kind {
            PanelItemKind::IpaSlider(i) => match r.ipa_bars[self.ipa_agent as usize & 3][i as usize & 3] {
                Some(zone) => self.slider_press(zone, SliderTrack::Row(item.rect), pos, out),
                None => Capture::Dead,
            },
            PanelItemKind::WeaponCell(i) => match r.weapon_cells[i as usize & 7] {
                Some(z) => press(PressAct::Weapon { i, center: z.center(), in_panel: true }),
                None => Capture::Dead,
            },
            PanelItemKind::IpaAgent(n) => press(PressAct::IpaAgent(n)),
            PanelItemKind::IpaFull => press(PressAct::IpaFull),
            PanelItemKind::Close => press(PressAct::Close),
            PanelItemKind::UseAll | PanelItemKind::Drop => {
                let PanelKind::WeaponActions(cell) = view.kind else { return Capture::Dead };
                match r.weapon_cells[cell as usize & 7] {
                    Some(z) if item.kind == PanelItemKind::UseAll => press(PressAct::UseAll(z.center())),
                    Some(z) => press(PressAct::Drop(z.center())),
                    None => Capture::Dead,
                }
            }
        }
    }

    // ---------------------------------------------------------------------------------------------
    // 系統選單、返回、文字輸入

    pub(crate) fn open_system_menu(&mut self, page: SysPage, out: &mut Vec<EngineInput>) {
        self.force_reset_inner(out);
        self.mode = OverlayMode::SystemMenu;
        self.sys_page = page;
        if self.screen == Some(ScreenId::Gameplay) && !self.paused_by_menu && !self.cache.battle.paused {
            self.key(KeyCode::P, out);
            self.paused_by_menu = true;
        }
    }

    fn close_system_menu(&mut self, out: &mut Vec<EngineInput>) {
        if self.paused_by_menu {
            self.key(KeyCode::P, out);
            self.paused_by_menu = false;
        }
        self.mode = OverlayMode::Normal;
        self.sys_page = SysPage::Root;
    }

    fn sys_press(&mut self, pos: (f64, f64)) -> Capture {
        let Some(view) = &self.frame.system_menu else { return Capture::Dead };
        match view.items.iter().find(|it| it.rect.contains(pos)) {
            Some(it) => Capture::Press { hit: HitArea::Px(it.rect), act: PressAct::Sys(it.action), long_done: false },
            None => Capture::Dead,
        }
    }

    /// 戰場中暫停時，C++ `GameplayMenu::handleUnMappedKey` 除了 P 以外的鍵都吞掉，
    /// 所以音效鍵、Esc、Ctrl+D 要先送 P 恢復。
    fn engine_paused(&self) -> bool {
        self.screen == Some(ScreenId::Gameplay) && (self.paused_by_menu || self.cache.battle.paused)
    }

    /// 音效類按鍵。戰場暫停中以 `P … P` 包住，送完維持暫停。
    fn sound_key(&mut self, key: KeyCode, shift: bool, out: &mut Vec<EngineInput>) {
        let wrap = self.engine_paused();
        if wrap {
            self.key(KeyCode::P, out);
        }
        if shift {
            self.set_mods(KeyMods::SHIFT, out);
            self.key(key, out);
            self.set_mods(KeyMods::NONE, out);
        } else {
            self.key(key, out);
        }
        if wrap {
            self.key(KeyCode::P, out);
        }
    }

    fn sys_action(&mut self, a: SysAction, _snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        match (self.sys_page, a) {
            (_, SysAction::Resume) => self.close_system_menu(out),
            (_, SysAction::ToggleSound) => self.sound_key(KeyCode::F10, false, out),
            (_, SysAction::ToggleMusic) => self.sound_key(KeyCode::F9, false, out),
            (_, SysAction::SoundUp) => self.sound_key(KeyCode::Plus, false, out),
            (_, SysAction::SoundDown) => self.sound_key(KeyCode::Minus, false, out),
            (_, SysAction::MusicUp) => self.sound_key(KeyCode::Plus, true, out),
            (_, SysAction::MusicDown) => self.sound_key(KeyCode::Minus, true, out),
            (_, SysAction::Abort) => self.sys_page = SysPage::ConfirmAbort,
            (_, SysAction::SelfDestruct) => self.sys_page = SysPage::ConfirmSelfDestruct,
            (SysPage::ConfirmAbort, SysAction::Confirm) => {
                if self.engine_paused() {
                    self.key(KeyCode::P, out);
                }
                self.key(KeyCode::Escape, out);
                self.paused_by_menu = false;
                self.mode = OverlayMode::Normal;
                self.sys_page = SysPage::Root;
            }
            (SysPage::ConfirmSelfDestruct, SysAction::Confirm) => {
                if self.engine_paused() {
                    self.key(KeyCode::P, out);
                }
                self.ctrl_key(KeyCode::D, out);
                self.paused_by_menu = false;
                self.mode = OverlayMode::Normal;
                self.sys_page = SysPage::Root;
            }
            (SysPage::ConfirmExit, SysAction::Confirm) => {
                self.mode = OverlayMode::Normal;
                self.sys_page = SysPage::Root;
                self.key(KeyCode::F5, out);
            }
            (SysPage::ConfirmExit, SysAction::Cancel) => self.close_system_menu(out),
            (SysPage::ConfirmResume, SysAction::Confirm) => {
                self.mode = OverlayMode::Normal;
                self.sys_page = SysPage::Root;
                out.push(EngineInput::App { cmd: app_cmd::RESUME_AUTO_SAVE });
            }
            (SysPage::ConfirmResume, SysAction::Cancel) => self.close_system_menu(out),
            (_, SysAction::Cancel) => self.sys_page = SysPage::Root,
            (SysPage::Root, SysAction::Confirm) => {}
        }
    }

    fn back(&mut self, snap: &TouchSnapshot, out: &mut Vec<EngineInput>) {
        match self.mode {
            OverlayMode::Suspended | OverlayMode::TextPrompt => {}
            OverlayMode::Panel => self.close_panel(out),
            OverlayMode::SystemMenu => match self.sys_page {
                SysPage::Root | SysPage::ConfirmExit | SysPage::ConfirmResume => self.close_system_menu(out),
                _ => self.sys_page = SysPage::Root,
            },
            OverlayMode::Normal => match snap.screen {
                // 戰場中返回不送 Esc：Esc 在戰場是放棄任務（設計文件 6.3 節）。
                ScreenId::Gameplay => self.open_system_menu(SysPage::Root, out),
                ScreenId::Main => self.open_system_menu(SysPage::ConfirmExit, out),
                _ => self.key(KeyCode::Escape, out),
            },
        }
    }

    fn open_prompt(&mut self, out: &mut Vec<EngineInput>) {
        let Some(tc) = self.cache.text.clone() else { return };
        self.force_reset_inner(out);
        self.mode = OverlayMode::TextPrompt;
        self.next_request = self.next_request.wrapping_add(1);
        self.requests.push(PlatformRequest::PromptText {
            request_id: self.next_request,
            title: tc.title,
            initial: tc.text,
            max_bytes: tc.max_bytes,
        });
    }

    pub(crate) fn haptic(&mut self, kind: HapticKind) {
        if self.settings.haptics {
            self.requests.push(PlatformRequest::Haptic(kind));
        }
    }

    // ---------------------------------------------------------------------------------------------
    // 事件序列（設計文件 9.4 節）

    /// `Move(p)`，立即送出。`buttons` 帶目前按住的鍵。
    pub(crate) fn emit_move(&mut self, p: (i32, i32), out: &mut Vec<EngineInput>) {
        out.push(EngineInput::MouseMotion { x: p.0, y: p.1, buttons: self.buttons });
        self.cursor = p;
        self.cursor_valid = true;
        self.last_motion_ms = Some(self.now);
    }

    pub(crate) fn motion_allowed(&self) -> bool {
        self.last_motion_ms.is_none_or(|t| self.now.saturating_sub(t) >= MOTION_MIN_INTERVAL_MS)
    }

    /// 受 [`MOTION_MIN_INTERVAL_MS`] 節流的 `Move(p)`。太快的移動先記下，下一次允許時送最新的位置。
    pub(crate) fn move_throttled(&mut self, p: (i32, i32), out: &mut Vec<EngineInput>) {
        if self.motion_allowed() {
            self.pending_abs = None;
            if !self.cursor_valid || self.cursor != p {
                self.emit_move(p, out);
            }
        } else {
            self.pending_abs = Some(p);
        }
    }

    pub(crate) fn flush_motion(&mut self, out: &mut Vec<EngineInput>) {
        if let Some(p) = self.pending_abs.take()
            && (!self.cursor_valid || self.cursor != p)
        {
            self.emit_move(p, out);
        }
    }

    /// 送節流中的移動，游標不在 `p` 才補 `Move(p)`。之後的按下就落在 `p`。
    pub(crate) fn ensure_cursor(&mut self, p: (i32, i32), out: &mut Vec<EngineInput>) {
        self.flush_motion(out);
        if !self.cursor_valid || self.cursor != p {
            self.emit_move(p, out);
        }
    }

    /// 任何 `MouseDown` 之前都先送 `Move` 到同一點（游標已在該點時不重送）。
    pub(crate) fn mouse_down(&mut self, b: MouseButton, p: (i32, i32), out: &mut Vec<EngineInput>) {
        self.ensure_cursor(p, out);
        out.push(EngineInput::MouseDown { x: p.0, y: p.1, button: b });
        self.buttons |= b.mask();
    }

    pub(crate) fn mouse_up(&mut self, b: MouseButton, p: (i32, i32), out: &mut Vec<EngineInput>) {
        out.push(EngineInput::MouseUp { x: p.0, y: p.1, button: b });
        self.buttons &= !b.mask();
    }

    /// `MouseDown(B, p)`、`MouseUp(B, p)`，游標不在 `p` 時先補 `Move(p)`。
    pub(crate) fn down_up(&mut self, b: MouseButton, p: (i32, i32), out: &mut Vec<EngineInput>) {
        self.mouse_down(b, p, out);
        self.mouse_up(b, p, out);
    }

    /// `Click(B, p)`：`Move(p)`、`MouseDown(B, p)`、`MouseUp(B, p)`。
    pub(crate) fn click(&mut self, b: MouseButton, p: (i32, i32), out: &mut Vec<EngineInput>) {
        self.pending_abs = None;
        self.emit_move(p, out);
        self.down_up(b, p, out);
    }

    /// `Key(k)`：`KeyDown(k)`、`KeyUp(k)`。
    pub(crate) fn key(&mut self, k: KeyCode, out: &mut Vec<EngineInput>) {
        out.push(EngineInput::KeyDown { key: k });
        out.push(EngineInput::KeyUp { key: k });
    }

    pub(crate) fn set_mods(&mut self, m: KeyMods, out: &mut Vec<EngineInput>) {
        out.push(EngineInput::Mods { mods: m });
        self.mods = m;
    }

    /// `Ctrl{ Key(k) }`。
    pub(crate) fn ctrl_key(&mut self, k: KeyCode, out: &mut Vec<EngineInput>) {
        self.set_mods(KeyMods::CTRL, out);
        self.key(k, out);
        self.set_mods(KeyMods::NONE, out);
    }

    /// `Ctrl{ Click(B, p) }`。
    pub(crate) fn ctrl_click(&mut self, b: MouseButton, p: (i32, i32), out: &mut Vec<EngineInput>) {
        self.set_mods(KeyMods::CTRL, out);
        self.click(b, p, out);
        self.set_mods(KeyMods::NONE, out);
    }

    pub(crate) fn force_reset_inner(&mut self, out: &mut Vec<EngineInput>) {
        self.pending_abs = None;
        let c = self.cursor;
        for (mask, b) in
            [(BTN_RIGHT, MouseButton::Right), (BTN_MIDDLE, MouseButton::Middle), (BTN_LEFT, MouseButton::Left)]
        {
            if self.buttons & mask != 0 {
                self.mouse_up(b, c, out);
            }
        }
        self.set_mods(KeyMods::NONE, out);
        self.map = crate::battle::MapState::Idle;
        self.fire = FireMode::Off;
        self.menu = None;
        self.muted.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    // ---------------------------------------------------------------------------------------------
    // 覆蓋層一幀

    fn rebuild_frame(&mut self) {
        let vp = self.vp;
        let battle = self.screen == Some(ScreenId::Gameplay);
        let map_area = match (battle, self.cache.map_view) {
            (true, Some(r)) => vp.logical_rect_to_px(r),
            _ => vp.canvas_rect,
        };
        let ctx = LayoutCtx {
            vp: &vp,
            swap_hands: self.settings.swap_hands,
            battle,
            ended: self.cache.battle.ended,
            text_input: self.cache.text.is_some(),
            shortcuts: &self.cache.shortcuts,
            game_zones: &self.cache.game_zones,
            map_area,
        };
        let specs = place_widgets(&ctx);
        let pressed: Vec<WidgetKind> = self
            .pointers
            .iter()
            .filter(|p| p.epoch == self.epoch)
            .filter_map(|p| match &p.cap {
                Capture::Widget(w) => Some(w.kind),
                _ => None,
            })
            .collect();
        let map_active = !matches!(self.map, crate::battle::MapState::Idle);
        let docked = vp.is_docked();
        let b = &self.cache.battle;
        let aiming = matches!(self.map, crate::battle::MapState::Aim { .. });
        let fire_state = match self.fire {
            FireMode::Off => FireState::Off,
            FireMode::Hold { .. } => FireState::Hold,
            FireMode::Latched => FireState::Latched,
        };
        let lang = self.lang;
        let tr = |t: text::OverlayText| t.get(lang);
        let widgets = specs
            .into_iter()
            .map(|s| {
                let is_pressed = pressed.contains(&s.kind);
                let (label, lit, enabled) = match s.kind {
                    WidgetKind::System => (text::SYSTEM_SYMBOL.to_string(), false, true),
                    WidgetKind::Back => (tr(text::BACK).into(), false, true),
                    WidgetKind::Input => (text::INPUT_SYMBOL.into(), false, true),
                    WidgetKind::Shortcut(i) => {
                        (self.cache.shortcuts.get(i as usize).map(|s| s.label.clone()).unwrap_or_default(), false, true)
                    }
                    WidgetKind::Agent(n) => (format!("{}", n + 1), b.selected & (1 << n) != 0, b.alive & (1 << n) != 0),
                    WidgetKind::SelectAll => (tr(text::SELECT_ALL).into(), false, true),
                    WidgetKind::Ipa => ("IPA".into(), self.panel == Some(PanelKind::Ipa), true),
                    WidgetKind::Pause => (tr(text::PAUSE).into(), b.paused, true),
                    WidgetKind::Weapons => (
                        tr(text::WEAPONS).into(),
                        matches!(self.panel, Some(PanelKind::Weapons | PanelKind::WeaponActions(_))),
                        true,
                    ),
                    WidgetKind::Queue => (tr(text::QUEUE).into(), self.queue_on, true),
                    WidgetKind::Fire => {
                        let label = if fire_state == FireState::Latched { tr(text::LOCK) } else { tr(text::FIRE) };
                        (label.into(), fire_state != FireState::Off || aiming, true)
                    }
                    WidgetKind::Continue => (tr(text::CONTINUE).into(), false, true),
                };
                let alpha = if docked {
                    1.0
                } else if is_pressed {
                    OVERLAY_ALPHA_PRESSED
                } else if map_active {
                    OVERLAY_ALPHA_FADED
                } else {
                    self.settings.float_alpha_idle
                };
                Widget { kind: s.kind, rect: s.rect, shape: s.shape, label, pressed: is_pressed, lit, enabled, alpha }
            })
            .collect();
        let f = &mut self.frame;
        f.mode = self.mode;
        f.docked = docked;
        f.usable = vp.usable;
        f.canvas_rect = vp.canvas_rect;
        f.widgets = widgets;
        f.shortcuts = self.cache.shortcuts.clone();
        f.markers = self.markers.clone();
        f.crosshair = if aiming { Some(vp.pixel_center_px(self.aim)) } else { None };
        f.magnifier = self.menu.as_ref().and_then(|g| g.magnifier());
        f.panel = self.panel.map(|k| panel_view(k, &vp, &self.cache.rects, self.ipa_agent, self.lang));
        f.system_menu =
            (self.mode == OverlayMode::SystemMenu).then(|| system_menu_view(self.sys_page, battle, &vp, self.lang));
        f.fire = fire_state;
        f.queue_on = self.queue_on;
    }
}

fn hit_widget(wp: &WidgetPress, pos: (f64, f64)) -> bool {
    // 形狀不影響「手指是否還在元件上」的判斷，用外接矩形即可。
    wp.rect.contains(pos)
}
