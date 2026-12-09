// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/time.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/time.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 遊戲內時間。欄位與運算都是 `uint32_t`：加法用 `wrapping_add`，C++ 對 `int` 常數與 `uint32_t` 混算的地方照無號處理。
//!
//! 照搬的 C++ 行為：
//!
//! - `update_time` 在 `current_day >= 365` 時把日數設回 1，第 365 天與超出的日數都被吃掉。
//! - `set_time` 只拒絕 `day > 365`，day 為 0 或 365 都收。

/// 對應 C++ `GameTime`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameTime {
    current_hour: u32,
    current_day: u32,
    current_year: u32,
    /// 遊戲內一小時的毫秒數。
    hour_duration_in_ms: u32,
    /// 自上次換算小時以來累積的毫秒。
    time_elapsed: u32,
}

impl Default for GameTime {
    fn default() -> Self {
        GameTime::new()
    }
}

impl GameTime {
    /// 一年的天數（`kNbDaysInYear`）。
    pub const NB_DAYS_IN_YEAR: i32 = 365;
    /// 一天的小時數（`kNbHourInDay`）。
    pub const NB_HOUR_IN_DAY: i32 = 24;
    /// 預設的一小時毫秒數（`kDefaultHourDurationInMs`）。
    const DEFAULT_HOUR_DURATION_IN_MS: i32 = 4000;

    pub fn new() -> Self {
        let mut t = GameTime {
            current_hour: 0,
            current_day: 0,
            current_year: 0,
            hour_duration_in_ms: Self::DEFAULT_HOUR_DURATION_IN_MS as u32,
            time_elapsed: 0,
        };
        t.reset();
        t
    }

    /// 還原成預設值：第 85 年第 1 天 0 時。
    pub fn reset(&mut self) {
        self.current_hour = 0;
        self.current_day = 1;
        self.current_year = 85;
        self.time_elapsed = 0;
    }

    /// 強制設定時間。`hour` 須小於 24，`day` 不可大於 365，否則不改。
    pub fn set_time(&mut self, year: u32, day: u32, hour: u32) {
        if hour >= Self::NB_HOUR_IN_DAY as u32 || day > Self::NB_DAYS_IN_YEAR as u32 {
            return;
        }
        self.current_hour = hour;
        self.current_day = day;
        self.current_year = year;
    }

    pub fn current_hour(&self) -> u32 {
        self.current_hour
    }

    pub fn current_day(&self) -> u32 {
        self.current_day
    }

    pub fn current_year(&self) -> u32 {
        self.current_year
    }

    /// 加上經過的毫秒，回傳這段時間相當於幾個遊戲小時。
    pub fn update_time(&mut self, elapsed: u32) -> u32 {
        let hour_in_day = Self::NB_HOUR_IN_DAY as u32;
        let days_in_year = Self::NB_DAYS_IN_YEAR as u32;

        self.time_elapsed = self.time_elapsed.wrapping_add(elapsed);
        // 經過時間含的小時數
        let hours_in_elapsed = self.time_elapsed / self.hour_duration_in_ms;
        // 這些小時含的天數
        let days_in_elapsed = hours_in_elapsed / hour_in_day;

        // 不足一小時的毫秒留到下次
        self.time_elapsed %= self.hour_duration_in_ms;

        self.current_hour = self
            .current_hour
            .wrapping_add(hours_in_elapsed % hour_in_day);
        if self.current_hour >= hour_in_day {
            self.current_hour -= hour_in_day;
            self.current_day = self.current_day.wrapping_add(1);
        }
        self.current_day = self
            .current_day
            .wrapping_add(days_in_elapsed % days_in_year);
        if self.current_day >= days_in_year {
            self.current_day = 1;
            self.current_year = self.current_year.wrapping_add(1);
        }
        self.current_year = self
            .current_year
            .wrapping_add(days_in_elapsed / days_in_year);

        hours_in_elapsed
    }

    /// 時間字串，格式 `HH:日:年NC`，小時補零到兩位。
    pub fn get_time_as_str(&self) -> String {
        format!(
            "{:02}:{}:{}NC",
            self.current_hour, self.current_day, self.current_year
        )
    }

    /// 把一小時改成 1000 毫秒。
    pub fn cheat_accelerate_time(&mut self) {
        self.hour_duration_in_ms = 1000;
    }

    /// 由毫秒數換算天與小時，回傳 `(days, hours)`。
    pub fn get_day_hour_from_period(&self, elapsed: u32) -> (u32, u32) {
        let hour_elapsed = elapsed / self.hour_duration_in_ms;
        (hour_elapsed / 24, hour_elapsed % 24)
    }

    /// 與較早的時間相差幾天。兩者相同或 `previous_time` 較晚時為 0。
    pub fn diff_in_days(&self, previous_time: &GameTime) -> u32 {
        let mut nb_days: u32 = 0;
        let days_in_year = Self::NB_DAYS_IN_YEAR as u32;

        if self.current_year > previous_time.current_year {
            let diff_in_years = self.current_year - previous_time.current_year;
            // 先補完前一年剩下的天數
            nb_days = nb_days.wrapping_add(days_in_year.wrapping_sub(previous_time.current_day));
            // 再加後面幾年的天數
            nb_days = nb_days.wrapping_add(diff_in_years.wrapping_mul(self.current_day));
        } else if self.current_year == previous_time.current_year
            && self.current_day > previous_time.current_day
        {
            nb_days = self.current_day - previous_time.current_day;
        }

        nb_days
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 以下情境對應 C++ `kernel/test/timetest.cpp`。

    #[test]
    fn initial_values_and_string() {
        let t = GameTime::new();
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (0, 1, 85)
        );
        assert_eq!(t.get_time_as_str(), "00:1:85NC");
    }

    #[test]
    fn update_with_default_hour_duration() {
        let mut t = GameTime::new();
        assert_eq!(t.update_time(2000), 0);

        assert_eq!(t.update_time(3500), 1); // 剩 1500
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (1, 1, 85)
        );

        assert_eq!(t.update_time(2500), 1); // 剩 0
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (2, 1, 85)
        );

        assert_eq!(t.update_time(87000), 21); // 剩 3000
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (23, 1, 85)
        );

        assert_eq!(t.update_time(1500), 1); // 剩 500
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (0, 2, 85)
        );
        assert_eq!(t.get_time_as_str(), "00:2:85NC");
    }

    #[test]
    fn update_with_accelerated_hour_duration() {
        let mut t = GameTime::new();
        t.cheat_accelerate_time();
        assert_eq!(t.update_time(8_808_000), 8808);
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (0, 3, 86)
        );

        t.reset();
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (0, 1, 85)
        );
    }

    #[test]
    fn day_overflow_resets_to_day_one() {
        // 第 364 天 23 時再過一小時：日數變 365，C++ 直接設回第 1 天並進位年份
        let mut t = GameTime::new();
        t.set_time(85, 364, 23);
        assert_eq!(t.update_time(4000), 1);
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (0, 1, 86)
        );
    }

    #[test]
    fn day_hour_from_period() {
        let t = GameTime::new();
        assert_eq!(t.get_day_hour_from_period(308_000), (3, 5));
    }

    #[test]
    fn set_time_validation() {
        let mut t = GameTime::new();
        t.set_time(90, 10, 24);
        assert_eq!(t, GameTime::new());
        t.set_time(90, 366, 3);
        assert_eq!(t, GameTime::new());
        t.set_time(90, 365, 3);
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (3, 365, 90)
        );
        t.set_time(91, 0, 0);
        assert_eq!(
            (t.current_hour(), t.current_day(), t.current_year()),
            (0, 0, 91)
        );
    }

    #[test]
    fn diff_in_days_cases() {
        let previous = GameTime::new();
        let mut cut = GameTime::new();
        assert_eq!(cut.diff_in_days(&previous), 0);

        cut.set_time(85, 1, 2);
        assert_eq!(cut.diff_in_days(&previous), 0);

        let mut later = GameTime::new();
        later.set_time(86, 10, 2);
        assert_eq!(cut.diff_in_days(&later), 0);

        cut.set_time(85, 3, 3);
        assert_eq!(cut.diff_in_days(&previous), 2);

        cut.set_time(86, 8, 10);
        assert_eq!(cut.diff_in_days(&previous), 372);
    }

    /// 對拍：C++ 參考版對同一組經過時間的逐步結果（回傳值、年、日、時、字串），只比長度與 FNV-1a 64 雜湊。
    #[test]
    fn trace_matches_cpp_reference() {
        use crate::model::test_support::{fnv1a64, lcg};
        let mut t = GameTime::new();
        let mut out = String::new();
        let mut st: u32 = 99;
        let mut step = |t: &mut GameTime, e: u32| {
            let r = t.update_time(e);
            out.push_str(&format!(
                "{} {} {} {} {}\n",
                r,
                t.current_year(),
                t.current_day(),
                t.current_hour(),
                t.get_time_as_str()
            ));
        };
        for _ in 0..2000 {
            step(&mut t, lcg(&mut st) % 20000);
        }
        t.cheat_accelerate_time();
        for _ in 0..2000 {
            step(&mut t, lcg(&mut st) % 20000);
        }
        let mut a = GameTime::new();
        let mut b = GameTime::new();
        a.set_time(1, 10, 5);
        b.set_time(2, 5, 3);
        out.push_str(&format!(
            "diff {} {}\n",
            b.diff_in_days(&a),
            a.diff_in_days(&b)
        ));
        for _ in 0..30 {
            let v = lcg(&mut st) % 5_000_000;
            let (d, h) = t.get_day_hour_from_period(v);
            out.push_str(&format!("period {v} -> {d} {h}\n"));
        }
        assert_eq!(out.len(), 93043);
        assert_eq!(fnv1a64(out.as_bytes()), 0xa306_b9c1_c7ff_d934);
    }
}
