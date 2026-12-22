// SPDX-License-Identifier: GPL-3.0-or-later
//! 覆蓋層元件、放大面板、系統選單的擺放（設計文件 4.2、4.3、6.2、6.3 節）。
//!
//! 文件留白處的決定：
//! - 停靠欄的元件寬 88 dp，在黑邊內水平置中；離可用矩形外緣不足 8 dp 時改貼齊外緣 8 dp，
//!   黑邊不夠時再往畫布側退，元件不壓到畫布。
//! - 直欄由上往下排，底部元件（開火鈕、IPA 鈕）由下往上排；放不下的元件不顯示。
//! - 選單畫面的快捷鈕依序排在主手側；帶 `OFF_HAND` 的、以及主手側放不下的，接到副手側。
//! - 浮動模式的選單畫面，遊戲自己的項目短邊有 24 dp 以上時直接點，不給重複的快捷鈕；其餘快捷鈕往下找不蓋住
//!   遊戲項目的位置，兩側都找不到就不顯示。蓋住時，同一個遊戲按鈕露出與被蓋住的部分會觸發不同動作。
//! - 浮動元件的鏡射以地圖區（戰場）或畫布（選單）的垂直中線為軸，不蓋住原版左側面板。
//! - 放大面板置中於畫布；系統選單置中於可用矩形，兩欄排列。
//! - 面板與系統選單的文字依遊戲語言選擇（[`crate::text`]）。

use fs_engine::common::Lang;

use crate::consts::{
    DIRECT_TAP_MIN_DP, DOCK_WIDGET_W_DP, EDGE_MARGIN_DP, FLOAT_GAP_DP, MENU_ITEM_W_DP, PANEL_PAD_DP, PANEL_ROW_DP,
    SHORTCUT_GAP_DP, WIDGET_GAP_DP,
};
use crate::geometry::{PxRect, Viewport};
use crate::overlay::{
    PanelItem, PanelItemKind, PanelKind, PanelView, Shape, Shortcut, SysAction, SysItem, SysPage, SystemMenuView,
    WidgetKind,
};
use crate::snapshot::{Rect, ZoneFlags};
use crate::text;

const EPS: f64 = 1e-9;

/// 元件的位置與形狀。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WidgetSpec {
    pub kind: WidgetKind,
    pub rect: PxRect,
    pub shape: Shape,
}

/// 擺放所需的輸入。
pub(crate) struct LayoutCtx<'a> {
    pub vp: &'a Viewport,
    pub swap_hands: bool,
    pub battle: bool,
    pub ended: bool,
    pub text_input: bool,
    pub shortcuts: &'a [Shortcut],
    /// 選單畫面上遊戲自己的可點區（畫布座標）。
    pub game_zones: &'a [Rect],
    /// 戰場的地圖區（實體像素）；選單畫面為整個畫布。
    pub map_area: PxRect,
}

/// 快照中戰場面板各區的畫布矩形。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct BattleRects {
    pub agent_slots: [Option<Rect>; 4],
    pub ipa_bars: [[Option<Rect>; 3]; 4],
    pub weapon_cells: [Option<Rect>; 8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// 一條直欄，從上下兩端往中間填。
#[derive(Clone)]
struct Col {
    x: f64,
    w: f64,
    top: f64,
    bottom: f64,
    used_top: bool,
    used_bottom: bool,
}

impl Col {
    fn new(x: f64, w: f64, top: f64, bottom: f64) -> Col {
        Col { x, w, top, bottom, used_top: false, used_bottom: false }
    }

    fn take_top(&mut self, h: f64, gap: f64) -> Option<PxRect> {
        let y = if self.used_top { self.top + gap } else { self.top };
        let limit = if self.used_bottom { self.bottom - gap } else { self.bottom };
        if y + h > limit + EPS {
            return None;
        }
        self.top = y + h;
        self.used_top = true;
        Some(PxRect::new(self.x, y, self.w, h))
    }

    /// [`Self::take_top`]，但往下跳過與 `avoid` 重疊的位置。
    fn take_top_clear(&mut self, h: f64, gap: f64, avoid: &[PxRect]) -> Option<PxRect> {
        loop {
            let (top, used) = (self.top, self.used_top);
            let r = self.take_top(h, gap)?;
            let hit = avoid.iter().filter(|z| {
                r.x < z.right() - EPS && r.right() > z.x + EPS && r.y < z.bottom() - EPS && r.bottom() > z.y + EPS
            });
            let Some(below) = hit.map(PxRect::bottom).reduce(f64::max) else { return Some(r) };
            // 從擋住的項目下緣再試；下緣一定低於這次的上緣，所以會結束
            (self.top, self.used_top) = (below.max(top), used);
        }
    }

    /// [`Self::take_top_clear`] 找得到位置，不佔用。
    fn peek_clear(&self, h: f64, gap: f64, avoid: &[PxRect]) -> bool {
        self.clone().take_top_clear(h, gap, avoid).is_some()
    }

    fn take_bottom(&mut self, h: f64, gap: f64) -> PxRect {
        let y = if self.used_bottom { self.bottom - gap - h } else { self.bottom - h };
        self.bottom = y;
        self.used_bottom = true;
        PxRect::new(self.x, y, self.w, h)
    }
}

/// 停靠欄元件的 x：黑邊內置中，至少離外緣 8 dp，且不超過黑邊。
fn dock_x(vp: &Viewport, side: Side, w: f64) -> f64 {
    let bar = vp.bar_px();
    let m = vp.dp_to_px(EDGE_MARGIN_DP);
    let off = ((bar - w) / 2.0).max(m).min(bar - w).max(0.0);
    match side {
        Side::Left => vp.usable.x + off,
        Side::Right => vp.usable.right() - off - w,
    }
}

fn dock_col(vp: &Viewport, side: Side) -> Col {
    let w = vp.dp_to_px(DOCK_WIDGET_W_DP);
    let m = vp.dp_to_px(EDGE_MARGIN_DP);
    Col::new(dock_x(vp, side, w), w, vp.usable.y + m, vp.usable.bottom() - m)
}

fn sides(swap: bool) -> (Side, Side) {
    // (主手側, 副手側)
    if swap { (Side::Left, Side::Right) } else { (Side::Right, Side::Left) }
}

/// 擺放所有元件。
pub(crate) fn place_widgets(c: &LayoutCtx) -> Vec<WidgetSpec> {
    let mut out = Vec::new();
    let vp = c.vp;
    let d = |dp: f64| vp.dp_to_px(dp);
    let push = |out: &mut Vec<WidgetSpec>, kind, rect: Option<PxRect>, shape| {
        if let Some(rect) = rect {
            out.push(WidgetSpec { kind, rect, shape });
        }
    };
    let docked = vp.is_docked();
    let (main, off) = sides(c.swap_hands);

    if c.battle {
        if docked {
            let mut mc = dock_col(vp, main);
            let mut oc = dock_col(vp, off);
            push(&mut out, WidgetKind::System, mc.take_top(d(48.0), d(WIDGET_GAP_DP)), Shape::Rect);
            push(&mut out, WidgetKind::Pause, mc.take_top(d(48.0), d(WIDGET_GAP_DP)), Shape::Rect);
            let fire = mc.take_bottom(d(108.0), d(WIDGET_GAP_DP));
            let queue = mc.take_bottom(d(52.0), d(WIDGET_GAP_DP));
            let weapons = mc.take_bottom(d(52.0), d(WIDGET_GAP_DP));
            push(&mut out, WidgetKind::Weapons, Some(weapons), Shape::Rect);
            push(&mut out, WidgetKind::Queue, Some(queue), Shape::Rect);
            push(&mut out, WidgetKind::Fire, Some(fire), Shape::Rect);
            let ipa = oc.take_bottom(d(48.0), d(WIDGET_GAP_DP));
            for n in 0..4u8 {
                push(&mut out, WidgetKind::Agent(n), oc.take_top(d(52.0), d(WIDGET_GAP_DP)), Shape::Rect);
            }
            push(&mut out, WidgetKind::SelectAll, oc.take_top(d(48.0), d(WIDGET_GAP_DP)), Shape::Rect);
            push(&mut out, WidgetKind::Ipa, Some(ipa), Shape::Rect);
        } else {
            let a = c.map_area;
            let m = d(EDGE_MARGIN_DP);
            let g = d(FLOAT_GAP_DP);
            let sys = PxRect::new(a.right() - m - d(56.0), a.y + m, d(56.0), d(56.0));
            let pause = PxRect::new(sys.x - g - d(56.0), a.y + m, d(56.0), d(56.0));
            let all = PxRect::new(a.x + m, a.y + m, d(76.0), d(56.0));
            let fire = PxRect::new(a.right() - m - d(108.0), a.bottom() - m - d(108.0), d(108.0), d(108.0));
            let queue = PxRect::new(fire.x + d((108.0 - 76.0) / 2.0), fire.y - g - d(76.0), d(76.0), d(76.0));
            let mir = |r: PxRect| if c.swap_hands { r.mirrored_in(&a) } else { r };
            push(&mut out, WidgetKind::System, Some(mir(sys)), Shape::Rect);
            push(&mut out, WidgetKind::Pause, Some(mir(pause)), Shape::Rect);
            push(&mut out, WidgetKind::SelectAll, Some(mir(all)), Shape::Rect);
            push(&mut out, WidgetKind::Queue, Some(mir(queue)), Shape::Circle);
            push(&mut out, WidgetKind::Fire, Some(mir(fire)), Shape::Circle);
        }
        if c.ended {
            let cr = vp.canvas_rect;
            let r = PxRect::new(cr.center().0 - d(100.0), cr.bottom() - d(EDGE_MARGIN_DP) - d(56.0), d(200.0), d(56.0));
            push(&mut out, WidgetKind::Continue, Some(r), Shape::Rect);
        }
        return out;
    }

    // 選單畫面。
    let (mut mc, mut oc, mirror) = if docked {
        let mut oc = dock_col(vp, off);
        push(&mut out, WidgetKind::System, oc.take_top(d(48.0), d(WIDGET_GAP_DP)), Shape::Rect);
        push(&mut out, WidgetKind::Back, oc.take_top(d(48.0), d(WIDGET_GAP_DP)), Shape::Rect);
        (dock_col(vp, main), oc, None)
    } else {
        // 以右手版排好再整體鏡射。
        let a = vp.canvas_rect;
        let m = d(EDGE_MARGIN_DP);
        let w = d(DOCK_WIDGET_W_DP);
        let sys = PxRect::new(a.right() - m - d(56.0), a.y + m, d(56.0), d(56.0));
        push(&mut out, WidgetKind::System, Some(sys), Shape::Rect);
        let mc = Col::new(a.right() - m - w, w, sys.bottom() + d(SHORTCUT_GAP_DP), a.bottom() - m);
        let oc = Col::new(a.x + m, w, a.y + m, a.bottom() - m);
        (mc, oc, Some(a))
    };
    // 要避開的遊戲項目。元件排好後才鏡射，所以這裡先換到鏡射前的位置
    let avoid: Vec<PxRect> = match mirror {
        Some(a) => c
            .game_zones
            .iter()
            .map(|&z| c.vp.logical_rect_to_px(z))
            .map(|z| if c.swap_hands { z.mirrored_in(&a) } else { z })
            .collect(),
        None => Vec::new(),
    };
    if c.text_input {
        // 兩側都避不開時仍要顯示：沒有它就叫不出輸入對話框
        let (h, gap) = (d(56.0), d(SHORTCUT_GAP_DP));
        let r = mc.peek_clear(h, gap, &avoid).then(|| mc.take_top_clear(h, gap, &avoid)).flatten();
        let r = r.or_else(|| oc.peek_clear(h, gap, &avoid).then(|| oc.take_top_clear(h, gap, &avoid)).flatten());
        push(&mut out, WidgetKind::Input, r.or_else(|| mc.take_top(h, gap)), Shape::Rect);
    }
    for (i, s) in c.shortcuts.iter().enumerate() {
        let direct = |z: Rect| c.vp.logical_to_dp(f64::from(z.w.min(z.h))) >= DIRECT_TAP_MIN_DP;
        // 長按的 Ctrl 版本只有快捷鈕做得到，一律保留
        let only_here = s.flags.contains(ZoneFlags::CTRL_VARIANT);
        if mirror.is_some() && !only_here && s.zone.is_some_and(direct) {
            continue;
        }
        let h = d(48.0);
        let gap = d(SHORTCUT_GAP_DP);
        let r = if s.flags.contains(ZoneFlags::OFF_HAND) {
            oc.take_top_clear(h, gap, &avoid)
        } else {
            mc.take_top_clear(h, gap, &avoid).or_else(|| oc.take_top_clear(h, gap, &avoid))
        };
        push(&mut out, WidgetKind::Shortcut(i as u16), r, Shape::Rect);
    }
    if let (Some(a), true) = (mirror, c.swap_hands) {
        for w in &mut out {
            w.rect = w.rect.mirrored_in(&a);
        }
    }
    out
}

/// 元件命中判定。
pub(crate) fn hit(shape: Shape, r: &PxRect, p: (f64, f64)) -> bool {
    match shape {
        Shape::Rect => r.contains(p),
        Shape::Circle => {
            let (cx, cy) = r.center();
            let rad = r.w.min(r.h) / 2.0;
            let dx = p.0 - cx;
            let dy = p.1 - cy;
            dx * dx + dy * dy < rad * rad
        }
    }
}

fn centered(area: &PxRect, w: f64, h: f64) -> PxRect {
    PxRect::new(area.center().0 - w / 2.0, area.center().1 - h / 2.0, w, h)
}

/// 放大面板（停靠模式）。
pub(crate) fn panel_view(kind: PanelKind, vp: &Viewport, rects: &BattleRects, ipa_agent: u8, lang: Lang) -> PanelView {
    let d = |dp: f64| vp.dp_to_px(dp);
    let pad = d(PANEL_PAD_DP);
    let gap = d(WIDGET_GAP_DP);
    let row = d(PANEL_ROW_DP);
    let mut items = Vec::new();
    let rect;
    match kind {
        PanelKind::Ipa => {
            let cell_w = d(72.0);
            let inner_w = cell_w * 4.0 + gap * 3.0;
            let h = pad + row + (gap + row) * 3.0 + gap + d(48.0) + pad;
            rect = centered(&vp.canvas_rect, inner_w + pad * 2.0, h);
            let x0 = rect.x + pad;
            let mut y = rect.y + pad;
            for n in 0..4u8 {
                items.push(PanelItem {
                    kind: PanelItemKind::IpaAgent(n),
                    rect: PxRect::new(x0 + (cell_w + gap) * n as f64, y, cell_w, row),
                    src: rects.agent_slots[n as usize],
                    label: format!("{}", n + 1),
                    lit: n == ipa_agent,
                });
            }
            for i in 0..3u8 {
                y += row + gap;
                items.push(PanelItem {
                    kind: PanelItemKind::IpaSlider(i),
                    rect: PxRect::new(x0, y, inner_w, row),
                    src: rects.ipa_bars[ipa_agent as usize & 3][i as usize],
                    label: String::new(),
                    lit: false,
                });
            }
            y += row + gap;
            let half = (inner_w - gap) / 2.0;
            items.push(PanelItem {
                kind: PanelItemKind::IpaFull,
                rect: PxRect::new(x0, y, half, d(48.0)),
                src: None,
                label: text::IPA_MAX.get(lang).into(),
                lit: false,
            });
            items.push(PanelItem {
                kind: PanelItemKind::Close,
                rect: PxRect::new(x0 + half + gap, y, half, d(48.0)),
                src: None,
                label: text::CLOSE.get(lang).into(),
                lit: false,
            });
        }
        PanelKind::Weapons => {
            let inner_w = row * 4.0 + gap * 3.0;
            let h = pad + row + gap + row + gap + d(48.0) + pad;
            rect = centered(&vp.canvas_rect, inner_w + pad * 2.0, h);
            let x0 = rect.x + pad;
            let y0 = rect.y + pad;
            for i in 0..8u8 {
                let cx = x0 + (row + gap) * (i % 4) as f64;
                let cy = y0 + (row + gap) * (i / 4) as f64;
                items.push(PanelItem {
                    kind: PanelItemKind::WeaponCell(i),
                    rect: PxRect::new(cx, cy, row, row),
                    src: rects.weapon_cells[i as usize],
                    label: String::new(),
                    lit: false,
                });
            }
            items.push(PanelItem {
                kind: PanelItemKind::Close,
                rect: PxRect::new(x0, y0 + (row + gap) * 2.0, inner_w, d(48.0)),
                src: None,
                label: text::CLOSE.get(lang).into(),
                lit: false,
            });
        }
        PanelKind::WeaponActions(cell) => {
            let w = d(MENU_ITEM_W_DP);
            let ih = d(48.0);
            let h = pad + ih * 3.0 + gap * 2.0 + pad;
            rect = centered(&vp.canvas_rect, w + pad * 2.0, h);
            let entries = [
                (PanelItemKind::UseAll, text::SQUAD_USE.get(lang)),
                (PanelItemKind::Drop, text::DROP.get(lang)),
                (PanelItemKind::Close, text::CANCEL.get(lang)),
            ];
            for (k, (kind, label)) in entries.into_iter().enumerate() {
                items.push(PanelItem {
                    kind,
                    rect: PxRect::new(rect.x + pad, rect.y + pad + (ih + gap) * k as f64, w, ih),
                    src: if k == 0 { rects.weapon_cells[cell as usize & 7] } else { None },
                    label: label.into(),
                    lit: false,
                });
            }
        }
    }
    PanelView { kind, rect, items }
}

fn sys_label(a: SysAction, lang: Lang) -> &'static str {
    let t = match a {
        SysAction::Resume => text::RESUME,
        SysAction::ToggleSound => text::SOUND_TOGGLE,
        SysAction::ToggleMusic => text::MUSIC_TOGGLE,
        SysAction::SoundUp => text::SOUND_UP,
        SysAction::SoundDown => text::SOUND_DOWN,
        SysAction::MusicUp => text::MUSIC_UP,
        SysAction::MusicDown => text::MUSIC_DOWN,
        SysAction::Abort => text::ABORT,
        SysAction::SelfDestruct => text::SELF_DESTRUCT,
        SysAction::Confirm => text::OK,
        SysAction::Cancel => text::CANCEL,
    };
    t.get(lang)
}

/// 系統選單。
pub(crate) fn system_menu_view(page: SysPage, battle: bool, vp: &Viewport, lang: Lang) -> SystemMenuView {
    let tr = |t: text::OverlayText| t.get(lang);
    let d = |dp: f64| vp.dp_to_px(dp);
    let pad = d(PANEL_PAD_DP);
    let gap = d(WIDGET_GAP_DP);
    let iw = d(MENU_ITEM_W_DP);
    let ih = d(48.0);
    let w = pad + iw + gap + iw + pad;
    let (title, actions): (Option<&str>, Vec<SysAction>) = match page {
        SysPage::Root => {
            let mut v = vec![
                SysAction::Resume,
                SysAction::ToggleSound,
                SysAction::ToggleMusic,
                SysAction::SoundUp,
                SysAction::SoundDown,
                SysAction::MusicUp,
                SysAction::MusicDown,
            ];
            if battle {
                v.extend([SysAction::Abort, SysAction::SelfDestruct]);
            }
            (None, v)
        }
        SysPage::ConfirmAbort => (Some(tr(text::ASK_ABORT)), vec![SysAction::Confirm, SysAction::Cancel]),
        SysPage::ConfirmSelfDestruct => {
            (Some(tr(text::ASK_SELF_DESTRUCT)), vec![SysAction::Confirm, SysAction::Cancel])
        }
        SysPage::ConfirmExit => (Some(tr(text::ASK_QUIT)), vec![SysAction::Confirm, SysAction::Cancel]),
        SysPage::ConfirmResume => (Some(tr(text::ASK_RESUME)), vec![SysAction::Confirm, SysAction::Cancel]),
    };
    let rows = actions.len().div_ceil(2);
    let title_h = if title.is_some() { ih + gap } else { 0.0 };
    let h = pad + title_h + ih * rows as f64 + gap * (rows.saturating_sub(1)) as f64 + pad;
    let rect = centered(&vp.usable, w, h);
    let items = actions
        .into_iter()
        .enumerate()
        .map(|(k, action)| SysItem {
            action,
            rect: PxRect::new(
                rect.x + pad + (iw + gap) * (k % 2) as f64,
                rect.y + pad + title_h + (ih + gap) * (k / 2) as f64,
                iw,
                ih,
            ),
            label: sys_label(action, lang).into(),
        })
        .collect();
    SystemMenuView { page, rect, title: title.map(Into::into), items }
}
