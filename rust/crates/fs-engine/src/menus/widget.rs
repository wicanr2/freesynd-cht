// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/menus/widget.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/menus/widget.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 選單上的元件：靜態文字 [`MenuText`]、按鈕 [`OptionWidget`]（C++ `Option`）、切換鈕 [`ToggleAction`]、
//! 清單 [`ListBox`]、隊伍清單 [`TeamListBox`]、文字欄位 [`TextField`]。
//!
//! # 與 C++ 結構的對應（ADR 0005 第 5、6 點）
//!
//! - widget 由 [`MenuBase`](crate::menus::MenuBase) 持有，以 [`WidgetId`] 指稱，不持有所屬選單的參照。
//!   C++ widget 回呼選單（`getPeer()->handleAction`、`gotoMenu`、`captureInputBy`）的地方，
//!   由 `menu.rs` 的泛用函式在 widget 處理完後代為呼叫，順序與 C++ 相同。
//! - C++ 的繼承以 `Deref` 表達：[`OptionWidget`]、[`ListBox`]、[`TextField`] 解參照成 [`ActionBase`]
//!   （位置、可見、啟用），[`ToggleAction`] 解參照成 [`OptionWidget`]，[`TeamListBox`] 解參照成 [`ListBox`]。
//! - 字型以 [`FontSize`] 記錄，繪製與量寬時經 [`MenuResources`] 取得；建立與改字時需要的字型與語言檔
//!   以 [`UiEnv`] 傳入。
//! - `ListBox` 不觀察 `SequenceModel`。模型留在 game 或 kernel 層，模型改變後由選單呼叫
//!   [`ListBox::set_model_lines`]（或 [`ListBox::set_model`]），等同 C++ 的 `setModel` 與 `handleModelChanged`。
//! - `TextField::emptyLbl_` 是 C++ 的靜態成員，所有文字欄位共用；Rust 版放在
//!   [`MenuResources::text_field_empty_label`]。
//! - widget id 由各選單自己的計數器配發（C++ 為全域計數器），只保證在同一個選單內唯一。

use crate::app_context::AppContext;
use crate::common::{Color, Point2D};
use crate::gfx::canvas::Canvas;
use crate::gfx::font_manager::FontSize;
use crate::io::keys::{Key, KeyCode};
use crate::menus::format::{FormatArg, c_format};
use crate::menus::menu_manager::MenuResources;
use crate::system::System;
use fs_utils::misc::seq_model::SequenceModel;

/// widget 的識別碼，對應 C++ `Widget::getId()`。
pub type WidgetId = i32;

/// 建立 widget 與改字時需要的環境：字型（量寬）、選單 sprite 與調色盤、語言檔（解析 `#KEY`）。
#[derive(Clone, Copy)]
pub struct UiEnv<'a> {
    pub res: &'a MenuResources,
    pub app: &'a AppContext,
}

impl<'a> UiEnv<'a> {
    pub fn new(res: &'a MenuResources, app: &'a AppContext) -> UiEnv<'a> {
        UiEnv { res, app }
    }

    /// `#` 開頭時改取語言檔字串，對應 widget 內 `lbl.find_first_of('#') == 0` 的處理。
    pub fn resolve(&self, text: &str) -> String {
        match text.strip_prefix('#') {
            Some(key) => self.app.get_message(key),
            None => text.to_string(),
        }
    }

    /// 文字寬度，對應 `MenuFont::textWidth(text)`（`x2` 預設為真）。
    fn text_width(&self, size: FontSize, text: &str) -> i32 {
        self.res.menu_text_width(size, text, true)
    }

    /// 文字高度，對應 `MenuFont::textHeight()`（`x2` 預設為真）。
    fn text_height(&self, size: FontSize) -> i32 {
        self.res.menu_text_height(size, true)
    }
}

/// 所有 widget 共有的位置、大小與可見狀態，對應 C++ `Widget`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetBase {
    id: WidgetId,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    visible: bool,
}

impl WidgetBase {
    pub(crate) fn new(id: WidgetId, x: i32, y: i32, width: i32, height: i32, visible: bool) -> WidgetBase {
        WidgetBase { id, x, y, width, height, visible }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }
    pub fn x(&self) -> i32 {
        self.x
    }
    pub fn y(&self) -> i32 {
        self.y
    }
    pub fn width(&self) -> i32 {
        self.width
    }
    pub fn height(&self) -> i32 {
        self.height
    }
    pub fn is_visible(&self) -> bool {
        self.visible
    }
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
    /// 對應 `Widget::setLocation`：只移動外框（C++ 只有 `MenuText` 覆寫）。
    pub fn set_location(&mut self, x: i32, y: i32) {
        self.x = x;
        self.y = y;
    }
}

/// 靜態文字，對應 C++ `MenuText`。
#[derive(Debug, Clone)]
pub struct MenuText {
    w: WidgetBase,
    text: String,
    highlighted: bool,
    /// 假時以原尺寸畫（CJK 的 SIZE_1 維持 12 像素）。
    double_size: bool,
    /// 假時 CJK 字形以原尺寸畫，ASCII 字形仍照 `double_size`（Rust 版新增）。
    cjk_double_size: bool,
    centered: bool,
    anchor_x: i32,
    anchor_y: i32,
    size: FontSize,
}

impl std::ops::Deref for MenuText {
    type Target = WidgetBase;
    fn deref(&self) -> &WidgetBase {
        &self.w
    }
}

impl MenuText {
    /// 靠左的文字，寬度隨文字。對應 `MenuText(peer, x, y, text, font, highlighted, visible)`。
    pub fn new(
        env: &UiEnv,
        id: WidgetId,
        x: i32,
        y: i32,
        text: &str,
        size: FontSize,
        highlighted: bool,
        visible: bool,
    ) -> MenuText {
        let mut m = MenuText {
            w: WidgetBase::new(id, x, y, 0, 0, visible),
            text: String::new(),
            highlighted,
            double_size: true,
            cjk_double_size: true,
            centered: false,
            anchor_x: x,
            anchor_y: y,
            size,
        };
        // 高度由字型決定
        m.w.height = env.text_height(size);
        m.update_text(env, text, true);
        m
    }

    /// 固定寬度的文字，可置中。對應 `MenuText(peer, x, y, width, text, font, highlighted, visible, centered)`。
    pub fn with_width(
        env: &UiEnv,
        id: WidgetId,
        x: i32,
        y: i32,
        width: i32,
        text: &str,
        size: FontSize,
        highlighted: bool,
        visible: bool,
        centered: bool,
    ) -> MenuText {
        let mut m = MenuText {
            w: WidgetBase::new(id, x, y, width, 0, visible),
            text: String::new(),
            highlighted,
            double_size: true,
            cjk_double_size: true,
            centered,
            anchor_x: x,
            anchor_y: y,
            size,
        };
        m.w.height = env.text_height(size);
        m.update_text(env, text, true);
        m
    }

    /// 對應 `updateText`。寬度只增不減，置中位置以目前寬度計算（照 C++）。
    fn update_text(&mut self, env: &UiEnv, text: &str, resolve: bool) {
        self.text = if resolve { env.resolve(text) } else { text.to_string() };
        let text_width = env.text_width(self.size, &self.text);
        if text_width > self.w.width {
            self.w.width = text_width;
        }
        if self.centered {
            self.anchor_x = (self.w.x + self.w.x + self.w.width) / 2 - text_width / 2;
        }
    }

    /// 改字；`#` 開頭時取語言檔字串。對應 `setText(text)`。
    pub fn set_text(&mut self, env: &UiEnv, text: &str) {
        self.update_text(env, text, true);
    }

    /// 改字，`resolve` 為假時不解析 `#`。對應 `setText(text, resolve)`。
    pub fn set_text_resolve(&mut self, env: &UiEnv, text: &str, resolve: bool) {
        self.update_text(env, text, resolve);
    }

    /// printf 樣式改字，格式字串以 `#` 開頭時取語言檔字串。對應 `setTextFormated`。
    pub fn set_text_formated(&mut self, env: &UiEnv, format: &str, args: &[FormatArg]) {
        let lbl = env.resolve(format);
        let tmp = c_format(&lbl, args);
        self.update_text(env, &tmp, false);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// 移動文字，對應 `MenuText::setLocation`：外框與實際繪製位置一起平移。
    pub fn set_location(&mut self, x: i32, y: i32) {
        let dx = x - self.w.x;
        let dy = y - self.w.y;
        self.w.x = x;
        self.w.y = y;
        self.anchor_x += dx;
        self.anchor_y += dy;
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.w.set_visible(visible);
    }

    pub fn set_highlighted(&mut self, highlighted: bool) {
        self.highlighted = highlighted;
    }

    pub fn is_highlighted(&self) -> bool {
        self.highlighted
    }

    /// 對應 `setDoubleSize`。
    pub fn set_double_size(&mut self, double_size: bool) {
        self.double_size = double_size;
    }

    /// 只讓 CJK 字形以原尺寸畫（12 像素的字型維持 12 像素），ASCII 字形照 `double_size`。
    /// C++ 的 `setDoubleSize(false)` 連西文一起縮小；這個設定讓西文畫面與 C++ 相同，只改中文字形（Rust 版新增）。
    /// 文字寬度與置中仍照兩倍計算，與 `setDoubleSize` 相同。
    pub fn set_cjk_double_size(&mut self, cjk_double_size: bool) {
        self.cjk_double_size = cjk_double_size;
    }

    /// CJK 字形實際的放大設定。
    fn cjk_x2(&self) -> bool {
        self.double_size && self.cjk_double_size
    }

    /// 字型大小，對應 `getFont()`。
    pub fn font_size(&self) -> FontSize {
        self.size
    }

    /// 實際繪製的左上角。
    pub fn anchor(&self) -> Point2D {
        Point2D::new(self.anchor_x, self.anchor_y)
    }

    /// 對應 `MenuText::draw`。
    pub fn draw(&self, res: &MenuResources, canvas: &mut Canvas) {
        res.draw_menu_text_scaled(
            canvas,
            self.size,
            self.anchor_x,
            self.anchor_y,
            &self.text,
            self.highlighted,
            self.double_size,
            self.cjk_x2(),
        );
    }

    /// 變灰的文字（停用的按鈕），對應 `drawGreyed`。
    pub fn draw_greyed(&self, res: &mut MenuResources, canvas: &mut Canvas) {
        let grey = Color::rgba(104, 124, 104, 255);
        res.draw_menu_text_tinted_scaled(
            canvas,
            self.size,
            self.anchor_x,
            self.anchor_y,
            &self.text,
            grey,
            self.double_size,
            self.cjk_x2(),
        );
    }
}

/// 會回應輸入的 widget 共有的狀態，對應 C++ `ActionWidget`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionBase {
    w: WidgetBase,
    enabled: bool,
}

impl std::ops::Deref for ActionBase {
    type Target = WidgetBase;
    fn deref(&self) -> &WidgetBase {
        &self.w
    }
}

impl std::ops::DerefMut for ActionBase {
    fn deref_mut(&mut self) -> &mut WidgetBase {
        &mut self.w
    }
}

impl ActionBase {
    fn new(id: WidgetId, x: i32, y: i32, width: i32, height: i32, visible: bool) -> ActionBase {
        ActionBase { w: WidgetBase::new(id, x, y, width, height, visible), enabled: true }
    }

    /// 對應 `setWidgetEnabled`。
    pub fn set_widget_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// 對應 `isWidgetEnabled`。
    pub fn is_widget_enabled(&self) -> bool {
        self.enabled
    }

    /// 游標是否在元件上，對應 `isMouseOver`：左邊界不含、上邊界含。
    pub fn is_mouse_over(&self, point: Point2D) -> bool {
        point.x > self.w.x
            && point.x < self.w.x + self.w.width
            && point.y >= self.w.y
            && point.y < self.w.y + self.w.height
    }
}

/// 按鈕，對應 C++ `Option`。可以帶一個文字前的圖示（箭頭、圓點），標籤裡 `&` 後的英文字母是快速鍵。
#[derive(Debug, Clone)]
pub struct OptionWidget {
    a: ActionBase,
    text: MenuText,
    /// 按下後前往的選單，-1 表示不切換。
    to: i32,
    /// 暗色圖示的 sprite 編號。
    dark_widget: Option<i32>,
    /// 亮色圖示的 sprite 編號。
    light_widget: Option<i32>,
    hot_key_code: KeyCode,
}

impl std::ops::Deref for OptionWidget {
    type Target = ActionBase;
    fn deref(&self) -> &ActionBase {
        &self.a
    }
}

impl std::ops::DerefMut for OptionWidget {
    fn deref_mut(&mut self) -> &mut ActionBase {
        &mut self.a
    }
}

impl OptionWidget {
    /// 對應 `Option::Option`。`id` 與 `text_id` 分別是按鈕與其內部標籤的 id。
    pub(crate) fn new(
        env: &UiEnv,
        id: WidgetId,
        text_id: WidgetId,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        text: &str,
        size: FontSize,
        to: i32,
        visible: bool,
        centered: bool,
        dark_widget_id: i32,
        light_widget_id: i32,
    ) -> OptionWidget {
        let mut o = OptionWidget {
            a: ActionBase::new(id, x, y, width, height, visible),
            text: MenuText::with_width(env, text_id, x, y, width - 4, text, size, false, true, centered),
            to,
            dark_widget: None,
            light_widget: None,
            hot_key_code: KeyCode::Unknown,
        };

        // 標籤裡 '&' 的下一個英文字母是這個按鈕的快速鍵，只認 a-z、A-Z。
        let mut new_text = String::new();
        let mut found_amp = false;
        for ch in o.text.text().chars() {
            if ch == '&' {
                if !found_amp {
                    // 找到 '&'：略過它
                    found_amp = true;
                    continue;
                }
            } else if found_amp && o.hot_key_code == KeyCode::Unknown && ch.is_ascii_alphabetic() {
                // 只取大寫
                o.hot_key_code = KeyCode::letter(ch).unwrap_or(KeyCode::Unknown);
            }
            new_text.push(ch);
        }
        // C++ 以預設的 resolve = true 重設標籤
        o.text.set_text(env, &new_text);

        // 標籤垂直置中；多加 1 像素補整數除法的損失
        let (tx, th) = (o.text.x(), o.text.height());
        o.text.set_location(tx, o.a.y() + (o.a.height() / 2) - (th / 2) + 1);

        if dark_widget_id != 0 {
            let dark = env.res.menu_sprites().sprite(dark_widget_id).copied();
            let light = env.res.menu_sprites().sprite(light_widget_id).copied();
            match dark {
                Some(d) => {
                    o.dark_widget = Some(dark_widget_id);
                    o.light_widget = light.map(|_| light_widget_id);
                    // 圖示與文字之間留一點空隙
                    let (tx, ty) = (o.text.x(), o.text.y());
                    o.text.set_location(tx + d.width() * 2 + 8, ty);
                }
                None => {
                    log::error!(target: "Option", "Sprite {dark_widget_id} not found for option {id}");
                }
            }
        }
        o
    }

    /// 快速鍵；沒有時為 `KeyCode::Unknown`。對應 `getHotKeyCode`。
    pub fn hot_key_code(&self) -> KeyCode {
        self.hot_key_code
    }

    /// 對應 `isHotKeyDefined`。
    pub fn is_hot_key_defined(&self) -> bool {
        self.hot_key_code != KeyCode::Unknown
    }

    /// 按下後前往的選單。
    pub fn to(&self) -> i32 {
        self.to
    }

    /// 按鈕標籤。
    pub fn label(&self) -> &MenuText {
        &self.text
    }

    /// 改標籤（`#KEY` 或直接的文字），對應 `Option::setText`。
    pub fn set_text(&mut self, env: &UiEnv, text: &str) {
        self.text.set_text(env, text);
    }

    pub(crate) fn set_highlighted(&mut self, highlighted: bool) {
        self.text.set_highlighted(highlighted);
    }

    /// 對應 `Option::draw`。
    pub fn draw(&self, res: &mut MenuResources, canvas: &mut Canvas) {
        let x = self.a.x();
        if let (true, Some(l)) = (self.text.is_highlighted(), self.light_widget) {
            res.draw_sprite(canvas, l, x, self.a.y(), false, true);
        } else if let Some(d) = self.dark_widget {
            res.draw_sprite(canvas, d, x, self.a.y(), false, true);
        }
        // 可見但停用的按鈕畫成灰色
        if self.a.is_widget_enabled() {
            self.text.draw(res, canvas);
        } else {
            self.text.draw_greyed(res, canvas);
        }
    }

    /// 對應 `Option::handleFocusGained`。
    fn handle_focus_gained(&mut self) {
        self.text.set_highlighted(true);
    }

    /// 對應 `Option::handleFocusLost`。
    fn handle_focus_lost(&mut self) {
        self.text.set_highlighted(false);
    }
}

/// 按下後保持選取的按鈕；同一群組裡選了別的就取消，對應 C++ `ToggleAction`。
///
/// 群組（C++ `Group`）由 [`MenuBase`](crate::menus::MenuBase) 記錄，每個選單一個。
#[derive(Debug, Clone)]
pub struct ToggleAction {
    o: OptionWidget,
    selected: bool,
}

impl std::ops::Deref for ToggleAction {
    type Target = OptionWidget;
    fn deref(&self) -> &OptionWidget {
        &self.o
    }
}

impl std::ops::DerefMut for ToggleAction {
    fn deref_mut(&mut self) -> &mut OptionWidget {
        &mut self.o
    }
}

impl ToggleAction {
    pub(crate) fn new(
        env: &UiEnv,
        id: WidgetId,
        text_id: WidgetId,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        text: &str,
        size: FontSize,
        selected: bool,
    ) -> ToggleAction {
        let o = OptionWidget::new(env, id, text_id, x, y, width, height, text, size, -1, true, true, 0, 0);
        let mut t = ToggleAction { o, selected: false };
        t.set_selected(selected);
        t
    }

    /// 對應 `setSelected`：選取時標籤變亮。
    pub(crate) fn set_selected(&mut self, is_selected: bool) {
        self.selected = is_selected;
        self.o.set_highlighted(is_selected);
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// 對應 `ToggleAction::handleFocusLost`：沒選取時才變暗。
    fn handle_focus_lost(&mut self) {
        if !self.selected {
            self.o.handle_focus_lost();
        }
    }
}

/// ListBox 的行距（像素），`draw` 與滑鼠判定共用。
pub const LIST_BOX_LINE_PITCH: i32 = 14;

/// 清單，每行對應一個遊戲物件（裝備、改造…），對應 C++ `ListBox`。
///
/// 點到有內容的行時，選單的 `handle_action` 收到 [`ActionCtx::ListLine`](crate::menus::ActionCtx::ListLine)。
#[derive(Debug, Clone)]
pub struct ListBox {
    a: ActionBase,
    /// 顯示的每一行。
    labels: Vec<String>,
    /// 模型第 i 個元素是否存在（C++ `getElement(i) != NULL`）；長度即模型大小。
    present: Vec<bool>,
    /// 是否已設定模型（C++ `pModel_ != NULL`）。
    has_model: bool,
    /// 游標所在的行，-1 表示沒有。
    focused_line: i32,
    size: FontSize,
}

impl std::ops::Deref for ListBox {
    type Target = ActionBase;
    fn deref(&self) -> &ActionBase {
        &self.a
    }
}

impl std::ops::DerefMut for ListBox {
    fn deref_mut(&mut self) -> &mut ActionBase {
        &mut self.a
    }
}

impl ListBox {
    pub(crate) fn new(id: WidgetId, x: i32, y: i32, width: i32, height: i32, size: FontSize, visible: bool) -> ListBox {
        ListBox {
            a: ActionBase::new(id, x, y, width, height, visible),
            labels: Vec::new(),
            present: Vec::new(),
            has_model: false,
            focused_line: -1,
            size,
        }
    }

    /// 設定模型內容，對應 `setModel` 與 `handleModelChanged`：`labels` 是 `getLabels` 的結果，
    /// `present[i]` 表示 `getElement(i)` 不是空指標。模型每次改變後，選單都要再呼叫一次。
    pub fn set_model_lines(&mut self, labels: Vec<String>, present: Vec<bool>) {
        self.labels = labels;
        self.present = present;
        self.has_model = true;
    }

    /// 從 `SequenceModel` 取標籤與元素是否存在，再呼叫 [`set_model_lines`](Self::set_model_lines)。
    /// `is_present` 判斷元素是否等同 C++ 的非空指標（`VectorModel<Option<T>>` 用 `Option::is_some`）。
    pub fn set_model<M: SequenceModel>(&mut self, model: &M, is_present: impl Fn(&M::Element) -> bool) {
        let mut labels = Vec::new();
        model.get_labels(&mut labels);
        let present =
            (0..model.size()).map(|i| model.get_element(i as u32).map(|e| is_present(&e)).unwrap_or(false)).collect();
        self.set_model_lines(labels, present);
    }

    /// 顯示中的各行。
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// 游標所在的行，-1 表示沒有。
    pub fn focused_line(&self) -> i32 {
        self.focused_line
    }

    pub fn has_model(&self) -> bool {
        self.has_model
    }

    fn model_size(&self) -> usize {
        self.present.len()
    }

    fn element_present(&self, i: usize) -> bool {
        self.present.get(i).copied().unwrap_or(false)
    }

    /// 對應 `ListBox::draw`：單倍大小（CJK 維持 12 像素），行距 14。
    pub fn draw(&self, res: &MenuResources, canvas: &mut Canvas) {
        for (i, label) in self.labels.iter().enumerate() {
            let i = i as i32;
            res.draw_menu_text(
                canvas,
                self.size,
                self.a.x(),
                self.a.y() + i * LIST_BOX_LINE_PITCH,
                label,
                self.focused_line == i,
                false,
            );
        }
    }

    /// 對應 `ListBox::handleMouseMotion`。行號先以有號整數相除（向零截斷）再轉成 `unsigned int`（照 C++）；
    /// 經由選單分派時游標一定在清單範圍內，差值不會是負的。
    fn handle_mouse_motion(&mut self, point: Point2D) {
        if self.has_model {
            let i = ((point.y - self.a.y()) / LIST_BOX_LINE_PITCH) as u32;
            self.update_focused_line(i as usize, (i as usize) < self.model_size());
        }
    }

    /// `in_range` 為真時依元素是否存在設定焦點行，否則清除。
    fn update_focused_line(&mut self, i: usize, in_range: bool) {
        if in_range {
            if self.element_present(i) {
                // 這一行有內容就變亮
                self.focused_line = i as i32;
            } else {
                self.focused_line = -1;
            }
        } else {
            // 原本有亮的行，現在沒有了
            self.focused_line = -1;
        }
    }

    /// 對應 `ListBox::handleFocusLost`。
    fn handle_focus_lost(&mut self) {
        self.focused_line = -1;
    }

    /// 對應 `ListBox::handleMouseDown`：有焦點行時回傳它的行號，由呼叫端送給選單的 `handle_action`。
    fn handle_mouse_down(&self) -> Option<i32> {
        if self.focused_line != -1 && self.has_model { Some(self.focused_line) } else { None }
    }
}

/// 隊伍清單：上方有標題，空行顯示預設文字，隊員所在行前面標上 1 到 4，對應 C++ `TeamListBox`。
#[derive(Debug, Clone)]
pub struct TeamListBox {
    lb: ListBox,
    title: MenuText,
    /// 空行的文字。
    empty_lbl: String,
    x_underline: i32,
    y_underline: i32,
    l_underline: i32,
    /// 清單內容的起始 y。
    y_origin: i32,
    /// 四名隊員各在第幾行。
    squad_lines: [i32; 4],
}

impl std::ops::Deref for TeamListBox {
    type Target = ListBox;
    fn deref(&self) -> &ListBox {
        &self.lb
    }
}

impl std::ops::DerefMut for TeamListBox {
    fn deref_mut(&mut self) -> &mut ListBox {
        &mut self.lb
    }
}

impl TeamListBox {
    /// 標題、標題底線與內容起點相對 x、y 的位置照 C++。
    pub const LINE_OFFSET: i32 = 20;

    pub(crate) fn new(
        env: &UiEnv,
        id: WidgetId,
        title_id: WidgetId,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        size: FontSize,
        visible: bool,
    ) -> TeamListBox {
        let lb = ListBox::new(id, x, y, width, height, size, visible);
        let title = MenuText::with_width(env, title_id, x, y, width, "#SELECT_CRYO_TITLE", size, true, true, true);
        let l_underline = env.text_width(size, title.text());
        let x_underline = (x + x + width) / 2 - l_underline / 2;
        let y_underline = y + env.text_height(size);
        TeamListBox {
            lb,
            title,
            empty_lbl: env.app.get_message("MENU_LB_EMPTY"),
            x_underline,
            y_underline,
            l_underline,
            y_origin: y_underline + 2,
            squad_lines: [0, 1, 2, 3],
        }
    }

    /// 對應 `TeamListBox::draw`。
    pub fn draw(&self, res: &MenuResources, canvas: &mut Canvas) {
        self.title.draw(res, canvas);
        canvas.draw_fill_rect(
            Point2D::new(self.x_underline, self.y_underline),
            self.l_underline,
            2,
            res.color_light_green,
        );

        let lb = &self.lb;
        for (i, label) in lb.labels.iter().enumerate() {
            let i = i as i32;
            let y = self.y_origin + i * LIST_BOX_LINE_PITCH;
            let hl = lb.focused_line == i;
            if !label.is_empty() {
                for (ln, &line) in self.squad_lines.iter().enumerate() {
                    if line == i {
                        let tmp = format!("{}", ln + 1);
                        res.draw_menu_text(canvas, lb.size, lb.a.x(), y, &tmp, hl, false);
                        break;
                    }
                }
                res.draw_menu_text(canvas, lb.size, lb.a.x() + Self::LINE_OFFSET, y, label, hl, false);
            } else {
                res.draw_menu_text(canvas, lb.size, lb.a.x() + Self::LINE_OFFSET, y, &self.empty_lbl, hl, false);
            }
        }
    }

    /// 對應 `TeamListBox::handleMouseMotion`。行號以有號整數相除（向零截斷），
    /// 所以標題底線下方、內容起點以上的 13 像素也算第 0 行（照 C++）。
    fn handle_mouse_motion(&mut self, point: Point2D) {
        if self.lb.has_model {
            let i = (point.y - self.y_origin) / LIST_BOX_LINE_PITCH;
            let in_range = i >= 0 && (i as usize) < self.lb.model_size();
            self.lb.update_focused_line(i.max(0) as usize, in_range);
        }
    }

    /// 指定第 `squad_slot` 名隊員在第 `line` 行，對應 `setSquadLine`。
    /// C++ 以 `int < size_t` 比較，負的行號轉成很大的無號數而不成立。
    pub fn set_squad_line(&mut self, squad_slot: usize, line: i32) {
        if self.lb.has_model && line >= 0 && (line as usize) < self.lb.model_size() && squad_slot < 4 {
            self.squad_lines[squad_slot] = line;
        }
    }

    pub fn squad_lines(&self) -> [i32; 4] {
        self.squad_lines
    }

    /// 內容起點的 y。
    pub fn y_origin(&self) -> i32 {
        self.y_origin
    }

    /// 標題。
    pub fn title(&self) -> &MenuText {
        &self.title
    }
}

/// 文字欄位，對應 C++ `TextField`。取得輸入焦點後，所有按鍵先送到這裡。
#[derive(Debug, Clone)]
pub struct TextField {
    a: ActionBase,
    /// 文字內容。
    text: MenuText,
    /// 內容空白且不在編輯時，顯示 [`MenuResources::text_field_empty_label`]。
    is_display_empty: bool,
    /// 游標所在的字元位置（以 Unicode 字元計）。
    caret_position: usize,
    caret_screen_pos: Point2D,
    caret_color: Color,
    is_in_edition: bool,
    /// 內容上限，以 UTF-8 位元組計。
    max_size: usize,
}

impl std::ops::Deref for TextField {
    type Target = ActionBase;
    fn deref(&self) -> &ActionBase {
        &self.a
    }
}

impl std::ops::DerefMut for TextField {
    fn deref_mut(&mut self) -> &mut ActionBase {
        &mut self.a
    }
}

impl TextField {
    pub(crate) fn new(
        env: &UiEnv,
        id: WidgetId,
        text_id: WidgetId,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        size: FontSize,
        max_size: usize,
        display_empty: bool,
        visible: bool,
    ) -> TextField {
        let mut text = MenuText::with_width(env, text_id, x, y, width, "", size, false, visible, false);
        // 文字垂直置中；多加 1 像素補整數除法的損失
        let (tx, th) = (text.x(), text.height());
        text.set_location(tx, y + (height / 2) - (th / 2) + 1);
        let caret_y = text.y() + env.res.menu_text_height(size, true);
        TextField {
            a: ActionBase::new(id, x, y, width, height, visible),
            text,
            is_display_empty: display_empty,
            caret_position: 0,
            caret_screen_pos: Point2D::new(0, caret_y),
            caret_color: env
                .res
                .get_color_from_menu_palette(crate::common::menu_color::LIGHT_GREEN as usize)
                .unwrap_or(Color::BLACK),
            is_in_edition: false,
            max_size,
        }
    }

    /// 設定文字，不解析 `#`（玩家可能輸入 `#`）。對應 `TextField::setText`。
    pub fn set_text(&mut self, env: &UiEnv, text: &str) {
        self.text.set_text_resolve(env, text, false);
    }

    /// 對應 `getText`。
    pub fn text(&self) -> &str {
        self.text.text()
    }

    pub fn set_highlighted(&mut self, highlighted: bool) {
        self.text.set_highlighted(highlighted);
    }

    pub fn is_highlighted(&self) -> bool {
        self.text.is_highlighted()
    }

    /// 內容上限（UTF-8 位元組）。Rust 版新增的存取子，給觸控快照用。
    pub fn max_size(&self) -> usize {
        self.max_size
    }

    /// 游標位置（字元數）。
    pub fn caret_position(&self) -> usize {
        self.caret_position
    }

    /// 是否在編輯中（取得輸入焦點）。
    pub fn is_in_edition(&self) -> bool {
        self.is_in_edition
    }

    fn char_count(&self) -> usize {
        self.text.text().chars().count()
    }

    /// 對應 `TextField::draw`。
    pub fn draw(&self, res: &MenuResources, canvas: &mut Canvas) {
        if !self.is_in_edition && self.is_display_empty && self.text.text().is_empty() {
            // C++ 以四個引數呼叫 drawText，x2 用預設值 true
            res.draw_menu_text(
                canvas,
                self.text.font_size(),
                self.a.x(),
                self.text.y(),
                &res.text_field_empty_label,
                false,
                true,
            );
        } else {
            self.text.draw(res, canvas);
            if self.is_in_edition {
                self.draw_caret(res, canvas);
            }
        }
    }

    /// 對應 `handleCaptureGained`：游標移到結尾、開啟文字輸入、變亮。
    pub(crate) fn handle_capture_gained(&mut self, sys: &mut dyn System) {
        self.is_in_edition = true;
        self.caret_position = self.char_count();
        sys.start_receive_text();
        self.set_highlighted(true);
    }

    /// 對應 `handleCaptureLost`。
    pub(crate) fn handle_capture_lost(&mut self, sys: &mut dyn System) {
        sys.stop_receive_text();
        self.is_in_edition = false;
        self.caret_position = 0;
        self.set_highlighted(false);
    }

    /// 刪掉游標前一個字元，對應 `handleBackSpace`。
    fn handle_back_space(&mut self, env: &UiEnv) {
        if self.caret_position > 0 {
            let remove = self.caret_position - 1;
            let new_text: String =
                self.text.text().chars().enumerate().filter(|(i, _)| *i != remove).map(|(_, c)| c).collect();
            self.set_text(env, &new_text);
            self.caret_position -= 1;
        }
    }

    /// 刪掉游標後一個字元，對應 `handleDelete`。
    fn handle_delete(&mut self, env: &UiEnv) {
        let remove = self.caret_position;
        let new_text: String =
            self.text.text().chars().enumerate().filter(|(i, _)| *i != remove).map(|(_, c)| c).collect();
        self.set_text(env, &new_text);
    }

    /// 在游標處插入字元，對應 `handleCharacter`。插入後超過 `max_size` 就不改。
    ///
    /// 上限以 UTF-8 位元組計。C++ 以字元計，存檔卻寫固定位元組數，中文名稱會在存檔時被切斷。
    fn handle_character(&mut self, env: &UiEnv, key: Key) {
        let Some(ch) = char::from_u32(key.code_point) else { return };
        let chars: Vec<char> = self.text.text().chars().collect();
        // 游標前的字元、新字元、游標後的字元
        let caret = self.caret_position.min(chars.len());
        let mut new_text: String = chars[..caret].iter().collect();
        new_text.push(ch);
        new_text.extend(&chars[caret..]);
        if new_text.len() <= self.max_size {
            self.set_text(env, &new_text);
            self.caret_position += 1;
        }
    }

    /// 處理按鍵，對應 `TextField::handleKey`。回傳真表示欄位用掉了這個鍵。
    pub(crate) fn handle_key(&mut self, env: &UiEnv, key: Key) -> bool {
        match key.key_code {
            KeyCode::Left => {
                // 游標左移到文字開頭為止
                if self.caret_position > 0 {
                    self.caret_position -= 1;
                }
            }
            KeyCode::Right => {
                // 游標右移到文字結尾為止
                if self.caret_position < self.char_count() {
                    self.caret_position += 1;
                }
            }
            KeyCode::Backspace => self.handle_back_space(env),
            KeyCode::Delete => self.handle_delete(env),
            KeyCode::Home => self.caret_position = 0,
            KeyCode::End => self.caret_position = self.char_count(),
            KeyCode::Text => {
                if env.res.is_printable(self.text.font_size(), key.code_point) {
                    self.handle_character(env, key);
                }
            }
            _ => return false,
        }
        true
    }

    /// 點擊後依位置放游標，對應 `TextField::handleMouseDown` 中 `captureInputBy` 之後的部分。
    pub(crate) fn place_caret(&mut self, env: &UiEnv, point: Point2D) {
        let size = self.text.font_size();
        let nb_cdpt = self.char_count();
        // 文字的像素寬度
        let size_pxl = env.text_width(size, self.text.text());
        if point.x > size_pxl + self.a.x() {
            // 點在文字之後：游標放結尾
            self.caret_position = nb_cdpt;
        } else {
            // 點在文字上：找出是哪個字
            let mut tmp_text = String::new();
            for (current_pos, c) in self.text.text().chars().enumerate() {
                tmp_text.push(c);
                if point.x < self.a.x() + env.text_width(size, &tmp_text) {
                    self.caret_position = current_pos;
                    break;
                }
            }
        }
    }

    /// 對應 `drawCaret`：游標寬度等於它上面的字，預設 10 像素。
    fn draw_caret(&self, res: &MenuResources, canvas: &mut Canvas) {
        let size = self.text.font_size();
        let mut caret_length = 10;
        let mut chars = self.text.text().chars();
        let before: String = chars.by_ref().take(self.caret_position).collect();
        // 游標前所有文字的寬度就是游標的起點
        let x = self.a.x() + res.menu_text_width(size, &before, true) + 1;
        if let Some(c) = chars.next() {
            caret_length = res.menu_text_width(size, &c.to_string(), true);
        }
        canvas.draw_fill_rect(Point2D::new(x, self.caret_screen_pos.y), caret_length, 2, self.caret_color);
    }
}

/// 選單上會回應輸入的 widget，對應 C++ `actions_` 清單內的各種 `ActionWidget`。
#[derive(Debug, Clone)]
pub enum ActionWidget {
    Option(OptionWidget),
    Toggle(ToggleAction),
    ListBox(ListBox),
    TeamListBox(TeamListBox),
    TextField(TextField),
}

impl ActionWidget {
    /// 共有的狀態。
    pub fn action_base(&self) -> &ActionBase {
        match self {
            ActionWidget::Option(o) => o,
            ActionWidget::Toggle(t) => t,
            ActionWidget::ListBox(l) => l,
            ActionWidget::TeamListBox(t) => t,
            ActionWidget::TextField(t) => t,
        }
    }

    /// 共有的狀態（可變）。
    pub fn action_base_mut(&mut self) -> &mut ActionBase {
        match self {
            ActionWidget::Option(o) => &mut o.a,
            ActionWidget::Toggle(t) => &mut t.o.a,
            ActionWidget::ListBox(l) => &mut l.a,
            ActionWidget::TeamListBox(t) => &mut t.lb.a,
            ActionWidget::TextField(t) => &mut t.a,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.action_base().id()
    }

    /// 對應 `dynamic_cast<Option *>`：一般按鈕與切換鈕都算。
    pub fn as_option(&self) -> Option<&OptionWidget> {
        match self {
            ActionWidget::Option(o) => Some(o),
            ActionWidget::Toggle(t) => Some(&t.o),
            _ => None,
        }
    }

    pub fn as_option_mut(&mut self) -> Option<&mut OptionWidget> {
        match self {
            ActionWidget::Option(o) => Some(o),
            ActionWidget::Toggle(t) => Some(&mut t.o),
            _ => None,
        }
    }

    /// 對應 `dynamic_cast<ListBox *>`：一般清單與隊伍清單都算。
    pub fn as_list_box(&self) -> Option<&ListBox> {
        match self {
            ActionWidget::ListBox(l) => Some(l),
            ActionWidget::TeamListBox(t) => Some(&t.lb),
            _ => None,
        }
    }

    pub fn as_list_box_mut(&mut self) -> Option<&mut ListBox> {
        match self {
            ActionWidget::ListBox(l) => Some(l),
            ActionWidget::TeamListBox(t) => Some(&mut t.lb),
            _ => None,
        }
    }

    /// 對應 `ActionWidget::draw` 的虛擬呼叫。
    pub fn draw(&self, res: &mut MenuResources, canvas: &mut Canvas) {
        match self {
            ActionWidget::Option(o) => o.draw(res, canvas),
            ActionWidget::Toggle(t) => t.o.draw(res, canvas),
            ActionWidget::ListBox(l) => l.draw(res, canvas),
            ActionWidget::TeamListBox(t) => t.draw(res, canvas),
            ActionWidget::TextField(t) => t.draw(res, canvas),
        }
    }

    /// 對應 `handleFocusGained`。
    pub(crate) fn handle_focus_gained(&mut self) {
        match self {
            ActionWidget::Option(o) => o.handle_focus_gained(),
            ActionWidget::Toggle(t) => t.o.handle_focus_gained(),
            _ => {}
        }
    }

    /// 對應 `handleFocusLost`。
    pub(crate) fn handle_focus_lost(&mut self) {
        match self {
            ActionWidget::Option(o) => o.handle_focus_lost(),
            ActionWidget::Toggle(t) => t.handle_focus_lost(),
            ActionWidget::ListBox(l) => l.handle_focus_lost(),
            ActionWidget::TeamListBox(t) => t.lb.handle_focus_lost(),
            ActionWidget::TextField(_) => {}
        }
    }

    /// 對應 `handleMouseMotion`。
    pub(crate) fn handle_mouse_motion(&mut self, point: Point2D, _state: u32) {
        match self {
            ActionWidget::ListBox(l) => l.handle_mouse_motion(point),
            ActionWidget::TeamListBox(t) => t.handle_mouse_motion(point),
            _ => {}
        }
    }

    /// ListBox 的 `handleMouseDown`：有焦點行時回傳行號。
    pub(crate) fn list_mouse_down_line(&self) -> Option<i32> {
        self.as_list_box().and_then(ListBox::handle_mouse_down)
    }
}
