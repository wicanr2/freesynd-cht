// SPDX-License-Identifier: GPL-3.0-or-later
//! 設計文件 9.8 節狀態機的每個轉移。
//!
//! - `map_NN`：地圖區手勢表第 NN 列；`map_x_*` 是 `battle.rs` 模組文件裡標「本 crate 補」的列。
//! - `fire_NN`：開火模式表第 NN 列。
//! - `mode_*`：覆蓋層模式表。

use super::*;
use crate::battle::MapState;
use crate::input::{BTN_MIDDLE, BTN_RIGHT};
use crate::overlay::{FireState, HapticKind, OverlayMode, PanelItemKind, PanelKind, SysAction};
use crate::translator::FireMode;

use MouseButton::{Left, Middle, Right};

fn phone() -> Rig {
    Rig::phone(battle_snap())
}

fn no_long_press() -> TouchSettings {
    TouchSettings { long_press_fire: false, ..Default::default() }
}

fn is_pending(r: &Rig) -> bool {
    matches!(r.t.map, MapState::Pending { .. })
}
fn is_pan(r: &Rig) -> bool {
    matches!(r.t.map, MapState::Pan { .. })
}
fn is_aim(r: &Rig) -> bool {
    matches!(r.t.map, MapState::Aim { .. })
}

/// 快速點一下開火鈕，進入鎖定。
fn latch(r: &mut Rig) {
    let fire = r.widget(WidgetKind::Fire);
    let t = r.now;
    r.down_px(9, fire);
    r.at(t + 100);
    r.up_px(9, fire);
    assert_eq!(r.t.overlay().fire, FireState::Latched);
}

/// 開火鈕按下後滑出鈕外才放開（例如從螢幕邊緣滑入的系統手勢經過開火鈕）：即使不到 250 ms 也不鎖定、不震動。
#[test]
fn fire_release_outside_does_not_latch() {
    let mut r = Rig::phone(battle_snap());
    let fire = r.widget(WidgetKind::Fire);
    r.down_px(1, fire);
    r.at(50);
    let out = (fire.0 - r.dp(150.0), fire.1);
    r.move_px(1, out);
    r.at(100);
    assert!(r.up_px(1, out).is_empty());
    assert_eq!(r.t.overlay().fire, FireState::Off);
    assert_eq!(count_haptics(&r.requests()), 0);
    // 在鈕內放開照常鎖定。
    r.at(200);
    latch(&mut r);
}

// ---- 地圖區手勢 ----

#[test]
fn map_01_idle_press_fire_off_to_pending() {
    let mut r = phone();
    assert_eq!(r.t.map, MapState::Idle);
    assert!(r.down(1, (300, 200)).is_empty());
    assert!(is_pending(&r));
}

#[test]
fn map_02_idle_press_fire_hold_or_latched_to_aim() {
    let mut r = phone();
    let fire = r.widget(WidgetKind::Fire);
    r.down_px(9, fire);
    assert_eq!(r.down(1, (300, 200)), vec![mv(300, 200, 0), md(Right, 300, 200)]);
    assert!(is_aim(&r));
    r.at(100);
    assert_eq!(r.up(1, (300, 200)), vec![mu(Right, 300, 200)]);
    assert_eq!(r.t.map, MapState::Idle);
    r.at(150);
    r.up_px(9, fire);
    // 鎖定：每次碰地圖都是開火，放開停火，鎖定不變。
    let mut r = phone();
    latch(&mut r);
    assert_eq!(r.requests(), vec![PlatformRequest::Haptic(HapticKind::Toggle)]);
    assert_eq!(r.t.overlay().widget(WidgetKind::Fire).unwrap().label, "鎖定");
    for k in 0..2u64 {
        r.at(1000 + k * 1000);
        assert_eq!(r.down(1, (300, 200))[1], md(Right, 300, 200));
        assert!(is_aim(&r));
        r.at(1100 + k * 1000);
        assert_eq!(r.up(1, (300, 200)), vec![mu(Right, 300, 200)]);
        assert_eq!(r.t.overlay().fire, FireState::Latched);
    }
}

#[test]
fn map_03_pending_release_within_slop_and_time_taps() {
    let mut r = phone().with_settings(no_long_press());
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(100);
    r.move_px(1, (p0.0 + r.dp(11.9), p0.1));
    assert!(is_pending(&r));
    r.at(500);
    assert_eq!(r.up_px(1, (p0.0 + r.dp(11.9), p0.1)), click(Left, 300, 200, 0), "TAP_MAX_MS 含 500；座標用按下點");
}

#[test]
fn map_04_pending_release_after_tap_max_does_nothing() {
    let mut r = phone().with_settings(no_long_press());
    r.down(1, (300, 200));
    r.at(501);
    assert!(r.up(1, (300, 200)).is_empty());
    assert_eq!(r.t.map, MapState::Idle);
}

#[test]
fn map_05_pending_move_past_slop_to_pan() {
    let mut r = phone();
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(20);
    assert!(r.move_px(1, (p0.0, p0.1 + r.dp(11.9))).is_empty());
    assert!(is_pending(&r));
    r.at(40);
    assert_eq!(r.move_px(1, (p0.0, p0.1 + r.dp(12.0)))[1], md(Middle, 300, 213));
    assert!(is_pan(&r));
    // 捲動後放開不點擊。
    r.at(60);
    assert_eq!(r.up_px(1, (p0.0, p0.1 + r.dp(12.0))), vec![mu(Middle, 300, 213)]);
}

#[test]
fn map_06_pending_second_finger_to_pan() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(10);
    r.down(2, (350, 200));
    assert!(is_pan(&r));
    assert_eq!(r.t.buttons, BTN_MIDDLE);
}

#[test]
fn map_07_pending_long_press_timer_to_aim() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(349);
    r.tick();
    assert!(is_pending(&r));
    r.at(350);
    r.tick();
    assert!(is_aim(&r));
    assert_eq!(r.t.fire, FireMode::Off, "長按開火不改開火模式");
    // 設定關閉：不開火，放開仍是點一下。
    let mut r = phone().with_settings(no_long_press());
    r.down(1, (300, 200));
    r.at(450);
    assert!(r.tick().is_empty());
    assert!(is_pending(&r));
    assert_eq!(r.up(1, (300, 200)), click(Left, 300, 200, 0));
    // 門檻內的小幅移動不影響長按，開火點是目前位置。
    let mut r = phone();
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(100);
    r.move_px(1, (p0.0 + r.dp(10.0), p0.1));
    r.at(350);
    assert_eq!(r.tick(), vec![mv(311, 200, 0), md(Right, 311, 200)]);
}

#[test]
fn map_x_pending_fire_button_press_to_aim() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(100);
    let fire = r.widget(WidgetKind::Fire);
    assert_eq!(r.down_px(9, fire), vec![mv(300, 200, 0), md(Right, 300, 200)]);
    assert!(is_aim(&r));
    // 期間有瞄準：放開開火鈕回 Off，不鎖定。
    r.at(150);
    assert_eq!(r.up_px(9, fire), vec![mu(Right, 300, 200)]);
    assert_eq!(r.t.overlay().fire, FireState::Off);
}

#[test]
fn map_09_pan_move() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(10);
    r.down(2, (400, 200));
    r.at(30);
    let p = r.px((300, 200));
    let q = r.px((400, 200));
    assert_rel(&r.move_px(1, (p.0 - 18.0, p.1)), 9.0 / (1.8 * 3.0), 0.0);
    r.at(50);
    assert_rel(&r.move_px(2, (q.0 - 18.0, q.1 + 36.0)), 9.0 / (1.8 * 3.0), -18.0 / (1.8 * 3.0));
}

#[test]
fn map_x_pan_new_finger_rebases() {
    let mut r = phone();
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(20);
    r.move_px(1, (p0.0 + r.dp(12.0), p0.1));
    assert!(is_pan(&r));
    // 第二指落下：中點跳了 100 px 以上，但不送位移。
    r.at(40);
    let q0 = r.px((500, 300));
    assert!(r.down_px(2, q0).is_empty());
    if let MapState::Pan { fingers, .. } = &r.t.map {
        assert_eq!(fingers.len(), 2);
    }
    r.at(60);
    assert_rel(&r.move_px(2, (q0.0 + 36.0, q0.1)), -18.0 / (1.8 * 3.0), 0.0);
}

#[test]
fn map_10_pan_release_with_remaining_finger_rebases() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(10);
    r.down(2, (400, 200));
    r.at(30);
    assert!(r.up(2, (400, 200)).is_empty());
    assert!(is_pan(&r));
    // 剩下的手指移動：位移就是它自己的位移，中點不因放開而跳動。
    let p = r.px((300, 200));
    r.at(50);
    assert_rel(&r.move_px(1, (p.0 + 18.0, p.1)), -18.0 / (1.8 * 3.0), 0.0);
}

#[test]
fn map_11_pan_release_last_to_idle() {
    let mut r = phone();
    let p0 = r.px((300, 200));
    r.down_px(1, p0);
    r.at(20);
    let p1 = (p0.0 + r.dp(12.0), p0.1);
    r.move_px(1, p1);
    // 放開前的位移先送出，再放開中鍵。
    r.at(25);
    let v = r.up_px(1, (p1.0 + 9.0, p1.1));
    assert_rel(&v[..1], -9.0 / (1.8 * 3.0), 0.0);
    assert_eq!(v[1], mu(Middle, 318, 200));
    assert_eq!(r.t.map, MapState::Idle);
    assert_eq!(r.t.buttons, 0);
}

#[test]
fn map_12_aim_move() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    r.at(366);
    assert_eq!(r.mv(1, (320, 220)), vec![mv(320, 220, BTN_RIGHT)]);
    assert!(is_aim(&r));
}

#[test]
fn map_13_aim_second_finger_tap_is_assault() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    let s0 = r.px((400, 250));
    r.at(400);
    r.down_px(2, s0);
    r.at(410);
    assert!(r.move_px(2, (s0.0 + r.dp(11.0), s0.1)).is_empty(), "門檻內：仍是突擊候選");
    r.at(420);
    let v = r.up_px(2, (s0.0 + r.dp(11.0), s0.1));
    assert_eq!(v[..3], [mv(400, 250, BTN_RIGHT), md(Left, 400, 250), mu(Left, 400, 250)], "突擊點用第二指按下點");
    assert!(is_aim(&r));
}

#[test]
fn map_x_aim_second_finger_drag_to_pan() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    let s0 = r.px((400, 250));
    r.at(400);
    r.down_px(2, s0);
    r.at(420);
    assert_eq!(r.move_px(2, (s0.0 + r.dp(12.0), s0.1)), vec![mu(Right, 300, 200), md(Middle, 300, 200)]);
    assert!(is_pan(&r));
    r.at(440);
    assert_rel(&r.move_px(2, (s0.0 + r.dp(12.0) + 36.0, s0.1)), -18.0 / (1.8 * 3.0), 0.0);
    r.at(460);
    r.up_px(2, (s0.0 + r.dp(12.0) + 36.0, s0.1));
    r.at(480);
    assert_eq!(r.up(1, (300, 200)), vec![mu(Middle, 300, 200)]);
}

#[test]
fn map_14_aim_release_ends_fire() {
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    // 第二指還按著：瞄準的手指放開後，第二指不再產生突擊。
    r.at(400);
    r.down(2, (400, 250));
    r.at(420);
    assert_eq!(r.up(1, (300, 200)), vec![mu(Right, 300, 200)]);
    assert_eq!(r.t.map, MapState::Idle);
    r.at(440);
    assert!(r.up(2, (400, 250)).is_empty());
}

#[test]
fn map_15_aim_fire_button_release_mutes_aim_finger() {
    let mut r = phone();
    let fire = r.widget(WidgetKind::Fire);
    r.down_px(9, fire);
    r.down(1, (300, 200));
    r.at(300);
    assert_eq!(r.up_px(9, fire), vec![mu(Right, 300, 200)], "開火鈕放開立即停火");
    assert_eq!(r.t.map, MapState::Idle);
    assert_eq!(r.t.overlay().fire, FireState::Off);
    r.at(320);
    assert!(r.mv(1, (350, 220)).is_empty(), "瞄準的手指到放開前不再產生事件");
    r.at(340);
    assert!(r.up(1, (350, 220)).is_empty());
    // 下一次碰地圖回到 Pending。
    r.at(400);
    r.down(1, (300, 200));
    assert!(is_pending(&r));
}

#[test]
fn map_x_aim_latched_press_again_ends_fire() {
    let mut r = phone();
    latch(&mut r);
    r.at(200);
    r.down(1, (300, 200));
    r.at(250);
    r.down(2, (400, 250));
    let fire = r.widget(WidgetKind::Fire);
    r.at(300);
    assert_eq!(r.down_px(9, fire), vec![mu(Right, 300, 200)]);
    assert_eq!(r.t.overlay().fire, FireState::Off);
    assert_eq!(count_haptics(&r.requests()), 2, "鎖定與解除各震動一次");
    r.at(320);
    assert!(r.up_px(9, fire).is_empty());
    r.at(340);
    assert!(r.up(2, (400, 250)).is_empty(), "第二指也靜音");
    assert!(r.up(1, (300, 200)).is_empty());
}

#[test]
fn map_16_force_reset_from_any_state() {
    // Pending：沒有按住的鍵。
    let mut r = phone();
    r.down(1, (300, 200));
    assert_eq!(r.reset(), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.map, MapState::Idle);
    r.at(100);
    assert!(r.up(1, (300, 200)).is_empty(), "歸零前按下的手指不再點擊");
    // Pan：放開中鍵。
    let mut r = phone();
    r.down(1, (300, 200));
    r.down(2, (400, 200));
    assert_eq!(r.reset(), vec![mu(Middle, 300, 200), mods(KeyMods::NONE)]);
    assert_eq!(r.t.map, MapState::Idle);
    // Aim：放開右鍵，開火模式回 Off。
    let mut r = phone();
    let fire = r.widget(WidgetKind::Fire);
    r.down_px(9, fire);
    r.down(1, (300, 200));
    assert_eq!(r.reset(), vec![mu(Right, 300, 200), mods(KeyMods::NONE)]);
    assert_eq!(r.t.fire, FireMode::Off);
    r.at(100);
    assert!(r.mv(1, (310, 200)).is_empty());
    assert!(r.up_px(9, fire).is_empty());
    assert!(r.up(1, (310, 200)).is_empty());
    // 新的手指照常。
    r.at(200);
    assert!(r.down(3, (300, 200)).is_empty());
    assert!(is_pending(&r));
}

// ---- 開火模式 ----

#[test]
fn fire_01_off_press_to_hold() {
    let mut r = phone();
    let fire = r.widget(WidgetKind::Fire);
    assert!(r.down_px(9, fire).is_empty());
    assert_eq!(r.t.overlay().fire, FireState::Hold);
    assert!(r.t.overlay().widget(WidgetKind::Fire).unwrap().lit);
}

#[test]
fn fire_02_hold_quick_release_without_aim_to_latched() {
    let mut r = phone();
    let fire = r.widget(WidgetKind::Fire);
    r.down_px(9, fire);
    r.at(249);
    assert!(r.up_px(9, fire).is_empty());
    assert_eq!(r.t.overlay().fire, FireState::Latched);
    assert_eq!(r.requests(), vec![PlatformRequest::Haptic(HapticKind::Toggle)]);
}

#[test]
fn fire_03_hold_other_release_to_off() {
    // 250 ms：不鎖定。
    let mut r = phone();
    let fire = r.widget(WidgetKind::Fire);
    r.down_px(9, fire);
    r.at(250);
    assert!(r.up_px(9, fire).is_empty());
    assert_eq!(r.t.overlay().fire, FireState::Off);
    assert!(r.requests().is_empty());
    // 期間有瞄準：不鎖定（map_x_pending_fire_button_press_to_aim 也涵蓋）。
    let mut r = phone();
    r.down_px(9, fire);
    r.at(10);
    r.down(1, (300, 200));
    r.at(20);
    r.up(1, (300, 200));
    r.at(100);
    r.up_px(9, fire);
    assert_eq!(r.t.overlay().fire, FireState::Off);
    // 取消：不鎖定。
    let mut r = phone();
    r.down_px(9, fire);
    r.at(50);
    r.cancel_px(9, fire);
    assert_eq!(r.t.overlay().fire, FireState::Off);
}

#[test]
fn fire_04_latched_press_to_off() {
    let mut r = phone();
    latch(&mut r);
    let fire = r.widget(WidgetKind::Fire);
    r.at(500);
    assert!(r.down_px(9, fire).is_empty());
    assert_eq!(r.t.overlay().fire, FireState::Off);
    r.at(520);
    r.up_px(9, fire);
    assert_eq!(r.t.overlay().fire, FireState::Off, "解除的那一下放開不再鎖定");
    assert_eq!(count_haptics(&r.requests()), 2);
}

#[test]
fn fire_05_force_reset_to_off() {
    // 進入任何面板或選單自動解除鎖定；接續鈕不解除。
    let mut r = phone();
    r.tap_widget(8, WidgetKind::Queue);
    latch(&mut r);
    r.tap_widget(8, WidgetKind::Ipa);
    assert_eq!(r.t.overlay().fire, FireState::Off);
    assert!(r.t.overlay().queue_on);
    let mut r = phone();
    latch(&mut r);
    r.tap_widget(8, WidgetKind::System);
    assert_eq!(r.t.overlay().fire, FireState::Off);
    let mut r = phone();
    latch(&mut r);
    r.reset();
    assert_eq!(r.t.overlay().fire, FireState::Off);
}

// ---- 覆蓋層模式 ----

#[test]
fn mode_normal_is_default_widgets_first() {
    let r = phone();
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    assert_eq!(r.t.overlay().mode, OverlayMode::Normal);
    // 元件優先：浮動模式的元件蓋在地圖上，按到元件不進地圖手勢。
    let mut r = Rig::tablet(battle_snap());
    let pause = r.widget(WidgetKind::Pause);
    let l = r.t.viewport().to_logical(pause);
    assert!(r.t.viewport().in_canvas(l));
    assert_eq!(r.tap_px(1, pause), key(KeyCode::P));
    assert_eq!(r.t.map, MapState::Idle);
    // 圓形元件的外接矩形角落不算元件。
    let fire = r.t.overlay().widget(WidgetKind::Fire).unwrap().rect;
    r.at(100);
    r.down_px(1, (fire.x + 4.0, fire.y + 4.0));
    assert!(is_pending(&r));
}

#[test]
fn mode_panel_enter_exit_and_routing() {
    // 進入：IPA 鈕，強制歸零（開火中的右鍵放開）。
    let mut r = phone();
    r.down(1, (300, 200));
    r.at(350);
    r.tick();
    r.at(400);
    assert_eq!(r.tap_widget(9, WidgetKind::Ipa), vec![mu(Right, 300, 200), mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::Panel);
    assert!(r.t.overlay().widget(WidgetKind::Ipa).unwrap().lit);
    r.at(420);
    assert!(r.up(1, (300, 200)).is_empty());
    // 面板開著時碰地圖：只關面板，不進地圖手勢。
    r.at(500);
    assert_eq!(r.down(1, (630, 10)), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    assert!(r.up(1, (630, 10)).is_empty());
    // 開啟它的按鈕也算面板外：再按一次 IPA 鈕關閉。
    r.tap_widget(9, WidgetKind::Weapons);
    assert_eq!(r.t.overlay().panel.as_ref().unwrap().kind, PanelKind::Weapons);
    r.tap_widget(9, WidgetKind::Weapons);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 關閉鈕。
    r.tap_widget(9, WidgetKind::Ipa);
    let close =
        r.t.overlay().panel.as_ref().unwrap().items.iter().find(|i| i.kind == PanelItemKind::Close).unwrap().rect;
    assert_eq!(r.tap_px(1, close.center()), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 面板內但不在項目上：不關。
    r.tap_widget(9, WidgetKind::Ipa);
    let view = r.t.overlay().panel.clone().unwrap();
    assert!(r.tap_px(1, (view.rect.x + 2.0, view.rect.y + 2.0)).is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Panel);
    // 返回關閉面板。
    assert_eq!(r.back(), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 畫面代號改變。
    r.tap_widget(9, WidgetKind::Ipa);
    r.set_snap(menu_snap(ScreenId::Debrief));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    assert!(r.t.overlay().panel.is_none());
}

#[test]
fn mode_system_menu_enter_exit_and_routing() {
    let mut r = phone();
    r.tap_widget(9, WidgetKind::System);
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    // 只有選單收觸控：地圖、元件都不反應，選單外不關閉。
    assert!(r.tap_widget(1, WidgetKind::Pause).is_empty());
    assert!(r.down(1, (600, 380)).is_empty());
    r.at(50);
    assert!(r.up(1, (600, 380)).is_empty());
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    // 繼續鈕離開。
    let m = r.t.overlay().system_menu.clone().unwrap();
    let resume = m.items.iter().find(|i| i.action == SysAction::Resume).unwrap().rect.center();
    assert_eq!(r.tap_px(1, resume), key(KeyCode::P));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 返回進入、返回離開。
    r.back();
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    r.back();
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 從背景回到戰場。
    r.at(1000);
    let mut out = Vec::new();
    r.t.on_suspend(1000, &r.snap, &mut out);
    r.t.on_resume(1500, &r.snap, &mut out);
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
}

#[test]
fn mode_text_prompt_enter_exit_and_routing() {
    let mut s = menu_snap(ScreenId::LoadSave);
    s.text_capture =
        Some(crate::snapshot::TextCapture { text: "A".into(), max_bytes: 31, title: "存檔名稱".into() });
    s.zones = vec![zone(1, Rect::new(200, 100, 200, 20), ZoneKind::List { pitch: 20, rows: 1 }, ZoneFlags::NONE)];
    let mut r = Rig::phone(s);
    // 按住畫布時開對話框：強制歸零，那根手指不再點擊。
    r.down(1, (250, 110));
    r.tap_widget(2, WidgetKind::Input);
    assert_eq!(r.t.mode(), OverlayMode::TextPrompt);
    assert_eq!(r.t.overlay().mode, OverlayMode::TextPrompt);
    r.at(100);
    assert!(r.up(1, (250, 110)).is_empty());
    assert!(r.tap_widget(2, WidgetKind::Back).is_empty(), "對話框開著時元件也不收");
    assert!(r.back().is_empty());
    r.text(None);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

#[test]
fn mode_suspended_enter_exit() {
    // 戰場：未暫停時送 P，回來後顯示系統選單，由玩家按繼續。
    let mut r = phone();
    r.down(1, (300, 200));
    r.down(2, (400, 200));
    let mut out = Vec::new();
    r.t.on_suspend(10, &r.snap, &mut out);
    assert_eq!(out, cat(vec![vec![mu(Middle, 300, 200), mods(KeyMods::NONE)], key(KeyCode::P)]));
    assert_eq!(r.t.mode(), OverlayMode::Suspended);
    r.at(20);
    assert!(r.down(3, (300, 200)).is_empty());
    assert!(r.tap_widget(4, WidgetKind::Pause).is_empty());
    assert!(r.back().is_empty());
    let mut out = Vec::new();
    r.t.on_resume(30, &r.snap, &mut out);
    assert_eq!(out, vec![mods(KeyMods::NONE)], "已由翻譯層暫停：不再送 P");
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    r.at(40);
    let m = r.t.overlay().system_menu.clone().unwrap();
    let resume = m.items.iter().find(|i| i.action == SysAction::Resume).unwrap().rect.center();
    assert_eq!(r.tap_px(5, resume), key(KeyCode::P));
    // 選單畫面：只歸零，回來直接回 Normal。
    let mut r = Rig::phone(menu_snap(ScreenId::Map));
    let mut out = Vec::new();
    r.t.on_suspend(10, &r.snap, &mut out);
    assert_eq!(out, vec![mods(KeyMods::NONE)]);
    let mut out = Vec::new();
    r.t.on_resume(20, &r.snap, &mut out);
    assert!(out.is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

#[test]
fn mode_screen_change_force_resets() {
    // 選單：按住中的手指換畫面後不再點擊。
    let mut r = Rig::phone(menu_snap(ScreenId::Map));
    r.down(1, (300, 200));
    assert_eq!(r.set_snap(menu_snap(ScreenId::Brief)), vec![mods(KeyMods::NONE)]);
    r.at(100);
    assert!(r.up(1, (300, 200)).is_empty());
    // 戰場：捲動中的中鍵放開；接續鈕在離開戰場時關掉。
    let mut r = phone();
    r.tap_widget(9, WidgetKind::Queue);
    r.down(1, (300, 200));
    r.down(2, (400, 200));
    assert_eq!(r.set_snap(menu_snap(ScreenId::Debrief)), vec![mu(Middle, 300, 200), mods(KeyMods::NONE)]);
    assert!(!r.t.overlay().queue_on);
    assert_eq!(r.t.buttons & (BTN_MIDDLE | BTN_RIGHT), 0);
    // 同畫面的快照更新不歸零。
    let mut r = phone();
    r.down(1, (300, 200));
    assert!(r.set_snap(battle_snap()).is_empty());
    assert!(is_pending(&r));
}
