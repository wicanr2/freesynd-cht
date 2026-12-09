// SPDX-License-Identifier: GPL-3.0-or-later
//! 重現 C++ 浮點數轉整數在 x86-64（GCC）上的結果。
//!
//! Rust 的 `as` 遇到 NaN 得 0、超出範圍時飽和；C++ 這兩種情況是未定義行為，
//! GCC 在 x86-64 以 `cvttsd2si`／`cvttss2si` 實作，得到「整數不定值」（最小負數）。
//! 模擬碼中凡是 C++ 寫 `(int)double`、`static_cast<int>(float)` 的地方都用這裡的函式。

/// `(int) v`，`v` 為 `double`。NaN 或超出 `int` 範圍時得 `i32::MIN`（`cvttsd2si` 32 位元版）。
#[inline]
pub fn f64_to_i32(v: f64) -> i32 {
    if v.is_nan() || v >= 2_147_483_648.0 || v <= -2_147_483_649.0 {
        i32::MIN
    } else {
        v as i32
    }
}

/// `(int) v`，`v` 為 `float`。NaN 或超出 `int` 範圍時得 `i32::MIN`。
#[inline]
pub fn f32_to_i32(v: f32) -> i32 {
    if v.is_nan() || v >= 2_147_483_648.0 || v < -2_147_483_648.0 {
        i32::MIN
    } else {
        v as i32
    }
}

/// `static_cast<uint32_t>(v)`，`v` 為 `double`。
///
/// GCC 在 x86-64 先以 64 位元的 `cvttsd2si` 轉成 `int64_t` 再取低 32 位元：
/// 負數照二補數繞回，NaN 或超出 `int64_t` 範圍時得 0。
#[inline]
pub fn f64_to_u32(v: f64) -> u32 {
    if v.is_nan() || v >= 9_223_372_036_854_775_808.0 || v < -9_223_372_036_854_775_808.0 {
        0
    } else {
        (v as i64) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_and_overflow_give_indefinite_integer() {
        assert_eq!(f64_to_i32(f64::NAN), i32::MIN);
        assert_eq!(f64_to_i32(f64::INFINITY), i32::MIN);
        assert_eq!(f64_to_i32(3e9), i32::MIN);
        assert_eq!(f64_to_i32(-2_147_483_648.9), i32::MIN);
        assert_eq!(f64_to_i32(-12.7), -12);
        assert_eq!(f32_to_i32(f32::NAN), i32::MIN);
        assert_eq!(f32_to_i32(1791.9), 1791);
        assert_eq!(f64_to_u32(f64::NAN), 0);
        assert_eq!(f64_to_u32(-1.0), u32::MAX);
        assert_eq!(f64_to_u32(4_294_967_296.0 + 5.0), 5);
    }
}
