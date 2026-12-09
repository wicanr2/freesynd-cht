// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/include/fs-kernel/mgr/mapmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `kernel/src/mgr/mapmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 地圖快取。C++ 以 `std::map<int, Map *>` 保存載入過的地圖並回傳裸指標；Rust 版保存 `Arc<Map>`，
//! 由 `Mission` 與 `MissionBriefing` 共用（地圖載入後不再變動）。C++ 持有的 `TileManager *` 改由呼叫端傳入。

use std::collections::BTreeMap;
use std::sync::Arc;

use fs_engine::gfx::tile_manager::TileManager;
use fs_utils::io::file::FilePaths;

use crate::model::map::Map;

/// 對應 C++ `MapManager`。
#[derive(Debug, Default)]
pub struct MapManager {
    maps: BTreeMap<u16, Arc<Map>>,
}

impl MapManager {
    pub fn new() -> MapManager {
        MapManager::default()
    }

    /// 對應 `loadMap(i_mapNum)`：快取中有就直接回傳，否則讀 `mapNN.dat` 並套用兩張地圖的修補。
    pub fn load_map(&mut self, i_map_num: u16, tile_manager: &TileManager, paths: &FilePaths) -> Option<Arc<Map>> {
        log::debug!(target: "MapManager", "loading map {i_map_num}");
        if let Some(m) = self.maps.get(&i_map_num) {
            log::debug!(target: "MapManager", "Map is already in cache");
            return Some(Arc::clone(m));
        }
        let filename = format!("map{i_map_num:02}.dat");
        log::debug!(target: "MapManager", "Load new map from file {filename}");
        let map_data = paths.load_original_file(&filename).ok()?;
        let mut map = Map::new(tile_manager, i_map_num);
        map.load_map(&map_data);
        if i_map_num == 0x27 {
            // 修補地圖 0x27 的一塊空洞
            for y in 63..=67 {
                for x in 60..=62 {
                    map.patch_map(x, y, 1, 0x27);
                }
            }
        }
        if i_map_num == 0x5B {
            for y in 27..=29 {
                map.patch_map(49, y, 2, 0);
            }
        }
        let m = Arc::new(map);
        self.maps.insert(i_map_num, Arc::clone(&m));
        Some(m)
    }

    /// 對應 `loadPalette(paletteId)`。
    pub fn load_palette(&self, palette_id: i32, tile_manager: &mut TileManager, paths: &FilePaths) -> bool {
        tile_manager.set_palette(paths, palette_id)
    }

    /// 快取中的地圖數。
    pub fn num_cached(&self) -> usize {
        self.maps.len()
    }
}
