// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/io/resources.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 原版資料檔名。C++ 的 printf 樣式巨集改成函式。

use crate::common::Lang;

pub const TILE_SET: &str = "hblk01.dat";
pub const TILE_TYPES: &str = "col01.dat";

/// C++ `MISSION_PATTERN_*`：依語言選任務檔名。
pub fn mission_file(lang: Lang, n: u32) -> String {
    match lang {
        Lang::French => format!("miss1{n:02}.dat"),
        Lang::Italian => format!("miss2{n:02}.dat"),
        Lang::German => format!("miss3{n:02}.dat"),
        _ => format!("miss{n:02}.dat"),
    }
}

/// C++ `GAME_PATTERN`。
pub fn game_file(n: u32) -> String {
    format!("game{n:02}.dat")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert_eq!(mission_file(Lang::English, 3), "miss03.dat");
        assert_eq!(mission_file(Lang::ChineseTc, 3), "miss03.dat");
        assert_eq!(mission_file(Lang::Japanese, 3), "miss03.dat");
        assert_eq!(mission_file(Lang::ChineseSc, 3), "miss03.dat");
        assert_eq!(mission_file(Lang::German, 12), "miss312.dat");
        assert_eq!(game_file(7), "game07.dat");
    }
}
