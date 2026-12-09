// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲的選單，對應 C++ `game/menus/`。
//!
//! game-b 待移植：`briefmenu`、`debriefmenu`、`gameplaymenu`、`squadselection`、`agentselectorrenderer`、
//! `maprenderer`、`minimaprenderer`。前三者目前由 [`placeholder_menu`] 代替。

pub mod conf_menu;
pub mod game_menu_factory;
pub mod game_menu_id;
pub mod load_save_menu;
pub mod loading_menu;
pub mod main_menu;
pub mod map_menu;
pub mod placeholder_menu;
pub mod research_menu;
pub mod select_menu;

#[cfg(test)]
mod tests;
