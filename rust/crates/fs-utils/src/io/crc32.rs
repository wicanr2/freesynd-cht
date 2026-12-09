// SPDX-License-Identifier: GPL-3.0-or-later
//! `File::testOriginalData` 用的 CRC-32，取代 C++ 版的第三方函式庫 CRCpp 的 `CRC::CRC_32()`。
//!
//! 參數：多項式 0x04C11DB7（反射 0xEDB88320）、初值與結尾 XOR 皆為 0xFFFFFFFF、輸入輸出反射。
//! 與 zlib、PNG、`cksum -a crc32b` 相同，標準檢查值 `"123456789"` 為 `0xCBF43926`。

const fn build_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            j += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static TABLE: [u32; 256] = build_table();

/// 計算 CRC-32。
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"a"), 0xE8B7_BE43);
        assert_eq!(
            crc32(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
    }
}
