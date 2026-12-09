// SPDX-License-Identifier: GPL-3.0-or-later
//! winit 事件迴圈與 [`System`] 實作。對應 C++ `SystemSDL` 與 `BaseApp::run`。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use fs_engine::app::Application;
use fs_engine::common::{DisplayProfile, Lang, Point2D};
use fs_engine::io::keys::KeyCode;
use fs_engine::system::{CursorKind, Event, System};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::audio::{self, AudioOut};
use crate::cursor::Cursors;
use crate::input::InputState;
use crate::presenter::Presenter;
use crate::viewport::{self, Layout};

/// 執行設定。
pub struct RunConfig {
    pub title: String,
    pub profile: DisplayProfile,
    pub fullscreen: bool,
    /// 對應 `user.conf` 的 `scale_factor`，0 表示自動。
    pub scale_factor: i32,
    /// `cursors/cursors.png` 的內容；None 表示用系統游標（Android 也是 None）。
    pub cursor_png: Option<Vec<u8>>,
    /// 跑滿這麼多幀後結束（headless 測試用）。
    pub exit_after_frames: Option<u64>,
    /// 在第 N 幀（從 1 起算）把畫布存成 PNG（對拍用）。
    pub dump_canvas: Option<(u64, PathBuf)>,
}

impl RunConfig {
    pub fn new(title: impl Into<String>, profile: DisplayProfile) -> RunConfig {
        RunConfig {
            title: title.into(),
            profile,
            fullscreen: false,
            scale_factor: 0,
            cursor_png: None,
            exit_after_frames: None,
            dump_canvas: None,
        }
    }
}

/// 平台服務的 winit 實作。
pub struct PlatformSystem {
    window: Option<Arc<Window>>,
    start: Instant,
    pub layout: Layout,
    pub input: InputState,
    profile: DisplayProfile,
    native: bool,
    fullscreen: bool,
    scale_factor: i32,
    pub cursor: CursorKind,
    pub cursor_visible: bool,
    quit: bool,
    win_size: (i32, i32),
}

impl PlatformSystem {
    fn new(cfg: &RunConfig) -> PlatformSystem {
        let (w, h) = viewport::default_window_size(cfg.profile);
        PlatformSystem {
            window: None,
            start: Instant::now(),
            layout: viewport::calculate(w as i32, h as i32, cfg.profile, false, cfg.scale_factor, cfg.fullscreen),
            input: InputState::default(),
            profile: cfg.profile,
            native: false,
            fullscreen: cfg.fullscreen,
            scale_factor: cfg.scale_factor,
            cursor: CursorKind::Menu,
            cursor_visible: false,
            quit: false,
            win_size: (w as i32, h as i32),
        }
    }

    fn relayout(&mut self) {
        self.layout = viewport::calculate(
            self.win_size.0,
            self.win_size.1,
            self.profile,
            self.native,
            self.scale_factor,
            self.fullscreen,
        );
    }
}

/// 系統語言。對應 C++ `SystemSDL::getLanguageFromSystem`；目前只讀 `LC_ALL`、`LC_MESSAGES`、`LANG`，
/// Windows 與 macOS 沒有這些變數時回英文（C++ 經 `SDL_GetPreferredLocales` 讀系統偏好，見 known-differences）。
pub fn system_language() -> Lang {
    let v = std::env::var("LC_ALL").or_else(|_| std::env::var("LC_MESSAGES")).or_else(|_| std::env::var("LANG"));
    let v = v.unwrap_or_default().to_ascii_lowercase();
    if v.starts_with("fr") {
        Lang::French
    } else if v.starts_with("it") {
        Lang::Italian
    } else if v.starts_with("de") {
        Lang::German
    } else {
        // C++ 版：沒有對應語言就回英文。
        Lang::English
    }
}

impl System for PlatformSystem {
    fn ticks(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn show_error(&self, msg: &str) {
        log::error!(target: "SystemSDL", "{msg}");
        eprintln!("極道梟雄 錯誤：{msg}");
    }

    fn set_native_aspect_ratio(&mut self, native: bool) {
        self.native = native;
        self.relayout();
    }

    fn game_width(&self) -> i32 {
        self.layout.game_w
    }

    fn game_height(&self) -> i32 {
        self.layout.game_h
    }

    fn mouse_pos(&self) -> (Point2D, u32) {
        let (x, y) = self.layout.window_to_game(self.input.window_mouse.0 as i32, self.input.window_mouse.1 as i32);
        (Point2D::new(x, y), self.input.buttons)
    }

    fn hide_cursor(&mut self) {
        self.cursor_visible = false;
    }

    fn show_cursor(&mut self) {
        self.cursor_visible = true;
    }

    fn set_cursor(&mut self, kind: CursorKind) {
        self.cursor = kind;
    }

    fn warp_mouse_to_center(&mut self) {
        let v = self.layout.viewport;
        if let Some(w) = &self.window {
            let _ = w.set_cursor_position(PhysicalPosition::new(v.x + v.w / 2, v.y + v.h / 2));
        }
    }

    fn set_relative_mouse_mode(&mut self, enabled: bool) {
        self.input.relative = enabled;
        if let Some(w) = &self.window {
            if enabled {
                if w.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                    let _ = w.set_cursor_grab(CursorGrabMode::Confined);
                }
            } else {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
            }
        }
    }

    fn warp_mouse_to(&mut self, game_x: i32, game_y: i32) {
        let (x, y) = self.layout.game_to_window(game_x, game_y);
        if let Some(w) = &self.window {
            let _ = w.set_cursor_position(PhysicalPosition::new(x, y));
        }
    }

    fn last_mouse_rel_delta(&self) -> (f32, f32) {
        self.input.last_rel
    }

    fn key_mod_state(&self) -> i32 {
        self.input.key_mods
    }

    fn is_key_down(&self, key: KeyCode) -> bool {
        self.input.is_key_down(key)
    }

    fn start_receive_text(&mut self) {
        self.input.text_enabled = true;
        if let Some(w) = &self.window {
            w.set_ime_allowed(true);
        }
    }

    fn stop_receive_text(&mut self) {
        self.input.text_enabled = false;
        if let Some(w) = &self.window {
            w.set_ime_allowed(false);
        }
    }

    fn language_from_system(&self) -> Lang {
        system_language()
    }

    fn request_quit(&mut self) {
        self.quit = true;
    }
}

struct Runner<A: Application> {
    app: A,
    cfg: RunConfig,
    sys: PlatformSystem,
    instance: Option<wgpu::Instance>,
    presenter: Option<Presenter>,
    cursors: Option<Cursors>,
    audio: Option<AudioOut>,
    pending: Vec<Event>,
    last_tick: u32,
    initialized: bool,
    frames: u64,
    error: Option<String>,
}

impl<A: Application> Runner<A> {
    fn fail(&mut self, el: &ActiveEventLoop, msg: String) {
        self.sys.show_error(&msg);
        self.error = Some(msg);
        el.exit();
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let now = self.sys.ticks();
        let diff = now.wrapping_sub(self.last_tick);
        self.app.on_mouse_down_timer(&mut self.sys, diff);
        let events = std::mem::take(&mut self.pending);
        for ev in events {
            self.app.on_event(&mut self.sys, ev);
        }
        if !self.app.is_running() || self.sys.quit {
            el.exit();
            return;
        }
        if diff == 0 {
            return;
        }
        let (gw, gh) = (self.sys.layout.game_w, self.sys.layout.game_h);
        {
            let c = self.app.canvas_mut();
            if c.width() != gw || c.height() != gh {
                c.resize(gw, gh);
            }
        }
        self.app.on_frame(&mut self.sys, diff);
        self.last_tick = now;
        self.frames += 1;
        if self.sys.cursor_visible
            && let Some(cur) = &self.cursors
        {
            let (x, y) = (self.sys.input.cursor_x, self.sys.input.cursor_y);
            cur.draw(self.app.canvas_mut(), self.sys.cursor, x, y);
        }
        if let Some((n, path)) = &self.cfg.dump_canvas
            && *n == self.frames
        {
            match self.app.canvas_mut().save_png(path) {
                Ok(()) => log::info!(target: "Runner", "畫布已存到 {}", path.display()),
                Err(e) => log::error!(target: "Runner", "存畫布失敗：{e}"),
            }
        }
        if let Some(p) = &mut self.presenter {
            let vp = self.sys.layout.viewport;
            p.present(self.app.canvas_mut(), vp);
        }
        if let Some(max) = self.cfg.exit_after_frames
            && self.frames >= max
        {
            el.exit();
        }
    }
}

impl<A: Application> ApplicationHandler for Runner<A> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.sys.window.is_none() {
            let (w, h) = viewport::default_window_size(self.cfg.profile);
            let mut attrs = Window::default_attributes()
                .with_title(self.cfg.title.clone())
                .with_inner_size(LogicalSize::new(w, h))
                .with_resizable(false);
            if self.cfg.fullscreen {
                attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
            }
            let window = match el.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(e) => return self.fail(el, format!("無法建立視窗：{e}")),
            };
            if self.cursors.is_some() {
                window.set_cursor_visible(false);
            }
            self.sys.window = Some(window);
        }
        let window = self.sys.window.clone().expect("window");
        let size = window.inner_size();
        self.sys.win_size = (size.width as i32, size.height as i32);
        self.sys.relayout();
        if self.instance.is_none() {
            let desc = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(el.owned_display_handle()));
            self.instance = Some(wgpu::Instance::new(desc));
        }
        if self.presenter.is_none() {
            let inst = self.instance.as_ref().expect("instance");
            match Presenter::new(inst, window.clone(), self.cfg.profile.smooth()) {
                Ok(p) => self.presenter = Some(p),
                Err(e) => return self.fail(el, format!("無法初始化繪圖：{e}")),
            }
        }
        if !self.initialized {
            self.initialized = true;
            if let Err(e) = self.app.init(&mut self.sys) {
                return self.fail(el, e.0);
            }
            if let Some(src) = self.app.audio() {
                self.audio = audio::start(src);
            }
            self.last_tick = self.sys.ticks();
        }
        el.set_control_flow(ControlFlow::Poll);
        window.request_redraw();
    }

    fn suspended(&mut self, _el: &ActiveEventLoop) {
        self.app.on_suspend(&mut self.sys);
        // Android 切背景時 surface 失效，回來時在 resumed 重建。
        self.presenter = None;
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let layout = self.sys.layout;
        match event {
            WindowEvent::CloseRequested => self.pending.push(Event::Quit),
            WindowEvent::Resized(size) => {
                self.sys.win_size = (size.width as i32, size.height as i32);
                self.sys.relayout();
                if let Some(p) = &mut self.presenter {
                    p.resize(size.width, size.height);
                }
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                self.sys.input.on_keyboard(&event, &mut self.pending);
            }
            WindowEvent::Ime(ime) => self.sys.input.on_ime(&ime, &mut self.pending),
            WindowEvent::CursorMoved { position, .. } => {
                self.sys.input.on_cursor_moved(position.x, position.y, &layout, &mut self.pending);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.sys.input.on_mouse_button(state, button, &layout, &mut self.pending);
            }
            WindowEvent::Focused(false) => {
                // 失去焦點時修飾鍵的放開事件可能收不到，清掉以免卡住（C++ 版無此處理，登記為 Rust 自有）。
                self.sys.input.key_mods = 0;
            }
            WindowEvent::RedrawRequested => {
                self.frame(el);
                if let Some(w) = &self.sys.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            let layout = self.sys.layout;
            self.sys.input.on_raw_motion(delta.0, delta.1, &layout, &mut self.pending);
        }
    }
}

/// 在既有的事件迴圈上執行（Android 由 `android_main` 建立帶 AndroidApp 的迴圈後呼叫）。
pub fn run_on<A: Application>(event_loop: EventLoop<()>, app: A, cfg: RunConfig) -> Result<(), String> {
    let cursors = match &cfg.cursor_png {
        Some(bytes) => match Cursors::from_png(bytes) {
            Ok(c) => Some(c),
            Err(e) => {
                log::error!(target: "SystemSDL", "無法載入游標圖：{e}");
                None
            }
        },
        None => None,
    };
    let sys = PlatformSystem::new(&cfg);
    let mut runner = Runner {
        app,
        cfg,
        sys,
        instance: None,
        presenter: None,
        cursors,
        audio: None,
        pending: Vec::new(),
        last_tick: 0,
        initialized: false,
        frames: 0,
        error: None,
    };
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())?;
    match runner.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// 桌面版進入點。
pub fn run<A: Application>(app: A, cfg: RunConfig) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    run_on(event_loop, app, cfg)
}
