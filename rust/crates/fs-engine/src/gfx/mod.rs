// SPDX-License-Identifier: GPL-3.0-or-later
//! 圖形：畫布、貼圖、調色盤、sprite、tile、字型、動畫、FLI。
//!
//! 模組與 C++ `engine/` 的檔案對應如下。C++ 的單例 Manager 都改成一般結構，由呼叫端持有並以參數傳入；
//! 繪圖函式多一個 `&mut Canvas` 參數，讀原版資料的函式多一個 `&FilePaths` 參數。
//!
//! | C++（`engine/include/fs-engine/gfx/`、`engine/src/gfx/`） | Rust |
//! |---|---|
//! | `fstexture.h`、`system/sdl/fstexture_sdl.cpp` | [`texture`] |
//! | 無（`SystemSDL` 的繪圖函式） | [`canvas`] |
//! | `menus/menumanager.cpp`、`tilemanager.cpp` 內的 6 位元調色盤轉換 | [`palette`] |
//! | `sprite.h`、`sprite.cpp` | [`sprite`] |
//! | `spritemanager.h`、`spritemanager.cpp` | [`sprite_manager`] |
//! | `cp437.h` | [`cp437`] |
//! | `font.h`、`font.cpp` | [`font`] |
//! | `fontmanager.h`、`fontmanager.cpp` | [`font_manager`] |
//! | `tile.h`、`tile.cpp` | [`tile`] |
//! | `tilemanager.h`、`tilemanager.cpp` | [`tile_manager`] |
//! | `animationloader.h`、`animationloader.cpp` | [`animation_loader`] |
//! | `animationmanager.h`、`animationmanager.cpp` | [`animation_manager`] |
//! | `animationplayer.h`、`animationplayer.cpp` | [`animation_player`] |
//! | `logomanager.h`、`logomanager.cpp` | [`logo_manager`] |
//! | `dirtylist.h`、`dirtylist.cpp` | [`dirty_list`] |
//!
//! FLI 播放器屬選單框架，不在本層。

pub mod animation_loader;
pub mod animation_manager;
pub mod animation_player;
pub mod canvas;
pub mod cp437;
pub mod dirty_list;
pub mod font;
pub mod font_manager;
pub mod logo_manager;
pub mod palette;
pub mod sprite;
pub mod sprite_manager;
pub mod texture;
pub mod tile;
pub mod tile_manager;

/// 讀資料陣列的第 `index` 個位元組，超出範圍時讀成 0。
///
/// C++ 的解碼器直接以指標越界讀取（未定義行為），遇到截斷或損壞的原版資料時讀到什麼都不確定。
/// Rust 版統一把範圍外的位元組當成 0，解碼可以走完，不會 panic。
#[inline]
pub(crate) fn byte_at(data: &[u8], index: usize) -> u8 {
    data.get(index).copied().unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod testutil;

#[cfg(test)]
mod oracle_tests;

#[cfg(test)]
mod preview_tests;
