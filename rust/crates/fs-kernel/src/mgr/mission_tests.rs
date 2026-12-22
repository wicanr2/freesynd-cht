// SPDX-License-Identifier: GPL-3.0-or-later
//! 以原版資料載入全部 50 關（`MissionManager::load_mission`，含地表，調色盤 1）。沒有原版資料（`FSR_SYND_DATA`）時略過。
//!
//! 每關的設定照「新遊戲後直接進任務」：`IdCounters` 從預設值開始，依序 `WeaponManager::reset`、`ModManager::reset`、
//! `AgentManager::reset(false)`，任務亂數 `GameRng::with_seed(關卡編號)`，語言英文、聰明 AI 照預設設定檔。
//!
//! 檢查項目：
//!
//! - 物件數與任務資料一致（行人依 `loadInstance` 的過濾條件、車輛、地上武器、sfx 8 個）。
//! - 交叉參照一致：乘客與車輛、武器與持有者、小隊與我方幹員、非我方行人的目前動作是預設動作鏈的開頭。
//! - 地圖尺寸與地圖檔標頭一致。
//! - 每關每個類別的欄位摘要（`mission_dump`）的行數與 SHA-256，與 C++ 參考版的 `rust/oracle/expected/kernel-missions.json`
//!   逐項比對（格式見 `rust/oracle/README.md` 的 `kernel-missions` 列），另比對各類別行數合計（`totals`）與每關計數表的雜湊（`table`）。
//!   取樣點同 C++ `loadMission` 回傳後（含 `setSurfaces` 對行人 z 的修正）。允許不同的項目列在 [`KNOWN_DIFFS`]。
//! - 地表（`surfaces_of_all_fifty_missions`）：`create_mission` 後再 `set_surfaces`，確認只有第 49 關 38 個行人的 z 改變、
//!   其餘欄位摘要不變（地表前的摘要仍等於第一段的基準），並以 `kernel-surfaces` 格式記下 `mtsurfaces`、`mdpoints` 的直方圖與雜湊。
//! - 地表對拍（`surfaces_match_cpp_oracle`）：`load_mission` 後的 `dump_surfaces` 與 `rust/oracle/expected/kernel-surfaces.json`
//!   逐項比對（每關 `mtsurfaces`、`mdpoints`，合計 `walkable`、`mtsurfaces_totals`、`mdpoints_totals`，100 行清單的 `listing`）。
//!
//! 除錯：設環境變數 `FSR_KERNEL_DUMP_DIR` 時，每關每個類別的摘要文字寫到該資料夾的 `missionNN.<類別>.txt`，
//! 與 C++ 端 `ORACLE_KERNEL_TEXT_DIR` 的輸出同名，可直接 `diff`。文字含任務資料，只寫到本機暫存資料夾，不可放進 repo。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use fs_engine::app_context::AppContext;
use fs_engine::gfx::animation_loader::{AnimationLoader, OriginalFilesAnimationLoader};
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::tile_manager::TileManager;
use fs_utils::common::read_le_uint16;
use fs_utils::misc::rng::GameRng;
use fs_utils::testdata::sha256::sha256_hex;

use crate::events::KernelEvent;
use crate::mgr::agent_manager::AgentManager;
use crate::mgr::mission_manager::{LoadEnv, MissionManager};
use crate::mgr::mod_manager::ModManager;
use crate::mgr::weapon_manager::WeaponManager;
use crate::model::id_counters::IdCounters;
use crate::model::ids::PedId;
use crate::model::level_data::{
    LevelDataAll, PEOPLE_LOC_ABOVE_WALK_SURF, PEOPLE_LOC_IN_VEHICLE, PEOPLE_LOC_NOT_VISIBLE,
};
use crate::model::mission::Mission;
use crate::model::mission_dump::CATEGORIES;
use crate::model::ped::{OG_DM_AGENT, PLAYER_GROUP_ID};
use crate::model::test_support::test_ctx_en;
use crate::model::vehicle::VehicleKind;
use crate::model::weapon::WeaponType;

pub(super) struct Data {
    pub(super) ctx: AppContext,
    pub(super) tiles: TileManager,
    pub(super) anim: AnimationManager,
}

pub(super) fn setup() -> Option<Data> {
    let dir = fs_utils::testdata::synd_data_dir()?;
    let mut ctx = test_ctx_en();
    ctx.paths.set_original_data_folder(&dir.display().to_string());
    let mut tiles = TileManager::new();
    tiles.load_tiles(&ctx.paths).expect("load_tiles");
    let mut anim = AnimationManager::new();
    OriginalFilesAnimationLoader.load_animations(&ctx.paths, &mut anim).expect("load_animations");
    Some(Data { ctx, tiles, anim })
}

struct Loaded {
    mission: Mission,
    level: LevelDataAll,
    wm: WeaponManager,
    counters: IdCounters,
}

/// 載入第 `n` 關。`with_surfaces` 為真時走 `load_mission`（含地表、調色盤 1），否則只 `create_mission`。
fn load(d: &mut Data, mm: &mut MissionManager, n: i32, with_surfaces: bool) -> Loaded {
    let mut counters = IdCounters::default();
    let mut wm = WeaponManager::new();
    wm.reset(&d.ctx);
    let mut modm = ModManager::new(&d.ctx);
    modm.reset();
    let mut am = AgentManager::new();
    am.reset(false, &wm, &mut counters);
    let level = MissionManager::load_level_data(n, &d.ctx).expect("load_level_data");
    let mission = {
        let mut env = LoadEnv {
            ctx: &d.ctx,
            anim_mgr: &d.anim,
            weapon_mgr: &wm,
            mod_mgr: &modm,
            agent_mgr: &mut am,
            counters: &mut counters,
        };
        let rng = GameRng::with_seed(n as u32);
        let m = if with_surfaces {
            mm.load_mission(n, 1, &mut d.tiles, rng, &mut env).map(|m| m.clone())
        } else {
            mm.create_mission(&level, &d.tiles, rng, &mut env)
        };
        m.unwrap_or_else(|| panic!("mission {n}"))
    };
    // 我方幹員的武器已移進任務
    for slot in 0..4 {
        assert_eq!(am.squad_member(slot).map(|a| a.weapons.num_weapons()), Some(0), "mission {n} slot {slot}");
    }
    Loaded { mission, level, wm, counters }
}

/// 依 `PedManager::loadInstance` 的條件，任務資料中會建立的行人數。
fn expected_peds(level: &LevelDataAll) -> usize {
    level
        .people
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            p.type_ != 0
                && p.location != PEOPLE_LOC_NOT_VISIBLE
                && p.location != PEOPLE_LOC_ABOVE_WALK_SURF
                && !(4..8).contains(i)
        })
        .count()
}

fn check_invariants(n: i32, l: &Loaded) {
    let m = &l.mission;
    let level = &l.level;
    assert_eq!(m.num_peds(), expected_peds(level), "mission {n} peds");
    assert_eq!(m.num_vehicles(), level.cars.iter().filter(|c| c.type_ != 0).count(), "mission {n} vehicles");
    assert!(m.num_statics() <= level.statics.iter().filter(|s| s.desc != 0).count(), "mission {n} statics");
    let known = |t: u8| matches!(t, 0x01..=0x0D | 0x11);
    let ground = level.weapons.iter().filter(|w| w.desc != 0 && w.desc != 5 && known(w.sub_type)).count();
    assert_eq!(m.num_weapons_on_ground(), ground, "mission {n} ground weapons");
    assert_eq!(m.num_sfx_objects(), 8, "mission {n} sfx");
    assert!(!m.objectives().is_empty(), "mission {n} objectives");
    assert!(m.events.is_empty() && m.sounds.is_empty());

    // 地圖
    let map_id = read_le_uint16(&level.mapinfos.map);
    assert_eq!(m.map_id(), map_id);
    let (x, y, z) = m.get_map().map_dimensions();
    assert_eq!((m.mmax_x, m.mmax_y, m.mmax_z), (x, y, z));
    assert!(x > 0 && y > 0 && z > 1, "mission {n} map dims");

    // 小隊：前 4 個行人是我方幹員，各帶一把手槍
    assert_eq!(m.get_squad().size(), 4, "mission {n} squad");
    for slot in 0..4 {
        let pid = m.get_squad().member(slot).expect("squad member");
        assert_eq!(pid, PedId(slot as u16));
        let p = m.ped(pid);
        assert!(p.is_our_agent());
        assert_eq!(p.obj_group_id(), PLAYER_GROUP_ID);
        assert_eq!(p.obj_group_def(), OG_DM_AGENT);
        assert_eq!(p.shootable.health(), 16);
        let ws: Vec<WeaponType> = p.weapons().iter().map(|w| m.weapon(*w).get_class().get_type()).collect();
        assert_eq!(ws, vec![WeaponType::Pistol]);
        assert_eq!(p.behaviour().components.len(), 3);
    }

    for (i, p) in m.peds().iter().enumerate() {
        let pid = PedId(i as u16);
        // 武器的持有者
        for w in p.weapons() {
            assert_eq!(m.weapon(*w).owner(), Some(pid), "mission {n} ped {i} weapon owner");
            assert!(!m.weapon(*w).base.is_drawable());
        }
        // 乘客
        match p.in_vehicle() {
            Some(v) => {
                assert!(m.vehicle(v).passengers().contains(&pid), "mission {n} ped {i} passenger");
                assert_eq!(level.people[p.id() as usize].location, PEOPLE_LOC_IN_VEHICLE);
            }
            None => assert_ne!(level.people[p.id() as usize].location, PEOPLE_LOC_IN_VEHICLE),
        }
        // 非我方行人的目前動作是預設鏈的開頭
        if !p.is_our_agent() {
            assert_eq!(p.current_action(), p.default_action(), "mission {n} ped {i} current action");
        }
    }
    for (i, v) in m.vehicles().iter().enumerate() {
        if let VehicleKind::GenericCar { driver: Some(d) } = v.kind() {
            assert!(v.passengers().contains(d), "mission {n} vehicle {i} driver");
        }
    }
    for w in m.weapons_on_ground() {
        let wi = m.weapon(*w);
        assert_eq!(wi.owner(), None);
        assert!(wi.base.is_drawable());
    }
}

#[test]
fn load_all_fifty_missions() {
    let Some(mut d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let dump_dir = std::env::var_os("FSR_KERNEL_DUMP_DIR").map(PathBuf::from);
    let mut mm = MissionManager::new();
    // Rust 端的對拍值，鍵與 `kernel-missions.json` 相同
    let mut actual: Vec<(String, String)> = Vec::new();
    // 350 行 `missionNN.<類別> <行數>:<SHA-256>`，給地表測試比對 `EXPECTED_LISTING_SHA256`
    let mut listing = String::new();
    let mut lines_per_category = [0usize; CATEGORIES.len()];
    let mut table = String::new();
    let mut totals = [0usize; 7];
    for n in 1..=50 {
        let mut l = load(&mut d, &mut mm, n, true);
        check_invariants(n, &l);
        let m = &l.mission;
        let in_vehicle = m.peds().iter().filter(|p| p.is_in_vehicle()).count();
        // `set_surfaces` 已把 z 超出地圖或已死的行人改到 `mmax_z - 1`（只有第 49 關有，38 人）
        let off_map = m.peds().iter().filter(|p| p.base.tile_z() >= m.mmax_z || p.base.tile_z() < 0).count();
        assert_eq!(off_map, 0, "mission {n} peds off map");
        assert_eq!(m.mtsurfaces.len(), (m.mmax_x * m.mmax_y * m.mmax_z) as usize);
        let carried = m.peds().iter().map(|p| p.num_weapons()).sum::<usize>();
        let counts = [
            m.num_peds(),
            m.num_vehicles(),
            m.num_statics(),
            m.num_weapons_on_ground(),
            carried,
            m.objectives().len(),
            in_vehicle,
        ];
        for (t, c) in totals.iter_mut().zip(counts) {
            *t += c;
        }
        let _ = writeln!(
            table,
            "{n:02} map={:02} {}x{}x{} peds={} veh={} sta={} gw={} cw={} obj={} inveh={}",
            m.map_id(),
            m.mmax_x,
            m.mmax_y,
            m.mmax_z,
            counts[0],
            counts[1],
            counts[2],
            counts[3],
            counts[4],
            counts[5],
            counts[6],
        );
        for (k, c) in CATEGORIES.iter().enumerate() {
            let dump = m.dump_category(c);
            let lines = dump.lines().count();
            lines_per_category[k] += lines;
            let v = format!("{lines}:{}", sha256_hex(dump.as_bytes()));
            let _ = writeln!(listing, "mission{n:02}.{c} {v}");
            actual.push((format!("mission{n:02}.{c}"), v));
            if let Some(dir) = &dump_dir {
                std::fs::write(dir.join(format!("mission{n:02}.{c}.txt")), &dump).expect("寫入 FSR_KERNEL_DUMP_DIR");
            }
        }

        // 簡報：英文 missNN.dat 與小地圖
        let mb = mm.load_briefing(n, &d.tiles, &d.ctx).unwrap_or_else(|| panic!("briefing {n}"));
        assert!(mb.nb_infos() > 0 && !mb.briefing(0).is_empty(), "briefing {n}");
        let mini = mb.minimap().expect("minimap");
        assert_eq!((mini.max_x(), mini.max_y()), (m.mmax_x, m.mmax_y));

        // start：沒有武器的敵方幹員拿到武器
        let mut started = l.mission.clone();
        started.start(&l.wm, &mut l.counters);
        for p in &started.peds()[4..] {
            if p.obj_group_def() == OG_DM_AGENT {
                assert!(p.num_weapons() > 0, "mission {n} enemy agent {} unarmed after start", p.id());
            }
        }
        assert!(started.events.iter().all(|e| !matches!(e, KernelEvent::MissionEnded { .. })));
    }
    eprintln!("{table}");
    eprintln!("totals peds/veh/sta/gw/cw/obj/inveh = {totals:?}; maps cached = {}", mm.map_manager().num_cached());
    let listing_hash = sha256_hex(listing.as_bytes());
    let table_hash = sha256_hex(table.as_bytes());
    eprintln!("lines per category {CATEGORIES:?} = {lines_per_category:?}");
    eprintln!("listing sha256={listing_hash}");
    eprintln!("table sha256={table_hash}");
    let totals_text = lines_per_category.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    actual.push(("totals".to_string(), totals_text));
    actual.push(("table".to_string(), table_hash));
    compare_with_oracle("kernel-missions.json", &actual, KNOWN_DIFFS);
    // 與 C++ 只差 KNOWN_DIFFS 時，350 行清單的雜湊就是這個值（地表測試以它確認 create_mission 加 set_surfaces 等於 load_mission）
    assert_eq!(listing_hash, EXPECTED_LISTING_SHA256, "欄位摘要清單與基準不符（KNOWN_DIFFS 有變時一併更新）");
}

/// 允許與 C++ 不同的項目與原因（鍵、原因）。新增項目前先以兩邊的摘要文字逐行比對，確認只差原因所述的欄位。
///
/// 第 32、34 關 AnimWindow 0x24 的消失動畫超出動畫表，由對拍補丁 `rust/oracle/cpp/patches/0002-oracle-animwindow-0x24.patch`
/// 讓 C++ 與 Rust 一樣不播放，不列為差異。
const KNOWN_DIFFS: &[(&str, &str)] = &[];

/// 350 行 `missionNN.<類別> <行數>:<SHA-256>`（關卡優先、類別依 `CATEGORIES`）串接後的雜湊。
/// [`KNOWN_DIFFS`] 為空時等於 `kernel-missions.json` 各值組成的清單雜湊。
const EXPECTED_LISTING_SHA256: &str = "a8c7ea808d3ed0f08964899c0d7522802242bc426d251044fe83c2e6de296c79";

/// 第一段（`create_mission`、不含地表）的 `EXPECTED_LISTING_SHA256`。地表前的欄位摘要應與它相同。
const EXPECTED_LISTING_SHA256_BEFORE_SURFACES: &str =
    "ea91b4da74909bbe481832ce26bd98df10eae10b4c31917fff95f79a6e170772";

#[test]
fn surfaces_of_all_fifty_missions() {
    let Some(mut d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let mut mm = MissionManager::new();
    // 地表前的欄位摘要（格式同 `kernel-missions`）
    let mut before_listing = String::new();
    let mut after_listing = String::new();
    // 對拍檔 `kernel-surfaces.json` 的內容，每行 `missionNN.mtsurfaces <直方圖>:<SHA-256>`、`missionNN.mdpoints <直方圖>:<SHA-256>`
    let mut listing = String::new();
    let mut table = String::new();
    let mut surface_counts = [0usize; 256];
    let mut node_counts = [0usize; 256];
    let mut walkable_total = 0usize;
    for n in 1..=50 {
        let mut l = load(&mut d, &mut mm, n, false);
        let m = &mut l.mission;
        let before: Vec<String> = CATEGORIES.iter().map(|c| m.dump_category(c)).collect();
        for (c, dump) in CATEGORIES.iter().zip(&before) {
            let _ =
                writeln!(before_listing, "mission{n:02}.{c} {}:{}", dump.lines().count(), sha256_hex(dump.as_bytes()));
        }
        // 行人起點都在地圖的 x、y 範圍內
        for p in m.peds() {
            let (x, y) = (p.base.tile_x(), p.base.tile_y());
            assert!(
                (0..m.mmax_x).contains(&x) && (0..m.mmax_y).contains(&y),
                "mission {n} ped {} at ({x}, {y})",
                p.id()
            );
        }
        let tz_before: Vec<i32> = m.peds().iter().map(|p| p.base.tile_z()).collect();

        assert!(m.set_surfaces());

        // 只有 z 超出地圖的行人被改到最上層
        let mut moved = 0;
        for (p, z) in m.peds().iter().zip(&tz_before) {
            if p.base.tile_z() != *z {
                moved += 1;
                assert!(*z >= m.mmax_z || *z < 0);
                assert_eq!(p.base.tile_z(), m.mmax_z - 1);
            }
        }
        assert_eq!(moved, if n == 49 { 38 } else { 0 }, "mission {n} peds moved");
        for (c, dump) in CATEGORIES.iter().zip(&before) {
            let after = m.dump_category(c);
            let _ =
                writeln!(after_listing, "mission{n:02}.{c} {}:{}", after.lines().count(), sha256_hex(after.as_bytes()));
            if n == 49 && *c == "peds" {
                assert_ne!(after, *dump);
                assert_eq!(after.lines().count(), dump.lines().count());
            } else {
                assert_eq!(after, *dump, "mission {n} {c} changed by set_surfaces");
            }
        }

        let total = (m.mmax_x * m.mmax_y * m.mmax_z) as usize;
        assert_eq!((m.mtsurfaces.len(), m.mdpoints.len(), m.mdpoints_cp.len()), (total, total, total));
        // 每個沒被移動的行人所在的點都已定義（第一次遇到時當作起點）
        for (p, z) in m.peds().iter().zip(&tz_before) {
            if p.base.tile_z() == *z {
                let i = p.base.tile_x() + p.base.tile_y() * m.mmax_x + z * m.mmax_m_xy;
                assert_ne!(m.mdpoints[i as usize].bf_node_desc, 0, "mission {n} ped {} start undefined", p.id());
            }
        }
        let s = m.dump_surfaces();
        walkable_total += s.walkable;
        for &v in &m.mtsurfaces {
            surface_counts[v as usize] += 1;
        }
        for p in &m.mdpoints {
            node_counts[p.bf_node_desc as usize] += 1;
        }
        let _ = writeln!(listing, "mission{n:02}.mtsurfaces {}:{}", s.surface_hist, sha256_hex(&m.mtsurfaces));
        let _ = writeln!(listing, "mission{n:02}.mdpoints {}:{}", s.node_hist, sha256_hex(&s.node_bytes));
        let _ = writeln!(
            table,
            "{n:02} {}x{}x{} walkable={} nodes={}",
            m.mmax_x, m.mmax_y, m.mmax_z, s.walkable, s.node_hist
        );
    }
    let hist = |c: &[usize; 256]| -> String {
        c.iter().enumerate().filter(|(_, n)| **n > 0).map(|(v, n)| format!("{v:02x}={n}")).collect::<Vec<_>>().join(",")
    };
    let surface_totals = hist(&surface_counts);
    let node_totals = hist(&node_counts);
    let listing_hash = sha256_hex(listing.as_bytes());
    eprintln!("{table}");
    eprintln!("walkable total = {walkable_total}");
    eprintln!("mtsurfaces totals = {surface_totals}");
    eprintln!("mdpoints totals = {node_totals}");
    eprintln!("surfaces listing sha256={listing_hash}");
    if listing_hash != EXPECTED_SURFACES_LISTING_SHA256 {
        eprintln!("{listing}");
    }
    assert_eq!(
        sha256_hex(before_listing.as_bytes()),
        EXPECTED_LISTING_SHA256_BEFORE_SURFACES,
        "地表前的欄位摘要與第一段基準不符"
    );
    // create_mission 加 set_surfaces 的結果與 load_mission 相同
    assert_eq!(
        sha256_hex(after_listing.as_bytes()),
        EXPECTED_LISTING_SHA256,
        "地表後的欄位摘要與 load_mission 的基準不符"
    );
    assert_eq!(walkable_total, EXPECTED_WALKABLE_TOTAL, "可走點數合計與基準不符");
    assert_eq!(surface_totals, EXPECTED_SURFACE_TOTALS, "walkdata 值的合計與基準不符");
    assert_eq!(node_totals, EXPECTED_NODE_TOTALS, "bfNodeDesc 值的合計與基準不符");
    assert_eq!(listing_hash, EXPECTED_SURFACES_LISTING_SHA256, "地表摘要與基準不符");
}

/// 地表的 Rust 基準值，與 C++ 的 `oracle/expected/kernel-surfaces.json` 相同（`walkable`、`mtsurfaces_totals`、
/// `mdpoints_totals`、`listing`）；逐項比對在 [`surfaces_match_cpp_oracle`]。
///
/// - `EXPECTED_WALKABLE_TOTAL`：50 關 `bf_node_desc & m_fdWalkable` 的點數合計。
/// - `EXPECTED_SURFACE_TOTALS`、`EXPECTED_NODE_TOTALS`：50 關 `mtsurfaces`、`bf_node_desc` 各值的個數合計（`<值>=<個數>`）。
/// - `EXPECTED_SURFACES_LISTING_SHA256`：100 行 `missionNN.mtsurfaces …`、`missionNN.mdpoints …`（關卡優先）串接後的雜湊。
const EXPECTED_WALKABLE_TOTAL: usize = 415707;
const EXPECTED_SURFACE_TOTALS: &str = "00=6603012,01=10095,02=8539,03=8639,04=11956,05=786356,06=18165,07=17021,08=28474,09=16609,0a=146413,0b=9156,0c=51310,0d=240570,0e=5207,0f=25421,10=128,11=113,12=16";
const EXPECTED_NODE_TOTALS: &str = "00=7561209,08=49655,20=10110,40=174,48=366052";
const EXPECTED_SURFACES_LISTING_SHA256: &str = "37597e47d29d8ec0590b3e2a2fb9da5a67d36a164060c46803db45be880b7729";

#[test]
fn surfaces_match_cpp_oracle() {
    let Some(mut d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let mut mm = MissionManager::new();
    // Rust 端的對拍值，鍵與 `kernel-surfaces.json` 相同
    let mut actual: Vec<(String, String)> = Vec::new();
    let mut listing = String::new();
    let mut surface_counts = [0usize; 256];
    let mut node_counts = [0usize; 256];
    let mut walkable_total = 0usize;
    for n in 1..=50 {
        let l = load(&mut d, &mut mm, n, true);
        let m = &l.mission;
        let s = m.dump_surfaces();
        walkable_total += s.walkable;
        for &v in &m.mtsurfaces {
            surface_counts[v as usize] += 1;
        }
        for p in &m.mdpoints {
            node_counts[p.bf_node_desc as usize] += 1;
        }
        for (item, v) in [
            ("mtsurfaces", format!("{}:{}", s.surface_hist, sha256_hex(&m.mtsurfaces))),
            ("mdpoints", format!("{}:{}", s.node_hist, sha256_hex(&s.node_bytes))),
        ] {
            let _ = writeln!(listing, "mission{n:02}.{item} {v}");
            actual.push((format!("mission{n:02}.{item}"), v));
        }
    }
    let hist = |c: &[usize; 256]| -> String {
        c.iter().enumerate().filter(|(_, n)| **n > 0).map(|(v, n)| format!("{v:02x}={n}")).collect::<Vec<_>>().join(",")
    };
    actual.push(("walkable".to_string(), walkable_total.to_string()));
    actual.push(("mtsurfaces_totals".to_string(), hist(&surface_counts)));
    actual.push(("mdpoints_totals".to_string(), hist(&node_counts)));
    actual.push(("listing".to_string(), sha256_hex(listing.as_bytes())));
    compare_with_oracle("kernel-surfaces.json", &actual, &[]);
}

/// 日文與簡體中文的簡報：`lang/japanese/missNN.txt`、`lang/chinese-cn/missNN.txt` 存在時讀它（UTF-8，格式同繁中），
/// 沒有時顯示原版英文簡報。
#[test]
fn japanese_and_simplified_briefings() {
    use fs_engine::common::Lang;
    let Some(d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let mut mm = MissionManager::new();
    let en = mm.load_briefing(1, &d.tiles, &d.ctx).expect("英文簡報");
    let synd = fs_utils::testdata::synd_data_dir().expect("原版資料");
    for (lang, dir, text) in
        [(Lang::Japanese, "japanese", "日本語の任務説明"), (Lang::ChineseSc, "chinese-cn", "简体任务说明")]
    {
        let mut ctx = crate::model::test_support::test_ctx(lang);
        ctx.paths.set_original_data_folder(&synd.display().to_string());
        // 本機的 rust/assets 可能放了譯文（不入庫），用空的資料夾測沒有譯文的情形
        let root = std::env::temp_dir().join(format!("fsr-brief-{dir}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("lang").join(dir)).unwrap();
        ctx.paths.set_freesynd_data_folder(&root.display().to_string());
        let mb = mm.load_briefing(1, &d.tiles, &ctx).expect("沒有譯文時的簡報");
        assert_eq!(mb.nb_infos(), en.nb_infos(), "{lang:?}");
        for lvl in 0..=en.nb_infos() as u8 {
            assert_eq!(mb.briefing(lvl), en.briefing(lvl), "{lang:?} 第 {lvl} 段應為英文");
        }

        // 譯者放進的檔案：價格行、`|`、強化價格行、`|`、各段以 `|` 分隔
        std::fs::write(
            root.join("lang").join(dir).join("miss01.txt"),
            format!("# 測試\n\n100\n|\n200\n|\n{text}\n|\n二段目\n"),
        )
        .unwrap();
        let mb = mm.load_briefing(1, &d.tiles, &ctx).expect("譯文簡報");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(mb.nb_infos(), 1, "{lang:?}");
        assert_eq!(mb.briefing(0).trim(), text, "{lang:?}");
        assert!(mb.briefing(1).ends_with("二段目"), "{lang:?}：{:?}", mb.briefing(1));
    }
}

/// 本機放了日文或簡中譯文時（`rust/assets/lang/japanese`、`chinese-cn`，不入庫），50 關的情報數、情報與強化價格
/// 都與原版英文簡報相同，每一段都有內容。沒有譯文的語言略過。
#[test]
fn local_briefing_translations_match_the_original_structure() {
    use fs_engine::common::Lang;
    let Some(d) = setup() else { return };
    let synd = fs_utils::testdata::synd_data_dir().expect("原版資料");
    let mut mm = MissionManager::new();
    for lang in [Lang::Japanese, Lang::ChineseSc] {
        let dir = fs_utils::testdata::freesynd_data_dir().join(lang.briefing_dir().unwrap());
        if !dir.is_dir() {
            eprintln!("略過：{lang:?} 沒有譯文");
            continue;
        }
        let mut ctx = crate::model::test_support::test_ctx(lang);
        ctx.paths.set_original_data_folder(&synd.display().to_string());
        for n in 1..=50 {
            assert!(dir.join(format!("miss{n:02}.txt")).is_file(), "{lang:?} 缺第 {n} 關");
            let en = mm.load_briefing(n, &d.tiles, &d.ctx).expect("英文簡報");
            let mb = mm.load_briefing(n, &d.tiles, &ctx).expect("譯文簡報");
            assert_eq!((mb.nb_infos(), mb.nb_enhts()), (en.nb_infos(), en.nb_enhts()), "{lang:?} 第 {n} 關");
            for l in 0..en.nb_infos() {
                assert_eq!(mb.info_cost(l), en.info_cost(l), "{lang:?} 第 {n} 關情報 {l} 價格");
            }
            for l in 0..en.nb_enhts() {
                assert_eq!(mb.enhance_cost(l), en.enhance_cost(l), "{lang:?} 第 {n} 關強化 {l} 價格");
            }
            for l in 0..=en.nb_infos() as u8 {
                assert_eq!(
                    mb.briefing(l).trim().is_empty(),
                    en.briefing(l).trim().is_empty(),
                    "{lang:?} 第 {n} 關段 {l}"
                );
            }
        }
    }
}

/// 把 Rust 端的對拍值 `actual`（鍵、值）與對拍檔 `name` 逐項比對。`known` 列出允許不同的鍵與原因。
///
/// 兩邊的鍵要相同。已知差異若已一致，印出提示（可從清單移除）但不失敗。
fn compare_with_oracle(name: &str, actual: &[(String, String)], known: &[(&str, &str)]) {
    let expected = oracle_json(name)
        .unwrap_or_else(|| panic!("找不到 rust/oracle/expected/{name}（由 rust/oracle/run-dump.sh 產生）"));
    let mut mismatches = Vec::new();
    let mut known_hits = Vec::new();
    let mut matched = 0usize;
    for (key, value) in actual {
        let why = known.iter().find(|(k, _)| k == key).map(|(_, w)| *w);
        match (expected.get(key), why) {
            (None, _) => mismatches.push(format!("{key}：C++ 對拍檔沒有這個鍵")),
            (Some(exp), Some(why)) if exp == value => {
                matched += 1;
                eprintln!("已知差異 {key} 已與 C++ 一致，可從清單移除（原因：{why}）");
            }
            (Some(exp), _) if exp == value => matched += 1,
            (Some(exp), Some(why)) => known_hits.push(format!("{key}：Rust {value}，C++ {exp}（{why}）")),
            (Some(exp), None) => mismatches.push(format!("{key}：Rust {value}，C++ {exp}")),
        }
    }
    for key in expected.keys() {
        if !actual.iter().any(|(k, _)| k == key) {
            mismatches.push(format!("{key}：只在 C++ 對拍檔"));
        }
    }
    for k in &known_hits {
        eprintln!("已知差異：{k}");
    }
    eprintln!(
        "{name} 對拍：{} 項，一致 {matched}，已知差異 {}，不一致 {}",
        actual.len(),
        known_hits.len(),
        mismatches.len()
    );
    assert!(mismatches.is_empty(), "{name} 與 C++ 對拍不一致：\n{}", mismatches.join("\n"));
}

/// 讀對拍檔 `rust/oracle/expected/<name>`（環境變數 `FSR_ORACLE_EXPECTED` 可另指資料夾，優先使用）。
///
/// 檔案由 C++ 端 `oracle_dump` 的 `JsonObject` 寫出：一個鍵一行，值為字串或整數。只解析這種平坦格式，
/// 不另加 JSON 相依。
pub(super) fn oracle_json(name: &str) -> Option<BTreeMap<String, String>> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("FSR_ORACLE_EXPECTED") {
        dirs.push(PathBuf::from(d));
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle/expected"));
    for d in dirs {
        let Ok(text) = std::fs::read_to_string(d.join(name)) else { continue };
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim().trim_end_matches(',');
            if line == "{" || line == "}" || line.is_empty() {
                continue;
            }
            let (k, v) = line
                .strip_prefix('"')
                .and_then(|rest| rest.split_once("\": "))
                .unwrap_or_else(|| panic!("{name} 的行格式不符：{line}"));
            let v = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v);
            assert!(map.insert(k.to_string(), v.to_string()).is_none(), "{name} 的鍵重複：{k}");
        }
        return Some(map);
    }
    None
}
