// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/src/sound/mixer/sdlmixeraudio.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/sound/mixer/sdlmixeraudio.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! `SdlMixerAudio` 在 Rust 對應 [`MixerAudio`]。C++ 的 `init` 開啟 SDL 音訊裝置、`Mix_HookMusic`
//! 掛上 libADLMIDI；Rust 版的裝置由平台層（`fs-platform` 的 cpal）開啟，`init` 只配置通道並標記為已初始化，
//! 音樂改由 `fs-opl` 的 `MusicPlayer` 產生。
//!
//! 與 C++ 的差異：
//!
//! - `openFile` 失敗時，C++ 呼叫 `SDL_CloseAudio()` 與 `adl_close()`，等於把整個音訊關掉，
//!   之後 `pMidiPlayer` 還成為懸空指標。Rust 只丟掉音樂來源，音效不受影響。
//! - 沒有 `SAMPLE.OPL` 內建的 bank 19：音色庫由呼叫端以 `Bank` 傳入，見 [`Audio::open_file`]。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use fs_opl::{Bank, MusicPlayer};

use crate::sound::SharedAudio;
use crate::sound::audio::{Audio, EChannel, EFormat, EFrequency};
use crate::sound::sound::Sound;

use super::{DEFAULT_MUSIC_RATE, MAX_VOLUME, Mixer, MixerSound, NUM_CHANNELS, lock_mixer};

/// 混音器後端的 `Audio`，對應 `SdlMixerAudio`。
///
/// 使用方式：
///
/// ```ignore
/// let audio = Arc::new(MixerAudio::new());
/// audio.init(EFrequency::Default, EFormat::Default, EChannel::Default, 1024);
/// // 平台層拿 audio.shared() 當音訊回呼的來源。
/// // SoundManager／MusicManager 拿 audio 當 AudioRef。
/// ```
pub struct MixerAudio {
    mixer: Arc<Mutex<Mixer>>,
    /// 對應 `initialized_`。
    initialized: AtomicBool,
    /// 音樂的合成取樣率，`init` 依 `EFrequency` 設定。
    music_rate: AtomicU32,
}

impl std::fmt::Debug for MixerAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MixerAudio")
            .field("initialized", &self.initialized.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Default for MixerAudio {
    fn default() -> Self {
        Self::new()
    }
}

impl MixerAudio {
    /// 建立尚未初始化的實例（`initialized_ = false`）。
    pub fn new() -> MixerAudio {
        MixerAudio {
            mixer: Arc::new(Mutex::new(Mixer::new())),
            initialized: AtomicBool::new(false),
            music_rate: AtomicU32::new(DEFAULT_MUSIC_RATE),
        }
    }

    /// 給平台層音訊回呼用的來源。與 `MixerAudio` 共用同一個 [`Mixer`]。
    pub fn shared(&self) -> SharedAudio {
        self.mixer.clone()
    }

    /// 底層混音器，供測試與進階用途。
    pub fn mixer(&self) -> &Arc<Mutex<Mixer>> {
        &self.mixer
    }

    /// 音樂音量是否實際套用在輸出上。預設 false，與 C++ 版相同，見 [`Mixer::set_music_volume_applied`]。
    pub fn set_music_volume_applied(&self, applied: bool) {
        lock_mixer(&self.mixer).set_music_volume_applied(applied);
    }
}

impl Audio for MixerAudio {
    fn init(
        &self,
        frequency: EFrequency,
        _format: EFormat,
        _channels: EChannel,
        _chunksize: i32,
    ) -> bool {
        log::debug!(target: "SdlMixerAudio", "Initializing sound system with the Rust mixer...");
        if self.initialized.load(Ordering::Acquire) {
            log::error!(target: "SdlMixerAudio", "SDL Mixer has already been initialized.");
            return true;
        }
        self.music_rate.store(frequency.hz(), Ordering::Release);
        lock_mixer(&self.mixer).allocate_channels(NUM_CHANNELS);
        log::debug!(target: "Audio", "Sound system initialized");
        self.initialized.store(true, Ordering::Release);
        true
    }

    fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    /// 停止音樂與所有通道，標記為未初始化。尚未初始化時回傳 false。
    fn quit(&self) -> bool {
        if !self.initialized.load(Ordering::Acquire) {
            return false;
        }
        {
            let mut m = lock_mixer(&self.mixer);
            m.stop_music();
            m.halt_channel(-1);
            m.clear_music();
        }
        self.initialized.store(false, Ordering::Release);
        true
    }

    fn max_volume(&self) -> i32 {
        MAX_VOLUME
    }

    fn set_music_volume(&self, volume: i32) {
        if self.is_initialized() {
            lock_mixer(&self.mixer).volume_music(volume);
        }
    }

    /// 未初始化時回傳 -1。
    fn music_volume(&self) -> i32 {
        if self.is_initialized() {
            lock_mixer(&self.mixer).volume_music(-1)
        } else {
            -1
        }
    }

    fn set_sound_volume(&self, volume: i32, channel: i32) {
        if self.is_initialized() {
            lock_mixer(&self.mixer).volume(channel, volume);
        }
    }

    /// 未初始化時回傳 -1。
    fn sound_volume(&self, channel: i32) -> i32 {
        if self.is_initialized() {
            lock_mixer(&self.mixer).volume(channel, -1)
        } else {
            -1
        }
    }

    fn stop_sound(&self, channel: i32) {
        if self.is_initialized() {
            lock_mixer(&self.mixer).halt_channel(channel);
        }
    }

    fn create_sound(&self) -> Box<dyn Sound> {
        Box::new(MixerSound::new(self.mixer.clone()))
    }

    fn open_file(&self, xmi: &[u8], bank: &Bank) -> bool {
        let rate = self.music_rate.load(Ordering::Acquire);
        // 解析與建立晶片在鎖外做，鎖只在換上來源時持有。
        let mut player = MusicPlayer::new(rate);
        match player.open(xmi, bank) {
            Ok(()) => {
                lock_mixer(&self.mixer).set_music(player, rate);
                true
            }
            Err(e) => {
                log::error!(target: "SdlMixerAudio", "Couldn't open music file: {e}");
                lock_mixer(&self.mixer).clear_music();
                false
            }
        }
    }

    fn play_music(&self, song_nb: i32, loop_song: bool) {
        lock_mixer(&self.mixer).play_music(song_nb, loop_song);
    }

    fn stop_music(&self) {
        lock_mixer(&self.mixer).stop_music();
    }

    fn pause_music(&self) {
        lock_mixer(&self.mixer).pause_music();
    }

    fn resume_music(&self) {
        lock_mixer(&self.mixer).resume_music();
    }
}
