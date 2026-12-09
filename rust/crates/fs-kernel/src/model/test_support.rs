// SPDX-License-Identifier: GPL-3.0-or-later
//! 測試共用的建構函式。只用 FreeSynd 自有資料（`rust/assets` 的語言檔與 `ref/*.dat`），不依賴原版資料。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fs_engine::app_context::AppContext;
use fs_engine::common::Lang;
use fs_utils::io::config_file::ConfigFile;
use fs_utils::io::file::FilePaths;

use super::weapon::{Weapon, WeaponType};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 載入指定語言的 `AppContext`，資料夾指向 `rust/assets`。
pub(crate) fn test_ctx(lang: Lang) -> AppContext {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let conf_dir = std::env::temp_dir().join(format!("fsr-kernel-test-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&conf_dir);
    std::fs::create_dir_all(&conf_dir).expect("建立使用者設定資料夾");
    let data = fs_utils::testdata::freesynd_data_dir();
    let mut paths = FilePaths::default();
    paths.set_freesynd_data_folder(&data.display().to_string());
    let mut ctx = AppContext::new();
    ctx.read_configuration_with_paths(paths, &conf_dir.display().to_string(), lang)
        .expect("AppContext 初始化失敗");
    let _ = std::fs::remove_dir_all(&conf_dir);
    ctx
}

/// 英文語言檔的 `AppContext`。
pub(crate) fn test_ctx_en() -> AppContext {
    test_ctx(Lang::English)
}

/// 讀 `rust/assets/ref/weapons.dat`。
pub(crate) fn weapons_conf() -> ConfigFile {
    let p = fs_utils::testdata::freesynd_data_dir().join("ref/weapons.dat");
    ConfigFile::from_file(p).expect("weapons.dat")
}

/// 以 `weapons.dat` 建立指定類型的武器類別。
pub(crate) fn weapon(ctx: &AppContext, wt: WeaponType) -> Arc<Weapon> {
    Arc::new(Weapon::new(wt, &weapons_conf(), ctx).expect("Weapon::new"))
}

/// 測試用暫存檔路徑，行程結束前由測試自行刪除。
pub(crate) fn temp_file(name: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("fsr-kernel-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{n}-{name}"))
}

/// FNV-1a 64 位元雜湊，對拍用 C++ 參考程式（kmeta 的 golden 產生器）用同一個演算法。
pub(crate) fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// 對拍用的線性同餘亂數，與 golden 產生器的 `lcg` 相同。
pub(crate) fn lcg(s: &mut u32) -> u32 {
    *s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *s >> 8
}

/// 以 `PortableFile` 寫入暫存檔，回傳檔案內容後刪除暫存檔。
pub(crate) fn save_bytes(
    f: impl FnOnce(&mut fs_utils::io::portable_file::PortableFile),
) -> Vec<u8> {
    use fs_utils::io::portable_file::PortableFile;
    let path = temp_file("save.bin");
    let mut pf = PortableFile::new();
    pf.open_to_overwrite(&path).expect("開啟暫存檔");
    f(&mut pf);
    pf.flush().expect("flush");
    drop(pf);
    let data = std::fs::read(&path).expect("讀回暫存檔");
    let _ = std::fs::remove_file(&path);
    data
}

/// 合成的小地圖（4×3 格、2 層，不含原版資料），任務的單元測試用。
pub(crate) fn tiny_map() -> super::map::Map {
    let tm = fs_engine::gfx::tile_manager::TileManager::new();
    let mut m = super::map::Map::new(&tm, 1);
    let (mx, my, mz) = (4u32, 3u32, 2u32);
    let mut data = Vec::new();
    for v in [mx, my, mz] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    let n = mx * my;
    let base = n * 4;
    for i in 0..n {
        data.extend_from_slice(&(base + i * mz).to_le_bytes());
    }
    for _ in 0..n {
        // 最底層是地面（walkdata 由 tile 決定，空的 TileManager 全為 0）
        data.extend_from_slice(&[1, 0]);
    }
    assert!(m.load_map(&data));
    m
}

/// 以 [`tiny_map`] 建立的空任務，亂數種子固定。
pub(crate) fn tiny_mission() -> super::mission::Mission {
    let infos = super::level_data::MapInfos::parse(&[0u8; super::level_data::MapInfos::SIZE]);
    super::mission::Mission::new(&infos, Arc::new(tiny_map()), fs_utils::misc::rng::GameRng::with_seed(1))
}

/// 合成的動畫表：每個動畫都只有一個影格（不含原版資料）。編號 0 到 `n - 1` 都可以播放。
pub(crate) fn tiny_anim_mgr(n: u16) -> fs_engine::gfx::animation_manager::AnimationManager {
    use fs_engine::gfx::animation_manager::{AnimationManager, GameSpriteFrame, GameSpriteFrameElement};
    let mut am = AnimationManager::new();
    am.add_frame_element(GameSpriteFrameElement::default());
    am.add_frame(GameSpriteFrame { flags: 0x0100, ..GameSpriteFrame::default() });
    for _ in 0..n {
        am.add_frames_animation(0);
    }
    am
}
