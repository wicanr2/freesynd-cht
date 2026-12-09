// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/common.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 的 `int8`、`uint8` typedef 在 Rust 直接用 `i8`、`u8`。
//! `READ_LE_UINT16` 等函式讀取位元組切片，切片長度不足時 panic（C++ 會越界讀取）。

/// Code Page 437 的字元，對應 C++ `cp437char_t`。
pub type Cp437Char = u8;

/// 圓周率，對應 C++ `kPI`。
pub const PI: f64 = std::f64::consts::PI;

/// 小端序讀 16 位元無號整數。
pub fn read_le_uint16(data: &[u8]) -> u16 {
    ((data[1] as u16) << 8) | data[0] as u16
}

/// 小端序讀 32 位元無號整數。
pub fn read_le_uint32(data: &[u8]) -> u32 {
    ((data[3] as u32) << 24) | ((data[2] as u32) << 16) | ((data[1] as u32) << 8) | data[0] as u32
}

/// 大端序讀 16 位元無號整數。
pub fn read_be_uint16(data: &[u8]) -> u16 {
    ((data[0] as u16) << 8) | data[1] as u16
}

/// 大端序讀 32 位元無號整數。
pub fn read_be_uint32(data: &[u8]) -> u32 {
    ((data[0] as u32) << 24) | ((data[1] as u32) << 16) | ((data[2] as u32) << 8) | data[3] as u32
}

/// 小端序讀 16 位元有號整數。
pub fn read_le_int16(data: &[u8]) -> i16 {
    read_le_uint16(data) as i16
}

/// 小端序讀 32 位元有號整數。
pub fn read_le_int32(data: &[u8]) -> i32 {
    read_le_uint32(data) as i32
}

/// 大端序讀 16 位元有號整數。
pub fn read_be_int16(data: &[u8]) -> i16 {
    read_be_uint16(data) as i16
}

/// 大端序讀 32 位元有號整數。
pub fn read_be_int32(data: &[u8]) -> i32 {
    read_be_uint32(data) as i32
}

/// 小端序寫 16 位元無號整數。
pub fn write_le_uint16(data: &mut [u8], num: u16) {
    data[0] = (num & 0xFF) as u8;
    data[1] = (num >> 8) as u8;
}

/// 回傳 `index` 位元的值（0 或 1）。
pub fn bit_value(value: u32, index: i32) -> u32 {
    (value >> index) & 1
}

/// 回傳 `index` 位元是否為 1。
pub fn bit_set(value: u32, index: i32) -> bool {
    bit_value(value, index) != 0
}

/// 回傳 `index` 位元是否為 0。
///
/// C++ 註解寫「Unset the bit」，實際行為是 `!bitSet(...)`，這裡照搬行為。
pub fn bit_clear(value: u32, index: i32) -> bool {
    !bit_set(value, index)
}

/// 把 `mask` 的位元設進 `bitfield`。
pub fn set_bits_with_mask(bitfield: &mut u32, mask: u32) {
    *bitfield |= mask;
}

/// `bitfield` 中是否有任何 `mask` 指定的位元為 1。
///
/// C++ 有 `uint32_t` 與 `uint8_t` 兩個多載，Rust 以泛型涵蓋（`u8`、`u16`、`u32`、`u64`）。
pub fn is_bits_on_with_mask<T>(bitfield: T, mask: T) -> bool
where
    T: std::ops::BitAnd<Output = T> + PartialEq + Default,
{
    (bitfield & mask) != T::default()
}

/// 由兩個端點算出 `(left, width)`，對應 C++ `boxify(left, width, x1, x2)` 的兩個輸出參數。
pub fn boxify(x1: i32, x2: i32) -> (i32, i32) {
    let width = if x1 < x2 { x2 - x1 } else { x1 - x2 };
    let left = if x1 < x2 { x1 } else { x2 };
    (left, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_and_write_endian() {
        let d = [0x78, 0x56, 0x34, 0x12, 0xEF];
        assert_eq!(read_le_uint16(&d), 0x5678);
        assert_eq!(read_le_uint32(&d), 0x1234_5678);
        assert_eq!(read_be_uint16(&d), 0x7856);
        assert_eq!(read_be_uint32(&d), 0x7856_3412);
        let neg = [0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(read_le_int16(&neg), -1);
        assert_eq!(read_le_int32(&neg), -1);
        assert_eq!(read_be_int16(&[0x80, 0x00]), i16::MIN);
        assert_eq!(read_be_int32(&[0x80, 0, 0, 0]), i32::MIN);
        let mut w = [0u8; 2];
        write_le_uint16(&mut w, 0xABCD);
        assert_eq!(w, [0xCD, 0xAB]);
    }

    #[test]
    fn bit_helpers() {
        assert_eq!(bit_value(0b1010, 1), 1);
        assert_eq!(bit_value(0b1010, 2), 0);
        assert!(bit_set(0x8000_0000, 31));
        assert!(!bit_set(0x8000_0000, 30));
        assert!(bit_clear(0x8000_0000, 30));
        let mut f = 0b0001;
        set_bits_with_mask(&mut f, 0b0110);
        assert_eq!(f, 0b0111);
        assert!(is_bits_on_with_mask(0b0100u32, 0b0110));
        assert!(!is_bits_on_with_mask(0b1000u32, 0b0110));
        assert!(is_bits_on_with_mask(0x80u8, 0xF0));
        assert!(!is_bits_on_with_mask(0x0Fu8, 0xF0));
    }

    #[test]
    fn boxify_orders_endpoints() {
        assert_eq!(boxify(3, 10), (3, 7));
        assert_eq!(boxify(10, 3), (3, 7));
        assert_eq!(boxify(-4, -4), (-4, 0));
    }
}
