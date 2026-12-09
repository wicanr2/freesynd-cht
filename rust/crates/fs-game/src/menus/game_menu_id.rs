// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/gamemenuid.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 遊戲選單的 id，數值與 C++ 相同。引擎保留的 id（登出 6、轉場 99、無選單 -1）在
//! `fs_engine::menus::menu`。

pub const MENU_ID_MAIN: i32 = 0;
pub const MENU_ID_BRIEF: i32 = 1;
pub const MENU_ID_CONF: i32 = 2;
pub const MENU_ID_DEBRIEF: i32 = 3;
pub const MENU_ID_GAMEPLAY: i32 = 4;
pub const MENU_ID_LOADING: i32 = 5;
pub const MENU_ID_RESEARCH: i32 = 7;
pub const MENU_ID_SELECT: i32 = 8;
pub const MENU_ID_LD_SAVE: i32 = 9;
pub const MENU_ID_MAP: i32 = 10;
pub const MENU_ID_FLI_SUCCESS: i32 = 11;
pub const MENU_ID_FLI_FAILED_MISSION: i32 = 12;
pub const MENU_ID_FLI_TITLE: i32 = 13;
pub const MENU_ID_FLI_INTRO: i32 = 14;
pub const MENU_ID_FLI_GAME_LOST: i32 = 15;
pub const MENU_ID_FLI_MISSION_ABORTED: i32 = 16;

/// 全部遊戲選單 id，測試與工具用。
pub const ALL_MENU_IDS: [i32; 15] = [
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
    MENU_ID_FLI_SUCCESS,
    MENU_ID_FLI_FAILED_MISSION,
    MENU_ID_FLI_TITLE,
    MENU_ID_FLI_INTRO,
    MENU_ID_FLI_MISSION_ABORTED,
];
