// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/menus/logoutmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/menus/logoutmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 結束前顯示「登出中」的選單。750 毫秒後提出結束要求；C++ 以 `EventManager::fire<QuitEvent>` 通知 App，
//! Rust 版改設 [`Navigation::request_quit`](crate::menus::Navigation::request_quit)，由 App 每幀檢查（ADR 0004）。

use fs_utils::misc::timer::Timer;

use crate::common::SCREEN_WIDTH;
use crate::gfx::font_manager::FontSize;
use crate::menus::menu::{MENU_ID_LOGOUT, MENU_ID_NO_MENU, Menu, MenuBase, MenuCtx};
use crate::menus::widget::UiEnv;

/// 登出選單，對應 C++ `LogoutMenu`。
#[derive(Debug)]
pub struct LogoutMenu {
    base: MenuBase,
    timer_logout: Timer,
}

impl LogoutMenu {
    pub fn new(env: &UiEnv) -> LogoutMenu {
        let mut base = MenuBase::new(MENU_ID_LOGOUT, MENU_ID_NO_MENU, true);
        base.is_cachable = false;
        base.add_static_width(env, 0, 180, SCREEN_WIDTH, "#LGOUT_TITLE", FontSize::Size4, true);
        LogoutMenu { base, timer_logout: Timer::new(750) }
    }
}

impl<G> Menu<G> for LogoutMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, G>, elapsed: u32) -> bool {
        if self.timer_logout.update(elapsed) {
            ctx.nav.request_quit();
        }
        true
    }
}
