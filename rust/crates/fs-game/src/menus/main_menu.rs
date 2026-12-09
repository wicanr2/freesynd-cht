// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/mainmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/mainmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 主選單：公司設定、開始任務、載入與儲存、重設、離開。F1 到 F5 是對應的快速鍵。

use fs_engine::common::SCREEN_WIDTH;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::io::keys::KeyCode;
use fs_engine::menus::menu::{CursorType, MENU_ID_LOGOUT, MENU_ID_NO_MENU};
use fs_engine::menus::{ActionDesc, Menu, MenuBase, MenuCtx, WidgetId};
use fs_engine::system::app_cmd;

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_CONF, MENU_ID_LD_SAVE, MENU_ID_MAIN, MENU_ID_MAP};

/// 對應 C++ `MainMenu`。
pub struct MainMenu {
    base: MenuBase,
    reset_but_id: WidgetId,
    quit_but_id: WidgetId,
}

impl MainMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> MainMenu {
        let mut base = MenuBase::new(MENU_ID_MAIN, MENU_ID_MAIN, true);
        base.is_cachable = false;
        base.cursor_on_show = CursorType::MenuCursor;
        let env = ctx.env();

        base.add_static_width(&env, 0, 40, SCREEN_WIDTH, "#MAIN_TITLE", FontSize::Size4, false);
        let id =
            base.add_option_ex(&env, 201, 130, 300, 25, "#MAIN_CONF", FontSize::Size3, MENU_ID_CONF, true, false, 0, 0);
        base.register_hot_key(KeyCode::F1, id);
        let id =
            base.add_option_ex(&env, 201, 164, 300, 25, "#MAIN_BEGIN", FontSize::Size3, MENU_ID_MAP, true, false, 0, 0);
        base.register_hot_key(KeyCode::F2, id);
        let id = base.add_option_ex(
            &env,
            201,
            198,
            300,
            25,
            "#MAIN_LOAD_SAVE",
            FontSize::Size3,
            MENU_ID_LD_SAVE,
            true,
            false,
            0,
            0,
        );
        base.register_hot_key(KeyCode::F3, id);
        let reset_but_id = base.add_option_ex(
            &env,
            201,
            232,
            300,
            25,
            "#MAIN_RESET",
            FontSize::Size3,
            MENU_ID_MAIN,
            true,
            false,
            0,
            0,
        );
        base.register_hot_key(KeyCode::F4, reset_but_id);
        let quit_but_id = base.add_option_ex(
            &env,
            201,
            266,
            300,
            25,
            "#MAIN_QUIT",
            FontSize::Size3,
            MENU_ID_NO_MENU,
            true,
            false,
            0,
            0,
        );
        base.register_hot_key(KeyCode::F5, quit_but_id);

        MainMenu { base, reset_but_id, quit_but_id }
    }
}

impl Menu<GameState> for MainMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        if action.id == self.reset_but_id {
            ctx.game.ctrl.reset(ctx.app);
        }
        if action.id == self.quit_but_id {
            ctx.goto_menu(MENU_ID_LOGOUT);
        }
    }

    /// 離開主選單後不再詢問接續自動存檔（Android，C++ 沒有）。
    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        ctx.game.drop_resume_offer();
    }

    /// 觸控覆蓋層確認接續：讀入 `auto.fsg` 並進世界地圖，同「開始任務」鈕的去處（Android，C++ 沒有）。
    fn handle_app_command(&mut self, ctx: &mut MenuCtx<'_, GameState>, cmd: u32) {
        if cmd == app_cmd::RESUME_AUTO_SAVE
            && ctx.game.resume_offer()
            && ctx.game.load_auto_save(ctx.app, &ctx.res.logos)
        {
            ctx.goto_menu(MENU_ID_MAP);
        }
    }
}
