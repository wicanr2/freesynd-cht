// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/menus/menu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/menus/menu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 選單的 trait、共通欄位與泛用處理函式（ADR 0005）。
//!
//! | C++ | Rust |
//! |---|---|
//! | `class Menu` 的虛擬函式 `handle*` | trait [`Menu`] 的鉤子，預設實作與 C++ 相同 |
//! | `Menu` 的成員 `statics_`、`actions_`、`hotKeys_`、`group_`、`focusedWgId_`、`pCaptureInput_`、`isCachable_`、`paused_`、`cursorOnShow_`、`needBackground_` | [`MenuBase`] |
//! | `Menu` 的非虛擬函式 `keyEvent`、`mouseDownEvent`、`render`、`leave`… | 本檔的 `key_event`、`mouse_down_event`、`render`、`leave`…，由 `MenuManager` 呼叫 |
//! | `add*()` widget 工廠 | [`MenuBase::add_static`] 等，HD 設定檔下 y 先經 [`map_y`] 映射 |
//! | 處理函式中的 `g_System`、`g_Ctx`、`menu_manager_->`… | [`MenuCtx`] 的欄位 |
//! | `Menu::mapY`（HD 分支） | [`crate::common::map_y`] |

use std::collections::HashMap;

use crate::app_context::AppContext;
use crate::common::{Point2D, map_y};
use crate::gfx::canvas::Canvas;
use crate::gfx::font_manager::FontSize;
use crate::io::keys::{Key, KeyCode, key_mod};
use crate::menus::audio::MenuAudio;
use crate::menus::fli_menu::FliMenu;
use crate::menus::menu_manager::MenuResources;
use crate::menus::navigation::Navigation;
use crate::menus::widget::{
    ActionWidget, ListBox, MenuText, OptionWidget, TeamListBox, TextField, ToggleAction, UiEnv, WidgetId,
};
use crate::system::System;

/// 不指向任何選單，對應 `Menu::kMenuIdNoMenu`。
pub const MENU_ID_NO_MENU: i32 = -1;
/// 登出選單，對應 `Menu::kMenuIdLogout`。
pub const MENU_ID_LOGOUT: i32 = 6;
/// 轉場 FLI 選單，對應 `Menu::kMenuIdFliTransition`。
pub const MENU_ID_FLI_TRANSITION: i32 = 99;
/// 滑鼠左鍵，對應 `Menu::kMouseLeftButton`。
pub const MOUSE_LEFT_BUTTON: u8 = 1;
/// 滑鼠中鍵（滾輪按下），對應 `Menu::kMouseMiddleButton`。
pub const MOUSE_MIDDLE_BUTTON: u8 = 2;
/// 中鍵按住的狀態遮罩，對應 `Menu::kMouseMiddleButtonMask`（SDL_BUTTON_MMASK）。
pub const MOUSE_MIDDLE_BUTTON_MASK: u32 = 2;
/// 滑鼠右鍵，對應 `Menu::kMouseRightButton`。
pub const MOUSE_RIGHT_BUTTON: u8 = 3;

/// 選單顯示時的游標，對應 `Menu::CursorType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorType {
    /// 不顯示游標。
    NoCursor,
    /// 選單游標。
    MenuCursor,
    /// 戰場游標。
    GameplayCursor,
}

/// 動作的附帶內容，取代 C++ `ActionDesc::ctx` 的 `void *`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionCtx {
    /// 按鈕、切換鈕：C++ 傳 `NULL`。
    None,
    /// 清單被點到的行號。C++ 傳 `std::pair<int, void *>(行號, 元素)`；元素由選單以行號向自己的模型取得。
    ListLine(i32),
}

/// 被觸發的動作，對應 `Menu::ActionDesc`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionDesc {
    /// 觸發的 widget。
    pub id: WidgetId,
    pub ctx: ActionCtx,
}

/// 處理函式的情境參數，取代 C++ 處理函式中的全域單例與 `menu_manager_`（ADR 0005 第 3 點）。
pub struct MenuCtx<'a, G> {
    /// 選單資源：選單 sprite、字型、logo、背景、選單色、滑鼠按下計時。對應 `menu_manager_->` 的大部分。
    pub res: &'a mut MenuResources,
    /// 設定與語言檔，對應 `g_Ctx`。
    pub app: &'a mut AppContext,
    /// game 層狀態，對應 `g_gameCtrl`、`g_Session`、kernel 各 Manager、`g_SoundMgr`、`g_MusicMgr`。
    pub game: &'a mut G,
    /// 平台服務，對應 `g_System` 中與繪圖無關的部分。
    pub sys: &'a mut dyn System,
    /// 本幀的畫布，對應 `g_System.draw*`。
    pub canvas: &'a mut Canvas,
    /// 切換選單與結束要求，對應 `menu_manager_->gotoMenu` 與 `QuitEvent`。
    pub nav: &'a mut Navigation,
}

impl<'a, G> MenuCtx<'a, G> {
    /// 建立或改動 widget 用的環境。
    pub fn env(&self) -> UiEnv<'_> {
        UiEnv::new(self.res, self.app)
    }

    /// 對應 `menu_manager_->gotoMenu(menu_id)`。
    pub fn goto_menu(&mut self, menu_id: i32) {
        self.nav.goto_menu(menu_id);
    }

    /// 對應 `Menu::getMessage`。
    pub fn get_message(&self, id: &str) -> String {
        self.app.get_message(id)
    }
}

impl<'a, G: MenuAudio> MenuCtx<'a, G> {
    /// 音效與音樂，對應 `g_SoundMgr`、`g_MusicMgr`。
    pub fn audio(&mut self) -> &mut dyn MenuAudio {
        self.game
    }
}

/// 選單，對應 C++ `class Menu` 的虛擬函式。`G` 是 game 層的狀態型別。
///
/// 實作者持有一個 [`MenuBase`]，在建構時以它的 `add_*` 建立 widget，並覆寫需要的鉤子。
/// 鉤子的呼叫時機與 C++ 相同，由 `MenuManager` 與本檔的泛用函式決定。
pub trait Menu<G> {
    fn base(&self) -> &MenuBase;
    fn base_mut(&mut self) -> &mut MenuBase;

    /// 開場動畫播完、第一次繪製之前呼叫。回傳假時選單被銷毀，改顯示登出選單。對應 `handleBeforeShow`。
    fn handle_before_show(&mut self, _ctx: &mut MenuCtx<'_, G>) -> bool {
        true
    }
    /// 每幀呼叫。回傳假時顯示 `res.last_error` 並前往登出選單。對應 `handleTick`。
    fn handle_tick(&mut self, _ctx: &mut MenuCtx<'_, G>, _elapsed: u32) -> bool {
        true
    }
    /// 每次繪製時，在 widget 畫完後呼叫。對應 `handleRender`。
    fn handle_render(&mut self, _ctx: &mut MenuCtx<'_, G>) {}
    /// 離場動畫播放前、選單關閉時呼叫。對應 `handleLeave`。
    fn handle_leave(&mut self, _ctx: &mut MenuCtx<'_, G>) {}
    /// 按鈕或清單被觸發。對應 `handleAction`。
    fn handle_action(&mut self, _ctx: &mut MenuCtx<'_, G>, _action: &ActionDesc) {}
    /// 滑鼠按下。回傳真表示選單已處理，不再傳給 widget。對應 `handleMouseDown`。
    fn handle_mouse_down(&mut self, _ctx: &mut MenuCtx<'_, G>, _point: Point2D, _button: u8) -> bool {
        false
    }
    /// 對應 `handleMouseUp`。
    fn handle_mouse_up(&mut self, _ctx: &mut MenuCtx<'_, G>, _point: Point2D, _button: u8) {}
    /// 對應 `handleMouseMotion`。在 widget 焦點更新之前呼叫。
    fn handle_mouse_motion(&mut self, _ctx: &mut MenuCtx<'_, G>, _point: Point2D, _state: u32) {}
    /// 沒有對應到快速鍵的按鍵。回傳真表示已處理，否則執行預設按鍵（Esc 回上層、F9、F10、+、-）。
    /// 對應 `handleUnMappedKey`。
    fn handle_unmapped_key(&mut self, _ctx: &mut MenuCtx<'_, G>, _key: Key) -> bool {
        false
    }
    /// 放開修飾鍵。對應 `handleKeyUp`。
    fn handle_key_up(&mut self, _ctx: &mut MenuCtx<'_, G>, _key: Key) {}
    /// 應用程式指令（[`crate::system::Event::App`]）。C++ 沒有對應（Rust 版新增）；預設不處理。
    fn handle_app_command(&mut self, _ctx: &mut MenuCtx<'_, G>, _cmd: u32) {}

    /// 這個選單是 [`FliMenu`] 時回傳它，取代 C++ 的 `dynamic_cast<FliMenu *>`。
    fn fli_menu_mut(&mut self) -> Option<&mut FliMenu> {
        None
    }

    /// 給平台層以外的唯讀查詢（例如觸控快照）向下轉型成具體選單。C++ 沒有對應（Rust 版新增）；預設不提供。
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// 選單的共通欄位與 widget，對應 C++ `Menu` 的資料成員（ADR 0005 第 4 點）。
#[derive(Debug, Clone)]
pub struct MenuBase {
    id: i32,
    parent_id: i32,
    statics: Vec<MenuText>,
    actions: Vec<ActionWidget>,
    hot_keys: HashMap<KeyCode, WidgetId>,
    /// 互斥的切換鈕群組，對應 `group_`。
    group: Vec<WidgetId>,
    /// 目前有焦點的 widget，-1 表示沒有。
    focused_wg_id: WidgetId,
    /// 目前接收按鍵的文字欄位。
    capture_input: Option<WidgetId>,
    /// 離開後仍留在快取。預設真。
    pub is_cachable: bool,
    /// 只有戰場選單使用：暫停時不處理快速鍵。
    pub paused: bool,
    /// 顯示時的游標。預設不顯示。
    pub cursor_on_show: CursorType,
    /// 顯示時要畫背景快照（轉場 FLI 的最後一格）。
    need_background: bool,
    /// widget id 計數器。
    widget_cnt: WidgetId,
}

impl MenuBase {
    /// 對應 `Menu(menuManager, id, parentId, needsBackground)`。`parent_id` 是按 Esc 時回到的選單。
    pub fn new(id: i32, parent_id: i32, needs_background: bool) -> MenuBase {
        MenuBase {
            id,
            parent_id,
            statics: Vec::new(),
            actions: Vec::new(),
            hot_keys: HashMap::new(),
            group: Vec::new(),
            focused_wg_id: -1,
            capture_input: None,
            is_cachable: true,
            paused: false,
            cursor_on_show: CursorType::NoCursor,
            need_background: needs_background,
            widget_cnt: 0,
        }
    }

    /// 對應 `getId`。
    pub fn id(&self) -> i32 {
        self.id
    }

    /// 按 Esc 時回到的選單。
    pub fn parent_id(&self) -> i32 {
        self.parent_id
    }

    /// 對應 `doNeedBackground`。
    pub fn need_background(&self) -> bool {
        self.need_background
    }

    fn next_widget_id(&mut self) -> WidgetId {
        self.widget_cnt += 1;
        self.widget_cnt
    }

    /// 靜態文字，寬度隨文字。`text` 以 `#` 開頭時取語言檔字串。對應 `addStatic(x, y, text, size, highlighted)`。
    pub fn add_static(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        text: &str,
        size: FontSize,
        highlighted: bool,
    ) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        self.statics.push(MenuText::new(env, id, x, y, text, size, highlighted, true));
        id
    }

    /// 固定寬度、置中的靜態文字。對應 `addStatic(x, y, width, text, size, highlighted)`。
    pub fn add_static_width(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        width: i32,
        text: &str,
        size: FontSize,
        highlighted: bool,
    ) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        self.statics.push(MenuText::with_width(env, id, x, y, width, text, size, highlighted, true, true));
        id
    }

    /// 按鈕，可見、文字置中、沒有圖示。對應 `addOption(x, y, width, height, text, size, to)`；
    /// `to` 為 [`MENU_ID_NO_MENU`] 時按下不切換選單。
    pub fn add_option(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        text: &str,
        size: FontSize,
        to: i32,
    ) -> WidgetId {
        self.add_option_ex(env, x, y, width, height, text, size, to, true, true, 0, 0)
    }

    /// 按鈕，全部參數。對應 `addOption(x, y, width, height, text, size, to, visible, centered, dark_widget, light_widget)`。
    /// 標籤裡 `&` 之後的英文字母登記為快速鍵。`dark_widget` 為 0 表示沒有圖示。
    pub fn add_option_ex(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        text: &str,
        size: FontSize,
        to: i32,
        visible: bool,
        centered: bool,
        dark_widget: i32,
        light_widget: i32,
    ) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        let text_id = self.next_widget_id();
        let option = OptionWidget::new(
            env,
            id,
            text_id,
            x,
            y,
            width,
            height,
            text,
            size,
            to,
            visible,
            centered,
            dark_widget,
            light_widget,
        );
        if option.is_hot_key_defined() {
            // 標籤已經帶快速鍵
            self.register_hot_key(option.hot_key_code(), id);
        }
        self.actions.push(ActionWidget::Option(option));
        id
    }

    /// 只有圖示沒有文字的按鈕，大小取暗色圖示放大兩倍。對應 `addImageOption`。
    pub fn add_image_option(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        dark_widget: i32,
        light_widget: i32,
        visible: bool,
    ) -> WidgetId {
        let y = map_y(y);
        // C++ 對不存在的 sprite 取值會當機；Rust 版寬高記為 0。
        let (w, h) = env.res.menu_sprites().sprite(dark_widget).map_or((0, 0), |s| (s.width() * 2, s.height() * 2));
        let id = self.next_widget_id();
        let text_id = self.next_widget_id();
        let option = OptionWidget::new(
            env,
            id,
            text_id,
            x,
            y,
            w,
            h,
            "",
            FontSize::Size1,
            MENU_ID_NO_MENU,
            visible,
            true,
            dark_widget,
            light_widget,
        );
        self.actions.push(ActionWidget::Option(option));
        id
    }

    /// 切換鈕，加入本選單的群組。對應 `addToggleAction`。
    pub fn add_toggle_action(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        text: &str,
        size: FontSize,
        selected: bool,
    ) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        let text_id = self.next_widget_id();
        self.actions
            .push(ActionWidget::Toggle(ToggleAction::new(env, id, text_id, x, y, width, height, text, size, selected)));
        self.group.push(id);
        id
    }

    /// 清單，字型 SIZE_1。對應 `addListBox`；回傳 id，以 [`list_box_mut`](Self::list_box_mut) 取得。
    pub fn add_list_box(&mut self, x: i32, y: i32, width: i32, height: i32, visible: bool) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        self.actions.push(ActionWidget::ListBox(ListBox::new(id, x, y, width, height, FontSize::Size1, visible)));
        id
    }

    /// 隊伍清單，字型 SIZE_1。對應 `addTeamListBox`。
    pub fn add_team_list_box(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        visible: bool,
    ) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        let title_id = self.next_widget_id();
        self.actions.push(ActionWidget::TeamListBox(TeamListBox::new(
            env,
            id,
            title_id,
            x,
            y,
            width,
            height,
            FontSize::Size1,
            visible,
        )));
        id
    }

    /// 文字欄位。對應 `addTextField(x, y, width, height, size, maxSize, displayEmpty, visible)`。
    pub fn add_text_field(
        &mut self,
        env: &UiEnv,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        size: FontSize,
        max_size: usize,
        display_empty: bool,
        visible: bool,
    ) -> WidgetId {
        let y = map_y(y);
        let id = self.next_widget_id();
        let text_id = self.next_widget_id();
        self.actions.push(ActionWidget::TextField(TextField::new(
            env,
            id,
            text_id,
            x,
            y,
            width,
            height,
            size,
            max_size,
            display_empty,
            visible,
        )));
        id
    }

    /// 所有靜態文字，依建立順序。
    pub fn statics(&self) -> &[MenuText] {
        &self.statics
    }

    /// 所有會回應輸入的 widget，依建立順序（也是滑鼠判定的順序）。
    pub fn actions(&self) -> &[ActionWidget] {
        &self.actions
    }

    /// 對應 `getStatic`。
    pub fn get_static(&self, static_id: WidgetId) -> Option<&MenuText> {
        self.statics.iter().find(|m| m.id() == static_id)
    }

    /// 對應 `getStatic`（可變）。
    pub fn static_mut(&mut self, static_id: WidgetId) -> Option<&mut MenuText> {
        self.statics.iter_mut().find(|m| m.id() == static_id)
    }

    /// 對應 `getActionWidget`。
    pub fn action(&self, id: WidgetId) -> Option<&ActionWidget> {
        self.actions.iter().find(|a| a.id() == id)
    }

    /// 對應 `getActionWidget`（可變）。
    pub fn action_mut(&mut self, id: WidgetId) -> Option<&mut ActionWidget> {
        self.actions.iter_mut().find(|a| a.id() == id)
    }

    /// 對應 `getOption`：一般按鈕與切換鈕。
    pub fn option(&self, id: WidgetId) -> Option<&OptionWidget> {
        self.action(id).and_then(ActionWidget::as_option)
    }

    /// 對應 `getOption`（可變）。
    pub fn option_mut(&mut self, id: WidgetId) -> Option<&mut OptionWidget> {
        self.action_mut(id).and_then(ActionWidget::as_option_mut)
    }

    pub fn toggle(&self, id: WidgetId) -> Option<&ToggleAction> {
        match self.action(id) {
            Some(ActionWidget::Toggle(t)) => Some(t),
            _ => None,
        }
    }

    /// 清單；隊伍清單也算（取它的清單部分）。
    pub fn list_box(&self, id: WidgetId) -> Option<&ListBox> {
        self.action(id).and_then(ActionWidget::as_list_box)
    }

    pub fn list_box_mut(&mut self, id: WidgetId) -> Option<&mut ListBox> {
        self.action_mut(id).and_then(ActionWidget::as_list_box_mut)
    }

    pub fn team_list_box(&self, id: WidgetId) -> Option<&TeamListBox> {
        match self.action(id) {
            Some(ActionWidget::TeamListBox(t)) => Some(t),
            _ => None,
        }
    }

    pub fn team_list_box_mut(&mut self, id: WidgetId) -> Option<&mut TeamListBox> {
        match self.action_mut(id) {
            Some(ActionWidget::TeamListBox(t)) => Some(t),
            _ => None,
        }
    }

    pub fn text_field(&self, id: WidgetId) -> Option<&TextField> {
        match self.action(id) {
            Some(ActionWidget::TextField(t)) => Some(t),
            _ => None,
        }
    }

    pub fn text_field_mut(&mut self, id: WidgetId) -> Option<&mut TextField> {
        match self.action_mut(id) {
            Some(ActionWidget::TextField(t)) => Some(t),
            _ => None,
        }
    }

    /// 把按鍵對應到按鈕。`Unknown` 與 `Text` 不登記。對應 `registerHotKey`。
    pub fn register_hot_key(&mut self, code: KeyCode, opt_id: WidgetId) {
        if code != KeyCode::Unknown && code != KeyCode::Text {
            self.hot_keys.insert(code, opt_id);
        }
    }

    /// 快速鍵對應的按鈕。
    pub fn hot_key(&self, code: KeyCode) -> Option<WidgetId> {
        self.hot_keys.get(&code).copied()
    }

    /// 所有快速鍵，依元件代號再依鍵碼排序（`HashMap` 的走訪順序不固定）。Rust 版新增，給觸控快照用。
    pub fn hot_keys(&self) -> Vec<(KeyCode, WidgetId)> {
        let mut v: Vec<(KeyCode, WidgetId)> = self.hot_keys.iter().map(|(k, w)| (*k, *w)).collect();
        v.sort_by_key(|(k, w)| (*w, *k as i32));
        v
    }

    /// 選取群組中的 `id`，其餘取消，對應 `selectToggleAction`（`Group::selectButton`）。
    pub fn select_toggle_action(&mut self, id: WidgetId) {
        for i in 0..self.group.len() {
            let gid = self.group[i];
            if let Some(ActionWidget::Toggle(t)) = self.actions.iter_mut().find(|a| a.id() == gid) {
                t.set_selected(t.id() == id);
            }
        }
    }

    /// 指定接收按鍵的文字欄位，`None` 表示取消，對應 `captureInputBy`。
    /// 換欄位時先通知原欄位失去焦點；指定的欄位每次都會收到取得焦點（游標移到結尾），即使與原本相同。
    pub fn capture_input_by(&mut self, sys: &mut dyn System, text_field: Option<WidgetId>) {
        if text_field != self.capture_input
            && let Some(prev) = self.capture_input
            && let Some(tf) = self.text_field_mut(prev)
        {
            tf.handle_capture_lost(sys);
        }
        self.capture_input = text_field;
        if let Some(id) = text_field
            && let Some(tf) = self.text_field_mut(id)
        {
            tf.handle_capture_gained(sys);
        }
    }

    /// 目前接收按鍵的文字欄位。
    pub fn captured_input(&self) -> Option<WidgetId> {
        self.capture_input
    }

    /// 目前有焦點的 widget，-1 表示沒有。
    pub fn focused_widget(&self) -> WidgetId {
        self.focused_wg_id
    }

    /// 對應 `isPaused`。
    pub fn is_paused(&self) -> bool {
        self.paused
    }
}

/// 對應 `Menu::render`：先畫可見的靜態文字，再畫可見的 widget，最後呼叫 `handle_render`。
pub fn render<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>) {
    for m in &menu.base().statics {
        if m.is_visible() {
            m.draw(ctx.res, ctx.canvas);
        }
    }
    for a in &menu.base().actions {
        if a.action_base().is_visible() {
            a.draw(ctx.res, ctx.canvas);
        }
    }
    menu.handle_render(ctx);
}

/// 對應 `Menu::leave`：清除焦點與輸入焦點，再交給 `handle_leave`。
pub fn leave<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>) {
    let base = menu.base_mut();
    // 有 widget 持有焦點就清掉
    if base.focused_wg_id != -1 {
        let f = base.focused_wg_id;
        if let Some(a) = base.action_mut(f) {
            a.handle_focus_lost();
        }
        base.focused_wg_id = -1;
    }
    // 清掉輸入焦點
    if let Some(cap) = base.capture_input.take()
        && let Some(tf) = base.text_field_mut(cap)
    {
        tf.handle_capture_lost(ctx.sys);
    }
    menu.handle_leave(ctx);
}

/// 執行按鈕的動作，對應 `Option::executeAction`（切換鈕先做 `ToggleAction::executeAction` 的群組選取）：
/// 按鈕可見時呼叫 `handle_action`，然後若有指定 `to` 就切換選單。
pub fn execute_action<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>, id: WidgetId) {
    let (is_toggle, visible, to) = match menu.base().action(id) {
        Some(ActionWidget::Option(o)) => (false, o.is_visible(), o.to()),
        Some(ActionWidget::Toggle(t)) => (true, t.is_visible(), t.to()),
        _ => return,
    };
    if is_toggle {
        // 取消群組內其他按鈕，選取這一個
        menu.base_mut().select_toggle_action(id);
    }
    if visible {
        menu.handle_action(ctx, &ActionDesc { id, ctx: ActionCtx::None });
    }
    if to != MENU_ID_NO_MENU {
        ctx.nav.goto_menu(to);
    }
}

/// 對應 `Menu::keyEvent`：先給有輸入焦點的文字欄位，再找快速鍵，最後給選單；選單沒處理時執行預設按鍵。
pub fn key_event<G: MenuAudio, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>, key: Key) {
    // 先給持有游標的文字欄位
    if let Some(cap) = menu.base().capture_input {
        let env = UiEnv::new(ctx.res, ctx.app);
        if let Some(tf) = menu.base_mut().text_field_mut(cap)
            && tf.handle_key(&env, key)
        {
            return;
        }
    }

    if !menu.base().paused {
        // 再找對應的快速鍵
        if let Some(opt_id) = menu.base().hot_key(key.key_code)
            && let Some(o) = menu.base().option(opt_id)
            && o.is_visible()
            && o.is_widget_enabled()
        {
            execute_action(menu, ctx, opt_id);
            return;
        }
    }

    // 最後給選單
    if !menu.handle_unmapped_key(ctx, key) {
        // 選單沒有用掉這個鍵：Esc 回到上層選單
        match key.key_code {
            KeyCode::Escape => {
                let parent = menu.base().parent_id;
                ctx.nav.goto_menu(parent);
            }
            // 音樂開關
            KeyCode::F9 => ctx.game.toggle_music(),
            // 音效開關
            KeyCode::F10 => ctx.game.toggle_sound(),
            // Shift + '+' 調音樂，'+' 調音效
            KeyCode::Plus => {
                if ctx.sys.is_key_mod_state_pressed(key_mod::SHIFT) {
                    ctx.game.increase_music_volume();
                } else {
                    ctx.game.increase_sound_volume();
                }
            }
            KeyCode::Minus => {
                if ctx.sys.is_key_mod_state_pressed(key_mod::SHIFT) {
                    ctx.game.decrease_music_volume();
                } else {
                    ctx.game.decrease_sound_volume();
                }
            }
            _ => {}
        }
    }
}

/// 對應 `Menu::keyUpEvent`。
pub fn key_up_event<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>, key: Key) {
    menu.handle_key_up(ctx, key);
}

/// 對應 `Menu::mouseMotionEvent`：先給選單，再更新 widget 焦點並把事件交給游標下的 widget。
pub fn mouse_motion_event<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>, point: Point2D, state: u32) {
    menu.handle_mouse_motion(ctx, point, state);

    let base = menu.base_mut();
    // 目前有焦點的 widget 是否失去焦點
    if base.focused_wg_id != -1 {
        let f = base.focused_wg_id;
        let mut lost = false;
        if let Some(a) = base.action_mut(f) {
            let ab = a.action_base();
            if !ab.is_mouse_over(point) || !ab.is_visible() {
                a.handle_focus_lost();
                lost = true;
            }
        }
        if lost {
            base.focused_wg_id = -1;
        }
    }

    // 游標是否在某個 widget 上
    for a in base.actions.iter_mut() {
        let ab = a.action_base();
        if !ab.is_visible() || !ab.is_widget_enabled() {
            // 不可見或停用的 widget 不算
            continue;
        }
        if ab.is_mouse_over(point) {
            if a.id() != base.focused_wg_id {
                // 這個 widget 取得焦點
                a.handle_focus_gained();
                base.focused_wg_id = a.id();
            }
            // 把事件交給 widget
            a.handle_mouse_motion(point, state);
            return;
        }
    }
}

/// 對應 `Menu::mouseDownEvent`：先給選單，選單沒處理時交給游標下第一個可見且啟用的 widget。
pub fn mouse_down_event<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>, point: Point2D, button: u8) {
    // 先給選單
    if menu.handle_mouse_down(ctx, point, button) {
        // 選單已處理，不再給 widget
        return;
    }

    // 選單沒處理，給 widget 一個機會
    enum Hit {
        Option,
        List(Option<i32>),
        TextField,
    }
    let hit = menu.base().actions.iter().find_map(|a| {
        let ab = a.action_base();
        if !(ab.is_visible() && ab.is_widget_enabled() && ab.is_mouse_over(point)) {
            return None;
        }
        let kind = match a {
            ActionWidget::Option(_) | ActionWidget::Toggle(_) => Hit::Option,
            ActionWidget::ListBox(_) | ActionWidget::TeamListBox(_) => Hit::List(a.list_mouse_down_line()),
            ActionWidget::TextField(_) => Hit::TextField,
        };
        Some((a.id(), kind))
    });
    let Some((id, kind)) = hit else { return };
    match kind {
        Hit::Option => execute_action(menu, ctx, id),
        Hit::List(line) => {
            // 把被點到的行號交給選單
            if let Some(line) = line {
                menu.handle_action(ctx, &ActionDesc { id, ctx: ActionCtx::ListLine(line) });
            }
        }
        Hit::TextField => {
            menu.base_mut().capture_input_by(ctx.sys, Some(id));
            let env = UiEnv::new(ctx.res, ctx.app);
            if let Some(tf) = menu.base_mut().text_field_mut(id) {
                tf.place_caret(&env, point);
            }
        }
    }
}

/// 對應 `Menu::mouseUpEvent`。
pub fn mouse_up_event<G, M: Menu<G> + ?Sized>(menu: &mut M, ctx: &mut MenuCtx<'_, G>, point: Point2D, button: u8) {
    menu.handle_mouse_up(ctx, point, button);
}
