// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/confmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/confmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 公司設定：選 logo 與顏色、改公司名稱與玩家名稱、切換 AI 模式。改動要按「接受」才寫回玩家資料。
//!
//! 照搬的 C++ 行為：AI 模式按鈕在子面板開啟時不會隱藏（`hideMainPanel` 沒有處理它），仍可點擊。

use fs_engine::common::Point2D;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::gfx::logo_manager::MAX_COLOUR;
use fs_engine::gfx::sprite::Sprite;
use fs_engine::io::keys::{Key, KeyCode};
use fs_engine::menus::menu::{CursorType, MENU_ID_NO_MENU};
use fs_engine::menus::{ActionDesc, Menu, MenuBase, MenuCtx, WidgetId};

use crate::app::GameState;
use crate::core::game_session::NAME_MAX_SIZE;
use crate::menus::game_menu_id::{MENU_ID_CONF, MENU_ID_MAIN};

/// 目前顯示的面板。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfPanel {
    Main,
    Logo,
    PlayerName,
    PlayerCompanyName,
}

/// 對應 C++ `ConfMenu`。
pub struct ConfMenu {
    base: MenuBase,
    panel_msg_id: WidgetId,
    logo_but_id: WidgetId,
    comp_name_but_id: WidgetId,
    user_name_but_id: WidgetId,
    ai_mode_but_id: WidgetId,
    accept_but_id: WidgetId,
    menu_but_id: WidgetId,
    ok_but_id: WidgetId,
    cancel_but_id: WidgetId,
    to_accept_cmp_name_txt_id: WidgetId,
    to_accept_usr_name_txt_id: WidgetId,
    col_static_id: WidgetId,
    left_col_but_id: WidgetId,
    right_col_but_id: WidgetId,
    left_logo_but_id: WidgetId,
    right_logo_but_id: WidgetId,
    logo_static_id: WidgetId,
    user_name_tf: WidgetId,
    comp_name_tf: WidgetId,
    curr_panel: ConfPanel,
    to_accept_logo: i32,
    to_accept_colour_id: i32,
    temp_logo: i32,
    temp_colour_id: i32,
}

fn ai_label(smart: bool) -> &'static str {
    if smart { "#CONF_AI_SMART" } else { "#CONF_AI_NORMAL" }
}

impl ConfMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> ConfMenu {
        let mut base = MenuBase::new(MENU_ID_CONF, MENU_ID_MAIN, true);
        base.is_cachable = false;
        base.cursor_on_show = CursorType::MenuCursor;
        let smart = ctx.app.is_smart_ai();
        let env = ctx.env();

        let panel_msg_id = base.add_static_width(&env, 280, 32, 330, "#CONF_MAIN_MSG", FontSize::Size2, true);
        let (bd, bl) = (Sprite::MSPR_BULLET_D, Sprite::MSPR_BULLET_L);
        let logo_but_id = base.add_option_ex(
            &env,
            325,
            65,
            240,
            20,
            "#CONF_COL_LOGO_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            true,
            false,
            bd,
            bl,
        );
        let comp_name_but_id = base.add_option_ex(
            &env,
            325,
            90,
            240,
            20,
            "#CONF_COM_NAME_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            true,
            false,
            bd,
            bl,
        );
        let user_name_but_id = base.add_option_ex(
            &env,
            325,
            115,
            240,
            20,
            "#CONF_YOUR_NAME_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            true,
            false,
            bd,
            bl,
        );
        // AI 模式（經典忠實 AI／加強版聰明 AI）
        let ai_mode_but_id = base.add_option_ex(
            &env,
            325,
            140,
            240,
            20,
            ai_label(smart),
            FontSize::Size2,
            MENU_ID_NO_MENU,
            true,
            false,
            bd,
            bl,
        );
        // 接受
        let accept_but_id = base.add_option(&env, 17, 347, 128, 25, "#MENU_ACC_BUT", FontSize::Size2, MENU_ID_MAIN);
        // 回主選單
        let menu_but_id = base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        // createPanels：顏色選擇
        let col_static_id = base.add_static(&env, 475, 60, "#CONF_COL_TITLE", FontSize::Size2, true);
        if let Some(s) = base.static_mut(col_static_id) {
            s.set_visible(false);
        }
        let left_col_but_id =
            base.add_image_option(&env, 405, 58, Sprite::MSPR_LEFT_ARROW_D, Sprite::MSPR_LEFT_ARROW_L, false);
        let right_col_but_id =
            base.add_image_option(&env, 435, 58, Sprite::MSPR_RIGHT_ARROW_D, Sprite::MSPR_RIGHT_ARROW_L, false);
        // logo 選擇
        let left_logo_but_id =
            base.add_image_option(&env, 405, 94, Sprite::MSPR_LEFT_ARROW_D, Sprite::MSPR_LEFT_ARROW_L, false);
        let right_logo_but_id =
            base.add_image_option(&env, 435, 94, Sprite::MSPR_RIGHT_ARROW_D, Sprite::MSPR_RIGHT_ARROW_L, false);
        let logo_static_id = base.add_static(&env, 475, 96, "#CONF_LOGO_TITLE", FontSize::Size2, true);
        if let Some(s) = base.static_mut(logo_static_id) {
            s.set_visible(false);
        }
        // 改名稱的文字欄位
        let user_name_tf = base.add_text_field(&env, 312, 79, 255, 21, FontSize::Size2, NAME_MAX_SIZE, false, false);
        let comp_name_tf = base.add_text_field(&env, 312, 79, 255, 21, FontSize::Size2, NAME_MAX_SIZE, false, false);

        // 子面板的確定與取消
        let ok_but_id = base.add_option_ex(
            &env,
            291,
            122,
            125,
            23,
            "#CONF_OK_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        let cancel_but_id = base.add_option_ex(
            &env,
            476,
            122,
            123,
            23,
            "#MENU_CANCEL_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );

        let to_accept_cmp_name_txt_id = base.add_static(&env, 32, 93, "", FontSize::Size1, false);
        let to_accept_usr_name_txt_id = base.add_static(&env, 32, 115, "", FontSize::Size1, false);

        ConfMenu {
            base,
            panel_msg_id,
            logo_but_id,
            comp_name_but_id,
            user_name_but_id,
            ai_mode_but_id,
            accept_but_id,
            menu_but_id,
            ok_but_id,
            cancel_but_id,
            to_accept_cmp_name_txt_id,
            to_accept_usr_name_txt_id,
            col_static_id,
            left_col_but_id,
            right_col_but_id,
            left_logo_but_id,
            right_logo_but_id,
            logo_static_id,
            user_name_tf,
            comp_name_tf,
            curr_panel: ConfPanel::Main,
            to_accept_logo: 0,
            to_accept_colour_id: 0,
            temp_logo: 0,
            temp_colour_id: 0,
        }
    }

    fn static_text(&self, id: WidgetId) -> String {
        self.base.get_static(id).map(|s| s.text().to_string()).unwrap_or_default()
    }

    fn set_static(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, text: &str, resolve: bool) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text_resolve(&env, text, resolve);
        }
    }

    fn set_option_visible(&mut self, id: WidgetId, visible: bool) {
        if let Some(o) = self.base.option_mut(id) {
            o.set_visible(visible);
        }
    }

    fn set_option_enabled(&mut self, id: WidgetId, enabled: bool) {
        if let Some(o) = self.base.option_mut(id) {
            o.set_widget_enabled(enabled);
        }
    }

    fn set_static_visible(&mut self, id: WidgetId, visible: bool) {
        if let Some(s) = self.base.static_mut(id) {
            s.set_visible(visible);
        }
    }

    /// 確定子面板的內容（確定鈕與 Return 共用）。
    fn accept_panel(&mut self, ctx: &MenuCtx<'_, GameState>) {
        match self.curr_panel {
            ConfPanel::Logo => {
                self.to_accept_colour_id = self.temp_colour_id;
                self.to_accept_logo = self.temp_logo;
            }
            ConfPanel::PlayerName => {
                let t = self.base.text_field(self.user_name_tf).map(|f| f.text().to_string()).unwrap_or_default();
                self.set_static(ctx, self.to_accept_usr_name_txt_id, &t, false);
            }
            _ => {
                let t = self.base.text_field(self.comp_name_tf).map(|f| f.text().to_string()).unwrap_or_default();
                self.set_static(ctx, self.to_accept_cmp_name_txt_id, &t, false);
            }
        }
    }

    fn show_main_panel(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        self.set_option_visible(self.logo_but_id, true);
        self.set_option_visible(self.user_name_but_id, true);
        self.set_option_visible(self.comp_name_but_id, true);
        self.set_static(ctx, self.panel_msg_id, "#CONF_MAIN_MSG", true);
        self.set_option_visible(self.ok_but_id, false);
        self.set_option_visible(self.cancel_but_id, false);
        self.set_option_enabled(self.accept_but_id, true);
        self.set_option_enabled(self.menu_but_id, true);

        match self.curr_panel {
            ConfPanel::Logo => {
                self.set_option_visible(self.left_col_but_id, false);
                self.set_option_visible(self.right_col_but_id, false);
                self.set_option_visible(self.left_logo_but_id, false);
                self.set_option_visible(self.right_logo_but_id, false);
                self.set_static_visible(self.col_static_id, false);
                self.set_static_visible(self.logo_static_id, false);
            }
            ConfPanel::PlayerName | ConfPanel::PlayerCompanyName => {
                let tf = if self.curr_panel == ConfPanel::PlayerName { self.user_name_tf } else { self.comp_name_tf };
                let env = ctx.env();
                if let Some(f) = self.base.text_field_mut(tf) {
                    f.set_visible(false);
                    f.set_text(&env, "");
                }
                self.base.capture_input_by(ctx.sys, None);
            }
            ConfPanel::Main => {}
        }
        self.curr_panel = ConfPanel::Main;
    }

    fn hide_main_panel(&mut self) {
        self.set_option_visible(self.logo_but_id, false);
        self.set_option_visible(self.user_name_but_id, false);
        self.set_option_visible(self.comp_name_but_id, false);
        self.set_option_enabled(self.accept_but_id, false);
        self.set_option_enabled(self.menu_but_id, false);
    }

    fn show_logo_panel(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        self.curr_panel = ConfPanel::Logo;
        self.set_static(ctx, self.panel_msg_id, "#CONF_COL_LOGO_MSG", true);
        self.set_option_visible(self.left_col_but_id, true);
        self.set_option_visible(self.right_col_but_id, true);
        self.set_option_visible(self.left_logo_but_id, true);
        self.set_option_visible(self.right_logo_but_id, true);
        self.set_option_visible(self.ok_but_id, true);
        self.set_option_visible(self.cancel_but_id, true);
        self.set_static_visible(self.col_static_id, true);
        self.set_static_visible(self.logo_static_id, true);
        self.temp_colour_id = self.to_accept_colour_id;
        self.temp_logo = self.to_accept_logo;
        self.hide_main_panel();
    }

    fn show_name_panel(&mut self, ctx: &mut MenuCtx<'_, GameState>, panel: ConfPanel) {
        self.curr_panel = panel;
        let (msg, tf, txt) = if panel == ConfPanel::PlayerName {
            ("#CONF_YOUR_NAME_MSG", self.user_name_tf, self.to_accept_usr_name_txt_id)
        } else {
            ("#CONF_COM_NAME_MSG", self.comp_name_tf, self.to_accept_cmp_name_txt_id)
        };
        self.set_static(ctx, self.panel_msg_id, msg, true);
        let current = self.static_text(txt);
        {
            let env = ctx.env();
            if let Some(f) = self.base.text_field_mut(tf) {
                f.set_text(&env, &current);
                f.set_visible(true);
            }
        }
        self.base.capture_input_by(ctx.sys, Some(tf));
        self.set_option_visible(self.ok_but_id, true);
        self.set_option_visible(self.cancel_but_id, true);
        self.hide_main_panel();
    }
}

impl ConfMenu {
    /// 觸控快照：命名面板的輸入對話框以面板標題（「變更公司名稱」「輸入玩家名稱」）為標題。
    pub(crate) fn touch_extras(&self, snap: &mut fs_touch::TouchSnapshot) {
        if let Some(tc) = &mut snap.text_capture {
            tc.title = self.static_text(self.panel_msg_id);
        }
    }
}

impl Menu<GameState> for ConfMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        // 目前的 logo
        ctx.res.logos.draw(ctx.canvas, Point2D::new(28, 22), self.to_accept_logo, self.to_accept_colour_id, true);
        let dg = ctx.res.color_dark_green;
        match self.curr_panel {
            ConfPanel::Logo => {
                // 選擇中的 logo
                ctx.res.logos.draw(ctx.canvas, Point2D::new(336, 55), self.temp_logo, self.temp_colour_id, true);
            }
            ConfPanel::PlayerCompanyName | ConfPanel::PlayerName => {
                // 文字欄位的外框
                ctx.canvas.draw_rect(Point2D::new(300, 77), 272, 26, dg);
                ctx.canvas.draw_rect(Point2D::new(301, 78), 270, 24, dg);
            }
            ConfPanel::Main => {}
        }

        if self.curr_panel != ConfPanel::Main {
            // 確定與取消按鈕的外框
            ctx.canvas.draw_rect(Point2D::new(284, 122), 136, 26, dg);
            ctx.canvas.draw_rect(Point2D::new(285, 123), 134, 24, dg);
            ctx.canvas.draw_rect(Point2D::new(468, 122), 136, 26, dg);
            ctx.canvas.draw_rect(Point2D::new(469, 123), 134, 24, dg);
        }
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        let session = ctx.game.ctrl.session();
        self.to_accept_logo = session.logo();
        self.to_accept_colour_id = session.logo_colour();
        let user = session.user_name().to_string();
        let company = session.company_name().to_string();
        self.set_static(ctx, self.to_accept_usr_name_txt_id, &user, false);
        self.set_static(ctx, self.to_accept_cmp_name_txt_id, &company, false);
        true
    }

    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        self.show_main_panel(ctx);
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        let id = action.id;
        if id == self.logo_but_id {
            self.show_logo_panel(ctx);
        } else if id == self.user_name_but_id {
            self.show_name_panel(ctx, ConfPanel::PlayerName);
        } else if id == self.comp_name_but_id {
            self.show_name_panel(ctx, ConfPanel::PlayerCompanyName);
        } else if id == self.ai_mode_but_id {
            // 切換並寫回 AI 模式，更新按鈕文字
            let new_mode = !ctx.app.is_smart_ai();
            ctx.app.update_smart_ai(new_mode);
            let env = ctx.env();
            if let Some(o) = self.base.option_mut(self.ai_mode_but_id) {
                o.set_text(&env, ai_label(new_mode));
            }
        } else if id == self.left_col_but_id {
            self.temp_colour_id -= 1;
            if self.temp_colour_id < 0 {
                self.temp_colour_id = MAX_COLOUR - 1;
            }
        } else if id == self.right_col_but_id {
            self.temp_colour_id = (self.temp_colour_id + 1) % MAX_COLOUR;
        } else if id == self.left_logo_but_id {
            self.temp_logo -= 1;
            if self.temp_logo < 0 {
                self.temp_logo = ctx.res.logos.num_logos() - 1;
            }
        } else if id == self.right_logo_but_id {
            // C++ 在 numLogos() 為 0 時除以零；Rust 版維持原值
            let n = ctx.res.logos.num_logos();
            if n > 0 {
                self.temp_logo = (self.temp_logo + 1) % n;
            }
        } else if id == self.ok_but_id {
            self.accept_panel(ctx);
            self.show_main_panel(ctx);
        } else if id == self.cancel_but_id {
            self.show_main_panel(ctx);
        } else if id == self.accept_but_id {
            // 寫回玩家資料
            let company = self.static_text(self.to_accept_cmp_name_txt_id);
            let user = self.static_text(self.to_accept_usr_name_txt_id);
            ctx.game.ctrl.change_user_infos(&company, &user, self.to_accept_logo, self.to_accept_colour_id);
        }
    }

    fn handle_unmapped_key(&mut self, ctx: &mut MenuCtx<'_, GameState>, key: Key) -> bool {
        if self.curr_panel != ConfPanel::Main {
            if key.key_code == KeyCode::Escape {
                self.show_main_panel(ctx);
                return true;
            } else if key.key_code == KeyCode::Return {
                self.accept_panel(ctx);
                self.show_main_panel(ctx);
                return true;
            }
        }
        false
    }
}
