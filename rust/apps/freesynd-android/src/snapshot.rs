// SPDX-License-Identifier: GPL-3.0-or-later
//! 觸控快照來源：每幀在 `on_frame` 之後由平台層呼叫一次，內容由 [`fs_game::touch::touch_snapshot_for`] 產生
//! （各選單的可點區、熱鍵、文字焦點、戰場面板與目標）。桌面主程式的 `FSR_TOUCH_SIM=1` 用同一個函式。

use fs_engine::base_app::BaseApp;
use fs_game::GameState;
use fs_platform::SnapshotCtx;
use fs_touch::TouchSnapshot;

/// Android 版的快照來源，畫布大小與戰場模式取平台層的 [`SnapshotCtx`]。
pub fn menu_snapshot(app: &BaseApp<GameState>, ctx: &SnapshotCtx) -> TouchSnapshot {
    fs_game::touch::touch_snapshot_for(app, ctx.canvas, ctx.native)
}
