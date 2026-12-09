// SPDX-License-Identifier: GPL-3.0-or-later
//! 平台後端，對應 C++ `engine/src/system/sdl/` 與 `engine/src/sound/mixer/`。

pub mod audio;
pub mod cursor;
pub mod input;
pub mod presenter;
pub mod runner;
pub mod viewport;

pub use runner::{PlatformSystem, RunConfig, run, run_on, system_language};
