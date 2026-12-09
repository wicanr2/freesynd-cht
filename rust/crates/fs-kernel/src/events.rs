// SPDX-License-Identifier: GPL-3.0-or-later
//! kernel 發給 game 層的事件。取代 C++ 的全域 `EventManager`，見 `docs/adr/0004-event-bus-as-queue.md`。
//! 移植自 FreeSynd `engine/include/fs-engine/events/event.h`：全域型別化回呼表 `EventManager` 改成本檔的事件佇列。
//!
//! 事件來源：`kernel/include/fs-kernel/model/{objectivedesc,mission,ped,research}.h` 的 `*Event` 結構
//! （Copyright (C) FreeSynd 作者群，見 AUTHORS）。

use crate::model::ids::{ObjRef, PedId};
use crate::model::position::WorldPoint;

/// `ResearchManager` 內研究項目的索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResearchId(pub u16);

/// 對應 C++ `Mission::Status`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum MissionStatus {
    #[default]
    Running = 0,
    Aborted = 1,
    Failed = 2,
    Completed = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelEvent {
    /// C++ `ObjectiveEndedEvent`。
    ObjectiveEnded { succeeded: bool },
    /// C++ `TargetObjectiveStartedEvent`。
    TargetObjectiveStarted { target: ObjRef },
    /// C++ `EvacuateObjectiveStartedEvent`。
    EvacuateObjectiveStarted { evacuation_point: WorldPoint },
    /// C++ `MissionEndedEvent`。
    MissionEnded { status: MissionStatus },
    /// C++ `AgentDiedEvent`。
    AgentDied { ped: PedId },
    /// C++ `ShootingWeaponSelectedEvent`。
    ShootingWeaponSelected { ped: PedId, is_selected: bool },
    /// C++ `PoliceWarningEmittedEvent`。
    PoliceWarningEmitted,
    /// C++ `ResearchEndEvent`。
    ResearchEnded { research: ResearchId },
}

/// 發送端推入、game 層在 kernel 呼叫返回後依序取出派送。
pub type EventQueue = Vec<KernelEvent>;
