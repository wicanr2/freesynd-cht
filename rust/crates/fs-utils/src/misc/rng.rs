// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲亂數。Rust 版新增的模組，沒有對應的 C++ 檔案。
//!
//! C++ 版使用兩種亂數來源：
//!
//! - libc 的 `rand()`／`srand()`，在 `freesynd.cpp` 以時間為種子，kernel 與 game 以 `rand() % n` 取值。
//! - `std::mt19937` 搭配 `std::uniform_int_distribution`，`GameSession::rng_` 與 `Mission` 使用。
//!
//! 為了與 C++ 版逐 tick 對拍，這裡重現 Linux x86_64 上 glibc 與 libstdc++ 的演算法：
//!
//! | C++ | Rust |
//! |---|---|
//! | `srand(seed)`、`rand()`（glibc `random()` 的 TYPE_3） | [`GlibcRandom`] |
//! | `std::mt19937` | [`Mt19937`] |
//! | `std::uniform_int_distribution<int>` | [`Mt19937::uniform_int`] |
//! | `std::uniform_int_distribution<std::size_t>` | [`Mt19937::uniform_usize`] |
//!
//! 結果以 freesynd-build 映像（glibc 2.39、GCC 14.2 的 libstdc++）的實測值作 golden，
//! 見 `tests/fixtures/rng_golden.rs`。
//!
//! `uniform_int_distribution` 在 libstdc++ 的實作依 `uint_fast32_t` 的寬度而異。Linux x86_64 上它是 64 位元，
//! 所以 `mt19937`（32 位元輸出）走 Lemire 的 64 位元乘法降階法；MSVC 與 libc++ 的演算法不同，不在對拍範圍。

use std::time::{SystemTime, UNIX_EPOCH};

/// glibc 的 `RAND_MAX`。
pub const RAND_MAX: i32 = 2_147_483_647;

/// glibc TYPE_3 加法回饋亂數產生器（`random()`／`rand()`）。
///
/// 狀態為 31 個 32 位元整數，`srand` 以 `16807` 的線性同餘法填滿並丟棄前 310 個輸出，
/// 之後 `r[i] = r[i-3] + r[i-31]`，輸出右移 1 位元（丟掉最低位元）。
#[derive(Debug, Clone)]
pub struct GlibcRandom {
    state: [i32; Self::DEG],
    fptr: usize,
    rptr: usize,
}

impl GlibcRandom {
    const DEG: usize = 31;
    const SEP: usize = 3;

    /// 以 `seed` 初始化，相當於 `srand(seed)`。
    pub fn new(seed: u32) -> Self {
        let mut g = GlibcRandom {
            state: [0; Self::DEG],
            fptr: Self::SEP,
            rptr: 0,
        };
        g.srand(seed);
        g
    }

    /// 重新播種。種子 0 與 1 相同（glibc 的行為）。
    pub fn srand(&mut self, seed: u32) {
        let seed = if seed == 0 { 1 } else { seed };
        self.state[0] = seed as i32;
        let mut word = seed as i32;
        for slot in self.state.iter_mut().skip(1) {
            // state[i] = (16807 * state[i - 1]) % 2147483647，避開 31 位元溢位
            let hi = i64::from(word) / 127_773;
            let lo = i64::from(word) % 127_773;
            let mut w = (16_807 * lo - 2_836 * hi) as i32;
            if w < 0 {
                w += 2_147_483_647;
            }
            word = w;
            *slot = word;
        }
        self.fptr = Self::SEP;
        self.rptr = 0;
        for _ in 0..Self::DEG * 10 {
            self.rand();
        }
    }

    /// 下一個亂數，範圍 0 到 [`RAND_MAX`]。
    pub fn rand(&mut self) -> i32 {
        let sum = (self.state[self.fptr] as u32).wrapping_add(self.state[self.rptr] as u32);
        self.state[self.fptr] = sum as i32;
        let result = (sum >> 1) as i32;
        self.fptr += 1;
        if self.fptr >= Self::DEG {
            self.fptr = 0;
            self.rptr += 1;
        } else {
            self.rptr += 1;
            if self.rptr >= Self::DEG {
                self.rptr = 0;
            }
        }
        result
    }
}

/// 標準 MT19937（32 位元），輸出與 `std::mt19937` 相同。
#[derive(Debug, Clone)]
pub struct Mt19937 {
    mt: [u32; Self::N],
    index: usize,
}

impl Mt19937 {
    const N: usize = 624;
    const M: usize = 397;
    /// `std::mt19937` 預設建構的種子。
    pub const DEFAULT_SEED: u32 = 5489;

    /// 以 `seed` 初始化，相當於 `std::mt19937(seed)`。
    pub fn new(seed: u32) -> Self {
        let mut g = Mt19937 {
            mt: [0; Self::N],
            index: Self::N,
        };
        g.seed(seed);
        g
    }

    /// 重新播種，相當於 `std::mt19937::seed(value)`。
    pub fn seed(&mut self, value: u32) {
        self.mt[0] = value;
        for i in 1..Self::N {
            let prev = self.mt[i - 1];
            self.mt[i] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        self.index = Self::N;
    }

    fn twist(&mut self) {
        const UPPER: u32 = 0x8000_0000;
        const LOWER: u32 = 0x7fff_ffff;
        for i in 0..Self::N {
            let y = (self.mt[i] & UPPER) | (self.mt[(i + 1) % Self::N] & LOWER);
            let mut next = self.mt[(i + Self::M) % Self::N] ^ (y >> 1);
            if y & 1 != 0 {
                next ^= 0x9908_b0df;
            }
            self.mt[i] = next;
        }
        self.index = 0;
    }

    /// 下一個 32 位元輸出，相當於 `std::mt19937::operator()`。
    pub fn next_u32(&mut self) -> u32 {
        if self.index >= Self::N {
            self.twist();
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// Lemire 的幾乎無除法降階法，對應 libstdc++ 的 `_S_nd<uint64_t>`。回傳 `[0, range)` 的均勻值。
    fn downscale(&mut self, range: u32) -> u32 {
        let mut product = u64::from(self.next_u32()) * u64::from(range);
        let mut low = product as u32;
        if low < range {
            let threshold = range.wrapping_neg() % range;
            while low < threshold {
                product = u64::from(self.next_u32()) * u64::from(range);
                low = product as u32;
            }
        }
        (product >> 32) as u32
    }

    /// `uniform_int_distribution` 在 `uctype` 為 64 位元無號整數時的演算法（`a`、`b` 已由呼叫端轉成 `uctype`）。
    fn uniform_u64(&mut self, a: u64, b: u64) -> u64 {
        const URNGRANGE: u64 = 0xFFFF_FFFF;
        let urange = b.wrapping_sub(a);
        let ret = if URNGRANGE > urange {
            // 降階：urange + 1 一定放得進 32 位元
            u64::from(self.downscale((urange + 1) as u32))
        } else if URNGRANGE < urange {
            // 升階：每個值都可唯一寫成 (urngrange + 1) * high + low
            loop {
                let uerngrange = URNGRANGE + 1;
                let tmp = uerngrange.wrapping_mul(self.uniform_u64(0, urange / uerngrange));
                let ret = tmp.wrapping_add(u64::from(self.next_u32()));
                if !(ret > urange || ret < tmp) {
                    break ret;
                }
            }
        } else {
            u64::from(self.next_u32())
        };
        ret.wrapping_add(a)
    }

    /// `std::uniform_int_distribution<int>(a, b)(gen)`，閉區間 `[a, b]`。`a` 必須不大於 `b`。
    pub fn uniform_int(&mut self, a: i32, b: i32) -> i32 {
        debug_assert!(a <= b);
        // C++ 先把 int 轉成 unsigned long（符號延伸），再相減
        self.uniform_u64(i64::from(a) as u64, i64::from(b) as u64) as i32
    }

    /// `std::uniform_int_distribution<std::size_t>(a, b)(gen)`，閉區間 `[a, b]`。`a` 必須不大於 `b`。
    pub fn uniform_usize(&mut self, a: usize, b: usize) -> usize {
        debug_assert!(a <= b);
        self.uniform_u64(a as u64, b as u64) as usize
    }
}

impl Default for Mt19937 {
    fn default() -> Self {
        Mt19937::new(Self::DEFAULT_SEED)
    }
}

/// 遊戲用亂數：一個 glibc `rand()` 加一個 `mt19937`。由呼叫端持有並傳入，不放全域。
///
/// 對拍模式用 [`GameRng::with_seed`] 或 [`GameRng::with_seeds`] 固定種子。
/// 需要多個獨立的 `mt19937`（C++ 的 `GameSession::rng_` 與 `Mission` 各有一個）時，直接建立 [`Mt19937`]。
#[derive(Debug, Clone)]
pub struct GameRng {
    glibc: GlibcRandom,
    mt: Mt19937,
}

impl GameRng {
    /// 以目前時間為種子。`rand()` 取秒數（同 `srand((unsigned) time(NULL))`），`mt19937` 混入奈秒。
    pub fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let secs = now.as_secs() as u32;
        let mt_seed = secs ^ now.subsec_nanos().rotate_left(13) ^ (now.as_secs() >> 32) as u32;
        GameRng::with_seeds(secs, mt_seed)
    }

    /// 兩個產生器用同一個種子。
    pub fn with_seed(seed: u32) -> Self {
        GameRng::with_seeds(seed, seed)
    }

    /// `rand()` 與 `mt19937` 各用各的種子。
    pub fn with_seeds(rand_seed: u32, mt_seed: u32) -> Self {
        GameRng {
            glibc: GlibcRandom::new(rand_seed),
            mt: Mt19937::new(mt_seed),
        }
    }

    /// 對應 `srand(seed)`。
    pub fn srand(&mut self, seed: u32) {
        self.glibc.srand(seed);
    }

    /// 重新播種 `mt19937`。
    pub fn seed_mt(&mut self, seed: u32) {
        self.mt.seed(seed);
    }

    /// 對應 `rand()`，範圍 0 到 [`RAND_MAX`]。
    pub fn rand(&mut self) -> i32 {
        self.glibc.rand()
    }

    /// 對應 `mt19937()` 的下一個輸出。
    pub fn mt19937(&mut self) -> u32 {
        self.mt.next_u32()
    }

    /// 對應 `std::uniform_int_distribution<int>(a, b)(rng)`。
    pub fn uniform_int(&mut self, a: i32, b: i32) -> i32 {
        self.mt.uniform_int(a, b)
    }

    /// 對應 `std::uniform_int_distribution<std::size_t>(a, b)(rng)`。
    pub fn uniform_usize(&mut self, a: usize, b: usize) -> usize {
        self.mt.uniform_usize(a, b)
    }

    /// 內部的 `mt19937`，供需要直接取用的呼叫端。
    pub fn mt(&mut self) -> &mut Mt19937 {
        &mut self.mt
    }
}

impl Default for GameRng {
    fn default() -> Self {
        GameRng::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../../tests/fixtures/rng_golden.rs");

    fn take<T>(mut f: impl FnMut() -> T) -> [T; 20] {
        std::array::from_fn(|_| f())
    }

    fn mix32(sum: &mut u32, x: &mut u32, v: u32, i: u32) {
        *sum = sum.wrapping_add(v);
        *x ^= v.wrapping_mul(2_654_435_761).wrapping_add(i);
    }

    fn mix64(sum: &mut u64, x: &mut u64, v: u64, i: u64) {
        *sum = sum.wrapping_add(v);
        *x ^= v.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(i);
    }

    #[test]
    fn glibc_rand_first_values() {
        let mut g = GlibcRandom::new(1);
        assert_eq!(take(|| g.rand()), GLIBC_RAND_SEED_1);
        // glibc 對 srand(1) 的著名第一個值
        assert_eq!(GLIBC_RAND_SEED_1[0], 1_804_289_383);
        let mut g = GlibcRandom::new(12345);
        assert_eq!(take(|| g.rand()), GLIBC_RAND_SEED_12345);
        // 種子 0 視為 1
        let mut g = GlibcRandom::new(0);
        assert_eq!(take(|| g.rand()), GLIBC_RAND_SEED_0);
        assert_eq!(GLIBC_RAND_SEED_0, GLIBC_RAND_SEED_1);
        // 高位元種子：state[0] 在 glibc 是負的 int32
        let mut g = GlibcRandom::new(0xFFFF_FFFF);
        assert_eq!(take(|| g.rand()), GLIBC_RAND_SEED_FFFFFFFF);
        let mut g = GlibcRandom::new(0x8000_0000);
        assert_eq!(take(|| g.rand()), GLIBC_RAND_SEED_80000000);
    }

    #[test]
    fn glibc_rand_long_run() {
        for (seed, (want_sum, want_x)) in [
            (1u32, GLIBC_RAND_SUM_SEED_1),
            (12345, GLIBC_RAND_SUM_SEED_12345),
            (0xFFFF_FFFF, GLIBC_RAND_SUM_SEED_FFFFFFFF),
        ] {
            let mut g = GlibcRandom::new(seed);
            let (mut sum, mut x) = (0u32, 0u32);
            for i in 0..100_000u32 {
                mix32(&mut sum, &mut x, g.rand() as u32, i);
            }
            assert_eq!((sum, x), (want_sum, want_x), "seed {seed}");
        }
    }

    #[test]
    fn glibc_rand_stays_in_range_and_reseeds() {
        let mut g = GlibcRandom::new(7);
        for _ in 0..10_000 {
            let v = g.rand();
            assert!((0..=RAND_MAX).contains(&v));
        }
        g.srand(1);
        assert_eq!(take(|| g.rand()), GLIBC_RAND_SEED_1);
    }

    #[test]
    fn game_rng_rand_matches_c_idiom() {
        // 慣用的 rand() % 100
        let mut r = GameRng::with_seed(1);
        let got: [i32; 20] = take(|| r.rand() % 100);
        assert_eq!(got, GLIBC_RAND_MOD100_SEED_1);
    }

    #[test]
    fn mt19937_first_values() {
        let mut g = Mt19937::default();
        assert_eq!(take(|| g.next_u32()), MT19937_DEFAULT);
        let mut g = Mt19937::new(1);
        assert_eq!(take(|| g.next_u32()), MT19937_SEED_1);
        let mut g = Mt19937::new(12345);
        assert_eq!(take(|| g.next_u32()), MT19937_SEED_12345);
        let mut g = Mt19937::new(0xFFFF_FFFF);
        assert_eq!(take(|| g.next_u32()), MT19937_SEED_FFFFFFFF);
    }

    #[test]
    fn mt19937_standard_10000th_value() {
        // C++ 標準規定：預設建構的 mt19937 第 10000 次呼叫必須回傳 4123659995
        let mut g = Mt19937::default();
        let mut v = 0;
        for _ in 0..10_000 {
            v = g.next_u32();
        }
        assert_eq!(v, 4_123_659_995);
        assert_eq!(v, MT19937_DEFAULT_10000TH);
    }

    #[test]
    fn mt19937_long_run() {
        let mut g = Mt19937::new(12345);
        let (mut sum, mut x) = (0u32, 0u32);
        for i in 0..100_000u32 {
            mix32(&mut sum, &mut x, g.next_u32(), i);
        }
        assert_eq!((sum, x), MT19937_SUM_SEED_12345);
    }

    #[test]
    fn uniform_int_matches_libstdcxx() {
        for &(seed, a, b, first, want_sum, want_x) in UNIFORM_INT_CASES {
            let mut g = Mt19937::new(seed);
            let (a32, b32) = (a as i32, b as i32);
            let got: [i64; 20] = take(|| i64::from(g.uniform_int(a32, b32)));
            assert_eq!(got, first, "seed {seed} [{a}, {b}] 前 20 個");
            let (mut sum, mut x) = (0u64, 0u64);
            for i in 0..100_000u64 {
                // C++ 端以 (uint64_t)(int64_t)v 混合
                mix64(
                    &mut sum,
                    &mut x,
                    i64::from(g.uniform_int(a32, b32)) as u64,
                    i,
                );
            }
            assert_eq!((sum, x), (want_sum, want_x), "seed {seed} [{a}, {b}] 長跑");
        }
    }

    #[test]
    fn uniform_usize_matches_libstdcxx() {
        for &(seed, a, b, first, want_sum, want_x) in UNIFORM_USIZE_CASES {
            let mut g = Mt19937::new(seed);
            let got: [u64; 20] = take(|| g.uniform_usize(a as usize, b as usize) as u64);
            assert_eq!(got, first, "seed {seed} [{a}, {b}] 前 20 個");
            let (mut sum, mut x) = (0u64, 0u64);
            for i in 0..100_000u64 {
                mix64(
                    &mut sum,
                    &mut x,
                    g.uniform_usize(a as usize, b as usize) as u64,
                    i,
                );
            }
            assert_eq!((sum, x), (want_sum, want_x), "seed {seed} [{a}, {b}] 長跑");
        }
    }

    #[test]
    fn game_rng_delegates_and_is_deterministic() {
        let mut a = GameRng::with_seed(12345);
        let mut b = GameRng::with_seeds(12345, 12345);
        assert_eq!(a.rand(), GLIBC_RAND_SEED_12345[0]);
        assert_eq!(a.mt19937(), MT19937_SEED_12345[0]);
        assert_eq!(b.rand(), GLIBC_RAND_SEED_12345[0]);
        a.srand(1);
        assert_eq!(a.rand(), GLIBC_RAND_SEED_1[0]);
        a.seed_mt(1);
        assert_eq!(a.mt().next_u32(), MT19937_SEED_1[0]);
        let mut c = GameRng::with_seed(12345);
        let (a0, b0) = (UNIFORM_INT_CASES[0].1 as i32, UNIFORM_INT_CASES[0].2 as i32);
        assert_eq!(c.uniform_int(a0, b0) as i64, UNIFORM_INT_CASES[0].3[0]);
        let mut d = GameRng::with_seed(12345);
        assert_eq!(d.uniform_usize(0, 7) as u64, UNIFORM_USIZE_CASES[0].3[0]);
    }

    #[test]
    fn game_rng_new_produces_values() {
        let mut r = GameRng::new();
        let v = r.rand();
        assert!((0..=RAND_MAX).contains(&v));
        let u = r.uniform_int(1, 6);
        assert!((1..=6).contains(&u));
        let _ = GameRng::default();
    }
}
