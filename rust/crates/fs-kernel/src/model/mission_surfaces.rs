// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/src/model/mission.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 本檔是 `mission.cpp` 從 `setSurfaces` 到檔尾的部分：地表、可走格、視線與遮擋判斷。`mission.cpp` 的其餘部分在
//! `mission.rs`，`floodPointDesc` 等結構（`pathsurfaces.h`）在 `path_surfaces.rs`。
//!
//! 簽名照 C++，指標參數的對應：
//!
//! | C++ | Rust |
//! |---|---|
//! | `TilePoint &`、`TilePoint *`（非空） | `&mut TilePoint` |
//! | `WorldPoint *`（可為空） | `Option<&mut WorldPoint>` |
//! | `double *`（可為空） | `Option<&mut f64>` |
//! | `ShootableMapObject **pTarget` | `&mut Option<ObjRef>` |
//! | `const ShootableMapObject *pOrigin`、回傳的 `MapObject *` | `Option<ObjRef>` |
//! | `int &box`（`box` 是 Rust 關鍵字） | `box_: &mut i32` |
//!
//! `mtsurfaces`、`mdpoints` 的索引是 `x + y * mmax_x + z * mmax_m_xy`。`setSurfaces` 的洪水填充照 C++ 把 `y`、`z`
//! 預先乘好（`y` 存 `ty * mmax_x`、`z` 存 `tz * mmax_m_xy`），索引就是三者相加。
//!
//! 與 C++ 的差異：
//!
//! - `setSurfaces` 的 `new[]` 失敗時 C++ 回 `false`；Rust 的配置失敗會中止程式，所以一律回 `true`。
//! - `mdpoints_cp_` 在 C++ 未初始化（尋路前才整份複製）；Rust 填零。
//! - 陣列越界：C++ 讀寫到陣列外（未定義行為）。Rust 在 `checkBlockedByTile`、`isTileSolid` 把越界的 `mtsurfaces_` 讀成 0，
//!   `getWalkableClosestByZ` 把越界的點當作不可走，`setSurfaces` 略過越界的大門格與行人起點。原版 50 關的資料不會走到這些情況
//!   （行人起點都在地圖內；視線與點擊的路徑才可能越界）。
//! - `checkIfBlockersInShootingLine` 在 `pTargetPosW` 為空又需要它時 C++ 解參考空指標；Rust 寫入時略過，讀取時記錄錯誤並回傳
//!   [`BMASK_BLOCKER_TARGET_OUT_OF_MAP`]。C++ 的呼叫者都不會走到。
//!
//! 照搬的 C++ 行為：
//!
//! - `setSurfaces` 在 0x11（火車進站地面）的邊角方向 (x + 1, y + 1)：標記的是上一層的點，推入待定義清單的卻是同一層的點。
//! - `setSurfaces` 遇到 0x00／0x10 而下一層不可走時直接跳過，該點停在 `m_fdDefReq`（與 `m_fdSafeWalk` 同值）。
//! - `getShootableTile` 的迴圈條件 `bz-- > 0` 在找到後仍會遞減，所以 `finalizeTile` 收到的 `tz` 是找到的地表那一層，
//!   檢查斜坡的是再下一層；斜坡上的點因此多半走 `finalizeDefault`，`oz` 不依坡度。最底層時 `surfaceAt(z = -1)` 得
//!   `Unknown`，`isSolidSurface(Unknown)` 為真，所以一定會找到。
//! - `checkBlockedByTile` 以 `assert(distanceMax >= 0)` 檢查（Release 不執行），`checkIfBlockersInShootingLine` 的 `maxr`
//!   預設值卻是 -1；C++ 的呼叫者都有給值。
//! - `isTileSolid` 沒有呼叫者。`getPathLengthBetween` 不算路徑，只用 `checkIfBlockersInShootingLine` 檢查地圖格（C++ 的 TODO）。

use super::ids::{ObjRef, PedId, VehicleId};
use super::mission::{
    BMASK_BLOCKER_TARGET_OBJECT_UPDATED, BMASK_BLOCKER_TARGET_OUT_OF_MAP, BMASK_BLOCKER_TARGET_POS_UPDATED, Mission,
};
use super::path_surfaces::{FloodPointDesc, map_flood_desc as fd};
use super::position::{TilePoint, WorldPoint};
use super::statics::{STATIC_ORIENTATION1, STATIC_ORIENTATION2, StaticType};

use super::cpp_cast::f64_to_i32;

/// 對應 C++ `enum class SurfaceType : uint8_t`。
///
/// C++ 以 `static_cast<SurfaceType>` 把任意 walkdata 位元組轉成這個型別，列舉以外的值也合法，
/// 所以 Rust 用 `u8` 的新型別，具名值為關聯常數。`Unknown` 是 `Type10 + 1 = 0x11`，與 walkdata 0x11 相同（C++ 原樣）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct SurfaceType(pub u8);

impl SurfaceType {
    pub const EMPTY: SurfaceType = SurfaceType(0x00);
    pub const TYPE01: SurfaceType = SurfaceType(0x01);
    pub const TYPE02: SurfaceType = SurfaceType(0x02);
    pub const TYPE03: SurfaceType = SurfaceType(0x03);
    pub const TYPE04: SurfaceType = SurfaceType(0x04);
    pub const TYPE0C: SurfaceType = SurfaceType(0x0C);
    pub const TYPE10: SurfaceType = SurfaceType(0x10);
    pub const UNKNOWN: SurfaceType = SurfaceType(0x11);
}

/// 對應 `constexpr bool isSolidSurface(SurfaceType type)`：空格、0x0C、0x10 以外都算實心（含 `Unknown`）。
pub const fn is_solid_surface(surface: SurfaceType) -> bool {
    !(surface.0 == SurfaceType::EMPTY.0 || surface.0 == SurfaceType::TYPE0C.0 || surface.0 == SurfaceType::TYPE10.0)
}

/// 地表的對拍摘要（`rust/oracle/README.md` 的 `kernel-surfaces` 格式）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfacesDump {
    /// `mtsurfaces` 出現過的值與個數，寫成 `<兩位十六進位>=<個數>`，依值由小到大以 `,` 連接。
    pub surface_hist: String,
    /// `mdpoints` 的 `bf_node_desc` 直方圖，格式同上。
    pub node_hist: String,
    /// `mdpoints` 每點依序 `bf_node_desc`、`dirh`、`dirm`、`dirl` 共 4 位元組（不含 `lvl`，`setSurfaces` 後恆為 0）。
    pub node_bytes: Vec<u8>,
    /// `bf_node_desc` 含 `m_fdWalkable` 的點數。
    pub walkable: usize,
}

fn histogram(values: impl Iterator<Item = u8>) -> String {
    let mut counts = [0usize; 256];
    for v in values {
        counts[v as usize] += 1;
    }
    let parts: Vec<String> =
        counts.iter().enumerate().filter(|(_, c)| **c > 0).map(|(v, c)| format!("{v:02x}={c}")).collect();
    if parts.is_empty() { "-".to_string() } else { parts.join(",") }
}

/// xy 平面上的一個鄰格。`x` 是鄰格的 x，`y` 是鄰格的 `ty * mmax_x`，`ok` 是 C++ 的邊界條件，`bit` 是方向遮罩。
#[derive(Debug, Clone, Copy)]
struct Nb {
    x: i32,
    y: i32,
    ok: bool,
    bit: u8,
}

/// 地表 `setSurfaces` 一個點的工作變數（C++ 迴圈內的區域變數）。
#[derive(Debug, Clone, Copy)]
struct FloodPt {
    x: i32,
    y: i32,
    z: i32,
    zm: i32,
    zp: i32,
    /// `cfp`：要寫入的節點索引。
    cfp: usize,
    sdirm: u8,
    sdirh: u8,
    sdirl: u8,
    sdirmr: u8,
}

/// 地面類方向區塊的參數（`setSurfaces` 中 0x05 類、0x11、0x12 對 xm、xp、ym、yp 各一段，結構相同、數值不同）。
struct SideRule {
    /// 鄰格同層是地面時併入 `sdirm` 的位元。
    surf_bits: u8,
    /// 鄰格不是同層地面時併入 `sdirmr` 的位元。
    mr_bits: u8,
    /// 鄰格是這幾種階梯時 `sdirl` 加上本方向。
    dirl_types: [u8; 3],
    /// 鄰格上一層是這幾種時檢查再往上一層。
    upper_types: &'static [u8],
    /// 上一層是這種時改加 `sdirh`，否則加 `sdirm`。
    dirh_type: Option<u8>,
    /// 鄰格在地圖外時併入 `sdirmr` 的位元。
    out_bits: u8,
}

/// `setSurfaces` 的洪水填充：`vtodefine` 是後進先出的待定義清單。
struct SurfaceFlood<'a> {
    mts: &'a [u8],
    md: &'a mut [FloodPointDesc],
    todo: Vec<(i32, i32, i32)>,
    mmax_x: i32,
    mmax_m_xy: i32,
    mmax_m_all: i32,
}

impl SurfaceFlood<'_> {
    fn s(&self, i: i32) -> u8 {
        self.mts[i as usize]
    }

    fn set_non_walkable(&mut self, i: i32) {
        self.md[i as usize].bf_node_desc = fd::NON_WALKABLE;
    }

    /// C++ 反覆出現的「`nxtfp` 未定義就標成 `m_fdDefReq` 並推入 `stodef`」。
    fn req(&mut self, x: i32, y: i32, z: i32) {
        let n = &mut self.md[(x + y + z) as usize];
        if n.bf_node_desc == fd::NOT_DEFINED {
            n.bf_node_desc = fd::DEF_REQ;
            self.todo.push((x, y, z));
        }
    }

    fn write_dirs(&mut self, p: &FloodPt) {
        let c = &mut self.md[p.cfp];
        c.dirm = p.sdirm;
        c.dirh = p.sdirh;
        c.dirl = p.sdirl;
    }

    /// `do { ... } while (vtodefine.size())` 的迴圈本體。
    fn run(&mut self) {
        while let Some((x, y, z0)) = self.todo.pop() {
            let mut z = z0;
            let mut this_s = self.s(x + y + z);
            let mut cfp = (x + y + z) as usize;
            let mut zm = z - self.mmax_m_xy;
            // 本格是 0x00 或 0x10 時以下一層定義
            if this_s == 0x00 || this_s == 0x10 {
                if zm < 0 {
                    self.md[cfp].bf_node_desc = fd::NON_WALKABLE;
                    continue;
                }
                z = zm;
                zm -= self.mmax_m_xy;
                let upper_s = this_s;
                this_s = self.s(x + y + z);
                if !Mission::s_walkable(this_s, upper_s) {
                    continue;
                }
            } else if this_s == 0x11 || this_s == 0x12 {
                let zp_tmp = z + self.mmax_m_xy;
                if zp_tmp < self.mmax_m_all {
                    // 定義的是上一層的點
                    cfp = (x + y + zp_tmp) as usize;
                } else {
                    self.md[cfp].bf_node_desc = fd::NON_WALKABLE;
                }
            }
            let zp = z + self.mmax_m_xy;
            if zp < self.mmax_m_all {
                let upper_s = self.s(x + y + zp);
                if !Mission::s_walkable(this_s, upper_s) {
                    self.md[cfp].bf_node_desc = fd::NON_WALKABLE;
                    continue;
                }
            } else {
                self.md[cfp].bf_node_desc = fd::NON_WALKABLE;
                continue;
            }
            let xm = Nb { x: x - 1, y, ok: x > 0, bit: 0x40 };
            let xp = Nb { x: x + 1, y, ok: x + 1 < self.mmax_x, bit: 0x04 };
            let ym = Nb { x, y: y - self.mmax_x, ok: y - self.mmax_x >= 0, bit: 0x10 };
            let yp = Nb { x, y: y + self.mmax_x, ok: y + self.mmax_x < self.mmax_m_xy, bit: 0x01 };
            let mut p = FloodPt { x, y, z, zm, zp, cfp, sdirm: 0, sdirh: 0, sdirl: 0, sdirmr: 0 };

            match this_s {
                0x00 | 0x0A | 0x0C | 0x10 => self.md[cfp].bf_node_desc = fd::NON_WALKABLE,
                0x01 => self.stairs(&mut p, 0x01, yp, ym, xm, xp),
                0x02 => self.stairs(&mut p, 0x02, ym, yp, xm, xp),
                0x03 => self.stairs(&mut p, 0x03, xm, xp, ym, yp),
                0x04 => self.stairs(&mut p, 0x04, xp, xm, ym, yp),
                0x05..=0x09 | 0x0B | 0x0D..=0x0F => self.ground(&mut p, this_s, xm, xp, ym, yp),
                0x11 => self.train_ground_11(&mut p, xm, xp, ym, yp),
                0x12 => self.train_ground_12(&mut p, xm, xp, ym, yp),
                _ => {}
            }
        }
    }

    /// 階梯 0x01 到 0x04（C++ 四個 case 結構相同，方向不同）。`d` 是往下一層的方向，`u` 是往上一層的方向，
    /// `s1`、`s2` 是兩側。0x01：下 yp、上 ym；0x02：下 ym、上 yp；0x03：下 xm、上 xp；0x04：下 xp、上 xm。
    fn stairs(&mut self, p: &mut FloodPt, t: u8, d: Nb, u: Nb, s1: Nb, s2: Nb) {
        let (x, y, z, zm, zp) = (p.x, p.y, p.z, p.zm, p.zp);
        self.md[p.cfp].bf_node_desc = fd::WALKABLE;
        self.md[p.cfp].bf_node_desc |= fd::SAFE_WALK;
        if zm >= 0 {
            self.set_non_walkable(x + y + zm);
            if d.ok {
                let this_s = self.s(d.x + d.y + zm);
                let upper_s = self.s(d.x + d.y + z);
                if Mission::is_surface(this_s) && Mission::s_walkable(this_s, upper_s) {
                    p.sdirm |= d.bit;
                    self.req(d.x, d.y, z);
                } else if this_s == t {
                    if Mission::s_walkable(this_s, upper_s) {
                        p.sdirl |= d.bit;
                        self.req(d.x, d.y, zm);
                    } else {
                        self.set_non_walkable(d.x + d.y + zm);
                    }
                }
            }
            for n in [s1, s2] {
                if n.ok {
                    let this_s = self.s(n.x + n.y + zm);
                    let upper_s = self.s(n.x + n.y + z);
                    if Mission::is_surface(this_s) && Mission::s_walkable(this_s, upper_s) {
                        p.sdirm |= n.bit;
                        self.req(n.x, n.y, z);
                    } else if Mission::is_stairs(this_s) {
                        self.req(n.x, n.y, zm);
                    }
                }
            }
        }

        if u.ok {
            let this_s = self.s(u.x + u.y + z);
            let upper_s = self.s(u.x + u.y + zp);
            if Mission::is_surface(this_s) && Mission::s_walkable(this_s, upper_s) {
                p.sdirh |= u.bit;
                self.req(u.x, u.y, zp);
            } else if upper_s == t && (zp + self.mmax_m_xy) < self.mmax_m_all {
                if Mission::s_walkable(upper_s, self.s(u.x + u.y + (zp + self.mmax_m_xy))) {
                    p.sdirh |= u.bit;
                    self.req(u.x, u.y, zp);
                } else {
                    self.set_non_walkable(u.x + u.y + zp);
                }
            }
        }

        for n in [s1, s2] {
            if n.ok {
                let this_s = self.s(n.x + n.y + z);
                let upper_s = self.s(n.x + n.y + zp);
                if Mission::is_surface(this_s) && Mission::s_walkable(this_s, upper_s) {
                    p.sdirh |= n.bit;
                    self.req(n.x, n.y, zp);
                } else if this_s == t {
                    if Mission::s_walkable(this_s, upper_s) {
                        p.sdirm |= n.bit;
                        self.req(n.x, n.y, z);
                    } else {
                        self.set_non_walkable(n.x + n.y + z);
                    }
                }
            }
        }
        self.write_dirs(p);
    }

    /// 地面類方向區塊：同層地面、往下的階梯、往上的階梯或火車地面。
    fn side(&mut self, p: &mut FloodPt, n: Nb, r: &SideRule) {
        if !n.ok {
            p.sdirmr |= r.out_bits;
            return;
        }
        let this_s = self.s(n.x + n.y + p.z);
        let upper_s = self.s(n.x + n.y + p.zp);
        if Mission::is_surface(this_s) && Mission::s_walkable(this_s, upper_s) {
            p.sdirm |= r.surf_bits;
            self.req(n.x, n.y, p.zp);
        } else if Mission::is_stairs(this_s) && Mission::s_walkable(this_s, upper_s) {
            p.sdirmr |= r.mr_bits;
            if r.dirl_types.contains(&this_s) {
                p.sdirl |= n.bit;
            }
            self.req(n.x, n.y, p.z);
        } else {
            p.sdirmr |= r.mr_bits;
            if (p.zp + self.mmax_m_xy) < self.mmax_m_all
                && r.upper_types.contains(&upper_s)
                && Mission::s_walkable(upper_s, self.s(n.x + n.y + (p.zp + self.mmax_m_xy)))
            {
                if r.dirh_type == Some(upper_s) {
                    p.sdirh |= n.bit;
                } else {
                    p.sdirm |= n.bit;
                }
                self.req(n.x, n.y, p.zp);
            }
        }
    }

    /// 斜角方向（`// edges`）：`a` 提供 x、`b` 提供 y。`push_z` 是推入清單的 z（C++ 只有 0x11 的一處與節點不同）。
    fn edge(&mut self, p: &mut FloodPt, a: Nb, b: Nb, bit: u8, push_z: i32) {
        if a.ok && b.ok && (p.sdirm & bit) != 0 {
            let node = (a.x + b.y + p.zp) as usize;
            let this_s = self.s(a.x + b.y + p.z);
            let upper_s = self.s(a.x + b.y + p.zp);
            if !(Mission::is_surface(this_s) && Mission::s_walkable(this_s, upper_s)) {
                p.sdirm &= 0xFF ^ bit;
            } else if self.md[node].bf_node_desc == fd::NOT_DEFINED {
                self.md[node].bf_node_desc = fd::DEF_REQ;
                self.todo.push((a.x, b.y, push_z));
            }
        }
    }

    /// 0x11、0x12 往下一層的鄰格：下一層是地面，或本層是階梯（排除 `exclude`）。
    fn lower_side(&mut self, p: &mut FloodPt, n: Nb, exclude: u8) {
        if !n.ok {
            return;
        }
        let this_s = self.s(n.x + n.y + p.zm);
        let upper_s = self.s(n.x + n.y + p.z);
        if Mission::is_surface(this_s) {
            if Mission::s_walkable(this_s, upper_s) {
                p.sdirl |= n.bit;
                self.req(n.x, n.y, p.z);
            }
        } else if Mission::is_stairs(upper_s) && upper_s != exclude {
            let this_s = upper_s;
            let upper_s = self.s(n.x + n.y + p.zp);
            if Mission::s_walkable(this_s, upper_s) {
                p.sdirl |= n.bit;
                self.req(n.x, n.y, p.z);
            }
        }
    }

    /// 地面 0x05 到 0x09、0x0B、0x0D 到 0x0F。
    fn ground(&mut self, p: &mut FloodPt, this_s: u8, xm: Nb, xp: Nb, ym: Nb, yp: Nb) {
        self.md[p.cfp].bf_node_desc = fd::WALKABLE;
        if !((0x06..=0x09).contains(&this_s) || this_s == 0x0B || this_s == 0x0F) {
            self.md[p.cfp].bf_node_desc |= fd::SAFE_WALK;
        }
        self.side(
            p,
            xm,
            &SideRule {
                surf_bits: 0x20 | 0x40 | 0x80,
                mr_bits: 0x20 | 0x80,
                dirl_types: [0x01, 0x02, 0x03],
                upper_types: &[0x01, 0x02, 0x04, 0x12],
                dirh_type: Some(0x12),
                out_bits: 0x20 | 0x80,
            },
        );
        self.side(
            p,
            xp,
            &SideRule {
                surf_bits: 0x02 | 0x04 | 0x08,
                mr_bits: 0x02 | 0x08,
                dirl_types: [0x01, 0x02, 0x04],
                upper_types: &[0x01, 0x02, 0x03, 0x11],
                dirh_type: Some(0x11),
                out_bits: 0x02 | 0x08,
            },
        );
        self.side(
            p,
            ym,
            &SideRule {
                surf_bits: 0x08 | 0x10 | 0x20,
                mr_bits: 0x08 | 0x20,
                dirl_types: [0x02, 0x03, 0x04],
                upper_types: &[0x01, 0x03, 0x04, 0x11],
                dirh_type: Some(0x11),
                out_bits: 0x08 | 0x20,
            },
        );
        self.side(
            p,
            yp,
            &SideRule {
                surf_bits: 0x80 | 0x01 | 0x02,
                mr_bits: 0x80 | 0x02,
                dirl_types: [0x01, 0x03, 0x04],
                upper_types: &[0x02, 0x03, 0x04, 0x12],
                dirh_type: Some(0x12),
                out_bits: 0x80 | 0x02,
            },
        );
        p.sdirm &= 0xFF ^ p.sdirmr;
        let zp = p.zp;
        self.edge(p, xm, ym, 0x20, zp);
        self.edge(p, xm, yp, 0x80, zp);
        self.edge(p, xp, ym, 0x08, zp);
        self.edge(p, xp, yp, 0x02, zp);
        self.write_dirs(p);
    }

    /// 火車進站地面 0x11。
    fn train_ground_11(&mut self, p: &mut FloodPt, xm: Nb, xp: Nb, ym: Nb, yp: Nb) {
        self.md[p.cfp].bf_node_desc = fd::WALKABLE;
        self.md[p.cfp].bf_node_desc |= fd::SAFE_WALK;
        if p.zm >= 0 {
            self.set_non_walkable(p.x + p.y + p.zm);
            self.lower_side(p, xm, 0x04);
            self.lower_side(p, ym, 0x01);
            self.lower_side(p, yp, 0x02);
        }
        self.side(
            p,
            xp,
            &SideRule {
                surf_bits: 0x02 | 0x04 | 0x08,
                mr_bits: 0x02 | 0x08,
                dirl_types: [0x01, 0x02, 0x04],
                upper_types: &[0x01, 0x02, 0x03],
                dirh_type: None,
                out_bits: 0x02 | 0x08,
            },
        );
        self.side(
            p,
            ym,
            &SideRule {
                surf_bits: 0x08 | 0x10,
                mr_bits: 0x08 | 0x20,
                dirl_types: [0x02, 0x03, 0x04],
                upper_types: &[0x01, 0x03, 0x04],
                dirh_type: None,
                out_bits: 0x08,
            },
        );
        self.side(
            p,
            yp,
            &SideRule {
                surf_bits: 0x01 | 0x02,
                mr_bits: 0x80 | 0x02,
                dirl_types: [0x01, 0x03, 0x04],
                upper_types: &[0x02, 0x03, 0x04],
                dirh_type: None,
                out_bits: 0x80 | 0x02,
            },
        );
        p.sdirm &= 0xFF ^ p.sdirmr;
        let (z, zp) = (p.z, p.zp);
        self.edge(p, xp, ym, 0x08, zp);
        // C++ 原樣：節點是上一層，推入的卻是同一層
        self.edge(p, xp, yp, 0x02, z);
        self.write_dirs(p);
    }

    /// 火車進站地面 0x12。
    fn train_ground_12(&mut self, p: &mut FloodPt, xm: Nb, xp: Nb, ym: Nb, yp: Nb) {
        self.md[p.cfp].bf_node_desc = fd::WALKABLE;
        self.md[p.cfp].bf_node_desc |= fd::SAFE_WALK;
        if p.zm >= 0 {
            self.set_non_walkable(p.x + p.y + p.zm);
            self.lower_side(p, ym, 0x01);
            self.lower_side(p, xm, 0x04);
            self.lower_side(p, xp, 0x03);
        }
        self.side(
            p,
            xm,
            &SideRule {
                surf_bits: 0x40 | 0x80,
                mr_bits: 0x20 | 0x80,
                dirl_types: [0x01, 0x02, 0x03],
                upper_types: &[0x01, 0x02, 0x04],
                dirh_type: None,
                out_bits: 0x20 | 0x80,
            },
        );
        self.side(
            p,
            xp,
            &SideRule {
                surf_bits: 0x02 | 0x04,
                mr_bits: 0x02 | 0x08,
                dirl_types: [0x01, 0x02, 0x04],
                upper_types: &[0x01, 0x02, 0x03],
                dirh_type: None,
                out_bits: 0x02 | 0x08,
            },
        );
        self.side(
            p,
            yp,
            &SideRule {
                surf_bits: 0x80 | 0x01 | 0x02,
                mr_bits: 0x80 | 0x02,
                dirl_types: [0x01, 0x03, 0x04],
                upper_types: &[0x02, 0x03, 0x04],
                dirh_type: None,
                out_bits: 0x80 | 0x02,
            },
        );
        p.sdirm &= 0xFF ^ p.sdirmr;
        let zp = p.zp;
        self.edge(p, xm, yp, 0x80, zp);
        self.edge(p, xp, yp, 0x02, zp);
        self.write_dirs(p);
    }
}

/// 兩點距離平方的整數和，C++ 以 `int` 計算；溢位照 GCC 的二補數繞回。
fn sq_sum(dx: i32, dy: i32, dz: i32) -> i32 {
    dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy)).wrapping_add(dz.wrapping_mul(dz))
}

impl Mission {
    /// 對應 `setSurfaces()`：由地圖的 walkdata 建立 `mtsurfaces`，把大門所在格改成空格，再從每個行人所在的點
    /// 洪水填充出 `mdpoints`（可走旗標與八方向的連通）。z 在地圖外或已死的行人改到 `mmax_z - 1`，不當作起點。
    pub fn set_surfaces(&mut self) -> bool {
        // TODO（C++ 原註）：walkdata 0x0D 的格子很特殊，沒有正確處理。0x10 出現在火車停靠的可走格上方。
        log::debug!(target: "Mission", "setSurfaces: Starting surfaces creation");

        self.clr_surfaces();
        let mmax_m_all = self.mmax_x * self.mmax_y * self.mmax_z;
        let n = mmax_m_all.max(0) as usize;
        self.mtsurfaces = vec![0u8; n];
        self.mdpoints = vec![FloodPointDesc::default(); n];
        self.mdpoints_cp = vec![FloodPointDesc::default(); n];
        self.mmax_m_xy = self.mmax_x * self.mmax_y;
        for ix in 0..self.mmax_x {
            for iy in 0..self.mmax_y {
                for iz in 0..self.mmax_z {
                    self.mtsurfaces[(ix + iy * self.mmax_x + iz * self.mmax_m_xy) as usize] =
                        self.map.get_tile_at(ix, iy, iz).get_walk_data();
                }
            }
        }

        // 大門所在的格子改成可走
        for s in &self.statics {
            if s.static_type() == StaticType::LargeDoor {
                let indx = s.base.tile_x() + s.base.tile_y() * self.mmax_x + s.base.tile_z() * self.mmax_m_xy;
                if !(0..mmax_m_all).contains(&indx) {
                    log::error!(target: "Mission", "setSurfaces: large door out of map at index {indx}");
                    continue;
                }
                self.mtsurfaces[indx as usize] = 0x00;
                if s.orientation() == STATIC_ORIENTATION1 {
                    if indx > 0 {
                        self.mtsurfaces[(indx - 1) as usize] = 0x00;
                    }
                    if indx + 1 < mmax_m_all {
                        self.mtsurfaces[(indx + 1) as usize] = 0x00;
                    }
                } else if s.orientation() == STATIC_ORIENTATION2 {
                    if indx - self.mmax_x >= 0 {
                        self.mtsurfaces[(indx - self.mmax_x) as usize] = 0x00;
                    }
                    if indx + self.mmax_x < mmax_m_all {
                        self.mtsurfaces[(indx + self.mmax_x) as usize] = 0x00;
                    }
                }
            }
        }

        self.flood_surfaces_from_peds();
        true
    }

    /// `setSurfaces` 後半：以每個行人為起點洪水填充 `mdpoints`。`mtsurfaces` 已建好。
    fn flood_surfaces_from_peds(&mut self) {
        let mmax_m_all = self.mmax_x * self.mmax_y * self.mmax_z;
        let mut flood = SurfaceFlood {
            mts: &self.mtsurfaces,
            md: &mut self.mdpoints,
            todo: Vec::new(),
            mmax_x: self.mmax_x,
            mmax_m_xy: self.mmax_m_xy,
            mmax_m_all,
        };
        for p in self.peds.iter_mut() {
            let x = p.base.tile_x();
            let y = p.base.tile_y();
            let z = p.base.tile_z();
            if z >= self.mmax_z || z < 0 || p.shootable.is_dead() {
                // TODO（C++ 原註）：檢查各地圖這些行人的正確位置
                p.base.set_tile_z(self.mmax_z - 1);
                continue;
            }
            let start = x + y * self.mmax_x + z * self.mmax_m_xy;
            if !(0..mmax_m_all).contains(&start) {
                log::error!(target: "Mission", "setSurfaces: ped {} out of map ({x}, {y}, {z})", p.id());
                continue;
            }
            if flood.md[start as usize].bf_node_desc == fd::NOT_DEFINED {
                flood.md[start as usize].bf_node_desc = fd::DEF_REQ;
                flood.todo.push((x, y * self.mmax_x, z * self.mmax_m_xy));
                flood.run();
            }
        }
    }

    /// 對應 `clrSurfaces()`。
    pub fn clr_surfaces(&mut self) {
        self.mtsurfaces = Vec::new();
        self.mdpoints = Vec::new();
        self.mdpoints_cp = Vec::new();
    }

    /// 地表的對拍摘要，見 [`SurfacesDump`]。
    pub fn dump_surfaces(&self) -> SurfacesDump {
        let mut node_bytes = Vec::with_capacity(self.mdpoints.len() * 4);
        for p in &self.mdpoints {
            node_bytes.extend_from_slice(&[p.bf_node_desc, p.dirh, p.dirm, p.dirl]);
        }
        SurfacesDump {
            surface_hist: histogram(self.mtsurfaces.iter().copied()),
            node_hist: histogram(self.mdpoints.iter().map(|p| p.bf_node_desc)),
            node_bytes,
            walkable: self.mdpoints.iter().filter(|p| (p.bf_node_desc & fd::WALKABLE) == fd::WALKABLE).count(),
        }
    }

    fn is_walkable_node(&self, cindx: i32) -> bool {
        (self.mdpoints[cindx as usize].bf_node_desc & fd::WALKABLE) == fd::WALKABLE
    }

    /// 對應 `getWalkable(TilePoint &mtp)`：把畫面點選的位置（以等角座標換算）從最上層往下找第一個可走的點。
    /// 找到時改寫 `mtp` 的 tx、ty、tz、ox、oy。
    pub fn get_walkable(&self, mtp: &mut TilePoint) -> bool {
        let mut gotit = false;
        let (mut bx, mut by, mut box_, mut boy);
        let mut bz = self.mmax_z;
        loop {
            bz -= 1;
            // 用降一層的 z，起點在格子頂端而不是底部
            bx = mtp.tx * 256 + mtp.ox + 128 * (bz - 1);
            box_ = bx % 256;
            bx /= 256;
            by = mtp.ty * 256 + mtp.oy + 128 * (bz - 1);
            boy = by % 256;
            by /= 256;
            // C++ 的 `continue` 跳到 do-while 的條件
            if bz < self.mmax_z && bx < self.mmax_x && by < self.mmax_y {
                if bz < 0 || bx < 0 || by < 0 {
                    break;
                }
                let mut cindx = bx + by * self.mmax_x + bz * self.mmax_m_xy;
                if self.is_walkable_node(cindx) {
                    let twd = self.mtsurfaces[cindx as usize];
                    match twd {
                        0x01 => {
                            let dy = ((boy + 128) * 2) / 3;
                            let dx = box_ + 128 - dy / 2;
                            if dx < 256 {
                                gotit = true;
                                box_ = dx;
                                boy = dy;
                            } else if (bx + 1) < self.mmax_x {
                                cindx = (bx + 1) + by * self.mmax_x + bz * self.mmax_m_xy;
                                if self.is_walkable_node(cindx) && self.mtsurfaces[cindx as usize] == 0x01 {
                                    gotit = true;
                                    bx += 1;
                                    box_ = dx - 256;
                                    boy = dy;
                                }
                            }
                        }
                        0x02 => {
                            if boy < 128 {
                                let dy = boy * 2;
                                let dx = box_ + boy;
                                if dx < 256 {
                                    gotit = true;
                                    box_ = dx;
                                    boy = dy;
                                } else if (bx + 1) < self.mmax_x {
                                    cindx = (bx + 1) + by * self.mmax_x + bz * self.mmax_m_xy;
                                    if self.is_walkable_node(cindx) && self.mtsurfaces[cindx as usize] == 0x02 {
                                        gotit = true;
                                        bx += 1;
                                        box_ = dx - 256;
                                        boy = dy;
                                    }
                                }
                            }
                            // TODO（C++ 原註）：boy >= 128 時是否要檢查 0x01
                        }
                        0x03 => {
                            if box_ < 128 {
                                let dx = box_ * 2;
                                let dy = box_ + boy;
                                if dy < 256 {
                                    gotit = true;
                                    box_ = dx;
                                    boy = dy;
                                } else if (by + 1) < self.mmax_y {
                                    cindx = bx + (by + 1) * self.mmax_x + bz * self.mmax_m_xy;
                                    if self.is_walkable_node(cindx) && self.mtsurfaces[cindx as usize] == 0x03 {
                                        gotit = true;
                                        by += 1;
                                        box_ = dx;
                                        boy = dy - 256;
                                    }
                                }
                            }
                            // TODO（C++ 原註）：box >= 128 時是否要檢查 0x04
                        }
                        0x04 => {
                            let dx = ((box_ + 128) * 2) / 3;
                            let dy = boy + 128 - dx / 2;
                            if dy < 256 {
                                gotit = true;
                                box_ = dx;
                                boy = dy;
                            } else if (by + 1) < self.mmax_y {
                                cindx = bx + (by + 1) * self.mmax_x + bz * self.mmax_m_xy;
                                if self.is_walkable_node(cindx) && self.mtsurfaces[cindx as usize] == 0x04 {
                                    gotit = true;
                                    by += 1;
                                    box_ = dx;
                                    boy = dy - 256;
                                }
                            }
                        }
                        _ => {
                            gotit = true;
                        }
                    }
                } else if bz > 0 {
                    cindx = bx + by * self.mmax_x + (bz - 1) * self.mmax_m_xy;
                    if self.is_walkable_node(cindx) {
                        let twd = self.mtsurfaces[cindx as usize];
                        match twd {
                            0x01 => {
                                let dy = (boy * 2) / 3;
                                let dx = box_ - dy / 2;
                                if dx >= 0 {
                                    gotit = true;
                                    box_ = dx;
                                    boy = dy;
                                    bz -= 1;
                                }
                            }
                            0x02 => {
                                let dy = (boy - 128) * 2;
                                let dx = (box_ + dy / 2) - 128;
                                if dy >= 0 && (0..256).contains(&dx) {
                                    gotit = true;
                                    box_ = dx;
                                    boy = dy;
                                    bz -= 1;
                                }
                            }
                            0x03 => {
                                let dx = (box_ - 128) * 2;
                                let dy = (boy + dx / 2) - 128;
                                if dx >= 0 && (0..256).contains(&dy) {
                                    gotit = true;
                                    box_ = dx;
                                    boy = dy;
                                    bz -= 1;
                                }
                            }
                            0x04 => {
                                let dx = (box_ * 2) / 3;
                                let dy = boy - dx / 2;
                                if dy >= 0 {
                                    gotit = true;
                                    box_ = dx;
                                    boy = dy;
                                    bz -= 1;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            if bz == 0 || gotit {
                break;
            }
        }
        if gotit {
            mtp.tx = bx;
            mtp.ty = by;
            mtp.tz = bz;
            mtp.ox = box_;
            mtp.oy = boy;
        }
        gotit
    }

    /// 對應 `getWalkableClosestByZ(TilePoint &mtp)`：從 `mtp.tz` 起交替往上、往下找同一個 (tx, ty) 最近的可走層。
    /// 越界的點當作不可走（C++ 讀陣列外）。
    pub fn get_walkable_closest_by_z(&self, mtp: &mut TilePoint) -> bool {
        // C++ 原註：以 mtp 的 z 為起點找最近的 z
        let mut inc_z = mtp.tz;
        let mut dec_z = mtp.tz;
        let mut found = false;
        let (tx, ty) = (mtp.tx, mtp.ty);
        let walkable_at = |z: i32| -> bool {
            let i = tx + ty * self.mmax_x + z * self.mmax_m_xy;
            usize::try_from(i)
                .ok()
                .and_then(|i| self.mdpoints.get(i))
                .is_some_and(|p| (p.bf_node_desc & fd::WALKABLE) == fd::WALKABLE)
        };
        loop {
            if inc_z < self.mmax_z {
                if walkable_at(inc_z) {
                    mtp.tz = inc_z;
                    found = true;
                    break;
                }
                inc_z += 1;
            }
            if dec_z >= 0 {
                if walkable_at(dec_z) {
                    mtp.tz = dec_z;
                    found = true;
                    break;
                }
                dec_z -= 1;
            }
            if inc_z >= self.mmax_z && dec_z < 0 {
                break;
            }
        }
        found
    }

    /// 對應 `checkBlockedByObject(pStartPt, pEndPt, dist, pOrigin)`：找線段上最近的阻擋物（靜態物件、車輛、行人、地上武器）。
    /// 找到時把 `start_pt`、`end_pt` 改成線段在阻擋物內的那一段，`dist` 改成起點到阻擋物的距離。
    ///
    /// 射擊者在車上時略過那輛車；與射擊者同群組的行人不擋子彈。
    pub fn check_blocked_by_object(
        &self,
        start_pt: &mut WorldPoint,
        end_pt: &mut WorldPoint,
        dist: &mut f64,
        origin: Option<ObjRef>,
    ) -> Option<ObjRef> {
        // TODO（C++ 原註）：先算最近的阻擋物？（起點可能更近）
        let inc_xyz = [
            (end_pt.x - start_pt.x) as f64 / *dist,
            (end_pt.y - start_pt.y) as f64 / *dist,
            (end_pt.z - start_pt.z) as f64 / *dist,
        ];
        let mut copy_start_pt = *start_pt;
        let mut copy_end_pt = *end_pt;
        let mut block_start_pt = WorldPoint::default();
        let mut block_end_pt = WorldPoint::default();
        let mut closest = *dist;
        let mut blocker: Option<ObjRef> = None;

        let start = *start_pt;
        let end = *end_pt;
        let mut consider = |r: ObjRef, copy_start: &mut WorldPoint, copy_end: &mut WorldPoint| {
            if self.base(r).is_blocker(copy_start, copy_end, &inc_xyz) {
                let cx = start.x - copy_start.x;
                let cy = start.y - copy_start.y;
                let cz = start.z - copy_start.z;
                let dist_blocker = (sq_sum(cx, cy, cz) as f64).sqrt();
                if closest == -1.0 || dist_blocker < closest {
                    closest = dist_blocker;
                    blocker = Some(r);
                    block_start_pt = *copy_start;
                    block_end_pt = *copy_end;
                }
                *copy_start = start;
                *copy_end = end;
            }
        };

        for (i, s) in self.statics.iter().enumerate() {
            if s.is_excluded_from_blockers() {
                continue;
            }
            consider(ObjRef::Static(i.into()), &mut copy_start_pt, &mut copy_end_pt);
        }

        // 射擊者是車上的行人時，搜尋略過那輛車
        let shooter_ped = origin.and_then(ObjRef::as_ped);
        let shooter_vehicle = shooter_ped.and_then(|p| self.peds[p.index()].in_vehicle());
        for i in 0..self.vehicles.len() {
            if Some(VehicleId::from(i)) != shooter_vehicle {
                consider(ObjRef::Vehicle(i.into()), &mut copy_start_pt, &mut copy_end_pt);
            }
        }

        for (i, p) in self.peds.iter().enumerate() {
            // 同群組的行人不擋子彈
            let is_friendly = shooter_ped.is_some_and(|s| self.peds[s.index()].obj_group_id() == p.obj_group_id());
            let r = ObjRef::Ped(i.into());
            if p.shootable.is_alive() && Some(r) != origin && !p.is_in_vehicle() && !is_friendly {
                consider(r, &mut copy_start_pt, &mut copy_end_pt);
            }
        }

        for &w in &self.weapons_on_ground {
            if !self.weapons[w.index()].has_owner() {
                consider(ObjRef::Weapon(w), &mut copy_start_pt, &mut copy_end_pt);
            }
        }

        if blocker.is_some() {
            *start_pt = block_start_pt;
            *end_pt = block_end_pt;
            *dist = closest;
        }
        blocker
    }

    /// 對應 `checkBlockedByTile(originPosW, pTargetPosW, updateLoc, distanceMax, pInitialDistance = NULL)`：
    /// 從 `origin_pos_w` 沿直線每次前進 8 單位，檢查路上的地圖格。回傳位元遮罩：
    ///
    /// - 1：可到達目標。
    /// - 8：先到 `distance_max`（`update_loc` 時目標改成該點）。
    /// - 16：被地圖格擋住（`update_loc` 時目標改成擋住前的位置）。
    /// - 32（[`BMASK_BLOCKER_TARGET_OUT_OF_MAP`]）：起點或目標高於地圖。
    ///
    /// `initial_distance` 收到起點到原目標的距離。
    pub fn check_blocked_by_tile(
        &self,
        origin_pos_w: &WorldPoint,
        target_pos_w: &mut WorldPoint,
        update_loc: bool,
        distance_max: f64,
        initial_distance: Option<&mut f64>,
    ) -> u8 {
        // TODO（C++ 原註）：有些物件的中點高於地圖的 z
        debug_assert!(distance_max >= 0.0);

        let cx = origin_pos_w.x;
        let cy = origin_pos_w.y;
        let cz = origin_pos_w.z;
        if cz > (self.mmax_z - 1) * 128 {
            return BMASK_BLOCKER_TARGET_OUT_OF_MAP;
        }

        // 目標位置會因路上被擋而移動
        let mut tmp_target = *target_pos_w;
        if tmp_target.z > (self.mmax_z - 1) * 128 {
            return BMASK_BLOCKER_TARGET_OUT_OF_MAP;
        }

        let mut distance_to_target = (sq_sum(tmp_target.x - cx, tmp_target.y - cy, tmp_target.z - cz) as f64).sqrt();
        let mut block_mask: u8 = 1;

        if let Some(d) = initial_distance {
            *d = distance_to_target;
        }
        if distance_to_target == 0.0 {
            return block_mask;
        }

        let mut sx = cx as f64;
        let mut sy = cy as f64;
        let mut sz = cz as f64;

        if distance_to_target >= distance_max {
            // 要走的距離超過上限：目標改成上限處
            let dist_k = distance_max / distance_to_target;
            tmp_target.x = cx + f64_to_i32((tmp_target.x - cx) as f64 * dist_k);
            tmp_target.y = cy + f64_to_i32((tmp_target.y - cy) as f64 * dist_k);
            tmp_target.z = cz + f64_to_i32((tmp_target.z - cz) as f64 * dist_k);
            block_mask = 8;
            if update_loc {
                *target_pos_w = tmp_target;
            }
            distance_to_target = distance_max;
        }

        // C++ 原註：這些值小於 1；步長 8，加大較快但較不精確
        let incr_x = ((tmp_target.x - cx) * 8) as f64 / distance_to_target;
        let incr_y = ((tmp_target.y - cy) * 8) as f64 / distance_to_target;
        let incr_z = ((tmp_target.z - cz) * 8) as f64 / distance_to_target;

        let mut oldx = cx / 256;
        let mut oldy = cy / 256;
        let mut oldz = cz / 128;
        let mut dist_close = distance_to_target;
        let dist_dec = 1.0 * 8.0;

        while dist_close > dist_dec {
            let nx = f64_to_i32(sx) / 256;
            let ny = f64_to_i32(sy) / 256;
            let nz = f64_to_i32(sz) / 128;
            let twd = self.surface_byte(nx + ny * self.mmax_x + nz * self.mmax_m_xy);
            if oldx != nx || oldy != ny || oldz != nz || (0x01..=0x04).contains(&twd) {
                if !matches!(twd, 0x00 | 0x0C | 0x10) {
                    let offz = f64_to_i32(sz) % 128;
                    let is_blocked = match twd {
                        0x01 => offz <= (127 - ((f64_to_i32(sy) % 256) >> 1)),
                        0x02 => offz <= ((f64_to_i32(sy) % 256) >> 1),
                        0x03 => offz <= ((f64_to_i32(sx) % 256) >> 1),
                        0x04 => offz <= (127 - ((f64_to_i32(sx) % 256) >> 1)),
                        _ => true,
                    };
                    if is_blocked {
                        sx -= incr_x;
                        sy -= incr_y;
                        sz -= incr_z;
                        // C++ 在這裡也更新 tmpTargetWLoc 與 dist_close，隨即 break，之後沒有用到
                        if block_mask == 1 {
                            block_mask = 16;
                        } else {
                            block_mask |= 16;
                        }
                        if update_loc {
                            target_pos_w.x = f64_to_i32(sx);
                            target_pos_w.y = f64_to_i32(sy);
                            target_pos_w.z = f64_to_i32(sz);
                        }
                        break;
                    }
                }
                oldx = nx;
                oldy = ny;
                oldz = nz;
            }
            sx += incr_x;
            sy += incr_y;
            sz += incr_z;
            dist_close -= dist_dec;
        }

        block_mask
    }

    /// `mtsurfaces_[i]`，越界讀成 0（C++ 讀陣列外）。
    fn surface_byte(&self, i: i32) -> u8 {
        usize::try_from(i).ok().and_then(|i| self.mtsurfaces.get(i)).copied().unwrap_or(0)
    }

    /// 對應 `checkIfBlockersInShootingLine(originLoc, pTarget, pTargetPosW = NULL, setBlocker = false,
    /// checkTileOnly = false, maxr = -1.0, distTo = NULL, pOrigin = NULL)`。回傳位元遮罩：
    ///
    /// - 1：可到達目標。
    /// - 2（[`BMASK_BLOCKER_TARGET_OBJECT_UPDATED`]）：阻擋者是物件，`target` 已改寫。
    /// - 4（[`BMASK_BLOCKER_TARGET_POS_UPDATED`]）：阻擋者是物件，`target_pos_w` 已改寫。
    /// - 8：到達 `maxr` 的位置。
    /// - 16：被地圖格擋住，`target_pos_w` 已改寫（`set_blocker` 時）。
    /// - 32：超出地圖。
    ///
    /// 只有 `target`、`target_pos_w` 不為空時才寫入。`target` 有值時以它的位置為目標，否則以 `target_pos_w`。
    #[allow(clippy::too_many_arguments)]
    pub fn check_if_blockers_in_shooting_line(
        &self,
        origin_loc: &WorldPoint,
        target: &mut Option<ObjRef>,
        mut target_pos_w: Option<&mut WorldPoint>,
        set_blocker: bool,
        check_tile_only: bool,
        maxr: f64,
        dist_to: Option<&mut f64>,
        origin: Option<ObjRef>,
    ) -> u8 {
        // 先找擋路的地圖格，tmp_pos_w 是之後的位置
        let mut tmp_pos_w = WorldPoint::default();
        if let Some(t) = *target {
            tmp_pos_w.convert_from_tile_point(self.base(t).position());
        } else {
            match target_pos_w.as_deref() {
                Some(p) => tmp_pos_w = *p,
                None => {
                    log::error!(target: "Mission", "checkIfBlockersInShootingLine: no target and no target position");
                    return BMASK_BLOCKER_TARGET_OUT_OF_MAP;
                }
            }
        }

        let mut bf_blocker_found = self.check_blocked_by_tile(origin_loc, &mut tmp_pos_w, true, maxr, dist_to);
        if bf_blocker_found == BMASK_BLOCKER_TARGET_OUT_OF_MAP {
            // 座標超出地圖
            return bf_blocker_found;
        }

        if set_blocker && let Some(p) = target_pos_w.as_deref_mut() {
            *p = tmp_pos_w;
        }

        if check_tile_only {
            return bf_blocker_found;
        }

        let mut tmp_origin = *origin_loc;
        let mut tmp_end = tmp_pos_w;

        // 在起點與到達的位置之間找擋路的物件
        let dx = tmp_pos_w.x - origin_loc.x;
        let dy = tmp_pos_w.y - origin_loc.y;
        let dz = tmp_pos_w.z - origin_loc.z;
        let mut dist_to_blocker = (sq_sum(dx, dy, dz) as f64).sqrt();
        let blocker_obj = self.check_blocked_by_object(&mut tmp_origin, &mut tmp_end, &mut dist_to_blocker, origin);

        if let Some(b) = blocker_obj {
            if bf_blocker_found == 1 {
                bf_blocker_found = 0;
            }
            if set_blocker {
                if let Some(p) = target_pos_w {
                    *p = tmp_origin;
                    bf_blocker_found |= BMASK_BLOCKER_TARGET_POS_UPDATED;
                }
                *target = Some(b);
                bf_blocker_found |= BMASK_BLOCKER_TARGET_OBJECT_UPDATED;
            } else {
                match *target {
                    Some(t) if t == b => bf_blocker_found = 1,
                    _ => bf_blocker_found |= 6,
                }
            }
        } else if set_blocker && bf_blocker_found != 1 {
            *target = None;
        }

        bf_blocker_found
    }

    /// 對應 `getPathLengthBetween(pPed, objectToReach, maxLength, length)`：行人到物件之間有路（C++ 實際只檢查地圖格的視線）
    /// 且不超過 `max_length` 時回傳 0，否則 1。`length` 收到兩者的距離。
    pub fn get_path_length_between(
        &self,
        ped: PedId,
        object_to_reach: ObjRef,
        max_length: f64,
        length: &mut f64,
    ) -> u8 {
        let base = &self.peds[ped.index()].base;
        let mut cur_xyz = WorldPoint::from_tile_point(base.position());
        cur_xyz.z += base.size_z() >> 1;
        // TODO（C++ 原註）：應該呼叫計算路徑的函式，而不是視線判斷
        let mut target = Some(object_to_reach);
        let res = self.check_if_blockers_in_shooting_line(
            &cur_xyz,
            &mut target,
            None,
            false,
            true,
            max_length,
            Some(length),
            Some(ObjRef::Ped(ped)),
        );
        if res == 1 { 0 } else { 1 }
    }

    /// 對應 `surfaceAt(x, y, z) const`：地圖外得 [`SurfaceType::UNKNOWN`]。
    pub fn surface_at(&self, x: i32, y: i32, z: i32) -> SurfaceType {
        if x < 0 || y < 0 || z < 0 || x >= self.mmax_x || y >= self.mmax_y || z >= self.mmax_z {
            return SurfaceType::UNKNOWN;
        }
        SurfaceType(self.mtsurfaces[(x + y * self.mmax_x + z * self.mmax_m_xy) as usize])
    }

    /// 對應 `getShootableTile(TilePoint *pLocT)`：把點選的位置從最上層往下找第一個實心的格子，改寫 `loc_t` 為射擊目標點。
    pub fn get_shootable_tile(&self, loc_t: &mut TilePoint) -> bool {
        let mut got_it = false;
        let (mut bx, mut by, mut box_, mut boy) = (0, 0, 0, 0);
        let mut bz = self.mmax_z;

        loop {
            // C++ `while (bz-- > 0 && !gotIt)`：每次判斷都先遞減，找到後離開時 bz 也少 1
            let positive = bz > 0;
            bz -= 1;
            if !positive || got_it {
                break;
            }
            let bzm = bz - 1;

            bx = loc_t.tx * 256 + loc_t.ox + 128 * bzm;
            by = loc_t.ty * 256 + loc_t.oy + 128 * bzm;
            box_ = bx % 256;
            boy = by % 256;
            bx /= 256;
            by /= 256;

            let twd = self.surface_at(bx, by, bzm);
            if twd == SurfaceType::TYPE01 {
                let dy = (boy * 2) / 3;
                let dx = box_ - dy / 2;
                got_it = (dx >= 0)
                    || self.try_shift_x(&mut bx, by, bzm, &mut box_, &mut boy, -1, dx + 256, dy, SurfaceType::TYPE01);
            } else if twd == SurfaceType::TYPE02 {
                let dy = (boy - 128) * 2;
                let dx = (box_ + dy / 2) - 128;
                if dy >= 0 {
                    let (shift, new_box) = if dx < 0 { (-1, dx + 256) } else { (1, dx - 256) };
                    got_it = (0..256).contains(&dx)
                        || self.try_shift_x(
                            &mut bx,
                            by,
                            bzm,
                            &mut box_,
                            &mut boy,
                            shift,
                            new_box,
                            dy,
                            SurfaceType::TYPE02,
                        );
                }
            } else if twd == SurfaceType::TYPE03 {
                let dx = (box_ - 128) * 2;
                let dy = (boy + dx / 2) - 128;
                if dx >= 0 {
                    let (shift, new_boy) = if dy < 0 { (-1, dy + 256) } else { (1, dy - 256) };
                    got_it = (0..256).contains(&dy)
                        || self.try_shift_y(
                            bx,
                            &mut by,
                            bzm,
                            &mut box_,
                            &mut boy,
                            shift,
                            dx,
                            new_boy,
                            SurfaceType::TYPE03,
                        );
                }
            } else if twd == SurfaceType::TYPE04 {
                let dx = (box_ * 2) / 3;
                let dy = boy - dx / 2;
                got_it = (dy >= 0)
                    || self.try_shift_y(bx, &mut by, bzm, &mut box_, &mut boy, -1, dx, dy + 256, SurfaceType::TYPE04);
            } else {
                got_it = is_solid_surface(twd);
            }

            if !got_it {
                got_it = self.try_neighbour_adjustments(&mut bx, &mut by, bzm, &mut box_, &mut boy);
            }
        }

        if got_it {
            let temp_tile = TilePoint::with_offset(bx, by, bz, box_, boy, 0);
            self.finalize_tile(temp_tile, loc_t);
        }
        got_it
    }

    /// 對應 `tryShiftX(int &bx, int by, int bzm, int &box, int &boy, int shift, int newBox, int newBoy, SurfaceType expected)`：
    /// x 方向相鄰的格子是 `expected` 時移過去。
    #[allow(clippy::too_many_arguments)]
    pub fn try_shift_x(
        &self,
        bx: &mut i32,
        by: i32,
        bzm: i32,
        box_: &mut i32,
        boy: &mut i32,
        shift: i32,
        new_box: i32,
        new_boy: i32,
        expected: SurfaceType,
    ) -> bool {
        let new_bx = *bx + shift;
        if self.surface_at(new_bx, by, bzm) == expected {
            *bx = new_bx;
            *box_ = new_box;
            *boy = new_boy;
            return true;
        }
        false
    }

    /// 對應 `tryShiftY(int bx, int &by, int bzm, int &box, int &boy, int shift, int newBox, int newBoy, SurfaceType expected)`。
    #[allow(clippy::too_many_arguments)]
    pub fn try_shift_y(
        &self,
        bx: i32,
        by: &mut i32,
        bzm: i32,
        box_: &mut i32,
        boy: &mut i32,
        shift: i32,
        new_box: i32,
        new_boy: i32,
        expected: SurfaceType,
    ) -> bool {
        let new_by = *by + shift;
        if self.surface_at(bx, new_by, bzm) == expected {
            *by = new_by;
            *box_ = new_box;
            *boy = new_boy;
            return true;
        }
        false
    }

    /// 對應 `tryNeighbourAdjustments(int &bx, int &by, int bzm, int &box, int &boy)`：依序試 (-1, 0)、(0, -1)、(-1, -1)
    /// 的格子是否為 0x01 或 0x04 斜坡且換算後的偏移落在格內。
    pub fn try_neighbour_adjustments(
        &self,
        bx: &mut i32,
        by: &mut i32,
        bzm: i32,
        box_: &mut i32,
        boy: &mut i32,
    ) -> bool {
        let mut check = |offset_x: i32, offset_y: i32| -> bool {
            let twd = self.surface_at(*bx + offset_x, *by + offset_y, bzm);
            if twd == SurfaceType::TYPE01 || twd == SurfaceType::TYPE04 {
                let add_x = 256 * i32::from(offset_x != 0);
                let add_y = 256 * i32::from(offset_y != 0);
                let is01 = twd == SurfaceType::TYPE01;
                let dx = if is01 { ((*boy + add_y) * 2) / 3 } else { ((*box_ + add_x) * 2) / 3 };
                let dy = if is01 { (*box_ + add_x) - dx / 2 } else { (*boy + add_y) - dx / 2 };

                if (0..256).contains(&dx) && (0..256).contains(&dy) {
                    *bx += offset_x;
                    *by += offset_y;
                    *box_ = if is01 { dy } else { dx };
                    *boy = if is01 { dx } else { dy };
                    return true;
                }
            }
            false
        };
        check(-1, 0) || check(0, -1) || check(-1, -1)
    }

    /// 對應 `finalizeTile(TilePoint tempTile, TilePoint *pLocT)`：`temp_tile.tz - 1` 是斜坡時依坡度算 `oz`，否則交給
    /// [`Self::finalize_default`]，最後把 tx、ty、tz、ox、oy 寫回 `loc_t`。
    pub fn finalize_tile(&self, mut temp_tile: TilePoint, loc_t: &mut TilePoint) {
        let twd = self.surface_at(temp_tile.tx, temp_tile.ty, temp_tile.tz - 1);
        match twd {
            SurfaceType::TYPE01 => {
                loc_t.oz = 127 - (temp_tile.oy >> 1);
                temp_tile.tz -= 1;
            }
            SurfaceType::TYPE02 => {
                loc_t.oz = temp_tile.oy >> 1;
                temp_tile.tz -= 1;
            }
            SurfaceType::TYPE03 => {
                loc_t.oz = temp_tile.ox >> 1;
                temp_tile.tz -= 1;
            }
            SurfaceType::TYPE04 => {
                loc_t.oz = 127 - (temp_tile.ox >> 1);
                temp_tile.tz -= 1;
            }
            _ => self.finalize_default(&mut temp_tile, loc_t),
        }

        loc_t.tx = temp_tile.tx;
        loc_t.ty = temp_tile.ty;
        loc_t.tz = temp_tile.tz;
        loc_t.ox = temp_tile.ox;
        loc_t.oy = temp_tile.oy;

        debug_assert!(temp_tile.tz >= 0);
    }

    /// 對應 `finalizeDefault(TilePoint &tempTile, TilePoint *pLocT)`：`temp_tile` 那格是實心時，以 `loc_t` 原本的位置加上
    /// 高度重算 `temp_tile`；否則 `oz` 為 0。
    pub fn finalize_default(&self, temp_tile: &mut TilePoint, loc_t: &mut TilePoint) {
        let twd = self.surface_at(temp_tile.tx, temp_tile.ty, temp_tile.tz);
        if is_solid_surface(twd) {
            loc_t.oz = if temp_tile.ox > 192 || temp_tile.oy > 192 {
                (if temp_tile.ox >= temp_tile.oy { 256 - temp_tile.ox } else { 256 - temp_tile.oy }) << 1
            } else {
                128
            };
            let wx = loc_t.tx * 256 + loc_t.ox + 128 * (temp_tile.tz - 1) + loc_t.oz;
            let wy = loc_t.ty * 256 + loc_t.oy + 128 * (temp_tile.tz - 1) + loc_t.oz;
            temp_tile.tx = wx / 256;
            temp_tile.ox = wx % 256;
            temp_tile.ty = wy / 256;
            temp_tile.oy = wy % 256;
            temp_tile.tz += loc_t.oz / 128;
            loc_t.oz %= 128;
        } else {
            loc_t.oz = 0;
        }
    }

    /// 對應 `isTileSolid(x, y, z, ox, oy, oz)`：格內偏移 (ox, oy, oz) 是否在實心部分（斜坡依坡度）。越界讀成空格。
    /// C++ 沒有呼叫者。
    pub fn is_tile_solid(&self, x: i32, y: i32, z: i32, ox: i32, oy: i32, oz: i32) -> bool {
        let twd = self.surface_byte(x + y * self.mmax_x + z * self.mmax_m_xy);
        match twd {
            0x00 | 0x0C | 0x10 => false,
            0x01 => oz <= (127 - (oy >> 1)),
            0x02 => oz <= (oy >> 1),
            0x03 => oz <= (ox >> 1),
            0x04 => oz <= (127 - (ox >> 1)),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fs_engine::gfx::tile_manager::TileManager;
    use fs_utils::misc::rng::GameRng;

    use super::*;
    use crate::model::id_counters::IdCounters;
    use crate::model::level_data::{MapInfos, Statics};
    use crate::model::map::Map;
    use crate::model::ped::{PedInstance, PedType};
    use crate::model::statics::Static;
    use crate::model::test_support::{test_ctx_en, tiny_anim_mgr, weapon};
    use crate::model::vehicle::Vehicle;
    use crate::model::weapon::{WeaponInstance, WeaponType};

    /// walkdata 值對應的 tile 編號：0x00 到 0x10 用同號 tile（類型即 walkdata），0x11、0x12 用 0x80、0x81。
    fn tile_for(walk: u8) -> u8 {
        match walk {
            0x11 => 0x80,
            0x12 => 0x81,
            w => w,
        }
    }

    /// 合成任務：`cells(x, y, z)` 給每格的 walkdata（z 在 `0..mz`），地圖載入時再補一層空白，所以 `mmax_z = mz + 1`。
    /// tile 類型由程式產生，不含原版資料。
    fn synth_mission(mx: u32, my: u32, mz: u32, cells: impl Fn(i32, i32, i32) -> u8) -> Mission {
        let mut tm = TileManager::new();
        let types: Vec<u8> = (0..=255u8).map(|i| if i <= 0x10 { i } else { 0 }).collect();
        assert!(tm.load_tiles_from_data(&types, &[]));
        let mut map = Map::new(&tm, 1);
        let mut data = Vec::new();
        for v in [mx, my, mz] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let n = mx * my;
        for i in 0..n {
            data.extend_from_slice(&(n * 4 + i * mz).to_le_bytes());
        }
        for y in 0..my as i32 {
            for x in 0..mx as i32 {
                for z in 0..mz as i32 {
                    data.push(tile_for(cells(x, y, z)));
                }
            }
        }
        assert!(map.load_map(&data));
        let infos = MapInfos::parse(&[0u8; MapInfos::SIZE]);
        Mission::new(&infos, Arc::new(map), GameRng::with_seed(1))
    }

    fn add_ped_at(m: &mut Mission, tx: i32, ty: i32, tz: i32) -> PedId {
        let mut p = PedInstance::new(m.num_peds() as u16, PedType::Civilian, false, 128);
        p.shootable.set_health(1);
        p.base.set_position(tx, ty, tz, 128, 128, 0);
        p.base.set_size(32, 32, 192);
        m.add_ped(p)
    }

    fn node(m: &Mission, x: i32, y: i32, z: i32) -> FloodPointDesc {
        m.mdpoints[(x + y * m.mmax_x + z * m.mmax_m_xy) as usize]
    }

    const W_SAFE: u8 = fd::WALKABLE | fd::SAFE_WALK;

    #[test]
    fn solid_surface_and_surface_at() {
        assert!(!is_solid_surface(SurfaceType::EMPTY));
        assert!(!is_solid_surface(SurfaceType::TYPE0C));
        assert!(!is_solid_surface(SurfaceType::TYPE10));
        assert!(is_solid_surface(SurfaceType::TYPE01));
        assert!(is_solid_surface(SurfaceType(0x05)));
        // C++ 原樣：Unknown 與 walkdata 0x11 同值，也算實心
        assert!(is_solid_surface(SurfaceType::UNKNOWN));

        let mut m = synth_mission(3, 2, 1, |x, y, _| if x == 2 && y == 1 { 0x05 } else { 0 });
        assert!(m.set_surfaces());
        assert_eq!((m.mmax_x, m.mmax_y, m.mmax_z), (3, 2, 2));
        assert_eq!(m.mtsurfaces.len(), 12);
        assert_eq!(m.surface_at(2, 1, 0), SurfaceType(0x05));
        assert_eq!(m.surface_at(0, 0, 0), SurfaceType::EMPTY);
        assert_eq!(m.surface_at(-1, 0, 0), SurfaceType::UNKNOWN);
        assert_eq!(m.surface_at(3, 0, 0), SurfaceType::UNKNOWN);
        assert_eq!(m.surface_at(0, 0, 2), SurfaceType::UNKNOWN);
        m.clr_surfaces();
        assert!(m.mtsurfaces.is_empty() && m.mdpoints.is_empty() && m.mdpoints_cp.is_empty());
    }

    /// 平地：地面在 z = 0，可走的點是上方 z = 1 那一層。
    #[test]
    fn flat_ground_floods_the_level_above() {
        let mut m = synth_mission(4, 4, 2, |_, _, z| if z == 0 { 0x05 } else { 0 });
        add_ped_at(&mut m, 1, 1, 1);
        assert!(m.set_surfaces());
        let d = m.dump_surfaces();
        assert_eq!(d.walkable, 16);
        assert_eq!(d.surface_hist, "00=32,05=16");
        assert_eq!(d.node_hist, "00=32,48=16");
        for y in 0..4 {
            for x in 0..4 {
                let n = node(&m, x, y, 1);
                assert_eq!(n.bf_node_desc, W_SAFE, "({x}, {y})");
                assert_eq!((n.dirh, n.dirl), (0, 0));
            }
        }
        assert_eq!(node(&m, 1, 1, 1).dirm, 0xFF);
        assert_eq!(node(&m, 0, 0, 1).dirm, 0x07);
        assert_eq!(node(&m, 3, 3, 1).dirm, 0x70);
        assert_eq!(node(&m, 0, 2, 1).dirm, 0x1F);

        // 點選 (1, 1) 的地面
        let mut t = TilePoint::with_offset(1, 1, 0, 128, 128, 0);
        assert!(m.get_walkable(&mut t));
        assert_eq!(t, TilePoint::with_offset(1, 1, 1, 128, 128, 0));
        // 由上往下、由下往上找最近的可走層；z = 3 已在地圖外
        for tz in [0, 2, 3] {
            let mut t = TilePoint::with_offset(2, 3, tz, 0, 0, 0);
            assert!(m.get_walkable_closest_by_z(&mut t), "tz {tz}");
            assert_eq!(t.tz, 1);
        }
        let mut t = TilePoint::with_offset(1, 1, 0, 128, 128, 0);
        assert!(m.get_shootable_tile(&mut t));
        assert_eq!(t, TilePoint::with_offset(1, 1, 1, 128, 128, 0));
    }

    /// 階梯 0x01 往 y - 1 方向爬升，接上 z = 1 的平台。
    #[test]
    fn stairs_link_two_levels() {
        let cells = |x: i32, y: i32, z: i32| match (x, y, z) {
            (_, _, 0) => 0x05,
            (_, 0, 1) => 0x05,
            (1, 1, 1) => 0x01,
            _ => 0,
        };
        let mut m = synth_mission(3, 3, 3, cells);
        add_ped_at(&mut m, 1, 2, 1);
        assert!(m.set_surfaces());

        let stair = node(&m, 1, 1, 1);
        assert_eq!((stair.bf_node_desc, stair.dirm, stair.dirh, stair.dirl), (W_SAFE, 0x45, 0x10, 0));
        assert_eq!(node(&m, 1, 1, 0).bf_node_desc, fd::NON_WALKABLE);
        let top = node(&m, 1, 0, 2);
        assert_eq!((top.bf_node_desc, top.dirm, top.dirh, top.dirl), (W_SAFE, 0x44, 0, 0x01));
        // 下層地面往 y - 1 走上階梯
        let below = node(&m, 1, 2, 1);
        assert_eq!(below.bf_node_desc, W_SAFE);
        assert_ne!(below.dirm & 0x10, 0);

        let mut t = TilePoint::with_offset(1, 1, 0, 128, 128, 0);
        assert!(m.get_shootable_tile(&mut t));
        // (1, 1, 1) 的斜坡由 tryNeighbourAdjustments 找到。C++ 原樣：bz 多遞減一次，finalizeTile 檢查的是 z = 0 的地面而不是
        // 斜坡，交給 finalizeDefault；斜坡算實心，oz = 128，以點選的原始位置加高一層重算，得到 (2, 2, 2)
        assert_eq!(t, TilePoint::with_offset(2, 2, 2, 0, 0, 0));
    }

    #[test]
    fn large_door_opens_its_tiles() {
        // y = 1 那排在 z = 1 是牆
        let mut m = synth_mission(4, 3, 2, |_, y, z| match (y, z) {
            (_, 0) => 0x05,
            (1, 1) => 0x0A,
            _ => 0,
        });
        let anim = tiny_anim_mgr(64);
        let mut g = Statics::parse(&[0u8; Statics::SIZE]);
        g.sub_type = 0x26;
        g.orientation = 0x00;
        g.mapposx = [128, 1];
        g.mapposy = [128, 1];
        g.mapposz = 128u16.to_le_bytes();
        let door = Static::load_instance(&g, 0, &anim, &mut GameRng::with_seed(1)).expect("large door");
        assert_eq!(door.static_type(), StaticType::LargeDoor);
        assert_eq!(door.orientation(), STATIC_ORIENTATION1);
        m.add_static(door);
        add_ped_at(&mut m, 0, 0, 1);
        assert!(m.set_surfaces());
        let row: Vec<u8> = (0..4).map(|x| m.surface_at(x, 1, 1).0).collect();
        assert_eq!(row, vec![0, 0, 0, 0x0A]);
        // 門開出的缺口可走，另一側也接得到
        assert_eq!(node(&m, 1, 1, 1).bf_node_desc, W_SAFE);
        assert_eq!(node(&m, 3, 2, 1).bf_node_desc, W_SAFE);
        assert_eq!(node(&m, 3, 1, 1).bf_node_desc, fd::NOT_DEFINED);
    }

    #[test]
    fn peds_off_map_are_moved_to_top_level() {
        let mut m = synth_mission(2, 2, 1, |_, _, _| 0x05);
        let a = add_ped_at(&mut m, 0, 0, 7);
        let b = add_ped_at(&mut m, 1, 1, 1);
        m.ped_mut(b).shootable.set_health(0);
        assert!(m.set_surfaces());
        assert_eq!(m.ped(a).base.tile_z(), 1);
        assert_eq!(m.ped(b).base.tile_z(), 1);
        // 兩人都不當起點
        assert_eq!(m.dump_surfaces().walkable, 0);
    }

    /// x 方向 10 格、一排的平地任務，`wall_x` 那格在 z = 0 是 `wall`。
    fn corridor(wall_x: i32, wall: u8) -> Mission {
        let mut m = synth_mission(10, 1, 1, |x, _, _| if x == wall_x { wall } else { 0 });
        assert!(m.set_surfaces());
        m
    }

    #[test]
    fn blocked_by_tile() {
        let m = corridor(4, 0x0A);
        let origin = WorldPoint::new(128, 128, 64);
        let far = WorldPoint::new(128 + 2048, 128, 64);

        let mut t = far;
        let mut d = 0.0;
        assert_eq!(m.check_blocked_by_tile(&origin, &mut t, true, 5000.0, Some(&mut d)), 16);
        assert_eq!(t, WorldPoint::new(1016, 128, 64));
        assert_eq!(d, 2048.0);

        let mut t = far;
        assert_eq!(m.check_blocked_by_tile(&origin, &mut t, false, 5000.0, None), 16);
        assert_eq!(t, far);

        // 先到距離上限
        let mut t = far;
        assert_eq!(m.check_blocked_by_tile(&origin, &mut t, true, 512.0, None), 8);
        assert_eq!(t, WorldPoint::new(640, 128, 64));
        // 距離上限內又被擋
        let mut t = far;
        assert_eq!(m.check_blocked_by_tile(&origin, &mut t, true, 1536.0, None), 24);
        assert_eq!(t, WorldPoint::new(1016, 128, 64));

        // 起點或目標高於地圖、目標就是起點
        let mut t = far;
        assert_eq!(
            m.check_blocked_by_tile(&WorldPoint::new(128, 128, 129), &mut t, true, 5000.0, None),
            BMASK_BLOCKER_TARGET_OUT_OF_MAP
        );
        let mut t = WorldPoint::new(128, 128, 200);
        assert_eq!(m.check_blocked_by_tile(&origin, &mut t, true, 5000.0, None), BMASK_BLOCKER_TARGET_OUT_OF_MAP);
        let mut t = origin;
        let mut d = -1.0;
        assert_eq!(m.check_blocked_by_tile(&origin, &mut t, true, 5000.0, Some(&mut d)), 1);
        assert_eq!(d, 0.0);
        // 路徑上沒有阻擋
        let open = corridor(-1, 0);
        let mut t = far;
        assert_eq!(open.check_blocked_by_tile(&origin, &mut t, true, 5000.0, None), 1);
        assert_eq!(t, far);
    }

    #[test]
    fn blocked_by_slope_depends_on_height() {
        // 0x03：x 越大實心部分越高
        let m = corridor(2, 0x03);
        let mut t = WorldPoint::new(128 + 2048, 128, 100);
        assert_eq!(m.check_blocked_by_tile(&WorldPoint::new(128, 128, 100), &mut t, true, 5000.0, None), 16);
        assert_eq!(t, WorldPoint::new(704, 128, 100));
        let mut t = WorldPoint::new(128 + 2048, 128, 64);
        assert_eq!(m.check_blocked_by_tile(&WorldPoint::new(128, 128, 64), &mut t, true, 5000.0, None), 16);
        assert_eq!(t, WorldPoint::new(632, 128, 64));
    }

    /// 一排的空地圖，行人 A 在 x = 3 格、B 在 x = 6 格，兩人不同群組。
    fn shooting_range() -> (Mission, PedId, PedId) {
        let mut m = synth_mission(10, 1, 2, |_, _, _| 0);
        assert!(m.set_surfaces());
        let a = add_ped_at(&mut m, 3, 0, 0);
        let b = add_ped_at(&mut m, 6, 0, 0);
        m.ped_mut(a).set_obj_group_id(2);
        m.ped_mut(b).set_obj_group_id(3);
        (m, a, b)
    }

    #[test]
    fn blocked_by_object_picks_closest_and_skips_excluded() {
        let (mut m, a, b) = shooting_range();
        let s0 = WorldPoint::new(128, 128, 64);
        let e0 = WorldPoint::new(128 + 2048, 128, 64);
        let run = |m: &Mission, origin: Option<ObjRef>| {
            let (mut s, mut e, mut d) = (s0, e0, 2048.0);
            let r = m.check_blocked_by_object(&mut s, &mut e, &mut d, origin);
            (r, s, e, d)
        };

        let (r, s, e, d) = run(&m, None);
        assert_eq!(r, Some(ObjRef::Ped(a)));
        assert_eq!((s, e, d), (WorldPoint::new(864, 128, 64), WorldPoint::new(927, 128, 64), 736.0));
        // 射擊者自己、同群組的行人不擋
        assert_eq!(run(&m, Some(ObjRef::Ped(a))).0, Some(ObjRef::Ped(b)));
        let c = add_ped_at(&mut m, 0, 0, 3);
        m.ped_mut(c).set_obj_group_id(2);
        let (r, s, _, d) = run(&m, Some(ObjRef::Ped(c)));
        assert_eq!(r, Some(ObjRef::Ped(b)));
        assert_eq!((s.x, d), (1632, 1504.0));
        // 車上的行人不擋；射擊者所在的車不擋
        let mut car = Vehicle::new_generic_car(0, 0, 0);
        car.base.set_position(5, 0, 0, 128, 128, 0);
        car.base.set_size(64, 64, 128);
        let v = m.add_vehicle(car);
        m.ped_mut(a).put_in_vehicle(v);
        assert_eq!(run(&m, None).0, Some(ObjRef::Vehicle(v)));
        m.ped_mut(c).put_in_vehicle(v);
        assert_eq!(run(&m, Some(ObjRef::Ped(c))).0, Some(ObjRef::Ped(b)));
        // 死掉的行人不擋，地上沒人持有的武器會擋
        m.ped_mut(b).shootable.set_health(0);
        assert_eq!(run(&m, Some(ObjRef::Ped(c))).0, None);
        let ctx = test_ctx_en();
        let anim = tiny_anim_mgr(2048);
        let mut counters = IdCounters::default();
        let wid = m.add_weapon_instance(WeaponInstance::create_instance(
            &weapon(&ctx, WeaponType::Pistol),
            -1,
            &mut counters,
        ));
        m.weapon_mut(wid).base.set_position(8, 0, 0, 128, 128, 48);
        m.weapon_mut(wid).base.set_size(32, 32, 32);
        m.add_weapon_to_ground(wid, &anim);
        assert_eq!(run(&m, Some(ObjRef::Ped(c))).0, Some(ObjRef::Weapon(wid)));
        m.weapon_mut(wid).set_owner(Some(c));
        assert_eq!(run(&m, Some(ObjRef::Ped(c))).0, None);

        // 靜態物件：電話亭（128×128×128）在 x = 2 格；排除在阻擋之外的不擋
        let mut g = Statics::parse(&[0u8; Statics::SIZE]);
        g.sub_type = 0x01;
        g.mapposx = [128, 2];
        g.mapposy = [128, 0];
        let booth = Static::load_instance(&g, 0, &anim, &mut GameRng::with_seed(1)).expect("booth");
        let sid = m.add_static(booth);
        let (r, s, _, d) = run(&m, None);
        assert_eq!(r, Some(ObjRef::Static(sid)));
        assert_eq!((s.x, d), (512, 384.0));
        m.statics[sid.index()].set_excluded_from_blockers(true);
        assert_eq!(run(&m, None).0, Some(ObjRef::Vehicle(v)));
    }

    #[test]
    fn blockers_in_shooting_line() {
        let (mut m, a, b) = shooting_range();
        let origin = WorldPoint::new(128, 128, 0);
        let b_pos = WorldPoint::from_tile_point(m.ped(b).base.position());

        // 目標 B，A 擋在中間
        let mut target = Some(ObjRef::Ped(b));
        assert_eq!(
            m.check_if_blockers_in_shooting_line(&origin, &mut target, None, false, false, 5000.0, None, None),
            6
        );
        assert_eq!(target, Some(ObjRef::Ped(b)));
        // 只看地圖格
        assert_eq!(
            m.check_if_blockers_in_shooting_line(&origin, &mut target, None, false, true, 5000.0, None, None),
            1
        );
        // 改寫阻擋者與位置
        let mut target = None;
        let mut pos = b_pos;
        let r =
            m.check_if_blockers_in_shooting_line(&origin, &mut target, Some(&mut pos), true, false, 5000.0, None, None);
        assert_eq!(r, BMASK_BLOCKER_TARGET_OBJECT_UPDATED | BMASK_BLOCKER_TARGET_POS_UPDATED);
        assert_eq!(target, Some(ObjRef::Ped(a)));
        assert_eq!(pos, WorldPoint::new(864, 128, 0));

        // A 不在了：目標本身就是第一個阻擋者
        m.ped_mut(a).shootable.set_health(0);
        let mut target = Some(ObjRef::Ped(b));
        let mut dist = 0.0;
        assert_eq!(
            m.check_if_blockers_in_shooting_line(
                &origin,
                &mut target,
                None,
                false,
                false,
                5000.0,
                Some(&mut dist),
                None
            ),
            1
        );
        assert_eq!(dist, (b_pos.x - origin.x) as f64);
        // 距離不夠
        assert_eq!(
            m.check_if_blockers_in_shooting_line(&origin, &mut target, None, false, false, 512.0, None, None),
            8
        );

        // 起點高於地圖
        let high = WorldPoint::new(128, 128, 1000);
        assert_eq!(
            m.check_if_blockers_in_shooting_line(&high, &mut target, None, false, false, 5000.0, None, None),
            BMASK_BLOCKER_TARGET_OUT_OF_MAP
        );
    }

    #[test]
    fn shooting_line_blocked_by_tile_clears_target() {
        let mut m = corridor(4, 0x0A);
        let b = add_ped_at(&mut m, 7, 0, 0);
        let origin = WorldPoint::new(128, 128, 64);
        let mut target = Some(ObjRef::Ped(b));
        let mut pos = WorldPoint::default();
        let r =
            m.check_if_blockers_in_shooting_line(&origin, &mut target, Some(&mut pos), true, false, 5000.0, None, None);
        assert_eq!(r, 16);
        assert_eq!(target, None);
        // 起點 z = 64、目標 z = 0，線段向下斜，x 方向每步略小於 8，擋住前的最後一點在 x = 1023
        assert_eq!(pos.x, 1023);
        // 沒有目標也沒有目標位置
        let mut target = None;
        assert_eq!(
            m.check_if_blockers_in_shooting_line(&origin, &mut target, None, false, false, 5000.0, None, None),
            BMASK_BLOCKER_TARGET_OUT_OF_MAP
        );
    }

    #[test]
    fn path_length_between_ped_and_weapon() {
        let ctx = test_ctx_en();
        let anim = tiny_anim_mgr(2048);
        let mut counters = IdCounters::default();
        for (wall_x, max, expected) in [(-1, 5000.0, 0u8), (3, 5000.0, 1), (-1, 512.0, 1)] {
            let mut m = corridor(wall_x, 0x0A);
            let p = add_ped_at(&mut m, 1, 0, 0);
            let wid = m.add_weapon_instance(WeaponInstance::create_instance(
                &weapon(&ctx, WeaponType::Pistol),
                -1,
                &mut counters,
            ));
            m.weapon_mut(wid).base.set_position(5, 0, 0, 128, 128, 0);
            m.add_weapon_to_ground(wid, &anim);
            let mut length = 0.0;
            assert_eq!(
                m.get_path_length_between(p, ObjRef::Weapon(wid), max, &mut length),
                expected,
                "wall {wall_x} max {max}"
            );
            assert_eq!(length, ((1024 * 1024 + 96 * 96) as f64).sqrt());
        }
    }

    #[test]
    fn shift_and_neighbour_adjustments() {
        let mut m = synth_mission(3, 3, 1, |x, y, _| match (x, y) {
            (0, 1) => 0x01,
            (2, 1) => 0x01,
            (1, 2) => 0x04,
            _ => 0,
        });
        assert!(m.set_surfaces());
        let (mut bx, mut by, mut box_, mut boy) = (1, 1, 10, 200);
        assert!(m.try_shift_x(&mut bx, 1, 0, &mut box_, &mut boy, 1, 5, 6, SurfaceType::TYPE01));
        assert_eq!((bx, box_, boy), (2, 5, 6));
        assert!(!m.try_shift_x(&mut bx, 1, 0, &mut box_, &mut boy, 1, 7, 8, SurfaceType::TYPE01));
        assert_eq!((bx, box_, boy), (2, 5, 6));
        let mut by2 = 1;
        assert!(m.try_shift_y(1, &mut by2, 0, &mut box_, &mut boy, 1, 9, 10, SurfaceType::TYPE04));
        assert_eq!((by2, box_, boy), (2, 9, 10));

        // (0, 1) 是 0x01：dx = (200 * 2) / 3 = 133，dy = (10 + 256) - 66 = 200
        let (mut bx, mut box_, mut boy) = (1, 10, 200);
        assert!(m.try_neighbour_adjustments(&mut bx, &mut by, 0, &mut box_, &mut boy));
        assert_eq!((bx, by, box_, boy), (0, 1, 200, 133));
        // 換算後超出格子
        let (mut bx, mut by, mut box_, mut boy) = (1, 1, 200, 10);
        assert!(!m.try_neighbour_adjustments(&mut bx, &mut by, 0, &mut box_, &mut boy));
        assert_eq!((bx, by, box_, boy), (1, 1, 200, 10));
        m.mtsurfaces.fill(0);
        let mut t = TilePoint::default();
        m.finalize_default(&mut TilePoint::with_offset(1, 1, 0, 0, 0, 0), &mut t);
        assert_eq!(t.oz, 0);
    }

    #[test]
    fn tile_solidity() {
        let m = synth_mission(3, 1, 1, |x, _, _| [0x00, 0x01, 0x05][x as usize]);
        let mut m = m;
        assert!(m.set_surfaces());
        assert!(!m.is_tile_solid(0, 0, 0, 0, 0, 0));
        assert!(m.is_tile_solid(1, 0, 0, 0, 0, 127));
        assert!(!m.is_tile_solid(1, 0, 0, 0, 0, 128));
        assert!(m.is_tile_solid(1, 0, 0, 0, 254, 0));
        assert!(!m.is_tile_solid(1, 0, 0, 0, 254, 1));
        assert!(m.is_tile_solid(2, 0, 0, 255, 255, 127));
        // 越界讀成空格
        assert!(!m.is_tile_solid(0, 0, 9, 0, 0, 0));
    }
}
