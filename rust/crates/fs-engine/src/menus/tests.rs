// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單框架的單元測試：以合成 sprite、FreeSynd 自有的語言檔與 CJK 字型包、合成 FLI 驗證 widget、
//! 快速鍵、焦點、切換時機、文字欄位、清單、切換鈕群組、轉場動畫與錯誤流程。不需要原版資料。
//!
//! 座標都經 [`map_y`]，所以三種顯示設定檔都適用。以 `FSR_MENUS_PROFILE=classic|hd-crisp|hd-smooth`
//! 指定設定檔（預設 hd-crisp）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use fs_utils::io::file::FilePaths;
use fs_utils::misc::seq_model::{RangeError, SequenceModel};

use crate::app_context::AppContext;
use crate::common::{Color, DisplayProfile, Lang, Point2D, map_y, set_display_profile};
use crate::gfx::canvas::Canvas;
use crate::gfx::font_manager::{FontManager, FontSize};
use crate::gfx::logo_manager::LogoManager;
use crate::gfx::sprite_manager::SpriteManager;
use crate::gfx::testutil::{SyntheticSprites, freesynd_paths, test_palette};
use crate::io::keys::{Key, KeyCode, key_mod, mouse_button};
use crate::menus::audio::{MENU_CHANGE, MUSIC_SONG_INTRO, MenuAudio, MusicSongId, NO_SOUND, SampleType};
use crate::menus::fli_menu::{FliMenu, FrameEvent};
use crate::menus::fli_player::tests::tiny_fli;
use crate::menus::{
    ActionCtx, ActionDesc, CursorType, FormatArg, MENU_ID_FLI_TRANSITION, MENU_ID_LOGOUT, MENU_ID_NO_MENU, Menu,
    MenuBase, MenuCtx, MenuFactory, MenuHost, MenuManager, MenuResources, UiEnv, WidgetId,
};
use crate::system::{CursorKind, Event, HeadlessSystem, System};

const MAIN: i32 = 1;
const CONF: i32 = 2;
const LIST: i32 = 3;
const FLI_CUSTOM: i32 = 50;

/// 依環境變數設定一次顯示設定檔。
fn init_profile() {
    if let Some(p) = std::env::var("FSR_MENUS_PROFILE").ok().and_then(|s| DisplayProfile::from_name(&s)) {
        set_display_profile(p);
    }
}

#[test]
fn profile_from_env_is_applied() {
    init_profile();
    if let Some(p) = std::env::var("FSR_MENUS_PROFILE").ok().and_then(|s| DisplayProfile::from_name(&s)) {
        assert_eq!(crate::common::display_profile(), p);
    }
    eprintln!("顯示設定檔：{}，畫布高 {}", crate::common::display_profile().name(), crate::common::screen_height());
}

fn unique_dir(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "fsr-menus-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 合成選單 sprite（1200 個 5×8）、合成戰場與 intro 字型，加上 `rust/assets` 的 CJK 字型包。
pub(crate) fn synthetic_resources() -> MenuResources {
    let pal = test_palette();
    let sprites = || {
        let mut syn = SyntheticSprites::default();
        for i in 0..1200 {
            syn.push_raw(5, 8, &[(1 + i % 14) as u8; 40], true);
        }
        let mut m = SpriteManager::new(true, 512);
        assert!(m.load_sprites_from_data(&syn.tab, &syn.dat, &pal));
        m
    };
    let menu = sprites();
    let mut intro_syn = SyntheticSprites::default();
    for i in 0..100 {
        intro_syn.push_raw(6, 8, &[(1 + i % 14) as u8; 48], true);
    }
    let mut intro = SpriteManager::new(true, 512);
    assert!(intro.load_sprites_from_data(&intro_syn.tab, &intro_syn.dat, &pal));
    let mut fm = FontManager::new();
    fm.load_fonts_from_sprites(&menu, sprites(), Some(intro)).unwrap();
    let fp = freesynd_paths();
    assert!(fm.load_cjk_font(
        fp.get_freesynd_data_full_path("fonts/chinese-16.fnt"),
        fp.get_freesynd_data_full_path("fonts/chinese-12.fnt"),
        &pal
    ));
    MenuResources::from_parts(pal, menu, fm, LogoManager::new())
}

/// 中文語言檔；原版資料夾是一個暫存資料夾，裡面只有合成的 `mtest.dat`。
fn test_context() -> AppContext {
    let orig = unique_dir("orig");
    std::fs::write(orig.join("mtest.dat"), tiny_fli()).unwrap();
    let conf = unique_dir("conf");
    let paths = FilePaths::new(fs_utils::testdata::freesynd_data_dir(), orig, PathBuf::new(), conf.join("save"));
    let mut app = AppContext::new();
    app.read_configuration_with_paths(paths, &conf.display().to_string(), Lang::ChineseTc).unwrap();
    assert_eq!(app.get_message("MENU_MAIN_BUT"), "選單(&M)");
    app
}

/// 記下錯誤訊息的 System。
struct TestSys {
    inner: HeadlessSystem,
    errors: RefCell<Vec<String>>,
}

impl System for TestSys {
    fn ticks(&self) -> u32 {
        self.inner.ticks()
    }
    fn show_error(&self, msg: &str) {
        self.errors.borrow_mut().push(msg.to_string());
    }
    fn set_native_aspect_ratio(&mut self, native: bool) {
        self.inner.set_native_aspect_ratio(native)
    }
    fn game_width(&self) -> i32 {
        self.inner.game_width()
    }
    fn game_height(&self) -> i32 {
        self.inner.game_height()
    }
    fn mouse_pos(&self) -> (Point2D, u32) {
        self.inner.mouse_pos()
    }
    fn hide_cursor(&mut self) {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) {
        self.inner.show_cursor()
    }
    fn set_cursor(&mut self, kind: CursorKind) {
        self.inner.set_cursor(kind)
    }
    fn key_mod_state(&self) -> i32 {
        self.inner.key_mod_state()
    }
    fn is_key_down(&self, key: KeyCode) -> bool {
        self.inner.is_key_down(key)
    }
    fn start_receive_text(&mut self) {
        self.inner.start_receive_text()
    }
    fn stop_receive_text(&mut self) {
        self.inner.stop_receive_text()
    }
    fn language_from_system(&self) -> Lang {
        self.inner.language_from_system()
    }
    fn request_quit(&mut self) {
        self.inner.request_quit()
    }
}

/// 測試用的 game 層狀態：記下音效呼叫與選單動作。
#[derive(Default)]
struct TestGame {
    audio: Vec<String>,
    actions: Vec<(i32, ActionDesc)>,
    ticks: Vec<i32>,
    log: Vec<String>,
    fail_show: bool,
    fail_tick: bool,
    list: Vec<String>,
}

impl MenuAudio for TestGame {
    fn play_sample(&mut self, sample: usize, channel: i32) {
        self.audio.push(format!("play {sample} {channel}"));
    }
    fn play_intro_sample(&mut self, sample: usize, channel: i32) {
        self.audio.push(format!("intro {sample} {channel}"));
    }
    fn stop_samples(&mut self) {
        self.audio.push("stop".into());
    }
    fn toggle_sound(&mut self) {
        self.audio.push("toggle_sound".into());
    }
    fn increase_sound_volume(&mut self) {
        self.audio.push("sound+".into());
    }
    fn decrease_sound_volume(&mut self) {
        self.audio.push("sound-".into());
    }
    fn sound_volume(&self) -> i32 {
        77
    }
    fn play_song(&mut self, song: MusicSongId) {
        self.audio.push(format!("song {song}"));
    }
    fn stop_song(&mut self) {
        self.audio.push("stop_song".into());
    }
    fn toggle_music(&mut self) {
        self.audio.push("toggle_music".into());
    }
    fn increase_music_volume(&mut self) {
        self.audio.push("music+".into());
    }
    fn decrease_music_volume(&mut self) {
        self.audio.push("music-".into());
    }
}

/// 主選單：靜態文字、按鈕（含停用與隱藏）、圖示按鈕、三個切換鈕。
struct MainMenu {
    base: MenuBase,
    title: WidgetId,
    conf: WidgetId,
    list: WidgetId,
    act: WidgetId,
    disabled: WidgetId,
    hidden: WidgetId,
    image: WidgetId,
    toggles: [WidgetId; 3],
}

impl MainMenu {
    fn new(env: &UiEnv) -> MainMenu {
        let mut base = MenuBase::new(MAIN, MAIN, true);
        base.cursor_on_show = CursorType::MenuCursor;
        let title = base.add_static(env, 10, 10, "#MAIN_TITLE", FontSize::Size4, true);
        let conf = base.add_option(env, 100, 100, 200, 20, "#MENU_MAIN_BUT", FontSize::Size2, CONF);
        let list = base.add_option(env, 100, 130, 200, 20, "&List", FontSize::Size2, LIST);
        let act = base.add_option(env, 100, 160, 200, 20, "&Act", FontSize::Size2, MENU_ID_NO_MENU);
        let disabled = base.add_option(env, 100, 190, 200, 20, "&Zed", FontSize::Size2, MENU_ID_LOGOUT);
        base.option_mut(disabled).unwrap().set_widget_enabled(false);
        let hidden =
            base.add_option_ex(env, 100, 220, 200, 20, "&Hidden", FontSize::Size2, MENU_ID_LOGOUT, false, true, 0, 0);
        let image = base.add_image_option(env, 10, 250, 10, 11, true);
        let toggles = [
            base.add_toggle_action(env, 100, 280, 60, 20, "&One", FontSize::Size2, true),
            base.add_toggle_action(env, 170, 280, 60, 20, "T&wo", FontSize::Size2, false),
            base.add_toggle_action(env, 240, 280, 60, 20, "&Three", FontSize::Size2, false),
        ];
        MainMenu { base, title, conf, list, act, disabled, hidden, image, toggles }
    }
}

impl Menu<TestGame> for MainMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }
    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, TestGame>, _elapsed: u32) -> bool {
        ctx.game.ticks.push(MAIN);
        if ctx.game.fail_tick {
            ctx.res.last_error.set_error("MainMenu", "handleTick", "tick failed");
            return false;
        }
        true
    }
    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, TestGame>, action: &ActionDesc) {
        ctx.game.actions.push((MAIN, *action));
    }
    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, TestGame>) {
        ctx.game.log.push("leave main".into());
    }
    fn handle_app_command(&mut self, ctx: &mut MenuCtx<'_, TestGame>, cmd: u32) {
        ctx.game.log.push(format!("app {cmd}"));
    }
}

/// 設定選單：兩個文字欄位，不快取。
struct ConfMenu {
    base: MenuBase,
    tf1: WidgetId,
    tf2: WidgetId,
}

impl ConfMenu {
    fn new(env: &UiEnv) -> ConfMenu {
        let mut base = MenuBase::new(CONF, MAIN, true);
        base.is_cachable = false;
        base.cursor_on_show = CursorType::MenuCursor;
        let tf1 = base.add_text_field(env, 100, 100, 200, 20, FontSize::Size2, 10, true, true);
        let tf2 = base.add_text_field(env, 100, 140, 200, 20, FontSize::Size2, 20, false, true);
        ConfMenu { base, tf1, tf2 }
    }
}

impl Menu<TestGame> for ConfMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }
    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, TestGame>) -> bool {
        if ctx.game.fail_show {
            ctx.res.last_error.set_error("ConfMenu", "handleBeforeShow", "show failed");
            return false;
        }
        true
    }
    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, TestGame>, _elapsed: u32) -> bool {
        ctx.game.ticks.push(CONF);
        true
    }
    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, TestGame>) {
        ctx.game.log.push("leave conf".into());
    }
}

/// 清單選單：清單與隊伍清單，內容來自 game 層。
struct ListMenu {
    base: MenuBase,
    list: WidgetId,
    team: WidgetId,
}

impl ListMenu {
    fn new(env: &UiEnv) -> ListMenu {
        let mut base = MenuBase::new(LIST, MAIN, false);
        base.cursor_on_show = CursorType::GameplayCursor;
        let list = base.add_list_box(100, 100, 200, 100, true);
        let team = base.add_team_list_box(env, 350, 100, 200, 120, true);
        ListMenu { base, list, team }
    }
}

/// 以 `Vec<Option<String>>` 實作的模型，空的元素對應 C++ 的空指標。
struct NamesModel(Vec<Option<String>>);

impl SequenceModel for NamesModel {
    type Element = Option<String>;
    fn get_labels(&self, labels: &mut Vec<String>) {
        labels.extend(self.0.iter().map(|e| e.clone().unwrap_or_default()));
    }
    fn get_element(&self, i: u32) -> Result<Self::Element, RangeError> {
        self.0.get(i as usize).cloned().ok_or(RangeError("out of range"))
    }
    fn get_line_for_element(&self, element: &Self::Element) -> i32 {
        self.0.iter().position(|e| e == element).map_or(-1, |p| p as i32)
    }
    fn size(&self) -> usize {
        self.0.len()
    }
    fn clear(&mut self) {
        self.0.clear();
    }
}

impl Menu<TestGame> for ListMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }
    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, TestGame>) -> bool {
        let model = NamesModel(ctx.game.list.iter().map(|s| (!s.is_empty()).then(|| s.clone())).collect());
        self.base.list_box_mut(self.list).unwrap().set_model(&model, Option::is_some);
        self.base.team_list_box_mut(self.team).unwrap().set_model(&model, Option::is_some);
        true
    }
    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, TestGame>, action: &ActionDesc) {
        ctx.game.actions.push((LIST, *action));
    }
}

/// 轉場動畫測試用的事件表：第 0 格設字幕並播 intro 音效，第 1 格清字幕。
const CUSTOM_EVENTS: &[FrameEvent] = &[
    FrameEvent { frame: 0, sound: 7, snd_chan: 2, subtitle: Some("LGOUT_TITLE") },
    FrameEvent { frame: 1, sound: NO_SOUND, snd_chan: 0, subtitle: Some("") },
    FrameEvent::END,
    // 結尾之後的項目不處理
    FrameEvent { frame: 1, sound: 99, snd_chan: 0, subtitle: None },
];

#[derive(Default)]
struct TestFactory {
    show: HashMap<i32, String>,
    leave: HashMap<i32, String>,
}

impl MenuFactory<TestGame> for TestFactory {
    fn create_custom_menu(&mut self, ctx: &mut MenuCtx<'_, TestGame>, menu_id: i32) -> Option<Box<dyn Menu<TestGame>>> {
        let env = ctx.env();
        match menu_id {
            MAIN => Some(Box::new(MainMenu::new(&env))),
            CONF => Some(Box::new(ConfMenu::new(&env))),
            LIST => Some(Box::new(ListMenu::new(&env))),
            FLI_CUSTOM => {
                let mut f = FliMenu::new(FLI_CUSTOM, MAIN);
                // 等玩家按鍵、可跳過、intro 音效與曲目
                f.add_fli_desc("mtest.dat", 10, true, true, true, CUSTOM_EVENTS, SampleType::Intro, MUSIC_SONG_INTRO);
                f.set_next_menu(MAIN);
                Some(Box::new(f))
            }
            _ => None,
        }
    }
    fn get_show_animation(&self, menu_id: i32) -> &str {
        self.show.get(&menu_id).map_or("", String::as_str)
    }
    fn get_leave_animation(&self, menu_id: i32) -> &str {
        self.leave.get(&menu_id).map_or("", String::as_str)
    }
}

struct Harness {
    mgr: MenuManager<TestGame>,
    app: AppContext,
    game: TestGame,
    sys: TestSys,
    canvas: Canvas,
}

macro_rules! host {
    ($h:expr) => {
        MenuHost { app: &mut $h.app, game: &mut $h.game, sys: &mut $h.sys, canvas: &mut $h.canvas }
    };
}

impl Harness {
    fn new(factory: TestFactory) -> Harness {
        init_profile();
        let mut mgr = MenuManager::new(Box::new(factory));
        mgr.res = synthetic_resources();
        Harness {
            mgr,
            app: test_context(),
            game: TestGame::default(),
            sys: TestSys { inner: HeadlessSystem::new(), errors: RefCell::new(Vec::new()) },
            canvas: Canvas::new(crate::common::SCREEN_WIDTH, crate::common::screen_height()),
        }
    }

    /// 開到 `menu`（沒有動畫時一幀就到）。
    fn start(factory: TestFactory, menu: i32) -> Harness {
        let mut h = Harness::new(factory);
        h.mgr.goto_menu(menu);
        h.tick(1);
        h
    }

    /// 一幀：清畫面、handle_tick、繪製。對應 BaseApp 主迴圈。
    fn tick(&mut self, ms: u32) {
        self.canvas.clear(Color::BLACK);
        let mut host = host!(self);
        self.mgr.handle_tick(&mut host, ms);
        self.mgr.render_menu(&mut host);
    }

    fn event(&mut self, ev: Event) {
        let mut host = host!(self);
        self.mgr.handle_event(&mut host, &ev);
    }

    fn motion(&mut self, x: i32, y: i32) {
        self.sys.inner.mouse = Point2D::new(x, y);
        self.event(Event::MouseMotion { x, y, state: 0, key_mods: 0 });
    }

    fn click(&mut self, x: i32, y: i32) {
        self.motion(x, y);
        self.event(Event::MouseDown { x, y, button: mouse_button::LEFT, key_mods: 0 });
        self.event(Event::MouseUp { x, y, button: mouse_button::LEFT, key_mods: 0 });
    }

    fn key(&mut self, code: KeyCode) {
        self.event(Event::key_down(code, 0));
    }

    fn text(&mut self, c: char) {
        self.event(Event::KeyDown { key: Key::text(c as u32), key_mods: 0 });
    }

    fn current(&self) -> Option<i32> {
        self.mgr.current_menu_id()
    }

    fn base(&self) -> &MenuBase {
        self.mgr.current_menu().expect("沒有目前選單").base()
    }

    fn env(&self) -> UiEnv<'_> {
        UiEnv::new(&self.mgr.res, &self.app)
    }
}

/// 某個按鈕中心點。
fn center_of(base: &MenuBase, id: WidgetId) -> (i32, i32) {
    let a = base.action(id).unwrap().action_base();
    (a.x() + a.width() / 2, a.y() + a.height() / 2)
}

#[test]
fn widget_creation_hotkeys_and_text() {
    let h = Harness::new(TestFactory::default());
    let env = h.env();
    let m = MainMenu::new(&env);
    let b = &m.base;

    // 靜態文字以語言檔解析，y 經 map_y
    let title = b.get_static(m.title).unwrap();
    assert_eq!(title.text(), "主選單");
    assert_eq!((title.x(), title.y()), (10, map_y(10)));
    assert!(title.is_highlighted());

    // 語言檔的 "選單(&M)"：'&' 去掉，M 是快速鍵
    let conf = b.option(m.conf).unwrap();
    assert_eq!(conf.label().text(), "選單(M)");
    assert_eq!(conf.hot_key_code(), KeyCode::M);
    assert_eq!((conf.x(), conf.y(), conf.width(), conf.height()), (100, map_y(100), 200, 20));
    // 標籤垂直置中：y + h/2 - 字高/2 + 1
    let th = h.mgr.res.menu_text_height(FontSize::Size2, true);
    assert_eq!(conf.label().y(), map_y(100) + 10 - th / 2 + 1);
    // 置中：anchor = (x + x + w) / 2 - 字寬 / 2，MenuText 寬度為 200 - 4
    let tw = h.mgr.res.menu_text_width(FontSize::Size2, "選單(M)", true);
    assert_eq!(conf.label().anchor().x, (100 + 100 + 196) / 2 - tw / 2);

    assert_eq!(b.hot_key(KeyCode::M), Some(m.conf));
    assert_eq!(b.hot_key(KeyCode::L), Some(m.list));
    assert_eq!(b.hot_key(KeyCode::A), Some(m.act));
    assert_eq!(b.hot_key(KeyCode::Z), Some(m.disabled));
    assert_eq!(b.hot_key(KeyCode::H), Some(m.hidden));
    assert_eq!(b.hot_key(KeyCode::W), None, "切換鈕不登記快速鍵（照 C++ addToggleAction）");
    assert!(!b.option(m.disabled).unwrap().is_widget_enabled());
    assert!(!b.option(m.hidden).unwrap().is_visible());

    // 圖示按鈕：大小取暗色 sprite 的 2 倍，沒有文字
    let img = b.option(m.image).unwrap();
    assert_eq!((img.width(), img.height(), img.label().text()), (10, 16, ""));
    assert!(!img.is_hot_key_defined());

    // 切換鈕初始狀態
    assert!(b.toggle(m.toggles[0]).unwrap().is_selected());
    assert!(b.toggle(m.toggles[0]).unwrap().label().is_highlighted());
    assert!(!b.toggle(m.toggles[1]).unwrap().is_selected());

    // id 在選單內唯一（按鈕與它的標籤各佔一個）
    let mut ids: Vec<WidgetId> = b.actions().iter().map(|a| a.id()).chain(b.statics().iter().map(|s| s.id())).collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);

    // 其他 '&' 規則：第二個 '&' 保留；'&' 之後第一個英文字母才是快速鍵
    let mut b2 = MenuBase::new(9, 9, false);
    let o1 = b2.add_option(&env, 0, 0, 100, 20, "A&&B", FontSize::Size1, MENU_ID_NO_MENU);
    let o2 = b2.add_option(&env, 0, 0, 100, 20, "&選X", FontSize::Size1, MENU_ID_NO_MENU);
    let o3 = b2.add_option(&env, 0, 0, 100, 20, "沒有", FontSize::Size1, MENU_ID_NO_MENU);
    assert_eq!((b2.option(o1).unwrap().label().text(), b2.option(o1).unwrap().hot_key_code()), ("A&B", KeyCode::B));
    assert_eq!((b2.option(o2).unwrap().label().text(), b2.option(o2).unwrap().hot_key_code()), ("選X", KeyCode::X));
    assert_eq!(b2.option(o3).unwrap().hot_key_code(), KeyCode::Unknown);
    b2.register_hot_key(KeyCode::Text, o3);
    b2.register_hot_key(KeyCode::Unknown, o3);
    assert_eq!(b2.hot_key(KeyCode::Text), None);

    // 置中的靜態文字與格式化
    let s = b2.add_static_width(&env, 0, 180, 640, "#LGOUT_TITLE", FontSize::Size4, true);
    let st = b2.static_mut(s).unwrap();
    let tw = h.mgr.res.menu_text_width(FontSize::Size4, "登出中", true);
    assert_eq!((st.text(), st.anchor().x, st.y()), ("登出中", 320 - tw / 2, map_y(180)));
    st.set_text_formated(&env, "%s %02d%%", &[FormatArg::Str("中"), FormatArg::Int(5)]);
    assert_eq!(st.text(), "中 05%");
    st.set_text_formated(&env, "#MAIN_CONF", &[]);
    assert_eq!(st.text(), "公司設定");
    st.set_text_resolve(&env, "#MAIN_CONF", false);
    assert_eq!(st.text(), "#MAIN_CONF");
    st.set_location(5, 7);
    assert_eq!((st.x(), st.y()), (5, 7));
}

#[test]
fn start_menu_cursor_and_focus_follow_mouse() {
    let mut h = Harness::new(TestFactory::default());
    let env = h.env();
    let probe = MainMenu::new(&env);
    let (ax, ay) = center_of(&probe.base, probe.act);
    // 顯示前游標已在 Act 上：顯示後立刻變亮
    h.sys.inner.mouse = Point2D::new(ax, ay);
    h.sys.inner.cursor_visible = false;
    h.mgr.goto_menu(MAIN);
    assert!(h.mgr.nav().is_dropping_events());
    h.tick(1);
    assert_eq!(h.current(), Some(MAIN));
    assert!(!h.mgr.nav().is_dropping_events());
    assert!(h.sys.inner.cursor_visible);
    assert_eq!(h.sys.inner.cursor, CursorKind::Menu);
    assert_eq!(h.base().focused_widget(), probe.act);
    assert!(h.base().option(probe.act).unwrap().label().is_highlighted());

    // 移到 conf：act 失去焦點，conf 取得
    let (cx, cy) = center_of(&probe.base, probe.conf);
    h.motion(cx, cy);
    assert_eq!(h.base().focused_widget(), probe.conf);
    assert!(!h.base().option(probe.act).unwrap().label().is_highlighted());
    assert!(h.base().option(probe.conf).unwrap().label().is_highlighted());

    // 左邊界不算在內，上邊界算
    let (bx, by, bh) = {
        let a = h.base().option(probe.conf).unwrap();
        (a.x(), a.y(), a.height())
    };
    h.motion(bx, by + 1);
    assert_eq!(h.base().focused_widget(), -1);
    h.motion(bx + 1, by);
    assert_eq!(h.base().focused_widget(), probe.conf);
    h.motion(bx + 1, by + bh);
    assert_eq!(h.base().focused_widget(), -1);

    // 停用與隱藏的按鈕不取得焦點
    let (dx, dy) = center_of(&probe.base, probe.disabled);
    h.motion(dx, dy);
    assert_eq!(h.base().focused_widget(), -1);
    let (hx, hy) = center_of(&probe.base, probe.hidden);
    h.motion(hx, hy);
    assert_eq!(h.base().focused_widget(), -1);

    // 畫面：標題與按鈕都有畫出東西，停用的按鈕畫成灰色
    h.tick(1);
    let t = h.base().get_static(probe.title).unwrap();
    assert!(region_painted(&h.canvas, t.anchor().x, t.anchor().y, t.width(), t.height()));
    let d = h.base().option(probe.disabled).unwrap().label();
    let grey = Color::rgba(104, 124, 104, 255);
    let mut has_grey = false;
    for x in d.anchor().x..d.anchor().x + d.width() {
        for y in d.anchor().y..d.anchor().y + d.height() {
            let c = h.canvas.get(x, y).unwrap();
            if c != Color::BLACK {
                // 灰化：每個色版乘上 grey / 255，不會超過 grey
                assert!(c.r <= grey.r && c.g <= grey.g && c.b <= grey.b, "停用按鈕的顏色 {c:?} 沒有灰化");
                has_grey = true;
            }
        }
    }
    assert!(has_grey);
}

/// 矩形內有沒有非黑色的像素。
fn region_painted(c: &Canvas, x: i32, y: i32, w: i32, h: i32) -> bool {
    (x..x + w).any(|px| (y..y + h).any(|py| c.get(px, py).is_some_and(|v| v != Color::BLACK)))
}

#[test]
fn goto_menu_switches_at_end_of_tick_and_drops_input() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    let probe = MainMenu::new(&h.env());
    let (cx, cy) = center_of(&probe.base, probe.conf);
    h.click(cx, cy);
    // 按鈕先呼叫 handle_action，再記下要前往的選單
    assert_eq!(h.game.actions, [(MAIN, ActionDesc { id: probe.conf, ctx: ActionCtx::None })]);
    assert_eq!(h.current(), Some(MAIN));
    assert_eq!(h.mgr.nav().next_menu_id(), CONF);
    assert!(h.mgr.nav().is_dropping_events());

    // 切換前的輸入都丟棄：L 是清單按鈕的快速鍵、Act 按鈕的點擊
    h.key(KeyCode::L);
    let (ax, ay) = center_of(&probe.base, probe.act);
    h.click(ax, ay);
    assert_eq!(h.mgr.nav().next_menu_id(), CONF);
    assert_eq!(h.game.actions.len(), 1);

    // 這一幀先跑舊選單的 handle_tick，最後才切換
    h.game.ticks.clear();
    h.tick(16);
    assert_eq!(h.game.ticks, [MAIN]);
    assert_eq!(h.current(), Some(CONF));
    assert_eq!(h.game.log, ["leave main"]);
    assert!(!h.mgr.nav().is_dropping_events());
    assert!(h.mgr.cached_menu(MAIN).is_some(), "主選單可快取");

    // 新選單接收輸入；Esc 回上層，不快取的選單離開後刪除
    h.tick(16);
    assert_eq!(h.game.ticks, [MAIN, CONF]);
    h.key(KeyCode::Escape);
    h.tick(16);
    assert_eq!(h.current(), Some(MAIN));
    assert!(h.mgr.cached_menu(CONF).is_none());
    assert_eq!(h.game.log, ["leave main", "leave conf"]);
}

#[test]
fn hotkeys_only_for_visible_enabled_options() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    let probe = MainMenu::new(&h.env());
    h.key(KeyCode::A);
    assert_eq!(h.game.actions, [(MAIN, ActionDesc { id: probe.act, ctx: ActionCtx::None })]);
    assert_eq!(h.mgr.nav().next_menu_id(), -1, "to = -1 不切換");

    // 停用與隱藏的按鈕：快速鍵不作用，交給預設按鍵處理（不是 Esc，所以什麼都不做）
    h.key(KeyCode::Z);
    h.key(KeyCode::H);
    assert_eq!(h.game.actions.len(), 1);
    assert_eq!(h.mgr.nav().next_menu_id(), -1);

    // 暫停時不處理快速鍵
    h.mgr.current_menu_mut().unwrap().base_mut().paused = true;
    h.key(KeyCode::A);
    assert_eq!(h.game.actions.len(), 1);
    h.mgr.current_menu_mut().unwrap().base_mut().paused = false;

    // 中文標籤的快速鍵
    h.key(KeyCode::M);
    assert_eq!(h.mgr.nav().next_menu_id(), CONF);
}

#[test]
fn default_keys_escape_and_audio() {
    let mut h = Harness::start(TestFactory::default(), CONF);
    h.key(KeyCode::F9);
    h.key(KeyCode::F10);
    h.key(KeyCode::Plus);
    h.key(KeyCode::Minus);
    h.sys.inner.key_mods = key_mod::LSHIFT;
    h.key(KeyCode::Plus);
    h.key(KeyCode::Minus);
    h.sys.inner.key_mods = 0;
    assert_eq!(h.game.audio, ["toggle_music", "toggle_sound", "sound+", "sound-", "music+", "music-"]);
    h.key(KeyCode::Escape);
    assert_eq!(h.mgr.nav().next_menu_id(), MAIN);
}

#[test]
fn text_field_capture_and_cjk_input() {
    let mut h = Harness::start(TestFactory::default(), CONF);
    let probe = ConfMenu::new(&h.env());
    let (x1, y1) = center_of(&probe.base, probe.tf1);
    let (x2, y2) = center_of(&probe.base, probe.tf2);

    // 空白且不在編輯：顯示空白標籤
    h.mgr.res.text_field_empty_label = "空".to_string();
    h.tick(1);
    let tf = h.base().text_field(probe.tf1).unwrap();
    let lbl_y = tf.y() + 10 - h.mgr.res.menu_text_height(FontSize::Size2, true) / 2 + 1;
    let painted = (0..24)
        .flat_map(|dx| (0..24).map(move |dy| (dx, dy)))
        .any(|(dx, dy)| h.canvas.get(100 + dx, lbl_y + dy) != Some(Color::BLACK));
    assert!(painted, "空白標籤沒有畫出來");

    h.click(x1, y1);
    let tf = h.base().text_field(probe.tf1).unwrap();
    assert!(tf.is_in_edition() && tf.is_highlighted());
    assert!(h.sys.inner.receiving_text);
    assert_eq!(h.base().captured_input(), Some(probe.tf1));

    // 中文與英文字元；上限 10 位元組，中文一字 3 位元組，最後一個「文」放不下
    for c in ['中', '文', 'A', 'B', 'C', '文'] {
        h.text(c);
    }
    let tf = h.base().text_field(probe.tf1).unwrap();
    assert_eq!((tf.text(), tf.caret_position()), ("中文ABC", 5));

    // 不能印的字元不插入
    h.text('\u{1}');
    assert_eq!(h.base().text_field(probe.tf1).unwrap().text(), "中文ABC");

    // 游標移動與刪除：游標在 5，左移兩次到 3，Backspace 刪掉第 2 個字（A）
    h.key(KeyCode::Left);
    h.key(KeyCode::Left);
    h.key(KeyCode::Backspace);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().text(), "中文BC");
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 2);
    h.key(KeyCode::Delete);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().text(), "中文C");
    h.text('字');
    assert_eq!(h.base().text_field(probe.tf1).unwrap().text(), "中文字C");
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 3);
    h.key(KeyCode::Home);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 0);
    h.key(KeyCode::Left);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 0);
    h.key(KeyCode::End);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 4);
    h.key(KeyCode::Right);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 4);

    // 欄位用掉的鍵不再當快速鍵或預設按鍵；Return 沒用掉，什麼都不做
    h.key(KeyCode::Return);
    assert_eq!(h.mgr.nav().next_menu_id(), -1);

    // 游標畫在下方
    h.tick(1);

    // 點文字中間：游標放在被點的字
    let w1 = h.mgr.res.menu_text_width(FontSize::Size2, "中", true);
    h.click(100 + w1 + 2, y1);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 1);
    // 點文字之後：游標放結尾
    h.click(290, y1);
    assert_eq!(h.base().text_field(probe.tf1).unwrap().caret_position(), 4);

    // 換到另一個欄位：原欄位失去焦點
    h.click(x2, y2);
    let tf1 = h.base().text_field(probe.tf1).unwrap();
    assert!(!tf1.is_in_edition() && !tf1.is_highlighted());
    assert_eq!(tf1.caret_position(), 0);
    assert_eq!(h.base().captured_input(), Some(probe.tf2));
    assert!(h.sys.inner.receiving_text);

    // 在欄位中按 Esc：欄位不處理，回上層選單；離開時關閉文字輸入
    h.key(KeyCode::Escape);
    h.tick(1);
    assert_eq!(h.current(), Some(MAIN));
    assert!(!h.sys.inner.receiving_text);
}

#[test]
fn list_box_hover_and_selection() {
    let mut h = Harness::new(TestFactory::default());
    h.game.list = vec!["甲".into(), String::new(), "丙".into()];
    h.mgr.goto_menu(LIST);
    h.tick(1);
    assert_eq!(h.current(), Some(LIST));
    assert_eq!(h.sys.inner.cursor, CursorKind::Pointer, "戰場游標");
    let probe = ListMenu::new(&h.env());
    let y0 = map_y(100);

    let lb = h.base().list_box(probe.list).unwrap();
    assert_eq!(lb.labels(), ["甲", "", "丙"]);
    // 第 0 行
    h.motion(150, y0 + 3);
    assert_eq!(h.base().list_box(probe.list).unwrap().focused_line(), 0);
    // 第 1 行沒有元素
    h.motion(150, y0 + 14 + 3);
    assert_eq!(h.base().list_box(probe.list).unwrap().focused_line(), -1);
    // 第 2 行
    h.motion(150, y0 + 28);
    assert_eq!(h.base().list_box(probe.list).unwrap().focused_line(), 2);
    // 超出模型
    h.motion(150, y0 + 14 * 5);
    assert_eq!(h.base().list_box(probe.list).unwrap().focused_line(), -1);

    // 點第 2 行：選單收到行號
    h.click(150, y0 + 30);
    assert_eq!(h.game.actions, [(LIST, ActionDesc { id: probe.list, ctx: ActionCtx::ListLine(2) })]);
    // 點空行：沒有動作
    h.click(150, y0 + 16);
    assert_eq!(h.game.actions.len(), 1);
    // 離開清單：焦點行清除
    h.click(150, y0 + 30);
    h.motion(20, 20);
    assert_eq!(h.base().list_box(probe.list).unwrap().focused_line(), -1);
    assert_eq!(h.game.actions.len(), 2);

    // 隊伍清單：標題、底線與行號
    let team = h.base().team_list_box(probe.team).unwrap();
    assert_eq!(team.title().text(), "低溫艙");
    let yo = team.y_origin();
    let th = h.mgr.res.menu_text_height(FontSize::Size1, true);
    assert_eq!(yo, y0 + th + 2);
    // 內容起點上方 13 像素內也算第 0 行（有號整數除法向零截斷，照 C++）
    h.motion(400, yo - 5);
    assert_eq!(h.base().list_box(probe.team).unwrap().focused_line(), 0);
    h.motion(400, yo + 14);
    assert_eq!(h.base().list_box(probe.team).unwrap().focused_line(), -1);
    h.click(400, yo + 28);
    assert_eq!(h.game.actions.last(), Some(&(LIST, ActionDesc { id: probe.team, ctx: ActionCtx::ListLine(2) })));

    let tlb = h.mgr.current_menu_mut().unwrap().base_mut().team_list_box_mut(probe.team).unwrap();
    tlb.set_squad_line(0, 2);
    tlb.set_squad_line(1, -1);
    tlb.set_squad_line(2, 3);
    tlb.set_squad_line(4, 0);
    assert_eq!(tlb.squad_lines(), [2, 1, 2, 3]);

    // 底線是亮綠色
    h.tick(1);
    let team = h.base().team_list_box(probe.team).unwrap();
    let tw = h.mgr.res.menu_text_width(FontSize::Size1, "低溫艙", true);
    let xu = (350 + 350 + 200) / 2 - tw / 2;
    let _ = team;
    assert_eq!(h.canvas.get(xu, y0 + th), Some(h.mgr.res.color_light_green));
    assert_eq!(h.canvas.get(xu + tw - 1, y0 + th + 1), Some(h.mgr.res.color_light_green));
}

#[test]
fn toggle_group_selects_one() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    let probe = MainMenu::new(&h.env());
    let [one, two, three] = probe.toggles;
    let (x, y) = center_of(&probe.base, two);
    h.click(x, y);
    let b = h.base();
    assert!(!b.toggle(one).unwrap().is_selected());
    assert!(!b.toggle(one).unwrap().label().is_highlighted());
    assert!(b.toggle(two).unwrap().is_selected());
    assert!(!b.toggle(three).unwrap().is_selected());
    assert_eq!(h.game.actions, [(MAIN, ActionDesc { id: two, ctx: ActionCtx::None })]);

    // 選取中的切換鈕失去焦點仍保持亮
    h.motion(5, 5);
    assert!(h.base().toggle(two).unwrap().label().is_highlighted());
    // 未選取的切換鈕取得焦點變亮，離開後變暗
    let (x3, y3) = center_of(&probe.base, three);
    h.motion(x3, y3);
    assert!(h.base().toggle(three).unwrap().label().is_highlighted());
    h.motion(5, 5);
    assert!(!h.base().toggle(three).unwrap().label().is_highlighted());

    h.mgr.current_menu_mut().unwrap().base_mut().select_toggle_action(three);
    assert!(h.base().toggle(three).unwrap().is_selected());
    assert!(!h.base().toggle(two).unwrap().is_selected());
}

#[test]
fn before_show_failure_shows_error_and_logs_out() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    h.game.fail_show = true;
    h.key(KeyCode::M);
    h.tick(16);
    assert_eq!(h.current(), None);
    assert_eq!(*h.sys.errors.borrow(), ["show failed"]);
    assert_eq!(h.mgr.nav().next_menu_id(), MENU_ID_LOGOUT);
    // 下一幀顯示登出選單，750 毫秒後提出結束要求
    h.tick(16);
    assert_eq!(h.current(), Some(MENU_ID_LOGOUT));
    let title = h.base().statics()[0].clone();
    assert_eq!(title.text(), "登出中");
    assert_eq!(title.y(), map_y(180));
    h.tick(700);
    assert!(!h.mgr.is_quit_requested());
    h.tick(60);
    assert!(h.mgr.is_quit_requested());
    assert!(h.mgr.nav_mut().take_quit_request());
    assert!(!h.mgr.is_quit_requested());
}

#[test]
fn tick_failure_and_quit_event_go_to_logout() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    h.game.fail_tick = true;
    h.tick(16);
    // 同一幀就切到登出選單
    assert_eq!(h.current(), Some(MENU_ID_LOGOUT));
    assert_eq!(*h.sys.errors.borrow(), ["tick failed"]);

    let mut h = Harness::start(TestFactory::default(), CONF);
    h.event(Event::Quit);
    assert_eq!(h.mgr.nav().next_menu_id(), MENU_ID_LOGOUT);
    h.tick(16);
    assert_eq!(h.current(), Some(MENU_ID_LOGOUT));
}

/// 合成 FLI 最後一格的左上像素（索引 7）在 FLI 調色盤中的顏色。
fn tiny_fli_color(index: u32) -> Color {
    use crate::menus::fli_player::fli_color_component;
    Color::rgba(fli_color_component((index % 64) as u8), fli_color_component(63), fli_color_component(1), 255)
}

#[test]
fn transition_fli_plays_and_saves_background() {
    let mut f = TestFactory::default();
    f.show.insert(MAIN, "mtest.dat".into());
    f.leave.insert(MAIN, "mtest.dat".into());
    f.show.insert(LIST, "mtest.dat".into());
    let mut h = Harness::new(f);
    h.game.list = vec!["甲".into()];
    h.mgr.goto_menu(MAIN);

    // 沒有目前選單、主選單有開場動畫：先播轉場
    h.tick(1);
    assert_eq!(h.current(), Some(MENU_ID_FLI_TRANSITION));
    assert!(!h.sys.inner.cursor_visible);
    // 轉場時輸入照收，但 FLI 不可跳過
    h.click(10, 10);
    // 計時器在載入時設到最大值，第一格立刻畫；之後要超過 20 毫秒才換格
    h.tick(21); // 第 0 格
    h.tick(20);
    assert_eq!(h.game.audio, ["stop_song"]);
    h.tick(1); // 第 1 格：換選單音效
    assert_eq!(h.game.audio, ["stop_song", "play 21 1"]);
    assert_eq!(MENU_CHANGE, 21);
    // 轉場時畫面是 FLI 的最後一格，2 倍，畫在左上角（HD 也不縮放）
    assert_eq!(h.canvas.get(3, 3), Some(tiny_fli_color(4)));
    assert_eq!(h.canvas.get(3, 4), Some(Color::BLACK));
    h.tick(21); // 播完，沒有下一段：前往主選單
    assert_eq!(h.current(), Some(MAIN));
    assert!(h.sys.inner.cursor_visible);
    assert!(h.mgr.cached_menu(MENU_ID_FLI_TRANSITION).is_some());

    // 背景是轉場最後一格（640 × 400），拉伸到畫布高度
    h.tick(16);
    let bg = h.mgr.res.background().canvas().unwrap();
    assert_eq!((bg.width(), bg.height()), (640, 400));
    assert_eq!(bg.get(0, 0), Some(tiny_fli_color(7)));
    assert_eq!(h.canvas.get(0, 0), Some(tiny_fli_color(7)));
    // 畫布第 4 列取樣背景第 floor(4.5 × 400 / H) 列：HD（H = 480）是第 3 列（FLI 內），Classic 是第 4 列（透明）
    let want = if crate::common::screen_height() == 400 { Color::BLACK } else { tiny_fli_color(4) };
    assert_eq!(h.canvas.get(3, 4), Some(want));

    // 主選單到清單：離場加開場兩段
    h.key(KeyCode::L);
    h.tick(16);
    assert_eq!(h.current(), Some(MENU_ID_FLI_TRANSITION));
    let fli = h.mgr.current_menu_mut().unwrap().fli_menu_mut().unwrap();
    assert_eq!(fli.fli_list().len(), 2);
    assert_eq!(fli.next_menu(), LIST);
    assert_eq!(fli.fli_list()[0].evt_list[0].sound, MENU_CHANGE);
    assert_eq!(fli.fli_list()[1].evt_list[0].frame, -1);
    for _ in 0..8 {
        h.tick(21);
        if h.current() == Some(LIST) {
            break;
        }
    }
    assert_eq!(h.current(), Some(LIST));
    assert_eq!(h.game.audio.iter().filter(|s| *s == "play 21 1").count(), 2);
}

#[test]
fn fli_menu_events_subtitle_and_wait_key() {
    let mut h = Harness::start(TestFactory::default(), FLI_CUSTOM);
    assert_eq!(h.current(), Some(FLI_CUSTOM));
    assert!(h.mgr.cached_menu(FLI_CUSTOM).is_none(), "只有轉場 FLI 快取");
    h.tick(11); // 第 0 格：intro 音效、字幕
    assert_eq!(h.game.audio, ["stop_song", "intro 7 2"]);
    let fli = h.mgr.current_menu_mut().unwrap().fli_menu_mut().unwrap();
    assert_eq!(fli.current_subtitle(), "登出中");
    h.tick(11); // 第 1 格：曲目、清字幕；結尾之後的事件不處理
    assert_eq!(h.game.audio, ["stop_song", "intro 7 2", format!("song {MUSIC_SONG_INTRO}").as_str()]);
    assert_eq!(h.mgr.current_menu_mut().unwrap().fli_menu_mut().unwrap().current_subtitle(), "");
    h.tick(11); // 播完，等玩家按鍵
    h.tick(11);
    assert_eq!(h.current(), Some(FLI_CUSTOM));
    assert_eq!(h.mgr.nav().next_menu_id(), -1);
    // 任何鍵都由 FLI 處理（handle_unmapped_key 回傳真），Esc 也不回上層
    h.key(KeyCode::Escape);
    assert_eq!(h.game.audio.last().map(String::as_str), Some("stop_song"));
    assert!(h.game.audio.contains(&"stop".to_string()));
    assert_eq!(h.mgr.nav().next_menu_id(), MAIN);
    h.tick(11);
    assert_eq!(h.current(), Some(MAIN));

    // 播放中可跳過
    let mut h = Harness::start(TestFactory::default(), FLI_CUSTOM);
    h.tick(11);
    h.click(5, 5);
    assert_eq!(h.mgr.nav().next_menu_id(), MAIN);
}

#[test]
fn missing_transition_fli_logs_out() {
    let mut f = TestFactory::default();
    f.show.insert(CONF, "nothere.dat".into());
    let mut h = Harness::start(f, MAIN);
    h.key(KeyCode::M);
    h.tick(16);
    // 轉場 FLI 載入失敗：顯示錯誤（訊息為空）、移出快取、前往登出
    assert_eq!(h.current(), None);
    assert_eq!(h.sys.errors.borrow().len(), 1);
    assert!(h.mgr.cached_menu(MENU_ID_FLI_TRANSITION).is_none());
    assert_eq!(h.mgr.nav().next_menu_id(), MENU_ID_LOGOUT);
}

#[test]
fn mouse_down_timing() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    h.event(Event::MouseDown { x: 5, y: 5, button: mouse_button::LEFT, key_mods: 0 });
    h.mgr.res.updt_since_mouse_down(50);
    assert!(!h.mgr.res.simple_mouse_down(&h.app));
    h.mgr.res.updt_since_mouse_down(40);
    assert!(h.mgr.res.simple_mouse_down(&h.app), "time_for_click 預設 80");
    assert!(h.mgr.res.is_mouse_dragged(&h.app), "還沒放開");
    h.event(Event::MouseUp { x: 5, y: 5, button: mouse_button::LEFT, key_mods: 0 });
    h.mgr.res.updt_since_mouse_down(100);
    assert_eq!(h.mgr.res.since_mouse_down(), 90, "放開後不再累加");
    assert!(!h.mgr.res.is_mouse_dragged(&h.app));
    h.mgr.res.reset_since_mouse_down();
    assert_eq!(h.mgr.res.since_mouse_down(), 0);
}

/// 測試 BaseApp 的 game 層。
struct HooksGame {
    inner: TestGame,
    destroyed: std::rc::Rc<RefCell<bool>>,
}

impl MenuAudio for HooksGame {
    fn play_sample(&mut self, s: usize, c: i32) {
        self.inner.play_sample(s, c)
    }
    fn play_intro_sample(&mut self, s: usize, c: i32) {
        self.inner.play_intro_sample(s, c)
    }
    fn stop_samples(&mut self) {}
    fn toggle_sound(&mut self) {}
    fn increase_sound_volume(&mut self) {}
    fn decrease_sound_volume(&mut self) {}
    fn sound_volume(&self) -> i32 {
        33
    }
    fn play_song(&mut self, _song: MusicSongId) {}
    fn stop_song(&mut self) {}
    fn toggle_music(&mut self) {}
    fn increase_music_volume(&mut self) {}
    fn decrease_music_volume(&mut self) {}
}

impl crate::base_app::AppHooks for HooksGame {
    fn start_menu_id(&mut self, app: &mut AppContext) -> i32 {
        app.update_intro_flag();
        MENU_ID_LOGOUT
    }
    fn do_destroy(&mut self) {
        *self.destroyed.borrow_mut() = true;
    }
}

struct LogoutOnly;

impl MenuFactory<HooksGame> for LogoutOnly {
    fn create_custom_menu(
        &mut self,
        _ctx: &mut MenuCtx<'_, HooksGame>,
        _menu_id: i32,
    ) -> Option<Box<dyn Menu<HooksGame>>> {
        None
    }
}

#[test]
fn base_app_runs_logout_and_quits() {
    use crate::app::Application;
    use crate::base_app::BaseApp;
    init_profile();
    let destroyed = std::rc::Rc::new(RefCell::new(false));
    let mut app =
        BaseApp::new(Box::new(LogoutOnly), HooksGame { inner: TestGame::default(), destroyed: destroyed.clone() });
    let ctx = test_context();
    // test_data 預設開：暫存資料夾沒有原版檔，檢查失敗（照 C++ 的錯誤訊息），旗標不關
    let conf_dir = unique_dir("baseconf");
    let err = app
        .read_configuration_with_paths(ctx.paths.clone(), &conf_dir.display().to_string(), Lang::ChineseTc)
        .unwrap_err();
    assert_eq!(err.0, "Original files are not correct. Check logs for details");
    assert!(app.context.is_test_files());
    // 不讀原版資料：直接放合成資源，略過 init 的 menus.initialize
    app.menus.res = synthetic_resources();
    let mut sys = TestSys { inner: HeadlessSystem::new(), errors: RefCell::new(Vec::new()) };
    // 主迴圈開始前不處理事件
    assert!(!app.is_running());
    app.on_event(&mut sys, Event::Quit);
    assert_eq!(app.menus.nav().next_menu_id(), -1);
    // init 的最後一步：game 層決定第一個選單（這裡也更新 intro 旗標）
    app.start();
    assert!(app.is_running());
    // AppContext::update_intro_flag 只改 user.conf（照 C++）
    let conf_text = || std::fs::read_to_string(conf_dir.join("user.conf")).unwrap().replace(' ', "");
    assert!(conf_text().contains("play_intro=false"), "{}", conf_text());
    assert_eq!(app.menus.nav().next_menu_id(), MENU_ID_LOGOUT);
    app.on_mouse_down_timer(&mut sys, 16);
    app.on_event(&mut sys, Event::MouseDown { x: 1, y: 1, button: 1, key_mods: 0 });
    app.on_mouse_down_timer(&mut sys, 16);
    assert_eq!(app.menus.res.since_mouse_down(), 16);
    app.on_frame(&mut sys, 16);
    assert_eq!(app.menus.current_menu_id(), Some(MENU_ID_LOGOUT));
    assert!(region_painted(app.canvas(), 0, map_y(180), 640, 40), "登出中");
    app.on_frame(&mut sys, 800);
    // 登出選單提出結束要求後，音量存回設定，主迴圈停止
    assert!(conf_text().contains("sound_volume=33"), "{}", conf_text());
    assert!(!app.is_running());
    drop(app);
    assert!(*destroyed.borrow(), "Drop 執行 destroy");
}

/// `Event::App` 轉給目前選單的 `handle_app_command`；切換選單期間與其他輸入一樣丟棄。
#[test]
fn app_command_reaches_current_menu_and_is_dropped_while_switching() {
    let mut h = Harness::start(TestFactory::default(), MAIN);
    h.event(Event::App { cmd: 3 });
    assert_eq!(h.game.log, ["app 3"]);
    let probe = MainMenu::new(&h.env());
    let (cx, cy) = center_of(&probe.base, probe.conf);
    h.click(cx, cy);
    assert!(h.mgr.nav().is_dropping_events());
    h.event(Event::App { cmd: 4 });
    assert_eq!(h.game.log, ["app 3"]);
}
