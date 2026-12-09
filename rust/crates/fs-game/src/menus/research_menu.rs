// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/researchmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/researchmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 研究：左邊選研究領域（武器或改造），開始研究並調整經費，中間畫研究進度圖；右邊列出已有的武器與改造，
//! 點選看說明。
//!
//! C++ 以 `EventManager::listen<ResearchEndEvent>` 在建構時註冊監聽；Rust 版在 `handle_tick` 呼叫
//! `update_time` 之後取出 `ResearchEnded` 事件處理（ADR 0004）。選單不顯示時 C++ 的處理函式因為
//! `pResForGraph_`、`pSelectedRes_` 都在 `handleLeave` 清空而沒有作用，所以兩者等價。
//!
//! C++ 的清單框監聽模型變化自動更新；Rust 版在顯示前、時間推進後與開始研究後重設模型。

use fs_engine::common::Point2D;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::io::keys::KeyCode;
use fs_engine::menus::menu::{CursorType, MENU_ID_NO_MENU};
use fs_engine::menus::{ActionCtx, ActionDesc, FormatArg, Menu, MenuBase, MenuCtx, WidgetId};
use fs_kernel::events::{KernelEvent, ResearchId};
use fs_kernel::model::game_mod::{ModType, ModVersion};
use fs_kernel::model::research::ResStatus;
use fs_kernel::model::weapon::WeaponType;
use fs_utils::misc::seq_model::SequenceModel;

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_MAIN, MENU_ID_RESEARCH, MENU_ID_SELECT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mods,
    Equips,
}

/// 對應 C++ `ResearchMenu`。
pub struct ResearchMenu {
    base: MenuBase,
    tab: Tab,
    /// 右邊清單選取的武器。
    selected_weapon: Option<WeaponType>,
    /// 右邊清單選取的改造。
    selected_mod: Option<(ModType, ModVersion)>,
    /// 左邊清單選取的研究。
    selected_res: Option<ResearchId>,
    /// 畫進度圖的研究。
    res_for_graph: Option<ResearchId>,
    txt_time_id: WidgetId,
    money_txt_id: WidgetId,
    mods_but_id: WidgetId,
    equip_but_id: WidgetId,
    field_equip_lbox: WidgetId,
    field_mods_lbox: WidgetId,
    equips_lbox: WidgetId,
    mods_lbox: WidgetId,
    cancel_desc_id: WidgetId,
    research_id: WidgetId,
    cancel_search_id: WidgetId,
    field_txt_id: WidgetId,
    fund_min_lbl_id: WidgetId,
    fund_min_txt_id: WidgetId,
    fund_max_lbl_id: WidgetId,
    fund_max_txt_id: WidgetId,
    incr_fund_id: WidgetId,
    decr_fund_id: WidgetId,
    fund_curr_lbl_id: WidgetId,
    search_title_lbl_id: WidgetId,
}

impl ResearchMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> ResearchMenu {
        let mut base = MenuBase::new(MENU_ID_RESEARCH, MENU_ID_SELECT, true);
        base.cursor_on_show = CursorType::MenuCursor;
        let tab = Tab::Equips;
        let env = ctx.env();

        base.add_static(&env, 228, 35, "#RES_TITLE", FontSize::Size4, false); // 標題
        let txt_time_id = base.add_static(&env, 500, 9, "", FontSize::Size2, true); // 時間
        let money_txt_id = base.add_static_width(&env, 500, 87, 128, "0", FontSize::Size2, true); // 金錢

        let mods_but_id =
            base.add_toggle_action(&env, 16, 290, 129, 25, "#MENU_MODS_BUT", FontSize::Size2, tab == Tab::Mods);
        let equip_but_id =
            base.add_toggle_action(&env, 16, 318, 129, 25, "#MENU_EQUIP_BUT", FontSize::Size2, tab == Tab::Equips);
        base.add_option(&env, 16, 346, 129, 25, "#MENU_ACC_BUT", FontSize::Size2, MENU_ID_SELECT);
        base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        let field_equip_lbox = base.add_list_box(20, 84, 122, 120, tab == Tab::Equips);
        let field_mods_lbox = base.add_list_box(20, 84, 122, 120, tab == Tab::Mods);
        let equips_lbox = base.add_list_box(504, 110, 122, 230, tab == Tab::Equips);
        let mods_lbox = base.add_list_box(504, 110, 122, 230, tab == Tab::Mods);

        // 關閉武器或改造說明
        let cancel_desc_id = base.add_option_ex(
            &env,
            500,
            320,
            127,
            22,
            "#MENU_CANCEL_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        // 開始研究
        let research_id = base.add_option_ex(
            &env,
            16,
            158,
            129,
            25,
            "#RES_RES_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        // 關閉研究說明
        let cancel_search_id = base.add_option_ex(
            &env,
            16,
            184,
            129,
            25,
            "#MENU_CANCEL_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );

        let field_txt_id = base.add_static(&env, 20, 86, "", FontSize::Size1, true); // 研究名稱
        let fund_min_lbl_id = base.add_static(&env, 20, 105, "#RES_MIN_FUND_LBL", FontSize::Size1, false);
        if let Some(s) = base.static_mut(fund_min_lbl_id) {
            s.set_visible(false);
        }
        let fund_min_txt_id = base.add_static(&env, 20, 117, "", FontSize::Size1, true);
        let fund_max_lbl_id = base.add_static(&env, 20, 130, "#RES_MAX_FUND_LBL", FontSize::Size1, false);
        if let Some(s) = base.static_mut(fund_max_lbl_id) {
            s.set_visible(false);
        }
        let fund_max_txt_id = base.add_static(&env, 20, 143, "", FontSize::Size1, true);

        // 這些 SIZE_1 文字以約 12 到 13 像素的行距排列（為西文排版）；中文字已是 12 像素，
        // 預設的兩倍大會變 24 像素而重疊，所以維持單倍大小（C++ 註解）
        for id in [field_txt_id, fund_min_lbl_id, fund_min_txt_id, fund_max_lbl_id, fund_max_txt_id] {
            if let Some(s) = base.static_mut(id) {
                s.set_double_size(false);
            }
        }

        let incr_fund_id = base.add_option_ex(
            &env,
            16,
            210,
            129,
            25,
            "#RES_INC_FUND_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        base.register_hot_key(KeyCode::Up, incr_fund_id);
        let decr_fund_id = base.add_option_ex(
            &env,
            16,
            260,
            129,
            25,
            "#RES_DEC_FUND_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        base.register_hot_key(KeyCode::Down, decr_fund_id);
        let fund_curr_lbl_id = base.add_static_width(&env, 16, 242, 129, "", FontSize::Size2, true); // 目前經費
        let search_title_lbl_id = base.add_static(&env, 158, 86, "", FontSize::Size2, true); // 研究標題

        let mut m = ResearchMenu {
            base,
            tab,
            selected_weapon: None,
            selected_mod: None,
            selected_res: None,
            res_for_graph: None,
            txt_time_id,
            money_txt_id,
            mods_but_id,
            equip_but_id,
            field_equip_lbox,
            field_mods_lbox,
            equips_lbox,
            mods_lbox,
            cancel_desc_id,
            research_id,
            cancel_search_id,
            field_txt_id,
            fund_min_lbl_id,
            fund_min_txt_id,
            fund_max_lbl_id,
            fund_max_txt_id,
            incr_fund_id,
            decr_fund_id,
            fund_curr_lbl_id,
            search_title_lbl_id,
        };
        m.refresh_models(ctx);
        m
    }

    /// 重設四個清單框的模型，對應 C++ 清單框收到 `handleModelChanged`。
    fn refresh_models(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let ctrl = &ctx.game.ctrl;
        let rm = ctrl.session().research_manager();
        if let Some(lb) = self.base.list_box_mut(self.field_equip_lbox) {
            lb.set_model(rm.get_available_weapons_search(), |_| true);
        }
        if let Some(lb) = self.base.list_box_mut(self.field_mods_lbox) {
            lb.set_model(rm.get_available_mods_search(), |_| true);
        }
        if let Some(lb) = self.base.list_box_mut(self.equips_lbox) {
            lb.set_model(ctrl.weapon_manager().get_available_weapons(), |_| true);
        }
        if let Some(lb) = self.base.list_box_mut(self.mods_lbox) {
            lb.set_model(ctrl.mods().get_available_mods(), |_| true);
        }
    }

    fn set_visible(&mut self, id: WidgetId, visible: bool) {
        if let Some(a) = self.base.action_mut(id) {
            a.action_base_mut().set_visible(visible);
        } else if let Some(s) = self.base.static_mut(id) {
            s.set_visible(visible);
        }
    }

    fn set_static(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, text: &str) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text(&env, text);
        }
    }

    fn set_static_formated(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, fmt: &str, args: &[FormatArg]) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text_formated(&env, fmt, args);
        }
    }

    /// 顯示右邊的武器或改造清單。
    fn show_details_list(&mut self) {
        self.set_visible(self.cancel_desc_id, false);
        self.selected_weapon = None;
        self.selected_mod = None;

        let mods = self.tab == Tab::Mods;
        self.set_visible(self.mods_lbox, mods);
        self.set_visible(self.equips_lbox, !mods);
    }

    fn hide_details_list(&mut self) {
        self.set_visible(self.equips_lbox, false);
        self.set_visible(self.mods_lbox, false);
    }

    /// 顯示左邊的研究領域清單。
    fn show_field_list(&mut self) {
        let equips = self.tab == Tab::Equips;
        self.set_visible(self.field_equip_lbox, equips);
        self.set_visible(self.field_mods_lbox, !equips);

        self.selected_res = None;
        self.set_visible(self.research_id, false);
        self.set_visible(self.cancel_search_id, false);
        self.set_visible(self.field_txt_id, false);

        self.set_visible(self.fund_min_txt_id, false);
        self.set_visible(self.fund_max_txt_id, false);
        self.set_visible(self.fund_min_lbl_id, false);
        self.set_visible(self.fund_max_lbl_id, false);
        if self.res_for_graph.is_none() {
            self.set_visible(self.incr_fund_id, false);
            self.set_visible(self.decr_fund_id, false);
            self.set_visible(self.fund_curr_lbl_id, false);
        }
    }

    fn hide_field_list(&mut self) {
        self.set_visible(self.field_equip_lbox, false);
        self.set_visible(self.field_mods_lbox, false);
    }

    /// 顯示選取研究的最低與最高經費。
    fn show_res_info(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let Some(id) = self.selected_res else {
            return;
        };
        let Some(res) = ctx.game.ctrl.session().research_manager().research(id) else {
            return;
        };
        let (min, max, name, status) =
            (res.get_min_funding(), res.get_max_funding(), res.get_name().to_string(), res.get_status());

        self.set_visible(self.fund_min_txt_id, true);
        self.set_static_formated(ctx, self.fund_min_txt_id, "%d", &[FormatArg::from(min)]);
        self.set_visible(self.fund_max_txt_id, true);
        self.set_static_formated(ctx, self.fund_max_txt_id, "%d", &[FormatArg::from(max)]);
        self.set_visible(self.field_txt_id, true);
        self.set_static(ctx, self.field_txt_id, &name);

        self.set_visible(self.fund_min_lbl_id, true);
        self.set_visible(self.fund_max_lbl_id, true);

        if status == ResStatus::Started {
            self.show_res_graph(ctx, id);
        } else {
            // 尚未開始的研究才顯示開始鈕
            self.set_visible(self.research_id, true);
        }
        self.set_visible(self.cancel_search_id, true);
    }

    fn show_res_graph(&mut self, ctx: &MenuCtx<'_, GameState>, id: ResearchId) {
        self.res_for_graph = Some(id);
        self.set_visible(self.research_id, false);
        self.set_visible(self.incr_fund_id, true);
        self.set_visible(self.decr_fund_id, true);
        let (curr, name) = match ctx.game.ctrl.session().research_manager().research(id) {
            Some(r) => (r.get_curr_funding(), r.get_name().to_string()),
            None => (0, String::new()),
        };
        self.set_visible(self.fund_curr_lbl_id, true);
        self.set_static_formated(ctx, self.fund_curr_lbl_id, "%d", &[FormatArg::from(curr)]);
        self.set_static_formated(ctx, self.search_title_lbl_id, "#RES_GRAP_TITLE", &[FormatArg::Str(&name)]);
    }

    fn draw_selected_weapon_infos(&self, ctx: &mut MenuCtx<'_, GameState>, wt: WeaponType, x: i32, mut y: i32) {
        let Some(w) = ctx.game.ctrl.weapon_manager().get_weapon(wt).cloned() else {
            return;
        };
        let res = &*ctx.res;
        // 中文版：x2 傳 false，SIZE_1 的名稱維持 12 像素，才不會和 12 像素行距的數值重疊（C++ 註解）
        res.draw_menu_text(ctx.canvas, FontSize::Size1, x, y, w.get_name(), false, false);
        res.draw_menu_text(ctx.canvas, FontSize::Size1, x, y + 12, &format!("COST   :{}", w.cost()), false, false);
        y += 24;

        if w.ammo_capacity() >= 0 {
            res.draw_menu_text(
                ctx.canvas,
                FontSize::Size1,
                x,
                y,
                &format!("AMMO   :{}", w.ammo_capacity()),
                false,
                false,
            );
            y += 12;
        }
        if w.range() >= 0 {
            res.draw_menu_text(ctx.canvas, FontSize::Size1, x, y, &format!("RANGE  :{}", w.range()), false, false);
            y += 12;
        }
        if w.damage_per_shot() >= 0 && w.ammo_capacity() >= 0 {
            res.draw_menu_text(
                ctx.canvas,
                FontSize::Size1,
                x,
                y,
                &format!("SHOT   :{}", w.damage_per_shot()),
                false,
                false,
            );
        }
    }

    fn draw_selected_mod_infos(&self, ctx: &mut MenuCtx<'_, GameState>, m: (ModType, ModVersion), x: i32, y: i32) {
        let Some(md) = ctx.game.ctrl.mods().get_mod(m.0, m.1) else {
            return;
        };
        let res = &*ctx.res;
        res.draw_menu_text(ctx.canvas, FontSize::Size1, x, y, md.get_name(), false, false);
        res.draw_menu_text(ctx.canvas, FontSize::Size1, 504, y + 14, &format!("COST   :{}", md.cost()), false, false);
        res.draw_menu_text(ctx.canvas, FontSize::Size1, 504, y + 28, md.desc(), false, false);
    }

    fn update_clock(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let t = ctx.game.ctrl.session().current_time().get_time_as_str();
        self.set_static(ctx, self.txt_time_id, &t);
        let money = ctx.game.ctrl.session().money();
        // C++ 以 %d 印 uint32_t
        self.set_static_formated(ctx, self.money_txt_id, "%d", &[FormatArg::Int(i64::from(money as i32))]);
    }

    /// 研究完成，對應 `onResearchEndEvent`。
    fn on_research_end_event(&mut self, ctx: &MenuCtx<'_, GameState>, research: ResearchId) {
        // 進度圖正在畫這個研究：收起來
        if self.res_for_graph == Some(research) {
            self.res_for_graph = None;
            self.set_visible(self.fund_curr_lbl_id, false);
            self.set_static(ctx, self.search_title_lbl_id, "");
        }
        // 研究說明面板開著：關掉
        if self.selected_res == Some(research) {
            self.show_field_list();
        }
    }

    /// 清單框第 `line` 行的元素。
    fn line(action: &ActionDesc) -> Option<u32> {
        match action.ctx {
            ActionCtx::ListLine(l) if l >= 0 => Some(l as u32),
            _ => None,
        }
    }
}

impl Menu<GameState> for ResearchMenu {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, GameState>, elapsed: u32) -> bool {
        let changed = ctx.game.ctrl.update_time(ctx.app, elapsed);
        let events = ctx.game.ctrl.take_events();
        for e in &events {
            if let KernelEvent::ResearchEnded { research } = *e {
                self.on_research_end_event(ctx, research);
            }
        }
        if changed {
            self.update_clock(ctx);
        }
        if changed || !events.is_empty() {
            self.refresh_models(ctx);
        }
        true
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        self.refresh_models(ctx);
        self.update_clock(ctx);

        // 顯示進行中的研究
        if let Some(active) = ctx.game.ctrl.session().research_manager().get_active_search() {
            self.show_res_graph(ctx, active);
        }
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let session = ctx.game.ctrl.session();
        ctx.res.logos.draw(ctx.canvas, Point2D::new(18, 14), session.logo(), session.logo_colour(), true);
        let dg = ctx.res.color_dark_green;
        let lg = ctx.res.color_light_green;

        if let Some(wt) = self.selected_weapon {
            ctx.canvas.draw_rect(Point2D::new(502, 318), 124, 2, dg);
            if let Some(w) = ctx.game.ctrl.weapon_manager().get_weapon(wt) {
                ctx.res.draw_sprite(ctx.canvas, w.get_big_icon_id(), 502, 108, false, true);
            }
            self.draw_selected_weapon_infos(ctx, wt, 504, 196);
        }

        if let Some(m) = self.selected_mod {
            ctx.canvas.draw_rect(Point2D::new(502, 318), 124, 2, dg);
            self.draw_selected_mod_infos(ctx, m, 504, 108);
        }

        if self.selected_res.is_some() {
            // 按鈕之間的分隔線
            ctx.canvas.draw_rect(Point2D::new(18, 102), 126, 2, dg);
            ctx.canvas.draw_rect(Point2D::new(18, 158), 126, 2, dg);
            ctx.canvas.draw_rect(Point2D::new(18, 182), 126, 2, dg);
        }

        if let Some(id) = self.res_for_graph
            && let Some(r) = ctx.game.ctrl.session().research_manager().research(id)
        {
            let mut last_pt = Point2D::new(205, 350);
            let projected_pt = Point2D::new(r.get_projected_hour() + 205, 110);

            // 進度
            for p in r.get_progress_list() {
                let next_pt = Point2D::new(i32::from(p.hours) + 205, 350 - (p.percentage * 2.4f32) as i32);
                ctx.canvas.draw_line(last_pt, next_pt, lg);
                ctx.canvas.draw_line(last_pt.add(-1, 0), next_pt.add(-1, 0), lg);
                last_pt = next_pt;
            }

            // 預測線
            if r.get_curr_funding() != 0 {
                ctx.canvas.draw_line(last_pt, projected_pt, dg);
                ctx.canvas.draw_line(last_pt.add(-1, 0), projected_pt.add(-1, 0), dg);
            }
        }
    }

    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        // 還原畫面
        self.res_for_graph = None;
        self.show_field_list();
        self.show_details_list();
        self.set_static(ctx, self.search_title_lbl_id, "");
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        let id = action.id;
        if id == self.field_equip_lbox || id == self.field_mods_lbox {
            // 選取研究領域
            let rm = ctx.game.ctrl.session().research_manager();
            let model = if id == self.field_equip_lbox {
                rm.get_available_weapons_search()
            } else {
                rm.get_available_mods_search()
            };
            self.selected_res = Self::line(action).and_then(|l| model.get_element(l).ok()).map(|e| e.research);
            self.hide_field_list();
            // 顯示開始與取消鈕
            self.show_res_info(ctx);
        } else if id == self.mods_lbox {
            // 選取已有的改造
            let model = ctx.game.ctrl.mods().get_available_mods();
            self.selected_mod =
                Self::line(action).and_then(|l| model.get_element(l).ok()).map(|e| (e.mod_type, e.version));
            self.hide_details_list();
            self.set_visible(self.cancel_desc_id, true);
        } else if id == self.equips_lbox {
            // 選取已有的武器
            let model = ctx.game.ctrl.weapon_manager().get_available_weapons();
            self.selected_weapon = Self::line(action).and_then(|l| model.get_element(l).ok()).map(|e| e.weapon_type);
            self.hide_details_list();
            self.set_visible(self.cancel_desc_id, true);
        } else if id == self.mods_but_id {
            if self.tab != Tab::Mods {
                self.tab = Tab::Mods;
                self.show_field_list();
                self.show_details_list();
            }
        } else if id == self.equip_but_id {
            if self.tab != Tab::Equips {
                self.tab = Tab::Equips;
                self.show_field_list();
                self.show_details_list();
            }
        } else if id == self.cancel_desc_id {
            self.show_details_list();
        } else if id == self.cancel_search_id {
            self.show_field_list();
        } else if id == self.research_id {
            if let Some(res) = self.selected_res {
                ctx.game.ctrl.session_mut().research_manager_mut().start(res);
                self.show_res_graph(ctx, res);
            }
        } else if id == self.incr_fund_id || id == self.decr_fund_id {
            // 兩個按鈕只在有進度圖時顯示（隱藏的按鈕不觸發，快速鍵也一樣）
            let Some(res) = self.res_for_graph else {
                return;
            };
            let changed = ctx
                .game
                .ctrl
                .session_mut()
                .research_manager_mut()
                .research_mut(res)
                .map(|r| if id == self.incr_fund_id { r.incr_funding() } else { r.decr_funding() })
                .unwrap_or(false);
            if changed {
                let curr = ctx.game.ctrl.session().research_manager().research(res).map_or(0, |r| r.get_curr_funding());
                self.set_static_formated(ctx, self.fund_curr_lbl_id, "%d", &[FormatArg::from(curr)]);
            }
        }
    }
}

impl ResearchMenu {
    /// 觸控快照：強化、裝備是代點鈕；經費增減鈕與方向鍵可按住重複（設計文件 5.2 節）。
    /// 經費鈕只在引擎顯示它們時出現（不可見的元件不進快照）。
    pub(crate) fn touch_extras(&self, snap: &mut fs_touch::TouchSnapshot) {
        use fs_touch::ZoneFlags;
        for id in [self.mods_but_id, self.equip_but_id] {
            crate::touch::flag_zone(snap, id, ZoneFlags::PROMOTE);
        }
        for id in [self.incr_fund_id, self.decr_fund_id] {
            crate::touch::flag_zone(snap, id, ZoneFlags::REPEAT);
        }
        for key in [KeyCode::Up, KeyCode::Down] {
            crate::touch::flag_hot_key(snap, key, ZoneFlags::REPEAT);
        }
    }
}
