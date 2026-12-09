// SPDX-License-Identifier: GPL-3.0-or-later
//! 目視檢查：以原版資料走一次轉場動畫（`moption.dat`），再畫一個仿主選單的測試選單：按鈕（含游標停留與停用）、
//! 中文靜態文字、清單、編輯中的文字欄位。輸出 `menu-<設定檔>.png`。
//!
//! 預設不執行（`#[ignore]`）。需要原版資料（`FSR_SYND_DATA`）與輸出資料夾（`FSR_MENUS_PREVIEW_DIR`），
//! 設定檔以 `FSR_MENUS_PROFILE` 指定：
//!
//! ```text
//! FSR_MENUS_PROFILE=hd-crisp FSR_MENUS_PREVIEW_DIR=/out cargo test -p fs-engine --lib menus::preview -- --ignored
//! ```
//!
//! 輸出的 PNG 含原版圖像，只放在暫存資料夾，不進 repo。

use std::path::PathBuf;

use crate::app_context::AppContext;
use crate::common::{Color, DisplayProfile, Lang, Point2D, display_profile, map_y, screen_height, set_display_profile};
use crate::gfx::canvas::Canvas;
use crate::gfx::font_manager::FontSize;
use crate::gfx::testutil::original_paths;
use crate::io::keys::Key;
use crate::menus::{
    CursorType, MENU_ID_NO_MENU, Menu, MenuBase, MenuCtx, MenuFactory, MenuHost, MenuManager, NullAudio, UiEnv,
    WidgetId,
};
use crate::system::{Event, HeadlessSystem};

const PREVIEW: i32 = 1;

struct PreviewMenu {
    base: MenuBase,
    list: WidgetId,
}

impl PreviewMenu {
    fn new(env: &UiEnv) -> PreviewMenu {
        let mut base = MenuBase::new(PREVIEW, PREVIEW, true);
        base.cursor_on_show = CursorType::MenuCursor;
        // 與 C++ MainMenu 相同的位置與字型
        base.add_static_width(env, 0, 40, 640, "#MAIN_TITLE", FontSize::Size4, false);
        base.add_option_ex(env, 201, 130, 300, 25, "#MAIN_CONF", FontSize::Size3, MENU_ID_NO_MENU, true, false, 0, 0);
        base.add_option_ex(env, 201, 164, 300, 25, "#MAIN_BEGIN", FontSize::Size3, MENU_ID_NO_MENU, true, false, 0, 0);
        base.add_option_ex(
            env,
            201,
            198,
            300,
            25,
            "#MAIN_LOAD_SAVE",
            FontSize::Size3,
            MENU_ID_NO_MENU,
            true,
            false,
            0,
            0,
        );
        let reset = base.add_option_ex(
            env,
            201,
            232,
            300,
            25,
            "#MAIN_RESET",
            FontSize::Size3,
            MENU_ID_NO_MENU,
            true,
            false,
            0,
            0,
        );
        base.option_mut(reset).unwrap().set_widget_enabled(false);
        base.add_option_ex(env, 201, 266, 300, 25, "#MAIN_QUIT", FontSize::Size3, MENU_ID_NO_MENU, true, false, 0, 0);
        // 小字的靜態文字、清單與文字欄位
        base.add_static(env, 20, 300, "#SELECT_CRYO_TITLE", FontSize::Size2, true);
        base.add_static(env, 200, 376, "選單框架預覽：按鈕、清單、文字欄位", FontSize::Size1, false);
        let list = base.add_list_box(20, 326, 160, 56, true);
        base.add_text_field(env, 380, 320, 240, 20, FontSize::Size2, 16, true, true);
        PreviewMenu { base, list }
    }
}

impl Menu<NullAudio> for PreviewMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }
    fn handle_before_show(&mut self, _ctx: &mut MenuCtx<'_, NullAudio>) -> bool {
        let labels = vec!["雷射槍".to_string(), String::new(), "UZI".to_string(), "迷你槍".to_string()];
        let present = labels.iter().map(|l| !l.is_empty()).collect();
        self.base.list_box_mut(self.list).unwrap().set_model_lines(labels, present);
        true
    }
}

struct PreviewFactory;

impl MenuFactory<NullAudio> for PreviewFactory {
    fn create_custom_menu(
        &mut self,
        ctx: &mut MenuCtx<'_, NullAudio>,
        menu_id: i32,
    ) -> Option<Box<dyn Menu<NullAudio>>> {
        (menu_id == PREVIEW).then(|| Box::new(PreviewMenu::new(&ctx.env())) as Box<dyn Menu<NullAudio>>)
    }
    fn get_show_animation(&self, menu_id: i32) -> &str {
        if menu_id == PREVIEW { "moption.dat" } else { "" }
    }
}

#[test]
#[ignore = "目視檢查：需要 FSR_SYND_DATA 與 FSR_MENUS_PREVIEW_DIR"]
fn render_preview_menu_to_png() {
    if let Some(p) = std::env::var("FSR_MENUS_PROFILE").ok().and_then(|s| DisplayProfile::from_name(&s)) {
        set_display_profile(p);
    }
    let (Some(paths), Some(out)) = (original_paths(), std::env::var_os("FSR_MENUS_PREVIEW_DIR").map(PathBuf::from))
    else {
        eprintln!("略過：沒有設定 FSR_SYND_DATA 或 FSR_MENUS_PREVIEW_DIR");
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    let conf = std::env::temp_dir().join(format!("fsr-menus-preview-{}", std::process::id()));
    std::fs::create_dir_all(&conf).unwrap();
    let mut app = AppContext::new();
    app.read_configuration_with_paths(paths, &conf.display().to_string(), Lang::ChineseTc).unwrap();

    let mut mgr = MenuManager::new(Box::new(PreviewFactory));
    mgr.initialize(&app, false).unwrap();
    mgr.res.text_field_empty_label = "（空白）".into();
    let mut game = NullAudio;
    let mut sys = HeadlessSystem::new();
    let mut canvas = Canvas::new(640, screen_height());

    macro_rules! frame {
        ($ms:expr) => {{
            canvas.clear(Color::BLACK);
            let mut host = MenuHost { app: &mut app, game: &mut game, sys: &mut sys, canvas: &mut canvas };
            mgr.handle_tick(&mut host, $ms);
            mgr.render_menu(&mut host);
        }};
    }
    macro_rules! event {
        ($ev:expr) => {{
            let mut host = MenuHost { app: &mut app, game: &mut game, sys: &mut sys, canvas: &mut canvas };
            mgr.handle_event(&mut host, &$ev);
        }};
    }

    mgr.goto_menu(PREVIEW);
    let mut frames = 0;
    while mgr.current_menu_id() != Some(PREVIEW) && frames < 400 {
        frame!(21);
        frames += 1;
        if frames == 6 {
            canvas.save_png(&out.join(format!("transition-{}.png", display_profile().name()))).unwrap();
        }
    }
    assert_eq!(mgr.current_menu_id(), Some(PREVIEW), "轉場沒有結束");
    eprintln!("轉場 {frames} 幀");

    // 文字欄位輸入中文，游標停在「開始任務」上
    let (field_x, field_y) = (390, map_y(320) + 10);
    event!(Event::MouseDown { x: field_x, y: field_y, button: 1, key_mods: 0 });
    for c in "極道梟雄".chars() {
        event!(Event::KeyDown { key: Key::text(c as u32), key_mods: 0 });
    }
    let hover = Point2D::new(300, map_y(164) + 12);
    event!(Event::MouseMotion { x: hover.x, y: hover.y, state: 0, key_mods: 0 });
    frame!(16);
    let name = format!("menu-{}.png", display_profile().name());
    canvas.save_png(&out.join(&name)).unwrap();
    eprintln!("已存 {}（{}×{}）", out.join(&name).display(), canvas.width(), canvas.height());
    let _ = std::fs::remove_dir_all(&conf);
}
