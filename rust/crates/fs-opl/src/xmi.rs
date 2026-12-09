// SPDX-License-Identifier: GPL-3.0-or-later
//! Miles Sound System（AIL 2）的 XMIDI（`.XMI`）檔解析。
//!
//! 取代 C++ 版 libADLMIDI 內建的 `cvt_xmi2mid`。檔案結構與語意的依據：
//! John Miles 公開的 AIL V2.14 原始碼（`XMIDI.ASM` 的 `find_seq`、`register_seq`、
//! `XMIDI_note_on`、`XMIDI_meta`、`serve_driver`），以及 ModdingWiki 的 XMI Format 條目。
//!
//! ```text
//! FORM XDIR            ; 選用。內含 INFO（u16 小端：曲數）
//! CAT  XMID            ; 內含一首或多首 FORM XMID
//!   FORM XMID
//!     TIMB             ; 選用。u16 小端：筆數，之後每筆 (patch, bank) 各一位元組
//!     RBRN             ; 選用。u16 小端：筆數，之後每筆 (id u16 小端, offset u32 小端)
//!     EVNT             ; 事件資料，必為最後一個區塊
//! ```
//!
//! 區塊長度為 32 位元大端，不含區塊名與長度欄。EVNT 內的位元組串：
//!
//! - 高位元為 0（`< 0x80`）：間隔（delay），單位是 1/120 秒的 tick。連續多個間隔位元組相加。
//! - 高位元為 1：MIDI 事件。不使用 running status。`0x80` 與 `0x90` 都是帶長度的 note-on，
//!   後面接 note、velocity，再接 MIDI 變長數字表示的持續 tick 數。XMI 沒有 note-off。
//! - `0xFF`：meta 事件（型別、變長長度、資料）。`0xF0`／`0xF7`：sysex（變長長度、資料）。
//!
//! 時間基準固定是每秒 120 tick。檔內的 tempo meta（`FF 51`）只影響 AIL 的拍數與小節計數，
//! 不改變播放速度，本模組照存但不使用。

use thiserror::Error;

/// AIL 的時間基準：每秒 120 個 interval。
pub const TICKS_PER_SECOND: u32 = 120;

/// XMI 解析錯誤。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum XmiError {
    /// 檔案開頭不是 `FORM XDIR`、`CAT XMID` 或 `FORM XMID`。
    #[error("不是 XMI 檔（開頭不是 FORM XDIR／CAT XMID／FORM XMID）")]
    BadSignature,
    /// 區塊長度超出檔案範圍或資料被截斷。
    #[error("XMI 資料被截斷（位移 {offset}）")]
    Truncated {
        /// 發生截斷的位元組位移。
        offset: usize,
    },
    /// 檔內找不到任何 FORM XMID。
    #[error("XMI 內沒有 FORM XMID 曲目")]
    NoSongs,
    /// FORM XMID 內沒有 EVNT 區塊。
    #[error("第 {song} 首缺少 EVNT 區塊")]
    MissingEvnt {
        /// 曲目索引（從 0 起算）。
        song: usize,
    },
}

/// TIMB 區塊的一筆：此曲需要的音色（GTL 的 patch／bank 編號）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimbreRef {
    /// 音色編號 0 到 127。bank 為 127 時是打擊樂的 MIDI note 編號。
    pub patch: u8,
    /// 音色庫編號 0 到 127。
    pub bank: u8,
}

/// RBRN 區塊的一筆：分支目的地（供 AIL 的 `branch_index` 使用，本實作只保存）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchPoint {
    /// 分支編號，對應控制器 120 的值。
    pub id: u16,
    /// 相對於 EVNT 資料起點的位元組位移。
    pub offset: u32,
}

/// XMI 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmiEvent {
    /// 帶持續時間的 note-on。持續 tick 數到期後由 AIL 補送 note-off。
    NoteOn {
        /// MIDI 聲道 0 到 15。
        channel: u8,
        /// 音高 0 到 127。
        key: u8,
        /// 力度 0 到 127。
        velocity: u8,
        /// 持續時間，單位 tick（1/120 秒）。
        duration: u32,
    },
    /// 控制器變更。
    Controller {
        /// MIDI 聲道。
        channel: u8,
        /// 控制器編號。
        controller: u8,
        /// 值。
        value: u8,
    },
    /// 換音色。
    Program {
        /// MIDI 聲道。
        channel: u8,
        /// 音色編號。
        program: u8,
    },
    /// 彈音輪。`lsb` 與 `msb` 各 7 位元。
    PitchBend {
        /// MIDI 聲道。
        channel: u8,
        /// 低 7 位元。
        lsb: u8,
        /// 高 7 位元。
        msb: u8,
    },
    /// 單音觸後。
    KeyPressure {
        /// MIDI 聲道。
        channel: u8,
        /// 音高。
        key: u8,
        /// 壓力值。
        pressure: u8,
    },
    /// 聲道觸後。
    ChannelPressure {
        /// MIDI 聲道。
        channel: u8,
        /// 壓力值。
        pressure: u8,
    },
    /// 系統專用訊息。`status` 為 `0xF0` 或 `0xF7`。
    SysEx {
        /// 狀態位元組。
        status: u8,
        /// 資料。
        data: Vec<u8>,
    },
    /// meta 事件。`kind` 為 meta 型別，例如 `0x2F` 結束、`0x51` tempo、`0x58` 拍號。
    Meta {
        /// meta 型別。
        kind: u8,
        /// 資料。
        data: Vec<u8>,
    },
}

impl XmiEvent {
    /// 是否為 `FF 2F` 曲終事件。
    pub fn is_end_of_track(&self) -> bool {
        matches!(self, XmiEvent::Meta { kind: 0x2F, .. })
    }
}

/// 帶絕對時間的 XMI 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedXmiEvent {
    /// 此事件的絕對時間，單位 tick。第一個事件前若有間隔，tick 即為該間隔。
    pub tick: u32,
    /// 事件本體。
    pub event: XmiEvent,
}

/// 一首曲子（一個 FORM XMID）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmiSong {
    /// TIMB 區塊內容；沒有此區塊時為空。
    pub timbres: Vec<TimbreRef>,
    /// RBRN 區塊內容；沒有此區塊時為空。
    pub branches: Vec<BranchPoint>,
    /// EVNT 事件，依檔內順序排列，`tick` 單調不減。
    pub events: Vec<TimedXmiEvent>,
}

impl XmiSong {
    /// 事件內最後一個 tick（含 note-on 的持續時間）。
    pub fn last_tick(&self) -> u32 {
        self.events
            .iter()
            .map(|e| match e.event {
                XmiEvent::NoteOn { duration, .. } => e.tick.saturating_add(duration),
                _ => e.tick,
            })
            .max()
            .unwrap_or(0)
    }

    /// 曲長（秒），不含迴圈展開：最後一個事件或最後一個音結束的時間。
    pub fn duration_seconds(&self) -> f64 {
        f64::from(self.last_tick()) / f64::from(TICKS_PER_SECOND)
    }

    /// 各種事件的數量，供統計與對拍使用。
    pub fn stats(&self) -> SongStats {
        let mut s = SongStats::default();
        for e in &self.events {
            match &e.event {
                XmiEvent::NoteOn { .. } => s.note_ons += 1,
                XmiEvent::Controller { .. } => s.controllers += 1,
                XmiEvent::Program { .. } => s.programs += 1,
                XmiEvent::PitchBend { .. } => s.pitch_bends += 1,
                XmiEvent::KeyPressure { .. } | XmiEvent::ChannelPressure { .. } => s.pressures += 1,
                XmiEvent::SysEx { .. } => s.sysex += 1,
                XmiEvent::Meta { .. } => s.metas += 1,
            }
        }
        s
    }
}

/// [`XmiSong::stats`] 的結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SongStats {
    /// note-on 數量（每個也對應一個 note-off）。
    pub note_ons: usize,
    /// 控制器變更數量。
    pub controllers: usize,
    /// 換音色數量。
    pub programs: usize,
    /// 彈音輪數量。
    pub pitch_bends: usize,
    /// 觸後數量（單音與聲道）。
    pub pressures: usize,
    /// sysex 數量。
    pub sysex: usize,
    /// meta 數量。
    pub metas: usize,
}

/// 解析後的 XMI 檔。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmiFile {
    /// INFO 區塊宣告的曲數；沒有 INFO 時為 `None`。
    pub declared_songs: Option<u16>,
    /// 全部曲子，依檔內順序。
    pub songs: Vec<XmiSong>,
}

fn be32(d: &[u8], p: usize) -> Result<u32, XmiError> {
    d.get(p..p + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(XmiError::Truncated { offset: p })
}

fn le16(d: &[u8], p: usize) -> Result<u16, XmiError> {
    d.get(p..p + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or(XmiError::Truncated { offset: p })
}

fn le32(d: &[u8], p: usize) -> Result<u32, XmiError> {
    d.get(p..p + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(XmiError::Truncated { offset: p })
}

fn tag(d: &[u8], p: usize) -> Option<[u8; 4]> {
    d.get(p..p + 4).map(|b| [b[0], b[1], b[2], b[3]])
}

/// 區塊 `(id, 資料起點, 資料終點)`。長度超出檔尾時截到檔尾。
fn chunk_at(d: &[u8], p: usize) -> Result<([u8; 4], usize, usize), XmiError> {
    let id = tag(d, p).ok_or(XmiError::Truncated { offset: p })?;
    let len = be32(d, p + 4)? as usize;
    let start = p + 8;
    let end = start.saturating_add(len).min(d.len());
    Ok((id, start, end))
}

/// 區塊結束後的下一個位置。IFF 規定奇數長度補 1 位元組；AIL 不補。
/// 兩者都可能出現在實際檔案，下一個位置若不是英文字母開頭就試另一種。
fn next_chunk_pos(d: &[u8], end: usize, odd: bool) -> usize {
    let plausible = |p: usize| {
        tag(d, p).is_some_and(|t| t.iter().all(|b| b.is_ascii_alphabetic() || *b == b' '))
    };
    if odd && !plausible(end) && plausible(end + 1) {
        end + 1
    } else {
        end
    }
}

impl XmiFile {
    /// 解析整個 XMI 檔。
    ///
    /// 接受 `FORM XDIR` 後接 `CAT XMID` 的標準佈局，也接受只有一個 `FORM XMID` 的檔案
    /// （AIL 的 `find_seq` 同樣接受）。
    pub fn parse(data: &[u8]) -> Result<Self, XmiError> {
        let mut file = XmiFile::default();
        let mut pos = 0usize;
        let mut saw_any = false;
        while pos + 12 <= data.len() {
            let (id, start, end) = chunk_at(data, pos)?;
            let form_type = tag(data, start);
            match (&id, form_type.as_ref()) {
                (b"FORM", Some(b"XDIR")) => {
                    saw_any = true;
                    // 子區塊：INFO。
                    let mut p = start + 4;
                    while p + 8 <= end {
                        let (cid, cs, ce) = chunk_at(data, p)?;
                        if &cid == b"INFO" {
                            file.declared_songs = Some(le16(data, cs)?);
                        }
                        p = next_chunk_pos(data, ce, (ce - cs) % 2 == 1);
                    }
                }
                (b"CAT ", Some(b"XMID")) => {
                    saw_any = true;
                    let mut p = start + 4;
                    while p + 12 <= end {
                        let (fid, fs, fe) = chunk_at(data, p)?;
                        if &fid == b"FORM" && tag(data, fs).as_ref() == Some(b"XMID") {
                            let idx = file.songs.len();
                            file.songs.push(parse_form_xmid(data, fs + 4, fe, idx)?);
                        }
                        p = next_chunk_pos(data, fe, (fe - fs) % 2 == 1);
                    }
                }
                (b"FORM", Some(b"XMID")) => {
                    saw_any = true;
                    let idx = file.songs.len();
                    file.songs.push(parse_form_xmid(data, start + 4, end, idx)?);
                }
                _ => {
                    if !saw_any {
                        return Err(XmiError::BadSignature);
                    }
                }
            }
            let next = next_chunk_pos(data, end, (end - start) % 2 == 1);
            if next <= pos {
                break;
            }
            pos = next;
        }
        if !saw_any {
            return Err(XmiError::BadSignature);
        }
        if file.songs.is_empty() {
            return Err(XmiError::NoSongs);
        }
        Ok(file)
    }
}

fn parse_form_xmid(
    data: &[u8],
    mut p: usize,
    end: usize,
    song: usize,
) -> Result<XmiSong, XmiError> {
    let mut out = XmiSong::default();
    let mut found_evnt = false;
    while p + 8 <= end {
        let (id, cs, ce) = chunk_at(data, p)?;
        let ce = ce.min(end);
        match &id {
            b"TIMB" => {
                let n = le16(data, cs)? as usize;
                for i in 0..n {
                    let q = cs + 2 + i * 2;
                    if q + 2 > ce {
                        break;
                    }
                    out.timbres.push(TimbreRef {
                        patch: data[q],
                        bank: data[q + 1],
                    });
                }
            }
            b"RBRN" => {
                let n = le16(data, cs)? as usize;
                for i in 0..n {
                    let q = cs + 2 + i * 6;
                    if q + 6 > ce {
                        break;
                    }
                    out.branches.push(BranchPoint {
                        id: le16(data, q)?,
                        offset: le32(data, q + 2)?,
                    });
                }
            }
            b"EVNT" => {
                out.events = parse_evnt(&data[cs..ce]);
                found_evnt = true;
                break; // EVNT 必為最後一個區塊
            }
            _ => {}
        }
        p = next_chunk_pos(data, ce, (ce - cs) % 2 == 1);
    }
    if !found_evnt {
        return Err(XmiError::MissingEvnt { song });
    }
    Ok(out)
}

/// MIDI 變長數字：高位元組在前，高位元為 1 表示後面還有。回傳 `(值, 下一個位置)`。
fn read_vlq(d: &[u8], mut p: usize) -> Option<(u32, usize)> {
    let mut v: u32 = 0;
    for _ in 0..5 {
        let b = *d.get(p)?;
        p += 1;
        v = (v << 7) | u32::from(b & 0x7F);
        if b & 0x80 == 0 {
            return Some((v, p));
        }
    }
    None
}

/// 解析 EVNT 資料（不含區塊標頭）。遇到 `FF 2F` 或資料結尾停止。
/// 資料損毀（長度超出）時，保留已解出的事件。
fn parse_evnt(d: &[u8]) -> Vec<TimedXmiEvent> {
    let mut events = Vec::new();
    let mut p = 0usize;
    let mut tick: u32 = 0;
    while p < d.len() {
        let b = d[p];
        if b < 0x80 {
            // AIL 把 0 當 1 tick 等待：`interval_cnt = 0` 之後下一次服務才再 `dec`。
            tick = tick.saturating_add(u32::from(b.max(1)));
            p += 1;
            continue;
        }
        let ch = b & 0x0F;
        let get = |i: usize| d.get(p + i).copied();
        match b & 0xF0 {
            0x80 | 0x90 => {
                let (Some(key), Some(vel)) = (get(1), get(2)) else {
                    break;
                };
                let Some((dur, np)) = read_vlq(d, p + 3) else {
                    break;
                };
                events.push(TimedXmiEvent {
                    tick,
                    event: XmiEvent::NoteOn {
                        channel: ch,
                        key: key & 0x7F,
                        velocity: vel & 0x7F,
                        duration: dur,
                    },
                });
                p = np;
            }
            0xA0 => {
                let (Some(k), Some(v)) = (get(1), get(2)) else {
                    break;
                };
                events.push(TimedXmiEvent {
                    tick,
                    event: XmiEvent::KeyPressure {
                        channel: ch,
                        key: k,
                        pressure: v,
                    },
                });
                p += 3;
            }
            0xB0 => {
                let (Some(c), Some(v)) = (get(1), get(2)) else {
                    break;
                };
                events.push(TimedXmiEvent {
                    tick,
                    event: XmiEvent::Controller {
                        channel: ch,
                        controller: c,
                        value: v,
                    },
                });
                p += 3;
            }
            0xC0 => {
                let Some(pr) = get(1) else { break };
                events.push(TimedXmiEvent {
                    tick,
                    event: XmiEvent::Program {
                        channel: ch,
                        program: pr,
                    },
                });
                p += 2;
            }
            0xD0 => {
                let Some(v) = get(1) else { break };
                events.push(TimedXmiEvent {
                    tick,
                    event: XmiEvent::ChannelPressure {
                        channel: ch,
                        pressure: v,
                    },
                });
                p += 2;
            }
            0xE0 => {
                let (Some(l), Some(m)) = (get(1), get(2)) else {
                    break;
                };
                events.push(TimedXmiEvent {
                    tick,
                    event: XmiEvent::PitchBend {
                        channel: ch,
                        lsb: l,
                        msb: m,
                    },
                });
                p += 3;
            }
            _ => {
                // 0xF0 到 0xFF。AIL 以低 4 位元是否為 0xF 區分 meta 與 sysex。
                if ch == 0x0F {
                    let Some(kind) = get(1) else { break };
                    let Some((len, np)) = read_vlq(d, p + 2) else {
                        break;
                    };
                    let end = np.saturating_add(len as usize).min(d.len());
                    let data = d[np..end].to_vec();
                    let eot = kind == 0x2F;
                    events.push(TimedXmiEvent {
                        tick,
                        event: XmiEvent::Meta { kind, data },
                    });
                    p = end;
                    if eot {
                        break;
                    }
                } else {
                    let Some((len, np)) = read_vlq(d, p + 1) else {
                        break;
                    };
                    let end = np.saturating_add(len as usize).min(d.len());
                    events.push(TimedXmiEvent {
                        tick,
                        event: XmiEvent::SysEx {
                            status: b,
                            data: d[np..end].to_vec(),
                        },
                    });
                    p = end;
                }
            }
        }
    }
    events
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 合成用：組出一個 IFF 區塊。
    pub(crate) fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend_from_slice(&(body.len() as u32).to_be_bytes());
        v.extend_from_slice(body);
        if body.len() % 2 == 1 {
            v.push(0);
        }
        v
    }

    pub(crate) fn form(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut inner = kind.to_vec();
        inner.extend_from_slice(body);
        let mut v = b"FORM".to_vec();
        v.extend_from_slice(&(inner.len() as u32).to_be_bytes());
        v.extend_from_slice(&inner);
        v
    }

    /// 合成用曲子：`(TIMB 清單, EVNT 位元組)`。
    pub(crate) type TestSong = (Vec<(u8, u8)>, Vec<u8>);

    /// 合成用：`FORM XDIR` + `CAT XMID`，每首曲子由 `(timb, evnt)` 給定。
    pub(crate) fn build_xmi(songs: &[TestSong]) -> Vec<u8> {
        let mut out = form(
            b"XDIR",
            &chunk(b"INFO", &(songs.len() as u16).to_le_bytes()),
        );
        let mut cat_body = b"XMID".to_vec();
        for (timb, evnt) in songs {
            let mut body = Vec::new();
            let mut t = (timb.len() as u16).to_le_bytes().to_vec();
            for (p, b) in timb {
                t.push(*p);
                t.push(*b);
            }
            body.extend(chunk(b"TIMB", &t));
            body.extend(chunk(b"EVNT", evnt));
            cat_body.extend(form(b"XMID", &body));
        }
        let mut cat = b"CAT ".to_vec();
        cat.extend_from_slice(&(cat_body.len() as u32).to_be_bytes());
        cat.extend(cat_body);
        out.extend(cat);
        out
    }

    #[test]
    fn parses_synthetic_two_songs() {
        // 曲 0：program、note-on(duration 0x81 0x00 = 128)、delay 16、controller、EOT
        let evnt0 = vec![
            0xC0, 0x05, 0x90, 60, 100, 0x81, 0x00, 0x10, 0xB0, 7, 99, 0xFF, 0x2F, 0x00,
        ];
        let evnt1 = vec![0x90, 61, 90, 0x05, 0xFF, 0x2F, 0x00];
        let data = build_xmi(&[(vec![(5, 0), (0x26, 0x7F)], evnt0), (vec![], evnt1)]);
        let f = XmiFile::parse(&data).unwrap();
        assert_eq!(f.declared_songs, Some(2));
        assert_eq!(f.songs.len(), 2);
        let s0 = &f.songs[0];
        assert_eq!(
            s0.timbres,
            vec![
                TimbreRef { patch: 5, bank: 0 },
                TimbreRef {
                    patch: 0x26,
                    bank: 0x7F
                }
            ]
        );
        assert_eq!(s0.events.len(), 4);
        assert_eq!(
            s0.events[0],
            TimedXmiEvent {
                tick: 0,
                event: XmiEvent::Program {
                    channel: 0,
                    program: 5
                }
            }
        );
        assert_eq!(
            s0.events[1].event,
            XmiEvent::NoteOn {
                channel: 0,
                key: 60,
                velocity: 100,
                duration: 128
            }
        );
        assert_eq!(s0.events[2].tick, 16);
        assert!(s0.events[3].event.is_end_of_track());
        assert_eq!(s0.last_tick(), 128);
        assert!((s0.duration_seconds() - 128.0 / 120.0).abs() < 1e-9);
        assert_eq!(f.songs[1].events.len(), 2);
    }

    #[test]
    fn consecutive_delay_bytes_add_up() {
        // 7F 22 = 0x7F + 0x22 = 161 tick（XMI 的間隔是相加，不是 7 位元串接）。
        let evnt = vec![0x7F, 0x22, 0xB0, 1, 2, 0xFF, 0x2F, 0x00];
        let data = build_xmi(&[(vec![], evnt)]);
        let f = XmiFile::parse(&data).unwrap();
        assert_eq!(f.songs[0].events[0].tick, 161);
    }

    #[test]
    fn zero_delay_byte_counts_as_one_tick() {
        let evnt = vec![0x00, 0xB0, 1, 2, 0xFF, 0x2F, 0x00];
        let data = build_xmi(&[(vec![], evnt)]);
        let f = XmiFile::parse(&data).unwrap();
        assert_eq!(f.songs[0].events[0].tick, 1);
    }

    #[test]
    fn parses_meta_and_sysex() {
        let evnt = vec![
            0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20, // tempo
            0xF0, 0x03, 1, 2, 0xF7, // sysex
            0xFF, 0x2F, 0x00,
        ];
        let data = build_xmi(&[(vec![], evnt)]);
        let f = XmiFile::parse(&data).unwrap();
        let ev = &f.songs[0].events;
        assert_eq!(
            ev[0].event,
            XmiEvent::Meta {
                kind: 0x51,
                data: vec![0x07, 0xA1, 0x20]
            }
        );
        assert_eq!(
            ev[1].event,
            XmiEvent::SysEx {
                status: 0xF0,
                data: vec![1, 2, 0xF7]
            }
        );
        assert_eq!(f.songs[0].stats().metas, 2);
        assert_eq!(f.songs[0].stats().sysex, 1);
    }

    #[test]
    fn single_form_xmid_without_cat() {
        let evnt = vec![0x90, 60, 100, 4, 0xFF, 0x2F, 0x00];
        let body = chunk(b"EVNT", &evnt);
        let data = form(b"XMID", &body);
        let f = XmiFile::parse(&data).unwrap();
        assert_eq!(f.songs.len(), 1);
        assert_eq!(f.declared_songs, None);
    }

    #[test]
    fn odd_sized_chunk_padding_is_tolerated() {
        // TIMB 內容為 2 + 2*1 = 4 位元組（偶數）。這裡造一個奇數長度的 RBRN 前置區塊。
        let mut body = chunk(b"TIMB", &[1, 0, 9, 0]);
        body.extend(chunk(b"JUNK", &[1, 2, 3])); // 奇數長度，後面補 1 位元組
        body.extend(chunk(b"EVNT", &[0x90, 60, 100, 4, 0xFF, 0x2F, 0x00]));
        let data = form(b"XMID", &body);
        let f = XmiFile::parse(&data).unwrap();
        assert_eq!(f.songs[0].timbres.len(), 1);
        assert_eq!(f.songs[0].events.len(), 2);
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        assert_eq!(
            XmiFile::parse(b"RIFFxxxxxxxxxxxxxxxx"),
            Err(XmiError::BadSignature)
        );
        assert!(XmiFile::parse(&[]).is_err());
        let evnt = vec![0x90, 60, 100, 4, 0xFF, 0x2F, 0x00];
        let mut data = build_xmi(&[(vec![], evnt)]);
        data.truncate(data.len() - 20);
        // 截斷後仍應回傳錯誤或已解出的部分，不得 panic。
        let _ = XmiFile::parse(&data);
    }

    #[test]
    fn missing_evnt_is_reported() {
        let body = chunk(b"TIMB", &[0, 0]);
        let data = form(b"XMID", &body);
        assert_eq!(
            XmiFile::parse(&data),
            Err(XmiError::MissingEvnt { song: 0 })
        );
    }

    #[test]
    fn truncated_event_stream_keeps_prefix() {
        // note-on 後面的 duration 缺失。
        let evnt = vec![0xB0, 7, 100, 0x90, 60, 100];
        let data = build_xmi(&[(vec![], evnt)]);
        let f = XmiFile::parse(&data).unwrap();
        assert_eq!(f.songs[0].events.len(), 1);
    }
}
