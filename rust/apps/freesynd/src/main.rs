// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/freesynd.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 桌面主程式：Linux、Windows、macOS。步驟見 `fs_engine::base_app` 的模組說明：
//! 解析命令列、開日誌、讀設定、設定顯示設定檔，交給 `fs_platform::run`。
//!
//! 資料夾預設照 C++ 讀 `freesynd.ini`（`freesynd_data_dir`、`data_dir`）。開發與測試可改用環境變數，
//! 不需要 `freesynd.ini`：
//!
//! | 變數 | 意思 |
//! |---|---|
//! | `FSR_SYND_DATA` | 原版資料夾。設定後不讀 `freesynd.ini` |
//! | `FSR_DATA_DIR` | FreeSynd 自有資料夾，預設是 repo 的 `rust/assets`（只在設定 `FSR_SYND_DATA` 時使用） |
//! | `FSR_PROFILE` | 蓋過 `user.conf` 的 `display_profile`：`classic`、`hd-crisp`、`hd-smooth` |
//! | `FSR_SEED` | 固定亂數種子（決定性試玩）；未設定時以時間為種子，同 C++ `srand(time(NULL))` |
//!
//! 平台層另外認得 `FSR_EXIT_AFTER`、`FSR_DUMP`、`FSR_SCRIPT`、`FSR_FIXED_DT`，見 `fs_platform::runner`。
//! `FSR_TOUCH_SIM=1` 走觸控模擬（參數見 `fs_platform::TouchSimConfig::from_env`），快照來自
//! `fs_game::touch::touch_snapshot_for`，與 Android 版相同。

use std::path::{Path, PathBuf};

use fs_engine::base_app::CliOutcome;
use fs_engine::common::{DisplayProfile, set_display_profile};
use fs_game::{GameState, new_app};
use fs_platform::{RunConfig, SnapshotCtx, TouchSimConfig};
use fs_utils::io::file::FilePaths;
use fs_utils::misc::rng::GameRng;

/// C++ 主程式開頭印的版本列。
const VERSION_LINE: &str = "FreeSynd v0.959 (mar 2026)";

/// 未設定 `FSR_DATA_DIR` 時的 FreeSynd 自有資料夾。
fn default_assets_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// 開日誌：照 C++ 寫 `game.log`，同時轉送到標準錯誤（`RUST_LOG` 控制，預設 info）。
fn init_logging(mask: &str) {
    let stderr = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).build();
    if let Err(e) = fs_utils::log::initialize_with_chain(mask, "game.log", Some(Box::new(stderr))) {
        // game.log 開不了（例如目前資料夾不能寫）：只寫標準錯誤
        let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).try_init();
        log::warn!(target: "Main", "Cannot open game.log: {e}");
    }
}

fn main() {
    println!("{VERSION_LINE}");

    let game = match std::env::var("FSR_SEED").ok().and_then(|s| s.trim().parse::<u32>().ok()) {
        Some(seed) => GameState::with_rng(GameRng::with_seed(seed)),
        None => GameState::new(),
    };
    let mut app = new_app(game);
    match app.parse_command_line(std::env::args()) {
        CliOutcome::Run => {}
        CliOutcome::Help => return,
        CliOutcome::Error => std::process::exit(1),
    }
    init_logging(app.cli.log_mask());

    let lang = fs_platform::system_language();
    let res = match std::env::var("FSR_SYND_DATA") {
        Ok(synd) => {
            let assets = std::env::var("FSR_DATA_DIR").map(PathBuf::from).unwrap_or_else(|_| default_assets_dir());
            let paths = FilePaths::new(assets, synd, "", ".");
            let user = app.cli.user_conf_dir().to_string();
            app.read_configuration_with_paths(paths, &user, lang)
        }
        Err(_) => app.read_configuration(lang),
    };
    if let Err(e) = res {
        log::error!(target: "Main", "{}", e.0);
        eprintln!("{}", e.0);
        std::process::exit(1);
    }

    let profile = std::env::var("FSR_PROFILE")
        .ok()
        .and_then(|s| DisplayProfile::from_name(&s))
        .unwrap_or(app.context.display_profile());
    set_display_profile(profile);

    let mut cfg = RunConfig::new("極道梟雄", profile);
    cfg.fullscreen = app.context.is_full_screen();
    cfg.scale_factor = app.context.scale_factor();
    let cursor_path = app.context.paths.get_freesynd_data_full_path("cursors/cursors.png");
    cfg.cursor_png = std::fs::read(&cursor_path).ok();
    if cfg.cursor_png.is_none() {
        log::warn!(target: "Main", "Cannot read cursor image {}", cursor_path.display());
    }
    if let Err(e) = cfg.apply_env() {
        eprintln!("{e}");
        std::process::exit(1);
    }

    let touch_sim = match TouchSimConfig::from_env() {
        Ok(sim) => sim.is_some(),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let res = if touch_sim {
        // 與 Android 版相同，進入任務檢討與世界地圖時寫 auto.fsg
        app.game.set_auto_save(true);
        let source = Box::new(|a: &_, ctx: &SnapshotCtx| fs_game::touch::touch_snapshot_for(a, ctx.canvas, ctx.native));
        let lang = app.context.curr_language();
        fs_platform::run_touch_sim(app, cfg, source, lang)
    } else {
        fs_platform::run(app, cfg)
    };
    if let Err(e) = res {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
