// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/animationloader.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/animationloader.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 把動畫檔讀進 [`AnimationManager`]。[`OriginalFilesAnimationLoader`] 讀原版的 `HELE-0.ANI`、`HFRA-0.ANI`、`HSTA-0.ANI`；
//! [`CustomFilesAnimationLoader`] 讀同目錄下的開放格式文字檔 `HELE-0.TXT`、`HFRA-0.TXT`、`HSTA-0.TXT`（遊戲內沒有使用）。
//!
//! 與 C++ 的差異：
//! - 文字檔載入器以內建的小型掃描器重現 `sscanf` 的 `%i`、`%lu`、`%hu`、`%c`。一行解析到中途失敗時，
//!   已讀到的欄位保留，其餘欄位維持預設值，與 `sscanf` 相同；沒讀到 `%c` 時旗標視為不翻轉（C++ 讀未初始化的變數）。
//! - 文字檔每行以 `\n` 切開，不限制 1024 位元組（`fgets` 會把更長的行切成多筆）。

use crate::common::InitializationFailed;
use crate::gfx::animation_manager::{AnimationManager, GameSpriteFrame, GameSpriteFrameElement};
use fs_utils::common::{read_le_int16, read_le_uint16};
use fs_utils::io::file::FilePaths;
use std::io::Read;

/// 負責載入全部動畫並放進 [`AnimationManager`]。
pub trait AnimationLoader {
    /// 把動畫載入 `anim_mgr`。檔案有問題時回傳 `InitializationFailed`。
    fn load_animations(&self, paths: &FilePaths, anim_mgr: &mut AnimationManager) -> Result<(), InitializationFailed>;
}

/// 從原版遊戲檔載入。
#[derive(Debug, Clone, Copy, Default)]
pub struct OriginalFilesAnimationLoader;

/// 一個元素在原檔中佔的位元組數。
const ELEMENT_STRUCT_SIZE: usize = 10;
/// 一個影格在原檔中佔的位元組數。
const FRAME_STRUCT_SIZE: usize = 8;
/// 動畫索引在原檔中佔的位元組數。
const INDEX_STRUCT_SIZE: usize = 2;

impl AnimationLoader for OriginalFilesAnimationLoader {
    fn load_animations(&self, paths: &FilePaths, anim_mgr: &mut AnimationManager) -> Result<(), InitializationFailed> {
        // 載入影格元素
        let data = paths
            .load_original_file("HELE-0.ANI")
            .ok()
            .filter(|d| d.len() % ELEMENT_STRUCT_SIZE == 0)
            .ok_or_else(|| InitializationFailed("Error in reading file HELE-0.ANI".to_string()))?;
        let count = data.len() / ELEMENT_STRUCT_SIZE;
        for i in 0..count {
            let s = &data[i * ELEMENT_STRUCT_SIZE..];
            let mut e = GameSpriteFrameElement { sprite: read_le_uint16(s) as i32, ..Default::default() };
            debug_assert!(e.sprite % 6 == 0);
            e.sprite /= 6;
            e.off_x = read_le_int16(&s[2..]) as i32;
            e.off_y = read_le_int16(&s[4..]) as i32;
            e.flipped = read_le_uint16(&s[6..]) != 0;
            e.next_element = read_le_uint16(&s[8..]) as usize;
            debug_assert!(e.next_element < count);
            anim_mgr.add_frame_element(e);
        }

        // 載入影格
        let data = paths
            .load_original_file("HFRA-0.ANI")
            .ok()
            .filter(|d| d.len() % FRAME_STRUCT_SIZE == 0)
            .ok_or_else(|| InitializationFailed("Error in reading file HFRA-0.ANI".to_string()))?;
        let count = data.len() / FRAME_STRUCT_SIZE;
        for i in 0..count {
            let s = &data[i * FRAME_STRUCT_SIZE..];
            let frame = GameSpriteFrame {
                first_element: read_le_uint16(s) as usize,
                width: s[2] as i32,
                height: s[3] as i32,
                flags: read_le_uint16(&s[4..]) as i32,
                next_frame: read_le_uint16(&s[6..]) as usize,
            };
            debug_assert!(frame.next_frame < count);
            anim_mgr.add_frame(frame);
        }

        // 載入索引
        let data = paths
            .load_original_file("HSTA-0.ANI")
            .ok()
            .filter(|d| d.len() % INDEX_STRUCT_SIZE == 0)
            .ok_or_else(|| InitializationFailed("Error in reading file HSTA-0.ANI".to_string()))?;
        for i in 0..data.len() / INDEX_STRUCT_SIZE {
            anim_mgr.add_frames_animation(read_le_uint16(&data[i * INDEX_STRUCT_SIZE..]));
        }
        Ok(())
    }
}

/// 從自訂檔（開放格式的文字檔）載入。自訂檔必須與原版檔放在同一個資料夾。
#[derive(Debug, Clone, Copy, Default)]
pub struct CustomFilesAnimationLoader;

/// `sscanf` 風格的掃描器，只支援這個檔案用到的轉換。
struct Scanner<'a> {
    s: &'a [u8],
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn new(s: &'a [u8]) -> Scanner<'a> {
        Scanner { s, pos: 0 }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.s.len() && self.s[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    /// 數字字元的值（到 `base` 為止），不是數字回傳 `None`。
    fn digit(c: u8, base: u32) -> Option<u32> {
        (c as char).to_digit(base)
    }

    /// `%i`：可有正負號，`0x` 開頭為 16 進位，`0` 開頭為 8 進位，否則 10 進位。結果為 `long`（64 位元）。
    fn int_auto(&mut self) -> Option<i64> {
        self.skip_ws();
        let start = self.pos;
        let mut p = self.pos;
        let mut neg = false;
        if p < self.s.len() && (self.s[p] == b'+' || self.s[p] == b'-') {
            neg = self.s[p] == b'-';
            p += 1;
        }
        let mut base = 10;
        if p + 2 < self.s.len()
            && self.s[p] == b'0'
            && (self.s[p + 1] | 0x20) == b'x'
            && Self::digit(self.s[p + 2], 16).is_some()
        {
            base = 16;
            p += 2;
        } else if p < self.s.len() && self.s[p] == b'0' {
            base = 8;
        }
        let digits_start = p;
        let mut v: u64 = 0;
        while p < self.s.len() {
            match Self::digit(self.s[p], base) {
                Some(d) => {
                    v = v.wrapping_mul(base as u64).wrapping_add(d as u64);
                    p += 1;
                }
                None => break,
            }
        }
        if p == digits_start {
            self.pos = start;
            return None;
        }
        self.pos = p;
        let v = v as i64;
        Some(if neg { v.wrapping_neg() } else { v })
    }

    /// `%lu` 與 `%hu`：10 進位，可有正負號（負數繞回）。
    fn uint_dec(&mut self) -> Option<u64> {
        self.skip_ws();
        let start = self.pos;
        let mut p = self.pos;
        let mut neg = false;
        if p < self.s.len() && (self.s[p] == b'+' || self.s[p] == b'-') {
            neg = self.s[p] == b'-';
            p += 1;
        }
        let digits_start = p;
        let mut v: u64 = 0;
        while p < self.s.len() && self.s[p].is_ascii_digit() {
            v = v.wrapping_mul(10).wrapping_add((self.s[p] - b'0') as u64);
            p += 1;
        }
        if p == digits_start {
            self.pos = start;
            return None;
        }
        self.pos = p;
        Some(if neg { v.wrapping_neg() } else { v })
    }

    /// `%c`：不略過空白，取一個位元組。
    fn ch(&mut self) -> Option<u8> {
        let c = self.s.get(self.pos).copied()?;
        self.pos += 1;
        Some(c)
    }
}

/// 以 `\n` 為界取每一行（含換行），行首為 `#` 的略過。
fn data_lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split_inclusive(|&b| b == b'\n').filter(|l| l.first() != Some(&b'#'))
}

/// 讀整個原版資料夾下的檔案，失敗回傳以 `name` 組成的錯誤。
fn read_custom_file(paths: &FilePaths, name: &str) -> Result<Vec<u8>, InitializationFailed> {
    let mut fp =
        paths.open_original_file(name).ok_or_else(|| InitializationFailed(format!("Cannot read file {name}")))?;
    let mut buf = Vec::new();
    fp.read_to_end(&mut buf).map_err(|_| InitializationFailed(format!("Cannot read file {name}")))?;
    Ok(buf)
}

impl AnimationLoader for CustomFilesAnimationLoader {
    fn load_animations(&self, paths: &FilePaths, anim_mgr: &mut AnimationManager) -> Result<(), InitializationFailed> {
        let text = read_custom_file(paths, "HELE-0.TXT")?;
        for line in data_lines(&text) {
            let mut element = GameSpriteFrameElement::default();
            let mut sc = Scanner::new(line);
            // sscanf(line, "%i %i %i %c %lu", ...)：失敗時停在失敗的欄位。
            'fields: {
                let Some(v) = sc.int_auto() else { break 'fields };
                element.sprite = v as i32;
                let Some(v) = sc.int_auto() else { break 'fields };
                element.off_x = v as i32;
                let Some(v) = sc.int_auto() else { break 'fields };
                element.off_y = v as i32;
                sc.skip_ws();
                let Some(flipped) = sc.ch() else { break 'fields };
                element.flipped = flipped == b'f';
                let Some(v) = sc.uint_dec() else { break 'fields };
                element.next_element = v as usize;
            }
            anim_mgr.add_frame_element(element);
        }

        let text = read_custom_file(paths, "HFRA-0.TXT")?;
        for line in data_lines(&text) {
            let mut frame = GameSpriteFrame::default();
            let mut sc = Scanner::new(line);
            // sscanf(line, "%lu %i %i %i %lu", ...)
            'fields: {
                let Some(v) = sc.uint_dec() else { break 'fields };
                frame.first_element = v as usize;
                let Some(v) = sc.int_auto() else { break 'fields };
                frame.width = v as i32;
                let Some(v) = sc.int_auto() else { break 'fields };
                frame.height = v as i32;
                let Some(v) = sc.int_auto() else { break 'fields };
                frame.flags = v as i32;
                let Some(v) = sc.uint_dec() else { break 'fields };
                frame.next_frame = v as usize;
            }
            anim_mgr.add_frame(frame);
        }

        let text = read_custom_file(paths, "HSTA-0.TXT")?;
        for line in data_lines(&text) {
            // sscanf(line, "%hu", &index)：讀不到時 index 未初始化，這裡視為 0。
            let index = Scanner::new(line).uint_dec().unwrap_or(0) as u16;
            anim_mgr.add_frames_animation(index);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::testutil::original_paths;
    use std::path::PathBuf;

    #[test]
    fn scanner_int_auto_bases() {
        let mut s = Scanner::new(b"  42 -7 0x1F 010 +5 abc");
        assert_eq!(s.int_auto(), Some(42));
        assert_eq!(s.int_auto(), Some(-7));
        assert_eq!(s.int_auto(), Some(31));
        assert_eq!(s.int_auto(), Some(8));
        assert_eq!(s.int_auto(), Some(5));
        assert_eq!(s.int_auto(), None);
        let mut s = Scanner::new(b"0");
        assert_eq!(s.int_auto(), Some(0));
        let mut s = Scanner::new(b"0x");
        assert_eq!(s.int_auto(), Some(0), "0x 後面沒有 16 進位數字：只讀 0");
    }

    #[test]
    fn scanner_unsigned_and_char() {
        let mut s = Scanner::new(b" 12 -1 f");
        assert_eq!(s.uint_dec(), Some(12));
        assert_eq!(s.uint_dec(), Some(u64::MAX));
        assert_eq!(s.uint_dec(), None);
        s.skip_ws();
        assert_eq!(s.ch(), Some(b'f'));
        assert_eq!(s.ch(), None);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fs-engine-anim-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn custom_loader_parses_text_files() {
        let dir = temp_dir("custom");
        std::fs::write(
            dir.join("HELE-0.TXT"),
            "# sprite off_x off_y flipped next\n6 1 2 f 1\n0x10 -3 4 n 0\nbad line\n",
        )
        .unwrap();
        std::fs::write(dir.join("HFRA-0.TXT"), "# first w h flags next\n0 32 16 256 1\n1 32 16 0 0\n").unwrap();
        std::fs::write(dir.join("HSTA-0.TXT"), "0\n# comment\n1\n").unwrap();
        let paths = FilePaths::new("./data/", dir.clone(), PathBuf::new(), ".");
        let mut m = AnimationManager::new();
        CustomFilesAnimationLoader.load_animations(&paths, &mut m).unwrap();
        let e = m.elements();
        assert_eq!(e.len(), 3);
        assert_eq!(e[0], GameSpriteFrameElement { sprite: 6, off_x: 1, off_y: 2, flipped: true, next_element: 1 });
        assert_eq!(e[1], GameSpriteFrameElement { sprite: 16, off_x: -3, off_y: 4, flipped: false, next_element: 0 });
        // 解析失敗的行：保留預設值，仍會新增一筆
        assert_eq!(e[2], GameSpriteFrameElement::default());
        assert_eq!(
            m.frames()[0],
            GameSpriteFrame { first_element: 0, width: 32, height: 16, flags: 256, next_frame: 1 }
        );
        assert_eq!(m.frames()[1].next_frame, 0);
        assert_eq!(m.first_frame_per_anim(), [0, 1]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn custom_loader_missing_file_is_error() {
        let dir = temp_dir("missing");
        let paths = FilePaths::new("./data/", dir.clone(), PathBuf::new(), ".");
        let mut m = AnimationManager::new();
        let err = CustomFilesAnimationLoader.load_animations(&paths, &mut m).unwrap_err();
        assert_eq!(err.0, "Cannot read file HELE-0.TXT");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn original_loader_rejects_bad_sizes() {
        let dir = temp_dir("orig");
        // HELE-0.ANI 長度 11 不是 10 的倍數
        std::fs::write(dir.join("hele-0.ani"), [0u8; 11]).unwrap();
        let paths = FilePaths::new("./data/", dir.clone(), PathBuf::new(), ".");
        let mut m = AnimationManager::new();
        let err = OriginalFilesAnimationLoader.load_animations(&paths, &mut m).unwrap_err();
        assert_eq!(err.0, "Error in reading file HELE-0.ANI");
        // 缺檔
        std::fs::remove_file(dir.join("hele-0.ani")).unwrap();
        let err = OriginalFilesAnimationLoader.load_animations(&paths, &mut m).unwrap_err();
        assert_eq!(err.0, "Error in reading file HELE-0.ANI");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn original_loader_decodes_records() {
        let dir = temp_dir("orig2");
        // 2 個元素：sprite 12（÷6=2）、位移 (-1, 5)、翻轉、next 1；sprite 0、(0,0)、不翻轉、next 0。
        let mut hele = Vec::new();
        for (spr, x, y, fl, next) in [(12u16, -1i16, 5i16, 1u16, 1u16), (0, 0, 0, 0, 0)] {
            hele.extend_from_slice(&spr.to_le_bytes());
            hele.extend_from_slice(&x.to_le_bytes());
            hele.extend_from_slice(&y.to_le_bytes());
            hele.extend_from_slice(&fl.to_le_bytes());
            hele.extend_from_slice(&next.to_le_bytes());
        }
        // 2 個影格
        let mut hfra = Vec::new();
        for (first, w, h, flags, next) in [(0u16, 30u8, 20u8, 0x0100u16, 1u16), (1, 31, 21, 0, 0)] {
            hfra.extend_from_slice(&first.to_le_bytes());
            hfra.push(w);
            hfra.push(h);
            hfra.extend_from_slice(&flags.to_le_bytes());
            hfra.extend_from_slice(&next.to_le_bytes());
        }
        let hsta = [0u8, 0, 1, 0];
        std::fs::write(dir.join("hele-0.ani"), hele).unwrap();
        std::fs::write(dir.join("hfra-0.ani"), hfra).unwrap();
        std::fs::write(dir.join("hsta-0.ani"), hsta).unwrap();
        let paths = FilePaths::new("./data/", dir.clone(), PathBuf::new(), ".");
        let mut m = AnimationManager::new();
        OriginalFilesAnimationLoader.load_animations(&paths, &mut m).unwrap();
        assert_eq!(
            m.elements()[0],
            GameSpriteFrameElement { sprite: 2, off_x: -1, off_y: 5, flipped: true, next_element: 1 }
        );
        assert_eq!(
            m.frames()[0],
            GameSpriteFrame { first_element: 0, width: 30, height: 20, flags: 0x0100, next_frame: 1 }
        );
        assert_eq!(m.frames()[1].width, 31);
        assert_eq!(m.first_frame_per_anim(), [0, 1]);
        assert!(m.check_tables().is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn original_data_tables_are_consistent() {
        let Some(paths) = original_paths() else {
            eprintln!("略過：沒有設定 FSR_SYND_DATA");
            return;
        };
        let mut m = AnimationManager::new();
        OriginalFilesAnimationLoader.load_animations(&paths, &mut m).unwrap();
        assert!(m.check_tables().is_ok());
        assert_eq!(m.get_num_anims(), 1970);
    }
}
