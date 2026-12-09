// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/sound/musicmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/sound/musicmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 管理遊戲音樂。C++ 的 `MusicManager` 是單例（`g_MusicMgr`），Rust 版是一般結構，由 game 層持有；
//! `Audio*` 改成 [`AudioRef`]。檔案路徑原本由靜態的 `fs_utl::File` 提供，Rust 版由
//! [`MusicManager::play_song`] 的參數傳入 [`FilePaths`]。
//!
//! 與 C++ 的差異（登記在 known-differences）：
//!
//! - 音色庫：C++ 的 libADLMIDI 內建 bank 19，Rust 的 `fs-opl` 讀玩家的 `SAMPLE.OPL`，在第一次
//!   `play_song` 時載入並快取。讀不到時記錄錯誤、不播音樂。
//! - `adl_openFile` 失敗時 C++ 會關掉整個音訊（見 `MixerAudio` 的說明），Rust 只是這首沒有聲音。
//!
//! 照搬的 C++ 行為：
//!
//! - `currentFile_` 從不被更新（永遠是 `kMusicFileNoFile`），所以每次 `playSong` 都重新開檔。
//! - `increaseVolume` 等音量函式沒有檢查 `disabled_`，只檢查音訊是否初始化。
//! - `Audio::setMusicVolume` 在 C++ 版對播放中的音樂沒有作用（見 `crate::sound::mixer` 的說明）。

use fs_opl::{Bank, ChipMode};
use fs_utils::io::file::FilePaths;

use crate::sound::audio::AudioRef;

/// 音樂使用的檔案，對應 `MusicManager::MusicFile`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicFile {
    /// `kMusicFileIntro`
    Intro,
    /// `kMusicFileGame`
    Game,
    /// `kMusicFileNoFile`
    NoFile,
}

/// 遊戲中的曲目，對應 `MusicManager::MusicSong`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum MusicSong {
    Intro,
    Assassinate,
    Danger,
    GameCompleted,
    MissionFailed,
    MissionCompleted,
    /// `kMusicSongNoSong`
    NoSong = -1,
}

/// 玩家的音色庫檔名（libADLMIDI 內建的 bank 19 對應的原版檔案）。
const BANK_FILE: &str = "SAMPLE.OPL";

/// 音樂管理器。
pub struct MusicManager {
    /// 目前載入的檔案。照 C++，從不更新。
    current_file: MusicFile,
    /// 靜音前的音量，-1 表示目前沒有靜音。
    volume_before_mute: i32,
    disabled: bool,
    audio: Option<AudioRef>,
    /// `SAMPLE.OPL` 的解析結果，第一次播放時載入。
    bank: Option<Bank>,
}

impl std::fmt::Debug for MusicManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicManager")
            .field("current_file", &self.current_file)
            .field("volume_before_mute", &self.volume_before_mute)
            .field("disabled", &self.disabled)
            .field("has_audio", &self.audio.is_some())
            .field("bank_loaded", &self.bank.is_some())
            .finish()
    }
}

impl Default for MusicManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicManager {
    pub fn new() -> MusicManager {
        // -1 means music is not mute
        // other value stores music volume before mute
        MusicManager {
            current_file: MusicFile::NoFile,
            volume_before_mute: -1,
            disabled: false,
            audio: None,
            bank: None,
        }
    }

    fn is_audio_initialized(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.is_initialized())
    }

    /// 設定音訊來源。`disabled` 為真時 `play_song` 不做事。
    pub fn initialize(&mut self, disabled: bool, audio: AudioRef) {
        log::debug!(target: "MusicManager", "Initialize MusicManager...");
        self.audio = Some(audio);
        self.disabled = disabled;
        if self.disabled {
            log::info!(target: "MusicManager", "Music will be disabled");
        }
        // If audio has not been initialized -> do nothing
        if !self.is_audio_initialized() {
            return;
        }
        log::debug!(target: "MusicManager", "Music initialized");
    }

    /// 載入並快取音色庫。
    fn ensure_bank(&mut self, paths: &FilePaths) -> bool {
        if self.bank.is_some() {
            return true;
        }
        let bytes = match paths.load_original_file_to_mem(BANK_FILE) {
            Ok(b) => b,
            Err(e) => {
                log::error!(target: "MusicManager", "Cannot read {BANK_FILE}: {e}");
                return false;
            }
        };
        match Bank::parse(&bytes, ChipMode::Opl3) {
            Ok(bank) => {
                self.bank = Some(bank);
                true
            }
            Err(e) => {
                log::error!(target: "MusicManager", "Cannot parse {BANK_FILE}: {e}");
                false
            }
        }
    }

    /// 播放 `song`；`loop_for_ever` 為真時循環。
    ///
    /// 片頭曲用 `intro.xmi`，其餘用 `syngame.xmi`；檔名先試小寫再試大寫。
    pub fn play_song(&mut self, paths: &FilePaths, song: MusicSong, loop_for_ever: bool) {
        if self.disabled {
            return;
        }
        let file_to_open = if song == MusicSong::Intro {
            MusicFile::Intro
        } else {
            MusicFile::Game
        };
        let xmi_name = if song == MusicSong::Intro {
            "intro.xmi"
        } else {
            "syngame.xmi"
        };
        let Some(audio) = self.audio.clone() else {
            return;
        };

        // 照 C++：currentFile_ 從不更新，條件恆為真，每次都重新開檔。
        if self.current_file != file_to_open {
            // Try lowercase first, then uppercase if that fails.
            let mut full = paths.get_original_data_full_path(xmi_name, false);
            if !full.exists() {
                full = paths.get_original_data_full_path(xmi_name, true);
            }
            let opened = self.ensure_bank(paths)
                && match std::fs::read(&full) {
                    Ok(xmi) => self
                        .bank
                        .as_ref()
                        .is_some_and(|bank| audio.open_file(&xmi, bank)),
                    Err(e) => {
                        log::error!(target: "MusicManager", "Cannot read {}: {e}", full.display());
                        false
                    }
                };
            if !opened {
                log::error!(target: "MusicManager", "Cannot open file {}", full.display());
                return;
            }
        }

        let song_nb = match song {
            MusicSong::Intro => 0,
            MusicSong::Assassinate => 0,
            MusicSong::Danger => 1,
            MusicSong::GameCompleted => 2,
            MusicSong::MissionCompleted => 4,
            MusicSong::MissionFailed => 3,
            MusicSong::NoSong => 0,
        };

        audio.play_music(song_nb, loop_for_ever);
    }

    /// 停止目前的曲子。
    pub fn stop_current_song(&mut self) {
        if let Some(audio) = &self.audio {
            audio.stop_music();
        }
    }

    /// 暫停。
    pub fn pause(&mut self) {
        if let Some(audio) = &self.audio {
            audio.pause_music();
        }
    }

    /// 繼續。
    pub fn resume(&mut self) {
        if let Some(audio) = &self.audio {
            audio.resume_music();
        }
    }

    /// 設定音樂音量。
    pub fn set_volume(&mut self, volume: i32) {
        if self.is_audio_initialized()
            && let Some(audio) = &self.audio
        {
            audio.set_music_volume(volume);
        }
    }

    /// 目前音樂音量；音訊未初始化時回傳 0。
    pub fn volume(&self) -> i32 {
        if self.is_audio_initialized()
            && let Some(audio) = &self.audio
        {
            audio.music_volume()
        } else {
            0
        }
    }

    fn max_volume(&self) -> i32 {
        self.audio.as_ref().map_or(0, |a| a.max_volume())
    }

    /// 音量增加 `percentage`（0 到 100，預設 10）個百分比，上限為最大音量。回傳新音量。
    pub fn increase_volume(&mut self, percentage: i32) -> i32 {
        let incr = percentage * self.max_volume() / 100;
        self.set_volume(self.volume() + incr);
        self.volume()
    }

    /// 音量減少 `percentage` 個百分比，下限為 0。回傳新音量。
    pub fn decrease_volume(&mut self, percentage: i32) -> i32 {
        let decr = percentage * self.max_volume() / 100;
        if decr > self.volume() {
            self.set_volume(0);
        } else {
            self.set_volume(self.volume() - decr);
        }
        self.volume()
    }

    /// 開關音樂。`volume_before_mute` 為 -1 時記下音量並設為 0，否則還原。
    pub fn toggle_music(&mut self) {
        if self.is_audio_initialized()
            && let Some(audio) = &self.audio
        {
            if self.volume_before_mute == -1 {
                self.volume_before_mute = audio.music_volume();
                log::debug!(
                    target: "MusicManager",
                    "Turning music off (volume before was {})",
                    self.volume_before_mute
                );
                audio.set_music_volume(0);
            } else {
                log::debug!(
                    target: "MusicManager",
                    "Turning music on (volume is {})",
                    self.volume_before_mute
                );
                audio.set_music_volume(self.volume_before_mute);
                self.volume_before_mute = -1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fs_utils::testdata::synd_data_dir;

    use super::*;
    use crate::sound::AudioRender;
    use crate::sound::audio::{Audio, EChannel, EFormat, EFrequency};
    use crate::sound::mixer::{MixerAudio, lock_mixer};
    use crate::sound::test_util::{FakeAudio, synthetic_gtl, synthetic_xmi, temp_dir};

    /// 合成的原版資料夾：intro.xmi、syngame.xmi 與 SAMPLE.OPL。`upper` 為真時用大寫檔名。
    fn data_dir(name: &str, upper: bool) -> FilePaths {
        let dir = temp_dir(name);
        let put = |file: &str, bytes: Vec<u8>| {
            let file = if upper {
                file.to_ascii_uppercase()
            } else {
                file.to_string()
            };
            std::fs::write(dir.join(file), bytes).unwrap();
        };
        put("intro.xmi", synthetic_xmi());
        put("syngame.xmi", synthetic_xmi());
        put("SAMPLE.OPL", synthetic_gtl());
        FilePaths::new(".", dir, ".", ".")
    }

    fn fake(initialized: bool) -> (Arc<FakeAudio>, AudioRef) {
        let f = Arc::new(FakeAudio::new(initialized));
        let r: AudioRef = f.clone();
        (f, r)
    }

    #[test]
    fn song_numbers_and_files_follow_cpp_switch() {
        let paths = data_dir("mm-songs", false);
        let (f, audio) = fake(true);
        let mut mm = MusicManager::new();
        mm.initialize(false, audio);
        // (曲目, 檔案內曲號, 是否循環)
        let table = [
            (MusicSong::Intro, 0, false),
            (MusicSong::Assassinate, 0, true),
            (MusicSong::Danger, 1, false),
            (MusicSong::GameCompleted, 2, false),
            (MusicSong::MissionFailed, 3, true),
            (MusicSong::MissionCompleted, 4, false),
            (MusicSong::NoSong, 0, false),
        ];
        for (song, nb, looping) in table {
            f.clear_log();
            mm.play_song(&paths, song, looping);
            let log = f.log();
            assert_eq!(log.len(), 2, "{song:?}：{log:?}");
            assert!(log[0].starts_with("open_file"), "{song:?}：{log:?}");
            assert_eq!(log[1], format!("play_music {nb} {looping}"), "{song:?}");
        }
    }

    #[test]
    fn reopens_the_file_on_every_play_like_cpp() {
        // C++ 的 currentFile_ 從不更新，所以每次 playSong 都會 openFile。
        let paths = data_dir("mm-reopen", false);
        let (f, audio) = fake(true);
        let mut mm = MusicManager::new();
        mm.initialize(false, audio);
        mm.play_song(&paths, MusicSong::Danger, false);
        mm.play_song(&paths, MusicSong::Danger, false);
        mm.play_song(&paths, MusicSong::Danger, false);
        assert_eq!(f.state.lock().unwrap().opened_xmi_sizes.len(), 3);
    }

    #[test]
    fn file_name_lookup_tries_lowercase_then_uppercase() {
        for upper in [false, true] {
            let paths = data_dir(if upper { "mm-upper" } else { "mm-lower" }, upper);
            let (f, audio) = fake(true);
            let mut mm = MusicManager::new();
            mm.initialize(false, audio);
            mm.play_song(&paths, MusicSong::Intro, false);
            assert_eq!(f.log().len(), 2, "upper = {upper}：{:?}", f.log());
            assert_eq!(
                f.state.lock().unwrap().opened_xmi_sizes,
                [synthetic_xmi().len()]
            );
        }
    }

    #[test]
    fn intro_uses_intro_xmi_and_others_use_syngame_xmi() {
        let dir = temp_dir("mm-which");
        std::fs::write(dir.join("intro.xmi"), synthetic_xmi()).unwrap();
        // syngame.xmi 刻意做得和 intro.xmi 長度不同：多一個無意義的結尾位元組
        let mut other = synthetic_xmi();
        other.extend_from_slice(&[0, 0]);
        std::fs::write(dir.join("syngame.xmi"), &other).unwrap();
        std::fs::write(dir.join("SAMPLE.OPL"), synthetic_gtl()).unwrap();
        let paths = FilePaths::new(".", &dir, ".", ".");
        let (f, audio) = fake(true);
        let mut mm = MusicManager::new();
        mm.initialize(false, audio);
        mm.play_song(&paths, MusicSong::Intro, false);
        mm.play_song(&paths, MusicSong::Danger, false);
        assert_eq!(
            f.state.lock().unwrap().opened_xmi_sizes,
            [synthetic_xmi().len(), other.len()]
        );
    }

    #[test]
    fn disabled_manager_plays_nothing_but_transport_calls_pass_through() {
        let paths = data_dir("mm-disabled", false);
        let (f, audio) = fake(true);
        let mut mm = MusicManager::new();
        mm.initialize(true, audio);
        mm.play_song(&paths, MusicSong::Intro, true);
        assert!(f.log().is_empty());
        // C++ 的 stop／pause／resume 沒有檢查 disabled_
        mm.stop_current_song();
        mm.pause();
        mm.resume();
        assert_eq!(f.log(), ["stop_music", "pause_music", "resume_music"]);
    }

    #[test]
    fn missing_or_bad_files_do_not_start_music() {
        let (f, audio) = fake(true);
        let mut mm = MusicManager::new();
        mm.initialize(false, audio);
        // 沒有 XMI
        let empty = FilePaths::new(".", temp_dir("mm-empty"), ".", ".");
        mm.play_song(&empty, MusicSong::Intro, false);
        // 有 XMI 沒有音色庫
        let dir = temp_dir("mm-nobank");
        std::fs::write(dir.join("intro.xmi"), synthetic_xmi()).unwrap();
        let no_bank = FilePaths::new(".", &dir, ".", ".");
        mm.play_song(&no_bank, MusicSong::Intro, false);
        // 音色庫壞掉
        std::fs::write(dir.join("SAMPLE.OPL"), b"xx").unwrap();
        mm.play_song(&no_bank, MusicSong::Intro, false);
        assert!(f.log().is_empty(), "{:?}", f.log());
        // audio.open_file 失敗：不呼叫 play_music
        let paths = data_dir("mm-openfail", false);
        f.state.lock().unwrap().open_file_result = false;
        mm.play_song(&paths, MusicSong::Intro, false);
        assert_eq!(f.log().len(), 1);
        assert!(f.log()[0].starts_with("open_file"));
        // 沒有 initialize 的管理器也安全
        let mut bare = MusicManager::new();
        bare.play_song(&paths, MusicSong::Intro, false);
        bare.stop_current_song();
        bare.pause();
        bare.resume();
        bare.toggle_music();
        assert_eq!(bare.volume(), 0);
        assert_eq!(bare.increase_volume(10), 0);
    }

    #[test]
    fn volume_functions_follow_cpp() {
        let (f, audio) = fake(true);
        f.state.lock().unwrap().music_volume = 100;
        let mut mm = MusicManager::new();
        mm.initialize(false, audio);
        assert_eq!(mm.volume(), 100);
        assert_eq!(mm.increase_volume(10), 112);
        assert_eq!(mm.increase_volume(20), 128, "上限為最大音量");
        assert_eq!(mm.decrease_volume(50), 64);
        assert_eq!(mm.decrease_volume(100), 0, "減量大於目前音量時歸零");
        mm.set_volume(50);
        mm.toggle_music();
        assert_eq!(mm.volume(), 0);
        mm.toggle_music();
        assert_eq!(mm.volume(), 50);
    }

    #[test]
    fn uninitialized_audio_ignores_volume_calls() {
        let (f, audio) = fake(false);
        let mut mm = MusicManager::new();
        mm.initialize(false, audio);
        mm.set_volume(10);
        mm.toggle_music();
        assert_eq!(mm.volume(), 0);
        assert!(f.log().is_empty());
    }

    #[test]
    fn plays_synthetic_music_through_the_mixer() {
        let paths = data_dir("mm-mixer", false);
        let audio = Arc::new(MixerAudio::new());
        audio.init(
            EFrequency::Default,
            EFormat::Default,
            EChannel::Default,
            1024,
        );
        let mut mm = MusicManager::new();
        mm.initialize(false, audio.clone());
        mm.play_song(&paths, MusicSong::Assassinate, true);
        let mut buf = vec![0.0f32; 2 * 4410];
        lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        assert!(buf.iter().any(|&s| s.abs() > 0.005));
        // 暫停與繼續
        mm.pause();
        lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        assert!(buf.iter().all(|&s| s == 0.0));
        mm.resume();
        lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        assert!(buf.iter().any(|&s| s.abs() > 0.0));
        // 停止
        mm.stop_current_song();
        lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        assert!(buf.iter().all(|&s| s == 0.0));
        // 音量值照 C++ 存取但不影響輸出
        mm.set_volume(0);
        assert_eq!(mm.volume(), 0);
        mm.play_song(&paths, MusicSong::Assassinate, true);
        lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        assert!(
            buf.iter().any(|&s| s.abs() > 0.005),
            "Mix_VolumeMusic 對 hook 的音樂無效"
        );
    }

    // ---- 原版資料 ----

    /// 渲染 `seconds` 秒，回傳 (峰值, 接近削波的取樣比例, 是否全為有限值, 是否有聲音)。
    fn render_stats(audio: &MixerAudio, rate: u32, seconds: f64) -> (f32, f64, bool, bool) {
        let frames = (f64::from(rate) * seconds) as usize;
        let mut done = 0;
        let mut buf = vec![0.0f32; 2 * 1024];
        let (mut peak, mut clipped, mut finite, mut total) = (0f32, 0usize, true, 0usize);
        while done < frames {
            lock_mixer(audio.mixer()).render(&mut buf, 2, rate);
            for &s in &buf {
                finite &= s.is_finite();
                peak = peak.max(s.abs());
                clipped += usize::from(s.abs() >= 0.999);
                total += 1;
            }
            done += 1024;
        }
        (peak, clipped as f64 / total as f64, finite, peak > 0.01)
    }

    #[test]
    fn original_music_renders_audibly_without_clipping() {
        let Some(dir) = synd_data_dir() else {
            return;
        };
        let paths = FilePaths::new(".", &dir, ".", ".");
        for rate in [44100u32, 48000] {
            let audio = Arc::new(MixerAudio::new());
            audio.init(
                EFrequency::Default,
                EFormat::Default,
                EChannel::Default,
                1024,
            );
            let mut mm = MusicManager::new();
            mm.initialize(false, audio.clone());
            for song in [
                MusicSong::Intro,
                MusicSong::Assassinate,
                MusicSong::Danger,
                MusicSong::GameCompleted,
                MusicSong::MissionFailed,
                MusicSong::MissionCompleted,
            ] {
                mm.play_song(&paths, song, false);
                assert!(lock_mixer(audio.mixer()).has_music(), "{song:?}");
                let (peak, clip, finite, audible) = render_stats(&audio, rate, 3.0);
                eprintln!("{rate} Hz {song:?}：峰值 {peak:.3}，削波比例 {clip:.5}");
                assert!(finite, "{song:?} 有 NaN 或無限大");
                assert!(audible, "{song:?} 靜音，峰值 {peak}");
                assert!(peak <= 1.0);
                assert!(clip < 0.001, "{song:?} 削波比例 {clip}");
            }
        }
    }

    #[test]
    fn original_music_loops_when_asked() {
        let Some(dir) = synd_data_dir() else {
            return;
        };
        let paths = FilePaths::new(".", &dir, ".", ".");
        let audio = Arc::new(MixerAudio::new());
        audio.init(
            EFrequency::Default,
            EFormat::Default,
            EChannel::Default,
            1024,
        );
        let mut mm = MusicManager::new();
        mm.initialize(false, audio.clone());
        // 任務失敗曲約 7.2 秒（864 tick），不循環時播完旗標歸零，循環時持續
        mm.play_song(&paths, MusicSong::MissionFailed, false);
        let mut buf = vec![0.0f32; 2 * 4410];
        for _ in 0..90 {
            lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        }
        assert!(
            !lock_mixer(audio.mixer()).is_music_active(),
            "9 秒後第 3 首已播完"
        );
        mm.play_song(&paths, MusicSong::MissionFailed, true);
        for _ in 0..90 {
            lock_mixer(audio.mixer()).render(&mut buf, 2, 44100);
        }
        assert!(
            lock_mixer(audio.mixer()).is_music_active(),
            "循環時 9 秒後仍在播"
        );
    }
}
