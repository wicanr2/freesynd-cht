// SPDX-License-Identifier: GPL-3.0-or-later
//! FreeSynd `engine/` 的 Rust 移植（平台後端在 `fs-platform`）。

pub mod app;
pub mod common;
pub mod gfx;
pub mod io;
pub mod menus;
pub mod sound;
pub mod system;

pub use common::{Color, Lang, Palette, Point2D};
