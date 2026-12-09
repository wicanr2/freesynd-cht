// SPDX-License-Identifier: GPL-3.0-or-later
//! 平台層驅動應用程式的介面，對應 C++ `BaseApp::run` 的迴圈本體。
//!
//! C++ 版的主迴圈：
//! ```text
//! while running:
//!     diff = now - last
//!     menus.updtSinceMouseDown(diff)
//!     while pumpEvents(evt): menus.handleEvent(evt)
//!     if diff == 0: continue
//!     clearScreen(); menus.handleTick(diff); menus.renderMenu(); last = now; updateScreen()
//! ```
//! winit 由事件迴圈回呼驅動，平台層把它拆成：每個輸入事件呼叫 [`Application::on_event`]，
//! 每次重繪先呼叫 [`Application::on_mouse_down_timer`]（等同 `updtSinceMouseDown`，事件之前），
//! 再呼叫 [`Application::on_frame`]（tick 與繪製）。

use crate::common::InitializationFailed;
use crate::gfx::canvas::Canvas;
use crate::system::{Event, System};

pub trait Application {
    /// 建好視窗後呼叫一次，對應 `BaseApp::initialize` 中 `system_->initialize` 之後的部分。
    fn init(&mut self, sys: &mut dyn System) -> Result<(), InitializationFailed>;
    /// 對應 `menus_.updtSinceMouseDown(diff)`；在同一幀的事件之前呼叫。
    fn on_mouse_down_timer(&mut self, sys: &mut dyn System, diff_ticks: u32);
    /// 對應 `menus_.handleEvent(evt)`。
    fn on_event(&mut self, sys: &mut dyn System, ev: Event);
    /// 對應 `clearScreen` 加 `handleTick` 加 `renderMenu`。`diff_ticks` 為 0 時不會被呼叫。
    fn on_frame(&mut self, sys: &mut dyn System, diff_ticks: u32);
    /// 本幀繪製結果。平台層會在上面畫游標後呈現。
    fn canvas_mut(&mut self) -> &mut Canvas;
    /// 對應 `BaseApp::isRunning`。
    fn is_running(&self) -> bool;
    /// 音訊來源；平台層在音訊執行緒呼叫。沒有音訊時回傳 None。
    ///
    /// 平台層在 [`init`](Self::init) 之前取得它並開啟音訊裝置（C++ `SystemSDL::initialize` 的 `audio_->init()`
    /// 也在 `BaseApp::initialize` 載入音效之前），再以 [`on_audio_device`](Self::on_audio_device) 告知結果。
    fn audio(&mut self) -> Option<crate::sound::SharedAudio> {
        None
    }
    /// 平台層嘗試開啟音訊裝置後、[`init`](Self::init) 之前呼叫一次。`opened` 為假表示沒有裝置或串流開不起來，
    /// 對應 C++ `audio_->init()` 失敗（之後的音效與音樂無聲略過）。[`audio`](Self::audio) 回傳 None 時也以假呼叫。
    fn on_audio_device(&mut self, _opened: bool) {}
    /// 切到背景（Android、行動平台）前呼叫，讓遊戲存檔。
    fn on_suspend(&mut self, _sys: &mut dyn System) {}
}
