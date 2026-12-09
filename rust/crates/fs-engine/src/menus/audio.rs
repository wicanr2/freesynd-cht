// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單框架需要的音效動作。
//!
//! C++ 的選單直接呼叫單例 `g_SoundMgr`、`g_MusicMgr`。Rust 版的 `SoundManager`、`MusicManager` 在 `sound` 模組，
//! 由 game 層的狀態 `G` 持有（ADR 0005）。框架只需要其中幾個動作，所以定義成 [`MenuAudio`]，
//! 由 `G` 實作並委派給真正的 Manager；框架的泛用函式以 `G: MenuAudio` 取得。
//!
//! 樣本庫、樣本編號、曲目編號都指向 `sound` 模組的定義；這裡只留選單框架慣用的別名。

use crate::sound::{InGameSample, MusicSong};

/// 樣本庫，對應 C++ `SampleType`。即 [`crate::sound::SampleType`]。
pub use crate::sound::SampleType;

/// 不播音效，對應 C++ `kNoSound`。即 [`crate::sound::NO_SOUND`]。
pub use crate::sound::NO_SOUND;

/// 選單上升音效，對應 C++ `InGameSample::MENU_UP`（[`InGameSample::MenuUp`]）。
pub const MENU_UP: usize = InGameSample::MenuUp as i32 as usize;
/// 切換選單音效，對應 C++ `InGameSample::MENU_CHANGE`（[`InGameSample::MenuChange`]）。轉場 FLI 的第 1 格播放。
pub const MENU_CHANGE: usize = InGameSample::MenuChange as i32 as usize;

/// 曲目編號，數值同 C++ `MusicManager::MusicSong`（[`MusicSong`] 的判別值）。
pub type MusicSongId = i32;
/// 對應 `kMusicSongNoSong`。
pub const MUSIC_SONG_NO_SONG: MusicSongId = MusicSong::NoSong as i32;
/// 對應 `kMusicSongIntro`。
pub const MUSIC_SONG_INTRO: MusicSongId = MusicSong::Intro as i32;
/// 對應 `kMusicSongAssassinate`。
pub const MUSIC_SONG_ASSASSINATE: MusicSongId = MusicSong::Assassinate as i32;
/// 對應 `kMusicSongDanger`。
pub const MUSIC_SONG_DANGER: MusicSongId = MusicSong::Danger as i32;
/// 對應 `kMusicSongGameCompleted`。
pub const MUSIC_SONG_GAME_COMPLETED: MusicSongId = MusicSong::GameCompleted as i32;
/// 對應 `kMusicSongMissionFailed`。
pub const MUSIC_SONG_MISSION_FAILED: MusicSongId = MusicSong::MissionFailed as i32;
/// 對應 `kMusicSongMissionCompleted`。
pub const MUSIC_SONG_MISSION_COMPLETED: MusicSongId = MusicSong::MissionCompleted as i32;

/// 曲目編號轉回 [`MusicSong`]；不認得的值為 [`MusicSong::NoSong`]。
pub fn music_song_from_id(id: MusicSongId) -> MusicSong {
    match id {
        0 => MusicSong::Intro,
        1 => MusicSong::Assassinate,
        2 => MusicSong::Danger,
        3 => MusicSong::GameCompleted,
        4 => MusicSong::MissionFailed,
        5 => MusicSong::MissionCompleted,
        _ => MusicSong::NoSong,
    }
}

/// 選單框架用到的音效與音樂動作。每個函式對應的 C++ 呼叫寫在說明裡。
pub trait MenuAudio {
    /// `g_SoundMgr.play(sample, channel)`。
    fn play_sample(&mut self, sample: usize, channel: i32);
    /// `g_SoundMgr.playIntro(sample, channel)`。
    fn play_intro_sample(&mut self, sample: usize, channel: i32);
    /// `g_SoundMgr.stop()`：停止所有聲道。
    fn stop_samples(&mut self);
    /// `g_SoundMgr.toggleSound()`。
    fn toggle_sound(&mut self);
    /// `g_SoundMgr.increaseVolume()`。
    fn increase_sound_volume(&mut self);
    /// `g_SoundMgr.decreaseVolume()`。
    fn decrease_sound_volume(&mut self);
    /// `g_SoundMgr.getVolume()`；結束程式時寫回 `user.conf`。
    fn sound_volume(&self) -> i32;
    /// `g_MusicMgr.playSong(song)`。
    fn play_song(&mut self, song: MusicSongId);
    /// `g_MusicMgr.stopCurrentSong()`。
    fn stop_song(&mut self);
    /// `g_MusicMgr.toggleMusic()`。
    fn toggle_music(&mut self);
    /// `g_MusicMgr.increaseVolume()`。
    fn increase_music_volume(&mut self);
    /// `g_MusicMgr.decreaseVolume()`。
    fn decrease_music_volume(&mut self);
}

/// 不出聲的實作，給不需要音效的測試與工具。
#[derive(Debug, Default, Clone, Copy)]
pub struct NullAudio;

impl MenuAudio for NullAudio {
    fn play_sample(&mut self, _sample: usize, _channel: i32) {}
    fn play_intro_sample(&mut self, _sample: usize, _channel: i32) {}
    fn stop_samples(&mut self) {}
    fn toggle_sound(&mut self) {}
    fn increase_sound_volume(&mut self) {}
    fn decrease_sound_volume(&mut self) {}
    fn sound_volume(&self) -> i32 {
        0
    }
    fn play_song(&mut self, _song: MusicSongId) {}
    fn stop_song(&mut self) {}
    fn toggle_music(&mut self) {}
    fn increase_music_volume(&mut self) {}
    fn decrease_music_volume(&mut self) {}
}
