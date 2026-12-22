// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/briefmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/briefmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務簡報：分頁顯示已購買的情報、購買情報與小地圖強化、可捲動的小地圖。
//!
//! HD 設定檔的改動照 HD 分支（`3370af7`）：小地圖位置、簡報文字的 y 與小地圖的點擊範圍都經過 [`map_y`]，
//! 小地圖內四個捲動區是固定大小方框內的偏移。
//!
//! 與 C++ 的差異：
//!
//! - 簡報由 [`GameController::load_briefing`](crate::core::game_controller::GameController::load_briefing) 回傳，
//!   選單持有到 `handle_leave`；C++ 以 `new`／`delete` 管理同一個物件。
//! - `updateTime` 推出的研究完成事件，C++ 在簡報畫面沒有監聽者；Rust 版取出丟棄（同地圖選單）。

use fs_engine::common::{Lang, Point2D, map_y};
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::gfx::sprite::Sprite;
use fs_engine::io::keys::KeyCode;
use fs_engine::menus::menu::{CursorType, MENU_ID_NO_MENU, MOUSE_LEFT_BUTTON};
use fs_engine::menus::{ActionDesc, FormatArg, Menu, MenuBase, MenuCtx, WidgetId};
use fs_kernel::model::mission_briefing::MissionBriefing;

use crate::app::GameState;
use crate::menus::game_menu_id::{MENU_ID_BRIEF, MENU_ID_MAIN, MENU_ID_MAP, MENU_ID_SELECT};
use crate::menus::minimap_renderer::{BriefMinimapRenderer, Zoom};

/// 小地圖在原版 640×400 版面上的左上角。
pub const MINI_MAP_SCREEN_POS: Point2D = Point2D::new(504, 220);
pub const MINI_MAP_WIDTH: i32 = 120;
pub const MINI_MAP_HEIGHT: i32 = 120;
/// 一頁的行數。CJK 簡報以兩倍大小（24px）繪製，比拉丁原版少（C++ 註解）。
pub const MAX_LINE_PER_PAGE: i32 = 10;
/// 簡報文字一行的寬度上限（像素）。
const LINE_WIDTH_LIMIT: i32 = 470;

/// 對應 C++ `BriefMenu`。
pub struct BriefMenu {
    base: MenuBase,
    /// 顯示的第一行在簡報中的行號。
    start_line: i32,
    /// 目前顯示的行，對應 `a_page_`。
    a_page: Vec<String>,
    txt_time_id: WidgetId,
    txt_money_id: WidgetId,
    txt_info_id: WidgetId,
    txt_enh_id: WidgetId,
    infos_but_id: WidgetId,
    enh_but_id: WidgetId,
    next_but_id: WidgetId,
    prev_but_id: WidgetId,
    /// 目前任務的簡報，對應 `p_briefing_`。
    briefing: Option<MissionBriefing>,
    /// 畫小地圖。
    mm_renderer: BriefMinimapRenderer,
}

impl BriefMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> BriefMenu {
        let mut base = MenuBase::new(MENU_ID_BRIEF, MENU_ID_MAP, true);
        base.cursor_on_show = CursorType::MenuCursor;
        let env = ctx.env();

        base.add_static_width(&env, 85, 35, 545, "#BRIEF_TITLE", FontSize::Size4, false);
        let txt_time_id = base.add_static(&env, 500, 9, "", FontSize::Size2, true); // 時間

        // 簡報的翻頁按鈕
        let next_but_id =
            base.add_image_option(&env, 461, 316, Sprite::MSPR_RIGHT_ARROW2_D, Sprite::MSPR_RIGHT_ARROW2_L, true);
        base.register_hot_key(KeyCode::Right, next_but_id);
        let prev_but_id =
            base.add_image_option(&env, 427, 316, Sprite::MSPR_LEFT_ARROW2_D, Sprite::MSPR_LEFT_ARROW2_L, true);
        base.register_hot_key(KeyCode::Left, prev_but_id);

        // 接受
        base.add_option(&env, 17, 347, 128, 25, "#MENU_ACC_BUT", FontSize::Size2, MENU_ID_SELECT);
        // 地圖
        base.add_option(&env, 148, 347, 99, 25, "#BRIEF_MAP", FontSize::Size2, MENU_ID_MAP);
        // 主選單
        base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        // 金錢
        let txt_money_id = base.add_static_width(&env, 500, 87, 127, "0", FontSize::Size2, true);
        // 情報
        let infos_but_id = base.add_option(&env, 500, 118, 127, 10, "#BRIEF_INFO", FontSize::Size2, MENU_ID_NO_MENU);
        let txt_info_id = base.add_static_width(&env, 500, 140, 127, "0", FontSize::Size2, true);
        // 強化
        let enh_but_id = base.add_option(&env, 500, 169, 127, 10, "#BRIEF_ENH", FontSize::Size2, MENU_ID_NO_MENU);
        let txt_enh_id = base.add_static_width(&env, 500, 195, 127, "0", FontSize::Size2, true);

        BriefMenu {
            base,
            start_line: 0,
            a_page: vec![String::new(); MAX_LINE_PER_PAGE as usize],
            txt_time_id,
            txt_money_id,
            txt_info_id,
            txt_enh_id,
            infos_but_id,
            enh_but_id,
            next_but_id,
            prev_but_id,
            briefing: None,
            // HD：kMiniMapScreenPos 是原版 640×400 的座標，其他 widget 都經 mapY 重新定位，
            // 小地圖沒有的話在 480 高的畫布上偏上約 44px，壓到「增強」按鈕（C++ 註解）
            mm_renderer: BriefMinimapRenderer::new(Point2D::new(MINI_MAP_SCREEN_POS.x, map_y(MINI_MAP_SCREEN_POS.y))),
        }
    }

    /// 目前顯示的行。
    pub fn page(&self) -> &[String] {
        &self.a_page
    }

    pub fn start_line(&self) -> i32 {
        self.start_line
    }

    pub fn briefing(&self) -> Option<&MissionBriefing> {
        self.briefing.as_ref()
    }

    pub fn minimap_renderer(&self) -> &BriefMinimapRenderer {
        &self.mm_renderer
    }

    /// 按鈕的 id：情報、強化、下一頁、上一頁。
    pub fn button_ids(&self) -> [WidgetId; 4] {
        [self.infos_but_id, self.enh_but_id, self.next_but_id, self.prev_but_id]
    }

    /// 文字的 id：金錢、情報價格、強化價格。
    pub fn text_ids(&self) -> [WidgetId; 3] {
        [self.txt_money_id, self.txt_info_id, self.txt_enh_id]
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

    /// `setTextFormated("%d", v)`。
    fn set_static_int(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, v: i32) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text_formated(&env, "%d", &[FormatArg::Int(i64::from(v))]);
        }
    }

    /// 更新時間與金錢，對應 `updateClock`。C++ 以 `%d` 印 `uint32_t` 的金錢。
    fn update_clock(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let t = ctx.game.ctrl.session().current_time().get_time_as_str();
        self.set_static(ctx, self.txt_time_id, &t);
        let money = ctx.game.ctrl.session().money();
        self.set_static_int(ctx, self.txt_money_id, money as i32);
    }

    /// 已購買的強化等級對應的小地圖縮放，對應 `toZoomLevel`。
    pub fn to_zoom_level(enh_lvl: u8) -> Zoom {
        match enh_lvl {
            0 => Zoom::X4,
            1 => Zoom::X3,
            2 => Zoom::X2,
            _ => Zoom::X1,
        }
    }

    /// 畫目前這頁，對應 `render_briefing_text`。HD 下 y 經 `mapY`。
    fn render_briefing_text(&self, ctx: &mut MenuCtx<'_, GameState>) {
        for (i, line) in self.a_page.iter().enumerate() {
            ctx.res.draw_menu_text(ctx.canvas, FontSize::Size2, 24, map_y(88 + i as i32 * 24), line, true, true);
        }
    }

    /// 從 `brief` 讀一個字，放得下就加到 `line`。這一行完成時回傳 true。對應 `read_next_word`，規則見 [`next_word`]。
    fn read_next_word(ctx: &MenuCtx<'_, GameState>, brief: &mut String, line: &mut String) -> bool {
        let kinsoku = matches!(ctx.app.curr_language(), Lang::Japanese | Lang::ChineseSc);
        next_word(|s| ctx.res.menu_text_width(FontSize::Size2, s, true), brief, line, kinsoku)
    }

    /// 依目前的起始行重算這頁要顯示的行，並更新翻頁按鈕。對應 `update_briefing_text`。
    fn update_briefing_text(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let mut line_count = 0;

        // 先清空
        for l in self.a_page.iter_mut() {
            l.clear();
        }

        let info_level = ctx.game.ctrl.session().selected_block().info_level;
        if let Some(briefing) = self.briefing.as_ref() {
            for lvl in 0..=info_level {
                let mut brief = briefing.briefing(lvl).to_string();
                let mut line = String::new();

                while !brief.is_empty() && line_count <= self.start_line + MAX_LINE_PER_PAGE {
                    if Self::read_next_word(ctx, &mut brief, &mut line) {
                        // 每頁的第一行不能是空的
                        if line_count % MAX_LINE_PER_PAGE == 0 && line.is_empty() {
                            continue;
                        }
                        if line_count >= self.start_line && line_count < self.start_line + MAX_LINE_PER_PAGE {
                            self.a_page[(line_count - self.start_line) as usize] = line.clone();
                        }
                        line_count += 1;
                        line.clear();
                    }
                }
            }
        }

        // 不在第一頁時才顯示「上一頁」
        self.set_visible(self.prev_but_id, self.start_line != 0);
        // 後面還有行時才顯示「下一頁」
        self.set_visible(self.next_but_id, line_count >= self.start_line + MAX_LINE_PER_PAGE);
    }

    /// 購買下一級情報，對應 `handleAction` 的情報按鈕。
    fn buy_info(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let Some(briefing) = self.briefing.take() else { return };
        let nb_infos = briefing.nb_infos();
        let lvl = ctx.game.ctrl.session().selected_block().info_level;
        if i32::from(lvl) < nb_infos {
            // C++ 把 int 的價格傳給 uint32_t 參數
            let session = ctx.game.ctrl.session_mut();
            session.decrease_money(briefing.info_cost(i32::from(lvl)) as u32);
            session.selected_block_mut().info_level += 1;
            let new_lvl = i32::from(session.selected_block().info_level);

            let money = ctx.game.ctrl.session().money();
            self.set_static_int(ctx, self.txt_money_id, money as i32);
            if new_lvl < nb_infos {
                self.set_static_int(ctx, self.txt_info_id, briefing.info_cost(new_lvl));
            } else {
                self.set_enabled(self.infos_but_id, false);
                self.set_static(ctx, self.txt_info_id, "");
            }
            self.briefing = Some(briefing);
            self.update_briefing_text(ctx);
        } else {
            self.briefing = Some(briefing);
        }
    }

    /// 購買下一級小地圖強化，對應 `handleAction` 的強化按鈕。
    fn buy_enhancement(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        // 暫時取出簡報，才能同時改小工具
        let Some(briefing) = self.briefing.take() else { return };
        let nb_enhts = briefing.nb_enhts();
        let lvl = ctx.game.ctrl.session().selected_block().enhance_level;
        if i32::from(lvl) < nb_enhts {
            let session = ctx.game.ctrl.session_mut();
            session.decrease_money(briefing.enhance_cost(i32::from(lvl)) as u32);
            session.selected_block_mut().enhance_level += 1;
            let new_lvl = i32::from(session.selected_block().enhance_level);
            // 小地圖縮小一級（顯示更多 tile）
            self.mm_renderer.zoom_out(&briefing);
            if new_lvl == nb_enhts {
                self.mm_renderer.set_draw_enemies(true);
                self.set_enabled(self.enh_but_id, false);
            }

            let money = ctx.game.ctrl.session().money();
            self.set_static_int(ctx, self.txt_money_id, money as i32);
            if new_lvl < nb_enhts {
                self.set_static_int(ctx, self.txt_enh_id, briefing.enhance_cost(new_lvl));
            } else {
                self.set_static(ctx, self.txt_enh_id, "");
            }
        }
        self.briefing = Some(briefing);
    }
}

impl Menu<GameState> for BriefMenu {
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
        // 研究完成事件只有研究選單（顯示中）與任務結算選單會處理（見 GameController::update_time）
        ctx.game.ctrl.events.clear();
        if changed {
            self.update_clock(ctx);
        }
        self.mm_renderer.handle_tick(elapsed);
        true
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        // 目前任務
        let cur_miss = ctx.game.ctrl.session().selected_block().mis_id;

        // 讀簡報
        self.briefing = ctx.game.ctrl.load_briefing(ctx.app, cur_miss);
        let Some(briefing) = self.briefing.as_ref() else {
            // 讀不到就離開
            return false;
        };
        let (nb_infos, nb_enhts) = (briefing.nb_infos(), briefing.nb_enhts());

        self.start_line = 0;
        self.set_visible(self.prev_but_id, false);
        self.set_visible(self.next_but_id, false);
        self.update_briefing_text(ctx);

        // 以目前任務重設小地圖
        let block = ctx.game.ctrl.session().selected_block();
        let (enh_lvl, info_lvl) = (block.enhance_level, block.info_level);
        let zoom = Self::to_zoom_level(enh_lvl);
        let draw_enemies = i32::from(enh_lvl) == nb_enhts;
        if let Some(b) = self.briefing.as_ref() {
            self.mm_renderer.init(b, zoom, draw_enemies);
        }

        self.update_clock(ctx);

        // 情報的價格
        if i32::from(info_lvl) < nb_infos {
            let cost = self.briefing.as_ref().map_or(0, |b| b.info_cost(i32::from(info_lvl)));
            self.set_static_int(ctx, self.txt_info_id, cost);
            self.set_enabled(self.infos_but_id, true);
        } else {
            self.set_static(ctx, self.txt_info_id, "");
            self.set_enabled(self.infos_but_id, false);
        }

        // 強化的價格
        if i32::from(enh_lvl) < nb_enhts {
            let cost = self.briefing.as_ref().map_or(0, |b| b.enhance_cost(i32::from(enh_lvl)));
            self.set_static_int(ctx, self.txt_enh_id, cost);
            self.set_enabled(self.enh_but_id, true);
        } else {
            self.set_static(ctx, self.txt_enh_id, "");
            self.set_enabled(self.enh_but_id, false);
        }
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let session = ctx.game.ctrl.session();
        ctx.res.logos.draw(ctx.canvas, Point2D::new(18, 14), session.logo(), session.logo_colour(), true);

        // 簡報文字
        self.render_briefing_text(ctx);

        // 小地圖
        if let Some(b) = self.briefing.as_ref() {
            self.mm_renderer.render(ctx.canvas, b, ctx.res.menu_palette());
        }
    }

    fn handle_leave(&mut self, _ctx: &mut MenuCtx<'_, GameState>) {
        self.briefing = None;
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        if action.id == self.infos_but_id {
            // 購買情報
            self.buy_info(ctx);
        }

        if action.id == self.enh_but_id {
            // 購買小地圖強化
            self.buy_enhancement(ctx);
        }

        if action.id == self.next_but_id {
            // 下一頁
            self.start_line += MAX_LINE_PER_PAGE;
            self.update_briefing_text(ctx);
        }

        if action.id == self.prev_but_id {
            // 上一頁
            self.start_line -= MAX_LINE_PER_PAGE;
            self.update_briefing_text(ctx);
        }
    }

    /// 左鍵點小地圖時往對應方向捲動並吃掉事件。HD 下點擊範圍的上緣經 `mapY`，與繪製位置一致。
    fn handle_mouse_down(&mut self, _ctx: &mut MenuCtx<'_, GameState>, point: Point2D, button: u8) -> bool {
        // 滑鼠座標是 480 高畫布的座標，所以小地圖的點擊範圍用映射後的上緣；四個捲動區是方框內的偏移（C++ 註解）
        let mm_y = map_y(MINI_MAP_SCREEN_POS.y);
        let mmx = MINI_MAP_SCREEN_POS.x;
        if button == MOUSE_LEFT_BUTTON
            && point.x >= mmx
            && point.x < mmx + MINI_MAP_WIDTH
            && point.y >= mm_y
            && point.y < mm_y + MINI_MAP_HEIGHT
        {
            let Some(b) = self.briefing.as_ref() else { return true };
            if point.x >= mmx && point.x < 544 {
                self.mm_renderer.scroll_left();
            } else if (584..624).contains(&point.x) {
                self.mm_renderer.scroll_right(b);
            }

            if point.y >= mm_y && point.y < mm_y + 40 {
                self.mm_renderer.scroll_up();
            } else if point.y >= mm_y + 80 && point.y < mm_y + 120 {
                self.mm_renderer.scroll_down(b);
            }
            return true;
        }
        false
    }
}

impl BriefMenu {
    /// 觸控快照：情報與增強是代點鈕；內文區可左右滑動翻頁；小地圖四個捲動區可按住重複（設計文件 5.2 節）。
    /// 翻頁的左右鍵指向箭頭圖示鈕，沒有文字，快捷鈕的標籤另給。
    /// 捲動區照 `handle_mouse_down` 的判定：左 40、右 40、上 40、下 40 像素。
    pub(crate) fn touch_extras(&self, snap: &mut fs_touch::TouchSnapshot) {
        use fs_touch::{Rect, TouchZone, ZoneFlags, ZoneKind};
        for id in [self.infos_but_id, self.enh_but_id] {
            crate::touch::flag_zone(snap, id, ZoneFlags::PROMOTE);
        }
        let lang = snap.lang;
        for hk in &mut snap.hotkeys {
            match hk.key {
                KeyCode::Left => hk.label = crate::touch::extra_label(lang, crate::touch::ExtraLabel::PrevPage),
                KeyCode::Right => hk.label = crate::touch::extra_label(lang, crate::touch::ExtraLabel::NextPage),
                _ => {}
            }
        }
        let base_id = crate::touch::EXTRA_ZONE_ID_BASE;
        let text_top = map_y(88);
        let text = Rect::new(24, text_top, LINE_WIDTH_LIMIT, map_y(88 + MAX_LINE_PER_PAGE * 24) - text_top);
        snap.zones.push(TouchZone {
            id: base_id,
            rect: text,
            kind: ZoneKind::PageText,
            flags: ZoneFlags::NO_SNAP,
            label: None,
        });
        let mm_y = map_y(MINI_MAP_SCREEN_POS.y);
        let mmx = MINI_MAP_SCREEN_POS.x;
        let scroll = [
            Rect::new(mmx, mm_y, 40, MINI_MAP_HEIGHT),
            Rect::new(584, mm_y, 40, MINI_MAP_HEIGHT),
            Rect::new(mmx, mm_y, MINI_MAP_WIDTH, 40),
            Rect::new(mmx, mm_y + 80, MINI_MAP_WIDTH, 40),
        ];
        for (i, rect) in scroll.into_iter().enumerate() {
            snap.zones.push(TouchZone {
                id: base_id + 1 + i as u32,
                rect,
                kind: ZoneKind::Raw,
                flags: ZoneFlags::REPEAT,
                label: None,
            });
        }
    }
}

/// 不落在行首的字：句讀、括弧收尾、長音、小假名。
const NO_LINE_START: &str = "、。，．：；！？）」』】》〉・ー…％ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ々";
/// 不落在行尾的字：括弧開頭。
const NO_LINE_END: &str = "（「『【《〈";

/// 避頭尾：把 `line` 尾端的字移到下一行，直到下一行（`rest`）的行首與這一行的行尾都合規則。最多移三個字，
/// 至少留一個字，避不開就維持原狀。回傳移走的位元組數。
fn kinsoku_pull(line: &mut String, rest: &str) -> usize {
    let Some(mut first) = rest.chars().next() else { return 0 };
    let mut keep = line.len();
    for (n, (i, c)) in line.char_indices().rev().enumerate() {
        if !NO_LINE_START.contains(first) && !NO_LINE_END.contains(c) {
            let pulled = line.len() - keep;
            line.truncate(keep);
            return pulled;
        }
        if n == 3 || i == 0 {
            break;
        }
        (first, keep) = (c, i);
    }
    0
}

/// 從 `brief` 讀一個字（到空白、換行或文字結尾為止），放得下就加到 `line`。這一行完成時回傳 true。
/// `width` 量一行字的寬度（畫布像素）。對應 C++ `BriefMenu::read_next_word`。
///
/// 中日文沒有空白，一整段硬換行的文字就是一個「字」；行是空的而這個字仍然太寬時，
/// 在 UTF-8 字元邊界截斷到寬度上限內，保證至少讀掉一個字元（C++ 的 CJK 修正）。所以漢字、假名、全形標點
/// 都可以在任何字元之間換行。C++ 沒有避頭尾（禁則），繁中照它；`kinsoku` 為真時（日文、簡中，Rust 自有的語言）
/// 套用 [`kinsoku_pull`]。
fn next_word(width: impl Fn(&str) -> i32, brief: &mut String, line: &mut String, kinsoku: bool) -> bool {
    let bytes = brief.as_bytes();
    let mut new_line = line.clone();
    let mut idx = 0usize;
    let mut last_char;

    // 讀到分隔字元為止。分隔字元都是 ASCII，所以 idx 一定落在字元邊界
    loop {
        last_char = bytes[idx];
        idx += 1;
        if !(idx < bytes.len() && last_char != b' ' && last_char != b'\n') {
            break;
        }
    }
    // C++ 逐位元組 push_back 換行以外的字元；換行只會是最後一個
    let word = &brief[..idx];
    new_line.push_str(word.strip_suffix('\n').unwrap_or(word));

    if width(&new_line) > LINE_WIDTH_LIMIT {
        // 結尾的空白讓量到的寬度變大；去掉再量一次
        if last_char == b' ' {
            new_line.pop();
        }
        if width(&new_line) > LINE_WIDTH_LIMIT {
            // 還是太寬：這一行已經有字就先換行，這個字留到下一行
            if !line.is_empty() {
                return true;
            }
            // 行是空的，這個字仍然太寬
            let mut fitted = String::new();
            let mut consumed = 0usize;
            for ch in brief.chars() {
                if ch == ' ' || ch == '\n' {
                    break;
                }
                let mut probe = fitted.clone();
                probe.push(ch);
                if !fitted.is_empty() && width(&probe) > LINE_WIDTH_LIMIT {
                    break;
                }
                fitted = probe;
                consumed += ch.len_utf8();
            }
            if consumed == 0 {
                // 保證前進。C++ 讀掉一個位元組；這裡的第一個字元一定是分隔字元（ASCII）
                consumed = 1;
            }
            if kinsoku {
                consumed -= kinsoku_pull(&mut fitted, &brief[consumed..]);
            }
            *line = fitted;
            brief.drain(..consumed);
            return true;
        }
        // 去掉結尾空白後放得下，照常加入
    }

    // 還沒到上限，把字加到這一行
    *line = new_line;
    // 移除讀過的部分
    brief.drain(..idx);

    // 文字結尾或換行：這一行完成
    brief.is_empty() || last_char == b'\n'
}

#[cfg(test)]
mod wrap_tests {
    use super::{LINE_WIDTH_LIMIT, next_word};

    /// 選單字型的寬度近似：ASCII 8 像素，其他 16 像素。
    fn width(s: &str) -> i32 {
        s.chars().map(|c| if c.is_ascii() { 8 } else { 16 }).sum()
    }

    fn wrap(text: &str) -> Vec<String> {
        wrap_with(text, false)
    }

    fn wrap_with(text: &str, kinsoku: bool) -> Vec<String> {
        let mut brief = text.to_owned();
        let (mut lines, mut line) = (Vec::new(), String::new());
        while !brief.is_empty() {
            if next_word(width, &mut brief, &mut line, kinsoku) {
                lines.push(std::mem::take(&mut line));
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// 日文的假名、漢字與全形標點之間都可以換行，每行不超過上限；沒有避頭尾，標點可以落在行首。
    #[test]
    fn kana_and_full_width_punctuation_break_anywhere() {
        let per_line = (LINE_WIDTH_LIMIT / 16) as usize;
        let text: String = "シンジケートの本部は、ヨーロッパの都市を支配している。".repeat(3);
        let lines = wrap(&text);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| width(l) <= LINE_WIDTH_LIMIT), "{lines:?}");
        assert!(lines[..lines.len() - 1].iter().all(|l| l.chars().count() == per_line), "{lines:?}");
        assert_eq!(lines.concat(), text, "沒有丟字");
        // 一行剛好排滿，下一個字是「、」：標點落在第二行行首
        let text = format!("{}、あいう", "あ".repeat(per_line));
        assert_eq!(wrap(&text), vec!["あ".repeat(per_line), "、あいう".to_owned()]);
    }

    /// 日文與簡中避頭尾：句讀、括弧收尾、長音與小假名不落在行首，連同前一個字移到下一行；括弧開頭不落在行尾。
    #[test]
    fn kinsoku_keeps_punctuation_off_line_starts() {
        let n = (LINE_WIDTH_LIMIT / 16) as usize;
        for (tail, next) in [("、い", "あ、い"), ("。」い", "あ。」い"), ("ー", "あー"), ("っ", "あっ")]
        {
            let text = format!("{}{tail}", "あ".repeat(n));
            assert_eq!(wrap_with(&text, true), vec!["あ".repeat(n - 1), next.to_owned()]);
        }
        let text = format!("{}「い」", "あ".repeat(n - 1));
        assert_eq!(wrap_with(&text, true), vec!["あ".repeat(n - 1), "「い」".to_owned()]);
        // 整行都是標點也要前進、不丟字
        let text = "。".repeat(3 * n);
        assert_eq!(wrap_with(&text, true).concat(), text);
    }

    /// 簡體中文同繁體：整段沒有空白時逐字換行；英文單字之間照空白換行。
    #[test]
    fn chinese_and_ascii_words() {
        let text = "辛迪加".repeat(20);
        let lines = wrap(&text);
        assert!(lines.iter().all(|l| width(l) <= LINE_WIDTH_LIMIT));
        assert_eq!(lines.concat(), text);
        let lines = wrap(&"WORD ".repeat(30));
        assert!(lines.iter().all(|l| width(l.trim_end()) <= LINE_WIDTH_LIMIT && !l.starts_with(' ')), "{lines:?}");
    }
}
