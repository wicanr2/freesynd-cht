// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/menus/flimenu.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/menus/flimenu.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 依序播放一串 FLI 動畫的選單：開場動畫、任務結果動畫，以及兩個選單之間的轉場動畫。
//! 轉場動畫（id [`MENU_ID_FLI_TRANSITION`]）離開時把最後一格存進選單背景。
//!
//! HD 設定檔下，C++ 的 FLI 一樣以 2 倍畫在畫布左上角（640 × 400），字幕畫在 (10, 360)，不縮放也不置中；
//! 本檔照做。

use fs_utils::misc::timer::Timer;

use crate::common::Point2D;
use crate::io::keys::Key;
use crate::menus::audio::{MUSIC_SONG_NO_SONG, MenuAudio, MusicSongId, NO_SOUND, SampleType};
use crate::menus::fli_player::FliPlayer;
use crate::menus::menu::{MENU_ID_FLI_TRANSITION, Menu, MenuBase, MenuCtx};

/// 動畫某一格要觸發的事件，對應 C++ `FrameEvent`。事件表以 `frame == -1` 的項目結尾（照 C++），
/// 沒有結尾項目時讀到表尾為止。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameEvent {
    /// 影格編號。
    pub frame: i32,
    /// 要播的音效，[`NO_SOUND`] 表示不播。
    pub sound: usize,
    /// 音效的聲道。
    pub snd_chan: u8,
    /// 字幕操作：`None` 不變；`Some("")` 清除；其他是語言檔的鍵。
    pub subtitle: Option<&'static str>,
}

impl FrameEvent {
    /// 事件表的結尾項目。
    pub const END: FrameEvent = FrameEvent { frame: -1, sound: NO_SOUND, snd_chan: 0, subtitle: None };
}

/// 轉場的顯示動畫不帶事件，對應 `transition_show_event`。
pub const TRANSITION_SHOW_EVENT: &[FrameEvent] = &[FrameEvent::END];

/// 轉場的離場動畫在第 1 格播換選單音效，對應 `transition_leave_event`。
pub const TRANSITION_LEAVE_EVENT: &[FrameEvent] =
    &[FrameEvent { frame: 1, sound: crate::menus::audio::MENU_CHANGE, snd_chan: 0x1, subtitle: None }, FrameEvent::END];

/// 一段動畫的設定，對應 C++ `FliDesc`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FliDesc {
    /// 事件音效用 intro 樣本還是遊戲樣本。
    pub type_: SampleType,
    /// 動畫檔名。
    pub name: String,
    /// 兩格之間的毫秒數。
    pub frame_delay: u32,
    /// 播完後要等玩家按鍵或點擊才繼續。
    pub wait_key_pressed: bool,
    /// 播放中可以按鍵或點擊跳過。
    pub skipable: bool,
    /// intro 字型改用動畫的調色盤。
    pub use_palette_for_font: bool,
    /// 事件表。
    pub evt_list: &'static [FrameEvent],
    /// 動畫開始時播的曲目，[`MUSIC_SONG_NO_SONG`] 表示不播。
    pub song: MusicSongId,
}

/// 播放 FLI 動畫的選單，對應 C++ `FliMenu`。
#[derive(Debug)]
pub struct FliMenu {
    base: MenuBase,
    fli_player: FliPlayer,
    /// 要播的動畫。
    fli_list: Vec<FliDesc>,
    /// 下一段要播的動畫。
    fli_index: usize,
    /// 控制播放速度。
    frame_timer: Timer,
    /// 正在播放動畫。
    playing_fli: bool,
    /// 全部播完後前往的選單。
    next_menu: i32,
    /// 動畫中顯示的字幕（intro 用）。
    curr_sub_title: String,
    is_frame_loaded: bool,
}

impl FliMenu {
    /// 對應 `FliMenu(m, menuId, parentId)`。只有轉場動畫留在快取。
    pub fn new(menu_id: i32, parent_id: i32) -> FliMenu {
        let mut base = MenuBase::new(menu_id, parent_id, false);
        base.is_cachable = menu_id == MENU_ID_FLI_TRANSITION;
        FliMenu {
            base,
            fli_player: FliPlayer::new(),
            fli_list: Vec::new(),
            fli_index: 0,
            frame_timer: Timer::new(0),
            playing_fli: false,
            next_menu: crate::menus::menu::MENU_ID_NO_MENU,
            curr_sub_title: String::new(),
            is_frame_loaded: false,
        }
    }

    /// 全部動畫播完後前往的選單，對應 `setNextMenu`。
    pub fn set_next_menu(&mut self, menu_id: i32) {
        self.next_menu = menu_id;
    }

    /// 加一段動畫，對應 `addFliDesc`（C++ 的預設參數 `type = kSampleGame`、`song = kMusicSongNoSong`
    /// 見 [`add_fli_desc_game`](Self::add_fli_desc_game)）。
    pub fn add_fli_desc(
        &mut self,
        anim: &str,
        frame_delay: u32,
        wait_key: bool,
        skipable: bool,
        use_palette: bool,
        events: &'static [FrameEvent],
        type_: SampleType,
        song: MusicSongId,
    ) {
        self.fli_list.push(FliDesc {
            type_,
            name: anim.to_string(),
            frame_delay,
            wait_key_pressed: wait_key,
            skipable,
            use_palette_for_font: use_palette,
            evt_list: events,
            song,
        });
    }

    /// 以遊戲樣本、不播曲目加一段動畫，對應 `addFliDesc` 省略後兩個參數的呼叫。
    pub fn add_fli_desc_game(
        &mut self,
        anim: &str,
        frame_delay: u32,
        wait_key: bool,
        skipable: bool,
        use_palette: bool,
        events: &'static [FrameEvent],
    ) {
        self.add_fli_desc(
            anim,
            frame_delay,
            wait_key,
            skipable,
            use_palette,
            events,
            SampleType::Game,
            MUSIC_SONG_NO_SONG,
        );
    }

    /// 清除所有動畫，對應 `clearFliDescList`。
    pub fn clear_fli_desc_list(&mut self) {
        self.fli_list.clear();
    }

    /// 目前的動畫清單。
    pub fn fli_list(&self) -> &[FliDesc] {
        &self.fli_list
    }

    /// 全部播完後前往的選單。
    pub fn next_menu(&self) -> i32 {
        self.next_menu
    }

    /// 播放器（測試與除錯用）。
    pub fn player(&self) -> &FliPlayer {
        &self.fli_player
    }

    /// 目前的字幕。
    pub fn current_subtitle(&self) -> &str {
        &self.curr_sub_title
    }

    /// 載入下一段動畫，對應 `loadNextFli`。沒有下一段或載入失敗時回傳假。
    fn load_next_fli<G: MenuAudio>(&mut self, ctx: &mut MenuCtx<'_, G>) -> bool {
        // 停掉正在播的音樂
        ctx.game.stop_song();

        self.playing_fli = false;
        self.is_frame_loaded = false;
        if self.fli_index < self.fli_list.len() {
            let desc = &self.fli_list[self.fli_index];
            if self.fli_player.load_fli_data(&ctx.app.paths, &desc.name) && self.fli_player.has_frames() {
                // 計時器先設到最大值，第一格在第一次更新就畫
                self.frame_timer.reset_with_max(desc.frame_delay);
                self.frame_timer.set_to_max();
                self.curr_sub_title.clear();
                self.fli_index += 1;
                return true;
            }
        }
        // 沒有載入任何動畫
        false
    }

    /// 跳過或結束等待，`handleMouseDown` 與 `handleUnMappedKey` 共用。
    fn skip_or_continue<G: MenuAudio>(&mut self, ctx: &mut MenuCtx<'_, G>) {
        if self.fli_index > 0 {
            let desc = &self.fli_list[self.fli_index - 1];
            if (self.playing_fli && desc.skipable) || (!self.playing_fli && desc.wait_key_pressed) {
                // 停掉所有音效
                ctx.game.stop_samples();
                // 動畫可以按鍵結束
                if !self.load_next_fli(ctx) {
                    // 沒有下一段就離開
                    ctx.nav.goto_menu(self.next_menu);
                }
            }
        }
    }
}

impl<G: MenuAudio> Menu<G> for FliMenu {
    fn base(&self) -> &MenuBase {
        &self.base
    }

    fn base_mut(&mut self) -> &mut MenuBase {
        &mut self.base
    }

    fn fli_menu_mut(&mut self) -> Option<&mut FliMenu> {
        Some(self)
    }

    fn handle_before_show(&mut self, ctx: &mut MenuCtx<'_, G>) -> bool {
        // 載入第一段動畫；清單不是空的卻載入失敗就是錯誤
        if !self.fli_list.is_empty() {
            return self.load_next_fli(ctx);
        }
        true
    }

    fn handle_tick(&mut self, ctx: &mut MenuCtx<'_, G>, elapsed: u32) -> bool {
        if self.fli_player.has_frames() {
            let desc = self.fli_list[self.fli_index - 1].clone();
            // 有影格要顯示
            if self.frame_timer.update(elapsed) {
                // 該換下一格了
                let (frame_index, nb_color) = self.fli_player.decode_frame();
                if frame_index == -1 {
                    // 影格有誤，離開
                    ctx.nav.goto_menu(self.next_menu);
                    return true;
                }
                self.is_frame_loaded = true;
                // 有色數表示這一格載入了調色盤
                if nb_color != 0 && desc.use_palette_for_font {
                    ctx.res.fonts.set_intro_palette(self.fli_player.palette());
                }
                // 第一格開始播曲目
                if frame_index == 1 && desc.song != MUSIC_SONG_NO_SONG {
                    ctx.game.play_song(desc.song);
                }
                // 處理事件
                for evt in desc.evt_list.iter().take_while(|e| e.frame != -1) {
                    if evt.frame > frame_index {
                        break;
                    } else if evt.frame == frame_index {
                        // 播音效
                        if evt.sound != NO_SOUND {
                            match desc.type_ {
                                SampleType::Game => ctx.game.play_sample(evt.sound, evt.snd_chan as i32),
                                SampleType::Intro => ctx.game.play_intro_sample(evt.sound, evt.snd_chan as i32),
                            }
                        }
                        // 字幕
                        if let Some(sub) = evt.subtitle {
                            if !sub.is_empty() {
                                self.curr_sub_title = ctx.app.get_message(sub);
                            } else {
                                self.curr_sub_title.clear();
                            }
                        }
                    }
                }
            }
            self.playing_fli = true;
        } else if self.playing_fli {
            // 動畫播完了；不用等玩家時載入下一段
            self.playing_fli = false;
            let wait = self.fli_list[self.fli_index - 1].wait_key_pressed;
            if !wait && !self.load_next_fli(ctx) {
                // 沒有下一段就離開
                ctx.nav.goto_menu(self.next_menu);
            }
        }
        true
    }

    fn handle_render(&mut self, ctx: &mut MenuCtx<'_, G>) {
        if self.is_frame_loaded {
            self.fli_player.render_frame(ctx.canvas);
        }
        if !self.curr_sub_title.is_empty() {
            ctx.res.fonts.draw_intro_text(ctx.canvas, 10, 360, &self.curr_sub_title, true);
        }
    }

    fn handle_mouse_down(&mut self, ctx: &mut MenuCtx<'_, G>, _point: Point2D, _button: u8) -> bool {
        self.skip_or_continue(ctx);
        true
    }

    fn handle_unmapped_key(&mut self, ctx: &mut MenuCtx<'_, G>, _key: Key) -> bool {
        self.skip_or_continue(ctx);
        true
    }

    fn handle_leave(&mut self, ctx: &mut MenuCtx<'_, G>) {
        // 轉場動畫的最後一格存起來，當下一個選單的背景
        if self.base.id() == MENU_ID_FLI_TRANSITION {
            self.fli_player.render_frame(ctx.res.background_canvas_mut());
        }
        self.fli_player.reset_player();
        self.fli_list.clear();
        self.fli_index = 0;
    }
}
