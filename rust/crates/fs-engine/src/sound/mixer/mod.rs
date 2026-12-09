// SPDX-License-Identifier: GPL-3.0-or-later
//! 純 Rust 混音器，取代 C++ 版的 SDL_mixer 後端（`engine/src/sound/mixer/`）。
//!
//! 結構：
//!
//! | 檔案 | 內容 | C++ 對應 |
//! |---|---|---|
//! | `mod.rs`（本檔） | [`Mixer`]：通道、樣本表、音樂串流、算繪（實作 [`AudioRender`]） | SDL_mixer 的 `mixer.c`、`music.c` |
//! | `mixeraudio.rs` | [`MixerAudio`]：實作 [`crate::sound::audio::Audio`] | `sdlmixeraudio.{h,cpp}` |
//! | `mixersound.rs` | [`MixerSound`]：實作 [`crate::sound::sound::Sound`] | `sdlmixersound.{h,cpp}` |
//! | `voc.rs` | VOC 解碼 | SDL_mixer 的 `load_voc.c` |
//!
//! # 語意
//!
//! 通道與音量的語意照 SDL_mixer 2.x，以 C++ 實際呼叫的函式為準：
//!
//! | SDL_mixer | 這裡 |
//! |---|---|
//! | `Mix_AllocateChannels(16)` | [`NUM_CHANNELS`] 個通道，音量初值 128 |
//! | `Mix_PlayChannel(-1, chunk, loops)` | [`Mixer::play_channel`]：找第一個沒在播的通道；沒有空通道回傳 -1。`loops` 為額外重複次數，負數為無限 |
//! | `Mix_Volume(ch, v)` | [`Mixer::volume`]：`v < 0` 只查詢，大於 128 夾成 128，回傳舊值；`ch` 為 -1 時設定全部並回傳平均 |
//! | `Mix_VolumeChunk` | [`Mixer::volume_chunk`]：樣本音量，回傳舊值；實際增益是 `(通道音量 * 樣本音量 / 128) / 128` |
//! | `Mix_HaltChannel` | [`Mixer::halt_channel`] |
//! | `Mix_HookMusic` + libADLMIDI | 音樂由 `fs-opl` 的 `MusicPlayer` 產生，先寫入緩衝，音效再疊加 |
//!
//! # 與 SDL_mixer 的已知差異
//!
//! - 原版樣本是 5 到 11 kHz 的 8 位元 PCM。SDL_mixer 在載入時用 `SDL_ConvertAudio` 轉成裝置格式；
//!   這裡保留原始樣本，算繪時以線性內插轉成輸出取樣率。兩者的取樣點不逐位元相同。
//! - 輸出是 f32，混音後夾在 -1.0 到 1.0；SDL 用 16 位元整數飽和加法。
//! - 音樂以 `music_rate`（預設 44100 Hz，同 C++ 的 `adl_init(44100)`）合成，輸出取樣率不同時
//!   以線性內插轉換。
//! - `Mix_VolumeMusic` 在 C++ 版沒有作用：音樂經 `Mix_HookMusic` 掛進混音迴圈，繞過了 SDL_mixer
//!   自己的音樂音量。這裡照搬：[`Mixer::volume_music`] 只存取數值，不影響輸出。
//!   [`Mixer::set_music_volume_applied`] 可改成實際套用在音樂輸出上。
//! - 通道、樣本的暫停與淡入淡出（`Mix_Pause`、`Mix_FadeIn*`）C++ 沒用到，不實作。

use std::sync::{Mutex, MutexGuard, PoisonError};

use fs_opl::MusicPlayer;

use crate::sound::AudioRender;

pub mod mixeraudio;
pub mod mixersound;
pub mod voc;

pub use mixeraudio::MixerAudio;
pub use mixersound::MixerSound;
pub use voc::{VocError, VocSample, parse_voc};

/// 通道數，對應 `SdlMixerAudio::init` 的 `Mix_AllocateChannels(16)`。
pub const NUM_CHANNELS: usize = 16;
/// 最大音量，對應 `MIX_MAX_VOLUME`。
pub const MAX_VOLUME: i32 = 128;
/// 音樂預設的合成取樣率，對應 `MIX_DEFAULT_FREQUENCY`。
pub const DEFAULT_MUSIC_RATE: u32 = 44100;

/// 音樂串流一次向 `MusicPlayer` 要的取樣框數（只在需要轉取樣率時使用）。
const MUSIC_CHUNK_FRAMES: usize = 512;

/// 取得混音器的鎖。其他執行緒在持鎖時 panic 不會讓這一邊跟著失敗。
pub(crate) fn lock_mixer(m: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 已載入樣本的代號，對應 `Mix_Chunk*`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkId(usize);

/// 樣本的格式，供檢查用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkInfo {
    /// 取樣率（Hz）。
    pub rate: u32,
    /// 聲道數。
    pub channels: u8,
    /// 取樣框數。
    pub frames: usize,
}

/// 對應 `Mix_Chunk`：樣本資料加自己的音量。
#[derive(Debug)]
struct Chunk {
    /// 8 位元無號 PCM，立體聲時左右交錯。
    data: Vec<u8>,
    rate: u32,
    channels: u8,
    /// `Mix_VolumeChunk` 設定的音量，初值 128。
    volume: i32,
}

impl Chunk {
    fn frames(&self) -> usize {
        self.data.len() / usize::from(self.channels)
    }
}

/// 對應 `struct _Mix_Channel`。
#[derive(Debug, Clone)]
struct Channel {
    chunk: Option<ChunkId>,
    /// 目前讀取位置（樣本取樣框，含小數）。
    pos: f64,
    playing: bool,
    /// 剩餘重複次數；負數為無限。
    looping: i32,
    volume: i32,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            chunk: None,
            pos: 0.0,
            playing: false,
            looping: 0,
            volume: MAX_VOLUME,
        }
    }
}

/// 音樂來源與取樣率轉換狀態。
struct MusicStream {
    player: MusicPlayer,
    /// `player` 的合成取樣率。
    rate: u32,
    /// 轉換用的暫存，立體聲交錯。
    buf: Vec<f32>,
    buf_pos: usize,
    buf_len: usize,
    prev: [f32; 2],
    next: [f32; 2],
    frac: f64,
    /// `player` 已經沒有東西可以產生（曲終或尚未播放）。
    ended: bool,
}

impl MusicStream {
    fn new(player: MusicPlayer, rate: u32) -> MusicStream {
        MusicStream {
            player,
            rate,
            buf: vec![0.0; MUSIC_CHUNK_FRAMES * 2],
            buf_pos: 0,
            buf_len: 0,
            prev: [0.0; 2],
            next: [0.0; 2],
            frac: 1.0,
            ended: false,
        }
    }

    /// 換曲或重新開始時清掉轉換狀態。
    fn reset_stream(&mut self) {
        self.buf_pos = 0;
        self.buf_len = 0;
        self.prev = [0.0; 2];
        self.next = [0.0; 2];
        self.frac = 1.0;
        self.ended = false;
    }

    /// 取下一個取樣框。
    fn pull(&mut self) -> [f32; 2] {
        if self.buf_pos >= self.buf_len {
            let produced = self.player.render_f32(&mut self.buf);
            if produced == 0 {
                self.ended = true;
            }
            self.buf_pos = 0;
            self.buf_len = MUSIC_CHUNK_FRAMES;
        }
        let i = self.buf_pos * 2;
        self.buf_pos += 1;
        [self.buf[i], self.buf[i + 1]]
    }

    /// 以輸出取樣率 `rate` 填入 `stereo`（覆寫）。
    fn render(&mut self, stereo: &mut [f32], rate: u32) {
        if rate == self.rate {
            let produced = self.player.render_f32(stereo);
            if produced == 0 && !stereo.is_empty() {
                self.ended = true;
            }
            return;
        }
        let ratio = f64::from(self.rate) / f64::from(rate);
        for frame in stereo.as_chunks_mut::<2>().0.iter_mut() {
            while self.frac >= 1.0 {
                self.prev = self.next;
                self.next = self.pull();
                self.frac -= 1.0;
            }
            let t = self.frac as f32;
            frame[0] = self.prev[0] + (self.next[0] - self.prev[0]) * t;
            frame[1] = self.prev[1] + (self.next[1] - self.prev[1]) * t;
            self.frac += ratio;
        }
    }
}

/// 混音器。實作 [`AudioRender`]，由平台層的音訊執行緒呼叫 `render`。
///
/// 遊戲執行緒透過 [`MixerAudio`] 與 [`MixerSound`] 操作；兩邊共用 `Arc<Mutex<Mixer>>`。
pub struct Mixer {
    channels: Vec<Channel>,
    /// 樣本表；被釋放的位置為 None，之後的 `add_chunk` 會重用。
    chunks: Vec<Option<Chunk>>,
    music: Option<MusicStream>,
    /// 對應 `sdlmixeraudio.cpp` 的 `is_playing`：為假時不向音樂來源取樣。
    music_active: bool,
    /// `Mix_VolumeMusic` 的值，0 到 128。
    music_volume: i32,
    music_volume_applied: bool,
    /// 算繪用的立體聲暫存，重複使用以避免在音訊執行緒配置記憶體。
    scratch: Vec<f32>,
}

impl std::fmt::Debug for Mixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mixer")
            .field("channels", &self.channels.len())
            .field("chunks", &self.chunks.iter().flatten().count())
            .field("music_active", &self.music_active)
            .field("music_volume", &self.music_volume)
            .finish_non_exhaustive()
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    /// 建立有 [`NUM_CHANNELS`] 個通道的混音器。
    pub fn new() -> Mixer {
        Mixer {
            channels: vec![Channel::new(); NUM_CHANNELS],
            chunks: Vec::new(),
            music: None,
            music_active: false,
            music_volume: MAX_VOLUME,
            music_volume_applied: false,
            scratch: Vec::with_capacity(4096),
        }
    }

    // ---- 通道 ----

    /// 通道數，對應 `Mix_AllocateChannels(-1)`。
    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }

    /// 對應 `Mix_AllocateChannels(n)`：改變通道數。縮小時停掉被移除的通道；新通道的音量為 128。
    pub fn allocate_channels(&mut self, n: usize) -> usize {
        if n < self.channels.len() {
            self.channels.truncate(n);
        } else {
            self.channels.resize(n, Channel::new());
        }
        self.channels.len()
    }

    /// 對應 `Mix_PlayChannel`。回傳實際使用的通道；失敗（沒有樣本、沒有空通道、通道編號超出範圍）回傳 -1。
    pub fn play_channel(&mut self, which: i32, chunk: Option<ChunkId>, loops: i32) -> i32 {
        let Some(id) = chunk else {
            log::debug!(target: "Mixer", "Tried to play a NULL chunk");
            return -1;
        };
        let Some(frames) = self.chunk(id).map(Chunk::frames) else {
            return -1;
        };
        let which = if which == -1 {
            match self.channels.iter().position(|c| !c.playing) {
                Some(i) => i,
                None => {
                    log::debug!(target: "Mixer", "No free channels available");
                    return -1;
                }
            }
        } else {
            match usize::try_from(which) {
                Ok(i) if i < self.channels.len() => i,
                _ => return -1,
            }
        };
        let ch = &mut self.channels[which];
        ch.chunk = Some(id);
        ch.pos = 0.0;
        // 長度為 0 的樣本不會出聲，通道隨即回到空閒（SDL_mixer：`playing = chunk->alen`）。
        ch.playing = frames > 0;
        ch.looping = loops;
        which as i32
    }

    /// 對應 `Mix_HaltChannel`：停止 `which`，-1 為全部。
    pub fn halt_channel(&mut self, which: i32) {
        if which == -1 {
            for ch in &mut self.channels {
                ch.playing = false;
                ch.looping = 0;
            }
        } else if let Ok(i) = usize::try_from(which)
            && let Some(ch) = self.channels.get_mut(i)
        {
            ch.playing = false;
            ch.looping = 0;
        }
    }

    /// 對應 `Mix_Playing`：`which` 為 -1 時回傳正在播放的通道數，否則該通道回傳 0 或 1。
    pub fn playing(&self, which: i32) -> i32 {
        if which == -1 {
            self.channels.iter().filter(|c| c.playing).count() as i32
        } else {
            usize::try_from(which)
                .ok()
                .and_then(|i| self.channels.get(i))
                .map_or(0, |c| i32::from(c.playing))
        }
    }

    /// 對應 `Mix_Volume`。`volume < 0` 只查詢。回傳設定前的音量；`which` 為 -1 時回傳全部通道的平均（整數除法）。
    pub fn volume(&mut self, which: i32, volume: i32) -> i32 {
        if which == -1 {
            let n = self.channels.len() as i32;
            let mut sum = 0;
            for i in 0..self.channels.len() {
                sum += self.volume(i as i32, volume);
            }
            if n == 0 { 0 } else { sum / n }
        } else {
            let Some(ch) = usize::try_from(which)
                .ok()
                .and_then(|i| self.channels.get_mut(i))
            else {
                return 0;
            };
            let prev = ch.volume;
            if volume >= 0 {
                ch.volume = volume.min(MAX_VOLUME);
            }
            prev
        }
    }

    // ---- 樣本 ----

    /// 加入一個解碼好的樣本，初始音量 128。
    pub fn add_chunk(&mut self, sample: VocSample) -> ChunkId {
        let chunk = Chunk {
            data: sample.data,
            rate: sample.rate.max(1),
            channels: sample.channels.clamp(1, 2),
            volume: MAX_VOLUME,
        };
        if let Some(i) = self.chunks.iter().position(Option::is_none) {
            self.chunks[i] = Some(chunk);
            ChunkId(i)
        } else {
            self.chunks.push(Some(chunk));
            ChunkId(self.chunks.len() - 1)
        }
    }

    /// 對應 `Mix_FreeChunk`：先停掉正在播這個樣本的通道，再釋放。
    pub fn free_chunk(&mut self, id: ChunkId) {
        for ch in &mut self.channels {
            if ch.chunk == Some(id) {
                ch.playing = false;
                ch.looping = 0;
                ch.chunk = None;
            }
        }
        if let Some(slot) = self.chunks.get_mut(id.0) {
            *slot = None;
        }
    }

    /// 目前載入的樣本數。
    pub fn chunk_count(&self) -> usize {
        self.chunks.iter().flatten().count()
    }

    /// 目前載入的各樣本的格式。
    pub fn chunk_infos(&self) -> Vec<ChunkInfo> {
        self.chunks
            .iter()
            .flatten()
            .map(|c| ChunkInfo {
                rate: c.rate,
                channels: c.channels,
                frames: c.frames(),
            })
            .collect()
    }

    fn chunk(&self, id: ChunkId) -> Option<&Chunk> {
        self.chunks.get(id.0).and_then(Option::as_ref)
    }

    /// 對應 `Mix_VolumeChunk`。回傳設定前的音量；樣本不存在回傳 -1。`volume < 0` 只查詢。
    pub fn volume_chunk(&mut self, id: Option<ChunkId>, volume: i32) -> i32 {
        let Some(chunk) = id
            .and_then(|i| self.chunks.get_mut(i.0))
            .and_then(Option::as_mut)
        else {
            return -1;
        };
        let prev = chunk.volume;
        if volume >= 0 {
            chunk.volume = volume.min(MAX_VOLUME);
        }
        prev
    }

    // ---- 音樂 ----

    /// 對應 `Mix_VolumeMusic`。`volume < 0` 只查詢，回傳設定前的值。
    /// 預設不影響輸出，見模組說明；[`Mixer::set_music_volume_applied`] 開啟後才會套用。
    pub fn volume_music(&mut self, volume: i32) -> i32 {
        let prev = self.music_volume;
        if volume >= 0 {
            self.music_volume = volume.min(MAX_VOLUME);
            self.sync_music_player_volume();
        }
        prev
    }

    /// 音樂音量是否實際套用在輸出上。預設 false，與 C++ 版相同（`Mix_VolumeMusic` 對 `Mix_HookMusic` 無效）。
    pub fn set_music_volume_applied(&mut self, applied: bool) {
        self.music_volume_applied = applied;
        self.sync_music_player_volume();
    }

    fn sync_music_player_volume(&mut self) {
        let v = if self.music_volume_applied {
            self.music_volume
        } else {
            MAX_VOLUME
        };
        if let Some(ms) = &mut self.music {
            ms.player.set_volume(v as u8);
        }
    }

    /// 換上新開啟的音樂來源（對應 `adl_openFile` 成功）。`rate` 是 `player` 的合成取樣率。
    /// 播放旗標回到停止，與 C++ 的 `is_playing = 0` 相同。
    pub fn set_music(&mut self, player: MusicPlayer, rate: u32) {
        self.music = Some(MusicStream::new(player, rate.max(1)));
        self.music_active = false;
        self.sync_music_player_volume();
    }

    /// 丟掉音樂來源（對應 `adl_close`）。
    pub fn clear_music(&mut self) {
        self.music = None;
        self.music_active = false;
    }

    /// 是否有開啟的音樂檔。
    pub fn has_music(&self) -> bool {
        self.music.is_some()
    }

    /// 對應 `is_playing`。
    pub fn is_music_active(&self) -> bool {
        self.music_active
    }

    /// 對應 `SdlMixerAudio::playMusic`：暫停、設定循環、選曲、繼續。
    pub fn play_music(&mut self, song_nb: i32, loop_song: bool) {
        self.pause_music();
        if let Some(ms) = &mut self.music {
            ms.player.set_loop(loop_song);
            match usize::try_from(song_nb) {
                Ok(n) => {
                    if let Err(e) = ms.player.select_song(n) {
                        log::error!(target: "Mixer", "Cannot select song {song_nb}: {e}");
                    }
                }
                Err(_) => log::error!(target: "Mixer", "Cannot select song {song_nb}"),
            }
            ms.reset_stream();
        }
        self.resume_music();
    }

    /// 對應 `pauseMusic`：`is_playing = 0`。音樂來源停在原處。
    pub fn pause_music(&mut self) {
        self.music_active = false;
    }

    /// 對應 `stopMusic`：與 `pauseMusic` 相同，只清旗標（C++ 的 `Mix_HaltMusic` 被註解掉）。
    pub fn stop_music(&mut self) {
        self.music_active = false;
    }

    /// 對應 `resumeMusic`：`is_playing = 1`。
    /// 曲子開啟或選曲後還沒開始播時，從頭播（libADLMIDI 開檔後就在曲首）。
    pub fn resume_music(&mut self) {
        if let Some(ms) = &mut self.music
            && ms.player.state() == fs_opl::PlayState::Stopped
            && !ms.player.is_finished()
        {
            ms.player.play();
        }
        self.music_active = true;
    }

    // ---- 算繪 ----

    /// 把音樂寫進 `stereo`（覆寫），沒在播時填 0。
    fn mix_music(&mut self, stereo: &mut [f32], rate: u32) {
        stereo.fill(0.0);
        if !self.music_active {
            return;
        }
        let Some(ms) = &mut self.music else {
            return;
        };
        ms.render(stereo, rate);
        if ms.ended {
            // 對應 fs_audio_callback：adl_playFormat 回傳 0 時 is_playing = 0。
            self.music_active = false;
        }
    }

    /// 把所有播放中的通道疊加到 `stereo`。
    fn mix_channels(&mut self, stereo: &mut [f32], rate: u32) {
        for ch in &mut self.channels {
            if !ch.playing {
                continue;
            }
            let Some(chunk) = ch
                .chunk
                .and_then(|id| self.chunks.get(id.0))
                .and_then(Option::as_ref)
            else {
                ch.playing = false;
                continue;
            };
            let n = chunk.frames();
            if n == 0 {
                ch.playing = false;
                continue;
            }
            // 與 SDL_mixer 相同的整數算式：先乘後整除，再交給 SDL_MixAudioFormat 除以 128。
            let vol = (ch.volume * chunk.volume) / MAX_VOLUME;
            let gain = vol as f32 / MAX_VOLUME as f32;
            let step = f64::from(chunk.rate) / f64::from(rate);
            let nf = n as f64;
            let mut pos = ch.pos;
            for frame in stereo.as_chunks_mut::<2>().0.iter_mut() {
                if !wrap_position(ch, &mut pos, nf) {
                    break;
                }
                let i0 = pos as usize;
                let t = (pos - i0 as f64) as f32;
                let i1 = if i0 + 1 < n {
                    Some(i0 + 1)
                } else if ch.looping != 0 {
                    Some(0)
                } else {
                    None
                };
                let (l, r) = if chunk.channels == 1 {
                    let s0 = u8_to_f32(chunk.data[i0]);
                    let s1 = i1.map_or(s0, |j| u8_to_f32(chunk.data[j]));
                    let s = s0 + (s1 - s0) * t;
                    (s, s)
                } else {
                    let l0 = u8_to_f32(chunk.data[i0 * 2]);
                    let r0 = u8_to_f32(chunk.data[i0 * 2 + 1]);
                    let (l1, r1) = i1.map_or((l0, r0), |j| {
                        (
                            u8_to_f32(chunk.data[j * 2]),
                            u8_to_f32(chunk.data[j * 2 + 1]),
                        )
                    });
                    (l0 + (l1 - l0) * t, r0 + (r1 - r0) * t)
                };
                frame[0] += l * gain;
                frame[1] += r * gain;
                pos += step;
            }
            // 這次算繪剛好播完時，通道立刻回到空閒（SDL_mixer 在同一個回呼內處理）。
            wrap_position(ch, &mut pos, nf);
            ch.pos = pos;
        }
    }
}

/// 位置超過樣本結尾時：有剩餘重複次數就回到開頭，否則停止。回傳通道是否仍在播放。
fn wrap_position(ch: &mut Channel, pos: &mut f64, n: f64) -> bool {
    while *pos >= n {
        if ch.looping == 0 {
            ch.playing = false;
            return false;
        }
        if ch.looping > 0 {
            ch.looping -= 1;
        }
        *pos -= n;
    }
    true
}

/// 8 位元無號 PCM 轉 -1.0 到 1.0 附近的浮點數（0x80 為 0）。
fn u8_to_f32(b: u8) -> f32 {
    (f32::from(b) - 128.0) / 128.0
}

impl AudioRender for Mixer {
    fn render(&mut self, out: &mut [f32], channels: usize, sample_rate: u32) {
        out.fill(0.0);
        if channels == 0 || sample_rate == 0 {
            return;
        }
        let frames = out.len() / channels;
        if frames == 0 {
            return;
        }
        let mut stereo = std::mem::take(&mut self.scratch);
        stereo.clear();
        stereo.resize(frames * 2, 0.0);
        self.mix_music(&mut stereo, sample_rate);
        self.mix_channels(&mut stereo, sample_rate);
        for (dst, src) in out
            .chunks_exact_mut(channels)
            .zip(stereo.as_chunks::<2>().0.iter())
        {
            let l = src[0].clamp(-1.0, 1.0);
            let r = src[1].clamp(-1.0, 1.0);
            match channels {
                1 => dst[0] = (l + r) * 0.5,
                _ => {
                    dst[0] = l;
                    dst[1] = r;
                }
            }
        }
        self.scratch = stereo;
    }
}

#[cfg(test)]
mod tests;
