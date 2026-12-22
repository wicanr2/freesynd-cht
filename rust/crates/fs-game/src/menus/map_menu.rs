// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/mapmenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/mapmenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 世界地圖：50 個地區依擁有者上色，可玩的地區閃爍；點選地區看人口、稅率與擁有者，
//! 已完成的地區可調稅率。左右鍵在可選的地區間切換，PageUp／PageDown 每次調 10%。
//!
//! 地區圖形來自原版的 `mmapblk.dat`（50 個 64 × 44 的遮罩），組成一張 512 × 512 的 8 位元貼圖，
//! 以顏色調變（color modulation）畫出各財團的顏色。
//!
//! 照搬的 C++ 行為：
//! - HD 分支的 mapmenu 沒有 `mapY`：地區、選取框與點擊判定都用 400 高的座標，背景則拉伸到畫布高度。
//! - 點擊判定只看地區左上 64 × 44 的範圍，以 `(dx / 2, dy / 2)` 查遮罩（地區以兩倍大小繪製）。
//! - 地區依顏色分組繪製，組的順序是 `std::map<FSColor>` 的順序（依 r、g、b 比較）。

use std::collections::BTreeMap;

use fs_engine::common::{Color, Point2D};
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::gfx::sprite::Sprite;
use fs_engine::gfx::texture::Texture;
use fs_engine::io::keys::{Key, KeyCode, key_mod};
use fs_engine::menus::menu::CursorType;
use fs_engine::menus::{ActionDesc, Menu, MenuBase, MenuCtx, WidgetId};
use fs_utils::misc::timer::{BoolTimer, Timer};

use crate::app::GameState;
use crate::core::game_session::{GameSession, NB_MISSION, StatusBlk, StatusPop};
use crate::menus::game_menu_id::{MENU_ID_BRIEF, MENU_ID_MAIN, MENU_ID_MAP};

/// 地區在地圖上的位置，對應 C++ `BlockDisplay`。順序與 `mmapblk.dat` 相同。
#[derive(Debug, Clone, Copy)]
struct BlockDisplay {
    /// 地區圖形的左上角。
    pos: Point2D,
    /// 選取時 logo 的位置。
    logo_pos: Point2D,
    /// 連接 logo 與地區的線的起點。
    line_start: Point2D,
    /// 連接線的終點。
    line_end: Point2D,
}

const fn bd(p: (i32, i32), l: (i32, i32), s: (i32, i32), e: (i32, i32)) -> BlockDisplay {
    BlockDisplay {
        pos: Point2D::new(p.0, p.1),
        logo_pos: Point2D::new(l.0, l.1),
        line_start: Point2D::new(s.0, s.1),
        line_end: Point2D::new(e.0, e.1),
    }
}

/// `g_BlocksDisplay`。
const BLOCKS_DISPLAY: [BlockDisplay; NB_MISSION] = [
    bd((46, 18), (14, 12), (48, 32), (76, 36)),
    bd((90, 16), (14, 12), (48, 32), (107, 40)),
    bd((122, 6), (226, 78), (226, 78), (181, 33)),
    bd((218, 16), (226, 78), (245, 78), (250, 40)),
    bd((320, 22), (289, 24), (322, 52), (344, 60)),
    bd((370, 20), (353, 12), (387, 45), (404, 62)),
    bd((434, 10), (353, 12), (388, 34), (458, 48)),
    bd((482, 30), (585, 69), (583, 79), (527, 53)),
    bd((70, 36), (13, 59), (49, 73), (100, 63)),
    bd((290, 70), (243, 93), (279, 107), (316, 97)),
    bd((334, 54), (289, 22), (325, 57), (360, 88)),
    bd((372, 58), (353, 12), (381, 47), (406, 90)),
    bd((436, 74), (353, 12), (389, 45), (452, 102)),
    bd((434, 62), (585, 69), (584, 85), (487, 81)),
    bd((532, 76), (585, 69), (584, 89), (541, 93)),
    bd((160, 52), (225, 77), (224, 87), (177, 69)),
    bd((56, 76), (13, 59), (49, 83), (74, 91)),
    bd((76, 76), (13, 59), (49, 83), (96, 93)),
    bd((110, 76), (149, 123), (149, 123), (117, 91)),
    bd((140, 76), (149, 123), (163, 122), (157, 91)),
    bd((278, 124), (243, 93), (279, 123), (300, 135)),
    bd((288, 124), (243, 93), (279, 123), (326, 153)),
    bd((344, 116), (421, 185), (423, 183), (385, 137)),
    bd((398, 106), (421, 185), (435, 184), (427, 129)),
    bd((474, 98), (565, 133), (564, 143), (511, 119)),
    bd((56, 98), (13, 127), (49, 135), (86, 113)),
    bd((100, 106), (149, 123), (148, 133), (107, 117)),
    bd((198, 130), (207, 165), (217, 164), (207, 137)),
    bd((266, 140), (207, 165), (243, 177), (284, 163)),
    bd((336, 156), (243, 209), (279, 215), (358, 167)),
    bd((378, 146), (421, 185), (421, 184), (401, 159)),
    bd((440, 118), (421, 185), (449, 184), (468, 143)),
    bd((492, 136), (565, 133), (564, 149), (509, 147)),
    bd((66, 122), (13, 127), (49, 141), (80, 135)),
    bd((120, 172), (61, 179), (97, 195), (138, 189)),
    bd((280, 170), (243, 209), (279, 211), (312, 181)),
    bd((326, 166), (285, 251), (317, 250), (352, 205)),
    bd((370, 172), (421, 185), (420, 203), (385, 203)),
    bd((118, 206), (89, 257), (115, 256), (131, 217)),
    bd((142, 184), (207, 165), (206, 191), (159, 211)),
    bd((180, 196), (243, 209), (242, 225), (195, 223)),
    bd((328, 226), (285, 251), (321, 259), (342, 249)),
    bd((354, 212), (412, 249), (412, 259), (363, 243)),
    bd((502, 250), (459, 253), (495, 278), (522, 285)),
    bd((542, 246), (597, 259), (596, 275), (569, 271)),
    bd((542, 282), (597, 259), (596, 283), (567, 293)),
    bd((152, 230), (215, 265), (214, 269), (173, 243)),
    bd((148, 242), (215, 265), (214, 283), (159, 281)),
    bd((170, 252), (215, 265), (214, 277), (179, 269)),
    bd((504, 160), (471, 197), (507, 211), (536, 207)),
];

/// 虛線的實線段長度。
pub const SEGMENT_SIZE: i32 = 5;
/// 虛線的間隔長度。
pub const INTERVAL_SIZE: i32 = 5;
/// `mmapblk.dat` 中一個地區的寬與高。
pub const COUNTRY_SPRITE_WIDTH: i32 = 64;
pub const COUNTRY_SPRITE_HEIGHT: i32 = 44;
/// 地區貼圖的邊長。
pub const COUNTRY_TEXTURE_SIZE: i32 = 512;
/// 地區貼圖每列幾個地區。
pub const COUNTRY_SPRITE_PER_ROW: i32 = 8;

/// 對應 C++ `MapMenu`。
pub struct MapMenu {
    base: MenuBase,
    brief_but_id: WidgetId,
    txt_country_id: WidgetId,
    txt_pop_id: WidgetId,
    txt_tax_value_id: WidgetId,
    txt_own_lbl_id: WidgetId,
    txt_own_id: WidgetId,
    txt_time_id: WidgetId,
    txt_tax_pct_id: WidgetId,
    decr_tax_but_id: WidgetId,
    incr_tax_but_id: WidgetId,
    /// `mmapblk.dat` 的內容，點擊判定用。
    mapblk_data: Option<Vec<u8>>,
    countries_texture: Option<Texture>,
    /// 各地區在貼圖中的左上角。
    country_sprite_positions: Vec<Point2D>,
    /// 依顏色分組的地區；鍵是 (r, g, b)，值是分組時第一個顏色與地區清單。
    countries_per_color: BTreeMap<(u8, u8, u8), (Color, Vec<usize>)>,
    /// 選取線的虛線偏移。
    offset_line: i32,
    timer_blink_line: Timer,
    timer_blink_country: BoolTimer,
}

impl MapMenu {
    pub fn new(ctx: &mut MenuCtx<'_, GameState>) -> MapMenu {
        let mut base = MenuBase::new(MENU_ID_MAP, MENU_ID_MAIN, true);
        base.cursor_on_show = CursorType::MenuCursor;
        let env = ctx.env();

        let brief_but_id = base.add_option(&env, 17, 347, 128, 25, "#MAP_BRIEF_BUT", FontSize::Size2, MENU_ID_BRIEF);
        base.add_option(&env, 500, 347, 128, 25, "#MENU_MAIN_BUT", FontSize::Size2, MENU_ID_MAIN);

        // 地區名稱
        let txt_country_id = base.add_static_width(&env, 188, 312, 270, "", FontSize::Size1, true);
        // 人口、稅、擁有者三列相隔 24 像素，12 像素的中文標籤才不會擠在一起（C++ 註解）
        base.add_static(&env, 194, 326, "#MAP_POP", FontSize::Size2, true);
        let txt_pop_id = base.add_static(&env, 268, 326, "", FontSize::Size1, true);
        base.add_static(&env, 194, 350, "#MAP_TAX", FontSize::Size2, true);
        let txt_tax_value_id = base.add_static(&env, 268, 350, "", FontSize::Size1, true);
        let txt_own_lbl_id = base.add_static(&env, 194, 374, "#MAP_OWN", FontSize::Size2, true);
        let txt_own_id = base.add_static(&env, 268, 374, "", FontSize::Size1, true);

        let txt_time_id = base.add_static(&env, 500, 9, "", FontSize::Size2, true);

        // 稅率增減鈕
        let txt_tax_pct_id = base.add_static(&env, 350, 346, "@   30%", FontSize::Size1, true);
        let decr_tax_but_id =
            base.add_image_option(&env, 375, 346, Sprite::MSPR_TAX_DECR, Sprite::MSPR_TAX_DECR, false);
        base.register_hot_key(KeyCode::Down, decr_tax_but_id);
        let incr_tax_but_id =
            base.add_image_option(&env, 435, 346, Sprite::MSPR_TAX_INCR, Sprite::MSPR_TAX_INCR, false);
        base.register_hot_key(KeyCode::Up, incr_tax_but_id);

        MapMenu {
            base,
            brief_but_id,
            txt_country_id,
            txt_pop_id,
            txt_tax_value_id,
            txt_own_lbl_id,
            txt_own_id,
            txt_time_id,
            txt_tax_pct_id,
            decr_tax_but_id,
            incr_tax_but_id,
            mapblk_data: None,
            countries_texture: None,
            country_sprite_positions: Vec::new(),
            countries_per_color: BTreeMap::new(),
            offset_line: 0,
            timer_blink_line: Timer::new(200),
            timer_blink_country: BoolTimer::new(500, true),
        }
    }

    fn set_static(&mut self, ctx: &MenuCtx<'_, GameState>, id: WidgetId, text: &str) {
        let env = ctx.env();
        if let Some(s) = self.base.static_mut(id) {
            s.set_text(&env, text);
        }
    }

    fn set_option_visible(&mut self, id: WidgetId, visible: bool) {
        if let Some(o) = self.base.option_mut(id) {
            o.set_visible(visible);
        }
    }

    /// 依選取的地區更新簡報鈕與資訊欄。
    fn handle_block_selected(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let session = ctx.game.ctrl.session();
        let blk = session.block(session.selected_block_id() as usize).clone();
        let can_replay = session.can_replay_mission();

        match blk.status {
            // 已完成：只有開了重玩作弊才能看簡報
            StatusBlk::Finished => self.set_option_visible(self.brief_but_id, can_replay),
            StatusBlk::Unavail => self.set_option_visible(self.brief_but_id, false),
            // 可玩或叛亂中
            _ => self.set_option_visible(self.brief_but_id, true),
        }

        self.set_static(ctx, self.txt_country_id, blk.name);
        self.set_static(ctx, self.txt_pop_id, &format!("{}", blk.population));

        let tax = blk.tax + blk.add_to_tax;
        if blk.status == StatusBlk::Finished {
            self.set_static(ctx, self.txt_own_lbl_id, "#MAP_STAT");
            let st = match blk.pop_status {
                StatusPop::VeryHappy => "#MAP_STAT_VHAPPY",
                StatusPop::Happy => "#MAP_STAT_HAPPY",
                StatusPop::Content => "#MAP_STAT_CTNT",
                StatusPop::Unhappy => "#MAP_STAT_UNHAPPY",
                StatusPop::Discontent => "#MAP_STAT_DISCTNT",
                // 不應發生
                StatusPop::Rebel => "",
            };
            self.set_static(ctx, self.txt_own_id, st);

            self.set_static(
                ctx,
                self.txt_tax_value_id,
                &format!("{}", GameSession::get_tax_revenue(blk.population, tax)),
            );
            self.set_option_visible(self.decr_tax_but_id, true);
            self.set_option_visible(self.incr_tax_but_id, true);
            self.set_static(ctx, self.txt_tax_pct_id, &format!("@   {tax}%"));
        } else {
            self.set_static(ctx, self.txt_own_lbl_id, "#MAP_OWN");
            self.set_static(ctx, self.txt_own_id, "");
            if blk.status == StatusBlk::Rebel {
                self.set_static(ctx, self.txt_tax_value_id, "#MAP_STAT_REBEL");
                self.set_static(ctx, self.txt_tax_pct_id, &format!("@   {tax}%"));
            } else {
                self.set_static(ctx, self.txt_tax_value_id, "#MAP_TAX_UNKWN");
                self.set_static(ctx, self.txt_tax_pct_id, "");
            }
            self.set_option_visible(self.decr_tax_but_id, false);
            self.set_option_visible(self.incr_tax_but_id, false);
        }
    }

    fn update_clock(&mut self, ctx: &MenuCtx<'_, GameState>) {
        let t = ctx.game.ctrl.session().current_time().get_time_as_str();
        self.set_static(ctx, self.txt_time_id, &t);
    }

    /// 畫選取框：logo、外框、連到地區的雙線與移動的虛線。
    fn draw_selector(&self, ctx: &mut MenuCtx<'_, GameState>) {
        let session = ctx.game.ctrl.session();
        let block = BLOCKS_DISPLAY[session.selected_block_id() as usize];
        ctx.res.logos.draw(ctx.canvas, block.logo_pos, session.logo(), session.logo_colour(), false);

        let dg = ctx.res.color_dark_green;
        // logo 的外框
        ctx.canvas.draw_rect(block.logo_pos.add(-2, -2), 36, 36, dg);
        // 兩條線當粗線
        ctx.canvas.draw_line(block.line_start, block.line_end, dg);
        ctx.canvas.draw_line(block.line_start.add(0, -1), block.line_end.add(0, -1), dg);
        self.draw_dottedline(ctx, block.line_start, block.line_end);
    }

    /// 以 Bresenham 演算法的變形畫虛線。
    fn draw_dottedline(&self, ctx: &mut MenuCtx<'_, GameState>, start: Point2D, end: Point2D) {
        let mut points: Vec<Point2D> = Vec::new();
        let mut current = start;
        let dx = (end.x - start.x).abs();
        let dy = (end.y - start.y).abs();
        let sx = if start.x < end.x { 1 } else { -1 };
        let sy = if start.y < end.y { 1 } else { -1 };
        let mut err = dx - dy;
        let mut distance_done = -self.offset_line;
        let mut in_seg = false;

        while current.x != end.x || current.y != end.y {
            if (0..SEGMENT_SIZE).contains(&distance_done) && !in_seg {
                // 新的線段：記下起點
                points.push(current);
                in_seg = true;
            }
            distance_done += 1;

            if distance_done >= SEGMENT_SIZE + INTERVAL_SIZE {
                distance_done = 0;
            } else if distance_done >= SEGMENT_SIZE && in_seg {
                // 線段結束
                points.push(current);
                in_seg = false;
            }

            let e2 = 2 * err;
            if e2 > -dy {
                err -= dy;
                current.x += sx;
            }
            if e2 < dx {
                err += dx;
                current.y += sy;
            }
        }

        let lg = ctx.res.color_light_green;
        let mut i = 0;
        while i + 1 < points.len() {
            ctx.canvas.draw_line(points[i], points[i + 1], lg);
            ctx.canvas.draw_line(points[i].add(0, -1), points[i + 1].add(0, -1), lg);
            i += 2;
        }
    }

    /// 依擁有者顏色把地區分組，對應 `buildMapOfCountriesPerColor`。
    fn build_map_of_countries_per_color(&mut self, ctx: &MenuCtx<'_, GameState>) {
        self.countries_per_color.clear();
        let session = ctx.game.ctrl.session();
        for i in 0..NB_MISSION {
            let idx = session.get_owner_color(session.block(i), &ctx.res.logos);
            // 選單調色盤沒有這個索引時，C++ 的輸出參數保持未初始化；Rust 版用黑色
            let color = ctx.res.get_color_from_menu_palette(idx as usize).unwrap_or(Color::BLACK);
            self.countries_per_color.entry((color.r, color.g, color.b)).or_insert((color, Vec::new())).1.push(i);
        }
    }

    /// 讀 `mmapblk.dat`，組成地區貼圖，對應 `initCountriesTexture`。
    fn init_countries_texture(&mut self, ctx: &MenuCtx<'_, GameState>) {
        log::debug!(target: "MapMenu", "Initiate countries texture");
        // 64 × 44 × 50
        let data = match ctx.app.paths.load_original_file("mmapblk.dat") {
            Ok(d) => d,
            Err(_) => {
                log::error!(target: "MapMenu", "Could not read file: mmapblk.dat");
                return;
            }
        };

        // C++ 的緩衝區沒有初始化，只有地區所在的位置會被寫入與繪製；Rust 版補零
        let mut buffer = vec![0u8; (COUNTRY_TEXTURE_SIZE * COUNTRY_TEXTURE_SIZE) as usize];
        self.country_sprite_positions = Self::copy_countries_pixels_to_buffer(&data, &mut buffer);

        // mmapblk.dat 中地區的像素是索引 1，其餘是 0，所以 color key 是 0
        let mut tex = Texture::new();
        let res = tex.create_8bits_surface_from_data(&buffer, COUNTRY_TEXTURE_SIZE, COUNTRY_TEXTURE_SIZE, 0);
        if !res {
            log::error!(target: "MapMenu", "Could not create texture for countries");
        } else {
            tex.set_palette(ctx.res.menu_palette());
            // 索引 1 改成白色，方便顏色調變
            tex.set_color_in_palette(1, Color::rgba(0xFF, 0xFF, 0xFF, 0xFF));
            tex.load_texture_from_surface();
        }
        self.mapblk_data = Some(data);
        self.countries_texture = Some(tex);
    }

    /// 把 50 個 64 × 44 的地區排成每列 8 個，回傳各地區在貼圖中的位置。
    /// 資料不足時缺的部分維持 0（C++ 以 memcpy 讀越界）。
    fn copy_countries_pixels_to_buffer(mapblk: &[u8], buffer: &mut [u8]) -> Vec<Point2D> {
        let w = COUNTRY_SPRITE_WIDTH as usize;
        let h = COUNTRY_SPRITE_HEIGHT as usize;
        let per_row = COUNTRY_SPRITE_PER_ROW as usize;
        let mut positions = Vec::with_capacity(NB_MISSION);
        for i in 0..NB_MISSION {
            let row = i / per_row;
            let col = i - row * per_row;
            // 地區左上角在目的貼圖與來源中的位置
            let logo_offset_dest = col * w + row * per_row * w * h;
            let logo_offset_src = i * w * h;
            for j in 0..h {
                let dst = logo_offset_dest + j * w * per_row;
                let src = logo_offset_src + j * w;
                if let Some(s) = mapblk.get(src..src + w) {
                    buffer[dst..dst + w].copy_from_slice(s);
                }
            }
            positions.push(Point2D::new(col as i32 * COUNTRY_SPRITE_WIDTH, row as i32 * COUNTRY_SPRITE_HEIGHT));
        }
        positions
    }
}

impl Menu<GameState> for MapMenu {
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
        // 選取線虛線的移動
        if self.timer_blink_line.update(elapsed) {
            self.offset_line = (self.offset_line + 1) % INTERVAL_SIZE;
        }

        // 可玩地區的閃爍
        self.timer_blink_country.update(elapsed);

        let changed = ctx.game.ctrl.update_time(ctx.app, elapsed);
        // 研究完成事件只有研究選單（顯示中）與任務結算選單會處理，這裡丟棄（見 GameController::update_time）
        ctx.game.ctrl.events.clear();
        if changed {
            self.handle_block_selected(ctx);
            self.update_clock(ctx);
        }
        true
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, GameState>) -> bool {
        if self.countries_texture.is_none() {
            self.init_countries_texture(ctx);
        }
        // 簡報鈕的狀態
        self.handle_block_selected(ctx);
        self.update_clock(ctx);
        self.build_map_of_countries_per_color(ctx);
        // Android：進入世界地圖時寫自動存檔（C++ 沒有，桌面版預設關閉）
        ctx.game.write_auto_save(&ctx.app.paths);
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let selected = ctx.game.ctrl.session().selected_block_id() as usize;
        let blink_on = self.timer_blink_country.state();
        if let Some(tex) = self.countries_texture.as_mut() {
            for (color, countries) in self.countries_per_color.values() {
                // 以顏色調變畫出每組的顏色
                tex.set_color_modulation(*color);
                for &country_id in countries {
                    let status = ctx.game.ctrl.session().block(country_id).status;
                    // 可玩的地區閃爍，選取中的地區不閃
                    if (country_id == selected
                        || (status == StatusBlk::Avail && blink_on)
                        || status != StatusBlk::Avail)
                        && let Some(&src) = self.country_sprite_positions.get(country_id)
                    {
                        tex.render_stretch(
                            ctx.canvas,
                            src,
                            BLOCKS_DISPLAY[country_id].pos,
                            COUNTRY_SPRITE_WIDTH,
                            COUNTRY_SPRITE_HEIGHT,
                            2,
                        );
                    }
                }
            }
        }

        self.draw_selector(ctx);
    }

    fn handle_mouse_down(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, _button: u8) -> bool {
        let Some(data) = self.mapblk_data.as_ref() else {
            return false;
        };
        // 依序找第一個點到的地區（遮罩不是 0）
        let hit = BLOCKS_DISPLAY.iter().enumerate().position(|(i, b)| {
            let p = b.pos;
            point.x > p.x
                && point.x < p.x + 64
                && point.y > p.y
                && point.y < p.y + 44
                && data
                    .get(i * 64 * 44 + ((point.y - p.y) / 2 * 64 + (point.x - p.x) / 2) as usize)
                    .copied()
                    .unwrap_or(0)
                    != 0
        });
        let Some(i) = hit else {
            return false;
        };
        // 點到新的地區才更新
        if ctx.game.ctrl.session().selected_block_id() as usize != i {
            ctx.game.ctrl.session_mut().set_selected_block_id(i as u8);
            self.handle_block_selected(ctx);
        }
        true
    }

    fn handle_action(&mut self, ctx: &mut MenuCtx<'_, GameState>, action: &ActionDesc) {
        let ctrl_pressed = ctx.sys.key_mod_state() & key_mod::CTRL != 0;
        let step = if ctrl_pressed { 10 } else { 1 };
        let refresh = if action.id == self.incr_tax_but_id {
            ctx.game.ctrl.session_mut().add_to_tax_rate(step)
        } else if action.id == self.decr_tax_but_id {
            ctx.game.ctrl.session_mut().add_to_tax_rate(-step)
        } else {
            false
        };
        if refresh {
            self.handle_block_selected(ctx);
        }
    }

    fn handle_unmapped_key(&mut self, ctx: &mut MenuCtx<'_, GameState>, key: Key) -> bool {
        let mut consumed = false;
        let n = NB_MISSION as i32;
        let session = ctx.game.ctrl.session_mut();
        match key.key_code {
            KeyCode::Left => {
                // 往索引小的方向找下一個可選的地區
                let start = session.selected_block_id() as i32;
                for i in 1..n {
                    let mut index = start - i;
                    if index < 0 {
                        index += n;
                    }
                    if session.block(index as usize).status != StatusBlk::Unavail {
                        session.set_selected_block_id(index as u8);
                        consumed = true;
                        break;
                    }
                }
            }
            KeyCode::Right => {
                let start = session.selected_block_id() as i32;
                for i in 1..n {
                    let index = (start + i) % n;
                    if session.block(index as usize).status != StatusBlk::Unavail {
                        session.set_selected_block_id(index as u8);
                        consumed = true;
                        break;
                    }
                }
            }
            // 已完成的地區：稅率加減 10%
            KeyCode::PageUp if session.selected_block().status == StatusBlk::Finished => {
                consumed = session.add_to_tax_rate(10);
            }
            KeyCode::PageDown if session.selected_block().status == StatusBlk::Finished => {
                consumed = session.add_to_tax_rate(-10);
            }
            _ => {}
        }

        self.handle_block_selected(ctx);
        consumed
    }
}

impl MapMenu {
    /// 觸控快照：領地圖是非元件區域，不做落點容錯（點領地座標原樣送出）；稅率鈕可按住重複，
    /// 熱鍵長按改送 Ctrl 版本（一次 10%）；左右鍵切換領地（設計文件 5.2 節）。
    pub(crate) fn touch_extras(&self, snap: &mut fs_touch::TouchSnapshot) {
        use fs_touch::{HotKey, Rect, TouchZone, ZoneFlags, ZoneKind};
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for b in BLOCKS_DISPLAY.iter() {
            // 命中判定是開區間 (pos, pos + 64) × (pos, pos + 44)
            x0 = x0.min(b.pos.x + 1);
            y0 = y0.min(b.pos.y + 1);
            x1 = x1.max(b.pos.x + 64);
            y1 = y1.max(b.pos.y + 44);
        }
        snap.zones.push(TouchZone {
            id: crate::touch::EXTRA_ZONE_ID_BASE,
            rect: Rect::new(x0, y0, x1 - x0, y1 - y0),
            kind: ZoneKind::Raw,
            flags: ZoneFlags::NO_SNAP,
            label: None,
        });
        for id in [self.decr_tax_but_id, self.incr_tax_but_id] {
            crate::touch::flag_zone(snap, id, ZoneFlags::REPEAT);
        }
        for (key, label) in
            [(KeyCode::Up, crate::touch::ExtraLabel::TaxUp), (KeyCode::Down, crate::touch::ExtraLabel::TaxDown)]
        {
            crate::touch::flag_hot_key(snap, key, ZoneFlags::CTRL_VARIANT | ZoneFlags::REPEAT);
            // 稅率鈕是圖片，沒有可沿用的文字
            for h in snap.hotkeys.iter_mut().filter(|h| h.key == key) {
                h.label = crate::touch::extra_label(snap.lang, label);
            }
        }
        snap.hotkeys.insert(
            0,
            HotKey {
                key: KeyCode::Right,
                zone: None,
                label: crate::touch::extra_label(snap.lang, crate::touch::ExtraLabel::NextRegion),
                flags: ZoneFlags::NONE,
            },
        );
        snap.hotkeys.insert(
            0,
            HotKey {
                key: KeyCode::Left,
                zone: None,
                label: crate::touch::extra_label(snap.lang, crate::touch::ExtraLabel::PrevRegion),
                flags: ZoneFlags::NONE,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countries_layout_eight_per_row() {
        let w = (COUNTRY_SPRITE_WIDTH * COUNTRY_SPRITE_HEIGHT) as usize;
        // 合成遮罩：地區 i 的每個像素都是 i + 1
        let data: Vec<u8> = (0..NB_MISSION).flat_map(|i| std::iter::repeat_n((i + 1) as u8, w)).collect();
        let mut buf = vec![0u8; (COUNTRY_TEXTURE_SIZE * COUNTRY_TEXTURE_SIZE) as usize];
        let pos = MapMenu::copy_countries_pixels_to_buffer(&data, &mut buf);
        assert_eq!(pos.len(), NB_MISSION);
        assert_eq!(pos[9], Point2D::new(64, 44));
        assert_eq!(pos[49], Point2D::new(64, 6 * 44));
        for (i, p) in pos.iter().enumerate() {
            let at = |x: i32, y: i32| buf[((p.y + y) * COUNTRY_TEXTURE_SIZE + p.x + x) as usize];
            assert_eq!(at(0, 0), (i + 1) as u8);
            assert_eq!(at(63, 43), (i + 1) as u8);
        }
        // 第 7 列（索引 6）只放兩個地區，其餘保持 0
        assert_eq!(buf[(6 * 44 * COUNTRY_TEXTURE_SIZE + 2 * 64) as usize], 0);
    }
}
