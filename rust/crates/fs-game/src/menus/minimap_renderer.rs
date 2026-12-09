// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/minimaprenderer.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/minimaprenderer.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 小地圖的繪製：簡報選單的 [`BriefMinimapRenderer`] 與戰場的 [`GamePlayMinimapRenderer`]。
//!
//! | C++ | Rust |
//! |---|---|
//! | 基底類別 `MinimapRenderer` 的欄位與 `setZoom` | [`MinimapCommon`]，兩個繪製器各持有一份 |
//! | 持有 `MissionBriefing *`、`Mission *`、`MapObject *pCenter_` | 不持有；呼叫時傳入簡報或任務，中心以 [`PedId`] 記錄 |
//! | 建構子以 `EventManager::listen` 永久監聽四種任務事件 | 戰場選單取出事件後轉給 [`GamePlayMinimapRenderer::handle_event`]（ADR 0004） |
//! | `g_SoundMgr.play(TRACKING_PONG)` | `handle_tick` 的 `sound` 參數 |
//!
//! C++ 行為照搬：
//!
//! - `BriefMinimapRenderer::initMinimapLocation` 找不到我方幹員時不重設 `world_`，沿用上一個任務的位置。
//! - `GamePlayMinimapRenderer::init` 把十字線位置設成「螢幕上」小地圖中心（含左上角座標），但十字線在
//!   viewport 內以相對座標繪製；隊長第一次畫出來之後才改成正確位置。

use fs_engine::common::{Color, Palette, Point2D, game_color, menu_color};
use fs_engine::gfx::canvas::Canvas;
use fs_engine::gfx::texture::Texture;
use fs_engine::sound::sound::InGameSample;
use fs_engine::sound::soundmanager::SoundManager;
use fs_kernel::events::KernelEvent;
use fs_kernel::model::ids::{PedId, VehicleId};
use fs_kernel::model::map::MiniMap;
use fs_kernel::model::map_object::{MapObject, ShootableMapObject};
use fs_kernel::model::mission::Mission;
use fs_kernel::model::mission_briefing::MissionBriefing;
use fs_kernel::model::ped::PedType;
use fs_kernel::model::position::TilePoint;
use fs_utils::misc::timer::{BoolTimer, Timer};

/// 小地圖的邊長（像素），小地圖是正方形。對應 `MinimapRenderer::kMiniMapSizePx`。
pub const MINIMAP_SIZE_PX: i32 = 128;
/// 撤離點紅圈的半徑。
const EVACUATION_RADIUS: i32 = 15;
/// 地圖材質的邊長。
const MINIMAP_TEXTURE_SIZE: i32 = 512;
/// 行人圓圈材質的寬與高。
const CIRCLE_TEXTURE_WIDTH: i32 = 32;
const CIRCLE_TEXTURE_HEIGHT: i32 = 16;
/// 材質中一個圓圈的邊長。
const CIRCLE_SPRITE_SIZE: i32 = 7;

/// 縮放等級，對應 `MinimapRenderer::EZoom`。數值越小，一格 tile 用的像素越多。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    X1 = 6,
    X2 = 4,
    X3 = 2,
    X4 = 0,
}

/// 基底類別 `MinimapRenderer` 的欄位。
#[derive(Debug, Clone)]
pub struct MinimapCommon {
    /// 一格 tile 用幾個像素。
    pub pixpertile: i32,
    /// 小地圖顯示的 tile 數（寬高相同）。
    pub mm_maxtile: i32,
    pub zoom: Zoom,
    /// 小地圖左上角在地圖上的 tile 座標。
    pub world: TilePoint,
    /// 小地圖左上角在螢幕上的位置。
    pub top_left_corner_pos: Point2D,
}

impl MinimapCommon {
    fn new(screen_pos: Point2D) -> MinimapCommon {
        // C++ 建構子不初始化縮放與 tile 數，init 時才設定
        MinimapCommon {
            pixpertile: 0,
            mm_maxtile: 0,
            zoom: Zoom::X4,
            world: TilePoint::default(),
            top_left_corner_pos: screen_pos,
        }
    }

    /// `setZoom` 中與子類別無關的部分。
    fn set_zoom(&mut self, zoom: Zoom) {
        self.zoom = zoom;
        self.pixpertile = 10 - zoom as i32;
    }
}

/// 簡報選單的小地圖，對應 `BriefMinimapRenderer`。
#[derive(Debug, Clone)]
pub struct BriefMinimapRenderer {
    pub common: MinimapCommon,
    /// 閃爍計時。
    timer_mini_map_blink: BoolTimer,
    /// 捲動一次的 tile 數，依縮放而定。
    scroll_step: i32,
    /// 是否畫出敵人。
    draw_enemies: bool,
}

impl BriefMinimapRenderer {
    pub fn new(screen_pos: Point2D) -> BriefMinimapRenderer {
        BriefMinimapRenderer {
            common: MinimapCommon::new(screen_pos),
            timer_mini_map_blink: BoolTimer::new(500, false),
            scroll_step: 0,
            draw_enemies: false,
        }
    }

    /// 以新的簡報、縮放與是否畫敵人重設。對應 `init`。
    pub fn init(&mut self, briefing: &MissionBriefing, zoom: Zoom, draw_enemies: bool) {
        self.set_zoom(zoom);
        self.draw_enemies = draw_enemies;
        self.timer_mini_map_blink.reset();

        // 以地圖上第一個我方幹員的位置決定小地圖的起點
        self.init_minimap_location(briefing);
    }

    fn set_zoom(&mut self, zoom: Zoom) {
        self.common.set_zoom(zoom);
        self.update_rendering_infos();
    }

    /// 對應 `updateRenderingInfos`。
    fn update_rendering_infos(&mut self) {
        self.scroll_step = 30 / self.common.pixpertile;
        self.common.mm_maxtile = 120 / self.common.pixpertile;
    }

    fn minimap_max(briefing: &MissionBriefing) -> (i32, i32) {
        briefing.minimap().map_or((0, 0), |m| (m.max_x(), m.max_y()))
    }

    /// 以幹員的起始位置為中心，對應 `initMinimapLocation`。
    fn init_minimap_location(&mut self, briefing: &MissionBriefing) {
        let (maxx, maxy) = Self::minimap_max(briefing);
        let w = &mut self.common.world;
        'search: for x in 0..maxx {
            for y in 0..maxy {
                if briefing.get_minimap_overlay(x, y) == MiniMap::OVERLAY_OUR_AGENT {
                    // 找到有幹員的 tile，記下位置
                    w.tx = x;
                    w.ty = y;
                    break 'search;
                }
            }
        }

        let halftiles = self.common.mm_maxtile / 2;
        w.tx = if w.tx < halftiles { 0 } else { w.tx - halftiles + 1 };
        w.ty = if w.ty < halftiles { 0 } else { w.ty - halftiles + 1 };

        self.clip_minimap_to_right_and_down(briefing);
    }

    /// 超出右邊或下邊時對齊邊界，對應 `clipMinimapToRightAndDown`。
    fn clip_minimap_to_right_and_down(&mut self, briefing: &MissionBriefing) {
        let (maxx, maxy) = Self::minimap_max(briefing);
        let c = &mut self.common;
        // C++ 假設地圖的 tile 數大於小地圖的 tile 數
        if c.world.tx + c.mm_maxtile >= maxx {
            c.world.tx = maxx - c.mm_maxtile;
        }
        if c.world.ty + c.mm_maxtile >= maxy {
            c.world.ty = maxy - c.mm_maxtile;
        }
    }

    /// 縮小一級（顯示更多 tile）。對應 `zoomOut`。
    pub fn zoom_out(&mut self, briefing: &MissionBriefing) {
        match self.common.zoom {
            Zoom::X2 => self.set_zoom(Zoom::X1),
            Zoom::X3 => self.set_zoom(Zoom::X2),
            Zoom::X4 => self.set_zoom(Zoom::X3),
            Zoom::X1 => {}
        }
        // 縮小只是多顯示 tile，起點不動，所以可能要對齊右邊與下邊
        self.clip_minimap_to_right_and_down(briefing);
    }

    /// 對應 `setDrawEnemies`。
    pub fn set_draw_enemies(&mut self, draw: bool) {
        self.draw_enemies = draw;
    }

    pub fn draws_enemies(&self) -> bool {
        self.draw_enemies
    }

    /// 更新閃爍計時，計時到時回傳 true。對應 `handleTick`。
    pub fn handle_tick(&mut self, elapsed: u32) -> bool {
        self.timer_mini_map_blink.update(elapsed)
    }

    /// 往右捲，超過時對齊右邊。對應 `scrollRight`。
    pub fn scroll_right(&mut self, briefing: &MissionBriefing) {
        self.common.world.tx += self.scroll_step;
        self.clip_minimap_to_right_and_down(briefing);
    }

    /// 往左捲，最多到 0。對應 `scrollLeft`。
    pub fn scroll_left(&mut self) {
        let w = &mut self.common.world;
        if w.tx < self.scroll_step {
            w.tx = 0;
        } else {
            w.tx -= self.scroll_step;
        }
    }

    /// 往上捲，最多到 0。對應 `scrollUp`。
    pub fn scroll_up(&mut self) {
        let w = &mut self.common.world;
        if w.ty < self.scroll_step {
            w.ty = 0;
        } else {
            w.ty -= self.scroll_step;
        }
    }

    /// 往下捲，超過時對齊下邊。對應 `scrollDown`。
    pub fn scroll_down(&mut self, briefing: &MissionBriefing) {
        self.common.world.ty += self.scroll_step;
        self.clip_minimap_to_right_and_down(briefing);
    }

    /// 畫小地圖。`palette` 是選單調色盤。對應 `render`。
    pub fn render(&self, canvas: &mut Canvas, briefing: &MissionBriefing, palette: &Palette) {
        let c = &self.common;
        let Some(minimap) = briefing.minimap() else {
            return;
        };
        for tx in c.world.tx..(c.world.tx + c.mm_maxtile) {
            let xc = c.top_left_corner_pos.x + (tx - c.world.tx) * c.pixpertile;
            for ty in c.world.ty..(c.world.ty + c.mm_maxtile) {
                let mut col = briefing.get_minimap_overlay(tx, ty);
                match col {
                    // 一般的 tile
                    0 => col = minimap.get_colour_at(tx, ty),
                    // 我方幹員
                    1 => {
                        col =
                            if self.timer_mini_map_blink.state() { menu_color::ORANGE } else { menu_color::WHITE_BLUE }
                    }
                    // 敵人
                    2 => {
                        col = if self.draw_enemies {
                            if self.timer_mini_map_blink.state() { menu_color::ORANGE } else { menu_color::BROWN }
                        } else {
                            minimap.get_colour_at(tx, ty)
                        };
                    }
                    _ => {}
                }
                let pos = Point2D::new(xc, c.top_left_corner_pos.y + (ty - c.world.ty) * c.pixpertile);
                canvas.draw_fill_rect(pos, c.pixpertile, c.pixpertile, palette[col as usize]);
            }
        }
    }
}

/// 小地圖上的訊號種類，對應 `GamePlayMinimapRenderer::ESignalType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SignalType {
    /// 沒有訊號。
    None,
    /// 目標的訊號。
    Target,
    /// 撤離點的訊號。
    Evacuation,
}

/// 行人圓圈的遮罩：0 用底色，1 用邊框色，2 用填色。對應 `g_ped_circle_mask_`。
const PED_CIRCLE_MASK: [u8; 49] = [
    0, 0, 1, 1, 1, 0, 0, //
    0, 1, 2, 2, 2, 1, 0, //
    1, 2, 2, 2, 2, 2, 1, //
    1, 2, 2, 2, 2, 2, 1, //
    1, 2, 2, 2, 2, 2, 1, //
    0, 1, 2, 2, 2, 1, 0, //
    0, 0, 1, 1, 1, 0, 0,
];

/// 戰場的小地圖，對應 `GamePlayMinimapRenderer`。
#[derive(Clone)]
pub struct GamePlayMinimapRenderer {
    pub common: MinimapCommon,
    /// 小地圖跟著的物件（隊長），對應 `pCenter_`。
    center: Option<PedId>,
    /// 十字線的像素座標（相對小地圖左上角）。
    cross_pos: Point2D,
    /// 訊號源在地圖上的位置。
    signal_source_loc: TilePoint,
    signal_type: SignalType,
    /// 訊號圓的半徑。
    signal_radius: u16,
    /// 訊號圓的顏色（遊戲調色盤索引）。
    signal_color: u8,
    /// 武器閃爍計時。
    mm_timer_weap: BoolTimer,
    /// 行人閃爍計時。
    mm_timer_ped: BoolTimer,
    /// 訊號擴散計時。
    mm_timer_signal: Timer,
    /// 只有地面 tile 的地圖，一格 tile 一個像素，依縮放放大繪製。
    minimap_texture: Texture,
    /// 代表行人的圓圈。
    circle_texture: Texture,
}

impl GamePlayMinimapRenderer {
    pub fn new(screen_pos: Point2D) -> GamePlayMinimapRenderer {
        let mut r = GamePlayMinimapRenderer {
            common: MinimapCommon::new(screen_pos),
            center: None,
            cross_pos: Point2D::default(),
            signal_source_loc: TilePoint::default(),
            signal_type: SignalType::None,
            signal_radius: 0,
            signal_color: game_color::WHITE,
            mm_timer_weap: BoolTimer::new(300, false),
            mm_timer_ped: BoolTimer::new(260, false),
            mm_timer_signal: Timer::new(250),
            minimap_texture: Texture::new(),
            circle_texture: Texture::new(),
        };
        r.handle_clear_signal();
        r
    }

    /// 以新的任務重設。`scanner_enabled` 為真時縮放 X1，否則 X3。對應 `init`。
    pub fn init(&mut self, mission: &Mission, scanner_enabled: bool, palette: &Palette) {
        self.set_scanner_enabled(scanner_enabled);
        self.init_minimap_texture(mission, palette);
        self.init_circle_texture(palette);
        self.common.world.reset();
        self.cross_pos = self.common.top_left_corner_pos.add(MINIMAP_SIZE_PX / 2, MINIMAP_SIZE_PX / 2);
        self.mm_timer_weap.reset();
        self.mm_timer_signal.reset();
        self.handle_clear_signal();
    }

    /// 小地圖跟著 `ped`（隊長）。對應 `centerOn`。
    pub fn center_on(&mut self, ped: Option<PedId>) {
        self.center = ped;
    }

    pub fn center(&self) -> Option<PedId> {
        self.center
    }

    /// 掃描器開關決定縮放：開為 X1，關為 X3。對應 `setScannerEnabled`。
    pub fn set_scanner_enabled(&mut self, enabled: bool) {
        self.common.set_zoom(if enabled { Zoom::X1 } else { Zoom::X3 });
        self.update_rendering_infos();
    }

    /// 對應 `updateRenderingInfos`：顯示 17 或 33 格。
    fn update_rendering_infos(&mut self) {
        self.common.mm_maxtile = MINIMAP_SIZE_PX / self.common.pixpertile;
    }

    /// 建立地圖材質：每格 tile 一個像素，材質比地圖大，多的部分透明。對應 `initMinimapTexture`。
    fn init_minimap_texture(&mut self, mission: &Mission, palette: &Palette) {
        let size = MINIMAP_TEXTURE_SIZE as usize;
        let mut buffer = vec![255u8; size * size];
        let minimap = mission.get_minimap();
        if minimap.max_x() > MINIMAP_TEXTURE_SIZE || minimap.max_y() > MINIMAP_TEXTURE_SIZE {
            log::error!(
                target: "GamePlayMinimapRenderer",
                "Map size is bigger than texture size : {}, {}",
                minimap.max_x(),
                minimap.max_y()
            );
        }
        // C++ 不檢查地圖大於材質的情況（越界寫入）；Rust 版只寫材質範圍內的像素
        for y in 0..minimap.max_y().min(MINIMAP_TEXTURE_SIZE) {
            let y_offset = y as usize * size;
            for x in 0..minimap.max_x().min(MINIMAP_TEXTURE_SIZE) {
                buffer[x as usize + y_offset] = minimap.get_colour_at(x, y);
            }
        }
        if self.minimap_texture.create_8bits_surface_from_data(&buffer, MINIMAP_TEXTURE_SIZE, MINIMAP_TEXTURE_SIZE, 255)
            && self.minimap_texture.set_palette(palette)
        {
            self.minimap_texture.load_texture_from_surface();
        }
    }

    /// 建立行人圓圈的材質。四種圓圈各兩格（閃爍用），第二格在第一格正下方。對應 `initCircleTexture`。
    fn init_circle_texture(&mut self, palette: &Palette) {
        let mut buffer = [255u8; (CIRCLE_TEXTURE_WIDTH * CIRCLE_TEXTURE_HEIGHT) as usize];
        use game_color::*;
        // 每種圓圈三個顏色：填色、兩種閃爍的邊框色
        let colors: [u8; 12] = [
            YELLOW,
            BLACK,
            LIGHT_GREEN, // 0：我方幹員或被說服的行人
            LIGHT_RED,
            BLACK,
            DARK_RED, // 1：敵方幹員
            BLUE,
            BLACK,
            BLUE_GREY, // 2：警察
            LIGHT_GREY,
            WHITE,
            BLACK, // 3：守衛
        ];
        const NUM_OF_CIRCLE_PER_ROW: i32 = 4;
        for circle in 0..NUM_OF_CIRCLE_PER_ROW {
            // 圓圈在材質中的起點（左上角）
            let offset_dest1 = circle * (CIRCLE_SPRITE_SIZE + 1);
            // 第二格的起點
            let offset_dest2 =
                circle * (CIRCLE_SPRITE_SIZE + 1) + (CIRCLE_TEXTURE_WIDTH * CIRCLE_SPRITE_SIZE) + CIRCLE_TEXTURE_WIDTH;
            for j in 0..CIRCLE_SPRITE_SIZE {
                let line_offset_dest = j * CIRCLE_TEXTURE_WIDTH;
                for i in 0..CIRCLE_SPRITE_SIZE {
                    let src_pixel = (i + j * CIRCLE_SPRITE_SIZE) as usize;
                    let d1 = (offset_dest1 + line_offset_dest + i) as usize;
                    let d2 = (offset_dest2 + line_offset_dest + i) as usize;
                    let ci = circle as usize * 3;
                    match PED_CIRCLE_MASK[src_pixel] {
                        2 => {
                            buffer[d1] = colors[ci];
                            buffer[d2] = colors[ci];
                        }
                        1 => {
                            buffer[d1] = colors[ci + 1];
                            buffer[d2] = colors[ci + 2];
                        }
                        _ => {
                            buffer[d1] = 255;
                            buffer[d2] = 255;
                        }
                    }
                }
            }
        }
        if self.circle_texture.create_8bits_surface_from_data(&buffer, CIRCLE_TEXTURE_WIDTH, CIRCLE_TEXTURE_HEIGHT, 255)
            && self.circle_texture.set_palette(palette)
        {
            self.circle_texture.load_texture_from_surface();
        }
    }

    /// 依中心物件的位置更新小地圖起點；太靠近邊界時不再移動。對應 `updateWorldPosition`。
    fn update_world_position(&mut self, mission: &Mission) {
        // C++ 解參考 pCenter_，init 之後一定由 centerMinimapOnLeader 設定
        let Some(center) = self.center else {
            return;
        };
        let half_size = self.common.mm_maxtile / 2;
        let tp = *mission.ped(center).base().position();
        let w = &mut self.common.world;
        let maxtile = self.common.mm_maxtile;

        if tp.tx < half_size {
            // 太靠近上邊，X 方向不再移動
            w.tx = 0;
            w.ox = 0;
        } else if tp.tx + half_size >= mission.mmax_x {
            // 太靠近下邊，X 方向不再移動
            w.tx = mission.mmax_x - maxtile;
            w.ox = 0;
        } else {
            w.tx = tp.tx - half_size;
            w.ox = tp.ox;
        }

        if tp.ty < half_size {
            w.ty = 0;
            w.oy = 0;
        } else if tp.ty + half_size >= mission.mmax_y {
            w.ty = mission.mmax_y - maxtile;
            w.oy = 0;
        } else {
            w.ty = tp.ty - half_size;
            w.oy = tp.oy;
        }
    }

    /// 處理任務事件，對應建構子註冊的四個監聽函式。其他事件不理會。
    pub fn handle_event(&mut self, mission: &mut Mission, evt: &KernelEvent) {
        match *evt {
            KernelEvent::ObjectiveEnded { .. } | KernelEvent::MissionEnded { .. } => {
                // onObjectiveEndedEvent、onMissionEndedEvent
                mission.get_minimap_mut().clear_target();
                self.handle_clear_signal();
            }
            KernelEvent::EvacuateObjectiveStarted { evacuation_point } => {
                // onEvacuateObjectiveStartedEvent：以撤離點為中心開始發訊號
                self.handle_clear_signal();
                evacuation_point.convert_to_tile_point(&mut self.signal_source_loc);
                self.signal_type = SignalType::Evacuation;
                // 撤離點已經在小地圖內時直接畫紅圈
                let signal_pos = self.signal_loc_to_mini_map();
                if self.is_evacuation_circle_on_minimap(signal_pos.x, signal_pos.y) {
                    self.signal_color = game_color::DARK_RED;
                    self.signal_radius = EVACUATION_RADIUS as u16;
                }
            }
            KernelEvent::TargetObjectiveStarted { target } => {
                // onTargetObjectiveStartedEvent：以目標目前的位置為訊號源
                self.handle_clear_signal();
                mission.get_minimap_mut().set_target(Some(target));
                self.signal_source_loc.init_from(mission.base(target).position());
                self.signal_type = SignalType::Target;
            }
            _ => {}
        }
    }

    /// 目前訊號的種類（0 沒有、1 目標、2 撤離）、半徑與顏色（測試用）。
    #[cfg(test)]
    pub(crate) fn signal_state(&self) -> (u8, u16, u8) {
        let kind = match self.signal_type {
            SignalType::None => 0,
            SignalType::Target => 1,
            SignalType::Evacuation => 2,
        };
        (kind, self.signal_radius, self.signal_color)
    }

    /// 清除訊號，對應 `handleClearSignal`。
    fn handle_clear_signal(&mut self) {
        self.signal_radius = 0;
        self.signal_color = game_color::WHITE;
        self.signal_type = SignalType::None;
        self.signal_source_loc.reset();
    }

    /// 撤離紅圈是否完全在小地圖內，對應 `isEvacuationCircleOnMinimap`。
    fn is_evacuation_circle_on_minimap(&self, signal_px: i32, signal_py: i32) -> bool {
        let max_px = self.common.mm_maxtile * self.common.pixpertile;
        signal_px + EVACUATION_RADIUS < max_px
            && signal_px - EVACUATION_RADIUS > 0
            && signal_py + EVACUATION_RADIUS < max_px
            && signal_py - EVACUATION_RADIUS > 0
    }

    /// 訊號源相對小地圖左上角的像素座標，對應 `signalLocToMiniMap`。
    fn signal_loc_to_mini_map(&self) -> Point2D {
        self.map_to_screen_position(&self.signal_source_loc)
    }

    /// 更新閃爍與訊號，對應 `handleTick`。訊號圓擴散到蓋住小地圖四角時播放 `TRACKING_PONG`。
    pub fn handle_tick(&mut self, elapsed: u32, mission: &Mission, sound: &mut SoundManager) -> bool {
        self.mm_timer_ped.update(elapsed);
        self.mm_timer_weap.update(elapsed);

        self.update_world_position(mission);

        if self.signal_type != SignalType::None && self.mm_timer_signal.update(elapsed) {
            // 時間到：擴大訊號圓
            self.signal_radius = self.signal_radius.wrapping_add(16);
            let signal_pos = self.signal_loc_to_mini_map();

            if self.signal_type == SignalType::Evacuation
                && self.is_evacuation_circle_on_minimap(signal_pos.x, signal_pos.y)
            {
                // 撤離圈完全在小地圖內：固定大小的紅圈
                self.signal_color = game_color::DARK_RED;
                self.signal_radius = EVACUATION_RADIUS as u16;
            } else {
                let max_px = self.common.mm_maxtile * self.common.pixpertile;
                let r = i32::from(self.signal_radius);
                let signal_radius2 = r * r;
                let (sx, sy) = (signal_pos.x, signal_pos.y);
                // 到右上角的距離
                let dist1 = (max_px - sx) * (max_px - sx) + sy * sy;
                // 到左上角的距離
                let dist2 = sx * sx + sy * sy;
                // 到左下角的距離
                let dist3 = sx * sx + (max_px - sy) * (max_px - sy);
                // 到右下角的距離
                let dist4 = (max_px - sx) * (max_px - sx) + (max_px - sy) * (max_px - sy);
                // 四個角都在圓內才停止擴大
                if signal_radius2 > dist1 && signal_radius2 > dist2 && signal_radius2 > dist3 && signal_radius2 > dist4
                {
                    self.signal_radius = 0;
                    // 目標可能在移動，更新訊號源
                    if self.signal_type == SignalType::Target
                        && let Some(t) = mission.get_minimap().target()
                    {
                        self.signal_source_loc.init_from(mission.base(t).position());
                    }
                    sound.play_default(InGameSample::TrackingPong.index());
                }
                // 紅圈畫過的話改回白色
                self.signal_color = game_color::WHITE;
            }
        }
        true
    }

    /// 地圖位置相對小地圖左上角的像素座標，對應 `mapToScreenPosition`。
    pub fn map_to_screen_position(&self, map_position: &TilePoint) -> Point2D {
        let c = &self.common;
        let ppt = c.pixpertile;
        Point2D::new(
            (map_position.tx - c.world.tx) * ppt + (map_position.ox - c.world.ox) / (256 / ppt),
            (map_position.ty - c.world.ty) * ppt + (map_position.oy - c.world.oy) / (256 / ppt),
        )
    }

    /// 小地圖上的像素座標換成地圖位置，對應 `minimapToMapPoint`。
    pub fn minimap_to_map_point(&self, minimap_pt: Point2D) -> TilePoint {
        let c = &self.common;
        let ppt = c.pixpertile;
        // C++ 註解：不確定這段是否正確
        let tx = minimap_pt.x / ppt;
        let ty = minimap_pt.y / ppt;
        let ox = minimap_pt.x % ppt;
        let oy = minimap_pt.y % ppt;
        TilePoint { tx: tx + c.world.tx, ty: ty + c.world.ty, tz: 0, ox: ox * (256 / ppt), oy: oy * (256 / ppt), oz: 0 }
    }

    /// 物件是否在小地圖範圍內，對應 `isVisible`。
    fn is_visible(&self, pt: &TilePoint) -> bool {
        let c = &self.common;
        pt.tx >= c.world.tx
            && pt.tx < c.world.tx + c.mm_maxtile
            && pt.ty >= c.world.ty
            && pt.ty < c.world.ty + c.mm_maxtile
    }

    /// 畫小地圖。`palette` 是任務調色盤。對應 `render`。
    pub fn render(&mut self, canvas: &mut Canvas, mission: &Mission, palette: &Palette) {
        let c = &self.common;
        // 以 viewport 裁切
        canvas.set_viewport(c.top_left_corner_pos.x, c.top_left_corner_pos.y, MINIMAP_SIZE_PX, MINIMAP_SIZE_PX);
        // 先畫地面 tile；多畫一格確保蓋滿
        let ppt = c.pixpertile;
        self.minimap_texture.render_stretch(
            canvas,
            Point2D::new(c.world.tx, c.world.ty),
            Point2D::new(-c.world.ox / (256 / ppt), -c.world.oy / (256 / ppt)),
            c.mm_maxtile + 1,
            c.mm_maxtile + 1,
            ppt,
        );

        // 十字線
        let black = palette[game_color::BLACK as usize];
        canvas.draw_hline(Point2D::new(0, self.cross_pos.y), MINIMAP_SIZE_PX, black);
        canvas.draw_vline(Point2D::new(self.cross_pos.x, 0), MINIMAP_SIZE_PX, black);

        // 小地圖上看得到的物件
        self.draw_pedestrians(canvas, mission, palette);
        self.draw_weapons(canvas, mission, palette);
        self.draw_vehicles(canvas, mission, palette);

        if self.signal_type != SignalType::None {
            let signal = self.signal_loc_to_mini_map();
            self.draw_signal_circle(canvas, signal, palette);
        }

        canvas.reset_viewport();
    }

    /// 對應 `drawVehicles`。載著我方幹員的車只畫代表幹員的黃圈。
    fn draw_vehicles(&self, canvas: &mut Canvas, mission: &Mission, palette: &Palette) {
        for (i, v) in mission.vehicles().iter().enumerate() {
            let pos = v.base().position();
            let screen_pos = self.map_to_screen_position(pos);
            if self.is_visible(pos) {
                if mission.vehicle_contains_our_agents(VehicleId(i as u16)) {
                    self.draw_ped_circle(canvas, screen_pos, 0);
                } else {
                    let vehicle_size = if self.common.zoom == Zoom::X1 { 2 } else { 4 };
                    canvas.draw_fill_rect(screen_pos, vehicle_size, vehicle_size, palette[game_color::WHITE as usize]);
                }
            }
        }
    }

    /// 對應 `drawWeapons`：地上、未被摧毀的武器閃爍。
    fn draw_weapons(&self, canvas: &mut Canvas, mission: &Mission, palette: &Palette) {
        const WEAPON_SIZE: i32 = 2;
        for &wid in mission.weapons_on_ground() {
            let w = mission.weapon(wid);
            if !w.base().is_drawable() {
                continue;
            }
            if self.is_visible(w.base().position()) && self.mm_timer_weap.state() {
                let screen_pos = self.map_to_screen_position(w.base().position());
                canvas.draw_fill_rect(screen_pos, WEAPON_SIZE, WEAPON_SIZE, palette[game_color::LIGHT_GREY as usize]);
            }
        }
    }

    /// 對應 `drawPedestrians`：不畫死亡與在車上的行人。隊長畫出時記下十字線位置。
    fn draw_pedestrians(&mut self, canvas: &mut Canvas, mission: &Mission, palette: &Palette) {
        for (i, p) in mission.peds().iter().enumerate() {
            if p.shootable().is_dead() || p.in_vehicle().is_some() {
                continue;
            }
            let pos = p.base().position();
            if !self.is_visible(pos) {
                continue;
            }
            let screen_pos = self.map_to_screen_position(pos);
            if p.is_persuaded() {
                self.draw_ped_circle(canvas, screen_pos, 0);
                continue;
            }
            match p.ped_type() {
                PedType::Civilian | PedType::Criminal => {
                    // 2×2 的白點，閃爍
                    if self.mm_timer_ped.state() {
                        canvas.draw_fill_rect(screen_pos, 2, 2, palette[game_color::WHITE as usize]);
                    }
                }
                PedType::Agent => {
                    if p.is_our_agent() {
                        self.draw_ped_circle(canvas, screen_pos, 0);
                        if self.center == Some(PedId(i as u16)) {
                            // 十字線跟著隊長
                            self.cross_pos = screen_pos;
                        }
                    } else {
                        self.draw_ped_circle(canvas, screen_pos, 1);
                    }
                }
                PedType::Police => self.draw_ped_circle(canvas, screen_pos, 2),
                PedType::Guard => self.draw_ped_circle(canvas, screen_pos, 3),
            }
        }
    }

    /// 畫代表幹員、警察、守衛的圓圈。`kind`：0 我方或被說服、1 敵方幹員、2 警察、3 守衛。對應 `drawPedCircle`。
    fn draw_ped_circle(&self, canvas: &mut Canvas, screen_pos: Point2D, kind: i32) {
        if kind < 4 {
            // 材質中每格之間隔一個像素
            let mut origin = Point2D::new(kind * (CIRCLE_SPRITE_SIZE + 1), 0);
            if self.mm_timer_ped.state() {
                origin.y += CIRCLE_SPRITE_SIZE + 1;
            }
            self.circle_texture.render(canvas, origin, screen_pos.add(-3, -3), CIRCLE_SPRITE_SIZE, CIRCLE_SPRITE_SIZE);
        }
    }

    /// 只在小地圖邊界內畫點，對應 `drawPixel`。
    fn draw_pixel(canvas: &mut Canvas, point: Point2D, color: Color) {
        if point.x > 0 && point.x < MINIMAP_SIZE_PX && point.y > 0 && point.y < MINIMAP_SIZE_PX {
            canvas.draw_point(point, color);
        }
    }

    /// 畫訊號圓。演算法取自 CImg（C++ 註解：CeCILL 授權），對應 `drawSignalCircle`。
    fn draw_signal_circle(&self, canvas: &mut Canvas, signal_pos: Point2D, palette: &Palette) {
        let color = palette[self.signal_color as usize];
        let radius = i32::from(self.signal_radius);
        if radius == 0 {
            return;
        }
        Self::draw_pixel(canvas, signal_pos.add(-radius, 0), color);
        Self::draw_pixel(canvas, signal_pos.add(radius, 0), color);
        Self::draw_pixel(canvas, signal_pos.add(0, -radius), color);
        Self::draw_pixel(canvas, signal_pos.add(0, radius), color);
        if radius == 1 {
            return;
        }
        let mut f = 1 - radius;
        let mut dd_fx = 0;
        let mut dd_fy = -(radius << 1);
        let mut x = 0;
        let mut y = radius;
        while x < y {
            if f >= 0 {
                dd_fy += 2;
                f += dd_fy;
                y -= 1;
            }
            x += 1;
            dd_fx += 2;
            f += dd_fx;
            f += 1;
            if x != y + 1 {
                let x1 = signal_pos.x - y;
                let x2 = signal_pos.x + y;
                let y1 = signal_pos.y - x;
                let y2 = signal_pos.y + x;
                let x3 = signal_pos.x - x;
                let x4 = signal_pos.x + x;
                let y3 = signal_pos.y - y;
                let y4 = signal_pos.y + y;
                Self::draw_pixel(canvas, Point2D::new(x1, y1), color);
                Self::draw_pixel(canvas, Point2D::new(x1, y2), color);
                Self::draw_pixel(canvas, Point2D::new(x2, y1), color);
                Self::draw_pixel(canvas, Point2D::new(x2, y2), color);
                if x != y {
                    Self::draw_pixel(canvas, Point2D::new(x3, y3), color);
                    Self::draw_pixel(canvas, Point2D::new(x4, y4), color);
                    Self::draw_pixel(canvas, Point2D::new(x4, y3), color);
                    Self::draw_pixel(canvas, Point2D::new(x3, y4), color);
                }
            }
        }
    }
}
