// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單框架需要的音效動作。
//!
//! C++ 的選單直接呼叫單例 `g_SoundMgr`、`g_MusicMgr`。Rust 版的 `SoundManager`、`MusicManager` 在 `sound` 模組，
//! 由 game 層的狀態 `G` 持有（ADR 0005）。框架只需要其中幾個動作，所以定義成 [`MenuAudio`]，
//! 由 `G` 實作並委派給真正的 Manager；框架的泛用函式以 `G: MenuAudio` 取得。
//!
//! 數值常數（樣本編號、曲目編號）與 C++ 相同。`sound` 模組移植完成後，曲目可改用那邊的列舉，
//! 這裡的常數只是數值對照。

/// 樣本庫，對應 C++ `SampleType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SampleType {
    /// 片頭樣本（`ISNDS-0`、`ISNDS-1`），`SoundManager::playIntro`。
    Intro,
    /// 遊戲樣本（`SOUND-0`、`SOUND-1`），`SoundManager::play`。
    Game,
}

/// 不播音效，對應 C++ `kNoSound`。
pub const NO_SOUND: usize = 9999;

/// 選單上升音效，對應 C++ `InGameSample::MENU_UP`。
pub const MENU_UP: usize = 20;
/// 切換選單音效，對應 C++ `InGameSample::MENU_CHANGE`。轉場 FLI 的第 1 格播放。
pub const MENU_CHANGE: usize = 21;

/// 曲目編號，數值同 C++ `MusicManager::MusicSong`。
pub type MusicSongId = i32;
/// 對應 `kMusicSongNoSong`。
pub const MUSIC_SONG_NO_SONG: MusicSongId = -1;
/// 對應 `kMusicSongIntro`。
pub const MUSIC_SONG_INTRO: MusicSongId = 0;
/// 對應 `kMusicSongAssassinate`。
pub const MUSIC_SONG_ASSASSINATE: MusicSongId = 1;
/// 對應 `kMusicSongDanger`。
pub const MUSIC_SONG_DANGER: MusicSongId = 2;
/// 對應 `kMusicSongGameCompleted`。
pub const MUSIC_SONG_GAME_COMPLETED: MusicSongId = 3;
/// 對應 `kMusicSongMissionFailed`。
pub const MUSIC_SONG_MISSION_FAILED: MusicSongId = 4;
/// 對應 `kMusicSongMissionCompleted`。
pub const MUSIC_SONG_MISSION_COMPLETED: MusicSongId = 5;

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
