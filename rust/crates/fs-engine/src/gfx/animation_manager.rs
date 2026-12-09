// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/animationmanager.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/animationmanager.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 動畫由數個影格（[`GameSpriteFrame`]）組成，影格由數個元素（[`GameSpriteFrameElement`]）組成，元素是一個 sprite
//! 加上位移與翻轉。三張表由 [`AnimationLoader`](crate::gfx::animation_loader::AnimationLoader) 填入，
//! 遊戲 sprite（`hspr-0`）的圖集由本管理器持有。
//!
//! C++ 的 `AnimationManager` 是單例（`g_AnimMgr`、`g_SpriteMgr`）。Rust 版是一般結構，由 game 層持有，
//! 以參照傳給 kernel 的繪圖函式與 [`AnimationPlayer`](crate::gfx::animation_player::AnimationPlayer)。
//!
//! 與 C++ 的差異：
//! - 動畫或影格編號超出範圍時，C++ 只有 `assert`（Release 讀陣列外）。Rust 在 debug 建置同樣 `debug_assert!`，
//!   Release 記錄錯誤並安全退回（`draw_frame` 回傳 `false`，其餘回傳 0）。
//! - `last_frame`、`get_frame_from_frame_indx` 沿著 `nextFrame` 走到目標為止。資料若沒有走回目標，C++ 是無窮迴圈；
//!   Rust 走滿影格總數就放棄並記錄錯誤。

use crate::common::{InitializationFailed, Palette, Point2D};
use crate::gfx::canvas::Canvas;
use crate::gfx::palette::empty_palette;
use crate::gfx::sprite_manager::SpriteManager;
use fs_utils::io::file::FilePaths;

/// 動畫的一個影格，對應 C++ `GameSpriteFrame`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameSpriteFrame {
    /// 組成影格的第一個元素。
    pub first_element: usize,
    /// 影格寬度。
    pub width: i32,
    /// 影格高度。
    pub height: i32,
    /// 動畫第一個影格為 0x0100。
    pub flags: i32,
    /// 動畫中下一個影格的索引，最後一個影格指回第一個。
    pub next_frame: usize,
}

/// 影格的一個元素，對應 C++ `GameSpriteFrameElement`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GameSpriteFrameElement {
    /// 元素是一個 sprite 編號。
    pub sprite: i32,
    /// 繪製時的水平位移。
    pub off_x: i32,
    /// 繪製時的垂直位移。
    pub off_y: i32,
    /// 為真時繪製時水平翻轉。
    pub flipped: bool,
    /// 下一個元素的索引，0 表示最後一個。
    pub next_element: usize,
}

/// 保存從檔案讀入的全部動畫，對應 C++ `AnimationManager`。
pub struct AnimationManager {
    sprites_manager: SpriteManager,
    /// 每個動畫編號一筆，值是該動畫第一個影格在 `frames` 中的索引。
    first_frame_per_anim: Vec<u16>,
    frames: Vec<GameSpriteFrame>,
    elements: Vec<GameSpriteFrameElement>,
}

impl Default for AnimationManager {
    fn default() -> Self {
        AnimationManager::new()
    }
}

impl AnimationManager {
    /// 動畫 sprite 集貼圖的邊長。
    pub const ANIM_SPRITES_TEXTURE_WIDTH: usize = 1024;

    pub fn new() -> AnimationManager {
        AnimationManager {
            sprites_manager: SpriteManager::new(false, Self::ANIM_SPRITES_TEXTURE_WIDTH),
            first_frame_per_anim: Vec::new(),
            frames: Vec::new(),
            elements: Vec::new(),
        }
    }

    /// 載入遊戲 sprite（`hspr-0`，若尚未載入），並檢查三張表的一致性。
    ///
    /// 讀檔失敗、或有索引指到範圍外時回傳 `InitializationFailed`。
    pub fn check_load_is_ok(&mut self, paths: &FilePaths) -> Result<(), InitializationFailed> {
        if !self.sprites_manager.loaded() {
            log::debug!(target: "AnimationManager", "Loading game sprites ...");
            let empty = empty_palette();
            self.sprites_manager.load_sprites(paths, "hspr-0.tab", "hspr-0.dat", &empty)?;
        }
        self.check_tables()
    }

    /// 只檢查三張表的一致性，不載入 sprite。
    pub fn check_tables(&self) -> Result<(), InitializationFailed> {
        // 檢查資源是否一致
        for element in &self.elements {
            if element.next_element >= self.elements.len() {
                return Err(InitializationFailed(
                    "GameSpriteFrameElement references an element out of limits".to_string(),
                ));
            }
        }

        for frame in &self.frames {
            if frame.next_frame >= self.frames.len() {
                return Err(InitializationFailed("GameSpriteFrame references a frame out of limits".to_string()));
            }

            if frame.first_element >= self.elements.len() {
                return Err(InitializationFailed("GameSpriteFrame references an element out of limits".to_string()));
            }
        }

        for &index in &self.first_frame_per_anim {
            if index as usize >= self.frames.len() {
                return Err(InitializationFailed("Animation references a frame out of limits".to_string()));
            }
        }

        log::debug!(target: "AnimationManager", "loaded {} frame elements", self.elements.len());
        log::debug!(target: "AnimationManager", "loaded {} frames", self.frames.len());
        log::debug!(target: "AnimationManager", "index contains {} animations", self.first_frame_per_anim.len());
        Ok(())
    }

    /// 新增一個元素。
    pub fn add_frame_element(&mut self, element: GameSpriteFrameElement) {
        self.elements.push(element);
    }

    /// 新增一個影格。要先加完所有元素。
    pub fn add_frame(&mut self, frame: GameSpriteFrame) {
        debug_assert!(frame.first_element < self.elements.len());
        self.frames.push(frame);
    }

    /// 新增一個指向某影格的動畫。
    pub fn add_frames_animation(&mut self, first_frame_index: u16) {
        debug_assert!((first_frame_index as usize) < self.frames.len());
        self.first_frame_per_anim.push(first_frame_index);
    }

    /// 設定關卡使用的調色盤，重建 sprite 貼圖。
    pub fn set_palette(&mut self, mission_palette: &Palette) -> bool {
        self.sprites_manager.set_palette(mission_palette)
    }

    /// 已載入的動畫數。
    pub fn get_num_anims(&self) -> usize {
        self.first_frame_per_anim.len()
    }

    /// 動畫表：每個動畫第一個影格的索引。
    pub fn first_frame_per_anim(&self) -> &[u16] {
        &self.first_frame_per_anim
    }

    /// 影格表。
    pub fn frames(&self) -> &[GameSpriteFrame] {
        &self.frames
    }

    /// 元素表。
    pub fn elements(&self) -> &[GameSpriteFrameElement] {
        &self.elements
    }

    /// 持有遊戲 sprite 圖集的管理器（C++ 的 `spritesManager_`，被 `g_SpriteMgr` 巨集間接取用）。
    pub fn sprites_manager(&self) -> &SpriteManager {
        &self.sprites_manager
    }

    pub fn sprites_manager_mut(&mut self) -> &mut SpriteManager {
        &mut self.sprites_manager
    }

    /// 畫單一 sprite，不經動畫。
    pub fn draw_sprite(&self, canvas: &mut Canvas, sprite_id: i32, screen_pos: &Point2D) {
        self.sprites_manager.draw_sprite(canvas, sprite_id, screen_pos.x, screen_pos.y, false, false);
    }

    /// 動畫 `anim_id` 的第一個影格索引。編號無效時記錄錯誤並回傳 `None`。
    fn first_frame_of(&self, anim_id: u16) -> Option<usize> {
        debug_assert!((anim_id as usize) < self.first_frame_per_anim.len());
        match self.first_frame_per_anim.get(anim_id as usize) {
            Some(&f) if (f as usize) < self.frames.len() => Some(f as usize),
            _ => {
                log::error!(target: "AnimationManager", "animation {anim_id} is out of bound");
                None
            }
        }
    }

    /// 沿 `nextFrame` 走 `frame_id` 步。
    fn frame_after(&self, first: usize, frame_id: i32) -> Option<usize> {
        let mut f = first;
        let mut n = frame_id;
        while n > 0 {
            f = self.frames.get(f)?.next_frame;
            n -= 1;
        }
        (f < self.frames.len()).then_some(f)
    }

    /// 畫動畫 `anim_id` 的第 `frame_id` 個影格，回傳該影格是不是動畫的最後一個影格。
    pub fn draw_frame(&self, canvas: &mut Canvas, anim_id: u16, frame_id: i32, screen_pos: &Point2D) -> bool {
        let Some(first) = self.first_frame_of(anim_id) else { return false };
        let Some(fi) = self.frame_after(first, frame_id) else {
            log::error!(target: "AnimationManager", "frame {frame_id} of animation {anim_id} is out of bound");
            return false;
        };
        let f = &self.frames[fi];

        let mut ei = f.first_element;
        loop {
            let Some(e) = self.elements.get(ei) else {
                log::error!(target: "AnimationManager", "element {ei} is out of bound");
                break;
            };
            self.sprites_manager.draw_sprite(
                canvas,
                e.sprite,
                screen_pos.x + e.off_x,
                screen_pos.y + e.off_y,
                e.flipped,
                false,
            );
            if e.next_element == 0 {
                break;
            }
            ei = e.next_element;
        }

        f.next_frame == self.first_frame_per_anim[anim_id as usize] as usize
    }

    /// `frame_id` 是不是動畫 `anim_id` 的最後一個影格。
    pub fn is_last_frame(&self, anim_id: u16, frame_id: i32) -> bool {
        let Some(first) = self.first_frame_of(anim_id) else { return false };
        match self.frame_after(first, frame_id) {
            Some(fi) => self.frames[fi].next_frame == first,
            None => false,
        }
    }

    /// 動畫 `anim_id` 最後一個影格的序號（從 0 起算）。C++ 以 `uint8_t` 計數，超過 255 時繞回。
    pub fn last_frame(&self, anim_id: u16) -> u8 {
        let Some(first) = self.first_frame_of(anim_id) else { return 0 };
        let mut frame_id: u8 = 0;
        let mut f = first;
        // 沿 nextFrame 走回起點。走過影格總數仍未回到起點代表資料壞了。
        for _ in 0..=self.frames.len() {
            if self.frames[f].next_frame == first {
                return frame_id;
            }
            f = self.frames[f].next_frame;
            frame_id = frame_id.wrapping_add(1);
            if f >= self.frames.len() {
                break;
            }
        }
        log::error!(target: "AnimationManager", "animation {anim_id} never loops back to its first frame");
        frame_id
    }

    /// 由影格索引求它在所屬動畫中的序號。
    ///
    /// 先找到動畫的起始影格（`flags == 0x0100`），再從那裡數到下一個影格是 `frame_indx` 為止。
    pub fn get_frame_from_frame_indx(&self, frame_indx: u16) -> i32 {
        let n = self.frames.len();
        if frame_indx as usize >= n {
            debug_assert!((frame_indx as usize) < n);
            log::error!(target: "AnimationManager", "frame {frame_indx} is out of bound");
            return 0;
        }
        let mut frame_id = 0;
        let mut f = frame_indx as usize;
        let mut steps = 0usize;
        loop {
            f = self.frames[f].next_frame;
            if f >= n || steps > n {
                log::error!(target: "AnimationManager", "no animation start found after frame {frame_indx}");
                return 0;
            }
            steps += 1;
            if self.frames[f].flags == 0x0100 {
                break;
            }
        }

        steps = 0;
        loop {
            f = self.frames[f].next_frame;
            if f >= n || steps > n {
                log::error!(target: "AnimationManager", "frame {frame_indx} not found in its animation");
                return 0;
            }
            steps += 1;
            if self.frames[f].next_frame == frame_indx as usize {
                return frame_id;
            }
            frame_id += 1;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::common::Color;
    use crate::gfx::testutil::{SyntheticSprites, test_palette};

    /// 與 C++ `animationplayertest.cpp` 的 `initAnimationManager` 相同的影格表。
    pub(crate) fn init_animation_manager(mgr: &mut AnimationManager) {
        let add_element = |m: &mut AnimationManager, sprite, next| {
            m.add_frame_element(GameSpriteFrameElement { sprite, next_element: next, ..Default::default() });
        };
        let add_frame = |m: &mut AnimationManager, first: bool, next: usize| {
            m.add_frame(GameSpriteFrame {
                flags: if first { 0x0100 } else { 0 },
                first_element: 0,
                next_frame: next,
                ..Default::default()
            });
        };
        add_element(mgr, 0, 0);
        add_frame(mgr, true, 0); // 第一個影格指向自己
        add_frame(mgr, true, 2); // 影格 1 → 動畫 1
        add_frame(mgr, false, 3); // 影格 2
        add_frame(mgr, false, 1); // 影格 3
        add_frame(mgr, true, 5); // 影格 4 → 動畫 2
        add_frame(mgr, false, 4); // 影格 5
        add_frame(mgr, true, 7); // 影格 6 → 動畫 3
        add_frame(mgr, false, 6); // 影格 7
        add_frame(mgr, true, 9); // 影格 8 → 動畫 4
        add_frame(mgr, false, 10); // 影格 9
        add_frame(mgr, false, 8); // 影格 10
        add_frame(mgr, true, 12); // 影格 11 → 動畫 5
        add_frame(mgr, false, 13); // 影格 12
        add_frame(mgr, false, 11); // 影格 13
        for first in [0u16, 1, 4, 6, 8, 11] {
            mgr.add_frames_animation(first);
        }
    }

    #[test]
    fn last_frame_walk() {
        let mut m = AnimationManager::new();
        init_animation_manager(&mut m);
        assert_eq!(m.get_num_anims(), 6);
        assert_eq!(m.last_frame(0), 0); // 自己指向自己
        assert_eq!(m.last_frame(1), 2); // 影格 1 → 2 → 3 → 回 1
        assert_eq!(m.last_frame(2), 1);
        assert_eq!(m.last_frame(4), 2);
        assert!(m.is_last_frame(1, 2));
        assert!(!m.is_last_frame(1, 1));
        assert!(m.is_last_frame(0, 0));
        assert!(m.is_last_frame(2, 1));
        assert!(!m.is_last_frame(2, 0));
    }

    #[test]
    fn frame_from_frame_index() {
        let mut m = AnimationManager::new();
        init_animation_manager(&mut m);
        // 影格 1 → 2 → 3 → 1。從 1 往後找 flags=0x0100 的影格：下一個就是 2？2 的 flags 為 0，
        // 3 為 0，回到 1（0x0100），停下。再數到下一個影格等於 1 為止：1→2（2.next=3≠1）, →3（3.next=1）。
        // 3 的序號是 frameId=1（2 是 0）。
        assert_eq!(m.get_frame_from_frame_indx(1), 1);
        // 影格 3 → 序號：從 3 往後第一個起始影格是 1；從 1 走：f=2（next=3==3）→ 回傳 0。
        assert_eq!(m.get_frame_from_frame_indx(3), 0);
        // 影格 2：從 2 往後第一個起始影格是 1（2→3→1）；從 1 走：f=2（next=3≠2）id=1；f=3（next=1≠2）id=2；
        // f=1（next=2==2）→ 回傳 2。
        assert_eq!(m.get_frame_from_frame_indx(2), 2);
    }

    #[test]
    fn corrupt_tables_do_not_hang() {
        let mut m = AnimationManager::new();
        m.add_frame_element(GameSpriteFrameElement::default());
        // 兩個影格互相指向，但都不是起始影格，也不指回動畫第一個影格 0。
        m.add_frame(GameSpriteFrame { next_frame: 1, ..Default::default() });
        m.add_frame(GameSpriteFrame { next_frame: 1, ..Default::default() });
        m.add_frames_animation(0);
        assert_eq!(m.last_frame(0), m.last_frame(0)); // 能返回
        assert_eq!(m.get_frame_from_frame_indx(0), 0);
    }

    #[test]
    fn check_tables_catches_bad_indexes() {
        let mut m = AnimationManager::new();
        init_animation_manager(&mut m);
        assert!(m.check_tables().is_ok());

        let mut bad = AnimationManager::new();
        bad.add_frame_element(GameSpriteFrameElement { next_element: 5, ..Default::default() });
        assert!(bad.check_tables().is_err());

        let mut bad = AnimationManager::new();
        bad.add_frame_element(GameSpriteFrameElement::default());
        bad.frames.push(GameSpriteFrame { next_frame: 3, ..Default::default() });
        assert!(bad.check_tables().is_err());

        let mut bad = AnimationManager::new();
        bad.add_frame_element(GameSpriteFrameElement::default());
        bad.frames.push(GameSpriteFrame { first_element: 4, ..Default::default() });
        assert!(bad.check_tables().is_err());

        let mut bad = AnimationManager::new();
        bad.first_frame_per_anim.push(2);
        assert!(bad.check_tables().is_err());
    }

    /// 兩個 sprite：0 為 1×1 索引 1，1 為 1×1 索引 2。
    fn manager_with_sprites() -> AnimationManager {
        let mut syn = SyntheticSprites::default();
        syn.push_raw(1, 1, &[1], false);
        syn.push_raw(1, 1, &[2], false);
        let mut m = AnimationManager::new();
        let mut pal = test_palette();
        pal[1] = Color::rgb(255, 0, 0);
        pal[2] = Color::rgb(0, 255, 0);
        assert!(m.sprites_manager_mut().load_sprites_from_data(&syn.tab, &syn.dat, &pal));
        m
    }

    #[test]
    fn draw_frame_draws_all_elements_with_offsets_and_flip() {
        let mut m = manager_with_sprites();
        // 元素 0：sprite 0，位移 (1, 0)，下一個是元素 1；元素 1：sprite 1，位移 (0, 2)，最後一個（next=0）。
        m.add_frame_element(GameSpriteFrameElement { sprite: 0, off_x: 1, off_y: 0, flipped: false, next_element: 1 });
        m.add_frame_element(GameSpriteFrameElement { sprite: 1, off_x: 0, off_y: 2, flipped: true, next_element: 0 });
        m.add_frame(GameSpriteFrame { first_element: 0, next_frame: 1, flags: 0x0100, ..Default::default() });
        m.add_frame(GameSpriteFrame { first_element: 1, next_frame: 0, ..Default::default() });
        m.add_frames_animation(0);

        let mut c = Canvas::new(8, 8);
        let last = m.draw_frame(&mut c, 0, 0, &Point2D::new(3, 3));
        assert!(!last);
        assert_eq!(c.get(4, 3), Some(Color::rgb(255, 0, 0)));
        assert_eq!(c.get(3, 5), Some(Color::rgb(0, 255, 0)));

        let mut c = Canvas::new(8, 8);
        let last = m.draw_frame(&mut c, 0, 1, &Point2D::new(0, 0));
        assert!(last, "第 2 個影格的 next 指回第一個影格");
        assert_eq!(c.get(0, 2), Some(Color::rgb(0, 255, 0)));
        assert_eq!(c.get(1, 0), Some(Color::TRANSPARENT));

        // 單一 sprite
        let mut c = Canvas::new(4, 4);
        m.draw_sprite(&mut c, 1, &Point2D::new(2, 2));
        assert_eq!(c.get(2, 2), Some(Color::rgb(0, 255, 0)));
    }

    #[test]
    fn draw_frame_walks_long_frame_counts() {
        // 影格 0 指向自己，走很多步也不會離開範圍。
        let mut m = manager_with_sprites();
        m.add_frame_element(GameSpriteFrameElement::default());
        m.add_frame(GameSpriteFrame { next_frame: 0, ..Default::default() });
        m.add_frames_animation(0);
        let mut c = Canvas::new(4, 4);
        assert!(m.draw_frame(&mut c, 0, 100, &Point2D::new(0, 0)));
    }
}
