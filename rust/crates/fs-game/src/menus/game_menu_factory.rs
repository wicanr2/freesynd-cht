// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/gamemenufactory.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/gamemenufactory.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 依選單 id 建立遊戲的選單，並提供各選單顯示前與離開後的動畫檔名。
//!
//! 照搬的 C++ 行為：`createFliMenu` 的第一個條件只認任務成功與任務失敗，裡面「遊戲失敗」
//! （`mlosegam.dat`）的分支走不到；`createCustomMenu` 也不建立 `kMenuIdFliGameLost`。

use fs_engine::menus::audio::{MUSIC_SONG_INTRO, MUSIC_SONG_NO_SONG, NO_SOUND};
use fs_engine::menus::{FliMenu, FrameEvent, Menu, MenuCtx, MenuFactory, SampleType};

use crate::app::GameState;
use crate::menus::brief_menu::BriefMenu;
use crate::menus::conf_menu::ConfMenu;
use crate::menus::debrief_menu::DebriefMenu;
use crate::menus::game_menu_id::*;
use crate::menus::gameplay_menu::GameplayMenu;
use crate::menus::load_save_menu::LoadSaveMenu;
use crate::menus::loading_menu::LoadingMenu;
use crate::menus::main_menu::MainMenu;
use crate::menus::map_menu::MapMenu;
use crate::menus::research_menu::ResearchMenu;
use crate::menus::select_menu::SelectMenu;

/// 片頭動畫的事件（音效、聲道、字幕）。字幕的鍵在語言檔中。
#[rustfmt::skip]
pub const INTRO: &[FrameEvent] = &[
    FrameEvent { frame: 1, sound: 17, snd_chan: 0x0, subtitle: Some("") },  // Play track
    FrameEvent { frame: 15, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_0") },
    FrameEvent { frame: 29, sound: 0, snd_chan: 0x0, subtitle: None },  // Sound car
    FrameEvent { frame: 39, sound: NO_SOUND, snd_chan: 0x1, subtitle: Some("") },  // clear subtitle
    FrameEvent { frame: 44, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_1") },
    FrameEvent { frame: 50, sound: 1, snd_chan: 0x1, subtitle: None },  // Sound train
    FrameEvent { frame: 62, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear subtitle
    FrameEvent { frame: 67, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_2") },
    FrameEvent { frame: 85, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 90, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_3") },
    FrameEvent { frame: 117, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 121, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_4") },
    FrameEvent { frame: 135, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 138, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_5") },
    FrameEvent { frame: 153, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_6") },
    FrameEvent { frame: 165, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_7") },
    FrameEvent { frame: 167, sound: 10, snd_chan: 0x1, subtitle: None },  // Sound car start
    FrameEvent { frame: 174, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // Clear
    FrameEvent { frame: 176, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_8") },
    FrameEvent { frame: 181, sound: 9, snd_chan: 0x0, subtitle: None },  // Sound car run
    FrameEvent { frame: 200, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 215, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 222, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 2
    FrameEvent { frame: 229, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 3
    FrameEvent { frame: 234, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_9") },
    FrameEvent { frame: 236, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 4
    FrameEvent { frame: 243, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 5
    FrameEvent { frame: 250, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 6
    FrameEvent { frame: 257, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 7
    FrameEvent { frame: 264, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 8
    FrameEvent { frame: 269, sound: 11, snd_chan: 0x0, subtitle: None },  // car accelerate
    FrameEvent { frame: 271, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 291, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_10") },
    FrameEvent { frame: 314, sound: 12, snd_chan: 0x0, subtitle: None },  // 1st Door open
    FrameEvent { frame: 327, sound: 12, snd_chan: 0x0, subtitle: None },  // 2nd Door closed
    FrameEvent { frame: 333, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // Clear
    FrameEvent { frame: 345, sound: 12, snd_chan: 0x1, subtitle: None },  // 2nd Door open
    FrameEvent { frame: 359, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_11") },
    FrameEvent { frame: 406, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 421, sound: 4, snd_chan: 0x1, subtitle: None },  // Lab door open
    FrameEvent { frame: 442, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_12") },
    FrameEvent { frame: 444, sound: 16, snd_chan: 0x0, subtitle: None },  // glow
    FrameEvent { frame: 455, sound: 14, snd_chan: 0x1, subtitle: None },  // levitate
    FrameEvent { frame: 466, sound: 15, snd_chan: 0x1, subtitle: None },  // end levitate
    FrameEvent { frame: 467, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 473, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_13") },
    FrameEvent { frame: 482, sound: 6, snd_chan: 0x0, subtitle: None },  // round
    FrameEvent { frame: 502, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },  // clear
    FrameEvent { frame: 520, sound: 7, snd_chan: 0x0, subtitle: None },  // leg
    FrameEvent { frame: 530, sound: 8, snd_chan: 0x0, subtitle: None },  // leg
    FrameEvent { frame: 540, sound: 7, snd_chan: 0x0, subtitle: None },  // leg
    FrameEvent { frame: 548, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_14") },
    FrameEvent { frame: 550, sound: 6, snd_chan: 0x0, subtitle: None },  // round back
    FrameEvent { frame: 562, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },
    FrameEvent { frame: 569, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_15") },
    FrameEvent { frame: 576, sound: 3, snd_chan: 0x0, subtitle: None },  // weld
    FrameEvent { frame: 586, sound: 3, snd_chan: 0x0, subtitle: None },  // weld
    FrameEvent { frame: 598, sound: 3, snd_chan: 0x0, subtitle: None },  // weld
    FrameEvent { frame: 610, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },
    FrameEvent { frame: 612, sound: 3, snd_chan: 0x0, subtitle: None },  // weld
    FrameEvent { frame: 617, sound: 13, snd_chan: 0x0, subtitle: None },  // chip
    FrameEvent { frame: 634, sound: 17, snd_chan: 0x0, subtitle: None },  // Menu
    FrameEvent { frame: 639, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_16") },
    FrameEvent { frame: 645, sound: 24, snd_chan: 0x1, subtitle: None },  // Menu screen 1
    FrameEvent { frame: 659, sound: 23, snd_chan: 0x1, subtitle: None },  // Menu screen 3
    FrameEvent { frame: 670, sound: 21, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 673, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },
    FrameEvent { frame: 679, sound: 25, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 691, sound: 26, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 700, sound: 27, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 702, sound: 29, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 710, sound: 27, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 714, sound: 29, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 720, sound: 27, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 724, sound: 29, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 730, sound: 13, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 750, sound: 29, snd_chan: 0x1, subtitle: None },  // Screen
    FrameEvent { frame: 760, sound: 30, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 764, sound: 30, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 768, sound: 30, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 772, sound: 30, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 776, sound: 30, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 780, sound: 30, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 784, sound: 18, snd_chan: 0x0, subtitle: None },  // car
    FrameEvent { frame: 796, sound: 19, snd_chan: 0x1, subtitle: None },  // train
    FrameEvent { frame: 848, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_17") },
    FrameEvent { frame: 868, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 1
    FrameEvent { frame: 874, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 2
    FrameEvent { frame: 880, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 3
    FrameEvent { frame: 886, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 4
    FrameEvent { frame: 892, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },
    FrameEvent { frame: 893, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 5
    FrameEvent { frame: 899, sound: 2, snd_chan: 0x0, subtitle: None },  // Bip 6
    FrameEvent { frame: 904, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("INTRO_18") },
    FrameEvent { frame: 910, sound: 24, snd_chan: 0x0, subtitle: None },  // Gun out
    FrameEvent { frame: 911, sound: NO_SOUND, snd_chan: 0x0, subtitle: Some("") },
    FrameEvent { frame: 928, sound: 31, snd_chan: 0x0, subtitle: None },  // Gun shot
    FrameEvent { frame: 932, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter S
    FrameEvent { frame: 935, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter Y
    FrameEvent { frame: 938, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter N
    FrameEvent { frame: 941, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter D
    FrameEvent { frame: 944, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter I
    FrameEvent { frame: 947, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter C
    FrameEvent { frame: 950, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter A
    FrameEvent { frame: 953, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter T
    FrameEvent { frame: 956, sound: 32, snd_chan: 0x0, subtitle: None },  // Letter E
    FrameEvent { frame: 966, sound: 33, snd_chan: 0x0, subtitle: None },
    FrameEvent { frame: -1, sound: NO_SOUND, snd_chan: 0x0, subtitle: None },
];

/// 任務成功動畫的事件。
pub const MISSION_WIN: &[FrameEvent] = &[FrameEvent::END];
/// 任務失敗動畫的事件。
pub const MISSION_FAILED: &[FrameEvent] = &[FrameEvent::END];
/// 遊戲失敗動畫的事件。
pub const GAME_LOST: &[FrameEvent] = &[FrameEvent::END];
/// 選單升起動畫的事件。
pub const MENU_UP: &[FrameEvent] = &[FrameEvent::END];
/// 沒有事件。
pub const TITLE: &[FrameEvent] = &[FrameEvent::END];

/// 對應 C++ `GameMenuFactory`。
#[derive(Debug, Default, Clone, Copy)]
pub struct GameMenuFactory;

impl GameMenuFactory {
    pub fn new() -> GameMenuFactory {
        GameMenuFactory
    }

    /// 建立播放片頭、標題與任務結果動畫的 FliMenu，對應 `createFliMenu`。
    pub fn create_fli_menu(menu_id: i32) -> FliMenu {
        let mut menu = FliMenu::new(menu_id, MENU_ID_MAIN);
        if menu_id == MENU_ID_FLI_SUCCESS || menu_id == MENU_ID_FLI_FAILED_MISSION {
            if menu_id == MENU_ID_FLI_SUCCESS {
                menu.add_fli_desc_game("mgamewin.dat", 66, false, true, false, MISSION_WIN);
            } else if menu_id == MENU_ID_FLI_FAILED_MISSION {
                menu.add_fli_desc_game("mendlose.dat", 66, false, true, false, MISSION_FAILED);
            } else if menu_id == MENU_ID_FLI_GAME_LOST {
                // 所有幹員陣亡（C++ 註解：TODO: use it）；這個分支走不到
                menu.add_fli_desc_game("mlosegam.dat", 66, false, true, false, GAME_LOST);
            }
            // 顯示下一個選單前的共用動畫
            menu.add_fli_desc_game("mscrenup.dat", 50, false, false, false, MENU_UP);
            menu.set_next_menu(MENU_ID_DEBRIEF);
        } else if menu_id == MENU_ID_FLI_MISSION_ABORTED {
            menu.add_fli_desc_game("mscrenup.dat", 50, false, false, false, MENU_UP);
            menu.set_next_menu(MENU_ID_DEBRIEF);
        } else if menu_id == MENU_ID_FLI_TITLE || menu_id == MENU_ID_FLI_INTRO {
            if menu_id == MENU_ID_FLI_INTRO {
                // 片頭動畫
                menu.add_fli_desc("intro.dat", 95, false, true, true, INTRO, SampleType::Intro, MUSIC_SONG_INTRO);
            }
            // 標題畫面
            menu.add_fli_desc("mtitle.dat", 66, true, true, false, TITLE, SampleType::Intro, MUSIC_SONG_NO_SONG);
            // 顯示下一個選單前的共用動畫
            menu.add_fli_desc_game("mscrenup.dat", 20, false, false, false, MENU_UP);
            menu.set_next_menu(MENU_ID_MAIN);
        }
        menu
    }
}

impl MenuFactory<GameState> for GameMenuFactory {
    fn create_custom_menu(
        &mut self,
        ctx: &mut MenuCtx<'_, GameState>,
        menu_id: i32,
    ) -> Option<Box<dyn Menu<GameState>>> {
        let menu: Box<dyn Menu<GameState>> = match menu_id {
            MENU_ID_MAIN => Box::new(MainMenu::new(ctx)),
            MENU_ID_BRIEF => Box::new(BriefMenu::new(ctx)),
            MENU_ID_DEBRIEF => Box::new(DebriefMenu::new(ctx)),
            MENU_ID_GAMEPLAY => Box::new(GameplayMenu::new(ctx)),
            MENU_ID_CONF => Box::new(ConfMenu::new(ctx)),
            MENU_ID_LOADING => Box::new(LoadingMenu::new(ctx)),
            MENU_ID_RESEARCH => Box::new(ResearchMenu::new(ctx)),
            MENU_ID_SELECT => Box::new(SelectMenu::new(ctx)),
            MENU_ID_LD_SAVE => Box::new(LoadSaveMenu::new(ctx)),
            MENU_ID_MAP => Box::new(MapMenu::new(ctx)),
            MENU_ID_FLI_SUCCESS
            | MENU_ID_FLI_FAILED_MISSION
            | MENU_ID_FLI_TITLE
            | MENU_ID_FLI_INTRO
            | MENU_ID_FLI_MISSION_ABORTED => Box::new(Self::create_fli_menu(menu_id)),
            _ => {
                log::error!(target: "GameMenuFactory", "Cannot create Menu : unknown id ({menu_id})");
                return None;
            }
        };
        Some(menu)
    }

    fn get_show_animation(&self, menu_id: i32) -> &str {
        match menu_id {
            MENU_ID_MAIN => "moption.dat",
            MENU_ID_BRIEF => "mbrief.dat",
            MENU_ID_CONF => "mconfup.dat",
            MENU_ID_DEBRIEF => "mdebrief.dat",
            MENU_ID_RESEARCH => "mresrch.dat",
            MENU_ID_SELECT => "mselect.dat",
            MENU_ID_LD_SAVE => "mlosa.dat",
            MENU_ID_MAP => "mmap.dat",
            _ => "",
        }
    }

    fn get_leave_animation(&self, menu_id: i32) -> &str {
        match menu_id {
            MENU_ID_MAIN => "moptout.dat",
            MENU_ID_BRIEF => "mbrieout.dat",
            MENU_ID_CONF => "mconfout.dat",
            MENU_ID_DEBRIEF => "mdeout.dat",
            MENU_ID_RESEARCH => "mresout.dat",
            MENU_ID_SELECT => "mselout.dat",
            MENU_ID_LD_SAVE => "mlosaout.dat",
            MENU_ID_MAP => "mmapout.dat",
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intro_table_matches_cpp_shape() {
        // C++ intro[] 有 108 項（含字幕與結尾）
        assert_eq!(INTRO.len(), 108);
        assert_eq!(INTRO.last().unwrap().frame, -1);
        assert_eq!(INTRO[0].frame, 1);
        assert_eq!(INTRO[0].sound, 17);
        assert_eq!(INTRO[0].subtitle, Some(""));
        // 影格遞增（字幕與音效可同一格）
        assert!(INTRO[..INTRO.len() - 1].windows(2).all(|w| w[0].frame <= w[1].frame));
    }

    #[test]
    fn fli_menus_follow_cpp() {
        let intro = GameMenuFactory::create_fli_menu(MENU_ID_FLI_INTRO);
        let names: Vec<_> = intro.fli_list().iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["intro.dat", "mtitle.dat", "mscrenup.dat"]);
        let title = GameMenuFactory::create_fli_menu(MENU_ID_FLI_TITLE);
        assert_eq!(title.fli_list().len(), 2);
        let win = GameMenuFactory::create_fli_menu(MENU_ID_FLI_SUCCESS);
        assert_eq!(win.fli_list().len(), 2);
        let aborted = GameMenuFactory::create_fli_menu(MENU_ID_FLI_MISSION_ABORTED);
        assert_eq!(aborted.fli_list().len(), 1);
        // 遊戲失敗走不到任何分支（照 C++）
        let lost = GameMenuFactory::create_fli_menu(MENU_ID_FLI_GAME_LOST);
        assert!(lost.fli_list().is_empty());
    }
}
