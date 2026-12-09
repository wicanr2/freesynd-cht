// SPDX-License-Identifier: GPL-3.0-or-later
//! 音效與音樂管理、混音器。

use std::sync::{Arc, Mutex};

/// 音訊算繪來源。平台層的音訊回呼把交錯格式的 f32 緩衝交給它填。
pub trait AudioRender: Send {
    /// 以 `sample_rate` Hz、`channels` 聲道交錯格式填滿 `out`。沒有聲音時填 0。
    fn render(&mut self, out: &mut [f32], channels: usize, sample_rate: u32);
}

/// 主執行緒與音訊執行緒共用的音訊來源。
pub type SharedAudio = Arc<Mutex<dyn AudioRender>>;
