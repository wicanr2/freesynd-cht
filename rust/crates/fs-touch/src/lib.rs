// SPDX-License-Identifier: GPL-3.0-or-later
//! Android 觸控翻譯層：把手指事件辨識成手勢，再換成引擎認得的滑鼠移動、滑鼠鍵、鍵盤按鍵。
//!
//! 設計依據 `docs/rust-remake/android/ui-design.md`（下稱設計文件）第 9 節的契約，以及
//! `docs/adr/0003-android-input-and-layout.md`。C++ 版沒有觸控層，本 crate 沒有對應的 C++ 來源檔；
//! 送出的事件序列照 C++ 的滑鼠與鍵盤語意（設計文件第 2 節，`game/menus/gameplaymenu.cpp` 等）。
//!
//! # `EngineInput` 不直接用 `fs_engine::system::Event`
//!
//! 引擎有兩項輸入不是事件，而是平台層的狀態：
//!
//! - 修飾鍵：C++ 以 `isKeyModStatePressed()` 查詢目前狀態，事件只附帶 `key_mods`。
//! - 中鍵捲動的位移：C++ `GameplayMenu::handleMouseMotion` 以 `getLastMouseRelDelta()` 讀取，事件本身只有絕對座標。
//!
//! 所以 [`EngineInput`] 保留設計文件的 `Mods` 與 `MouseMotionRel` 兩個變體，由 [`EngineEventConverter`]
//! 持有修飾鍵、按鍵遮罩與相對位移，逐筆換成 `Event`，換法與 fs-platform 處理實體滑鼠鍵盤相同。
//! 鍵碼（`KeyCode`）、修飾鍵位元（`key_mod`）、滑鼠鍵編號直接依賴 fs-engine 的定義，兩邊不必維護對照表。
//!
//! # 使用方式
//!
//! ```text
//! 平台層每次收到 winit 事件或每幀：
//!   snap = 引擎.touch_snapshot()
//!   translator.on_touch(TouchEvent{..}, now_ms, &snap, &mut inputs)   // WindowEvent::Touch
//!   translator.on_back(now_ms, &snap, &mut inputs)                     // nativeOnBackPressed
//!   translator.on_tick(now_ms, &snap, &mut inputs)                     // 每幀
//!   converter.convert_all(&inputs, &mut events); 引擎.handle(events)
//!   for r in translator.take_requests() { 震動、輸入對話框、Toast }
//!   畫 translator.overlay()
//! ```
//!
//! 時間一律由呼叫端傳入，不讀系統時鐘，桌面單元測試可以逐毫秒重現觸控序列。
//!
//! # 模組
//!
//! | 模組 | 內容 |
//! |---|---|
//! | [`consts`] | 9.3 節門檻常數 |
//! | [`input`] | `EngineInput`、修飾鍵、`EngineEventConverter` |
//! | [`snapshot`] | 9.1 節快照型別 |
//! | [`geometry`] | 9.2 節座標換算、4.1 節畫布擺放、4.4 節邊緣保護 |
//! | [`overlay`] | 給繪製用的 `OverlayFrame`、平台請求 |
//! | [`text`] | 覆蓋層自己的文字（繁中、簡中、日文、英文） |
//! | `layout` | 4.3 節元件擺放、放大面板、系統選單 |
//! | `translator` | 路由、元件、系統選單、文字輸入、返回、強制歸零 |
//! | `menu` | 9.5 節選單手勢 |
//! | `battle` | 9.6、9.8 節戰場手勢與狀態機 |

pub mod consts;
pub mod geometry;
pub mod input;
pub mod overlay;
pub mod snapshot;
pub mod text;

mod battle;
mod layout;
mod menu;
mod translator;

#[cfg(test)]
mod tests;

pub use geometry::{Insets, PxRect, Viewport};
pub use input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, EngineEventConverter, EngineInput, KeyMods, MouseButton};
pub use overlay::{
    FireState, HapticKind, Magnifier, Marker, MarkerColor, OverlayFrame, OverlayMode, PanelItem, PanelItemKind,
    PanelKind, PanelView, PlatformRequest, Shape, Shortcut, ShortcutAction, SysAction, SysItem, SysPage,
    SystemMenuView, Widget, WidgetKind,
};
pub use snapshot::{
    BattleSnapshot, HotKey, Rect, ScreenId, Target, TargetKind, TextCapture, TouchSnapshot, TouchZone, ZoneFlags,
    ZoneKind,
};
pub use text::OverlayText;
pub use translator::{TouchEvent, TouchPhase, TouchSettings, TouchTranslator};
