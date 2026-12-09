// SPDX-License-Identifier: GPL-3.0-or-later
//! 選單工廠與各選單生命週期的測試（Rust 版新增）。

use fs_engine::app_context::AppContext;
use fs_engine::common::{Lang, SCREEN_WIDTH, screen_height};
use fs_engine::gfx::canvas::Canvas;
use fs_engine::menus::{MenuCtx, MenuFactory, MenuResources, Navigation};
use fs_engine::system::HeadlessSystem;
use fs_utils::io::file::FilePaths;
use fs_utils::misc::rng::GameRng;
use fs_utils::testdata::{freesynd_data_dir, synd_data_dir};

use crate::app::GameState;
use crate::core::tests::test_context;
use crate::menus::game_menu_factory::GameMenuFactory;
use crate::menus::game_menu_id::*;

struct Harness {
    res: MenuResources,
    app: AppContext,
    game: GameState,
    sys: HeadlessSystem,
    canvas: Canvas,
    nav: Navigation,
}

impl Harness {
    fn new(app: AppContext, res: MenuResources) -> Harness {
        let mut game = GameState::with_rng(GameRng::with_seed(42));
        assert!(game.ctrl.reset(&app));
        Harness { res, app, game, sys: HeadlessSystem::new(), canvas: Canvas::new(SCREEN_WIDTH, screen_height()), nav: Navigation::new() }
    }

    fn ctx(&mut self) -> MenuCtx<'_, GameState> {
        MenuCtx { res: &mut self.res, app: &mut self.app, game: &mut self.game, sys: &mut self.sys, canvas: &mut self.canvas, nav: &mut self.nav }
    }

    /// 建立、顯示、跑幾幀、離開，回傳畫布上非黑像素的數量。
    fn run_lifecycle(&mut self, id: i32) -> usize {
        let mut factory = GameMenuFactory::new();
        let mut ctx = self.ctx();
        let mut menu = factory.create_custom_menu(&mut ctx, id).unwrap_or_else(|| panic!("選單 {id}"));
        assert_eq!(menu.base().id(), id);
        menu.handle_before_show(&mut ctx);
        for _ in 0..3 {
            menu.handle_tick(&mut ctx, 16);
            fs_engine::menus::menu::render(menu.as_mut(), &mut ctx);
        }
        let painted = count_painted(ctx.canvas);
        fs_engine::menus::menu::leave(menu.as_mut(), &mut ctx);
        painted
    }
}

fn count_painted(c: &Canvas) -> usize {
    // 不看 alpha：RGB 不是 0 就算有畫
    c.pixels().iter().filter(|&&p| p & 0x00FF_FFFF != 0).count()
}

/// 不含 FLI 的選單。
const SCREEN_MENUS: [i32; 10] =
    [MENU_ID_MAIN, MENU_ID_BRIEF, MENU_ID_CONF, MENU_ID_DEBRIEF, MENU_ID_GAMEPLAY, MENU_ID_LOADING, MENU_ID_RESEARCH, MENU_ID_SELECT, MENU_ID_LD_SAVE, MENU_ID_MAP];

#[test]
fn factory_creates_every_id() {
    let mut h = Harness::new(test_context("factory"), MenuResources::new());
    let mut factory = GameMenuFactory::new();
    for id in ALL_MENU_IDS {
        let mut ctx = h.ctx();
        let m = factory.create_custom_menu(&mut ctx, id);
        assert!(m.is_some(), "選單 {id}");
        assert_eq!(m.unwrap().base().id(), id);
    }
    // C++ 不建立遊戲失敗動畫與未知 id
    let mut ctx = h.ctx();
    assert!(factory.create_custom_menu(&mut ctx, MENU_ID_FLI_GAME_LOST).is_none());
    assert!(factory.create_custom_menu(&mut ctx, 1234).is_none());
}

#[test]
fn show_and_leave_animations() {
    let f = GameMenuFactory::new();
    assert_eq!(f.get_show_animation(MENU_ID_MAIN), "moption.dat");
    assert_eq!(f.get_leave_animation(MENU_ID_MAP), "mmapout.dat");
    assert!(!f.has_show_animation(MENU_ID_LOADING));
    assert!(!f.has_leave_animation(MENU_ID_FLI_INTRO));
    for id in [MENU_ID_MAIN, MENU_ID_BRIEF, MENU_ID_CONF, MENU_ID_DEBRIEF, MENU_ID_RESEARCH, MENU_ID_SELECT, MENU_ID_LD_SAVE, MENU_ID_MAP] {
        assert!(f.has_show_animation(id) && f.has_leave_animation(id), "選單 {id}");
    }
}

#[test]
fn every_menu_lifecycle_without_original_data() {
    let mut h = Harness::new(test_context("lifecycle"), MenuResources::new());
    for id in SCREEN_MENUS {
        h.run_lifecycle(id);
    }
}

/// 有原版資料時：真的選單資源、tile 與 `mmapblk.dat`。
#[test]
fn every_menu_lifecycle_with_original_data() {
    let Some(synd) = synd_data_dir() else {
        eprintln!("略過：沒有設定 FSR_SYND_DATA");
        return;
    };
    let dir = std::env::temp_dir().join(format!("fs-game-menus-orig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let paths = FilePaths::new(freesynd_data_dir(), &synd, &dir, &dir);
    let mut app = AppContext::new();
    app.read_configuration_with_paths(paths, &dir.display().to_string(), Lang::ChineseTc).unwrap();
    let mut res = MenuResources::new();
    res.initialize(&app, false).unwrap();
    let mut h = Harness::new(app, res);
    assert!(h.game.ctrl.initialize(&h.app));
    for id in SCREEN_MENUS {
        let painted = h.run_lifecycle(id);
        // 這些選單都會畫東西（文字、logo、地區或人形）
        assert!(painted > 0, "選單 {id} 沒有畫任何東西");
        h.canvas = Canvas::new(SCREEN_WIDTH, screen_height());
    }
}
