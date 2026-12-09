// SPDX-License-Identifier: GPL-3.0-or-later
//! 音效與音樂管理、混音器。
//!
//! | 模組 | C++ 來源 |
//! |---|---|
//! | [`sound`] | `sound/sound.h` |
//! | [`audio`] | `sound/audio.h`、`audio.cpp` |
//! | [`soundmanager`] | `sound/soundmanager.h`、`soundmanager.cpp` |
//! | [`musicmanager`] | `sound/musicmanager.h`、`musicmanager.cpp` |
//! | [`mixer`] | `sound/mixer/sdlmixer{audio,sound}.{h,cpp}`，改成純 Rust 混音器 |
//!
//! # 執行緒模型
//!
//! 平台層的音訊執行緒每次回呼對 [`SharedAudio`] 加鎖並呼叫 [`AudioRender::render`]。
//! 遊戲執行緒透過 [`SoundManager`]、[`MusicManager`] 操作同一個 [`mixer::Mixer`]，
//! 每個操作只在設定通道、音量等狀態時短暫持鎖；XMI 解析與 VOC 解碼都在鎖外進行。
//!
//! # 接線
//!
//! ```ignore
//! let audio = Arc::new(MixerAudio::new()); // 尚未初始化：管理器的音量與播放操作都不生效
//! // 平台層開啟 cpal 串流，Application::audio() 回傳 Some(audio.shared())
//! audio.init(EFrequency::Default, EFormat::Default, EChannel::Default, 1024); // 對應 SdlMixerAudio::init 成功
//! sound_mgr.initialize(&ctx, audio.clone(), disabled, load_intro);
//! music_mgr.initialize(disabled, audio.clone());
//! ```
//!
//! 對應 C++ 的 `audio_->init()` 失敗：沒有音訊裝置時不呼叫 `init`，`is_initialized` 維持 false，
//! `SoundManager` 的 `can_use_audio` 為假，播放與音量操作無聲略過（`MusicManager` 的 `play_song`
//! 與 C++ 一樣不檢查，仍會開檔，只是沒有聲音）。就算呼叫了 `init`，混音器沒有被算繪時也只是
//! 通道填滿後忽略新的播放，不會出錯。
//! 不想載入或播放任何東西時，`initialize` 的 `disabled` 傳 true，或改用 [`audio::DefaultAudio`]。

use std::sync::{Arc, Mutex};

pub mod audio;
pub mod mixer;
pub mod musicmanager;
#[allow(clippy::module_inception)]
pub mod sound;
pub mod soundmanager;

#[cfg(test)]
pub(crate) mod test_util;

pub use audio::{Audio, AudioRef, DefaultAudio, EChannel, EFormat, EFrequency};
pub use mixer::{Mixer, MixerAudio, MixerSound};
pub use musicmanager::{MusicFile, MusicManager, MusicSong};
pub use sound::{DefaultSound, InGameSample, NO_SOUND, SampleType, Sound};
pub use soundmanager::{SampleSet, SoundManager};

/// 音訊算繪來源。平台層的音訊回呼把交錯格式的 f32 緩衝交給它填。
pub trait AudioRender: Send {
    /// 以 `sample_rate` Hz、`channels` 聲道交錯格式填滿 `out`。沒有聲音時填 0。
    fn render(&mut self, out: &mut [f32], channels: usize, sample_rate: u32);
}

/// 主執行緒與音訊執行緒共用的音訊來源。
pub type SharedAudio = Arc<Mutex<dyn AudioRender>>;
