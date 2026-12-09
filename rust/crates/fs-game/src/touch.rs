// SPDX-License-Identifier: GPL-3.0-or-later
//! 觸控快照：每幀把目前畫面的可點區、熱鍵、文字焦點與戰場狀態交給 `fs-touch` 的翻譯層。
//!
//! C++ 版沒有觸控層，本模組沒有對應的 C++ 來源檔。規格是 `docs/rust-remake/android/ui-design.md`
//! 第 5.2、9.1、9.5 到 9.7 節，座標以各選單的命中判定為準（同一個矩形，觸控落點才會與滑鼠一致）。
//!
//! | 來源 | 產生的內容 |
//! |---|---|
//! | 所有選單的元件（[`MenuBase::actions`]） | 可見且啟用的按鈕、清單、文字欄位各一個可點區，代號是元件代號 |
//! | 所有選單的快速鍵（[`MenuBase::hot_keys`]） | 指向同一元件的熱鍵；元件不可見或停用時略過 |
//! | 文字欄位焦點（[`MenuBase::captured_input`]） | `text_capture` |
//! | 各選單的 `touch_extras` | 設計文件 5.2 節的代點鈕（`PROMOTE`）、按住重複、非元件區域、戰場面板與目標 |
//!
//! 元件的可點區照 `ActionBase::is_mouse_over`：左邊界不含、上邊界含，所以矩形從 `x + 1` 起。

use fs_engine::base_app::BaseApp;
use fs_engine::common::{SCREEN_WIDTH, screen_height};
use fs_engine::io::keys::KeyCode;
use fs_engine::menus::menu::{Menu, MenuBase};
use fs_engine::menus::widget::{ActionBase, ActionWidget, LIST_BOX_LINE_PITCH};
use fs_touch::{HotKey, Rect, ScreenId, TextCapture, TouchSnapshot, TouchZone, ZoneFlags, ZoneKind};

use crate::app::GameState;
use crate::menus::brief_menu::BriefMenu;
use crate::menus::game_menu_id::*;
use crate::menus::gameplay_menu::GameplayMenu;
use crate::menus::load_save_menu::LoadSaveMenu;
use crate::menus::map_menu::MapMenu;
use crate::menus::research_menu::ResearchMenu;
use crate::menus::select_menu::SelectMenu;

/// 選單代號對應的畫面。不是遊戲選單（例如引擎的登出選單）時回傳 `Logout`。
pub fn screen_of(menu_id: i32) -> ScreenId {
    match menu_id {
        MENU_ID_MAIN => ScreenId::Main,
        MENU_ID_BRIEF => ScreenId::Brief,
        MENU_ID_CONF => ScreenId::Conf,
        MENU_ID_DEBRIEF => ScreenId::Debrief,
        MENU_ID_GAMEPLAY => ScreenId::Gameplay,
        MENU_ID_LOADING => ScreenId::Loading,
        MENU_ID_RESEARCH => ScreenId::Research,
        MENU_ID_SELECT => ScreenId::Select,
        MENU_ID_LD_SAVE => ScreenId::LoadSave,
        MENU_ID_MAP => ScreenId::Map,
        MENU_ID_FLI_SUCCESS
        | MENU_ID_FLI_FAILED_MISSION
        | MENU_ID_FLI_TITLE
        | MENU_ID_FLI_INTRO
        | MENU_ID_FLI_GAME_LOST
        | MENU_ID_FLI_MISSION_ABORTED => ScreenId::Fli,
        _ => ScreenId::Logout,
    }
}

/// 畫布大小（畫布邏輯像素）。
pub fn canvas_size() -> (u16, u16) {
    (SCREEN_WIDTH as u16, screen_height() as u16)
}

/// 目前畫面的觸控快照。沒有目前選單時（切換中、片頭動畫前）回傳只有畫布大小的 `Fli` 快照。
pub fn touch_snapshot(app: &BaseApp<GameState>) -> TouchSnapshot {
    let Some(menu) = app.menus.current_menu() else {
        return TouchSnapshot::new(ScreenId::Fli, canvas_size());
    };
    snapshot_of_menu(menu, &app.game)
}

/// 指定選單的觸控快照，見模組說明。
pub fn snapshot_of_menu(menu: &dyn Menu<GameState>, game: &GameState) -> TouchSnapshot {
    let base = menu.base();
    let mut snap = TouchSnapshot::new(screen_of(base.id()), canvas_size());
    add_widget_zones(base, &mut snap);
    add_hot_keys(base, &mut snap);
    snap.text_capture = text_capture(base);

    if let Some(any) = menu.as_any() {
        if let Some(m) = any.downcast_ref::<MapMenu>() {
            m.touch_extras(&mut snap);
        } else if let Some(m) = any.downcast_ref::<BriefMenu>() {
            m.touch_extras(&mut snap);
        } else if let Some(m) = any.downcast_ref::<SelectMenu>() {
            m.touch_extras(&mut snap);
        } else if let Some(m) = any.downcast_ref::<ResearchMenu>() {
            m.touch_extras(&mut snap);
        } else if let Some(m) = any.downcast_ref::<LoadSaveMenu>() {
            m.touch_extras(&mut snap);
        } else if let Some(m) = any.downcast_ref::<GameplayMenu>() {
            m.touch_extras(game, &mut snap);
        }
    }
    snap
}

/// 元件的命中矩形，同 `is_mouse_over`：左邊界不含、上邊界含。
pub(crate) fn widget_rect(a: &ActionBase) -> Rect {
    Rect::new(a.x() + 1, a.y(), (a.width() - 1).max(0), a.height())
}

/// 元件是否可以點：可見且啟用。
fn is_live(a: &ActionBase) -> bool {
    a.is_visible() && a.is_widget_enabled()
}

/// 按鈕標籤，去掉標示快速鍵的 `&`。
pub(crate) fn option_label(menu: &MenuBase, id: i32) -> Option<String> {
    let text = match menu.actions().iter().find(|a| a.action_base().id() == id)? {
        ActionWidget::Option(o) => o.label().text().to_owned(),
        ActionWidget::Toggle(t) => t.label().text().to_owned(),
        _ => return None,
    };
    Some(text.replace('&', ""))
}

fn add_widget_zones(base: &MenuBase, snap: &mut TouchSnapshot) {
    for w in base.actions() {
        let a = w.action_base();
        if !is_live(a) {
            continue;
        }
        let id = a.id() as u32;
        let (rect, kind) = match w {
            ActionWidget::Option(_) | ActionWidget::Toggle(_) => (widget_rect(a), ZoneKind::Button),
            ActionWidget::ListBox(l) => {
                let rows = (a.height() / LIST_BOX_LINE_PITCH).max(l.labels().len() as i32);
                (widget_rect(a), ZoneKind::List { pitch: LIST_BOX_LINE_PITCH as u8, rows: rows.clamp(0, 255) as u8 })
            }
            ActionWidget::TeamListBox(t) => {
                // 內容從 y_origin 起；標題底線下方到內容起點之間也算第 0 行（照引擎的判定），矩形從內容起點算
                let r = widget_rect(a);
                let top = t.y_origin().max(r.y);
                let rect = Rect::new(r.x, top, r.w, (r.y + r.h - top).max(0));
                let rows = (rect.h / LIST_BOX_LINE_PITCH).max(t.labels().len() as i32);
                (rect, ZoneKind::List { pitch: LIST_BOX_LINE_PITCH as u8, rows: rows.clamp(0, 255) as u8 })
            }
            ActionWidget::TextField(_) => (widget_rect(a), ZoneKind::TextField),
        };
        if rect.is_empty() {
            continue;
        }
        let label = option_label(base, a.id());
        snap.zones.push(TouchZone { id, rect, kind, flags: ZoneFlags::NONE, label });
    }
}

fn add_hot_keys(base: &MenuBase, snap: &mut TouchSnapshot) {
    for (key, wid) in base.hot_keys() {
        let Some(w) = base.actions().iter().find(|a| a.action_base().id() == wid) else { continue };
        if !is_live(w.action_base()) {
            continue;
        }
        let label = option_label(base, wid).unwrap_or_default();
        snap.hotkeys.push(HotKey { key, zone: Some(wid as u32), label, flags: ZoneFlags::NONE });
    }
}

fn text_capture(base: &MenuBase) -> Option<TextCapture> {
    let id = base.captured_input()?;
    let tf = base.text_field(id)?;
    Some(TextCapture {
        text: tf.text().to_owned(),
        max_chars: tf.max_size().min(u16::MAX as usize) as u16,
        title: String::new(),
    })
}

/// 給可點區加旗標。找不到該代號時不做事（元件不可見或停用）。
pub(crate) fn flag_zone(snap: &mut TouchSnapshot, id: i32, flags: ZoneFlags) {
    if let Some(z) = snap.zones.iter_mut().find(|z| z.id == id as u32) {
        z.flags |= flags;
    }
}

/// 給熱鍵加旗標。
pub(crate) fn flag_hot_key(snap: &mut TouchSnapshot, key: KeyCode, flags: ZoneFlags) {
    for h in snap.hotkeys.iter_mut().filter(|h| h.key == key) {
        h.flags |= flags;
    }
}

/// 非元件區域的代號從這裡起算，避開元件代號。
pub(crate) const EXTRA_ZONE_ID_BASE: u32 = 0x1_0000;

/// 遊戲層自己加的快捷鈕標籤。翻譯層用 16px CJK 字型畫，字要在 `rust/assets/fonts` 的 atlas 裡，
/// 見下方測試 `every_overlay_label_has_glyphs`。
pub(crate) const LABEL_PREV_REGION: &str = "上一個領地";
pub(crate) const LABEL_NEXT_REGION: &str = "下一個領地";
pub(crate) const LABEL_APPLY_ALL: &str = "全員套用";

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use fs_engine::gfx::font_manager::CjkPack;
    use fs_utils::testdata::freesynd_data_dir;

    /// 原始碼裡非測試段的字串常值（`#[cfg(test)]` 之後不看；註解、記錄與斷言訊息不畫在畫面上，略過）。
    fn drawn_literals(path: &Path) -> Vec<String> {
        let src = std::fs::read_to_string(path).unwrap();
        let mut out = Vec::new();
        for line in src.lines() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            let code = line.trim_start();
            if code.starts_with("//")
                || ["log::", "panic!", "assert", ".expect(", "eprintln!", "unreachable!"]
                    .iter()
                    .any(|m| code.contains(m))
            {
                continue;
            }
            let (mut in_str, mut esc, mut cur) = (false, false, String::new());
            let mut chars = line.chars().peekable();
            while let Some(c) = chars.next() {
                if in_str {
                    if esc {
                        esc = false;
                    } else if c == '\\' {
                        esc = true;
                    } else if c == '"' {
                        in_str = false;
                        out.push(std::mem::take(&mut cur));
                    } else {
                        cur.push(c);
                    }
                } else if c == '"' {
                    in_str = true;
                } else if c == '/' && chars.peek() == Some(&'/') {
                    // 字串外的 `//` 之後是行尾註解
                    break;
                }
            }
        }
        out
    }

    /// 觸控覆蓋層畫的字（fs-touch 的非測試原始碼與本檔）都要在 16px 與 12px 兩個 CJK atlas 裡，
    /// 否則畫面上是空白。缺字時用 `rust/tools/fonts/add-glyphs.sh` 附加。
    #[test]
    fn every_overlay_label_has_glyphs() {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let touch_src = manifest.join("../fs-touch/src");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&touch_src)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "rs"))
            .collect();
        files.sort();
        files.push(manifest.join("src/touch.rs"));
        let mut needed = BTreeSet::new();
        for f in &files {
            for s in drawn_literals(f) {
                needed.extend(s.chars().filter(|c| !c.is_ascii()));
            }
        }
        assert!(needed.contains(&'☰') && needed.contains(&'領'), "掃描範圍不對：{needed:?}");
        for name in ["chinese-16.fnt", "chinese-12.fnt"] {
            let data = std::fs::read(freesynd_data_dir().join("fonts").join(name)).unwrap();
            let pack = CjkPack::parse(&data).expect(name);
            let have: BTreeSet<u32> = pack.codepoints.iter().copied().collect();
            let missing: String = needed.iter().filter(|c| !have.contains(&(**c as u32))).collect();
            assert!(missing.is_empty(), "{name} 缺字：{missing}");
        }
    }
}
