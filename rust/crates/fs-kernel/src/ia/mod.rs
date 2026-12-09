// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 C++ `kernel/include/fs-kernel/ia/` 與 `kernel/src/ia/`：行人的動作與行為。
//!
//! | C++ | Rust |
//! |---|---|
//! | `actions.h`、`actions.cpp` | [`actions`] |
//! | `behaviour.h`、`behaviour.cpp` | [`behaviour`] |

pub mod actions;
pub mod behaviour;

#[cfg(test)]
mod sim_tests;
