// SPDX-License-Identifier: GPL-3.0-or-later
//! 簡報、任務結算與戰場選單的占位選單（Rust 版新增，沒有對應的 C++ 檔）。
//!
//! game-b 待移植：`game/menus/briefmenu`、`debriefmenu`、`gameplaymenu` 需要任務模擬（`MissionManager`、
//! `Mission`），在遊戲層第二段移植。移植前工廠為這三個 id 建立本選單：畫出選單名稱，
//! Esc 回到 C++ 版的上層選單。簡報選單另外放 C++ 同位置的「接受」「地圖」「主選單」三個按鈕，
//! 讓隊伍裝備畫面可以照正常路徑進入。

use fs_engine::common::SCREEN_WIDTH;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::menus::menu::CursorType;
use fs_engine::menus::{Menu, MenuBase, MenuCtx};

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_BRIEF, MENU_ID_DEBRIEF, MENU_ID_GAMEPLAY, MENU_ID_MAIN, MENU_ID_MAP, MENU_ID_SELECT};

/// game-b 待移植的選單的占位。
pub struct PlaceholderMenu {
    base: MenuBase,
}

impl PlaceholderMenu {
    /// 為 `menu_id` 建立占位選單；不是三個待移植選單之一時回傳 `None`。
    pub fn new(ctx: &mut MenuCtx<'_, GameState>, menu_id: i32) -> Option<PlaceholderMenu> {
        // 上層選單與游標照 C++ 各選單的建構子
        let (name, parent, needs_bg, cursor) = match menu_id {
            MENU_ID_BRIEF => ("BRIEF", MENU_ID_MAP, true, CursorType::MenuCursor),
            MENU_ID_DEBRIEF => ("DEBRIEF", MENU_ID_MAIN, true, CursorType::MenuCursor),
            MENU_ID_GAMEPLAY => ("GAMEPLAY", MENU_ID_DEBRIEF, false, CursorType::GameplayCursor),
            _ => return None,
        };
        let mut base = MenuBase::new(menu_id, parent, needs_bg);
        base.cursor_on_show = cursor;
        let env = ctx.env();

        // 不以 # 開頭：直接顯示，不查語言檔
        base.add_static_width(&env, 0, 180, SCREEN_WIDTH, &format!("{name} MENU"), FontSize::Size3, true);
        base.add_static_width(&env, 0, 210, SCREEN_WIDTH, "NOT PORTED YET - ESC", FontSize::Size2, false);

        if menu_id == MENU_ID_BRIEF {
            // 與 C++ BriefMenu 相同的導覽按鈕
            base.add_option(&env, 17, 347, 128, 25, "#MENU_ACC_BUT", FontSize::Size2, MENU_ID_SELECT);
            base.add_option(&env, 148, 347, 99, 25, "#BRIEF_MAP", FontSize::Size2, MENU_ID_MAP);
            base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);
        } else if menu_id == MENU_ID_DEBRIEF {
            base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);
        }
        Some(PlaceholderMenu { base })
    }
}

impl Menu<GameState> for PlaceholderMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }
}
