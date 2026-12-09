// SPDX-License-Identifier: GPL-3.0-or-later
//! 遊戲進度與存檔的測試（Rust 版新增）。

use std::path::PathBuf;

use fs_engine::app_context::AppContext;
use fs_engine::common::Lang;
use fs_engine::gfx::logo_manager::LogoManager;
use fs_utils::io::file::FilePaths;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::rng::GameRng;
use fs_utils::testdata::freesynd_data_dir;

use super::game_controller::{GameController, SAVE_NAME_LEN};
use super::game_session::{GameSession, NAME_MAX_SIZE, NB_MISSION, StatusBlk};

/// 測試用的暫存資料夾。
fn temp_dir(tag: &str) -> PathBuf {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("fs-game-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 只有 FreeSynd 自有資料（語言檔、武器定義）的設定；原版資料夾不存在。
pub(crate) fn test_context(tag: &str) -> AppContext {
    let dir = temp_dir(tag);
    let paths = FilePaths::new(freesynd_data_dir(), dir.join("no-original"), &dir, &dir);
    let mut ctx = AppContext::new();
    ctx.read_configuration_with_paths(paths, &dir.display().to_string(), Lang::English).unwrap();
    ctx
}

fn write_to_bytes(tag: &str, f: impl FnOnce(&mut PortableFile)) -> Vec<u8> {
    let path = temp_dir(tag).join("out.bin");
    let mut pf = PortableFile::new();
    pf.open_to_overwrite(&path).unwrap();
    f(&mut pf);
    pf.flush().unwrap();
    drop(pf);
    std::fs::read(&path).unwrap()
}

fn new_controller(ctx: &AppContext, seed: u32) -> GameController {
    let mut c = GameController::new(GameRng::with_seed(seed));
    assert!(c.reset(ctx));
    c
}

#[test]
fn session_layout_is_1406_bytes() {
    let ctx = test_context("layout");
    let c = new_controller(&ctx, 7);
    let mut s = GameSession::new();
    s.set_company_name("ABC");
    s.set_user_name("0123456789abcdefXYZ");
    s.set_logo(3);
    s.set_logo_colour(5);
    s.set_money(0x0102_0304);
    let bytes = write_to_bytes("layout", |f| {
        s.save_to_file(f);
    });
    // 名稱 16 + 16，logo、顏色、金錢、年、日、時各 4，地區 50 × (6 × 4 + 3)
    assert_eq!(bytes.len(), 2 * NAME_MAX_SIZE + 6 * 4 + NB_MISSION * 27);
    assert_eq!(&bytes[0..4], b"ABC\0");
    // 超過 16 位元組的名稱被截斷，沒有 NUL
    assert_eq!(&bytes[16..32], b"0123456789abcdef");
    // 大端序
    assert_eq!(&bytes[32..36], &[0, 0, 0, 3]);
    assert_eq!(&bytes[36..40], &[0, 0, 0, 5]);
    assert_eq!(&bytes[40..44], &[1, 2, 3, 4]);
    drop(c);
}

#[test]
fn session_round_trip_keeps_blocks_and_copies_time_bug() {
    let ctx = test_context("session");
    let logos = LogoManager::new();
    let mut c = new_controller(&ctx, 11);
    let s = c.session_mut();
    s.set_company_name("公司");
    s.set_user_name("玩家");
    s.set_money(123_456);
    s.block_mut(3).status = StatusBlk::Finished;
    s.block_mut(3).tax = 55;
    s.block_mut(3).info_level = 2;
    s.block_mut(4).enhance_level = 3;
    s.add_elapsed_time(1000 * 60 * 30);
    let saved_time = s.current_time();
    let bytes = write_to_bytes("session", |f| {
        c.session().save_to_file(f);
    });

    let mut loaded = GameSession::new();
    let before = loaded.current_time();
    let mut f = PortableFile::from_bytes(bytes.clone());
    assert!(loaded.load_from_file(&mut f, &FormatVersion::new(1, 3), &logos));
    assert_eq!(loaded.company_name(), "公司");
    assert_eq!(loaded.user_name(), "玩家");
    assert_eq!(loaded.money(), 123_456);
    for i in 0..NB_MISSION {
        let (a, b) = (c.session().block(i), loaded.block(i));
        assert_eq!(
            (a.population, a.tax, a.pop_status, a.status),
            (b.population, b.tax, b.pop_status, b.status),
            "地區 {i}"
        );
        assert_eq!(
            (a.syndicate_owner, a.info_level, a.enhance_level),
            (b.syndicate_owner, b.info_level, b.enhance_level),
            "地區 {i}"
        );
    }
    // C++ setTime(read32(), read32(), read32()) 由右至左求值：小時欄收到年份（85），set_time 拒絕，時間不變
    assert!(saved_time.current_year() >= 85);
    let after = loaded.current_time();
    assert_eq!(
        (after.current_year(), after.current_day(), after.current_hour()),
        (before.current_year(), before.current_day(), before.current_hour())
    );
}

#[test]
fn full_save_round_trip_is_byte_identical() {
    let ctx = test_context("full");
    let logos = LogoManager::new();
    let mut c = new_controller(&ctx, 3);
    c.set_cheat_code("STACKED");
    c.session_mut().set_company_name("SYNDICATE");
    let first = write_to_bytes("full1", |f| c.write_save(f, "存檔一"));
    // 版本 1.3，名稱 31 位元組
    assert_eq!(&first[0..2], &[1, 3]);
    let name = "存檔一".as_bytes();
    assert_eq!(&first[2..2 + name.len()], name);
    assert!(first[2 + name.len()..2 + SAVE_NAME_LEN].iter().all(|&b| b == 0));

    let mut d = new_controller(&ctx, 99);
    let mut f = PortableFile::from_bytes(first.clone());
    assert!(d.read_save(&ctx, &logos, &mut f));
    let second = write_to_bytes("full2", |f| d.write_save(f, "存檔一"));
    // 時間欄位因 C++ 的求值順序在讀取時遺失（年、日、時共 12 位元組）
    let t = 2 + SAVE_NAME_LEN + 2 * NAME_MAX_SIZE + 12;
    assert_eq!(first.len(), second.len());
    assert_eq!(&first[..t], &second[..t]);
    assert_eq!(&first[t + 12..], &second[t + 12..]);
    assert_eq!(d.session().company_name(), "SYNDICATE");
    assert_eq!(d.session().money(), c.session().money());
}

#[test]
fn newer_version_is_rejected() {
    let ctx = test_context("ver");
    let logos = LogoManager::new();
    let mut c = new_controller(&ctx, 1);
    let mut f = PortableFile::from_bytes(vec![1, 4, 0, 0]);
    assert!(!c.read_save(&ctx, &logos, &mut f));
    let mut f = PortableFile::from_bytes(vec![2, 0, 0, 0]);
    assert!(!c.read_save(&ctx, &logos, &mut f));
}

#[test]
fn save_slots_on_disk() {
    let ctx = test_context("slots");
    let c = new_controller(&ctx, 5);
    assert!(c.save_game_to_file(&ctx.paths, 2, "SLOT TWO"));
    let names = ctx.paths.get_game_saved_names().unwrap();
    assert_eq!(names.len(), 10);
    assert_eq!(names[2], "SLOT TWO");
    assert!(names[0].is_empty());
}

#[test]
fn reset_gives_default_session() {
    let ctx = test_context("reset");
    let c = new_controller(&ctx, 8);
    let s = c.session();
    assert_eq!(s.money(), 30000);
    assert_eq!(s.selected_block_id(), 9);
    assert_eq!(s.selected_block().status, StatusBlk::Avail);
    assert_eq!(s.blocks().iter().filter(|b| b.status == StatusBlk::Avail).count(), 1);
    // 每個敵對財團 7 個地區，最後一個 8 個
    let mut count = [0; 7];
    for b in s.blocks() {
        count[b.syndicate_owner as usize] += 1;
    }
    assert_eq!(count, [7, 7, 7, 7, 7, 7, 8]);
    // 預設 8 名幹員，小隊 4 人
    assert!(c.agents().squad_member(0).is_some());
}

/// C++ 參考版存的檔（環境變數 `FSR_CPP_SAVE` 指定路徑；未設定時略過）：Rust 讀入後再存，
/// 除了讀取時遺失的時間欄位，位元組要完全相同。
#[test]
fn cpp_save_round_trip() {
    let Some(path) = std::env::var_os("FSR_CPP_SAVE").map(PathBuf::from).filter(|p| p.is_file()) else {
        eprintln!("略過：沒有設定 FSR_CPP_SAVE");
        return;
    };
    let ctx = test_context("cpp");
    let logos = LogoManager::new();
    let original = std::fs::read(&path).unwrap();
    let mut c = new_controller(&ctx, 1);
    let mut f = PortableFile::from_bytes(original.clone());
    assert!(c.read_save(&ctx, &logos, &mut f));
    // 存檔名稱：31 位元組、NUL 結尾
    let name_bytes = &original[2..2 + SAVE_NAME_LEN];
    let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(SAVE_NAME_LEN);
    let name = String::from_utf8_lossy(&name_bytes[..end]).to_string();
    let again = write_to_bytes("cpp", |f| c.write_save(f, &name));
    let t = 2 + SAVE_NAME_LEN + 2 * NAME_MAX_SIZE + 12;
    assert_eq!(original.len(), again.len());
    assert_eq!(&original[..t], &again[..t]);
    assert_eq!(&original[t + 12..], &again[t + 12..]);
}
