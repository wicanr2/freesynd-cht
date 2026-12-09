// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲的選單，對應 C++ `game/menus/`。

pub mod agent_selector_renderer;
pub mod brief_menu;
pub mod conf_menu;
pub mod debrief_menu;
pub mod game_menu_factory;
pub mod game_menu_id;
pub mod gameplay_menu;
pub mod load_save_menu;
pub mod loading_menu;
pub mod main_menu;
pub mod map_menu;
pub mod map_renderer;
pub mod minimap_renderer;
pub mod research_menu;
pub mod select_menu;
pub mod squad_selection;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod mission_tests;
