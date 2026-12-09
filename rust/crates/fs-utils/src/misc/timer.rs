// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/misc/timer.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。

/// 簡單的計時器。以最大時間建立，每個動畫影格以經過的時間呼叫 [`Timer::update`]，
/// 超過最大值時 `update` 回傳 true 並把計數歸零。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timer {
    counter: u32,
    max: u32,
}

impl Timer {
    /// 建立計時器並設定最大時間。
    pub fn new(i_max: u32) -> Self {
        Timer {
            counter: 0,
            max: i_max,
        }
    }

    /// 計數歸零。
    pub fn reset(&mut self) {
        self.counter = 0;
    }

    /// 計數歸零並設定新的最大時間（C++ 的 `reset(uint32_t)` 多載）。
    pub fn reset_with_max(&mut self, i_max: u32) {
        self.counter = 0;
        self.max = i_max;
    }

    /// 累加經過的時間，超過最大值時回傳 true 並把計數歸零。
    pub fn update(&mut self, elapsed: u32) -> bool {
        self.counter = self.counter.wrapping_add(elapsed);
        if self.counter > self.max {
            self.counter = 0;
            return true;
        }
        false
    }

    /// 把計數設成最大值，下次 `update` 必定回傳 true。
    pub fn set_to_max(&mut self) {
        self.counter = self.max;
    }
}

/// 儲存一個布林值的計時器：每次到達最大值，狀態就反轉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoolTimer {
    timer: Timer,
    state: bool,
}

impl BoolTimer {
    /// `i_max` 為計數的最大值，`b_state` 為初始狀態。
    pub fn new(i_max: u32, b_state: bool) -> Self {
        BoolTimer {
            timer: Timer::new(i_max),
            state: b_state,
        }
    }

    /// 目前狀態。
    pub fn state(&self) -> bool {
        self.state
    }

    /// 累加經過的時間，到達最大值時計數歸零、狀態反轉並回傳 true。
    pub fn update(&mut self, elapsed: u32) -> bool {
        let res = self.timer.update(elapsed);
        if res {
            self.state = !self.state;
        }
        res
    }

    /// 計數歸零，狀態不變。
    pub fn reset(&mut self) {
        self.timer.reset();
    }

    /// 計數歸零並設定新的最大時間，狀態不變。
    pub fn reset_with_max(&mut self, i_max: u32) {
        self.timer.reset_with_max(i_max);
    }

    /// 把計數設成最大值，下次 `update` 必定回傳 true。
    pub fn set_to_max(&mut self) {
        self.timer.set_to_max();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_fires_when_counter_exceeds_max() {
        let mut t = Timer::new(100);
        assert!(!t.update(60));
        assert!(!t.update(40)); // 剛好等於 max 不觸發（C++ 為 `>`）
        assert!(t.update(1));
        assert!(!t.update(100));
        assert!(t.update(1));
    }

    #[test]
    fn timer_reset_and_set_to_max() {
        let mut t = Timer::new(100);
        t.update(90);
        t.reset();
        assert!(!t.update(90));
        t.reset_with_max(10);
        assert!(!t.update(10));
        assert!(t.update(1));
        t.set_to_max();
        assert!(t.update(1));
    }

    #[test]
    fn timer_wraps_like_unsigned() {
        let mut t = Timer::new(5);
        t.update(u32::MAX); // 計數 u32::MAX > 5，觸發並歸零
        assert!(!t.update(0));
        let mut t = Timer::new(u32::MAX);
        assert!(!t.update(u32::MAX));
        assert!(!t.update(1)); // 繞回 0，不大於 max
    }

    #[test]
    fn bool_timer_toggles() {
        let mut t = BoolTimer::new(10, false);
        assert!(!t.state());
        assert!(!t.update(10));
        assert!(!t.state());
        assert!(t.update(1));
        assert!(t.state());
        assert!(t.update(11));
        assert!(!t.state());
        t.set_to_max();
        assert!(t.update(1));
        assert!(t.state());
        t.reset();
        t.reset_with_max(3);
        assert!(!t.update(3));
        assert!(t.update(1));
        assert!(!t.state());
    }
}
