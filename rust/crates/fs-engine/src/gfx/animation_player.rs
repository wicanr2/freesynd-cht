// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/gfx/animationplayer.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/gfx/animationplayer.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 一個物件持有的動畫播放器：登記該物件用得到的動畫（[`MapObjectAnimation`]），播放目前的動畫並依經過的時間換影格。
//!
//! 與 C++ 的差異：
//! - C++ 用單例 `g_AnimMgr`；Rust 版 [`AnimationPlayer::play`] 與 [`AnimationPlayer::draw`] 多一個 `&AnimationManager` 參數。
//! - C++ 的 `loadAnimation` 是虛擬函式，子類別可以在基底載入後改動目前的動畫（測試裡的子類別就這樣做）。
//!   Rust 版以 [`AnimationPlayer::play_with`] 的 `post_load` 回呼代替：它在載入目前動畫、套用 `newMaxPlayTime` 之後呼叫。
//!   [`AnimationPlayer::play`] 等於不做任何改動的 `play_with`。
//! - C++ 的預設引數（`startFrame = 0`、`newMaxPlayTime = 0`、`mode = Single`、`framePerSec = 8`、`maxPlayTime = 0`）
//!   Rust 版沒有，呼叫端明確傳入。
//! - `handle_tick` 遇到 `framePerSec` 為 0（`reset()` 之後、尚未 `play` 的狀態，且 `isPlaying` 為真時才可能）
//!   時記錄錯誤並回傳 `false`；C++ 會整數除以 0。

use crate::common::Point2D;
use crate::gfx::animation_manager::AnimationManager;
use crate::gfx::canvas::Canvas;
use fs_utils::misc::timer::Timer;

/// 動畫結束時怎麼處理，對應 C++ `AnimationMode`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnimationMode {
    /// 播到最後一個影格就結束。
    #[default]
    Single,
    /// 回到第一個影格循環。
    Loop,
}

/// 描述怎麼播一個動畫，對應 C++ `MapObjectAnimation`。
///
/// 指向 [`AnimationManager`] 內的一個動畫；子類別可以在動畫隨屬性（方向、武器）改變時調整它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MapObjectAnimation {
    /// 動畫在 `AnimationManager` 中的編號。
    pub frames_animation: u16,
    /// 動畫速度（每秒幾個影格）。
    pub frame_per_sec: u8,
    /// 播放方式。
    pub mode: AnimationMode,
    /// 非 0 時是動畫最多播放的毫秒數，不論播放方式。
    pub max_play_time: u32,
}

/// 動畫播放器，對應 C++ `AnimationPlayer`。
#[derive(Debug, Clone)]
pub struct AnimationPlayer {
    /// 登記的動畫。
    animations: Vec<MapObjectAnimation>,
    /// 動畫是否要更新。
    is_playing: bool,
    /// 目前動畫的編號。
    current_animation_id: u16,
    /// 目前正在播的動畫。
    current_animation: MapObjectAnimation,
    /// 目前的影格序號（從 0 累加，不是編號）。
    frame: u8,
    /// 最後一個影格的序號。
    last_frame: u8,
    /// 上一次迭代沒用完的時間。
    elapsed_carry: u32,
    /// `max_play_time` 非 0 時，累計動畫已播放的時間，到達上限就停止。
    spent_time: Timer,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        AnimationPlayer::new()
    }
}

impl AnimationPlayer {
    pub fn new() -> AnimationPlayer {
        let mut p = AnimationPlayer {
            animations: Vec::new(),
            is_playing: false,
            current_animation_id: 0,
            current_animation: MapObjectAnimation::default(),
            frame: 0,
            last_frame: 0,
            elapsed_carry: 0,
            spent_time: Timer::new(0),
        };
        p.reset();
        p
    }

    /// 登記一個動畫，回傳它在清單中的位置。
    pub fn add_animation(&mut self, animation: MapObjectAnimation) -> u16 {
        debug_assert!(animation.frame_per_sec != 0);

        self.animations.push(animation);
        (self.animations.len() - 1) as u16
    }

    /// 由參數組出動畫並登記，回傳它在清單中的位置。
    pub fn add_animation_with(
        &mut self,
        frames_animation: u16,
        mode: AnimationMode,
        frame_per_sec: u8,
        max_play_time: u32,
    ) -> u16 {
        self.add_animation(MapObjectAnimation { frames_animation, frame_per_sec, mode, max_play_time })
    }

    /// 已登記的動畫數。
    pub fn num_animations(&self) -> usize {
        self.animations.len()
    }

    /// 播放已登記的動畫，從 `start_frame` 開始。`new_max_play_time` 非 0 時蓋過動畫預設的 `max_play_time`。
    /// 找到該編號的動畫時回傳 `true`；否則重設播放器並回傳 `false`。
    pub fn play(
        &mut self,
        anim_mgr: &AnimationManager,
        map_object_animation_id: u16,
        start_frame: u8,
        new_max_play_time: u32,
    ) -> bool {
        self.play_with(anim_mgr, map_object_animation_id, start_frame, new_max_play_time, |_, _| {})
    }

    /// 同 [`play`](Self::play)，並在載入目前動畫後呼叫 `post_load(動畫編號, 目前動畫)`，讓呼叫端改動它。
    /// 對應 C++ 子類別覆寫 `loadAnimation`。
    pub fn play_with<F>(
        &mut self,
        anim_mgr: &AnimationManager,
        map_object_animation_id: u16,
        start_frame: u8,
        new_max_play_time: u32,
        post_load: F,
    ) -> bool
    where
        F: FnOnce(u16, &mut MapObjectAnimation),
    {
        if (map_object_animation_id as usize) < self.animations.len() {
            self.load_animation(map_object_animation_id, new_max_play_time);
            post_load(map_object_animation_id, &mut self.current_animation);
            self.current_animation_id = map_object_animation_id;
            self.frame = start_frame;
            self.last_frame = anim_mgr.last_frame(self.current_animation.frames_animation);
            self.is_playing = true;
            self.elapsed_carry = 0;
            if self.current_animation.max_play_time != 0 {
                self.spent_time.reset_with_max(self.current_animation.max_play_time);
            }
            true
        } else {
            // 退回預設動畫
            self.reset();
            false
        }
    }

    /// 載入要播的動畫。
    fn load_animation(&mut self, map_object_animation_id: u16, new_max_play_time: u32) {
        self.current_animation = self.animations[map_object_animation_id as usize];
        if new_max_play_time != 0 {
            // 執行時可以蓋過 max_play_time，讓這個值可以隨機。
            self.current_animation.max_play_time = new_max_play_time;
        }
    }

    /// 更新動畫。`elapsed` 是距上次執行經過的毫秒數。目前動畫播完時回傳 `true`。
    pub fn handle_tick(&mut self, elapsed: u32) -> bool {
        if self.is_playing {
            let max_time_reached =
                if self.current_animation.max_play_time != 0 { self.spent_time.update(elapsed) } else { false };
            if self.current_animation.frame_per_sec == 0 {
                log::error!(target: "AnimationPlayer", "framePerSec is 0 while an animation is playing");
                return false;
            }
            // 顯示一個影格需要的毫秒數
            let frame_tics = 1000 / self.current_animation.frame_per_sec as u32;
            // 加上上次剩下的時間，得到總經過時間
            let total_elapsed = elapsed.wrapping_add(self.elapsed_carry);
            // 新的 elapsed_carry 保存距下一個影格還剩的時間
            self.elapsed_carry = total_elapsed % frame_tics;

            // 依 total_elapsed 含有幾個 frame_tics 算出新影格：把影格數加到目前的影格序號上
            self.frame = self.frame.wrapping_add((total_elapsed / frame_tics) as u8);

            // 檢查是否到動畫結尾
            if self.frame > self.last_frame {
                if self.current_animation.mode == AnimationMode::Single {
                    self.frame = self.last_frame;
                    if self.current_animation.max_play_time == 0 {
                        self.is_playing = false;
                        return true;
                    }
                } else if self.current_animation.mode == AnimationMode::Loop {
                    // 循環播放
                    self.frame %= self.last_frame.wrapping_add(1);
                }
            }

            if max_time_reached {
                self.is_playing = false;
                return true;
            }
        }
        // 動畫還沒結束
        false
    }

    /// 目前的動畫是不是 `map_object_animation_id`。
    pub fn is_current_animation(&self, map_object_animation_id: u16) -> bool {
        map_object_animation_id == self.current_animation_id
    }

    pub fn current_animation_id(&self) -> u16 {
        self.current_animation_id
    }

    /// 目前正在播的動畫描述。
    pub fn current_animation(&self) -> &MapObjectAnimation {
        &self.current_animation
    }

    /// 目前是否在播放。
    pub fn is_playing(&self) -> bool {
        self.is_playing
    }

    /// 目前的影格序號。
    pub fn frame(&self) -> u8 {
        self.frame
    }

    /// 在 `screen_pos` 畫目前動畫的目前影格。`anim_offset` 加在目前動畫編號上，得到要畫的動畫。
    pub fn draw(&self, canvas: &mut Canvas, anim_mgr: &AnimationManager, screen_pos: &Point2D, anim_offset: u16) {
        anim_mgr.draw_frame(
            canvas,
            self.current_animation.frames_animation.wrapping_add(anim_offset),
            self.frame as i32,
            screen_pos,
        );
    }

    /// 保留目前載入的動畫，但回到第一個影格並停止播放。
    pub fn reset_animation(&mut self) {
        self.last_frame = 0;
        self.frame = 0;
        self.elapsed_carry = 0;
        self.is_playing = false;
    }

    /// 重設播放器。
    fn reset(&mut self) {
        self.reset_animation();
        self.current_animation_id = 0;
        self.current_animation.frames_animation = 0;
        self.current_animation.mode = AnimationMode::Single;
        self.current_animation.max_play_time = 0;
        self.current_animation.frame_per_sec = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::animation_manager::tests::init_animation_manager;

    /// 對應 C++ `TestAnimationPlayer`：`animation2` 載入後把 `framesAnimation` 加 1。
    struct Fixture {
        player: AnimationPlayer,
        mgr: AnimationManager,
        animation1: u16,
        animation2: u16,
        animation3: u16,
        animation4: u16,
    }

    impl Fixture {
        fn new() -> Fixture {
            let mut mgr = AnimationManager::new();
            init_animation_manager(&mut mgr);
            let mut player = AnimationPlayer::new();
            let animation1 = player.add_animation_with(1, AnimationMode::Single, 3, 0);
            let animation2 = player.add_animation(MapObjectAnimation {
                frames_animation: 4,
                frame_per_sec: 3,
                mode: AnimationMode::Single,
                // 播放 1500ms
                max_play_time: 1500,
            });
            let animation3 = player.add_animation(MapObjectAnimation {
                frames_animation: 3,
                frame_per_sec: 5,
                mode: AnimationMode::Loop,
                max_play_time: 0,
            });
            let animation4 = player.add_animation(MapObjectAnimation {
                frames_animation: 2,
                frame_per_sec: 5,
                mode: AnimationMode::Loop,
                max_play_time: 500,
            });
            Fixture { player, mgr, animation1, animation2, animation3, animation4 }
        }

        fn play(&mut self, id: u16, start_frame: u8) -> bool {
            let a2 = self.animation2;
            self.player.play_with(&self.mgr, id, start_frame, 0, move |id, anim| {
                if id == a2 {
                    anim.frames_animation += 1;
                }
            })
        }
    }

    #[test]
    fn should_play_single_animation_from_given_frame() {
        let mut f = Fixture::new();
        assert_eq!(f.player.num_animations(), 4);
        f.play(f.animation1, 1);
        // 動畫 1 有 3 個影格
        assert_eq!(f.player.current_animation().frames_animation, 1);
        assert_eq!(f.player.frame(), 1);
        assert!(f.player.is_current_animation(f.animation1));

        assert!(!f.player.handle_tick(400));
        assert_eq!(f.player.frame(), 2);
        // 最後一個影格：動畫結束
        assert!(f.player.handle_tick(400));
        assert!(!f.player.is_playing());
        assert_eq!(f.player.frame(), 2);
    }

    #[test]
    fn should_play_single_with_time() {
        let mut f = Fixture::new();
        f.play(f.animation2, 0);
        // 動畫 2 有 3 個影格，framesAnimation 是 5，因為 loadAnimation 加了 1
        assert_eq!(f.player.current_animation().frames_animation, 5);
        assert_eq!(f.player.frame(), 0);
        assert!(f.player.is_current_animation(f.animation2));

        // 時間不夠換影格：影格 1 在 333ms 到
        assert!(!f.player.handle_tick(200)); // 累計 200ms
        assert_eq!(f.player.frame(), 0);

        // 換到影格 1
        assert!(!f.player.handle_tick(200)); // 累計 400ms
        assert_eq!(f.player.frame(), 1);

        // 換到影格 2：影格 2 在 666ms 到
        assert!(!f.player.handle_tick(400)); // 累計 800ms
        assert_eq!(f.player.frame(), 2);

        // 過了最後一個影格（999ms）但還沒到 maxPlayTime（1500ms）
        assert!(!f.player.handle_tick(400)); // 累計 1200ms
        assert!(f.player.is_playing());
        assert_eq!(f.player.frame(), 2);

        // 超過最大時間：結束
        assert!(f.player.handle_tick(400)); // 累計 1600ms
        assert!(!f.player.is_playing());
        assert_eq!(f.player.frame(), 2);
    }

    #[test]
    fn should_play_loop_animation() {
        let mut f = Fixture::new();
        f.play(f.animation3, 0);
        // 動畫 3 有 2 個影格
        assert_eq!(f.player.current_animation().frames_animation, 3);
        assert_eq!(f.player.frame(), 0);

        assert!(!f.player.handle_tick(210));
        assert_eq!(f.player.frame(), 1);

        assert!(!f.player.handle_tick(200));
        assert_eq!(f.player.frame(), 0);

        assert!(!f.player.handle_tick(300));
        assert_eq!(f.player.frame(), 1);
    }

    #[test]
    fn should_play_loop_animation_with_time() {
        let mut f = Fixture::new();
        f.play(f.animation4, 0);
        // 動畫 4 有 2 個影格
        assert_eq!(f.player.current_animation().frames_animation, 2);

        assert!(!f.player.handle_tick(210));
        assert_eq!(f.player.frame(), 1);

        assert!(!f.player.handle_tick(200));
        assert_eq!(f.player.frame(), 0);

        // 超過時間，動畫結束
        assert!(f.player.handle_tick(200));
        assert!(!f.player.is_playing());
    }

    #[test]
    fn unknown_animation_resets_player() {
        let mut f = Fixture::new();
        f.play(f.animation3, 0);
        assert!(f.player.is_playing());
        assert!(!f.player.play(&f.mgr, 99, 0, 0));
        assert!(!f.player.is_playing());
        assert_eq!(f.player.current_animation_id(), 0);
        assert_eq!(f.player.current_animation().frame_per_sec, 0);
        // 沒在播放時 tick 什麼都不做
        assert!(!f.player.handle_tick(1000));
    }

    #[test]
    fn new_max_play_time_overrides_default() {
        let mut f = Fixture::new();
        // 動畫 1 沒有時間上限；執行時指定 300ms。
        assert!(f.player.play(&f.mgr, f.animation1, 0, 300));
        assert_eq!(f.player.current_animation().max_play_time, 300);
        assert!(!f.player.handle_tick(200));
        assert!(f.player.handle_tick(200));
        // 登記的動畫本身沒有被改。
        assert_eq!(f.player.animations[f.animation1 as usize].max_play_time, 0);
    }

    #[test]
    fn reset_animation_rewinds_and_stops() {
        let mut f = Fixture::new();
        f.play(f.animation3, 1);
        f.player.handle_tick(100);
        f.player.reset_animation();
        assert!(!f.player.is_playing());
        assert_eq!(f.player.frame(), 0);
        // 目前載入的動畫沒變
        assert_eq!(f.player.current_animation().frames_animation, 3);
        assert!(f.player.is_current_animation(f.animation3));
    }

    #[test]
    fn frame_counter_wraps_like_uint8() {
        let mut f = Fixture::new();
        f.play(f.animation3, 250);
        // 250 + 1 影格 = 251 > lastFrame(1)：循環，251 % 2 = 1
        assert!(!f.player.handle_tick(200));
        assert_eq!(f.player.frame(), 1);
        // 一次經過 300 個影格（60000ms / 200ms）：u8 加法繞回
        f.play(f.animation3, 0);
        assert!(!f.player.handle_tick(60_000));
        assert_eq!(f.player.frame(), ((300u32 % 256) as u8) % 2);
    }
}
