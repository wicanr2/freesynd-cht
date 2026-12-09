// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/agentmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/agentmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 玩家幹員的管理者：冷凍艙的 18 個欄位與任務小隊的 4 個欄位。C++ 的單例 `g_agentMgr` 改成一般結構，
//! `setWeaponManager`／`setModManager` 設的指標改成各函式的參數。
//!
//! 與 C++ 的結構差異：
//!
//! - `agents_` 是 `VectorModel<Agent*>`（18 格，空格為 NULL）。Rust 的 [`AgentList`] 自己擁有 `Option<Agent>`，
//!   實作 `SequenceModel`（元素是幹員 id，空格為 `None`），同樣在 `set_at` 時通知監聽者。
//! - 小隊 `a_squad_[4]` 存的是 `Agent*`。Rust 存幹員在冷凍艙的欄位索引，對外以幹員 id（`Agent::get_id`）存取，與存檔格式一致。
//!   用欄位索引是因為 C++ 的指標代表「同一個物件」：`loadFromFile` 在原位覆寫冷凍艙內既有的幹員（id 隨之改變），
//!   小隊指標仍指向同一位幹員。索引在幹員被刪除後解析不到，`squad_member` 回 `None`。
//! - C++ `createAgent` 的兩個引數 `g_AgentNames[rand() % N]` 與 `rand() % 2` 的求值順序未規定。
//!   參考版以 GCC 14 建置，引數由右至左求值：先抽性別，再抽名字。Rust 照這個順序。
//!
//! 照搬的 C++ bug：
//!
//! - `loadFromFile` 讀到冷凍艙空格（`agents_.get(i) == NULL`）有幹員時，C++ `new Agent("", true)` 載入內容後
//!   **沒有放回 `agents_`**，這個幹員（連同他的武器與改造）隨即遺失，小隊欄位也找不到他。
//!   `reset()` 之後只有前 8 格有幹員，所以存檔裡第 9 格以後的幹員（例如任務中說服來的）讀檔後消失。
//!   Rust 照搬，由 [`AgentManager::load_from_file`] 的測試固定。
//!
//! 不照搬的 C++ 未定義行為：
//!
//! - `loadFromFile` 在存檔該格沒有幹員、但冷凍艙目前有幹員時呼叫 `destroyAgentSlot(i)`，`i` 是冷凍艙欄位而不是小隊欄位。
//!   `i` 為 0 到 3 時尚可（小隊 i 剛好是冷凍艙 i），4 以上讀寫 `a_squad_` 之外的記憶體。Rust 在 `i` 為 4 以上時直接刪除冷凍艙第 `i` 格。

use fs_utils::io::format_version::FormatVersion;
use fs_utils::io::portable_file::PortableFile;
use fs_utils::misc::rng::GameRng;
use fs_utils::misc::seq_model::{ModelListeners, RangeError, SequenceModel};

use crate::mgr::mod_manager::ModManager;
use crate::mgr::weapon_manager::WeaponManager;
use crate::model::agent::Agent;
use crate::model::game_mod::{ModType, ModVersion};
use crate::model::id_counters::IdCounters;
use crate::model::weapon::{WeaponInstance, WeaponType};

/// 冷凍艙最多幾位幹員（`AgentManager::MAX_AGENT`）。
pub const MAX_AGENT: usize = 18;

/// 小隊欄位數（`Squad::kMaxSlot`）。
pub const SQUAD_MAX_SLOT: usize = 4;

/// 幹員的名字（`g_AgentNames`）。
#[rustfmt::skip]
pub const AGENT_NAMES: [&str; 69] = [
    "AFSHAR", "ARNOLD", "BAIRD", "BALDWIN", "BLACK", "BOYD", "BOYESEN", "BRAZIER", "BROWN", "BUSH", "CARR", "CHRISMAS",
    "CLINTON", "COOPER", "CORPES", "COX", "DAWSON", "DONKIN", "DISKETT", "DUNNE", "EDGAR", "EVANS", "FAIRLEY", "FAWCETT",
    "FLINT", "FLOYD", "GRIFFITHS", "HARRIS", "HASTINGS", "HERBERT", "HICKMAN", "HICKS", "HILL", "JAMES", "JEFFERY",
    "JOESEPH", "JOHNSON", "JOHNSTON", "JONES", "LEWIS", "LINDSELL", "LOCKLEY", "MARTIN", "MCENTEE", "MCLAUGHIN",
    "MOLYNEUX", "MUNRO", "MORRIS", "MUMFORD", "NIXON", "PARKER", "PRATT", "REID", "RENNIE", "RICE", "RIPLEY",
    "ROBERTSON", "ROMANO", "SEAT", "SEN", "SHAW", "SIMMONS", "SNELLING", "TAYLOR", "TROWERS", "WEBLEY", "WELLESLEY",
    "WILD", "WILLIS",
];

/// `g_NumAgentNames`。
pub const NUM_AGENT_NAMES: usize = AGENT_NAMES.len();

/// 冷凍艙的欄位清單，對應 C++ `VectorModel<Agent*> agents_`。元素型別為幹員 id，空格為 `None`。
pub struct AgentList {
    slots: Vec<Option<Agent>>,
    listeners: ModelListeners,
}

impl AgentList {
    fn new(len: usize) -> Self {
        AgentList {
            slots: (0..len).map(|_| None).collect(),
            listeners: ModelListeners::new(),
        }
    }

    /// 第 `i` 格的幹員，空格或超出範圍回 `None`。
    pub fn get(&self, i: usize) -> Option<&Agent> {
        self.slots.get(i).and_then(Option::as_ref)
    }

    /// 同上，可變版本。修改幹員內容不通知監聽者（C++ 也不會）。
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Agent> {
        self.slots.get_mut(i).and_then(Option::as_mut)
    }

    /// 取代第 `i` 格並通知監聽者。超出範圍回傳錯誤，不通知。
    pub fn set_at(&mut self, i: usize, agent: Option<Agent>) -> Result<(), RangeError> {
        match self.slots.get_mut(i) {
            Some(slot) => {
                *slot = agent;
                self.listeners.fire_model_changed();
                Ok(())
            }
            None => Err(RangeError("Index")),
        }
    }

    /// 監聽者清單。
    pub fn listeners(&mut self) -> &mut ModelListeners {
        &mut self.listeners
    }

    /// 依幹員 id 找他所在的欄位。
    pub fn index_of_id(&self, agent_id: i32) -> Option<usize> {
        self.slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|a| a.get_id() == agent_id))
    }
}

impl SequenceModel for AgentList {
    type Element = Option<i32>;

    fn get_labels(&self, labels: &mut Vec<String>) {
        labels.extend(self.slots.iter().map(|s| {
            s.as_ref()
                .map(|a| a.get_name().to_string())
                .unwrap_or_default()
        }));
    }

    fn get_element(&self, i: u32) -> Result<Option<i32>, RangeError> {
        self.slots
            .get(i as usize)
            .map(|s| s.as_ref().map(Agent::get_id))
            .ok_or(RangeError("Erreur"))
    }

    fn get_line_for_element(&self, element: &Option<i32>) -> i32 {
        self.slots
            .iter()
            .position(|s| s.as_ref().map(Agent::get_id) == *element)
            .map_or(-1, |i| i as i32)
    }

    fn size(&self) -> usize {
        self.slots.len()
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.listeners.fire_model_changed();
    }
}

/// 對應 C++ `AgentManager`。
pub struct AgentManager {
    /// 冷凍艙的 18 個欄位。
    agents: AgentList,
    /// 下一趟任務的小隊，最多 4 位。元素是幹員在冷凍艙的欄位索引。
    squad: [Option<usize>; SQUAD_MAX_SLOT],
    next_name: i32,
}

impl Default for AgentManager {
    fn default() -> Self {
        AgentManager::new()
    }
}

impl AgentManager {
    pub fn new() -> Self {
        AgentManager {
            agents: AgentList::new(MAX_AGENT),
            squad: [None; SQUAD_MAX_SLOT],
            next_name: 0,
        }
    }

    /// C++ 的 `loadAgents()` 只有一個 TODO（從檔案讀名字），沒有內容。
    pub fn load_agents(&mut self) {}

    /// 刪掉所有幹員並清空小隊。
    pub fn destroy(&mut self) {
        for i in 0..MAX_AGENT {
            if self.agents.get(i).is_some() {
                let _ = self.agents.set_at(i, None);
            }
        }

        self.clear_squad();
    }

    /// 重設成新遊戲的幹員：前 8 位（性別旗標依序為真、假交替；`only_women` 時全為真，C++ 照傳 `true`），各帶一把手槍，前 4 位進小隊。
    pub fn reset(&mut self, only_women: bool, weapons: &WeaponManager, counters: &mut IdCounters) {
        self.next_name = 0;
        // 先刪掉現有的幹員
        self.destroy();

        // 再建立前 8 位幹員
        for i in 0..8usize {
            let mut agent = Agent::new(
                AGENT_NAMES[self.next_name as usize],
                if only_women { true } else { i % 2 == 0 },
                counters,
            );
            if let Some(pistol) = weapons.get_weapon(WeaponType::Pistol) {
                agent
                    .weapons
                    .add_weapon(WeaponInstance::create_instance(pistol, -1, counters));
            }

            let _ = self.agents.set_at(i, Some(agent));
            // 前 4 位幹員進小隊
            if i < SQUAD_MAX_SLOT {
                self.squad[i] = Some(i);
            }
            self.next_name += 1;
        }
    }

    /// 從小隊與冷凍艙刪除小隊欄位 `squad_slot` 的幹員。
    ///
    /// 小隊欄位是空的時，C++ 的比對 `agent(inc) == NULL` 會命中冷凍艙第一個空格並對它 `setAt(NULL)`（通知監聽者）。
    pub fn destroy_agent_slot(&mut self, squad_slot: usize) {
        let pos = self.squad.get(squad_slot).copied().flatten();
        if squad_slot < SQUAD_MAX_SLOT {
            self.squad[squad_slot] = None;
        }
        let target = match pos {
            Some(p) => self.agents.get(p).is_some().then_some(p),
            None => (0..MAX_AGENT).find(|&i| self.agents.get(i).is_none()),
        };
        if let Some(t) = target {
            let _ = self.agents.set_at(t, None);
        }
    }

    /// 冷凍艙第 `n` 格的幹員。C++ 以 `assert(n < MAX_AGENT)` 檢查。
    pub fn agent(&self, n: usize) -> Option<&Agent> {
        debug_assert!(n < MAX_AGENT);
        self.agents.get(n)
    }

    pub fn agent_mut(&mut self, n: usize) -> Option<&mut Agent> {
        debug_assert!(n < MAX_AGENT);
        self.agents.get_mut(n)
    }

    /// 冷凍艙的欄位清單（C++ 的 `getAgents()`），供列表框使用。
    pub fn get_agents(&self) -> &AgentList {
        &self.agents
    }

    pub fn get_agents_mut(&mut self) -> &mut AgentList {
        &mut self.agents
    }

    /// 下一個要用的幹員名字索引（`nextName_`）。
    pub fn next_name(&self) -> i32 {
        self.next_name
    }

    /// 清空小隊。
    pub fn clear_squad(&mut self) {
        self.squad = [None; SQUAD_MAX_SLOT];
    }

    /// 小隊欄位有幹員且他是啟用的。
    pub fn is_squad_slot_active(&self, slot_id: usize) -> bool {
        debug_assert!(slot_id < SQUAD_MAX_SLOT);
        self.squad_member(slot_id).is_some_and(Agent::is_active)
    }

    /// 把幹員（以 id 指定，`None` 表示清空）放進小隊欄位 `slot_id`（0 到 3）。id 不在冷凍艙內時等同清空。
    pub fn set_squad_member(&mut self, slot_id: usize, agent_id: Option<i32>) {
        debug_assert!(slot_id < SQUAD_MAX_SLOT);
        let pos = agent_id.and_then(|id| self.agents.index_of_id(id));
        if let Some(s) = self.squad.get_mut(slot_id) {
            *s = pos;
        }
    }

    /// 小隊欄位 `slot_id` 的幹員 id。
    pub fn squad_member_id(&self, slot_id: usize) -> Option<i32> {
        self.squad_member(slot_id).map(Agent::get_id)
    }

    /// 小隊欄位 `slot_id` 的幹員。欄位是空的，或指到已不在冷凍艙的幹員時回 `None`。
    pub fn squad_member(&self, slot_id: usize) -> Option<&Agent> {
        debug_assert!(slot_id < SQUAD_MAX_SLOT);
        let pos = self.squad.get(slot_id).copied().flatten()?;
        self.agents.get(pos)
    }

    pub fn squad_member_mut(&mut self, slot_id: usize) -> Option<&mut Agent> {
        debug_assert!(slot_id < SQUAD_MAX_SLOT);
        let pos = self.squad.get(slot_id).copied().flatten()?;
        self.agents.get_mut(pos)
    }

    /// 幹員所在的小隊欄位；`agent_id` 為 `None` 或不在小隊內回 `SQUAD_MAX_SLOT`。
    pub fn get_squad_slot_for_agent(&self, agent_id: Option<i32>) -> usize {
        if let Some(pos) = agent_id.and_then(|id| self.agents.index_of_id(id)) {
            for (i, s) in self.squad.iter().enumerate() {
                if *s == Some(pos) {
                    return i;
                }
            }
        }
        SQUAD_MAX_SLOT
    }

    /// 寫入存檔：`next_name`，冷凍艙 18 格（各有一個旗標位元組，有幹員時接著是幹員資料），最後是小隊 4 個幹員 id（空為 0）。
    pub fn save_to_file(&self, file: &mut PortableFile) -> bool {
        file.write32(self.next_name as u32);
        for i in 0..MAX_AGENT {
            let agent = self.agents.get(i);
            // 這個旗標表示欄位上有沒有幹員
            file.write8b(agent.is_some());
            if let Some(a) = agent {
                a.save_to_file(file);
            }
        }

        // 儲存目前的小隊
        for i in 0..SQUAD_MAX_SLOT {
            let id = self.squad_member(i).map_or(0, Agent::get_id);
            file.write32(id as u32);
        }
        true
    }

    /// 讀取存檔。呼叫前通常已 `reset`。
    ///
    /// 冷凍艙空格有幹員時，C++ 的 bug 使他遺失，見模組說明。
    pub fn load_from_file(
        &mut self,
        infile: &mut PortableFile,
        v: &FormatVersion,
        weapons: &WeaponManager,
        mods: &ModManager,
        counters: &mut IdCounters,
    ) -> bool {
        self.next_name = infile.read32() as i32;
        for i in 0..MAX_AGENT {
            let is_agent = infile.read8b();
            if is_agent {
                // 空格時建立一個空幹員。C++ 沒有把它放回 agents_，所以只活到這個區塊結束
                let mut orphan = None;
                let agent: &mut Agent = match self.agents.get_mut(i) {
                    Some(a) => a,
                    None => orphan.insert(Agent::new("", true, counters)),
                };
                agent.load_from_file(infile, v, counters);

                // 改造
                let nb = infile.read32();
                for _ in 0..nb {
                    let mt = ModType::from_i32(infile.read32() as i32);
                    let mv = ModVersion::from_i32(infile.read32() as i32);
                    // 加上改造
                    if mt != ModType::Unknown {
                        agent.mods.add_mod(mods.get_mod(mt, mv));
                    }
                    if !infile.good() {
                        break;
                    }
                }
                // 武器
                let nb = infile.read32();
                for _ in 0..nb {
                    let wt = WeaponType::from_i32(infile.read32() as i32);
                    // 類型不明時仍要讀掉彈藥欄位，否則後面的資料全部錯位
                    let ammo = infile.read32() as i32;
                    if wt != WeaponType::Unknown
                        && let Some(class) = weapons.get_weapon(wt)
                    {
                        let inst = WeaponInstance::create_instance(class, ammo, counters);
                        agent.weapons.add_weapon(inst);
                    }
                    if !infile.good() {
                        break;
                    }
                }
            } else if self.agents.get(i).is_some() {
                if i < SQUAD_MAX_SLOT {
                    self.destroy_agent_slot(i);
                } else {
                    // C++ 把冷凍艙欄位 i 當小隊欄位傳給 destroyAgentSlot。i 超過 3 時讀寫 a_squad_ 陣列之外
                    // （未定義行為，實務上會把 nextName_、pWeaponManager_ 清成 NULL）。Rust 取其本意，
                    // 直接刪除冷凍艙第 i 格的幹員。
                    let _ = self.agents.set_at(i, None);
                }
            }
        }

        // 讀取小隊
        for squad_ind in 0..SQUAD_MAX_SLOT {
            let id = infile.read32() as i32;
            if id != 0 {
                for i_agnt in 0..MAX_AGENT {
                    if let Some(a) = self.agent(i_agnt)
                        && a.get_id() == id
                    {
                        self.squad[squad_ind] = Some(i_agnt);
                        break;
                    }
                }
            } else {
                self.squad[squad_ind] = None;
            }
        }
        true
    }

    /// 在冷凍艙第一個空格建立隨機幹員。滿了回 `None`。
    ///
    /// 名字與性別的 `rand()` 抽取順序見模組說明：`only_women` 為 false 時先抽性別（`rand() % 2 == 0` 為男），再抽名字。
    pub fn create_agent(
        &mut self,
        only_women: bool,
        rng: &mut GameRng,
        counters: &mut IdCounters,
    ) -> Option<&mut Agent> {
        for i in 0..MAX_AGENT {
            if self.agents.get(i).is_none() {
                let male = if only_women {
                    true
                } else {
                    rng.rand() % 2 == 0
                };
                let name = AGENT_NAMES[(rng.rand() as usize) % NUM_AGENT_NAMES];
                let agent = Agent::new(name, male, counters);
                let _ = self.agents.set_at(i, Some(agent));
                return self.agents.get_mut(i);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{save_bytes, test_ctx_en};
    use fs_utils::misc::rng::GlibcRandom;

    struct Env {
        counters: IdCounters,
        wm: WeaponManager,
        mm: ModManager,
        am: AgentManager,
    }

    fn env() -> Env {
        let ctx = test_ctx_en();
        let mut wm = WeaponManager::new();
        wm.reset(&ctx);
        let mut mm = ModManager::new(&ctx);
        mm.reset();
        Env {
            counters: IdCounters::default(),
            wm,
            mm,
            am: AgentManager::new(),
        }
    }

    impl Env {
        fn reset(&mut self, only_women: bool) {
            self.am.reset(only_women, &self.wm, &mut self.counters);
        }

        fn load(&mut self, data: Vec<u8>) -> bool {
            self.am.load_from_file(
                &mut PortableFile::from_bytes(data),
                &FormatVersion::new(1, 3),
                &self.wm,
                &self.mm,
                &mut self.counters,
            )
        }

        fn save(&self) -> Vec<u8> {
            save_bytes(|f| {
                self.am.save_to_file(f);
            })
        }
    }

    #[test]
    fn name_list_has_sixty_nine_entries() {
        assert_eq!(NUM_AGENT_NAMES, 69);
        assert_eq!(AGENT_NAMES[0], "AFSHAR");
        assert_eq!(AGENT_NAMES[68], "WILLIS");
    }

    #[test]
    fn new_manager_is_empty() {
        let am = AgentManager::new();
        assert_eq!(am.get_agents().size(), MAX_AGENT);
        assert!((0..MAX_AGENT).all(|i| am.agent(i).is_none()));
        assert!((0..SQUAD_MAX_SLOT).all(|i| am.squad_member(i).is_none()));
        assert_eq!(am.get_squad_slot_for_agent(Some(1)), SQUAD_MAX_SLOT);
    }

    #[test]
    fn reset_creates_eight_agents_with_pistols_and_a_squad_of_four() {
        let mut e = env();
        e.reset(false);
        for (i, name) in AGENT_NAMES.iter().enumerate().take(8) {
            let a = e.am.agent(i).unwrap();
            assert_eq!(a.get_name(), *name);
            assert_eq!(a.is_male(), i % 2 == 0);
            assert_eq!(a.get_id(), i as i32 + 1);
            assert_eq!(a.weapons.num_weapons(), 1);
            assert!(a.weapons.has_weapon(WeaponType::Pistol));
            assert_eq!(a.weapons.get_inventory_weight(), 1);
        }
        assert!((8..MAX_AGENT).all(|i| e.am.agent(i).is_none()));
        for i in 0..SQUAD_MAX_SLOT {
            assert_eq!(e.am.squad_member(i).map(Agent::get_id), Some(i as i32 + 1));
            assert!(e.am.is_squad_slot_active(i));
        }
        assert_eq!(e.am.next_name(), 8);
        // 每把手槍都有自己的物件 id
        assert_eq!(e.counters.weapon_id_cnt, 8);
    }

    #[test]
    fn reset_replaces_existing_agents_and_squad() {
        let mut e = env();
        e.reset(false);
        e.am.agent_mut(0).unwrap().set_active(false);
        e.am.create_agent(false, &mut GameRng::with_seed(1), &mut e.counters);
        e.reset(false);
        // 新的幹員，id 繼續往上
        assert_eq!(e.am.agent(0).unwrap().get_id(), 10);
        assert!(e.am.agent(0).unwrap().is_active());
        assert!(e.am.agent(8).is_none());
    }

    #[test]
    fn only_women_sets_the_male_flag_for_every_agent() {
        // C++ 的 `onlyWomen ? true : ...` 傳給 `male` 參數，旗標為真。照搬
        let mut e = env();
        e.reset(true);
        assert!((0..8).all(|i| e.am.agent(i).unwrap().is_male()));
    }

    #[test]
    fn create_agent_fills_the_first_free_slot_until_full() {
        let mut e = env();
        let mut rng = GameRng::with_seed(5);
        e.reset(false);
        let id =
            e.am.create_agent(false, &mut rng, &mut e.counters)
                .unwrap()
                .get_id();
        assert_eq!(e.am.get_agents().index_of_id(id), Some(8));
        e.am.destroy_agent_slot(1);
        let id =
            e.am.create_agent(false, &mut rng, &mut e.counters)
                .unwrap()
                .get_id();
        assert_eq!(e.am.get_agents().index_of_id(id), Some(1));
        while e
            .am
            .create_agent(false, &mut rng, &mut e.counters)
            .is_some()
        {}
        assert!((0..MAX_AGENT).all(|i| e.am.agent(i).is_some()));
        assert!(
            e.am.create_agent(false, &mut rng, &mut e.counters)
                .is_none()
        );
    }

    #[test]
    fn create_agent_draws_gender_before_name() {
        // GCC 對函式引數由右至左求值：`createAgent` 先抽 `rand() % 2`，再抽名字
        let mut e = env();
        let mut reference = GlibcRandom::new(1234);
        let gender = reference.rand();
        let name = reference.rand();
        let mut rng = GameRng::with_seed(1234);
        let a = e.am.create_agent(false, &mut rng, &mut e.counters).unwrap();
        assert_eq!(a.is_male(), gender % 2 == 0);
        assert_eq!(a.get_name(), AGENT_NAMES[name as usize % NUM_AGENT_NAMES]);
    }

    #[test]
    fn create_agent_for_women_only_draws_the_name_only() {
        let mut e = env();
        let mut reference = GlibcRandom::new(99);
        let name = reference.rand();
        let mut rng = GameRng::with_seed(99);
        let a = e.am.create_agent(true, &mut rng, &mut e.counters).unwrap();
        assert!(a.is_male());
        assert_eq!(a.get_name(), AGENT_NAMES[name as usize % NUM_AGENT_NAMES]);
    }

    #[test]
    fn destroy_agent_slot_removes_squad_member_from_cryo() {
        let mut e = env();
        e.reset(false);
        e.am.destroy_agent_slot(2);
        assert!(e.am.agent(2).is_none());
        assert!(e.am.squad_member(2).is_none());
        // 其他欄位不受影響
        assert!(e.am.agent(1).is_some() && e.am.squad_member(1).is_some());
        // 小隊欄位是空的時沒有幹員被刪除
        let before = e.save();
        e.am.destroy_agent_slot(2);
        assert_eq!(e.save(), before);
    }

    #[test]
    fn squad_accessors() {
        let mut e = env();
        e.reset(false);
        let id6 = e.am.agent(6).unwrap().get_id();
        e.am.set_squad_member(3, Some(id6));
        assert_eq!(e.am.squad_member_id(3), Some(id6));
        assert_eq!(
            e.am.squad_member(3).map(Agent::get_name),
            Some(AGENT_NAMES[6])
        );
        assert_eq!(e.am.get_squad_slot_for_agent(Some(id6)), 3);
        assert_eq!(e.am.get_squad_slot_for_agent(None), SQUAD_MAX_SLOT);
        e.am.squad_member_mut(3).unwrap().set_active(false);
        assert!(!e.am.is_squad_slot_active(3));
        // 指到已不存在的幹員
        e.am.set_squad_member(0, Some(9999));
        assert!(e.am.squad_member(0).is_none());
        assert!(!e.am.is_squad_slot_active(0));
        e.am.clear_squad();
        assert!((0..SQUAD_MAX_SLOT).all(|i| e.am.squad_member_id(i).is_none()));
    }

    #[test]
    fn destroy_clears_everything() {
        let mut e = env();
        e.reset(false);
        e.am.destroy();
        assert!((0..MAX_AGENT).all(|i| e.am.agent(i).is_none()));
        assert!((0..SQUAD_MAX_SLOT).all(|i| e.am.squad_member_id(i).is_none()));
    }

    #[test]
    fn agent_list_is_a_sequence_model() {
        let mut e = env();
        e.reset(false);
        let list = e.am.get_agents();
        assert_eq!(list.size(), MAX_AGENT);
        let mut labels = Vec::new();
        list.get_labels(&mut labels);
        assert_eq!(labels.len(), MAX_AGENT);
        assert_eq!(labels[0], "AFSHAR");
        assert_eq!(labels[8], "");
        assert_eq!(list.get_element(1).unwrap(), Some(2));
        assert_eq!(list.get_element(9).unwrap(), None);
        assert!(list.get_element(18).is_err());
        assert_eq!(list.get_line_for_element(&Some(3)), 2);
        assert_eq!(list.get_line_for_element(&Some(500)), -1);
        // 取代欄位會通知監聽者
        let before = e.am.get_agents_mut().listeners().change_count();
        e.am.destroy_agent_slot(0);
        assert!(e.am.get_agents_mut().listeners().change_count() > before);
    }

    #[test]
    fn save_layout() {
        let mut e = env();
        e.reset(false);
        let bytes = e.save();
        // next_name 4；18 格各 1 位元組旗標；8 位幹員（id 4、名字 13、性別 1、啟用 1、生命值 4、改造數 4、武器數 4、手槍 8）；小隊 4 × 4
        assert_eq!(
            bytes.len(),
            4 + 18 + 8 * (4 + 13 + 1 + 1 + 4 + 4 + 4 + 8) + 16
        );
        assert_eq!(&bytes[..4], &8u32.to_be_bytes());
        assert_eq!(bytes[4], 1);
        // 小隊的 id 在最後
        assert_eq!(
            &bytes[bytes.len() - 16..bytes.len() - 12],
            &1u32.to_be_bytes()
        );
    }

    #[test]
    fn save_and_load_round_trip_for_agents_in_default_slots() {
        let mut e = env();
        e.reset(false);
        e.am.agent_mut(1)
            .unwrap()
            .mods
            .add_mod(e.mm.get_mod(ModType::Arms, ModVersion::V1));
        e.am.agent_mut(3).unwrap().set_active(false);
        let w = WeaponInstance::create_instance(
            e.wm.get_weapon(WeaponType::Uzi).unwrap(),
            17,
            &mut e.counters,
        );
        e.am.agent_mut(2).unwrap().weapons.add_weapon(w);
        let bytes = e.save();

        e.reset(false);
        assert!(e.load(bytes.clone()));
        // 讀回後再存檔，位元組完全相同
        assert_eq!(e.save(), bytes);
        let a = e.am.agent(2).unwrap();
        assert_eq!(a.weapons.num_weapons(), 2);
        assert_eq!(a.weapons.weapon(1).unwrap().ammo_remaining(), 17);
        assert!(
            e.am.agent(1)
                .unwrap()
                .mods
                .slot(ModType::Arms as usize)
                .is_some()
        );
        assert!(!e.am.agent(3).unwrap().is_active());
    }

    /// 照搬的 C++ bug：冷凍艙空格上的幹員讀檔時建立後沒放回冷凍艙，連同武器與改造一起遺失。
    #[test]
    fn agents_in_empty_slots_are_dropped_on_load_like_cpp() {
        let mut e = env();
        let mut rng = GameRng::with_seed(7);
        e.reset(false);
        let extra =
            e.am.create_agent(false, &mut rng, &mut e.counters)
                .unwrap()
                .get_id();
        assert_eq!(e.am.get_agents().index_of_id(extra), Some(8));
        e.am.set_squad_member(0, Some(extra));
        let bytes = e.save();

        e.reset(false);
        assert!(e.load(bytes));
        assert!(e.am.agent(8).is_none());
        // 小隊第 0 格在檔案裡指向第 9 位幹員，找不到時維持 reset 後的值
        assert_eq!(
            e.am.squad_member_id(0),
            Some(e.am.agent(0).unwrap().get_id())
        );
    }

    /// 對拍：C++ 參考版的探測結果（`agents: 64 - 66 67 68 69 70 71 - - squad: 64 0 66 67`）。
    /// 這裡 id 從 1 起算，所以對應 `1 - 3 4 5 6 7 8 - -` 與 `1 0 3 4`。
    /// 要點：第 9 位幹員（小隊第 0 格）遺失；小隊第 0 格仍指向冷凍艙第 0 位幹員，他的 id 被檔案內容覆寫；
    /// 小隊第 1 格與冷凍艙第 1 格因檔案為空而清除。
    #[test]
    fn load_probe_matches_cpp_reference() {
        let mut e = env();
        let mut rng = GameRng::with_seed(3);
        e.reset(false);
        let extra =
            e.am.create_agent(false, &mut rng, &mut e.counters)
                .unwrap()
                .get_id();
        e.am.set_squad_member(0, Some(extra));
        e.am.destroy_agent_slot(1);
        let bytes = e.save();
        e.reset(false);
        assert!(e.load(bytes));
        let agents: Vec<String> = (0..10)
            .map(|i| {
                e.am.agent(i)
                    .map_or("-".to_string(), |a| a.get_id().to_string())
            })
            .collect();
        let squad: Vec<String> = (0..4)
            .map(|i| e.am.squad_member(i).map_or(0, Agent::get_id).to_string())
            .collect();
        assert_eq!(agents.join(" "), "1 - 3 4 5 6 7 8 - -");
        assert_eq!(squad.join(" "), "1 0 3 4");
    }

    #[test]
    fn load_removes_agents_missing_from_the_file() {
        let mut e = env();
        e.reset(false);
        e.am.destroy_agent_slot(1); // 小隊內的幹員
        let mut other = AgentManager::new();
        // 以另一個 manager 存出第 6 格也空的檔案
        let mut c = IdCounters::default();
        other.reset(false, &e.wm, &mut c);
        other.destroy_agent_slot(1);
        let _ = other.get_agents_mut().set_at(6, None);
        let bytes = save_bytes(|f| {
            other.save_to_file(f);
        });

        e.reset(false);
        assert!(e.load(bytes));
        assert!(e.am.agent(1).is_none());
        // 第 6 格在 C++ 是未定義行為，Rust 直接刪除該格幹員
        assert!(e.am.agent(6).is_none());
        assert!(e.am.agent(5).is_some());
    }

    #[test]
    fn load_skips_unknown_mods_and_weapons_but_keeps_the_stream_aligned() {
        let mut e = env();
        e.reset(false);
        let mut data = Vec::new();
        data.extend_from_slice(&3u32.to_be_bytes()); // next_name
        data.push(1); // 第 0 格有幹員
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(b"AFSHAR\0\0\0\0\0\0\0");
        data.extend_from_slice(&[1, 1]);
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&2u32.to_be_bytes()); // 兩個改造
        data.extend_from_slice(&[0, 0, 0, 9, 0, 0, 0, 0]); // 類型不明
        data.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 5]); // 版本不明，當作 V1
        data.extend_from_slice(&2u32.to_be_bytes()); // 兩把武器
        data.extend_from_slice(&[0, 0, 0, 99, 0, 0, 0, 7]); // 類型不明，彈藥照樣讀掉
        data.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 4]); // 手槍，彈藥 4
        data.extend(std::iter::repeat_n(0u8, 17)); // 第 1 到 17 格都沒有幹員
        data.extend_from_slice(&[0; 16]); // 小隊全空
        assert!(e.load(data));
        let a = e.am.agent(0).unwrap();
        assert!(a.mods.slot(ModType::Arms as usize).is_some());
        assert!((0..6).filter(|&i| a.mods.slot(i).is_some()).count() == 1);
        assert_eq!(a.weapons.num_weapons(), 1);
        assert_eq!(a.weapons.weapon(0).unwrap().ammo_remaining(), 4);
        assert_eq!(e.am.next_name(), 3);
        assert!((1..MAX_AGENT).all(|i| e.am.agent(i).is_none()));
        assert!((0..SQUAD_MAX_SLOT).all(|i| e.am.squad_member_id(i).is_none()));
    }

    #[test]
    fn truncated_file_is_handled() {
        let mut e = env();
        e.reset(false);
        let mut bytes = e.save();
        bytes.truncate(bytes.len() / 2);
        e.reset(false);
        // 不當機也不卡住；之後的 id 讀到 0
        assert!(e.load(bytes));
    }
}
