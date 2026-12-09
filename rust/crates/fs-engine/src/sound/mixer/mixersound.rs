// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/src/sound/mixer/sdlmixersound.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/sound/mixer/sdlmixersound.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! `SdlMixerSound` 在 Rust 對應 [`MixerSound`]：持有 [`Mixer`] 內一個樣本的代號。
//! `Mix_Chunk*` 換成 [`ChunkId`]，`Mix_LoadWAV_RW` 換成 [`parse_voc`] 加 [`Mixer::add_chunk`]。

use std::sync::{Arc, Mutex};

use crate::sound::sound::Sound;

use super::{ChunkId, Mixer, lock_mixer, parse_voc};

/// 混音器後端的樣本，對應 `SdlMixerSound`。
pub struct MixerSound {
    mixer: Arc<Mutex<Mixer>>,
    /// 對應 `sound_data_`；尚未載入或載入失敗時為 None。
    chunk: Option<ChunkId>,
}

impl std::fmt::Debug for MixerSound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MixerSound")
            .field("chunk", &self.chunk)
            .finish_non_exhaustive()
    }
}

impl MixerSound {
    /// 建立還沒載入資料的樣本。
    pub fn new(mixer: Arc<Mutex<Mixer>>) -> MixerSound {
        MixerSound { mixer, chunk: None }
    }

    /// 是否已載入樣本資料。
    pub fn is_loaded(&self) -> bool {
        self.chunk.is_some()
    }
}

impl Drop for MixerSound {
    /// 對應 `~SdlMixerSound` 的 `Mix_FreeChunk`。
    fn drop(&mut self) {
        if let Some(id) = self.chunk.take() {
            lock_mixer(&self.mixer).free_chunk(id);
        }
    }
}

impl Sound for MixerSound {
    /// 播放。沒有載入資料或沒有空通道時記錄錯誤（C++ 的 `Mix_PlayChannel` 回傳負值時同樣記錄）。
    fn play(&self, channel: i32, loops: i32) {
        let ret = lock_mixer(&self.mixer).play_channel(channel, self.chunk, loops);
        if ret < 0 {
            log::error!(target: "SdlMixerSound", "Failed to play sound on channel {channel}.");
        }
    }

    fn stop(&self, channel: i32) {
        lock_mixer(&self.mixer).halt_channel(channel);
    }

    /// 設定樣本音量，對應 `Mix_VolumeChunk`；樣本沒載入時回傳 false。
    fn set_volume(&mut self, volume: i32) -> bool {
        let ret = lock_mixer(&self.mixer).volume_chunk(self.chunk, volume);
        if ret < 0 {
            log::error!(target: "SdlMixerSound", "Failed setting volume on Sound.");
            return false;
        }
        true
    }

    /// 從原版資源的位元組（完整 VOC 檔）載入。已有資料時換成新的，舊的釋放。
    fn load_sound(&mut self, sound_data: &[u8]) -> bool {
        // 解碼在鎖外做，鎖只在加入樣本時持有。
        let sample = match parse_voc(sound_data) {
            Ok(s) => s,
            Err(e) => {
                log::error!(target: "SdlMixerSound", "Failed loading sound from SDL_RW buffer: {e}");
                return false;
            }
        };
        let mut mixer = lock_mixer(&self.mixer);
        let new_id = mixer.add_chunk(sample);
        if let Some(old) = self.chunk.replace(new_id) {
            mixer.free_chunk(old);
        }
        true
    }
}
