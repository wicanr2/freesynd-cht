// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/ipastim.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/ipastim.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 智力（Intelligence）、感知（Perception）、腎上腺素（Adrenaline）三條長條的數值，以及它們對速度等的倍率。
//! `amount`、`effect`、`dependency` 都是 `uint8_t` 百分比，倍率是 `float`。
//!
//! 照搬的 C++ 行為：
//!
//! - 建構時 `effect` 先設 50，再被 `setLevels(amount, dependency)` 的預設引數 0 蓋掉，所以建構後 `effect` 為 0。
//! - `get_multiplier` 在減益時以 `double` 算 `1.0 / part_of_two(...)` 再縮成 `float`。

use fs_utils::misc::timer::Timer;

/// 對應 C++ `IPAStim::IPAType`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum IPAType {
    Adrenaline = 0,
    Perception = 1,
    Intelligence = 2,
}

/// 對應 C++ `IPAStim::IPADir`：增益或減益。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IPADir {
    Boost,
    Reduce,
}

/// 對應 C++ `IPAStim`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IPAStim {
    ipa_type: IPAType,
    /// 注入的藥量，玩家設定的亮色長條。50 為中間點。
    amount: u8,
    /// 實際效果的暗色長條。
    effect: u8,
    /// 依賴程度。50 為中間點，越高效果持續越短。
    dependency: u8,
    /// 控制 `effect` 更新的計時器（1000 ms）。
    effect_timer: Timer,
    /// 控制 `dependency` 更新的計時器（4500 ms）。
    dependency_timer: Timer,
}

impl IPAStim {
    /// 對應 `IPAStim(ipa_type, amount = 50, dependency = 50)`。
    pub fn new(ipa_type: IPAType, amount: u8, dependency: u8) -> Self {
        let mut s = IPAStim {
            ipa_type,
            amount: 0,
            effect: 50,
            dependency: 0,
            effect_timer: Timer::new(1000),
            dependency_timer: Timer::new(4500),
        };
        // C++ 在建構子本體呼叫 setLevels(amount, dependency)，effect 取預設引數 0
        s.set_levels(amount, dependency, 0);
        s
    }

    /// 預設引數版本：`amount` 與 `dependency` 都是 50。
    pub fn with_defaults(ipa_type: IPAType) -> Self {
        IPAStim::new(ipa_type, 50, 50)
    }

    pub fn type_(&self) -> IPAType {
        self.ipa_type
    }

    pub fn amount(&self) -> u8 {
        self.amount
    }

    pub fn set_amount(&mut self, percentage: u8) {
        self.amount = percentage;
    }

    pub fn dependency(&self) -> u8 {
        self.dependency
    }

    pub fn effect(&self) -> u8 {
        self.effect
    }

    /// 倍率，範圍 0.5 到 2，中性值為 1。
    pub fn get_multiplier(&self) -> f32 {
        // 依賴在中間點、沒有改造時，腎上腺素拉滿速度加倍，拉到底速度減半。
        // 增益時由 1 到 2，減益時由 0.5 到 1。
        let magnitude = self.get_magnitude();

        if self.direction() == IPADir::Boost {
            // magnitude 0 到 100 對應 1 到 2
            let mult = self.part_of_two(magnitude);
            debug_assert!((1.0..=2.0).contains(&mult));
            mult
        } else {
            // 範圍 0.5 往 1：1.0 是 double，除法以 double 計算後縮成 float
            let mult = (1.0_f64 / f64::from(self.part_of_two(magnitude))) as f32;
            debug_assert!((0.5..=1.0).contains(&mult));
            mult
        }
    }

    /// 百分比（0 到 100）。原版資料檔用 0 到 255 的 `uint8`，由這個函式換算：
    /// `(uint8_t)((float)v / 256.0 * 100.0)`，除法與乘法都以 `double` 計算。
    pub fn set_levels_256(&mut self, amount: i32, dependency: i32, effect: i32) {
        let conv = |v: i32| -> u8 { ((v as f32) as f64 / 256.0 * 100.0) as u8 };
        self.set_levels(conv(amount), conv(dependency), conv(effect));
    }

    /// 以經過的毫秒推進 `effect` 與 `dependency`。
    pub fn process_ticks(&mut self, elapsed: u32) {
        // 原版觀察：
        // * effect 約每秒移動一格
        // * dependency 約每 5、6 次 effect 移動一次
        // * effect 與 amount 無關：把 amount 撥到另一邊，effect 留在原處
        // * 長條有 50 個位置，一次移動 1%
        if self.effect_timer.update(elapsed) {
            if self.effect > self.amount {
                self.effect -= 1;
            } else if self.effect < self.amount {
                self.effect += 1;
            } else {
                // effect 追上 amount 之後，兩者一起往 dependency 移動
                if self.amount > self.dependency {
                    self.amount -= 1;
                    self.effect = self.amount;
                } else if self.amount < self.dependency {
                    self.amount += 1;
                    self.effect = self.amount;
                }
            }
            debug_assert!(self.effect <= 100);
        }

        // dependency 一直往 amount 靠近
        if self.dependency_timer.update(elapsed) {
            if self.dependency > self.amount {
                self.dependency -= 1;
            } else if self.dependency < self.amount {
                self.dependency += 1;
            } else if self.amount < 50 {
                self.amount += 1;
                self.dependency += 1;
            } else if self.amount > 50 {
                self.amount -= 1;
                self.dependency -= 1;
            }
            debug_assert!(self.dependency <= 100);
        }
    }

    /// 參數是百分比；用原版資料檔的數值請走 [`IPAStim::set_levels_256`]。
    fn set_levels(&mut self, amount: u8, dependency: u8, effect: u8) {
        self.amount = amount;
        self.dependency = dependency;
        self.effect = effect;
    }

    /// 把百分比換成 1 到 2 之間的值（不是 0 到 2）。
    fn part_of_two(&self, percentage: i32) -> f32 {
        ((percentage as f32) / 100.0_f32) + 1.0_f32
    }

    fn direction(&self) -> IPADir {
        if i32::from(self.amount) - i32::from(self.dependency) >= 0 {
            IPADir::Boost
        } else {
            IPADir::Reduce
        }
    }

    fn get_magnitude(&self) -> i32 {
        if self.dependency < self.amount {
            i32::from(self.amount) - i32::from(self.dependency)
        } else {
            i32::from(self.dependency) - i32::from(self.amount)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructor_leaves_effect_zero() {
        let s = IPAStim::with_defaults(IPAType::Adrenaline);
        assert_eq!((s.amount(), s.dependency(), s.effect()), (50, 50, 0));
        assert_eq!(s.type_(), IPAType::Adrenaline);
        let s = IPAStim::new(IPAType::Perception, 70, 20);
        assert_eq!((s.amount(), s.dependency(), s.effect()), (70, 20, 0));
    }

    #[test]
    fn multiplier_boost_and_reduce() {
        let mut s = IPAStim::with_defaults(IPAType::Adrenaline);
        assert_eq!(s.get_multiplier(), 1.0);
        s.set_amount(100); // 差 50，增益
        assert_eq!(s.get_multiplier(), 1.5);
        s.set_amount(50);
        s.set_levels(0, 100, 0); // 差 100，減益：1 / 2
        assert_eq!(s.get_multiplier(), 0.5);
        s.set_levels(0, 50, 0); // 差 50：1 / 1.5 以 double 計算後縮成 float
        assert_eq!(s.get_multiplier(), (1.0_f64 / 1.5_f64) as f32);
        // amount 等於 dependency 算增益，倍率 1
        s.set_levels(30, 30, 0);
        assert_eq!(s.get_multiplier(), 1.0);
    }

    #[test]
    fn set_levels_256_truncates_percentages() {
        let mut s = IPAStim::with_defaults(IPAType::Intelligence);
        s.set_levels_256(255, 128, 64);
        assert_eq!((s.amount(), s.dependency(), s.effect()), (99, 50, 25));
        s.set_levels_256(0, 1, 2);
        assert_eq!((s.amount(), s.dependency(), s.effect()), (0, 0, 0));
    }

    #[test]
    fn process_ticks_effect_catches_up_then_both_drift() {
        // amount 70、dependency 50、effect 0：每次 effect 計時器觸發（累計超過 1000 ms）effect 加 1
        let mut s = IPAStim::new(IPAType::Adrenaline, 70, 50);
        // Timer 以 `>` 判斷：1000 不觸發，1001 觸發
        s.process_ticks(1000);
        assert_eq!(s.effect(), 0);
        s.process_ticks(1);
        assert_eq!(s.effect(), 1);
        for _ in 0..69 {
            s.process_ticks(1001);
        }
        assert_eq!(s.effect(), 70);
        // 這段時間 dependency 計時器（4500 ms）也觸發過幾次，dependency 往 amount 靠近
        assert!(s.dependency() > 50);
        // effect 追上 amount 之後，amount 與 effect 一起往 dependency 降
        let before = s.amount();
        assert_eq!(s.effect(), before);
        s.process_ticks(1001);
        assert!(s.amount() < before);
        assert_eq!(s.effect(), s.amount());
    }

    /// 對拍：C++ 參考版（commit 6f34330，freesynd-build 映像）對同一組輸入的逐步軌跡，只比長度與 FNV-1a 64 雜湊。
    /// 每步輸出 `amount effect dependency multiplier位元`；經過時間由 `lcg` 產生（0 到 1499 ms）。
    fn trace(mut s: IPAStim, seed: u32, steps: usize) -> String {
        use crate::model::test_support::lcg;
        let line = |s: &IPAStim, out: &mut String| {
            out.push_str(&format!(
                "{} {} {} {:08x}\n",
                s.amount(),
                s.effect(),
                s.dependency(),
                s.get_multiplier().to_bits()
            ));
        };
        let mut out = String::new();
        line(&s, &mut out);
        let mut st = seed;
        for _ in 0..steps {
            s.process_ticks(lcg(&mut st) % 1500);
            line(&s, &mut out);
        }
        out
    }

    #[test]
    fn trace_matches_cpp_reference() {
        use crate::model::test_support::fnv1a64;
        let mut c0 = IPAStim::with_defaults(IPAType::Adrenaline);
        c0.set_amount(80);
        let c1 = IPAStim::new(IPAType::Perception, 70, 50);
        let c2 = IPAStim::new(IPAType::Intelligence, 20, 60);
        let mut c3 = IPAStim::with_defaults(IPAType::Adrenaline);
        c3.set_levels_256(200, 100, 128);
        let mut c4 = IPAStim::with_defaults(IPAType::Perception);
        c4.set_levels_256(0, 255, 30);
        let golden: [(IPAStim, u32, usize, u64); 5] = [
            (c0, 4242, 10799, 0x9ea6_fc5b_bccb_5dc5),
            (c1, 4243, 10802, 0x947f_c30f_478b_6075),
            (c2, 4244, 10799, 0x9351_9e45_5646_e4f2),
            (c3, 4245, 10818, 0x5d66_4faf_c922_e1ff),
            (c4, 4246, 10741, 0x4cc1_f324_83df_425e),
        ];
        for (i, (s, seed, len, hash)) in golden.into_iter().enumerate() {
            let t = trace(s, seed, 600);
            assert_eq!(t.len(), len, "ipa{i} 長度");
            assert_eq!(fnv1a64(t.as_bytes()), hash, "ipa{i} 雜湊");
        }
    }

    #[test]
    fn dependency_moves_toward_amount_when_only_its_timer_fires() {
        // effect 計時器 1000 ms、dependency 計時器 4500 ms；一次給 4501 ms 兩個都會觸發一次。
        // amount 等於 effect 時 effect 那邊往 dependency 移動，所以用 amount 比 dependency 大的設定觀察 dependency 這一邊。
        let mut s = IPAStim::new(IPAType::Perception, 60, 40);
        s.set_levels(60, 40, 60); // effect 已追上 amount
        s.process_ticks(4501);
        // effect 計時器先處理：amount 與 effect 一起往 dependency 降一格（59）；
        // dependency 計時器再處理：dependency 往 amount 升一格（41）
        assert_eq!((s.amount(), s.effect(), s.dependency()), (59, 59, 41));
        // 兩者都落在 50 時維持不動
        let mut s2 = IPAStim::new(IPAType::Perception, 50, 50);
        s2.set_levels(50, 50, 50);
        s2.process_ticks(4501);
        assert_eq!((s2.amount(), s2.effect(), s2.dependency()), (50, 50, 50));
    }
}
