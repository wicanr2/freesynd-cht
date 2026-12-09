// SPDX-License-Identifier: GPL-3.0-or-later
//! 行人行為的占位型別，對應 C++ `ia/behaviour.h` 的 `Behaviour` 與 `BehaviourComponent` 階層。
//! `execute` 與事件處理由 kernel-sim 第二段移植，移植完成時在本檔加上 `behaviour.h`、`behaviour.cpp` 的來源行。
//!
//! C++ 的 `std::list<BehaviourComponent *>` 改成 `Vec<BehaviourComponent>`，順序相同；子類別放在 [`BehaviourComponentKind`]。
//! 建構子在載入時讀取的外部數值（幹員的回血週期、說服器射程）已存進變體，第二段補上其餘狀態欄位。
//!
//! 依 ADR 0002 第 5 點，執行行為時以 `std::mem::take(&mut ped.behaviour)` 取出，跑完放回；
//! 取出期間送給該行人的事件排入 `Mission::pending_behaviour_events`。

use crate::model::ids::{PedId, VehicleId};

use super::actions::ActionType;

/// 對應 C++ `Behaviour::BehaviourEventType`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum BehaviourEventType {
    PersuadotronActivated = 0,
    PersuadotronDeactivated,
    Hit,
    WeaponOut,
    WeaponCleared,
    ActionEnded,
    EnterVehicle,
    EjectedFromVehicle,
}

/// C++ `BehaviourEvent::pCtxt`（`void *`）的內容。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BehaviourEventCtx {
    #[default]
    None,
    /// `kBehvEvtActionEnded` 傳入結束動作的類型。
    ActionType(ActionType),
    Vehicle(VehicleId),
    Ped(PedId),
}

/// 對應 C++ `Behaviour::BehaviourEvent`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BehaviourEvent {
    pub ped: PedId,
    pub evt_type: BehaviourEventType,
    pub ctxt: BehaviourEventCtx,
}

/// `BehaviourComponent` 的子類別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BehaviourComponentKind {
    /// `CommonAgentBehaviourComponent`：建構時以 `getHealthRegenerationPeriod()` 設定回血計時器。
    CommonAgent { health_regeneration_period: u16 },
    /// `PersuaderBehaviourComponent`：建構時讀取說服器的射程。
    Persuader { persuadotron_range: i32 },
    /// `PersuadedBehaviourComponent`
    Persuaded,
    /// `PanicComponent`：建構時停用，由事件啟動。
    Panic,
    /// `PoliceBehaviourComponent`
    Police,
    /// `AgentDefenseBehaviourComponent`
    AgentDefense,
    /// `PlayerHostileBehaviourComponent`
    PlayerHostile,
    /// `GuardAreaBehaviourComponent`
    GuardArea,
}

/// 對應 C++ `BehaviourComponent`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviourComponent {
    pub kind: BehaviourComponentKind,
    pub enabled: bool,
}

impl BehaviourComponent {
    /// 對應各子類別的建構子。`PanicComponent` 建構時呼叫 `setEnabled(false)`，其餘預設啟用。
    pub fn new(kind: BehaviourComponentKind) -> BehaviourComponent {
        let enabled = !matches!(kind, BehaviourComponentKind::Panic);
        BehaviourComponent { kind, enabled }
    }
}

/// 對應 C++ `Behaviour`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Behaviour {
    pub components: Vec<BehaviourComponent>,
}

impl Behaviour {
    /// 對應 `addComponent`。
    pub fn add_component(&mut self, comp: BehaviourComponent) {
        self.components.push(comp);
    }

    /// 對應 `replaceAllcomponentsBy`。
    pub fn replace_all_components_by(&mut self, comp: BehaviourComponent) {
        self.components.clear();
        self.components.push(comp);
    }
}
