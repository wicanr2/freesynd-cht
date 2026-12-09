// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/dirtylist.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/dirtylist.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 髒矩形清單。C++ 版是雙向鏈結串列；Rust 版用 `Vec`，行為相同：
//! 新增時由頭掃到尾，被新矩形嚴格包住的舊矩形移除，已有矩形包住新矩形（含邊界相等）就不新增，
//! 最後新矩形接在串列尾端。C++ 版在移除串列尾端的項目後會回頭重看前一項，那一項剛才已經檢查過，結果不變。
//!
//! 這個類別在 FreeSynd 目前沒有任何呼叫端。

/// 髒矩形，對應 C++ `DirtyRect`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirtyRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// 髒矩形清單，對應 C++ `DirtyList`。
#[derive(Debug, Clone)]
pub struct DirtyList {
    screen_width: i32,
    screen_height: i32,
    rects: Vec<DirtyRect>,
}

impl DirtyList {
    pub fn new(screen_width: i32, screen_height: i32) -> DirtyList {
        DirtyList { screen_width, screen_height, rects: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn get_size(&self) -> i32 {
        self.rects.len() as i32
    }

    /// 新增矩形。起點在畫面外時忽略。
    pub fn add_rect(&mut self, x: i32, y: i32, width: i32, height: i32) {
        if x >= self.screen_width || y >= self.screen_height {
            return;
        }

        let mut i = 0;
        while i < self.rects.len() {
            let cur = self.rects[i];
            if cur.x <= x && cur.y <= y && (cur.x + cur.width) >= (x + width) && (cur.y + cur.height) >= (y + height) {
                // 現有矩形包住新矩形，不新增。
                return;
            } else if cur.x > x && cur.y > y && (cur.x + cur.width) < (x + width) && (cur.y + cur.height) < (y + height)
            {
                // 現有矩形被新矩形包住，從清單移除。
                self.rects.remove(i);
            } else {
                i += 1;
            }
        }

        self.rects.push(DirtyRect { x, y, width, height });
    }

    /// 取得第 `pos` 個矩形。
    pub fn get_rect_at(&self, pos: i32) -> Option<&DirtyRect> {
        if pos >= 0 { self.rects.get(pos as usize) } else { None }
    }

    /// 清空清單。
    pub fn flush(&mut self) {
        self.rects.clear();
    }

    /// 給定矩形是否與清單中任一矩形相交（邊界相接也算）。
    pub fn intersects_list(&self, x: i32, y: i32, width: i32, height: i32) -> bool {
        self.rects
            .iter()
            .any(|r| !((x > r.x + r.width) || (x + width < r.x) || (y > r.y + r.height) || (y + height < r.y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(l: &DirtyList) -> Vec<(i32, i32, i32, i32)> {
        (0..l.get_size()).map(|i| l.get_rect_at(i).map(|r| (r.x, r.y, r.width, r.height)).unwrap()).collect()
    }

    #[test]
    fn add_and_flush() {
        let mut l = DirtyList::new(640, 400);
        assert!(l.is_empty());
        l.add_rect(10, 10, 20, 20);
        l.add_rect(100, 100, 5, 5);
        assert_eq!(l.get_size(), 2);
        assert_eq!(all(&l), [(10, 10, 20, 20), (100, 100, 5, 5)]);
        l.flush();
        assert!(l.is_empty());
        assert!(l.get_rect_at(0).is_none());
    }

    #[test]
    fn off_screen_start_is_ignored() {
        let mut l = DirtyList::new(640, 400);
        l.add_rect(640, 0, 5, 5);
        l.add_rect(0, 400, 5, 5);
        assert!(l.is_empty());
        l.add_rect(-10, -10, 5, 5); // 負座標沒有被擋
        assert_eq!(l.get_size(), 1);
    }

    #[test]
    fn enclosing_rect_blocks_new_one() {
        let mut l = DirtyList::new(640, 400);
        l.add_rect(0, 0, 100, 100);
        l.add_rect(10, 10, 20, 20);
        l.add_rect(0, 0, 100, 100); // 邊界相等也算包住
        assert_eq!(all(&l), [(0, 0, 100, 100)]);
    }

    #[test]
    fn strictly_enclosed_rects_are_removed() {
        let mut l = DirtyList::new(640, 400);
        l.add_rect(10, 10, 10, 10);
        l.add_rect(50, 50, 10, 10);
        l.add_rect(80, 80, 10, 10);
        l.add_rect(0, 0, 70, 70); // 包住前兩個（嚴格），不包住第三個
        assert_eq!(all(&l), [(80, 80, 10, 10), (0, 0, 70, 70)]);
        // 剛好貼邊的不算嚴格包住：保留。
        let mut l = DirtyList::new(640, 400);
        l.add_rect(0, 10, 10, 10);
        l.add_rect(0, 0, 70, 70);
        assert_eq!(all(&l), [(0, 10, 10, 10), (0, 0, 70, 70)]);
    }

    #[test]
    fn removing_head_middle_and_tail() {
        // 頭、中、尾都被包住：全部移除，只剩新的。
        let mut l = DirtyList::new(640, 400);
        l.add_rect(10, 10, 5, 5);
        l.add_rect(20, 20, 5, 5);
        l.add_rect(30, 30, 5, 5);
        l.add_rect(0, 0, 100, 100);
        assert_eq!(all(&l), [(0, 0, 100, 100)]);
        // 只有尾端被包住。
        let mut l = DirtyList::new(640, 400);
        l.add_rect(300, 300, 5, 5);
        l.add_rect(10, 10, 5, 5);
        l.add_rect(5, 5, 20, 20);
        assert_eq!(all(&l), [(300, 300, 5, 5), (5, 5, 20, 20)]);
    }

    #[test]
    fn earlier_removal_survives_a_later_enclosing_rect() {
        // 先移除了被新矩形包住的項目，之後才遇到包住新矩形的項目：回傳，新矩形不加，但前面的移除已生效。
        let mut l = DirtyList::new(640, 400);
        l.add_rect(12, 12, 4, 4);
        l.add_rect(0, 0, 40, 40);
        // 此時清單為 [(12,12,4,4)→被 (0,0,40,40) 嚴格包住而移除, (0,0,40,40)]
        assert_eq!(all(&l), [(0, 0, 40, 40)]);
        let mut l = DirtyList::new(640, 400);
        l.add_rect(14, 14, 2, 2);
        l.add_rect(100, 100, 50, 50);
        l.add_rect(10, 10, 10, 10); // 包住第一個，被第二個不包住
        l.add_rect(105, 105, 5, 5); // 被第二個包住：不新增
        assert_eq!(all(&l), [(100, 100, 50, 50), (10, 10, 10, 10)]);
    }

    #[test]
    fn intersection() {
        let mut l = DirtyList::new(640, 400);
        assert!(!l.intersects_list(0, 0, 10, 10));
        l.add_rect(100, 100, 50, 50);
        assert!(l.intersects_list(120, 120, 5, 5));
        assert!(l.intersects_list(90, 90, 10, 10)); // 剛好接在角上，相交
        assert!(l.intersects_list(150, 150, 5, 5)); // 右下邊界相接
        assert!(!l.intersects_list(151, 100, 5, 5));
        assert!(!l.intersects_list(0, 0, 99, 99));
        assert!(l.intersects_list(0, 0, 100, 100));
    }
}
