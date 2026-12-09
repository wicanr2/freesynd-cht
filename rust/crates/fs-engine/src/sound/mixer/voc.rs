// SPDX-License-Identifier: GPL-3.0-or-later
//! Creative Voice File（`.voc`）解碼。對應 C++ 版 `Mix_LoadWAV_RW` 內 SDL_mixer 的 `load_voc.c`。
//!
//! 原版 `SOUND-*.DAT`、`ISNDS-*.DAT` 的每個樣本都是完整的 VOC 檔（`SoundManager::loadSounds`
//! 改寫的第 0x1e 位元組就是第一個資料區塊的取樣率碼）。這裡只解出 8 位元無號 PCM 與取樣率，
//! 轉成輸出格式留給混音器。
//!
//! 解碼規則照 SDL_mixer 2.x 的 `voc_get_block`：
//!
//! | 區塊 | 處理 |
//! |---|---|
//! | 0 結束 | 停止 |
//! | 1 音訊資料 | 取樣率碼 `1000000 / (256 - 碼)`（截成 `u16`），編碼必須是 0（8 位元無號 PCM） |
//! | 2 資料接續 | 接在前一段後面 |
//! | 3 靜音 | 補 `0x80`；取樣率碼與前段不同時，依比例調整長度 |
//! | 4 標記、5 文字、6 迴圈開始、7 迴圈結束 | 略過 |
//! | 8 擴充 | 後面的資料區塊改用它的取樣率，並可宣告立體聲 |
//! | 9 16 位元資料與其他 | 不支援，回傳錯誤 |
//!
//! 與 SDL_mixer 的差異：標記區塊（4）依檔案宣告的區塊長度略過，SDL_mixer 在讀完 2 位元組後
//! 又多略過一次區塊長度（該版本的實作瑕疵，原版資料沒有標記區塊）。

use thiserror::Error;

/// VOC 檔頭簽章（含結尾的 0x1A）。
const SIGNATURE: &[u8; 20] = b"Creative Voice File\x1a";

/// 解碼錯誤。文字對應 SDL_mixer 設定的訊息。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum VocError {
    #[error("Unrecognized file type (not VOC)")]
    NotVoc,
    #[error("VOC Sample rate is zero?")]
    RateIsZero,
    #[error("VOC sample rate codes differ")]
    RateCodesDiffer,
    #[error("VOC decoder only interprets 8-bit data")]
    Not8Bit,
    #[error("VOC decoder doesn't interpret 16 bit data")]
    Data16,
    #[error("VOC decoder: unknown block type {0}")]
    UnknownBlock(u8),
    #[error("VOC file is truncated")]
    Truncated,
    #[error("VOC file has no sample data")]
    NoData,
}

/// 解出的樣本：8 位元無號 PCM（0x80 為靜音）。立體聲時左右交錯。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocSample {
    /// 取樣率（Hz）。
    pub rate: u32,
    /// 聲道數，1 或 2。
    pub channels: u8,
    /// 8 位元無號 PCM。
    pub data: Vec<u8>,
}

/// 讀取位置。讀不到足夠位元組回傳 None。
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn u16(&mut self) -> Option<u16> {
        let lo = u16::from(self.u8()?);
        let hi = u16::from(self.u8()?);
        Some(lo | (hi << 8))
    }

    fn u24(&mut self) -> Option<usize> {
        let a = usize::from(self.u8()?);
        let b = usize::from(self.u8()?);
        let c = usize::from(self.u8()?);
        Some(a | (b << 8) | (c << 16))
    }

    /// 取最多 `n` 位元組（檔案提早結束時取到檔尾），位置前進同樣的量。
    fn take_up_to(&mut self, n: usize) -> &'a [u8] {
        let start = self.pos.min(self.buf.len());
        let end = start.saturating_add(n).min(self.buf.len());
        self.pos = end;
        &self.buf[start..end]
    }
}

/// 解碼一個 VOC 檔。
pub fn parse_voc(file: &[u8]) -> Result<VocSample, VocError> {
    if file.len() < SIGNATURE.len() + 2 || &file[..SIGNATURE.len()] != SIGNATURE {
        return Err(VocError::NotVoc);
    }
    let mut r = Reader {
        buf: file,
        pos: SIGNATURE.len(),
    };
    let data_block_ofs = usize::from(r.u16().ok_or(VocError::Truncated)?);
    if data_block_ofs > file.len() {
        return Err(VocError::Truncated);
    }
    r.pos = data_block_ofs;

    // `rate_code` 是 SDL_mixer 的 `v->rate`：-1 表示尚未設定。
    let mut rate_code: i32 = -1;
    let mut has_extended = false;
    let mut channels: u8 = 1;
    let mut freq: u32 = 0;
    let mut out: Vec<u8> = Vec::new();
    let mut got_data = false;

    // 區塊迴圈：檔案提早結束視同結束（SDL_mixer：「assume that's the end of the file」）。
    while let Some(block) = r.u8() {
        if block == 0 {
            break;
        }
        let Some(len) = r.u24() else { break };
        match block {
            1 => {
                let code = r.u8().ok_or(VocError::Truncated)?;
                if !has_extended {
                    if code == 0 {
                        return Err(VocError::RateIsZero);
                    }
                    if rate_code != -1 && i32::from(code) != rate_code {
                        return Err(VocError::RateCodesDiffer);
                    }
                    rate_code = i32::from(code);
                    freq = u32::from((1_000_000.0 / f64::from(256 - rate_code)) as u16);
                    channels = 1;
                }
                if r.u8().ok_or(VocError::Truncated)? != 0 {
                    return Err(VocError::Not8Bit);
                }
                has_extended = false;
                out.extend_from_slice(r.take_up_to(len.saturating_sub(2)));
                got_data = true;
            }
            2 => {
                out.extend_from_slice(r.take_up_to(len));
                got_data = true;
            }
            3 => {
                let mut period = i64::from(r.u16().ok_or(VocError::Truncated)?);
                let code = r.u8().ok_or(VocError::Truncated)?;
                if code == 0 {
                    return Err(VocError::RateIsZero);
                }
                if rate_code != -1 && i32::from(code) != rate_code {
                    // 有些靜音封裝的檔案在靜音區塊寫了不同的取樣率碼，依比例調整長度。
                    let denom = 256 - i64::from(rate_code);
                    if denom != 0 {
                        period = (period * (256 - i64::from(code))) / denom;
                    }
                } else {
                    rate_code = i32::from(code);
                }
                out.resize(out.len() + period.max(0) as usize, 0x80);
                got_data = true;
            }
            4..=7 => {
                // 標記、文字、迴圈開始、迴圈結束：略過整個區塊。
                r.take_up_to(len);
            }
            8 => {
                // 擴充區塊：後面的資料區塊沿用這裡的取樣率。
                has_extended = true;
                let new_rate = u16::from_le_bytes([
                    r.u8().ok_or(VocError::Truncated)?,
                    r.u8().ok_or(VocError::Truncated)?,
                ]);
                if new_rate == 0 {
                    return Err(VocError::RateIsZero);
                }
                if rate_code != -1 && i32::from(new_rate) != rate_code {
                    return Err(VocError::RateCodesDiffer);
                }
                rate_code = i32::from(new_rate);
                if r.u8().ok_or(VocError::Truncated)? != 0 {
                    return Err(VocError::Not8Bit);
                }
                if r.u8().ok_or(VocError::Truncated)? != 0 {
                    channels = 2;
                }
                // 256000000 / (聲道數 * (65536 - 碼))，SDL_mixer 截成 u16。
                let denom = i64::from(channels) * (65536 - i64::from(rate_code));
                freq = (256_000_000_i64 / denom.max(1)) as u16 as u32;
            }
            9 => return Err(VocError::Data16),
            other => return Err(VocError::UnknownBlock(other)),
        }
    }

    if !got_data || freq == 0 {
        return Err(VocError::NoData);
    }
    Ok(VocSample {
        rate: freq,
        channels,
        data: out,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 合成用：標準 26 位元組檔頭。
    pub(crate) fn header() -> Vec<u8> {
        let mut v = SIGNATURE.to_vec();
        v.extend_from_slice(&0x001au16.to_le_bytes()); // 第一個區塊的偏移
        v.extend_from_slice(&0x010au16.to_le_bytes()); // 版本
        v.extend_from_slice(&0x1129u16.to_le_bytes()); // 版本的補數檢查碼
        v
    }

    fn block(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![kind];
        let n = body.len();
        v.extend_from_slice(&[
            (n & 0xff) as u8,
            ((n >> 8) & 0xff) as u8,
            ((n >> 16) & 0xff) as u8,
        ]);
        v.extend_from_slice(body);
        v
    }

    /// 合成用：單一資料區塊的 VOC。`code` 為取樣率碼，`pcm` 為 8 位元無號資料。
    pub(crate) fn simple_voc(code: u8, pcm: &[u8]) -> Vec<u8> {
        let mut v = header();
        let mut body = vec![code, 0];
        body.extend_from_slice(pcm);
        v.extend(block(1, &body));
        v.push(0);
        v
    }

    #[test]
    fn decodes_single_data_block() {
        // 0x9c → 1000000 / 100 = 10000 Hz。
        let v = simple_voc(0x9c, &[0x80, 0x90, 0xa0]);
        // 取樣率碼固定在第 0x1e 位元組，SoundManager 的取樣率改寫依賴這個位置。
        assert_eq!(v[0x1a], 1);
        assert_eq!(v[0x1e], 0x9c);
        let s = parse_voc(&v).unwrap();
        assert_eq!(s.rate, 10000);
        assert_eq!(s.channels, 1);
        assert_eq!(s.data, vec![0x80, 0x90, 0xa0]);
    }

    #[test]
    fn rate_codes_use_truncated_u16() {
        // 0x38 = 56 → 1000000 / 200 = 5000；0xa9 = 169 → 1000000 / 87 = 11494.25 → 11494。
        assert_eq!(parse_voc(&simple_voc(0x38, &[0x80])).unwrap().rate, 5000);
        assert_eq!(parse_voc(&simple_voc(0xa9, &[0x80])).unwrap().rate, 11494);
    }

    #[test]
    fn continuation_silence_and_skipped_blocks() {
        let mut v = header();
        let mut b1 = vec![0x9c, 0];
        b1.extend_from_slice(&[1, 2]);
        v.extend(block(1, &b1));
        v.extend(block(4, &[7, 0])); // 標記
        v.extend(block(5, b"hello\0")); // 文字
        v.extend(block(2, &[3, 4])); // 接續
        // 靜音 3 取樣，取樣率碼相同
        v.extend(block(3, &[3, 0, 0x9c]));
        v.extend(block(6, &[2, 0])); // 迴圈開始
        v.extend(block(7, &[])); // 迴圈結束
        v.push(0);
        let s = parse_voc(&v).unwrap();
        assert_eq!(s.data, vec![1, 2, 3, 4, 0x80, 0x80, 0x80]);
    }

    #[test]
    fn silence_with_other_rate_code_is_rescaled() {
        let mut v = header();
        v.extend(block(1, &[0x9c, 0, 9])); // 碼 156：256 - 156 = 100
        // 靜音碼 206：256 - 206 = 50；長度 100 * 50 / 100 = 50
        v.extend(block(3, &[100, 0, 206]));
        v.push(0);
        let s = parse_voc(&v).unwrap();
        assert_eq!(s.data.len(), 1 + 50);
    }

    #[test]
    fn differing_rate_codes_fail() {
        let mut v = header();
        v.extend(block(1, &[0x9c, 0, 1]));
        v.extend(block(1, &[0x9d, 0, 2]));
        v.push(0);
        assert_eq!(parse_voc(&v), Err(VocError::RateCodesDiffer));
    }

    #[test]
    fn extended_block_sets_rate_and_stereo() {
        let mut v = header();
        // 取樣率 = 256000000 / (聲道數 * (65536 - 碼))；碼 59731 時為 22049（截斷）。
        let code: u16 = 59731;
        let mut ext = code.to_le_bytes().to_vec();
        ext.push(0); // 8 位元
        ext.push(1); // 立體聲
        v.extend(block(8, &ext));
        v.extend(block(1, &[0, 0, 10, 20, 30, 40])); // 資料區塊的取樣率碼被忽略
        v.push(0);
        let s = parse_voc(&v).unwrap();
        assert_eq!(s.channels, 2);
        assert_eq!(s.rate, (256_000_000_i64 / (2 * (65536 - 59731))) as u32);
        assert_eq!(s.data, vec![10, 20, 30, 40]);
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(parse_voc(b"RIFF....WAVEfmt "), Err(VocError::NotVoc));
        assert_eq!(parse_voc(&[]), Err(VocError::NotVoc));
        // 16 位元編碼
        let mut v = header();
        v.extend(block(1, &[0x9c, 4, 1, 2]));
        v.push(0);
        assert_eq!(parse_voc(&v), Err(VocError::Not8Bit));
        // 區塊 9
        let mut v = header();
        v.extend(block(9, &[0; 12]));
        assert_eq!(parse_voc(&v), Err(VocError::Data16));
        // 取樣率碼 0
        assert_eq!(parse_voc(&simple_voc(0, &[1])), Err(VocError::RateIsZero));
        // 沒有資料
        let mut v = header();
        v.push(0);
        assert_eq!(parse_voc(&v), Err(VocError::NoData));
        // 未知區塊
        let mut v = header();
        v.extend(block(0x42, &[]));
        assert_eq!(parse_voc(&v), Err(VocError::UnknownBlock(0x42)));
    }

    #[test]
    fn truncated_data_block_keeps_what_is_there() {
        let mut v = simple_voc(0x9c, &[1, 2, 3, 4, 5, 6]);
        v.truncate(v.len() - 4); // 砍掉結束區塊與最後 3 個位元組
        let s = parse_voc(&v).unwrap();
        assert_eq!(s.data, vec![1, 2, 3]);
    }
}
