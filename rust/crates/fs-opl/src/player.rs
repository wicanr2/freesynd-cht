// SPDX-License-Identifier: GPL-3.0-or-later
//! 公開的播放器：XMI 轉 PCM。取代 C++ 版 `sdlmixeraudio.cpp` 內的 libADLMIDI 播放流程
//! （`adl_openFile`、`adl_selectSongNum`、`adl_setLoopEnabled`、`adl_playFormat`）。
//!
//! 音頻管線：[`Sequencer`]（每秒 120 tick）送出 MIDI 聲道訊息，[`Driver`] 轉成 OPL3 暫存器寫入，
//! `nuked-opl3` 晶片產生 PCM。播放器本身是 `Send`，不含鎖；跨執行緒的同步由呼叫端處理。

use std::sync::Arc;

use nuked_opl3::Opl3Chip;
use thiserror::Error;

use crate::bank::{Bank, BankError, ChipMode};
use crate::driver::{Driver, RegisterSink};
use crate::sequencer::{Sequencer, Timeline, timeline};
use crate::xmi::{TICKS_PER_SECOND, XmiError, XmiFile, XmiSong};

/// 播放器錯誤。
#[derive(Debug, Error)]
pub enum PlayerError {
    /// XMI 解析失敗。
    #[error(transparent)]
    Xmi(#[from] XmiError),
    /// 音色庫解析失敗。
    #[error(transparent)]
    Bank(#[from] BankError),
    /// 還沒有 `open`。
    #[error("尚未開啟 XMI 檔")]
    NotOpen,
    /// 曲目編號超出範圍。
    #[error("曲目 {index} 超出範圍（共 {count} 首）")]
    NoSuchSong {
        /// 要求的編號。
        index: usize,
        /// 檔案內的曲數。
        count: usize,
    },
}

/// 播放狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    /// 停止或曲子播完。
    Stopped,
    /// 播放中。
    Playing,
    /// 暫停；晶片凍結，恢復時從原處繼續。
    Paused,
}

/// OPL3 晶片的暫存器寫入目標：使用 Nuked 的緩衝寫入，與 libADLMIDI 的 `NukedOPL3::writeReg` 一致。
struct ChipSink<'a>(&'a mut Opl3Chip);

impl RegisterSink for ChipSink<'_> {
    fn write_register(&mut self, reg: u16, value: u8) {
        // 運算元暫存器群（0x20 到 0x95、0xE0 到 0xF5）每 8 個位址有 2 個沒有對應運算元，
        // 晶片會忽略這些寫入。nuked-opl3 0.1.0 的 `decoded_slot` 以 `then_some` 先算出
        // `18 * high + decoded as usize`，位址無效時 `decoded as usize` 是 `usize::MAX`，
        // 在開啟 overflow 檢查的建置（debug、test）會 panic，因此在這裡先濾掉。
        if !is_ignored_operator_register(reg) {
            self.0.write_register_buffered(reg, value);
        }
    }
}

/// 運算元暫存器群內，低 5 位元沒有對應運算元的位址。
fn is_ignored_operator_register(reg: u16) -> bool {
    let r = (reg & 0xFF) as u8;
    let in_group = matches!(r & 0xF0, 0x20..=0x90 | 0xE0 | 0xF0);
    // 有效的低 5 位元：0 到 5、8 到 13、16 到 21。
    let valid = matches!(r & 0x1F, 0..=5 | 8..=13 | 16..=21);
    in_group && !valid
}

/// 一次處理的取樣數上限，供 `render_f32` 使用的暫存區。
const F32_CHUNK_FRAMES: usize = 1024;

/// 晶片輸出的固定增益，分子為 46340，分母為 65535，約 0.7071（-3 dB）。
///
/// libADLMIDI 內附的 Nuked-OPL3 加了 pan law：每個聲道的輸出先乘上 `chl`、`chr` 再混音，
/// 初值為 46340，也就是置中時的 -3 dB。libADLMIDI 關閉軟體 pan 時仍寫入置中值 64，
/// 所以它的輸出一律比上游 Nuked-OPL3（`nuked-opl3` crate 的行為）小 -3 dB。
/// 為了讓音量與 C++ 版一致，這裡在晶片輸出套同樣的增益。
/// libADLMIDI 是對每個聲道先縮放再加總，這裡對加總後的結果縮放，差異只在整數捨入（1 LSB 內）。
const CHIP_OUTPUT_GAIN_NUM: i32 = 46340;
/// [`CHIP_OUTPUT_GAIN_NUM`] 的分母。
const CHIP_OUTPUT_GAIN_DEN: i32 = 65535;

/// XMI 音樂播放器。
///
/// 典型用法：
///
/// ```ignore
/// let mut p = MusicPlayer::new(44100);
/// p.open_with_gtl(&xmi_bytes, &sample_opl_bytes, ChipMode::Opl3)?;
/// p.set_loop(true);
/// p.select_song(1)?;
/// p.play();
/// let mut buf = [0i16; 2048]; // 交錯立體聲
/// p.render(&mut buf);
/// ```
pub struct MusicPlayer {
    sample_rate: u32,
    chip: Opl3Chip,
    songs: Vec<Arc<XmiSong>>,
    driver: Option<Driver>,
    sequencer: Option<Sequencer>,
    selected: usize,
    loop_enabled: bool,
    state: PlayState,
    finished: bool,
    /// 目前曲子是否需要在 `play` 時重新開始（停止過、播完過、剛選曲）。
    needs_restart: bool,
    volume: u8,
    /// 播放開始後已輸出的取樣框數。
    frame_counter: u64,
    /// 下一個要服務的 tick 序號。
    tick_counter: u64,
}

impl std::fmt::Debug for MusicPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicPlayer")
            .field("sample_rate", &self.sample_rate)
            .field("songs", &self.songs.len())
            .field("selected", &self.selected)
            .field("state", &self.state)
            .field("loop_enabled", &self.loop_enabled)
            .field("volume", &self.volume)
            .finish_non_exhaustive()
    }
}

impl MusicPlayer {
    /// 建立播放器。`sample_rate` 是輸出取樣率（Hz），例如 44100。
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.max(1);
        Self {
            sample_rate,
            chip: Opl3Chip::new(sample_rate),
            songs: Vec::new(),
            driver: None,
            sequencer: None,
            selected: 0,
            loop_enabled: false,
            state: PlayState::Stopped,
            finished: false,
            needs_restart: true,
            volume: 128,
            frame_counter: 0,
            tick_counter: 0,
        }
    }

    /// 輸出取樣率。
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// 開啟 XMI 資料，使用 `bank` 當音色庫。選第 0 首，狀態為停止。
    /// 重複呼叫會取代先前的內容。
    pub fn open(&mut self, xmi_bytes: &[u8], bank: &Bank) -> Result<(), PlayerError> {
        let file = XmiFile::parse(xmi_bytes)?;
        log::debug!(target: "MusicPlayer", "open: {} 首曲子，音色庫 {} 個音色（{:?}）", file.songs.len(), bank.len(), bank.mode());
        self.songs = file.songs.into_iter().map(Arc::new).collect();
        self.driver = Some(Driver::new(Arc::new(bank.clone())));
        self.sequencer = None;
        self.selected = 0;
        self.state = PlayState::Stopped;
        self.finished = false;
        self.select_song(0)
    }

    /// 開啟 XMI 資料並解析 GTL 音色庫位元組（`SAMPLE.OPL` 用 [`ChipMode::Opl3`]，`SAMPLE.AD` 用 [`ChipMode::Opl2`]）。
    pub fn open_with_gtl(
        &mut self,
        xmi_bytes: &[u8],
        gtl_bytes: &[u8],
        mode: ChipMode,
    ) -> Result<(), PlayerError> {
        let bank = Bank::parse(gtl_bytes, mode)?;
        self.open(xmi_bytes, &bank)
    }

    /// 曲數（XMI 內 FORM XMID 的數量）。尚未開啟時為 0。
    pub fn song_count(&self) -> usize {
        self.songs.len()
    }

    /// 目前選取的曲目。
    pub fn selected_song(&self) -> usize {
        self.selected
    }

    /// 選曲（從 0 起算）。晶片與驅動重設，播放狀態轉為停止，要再呼叫 [`MusicPlayer::play`] 才會出聲。
    pub fn select_song(&mut self, n: usize) -> Result<(), PlayerError> {
        if self.driver.is_none() {
            return Err(PlayerError::NotOpen);
        }
        let Some(song) = self.songs.get(n) else {
            return Err(PlayerError::NoSuchSong {
                index: n,
                count: self.songs.len(),
            });
        };
        let mut seq = Sequencer::new(Arc::clone(song));
        seq.set_loop_enabled(self.loop_enabled);
        self.sequencer = Some(seq);
        self.selected = n;
        self.state = PlayState::Stopped;
        self.finished = false;
        self.restart_hardware();
        Ok(())
    }

    /// 設定是否循環。`true`：XMI 內的 For／Next 迴圈生效，曲終後從頭重播；`false`：忽略迴圈，播一遍。
    /// 與 C++ 的 `adl_setLoopEnabled` 相同，播放中也可切換。
    pub fn set_loop(&mut self, enabled: bool) {
        self.loop_enabled = enabled;
        if let Some(s) = &mut self.sequencer {
            s.set_loop_enabled(enabled);
        }
    }

    /// 目前的循環設定。
    pub fn loop_enabled(&self) -> bool {
        self.loop_enabled
    }

    /// 開始或繼續播放。停止或播完之後呼叫會從曲首重播；暫停之後呼叫會從原處繼續。
    pub fn play(&mut self) {
        if self.sequencer.is_none() {
            return;
        }
        if self.state == PlayState::Paused {
            self.state = PlayState::Playing;
            return;
        }
        if self.state == PlayState::Playing {
            return;
        }
        if self.needs_restart || self.finished {
            self.restart_song();
        }
        self.state = PlayState::Playing;
    }

    /// 暫停。晶片凍結，輸出靜音；再 `play` 從原處繼續。
    pub fn pause(&mut self) {
        if self.state == PlayState::Playing {
            self.state = PlayState::Paused;
        }
    }

    /// 停止。殘留的音放開，下次 `play` 從曲首開始。
    pub fn stop(&mut self) {
        if self.sequencer.is_some() {
            self.silence();
            self.needs_restart = true;
        }
        self.state = PlayState::Stopped;
    }

    /// 目前狀態。
    pub fn state(&self) -> PlayState {
        self.state
    }

    /// 曲子是否已播完（循環關閉時）。`play` 會清除。
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// 設定音量，0 到 128，與 SDL_mixer 的 `MIX_MAX_VOLUME` 同範圍。以線性增益套在輸出上。
    pub fn set_volume(&mut self, volume: u8) {
        self.volume = volume.min(128);
    }

    /// 目前音量。
    pub fn volume(&self) -> u8 {
        self.volume
    }

    /// 曲子 `n` 播一遍的完整時間線（含補上的 Note Off），供對拍與統計使用。
    pub fn timeline(&self, n: usize) -> Option<Timeline> {
        self.songs.get(n).map(timeline)
    }

    /// 曲子 `n` 播一遍的長度（秒）。
    pub fn song_seconds(&self, n: usize) -> Option<f64> {
        self.timeline(n).map(|t| t.seconds())
    }

    /// 填入交錯立體聲 16 位元取樣（左右左右……）。回傳實際由音樂產生的取樣框數；
    /// 其餘（暫停、停止、播完之後）填 0。`buf.len()` 為奇數時最後一個取樣填 0。
    /// 這個函式會覆寫緩衝區，不是混入。
    pub fn render(&mut self, buf: &mut [i16]) -> usize {
        let frames = buf.len() / 2;
        let produced = if self.state == PlayState::Playing {
            self.render_frames(&mut buf[..frames * 2])
        } else {
            0
        };
        buf[produced * 2..].fill(0);
        if self.volume < 128 {
            let v = i32::from(self.volume);
            for s in &mut buf[..produced * 2] {
                *s = ((i32::from(*s) * v) >> 7) as i16;
            }
        }
        produced
    }

    /// 與 [`MusicPlayer::render`] 相同，輸出浮點取樣（範圍約 -1.0 到 1.0）。
    pub fn render_f32(&mut self, buf: &mut [f32]) -> usize {
        let mut scratch = [0i16; F32_CHUNK_FRAMES * 2];
        let mut produced_total = 0;
        let mut off = 0;
        while off < buf.len() {
            let n = (buf.len() - off).min(scratch.len());
            let produced = self.render(&mut scratch[..n]);
            for (d, s) in buf[off..off + n].iter_mut().zip(&scratch[..n]) {
                *d = f32::from(*s) / 32768.0;
            }
            produced_total += produced;
            off += n;
        }
        produced_total
    }

    /// 晶片與驅動重設到初始狀態。
    fn restart_hardware(&mut self) {
        self.chip.reset(self.sample_rate);
        if let Some(d) = &mut self.driver {
            d.reset(&mut ChipSink(&mut self.chip));
        }
        self.frame_counter = 0;
        self.tick_counter = 0;
    }

    fn restart_song(&mut self) {
        self.restart_hardware();
        if let Some(s) = &mut self.sequencer {
            s.rewind();
            s.set_loop_enabled(self.loop_enabled);
        }
        self.finished = false;
        self.needs_restart = false;
    }

    /// 放開所有殘留的音。
    fn silence(&mut self) {
        if let (Some(seq), Some(drv)) = (&mut self.sequencer, &mut self.driver) {
            let mut sink = ChipSink(&mut self.chip);
            seq.stop(&mut |m| drv.send(m, &mut sink));
            drv.silence(&mut sink);
        }
    }

    fn next_tick_frame(&self) -> u64 {
        // 第 n 個 tick 發生在第 ceil(n * rate / 120) 個取樣框。
        let r = u64::from(self.sample_rate);
        let hz = u64::from(TICKS_PER_SECOND);
        (self.tick_counter * r).div_ceil(hz)
    }

    fn render_frames(&mut self, out: &mut [i16]) -> usize {
        let total = out.len() / 2;
        let mut done = 0usize;
        while done < total {
            // 到期的 tick 全部服務。
            while self.frame_counter >= self.next_tick_frame() {
                let (Some(seq), Some(drv)) = (&mut self.sequencer, &mut self.driver) else {
                    self.state = PlayState::Stopped;
                    return done;
                };
                {
                    let mut sink = ChipSink(&mut self.chip);
                    seq.service(&mut |m| drv.send(m, &mut sink));
                }
                self.tick_counter += 1;
                if seq.is_done() {
                    self.finished = true;
                    self.needs_restart = true;
                    self.state = PlayState::Stopped;
                    return done;
                }
            }
            let until_tick = self.next_tick_frame() - self.frame_counter;
            let n = until_tick.min((total - done) as u64) as usize;
            for i in 0..n {
                let mut frame = [0i16; 2];
                // `generate_resampled` 只在緩衝區小於 2 時失敗，這裡永遠是 2。
                let _ = self.chip.generate_resampled(&mut frame);
                out[(done + i) * 2] = apply_chip_gain(frame[0]);
                out[(done + i) * 2 + 1] = apply_chip_gain(frame[1]);
            }
            self.frame_counter += n as u64;
            done += n;
        }
        done
    }
}

/// 套用 [`CHIP_OUTPUT_GAIN_NUM`] 與 [`CHIP_OUTPUT_GAIN_DEN`]；向零取整，與 C 的整數除法一致。
fn apply_chip_gain(sample: i16) -> i16 {
    (i32::from(sample) * CHIP_OUTPUT_GAIN_NUM / CHIP_OUTPUT_GAIN_DEN) as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::tests::{build_gtl, timbre2};
    use crate::xmi::tests::build_xmi;

    fn gtl() -> Vec<u8> {
        build_gtl(&[
            (0, 0, timbre2(0, 1)),
            (1, 0, timbre2(0, 0)),
            (2, 0, timbre2(0, 0)),
        ])
    }

    /// 一首 1 秒的曲子：C4 持續 0.5 秒（60 tick），曲終在 1 秒。
    fn xmi() -> Vec<u8> {
        // program 1、note-on(60, 持續 60 = 0x3C)、delay 60+60 = 兩個間隔位元組、EOT。
        let evnt = vec![0xC0, 1, 0x90, 60, 100, 0x3C, 0x3C, 0x3C, 0xFF, 0x2F, 0x00];
        let evnt2 = vec![0xC0, 2, 0x90, 64, 100, 0x0A, 0x0A, 0xFF, 0x2F, 0x00];
        build_xmi(&[(vec![(1, 0)], evnt), (vec![(2, 0)], evnt2)])
    }

    fn player() -> MusicPlayer {
        let mut p = MusicPlayer::new(48000);
        p.open_with_gtl(&xmi(), &gtl(), ChipMode::Opl3).unwrap();
        p
    }

    #[test]
    fn player_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<MusicPlayer>();
    }

    #[test]
    fn open_reports_songs_and_errors() {
        let mut p = MusicPlayer::new(44100);
        assert_eq!(p.song_count(), 0);
        assert!(matches!(p.select_song(0), Err(PlayerError::NotOpen)));
        assert!(
            p.open(
                b"garbage-garbage-garbage",
                &Bank::parse(&gtl(), ChipMode::Opl3).unwrap()
            )
            .is_err()
        );
        p.open_with_gtl(&xmi(), &gtl(), ChipMode::Opl3).unwrap();
        assert_eq!(p.song_count(), 2);
        assert!(matches!(
            p.select_song(2),
            Err(PlayerError::NoSuchSong { index: 2, count: 2 })
        ));
        assert!(matches!(
            p.open_with_gtl(&xmi(), &[1, 2, 3], ChipMode::Opl3),
            Err(PlayerError::Bank(_))
        ));
        assert_eq!(p.state(), PlayState::Stopped);
    }

    #[test]
    fn stopped_player_renders_silence() {
        let mut p = player();
        let mut buf = [123i16; 64];
        assert_eq!(p.render(&mut buf), 0);
        assert!(buf.iter().all(|&s| s == 0));
    }

    #[test]
    fn plays_then_finishes_at_song_end() {
        let mut p = player();
        p.play();
        assert_eq!(p.state(), PlayState::Playing);
        let mut total = 0usize;
        let mut peak = 0i16;
        let mut buf = vec![0i16; 4096];
        for _ in 0..200 {
            let n = p.render(&mut buf);
            total += n;
            peak = peak.max(buf.iter().map(|s| s.abs()).max().unwrap());
            if p.state() == PlayState::Stopped {
                break;
            }
        }
        assert!(p.is_finished());
        // 曲長 120 tick = 1 秒，誤差一個 tick。
        let secs = total as f64 / 48000.0;
        assert!((secs - 1.0).abs() < 0.02, "長度 {secs}");
        assert!(peak > 200, "有聲音，peak = {peak}");
        // 播完再 play 從頭重播。
        p.play();
        assert_eq!(p.state(), PlayState::Playing);
        assert!(!p.is_finished());
    }

    #[test]
    fn select_song_switches_and_stops() {
        let mut p = player();
        p.play();
        p.select_song(1).unwrap();
        assert_eq!(p.state(), PlayState::Stopped);
        assert_eq!(p.selected_song(), 1);
        assert!((p.song_seconds(1).unwrap() - 10.0 / 120.0).abs() < 1e-9);
        assert!((p.song_seconds(0).unwrap() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn pause_freezes_and_resume_continues() {
        let mut p = player();
        p.play();
        let mut buf = vec![0i16; 2000];
        assert_eq!(p.render(&mut buf), 1000);
        p.pause();
        assert_eq!(p.state(), PlayState::Paused);
        assert_eq!(p.render(&mut buf), 0);
        assert!(buf.iter().all(|&s| s == 0));
        p.play();
        assert_eq!(p.render(&mut buf), 1000);
        // 暫停不影響總長。
        let mut frames = 2000usize;
        while p.state() == PlayState::Playing {
            frames += p.render(&mut buf);
        }
        assert!((frames as f64 / 48000.0 - 1.0).abs() < 0.02, "{frames}");
    }

    #[test]
    fn stop_silences_and_play_restarts() {
        let mut p = player();
        p.play();
        let mut buf = vec![0i16; 4000];
        p.render(&mut buf);
        p.stop();
        assert_eq!(p.state(), PlayState::Stopped);
        assert_eq!(p.render(&mut buf), 0);
        p.play();
        let n = p.render(&mut buf);
        assert_eq!(n, 2000);
        // 從頭重播：第一批輸出與第一次相同（決定性）。
        let mut first = vec![0i16; 4000];
        let mut p2 = player();
        p2.play();
        p2.render(&mut first);
        assert_eq!(buf, first);
    }

    #[test]
    fn loop_keeps_playing_past_song_length() {
        let mut p = player();
        p.set_loop(true);
        p.play();
        let mut buf = vec![0i16; 48000 * 2];
        // 3 秒的輸出，曲長 1 秒。
        for _ in 0..3 {
            assert_eq!(p.render(&mut buf), 48000);
        }
        assert_eq!(p.state(), PlayState::Playing);
        assert!(!p.is_finished());
        assert!(p.loop_enabled());
    }

    #[test]
    fn volume_scales_output() {
        let mut full = player();
        full.play();
        let mut loud = vec![0i16; 8000];
        full.render(&mut loud);
        let mut half = player();
        half.set_volume(64);
        half.play();
        let mut soft = vec![0i16; 8000];
        half.render(&mut soft);
        let peak = |b: &[i16]| b.iter().map(|s| i32::from(*s).abs()).max().unwrap();
        assert!(peak(&loud) > 100);
        assert!(
            (peak(&soft) * 2 - peak(&loud)).abs() <= 2,
            "{} vs {}",
            peak(&soft),
            peak(&loud)
        );
        let mut mute = player();
        mute.set_volume(0);
        mute.play();
        let mut z = vec![1i16; 800];
        mute.render(&mut z);
        assert!(z.iter().all(|&s| s == 0));
        mute.set_volume(255);
        assert_eq!(mute.volume(), 128);
    }

    #[test]
    fn chip_gain_is_minus_three_db() {
        assert_eq!(apply_chip_gain(0), 0);
        assert_eq!(apply_chip_gain(32767), 23169);
        assert_eq!(apply_chip_gain(-32768), -23170);
        assert_eq!(apply_chip_gain(1000), 707);
        assert_eq!(apply_chip_gain(-1000), -707);
        let db = 20.0 * (f64::from(CHIP_OUTPUT_GAIN_NUM) / f64::from(CHIP_OUTPUT_GAIN_DEN)).log10();
        assert!((db + 3.0103).abs() < 0.001, "{db}");
    }

    #[test]
    fn render_f32_matches_i16() {
        let mut a = player();
        a.play();
        let mut i = vec![0i16; 6000];
        a.render(&mut i);
        let mut b = player();
        b.play();
        let mut f = vec![0f32; 6000];
        assert_eq!(b.render_f32(&mut f), 3000);
        for (x, y) in i.iter().zip(&f) {
            assert!((f32::from(*x) / 32768.0 - y).abs() < 1e-6);
        }
    }

    #[test]
    fn tick_schedule_is_exact_at_non_integer_rates() {
        // 44100 / 120 = 367.5：兩個 tick 共 735 框。曲長 1 秒應為 44100 框（誤差 < 1 tick）。
        let mut p = MusicPlayer::new(44100);
        p.open_with_gtl(&xmi(), &gtl(), ChipMode::Opl3).unwrap();
        p.play();
        let mut buf = vec![0i16; 2 * 4410];
        let mut total = 0;
        while p.state() == PlayState::Playing {
            total += p.render(&mut buf);
        }
        assert!((total as i64 - 44100).abs() <= 368, "{total}");
    }
}
