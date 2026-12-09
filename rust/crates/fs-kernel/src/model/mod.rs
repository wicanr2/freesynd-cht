// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 C++ `kernel/include/fs-kernel/model/` 與 `kernel/src/model/`。
//!
//! 任務外資料層（kernel-meta）：
//!
//! | C++ | Rust |
//! |---|---|
//! | `agent.h`、`agent.cpp` | [`agent`] |
//! | `ipastim.h`、`ipastim.cpp` | [`ipa_stim`] |
//! | `mod.h`、`mod.cpp` | [`game_mod`]（`mod` 是 Rust 關鍵字） |
//! | `modowner.h` | [`mod_owner`] |
//! | `research.h`、`research.cpp` | [`research`] |
//! | `time.h`、`time.cpp` | [`time`] |
//! | `weapon.h`、`weapon.cpp` | [`weapon`] |
//! | `weaponholder.h`、`weaponholder.cpp` 的庫存部分 | [`weapon_holder`] |
//! | 無（C++ 的靜態計數器） | [`id_counters`] |

pub mod agent;
pub mod game_mod;
pub mod id_counters;
pub mod ids;
pub mod ipa_stim;
pub mod mod_owner;
pub mod position;
pub mod research;
pub mod time;
pub mod weapon;
pub mod weapon_holder;

#[cfg(test)]
pub(crate) mod test_support;
