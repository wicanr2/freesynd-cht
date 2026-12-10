// SPDX-License-Identifier: GPL-3.0-or-later
//! 行人動作、行為與射擊的模擬測試（合成任務，不用原版資料）。
//!
//! 前段情境避開射線檢查與移動：目標站在跟隨距離內、恐慌與守衛的掃描改由直接呼叫行為函式驅動。
//! 「需要地表的射擊與爆炸」一段先 `set_surfaces`，走地表（`mission_surfaces.rs`）的射線檢查。

use fs_utils::misc::rng::GameRng;

use crate::events::{KernelEvent, MissionStatus};
use crate::ia::actions::{ActionSource, ActionStatus, ActionType, MovementAction, MovementActionKind, UseWeaponKind};
use crate::ia::behaviour::{
    BehaviourComponent, BehaviourComponentKind, BehaviourEventCtx, BehaviourEventType, ComponentState, GuardAreaStatus,
    PanicStatus, PersuadedStatus, PlayerHostileStatus, PoliceStatus,
};
use crate::model::cpp_cast::f32_to_i32;
use crate::model::damage::{DamageToInflict, DamageType};
use crate::model::game_mod::{Mod, ModType, ModVersion};
use crate::model::id_counters::IdCounters;
use crate::model::ids::{ObjRef, PedId, WeaponId};
use crate::model::mission::{Mission, SimEnv};
use crate::model::ped::{
    AGENT_MAX_SPEED_WITH_OVERWEIGHT, OG_DM_AGENT, PA_SM_DEAD, PA_SM_HIT, PA_SM_STANDING, PA_SM_WALKING, PedInstance,
    PedType,
};
use crate::model::position::WorldPoint;
use crate::model::test_support::{test_ctx_en, tiny_anim_mgr, tiny_mission, weapon, weapons_conf};
use crate::model::weapon::{Weapon, WeaponInstance, WeaponType};

/// 一格的世界座標長度。
const TILE: i32 = 256;

fn add_ped(m: &mut Mission, ped_type: PedType, is_our: bool, group_id: u32, pos: (i32, i32, i32, i32)) -> PedId {
    let mut p = PedInstance::new(m.num_peds() as u16, ped_type, is_our, 256);
    p.set_animations(1);
    p.shootable.set_start_health(if ped_type == PedType::Agent { 16 } else { 4 }, true);
    if ped_type == PedType::Agent {
        p.obj_group_def = OG_DM_AGENT;
    }
    p.set_obj_group_id(group_id);
    p.base.set_position(pos.0, pos.1, 0, pos.2, pos.3, 0);
    m.add_ped(p)
}

/// 我方幹員，放進小隊第 `slot` 欄。
fn add_agent(m: &mut Mission, slot: usize, pos: (i32, i32, i32, i32)) -> PedId {
    let a = add_ped(m, PedType::Agent, true, 1, pos);
    m.get_squad_mut().set_member(slot, Some(a));
    a
}

fn give(m: &mut Mission, counters: &mut IdCounters, class: &std::sync::Arc<Weapon>, pid: PedId) -> WeaponId {
    let w = WeaponInstance::create_instance(class, -1, counters);
    let wid = m.add_weapon_instance(w);
    m.ped_add_weapon(pid, wid);
    m.weapon_mut(wid).set_owner(Some(pid));
    wid
}

fn set_component_state(m: &mut Mission, pid: PedId, i: usize, state: ComponentState) {
    m.ped_mut(pid).behaviour_mut().components[i].state = state;
}

fn chain_types(m: &Mission, head: Option<crate::ia::actions::ActionId>, pid: PedId) -> Vec<ActionType> {
    let p = m.ped(pid);
    p.actions().chain(head).iter().map(|a| p.actions()[*a].action_type).collect()
}

macro_rules! env {
    ($anim:expr, $counters:expr) => {
        &mut SimEnv { anim_mgr: &$anim, counters: &mut $counters }
    };
}

// ---- C++ kernel/test 的移植 ----

/// `pedtest.cpp` 的 "Ped"：狀態、無改造、超重、腿部改造的速度。
#[test]
fn pedtest_speed_with_mods_and_overweight() {
    let ctx = test_ctx_en();
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let mut p = PedInstance::new(1, PedType::Agent, true, 50);
    p.shootable.set_start_health(10, true);
    let pid = m.add_ped(p);

    m.ped_mut(pid).switch_action_state_to(PA_SM_WALKING);
    assert!(m.ped(pid).is_state(PA_SM_WALKING));

    // 沒有改造、沒有負重
    m.ped_set_speed_to_max(pid);
    assert_eq!(m.ped(pid).movable.speed(), 50);

    // 測試設定：護盾重 8、高斯槍重 15（`testcase.cpp` 的 `initWeaponConfigFile`）
    let mut conf = weapons_conf();
    conf.add("weapon.13.weight", 8);
    conf.add("weapon.2.weight", 15);
    let shield = std::sync::Arc::new(Weapon::new(WeaponType::EnergyShield, &conf, &ctx).unwrap());
    let gauss = std::sync::Arc::new(Weapon::new(WeaponType::GaussGun, &conf, &ctx).unwrap());
    let mut probe = m.clone();
    // 只超過上限：速度減半
    give(&mut probe, &mut counters, &shield, pid);
    probe.ped_set_speed_to_max(pid);
    assert_eq!(probe.ped(pid).movable.speed(), 50 / 2);
    // 超過上限兩倍以上
    give(&mut probe, &mut counters, &gauss, pid);
    probe.ped_set_speed_to_max(pid);
    assert_eq!(probe.ped(pid).movable.speed(), AGENT_MAX_SPEED_WITH_OVERWEIGHT);

    // 腿部改造。C++ 測試的 62/75/87 對應舊的倍率（1.25、1.5、1.75）；現行 modowner.h 是 1.10、1.20、1.30
    for (v, expect) in [(ModVersion::V1, 55), (ModVersion::V2, 60), (ModVersion::V3, 65)] {
        let leg = Mod::new("Leg", ModType::Legs, v, 0, "", 0, 0);
        m.ped_mut(pid).mods.add_mod(Some(&leg));
        m.ped_set_speed_to_max(pid);
        assert_eq!(m.ped(pid).movable.speed(), expect, "{v:?}");
    }
}

/// `pedactiontest.cpp` 的 "can take hit action"。
#[test]
fn pedactiontest_can_take_hit_action() {
    let mut m = tiny_mission();
    let mut p = PedInstance::new(1, PedType::Agent, true, 128);
    p.shootable.set_start_health(10, false);
    p.switch_action_state_to(PA_SM_STANDING);
    let pid = m.add_ped(p);
    // 生命值為 0
    assert!(!m.ped_can_take_action(pid, ActionType::Hit));
    m.ped_mut(pid).shootable.reset_health();
    assert!(m.ped_can_take_action(pid, ActionType::Hit));
    // 已在受擊中
    m.ped_mut(pid).switch_action_state_to(PA_SM_HIT);
    assert!(!m.ped_can_take_action(pid, ActionType::Hit));
    // 只有受擊動作會檢查
    m.ped_mut(pid).shootable.reset_health();
    assert!(!m.ped_can_take_action(pid, ActionType::Walk));
}

// ---- 受擊與死亡 ----

#[test]
fn bullet_kills_last_agent_and_mission_fails() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    m.mtsurfaces = vec![0; (m.mmax_m_xy * m.mmax_z) as usize];
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let guard = add_ped(&mut m, PedType::Guard, false, 2, (2, 1, 128, 128));
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), agent);
    let uzi = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Uzi), agent);
    m.ped_mut(agent).shootable.set_health(3);

    // 同群組的攻擊者不造成傷害
    let mut friendly = DamageToInflict {
        dtype: DamageType::Bullet,
        dvalue: 5,
        d_owner: Some(ObjRef::Ped(agent)),
        ..Default::default()
    };
    friendly.d_owner = Some(ObjRef::Ped(PedId(agent.0)));
    let mut same_group = m.clone();
    let other_agent = add_ped(&mut same_group, PedType::Agent, false, 1, (0, 0, 0, 0));
    friendly.d_owner = Some(ObjRef::Ped(other_agent));
    same_group.ped_handle_hit(agent, &mut friendly, env!(anim, counters));
    assert_eq!(same_group.ped(agent).current_action(), None);

    let origin = WorldPoint::from_tile_point(m.ped(guard).base.position());
    let mut d = DamageToInflict {
        dtype: DamageType::Bullet,
        dvalue: 5,
        d_owner: Some(ObjRef::Ped(guard)),
        origin_loc_w: origin,
        ..Default::default()
    };
    m.ped_handle_hit(agent, &mut d, env!(anim, counters));
    let hit = m.ped(agent).current_action().expect("插入受擊動作");
    assert_eq!(m.ped(agent).actions()[hit].action_type, ActionType::Hit);
    // 受擊中不能再受擊
    m.handle_tick(125, 125, env!(anim, counters));
    assert!(m.ped(agent).is_state(PA_SM_HIT));
    assert!(!m.ped_can_take_action(agent, ActionType::Hit));

    for _ in 0..10 {
        if m.ped(agent).current_action().is_none() {
            break;
        }
        m.handle_tick(125, 125, env!(anim, counters));
    }
    let p = m.ped(agent);
    assert!(p.shootable.is_dead());
    assert!(p.is_state(PA_SM_DEAD));
    assert_eq!((p.current_action(), p.default_action(), p.alt_action()), (None, None, None));
    // 全隊陣亡：先結束任務，再通知幹員死亡
    assert_eq!(
        m.events,
        vec![KernelEvent::MissionEnded { status: MissionStatus::Failed }, KernelEvent::AgentDied { ped: agent }]
    );
    assert_eq!(m.status, MissionStatus::Failed);
    // 子彈打死時武器散落在腳下，每把兩次 rand() % 256
    assert!(m.ped(agent).weapons().is_empty());
    assert_eq!(m.weapons_on_ground(), &[pistol, uzi]);
    let mut r = GameRng::with_seed(1);
    for w in [pistol, uzi] {
        let pos = *m.weapon(w).base.position();
        assert_eq!((pos.tx, pos.ty, pos.ox, pos.oy), (1, 1, r.rand() % 256, r.rand() % 256));
        assert_eq!(m.weapon(w).owner(), None);
    }
    assert_eq!(m.rng.rand(), r.rand());
}

/// 修正的 C++ bug：選著射擊武器開槍自盡（FallDead）時，死亡處理掉落武器、取消選取會改播站姿。
/// 先做死亡處理再播死亡動畫，倒地後停在死亡動畫。
#[test]
fn suicide_with_selected_gun_ends_on_dying_animation() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    m.mtsurfaces = vec![0; (m.mmax_m_xy * m.mmax_z) as usize];
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), agent);
    m.ped_select_weapon(agent, pistol, env!(anim, counters));
    assert_eq!(m.ped(agent).selected_weapon(), Some(pistol));

    m.ped_commit_suicide(agent, env!(anim, counters));
    for _ in 0..4 {
        m.handle_tick(125, 125, env!(anim, counters));
        if m.ped(agent).current_action().is_none() {
            break;
        }
    }
    let p = m.ped(agent);
    assert!(p.is_state(PA_SM_DEAD));
    assert!(p.weapons().is_empty());
    let mut dying = p.clone();
    dying.play_dying_animation(&anim);
    let mut standing = p.clone();
    standing.play_stand_or_walk_animation(&anim, &[]);
    assert_ne!(
        dying.base.animation_player().current_animation_id(),
        standing.base.animation_player().current_animation_id()
    );
    assert_eq!(p.base.animation_player().current_animation_id(), dying.base.animation_player().current_animation_id());
}

/// 修正的 C++ bug：任務已結束時，最後一位幹員死亡不再結束一次任務，統計不重複累加。
#[test]
fn last_agent_death_after_mission_ended_does_not_end_it_again() {
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    m.mtsurfaces = vec![0; (m.mmax_m_xy * m.mmax_z) as usize];
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let civilian = add_ped(&mut m, PedType::Civilian, false, 3, (3, 3, 128, 128));
    m.ped_mut(civilian).shootable.set_health(0);
    m.ped_mut(agent).shootable.set_health(0);

    let mut running = m.clone();
    // checkObjectives 已判定失敗：結束一次，平民算一次
    m.end_with_status(MissionStatus::Failed);
    assert_eq!(m.stats().civil_killed(), 1);
    m.events.clear();

    let suicide = DamageToInflict {
        dtype: DamageType::Bullet,
        dvalue: 16,
        d_owner: Some(ObjRef::Ped(agent)),
        ..Default::default()
    };
    for mission in [&mut m, &mut running] {
        mission.ped_handle_death(agent, &suicide, env!(anim, counters));
    }
    assert_eq!(m.events, vec![KernelEvent::AgentDied { ped: agent }]);
    assert_eq!(m.stats().civil_killed(), 1);
    // 任務進行中時照常結束任務
    assert_eq!(
        running.events,
        vec![KernelEvent::MissionEnded { status: MissionStatus::Failed }, KernelEvent::AgentDied { ped: agent }]
    );
    assert_eq!(running.stats().civil_killed(), 1);
}

#[test]
fn take_damage_and_regeneration_follow_chest_mod() {
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let d = DamageToInflict { dtype: DamageType::Bullet, dvalue: 10, ..Default::default() };
    let mut cases = vec![(None, 10)];
    cases.extend([(Some(ModVersion::V1), 9), (Some(ModVersion::V2), 7), (Some(ModVersion::V3), 6)]);
    for (v, expect) in cases {
        let mut probe = m.clone();
        if let Some(v) = v {
            probe.ped_mut(agent).mods.add_mod(Some(&Mod::new("Chest", ModType::Chest, v, 0, "", 0, 0)));
        }
        assert!(!probe.ped_take_damage(agent, &d));
        assert_eq!(probe.ped(agent).shootable.health(), 16 - expect, "{v:?}");
        // 減傷後至少 1 點
        let small = DamageToInflict { dvalue: 1, ..d };
        let before = probe.ped(agent).shootable.health();
        probe.ped_take_damage(agent, &small);
        assert_eq!(probe.ped(agent).shootable.health(), before - 1);
    }

    // V2 以上的胸部改造：受擊後每個回血週期回 1 點，回滿就停
    m.ped_mut(agent).mods.add_mod(Some(&Mod::new("Chest", ModType::Chest, ModVersion::V2, 0, "", 0, 0)));
    m.ped_mut(agent).behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::CommonAgent {
        health_regeneration_period: 100,
    }));
    m.ped_mut(agent).shootable.set_health(13);
    m.behaviour_execute(agent, 101, env!(anim, counters));
    assert_eq!(m.ped(agent).shootable.health(), 13);
    m.ped_handle_behaviour_event(agent, BehaviourEventType::Hit, BehaviourEventCtx::None, env!(anim, counters));
    for expect in [14, 15, 16, 16] {
        m.behaviour_execute(agent, 101, env!(anim, counters));
        assert_eq!(m.ped(agent).shootable.health(), expect);
    }
    assert!(matches!(
        m.ped(agent).behaviour().components[0].state,
        ComponentState::CommonAgent { do_regenerates: false, .. }
    ));
}

// ---- 說服 ----

#[test]
fn persuadotron_converts_nearby_civilian() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 100, 128));
    let civ = add_ped(&mut m, PedType::Civilian, false, 3, (1, 1, 180, 128));
    let far = add_ped(&mut m, PedType::Civilian, false, 3, (3, 2, 128, 128));
    m.ped_mut(agent)
        .behaviour_mut()
        .add_component(BehaviourComponent::new(BehaviourComponentKind::Persuader { persuadotron_range: 256 }));
    for c in [civ, far] {
        m.ped_mut(c).behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::Panic));
    }
    let persuadotron = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Persuadatron), agent);
    m.ped_select_weapon(agent, persuadotron, env!(anim, counters));
    assert!(matches!(
        m.ped(agent).behaviour().components[0].state,
        ComponentState::Persuader { do_use_persuadotron: true }
    ));
    // 說服器不是射擊武器
    assert!(m.events.is_empty());

    for _ in 0..3 {
        m.handle_tick(125, 125, env!(anim, counters));
    }
    let c = m.ped(civ);
    assert!(c.is_persuaded());
    assert_eq!(c.owner(), Some(agent));
    assert_eq!(c.obj_group_id(), m.ped(agent).obj_group_id());
    assert!(c.is_immuned_to_panic());
    assert_eq!(m.sounds, vec![fs_engine::sound::sound::InGameSample::Persuade]);
    assert_eq!(m.ped(agent).persuaded_set().iter().copied().collect::<Vec<_>>(), vec![civ]);
    assert_eq!(m.ped(agent).total_persuasion_points, 1);
    // 行為換成被說服者：跟隨主人成為預設動作
    let comps = &m.ped(civ).behaviour().components;
    assert_eq!(comps.len(), 1);
    assert!(matches!(comps[0].state, ComponentState::Persuaded { status: PersuadedStatus::Follow, .. }));
    assert_eq!(chain_types(&m, m.ped(civ).default_action(), civ), vec![ActionType::Follow, ActionType::Reset]);
    assert_eq!(m.ped(civ).current_action(), m.ped(civ).default_action());
    // 目標在跟隨距離內：站著不動
    assert!(m.ped(civ).is_state(PA_SM_STANDING));
    // 範圍外的行人不受影響
    assert!(!m.ped(far).is_persuaded());

    // 主人掏槍：被說服者沒有武器，開始找武器
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), agent);
    m.ped_select_weapon(agent, pistol, env!(anim, counters));
    assert!(matches!(
        m.ped(civ).behaviour().components[0].state,
        ComponentState::Persuaded { status: PersuadedStatus::LookForWeapon, .. }
    ));
    // 主人收槍：停止找武器
    m.ped_deselect_weapon(agent, env!(anim, counters));
    assert!(matches!(
        m.ped(civ).behaviour().components[0].state,
        ComponentState::Persuaded { status: PersuadedStatus::Follow, .. }
    ));

    // 主人死亡：被說服者交給下一位活著的幹員
    let agent2 = add_agent(&mut m, 1, (1, 1, 60, 60));
    m.ped_mut(agent).shootable.set_health(0);
    m.ped_update_persuaded_relations(agent);
    assert_eq!(m.ped(civ).owner(), Some(agent2));
    assert!(m.ped(agent).persuaded_set().is_empty());
    assert_eq!(m.ped(agent2).persuaded_set().len(), 1);
    let follow = m.ped(civ).default_action().unwrap();
    assert!(matches!(m.ped(civ).actions()[follow].kind, MovementActionKind::Follow { target, .. } if target == agent2));
}

#[test]
fn persuasion_points_depend_on_brain_mod_and_target() {
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let p = m.ped(agent);
    assert_eq!(
        [PedType::Civilian, PedType::Guard, PedType::Police, PedType::Agent]
            .map(|t| p.get_required_points_to_persuade(t)),
        [0, 4, 8, 32]
    );
    for (v, expect) in
        [(ModVersion::V1, [0, 2, 4, 16]), (ModVersion::V2, [0, 1, 3, 11]), (ModVersion::V3, [0, 1, 2, 8])]
    {
        m.ped_mut(agent).mods.add_mod(Some(&Mod::new("Brain", ModType::Brain, v, 0, "", 0, 0)));
        let p = m.ped(agent);
        assert_eq!(
            [PedType::Civilian, PedType::Guard, PedType::Police, PedType::Agent]
                .map(|t| p.get_required_points_to_persuade(t)),
            expect
        );
    }
    // 累積的說服點數：守衛 3、警察 4、幹員 32、其他 1。腦部 V3 時守衛要 1 點、警察要 2 點，一般人不用點數
    let civ = add_ped(&mut m, PedType::Civilian, false, 3, (1, 1, 130, 128));
    let guard = add_ped(&mut m, PedType::Guard, false, 2, (1, 1, 140, 128));
    let police = add_ped(&mut m, PedType::Police, false, 4, (1, 1, 150, 128));
    assert!(m.ped_can_persuade(agent, civ, 256));
    assert!(!m.ped_can_persuade(agent, guard, 256));
    m.ped_add_persuaded(agent, civ);
    assert_eq!(m.ped(agent).total_persuasion_points, 1);
    assert!(m.ped_can_persuade(agent, guard, 256));
    assert!(!m.ped_can_persuade(agent, police, 256));
    m.ped_add_persuaded(agent, guard);
    assert_eq!(m.ped(agent).total_persuasion_points, 4);
    assert!(m.ped_can_persuade(agent, police, 256));
    // 範圍外
    assert!(!m.ped_can_persuade(agent, police, 10));
    // 受擊中的行人不能說服
    let hit = m
        .ped_mut(police)
        .actions_mut()
        .alloc(MovementAction::hit(crate::ia::actions::HitKind::Recoil, &DamageToInflict::default()));
    m.ped_mut(police).current_action = Some(hit);
    assert!(!m.ped_can_persuade(agent, police, 256));
}

// ---- 撿起與丟下武器 ----

#[test]
fn pick_up_then_drop_time_bomb() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let bomb = WeaponInstance::create_instance(&weapon(&ctx, WeaponType::TimeBomb), -1, &mut counters);
    let bomb = m.add_weapon_instance(bomb);
    let pos = *m.ped(agent).base.position();
    m.weapon_mut(bomb).base.set_position_tp(&pos);
    m.add_weapon_to_ground(bomb, &anim);

    let pick = m.ped_mut(agent).actions_mut().alloc(MovementAction::pickup_weapon(bomb));
    m.ped_add_movement_action(agent, Some(pick), false, env!(anim, counters));
    m.ped_animate(agent, 125, env!(anim, counters));
    // 先播撿起的動畫
    assert!(m.ped(agent).we_pickup_weapon());
    assert_eq!(m.weapon(bomb).owner(), None);
    m.ped_animate(agent, 125, env!(anim, counters));
    assert_eq!(m.ped(agent).weapons(), &[bomb]);
    assert_eq!(m.weapon(bomb).owner(), Some(agent));
    assert!(m.weapons_on_ground().is_empty());
    assert!(!m.ped(agent).we_pickup_weapon());
    assert_eq!(m.ped(agent).current_action(), None);

    // 位置不同時撿不起來
    let mut other = m.clone();
    let w2 = WeaponInstance::create_instance(&weapon(&ctx, WeaponType::Pistol), -1, &mut counters);
    let w2 = other.add_weapon_instance(w2);
    other.weapon_mut(w2).base.set_position(3, 2, 0, 0, 0, 0);
    other.add_weapon_to_ground(w2, &anim);
    let a = other.ped_mut(agent).actions_mut().alloc(MovementAction::pickup_weapon(w2));
    other.ped_add_movement_action(agent, Some(a), false, env!(anim, counters));
    other.ped_animate(agent, 125, env!(anim, counters));
    assert_eq!(other.weapon(w2).owner(), None);
    assert_eq!(other.ped(agent).current_action(), None);

    // 丟下時限炸彈就是啟動它
    m.ped_add_action_putdown(agent, 0, false, env!(anim, counters));
    m.ped_animate(agent, 125, env!(anim, counters));
    assert_eq!(m.ped(agent).weapons(), &[bomb]);
    m.ped_animate(agent, 125, env!(anim, counters));
    assert!(m.ped(agent).weapons().is_empty());
    assert_eq!(m.weapons_on_ground(), &[bomb]);
    assert_eq!(m.weapon(bomb).owner(), None);
    assert!(m.weapon(bomb).is_activated());
    assert!(m.weapon(bomb).base.is_drawable());
    assert_eq!(m.weapon(bomb).base.position(), m.ped(agent).base.position());
}

// ---- 武器的射程、醫療包與護盾 ----

#[test]
fn aimed_point_is_clipped_to_weapon_range() {
    let ctx = test_ctx_en();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 0, 0));
    let origin = WorldPoint::from_tile_point(m.ped(agent).base.position());
    for wt in [
        WeaponType::Pistol,
        WeaponType::Shotgun,
        WeaponType::Uzi,
        WeaponType::Minigun,
        WeaponType::Flamer,
        WeaponType::LongRange,
        WeaponType::Laser,
        WeaponType::GaussGun,
    ] {
        let class = weapon(&ctx, wt);
        let r = class.range();
        // 3-4-5 三角形：(3k, 4k) 的距離是 5k
        let mut aimed = WorldPoint::new(origin.x + 3 * r, origin.y + 4 * r, origin.z);
        m.ped_adjust_aimed_pt_with_range_and_accuracy(agent, &class, &mut aimed);
        assert_eq!(
            (aimed.x - origin.x, aimed.y - origin.y),
            (f32_to_i32(0.6 * r as f32), f32_to_i32(0.8 * r as f32)),
            "{wt:?}"
        );
        // 射程內不變
        let mut near = WorldPoint::new(origin.x + r / 2, origin.y, origin.z);
        m.ped_adjust_aimed_pt_with_range_and_accuracy(agent, &class, &mut near);
        assert_eq!(near.x, origin.x + r / 2);
    }
    // 瞄準點在最高層以上時不調整
    let class = weapon(&ctx, WeaponType::Pistol);
    let mut high = WorldPoint::new(origin.x + 100 * TILE, origin.y, (m.mmax_z - 1) * 128 + 1);
    let before = high;
    m.ped_adjust_aimed_pt_with_range_and_accuracy(agent, &class, &mut high);
    assert_eq!(high, before);
}

#[test]
fn medikit_heals_then_restores_previous_weapon() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), agent);
    let medikit = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::MediKit), agent);
    m.ped_select_weapon(agent, pistol, env!(anim, counters));
    assert_eq!(m.armed_peds, vec![agent]);
    // 滿血時不能選醫療包
    m.ped_select_weapon(agent, medikit, env!(anim, counters));
    assert_eq!(m.ped(agent).selected_weapon(), Some(pistol));

    m.ped_mut(agent).shootable.set_health(5);
    m.ped_select_weapon(agent, medikit, env!(anim, counters));
    assert_eq!(m.ped(agent).selected_weapon(), Some(medikit));
    assert_eq!(m.ped(agent).selected_weapon_before_medikit, Some(pistol));
    assert!(m.armed_peds.is_empty());
    m.events.clear();

    m.ped_animate(agent, 100, env!(anim, counters));
    assert_eq!(m.ped(agent).shootable.health(), 16);
    assert_eq!(m.weapon(medikit).ammo_remaining(), 0);
    assert_eq!(m.ped_use_weapon_action_status(agent), Some(ActionStatus::WaitForTime));
    // 等待時間 = 反應時間 + 醫療包的裝填時間
    let wait = m.ped(agent).get_time_between_shoots(m.weapon(medikit));
    let mut elapsed = 100;
    while m.ped_use_weapon_action_status(agent).is_some() {
        assert!(elapsed <= wait + 100);
        m.ped_animate(agent, 100, env!(anim, counters));
        elapsed += 100;
    }
    assert!(elapsed >= wait);
    // 用完的醫療包取消選取，換回先前的武器
    assert_eq!(m.ped(agent).selected_weapon(), Some(pistol));
    assert_eq!(m.ped(agent).selected_weapon_before_medikit, None);
    assert_eq!(m.events, vec![KernelEvent::ShootingWeaponSelected { ped: agent, is_selected: true }]);
    assert_eq!(m.armed_peds, vec![agent]);
}

#[test]
fn energy_shield_lasts_until_ammo_is_used() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let shield = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::EnergyShield), agent);
    let ammo = m.weapon(shield).ammo_remaining();
    let time_for_shot = m.weapon(shield).get_class().time_for_shot();
    m.ped_select_weapon(agent, shield, env!(anim, counters));
    m.ped_animate(agent, 100, env!(anim, counters));
    assert!(m.ped(agent).is_energy_shield_activated());
    // 啟動那一下不耗彈藥
    assert_eq!(m.weapon(shield).ammo_remaining(), ammo);

    let mut ticks = 0;
    while m.ped(agent).is_energy_shield_activated() {
        m.ped_animate(agent, 500, env!(anim, counters));
        ticks += 1;
        assert!(ticks < 1000);
    }
    // 每 timeForShot 毫秒耗一發
    let total = ticks * 500;
    assert!(total >= ammo * time_for_shot as i32 - 500 && total <= ammo * time_for_shot as i32 + 500, "{total}");
    assert_eq!(m.weapon(shield).ammo_remaining(), 0);
    assert_eq!(m.ped_use_weapon_action_status(agent), None);
    assert_eq!(m.ped(agent).selected_weapon(), None);

    // 停用武器時關閉護盾
    let shield2 = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::EnergyShield), agent);
    m.ped_select_weapon(agent, shield2, env!(anim, counters));
    m.ped_animate(agent, 100, env!(anim, counters));
    assert!(m.ped(agent).is_energy_shield_activated());
    m.ped_stop_using_weapon(agent, env!(anim, counters));
    assert!(!m.ped(agent).is_energy_shield_activated());
    assert_eq!(m.ped_use_weapon_action_status(agent), Some(ActionStatus::Succeeded));
}

// ---- 警察 ----

#[test]
fn police_warns_armed_agent_once_before_engaging() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 100, 128));
    // 距離 72，小於 FollowToShootAction 的近身距離 128：不會走路，也不檢查射線
    let police = add_ped(&mut m, PedType::Police, false, 4, (1, 1, 172, 128));
    m.ped_mut(police).behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::Police));
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), agent);
    let police_pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), police);

    m.ped_select_weapon(agent, pistol, env!(anim, counters));
    assert_eq!(m.events, vec![KernelEvent::ShootingWeaponSelected { ped: agent, is_selected: true }]);
    assert_eq!(m.armed_peds, vec![agent]);
    assert!(matches!(
        m.ped(police).behaviour().components[0].state,
        ComponentState::Police { status: PoliceStatus::Alert, .. }
    ));
    m.events.clear();

    // 警告前等 2000 毫秒（計時器超過上限才觸發）：每 tick 250 毫秒，第 9 個 tick 發出
    for _ in 0..8 {
        m.handle_tick(250, 250, env!(anim, counters));
    }
    assert!(m.events.is_empty());
    assert_eq!(m.ped(police).selected_weapon(), Some(police_pistol));
    assert!(matches!(
        m.ped(police).behaviour().components[0].state,
        ComponentState::Police { status: PoliceStatus::FollowAndShootTarget, target: Some(t), .. } if t == agent
    ));
    assert_eq!(
        chain_types(&m, m.ped(police).alt_action(), police),
        vec![ActionType::WaitShoot, ActionType::FollowToShoot, ActionType::Fire, ActionType::Reset]
    );
    m.handle_tick(250, 250, env!(anim, counters));
    assert_eq!(m.events, vec![KernelEvent::PoliceWarningEmitted]);
    for _ in 0..4 {
        m.handle_tick(250, 250, env!(anim, counters));
    }
    assert_eq!(m.events, vec![KernelEvent::PoliceWarningEmitted]);
    // 太近：往反方向退
    let cur = m.ped(police).current_action().unwrap();
    assert_eq!(m.ped(police).actions()[cur].action_type, ActionType::FollowToShoot);
    assert!(m.ped(police).is_state(PA_SM_WALKING));
    // 警察掏槍不算持槍者
    assert_eq!(m.armed_peds, vec![agent]);
}

// ---- 恐慌 ----

#[test]
fn panic_runs_away_from_armed_ped_and_calms_down() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 100, 128));
    let civ = add_ped(&mut m, PedType::Civilian, false, 3, (2, 1, 100, 128));
    m.ped_mut(civ).behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::Panic));
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), agent);

    m.ped_select_weapon(agent, pistol, env!(anim, counters));
    assert!(m.ped(civ).behaviour().components[0].enabled);

    // 恐慌的偵察週期 500 毫秒。這裡只執行行為，不執行動作鏈（走路要尋路）
    m.behaviour_execute(civ, 400, env!(anim, counters));
    assert!(!m.ped(civ).is_in_panic());
    m.behaviour_execute(civ, 200, env!(anim, counters));
    assert!(m.ped(civ).is_in_panic());
    assert!(
        matches!(m.ped(civ).behaviour().components[0].state, ComponentState::Panic { status: PanicStatus::InPanic, armed_ped: Some(a), .. } if a == agent)
    );
    // 往持槍者的反方向跑（+x 方向是 64）
    assert_eq!(m.ped(civ).base.direction(), 64);
    let walk = m.ped(civ).current_action().unwrap();
    assert_eq!(m.ped(civ).alt_action(), Some(walk));
    let esc = f32_to_i32(800.0 * m.ped(civ).perception().get_multiplier());
    assert!(
        matches!(m.ped(civ).actions()[walk].kind, MovementActionKind::WalkToDirection { max_distance_to_walk, .. } if max_distance_to_walk == esc)
    );
    assert!(m.ped(civ).actions()[walk].warn_behaviour);
    assert_eq!(chain_types(&m, Some(walk), civ), vec![ActionType::Walk, ActionType::Reset]);

    // 跑完時已離開持槍者 1500 以外：停止恐慌
    m.ped_mut(agent).base.set_position(20, 1, 0, 0, 0, 0);
    m.ped_mut(civ).actions_mut()[walk].status = ActionStatus::Succeeded;
    m.ped_execute_action(civ, 0, env!(anim, counters));
    assert!(!m.ped(civ).is_in_panic());
    assert!(matches!(
        m.ped(civ).behaviour().components[0].state,
        ComponentState::Panic { status: PanicStatus::Calm, armed_ped: None, back_from_panic: true, .. }
    ));
    // 替代動作鏈尾的重設動作讓走路重新開始
    assert_eq!(m.ped(civ).current_action(), Some(walk));
    assert_eq!(m.ped(civ).actions()[walk].status, ActionStatus::NotStarted);

    // 偵察計時器設成上限：下一次立刻檢查，附近沒有威脅就回到預設動作
    m.behaviour_execute(civ, 1, env!(anim, counters));
    assert!(matches!(m.ped(civ).behaviour().components[0].state, ComponentState::Panic { back_from_panic: false, .. }));
    let cur = m.ped(civ).current_action().unwrap();
    assert!(matches!(
        m.ped(civ).actions()[cur].kind,
        MovementActionKind::ResetScripted { source_to_reset: ActionSource::Default }
    ));

    // 沒有人持槍時停用恐慌元件
    m.ped_deselect_weapon(agent, env!(anim, counters));
    assert!(m.armed_peds.is_empty());
    assert!(!m.ped(civ).behaviour().components[0].enabled);
}

// ---- 守衛區域 ----

#[test]
fn guard_area_shoots_alerted_target_then_rescans() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
    let guard = add_ped(&mut m, PedType::Guard, false, 2, (2, 2, 128, 128));
    m.ped_mut(guard).behaviour_mut().add_component(BehaviourComponent::new(BehaviourComponentKind::GuardArea));
    let pistol = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), guard);
    m.ped_select_weapon(guard, pistol, env!(anim, counters));

    m.behaviour_alert_to_enemy(guard, agent, env!(anim, counters));
    assert!(matches!(
        m.ped(guard).behaviour().components[0].state,
        ComponentState::GuardArea { status: GuardAreaStatus::Shooting, target: Some(t), .. } if t == agent
    ));
    // 原地射擊：瞄準目標的位置（在射程內，不調整）
    let target_w = WorldPoint::from_tile_point(m.ped(agent).base.position());
    let u = m.ped(guard).use_weapon_action.clone().expect("射擊動作");
    assert_eq!(u.weapon, pistol);
    assert!(matches!(u.kind, UseWeaponKind::Shoot { aimed_at, .. } if aimed_at == target_w));
    // 已在射擊中時不重複通報
    m.behaviour_alert_to_enemy(guard, agent, env!(anim, counters));
    assert_eq!(m.ped(guard).use_weapon_action.as_ref(), Some(&u));

    // 目標倒下：停火、稍停再掃描
    m.ped_mut(agent).shootable.set_health(0);
    m.behaviour_execute(guard, 100, env!(anim, counters));
    assert!(matches!(
        m.ped(guard).behaviour().components[0].state,
        ComponentState::GuardArea { status: GuardAreaStatus::PendingRescan, target: None, .. }
    ));
    m.behaviour_execute(guard, 250, env!(anim, counters));
    assert!(matches!(
        m.ped(guard).behaviour().components[0].state,
        ComponentState::GuardArea { status: GuardAreaStatus::Default, .. }
    ));

    // 武器動作結束的事件也讓守衛回去掃描
    set_component_state(
        &mut m,
        guard,
        0,
        ComponentState::GuardArea {
            status: GuardAreaStatus::Shooting,
            scout_timer: fs_utils::misc::timer::Timer::new(200),
            target: Some(agent),
        },
    );
    m.ped_handle_behaviour_event(
        guard,
        BehaviourEventType::ActionEnded,
        BehaviourEventCtx::ActionType(ActionType::Wait),
        env!(anim, counters),
    );
    assert!(matches!(
        m.ped(guard).behaviour().components[0].state,
        ComponentState::GuardArea { status: GuardAreaStatus::Default, target: None, .. }
    ));
}

// ---- 行為事件的延後投遞 ----

/// H 的 `PlayerHostile` 收槍時，被說服者 P 跟著收槍並廣播 `WeaponCleared`，其中一個收件者是行為正在執行的 H。
/// 這個事件排入 `pending_behaviour_events`，H 的行為放回後才投遞（C++ 是當下處理）。
#[test]
fn behaviour_event_to_running_behaviour_is_delivered_after_restore() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let h = add_ped(&mut m, PedType::Guard, false, 2, (1, 1, 128, 128));
    let p = add_ped(&mut m, PedType::Civilian, false, 3, (1, 1, 160, 128));
    for kind in [BehaviourComponentKind::PlayerHostile, BehaviourComponentKind::Police] {
        m.ped_mut(h).behaviour_mut().add_component(BehaviourComponent::new(kind));
    }
    let hw = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), h);
    let pw = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), p);
    m.ped_handle_persuaded_by(p, h);
    set_component_state(
        &mut m,
        p,
        0,
        ComponentState::Persuaded {
            status: PersuadedStatus::Follow,
            check_weapon_timer: fs_utils::misc::timer::Timer::new(1000),
        },
    );
    m.ped_select_weapon(h, hw, env!(anim, counters));
    // 主人掏槍，被說服者跟著選武器
    assert_eq!(m.ped(p).selected_weapon(), Some(pw));
    assert_eq!(m.armed_peds, vec![h, p]);
    set_component_state(
        &mut m,
        h,
        0,
        ComponentState::PlayerHostile {
            status: PlayerHostileStatus::CheckForDefault,
            scout_timer: fs_utils::misc::timer::Timer::new(200),
            target: None,
            lost_target_ms: 0,
        },
    );
    set_component_state(
        &mut m,
        h,
        1,
        ComponentState::Police {
            status: PoliceStatus::Alert,
            scout_timer: fs_utils::misc::timer::Timer::new(200),
            target: None,
        },
    );
    m.events.clear();

    // 小隊是空的：找不到幹員，收槍並回到預設動作
    m.behaviour_execute(h, 100, env!(anim, counters));
    assert_eq!(m.ped(h).selected_weapon(), None);
    assert_eq!(m.ped(p).selected_weapon(), None);
    assert!(m.armed_peds.is_empty());
    assert_eq!(
        m.events,
        vec![
            KernelEvent::ShootingWeaponSelected { ped: h, is_selected: false },
            KernelEvent::ShootingWeaponSelected { ped: p, is_selected: false },
        ]
    );
    let comps = &m.ped(h).behaviour().components;
    assert!(matches!(comps[0].state, ComponentState::PlayerHostile { status: PlayerHostileStatus::Default, .. }));
    // 警察元件在 H 的行為放回後才收到 P 的 WeaponCleared（C++ 在 PlayerHostile 執行中就收到，同一輪接著執行
    // CheckReengageOrDefault，最後回到 Default）
    assert!(matches!(comps[1].state, ComponentState::Police { status: PoliceStatus::CheckReengageOrDefault, .. }));
    assert!(m.pending_behaviour_events.is_empty());
}

// ---- 被說服者的空槍 ----

#[test]
fn persuaded_drops_empty_weapon_and_looks_for_another() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    let agent = add_agent(&mut m, 0, (1, 1, 100, 128));
    let p = add_ped(&mut m, PedType::Civilian, false, 3, (1, 1, 160, 128));
    m.ped_handle_persuaded_by(p, agent);
    set_component_state(
        &mut m,
        p,
        0,
        ComponentState::Persuaded {
            status: PersuadedStatus::Initializing,
            check_weapon_timer: fs_utils::misc::timer::Timer::new(1000),
        },
    );
    // 初始化：跟隨主人
    m.ped_animate(p, 125, env!(anim, counters));
    let follow = m.ped(p).current_action().unwrap();
    assert_eq!(m.ped(p).actions()[follow].action_type, ActionType::Follow);
    assert_eq!(m.ped(p).actions()[follow].status, ActionStatus::Running);

    let w = give(&mut m, &mut counters, &weapon(&ctx, WeaponType::Pistol), p);
    m.ped_select_weapon(p, w, env!(anim, counters));
    m.weapon_mut(w).ammo_remaining = 0;
    m.ped_handle_selected_weapon_has_no_ammo(p, env!(anim, counters));
    // 丟武器的動作插在跟隨之前，跟隨被暫停
    let drop = m.ped(p).current_action().unwrap();
    assert_eq!(chain_types(&m, Some(drop), p), vec![ActionType::Drop, ActionType::Follow, ActionType::Reset]);
    assert!(m.ped(p).actions()[drop].warn_behaviour);
    assert!(m.ped(p).actions()[follow].is_suspended());

    // 播完放下的動畫後丟下武器，通知行為去找另一把，再恢復跟隨
    for _ in 0..2 {
        m.ped_animate(p, 125, env!(anim, counters));
    }
    assert!(m.ped(p).weapons().is_empty());
    assert_eq!(m.weapons_on_ground(), &[w]);
    assert!(matches!(
        m.ped(p).behaviour().components[0].state,
        ComponentState::Persuaded { status: PersuadedStatus::LookForWeapon, .. }
    ));
    assert_eq!(m.ped(p).current_action(), Some(follow));
    assert_eq!(m.ped(p).actions()[follow].status, ActionStatus::Running);
    // 地上那把沒有彈藥：找武器時不算（不會呼叫尋路）
    for _ in 0..10 {
        m.ped_animate(p, 125, env!(anim, counters));
    }
    assert!(matches!(
        m.ped(p).behaviour().components[0].state,
        ComponentState::Persuaded { status: PersuadedStatus::LookForWeapon, .. }
    ));
}

// ---- 需要地表的射擊與爆炸 ----

/// 每種射擊武器打中旁邊的行人：彈藥依每發用量減少、目標插入受擊動作、統計射擊與命中。
///
/// 兩個設定照原版的實際情況：
///
/// - 行人尺寸 32×32×256，同 C++ `PedManager::initPed`（`mgr/pedmanager.cpp`）的 `setSize(32, 32, 256)`。
///   `add_ped` 沿用 `MapObject` 的預設尺寸 1×1×2，霰彈槍的 6 顆彈丸經 `diffuseImpact` 散開（散布角 45 度），
///   在 256 的距離上會偏離瞄準點數十個單位，碰不到 1×1×2 的方塊；其他武器每發只有 1 顆、不散布，才打得中。
/// - 瞄準點是目標位置加半個高度，同 `GameplayMenu::getAimedAt` 對準物件時的算法。瞄準腳底時彈丸有一半往地面偏，
///   C++ 對拍（`rust/oracle/kernel-scenarios.txt` 的 `m03-shotgun-feet`、`m03-shotgun-aim`）在相鄰 256 的距離上，
///   瞄準腳底 12 發有 4 發整發落空，瞄準半高 12 發全中，Rust 的兩條軌跡與 C++ 逐 tick 一致。
#[test]
fn instant_impact_weapons_hit_target_and_use_ammo() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    for wt in [
        WeaponType::Pistol,
        WeaponType::Shotgun,
        WeaponType::Uzi,
        WeaponType::Minigun,
        WeaponType::LongRange,
        WeaponType::Laser,
    ] {
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        m.set_surfaces();
        let agent = add_agent(&mut m, 0, (1, 1, 128, 128));
        let target = add_ped(&mut m, PedType::Guard, false, 2, (2, 1, 128, 128));
        for p in [agent, target] {
            m.ped_mut(p).base.set_size(32, 32, 256);
        }
        let w = give(&mut m, &mut counters, &weapon(&ctx, wt), agent);
        m.ped_select_weapon(agent, w, env!(anim, counters));
        let ammo = m.weapon(w).ammo_remaining();
        let mut aimed = WorldPoint::from_tile_point(m.ped(target).base.position());
        aimed.z += m.ped(target).base.size_z() >> 1;
        let added = m.ped_add_action_shoot_at(agent, &aimed);
        assert_ne!(added, crate::ia::actions::SHOOT_ACTION_NOT_ADDED, "{wt:?}");
        m.ped_animate(agent, 10, env!(anim, counters));
        assert_eq!(m.weapon(w).ammo_remaining(), (ammo - m.weapon(w).get_class().ammo_per_shot()).max(0), "{wt:?}");
        assert!(m.ped(target).current_action().is_some(), "{wt:?}");
        assert_eq!(m.stats().nb_of_shots(), 1, "{wt:?}");
        assert_eq!(m.stats().nb_of_hits(), 1, "{wt:?}");
    }
}

/// 時限炸彈爆炸：`rangeDmg` 內的行人受擊，範圍外的不受影響；ExplosionBig 音效。
#[test]
fn time_bomb_explosion_hits_peds_within_damage_range() {
    let ctx = test_ctx_en();
    let anim = tiny_anim_mgr(2048);
    let mut counters = IdCounters::default();
    let mut m = tiny_mission();
    m.set_surfaces();
    let class = weapon(&ctx, WeaponType::TimeBomb);
    let range = class.range_dmg();
    let near = add_ped(&mut m, PedType::Civilian, false, 3, (1, 1, 128, 128));
    let far = add_ped(&mut m, PedType::Civilian, false, 3, (3, 2, 255, 255));
    let bomb = WeaponInstance::create_instance(&class, -1, &mut counters);
    let bomb = m.add_weapon_instance(bomb);
    m.weapon_mut(bomb).base.set_position(1, 1, 0, 0, 128, 0);
    m.add_weapon_to_ground(bomb, &anim);
    assert!(!m.ped(far).base.is_close_to(&WorldPoint::from_tile_point(m.weapon(bomb).base.position()), range));
    let mut d = DamageToInflict { dtype: DamageType::Explosion, ..Default::default() };
    m.weapon_handle_hit(bomb, &mut d, env!(anim, counters));
    assert!(m.ped(near).current_action().is_some());
    assert!(m.ped(far).current_action().is_none());
    assert!(m.sounds.contains(&fs_engine::sound::sound::InGameSample::ExplosionBig));
    assert!(m.weapon(bomb).shootable.is_dead());
}
