// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 C++ `kernel/include/fs-kernel/mgr/` 與 `kernel/src/mgr/`。C++ 的 Manager 單例改成一般結構。
//!
//! 本目錄是任務外資料層的四個 Manager：
//!
//! | C++ | Rust |
//! |---|---|
//! | `agentmanager.h`、`agentmanager.cpp` | [`agent_manager`] |
//! | `modmanager.h`、`modmanager.cpp` | [`mod_manager`] |
//! | `researchmanager.h`、`researchmanager.cpp` | [`research_manager`] |
//! | `weaponmanager.h`、`weaponmanager.cpp` | [`weapon_manager`] |
//!
//! `mapmanager`、`missionmanager`、`pedmanager` 屬 kernel-sim。

pub mod agent_manager;
pub mod mod_manager;
pub mod research_manager;
pub mod weapon_manager;

#[cfg(test)]
mod scenario_tests;
