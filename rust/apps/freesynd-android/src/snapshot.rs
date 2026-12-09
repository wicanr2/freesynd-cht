// SPDX-License-Identifier: GPL-3.0-or-later
//! 觸控快照的最小來源：目前選單代號對應到 [`ScreenId`]，再交給 [`fs_platform::minimal_snapshot`]。
//!
//! 可點區、熱鍵與戰場目標由 game 層提供（worklist `feat-touch-snapshot`），完成前用這個版本：
//! 選單畫面的觸控直接落在畫布座標上，覆蓋層只有系統鈕、返回鈕與輸入鈕；戰場有完整的元件，但沒有目標吸附。

use fs_engine::base_app::{AppHooks, BaseApp};
use fs_engine::menus::menu::{MENU_ID_FLI_TRANSITION, MENU_ID_LOGOUT};
use fs_game::menus::game_menu_id as id;
use fs_platform::{SnapshotCtx, minimal_snapshot};
use fs_touch::{ScreenId, TouchSnapshot};

/// 選單代號對應畫面代號。
///
/// - 沒有選單、轉場（99）與六個 FLI 動畫選單：`Fli`。戰場模式下沒有選單時回 `Gameplay`，讓切換選單的那一幀
///   不會丟失戰場狀態。
/// - 登出（6）：`Logout`。
/// - 不認得的代號：`Fli`，覆蓋層只留系統鈕，觸控照常落在畫布上。
pub fn screen_for_menu(menu: Option<i32>, native: bool) -> ScreenId {
    match menu {
        Some(id::MENU_ID_MAIN) => ScreenId::Main,
        Some(id::MENU_ID_BRIEF) => ScreenId::Brief,
        Some(id::MENU_ID_CONF) => ScreenId::Conf,
        Some(id::MENU_ID_DEBRIEF) => ScreenId::Debrief,
        Some(id::MENU_ID_GAMEPLAY) => ScreenId::Gameplay,
        Some(id::MENU_ID_LOADING) => ScreenId::Loading,
        Some(id::MENU_ID_RESEARCH) => ScreenId::Research,
        Some(id::MENU_ID_SELECT) => ScreenId::Select,
        Some(id::MENU_ID_LD_SAVE) => ScreenId::LoadSave,
        Some(id::MENU_ID_MAP) => ScreenId::Map,
        Some(MENU_ID_LOGOUT) => ScreenId::Logout,
        Some(id::MENU_ID_FLI_SUCCESS..=id::MENU_ID_FLI_MISSION_ABORTED) | Some(MENU_ID_FLI_TRANSITION) => ScreenId::Fli,
        None if native => ScreenId::Gameplay,
        _ => ScreenId::Fli,
    }
}

/// Android 版的快照來源：每幀在 `on_frame` 之後由平台層呼叫一次。
pub fn menu_snapshot<G: AppHooks>(app: &BaseApp<G>, ctx: &SnapshotCtx) -> TouchSnapshot {
    minimal_snapshot(screen_for_menu(app.menus.current_menu_id(), ctx.native), ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_engine::menus::menu::MENU_ID_NO_MENU;

    #[test]
    fn every_game_menu_has_a_screen() {
        let expect = [
            (id::MENU_ID_MAIN, ScreenId::Main),
            (id::MENU_ID_BRIEF, ScreenId::Brief),
            (id::MENU_ID_CONF, ScreenId::Conf),
            (id::MENU_ID_DEBRIEF, ScreenId::Debrief),
            (id::MENU_ID_GAMEPLAY, ScreenId::Gameplay),
            (id::MENU_ID_LOADING, ScreenId::Loading),
            (id::MENU_ID_RESEARCH, ScreenId::Research),
            (id::MENU_ID_SELECT, ScreenId::Select),
            (id::MENU_ID_LD_SAVE, ScreenId::LoadSave),
            (id::MENU_ID_MAP, ScreenId::Map),
            (id::MENU_ID_FLI_SUCCESS, ScreenId::Fli),
            (id::MENU_ID_FLI_FAILED_MISSION, ScreenId::Fli),
            (id::MENU_ID_FLI_TITLE, ScreenId::Fli),
            (id::MENU_ID_FLI_INTRO, ScreenId::Fli),
            (id::MENU_ID_FLI_GAME_LOST, ScreenId::Fli),
            (id::MENU_ID_FLI_MISSION_ABORTED, ScreenId::Fli),
            (MENU_ID_LOGOUT, ScreenId::Logout),
            (MENU_ID_FLI_TRANSITION, ScreenId::Fli),
        ];
        for (m, s) in expect {
            assert_eq!(screen_for_menu(Some(m), false), s, "選單 {m}");
        }
        for m in id::ALL_MENU_IDS {
            assert!(expect.iter().any(|(e, _)| *e == m), "選單 {m} 沒有列在對照表");
        }
    }

    #[test]
    fn no_menu_follows_native_mode() {
        assert_eq!(screen_for_menu(None, true), ScreenId::Gameplay);
        assert_eq!(screen_for_menu(None, false), ScreenId::Fli);
        assert_eq!(screen_for_menu(Some(MENU_ID_NO_MENU), true), ScreenId::Fli);
        assert_eq!(screen_for_menu(Some(42), false), ScreenId::Fli);
    }

    #[test]
    fn minimal_snapshot_from_menu() {
        let ctx = SnapshotCtx { canvas: (640, 480), native: false, text_input: true };
        let s = minimal_snapshot(screen_for_menu(Some(id::MENU_ID_CONF), false), &ctx);
        assert_eq!(s.screen, ScreenId::Conf);
        assert_eq!(s.text_capture.map(|t| t.max_chars), Some(16));
        let ctx = SnapshotCtx { canvas: (888, 540), native: true, text_input: false };
        let s = minimal_snapshot(screen_for_menu(Some(id::MENU_ID_GAMEPLAY), true), &ctx);
        assert_eq!((s.screen, s.canvas), (ScreenId::Gameplay, (888, 540)));
        assert!(s.battle.is_some());
    }
}
