// SPDX-License-Identifier: GPL-3.0-or-later
//! kernel arena 的型別化 id 與多型參照，見 `docs/adr/0002-kernel-arena-model.md`。

macro_rules! arena_id {
    ($name:ident, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u16);

        impl $name {
            #[inline]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }

        impl From<usize> for $name {
            fn from(i: usize) -> Self {
                $name(i as u16)
            }
        }
    };
}

arena_id!(PedId, "行人（`PedInstance`）在 `Mission::peds` 的索引。");
arena_id!(VehicleId, "車輛（`Vehicle`、`GenericCar`、火車）在 `Mission::vehicles` 的索引。");
arena_id!(StaticId, "靜態物件（`Static` 及其子類）在 `Mission::statics` 的索引。");
arena_id!(WeaponId, "武器實體（`WeaponInstance`）在 `Mission::weapons` 的索引。");

/// 對應 C++ `MapObject::ObjectNature`，數值相同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum ObjectNature {
    Undefined = 0,
    Ped = 1,
    Weapon = 2,
    Static = 4,
    Vehicle = 8,
}

/// 對應 C++ 的 `MapObject*`／`ShootableMapObject*`。
///
/// 排序（`Ord`）先比種類（`Ped` < `Vehicle` < `Static` < `Weapon`）再比 arena 索引，
/// 給 C++ 以指標為鍵的 `std::map`／`std::set` 用；C++ 的順序取決於記憶體位址，見 `model/mod.rs` 說明。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjRef {
    Ped(PedId),
    Vehicle(VehicleId),
    Static(StaticId),
    Weapon(WeaponId),
}

impl ObjRef {
    pub fn nature(self) -> ObjectNature {
        match self {
            ObjRef::Ped(_) => ObjectNature::Ped,
            ObjRef::Vehicle(_) => ObjectNature::Vehicle,
            ObjRef::Static(_) => ObjectNature::Static,
            ObjRef::Weapon(_) => ObjectNature::Weapon,
        }
    }

    pub fn as_ped(self) -> Option<PedId> {
        if let ObjRef::Ped(p) = self { Some(p) } else { None }
    }

    pub fn as_vehicle(self) -> Option<VehicleId> {
        if let ObjRef::Vehicle(v) = self { Some(v) } else { None }
    }

    pub fn as_static(self) -> Option<StaticId> {
        if let ObjRef::Static(s) = self { Some(s) } else { None }
    }

    pub fn as_weapon(self) -> Option<WeaponId> {
        if let ObjRef::Weapon(w) = self { Some(w) } else { None }
    }
}
