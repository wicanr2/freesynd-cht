// SPDX-License-Identifier: GPL-3.0-or-later
//! 門檻常數。前段照設計文件 9.3 節的表；後段是文件留白、由本 crate 決定的版面數值。
//!
//! 長度單位以名稱結尾區分：`_DP` 是 Android 密度無關像素，`_PX` 是畫布邏輯像素。

/// 點擊與拖曳的分界。位移小於此值算點擊。
pub const TOUCH_SLOP_DP: f64 = 12.0;
/// 地圖長按開火。不動滿這個時間成立。
pub const MAP_LONG_PRESS_MS: u64 = 350;
/// 元件長按：加選、右鍵、動作表、Ctrl 版本。
pub const UI_LONG_PRESS_MS: u64 = 400;
/// 長按開火關閉時，按住超過這個時間再放開不算點擊。
pub const TAP_MAX_MS: u64 = 500;
/// 開火鈕短按鎖定的上限（不含）。
pub const FIRE_LATCH_TAP_MS: u64 = 250;
/// 按住重複的起始延遲。
pub const REPEAT_DELAY_MS: u64 = 400;
/// 按住重複的間隔。
pub const REPEAT_INTERVAL_MS: u64 = 80;
/// 滑鼠移動事件的最小間隔。
pub const MOTION_MIN_INTERVAL_MS: u64 = 16;
/// 選單落點容錯半徑（含）。
pub const ZONE_SLOP_DP: f64 = 12.0;
/// 戰場目標吸附半徑（含）。
pub const TARGET_SNAP_DP: f64 = 20.0;
/// 清單精選時，手指移動多少換一行；行距換算後不足此值才啟用精選。
pub const LIST_ROW_TARGET_DP: f64 = 48.0;
/// 清單精選橫向滑出取消的距離（超過才取消）。
pub const LIST_CANCEL_DP: f64 = 48.0;
/// 簡報內文滑動翻頁的距離（含）。
pub const SWIPE_PAGE_DP: f64 = 48.0;
/// 螢幕左右邊緣不收觸控的寬度。覆蓋層元件不受限。
pub const EDGE_GUARD_DP: f64 = 16.0;
/// 停靠模式所需的單側黑邊（含）。
pub const DOCK_MIN_BAR_DP: f64 = 88.0;
/// 元件最小邊長。
pub const MIN_TARGET_DP: f64 = 48.0;
/// 元件距可用矩形邊緣。
pub const EDGE_MARGIN_DP: f64 = 8.0;
/// 畫布縮放 dp/px 達到這個值，停靠模式下原版面板也接受直接點。
pub const PANEL_DIRECT_MIN_SCALE: f64 = 1.5;
/// 引擎中鍵捲動的倍率，沿用 C++ `GameplayMenu::handleMouseMotion` 的 `kMousePanSpeed`。
pub const K_MOUSE_PAN_SPEED: f32 = 3.0;
/// 捲動比例，1.0 表示畫面跟著手指。
pub const PAN_GAIN: f32 = 1.0;
/// 浮動元件閒置透明度。
pub const OVERLAY_ALPHA_IDLE: f32 = 0.60;
/// 浮動元件按下。
pub const OVERLAY_ALPHA_PRESSED: f32 = 0.90;
/// 地圖手勢進行中，其他浮動元件。
pub const OVERLAY_ALPHA_FADED: f32 = 0.25;
/// 設計文件列的震動長度。Android 端用系統觸覺效果，長度由裝置決定，見 [`crate::HapticKind`]。
pub const HAPTIC_TICK_MS: u32 = 10;
/// 落點標記顯示時間。
pub const MARKER_MS: u64 = 300;
/// 引擎自己的數字鍵連按判定（C++ `kDoublePressMs`）。翻譯層不處理，僅供測試對照。
pub const ENGINE_DOUBLE_PRESS_MS: u64 = 400;

// ---- 以下為文件留白、本 crate 決定的值 ----

/// IPA 條的行距，畫布像素。C++ `AgentSelectorRenderer::kIpaYOffset`。
/// 直接點面板時，IPA 條的觸控區擴成整個行距（設計文件 6.2 節）。
pub const IPA_ROW_PITCH_PX: i32 = 14;
/// 停靠欄元件寬度（設計文件 4.3 節各元件的 88 dp）。
pub const DOCK_WIDGET_W_DP: f64 = 88.0;
/// 情境快捷鈕之間的間距（設計文件 4.3 節）。
pub const SHORTCUT_GAP_DP: f64 = 6.0;
/// 其他停靠元件之間的間距（設計文件 4.3 節共通規則的下限）。
pub const WIDGET_GAP_DP: f64 = 4.0;
/// 浮動模式下，遊戲自己的項目短邊達到這個大小就直接點，不再給重複的快捷鈕。
pub const DIRECT_TAP_MIN_DP: f64 = 24.0;
/// 浮動元件之間的間距。
pub const FLOAT_GAP_DP: f64 = 8.0;
/// 放大面板的列高：IPA 滑桿列與武器格（設計文件 6.2 節）。
pub const PANEL_ROW_DP: f64 = 56.0;
/// 放大面板與系統選單的內距。
pub const PANEL_PAD_DP: f64 = 8.0;
/// 系統選單與動作表的項目寬度。
pub const MENU_ITEM_W_DP: f64 = 200.0;
