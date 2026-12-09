// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/loadingmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/loadingmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 載入任務的畫面：第一個 tick 載入任務，兩秒後進入戰場。
//!
//! game-b 待移植：任務載入（`g_gameCtrl.loadSelectedMission()`）與 `g_missionCtrl.mission()` 檢查依賴任務模擬。
//! 目前在呼叫端繞過：不載入，計時到了直接進戰場選單（也是占位）。

use fs_engine::common::SCREEN_WIDTH;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::menus::{Menu, MenuBase, MenuCtx};
use fs_utils::misc::timer::Timer;

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_GAMEPLAY, MENU_ID_LOADING, MENU_ID_MAIN};

/// 對應 C++ `LoadingMenu`。
pub struct LoadingMenu {
    base: MenuBase,
    do_load: bool,
    timer: Timer,
}

impl LoadingMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> LoadingMenu {
        let mut base = MenuBase::new(MENU_ID_LOADING, MENU_ID_MAIN, true);
        base.is_cachable = false;
        let env = ctx.env();
        base.add_static_width(&env, 0, 180, SCREEN_WIDTH, "#LDGAME_TITLE", FontSize::Size4, true);
        LoadingMenu { base, do_load: true, timer: Timer::new(2000) }
    }
}

impl Menu<GameState> for LoadingMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, GameState>, elapsed: u32) -> bool {
        if self.do_load {
            // game-b 待移植：if (!g_gameCtrl.loadSelectedMission()) return false;（載入失敗時離開遊戲）
            self.do_load = false;
        }

        // game-b 待移植：C++ 另外要求 g_missionCtrl.mission() 不是空的
        if self.timer.update(elapsed) {
            ctx.goto_menu(MENU_ID_GAMEPLAY);
        }
        true
    }
}
