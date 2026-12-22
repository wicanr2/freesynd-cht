// SPDX-License-Identifier: GPL-3.0-or-later
//! 給繪製用的覆蓋層狀態 [`OverlayFrame`]，以及翻譯層要求平台層代辦的事 [`PlatformRequest`]。
//!
//! 矩形都是視窗實體像素。覆蓋層只描述「畫在哪、什麼狀態」，畫法由平台層決定。
//! 放大面板與清單放大鏡給出畫布來源矩形，平台層取畫布該區的即時影像放大顯示（設計文件 6.2 節）。

use fs_engine::common::Lang;
use fs_engine::io::keys::KeyCode;

use crate::geometry::PxRect;
use crate::snapshot::{Rect, ZoneFlags};

/// 覆蓋層自己的文字（元件、放大面板、系統選單、輸入對話框標題等，選單文字以外的部分）依遊戲語言選擇：
/// 繁體中文版用中文，其餘語言用英文。覆蓋層沒有法、義、德文的譯文。
///
/// 英文一律寫大寫：覆蓋層字型（`fonts/chinese-16.fnt`）的 ASCII 字形各自貼齊格子上緣，沒有共同基線，小寫的 p、g、y
/// 看起來像大寫。原版的英文介面本來就全用大寫。
pub fn overlay_text(lang: Lang, zh: &'static str, en: &'static str) -> &'static str {
    if lang == Lang::ChineseTc { zh } else { en }
}

/// 覆蓋層模式（設計文件 9.8 節第三張表）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlayMode {
    /// 元件優先，其餘進翻譯。
    Normal,
    /// 只有面板與開啟它的按鈕收觸控。
    Panel,
    /// 只有系統選單收觸控。
    SystemMenu,
    /// Android 輸入對話框開著，觸控由對話框處理。
    TextPrompt,
    /// 視窗已銷毀。
    Suspended,
}

/// 開火模式（設計文件 9.8 節第二張表）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FireState {
    Off,
    Hold,
    Latched,
}

/// 元件形狀。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    Rect,
    /// 內切於矩形的圓，命中判定也用圓。
    Circle,
}

/// 覆蓋層元件（設計文件 4.3 節）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WidgetKind {
    /// 系統鈕 ☰。
    System,
    /// 返回鈕，只在停靠模式的選單畫面。
    Back,
    /// 輸入鈕 ✎，文字欄位有焦點時。
    Input,
    /// 情境快捷鈕，索引指向 [`OverlayFrame::shortcuts`]。
    Shortcut(u16),
    /// 幹員鈕，0 到 3（顯示為 1 到 4）。
    Agent(u8),
    SelectAll,
    /// 開 IPA 面板。
    Ipa,
    Pause,
    /// 開武器面板。
    Weapons,
    /// 接續鈕（切換）。
    Queue,
    Fire,
    /// 任務結束後的繼續鈕。
    Continue,
}

/// 一個覆蓋層元件的繪製資訊。
#[derive(Debug, Clone, PartialEq)]
pub struct Widget {
    pub kind: WidgetKind,
    pub rect: PxRect,
    pub shape: Shape,
    pub label: String,
    /// 有手指按在上面。
    pub pressed: bool,
    /// 亮起：選取中的幹員、開著的切換鈕、開火中、對應面板開著。
    pub lit: bool,
    /// 可操作。陣亡幹員的幹員鈕為假。
    pub enabled: bool,
    /// 停靠模式為 1.0；浮動模式依設計文件 4.2 節。
    pub alpha: f32,
}

/// 情境快捷鈕的動作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    /// 送鍵碼。
    Key(KeyCode),
    /// 在可點區中心代送左鍵點擊。
    Click { x: i32, y: i32 },
}

/// 情境快捷列的一項，來自快照的 `hotkeys` 與帶 `PROMOTE` 的可點區。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub action: ShortcutAction,
    pub label: String,
    /// 只看 `CTRL_VARIANT`、`REPEAT`、`OFF_HAND`。
    pub flags: ZoneFlags,
}

/// 落點標記的顏色（設計文件 6.1 節）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerColor {
    /// 一般移動。
    Green,
    /// 吸附到目標，或接續指令。
    Yellow,
    /// 突擊。
    Red,
}

/// 落點標記，顯示到 `expires_ms`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    /// 圓心，實體像素。
    pub at: (f64, f64),
    pub color: MarkerColor,
    /// 接續指令的序號，從 1 起。
    pub seq: Option<u32>,
    pub expires_ms: u64,
}

/// 清單精選的放大鏡（設計文件 5.1 節）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Magnifier {
    /// 要放大的畫布區域：目前反白的那一行。
    pub src: Rect,
    /// 手指位置，放大鏡畫在它上方。
    pub finger: (f64, f64),
}

/// 放大面板的種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelKind {
    Ipa,
    Weapons,
    /// 武器格長按的動作表，帶格號。
    WeaponActions(u8),
}

/// 放大面板裡的項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelItemKind {
    /// IPA 面板上排：選要調整的幹員（只改面板，不送事件）。
    IpaAgent(u8),
    /// IPA 滑桿：0 腎上腺素、1 感知、2 智力。
    IpaSlider(u8),
    /// IPA 全開。
    IpaFull,
    /// 武器格。
    WeaponCell(u8),
    /// 動作表：全隊使用。
    UseAll,
    /// 動作表：丟棄。
    Drop,
    /// 關閉面板。
    Close,
}

/// 放大面板項目的繪製資訊。
#[derive(Debug, Clone, PartialEq)]
pub struct PanelItem {
    pub kind: PanelItemKind,
    pub rect: PxRect,
    /// 要放大顯示的畫布區域。沒有對應區域（按鈕類）時為 `None`。
    pub src: Option<Rect>,
    pub label: String,
    pub lit: bool,
}

/// 放大面板。
#[derive(Debug, Clone, PartialEq)]
pub struct PanelView {
    pub kind: PanelKind,
    pub rect: PxRect,
    pub items: Vec<PanelItem>,
}

/// 系統選單的頁。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SysPage {
    Root,
    ConfirmAbort,
    ConfirmSelfDestruct,
    /// 主選單按返回的離開確認。
    ConfirmExit,
    /// 冷啟動時有較新的自動存檔，詢問是否接續（設計文件 8.3 節）。
    ConfirmResume,
}

/// 系統選單的項目動作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SysAction {
    /// 繼續：關閉選單。
    Resume,
    ToggleSound,
    ToggleMusic,
    SoundUp,
    SoundDown,
    MusicUp,
    MusicDown,
    /// 放棄任務（進確認頁）。
    Abort,
    /// 幹員自毀（進確認頁）。
    SelfDestruct,
    /// 確認頁的確定。
    Confirm,
    /// 確認頁的取消。
    Cancel,
}

/// 系統選單項目的繪製資訊。
#[derive(Debug, Clone, PartialEq)]
pub struct SysItem {
    pub action: SysAction,
    pub rect: PxRect,
    pub label: String,
}

/// 系統選單。
#[derive(Debug, Clone, PartialEq)]
pub struct SystemMenuView {
    pub page: SysPage,
    pub rect: PxRect,
    /// 確認頁的提示文字。
    pub title: Option<String>,
    pub items: Vec<SysItem>,
}

/// 覆蓋層的一幀。
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayFrame {
    pub mode: OverlayMode,
    /// 停靠模式（黑邊 ≥ 88 dp）或浮動模式。
    pub docked: bool,
    pub usable: PxRect,
    pub canvas_rect: PxRect,
    pub widgets: Vec<Widget>,
    pub shortcuts: Vec<Shortcut>,
    pub markers: Vec<Marker>,
    /// 開火中的瞄準點，畫紅色準星。
    pub crosshair: Option<(f64, f64)>,
    pub magnifier: Option<Magnifier>,
    pub panel: Option<PanelView>,
    pub system_menu: Option<SystemMenuView>,
    pub fire: FireState,
    pub queue_on: bool,
}

impl Default for OverlayFrame {
    fn default() -> OverlayFrame {
        OverlayFrame {
            mode: OverlayMode::Normal,
            docked: false,
            usable: PxRect::default(),
            canvas_rect: PxRect::default(),
            widgets: Vec::new(),
            shortcuts: Vec::new(),
            markers: Vec::new(),
            crosshair: None,
            magnifier: None,
            panel: None,
            system_menu: None,
            fire: FireState::Off,
            queue_on: false,
        }
    }
}

impl OverlayFrame {
    pub fn widget(&self, kind: WidgetKind) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.kind == kind)
    }
}

/// 震動的種類。Android 端以 `View.performHapticFeedback` 播放系統效果（`LONG_PRESS`、`KEYBOARD_TAP`），
/// 長度由裝置決定，不是 [`crate::consts::HAPTIC_TICK_MS`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HapticKind {
    /// 長按成立：開火、右鍵、Ctrl 版本、動作表。
    LongPress,
    /// 開火鎖定與解除。
    Toggle,
}

/// 翻譯層要求平台層代辦的事。平台層每幀以 [`crate::TouchTranslator::take_requests`] 取出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformRequest {
    /// 經 JNI 呼叫 Java `haptic(kind)`。
    Haptic(HapticKind),
    /// 經 JNI 呼叫 Java `promptText(requestId, title, initial, maxChars)`。
    /// 結果以 [`crate::TouchTranslator::on_text_result`] 交回；`request_id` 不是最新一筆的結果應丟棄。
    PromptText { request_id: u32, title: String, initial: String, max_chars: u16 },
    /// Android Toast「有 N 個字無法顯示，已略過」。
    Toast { dropped: usize },
}
