// SPDX-License-Identifier: GPL-3.0-or-later
//! AIL XMIDI 序列器：以每秒 120 次的服務呼叫（tick）推進，送出 MIDI 聲道訊息。
//!
//! 行為依據 AIL V2.14 `XMIDI.ASM` 的 `serve_driver`、`XMIDI_note_on`、`XMIDI_control`、
//! `XMIDI_meta`（Miles Design，open-source freeware）。每次 [`Sequencer::service`] 依序做：
//!
//! 1. 掃描音符佇列（最多 32 個音）：每個音的剩餘 tick 減 1，到期的送 Note Off，依佇列槽號由小到大。
//! 2. 事件間隔減 1，到 0 就連續處理事件，直到遇到下一個間隔為止。
//!
//! 因此「tick `T` 的 Note On，持續 `D`」會在 tick `T + D` 的第 1 步送出 Note Off，早於該 tick 的其他事件。
//!
//! 迴圈控制器：116（For，值為重複次數，0 為無限）、117（Next，值 `>= 64`；小於 64 的 Break 被 AIL 忽略）。
//! 最多巢狀 4 層。跳回時不清音符佇列。控制器 110、111、115、118、119 由序列器吞掉，不送給驅動。
//! 事件資料中的 tempo meta 不影響速度。

use std::sync::Arc;

use crate::driver::ChannelMessage;
use crate::xmi::{TICKS_PER_SECOND, XmiEvent, XmiSong};

const MAX_NOTES: usize = 32;
const FOR_NEST: usize = 4;
/// 單次服務最多處理的事件數，防止 For 與 Next 之間沒有間隔造成無限迴圈
/// （AIL 文件指出這種檔案會讓真機當機）。
const MAX_EVENTS_PER_SERVICE: usize = 1_000_000;

const CC_FOR_LOOP: u8 = 116;
const CC_NEXT_LOOP: u8 = 117;
const CC_CHAN_LOCK: u8 = 110;
const CC_CHAN_PROTECT: u8 = 111;
const CC_INDIRECT_PREFIX: u8 = 115;
const CC_CLEAR_BEAT_BAR: u8 = 118;
const CC_CALLBACK_TRIGGER: u8 = 119;

/// 序列器狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequencerState {
    /// 正在讀事件。
    Playing,
    /// 已讀到曲終，等音符佇列內的音到期。
    Draining,
    /// 全部結束。
    Done,
}

#[derive(Debug, Clone, Copy)]
struct QueuedNote {
    channel: u8,
    key: u8,
    /// 剩餘 tick，預先減 1，變成負數時到期。
    remaining: i64,
}

#[derive(Debug, Clone, Copy)]
struct LoopFrame {
    /// 剩餘次數；0 表示無限。
    count: u32,
    /// For 事件的索引。
    start: usize,
}

/// AIL XMIDI 序列器。
#[derive(Debug, Clone)]
pub struct Sequencer {
    song: Arc<XmiSong>,
    /// 每個事件前的間隔（tick）。
    delays: Vec<u32>,
    next: usize,
    interval: i64,
    notes: [Option<QueuedNote>; MAX_NOTES],
    note_count: usize,
    loops: [Option<LoopFrame>; FOR_NEST],
    state: SequencerState,
    loop_enabled: bool,
    /// 已服務的次數。第一次服務是 tick 0。
    ticks: u64,
    triggers: Vec<(u64, u8)>,
}

impl Sequencer {
    /// 建立序列器並倒帶。
    pub fn new(song: Arc<XmiSong>) -> Self {
        let mut prev = 0u32;
        let delays = song
            .events
            .iter()
            .map(|e| {
                let d = e.tick.saturating_sub(prev);
                prev = e.tick;
                d
            })
            .collect();
        let mut s = Sequencer {
            song,
            delays,
            next: 0,
            interval: 0,
            notes: [None; MAX_NOTES],
            note_count: 0,
            loops: [None; FOR_NEST],
            state: SequencerState::Done,
            loop_enabled: false,
            ticks: 0,
            triggers: Vec::new(),
        };
        s.rewind();
        s
    }

    /// 倒帶到曲首並進入 `Playing`。音符佇列與迴圈堆疊清空；不送 Note Off（要先 [`Sequencer::flush_notes`]）。
    pub fn rewind(&mut self) {
        self.next = 0;
        // 第一次服務先減 1，再讀第一個事件前的間隔，所以要加 1。
        self.interval = i64::from(self.delays.first().copied().unwrap_or(0)) + 1;
        self.notes = [None; MAX_NOTES];
        self.note_count = 0;
        self.loops = [None; FOR_NEST];
        self.ticks = 0;
        self.triggers.clear();
        self.state = if self.song.events.is_empty() {
            SequencerState::Done
        } else {
            SequencerState::Playing
        };
    }

    /// 是否處理迴圈：`true` 時 For／Next 生效，曲終後從頭重播；`false` 時忽略 For／Next，播一遍就結束。
    pub fn set_loop_enabled(&mut self, enabled: bool) {
        self.loop_enabled = enabled;
    }

    /// 迴圈設定。
    pub fn loop_enabled(&self) -> bool {
        self.loop_enabled
    }

    /// 目前狀態。
    pub fn state(&self) -> SequencerState {
        self.state
    }

    /// 是否已完全結束（沒有迴圈、沒有殘留的音）。
    pub fn is_done(&self) -> bool {
        self.state == SequencerState::Done
    }

    /// 已服務的 tick 數。
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// 佇列內尚未到期的音數。
    pub fn pending_notes(&self) -> usize {
        self.note_count
    }

    /// 目前曲子。
    pub fn song(&self) -> &Arc<XmiSong> {
        &self.song
    }

    /// 取出（並清空）累積的 callback trigger（控制器 119）：`(tick, 值)`。
    pub fn take_triggers(&mut self) -> Vec<(u64, u8)> {
        std::mem::take(&mut self.triggers)
    }

    /// 立刻送出佇列內所有音的 Note Off 並清空佇列（`flush_note_queue`）。
    pub fn flush_notes(&mut self, sink: &mut dyn FnMut(ChannelMessage)) {
        for slot in &mut self.notes {
            if let Some(n) = slot.take() {
                sink(ChannelMessage::note_off(n.channel, n.key));
            }
        }
        self.note_count = 0;
    }

    /// 結束播放：送出殘留音的 Note Off，狀態轉為 `Done`。
    pub fn stop(&mut self, sink: &mut dyn FnMut(ChannelMessage)) {
        self.flush_notes(sink);
        self.state = SequencerState::Done;
    }

    /// 服務一次（1/120 秒）。
    pub fn service(&mut self, sink: &mut dyn FnMut(ChannelMessage)) {
        if self.state == SequencerState::Done {
            return;
        }

        // 1. 音符佇列
        if self.note_count != 0 {
            for i in 0..MAX_NOTES {
                let Some(n) = &mut self.notes[i] else {
                    continue;
                };
                n.remaining -= 1;
                if n.remaining < 0 {
                    let (ch, key) = (n.channel, n.key);
                    self.notes[i] = None;
                    self.note_count -= 1;
                    sink(ChannelMessage::note_off(ch, key));
                    if self.note_count == 0 {
                        break;
                    }
                }
            }
        }

        // 2. 事件
        if self.state == SequencerState::Playing {
            self.interval -= 1;
            if self.interval <= 0 {
                self.run_events(sink);
            }
        }

        // 3. 曲終後等音符到期，再決定重播或結束。
        if self.state == SequencerState::Draining && self.note_count == 0 {
            if self.loop_enabled {
                self.restart_for_loop(sink);
            } else {
                self.state = SequencerState::Done;
            }
        }
        self.ticks += 1;
    }

    /// 曲終後重播：回到曲首，第一個事件前的間隔從這一刻開始算。
    fn restart_for_loop(&mut self, sink: &mut dyn FnMut(ChannelMessage)) {
        self.next = 0;
        self.loops = [None; FOR_NEST];
        self.interval = i64::from(self.delays.first().copied().unwrap_or(0));
        self.state = SequencerState::Playing;
        if self.interval <= 0 {
            self.run_events(sink);
        }
    }

    fn end_sequence(&mut self) {
        self.state = SequencerState::Draining;
    }

    /// 從 `self.next` 起連續處理事件，直到遇到非零間隔、曲終或超過上限。
    fn run_events(&mut self, sink: &mut dyn FnMut(ChannelMessage)) {
        let song = Arc::clone(&self.song);
        for _ in 0..MAX_EVENTS_PER_SERVICE {
            if self.state != SequencerState::Playing {
                return;
            }
            let Some(ev) = song.events.get(self.next) else {
                self.end_sequence();
                return;
            };
            let idx = self.next;
            self.next += 1;
            match &ev.event {
                XmiEvent::NoteOn {
                    channel,
                    key,
                    velocity,
                    duration,
                } => {
                    // 佇列滿了就覆寫槽 0（AIL 同樣如此）。
                    let slot = self.notes.iter().position(Option::is_none);
                    let slot = match slot {
                        Some(s) => {
                            self.note_count += 1;
                            s
                        }
                        None => 0,
                    };
                    self.notes[slot] = Some(QueuedNote {
                        channel: *channel,
                        key: *key,
                        remaining: i64::from(*duration) - 1,
                    });
                    sink(ChannelMessage::note_on(*channel, *key, *velocity));
                }
                XmiEvent::Controller {
                    channel,
                    controller,
                    value,
                } => match *controller {
                    CC_FOR_LOOP => {
                        if self.loop_enabled
                            && let Some(f) = self.loops.iter_mut().find(|f| f.is_none())
                        {
                            *f = Some(LoopFrame {
                                count: u32::from(*value),
                                start: idx,
                            });
                        }
                    }
                    CC_NEXT_LOOP => {
                        if self.loop_enabled && *value >= 64 {
                            self.next_loop();
                        }
                    }
                    CC_CHAN_LOCK | CC_CHAN_PROTECT | CC_INDIRECT_PREFIX | CC_CLEAR_BEAT_BAR => {}
                    CC_CALLBACK_TRIGGER => self.triggers.push((self.ticks, *value)),
                    c => sink(ChannelMessage::controller(*channel, c, *value)),
                },
                XmiEvent::Program { channel, program } => {
                    sink(ChannelMessage::program(*channel, *program))
                }
                XmiEvent::PitchBend { channel, lsb, msb } => {
                    sink(ChannelMessage::pitch_bend(*channel, *lsb, *msb))
                }
                XmiEvent::KeyPressure {
                    channel,
                    key,
                    pressure,
                } => {
                    sink(ChannelMessage::new(
                        0xA0 | (channel & 0x0F),
                        *key,
                        *pressure,
                    ));
                }
                XmiEvent::ChannelPressure { channel, pressure } => {
                    sink(ChannelMessage::new(0xD0 | (channel & 0x0F), *pressure, 0));
                }
                XmiEvent::SysEx { .. } => {}
                XmiEvent::Meta { kind, .. } => {
                    if *kind == 0x2F {
                        self.end_sequence();
                        return;
                    }
                }
            }
            // 下一個事件前的間隔。跳躍後 `self.next` 已指向 For 的下一個事件。
            let d = self.delays.get(self.next).copied().unwrap_or(0);
            if self.next >= song.events.len() {
                self.end_sequence();
                return;
            }
            if d > 0 {
                self.interval = i64::from(d);
                return;
            }
        }
        // 超過上限：視為資料損毀，結束。
        self.end_sequence();
    }

    /// 處理 Next：找最內層迴圈，需要時跳回。
    fn next_loop(&mut self) {
        let Some(i) = (0..FOR_NEST).rev().find(|&i| self.loops[i].is_some()) else {
            return;
        };
        let Some(frame) = self.loops[i].as_mut() else {
            return;
        };
        let jump = if frame.count == 0 {
            true
        } else {
            frame.count -= 1;
            frame.count != 0
        };
        if jump {
            self.next = frame.start + 1;
        } else {
            self.loops[i] = None;
        }
    }
}

/// 序列器輸出的一筆訊息與其發生的 tick。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineEvent {
    /// 服務次數（tick）。
    pub tick: u64,
    /// MIDI 聲道訊息。
    pub message: ChannelMessage,
}

/// 一首曲子播放一遍（忽略 For／Next）的完整時間線。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline {
    /// 依發生順序排列的訊息，含補上的 Note Off。
    pub events: Vec<TimelineEvent>,
    /// 最後一次服務的 tick；曲長為 `end_tick / 120` 秒。
    pub end_tick: u64,
}

impl Timeline {
    /// 曲長（秒）。
    pub fn seconds(&self) -> f64 {
        self.end_tick as f64 / f64::from(TICKS_PER_SECOND)
    }

    /// 依狀態位元組高 4 位元統計：`(note_on, note_off, controller, program, pitch_bend, 其他)`。
    pub fn counts(&self) -> TimelineCounts {
        let mut c = TimelineCounts::default();
        for e in &self.events {
            let m = e.message;
            match m.status & 0xF0 {
                0x90 if m.data2 > 0 => c.note_on += 1,
                0x90 | 0x80 => c.note_off += 1,
                0xB0 => c.controller += 1,
                0xC0 => c.program += 1,
                0xE0 => c.pitch_bend += 1,
                _ => c.other += 1,
            }
        }
        c
    }
}

/// [`Timeline::counts`] 的結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimelineCounts {
    /// Note On（力度大於 0）。
    pub note_on: usize,
    /// Note Off（含力度 0 的 Note On）。
    pub note_off: usize,
    /// 控制器變更（已排除序列器吞掉的迴圈等控制器）。
    pub controller: usize,
    /// 換音色。
    pub program: usize,
    /// 彈音輪。
    pub pitch_bend: usize,
    /// 觸後等其他。
    pub other: usize,
}

/// 把一首曲子展開成帶絕對時間的訊息序列：note-on 之外補上 Note Off，順序與 AIL 相同。
/// 迴圈關閉，播一遍就結束。
pub fn timeline(song: &Arc<XmiSong>) -> Timeline {
    let mut seq = Sequencer::new(Arc::clone(song));
    seq.set_loop_enabled(false);
    let mut events = Vec::new();
    // 保險上限：一小時。
    let limit = u64::from(TICKS_PER_SECOND) * 3600;
    let mut end_tick = 0;
    while !seq.is_done() && seq.ticks() < limit {
        let t = seq.ticks();
        seq.service(&mut |m| {
            events.push(TimelineEvent {
                tick: t,
                message: m,
            })
        });
        end_tick = t;
    }
    Timeline { events, end_tick }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmi::{TimedXmiEvent, XmiEvent};

    fn song(evs: Vec<(u32, XmiEvent)>) -> Arc<XmiSong> {
        Arc::new(XmiSong {
            events: evs
                .into_iter()
                .map(|(tick, event)| TimedXmiEvent { tick, event })
                .collect(),
            ..Default::default()
        })
    }

    fn note(ch: u8, key: u8, dur: u32) -> XmiEvent {
        XmiEvent::NoteOn {
            channel: ch,
            key,
            velocity: 100,
            duration: dur,
        }
    }
    fn cc(ch: u8, c: u8, v: u8) -> XmiEvent {
        XmiEvent::Controller {
            channel: ch,
            controller: c,
            value: v,
        }
    }
    fn eot() -> XmiEvent {
        XmiEvent::Meta {
            kind: 0x2F,
            data: vec![],
        }
    }

    fn run(seq: &mut Sequencer, max_ticks: u64) -> Vec<(u64, ChannelMessage)> {
        let mut out = Vec::new();
        while !seq.is_done() && seq.ticks() < max_ticks {
            let t = seq.ticks();
            seq.service(&mut |m| out.push((t, m)));
        }
        out
    }

    #[test]
    fn note_off_arrives_duration_ticks_later() {
        let s = song(vec![(0, note(0, 60, 10)), (10, eot())]);
        let tl = timeline(&s);
        assert_eq!(tl.events.len(), 2);
        assert_eq!(
            tl.events[0],
            TimelineEvent {
                tick: 0,
                message: ChannelMessage::note_on(0, 60, 100)
            }
        );
        assert_eq!(
            tl.events[1],
            TimelineEvent {
                tick: 10,
                message: ChannelMessage::note_off(0, 60)
            }
        );
        assert_eq!(tl.end_tick, 10);
        assert!((tl.seconds() - 10.0 / 120.0).abs() < 1e-12);
    }

    #[test]
    fn delay_before_first_event_is_honoured() {
        let s = song(vec![(5, note(1, 62, 3)), (5, eot())]);
        let tl = timeline(&s);
        assert_eq!(tl.events[0].tick, 5);
        assert_eq!(tl.events[1].tick, 8);
    }

    #[test]
    fn note_off_precedes_events_of_the_same_tick() {
        // 音在 tick 4 結束，同一 tick 的新 Note On 要排在後面。
        let s = song(vec![(0, note(0, 60, 4)), (4, note(0, 60, 4)), (8, eot())]);
        let tl = timeline(&s);
        let at4: Vec<_> = tl
            .events
            .iter()
            .filter(|e| e.tick == 4)
            .map(|e| e.message)
            .collect();
        assert_eq!(
            at4,
            vec![
                ChannelMessage::note_off(0, 60),
                ChannelMessage::note_on(0, 60, 100)
            ]
        );
    }

    #[test]
    fn zero_and_one_tick_durations_both_end_next_tick() {
        for d in [0u32, 1] {
            let s = song(vec![(0, note(0, 60, d)), (3, eot())]);
            let tl = timeline(&s);
            assert_eq!(tl.events[1].tick, 1, "duration {d}");
        }
    }

    #[test]
    fn notes_extending_past_end_of_track_drain() {
        let s = song(vec![(0, note(0, 60, 50)), (10, eot())]);
        let tl = timeline(&s);
        assert_eq!(tl.events.last().unwrap().tick, 50);
        assert_eq!(tl.end_tick, 50);
    }

    #[test]
    fn note_offs_expire_in_queue_slot_order() {
        let s = song(vec![
            (0, note(0, 60, 5)),
            (0, note(0, 61, 5)),
            (0, note(0, 62, 5)),
            (5, eot()),
        ]);
        let tl = timeline(&s);
        let offs: Vec<u8> = tl
            .events
            .iter()
            .filter(|e| e.message.status == 0x80)
            .map(|e| e.message.data1)
            .collect();
        assert_eq!(offs, vec![60, 61, 62]);
    }

    #[test]
    fn swallowed_controllers_are_not_forwarded() {
        let s = song(vec![
            (0, cc(0, 116, 0)),
            (0, cc(0, 7, 90)),
            (0, cc(0, 110, 127)),
            (0, cc(0, 119, 5)),
            (1, cc(0, 117, 127)),
            (2, eot()),
        ]);
        let mut seq = Sequencer::new(s);
        let out = run(&mut seq, 10);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1, ChannelMessage::controller(0, 7, 90));
        assert_eq!(seq.take_triggers(), vec![(0, 5)]);
    }

    #[test]
    fn finite_for_loop_repeats_block() {
        // For 3：區塊內的音響 3 遍。
        let s = song(vec![
            (0, cc(0, 116, 3)),
            (0, note(0, 60, 2)),
            (4, cc(0, 117, 127)),
            (6, eot()),
        ]);
        let mut seq = Sequencer::new(s);
        seq.set_loop_enabled(true);
        // 只看第一遍：曲終在 tick 14，之後整首會因迴圈重播。
        let out = run(&mut seq, 14);
        let ons: Vec<u64> = out
            .iter()
            .filter(|(_, m)| m.status == 0x90)
            .map(|(t, _)| *t)
            .collect();
        // 每遍：For 在 0，note 在 0，Next 在 4，跳回後 note 立刻重播（For 之後的間隔是 0）。
        assert_eq!(ons, vec![0, 4, 8]);
        // 第 3 遍的 Next 不再跳回，往下 2 tick 到曲終，隨即重播。
        let out2 = run(&mut seq, 15);
        assert!(out2.iter().any(|(t, m)| *t == 14 && m.status == 0x90));
    }

    #[test]
    fn loop_ignored_when_disabled() {
        let s = song(vec![
            (0, cc(0, 116, 0)),
            (0, note(0, 60, 2)),
            (4, cc(0, 117, 127)),
            (6, eot()),
        ]);
        let mut seq = Sequencer::new(s);
        let out = run(&mut seq, 1000);
        assert_eq!(out.iter().filter(|(_, m)| m.status == 0x90).count(), 1);
        assert!(seq.is_done());
    }

    #[test]
    fn infinite_loop_runs_until_stopped() {
        let s = song(vec![
            (0, cc(0, 116, 0)),
            (0, note(0, 60, 2)),
            (4, cc(0, 117, 127)),
            (6, eot()),
        ]);
        let mut seq = Sequencer::new(s);
        seq.set_loop_enabled(true);
        let out = run(&mut seq, 400);
        let n = out.iter().filter(|(_, m)| m.status == 0x90).count();
        assert!(n > 90, "400 tick 內約 100 次，實際 {n}");
        assert!(!seq.is_done());
        let mut offs = Vec::new();
        seq.stop(&mut |m| offs.push(m));
        assert!(seq.is_done());
    }

    #[test]
    fn song_end_restarts_when_loop_enabled() {
        let s = song(vec![(0, note(0, 60, 3)), (6, eot())]);
        let mut seq = Sequencer::new(s);
        seq.set_loop_enabled(true);
        let out = run(&mut seq, 30);
        let ons: Vec<u64> = out
            .iter()
            .filter(|(_, m)| m.status == 0x90)
            .map(|(t, _)| *t)
            .collect();
        // 曲長 6 tick，重播後第一個事件立刻開始。
        assert_eq!(ons, vec![0, 6, 12, 18, 24]);
    }

    #[test]
    fn full_note_queue_overwrites_slot_zero() {
        // 33 個同時的音：槽 0 被覆寫，最後會少一個 Note Off（AIL 的行為）。
        let mut evs: Vec<(u32, XmiEvent)> = (0..33u8).map(|k| (0, note(0, k, 4))).collect();
        evs.push((4, eot()));
        let tl = timeline(&song(evs));
        let c = tl.counts();
        assert_eq!(c.note_on, 33);
        assert_eq!(c.note_off, 32);
    }

    #[test]
    fn rewind_resets_state() {
        let s = song(vec![(0, note(0, 60, 3)), (3, eot())]);
        let mut seq = Sequencer::new(s);
        let a = run(&mut seq, 100);
        seq.rewind();
        let b = run(&mut seq, 100);
        assert_eq!(a, b);
    }

    #[test]
    fn stats_of_timeline() {
        let s = song(vec![
            (
                0,
                XmiEvent::Program {
                    channel: 0,
                    program: 5,
                },
            ),
            (
                0,
                XmiEvent::PitchBend {
                    channel: 0,
                    lsb: 0,
                    msb: 0x40,
                },
            ),
            (0, note(0, 60, 3)),
            (1, cc(0, 7, 3)),
            (3, eot()),
        ]);
        let c = timeline(&s).counts();
        assert_eq!(
            c,
            TimelineCounts {
                note_on: 1,
                note_off: 1,
                controller: 1,
                program: 1,
                pitch_bend: 1,
                other: 0
            }
        );
    }
}
