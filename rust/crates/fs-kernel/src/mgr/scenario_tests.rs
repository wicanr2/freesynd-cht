// SPDX-License-Identifier: GPL-3.0-or-later
//! 四個 Manager 的對拍情境。
//!
//! 同一組操作在 C++ 參考版（commit 6f34330，freesynd-build 映像，GCC 14）與 Rust 各跑一次，比較每一步的輸出文字
//! 與四段存檔位元組的長度和 FNV-1a 64 雜湊。資料只用 FreeSynd 自有的 `ref/weapons.dat`、`ref/research.dat`、
//! 英文語言檔，不含原版遊戲資料。
//!
//! 情境順序（與參考程式 `partManagers` 一致）：
//!
//! 1. 重設四個 Manager，存檔 S0。
//! 2. 研究：送入已知武器加成、啟動雷射研究、推進 30 步（途中切換到改造研究）。
//! 3. 開放更多武器與改造、設定幹員（改造、武器、停用、死亡、小隊、`destroyAgentSlot`、`createAgent`），存檔 S1。
//! 4. 重設後讀入 S1，再存檔 S2（C++ 讀檔不會把新建的幹員放回冷凍艙，見 `agent_manager` 說明）。
//! 5. 讀檔後的研究繼續推進到第 160 步，途中多項研究完成。
//!
//! 參考程式的計數器從 `agent_cnt = 41` 開始（它先跑過 v1.0 幹員讀取的情境），Rust 一開始照設。

use std::fmt::Write as _;

use fs_engine::app_context::AppContext;
use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::rng::GameRng;
use fs_utils::misc::seq_model::SequenceModel;

use crate::events::{EventQueue, KernelEvent, ResearchId};
use crate::mgr::agent_manager::{AgentManager, MAX_AGENT};
use crate::mgr::mod_manager::ModManager;
use crate::mgr::research_manager::ResearchManager;
use crate::mgr::weapon_manager::WeaponManager;
use crate::model::game_mod::{ModType, ModVersion};
use crate::model::id_counters::IdCounters;
use crate::model::research::Research;
use crate::model::test_support::{fnv1a64, lcg, save_bytes, test_ctx_en};
use crate::model::weapon::{WeaponInstance, WeaponType};

struct World {
    ctx: AppContext,
    counters: IdCounters,
    rng: GameRng,
    wm: WeaponManager,
    mm: ModManager,
    rm: ResearchManager,
    am: AgentManager,
    events: EventQueue,
}

#[derive(Clone)]
struct Sections {
    wm: Vec<u8>,
    mm: Vec<u8>,
    am: Vec<u8>,
    rm: Vec<u8>,
}

impl Sections {
    fn all(&self) -> Vec<u8> {
        [self.wm.as_slice(), &self.mm, &self.am, &self.rm].concat()
    }
}

fn check(name: &str, data: &[u8], len: usize, hash: u64) {
    assert_eq!(data.len(), len, "{name} 長度");
    assert_eq!(fnv1a64(data), hash, "{name} 雜湊");
}

impl World {
    fn new() -> World {
        let ctx = test_ctx_en();
        let mm = ModManager::new(&ctx);
        let mut rng = GameRng::new();
        rng.srand(777);
        let counters = IdCounters {
            agent_cnt: 41,
            ..IdCounters::default()
        };
        World {
            ctx,
            counters,
            rng,
            wm: WeaponManager::new(),
            mm,
            rm: ResearchManager::new(),
            am: AgentManager::new(),
            events: Vec::new(),
        }
    }

    fn reset_all(&mut self) {
        self.wm.reset(&self.ctx);
        self.mm.reset();
        self.am.reset(false, &self.wm, &mut self.counters);
        assert!(self.rm.reset(&self.ctx, &self.wm, &mut self.counters));
    }

    fn save_all(&self) -> Sections {
        Sections {
            wm: save_bytes(|f| {
                self.wm.save_to_file(f);
            }),
            mm: save_bytes(|f| {
                self.mm.save_to_file(f);
            }),
            am: save_bytes(|f| {
                self.am.save_to_file(f);
            }),
            rm: save_bytes(|f| {
                self.rm.save_to_file(f);
            }),
        }
    }

    fn load_all(&mut self, data: Vec<u8>) {
        let mut f = PortableFile::from_bytes(data);
        self.load_sections(&mut f, &FormatVersion::new(1, 3));
    }

    /// `GameController::loadGameFromFile` 讀完標頭後依序讀的四段。
    fn load_sections(&mut self, f: &mut PortableFile, v: &FormatVersion) {
        self.wm.load_from_file(f, v);
        self.mm.load_from_file(f, v);
        self.am
            .load_from_file(f, v, &self.wm, &self.mm, &mut self.counters);
        self.rm
            .load_from_file(f, v, &self.ctx, &self.wm, &mut self.counters);
    }

    fn research_id(&self, id: ResearchId) -> i32 {
        self.rm.research(id).map_or(0, Research::get_id)
    }

    fn active_id(&self) -> i32 {
        self.rm
            .get_active_search()
            .map_or(0, |c| self.research_id(c))
    }

    fn list_state(&self) -> String {
        let mut o = String::from("W[");
        let ws = self.rm.get_available_weapons_search();
        for i in 0..ws.size() {
            let r = self
                .rm
                .research(ws.get(i as u32).unwrap().research)
                .unwrap();
            write!(
                o,
                "{}:{}:{}:{},",
                r.get_id(),
                r.get_search_weapon() as i32,
                r.get_status() as i32,
                r.coeff_ind()
            )
            .unwrap();
        }
        o.push_str("] M[");
        let ms = self.rm.get_available_mods_search();
        for i in 0..ms.size() {
            let r = self
                .rm
                .research(ms.get(i as u32).unwrap().research)
                .unwrap();
            write!(
                o,
                "{}:{}:{}:{}:{},",
                r.get_id(),
                r.get_search_mod_type() as i32,
                r.get_search_mod_version() as i32,
                r.get_status() as i32,
                r.coeff_ind()
            )
            .unwrap();
        }
        write!(
            o,
            "] aw={} am={}",
            self.wm.get_available_weapons().size(),
            self.mm.get_available_mods().size()
        )
        .unwrap();
        o
    }

    fn find_weapon_research(&self, t: WeaponType) -> Option<ResearchId> {
        let ws = self.rm.get_available_weapons_search();
        (0..ws.size())
            .map(|i| ws.get(i as u32).unwrap().research)
            .find(|&id| {
                self.rm
                    .research(id)
                    .is_some_and(|r| r.get_search_weapon() == t)
            })
    }

    fn first_weapon_research(&self) -> Option<ResearchId> {
        self.rm
            .get_available_weapons_search()
            .get(0)
            .ok()
            .map(|i| i.research)
    }

    fn first_mod_research(&self) -> Option<ResearchId> {
        self.rm
            .get_available_mods_search()
            .get(0)
            .ok()
            .map(|i| i.research)
    }

    fn start_and_boost(&mut self, id: ResearchId, st: &mut u32) {
        self.rm.start(id);
        let n = lcg(st) % 6;
        for _ in 0..n {
            self.rm.research_mut(id).unwrap().incr_funding();
        }
    }

    fn instance(&mut self, t: WeaponType, ammo: i32) -> WeaponInstance {
        WeaponInstance::create_instance(self.wm.get_weapon(t).unwrap(), ammo, &mut self.counters)
    }

    fn agent_state(&self, detailed: bool, id5: i32, id_c4: i32) -> String {
        let mut ag = String::new();
        for i in 0..MAX_AGENT {
            let Some(a) = self.am.agent(i) else {
                writeln!(ag, "slot {i} empty").unwrap();
                continue;
            };
            if !detailed {
                writeln!(
                    ag,
                    "slot {} id={} name={} weapons={}",
                    i,
                    a.get_id(),
                    a.get_name(),
                    a.weapons.num_weapons()
                )
                .unwrap();
                continue;
            }
            write!(
                ag,
                "slot {} id={} name={} male={} active={} alive={} weight={} w=[",
                i,
                a.get_id(),
                a.get_name(),
                i32::from(a.is_male()),
                i32::from(a.is_active()),
                i32::from(a.is_alive()),
                a.weapons.get_inventory_weight()
            )
            .unwrap();
            for w in a.weapons.weapons() {
                write!(
                    ag,
                    "{}:{}:{},",
                    w.get_class().get_type() as i32,
                    w.ammo_remaining(),
                    w.obj_id
                )
                .unwrap();
            }
            ag.push_str("] m=[");
            for k in 0..6 {
                match a.mods.slot(k) {
                    Some(m) => {
                        write!(ag, "{}:{},", m.get_type() as i32, m.get_version() as i32).unwrap()
                    }
                    None => ag.push_str("-,"),
                }
            }
            writeln!(
                ag,
                "] maxw={} speed={:08x} regen={}",
                a.mods.get_max_weight(),
                a.mods.get_speed_multiplier().to_bits(),
                a.mods.get_health_regeneration_period()
            )
            .unwrap();
        }
        for i in 0..4 {
            writeln!(
                ag,
                "squad {} -> {} active={}",
                i,
                self.am.squad_member(i).map_or(0, |a| a.get_id()),
                i32::from(self.am.is_squad_slot_active(i))
            )
            .unwrap();
        }
        writeln!(
            ag,
            "slotFor(agent5)={} slotFor(null)={} slotFor(c4)={} nextName={}",
            self.am.get_squad_slot_for_agent(Some(id5)),
            self.am.get_squad_slot_for_agent(None),
            self.am.get_squad_slot_for_agent(Some(id_c4)),
            self.am.next_name()
        )
        .unwrap();
        ag
    }
}

fn run_steps(
    w: &mut World,
    trace: &mut String,
    st: &mut u32,
    ev_seen: &mut usize,
    from: i32,
    to: i32,
) {
    for step in from..to {
        if step == 25
            && let Some(id) = w.first_mod_research()
        {
            w.start_and_boost(id, st);
        }
        if step == 55
            && let Some(id) = w.find_weapon_research(WeaponType::Flamer)
        {
            w.start_and_boost(id, st);
        }
        if w.rm.get_active_search().is_none() {
            if let Some(id) = w.first_weapon_research() {
                w.start_and_boost(id, st);
            } else if let Some(id) = w.first_mod_research() {
                w.start_and_boost(id, st);
            }
        }
        if let Some(cur) = w.rm.get_active_search() {
            if step % 5 == 2 {
                w.rm.research_mut(cur).unwrap().incr_funding();
            }
            if step % 9 == 4 && w.rm.research(cur).unwrap().coeff_ind() > 0 {
                w.rm.research_mut(cur).unwrap().decr_funding();
            }
        }
        let hours = (lcg(st) % 40) as i32;
        let money = if step % 13 == 0 {
            (lcg(st) % 3000) as i32
        } else {
            100_000 + (lcg(st) % 5_000_000) as i32
        };
        let cur = w.active_id();
        let amount = w.rm.process(
            hours,
            money,
            &w.ctx,
            &mut w.wm,
            &mut w.mm,
            &mut w.counters,
            &mut w.events,
        );
        write!(
            trace,
            "step {step} h={hours} m={money} cur={cur} -> amount={amount} active={}",
            w.active_id()
        )
        .unwrap();
        if let Some(c) = w.rm.get_active_search() {
            let r = w.rm.research(c).unwrap();
            write!(
                trace,
                " st={} fund={} proj={}",
                r.get_status() as i32,
                r.get_curr_funding(),
                r.get_projected_hour()
            )
            .unwrap();
        }
        while *ev_seen < w.events.len() {
            let KernelEvent::ResearchEnded { research } = w.events[*ev_seen] else {
                panic!("預期研究完成事件");
            };
            write!(trace, " END={}", w.research_id(research)).unwrap();
            *ev_seen += 1;
        }
        writeln!(trace, " {}", w.list_state()).unwrap();
        if step % 20 == 19 {
            let snap = save_bytes(|f| {
                w.rm.save_to_file(f);
            });
            writeln!(
                trace,
                "snapshot rm step={step} len={} fnv={:016x}",
                snap.len(),
                fnv1a64(&snap)
            )
            .unwrap();
        }
    }
}

/// 整個情境。`dump` 為 true 時回傳 S0、S1、S2 的完整位元組，供人工以 sha256sum 比對。
fn run_scenario() -> (World, Vec<Vec<u8>>) {
    let mut w = World::new();
    w.reset_all();

    // ---- S0 ----
    let s0 = w.save_all();
    check("save_s0", &s0.all(), 912, 0x6fc8_f270_366b_ea1e);
    check("save_s0_wm", &s0.wm, 24, 0x540c_d038_2220_1cd7);
    check("save_s0_mm", &s0.mm, 52, 0x837d_0975_2599_f720);
    check("save_s0_am", &s0.am, 350, 0x139e_7068_7431_304a);
    check("save_s0_rm", &s0.rm, 486, 0x320c_2b17_986e_b5ba);

    // ---- 研究軌跡 ----
    let mut trace = String::new();
    writeln!(trace, "init {}", w.list_state()).unwrap();
    {
        let discover = |w: &mut World, t: WeaponType| {
            i32::from(w.rm.handle_weapon_discovered(
                t,
                &w.ctx,
                &mut w.wm,
                &mut w.mm,
                &mut w.counters,
                &mut w.events,
            ))
        };
        let r1 = discover(&mut w, WeaponType::Uzi);
        let r2 = discover(&mut w, WeaponType::Uzi);
        let r3 = discover(&mut w, WeaponType::Pistol);
        // C++ 傳 nullptr；Rust 沒有對應的值，以不存在的武器類型代替
        let r4 = discover(&mut w, WeaponType::Unknown);
        writeln!(trace, "discover {r1} {r2} {r3} {r4}").unwrap();
        writeln!(trace, "after-discover {}", w.list_state()).unwrap();
        if let Some(id) = w.find_weapon_research(WeaponType::Uzi) {
            let u = w.rm.research(id).unwrap();
            write!(
                trace,
                "uzi min={} curr={} proj={} progress=[",
                u.get_min_funding(),
                u.get_curr_funding(),
                u.get_projected_hour()
            )
            .unwrap();
            for p in u.get_progress_list() {
                write!(
                    trace,
                    "({:08x},{},{})",
                    p.percentage.to_bits(),
                    p.hours,
                    p.coeff_id
                )
                .unwrap();
            }
            trace.push_str("]\n");
        }
    }
    let mut st: u32 = 31337;
    let mut ev_seen = 0usize;
    let laser = w.find_weapon_research(WeaponType::Laser).unwrap();
    w.start_and_boost(laser, &mut st);
    run_steps(&mut w, &mut trace, &mut st, &mut ev_seen, 0, 30);

    // ---- 其他設定 ----
    w.wm.enable_weapon(WeaponType::Uzi);
    w.mm.enable_mod(ModType::Legs, ModVersion::V2);
    w.mm.enable_mod(ModType::Eyes, ModVersion::V3);

    // ---- 幹員 ----
    macro_rules! agent {
        ($i:expr) => {
            w.am.agent_mut($i).unwrap()
        };
    }
    agent!(0)
        .mods
        .add_mod(w.mm.get_mod(ModType::Legs, ModVersion::V2));
    agent!(1)
        .mods
        .add_mod(w.mm.get_mod(ModType::Arms, ModVersion::V1));
    agent!(1)
        .mods
        .add_mod(w.mm.get_mod(ModType::Brain, ModVersion::V1));
    agent!(2).weapons.remove_weapon_at_index(0);
    let scanner = w.instance(WeaponType::Scanner, -1);
    agent!(2).weapons.add_weapon(scanner);
    let uzi = w.instance(WeaponType::Uzi, 50);
    agent!(2).weapons.add_weapon(uzi);
    agent!(3).set_active(false);
    agent!(4).set_dead();
    let shotgun = w.instance(WeaponType::Shotgun, 7);
    agent!(5).weapons.add_weapon(shotgun);
    let medikit = w.instance(WeaponType::MediKit, -1);
    agent!(5).weapons.add_weapon(medikit);
    agent!(6)
        .mods
        .add_mod(w.mm.get_mod(ModType::Eyes, ModVersion::V3));
    agent!(7)
        .mods
        .add_mod(w.mm.get_mod(ModType::Chest, ModVersion::V1));
    agent!(7)
        .mods
        .add_mod(w.mm.get_mod(ModType::Heart, ModVersion::V1));
    let id = |w: &World, i: usize| w.am.agent(i).unwrap().get_id();
    let (id4, id5, id6, id7) = (id(&w, 4), id(&w, 5), id(&w, 6), id(&w, 7));
    w.am.set_squad_member(0, Some(id5));
    w.am.set_squad_member(1, Some(id7));
    w.am.set_squad_member(3, Some(id4));
    w.am.destroy_agent_slot(2); // 冷凍艙第 2 格變空，小隊第 2 格變空
    w.am.set_squad_member(2, Some(id6));

    let mut created = Vec::new();
    for only_women in [false, false, true, false] {
        let a =
            w.am.create_agent(only_women, &mut w.rng, &mut w.counters)
                .expect("冷凍艙有空格");
        created.push((
            a.get_name().to_string(),
            i32::from(a.is_male()),
            i32::from(a.is_active()),
            a.get_id(),
        ));
    }
    let desc: Vec<String> = created
        .iter()
        .map(|(n, m, a, i)| format!("{n}/{m}/{a} id={i}"))
        .collect();
    assert_eq!(
        desc.join(" | "),
        "HICKS/0/1 id=49 | NIXON/1/1 id=50 | JOHNSTON/1/1 id=51 | HICKMAN/0/1 id=52"
    );
    // 補在第 2 格，之後依序第 8、9、10 格
    for (slot, (_, _, _, aid)) in [2usize, 8, 9, 10].into_iter().zip(&created) {
        assert_eq!(w.am.get_agents().index_of_id(*aid), Some(slot));
    }
    let id_c4 = created[3].3;
    let pistol = w.instance(WeaponType::Pistol, 3);
    agent!(2).weapons.add_weapon(pistol);
    let minigun = w.instance(WeaponType::Minigun, 100);
    agent!(8).weapons.add_weapon(minigun);
    agent!(8)
        .mods
        .add_mod(w.mm.get_mod(ModType::Legs, ModVersion::V1));
    let persuadatron = w.instance(WeaponType::Persuadatron, -1);
    agent!(9).weapons.add_weapon(persuadatron);
    agent!(9)
        .mods
        .add_mod(w.mm.get_mod(ModType::Brain, ModVersion::V2));

    let ag = w.agent_state(true, id5, id_c4);
    check("agents_state", ag.as_bytes(), 1571, 0x28c9_e1b6_9922_1e4b);

    // ---- S1 ----
    let s1 = w.save_all();
    check("save_s1", &s1.all(), 1034, 0x79a4_fe67_2a07_4636);
    check("save_s1_wm", &s1.wm, 52, 0x6caf_77a5_c0ed_ee8f);
    check("save_s1_mm", &s1.mm, 68, 0xb0ed_13a0_d858_c5cb);
    check("save_s1_am", &s1.am, 539, 0x2d69_de81_8f6b_2b8d);
    check("save_s1_rm", &s1.rm, 375, 0x03b7_c315_57ea_d052);

    // ---- 重設後讀入 S1，再存 S2 ----
    w.reset_all();
    w.load_all(s1.all());
    let s2 = w.save_all();
    check("save_s2", &s2.all(), 909, 0x44ac_8d21_0905_954e);
    check("save_s2_wm", &s2.wm, 52, 0x6caf_77a5_c0ed_ee8f);
    check("save_s2_mm", &s2.mm, 68, 0xb0ed_13a0_d858_c5cb);
    check("save_s2_am", &s2.am, 414, 0x8982_43da_eaca_d575);
    check("save_s2_rm", &s2.rm, 375, 0x03b7_c315_57ea_d052);
    let ag2 = w.agent_state(false, id5, id_c4);
    check(
        "agents_after_load",
        ag2.as_bytes(),
        568,
        0x4a82_a4e5_2c47_c4b5,
    );
    writeln!(
        trace,
        "after-load {} active={}",
        w.list_state(),
        w.active_id()
    )
    .unwrap();

    // ---- 讀檔後的研究繼續跑 ----
    run_steps(&mut w, &mut trace, &mut st, &mut ev_seen, 30, 160);
    check(
        "research_trace",
        trace.as_bytes(),
        18720,
        0xc025_b075_52be_0e91,
    );
    assert_eq!(w.events.len(), 21);
    assert_eq!(
        (
            w.counters.agent_cnt,
            w.counters.research_cnt,
            w.counters.weapon_id_cnt
        ),
        (64, 39, 35)
    );

    (w, vec![s0.all(), s1.all(), s2.all()])
}

#[test]
fn full_scenario_matches_cpp_reference() {
    run_scenario();
}

/// 把 S0、S1、S2 以十六進位印出，供 `sha256sum` 與參考程式的 `s0.bin`、`s1.bin`、`s2.bin` 比對：
/// `cargo test -- --ignored --nocapture dump_scenario_saves`。
#[test]
#[ignore]
fn dump_scenario_saves() {
    let (_, saves) = run_scenario();
    for (i, s) in saves.iter().enumerate() {
        let hex: String = s.iter().map(|b| format!("{b:02x}")).collect();
        println!("SAVEHEX s{i} {hex}");
    }
}

/// 模擬 `GameController::saveGameToFile` 與 `loadGameFromFile` 的檔案配置：版本 1.3、31 位元組的存檔名稱、
/// 武器、改造、幹員、研究四段（遊戲的 session 區段不在 kernel-meta 範圍，這裡略過），經由檔案寫出再讀回。
#[test]
fn game_controller_file_layout_round_trips() {
    let mut w = World::new();
    w.reset_all();
    let laser = w.find_weapon_research(WeaponType::Laser).unwrap();
    let mut st = 1u32;
    w.start_and_boost(laser, &mut st);
    w.rm.process(
        30,
        10_000_000,
        &w.ctx,
        &mut w.wm,
        &mut w.mm,
        &mut w.counters,
        &mut w.events,
    );
    let before = w.save_all();
    let file = save_bytes(|f| {
        f.write8(1);
        f.write8(3);
        f.write_string("SAVE SLOT", 31);
        w.wm.save_to_file(f);
        w.mm.save_to_file(f);
        w.am.save_to_file(f);
        w.rm.save_to_file(f);
    });
    assert_eq!(&file[..2], &[1, 3]);
    assert_eq!(file.len(), 2 + 31 + before.all().len());

    let mut f = PortableFile::from_bytes(file);
    let (major, minor) = (f.read8(), f.read8());
    let v = FormatVersion::new(major, minor);
    assert!(!v.gt(1, 3));
    assert!(v != 0x0100);
    assert_eq!(f.read_string_n_lossy(31, true), "SAVE SLOT");
    w.reset_all();
    w.load_sections(&mut f, &v);
    assert!(f.good());
    // 研究與武器、改造完全還原；幹員因 C++ 的讀檔行為（見 agent_manager 說明）在預設欄位內的部分還原
    let after = w.save_all();
    assert_eq!(after.wm, before.wm);
    assert_eq!(after.mm, before.mm);
    assert_eq!(after.rm, before.rm);
    assert_eq!(after.am, before.am);
}
