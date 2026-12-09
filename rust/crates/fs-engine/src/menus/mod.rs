// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單框架：Menu、MenuManager、Widget、FLI 選單。
//!
//! 模組與 C++ `engine/` 的檔案對應如下（設計見 ADR 0005）。
//!
//! | C++（`engine/include/fs-engine/menus/`、`engine/src/menus/`） | Rust |
//! |---|---|
//! | `menu.h`、`menu.cpp` | [`menu`]：trait [`Menu`]、[`MenuBase`]、[`MenuCtx`] 與事件、繪製的泛用函式 |
//! | `widget.h`、`widget.cpp` | [`widget`] |
//! | `menumanager.h`、`menumanager.cpp` | [`menu_manager`]：[`MenuResources`]、[`MenuFactory`]、[`MenuManager`] |
//! | `fliplayer.h`、`fliplayer.cpp` | [`fli_player`] |
//! | `flimenu.h`、`flimenu.cpp` | [`fli_menu`] |
//! | `logoutmenu.h`、`logoutmenu.cpp` | [`logout_menu`] |
//! | `events/default_events.h`（`QuitEvent`） | [`navigation`]：結束要求改成旗標（ADR 0004） |
//! | 無（`g_SoundMgr`、`g_MusicMgr` 的選單用部分） | [`audio`]：[`MenuAudio`] |
//! | 無（`vsprintf`） | [`format`] |
//!
//! # 寫一個選單
//!
//! ```
//! use fs_engine::gfx::font_manager::FontSize;
//! use fs_engine::menus::{ActionDesc, Menu, MenuBase, MenuCtx, UiEnv, WidgetId, MENU_ID_NO_MENU};
//!
//! /// game 層的狀態。
//! struct Game { clicks: u32 }
//!
//! struct HelloMenu { base: MenuBase, ok_id: WidgetId }
//!
//! impl HelloMenu {
//!     const ID: i32 = 1;
//!     const PARENT: i32 = 0;
//!     fn new(env: &UiEnv) -> HelloMenu {
//!         // 需要背景（轉場動畫的最後一格）
//!         let mut base = MenuBase::new(Self::ID, Self::PARENT, true);
//!         base.cursor_on_show = fs_engine::menus::CursorType::MenuCursor;
//!         base.add_static(env, 20, 20, "#MAIN_CONF", FontSize::Size4, true);
//!         // 按下後不切換（to = -1），由 handle_action 處理
//!         let ok_id = base.add_option(env, 20, 100, 120, 20, "&OK", FontSize::Size2, MENU_ID_NO_MENU);
//!         HelloMenu { base, ok_id }
//!     }
//! }
//!
//! impl Menu<Game> for HelloMenu {
//!     fn base(&self) -> &MenuBase { &self.base }
//!     fn base_mut(&mut self) -> &mut MenuBase { &mut self.base }
//!
//!     fn handle_action(&mut self, ctx: &mut MenuCtx<'_, Game>, action: &ActionDesc) {
//!         if action.id == self.ok_id {
//!             ctx.game.clicks += 1;
//!             ctx.goto_menu(Self::PARENT);
//!         }
//!     }
//! }
//! ```
//!
//! 要點：
//!
//! - widget 在建構時以 `MenuBase::add_*` 建立，保存回傳的 [`WidgetId`]；之後以 `base.option_mut(id)`、
//!   `base.list_box_mut(id)` 等取得。HD 設定檔下 `add_*` 的 y 自動經 [`map_y`](crate::common::map_y) 映射，
//!   `handle_render` 內自己畫的座標要自己呼叫 `map_y`。
//! - `ctx.goto_menu(id)` 只記下要前往的選單，之後的輸入事件丟棄，到這一幀 `handle_tick` 結束才切換。
//! - 改字（`set_text`）要傳 [`UiEnv`]：`let env = ctx.env(); self.base.static_mut(id).unwrap().set_text(&env, "...")`。
//! - 清單的內容由選單推入：模型改變後呼叫 [`ListBox::set_model_lines`] 或 [`ListBox::set_model`]。
//! - `handle_before_show`、`handle_tick` 回傳假之前，把訊息寫進 `ctx.res.last_error`。

pub mod audio;
pub mod fli_menu;
pub mod fli_player;
pub mod format;
pub mod logout_menu;
pub mod menu;
pub mod menu_manager;
pub mod navigation;
pub mod widget;

pub use audio::{MenuAudio, NullAudio, SampleType};
pub use fli_menu::{FliDesc, FliMenu, FrameEvent};
pub use fli_player::FliPlayer;
pub use format::{FormatArg, c_format};
pub use logout_menu::LogoutMenu;
pub use menu::{
    ActionCtx, ActionDesc, CursorType, MENU_ID_FLI_TRANSITION, MENU_ID_LOGOUT, MENU_ID_NO_MENU, MOUSE_LEFT_BUTTON,
    MOUSE_MIDDLE_BUTTON, MOUSE_MIDDLE_BUTTON_MASK, MOUSE_RIGHT_BUTTON, Menu, MenuBase, MenuCtx,
};
pub use menu_manager::{MenuFactory, MenuHost, MenuManager, MenuResources};
pub use navigation::Navigation;
pub use widget::{
    ActionBase, ActionWidget, ListBox, MenuText, OptionWidget, TeamListBox, TextField, ToggleAction, UiEnv, WidgetBase,
    WidgetId,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod oracle_tests;

#[cfg(test)]
mod preview_tests;
