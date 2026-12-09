// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 C++ `kernel/include/fs-kernel/ia/` 與 `kernel/src/ia/`：行人的動作與行為。
//!
//! 目前只有占位型別，邏輯由 kernel-sim 第二段（行人行為、動作、射擊）移植：
//!
//! | C++ | Rust |
//! |---|---|
//! | `actions.h`、`actions.cpp` | [`actions`] |
//! | `behaviour.h`、`behaviour.cpp` | [`behaviour`] |

pub mod actions;
pub mod behaviour;
