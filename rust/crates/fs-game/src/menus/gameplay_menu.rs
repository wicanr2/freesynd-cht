// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/gameplaymenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/gameplaymenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 戰場：左側控制面板（幹員選取格、全選鈕、提示、武器格、小地圖）與右側的地圖。
//! 每個 tick 推進任務，處理滑鼠與鍵盤指令，並把 kernel 的事件派送給選單與小地圖。
//!
//! ## kernel 事件
//!
//! C++ 以 `EventManager::listen` 在顯示前登記四個監聽，事件送出時立即處理。Rust 版依 ADR 0004，
//! 在每次呼叫 kernel 之後（`check_objectives`、`handle_tick`、每個輸入處理的結尾）取出
//! `Mission::events` 與 `Mission::sounds`：先交給小地圖（C++ 在建構時登記，順序在前），再交給本選單，
//! 處理中新推入的事件同一輪接著處理。音效以預設聲道播放一次。
//!
//! `onAgentDiedEvent` 與 `onShootingWeaponSelectedEvent` 中會改 kernel 狀態的部分（全隊陣亡時結束任務；更新持槍名單
//! 並通知其他行人）已由 kernel 在事件發生的當下執行（見 fs-kernel `ped.rs` 模組說明）。本選單收到這兩個事件時
//! 只做 kernel 以外的事：更新選取。重做一次會讓 `end_with_status` 重複執行（統計重複累計、失敗語音重播），
//! 其他行人也會收到兩次 `WeaponOut`／`WeaponCleared`。
//!
//! ## 與 C++ 的差異
//!
//! - 不持有任務指標，每個鉤子從 [`GameController::mission`](crate::core::game_controller::GameController::mission)
//!   取得；沒有任務時 `handle_before_show` 回傳 false，其他鉤子不做事（C++ 解參考空指標）。
//! - `mission_->ped(slot)` 以小隊欄位當行人索引（`setIPAForAgent`、`centerMinimapOnLeader`、拖曳 IPA），
//!   原樣保留；索引超出行人數時 Rust 版視為不存在。
//! - 除錯版按住 Alt 點地圖時，C++ 以 `printf` 印出 tile 資訊，Rust 版寫到 `log::debug!`。
//!
//! ## C++ 原樣保留
//!
//! - `scrollOnX` 與 `scrollOnY` 都要捲動時，`change` 只取 y 的結果。
//! - 游標下的目標依行人、車輛、地上武器的順序找，後找到的覆蓋先找到的（武器不更新是否在射程內）。
//! - F1 到 F8 的武器索引是 `keyCode - kKeyCode_F5`：F5 到 F8 選第 1 到 4 把，F1 到 F4 得到 252 到 255，只播選取音效。
//! - `handleLeave` 不重設射擊、Tab、左鍵與平移速度等狀態。

use fs_engine::common::{Color, PALETTE_MAX_COLOR, Palette, Point2D};
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::canvas::Canvas;
use fs_engine::gfx::font_manager::FontSize;
use fs_engine::gfx::tile::TILE_HEIGHT;
use fs_engine::io::keys::{Key, KeyCode, key_mod};
use fs_engine::menus::menu::{
    CursorType, MOUSE_LEFT_BUTTON, MOUSE_MIDDLE_BUTTON, MOUSE_MIDDLE_BUTTON_MASK, MOUSE_RIGHT_BUTTON,
};
use fs_engine::menus::{Menu, MenuBase, MenuCtx, MenuResources};
use fs_engine::sound::musicmanager::{MusicManager, MusicSong};
use fs_engine::sound::sound::InGameSample;
use fs_engine::sound::soundmanager::SoundManager;
use fs_engine::system::{CursorKind, System};
use fs_kernel::events::{KernelEvent, MissionStatus};
use fs_kernel::model::ids::{ObjRef, PedId, VehicleId, WeaponId};
use fs_kernel::model::ipa_stim::IPAType;
use fs_kernel::model::map_object::{MapObject, MovableMapObject, ShootableMapObject};
use fs_kernel::model::mission::{Mission, SimEnv};
use fs_kernel::model::ped::{PA_SM_HIT, PA_SM_PICK_UP};
use fs_kernel::model::position::{TilePoint, WorldPoint};
use fs_kernel::model::squad::Squad;
use fs_kernel::model::vehicle::VEHICLE_TYPE_TRAIN_HEAD;
use fs_utils::io::file::FilePaths;
use fs_utils::misc::timer::{BoolTimer, Timer};

use crate::app::GameState;
use crate::menus::agent_selector_renderer::{AgentSelectorRenderer, SelectorEvent};
use crate::menus::game_menu_id::{
    MENU_ID_DEBRIEF, MENU_ID_FLI_FAILED_MISSION, MENU_ID_FLI_MISSION_ABORTED, MENU_ID_FLI_SUCCESS, MENU_ID_GAMEPLAY,
};
use crate::menus::map_renderer::{GAMEPLAY_PANEL_WIDTH, MapRenderer};
use crate::menus::minimap_renderer::{GamePlayMinimapRenderer, MINIMAP_SIZE_PX};
use crate::menus::squad_selection::SquadSelection;

/// 一次捲動的像素數，對應 `SCROLL_STEP`。
const SCROLL_STEP: i32 = 16;

/// 小地圖在畫面上的位置，對應 `kMiniMapScreenPos`。
pub const MINI_MAP_SCREEN_POS: Point2D = Point2D::new(0, 46 + 44 + 10 + 46 + 44 + 15 + 2 * 32 + 2);

/// 武器格的上緣（第一列）。
const WEAPON_SELECTOR_TOP: i32 = 2 + 46 + 44 + 10 + 46 + 44 + 15;

/// WASD 平移的最高速度（像素／毫秒），對應 `kWASDPanMaxSpeed`。
const WASD_PAN_MAX_SPEED: f32 = 1.0;
/// WASD 平移每毫秒的平滑率（tau 約 50 ms），對應 `kWASDPanSmooth`。
const WASD_PAN_SMOOTH: f32 = 0.02;
/// 滑鼠平移的倍率，對應 `kMousePanSpeed`。
const MOUSE_PAN_SPEED: f32 = 3.0;
/// 連按兩次數字鍵的間隔上限（毫秒），對應 `kDoublePressMs`。
const DOUBLE_PRESS_MS: u32 = 400;

/// 推進任務時要用的東西：任務、模擬環境與音效。
struct Parts<'a> {
    m: &'a mut Mission,
    env: SimEnv<'a>,
    sound: &'a mut SoundManager,
}

fn parts(game: &mut GameState) -> Option<Parts<'_>> {
    let GameState { ctrl, anim, sound, .. } = game;
    let (m, _, counters) = ctrl.mission_weapons_counters();
    Some(Parts { m: m?, env: SimEnv { anim_mgr: anim, counters }, sound })
}

/// 對應 C++ `GameplayMenu`。
pub struct GameplayMenu {
    base: MenuBase,
    tick_count: u32,
    last_animate_tick: u32,
    /// 上一次按數字鍵 1 到 4 的時間，判斷連按兩次。
    last_agent_key_time: u32,
    /// 上一次按的數字鍵（欄位 0 到 3），沒有為 -1。
    last_agent_key_index: i32,
    last_motion_x: i32,
    last_motion_y: i32,
    /// 提示文字。
    hint: String,
    /// 提示文字的顏色（選單調色盤索引）。
    hint_color: u8,
    /// 顯示任務目標時加上的黃色底。
    draw_hint_yellow_rect: bool,
    /// 交替顯示隊長狀態（真）與任務目標（假）。
    hint_timer: BoolTimer,
    /// 任務目標的閃爍。
    hint_color_timer: BoolTimer,
    /// 任務結束時交替顯示「按空白鍵」。
    hint_space_timer: BoolTimer,
    /// 畫面左上角在地圖投影上的位置，對應 `displayOriginPt_`。
    display_origin_pt: Point2D,
    scroll_x: i32,
    scroll_y: i32,
    /// WASD 平移的小數累積。
    wasd_pan_accum_x: f32,
    wasd_pan_accum_y: f32,
    /// 滑鼠平移的小數累積。
    mouse_pan_accum_x: f32,
    mouse_pan_accum_y: f32,
    /// 目前平移速度（像素／毫秒），每個 tick 往目標速度趨近。
    pan_vel_x: f32,
    pan_vel_y: f32,
    /// 正在平移地圖（Tab 加拖曳或中鍵拖曳）。
    is_panning: bool,
    /// Tab 按住中。
    tab_held: bool,
    /// 開始平移時的游標位置，結束時移回。
    pan_start_pos: Point2D,
    /// 幹員選取。
    selection: SquadSelection,
    /// 游標下的物件，對應 `target_`。
    target: Option<ObjRef>,
    /// 任務的調色盤。
    mission_palette: Palette,
    map_renderer: MapRenderer,
    mm_renderer: GamePlayMinimapRenderer,
    agt_sel_renderer: AgentSelectorRenderer,
    /// 全選鈕的狀態。
    is_button_select_all_pressed: bool,
    /// 玩家正在射擊。
    is_player_shooting: bool,
    /// 地圖上左鍵按住中（左右鍵同按觸發攻擊性移動）。
    is_left_button_down: bool,
    /// 可以播放警察警告的音效。
    can_play_police_warn_sound: bool,
    /// 兩次警察警告之間的間隔。
    warning_timer: Timer,
    /// 拖曳中的 IPA 種類，對應 `ipa_chng_.ipa_chng`（-1 為 `None`）。
    ipa_chng: Option<IPAType>,
    /// 拖曳 IPA 的幹員欄位，對應 `ipa_chng_.agent_used`。
    ipa_agent_used: usize,
}

impl GameplayMenu {
    pub fn new(_ctx: &mut MenuCtx<'_, GameState>) -> GameplayMenu {
        let mut base = MenuBase::new(MENU_ID_GAMEPLAY, MENU_ID_DEBRIEF, false);
        base.cursor_on_show = CursorType::GameplayCursor;
        GameplayMenu {
            base,
            tick_count: 0,
            last_animate_tick: 0,
            last_agent_key_time: 0,
            last_agent_key_index: -1,
            last_motion_x: 320,
            last_motion_y: 240,
            hint: String::new(),
            hint_color: 0,
            draw_hint_yellow_rect: false,
            hint_timer: BoolTimer::new(1200, false),
            hint_color_timer: BoolTimer::new(200, false),
            hint_space_timer: BoolTimer::new(500, false),
            display_origin_pt: Point2D::new(0, 0),
            scroll_x: 0,
            scroll_y: 0,
            wasd_pan_accum_x: 0.0,
            wasd_pan_accum_y: 0.0,
            mouse_pan_accum_x: 0.0,
            mouse_pan_accum_y: 0.0,
            pan_vel_x: 0.0,
            pan_vel_y: 0.0,
            is_panning: false,
            tab_held: false,
            pan_start_pos: Point2D::new(0, 0),
            selection: SquadSelection::new(),
            target: None,
            mission_palette: [Color::default(); PALETTE_MAX_COLOR],
            map_renderer: MapRenderer::new(),
            mm_renderer: GamePlayMinimapRenderer::new(MINI_MAP_SCREEN_POS),
            agt_sel_renderer: AgentSelectorRenderer,
            is_button_select_all_pressed: false,
            is_player_shooting: false,
            is_left_button_down: false,
            can_play_police_warn_sound: true,
            warning_timer: Timer::new(20000),
            ipa_chng: None,
            ipa_agent_used: 0,
        }
    }

    // ---- 測試與檢視用的存取子 ----

    pub fn selection(&self) -> &SquadSelection {
        &self.selection
    }

    pub fn display_origin(&self) -> Point2D {
        self.display_origin_pt
    }

    pub fn target(&self) -> Option<ObjRef> {
        self.target
    }

    pub fn hint(&self) -> &str {
        &self.hint
    }

    pub fn is_select_all_pressed(&self) -> bool {
        self.is_button_select_all_pressed
    }

    pub fn is_panning(&self) -> bool {
        self.is_panning
    }

    pub fn ipa_change(&self) -> Option<(IPAType, usize)> {
        self.ipa_chng.map(|t| (t, self.ipa_agent_used))
    }

    pub fn minimap_renderer(&self) -> &GamePlayMinimapRenderer {
        &self.mm_renderer
    }

    // ---- 捲動 ----

    /// 水平捲動。可以捲到地圖外的黑色區域，畫面完全離開地圖的水平範圍時才停。對應 `scrollOnX`。
    fn scroll_on_x(&mut self, m: &Mission, game_w: i32) -> bool {
        let new_origin_x = self.display_origin_pt.x + self.scroll_x;

        // 由角落 tile 算出地圖在螢幕上的水平範圍（公式同 Map::tileToScreenPoint）：
        // 東北角（最右）tx = maxX, ty = minY；西南角（最左）tx = minX, ty = maxY
        let map = m.get_map();
        const HALF_TILE_W: i32 = 32;
        let x_off = (map.max_x() + 1) * HALF_TILE_W;
        let screen_x_ne = x_off + (m.max_x() - m.min_y()) * HALF_TILE_W;
        let screen_x_sw = x_off + (m.min_x() - m.max_y()) * HALF_TILE_W;

        let screen_w = game_w - GAMEPLAY_PANEL_WIDTH;

        // 畫面與地圖完全沒有重疊時才停（多留一格，邊上的 tile 完全離開畫面）
        if new_origin_x > screen_x_ne + HALF_TILE_W * 2 || new_origin_x + screen_w < screen_x_sw - HALF_TILE_W * 2 {
            return false;
        }
        self.display_origin_pt.x = new_origin_x;
        true
    }

    /// 垂直捲動，規則同 [`scroll_on_x`](Self::scroll_on_x)。對應 `scrollOnY`。
    fn scroll_on_y(&mut self, m: &Mission, game_h: i32) -> bool {
        let new_world_y = self.display_origin_pt.y + self.scroll_y;

        // 東南角（最下）tx = maxX, ty = maxY；西北角（最上）tx = minX, ty = minY
        let map = m.get_map();
        const THIRD_TILE_H: i32 = 16;
        let y_off = (map.max_z() + 1) * THIRD_TILE_H;
        let screen_y_se = y_off + (m.max_x() + m.max_y()) * THIRD_TILE_H;
        let screen_y_nw = y_off + (m.min_x() + m.min_y()) * THIRD_TILE_H;

        let screen_h = game_h;

        if new_world_y > screen_y_se + THIRD_TILE_H * 3 || new_world_y + screen_h < screen_y_nw - THIRD_TILE_H * 3 {
            return false;
        }
        self.display_origin_pt.y = new_world_y;
        true
    }

    /// 畫面以某格為中心，並限制在任務範圍內。`initWorldCoords` 與 `centerViewOnAgent` 共用的計算。
    fn origin_centered_on(m: &Mission, tile_x: i32, tile_y: i32, game_w: i32, game_h: i32) -> Point2D {
        let map = m.get_map();
        let pos = TilePoint::with_offset(tile_x, tile_y, m.mmax_z + 1, 0, 0, 0);
        let mut start = map.tile_to_screen_point(&pos);
        start.x -= (game_w - GAMEPLAY_PANEL_WIDTH) / 2;
        start.y -= game_h / 2;
        if start.x < 0 {
            start.x = 0;
        }
        if start.y < 0 {
            start.y = 0;
        }

        // 是否在地圖範圍內
        let mut mpt = map.screen_to_tile_point(start.x, start.y);
        if mpt.tx < m.min_x() {
            mpt.tx = m.min_x();
        }
        if mpt.ty < m.min_y() {
            mpt.ty = m.min_y();
        }
        if mpt.tx > m.max_x() {
            mpt.tx = m.max_x();
        }
        if mpt.ty > m.max_y() {
            mpt.ty = m.max_y();
        }

        // 重算螢幕座標
        let new_point = TilePoint::with_offset(mpt.tx, mpt.ty, m.mmax_z + 1, 0, 0, 0);
        map.tile_to_screen_point(&new_point)
    }

    /// 畫面以隊長為中心，對應 `initWorldCoords`。
    fn init_world_coords(&mut self, m: &Mission, game_w: i32, game_h: i32) {
        let Some(leader) = self.selection.leader(m) else { return };
        let b = m.ped(leader).base();
        self.display_origin_pt = Self::origin_centered_on(m, b.tile_x(), b.tile_y(), game_w, game_h);
    }

    /// 畫面以某個活著的幹員為中心，對應 `centerViewOnAgent`。
    fn center_view_on_agent(&mut self, m: &Mission, agent_no: usize, game_w: i32, game_h: i32) {
        let Some(pid) = m.get_squad().member(agent_no) else { return };
        let agent = m.ped(pid);
        if !agent.shootable().is_alive() {
            return;
        }
        let b = agent.base();
        self.display_origin_pt = Self::origin_centered_on(m, b.tile_x(), b.tile_y(), game_w, game_h);
    }

    // ---- 平移 ----

    /// 開始平移：藏起游標，改用相對滑鼠模式。
    fn start_panning(&mut self, sys: &mut dyn System) {
        self.pan_start_pos = Point2D::new(self.last_motion_x, self.last_motion_y);
        self.is_panning = true;
        self.mouse_pan_accum_x = 0.0;
        self.mouse_pan_accum_y = 0.0;
        sys.hide_cursor();
        // 相對滑鼠模式把系統游標鎖在原地並送出原始位移，避開畫面邊緣的限制（C++ 註解）
        sys.set_relative_mouse_mode(true);
        self.last_motion_x = sys.game_width() / 2;
        self.last_motion_y = sys.game_height() / 2;
    }

    /// 結束平移，游標移回開始的位置。對應 `stopPanning`。
    fn stop_panning(&mut self, sys: &mut dyn System) {
        self.is_panning = false;
        self.mouse_pan_accum_x = 0.0;
        self.mouse_pan_accum_y = 0.0;
        sys.set_relative_mouse_mode(false);
        sys.show_cursor();
        sys.warp_mouse_to(self.pan_start_pos.x, self.pan_start_pos.y);
    }

    // ---- 選取 ----

    /// 選取某個幹員，對應 `selectAgent`。C++ 的 TODO：取消選取正在射擊的幹員時應停止射擊。
    fn select_agent(&mut self, p: &mut Parts<'_>, agent_no: usize, add_to_group: bool) {
        if self.selection.select_agent(p.m, agent_no, add_to_group) {
            self.update_select_all(p.m);
            self.center_minimap_on_leader(p.m);
            self.highlight_leader_marker(p.m, p.env.anim_mgr);
            p.sound.play_default(InGameSample::SpeechSelected.index());
        }
    }

    /// 切換全選鈕，對應 `selectAllAgents`。
    fn select_all_agents(&mut self, p: &mut Parts<'_>) {
        let prv_state = self.is_button_select_all_pressed;
        self.is_button_select_all_pressed = !self.is_button_select_all_pressed;
        self.selection.select_all_agents(p.m, self.is_button_select_all_pressed);
        self.update_select_all(p.m);
        if self.is_button_select_all_pressed != prv_state {
            p.sound.play_default(InGameSample::SpeechSelected.index());
        }
    }

    /// 隊長的標記播放動畫，其他人的停止。對應 `highlightLeaderMarker`。
    fn highlight_leader_marker(&self, m: &mut Mission, anim_mgr: &AnimationManager) {
        for i in Squad::SLOT1..Squad::MAX_SLOT {
            let idx = 4 + i;
            if idx >= m.num_sfx_objects() {
                continue;
            }
            if self.selection.get_leader_slot() == i {
                m.sfx_object_mut(idx).play_main_animation(anim_mgr);
            } else {
                m.sfx_object_mut(idx).base_mut().reset_animation();
            }
        }
    }

    /// 幹員頭上的標記跟著幹員，對應 `updateMarkersPosition`。
    fn update_markers_position(&self, m: &mut Mission) {
        for i in 0..Squad::MAX_SLOT {
            let idx = i + 4;
            if idx >= m.num_sfx_objects() || !m.sfx_objects()[idx].base().is_drawable() {
                continue;
            }
            if let Some(pid) = m.get_squad().member(i)
                && m.ped(pid).shootable().is_alive()
            {
                let mut agent_pos = *m.ped(pid).base().position();
                agent_pos.ox -= 16;
                agent_pos.oz += 256;
                m.sfx_object_mut(idx).base_mut().set_position_tp(&agent_pos);
            }
        }
    }

    /// 幹員陣亡時取消選取並藏起標記；選取變空時選第一個可選的幹員。對應 `updateSelectionForDeadAgent`。
    fn update_selection_for_dead_agent(&mut self, m: &mut Mission, anim_mgr: &AnimationManager, ped: PedId) {
        self.selection.deselect_agent(m, ped);
        // 藏起陣亡幹員的標記
        let idx = usize::from(m.ped(ped).id()) + 4;
        if idx < m.num_sfx_objects() {
            m.sfx_object_mut(idx).base_mut().set_drawable(false);
        }

        if self.selection.size() == 0 {
            for i in Squad::SLOT1..Squad::MAX_SLOT {
                if self.selection.select_agent(m, i, false) {
                    break;
                }
            }
        }

        self.highlight_leader_marker(m, anim_mgr);
        self.update_select_all(m);
    }

    /// 小地圖跟著隊長，對應 `centerMinimapOnLeader`。C++ 以隊長的欄位當行人索引。
    fn center_minimap_on_leader(&mut self, m: &Mission) {
        if self.selection.size() > 0 {
            let pid = PedId(self.selection.get_leader_slot() as u16);
            self.mm_renderer.center_on((pid.index() < m.num_peds()).then_some(pid));
        }
    }

    /// 活著的幹員都被選取（或只剩一人）時全選鈕為按下，對應 `updateSelectAll`。
    fn update_select_all(&mut self, m: &Mission) {
        let mut nb_agent_alive: usize = 0;
        for indx in 0..Squad::MAX_SLOT {
            if let Some(pid) = m.get_squad().member(indx)
                && m.ped(pid).shootable().is_alive()
            {
                nb_agent_alive += 1;
            }
        }
        self.is_button_select_all_pressed =
            (nb_agent_alive == self.selection.size() && nb_agent_alive != 0) || nb_agent_alive == 1;
    }

    /// 隊長選取或取消第 `selector_index` 把武器，對應 `handleWeaponSelection`。
    fn handle_weapon_selection(&mut self, p: &mut Parts<'_>, selector_index: u8, ctrl: bool) {
        if let Some(leader) = self.selection.leader(p.m)
            && usize::from(selector_index) < p.m.ped(leader).num_weapons()
            && let Some(wi) = p.m.ped(leader).weapon(usize::from(selector_index))
        {
            if p.m.ped(leader).selected_weapon() == Some(wi) {
                // 點到已選取的武器：取消
                let class = p.m.weapon(wi).get_class().clone();
                self.selection.deselect_weapon_of_same_category(p.m, &class, &mut p.env);
            } else {
                self.selection.select_weapon_from_leader(p.m, selector_index, ctrl, &mut p.env);
            }
        }
        p.sound.play_default(InGameSample::SpeechSelected.index());
    }

    /// 選取幹員的 IPA 全部拉滿，對應 `activatePanicMode`。
    fn activate_panic_mode(&self, m: &mut Mission) {
        for pid in self.selection.selected_agents(m) {
            let agent = m.ped_mut(pid);
            if agent.shootable().is_dead() {
                continue;
            }
            agent.set_ipa_amount(IPAType::Adrenaline, 100);
            agent.set_ipa_amount(IPAType::Perception, 100);
            agent.set_ipa_amount(IPAType::Intelligence, 100);
        }
    }

    /// 設定某格幹員的 IPA，對應 `setIPAForAgent`。C++ 以欄位當行人索引。
    fn set_ipa_for_agent(m: &mut Mission, slot: usize, ipa_type: IPAType, percentage: u8) {
        let pid = PedId(slot as u16);
        if pid.index() >= m.num_peds() {
            return;
        }
        let ped = m.ped_mut(pid);
        if ped.shootable().is_dead() {
            return;
        }
        ped.set_ipa_amount(ipa_type, percentage);
    }

    /// 選取的幹員停止射擊，對應 `stopShootingEvent`。
    fn stop_shooting_event(&mut self, p: &mut Parts<'_>) {
        self.is_player_shooting = false;
        for agent in self.selection.selected_agents(p.m) {
            p.m.ped_stop_shooting(agent, &mut p.env);
        }
    }

    // ---- 點擊 ----

    /// 瞄準的世界座標：游標下有物件時瞄準它的中間高度，否則瞄準地面。對應 `getAimedAt`。
    fn get_aimed_at(&self, m: &Mission, x: i32, y: i32) -> Option<WorldPoint> {
        if let Some(t) = self.target {
            // 瞄準物件
            let b = m.base(t);
            let mut loc = WorldPoint::from_tile_point(b.position());
            // z 取物件高度的一半
            loc.z += b.size_z() >> 1;
            Some(loc)
        } else {
            // 射向地面
            let mut map_loc_t = m.get_map().screen_to_tile_point(
                self.display_origin_pt.x + x - GAMEPLAY_PANEL_WIDTH,
                self.display_origin_pt.y + y,
            );
            map_loc_t.tz = 0;
            m.get_shootable_tile(&mut map_loc_t).then(|| WorldPoint::from_tile_point(&map_loc_t))
        }
    }

    /// 點武器格：左鍵選取或取消，其他鍵把武器放下。對應 `handleClickOnWeaponSelector`。
    fn handle_click_on_weapon_selector(&mut self, p: &mut Parts<'_>, sys: &dyn System, point: Point2D, button: u8) {
        let w_num = (((point.y - WEAPON_SELECTOR_TOP) / 32) * 4 + point.x / 32) as u8;
        let Some(leader) = self.selection.leader(p.m) else { return };
        if p.m.ped(leader).shootable().is_alive() {
            let is_ctrl = sys.is_key_mod_state_pressed(key_mod::CTRL);
            if usize::from(w_num) < p.m.ped(leader).num_weapons() {
                if button == MOUSE_LEFT_BUTTON {
                    // 左鍵：全部選取的幹員選取或取消武器
                    self.handle_weapon_selection(p, w_num, is_ctrl);
                } else {
                    // 右鍵：隊長把武器放下
                    p.m.ped_add_action_putdown(leader, w_num, is_ctrl, &mut p.env);
                }
            }
        }
    }

    /// 點地圖：左鍵撿武器、跟隨行人、上下車或移動；右鍵射擊。對應 `handleClickOnMap`。
    fn handle_click_on_map(&mut self, p: &mut Parts<'_>, sys: &dyn System, point: Point2D, button: u8) {
        let map_pt = p.m.get_map().screen_to_tile_point(
            self.display_origin_pt.x + point.x - GAMEPLAY_PANEL_WIDTH,
            self.display_origin_pt.y + point.y,
        );
        if cfg!(debug_assertions) && sys.is_key_mod_state_pressed(key_mod::ALT) {
            log::debug!(
                target: "GameplayMenu",
                "Tile x:{}, y:{}, z:{}, ox:{}, oy:{}",
                map_pt.tx, map_pt.ty, map_pt.tz, map_pt.ox, map_pt.oy
            );
            if let Some(t) = self.target {
                let b = p.m.base(t);
                log::debug!(target: "GameplayMenu", "   > target({}) : {}", b.id(), b.nature_name());
            }
            log::debug!(target: "GameplayMenu", "Tile id {}", p.m.get_map().tile_at(map_pt.tx, map_pt.ty, map_pt.tz));
            return;
        }

        let ctrl = sys.is_key_mod_state_pressed(key_mod::CTRL);
        if button == MOUSE_LEFT_BUTTON {
            match self.target {
                Some(ObjRef::Weapon(w)) => self.selection.pickup_weapon(p.m, w, ctrl, &mut p.env),
                Some(ObjRef::Ped(ped)) => self.selection.follow_ped(p.m, ped, &mut p.env),
                Some(ObjRef::Vehicle(v)) => self.selection.enter_or_leave_vehicle(p.m, v, ctrl, &mut p.env),
                Some(ObjRef::Static(_)) => {}
                None => {
                    let mut mp = map_pt;
                    if p.m.get_walkable(&mut mp) {
                        self.selection.move_to(p.m, &mp, ctrl, &mut p.env);
                    }
                }
            }
        } else if button == MOUSE_RIGHT_BUTTON
            && let Some(aimed_at_loc_w) = self.get_aimed_at(p.m, point.x, point.y)
        {
            self.is_player_shooting = true;
            self.selection.shoot_at(p.m, &aimed_at_loc_w);
        }
    }

    /// 點小地圖：選取的幹員走到那裡（不射擊、不使用物件）。對應 `handleClickOnMinimap`。
    fn handle_click_on_minimap(&mut self, p: &mut Parts<'_>, point: Point2D) {
        let mut pt = self.mm_renderer.minimap_to_map_point(point.add(-MINI_MAP_SCREEN_POS.x, -MINI_MAP_SCREEN_POS.y));
        // 小地圖是平的，看不出高度，以隊長的 z 為準
        let Some(leader) = self.selection.leader(p.m) else { return };
        pt.tz = p.m.ped(leader).base().tile_z();
        if p.m.get_walkable_closest_by_z(&mut pt) {
            self.selection.move_to(p.m, &pt, false, &mut p.env);
        }
    }

    // ---- 游標下的目標 ----

    /// 找游標下的行人、車輛或地上武器，回傳是否在選取幹員的射程內。
    fn find_target(&mut self, m: &Mission, point: Point2D) -> bool {
        let mut inrange = false;
        let mx = point.x - GAMEPLAY_PANEL_WIDTH + self.display_origin_pt.x;
        let my = point.y + self.display_origin_pt.y;
        let map = m.get_map();
        let hit = |px: i32, py: i32, w: i32, h: i32| mx >= px && my >= py && mx < px + w && my < py + h;

        for i in m.get_squad().size()..m.num_peds() {
            let pid = PedId(i as u16);
            let p = m.ped(pid);
            if p.shootable().is_alive() && p.base().is_drawable() {
                let b = p.base();
                let sc_pt = map.tile_to_screen_point(b.position());
                let px = sc_pt.x - 10;
                let py = sc_pt.y - (1 + b.tile_z()) * TILE_HEIGHT / 3 - (b.off_z() * TILE_HEIGHT / 3) / 128;
                if hit(px, py, 21, 34) {
                    // 游標在行人上
                    self.target = Some(ObjRef::Ped(pid));
                    inrange = self.selection.is_target_in_range(m, ObjRef::Ped(pid));
                    break;
                }
            }
        }

        for (i, v) in m.vehicles().iter().enumerate() {
            // 火車頭不能選，避免玩家讓幹員上車
            if v.shootable().is_alive() && v.get_type() != VEHICLE_TYPE_TRAIN_HEAD {
                let b = v.base();
                let sc_pt = map.tile_to_screen_point(b.position());
                let px = sc_pt.x - 20;
                let py = sc_pt.y - 10 - b.tile_z() * TILE_HEIGHT / 3;
                if hit(px, py, 40, 32) {
                    let vid = VehicleId(i as u16);
                    self.target = Some(ObjRef::Vehicle(vid));
                    inrange = self.selection.is_target_in_range(m, ObjRef::Vehicle(vid));
                    break;
                }
            }
        }

        for &wid in m.weapons_on_ground() {
            let w = m.weapon(wid);
            if w.base().is_drawable() {
                let b = w.base();
                let sc_pt = map.tile_to_screen_point(b.position());
                let px = sc_pt.x - 10;
                let py = sc_pt.y + 4 - b.tile_z() * TILE_HEIGHT / 3 - (b.off_z() * TILE_HEIGHT / 3) / 128;
                if hit(px, py, 20, 15) {
                    self.target = Some(ObjRef::Weapon(wid));
                    break;
                }
            }
        }
        inrange
    }

    /// 游標下是可見的地上武器時回傳它。
    fn target_weapon_on_ground(&self, m: &Mission) -> Option<WeaponId> {
        match self.target {
            Some(ObjRef::Weapon(w)) if m.weapon(w).base().is_drawable() => Some(w),
            _ => None,
        }
    }

    // ---- 提示 ----

    /// 交替顯示隊長狀態與任務目標；任務結束後交替顯示結果與「按空白鍵」。對應 `updateMissionHint`。
    fn update_mission_hint(&mut self, ctx: &MenuCtx<'_, GameState>, elapsed: u32) {
        let Some(m) = ctx.game.ctrl.mission() else { return };
        self.draw_hint_yellow_rect = false;
        self.hint_timer.update(elapsed);

        if self.hint_timer.state() {
            if let Some(leader) = self.selection.leader(m) {
                let p = m.ped(leader);
                self.hint = if p.movable().has_destination() {
                    ctx.get_message("HINT_GOING")
                } else {
                    ctx.get_message("HINT_OBSERVING")
                };
                // wePickupWeapon()
                if p.is_state(PA_SM_PICK_UP) {
                    self.hint = ctx.get_message("HINT_PICKUP_WEAPON");
                }
                if p.is_state(PA_SM_HIT) {
                    self.hint = ctx.get_message("HINT_HIT_BY_BULLET");
                }
            }
            self.hint_color = 14;
        } else {
            self.hint_color_timer.update(elapsed);
            self.hint_color = if self.hint_color_timer.state() { 0 } else { 11 };

            if m.is_running() {
                if let Some(w) = self.target_weapon_on_ground(m) {
                    // 游標指著地上的武器：顯示武器名稱
                    self.hint = m.weapon(w).name().to_string();
                    self.hint_color = if self.hint_color_timer.state() { 14 } else { 11 };
                } else {
                    self.hint = m.objective_msg();
                    self.draw_hint_yellow_rect = self.hint_color_timer.state();
                }
            } else {
                self.hint_space_timer.update(elapsed);
                if self.hint_space_timer.state() {
                    // 為真時顯示「按空白鍵」
                    self.hint = ctx.get_message("HINT_PRESS_SPACE");
                } else if m.failed() {
                    self.hint = ctx.get_message("HINT_MISSION_FAILED");
                } else {
                    self.hint = ctx.get_message("HINT_MISSION_COMPLETE");
                }
            }
        }
    }

    // ---- 繪製 ----

    /// 全選鈕（64×10 兩半），對應 `drawSelectAllButton`。
    fn draw_select_all_button(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager) {
        let (l, r) = if self.is_button_select_all_pressed { (1792, 1793) } else { (1796, 1797) };
        anim_mgr.draw_sprite(canvas, l, &Point2D::new(0, 46 + 44));
        anim_mgr.draw_sprite(canvas, r, &Point2D::new(64, 46 + 44));
    }

    /// 提示列，對應 `drawMissionHint`。
    fn draw_mission_hint(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, res: &mut MenuResources) {
        anim_mgr.draw_sprite(canvas, 1798, &Point2D::new(0, 46 + 44 + 10 + 46 + 44 - 1));
        anim_mgr.draw_sprite(canvas, 1799, &Point2D::new(64, 46 + 44 + 10 + 46 + 44 - 1));

        if self.draw_hint_yellow_rect {
            canvas.draw_fill_rect(Point2D::new(0, 46 + 44 + 10 + 46 + 44), 128, 12, res.color_yellow);
        }

        let width = res.fonts.game_text_width(&self.hint, false);
        let x = 64 - width / 2;
        // C++ 找不到顏色時不改輸出參數；索引只會是 0、11、14
        let a_color = res.get_color_from_menu_palette(usize::from(self.hint_color)).unwrap_or_default();
        res.fonts.draw_game_text(canvas, x, 46 + 44 + 10 + 46 + 44 + 2 - 1, &self.hint, a_color);
    }

    /// 暫停時畫面中央的「暫停」，對應 `drawPausePanel`。
    fn draw_pause_panel(&self, ctx: &mut MenuCtx<'_, GameState>) {
        let str_paused = ctx.get_message("GAME_PAUSED");
        // C++ textWidth 的 x2 預設為真
        let txt_width = ctx.res.menu_text_width(FontSize::Size1, &str_paused, true);
        let txt_posx = ctx.sys.game_width() / 2 - txt_width / 2;
        let txt_height = ctx.res.menu_text_height(FontSize::Size1, false);
        let txt_posy = ctx.sys.game_height() / 2 - txt_height / 2;

        ctx.canvas.draw_fill_rect(
            Point2D::new(txt_posx - 10, txt_posy - 5),
            txt_width + 20,
            txt_height + 10,
            ctx.res.color_black,
        );
        let a_color = ctx.res.get_color_from_menu_palette(11).unwrap_or_default();
        ctx.res.fonts.draw_game_text(ctx.canvas, txt_posx, txt_posy, &str_paused, a_color);
    }

    /// 隊長的八個武器格；游標指著地上的武器而背包還有空位時，第一個空格顯示它。對應 `drawWeaponSelectors`。
    fn draw_weapon_selectors(
        &self,
        canvas: &mut Canvas,
        anim_mgr: &AnimationManager,
        res: &MenuResources,
        m: &Mission,
    ) {
        let Some(leader) = self.selection.leader(m) else {
            for j in 0..2 {
                for i in 0..4 {
                    anim_mgr.draw_sprite(canvas, 1601, &Point2D::new(32 * i, WEAPON_SELECTOR_TOP + j * 32));
                }
            }
            return;
        };
        let p = m.ped(leader);
        let mut draw_pw = true;
        for j in 0..2i32 {
            for i in 0..4i32 {
                let mut wi: Option<WeaponId> = None;
                let mut s = 1601;
                // C++ 註解：武器格也可以用 drawFrame 畫，動畫編號 285、286 為空格，287 起為各武器
                let idx = (i + j * 4) as usize;
                if idx < p.num_weapons() {
                    if let Some(w) = p.weapon(idx) {
                        wi = Some(w);
                        s = m.weapon(w).get_class().selector();
                        if p.selected_weapon() == Some(w) {
                            s += 40;
                        }
                    }
                } else if draw_pw && let Some(w) = self.target_weapon_on_ground(m) {
                    // 游標指著地上的武器，背包有空位顯示它的圖示
                    wi = Some(w);
                    draw_pw = false;
                    s = m.weapon(w).get_class().selector() + 40;
                }

                anim_mgr.draw_sprite(canvas, s, &Point2D::new(32 * i, WEAPON_SELECTOR_TOP + j * 32));

                // 彈藥條
                if let Some(w) = wi {
                    let w = m.weapon(w);
                    if !w.uses_ammo() {
                        continue;
                    }
                    let n = if w.ammo_capacity() == 0 { 25 } else { 25 * w.ammo_remaining() / w.ammo_capacity() };
                    canvas.draw_fill_rect(
                        Point2D::new(32 * i + 3, 46 + 44 + 10 + 46 + 44 + 15 + j * 32 + 23 + 2),
                        n,
                        5,
                        res.color_white_blue,
                    );
                }
            }
        }
    }

    // ---- kernel 事件 ----

    /// 取出任務的事件與音效並處理，處理中新推入的事件接著處理。
    fn dispatch_kernel_events(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let paths = &ctx.app.paths;
        let GameState { ctrl, anim, sound, music, .. } = &mut *ctx.game;
        let (Some(m), _, counters) = ctrl.mission_weapons_counters() else { return };
        let mut env = SimEnv { anim_mgr: anim, counters };
        loop {
            for s in std::mem::take(&mut m.sounds) {
                sound.play_default(s.index());
            }
            if m.events.is_empty() {
                break;
            }
            let events = std::mem::take(&mut m.events);
            for evt in &events {
                // 監聽的登記順序：小地圖在建構時，戰場選單在顯示前
                self.mm_renderer.handle_event(m, evt);
                self.handle_kernel_event(m, &mut env, sound, music, paths, evt);
            }
        }
    }

    /// 對應 `onPoliceWarningEmittedEvent`、`onAgentDiedEvent`、`onShootingWeaponSelectedEvent`、`onMissionEndedEvent`。
    fn handle_kernel_event(
        &mut self,
        m: &mut Mission,
        env: &mut SimEnv<'_>,
        sound: &mut SoundManager,
        music: &mut MusicManager,
        paths: &FilePaths,
        evt: &KernelEvent,
    ) {
        match *evt {
            KernelEvent::PoliceWarningEmitted => {
                if self.can_play_police_warn_sound {
                    // 警告
                    sound.play_default(InGameSample::PutdownWeapon.index());
                    self.can_play_police_warn_sound = false;
                }
            }
            KernelEvent::AgentDied { ped } => {
                log::debug!(target: "GameplayMenu", "AgentDiedEvent received");
                // 全隊陣亡時的 endWithStatus(Failed) 已由 kernel 在死亡當下執行（`ped_handle_death`），這裡只更新選取
                self.update_selection_for_dead_agent(m, env.anim_mgr, ped);
            }
            KernelEvent::ShootingWeaponSelected { is_selected, .. } => {
                // 持槍名單與通知其他行人（WeaponOut、WeaponCleared）已由 kernel 執行（`ped_fire_shooting_weapon_selected`）
                log::debug!(target: "GameplayMenu", "shooting weapon was {}", if is_selected { "selected" } else { "deselected" });
            }
            KernelEvent::MissionEnded { status } => match status {
                MissionStatus::Completed => {
                    log::info!(target: "Mission", "Mission succeeded");
                    sound.play_default(InGameSample::SpeechMissionCompleted.index());
                    music.play_song(paths, MusicSong::MissionCompleted, false);
                }
                MissionStatus::Failed => {
                    log::info!(target: "Mission", "Mission failed");
                    sound.play_default(InGameSample::SpeechMissionFailed.index());
                    music.play_song(paths, MusicSong::MissionFailed, false);
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// 鍵盤指令，回傳是否用掉這個鍵。對應 `handleUnMappedKey`。
    fn handle_key(&mut self, ctx: &mut MenuCtx<'_, GameState>, key: Key) -> bool {
        let code = key.key_code;

        // 暫停與繼續
        if code == KeyCode::P {
            self.base.paused = !self.base.paused;
            if self.base.paused {
                if let Some(mut p) = parts(ctx.game) {
                    self.stop_shooting_event(&mut p);
                }
                ctx.game.music.pause();
            } else {
                ctx.game.music.resume();
            }
            return true;
        }

        if code == KeyCode::Tab {
            self.tab_held = true;
            return true;
        }

        if self.base.paused {
            return true;
        }

        let ctrl = ctx.sys.is_key_mod_state_pressed(key_mod::CTRL);
        let Some(mut p) = parts(ctx.game) else { return false };

        // 任務成功或失敗後按空白鍵前往結算
        if code == KeyCode::Space {
            if p.m.completed() || p.m.failed() {
                if p.m.completed() {
                    // 成功的動畫
                    ctx.nav.goto_menu(MENU_ID_FLI_SUCCESS);
                } else if p.m.failed() {
                    ctx.nav.goto_menu(MENU_ID_FLI_FAILED_MISSION);
                }
                return true;
            }
        } else if code == KeyCode::Escape {
            if p.m.is_running() {
                // 放棄任務
                p.m.end_with_status(MissionStatus::Aborted);
            }
            // 只播放選單升起的動畫
            ctx.nav.goto_menu(MENU_ID_FLI_MISSION_ABORTED);
            return true;
        }

        // 數字鍵選取幹員：0 切換全選；1 到 4 選取該幹員，按住 Ctrl 時加入或移出選取；
        // 400 ms 內連按兩次時畫面移到該幹員
        let code_i = code as i32;
        if code == KeyCode::Key0 {
            // 與點全選鈕相同
            self.select_all_agents(&mut p);
        } else if (KeyCode::Key1 as i32..=KeyCode::Key4 as i32).contains(&code_i) {
            let agent_idx = code_i - KeyCode::Key1 as i32;
            if self.last_agent_key_index == agent_idx
                && self.tick_count.wrapping_sub(self.last_agent_key_time) < DOUBLE_PRESS_MS
            {
                self.center_view_on_agent(p.m, agent_idx as usize, ctx.sys.game_width(), ctx.sys.game_height());
                // 用掉這次連按
                self.last_agent_key_index = -1;
            } else {
                self.select_agent(&mut p, agent_idx as usize, ctrl);
                self.last_agent_key_time = self.tick_count;
                self.last_agent_key_index = agent_idx;
            }
        } else if code == KeyCode::Left {
            self.scroll_x = -SCROLL_STEP;
        } else if code == KeyCode::Right {
            self.scroll_x = SCROLL_STEP;
        } else if code == KeyCode::Up {
            self.scroll_y = -SCROLL_STEP;
        } else if code == KeyCode::Down {
            self.scroll_y = SCROLL_STEP;
        } else if cfg!(debug_assertions) && code == KeyCode::F11 {
            p.m.end_with_status(MissionStatus::Completed);
            return true;
        } else if cfg!(debug_assertions) && code == KeyCode::F12 {
            p.m.end_with_status(MissionStatus::Failed);
            return true;
        } else if (KeyCode::F1 as i32..=KeyCode::F8 as i32).contains(&code_i) {
            // 直接選取背包中的武器
            let weapon_idx = (code_i as u8).wrapping_sub(KeyCode::F5 as i32 as u8);
            self.handle_weapon_selection(&mut p, weapon_idx, ctrl);
            return true;
        } else if code == KeyCode::D && ctrl && p.m.is_running() {
            // Ctrl + D：選取的幹員自殺。先記下選取，幹員死亡時選取會改變
            let agents_suicide = self.selection.selected_agents(p.m);
            for a in agents_suicide {
                p.m.ped_commit_suicide(a, &mut p.env);
            }
        } else {
            return false;
        }
        true
    }

    /// 滑鼠按下，對應 `handleMouseDown`。
    fn mouse_down(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, button: u8) -> bool {
        if button == MOUSE_MIDDLE_BUTTON {
            self.start_panning(ctx.sys);
            return true;
        }

        if self.base.paused {
            return true;
        }
        let Some(mut p) = parts(ctx.game) else { return true };

        if point.x < GAMEPLAY_PANEL_WIDTH {
            // Ctrl 是否按住
            let ctrl = ctx.sys.is_key_mod_state_pressed(key_mod::CTRL);

            // 先看是否點到幹員選取格
            match self.agt_sel_renderer.has_clicked_on_agent_selector(point.x, point.y) {
                SelectorEvent::SelectAgent { agent_slot } => {
                    // 點幹員改選它；按住 Ctrl 時加入或移出目前的選取
                    self.select_agent(&mut p, agent_slot, ctrl);
                }
                SelectorEvent::SelectIpa { agent_slot, ipa_type, percentage } => {
                    self.ipa_chng = Some(ipa_type);
                    self.ipa_agent_used = agent_slot;
                    Self::set_ipa_for_agent(p.m, agent_slot, ipa_type, percentage);
                }
                SelectorEvent::None => {
                    if (42 + 48..42 + 48 + 10).contains(&point.y) {
                        // 全選鈕
                        self.select_all_agents(&mut p);
                    } else if (WEAPON_SELECTOR_TOP..WEAPON_SELECTOR_TOP + 64).contains(&point.y) {
                        // 武器格
                        self.handle_click_on_weapon_selector(&mut p, ctx.sys, point, button);
                    } else if point.y > MINI_MAP_SCREEN_POS.y && button == MOUSE_LEFT_BUTTON {
                        self.handle_click_on_minimap(&mut p, point);
                    }
                }
            }
        } else {
            // 記下左鍵狀態，判斷左右鍵同按
            if button == MOUSE_LEFT_BUTTON {
                self.is_left_button_down = true;
            }

            // 左右鍵同按：攻擊性移動
            if (button == MOUSE_RIGHT_BUTTON && self.is_left_button_down)
                || (button == MOUSE_LEFT_BUTTON && self.is_player_shooting)
            {
                self.stop_shooting_event(&mut p);
                self.activate_panic_mode(p.m);

                // 一邊射擊一邊往點擊的地方走
                if let Some(aimed_at_loc_w) = self.get_aimed_at(p.m, point.x, point.y) {
                    let mut map_pt = p.m.get_map().screen_to_tile_point(
                        self.display_origin_pt.x + point.x - GAMEPLAY_PANEL_WIDTH,
                        self.display_origin_pt.y + point.y,
                    );
                    if p.m.get_walkable(&mut map_pt) {
                        self.is_player_shooting = true;
                        self.selection.move_and_shoot(p.m, &map_pt, &aimed_at_loc_w, &mut p.env);
                    }
                }
                return true;
            }

            // 點地圖
            self.handle_click_on_map(&mut p, ctx.sys, point, button);
        }
        true
    }

    /// 滑鼠移動，對應 `handleMouseMotion`。
    fn mouse_motion(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, state: u32) {
        // Tab 加滑鼠或中鍵拖曳平移
        let middle_held = (state & MOUSE_MIDDLE_BUTTON_MASK) != 0;
        let should_pan = self.tab_held || middle_held;

        if should_pan && !self.is_panning {
            // 這次的位置還是絕對座標，last_motion 剛設成中央，位移沒有意義：略過（C++ 註解）
            self.start_panning(ctx.sys);
            return;
        } else if !should_pan && self.is_panning {
            self.stop_panning(ctx.sys);
        }

        if self.is_panning {
            // 以系統給的小數位移累積，避免放大顯示時捨去造成的抖動（C++ 註解）
            let (raw_x, raw_y) = ctx.sys.last_mouse_rel_delta();
            self.mouse_pan_accum_x += raw_x * MOUSE_PAN_SPEED;
            self.mouse_pan_accum_y += raw_y * MOUSE_PAN_SPEED;

            self.scroll_x = self.mouse_pan_accum_x as i32;
            self.scroll_y = self.mouse_pan_accum_y as i32;
            self.mouse_pan_accum_x -= self.scroll_x as f32;
            self.mouse_pan_accum_y -= self.scroll_y as f32;

            let (gw, gh) = (ctx.sys.game_width(), ctx.sys.game_height());
            if let Some(m) = ctx.game.ctrl.mission() {
                if self.scroll_x != 0 {
                    self.scroll_on_x(m, gw);
                }
                if self.scroll_y != 0 {
                    self.scroll_on_y(m, gh);
                }
            }
            self.scroll_x = 0;
            self.scroll_y = 0;

            // 回到中央，下一次的位移才正確（相對模式下系統回報中央加原始位移）
            self.last_motion_x = gw / 2;
            self.last_motion_y = gh / 2;
            return;
        }

        self.last_motion_x = point.x;
        self.last_motion_y = point.y;
        // 拖曳 IPA 時鎖住滑鼠，直到放開
        if let Some(ipa_type) = self.ipa_chng
            && ctx.res.is_mouse_dragged(ctx.app)
        {
            let agent_used = self.ipa_agent_used;
            let pid = PedId(agent_used as u16);
            let Some(m) = ctx.game.ctrl.mission_mut() else { return };
            if pid.index() < m.num_peds() && m.ped(pid).shootable().is_alive() {
                let percent = self.agt_sel_renderer.get_percentage_any_x(agent_used, point.x);
                // 幹員在選取中時，所有選取的幹員一起改
                if self.selection.is_agent_selected(agent_used) {
                    for i in 0..Squad::MAX_SLOT {
                        if self.selection.is_agent_selected(i) {
                            Self::set_ipa_for_agent(m, i, ipa_type, percent);
                        }
                    }
                } else {
                    Self::set_ipa_for_agent(m, agent_used, ipa_type, percent);
                }
                return;
            }
            self.ipa_chng = None;
        }

        self.target = None;
        let Some(m) = ctx.game.ctrl.mission() else { return };
        let inrange = if point.x > GAMEPLAY_PANEL_WIDTH { self.find_target(m, point) } else { false };

        match self.target {
            Some(ObjRef::Ped(_)) | Some(ObjRef::Vehicle(_)) => {
                ctx.sys.set_cursor(if inrange { CursorKind::TargetRed } else { CursorKind::Target });
            }
            Some(ObjRef::Weapon(_)) => ctx.sys.set_cursor(CursorKind::Pickup),
            Some(ObjRef::Static(_)) => {}
            None => {
                if point.x > GAMEPLAY_PANEL_WIDTH {
                    ctx.sys.set_cursor(CursorKind::Pointer);
                } else {
                    ctx.sys.set_cursor(CursorKind::PointerYellow);
                }
            }
        }

        let Some(mut p) = parts(ctx.game) else { return };
        if point.x < GAMEPLAY_PANEL_WIDTH && self.is_player_shooting {
            self.stop_shooting_event(&mut p);
        }

        if self.is_player_shooting {
            // 更新每個射擊中幹員的方向
            if let Some(aimed_at_loc_w) = self.get_aimed_at(p.m, point.x, point.y) {
                for agent in self.selection.selected_agents(p.m) {
                    if p.m.ped(agent).is_using_weapon() {
                        // 正在射擊：更新射擊目標
                        p.m.ped_update_shooting_target(agent, &aimed_at_loc_w);
                    }
                }
            }
        }
    }
}

impl Menu<GameState> for GameplayMenu {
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
        if ctx.game.ctrl.mission().is_none() {
            log::error!(target: "GameplayMenu", "no mission to play");
            return false;
        }
        ctx.sys.set_native_aspect_ratio(true);
        let (gw, gh) = (ctx.sys.game_width(), ctx.sys.game_height());
        {
            let (Some(m), wm, counters) = ctx.game.ctrl.mission_weapons_counters() else { return false };
            m.start(wm, counters);
            // 選取第一個可選的幹員
            self.selection.set_squad(m);
            self.is_button_select_all_pressed = false;
            self.init_world_coords(m, gw, gh);
        }

        // 遊戲的調色盤
        self.mission_palette = *ctx.game.ctrl.tile_manager().get_palette();
        ctx.game.anim.set_palette(&self.mission_palette);

        {
            let GameState { ctrl, anim, .. } = &mut *ctx.game;
            let Some(m) = ctrl.mission_mut() else { return false };
            self.highlight_leader_marker(m, anim);
            self.update_markers_position(m);

            // 小地圖
            let scanner = m.get_squad().has_scanner(m.peds(), m.weapons());
            self.mm_renderer.init(m, scanner, &self.mission_palette);
            self.center_minimap_on_leader(m);
        }
        self.is_player_shooting = false;
        self.is_left_button_down = false;
        self.tab_held = false;

        // 戰場音樂
        ctx.game.music.play_song(&ctx.app.paths, MusicSong::Assassinate, true);
        ctx.res.reset_since_mouse_down();
        true
    }

    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, GameState>, elapsed: u32) -> bool {
        if self.base.paused {
            return true;
        }
        if ctx.game.ctrl.mission().is_none() {
            return true;
        }
        let mut change = false;
        self.tick_count = self.tick_count.wrapping_add(elapsed);

        if let Some(m) = ctx.game.ctrl.mission_mut()
            && m.is_running()
        {
            // 更新統計
            m.stats_mut().incr_mission_duration(elapsed);
            m.check_objectives();
        }
        self.dispatch_kernel_events(ctx);

        if !self.can_play_police_warn_sound && self.warning_timer.update(elapsed) {
            // 等一段時間才能再警告
            self.can_play_police_warn_sound = true;
        }

        // WASD 平移：速度以指數方式趨近目標速度，加減速平順
        {
            let (mut dx, mut dy) = (0.0f32, 0.0f32);
            if ctx.sys.is_key_down(KeyCode::A) {
                dx -= 1.0;
            }
            if ctx.sys.is_key_down(KeyCode::D) {
                dx += 1.0;
            }
            if ctx.sys.is_key_down(KeyCode::W) {
                dy -= 1.0;
            }
            if ctx.sys.is_key_down(KeyCode::S) {
                dy += 1.0;
            }
            let target_vx = dx * WASD_PAN_MAX_SPEED;
            let target_vy = dy * WASD_PAN_MAX_SPEED;

            // 與畫面更新率無關的指數內插
            let alpha = 1.0f32 - (-WASD_PAN_SMOOTH * elapsed as f32).exp();
            self.pan_vel_x += alpha * (target_vx - self.pan_vel_x);
            self.pan_vel_y += alpha * (target_vy - self.pan_vel_y);

            if self.pan_vel_x.abs() > 0.001 || self.pan_vel_y.abs() > 0.001 {
                self.wasd_pan_accum_x += self.pan_vel_x * elapsed as f32;
                self.wasd_pan_accum_y += self.pan_vel_y * elapsed as f32;
                let ipx = self.wasd_pan_accum_x as i32;
                let ipy = self.wasd_pan_accum_y as i32;
                if ipx != 0 {
                    self.scroll_x += ipx;
                    self.wasd_pan_accum_x -= ipx as f32;
                }
                if ipy != 0 {
                    self.scroll_y += ipy;
                    self.wasd_pan_accum_y -= ipy as f32;
                }
            }
        }

        // 捲動地圖
        {
            let (gw, gh) = (ctx.sys.game_width(), ctx.sys.game_height());
            let Some(m) = ctx.game.ctrl.mission() else { return true };
            if self.scroll_x != 0 {
                change = self.scroll_on_x(m, gw);
                self.scroll_x = 0;
            }
            if self.scroll_y != 0 {
                change = self.scroll_on_y(m, gh);
                self.scroll_y = 0;
            }
        }

        if self.tick_count.wrapping_sub(self.last_animate_tick) > 33 {
            let diff = self.tick_count.wrapping_sub(self.last_animate_tick);
            self.last_animate_tick = self.tick_count;

            if let Some(mut p) = parts(ctx.game) {
                p.m.handle_tick(elapsed, diff, &mut p.env);
            }
            self.dispatch_kernel_events(ctx);

            if let Some(m) = ctx.game.ctrl.mission_mut() {
                self.update_markers_position(m);
            }
        }

        {
            let GameState { ctrl, sound, .. } = &mut *ctx.game;
            if let Some(m) = ctrl.mission() {
                self.mm_renderer.handle_tick(elapsed, m, sound);
            }
        }

        // 更新 IPA，對應 `updateIPALevelMeters`
        if let Some(m) = ctx.game.ctrl.mission_mut() {
            let alive: Vec<PedId> = m.get_squad().alive(m.peds()).collect();
            for pid in alive {
                m.ped_mut(pid).update_all_ipa(elapsed);
            }
        }

        if change {
            // 強制更新目標
            let pt = Point2D::new(self.last_motion_x, self.last_motion_y);
            self.handle_mouse_motion(ctx, pt, 0);
        }

        self.update_mission_hint(ctx, elapsed);
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        let (gw, gh) = (ctx.sys.game_width(), ctx.sys.game_height());
        {
            let Some(m) = ctx.game.ctrl.mission() else { return };
            let anim = &ctx.game.anim;
            self.map_renderer.render(ctx.canvas, anim, ctx.game.ctrl.tile_manager(), m, self.display_origin_pt, gw, gh);
            // 只有控制面板的部分填黑，小地圖以下看得到地圖（C++ 註解）
            let panel_height = MINI_MAP_SCREEN_POS.y + MINIMAP_SIZE_PX;
            ctx.canvas.draw_fill_rect(Point2D::new(0, 0), GAMEPLAY_PANEL_WIDTH, panel_height, ctx.res.color_black);
            self.agt_sel_renderer.render(ctx.canvas, anim, &self.selection, m, &self.mission_palette);
            self.draw_select_all_button(ctx.canvas, anim);
            self.draw_mission_hint(ctx.canvas, anim, ctx.res);
            self.draw_weapon_selectors(ctx.canvas, anim, ctx.res, m);
            self.mm_renderer.render(ctx.canvas, m, &self.mission_palette);
        }

        if self.base.paused {
            self.draw_pause_panel(ctx);
        }
    }

    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, GameState>) {
        ctx.sys.set_native_aspect_ratio(false);
        if self.is_panning {
            self.is_panning = false;
            ctx.sys.set_relative_mouse_mode(false);
            ctx.sys.show_cursor();
            // 選單要關了，不必移回游標（C++ 註解）
        }
        ctx.game.music.stop_current_song();

        self.selection.clear();

        self.tick_count = 0;
        self.last_animate_tick = 0;
        self.last_motion_x = 320;
        self.last_motion_y = 240;
        self.display_origin_pt = Point2D::new(0, 0);
        self.target = None;
        self.scroll_x = 0;
        self.scroll_y = 0;
        self.base.paused = false;
        self.ipa_chng = None;
    }

    fn handle_mouse_motion(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, state: u32) {
        self.mouse_motion(ctx, point, state);
        self.dispatch_kernel_events(ctx);
    }

    fn handle_mouse_down(&mut self, ctx: &mut MenuCtx<'_, GameState>, point: Point2D, button: u8) -> bool {
        let r = self.mouse_down(ctx, point, button);
        self.dispatch_kernel_events(ctx);
        r
    }

    fn handle_mouse_up(&mut self, ctx: &mut MenuCtx<'_, GameState>, _point: Point2D, button: u8) {
        self.ipa_chng = None;

        if button == MOUSE_LEFT_BUTTON {
            self.is_left_button_down = false;
        }

        if button == MOUSE_MIDDLE_BUTTON {
            if self.is_panning && !self.tab_held {
                self.stop_panning(ctx.sys);
            }
            return;
        }

        if button == MOUSE_RIGHT_BUTTON
            && self.is_player_shooting
            && let Some(mut p) = parts(ctx.game)
        {
            self.stop_shooting_event(&mut p);
        }
        self.dispatch_kernel_events(ctx);
    }

    fn handle_key_up(&mut self, ctx: &mut MenuCtx<'_, GameState>, key: Key) {
        if key.key_code == KeyCode::Tab {
            self.tab_held = false;
            if self.is_panning {
                self.stop_panning(ctx.sys);
            }
        }
    }

    fn handle_unmapped_key(&mut self, ctx: &mut MenuCtx<'_, GameState>, key: Key) -> bool {
        let consumed = self.handle_key(ctx, key);
        self.dispatch_kernel_events(ctx);
        consumed
    }
}

impl GameplayMenu {
    /// 觸控快照（設計文件 9.6、9.7 節）：面板各區、地圖區與戰場狀態。矩形照 `handle_mouse_down`、
    /// `AgentSelectorRenderer::has_clicked_on_agent_selector` 的判定；面板座標不經 `map_y`（同引擎）。
    /// 目標的命中框照 [`Self::find_target`]，換成畫布座標並只留與地圖區相交的部分。
    pub(crate) fn touch_extras(&self, game: &GameState, snap: &mut fs_touch::TouchSnapshot) {
        use fs_touch::{BattleSnapshot, Rect, Target, TargetKind, TouchZone, ZoneFlags, ZoneKind};
        let (canvas_w, canvas_h) = (i32::from(snap.canvas.0), i32::from(snap.canvas.1));
        let base_id = crate::touch::EXTRA_ZONE_ID_BASE;
        let push = |snap: &mut fs_touch::TouchSnapshot, id: u32, rect: Rect, kind: ZoneKind| {
            snap.zones.push(TouchZone { id: base_id + id, rect, kind, flags: ZoneFlags::NONE, label: None });
        };
        for n in 0..4u8 {
            let x = i32::from(n & 1) * 64;
            let y = i32::from(n >> 1) * 100;
            push(snap, u32::from(n), Rect::new(x, y, 64, 46), ZoneKind::AgentSlot(n));
            for ipa in 0..3u8 {
                let (x, y, w, h) = AgentSelectorRenderer::ipa_bar_bounds(usize::from(n), ipa);
                push(
                    snap,
                    4 + u32::from(n) * 3 + u32::from(ipa),
                    Rect::new(x, y, w, h),
                    ZoneKind::IpaBar { agent: n, ipa },
                );
            }
        }
        push(snap, 16, Rect::new(0, 42 + 48, GAMEPLAY_PANEL_WIDTH, 10), ZoneKind::SelectAll);
        for i in 0..8u8 {
            let (col, row) = (i32::from(i % 4), i32::from(i / 4));
            push(
                snap,
                17 + u32::from(i),
                Rect::new(32 * col, WEAPON_SELECTOR_TOP + 32 * row, 32, 32),
                ZoneKind::WeaponCell(i),
            );
        }
        let mm_top = MINI_MAP_SCREEN_POS.y + 1;
        push(
            snap,
            25,
            Rect::new(0, mm_top, MINIMAP_SIZE_PX, MINI_MAP_SCREEN_POS.y + MINIMAP_SIZE_PX - mm_top),
            ZoneKind::Minimap,
        );
        let map_view = Rect::new(GAMEPLAY_PANEL_WIDTH, 0, canvas_w - GAMEPLAY_PANEL_WIDTH, canvas_h);
        push(snap, 26, map_view, ZoneKind::MapView);

        let Some(m) = game.ctrl.mission() else { return };
        let mut battle = BattleSnapshot {
            paused: self.base.is_paused(),
            ended: m.completed() || m.failed(),
            ..BattleSnapshot::default()
        };
        for i in 0..Squad::MAX_SLOT {
            if self.selection.is_agent_selected(i) {
                battle.selected |= 1 << i;
            }
            if m.get_squad().member(i).is_some_and(|p| m.ped(p).shootable().is_alive()) {
                battle.alive |= 1 << i;
            }
        }
        // 世界畫面座標換成畫布座標，只留與地圖區相交的部分
        let origin = self.display_origin_pt;
        let mut add_target = |px: i32, py: i32, w: i32, h: i32, kind: TargetKind| {
            let x0 = (px - origin.x + GAMEPLAY_PANEL_WIDTH).max(map_view.x);
            let y0 = (py - origin.y).max(0);
            let x1 = (px - origin.x + GAMEPLAY_PANEL_WIDTH + w).min(map_view.x + map_view.w);
            let y1 = (py - origin.y + h).min(canvas_h);
            if x1 > x0 && y1 > y0 {
                battle.targets.push(Target { rect: Rect::new(x0, y0, x1 - x0, y1 - y0), kind });
            }
        };
        let map = m.get_map();
        for i in m.get_squad().size()..m.num_peds() {
            let p = m.ped(PedId(i as u16));
            if p.shootable().is_alive() && p.base().is_drawable() {
                let b = p.base();
                let sc = map.tile_to_screen_point(b.position());
                let py = sc.y - (1 + b.tile_z()) * TILE_HEIGHT / 3 - (b.off_z() * TILE_HEIGHT / 3) / 128;
                add_target(sc.x - 10, py, 21, 34, TargetKind::Ped);
            }
        }
        for v in m.vehicles() {
            if v.shootable().is_alive() && v.get_type() != VEHICLE_TYPE_TRAIN_HEAD {
                let b = v.base();
                let sc = map.tile_to_screen_point(b.position());
                add_target(sc.x - 20, sc.y - 10 - b.tile_z() * TILE_HEIGHT / 3, 40, 32, TargetKind::Vehicle);
            }
        }
        for &wid in m.weapons_on_ground() {
            let w = m.weapon(wid);
            if w.base().is_drawable() {
                let b = w.base();
                let sc = map.tile_to_screen_point(b.position());
                let py = sc.y + 4 - b.tile_z() * TILE_HEIGHT / 3 - (b.off_z() * TILE_HEIGHT / 3) / 128;
                add_target(sc.x - 10, py, 20, 15, TargetKind::Weapon);
            }
        }
        snap.battle = Some(battle);
    }
}
