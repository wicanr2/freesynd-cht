// SPDX-License-Identifier: GPL-3.0-or-later
//! kernel 模擬的逐 tick 對拍。沒有原版資料（`FSR_SYND_DATA`）時略過。
//!
//! C++ 參考版的軌跡在 `rust/oracle/expected/`（格式見 `rust/oracle/README.md` 的 `kernel-ticks`）：
//!
//! | 對拍檔 | 測試 | 內容 |
//! |---|---|---|
//! | `kernel-ticks-missionNN.json` | [`kernel_ticks_match_cpp_oracle`] | 第 1、2、10 關，不給指令，每 10 tick 取樣六類 |
//! | `kernel-ticks-all.json` | [`kernel_ticks_all_missions_match_cpp_oracle`] | 50 關，不給指令，每個取樣點六類合成一個值 |
//! | `kernel-scenario-<名稱>.json` | [`kernel_scenarios_match_cpp_oracle`] | `rust/oracle/kernel-scenarios.txt` 的情境，對我方幹員下指令 |
//!
//! 每條軌跡與 C++ `dump_kernel.cpp` 的 `runTrace` 逐步相同：
//!
//! 1. 新遊戲狀態（`IdCounters::default()`，依序 `WeaponManager::reset`、`ModManager::reset`、`AgentManager::reset(false)`）。
//! 2. `GameRng::with_seeds(seed_rand, seed_mt)`，`load_mission(n, 1)`（含 `set_surfaces`），`start`，再照遊戲
//!    `GameplayMenu::handleBeforeShow` 做 `updateMarkersPosition`。C++ 端此時另登記遊戲 `GameplayMenu` 改 kernel 狀態的兩個
//!    事件處理；Rust 把這兩段放在 kernel 內（見 README「遊戲層的事件處理」），不必另做。
//! 3. 第 t 個 tick（從 0 起）：t > 0 時照遊戲 `GameplayMenu::handleTick` 跑一個 tick（[`gameplay_tick`]：任務進行中時
//!    `incr_mission_duration` 與 `check_objectives`，`handle_tick(elapsed, diff)`，`update_markers_position`，小隊活著的成員
//!    `update_all_ipa`）；執行排在 t 的情境指令；t 是取樣間隔的倍數時取樣。
//!
//! fs-kernel 不能相依 fs-game，所以 [`gameplay_tick`] 與 [`update_markers_position`] 照抄 fs-game
//! `menus/gameplay_menu.rs` 的 `handle_tick`、`update_markers_position`（C++ 的 dump 工具照抄 C++ 遊戲層，兩邊各自對到自己的遊戲）。
//!
//! 取樣值是 `mission_dump` 的 `peds`、`vehicles`、`statics`、`weapons`、`objectives`、`mission` 六類摘要的 `"<行數>:<SHA-256>"`；
//! `kernel-ticks-all` 每個取樣點寫成 `"<六類行數以逗號連接>:<六類文字串接後的 SHA-256>"`。軌跡結束時另比對
//! `summary`（死亡、受傷、被說服的行人數，減少的彈藥合計，新建的 sfx 數，我方射擊與命中數，任務狀態、目前目標、各目標狀態、
//! 任務耗時）。不一致時印出每個類別第一個不一致的 tick。
//!
//! 除錯：
//!
//! - `FSR_KERNEL_DUMP_DIR`：每個取樣的摘要文字寫到 `<字首>.tickTTT.<類別>.txt`，字首與 C++ 端 `ORACLE_KERNEL_TEXT_DIR`
//!   相同（`missionNN`、`all-missionNN`、`scenario-<名稱>`），可直接 `diff`。文字含任務資料，只寫到本機暫存資料夾。
//! - `FSR_ORACLE_EXPECTED`：改讀這個資料夾的對拍檔（`rust/oracle/run-kernel-text.sh` 的輸出，可帶較密的取樣間隔）。
//! - `FSR_KERNEL_TICK_MISSIONS`（以逗號分隔的關卡編號）、`FSR_KERNEL_SCENARIO_ONLY`（情境名稱）只跑指定的軌跡。
//! - `FSR_KERNEL_SCENARIOS`：改讀這個情境檔（與 C++ 端 `ORACLE_KERNEL_SCENARIOS` 搭配試新情境）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fs_utils::misc::rng::GameRng;
use fs_utils::testdata::sha256::sha256_hex;

use super::mission_tests::{Data, oracle_json, setup};
use crate::events::MissionStatus;
use crate::mgr::agent_manager::AgentManager;
use crate::mgr::mission_manager::{LoadEnv, MissionManager};
use crate::mgr::mod_manager::ModManager;
use crate::mgr::weapon_manager::WeaponManager;
use crate::model::id_counters::IdCounters;
use crate::model::ids::{PedId, VehicleId, WeaponId};
use crate::model::ipa_stim::IPAType;
use crate::model::map_object::MapObjectBase;
use crate::model::mission::{Mission, SimEnv};
use crate::model::position::{TilePoint, WorldPoint};
use crate::model::squad::Squad;
use crate::model::vehicle::VEHICLE_TYPE_TRAIN_BODY;
use crate::model::weapon::{WeaponInstance, WeaponType};
use crate::model::weapon_holder::MAX_HELD_WEAPONS;

/// 逐 tick 取樣的類別，順序同 C++ `kTickCategories`。`objectives` 與 kernel-missions 同格式，`mission` 只在軌跡取樣。
const TICK_CATEGORIES: [&str; 6] = ["peds", "vehicles", "statics", "weapons", "objectives", "mission"];

/// 情境指令（`kernel-scenarios.txt` 的一行 `<tick> <欄位|all> <動詞> [<參數>]`）。
#[derive(Debug, Clone)]
struct ScenarioCmd {
    tick: u32,
    /// `None` 表示小隊 4 欄依序。
    slot: Option<usize>,
    verb: String,
    arg: i32,
    /// 第二個參數（`ipa` 的百分比）。
    arg2: i32,
}

#[derive(Debug, Clone)]
struct Scenario {
    name: String,
    mission: i32,
    ticks: u32,
    interval: u32,
    cmds: Vec<ScenarioCmd>,
    /// 本段原文（去掉行首尾空白與註解行，每行接 `\n`），與 C++ 的 `scenario_sha256` 對象相同。
    text: String,
}

/// C++ `strtol(s, nullptr, 0)` 對本檔會出現的寫法（十進位、`0x` 十六進位）。
fn parse_int(s: &str) -> i32 {
    match s.strip_prefix("0x") {
        Some(h) => i32::from_str_radix(h, 16).expect("十六進位"),
        None => s.parse().expect("整數"),
    }
}

/// 情境檔可用的動詞，同 C++ `parseScenarios` 的 `kVerbs`。
const VERBS: [&str; 15] = [
    "give",
    "select",
    "putdown",
    "stop",
    "shoot",
    "walk",
    "follow",
    "pickup",
    "entercar",
    "drive",
    "shootcar",
    "bring",
    "shootfeet",
    "entertrain",
    "ipa",
];

/// 讀 `rust/oracle/kernel-scenarios.txt`，規則同 C++ `parseScenarios`：tick 欄可寫 `A-B/S`（A、A+S、…、不超過 B），
/// 展開後依 tick 穩定排序，同一 tick 的指令照檔案順序執行。
fn parse_scenarios(text: &str) -> Vec<Scenario> {
    let mut out: Vec<Scenario> = Vec::new();
    let mut open = false;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim_matches([' ', '\t', '\r']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let at = n + 1;
        match f[0] {
            "scenario" => {
                assert!(!open, "情境檔第 {at} 行：上一段沒有 end");
                assert_eq!(f.len(), 5, "情境檔第 {at} 行：scenario 行格式");
                out.push(Scenario {
                    name: f[1].to_string(),
                    mission: f[2].parse().expect("關卡"),
                    ticks: f[3].parse().expect("tick 數"),
                    interval: f[4].parse().expect("取樣間隔"),
                    cmds: Vec::new(),
                    text: String::new(),
                });
                open = true;
            }
            "end" => {
                assert!(open, "情境檔第 {at} 行：end 前沒有 scenario");
                out.last_mut().unwrap().cmds.sort_by_key(|c| c.tick);
            }
            _ => {
                assert!(open, "情境檔第 {at} 行：指令不在 scenario 段內");
                assert!(f.len() >= 3, "情境檔第 {at} 行：指令行格式");
                let verb = f[2].to_string();
                assert!(VERBS.contains(&verb.as_str()), "情境檔第 {at} 行：未知的動詞 {verb}");
                let slot = if f[1] == "all" { None } else { Some(f[1].parse().expect("欄位")) };
                let arg = f.get(3).map_or(0, |a| parse_int(a));
                let arg2 = f.get(4).map_or(0, |a| parse_int(a));
                let (from, to, step) = match f[0].split_once('-') {
                    Some((a, rest)) => {
                        let (b, s) = rest.split_once('/').expect("tick 範圍格式");
                        let r: (u32, u32, u32) =
                            (a.parse().expect("tick"), b.parse().expect("tick"), s.parse().expect("間隔"));
                        assert!(r.2 > 0 && r.1 >= r.0, "情境檔第 {at} 行：tick 範圍格式");
                        r
                    }
                    None => {
                        let t = f[0].parse().expect("tick");
                        (t, t, 1)
                    }
                };
                let cmds = &mut out.last_mut().unwrap().cmds;
                for tick in (from..=to).step_by(step as usize) {
                    cmds.push(ScenarioCmd { tick, slot, verb: verb.clone(), arg, arg2 });
                }
            }
        }
        let cur = out.last_mut().expect("scenario");
        cur.text.push_str(line);
        cur.text.push('\n');
        if f[0] == "end" {
            open = false;
        }
    }
    assert!(!open, "情境檔最後一段沒有 end");
    out
}

/// 世界座標差的平方和（`i64`），同 C++ `dist2`。
fn dist2(a: &WorldPoint, w: &WorldPoint) -> i64 {
    let (dx, dy, dz) = (i64::from(w.x - a.x), i64::from(w.y - a.y), i64::from(w.z - a.z));
    dx * dx + dy * dy + dz * dz
}

/// 在 `items` 中取 `dist2` 最小者，相同時取較前者。
fn nearest<T: Copy>(items: impl Iterator<Item = (T, WorldPoint)>, from: &WorldPoint) -> Option<T> {
    let mut best: Option<(T, i64)> = None;
    for (id, w) in items {
        let d = dist2(from, &w);
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((id, d));
        }
    }
    best.map(|(id, _)| id)
}

fn agent_point(m: &Mission, agent: PedId) -> WorldPoint {
    WorldPoint::from_tile_point(m.ped(agent).base.position())
}

/// 對應 C++ `nearestPed`：離 `agent` 最近、類型落在 `type_mask` 內的行人（不是我方幹員、活著、不在車上、沒被說服）。
fn nearest_ped(m: &Mission, agent: PedId, type_mask: i32) -> Option<PedId> {
    let peds = m.peds().iter().enumerate().filter_map(|(i, p)| {
        let pid = PedId(i as u16);
        let skip = pid == agent
            || p.is_our_agent()
            || p.shootable.is_dead()
            || p.in_vehicle().is_some()
            || p.is_persuaded()
            || (p.ped_type() as i32 & type_mask) == 0;
        (!skip).then(|| (pid, WorldPoint::from_tile_point(p.base.position())))
    });
    nearest(peds, &agent_point(m, agent))
}

/// 對應 C++ `nearestVehicle`：離 `agent` 最近、還沒毀壞的車輛（`only_cars` 時不含火車）。
fn nearest_vehicle(m: &Mission, agent: PedId, only_cars: bool) -> Option<VehicleId> {
    let vehicles = m.vehicles().iter().enumerate().filter_map(|(i, v)| {
        let skip = v.shootable.is_dead() || (only_cars && !v.is_car());
        (!skip).then(|| (VehicleId(i as u16), WorldPoint::from_tile_point(v.base.position())))
    });
    nearest(vehicles, &agent_point(m, agent))
}

/// 對應 C++ `nearestTrainBody`：離 `agent` 最近、還沒毀壞的火車車廂（類型 `VEHICLE_TYPE_TRAIN_BODY`，不含車頭）。
/// `DriveTrainAction::dropAgents` 只讓車廂的乘客下車，所以情境以車廂為對象。
fn nearest_train_body(m: &Mission, agent: PedId) -> Option<VehicleId> {
    let vehicles = m.vehicles().iter().enumerate().filter_map(|(i, v)| {
        let skip = v.shootable.is_dead() || v.get_type() != VEHICLE_TYPE_TRAIN_BODY;
        (!skip).then(|| (VehicleId(i as u16), WorldPoint::from_tile_point(v.base.position())))
    });
    nearest(vehicles, &agent_point(m, agent))
}

/// 對應 C++ `nearestGroundWeapon`：離 `agent` 最近的地上武器（沒有持有者、沒毀壞），相同時取清單中較前者。
fn nearest_ground_weapon(m: &Mission, agent: PedId) -> Option<WeaponId> {
    let weapons = m.weapons_on_ground().iter().filter_map(|&w| {
        let wi = m.weapon(w);
        let skip = wi.has_owner() || wi.shootable.is_dead();
        (!skip).then(|| (w, WorldPoint::from_tile_point(wi.base.position())))
    });
    nearest(weapons, &agent_point(m, agent))
}

/// 瞄準點：物件位置再加半個高度，同 C++ `GameplayMenu::getAimedAt` 對準物件時的算法（`aimAt`）。
fn aim_at(base: &MapObjectBase) -> WorldPoint {
    let mut w = WorldPoint::from_tile_point(base.position());
    w.z += base.size_z() >> 1;
    w
}

/// 第一把類型為 `wt` 的武器在 `weapons()` 中的索引。
fn weapon_index_of_type(m: &Mission, pid: PedId, wt: i32) -> Option<usize> {
    m.ped(pid).weapons().iter().position(|w| m.weapon(*w).get_class().get_type() as i32 == wt)
}

/// 對應 C++ `execCmd`。幹員已死、找不到對象時略過。
fn exec_cmd(wm: &WeaponManager, m: &mut Mission, c: &ScenarioCmd, env: &mut SimEnv<'_>) {
    let slots: Vec<usize> = match c.slot {
        Some(s) => vec![s],
        None => vec![0, 1, 2, 3],
    };
    for slot in slots {
        let Some(a) = m.get_squad().member(slot) else { continue };
        if m.ped(a).shootable.is_dead() {
            continue;
        }
        match c.verb.as_str() {
            "give" => {
                let Some(class) = wm.get_weapon(WeaponType::from_i32(c.arg)) else { continue };
                let wi = WeaponInstance::create_instance(class, -1, env.counters);
                let wid = m.add_weapon_instance(wi);
                m.ped_add_weapon(a, wid);
                m.weapon_mut(wid).set_owner(Some(a));
            }
            "select" => {
                if let Some(i) = weapon_index_of_type(m, a, c.arg) {
                    let w = m.ped(a).weapons()[i];
                    m.ped_select_weapon(a, w, env);
                }
            }
            "putdown" => {
                if let Some(i) = weapon_index_of_type(m, a, c.arg) {
                    m.ped_add_action_putdown(a, i as u8, false, env);
                }
            }
            "stop" => m.ped_stop_shooting(a, env),
            "pickup" => {
                // SquadSelection::pickupWeapon
                let Some(w) = nearest_ground_weapon(m, a) else { continue };
                if m.ped(a).num_weapons() < usize::from(MAX_HELD_WEAPONS) {
                    let act = m.ped_create_action_pickup(a, w);
                    m.ped_add_movement_action(a, Some(act), false, env);
                }
            }
            "entercar" => {
                // SquadSelection::enterOrLeaveVehicle 的上車分支
                let Some(v) = nearest_vehicle(m, a, true) else { continue };
                if m.ped(a).in_vehicle().is_none() {
                    let act = m.ped_create_action_enter_vehicle(a, v);
                    m.ped_add_movement_action(a, Some(act), false, env);
                    m.ped_inform_persuaded_to_enter_vehicle(a, v, env);
                }
            }
            "drive" => {
                // SquadSelection::moveTo 的駕駛分支，目的地為最近的符合行人
                let Some(v) = m.ped(a).in_vehicle() else { continue };
                let Some(t) = nearest_ped(m, a, c.arg) else { continue };
                let car = m.vehicle(v);
                if !car.is_car() || !car.is_driver(a) {
                    continue;
                }
                let p = *m.ped(t).base.position();
                let z = car.base.tile_z();
                let stx = (p.tx * 256 + p.ox + 128 * (z - 1)) / 256;
                let sty = (p.ty * 256 + p.oy + 128 * (z - 1)) / 256;
                m.ped_add_action_drive_vehicle(a, v, &TilePoint::with_offset(stx, sty, 0, 128, 128, 0), false, env);
            }
            "entertrain" => {
                // SquadSelection::enterOrLeaveVehicle：火車不是汽車，不論是否已在車上都走上車分支
                let Some(v) = nearest_train_body(m, a) else { continue };
                let act = m.ped_create_action_enter_vehicle(a, v);
                m.ped_add_movement_action(a, Some(act), false, env);
                m.ped_inform_persuaded_to_enter_vehicle(a, v, env);
            }
            "ipa" => {
                // GameplayMenu::setIPAForAgent：以欄位取行人（C++ mission_->ped(slot)），死亡時略過，再 setIPAAmount。
                // 50 關的小隊都是行人 0 到 3，欄位與行人索引相同
                let p = PedId(slot as u16);
                let ipa_type = match c.arg {
                    0 => IPAType::Adrenaline,
                    1 => IPAType::Perception,
                    2 => IPAType::Intelligence,
                    other => panic!("ipa 類型 {other}"),
                };
                if !m.ped(p).shootable.is_dead() {
                    m.ped_mut(p).set_ipa_amount(ipa_type, c.arg2 as u8);
                }
            }
            "shootcar" => {
                let Some(v) = nearest_vehicle(m, a, false) else { continue };
                let aimed = aim_at(&m.vehicle(v).base);
                m.ped_add_action_shoot_at(a, &aimed);
            }
            verb => {
                let Some(t) = nearest_ped(m, a, c.arg) else { continue };
                let pos = *m.ped(t).base.position();
                match verb {
                    "shoot" => {
                        let aimed = aim_at(&m.ped(t).base);
                        m.ped_add_action_shoot_at(a, &aimed);
                    }
                    // 瞄準腳底（行人位置本身，與 sim_tests 單元測試的瞄準點相同）
                    "shootfeet" => {
                        m.ped_add_action_shoot_at(a, &WorldPoint::from_tile_point(&pos));
                    }
                    // 把對象移到幹員 x 方向隔一格（同 tz 與格內位移，世界座標差 256）
                    "bring" if c.arg2 == 0 => {
                        let mut p = *m.ped(a).base.position();
                        p.tx += 1;
                        m.ped_mut(t).base.set_position_tp(&p);
                    }
                    // 第二個參數：x 方向的世界座標位移（例如 64，進入說服器的範圍 100 內）
                    "bring" => {
                        let mut w = WorldPoint::from_tile_point(m.ped(a).base.position());
                        w.x += c.arg2;
                        m.ped_mut(t).base.set_position_wp(&w);
                    }
                    "walk" => m.ped_add_action_walk(a, &pos, false, env),
                    "follow" => m.ped_add_action_follow_ped(a, t, env),
                    _ => unreachable!("{verb}"),
                }
            }
        }
    }
}

/// 全部武器（地上的、身上的）以 `obj_id` 為鍵的彈藥量。
fn ammo_snapshot(m: &Mission) -> BTreeMap<u16, i32> {
    let mut r = BTreeMap::new();
    for w in m.weapons_on_ground() {
        r.insert(m.weapon(*w).obj_id, m.weapon(*w).ammo_remaining());
    }
    for p in m.peds() {
        for w in p.weapons() {
            r.insert(m.weapon(*w).obj_id, m.weapon(*w).ammo_remaining());
        }
    }
    r
}

/// 遊戲層 `update_markers_position`（fs-game `menus/gameplay_menu.rs`，C++ `GameplayMenu::updateMarkersPosition`）照抄：
/// 小隊標記（sfx 第 4 到 7 個）移到活著的幹員頭上。
fn update_markers_position(m: &mut Mission) {
    for i in 0..Squad::MAX_SLOT {
        let idx = i + 4;
        if idx >= m.num_sfx_objects() || !m.sfx_objects()[idx].base.is_drawable() {
            continue;
        }
        if let Some(pid) = m.get_squad().member(i)
            && m.ped(pid).shootable.is_alive()
        {
            let mut agent_pos = *m.ped(pid).base.position();
            agent_pos.ox -= 16;
            agent_pos.oz += 256;
            m.sfx_object_mut(idx).base.set_position_tp(&agent_pos);
        }
    }
}

/// 遊戲層 `handle_tick`（fs-game `menus/gameplay_menu.rs`，C++ `GameplayMenu::handleTick`）中改 kernel 狀態的四步，順序與條件照抄：
/// 任務進行中時 `incr_mission_duration(elapsed)` 與 `check_objectives`；`handle_tick(elapsed, diff)`；`update_markers_position`；
/// 小隊活著的成員 `update_all_ipa(elapsed)`（`updateIPALevelMeters`）。遊戲在兩次 tick 間隔超過 33 毫秒時才呼叫
/// `handle_tick` 與 `update_markers_position`，軌跡的 elapsed 固定 40，每次都呼叫。`ammo_used` 累計 `handle_tick` 前後減少的彈藥。
fn gameplay_tick(m: &mut Mission, spec: &TraceSpec<'_>, env: &mut SimEnv<'_>, ammo_used: &mut i64) {
    if m.is_running() {
        // 更新統計
        m.stats_mut().incr_mission_duration(spec.elapsed);
        m.check_objectives();
    }

    let before = ammo_snapshot(m);
    m.handle_tick(spec.elapsed, spec.diff, env);
    for (id, ammo) in ammo_snapshot(m) {
        if let Some(b) = before.get(&id)
            && *b > ammo
        {
            *ammo_used += i64::from(*b - ammo);
        }
    }

    update_markers_position(m);

    // updateIPALevelMeters
    let alive: Vec<PedId> = m.get_squad().alive(m.peds()).collect();
    for pid in alive {
        m.ped_mut(pid).update_all_ipa(spec.elapsed);
    }
}

/// 任務狀態的名稱，同 C++ `missionStatusName`。
fn mission_status_name(s: MissionStatus) -> &'static str {
    match s {
        MissionStatus::Running => "running",
        MissionStatus::Completed => "completed",
        MissionStatus::Failed => "failed",
        MissionStatus::Aborted => "aborted",
    }
}

/// 以 `,` 連接，空的時候寫 `-`（同 C++ `list`）。
fn list_or_dash<T: std::fmt::Display>(items: impl Iterator<Item = T>) -> String {
    let v: Vec<String> = items.map(|x| x.to_string()).collect();
    if v.is_empty() { "-".to_string() } else { v.join(",") }
}

/// 一條軌跡的設定。
struct TraceSpec<'a> {
    /// 除錯文字檔的檔名字首。
    prefix: String,
    mission: i32,
    seed_rand: u32,
    seed_mt: u32,
    elapsed: u32,
    diff: u32,
    ticks: u32,
    interval: u32,
    /// 每個取樣點各類合成一個值（`kernel-ticks-all`）。
    combined: bool,
    cmds: &'a [ScenarioCmd],
}

struct TraceResult {
    /// `(tickTTT[.<類別>], 值)`，順序同 C++ 寫入對拍檔的順序。
    samples: Vec<(String, String)>,
    summary: String,
}

/// 照 `spec` 跑一條軌跡，對應 C++ `runTrace`。
fn run_trace(d: &mut Data, mm: &mut MissionManager, spec: &TraceSpec<'_>, dump_dir: Option<&Path>) -> TraceResult {
    let mut counters = IdCounters::default();
    let mut wm = WeaponManager::new();
    wm.reset(&d.ctx);
    let mut modm = ModManager::new(&d.ctx);
    modm.reset();
    let mut am = AgentManager::new();
    am.reset(false, &wm, &mut counters);
    let rng = GameRng::with_seeds(spec.seed_rand, spec.seed_mt);
    let n = spec.mission;
    let m = {
        let mut env = LoadEnv {
            ctx: &d.ctx,
            anim_mgr: &d.anim,
            weapon_mgr: &wm,
            mod_mgr: &modm,
            agent_mgr: &mut am,
            counters: &mut counters,
        };
        mm.load_mission(n, 1, &mut d.tiles, rng, &mut env).unwrap_or_else(|| panic!("mission {n}"))
    };
    m.start(&wm, &mut counters);
    // 遊戲 GameplayMenu::handleBeforeShow：start 之後 highlightLeaderMarker（只改標記的動畫，不取樣）、updateMarkersPosition
    update_markers_position(m);
    let sfx_start = counters.sfx_id_cnt;
    let mut ammo_used: i64 = 0;
    let mut next_cmd = 0usize;
    let mut samples = Vec::new();
    for t in 0..=spec.ticks {
        if t > 0 {
            gameplay_tick(m, spec, &mut SimEnv { anim_mgr: &d.anim, counters: &mut counters }, &mut ammo_used);
        }
        while next_cmd < spec.cmds.len() && spec.cmds[next_cmd].tick <= t {
            if spec.cmds[next_cmd].tick == t {
                exec_cmd(&wm, m, &spec.cmds[next_cmd], &mut SimEnv { anim_mgr: &d.anim, counters: &mut counters });
            }
            next_cmd += 1;
        }
        if t % spec.interval != 0 {
            continue;
        }
        let mut all = String::new();
        let mut counts = Vec::new();
        for c in TICK_CATEGORIES {
            let text = m.dump_category(c);
            if let Some(dir) = dump_dir {
                std::fs::write(dir.join(format!("{}.tick{t:03}.{c}.txt", spec.prefix)), &text)
                    .expect("寫入 FSR_KERNEL_DUMP_DIR");
            }
            if spec.combined {
                counts.push(text.lines().count().to_string());
                all.push_str(&text);
            } else {
                samples.push((
                    format!("tick{t:03}.{c}"),
                    format!("{}:{}", text.lines().count(), sha256_hex(text.as_bytes())),
                ));
            }
        }
        if spec.combined {
            samples.push((format!("tick{t:03}"), format!("{}:{}", counts.join(","), sha256_hex(all.as_bytes()))));
        }
    }
    let (mut dead, mut hurt, mut persuaded) = (0usize, 0usize, 0usize);
    for p in m.peds() {
        if p.shootable.is_dead() {
            dead += 1;
        } else if p.shootable.health() < p.shootable.start_health() {
            hurt += 1;
        }
        if p.is_persuaded() {
            persuaded += 1;
        }
    }
    let goals = list_or_dash(m.objectives().iter().map(|o| o.status as i32));
    let summary = format!(
        "dead={dead} hurt={hurt} persuaded={persuaded} ammo={ammo_used} sfx={} shots={} hits={} status={} obj={}/{} goals={goals} dur={}",
        counters.sfx_id_cnt.wrapping_sub(sfx_start),
        m.stats().nb_of_shots(),
        m.stats().nb_of_hits(),
        mission_status_name(m.get_status()),
        m.cur_objective(),
        m.objectives().len(),
        m.stats().mission_duration(),
    );
    TraceResult { samples, summary }
}

/// 對拍資料夾（`FSR_ORACLE_EXPECTED` 優先）。
fn expected_dir() -> PathBuf {
    std::env::var_os("FSR_ORACLE_EXPECTED")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle/expected"))
}

/// 對拍資料夾中 `<prefix>*.json` 的檔名，排序後回傳。
fn expected_files(prefix: &str) -> Vec<String> {
    let dir = expected_dir();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("讀不到 {}：{e}", dir.display()))
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with(prefix) && n.ends_with(".json"))
        .collect();
    names.sort();
    names
}

fn json_u32(name: &str, j: &BTreeMap<String, String>, k: &str) -> u32 {
    j.get(k).unwrap_or_else(|| panic!("{name} 缺少 {k}")).parse().unwrap_or_else(|_| panic!("{name} 的 {k} 不是整數"))
}

/// 允許與 C++ 不同的項目：（對拍檔、類別或 `summary`、原因）。該檔該類別的所有取樣都允許不同。
const KNOWN_DIFFS: &[(&str, &str, &str)] = &[];

/// 逐項比對一條軌跡。`key_prefix` 加在取樣鍵前（`kernel-ticks-all` 為 `missionNN.`）。回傳不一致的說明。
fn compare_trace(
    name: &str,
    label: &str,
    key_prefix: &str,
    expected: &BTreeMap<String, String>,
    r: &TraceResult,
) -> Vec<String> {
    let mut first: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let (mut matched, mut known) = (0usize, 0usize);
    let summary = ("summary".to_string(), r.summary.clone());
    for (key, value) in r.samples.iter().chain(std::iter::once(&summary)) {
        let full = format!("{key_prefix}{key}");
        let exp = expected.get(&full).unwrap_or_else(|| panic!("{name} 沒有 {full}"));
        if exp == value {
            matched += 1;
            continue;
        }
        let cat = if key == "summary" { "summary" } else { key.split_once('.').map_or("all", |(_, c)| c) };
        if KNOWN_DIFFS.iter().any(|(f, c, _)| *f == label && *c == cat) {
            known += 1;
            continue;
        }
        let e = first.entry(cat.to_string()).or_insert_with(|| (format!("{full}：Rust {value}，C++ {exp}"), 0));
        e.1 += 1;
    }
    let total = r.samples.len() + 1;
    eprintln!("{label}：{total} 項，一致 {matched}，已知差異 {known}，不一致 {}", total - matched - known);
    let mut out = Vec::new();
    for (cat, (msg, count)) in &first {
        eprintln!("  {cat}：{count} 項不一致，第一個 {msg}");
        out.push(format!("{label} {cat} 第一個不一致 {msg}（共 {count} 項）"));
    }
    out
}

fn mission_filter() -> Option<Vec<i32>> {
    std::env::var("FSR_KERNEL_TICK_MISSIONS").ok().map(|s| {
        s.split(',').filter(|x| !x.is_empty()).map(|x| x.trim().parse().expect("FSR_KERNEL_TICK_MISSIONS")).collect()
    })
}

fn dump_dir() -> Option<PathBuf> {
    std::env::var_os("FSR_KERNEL_DUMP_DIR").map(PathBuf::from)
}

#[test]
fn kernel_ticks_match_cpp_oracle() {
    let Some(mut d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let dump_dir = dump_dir();
    let only = mission_filter();
    let files = expected_files("kernel-ticks-mission");
    assert!(!files.is_empty(), "對拍資料夾沒有 kernel-ticks-missionNN.json");
    let mut mm = MissionManager::new();
    let mut failures = Vec::new();
    for name in &files {
        let expected = oracle_json(name).expect("對拍檔");
        let n = json_u32(name, &expected, "mission") as i32;
        if only.as_ref().is_some_and(|o| !o.contains(&n)) {
            continue;
        }
        let spec = TraceSpec {
            prefix: format!("mission{n:02}"),
            mission: n,
            seed_rand: json_u32(name, &expected, "seed_rand"),
            seed_mt: json_u32(name, &expected, "seed_mt"),
            elapsed: json_u32(name, &expected, "elapsed"),
            diff: json_u32(name, &expected, "diff"),
            ticks: json_u32(name, &expected, "ticks"),
            interval: json_u32(name, &expected, "interval"),
            combined: false,
            cmds: &[],
        };
        let r = run_trace(&mut d, &mut mm, &spec, dump_dir.as_deref());
        let sample_keys = expected.keys().filter(|k| k.starts_with("tick") && k.contains('.')).count();
        assert_eq!(sample_keys, r.samples.len(), "{name} 取樣數不同");
        eprintln!("{name}：{}", r.summary);
        failures.extend(compare_trace(name, &spec.prefix, "", &expected, &r));
    }
    assert!(failures.is_empty(), "kernel-ticks 與 C++ 對拍不一致：\n{}", failures.join("\n"));
}

#[test]
fn kernel_ticks_all_missions_match_cpp_oracle() {
    let Some(mut d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    let name = "kernel-ticks-all.json";
    let expected = oracle_json(name).expect("找不到 kernel-ticks-all.json（由 rust/oracle/run-dump.sh 產生）");
    let dump_dir = dump_dir();
    let only = mission_filter();
    let missions: Vec<i32> = expected["missions"].split(',').map(|s| s.parse().expect("missions")).collect();
    let mut mm = MissionManager::new();
    let mut failures = Vec::new();
    let mut summaries = String::new();
    for &n in &missions {
        if only.as_ref().is_some_and(|o| !o.contains(&n)) {
            continue;
        }
        let spec = TraceSpec {
            prefix: format!("all-mission{n:02}"),
            mission: n,
            seed_rand: n as u32,
            seed_mt: n as u32,
            elapsed: json_u32(name, &expected, "elapsed"),
            diff: json_u32(name, &expected, "diff"),
            ticks: json_u32(name, &expected, "ticks"),
            interval: json_u32(name, &expected, "interval"),
            combined: true,
            cmds: &[],
        };
        let r = run_trace(&mut d, &mut mm, &spec, dump_dir.as_deref());
        let prefix = format!("mission{n:02}.");
        let sample_keys = expected.keys().filter(|k| k.starts_with(&prefix) && k.contains(".tick")).count();
        assert_eq!(sample_keys, r.samples.len(), "{name} 第 {n} 關取樣數不同");
        summaries.push_str(&format!("{n:02} {}\n", r.summary));
        failures.extend(compare_trace(name, &spec.prefix, &prefix, &expected, &r));
    }
    eprint!("{summaries}");
    assert!(failures.is_empty(), "kernel-ticks-all 與 C++ 對拍不一致：\n{}", failures.join("\n"));
}

#[test]
fn kernel_scenarios_match_cpp_oracle() {
    let Some(mut d) = setup() else {
        eprintln!("略過：沒有原版資料（FSR_SYND_DATA）");
        return;
    };
    // 除錯時可改讀別的情境檔（同 C++ 端的 ORACLE_KERNEL_SCENARIOS）
    let path = std::env::var_os("FSR_KERNEL_SCENARIOS").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle/kernel-scenarios.txt"),
        PathBuf::from,
    );
    let scenarios =
        parse_scenarios(&std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
    assert!(!scenarios.is_empty());
    let only = std::env::var("FSR_KERNEL_SCENARIO_ONLY").ok();
    let dump_dir = dump_dir();
    let mut mm = MissionManager::new();
    let mut failures = Vec::new();
    for sc in &scenarios {
        if only.as_ref().is_some_and(|o| *o != sc.name) {
            continue;
        }
        let name = format!("kernel-scenario-{}.json", sc.name);
        let expected = oracle_json(&name).unwrap_or_else(|| panic!("找不到 {name}（由 rust/oracle/run-dump.sh 產生）"));
        assert_eq!(
            expected["scenario_sha256"],
            sha256_hex(sc.text.as_bytes()),
            "{name} 的情境與 kernel-scenarios.txt 不同，重跑 run-dump.sh"
        );
        assert_eq!(json_u32(&name, &expected, "mission") as i32, sc.mission);
        assert_eq!(json_u32(&name, &expected, "ticks"), sc.ticks);
        let spec = TraceSpec {
            prefix: format!("scenario-{}", sc.name),
            mission: sc.mission,
            seed_rand: json_u32(&name, &expected, "seed_rand"),
            seed_mt: json_u32(&name, &expected, "seed_mt"),
            elapsed: json_u32(&name, &expected, "elapsed"),
            diff: json_u32(&name, &expected, "diff"),
            ticks: sc.ticks,
            // 除錯時對拍檔可用較密的間隔（ORACLE_KERNEL_SCENARIO_INTERVAL），以對拍檔為準
            interval: json_u32(&name, &expected, "interval"),
            combined: false,
            cmds: &sc.cmds,
        };
        if spec.interval != sc.interval {
            eprintln!(
                "{name}：對拍檔的取樣間隔 {} 與情境檔的 {} 不同（除錯輸出），以對拍檔為準",
                spec.interval, sc.interval
            );
        }
        let r = run_trace(&mut d, &mut mm, &spec, dump_dir.as_deref());
        let sample_keys = expected.keys().filter(|k| k.starts_with("tick") && k.contains('.')).count();
        assert_eq!(sample_keys, r.samples.len(), "{name} 取樣數不同");
        eprintln!("{name}：{}", r.summary);
        failures.extend(compare_trace(&name, &spec.prefix, "", &expected, &r));
    }
    assert!(failures.is_empty(), "kernel-scenarios 與 C++ 對拍不一致：\n{}", failures.join("\n"));
}
