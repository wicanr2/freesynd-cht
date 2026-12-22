// SPDX-License-Identifier: GPL-3.0-or-later
//! 座標換算（9.2 節）、畫布擺放（4.1 節）、模式（4.2 節）、元件規格（4.3 節）、安全區（4.4 節）。

use super::*;
use crate::consts::*;
use crate::geometry::{PxRect, Viewport};
use crate::overlay::Shape;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

fn phone_insets() -> Insets {
    Insets { left: 64, ..Default::default() }
}

/// 4.1 節表的一列：視窗、安全區、畫布、縮放 dp/px、畫布大小 dp、單側黑邊 dp、是否停靠。
type Row41 = ((u32, u32), Insets, (u16, u16), f64, (f64, f64), f64, bool);

/// 4.1 節的四列：縮放、畫布大小、單側黑邊、模式。
#[test]
fn table_4_1_canvas_placement() {
    let rows: [Row41; 4] = [
        ((1600, 720), phone_insets(), (640, 400), 0.90, (576.0, 360.0), 96.0, true),
        ((1600, 720), phone_insets(), (640, 480), 0.75, (480.0, 360.0), 144.0, true),
        ((2560, 1600), Insets::default(), (640, 400), 2.00, (1280.0, 800.0), 0.0, false),
        ((2560, 1600), Insets::default(), (640, 480), 5.0 / 3.0, (3200.0 / 3.0, 800.0), 320.0 / 3.0, true),
    ];
    for (win, ins, canvas, scale_dp, size_dp, bar_dp, docked) in rows {
        let vp = Viewport::new(win, ins, 2.0, canvas);
        assert!(close(vp.canvas_dp_per_px(), scale_dp), "{canvas:?} 縮放 {}", vp.canvas_dp_per_px());
        assert!(close(vp.px_to_dp(vp.canvas_rect.w), size_dp.0));
        assert!(close(vp.px_to_dp(vp.canvas_rect.h), size_dp.1));
        assert!(close(vp.bar_dp(), bar_dp), "{canvas:?} 黑邊 {}", vp.bar_dp());
        assert_eq!(vp.is_docked(), docked);
    }
    // 表中四捨五入的值：1067 dp、107 dp。
    let vp = Viewport::new((2560, 1600), Insets::default(), 2.0, (640, 480));
    assert_eq!(vp.px_to_dp(vp.canvas_rect.w).round(), 1067.0);
    assert_eq!(vp.bar_dp().round(), 107.0);
}

/// 9.2 節：logical = floor((touch_px − origin) / scale_px)，引擎座標夾在畫布內，畫布外不算。
#[test]
fn logical_is_floor_and_clamped() {
    let vp = Viewport::new((1600, 720), phone_insets(), 2.0, (640, 400));
    assert_eq!(vp.canvas_rect, PxRect::new(256.0, 0.0, 1152.0, 720.0));
    assert_eq!(vp.to_logical((256.0, 0.0)), (0, 0));
    assert_eq!(vp.to_logical((256.0 + 1.79, 1.79)), (0, 0));
    assert_eq!(vp.to_logical((256.0 + 1.8, 1.8)), (1, 1));
    assert_eq!(vp.to_logical((255.9, 0.0)), (-1, 0));
    assert!(!vp.in_canvas(vp.to_logical((255.9, 0.0))));
    assert_eq!(vp.to_canvas((255.9, -3.0)), (0, 0));
    assert_eq!(vp.to_logical((1407.99, 719.99)), (639, 399));
    assert!(!vp.in_canvas(vp.to_logical((1408.0, 100.0))));
    assert_eq!(vp.to_canvas((1500.0, 900.0)), (639, 399));
}

/// 9.2 節：只扣左右瀏海，上下 inset 不影響。
#[test]
fn insets_only_left_and_right() {
    let a = Viewport::new((1600, 720), Insets { left: 64, top: 50, right: 0, bottom: 40 }, 2.0, (640, 400));
    let b = Viewport::new((1600, 720), phone_insets(), 2.0, (640, 400));
    assert_eq!(a.canvas_rect, b.canvas_rect);
    // 兩側都有瀏海：可用寬 1600 − 64 − 64，畫布仍置中於可用矩形。
    let c = Viewport::new((1600, 720), Insets { left: 64, right: 64, ..Default::default() }, 2.0, (640, 400));
    assert_eq!(c.usable, PxRect::new(64.0, 0.0, 1472.0, 720.0));
    assert!(close(c.canvas_rect.x, 64.0 + (1472.0 - 1152.0) / 2.0));
    // inset 比視窗還寬時不出負值。
    let d = Viewport::new((100, 100), Insets { left: 80, right: 80, ..Default::default() }, 1.0, (640, 400));
    assert!(d.usable.w >= 0.0);
}

/// 多種視窗比例：寬螢幕左右置中、高螢幕上下置中。
#[test]
fn window_aspect_ratios() {
    let wide = Viewport::new((2000, 600), Insets::default(), 1.0, (640, 400));
    assert!(close(wide.scale_px, 1.5));
    assert_eq!(wide.canvas_rect, PxRect::new(520.0, 0.0, 960.0, 600.0));
    let tall = Viewport::new((1000, 1200), Insets::default(), 1.0, (640, 400));
    assert!(close(tall.scale_px, 1.5625));
    assert!(close(tall.canvas_rect.y, 287.5));
    assert_eq!(tall.to_logical((0.0, 287.5)), (0, 0));
    assert_eq!(tall.bar_px(), 0.0);
    // 戰場畫布（ADR 0003：視野擴張到扣掉控制列的區域）：寬畫布也照同一公式。
    let battle = Viewport::new((1600, 720), phone_insets(), 2.0, (592, 360));
    assert!(close(battle.scale_px, 2.0));
    assert!(close(battle.bar_dp(), 88.0));
    assert!(battle.is_docked());
}

/// dp_scale 不同時，dp 換算、停靠判定、面板直接點都跟著變。
#[test]
fn dp_scale_variants() {
    let three = Viewport::new((2400, 1080), Insets::default(), 3.0, (640, 400));
    assert!(close(three.canvas_dp_per_px(), 0.9));
    assert!(close(three.bar_dp(), 112.0));
    assert!(three.is_docked());
    assert!(!three.panel_direct());
    let one = Viewport::new((2400, 1080), Insets::default(), 1.0, (640, 400));
    assert!(close(one.canvas_dp_per_px(), 2.7));
    assert!(one.is_docked());
    assert!(one.panel_direct(), "縮放達 1.5 dp/px，停靠模式也可直接點面板");
    assert!(close(one.dist_dp((0.0, 0.0), (30.0, 40.0)), 50.0));
    assert!(close(three.dist_dp((0.0, 0.0), (30.0, 40.0)), 50.0 / 3.0));
    // 無效的 dp_scale 當作 1。
    for bad in [0.0, -2.0, f32::NAN] {
        assert_eq!(Viewport::new((800, 600), Insets::default(), bad, (640, 400)).dp_scale, 1.0);
    }
    // 視窗尚未就緒。
    let zero = Viewport::new((0, 0), Insets::default(), 2.0, (640, 400));
    assert!(zero.scale_px > 0.0);
    let _ = zero.to_logical((10.0, 10.0));
}

/// 停靠門檻：黑邊剛好 88 dp 算停靠，少一點算浮動。PANEL_DIRECT_MIN_SCALE 剛好 1.5 算可直接點。
#[test]
fn dock_and_panel_thresholds() {
    // 可用寬 = 640 × s + 2 × 88 dp。dp_scale 1、s = 1：816 × 400。
    let at = Viewport::new((816, 400), Insets::default(), 1.0, (640, 400));
    assert!(close(at.bar_dp(), DOCK_MIN_BAR_DP));
    assert!(at.is_docked());
    let below = Viewport::new((815, 400), Insets::default(), 1.0, (640, 400));
    assert!(!below.is_docked());
    // 縮放 1.5 dp/px：畫布 960 × 600，黑邊 88。
    let s15 = Viewport::new((1136, 600), Insets::default(), 1.0, (640, 400));
    assert!(s15.is_docked());
    assert!(close(s15.canvas_dp_per_px(), PANEL_DIRECT_MIN_SCALE));
    assert!(s15.panel_direct());
    let s14 = Viewport::new((1136, 599), Insets::default(), 1.0, (640, 400));
    assert!(s14.is_docked() && !s14.panel_direct());
}

/// 4.4 節：起點在螢幕左右邊緣 16 dp 內的觸控不進翻譯層。
#[test]
fn edge_guard_drops_whole_touch() {
    let vp = Viewport::new((2560, 1600), Insets::default(), 2.0, (640, 400));
    assert!(vp.in_edge_guard((31.9, 500.0)));
    assert!(!vp.in_edge_guard((32.0, 500.0)));
    assert!(vp.in_edge_guard((2560.0 - 31.9, 500.0)));
    assert!(!vp.in_edge_guard((2560.0 - 32.0, 500.0)));
    // 平板浮動模式畫布貼齊螢幕：邊緣保護內按地圖不產生任何事件，放開也一樣。
    let mut r = Rig::tablet(battle_snap());
    let p = (2560.0 - 20.0, 800.0);
    assert!(r.down_px(1, p).is_empty());
    r.at(100);
    assert!(r.up_px(1, p).is_empty());
    // 保護外同一列可以點。
    let q = (2560.0 - 40.0, 800.0);
    r.at(200);
    r.down_px(2, q);
    r.at(250);
    let l = r.t.viewport().to_logical(q);
    assert_eq!(r.up_px(2, q), click(MouseButton::Left, l.0, l.1, 0));
}

/// 4.4 節：覆蓋層元件優先於邊緣保護。手機戰場（2400 × 1080 px、2.625 px/dp、兩側各 104 dp）的停靠欄
/// 元件離螢幕邊緣 8 dp，有 8 dp 落在保護帶內，按那一段也要有反應。
#[test]
fn edge_guard_spares_widgets() {
    let mut s = battle_snap();
    s.canvas = (927, 540);
    let mut r = Rig::new((2400, 1080), Insets::default(), 2.625, s, TouchSettings::default());
    assert!(r.t.viewport().is_docked());
    let pause = r.t.overlay().widget(WidgetKind::Pause).unwrap().rect;
    let p = (pause.right() - 1.0, pause.center().1);
    assert!(r.t.viewport().in_edge_guard(p), "暫停鈕右緣應在保護帶內：{pause:?}");
    assert_eq!(r.tap_px(1, p), key(KeyCode::P));
    // 從保護帶內按在元件上、滑出元件再放開：不動作。
    r.at(100);
    r.down_px(2, p);
    r.at(150);
    let out = (p.0 - r.dp(200.0), p.1);
    assert!(r.move_px(2, out).is_empty());
    r.at(200);
    assert!(r.up_px(2, out).is_empty());
}

/// 9.2 節：相對位移保留小數。
#[test]
fn rel_delta_keeps_fraction() {
    let mut r = Rig::phone(battle_snap());
    r.down(1, (300, 200));
    let p0 = r.px((300, 200));
    r.at(20);
    r.move_px(1, (p0.0 + r.dp(12.0), p0.1));
    r.at(40);
    let ev = r.move_px(1, (p0.0 + r.dp(12.0) + 10.0, p0.1 + 5.0));
    let EngineInput::MouseMotionRel { dx, dy, buttons } = ev[0] else { panic!("{ev:?}") };
    assert!((dx - (-(10.0 / 1.8) / 3.0) as f32).abs() < 1e-5, "{dx}");
    assert!((dy - (-(5.0 / 1.8) / 3.0) as f32).abs() < 1e-5, "{dy}");
    assert_eq!(buttons, crate::input::BTN_MIDDLE);
}

/// 4.3 節：手機選單畫面，停靠在兩側黑邊：系統鈕在副手側頂端，返回鈕在其下，快捷鈕在主手側。
#[test]
fn docked_menu_widgets() {
    let mut s = menu_snap(ScreenId::Main);
    s.hotkeys = (1..=5)
        .map(|n| crate::snapshot::HotKey {
            key: KeyCode::function(n).unwrap(),
            zone: None,
            label: format!("F{n}"),
            flags: ZoneFlags::NONE,
        })
        .collect();
    let r = Rig::phone(s);
    let f = r.t.overlay();
    assert!(f.docked);
    let sys = f.widget(WidgetKind::System).unwrap().rect;
    let back = f.widget(WidgetKind::Back).unwrap().rect;
    // 黑邊 192 px、元件 176 px：置中只剩 8 px，改貼齊可用矩形外緣 8 dp（16 px），右緣剛好貼著畫布。
    assert_eq!(sys, PxRect::new(64.0 + 16.0, 16.0, 176.0, 96.0));
    assert_eq!(back.y, sys.bottom() + 8.0);
    for i in 0..5u16 {
        let w = f.widget(WidgetKind::Shortcut(i)).unwrap().rect;
        assert_eq!(w.x, 1600.0 - 16.0 - 176.0);
        assert!(w.right() <= 1600.0 - 16.0);
        assert!(w.x >= r.t.viewport().canvas_rect.right());
        assert_eq!(w.y, 16.0 + i as f64 * (96.0 + 12.0), "快捷鈕間距 6 dp");
    }
    assert!(f.widgets.iter().all(|w| w.alpha == 1.0), "停靠模式不透明");
}

/// 4.3 節：左右手對調，兩側欄位互換。
#[test]
fn swap_hands_swaps_columns_and_mirrors_floating() {
    let s = TouchSettings { swap_hands: true, ..Default::default() };
    let r = Rig::phone(battle_snap()).with_settings(s);
    let fire = r.t.overlay().widget(WidgetKind::Fire).unwrap().rect;
    let agent = r.t.overlay().widget(WidgetKind::Agent(0)).unwrap().rect;
    let cr = r.t.viewport().canvas_rect;
    assert!(fire.right() <= cr.x, "主手側改到左側");
    assert!(agent.x >= cr.right());
    // 浮動：以地圖區中線鏡射，不蓋住原版左側面板。
    let normal = Rig::tablet(battle_snap());
    let swapped = Rig::tablet(battle_snap()).with_settings(s);
    let map = normal.t.viewport().logical_rect_to_px(Rect::new(128, 0, 512, 400));
    let a = normal.t.overlay().widget(WidgetKind::Fire).unwrap().rect;
    let b = swapped.t.overlay().widget(WidgetKind::Fire).unwrap().rect;
    assert_eq!(b, a.mirrored_in(&map));
    assert_eq!(b.x, map.x + 16.0);
}

/// 4.3 節：浮動模式（平板）戰場元件位置與形狀。
#[test]
fn floating_battle_widgets() {
    let r = Rig::tablet(battle_snap());
    let f = r.t.overlay();
    assert!(!f.docked);
    let map = r.t.viewport().logical_rect_to_px(Rect::new(128, 0, 512, 400));
    let sys = f.widget(WidgetKind::System).unwrap();
    assert_eq!(sys.rect, PxRect::new(map.right() - 16.0 - 112.0, 16.0, 112.0, 112.0));
    let pause = f.widget(WidgetKind::Pause).unwrap();
    assert_eq!(pause.rect.right(), sys.rect.x - 16.0);
    let all = f.widget(WidgetKind::SelectAll).unwrap();
    assert_eq!(all.rect, PxRect::new(map.x + 16.0, 16.0, 152.0, 112.0));
    let fire = f.widget(WidgetKind::Fire).unwrap();
    assert_eq!(fire.shape, Shape::Circle);
    assert_eq!(fire.rect.w, 216.0);
    assert_eq!(fire.rect.bottom(), map.bottom() - 16.0);
    let queue = f.widget(WidgetKind::Queue).unwrap();
    assert_eq!(queue.shape, Shape::Circle);
    assert_eq!(queue.rect.w, 152.0);
    assert_eq!(queue.rect.center().0, fire.rect.center().0);
    for k in [WidgetKind::Agent(0), WidgetKind::Ipa, WidgetKind::Weapons, WidgetKind::Back, WidgetKind::Continue] {
        assert!(f.widget(k).is_none(), "{k:?} 在浮動模式不顯示");
    }
    assert!(f.widgets.iter().all(|w| w.alpha == OVERLAY_ALPHA_IDLE));
}

/// 4.3 節：所有元件至少 48×48 dp；停靠欄同一欄的元件不重疊，間距至少 4 dp，距可用矩形邊緣至少 8 dp。
#[test]
fn widget_size_and_spacing_rules() {
    let mut ended = battle_snap();
    ended.battle.as_mut().unwrap().ended = true;
    for r in
        [Rig::phone(battle_snap()), Rig::tablet(battle_snap()), Rig::phone(ended), Rig::phone(menu_snap(ScreenId::Map))]
    {
        let vp = *r.t.viewport();
        let ws = &r.t.overlay().widgets;
        for w in ws {
            assert!(vp.px_to_dp(w.rect.w) + 1e-9 >= MIN_TARGET_DP, "{:?}", w.kind);
            assert!(vp.px_to_dp(w.rect.h) + 1e-9 >= MIN_TARGET_DP, "{:?}", w.kind);
            assert!(w.rect.y - vp.usable.y + 1e-9 >= vp.dp_to_px(EDGE_MARGIN_DP), "{:?}", w.kind);
            assert!(vp.usable.bottom() - w.rect.bottom() + 1e-9 >= vp.dp_to_px(EDGE_MARGIN_DP), "{:?}", w.kind);
        }
        for (i, a) in ws.iter().enumerate() {
            for b in &ws[i + 1..] {
                let same_col = (a.rect.x - b.rect.x).abs() < 1e-9;
                if same_col && a.kind != WidgetKind::Continue && b.kind != WidgetKind::Continue {
                    let gap = if a.rect.y < b.rect.y { b.rect.y - a.rect.bottom() } else { a.rect.y - b.rect.bottom() };
                    assert!(vp.px_to_dp(gap) + 1e-9 >= WIDGET_GAP_DP, "{:?} {:?} 間距 {gap}", a.kind, b.kind);
                }
            }
        }
    }
}

/// 4.2 節：浮動模式透明度。閒置 60%，按下 90%，手指在地圖上操作時其他元件 25%。
#[test]
fn floating_alpha_states() {
    let mut r = Rig::tablet(battle_snap());
    let pause = r.widget(WidgetKind::Pause);
    r.down_px(9, pause);
    let alpha = |r: &Rig, k| r.t.overlay().widget(k).unwrap().alpha;
    assert_eq!(alpha(&r, WidgetKind::Pause), OVERLAY_ALPHA_PRESSED);
    assert_eq!(alpha(&r, WidgetKind::System), OVERLAY_ALPHA_IDLE);
    r.down(1, (400, 200));
    assert_eq!(alpha(&r, WidgetKind::System), OVERLAY_ALPHA_FADED);
    assert_eq!(alpha(&r, WidgetKind::Pause), OVERLAY_ALPHA_PRESSED);
    r.at(100);
    r.up(1, (400, 200));
    assert_eq!(alpha(&r, WidgetKind::System), OVERLAY_ALPHA_IDLE);
    let custom = TouchSettings { float_alpha_idle: 0.4, ..Default::default() };
    let r = Rig::tablet(battle_snap()).with_settings(custom);
    assert_eq!(alpha(&r, WidgetKind::System), 0.4);
}

/// 浮動選單：系統鈕在主手側上角，快捷列在畫布右緣內側；返回鈕不顯示。
#[test]
fn floating_menu_widgets() {
    let mut s = menu_snap(ScreenId::Map);
    s.hotkeys.push(crate::snapshot::HotKey {
        key: KeyCode::B,
        zone: None,
        label: "簡報".into(),
        flags: ZoneFlags::NONE,
    });
    let r = Rig::tablet(s);
    let f = r.t.overlay();
    let cr = r.t.viewport().canvas_rect;
    let sys = f.widget(WidgetKind::System).unwrap().rect;
    assert_eq!(sys, PxRect::new(cr.right() - 16.0 - 112.0, 16.0, 112.0, 112.0));
    let sc = f.widget(WidgetKind::Shortcut(0)).unwrap().rect;
    assert_eq!(sc.right(), cr.right() - 16.0);
    assert_eq!(sc.y, sys.bottom() + 12.0);
    assert!(f.widget(WidgetKind::Back).is_none());
}
