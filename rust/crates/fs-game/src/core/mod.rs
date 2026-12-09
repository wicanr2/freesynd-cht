// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲核心：遊戲進度（[`game_session`]）與遊戲邏輯（[`game_controller`]），對應 C++ `game/core/`。

pub mod game_controller;
pub mod game_session;

#[cfg(test)]
pub(crate) mod tests;
