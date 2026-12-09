// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/path.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。

/// 對應 C++ `DirMoveType`：行人朝某方向移動時（`moveToDir`）保存的移動資訊。
///
/// C++ 宣告時欄位未初始化，使用前呼叫 `clear()`；`dir_orig`、`dir_closest`、`dir_closer` 不在 `clear()` 內。
/// Rust 的 `Default` 全部取零值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirMoveType {
    pub dir_orig: i32,
    pub dir_last: i32,
    pub dir_closest: i32,
    pub dir_closer: i32,
    pub dir_modifier: i32,
    pub modifier_value: i32,
    /// 只用於方向移動：決定是否改變方向繼續走。
    pub bounce: bool,
    /// 只走「安全」的 tile。
    pub safe_walk: bool,
    /// 使用 closest 且第一次移動成功時。
    pub on_new_tile: bool,
}

impl DirMoveType {
    pub fn clear(&mut self) {
        self.dir_last = -1;
        self.dir_modifier = 0;
        self.modifier_value = 0;
        self.bounce = false;
        self.on_new_tile = false;
        self.safe_walk = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_keeps_orig_and_closest() {
        let mut d = DirMoveType { dir_orig: 5, dir_closest: 7, dir_closer: 9, dir_last: 3, ..Default::default() };
        d.clear();
        assert_eq!((d.dir_orig, d.dir_closest, d.dir_closer, d.dir_last), (5, 7, 9, -1));
        assert!(d.safe_walk && !d.bounce && !d.on_new_tile);
    }
}
