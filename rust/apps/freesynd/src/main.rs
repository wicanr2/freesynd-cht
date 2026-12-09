// SPDX-License-Identifier: GPL-3.0-or-later
//! 桌面主程式，對應 C++ `game/freesynd.cpp`。
//!
//! 目前為平台層驗收用的測試畫面：色階、格線、游標。遊戲 App 接上後改為正式進入點。

use fs_engine::app::Application;
use fs_engine::common::{Color, DisplayProfile, InitializationFailed, Point2D, set_display_profile};
use fs_engine::gfx::canvas::Canvas;
use fs_engine::system::{CursorKind, Event, System};
use fs_platform::RunConfig;

struct TestPattern {
    canvas: Canvas,
    running: bool,
    clicks: u32,
}

impl Application for TestPattern {
    fn init(&mut self, sys: &mut dyn System) -> Result<(), InitializationFailed> {
        sys.show_cursor();
        sys.set_cursor(CursorKind::Menu);
        Ok(())
    }
    fn on_mouse_down_timer(&mut self, _sys: &mut dyn System, _diff: u32) {}
    fn on_event(&mut self, _sys: &mut dyn System, ev: Event) {
        match ev {
            Event::Quit => self.running = false,
            Event::MouseDown { .. } => self.clicks += 1,
            Event::KeyDown { key, .. } if key.key_code == fs_engine::io::keys::KeyCode::Escape => self.running = false,
            _ => {}
        }
    }
    fn on_frame(&mut self, _sys: &mut dyn System, _diff: u32) {
        let c = &mut self.canvas;
        c.clear(Color::BLACK);
        let (w, h) = (c.width(), c.height());
        for x in 0..w {
            let v = (x * 255 / w.max(1)) as u8;
            c.draw_vline(Point2D::new(x, 0), h / 4, Color::rgb(v, 0, 255 - v));
        }
        for y in (0..h).step_by(40) {
            c.draw_hline(Point2D::new(0, y), w, Color::rgb(80, 80, 80));
        }
        for x in (0..w).step_by(40) {
            c.draw_vline(Point2D::new(x, 0), h, Color::rgb(80, 80, 80));
        }
        c.draw_rect(Point2D::new(0, 0), w, h, Color::rgb(255, 255, 0));
        c.draw_fill_rect(Point2D::new(10 + (self.clicks as i32 % 10) * 20, h / 2), 16, 16, Color::rgb(0, 255, 0));
    }
    fn canvas_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }
    fn is_running(&self) -> bool {
        self.running
    }
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let profile = std::env::var("FSR_PROFILE").ok().and_then(|s| DisplayProfile::from_name(&s)).unwrap_or(DisplayProfile::HdCrisp);
    set_display_profile(profile);
    let mut cfg = RunConfig::new("極道梟雄", profile);
    let cursor_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/cursors/cursors.png");
    cfg.cursor_png = std::fs::read(cursor_path).ok();
    if let Ok(n) = std::env::var("FSR_EXIT_AFTER") {
        cfg.exit_after_frames = n.parse().ok();
    }
    if let Ok(p) = std::env::var("FSR_DUMP") {
        cfg.dump_canvas = Some((cfg.exit_after_frames.unwrap_or(5).saturating_sub(1).max(1), p.into()));
    }
    let app = TestPattern { canvas: Canvas::new(640, profile.screen_height()), running: true, clicks: 0 };
    if let Err(e) = fs_platform::run(app, cfg) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
