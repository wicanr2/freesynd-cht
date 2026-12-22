// SPDX-License-Identifier: GPL-3.0-or-later
//! 設計文件 9.5 節「選單畫面：手勢到事件」每一列。測試名稱開頭的 `r9_5_NN` 是表中第 NN 列。

use super::*;
use crate::input::{BTN_RIGHT, EngineInput};
use crate::overlay::{OverlayMode, PlatformRequest, SysAction, SysPage};
use crate::snapshot::{HotKey, TextCapture};
use fs_engine::system::app_cmd;

const BTN1: Rect = Rect::new(200, 100, 200, 20);
const BTN2: Rect = Rect::new(200, 140, 200, 20);
const NOSNAP: Rect = Rect::new(20, 300, 100, 80);
const LIST: Rect = Rect::new(420, 200, 180, 84);

fn snap(screen: ScreenId) -> TouchSnapshot {
    let mut s = menu_snap(screen);
    s.zones = vec![
        zone(1, BTN1, ZoneKind::Button, ZoneFlags::NONE),
        zone(2, BTN2, ZoneKind::Button, ZoneFlags::NONE),
        zone(3, NOSNAP, ZoneKind::Raw, ZoneFlags::NO_SNAP),
        zone(4, LIST, ZoneKind::List { pitch: 14, rows: 6 }, ZoneFlags::NONE),
    ];
    s
}

fn hotkey(key: KeyCode, label: &str, flags: ZoneFlags) -> HotKey {
    HotKey { key, zone: None, label: label.into(), flags }
}

fn offset(p: (f64, f64), dx: f64, dy: f64) -> (f64, f64) {
    (p.0 + dx, p.1 + dy)
}

/// 按下並在 100 ms 後放開同一點，回傳按下時的事件。
fn press_release(r: &mut Rig, l: (i32, i32)) -> Vec<EngineInput> {
    let t = r.now;
    let v = r.down(1, l);
    r.at(t + 100);
    r.up(1, l);
    r.at(t + 1000);
    v
}

/// 第 1 列，按下：`Move(resolve(p))`。落在區內原樣；12 dp 內夾進最近的區；`NO_SNAP` 不吸；都沒有用原座標。
#[test]
fn r9_5_01_press_moves_to_resolved_point() {
    let mut r = Rig::phone(snap(ScreenId::Map));
    assert_eq!(press_release(&mut r, (250, 110)), vec![mv(250, 110, 0)]);
    // 距 BTN1 下緣 6 px（5.4 dp），距 BTN2 15 px（13.5 dp）。
    assert_eq!(press_release(&mut r, (250, 125)), vec![mv(250, 119, 0)]);
    // 距 BTN1 14 px（12.6 dp），距 BTN2 7 px（6.3 dp）：取最近且在 12 dp 內的 BTN2。
    assert_eq!(press_release(&mut r, (250, 133)), vec![mv(250, 140, 0)]);
    assert_eq!(press_release(&mut r, (100, 200)), vec![mv(100, 200, 0)]);
    // 靠近 NO_SNAP 區不吸附；落在 NO_SNAP 區內原樣。
    assert_eq!(press_release(&mut r, (60, 297)), vec![mv(60, 297, 0)]);
    assert_eq!(press_release(&mut r, (60, 310)), vec![mv(60, 310, 0)]);
}

/// 第 1 列門檻：`ZONE_SLOP_DP` 含 12 dp。平板 2 dp/px，12 dp = 6 px。
#[test]
fn r9_5_01_zone_slop_boundary() {
    let mut r = Rig::tablet(snap(ScreenId::Map));
    assert_eq!(press_release(&mut r, (250, 125)), vec![mv(250, 119, 0)]);
    assert_eq!(press_release(&mut r, (250, 126)), vec![mv(250, 126, 0)]);
}

/// 第 1 列：落在畫布外的觸控只交給覆蓋層元件，不產生引擎事件。
#[test]
fn r9_5_01_outside_canvas_is_ignored() {
    let mut r = Rig::phone(snap(ScreenId::Map));
    let cr = r.t.viewport().canvas_rect;
    let p = (cr.x - 40.0, 650.0);
    assert!(r.down_px(1, p).is_empty());
    r.at(100);
    assert!(r.up_px(1, p).is_empty());
}

/// 第 2 列，移動：`Move(resolve(p))`，受 `MOTION_MIN_INTERVAL_MS` 節流。
#[test]
fn r9_5_02_move_follows_and_is_throttled() {
    let mut r = Rig::phone(snap(ScreenId::Map));
    assert_eq!(r.down(1, (250, 110)), vec![mv(250, 110, 0)]);
    r.at(5);
    assert!(r.mv(1, (260, 110)).is_empty());
    r.at(10);
    assert!(r.mv(1, (270, 110)).is_empty());
    r.at(15);
    assert!(r.tick().is_empty());
    r.at(16);
    assert_eq!(r.tick(), vec![mv(270, 110, 0)], "節流期滿送最新的位置");
    r.at(20);
    assert!(r.mv(1, (280, 110)).is_empty());
    r.at(40);
    assert_eq!(r.mv(1, (290, 110)), vec![mv(290, 110, 0)]);
    // 移動也做落點容錯。
    r.at(60);
    assert_eq!(r.mv(1, (250, 133)), vec![mv(250, 140, 0)]);
}

/// 第 3 列，放開：`MouseDown(Left, q)`、`MouseUp(Left, q)`，q 是最後一次 `Move` 的座標。
#[test]
fn r9_5_03_release_clicks_at_last_move() {
    let mut r = Rig::phone(snap(ScreenId::Map));
    r.down(1, (250, 110));
    r.at(20);
    assert_eq!(r.mv(1, (250, 150)), vec![mv(250, 150, 0)]);
    r.at(40);
    assert_eq!(r.up(1, (250, 150)), vec![md(MouseButton::Left, 250, 150), mu(MouseButton::Left, 250, 150)]);
    // 節流中的移動在點擊前先送出。
    r.at(100);
    r.down(1, (250, 110));
    r.at(105);
    assert!(r.mv(1, (260, 110)).is_empty());
    r.at(108);
    assert_eq!(
        r.up(1, (260, 110)),
        cat(vec![vec![mv(260, 110, 0)], vec![md(MouseButton::Left, 260, 110), mu(MouseButton::Left, 260, 110)]])
    );
}

fn select_snap() -> TouchSnapshot {
    let mut s = menu_snap(ScreenId::Select);
    // 9.7 節隊伍選擇畫面的非元件區域。
    s.zones = vec![
        zone(1, Rect::new(20, 84, 62, 67), ZoneKind::AgentSlot(0), ZoneFlags::RIGHT_CLICK),
        zone(2, Rect::new(82, 84, 59, 67), ZoneKind::AgentSlot(1), ZoneFlags::RIGHT_CLICK),
        zone(3, Rect::new(366, 308, 32, 32), ZoneKind::WeaponCell(0), ZoneFlags::RIGHT_DRAG),
    ];
    s
}

/// 第 4 列，長按（`RIGHT_CLICK`）：滿 400 ms 送右鍵按下與放開並震動，放開時不再送左鍵。
#[test]
fn r9_5_04_long_press_right_click() {
    let mut r = Rig::phone(select_snap());
    assert_eq!(r.down(1, (40, 100)), vec![mv(40, 100, 0)]);
    r.at(399);
    assert!(r.tick().is_empty());
    r.at(400);
    assert_eq!(r.tick(), vec![md(MouseButton::Right, 40, 100), mu(MouseButton::Right, 40, 100)]);
    assert_eq!(count_haptics(&r.requests()), 1);
    r.at(600);
    assert!(r.up(1, (40, 100)).is_empty());
    // 長按成立前移動達 12 dp：取消長按，放開送左鍵。
    r.at(1000);
    let p0 = r.px((40, 100));
    r.down_px(1, p0);
    r.at(1100);
    assert_eq!(r.move_px(1, offset(p0, r.dp(12.0), 0.0)), vec![mv(53, 100, 0)]);
    r.at(1500);
    assert!(r.tick().is_empty());
    assert_eq!(
        r.up_px(1, offset(p0, r.dp(12.0), 0.0)),
        vec![md(MouseButton::Left, 53, 100), mu(MouseButton::Left, 53, 100)]
    );
}

/// 第 5 列，長按後拖曳（`RIGHT_DRAG`）：成立時右鍵按下；移動送 `Move(p)` 不做容錯；放開送右鍵放開。
#[test]
fn r9_5_05_long_press_right_drag() {
    let mut r = Rig::phone(select_snap());
    assert_eq!(r.down(1, (370, 312)), vec![mv(370, 312, 0)]);
    r.at(400);
    assert_eq!(r.tick(), vec![md(MouseButton::Right, 370, 312)]);
    assert_eq!(count_haptics(&r.requests()), 1);
    // (100, 152) 在幹員格下緣外 2 px，一般移動會被夾進 (100, 150)。
    r.at(420);
    assert_eq!(r.mv(1, (100, 152)), vec![mv(100, 152, BTN_RIGHT)]);
    r.at(440);
    assert_eq!(r.up(1, (100, 152)), vec![mu(MouseButton::Right, 100, 152)]);
    // 短按是左鍵。
    r.at(1000);
    r.down(1, (370, 312));
    r.at(1100);
    assert_eq!(r.up(1, (370, 312)), vec![md(MouseButton::Left, 370, 312), mu(MouseButton::Left, 370, 312)]);
}

/// 第 6 列，清單精選：行距換算不足 48 dp 時，垂直位移每 48 dp 換一行，x 固定，結果夾在清單內，放開點擊。
#[test]
fn r9_5_06_list_fine_select() {
    let mut r = Rig::phone(snap(ScreenId::Research));
    let p0 = r.px((500, 205));
    assert_eq!(r.down_px(1, p0), vec![mv(500, 205, 0)]);
    r.at(20);
    assert_eq!(r.move_px(1, offset(p0, 0.0, r.dp(48.0))), vec![mv(500, 219, 0)], "48 dp 換一行（14 px）");
    r.at(40);
    assert_eq!(r.move_px(1, offset(p0, r.dp(20.0), r.dp(72.0))), vec![mv(500, 226, 0)], "x 不跟手指");
    r.at(60);
    assert_eq!(r.move_px(1, offset(p0, 0.0, 1000.0)), vec![mv(500, 283, 0)], "夾在清單內");
    let m = r.t.overlay().magnifier.expect("放大鏡");
    assert_eq!(m.src, Rect::new(420, 270, 180, 14));
    r.at(80);
    assert_eq!(
        r.up_px(1, offset(p0, 0.0, 1000.0)),
        vec![md(MouseButton::Left, 500, 283), mu(MouseButton::Left, 500, 283)]
    );
    assert!(r.t.overlay().magnifier.is_none());
}

/// 第 6 列：橫向位移超過 48 dp 取消，游標移到清單外，不送點擊。剛好 48 dp 不取消。
#[test]
fn r9_5_06_list_fine_cancel() {
    let mut r = Rig::phone(snap(ScreenId::Research));
    let p0 = r.px((500, 205));
    r.down_px(1, p0);
    r.at(20);
    assert!(r.move_px(1, offset(p0, r.dp(48.0), 0.0)).is_empty());
    r.at(40);
    assert_eq!(r.move_px(1, offset(p0, r.dp(48.5), 0.0)), vec![mv(419, 205, 0)]);
    r.at(60);
    assert!(r.move_px(1, offset(p0, 0.0, r.dp(48.0))).is_empty(), "取消後不再移動");
    r.at(80);
    assert!(r.up_px(1, offset(p0, 0.0, r.dp(48.0))).is_empty());
}

/// 第 6 列：行距換算已達 48 dp 的清單不啟用精選，依一般的按下、移動、放開處理。
#[test]
fn r9_5_06_list_wide_pitch_is_normal() {
    let mut s = menu_snap(ScreenId::LoadSave);
    s.zones = vec![zone(4, Rect::new(420, 200, 180, 72), ZoneKind::List { pitch: 24, rows: 3 }, ZoneFlags::NONE)];
    let mut r = Rig::tablet(s);
    let p0 = r.px((500, 205));
    r.down_px(1, p0);
    r.at(20);
    assert_eq!(r.move_px(1, offset(p0, 0.0, r.dp(48.0))), vec![mv(500, 229, 0)]);
    assert!(r.t.overlay().magnifier.is_none());
}

/// 第 7 列，快捷鈕（熱鍵）：`Key(k)`。
#[test]
fn r9_5_07_shortcut_hotkey() {
    let mut s = menu_snap(ScreenId::Main);
    s.hotkeys =
        vec![hotkey(KeyCode::F1, "公司設定", ZoneFlags::NONE), hotkey(KeyCode::F2, "開始任務", ZoneFlags::NONE)];
    let mut r = Rig::phone(s);
    assert_eq!(r.t.overlay().widget(WidgetKind::Shortcut(0)).unwrap().label, "公司設定");
    assert_eq!(r.tap_widget(1, WidgetKind::Shortcut(1)), key(KeyCode::F2));
    // 放開時手指已離開按鈕：不送。
    let p = r.widget(WidgetKind::Shortcut(0));
    r.down_px(1, p);
    assert!(r.up_px(1, offset(p, 0.0, r.dp(200.0))).is_empty());
}

/// 第 8 列，快捷鈕（代點）：帶 `PROMOTE` 的可點區，`Click(Left, 區域中心)`。被熱鍵指到的區不重複列出。
#[test]
fn r9_5_08_shortcut_promote() {
    let mut s = menu_snap(ScreenId::Brief);
    let mut z = zone(10, Rect::new(300, 50, 40, 10), ZoneKind::Button, ZoneFlags::PROMOTE);
    z.label = Some("情報".into());
    let mut z2 = zone(11, Rect::new(300, 70, 40, 10), ZoneKind::Button, ZoneFlags::PROMOTE);
    z2.label = Some("接受".into());
    s.zones = vec![z, z2];
    s.hotkeys = vec![HotKey { key: KeyCode::A, zone: Some(11), label: "接受".into(), flags: ZoneFlags::NONE }];
    let mut r = Rig::phone(s);
    let f = r.t.overlay();
    assert_eq!(f.shortcuts.len(), 2);
    assert_eq!(f.widget(WidgetKind::Shortcut(1)).unwrap().label, "情報");
    assert_eq!(r.tap_widget(1, WidgetKind::Shortcut(1)), click(MouseButton::Left, 320, 55, 0));
    assert_eq!(r.tap_widget(1, WidgetKind::Shortcut(0)), key(KeyCode::A));
}

/// 第 9 列，快捷鈕長按（`CTRL_VARIANT`）：`Ctrl{ Key(k) }`；短按仍是 `Key(k)`。
#[test]
fn r9_5_09_shortcut_long_press_ctrl_variant() {
    let mut s = menu_snap(ScreenId::Map);
    s.hotkeys = vec![hotkey(KeyCode::Up, "稅 +", ZoneFlags::CTRL_VARIANT)];
    let mut r = Rig::phone(s);
    let p = r.widget(WidgetKind::Shortcut(0));
    assert!(r.down_px(1, p).is_empty());
    r.at(100);
    assert_eq!(r.up_px(1, p), key(KeyCode::Up));
    r.at(1000);
    r.down_px(1, p);
    r.at(1399);
    assert!(r.tick().is_empty());
    r.at(1400);
    assert_eq!(r.tick(), ctrl(key(KeyCode::Up)));
    assert_eq!(count_haptics(&r.requests()), 1);
    r.at(1500);
    assert!(r.up_px(1, p).is_empty());
}

/// 第 9 列與第 10 列合用：`CTRL_VARIANT | REPEAT`，首次立即送 `Key(k)`，長按成立後依 `REPEAT` 重複 `Ctrl{ Key(k) }`。
#[test]
fn r9_5_09_ctrl_variant_then_repeat() {
    let mut s = menu_snap(ScreenId::Map);
    s.hotkeys = vec![hotkey(KeyCode::Down, "稅 −", ZoneFlags::CTRL_VARIANT | ZoneFlags::REPEAT)];
    let mut r = Rig::phone(s);
    let p = r.widget(WidgetKind::Shortcut(0));
    assert_eq!(r.down_px(1, p), key(KeyCode::Down));
    r.at(400);
    assert_eq!(r.tick(), ctrl(key(KeyCode::Down)));
    r.at(480);
    assert_eq!(r.tick(), ctrl(key(KeyCode::Down)));
    assert_eq!(count_haptics(&r.requests()), 1);
    r.at(500);
    assert!(r.up_px(1, p).is_empty());
}

/// 第 10 列，快捷鈕按住（`REPEAT`）：首次立即送，400 ms 後每 80 ms 再送；手指移出按鈕停止。
#[test]
fn r9_5_10_shortcut_hold_repeat() {
    let mut s = menu_snap(ScreenId::Brief);
    s.hotkeys = vec![hotkey(KeyCode::Right, "下頁", ZoneFlags::REPEAT)];
    let mut r = Rig::phone(s);
    let p = r.widget(WidgetKind::Shortcut(0));
    assert_eq!(r.down_px(1, p), key(KeyCode::Right));
    r.at(399);
    assert!(r.tick().is_empty());
    r.at(400);
    assert_eq!(r.tick(), key(KeyCode::Right));
    r.at(479);
    assert!(r.tick().is_empty());
    r.at(480);
    assert_eq!(r.tick(), key(KeyCode::Right));
    r.at(600);
    assert_eq!(r.tick(), key(KeyCode::Right), "560 到期；640 未到");
    r.at(610);
    assert!(r.up_px(1, p).is_empty(), "放開不再送");
    // 移出按鈕即停止。
    r.at(1000);
    assert_eq!(r.down_px(1, p), key(KeyCode::Right));
    r.at(1100);
    assert!(r.move_px(1, offset(p, 0.0, r.dp(300.0))).is_empty());
    r.at(1600);
    assert!(r.tick().is_empty());
    assert!(r.up_px(1, offset(p, 0.0, r.dp(300.0))).is_empty());
}

/// 第 10 列延伸到畫布：帶 `REPEAT` 的可點區按下立即點擊，之後重複。
#[test]
fn r9_5_10_canvas_zone_repeat() {
    let mut s = menu_snap(ScreenId::Brief);
    s.zones = vec![zone(1, Rect::new(504, 220, 40, 40), ZoneKind::Raw, ZoneFlags::REPEAT)];
    let mut r = Rig::phone(s);
    let down = vec![mv(520, 240, 0), md(MouseButton::Left, 520, 240), mu(MouseButton::Left, 520, 240)];
    assert_eq!(r.down(1, (520, 240)), down);
    r.at(400);
    assert_eq!(r.tick(), vec![md(MouseButton::Left, 520, 240), mu(MouseButton::Left, 520, 240)]);
    r.at(450);
    assert!(r.up(1, (520, 240)).is_empty());
}

fn brief_snap() -> TouchSnapshot {
    let mut s = menu_snap(ScreenId::Brief);
    s.zones = vec![zone(5, Rect::new(140, 60, 360, 200), ZoneKind::PageText, ZoneFlags::NONE)];
    s
}

/// 第 11 列，簡報內文橫向滑動 ≥ 48 dp：向左滑 `Key(Right)`，向右滑 `Key(Left)`，之後不再點擊。
#[test]
fn r9_5_11_brief_swipe_pages() {
    let mut r = Rig::phone(brief_snap());
    let p0 = r.px((300, 150));
    assert_eq!(r.down_px(1, p0), vec![mv(300, 150, 0)]);
    r.at(20);
    assert_eq!(r.move_px(1, offset(p0, -r.dp(48.0), 0.0)), key(KeyCode::Right));
    r.at(40);
    assert!(r.move_px(1, offset(p0, -r.dp(120.0), 0.0)).is_empty());
    r.at(60);
    assert!(r.up_px(1, offset(p0, -r.dp(120.0), 0.0)).is_empty());
    r.at(1000);
    r.down_px(1, p0);
    r.at(1020);
    assert_eq!(r.move_px(1, offset(p0, r.dp(60.0), 0.0)), key(KeyCode::Left));
    r.at(1040);
    r.up_px(1, offset(p0, r.dp(60.0), 0.0));
    // 47 dp：不翻頁，依一般放開點擊。
    r.at(2000);
    r.down_px(1, p0);
    r.at(2020);
    assert_eq!(r.move_px(1, offset(p0, r.dp(47.0), 0.0)), vec![mv(352, 150, 0)]);
    r.at(2040);
    assert_eq!(
        r.up_px(1, offset(p0, r.dp(47.0), 0.0)),
        vec![md(MouseButton::Left, 352, 150), mu(MouseButton::Left, 352, 150)]
    );
}

/// 第 12 列，Android 返回：`screen != Gameplay` 送 `Key(Escape)`。返回鈕相同。
#[test]
fn r9_5_12_back_sends_escape() {
    let mut r = Rig::phone(snap(ScreenId::Map));
    assert_eq!(r.back(), key(KeyCode::Escape));
    assert_eq!(r.tap_widget(1, WidgetKind::Back), key(KeyCode::Escape));
    // 文字欄位有焦點但對話框沒開（例如載入與儲存選了格）：仍送 Esc，與鍵盤 Esc 相同。
    let mut s = snap(ScreenId::LoadSave);
    s.text_capture = Some(TextCapture { text: String::new(), max_bytes: 31, title: "存檔名稱".into() });
    let mut r = Rig::phone(s);
    assert_eq!(r.back(), key(KeyCode::Escape));
    // 對話框開著時返回由對話框處理。
    r.tap_widget(1, WidgetKind::Input);
    assert_eq!(r.t.mode(), OverlayMode::TextPrompt);
    assert!(r.back().is_empty());
}

fn sys_item(r: &Rig, a: SysAction) -> (f64, f64) {
    let m = r.t.overlay().system_menu.as_ref().expect("系統選單");
    m.items.iter().find(|i| i.action == a).expect("項目").rect.center()
}

/// 第 13 列，主選單按返回：顯示離開確認，確認後 `Key(F5)`。
#[test]
fn r9_5_13_back_on_main_confirms_exit() {
    let mut r = Rig::phone(menu_snap(ScreenId::Main));
    assert_eq!(r.back(), vec![mods(KeyMods::NONE)], "進入系統選單時強制歸零");
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::ConfirmExit);
    let ok = sys_item(&r, SysAction::Confirm);
    assert_eq!(r.tap_px(1, ok), key(KeyCode::F5));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 取消與再按返回都關閉確認，不送鍵。
    r.back();
    let cancel = sys_item(&r, SysAction::Cancel);
    assert!(r.tap_px(1, cancel).is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    r.back();
    assert!(r.back().is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

fn resume_snap(screen: ScreenId) -> TouchSnapshot {
    let mut s = menu_snap(screen);
    s.resume_offer = true;
    s
}

/// 8.3 節冷啟動：有較新的自動存檔時，主選單第一次出現就詢問接續，確認送 `App(RESUME_AUTO_SAVE)`。每次啟動只問一次。
#[test]
fn cold_start_asks_resume_once_on_main() {
    let mut r = Rig::phone(resume_snap(ScreenId::Fli));
    assert_eq!(r.t.mode(), OverlayMode::Normal, "片頭不問");
    r.set_snap(resume_snap(ScreenId::Main));
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::ConfirmResume);
    let ok = sys_item(&r, SysAction::Confirm);
    assert_eq!(r.tap_px(1, ok), vec![EngineInput::App { cmd: app_cmd::RESUME_AUTO_SAVE }]);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 離開再回到主選單，即使快照仍帶 resume_offer 也不再問
    r.set_snap(menu_snap(ScreenId::Map));
    r.set_snap(resume_snap(ScreenId::Main));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 返回鍵照舊是離開確認
    r.back();
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::ConfirmExit);
}

/// 接續詢問按取消或返回：關閉，不送任何事件。
#[test]
fn cold_start_resume_cancel_or_back_sends_nothing() {
    let mut r = Rig::phone(resume_snap(ScreenId::Main));
    assert_eq!(r.t.overlay().system_menu.as_ref().unwrap().page, SysPage::ConfirmResume);
    let cancel = sys_item(&r, SysAction::Cancel);
    assert!(r.tap_px(1, cancel).is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);

    let mut r = Rig::phone(resume_snap(ScreenId::Main));
    assert!(r.back().is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    // 沒有可接續的進度時不問
    let r = Rig::phone(menu_snap(ScreenId::Main));
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

fn conf_snap(text: &str, max: u16) -> TouchSnapshot {
    let mut s = menu_snap(ScreenId::Conf);
    s.text_capture = Some(TextCapture { text: text.into(), max_bytes: max, title: "公司名稱".into() });
    s
}

/// 第 14 列，文字輸入結果：`Key(End)`、`Key(Backspace)` 重複舊字數次、每個字一個 `Text`。
#[test]
fn r9_5_14_text_result_replaces_field() {
    let mut r = Rig::phone(conf_snap("ABC", 16));
    // 公司設定的命名子面板進入時自動開對話框。
    assert_eq!(
        r.requests(),
        vec![PlatformRequest::PromptText {
            request_id: 1,
            title: "公司名稱".into(),
            initial: "ABC".into(),
            max_bytes: 16
        }]
    );
    assert_eq!(r.t.mode(), OverlayMode::TextPrompt);
    let expect = cat(vec![
        key(KeyCode::End),
        key(KeyCode::Backspace),
        key(KeyCode::Backspace),
        key(KeyCode::Backspace),
        vec![EngineInput::Text { ch: '梟' }, EngineInput::Text { ch: '雄' }],
    ]);
    assert_eq!(r.text(Some("梟雄")), expect);
    assert_eq!(r.t.mode(), OverlayMode::Normal);
    assert!(r.tick().is_empty() && r.requests().is_empty(), "焦點沒變，不再自動開");
    // 取消：不送。
    assert!(r.text(None).is_empty());
    // 空字串：清空欄位。
    assert_eq!(
        r.text(Some("")),
        cat(vec![key(KeyCode::End), key(KeyCode::Backspace), key(KeyCode::Backspace), key(KeyCode::Backspace)])
    );
    // 控制字元略過。
    assert_eq!(r.text(Some("A\nB")).iter().filter(|e| matches!(e, EngineInput::Text { .. })).count(), 2);
}

/// 第 14 列：字集外的字略過並要求 Toast；超過上限的字截掉。
#[test]
fn r9_5_14_text_result_filters_and_truncates() {
    let mut r = Rig::phone(conf_snap("", 6));
    r.requests();
    r.t.set_charset_filter(Box::new(|c| c != '雄'));
    let texts = |v: Vec<EngineInput>| -> String {
        v.into_iter()
            .filter_map(|e| match e {
                EngineInput::Text { ch } => Some(ch),
                _ => None,
            })
            .collect()
    };
    assert_eq!(texts(r.text(Some("梟雄天下"))), "梟天");
    assert_eq!(r.requests(), vec![PlatformRequest::Toast { dropped: 1 }]);
    let v = r.text(Some("ab"));
    assert_eq!(v[..2], key(KeyCode::End)[..], "舊字 0 個：只有 End");
    assert_eq!(texts(v), "ab");
}

/// 4.3 節：文字欄位有焦點時，字母熱鍵隱藏，輸入鈕出現；按輸入鈕才開對話框（載入與儲存）。對話框開著時觸控忽略。
#[test]
fn text_focus_hides_letter_hotkeys_and_shows_input() {
    let mut s = snap(ScreenId::LoadSave);
    s.hotkeys = vec![hotkey(KeyCode::L, "載入", ZoneFlags::NONE), hotkey(KeyCode::Escape, "選單", ZoneFlags::NONE)];
    let mut r = Rig::phone(s.clone());
    assert_eq!(r.t.overlay().shortcuts.len(), 2);
    assert!(!r.has_widget(WidgetKind::Input));
    s.text_capture = Some(TextCapture { text: "存檔一".into(), max_bytes: 31, title: "存檔名稱".into() });
    r.set_snap(s);
    assert!(r.requests().is_empty(), "載入與儲存不自動開");
    let f = r.t.overlay();
    assert_eq!(f.shortcuts.len(), 1);
    assert_eq!(f.shortcuts[0].label, "選單");
    assert!(r.has_widget(WidgetKind::Input));
    let input = r.widget(WidgetKind::Input);
    assert_eq!(r.tap_px(1, input), vec![mods(KeyMods::NONE)]);
    assert!(
        matches!(&r.requests()[..], [PlatformRequest::PromptText { initial, max_bytes: 31, .. }] if initial == "存檔一")
    );
    assert_eq!(r.t.mode(), OverlayMode::TextPrompt);
    assert!(r.down(2, (250, 110)).is_empty());
    assert!(r.up(2, (250, 110)).is_empty());
    let v = r.text(Some("新"));
    assert_eq!(v.len(), 2 + 3 * 2 + 1);
}

/// 5.2 節隊伍選擇：帶 `OFF_HAND` 的代點鈕（全員套用）放副手側，接在返回鈕下方。
#[test]
fn off_hand_shortcut_goes_to_off_hand_column() {
    let mut s = menu_snap(ScreenId::Select);
    let mut z = zone(7, Rect::new(20, 151, 121, 11), ZoneKind::Raw, ZoneFlags::PROMOTE | ZoneFlags::OFF_HAND);
    z.label = Some("全員套用".into());
    s.zones = vec![z];
    s.hotkeys = vec![hotkey(KeyCode::A, "接受", ZoneFlags::NONE), hotkey(KeyCode::M, "選單", ZoneFlags::NONE)];
    let mut r = Rig::phone(s);
    let back = r.t.overlay().widget(WidgetKind::Back).unwrap().rect;
    let all = r.t.overlay().widget(WidgetKind::Shortcut(2)).unwrap().rect;
    assert_eq!(all.x, back.x);
    assert_eq!(all.y, back.bottom() + r.dp(6.0));
    assert_eq!(r.tap_widget(1, WidgetKind::Shortcut(2)), click(MouseButton::Left, 80, 156, 0));
}

/// 選單畫面的系統選單：音效開關直接送 F10，不需包 P。
#[test]
fn menu_system_menu_sound_keys() {
    let mut r = Rig::phone(menu_snap(ScreenId::Map));
    assert_eq!(r.tap_widget(1, WidgetKind::System), vec![mods(KeyMods::NONE)]);
    assert_eq!(r.t.mode(), OverlayMode::SystemMenu);
    let m = r.t.overlay().system_menu.as_ref().unwrap();
    assert!(m.items.iter().all(|i| !matches!(i.action, SysAction::Abort | SysAction::SelfDestruct)));
    let p = sys_item(&r, SysAction::ToggleSound);
    assert_eq!(r.tap_px(1, p), key(KeyCode::F10));
    let p = sys_item(&r, SysAction::MusicDown);
    assert_eq!(r.tap_px(1, p), cat(vec![vec![mods(KeyMods::SHIFT)], key(KeyCode::Minus), vec![mods(KeyMods::NONE)]]));
    let p = sys_item(&r, SysAction::Resume);
    assert!(r.tap_px(1, p).is_empty());
    assert_eq!(r.t.mode(), OverlayMode::Normal);
}

/// 上限以 UTF-8 位元組計（存檔欄位固定 16 位元組）。放不下的那個字起全部截掉，不跳過它收後面較短的字。
#[test]
fn text_result_is_cut_at_the_byte_limit() {
    let mut r = Rig::phone(conf_snap("", 16));
    r.requests();
    let texts = |v: Vec<EngineInput>| -> String {
        v.into_iter().filter_map(|e| if let EngineInput::Text { ch } = e { Some(ch) } else { None }).collect()
    };
    assert_eq!(texts(r.text(Some("極道梟雄公司A"))), "極道梟雄公");
    assert_eq!(texts(r.text(Some("ABCDEFGHIJKLMNOPQ"))), "ABCDEFGHIJKLMNOP");
}
