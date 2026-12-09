// SPDX-License-Identifier: GPL-3.0-or-later
//! 極道梟雄 Android 版的 Rust 端，編成 `libfreesynd.so` 由 GameActivity 載入。
//!
//! - [`snapshot`]：觸控快照來源，轉交 `fs_game::touch::touch_snapshot_for`。所有目標都編譯。
//! - `android`（只在 Android 目標）：`android_main` 進入點、logcat 日誌、檔案路徑、JNI 橋接。
//!
//! Java 端（`android/` 下的 Gradle 專案）負責匯入原版資料、複製 APK 內的 FreeSynd 資料、
//! 輸入對話框、震動、Toast 與返回鍵，見設計文件 `docs/rust-remake/android/ui-design.md` 第 8、9.9 節。

pub mod snapshot;

#[cfg(target_os = "android")]
mod android;
