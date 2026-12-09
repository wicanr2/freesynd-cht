// SPDX-License-Identifier: GPL-3.0-or-later
//! 多指、取消、強制歸零、返回鍵、生命週期、設定，以及接到 `EngineEventConverter` 的整段序列。

use fs_engine::io::keys::{Key, key_mod};
use fs_engine::system::Event;

use super::*;
use crate::input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, EngineEventConverter};
use crate::overlay::{OverlayMode, PanelItemKind};
use crate::snapshot::HotKey;

use MouseButton::{Left, Middle, Right};

fn map_snap() -> TouchSnapshot {
    let mut s = menu_snap(ScreenId::Map);
    s.zones = vec![zone(1, Rect::new(200, 100, 200, 20), ZoneKind::Button, ZoneFlags::NONE)];
    s
}

/// 選單畫面：第一根落在畫布的手指負責整段手勢，其他手指忽略。
#[test]
fn menu_second_finger_is_ignored() {
    let mut r = Rig::phone(map_snap());
    r.down(1, (250, 110));
    assert!(r.down(2, (300, 300)).is_empty());
    r.at(20);
    assert!(r.mv(2, (310, 300)).is_empty());
    r.at(40);
    assert!(r.up(2, (310, 300)).is_empty());
    assert_eq!(r.up(1, (250, 110)), vec![md(Left, 250, 110), mu(Left, 250, 110)]);
    // 第一指放開後，下一根手指重新開始。
    r.at(100);
    assert_eq!(r.down(3, (260, 110)), vec![mv(260, 110, 0)]);
}

/// 選單畫面：一指在快捷鈕、一指在畫布，各自獨立。
#[test]
fn widget_and_canvas_fingers_are_independent() {
    let mut s = map_snap();
    s.hotkeys = vec![HotKey { key: KeyCode::F1, zone: None, label: "F1".into(), flags: ZoneFlags::NONE }];
    let mut r = Rig::phone(s);
    let sc = r.widget(WidgetKind::Shortcut(0));
    r.down_px(1, sc);
    assert_eq!(r.down(2, (250, 110)), vec![mv(250, 110, 0)]);
    r.at(50);
    assert_eq!(r.up_px(1, sc), key(KeyCode::F1));
    assert_eq!(r.up(2, (250, 110)), vec![md(Left, 250, 110), mu(Left, 250, 110)]);
}

/// 取消（`TouchPhase::Cancelled`）：選單不點擊；右鍵拖曳在起點放開右鍵。
#[test]
fn cancel_in_menus() {
    let mut r = Rig::phone(map_snap());
    r.down(1, (250, 110));
    r.at(50);
    let p = r.px((250, 110));
    assert!(r.cancel_px(1, p).is_empty());
    let mut s = menu_snap(ScreenId::Select);
    s.zones = vec![zone(3, Rect::new(366, 308, 32, 32), ZoneKind::WeaponCell(0), ZoneFlags::RIGHT_DRAG)];
    let mut r = Rig::phone(s);
    r.down(1, (370, 312));
    r.at(400);
    r.tick();
    r.at(420);
    r.mv(1, (100, 120));
    r.at(440);
    let p = r.px((100, 120));
    assert_eq!(r.cancel_px(1, p), vec![mu(Right, 370, 312)]);
    assert_eq!(r.t.buttons, 0);
}

/// 取消：戰場各狀態。點一下不送；捲動放開中鍵；開火放開右鍵；滑桿放開左鍵；開火鈕不鎖定。
#[test]
fn cancel_in_battle() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(50);
    let p = r.px((300, 200));
    assert!(r.cancel_px(1, p).is_empty());
    r.down(1, (300, 200));
    r.down(2, (400, 200));
    let q = r.px((400, 200));
    assert!(r.cancel_px(2, q).is_empty());
    assert_eq!(r.cancel_px(1, p), vec![mu(Middle, 300, 200)]);
    r.at(100);
    r.down(1, (300, 200));
    r.at(450);
    r.tick();
    r.at(460);
    r.mv(1, (320, 200));
    r.at(470);
    assert_eq!(r.cancel_px(1, (0.0, 0.0)), vec![mv(320, 200, BTN_RIGHT), mu(Right, 320, 200)], "取消點不當瞄準點");
    // 滑桿（平板直接拖 IPA 條）。
    let mut r = Rig::tablet(battle_snap());
    r.down_px(1, (72.0, 202.0));
    r.at(20);
    r.move_px(1, (240.0, 202.0));
    r.at(40);
    assert_eq!(r.cancel_px(1, (100.0, 202.0)), vec![mu(Left, 60, 53)]);
}

/// 同一代號重複按下（漏掉結束事件）：先把舊的當作取消。
#[test]
fn duplicate_start_cancels_previous() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.down(2, (400, 200));
    r.at(30);
    let v = r.down(1, (500, 300));
    assert!(v.is_empty(), "捲動還有第二指：不放開中鍵 {v:?}");
    assert_eq!(r.t.pointers.iter().filter(|p| p.id == 1).count(), 1);
    let mut r = Rig::phone(map_snap());
    r.down(1, (250, 110));
    r.at(20);
    assert_eq!(r.down(1, (260, 110)), vec![mv(260, 110, 0)], "舊手勢取消，不點擊");
}

/// 強制歸零：右鍵、中鍵、左鍵依序放開，最後 `Mods(空)`。
#[test]
fn force_reset_releases_in_order() {
    let mut r = Rig::phone(battle_snap());
    r.t.buttons = BTN_LEFT | BTN_MIDDLE | BTN_RIGHT;
    r.t.cursor = (200, 100);
    assert_eq!(r.reset(), vec![mu(Right, 200, 100), mu(Middle, 200, 100), mu(Left, 200, 100), mods(KeyMods::NONE)]);
    assert_eq!(r.t.buttons, 0);
    assert_eq!(r.reset(), vec![mods(KeyMods::NONE)], "再呼叫一次只剩 Mods(空)");
}

/// 強制歸零清掉清單精選、長按計時與按住重複。
#[test]
fn force_reset_cancels_menu_timers() {
    let mut s = menu_snap(ScreenId::Brief);
    s.zones = vec![zone(1, Rect::new(504, 220, 40, 40), ZoneKind::Raw, ZoneFlags::REPEAT)];
    s.hotkeys = vec![HotKey { key: KeyCode::Right, zone: None, label: "下頁".into(), flags: ZoneFlags::REPEAT }];
    let mut r = Rig::phone(s);
    r.down(1, (520, 240));
    let sc = r.widget(WidgetKind::Shortcut(0));
    r.down_px(2, sc);
    r.reset();
    r.at(1000);
    assert!(r.tick().is_empty());
    assert!(r.up(1, (520, 240)).is_empty());
    assert!(r.up_px(2, sc).is_empty());
    assert!(r.t.overlay().widgets.iter().all(|w| !w.pressed));
}

/// 返回鍵在各模式的去向（9.5 節第 12、13 列，6.3 節）。
#[test]
fn back_key_routing() {
    // 戰場：不送 Esc，開系統選單。
    let mut r = Rig::phone(battle_snap());
    let v = r.back();
    assert!(!v.contains(&EngineInput::KeyDown { key: KeyCode::Escape }));
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    // 戰場面板：關閉面板。
    let mut r = Rig::phone(battle_snap());
    r.tap_widget(9, WidgetKind::Weapons);
    assert_eq!(r.back(), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 選單畫面：Esc。返回前按住的手勢照常，返回不打斷。
    let mut r = Rig::phone(map_snap());
    r.down(1, (250, 110));
    assert_eq!(r.back(), key(KeyCode::Escape));
    r.at(30);
    assert_eq!(r.up(1, (250, 110)).len(), 2);
}

/// 失去焦點（視窗還在）：戰場開系統選單並暫停；選單畫面不動。
#[test]
fn focus_lost() {
    let mut r = Rig::phone(battle_snap());
    let mut out = Vec::new();
    r.t.on_focus_lost(0, &r.snap, &mut out);
    assert_eq!(out, cat(vec![vec![mods(KeyMods::NONE)], key(KeyCode::P)]));
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    let mut out = Vec::new();
    r.t.on_focus_lost(10, &r.snap, &mut out);
    assert!(out.is_empty(), "已開著：不重複");
    let mut r = Rig::phone(map_snap());
    let mut out = Vec::new();
    r.t.on_focus_lost(0, &r.snap, &mut out);
    assert!(out.is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

/// 震動關閉時不送 `Haptic`。
#[test]
fn haptics_setting() {
    let s = TouchSettings { haptics: false, ..Default::default() };
    let mut r = Rig::phone(battle_snap()).with_settings(s);
    r.down(1, (300, 200));
    r.at(350);
    assert_eq!(r.tick().len(), 2);
    assert!(r.requests().is_empty());
}

/// 快照的畫布大小改變時（例如 640×480 的選單），換算跟著改。
#[test]
fn canvas_change_from_snapshot() {
    let mut r = Rig::phone(map_snap());
    assert_eq!(r.t.viewport().canvas, (640, 400));
    let mut s = map_snap();
    s.canvas = (640, 480);
    r.set_snap(s);
    let vp = *r.t.viewport();
    assert_eq!(vp.canvas, (640, 480));
    assert!((vp.scale_px - 1.5).abs() < 1e-9);
    assert_eq!(r.down(1, (250, 110)), vec![mv(250, 110, 0)]);
    // 轉向後重設視窗。
    r.t.set_viewport((720, 1600), Insets::default(), 2.0, (640, 480));
    assert!(!r.t.overlay().docked);
    assert!((r.t.viewport().scale_px - 1.125).abs() < 1e-9);
}

/// 整段序列接到 `EngineEventConverter`：接續開時點地圖，引擎看到的修飾鍵與 Ctrl 放開事件。
#[test]
fn queue_tap_through_converter() {
    let mut r = Rig::phone(battle_snap());
    r.tap_widget(9, WidgetKind::Queue);
    r.down(1, (300, 200));
    r.at(50);
    let v = r.up(1, (300, 200));
    let mut conv = EngineEventConverter::new(640, 400);
    let mut ev = Vec::new();
    conv.convert_all(&v, &mut ev);
    let c = key_mod::LCTRL;
    assert_eq!(
        ev,
        vec![
            Event::MouseMotion { x: 300, y: 200, state: 0, key_mods: c },
            Event::MouseDown { x: 300, y: 200, button: 1, key_mods: c },
            Event::MouseUp { x: 300, y: 200, button: 1, key_mods: c },
            Event::KeyUp { key: Key::code(KeyCode::Ctrl), key_mods: 0 },
        ]
    );
    assert_eq!(conv.key_mods(), 0);
}

/// 整段序列接到 `EngineEventConverter`：捲動時引擎收到中鍵按住的相對移動，`last_rel_delta` 是位移。
#[test]
fn pan_through_converter() {
    let mut r = Rig::phone(battle_snap());
    let mut conv = EngineEventConverter::new(640, 400);
    let mut ev = Vec::new();
    let p0 = r.px((300, 200));
    conv.convert_all(&r.down_px(1, p0), &mut ev);
    r.at(20);
    let p1 = (p0.0 + r.dp(12.0), p0.1);
    conv.convert_all(&r.move_px(1, p1), &mut ev);
    assert_eq!(conv.buttons(), fs_engine::io::keys::mouse_button::MMASK);
    r.at(40);
    conv.convert_all(&r.move_px(1, (p1.0 + 54.0, p1.1)), &mut ev);
    let (dx, dy) = conv.last_rel_delta();
    assert!((dx + 10.0).abs() < 1e-4 && dy == 0.0, "({dx}, {dy})");
    assert!(
        matches!(ev.last(), Some(Event::MouseMotion { state, .. }) if *state == fs_engine::io::keys::mouse_button::MMASK)
    );
    r.at(60);
    conv.convert_all(&r.up_px(1, (p1.0 + 54.0, p1.1)), &mut ev);
    assert_eq!(conv.buttons(), 0);
}

/// 9.4 節：任何 `MouseDown` 前都有同一點的 `Move`；左鍵按下與放開成對。
#[test]
fn every_mouse_down_follows_a_move_to_the_same_point() {
    let mut r = Rig::phone(battle_snap());
    let mut all = Vec::new();
    all.extend(r.tap_widget(9, WidgetKind::Ipa));
    let full =
        r.t.overlay().panel.as_ref().unwrap().items.iter().find(|i| i.kind == PanelItemKind::IpaFull).unwrap().rect;
    all.extend(r.tap_px(1, full.center()));
    all.extend(r.back());
    r.at(100);
    all.extend(r.down(1, (300, 200)));
    r.at(450);
    all.extend(r.tick());
    r.at(470);
    all.extend(r.down(2, (400, 250)));
    r.at(480);
    all.extend(r.up(2, (400, 250)));
    r.at(500);
    all.extend(r.up(1, (300, 200)));
    r.at(600);
    all.extend(r.down(1, (300, 200)));
    r.at(610);
    all.extend(r.down(2, (420, 200)));
    r.at(700);
    all.extend(r.up(1, (300, 200)));
    all.extend(r.up(2, (420, 200)));
    let mut cursor = None;
    let mut left = 0i32;
    for e in &all {
        match *e {
            EngineInput::MouseMotion { x, y, .. } => cursor = Some((x, y)),
            EngineInput::MouseMotionRel { .. } => cursor = None,
            EngineInput::MouseDown { x, y, button } => {
                assert_eq!(cursor, Some((x, y)), "{e:?}");
                if button == Left {
                    left += 1;
                }
            }
            EngineInput::MouseUp { button: Left, .. } => left -= 1,
            _ => {}
        }
        assert!((0..=1).contains(&left));
    }
    assert_eq!(left, 0);
}
