// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/io/dernc.h`。
//! 移植自 FreeSynd `utils/src/dernc.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! RNC ProPack 方法 1 的解壓。格式說明見 <https://github.com/CorsixTH/CorsixTH/wiki/RNC>。
//!
//! 與 C++ 的差異（登記在 known-differences）：
//!
//! - C++ 讀寫緩衝區時不檢查邊界。Rust 版對輸入越界的位元組讀成 0（等同 C++ 版在檔案尾端多補的 NUL），
//!   輸出越界回傳 [`RncError::FileSizeMismatch`]，回溯距離超過已輸出長度回傳 [`RncError::HufDecodeError`]。
//! - C++ 的 `crc()` 在長度為 0 時進入 `do { } while (--n)`，計數器下溢而幾乎不會結束。Rust 版回傳 0。
//! - 標頭宣稱的封包長度超過實際資料時，C++ 讀取越界。Rust 版回傳 [`RncError::FileSizeMismatch`]。
//! - 位元流的位移量超出 0 到 31（C++ 為未定義行為）時回傳 [`RncError::HufDecodeError`]。

use crate::common::{read_be_uint16, read_be_uint32};
use thiserror::Error;

/// "RNC\001"。
pub const RNC_SIGNATURE: u32 = 0x524E_4301;

/// RNC 函式的回傳碼，數值與 C++ `rnc::RncRetCode` 相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum RncRetCode {
    Ok = 0,
    FileIsNotRnc = -1,
    HufDecodeError = -2,
    FileSizeMismatch = -3,
    PackedCrcError = -4,
    UnpackedCrcError = -5,
}

impl RncRetCode {
    /// 對應 C++ `rnc::errorString`。
    pub fn error_string(self) -> &'static str {
        error_string(self as i32)
    }
}

/// 解壓失敗的原因，與 [`RncRetCode`] 的負值一一對應。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RncError {
    #[error("File is not RNC-1 format")]
    FileIsNotRnc,
    #[error("Huffman decode error")]
    HufDecodeError,
    #[error("File size mismatch")]
    FileSizeMismatch,
    #[error("CRC error in packed data")]
    PackedCrcError,
    #[error("CRC error in unpacked data")]
    UnpackedCrcError,
}

impl RncError {
    pub fn ret_code(self) -> RncRetCode {
        match self {
            RncError::FileIsNotRnc => RncRetCode::FileIsNotRnc,
            RncError::HufDecodeError => RncRetCode::HufDecodeError,
            RncError::FileSizeMismatch => RncRetCode::FileSizeMismatch,
            RncError::PackedCrcError => RncRetCode::PackedCrcError,
            RncError::UnpackedCrcError => RncRetCode::UnpackedCrcError,
        }
    }
}

const ERRORS: [&str; 7] = [
    "No error",
    "File is not RNC-1 format",
    "Huffman decode error",
    "File size mismatch",
    "CRC error in packed data",
    "CRC error in unpacked data",
    "Unknown error",
];

/// 回傳錯誤碼的文字說明；超出範圍的碼回傳 "Unknown error"，正值回傳 "No error"。
pub fn error_string(return_code: i32) -> &'static str {
    let max_error = ERRORS.len() as i32 - 1;
    let error_code = return_code.wrapping_neg();
    ERRORS[error_code.clamp(0, max_error) as usize]
}

/// 資料是否以 RNC 簽章開頭。不足 4 位元組回傳 false。
pub fn is_rnc_compressed(data: &[u8]) -> bool {
    data.len() >= 4 && read_be_uint32(data) == RNC_SIGNATURE
}

/// 讀取標頭中的解壓後長度。
pub fn unpacked_length(packed_data: &[u8]) -> Result<usize, RncError> {
    if !is_rnc_compressed(packed_data) {
        return Err(RncError::FileIsNotRnc);
    }
    if packed_data.len() < 8 {
        return Err(RncError::FileSizeMismatch);
    }
    Ok(read_be_uint32(&packed_data[4..]) as usize)
}

const fn build_crc_table() -> [u16; 256] {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut temp = i as u16;
        let mut j = 0;
        while j < 8 {
            temp = if temp & 1 != 0 {
                (temp >> 1) ^ 0xA001
            } else {
                temp >> 1
            };
            j += 1;
        }
        table[i] = temp;
        i += 1;
    }
    table
}

static CRC_TABLE: [u16; 256] = build_crc_table();

/// RNC 使用的 CRC-16（多項式 0xA001，反射，初值 0）。空資料回傳 0。
pub fn crc(data: &[u8]) -> u16 {
    let mut result: u16 = 0;
    for &b in data {
        result ^= b as u16;
        result = (result >> 8) ^ CRC_TABLE[(result & 0xff) as usize];
    }
    result
}

/// 解壓 `packed_data`（含 18 位元組標頭）到 `unpacked_data`，成功回傳解壓後長度。
///
/// `unpacked_data` 的長度至少要有 [`unpacked_length`] 回傳的值。
pub fn unpack(packed_data: &[u8], unpacked_data: &mut [u8]) -> Result<usize, RncError> {
    if !is_rnc_compressed(packed_data) {
        return Err(RncError::FileIsNotRnc);
    }
    if packed_data.len() < HEADER_LEN {
        return Err(RncError::FileSizeMismatch);
    }

    let output_length = read_be_uint32(&packed_data[4..]) as usize;
    let input_length = read_be_uint32(&packed_data[8..]) as usize;

    let unpacked_crc = read_be_uint16(&packed_data[12..]);
    let packed_crc = read_be_uint16(&packed_data[14..]);

    let input_end = HEADER_LEN + input_length;
    if input_end > packed_data.len() {
        return Err(RncError::FileSizeMismatch);
    }

    // 檢查封包資料的 CRC
    if crc(&packed_data[HEADER_LEN..input_end]) != packed_crc {
        return Err(RncError::PackedCrcError);
    }
    if unpacked_data.len() < output_length {
        return Err(RncError::FileSizeMismatch);
    }

    let mut r = Reader::new(packed_data, HEADER_LEN, input_end);
    r.bit_read_init();
    r.bit_advance(2); // 丟掉最前面兩個位元

    // 處理壓縮區塊
    let mut raw_huff_tbl = HuffmanTable::new();
    let mut dist_huff_tbl = HuffmanTable::new();
    let mut len_huff_tbl = HuffmanTable::new();
    let mut output = 0usize;
    let output_end = output_length;

    while output < output_end {
        r.read_huffman_table(&mut raw_huff_tbl);
        r.read_huffman_table(&mut dist_huff_tbl);
        r.read_huffman_table(&mut len_huff_tbl);

        let mut ch_count = r.bit_read(0xffff, 16);
        if r.broken {
            return Err(RncError::HufDecodeError);
        }

        loop {
            let length = r.read_huffman_data(&raw_huff_tbl);
            if length == -1 || r.broken {
                return Err(RncError::HufDecodeError);
            }

            if length != 0 {
                let length = length as usize;
                if length > output_end - output {
                    return Err(RncError::FileSizeMismatch);
                }
                for _ in 0..length {
                    unpacked_data[output] = r.byte(r.input) as u8;
                    output += 1;
                    r.input += 1;
                }
                if r.input + 1 < r.input_end {
                    r.bit_read_fix();
                } else {
                    r.bit_read_fix8();
                }
                if r.broken {
                    return Err(RncError::HufDecodeError);
                }
            }

            ch_count = ch_count.wrapping_sub(1);
            if ch_count == 0 {
                break;
            }

            let position = r.read_huffman_data(&dist_huff_tbl);
            if position == -1 || r.broken {
                return Err(RncError::HufDecodeError);
            }

            let length = r.read_huffman_data(&len_huff_tbl);
            if length == -1 || r.broken {
                return Err(RncError::HufDecodeError);
            }

            let position = position as usize + 1;
            let length = length as usize + 2;

            if position > output {
                return Err(RncError::HufDecodeError);
            }
            if length > output_end - output {
                return Err(RncError::FileSizeMismatch);
            }
            // 區間可能重疊（距離小於長度），必須逐位元組複製
            for _ in 0..length {
                unpacked_data[output] = unpacked_data[output - position];
                output += 1;
            }
        }
    }

    // 檢查解壓後的長度是否正確
    if output != output_end {
        return Err(RncError::FileSizeMismatch);
    }

    // 最後檢查解壓後資料的 CRC
    if crc(&unpacked_data[..output_length]) != unpacked_crc {
        return Err(RncError::UnpackedCrcError);
    }

    Ok(output_length)
}

/// 解壓並回傳新配置的緩衝區（長度為標頭中的解壓後長度）。
pub fn unpack_to_vec(packed_data: &[u8]) -> Result<Vec<u8>, RncError> {
    let length = unpacked_length(packed_data)?;
    let mut out = vec![0u8; length];
    let real = unpack(packed_data, &mut out)?;
    out.truncate(real);
    Ok(out)
}

const HEADER_LEN: usize = 18;

#[derive(Clone, Copy, Default)]
struct HuffmanNode {
    code: u32,
    code_length: i32,
    value: i32,
}

struct HuffmanTable {
    /// 樹的節點數。
    node_count: i32,
    table: [HuffmanNode; 32],
}

impl HuffmanTable {
    fn new() -> Self {
        HuffmanTable {
            node_count: 0,
            table: [HuffmanNode::default(); 32],
        }
    }
}

/// 把低 `count` 位元的順序反轉。
fn mirror(mut value: u32, count: i32) -> u32 {
    let mut top: u32 = 1 << (count - 1);
    let mut bottom: u32 = 1;

    while top > bottom {
        let mask = top | bottom;
        let masked = value & mask;

        if masked != 0 && masked != mask {
            value ^= mask;
        }

        top >>= 1;
        bottom <<= 1;
    }

    value
}

/// 位元流讀取器，合併 C++ 的 `BitStream` 與 `uint8_t *&packed_data` 輸入指標。
struct Reader<'a> {
    data: &'a [u8],
    /// 目前輸入位置（C++ 的 `input`）。
    input: usize,
    /// 封包資料的結尾（C++ 的 `input_end`）。
    input_end: usize,
    /// 存放 16 到 32 位元。
    bit_buffer: u32,
    /// `bit_buffer` 裡有幾個位元。
    bit_count: i32,
    /// 遇到 C++ 未定義行為（位移量越界、輸入遠超過資料尾端）時設為 true。
    broken: bool,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], input: usize, input_end: usize) -> Self {
        Reader {
            data,
            input,
            input_end,
            bit_buffer: 0,
            bit_count: 0,
            broken: false,
        }
    }

    /// 讀一個位元組，越界讀成 0。
    fn byte(&self, pos: usize) -> u32 {
        self.data.get(pos).copied().unwrap_or(0) as u32
    }

    /// 小端序讀 16 位元，越界的位元組讀成 0。
    fn word(&self, pos: usize) -> u32 {
        self.byte(pos) | (self.byte(pos + 1) << 8)
    }

    fn shl(&mut self, v: u32, n: i32) -> u32 {
        if (0..32).contains(&n) {
            v << n
        } else {
            self.broken = true;
            0
        }
    }

    fn shr(&mut self, v: u32, n: i32) -> u32 {
        if (0..32).contains(&n) {
            v >> n
        } else {
            self.broken = true;
            0
        }
    }

    /// 輸入指標走到資料尾端之後太遠，代表資料損毀（C++ 會讀到任意記憶體）。
    fn check_overrun(&mut self) {
        if self.input > self.data.len() + 8 {
            self.broken = true;
        }
    }

    fn bit_peek(&self, mask: u32) -> u32 {
        self.bit_buffer & mask
    }

    fn bit_advance(&mut self, count: i32) {
        self.bit_buffer = self.shr(self.bit_buffer, count);
        self.bit_count -= count;
        if self.bit_count < 16 {
            self.input += 2;
            self.check_overrun();
            let w = self.word(self.input);
            let shifted = self.shl(w, self.bit_count);
            self.bit_buffer |= shifted;
            self.bit_count += 16;
        }
    }

    fn bit_advance8(&mut self, count: i32) {
        self.bit_buffer = self.shr(self.bit_buffer, count);
        self.bit_count -= count;
        if self.bit_count < 16 {
            self.input += 2;
            if self.input < self.input_end {
                let b = self.byte(self.input);
                let shifted = self.shl(b, self.bit_count);
                self.bit_buffer |= shifted;
                self.bit_count += 16;
            }
        }
    }

    fn bit_read(&mut self, mask: u32, count: i32) -> u32 {
        let result = self.bit_peek(mask);
        self.bit_advance(count);
        result
    }

    fn bit_read8(&mut self, mask: u32, count: i32) -> u32 {
        let result = self.bit_peek(mask);
        self.bit_advance8(count);
        result
    }

    fn read_huffman_table(&mut self, huffman_table: &mut HuffmanTable) {
        let count = self.bit_read(0x1f, 5);
        if count == 0 {
            return;
        }

        let mut leaf_max = 1;
        let mut leaf_length = [0i32; 32];
        for length in leaf_length.iter_mut().take(count as usize) {
            *length = self.bit_read(0x0f, 4) as i32;
            if leaf_max < *length {
                leaf_max = *length;
            }
        }

        let mut code_b: u32 = 0;
        let mut node_count = 0usize;
        for i in 1..=leaf_max {
            for (j, &length) in leaf_length.iter().enumerate().take(count as usize) {
                if length == i {
                    huffman_table.table[node_count] = HuffmanNode {
                        code: mirror(code_b, i),
                        code_length: i,
                        value: j as i32,
                    };
                    code_b = code_b.wrapping_add(1);
                    node_count += 1;
                }
            }
            code_b <<= 1;
        }

        huffman_table.node_count = node_count as i32;
    }

    /// 解一個 Huffman 碼；找不到對應的碼回傳 -1。
    fn read_huffman_data(&mut self, huffman_table: &HuffmanTable) -> i32 {
        let found = huffman_table
            .table
            .iter()
            .take(huffman_table.node_count as usize)
            .find(|node| self.bit_peek((1u32 << node.code_length) - 1) == node.code)
            .copied();
        let Some(node) = found else {
            return -1;
        };

        if self.input + 2 < self.input_end {
            self.bit_advance(node.code_length);
        } else {
            self.bit_advance8(node.code_length);
        }

        let mut result = node.value as u32;

        if result >= 2 {
            result = 1u32 << (result - 1);
            let mask = result - 1;
            if self.input + 2 < self.input_end {
                result |= self.bit_read(mask, node.value - 1);
            } else {
                result |= self.bit_read8(mask, node.value - 1);
            }
        }

        result as i32
    }

    fn bit_read_init(&mut self) {
        self.bit_buffer = self.word(self.input);
        self.bit_count = 16;
    }

    fn bit_read_fix(&mut self) {
        self.bit_count -= 16;
        // 去掉最高的 16 位元
        let keep = self.shl(1, self.bit_count).wrapping_sub(1);
        self.bit_buffer &= keep;
        // 換成目前輸入位置的資料
        let w = self.word(self.input);
        let shifted = self.shl(w, self.bit_count);
        self.bit_buffer |= shifted;
        self.bit_count += 16;
    }

    fn bit_read_fix8(&mut self) {
        self.bit_count -= 16;
        // 去掉最高的 16 位元
        let keep = self.shl(1, self.bit_count).wrapping_sub(1);
        self.bit_buffer &= keep;
        // 換成目前輸入位置的資料
        let b = self.byte(self.input);
        let shifted = self.shl(b, self.bit_count);
        self.bit_buffer |= shifted;
        self.bit_count += 16;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testdata;

    // ---- 測試用的最小 RNC 編碼器（只為產生合成封包，不求壓縮率）----

    struct BitWriter {
        out: Vec<u8>,
        /// 正在填的 16 位元字。
        cur: u32,
        /// 目前字已填的位元數，0 表示下一個位元要開新字。
        nbits: u32,
        /// 目前字在 `out` 裡預留的位置。
        cur_pos: usize,
    }

    impl BitWriter {
        fn new() -> Self {
            BitWriter {
                out: Vec::new(),
                cur: 0,
                nbits: 0,
                cur_pos: 0,
            }
        }

        /// 由低位元先寫入 `n` 個位元。開新字時先在 `out` 預留 2 個位元組，之後的字面值會接在預留的字後面。
        fn bits(&mut self, v: u32, n: u32) {
            for i in 0..n {
                if self.nbits == 0 {
                    self.cur_pos = self.out.len();
                    self.out.extend_from_slice(&[0, 0]);
                    self.cur = 0;
                }
                self.cur |= ((v >> i) & 1) << self.nbits;
                self.nbits += 1;
                self.store_word();
                if self.nbits == 16 {
                    self.nbits = 0;
                }
            }
        }

        fn store_word(&mut self) {
            self.out[self.cur_pos] = self.cur as u8;
            self.out[self.cur_pos + 1] = (self.cur >> 8) as u8;
        }

        /// 字面值位元組接在目前這個字之後（解碼器預取字的位置）。
        /// 目前字沒填滿時，後面的位元仍然繼續填進同一個字：解碼器在字面值之後保留該字尚未讀取的位元。
        fn literals(&mut self, bytes: &[u8]) {
            self.out.extend_from_slice(bytes);
        }

        fn finish(self) -> Vec<u8> {
            self.out
        }
    }

    /// 17 個葉、碼長都是 5 的 Huffman 表；葉 v 的碼為 mirror(v, 5)。
    fn write_table(w: &mut BitWriter) {
        w.bits(17, 5);
        for _ in 0..17 {
            w.bits(5, 4);
        }
    }

    /// 寫一個數值：先寫葉（位元長度），再寫額外位元。對應 `read_huffman_data`。
    fn write_value(w: &mut BitWriter, n: u32) {
        let v = if n == 0 { 0 } else { 32 - n.leading_zeros() };
        w.bits(mirror(v, 5), 5);
        if v >= 2 {
            w.bits(n - (1 << (v - 1)), v - 1);
        }
    }

    /// 一個區塊的內容：每項是（字面值, 後接的回溯 (距離, 長度)），最後一項不能有回溯。
    pub(crate) type ChunkItems<'a> = &'a [(&'a [u8], Option<(u32, u32)>)];

    fn write_chunk(w: &mut BitWriter, items: ChunkItems) {
        write_table(w);
        write_table(w);
        write_table(w);
        w.bits(items.len() as u32, 16);
        for (lits, back) in items {
            write_value(w, lits.len() as u32);
            w.literals(lits);
            if let Some((dist, len)) = back {
                write_value(w, dist - 1);
                write_value(w, len - 2);
            }
        }
    }

    /// 組出完整封包，標頭 CRC 由資料算出。
    pub(crate) fn make_packet(chunks: &[ChunkItems]) -> (Vec<u8>, Vec<u8>) {
        // 先以同樣的規則模擬出預期輸出
        let mut expected: Vec<u8> = Vec::new();
        let mut w = BitWriter::new();
        w.bits(0, 2);
        for items in chunks {
            write_chunk(&mut w, items);
            for (lits, back) in *items {
                expected.extend_from_slice(lits);
                if let Some((dist, len)) = back {
                    for _ in 0..*len {
                        let b = expected[expected.len() - *dist as usize];
                        expected.push(b);
                    }
                }
            }
        }
        let stream = w.finish();
        let mut p = Vec::new();
        p.extend_from_slice(b"RNC\x01");
        p.extend_from_slice(&(expected.len() as u32).to_be_bytes());
        p.extend_from_slice(&(stream.len() as u32).to_be_bytes());
        p.extend_from_slice(&crc(&expected).to_be_bytes());
        p.extend_from_slice(&crc(&stream).to_be_bytes());
        p.extend_from_slice(&[0, 0]);
        p.extend_from_slice(&stream);
        (p, expected)
    }

    fn sample_packets() -> Vec<(&'static str, Vec<u8>, Vec<u8>)> {
        let lit300: Vec<u8> = (0..300u32).map(|i| (i * 7 + 3) as u8).collect();
        let mut v = Vec::new();
        let (p, e) = make_packet(&[&[(b"A", None)]]);
        v.push(("單一字面值", p, e));
        let (p, e) = make_packet(&[&[(b"ab", Some((1, 10))), (b"xyz", None)]]);
        v.push(("重疊回溯（距離 1）", p, e));
        let (p, e) = make_packet(&[
            &[(b"hello ", Some((6, 6))), (b"w", None)],
            &[(b"orld", Some((3, 20))), (b"!", None)],
        ]);
        v.push(("兩個區塊", p, e));
        let (p, e) = make_packet(&[&[
            (&lit300, Some((100, 200))),
            (&lit300[..40], Some((340, 33))),
            (b"", None),
        ]]);
        v.push(("長字面值與長回溯", p, e));
        v
    }

    #[test]
    fn synthetic_packets_roundtrip() {
        for (name, packed, expected) in sample_packets() {
            assert_eq!(unpacked_length(&packed), Ok(expected.len()), "{name}");
            let out = unpack_to_vec(&packed).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(out, expected, "{name}");
        }
    }

    #[test]
    fn synthetic_packets_detect_corruption() {
        for (name, packed, expected) in sample_packets() {
            let mut out = vec![0u8; expected.len()];
            // 封包資料任一位元組被改：封包 CRC 錯
            let mut bad = packed.clone();
            let last = bad.len() - 1;
            bad[last] ^= 0x55;
            assert_eq!(
                unpack(&bad, &mut out),
                Err(RncError::PackedCrcError),
                "{name}"
            );
            // 解壓後 CRC 被改
            let mut bad = packed.clone();
            bad[13] ^= 0xFF;
            assert_eq!(
                unpack(&bad, &mut out),
                Err(RncError::UnpackedCrcError),
                "{name}"
            );
            // 截斷
            let cut = &packed[..packed.len() - 1];
            assert_eq!(
                unpack(cut, &mut out),
                Err(RncError::FileSizeMismatch),
                "{name}"
            );
            // 標頭長度與實際輸出不符：宣稱的解壓後長度多 1，解碼完仍差 1 個位元組
            let mut bad = packed.clone();
            let n = expected.len() as u32 + 1;
            bad[4..8].copy_from_slice(&n.to_be_bytes());
            let mut big = vec![0u8; expected.len() + 1];
            let r = unpack(&bad, &mut big);
            assert!(
                matches!(
                    r,
                    Err(RncError::HufDecodeError) | Err(RncError::FileSizeMismatch)
                ),
                "{name}: {r:?}"
            );
        }
    }

    #[test]
    fn error_strings() {
        assert_eq!(error_string(0), "No error");
        assert_eq!(error_string(-1), "File is not RNC-1 format");
        assert_eq!(error_string(-2), "Huffman decode error");
        assert_eq!(error_string(-3), "File size mismatch");
        assert_eq!(error_string(-4), "CRC error in packed data");
        assert_eq!(error_string(-5), "CRC error in unpacked data");
        assert_eq!(error_string(-6), "Unknown error");
        assert_eq!(error_string(-100), "Unknown error");
        assert_eq!(error_string(7), "No error");
        assert_eq!(
            RncRetCode::PackedCrcError.error_string(),
            "CRC error in packed data"
        );
        assert_eq!(RncError::HufDecodeError.to_string(), "Huffman decode error");
        assert_eq!(RncError::UnpackedCrcError.ret_code() as i32, -5);
    }

    #[test]
    fn signature_detection() {
        assert!(is_rnc_compressed(b"RNC\x01rest"));
        assert!(!is_rnc_compressed(b"RNC\x02rest"));
        assert!(!is_rnc_compressed(b"RN"));
        assert!(!is_rnc_compressed(&[]));
        assert_eq!(unpacked_length(b"RNC\x01\x00\x00\x01\x00"), Ok(256));
        assert_eq!(
            unpacked_length(b"xxxx\x00\x00\x01\x00"),
            Err(RncError::FileIsNotRnc)
        );
        assert_eq!(
            unpacked_length(b"RNC\x01\x00"),
            Err(RncError::FileSizeMismatch)
        );
    }

    #[test]
    fn crc16_known_values() {
        // CRC-16/ARC 的標準檢查值："123456789" -> 0xBB3D
        assert_eq!(crc(b"123456789"), 0xBB3D);
        assert_eq!(crc(&[]), 0);
        assert_eq!(crc(&[0]), 0);
        assert_eq!(crc(&[1]), 0xC0C1);
    }

    #[test]
    fn mirror_reverses_bits() {
        assert_eq!(mirror(0b1, 1), 0b1);
        assert_eq!(mirror(0b01, 2), 0b10);
        assert_eq!(mirror(0b110, 3), 0b011);
        assert_eq!(mirror(0b0001, 4), 0b1000);
        assert_eq!(mirror(0b1011, 4), 0b1101);
    }

    #[test]
    fn rejects_malformed_packets() {
        let mut out = [0u8; 16];
        // 非 RNC
        assert_eq!(
            unpack(b"not rnc at all......", &mut out),
            Err(RncError::FileIsNotRnc)
        );
        // 標頭不足
        assert_eq!(
            unpack(b"RNC\x01\x00\x00\x00\x04", &mut out),
            Err(RncError::FileSizeMismatch)
        );
        // 宣稱的封包長度超過實際資料
        let mut p = vec![0u8; 20];
        p[..4].copy_from_slice(b"RNC\x01");
        p[7] = 4; // 解壓後長度 4
        p[11] = 100; // 封包長度 100，實際只有 2
        assert_eq!(unpack(&p, &mut out), Err(RncError::FileSizeMismatch));
        // 封包 CRC 不符：封包資料 [0, 0] 的 CRC 為 0，標頭寫 1
        let mut p = vec![0u8; 20];
        p[..4].copy_from_slice(b"RNC\x01");
        p[7] = 4;
        p[11] = 2;
        p[15] = 1;
        assert_eq!(unpack(&p, &mut out), Err(RncError::PackedCrcError));
        // 封包 CRC 正確但內容全 0：Huffman 表空，解碼失敗
        p[15] = 0;
        assert_eq!(unpack(&p, &mut out), Err(RncError::HufDecodeError));
        // 輸出緩衝區太小
        let mut small = [0u8; 2];
        assert_eq!(unpack(&p, &mut small), Err(RncError::FileSizeMismatch));
    }

    #[test]
    fn empty_stream_is_not_infinite_loop() {
        // 解壓後長度 0、封包長度 0：C++ 的 crc() 會下溢卡住，Rust 回傳 0 後與標頭比對。
        let mut p = vec![0u8; 18];
        p[..4].copy_from_slice(b"RNC\x01");
        let mut out = [];
        assert_eq!(unpack(&p, &mut out), Ok(0));
        p[13] = 1; // 解壓後 CRC 宣稱 1，實際空資料 CRC 為 0
        assert_eq!(unpack(&p, &mut out), Err(RncError::UnpackedCrcError));
    }

    /// 對玩家自備的原版資料解壓，與 C++ `dernc.cpp`（`tools/unrnc.cpp`）的 SHA-256 清單逐檔比對。
    /// 清單由 oracle 產生，只含雜湊與長度，不含資料。
    #[test]
    fn unpack_matches_cpp_oracle_hashes() {
        let Some(dir) = testdata::synd_data_dir() else {
            return;
        };
        let list = include_str!("../../tests/fixtures/rnc_oracle_sha256.txt");
        let mut rnc_files = 0;
        let mut raw_files = 0;
        let mut seen = 0;
        let mut skipped = 0;
        for line in list
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (name, kind, raw_sha, size, sha) = (f[0], f[1], f[2], f[3], f[4]);
            let size: usize = size.parse().unwrap();
            let Ok(data) = std::fs::read(dir.join(name)) else {
                skipped += 1;
                continue;
            };
            // 資料夾裡的檔案與 oracle 當時不同（例如玩家換過資料）就略過
            if testdata::sha256::sha256_hex(&data) != raw_sha {
                skipped += 1;
                continue;
            }
            seen += 1;
            let out = match kind {
                "RNC" => {
                    assert!(is_rnc_compressed(&data), "{name}");
                    rnc_files += 1;
                    unpack_to_vec(&data).unwrap_or_else(|e| panic!("{name}: {e}"))
                }
                "RAW" => {
                    assert!(!is_rnc_compressed(&data), "{name}");
                    raw_files += 1;
                    data
                }
                other => panic!("未知類型 {other}"),
            };
            assert_eq!(out.len(), size, "{name} 長度");
            assert_eq!(testdata::sha256::sha256_hex(&out), sha, "{name} SHA-256");
        }
        eprintln!(
            "RNC 解壓比對：{rnc_files} 個 RNC 檔、{raw_files} 個非壓縮檔，共 {seen} 個與 C++ 一致，略過 {skipped} 個"
        );
        assert!(seen > 0 || skipped > 0);
    }

    // ---- 與 C++ 做差分測試 ----

    fn fnv1a64(data: &[u8]) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in data {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    /// 解壓結果寫成差分比對用的一行：`ok:<長度>:<fnv1a64>` 或 `err:<C++ 回傳碼>`，同時回傳輸出緩衝區。
    fn outcome(packed: &[u8]) -> (String, Vec<u8>) {
        let Ok(length) = unpacked_length(packed) else {
            return ("err:-1".to_string(), Vec::new());
        };
        if length > 1 << 26 {
            return ("skip".to_string(), Vec::new());
        }
        let mut out = vec![0u8; length];
        match unpack(packed, &mut out) {
            Ok(real) => (format!("ok:{real}:{:016x}", fnv1a64(&out[..real])), out),
            Err(e) => (format!("err:{}", e.ret_code() as i32), out),
        }
    }

    /// 封包變體：原封包、封包 CRC 錯、解壓後 CRC 錯、簽章錯，以及隨機改動封包資料後重算封包 CRC 的位元流
    /// （後者會走到 Huffman 解碼錯誤、長度不符等分支；解壓後 CRC 錯時另附一份把解壓後 CRC 改成實際輸出的版本，
    /// 讓比對涵蓋輸出內容）。種子固定，產生結果是決定性的。
    fn rnc_variants() -> Vec<(String, Vec<u8>)> {
        let mut variants = Vec::new();
        let mut seed = 0x1234_5678u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for (idx, (_, packed, _)) in sample_packets().into_iter().enumerate() {
            variants.push((format!("s{idx}_base"), packed.clone()));
            let mut bad = packed.clone();
            *bad.last_mut().unwrap() ^= 0x55;
            variants.push((format!("s{idx}_packed_crc"), bad));
            let mut bad = packed.clone();
            bad[13] ^= 0xFF;
            variants.push((format!("s{idx}_unpacked_crc"), bad));
            let mut bad = packed.clone();
            bad[3] = 2;
            variants.push((format!("s{idx}_signature"), bad));
            for k in 0..300 {
                let mut m = packed.clone();
                let flips = 1 + next() % 3;
                for _ in 0..flips {
                    let pos = HEADER_LEN + (next() as usize) % (m.len() - HEADER_LEN);
                    m[pos] ^= 1 << (next() % 8);
                }
                let stream_crc = crc(&m[HEADER_LEN..]);
                m[14..16].copy_from_slice(&stream_crc.to_be_bytes());
                let (res, out) = outcome(&m);
                variants.push((format!("s{idx}_fuzz{k:03}"), m.clone()));
                if res == format!("err:{}", RncRetCode::UnpackedCrcError as i32) {
                    m[12..14].copy_from_slice(&crc(&out).to_be_bytes());
                    variants.push((format!("s{idx}_fuzz{k:03}_fix"), m));
                }
            }
        }
        variants
    }

    /// 與 C++ `rnc::unpack` 的差分測試。`tests/fixtures/rnc_diff_cpp.txt` 是 C++ 對同一批變體的結果
    /// （`tests/oracle/src/oracle_rnc.cpp` 以 ASan／UBSan 編譯，每個檔案獨立執行）；
    /// 結果為 `ub` 表示 C++ 對該封包有越界或未定義行為，Rust 版一律安全處理（越界讀取補 0、輸出超出就回報長度不符），
    /// 這類案例不比對。其餘案例的回傳碼與輸出雜湊必須完全相同。
    #[test]
    fn variants_match_cpp_oracle() {
        let cpp: std::collections::HashMap<&str, &str> =
            include_str!("../../tests/fixtures/rnc_diff_cpp.txt")
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .collect();
        let variants = rnc_variants();
        assert_eq!(
            variants.len(),
            cpp.len(),
            "變體數量與 C++ 結果不同，種子或取樣方式改了就要重產 fixture"
        );
        let (mut compared, mut skipped) = (0, 0);
        for (name, packed) in &variants {
            let expected = cpp
                .get(name.as_str())
                .unwrap_or_else(|| panic!("fixture 缺 {name}"));
            if *expected == "ub" {
                skipped += 1;
                continue;
            }
            assert_eq!(&outcome(packed).0, expected, "{name}");
            compared += 1;
        }
        eprintln!("RNC 差分比對：{compared} 個與 C++ 一致，{skipped} 個 C++ 為未定義行為而略過");
        assert!(compared >= 900, "可比對的案例太少：{compared}");
    }

    /// 把變體寫成檔案並附上 Rust 的結果，供重新產生 fixture 用。平常不跑，要跑時：
    /// `FS_UTILS_RNC_DUMP_DIR=<目錄> cargo test -p fs-utils -- --ignored dump_rnc_variants_for_oracle`。
    /// 目錄內有 `<名稱>.bin` 與 `rust.txt`；C++ 端見 `tests/oracle/scripts/rnc_diff.sh`，它產生的 `cpp.txt` 就是 fixture。
    #[test]
    #[ignore = "差分測試的產生器，由環境變數 FS_UTILS_RNC_DUMP_DIR 指定輸出目錄"]
    fn dump_rnc_variants_for_oracle() {
        let Ok(dir) = std::env::var("FS_UTILS_RNC_DUMP_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut lines = String::new();
        for (name, packed) in rnc_variants() {
            std::fs::write(dir.join(format!("{name}.bin")), &packed).unwrap();
            lines.push_str(&format!("{name}\t{}\n", outcome(&packed).0));
        }
        std::fs::write(dir.join("rust.txt"), lines).unwrap();
    }
}
