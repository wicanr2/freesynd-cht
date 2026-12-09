// SPDX-License-Identifier: GPL-3.0-or-later
//! 任務內容的欄位摘要，給載入後的對拍用（`rust/oracle/README.md` 的 `kernel-missions` 格式）。C++ 沒有對應。
//!
//! 每個類別一段文字，每個物件一行，欄位以空白分隔、寫成 `名稱=值`：
//!
//! - 整數用十進位，布林用 0／1，沒有值用 `-`，座標 `tx,ty,tz,ox,oy,oz`。
//! - 浮點數用 `%.4f`（C++ `printf` 與 Rust `{:.4}` 對精確值的捨入相同）。
//! - 行人、車輛、靜態物件以容器索引（與 C++ `peds_`、`vehicles_`、`statics_` 相同）參照；武器以 `id_`（`obj_id`）參照，
//!   因為 C++ 的武器沒有共同容器。
//! - 動作與任務目標以 C++ 類別名稱去掉 `Action`／`Obj` 字首字尾表示，例如 `WalkAction` 寫成 `Walk`。
//!   `HitAction` 的子類別寫成 `Hit(<子類別去掉 HitAction>)`，例如 `RecoilHitAction` 寫成 `Hit(Recoil)`。
//!
//! 每段的行數與 SHA-256 即為對拍值；段落內容本身含任務資料，只在測試中產生，不寫進 repo。
//! 逐 tick 軌跡（`rust/oracle/README.md` 的 `kernel-ticks`）取樣同一份摘要的 `peds`、`vehicles`、`statics`、`weapons`、
//! `objectives`，另加只在軌跡取樣的 `mission`（任務狀態、目前目標、`MissionStats`、小隊標記位置）。

use std::fmt::Write as _;

use crate::ia::actions::{ActionId, ActionSource, HitKind, MovementActionKind, WaitType};
use crate::ia::behaviour::BehaviourComponentKind;

use super::game_mod::ModType;
use super::ids::{ObjRef, PedId, WeaponId};
use super::map_object::MapObjectBase;
use super::mission::Mission;
use super::objective_desc::{ObjectiveKind, ObjectiveStatus};
use super::ped::PedInstance;
use super::position::TilePoint;
use super::vehicle::VehicleKind;

/// 摘要的類別，順序即對拍檔中的順序。
pub const CATEGORIES: [&str; 7] = ["map", "peds", "vehicles", "statics", "weapons", "sfx", "objectives"];

fn tp(p: &TilePoint) -> String {
    format!("{},{},{},{},{},{}", p.tx, p.ty, p.tz, p.ox, p.oy, p.oz)
}

fn opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "-".to_string(), |x| x.to_string())
}

fn b(v: bool) -> u8 {
    u8::from(v)
}

fn anim(base: &MapObjectBase) -> u16 {
    base.animation_player().current_animation_id()
}

fn list<T: std::fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    let v: Vec<String> = items.into_iter().map(|x| x.to_string()).collect();
    if v.is_empty() { "-".to_string() } else { v.join(",") }
}

impl Mission {
    fn weapon_obj_id(&self, w: WeaponId) -> u16 {
        self.weapons[w.index()].obj_id
    }

    fn obj_ref_text(&self, r: ObjRef) -> String {
        match r {
            ObjRef::Ped(p) => format!("P{}", p.index()),
            ObjRef::Vehicle(v) => format!("V{}", v.index()),
            ObjRef::Static(s) => format!("S{}", s.index()),
            ObjRef::Weapon(w) => format!("W{}", self.weapon_obj_id(w)),
        }
    }

    /// 一個動作節點的摘要。
    fn action_text(&self, p: &PedInstance, a: ActionId) -> String {
        let act = &p.actions[a];
        let src = match act.source {
            ActionSource::NotScripted => "@ns",
            ActionSource::Default => "",
            ActionSource::Alt => "@alt",
        };
        let k = match &act.kind {
            MovementActionKind::Walk { dest_loc_t } => format!("Walk({})", tp(dest_loc_t)),
            MovementActionKind::WalkToDirection { dest_loc_w, max_distance_to_walk, .. } => {
                format!("WalkToDirection({},{},{};{})", dest_loc_w.x, dest_loc_w.y, dest_loc_w.z, max_distance_to_walk)
            }
            MovementActionKind::Trigger { center_loc, range } => {
                format!("Trigger({},{},{};{})", center_loc.x, center_loc.y, center_loc.z, range)
            }
            MovementActionKind::Escape => "Escape".to_string(),
            MovementActionKind::ResetScripted { source_to_reset } => {
                format!("ResetScripted({})", *source_to_reset as i32)
            }
            MovementActionKind::ReplaceCurrent { .. } => "ReplaceCurrent".to_string(),
            MovementActionKind::EnterVehicle { vehicle } => format!("EnterVehicle(V{})", vehicle.index()),
            MovementActionKind::DriveVehicle { vehicle, dest } => {
                format!("DriveVehicle(V{};{})", vehicle.index(), tp(dest))
            }
            MovementActionKind::DriveTrain { train, dest } => format!("DriveTrain(V{};{})", train.index(), tp(dest)),
            MovementActionKind::Wait { wait_type, .. } => match wait_type {
                WaitType::Time => "Wait(time)".to_string(),
                WaitType::Weapon => "Wait(weapon)".to_string(),
            },
            MovementActionKind::Follow { target, .. } => format!("Follow(P{})", target.index()),
            MovementActionKind::FollowToShoot { target, .. } => format!("FollowToShoot(P{})", target.index()),
            MovementActionKind::PutdownWeapon { weapon_idx } => format!("PutdownWeapon({weapon_idx})"),
            MovementActionKind::PickupWeapon { weapon } => format!("PickupWeapon(W{})", self.weapon_obj_id(*weapon)),
            MovementActionKind::WaitBeforeShooting { target, .. } => format!("WaitBeforeShooting(P{})", target.index()),
            MovementActionKind::FireWeapon { target, .. } => format!("FireWeapon(P{})", target.index()),
            MovementActionKind::Hit { hit_kind, .. } => match hit_kind {
                HitKind::FallDead => "Hit(FallDead)".to_string(),
                HitKind::Recoil => "Hit(Recoil)".to_string(),
                HitKind::Laser => "Hit(Laser)".to_string(),
                HitKind::WalkBurn { .. } => "Hit(WalkBurn)".to_string(),
                HitKind::Persuaded => "Hit(Persuaded)".to_string(),
            },
        };
        format!("{k}{src}")
    }

    fn ped_line(&self, i: usize, p: &PedInstance) -> String {
        let mut s = String::new();
        let _ = write!(
            s,
            "ped i={i} id={} type={} our={} pos={} size={},{},{} dir={} hp={}/{} state={:#x} desc={:#x} og={}/{}",
            p.id(),
            p.ped_type() as u32,
            b(p.is_our_agent()),
            tp(p.base.position()),
            p.base.size_x(),
            p.base.size_y(),
            p.base.size_z(),
            p.base.direction(),
            p.shootable.health(),
            p.shootable.start_health(),
            p.state(),
            p.desc_state_masks(),
            p.obj_group_id(),
            p.obj_group_def(),
        );
        let enemy = list(p.enemy_group_defs().items().iter().map(|(k, v)| format!("{k}:{v}")));
        let _ = write!(
            s,
            " enemy={enemy} sight={} tm={} acc={:.4} speed={}/{} veh={} panicimm={}",
            p.sight_range(),
            p.time_before_check(),
            p.base_mod_acc(),
            p.movable.speed(),
            p.movable.max_speed(),
            opt(p.in_vehicle().map(|v| v.index())),
            b(p.is_panic_immuned()),
        );
        let _ = write!(
            s,
            " wpn={} sel={}",
            list(p.weapons().iter().map(|w| self.weapon_obj_id(*w))),
            opt(p.selected_weapon().map(|w| self.weapon_obj_id(w))),
        );
        // 說服點數（totalPersuasionPoints_）與說服者（owner_）
        let _ = write!(s, " pp={} owner={}", p.total_persuasion_points, opt(p.owner.map(PedId::index)));
        for ipa in [p.adrenaline(), p.intelligence(), p.perception()] {
            let _ = write!(s, " ipa={},{},{}", ipa.amount(), ipa.dependency(), ipa.effect());
        }
        let mods = list(
            [ModType::Legs, ModType::Arms, ModType::Chest, ModType::Heart, ModType::Eyes, ModType::Brain]
                .into_iter()
                .map(|t| p.mods.slot_of_type(t).map_or(0, |m| m.get_version() as i32 + 1)),
        );
        let beh = list(p.behaviour().components.iter().map(|c| match c.kind {
            BehaviourComponentKind::CommonAgent { health_regeneration_period } => {
                format!("CommonAgent({health_regeneration_period})")
            }
            BehaviourComponentKind::Persuader { persuadotron_range } => format!("Persuader({persuadotron_range})"),
            BehaviourComponentKind::Persuaded => "Persuaded".to_string(),
            BehaviourComponentKind::Panic => format!("Panic({})", b(c.enabled)),
            BehaviourComponentKind::Police => "Police".to_string(),
            BehaviourComponentKind::AgentDefense => "AgentDefense".to_string(),
            BehaviourComponentKind::PlayerHostile => "PlayerHostile".to_string(),
            BehaviourComponentKind::GuardArea => "GuardArea".to_string(),
        }));
        let default_chain = p.actions().chain(p.default_action());
        let cur = match p.current_action() {
            None => "-".to_string(),
            Some(c) => default_chain.iter().position(|a| *a == c).map_or_else(|| "x".to_string(), |n| n.to_string()),
        };
        let acts = list(default_chain.iter().map(|a| self.action_text(p, *a)));
        let _ = write!(s, " mods={mods} beh={beh} cur={cur} acts={acts} anim={}", anim(&p.base));
        s
    }

    /// 類別 `category`（[`CATEGORIES`] 之一）的摘要文字，每個物件一行。
    pub fn dump_category(&self, category: &str) -> String {
        let mut s = String::new();
        match category {
            "map" => {
                let _ = writeln!(
                    s,
                    "map id={} dims={},{},{} wh={},{} min={},{} max={},{} squad={}",
                    self.map_id(),
                    self.mmax_x,
                    self.mmax_y,
                    self.mmax_z,
                    self.map_width(),
                    self.map_height(),
                    self.min_x(),
                    self.min_y(),
                    self.max_x(),
                    self.max_y(),
                    list((0..4).map(|i| opt(self.squad.member(i).map(PedId::index)))),
                );
            }
            "peds" => {
                for (i, p) in self.peds.iter().enumerate() {
                    let _ = writeln!(s, "{}", self.ped_line(i, p));
                }
            }
            "vehicles" => {
                for (i, v) in self.vehicles.iter().enumerate() {
                    let (kind, next, xaxis, driver) = match v.kind() {
                        VehicleKind::GenericCar { driver } => ("car", None, false, *driver),
                        VehicleKind::TrainHead { next, move_on_x_axis } => ("head", *next, *move_on_x_axis, None),
                        VehicleKind::TrainBody { next, move_on_x_axis } => ("body", *next, *move_on_x_axis, None),
                    };
                    let _ = writeln!(
                        s,
                        "veh i={i} id={} type={} kind={kind} pos={} dir={} hp={}/{} speed={}/{} next={} xaxis={} driver={} pass={} reg={} burnt={} anim={}",
                        v.base.id(),
                        v.get_type(),
                        tp(v.base.position()),
                        v.base.direction(),
                        v.shootable.health(),
                        v.shootable.start_health(),
                        v.movable.speed(),
                        v.movable.max_speed(),
                        opt(next.map(|n| n.index())),
                        b(xaxis),
                        opt(driver.map(|d| d.index())),
                        list(v.passengers().iter().map(|p| p.index())),
                        v.regular_animation(),
                        v.burnt_animation(),
                        anim(&v.base),
                    );
                }
            }
            "statics" => {
                for (i, st) in self.statics.iter().enumerate() {
                    let _ = writeln!(
                        s,
                        "sta i={i} id={} type={} pos={} size={},{},{} ori={} dir={} hp={}/{} excl={} door={} draw={} anim={}",
                        st.base.id(),
                        st.static_type() as i32,
                        tp(st.base.position()),
                        st.base.size_x(),
                        st.base.size_y(),
                        st.base.size_z(),
                        st.orientation(),
                        st.base.direction(),
                        st.shootable.health(),
                        st.shootable.start_health(),
                        b(st.is_excluded_from_blockers()),
                        opt(st.door_state().map(|d| d as i32)),
                        b(st.base.is_drawable()),
                        anim(&st.base),
                    );
                }
            }
            "weapons" => {
                // C++ 沒有共同容器：先列地上的（weaponsOnGround_ 的順序），再依行人順序列身上的
                let mut order: Vec<(WeaponId, bool)> = self.weapons_on_ground.iter().map(|w| (*w, true)).collect();
                for p in &self.peds {
                    order.extend(p.weapons().iter().map(|w| (*w, false)));
                }
                for (w, ground) in order {
                    let wi = &self.weapons[w.index()];
                    let _ = writeln!(
                        s,
                        "wpn oid={} type={} ground={} pos={} owner={} ammo={} draw={} hp={}/{} anim={}",
                        wi.obj_id,
                        wi.get_class().get_type() as i32,
                        b(ground),
                        tp(wi.base.position()),
                        opt(wi.owner().map(PedId::index)),
                        wi.ammo_remaining(),
                        b(wi.base.is_drawable()),
                        wi.shootable.health(),
                        wi.shootable.start_health(),
                        anim(&wi.base),
                    );
                }
            }
            "sfx" => {
                for (i, so) in self.sfx_objects.iter().enumerate() {
                    let _ = writeln!(
                        s,
                        "sfx i={i} id={} type={} draw={} anim={}",
                        so.base.id(),
                        so.sfx_type() as i32,
                        b(so.base.is_drawable()),
                        anim(&so.base),
                    );
                }
            }
            "objectives" => {
                for (i, o) in self.objectives.iter().enumerate() {
                    let (kind, extra) = match &o.kind {
                        ObjectiveKind::Eliminate { group_def_mask } => ("Eliminate", format!("grp={group_def_mask}")),
                        ObjectiveKind::Persuade { .. } => ("Persuade", String::new()),
                        ObjectiveKind::Assassinate { .. } => ("Assassinate", String::new()),
                        ObjectiveKind::Protect { .. } => ("Protect", String::new()),
                        ObjectiveKind::DestroyVehicle { .. } => ("DestroyVehicle", String::new()),
                        ObjectiveKind::UseVehicle { .. } => ("UseVehicle", String::new()),
                        ObjectiveKind::TakeWeapon { .. } => ("TakeWeapon", String::new()),
                        ObjectiveKind::Evacuate { location, peds_to_evacuate } => (
                            "Evacuate",
                            format!(
                                "loc={},{},{} peds={}",
                                location.x,
                                location.y,
                                location.z,
                                list(peds_to_evacuate.iter().map(|p| p.index()))
                            ),
                        ),
                    };
                    let status = match o.status {
                        ObjectiveStatus::NotStarted => 0,
                        ObjectiveStatus::Started => 1,
                        ObjectiveStatus::Failed => 2,
                        ObjectiveStatus::Completed => 3,
                    };
                    let _ = writeln!(
                        s,
                        "obj i={i} kind={kind} status={status} target={} {extra} msg={}",
                        opt(o.target().map(|r| self.obj_ref_text(r))),
                        o.msg,
                    );
                }
            }
            // 逐 tick 軌跡專用（不在 CATEGORIES）：任務狀態、目前目標索引與目標數、MissionStats 全部欄位，
            // 小隊標記（sfx 第 4 到 7 個，遊戲層 updateMarkersPosition 移動）的位置
            "mission" => {
                let st = &self.stats;
                let markers: Vec<String> = (4..8)
                    .map(|i| self.sfx_objects.get(i).map_or_else(|| "-".to_string(), |so| tp(so.base.position())))
                    .collect();
                let _ = writeln!(
                    s,
                    "mission status={} cur={}/{} dur={} agents={} captured={} killed={},{},{},{},{} convinced={} shots={} hits={} markers={}",
                    self.status as i32,
                    self.cur_objective,
                    self.objectives.len(),
                    st.mission_duration(),
                    st.nb_agents(),
                    st.nb_agent_captured(),
                    st.enemy_killed(),
                    st.criminal_killed(),
                    st.civil_killed(),
                    st.police_killed(),
                    st.guard_killed(),
                    st.convinced(),
                    st.nb_of_shots(),
                    st.nb_of_hits(),
                    markers.join("/"),
                );
            }
            _ => panic!("unknown dump category {category}"),
        }
        s
    }
}
