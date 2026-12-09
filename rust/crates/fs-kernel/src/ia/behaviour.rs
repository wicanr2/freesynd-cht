// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/ia/behaviour.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/ia/behaviour.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 行人行為：C++ `Behaviour` 持有 `std::list<BehaviourComponent *>`，每個 tick 依序執行啟用的元件，事件則送給每個元件。
//!
//! Rust 版的結構：
//!
//! - `std::list` 改成 `Vec<BehaviourComponent>`，順序相同。
//! - 子類別的種類與建構參數放在 [`BehaviourComponentKind`]（載入任務時建立，`mission_dump` 以它輸出對拍摘要），
//!   執行中變動的成員（狀態、計時器、目標）放在 [`ComponentState`]，由 [`BehaviourComponent::new`] 依種類初始化。
//! - 依 ADR 0002 第 5 點，執行或投遞事件時以 `std::mem::replace` 取出整個 `Behaviour`，跑完放回；取出期間送給同一個行人的事件
//!   排入 `Mission::pending_behaviour_events`，放回時依序投遞。
//! - 元件持有的 `PedInstance *` 改成 [`PedId`]。
//! - AI 模式（C++ `g_Ctx.isSmartAI()`）讀 `Mission::smart_ai`。
//!
//! 與 C++ 的差異：
//!
//! - 取出期間的事件延後到該行人的行為放回時才處理，C++ 是當下重入處理。只有行為執行中又對自己發事件時才會發生，
//!   C++ 的現行呼叫路徑沒有這種情形（元件對自己的動作只會改動作鏈，不發行為事件）。
//! - `PersuadedBehaviourComponent` 被說服者沒有主人時（C++ 以空指標建立 `FollowAction`）、事件內容不是預期的種類時
//!   （C++ 以 `static_cast` 解讀 `void *`）記錄錯誤後略過。
//! - `changeTargetWeaponInAltActions` 只改 `WalkAction`；C++ 把同為 `kActTypeWalk` 的 `WalkToDirectionAction` 也
//!   `static_cast` 成 `WalkAction` 寫入（記憶體錯位）。被說服者的替代動作只有走路、撿武器與重設，實際不會遇到。

use fs_utils::misc::timer::Timer;

use crate::model::cpp_cast::f32_to_i32;
use crate::model::damage::{DamageToInflict, DamageType};
use crate::model::game_mod::{ModType, ModVersion};
use crate::model::ids::{ObjRef, PedId, VehicleId, WeaponId};
use crate::model::mission::{Mission, SimEnv};
use crate::model::ped::{PA_SM_DYING, PA_SM_HIT, PA_SM_WALKING_BURNING, PedType};
use crate::model::position::WorldPoint;

use super::actions::{ActionSource, ActionType, MovementAction, MovementActionKind, WaitType};

/// `CommonAgentBehaviourComponent::kRegeratesHealthStep`
pub const REGENERATES_HEALTH_STEP: i32 = 1;
/// `AgentDefenseBehaviourComponent::kBaseDefenseRange`
pub const BASE_DEFENSE_RANGE: i32 = 1500;
/// `AgentDefenseBehaviourComponent::kBaseScanPeriod`
pub const BASE_SCAN_PERIOD: i32 = 200;
/// `AgentDefenseBehaviourComponent::kMinScanPeriod`
pub const MIN_SCAN_PERIOD: i32 = 80;
/// `AgentDefenseBehaviourComponent::kMaxScanPeriod`
pub const MAX_SCAN_PERIOD: i32 = 500;
/// `PanicComponent::kScoutDistance`
pub const PANIC_SCOUT_DISTANCE: i32 = 1500;
/// `PanicComponent::kBaseDistanceToRun`
pub const PANIC_BASE_DISTANCE_TO_RUN: i32 = 800;
/// `PersuadedBehaviourComponent::kMaxRangeForSearchingWeapon`
pub const MAX_RANGE_FOR_SEARCHING_WEAPON: f64 = 500.0;
/// `PoliceBehaviourComponent::kPoliceScoutDistance`
pub const POLICE_SCOUT_DISTANCE: i32 = 1500;
/// `PoliceBehaviourComponent::kPolicePendingTime`
pub const POLICE_PENDING_TIME: u32 = 1500;
/// `PlayerHostileBehaviourComponent::kMaxIntelRange`
pub const MAX_INTEL_RANGE: i32 = 3584;
/// `PlayerHostileBehaviourComponent::kAllyAlertRange`
pub const ALLY_ALERT_RANGE: i32 = 2048;
/// `PlayerHostileBehaviourComponent::kGiveUpPursuitMs`
pub const GIVE_UP_PURSUIT_MS: i32 = 4000;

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

impl BehaviourEventCtx {
    fn ped(self) -> Option<PedId> {
        if let BehaviourEventCtx::Ped(p) = self { Some(p) } else { None }
    }
}

/// 對應 C++ `Behaviour::BehaviourEvent`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BehaviourEvent {
    pub ped: PedId,
    pub evt_type: BehaviourEventType,
    pub ctxt: BehaviourEventCtx,
}

/// `BehaviourComponent` 的子類別與建構參數。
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

/// `PersuadedBehaviourComponent::PersuadedStatus`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersuadedStatus {
    /// 等受擊（說服）動作結束才初始化
    WaitForHitAction,
    Initializing,
    /// 預設：跟著主人
    Follow,
    /// 找附近的武器
    LookForWeapon,
    /// 看到武器，去撿
    TakeWeapon,
}

/// `PanicComponent::PanicStatus`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicStatus {
    Calm,
    InPanic,
}

/// `PoliceBehaviourComponent::PoliceStatus`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoliceStatus {
    /// 巡邏或開車
    Default,
    /// 找掏槍的人
    Alert,
    /// 靠近目標並射擊
    FollowAndShootTarget,
    /// 目標收槍後等一下
    PendingEndFollow,
    /// 等完之後決定再戰或回去巡邏
    CheckReengageOrDefault,
    /// 離開車輛
    OutOfVehicle,
}

/// `PlayerHostileBehaviourComponent::PlayerHostileStatus`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerHostileStatus {
    Default,
    FollowAndShoot,
    PendingEndFollow,
    CheckForDefault,
}

/// `GuardAreaBehaviourComponent::GuardAreaStatus`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardAreaStatus {
    /// 掃描敵人
    Default,
    /// 原地射擊目標
    Shooting,
    /// 目標倒下或跟丟，稍停再掃描
    PendingRescan,
}

/// 各元件執行中變動的成員，初值照 C++ 建構子。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComponentState {
    CommonAgent { do_regenerates: bool, health_timer: Timer },
    Persuader { do_use_persuadotron: bool },
    Persuaded { status: PersuadedStatus, check_weapon_timer: Timer },
    Panic { status: PanicStatus, scout_timer: Timer, back_from_panic: bool, armed_ped: Option<PedId> },
    Police { status: PoliceStatus, scout_timer: Timer, target: Option<PedId> },
    AgentDefense { scout_timer: Timer, target: Option<PedId> },
    PlayerHostile { status: PlayerHostileStatus, scout_timer: Timer, target: Option<PedId>, lost_target_ms: i32 },
    GuardArea { status: GuardAreaStatus, scout_timer: Timer, target: Option<PedId> },
}

/// 對應 C++ `BehaviourComponent`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviourComponent {
    pub kind: BehaviourComponentKind,
    pub enabled: bool,
    pub state: ComponentState,
}

impl BehaviourComponent {
    /// 對應各子類別的建構子。`PanicComponent` 建構時呼叫 `setEnabled(false)`，其餘預設啟用。
    pub fn new(kind: BehaviourComponentKind) -> BehaviourComponent {
        let enabled = !matches!(kind, BehaviourComponentKind::Panic);
        let state = match kind {
            BehaviourComponentKind::CommonAgent { health_regeneration_period } => ComponentState::CommonAgent {
                do_regenerates: false,
                health_timer: Timer::new(u32::from(health_regeneration_period)),
            },
            BehaviourComponentKind::Persuader { .. } => ComponentState::Persuader { do_use_persuadotron: false },
            BehaviourComponentKind::Persuaded => ComponentState::Persuaded {
                status: PersuadedStatus::WaitForHitAction,
                check_weapon_timer: Timer::new(1000),
            },
            BehaviourComponentKind::Panic => ComponentState::Panic {
                status: PanicStatus::Calm,
                scout_timer: Timer::new(500),
                back_from_panic: false,
                armed_ped: None,
            },
            BehaviourComponentKind::Police => {
                ComponentState::Police { status: PoliceStatus::Default, scout_timer: Timer::new(200), target: None }
            }
            BehaviourComponentKind::AgentDefense => {
                ComponentState::AgentDefense { scout_timer: Timer::new(200), target: None }
            }
            BehaviourComponentKind::PlayerHostile => ComponentState::PlayerHostile {
                status: PlayerHostileStatus::Default,
                scout_timer: Timer::new(200),
                target: None,
                lost_target_ms: 0,
            },
            BehaviourComponentKind::GuardArea => ComponentState::GuardArea {
                status: GuardAreaStatus::Default,
                scout_timer: Timer::new(200),
                target: None,
            },
        };
        BehaviourComponent { kind, enabled, state }
    }
}

/// 對應 C++ `Behaviour`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Behaviour {
    pub components: Vec<BehaviourComponent>,
    /// 行為被取出執行中，原位只剩空的佔位。
    taken: bool,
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

    /// 行為是否被取出執行中（ADR 0002 第 5 點）。
    pub fn is_taken(&self) -> bool {
        self.taken
    }
}

impl Mission {
    fn take_behaviour(&mut self, pid: PedId) -> Behaviour {
        std::mem::replace(&mut self.peds[pid.index()].behaviour, Behaviour { components: Vec::new(), taken: true })
    }

    /// 放回行為，再依序投遞取出期間排入的、給這個行人的事件。
    fn restore_behaviour(&mut self, pid: PedId, b: Behaviour, env: &mut SimEnv<'_>) {
        self.peds[pid.index()].behaviour = b;
        while let Some(i) = self.pending_behaviour_events.iter().position(|e| e.ped == pid) {
            let e = self.pending_behaviour_events.remove(i);
            self.behaviour_handle_event(e.ped, e.evt_type, e.ctxt, env);
        }
    }

    /// 對應 `Behaviour::execute`：行人死亡時不執行；依序執行啟用的元件。
    pub(crate) fn behaviour_execute(&mut self, pid: PedId, elapsed: u32, env: &mut SimEnv<'_>) {
        if self.peds[pid.index()].shootable.is_dead() {
            return;
        }
        if self.peds[pid.index()].behaviour.taken {
            log::error!(target: "Behaviour", "execute: behaviour of ped {} is already running", pid.index());
            return;
        }
        let mut b = self.take_behaviour(pid);
        for comp in b.components.iter_mut() {
            if comp.enabled {
                self.component_execute(pid, comp, elapsed, env);
            }
        }
        self.restore_behaviour(pid, b, env);
    }

    /// 對應 `Behaviour::handleBehaviourEvent`：送給每個元件（不論是否啟用）。行為被取出時排入佇列。
    pub(crate) fn behaviour_handle_event(
        &mut self,
        pid: PedId,
        evt_type: BehaviourEventType,
        ctxt: BehaviourEventCtx,
        env: &mut SimEnv<'_>,
    ) {
        if self.peds[pid.index()].behaviour.taken {
            self.pending_behaviour_events.push(BehaviourEvent { ped: pid, evt_type, ctxt });
            return;
        }
        let mut b = self.take_behaviour(pid);
        for comp in b.components.iter_mut() {
            self.component_handle_event(pid, comp, evt_type, ctxt, env);
        }
        self.restore_behaviour(pid, b, env);
    }

    /// 對應 `Behaviour::alertToEnemy(pOwner, pTarget)`：交給第一個 `PlayerHostile` 或 `GuardArea` 元件。
    /// `owner` 是這個行為的擁有者。
    pub(crate) fn behaviour_alert_to_enemy(&mut self, owner: PedId, target: PedId, env: &mut SimEnv<'_>) {
        if self.peds[owner.index()].behaviour.taken {
            // C++ 的呼叫路徑（alertNearbyAllies）不會遇到
            log::error!(target: "Behaviour", "alertToEnemy: behaviour of ped {} is running", owner.index());
            return;
        }
        let mut b = self.take_behaviour(owner);
        for comp in b.components.iter_mut() {
            match comp.kind {
                BehaviourComponentKind::PlayerHostile => {
                    self.player_hostile_alert_to_enemy(owner, target, comp, env);
                    break;
                }
                BehaviourComponentKind::GuardArea => {
                    self.guard_area_alert_to_enemy(owner, target, comp, env);
                    break;
                }
                _ => {}
            }
        }
        self.restore_behaviour(owner, b, env);
    }

    fn component_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32, env: &mut SimEnv<'_>) {
        match comp.kind {
            BehaviourComponentKind::CommonAgent { .. } => self.common_agent_execute(pid, comp, elapsed),
            BehaviourComponentKind::Persuader { persuadotron_range } => {
                self.persuader_execute(pid, comp, persuadotron_range, env)
            }
            BehaviourComponentKind::Persuaded => self.persuaded_execute(pid, comp, elapsed, env),
            BehaviourComponentKind::Panic => self.panic_execute(pid, comp, elapsed, env),
            BehaviourComponentKind::Police => self.police_execute(pid, comp, elapsed, env),
            BehaviourComponentKind::AgentDefense => self.agent_defense_execute(pid, comp, elapsed, env),
            BehaviourComponentKind::PlayerHostile => self.player_hostile_execute(pid, comp, elapsed, env),
            BehaviourComponentKind::GuardArea => self.guard_area_execute(pid, comp, elapsed, env),
        }
    }

    fn component_handle_event(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        evt_type: BehaviourEventType,
        ctxt: BehaviourEventCtx,
        env: &mut SimEnv<'_>,
    ) {
        match comp.kind {
            BehaviourComponentKind::CommonAgent { .. } => {
                if evt_type == BehaviourEventType::Hit
                    && self.peds[pid.index()].mods.has_minimum_version_of_mod(ModType::Chest, ModVersion::V2)
                    && let ComponentState::CommonAgent { do_regenerates, .. } = &mut comp.state
                {
                    *do_regenerates = true;
                }
            }
            BehaviourComponentKind::Persuader { .. } => {
                if let ComponentState::Persuader { do_use_persuadotron } = &mut comp.state {
                    match evt_type {
                        BehaviourEventType::PersuadotronActivated => *do_use_persuadotron = true,
                        BehaviourEventType::PersuadotronDeactivated => *do_use_persuadotron = false,
                        _ => {}
                    }
                }
            }
            BehaviourComponentKind::Persuaded => self.persuaded_handle_event(pid, comp, evt_type, ctxt, env),
            BehaviourComponentKind::Panic => self.panic_handle_event(pid, comp, evt_type, env),
            BehaviourComponentKind::Police => self.police_handle_event(pid, comp, evt_type, ctxt, env),
            BehaviourComponentKind::AgentDefense => {}
            BehaviourComponentKind::PlayerHostile => {
                if evt_type == BehaviourEventType::ActionEnded
                    && let ComponentState::PlayerHostile { status, .. } = &mut comp.state
                {
                    // 等待結束：看要立刻交戰還是回到預設
                    *status = PlayerHostileStatus::CheckForDefault;
                }
            }
            BehaviourComponentKind::GuardArea => {
                if evt_type == BehaviourEventType::ActionEnded
                    && let ComponentState::GuardArea { status, target, .. } = &mut comp.state
                {
                    // 武器動作結束：回去掃描
                    *target = None;
                    *status = GuardAreaStatus::Default;
                }
            }
        }
    }

    // ---- CommonAgentBehaviourComponent ----

    /// 裝了夠好的胸部改造時定期回血。
    fn common_agent_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32) {
        let ComponentState::CommonAgent { do_regenerates, health_timer } = &mut comp.state else { return };
        if *do_regenerates
            && health_timer.update(elapsed)
            && self.peds[pid.index()].shootable.increase_health(REGENERATES_HEALTH_STEP)
        {
            *do_regenerates = false;
        }
    }

    // ---- AgentDefenseBehaviourComponent ----

    fn agent_defense_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32, env: &mut SimEnv<'_>) {
        let ComponentState::AgentDefense { scout_timer, target } = &mut comp.state else { return };
        if let Some(t) = *target {
            let tp = &self.peds[t.index()];
            if !tp.shootable.is_alive() || tp.is_state(PA_SM_DYING | PA_SM_WALKING_BURNING) {
                // 目標已無法行動：停火並忘掉
                self.ped_stop_shooting(pid, env);
                *target = None;
            } else if tp.is_state(PA_SM_HIT) {
                // 目標受擊硬直中：暫停連射，不推進掃描計時器
                self.ped_stop_shooting(pid, env);
                return;
            }
        }
        if !scout_timer.update(elapsed) {
            return;
        }
        let smart = self.smart_ai;
        if smart {
            // 腎上腺素決定反應速度：越高掃描週期越短。C++ 以 int / float 計算
            let mult = self.peds[pid.index()].adrenaline().get_multiplier();
            let scan_period = f32_to_i32(BASE_SCAN_PERIOD as f32 / mult).clamp(MIN_SCAN_PERIOD, MAX_SCAN_PERIOD);
            scout_timer.reset_with_max(scan_period as u32);
        } else if !self.peds[pid.index()].is_armed() {
            // 原版行為：不自動掏槍，已持槍才還擊
            return;
        }
        let range = f32_to_i32(BASE_DEFENSE_RANGE as f32 * self.peds[pid.index()].perception().get_multiplier());
        match self.find_nearest_armed_hostile(pid, range) {
            Some(hostile) => {
                // 聰明模式：還沒掏槍就拿出傷害最高的武器
                if smart && !self.peds[pid.index()].is_armed() {
                    self.select_best_defensive_weapon(pid, env);
                    if !self.peds[pid.index()].is_armed() {
                        return;
                    }
                }
                let target_pos = WorldPoint::from_tile_point(self.peds[hostile.index()].base.position());
                if !self.peds[pid.index()].is_using_weapon() {
                    let hb = self.peds[hostile.index()].base.clone();
                    self.peds[pid.index()].base.set_direction_toward_object(&hb);
                    self.ped_add_action_shoot_at(pid, &target_pos);
                } else {
                    self.ped_update_shooting_target(pid, &target_pos);
                }
                if let ComponentState::AgentDefense { target, .. } = &mut comp.state {
                    *target = Some(hostile);
                }
            }
            None => {
                self.ped_stop_shooting(pid, env);
                if let ComponentState::AgentDefense { target, .. } = &mut comp.state {
                    *target = None;
                }
            }
        }
    }

    /// `selectBestDefensiveWeapon`：選每發傷害最高、有彈藥的射擊武器；沒有時用預設的選法。
    fn select_best_defensive_weapon(&mut self, pid: PedId, env: &mut SimEnv<'_>) {
        let mut best: Option<WeaponId> = None;
        let mut best_dmg = -1;
        for &w in &self.peds[pid.index()].weapons {
            let wi = &self.weapons[w.index()];
            if wi.can_shoot() && wi.ammo_remaining() > 0 {
                let dmg = wi.get_class().damage_per_shot();
                if dmg > best_dmg {
                    best_dmg = dmg;
                    best = Some(w);
                }
            }
        }
        match best {
            Some(w) => self.ped_select_weapon(pid, w, env),
            None => self.ped_select_shooting_weapon_with_ammo(pid, env),
        }
    }

    /// `findNearestArmedHostile`：依索引找第一個在範圍內、看得到、持槍且不是友方的行人。
    /// 警察不在 `armedPedsVec_` 內，所以走訪全部行人。
    fn find_nearest_armed_hostile(&self, pid: PedId, range: i32) -> Option<PedId> {
        let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
        for (i, other) in self.peds.iter().enumerate() {
            if !other.shootable.is_alive() || !other.is_armed() {
                continue;
            }
            // 已在倒下或燃燒中
            if other.is_state(PA_SM_DYING | PA_SM_WALKING_BURNING) {
                continue;
            }
            // 不射友方：我方幹員與被說服者
            if other.is_our_agent() || other.is_persuaded() {
                continue;
            }
            if !self.peds[pid.index()].base.is_close_to_object(&other.base, range) {
                continue;
            }
            // 只在視線清楚時射擊，checkBlockedByTile 是 3D 射線，樓板會擋住跨層射擊
            let mut target_pos_w = WorldPoint::from_tile_point(other.base.position());
            if self.check_blocked_by_tile(&ped_pos_w, &mut target_pos_w, false, f64::from(range), None) == 1 {
                return Some(PedId(i as u16));
            }
        }
        None
    }

    // ---- PersuaderBehaviourComponent ----

    /// 選取說服器時，說服範圍內所有能說服的非我方行人（直接 `insertHitAction`，不發 `Hit` 行為事件，同 C++）。
    fn persuader_execute(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        persuadotron_range: i32,
        env: &mut SimEnv<'_>,
    ) {
        let ComponentState::Persuader { do_use_persuadotron } = comp.state else { return };
        if !do_use_persuadotron {
            return;
        }
        // 略過我方幹員
        for i in self.squad.size()..self.peds.len() {
            let other = PedId(i as u16);
            if self.ped_can_persuade(pid, other, persuadotron_range) {
                let dmg = DamageToInflict {
                    dtype: DamageType::Persuasion,
                    d_owner: Some(ObjRef::Ped(pid)),
                    ..Default::default()
                };
                self.ped_insert_hit_action(other, &dmg, env);
            }
        }
    }

    // ---- PersuadedBehaviourComponent ----

    fn persuaded_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32, env: &mut SimEnv<'_>) {
        let ComponentState::Persuaded { status, check_weapon_timer } = &mut comp.state else { return };
        if *status == PersuadedStatus::Initializing {
            self.ped_destroy_all_actions(pid, true);
            let Some(owner) = self.peds[pid.index()].owner() else {
                // C++ 以空指標建立 FollowAction
                log::error!(target: "PersuadedBehaviourComponent", "persuaded ped {} has no owner", pid.index());
                return;
            };
            // 跟隨主人成為新的預設動作
            let follow = self.peds[pid.index()].actions.alloc(MovementAction::follow(owner));
            self.ped_add_to_default_actions(pid, follow);
            let reset = self.peds[pid.index()].actions.alloc(MovementAction::reset_scripted(ActionSource::Default));
            self.ped_add_to_default_actions(pid, reset);
            self.ped_add_movement_action(pid, Some(follow), false, env);
            *status = PersuadedStatus::Follow;
        } else if *status == PersuadedStatus::LookForWeapon
            && check_weapon_timer.update(elapsed)
            && let Some(w) = self.find_weapon_with_ammo(pid)
        {
            // 找到武器：以替代動作走過去撿
            *status = PersuadedStatus::TakeWeapon;
            if self.peds[pid.index()].alt_action.is_none() {
                let head = self.ped_create_action_pickup(pid, w);
                let p = &mut self.peds[pid.index()];
                let pick = p.actions[head].next.expect("createActionPickup 建立兩個動作");
                // 撿起後通知行為，才知道可以選取
                p.actions[pick].warn_behaviour = true;
                // 撿完自動回去跟隨主人
                let reset = p.actions.alloc(MovementAction::reset_scripted(ActionSource::Default));
                p.actions.link(pick, Some(reset));
                self.ped_add_to_alt_actions(pid, head);
            } else {
                // 只換武器
                self.change_target_weapon_in_alt_actions(w, pid);
            }
            self.ped_set_current_action_with_source(pid, ActionSource::Alt, env);
        }
    }

    fn persuaded_handle_event(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        evt_type: BehaviourEventType,
        ctxt: BehaviourEventCtx,
        env: &mut SimEnv<'_>,
    ) {
        let ComponentState::Persuaded { status, .. } = &mut comp.state else { return };
        let owner = self.peds[pid.index()].owner();
        match evt_type {
            BehaviourEventType::WeaponOut => {
                // 掏槍的是主人：選武器，沒有武器就去找
                if ctxt.ped().is_some() && ctxt.ped() == owner {
                    if self.peds[pid.index()].num_weapons() > 0 {
                        self.ped_select_weapon_at(pid, 0, env);
                    } else {
                        *status = PersuadedStatus::LookForWeapon;
                    }
                }
            }
            BehaviourEventType::WeaponCleared => {
                // 收槍的是主人：收起武器或停止找武器
                if ctxt.ped().is_some()
                    && ctxt.ped() == owner
                    && self.ped_deselect_weapon(pid, env).is_none()
                    && *status == PersuadedStatus::LookForWeapon
                {
                    *status = PersuadedStatus::Follow;
                }
            }
            BehaviourEventType::ActionEnded => {
                if *status == PersuadedStatus::WaitForHitAction {
                    *status = PersuadedStatus::Initializing;
                } else {
                    match ctxt {
                        BehaviourEventCtx::ActionType(ActionType::PickUp) => {
                            if owner.is_some_and(|o| self.peds[o.index()].is_armed()) {
                                self.ped_select_weapon_at(pid, 0, env);
                            }
                            // 拿到武器，回到正常
                            *status = PersuadedStatus::Follow;
                        }
                        BehaviourEventCtx::ActionType(ActionType::Drop) => {
                            // 武器丟了，再找一把
                            *status = PersuadedStatus::LookForWeapon;
                        }
                        BehaviourEventCtx::ActionType(_) => {}
                        _ => log::error!(target: "PersuadedBehaviourComponent", "ActionEnded without action type"),
                    }
                }
            }
            BehaviourEventType::EnterVehicle => {
                let BehaviourEventCtx::Vehicle(vehicle) = ctxt else {
                    log::error!(target: "PersuadedBehaviourComponent", "EnterVehicle without vehicle");
                    return;
                };
                let a = self.ped_create_action_enter_vehicle(pid, vehicle);
                self.ped_add_movement_action(pid, Some(a), false, env);
                *status = PersuadedStatus::Follow;
            }
            _ => {}
        }
    }

    /// `findWeaponWithAmmo`：地上沒有主人、有彈藥的射擊武器中，路徑最短（小於 500）的那把。
    fn find_weapon_with_ammo(&self, pid: PedId) -> Option<WeaponId> {
        let mut found = None;
        let mut current_distance = MAX_RANGE_FOR_SEARCHING_WEAPON;
        for &w in &self.weapons_on_ground {
            let wi = &self.weapons[w.index()];
            if !wi.has_owner() && wi.can_shoot() && wi.ammo_remaining() > 0 {
                let mut length = 0.0;
                if self.get_path_length_between(pid, ObjRef::Weapon(w), MAX_RANGE_FOR_SEARCHING_WEAPON, &mut length)
                    == 0
                    && current_distance > length
                {
                    found = Some(w);
                    current_distance = length;
                }
            }
        }
        found
    }

    /// `changeTargetWeaponInAltActions`：替代動作鏈中的走路與撿武器動作改成新的武器。
    fn change_target_weapon_in_alt_actions(&mut self, w: WeaponId, pid: PedId) {
        let pos = *self.weapons[w.index()].base.position();
        let p = &mut self.peds[pid.index()];
        for a in p.actions.chain(p.alt_action) {
            let act = &mut p.actions[a];
            match (&mut act.kind, act.action_type) {
                (MovementActionKind::Walk { dest_loc_t }, ActionType::Walk) => *dest_loc_t = pos,
                (MovementActionKind::PickupWeapon { weapon }, ActionType::PickUp) => *weapon = w,
                (_, ActionType::Walk) => {
                    log::error!(target: "PersuadedBehaviourComponent", "alt walk action of ped {} is not a WalkAction", pid.index())
                }
                _ => {}
            }
        }
    }

    // ---- PanicComponent ----

    fn panic_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32, env: &mut SimEnv<'_>) {
        let ComponentState::Panic { status, scout_timer, back_from_panic, armed_ped } = &mut comp.state else { return };
        if *status == PanicStatus::Calm && scout_timer.update(elapsed) {
            // 威脅已死：立刻冷靜
            if let Some(a) = *armed_ped
                && !self.peds[a.index()].shootable.is_alive()
            {
                *armed_ped = None;
                *back_from_panic = false;
                self.peds[pid.index()].set_in_panic(false);
                self.ped_set_current_action_with_source(pid, ActionSource::Default, env);
                *status = PanicStatus::Calm;
                return;
            }
            *armed_ped = self.find_nearby_armed_ped(pid);
            if let Some(a) = *armed_ped {
                self.panic_run_away(pid, a, env);
                self.peds[pid.index()].set_in_panic(true);
                *status = PanicStatus::InPanic;
            } else if *back_from_panic {
                *back_from_panic = false;
                self.peds[pid.index()].set_in_panic(false);
                self.ped_set_current_action_with_source(pid, ActionSource::Default, env);
                *status = PanicStatus::Calm;
            }
        }
    }

    fn panic_handle_event(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        evt_type: BehaviourEventType,
        env: &mut SimEnv<'_>,
    ) {
        if self.peds[pid.index()].is_immuned_to_panic() {
            return;
        }
        let enabled = &mut comp.enabled;
        let ComponentState::Panic { status, scout_timer, back_from_panic, armed_ped } = &mut comp.state else { return };
        match evt_type {
            BehaviourEventType::WeaponOut => {
                // 有人掏槍：啟動恐慌元件
                if !*enabled {
                    *enabled = true;
                    *status = PanicStatus::Calm;
                }
            }
            BehaviourEventType::WeaponCleared => {
                if self.num_armed_peds() == 0 {
                    *enabled = false;
                    self.peds[pid.index()].set_in_panic(false);
                    if !self.peds[pid.index()].is_current_action_from_source(ActionSource::Default) {
                        self.ped_set_current_action_with_source(pid, ActionSource::Default, env);
                        *status = PanicStatus::Calm;
                    }
                }
            }
            BehaviourEventType::ActionEnded => {
                let far = armed_ped.is_some_and(|a| {
                    !self.peds[pid.index()].base.is_close_to_object(&self.peds[a.index()].base, PANIC_SCOUT_DISTANCE)
                });
                if far {
                    // 離持槍者夠遠，停止恐慌；下次立刻檢查附近有沒有其他威脅
                    *armed_ped = None;
                    self.peds[pid.index()].set_in_panic(false);
                    *status = PanicStatus::Calm;
                    scout_timer.set_to_max();
                    *back_from_panic = true;
                } else {
                    // 仍在威脅範圍內：下次計時到時重新評估
                    *status = PanicStatus::Calm;
                }
            }
            _ => {}
        }
    }

    /// `findNearbyArmedPed`：依 `armedPedsVec_` 的順序找第一個在偵察距離內的持槍者。
    fn find_nearby_armed_ped(&self, pid: PedId) -> Option<PedId> {
        self.armed_peds
            .iter()
            .copied()
            .find(|o| self.peds[pid.index()].base.is_close_to_object(&self.peds[o.index()].base, PANIC_SCOUT_DISTANCE))
    }

    /// `runAway`：往持槍者的反方向走一段（距離依感知調整），走完重設替代動作。
    fn panic_run_away(&mut self, pid: PedId, armed: PedId, env: &mut SimEnv<'_>) {
        let this_loc_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
        let other_loc_w = WorldPoint::from_tile_point(self.peds[armed.index()].base.position());
        self.peds[pid.index()].base.set_direction_xy(this_loc_w.x - other_loc_w.x, this_loc_w.y - other_loc_w.y);
        let escape_distance =
            f32_to_i32(PANIC_BASE_DISTANCE_TO_RUN as f32 * self.peds[pid.index()].perception().get_multiplier());
        if self.peds[pid.index()].alt_action.is_none() {
            let mut a = MovementAction::walk_to_direction_for(escape_distance);
            a.warn_behaviour = true;
            let p = &mut self.peds[pid.index()];
            let a = p.actions.alloc(a);
            self.ped_add_to_alt_actions(pid, a);
            let r = self.peds[pid.index()].actions.alloc(MovementAction::reset_scripted(ActionSource::Alt));
            self.ped_add_to_alt_actions(pid, r);
        }
        self.ped_set_current_action_with_source(pid, ActionSource::Alt, env);
    }

    // ---- PoliceBehaviourComponent ----

    fn police_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32, env: &mut SimEnv<'_>) {
        let ComponentState::Police { status, scout_timer, target } = &mut comp.state else { return };
        // 射擊中持續追蹤目標位置：連射時移動動作鏈被暫停，FireWeaponAction 做不到
        if *status == PoliceStatus::FollowAndShootTarget
            && let Some(t) = *target
            && self.peds[t.index()].shootable.is_alive()
            && self.peds[pid.index()].is_using_weapon()
        {
            let target_pos_w = WorldPoint::from_tile_point(self.peds[t.index()].base.position());
            self.ped_update_shooting_target(pid, &target_pos_w);
            let tb = self.peds[t.index()].base.clone();
            self.peds[pid.index()].base.set_direction_toward_object(&tb);
        }
        if *status == PoliceStatus::Alert && scout_timer.update(elapsed) {
            self.police_find_and_engage_new_target(pid, comp, env);
        } else if *status == PoliceStatus::CheckReengageOrDefault {
            // 附近還有敵人嗎
            let found = self.police_find_and_engage_new_target(pid, comp, env);
            if !found && !self.peds[pid.index()].is_current_action_from_source(ActionSource::Default) {
                // 沒人了，回去巡邏
                self.ped_deselect_weapon(pid, env);
                self.ped_set_current_action_with_source(pid, ActionSource::Default, env);
                let s = if self.num_armed_peds() != 0 { PoliceStatus::Alert } else { PoliceStatus::Default };
                if let ComponentState::Police { status, .. } = &mut comp.state {
                    *status = s;
                }
            }
        }
    }

    fn police_handle_event(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        evt_type: BehaviourEventType,
        ctxt: BehaviourEventCtx,
        env: &mut SimEnv<'_>,
    ) {
        let ComponentState::Police { status, target, .. } = &mut comp.state else { return };
        match evt_type {
            BehaviourEventType::EjectedFromVehicle => self.police_handle_ejection_from_vehicle(pid, comp, ctxt, env),
            BehaviourEventType::WeaponOut => {
                // 有人掏槍，警察進入警戒
                if *status == PoliceStatus::Default && !self.peds[pid.index()].is_in_vehicle() {
                    *status = PoliceStatus::Alert;
                }
            }
            BehaviourEventType::WeaponCleared => {
                // 目標收槍了
                if *status == PoliceStatus::FollowAndShootTarget && target.is_some() && ctxt.ped() == *target {
                    *status = PoliceStatus::PendingEndFollow;
                    self.ped_stop_shooting(pid, env);
                    // 等一下再找下一個目標或回到預設行為
                    let mut wait = MovementAction::wait(WaitType::Weapon, POLICE_PENDING_TIME);
                    wait.warn_behaviour = true;
                    let w = self.peds[pid.index()].actions.alloc(wait);
                    self.ped_add_movement_action(pid, Some(w), false, env);
                } else if *status == PoliceStatus::Alert {
                    *status = PoliceStatus::CheckReengageOrDefault;
                }
            }
            BehaviourEventType::ActionEnded => match ctxt {
                // 等待結束：看要立刻交戰還是回去巡邏
                BehaviourEventCtx::ActionType(ActionType::Wait) => *status = PoliceStatus::CheckReengageOrDefault,
                BehaviourEventCtx::ActionType(_) => *status = PoliceStatus::Alert,
                _ => log::error!(target: "PoliceBehaviourComponent", "ActionEnded without action type"),
            },
            _ => {}
        }
    }

    /// `handleEjectionFromVehicle`：被逐出車外，先走開一小段再開槍，之後的預設動作是往前走。
    /// C++ 沒有任何地方發出 `kBehvEvtEjectedFromVehicle`。
    fn police_handle_ejection_from_vehicle(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        ctxt: BehaviourEventCtx,
        env: &mut SimEnv<'_>,
    ) {
        self.ped_destroy_all_actions(pid, true);
        self.ped_add_to_default_actions_walk_to_direction(pid);
        match ctxt.ped() {
            Some(shooter) => {
                let sb = self.peds[shooter.index()].base.clone();
                self.peds[pid.index()].base.set_direction_toward_object(&sb);
            }
            // C++ 解參考空指標
            None => log::error!(target: "PoliceBehaviourComponent", "ejected without shooter"),
        }
        // 先離開車子，免得射擊被車子擋住
        let mut out = MovementAction::walk_to_direction_for(20);
        out.warn_behaviour = true;
        let a = self.peds[pid.index()].actions.alloc(out);
        self.ped_add_movement_action(pid, Some(a), true, env);
        if let ComponentState::Police { status, .. } = &mut comp.state {
            *status = PoliceStatus::OutOfVehicle;
        }
    }

    fn police_find_and_engage_new_target(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        env: &mut SimEnv<'_>,
    ) -> bool {
        let armed = self.find_armed_ped_not_police(pid);
        if let Some(a) = armed {
            if let ComponentState::Police { status, target, .. } = &mut comp.state {
                *target = Some(a);
                *status = PoliceStatus::FollowAndShootTarget;
            }
            self.follow_and_shoot_target(pid, a, env);
        }
        armed.is_some()
    }

    /// `findArmedPedNotPolice`
    fn find_armed_ped_not_police(&self, pid: PedId) -> Option<PedId> {
        self.armed_peds.iter().copied().find(|&o| {
            o != pid
                && self.peds[o.index()].ped_type() != PedType::Police
                && self.peds[pid.index()].base.is_close_to_object(&self.peds[o.index()].base, POLICE_SCOUT_DISTANCE)
        })
    }

    /// 警察與 `PlayerHostile` 共用的 `followAndShootTarget` 動作部分：第一次建立「警告、靠近、開火、重設」的替代動作鏈，
    /// 之後只更新鏈上動作的目標，然後切換到替代動作。
    fn follow_and_shoot_target(&mut self, pid: PedId, armed: PedId, env: &mut SimEnv<'_>) {
        if self.peds[pid.index()].alt_action.is_none() {
            for a in [
                MovementAction::wait_before_shooting(armed),
                MovementAction::follow_to_shoot(armed),
                MovementAction::fire_weapon(armed),
                MovementAction::reset_scripted(ActionSource::Alt),
            ] {
                let id = self.peds[pid.index()].actions.alloc(a);
                self.ped_add_to_alt_actions(pid, id);
            }
        } else {
            let p = &mut self.peds[pid.index()];
            for a in p.actions.chain(p.alt_action) {
                match &mut p.actions[a].kind {
                    MovementActionKind::WaitBeforeShooting { target, .. }
                    | MovementActionKind::FollowToShoot { target, .. }
                    | MovementActionKind::FireWeapon { target, .. } => *target = armed,
                    _ => {}
                }
            }
        }
        self.ped_set_current_action_with_source(pid, ActionSource::Alt, env);
    }

    // ---- PlayerHostileBehaviourComponent ----

    fn player_hostile_execute(
        &mut self,
        pid: PedId,
        comp: &mut BehaviourComponent,
        elapsed: u32,
        env: &mut SimEnv<'_>,
    ) {
        let ComponentState::PlayerHostile { status, scout_timer, target, lost_target_ms } = &mut comp.state else {
            return;
        };
        match *status {
            PlayerHostileStatus::Default => {
                if !scout_timer.update(elapsed) {
                    return;
                }
                // 智力閘門：智力低的敵人可能沒有掃描
                if self.peds[pid.index()].intelligence().get_multiplier() < 0.6_f32 {
                    return;
                }
                // 持續掃描威脅，含視線檢查
                if let Some(armed) = self.find_visible_player_agent(pid) {
                    *status = PlayerHostileStatus::FollowAndShoot;
                    *target = Some(armed);
                    self.follow_and_shoot_target(pid, armed, env);
                    self.alert_nearby_allies(pid, armed, env);
                }
            }
            PlayerHostileStatus::FollowAndShoot => {
                let mut lost_by_time = false;
                // 跟丟就放棄是聰明模式的行為；原版模式會一直追
                if self.smart_ai
                    && let Some(t) = *target
                    && !self.peds[t.index()].shootable.is_dead()
                {
                    if self.is_target_visible(pid, t) {
                        *lost_target_ms = 0;
                    } else {
                        // C++ int += uint32_t
                        *lost_target_ms = lost_target_ms.wrapping_add(elapsed as i32);
                        lost_by_time = *lost_target_ms >= GIVE_UP_PURSUIT_MS;
                    }
                }
                let target_gone = target.is_none_or(|t| self.peds[t.index()].shootable.is_dead());
                if target_gone || lost_by_time {
                    *status = PlayerHostileStatus::PendingEndFollow;
                    *target = None;
                    *lost_target_ms = 0;
                    self.ped_stop_shooting(pid, env);
                    let mut wait = MovementAction::wait(WaitType::Weapon, 0);
                    wait.warn_behaviour = true;
                    let w = self.peds[pid.index()].actions.alloc(wait);
                    self.ped_add_movement_action(pid, Some(w), false, env);
                } else if self.peds[pid.index()].is_using_weapon() {
                    // 射擊中持續追蹤目標位置
                    let t = target.expect("上面已檢查目標存在");
                    let target_pos_w = WorldPoint::from_tile_point(self.peds[t.index()].base.position());
                    self.ped_update_shooting_target(pid, &target_pos_w);
                    let tb = self.peds[t.index()].base.clone();
                    self.peds[pid.index()].base.set_direction_toward_object(&tb);
                }
            }
            PlayerHostileStatus::CheckForDefault => {
                // 附近還有敵人嗎
                if let Some(armed) = self.find_visible_player_agent(pid) {
                    *status = PlayerHostileStatus::FollowAndShoot;
                    *target = Some(armed);
                    self.follow_and_shoot_target(pid, armed, env);
                } else {
                    self.ped_deselect_weapon(pid, env);
                    self.ped_set_current_action_with_source(pid, ActionSource::Default, env);
                    if let ComponentState::PlayerHostile { status, .. } = &mut comp.state {
                        *status = PlayerHostileStatus::Default;
                    }
                }
            }
            PlayerHostileStatus::PendingEndFollow => {}
        }
    }

    /// `PlayerHostileBehaviourComponent::alertToEnemy`：盟友通報時跳過警告直接交戰。
    fn player_hostile_alert_to_enemy(
        &mut self,
        owner: PedId,
        target: PedId,
        comp: &mut BehaviourComponent,
        env: &mut SimEnv<'_>,
    ) {
        let ComponentState::PlayerHostile { status, target: t, .. } = &mut comp.state else { return };
        if *status != PlayerHostileStatus::Default {
            return;
        }
        *t = Some(target);
        self.follow_and_shoot_target(owner, target, env);
        if let ComponentState::PlayerHostile { status, .. } = &mut comp.state {
            *status = PlayerHostileStatus::FollowAndShoot;
        }
    }

    /// `alertNearbyAllies`：通知範圍內同陣營的其他行人交戰。
    fn alert_nearby_allies(&mut self, pid: PedId, target: PedId, env: &mut SimEnv<'_>) {
        for i in 0..self.peds.len() {
            let other = PedId(i as u16);
            if !self.peds[i].shootable.is_alive() || other == pid {
                continue;
            }
            if !self.ped_is_friend_with(pid, other) {
                continue;
            }
            if !self.peds[pid.index()].base.is_close_to_object(&self.peds[i].base, ALLY_ALERT_RANGE) {
                continue;
            }
            self.behaviour_alert_to_enemy(other, target, env);
        }
    }

    /// `computeDetectionRange`（`PlayerHostile` 與 `GuardArea` 相同）：武器射程兩倍（上限 3584），再乘感知倍率。
    fn compute_detection_range(&self, pid: PedId) -> i32 {
        let p = &self.peds[pid.index()];
        let mut base_range = MAX_INTEL_RANGE;
        if let Some(w) = p.selected_weapon {
            // 射程越長，偵測距離越遠
            base_range = MAX_INTEL_RANGE.min(self.weapons[w.index()].range().wrapping_mul(2));
        }
        f32_to_i32(base_range as f32 * p.perception().get_multiplier())
    }

    /// `findVisiblePlayerAgent`（與 `GuardArea::findVisibleEnemy` 相同）：小隊中第一個在偵測距離內且看得到的活著的幹員。
    /// C++ 以 `size()` 為上限走訪欄位，前面有空欄位時後面的幹員看不到，照搬。
    fn find_visible_player_agent(&self, pid: PedId) -> Option<PedId> {
        let detection_range = self.compute_detection_range(pid);
        let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
        for i in 0..self.squad.size() {
            let Some(agent) = self.squad.member(i) else { continue };
            let a = &self.peds[agent.index()];
            if !a.shootable.is_alive() {
                continue;
            }
            if !self.peds[pid.index()].base.is_close_to_object(&a.base, detection_range) {
                continue;
            }
            // 視線檢查
            let mut target_pos_w = WorldPoint::from_tile_point(a.base.position());
            if self.check_blocked_by_tile(&ped_pos_w, &mut target_pos_w, false, f64::from(detection_range), None) == 1 {
                return Some(agent);
            }
        }
        None
    }

    /// `isTargetVisible`
    fn is_target_visible(&self, pid: PedId, target: PedId) -> bool {
        let t = &self.peds[target.index()];
        if !t.shootable.is_alive() {
            return false;
        }
        let detection_range = self.compute_detection_range(pid);
        if !self.peds[pid.index()].base.is_close_to_object(&t.base, detection_range) {
            return false;
        }
        let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
        let mut target_pos_w = WorldPoint::from_tile_point(t.base.position());
        self.check_blocked_by_tile(&ped_pos_w, &mut target_pos_w, false, f64::from(detection_range), None) == 1
    }

    // ---- GuardAreaBehaviourComponent ----

    fn guard_area_execute(&mut self, pid: PedId, comp: &mut BehaviourComponent, elapsed: u32, env: &mut SimEnv<'_>) {
        let ComponentState::GuardArea { status, scout_timer, target } = &mut comp.state else { return };
        match *status {
            GuardAreaStatus::Default => {
                if !scout_timer.update(elapsed) {
                    return;
                }
                // 智力閘門（原版：get_person_intelligence() > 0）
                if self.peds[pid.index()].intelligence().get_multiplier() < 0.6_f32 {
                    return;
                }
                if let Some(enemy) = self.find_visible_player_agent(pid) {
                    *target = Some(enemy);
                    *status = GuardAreaStatus::Shooting;
                    // 守衛留在原地射擊，不用 FollowToShootAction
                    let target_loc_w = WorldPoint::from_tile_point(self.peds[enemy.index()].base.position());
                    let eb = self.peds[enemy.index()].base.clone();
                    self.peds[pid.index()].base.set_direction_toward_object(&eb);
                    self.ped_add_action_shoot_at(pid, &target_loc_w);
                }
            }
            GuardAreaStatus::Shooting => {
                let Some(t) = target.filter(|t| !self.peds[t.index()].shootable.is_dead()) else {
                    // 目標倒下：稍停再掃描
                    self.ped_stop_shooting(pid, env);
                    if let ComponentState::GuardArea { status, target, .. } = &mut comp.state {
                        *target = None;
                        *status = GuardAreaStatus::PendingRescan;
                    }
                    return;
                };
                // 目標是否仍在範圍內且看得到
                let range = self.compute_detection_range(pid);
                let ped_pos_w = WorldPoint::from_tile_point(self.peds[pid.index()].base.position());
                let mut target_pos_w = WorldPoint::from_tile_point(self.peds[t.index()].base.position());
                let lost = !self.peds[pid.index()].base.is_close_to_object(&self.peds[t.index()].base, range)
                    || self.check_blocked_by_tile(&ped_pos_w, &mut target_pos_w, false, f64::from(range), None) != 1;
                let tb = self.peds[t.index()].base.clone();
                if lost {
                    // 跟丟了
                    self.ped_stop_shooting(pid, env);
                    if let ComponentState::GuardArea { status, target, .. } = &mut comp.state {
                        *target = None;
                        *status = GuardAreaStatus::Default;
                    }
                } else if self.peds[pid.index()].is_using_weapon() {
                    // 還在射擊：追蹤目標位置
                    self.peds[pid.index()].base.set_direction_toward_object(&tb);
                    self.ped_update_shooting_target(pid, &target_pos_w);
                } else {
                    // 武器動作結束（單發打完或裝填完畢）：再開一槍，維持連續射擊
                    self.peds[pid.index()].base.set_direction_toward_object(&tb);
                    self.ped_add_action_shoot_at(pid, &target_pos_w);
                }
            }
            GuardAreaStatus::PendingRescan => {
                // 稍停之後回去掃描
                if scout_timer.update(elapsed) {
                    *status = GuardAreaStatus::Default;
                }
            }
        }
    }

    /// `GuardAreaBehaviourComponent::alertToEnemy`
    fn guard_area_alert_to_enemy(
        &mut self,
        owner: PedId,
        target: PedId,
        comp: &mut BehaviourComponent,
        _env: &mut SimEnv<'_>,
    ) {
        let ComponentState::GuardArea { status, target: t, .. } = &mut comp.state else { return };
        if *status != GuardAreaStatus::Default {
            return;
        }
        *t = Some(target);
        *status = GuardAreaStatus::Shooting;
        let target_loc_w = WorldPoint::from_tile_point(self.peds[target.index()].base.position());
        let tb = self.peds[target.index()].base.clone();
        self.peds[owner.index()].base.set_direction_toward_object(&tb);
        self.ped_add_action_shoot_at(owner, &target_loc_w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_initialise_state_like_cpp() {
        let c = BehaviourComponent::new(BehaviourComponentKind::CommonAgent { health_regeneration_period: 4000 });
        assert_eq!(c.state, ComponentState::CommonAgent { do_regenerates: false, health_timer: Timer::new(4000) });
        let p = BehaviourComponent::new(BehaviourComponentKind::Panic);
        assert!(!p.enabled);
        assert!(matches!(
            p.state,
            ComponentState::Panic { status: PanicStatus::Calm, back_from_panic: false, armed_ped: None, .. }
        ));
        let s = BehaviourComponent::new(BehaviourComponentKind::Persuaded);
        assert!(s.enabled);
        assert!(matches!(s.state, ComponentState::Persuaded { status: PersuadedStatus::WaitForHitAction, .. }));
        let mut b = Behaviour::default();
        b.add_component(c);
        b.replace_all_components_by(s.clone());
        assert_eq!(b.components, vec![s]);
        assert!(!b.is_taken());
    }

    /// 行為取出期間送來的事件依序排入佇列，放回後依序投遞。
    #[test]
    fn events_for_taken_behaviour_are_queued_in_order() {
        use crate::model::id_counters::IdCounters;
        use crate::model::ped::PedInstance;
        use crate::model::test_support::{tiny_anim_mgr, tiny_mission};

        let anim = tiny_anim_mgr(16);
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let police = m.add_ped(PedInstance::new(0, PedType::Police, false, 128));
        m.ped_mut(police).shootable.set_start_health(4, true);
        m.ped_mut(police).behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::Police));
        let env = &mut SimEnv { anim_mgr: &anim, counters: &mut counters };

        let b = m.take_behaviour(police);
        assert!(m.ped(police).behaviour().is_taken());
        let src = BehaviourEventCtx::Ped(PedId(7));
        m.behaviour_handle_event(police, BehaviourEventType::WeaponOut, src, env);
        m.behaviour_handle_event(police, BehaviourEventType::WeaponCleared, src, env);
        assert_eq!(
            m.pending_behaviour_events,
            vec![
                BehaviourEvent { ped: police, evt_type: BehaviourEventType::WeaponOut, ctxt: src },
                BehaviourEvent { ped: police, evt_type: BehaviourEventType::WeaponCleared, ctxt: src },
            ]
        );
        // 執行中的行為不會再執行一次
        m.behaviour_execute(police, 1000, env);
        m.restore_behaviour(police, b, env);
        assert!(m.pending_behaviour_events.is_empty());
        assert!(!m.ped(police).behaviour().is_taken());
        // WeaponOut：Default → Alert；WeaponCleared：Alert → CheckReengageOrDefault。順序相反時會停在 Alert
        assert!(matches!(
            m.ped(police).behaviour().components[0].state,
            ComponentState::Police { status: PoliceStatus::CheckReengageOrDefault, .. }
        ));
    }
}
