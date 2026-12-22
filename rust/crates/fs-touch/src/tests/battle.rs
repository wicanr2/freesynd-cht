// SPDX-License-Identifier: GPL-3.0-or-later
//! 設計文件 9.6 節「戰場：手勢到事件」每一列。測試名稱開頭的 `r9_6_NN` 是表中第 NN 列。
//!
//! 手機（停靠，縮放 0.9 dp/px，不直接點原版面板）與平板（浮動，2 dp/px，直接點面板）兩種設定都用到。

use super::*;
use crate::input::{BTN_LEFT, BTN_RIGHT};
use crate::overlay::{HapticKind, MarkerColor, OverlayMode, PanelItemKind, PanelKind, SysAction, SysPage};
use crate::snapshot::{Target, TargetKind};
use fs_engine::common::Lang;

use MouseButton::{Left, Middle, Right};

fn panel_item(r: &Rig, k: PanelItemKind) -> (f64, f64) {
    let p = r.t.overlay().panel.as_ref().expect("面板");
    p.items.iter().find(|i| i.kind == k).unwrap_or_else(|| panic!("沒有 {k:?}")).rect.center()
}

fn sys_item(r: &Rig, a: SysAction) -> (f64, f64) {
    let m = r.t.overlay().system_menu.as_ref().expect("系統選單");
    m.items.iter().find(|i| i.action == a).unwrap_or_else(|| panic!("沒有 {a:?}")).rect.center()
}

fn with_targets(targets: Vec<Target>) -> TouchSnapshot {
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().targets = targets;
    s
}

fn target(kind: TargetKind, rect: Rect) -> Target {
    Target { rect, kind }
}

/// 按下並在 `dur` 毫秒後放開。
fn tap_for(r: &mut Rig, id: u64, l: (i32, i32), dur: u64) -> Vec<EngineInput> {
    let t = r.now;
    let mut v = r.down(id, l);
    r.at(t + dur);
    v.extend(r.up(id, l));
    v
}

/// 第 1 列：開火模式 Off、接續關，地圖點一下送 `Click(Left, snap(p))`，綠色標記 300 ms。
#[test]
fn r9_6_01_map_tap() {
    let mut r = Rig::phone(battle_snap());
    assert!(r.down(1, (300, 200)).is_empty(), "按下時還不知道是點擊、捲動或長按");
    r.at(100);
    assert_eq!(r.up(1, (300, 200)), click(Left, 300, 200, 0));
    let m = r.t.overlay().markers.clone();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].color, MarkerColor::Green);
    assert_eq!(m[0].at, r.px((300, 200)));
    assert_eq!(m[0].seq, None);
    r.at(399);
    r.tick();
    assert_eq!(r.t.overlay().markers.len(), 1);
    r.at(400);
    r.tick();
    assert!(r.t.overlay().markers.is_empty());
}

/// 第 1 列：目標吸附。落在命中框內用原座標；20 dp 內取最近命中框的中心；標記改黃色。
#[test]
fn r9_6_01_map_tap_snaps_to_target() {
    let ped = target(TargetKind::Ped, Rect::new(400, 100, 8, 16));
    let mut r = Rig::phone(with_targets(vec![ped]));
    assert_eq!(tap_for(&mut r, 1, (405, 110), 50), click(Left, 405, 110, 0));
    assert_eq!(r.t.overlay().markers[0].color, MarkerColor::Yellow);
    // 距命中框 13 px，手機 0.9 dp/px 是 11.7 dp：吸到中心 (404, 108)。
    r.at(1000);
    assert_eq!(tap_for(&mut r, 1, (420, 108), 50), click(Left, 404, 108, 0));
    assert_eq!(r.t.overlay().markers.last().unwrap().color, MarkerColor::Yellow);
}

/// 第 1 列：`TARGET_SNAP_DP` 含 20 dp。平板 2 dp/px，20 dp = 10 px。
#[test]
fn r9_6_01_target_snap_boundary() {
    let ped = target(TargetKind::Ped, Rect::new(300, 200, 10, 20));
    let mut r = Rig::tablet(with_targets(vec![ped]));
    assert_eq!(tap_for(&mut r, 1, (320, 210), 50), click(Left, 320, 210, 0), "11 px = 22 dp，不吸");
    assert_eq!(r.t.overlay().markers[0].color, MarkerColor::Green);
    r.at(1000);
    assert_eq!(tap_for(&mut r, 1, (319, 210), 50), click(Left, 305, 210, 0), "10 px = 20 dp，吸");
}

/// 第 1 列：同距離時順序是路人、車輛、武器，與快照中的順序無關。
#[test]
fn r9_6_01_target_snap_tie_order() {
    let vehicle = target(TargetKind::Vehicle, Rect::new(321, 100, 10, 10));
    let ped = target(TargetKind::Ped, Rect::new(300, 100, 10, 10));
    let mut r = Rig::tablet(with_targets(vec![vehicle, ped]));
    assert_eq!(tap_for(&mut r, 1, (315, 105), 50), click(Left, 305, 105, 0));
    let weapon = target(TargetKind::Weapon, Rect::new(300, 100, 10, 10));
    r.set_snap(with_targets(vec![weapon, vehicle]));
    r.at(1000);
    assert_eq!(tap_for(&mut r, 1, (315, 105), 50), click(Left, 326, 105, 0));
}

/// 第 2 列：接續開時 `Ctrl{ Click(Left, snap(p)) }`，標記黃色並標序號；關掉後序號重來。
#[test]
fn r9_6_02_map_tap_with_queue() {
    let mut r = Rig::phone(battle_snap());
    assert!(r.tap_widget(9, WidgetKind::Queue).is_empty());
    assert!(r.t.overlay().queue_on);
    assert!(r.t.overlay().widget(WidgetKind::Queue).unwrap().lit);
    assert_eq!(tap_for(&mut r, 1, (300, 200), 50), ctrl(click(Left, 300, 200, 0)));
    r.at(100);
    assert_eq!(tap_for(&mut r, 1, (320, 210), 50), ctrl(click(Left, 320, 210, 0)));
    let m = &r.t.overlay().markers;
    assert_eq!((m[0].color, m[0].seq), (MarkerColor::Yellow, Some(1)));
    assert_eq!((m[1].color, m[1].seq), (MarkerColor::Yellow, Some(2)));
    r.tap_widget(9, WidgetKind::Queue);
    r.tap_widget(9, WidgetKind::Queue);
    r.at(1000);
    tap_for(&mut r, 1, (300, 200), 50);
    assert_eq!(r.t.overlay().markers.last().unwrap().seq, Some(1));
}

/// 第 3 列：地圖長按 350 ms 成立，送 `Move(snap(p))`、`MouseDown(Right, snap(p))`，震動，畫準星。
#[test]
fn r9_6_03_fire_start_by_long_press() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(349);
    assert!(r.tick().is_empty());
    r.at(350);
    assert_eq!(r.tick(), vec![mv(300, 200, 0), md(Right, 300, 200)]);
    assert_eq!(r.requests(), vec![PlatformRequest::Haptic(HapticKind::LongPress)]);
    assert_eq!(r.t.overlay().crosshair, Some(r.px((300, 200))));
    assert!(r.t.overlay().widget(WidgetKind::Fire).unwrap().lit);
}

/// 第 3 列：開火模式非 Off 時，碰地圖立即開火（雙手開火）。也套用目標吸附。
#[test]
fn r9_6_03_fire_start_with_fire_button() {
    let ped = target(TargetKind::Ped, Rect::new(400, 100, 8, 16));
    let mut r = Rig::phone(with_targets(vec![ped]));
    let fire = r.widget(WidgetKind::Fire);
    assert!(r.down_px(9, fire).is_empty());
    assert_eq!(r.down(1, (412, 108)), vec![mv(404, 108, 0), md(Right, 404, 108)]);
}

/// 第 4 列：開火中拖動送 `Move(snap(in_map(p)))`，`buttons = BTN_RIGHT`；滑出地圖區時瞄準點停在區內。
#[test]
fn r9_6_04_fire_move() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    r.at(370);
    assert_eq!(r.mv(1, (310, 205)), vec![mv(310, 205, BTN_RIGHT)]);
    r.at(390);
    assert_eq!(r.mv(1, (50, 205)), vec![mv(128, 205, BTN_RIGHT)], "左側面板：夾在 x = 128");
    r.at(400);
    let cr = r.t.viewport().canvas_rect;
    assert!(r.move_px(1, (cr.x - 50.0, -40.0)).is_empty(), "畫布外：夾成 (128, 0)；距上次移動 10 ms，先記下");
    r.at(406);
    assert_eq!(r.tick(), vec![mv(128, 0, BTN_RIGHT)]);
    assert_eq!(r.t.overlay().crosshair, Some(r.px((128, 0))));
}

/// 第 5 列：瞄準的手指放開，`MouseUp(Right, 最後瞄準點)`；節流中的位置先送出。
#[test]
fn r9_6_05_fire_end_on_release() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    r.at(400);
    assert_eq!(r.up(1, (300, 200)), vec![mu(Right, 300, 200)]);
    assert!(r.t.overlay().crosshair.is_none());
    // 放開前 5 ms 才送過移動：放開點先補 Move。
    r.at(1000);
    r.down(1, (300, 200));
    r.at(1350);
    r.tick();
    r.at(1370);
    r.mv(1, (310, 200));
    r.at(1375);
    assert_eq!(r.up(1, (320, 200)), vec![mv(320, 200, BTN_RIGHT), mu(Right, 320, 200)]);
}

fn aiming_phone() -> Rig {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    r.requests();
    r
}

/// 第 6 列：開火中第二指點地圖，`Move(q)`、`MouseDown(Left, q)`、`MouseUp(Left, q)`、`Move(最後瞄準點)`，紅色標記。
#[test]
fn r9_6_06_assault() {
    let mut r = aiming_phone();
    r.at(400);
    assert!(r.down(2, (400, 250)).is_empty());
    r.at(450);
    assert_eq!(
        r.up(2, (400, 250)),
        vec![mv(400, 250, BTN_RIGHT), md(Left, 400, 250), mu(Left, 400, 250), mv(300, 200, BTN_RIGHT)]
    );
    assert_eq!(r.t.overlay().markers.last().unwrap().color, MarkerColor::Red);
    assert!(matches!(r.t.map, crate::battle::MapState::Aim { .. }), "突擊後仍在開火");
    // 再一次突擊也成立。
    r.at(500);
    r.down(3, (420, 250));
    r.at(520);
    assert_eq!(r.up(3, (420, 250)).len(), 4);
    r.at(600);
    assert_eq!(r.up(1, (300, 200)), vec![mu(Right, 300, 200)]);
}

/// 第 7 列：單指位移達 12 dp 捲動開始，`MouseDown(Middle, p)`（游標不在 p 時先 `Move(p)`）。
#[test]
fn r9_6_07_pan_start_single_finger() {
    let mut r = Rig::phone(battle_snap());
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(20);
    let p1 = (p0.0 + r.dp(12.0), p0.1);
    assert_eq!(r.move_px(1, p1), vec![mv(313, 200, 0), md(Middle, 313, 200)]);
    assert!(r.t.overlay().markers.is_empty());
}

/// 第 7、8 列：快速拖曳時第一個移動事件已超過門檻很遠。只扣門檻內的 12 dp，其餘位移在節流期滿時送出，
/// 畫面跟著手指。模擬器上以 150 ms 的拖曳量到：基準點取目前位置時，畫面少走多達三分之一。
#[test]
fn r9_6_08_pan_fast_flick_keeps_excess() {
    let mut r = Rig::phone(battle_snap());
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(20);
    let p1 = (p0.0 + r.dp(40.0), p0.1 - r.dp(30.0));
    let ev = r.move_px(1, p1);
    assert!(matches!(ev.last(), Some(EngineInput::MouseDown { button: Middle, .. })), "{ev:?}");
    assert_eq!(ev.len(), 2);
    // 位移 50 dp，門檻 12 dp，剩 38 dp，方向 (0.8, −0.6)。
    let k = 1.8 * 3.0;
    let rest = r.dp(38.0);
    r.at(40);
    assert_rel(&r.tick(), -rest * 0.8 / k, rest * 0.6 / k);
    r.at(60);
    assert!(r.tick().is_empty(), "已送完");
}

/// 第 7 列：第二指落下捲動開始，`MouseDown(Middle, 第一指的位置)`。
#[test]
fn r9_6_07_pan_start_second_finger() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(30);
    assert_eq!(r.down(2, (400, 200)), vec![mv(300, 200, 0), md(Middle, 300, 200)]);
}

/// 第 8 列：捲動中送 `MouseMotionRel { dx: −Δlogical.x × PAN_GAIN / K_MOUSE_PAN_SPEED, … }`，帶 `BTN_MIDDLE`；雙指取中點。
#[test]
fn r9_6_08_pan_motion() {
    let mut r = Rig::phone(battle_snap());
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(20);
    let p1 = (p0.0 + r.dp(12.0), p0.1);
    r.move_px(1, p1);
    r.at(40);
    let p2 = (p1.0 + 36.0, p1.1 - 18.0);
    let k = 1.8 * 3.0;
    assert_rel(&r.move_px(1, p2), -36.0 / k, 18.0 / k);
    // 節流中的位移累積，期滿一次送出。
    r.at(45);
    assert!(r.move_px(1, (p2.0 + 9.0, p2.1)).is_empty());
    r.at(50);
    assert!(r.move_px(1, (p2.0 + 18.0, p2.1)).is_empty());
    r.at(56);
    assert_rel(&r.tick(), -18.0 / k, 0.0);
    // 第二指加入：中點位移。
    r.at(100);
    let q0 = r.px((500, 300));
    assert!(r.down_px(2, q0).is_empty());
    r.at(120);
    assert_rel(&r.move_px(2, (q0.0 + 20.0, q0.1)), -10.0 / k, 0.0);
}

/// 第 9 列：所有手指放開，`MouseUp(Middle, p)`。
#[test]
fn r9_6_09_pan_end() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    r.at(30);
    r.down(2, (400, 200));
    r.at(60);
    assert!(r.up(2, (400, 200)).is_empty(), "還有手指：繼續捲動");
    r.at(90);
    assert_eq!(r.up(1, (300, 200)), vec![mu(Middle, 300, 200)]);
    assert_eq!(r.t.map, crate::battle::MapState::Idle);
    // 之後的點擊不帶中鍵。
    r.at(200);
    assert_eq!(tap_for(&mut r, 1, (300, 200), 50), click(Left, 300, 200, 0));
}

/// 第 10 列：小地圖點一下，`Click(Left, p)`。不做捲動判定：放開點（夾進小地圖）就是 p。
#[test]
fn r9_6_10_minimap_tap() {
    let mut r = Rig::phone(battle_snap());
    assert!(r.down(1, (60, 300)).is_empty());
    r.at(50);
    assert_eq!(r.up(1, (70, 330)), click(Left, 70, 330, 0));
    r.at(100);
    r.down(1, (60, 300));
    r.at(150);
    assert_eq!(r.up(1, (300, 300)), click(Left, 127, 300, 0), "滑出小地圖：夾在右緣");
    assert!(r.t.overlay().markers.is_empty());
}

/// 第 11 列：幹員鈕點一下，`Key(Digit n)`。陣亡幹員的鈕停用。
#[test]
fn r9_6_11_agent_button_tap() {
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().alive = 0b0111;
    let mut r = Rig::phone(s);
    assert_eq!(r.tap_widget(9, WidgetKind::Agent(0)), key(KeyCode::Key1));
    assert_eq!(r.tap_widget(9, WidgetKind::Agent(2)), key(KeyCode::Key3));
    let a = r.t.overlay().widget(WidgetKind::Agent(0)).unwrap();
    assert!(a.lit && a.label == "1");
    let dead = r.t.overlay().widget(WidgetKind::Agent(3)).unwrap();
    assert!(!dead.enabled);
    assert!(r.tap_widget(9, WidgetKind::Agent(3)).is_empty());
}

/// 第 12 列：幹員鈕長按 400 ms，`Ctrl{ Key(Digit n) }`，震動；放開不再送。
#[test]
fn r9_6_12_agent_button_long_press() {
    let mut r = Rig::phone(battle_snap());
    let p = r.widget(WidgetKind::Agent(1));
    assert!(r.down_px(9, p).is_empty());
    r.at(399);
    assert!(r.tick().is_empty());
    r.at(400);
    assert_eq!(r.tick(), ctrl(key(KeyCode::Key2)));
    assert_eq!(r.requests(), vec![PlatformRequest::Haptic(HapticKind::LongPress)]);
    r.at(500);
    assert!(r.up_px(9, p).is_empty());
}

/// 第 13 列：浮動模式點面板幹員格，`Click(Left, 區域中心)`。放開前滑出不送。
#[test]
fn r9_6_13_panel_agent_slot_tap() {
    let mut r = Rig::tablet(battle_snap());
    assert!(r.down(1, (70, 10)).is_empty());
    r.at(100);
    assert_eq!(r.up(1, (75, 12)), click(Left, 96, 23, 0));
    r.at(200);
    r.down(1, (70, 10));
    r.at(300);
    assert!(r.up(1, (70, 60)).is_empty());
}

/// 第 14 列：浮動模式長按面板幹員格，`Ctrl{ Click(Left, 區域中心) }`，震動。
#[test]
fn r9_6_14_panel_agent_slot_long_press() {
    let mut r = Rig::tablet(battle_snap());
    r.down(1, (10, 140));
    r.at(399);
    assert!(r.tick().is_empty());
    r.at(400);
    assert_eq!(r.tick(), ctrl(click(Left, 32, 123, 0)));
    assert_eq!(r.requests(), vec![PlatformRequest::Haptic(HapticKind::LongPress)]);
    r.at(450);
    assert!(r.up(1, (10, 140)).is_empty());
}

/// 第 15 列：全選鈕 `Key(Digit0)`。平板的浮動全選鈕相同；平板直接點面板的全選條是代點。
#[test]
fn r9_6_15_select_all() {
    let mut r = Rig::phone(battle_snap());
    assert_eq!(r.tap_widget(9, WidgetKind::SelectAll), key(KeyCode::Key0));
    let mut r = Rig::tablet(battle_snap());
    assert_eq!(r.tap_widget(9, WidgetKind::SelectAll), key(KeyCode::Key0));
    assert_eq!(tap_for(&mut r, 1, (20, 94), 50), click(Left, 64, 95, 0));
}

/// 第 16 到 18 列：直接拖動 IPA 條。按下 `Move(b)`、`MouseDown(Left, b)`；拖動 `Move(b)` 帶 `BTN_LEFT`；放開 `MouseUp(Left, b)`。
/// `b = (rect.x + round(f × rect.w), rect.y + rect.h / 2)`。
#[test]
fn r9_6_16_to_18_ipa_slider_direct() {
    let mut r = Rig::tablet(battle_snap());
    // 平板 4 px/px：實體 x 72 是邏輯 18.0，f = 14 / 56。
    let y = 50.5 * 4.0;
    assert_eq!(r.down_px(1, (72.0, y)), vec![mv(18, 53, 0), md(Left, 18, 53)]);
    r.at(20);
    assert_eq!(r.move_px(1, (240.0, y)), vec![mv(60, 53, BTN_LEFT)], "f = 1");
    r.at(40);
    assert!(r.move_px(1, (400.0, y + 100.0)).is_empty(), "超出右緣仍是 f = 1，只跟 x");
    r.at(60);
    assert_eq!(r.move_px(1, (8.0, y)), vec![mv(4, 53, BTN_LEFT)], "超出左緣，f = 0");
    r.at(80);
    assert_eq!(r.move_px(1, (33.0, y)), vec![mv(8, 53, BTN_LEFT)], "f × w = 4.25，四捨五入為 4");
    r.at(90);
    assert_eq!(r.up_px(1, (72.0, y)), vec![mv(18, 53, BTN_LEFT), mu(Left, 18, 53)]);
}

/// 6.2 節：IPA 條的觸控區擴成整個行距，右緣含 `x + w`（C++ `scanCoordsForIPA` 用 `<=`）。
#[test]
fn ipa_bar_hit_area_covers_row_pitch() {
    let mut r = Rig::tablet(battle_snap());
    // y 46 屬第一條（y 48 起），y 60 屬第二條（y 62 起）。
    let at = |l: (f64, f64)| (l.0 * 4.0, l.1 * 4.0);
    assert_eq!(r.down_px(1, at((30.0, 46.0)))[0], mv(30, 53, 0));
    r.at(20);
    r.up_px(1, at((30.0, 46.0)));
    r.at(100);
    assert_eq!(r.down_px(1, at((30.0, 60.0)))[0], mv(30, 67, 0));
    r.at(120);
    r.up_px(1, at((30.0, 60.0)));
    r.at(200);
    assert_eq!(r.down_px(1, at((60.0, 50.0)))[0], mv(60, 53, 0), "x = 60 是右緣，含");
    r.at(220);
    r.up_px(1, at((60.0, 50.0)));
    r.at(300);
    assert!(r.down_px(1, at((61.0, 50.0))).is_empty(), "x = 61 在外");
}

/// 4.2 節：停靠模式縮放不足 1.5 dp/px 時，原版面板不直接點，改用放大面板。小地圖不受影響。
#[test]
fn docked_panel_zones_are_not_direct() {
    let mut r = Rig::phone(battle_snap());
    for l in [(70, 10), (30, 50), (20, 94), (40, 250)] {
        r.at(r.now + 1000);
        assert!(tap_for(&mut r, 1, l, 50).is_empty(), "{l:?}");
        r.at(r.now + 400);
        assert!(r.tick().is_empty());
    }
}

/// 第 16 到 18 列：手機的 IPA 面板。上排選幹員；滑桿列換算比例 f；預設調整選取中編號最小的幹員。
#[test]
fn r9_6_16_to_18_ipa_slider_panel() {
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().selected = 0b0110;
    let mut r = Rig::phone(s);
    assert_eq!(r.tap_widget(9, WidgetKind::Ipa), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::Panel);
    assert_eq!(r.t.ipa_agent, 1);
    let view = r.t.overlay().panel.clone().unwrap();
    let row = view.items.iter().find(|i| i.kind == PanelItemKind::IpaSlider(1)).unwrap().clone();
    assert_eq!(row.src, Some(Rect::new(68, 62, 56, 10)));
    assert!(r.t.viewport().px_to_dp(row.rect.h) >= 56.0 - 1e-9);
    let c = row.rect.center();
    assert_eq!(r.down_px(1, c), vec![mv(96, 67, 0), md(Left, 96, 67)]);
    r.at(20);
    assert_eq!(r.move_px(1, (row.rect.right() - 0.5, c.1 + 30.0)), vec![mv(124, 67, BTN_LEFT)]);
    r.at(40);
    assert_eq!(r.up_px(1, (row.rect.x, c.1)), vec![mv(68, 67, BTN_LEFT), mu(Left, 68, 67)]);
    assert_eq!(r.t.mode(), OverlayMode::Panel, "滑桿放開不關面板");
}

/// 第 19 列：IPA 全開，目前幹員的三條各送 `Click(Left, (rect.x + rect.w, rect.y + rect.h / 2))`。
#[test]
fn r9_6_19_ipa_full() {
    let mut r = Rig::phone(battle_snap());
    r.tap_widget(9, WidgetKind::Ipa);
    let full = panel_item(&r, PanelItemKind::IpaFull);
    assert_eq!(r.tap_px(1, full), cat(vec![click(Left, 60, 53, 0), click(Left, 60, 67, 0), click(Left, 60, 81, 0)]));
    let third = panel_item(&r, PanelItemKind::IpaAgent(2));
    assert!(r.tap_px(1, third).is_empty(), "選幹員只改面板");
    assert!(r.t.overlay().panel.as_ref().unwrap().items.iter().any(|i| i.kind == PanelItemKind::IpaAgent(2) && i.lit));
    assert_eq!(r.tap_px(1, full), cat(vec![click(Left, 60, 153, 0), click(Left, 60, 167, 0), click(Left, 60, 181, 0)]));
}

/// 第 20 列：武器格點一下，`Click(Left, 區域中心)`。平板直接點；手機經武器面板，點完關閉面板。
#[test]
fn r9_6_20_weapon_cell_tap() {
    let mut r = Rig::tablet(battle_snap());
    assert_eq!(tap_for(&mut r, 1, (40, 250), 50), click(Left, 48, 255, 0));
    let mut r = Rig::phone(battle_snap());
    r.tap_widget(9, WidgetKind::Weapons);
    assert_eq!(r.t.overlay().panel.as_ref().unwrap().kind, PanelKind::Weapons);
    let cell = panel_item(&r, PanelItemKind::WeaponCell(5));
    assert_eq!(r.tap_px(1, cell), cat(vec![click(Left, 48, 255, 0), vec![mods(KeyMods::NONE)]]));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

/// 第 21 列：武器格長按開動作表，「全隊使用」送 `Ctrl{ Click(Left, 區域中心) }`。
#[test]
fn r9_6_21_weapon_use_all() {
    let mut r = Rig::tablet(battle_snap());
    r.down(1, (40, 250));
    r.at(399);
    assert!(r.tick().is_empty());
    r.at(400);
    assert_eq!(r.tick(), vec![mods(KeyMods::NONE)], "開面板時強制歸零");
    assert_eq!(r.t.overlay().panel.as_ref().unwrap().kind, PanelKind::WeaponActions(5));
    assert_eq!(count_haptics(&r.requests()), 1);
    r.at(450);
    assert!(r.up(1, (40, 250)).is_empty(), "長按的手指已失效");
    let p = panel_item(&r, PanelItemKind::UseAll);
    assert_eq!(r.tap_px(1, p), cat(vec![ctrl(click(Left, 48, 255, 0)), vec![mods(KeyMods::NONE)]]));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

/// 第 22 列：動作表「丟棄」送 `Click(Right, 區域中心)`。手機在武器面板長按格子開動作表。
#[test]
fn r9_6_22_weapon_drop() {
    let mut r = Rig::phone(battle_snap());
    r.tap_widget(9, WidgetKind::Weapons);
    let cell = panel_item(&r, PanelItemKind::WeaponCell(2));
    r.down_px(1, cell);
    r.at(400);
    r.tick();
    assert_eq!(r.t.overlay().panel.as_ref().unwrap().kind, PanelKind::WeaponActions(2));
    r.at(450);
    r.up_px(1, cell);
    let p = panel_item(&r, PanelItemKind::Drop);
    assert_eq!(r.tap_px(1, p), cat(vec![click(Right, 80, 223, 0), vec![mods(KeyMods::NONE)]]));
}

/// 第 23 列：暫停鈕 `Key(P)`。
#[test]
fn r9_6_23_pause_button() {
    let mut r = Rig::phone(battle_snap());
    assert_eq!(r.tap_widget(9, WidgetKind::Pause), key(KeyCode::P));
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().paused = true;
    r.set_snap(s);
    assert!(r.t.overlay().widget(WidgetKind::Pause).unwrap().lit);
    assert_eq!(r.tap_widget(9, WidgetKind::Pause), key(KeyCode::P));
}

/// 第 24、25 列：開系統選單時遊戲未暫停送 `Key(P)`；關閉時選單是自己暫停的再送 `Key(P)`。戰場中返回同系統鈕，不送 Esc。
#[test]
fn r9_6_24_25_system_menu_pause() {
    let mut r = Rig::phone(battle_snap());
    assert_eq!(r.tap_widget(9, WidgetKind::System), cat(vec![vec![mods(KeyMods::NONE)], key(KeyCode::P)]));
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    let resume = sys_item(&r, SysAction::Resume);
    assert_eq!(r.tap_px(1, resume), key(KeyCode::P));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    assert_eq!(r.back(), cat(vec![vec![mods(KeyMods::NONE)], key(KeyCode::P)]));
    assert_eq!(r.back(), key(KeyCode::P));
    // 遊戲已暫停：開關選單都不送 P。
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().paused = true;
    r.set_snap(s);
    assert_eq!(r.back(), vec![mods(KeyMods::NONE)]);
    assert!(r.back().is_empty());
}

fn battle_menu(paused: bool) -> Rig {
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().paused = paused;
    let mut r = Rig::phone(s);
    r.tap_widget(9, WidgetKind::System);
    r
}

/// 第 26 列：放棄任務，確認後 `Key(Escape)`。暫停中 C++ 吞掉 Esc，先送 P 恢復。
#[test]
fn r9_6_26_abort_mission() {
    let mut r = battle_menu(false);
    let abort = sys_item(&r, SysAction::Abort);
    assert!(r.tap_px(1, abort).is_empty());
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::ConfirmAbort);
    let cancel = sys_item(&r, SysAction::Cancel);
    assert!(r.tap_px(1, cancel).is_empty());
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::Root);
    r.tap_px(1, abort);
    let ok = sys_item(&r, SysAction::Confirm);
    assert_eq!(r.tap_px(1, ok), cat(vec![key(KeyCode::P), key(KeyCode::Escape)]));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    assert!(!r.t.paused_by_menu);
}

/// 第 27 列：幹員自毀，確認後 `Ctrl{ Key(D) }`，同樣先恢復。
#[test]
fn r9_6_27_self_destruct() {
    let mut r = battle_menu(true);
    let sd = sys_item(&r, SysAction::SelfDestruct);
    r.tap_px(1, sd);
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::ConfirmSelfDestruct);
    // 確認頁按返回回到第一頁。
    assert!(r.back().is_empty());
    r.tap_px(1, sd);
    let ok = sys_item(&r, SysAction::Confirm);
    assert_eq!(r.tap_px(1, ok), cat(vec![key(KeyCode::P), ctrl(key(KeyCode::D))]));
}

/// 第 28 列：任務結束後的繼續鈕 `Key(Space)`；暫停中先送 P。
#[test]
fn r9_6_28_continue_button() {
    let mut r = Rig::phone(battle_snap());
    assert!(!r.has_widget(WidgetKind::Continue));
    let mut s = battle_snap();
    s.battle.as_mut().unwrap().ended = true;
    r.set_snap(s.clone());
    assert_eq!(r.t.overlay().widget(WidgetKind::Continue).unwrap().label, "繼續");
    assert_eq!(r.tap_widget(9, WidgetKind::Continue), key(KeyCode::Space));
    s.battle.as_mut().unwrap().paused = true;
    r.set_snap(s);
    assert_eq!(r.tap_widget(9, WidgetKind::Continue), cat(vec![key(KeyCode::P), key(KeyCode::Space)]));
}

/// 第 29、30 列：音效開關 F10、音樂開關 F9、音量 +/-，音樂加 `Mods(SHIFT)`。
/// 戰場選單開著時遊戲暫停，C++ 吞掉這些鍵，以 `P … P` 包住，送完維持暫停。
#[test]
fn r9_6_29_30_sound_keys() {
    let mut r = battle_menu(false);
    let wrap = |v: Vec<EngineInput>| cat(vec![key(KeyCode::P), v, key(KeyCode::P)]);
    let shift = |v: Vec<EngineInput>| cat(vec![vec![mods(KeyMods::SHIFT)], v, vec![mods(KeyMods::NONE)]]);
    let cases = [
        (SysAction::ToggleSound, wrap(key(KeyCode::F10))),
        (SysAction::ToggleMusic, wrap(key(KeyCode::F9))),
        (SysAction::SoundUp, wrap(key(KeyCode::Plus))),
        (SysAction::SoundDown, wrap(key(KeyCode::Minus))),
        (SysAction::MusicUp, wrap(shift(key(KeyCode::Plus)))),
        (SysAction::MusicDown, wrap(shift(key(KeyCode::Minus)))),
    ];
    for (a, expect) in cases {
        let p = sys_item(&r, a);
        assert_eq!(r.tap_px(1, p), expect, "{a:?}");
        assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    }
}

/// 覆蓋層自己的文字（元件、放大面板、系統選單）依快照的遊戲語言：繁中、簡中、日文各用自己的寫法，其餘語言用英文。
#[test]
fn overlay_labels_follow_game_language() {
    let labels = |lang: Lang| {
        let mut s = battle_snap();
        s.lang = lang;
        let mut r = Rig::phone(s);
        let widget = |r: &Rig, k| r.t.overlay().widget(k).expect("元件").label.clone();
        let mut v = vec![widget(&r, WidgetKind::Pause), widget(&r, WidgetKind::Fire)];
        r.tap_widget(9, WidgetKind::Weapons);
        let p = r.t.overlay().panel.as_ref().expect("武器面板");
        v.push(p.items.iter().find(|i| i.kind == PanelItemKind::Close).expect("關閉鈕").label.clone());
        r.tap_px(1, panel_item(&r, PanelItemKind::Close));
        r.tap_widget(9, WidgetKind::System);
        let m = r.t.overlay().system_menu.as_ref().expect("系統選單");
        v.push(m.items.iter().find(|i| i.action == SysAction::Abort).expect("放棄任務").label.clone());
        r.tap_px(1, sys_item(&r, SysAction::Abort));
        v.push(r.t.overlay().system_menu.as_ref().and_then(|m| m.title.clone()).expect("確認頁標題"));
        v
    };
    assert_eq!(labels(Lang::ChineseTc), ["暫停", "開火", "關閉", "放棄任務", "放棄任務？"]);
    assert_eq!(labels(Lang::English), ["PAUSE", "FIRE", "CLOSE", "ABORT MISSION", "ABORT THE MISSION?"]);
    assert_eq!(labels(Lang::ChineseSc), ["暂停", "开火", "关闭", "放弃任务", "放弃任务？"]);
    assert_eq!(labels(Lang::Japanese), ["一時停止", "射撃", "閉じる", "任務を放棄", "任務を放棄しますか？"]);
    assert_eq!(labels(Lang::German), labels(Lang::English));
}
