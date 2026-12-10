// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/selectmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/selectmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 隊伍裝備：左上四個隊員格（右鍵切換是否出任務，格子下方的橫條切換「全員」），中間是隊員的人形與
//! 改造、下方是裝備欄；右邊列出冷凍艙、改造或武器清單，可購買、販賣、裝填。在裝備欄按右鍵拖曳，
//! 放到另一個隊員格就把武器交給他。
//!
//! HD 分支（`hd/640x480`）的改動以 [`map_y`] 表示，Classic 設定檔下 `map_y` 是恆等映射，等同上游：
//! - 人形各部位加同一個位移 `fig_shift = map_y(180) - 180`，改造名稱與裝備圖示用 `map_y`。
//! - 裝備欄的點擊判定逐列以 `map_y(308 + j * 32)` 判斷。
//! - 補回人形上背景線條的 `copy_from_background` 座標用 `map_y`；但它從未拉伸的背景取同一位置的像素，
//!   所以 HD 下補回的線條與畫面上拉伸後的背景錯位（照搬 C++）。
//!
//! 照搬的 C++ 行為：
//! - 離開選單時分頁設回裝備，但切換鈕沒有跟著選回「裝備」。
//! - 右鍵切換隊員是否出任務後不更新「接受」鈕是否可按。
//! - 拖曳的武器放回原隊員（或沒放到隊員格）時，它被移到裝備欄的最後。
//!
//! C++ 以指標記錄選取的武器實體與拖曳中的武器；Rust 版記錄目前隊員庫存中的 `obj_id`。

use fs_engine::common::{Point2D, map_y};
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::gfx::sprite::Sprite;
use fs_engine::menus::menu::{CursorType, MENU_ID_NO_MENU, MOUSE_RIGHT_BUTTON};
use fs_engine::menus::{ActionCtx, ActionDesc, FormatArg, Menu, MenuBase, MenuCtx, WidgetId};
use fs_kernel::mgr::agent_manager::{MAX_AGENT, SQUAD_MAX_SLOT};
use fs_kernel::model::game_mod::{ModType, ModVersion};
use fs_kernel::model::weapon::{WeaponInstance, WeaponType};
use fs_utils::misc::seq_model::SequenceModel;
use fs_utils::misc::timer::Timer;

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_BRIEF, MENU_ID_LOADING, MENU_ID_MAIN, MENU_ID_RESEARCH, MENU_ID_SELECT};

/// 選取框虛線的線段長度。
pub const SEGMENT_SIZE: i32 = 8;
/// 一名隊員最多帶幾把武器。
const MAX_WEAPONS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mods,
    Equips,
    Team,
}

/// 對應 C++ `SelectMenu`。
pub struct SelectMenu {
    base: MenuBase,
    tab: Tab,
    /// 目前的隊員格（0 到 3）。
    cur_agent: usize,
    timer_selector: Timer,
    dash_offset: i32,
    /// 購買套用到全部隊員。
    sel_all: bool,
    /// 顯示說明的武器類別。
    selected_weap: Option<WeaponType>,
    /// 目前隊員裝備欄中選取的武器實體。
    selected_winstance: Option<u16>,
    /// 顯示說明的改造。
    selected_mod: Option<(ModType, ModVersion)>,
    /// 拖曳中的武器實體（目前隊員裝備欄中的 `obj_id`）。
    weapon_dragged: Option<u16>,
    /// 拖曳中的武器位置。
    weapon_pos: Point2D,
    txt_time_id: WidgetId,
    money_txt_id: WidgetId,
    team_but_id: WidgetId,
    mods_but_id: WidgetId,
    equip_but_id: WidgetId,
    accept_but_id: WidgetId,
    team_lbox: WidgetId,
    weapons_lbox: WidgetId,
    mods_lbox: WidgetId,
    cancel_but_id: WidgetId,
    reload_but_id: WidgetId,
    purchase_but_id: WidgetId,
    sell_but_id: WidgetId,
    txt_agent_id: WidgetId,
}

impl SelectMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> SelectMenu {
        let mut base = MenuBase::new(MENU_ID_SELECT, MENU_ID_BRIEF, true);
        base.cursor_on_show = CursorType::MenuCursor;
        let tab = Tab::Equips;
        let env = ctx.env();

        base.add_static_width(&env, 85, 35, 545, "#SELECT_TITLE", FontSize::Size4, false);
        let txt_time_id = base.add_static(&env, 500, 9, "", FontSize::Size2, true); // 時間
        let money_txt_id = base.add_static_width(&env, 500, 87, 128, "0", FontSize::Size2, true); // 金錢

        base.add_option(&env, 16, 234, 129, 25, "#SELECT_RES_BUT", FontSize::Size2, MENU_ID_RESEARCH);
        let team_but_id = base.add_toggle_action(&env, 16, 262, 129, 25, "#SELECT_TEAM_BUT", FontSize::Size2, false);
        let mods_but_id = base.add_toggle_action(&env, 16, 290, 129, 25, "#MENU_MODS_BUT", FontSize::Size2, false);
        let equip_but_id = base.add_toggle_action(&env, 16, 318, 129, 25, "#MENU_EQUIP_BUT", FontSize::Size2, true);
        let accept_but_id = base.add_option(&env, 16, 346, 129, 25, "#MENU_ACC_BUT", FontSize::Size2, MENU_ID_LOADING);
        base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        // 冷凍艙清單
        let team_lbox = base.add_team_list_box(&env, 502, 106, 124, 236, false);
        // 可買的武器
        let weapons_lbox = base.add_list_box(504, 110, 122, 230, tab == Tab::Equips);
        // 可買的改造
        let mods_lbox = base.add_list_box(504, 110, 122, 230, tab == Tab::Mods);

        let cancel_but_id = base.add_option_ex(
            &env,
            500,
            270,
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
        let reload_but_id = base.add_option_ex(
            &env,
            500,
            295,
            127,
            22,
            "#SELECT_RELOAD_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        let purchase_but_id = base.add_option_ex(
            &env,
            500,
            320,
            127,
            22,
            "#SELECT_BUY_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );
        let sell_but_id = base.add_option_ex(
            &env,
            500,
            320,
            127,
            22,
            "#SELECT_SELL_BUT",
            FontSize::Size2,
            MENU_ID_NO_MENU,
            false,
            true,
            0,
            0,
        );

        // 選取的隊員名稱
        let txt_agent_id = base.add_static(&env, 158, 86, "", FontSize::Size2, true);

        let mut m = SelectMenu {
            base,
            tab,
            cur_agent: 0,
            timer_selector: Timer::new(250),
            dash_offset: 0,
            sel_all: false,
            selected_weap: None,
            selected_winstance: None,
            selected_mod: None,
            weapon_dragged: None,
            weapon_pos: Point2D::new(0, 0),
            txt_time_id,
            money_txt_id,
            team_but_id,
            mods_but_id,
            equip_but_id,
            accept_but_id,
            team_lbox,
            weapons_lbox,
            mods_lbox,
            cancel_but_id,
            reload_but_id,
            purchase_but_id,
            sell_but_id,
            txt_agent_id,
        };
        m.refresh_models(ctx);
        m
    }

    /// 重設清單框的模型，對應 C++ 清單框收到 `handleModelChanged`。
    fn refresh_models(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let ctrl = &ctx.game.ctrl;
        if let Some(lb) = self.base.list_box_mut(self.team_lbox) {
            lb.set_model(ctrl.agents().get_agents(), |e| e.is_some());
        }
        if let Some(lb) = self.base.list_box_mut(self.weapons_lbox) {
            lb.set_model(ctrl.weapon_manager().get_available_weapons(), |_| true);
        }
        if let Some(lb) = self.base.list_box_mut(self.mods_lbox) {
            lb.set_model(ctrl.mods().get_available_mods(), |_| true);
        }
    }

    fn set_visible(&mut self, id: WidgetId, visible: bool) {
        if let Some(a) = self.base.action_mut(id) {
            a.action_base_mut().set_visible(visible);
        }
    }

    fn set_enabled(&mut self, id: WidgetId, enabled: bool) {
        if let Some(a) = self.base.action_mut(id) {
            a.action_base_mut().set_widget_enabled(enabled);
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

    /// 更新金錢顯示。C++ 以 `%d` 印 `uint32_t`。
    fn update_money(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let money = ctx.game.ctrl.session().money();
        self.set_static_formated(ctx, self.money_txt_id, "%d", &[FormatArg::Int(i64::from(money as i32))]);
    }

    /// 顯示隊員名稱，格子是空的就清空。
    fn update_agent_name(&mut self, ctx: &MenuCtx<'_, GameState>, slot: usize) {
        match ctx.game.ctrl.agents().squad_member(slot).map(|a| a.get_name().to_string()) {
            Some(name) => {
                self.set_static_formated(ctx, self.txt_agent_id, "#SELECT_SUBTITLE", &[FormatArg::Str(&name)])
            }
            None => self.set_static(ctx, self.txt_agent_id, ""),
        }
    }

    /// 在選取的隊員格外畫移動的虛線框。
    fn draw_agent_selector(&self, ctx: &mut MenuCtx<'_, GameState>, pos: Point2D) {
        let dg = ctx.res.color_dark_green;
        let c = &mut *ctx.canvas;
        // 四組成對的線，dash_offset 讓虛線移動
        c.draw_dashed_hline(pos, 57, SEGMENT_SIZE, self.dash_offset, dg);
        c.draw_dashed_hline(pos.add(0, 1), 57, SEGMENT_SIZE, self.dash_offset, dg);

        c.draw_dashed_vline(pos.add(59, 0), 65, SEGMENT_SIZE, self.dash_offset, dg);
        c.draw_dashed_vline(pos.add(58, 0), 65, SEGMENT_SIZE, self.dash_offset, dg);

        let reverse_offset = 2 * SEGMENT_SIZE - self.dash_offset;
        c.draw_dashed_hline(pos.add(0, 64), 57, SEGMENT_SIZE, reverse_offset, dg);
        c.draw_dashed_hline(pos.add(0, 65), 57, SEGMENT_SIZE, reverse_offset, dg);

        c.draw_dashed_vline(pos, 65, SEGMENT_SIZE, reverse_offset, dg);
        c.draw_dashed_vline(pos.add(1, 0), 65, SEGMENT_SIZE, reverse_offset, dg);
    }

    /// 畫選取隊員的人形、改造名稱與裝備欄。
    fn draw_agent(&self, ctx: &mut MenuCtx<'_, GameState>) {
        let Some(selected) = ctx.game.ctrl.agents().squad_member(self.cur_agent) else {
            return;
        };
        let res = &*ctx.res;
        let canvas = &mut *ctx.canvas;
        let male = selected.is_male();

        let torso;
        let mut arms;
        let mut legs;
        let mut armsx = 188;
        let mut armsy = 152;
        let mut torsoy = 116;
        let mut legsy = 218;
        if male {
            torso = 30;
            arms = 40;
            legs = 32;
        } else {
            torso = 31;
            arms = 44;
            legs = 36;
            armsx += 10;
            armsy += 6;
            torsoy += 2;
            legsy -= 4;
        }
        // HD：背景（含連接線與改造格）由 400 拉伸到 480，人形由固定大小的圖塊組成，
        // 逐塊映射會散開，所以整個人形統一下移 fig_shift；改造名稱在拉伸後的格子內，完整映射（C++ 註解）
        let fig_shift = map_y(180) - 180;
        let mods = &selected.mods;
        if let Some(m) = mods.slot_of_type(ModType::Legs) {
            legs = m.icon(male);
            res.draw_menu_text(canvas, FontSize::Size1, 366, map_y(250), m.get_name(), false, true);
        }
        if let Some(m) = mods.slot_of_type(ModType::Arms) {
            arms = m.icon(male);
            res.draw_menu_text(canvas, FontSize::Size1, 366, map_y(226), m.get_name(), false, true);
        }

        res.draw_sprite(canvas, arms, armsx, armsy + fig_shift, false, true);
        res.draw_sprite(canvas, torso, 224, torsoy + fig_shift, false, true);
        res.draw_sprite(canvas, legs, 224, legsy + fig_shift, false, true);

        if let Some(m) = mods.slot_of_type(ModType::Chest) {
            let chest = m.icon(male);
            res.draw_menu_text(canvas, FontSize::Size1, 366, map_y(202), m.get_name(), false, true);
            let mut chestx = 216;
            let mut chesty = 146;
            if !male {
                chestx += 8;
                chesty += 2;
            }
            res.draw_sprite(canvas, chest, chestx, chesty + fig_shift, false, true);
        }

        if let Some(m) = mods.slot_of_type(ModType::Heart) {
            let heart = m.icon(male);
            res.draw_menu_text(canvas, FontSize::Size1, 366, map_y(160), m.get_name(), false, true);
            res.draw_sprite(canvas, heart, 254, 166 + fig_shift, false, true);
        }

        if let Some(m) = mods.slot_of_type(ModType::Eyes) {
            let eyes = m.icon(male);
            res.draw_menu_text(canvas, FontSize::Size1, 366, map_y(136), m.get_name(), false, true);
            let eyesx = if male { 238 } else { 240 };
            res.draw_sprite(canvas, eyes, eyesx, 116 + fig_shift, false, true);
        }

        if let Some(m) = mods.slot_of_type(ModType::Brain) {
            let brain = m.icon(male);
            res.draw_menu_text(canvas, FontSize::Size1, 366, map_y(112), m.get_name(), false, true);
            let brainx = if male { 238 } else { 240 };
            res.draw_sprite(canvas, brain, brainx, 114 + fig_shift, false, true);
        }

        // 補回人形上被蓋掉的背景線條（HD：線條在拉伸後的背景裡，所以用 map_y）
        res.copy_from_background(canvas, Point2D::new(254, map_y(124)), 30, 2);
        res.copy_from_background(canvas, Point2D::new(264, map_y(132)), 30, 2);
        res.copy_from_background(canvas, Point2D::new(266, map_y(174)), 36, 2);
        res.copy_from_background(canvas, Point2D::new(252, map_y(210)), 56, 2);
        res.copy_from_background(canvas, Point2D::new(302, map_y(232)), 10, 2);
        res.copy_from_background(canvas, Point2D::new(264, map_y(256)), 30, 2);

        // 裝備欄：拖曳中的武器畫在滑鼠位置（第 8 格），其餘依序往前補
        let dragged = res.is_mouse_dragged(ctx.app);
        let mut draw_weapons: [Option<&WeaponInstance>; MAX_WEAPONS] = [None; MAX_WEAPONS];
        let mut pos = [Point2D::new(0, 0); MAX_WEAPONS];
        let mut k = 0usize;
        for j in 0..2usize {
            for i in 0..4usize {
                if j * 4 + i >= selected.weapons.num_weapons() {
                    break;
                }
                let Some(wi) = selected.weapons.weapon(j * 4 + i) else {
                    break;
                };
                if Some(wi.obj_id) == self.weapon_dragged && dragged {
                    pos[7] = self.weapon_pos;
                    draw_weapons[7] = Some(wi);
                } else {
                    draw_weapons[k] = Some(wi);
                    pos[k] = Point2D::new(366 + i as i32 * 32, map_y(308 + j as i32 * 32));
                    k += 1;
                }
            }
        }

        let white = res.color_white;
        for (i, wi) in draw_weapons.iter().enumerate() {
            let Some(wi) = wi else {
                continue;
            };
            let class = wi.get_class();
            res.draw_sprite(canvas, class.get_small_icon_id(), pos[i].x, pos[i].y, false, true);

            // 剩餘彈藥條（C++ 在 ammoCapacity 為 0 時會除以零，Rust 版不畫）
            if class.uses_ammo() && class.ammo_capacity() != 0 {
                let n = wi.ammo_remaining() * 24 / class.ammo_capacity();
                canvas.draw_fill_rect(pos[i].add(4, 22), n, 6, white);
            }
        }
    }

    fn update_clock(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let t = ctx.game.ctrl.session().current_time().get_time_as_str();
        self.set_static(ctx, self.txt_time_id, &t);
        self.update_money(ctx);
    }

    /// 目前隊員裝備欄中選取的武器實體。
    fn selected_instance<'a>(&self, ctx: &'a MenuCtx<'_, GameState>) -> Option<&'a WeaponInstance> {
        let id = self.selected_winstance?;
        let agent = ctx.game.ctrl.agents().squad_member(self.cur_agent)?;
        agent.weapons.weapons().iter().find(|w| w.obj_id == id)
    }

    fn draw_selected_weapon_infos(&self, ctx: &mut MenuCtx<'_, GameState>, wt: WeaponType, x: i32, mut y: i32) {
        let dg = ctx.res.color_dark_green;
        // 動作鈕的外框
        ctx.canvas.draw_rect(Point2D::new(502, 268), 124, 2, dg);
        ctx.canvas.draw_rect(Point2D::new(502, 292), 124, 2, dg);
        ctx.canvas.draw_rect(Point2D::new(502, 318), 124, 2, dg);

        let Some(w) = ctx.game.ctrl.weapon_manager().get_weapon(wt).cloned() else {
            return;
        };
        let reload_cost = if self.selected_instance(ctx).is_some() && ctx.game.ctrl.weapon_manager().is_available(&w) {
            self.selected_instance(ctx)
                .filter(|wi| wi.needs_reloading())
                .map(|wi| w.calculate_reloading_cost(wi.ammo_remaining()))
        } else {
            None
        };

        // 選取武器的大圖示
        ctx.res.draw_sprite(ctx.canvas, w.get_big_icon_id(), 502, 106, false, true);

        // 中文版：SIZE_1 單倍大小、行距 14 像素，與武器清單一致；x2 明確傳 false（C++ 註解）
        let shifted_x = x + 52;
        let res = &*ctx.res;
        let canvas = &mut *ctx.canvas;
        let app = &*ctx.app;
        let line = |canvas: &mut _, y: i32, label: &str, value: i32| {
            res.draw_menu_text(canvas, FontSize::Size1, x, y, &app.get_message(label), true, false);
            res.draw_menu_text(canvas, FontSize::Size1, shifted_x, y, &format!(":{value}"), true, false);
        };
        res.draw_menu_text(canvas, FontSize::Size1, x, y, w.get_name(), true, false);
        y += 14;
        line(canvas, y, "SELECT_WPN_COST", w.cost());
        y += 14;

        if w.uses_ammo() {
            line(canvas, y, "SELECT_WPN_AMMO", w.ammo_capacity());
            y += 14;
        }
        if w.range() > 0 {
            line(canvas, y, "SELECT_WPN_RANGE", w.range());
            y += 14;
        }
        if w.uses_ammo() {
            line(canvas, y, "SELECT_WPN_SHOT", w.ammo_cost());
            y += 14;
        }
        if let Some(cost) = reload_cost {
            line(canvas, y, "SELECT_WPN_RELOAD", cost);
        }
    }

    fn draw_selected_mod_infos(&self, ctx: &mut MenuCtx<'_, GameState>, m: (ModType, ModVersion), x: i32, y: i32) {
        let dg = ctx.res.color_dark_green;
        // 取消鈕的外框
        ctx.canvas.draw_rect(Point2D::new(502, 268), 124, 2, dg);
        ctx.canvas.draw_rect(Point2D::new(502, 292), 124, 2, dg);
        ctx.canvas.draw_rect(Point2D::new(502, 318), 124, 2, dg);

        let Some(md) = ctx.game.ctrl.mods().get_mod(m.0, m.1) else {
            return;
        };
        let res = &*ctx.res;
        res.draw_menu_text(ctx.canvas, FontSize::Size1, x, y, md.get_name(), true, false);
        res.draw_menu_text(ctx.canvas, FontSize::Size1, 504, y + 14, &format!("COST   :{}", md.cost()), true, false);
        res.draw_menu_text(ctx.canvas, FontSize::Size1, 504, y + 28, md.desc(), true, false);
    }

    /// 切換隊員是否出任務；不能讓最後一名出任務的隊員退出。
    fn toggle_agent(&mut self, ctx: &mut MenuCtx<'_, GameState>, n: usize) {
        let agents = ctx.game.ctrl.agents_mut();
        let nactive = (0..SQUAD_MAX_SLOT).filter(|&i| agents.is_squad_slot_active(i)).count();
        if let Some(a) = agents.squad_member_mut(n) {
            if a.is_active() && nactive == 1 {
                return;
            }
            let active = a.is_active();
            a.set_active(!active);
        }
    }

    /// 有隊員出任務才能按「接受」。
    fn update_accept_enabled(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let agents = ctx.game.ctrl.agents();
        let found = (0..SQUAD_MAX_SLOT).any(|i| agents.is_squad_slot_active(i));
        self.set_enabled(self.accept_but_id, found);
    }

    fn handle_click_on_agent_selector(&mut self, ctx: &mut MenuCtx<'_, GameState>, agent_no: usize, button: u8) {
        if button == MOUSE_RIGHT_BUTTON {
            self.toggle_agent(ctx, agent_no);
        } else if self.cur_agent != agent_no {
            self.update_selected_weapon(ctx);
            self.cur_agent = agent_no;
            self.update_agent_name(ctx, agent_no);
        }
    }

    /// 收起清單，顯示購買與取消鈕。
    fn show_mod_weapon_panel(&mut self) {
        self.set_visible(self.purchase_but_id, true);
        self.set_visible(self.cancel_but_id, true);
        if self.tab == Tab::Mods {
            self.set_visible(self.mods_lbox, false);
        } else {
            self.set_visible(self.weapons_lbox, false);
        }
    }

    fn show_item_list(&mut self) {
        self.selected_mod = None;
        self.selected_weap = None;
        self.selected_winstance = None;
        self.set_visible(self.cancel_but_id, false);
        self.set_visible(self.reload_but_id, false);
        self.set_visible(self.purchase_but_id, false);
        self.set_visible(self.sell_but_id, false);

        let (mods, weapons, team) = match self.tab {
            Tab::Mods => (true, false, false),
            Tab::Equips => (false, true, false),
            Tab::Team => (false, false, true),
        };
        self.set_visible(self.mods_lbox, mods);
        self.set_visible(self.weapons_lbox, weapons);
        self.set_visible(self.team_lbox, team);
    }

    /// 換隊員前處理裝備欄中選取的武器：已開放的武器改成購買畫面，否則回到武器清單。
    fn update_selected_weapon(&mut self, ctx: &MenuCtx<'_, GameState>) {
        if self.selected_winstance.is_none() {
            return;
        }
        let Some(class) = self.selected_instance(ctx).map(|wi| wi.get_class().clone()) else {
            // 隊員格是空的（C++ 只檢查隊員，Rust 版的實體以 obj_id 尋找，找不到也走這裡）
            self.tab = Tab::Equips;
            self.show_item_list();
            return;
        };

        // 已研究的武器可以買
        if ctx.game.ctrl.weapon_manager().is_available(&class) {
            self.set_visible(self.sell_but_id, false);
            self.set_visible(self.purchase_but_id, true);
            // 離開自有武器的說明，裝填鈕一律隱藏
            self.set_visible(self.reload_but_id, false);
            self.set_visible(self.cancel_but_id, true);
            self.selected_winstance = None;
        } else {
            self.tab = Tab::Equips;
            self.show_item_list();
        }
    }

    /// 點在哪個隊員格，對應 `handleMouseDown`、`handleMouseUp` 的範圍判斷。
    fn agent_slot_at(point: Point2D) -> Option<usize> {
        if point.x >= 20 && point.x <= 140 {
            let right = point.x >= 82;
            if point.y >= 84 && point.y <= 150 {
                return Some(if right { 1 } else { 0 });
            }
            if point.y >= 162 && point.y <= 228 {
                return Some(if right { 3 } else { 2 });
            }
        }
        None
    }

    /// 點在裝備欄的第幾格（HD：逐列以 `map_y` 判斷，與繪製一致）。
    fn inventory_index_at(point: Point2D) -> Option<usize> {
        if point.x >= 366 && point.x < 366 + 4 * 32 {
            for j in 0..2 {
                let ry = map_y(308 + j * 32);
                if point.y >= ry && point.y < ry + 32 {
                    return Some(((point.x - 366) / 32 + j * 4) as usize);
                }
            }
        }
        None
    }

    fn purchase(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let slots: Vec<usize> = if self.sel_all { (0..SQUAD_MAX_SLOT).collect() } else { vec![self.cur_agent] };
        if let Some(wt) = self.selected_weap {
            let (agents, weapons, counters, session) = ctx.game.ctrl.agents_weapons_counters();
            let Some(class) = weapons.get_weapon(wt).cloned() else {
                return;
            };
            let cost = class.cost();
            for n in slots {
                if let Some(selected) = agents.squad_member_mut(n)
                    && selected.weapons.num_weapons() < MAX_WEAPONS
                    && session.can_afford(cost as u32)
                {
                    session.decrease_money(cost as u32);
                    selected.weapons.add_weapon(WeaponInstance::create_instance(&class, -1, counters));
                }
            }
            self.update_money(ctx);
        } else if let Some((mt, mv)) = self.selected_mod {
            let (agents, mods, session) = ctx.game.ctrl.agents_mods_session();
            let Some(md) = mods.get_mod(mt, mv) else {
                return;
            };
            let cost = md.cost();
            for n in slots {
                if let Some(selected) = agents.squad_member_mut(n)
                    && selected.mods.can_have_mod(Some(md))
                    && session.can_afford(cost as u32)
                {
                    selected.mods.add_mod(Some(md));
                    session.decrease_money(cost as u32);
                }
            }
            self.update_money(ctx);
            self.show_item_list();
        }
    }

    /// 清單框第 `line` 行。
    fn line(action: &ActionDesc) -> Option<u32> {
        match action.ctx {
            ActionCtx::ListLine(l) if l >= 0 => Some(l as u32),
            _ => None,
        }
    }
}

impl Menu<GameState> for SelectMenu {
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
        // 選取框的虛線移動
        if self.timer_selector.update(elapsed) {
            self.dash_offset = (self.dash_offset + 1) % (2 * SEGMENT_SIZE);
        }

        let changed = ctx.game.ctrl.update_time(ctx.app, elapsed);
        // 研究完成事件只有研究選單（顯示中）與任務結算選單會處理（見 GameController::update_time）
        let had_events = !ctx.game.ctrl.events.is_empty();
        ctx.game.ctrl.events.clear();
        if changed {
            self.update_clock(ctx);
        }
        if had_events {
            // 研究完成後可買的武器與改造會變
            self.refresh_models(ctx);
        }
        true
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        self.refresh_models(ctx);
        self.update_clock(ctx);
        self.update_agent_name(ctx, self.cur_agent);

        for i in 0..MAX_AGENT {
            let agents = ctx.game.ctrl.agents();
            let slot = agents.get_squad_slot_for_agent(agents.agent(i).map(|a| a.get_id()));
            if let Some(tl) = self.base.team_list_box_mut(self.team_lbox) {
                tl.set_squad_line(slot, i as i32);
            }
        }
        self.show_item_list();

        self.update_accept_enabled(ctx);
        ctx.res.reset_since_mouse_down();

        self.dash_offset = 0;
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let session = ctx.game.ctrl.session();
        ctx.res.logos.draw(ctx.canvas, Point2D::new(18, 14), session.logo(), session.logo_colour(), true);

        // 隊員圖示與狀態條
        let selectors = [
            (Sprite::MSPR_SELECT_1, Point2D::new(20, 84), Point2D::new(68, 88)),
            (Sprite::MSPR_SELECT_2, Point2D::new(82, 84), Point2D::new(132, 88)),
            (Sprite::MSPR_SELECT_3, Point2D::new(20, 162), Point2D::new(68, 166)),
            (Sprite::MSPR_SELECT_4, Point2D::new(82, 162), Point2D::new(132, 166)),
        ];
        for (slot, (sprite, at, bar)) in selectors.into_iter().enumerate() {
            if let Some(a) = ctx.game.ctrl.agents().squad_member(slot) {
                if a.is_active() {
                    ctx.res.draw_sprite(ctx.canvas, sprite, at.x, at.y, false, true);
                    ctx.canvas.draw_fill_rect(bar, 6, 36, ctx.res.color_white);
                } else {
                    ctx.canvas.draw_fill_rect(bar, 6, 36, ctx.res.color_grey);
                }
            }
        }
        if self.sel_all {
            ctx.res.draw_sprite(ctx.canvas, 77, 20, 152, false, true);
        }

        // 選取隊員的外框
        let sel = match self.cur_agent {
            0 => Some(Point2D::new(20, 84)),
            1 => Some(Point2D::new(82, 84)),
            2 => Some(Point2D::new(20, 162)),
            3 => Some(Point2D::new(82, 162)),
            _ => None,
        };
        if let Some(p) = sel {
            self.draw_agent_selector(ctx, p);
        }

        if let Some(wt) = self.selected_weap {
            self.draw_selected_weapon_infos(ctx, wt, 504, 194);
        } else if let Some(m) = self.selected_mod {
            self.draw_selected_mod_infos(ctx, m, 504, 108);
        }

        self.draw_agent(ctx);
    }

    fn handle_leave(&mut self, _ctx: &mut MenuCtx<'_, GameState>) {
        // 其餘狀態在顯示時由 show_item_list 重設
        self.tab = Tab::Equips;
        self.cur_agent = 0;
        self.sel_all = false;
        self.weapon_dragged = None;
    }

    fn handle_mouse_motion(&mut self, _ctx: &mut MenuCtx<'_, GameState>, point: Point2D, _state: u32) {
        if self.weapon_dragged.is_some() {
            self.weapon_pos = point;
        }
    }

    fn handle_mouse_up(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, button: u8) {
        // 右鍵拖曳武器結束
        if button != MOUSE_RIGHT_BUTTON {
            return;
        }
        if ctx.game.ctrl.agents().squad_member(self.cur_agent).is_none() {
            self.weapon_dragged = None;
        }
        let Some(dragged) = self.weapon_dragged.take() else {
            return;
        };
        let cur = self.cur_agent;
        let target = Self::agent_slot_at(point);
        let agents = ctx.game.ctrl.agents_mut();
        let receiver_ok = target
            .filter(|&t| t != cur)
            .and_then(|t| agents.squad_member(t))
            .is_some_and(|r| r.weapons.num_weapons() < MAX_WEAPONS);

        let Some(wi) = agents.squad_member_mut(cur).and_then(|a| a.weapons.remove_weapon(dragged)) else {
            return;
        };
        if let (true, Some(t)) = (receiver_ok, target) {
            if let Some(r) = agents.squad_member_mut(t) {
                r.weapons.add_weapon(wi);
            }
            self.selected_weap = None;
            self.selected_winstance = None;
        } else if let Some(a) = agents.squad_member_mut(cur) {
            // 放回原隊員：武器移到裝備欄最後
            a.weapons.add_weapon(wi);
        }
        self.show_item_list();
    }

    fn handle_mouse_down(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, button: u8) -> bool {
        if point.x >= 20 && point.x <= 140 {
            if point.y >= 84 && point.y <= 150 {
                let slot = if point.x >= 82 { 1 } else { 0 };
                self.handle_click_on_agent_selector(ctx, slot, button);
            }
            if point.y > 150 && point.y < 162 {
                self.sel_all = !self.sel_all;
            }
            if point.y >= 162 && point.y <= 228 {
                let slot = if point.x >= 82 { 3 } else { 2 };
                self.handle_click_on_agent_selector(ctx, slot, button);
            }
        }

        // 是否點到目前隊員裝備欄中的武器
        let Some(selected) = ctx.game.ctrl.agents().squad_member(self.cur_agent) else {
            return false;
        };
        let Some(new_id) = Self::inventory_index_at(point) else {
            return false;
        };
        let Some(wi) = selected.weapons.weapon(new_id) else {
            return false;
        };
        let (obj_id, class, needs_reloading) = (wi.obj_id, wi.get_class().clone(), wi.needs_reloading());

        // 1. 選回「裝備」分頁
        self.tab = Tab::Equips;
        self.selected_mod = None;
        self.base.select_toggle_action(self.equip_but_id);
        // 2. 右鍵開始拖曳
        if button == MOUSE_RIGHT_BUTTON {
            self.weapon_dragged = Some(obj_id);
            self.weapon_pos = point;
        }

        // 選到不同的武器才更新
        if self.selected_winstance != Some(obj_id) {
            self.selected_winstance = Some(obj_id);
            self.selected_weap = Some(class.get_type());
            // 3. 未研究的武器不能裝填。中文版：已開放的武器一律顯示裝填鈕，彈藥滿時變灰（C++ 註解）
            let reload_avail = ctx.game.ctrl.weapon_manager().is_available(&class);
            self.set_visible(self.reload_but_id, reload_avail);
            self.set_enabled(self.reload_but_id, needs_reloading);

            // 4. 購買鈕換成販賣鈕
            self.set_visible(self.purchase_but_id, false);
            self.set_visible(self.cancel_but_id, true);
            self.set_visible(self.sell_but_id, true);
            self.set_visible(self.team_lbox, false);
            self.set_visible(self.mods_lbox, false);
            self.set_visible(self.weapons_lbox, false);
        }
        false
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        let id = action.id;
        if id == self.team_but_id {
            self.tab = Tab::Team;
            self.show_item_list();
        } else if id == self.mods_but_id {
            self.tab = Tab::Mods;
            self.show_item_list();
        } else if id == self.equip_but_id {
            self.tab = Tab::Equips;
            self.show_item_list();
        } else if id == self.team_lbox {
            // 冷凍艙中選到的幹員
            let Some(line) = Self::line(action) else {
                return;
            };
            let agents = ctx.game.ctrl.agents();
            let Some(new_agent) = agents.get_agents().get_element(line).ok().flatten() else {
                return;
            };
            // 已在小隊裡就不做事
            let found = (0..SQUAD_MAX_SLOT).any(|j| agents.squad_member_id(j) == Some(new_agent));
            if !found {
                ctx.game.ctrl.agents_mut().set_squad_member(self.cur_agent, Some(new_agent));
                self.update_agent_name(ctx, self.cur_agent);
                if let Some(tl) = self.base.team_list_box_mut(self.team_lbox) {
                    tl.set_squad_line(self.cur_agent, line as i32);
                }
                self.update_accept_enabled(ctx);
            }
        } else if id == self.mods_lbox {
            let model = ctx.game.ctrl.mods().get_available_mods();
            self.selected_mod =
                Self::line(action).and_then(|l| model.get_element(l).ok()).map(|e| (e.mod_type, e.version));
            self.show_mod_weapon_panel();
        } else if id == self.weapons_lbox {
            let model = ctx.game.ctrl.weapon_manager().get_available_weapons();
            self.selected_weap = Self::line(action).and_then(|l| model.get_element(l).ok()).map(|e| e.weapon_type);
            self.show_mod_weapon_panel();
        } else if id == self.cancel_but_id {
            self.show_item_list();
        } else if id == self.reload_but_id {
            let Some(obj_id) = self.selected_winstance else {
                return;
            };
            let cur = self.cur_agent;
            let ctrl = &mut ctx.game.ctrl;
            let Some(cost) = ctrl
                .agents()
                .squad_member(cur)
                .and_then(|a| a.weapons.weapons().iter().find(|w| w.obj_id == obj_id))
                .map(|wi| wi.get_class().calculate_reloading_cost(wi.ammo_remaining()))
            else {
                return;
            };
            if ctrl.session().can_afford(cost as u32) {
                ctrl.session_mut().decrease_money(cost as u32);
                if let Some(a) = ctrl.agents_mut().squad_member_mut(cur)
                    && let Some(pos) = a.weapons.weapons().iter().position(|w| w.obj_id == obj_id)
                    && let Some(wi) = a.weapons.weapon_mut(pos)
                {
                    wi.reload();
                }
                // 已裝滿：按鈕留著但變灰（中文版）
                self.set_enabled(self.reload_but_id, false);
                self.update_money(ctx);
            }
        } else if id == self.purchase_but_id {
            self.purchase(ctx);
        } else if id == self.sell_but_id
            && let Some(obj_id) = self.selected_winstance
        {
            let cur = self.cur_agent;
            let ctrl = &mut ctx.game.ctrl;
            let removed = ctrl.agents_mut().squad_member_mut(cur).and_then(|a| a.weapons.remove_weapon(obj_id));
            if let Some(wi) = removed {
                ctrl.session_mut().increase_money(wi.get_class().cost() as u32);
            }
            self.update_money(ctx);
            self.show_item_list();
        }
    }
}

impl SelectMenu {
    /// 觸控快照（設計文件 5.2、9.7 節）：研究、隊伍、強化、裝備是代點鈕；四個幹員格長按是右鍵；
    /// 全員套用條是副手側的代點鈕；裝備欄八格長按後拖曳是右鍵拖曳。矩形照 `handle_mouse_down` 與
    /// `inventory_index_at` 的判定（幹員格不經 `map_y`，裝備欄經 `map_y`，同引擎）。
    pub(crate) fn touch_extras(&self, snap: &mut fs_touch::TouchSnapshot) {
        use fs_engine::menus::widget::ActionWidget;
        use fs_touch::{Rect, TouchZone, ZoneFlags, ZoneKind};
        let research = self.base.actions().iter().find_map(|a| match a {
            ActionWidget::Option(o) if o.to() == MENU_ID_RESEARCH => Some(o.id()),
            _ => None,
        });
        for id in research.into_iter().chain([self.team_but_id, self.mods_but_id, self.equip_but_id]) {
            crate::touch::flag_zone(snap, id, ZoneFlags::PROMOTE);
        }
        let base_id = crate::touch::EXTRA_ZONE_ID_BASE;
        let slots = [
            Rect::new(20, 84, 62, 67),
            Rect::new(82, 84, 59, 67),
            Rect::new(20, 162, 62, 67),
            Rect::new(82, 162, 59, 67),
        ];
        for (i, rect) in slots.into_iter().enumerate() {
            snap.zones.push(TouchZone {
                id: base_id + i as u32,
                rect,
                kind: ZoneKind::AgentSlot(i as u8),
                flags: ZoneFlags::RIGHT_CLICK,
                label: None,
            });
        }
        snap.zones.push(TouchZone {
            id: base_id + 4,
            rect: Rect::new(20, 151, 121, 11),
            kind: ZoneKind::Button,
            flags: ZoneFlags::PROMOTE | ZoneFlags::OFF_HAND,
            label: Some(crate::touch::extra_label(snap.lang, crate::touch::ExtraLabel::ApplyAll)),
        });
        for i in 0..8 {
            snap.zones.push(TouchZone {
                id: base_id + 8 + i as u32,
                rect: Rect::new(366 + 32 * (i % 4), map_y(308 + 32 * (i / 4)), 32, 32),
                kind: ZoneKind::WeaponCell(i as u8),
                flags: ZoneFlags::RIGHT_DRAG,
                label: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_slot_hit_test() {
        assert_eq!(SelectMenu::agent_slot_at(Point2D::new(20, 84)), Some(0));
        assert_eq!(SelectMenu::agent_slot_at(Point2D::new(82, 150)), Some(1));
        assert_eq!(SelectMenu::agent_slot_at(Point2D::new(81, 162)), Some(2));
        assert_eq!(SelectMenu::agent_slot_at(Point2D::new(140, 228)), Some(3));
        assert_eq!(SelectMenu::agent_slot_at(Point2D::new(100, 155)), None);
        assert_eq!(SelectMenu::agent_slot_at(Point2D::new(141, 100)), None);
    }

    #[test]
    fn inventory_hit_test_uses_map_y() {
        // 測試行程沒有設定顯示設定檔，預設為 HdCrisp（480 高）
        let row0 = map_y(308);
        let row1 = map_y(340);
        assert_eq!(SelectMenu::inventory_index_at(Point2D::new(366, row0)), Some(0));
        assert_eq!(SelectMenu::inventory_index_at(Point2D::new(366 + 3 * 32 + 31, row0 + 31)), Some(3));
        assert_eq!(SelectMenu::inventory_index_at(Point2D::new(366 + 32, row1)), Some(5));
        assert_eq!(SelectMenu::inventory_index_at(Point2D::new(365, row0)), None);
        assert_eq!(SelectMenu::inventory_index_at(Point2D::new(366 + 4 * 32, row0)), None);
    }
}
