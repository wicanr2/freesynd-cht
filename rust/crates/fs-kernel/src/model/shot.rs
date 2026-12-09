// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/shot.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/model/shot.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 射擊、爆炸與投射物。C++ 的 `Shot` 類別階層（`InstantImpactShot`、`Explosion`、`GaussGunShot`、`FlamerShot`）改成：
//!
//! - 立即命中與爆炸不留在任務中，寫成 `impl Mission` 方法（[`Mission::inflict_instant_impact`]、[`Mission::create_explosion`]）。
//! - 投射物存在 `Mission::projectile_shots`，以 [`ProjectileShot`] 加 [`ProjectileKind`] 表示，每個 tick 由
//!   [`Mission::projectile_animate`] 推進，`life_over` 為真時由 `handle_tick` 移除。
//! - 虛擬函式 `ShootableMapObject::handleHit` 由 [`Mission::handle_hit`] 依 [`ObjRef`] 分派。
//!
//! 與 C++ 的差異：
//!
//! - `InstantImpactShot::inflictDamage` 以 `std::map<ShootableMapObject *, int>` 累計每個物件的命中數，依指標位址的順序
//!   造成傷害；Rust 版以 [`ObjRef`] 排序（種類、再 arena 索引）。同一發打中多個物件時，受擊動作與其中的 `rand()`
//!   （燃燒的行走方向）依這個順序發生，所以與 C++ 不保證逐位元相同。
//! - `diffuseImpact` 結尾的 `assert` 改成記錄錯誤。
//! - `FlamerShot` 的火焰 sfx 以 id 參照；sfx 先被 `handle_tick` 移除時（C++ 為懸置指標）不再更新它。
//! - `ProjectileShot` 建構時射手與瞄準點重合，C++ 的 `incX_` 等未初始化，Rust 取 0。
//! - C++ 以 `pWeapon->owner()`、`d_owner` 解參考而可能為空的地方（統計、命中起點）改成檢查後略過。
//!
//! 照搬的 C++ 行為：`diffuseImpact` 處理 z 超出上限時檢查的是 `cos(angx)`、除的是 `cos(angz)`。

use fs_engine::sound::sound::InGameSample;
use fs_utils::common::PI;

use super::cpp_cast::f64_to_i32;
use super::damage::{DamageToInflict, DamageType};
use super::ids::{ObjRef, PedId, WeaponId};
use super::mission::{Mission, SimEnv};
use super::position::WorldPoint;
use super::sfx_object::{SfxObject, SfxType};
use super::vehicle::VehicleKind;
use super::weapon::WeaponType;

/// 投射物的種類與各自的欄位。
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectileKind {
    /// `GaussGunShot`。`last_anim_dist` 是上一個軌跡動畫的位置。
    GaussGun { last_anim_dist: f64 },
    /// `FlamerShot`。C++ 的 `pFlame_` 指向任務擁有的 `SFXObject`；Rust 版記 sfx 物件的 id
    /// （`sfx_objects` 會在 `handle_tick` 中移除元素，索引不穩定）。
    Flamer { flame: Option<u16> },
}

/// 對應 C++ `ProjectileShot` 的欄位。
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectileShot {
    pub dmg: DamageToInflict,
    pub life_over: bool,
    pub start_move: bool,
    pub speed: f64,
    pub cur_pos_w: WorldPoint,
    pub target_loc_w: WorldPoint,
    pub inc_x: f64,
    pub inc_y: f64,
    pub inc_z: f64,
    pub distance_max: f64,
    pub current_distance: f64,
    pub draw_impact: bool,
    pub shootable_hit: Option<ObjRef>,
    pub kind: ProjectileKind,
}

impl ProjectileShot {
    /// 對應 `ProjectileShot(dmg)`：從射擊起點朝瞄準點飛，最遠到武器射程或瞄準點。
    fn new(dmg: &DamageToInflict, speed: i32, range: i32, kind: ProjectileKind) -> ProjectileShot {
        let cur_pos_w = dmg.origin_loc_w;
        let target_loc_w = dmg.aimed_loc_w;
        let diffx = f64::from(target_loc_w.x - cur_pos_w.x);
        let diffy = f64::from(target_loc_w.y - cur_pos_w.y);
        let diffz = f64::from(target_loc_w.z - cur_pos_w.z);
        let distance_to_target = (diffx * diffx + diffy * diffy + diffz * diffz).sqrt();
        let (mut inc_x, mut inc_y, mut inc_z) = (0.0, 0.0, 0.0);
        if distance_to_target != 0.0 {
            inc_x = diffx / distance_to_target;
            inc_y = diffy / distance_to_target;
            inc_z = diffz / distance_to_target;
        }
        let mut distance_max = f64::from(range);
        if distance_to_target < distance_max {
            distance_max = distance_to_target;
        }
        ProjectileShot {
            dmg: *dmg,
            life_over: false,
            start_move: false,
            speed: f64::from(speed),
            cur_pos_w,
            target_loc_w,
            inc_x,
            inc_y,
            inc_z,
            distance_max,
            current_distance: 0.0,
            draw_impact: false,
            shootable_hit: None,
            kind,
        }
    }

    /// 對應 `isLifeOver()`。
    pub fn is_life_over(&self) -> bool {
        self.life_over
    }
}

impl Mission {
    /// 對應虛擬函式 `ShootableMapObject::handleHit(d)`：行人、一般車輛、靜態物件、武器各有實作，火車沒有（基底類別不做事）。
    pub fn handle_hit(&mut self, obj: ObjRef, d: &mut DamageToInflict, env: &mut SimEnv<'_>) {
        match obj {
            ObjRef::Ped(p) => self.ped_handle_hit(p, d, env),
            ObjRef::Vehicle(v) => {
                if matches!(self.vehicles[v.index()].kind, VehicleKind::GenericCar { .. }) {
                    self.car_handle_hit(v, d, env);
                }
            }
            ObjRef::Static(s) => self.static_handle_hit(s, d, env.anim_mgr),
            ObjRef::Weapon(w) => self.weapon_handle_hit(w, d, env),
        }
    }

    /// 武器持有者是否為我方幹員（C++ `pWeapon->owner()->isOurAgent()`，持有者為空時 C++ 當機）。
    fn weapon_owner_is_our_agent(&self, w: Option<WeaponId>) -> bool {
        w.and_then(|w| self.weapons[w.index()].owner()).is_some_and(|o: PedId| self.peds[o.index()].is_our_agent())
    }

    // ---- InstantImpactShot ----

    /// 對應 `InstantImpactShot shot(dmg); shot.inflictDamage(pMission);`：每發彈藥的各個彈著點（多於一個時散開）
    /// 沿射線找第一個擋住的物件，最後依每個物件的命中數造成傷害。
    pub fn inflict_instant_impact(&mut self, dmg: &DamageToInflict, env: &mut SimEnv<'_>) {
        let (Some(owner), Some(wid)) = (dmg.d_owner, dmg.weapon) else {
            log::error!(target: "InstantImpactShot", "inflictDamage: shot without owner or weapon");
            return;
        };
        // 射擊的起點
        let origin_loc_w = WorldPoint::from_tile_point(self.base(owner).position());
        let class = self.weapons[wid.index()].get_class().clone();
        let nb_impacts = class.impacts_per_ammo();
        let weapon_range = f64::from(self.weapons[wid.index()].range());
        // 多個彈著點時，同一個目標可能被打中多次
        let mut hits_by_object: std::collections::BTreeMap<ObjRef, i32> = std::collections::BTreeMap::new();
        for _ in 0..nb_impacts {
            let mut impact_pos_w = dmg.aimed_loc_w;
            if nb_impacts > 1 {
                // 彈著點散開
                self.diffuse_impact(dmg, &origin_loc_w, &mut impact_pos_w);
            }
            // 射線上有沒有打中物件或被地形擋住
            let mut target_hit = None;
            self.check_if_blockers_in_shooting_line(
                &origin_loc_w,
                &mut target_hit,
                Some(&mut impact_pos_w),
                true,
                false,
                weapon_range,
                None,
                Some(owner),
            );
            if let Some(t) = target_hit {
                *hits_by_object.entry(t).or_insert(0) += 1;
            }
            self.create_impact_animation(class.impact_anims(), target_hit, &impact_pos_w, env);
        }
        // 最後分配傷害
        let mut d = *dmg;
        for (obj, count) in hits_by_object {
            d.dvalue = count.wrapping_mul(class.damage_per_shot());
            self.handle_hit(obj, &mut d, env);
            if self.weapon_owner_is_our_agent(d.weapon) {
                // 不分打中的是樹還是人
                self.stats.incr_hits(1);
            }
        }
    }

    /// 對應 `InstantImpactShot::diffuseImpact`：依武器的散布角把彈著點隨機偏移，再夾回地圖範圍內。
    /// 每次呼叫用 7 次 `rand()`。
    fn diffuse_impact(&mut self, dmg: &DamageToInflict, origin_loc_w: &WorldPoint, impact_pos_w: &mut WorldPoint) {
        let Some(wid) = dmg.weapon else { return };
        let mut angle = self.weapons[wid.index()].get_class().shot_angle();
        if angle == 0.0 {
            return;
        }
        // 聰明模式：我方幹員的智力越高散布越小（中性 1.0 不變），敵方不變
        if self.smart_ai
            && let Some(shooter) = self.weapons[wid.index()].owner()
            && self.peds[shooter.index()].is_our_agent()
        {
            let intel_mult = f64::from(self.peds[shooter.index()].intelligence().get_multiplier());
            let factor = (1.5 - 0.5 * intel_mult).clamp(0.4, 1.6);
            angle *= factor;
        }
        // C++ rand() & 0x1F
        angle *= f64::from(69 + (self.rng.rand() & 0x1F)) / 100.0;
        let (cx, cy, cz) = (origin_loc_w.x, origin_loc_w.y, origin_loc_w.z);
        let (tx, ty, tz) = (impact_pos_w.x, impact_pos_w.y, impact_pos_w.z);
        let dtx = f64::from(tx - cx);
        let dty = f64::from(ty - cy);
        let dtz = f64::from(tz - cz);
        let mut dist_cur = (dtx * dtx + dty * dty + dtz * dtz).sqrt();
        if dist_cur == 0.0 {
            return;
        }
        angle /= 180.0 / PI;
        let mut angx = (dtx / dist_cur).acos();
        let mut angy = (dty / dist_cur).acos();
        let mut angz = (dtz / dist_cur).acos();

        // C++ rand() % 100 決定正負，再 rand() % 100 決定偏移量，三軸各一次
        let mut set_sign = if self.rng.rand() % 100 < 50 { -1.0 } else { 1.0 };
        let mut diff_ang = (angle * f64::from(self.rng.rand() % 100) / 200.0) * set_sign;
        angx += diff_ang;
        angle -= diff_ang.abs();
        let mut gtx = cx + f64_to_i32(angx.cos() * dist_cur);

        set_sign = if self.rng.rand() % 100 < 50 { -1.0 } else { 1.0 };
        diff_ang = (angle * f64::from(self.rng.rand() % 100) / 200.0) * set_sign;
        angy += diff_ang;
        angle -= diff_ang.abs();
        let mut gty = cy + f64_to_i32(angy.cos() * dist_cur);

        set_sign = if self.rng.rand() % 100 < 50 { -1.0 } else { 1.0 };
        angz += (angle * f64::from(self.rng.rand() % 100) / 200.0) * set_sign;
        let mut gtz = cz + f64_to_i32(angz.cos() * dist_cur);

        if gtx < 0 {
            if angx.cos() == 0.0 {
                gtx = 0;
            } else {
                dist_cur -= (f64::from(gtx) / angx.cos()).abs();
                gtx = 0;
                gty = cy + f64_to_i32(angy.cos() * dist_cur);
                gtz = cz + f64_to_i32(angz.cos() * dist_cur);
            }
        }
        if gty < 0 {
            if angy.cos() == 0.0 {
                gty = 0;
            } else {
                dist_cur -= (f64::from(gty) / angy.cos()).abs();
                gty = 0;
                gtx = cx + f64_to_i32(angx.cos() * dist_cur);
                gtz = cz + f64_to_i32(angz.cos() * dist_cur);
            }
        }
        if gtz < 0 {
            if angz.cos() == 0.0 {
                gtz = 0;
            } else {
                dist_cur -= (f64::from(gtz) / angz.cos()).abs();
                gtz = 0;
                gtx = cx + f64_to_i32(angx.cos() * dist_cur);
                gty = cy + f64_to_i32(angy.cos() * dist_cur);
            }
        }

        let max_x = (self.mmax_x - 1) * 256;
        let max_y = (self.mmax_y - 1) * 256;
        let max_z = (self.mmax_z - 1) * 128;
        if gtx > max_x {
            if angx.cos() == 0.0 {
                gtx = max_x;
            } else {
                dist_cur -= (f64::from(gtx - max_x) / angx.cos()).abs();
                gtx = max_x;
                gty = cy + f64_to_i32(angy.cos() * dist_cur);
                gtz = cz + f64_to_i32(angz.cos() * dist_cur);
            }
        }
        if gty > max_y {
            if angy.cos() == 0.0 {
                gty = max_y;
            } else {
                dist_cur -= (f64::from(gty - max_y) / angy.cos()).abs();
                gty = max_y;
                gtx = cx + f64_to_i32(angx.cos() * dist_cur);
                gtz = cz + f64_to_i32(angz.cos() * dist_cur);
            }
        }
        if gtz > max_z {
            // C++ 原樣：檢查 cos(angx)，除以 cos(angz)
            if angx.cos() == 0.0 {
                gtz = max_z;
            } else {
                dist_cur -= (f64::from(gtz - max_z) / angz.cos()).abs();
                gtz = max_z;
                gtx = cx + f64_to_i32(angx.cos() * dist_cur);
                gty = cy + f64_to_i32(angy.cos() * dist_cur);
            }
        }
        if !(gtx >= 0 && gty >= 0 && gtz >= 0 && gtx <= max_x && gty <= max_y && gtz <= max_z) {
            // C++ 的 assert
            log::error!(target: "InstantImpactShot", "diffuseImpact: impact ({gtx}, {gty}, {gtz}) out of map");
        }
        impact_pos_w.x = gtx;
        impact_pos_w.y = gty;
        impact_pos_w.z = gtz;
    }

    /// 對應 `createImpactAnimation`：依打中物件或地面選動畫，武器沒有該動畫時不產生。
    fn create_impact_animation(
        &mut self,
        anims: &super::weapon::ImpactAnims,
        target_hit: Option<ObjRef>,
        impact_pos_w: &WorldPoint,
        env: &mut SimEnv<'_>,
    ) {
        let impact_anim_id = if target_hit.is_some() { anims.object_hit } else { anims.ground_hit };
        if impact_anim_id != SfxType::Unknown {
            let mut sfx = SfxObject::new(impact_anim_id, true, 0, env.counters);
            sfx.base.set_position_wp(impact_pos_w);
            sfx.correct_z(self.map.max_z());
            self.add_sfx_object(sfx, env.anim_mgr);
        }
    }

    // ---- Explosion ----

    /// 對應 `Explosion::createExplosion(pMission, pOwner, range, dmgValue = 16)`：在 `owner` 的位置爆炸。
    pub fn create_explosion(&mut self, env: &mut SimEnv<'_>, owner: ObjRef, range: f64, dmg_value: i32) {
        let location = WorldPoint::from_tile_point(self.base(owner).position());
        self.create_explosion_at(env, Some(owner), &location, range, dmg_value);
    }

    /// 對應 `Explosion::createExplosion(pMission, pOwner, location, range, dmgValue)`：在指定位置爆炸。
    /// 來源是武器時（時限炸彈、高斯槍）記在傷害描述的 `weapon`，否則（車輛、幹員自爆）為空。
    pub fn create_explosion_at(
        &mut self,
        env: &mut SimEnv<'_>,
        owner: Option<ObjRef>,
        location: &WorldPoint,
        range: f64,
        dmg_value: i32,
    ) {
        let weapon = match owner {
            Some(ObjRef::Weapon(w)) => Some(w),
            _ => None,
        };
        let mut origin_loc_w = *location;
        origin_loc_w.z += 8;
        let dmg = DamageToInflict {
            weapon,
            d_owner: owner,
            dtype: DamageType::Explosion,
            range,
            dvalue: dmg_value,
            origin_loc_w,
            ..Default::default()
        };
        // 高斯槍的爆炸用另一種火焰動畫
        let is_gauss = weapon.is_some_and(|w| self.weapons[w.index()].is_instance_of(WeaponType::GaussGun));
        let rng_dmg_anim = if is_gauss { SfxType::LargeFire } else { SfxType::ExplosionFire };
        self.explosion_inflict_damage(dmg, rng_dmg_anim, env);
    }

    /// 對應 `Explosion::inflictDamage`：範圍內所有物件受傷並在其上方畫爆炸球，再畫一圈火焰。
    fn explosion_inflict_damage(&mut self, mut dmg: DamageToInflict, rng_dmg_anim: SfxType, env: &mut SimEnv<'_>) {
        let obj_in_range = self.get_all_shootables_within_range(&dmg);
        // 統計只算高斯槍的爆炸；高斯槍一定有行人持有者
        let mut update_stat = dmg.weapon.is_some_and(|w| self.weapons[w.index()].is_instance_of(WeaponType::GaussGun))
            && self.weapon_owner_is_our_agent(dmg.weapon);
        for smo in obj_in_range {
            self.handle_hit(smo, &mut dmg, env);
            if update_stat && matches!(smo, ObjRef::Ped(_)) {
                // 只算第一個受傷的行人，否則一發的命中率會超過 100%
                self.stats.incr_hits(1);
                update_stat = false;
            }
            // 每個被炸到的物件上方畫一個爆炸球
            let mut sfx = SfxObject::new(SfxType::ExplosionBall, true, 0, env.counters);
            let pos = *self.base(smo).position();
            sfx.base.set_position_tp(&pos);
            sfx.correct_z(self.map.max_z());
            self.add_sfx_object(sfx, env.anim_mgr);
        }
        // 爆炸中心周圍的火圈
        let range = dmg.range;
        self.generate_flame_waves(&mut dmg.origin_loc_w, range, rng_dmg_anim, env);
        self.sounds.push(InGameSample::ExplosionBig);
    }

    /// 對應 `Explosion::generateFlameWaves`：以爆炸中心向外每 144 一圈，第 i 圈 `4 << i` 團火。
    fn generate_flame_waves(
        &mut self,
        origin: &mut WorldPoint,
        dmg_rng: f64,
        rng_dmg_anim: SfxType,
        env: &mut SimEnv<'_>,
    ) {
        let base_pos = *origin;
        origin.z += 4;
        if origin.z > (self.mmax_z - 1) * 128 {
            origin.z = (self.mmax_z - 1) * 128;
        }
        let mut angle_inc = PI;
        // C++ const uint8 waves = (int)dmg_rng / 144 + 1
        let waves = (f64_to_i32(dmg_rng) / 144 + 1) as u8;
        for i in 0..waves {
            let mut base_angle = 0.0;
            // C++ rand() % 100
            if self.rng.rand() % 100 > 74 {
                base_angle += angle_inc;
            }
            for _ in 0..(4i32 << i) {
                let x = f64::from(144 * i32::from(i)) * f64::cos(base_angle);
                let y = f64::from(144 * i32::from(i)) * f64::sin(base_angle);
                base_angle += angle_inc;
                let mut flame_pos_w =
                    WorldPoint::new(base_pos.x + f64_to_i32(x), base_pos.y + f64_to_i32(y), base_pos.z);
                let block_mask = self.check_blocked_by_tile(origin, &mut flame_pos_w, true, dmg_rng, None);
                if block_mask != 32 {
                    // C++ 100 * (rand() % 16)：每團火延後出現的時間
                    let add_show = 100 * (self.rng.rand() % 16);
                    let mut sfx = SfxObject::new(rng_dmg_anim, true, add_show as u32, env.counters);
                    sfx.base.set_position_wp(&flame_pos_w);
                    self.add_sfx_object(sfx, env.anim_mgr);
                }
            }
            angle_inc /= 2.0;
        }
    }

    /// 對應 `Explosion::getAllShootablesWithinRange`：活著、在範圍內且與爆炸中心之間沒有地形阻擋的行人（不在車上）、
    /// 靜態物件、車輛與地上的時限炸彈（產生爆炸的那顆除外）。
    fn get_all_shootables_within_range(&self, dmg: &DamageToInflict) -> Vec<ObjRef> {
        let origin_loc_w = &dmg.origin_loc_w;
        // C++ isCloseTo(const WorldPoint &, int) 以 double 傳入，截成 int
        let range_i = f64_to_i32(dmg.range);
        let mut out = Vec::new();
        let clear = |m: &Mission, pos: &super::position::TilePoint| {
            let mut pos_w = WorldPoint::from_tile_point(pos);
            m.check_blocked_by_tile(origin_loc_w, &mut pos_w, false, dmg.range, None) == 1
        };
        for (i, p) in self.peds.iter().enumerate() {
            if p.shootable.is_alive()
                && p.base.is_close_to(origin_loc_w, range_i)
                && p.in_vehicle.is_none()
                && clear(self, p.base.position())
            {
                out.push(ObjRef::Ped(PedId(i as u16)));
            }
        }
        for (i, st) in self.statics.iter().enumerate() {
            if !st.is_excluded_from_blockers()
                && st.shootable.is_alive()
                && st.base.is_close_to(origin_loc_w, range_i)
                && clear(self, st.base.position())
            {
                out.push(ObjRef::Static(super::ids::StaticId(i as u16)));
            }
        }
        for (i, v) in self.vehicles.iter().enumerate() {
            if v.shootable.is_alive() && v.base.is_close_to(origin_loc_w, range_i) && clear(self, v.base.position()) {
                out.push(ObjRef::Vehicle(super::ids::VehicleId(i as u16)));
            }
        }
        for &w in &self.weapons_on_ground {
            let wi = &self.weapons[w.index()];
            if wi.is_instance_of(WeaponType::TimeBomb)
                && Some(w) != dmg.weapon
                && !wi.has_owner()
                && wi.shootable.is_alive()
                && clear(self, wi.base.position())
            {
                out.push(ObjRef::Weapon(w));
            }
        }
        out
    }

    // ---- ProjectileShot ----

    /// 對應 `addProjectileShot(std::make_unique<GaussGunShot>(dmg))`。
    pub fn add_gauss_gun_shot(&mut self, dmg: &DamageToInflict, _env: &mut SimEnv<'_>) {
        let Some(wid) = dmg.weapon else {
            log::error!(target: "GaussGunShot", "shot without weapon");
            return;
        };
        let c = self.weapons[wid.index()].get_class();
        let shot =
            ProjectileShot::new(dmg, c.shot_speed(), c.range(), ProjectileKind::GaussGun { last_anim_dist: 0.0 });
        self.add_projectile_shot(shot);
    }

    /// 對應 `addProjectileShot(std::make_unique<FlamerShot>(pMission, dmg))`。建構時在射擊起點產生火焰的 sfx 物件。
    pub fn add_flamer_shot(&mut self, dmg: &DamageToInflict, env: &mut SimEnv<'_>) {
        let Some(wid) = dmg.weapon else {
            log::error!(target: "FlamerShot", "shot without weapon");
            return;
        };
        let c = self.weapons[wid.index()].get_class().clone();
        let mut sfx = SfxObject::new(c.impact_anims().trace_anim, true, 0, env.counters);
        sfx.base.set_position_wp(&dmg.origin_loc_w);
        let flame = sfx.base.id();
        self.add_sfx_object(sfx, env.anim_mgr);
        let shot = ProjectileShot::new(dmg, c.shot_speed(), c.range(), ProjectileKind::Flamer { flame: Some(flame) });
        self.add_projectile_shot(shot);
    }

    /// 對應 `ProjectileShot::animate(elapsed, pMission)`：推進第 `idx` 個投射物。第一次呼叫只開始計時。
    /// 回傳畫面是否需要更新。
    pub(crate) fn projectile_animate(&mut self, idx: usize, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        if !self.projectile_shots[idx].start_move {
            // 建立後第一次呼叫：開始計時
            self.projectile_shots[idx].start_move = true;
            return false;
        }
        if self.move_projectile(idx, elapsed, env) {
            self.projectile_inflict_damage(idx, env);
        }
        true
    }

    /// 對應 `ProjectileShot::moveProjectile`：依速度前進，夾在地圖內，檢查路徑上的阻擋。回傳是否抵達終點。
    fn move_projectile(&mut self, idx: usize, elapsed: u32, env: &mut SimEnv<'_>) -> bool {
        let max_x = (self.mmax_x - 1) * 256;
        let max_y = (self.mmax_y - 1) * 256;
        let max_z = (self.mmax_z - 1) * 128;
        let s = &mut self.projectile_shots[idx];
        let mut end_move = false;
        // 這段時間飛過的距離
        let mut inc_dist = s.speed * f64::from(elapsed) / 1000.0;
        if s.current_distance + inc_dist > s.distance_max {
            // 到達最遠距離
            if s.current_distance > s.distance_max {
                s.current_distance = s.distance_max;
            }
            inc_dist = s.distance_max - s.current_distance;
            end_move = true;
        }
        // 移動後的距離與位置
        let mut next_dist = s.current_distance + inc_dist;
        let o = s.dmg.origin_loc_w;
        let mut next_pos_w = WorldPoint::default();
        let mut do_recalc = false;

        next_pos_w.x = o.x + f64_to_i32(s.inc_x * next_dist);
        if next_pos_w.x < 0 {
            next_pos_w.x = 0;
            end_move = true;
            do_recalc = true;
        } else if next_pos_w.x > max_x {
            next_pos_w.x = max_x;
            end_move = true;
            do_recalc = true;
        }
        if do_recalc {
            do_recalc = false;
            if s.inc_x != 0.0 {
                next_dist = f64::from(next_pos_w.x - o.x) / s.inc_x;
            }
        }

        next_pos_w.y = o.y + f64_to_i32(s.inc_y * next_dist);
        if next_pos_w.y < 0 {
            next_pos_w.y = 0;
            end_move = true;
            do_recalc = true;
        } else if next_pos_w.y > max_y {
            next_pos_w.y = max_y;
            end_move = true;
            do_recalc = true;
        }
        if do_recalc {
            do_recalc = false;
            if s.inc_y != 0.0 {
                next_dist = f64::from(next_pos_w.y - o.y) / s.inc_y;
                next_pos_w.x = o.x + f64_to_i32(s.inc_x * next_dist);
            }
        }

        next_pos_w.z = o.z + f64_to_i32(s.inc_z * next_dist);
        if next_pos_w.z < 0 {
            next_pos_w.z = 0;
            end_move = true;
            do_recalc = true;
        } else if next_pos_w.z > max_z {
            next_pos_w.z = max_z;
            end_move = true;
            do_recalc = true;
        }
        if do_recalc && s.inc_z != 0.0 {
            next_dist = f64::from(next_pos_w.z - o.z) / s.inc_z;
            next_pos_w.x = o.x + f64_to_i32(s.inc_x * next_dist);
            next_pos_w.y = o.y + f64_to_i32(s.inc_y * next_dist);
        }

        // maxr 是投射物從目前位置還能飛的距離
        let cur_pos_w = s.cur_pos_w;
        let mut shootable_hit = s.shootable_hit;
        let remaining = s.distance_max - s.current_distance;
        let d_owner = s.dmg.d_owner;
        let block_mask = self.check_if_blockers_in_shooting_line(
            &cur_pos_w,
            &mut shootable_hit,
            Some(&mut next_pos_w),
            true,
            false,
            remaining,
            None,
            d_owner,
        );
        let s = &mut self.projectile_shots[idx];
        s.shootable_hit = shootable_hit;
        if block_mask == 1 {
            // 抵達原本的目標：停下並畫爆炸
            if next_pos_w.equals(&s.target_loc_w) {
                s.draw_impact = true;
                end_move = true;
            }
        } else if block_mask == 32 {
            // 飛出地圖：不畫爆炸
            end_move = true;
        } else {
            // 打中東西
            s.draw_impact = true;
            end_move = true;
        }
        s.cur_pos_w = next_pos_w;
        s.current_distance = next_dist;
        self.projectile_draw_trace(idx, env);
        end_move
    }

    /// 對應各子類別的 `drawTrace`：高斯槍每 64 單位留一團煙，火焰槍把火焰移到目前位置。
    fn projectile_draw_trace(&mut self, idx: usize, env: &mut SimEnv<'_>) {
        let s = &self.projectile_shots[idx];
        match s.kind {
            ProjectileKind::GaussGun { last_anim_dist } => {
                // 兩團煙之間的距離
                let anim_d = 64.0;
                let o = s.dmg.origin_loc_w;
                let diffx = f64::from(o.x - s.cur_pos_w.x);
                let diffy = f64::from(o.y - s.cur_pos_w.y);
                let diffz = f64::from(o.z - s.cur_pos_w.z);
                let d = (diffx * diffx + diffy * diffy + diffz * diffz).sqrt();
                if d > last_anim_dist {
                    let diff_dist = f64_to_i32((d - last_anim_dist) / anim_d);
                    let (inc_x, inc_y, inc_z) = (s.inc_x, s.inc_y, s.inc_z);
                    let Some(trace_anim) =
                        s.dmg.weapon.map(|w| self.weapons[w.index()].get_class().impact_anims().trace_anim)
                    else {
                        return;
                    };
                    let mut last = last_anim_dist;
                    let max_z = (self.mmax_z - 1) * 128;
                    for _ in 1..=diff_dist {
                        last += anim_d;
                        let mut t = WorldPoint::new(
                            o.x + f64_to_i32(last * inc_x),
                            o.y + f64_to_i32(last * inc_y),
                            o.z + f64_to_i32(last * inc_z),
                        );
                        t.z += 128;
                        if t.z > max_z {
                            t.z = max_z;
                        }
                        let mut sfx = SfxObject::new(trace_anim, true, 0, env.counters);
                        sfx.base.set_position_wp(&t);
                        self.add_sfx_object(sfx, env.anim_mgr);
                    }
                    self.projectile_shots[idx].kind = ProjectileKind::GaussGun { last_anim_dist: last };
                }
            }
            ProjectileKind::Flamer { flame } => {
                let pos = s.cur_pos_w;
                if let Some(sfx) = flame.and_then(|id| self.sfx_objects.iter_mut().find(|o| o.base.id() == id)) {
                    sfx.base.set_position_wp(&pos);
                }
            }
        }
    }

    /// 對應各子類別的 `inflictDamage`：高斯槍在終點爆炸；火焰槍熄掉火焰並傷害打中的物件。
    fn projectile_inflict_damage(&mut self, idx: usize, env: &mut SimEnv<'_>) {
        self.projectile_shots[idx].life_over = true;
        let s = self.projectile_shots[idx].clone();
        match s.kind {
            ProjectileKind::GaussGun { .. } => {
                if s.draw_impact
                    && let Some(w) = s.dmg.weapon
                {
                    let dmg_range = self.weapons[w.index()].get_class().range_dmg();
                    self.create_explosion_at(
                        env,
                        Some(ObjRef::Weapon(w)),
                        &s.cur_pos_w,
                        f64::from(dmg_range),
                        s.dmg.dvalue,
                    );
                }
            }
            ProjectileKind::Flamer { flame } => {
                // 打中目標或飛到盡頭，火焰 sfx 由 handle_tick 移除
                if let Some(sfx) = flame.and_then(|id| self.sfx_objects.iter_mut().find(|o| o.base.id() == id)) {
                    sfx.force_end_of_life();
                }
                self.projectile_shots[idx].kind = ProjectileKind::Flamer { flame: None };
                if let Some(hit) = s.shootable_hit {
                    let mut d = s.dmg;
                    self.handle_hit(hit, &mut d, env);
                    if self.weapon_owner_is_our_agent(d.weapon) {
                        self.stats.incr_hits(1);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::id_counters::IdCounters;
    use crate::model::test_support::{test_ctx_en, tiny_anim_mgr, tiny_mission, weapon};
    use crate::model::weapon::WeaponInstance;
    use fs_utils::misc::rng::GameRng;

    #[test]
    fn projectile_points_to_target_and_stops_at_range_or_target() {
        let d = DamageToInflict {
            origin_loc_w: WorldPoint::new(10, 20, 30),
            aimed_loc_w: WorldPoint::new(310, 420, 30),
            ..Default::default()
        };
        let s = ProjectileShot::new(&d, 6000, 5120, ProjectileKind::GaussGun { last_anim_dist: 0.0 });
        assert_eq!((s.inc_x, s.inc_y, s.inc_z), (0.6, 0.8, 0.0));
        assert_eq!(s.distance_max, 500.0);
        assert_eq!((s.speed, s.cur_pos_w, s.target_loc_w), (6000.0, d.origin_loc_w, d.aimed_loc_w));
        let s = ProjectileShot::new(&d, 6000, 200, ProjectileKind::Flamer { flame: None });
        assert_eq!(s.distance_max, 200.0);
        // 起點與瞄準點重合：C++ 的 incX_ 等未初始化，Rust 取 0
        let same = DamageToInflict { aimed_loc_w: d.origin_loc_w, ..d };
        let s = ProjectileShot::new(&same, 6000, 200, ProjectileKind::Flamer { flame: None });
        assert_eq!((s.inc_x, s.inc_y, s.inc_z, s.distance_max), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn projectile_first_animate_only_starts_moving() {
        let ctx = test_ctx_en();
        let anim = tiny_anim_mgr(2048);
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let w = WeaponInstance::create_instance(&weapon(&ctx, WeaponType::Flamer), -1, &mut counters);
        let wid = m.add_weapon_instance(w);
        let d = DamageToInflict {
            weapon: Some(wid),
            origin_loc_w: WorldPoint::new(100, 100, 0),
            aimed_loc_w: WorldPoint::new(400, 100, 0),
            ..Default::default()
        };
        let env = &mut SimEnv { anim_mgr: &anim, counters: &mut counters };
        m.add_flamer_shot(&d, env);
        // 火焰的 sfx 在射擊起點
        assert_eq!(m.sfx_objects().len(), 1);
        let flame = m.sfx_objects()[0].base.id();
        assert_eq!(m.projectile_shots()[0].kind, ProjectileKind::Flamer { flame: Some(flame) });
        assert!(!m.projectile_animate(0, 100, env));
        assert!(m.projectile_shots()[0].start_move);
        assert_eq!(m.projectile_shots()[0].current_distance, 0.0);
    }

    #[test]
    fn diffuse_impact_uses_seven_rand_calls_and_stays_in_map() {
        let ctx = test_ctx_en();
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let w = WeaponInstance::create_instance(&weapon(&ctx, WeaponType::Minigun), -1, &mut counters);
        let wid = m.add_weapon_instance(w);
        assert!(m.weapon(wid).get_class().shot_angle() > 0.0);
        let d = DamageToInflict { weapon: Some(wid), ..Default::default() };
        let origin = WorldPoint::new(300, 300, 64);
        let mut r = GameRng::with_seed(1);
        let mut moved = 0;
        for i in 0..20 {
            let aimed = WorldPoint::new(500 + 10 * i, 450, 64);
            let mut impact = aimed;
            m.diffuse_impact(&d, &origin, &mut impact);
            for _ in 0..7 {
                r.rand();
            }
            let (max_x, max_y, max_z) = ((m.mmax_x - 1) * 256, (m.mmax_y - 1) * 256, (m.mmax_z - 1) * 128);
            assert!(
                (0..=max_x).contains(&impact.x) && (0..=max_y).contains(&impact.y) && (0..=max_z).contains(&impact.z)
            );
            if impact != aimed {
                moved += 1;
            }
        }
        // 三軸的角度各自偏移，所以彈著點不一定在以射手為中心、通過瞄準點的球面上，只檢查有散開
        assert!(moved > 10, "{moved}");
        assert_eq!(m.rng.rand(), r.rand());
        // 起點與瞄準點重合時只用一次 rand()，彈著點不變
        let mut impact = origin;
        m.diffuse_impact(&d, &origin, &mut impact);
        r.rand();
        assert_eq!(impact, origin);
        assert_eq!(m.rng.rand(), r.rand());
    }

    #[test]
    fn handle_hit_dispatches_by_object_kind() {
        let anim = tiny_anim_mgr(16);
        let mut counters = IdCounters::default();
        let mut m = tiny_mission();
        let mut d = DamageToInflict { dtype: DamageType::Explosion, dvalue: 100, ..Default::default() };
        let env = &mut SimEnv { anim_mgr: &anim, counters: &mut counters };
        let dead = m.add_ped(crate::model::ped::PedInstance::new(0, crate::model::ped::PedType::Civilian, false, 128));
        let alive = m.add_ped(crate::model::ped::PedInstance::new(1, crate::model::ped::PedType::Civilian, false, 128));
        m.ped_mut(alive).shootable.set_start_health(4, true);
        // 死掉的行人不能受擊
        m.handle_hit(ObjRef::Ped(dead), &mut d, env);
        assert_eq!(m.ped(dead).current_action(), None);
        // 沒有胸部改造的行人被炸到時邊走邊燒
        m.handle_hit(ObjRef::Ped(alive), &mut d, env);
        let a = m.ped(alive).current_action().expect("受擊動作");
        assert!(matches!(
            m.ped(alive).actions()[a].kind,
            crate::ia::actions::MovementActionKind::Hit { hit_kind: crate::ia::actions::HitKind::WalkBurn { .. }, .. }
        ));
    }
}
