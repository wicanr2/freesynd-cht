// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/loadsavemenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/loadsavemenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 載入與儲存：10 個存檔欄位，點選欄位後按「載入」或「儲存」。成功後回主選單。

use fs_engine::common::{Point2D, SCREEN_WIDTH};
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::menus::menu::{CursorType, MENU_ID_NO_MENU};
use fs_engine::menus::{ActionDesc, Menu, MenuBase, MenuCtx, WidgetId};

use crate::app::GameState;
use crate::core::game_controller::SAVE_NAME_LEN;
use crate::menus::game_menu_id::{MENU_ID_LD_SAVE, MENU_ID_MAIN};

/// 欄位左上角。
pub const X_ORIGIN: i32 = 165;
pub const Y_ORIGIN: i32 = 100;
/// 存檔名稱最大長度。
pub const NAME_MAX_SIZE: usize = SAVE_NAME_LEN;
/// 欄位數。
pub const NB_SLOTS: usize = 10;

/// 對應 C++ `LoadSaveMenu`。
pub struct LoadSaveMenu {
    base: MenuBase,
    load_but_id: WidgetId,
    save_but_id: WidgetId,
    text_fields: [WidgetId; NB_SLOTS],
    /// 選取的欄位，-1 表示沒有。
    edit_name_id: i32,
}

impl LoadSaveMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> LoadSaveMenu {
        let mut base = MenuBase::new(MENU_ID_LD_SAVE, MENU_ID_MAIN, true);
        base.is_cachable = false;
        base.cursor_on_show = CursorType::MenuCursor;

        // 空欄位的標籤（C++ 的 TextField::setEmptyLabel 是靜態成員）
        ctx.res.text_field_empty_label = ctx.app.get_message("MENU_LB_EMPTY");
        let env = ctx.env();

        // 標題
        base.add_static_width(&env, 0, 40, SCREEN_WIDTH, "#LS_TITLE", FontSize::Size4, false);
        let load_but_id = base.add_option(&env, 46, 346, 99, 25, "#LS_LOAD_BUT", FontSize::Size2, MENU_ID_NO_MENU);
        let save_but_id = base.add_option(&env, 147, 346, 99, 25, "#LS_SAVE_BUT", FontSize::Size2, MENU_ID_NO_MENU);
        base.add_option(&env, 501, 346, 126, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        let mut text_fields = [0; NB_SLOTS];
        let mut y = Y_ORIGIN;
        for tf in text_fields.iter_mut() {
            *tf = base.add_text_field(&env, X_ORIGIN, y, 370, 22, FontSize::Size2, NAME_MAX_SIZE, true, true);
            y += 24;
        }

        LoadSaveMenu { base, load_but_id, save_but_id, text_fields, edit_name_id: -1 }
    }

    fn field_text(&self, slot: usize) -> String {
        self.base.text_field(self.text_fields[slot]).map(|f| f.text().to_string()).unwrap_or_default()
    }

    /// 選取的欄位。
    pub fn edit_name_id(&self) -> i32 {
        self.edit_name_id
    }
}

impl Menu<GameState> for LoadSaveMenu {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        // 存檔名稱，預設 10 個空字串（C++ 讀不到存檔資料夾時保持空白）
        let files = ctx.app.paths.get_game_saved_names().unwrap_or_else(|_| vec![String::new(); NB_SLOTS]);
        let env = ctx.env();
        for (i, &tf) in self.text_fields.iter().enumerate() {
            let name = files.get(i).map(String::as_str).unwrap_or("");
            if let Some(f) = self.base.text_field_mut(tf) {
                f.set_text(&env, name);
            }
        }
        true
    }

    fn handle_leave(&mut self, _ctx: &mut MenuCtx<'_, GameState>) {
        if self.edit_name_id != -1
            && let Some(f) = self.base.text_field_mut(self.text_fields[self.edit_name_id as usize])
        {
            f.set_highlighted(false);
        }
        self.edit_name_id = -1;
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        if action.id == self.load_but_id {
            if self.edit_name_id != -1 && ctx.game.ctrl.load_game_from_file(ctx.app, &ctx.res.logos, self.edit_name_id)
            {
                self.edit_name_id = -1;
                ctx.goto_menu(MENU_ID_MAIN);
            }
        } else if action.id == self.save_but_id && self.edit_name_id != -1 {
            let name = self.field_text(self.edit_name_id as usize);
            if !name.is_empty() && ctx.game.ctrl.save_game_to_file(&ctx.app.paths, self.edit_name_id, &name) {
                self.edit_name_id = -1;
                ctx.goto_menu(MENU_ID_MAIN);
            }
        }
    }

    fn handle_mouse_down(&mut self, _ctx: &mut MenuCtx<'_, GameState>, point: Point2D, _button: u8) -> bool {
        for (i, &tf) in self.text_fields.iter().enumerate() {
            if self.base.text_field(tf).is_some_and(|f| f.is_mouse_over(point)) {
                self.edit_name_id = i as i32;
                break;
            }
        }
        false
    }
}

impl LoadSaveMenu {
    /// 觸控快照：載入、儲存是代點鈕（設計文件 5.2 節）。十個存檔格是文字欄位，由共通流程產生；
    /// 命名只為了儲存，輸入對話框以儲存鈕的文字為標題。
    pub(crate) fn touch_extras(&self, snap: &mut fs_touch::TouchSnapshot) {
        for id in [self.load_but_id, self.save_but_id] {
            crate::touch::flag_zone(snap, id, fs_touch::ZoneFlags::PROMOTE);
        }
        if let Some(tc) = &mut snap.text_capture {
            tc.title = crate::touch::option_label(&self.base, self.save_but_id).unwrap_or_default();
        }
    }
}
