// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/objectivedesc.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/objectivedesc.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務目標。C++ 的子類別（`ObjPersuade`、`ObjAssassinate` 等）合併成 [`ObjectiveDesc`]，種類與目標放在 [`ObjectiveKind`]。
//! `evaluate` 要讀任務狀態並發事件，寫成 `impl Mission`。
//!
//! 與 C++ 的差異：`msg` 在建構時以 `AppContext::get_message` 取得，C++ 用全域 `g_Ctx`。

use fs_engine::app_context::AppContext;

use crate::events::KernelEvent;

use super::ids::{ObjRef, PedId, VehicleId, WeaponId};
use super::mission::Mission;
use super::ped::{OG_DM_AGENT, OG_DM_POLICE, OG_DM_UNDEFINED};
use super::position::WorldPoint;

/// 對應 C++ `EObjectiveStatus`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ObjectiveStatus {
    #[default]
    NotStarted,
    Started,
    Failed,
    Completed,
}

/// 各子類別的資料。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectiveKind {
    /// `ObjEliminate`：消滅某個群組。
    Eliminate { group_def_mask: u32 },
    /// `ObjPersuade`
    Persuade { target: PedId },
    /// `ObjAssassinate`
    Assassinate { target: PedId },
    /// `ObjProtect`
    Protect { target: PedId },
    /// `ObjDestroyVehicle`
    DestroyVehicle { target: VehicleId },
    /// `ObjUseVehicle`
    UseVehicle { target: VehicleId },
    /// `ObjTakeWeapon`
    TakeWeapon { target: WeaponId },
    /// `ObjEvacuate`：帶指定的行人與存活幹員到撤離點。
    Evacuate { location: WorldPoint, peds_to_evacuate: Vec<PedId> },
}

/// 對應 C++ `ObjectiveDesc` 與其子類別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectiveDesc {
    /// C++ 的 `union { targetindx; grpid; } indx_grpid`。
    pub indx_grpid: u16,
    pub status: ObjectiveStatus,
    pub subobjindx: u16,
    /// 目標說明文字。
    pub msg: String,
    pub nxtobjindx: u16,
    pub kind: ObjectiveKind,
}

impl ObjectiveDesc {
    fn with_kind(kind: ObjectiveKind, msg: String) -> ObjectiveDesc {
        ObjectiveDesc { indx_grpid: 0, status: ObjectiveStatus::NotStarted, subobjindx: 0, msg, nxtobjindx: 0, kind }
    }

    pub fn new_persuade(ctx: &AppContext, target: PedId) -> ObjectiveDesc {
        Self::with_kind(ObjectiveKind::Persuade { target }, ctx.get_message("GOAL_PERSUADE"))
    }

    pub fn new_assassinate(ctx: &AppContext, target: PedId) -> ObjectiveDesc {
        Self::with_kind(ObjectiveKind::Assassinate { target }, ctx.get_message("GOAL_ASSASSINATE"))
    }

    pub fn new_protect(ctx: &AppContext, target: PedId) -> ObjectiveDesc {
        Self::with_kind(ObjectiveKind::Protect { target }, ctx.get_message("GOAL_PROTECT"))
    }

    pub fn new_destroy_vehicle(ctx: &AppContext, target: VehicleId) -> ObjectiveDesc {
        Self::with_kind(ObjectiveKind::DestroyVehicle { target }, ctx.get_message("GOAL_DESTROY_VEHICLE"))
    }

    pub fn new_use_vehicle(ctx: &AppContext, target: VehicleId) -> ObjectiveDesc {
        Self::with_kind(ObjectiveKind::UseVehicle { target }, ctx.get_message("GOAL_USE_VEHICLE"))
    }

    pub fn new_take_weapon(ctx: &AppContext, target: WeaponId) -> ObjectiveDesc {
        Self::with_kind(ObjectiveKind::TakeWeapon { target }, ctx.get_message("GOAL_TAKE_WEAPON"))
    }

    /// 對應 `ObjEliminate(subtype)`：幹員（群組 2）或警察（群組 4），其他值的訊息是空字串、群組 0。
    pub fn new_eliminate(ctx: &AppContext, subtype: u32) -> ObjectiveDesc {
        let (msg, mask, grpid) = if subtype == OG_DM_AGENT {
            (ctx.get_message("GOAL_ELIMINATE_AGENTS"), subtype, 2)
        } else if subtype == OG_DM_POLICE {
            (ctx.get_message("GOAL_ELIMINATE_POLICE"), subtype, 4)
        } else {
            (String::new(), OG_DM_UNDEFINED, 0)
        };
        let mut o = Self::with_kind(ObjectiveKind::Eliminate { group_def_mask: mask }, msg);
        o.indx_grpid = grpid;
        o
    }

    pub fn new_evacuate(ctx: &AppContext, x: i32, y: i32, z: i32, peds: &[PedId]) -> ObjectiveDesc {
        Self::with_kind(
            ObjectiveKind::Evacuate { location: WorldPoint { x, y, z }, peds_to_evacuate: peds.to_vec() },
            ctx.get_message("GOAL_EVACUATE"),
        )
    }

    pub fn is_terminated(&self) -> bool {
        self.status == ObjectiveStatus::Completed || self.status == ObjectiveStatus::Failed
    }

    /// 目標物件（`TargetObjective::target()`）。沒有目標的種類為 `None`。
    pub fn target(&self) -> Option<ObjRef> {
        match self.kind {
            ObjectiveKind::Persuade { target }
            | ObjectiveKind::Assassinate { target }
            | ObjectiveKind::Protect { target } => Some(ObjRef::Ped(target)),
            ObjectiveKind::DestroyVehicle { target } | ObjectiveKind::UseVehicle { target } => {
                Some(ObjRef::Vehicle(target))
            }
            ObjectiveKind::TakeWeapon { target } => Some(ObjRef::Weapon(target)),
            ObjectiveKind::Eliminate { .. } | ObjectiveKind::Evacuate { .. } => None,
        }
    }

    /// `LocationObjective::location()`。
    pub fn location(&self) -> Option<WorldPoint> {
        match self.kind {
            ObjectiveKind::Evacuate { location, .. } => Some(location),
            _ => None,
        }
    }
}

impl Mission {
    /// 對應 `ObjectiveDesc::start()`：狀態設為進行中並發出開始事件。
    pub(crate) fn objective_start(&mut self, idx: usize) {
        let o = &mut self.objectives[idx];
        o.status = ObjectiveStatus::Started;
        // handleStart
        if let Some(target) = o.target() {
            self.events.push(KernelEvent::TargetObjectiveStarted { target });
        } else if let ObjectiveKind::Evacuate { location, .. } = o.kind {
            self.events.push(KernelEvent::EvacuateObjectiveStarted { evacuation_point: location });
        }
    }

    /// 對應 `ObjectiveDesc::evaluate`。
    pub(crate) fn objective_evaluate(&mut self, idx: usize) {
        if self.objectives[idx].status != ObjectiveStatus::Started {
            return;
        }
        if self.squad.is_all_dead(&self.peds) {
            self.objective_end(idx, false);
            return;
        }
        // doEvaluate
        match self.objectives[idx].kind.clone() {
            ObjectiveKind::Persuade { target } => {
                let p = &self.peds[target.index()];
                if p.shootable.is_dead() {
                    self.objective_end(idx, false);
                } else if p.is_persuaded() {
                    self.objective_end(idx, true);
                }
            }
            ObjectiveKind::Assassinate { target } => {
                let p = &self.peds[target.index()];
                if p.shootable.is_dead() {
                    self.objective_end(idx, true);
                } else if p.has_escaped() {
                    self.objective_end(idx, false);
                }
            }
            ObjectiveKind::Protect { target } => {
                let p = &self.peds[target.index()];
                if p.shootable.is_dead() {
                    self.objective_end(idx, false);
                } else if p.current_action().is_none() {
                    // 行人走完劇本
                    self.objective_end(idx, true);
                }
            }
            ObjectiveKind::DestroyVehicle { target } => {
                if self.vehicles[target.index()].shootable.is_dead() {
                    self.objective_end(idx, true);
                }
            }
            ObjectiveKind::UseVehicle { target } => {
                let v = &self.vehicles[target.index()];
                if v.shootable.is_dead() {
                    self.objective_end(idx, false);
                    return;
                }
                if let Some(p) = v.get_driver()
                    && self.peds[p.index()].is_our_agent()
                {
                    self.objective_end(idx, true);
                }
            }
            ObjectiveKind::TakeWeapon { target } => {
                let w = &self.weapons[target.index()];
                if w.shootable.is_dead() {
                    self.objective_end(idx, false);
                } else if let Some(owner) = w.owner()
                    && self.peds[owner.index()].is_our_agent()
                {
                    self.objective_end(idx, true);
                }
            }
            ObjectiveKind::Eliminate { group_def_mask } => {
                let grpid = self.objectives[idx].indx_grpid as u32;
                for p in &self.peds[self.squad.size().min(self.peds.len())..] {
                    if p.obj_group_def() == group_def_mask && p.obj_group_id() == grpid && p.shootable.is_alive() {
                        return;
                    }
                }
                // C++ 原樣：直接改狀態，不經 endObjective，不發 ObjectiveEnded 事件
                self.objectives[idx].status = ObjectiveStatus::Completed;
            }
            ObjectiveKind::Evacuate { location, peds_to_evacuate } => {
                for ped in &peds_to_evacuate {
                    let p = &self.peds[ped.index()];
                    if p.shootable.is_dead() {
                        self.objective_end(idx, false);
                        return;
                    }
                    if !p.base.is_close_to(&location, 512) {
                        return;
                    }
                }
                for agent in self.squad.alive(&self.peds) {
                    if !self.peds[agent.index()].base.is_close_to(&location, 512) {
                        return;
                    }
                }
                self.objective_end(idx, true);
            }
        }
    }

    /// 對應 `ObjectiveDesc::endObjective`。
    pub(crate) fn objective_end(&mut self, idx: usize, succeeded: bool) {
        let o = &mut self.objectives[idx];
        if o.status == ObjectiveStatus::Started {
            o.status = if succeeded { ObjectiveStatus::Completed } else { ObjectiveStatus::Failed };
            self.events.push(KernelEvent::ObjectiveEnded { succeeded });
        }
    }

    /// 對應 `ObjectiveDesc::forceEnd()`。
    pub fn objective_force_end(&mut self, idx: usize) {
        self.objective_end(idx, false);
    }
}
