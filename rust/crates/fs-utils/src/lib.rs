// SPDX-License-Identifier: GPL-3.0-or-later
//! FreeSynd `utils/` 的 Rust 移植。
//!
//! 模組與 C++ 檔案一一對應，見 `docs/rust-remake/porting-guide.md`。
//!
//! | C++ | Rust |
//! |---|---|
//! | `common.h` | [`common`] |
//! | `io/configfile.h`、`configfile.cpp` | [`io::config_file`] |
//! | `io/dernc.h`、`dernc.cpp` | [`io::dernc`] |
//! | `io/file.h`、`file.cpp` | [`io::file`] |
//! | `io/formatversion.h` | [`io::format_version`] |
//! | `io/portablefile.h`、`portablefile.cpp` | [`io::portable_file`] |
//! | `log/log.h`、`log.cpp` | [`log`] |
//! | `misc/seqmodel.h`、`seqmodel.cpp` | [`misc::seq_model`] |
//! | `misc/timer.h` | [`misc::timer`] |
//! | `misc/singleton.h` | 不移植，Rust 版不用單例 |
//! | 無（glibc `rand()`、`std::mt19937`） | [`misc::rng`] |

pub mod common;
pub mod io;
pub mod log;
pub mod misc;
pub mod testdata;
