// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/missionbriefing.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/missionbriefing.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務簡報：情報與強化的價格、各級情報文字，以及小地圖與疊圖。
//!
//! 與 C++ 的差異：
//!
//! - C++ 的陣列有 10 格（`MAX_INFOS`、`MAX_ENHT`），資料超過時越界寫入；Rust 版忽略多出的項目並記錄錯誤。
//!   情報文字的迴圈跑到 `nb_infos` 為止（共 `nb_infos + 1` 段），所以文字陣列留 `MAX_INFOS + 1` 格。
//! - CP437 版找不到換行時 C++ 會解參考空指標；Rust 版回傳 `false`。
//! - UTF-8 版遇到無效位元組時 C++ 的 `utf8::next` 丟例外且不前進，造成無窮迴圈；Rust 版略過該位元組。
//! - `init_minimap` 的 C++ bug 照搬：武器擁有者的偏移換算成索引後又再換算一次（`(pin - 2) / 92` 兩次）。

use fs_engine::gfx::cp437::CP437_TO_UNICODE;
use fs_utils::common::read_le_uint16;

use super::level_data::LevelDataAll;
use super::map::{Map, MiniMap};

pub const MAX_INFOS: usize = 10;
pub const MAX_ENHT: usize = 10;

/// 對應 C++ `MissionBriefing`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionBriefing {
    a_briefing: Vec<String>,
    i_nb_infos: i32,
    a_info_costs: [i32; MAX_INFOS],
    i_nb_enhts: i32,
    a_enhts_costs: [i32; MAX_ENHT],
    minimap: Option<MiniMap>,
    minimap_overlay: Vec<u8>,
}

impl Default for MissionBriefing {
    fn default() -> Self {
        MissionBriefing::new()
    }
}

/// C 的 `atoi`：略過前導空白，讀可選正負號與十進位數字，遇到其他字元停止。
fn atoi(s: &[u8]) -> i32 {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut v: i64 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = v * 10 + (s[i] - b'0') as i64;
        if v > i32::MAX as i64 + 1 {
            v = i32::MAX as i64 + 1;
        }
        i += 1;
    }
    let v = if neg { -v } else { v };
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// C 字串：到第一個 0 為止。
fn c_str(data: &[u8]) -> &[u8] {
    match data.iter().position(|&b| b == 0) {
        Some(n) => &data[..n],
        None => data,
    }
}

impl MissionBriefing {
    pub fn new() -> MissionBriefing {
        MissionBriefing {
            a_briefing: vec![String::new(); MAX_INFOS + 1],
            i_nb_infos: 0,
            a_info_costs: [0; MAX_INFOS],
            i_nb_enhts: 0,
            a_enhts_costs: [0; MAX_ENHT],
            minimap: None,
            minimap_overlay: vec![MiniMap::OVERLAY_NONE; 128 * 128],
        }
    }

    fn push_info_cost(&mut self, v: i32) {
        if (self.i_nb_infos as usize) < MAX_INFOS {
            self.a_info_costs[self.i_nb_infos as usize] = v;
        } else {
            log::error!(target: "MissionBriefing", "too many info costs");
        }
        self.i_nb_infos += 1;
    }

    fn push_enht_cost(&mut self, v: i32) {
        if (self.i_nb_enhts as usize) < MAX_ENHT {
            self.a_enhts_costs[self.i_nb_enhts as usize] = v;
        } else {
            log::error!(target: "MissionBriefing", "too many enhancement costs");
        }
        self.i_nb_enhts += 1;
    }

    fn briefing_mut(&mut self, i: usize) -> Option<&mut String> {
        let r = self.a_briefing.get_mut(i);
        if r.is_none() {
            log::error!(target: "MissionBriefing", "briefing section {i} out of bound");
        }
        r
    }

    /// 對應 `loadBriefing`：原版 `missNN.dat`（CP437）。
    pub fn load_briefing(&mut self, mut data: Vec<u8>) -> bool {
        if data.is_empty() {
            return false;
        }
        let size = data.len();
        data[size - 1] = 0;
        let data = c_str(&data).to_vec();
        let at = |p: usize| -> u8 { data.get(p).copied().unwrap_or(0) };
        let next_line = |p: usize| -> Option<usize> {
            data[p.min(data.len())..].iter().position(|&b| b == b'\n').map(|n| p + n + 1)
        };

        let mut cur = 0usize;
        // 情報價格
        self.i_nb_infos = 0;
        while at(cur) != b'|' {
            self.push_info_cost(atoi(&data[cur.min(data.len())..]));
            let Some(n) = next_line(cur) else {
                log::error!(target: "MissionBriefing", "missing '|' after info costs");
                return false;
            };
            cur = n;
        }
        cur += 2;
        // 強化價格
        self.i_nb_enhts = 0;
        while at(cur) != b'|' {
            self.push_enht_cost(atoi(&data[cur.min(data.len())..]));
            let Some(n) = next_line(cur) else {
                log::error!(target: "MissionBriefing", "missing '|' after enhancement costs");
                return false;
            };
            cur = n;
        }
        cur += 2;

        let tmp: &[u8] = data.get(cur..).unwrap_or(&[]);
        let mut start = 0usize;
        for i in 0..(self.i_nb_infos + 1).max(0) as usize {
            let brief_cp437: &[u8] = match tmp.get(start..).and_then(|s| s.iter().position(|&b| b == b'|')) {
                Some(n) => {
                    let s = &tmp[start..start + n];
                    start = start + n + 2;
                    s
                }
                None => tmp.get(start..).unwrap_or(&[]),
            };
            let nb_infos = self.i_nb_infos;
            let Some(out) = self.briefing_mut(i) else { continue };
            if nb_infos >= 1 {
                out.push('\n');
            }
            let mut nb_lf = 0;
            for &c in brief_cp437 {
                let u8char = CP437_TO_UNICODE[c as usize];
                if u8char == 0x000A {
                    nb_lf += 1;
                } else {
                    if nb_lf > 1 {
                        out.push('\n');
                        out.push('\n');
                    } else if nb_lf == 1 {
                        out.push(' ');
                    }
                    out.push(char::from_u32(u8char).unwrap_or('\u{FFFD}'));
                    nb_lf = 0;
                }
            }
        }
        true
    }

    /// 對應 `loadBriefingUtf8`：中文化版的 `lang/chinese-tw/missNN.txt`（UTF-8，可有 `#` 註解行）。
    pub fn load_briefing_utf8(&mut self, mut data: Vec<u8>) -> bool {
        if data.is_empty() {
            return false;
        }
        let size = data.len();
        data[size - 1] = 0;
        let data = c_str(&data).to_vec();
        let at = |p: usize| -> u8 { data.get(p).copied().unwrap_or(0) };
        let mut cur = 0usize;

        // 略過開頭的註解與空行
        while at(cur) != 0 {
            if at(cur) == b'#' {
                match data[cur..].iter().position(|&b| b == b'\n') {
                    Some(n) => cur += n + 1,
                    None => {
                        cur = data.len();
                        break;
                    }
                }
            } else if at(cur) == b'\n' || at(cur) == b'\r' {
                cur += 1;
            } else {
                break;
            }
        }

        let read_costs = |cur: &mut usize, push: &mut dyn FnMut(i32)| {
            while at(*cur) != 0 && at(*cur) != b'|' {
                push(atoi(&data[*cur..]));
                match data[*cur..].iter().position(|&b| b == b'\n') {
                    Some(n) => *cur += n + 1,
                    None => break,
                }
            }
            if at(*cur) == b'|' {
                *cur += if at(*cur + 1) == b'\n' { 2 } else { 1 };
            }
        };

        self.i_nb_infos = 0;
        let mut infos = Vec::new();
        read_costs(&mut cur, &mut |v| infos.push(v));
        for v in infos {
            self.push_info_cost(v);
        }
        self.i_nb_enhts = 0;
        let mut enhts = Vec::new();
        read_costs(&mut cur, &mut |v| enhts.push(v));
        for v in enhts {
            self.push_enht_cost(v);
        }

        if at(cur) != 0 {
            let tmp: &[u8] = &data[cur..];
            let mut start = 0usize;
            for i in 0..(self.i_nb_infos + 1).max(0) as usize {
                let section: &[u8] = match tmp.get(start..).and_then(|s| s.iter().position(|&b| b == b'|')) {
                    Some(n) => {
                        let idx = start + n;
                        let s = &tmp[start..idx];
                        start = idx + if idx + 1 < tmp.len() && tmp[idx + 1] == b'\n' { 2 } else { 1 };
                        s
                    }
                    None => tmp.get(start..).unwrap_or(&[]),
                };
                let nb_infos = self.i_nb_infos;
                let Some(out) = self.briefing_mut(i) else { continue };
                if nb_infos >= 1 {
                    out.push('\n');
                }
                let mut nb_lf = 0;
                for chunk in section.utf8_chunks() {
                    for cp in chunk.valid().chars() {
                        if cp == '\n' {
                            nb_lf += 1;
                            continue;
                        }
                        if nb_lf > 1 {
                            out.push('\n');
                            out.push('\n');
                        } else if nb_lf == 1 {
                            out.push(' ');
                        }
                        nb_lf = 0;
                        out.push(cp);
                    }
                    if !chunk.invalid().is_empty() {
                        log::error!(target: "MissionBriefing", "invalid UTF-8 in briefing, skipped");
                    }
                }
            }
        }
        true
    }

    /// 對應 `init_minimap`：建立小地圖並依任務資料標出我方與敵方幹員的位置。
    pub fn init_minimap(&mut self, map: &Map, level_data: &LevelDataAll) {
        self.minimap = Some(MiniMap::new(map));
        self.minimap_overlay.iter_mut().for_each(|b| *b = MiniMap::OVERLAY_NONE);
        let ped_type_at = |idx: u32| -> u8 { level_data.people.get(idx as usize).map_or(0, |p| p.type_ped) };
        for i in 0..(128 * 128) as u32 {
            let mut pin = level_data.map_obj(i as usize) as u32;
            if (0x0002..0x5C02).contains(&pin) {
                // 行人
                if (0x0002..0x02e2).contains(&pin) {
                    // 我方幹員
                    self.minimap_overlay[i as usize] = MiniMap::OVERLAY_OUR_AGENT;
                } else if ped_type_at((pin - 2) / 92) == 2 {
                    // 敵方幹員
                    self.minimap_overlay[i as usize] = MiniMap::OVERLAY_ENEMY_AGENT;
                }
            } else if (0x9562..0xDD62).contains(&pin) {
                // 武器
                pin = (pin - 0x9562) / 36;
                let wref = &level_data.weapons[pin as usize];
                if wref.desc == 0x05 {
                    pin = read_le_uint16(&wref.offset_owner) as u32;
                    if pin != 0 {
                        pin = pin.wrapping_sub(2) / 92;
                        if pin > 7 {
                            // C++ 原樣：pin 已是索引，又再換算一次
                            if ped_type_at(pin.wrapping_sub(2) / 92) == 2 {
                                self.minimap_overlay[i as usize] = MiniMap::OVERLAY_ENEMY_AGENT;
                            }
                        } else {
                            self.minimap_overlay[i as usize] = MiniMap::OVERLAY_OUR_AGENT;
                        }
                    }
                }
            }
        }
    }

    pub fn nb_infos(&self) -> i32 {
        self.i_nb_infos
    }

    pub fn nb_enhts(&self) -> i32 {
        self.i_nb_enhts
    }

    pub fn info_cost(&self, info_idx: i32) -> i32 {
        if info_idx < self.i_nb_infos {
            return self.a_info_costs.get(info_idx as usize).copied().unwrap_or(0);
        }
        0
    }

    pub fn enhance_cost(&self, enh_idx: i32) -> i32 {
        if enh_idx < self.i_nb_enhts {
            return self.a_enhts_costs.get(enh_idx as usize).copied().unwrap_or(0);
        }
        0
    }

    /// 第 `info_lvl` 級情報的文字；超過已購買的級數時為空字串。
    pub fn briefing(&self, info_lvl: u8) -> &str {
        if (info_lvl as i32) <= self.i_nb_infos {
            self.a_briefing.get(info_lvl as usize).map_or("", String::as_str)
        } else {
            ""
        }
    }

    pub fn minimap(&self) -> Option<&MiniMap> {
        self.minimap.as_ref()
    }

    pub fn get_minimap_overlay(&self, x: i32, y: i32) -> u8 {
        let max_x = self.minimap.as_ref().map_or(0, MiniMap::max_x);
        self.minimap_overlay.get((x + y * max_x) as usize).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp437_format() {
        let mut b = MissionBriefing::new();
        let data = b"100\n200\n|\n50\n|\nfirst\nline\n\nsecond|\ninfo one|\ninfo two\x00".to_vec();
        assert!(b.load_briefing(data));
        assert_eq!(b.nb_infos(), 2);
        assert_eq!(b.nb_enhts(), 1);
        assert_eq!((b.info_cost(0), b.info_cost(1), b.info_cost(2)), (100, 200, 0));
        assert_eq!(b.enhance_cost(0), 50);
        assert_eq!(b.briefing(0), "\nfirst line\n\nsecond");
        assert_eq!(b.briefing(1), "\ninfo one");
        assert_eq!(b.briefing(2), "\ninfo two");
        assert_eq!(b.briefing(3), "");
    }

    #[test]
    fn utf8_format_with_comments() {
        let mut b = MissionBriefing::new();
        let data = "# 註解\n\n300\n|\n|\n第一段\n文字|\n第二段\u{0}".as_bytes().to_vec();
        assert!(b.load_briefing_utf8(data));
        assert_eq!(b.nb_infos(), 1);
        assert_eq!(b.nb_enhts(), 0);
        assert_eq!(b.info_cost(0), 300);
        assert_eq!(b.briefing(0), "\n第一段 文字");
        assert_eq!(b.briefing(1), "\n第二段");
        // 無效位元組被略過，不會卡住
        let mut c = MissionBriefing::new();
        assert!(c.load_briefing_utf8(b"|\n|\nab\xFFcd\x00".to_vec()));
        assert_eq!(c.briefing(0), "abcd");
    }

    #[test]
    fn atoi_like_c() {
        assert_eq!(atoi(b"  42abc"), 42);
        assert_eq!(atoi(b"-7\n"), -7);
        assert_eq!(atoi(b"|"), 0);
    }
}
