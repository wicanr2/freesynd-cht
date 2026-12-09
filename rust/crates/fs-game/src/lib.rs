// SPDX-License-Identifier: GPL-3.0-or-later
//! FreeSynd `game/` 的 Rust 移植。
//!
//! - [`app`]：遊戲的應用程式狀態 [`GameState`] 與命令列選項，對應 `game/app`。
//! - [`core`]：遊戲進度與遊戲邏輯，對應 `game/core/`。
//! - [`menus`]：選單工廠與各畫面，對應 `game/menus/`。
//!
//! 第一段（game-a）移植了戰場以外的畫面，第二段（game-b）移植了簡報、任務結算與戰場。

pub mod app;
pub mod core;
pub mod menus;
pub mod touch;

pub use app::{GameCliParam, GameState, new_app};
