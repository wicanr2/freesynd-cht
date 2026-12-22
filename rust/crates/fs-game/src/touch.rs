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
//! | 各選單的 `touch_extras` | 設計文件 5.2 節的代點鈕（`PROMOTE`）、按住重複、非元件區域、戰場面板與目標、輸入對話框標題 |
//!
//! 元件的可點區照 `ActionBase::is_mouse_over`：左邊界不含、上邊界含，所以矩形從 `x + 1` 起。

use fs_engine::base_app::BaseApp;
use fs_engine::common::{Lang, SCREEN_WIDTH, screen_height};
use fs_engine::io::keys::KeyCode;
use fs_engine::menus::menu::{MENU_ID_LOGOUT, Menu, MenuBase};
use fs_engine::menus::widget::{ActionBase, ActionWidget, LIST_BOX_LINE_PITCH};
use fs_touch::{
    BattleSnapshot, HotKey, Rect, ScreenId, TextCapture, TouchSnapshot, TouchZone, ZoneFlags, ZoneKind, text,
};

use crate::app::GameState;
use crate::menus::brief_menu::BriefMenu;
use crate::menus::conf_menu::ConfMenu;
use crate::menus::game_menu_id::*;
use crate::menus::gameplay_menu::GameplayMenu;
use crate::menus::load_save_menu::LoadSaveMenu;
use crate::menus::map_menu::MapMenu;
use crate::menus::research_menu::ResearchMenu;
use crate::menus::select_menu::SelectMenu;

/// 選單代號對應的畫面。引擎的登出選單是 `Logout`；轉場選單與不認得的代號是 `Fli`，覆蓋層只留系統鈕，
/// 觸控照常落在畫布上。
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
        MENU_ID_LOGOUT => ScreenId::Logout,
        _ => ScreenId::Fli,
    }
}

/// 選單模式的畫布大小（畫布邏輯像素）。戰場模式的畫布依視窗比例，由平台層給，見 [`touch_snapshot_for`]。
pub fn canvas_size() -> (u16, u16) {
    (SCREEN_WIDTH as u16, screen_height() as u16)
}

/// 目前畫面的觸控快照，畫布取選單模式的 [`canvas_size`]。沒有目前選單時回傳只有畫布大小的 `Fli` 快照。
pub fn touch_snapshot(app: &BaseApp<GameState>) -> TouchSnapshot {
    touch_snapshot_for(app, canvas_size(), false)
}

/// 平台層每幀取用的快照（Android 與桌面觸控模擬）。`canvas` 是平台實際的畫布大小，`native` 表示引擎在戰場的
/// 原生比例模式。沒有目前選單時（切換選單的那一幀），戰場模式回 `Gameplay` 並把四名幹員當成活著，
/// 覆蓋層的戰場元件才不會閃掉一幀；其餘回 `Fli`。
pub fn touch_snapshot_for(app: &BaseApp<GameState>, canvas: (u16, u16), native: bool) -> TouchSnapshot {
    let lang = app.context.curr_language();
    match app.menus.current_menu() {
        Some(menu) => snapshot_of_menu_in(menu, &app.game, canvas, lang),
        None => {
            let mut snap = TouchSnapshot::new(if native { ScreenId::Gameplay } else { ScreenId::Fli }, canvas);
            snap.lang = lang;
            if native {
                snap.battle = Some(BattleSnapshot { alive: 0x0F, ..Default::default() });
            }
            snap
        }
    }
}

/// 指定選單的觸控快照，畫布取選單模式的 [`canvas_size`]，見模組說明。覆蓋層文字的語言取 `lang`。
pub fn snapshot_of_menu(menu: &dyn Menu<GameState>, game: &GameState, lang: Lang) -> TouchSnapshot {
    snapshot_of_menu_in(menu, game, canvas_size(), lang)
}

fn snapshot_of_menu_in(menu: &dyn Menu<GameState>, game: &GameState, canvas: (u16, u16), lang: Lang) -> TouchSnapshot {
    let base = menu.base();
    let mut snap = TouchSnapshot::new(screen_of(base.id()), canvas);
    // 各選單的 touch_extras 依它選快捷鈕標籤
    snap.lang = lang;
    add_widget_zones(base, &mut snap);
    add_hot_keys(base, &mut snap);
    snap.text_capture = text_capture(base);
    snap.resume_offer = snap.screen == ScreenId::Main && game.resume_offer();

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
        } else if let Some(m) = any.downcast_ref::<ConfMenu>() {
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

/// 文字欄位焦點。標題由各選單的 `touch_extras` 補上（設定選單、載入與儲存）。
fn text_capture(base: &MenuBase) -> Option<TextCapture> {
    let id = base.captured_input()?;
    let tf = base.text_field(id)?;
    Some(TextCapture {
        text: tf.text().to_owned(),
        max_bytes: tf.max_size().min(u16::MAX as usize) as u16,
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

/// 遊戲層自己加的快捷鈕標籤。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExtraLabel {
    PrevRegion,
    NextRegion,
    PrevPage,
    NextPage,
    ApplyAll,
    TaxDown,
    TaxUp,
}

/// 快捷鈕標籤依遊戲語言選擇（[`fs_touch::text`]）。翻譯層用該語言的 CJK 字型畫，字要在 `rust/assets/fonts` 的
/// atlas 裡，見下方測試 `every_language_has_glyphs_for_its_text`。
pub(crate) fn extra_label(lang: Lang, label: ExtraLabel) -> String {
    let t = match label {
        ExtraLabel::PrevRegion => text::PREV_REGION,
        ExtraLabel::NextRegion => text::NEXT_REGION,
        ExtraLabel::PrevPage => text::PREV_PAGE,
        ExtraLabel::NextPage => text::NEXT_PAGE,
        ExtraLabel::ApplyAll => text::APPLY_ALL,
        ExtraLabel::TaxDown => text::TAX_DOWN,
        ExtraLabel::TaxUp => text::TAX_UP,
    };
    t.get(lang).to_owned()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use fs_engine::gfx::font_manager::CjkPack;
    use fs_touch::text;
    use fs_utils::testdata::freesynd_data_dir;

    /// 原始碼裡非測試段的字串常值（`#[cfg(test)]` 之後不看；註解、記錄、斷言與錯誤訊息不畫在畫面上，略過）。
    fn drawn_literals(path: &Path) -> Vec<String> {
        let src = std::fs::read_to_string(path).unwrap();
        let mut out = Vec::new();
        for line in src.lines() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                break;
            }
            let code = line.trim_start();
            if code.starts_with("//")
                || [
                    "log::",
                    "panic!",
                    "assert",
                    ".expect(",
                    "eprintln!",
                    "unreachable!",
                    "Err(",
                    ".ok_or_else(",
                    ".map_err(",
                ]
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

    /// 觸控覆蓋層畫的字串（fs-touch 的非測試原始碼、本檔、平台層的覆蓋層）裡，非 ASCII 字只能出現在
    /// `fs_touch::text`：各語言的文字都經由那裡，字型覆蓋率由 [`every_language_has_glyphs_for_its_text`] 逐語言檢查。
    /// 其他地方只允許與語言無關的符號（`text::SYMBOLS`）。
    #[test]
    fn overlay_literals_come_from_the_text_module() {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let touch_src = manifest.join("../fs-touch/src");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&touch_src)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "rs") && !p.ends_with("text.rs"))
            .collect();
        files.sort();
        files.push(manifest.join("src/touch.rs"));
        // 平台層的覆蓋層也畫標籤（輸入對話框標題等）
        files.push(manifest.join("../fs-platform/src/touch.rs"));
        files.push(manifest.join("../fs-platform/src/touch_overlay.rs"));
        let mut found = BTreeSet::new();
        for f in &files {
            for s in drawn_literals(f) {
                found.extend(s.chars().filter(|c| !c.is_ascii()));
            }
        }
        // 掃描本身有效：text.rs 有中文常值
        let in_text: BTreeSet<char> = drawn_literals(&touch_src.join("text.rs"))
            .iter()
            .flat_map(|s| s.chars())
            .filter(|c| !c.is_ascii())
            .collect();
        assert!(in_text.contains(&'☰') && in_text.contains(&'領') && in_text.contains(&'戻'), "掃描範圍不對");
        let symbols: BTreeSet<char> = text::SYMBOLS.iter().flat_map(|s| s.chars()).collect();
        let stray: String = found.difference(&symbols).collect();
        assert!(stray.is_empty(), "覆蓋層文字要寫在 fs_touch::text：{stray}");
    }

    /// 中日文各自的字型包（16 與 12 像素）涵蓋該語言會顯示的每個字：語言檔的全部字串、覆蓋層文字、符號標籤、
    /// ASCII（覆蓋層用字型包的 ASCII 字形畫數字與英文）。西文語言的覆蓋層用繁中字型包的 ASCII 與符號。
    /// 缺字時日文、簡中重跑 `rust/tools/fonts/build-packs.sh`，繁中以 `rust/tools/fonts/add-glyphs.sh` 附加。
    #[test]
    fn every_language_has_glyphs_for_its_text() {
        use fs_engine::common::Lang;
        use fs_utils::io::config_file::ConfigFile;
        let data = freesynd_data_dir();
        for lang in Lang::ALL {
            let mut needed: BTreeSet<char> = (0x20u8..0x7f).map(char::from).collect();
            needed.extend(text::SYMBOLS.iter().flat_map(|s| s.chars()));
            needed.extend(text::ALL.iter().flat_map(|t| t.get(lang).chars()));
            if lang.is_cjk() {
                let lng = ConfigFile::from_file(data.join(lang.lang_file())).unwrap();
                needed.extend(lng.iter().flat_map(|(_, v)| v.chars()).filter(|c| !c.is_control()));
            }
            let (f16, f12) = lang.cjk_font_files();
            for name in [f16, f12] {
                let bytes = std::fs::read(data.join(name)).unwrap_or_else(|e| panic!("{name}：{e}"));
                let pack = CjkPack::parse(&bytes).expect(name);
                let have: BTreeSet<u32> = pack.codepoints.iter().copied().collect();
                let missing: String = needed.iter().filter(|c| !have.contains(&(**c as u32))).collect();
                assert!(missing.is_empty(), "{lang:?} 的 {name} 缺字：{missing}");
            }
        }
    }

    /// 玩家用自己的語言取公司、玩家與存檔名稱：各語言的常用字都在字型包裡，輸入時不會被丟掉
    /// （設計文件第 11 節第 3 題）。例字是常見的姓氏、公司行號與地名，與產生字型包的字表無關。
    #[test]
    fn players_can_type_common_names_in_their_language() {
        use fs_engine::common::Lang;
        let data = freesynd_data_dir();
        for (lang, names) in [
            (Lang::ChineseTc, "陳氏股份有限公司林黃張李王吳劉蔡楊許鄭謝郭洪邱曾廖賴徐周葉蘇莊呂台灣高雄龍虎鳳凰"),
            (Lang::Japanese, "田中商事佐藤鈴木高橋伊藤渡辺山本中村小林加藤株式会社東京大阪京都龍竜虎桜さくらサクラ"),
            (
                Lang::ChineseSc,
                "张伟李娜王芳刘洋陈静杨赵黄周吴徐孙马朱胡郭何林罗郑梁谢宋唐许韩冯邓曹北京上海龙凤有限公司",
            ),
        ] {
            let (f16, f12) = lang.cjk_font_files();
            for name in [f16, f12] {
                let pack = CjkPack::parse(&std::fs::read(data.join(name)).unwrap()).expect(name);
                let missing: String =
                    names.chars().filter(|&c| pack.codepoints.binary_search(&(c as u32)).is_err()).collect();
                assert!(missing.is_empty(), "{lang:?} 的 {name} 打不出：{missing}");
            }
        }
    }

    /// 遊戲層的快捷鈕標籤依遊戲語言：繁中、簡中、日文各用自己的寫法，其餘語言用英文。
    #[test]
    fn extra_labels_follow_game_language() {
        use super::{ExtraLabel, extra_label};
        use fs_engine::common::Lang;
        assert_eq!(extra_label(Lang::ChineseTc, ExtraLabel::PrevRegion), "上一個領地");
        assert_eq!(extra_label(Lang::ChineseSc, ExtraLabel::PrevRegion), "上一个领地");
        assert_eq!(extra_label(Lang::Japanese, ExtraLabel::NextPage), "次のページ");
        assert_eq!(extra_label(Lang::English, ExtraLabel::PrevRegion), "PREV REGION");
        assert_eq!(extra_label(Lang::English, ExtraLabel::NextPage), "NEXT PAGE");
        assert_eq!(extra_label(Lang::French, ExtraLabel::ApplyAll), "APPLY TO ALL");
    }

    #[test]
    fn every_menu_id_has_a_screen() {
        use super::*;
        use fs_engine::menus::menu::{MENU_ID_FLI_TRANSITION, MENU_ID_NO_MENU};
        let expect = [
            (MENU_ID_MAIN, ScreenId::Main),
            (MENU_ID_BRIEF, ScreenId::Brief),
            (MENU_ID_CONF, ScreenId::Conf),
            (MENU_ID_DEBRIEF, ScreenId::Debrief),
            (MENU_ID_GAMEPLAY, ScreenId::Gameplay),
            (MENU_ID_LOADING, ScreenId::Loading),
            (MENU_ID_RESEARCH, ScreenId::Research),
            (MENU_ID_SELECT, ScreenId::Select),
            (MENU_ID_LD_SAVE, ScreenId::LoadSave),
            (MENU_ID_MAP, ScreenId::Map),
            (MENU_ID_FLI_SUCCESS, ScreenId::Fli),
            (MENU_ID_FLI_FAILED_MISSION, ScreenId::Fli),
            (MENU_ID_FLI_TITLE, ScreenId::Fli),
            (MENU_ID_FLI_INTRO, ScreenId::Fli),
            (MENU_ID_FLI_GAME_LOST, ScreenId::Fli),
            (MENU_ID_FLI_MISSION_ABORTED, ScreenId::Fli),
            (MENU_ID_LOGOUT, ScreenId::Logout),
            (MENU_ID_FLI_TRANSITION, ScreenId::Fli),
            (MENU_ID_NO_MENU, ScreenId::Fli),
            (42, ScreenId::Fli),
        ];
        for (m, s) in expect {
            assert_eq!(screen_of(m), s, "選單 {m}");
        }
        for m in ALL_MENU_IDS {
            assert!(expect.iter().any(|(e, _)| *e == m), "選單 {m} 沒有列在對照表");
        }
    }

    #[test]
    fn no_current_menu_follows_native_mode() {
        use super::*;
        let app = crate::new_app(GameState::new());
        assert!(app.menus.current_menu().is_none());
        let s = touch_snapshot_for(&app, (888, 540), true);
        assert_eq!((s.screen, s.canvas), (ScreenId::Gameplay, (888, 540)));
        assert_eq!(s.battle.map(|b| b.alive), Some(0x0F));
        let s = touch_snapshot_for(&app, (640, 480), false);
        assert_eq!((s.screen, s.canvas, s.battle.is_none()), (ScreenId::Fli, (640, 480), true));
    }
}
