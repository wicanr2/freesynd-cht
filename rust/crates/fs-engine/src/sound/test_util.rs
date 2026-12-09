// SPDX-License-Identifier: GPL-3.0-or-later
//! 測試共用：合成 XMI 與音色庫、記錄呼叫的假 `Audio`、WAV 寫出。
//!
//! 全部是合成資料，不含任何原版資料的位元組。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use fs_opl::Bank;

use crate::sound::audio::{Audio, EChannel, EFormat, EFrequency};
use crate::sound::sound::Sound;

// ---- 合成 XMI 與 GTL（格式同 fs-opl 的單元測試） ----

fn iff_chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend_from_slice(&(body.len() as u32).to_be_bytes());
    v.extend_from_slice(body);
    if body.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn iff_form(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut inner = kind.to_vec();
    inner.extend_from_slice(body);
    let mut v = b"FORM".to_vec();
    v.extend_from_slice(&(inner.len() as u32).to_be_bytes());
    v.extend_from_slice(&inner);
    v
}

/// 合成曲子：`(TIMB 清單, EVNT 位元組)`。
pub(crate) type TestSong = (Vec<(u8, u8)>, Vec<u8>);

/// `FORM XDIR` 加 `CAT XMID`，每首曲子由 [`TestSong`] 給定。
pub(crate) fn build_xmi(songs: &[TestSong]) -> Vec<u8> {
    let mut out = iff_form(
        b"XDIR",
        &iff_chunk(b"INFO", &(songs.len() as u16).to_le_bytes()),
    );
    let mut cat_body = b"XMID".to_vec();
    for (timb, evnt) in songs {
        let mut body = Vec::new();
        let mut t = (timb.len() as u16).to_le_bytes().to_vec();
        for (p, b) in timb {
            t.push(*p);
            t.push(*b);
        }
        body.extend(iff_chunk(b"TIMB", &t));
        body.extend(iff_chunk(b"EVNT", evnt));
        cat_body.extend(iff_form(b"XMID", &body));
    }
    let mut cat = b"CAT ".to_vec();
    cat.extend_from_slice(&(cat_body.len() as u32).to_be_bytes());
    cat.extend(cat_body);
    out.extend(cat);
    out
}

/// GTL 音色庫。
pub(crate) fn build_gtl(entries: &[(u8, u8, Vec<u8>)]) -> Vec<u8> {
    let header_len = entries.len() * 6 + 2;
    let mut head = Vec::new();
    let mut body = Vec::new();
    for (patch, bank, t) in entries {
        head.push(*patch);
        head.push(*bank);
        head.extend_from_slice(&((header_len + body.len()) as u32).to_le_bytes());
        body.extend_from_slice(t);
    }
    head.extend_from_slice(&[0xFF, 0xFF]);
    head.extend(body);
    head
}

/// 2-op 音色。
fn timbre2(transpose: u8, seed: u8) -> Vec<u8> {
    let mut v = vec![14, 0, transpose];
    v.extend_from_slice(&[0x21 + seed, 0x10 + seed, 0xF0, 0x77, 0x01]);
    v.push(0x06 | (seed & 1));
    v.extend_from_slice(&[0x21, 0x00, 0xF2, 0x57, 0x00]);
    v
}

/// 合成音色庫：三個 2-op 旋律音色。
pub(crate) fn synthetic_gtl() -> Vec<u8> {
    build_gtl(&[
        (0, 0, timbre2(0, 1)),
        (1, 0, timbre2(0, 0)),
        (2, 0, timbre2(0, 0)),
    ])
}

/// 合成 XMI：兩首。第 0 首 1 秒（C4 持續 0.5 秒），第 1 首約 0.083 秒。
pub(crate) fn synthetic_xmi() -> Vec<u8> {
    let evnt = vec![0xC0, 1, 0x90, 60, 100, 0x3C, 0x3C, 0x3C, 0xFF, 0x2F, 0x00];
    let evnt2 = vec![0xC0, 2, 0x90, 64, 100, 0x0A, 0x0A, 0xFF, 0x2F, 0x00];
    build_xmi(&[(vec![(1, 0)], evnt), (vec![(2, 0)], evnt2)])
}

/// 解析合成音色庫。
pub(crate) fn synthetic_bank() -> Bank {
    Bank::parse(&synthetic_gtl(), fs_opl::ChipMode::Opl3).expect("合成音色庫可解析")
}

// ---- 暫存目錄 ----

/// 在系統暫存目錄下建立一個乾淨的子目錄。
pub(crate) fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fsr-sound-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建立暫存目錄");
    dir
}

// ---- WAV 輸出（供 #[ignore] 的聽測使用） ----

/// 寫 16 位元交錯 PCM 的 WAV。`samples` 範圍 -1.0 到 1.0。
pub(crate) fn write_wav(
    path: &Path,
    rate: u32,
    channels: u16,
    samples: &[f32],
) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data_len = (samples.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&channels.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * u32::from(channels) * 2).to_le_bytes())?;
    f.write_all(&(channels * 2).to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        f.write_all(&v.to_le_bytes())?;
    }
    f.flush()
}

// ---- 假 Audio ----

/// `FakeAudio` 記錄的狀態。
#[derive(Default)]
pub(crate) struct FakeState {
    /// 依序記錄每個呼叫，例如 `"set_sound_volume 100 -1"`。
    pub log: Vec<String>,
    /// `Sound::load_sound` 收到的資料，依 `create_sound` 的順序。
    pub loaded: Vec<Vec<u8>>,
    pub sound_volume: i32,
    pub music_volume: i32,
    /// 各樣本的 `set_volume` 值，索引為 `create_sound` 的順序。
    pub sample_volumes: Vec<Option<i32>>,
    /// 收到的 `open_file` XMI 位元組長度。
    pub opened_xmi_sizes: Vec<usize>,
    pub open_file_result: bool,
}

/// 記錄所有呼叫的 `Audio`。最大音量 128，音量不夾住也不平均（單一值）。
pub(crate) struct FakeAudio {
    pub initialized: AtomicBool,
    pub state: Arc<Mutex<FakeState>>,
}

impl FakeAudio {
    pub fn new(initialized: bool) -> FakeAudio {
        FakeAudio {
            initialized: AtomicBool::new(initialized),
            state: Arc::new(Mutex::new(FakeState {
                open_file_result: true,
                ..Default::default()
            })),
        }
    }

    pub fn log(&self) -> Vec<String> {
        self.state.lock().unwrap().log.clone()
    }

    pub fn clear_log(&self) {
        self.state.lock().unwrap().log.clear();
    }
}

struct FakeSound {
    index: usize,
    state: Arc<Mutex<FakeState>>,
}

impl Sound for FakeSound {
    fn play(&self, channel: i32, loops: i32) {
        self.state
            .lock()
            .unwrap()
            .log
            .push(format!("play #{} {channel} {loops}", self.index));
    }

    fn stop(&self, channel: i32) {
        self.state
            .lock()
            .unwrap()
            .log
            .push(format!("sound_stop #{} {channel}", self.index));
    }

    fn set_volume(&mut self, volume: i32) -> bool {
        let mut s = self.state.lock().unwrap();
        s.sample_volumes[self.index] = Some(volume);
        s.log
            .push(format!("sample_volume #{} {volume}", self.index));
        true
    }

    fn load_sound(&mut self, sound_data: &[u8]) -> bool {
        let mut s = self.state.lock().unwrap();
        s.loaded[self.index] = sound_data.to_vec();
        true
    }
}

impl Audio for FakeAudio {
    fn init(&self, _f: EFrequency, _fmt: EFormat, _c: EChannel, _chunk: i32) -> bool {
        self.initialized.store(true, Ordering::SeqCst);
        true
    }

    fn is_initialized(&self) -> bool {
        self.initialized.load(Ordering::SeqCst)
    }

    fn quit(&self) -> bool {
        self.initialized.store(false, Ordering::SeqCst);
        true
    }

    fn max_volume(&self) -> i32 {
        128
    }

    fn set_music_volume(&self, volume: i32) {
        let mut s = self.state.lock().unwrap();
        s.music_volume = volume.clamp(0, 128);
        s.log.push(format!("set_music_volume {volume}"));
    }

    fn music_volume(&self) -> i32 {
        self.state.lock().unwrap().music_volume
    }

    fn set_sound_volume(&self, volume: i32, channel: i32) {
        let mut s = self.state.lock().unwrap();
        if volume >= 0 {
            s.sound_volume = volume.min(128);
        }
        s.log.push(format!("set_sound_volume {volume} {channel}"));
    }

    fn sound_volume(&self, _channel: i32) -> i32 {
        self.state.lock().unwrap().sound_volume
    }

    fn stop_sound(&self, channel: i32) {
        self.state
            .lock()
            .unwrap()
            .log
            .push(format!("stop_sound {channel}"));
    }

    fn create_sound(&self) -> Box<dyn Sound> {
        let mut s = self.state.lock().unwrap();
        let index = s.loaded.len();
        s.loaded.push(Vec::new());
        s.sample_volumes.push(None);
        Box::new(FakeSound {
            index,
            state: self.state.clone(),
        })
    }

    fn open_file(&self, xmi: &[u8], _bank: &Bank) -> bool {
        let mut s = self.state.lock().unwrap();
        s.opened_xmi_sizes.push(xmi.len());
        s.log.push(format!("open_file {}", xmi.len()));
        s.open_file_result
    }

    fn play_music(&self, song_nb: i32, loop_song: bool) {
        self.state
            .lock()
            .unwrap()
            .log
            .push(format!("play_music {song_nb} {loop_song}"));
    }

    fn stop_music(&self) {
        self.state
            .lock()
            .unwrap()
            .log
            .push("stop_music".to_string());
    }

    fn pause_music(&self) {
        self.state
            .lock()
            .unwrap()
            .log
            .push("pause_music".to_string());
    }

    fn resume_music(&self) {
        self.state
            .lock()
            .unwrap()
            .log
            .push("resume_music".to_string());
    }
}
