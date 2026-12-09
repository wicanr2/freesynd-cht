// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/maprenderer.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/maprenderer.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 戰場地圖的繪製：依等角投影的順序畫 tile，每畫完一格就畫站在那一格上的物件。
//!
//! 與 C++ 的差異：
//!
//! - C++ 以物件池（`Pool<ObjectToDraw>`）配置單向鏈結串列的節點，`std::map<int, ObjectToDraw *>` 以 tile 為鍵；
//!   Rust 版每格一個 `Vec`，插入規則相同（同一格內由後往前排序），沒有物件池。
//! - 不持有任務與選取，`render` 時傳入。
//! - C++ 除錯版按住左 Alt 時畫出選取幹員的路徑（`showPath`）；Rust 版沒有這個除錯功能。

use std::collections::HashMap;

use fs_engine::common::Point2D;
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::canvas::Canvas;
use fs_engine::gfx::tile::{TILE_HEIGHT, TILE_WIDTH};
use fs_engine::gfx::tile_manager::TileManager;
use fs_kernel::model::ids::{PedId, StaticId, VehicleId, WeaponId};
use fs_kernel::model::map_object::{MapObject, MapObjectBase};
use fs_kernel::model::mission::Mission;
use fs_kernel::model::position::TilePoint;

/// 戰場左側控制面板的寬度，對應 `MapRenderer::kGameplayPanelWidth`。
pub const GAMEPLAY_PANEL_WIDTH: i32 = 128;

/// 要畫的物件，取代 C++ 的 `MapObject *`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawRef {
    Ped(PedId),
    Vehicle(VehicleId),
    Weapon(WeaponId),
    Static(StaticId),
    /// sfx 物件在 `Mission::sfx_objects` 的索引。
    Sfx(usize),
}

impl DrawRef {
    fn base(self, mission: &Mission) -> &MapObjectBase {
        match self {
            DrawRef::Ped(p) => mission.ped(p).base(),
            DrawRef::Vehicle(v) => mission.vehicle(v).base(),
            DrawRef::Weapon(w) => mission.weapon(w).base(),
            DrawRef::Static(s) => mission.statics()[s.index()].base(),
            DrawRef::Sfx(i) => mission.sfx_objects()[i].base(),
        }
    }

    fn draw(self, canvas: &mut Canvas, anim_mgr: &AnimationManager, mission: &Mission, screen_pos: &Point2D) {
        match self {
            DrawRef::Ped(p) => mission.ped(p).draw(canvas, anim_mgr, screen_pos, mission.weapons()),
            DrawRef::Vehicle(v) => mission.vehicle(v).draw(canvas, anim_mgr, screen_pos),
            DrawRef::Weapon(w) => mission.weapon(w).draw(canvas, anim_mgr, screen_pos),
            DrawRef::Static(s) => mission.statics()[s.index()].draw(canvas, anim_mgr, screen_pos),
            DrawRef::Sfx(i) => mission.sfx_objects()[i].draw(canvas, anim_mgr, screen_pos),
        }
    }
}

/// 對應 C++ `MapRenderer`。
#[derive(Debug, Clone, Default)]
pub struct MapRenderer {
    /// 每格 tile 要畫的物件，由後往前排序，對應 `objectsByTile_`。
    objects_by_tile: HashMap<i32, Vec<DrawRef>>,
}

impl MapRenderer {
    pub fn new() -> MapRenderer {
        MapRenderer::default()
    }

    /// 以 tile 座標算出的鍵，對應 `tileHashKey`。
    fn tile_hash_key(tile_pos: &TilePoint) -> i32 {
        tile_pos.tx | (tile_pos.ty << 8) | (tile_pos.tz << 16)
    }

    /// 畫 tile 與地圖上的物件。`viewport` 是畫面左上角（不含控制面板）在地圖投影上的位置；
    /// `game_w`、`game_h` 是目前畫布大小。對應 `render`。
    pub fn render(
        &mut self,
        canvas: &mut Canvas,
        anim_mgr: &AnimationManager,
        tile_mgr: &TileManager,
        mission: &Mission,
        viewport: Point2D,
        game_w: i32,
        game_h: i32,
    ) {
        // C++ 的 TODO：有些廣告看板缺一角
        let map = mission.get_map();
        let mtp = map.screen_to_tile_point(viewport.x, viewport.y);
        let sw = mtp.tx;
        // widthOffset 是加寬的畫面在等角座標中的寬度：畫面由左到右 tile_y 減少 gameWidth / kTileWidth，
        // 所以 sh 要提早這麼多列才蓋得到右上角；chk 加上同樣的偏移讓 shm（= sh + chk）不變，
        // 左下角照樣蓋滿（C++ 註解）
        let width_offset = game_w / TILE_WIDTH;
        let chk = game_w / (TILE_WIDTH / 2) + 2 + game_h / (TILE_HEIGHT / 3) + map.max_z() * 2 + width_offset;
        let sh = mtp.ty - 8 - width_offset;
        let shm = sh + chk;

        self.list_objects_to_draw(mission, viewport, game_w, game_h);

        let cmw = viewport.x + game_w - GAMEPLAY_PANEL_WIDTH + 128;
        let cmh = viewport.y + game_h + 128;
        let cmx = viewport.x - GAMEPLAY_PANEL_WIDTH;
        // z = 0 是小地圖資料與地圖資料
        let chky = if sh < 0 { 0 } else { sh };
        let zr = shm + map.max_z() + 1;
        // 提早 4 格開始，讓畫在控制面板欄（x = 0..127）的 tile 在面板下方也畫得到（C++ 註解）
        let sw_ext = sw - GAMEPLAY_PANEL_WIDTH / (TILE_WIDTH / 2);
        for inc in 0..zr {
            let ye = sh + inc;
            let ys = ye - map.max_z() - 2;
            // 下一個要畫的 tile 的 z
            let mut tile_z = map.max_z() + 1;
            for yb in ys..ye {
                if yb < 0 || yb < sh || yb >= shm {
                    tile_z -= 1;
                    continue;
                }
                // 要畫的 tile 的 y
                let mut tile_y = yb;
                let mut tile_x = sw_ext;
                while tile_y >= chky && tile_x < map.max_x() {
                    if tile_x < 0 || tile_y >= map.max_y() {
                        tile_y -= 1;
                        tile_x += 1;
                        continue;
                    }
                    let screen_w = (map.max_x() + (tile_x - tile_y)) * (TILE_WIDTH / 2);
                    let coord_h = ((map.max_z() + tile_x + tile_y) - (tile_z - 1)) * (TILE_HEIGHT / 3);
                    if screen_w >= viewport.x - GAMEPLAY_PANEL_WIDTH - TILE_WIDTH * 2
                        && screen_w + TILE_WIDTH * 2 < cmw
                        && coord_h >= viewport.y - TILE_HEIGHT * 2
                        && coord_h + TILE_HEIGHT * 2 < cmh
                    {
                        // 畫 tile
                        if tile_z < map.max_z() {
                            let tile = map.get_tile_at(tile_x, tile_y, tile_z);
                            if tile.not_transparent() {
                                let mut dx = 0;
                                let mut dy = 0;
                                if screen_w - viewport.x < 0 {
                                    dx = -(screen_w - viewport.x);
                                }
                                if coord_h - viewport.y < 0 {
                                    dy = -(coord_h - viewport.y);
                                }
                                if dx < TILE_WIDTH + GAMEPLAY_PANEL_WIDTH && dy < TILE_HEIGHT {
                                    tile_mgr.draw_tile(canvas, tile, screen_w - cmx, coord_h - viewport.y);
                                }
                            }
                        }

                        // 畫這一格上的物件
                        if tile_z >= 1 {
                            let current_tile = TilePoint::new(tile_x, tile_y, tile_z - 1);
                            let screen_pos = Point2D::new(
                                screen_w - cmx + TILE_WIDTH / 2,
                                coord_h - viewport.y + TILE_HEIGHT / 3 * 2,
                            );
                            self.draw_objects_on_tile(canvas, anim_mgr, mission, &current_tile, &screen_pos);
                        }
                    }
                    tile_y -= 1;
                    tile_x += 1;
                }
                tile_z -= 1;
            }
        }

        self.free_unreleased_resources();
    }

    /// 列出畫面範圍內要畫的物件：行人、車輛、地上的武器、靜態物件、sfx。對應 `listObjectsToDraw`。
    fn list_objects_to_draw(&mut self, mission: &Mission, viewport: Point2D, game_w: i32, game_h: i32) {
        // 行人
        for (i, p) in mission.peds().iter().enumerate() {
            if p.base().is_drawable()
                && Self::is_object_inside_drawing_area(mission, p.base(), viewport, game_w, game_h)
            {
                self.add_object_to_draw(mission, DrawRef::Ped(PedId(i as u16)));
            }
        }
        // 車輛
        for (i, v) in mission.vehicles().iter().enumerate() {
            if Self::is_object_inside_drawing_area(mission, v.base(), viewport, game_w, game_h) {
                self.add_object_to_draw(mission, DrawRef::Vehicle(VehicleId(i as u16)));
            }
        }
        // 地上的武器
        for &wid in mission.weapons_on_ground() {
            let w = mission.weapon(wid);
            if w.base().is_drawable()
                && Self::is_object_inside_drawing_area(mission, w.base(), viewport, game_w, game_h)
            {
                self.add_object_to_draw(mission, DrawRef::Weapon(wid));
            }
        }
        // 靜態物件
        for (i, s) in mission.statics().iter().enumerate() {
            if Self::is_object_inside_drawing_area(mission, s.base(), viewport, game_w, game_h) {
                self.add_object_to_draw(mission, DrawRef::Static(StaticId(i as u16)));
            }
        }
        // sfx 物件
        for (i, s) in mission.sfx_objects().iter().enumerate() {
            if s.base().is_drawable()
                && Self::is_object_inside_drawing_area(mission, s.base(), viewport, game_w, game_h)
            {
                self.add_object_to_draw(mission, DrawRef::Sfx(i));
            }
        }
    }

    /// 物件是否出現在畫面上。範圍比畫面大，物件進出畫面時才不會突然出現。對應 `isObjectInsideDrawingArea`。
    fn is_object_inside_drawing_area(
        mission: &Mission,
        object: &MapObjectBase,
        viewport: Point2D,
        game_w: i32,
        game_h: i32,
    ) -> bool {
        let ov = mission.get_map().tile_to_screen_point(object.position());
        ov.x > viewport.x - GAMEPLAY_PANEL_WIDTH - TILE_WIDTH / 2
            && ov.y > viewport.y
            && ov.x <= viewport.x + game_w - GAMEPLAY_PANEL_WIDTH + 10
            && ov.y <= viewport.y + game_h + object.position().tz * 48
    }

    /// 畫某一格上的物件並移出清單，回傳畫了幾個。對應 `drawObjectsOnTile`。
    fn draw_objects_on_tile(
        &mut self,
        canvas: &mut Canvas,
        anim_mgr: &AnimationManager,
        mission: &Mission,
        tile_pos: &TilePoint,
        screen_pos: &Point2D,
    ) -> usize {
        let Some(list) = self.objects_by_tile.remove(&Self::tile_hash_key(tile_pos)) else {
            return 0;
        };
        for obj in &list {
            obj.draw(canvas, anim_mgr, mission, screen_pos);
        }
        list.len()
    }

    /// 把物件加到它所在那一格的清單，同一格內由後往前排序。對應 `addObjectToDraw`。
    fn add_object_to_draw(&mut self, mission: &Mission, obj: DrawRef) {
        let base = obj.base(mission);
        let tile_key = if matches!(obj, DrawRef::Vehicle(_)) {
            // 車輛比一格大，算在上面一格（z + 1），下面的 tile 要先畫
            let mut vehicle_pos = *base.position();
            vehicle_pos.tz += 1;
            Self::tile_hash_key(&vehicle_pos)
        } else {
            Self::tile_hash_key(base.position())
        };

        let list = self.objects_by_tile.entry(tile_key).or_default();
        if list.is_empty() {
            // 這一格的第一個物件
            list.push(obj);
        } else if base.is_behind_object_on_same_tile(list[0].base(mission)) {
            // 放在最前面
            list.insert(0, obj);
        } else {
            // 放在第一個比它前面的物件之前，沒有就放最後
            match (1..list.len()).find(|&j| base.is_behind_object_on_same_tile(list[j].base(mission))) {
                Some(j) => list.insert(j, obj),
                None => list.push(obj),
            }
        }
    }

    /// 列出但沒畫到的物件移出清單，對應 `freeUnreleasedResources`。
    fn free_unreleased_resources(&mut self) {
        self.objects_by_tile.clear();
    }
}
