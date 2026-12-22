// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單工廠與各選單生命週期的測試（Rust 版新增）。

use fs_engine::app_context::AppContext;
use fs_engine::base_app::AppHooks;
use fs_engine::common::{DisplayProfile, Lang, SCREEN_WIDTH, display_profile, screen_height, set_display_profile};
use fs_engine::gfx::canvas::Canvas;
use fs_engine::menus::{MenuCtx, MenuFactory, MenuResources, Navigation};
use fs_engine::system::HeadlessSystem;
use fs_utils::io::file::FilePaths;
use fs_utils::misc::rng::GameRng;
use fs_utils::testdata::{freesynd_data_dir, synd_data_dir};

use crate::app::GameState;
use crate::core::tests::test_context;
use crate::menus::game_menu_factory::GameMenuFactory;
use crate::menus::game_menu_id::*;

/// 依環境變數 `FSR_MENUS_PROFILE`（`classic`、`hd-crisp`、`hd-smooth`）設定一次顯示設定檔，與 fs-engine 的選單測試相同。
pub(super) fn init_profile() {
    if let Some(p) = std::env::var("FSR_MENUS_PROFILE").ok().and_then(|s| DisplayProfile::from_name(&s)) {
        set_display_profile(p);
    }
}

/// 設了 `FSR_GAME_PREVIEW_DIR` 時把畫布存成 `<目錄>/<設定檔>-<name>.png`，供目視檢查。
pub(super) fn save_preview(canvas: &Canvas, name: &str) {
    let Some(dir) = std::env::var_os("FSR_GAME_PREVIEW_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{}-{name}.png", display_profile().name()));
    // 畫布底色透明：疊到黑底再存，與遊戲視窗看到的一樣
    let mut opaque = Canvas::new(canvas.width(), canvas.height());
    for (d, &s) in opaque.pixels_mut().iter_mut().zip(canvas.pixels()) {
        *d = if s >> 24 == 0 { 0xFF00_0000 } else { s | 0xFF00_0000 };
    }
    opaque.save_png(&path).unwrap();
    eprintln!("畫面：{}", path.display());
}

pub(super) struct Harness {
    pub(super) res: MenuResources,
    pub(super) app: AppContext,
    pub(super) game: GameState,
    pub(super) sys: HeadlessSystem,
    pub(super) canvas: Canvas,
    pub(super) nav: Navigation,
}

impl Harness {
    fn new(app: AppContext, res: MenuResources) -> Harness {
        init_profile();
        let mut game = GameState::with_rng(GameRng::with_seed(42));
        assert!(game.ctrl.reset(&app));
        Harness {
            res,
            app,
            game,
            sys: HeadlessSystem::new(),
            canvas: Canvas::new(SCREEN_WIDTH, screen_height()),
            nav: Navigation::new(),
        }
    }

    /// 有原版資料時：選單資源、遊戲動畫與 tile 都從原版讀，音效關閉。沒有設定 `FSR_SYND_DATA` 時為 `None`。
    pub(super) fn with_original_data(tag: &str) -> Option<Harness> {
        Self::with_original_data_in(tag, Lang::ChineseTc)
    }

    fn with_original_data_in(tag: &str, lang: Lang) -> Option<Harness> {
        let Some(synd) = synd_data_dir() else {
            eprintln!("略過：沒有設定 FSR_SYND_DATA");
            return None;
        };
        let dir = std::env::temp_dir().join(format!("fs-game-menus-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = FilePaths::new(freesynd_data_dir(), &synd, &dir, &dir);
        let mut app = AppContext::new();
        app.read_configuration_with_paths(paths, &dir.display().to_string(), lang).unwrap();
        let mut res = MenuResources::new();
        res.initialize(&app, false).unwrap();
        let mut h = Harness::new(app, res);
        assert!(h.game.ctrl.initialize(&h.app));
        h.game.initialize_engine(&mut h.app, true, false).unwrap();
        Some(h)
    }

    pub(super) fn ctx(&mut self) -> MenuCtx<'_, GameState> {
        MenuCtx {
            res: &mut self.res,
            app: &mut self.app,
            game: &mut self.game,
            sys: &mut self.sys,
            canvas: &mut self.canvas,
            nav: &mut self.nav,
        }
    }

    /// 建立、顯示、跑幾幀、離開，回傳顯示前的結果與畫布上非黑像素的數量。
    fn run_lifecycle(&mut self, id: i32) -> (bool, usize) {
        let mut factory = GameMenuFactory::new();
        let mut ctx = self.ctx();
        let mut menu = factory.create_custom_menu(&mut ctx, id).unwrap_or_else(|| panic!("選單 {id}"));
        assert_eq!(menu.base().id(), id);
        let shown = menu.handle_before_show(&mut ctx);
        for _ in 0..3 {
            menu.handle_tick(&mut ctx, 16);
            fs_engine::menus::menu::render(menu.as_mut(), &mut ctx);
        }
        let painted = count_painted(ctx.canvas);
        fs_engine::menus::menu::leave(menu.as_mut(), &mut ctx);
        (shown, painted)
    }
}

pub(super) fn count_painted(c: &Canvas) -> usize {
    // 不看 alpha：RGB 不是 0 就算有畫
    c.pixels().iter().filter(|&&p| p & 0x00FF_FFFF != 0).count()
}

/// 不含 FLI 的選單。
const SCREEN_MENUS: [i32; 10] = [
    MENU_ID_MAIN,
    MENU_ID_BRIEF,
    MENU_ID_CONF,
    MENU_ID_DEBRIEF,
    MENU_ID_GAMEPLAY,
    MENU_ID_LOADING,
    MENU_ID_RESEARCH,
    MENU_ID_SELECT,
    MENU_ID_LD_SAVE,
    MENU_ID_MAP,
];

#[test]
fn factory_creates_every_id() {
    let mut h = Harness::new(test_context("factory"), MenuResources::new());
    let mut factory = GameMenuFactory::new();
    for id in ALL_MENU_IDS {
        let mut ctx = h.ctx();
        let m = factory.create_custom_menu(&mut ctx, id);
        assert!(m.is_some(), "選單 {id}");
        assert_eq!(m.unwrap().base().id(), id);
    }
    // C++ 不建立遊戲失敗動畫與未知 id
    let mut ctx = h.ctx();
    assert!(factory.create_custom_menu(&mut ctx, MENU_ID_FLI_GAME_LOST).is_none());
    assert!(factory.create_custom_menu(&mut ctx, 1234).is_none());
}

#[test]
fn show_and_leave_animations() {
    let f = GameMenuFactory::new();
    assert_eq!(f.get_show_animation(MENU_ID_MAIN), "moption.dat");
    assert_eq!(f.get_leave_animation(MENU_ID_MAP), "mmapout.dat");
    assert!(!f.has_show_animation(MENU_ID_LOADING));
    assert!(!f.has_leave_animation(MENU_ID_FLI_INTRO));
    for id in [
        MENU_ID_MAIN,
        MENU_ID_BRIEF,
        MENU_ID_CONF,
        MENU_ID_DEBRIEF,
        MENU_ID_RESEARCH,
        MENU_ID_SELECT,
        MENU_ID_LD_SAVE,
        MENU_ID_MAP,
    ] {
        assert!(f.has_show_animation(id) && f.has_leave_animation(id), "選單 {id}");
    }
}

#[test]
fn every_menu_lifecycle_without_original_data() {
    let mut h = Harness::new(test_context("lifecycle"), MenuResources::new());
    for id in SCREEN_MENUS {
        h.run_lifecycle(id);
    }
}

/// 有原版資料時：真的選單資源、tile 與 `mmapblk.dat`。
///
/// 戰場與結算要有任務才能顯示（顯示前回傳 false，不畫東西）；載入畫面會讀真的任務，
/// 放在 [`loading_gameplay_debrief_with_original_data`]。
#[test]
fn every_menu_lifecycle_with_original_data() {
    let Some(mut h) = Harness::with_original_data("orig") else { return };
    for id in SCREEN_MENUS {
        if id == MENU_ID_LOADING {
            continue;
        }
        let (shown, painted) = h.run_lifecycle(id);
        if id == MENU_ID_GAMEPLAY || id == MENU_ID_DEBRIEF {
            assert!(!shown, "選單 {id} 沒有任務時不能顯示");
        } else {
            assert!(shown, "選單 {id}");
        }
        // 戰場以外的選單都會畫東西（文字、logo、地區或人形）
        if id != MENU_ID_GAMEPLAY {
            assert!(painted > 0, "選單 {id} 沒有畫任何東西");
        }
        h.canvas = Canvas::new(SCREEN_WIDTH, screen_height());
    }
}

/// 載入畫面讀入選取地區的任務（`load_mission`，含地表），戰場推進任務，放棄任務後結算，
/// 結算離開時刪除任務。
#[test]
fn loading_gameplay_debrief_with_original_data() {
    let Some(mut h) = Harness::with_original_data("flow") else { return };
    let (shown, _) = h.run_lifecycle(MENU_ID_LOADING);
    assert!(shown);
    assert!(h.game.ctrl.mission().is_some(), "載入畫面沒有載入任務");

    let mut factory = GameMenuFactory::new();
    let mut ctx = h.ctx();
    let mut menu = factory.create_custom_menu(&mut ctx, MENU_ID_GAMEPLAY).unwrap();
    assert!(menu.handle_before_show(&mut ctx));
    for _ in 0..60 {
        assert!(menu.handle_tick(&mut ctx, 16));
        fs_engine::menus::menu::render(menu.as_mut(), &mut ctx);
    }
    save_preview(ctx.canvas, "flow-gameplay");
    // Esc 放棄任務
    fs_engine::menus::menu::key_event(
        menu.as_mut(),
        &mut ctx,
        fs_engine::io::keys::Key::code(fs_engine::io::keys::KeyCode::Escape),
    );
    assert_eq!(ctx.nav.next_menu_id(), MENU_ID_FLI_MISSION_ABORTED);
    fs_engine::menus::menu::leave(menu.as_mut(), &mut ctx);

    let (shown, painted) = h.run_lifecycle(MENU_ID_DEBRIEF);
    assert!(shown && painted > 0);
    assert!(h.game.ctrl.mission().is_none(), "結算離開時要刪除任務");
}

/// 在公司設定改公司名稱：點「公司名稱」、清掉舊名、逐字輸入 `typed`、Return、按「接受」。回傳欄位最後顯示的名稱。
fn rename_company(h: &mut Harness, typed: &str) -> String {
    use fs_engine::common::{Point2D, map_y};
    use fs_engine::io::keys::{Key, KeyCode};
    use fs_engine::menus::menu::{MOUSE_LEFT_BUTTON, Menu, key_event, mouse_down_event, mouse_up_event};
    fn click(menu: &mut dyn Menu<GameState>, ctx: &mut MenuCtx<'_, GameState>, x: i32, y: i32) {
        mouse_down_event(menu, ctx, Point2D::new(x, map_y(y)), MOUSE_LEFT_BUTTON);
        mouse_up_event(menu, ctx, Point2D::new(x, map_y(y)), MOUSE_LEFT_BUTTON);
    }
    let mut factory = GameMenuFactory::new();
    let mut ctx = h.ctx();
    let mut menu = factory.create_custom_menu(&mut ctx, MENU_ID_CONF).unwrap();
    assert!(menu.handle_before_show(&mut ctx));
    click(menu.as_mut(), &mut ctx, 400, 100);
    for _ in 0..40 {
        key_event(menu.as_mut(), &mut ctx, Key::code(KeyCode::Backspace));
    }
    for c in typed.chars() {
        key_event(menu.as_mut(), &mut ctx, Key { key_code: KeyCode::Text, code_point: c as u32 });
    }
    let id = menu.base().captured_input().expect("公司名稱欄位取得焦點");
    let shown = menu.base().text_field(id).unwrap().text().to_owned();
    key_event(menu.as_mut(), &mut ctx, Key::code(KeyCode::Return));
    click(menu.as_mut(), &mut ctx, 60, 358);
    shown
}

/// 欄位裡看得到的公司名稱，存檔再讀檔後一字不差（設計文件第 11 節第 4 題）。存檔欄位是 16 位元組，
/// 中文一字 3 位元組：放不下的字在輸入時就不收，不能等到存檔才截斷。英文仍可輸入 16 個字。
#[test]
fn company_name_shown_is_the_name_after_reload() {
    let Some(mut h) = Harness::with_original_data("rename") else { return };
    for (typed, expected) in [
        ("極道梟雄公司", "極道梟雄公"),
        ("極道梟雄", "極道梟雄"),
        ("A極道梟雄公", "A極道梟雄公"),
        ("ABCDEFGHIJKLMNOPQ", "ABCDEFGHIJKLMNOP"),
    ] {
        let shown = rename_company(&mut h, typed);
        assert_eq!(h.game.ctrl.session().company_name(), shown, "「接受」寫回的名稱");
        let path = std::env::temp_dir().join(format!("fsr-rename-{}.fsg", std::process::id()));
        assert!(h.game.ctrl.save_game_to_path(&path, "TEST"));
        let mut other = Harness::with_original_data("rename-load").unwrap();
        assert!(other.game.ctrl.load_game_from_path(&other.app, &other.res.logos, &path));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(other.game.ctrl.session().company_name(), shown, "輸入 {typed}：讀回的名稱與畫面不同");
        assert_eq!(shown, expected, "輸入 {typed}");
    }
}

/// 觸控輸入對話框的過濾字集與引擎欄位收的字相同（逐碼位比對 U+0020 到 U+FFFF）。不同時，通過過濾、
/// 又被引擎丟掉的字不會提示玩家，還會佔掉欄位的位元組額度。
#[test]
fn touch_charset_matches_what_the_field_accepts() {
    use fs_engine::gfx::font_manager::{FontSize, typeable_charset};
    for lang in Lang::ALL {
        let Some(h) = Harness::with_original_data_in(&format!("charset-{lang:?}"), lang) else { return };
        let pack = std::fs::read(freesynd_data_dir().join(lang.cjk_font_files().0)).unwrap();
        let set = typeable_charset(lang, Some(&pack));
        let differ: String = (0x20..0x1_0000u32)
            .filter(|&cp| set.contains(&cp) != h.res.is_printable(FontSize::Size2, cp))
            .filter_map(char::from_u32)
            .take(20)
            .collect();
        assert!(differ.is_empty(), "{lang:?}：{differ:?}");
    }
}

/// 沒取過名的存檔讀回後，公司名稱是空的，欄位照常能輸入。存檔裡整欄都是 NUL；C++ 取名稱時走 `c_str()`，
/// 在第一個 NUL 結束。
#[test]
fn unnamed_company_can_be_named_after_reload() {
    let Some(h) = Harness::with_original_data("unnamed") else { return };
    let path = std::env::temp_dir().join(format!("fsr-unnamed-{}.fsg", std::process::id()));
    assert!(h.game.ctrl.save_game_to_path(&path, "TEST"));
    let mut other = Harness::with_original_data("unnamed-load").unwrap();
    assert!(other.game.ctrl.load_game_from_path(&other.app, &other.res.logos, &path));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(other.game.ctrl.session().company_name(), "");
    assert_eq!(other.game.ctrl.session().user_name(), "");
    assert_eq!(rename_company(&mut other, "極A"), "極A");
}

/// 浮動模式（4:3 平板，兩側沒有黑邊）的覆蓋層元件不蓋住遊戲自己的按鈕、清單與輸入欄：蓋住時，點遊戲按鈕露出的
/// 半邊與點被蓋住的半邊會觸發不同的動作（例如簡報的「情報」右半邊變成「選單」）。
#[test]
fn floating_overlay_does_not_cover_game_widgets() {
    let Some(mut h) = Harness::with_original_data("floating") else { return };
    let mut factory = GameMenuFactory::new();
    let (mut covered, mut kept) = (Vec::new(), Vec::new());
    for id in [
        MENU_ID_MAIN,
        MENU_ID_CONF,
        MENU_ID_MAP,
        MENU_ID_BRIEF,
        MENU_ID_SELECT,
        MENU_ID_RESEARCH,
        MENU_ID_LD_SAVE,
        MENU_ID_DEBRIEF,
    ] {
        let mut ctx = h.ctx();
        let mut menu = factory.create_custom_menu(&mut ctx, id).unwrap();
        menu.handle_before_show(&mut ctx);
        let snap = crate::touch::snapshot_of_menu(menu.as_ref(), &h.game, Lang::ChineseTc);
        let mut t = fs_touch::TouchTranslator::new(fs_touch::TouchSettings::default());
        t.set_viewport((2048, 1536), fs_touch::Insets::default(), 2.0, snap.canvas);
        t.on_tick(0, &snap, &mut Vec::new());
        assert!(!t.viewport().is_docked());
        for w in &t.overlay().widgets {
            if let fs_touch::WidgetKind::Shortcut(i) = w.kind {
                kept.push(t.overlay().shortcuts[i as usize].label.clone());
            }
            let (x0, y0) = t.viewport().to_logical((w.rect.x, w.rect.y));
            let (x1, y1) = t.viewport().to_logical((w.rect.right(), w.rect.bottom()));
            // 世界地圖整塊是一個可點區，浮動鈕必定壓到一角；被壓到的領地可用「上一個／下一個領地」選
            for z in snap.zones.iter().filter(|z| !z.flags.contains(fs_touch::ZoneFlags::NO_SNAP)) {
                let r = z.rect;
                if x0 < r.x + r.w && x1 > r.x && y0 < r.y + r.h && y1 > r.y {
                    covered.push(format!(
                        "{:?}：{:?} 蓋住 {:?}",
                        snap.screen,
                        w.kind,
                        z.label.as_ref().map_or("（無標籤）", |s| s)
                    ));
                }
            }
        }
    }
    assert!(covered.is_empty(), "{covered:#?}");
    // 留下畫面上沒有對應按鈕的，以及原鈕太小的（「情報」「增強」高 19 dp）
    let labels: Vec<_> = kept.iter().map(String::as_str).collect();
    assert_eq!(labels, ["上一個領地", "下一個領地", "情報", "增強", "全員套用"]);
}

fn floating_frame(snap: &fs_touch::TouchSnapshot, window: (u32, u32), dp: f32) -> fs_touch::TouchTranslator {
    let mut t = fs_touch::TouchTranslator::new(fs_touch::TouchSettings::default());
    t.set_viewport(window, fs_touch::Insets::default(), dp, snap.canvas);
    t.on_tick(0, snap, &mut Vec::new());
    assert!(!t.viewport().is_docked());
    t
}

/// 世界地圖選到己方領地時出現稅率快捷鈕。遊戲的稅率鈕是圖片沒有文字，快捷鈕要自己有標籤，不能是空白鈕。
/// 長按一次 10% 只有快捷鈕做得到，所以畫面再大、遊戲按鈕再好點也要留著。
#[test]
fn tax_shortcuts_are_labelled_and_kept_on_large_screens() {
    use crate::core::game_session::StatusBlk;
    for (lang, expected) in [
        (Lang::ChineseTc, ["稅 -", "稅 +"]),
        (Lang::ChineseSc, ["税 -", "税 +"]),
        (Lang::Japanese, ["税 -", "税 +"]),
        (Lang::English, ["TAX -", "TAX +"]),
    ] {
        let Some(mut h) = Harness::with_original_data_in(&format!("tax-{lang:?}"), lang) else { return };
        h.game.ctrl.session_mut().selected_block_mut().status = StatusBlk::Finished;
        let mut factory = GameMenuFactory::new();
        let mut ctx = h.ctx();
        let mut menu = factory.create_custom_menu(&mut ctx, MENU_ID_MAP).unwrap();
        assert!(menu.handle_before_show(&mut ctx));
        let snap = crate::touch::snapshot_of_menu(menu.as_ref(), &h.game, lang);
        assert!(snap.hotkeys.iter().all(|k| !k.label.is_empty()), "{lang:?}：{:?}", snap.hotkeys);
        // 1 dp/px 的 4096×3072：稅率鈕在畫面上已超過 24 dp
        let t = floating_frame(&snap, (4096, 3072), 1.0);
        let shown: Vec<_> = t.overlay().shortcuts.iter().map(|s| s.label.as_str()).collect();
        for e in expected {
            let i = shown.iter().position(|s| *s == e).unwrap_or_else(|| panic!("{lang:?} 沒有「{e}」：{shown:?}"));
            assert!(t.overlay().widget(fs_touch::WidgetKind::Shortcut(i as u16)).is_some(), "「{e}」沒有顯示");
        }
    }
}

/// 16:9、360 dp 高的手機（1920×1080、3 dp/px）黑邊不足，走浮動模式。改名面板開著時，輸入鈕 ✎ 不蓋住「確定」「取消」。
#[test]
fn input_button_does_not_cover_the_naming_panel() {
    use fs_engine::common::{Point2D, map_y};
    use fs_engine::menus::menu::{MOUSE_LEFT_BUTTON, mouse_down_event, mouse_up_event};
    let Some(mut h) = Harness::with_original_data("input-button") else { return };
    let mut factory = GameMenuFactory::new();
    let mut ctx = h.ctx();
    let mut menu = factory.create_custom_menu(&mut ctx, MENU_ID_CONF).unwrap();
    assert!(menu.handle_before_show(&mut ctx));
    let p = Point2D::new(400, map_y(100));
    mouse_down_event(menu.as_mut(), &mut ctx, p, MOUSE_LEFT_BUTTON);
    mouse_up_event(menu.as_mut(), &mut ctx, p, MOUSE_LEFT_BUTTON);
    let snap = crate::touch::snapshot_of_menu(menu.as_ref(), &h.game, Lang::ChineseTc);
    assert!(snap.text_capture.is_some());
    let t = floating_frame(&snap, (1920, 1080), 3.0);
    let ink = t.overlay().widget(fs_touch::WidgetKind::Input).expect("輸入鈕").rect;
    for z in &snap.zones {
        let r = t.viewport().logical_rect_to_px(z.rect);
        let apart = ink.right() <= r.x || r.right() <= ink.x || ink.bottom() <= r.y || r.bottom() <= ink.y;
        assert!(apart, "✎ 蓋住 {:?}", z.label);
    }
}
