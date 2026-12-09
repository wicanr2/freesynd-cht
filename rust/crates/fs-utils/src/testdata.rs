// SPDX-License-Identifier: GPL-3.0-or-later
//! 測試用的原版資料位置。
//!
//! 原版資料由玩家自備，不進 repo。設定環境變數 `FSR_SYND_DATA` 指向含 `HSPR-0.DAT` 等檔的目錄時，
//! 依賴原版資料的測試才會執行；沒設定就略過（回傳 None），不算失敗。

use std::path::PathBuf;

/// 原版資料目錄；沒有設定或目錄不存在時回傳 None。
pub fn synd_data_dir() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("FSR_SYND_DATA")?);
    p.is_dir().then_some(p)
}

/// FreeSynd 自有資料目錄（`rust/assets`）：語言檔、字型、游標、參考資料。
pub fn freesynd_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

pub mod sha256;
