// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/debriefmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/debriefmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務結算畫面：顯示前先做任務結束的處理（時間、冷凍艙、地區），再列出任務統計、完成的研究與撿到的新武器。
//!
//! 與 C++ 的差異：
//!
//! - C++ 在 `handle_mission_end` 期間暫時登記 `ResearchEndEvent` 的監聽；Rust 版在結算後取出
//!   [`GameController::events`](crate::core::game_controller::GameController::events) 中的 `ResearchEnded` 處理，
//!   其餘事件與 `checkNewWeaponFound` 之後的事件丟棄（C++ 此時沒有結算畫面的監聽）。
//! - 沒有任務時 `handle_before_show` 回傳 false（C++ 解參考空指標）。
//! - 統計各列的間距是 14 像素。C++ 的中文字以 `SIZE_2` 放大兩倍畫成 24 像素高，各列互相重疊到讀不出來（三個分支都是）。
//!   Rust 版標題以外的文字讓中文字形維持單倍 12 像素（[`MenuText::set_cjk_double_size`](fs_engine::menus::MenuText::set_cjk_double_size)），西文字形照常放大，
//!   英文畫面與 C++ 逐像素相同。副標題下分隔線的長度也照這個寬度算。
//!
//! C++ 原樣保留：
//!
//! - `checkNewWeaponFound` 在把武器移回冷凍艙之後才檢查小隊行人身上的武器，此時行人已經沒有武器，找不到新武器。
//! - HD 分支的 widget 經 `mapY` 重新定位，標題下的兩條分隔線（y = 116、117）與公司 logo 沒有。

use fs_engine::common::Point2D;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::menus::menu::CursorType;
use fs_engine::menus::{FormatArg, Menu, MenuBase, MenuCtx, WidgetId};
use fs_kernel::events::{KernelEvent, MissionStatus, ResearchId};
use fs_kernel::model::research::ResType;

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_DEBRIEF, MENU_ID_MAIN, MENU_ID_MAP};

/// 對應 C++ `DebriefMenu`。
pub struct DebriefMenu {
    base: MenuBase,
    /// 標題下分隔線的長度，對應 `separatorSize_`。
    separator_size: i32,
    txt_status_id: WidgetId,
    txt_used_id: WidgetId,
    txt_agent_captured_id: WidgetId,
    txt_time_id: WidgetId,
    txt_agent_killed_id: WidgetId,
    txt_crim_killed_id: WidgetId,
    txt_civil_killed_id: WidgetId,
    txt_police_killed_id: WidgetId,
    txt_gard_killed_id: WidgetId,
    txt_convinced_id: WidgetId,
    txt_precision_id: WidgetId,
    txt_search_id: WidgetId,
    txt_new_weap1_id: WidgetId,
    txt_new_weap2_id: WidgetId,
}

impl DebriefMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> DebriefMenu {
        let mut base = MenuBase::new(MENU_ID_DEBRIEF, MENU_ID_MAIN, true);
        base.cursor_on_show = CursorType::MenuCursor;
        let right_x = 310;
        let left_x = 20;

        let subtitle = ctx.get_message("DEBRIEF_SUBTITLE");
        // 分隔線與副標題等寬。副標題的中文字以單倍畫（見下），寬度也照單倍算；西文與 C++ 相同
        let separator_size = ctx.res.menu_text_width_scaled(FontSize::Size2, &subtitle, true, false);
        let env = ctx.env();

        let mut y = 35;
        let title_id = base.add_static_width(&env, 85, y, 545, "#DEBRIEF_TITLE", FontSize::Size4, false);

        y = 100;
        base.add_static(&env, left_x, y, &subtitle, FontSize::Size2, true);

        y = 118;
        let row = |base: &mut MenuBase, y: i32, label: &str| -> WidgetId {
            base.add_static(&env, left_x, y, label, FontSize::Size2, true);
            base.add_static(&env, right_x, y, "", FontSize::Size2, true)
        };
        let txt_status_id = row(&mut base, y, "#DEBRIEF_STATUS");
        y += 14;
        let txt_used_id = row(&mut base, y, "#DEBRIEF_AGENTS");
        y += 14;
        let txt_agent_captured_id = row(&mut base, y, "#DEBRIEF_NEW_AGENT");
        y += 14;
        let txt_time_id = row(&mut base, y, "#DEBRIEF_TIME");
        y += 14;
        let txt_agent_killed_id = row(&mut base, y, "#DEBRIEF_AGT_KILLED");
        y += 14;
        let txt_crim_killed_id = row(&mut base, y, "#DEBRIEF_CRIM_KILLED");
        y += 14;
        let txt_civil_killed_id = row(&mut base, y, "#DEBRIEF_CIV_KILLED");
        y += 14;
        let txt_police_killed_id = row(&mut base, y, "#DEBRIEF_POL_KILLED");
        y += 14;
        let txt_gard_killed_id = row(&mut base, y, "#DEBRIEF_GUARD_KILLED");
        y += 14;
        let txt_convinced_id = row(&mut base, y, "#DEBRIEF_PERSUADED");
        y += 14;
        let txt_precision_id = row(&mut base, y, "#DEBRIEF_HIT");

        y += 20;
        let txt_search_id = base.add_static(&env, left_x, y, "", FontSize::Size2, true);
        y += 20;
        let txt_new_weap1_id = base.add_static(&env, left_x, y, "", FontSize::Size2, true);
        y += 14;
        let txt_new_weap2_id = base.add_static(&env, left_x, y, "", FontSize::Size2, true);

        // 各列以 14 像素排列（為西文排版）。12 像素的中文字放大兩倍是 24 像素，各列重疊到讀不出來，
        // 所以標題以外的文字讓中文字形維持單倍；西文字形照常放大兩倍，英文畫面與 C++ 相同
        let ids: Vec<WidgetId> = base.statics().iter().map(|s| s.id()).filter(|&id| id != title_id).collect();
        for id in ids {
            if let Some(s) = base.static_mut(id) {
                s.set_cjk_double_size(false);
            }
        }

        base.add_option(&env, 16, 346, 129, 25, "#MENU_ACC_BUT", FontSize::Size2, MENU_ID_MAP);
        base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        DebriefMenu {
            base,
            separator_size,
            txt_status_id,
            txt_used_id,
            txt_agent_captured_id,
            txt_time_id,
            txt_agent_killed_id,
            txt_crim_killed_id,
            txt_civil_killed_id,
            txt_police_killed_id,
            txt_gard_killed_id,
            txt_convinced_id,
            txt_precision_id,
            txt_search_id,
            txt_new_weap1_id,
            txt_new_weap2_id,
        }
    }

    /// 某個靜態文字目前的內容（測試用）。
    pub fn static_text(&self, id: WidgetId) -> &str {
        self.base.get_static(id).map_or("", |s| s.text())
    }

    /// 統計欄位的 id，依畫面由上到下：狀態、幹員數、新幹員、時間、敵方幹員、罪犯、平民、警察、守衛、說服、命中率。
    pub fn stats_field_ids(&self) -> [WidgetId; 11] {
        [
            self.txt_status_id,
            self.txt_used_id,
            self.txt_agent_captured_id,
            self.txt_time_id,
            self.txt_agent_killed_id,
            self.txt_crim_killed_id,
            self.txt_civil_killed_id,
            self.txt_police_killed_id,
            self.txt_gard_killed_id,
            self.txt_convinced_id,
            self.txt_precision_id,
        ]
    }

    /// 研究完成與撿到新武器的三行：研究、新武器第一行、第二行。
    pub fn research_field_ids(&self) -> [WidgetId; 3] {
        [self.txt_search_id, self.txt_new_weap1_id, self.txt_new_weap2_id]
    }

    fn set_static(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, text: &str) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text(&env, text);
        }
    }

    fn set_static_formated(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, format: &str, args: &[FormatArg]) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text_formated(&env, format, args);
        }
    }

    /// 依任務統計填寫欄位，對應 `updateStatsFields`。
    fn update_stats_fields(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let Some(m) = ctx.game.ctrl.mission() else { return };
        let status = m.get_status();
        let stats = m.stats().clone();
        match status {
            MissionStatus::Failed => self.set_static(ctx, self.txt_status_id, "#DEBRIEF_MIS_FAILED"),
            MissionStatus::Completed => self.set_static(ctx, self.txt_status_id, "#DEBRIEF_MIS_COMP"),
            MissionStatus::Aborted => self.set_static(ctx, self.txt_status_id, "#DEBRIEF_MIS_ABORT"),
            MissionStatus::Running => {}
        }

        // C++ 以 %i 印 size_t
        self.set_static_formated(ctx, self.txt_used_id, "%i", &[FormatArg::Int(stats.nb_agents() as i64)]);
        self.set_static_formated(
            ctx,
            self.txt_agent_captured_id,
            "%i",
            &[FormatArg::Int(stats.nb_agent_captured() as i64)],
        );

        let (days, hours) = ctx.game.ctrl.session().current_time().get_day_hour_from_period(stats.mission_duration());
        self.set_static_formated(
            ctx,
            self.txt_time_id,
            "#DEBRIEF_TIME_FORMAT",
            &[FormatArg::from(hours), FormatArg::from(days)],
        );

        self.set_static_formated(ctx, self.txt_agent_killed_id, "%i", &[FormatArg::from(stats.enemy_killed())]);
        self.set_static_formated(ctx, self.txt_crim_killed_id, "%i", &[FormatArg::from(stats.criminal_killed())]);
        self.set_static_formated(ctx, self.txt_civil_killed_id, "%i", &[FormatArg::from(stats.civil_killed())]);
        self.set_static_formated(ctx, self.txt_police_killed_id, "%i", &[FormatArg::from(stats.police_killed())]);
        self.set_static_formated(ctx, self.txt_gard_killed_id, "%i", &[FormatArg::from(stats.guard_killed())]);
        self.set_static_formated(ctx, self.txt_convinced_id, "%i", &[FormatArg::from(stats.convinced())]);

        if stats.nb_of_shots() == 0 {
            self.set_static(ctx, self.txt_precision_id, "#DEBRIEF_NO_BULLET");
        } else {
            // C++ 註解：說服器的直接使用也算一發，但不算原目標以外的命中
            self.set_static_formated(ctx, self.txt_precision_id, "%i%%", &[FormatArg::from(stats.precision())]);
        }
    }

    /// 小隊身上有尚未取得的武器時加速相關研究，對應 `checkNewWeaponFound`。
    fn check_new_weapon_found(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        // 先列出要檢查的武器種類：小隊行人身上、還沒有的武器
        let mut unknown = Vec::new();
        if let Some(m) = ctx.game.ctrl.mission() {
            let wm = ctx.game.ctrl.weapon_manager();
            for pid in m.get_squad().iter() {
                let agent = m.ped(pid);
                for wi in 0..agent.num_weapons() {
                    let Some(wid) = agent.weapon(wi) else { continue };
                    let class = m.weapon(wid).get_class();
                    if !wm.is_available(class) {
                        unknown.push(class.get_type());
                    }
                }
            }
        }
        for wt in unknown {
            if ctx.game.ctrl.handle_weapon_discovered(ctx.app, wt) {
                self.set_static(ctx, self.txt_new_weap1_id, "#DEBRIEF_WEAP_FOUND1");
                self.set_static(ctx, self.txt_new_weap2_id, "#DEBRIEF_WEAP_FOUND2");
            }
        }
    }

    /// 研究完成時顯示研究名稱，對應 `onResearchEndEvent`。
    fn on_research_end_event(&mut self, ctx: &MenuCtx<'_, GameState>, research: ResearchId) {
        log::debug!(target: "DebriefMenu", "Received ResearchEndEvent");
        let Some(res) = ctx.game.ctrl.session().research_manager().research(research) else {
            return;
        };
        // 裝備或改造的研究
        if res.get_type() == ResType::Equips {
            // 研究的武器
            let wt = res.get_search_weapon();
            let Some(weapon) = ctx.game.ctrl.weapon_manager().get_weapon(wt) else {
                debug_assert!(false, "研究的武器不存在");
                return;
            };
            let name = weapon.get_name().to_string();
            self.set_static_formated(ctx, self.txt_search_id, "#DEBRIEF_SEARCH", &[FormatArg::Str(&name)]);
        } else {
            let name = res.get_name().to_string();
            self.set_static_formated(ctx, self.txt_search_id, "#DEBRIEF_SEARCH", &[FormatArg::Str(&name)]);
        }
    }
}

impl Menu<GameState> for DebriefMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        if ctx.game.ctrl.mission().is_none() {
            log::error!(target: "DebriefMenu", "no mission to debrief");
            return false;
        }
        // 更新遊戲狀態，並處理期間完成的研究
        {
            let GameState { ctrl, anim, .. } = &mut *ctx.game;
            ctrl.handle_mission_end(ctx.app, anim);
        }
        let events = ctx.game.ctrl.take_events();
        for e in &events {
            if let KernelEvent::ResearchEnded { research } = *e {
                self.on_research_end_event(ctx, research);
            }
        }

        self.update_stats_fields(ctx);
        self.check_new_weapon_found(ctx);
        // C++ 此時沒有結算畫面的監聽
        ctx.game.ctrl.events.clear();
        // Android：結算後的公司狀態寫進自動存檔（C++ 沒有，桌面版預設關閉）
        ctx.game.write_auto_save(&ctx.app.paths);
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        // 公司 logo
        let session = ctx.game.ctrl.session();
        ctx.res.logos.draw(ctx.canvas, Point2D::new(18, 14), session.logo(), session.logo_colour(), true);

        // 標題與統計之間的分隔線
        let c = ctx.res.color_light_green;
        ctx.canvas.draw_hline(Point2D::new(20, 117), self.separator_size, c);
        ctx.canvas.draw_hline(Point2D::new(20, 116), self.separator_size, c);
    }

    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        // 接下來回到地圖選單選新任務，目前的任務不再需要
        ctx.game.ctrl.destroy_mission();
        self.set_static(ctx, self.txt_new_weap1_id, "");
        self.set_static(ctx, self.txt_new_weap2_id, "");
        self.set_static(ctx, self.txt_search_id, "");
    }
}
