// SPDX-License-Identifier: GPL-3.0-or-later
//! 引擎每幀提供給翻譯層的唯讀快照（設計文件 9.1 節）。座標都是畫布邏輯像素，選單的 Y 已含 640×480 的映射。

use std::ops::{BitOr, BitOrAssign};

use fs_engine::common::Lang;
use fs_engine::io::keys::KeyCode;

/// 畫布邏輯像素的矩形，`[x, x + w) × [y, y + h)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    pub const fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub const fn contains(&self, p: (i32, i32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }

    /// 中心點，整數除法向零截斷。
    pub const fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    /// 把點夾進矩形內。
    pub fn clamp(&self, p: (i32, i32)) -> (i32, i32) {
        (p.0.clamp(self.x, self.x + self.w.max(1) - 1), p.1.clamp(self.y, self.y + self.h.max(1) - 1))
    }

    /// 點到矩形的距離平方（畫布像素），在矩形內為 0。
    pub fn distance_sq(&self, p: (i32, i32)) -> i64 {
        let (q0, q1) = self.clamp(p);
        let dx = (p.0 - q0) as i64;
        let dy = (p.1 - q1) as i64;
        dx * dx + dy * dy
    }

    /// 點到矩形的歐氏距離（畫布像素），在矩形內為 0。
    pub fn distance(&self, p: (i32, i32)) -> f64 {
        let (q0, q1) = self.clamp(p);
        let dx = (p.0 - q0) as f64;
        let dy = (p.1 - q1) as f64;
        (dx * dx + dy * dy).sqrt()
    }
}

/// 畫面代號。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenId {
    Main,
    Conf,
    Map,
    Brief,
    Select,
    Research,
    Loading,
    Gameplay,
    Debrief,
    LoadSave,
    Fli,
    Logout,
}

/// 可點區的種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZoneKind {
    /// Option、ToggleAction、圖示鈕。
    Button,
    /// ListBox、TeamListBox、存檔格。`pitch` 是行距（畫布像素）。
    List {
        pitch: u8,
        rows: u8,
    },
    TextField,
    /// 選單自行判定的區域，例如領地圖、簡報小地圖。
    Raw,
    /// 可左右滑動翻頁的內文區（簡報內文）。設計文件 9.1 節沒有這一項，本 crate 新增，
    /// 用來標出 9.5 節「簡報內文橫向滑動」的起點範圍。
    PageText,
    /// 戰場與隊伍選擇的幹員格，0 到 3。
    AgentSlot(u8),
    /// `ipa`：0 腎上腺素、1 感知、2 智力。
    IpaBar {
        agent: u8,
        ipa: u8,
    },
    SelectAll,
    /// 0 到 7。
    WeaponCell(u8),
    Minimap,
    MapView,
}

/// 可點區旗標，手寫位元常數。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ZoneFlags(pub u8);

impl ZoneFlags {
    pub const NONE: ZoneFlags = ZoneFlags(0);
    /// 長按送右鍵。
    pub const RIGHT_CLICK: ZoneFlags = ZoneFlags(1);
    /// 長按後拖曳送右鍵拖曳。
    pub const RIGHT_DRAG: ZoneFlags = ZoneFlags(2);
    /// 長按改送 Ctrl 版本。
    pub const CTRL_VARIANT: ZoneFlags = ZoneFlags(4);
    /// 可按住重複。
    pub const REPEAT: ZoneFlags = ZoneFlags(8);
    /// 不做落點容錯。
    pub const NO_SNAP: ZoneFlags = ZoneFlags(16);
    /// 列入情境快捷列代點。
    pub const PROMOTE: ZoneFlags = ZoneFlags(32);
    /// 快捷鈕放副手側。設計文件 9.1 節沒有這一項，本 crate 新增，
    /// 用於 5.2 節隊伍選擇「副手側加全員套用切換鈕」。
    pub const OFF_HAND: ZoneFlags = ZoneFlags(64);

    pub const fn contains(self, other: ZoneFlags) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn intersects(self, other: ZoneFlags) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for ZoneFlags {
    type Output = ZoneFlags;
    fn bitor(self, rhs: ZoneFlags) -> ZoneFlags {
        ZoneFlags(self.0 | rhs.0)
    }
}

impl BitOrAssign for ZoneFlags {
    fn bitor_assign(&mut self, rhs: ZoneFlags) {
        self.0 |= rhs.0;
    }
}

/// 一個可點區。
#[derive(Debug, Clone, PartialEq)]
pub struct TouchZone {
    pub id: u32,
    pub rect: Rect,
    pub kind: ZoneKind,
    pub flags: ZoneFlags,
    /// 代點快捷鈕的名稱。
    pub label: Option<String>,
}

/// 本畫面的熱鍵。`zone` 指向同一個項目的可點區。
#[derive(Debug, Clone, PartialEq)]
pub struct HotKey {
    pub key: KeyCode,
    pub zone: Option<u32>,
    pub label: String,
    /// 只看 `CTRL_VARIANT`、`REPEAT`、`OFF_HAND`。
    pub flags: ZoneFlags,
}

/// 文字欄位焦點。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextCapture {
    pub text: String,
    /// 欄位上限，以 UTF-8 位元組計（存檔欄位固定長度）。0 表示不限。
    pub max_bytes: u16,
    pub title: String,
}

/// 目標種類。同距離時的吸附順序是宣告順序（路人、車輛、武器），與引擎的判定順序一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TargetKind {
    Ped,
    Vehicle,
    Weapon,
}

/// 可點目標的命中框，已換成畫布座標。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub rect: Rect,
    pub kind: TargetKind,
}

/// 戰場狀態。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BattleSnapshot {
    /// 位元 0 到 3。
    pub selected: u8,
    pub alive: u8,
    pub paused: bool,
    /// 任務完成或失敗，等待 Space。
    pub ended: bool,
    pub targets: Vec<Target>,
}

/// 引擎每幀提供的唯讀快照。
#[derive(Debug, Clone, PartialEq)]
pub struct TouchSnapshot {
    pub screen: ScreenId,
    pub canvas: (u16, u16),
    /// 順序即優先順序：區域重疊時取前面的。
    pub zones: Vec<TouchZone>,
    pub hotkeys: Vec<HotKey>,
    pub text_capture: Option<TextCapture>,
    pub battle: Option<BattleSnapshot>,
    /// 有比十個存檔格都新的自動存檔可接續（只在主選單、程式啟動後尚未讀檔或開始新局時為真）。
    /// 翻譯層在主選單第一次出現時詢問，確認送 `EngineInput::App` 的 `RESUME_AUTO_SAVE`。設計文件 8.3 節。
    pub resume_offer: bool,
    /// 遊戲語言，決定覆蓋層自己的文字（[`crate::text`]）。`new` 預設繁體中文，game 層的快照填入
    /// `AppContext::curr_language`。
    pub lang: Lang,
}

impl TouchSnapshot {
    /// 空快照，供測試與初始化。
    pub fn new(screen: ScreenId, canvas: (u16, u16)) -> TouchSnapshot {
        TouchSnapshot {
            screen,
            canvas,
            zones: Vec::new(),
            hotkeys: Vec::new(),
            text_capture: None,
            battle: None,
            resume_offer: false,
            lang: Lang::ChineseTc,
        }
    }

    pub fn zone(&self, id: u32) -> Option<&TouchZone> {
        self.zones.iter().find(|z| z.id == id)
    }

    /// 第一個種類相符的區域。
    pub fn zone_of_kind(&self, kind: ZoneKind) -> Option<&TouchZone> {
        self.zones.iter().find(|z| z.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_geometry() {
        let r = Rect::new(10, 20, 30, 40);
        assert!(r.contains((10, 20)));
        assert!(r.contains((39, 59)));
        assert!(!r.contains((40, 20)));
        assert_eq!(r.center(), (25, 40));
        assert_eq!(r.clamp((0, 100)), (10, 59));
        assert_eq!(r.distance((7, 16)), 5.0);
        assert_eq!(r.distance((15, 25)), 0.0);
    }

    #[test]
    fn flags_ops() {
        let f = ZoneFlags::REPEAT | ZoneFlags::CTRL_VARIANT;
        assert!(f.contains(ZoneFlags::REPEAT));
        assert!(!f.contains(ZoneFlags::REPEAT | ZoneFlags::NO_SNAP));
        assert!(f.intersects(ZoneFlags::NO_SNAP | ZoneFlags::CTRL_VARIANT));
        assert_eq!(f.0, 12);
        assert!(TargetKind::Ped < TargetKind::Vehicle && TargetKind::Vehicle < TargetKind::Weapon);
    }
}
