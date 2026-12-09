// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/sound/soundmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/sound/soundmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 載入原版音效庫並播放。C++ 的 `SoundManager` 是單例（`g_SoundMgr`），Rust 版是一般結構，
//! 由 game 層持有；`Audio*` 改成 [`AudioRef`]，`g_Ctx` 改成傳入的 [`AppContext`]。
//!
//! 與 C++ 的差異（登記在 known-differences）：
//!
//! - C++ 讀不到 tab 或 dat 檔時，`loadOriginalFile` 回傳 NULL 後仍對它做指標運算（未定義行為）；
//!   Rust 記錄錯誤並略過該檔。
//! - C++ 的 `memcpy(sample, soundData, soundsize)` 在 dat 檔比 tab 宣告的總長度短時越界讀取；
//!   Rust 記錄錯誤並停止載入該檔。原版資料不會發生（以 ASan 版 dump 工具確認）。
//! - tab 項目在檔尾被截斷時，C++ 越界讀取；Rust 停止走訪。

use fs_utils::io::file::FilePaths;

use crate::app_context::AppContext;
use crate::sound::audio::AudioRef;
use crate::sound::sound::{InGameSample, Sound};

/// 對應 `SoundManager::SampleSet`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleSet {
    /// `SAMPLES_INTRO`
    Intro,
    /// `SAMPLES_GAME`
    Game,
}

/// tab 檔第一個項目的偏移，對應 `tabentry_startoffset_`。
const TABENTRY_START_OFFSET: usize = 58;
/// tab 檔每個項目的長度，對應 `tabentry_offset_`。
const TABENTRY_OFFSET: usize = 32;
/// 大小不超過這個值的 tab 項目是壞資料，略過。
const BOGUS_SOUND_SIZE: u32 = 144;

/// 音效管理器。
pub struct SoundManager {
    /// 遊戲中使用的音效。
    sounds: Vec<Box<dyn Sound>>,
    /// 只在片頭使用的音效。
    intro_sounds: Vec<Box<dyn Sound>>,
    /// 靜音前的音量，-1 表示目前沒有靜音。
    volume_before_mute: i32,
    disabled: bool,
    audio: Option<AudioRef>,
}

impl std::fmt::Debug for SoundManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundManager")
            .field("sounds", &self.sounds.len())
            .field("intro_sounds", &self.intro_sounds.len())
            .field("volume_before_mute", &self.volume_before_mute)
            .field("disabled", &self.disabled)
            .field("has_audio", &self.audio.is_some())
            .finish()
    }
}

impl Default for SoundManager {
    fn default() -> Self {
        Self::new()
    }
}

/// tab 檔中每個項目宣告的樣本大小，依 C++ 迴圈的走法：
/// `for (i = 0; i < tabSize - 32; i += 32)`，從偏移 58 起每次讀 `u32`。
/// 回傳每一圈讀到的大小（含被略過的壞項目）。
pub(crate) fn tab_entry_sizes(tab: &[u8]) -> Vec<u32> {
    let mut sizes = Vec::new();
    let limit = tab.len() as i64 - TABENTRY_OFFSET as i64;
    let mut i: i64 = 0;
    while i < limit {
        let at = TABENTRY_START_OFFSET + i as usize;
        let Some(b) = tab.get(at..at + 4) else {
            log::error!(target: "SoundManager", "tab entry at offset {at} is truncated");
            break;
        };
        sizes.push(u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        i += TABENTRY_OFFSET as i64;
    }
    sizes
}

impl SoundManager {
    pub fn new() -> SoundManager {
        SoundManager {
            sounds: Vec::new(),
            intro_sounds: Vec::new(),
            volume_before_mute: -1,
            disabled: false,
            audio: None,
        }
    }

    /// 載入遊戲音效，必要時載入片頭音效，並套用設定檔的音效音量。
    ///
    /// `disabled` 為真時不載入任何音效（命令列的 no-sound），但音量仍會設定。
    pub fn initialize(
        &mut self,
        ctx: &AppContext,
        audio: AudioRef,
        disabled: bool,
        do_load_intro_sounds: bool,
    ) {
        self.audio = Some(audio);
        self.disabled = disabled;

        log::info!(target: "SoundManager", "Loading sounds...");

        if self.disabled {
            log::info!(target: "SoundManager", "Sound will be disabled");
        } else {
            // Always load ingame sounds
            self.load_sound_set(&ctx.paths, SampleSet::Game);
            if do_load_intro_sounds {
                self.load_sound_set(&ctx.paths, SampleSet::Intro);
            }
        }

        if let Some(audio) = &self.audio {
            audio.set_sound_volume(ctx.sound_volume(), -1);
        }

        // MENU_UP and MENU_CHANGE are UI transition sounds that are too loud
        // relative to gameplay audio — reduce them to 25% of max volume.
        if !self.disabled {
            let quiet_vol = self.max_volume() / 4;
            if let Some(menu_up) = self.sounds.get_mut(InGameSample::MenuUp.index()) {
                menu_up.set_volume(quiet_vol);
            }
            if let Some(menu_change) = self.sounds.get_mut(InGameSample::MenuChange.index()) {
                menu_change.set_volume(quiet_vol);
            }
        }
    }

    /// 遊戲音效的數量。對應 `getNumberOfGameSounds`。
    pub fn number_of_game_sounds(&self) -> usize {
        self.sounds.len()
    }

    /// 片頭音效的數量。對應 `getNumberOfIntroSounds`。
    pub fn number_of_intro_sounds(&self) -> usize {
        self.intro_sounds.len()
    }

    fn load_sound_set(&mut self, paths: &FilePaths, set: SampleSet) {
        match set {
            SampleSet::Intro => {
                log::debug!(target: "SoundManager", "Loading intro sounds 1/2");
                self.load_sounds(paths, "ISNDS-0.TAB", "ISNDS-0.DAT", SampleSet::Intro);
                log::debug!(target: "SoundManager", "Loading intro sounds 2/2");
                self.load_sounds(paths, "ISNDS-1.TAB", "ISNDS-1.DAT", SampleSet::Intro);
            }
            SampleSet::Game => {
                log::debug!(target: "SoundManager", "Loading game sounds 1/2");
                self.load_sounds(paths, "SOUND-0.TAB", "SOUND-0.DAT", SampleSet::Game);
                log::debug!(target: "SoundManager", "Loading game sounds 2/2");
                self.load_sounds(paths, "SOUND-1.TAB", "SOUND-1.DAT", SampleSet::Game);
            }
        }
    }

    /// 讀一組 tab 與 dat，把每個樣本交給 `Audio::create_sound` 建出的 `Sound` 載入。
    /// 載入的樣本接在目標向量後面。
    fn load_sounds(&mut self, paths: &FilePaths, tab_file: &str, dat_file: &str, set: SampleSet) {
        let (tab, dat) = match (
            paths.load_original_file(tab_file),
            paths.load_original_file(dat_file),
        ) {
            (Ok(t), Ok(d)) => (t, d),
            (Err(e), _) | (_, Err(e)) => {
                log::error!(target: "SoundManager", "Cannot load sounds from {tab_file}/{dat_file}: {e}");
                return;
            }
        };
        let Some(audio) = self.audio.clone() else {
            return;
        };
        let sounds = match set {
            SampleSet::Intro => &mut self.intro_sounds,
            SampleSet::Game => &mut self.sounds,
        };

        let mut offset: usize = 0;
        for (n, soundsize) in tab_entry_sizes(&tab).into_iter().enumerate() {
            let size = soundsize as usize;
            // Samples with size < 144 are bogus
            if soundsize > BOGUS_SOUND_SIZE {
                let Some(raw) = dat.get(offset..offset.saturating_add(size)) else {
                    log::error!(
                        target: "SoundManager",
                        "{dat_file}: sample {n} ({size} bytes at offset {offset}) is beyond the end of the file ({} bytes)",
                        dat.len()
                    );
                    return;
                };
                let mut sound = audio.create_sound();
                let mut sample = raw.to_vec();
                // patching wrong sample rate。C++ 先 push_back 再看 size()，所以這裡用「加入後的個數」。
                // 條件只看向量長度，片頭向量的第 13、24、25 個樣本也會被改。
                match sounds.len() + 1 {
                    13 | 24 => set_rate_code(&mut sample, 0x9c),
                    25 => set_rate_code(&mut sample, 0x38),
                    _ => {}
                }
                sound.load_sound(&sample);
                sounds.push(sound);
                log::debug!(target: "SoundManager", "Sound loaded at offset {}", n * TABENTRY_OFFSET);
            }
            offset += size;
        }
    }

    fn can_use_audio(&self) -> bool {
        !self.disabled && self.audio.as_ref().is_some_and(|a| a.is_initialized())
    }

    /// 在遊戲音效庫播放 `sample`（`InGameSample` 的索引）。`channel` 為 -1 時用第一個空閒通道，
    /// `loops` 為額外重複次數（-1 無限）。索引超出範圍時什麼都不做。
    pub fn play(&mut self, sample: usize, channel: i32, loops: i32) {
        if self.can_use_audio()
            && let Some(sound) = self.sounds.get(sample)
        {
            // Sound is played on first available channel (value -1)
            sound.play(channel, loops);
        }
    }

    /// 以預設參數播放，對應 `play(sample)`：第一個空閒通道、只播一次。
    pub fn play_default(&mut self, sample: usize) {
        self.play(sample, -1, 0);
    }

    /// 在片頭音效庫播放 `sample`。
    pub fn play_intro(&mut self, sample: usize, channel: i32, loops: i32) {
        if self.can_use_audio()
            && let Some(sound) = self.intro_sounds.get(sample)
        {
            sound.play(channel, loops);
        }
    }

    /// 停止 `channel`；-1 為全部通道。
    pub fn stop(&mut self, channel: i32) {
        if self.can_use_audio()
            && let Some(audio) = &self.audio
        {
            audio.stop_sound(channel);
        }
    }

    /// 設定音效音量。
    pub fn set_volume(&mut self, volume: i32) {
        if self.can_use_audio()
            && let Some(audio) = &self.audio
        {
            audio.set_sound_volume(volume, -1);
        }
    }

    /// 目前音效音量；不能用音訊時回傳 0。
    pub fn volume(&self) -> i32 {
        if self.can_use_audio()
            && let Some(audio) = &self.audio
        {
            return audio.sound_volume(-1);
        }
        0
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

    /// 靜音／取消靜音。`volume_before_mute` 為 -1 時記下目前音量並設為 0，否則還原。
    pub fn toggle_sound(&mut self) {
        if self.can_use_audio()
            && let Some(audio) = &self.audio
        {
            if self.volume_before_mute == -1 {
                self.volume_before_mute = audio.sound_volume(-1);
                log::debug!(target: "SoundManager", "Turning sound off : {}", self.volume_before_mute);
                audio.set_sound_volume(0, -1);
            } else {
                log::debug!(target: "SoundManager", "Turning sound on : {}", self.volume_before_mute);
                audio.set_sound_volume(self.volume_before_mute, -1);
                self.volume_before_mute = -1;
            }
        }
    }
}

/// 改寫 VOC 第一個資料區塊的取樣率碼（檔內偏移 0x1e）。樣本比 0x1f 位元組短時不動（C++ 的
/// `new uint8_t[soundsize]` 會越界寫入，原版樣本最小也有 1904 位元組）。
fn set_rate_code(sample: &mut [u8], code: u8) {
    if let Some(b) = sample.get_mut(0x1e) {
        *b = code;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use fs_utils::testdata::{sha256::sha256_hex, synd_data_dir};

    use super::*;
    use crate::sound::AudioRender;
    use crate::sound::audio::{Audio, EChannel, EFormat, EFrequency};
    use crate::sound::mixer::{MixerAudio, lock_mixer};
    use crate::sound::test_util::{FakeAudio, temp_dir};

    // ---- 合成的 tab 與 dat ----

    /// 合成 tab：偏移 58 起每 32 位元組一個項目，項目開頭是 u32 大小。總長 = 32 * (n + 1)，
    /// 讓 C++ 的迴圈剛好走 n 圈。
    fn make_tab(sizes: &[u32]) -> Vec<u8> {
        // 項目從 58 起算，每個只用前 4 位元組；最後一個項目的後半落在檔尾之外，C++ 也不會讀到。
        let mut tab = vec![0u8; 32 * (sizes.len() + 1)];
        for (i, s) in sizes.iter().enumerate() {
            let at = TABENTRY_START_OFFSET + 32 * i;
            tab[at..at + 4].copy_from_slice(&s.to_le_bytes());
        }
        tab
    }

    /// 合成 dat：依序串接每個樣本，第 k 個樣本全填 `k as u8`（`first_fill` 起算）。
    fn make_dat(sizes: &[u32], first_fill: u8) -> Vec<u8> {
        let mut dat = Vec::new();
        for (k, s) in sizes.iter().enumerate() {
            dat.extend(std::iter::repeat_n(
                first_fill.wrapping_add(k as u8),
                *s as usize,
            ));
        }
        dat
    }

    fn write_set(dir: &Path, name: &str, sizes: &[u32], first_fill: u8) {
        std::fs::write(dir.join(format!("{name}.TAB")), make_tab(sizes)).unwrap();
        std::fs::write(dir.join(format!("{name}.DAT")), make_dat(sizes, first_fill)).unwrap();
    }

    fn ctx_for(dir: &Path, volume: i32) -> AppContext {
        // AppContext 的音量只能由 user.conf 設定：寫一份只含 sound_volume 的設定檔再讀入。
        let conf_dir = temp_dir(&format!(
            "conf-{volume}-{}",
            dir.file_name().unwrap().to_string_lossy()
        ));
        std::fs::write(
            conf_dir.join("user.conf"),
            format!("sound_volume = {volume}\n"),
        )
        .unwrap();
        let paths = FilePaths::new(
            fs_utils::testdata::freesynd_data_dir(),
            dir,
            &conf_dir,
            conf_dir.join("save"),
        );
        let mut ctx = AppContext::default();
        ctx.read_configuration_with_paths(
            paths,
            &conf_dir.display().to_string(),
            crate::common::Lang::English,
        )
        .expect("讀入測試用設定");
        assert_eq!(ctx.sound_volume(), volume);
        ctx.paths.original_data_dir = dir.to_path_buf();
        ctx
    }

    fn fake() -> (Arc<FakeAudio>, AudioRef) {
        let f = Arc::new(FakeAudio::new(true));
        let r: AudioRef = f.clone();
        (f, r)
    }

    #[test]
    fn tab_walk_matches_cpp_loop() {
        // C++：for (i = 0; i < tabSize - 32; i += 32)
        assert!(tab_entry_sizes(&[]).is_empty());
        assert!(tab_entry_sizes(&[0; 32]).is_empty());
        let sizes = [200, 100, 5000];
        assert_eq!(tab_entry_sizes(&make_tab(&sizes)), sizes);
        // 檔尾被截斷的項目：不越界，停止走訪
        let mut tab = make_tab(&sizes);
        tab.truncate(TABENTRY_START_OFFSET + 32 * 2 + 2);
        assert_eq!(tab_entry_sizes(&tab), [200, 100]);
    }

    #[test]
    fn loads_samples_skips_bogus_and_keeps_offsets() {
        let dir = temp_dir("sm-skip");
        // 144 與更小的是壞資料：被略過，但 dat 內仍佔位
        let s0 = [200u32, 144, 300, 10, 150];
        let s1 = [160u32, 145];
        write_set(&dir, "SOUND-0", &s0, 0);
        write_set(&dir, "SOUND-1", &s1, 100);
        let ctx = ctx_for(&dir, 100);
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, false);
        assert_eq!(sm.number_of_game_sounds(), 5);
        assert_eq!(sm.number_of_intro_sounds(), 0);
        let st = f.state.lock().unwrap();
        assert_eq!(st.loaded.len(), 5);
        // 被載入的樣本：第 0、2、4 個（大小 200、300、150）與 SOUND-1 的兩個
        let lens: Vec<usize> = st.loaded.iter().map(Vec::len).collect();
        assert_eq!(lens, [200, 300, 150, 160, 145]);
        assert!(st.loaded[0].iter().all(|&b| b == 0));
        assert!(
            st.loaded[1].iter().all(|&b| b == 2),
            "略過的項目仍佔 dat 的位置"
        );
        assert!(st.loaded[2].iter().all(|&b| b == 4));
        assert!(st.loaded[3].iter().all(|&b| b == 100));
        assert!(st.loaded[4].iter().all(|&b| b == 101));
    }

    #[test]
    fn sample_rate_patch_depends_on_vector_length() {
        let dir = temp_dir("sm-patch");
        // 遊戲向量 20 + 13 = 33 個；片頭向量 18 + 16 = 34 個。所有樣本第 0x1e 位元組原本是 0xEE。
        let mk = |n: usize| -> Vec<u32> { (0..n).map(|i| 200 + i as u32).collect() };
        let fill = |dir: &Path, name: &str, n: usize| {
            let sizes = mk(n);
            let mut dat = Vec::new();
            for s in &sizes {
                dat.extend(std::iter::repeat_n(0xEEu8, *s as usize));
            }
            std::fs::write(dir.join(format!("{name}.TAB")), make_tab(&sizes)).unwrap();
            std::fs::write(dir.join(format!("{name}.DAT")), dat).unwrap();
        };
        fill(&dir, "SOUND-0", 20);
        fill(&dir, "SOUND-1", 13);
        fill(&dir, "ISNDS-0", 18);
        fill(&dir, "ISNDS-1", 16);
        let ctx = ctx_for(&dir, 100);
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, true);
        assert_eq!(sm.number_of_game_sounds(), 33);
        assert_eq!(sm.number_of_intro_sounds(), 34);
        let st = f.state.lock().unwrap();
        assert_eq!(st.loaded.len(), 67);
        let patched = |set: &[Vec<u8>]| -> Vec<(usize, u8)> {
            set.iter()
                .enumerate()
                .filter(|(_, v)| v[0x1e] != 0xEE)
                .map(|(i, v)| (i, v[0x1e]))
                .collect()
        };
        // 向量長度到 13、24、25 時改寫：索引 12、23、24
        assert_eq!(
            patched(&st.loaded[..33]),
            [(12, 0x9c), (23, 0x9c), (24, 0x38)]
        );
        assert_eq!(
            patched(&st.loaded[33..]),
            [(12, 0x9c), (23, 0x9c), (24, 0x38)]
        );
        // 其餘位元組不動
        assert!(
            st.loaded[12]
                .iter()
                .enumerate()
                .all(|(i, &b)| i == 0x1e || b == 0xEE)
        );
    }

    #[test]
    fn initialize_sets_volume_and_quiets_menu_sounds() {
        let dir = temp_dir("sm-init");
        let sizes: Vec<u32> = (0..14).map(|i| 200 + i).collect();
        write_set(&dir, "SOUND-0", &sizes, 0);
        write_set(&dir, "SOUND-1", &sizes, 0); // 合計 28 個
        let ctx = ctx_for(&dir, 77);
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, false);
        let st = f.state.lock().unwrap();
        assert_eq!(st.sound_volume, 77);
        assert_eq!(
            st.log
                .iter()
                .filter(|l| l.starts_with("set_sound_volume"))
                .count(),
            1
        );
        // MENU_UP（20）與 MENU_CHANGE（21）設為最大音量的 1/4 = 32
        for (i, v) in st.sample_volumes.iter().enumerate() {
            let expect = if i == 20 || i == 21 { Some(32) } else { None };
            assert_eq!(*v, expect, "樣本 {i}");
        }
    }

    #[test]
    fn disabled_loads_nothing_but_still_sets_volume() {
        let dir = temp_dir("sm-disabled");
        write_set(&dir, "SOUND-0", &[200, 200], 0);
        write_set(&dir, "SOUND-1", &[200], 0);
        let ctx = ctx_for(&dir, 55);
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, true, true);
        assert_eq!(sm.number_of_game_sounds(), 0);
        assert_eq!(sm.number_of_intro_sounds(), 0);
        assert_eq!(f.log(), ["set_sound_volume 55 -1"]);
        // 停用時所有操作不做事，音量回 0
        f.clear_log();
        sm.play(0, -1, 0);
        sm.play_intro(0, -1, 0);
        sm.stop(-1);
        sm.set_volume(10);
        sm.toggle_sound();
        assert_eq!(sm.volume(), 0);
        assert_eq!(sm.increase_volume(10), 0);
        assert!(f.log().is_empty(), "{:?}", f.log());
    }

    #[test]
    fn missing_files_are_logged_and_skipped() {
        let dir = temp_dir("sm-missing");
        write_set(&dir, "SOUND-1", &[200], 0); // 少了 SOUND-0
        let ctx = ctx_for(&dir, 100);
        let (_f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, true);
        assert_eq!(sm.number_of_game_sounds(), 1);
        assert_eq!(sm.number_of_intro_sounds(), 0);
    }

    #[test]
    fn dat_shorter_than_tab_stops_loading_that_file() {
        let dir = temp_dir("sm-short");
        std::fs::write(dir.join("SOUND-0.TAB"), make_tab(&[200, 200, 200])).unwrap();
        std::fs::write(dir.join("SOUND-0.DAT"), make_dat(&[200, 200], 0)).unwrap();
        write_set(&dir, "SOUND-1", &[200], 0);
        let ctx = ctx_for(&dir, 100);
        let (_f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, false);
        assert_eq!(sm.number_of_game_sounds(), 2 + 1);
    }

    #[test]
    fn play_routes_to_the_right_library_and_checks_range() {
        let dir = temp_dir("sm-play");
        write_set(&dir, "SOUND-0", &[200, 201], 0);
        write_set(&dir, "SOUND-1", &[202], 0);
        write_set(&dir, "ISNDS-0", &[300], 0);
        write_set(&dir, "ISNDS-1", &[301], 0);
        let ctx = ctx_for(&dir, 100);
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, true);
        f.clear_log();
        sm.play(1, 3, 2);
        sm.play_default(2);
        sm.play_intro(1, -1, -1);
        // 範圍外：什麼都不做（含 NoSound 的 usize::MAX 與 kNoSound）
        sm.play(3, -1, 0);
        sm.play(InGameSample::NoSound.index(), -1, 0);
        sm.play(crate::sound::sound::NO_SOUND, -1, 0);
        sm.play_intro(2, -1, 0);
        // FakeAudio 的樣本編號依 create_sound 順序：遊戲 0..3，片頭 3..5
        assert_eq!(f.log(), ["play #1 3 2", "play #2 -1 0", "play #4 -1 -1"]);
        f.clear_log();
        sm.stop(5);
        sm.stop(-1);
        assert_eq!(f.log(), ["stop_sound 5", "stop_sound -1"]);
    }

    #[test]
    fn not_initialized_audio_blocks_everything() {
        let dir = temp_dir("sm-uninit");
        write_set(&dir, "SOUND-0", &[200], 0);
        write_set(&dir, "SOUND-1", &[200], 0);
        let ctx = ctx_for(&dir, 100);
        let f = Arc::new(FakeAudio::new(false));
        let audio: AudioRef = f.clone();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, false);
        f.clear_log();
        sm.play(0, -1, 0);
        sm.stop(-1);
        sm.toggle_sound();
        assert_eq!(sm.volume(), 0);
        assert!(f.log().is_empty());
        // 沒呼叫 initialize 的管理器同樣安全
        let mut bare = SoundManager::new();
        bare.play(0, -1, 0);
        bare.stop(-1);
        assert_eq!(bare.decrease_volume(10), 0);
        bare.toggle_sound();
    }

    #[test]
    fn volume_functions_follow_cpp() {
        let dir = temp_dir("sm-vol");
        write_set(&dir, "SOUND-0", &[200], 0);
        write_set(&dir, "SOUND-1", &[200], 0);
        let ctx = ctx_for(&dir, 100);
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, false);
        assert_eq!(sm.volume(), 100);
        // 10% * 128 / 100 = 12
        assert_eq!(sm.increase_volume(10), 112);
        assert_eq!(sm.increase_volume(10), 124);
        assert_eq!(sm.increase_volume(10), 128, "上限為最大音量");
        assert_eq!(sm.decrease_volume(10), 116);
        assert_eq!(sm.decrease_volume(50), 52, "50% = 64");
        assert_eq!(sm.decrease_volume(50), 0, "減量大於目前音量時歸零");
        assert_eq!(sm.decrease_volume(10), 0);
        sm.set_volume(40);
        assert_eq!(sm.volume(), 40);
        // 靜音與還原
        sm.toggle_sound();
        assert_eq!(sm.volume(), 0);
        sm.toggle_sound();
        assert_eq!(sm.volume(), 40);
        // 靜音時再改音量，還原的是靜音前的值
        sm.toggle_sound();
        sm.set_volume(90);
        sm.toggle_sound();
        assert_eq!(sm.volume(), 40);
        assert_eq!(f.state.lock().unwrap().sound_volume, 40);
    }

    // ---- 混音器整合 ----

    #[test]
    fn works_end_to_end_with_the_mixer_on_synthetic_voc_data() {
        use crate::sound::mixer::voc::tests::simple_voc;
        let dir = temp_dir("sm-mixer");
        // 每個樣本是合法的 VOC：常數 0xC0（+0.5），長度不同
        let make = |n: usize| -> (Vec<u32>, Vec<u8>) {
            let mut sizes = Vec::new();
            let mut dat = Vec::new();
            for i in 0..n {
                let v = simple_voc(0x9c, &vec![0xC0; 300 + i]);
                sizes.push(v.len() as u32);
                dat.extend(v);
            }
            (sizes, dat)
        };
        for (name, n) in [("SOUND-0", 14usize), ("SOUND-1", 14)] {
            let (sizes, dat) = make(n);
            std::fs::write(dir.join(format!("{name}.TAB")), make_tab(&sizes)).unwrap();
            std::fs::write(dir.join(format!("{name}.DAT")), dat).unwrap();
        }
        let ctx = ctx_for(&dir, 100);
        let audio = Arc::new(MixerAudio::new());
        audio.init(
            EFrequency::Default,
            EFormat::Default,
            EChannel::Default,
            1024,
        );
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio.clone(), false, false);
        assert_eq!(sm.number_of_game_sounds(), 28);
        assert_eq!(lock_mixer(audio.mixer()).playing(-1), 0);

        // 一般音效：音量 100/128
        sm.play_default(0);
        let mut buf = vec![0.0f32; 2 * 64];
        lock_mixer(audio.mixer()).render(&mut buf, 2, 10000);
        let expect = 0.5 * 100.0 / 128.0;
        assert!((buf[0] - expect).abs() < 1e-6, "{} 對 {expect}", buf[0]);
        // 選單音效：通道 100、樣本 32 → 100 * 32 / 128 = 25
        sm.stop(-1);
        sm.play_default(InGameSample::MenuUp.index());
        lock_mixer(audio.mixer()).render(&mut buf, 2, 10000);
        assert!((buf[0] - 0.5 * 25.0 / 128.0).abs() < 1e-6, "{}", buf[0]);
        // 16 個通道用完之後再播，不 panic、不佔通道
        sm.stop(-1);
        for _ in 0..20 {
            sm.play(3, -1, -1);
        }
        assert_eq!(lock_mixer(audio.mixer()).playing(-1), 16);
        sm.stop(-1);
        assert_eq!(lock_mixer(audio.mixer()).playing(-1), 0);
        // 靜音
        sm.toggle_sound();
        sm.play_default(0);
        lock_mixer(audio.mixer()).render(&mut buf, 2, 10000);
        assert!(buf.iter().all(|&s| s == 0.0));
    }

    // ---- 原版資料對拍 ----

    /// 讀 `rust/oracle/expected/<name>.json`；不存在回傳 None。
    fn read_expected(name: &str) -> Option<HashMap<String, String>> {
        let p: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../oracle/expected")
            .join(name);
        let text = std::fs::read_to_string(p).ok()?;
        // 格式：一行一個鍵，`"鍵": 值,`；值是數字、字串或整數陣列。
        let mut map = HashMap::new();
        for line in text.lines() {
            let line = line.trim().trim_end_matches(',');
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let k = k.trim().trim_matches('"').to_string();
            let v = v
                .trim()
                .trim_matches('"')
                .trim_matches(['[', ']'])
                .to_string();
            map.insert(k, v);
        }
        Some(map)
    }

    fn game_paths() -> Option<FilePaths> {
        let dir = synd_data_dir()?;
        Some(FilePaths::new(".", dir, ".", "."))
    }

    /// 對一組 tab/dat 比對對拍檔：`entries`、`skipped`、`count`、`base`，以及每個樣本的長度與雜湊。
    fn check_against_oracle(
        paths: &FilePaths,
        oracle_name: &str,
        tab_name: &str,
        loaded: &[Vec<u8>],
    ) -> bool {
        let Some(exp) = read_expected(oracle_name) else {
            eprintln!("略過：沒有 oracle/expected/{oracle_name}");
            return false;
        };
        let get =
            |k: &str| -> &String { exp.get(k).unwrap_or_else(|| panic!("{oracle_name} 缺 {k}")) };
        let tab = paths.load_original_file(tab_name).unwrap();
        let sizes = tab_entry_sizes(&tab);
        assert_eq!(
            sizes.len().to_string(),
            *get("entries"),
            "{oracle_name} entries"
        );
        let skipped: Vec<String> = sizes
            .iter()
            .enumerate()
            .filter(|(_, s)| **s <= BOGUS_SOUND_SIZE)
            .map(|(i, _)| i.to_string())
            .collect();
        assert_eq!(
            skipped.join(","),
            get("skipped").replace(' ', ""),
            "{oracle_name} skipped"
        );
        let count: usize = get("count").parse().unwrap();
        let base: usize = get("base").parse().unwrap();
        assert_eq!(count, sizes.len() - skipped.len());
        assert!(
            loaded.len() >= base + count,
            "{oracle_name}：樣本只有 {} 個",
            loaded.len()
        );
        for i in 0..count {
            let idx = base + i;
            let want = get(&idx.to_string());
            let got = format!("{}:{}", loaded[idx].len(), sha256_hex(&loaded[idx]));
            assert_eq!(&got, want, "{oracle_name} 樣本 {idx}");
        }
        true
    }

    #[test]
    fn samples_match_cpp_oracle() {
        let Some(paths) = game_paths() else {
            return;
        };
        let mut ctx = AppContext::default();
        ctx.paths = paths.clone();
        let (f, audio) = fake();
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio, false, true);
        assert_eq!(sm.number_of_game_sounds(), 33);
        assert_eq!(sm.number_of_intro_sounds(), 34);
        let st = f.state.lock().unwrap();
        let (game, intro) = st.loaded.split_at(33);
        let mut checked = 0;
        for (name, tab, set) in [
            ("sounds-sound-0.json", "SOUND-0.TAB", game),
            ("sounds-sound-1.json", "SOUND-1.TAB", game),
            ("sounds-isnds-0.json", "ISNDS-0.TAB", intro),
            ("sounds-isnds-1.json", "ISNDS-1.TAB", intro),
        ] {
            if check_against_oracle(&paths, name, tab, set) {
                checked += 1;
            }
        }
        eprintln!("對拍 {checked} 組");
    }

    #[test]
    fn original_samples_all_decode_through_the_mixer() {
        let Some(paths) = game_paths() else {
            return;
        };
        let mut ctx = AppContext::default();
        ctx.paths = paths;
        let audio = Arc::new(MixerAudio::new());
        audio.init(
            EFrequency::Default,
            EFormat::Default,
            EChannel::Default,
            1024,
        );
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio.clone(), false, true);
        assert_eq!(sm.number_of_game_sounds(), 33);
        assert_eq!(sm.number_of_intro_sounds(), 34);
        // 每個樣本都解碼成功（C++ 載入失敗時會記錄錯誤，原版資料不應該有）
        let m = lock_mixer(audio.mixer());
        assert_eq!(m.chunk_count(), 67);
        let mut rates = std::collections::BTreeMap::new();
        let mut min_frames = usize::MAX;
        for c in m.chunk_infos() {
            assert_eq!(c.channels, 1);
            assert!((4000..=22050).contains(&c.rate), "取樣率 {}", c.rate);
            min_frames = min_frames.min(c.frames);
            *rates.entry(c.rate).or_insert(0) += 1;
        }
        eprintln!("取樣率分佈：{rates:?}，最短 {min_frames} 取樣框");
        drop(m);
        // 與原始樣本大小交叉檢查。每個樣本是一個資料區塊（資料區塊的長度含 2 位元組的取樣率碼與編碼），
        // 前後有 26 位元組檔頭、4 位元組區塊標頭、1 位元組結束區塊，部分樣本多一對迴圈區塊（6 位元組與 4 位元組），
        // 檔尾補到 16 的倍數（1 到 16 位元組）。所以原始長度減 PCM 長度，扣掉 33 之後只剩迴圈區塊與補齊。
        let (f, fake_audio) = fake();
        let mut raw_sm = SoundManager::new();
        raw_sm.initialize(&ctx, fake_audio, false, true);
        let raw_sizes: Vec<usize> = f
            .state
            .lock()
            .unwrap()
            .loaded
            .iter()
            .map(Vec::len)
            .collect();
        let frames: Vec<usize> = lock_mixer(audio.mixer())
            .chunk_infos()
            .iter()
            .map(|c| c.frames)
            .collect();
        assert_eq!(raw_sizes.len(), frames.len());
        for (i, (raw, fr)) in raw_sizes.iter().zip(&frames).enumerate() {
            let overhead = raw - fr;
            assert!(
                (34..=51).contains(&overhead),
                "樣本 {i}：原始 {raw}、PCM {fr}"
            );
        }
    }
}
