// SPDX-License-Identifier: GPL-3.0-or-later
//! 桌面觸控模擬，快照來源與 Android 版相同（[`freesynd::snapshot::menu_snapshot`]）。
//!
//! 桌面主程式的 `FSR_TOUCH_SIM=1` 用 `fs_platform::fallback_snapshot`，所有選單畫面都當成世界地圖，返回鍵一律送 Esc。
//! 本範例改用目前選單代號，主選單的返回會開「離開遊戲？」確認頁，與 Android 版行為相同。
//!
//! 讀設定的步驟同桌面主程式：`FSR_SYND_DATA` 指原版資料夾（設定後不讀 `freesynd.ini`），`FSR_DATA_DIR` 指
//! FreeSynd 自有資料夾（預設 repo 的 `rust/assets`），`FSR_PROFILE` 蓋過顯示設定檔，`FSR_SEED` 固定亂數種子。
//! 模擬參數見 `fs_platform::TouchSimConfig::from_env`，腳本指令見 `fs_platform::runner`。
//!
//! ```text
//! cargo run -p freesynd-android --example touch_sim -- -u <user.conf 所在資料夾>
//! ```

use std::path::{Path, PathBuf};

use fs_engine::base_app::CliOutcome;
use fs_engine::common::{DisplayProfile, set_display_profile};
use fs_game::{GameState, new_app};
use fs_platform::{RunConfig, SnapshotCtx};
use fs_utils::io::file::FilePaths;
use fs_utils::misc::rng::GameRng;

fn main() {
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
    let stderr = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).build();
    if let Err(e) = fs_utils::log::initialize_with_chain(app.cli.log_mask(), "game.log", Some(Box::new(stderr))) {
        eprintln!("game.log 開不了：{e}");
    }

    let lang = fs_platform::system_language();
    let res = match std::env::var("FSR_SYND_DATA") {
        Ok(synd) => {
            let assets = std::env::var("FSR_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
            let paths = FilePaths::new(assets, synd, "", ".");
            let user = app.cli.user_conf_dir().to_string();
            app.read_configuration_with_paths(paths, &user, lang)
        }
        Err(_) => app.read_configuration(lang),
    };
    if let Err(e) = res {
        eprintln!("{}", e.0);
        std::process::exit(1);
    }

    let profile = std::env::var("FSR_PROFILE")
        .ok()
        .and_then(|s| DisplayProfile::from_name(&s))
        .unwrap_or(app.context.display_profile());
    set_display_profile(profile);

    let mut cfg = RunConfig::new("極道梟雄", profile);
    cfg.scale_factor = app.context.scale_factor();
    if let Err(e) = cfg.apply_env() {
        eprintln!("{e}");
        std::process::exit(1);
    }

    let source = Box::new(|a: &_, ctx: &SnapshotCtx| freesynd::snapshot::menu_snapshot(a, ctx));
    if let Err(e) = fs_platform::run_touch_sim(app, cfg, source) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
