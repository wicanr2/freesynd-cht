// SPDX-License-Identifier: GPL-3.0-or-later
//! 以原版資料載入全部 50 關（`create_mission`，不含地表）。沒有原版資料（`FSR_SYND_DATA`）時略過。
//!
//! 每關的設定照「新遊戲後直接進任務」：`IdCounters` 從預設值開始，依序 `WeaponManager::reset`、`ModManager::reset`、
//! `AgentManager::reset(false)`，任務亂數 `GameRng::with_seed(關卡編號)`，語言英文、聰明 AI 照預設設定檔。
//!
//! 檢查項目：
//!
//! - 物件數與任務資料一致（行人依 `loadInstance` 的過濾條件、車輛、地上武器、sfx 8 個）。
//! - 交叉參照一致：乘客與車輛、武器與持有者、小隊與我方幹員、非我方行人的目前動作是預設動作鏈的開頭。
//! - 地圖尺寸與地圖檔標頭一致。
//! - 每關每個類別的欄位摘要（`mission_dump`）的行數與 SHA-256，即 `rust/oracle/README.md` 的 `kernel-missions` 格式。
//!   目前比對的是 Rust 版自己的基準，C++ 參考值要由主線的對拍工具產生。
//!
//! 對拍格式的取樣點是 C++ `loadMission` 回傳後，含 `setSurfaces`。地表在 kernel-sim 第二段才移植，本測試目前在
//! `create_mission` 之後取樣，與 C++ 的差別只有第 49 關 38 個行人的 z（`setSurfaces` 會改成 `mmax_z - 1`）。
//! 第二段完成後改走 `MissionManager::load_mission`，基準值中只有 `mission49.peds` 會變。

use std::fmt::Write as _;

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
use crate::model::level_data::{LevelDataAll, PEOPLE_LOC_ABOVE_WALK_SURF, PEOPLE_LOC_IN_VEHICLE, PEOPLE_LOC_NOT_VISIBLE};
use crate::model::mission::Mission;
use crate::model::mission_dump::CATEGORIES;
use crate::model::ped::{OG_DM_AGENT, PLAYER_GROUP_ID};
use crate::model::test_support::test_ctx_en;
use crate::model::vehicle::VehicleKind;
use crate::model::weapon::WeaponType;

struct Data {
    ctx: AppContext,
    tiles: TileManager,
    anim: AnimationManager,
}

fn setup() -> Option<Data> {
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

fn load(d: &Data, mm: &mut MissionManager, n: i32) -> Loaded {
    let mut counters = IdCounters::default();
    let mut wm = WeaponManager::new();
    wm.reset(&d.ctx);
    let mut modm = ModManager::new(&d.ctx);
    modm.reset();
    let mut am = AgentManager::new();
    am.reset(false, &wm, &mut counters);
    let level = MissionManager::load_level_data(n, &d.ctx).expect("load_level_data");
    let mission = {
        let mut env = LoadEnv { ctx: &d.ctx, anim_mgr: &d.anim, weapon_mgr: &wm, mod_mgr: &modm, agent_mgr: &mut am, counters: &mut counters };
        mm.create_mission(&level, &d.tiles, GameRng::with_seed(n as u32), &mut env).unwrap_or_else(|| panic!("mission {n}"))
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
        .filter(|(i, p)| p.type_ != 0 && p.location != PEOPLE_LOC_NOT_VISIBLE && p.location != PEOPLE_LOC_ABOVE_WALK_SURF && !(4..8).contains(i))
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
    let Some(d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let mut mm = MissionManager::new();
    // 對拍檔 `kernel-missions.json` 的內容，每行 `missionNN.<類別> <行數>:<SHA-256>`
    let mut listing = String::new();
    let mut lines_per_category = [0usize; CATEGORIES.len()];
    let mut table = String::new();
    let mut totals = [0usize; 7];
    for n in 1..=50 {
        let mut l = load(&d, &mut mm, n);
        check_invariants(n, &l);
        let m = &l.mission;
        let in_vehicle = m.peds().iter().filter(|p| p.is_in_vehicle()).count();
        // C++ `setSurfaces` 把 z 超出地圖或已死的行人改到 `mmax_z - 1`。Rust 的取樣點在 `set_surfaces` 之前，
        // 只有第 49 關有這種行人（38 人，tz 13 到 31，全部活著）。
        let off_map = m.peds().iter().filter(|p| p.base.tile_z() >= m.mmax_z || p.base.tile_z() < 0 || p.shootable.is_dead()).count();
        assert_eq!(off_map, if n == 49 { 38 } else { 0 }, "mission {n} peds off map");
        let carried = m.peds().iter().map(|p| p.num_weapons()).sum::<usize>();
        let counts = [m.num_peds(), m.num_vehicles(), m.num_statics(), m.num_weapons_on_ground(), carried, m.objectives().len(), in_vehicle];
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
            let _ = writeln!(listing, "mission{n:02}.{c} {lines}:{}", sha256_hex(dump.as_bytes()));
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
    if listing_hash != EXPECTED_LISTING_SHA256 {
        eprintln!("{listing}");
    }
    assert_eq!(lines_per_category, EXPECTED_LINES, "各類別的物件行數與基準不符");
    assert_eq!(table_hash, EXPECTED_TABLE_SHA256, "每關計數表與基準不符");
    assert_eq!(listing_hash, EXPECTED_LISTING_SHA256, "欄位摘要與基準不符");
}

/// Rust 版的基準值，C++ 參考值產生後改為與 `oracle/expected/kernel-missions.json` 逐項比對。
///
/// - `EXPECTED_LINES`：50 關合計的行數，依 `CATEGORIES` 的順序。
/// - `EXPECTED_LISTING_SHA256`：350 行 `missionNN.<類別> <行數>:<SHA-256>`（關卡優先、類別依 `CATEGORIES`）串接後的雜湊。
/// - `EXPECTED_TABLE_SHA256`：每關計數表（測試以 `eprintln!` 輸出的 50 行）的雜湊。
const EXPECTED_LINES: [usize; CATEGORIES.len()] = [50, 6725, 194, 5242, 2076, 400, 100];
const EXPECTED_LISTING_SHA256: &str = "e2a3d93b87a07327695b1db6de93fca1bd6ece8927155b08ab5de24964991e31";
const EXPECTED_TABLE_SHA256: &str = "e0a4b135e7e47918950763c46aa69be67127cd0880131a3da69db8ee9ae4c299";
