// SPDX-License-Identifier: GPL-3.0-or-later
//! 觸控執行路徑：Android 與桌面的 `FSR_TOUCH_SIM` 模擬共用同一套程式。
//!
//! C++ 版沒有觸控層，本模組沒有對應的 C++ 來源檔。依據 `docs/rust-remake/android/ui-design.md`
//! （下稱設計文件）第 4.1、4.4、8.3、9 節與 ADR 0003。
//!
//! # 每幀的資料流
//!
//! ```text
//! 事件之間：WindowEvent::Touch ──→ TouchTranslator::on_touch（用上一幀結尾的快照）──→ 待送事件
//! 每幀開頭：TouchHost::poll（Java 回呼：文字結果、inset、返回）──→ 翻譯層
//!           TouchTranslator::on_tick ──→ 待送事件
//!           待送事件逐筆交給 Application::on_event
//! 每幀繪製後：TouchSnapshotSource::snapshot(&app, ctx) ──→ 存起來給下一批觸控用
//!           TouchTranslator::take_requests ──→ TouchHost::request（震動、輸入對話框、Toast）
//!           覆蓋層依 TouchTranslator::overlay 繪製，疊在畫布上呈現
//! ```
//!
//! 翻譯層輸出的 [`EngineInput`] 由 [`EngineEventConverter`] 換成引擎事件。修飾鍵與中鍵捲動的相對位移是平台層的
//! 狀態（`System::key_mod_state`、`last_mouse_rel_delta`），每筆事件記下換算當時的值，交給引擎前才寫進
//! `PlatformSystem`，引擎處理該事件時查得到正確的值。
//!
//! # 畫布擺放
//!
//! 觸控模式不用 [`crate::viewport::calculate`]，改用 [`fs_touch::Viewport::canvas_rect`]，翻譯層換算觸控座標用的
//! 是同一個 `Viewport`，畫面與觸控才會一致。選單畫布固定 640 × H，方形像素置中（設計文件 4.1 節）。戰場照
//! ADR 0003 保留 C++ 的「視野擴張到可用區域」：可用區域是扣掉瀏海 inset、再扣掉兩側各 [`BATTLE_SIDE_DP`] 的控制列，
//! 畫布大小是這個區域除以整數倍率 N，見 [`touch_layout`]。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use fs_engine::common::{DisplayProfile, Lang, SCREEN_WIDTH};
use fs_engine::gfx::font_manager::typeable_charset;
use fs_engine::system::Event;
use fs_touch::{
    BattleSnapshot, EngineEventConverter, EngineInput, Insets, PlatformRequest, ScreenId, TextCapture, TouchEvent,
    TouchSettings, TouchSnapshot, TouchTranslator, Viewport,
};

use crate::viewport::{Layout, Rect};

/// 戰場畫布兩側各留給停靠控制列的寬度，dp：元件寬 88 加兩側各 8 的間距（設計文件 4.3 節）。
pub const BATTLE_SIDE_DP: f64 = 104.0;

/// 快照來源呼叫時的平台狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotCtx {
    /// 目前的畫布大小，即 `System::game_width()`、`game_height()`。
    pub canvas: (u16, u16),
    /// 引擎在戰場模式（呼叫過 `set_native_aspect_ratio(true)`）。
    pub native: bool,
    /// 引擎開著文字輸入（呼叫過 `start_receive_text`）。
    pub text_input: bool,
}

/// 每幀提供 [`TouchSnapshot`] 的來源，由 app 傳入平台層。
///
/// 呼叫時機：`Application::init` 成功後一次，之後每幀在 `Application::on_frame`（tick 與繪製）之後一次。
/// 回傳值在下一幀之前的所有觸控事件、返回鍵、文字結果與下一幀開頭的 `on_tick` 都用它。
/// 閉包 `FnMut(&A, &SnapshotCtx) -> TouchSnapshot` 自動實作本 trait。
pub trait TouchSnapshotSource<A> {
    fn snapshot(&mut self, app: &A, ctx: &SnapshotCtx) -> TouchSnapshot;
}

impl<A, F> TouchSnapshotSource<A> for F
where
    F: FnMut(&A, &SnapshotCtx) -> TouchSnapshot,
{
    fn snapshot(&mut self, app: &A, ctx: &SnapshotCtx) -> TouchSnapshot {
        self(app, ctx)
    }
}

/// 文字欄位的長度上限（UTF-8 位元組）：存檔名稱 31，公司與玩家名稱 16（設計文件 3.3 節）。
pub fn text_limit(screen: ScreenId) -> u16 {
    if screen == ScreenId::LoadSave { 31 } else { 16 }
}

/// 最小快照：只有畫面代號與畫布大小，沒有可點區與熱鍵，選單點擊直接落在畫布座標上。
///
/// - 戰場帶 `BattleSnapshot`，四名幹員都標為存活，讓幹員鈕可按（引擎會略過陣亡幹員）。
/// - 引擎開著文字輸入時帶 `TextCapture`，文字為空：翻譯層不知道欄位內原有的字，輸入結果接在原字之後。
/// - 平台層不知道遊戲語言，覆蓋層文字用 `TouchSnapshot::new` 的預設語言（繁體中文）。
///
/// 沒有給快照來源時的最小快照（例如 `run_on` 的觸控模擬）。Android 版與桌面主程式用 game 層的 `fs_game::touch::touch_snapshot_for`。
pub fn minimal_snapshot(screen: ScreenId, ctx: &SnapshotCtx) -> TouchSnapshot {
    let mut s = TouchSnapshot::new(screen, ctx.canvas);
    if screen == ScreenId::Gameplay {
        s.battle = Some(BattleSnapshot { alive: 0x0F, ..Default::default() });
    }
    if ctx.text_input {
        let title = if screen == ScreenId::LoadSave { fs_touch::text::SAVE_NAME } else { fs_touch::text::NAME };
        let title = title.get(s.lang);
        s.text_capture = Some(TextCapture { text: String::new(), max_bytes: text_limit(screen), title: title.into() });
    }
    s
}

/// app 沒有給快照來源時（桌面主程式）的退路：戰場模式當 `Gameplay`，其餘當 `Map`。
///
/// 平台層不知道選單代號。`Map` 在最小快照下與其他選單畫面的差別只有返回鍵：主選單按返回應先跳離開確認，
/// 這裡會直接送 Esc。
pub fn fallback_snapshot(ctx: &SnapshotCtx) -> TouchSnapshot {
    minimal_snapshot(if ctx.native { ScreenId::Gameplay } else { ScreenId::Map }, ctx)
}

/// Java 端交回的事件。Java 回呼在主執行緒，實作端只放進佇列，由遊戲迴圈以 [`TouchHost::poll`] 取出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// `nativeOnTextPromptResult(requestId, text)`，取消時 `text` 為 `None`。
    TextResult { request_id: u32, text: Option<String> },
    /// `nativeOnInsets(left, top, right, bottom)`，實體像素。
    Insets(Insets),
    /// `nativeOnBackPressed()`。
    Back,
}

/// 平台服務的另一端：Android 是 Java 的 `MainActivity`（JNI），桌面模擬只記日誌。
pub trait TouchHost {
    /// 代辦翻譯層的請求。`PromptText` 的結果以 [`HostEvent::TextResult`] 交回。
    fn request(&mut self, req: &PlatformRequest);
    /// 取出 Java 端累積的事件。
    fn poll(&mut self, out: &mut Vec<HostEvent>);
    /// `Application::init` 失敗（例如原版資料不見了）。Android 版在這裡回到匯入畫面。
    fn init_failed(&mut self, _msg: &str) {}
    /// 宿主已經銷毀（Android 的 `MainActivity.onDestroy`）。winit 0.30 收到 `MainEvent::Destroy` 只記日誌、
    /// 不結束事件迴圈，所以由宿主回報，執行器在 `about_to_wait` 結束迴圈。
    fn destroyed(&self) -> bool {
        false
    }
}

/// 桌面模擬用的 [`TouchHost`]：請求寫進日誌，輸入對話框由腳本的 `prompt` 指令代答。
#[derive(Debug, Default)]
pub struct LogHost;

impl TouchHost for LogHost {
    fn request(&mut self, req: &PlatformRequest) {
        log::info!(target: "TouchSim", "平台請求：{req:?}");
    }

    fn poll(&mut self, _out: &mut Vec<HostEvent>) {}
}

/// 觸控模式的設定，由 app 傳給 [`crate::run_android`]。
pub struct TouchSetup<A> {
    pub source: Box<dyn TouchSnapshotSource<A>>,
    pub host: Box<dyn TouchHost>,
    pub settings: TouchSettings,
    /// 16 像素字型包的內容（繁中為 `fonts/chinese-16.fnt`），覆蓋層標籤用。
    pub font16: Option<Vec<u8>>,
    /// 12 像素字型包的內容，標籤放不下時用。
    pub font12: Option<Vec<u8>>,
    /// 遊戲文字欄位收得下的字，過濾輸入對話框的結果用。
    pub charset: HashSet<u32>,
}

impl<A> TouchSetup<A> {
    /// 以 FreeSynd 自有資料夾讀遊戲語言的字型包（[`Lang::cjk_font_files`]）：中日文各用自己的字型包，
    /// 覆蓋層的字與遊戲文字字形一致；西文語言用繁中字型包的 ASCII 字形。
    /// 輸入結果的過濾字集另由 [`typeable_charset`] 依語言決定，不是覆蓋層畫得出的字。
    pub fn new(
        source: Box<dyn TouchSnapshotSource<A>>,
        host: Box<dyn TouchHost>,
        data_dir: &Path,
        lang: Lang,
    ) -> TouchSetup<A> {
        let read = |name: &str| {
            let p = data_dir.join(name);
            match std::fs::read(&p) {
                Ok(b) => Some(b),
                Err(e) => {
                    log::warn!(target: "Touch", "讀不到覆蓋層字型 {}：{e}", p.display());
                    None
                }
            }
        };
        let (f16, f12) = lang.cjk_font_files();
        let (font16, font12) = (read(f16), read(f12));
        let charset = typeable_charset(lang, font16.as_deref());
        TouchSetup { source, host, settings: TouchSettings::default(), font16, font12, charset }
    }
}

/// 解析 `touch.toml`（設計文件 8.2 節）。只認 `key = value` 一行一項，`#` 之後是註解，不認得的鍵略過。
///
/// | 鍵 | 型別 | 對應 |
/// |---|---|---|
/// | `swap_hands` | bool | 左右手對調 |
/// | `long_press_fire` | bool | 地圖長按開火 |
/// | `haptics` | bool | 震動 |
/// | `float_alpha_idle` | 0 到 1 | 浮動元件閒置透明度 |
pub fn parse_touch_settings(text: &str) -> TouchSettings {
    let mut s = TouchSettings::default();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        let b = match v {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        match (k, b) {
            ("swap_hands", Some(b)) => s.swap_hands = b,
            ("long_press_fire", Some(b)) => s.long_press_fire = b,
            ("haptics", Some(b)) => s.haptics = b,
            ("float_alpha_idle", _) => match v.parse::<f32>() {
                Ok(a) if (0.0..=1.0).contains(&a) => s.float_alpha_idle = a,
                _ => log::warn!(target: "Touch", "touch.toml：float_alpha_idle 的值 `{v}` 不在 0 到 1"),
            },
            _ => log::warn!(target: "Touch", "touch.toml：略過 `{line}`"),
        }
    }
    s
}

/// 桌面觸控模擬（`FSR_TOUCH_SIM=1`）的設定。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchSimConfig {
    /// 視窗大小，實體像素。
    pub size: (u32, u32),
    /// 實體像素 / dp。
    pub dp_scale: f32,
    /// 模擬的瀏海 inset。
    pub insets: Insets,
}

impl Default for TouchSimConfig {
    /// 360 dp 高的橫向手機：2400×1080 像素，3 px/dp，沒有瀏海。
    fn default() -> TouchSimConfig {
        TouchSimConfig { size: (2400, 1080), dp_scale: 3.0, insets: Insets::default() }
    }
}

impl TouchSimConfig {
    /// 讀環境變數：
    ///
    /// | 變數 | 預設 | 意思 |
    /// |---|---|---|
    /// | `FSR_TOUCH_SIM` | 不設 | `1` 開啟模擬：滑鼠左鍵模擬單指觸控，Esc 模擬返回鍵 |
    /// | `FSR_TOUCH_SIM_SIZE` | `2400x1080` | 視窗大小（實體像素），模擬手機橫向 |
    /// | `FSR_TOUCH_SIM_DP` | 視窗高 / 360 | 實體像素 / dp，預設模擬 360 dp 高的手機 |
    /// | `FSR_TOUCH_SIM_INSETS` | `0,0` | 左、右瀏海 inset，實體像素 |
    pub fn from_env() -> Result<Option<TouchSimConfig>, String> {
        let on = std::env::var("FSR_TOUCH_SIM").map(|v| !v.is_empty() && v != "0").unwrap_or(false);
        if !on {
            return Ok(None);
        }
        let size = match std::env::var("FSR_TOUCH_SIM_SIZE") {
            Ok(v) => parse_size(&v).ok_or_else(|| format!("FSR_TOUCH_SIM_SIZE 應為 寬x高，例如 2400x1080：`{v}`"))?,
            Err(_) => (2400, 1080),
        };
        let dp_scale = match std::env::var("FSR_TOUCH_SIM_DP") {
            Ok(v) => match v.trim().parse::<f32>() {
                Ok(d) if d.is_finite() && d > 0.0 => d,
                _ => return Err(format!("FSR_TOUCH_SIM_DP 應為正數：`{v}`")),
            },
            Err(_) => size.1 as f32 / 360.0,
        };
        let insets = match std::env::var("FSR_TOUCH_SIM_INSETS") {
            Ok(v) => {
                let parts: Vec<_> = v.split(',').map(|s| s.trim().parse::<u32>()).collect();
                match parts.as_slice() {
                    [Ok(l), Ok(r)] => Insets { left: *l, top: 0, right: *r, bottom: 0 },
                    _ => return Err(format!("FSR_TOUCH_SIM_INSETS 應為 左,右：`{v}`")),
                }
            }
            Err(_) => Insets::default(),
        };
        Ok(Some(TouchSimConfig { size, dp_scale, insets }))
    }
}

fn parse_size(v: &str) -> Option<(u32, u32)> {
    let (w, h) = v.trim().split_once(['x', 'X'])?;
    let w = w.trim().parse::<u32>().ok()?;
    let h = h.trim().parse::<u32>().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

/// 桌面模擬的 FreeSynd 自有資料夾（覆蓋層字型）：`FSR_DATA_DIR`，否則 repo 的 `rust/assets`。
pub fn sim_data_dir() -> PathBuf {
    std::env::var("FSR_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
}

/// 觸控模式的畫面配置（取代 [`crate::viewport::calculate`]）。
///
/// - 選單：畫布 640 × `screen_height`。
/// - 戰場（`native`）：可用寬扣掉兩側各 [`BATTLE_SIDE_DP`]，倍率 N 取 `scale_factor`（`user.conf`，大於 0 時），
///   否則取「可用高 / screen_height」的整數部分（至少 1），讓畫布高不小於選單版面，左側面板放得下。
///   畫布大小是可用區域除以 N 的整數部分。
///
/// 呈現矩形是 [`fs_touch::Viewport::canvas_rect`] 四捨五入到整數像素。
pub fn touch_layout(
    window: (u32, u32),
    insets: Insets,
    dp_scale: f32,
    profile: DisplayProfile,
    native: bool,
    scale_factor: i32,
) -> Layout {
    let screen_h = profile.screen_height();
    let (game_w, game_h) = if native {
        let probe = Viewport::new(window, insets, dp_scale, (1, 1));
        let side = probe.dp_to_px(BATTLE_SIDE_DP);
        let area_w = (probe.usable.w - 2.0 * side).max(1.0);
        let area_h = probe.usable.h.max(1.0);
        let n = if scale_factor > 0 { scale_factor } else { ((area_h as i32) / screen_h).max(1) };
        let gw = ((area_w as i32) / n).clamp(1, u16::MAX as i32);
        let gh = ((area_h as i32) / n).clamp(1, u16::MAX as i32);
        (gw, gh)
    } else {
        (SCREEN_WIDTH, screen_h)
    };
    let vp = Viewport::new(window, insets, dp_scale, (game_w as u16, game_h as u16));
    Layout { game_w, game_h, viewport: px_rect_to_rect(&vp.canvas_rect) }
}

fn px_rect_to_rect(r: &fs_touch::PxRect) -> Rect {
    let x = r.x.round() as i32;
    let y = r.y.round() as i32;
    Rect { x, y, w: (r.right().round() as i32 - x).max(1), h: (r.bottom().round() as i32 - y).max(1) }
}

/// 送給引擎前要寫進 `PlatformSystem` 的平台狀態（換算該事件當時的值）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TouchMeta {
    pub key_mods: i32,
    pub rel: (f32, f32),
    /// 按住中的滑鼠鍵（`mouse_button::LMASK` 等）。
    pub buttons: u32,
    /// 絕對座標的滑鼠事件帶游標位置，`mouse_pos` 回報它。相對移動與按鍵事件為 `None`。
    pub cursor: Option<(i32, i32)>,
}

/// 待送的引擎事件。`touch` 為 `Some` 表示來自翻譯層。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pending {
    pub ev: Event,
    pub touch: Option<TouchMeta>,
}

impl Pending {
    pub fn plain(ev: Event) -> Pending {
        Pending { ev, touch: None }
    }
}

/// 觸控模式的執行期狀態，由 runner 持有。
pub(crate) struct TouchRt<A> {
    pub translator: TouchTranslator,
    converter: EngineEventConverter,
    source: Box<dyn TouchSnapshotSource<A>>,
    host: Box<dyn TouchHost>,
    pub snap: TouchSnapshot,
    inputs: Vec<EngineInput>,
    pub window: (u32, u32),
    pub insets: Insets,
    pub dp_scale: f32,
    /// 最新一筆輸入對話框的代號；結果的代號不同就丟棄。
    prompt_id: Option<u32>,
    host_events: Vec<HostEvent>,
    /// 桌面模擬：滑鼠左鍵按住中。
    pub mouse_down: bool,
}

impl<A> TouchRt<A> {
    pub fn new(
        source: Box<dyn TouchSnapshotSource<A>>,
        host: Box<dyn TouchHost>,
        settings: TouchSettings,
        charset: Option<HashSet<u32>>,
    ) -> TouchRt<A> {
        let mut translator = TouchTranslator::new(settings);
        if let Some(set) = charset {
            translator.set_charset_filter(Box::new(move |c| set.contains(&(c as u32))));
        }
        TouchRt {
            translator,
            converter: EngineEventConverter::new(SCREEN_WIDTH, 400),
            source,
            host,
            snap: TouchSnapshot::new(ScreenId::Fli, (SCREEN_WIDTH as u16, 400)),
            inputs: Vec::new(),
            window: (1, 1),
            insets: Insets::default(),
            dp_scale: 1.0,
            prompt_id: None,
            host_events: Vec::new(),
            mouse_down: false,
        }
    }

    /// 視窗大小、inset、密度改變。
    pub fn set_geometry(&mut self, window: (u32, u32), insets: Insets, dp_scale: f32) {
        self.window = window;
        self.insets = insets;
        self.dp_scale = dp_scale;
        self.translator.set_viewport(window, insets, dp_scale, self.snap.canvas);
    }

    /// 把翻譯層的輸出換成引擎事件。
    fn drain(&mut self, out: &mut Vec<Pending>) {
        let inputs = std::mem::take(&mut self.inputs);
        let mut evs = Vec::new();
        for inp in &inputs {
            self.converter.convert(inp, &mut evs);
            let cursor = match *inp {
                EngineInput::MouseMotion { x, y, .. }
                | EngineInput::MouseDown { x, y, .. }
                | EngineInput::MouseUp { x, y, .. } => Some((x, y)),
                _ => None,
            };
            let meta = TouchMeta {
                key_mods: self.converter.key_mods(),
                rel: self.converter.last_rel_delta(),
                buttons: self.converter.buttons(),
                cursor,
            };
            out.extend(evs.drain(..).map(|ev| Pending { ev, touch: Some(meta) }));
        }
        self.inputs = inputs;
        self.inputs.clear();
    }

    pub fn on_touch(&mut self, ev: TouchEvent, now: u64, out: &mut Vec<Pending>) {
        self.translator.on_touch(ev, now, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    /// 見 [`TouchHost::destroyed`]。
    pub fn host_destroyed(&self) -> bool {
        self.host.destroyed()
    }

    pub fn on_back(&mut self, now: u64, out: &mut Vec<Pending>) {
        self.translator.on_back(now, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    pub fn tick(&mut self, now: u64, out: &mut Vec<Pending>) {
        self.translator.on_tick(now, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    pub fn on_suspend(&mut self, now: u64, out: &mut Vec<Pending>) {
        self.translator.on_suspend(now, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    pub fn on_resume(&mut self, now: u64, out: &mut Vec<Pending>) {
        self.translator.on_resume(now, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    pub fn on_focus_lost(&mut self, now: u64, out: &mut Vec<Pending>) {
        self.translator.on_focus_lost(now, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    /// 交回最新一筆輸入對話框的結果（桌面模擬的 `prompt` 腳本指令也走這裡）。沒有待答的對話框時回傳假。
    pub fn answer_prompt(&mut self, text: Option<String>, out: &mut Vec<Pending>) -> bool {
        match self.prompt_id.take() {
            Some(id) => {
                self.text_result(id, id, text, out);
                true
            }
            None => false,
        }
    }

    fn text_result(&mut self, latest: u32, id: u32, text: Option<String>, out: &mut Vec<Pending>) {
        if id != latest {
            log::info!(target: "Touch", "丟棄過期的輸入結果（代號 {id}，最新 {latest}）");
            return;
        }
        self.translator.on_text_result(text, &self.snap, &mut self.inputs);
        self.drain(out);
    }

    /// 處理 Java 端的事件。inset 改變時回傳真，呼叫端要重算畫面配置。
    pub fn poll_host(&mut self, now: u64, out: &mut Vec<Pending>) -> bool {
        let mut evs = std::mem::take(&mut self.host_events);
        self.host.poll(&mut evs);
        let mut geometry = false;
        for e in evs.drain(..) {
            match e {
                HostEvent::TextResult { request_id, text } => match self.prompt_id {
                    Some(latest) => {
                        if latest == request_id {
                            self.prompt_id = None;
                        }
                        self.text_result(latest, request_id, text, out);
                    }
                    None => log::info!(target: "Touch", "沒有待答的輸入對話框，丟棄代號 {request_id} 的結果"),
                },
                HostEvent::Insets(i) => {
                    if i != self.insets {
                        log::info!(target: "Touch", "安全區 inset：{i:?}");
                        let (w, d) = (self.window, self.dp_scale);
                        self.set_geometry(w, i, d);
                        geometry = true;
                    }
                }
                HostEvent::Back => {
                    self.translator.on_back(now, &self.snap, &mut self.inputs);
                    self.drain(out);
                }
            }
        }
        self.host_events = evs;
        geometry
    }

    /// 繪製後向 app 取新快照。
    pub fn refresh(&mut self, app: &A, ctx: &SnapshotCtx) {
        self.snap = self.source.snapshot(app, ctx);
        self.converter.set_canvas(self.snap.canvas.0 as i32, self.snap.canvas.1 as i32);
    }

    /// 把翻譯層的請求交給 host。
    pub fn flush_requests(&mut self) {
        for r in self.translator.take_requests() {
            if let PlatformRequest::PromptText { request_id, .. } = &r {
                self.prompt_id = Some(*request_id);
            }
            self.host.request(&r);
        }
    }

    pub fn init_failed(&mut self, msg: &str) {
        self.host.init_failed(msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_touch::{OverlayMode, TouchPhase, WidgetKind};

    #[test]
    fn menu_layout_is_square_and_centered() {
        // 設計文件 4.1 節第 1 列：800 × 360 dp、單側瀏海 32 dp、640 × 400 → 0.90 dp/px，576 × 360 dp，黑邊 96 dp。
        let dp = 3.0;
        let ins = Insets { left: 96, top: 0, right: 0, bottom: 0 };
        let l = touch_layout((2400, 1080), ins, dp, DisplayProfile::Classic, false, 0);
        assert_eq!((l.game_w, l.game_h), (640, 400));
        assert_eq!(l.viewport, Rect { x: 384, y: 0, w: 1728, h: 1080 });
        let vp = Viewport::new((2400, 1080), ins, dp, (640, 400));
        assert!((vp.canvas_dp_per_px() - 0.9).abs() < 1e-9);
        assert!((vp.bar_dp() - 96.0).abs() < 1e-9);
        assert!(vp.is_docked());
        // 第 2 列 640 × 480：0.75 dp/px，480 × 360 dp，黑邊 144 dp。
        let l = touch_layout((2400, 1080), ins, dp, DisplayProfile::HdCrisp, false, 0);
        assert_eq!((l.game_w, l.game_h), (640, 480));
        assert_eq!(l.viewport, Rect { x: 528, y: 0, w: 1440, h: 1080 });
        let vp = Viewport::new((2400, 1080), ins, dp, (640, 480));
        assert!((vp.bar_dp() - 144.0).abs() < 1e-9);
        // 第 4 列 平板 1280 × 800 dp、640 × 480：1.67 dp/px，黑邊 107 dp，停靠。
        let vp = Viewport::new((2560, 1600), Insets::default(), 2.0, (640, 480));
        assert!((vp.bar_dp() - 106.67).abs() < 0.01 && vp.is_docked());
        // 第 3 列 640 × 400：2.00 dp/px，沒有黑邊，浮動。
        let l = touch_layout((2560, 1600), Insets::default(), 2.0, DisplayProfile::Classic, false, 0);
        assert_eq!(l.viewport, Rect { x: 0, y: 0, w: 2560, h: 1600 });
        assert!(!Viewport::new((2560, 1600), Insets::default(), 2.0, (640, 400)).is_docked());
    }

    #[test]
    fn battle_layout_reserves_dock_columns() {
        let dp = 3.0;
        let l = touch_layout((2400, 1080), Insets::default(), dp, DisplayProfile::Classic, true, 0);
        // 可用寬 2400 − 2 × 312 = 1776，N = 1080 / 400 = 2。
        assert_eq!((l.game_w, l.game_h), (888, 540));
        assert_eq!(l.viewport, Rect { x: 312, y: 0, w: 1776, h: 1080 });
        let vp = Viewport::new((2400, 1080), Insets::default(), dp, (888, 540));
        assert!(vp.is_docked());
        assert!((vp.bar_dp() - BATTLE_SIDE_DP).abs() < 1e-9);
        // user.conf 的 scale_factor 優先。
        let l = touch_layout((2400, 1080), Insets::default(), dp, DisplayProfile::HdCrisp, true, 3);
        assert_eq!((l.game_w, l.game_h), (592, 360));
        // 平板 2560 × 1600、2.0：N = 1600 / 480 = 3。
        let l = touch_layout((2560, 1600), Insets::default(), 2.0, DisplayProfile::HdCrisp, true, 0);
        assert_eq!((l.game_w, l.game_h), (714, 533));
    }

    #[test]
    fn minimal_and_fallback_snapshots() {
        let ctx = SnapshotCtx { canvas: (640, 480), native: false, text_input: false };
        let s = fallback_snapshot(&ctx);
        assert_eq!(s.screen, ScreenId::Map);
        assert!(s.zones.is_empty() && s.hotkeys.is_empty() && s.battle.is_none() && s.text_capture.is_none());
        let ctx = SnapshotCtx { canvas: (888, 540), native: true, text_input: false };
        let s = fallback_snapshot(&ctx);
        assert_eq!(s.screen, ScreenId::Gameplay);
        assert_eq!(s.canvas, (888, 540));
        assert_eq!(s.battle.as_ref().map(|b| b.alive), Some(0x0F));
        let ctx = SnapshotCtx { canvas: (640, 480), native: false, text_input: true };
        let s = minimal_snapshot(ScreenId::LoadSave, &ctx);
        assert_eq!(s.text_capture.as_ref().map(|t| t.max_bytes), Some(31));
        assert_eq!(minimal_snapshot(ScreenId::Conf, &ctx).text_capture.map(|t| t.max_bytes), Some(16));
    }

    #[test]
    fn touch_settings_file() {
        let s = parse_touch_settings(
            "# 設定\nswap_hands = true\nlong_press_fire=false # 關\nhaptics = false\nfloat_alpha_idle = 0.5\nnope = 1\n",
        );
        assert!(s.swap_hands && !s.long_press_fire && !s.haptics);
        assert_eq!(s.float_alpha_idle, 0.5);
        let d = parse_touch_settings("float_alpha_idle = 3\nswap_hands = yes\n");
        assert_eq!(d, TouchSettings::default());
    }

    #[test]
    fn sim_size_parsing() {
        assert_eq!(parse_size("2400x1080"), Some((2400, 1080)));
        assert_eq!(parse_size(" 1280X576 "), Some((1280, 576)));
        assert_eq!(parse_size("0x10"), None);
        assert_eq!(parse_size("1280"), None);
    }

    /// 測試用 host：記下請求，事件由測試放入。
    #[derive(Default)]
    struct TestHost {
        requests: std::rc::Rc<std::cell::RefCell<Vec<PlatformRequest>>>,
        events: std::rc::Rc<std::cell::RefCell<Vec<HostEvent>>>,
    }

    impl TouchHost for TestHost {
        fn request(&mut self, req: &PlatformRequest) {
            self.requests.borrow_mut().push(req.clone());
        }
        fn poll(&mut self, out: &mut Vec<HostEvent>) {
            out.append(&mut self.events.borrow_mut());
        }
    }

    fn rt_with(screen: ScreenId, text_input: bool) -> (TouchRt<()>, TestHost) {
        let host = TestHost::default();
        let shared = TestHost { requests: host.requests.clone(), events: host.events.clone() };
        let src = move |_: &(), ctx: &SnapshotCtx| minimal_snapshot(screen, ctx);
        let mut rt = TouchRt::new(Box::new(src), Box::new(shared), TouchSettings::default(), None);
        rt.refresh(&(), &SnapshotCtx { canvas: (640, 400), native: false, text_input });
        rt.set_geometry((2400, 1080), Insets::default(), 3.0);
        (rt, host)
    }

    #[test]
    fn menu_tap_becomes_motion_then_click_on_canvas() {
        let (mut rt, _) = rt_with(ScreenId::Main, false);
        let mut out = Vec::new();
        // 畫布 (100, 50) 的像素中心
        let vp = *rt.translator.viewport();
        let (x, y) = vp.pixel_center_px((100, 50));
        rt.on_touch(TouchEvent { id: 7, phase: TouchPhase::Started, x, y }, 1000, &mut out);
        rt.on_touch(TouchEvent { id: 7, phase: TouchPhase::Ended, x, y }, 1050, &mut out);
        let evs: Vec<_> = out.iter().map(|p| p.ev).collect();
        let down = evs.iter().position(|e| *e == Event::MouseDown { x: 100, y: 50, button: 1, key_mods: 0 });
        let up = evs.iter().position(|e| *e == Event::MouseUp { x: 100, y: 50, button: 1, key_mods: 0 });
        assert!(matches!((down, up), (Some(d), Some(u)) if d < u), "{evs:?}");
        assert!(out.iter().all(|p| p.touch.is_some()));
        // 放開後游標停在點擊處，按鍵遮罩清空
        let last = out.last().and_then(|p| p.touch).expect("觸控事件帶平台狀態");
        assert_eq!((last.cursor, last.buttons), (Some((100, 50)), 0));
    }

    #[test]
    fn back_widget_and_host_back_send_escape() {
        let (mut rt, host) = rt_with(ScreenId::Map, false);
        let mut out = Vec::new();
        let back = rt.translator.overlay().widget(WidgetKind::Back).expect("停靠模式有返回鈕").rect;
        let (x, y) = back.center();
        rt.on_touch(TouchEvent { id: 1, phase: TouchPhase::Started, x, y }, 10, &mut out);
        rt.on_touch(TouchEvent { id: 1, phase: TouchPhase::Ended, x, y }, 20, &mut out);
        host.events.borrow_mut().push(HostEvent::Back);
        assert!(!rt.poll_host(30, &mut out));
        let esc = fs_engine::io::keys::Key::code(fs_engine::io::keys::KeyCode::Escape);
        let downs = out.iter().filter(|p| p.ev == Event::KeyDown { key: esc, key_mods: 0 }).count();
        assert_eq!(downs, 2);
    }

    #[test]
    fn prompt_round_trip_drops_stale_ids() {
        let (mut rt, host) = rt_with(ScreenId::Conf, true);
        let mut out = Vec::new();
        // 公司設定出現文字焦點時，翻譯層自動開輸入對話框。
        rt.tick(100, &mut out);
        rt.flush_requests();
        let id = match host.requests.borrow().as_slice() {
            [PlatformRequest::PromptText { request_id, max_bytes, .. }] => {
                assert_eq!(*max_bytes, 16);
                *request_id
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(rt.translator.mode(), OverlayMode::TextPrompt);
        host.events.borrow_mut().push(HostEvent::TextResult { request_id: id + 9, text: Some("錯".into()) });
        rt.poll_host(110, &mut out);
        assert!(out.is_empty());
        host.events.borrow_mut().push(HostEvent::TextResult { request_id: id, text: Some("極道".into()) });
        rt.poll_host(120, &mut out);
        let texts: Vec<_> = out
            .iter()
            .filter_map(|p| match p.ev {
                Event::KeyDown { key, .. } if key.key_code == fs_engine::io::keys::KeyCode::Text => {
                    Some(key.code_point)
                }
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!['極' as u32, '道' as u32]);
        assert_eq!(rt.translator.mode(), OverlayMode::Normal);
    }

    #[test]
    fn insets_from_host_trigger_relayout() {
        let (mut rt, host) = rt_with(ScreenId::Main, false);
        let mut out = Vec::new();
        host.events.borrow_mut().push(HostEvent::Insets(Insets { left: 90, top: 0, right: 0, bottom: 0 }));
        assert!(rt.poll_host(5, &mut out));
        assert_eq!(rt.translator.viewport().usable.x, 90.0);
        host.events.borrow_mut().push(HostEvent::Insets(Insets { left: 90, top: 0, right: 0, bottom: 0 }));
        assert!(!rt.poll_host(6, &mut out));
    }
}
