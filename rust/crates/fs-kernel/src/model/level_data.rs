// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/model/leveldata.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 任務資料檔（`gameNN.dat`）的結構。欄位名稱與位元組佈局照 C++；多位元組欄位保留成位元組陣列，
//! 由呼叫端以 `read_le_uint16` 等讀取，與 C++ 的 `READ_LE_UINT16(gamdata.xxx)` 對應。
//!
//! 與 C++ 的差異：C++ 以 `memcpy` 從檔案內容複製各區段，檔案比 116010 位元組短時會越界讀取；
//! Rust 版把缺的位元組當 0。

use fs_utils::common::{read_le_int16, read_le_uint16};

/// 讀取固定大小欄位的游標。
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }

    fn take<T: FromBytes>(&mut self) -> T {
        T::from_reader(self)
    }

    fn byte(&mut self) -> u8 {
        let b = self.data.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        b
    }
}

trait FromBytes {
    fn from_reader(r: &mut Reader<'_>) -> Self;
}

impl FromBytes for u8 {
    fn from_reader(r: &mut Reader<'_>) -> Self {
        r.byte()
    }
}

impl<const N: usize> FromBytes for [u8; N] {
    fn from_reader(r: &mut Reader<'_>) -> Self {
        std::array::from_fn(|_| r.byte())
    }
}

/// 以欄位清單定義結構、`SIZE` 與 `parse`。欄位順序即位元組順序。
macro_rules! level_struct {
    ($(#[$m:meta])* $name:ident, $size:expr, { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name {
            $($(#[$fm])* pub $f: $t,)*
        }

        impl $name {
            /// 結構在檔案中的位元組數。
            pub const SIZE: usize = $size;

            /// 從 `data` 開頭解析；不足的位元組當 0。
            pub fn parse(data: &[u8]) -> $name {
                let mut r = Reader::new(data);
                let v = $name { $($f: r.take(),)* };
                debug_assert_eq!(r.pos, $size);
                v
            }
        }

        impl Default for $name {
            fn default() -> Self {
                $name::parse(&[])
            }
        }
    };
}

level_struct!(
    /// 對應 `LevelData::People`（92 位元組）。
    People, 92, {
    offset_next: [u8; 2],
    offset_prev: [u8; 2],
    mapposx: [u8; 2],
    mapposy: [u8; 2],
    mapposz: [u8; 2],
    /// 0x04 在地圖上，0x05 在車內，0x0C 在地表之上，0x0D 不可見。
    location: u8,
    /// 0x10 走路，0x11 死亡。
    state: u8,
    unkn3: [u8; 2],
    index_base_anim: [u8; 2],
    index_current_frame: [u8; 2],
    index_current_anim: [u8; 2],
    health: [u8; 2],
    offset_last_enemy: [u8; 2],
    /// 0 表示沒有這個物件。
    type_: u8,
    status: u8,
    orientation: u8,
    unkn4: u8,
    /// 行人類型：1 平民、2 幹員、4 警察、8 守衛、0x10 罪犯。
    type_ped: u8,
    unkn5: [u8; 3],
    offset_of_persuader: [u8; 2],
    unkn6: [u8; 2],
    offset_of_vehicle: [u8; 2],
    offset_scenario_curr: [u8; 2],
    offset_scenario_start: [u8; 2],
    unkn7: [u8; 2],
    offset_of_vehicle_2: [u8; 2],
    goto_mapposx: [u8; 2],
    goto_mapposy: [u8; 2],
    goto_mapposz: [u8; 2],
    unkn8: [u8; 6],
    offset_equipment: [u8; 2],
    mods_info: [u8; 2],
    unkn9: [u8; 6],
    offset_cur_weapon: [u8; 2],
    unkn10: u8,
    adrena_amount: u8,
    adrena_dependency: u8,
    adrena_effect: u8,
    unkn11: u8,
    inteli_amount: u8,
    inteli_dependency: u8,
    inteli_effect: u8,
    unkn12: u8,
    percep_amount: u8,
    percep_dependency: u8,
    percep_effect: u8,
    unkn13: u8,
    unkn14: [u8; 9],
});

level_struct!(
    /// 對應 `LevelData::Cars`（42 位元組）。
    Cars, 42, {
    offset_next: [u8; 2],
    offset_prev: [u8; 2],
    mapposx: [u8; 2],
    mapposy: [u8; 2],
    mapposz: [u8; 2],
    desc: u8,
    unkn1: u8,
    unkn2: u8,
    unkn3: u8,
    index_base_anim: [u8; 2],
    index_current_frame: [u8; 2],
    index_current_anim: [u8; 2],
    health: [u8; 2],
    offset_last_enemy: [u8; 2],
    type_: u8,
    sub_type: u8,
    orientation: u8,
    unkn4: u8,
    offset_of_driver: u8,
    unkn5: [u8; 11],
    speed: u8,
    unkn6: u8,
});

level_struct!(
    /// 對應 `LevelData::Statics`（30 位元組）。
    Statics, 30, {
    offset_next: [u8; 2],
    offset_prev: [u8; 2],
    mapposx: [u8; 2],
    mapposy: [u8; 2],
    mapposz: [u8; 2],
    desc: u8,
    unkn11: u8,
    unkn12: u8,
    unkn13: u8,
    index_base_anim: [u8; 2],
    index_current_frame: [u8; 2],
    index_current_anim: [u8; 2],
    unkn20: [u8; 4],
    type_: u8,
    sub_type: u8,
    orientation: u8,
    unkn27: [u8; 3],
});

level_struct!(
    /// 對應 `LevelData::Weapons`（36 位元組）。
    Weapons, 36, {
    offset_next: [u8; 2],
    offset_prev: [u8; 2],
    mapposx: [u8; 2],
    mapposy: [u8; 2],
    mapposz: [u8; 2],
    /// 0x04 在地上，0x05 在某人身上。
    desc: u8,
    unkn2: u8,
    unkn3: u8,
    unkn4: u8,
    index_base_anim: [u8; 2],
    index_current_frame: [u8; 2],
    index_current_anim: [u8; 2],
    unkn5: [u8; 4],
    type_: u8,
    sub_type: u8,
    unkn6: [u8; 2],
    offset_next_inventory: [u8; 2],
    offset_prev_inventory: [u8; 2],
    offset_owner: [u8; 2],
    unkn7: [u8; 2],
});

level_struct!(
    /// 對應 `LevelData::Sfx`（30 位元組）。
    Sfx, 30, {
    offset_next: [u8; 2],
    offset_prev: [u8; 2],
    mapposx: [u8; 2],
    mapposy: [u8; 2],
    mapposz: [u8; 2],
    unkn1: [u8; 4],
    index_base_anim: [u8; 2],
    index_current_frame: [u8; 2],
    index_current_anim: [u8; 2],
    unkn2: [u8; 8],
    offset_owner: [u8; 2],
});

level_struct!(
    /// 對應 `LevelData::Scenarios`（8 位元組）。
    Scenarios, 8, {
    /// 下一個劇本的偏移，`/ 8` 得索引。
    next: [u8; 2],
    offset_object: [u8; 2],
    /// tile x 乘 2，最低位元表示偏移 128。
    tilex: u8,
    tiley: u8,
    tilez: u8,
    type_: u8,
});

level_struct!(
    /// 對應 `LevelData::MapInfos`（14 位元組）。
    MapInfos, 14, {
    map: [u8; 2],
    min_x: [u8; 2],
    min_y: [u8; 2],
    max_x: [u8; 2],
    max_y: [u8; 2],
    status: u8,
    unkn1: [u8; 3],
});

level_struct!(
    /// 對應 `LevelData::Objectives`（14 位元組）。
    Objectives, 14, {
    type_: [u8; 2],
    offset: [u8; 2],
    mapposx: [u8; 2],
    mapposy: [u8; 2],
    mapposz: [u8; 2],
    status: u8,
    unkn1: [u8; 3],
});

impl People {
    /// `READ_LE_UINT16(mapposz) >> 7`。
    pub fn tile_z(&self) -> i32 {
        (read_le_uint16(&self.mapposz) >> 7) as i32
    }

    pub fn health_i16(&self) -> i16 {
        read_le_int16(&self.health)
    }
}

/// 對應 `LevelData::LevelDataAll`。只保留模擬用得到的區段；未知區段（`u01`、`u09`、`u11`）不存。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelDataAll {
    /// `Map::objs`：128 × 128 格，每格一個 `uint16_t` 物件偏移（小地圖疊圖用）。
    pub map_objs: Vec<u8>,
    pub offset_ref: [u8; 2],
    pub people: Vec<People>,
    pub cars: Vec<Cars>,
    pub statics: Vec<Statics>,
    pub weapons: Vec<Weapons>,
    pub sfx: Vec<Sfx>,
    pub scenarios: Vec<Scenarios>,
    pub mapinfos: MapInfos,
    pub objectives: Vec<Objectives>,
}

/// 各區段在檔案中的偏移與筆數，對應 `load_level_data` 的 `copydata`。
pub mod offsets {
    pub const U01: usize = 0;
    pub const MAP: usize = 6;
    pub const MAP_SIZE: usize = 32768;
    pub const OFFSET_REF: usize = 32774;
    pub const PEOPLE: usize = 32776;
    pub const NB_PEOPLE: usize = 256;
    pub const CARS: usize = 56328;
    pub const NB_CARS: usize = 64;
    pub const STATICS: usize = 59016;
    pub const NB_STATICS: usize = 400;
    pub const WEAPONS: usize = 71016;
    pub const NB_WEAPONS: usize = 512;
    pub const SFX: usize = 89448;
    pub const NB_SFX: usize = 256;
    pub const SCENARIOS: usize = 97128;
    pub const NB_SCENARIOS: usize = 2048;
    pub const U09: usize = 113512;
    pub const MAPINFOS: usize = 113960;
    pub const OBJECTIVES: usize = 113974;
    pub const NB_OBJECTIVES: usize = 6;
    pub const U11: usize = 114058;
    /// `sizeof(LevelDataAll)`。
    pub const TOTAL: usize = 116010;
}

impl LevelDataAll {
    /// 從 `gameNN.dat` 的內容（已解壓、已套用 `hackMissions`）解析。
    pub fn parse(data: &[u8]) -> LevelDataAll {
        use offsets::*;
        if data.len() < TOTAL {
            log::error!(target: "LevelData", "level data is {} bytes, expected {TOTAL}; missing bytes read as 0", data.len());
        }
        let slice = |start: usize| -> &[u8] { data.get(start..).unwrap_or(&[]) };
        fn array<T>(data: &[u8], n: usize, size: usize, parse: fn(&[u8]) -> T) -> Vec<T> {
            (0..n).map(|i| parse(data.get(i * size..).unwrap_or(&[]))).collect()
        }
        let mut map_objs = vec![0u8; MAP_SIZE];
        for (i, b) in map_objs.iter_mut().enumerate() {
            *b = data.get(MAP + i).copied().unwrap_or(0);
        }
        LevelDataAll {
            map_objs,
            offset_ref: [data.get(OFFSET_REF).copied().unwrap_or(0), data.get(OFFSET_REF + 1).copied().unwrap_or(0)],
            people: array(slice(PEOPLE), NB_PEOPLE, People::SIZE, People::parse),
            cars: array(slice(CARS), NB_CARS, Cars::SIZE, Cars::parse),
            statics: array(slice(STATICS), NB_STATICS, Statics::SIZE, Statics::parse),
            weapons: array(slice(WEAPONS), NB_WEAPONS, Weapons::SIZE, Weapons::parse),
            sfx: array(slice(SFX), NB_SFX, Sfx::SIZE, Sfx::parse),
            scenarios: array(slice(SCENARIOS), NB_SCENARIOS, Scenarios::SIZE, Scenarios::parse),
            mapinfos: MapInfos::parse(slice(MAPINFOS)),
            objectives: array(slice(OBJECTIVES), NB_OBJECTIVES, Objectives::SIZE, Objectives::parse),
        }
    }

    /// `READ_LE_UINT16(map.objs + i * 2)`。
    pub fn map_obj(&self, i: usize) -> u16 {
        read_le_uint16(&self.map_objs[i * 2..i * 2 + 2])
    }
}

pub const PEOPLE_LOC_ON_MAP: u8 = 0x04;
pub const PEOPLE_LOC_IN_VEHICLE: u8 = 0x05;
pub const PEOPLE_LOC_ABOVE_WALK_SURF: u8 = 0x0C;
pub const PEOPLE_LOC_NOT_VISIBLE: u8 = 0x0D;
pub const PEOPLE_STATE_WALKING: u8 = 0x10;
pub const PEOPLE_STATE_DEAD: u8 = 0x11;
pub const SCENARIO_TYPE_USE_VEHICLE: u8 = 0x02;
pub const SCENARIO_TYPE_ESCAPE: u8 = 0x07;
pub const SCENARIO_TYPE_TRIGGER: u8 = 0x08;
pub const SCENARIO_TYPE_RESET: u8 = 0x09;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_add_up_to_sections() {
        use offsets::*;
        assert_eq!(PEOPLE + NB_PEOPLE * People::SIZE, CARS);
        assert_eq!(CARS + NB_CARS * Cars::SIZE, STATICS);
        assert_eq!(STATICS + NB_STATICS * Statics::SIZE, WEAPONS);
        assert_eq!(WEAPONS + NB_WEAPONS * Weapons::SIZE, SFX);
        assert_eq!(SFX + NB_SFX * Sfx::SIZE, SCENARIOS);
        assert_eq!(SCENARIOS + NB_SCENARIOS * Scenarios::SIZE, U09);
        assert_eq!(U09 + 448, MAPINFOS);
        assert_eq!(MAPINFOS + MapInfos::SIZE, OBJECTIVES);
        assert_eq!(OBJECTIVES + NB_OBJECTIVES * Objectives::SIZE, U11);
        assert_eq!(U11 + 1952, TOTAL);
        assert_eq!(MAP + MAP_SIZE, OFFSET_REF);
        assert_eq!(U01 + 6, MAP);
    }

    #[test]
    fn people_field_layout() {
        let mut raw = [0u8; 92];
        raw[4] = 0x34; // mapposx[0]
        raw[5] = 0x12; // mapposx[1]
        raw[10] = 0x04; // location
        raw[24] = 0x02; // type
        raw[28] = 0x08; // type_ped
        raw[90] = 0xAB; // unkn14 的最後兩個位元組
        let p = People::parse(&raw);
        assert_eq!(p.mapposx, [0x34, 0x12]);
        assert_eq!(p.location, PEOPLE_LOC_ON_MAP);
        assert_eq!(p.type_, 2);
        assert_eq!(p.type_ped, 8);
        assert_eq!(p.unkn14[7], 0xAB);
        let s = Scenarios::parse(&[8, 0, 2, 0x5C, 21, 41, 3, 8]);
        assert_eq!((s.tilex, s.tiley, s.tilez, s.type_), (21, 41, 3, SCENARIO_TYPE_TRIGGER));
        assert_eq!(Cars::parse(&[]).sub_type, 0);
    }
}
