// SPDX-License-Identifier: GPL-3.0-or-later
//! AIL 全域音色庫（Global Timbre Library，GTL）讀取。
//!
//! 檔案是 `SAMPLE.AD`（Ad Lib／OPL2）或 `SAMPLE.OPL`（OPL3）。格式依據 John Miles 公開的
//! AIL V2.14 原始碼（`YAMAHA.INC` 的 `BNK`、`OPL3BNK` 結構）與 ModdingWiki 的
//! Global Timbre Library 條目：
//!
//! ```text
//! 標頭陣列：每筆 6 位元組 { patch: u8, bank: u8, offset: u32 小端 }，以 0xFFFF 結尾。
//!           offset 從檔頭算起。
//! 音色陣列：每筆 { length: u16 小端（含 length 欄本身）, transpose: u8,
//!           mod_AVEKM, mod_KSLTL, mod_AD, mod_SR, mod_WS, fb_c,
//!           car_AVEKM, car_KSLTL, car_AD, car_SR, car_WS }       length = 14：2-op
//!           OPL3 的 4-op 音色再接第二組 { mod 五位元組, fb_c, car 五位元組 }   length = 25
//! ```
//!
//! bank 0 到 126 是旋律音色，bank 127（`0x7F`）是打擊樂：patch 是 MIDI note 編號，
//! `transpose` 欄改為實際發聲的固定音高。
//!
//! 玩家原版的 `SAMPLE.AD` 與 `SAMPLE.OPL` 在極道梟雄中內容相同，只含 2-op 音色。

use std::collections::BTreeMap;

use thiserror::Error;

/// 音色庫對應的晶片模式。決定驅動程式的聲部數：OPL2 為 9 個聲部，OPL3 為 18 個。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChipMode {
    /// YM3812（Ad Lib）。單聲道，9 個聲部，只接受 2-op 音色。
    Opl2,
    /// YMF262（Sound Blaster Pro 2 與之後的 OPL3）。立體聲，18 個聲部，接受 2-op 與 4-op。
    #[default]
    Opl3,
}

/// 音色庫解析錯誤。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BankError {
    /// 標頭陣列不完整（沒有 0xFFFF 結尾或被截斷）。
    #[error("GTL 標頭陣列不完整（位移 {offset}）")]
    BadHeader {
        /// 發生問題的位元組位移。
        offset: usize,
    },
    /// 標頭內的 patch 編號大於 127。
    #[error("GTL 標頭的 patch 編號 {patch} 超出 0 到 127")]
    BadPatch {
        /// 讀到的 patch 編號。
        patch: u8,
    },
    /// 音色資料位移超出檔案範圍。
    #[error("GTL 音色資料位移 {offset} 超出檔案（長度 {len}）")]
    OffsetOutOfRange {
        /// 標頭記載的位移。
        offset: u32,
        /// 檔案長度。
        len: usize,
    },
    /// 沒有解出任何音色。
    #[error("GTL 內沒有可用的音色")]
    Empty,
}

/// 一個運算元（operator）的五個暫存器值。位元定義同 Yamaha OPL。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OperatorParams {
    /// 暫存器 0x20：AM、VIB、EG 類型、KSR、頻率倍數。
    pub avekm: u8,
    /// 暫存器 0x40：KSL（高 2 位元）與輸出等級 TL（低 6 位元，0 最大聲）。
    pub ksl_tl: u8,
    /// 暫存器 0x60：Attack（高 4 位元）與 Decay。
    pub attack_decay: u8,
    /// 暫存器 0x80：Sustain Level（高 4 位元）與 Release。
    pub sustain_release: u8,
    /// 暫存器 0xE0：波形選擇。
    pub wave: u8,
}

/// 一個音色。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Timbre {
    /// 轉調半音數（以有號數解讀）。打擊樂音色則是固定發聲的 MIDI note 編號。
    pub transpose: u8,
    /// 調變器（modulator）。
    pub modulator: OperatorParams,
    /// 暫存器 0xC0 的回授與連接位元。4-op 音色的 bit 7 存第二組的連接位元。
    pub feedback_connection: u8,
    /// 載波器（carrier）。
    pub carrier: OperatorParams,
    /// 4-op 音色的第二組運算元；2-op 音色為 `None`。
    pub second_pair: Option<SecondPair>,
}

/// 4-op 音色的第二組（`OPL3BNK` 結構的後半）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecondPair {
    /// 調變器。
    pub modulator: OperatorParams,
    /// 這個欄位存在於檔案內，AIL 驅動不讀它。
    pub feedback_connection: u8,
    /// 載波器。
    pub carrier: OperatorParams,
}

impl Timbre {
    /// 轉調半音數，有號。
    pub fn transpose_signed(&self) -> i8 {
        self.transpose as i8
    }

    /// 是否為 4-op 音色。
    pub fn is_four_op(&self) -> bool {
        self.second_pair.is_some()
    }
}

const BNK_SIZE: usize = 14;
const OPL3BNK_SIZE: usize = 25;
/// 打擊樂音色的 bank 編號。
pub const PERCUSSION_BANK: u8 = 0x7F;

/// 解析後的 AIL 音色庫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bank {
    mode: ChipMode,
    /// 鍵：`(bank << 8) | patch`。
    timbres: BTreeMap<u16, Timbre>,
    skipped: usize,
}

fn key(patch: u8, bank: u8) -> u16 {
    (u16::from(bank) << 8) | u16::from(patch)
}

fn operator(d: &[u8]) -> OperatorParams {
    OperatorParams {
        avekm: d[0],
        ksl_tl: d[1],
        attack_decay: d[2],
        sustain_release: d[3],
        wave: d[4],
    }
}

impl Bank {
    /// 解析 GTL 檔。`mode` 由呼叫端依檔名決定（`.AD` 為 [`ChipMode::Opl2`]，`.OPL` 為 [`ChipMode::Opl3`]）。
    ///
    /// OPL2 模式下 4-op 音色（`length = 25`）略過。長度不是 14 或 25 的音色（Tandy、PC 喇叭等
    /// 其他 AIL 驅動使用）也略過，數量見 [`Bank::skipped`]。
    pub fn parse(data: &[u8], mode: ChipMode) -> Result<Self, BankError> {
        let mut heads: Vec<(u8, u8, u32)> = Vec::new();
        let mut p = 0usize;
        loop {
            let (Some(&a), Some(&b)) = (data.get(p), data.get(p + 1)) else {
                return Err(BankError::BadHeader { offset: p });
            };
            if a == 0xFF || b == 0xFF {
                break;
            }
            let Some(h) = data.get(p..p + 6) else {
                return Err(BankError::BadHeader { offset: p });
            };
            if h[0] > 127 {
                return Err(BankError::BadPatch { patch: h[0] });
            }
            heads.push((h[0], h[1], u32::from_le_bytes([h[2], h[3], h[4], h[5]])));
            p += 6;
        }

        let mut timbres = BTreeMap::new();
        let mut skipped = 0usize;
        for (patch, bank, offset) in heads {
            let off = offset as usize;
            let Some(len_bytes) = data.get(off..off + 2) else {
                return Err(BankError::OffsetOutOfRange {
                    offset,
                    len: data.len(),
                });
            };
            let length = usize::from(u16::from_le_bytes([len_bytes[0], len_bytes[1]]));
            let supported = match mode {
                ChipMode::Opl2 => length == BNK_SIZE,
                ChipMode::Opl3 => length == BNK_SIZE || length == OPL3BNK_SIZE,
            };
            let Some(body) = data.get(off..off + length).filter(|_| supported) else {
                skipped += 1;
                continue;
            };
            let mut t = Timbre {
                transpose: body[2],
                modulator: operator(&body[3..8]),
                feedback_connection: body[8],
                carrier: operator(&body[9..14]),
                second_pair: None,
            };
            if length == OPL3BNK_SIZE {
                t.second_pair = Some(SecondPair {
                    modulator: operator(&body[14..19]),
                    feedback_connection: body[19],
                    carrier: operator(&body[20..25]),
                });
            }
            timbres.insert(key(patch, bank), t);
        }
        if timbres.is_empty() {
            return Err(BankError::Empty);
        }
        Ok(Bank {
            mode,
            timbres,
            skipped,
        })
    }

    /// 晶片模式。
    pub fn mode(&self) -> ChipMode {
        self.mode
    }

    /// 查音色。`bank` 為 [`PERCUSSION_BANK`] 時 `patch` 是打擊樂的 MIDI note。
    pub fn timbre(&self, patch: u8, bank: u8) -> Option<&Timbre> {
        self.timbres.get(&key(patch, bank))
    }

    /// 音色總數。
    pub fn len(&self) -> usize {
        self.timbres.len()
    }

    /// 是否沒有任何音色。[`Bank::parse`] 成功時一定為 `false`。
    pub fn is_empty(&self) -> bool {
        self.timbres.is_empty()
    }

    /// 旋律音色數（bank 不是 127）。
    pub fn melodic_count(&self) -> usize {
        self.timbres
            .keys()
            .filter(|k| (**k >> 8) as u8 != PERCUSSION_BANK)
            .count()
    }

    /// 打擊樂音色數（bank 127）。
    pub fn percussion_count(&self) -> usize {
        self.len() - self.melodic_count()
    }

    /// 4-op 音色數。
    pub fn four_op_count(&self) -> usize {
        self.timbres.values().filter(|t| t.is_four_op()).count()
    }

    /// 因長度不被目前模式支援而略過的音色數。
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// 依序走訪 `(patch, bank, 音色)`，順序為 bank 升冪再 patch 升冪。
    pub fn iter(&self) -> impl Iterator<Item = (u8, u8, &Timbre)> {
        self.timbres
            .iter()
            .map(|(k, t)| (*k as u8, (*k >> 8) as u8, t))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 合成用：依 `(patch, bank, 音色位元組)` 組出 GTL 檔。音色位元組需含 length 欄。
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

    /// 合成用：2-op 音色，欄位值取可辨識的數字。
    pub(crate) fn timbre2(transpose: u8, seed: u8) -> Vec<u8> {
        let mut v = vec![14, 0, transpose];
        v.extend_from_slice(&[0x21 + seed, 0x10 + seed, 0xF0, 0x77, 0x01]); // mod
        v.push(0x06 | (seed & 1)); // fb_c
        v.extend_from_slice(&[0x21, 0x00, 0xF2, 0x57, 0x00]); // car
        v
    }

    pub(crate) fn timbre4(transpose: u8) -> Vec<u8> {
        let mut v = timbre2(transpose, 0);
        v[0] = 25;
        v.extend_from_slice(&[
            0x01, 0x20, 0xA0, 0x44, 0x02, 0x00, 0x22, 0x08, 0xB0, 0x66, 0x03,
        ]);
        v
    }

    #[test]
    fn parses_two_op_and_percussion() {
        let gtl = build_gtl(&[
            (0, 0, timbre2(0, 1)),
            (5, 0, timbre2(0xF4, 2)), // transpose -12
            (0x26, PERCUSSION_BANK, timbre2(0x2E, 3)),
        ]);
        let b = Bank::parse(&gtl, ChipMode::Opl3).unwrap();
        assert_eq!(b.len(), 3);
        assert_eq!(b.melodic_count(), 2);
        assert_eq!(b.percussion_count(), 1);
        assert_eq!(b.four_op_count(), 0);
        let t = b.timbre(5, 0).unwrap();
        assert_eq!(t.transpose_signed(), -12);
        assert_eq!(t.modulator.avekm, 0x23);
        assert_eq!(t.modulator.ksl_tl, 0x12);
        assert_eq!(t.modulator.attack_decay, 0xF0);
        assert_eq!(t.modulator.sustain_release, 0x77);
        assert_eq!(t.modulator.wave, 0x01);
        assert_eq!(t.feedback_connection, 0x06);
        assert_eq!(t.carrier.attack_decay, 0xF2);
        assert!(!t.is_four_op());
        assert_eq!(b.timbre(0x26, PERCUSSION_BANK).unwrap().transpose, 0x2E);
        assert!(b.timbre(0x26, 0).is_none());
        let order: Vec<_> = b.iter().map(|(p, bk, _)| (p, bk)).collect();
        assert_eq!(order, vec![(0, 0), (5, 0), (0x26, 0x7F)]);
    }

    #[test]
    fn four_op_only_in_opl3_mode() {
        let gtl = build_gtl(&[
            (0, 0, timbre2(0, 0)),
            (1, 0, timbre4(0)),
            (2, 1, vec![9, 0, 1, 2, 3, 4, 5, 6, 7]),
        ]);
        let b3 = Bank::parse(&gtl, ChipMode::Opl3).unwrap();
        assert_eq!(b3.len(), 2);
        assert_eq!(b3.four_op_count(), 1);
        assert_eq!(b3.skipped(), 1); // length 9 的 TVFX 類音色
        let sp = b3.timbre(1, 0).unwrap().second_pair.unwrap();
        assert_eq!(sp.modulator.avekm, 0x01);
        assert_eq!(sp.carrier.wave, 0x03);
        let b2 = Bank::parse(&gtl, ChipMode::Opl2).unwrap();
        assert_eq!(b2.len(), 1);
        assert_eq!(b2.skipped(), 2);
    }

    #[test]
    fn rejects_malformed() {
        assert_eq!(
            Bank::parse(&[], ChipMode::Opl3),
            Err(BankError::BadHeader { offset: 0 })
        );
        // 沒有結尾標記
        assert!(matches!(
            Bank::parse(&[0, 0, 0, 0, 0, 0], ChipMode::Opl3),
            Err(BankError::BadHeader { .. })
        ));
        // 位移超出
        assert!(matches!(
            Bank::parse(&[0, 0, 100, 0, 0, 0, 0xFF, 0xFF], ChipMode::Opl3),
            Err(BankError::OffsetOutOfRange { offset: 100, .. })
        ));
        // 音色本體被截斷：該音色略過，沒有其他音色時回報空
        let mut g = build_gtl(&[(0, 0, timbre2(0, 0))]);
        g.truncate(g.len() - 5);
        assert_eq!(Bank::parse(&g, ChipMode::Opl3), Err(BankError::Empty));
        // patch > 127
        assert!(matches!(
            Bank::parse(&[200, 0, 0, 0, 0, 0, 0xFF, 0xFF], ChipMode::Opl3),
            Err(BankError::BadPatch { patch: 200 })
        ));
        // 空
        assert_eq!(
            Bank::parse(&[0xFF, 0xFF], ChipMode::Opl3),
            Err(BankError::Empty)
        );
    }
}
