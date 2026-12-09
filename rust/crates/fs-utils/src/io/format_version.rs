// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/io/formatversion.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。

/// 存檔格式的版本號，由主、次版本組成。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatVersion {
    major_version: i32,
    minor_version: i32,
}

impl FormatVersion {
    pub fn new(v_maj: u8, v_min: u8) -> Self {
        FormatVersion {
            major_version: v_maj as i32,
            minor_version: v_min as i32,
        }
    }

    pub fn major_version(&self) -> i32 {
        self.major_version
    }

    pub fn minor_version(&self) -> i32 {
        self.minor_version
    }

    /// 合併值，例如 v1.1 為 `0x0101`。
    pub fn combined(&self) -> i32 {
        (self.major_version << 8) | self.minor_version
    }

    /// 此版本是否大於給定的 `v_maj.v_min`。
    pub fn gt(&self, v_maj: u8, v_min: u8) -> bool {
        let v_maj = v_maj as i32;
        let v_min = v_min as i32;
        if self.major_version > v_maj {
            true
        } else if self.major_version == v_maj {
            self.minor_version > v_min
        } else {
            false
        }
    }
}

/// 對應 C++ `operator==(int)`，與 `combined()` 比較。
impl PartialEq<i32> for FormatVersion {
    fn eq(&self, other: &i32) -> bool {
        self.combined() == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combined_and_compare() {
        let v = FormatVersion::new(1, 1);
        assert_eq!(v.major_version(), 1);
        assert_eq!(v.minor_version(), 1);
        assert_eq!(v.combined(), 0x0101);
        assert!(v == 0x0101);
        assert!(v != 0x0100);
        assert!(FormatVersion::new(1, 0) == 0x0100);
    }

    #[test]
    fn greater_than() {
        let v = FormatVersion::new(1, 3);
        assert!(!v.gt(1, 3));
        assert!(v.gt(1, 2));
        assert!(!v.gt(1, 4));
        assert!(!v.gt(2, 0));
        assert!(v.gt(0, 9));
        assert!(FormatVersion::new(2, 0).gt(1, 3));
        assert!(FormatVersion::new(1, 4).gt(1, 3));
    }
}
