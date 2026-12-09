// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 C++ `kernel/include/fs-kernel/mgr/` 與 `kernel/src/mgr/`。C++ 的 Manager 單例改成一般結構。
//!
//! 任務外資料層（kernel-meta）的四個 Manager：
//!
//! | C++ | Rust |
//! |---|---|
//! | `agentmanager.h`、`agentmanager.cpp` | [`agent_manager`] |
//! | `modmanager.h`、`modmanager.cpp` | [`mod_manager`] |
//! | `researchmanager.h`、`researchmanager.cpp` | [`research_manager`] |
//! | `weaponmanager.h`、`weaponmanager.cpp` | [`weapon_manager`] |
//!
//! 任務模擬層（kernel-sim）的三個 Manager：
//!
//! | C++ | Rust |
//! |---|---|
//! | `mapmanager.h`、`mapmanager.cpp` | [`map_manager`] |
//! | `missionmanager.h`、`missionmanager.cpp` | [`mission_manager`] |
//! | `pedmanager.h`、`pedmanager.cpp` | [`ped_manager`] |

pub mod agent_manager;
pub mod map_manager;
pub mod mission_manager;
pub mod mod_manager;
pub mod ped_manager;
pub mod research_manager;
pub mod weapon_manager;

#[cfg(test)]
mod mission_tests;
#[cfg(test)]
mod scenario_tests;
#[cfg(test)]
mod tick_tests;
