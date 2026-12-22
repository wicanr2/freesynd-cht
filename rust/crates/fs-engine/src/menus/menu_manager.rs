// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/menus/menumanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/menus/menumanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 選單的建立、快取、切換與事件分派。
//!
//! C++ `MenuManager` 拆成兩部分：
//!
//! - [`MenuResources`]：所有選單共用的資源（選單 sprite、字型、logo、調色盤與常用色、背景快照、
//!   滑鼠按下計時、最後的錯誤訊息）。選單的處理函式以 [`MenuCtx::res`] 取得。
//! - [`MenuManager`]：選單快取、目前的選單與切換流程。選單不持有它的參照；切換以
//!   [`Navigation`] 記錄，在 [`MenuManager::handle_tick`] 結尾才真正切換（ADR 0005 第 7 點）。
//!
//! C++ 的 `fs_utl::Error` 全域錯誤訊息改成 [`MenuResources::last_error`]：`handle_before_show` 或
//! `handle_tick` 回傳假之前，選單把訊息寫進去，管理器再交給 `System::show_error`。

use std::collections::BTreeMap;

use fs_utils::log::LastError;

use crate::app_context::AppContext;
use crate::common::{
    Color, InitializationFailed, LEGACY_SCREEN_HEIGHT, PALETTE_MAX_COLOR, Palette, Point2D, SCREEN_WIDTH, menu_color,
    screen_height,
};
use crate::gfx::canvas::Canvas;
use crate::gfx::font_manager::{FontManager, FontSize};
use crate::gfx::logo_manager::LogoManager;
use crate::gfx::palette::palette_from_6bit;
use crate::gfx::sprite_manager::SpriteManager;
use crate::gfx::texture::Texture;
use crate::menus::audio::{MUSIC_SONG_NO_SONG, MenuAudio, SampleType};
use crate::menus::fli_menu::{FliMenu, TRANSITION_LEAVE_EVENT, TRANSITION_SHOW_EVENT};
use crate::menus::logout_menu::LogoutMenu;
use crate::menus::menu::{self, CursorType, MENU_ID_FLI_TRANSITION, MENU_ID_LOGOUT, Menu, MenuCtx};
use crate::menus::navigation::Navigation;
use crate::menus::widget::UiEnv;
use crate::system::{CursorKind, Event, System};

/// 所有選單共用的資源，對應 C++ `MenuManager` 中與選單切換無關的成員。
pub struct MenuResources {
    /// 選單 sprite（`mspr-0`），對應 `menuSprites()`。
    pub menu_sprites: SpriteManager,
    /// 字型，對應 `fonts()`。
    pub fonts: FontManager,
    /// 公司 logo。
    pub logos: LogoManager,
    /// 選單調色盤（`mselect.pal`）。
    menu_palette: Palette,
    /// 常用的選單色，對應 `kMenuColorDarkGreen` 等。
    pub color_dark_green: Color,
    pub color_light_green: Color,
    pub color_white: Color,
    pub color_grey: Color,
    pub color_white_blue: Color,
    pub color_black: Color,
    pub color_yellow: Color,
    /// 選單背景：轉場動畫的最後一格。所有設定檔下都是 640 × 400，繪製時拉伸到畫布高度（HD 分支）。
    background: Texture,
    /// 上一次按下滑鼠後經過的毫秒數（還沒放開時累加）。
    since_mouse_down: u32,
    /// 放開滑鼠後不再累加 `since_mouse_down`。
    mouseup_was: bool,
    /// 選單最後的錯誤訊息，取代 C++ 的 `fs_utl::Error`。
    pub last_error: LastError,
    /// 文字欄位空白時顯示的文字，取代 C++ 的靜態成員 `TextField::emptyLbl_`。
    pub text_field_empty_label: String,
}

impl Default for MenuResources {
    fn default() -> Self {
        MenuResources::new()
    }
}

impl std::fmt::Debug for MenuResources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuResources")
            .field("menu_sprites", &self.menu_sprites)
            .field("since_mouse_down", &self.since_mouse_down)
            .field("mouseup_was", &self.mouseup_was)
            .field("last_error", &self.last_error)
            .finish()
    }
}

impl MenuResources {
    /// 尚未載入的資源。
    pub fn new() -> MenuResources {
        MenuResources {
            menu_sprites: SpriteManager::new(true, SpriteManager::MENU_SPRITES_TEXTURE_WIDTH),
            fonts: FontManager::new(),
            logos: LogoManager::new(),
            menu_palette: [Color::BLACK; PALETTE_MAX_COLOR],
            color_dark_green: Color::BLACK,
            color_light_green: Color::BLACK,
            color_white: Color::BLACK,
            color_grey: Color::BLACK,
            color_white_blue: Color::BLACK,
            color_black: Color::BLACK,
            color_yellow: Color::BLACK,
            background: Texture::new(),
            since_mouse_down: 0,
            mouseup_was: false,
            last_error: LastError::new(),
            text_field_empty_label: String::new(),
        }
    }

    /// 讀原版資料建立所有資源，對應 `MenuManager::initialize`。中日文介面另外載入該語言的 CJK 字型包
    /// （[`Lang::cjk_font_files`](crate::common::Lang::cjk_font_files)，繁中為 `fonts/chinese-16.fnt`、
    /// `fonts/chinese-12.fnt`），載入失敗只記錄，非 ASCII 字顯示成 `?`。
    pub fn initialize(&mut self, app: &AppContext, load_intro_font: bool) -> Result<(), InitializationFailed> {
        log::info!(target: "MenuManager", "initializing menus...");
        let paths = &app.paths;

        // 選單調色盤
        log::debug!(target: "MenuManager", "Loading menu palette");
        let data = paths
            .load_original_file("mselect.pal")
            .map_err(|_| InitializationFailed("Could not read mselect.pal".to_string()))?;
        self.set_menu_palette(palette_from_6bit(&data));

        // 選單 sprite
        log::debug!(target: "MenuManager", "Loading menu sprites ...");
        self.menu_sprites.load_sprites(paths, "mspr-0.tab", "mspr-0.dat", &self.menu_palette)?;

        // logo
        self.logos.load_logos(paths, &self.menu_palette)?;

        // 字型
        log::debug!(target: "MenuManager", "Loading fonts ...");
        self.fonts.load_fonts(paths, &self.menu_sprites, &self.menu_palette, load_intro_font)?;

        let lang = app.curr_language();
        if lang.is_cjk() {
            let (f16, f12) = lang.cjk_font_files();
            let p16 = paths.get_freesynd_data_full_path(f16);
            let p12 = paths.get_freesynd_data_full_path(f12);
            if !self.fonts.load_cjk_font(&p16, &p12, &self.menu_palette) {
                log::debug!(target: "MenuManager", "CJK font pack not loaded; CJK text will render as '?'");
            }
        }

        self.create_background();
        Ok(())
    }

    /// 以已建好的 sprite 與字型組成資源（測試以合成資料使用；`initialize` 讀檔後也走同樣的設定）。
    pub fn from_parts(
        menu_palette: Palette,
        menu_sprites: SpriteManager,
        fonts: FontManager,
        logos: LogoManager,
    ) -> MenuResources {
        let mut res = MenuResources::new();
        res.set_menu_palette(menu_palette);
        res.menu_sprites = menu_sprites;
        res.fonts = fonts;
        res.logos = logos;
        res.create_background();
        res
    }

    /// 設定選單調色盤並取出常用色，對應 `loadMenuPalette` 的後半段。
    fn set_menu_palette(&mut self, palette: Palette) {
        self.menu_palette = palette;
        let c = |i: u8| palette[i as usize];
        self.color_dark_green = c(menu_color::DARK_GREEN);
        self.color_light_green = c(menu_color::LIGHT_GREEN);
        self.color_white = c(menu_color::WHITE);
        self.color_grey = c(menu_color::GREY);
        self.color_white_blue = c(menu_color::WHITE_BLUE);
        self.color_black = c(0);
        self.color_yellow = c(menu_color::YELLOW);
    }

    /// 背景固定 640 × 400：背景圖的框線是以舊版 400 行版面畫的（HD 分支的註解）。
    fn create_background(&mut self) {
        self.background = Texture::new();
        self.background.create_render_target_texture(SCREEN_WIDTH, LEGACY_SCREEN_HEIGHT);
    }

    /// 選單調色盤，對應 `getMenuPalette`。
    pub fn menu_palette(&self) -> &Palette {
        &self.menu_palette
    }

    /// 選單調色盤的某個顏色，對應 `getColorFromMenuPalette`。索引超出範圍時為 `None`（C++ 不改輸出參數）。
    pub fn get_color_from_menu_palette(&self, color_index: usize) -> Option<Color> {
        self.menu_palette.get(color_index).copied()
    }

    /// 選單 sprite。
    pub fn menu_sprites(&self) -> &SpriteManager {
        &self.menu_sprites
    }

    /// 畫選單 sprite，對應 `menuSprites().drawSprite(...)`。
    pub fn draw_sprite(&self, canvas: &mut Canvas, sprite_num: i32, x: i32, y: i32, flipped: bool, x2: bool) -> bool {
        self.menu_sprites.draw_sprite(canvas, sprite_num, x, y, flipped, x2)
    }

    /// 以選單字型畫文字，對應 `getMenuFont(size)->drawText(x, y, text, highlighted, x2)`。
    pub fn draw_menu_text(
        &self,
        canvas: &mut Canvas,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        highlighted: bool,
        x2: bool,
    ) {
        self.fonts.draw_menu_text(canvas, &self.menu_sprites, size, x, y, text, highlighted, x2);
    }

    /// 以選單字型畫上色的文字，對應 `getMenuFont(size)->drawText(x, y, text, color, x2)`。
    pub fn draw_menu_text_tinted(
        &mut self,
        canvas: &mut Canvas,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        color: Color,
        x2: bool,
    ) {
        self.fonts.draw_menu_text_tinted(canvas, &mut self.menu_sprites, size, x, y, text, color, x2);
    }

    /// 選單字型的文字寬度，對應 `getMenuFont(size)->textWidth(text, x2)`。
    pub fn menu_text_width(&self, size: FontSize, text: &str, x2: bool) -> i32 {
        self.fonts.menu_text_width(&self.menu_sprites, size, text, x2)
    }

    /// 以選單字型畫文字，ASCII 字形照 `x2`、CJK 字形照 `cjk_x2` 放大（Rust 版新增，見 [`MenuText::set_cjk_double_size`](crate::menus::MenuText::set_cjk_double_size)）。
    pub fn draw_menu_text_scaled(
        &self,
        canvas: &mut Canvas,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        highlighted: bool,
        x2: bool,
        cjk_x2: bool,
    ) {
        self.fonts.draw_menu_text_scaled(canvas, &self.menu_sprites, size, x, y, text, highlighted, x2, cjk_x2);
    }

    /// 上色的 [`draw_menu_text_scaled`](Self::draw_menu_text_scaled)。
    pub fn draw_menu_text_tinted_scaled(
        &mut self,
        canvas: &mut Canvas,
        size: FontSize,
        x: i32,
        y: i32,
        text: &str,
        color: Color,
        x2: bool,
        cjk_x2: bool,
    ) {
        self.fonts.draw_menu_text_tinted_scaled(canvas, &mut self.menu_sprites, size, x, y, text, color, x2, cjk_x2);
    }

    /// 文字寬度，ASCII 字形照 `x2`、CJK 字形照 `cjk_x2` 計算（Rust 版新增）。
    pub fn menu_text_width_scaled(&self, size: FontSize, text: &str, x2: bool, cjk_x2: bool) -> i32 {
        self.fonts.menu_text_width_scaled(&self.menu_sprites, size, text, x2, cjk_x2)
    }

    /// 選單字型的高度，對應 `getMenuFont(size)->textHeight(x2)`。字型尚未載入時為 0。
    pub fn menu_text_height(&self, size: FontSize, x2: bool) -> i32 {
        self.fonts.menu_font(size).map_or(0, |f| f.text_height(x2))
    }

    /// 選單字型能不能畫這個字，對應 `getMenuFont(size)->isPrintable(cp)`。
    pub fn is_printable(&self, size: FontSize, code_point: u32) -> bool {
        self.fonts.menu_font(size).is_some_and(|f| f.is_printable(code_point))
    }

    /// 背景貼圖。
    pub fn background(&self) -> &Texture {
        &self.background
    }

    /// 背景的畫布，對應 `preSaveBackground` 到 `postSaveBackground` 之間的繪圖目標。
    pub fn background_canvas_mut(&mut self) -> &mut Canvas {
        if self.background.target_mut().is_none() {
            self.create_background();
        }
        self.background.target_mut().expect("背景畫布在 create_background 後必定存在")
    }

    /// 把背景整張拉伸畫到畫布，對應 `renderMenu` 中 `renderFullTextureStrech(kScreenWidth, kScreenHeight)`。
    pub fn render_background(&self, canvas: &mut Canvas) {
        self.background.render_full_texture_stretch(canvas, SCREEN_WIDTH, screen_height());
    }

    /// 把背景的一塊 1:1 複製到畫布同樣的位置，對應 `copyFromBackground`。
    /// HD 設定檔下背景沒有拉伸（照 C++）。
    pub fn copy_from_background(&self, canvas: &mut Canvas, pos: Point2D, width: i32, height: i32) {
        self.background.render(canvas, pos, pos, width, height);
    }

    /// 對應 `resetSinceMouseDown`。
    pub fn reset_since_mouse_down(&mut self) {
        self.since_mouse_down = 0;
    }

    /// 按住超過點擊時間，對應 `simpleMouseDown`。
    pub fn simple_mouse_down(&self, app: &AppContext) -> bool {
        app.time_for_click() < self.since_mouse_down
    }

    /// 是否在拖曳，對應 `isMouseDragged`。
    pub fn is_mouse_dragged(&self, app: &AppContext) -> bool {
        !(self.simple_mouse_down(app) && self.mouseup_was)
    }

    /// 還沒放開時累加按下的時間，對應 `updtSinceMouseDown`。
    pub fn updt_since_mouse_down(&mut self, elapsed: u32) {
        if !self.mouseup_was {
            self.since_mouse_down = self.since_mouse_down.wrapping_add(elapsed);
        }
    }

    /// 上一次按下滑鼠後經過的毫秒數。
    pub fn since_mouse_down(&self) -> u32 {
        self.since_mouse_down
    }
}

/// 建立選單，對應 C++ `MenuFactory`。登出選單與轉場動畫由框架建立，其他選單交給 [`create_custom_menu`](Self::create_custom_menu)。
pub trait MenuFactory<G> {
    /// 建立 `menu_id` 的選單，不認得時回傳 `None`。對應 `createCustomMenu`。
    fn create_custom_menu(&mut self, ctx: &mut MenuCtx<'_, G>, menu_id: i32) -> Option<Box<dyn Menu<G>>>;

    /// 選單顯示前播放的動畫檔名，空字串表示沒有。對應 `getShowAnimation`。
    fn get_show_animation(&self, _menu_id: i32) -> &str {
        ""
    }

    /// 選單離開後播放的動畫檔名，空字串表示沒有。對應 `getLeaveAnimation`。
    fn get_leave_animation(&self, _menu_id: i32) -> &str {
        ""
    }

    /// 對應 `hasShowAnimation`。
    fn has_show_animation(&self, menu_id: i32) -> bool {
        !self.get_show_animation(menu_id).is_empty()
    }

    /// 對應 `hasLeaveAnimation`。
    fn has_leave_animation(&self, menu_id: i32) -> bool {
        !self.get_leave_animation(menu_id).is_empty()
    }
}

/// 呼叫 [`MenuManager`] 時由 App 提供的狀態。
pub struct MenuHost<'a, G> {
    pub app: &'a mut AppContext,
    pub game: &'a mut G,
    pub sys: &'a mut dyn System,
    pub canvas: &'a mut Canvas,
}

/// 目前的選單在哪裡。不快取的選單由管理器直接持有。
enum Current<G> {
    None,
    Cached(i32),
    Owned(Box<dyn Menu<G>>),
}

/// 選單管理器，對應 C++ `MenuManager` 的選單切換部分。
pub struct MenuManager<G> {
    /// 共用資源。
    pub res: MenuResources,
    nav: Navigation,
    factory: Box<dyn MenuFactory<G>>,
    /// 快取中的選單。
    menus: BTreeMap<i32, Box<dyn Menu<G>>>,
    current: Current<G>,
}

impl<G> std::fmt::Debug for MenuManager<G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuManager")
            .field("nav", &self.nav)
            .field("cached", &self.menus.keys().collect::<Vec<_>>())
            .field("current", &self.current_menu_id())
            .finish()
    }
}

/// 以拆開的欄位組出情境，讓選單與管理器的其他欄位可以同時借用。
macro_rules! ctx {
    ($res:expr, $nav:expr, $host:expr) => {
        MenuCtx {
            res: $res,
            app: &mut *$host.app,
            game: &mut *$host.game,
            sys: &mut *$host.sys,
            canvas: &mut *$host.canvas,
            nav: $nav,
        }
    };
}

impl<G> MenuManager<G> {
    /// 對應 `MenuManager(pFactory)`。資源尚未載入，要再呼叫 [`initialize`](Self::initialize)
    /// 或直接設定 [`res`](Self::res)。
    pub fn new(factory: Box<dyn MenuFactory<G>>) -> MenuManager<G> {
        MenuManager {
            res: MenuResources::new(),
            nav: Navigation::new(),
            factory,
            menus: BTreeMap::new(),
            current: Current::None,
        }
    }

    /// 讀原版資料建立共用資源，對應 `initialize`。
    pub fn initialize(&mut self, app: &AppContext, load_intro_font: bool) -> Result<(), InitializationFailed> {
        self.res.initialize(app, load_intro_font)
    }

    /// 刪除所有選單，對應 `destroy`。
    pub fn destroy(&mut self) {
        log::debug!(target: "MenuManager", "Destruction...");
        self.current = Current::None;
        self.menus.clear();
    }

    /// 切換與結束要求的狀態。
    pub fn nav(&self) -> &Navigation {
        &self.nav
    }

    pub fn nav_mut(&mut self) -> &mut Navigation {
        &mut self.nav
    }

    /// 在下一次 `handle_tick` 結尾切換到 `menu_id`，之前的輸入事件都丟棄，對應 `gotoMenu`。
    pub fn goto_menu(&mut self, menu_id: i32) {
        self.nav.goto_menu(menu_id);
    }

    /// 有選單在顯示，對應 `showingMenu`。
    pub fn showing_menu(&self) -> bool {
        !matches!(self.current, Current::None)
    }

    /// 目前選單的 id。
    pub fn current_menu_id(&self) -> Option<i32> {
        self.current_menu().map(|m| m.base().id())
    }

    /// 目前的選單。
    pub fn current_menu(&self) -> Option<&dyn Menu<G>> {
        match &self.current {
            Current::None => None,
            Current::Cached(id) => self.menus.get(id).map(|b| b.as_ref()),
            Current::Owned(b) => Some(b.as_ref()),
        }
    }

    /// 目前的選單（可變）。
    pub fn current_menu_mut(&mut self) -> Option<&mut (dyn Menu<G> + 'static)> {
        match &mut self.current {
            Current::None => None,
            Current::Cached(id) => self.menus.get_mut(id).map(|b| b.as_mut()),
            Current::Owned(b) => Some(b.as_mut()),
        }
    }

    /// 快取中的選單。
    pub fn cached_menu(&self, menu_id: i32) -> Option<&dyn Menu<G>> {
        self.menus.get(&menu_id).map(|b| b.as_ref())
    }

    /// 結束要求是否已提出（登出選單計時到）。
    pub fn is_quit_requested(&self) -> bool {
        self.nav.is_quit_requested()
    }
}

impl<G: MenuAudio> MenuManager<G> {
    /// 以目前的選單與一個情境執行 `f`。沒有目前選單時回傳 `None`。
    fn with_current<R>(
        &mut self,
        host: &mut MenuHost<'_, G>,
        f: impl FnOnce(&mut dyn Menu<G>, &mut MenuCtx<'_, G>) -> R,
    ) -> Option<R> {
        let MenuManager { res, nav, menus, current, .. } = self;
        let menu: &mut dyn Menu<G> = match current {
            Current::None => return None,
            Current::Cached(id) => menus.get_mut(id)?.as_mut(),
            Current::Owned(b) => b.as_mut(),
        };
        let mut ctx = ctx!(res, nav, host);
        Some(f(menu, &mut ctx))
    }

    /// 每幀呼叫：先給目前的選單，再處理待切換的選單，對應 `handleTick`。
    pub fn handle_tick(&mut self, host: &mut MenuHost<'_, G>, elapsed: u32) {
        let ok = self.with_current(host, |m, ctx| m.handle_tick(ctx, elapsed));
        if ok == Some(false) {
            host.sys.show_error(self.res.last_error.get_error());
            self.goto_menu(MENU_ID_LOGOUT);
        }

        if self.nav.next_menu_id() != -1 {
            self.change_current_menu(host);
        }
    }

    /// 離開目前選單並顯示下一個，對應 `changeCurrentMenu`。
    fn change_current_menu(&mut self, host: &mut MenuHost<'_, G>) {
        self.leave_current_menu(host);
        self.show_next_menu(host);
    }

    /// 取得選單：先找快取，沒有就建立；可快取的選單放進快取。對應 `getMenu`。
    /// 回傳選單所在：`Cached` 表示在快取，`Owned` 表示新建且不快取；建立失敗時為 `None`。
    fn get_menu(&mut self, host: &mut MenuHost<'_, G>, menu_id: i32) -> Option<Current<G>> {
        if self.menus.contains_key(&menu_id) {
            return Some(Current::Cached(menu_id));
        }
        // 不在快取就建立；有些選單不常用，不放進快取
        let menu = self.create_menu(host, menu_id)?;
        if menu.base().is_cachable {
            self.menus.insert(menu_id, menu);
            Some(Current::Cached(menu_id))
        } else {
            Some(Current::Owned(menu))
        }
    }

    /// 對應 `MenuFactory::createMenu`。
    fn create_menu(&mut self, host: &mut MenuHost<'_, G>, menu_id: i32) -> Option<Box<dyn Menu<G>>> {
        if menu_id == MENU_ID_LOGOUT {
            Some(Box::new(LogoutMenu::new(&UiEnv::new(&self.res, host.app))))
        } else if menu_id == MENU_ID_FLI_TRANSITION {
            Some(Box::new(FliMenu::new(MENU_ID_FLI_TRANSITION, 0)))
        } else {
            let MenuManager { res, nav, factory, .. } = self;
            let mut ctx = ctx!(res, nav, host);
            factory.create_custom_menu(&mut ctx, menu_id)
        }
    }

    /// 取得轉場動畫選單，對應 `getFliTransitionMenu`。
    fn fli_transition_menu(&mut self, host: &mut MenuHost<'_, G>) -> Option<&mut FliMenu> {
        self.get_menu(host, MENU_ID_FLI_TRANSITION)?;
        self.menus.get_mut(&MENU_ID_FLI_TRANSITION)?.fli_menu_mut()
    }

    /// 設定轉場動畫：前往 `next` 之前播放 `anims`（檔名與事件表）。
    fn setup_transition(
        &mut self,
        host: &mut MenuHost<'_, G>,
        next: i32,
        anims: &[(String, &'static [crate::menus::fli_menu::FrameEvent])],
    ) {
        let Some(fli) = self.fli_transition_menu(host) else {
            log::error!(target: "MenuManager", "Transition FLI menu unavailable");
            return;
        };
        // 記下動畫後要前往的選單
        fli.set_next_menu(next);
        fli.clear_fli_desc_list();
        for (name, events) in anims {
            fli.add_fli_desc(name, 20, false, false, false, events, SampleType::Game, MUSIC_SONG_NO_SONG);
        }
        // 下一個選單改成轉場動畫
        self.nav.set_next_menu_id(MENU_ID_FLI_TRANSITION);
    }

    /// 關閉目前的選單，需要時插入轉場動畫，不快取的選單直接刪除。對應 `leaveCurrentMenu`。
    fn leave_current_menu(&mut self, host: &mut MenuHost<'_, G>) {
        let next = self.nav.next_menu_id();
        if let Some(current_id) = self.current_menu_id() {
            let current_is_not_transition_fli = current_id != MENU_ID_FLI_TRANSITION;
            // 播轉場前先隱藏游標
            host.sys.hide_cursor();
            // 讓舊選單在離開前清理
            self.with_current(host, |m, ctx| menu::leave(m, ctx));

            let has_leave = self.factory.has_leave_animation(current_id);
            let has_show = self.factory.has_show_animation(next);
            if current_is_not_transition_fli && (has_leave || has_show) {
                let mut anims = Vec::new();
                if has_leave {
                    anims.push((self.factory.get_leave_animation(current_id).to_string(), TRANSITION_LEAVE_EVENT));
                }
                if has_show {
                    anims.push((self.factory.get_show_animation(next).to_string(), TRANSITION_SHOW_EVENT));
                }
                self.setup_transition(host, next, &anims);
            }

            // 不在快取的選單要刪除
            if matches!(self.current, Current::Owned(_)) {
                self.current = Current::None;
            }
        } else if self.factory.has_show_animation(next) {
            // 沒有目前選單（例如以 -m 直接進某個選單），但下一個選單有開場動畫，它的最後一格要存成背景，
            // 所以也走轉場動畫。事件用 transition_leave_event，第 1 格播換選單音效。
            host.sys.hide_cursor();
            let anims = vec![(self.factory.get_show_animation(next).to_string(), TRANSITION_LEAVE_EVENT)];
            self.setup_transition(host, next, &anims);
        }
    }

    /// 顯示 `nav.next_menu_id()` 指定的選單，對應 `showNextMenu`。
    fn show_next_menu(&mut self, host: &mut MenuHost<'_, G>) {
        let next = self.nav.next_menu_id();
        // 取得下一個選單
        match self.get_menu(host, next) {
            Some(c) => self.current = c,
            None => {
                // C++ 把 current_ 設成空指標；下一個 id 保留，下一幀再試
                self.current = Current::None;
                return;
            }
        }

        self.nav.set_next_menu_id(-1);

        let shown = self.with_current(host, |m, ctx| m.handle_before_show(ctx)).unwrap_or(false);
        if !shown {
            // 初始化有問題：顯示錯誤，刪除選單，前往登出選單
            host.sys.show_error(self.res.last_error.get_error());
            if let Current::Cached(id) = self.current {
                // 先移出快取
                self.menus.remove(&id);
            }
            self.current = Current::None;
            self.goto_menu(MENU_ID_LOGOUT);
            return;
        }

        // 選單顯示後，看要不要顯示游標
        let cursor = self.current_menu().map_or(CursorType::NoCursor, |m| m.base().cursor_on_show);
        if cursor == CursorType::NoCursor {
            host.sys.hide_cursor();
        } else {
            if cursor == CursorType::GameplayCursor {
                host.sys.set_cursor(CursorKind::Pointer);
            } else {
                host.sys.set_cursor(CursorKind::Menu);
            }
            host.sys.show_cursor();

            // 依目前游標位置更新焦點，游標下的按鈕立刻變亮
            let (point, state) = host.sys.mouse_pos();
            self.with_current(host, |m, ctx| menu::mouse_motion_event(m, ctx, point, state));
        }

        // 重新接收輸入事件
        self.nav.reopen_events();
    }

    /// 畫目前的選單：需要時先畫背景，對應 `renderMenu`。
    pub fn render_menu(&mut self, host: &mut MenuHost<'_, G>) {
        let need_bg = self.current_menu().is_some_and(|m| m.base().need_background());
        if need_bg {
            self.res.render_background(host.canvas);
        }
        self.with_current(host, |m, ctx| menu::render(m, ctx));
    }

    /// 分派輸入事件，對應 `handleEvent`。切換選單期間（`goto_menu` 之後到新選單顯示）丟棄輸入。
    pub fn handle_event(&mut self, host: &mut MenuHost<'_, G>, evt: &Event) {
        let accept = self.showing_menu() && !self.nav.is_dropping_events();
        match *evt {
            Event::Quit => self.goto_menu(MENU_ID_LOGOUT),
            Event::MouseMotion { x, y, state, .. } => {
                if accept {
                    self.with_current(host, |m, ctx| menu::mouse_motion_event(m, ctx, Point2D::new(x, y), state));
                }
            }
            Event::MouseDown { x, y, button, key_mods } => {
                self.res.since_mouse_down = 0;
                self.res.mouseup_was = false;
                if cfg!(debug_assertions) && key_mods & crate::io::keys::key_mod::SHIFT != 0 {
                    // 除錯版顯示滑鼠座標
                    log::debug!(target: "MenuManager", "Mouse is at {x}, {y}");
                }
                if accept {
                    self.with_current(host, |m, ctx| menu::mouse_down_event(m, ctx, Point2D::new(x, y), button));
                }
            }
            Event::MouseUp { x, y, button, .. } => {
                self.res.mouseup_was = true;
                if accept {
                    self.with_current(host, |m, ctx| menu::mouse_up_event(m, ctx, Point2D::new(x, y), button));
                }
            }
            Event::KeyDown { key, .. } => {
                if accept {
                    self.with_current(host, |m, ctx| menu::key_event(m, ctx, key));
                }
            }
            Event::KeyUp { key, .. } => {
                if accept {
                    self.with_current(host, |m, ctx| menu::key_up_event(m, ctx, key));
                }
            }
            Event::App { cmd } => {
                if accept {
                    self.with_current(host, |m, ctx| m.handle_app_command(ctx, cmd));
                }
            }
        }
    }
}
