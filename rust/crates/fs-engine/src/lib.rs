// SPDX-License-Identifier: GPL-3.0-or-later
//! FreeSynd `engine/` 的 Rust 移植（平台後端在 `fs-platform`）。
//! 移植自 FreeSynd `engine/include/fs-engine/config.h`：該檔只有除錯計時巨集 `DEBUG_SPEED_*`，Rust 版以 `log` 取代，不另設模組。

pub mod app;
pub mod app_context;
pub mod base_app;
pub mod common;
pub mod gfx;
pub mod io;
pub mod menus;
pub mod sound;
pub mod system;

pub use common::{Color, Lang, Palette, Point2D};
