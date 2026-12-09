// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/src/model/pedpathfinding.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 行人的尋路與移動。函式宣告在 C++ `ped.h`，資料結構在 `pathsurfaces.h`（見 `path_surfaces.rs`）。
//!
//! | C++ | Rust |
//! |---|---|
//! | `PedInstance::initMovementToDestination` | [`Mission::ped_init_movement_to_destination`] |
//! | `floodMap`、`removeTilesWithNoChildsFromBase`／`FromTarget` | 私有函式 `flood_map`、`remove_tiles_with_no_childs` |
//! | `createPath` | 私有函式 `create_path` |
//! | `buildFinalDestinationPath` | `Mission::ped_build_final_destination_path`（私有） |
//! | `doMove` | [`Mission::ped_do_move`] |
//! | `moveToDir`、`getClosestDirs` | [`Mission::ped_move_to_dir`]、[`get_closest_dirs`] |
//!
//! 地表資料讀 `Mission::mtsurfaces` 與 `Mission::mdpoints`，洪泛在 `Mission::mdpoints_cp` 上做，三者的索引都是
//! `x + y * mmax_x + z * mmax_m_xy`。C++ 的 `floodPointDesc *` 改存這個索引。
//!
//! `initMovementToDestination` 的做法：
//!
//! 1. 把 `mdpoints` 複製到 `mdpoints_cp`，從起點與終點輪流向外擴一層（`floodMap`），新點記下層數 `lvl`，
//!    直到兩邊相鄰（兩點都標 `LINK`）或有一邊擴不出新點。
//! 2. 清掉沒用的點：產生連結那一側多擴的一層、連結層中不是連結的點、沒有下一層鄰點的點。
//! 3. `createPath` 從起點沿層數加一走到連結，再沿終點那一側的層數減一走到終點。每步在鄰點中取分數最低者，
//!    分數相同取先檢查到的：同一側上下樓 3、斜走 2、平地直走 1、樓梯上直走 3；跨到另一側上下樓 0、斜走 -1、
//!    平地直走 -2、樓梯上直走 -1。
//! 4. `buildFinalDestinationPath` 在進出樓梯的地方補上 tile 邊緣的點，最後一點換成目的地的 tile 內偏移。
//!
//! C++ 把每個方向各寫一段幾乎相同的程式碼；這裡依 `STEPS` 的順序走訪，順序與 C++ 展開的順序相同：
//! 往上一層（`dirh`）、往下一層（`dirl`）各 4 個方向（南、東、北、西），同層（`dirm`）8 個方向（南、東南、東、
//! 東北、北、西北、西、西南）。
//!
//! 數值照 C++：層數與索引用 `unsigned short`（`u16`，超過 65535 時照 C++ 繞回），`createPath` 的分數用 `char`（`i8`）。
//!
//! 與 C++ 的差異（都只在 C++ 為未定義行為或不會結束的情況）：
//!
//! - 地表陣列的索引超出範圍時，C++ 越界讀寫；Rust 記錄錯誤並把該鄰點當作不可走。`mdpoints` 尚未建立
//!   （`setSurfaces` 之前）時 `initMovementToDestination` 回傳 `false`，`moveToDir` 回傳 8。
//! - `createPath` 某步找不到下一點時，C++ 推入 (0, 0, 0) 並從那裡繼續。之後若回到同樣的狀態（目前點、走的是哪一側、
//!   能否跨側），C++ 會無限推入直到記憶體用盡；Rust 偵測到這個循環就記錄錯誤、清空路徑（行人不動）。
//!   會結束的情況與 C++ 相同，包含推入 (0, 0, 0) 的那一點。
//! - `buildFinalDestinationPath` 在路徑一點都沒推入時對空的 `std::list` 呼叫 `back()`；Rust 略過。
//! - `doMove` 的 `hold_on_.pathBlocker` 為空時 C++ 解參考空指標；Rust 視為不擋路。
//! - `moveToDir` 的方向大於等於 256 時，C++ 每步的位移都是 0，內層迴圈不會結束；Rust 記錄錯誤並停止移動。
//! - `moveToDir` 在非走向定點、`bounce` 為假、`dir_modifier` 非 0 時碰到不能走的格子，C++ 不跳出也不換方向
//!   （`dir_modifier` 停在 4），外層迴圈不會結束。Rust 在連續沒有前進、且方向與 `dir_move` 回到先前出現過的狀態時
//!   記錄錯誤並跳出，回傳當時的遮罩。其他沒有前進的情況狀態不會重複，結果與 C++ 相同。
//!
//! 與 C++ 參考版（commit 6f34330）在隨機合成地表上的對拍見測試 `cross_check_with_reference_version`。

use std::collections::BTreeSet;

use fs_utils::common::PI;

use super::cpp_cast::f64_to_i32;
use super::ids::{ObjRef, PedId};
use super::map_object::compute_direction;
use super::mission::{Mission, SimEnv};
use super::path::DirMoveType;
use super::path_surfaces::{FloodPointDesc, LvlNodesDesc, ToSetDesc, map_flood_desc as fd};
use super::ped::PA_SM_FOLLOWING;
use super::position::{TilePoint, WorldPoint};

/// 鄰點在哪一個方向位元組。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// `dirh`：上一層。
    Up,
    /// `dirl`：下一層。
    Down,
    /// `dirm`：同一層。
    Ground,
}

/// `createPath` 依移動方式給分。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepKind {
    /// 上下層。
    Vertical,
    /// 同層直走（南、東、北、西），分數看目標是否為樓梯。
    Straight,
    /// 同層斜走。
    Diagonal,
}

/// 一個方向：位元組、遮罩、座標增量、給分方式。
#[derive(Debug, Clone, Copy)]
struct Step {
    layer: Layer,
    mask: u8,
    dx: i32,
    dy: i32,
    dz: i32,
    kind: StepKind,
}

const fn step(layer: Layer, mask: u8, dx: i32, dy: i32, kind: StepKind) -> Step {
    let dz = match layer {
        Layer::Up => 1,
        Layer::Down => -1,
        Layer::Ground => 0,
    };
    Step { layer, mask, dx, dy, dz, kind }
}

/// 所有方向，順序同 C++ 的展開順序（`floodMap`、`removeTilesWithNoChilds*`、`createPath` 都一樣）。
const STEPS: [Step; 16] = {
    use Layer::{Down, Ground, Up};
    use StepKind::{Diagonal, Straight, Vertical};
    [
        step(Up, 0x01, 0, 1, Vertical),
        step(Up, 0x04, 1, 0, Vertical),
        step(Up, 0x10, 0, -1, Vertical),
        step(Up, 0x40, -1, 0, Vertical),
        step(Down, 0x01, 0, 1, Vertical),
        step(Down, 0x04, 1, 0, Vertical),
        step(Down, 0x10, 0, -1, Vertical),
        step(Down, 0x40, -1, 0, Vertical),
        step(Ground, 0x01, 0, 1, Straight),
        step(Ground, 0x02, 1, 1, Diagonal),
        step(Ground, 0x04, 1, 0, Straight),
        step(Ground, 0x08, 1, -1, Diagonal),
        step(Ground, 0x10, 0, -1, Straight),
        step(Ground, 0x20, -1, -1, Diagonal),
        step(Ground, 0x40, -1, 0, Straight),
        step(Ground, 0x80, -1, 1, Diagonal),
    ]
};

/// 點 `p` 有沒有 `s` 這個方向。
fn has_step(p: &FloodPointDesc, s: &Step) -> bool {
    let dirs = match s.layer {
        Layer::Up => p.dirh,
        Layer::Down => p.dirl,
        Layer::Ground => p.dirm,
    };
    (dirs & s.mask) == s.mask
}

/// 地表陣列的維度，算線性索引用。
#[derive(Debug, Clone, Copy)]
struct Dims {
    mmax_x: i32,
    mmax_m_xy: i32,
    len: usize,
}

impl Dims {
    /// `x + y * mmax_x + z * mmax_m_xy`。C++ 不檢查範圍；這裡超出陣列時回傳 `None`。
    /// 座標本身超出 0..mmax_x 但線性索引仍在陣列內的情況與 C++ 相同，取到相鄰列的點。
    fn index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let i = x.wrapping_add(y.wrapping_mul(self.mmax_x)).wrapping_add(z.wrapping_mul(self.mmax_m_xy));
        (i >= 0 && (i as usize) < self.len).then_some(i as usize)
    }
}

fn out_of_surfaces(x: i32, y: i32, z: i32) {
    log::error!(target: "PedInstance", "pathfinding: ({x}, {y}, {z}) is outside the surface arrays");
}

/// 對應 `getClosestDirs(dir, closest, closer)`：與 `dir` 最接近、次接近的兩個正方向（0、64、128、192），
/// 回傳反彈時方向修正的正負號。
pub fn get_closest_dirs(dir: i32, closest: &mut i32, closer: &mut i32) -> i32 {
    let m = dir & 0x003F;
    if m == 0 {
        *closest = (dir + 64) & 0x00C0;
        *closer = (256 + dir - 64) & 0x00C0;
        return 1;
    } else if m < 32 {
        *closest = dir & 0x00C0;
        *closer = (dir + 64) & 0x00C0;
        return -1;
    } else {
        *closest = (dir + 64) & 0x00C0;
        *closer = dir & 0x00C0;
    }
    1
}

/// `floodMap` 中一側（起點或終點）從第 `lvl` 層向外擴一層，回傳該層結束的索引 `mindx`。
/// `own` 是這一側的旗標，`other` 是另一側的；碰到另一側的點時兩點都標 `LINK`、`lt` 設為 `own`、`lnknr` 設為假。
#[allow(clippy::too_many_arguments)]
fn flood_one_level(
    pts: &mut [FloodPointDesc],
    dims: Dims,
    v: &mut Vec<ToSetDesc>,
    n: &[LvlNodesDesc],
    lvl: u16,
    own: u8,
    other: u8,
    lt: &mut u8,
    lnknr: &mut bool,
) -> u16 {
    let cur = n[lvl as usize];
    let mindx = cur.indxs.wrapping_add(cur.n);
    let nlvl = lvl.wrapping_add(1);
    let mut i = cur.indxs;
    while i < mindx {
        let bref = v[i as usize];
        let desc = pts[bref.node];
        for s in &STEPS {
            if !has_step(&desc, s) {
                continue;
            }
            let (x, y, z) = (bref.coords.x + s.dx, bref.coords.y + s.dy, bref.coords.z + s.dz);
            let Some(ni) = dims.index(x, y, z) else {
                out_of_surfaces(x, y, z);
                continue;
            };
            let sn = &mut pts[ni];
            if (sn.bf_node_desc & (fd::WALKABLE | fd::BASE_POINT | fd::TARGET_POINT)) == fd::WALKABLE {
                sn.lvl = nlvl;
                sn.bf_node_desc |= own;
                v.push(ToSetDesc { coords: WorldPoint::new(x, y, z), node: ni });
            } else if (sn.bf_node_desc & other) != 0 {
                pts[bref.node].bf_node_desc |= fd::LINK;
                pts[ni].bf_node_desc |= fd::LINK;
                *lt = own;
                *lnknr = false;
            }
        }
        i += 1;
    }
    mindx
}

/// 取消 `v[start..start + n]` 這些點的 `own` 旗標（C++ 用 `^=`）並把層數歸零；`only_unlinked` 時只處理沒有 `LINK` 的點。
/// 回傳處理的點數。
fn unset_level(pts: &mut [FloodPointDesc], v: &[ToSetDesc], level: LvlNodesDesc, own: u8, only_unlinked: bool) -> u16 {
    let mut nr: u16 = 0;
    for k in 0..level.n as usize {
        let Some(t) = v.get(level.indxs as usize + k) else { break };
        let p = &mut pts[t.node];
        if !only_unlinked || (p.bf_node_desc & fd::LINK) == 0 {
            p.bf_node_desc ^= own;
            p.lvl = 0;
            nr = nr.wrapping_add(1);
        }
    }
    nr
}

/// 對應 `removeTilesWithNoChildsFromBase`／`removeTilesWithNoChildsFromTarget`（兩者只差旗標）：
/// 從第 `lvl - 1` 層的最後一點往回到索引 1，鄰點中沒有層數加一者就取消旗標。
fn remove_tiles_with_no_childs(
    pts: &mut [FloodPointDesc],
    dims: Dims,
    mut lvl: u16,
    v: &[ToSetDesc],
    n: &[LvlNodesDesc],
    own: u8,
) {
    if lvl <= 1 {
        return;
    }
    lvl -= 1;
    let mut indx = n[lvl as usize].indxs.wrapping_add(n[lvl as usize].n);
    indx = indx.wrapping_sub(1);
    loop {
        let Some(&bref) = v.get(indx as usize) else {
            // C++ 越界讀取；只有 u16 繞回時才會發生
            log::error!(target: "PedInstance", "removeTilesWithNoChilds: index {indx} outside {} nodes", v.len());
            return;
        };
        let desc = pts[bref.node];
        let lvl_child = desc.lvl.wrapping_add(1);
        let mut remv = true;
        for s in &STEPS {
            if !has_step(&desc, s) {
                continue;
            }
            let (x, y, z) = (bref.coords.x + s.dx, bref.coords.y + s.dy, bref.coords.z + s.dz);
            match dims.index(x, y, z) {
                Some(ni) => {
                    if lvl_child == pts[ni].lvl {
                        remv = false;
                    }
                }
                None => out_of_surfaces(x, y, z),
            }
        }
        if remv {
            let p = &mut pts[bref.node];
            p.bf_node_desc ^= own;
            p.lvl = 0;
        }
        indx = indx.wrapping_sub(1);
        if indx == 0 {
            break;
        }
    }
}

/// 對應 `floodMap(m, clippedDestPt, mdpmirror)`：在 `pts`（`mdpoints_cp`）上從 `base`、`target` 兩側洪泛。
/// 兩側連不起來時回傳 `false`。`base`、`target` 的索引由呼叫端確認在範圍內。
fn flood_map(pts: &mut [FloodPointDesc], dims: Dims, base: &TilePoint, target: &TilePoint) -> bool {
    // C++ 未初始化；只在 lnknr 變成假之後讀取，那時一定已設定
    let mut lt: u8 = 0;
    let mut blvl: u16 = 0;
    let mut tlvl: u16 = 0;
    let mut bv: Vec<ToSetDesc> = Vec::with_capacity(8192);
    let mut tv: Vec<ToSetDesc> = Vec::with_capacity(8192);

    let Some(bi) = dims.index(base.tx, base.ty, base.tz) else { return false };
    pts[bi].bf_node_desc |= fd::BASE_POINT;
    bv.push(ToSetDesc { coords: WorldPoint::new(base.tx, base.ty, base.tz), node: bi });
    let Some(ti) = dims.index(target.tx, target.ty, target.tz) else { return false };
    pts[ti].bf_node_desc |= fd::TARGET_POINT | fd::CONSTANT;
    tv.push(ToSetDesc { coords: WorldPoint::new(target.tx, target.ty, target.tz), node: ti });

    let mut bn: Vec<LvlNodesDesc> = Vec::with_capacity(512);
    let mut tn: Vec<LvlNodesDesc> = Vec::with_capacity(512);
    bn.push(LvlNodesDesc { indxs: 0, n: 1 });
    tn.push(LvlNodesDesc { indxs: 0, n: 1 });
    let mut nodeset;
    let mut lnknr = true;

    loop {
        let mindx =
            flood_one_level(pts, dims, &mut bv, &bn, blvl, fd::BASE_POINT, fd::TARGET_POINT, &mut lt, &mut lnknr);
        let ladd = LvlNodesDesc { indxs: mindx, n: (bv.len() as u16).wrapping_sub(mindx) };
        if ladd.n > 0 {
            nodeset = true;
            bn.push(ladd);
            blvl = blvl.wrapping_add(1);
        } else {
            nodeset = false;
            break;
        }
        if !lnknr {
            break;
        }
        let mindx =
            flood_one_level(pts, dims, &mut tv, &tn, tlvl, fd::TARGET_POINT, fd::BASE_POINT, &mut lt, &mut lnknr);
        let ladd = LvlNodesDesc { indxs: mindx, n: (tv.len() as u16).wrapping_sub(mindx) };
        if ladd.n > 0 {
            nodeset = true;
            tn.push(ladd);
            tlvl = tlvl.wrapping_add(1);
        } else {
            nodeset = false;
            break;
        }
        if !lnknr {
            break;
        }
    }

    if !nodeset && lnknr {
        return false;
    }
    if blvl as usize == bn.len() {
        blvl = blvl.wrapping_sub(1);
    }
    if tlvl as usize == tn.len() {
        tlvl = tlvl.wrapping_sub(1);
    }
    // 產生連結的那一側最後擴出的一層沒有用
    if nodeset {
        if lt == fd::BASE_POINT {
            unset_level(pts, &bv, bn[blvl as usize], fd::BASE_POINT, false);
            blvl = blvl.wrapping_sub(1);
        } else {
            unset_level(pts, &tv, tn[tlvl as usize], fd::TARGET_POINT, false);
            tlvl = tlvl.wrapping_sub(1);
        }
    }

    // 連結所在的那一層中不是連結的點也沒有用
    if blvl != 0 {
        let nr = unset_level(pts, &bv, bn[blvl as usize], fd::BASE_POINT, true);
        bn[blvl as usize].n = bn[blvl as usize].n.wrapping_sub(nr);
    }
    if tlvl != 0 {
        let nr = unset_level(pts, &tv, tn[tlvl as usize], fd::TARGET_POINT, true);
        tn[tlvl as usize].n = tn[tlvl as usize].n.wrapping_sub(nr);
    }

    remove_tiles_with_no_childs(pts, dims, blvl, &bv, &bn, fd::BASE_POINT);
    remove_tiles_with_no_childs(pts, dims, tlvl, &tv, &tn, fd::TARGET_POINT);
    true
}

/// 對應 `createPath(m, mdpmirror, pathToDestination)`：從 `base` 沿洪泛的層數走到終點，每步推入一個 tile 中心。
fn create_path(pts: &[FloodPointDesc], mtsurfaces: &[u8], dims: Dims, base: &TilePoint, path: &mut Vec<TilePoint>) {
    let mut current = WorldPoint::new(base.tx, base.ty, base.tz);
    let mut ct: u8 = fd::BASE_POINT;
    let mut tnr = true;
    let mut np = true;
    // 找不到下一點而從 (0, 0, 0) 重來時的 (ct, np)；同樣狀態第二次出現代表 C++ 不會結束
    let mut restarts: BTreeSet<(u8, bool)> = BTreeSet::new();

    loop {
        let mut nt = ct;
        let mut dist: i8 = 5;
        let mut toadd = WorldPoint::default();
        let pfdp = match dims.index(current.x, current.y, current.z) {
            Some(ci) => pts[ci],
            None => {
                out_of_surfaces(current.x, current.y, current.z);
                FloodPointDesc::default()
            }
        };
        let lvl_child: u16 = if ct == fd::BASE_POINT { pfdp.lvl.wrapping_add(1) } else { pfdp.lvl.wrapping_sub(1) };
        for s in &STEPS {
            if !has_step(&pfdp, s) {
                continue;
            }
            let c = WorldPoint::new(current.x + s.dx, current.y + s.dy, current.z + s.dz);
            let Some(ni) = dims.index(c.x, c.y, c.z) else {
                out_of_surfaces(c.x, c.y, c.z);
                continue;
            };
            let sn = pts[ni];
            let stairs = || Mission::is_stairs(mtsurfaces.get(ni).copied().unwrap_or(0));
            if (sn.bf_node_desc & ct) != 0 {
                if lvl_child == sn.lvl {
                    let score: i8 = match s.kind {
                        StepKind::Vertical => 3,
                        StepKind::Diagonal => 2,
                        StepKind::Straight => {
                            if stairs() {
                                3
                            } else {
                                1
                            }
                        }
                    };
                    if score < dist {
                        toadd = c;
                        dist = score;
                    }
                }
            } else if np && (sn.bf_node_desc & (fd::BASE_POINT | fd::TARGET_POINT)) != 0 {
                let score: i8 = match s.kind {
                    StepKind::Vertical => 0,
                    StepKind::Diagonal => -1,
                    StepKind::Straight => {
                        if stairs() {
                            -1
                        } else {
                            -2
                        }
                    }
                };
                if score < dist {
                    nt = sn.bf_node_desc & (fd::BASE_POINT | fd::TARGET_POINT);
                    dist = score;
                    toadd = c;
                }
            }
            if (sn.bf_node_desc & fd::CONSTANT) != 0 {
                tnr = false;
            }
        }
        if dist < 1 {
            np = false;
            ct = nt;
        }
        // C++：找不到下一點時 toadd 是 WorldPoint() 的 (0, 0, 0)，照樣推入並從那裡繼續
        if dist == 5 && tnr && !restarts.insert((ct, np)) {
            log::error!(target: "PedInstance", "createPath: no next tile from {current:?}, the reference version would loop forever");
            path.clear();
            return;
        }
        path.push(TilePoint::new(toadd.x, toadd.y, toadd.z));
        current = toadd;
        if !tnr {
            break;
        }
    }
}

/// 進出樓梯時補上的兩個點：前一點與本點在 tile 內的 (ox, oy)。
type EdgePair = ((i32, i32), (i32, i32));

/// 進出樓梯的修正表。`[樓梯類型 1..4][第一個 z 差、z 差 0][軸差 1、軸差 -1]`，軸是類型 1、2 的 x，類型 3、4 的 y。
type StairTable = [[[EdgePair; 2]; 2]; 4];

/// 從樓梯走到非樓梯（`twd` 是樓梯、`twdn` 不是），第一個 z 差是 -1。
const LEAVE_STAIRS: StairTable = [
    // 0x01
    [[((0, 0), (255, 0)), ((255, 0), (0, 0))], [((0, 255), (255, 255)), ((255, 255), (0, 255))]],
    // 0x02
    [[((0, 255), (255, 255)), ((255, 255), (0, 255))], [((0, 0), (255, 0)), ((255, 0), (0, 0))]],
    // 0x03
    [[((255, 0), (255, 255)), ((255, 255), (255, 0))], [((0, 255), (255, 255)), ((255, 255), (0, 255))]],
    // 0x04
    [[((0, 0), (0, 255)), ((0, 255), (0, 0))], [((255, 0), (255, 255)), ((255, 255), (255, 0))]],
];

/// 從非樓梯走上樓梯（`twdn` 是樓梯），第一個 z 差是 1。
const ENTER_STAIRS: StairTable = [
    // 0x01
    [[((0, 0), (255, 0)), ((255, 0), (0, 0))], [((0, 255), (255, 255)), ((255, 255), (0, 255))]],
    // 0x02
    [[((0, 255), (255, 255)), ((255, 255), (0, 255))], [((0, 0), (255, 0)), ((255, 0), (0, 0))]],
    // 0x03
    [[((255, 0), (255, 255)), ((255, 255), (255, 0))], [((255, 0), (255, 255)), ((255, 255), (255, 0))]],
    // 0x04
    [[((0, 0), (0, 255)), ((0, 255), (0, 0))], [((255, 0), (255, 255)), ((255, 255), (255, 0))]],
];

/// 進出樓梯時要做的事。
enum StairAction {
    /// 什麼都不推。
    Nothing,
    /// 只推本點。
    PushIt,
    /// 前一點與本點都改偏移後推入。
    Edge(EdgePair),
}

/// `buildFinalDestinationPath` 的 `switch` 一個 case：`first_zf` 為 -1（出樓梯）或 1（進樓梯），`last_zf` 為其相反數。
fn stair_action(table: &StairTable, stair: u8, first_zf: i8, axis: i8, zf: i8) -> StairAction {
    let t = &table[(stair - 1) as usize];
    for (k, z) in [first_zf, 0].into_iter().enumerate() {
        if zf == z {
            match axis {
                0 => return StairAction::PushIt,
                1 => return StairAction::Edge(t[k][0]),
                -1 => return StairAction::Edge(t[k][1]),
                // 都不符合時往下一個 if 走（z 差不會再相符）
                _ => {}
            }
        }
    }
    if zf == -first_zf { StairAction::PushIt } else { StairAction::Nothing }
}

impl Mission {
    fn pf_dims(&self) -> Dims {
        Dims { mmax_x: self.mmax_x, mmax_m_xy: self.mmax_m_xy, len: self.mdpoints.len() }
    }

    /// `mtsurfaces_[x + y * mmax_x_ + z * mmax_m_xy]`，超出範圍時記錄錯誤並取 0。
    fn pf_surface(&self, x: i32, y: i32, z: i32) -> u8 {
        let d = Dims { mmax_x: self.mmax_x, mmax_m_xy: self.mmax_m_xy, len: self.mtsurfaces.len() };
        match d.index(x, y, z) {
            Some(i) => self.mtsurfaces[i],
            None => {
                out_of_surfaces(x, y, z);
                0
            }
        }
    }

    /// 對應 `PedInstance::initMovementToDestination(m, destinationPt)`：計算到目的地的路徑，放進 `movable.dest_path`。
    ///
    /// 目的地先以 `Map::clip` 夾進地圖。行人已死、起點或終點不可走、起點與終點同一格、兩邊連不起來時回傳 `false`
    /// （C++ 這幾種情況都不改速度）。有路徑時以 `setSpeedToMax` 起步；洪泛成功但路徑為空時停下。
    pub fn ped_init_movement_to_destination(&mut self, pid: PedId, destination_pt: &TilePoint) -> bool {
        let p = &mut self.peds[pid.index()];
        p.movable.dest_path.clear();
        if p.shootable.health <= 0 {
            return false;
        }
        let pos = p.base.pos;
        let mut clipped = *destination_pt;
        self.map.clip_tile(&mut clipped);

        let dims = self.pf_dims();
        let (Some(ti), Some(bi)) = (dims.index(clipped.tx, clipped.ty, clipped.tz), dims.index(pos.tx, pos.ty, pos.tz))
        else {
            // C++ 越界讀取；setSurfaces 之前 mdpoints_ 為 NULL
            log::error!(target: "PedInstance", "initMovementToDestination: ped {} has no surface data for {pos} -> {clipped}", pid.index());
            return false;
        };
        if self.mdpoints[ti].bf_node_desc == fd::NON_WALKABLE {
            log::debug!(target: "PedInstance", "Ped {} : Movement to nonwalkable position {clipped}", self.peds[pid.index()].id());
            return false;
        }
        if self.mdpoints[bi].bf_node_desc == fd::NON_WALKABLE {
            log::debug!(target: "PedInstance", "Ped {} : Movement from nonwalkable position {pos}", self.peds[pid.index()].id());
            return false;
        }
        if self.peds[pid.index()].base.same_tile(&clipped) {
            return false;
        }

        let mut mirror = std::mem::take(&mut self.mdpoints_cp);
        mirror.clear();
        mirror.extend_from_slice(&self.mdpoints);
        let flooded = flood_map(&mut mirror, dims, &pos, &clipped);
        let mut cdestpath: Vec<TilePoint> = Vec::with_capacity(256);
        if flooded {
            create_path(&mirror, &self.mtsurfaces, dims, &pos, &mut cdestpath);
        }
        self.mdpoints_cp = mirror;
        if !flooded {
            return false;
        }

        if !cdestpath.is_empty() {
            self.ped_build_final_destination_path(pid, &mut cdestpath, &clipped);
        }

        if self.peds[pid.index()].movable.dest_path.is_empty() {
            self.peds[pid.index()].movable.stop();
            false
        } else {
            self.ped_set_speed_to_max(pid);
            true
        }
    }

    /// 對應 `buildFinalDestinationPath(m, cdestpath, destinationPt)`：把 `createPath` 的 tile 中心轉成 `dest_path`，
    /// 進出樓梯的地方補上 tile 邊緣的點（`cdestpath` 的元素會被改成邊緣偏移，同 C++），最後一點換成目的地的偏移。
    fn ped_build_final_destination_path(
        &mut self,
        pid: PedId,
        cdestpath: &mut [TilePoint],
        destination_pt: &TilePoint,
    ) {
        let pos = self.peds[pid.index()].base.pos;
        let mut prvpn = TilePoint::with_offset(pos.tx, pos.ty, pos.tz, pos.ox, pos.oy, 0);
        let count = cdestpath.len();
        for (i, it) in cdestpath.iter_mut().enumerate() {
            let mut modified = false;
            let twd = self.pf_surface(prvpn.tx, prvpn.ty, prvpn.tz);
            let twdn = self.pf_surface(it.tx, it.ty, it.tz);
            // C++ 的 `char`
            let xf = prvpn.tx.wrapping_sub(it.tx) as i8;
            let yf = prvpn.ty.wrapping_sub(it.ty) as i8;
            let zf = prvpn.tz.wrapping_sub(it.tz) as i8;
            let action = if Mission::is_stairs(twd) {
                if Mission::is_stairs(twdn) {
                    StairAction::PushIt
                } else {
                    let axis = if twd <= 0x02 { xf } else { yf };
                    stair_action(&LEAVE_STAIRS, twd, -1, axis, zf)
                }
            } else if Mission::is_stairs(twdn) {
                let axis = if twdn <= 0x02 { xf } else { yf };
                stair_action(&ENTER_STAIRS, twdn, 1, axis, zf)
            } else {
                StairAction::PushIt
            };
            let dest_path = &mut self.peds[pid.index()].movable.dest_path;
            match action {
                StairAction::Nothing => {}
                StairAction::PushIt => dest_path.push_back(*it),
                StairAction::Edge(((pox, poy), (iox, ioy))) => {
                    prvpn.ox = pox;
                    prvpn.oy = poy;
                    dest_path.push_back(prvpn);
                    it.ox = iox;
                    it.oy = ioy;
                    dest_path.push_back(*it);
                    modified = true;
                }
            }
            prvpn = *it;
            if i + 1 == count {
                if modified {
                    dest_path.push_back(*destination_pt);
                } else {
                    // C++ 註解：在有正確的平滑處理之前，避免走過不可走的 tile
                    let corner = match (xf, yf) {
                        (-1, -1) => Some((0, 0)),
                        (1, -1) => Some((255, 0)),
                        (1, 1) => Some((255, 255)),
                        (-1, 1) => Some((0, 255)),
                        _ => None,
                    };
                    if let Some((cx, cy)) = corner {
                        if let Some(b) = dest_path.back_mut() {
                            b.ox = cx;
                            b.oy = cy;
                        }
                        dest_path.push_back(prvpn);
                    }
                    // C++ 在空的 list 上呼叫 back() 是未定義行為；Rust 略過
                    if let Some(b) = dest_path.back_mut() {
                        b.ox = destination_pt.ox;
                        b.oy = destination_pt.oy;
                    }
                }
            }
        }
    }

    /// `hold_on_.pathBlocker->isPathBlocker()`。只有門（`Static`）會設成擋路物件；C++ 其他物件的 `isPathBlocker` 都回傳假。
    fn pf_hold_on_blocker_is_path_blocker(&self, blocker: Option<ObjRef>) -> bool {
        match blocker {
            Some(ObjRef::Static(s)) => self.statics[s.index()].is_path_blocker(),
            Some(_) => false,
            None => {
                // C++ 解參考空指標
                log::error!(target: "PedInstance", "doMove: hold_on_ is set without a path blocker");
                false
            }
        }
    }

    /// 對應 `PedInstance::doMove(elapsed, pMission)`：沿 `dest_path` 前進 `elapsed` 毫秒。位置有更新時回傳 `true`。
    ///
    /// 被門擋住（`hold_on.way_free` 非 0 且擋路物件仍擋路）且下一點在擋住的範圍內時：`way_free == 1` 原地等待，
    /// 否則清掉路徑並停下。跟隨中（`PA_SM_FOLLOWING`）離路徑終點小於 `dist_to_pos` 時也停下。
    pub fn ped_do_move(&mut self, pid: PedId, elapsed: u32, _env: &mut SimEnv<'_>) -> bool {
        let mut updated = false;
        let mut used_time = elapsed as i32;

        loop {
            let p = &self.peds[pid.index()];
            let Some(&front) = p.movable.dest_path.front() else { break };
            if used_time == 0 {
                break;
            }
            let (nxt_tile_x, nxt_tile_y, nxt_tile_z) = (front.tx, front.ty, front.tz);
            let hold = p.movable.hold_on;
            if hold.way_free != 0 && self.pf_hold_on_blocker_is_path_blocker(hold.path_blocker) {
                let blocked = if hold.xadj != 0 || hold.yadj != 0 {
                    hold.tilex.wrapping_sub(nxt_tile_x).wrapping_abs() <= hold.xadj
                        && hold.tiley.wrapping_sub(nxt_tile_y).wrapping_abs() <= hold.yadj
                        && hold.tilez == nxt_tile_z
                } else {
                    hold.tilex == nxt_tile_x && hold.tiley == nxt_tile_y && hold.tilez == nxt_tile_z
                };
                if blocked {
                    if hold.way_free == 1 {
                        return updated;
                    }
                    // hold_on_.wayFree == 2
                    let p = &mut self.peds[pid.index()];
                    p.movable.dest_path.clear();
                    p.movable.stop();
                    return updated;
                }
            } else {
                self.peds[pid.index()].movable.hold_on.way_free = 0;
            }

            let p = &mut self.peds[pid.index()];
            // C++ 的 TODO：沒有考慮 z，樓梯上的 z 差不正確
            let adx = nxt_tile_x.wrapping_mul(256).wrapping_add(front.ox);
            let ady = nxt_tile_y.wrapping_mul(256).wrapping_add(front.oy);
            let atx = p.base.pos.tx.wrapping_mul(256).wrapping_add(p.base.pos.ox);
            let aty = p.base.pos.ty.wrapping_mul(256).wrapping_add(p.base.pos.oy);
            let diffx = adx.wrapping_sub(atx);
            let diffy = ady.wrapping_sub(aty);

            if diffx.wrapping_abs() < 16 && diffy.wrapping_abs() < 16 {
                let pos = &mut p.base.pos;
                pos.oy = front.oy;
                pos.ox = front.ox;
                pos.tz = nxt_tile_z;
                pos.ty = nxt_tile_y;
                pos.tx = nxt_tile_x;
                p.movable.dest_path.pop_front();
                if p.movable.dest_path.is_empty() {
                    p.movable.stop();
                }
                updated = true;
            } else {
                p.base.set_direction_xy(diffx, diffy);

                let speed = p.movable.speed();
                let mut dx = 0;
                let mut dy = 0;
                let d = (diffx.wrapping_mul(diffx).wrapping_add(diffy.wrapping_mul(diffy)) as f64).sqrt();
                // 不走超過這一段的距離
                let mut avail_time_use = (d / speed as f64) * 1000.0;
                if avail_time_use > used_time as f64 {
                    avail_time_use = used_time as f64;
                }
                if diffx != 0 {
                    dx = f64_to_i32((diffx as f64 * (speed as f64 * avail_time_use) / d) / 1000.0);
                }
                if diffy != 0 {
                    dy = f64_to_i32((diffy as f64 * (speed as f64 * avail_time_use) / d) / 1000.0);
                }

                if dx != 0 || dy != 0 {
                    let prv_time = used_time;
                    if dx != 0 {
                        used_time = used_time
                            .wrapping_sub(f64_to_i32((dx as f64 * 1000.0 * d) / diffx.wrapping_mul(speed) as f64));
                    } else {
                        used_time = used_time
                            .wrapping_sub(f64_to_i32((dy as f64 * 1000.0 * d) / diffy.wrapping_mul(speed) as f64));
                    }
                    if used_time < 0 || prv_time == used_time {
                        used_time = 0;
                    }
                } else {
                    used_time = 0;
                }

                p.base.add_offset_to_position(dx, dy);
                let pos = &mut p.base.pos;
                if nxt_tile_x == pos.tx && nxt_tile_y == pos.ty {
                    pos.tz = nxt_tile_z;
                }
                if nxt_tile_x == pos.tx
                    && nxt_tile_y == pos.ty
                    && nxt_tile_z == pos.tz
                    && front.ox == pos.ox
                    && front.oy == pos.oy
                {
                    p.movable.dest_path.pop_front();
                }
                if p.movable.dest_path.is_empty() {
                    p.movable.stop();
                }
                updated = true;
            }

            if (p.state & PA_SM_FOLLOWING) != 0
                && let Some(back) = p.movable.dest_path.back()
            {
                // C++ 的 TODO：elapsed 太大時會走得離目標太近
                let wpt = WorldPoint::from_tile_point(back);
                let dist_cur = p.base.distance_to_position(&wpt);
                if dist_cur < p.movable.dist_to_pos as f64 {
                    p.movable.dest_path.clear();
                    p.movable.stop();
                }
            }

            let pos = self.peds[pid.index()].base.pos;
            let twd = self.pf_surface(pos.tx, pos.ty, pos.tz);
            self.peds[pid.index()].base.offz_on_stairs(twd);
        }
        updated
    }

    /// 對應 `PedInstance::moveToDir(m, elapsed, dir_move, dir, t_posx, t_posy, dist, set_dist)`：往一個方向移動。
    /// C++ 的 `int* dist` 可為空，改成 `Option<&mut i32>`。
    ///
    /// `dir == -1` 時：`t_posx`、`t_posy` 都不是 -1 就朝該世界座標走（走向定點），否則沿目前方向走。
    /// 碰到不可走的格子時依 `dir_move.bounce` 反彈換方向。回傳位元遮罩：
    /// 1 成功、2 反彈過、4 需要反彈但不允許、8 起點不可走、16 方向錯誤、32 （C++ 註解列出但未使用）、
    /// 64 反彈後回到原方向（可能循環）。
    ///
    /// 亂數：沿方向走（非定點）且 `dir_modifier != 0` 時，每走進新的一格呼叫一次 `rand()`。
    #[allow(clippy::too_many_arguments)]
    pub fn ped_move_to_dir(
        &mut self,
        pid: PedId,
        elapsed: u32,
        dir_move: &mut DirMoveType,
        mut dir: i32,
        t_posx: i32,
        t_posy: i32,
        dist: Option<&mut i32>,
        set_dist: bool,
    ) -> u8 {
        let dims = self.pf_dims();
        let mut pos = self.peds[pid.index()].base.pos;
        let Some(bi) = dims.index(pos.tx, pos.ty, pos.tz) else {
            // C++ 越界讀取；setSurfaces 之前 mdpoints_ 為 NULL
            log::error!(target: "PedInstance", "moveToDir: ped {} has no surface data at {pos}", pid.index());
            return 8;
        };
        let based = self.mdpoints[bi];
        if based.bf_node_desc == fd::NON_WALKABLE {
            log::debug!(target: "PedInstance", "==== unwalk pos: {pos}");
            log::debug!(target: "PedInstance", "moveToDir, Movement from nonwalkable postion");
            return 8;
        }

        // C++ 的 TODO：需要的地方設定 safewalk
        let mut check_safe_walk = dir_move.safe_walk;
        // C++ 的 TODO：找出安全的格子，改用一般尋路走過去
        if (based.bf_node_desc & fd::SAFE_WALK) == 0 {
            check_safe_walk = false;
        }
        let mut move_to_pos = false;
        if dir == -1 {
            if t_posx != -1 && t_posy != -1 {
                if let Some(d) = compute_direction(t_posx - pos.tx * 256 - pos.ox, t_posy - pos.ty * 256 - pos.oy) {
                    dir = d;
                }
                if dir == -1 {
                    return 16;
                }
                move_to_pos = true;
                if dir_move.dir_modifier == 0 {
                    dir_move.dir_orig = dir;
                }
            } else {
                dir = self.peds[pid.index()].base.dir;
                dir_move.dir_orig = dir;
            }
        }

        let p = &self.peds[pid.index()];
        // C++：uint32_t * int 以無號數相乘
        let mut dist_curr = elapsed.wrapping_mul(p.movable.speed() as u32) as f64 / 1000.0;
        let dist_to_pos = p.movable.dist_to_pos;
        match dist.as_deref() {
            None | Some(&0) => {
                if dist_to_pos > 0 && f64_to_i32(dist_curr) > dist_to_pos {
                    dist_curr = dist_to_pos as f64;
                }
            }
            Some(&d) => {
                if f64_to_i32(dist_curr) > d {
                    dist_curr = d as f64;
                }
            }
        }
        let should_bounce = dir_move.bounce;

        if dir_move.dir_modifier != 0 {
            dir = dir_move.dir_last;
        }
        let mut dist_total = 0.0f64;
        let mut move_mask: u8 = 1;
        // 連續沒有前進的各輪結束時的狀態
        let mut stalled: Vec<[i32; 8]> = Vec::new();

        while f64_to_i32(dist_curr) > 0 {
            let mut need_bounce = false;
            let mut diffx = 0.0f64;
            let mut diffy = 0.0f64;
            if dir == 0 {
                diffy = 1.0;
            } else if dir == 64 {
                diffx = 1.0;
            } else if dir == 128 {
                diffy = -1.0;
            } else if dir == 192 {
                diffx = -1.0;
            } else if dir < 64 {
                diffx = ((dir as f64 / 128.0) * PI).sin();
                diffy = ((dir as f64 / 128.0) * PI).cos();
            } else if dir < 128 {
                let dirn = dir % 64;
                diffy = -((dirn as f64 / 128.0) * PI).sin();
                diffx = ((dirn as f64 / 128.0) * PI).cos();
            } else if dir < 192 {
                let dirn = dir % 64;
                diffx = -((dirn as f64 / 128.0) * PI).sin();
                diffy = -((dirn as f64 / 128.0) * PI).cos();
            } else if dir < 256 {
                let dirn = dir % 64;
                diffy = ((dirn as f64 / 128.0) * PI).sin();
                diffx = -((dirn as f64 / 128.0) * PI).cos();
            }

            let mut posx = (pos.tx * 256 + pos.ox) as f64;
            let mut posy = (pos.ty * 256 + pos.oy) as f64;
            let point_at = |x: i32, y: i32, z: i32| -> FloodPointDesc {
                match dims.index(x, y, z) {
                    Some(i) => self.mdpoints[i],
                    None => {
                        out_of_surfaces(x, y, z);
                        FloodPointDesc::default()
                    }
                }
            };
            let mut fpd = point_at(pos.tx, pos.ty, pos.tz);
            let mut dist_passsed = 0.0f64;
            let dist_inc = (diffx * diffx + diffy * diffy).sqrt();
            if dist_inc == 0.0 {
                // dir 不在 0..256 時 C++ 的內層迴圈不會結束
                log::error!(target: "PedInstance", "moveToDir: ped {} has invalid direction {dir}", pid.index());
                break;
            }
            // 走進新的一格且 dir_modifier != 0 時要抽的亂數，跳出內層迴圈後再抽（中間沒有其他動作，順序同 C++）
            let mut need_rand = false;

            loop {
                let px = posx + diffx;
                let py = posy + diffy;
                let tilenx = if diffx >= 0.0 { f64_to_i32(px.ceil()) / 256 } else { f64_to_i32(px.floor()) / 256 };
                let tileny = if diffy >= 0.0 { f64_to_i32(py.ceil()) / 256 } else { f64_to_i32(py.floor()) / 256 };
                if tilenx < 0 || tileny < 0 || tilenx >= self.mmax_x || tileny >= self.mmax_y {
                    need_bounce = true;
                    break;
                }
                if pos.tx != tilenx || pos.ty != tileny {
                    // C++ 的 TODO：檢查樓梯與偏移，避免跳到樓梯頂端
                    let mut dec_z: i32 = 0;
                    // 直走：先看上一層、再看下一層、最後看同層；斜走只看同層
                    let straight = |mask: u8, pos: &mut TilePoint, dec_z: &mut i32| -> bool {
                        if (fpd.dirh & mask) == mask {
                            pos.tz += 1;
                            *dec_z -= 1;
                            true
                        } else if (fpd.dirl & mask) == mask {
                            pos.tz -= 1;
                            *dec_z += 1;
                            true
                        } else {
                            (fpd.dirm & mask) == mask
                        }
                    };
                    let ok = if tilenx - pos.tx == 0 {
                        if tileny - pos.ty > 0 {
                            straight(0x01, &mut pos, &mut dec_z)
                        } else {
                            straight(0x10, &mut pos, &mut dec_z)
                        }
                    } else if tileny - pos.ty == 0 {
                        if tilenx - pos.tx > 0 {
                            straight(0x04, &mut pos, &mut dec_z)
                        } else {
                            straight(0x40, &mut pos, &mut dec_z)
                        }
                    } else if tileny - pos.ty > 0 {
                        if tilenx - pos.tx > 0 { (fpd.dirm & 0x02) == 0x02 } else { (fpd.dirm & 0x80) == 0x80 }
                    } else if tilenx - pos.tx > 0 {
                        (fpd.dirm & 0x08) == 0x08
                    } else {
                        (fpd.dirm & 0x20) == 0x20
                    };
                    if !ok {
                        need_bounce = true;
                        break;
                    }

                    let fpd_prv = fpd;
                    fpd = point_at(tilenx, tileny, pos.tz);
                    if check_safe_walk && (fpd.bf_node_desc & fd::SAFE_WALK) == 0 {
                        pos.tz += dec_z;
                        need_bounce = true;
                        break;
                    }

                    pos.tx = tilenx;
                    pos.ty = tileny;
                    if dir_move.dir_modifier != 0 {
                        dist_passsed += dist_inc;
                        posx = px;
                        posy = py;
                        if move_to_pos {
                            dir_move.on_new_tile = true;
                            // 新格子與逼我們反彈的格子相同時不恢復方向
                            if fpd_prv.dirh != fpd.dirh || fpd_prv.dirm != fpd.dirm || fpd_prv.dirl != fpd.dirl {
                                if dir_move.dir_modifier < 3 {
                                    dir_move.dir_modifier = 0;
                                    dir_move.dir_last = -1;
                                    dir = dir_move.dir_orig;
                                } else {
                                    dir_move.dir_modifier -= 2;
                                    // & 0x00C0 = ((% 256) / 64) * 64
                                    dir = (256 + dir - dir_move.modifier_value) & 0x00C0;
                                    dir_move.dir_last = dir;
                                }
                            }
                        } else {
                            need_rand = true;
                        }
                        break;
                    }
                }
                dist_passsed += dist_inc;
                posx = px;
                posy = py;
                if dist_passsed >= dist_curr {
                    break;
                }
            }

            if need_rand {
                let rand_inc = self.rng.rand();
                if (rand_inc & 0x00FF) < 32 {
                    dir_move.dir_last = -1;
                    dir_move.dir_modifier = 0;
                    // & 0x003F = % 64, & 0x00FF = % 256
                    dir = (256 + dir + (rand_inc & 0x003F) - 32) & 0x00FF;
                }
            }

            // & 0x00FF = % 256
            pos.ox = if diffx >= 0.0 { f64_to_i32(posx.ceil()) & 0x00FF } else { f64_to_i32(posx.floor()) & 0x00FF };
            pos.oy = if diffy >= 0.0 { f64_to_i32(posy.ceil()) & 0x00FF } else { f64_to_i32(posy.floor()) & 0x00FF };

            dist_curr -= dist_passsed;
            if set_dist {
                dist_total += dist_passsed;
            }

            if need_bounce && should_bounce {
                move_mask |= 2;
                if move_to_pos {
                    if dir_move.dir_modifier == 0 {
                        dir_move.modifier_value = 64;
                        dir_move.modifier_value *=
                            get_closest_dirs(dir_move.dir_orig, &mut dir_move.dir_closest, &mut dir_move.dir_closer);
                        dir_move.dir_modifier = 1;
                        dir = dir_move.dir_closest;
                        dir_move.dir_last = dir_move.dir_closest;
                        dir_move.on_new_tile = false;
                    } else if dir_move.dir_modifier == 1 {
                        if dir_move.on_new_tile {
                            dir_move.dir_modifier += 2;
                            // 以 closest 為準
                            dir = (256 + dir + dir_move.modifier_value) & 0x00C0;
                        } else {
                            dir_move.modifier_value *= -1;
                            dir_move.dir_modifier = 4;
                            dir = dir_move.dir_closer;
                            dir_move.dir_last = dir_move.dir_closer;
                        }
                        dir_move.dir_last = dir;
                    } else if dir_move.dir_modifier == 3 || dir_move.dir_modifier == 5 {
                        // 以 closest 為準
                        dir = (256 + dir + dir_move.modifier_value) & 0x00C0;
                        dir_move.dir_last = dir;
                        dir_move.dir_modifier += 2;
                    } else if dir_move.dir_modifier == 2 {
                        // 以 closer 為準
                        dir = dir_move.dir_closer;
                        dir_move.dir_last = dir_move.dir_closer;
                        dir_move.dir_modifier += 2;
                    } else if dir_move.dir_modifier == 4 || dir_move.dir_modifier == 6 || dir_move.dir_modifier == 8 {
                        dir = (256 + dir + dir_move.modifier_value) & 0x00C0;
                        dir_move.dir_last = dir;
                        dir_move.dir_modifier += 2;
                    } else {
                        dir_move.dir_modifier = 0;
                        dir_move.dir_last = -1;
                        // C++ 另把區域變數 dir 設回 dir_orig，跳出後不再使用
                        move_mask |= 64;
                        break;
                    }
                } else if dir_move.dir_modifier != 0 {
                    if dir_move.dir_modifier == 2 {
                        dir_move.dir_last += 64;
                    }
                    if dir_move.dir_modifier == 3 {
                        dir_move.dir_last += 256 - 64;
                    }
                    dir_move.dir_last &= 0x00FF;
                    dir = dir_move.dir_last;
                    dir_move.dir_modifier -= 1;
                } else {
                    dir_move.dir_last = (dir_move.dir_last + 64) & 0x00FF;
                    dir = dir_move.dir_last;
                    dir_move.dir_modifier = 1;
                }
                self.peds[pid.index()].base.set_direction(dir);
            } else if !move_to_pos && dir_move.dir_modifier != 0 {
                self.peds[pid.index()].base.set_direction(dir);
                // C++ 原樣：以下幾個 if 會連續成立，1 直接變成 4；最後一個 if 永遠不成立
                if dir_move.dir_modifier == 1 {
                    dir_move.dir_modifier += 1;
                    dir_move.dir_last += 256 - 64;
                }
                if dir_move.dir_modifier == 2 {
                    dir_move.dir_modifier += 1;
                    dir_move.dir_last += 128;
                }
                if dir_move.dir_modifier == 3 {
                    dir_move.dir_modifier += 1;
                    dir_move.dir_last += 256 - 64;
                }
                if dir_move.dir_modifier == 3 {
                    dir_move.dir_modifier = 0;
                    dir_move.dir_last += 256 - 64;
                }
                // & 0x00FF = % 256
                dir_move.dir_last &= 0x00FF;
                dir = dir_move.dir_last;
            } else {
                self.peds[pid.index()].base.set_direction(dir);
                if need_bounce {
                    move_mask ^= 1;
                    move_mask |= 4;
                    break;
                }
            }

            // 沒有前進時位置與剩下的距離都不變，下一輪只由方向與 dir_move 決定；同樣的狀態第二次出現代表 C++ 不會結束
            if dist_passsed == 0.0 {
                let st = [
                    dir,
                    dir_move.dir_orig,
                    dir_move.dir_last,
                    dir_move.dir_closest,
                    dir_move.dir_closer,
                    dir_move.dir_modifier,
                    dir_move.modifier_value,
                    dir_move.on_new_tile as i32,
                ];
                if stalled.contains(&st) {
                    log::error!(target: "PedInstance", "moveToDir: ped {} keeps bouncing without moving, the reference version would loop forever", pid.index());
                    break;
                }
                stalled.push(st);
            } else {
                stalled.clear();
            }
        }

        self.peds[pid.index()].base.pos = pos;
        let twd = self.pf_surface(pos.tx, pos.ty, pos.tz);
        self.peds[pid.index()].base.offz_on_stairs(twd);
        if set_dist && let Some(d) = dist {
            *d = f64_to_i32(dist_total);
        }
        move_mask
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fs_utils::misc::rng::GameRng;

    use super::*;
    use crate::model::id_counters::IdCounters;
    use crate::model::level_data::{MapInfos, Statics};
    use crate::model::map::Map;
    use crate::model::map_object::FreeWay;
    use crate::model::ped::{PedInstance, PedType};
    use crate::model::statics::Static;
    use crate::model::test_support::tiny_anim_mgr;
    use crate::model::vehicle::{VEHICLE_TYPE_REGULAR_CAR, Vehicle};

    /// 合成地圖：只提供維度給 `Mission::new` 與 `Map::clip`。`Map::load_map` 會在最上面多加一層，
    /// 所以資料的 z 是 `mz - 1`。
    fn grid_map(mx: u32, my: u32, mz: u32) -> Map {
        let tm = fs_engine::gfx::tile_manager::TileManager::new();
        let mut m = Map::new(&tm, 1);
        let dz = mz - 1;
        let mut data = Vec::new();
        for v in [mx, my, dz] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let n = mx * my;
        let base = n * 4;
        for i in 0..n {
            data.extend_from_slice(&(base + i * dz).to_le_bytes());
        }
        data.resize(data.len() + (n * dz) as usize, 0);
        assert!(m.load_map(&data));
        assert_eq!(m.map_dimensions(), (mx as i32, my as i32, mz as i32));
        m
    }

    fn is_walkable_char(c: u8) -> bool {
        matches!(c, b'.' | b',' | b'1'..=b'4')
    }

    fn dir_mask(dx: i32, dy: i32) -> u8 {
        match (dx, dy) {
            (0, 1) => 0x01,
            (1, 1) => 0x02,
            (1, 0) => 0x04,
            (1, -1) => 0x08,
            (0, -1) => 0x10,
            (-1, -1) => 0x20,
            (-1, 0) => 0x40,
            (-1, 1) => 0x80,
            _ => unreachable!(),
        }
    }

    /// 以字元圖建立合成任務。`levels[z][y]` 的第 x 個字元：
    /// `.` 可走且安全、`,` 可走但不安全、`#` 不可走、` ` 未定義、`1` 到 `4` 該類型的樓梯（可走、安全）。
    /// 同層相鄰的可走點互通，斜向還要兩個直向鄰點都可走（不切角）。樓梯另外往升高的方向連到上一層：
    /// 類型 1 往北、2 往南、3 往東、4 往西（依 `offzOnStairs` 的高低）。
    fn mission_with(levels: &[&[&str]]) -> Mission {
        let mz = levels.len() as i32;
        let my = levels[0].len() as i32;
        let mx = levels[0][0].len() as i32;
        let infos = MapInfos::parse(&[0u8; MapInfos::SIZE]);
        let map = grid_map(mx as u32, my as u32, mz as u32);
        let mut m = Mission::new(&infos, Arc::new(map), GameRng::with_seed(7));
        let n = (mx * my * mz) as usize;
        m.mtsurfaces = vec![0u8; n];
        m.mdpoints = vec![FloodPointDesc::default(); n];
        let at = |x: i32, y: i32, z: i32| -> u8 {
            if x < 0 || y < 0 || z < 0 || x >= mx || y >= my || z >= mz {
                b'#'
            } else {
                levels[z as usize][y as usize].as_bytes()[x as usize]
            }
        };
        let idx = |x: i32, y: i32, z: i32| (x + y * mx + z * mx * my) as usize;
        for z in 0..mz {
            for y in 0..my {
                assert_eq!(levels[z as usize][y as usize].len() as i32, mx);
                for x in 0..mx {
                    let c = at(x, y, z);
                    let i = idx(x, y, z);
                    m.mtsurfaces[i] = match c {
                        b'1'..=b'4' => c - b'0',
                        b'#' => 0x05,
                        _ => 0x00,
                    };
                    let p = &mut m.mdpoints[i];
                    p.bf_node_desc = match c {
                        b'.' | b'1'..=b'4' => fd::WALKABLE | fd::SAFE_WALK,
                        b',' => fd::WALKABLE,
                        b'#' => fd::NON_WALKABLE,
                        _ => fd::NOT_DEFINED,
                    };
                    if !is_walkable_char(c) {
                        continue;
                    }
                    for (dx, dy) in [(0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1)] {
                        let ok = is_walkable_char(at(x + dx, y + dy, z))
                            && (dx == 0
                                || dy == 0
                                || (is_walkable_char(at(x + dx, y, z)) && is_walkable_char(at(x, y + dy, z))));
                        if ok {
                            p.dirm |= dir_mask(dx, dy);
                        }
                    }
                }
            }
        }
        for z in 0..mz {
            for y in 0..my {
                for x in 0..mx {
                    let (dx, dy) = match at(x, y, z) {
                        b'1' => (0, -1),
                        b'2' => (0, 1),
                        b'3' => (1, 0),
                        b'4' => (-1, 0),
                        _ => continue,
                    };
                    if is_walkable_char(at(x + dx, y + dy, z + 1)) {
                        m.mdpoints[idx(x, y, z)].dirh |= dir_mask(dx, dy);
                        m.mdpoints[idx(x + dx, y + dy, z + 1)].dirl |= dir_mask(-dx, -dy);
                    }
                }
            }
        }
        m
    }

    fn add_ped(m: &mut Mission, pos: TilePoint, max_speed: i32) -> PedId {
        let mut p = PedInstance::new(m.num_peds() as u16, PedType::Civilian, false, max_speed);
        p.shootable.set_start_health(10, true);
        p.base.set_position_tp(&pos);
        m.add_ped(p)
    }

    fn path(m: &Mission, pid: PedId) -> Vec<TilePoint> {
        m.ped(pid).movable.dest_path().iter().copied().collect()
    }

    fn tp(tx: i32, ty: i32, tz: i32, ox: i32, oy: i32) -> TilePoint {
        TilePoint::with_offset(tx, ty, tz, ox, oy, 0)
    }

    fn env_parts() -> (fs_engine::gfx::animation_manager::AnimationManager, IdCounters) {
        (tiny_anim_mgr(64), IdCounters::default())
    }

    const CORRIDOR: [&[&str]; 2] = [&["######", "######", "######"], &["######", "......", "######"]];

    #[test]
    fn straight_corridor() {
        let mut m = mission_with(&CORRIDOR);
        let pid = add_ped(&mut m, TilePoint::new(1, 1, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 1, 1)));
        assert_eq!(path(&m, pid), vec![TilePoint::new(2, 1, 1), TilePoint::new(3, 1, 1), TilePoint::new(4, 1, 1)]);
        assert_eq!(m.ped(pid).movable.speed(), 256);
        // 洪泛的複本：連結的兩點、沒有子點的 (0, 1) 與 (5, 1) 已清掉旗標
        let bf = |x: i32| m.mdpoints_cp[(x + 6 + 18) as usize].bf_node_desc;
        assert_eq!(bf(0), fd::WALKABLE | fd::SAFE_WALK);
        assert_eq!(bf(1), fd::WALKABLE | fd::SAFE_WALK | fd::BASE_POINT);
        assert_eq!(bf(2), fd::WALKABLE | fd::SAFE_WALK | fd::BASE_POINT | fd::LINK);
        assert_eq!(bf(3), fd::WALKABLE | fd::SAFE_WALK | fd::TARGET_POINT | fd::LINK);
        assert_eq!(bf(4), fd::WALKABLE | fd::SAFE_WALK | fd::TARGET_POINT | fd::CONSTANT);
        assert_eq!(bf(5), fd::WALKABLE | fd::SAFE_WALK);
        // mdpoints 本身不變
        assert!(m.mdpoints.iter().all(|p| (p.bf_node_desc & (fd::BASE_POINT | fd::TARGET_POINT | fd::LINK)) == 0));
    }

    #[test]
    fn walks_around_a_wall() {
        let mut m = mission_with(&[
            &["########"; 6],
            &["........", "...#....", "...#....", "...#....", "...#....", "........"],
        ]);
        let pid = add_ped(&mut m, TilePoint::new(1, 2, 1), 256);
        let dest = TilePoint::with_offset(6, 2, 1, 40, 70, 0);
        assert!(m.ped_init_movement_to_destination(pid, &dest));
        let p = path(&m, pid);
        let mut prev = TilePoint::new(1, 2, 1);
        for t in &p {
            assert!((t.tx - prev.tx).abs() <= 1 && (t.ty - prev.ty).abs() <= 1, "{p:?}");
            assert!(t.tx != 3 || t.ty == 0 || t.ty == 5, "穿牆 {p:?}");
            assert_eq!(t.tz, 1);
            prev = *t;
        }
        let last = p.last().unwrap();
        assert_eq!((last.tx, last.ty, last.ox, last.oy), (6, 2, 40, 70));
    }

    /// 地面在 z = 1，上層在 z = 2。(2, 2, 1) 是往北升高的樓梯，上端接 (2, 1, 2)；樓梯西側 (1, 2, 1) 也可以走上去。
    fn stairs_mission() -> Mission {
        mission_with(&[
            &["######"; 6],
            &["######", "######", "..1###", ".#.###", "......", "......"],
            &["......", "......", "######", "######", "######", "######"],
        ])
    }

    #[test]
    fn climbs_and_descends_stairs() {
        let mut m = stairs_mission();
        let pid = add_ped(&mut m, TilePoint::new(0, 5, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(5, 0, 2)));
        let p = path(&m, pid);
        let stair = p.iter().position(|t| (t.tx, t.ty, t.tz) == (2, 2, 1)).expect("經過樓梯");
        assert_eq!((p[stair + 1].tx, p[stair + 1].ty, p[stair + 1].tz), (2, 1, 2));
        assert!(p[..stair].iter().all(|t| t.tz == 1) && p[stair + 1..].iter().all(|t| t.tz == 2));
        let last = *p.last().unwrap();
        assert_eq!(last, TilePoint::new(5, 0, 2));

        // 走完全程：z 在進入上層的 tile 時改變，樓梯上的 oz 依類型 1 為 127 - oy / 2
        let (anim, mut counters) = env_parts();
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        let mut saw_stair = false;
        for _ in 0..400 {
            m.ped_do_move(pid, 50, &mut env);
            let pos = *m.ped(pid).base.position();
            if (pos.tx, pos.ty, pos.tz) == (2, 2, 1) {
                saw_stair = true;
                assert_eq!(pos.oz, 127 - (pos.oy >> 1));
            } else {
                assert_eq!(pos.oz, 0);
            }
        }
        assert!(saw_stair);
        assert_eq!(*m.ped(pid).base.position(), TilePoint::new(5, 0, 2));
        assert!(!m.ped(pid).movable.is_moving() && !m.ped(pid).movable.has_destination());

        // 下樓走到樓梯西側：離開樓梯時補 tile 邊緣的點
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(0, 2, 1)));
        let p = path(&m, pid);
        let stair = p.iter().position(|t| (t.tx, t.ty, t.tz) == (2, 2, 1)).expect("經過樓梯");
        // (2, 2) 往西走出類型 1 的樓梯，x 差 1、z 差 0：樓梯點先推一次中心，再推 (0, 255)，下一點改 (255, 255)
        assert_eq!(p[stair - 1], TilePoint::new(2, 1, 2));
        assert_eq!(
            p[stair..],
            [TilePoint::new(2, 2, 1), tp(2, 2, 1, 0, 255), tp(1, 2, 1, 255, 255), TilePoint::new(0, 2, 1)]
        );
    }

    #[test]
    fn enters_stairs_from_the_side() {
        let mut m = stairs_mission();
        let pid = add_ped(&mut m, TilePoint::new(0, 2, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(2, 0, 2)));
        // (1, 2) 走進類型 1 的樓梯，x 差 -1、z 差 0：前一點改 (255, 255)，樓梯點改 (0, 255)
        assert_eq!(
            path(&m, pid),
            vec![
                TilePoint::new(1, 2, 1),
                tp(1, 2, 1, 255, 255),
                tp(2, 2, 1, 0, 255),
                TilePoint::new(2, 1, 2),
                TilePoint::new(2, 0, 2)
            ]
        );
    }

    #[test]
    fn rejected_and_unreachable_destinations() {
        let mut m = mission_with(&[&["######"; 4], &["..#...", "..#...", "..#...", "..#..."]]);
        let pid = add_ped(&mut m, TilePoint::new(0, 0, 1), 256);
        m.ped_mut(pid).movable.set_speed(99);
        // 牆的另一邊：兩邊連不起來，不改速度
        assert!(!m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 2, 1)));
        assert!(!m.ped(pid).movable.has_destination());
        assert_eq!(m.ped(pid).movable.speed(), 99);
        // 不可走的目的地與同一格
        assert!(!m.ped_init_movement_to_destination(pid, &TilePoint::new(2, 1, 1)));
        assert!(!m.ped_init_movement_to_destination(pid, &TilePoint::with_offset(0, 0, 1, 3, 4, 0)));
        // 超出地圖的目的地先夾進地圖：(99, -5, 1) 變成 (5, 0, 1)，在牆的另一邊
        assert!(!m.ped_init_movement_to_destination(pid, &TilePoint::new(99, -5, 1)));
        // 可到達的目的地
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(1, 3, 1)));
        assert_eq!(m.ped(pid).movable.speed(), 256);
        // 死掉的行人：清掉路徑後回傳 false
        m.ped_mut(pid).shootable.set_health(0);
        assert!(!m.ped_init_movement_to_destination(pid, &TilePoint::new(1, 2, 1)));
        assert!(!m.ped(pid).movable.has_destination());
        // 沒有地表資料（setSurfaces 之前）
        let mut bare = mission_with(&CORRIDOR);
        bare.mdpoints.clear();
        let q = add_ped(&mut bare, TilePoint::new(1, 1, 1), 256);
        assert!(!bare.ped_init_movement_to_destination(q, &TilePoint::new(4, 1, 1)));
    }

    #[test]
    fn destination_is_an_object() {
        let mut m = mission_with(&[&["######"; 5], &["......", "......", "......", "......", "......"]]);
        let pid = add_ped(&mut m, TilePoint::new(0, 0, 1), 256);
        let mut car = Vehicle::new_generic_car(0, VEHICLE_TYPE_REGULAR_CAR, 512);
        car.base.set_position(4, 3, 1, 30, 200, 0);
        let vid = m.add_vehicle(car);
        let target = *m.vehicle(vid).base.position();
        assert!(m.ped_init_movement_to_destination(pid, &target));
        let p = path(&m, pid);
        assert_eq!(*p.last().unwrap(), tp(4, 3, 1, 30, 200));
        let (anim, mut counters) = env_parts();
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        for _ in 0..100 {
            m.ped_do_move(pid, 100, &mut env);
        }
        assert!(m.ped(pid).base.same_position(&m.vehicle(vid).base));
    }

    fn door(m: &mut Mission, sub_type: u8) -> crate::model::ids::StaticId {
        let anim = tiny_anim_mgr(2048);
        let mut rng = GameRng::with_seed(3);
        let st = Statics { sub_type, ..Statics::default() };
        let s = Static::load_instance(&st, 0, &anim, &mut rng).expect("static");
        m.add_static(s)
    }

    #[test]
    fn hold_on_waits_or_stops_at_a_door() {
        let mut m = mission_with(&CORRIDOR);
        let closed_door = door(&mut m, 0x0C);
        let booth = door(&mut m, 0x01);
        assert!(m.statics()[closed_door.index()].is_path_blocker());
        assert!(!m.statics()[booth.index()].is_path_blocker());
        let (anim, mut counters) = env_parts();
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        let pid = add_ped(&mut m, TilePoint::new(1, 1, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 1, 1)));
        let start = *m.ped(pid).base.position();

        // 下一點 (2, 1, 1) 被關著的門擋住：等待，不動
        let hold = FreeWay {
            way_free: 1,
            tilex: 2,
            tiley: 1,
            tilez: 1,
            xadj: 0,
            yadj: 0,
            path_blocker: Some(ObjRef::Static(closed_door)),
        };
        m.ped_mut(pid).movable.hold_on = hold;
        assert!(!m.ped_do_move(pid, 100, &mut env));
        assert_eq!(*m.ped(pid).base.position(), start);
        assert!(m.ped(pid).movable.has_destination());

        // 範圍外的 tile 不受影響；xadj、yadj 指定範圍
        m.ped_mut(pid).movable.hold_on = FreeWay { tilex: 3, ..hold };
        assert!(m.ped_do_move(pid, 10, &mut env));
        m.ped_mut(pid).movable.hold_on = FreeWay { tilex: 3, tiley: 0, xadj: 1, yadj: 1, ..hold };
        let before = *m.ped(pid).base.position();
        assert!(!m.ped_do_move(pid, 100, &mut env));
        assert_eq!(*m.ped(pid).base.position(), before);

        // way_free == 2：清除路徑並停下
        m.ped_mut(pid).movable.hold_on = FreeWay { way_free: 2, ..hold };
        assert!(!m.ped_do_move(pid, 100, &mut env));
        assert!(!m.ped(pid).movable.has_destination() && !m.ped(pid).movable.is_moving());

        // 擋路物件已不擋路：way_free 歸零，繼續走
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 1, 1)));
        m.ped_mut(pid).movable.hold_on = FreeWay { path_blocker: Some(ObjRef::Static(booth)), ..hold };
        assert!(m.ped_do_move(pid, 100, &mut env));
        assert_eq!(m.ped(pid).movable.hold_on.way_free, 0);
    }

    #[test]
    fn do_move_trajectory() {
        let (anim, mut counters) = env_parts();
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };

        // 速度 256、每 tick 125 毫秒：每 tick 正好 32 單位
        let mut m = mission_with(&CORRIDOR);
        let pid = add_ped(&mut m, TilePoint::new(1, 1, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 1, 1)));
        for k in 1..=24 {
            assert!(m.ped_do_move(pid, 125, &mut env));
            let wx = WorldPoint::from_tile_point(m.ped(pid).base.position());
            assert_eq!((wx.x, wx.y, wx.z), (384 + 32 * k, 384, 128), "tick {k}");
            assert_eq!(m.ped(pid).base.direction(), 64);
            assert_eq!(m.ped(pid).movable.dest_path().len(), 3 - (k as usize / 8));
        }
        assert!(!m.ped(pid).movable.is_moving());
        assert!(!m.ped_do_move(pid, 125, &mut env));

        // 速度 100、每 tick 100 毫秒：差距小於 16 時直接跳到該點並用剩下的時間繼續走
        let mut m = mission_with(&CORRIDOR);
        let pid = add_ped(&mut m, TilePoint::new(1, 1, 1), 100);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 1, 1)));
        let mut xs = Vec::new();
        for _ in 0..27 {
            m.ped_do_move(pid, 100, &mut env);
            xs.push(WorldPoint::from_tile_point(m.ped(pid).base.position()).x);
        }
        assert_eq!(xs[0], 394);
        assert_eq!(xs[24], 634);
        assert_eq!(xs[25], 650);
        assert_eq!(xs[26], 660);

        // 斜走：方向 32，兩軸各自截斷
        let mut m = mission_with(&[&["####"; 4], &["....", "....", "....", "...."]]);
        let pid = add_ped(&mut m, TilePoint::new(0, 0, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(3, 3, 1)));
        assert!(m.ped_do_move(pid, 125, &mut env));
        assert_eq!(m.ped(pid).base.direction(), 32);
        let pos = *m.ped(pid).base.position();
        // 每軸 32 / sqrt(2) = 22.6 截成 22
        assert_eq!((pos.tx, pos.ox, pos.ty, pos.oy), (0, 150, 0, 150));
    }

    #[test]
    fn following_stops_close_to_the_end() {
        let (anim, mut counters) = env_parts();
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        let mut m = mission_with(&CORRIDOR);
        let pid = add_ped(&mut m, TilePoint::new(1, 1, 1), 256);
        assert!(m.ped_init_movement_to_destination(pid, &TilePoint::new(4, 1, 1)));
        m.ped_mut(pid).state = crate::model::ped::PA_SM_FOLLOWING;
        m.ped_mut(pid).movable.dist_to_pos = 300;
        let mut ticks = 0;
        while m.ped(pid).movable.has_destination() {
            m.ped_do_move(pid, 125, &mut env);
            ticks += 1;
        }
        // 終點 x = 1152；離終點不到 300 時停下（x > 852）
        let x = WorldPoint::from_tile_point(m.ped(pid).base.position()).x;
        assert_eq!((ticks, x), (15, 864));
        assert!(!m.ped(pid).movable.is_moving());
    }

    #[test]
    fn closest_dirs() {
        let (mut a, mut b) = (0, 0);
        assert_eq!(get_closest_dirs(64, &mut a, &mut b), 1);
        assert_eq!((a, b), (128, 0));
        assert_eq!(get_closest_dirs(70, &mut a, &mut b), -1);
        assert_eq!((a, b), (64, 128));
        assert_eq!(get_closest_dirs(100, &mut a, &mut b), 1);
        assert_eq!((a, b), (128, 64));
        assert_eq!(get_closest_dirs(0, &mut a, &mut b), 1);
        assert_eq!((a, b), (64, 192));
    }

    fn walker(m: &mut Mission, pos: TilePoint, speed: i32, dir: i32) -> PedId {
        let pid = add_ped(m, pos, speed);
        m.ped_mut(pid).movable.set_speed(speed);
        m.ped_mut(pid).base.set_direction(dir);
        pid
    }

    fn fresh_dir_move(bounce: bool) -> DirMoveType {
        let mut d = DirMoveType::default();
        d.clear();
        d.bounce = bounce;
        d
    }

    #[test]
    fn move_to_dir_straight_and_blocked() {
        // 往東 32 單位，沒有換格
        let mut m = mission_with(&CORRIDOR);
        let pid = walker(&mut m, TilePoint::new(1, 1, 1), 256, 64);
        let mut dm = fresh_dir_move(false);
        assert_eq!(m.ped_move_to_dir(pid, 125, &mut dm, -1, -1, -1, None, false), 1);
        assert_eq!(*m.ped(pid).base.position(), tp(1, 1, 1, 160, 128));
        assert_eq!(dm.dir_orig, 64);

        // 走到地圖邊緣：不能反彈時回傳 4，停在 x = 1535
        m.ped_mut(pid).base.set_position(5, 1, 1, 240, 128, 0);
        let mut d = 0;
        assert_eq!(m.ped_move_to_dir(pid, 125, &mut dm, -1, -1, -1, Some(&mut d), true), 4);
        assert_eq!(*m.ped(pid).base.position(), tp(5, 1, 1, 255, 128));
        assert_eq!(d, 15);

        // 距離上限：*dist 非 0 時最多走 *dist
        m.ped_mut(pid).base.set_position(1, 1, 1, 128, 128, 0);
        let mut d = 10;
        assert_eq!(m.ped_move_to_dir(pid, 125, &mut dm, 64, -1, -1, Some(&mut d), true), 1);
        assert_eq!((m.ped(pid).base.position().ox, d), (138, 10));

        // 往北是牆：換格時 dirm 沒有北方，需要反彈
        assert_eq!(m.ped_move_to_dir(pid, 1000, &mut dm, 128, -1, -1, None, false), 4);
        assert_eq!(*m.ped(pid).base.position(), tp(1, 1, 1, 138, 0));

        // 起點不可走
        m.ped_mut(pid).base.set_position(1, 0, 1, 128, 128, 0);
        assert_eq!(m.ped_move_to_dir(pid, 125, &mut dm, 64, -1, -1, None, false), 8);
        // 目標就在腳下：方向無法決定
        m.ped_mut(pid).base.set_position(1, 1, 1, 128, 128, 0);
        assert_eq!(m.ped_move_to_dir(pid, 125, &mut dm, -1, 384, 384, None, false), 16);
    }

    #[test]
    fn move_to_dir_toward_a_point_and_safe_walk() {
        let mut m = mission_with(&[&["#####"; 3], &[".....", "..,..", "....."]]);
        let pid = walker(&mut m, TilePoint::new(0, 1, 1), 256, 0);
        let mut dm = fresh_dir_move(false);
        // 朝 (4, 1) 中心走：方向 64，經過不安全的 (2, 1) 時需要反彈
        assert_eq!(m.ped_move_to_dir(pid, 2000, &mut dm, -1, 4 * 256 + 128, 384, None, false), 4);
        assert_eq!(*m.ped(pid).base.position(), tp(1, 1, 1, 255, 128));
        assert_eq!((dm.dir_orig, m.ped(pid).base.direction()), (64, 64));
        // 關掉 safe_walk 就能走過去
        dm.safe_walk = false;
        assert_eq!(m.ped_move_to_dir(pid, 125, &mut dm, -1, 4 * 256 + 128, 384, None, false), 1);
        assert_eq!(*m.ped(pid).base.position(), tp(2, 1, 1, 31, 128));
    }

    #[test]
    fn move_to_dir_bounces_and_draws_random_numbers() {
        // 往東撞到地圖邊緣：dir_last 從 -1 起每兩次反彈轉 64（63、63、127、127、191），
        // 63 與 127 在 ox = 255 時第一步就出界，191 往西走完剩下的 129 單位
        let mut m = mission_with(&[&["######"; 6], &["......"; 6]]);
        let pid = walker(&mut m, TilePoint::new(5, 2, 1), 256, 64);
        let mut dm = fresh_dir_move(true);
        let before = m.rng.clone();
        assert_eq!(m.ped_move_to_dir(pid, 1000, &mut dm, -1, -1, -1, None, false), 3);
        let pos = *m.ped(pid).base.position();
        assert_eq!((pos.tx, pos.ty, pos.oy), (5, 2, 124));
        assert!(pos.ox == 125 || pos.ox == 126, "{pos:?}");
        assert_eq!(m.ped(pid).base.direction(), 191);
        // 沒有反彈的那一輪 dir_modifier 從 1 連續加到 4，dir_last 加 192 + 128 + 192 後回到 191
        assert_eq!((dm.dir_orig, dm.dir_last, dm.dir_modifier), (64, 191, 4));
        // 沒有走進新的格子，沒有抽亂數
        assert_eq!(m.rng.clone().rand(), before.clone().rand());

        // 四面都是牆的格子：結果相同，停在原格
        let mut m = mission_with(&[&["###"; 3], &["###", "#.#", "###"]]);
        let pid = walker(&mut m, TilePoint::new(1, 1, 1), 256, 64);
        let mut dm = fresh_dir_move(true);
        assert_eq!(m.ped_move_to_dir(pid, 1000, &mut dm, -1, -1, -1, None, false), 3);
        let pos = *m.ped(pid).base.position();
        assert_eq!((pos.tx, pos.ty, m.ped(pid).base.direction(), dm.dir_modifier), (1, 1, 191, 4));

        // dir_modifier != 0 且不是走向定點：走進新的一格時抽一次 rand()，低 8 位元小於 32 時改成亂數方向
        let mut hits = [0; 2];
        for seed in 0..64 {
            let mut m = mission_with(&[&["######"; 6], &["......"; 6]]);
            m.rng = GameRng::with_seed(seed);
            let pid = walker(&mut m, TilePoint::new(1, 2, 1), 256, 0);
            let mut dm = fresh_dir_move(false);
            dm.dir_modifier = 1;
            dm.dir_last = 64;
            let mut probe = m.rng.clone();
            let r = probe.rand();
            assert_eq!(m.ped_move_to_dir(pid, 1000, &mut dm, -1, -1, -1, None, false), 1);
            // 只抽一次
            assert_eq!(m.rng.rand(), probe.rand(), "seed {seed}");
            let pos = *m.ped(pid).base.position();
            assert_eq!((pos.tx, pos.ty), (2, 2), "seed {seed}");
            if (r & 0xFF) < 32 {
                hits[0] += 1;
                let d = (256 + 64 + (r & 0x3F) - 32) & 0xFF;
                assert_eq!((m.ped(pid).base.direction(), dm.dir_last, dm.dir_modifier), (d, -1, 0), "seed {seed}");
            } else {
                hits[1] += 1;
                assert_eq!((m.ped(pid).base.direction(), dm.dir_last, dm.dir_modifier), (64, 64, 4), "seed {seed}");
                assert_eq!(pos.ox, 128, "seed {seed}");
            }
        }
        assert!(hits[0] > 0 && hits[1] > 0, "{hits:?}");
    }

    #[test]
    fn create_path_dead_end_does_not_hang() {
        // 終點旁的點不回連終點（方向不對稱）：C++ 推入 (0, 0, 0) 後無限循環；Rust 放棄這條路徑
        let mut m = mission_with(&CORRIDOR);
        let ped = add_ped(&mut m, TilePoint::new(1, 1, 1), 256);
        let i = |x: i32| (x + 6 + 18) as usize;
        m.mdpoints[i(3)].dirm &= !0x04;
        m.mdpoints[i(5)].dirm &= !0x40;
        assert!(!m.ped_init_movement_to_destination(ped, &TilePoint::new(4, 1, 1)));
        assert!(!m.ped(ped).movable.has_destination());
        assert_eq!(m.ped(ped).movable.speed(), 0);
    }

    /// 對拍情境用的亂數（與遊戲的亂數無關）。
    struct Lcg(u32);

    impl Lcg {
        fn below(&mut self, n: u32) -> i32 {
            (crate::model::test_support::lcg(&mut self.0) % n) as i32
        }

        fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
            xs[self.below(xs.len() as u32) as usize]
        }
    }

    const XC_SPEEDS: [i32; 7] = [16, 64, 100, 128, 200, 256, 300];
    const XC_ELAPSED: [u32; 7] = [16, 33, 50, 100, 125, 250, 1000];

    /// 隨機合成地圖：z = 0 全是牆，z = 1 地面（可走、不安全、牆），z = 2 幾塊上層平台，z = 3 空白；
    /// 地面上放幾個樓梯，往升高的方向接到上層。
    fn xc_levels(r: &mut Lcg) -> Vec<Vec<String>> {
        let mx = 6 + r.below(9);
        let my = 6 + r.below(9);
        let mut lv: Vec<Vec<Vec<u8>>> = vec![vec![vec![b'#'; mx as usize]; my as usize]];
        lv.push(
            (0..my)
                .map(|_| {
                    (0..mx)
                        .map(|_| match r.below(10) {
                            0..=6 => b'.',
                            7 => b',',
                            _ => b'#',
                        })
                        .collect()
                })
                .collect(),
        );
        let mut up = vec![vec![b' '; mx as usize]; my as usize];
        for _ in 0..2 {
            let (x0, y0) = (r.below(mx as u32), r.below(my as u32));
            let (w, h) = (1 + r.below(4), 1 + r.below(4));
            for y in y0..(y0 + h).min(my) {
                for x in x0..(x0 + w).min(mx) {
                    up[y as usize][x as usize] = if r.below(8) == 0 { b'#' } else { b'.' };
                }
            }
        }
        lv.push(up);
        lv.push(vec![vec![b' '; mx as usize]; my as usize]);
        for _ in 0..1 + r.below(3) {
            let (x, y) = (1 + r.below(mx as u32 - 2), 1 + r.below(my as u32 - 2));
            let t = 1 + r.below(4);
            let (dx, dy) = [(0, -1), (0, 1), (1, 0), (-1, 0)][(t - 1) as usize];
            lv[1][y as usize][x as usize] = b'0' + t as u8;
            lv[2][(y + dy) as usize][(x + dx) as usize] = b'.';
        }
        lv.into_iter().map(|l| l.into_iter().map(|row| String::from_utf8(row).unwrap()).collect()).collect()
    }

    fn xc_tile(r: &mut Lcg, m: &Mission) -> TilePoint {
        let mut t = TilePoint::new(0, 0, 1);
        for _ in 0..50 {
            t = TilePoint::with_offset(
                r.below(m.mmax_x as u32),
                r.below(m.mmax_y as u32),
                1 + r.below(2),
                r.below(256),
                r.below(256),
                0,
            );
            let i = (t.tx + t.ty * m.mmax_x + t.tz * m.mmax_m_xy) as usize;
            if (m.mdpoints[i].bf_node_desc & fd::WALKABLE) != 0 || r.below(5) == 0 {
                break;
            }
        }
        t
    }

    fn xc_pos(p: &TilePoint) -> String {
        format!("{} {} {} {} {} {}", p.tx, p.ty, p.tz, p.ox, p.oy, p.oz)
    }

    /// 產生對拍情境（給 C++ 讀）與 Rust 的結果（與 C++ 的輸出逐行相同）。
    fn xc_run() -> (String, String) {
        use std::fmt::Write;
        let mut r = Lcg(0x5EED_0A02);
        let (anim, mut counters) = env_parts();
        let mut env = SimEnv { anim_mgr: &anim, counters: &mut counters };
        let (mut sc, mut out) = (String::new(), String::new());
        for map_no in 0..40 {
            let levels = xc_levels(&mut r);
            let refs: Vec<Vec<&str>> = levels.iter().map(|l| l.iter().map(String::as_str).collect()).collect();
            let lrefs: Vec<&[&str]> = refs.iter().map(Vec::as_slice).collect();
            let mut m = mission_with(&lrefs);
            let n = m.mdpoints.len();
            writeln!(sc, "MAP {} {} {}", m.mmax_x, m.mmax_y, m.mmax_z).unwrap();
            let surf: Vec<String> = m.mtsurfaces.iter().map(u8::to_string).collect();
            writeln!(sc, "SURF {n} {}", surf.join(" ")).unwrap();
            let pts: Vec<String> =
                m.mdpoints.iter().map(|p| format!("{} {} {} {}", p.bf_node_desc, p.dirh, p.dirm, p.dirl)).collect();
            writeln!(sc, "PTS {n} {}", pts.join(" ")).unwrap();
            writeln!(out, "map {map_no}").unwrap();

            for _ in 0..6 {
                let start = xc_tile(&mut r, &m);
                let max_speed = r.pick(&XC_SPEEDS);
                let dir = r.below(256);
                let follow = r.below(4) == 0;
                let dist_to_pos = r.below(600);
                let goal = if r.below(4) == 0 {
                    TilePoint::with_offset(
                        r.below(m.mmax_x as u32 + 4) - 2,
                        r.below(m.mmax_y as u32 + 4) - 2,
                        r.below(5),
                        r.below(256),
                        r.below(256),
                        0,
                    )
                } else {
                    xc_tile(&mut r, &m)
                };
                let ticks: Vec<u32> = (0..400).map(|_| r.pick(&XC_ELAPSED)).collect();
                let tk: Vec<String> = ticks.iter().map(u32::to_string).collect();
                writeln!(
                    sc,
                    "PATH {} {max_speed} {dir} {} {dist_to_pos} {} {}",
                    xc_pos(&start),
                    follow as i32,
                    xc_pos(&goal),
                    tk.join(" ")
                )
                .unwrap();

                let pid = add_ped(&mut m, start, max_speed);
                m.ped_mut(pid).base.set_direction(dir);
                if follow {
                    m.ped_mut(pid).state = crate::model::ped::PA_SM_FOLLOWING;
                }
                m.ped_mut(pid).movable.dist_to_pos = dist_to_pos;
                let ok = m.ped_init_movement_to_destination(pid, &goal);
                let p = m.ped(pid);
                let path: Vec<String> = p.movable.dest_path().iter().map(xc_pos).collect();
                writeln!(out, "P {} {} {} | {}", ok as i32, p.movable.speed(), path.len(), path.join(", ")).unwrap();
                for (k, &e) in ticks.iter().enumerate() {
                    if !m.ped(pid).movable.has_destination() {
                        break;
                    }
                    let ret = m.ped_do_move(pid, e, &mut env);
                    let p = m.ped(pid);
                    writeln!(
                        out,
                        "T {k} {} {} {} {} {}",
                        ret as i32,
                        xc_pos(p.base.position()),
                        p.base.direction(),
                        p.movable.speed(),
                        p.movable.dest_path().len()
                    )
                    .unwrap();
                }
            }

            for _ in 0..4 {
                let start = xc_tile(&mut r, &m);
                let speed = r.pick(&XC_SPEEDS);
                let dist_to_pos = if r.below(3) == 0 { r.below(400) } else { 0 };
                let seed = r.below(1 << 30) as u32;
                let dir = r.below(256);
                let mut dm = DirMoveType {
                    dir_orig: r.below(256),
                    dir_last: r.below(257) - 1,
                    dir_closest: 64 * r.below(4),
                    dir_closer: 64 * r.below(4),
                    dir_modifier: r.pick(&[0, 0, 0, 1, 2, 3, 4, 5]),
                    modifier_value: r.pick(&[64, -64]),
                    bounce: r.below(2) == 1,
                    safe_walk: r.below(2) == 1,
                    on_new_tile: r.below(2) == 1,
                };
                // bounce 為假且 dir_modifier 非 0 時碰到牆，C++ 不會結束（見模組說明）
                if !dm.bounce {
                    dm.dir_modifier = 0;
                }
                write!(
                    sc,
                    "DIR {} {speed} {dist_to_pos} {seed} {dir} {} {} {} {} {} {} {} {} {}",
                    xc_pos(&start),
                    dm.dir_orig,
                    dm.dir_last,
                    dm.dir_closest,
                    dm.dir_closer,
                    dm.dir_modifier,
                    dm.modifier_value,
                    dm.bounce as i32,
                    dm.safe_walk as i32,
                    dm.on_new_tile as i32
                )
                .unwrap();
                let pid = add_ped(&mut m, start, speed);
                m.ped_mut(pid).movable.set_speed(speed);
                m.ped_mut(pid).movable.dist_to_pos = dist_to_pos;
                m.ped_mut(pid).base.set_direction(dir);
                m.rng = GameRng::with_seed(seed);
                let ncalls = 12;
                write!(sc, " {ncalls}").unwrap();
                for k in 0..ncalls {
                    let cdir = if r.below(3) == 0 { r.below(256) } else { -1 };
                    let (tx, ty) = if r.below(2) == 0 {
                        (-1, -1)
                    } else {
                        (r.below(m.mmax_x as u32 * 256), r.below(m.mmax_y as u32 * 256))
                    };
                    let elapsed = r.pick(&XC_ELAPSED);
                    let dist_mode = r.below(3);
                    let mut dist = if dist_mode == 2 { r.below(300) } else { 0 };
                    let set_dist = r.below(2) == 1;
                    write!(sc, " {cdir} {tx} {ty} {elapsed} {dist_mode} {dist} {}", set_dist as i32).unwrap();
                    let dist_arg = if dist_mode == 0 { None } else { Some(&mut dist) };
                    let mask = m.ped_move_to_dir(pid, elapsed, &mut dm, cdir, tx, ty, dist_arg, set_dist);
                    let p = m.ped(pid);
                    writeln!(
                        out,
                        "M {k} {mask} {} {} | {} {} {} {} {} {} {} | {dist}",
                        xc_pos(p.base.position()),
                        p.base.direction(),
                        dm.dir_orig,
                        dm.dir_last,
                        dm.dir_closest,
                        dm.dir_closer,
                        dm.dir_modifier,
                        dm.modifier_value,
                        dm.on_new_tile as i32
                    )
                    .unwrap();
                }
                writeln!(sc).unwrap();
                writeln!(out, "R {}", m.rng.rand()).unwrap();
            }
        }
        sc.push_str("END\n");
        (sc, out)
    }

    /// 與 C++ 參考版對拍：40 張隨機合成地圖，每張 6 個尋路情境（`initMovementToDestination` 加最多 400 次 `doMove`）
    /// 與 4 個 `moveToDir` 情境（各連續呼叫 12 次）。`EXPECTED` 是 C++ 參考版（commit 6f34330）對同一份情境輸出的行數與
    /// FNV-1a 64，不含 `moveToDir` 起點不可走時 C++ 以 `printf` 印出的兩行除錯訊息（Rust 改記在 debug log）。
    /// 設定 `FSR_PATH_XCHECK_DIR` 時另把情境 `scenarios.txt` 與 Rust 的輸出 `rust.txt` 寫到該目錄，給 C++ 對拍程式重跑。
    /// 對拍程式以 `#define private public` 直接設定 `Mission` 的地表欄位，不經過 `setSurfaces`。
    #[test]
    fn cross_check_with_reference_version() {
        let (sc, out) = xc_run();
        if let Ok(dir) = std::env::var("FSR_PATH_XCHECK_DIR") {
            std::fs::write(format!("{dir}/scenarios.txt"), &sc).unwrap();
            std::fs::write(format!("{dir}/rust.txt"), &out).unwrap();
        }
        let got = (out.lines().count(), crate::model::test_support::fnv1a64(out.as_bytes()));
        const EXPECTED: (usize, u64) = (14373, 0x9a39_3332_b946_b678);
        assert_eq!(got, EXPECTED, "{got:?}");
    }

    #[test]
    fn move_to_dir_stuck_without_bounce_does_not_hang() {
        // bounce 為假、dir_modifier 為 4、往北走到牆：C++ 一直重試同一個方向不會結束；Rust 跳出
        let mut m = mission_with(&CORRIDOR);
        let pid = walker(&mut m, TilePoint::new(1, 1, 1), 256, 0);
        let mut dm = fresh_dir_move(false);
        dm.dir_modifier = 4;
        dm.dir_last = 128;
        assert_eq!(m.ped_move_to_dir(pid, 1000, &mut dm, -1, -1, -1, None, false), 1);
        assert_eq!(*m.ped(pid).base.position(), tp(1, 1, 1, 128, 0));
        assert_eq!((m.ped(pid).base.direction(), dm.dir_last, dm.dir_modifier), (128, 128, 4));
    }
}
