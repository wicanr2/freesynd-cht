// SPDX-License-Identifier: GPL-3.0-or-later
//! 平台後端，對應 C++ `engine/src/system/sdl/` 與 `engine/src/sound/mixer/`。
//! 觸控模式（Android、桌面 `FSR_TOUCH_SIM`）見 [`touch`]，C++ 版沒有對應。

pub mod audio;
pub mod cursor;
pub mod input;
pub mod presenter;
pub mod runner;
pub mod touch;
pub mod touch_overlay;
pub mod viewport;

pub use runner::{
    PlatformSystem, RunConfig, language_from_locales, run, run_android, run_on, run_touch_sim, system_language,
};
pub use touch::{
    HostEvent, LogHost, SnapshotCtx, TouchHost, TouchSetup, TouchSimConfig, TouchSnapshotSource, fallback_snapshot,
    minimal_snapshot, parse_touch_settings,
};
