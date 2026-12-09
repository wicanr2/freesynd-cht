// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/events/default_events.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 切換選單與結束程式的要求。
//!
//! C++ 的 `MenuManager::gotoMenu` 只記下下一個選單並丟棄之後的輸入，`handleTick` 結束時才真正切換。
//! 選單在處理函式裡經 `menu_manager_->gotoMenu` 呼叫它。Rust 版把這兩個欄位放在 [`Navigation`]，
//! 處理函式經 `ctx.nav` 取得，`MenuManager` 在適當時機讀回。
//!
//! `default_events.h` 只有 `QuitEvent`：`LogoutMenu` 以 `EventManager::fire<QuitEvent>` 通知 `BaseApp` 結束。
//! 依 ADR 0004，它不進事件佇列，改成 [`Navigation::request_quit`]，`BaseApp` 在該次 `handle_tick` 返回後檢查。

/// 選單切換與結束要求。由 `MenuManager` 持有，處理函式經 `MenuCtx::nav` 取得。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Navigation {
    /// 下一個選單，-1 表示沒有。對應 C++ `nextMenuId_`。
    next_menu_id: i32,
    /// 切換完成前不處理輸入。對應 C++ `drop_events_`。
    drop_events: bool,
    /// `QuitEvent` 已發出。
    quit_requested: bool,
}

impl Default for Navigation {
    fn default() -> Self {
        Navigation { next_menu_id: -1, drop_events: false, quit_requested: false }
    }
}

impl Navigation {
    pub fn new() -> Navigation {
        Navigation::default()
    }

    /// 要求切換到 `menu_id`，對應 `MenuManager::gotoMenu`。之後的輸入事件在切換完成前都被丟棄。
    pub fn goto_menu(&mut self, menu_id: i32) {
        self.next_menu_id = menu_id;
        self.drop_events = true;
    }

    /// 下一個選單 id；沒有要求切換時為 -1。
    pub fn next_menu_id(&self) -> i32 {
        self.next_menu_id
    }

    /// 是否正在丟棄輸入事件。
    pub fn is_dropping_events(&self) -> bool {
        self.drop_events
    }

    pub(crate) fn set_next_menu_id(&mut self, menu_id: i32) {
        self.next_menu_id = menu_id;
    }

    pub(crate) fn reopen_events(&mut self) {
        self.drop_events = false;
    }

    /// 要求結束程式，取代 C++ `EventManager::fire<QuitEvent>`。
    pub fn request_quit(&mut self) {
        self.quit_requested = true;
    }

    /// 是否已要求結束。
    pub fn is_quit_requested(&self) -> bool {
        self.quit_requested
    }

    /// 取出結束要求（讀完即清除）。
    pub fn take_quit_request(&mut self) -> bool {
        std::mem::take(&mut self.quit_requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goto_drops_events_until_reopened() {
        let mut n = Navigation::new();
        assert_eq!(n.next_menu_id(), -1);
        assert!(!n.is_dropping_events());
        n.goto_menu(3);
        assert_eq!(n.next_menu_id(), 3);
        assert!(n.is_dropping_events());
        n.reopen_events();
        assert!(!n.is_dropping_events());
        n.request_quit();
        assert!(n.take_quit_request());
        assert!(!n.is_quit_requested());
    }
}
