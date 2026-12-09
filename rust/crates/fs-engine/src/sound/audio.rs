// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/sound/audio.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/sound/audio.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 音訊子系統的抽象 [`Audio`]，以及沒有真實混音器時的空實作 [`DefaultAudio`]。
//!
//! 與 C++ 的差異：
//!
//! - C++ 的 `Audio*` 由 `System` 持有、管理器以裸指標借用；Rust 改成 `Arc<dyn Audio>`（[`AudioRef`]），
//!   方法都收 `&self`，內部自行加鎖。
//! - `openFile(path)` 改成 [`Audio::open_file`] 收已讀入的 XMI 位元組與音色庫：檔案路徑由
//!   `MusicManager` 依 `FilePaths` 解析，音色庫（libADLMIDI 的內建 bank 19）改讀玩家的 `SAMPLE.OPL`。
//! - C++ 的 `DefaultAudio` 沒有實作 `openFile`、`playMusic` 等純虛擬函式（沒有 SDL_mixer 的建置
//!   無法編譯），Rust 的 [`DefaultAudio`] 一律空實作。

use std::sync::Arc;

use fs_opl::Bank;

use crate::sound::sound::{DefaultSound, Sound};

/// 對應 `Audio::EFrequency`：支援的取樣率。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EFrequency {
    /// `FRQ_DEFAULT`：SDL_mixer 的 `MIX_DEFAULT_FREQUENCY`，44100 Hz。
    #[default]
    Default,
    /// `FRQ_11025`
    Hz11025,
    /// `FRQ_22050`
    Hz22050,
    /// `FRQ_44100`
    Hz44100,
}

impl EFrequency {
    /// 取樣率（Hz），對應 `SdlMixerAudio::init` 的 switch。
    pub fn hz(self) -> u32 {
        match self {
            EFrequency::Hz11025 => 11025,
            EFrequency::Hz22050 => 22050,
            EFrequency::Hz44100 | EFrequency::Default => 44100,
        }
    }
}

/// 對應 `Audio::EFormat`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EFormat {
    /// `FMT_DEFAULT`
    #[default]
    Default,
}

/// 對應 `Audio::EChannel`：單聲道或立體聲。
///
/// 純 Rust 混音器內部固定算立體聲，輸出聲道數由平台層的音訊裝置決定，這個值只為保留 API。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EChannel {
    /// `CHN_DEFAULT`
    #[default]
    Default,
    /// `MONO`
    Mono,
    /// `STEREO`
    Stereo,
}

/// 管理器共用的音訊來源。
pub type AudioRef = Arc<dyn Audio>;

/// 音訊子系統的抽象，對應 `Audio`。實作：[`crate::sound::mixer::MixerAudio`] 與 [`DefaultAudio`]。
pub trait Audio: Send + Sync {
    /// 初始化。成功回傳 true。`chunksize` 為 SDL_mixer 的緩衝大小，純 Rust 混音器不使用。
    fn init(
        &self,
        frequency: EFrequency,
        format: EFormat,
        channels: EChannel,
        chunksize: i32,
    ) -> bool;

    /// 初始化成功與否。
    fn is_initialized(&self) -> bool;
    /// 結束音訊系統。
    fn quit(&self) -> bool;

    /// 最大音量。
    fn max_volume(&self) -> i32;

    /// 設定音樂音量。
    fn set_music_volume(&self, volume: i32);
    /// 音樂音量。
    fn music_volume(&self) -> i32;

    /// 設定 `channel` 的音效音量；`channel` 為 -1 時設定全部通道。
    fn set_sound_volume(&self, volume: i32, channel: i32);
    /// `channel` 的音效音量；`channel` 為 -1 時回傳全部通道的平均。
    fn sound_volume(&self, channel: i32) -> i32;
    /// 停止 `channel`；-1 為全部。
    fn stop_sound(&self, channel: i32);

    /// 建立與這個實作配套的 [`Sound`]。
    fn create_sound(&self) -> Box<dyn Sound>;

    /// 開啟音樂檔（XMI 位元組）。對應 `openFile`。
    fn open_file(&self, xmi: &[u8], bank: &Bank) -> bool;
    /// 播放檔案中的第 `song_nb` 首。
    fn play_music(&self, song_nb: i32, loop_song: bool);
    /// 停止播放。
    fn stop_music(&self);
    /// 暫停。
    fn pause_music(&self);
    /// 繼續。
    fn resume_music(&self);
}

/// 不出聲的空實作，對應 `DefaultAudio`。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAudio;

impl DefaultAudio {
    pub fn new() -> DefaultAudio {
        DefaultAudio
    }
}

impl Audio for DefaultAudio {
    fn init(&self, _f: EFrequency, _fmt: EFormat, _c: EChannel, _chunksize: i32) -> bool {
        log::debug!(target: "Audio", "Initializing Dummy sound system...");
        log::debug!(target: "Audio", "Sound system initialized");
        true
    }

    fn is_initialized(&self) -> bool {
        true
    }

    fn quit(&self) -> bool {
        true
    }

    fn max_volume(&self) -> i32 {
        0
    }

    fn set_music_volume(&self, _volume: i32) {}

    fn music_volume(&self) -> i32 {
        0
    }

    fn set_sound_volume(&self, _volume: i32, _channel: i32) {}

    fn sound_volume(&self, _channel: i32) -> i32 {
        0
    }

    fn stop_sound(&self, _channel: i32) {}

    fn create_sound(&self) -> Box<dyn Sound> {
        Box::new(DefaultSound)
    }

    fn open_file(&self, _xmi: &[u8], _bank: &Bank) -> bool {
        true
    }

    fn play_music(&self, _song_nb: i32, _loop_song: bool) {}
    fn stop_music(&self) {}
    fn pause_music(&self) {}
    fn resume_music(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_table_matches_sdl_mixer_audio_init() {
        assert_eq!(EFrequency::Default.hz(), 44100);
        assert_eq!(EFrequency::Hz11025.hz(), 11025);
        assert_eq!(EFrequency::Hz22050.hz(), 22050);
        assert_eq!(EFrequency::Hz44100.hz(), 44100);
    }

    #[test]
    fn default_audio_is_silent_and_always_initialized() {
        let a = DefaultAudio::new();
        assert!(a.init(
            EFrequency::Default,
            EFormat::Default,
            EChannel::Default,
            1024
        ));
        assert!(a.is_initialized());
        assert_eq!(a.max_volume(), 0);
        assert_eq!(a.music_volume(), 0);
        assert_eq!(a.sound_volume(-1), 0);
        let mut s = a.create_sound();
        assert!(s.load_sound(&[]));
        s.play(-1, 0);
        a.stop_sound(-1);
        assert!(a.quit());
    }
}
