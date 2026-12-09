// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/weapon.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/weapon.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! - [`Weapon`]：武器類別，資料來自 `ref/weapons.dat`，由 `WeaponManager` 建立並以 `Arc` 共用。
//! - [`WeaponInstance`]：一把實際存在的武器。依 ADR 0002 補充是值型別，任務外放在 `Agent` 的庫存，
//!   任務中放在 `Mission::weapons`。地圖物件欄位放在 [`MapObjectBase`] 與 [`ShootableData`]；
//!   要動到任務的 `fire`、`handleHit`、`doUpdateState`、`playSound` 寫在本檔的 `impl Mission`。
//!
//! 與 C++ 的結構差異：
//!
//! - `Weapon::submittedToSearch_` 旗標（只有 `ResearchManager` 讀寫）改放 `WeaponManager`，
//!   讓 `Weapon` 成為建立後不再變動的資料，可由 `Arc` 在 `WeaponManager` 與各個 `WeaponInstance` 間共用。
//! - `playSound` 與時限炸彈的滴答聲不直接播放，改成推入 `Mission::sounds`，由 game 層播放。
//! - `fire` 與 `handleHit` 的 C++ 版從全域 `g_missionCtrl` 取得任務；Rust 版是 `impl Mission` 的方法。

use std::sync::Arc;

use fs_engine::app_context::AppContext;
use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::animation_player::AnimationMode;
use fs_engine::gfx::canvas::Canvas;
use fs_engine::sound::sound::InGameSample;
use fs_utils::io::config_file::ConfigFile;
use fs_utils::misc::timer::Timer;
use thiserror::Error;

use super::damage::{DamageToInflict, DamageType};
use super::id_counters::IdCounters;
use super::ids::{ObjRef, ObjectNature, PedId, WeaponId};
use super::map_object::{MapObject, MapObjectBase, ShootableData, ShootableMapObject};
use super::mission::{Mission, SimEnv};
use super::sfx_object::SfxType;

/// 對應 C++ `Weapon::WeaponType`，數值相同（存檔與資料檔直接用這個數值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[repr(i32)]
pub enum WeaponType {
    #[default]
    Unknown = 0,
    Pistol = 1,
    GaussGun = 2,
    Shotgun = 3,
    Uzi = 4,
    Minigun = 5,
    Laser = 6,
    Flamer = 7,
    LongRange = 8,
    Scanner = 9,
    MediKit = 10,
    TimeBomb = 11,
    AccessCard = 12,
    EnergyShield = 13,
    Persuadatron = 14,
}

impl WeaponType {
    /// 對應各 `loadFromFile` 的 `switch (type)`：1 到 14 轉成對應武器，其餘為 `Unknown`。
    pub fn from_i32(v: i32) -> WeaponType {
        match v {
            1 => WeaponType::Pistol,
            2 => WeaponType::GaussGun,
            3 => WeaponType::Shotgun,
            4 => WeaponType::Uzi,
            5 => WeaponType::Minigun,
            6 => WeaponType::Laser,
            7 => WeaponType::Flamer,
            8 => WeaponType::LongRange,
            9 => WeaponType::Scanner,
            10 => WeaponType::MediKit,
            11 => WeaponType::TimeBomb,
            12 => WeaponType::AccessCard,
            13 => WeaponType::EnergyShield,
            14 => WeaponType::Persuadatron,
            _ => WeaponType::Unknown,
        }
    }
}

/// 對應 C++ `Weapon::WeaponAnimIndex`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum WeaponAnimIndex {
    #[default]
    UnarmedAnim = 0,
    PistolAnim = 1,
    MinigunAnim = 2,
    FlamerAnim = 3,
    LongRangeAnim = 4,
    EnergyShieldAnim = 5,
    UziAnim = 6,
    LaserAnim = 7,
    GaussAnim = 8,
    ShotgunAnim = 9,
}

/// 對應 C++ `Weapon::ImpactAnims`：武器命中時播放的動畫。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImpactAnims {
    /// 命中地面。
    pub ground_hit: SfxType,
    /// 命中活動物件。
    pub object_hit: SfxType,
    pub trace_anim: SfxType,
    /// 武器有範圍傷害時，用來表現範圍的動畫（C++ 型別是 `int`）。
    pub rd_anim: i32,
}

// ---- shot property 位元（`Weapon::ShotPropertyEnum`）----

/// 只能以持有者為目標。
pub const SPE_OWNER: u32 = 0x0001;
pub const SPE_POINT_TO_POINT: u32 = 0x0002;
pub const SPE_POINT_TO_MANY_POINTS: u32 = 0x0004;
pub const SPE_TARGET_REACH_INSTANT: u32 = 0x0008;
pub const SPE_TARGET_REACH_NEED_TIME: u32 = 0x0010;
/// 與 `SPE_TARGET_REACH_NEED_TIME` 同值。
pub const SPE_CREATES_PROJECTILE: u32 = 0x0010;
pub const SPE_RANGE_DAMAGE_ON_REACH: u32 = 0x0020;
/// 忽略準確度。
pub const SPE_SHOOTS_WHILE_NO_TARGET: u32 = 0x0040;
pub const SPE_USES_AMMO: u32 = 0x0080;
pub const SPE_CHANGE_ATTRIBUTE: u32 = 0x0100;
pub const SPE_SELF_DESTRUCTION: u32 = 0x0200;
pub const SPE_TARGET_PED_ONLY: u32 = 0x0400;
pub const SPE_CAN_SHOOT: u32 = 0x0800;
/// 自動武器可連續射擊。
pub const SPE_AUTOMATIC: u32 = 0x1000;

// ---- 各武器的 shot property 組合（`Weapon::WeaponShotPropertyType`）----

pub const WSPT_NONE: u32 = 0;
pub const WSPT_PERSUADATRON: u32 = 0;
pub const WSPT_PISTOL: u32 =
    SPE_POINT_TO_POINT | SPE_TARGET_REACH_INSTANT | SPE_USES_AMMO | SPE_CAN_SHOOT;
pub const WSPT_GAUSS_GUN: u32 = SPE_POINT_TO_POINT
    | SPE_TARGET_REACH_NEED_TIME
    | SPE_USES_AMMO
    | SPE_RANGE_DAMAGE_ON_REACH
    | SPE_CAN_SHOOT;
pub const WSPT_SHOTGUN: u32 =
    SPE_POINT_TO_MANY_POINTS | SPE_TARGET_REACH_INSTANT | SPE_USES_AMMO | SPE_CAN_SHOOT;
pub const WSPT_UZI: u32 =
    SPE_POINT_TO_POINT | SPE_TARGET_REACH_INSTANT | SPE_USES_AMMO | SPE_CAN_SHOOT | SPE_AUTOMATIC;
pub const WSPT_MINIGUN: u32 = SPE_POINT_TO_MANY_POINTS
    | SPE_TARGET_REACH_INSTANT
    | SPE_USES_AMMO
    | SPE_CAN_SHOOT
    | SPE_AUTOMATIC;
pub const WSPT_LASER: u32 = SPE_POINT_TO_POINT
    | SPE_TARGET_REACH_INSTANT
    | SPE_RANGE_DAMAGE_ON_REACH
    | SPE_USES_AMMO
    | SPE_CAN_SHOOT;
pub const WSPT_FLAMER: u32 =
    SPE_POINT_TO_POINT | SPE_TARGET_REACH_NEED_TIME | SPE_USES_AMMO | SPE_CAN_SHOOT | SPE_AUTOMATIC;
pub const WSPT_LONG_RANGE: u32 =
    SPE_POINT_TO_POINT | SPE_TARGET_REACH_INSTANT | SPE_USES_AMMO | SPE_CAN_SHOOT;
pub const WSPT_SCANNER: u32 = SPE_OWNER | SPE_CHANGE_ATTRIBUTE;
pub const WSPT_MEDIKIT: u32 = SPE_OWNER | SPE_USES_AMMO;
pub const WSPT_TIME_BOMB: u32 = SPE_SHOOTS_WHILE_NO_TARGET
    | SPE_TARGET_REACH_INSTANT
    | SPE_RANGE_DAMAGE_ON_REACH
    | SPE_SELF_DESTRUCTION;
pub const WSPT_ACCESS_CARD: u32 = SPE_OWNER | SPE_CHANGE_ATTRIBUTE;
pub const WSPT_ENERGY_SHIELD: u32 = SPE_OWNER | SPE_CHANGE_ATTRIBUTE | SPE_USES_AMMO;

/// 對應 `Weapon::SearchTargetMask::stm_AllObjects`：行人、車輛、靜態物件、武器的 nature 聯集。
pub const STM_ALL_OBJECTS: i32 = ObjectNature::Ped as i32
    | ObjectNature::Vehicle as i32
    | ObjectNature::Static as i32
    | ObjectNature::Weapon as i32;

/// 讀取 `weapons.dat` 失敗。C++ 在 `initFromConfig` 捕捉例外後記錄錯誤，其餘欄位維持未初始化。
#[derive(Debug, Error)]
pub enum WeaponError {
    #[error("Cannot load weapon {weapon_type} : {key}")]
    MissingKey { weapon_type: i32, key: String },
}

/// 對應 C++ `Weapon`：武器類別。資料建立後不再變動。
#[derive(Debug, Clone)]
pub struct Weapon {
    name: String,
    small_icon: i32,
    big_icon: i32,
    /// 武器售價。
    cost: i32,
    /// 補彈售價。
    ammo_cost: i32,
    /// 彈藥容量。不用彈藥的武器為 0。
    ammo_capacity: i32,
    range: i32,
    dmg_per_shot: i32,
    /// 排序射擊武器優劣用。
    rank: i32,
    weapon_type: WeaponType,
    dmg_type: DamageType,
    ammo_per_shot: i32,
    /// 單次射擊所需時間。
    time_for_shot: u32,
    /// 讓武器可射擊所需時間。
    time_reload: i32,
    shot_property: u32,
    range_dmg: i32,
    /// 有些武器的射擊範圍較寬。
    shot_angle: f64,
    /// 幹員的準確度乘上這個值，再套用到 `shot_angle`。
    shot_accuracy: f64,
    /// 只有投射物（高斯槍、火焰槍）有。
    shot_speed: i32,
    /// 消耗一發彈藥造成幾次命中。
    impacts_per_ammo: i32,
    /// 重量影響幹員速度。
    weight: i32,
    /// 兩次射擊間隔，只有自動武器用。
    fire_rate: i32,
    idx: WeaponAnimIndex,
    anim: i32,
    impact_anims: ImpactAnims,
    sample: InGameSample,
}

/// 對應 `Weapon` 建構子裡依武器類型設定的那幾個欄位。
struct TypeTraits {
    idx: WeaponAnimIndex,
    sample: InGameSample,
    dmg_type: DamageType,
    shot_property: u32,
    impact_anims: ImpactAnims,
}

fn type_traits(w_type: WeaponType) -> TypeTraits {
    use DamageType as D;
    use InGameSample as S;
    use SfxType as F;
    use WeaponAnimIndex as A;

    let t = |idx,
             sample,
             dmg_type,
             shot_property,
             ground_hit,
             object_hit,
             trace_anim,
             rd_anim: SfxType| TypeTraits {
        idx,
        sample,
        dmg_type,
        shot_property,
        impact_anims: ImpactAnims {
            ground_hit,
            object_hit,
            trace_anim,
            rd_anim: rd_anim as i32,
        },
    };

    match w_type {
        WeaponType::Pistol => t(
            A::PistolAnim,
            S::Pistol,
            D::Bullet,
            WSPT_PISTOL,
            F::BulletHit,
            F::BulletHit,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::Minigun => t(
            A::MinigunAnim,
            S::Minigun,
            D::Bullet,
            WSPT_MINIGUN,
            F::BulletHit,
            F::BulletHit,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::Flamer => t(
            A::FlamerAnim,
            S::Flame,
            D::Burn,
            WSPT_FLAMER,
            F::FlamerFire,
            F::FlamerFire,
            F::FlamerFire,
            F::Unknown,
        ),
        WeaponType::LongRange => t(
            A::LongRangeAnim,
            S::Longrange,
            D::Bullet,
            WSPT_LONG_RANGE,
            F::BulletHit,
            F::BulletHit,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::EnergyShield => t(
            A::EnergyShieldAnim,
            S::NoSound,
            D::None,
            WSPT_ENERGY_SHIELD,
            F::Unknown,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::Uzi => t(
            A::UziAnim,
            S::Uzi,
            D::Bullet,
            WSPT_UZI,
            F::BulletHit,
            F::BulletHit,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::Laser => t(
            A::LaserAnim,
            S::Laser,
            D::Laser,
            WSPT_LASER,
            F::FireLongSmoke,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::GaussGun => t(
            A::GaussAnim,
            S::Gaussgun,
            D::Explosion,
            WSPT_GAUSS_GUN,
            F::ExplosionFire,
            F::ExplosionBall,
            F::Smoke,
            F::LargeFire,
        ),
        WeaponType::Shotgun => t(
            A::ShotgunAnim,
            S::Shotgun,
            D::Bullet,
            WSPT_SHOTGUN,
            F::BulletHit,
            F::BulletHit,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::MediKit => t(
            A::UnarmedAnim,
            S::NoSound,
            D::None,
            WSPT_MEDIKIT,
            F::Unknown,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::Scanner => t(
            A::UnarmedAnim,
            S::NoSound,
            D::None,
            WSPT_SCANNER,
            F::Unknown,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::AccessCard => t(
            A::UnarmedAnim,
            S::NoSound,
            D::None,
            WSPT_ACCESS_CARD,
            F::Unknown,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
        WeaponType::TimeBomb => t(
            A::UnarmedAnim,
            S::Explosion,
            D::Explosion,
            WSPT_TIME_BOMB,
            F::ExplosionFire,
            F::ExplosionBall,
            F::Unknown,
            F::ExplosionFire,
        ),
        WeaponType::Persuadatron => t(
            A::UnarmedAnim,
            S::Persuade,
            D::Persuasion,
            WSPT_PERSUADATRON,
            F::Unknown,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
        // C++ 的 default 分支只印除錯訊息，欄位未初始化；Rust 取零值。
        WeaponType::Unknown => t(
            A::UnarmedAnim,
            S::NoSound,
            D::None,
            WSPT_NONE,
            F::Unknown,
            F::Unknown,
            F::Unknown,
            F::Unknown,
        ),
    }
}

impl Weapon {
    /// 對應 `Weapon(w_type, conf)`。`conf` 是 `ref/weapons.dat`，名稱透過 `ctx` 的語言檔轉成顯示文字。
    ///
    /// 必要的鍵（`name`、`icon.small`、`icon.big`、`cost`、`range`、`anim`、`weight`）缺少時回傳 [`WeaponError`]。
    /// C++ 在這個情況記錄錯誤後繼續，剩餘欄位未初始化；`WeaponManager` 對應 C++ `loadWeapon` 回 NULL 的行為。
    pub fn new(
        w_type: WeaponType,
        conf: &ConfigFile,
        ctx: &AppContext,
    ) -> Result<Weapon, WeaponError> {
        let tr = type_traits(w_type);
        let type_as_int = w_type as i32;
        let key = |suffix: &str| format!("weapon.{}.{}", type_as_int, suffix);
        let required = |suffix: &str| -> Result<String, WeaponError> {
            let k = key(suffix);
            if conf.key_exists(&k) {
                Ok(k)
            } else {
                Err(WeaponError::MissingKey {
                    weapon_type: type_as_int,
                    key: k,
                })
            }
        };
        // 必要的鍵：先確認存在，再讀值（讀值本身不會失敗）
        let req_str = |suffix: &str| -> Result<String, WeaponError> {
            Ok(conf.read_or(&required(suffix)?, String::new()))
        };
        let req_i32 = |suffix: &str| -> Result<i32, WeaponError> {
            Ok(conf.read_or(&required(suffix)?, 0i32))
        };

        // 讀取順序與 C++ 相同，缺少必要鍵時回報的就是 C++ 記錄的那一個
        let name = ctx.get_message(&req_str("name")?);
        let small_icon = req_i32("icon.small")?;
        let big_icon = req_i32("icon.big")?;
        let cost = req_i32("cost")?;
        let ammo_capacity = conf.read_or(&key("ammo.nb"), 0i32);
        let ammo_cost = conf.read_or(&key("ammo.price"), 0i32);
        let range = req_i32("range")?;
        let rank = conf.read_or(&key("rank"), -1i32);
        let anim = req_i32("anim")?;
        let ammo_per_shot = conf.read_or(&key("ammopershot"), 0i32);
        let time_for_shot = conf.read_or(&key("timeforshot"), 0u32);
        let time_reload = conf.read_or(&key("timereload"), 0i32);
        let range_dmg = conf.read_or(&key("damagerange"), 0i32);
        let shot_angle = conf.read_or(&key("shotangle"), 0.0f64);
        let shot_accuracy = conf.read_or(&key("shotaccuracy"), 0.0f64);
        let shot_speed = conf.read_or(&key("shotspeed"), 0i32);
        let dmg_per_shot = conf.read_or(&key("dmg_per_shot"), 0i32);
        let impacts_per_ammo = conf.read_or(&key("ammo.impactNb"), 0i32);
        let weight = req_i32("weight")?;
        let fire_rate = conf.read_or(&key("auto.fire_rate"), 0i32);

        Ok(Weapon {
            name,
            small_icon,
            big_icon,
            cost,
            ammo_cost,
            ammo_capacity,
            range,
            dmg_per_shot,
            rank,
            weapon_type: w_type,
            dmg_type: tr.dmg_type,
            ammo_per_shot,
            time_for_shot,
            time_reload,
            shot_property: tr.shot_property,
            range_dmg,
            shot_angle,
            shot_accuracy,
            shot_speed,
            impacts_per_ammo,
            weight,
            fire_rate,
            idx: tr.idx,
            anim,
            impact_anims: tr.impact_anims,
            sample: tr.sample,
        })
    }

    pub fn get_type(&self) -> WeaponType {
        self.weapon_type
    }

    pub fn get_name(&self) -> &str {
        &self.name
    }

    pub fn get_small_icon_id(&self) -> i32 {
        self.small_icon
    }

    pub fn get_big_icon_id(&self) -> i32 {
        self.big_icon
    }

    /// 武器在地面時的動畫 id。
    pub fn on_ground_animation_id(&self) -> i32 {
        self.anim
    }

    pub fn cost(&self) -> i32 {
        self.cost
    }

    /// 武器可裝的最大彈藥。
    pub fn ammo_capacity(&self) -> i32 {
        self.ammo_capacity
    }

    pub fn ammo_cost(&self) -> i32 {
        self.ammo_cost
    }

    pub fn range(&self) -> i32 {
        self.range
    }

    pub fn damage_per_shot(&self) -> i32 {
        self.dmg_per_shot
    }

    pub fn ammo_per_shot(&self) -> i32 {
        self.ammo_per_shot
    }

    pub fn time_for_shot(&self) -> u32 {
        self.time_for_shot
    }

    pub fn reload_time(&self) -> i32 {
        self.time_reload
    }

    pub fn range_dmg(&self) -> i32 {
        self.range_dmg
    }

    pub fn shot_angle(&self) -> f64 {
        self.shot_angle
    }

    /// 對應 C++ 的拼字 `shotAcurracy()`。
    pub fn shot_accuracy(&self) -> f64 {
        self.shot_accuracy
    }

    pub fn shot_speed(&self) -> i32 {
        self.shot_speed
    }

    pub fn impacts_per_ammo(&self) -> i32 {
        self.impacts_per_ammo
    }

    /// 兩次射擊的間隔。
    pub fn fire_rate(&self) -> i32 {
        self.fire_rate
    }

    pub fn rank(&self) -> i32 {
        self.rank
    }

    pub fn weight(&self) -> i32 {
        self.weight
    }

    pub fn get_sound(&self) -> InGameSample {
        self.sample
    }

    /// 選擇器圖示：小圖示 28（能量護盾）對應 1618，其餘為 `小圖示 - 14 + 1602`。
    pub fn selector(&self) -> i32 {
        if self.small_icon == 28 {
            1618
        } else {
            self.small_icon - 14 + 1602
        }
    }

    pub fn index(&self) -> WeaponAnimIndex {
        self.idx
    }

    pub fn dmg_type(&self) -> DamageType {
        self.dmg_type
    }

    pub fn can_shoot(&self) -> bool {
        (self.shot_property & SPE_CAN_SHOOT) != 0
    }

    /// `WeaponShotPropertyType` 位元組合。
    pub fn shot_property(&self) -> u32 {
        self.shot_property
    }

    pub fn impact_anims(&self) -> &ImpactAnims {
        &self.impact_anims
    }

    pub fn uses_ammo(&self) -> bool {
        (self.shot_property() & SPE_USES_AMMO) != 0
    }

    /// 自動武器：玩家可按住滑鼠連續射擊。
    pub fn is_automatic(&self) -> bool {
        (self.shot_property() & SPE_AUTOMATIC) != 0
    }

    /// 補滿彈藥的費用。
    pub fn calculate_reloading_cost(&self, remaining_ammo: i32) -> i32 {
        (self.ammo_capacity - remaining_ammo) * self.ammo_cost
    }
}

/// 對應 C++ `Weapon::operator==`：只比武器類型。
impl PartialEq for Weapon {
    fn eq(&self, other: &Weapon) -> bool {
        self.weapon_type == other.weapon_type
    }
}

/// 對應 C++ `WeaponInstance`：一把實際存在的武器。值型別，`Clone`。
///
/// 任務外放在 `Agent` 的庫存；任務中放進 `Mission::weapons`，地上的另外登記在 `Mission::weapons_on_ground`。
#[derive(Debug, Clone, PartialEq)]
pub struct WeaponInstance {
    /// C++ 物件的 `id_`，來自 `IdCounters::weapon_id_cnt`。與 `Mission::weapons` 的索引不同，對拍比對的是這個值。
    /// 與 `base.id` 相同。
    pub obj_id: u16,
    /// 地圖物件欄位（位置、尺寸、方向、動畫、可繪製旗標）。放進庫存時設為不可繪製。
    pub(crate) base: MapObjectBase,
    /// 生命值，建構時兩者都是 1。時限炸彈爆炸後歸 0。
    pub(crate) shootable: ShootableData,
    pub(crate) class: Arc<Weapon>,
    /// 持有者。庫存移除時清成 `None`。
    pub(crate) owner: Option<PedId>,
    pub(crate) ammo_remaining: i32,
    /// 時限炸彈、護盾要由事件啟動。
    pub(crate) activated: bool,
    /// 護盾耗彈用的累計時間。C++ 沒有初始化，Rust 取 0（`fire` 啟動護盾時也會歸零）。
    pub(crate) shield_time_used: i32,
    /// 時限炸彈的滴答聲，週期 `reloadTime()`。
    pub(crate) bomb_sound_timer: Timer,
    /// 時限炸彈的爆炸倒數，週期 `timeForShot()`。
    pub(crate) bomb_explosion_timer: Timer,
    /// 火焰槍轉動落點方向的計時器（180 ms）。
    pub(crate) flamer_timer: Timer,
    /// 放在地上時播放的動畫在動畫播放器內的編號。
    on_ground_anim: u16,
}

impl MapObject for WeaponInstance {
    fn base(&self) -> &MapObjectBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MapObjectBase {
        &mut self.base
    }
}

impl ShootableMapObject for WeaponInstance {
    fn shootable(&self) -> &ShootableData {
        &self.shootable
    }

    fn shootable_mut(&mut self) -> &mut ShootableData {
        &mut self.shootable
    }
}

impl WeaponInstance {
    /// 對應 `WeaponInstance::createInstance(pWeaponClass, remainingAmmo = -1)`：取下一個 `obj_id`。
    /// `remaining_ammo` 為 -1 時裝滿。
    pub fn create_instance(
        class: &Arc<Weapon>,
        remaining_ammo: i32,
        counters: &mut IdCounters,
    ) -> WeaponInstance {
        WeaponInstance::new(Arc::clone(class), counters.next_weapon_id(), remaining_ammo)
    }

    /// 對應 `WeaponInstance(w, id, pMap, remainingAmmo = -1)`。
    pub fn new(class: Arc<Weapon>, obj_id: u16, remaining_ammo: i32) -> WeaponInstance {
        let ammo_remaining = if remaining_ammo == -1 {
            class.ammo_capacity()
        } else {
            remaining_ammo
        };
        // `Timer` 的最大值是 uint32_t；reloadTime() 是 int，C++ 隱含轉換
        let bomb_sound_timer = Timer::new(class.reload_time() as u32);
        let bomb_explosion_timer = Timer::new(class.time_for_shot());
        let mut base = MapObjectBase::new(obj_id, ObjectNature::Weapon);
        if class.get_type() == WeaponType::TimeBomb || class.get_type() == WeaponType::Flamer {
            base.set_size(32, 32, 32);
        }
        // C++ 的 addAnimation 參數是 uint16_t，int 隱含截斷
        let on_ground_anim = base.anim.add_animation_with(class.on_ground_animation_id() as u16, AnimationMode::Loop, 8, 0);
        WeaponInstance {
            obj_id,
            base,
            shootable: ShootableData { health: 1, start_health: 1 },
            class,
            owner: None,
            ammo_remaining,
            activated: false,
            shield_time_used: 0,
            bomb_sound_timer,
            bomb_explosion_timer,
            flamer_timer: Timer::new(180),
            on_ground_anim,
        }
    }

    /// 武器類別。
    pub fn get_class(&self) -> &Arc<Weapon> {
        &self.class
    }

    pub fn is_instance_of(&self, weapon_type: WeaponType) -> bool {
        self.class.get_type() == weapon_type
    }

    pub fn has_same_type_as(&self, other_weapon: &WeaponInstance) -> bool {
        self.class.get_type() == other_weapon.get_class().get_type()
    }

    pub fn set_owner(&mut self, owner: Option<PedId>) {
        self.owner = owner;
    }

    pub fn owner(&self) -> Option<PedId> {
        self.owner
    }

    pub fn has_owner(&self) -> bool {
        self.owner.is_some()
    }

    pub fn ammo_remaining(&self) -> i32 {
        self.ammo_remaining
    }

    pub fn name(&self) -> &str {
        self.class.get_name()
    }

    pub fn range(&self) -> i32 {
        self.class.range()
    }

    pub fn ammo_capacity(&self) -> i32 {
        self.class.ammo_capacity()
    }

    pub fn rank(&self) -> i32 {
        self.class.rank()
    }

    pub fn get_weight(&self) -> i32 {
        self.class.weight()
    }

    pub fn shot_property(&self) -> u32 {
        self.class.shot_property()
    }

    pub fn index(&self) -> WeaponAnimIndex {
        self.class.index()
    }

    pub fn uses_ammo(&self) -> bool {
        (self.shot_property() & SPE_USES_AMMO) != 0
    }

    pub fn can_shoot(&self) -> bool {
        self.class.can_shoot()
    }

    pub fn dmg_type(&self) -> DamageType {
        self.class.dmg_type()
    }

    /// 掃描器不能被選取。
    pub fn is_selectable(&self) -> bool {
        self.class.get_type() != WeaponType::Scanner
    }

    pub fn needs_reloading(&self) -> bool {
        self.class.ammo_capacity() > self.ammo_remaining
    }

    pub fn reload(&mut self) {
        self.ammo_remaining = self.class.ammo_capacity();
    }

    pub fn activate(&mut self) {
        self.activated = true;
    }

    pub fn deactivate(&mut self) {
        self.activated = false;
    }

    pub fn is_activated(&self) -> bool {
        self.activated
    }

    pub fn is_drawable(&self) -> bool {
        self.base.is_drawable()
    }

    pub fn set_drawable(&mut self, drawable: bool) {
        self.base.set_drawable(drawable);
    }

    /// 地上動畫在動畫播放器內的編號。
    pub fn on_ground_animation(&self) -> u16 {
        self.on_ground_anim
    }

    /// 對應 `playOnGroundAnimation()`。
    pub fn play_on_ground_animation(&mut self, anim_mgr: &AnimationManager) {
        self.base.play(anim_mgr, self.on_ground_anim);
    }

    /// 對應 `WeaponInstance::draw`。
    pub fn draw(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D) {
        self.base.anim.draw(canvas, anim_mgr, &self.base.add_offs(screen_pos), 0);
    }

    /// 計算經過時間內護盾消耗的彈藥，回傳彈藥是否耗盡。
    ///
    /// 數值型別照 C++：`shieldTimeUsed_` 是 `int`，與 `uint32_t` 混算時以無號處理。
    /// `timeForShot()` 或 `ammoPerShot()` 為 0 時 C++ 會除以零當機，Rust 版略過消耗。
    pub fn consume_ammo_for_energy_shield(&mut self, elapsed: u32) -> bool {
        let time_for_shot = self.class.time_for_shot();
        self.shield_time_used = (self.shield_time_used as u32).wrapping_add(elapsed) as i32;

        if self.ammo_remaining > 0 && (self.shield_time_used as u32) >= time_for_shot {
            let ammo_per_shot = self.class.ammo_per_shot();
            if time_for_shot == 0 || ammo_per_shot == 0 {
                log::error!(target: "WeaponInstance", "consumeAmmoForEnergyShield: 除數為 0（timeForShot={time_for_shot}, ammoPerShot={ammo_per_shot}）");
                return self.ammo_remaining == 0;
            }
            // 這裡的 time for shot 是消耗彈藥的時間單位，沒有重新裝填的時間
            let mut remaining_shots = self.ammo_remaining / ammo_per_shot;
            if self.ammo_remaining % ammo_per_shot != 0 {
                remaining_shots += 1;
            }

            // 依經過的時間要射幾次
            let mut effective_shots = ((self.shield_time_used as u32) / time_for_shot) as i32;
            self.shield_time_used = ((self.shield_time_used as u32) % time_for_shot) as i32;

            if effective_shots > remaining_shots {
                effective_shots = remaining_shots;
                self.shield_time_used = 0;
            }

            self.ammo_remaining -= effective_shots * ammo_per_shot;
            if self.ammo_remaining < 0 {
                self.ammo_remaining = 0;
            }
        }
        self.ammo_remaining == 0
    }
}

impl Mission {
    /// 對應 `WeaponInstance::animate`（`MapObject::animate`）：`doUpdateState` 後更新動畫。武器沒有覆寫 `handleAnimationEnded`。
    pub(crate) fn weapon_animate(&mut self, wid: WeaponId, elapsed: u32, env: &mut SimEnv<'_>) {
        self.weapon_do_update_state(wid, elapsed, env);
        self.weapons[wid.index()].base.anim.handle_tick(elapsed);
    }

    /// 對應 `WeaponInstance::doUpdateState`：啟動中的時限炸彈發出滴答聲，倒數結束時引爆。
    pub(crate) fn weapon_do_update_state(&mut self, wid: WeaponId, elapsed: u32, env: &mut SimEnv<'_>) {
        let w = &mut self.weapons[wid.index()];
        if w.is_instance_of(WeaponType::TimeBomb) && w.activated {
            if w.bomb_sound_timer.update(elapsed) {
                self.sounds.push(InGameSample::Timebomb);
            }
            if self.weapons[wid.index()].bomb_explosion_timer.update(elapsed) {
                let mut dmg = DamageToInflict::default();
                self.weapon_fire(wid, &mut dmg, elapsed, env);
            }
        }
    }

    /// 對應 `WeaponInstance::playSound`：推入武器的音效。
    pub fn weapon_play_sound(&mut self, wid: WeaponId) {
        let s = self.weapons[wid.index()].class.get_sound();
        self.sounds.push(s);
    }

    /// 對應 `WeaponInstance::fire`：依武器類型產生射擊效果並扣彈藥。
    ///
    /// 射擊效果（高斯槍與火焰槍的投射物、爆炸、立即命中）屬 `shot.rs`。
    /// C++ 的醫療包與護盾以 `d_owner`／`pOwner_` 解參考，為空時當機；Rust 版略過。
    pub fn weapon_fire(&mut self, wid: WeaponId, dmg: &mut DamageToInflict, elapsed: u32, env: &mut SimEnv<'_>) {
        let mut update_stats = true;
        let wtype = self.weapons[wid.index()].class.get_type();
        match wtype {
            WeaponType::MediKit => {
                if let Some(owner) = dmg.d_owner
                    && let Some(s) = self.shootable_mut(owner)
                {
                    s.reset_health();
                }
                update_stats = false;
            }
            WeaponType::GaussGun => {
                self.add_gauss_gun_shot(dmg, env);
            }
            WeaponType::Flamer => {
                let a = &mut dmg.aimed_loc_w;
                match self.weapons[wid.index()].base.direction() {
                    0 => a.y += 160,
                    1 => {
                        a.x += 96;
                        a.y += 96;
                    }
                    2 => a.x += 160,
                    3 => {
                        a.x += 96;
                        a.y -= 96;
                    }
                    4 => a.y -= 160,
                    5 => {
                        a.x -= 96;
                        a.y -= 96;
                    }
                    6 => a.x -= 160,
                    7 => {
                        a.x -= 96;
                        a.y += 96;
                    }
                    _ => {}
                }
                self.add_flamer_shot(dmg, env);
                let w = &mut self.weapons[wid.index()];
                if w.flamer_timer.update(elapsed) {
                    let d = (w.base.direction() + 1) % 8;
                    w.base.set_direction(d);
                }
            }
            WeaponType::TimeBomb => {
                update_stats = false;
                let w = &mut self.weapons[wid.index()];
                w.set_drawable(false);
                w.shootable.health = 0;
                w.deactivate();
                let (range, value) = (w.class.range_dmg() as f64, w.class.damage_per_shot());
                self.create_explosion(env, ObjRef::Weapon(wid), range, value);
            }
            WeaponType::EnergyShield => {
                let w = &mut self.weapons[wid.index()];
                w.shield_time_used = 0;
                if let Some(owner) = w.owner {
                    self.peds[owner.index()].set_energy_activated(true);
                }
                return;
            }
            _ => {
                self.inflict_instant_impact(dmg, env);
            }
        }
        let w = &mut self.weapons[wid.index()];
        let ammo_used = w.class.ammo_per_shot();
        w.ammo_remaining -= ammo_used;
        if w.ammo_remaining < 0 {
            w.ammo_remaining = 0;
        }
        if update_stats
            && let Some(owner) = w.owner
            && self.peds[owner.index()].is_our_agent()
        {
            self.stats.incr_shots(1);
        }
    }

    /// 對應 `WeaponInstance::handleHit`：時限炸彈被雷射、子彈或爆炸打中時引爆。
    pub fn weapon_handle_hit(&mut self, wid: WeaponId, d: &mut DamageToInflict, env: &mut SimEnv<'_>) {
        let w = &self.weapons[wid.index()];
        if w.is_instance_of(WeaponType::TimeBomb)
            && w.shootable.health > 0
            && matches!(d.dtype, DamageType::Laser | DamageType::Bullet | DamageType::Explosion)
        {
            self.weapon_fire(wid, d, 0, env);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::test_support::{fnv1a64, test_ctx_en, weapon, weapons_conf};

    /// 與 C++ 對拍程式相同的順序（`WeaponManager::reset` 建立武器的順序）。
    const ALL: [WeaponType; 14] = [
        WeaponType::Persuadatron,
        WeaponType::Pistol,
        WeaponType::Shotgun,
        WeaponType::Uzi,
        WeaponType::Scanner,
        WeaponType::MediKit,
        WeaponType::Minigun,
        WeaponType::Flamer,
        WeaponType::LongRange,
        WeaponType::EnergyShield,
        WeaponType::Laser,
        WeaponType::GaussGun,
        WeaponType::AccessCard,
        WeaponType::TimeBomb,
    ];

    #[test]
    fn loads_all_fourteen_weapons_with_expected_fields() {
        let ctx = test_ctx_en();
        let conf = weapons_conf();
        let weapons: Vec<Weapon> = ALL
            .iter()
            .map(|&t| Weapon::new(t, &conf, &ctx).unwrap())
            .collect();
        assert_eq!(weapons.len(), 14);

        let pistol = &weapons[1];
        assert_eq!(pistol.get_type(), WeaponType::Pistol);
        assert_eq!(pistol.ammo_capacity(), 13);
        assert_eq!(pistol.range(), 1280);
        assert_eq!(pistol.cost(), 0);
        assert_eq!(pistol.rank(), 1);
        assert_eq!(pistol.weight(), 1);
        assert_eq!(pistol.on_ground_animation_id(), 368);
        assert_eq!(pistol.time_for_shot(), 200);
        assert_eq!(pistol.reload_time(), 600);
        assert_eq!(pistol.damage_per_shot(), 2);
        assert_eq!(pistol.shot_angle(), 5.0);
        assert_eq!(pistol.shot_accuracy(), 0.9);
        assert_eq!(pistol.shot_property(), WSPT_PISTOL);
        assert_eq!(pistol.dmg_type(), DamageType::Bullet);
        assert_eq!(pistol.index(), WeaponAnimIndex::PistolAnim);
        assert!(pistol.can_shoot() && pistol.uses_ammo() && !pistol.is_automatic());
        assert_eq!(pistol.selector(), 1603);

        // 缺 `rank` 鍵的武器取預設 -1
        assert_eq!(weapons[0].rank(), -1);
        assert_eq!(weapons[0].get_type(), WeaponType::Persuadatron);
        // 能量護盾的選擇器是特例
        assert_eq!(weapons[9].selector(), 1618);
        // 自動武器
        assert!(
            weapons[3].is_automatic() && weapons[6].is_automatic() && weapons[7].is_automatic()
        );
        // 補彈費用：（容量 - 剩餘）乘單價
        let shotgun = &weapons[2];
        assert_eq!(
            shotgun.calculate_reloading_cost(0),
            shotgun.ammo_capacity() * shotgun.ammo_cost()
        );
        assert_eq!(shotgun.calculate_reloading_cost(shotgun.ammo_capacity()), 0);
        // 類別比較只看武器類型
        assert_eq!(
            weapons[1],
            weapon(&ctx, WeaponType::Pistol).as_ref().clone()
        );
        assert_ne!(weapons[1], weapons[2]);
    }

    /// 對拍：C++ 參考版對同一份 `weapons.dat` 的欄位傾印，只比長度與 FNV-1a 64 雜湊。
    #[test]
    fn field_dump_matches_cpp_reference() {
        let ctx = test_ctx_en();
        let conf = weapons_conf();
        let mut out = String::new();
        for t in ALL {
            let w = Weapon::new(t, &conf, &ctx).unwrap();
            let ia = w.impact_anims();
            out.push_str(&format!(
                "type={} name={} small={} big={} anim={} cost={} ammo={} ammocost={} range={} dmg={} aps={} tfs={} reload={} rd={} \
                 angle={:016x} acc={:016x} speed={} ipa={} fr={} rank={} weight={} sound={} selector={} idx={} dmgtype={} sp={} \
                 gh={} oh={} tr={} rda={} usesammo={} auto={} canshoot={} cost_reload=[",
                w.get_type() as i32,
                w.get_name(),
                w.get_small_icon_id(),
                w.get_big_icon_id(),
                w.on_ground_animation_id(),
                w.cost(),
                w.ammo_capacity(),
                w.ammo_cost(),
                w.range(),
                w.damage_per_shot(),
                w.ammo_per_shot(),
                w.time_for_shot(),
                w.reload_time(),
                w.range_dmg(),
                w.shot_angle().to_bits(),
                w.shot_accuracy().to_bits(),
                w.shot_speed(),
                w.impacts_per_ammo(),
                w.fire_rate(),
                w.rank(),
                w.weight(),
                w.get_sound() as i32,
                w.selector(),
                w.index() as i32,
                w.dmg_type().bits(),
                w.shot_property(),
                ia.ground_hit as i32,
                ia.object_hit as i32,
                ia.trace_anim as i32,
                ia.rd_anim,
                i32::from(w.uses_ammo()),
                i32::from(w.is_automatic()),
                i32::from(w.can_shoot()),
            ));
            let mut a = 0;
            while a <= w.ammo_capacity() + 2 && a < 40 {
                out.push_str(&format!("{},", w.calculate_reloading_cost(a)));
                a += 1;
            }
            out.push_str("]\n");
        }
        assert_eq!(out.len(), 5357);
        assert_eq!(fnv1a64(out.as_bytes()), 0x99ec_62cd_f2c4_a014);
    }

    #[test]
    fn missing_required_key_is_an_error() {
        let ctx = test_ctx_en();
        let mut conf = ConfigFile::new();
        conf.add("weapon.1.name", "WEAPON_PISTOL");
        conf.add("weapon.1.icon.small", 15);
        // icon.big 缺少
        let err = Weapon::new(WeaponType::Pistol, &conf, &ctx).unwrap_err();
        assert!(matches!(
            err,
            WeaponError::MissingKey { weapon_type: 1, .. }
        ));
        assert!(err.to_string().contains("weapon.1.icon.big"));
    }

    #[test]
    fn instance_ids_come_from_counters_and_ammo_defaults_to_capacity() {
        let ctx = test_ctx_en();
        let pistol = weapon(&ctx, WeaponType::Pistol);
        let mut counters = IdCounters::default();
        let a = WeaponInstance::create_instance(&pistol, -1, &mut counters);
        let b = WeaponInstance::create_instance(&pistol, 3, &mut counters);
        assert_eq!((a.obj_id, b.obj_id), (0, 1));
        assert_eq!(counters.weapon_id_cnt, 2);
        assert_eq!((a.ammo_remaining(), b.ammo_remaining()), (13, 3));
        assert!(!a.needs_reloading() && b.needs_reloading());
        assert!(a.has_same_type_as(&b) && a.is_instance_of(WeaponType::Pistol));
        let mut b2 = b.clone();
        b2.reload();
        assert_eq!(b2.ammo_remaining(), 13);
        assert!(!b2.has_owner() && b2.is_drawable() && !b2.is_activated());
        b2.activate();
        assert!(b2.is_activated());
        b2.deactivate();
        assert!(!b2.is_activated());
    }

    #[test]
    fn scanner_is_not_selectable() {
        let ctx = test_ctx_en();
        let mut counters = IdCounters::default();
        let scanner =
            WeaponInstance::create_instance(&weapon(&ctx, WeaponType::Scanner), -1, &mut counters);
        let pistol =
            WeaponInstance::create_instance(&weapon(&ctx, WeaponType::Pistol), -1, &mut counters);
        assert!(!scanner.is_selectable());
        assert!(pistol.is_selectable());
    }

    #[test]
    fn energy_shield_consumes_ammo_per_time_unit() {
        // 護盾：容量 200、每次耗 1、時間單位 75 ms
        let ctx = test_ctx_en();
        let mut counters = IdCounters::default();
        let mut shield = WeaponInstance::create_instance(
            &weapon(&ctx, WeaponType::EnergyShield),
            -1,
            &mut counters,
        );
        assert_eq!(shield.ammo_remaining(), 200);
        assert!(!shield.consume_ammo_for_energy_shield(74));
        assert_eq!(shield.ammo_remaining(), 200);
        assert!(!shield.consume_ammo_for_energy_shield(1));
        assert_eq!(shield.ammo_remaining(), 199);
        // 1000 ms：13 次，剩 25 ms 留到下次
        assert!(!shield.consume_ammo_for_energy_shield(1000));
        assert_eq!(shield.ammo_remaining(), 186);
        assert!(!shield.consume_ammo_for_energy_shield(49));
        assert_eq!(shield.ammo_remaining(), 186);
        assert!(!shield.consume_ammo_for_energy_shield(1));
        assert_eq!(shield.ammo_remaining(), 185);
        // 時間夠多：彈藥耗盡
        assert!(shield.consume_ammo_for_energy_shield(1_000_000));
        assert_eq!(shield.ammo_remaining(), 0);
    }
}
