// SPDX-License-Identifier: GPL-3.0-or-later
//! AIL「Yamaha」驅動：把 MIDI 聲道訊息轉成 OPL2／OPL3 暫存器寫入。
//!
//! 行為依據 John Miles 公開的 AIL V2.14 原始碼 `YAMAHA.INC`（Miles Sound System XMIDI
//! interpreter for Ad Lib, etc., including YMF262 2- and 4-operator FM support，
//! Copyright (C) RAD Game Tools, Inc.；原作者將整包原始碼釋出為 open-source freeware，
//! 任何人可為任何目的使用）。要點：
//!
//! - 虛擬聲部（slot）與實體聲部：OPL2 為 16 slot 對 9 聲部；OPL3 為 20 slot 對 18 聲部，
//!   其中 6 組可併成 4-op。聲部循環配置（`rover`），不足時依優先權搶奪（`update_priority`）。
//! - 力度（velocity）先經 `vel_graph`（`velocity >> 3` 查 16 格表，82 到 127）。
//! - 音量 = `part volume * expression * velocity`，每段相乘後除以 128 並對非零結果加 1。
//!   只縮放「加成輸出」的運算元（載波器永遠縮放，調變器只在加法連接時縮放）。
//! - 音高：`(key + transpose)` 折進 0 到 95、以 1/16 半音的 192 格表查 F-Number，
//!   彈音輪範圍預設 12 個半音。
//! - 聲道 pan：`<= 27` 只開右聲道，`>= 100` 只開左聲道（OPL3 暫存器 `0xC0` 的 bit 4、5），
//!   其餘兩邊都開。OPL2 沒有 pan。
//! - 調變輪（CC 1）`>= 64` 時打開顫音（VIB）位元。
//! - 打擊樂是 MIDI 聲道 10（索引 9），依 note 編號找 bank 127 的音色，發聲音高取自音色的
//!   `transpose` 欄。
//!
//! 與 `libADLMIDI` 的差異見 crate 文件。

use std::sync::Arc;

use crate::bank::{Bank, ChipMode, OperatorParams, PERCUSSION_BANK, Timbre};

/// 接收暫存器寫入的目標，通常是 OPL3 晶片。`reg` 的 bit 8 表示第二組暫存器（`0x100` 以上）。
pub trait RegisterSink {
    /// 寫入一個暫存器。
    fn write_register(&mut self, reg: u16, value: u8);
}

impl RegisterSink for Vec<(u16, u8)> {
    fn write_register(&mut self, reg: u16, value: u8) {
        self.push((reg, value));
    }
}

/// 送給驅動的 MIDI 聲道訊息（狀態位元組加兩個資料位元組）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChannelMessage {
    /// 狀態位元組，低 4 位元是聲道。
    pub status: u8,
    /// 第一個資料位元組。
    pub data1: u8,
    /// 第二個資料位元組；單資料位元組的訊息為 0。
    pub data2: u8,
}

impl ChannelMessage {
    /// 組一個訊息。
    pub const fn new(status: u8, data1: u8, data2: u8) -> Self {
        Self {
            status,
            data1,
            data2,
        }
    }
    /// Note On。力度 0 等同 Note Off。
    pub const fn note_on(channel: u8, key: u8, velocity: u8) -> Self {
        Self::new(0x90 | (channel & 0x0F), key, velocity)
    }
    /// Note Off。
    pub const fn note_off(channel: u8, key: u8) -> Self {
        Self::new(0x80 | (channel & 0x0F), key, 0)
    }
    /// 控制器變更。
    pub const fn controller(channel: u8, controller: u8, value: u8) -> Self {
        Self::new(0xB0 | (channel & 0x0F), controller, value)
    }
    /// 換音色。
    pub const fn program(channel: u8, program: u8) -> Self {
        Self::new(0xC0 | (channel & 0x0F), program, 0)
    }
    /// 彈音輪。
    pub const fn pitch_bend(channel: u8, lsb: u8, msb: u8) -> Self {
        Self::new(0xE0 | (channel & 0x0F), lsb, msb)
    }
    /// 聲道（0 到 15）。
    pub const fn channel(&self) -> u8 {
        self.status & 0x0F
    }
}

const NUM_CHANS: usize = 16;
const NUM_VOICES_OPL2: usize = 9;
const NUM_VOICES_OPL3: usize = 18;
const NUM_SLOTS_OPL2: usize = 16;
const NUM_SLOTS_OPL3: usize = 20;

/// 彈音輪預設範圍（半音）。MT-32 風格音色庫的預設，與 libADLMIDI 對 bank 19 的設定相同。
pub const DEFAULT_BEND_RANGE: u8 = 12;

const R_PAN_THRESH: u8 = 27;
const L_PAN_THRESH: u8 = 100;
const DEF_AV_DEPTH: u8 = 0b1100_0000;
/// BNK 音色的基礎優先權。
const BNK_PRIORITY: u32 = 32767;

// MIDI 控制器編號，見 AIL.INC。
const CC_MODULATION: u8 = 1;
const CC_DATA_MSB: u8 = 6;
const CC_PART_VOLUME: u8 = 7;
const CC_PANPOT: u8 = 10;
const CC_EXPRESSION: u8 = 11;
const CC_SUSTAIN: u8 = 64;
const CC_VOICE_PROTECT: u8 = 112;
const CC_PATCH_BANK_SEL: u8 = 114;
const CC_RESET_ALL_CTRLS: u8 = 121;
const CC_ALL_NOTES_OFF: u8 = 123;

// 需要更新的暫存器群組，對應 AIL 的 U_* 位元遮罩。
const U_AVEKM: u8 = 0b1000_0000;
const U_KSLTL: u8 = 0b0100_0000;
const U_ADSR: u8 = 0b0010_0000;
const U_WS: u8 = 0b0001_0000;
const U_FBC: u8 = 0b0000_1000;
const U_FREQ: u8 = 0b0000_0001;
const U_ALL_REGS: u8 = 0b1111_1001;

/// `vel_graph`：力度 `>> 3` 之後的 16 格表。
const VEL_GRAPH: [u8; 16] = [
    82, 85, 88, 91, 94, 97, 100, 103, 106, 109, 112, 115, 118, 121, 124, 127,
];

/// 每個聲道（0 到 8）的調變器運算元在暫存器群內的位移；載波器 = 調變器 + 3。
const OP_OFFSET: [u8; 9] = [0, 1, 2, 8, 9, 10, 16, 17, 18];

/// 4-op 可用的基底聲部：兩個 2-op 聲部 `v` 與 `v + 3` 併成一個。
const OP4_VOICE: [usize; 6] = [0, 1, 2, 9, 10, 11];
/// 第二個 4-op 聲部配對的另一半，`-1` 表示不能 4-op。
const ALT_VOICE: [i8; 18] = [
    3, 4, 5, 0, 1, 2, -1, -1, -1, 12, 13, 14, 9, 10, 11, -1, -1, -1,
];
/// 暫存器 `0x104`（連接選擇）對應聲部的位元。
const CONN_SEL: [u8; 18] = [1, 2, 4, 1, 2, 4, 0, 0, 0, 8, 16, 32, 8, 16, 32, 0, 0, 0];
/// 此聲部是否是 4-op 配對中的前半（`op4_base`）。
const OP4_BASE: [bool; 18] = [
    true, true, true, false, false, false, false, false, false, true, true, true, false, false,
    false, false, false, false,
];

/// 4-op 的連接組合（0 到 3）決定哪個運算元會直接輸出、需要依音量縮放。
/// 索引 `S_FBC`，位元 0 是第一組的調變器，位元 1 是第一組的載波器。
const CARRIER_01: [u8; 4] = [0b00, 0b01, 0b10, 0b01];
const CARRIER_23: [u8; 4] = [0b10, 0b10, 0b10, 0b11];

/// F-Number 表：每半音 16 格、共 12 個半音。來自 AIL V2.14 `YAMAHA.INC` 的 `freq_table`
/// （John Miles，open-source freeware）。位元 15 為 1 的項目表示此 F-Number 屬於同一個
/// 八度（block 不減 1），其餘項目的 block 要減 1。
#[rustfmt::skip]
const FREQ_TABLE: [u16; 192] = [
    0x02b2, 0x02b4, 0x02b7, 0x02b9, 0x02bc, 0x02be, 0x02c1, 0x02c3, 0x02c6, 0x02c9,
    0x02cb, 0x02ce, 0x02d0, 0x02d3, 0x02d6, 0x02d8, 0x02db, 0x02dd, 0x02e0, 0x02e3,
    0x02e5, 0x02e8, 0x02eb, 0x02ed, 0x02f0, 0x02f3, 0x02f6, 0x02f8, 0x02fb, 0x02fe,
    0x0301, 0x0303, 0x0306, 0x0309, 0x030c, 0x030f, 0x0311, 0x0314, 0x0317, 0x031a,
    0x031d, 0x0320, 0x0323, 0x0326, 0x0329, 0x032b, 0x032e, 0x0331, 0x0334, 0x0337,
    0x033a, 0x033d, 0x0340, 0x0343, 0x0346, 0x0349, 0x034c, 0x034f, 0x0352, 0x0356,
    0x0359, 0x035c, 0x035f, 0x0362, 0x0365, 0x0368, 0x036b, 0x036f, 0x0372, 0x0375,
    0x0378, 0x037b, 0x037f, 0x0382, 0x0385, 0x0388, 0x038c, 0x038f, 0x0392, 0x0395,
    0x0399, 0x039c, 0x039f, 0x03a3, 0x03a6, 0x03a9, 0x03ad, 0x03b0, 0x03b4, 0x03b7,
    0x03bb, 0x03be, 0x03c1, 0x03c5, 0x03c8, 0x03cc, 0x03cf, 0x03d3, 0x03d7, 0x03da,
    0x03de, 0x03e1, 0x03e5, 0x03e8, 0x03ec, 0x03f0, 0x03f3, 0x03f7, 0x03fb, 0x03fe,
    0xfe01, 0xfe03, 0xfe05, 0xfe07, 0xfe08, 0xfe0a, 0xfe0c, 0xfe0e, 0xfe10, 0xfe12,
    0xfe14, 0xfe16, 0xfe18, 0xfe1a, 0xfe1c, 0xfe1e, 0xfe20, 0xfe21, 0xfe23, 0xfe25,
    0xfe27, 0xfe29, 0xfe2b, 0xfe2d, 0xfe2f, 0xfe31, 0xfe34, 0xfe36, 0xfe38, 0xfe3a,
    0xfe3c, 0xfe3e, 0xfe40, 0xfe42, 0xfe44, 0xfe46, 0xfe48, 0xfe4a, 0xfe4c, 0xfe4f,
    0xfe51, 0xfe53, 0xfe55, 0xfe57, 0xfe59, 0xfe5c, 0xfe5e, 0xfe60, 0xfe62, 0xfe64,
    0xfe67, 0xfe69, 0xfe6b, 0xfe6d, 0xfe6f, 0xfe72, 0xfe74, 0xfe76, 0xfe79, 0xfe7b,
    0xfe7d, 0xfe7f, 0xfe82, 0xfe84, 0xfe86, 0xfe89, 0xfe8b, 0xfe8d, 0xfe90, 0xfe92,
    0xfe95, 0xfe97, 0xfe99, 0xfe9c, 0xfe9e, 0xfea1, 0xfea3, 0xfea5, 0xfea8, 0xfeaa,
    0xfead, 0xfeaf,
];

/// 以 AIL 的算法算出 F-Number 與 block：回傳 `(A0 暫存器值, B0 暫存器的 F-Number 高位元加 block)`，
/// 尚未合併 KON 位元。
///
/// - `note` 與 `transpose` 相加後折進 0 到 95。
/// - `bend_lsb`、`bend_msb` 是彈音輪的兩個 7 位元值；`bend_range` 是範圍（半音）。
pub fn ail_frequency(
    note: u8,
    transpose: i8,
    bend_lsb: u8,
    bend_msb: u8,
    bend_range: u8,
) -> (u8, u8) {
    // 彈音輪：先減中心值再除以 0x20，乘上範圍；以 16 位元有號數運算，與 `imul cx` 相同。
    let bend = ((i32::from(bend_msb) << 7) | i32::from(bend_lsb)) - 0x2000;
    let bend = (bend >> 5) * i32::from(bend_range);
    let ax = bend as i16;

    let mut bx = i32::from(note) + i32::from(transpose) - 24;
    // do { bx += 12 } while bx < 0
    loop {
        bx += 12;
        if bx >= 0 {
            break;
        }
    }
    bx += 12;
    // do { bx -= 12 } while bx > 95
    loop {
        bx -= 12;
        if bx <= 95 {
            break;
        }
    }

    // `add ah,bl`：高位元組做 8 位元加法。
    let hi = ((ax as u16 >> 8) as u8).wrapping_add(bx as u8);
    let ax = ((u16::from(hi) << 8) | (ax as u16 & 0xFF)) as i16;
    let mut ax = i32::from(ax.wrapping_add(8) >> 4);

    // 折進 0 到 96*16-1。組語先 `sub ax,12*16`，再 do-while 加回來。
    ax -= 12 * 16;
    loop {
        ax += 12 * 16;
        if ax >= 0 {
            break;
        }
    }
    ax += 12 * 16;
    loop {
        ax -= 12 * 16;
        if ax < 96 * 16 {
            break;
        }
    }

    let semitone = (ax >> 4) as usize; // 0 到 95
    let halftone = semitone % 12;
    let octave = (semitone / 12) as i32;
    let freq = FREQ_TABLE[halftone * 16 + (ax as usize & 0x0F)];

    let mut block = octave - 1;
    let mut fnum = freq;
    if freq & 0x8000 != 0 {
        block = octave;
    } else if block < 0 {
        block = 0;
        fnum >>= 1;
    }
    let hi = ((fnum >> 8) as u8 & 0x03) | ((block as u8) << 2);
    (fnum as u8, hi)
}

/// AIL 的音量相乘：`(a * b * 2) >> 8`，結果非零時加 1，最大 127。
fn ail_mul(a: u32, b: u32) -> u32 {
    let r = (a * b * 2) >> 8;
    if r != 0 { r + 1 } else { r }
}

#[derive(Debug, Clone, Copy)]
struct ChannelState {
    range: u8,
    volume: u8,
    pan: u8,
    pitch_lsb: u8,
    pitch_msb: u8,
    expression: u8,
    modulation: u8,
    sustain: u8,
    voice_protect: u8,
    bank: u8,
    timbre: Option<Timbre>,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            range: DEFAULT_BEND_RANGE,
            volume: 127,
            pan: 64,
            pitch_lsb: 0x00,
            pitch_msb: 0x40,
            expression: 127,
            modulation: 0,
            sustain: 0,
            voice_protect: 0,
            bank: 0,
            timbre: None,
        }
    }
}

/// 一個運算元解碼後的狀態（AIL 的 `S_*` 陣列）。
#[derive(Debug, Clone, Copy, Default)]
struct OpState {
    /// `avekm & 0xF0`：AM、VIB、EG、KSR。
    avekm_hi: u8,
    /// `avekm & 0x0F`：頻率倍數。
    mult: u8,
    /// `ksl_tl & 0xC0`。
    ksl: u8,
    /// `(~ksl_tl) & 0x3F`：0 到 63，63 最大聲。
    level: u8,
    attack_decay: u8,
    sustain_release: u8,
    wave: u8,
}

impl OpState {
    fn from_params(p: &OperatorParams) -> Self {
        Self {
            avekm_hi: p.avekm & 0xF0,
            mult: p.avekm & 0x0F,
            ksl: p.ksl_tl & 0xC0,
            level: !p.ksl_tl & 0x3F,
            attack_decay: p.attack_decay,
            sustain_release: p.sustain_release,
            wave: p.wave,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotStatus {
    Free,
    KeyOn,
}

#[derive(Debug, Clone)]
struct Slot {
    status: SlotStatus,
    four_op: bool,
    /// 實體聲部，`-1` 表示尚未配到。
    voice: i8,
    channel: u8,
    keynum: u8,
    note: u8,
    transpose: i8,
    velocity: u8,
    sustained: bool,
    update: u8,
    /// KON 位元（`S_BLOCK` 的 bit 5）。
    key_on: bool,
    /// 上一次寫入 `0xB0` 的值，供快速 Note Off 使用。
    kbf_shadow: u8,
    /// 位元 0：第一組的連接；位元 1：第二組的連接（4-op）。
    fbc: u8,
    /// 第一組的回授位元（`fb_c & 0x0E`）。
    feedback: u8,
    ops: [OpState; 4],
    /// 哪些運算元要依音量縮放，位元 `n` 對應 `ops[n]`。
    scale: u8,
}

impl Slot {
    fn free() -> Self {
        Self {
            status: SlotStatus::Free,
            four_op: false,
            voice: -1,
            channel: 0,
            keynum: 0,
            note: 0,
            transpose: 0,
            velocity: 0,
            sustained: false,
            update: 0,
            key_on: false,
            kbf_shadow: 0,
            fbc: 0,
            feedback: 0,
            ops: [OpState::default(); 4],
            scale: 0,
        }
    }
}

/// AIL Yamaha 驅動。
#[derive(Debug)]
pub struct Driver {
    bank: Arc<Bank>,
    mode: ChipMode,
    chans: [ChannelState; NUM_CHANS],
    slots: Vec<Slot>,
    /// 每個實體聲部目前屬於哪個 MIDI 聲道，`-1` 表示空閒。
    voice_channel: Vec<i8>,
    /// 每個 MIDI 聲道目前占用的聲部數。
    midi_voices: [u8; NUM_CHANS],
    rover_2op: i32,
    rover_4op: i32,
    conn_shadow: u8,
}

impl Driver {
    /// 建立驅動。聲部數依 `bank.mode()`：OPL2 為 9，OPL3 為 18。呼叫 [`Driver::reset`] 前不會寫暫存器。
    pub fn new(bank: Arc<Bank>) -> Self {
        let mode = bank.mode();
        let (voices, slots) = match mode {
            ChipMode::Opl2 => (NUM_VOICES_OPL2, NUM_SLOTS_OPL2),
            ChipMode::Opl3 => (NUM_VOICES_OPL3, NUM_SLOTS_OPL3),
        };
        Self {
            bank,
            mode,
            chans: [ChannelState::default(); NUM_CHANS],
            slots: vec![Slot::free(); slots],
            voice_channel: vec![-1; voices],
            midi_voices: [0; NUM_CHANS],
            rover_2op: -1,
            rover_4op: -1,
            conn_shadow: 0,
        }
    }

    /// 晶片模式。
    pub fn mode(&self) -> ChipMode {
        self.mode
    }

    /// 實體聲部總數。
    pub fn voice_count(&self) -> usize {
        self.voice_channel.len()
    }

    /// 目前有音在響的 slot 數。
    pub fn active_notes(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| s.status != SlotStatus::Free)
            .count()
    }

    fn is_opl3(&self) -> bool {
        self.mode == ChipMode::Opl3
    }

    /// 重設晶片暫存器與驅動狀態，並套用 AIL 的聲道預設值（`reset_synth`、`init_synth`、`init_driver`）。
    pub fn reset(&mut self, out: &mut dyn RegisterSink) {
        // reset_synth：OPL3 先開 NEW 位元、全部 2-op，再依預設表初始化每個暫存器。
        if self.is_opl3() {
            out.write_register(0x105, 0x01);
            out.write_register(0x104, 0x00);
        }
        self.conn_shadow = 0;
        for reg in 0x01u16..=0xF5 {
            out.write_register(reg, init_value(reg, false));
        }
        if self.is_opl3() {
            for reg in 0x101u16..=0x1F5 {
                out.write_register(reg, init_value(reg, true));
            }
        }

        // init_synth
        self.chans = [ChannelState::default(); NUM_CHANS];
        for s in &mut self.slots {
            *s = Slot::free();
        }
        self.voice_channel.fill(-1);
        self.midi_voices = [0; NUM_CHANS];
        self.rover_2op = -1;
        self.rover_4op = -1;

        // init_driver：各聲道的控制器預設值與 Roland 風格的預設音色。
        for ch in 0..NUM_CHANS as u8 {
            for (cc, val) in [
                (CC_PART_VOLUME, 127),
                (CC_MODULATION, 0),
                (CC_PANPOT, 64),
                (CC_EXPRESSION, 127),
                (CC_SUSTAIN, 0),
                (CC_PATCH_BANK_SEL, 0),
                (CC_VOICE_PROTECT, 0),
            ] {
                self.send(ChannelMessage::controller(ch, cc, val), out);
            }
        }
        const PRG_DEFAULT: [u8; 8] = [68, 48, 95, 78, 41, 3, 110, 122];
        for ch in 0..NUM_CHANS as u8 {
            self.send(ChannelMessage::pitch_bend(ch, 0x00, 0x40), out);
            if let Some(&p) = PRG_DEFAULT.get(usize::from(ch)) {
                self.send(ChannelMessage::program(ch, p), out);
            }
        }
    }

    /// 全部音符立刻放開（Key Off 並釋放聲部），聲道狀態不變。
    pub fn silence(&mut self, out: &mut dyn RegisterSink) {
        for si in 0..self.slots.len() {
            if self.slots[si].status != SlotStatus::Free {
                self.release_voice(si, out);
                self.slots[si].status = SlotStatus::Free;
            }
        }
    }

    /// 處理一個 MIDI 聲道訊息（`send_MIDI_message`）。
    pub fn send(&mut self, msg: ChannelMessage, out: &mut dyn RegisterSink) {
        let chan = usize::from(msg.channel());
        let d1 = msg.data1 & 0x7F;
        let d2 = msg.data2 & 0x7F;
        match msg.status & 0xF0 {
            0x80 => self.note_off(chan, d1, out),
            0x90 => {
                if d2 == 0 {
                    self.note_off(chan, d1, out);
                } else {
                    self.note_on(chan, d1, d2, out);
                }
            }
            0xB0 => self.control_change(chan, d1, d2, out),
            0xC0 => {
                let bank = self.chans[chan].bank;
                self.chans[chan].timbre = self.bank.timbre(d1, bank).copied();
            }
            0xE0 => {
                self.chans[chan].pitch_lsb = d1;
                self.chans[chan].pitch_msb = d2;
                self.flag_updates(chan, U_FREQ, out);
            }
            _ => {}
        }
    }

    fn control_change(&mut self, chan: usize, cc: u8, val: u8, out: &mut dyn RegisterSink) {
        match cc {
            CC_PATCH_BANK_SEL => self.chans[chan].bank = val,
            CC_VOICE_PROTECT => self.chans[chan].voice_protect = val,
            CC_MODULATION => {
                self.chans[chan].modulation = val;
                self.flag_updates(chan, U_AVEKM, out);
            }
            CC_PART_VOLUME => {
                self.chans[chan].volume = val;
                self.flag_updates(chan, U_KSLTL, out);
            }
            CC_EXPRESSION => {
                self.chans[chan].expression = val;
                self.flag_updates(chan, U_KSLTL, out);
            }
            CC_PANPOT => {
                self.chans[chan].pan = val;
                // OPL3 的立體聲由 0xC0 控制。YM3812 版的 AIL 沒有 pan 旗標，會落到前一個
                // 控制器的 U_KSLTL，等於重寫一次音量，無害。
                let flag = if self.is_opl3() { U_FBC } else { U_KSLTL };
                self.flag_updates(chan, flag, out);
            }
            CC_SUSTAIN => {
                self.chans[chan].sustain = val;
                if val < 64 {
                    self.release_sustain(chan, out);
                }
            }
            CC_RESET_ALL_CTRLS => {
                self.chans[chan].sustain = 0;
                self.release_sustain(chan, out);
                self.chans[chan].modulation = 0;
                self.chans[chan].expression = 127;
                self.chans[chan].pitch_lsb = 0x00;
                self.chans[chan].pitch_msb = 0x40;
                self.flag_updates(chan, U_AVEKM | U_KSLTL | U_FREQ, out);
            }
            CC_ALL_NOTES_OFF => {
                for si in 0..self.slots.len() {
                    let s = &self.slots[si];
                    if s.status == SlotStatus::KeyOn && usize::from(s.channel) == chan {
                        // AIL 以 `S_note` 而不是 `S_keynum` 比對。
                        let note = s.note;
                        self.note_off(chan, note, out);
                    }
                }
            }
            CC_DATA_MSB => self.chans[chan].range = val,
            _ => {}
        }
    }

    /// 把 `flags` 標到該聲道所有使用中的 slot，立刻更新硬體。
    fn flag_updates(&mut self, chan: usize, flags: u8, out: &mut dyn RegisterSink) {
        if flags == 0 {
            return;
        }
        for si in 0..self.slots.len() {
            if self.slots[si].status != SlotStatus::Free
                && usize::from(self.slots[si].channel) == chan
            {
                self.slots[si].update |= flags;
                self.update_voice(si, out);
            }
        }
    }

    fn release_sustain(&mut self, chan: usize, out: &mut dyn RegisterSink) {
        for si in 0..self.slots.len() {
            let s = &self.slots[si];
            if s.status != SlotStatus::Free && usize::from(s.channel) == chan && s.sustained {
                let note = s.note;
                self.note_off(chan, note, out);
            }
        }
    }

    fn note_off(&mut self, chan: usize, key: u8, out: &mut dyn RegisterSink) {
        for si in 0..self.slots.len() {
            let s = &self.slots[si];
            if s.status != SlotStatus::KeyOn || s.keynum != key || usize::from(s.channel) != chan {
                continue;
            }
            if self.chans[chan].sustain >= 64 {
                self.slots[si].sustained = true;
                continue;
            }
            self.release_voice(si, out);
            self.slots[si].status = SlotStatus::Free;
        }
    }

    fn note_on(&mut self, chan: usize, key: u8, velocity: u8, out: &mut dyn RegisterSink) {
        // 打擊樂聲道（索引 9）逐 note 找 bank 127 的音色。
        let timbre = if chan == 9 {
            self.bank.timbre(key, PERCUSSION_BANK).copied()
        } else {
            self.chans[chan].timbre
        };
        let Some(timbre) = timbre else { return };
        let Some(si) = self.slots.iter().position(|s| s.status == SlotStatus::Free) else {
            return; // 沒有虛擬聲部
        };

        let (note, transpose) = if chan == 9 {
            (timbre.transpose, 0)
        } else {
            (key, timbre.transpose_signed())
        };

        let mut slot = Slot::free();
        slot.status = SlotStatus::KeyOn;
        slot.channel = chan as u8;
        slot.keynum = key;
        slot.note = note;
        slot.transpose = transpose;
        slot.velocity = VEL_GRAPH[usize::from(velocity >> 3)];
        slot.key_on = true;
        slot.update = U_ALL_REGS;
        Self::setup_timbre(&mut slot, &timbre);
        slot.four_op = timbre.is_four_op() && self.is_opl3();
        if slot.four_op {
            Self::setup_second_pair(&mut slot, &timbre);
        }
        self.slots[si] = slot;
        self.assign_voice(si, out);
    }

    /// `BNK_phase`：把第一組運算元與連接、回授解碼進 slot。
    fn setup_timbre(slot: &mut Slot, t: &Timbre) {
        slot.feedback = t.feedback_connection & 0x0E;
        slot.fbc = t.feedback_connection & 0x01;
        slot.ops[0] = OpState::from_params(&t.modulator);
        slot.ops[1] = OpState::from_params(&t.carrier);
        // 2-op：載波器永遠縮放，調變器只在加法連接時縮放。
        slot.scale = slot.fbc | 0b10;
    }

    /// `OPL_phase`：4-op 的第二組與連接組合。
    fn setup_second_pair(slot: &mut Slot, t: &Timbre) {
        let Some(sp) = t.second_pair else { return };
        slot.fbc |= (t.feedback_connection & 0x80) >> 6;
        let idx = usize::from(slot.fbc);
        slot.scale = CARRIER_01[idx] | (CARRIER_23[idx] << 2);
        slot.ops[2] = OpState::from_params(&sp.modulator);
        slot.ops[3] = OpState::from_params(&sp.carrier);
    }

    /// `assign_voice`：循環找空閒聲部，找不到時依優先權搶。
    fn assign_voice(&mut self, si: usize, out: &mut dyn RegisterSink) {
        if self.slots[si].four_op {
            let mut tried = 0usize;
            let mut di = self.rover_4op;
            loop {
                if tried == OP4_VOICE.len() {
                    self.update_priority(out);
                    return;
                }
                tried += 1;
                di += 1;
                if di as usize == OP4_VOICE.len() {
                    di = 0;
                }
                self.rover_4op = di;
                let base = OP4_VOICE[di as usize];
                if self.voice_channel[base] == -1 && self.voice_channel[base + 3] == -1 {
                    let ch = self.slots[si].channel;
                    self.slots[si].voice = base as i8;
                    self.midi_voices[usize::from(ch)] += 1;
                    self.voice_channel[base] = ch as i8;
                    self.voice_channel[base + 3] = ch as i8;
                    break;
                }
            }
        } else {
            let n = self.voice_channel.len() as i32;
            let mut tried = 0;
            let mut bx = self.rover_2op;
            loop {
                if tried == n {
                    self.update_priority(out);
                    return;
                }
                tried += 1;
                bx += 1;
                if bx == n {
                    bx = 0;
                }
                self.rover_2op = bx;
                if self.voice_channel[bx as usize] == -1 {
                    let ch = self.slots[si].channel;
                    self.slots[si].voice = bx as i8;
                    self.midi_voices[usize::from(ch)] += 1;
                    self.voice_channel[bx as usize] = ch as i8;
                    break;
                }
            }
        }
        self.slots[si].update = U_ALL_REGS;
        self.update_voice(si, out);
    }

    /// `release_voice`：Key Off 並釋放聲部。BNK／OPL3 音色的 slot 同時釋放。
    fn release_voice(&mut self, si: usize, out: &mut dyn RegisterSink) {
        if self.slots[si].voice == -1 {
            return;
        }
        self.slots[si].key_on = false;
        self.slots[si].update |= U_FREQ;
        self.update_voice(si, out);

        let voice = self.slots[si].voice as usize;
        let ch = usize::from(self.slots[si].channel);
        self.midi_voices[ch] = self.midi_voices[ch].saturating_sub(1);
        if self.slots[si].four_op {
            self.voice_channel[voice + 3] = -1;
        }
        self.voice_channel[voice] = -1;
        self.slots[si].voice = -1;
        self.slots[si].status = SlotStatus::Free;
    }

    /// `update_priority`：聲部不足時，把最低優先權的聲部搶給新音。
    fn update_priority(&mut self, out: &mut dyn RegisterSink) {
        let n = self.slots.len();
        let mut prio = vec![0u32; n];
        let mut slot_cnt = 0usize;
        for si in 0..n {
            if self.slots[si].status == SlotStatus::Free {
                continue;
            }
            slot_cnt += 1;
            let ch = usize::from(self.slots[si].channel);
            let base = if self.chans[ch].voice_protect >= 64 {
                0xFFFF
            } else {
                BNK_PRIORITY
            };
            prio[si] = base.saturating_sub(u32::from(self.midi_voices[ch]));
        }

        while slot_cnt != 0 {
            let mut hi_unvoiced = 0u32;
            let mut lo_voiced = 0xFFFFu32;
            let mut lo_voiced_4op = 0xFFFFu32;
            let (mut high_p, mut low_p, mut low_4_p) = (usize::MAX, usize::MAX, usize::MAX);
            for si in 0..n {
                if self.slots[si].status == SlotStatus::Free {
                    continue;
                }
                let di = prio[si];
                let v = self.slots[si].voice;
                if v < 0 {
                    if di < hi_unvoiced {
                        continue;
                    }
                    hi_unvoiced = di;
                    high_p = si;
                    continue;
                }
                if OP4_BASE[v as usize] && di <= lo_voiced_4op {
                    lo_voiced_4op = di;
                    low_4_p = si;
                }
                if di > lo_voiced {
                    continue;
                }
                lo_voiced = di;
                low_p = si;
            }

            if hi_unvoiced < lo_voiced
                || hi_unvoiced == 0
                || high_p == usize::MAX
                || low_p == usize::MAX
            {
                return;
            }
            let mut victim = low_p;
            if self.slots[high_p].four_op {
                if low_4_p == usize::MAX {
                    return;
                }
                victim = low_4_p;
                if !self.slots[victim].four_op {
                    // 4-op 要吃兩個 2-op 聲部：把占用另一半的 slot 也放掉。
                    let alt = ALT_VOICE[self.slots[victim].voice as usize];
                    if let Some(other) = (0..n).find(|&di| {
                        self.slots[di].status != SlotStatus::Free
                            && i16::from(self.slots[di].voice) == i16::from(alt)
                    }) {
                        self.release_voice(other, out);
                    }
                }
            }

            let voice = self.slots[victim].voice;
            if voice < 0 {
                return;
            }
            self.release_voice(victim, out);

            let ch = self.slots[high_p].channel;
            self.slots[high_p].voice = voice;
            self.midi_voices[usize::from(ch)] += 1;
            self.voice_channel[voice as usize] = ch as i8;
            if self.slots[high_p].four_op {
                self.voice_channel[voice as usize + 3] = ch as i8;
            }
            self.slots[high_p].update = U_ALL_REGS;
            self.update_voice(high_p, out);
            slot_cnt -= 1;
        }
    }

    fn composite_volume(&self, s: &Slot) -> u32 {
        let c = &self.chans[usize::from(s.channel)];
        let v = ail_mul(u32::from(c.volume), u32::from(c.expression));
        ail_mul(v, u32::from(s.velocity))
    }

    /// `update_voice`：只更新 `slot.update` 內標記的暫存器群組。
    fn update_voice(&mut self, si: usize, out: &mut dyn RegisterSink) {
        if self.slots[si].voice < 0 {
            return;
        }
        let voice = self.slots[si].voice as usize;
        let flags = self.slots[si].update;
        let vol = if flags & U_KSLTL != 0 {
            self.composite_volume(&self.slots[si])
        } else {
            0
        };
        let opl3 = self.is_opl3();

        if opl3 {
            let dl = CONN_SEL[voice];
            if self.slots[si].four_op {
                let cl = self.conn_shadow | dl;
                if cl != self.conn_shadow {
                    self.conn_shadow = cl;
                    out.write_register(0x104, cl);
                }
            } else {
                let cl = self.conn_shadow & !dl;
                if cl != self.conn_shadow {
                    self.conn_shadow = cl;
                    out.write_register(0x104, cl);
                    // 4-op 聲部退回 2-op：把另一半靜音。
                    let alt = ALT_VOICE[voice];
                    if alt >= 0 {
                        let alt = alt as usize;
                        out.write_register(op_reg(0x80, alt, false), 0x0F);
                        out.write_register(op_reg(0x80, alt, true), 0x0F);
                        out.write_register(voice_reg(0xB0, alt), 0);
                    }
                }
            }
        }

        let chan = usize::from(self.slots[si].channel);
        let pan = self.chans[chan].pan;
        let modulation = self.chans[chan].modulation;
        let s = &self.slots[si];

        // 第二組（4-op 的 voice + 3）先寫。
        if s.four_op {
            self.write_pair(s, 1, voice + 3, flags, vol, pan, modulation, out);
        }
        let shadow = self.write_pair(s, 0, voice, flags, vol, pan, modulation, out);
        if let Some(v) = shadow {
            self.slots[si].kbf_shadow = v;
        }
        self.slots[si].update = 0;
    }

    /// 寫一組運算元。`pair` 為 0 或 1；`voice` 是此組使用的實體聲部。
    #[allow(clippy::too_many_arguments)]
    fn write_pair(
        &self,
        s: &Slot,
        pair: usize,
        voice: usize,
        flags: u8,
        vol: u32,
        pan: u8,
        modulation: u8,
        out: &mut dyn RegisterSink,
    ) -> Option<u8> {
        let m = &s.ops[pair * 2];
        let c = &s.ops[pair * 2 + 1];
        let scale_m = s.scale >> (pair * 2) & 1 != 0;
        let scale_c = s.scale >> (pair * 2 + 1) & 1 != 0;

        if flags & U_AVEKM != 0 {
            let vib = if modulation >= 64 { 0x40 } else { 0 };
            out.write_register(op_reg(0x20, voice, false), m.mult | vib | m.avekm_hi);
            out.write_register(op_reg(0x20, voice, true), c.mult | vib | c.avekm_hi);
        }
        if flags & U_KSLTL != 0 {
            let lm = if scale_m {
                u32::from(m.level) * vol / 127
            } else {
                u32::from(m.level)
            };
            out.write_register(op_reg(0x40, voice, false), ((!lm as u8) & 0x3F) | m.ksl);
            let lc = if scale_c {
                u32::from(c.level) * vol / 127
            } else {
                u32::from(c.level)
            };
            out.write_register(op_reg(0x40, voice, true), ((!lc as u8) & 0x3F) | c.ksl);
        }
        if flags & U_ADSR != 0 {
            out.write_register(op_reg(0x60, voice, false), m.attack_decay);
            out.write_register(op_reg(0x60, voice, true), c.attack_decay);
            out.write_register(op_reg(0x80, voice, false), m.sustain_release);
            out.write_register(op_reg(0x80, voice, true), c.sustain_release);
        }
        if flags & U_WS != 0 {
            out.write_register(op_reg(0xE0, voice, true), c.wave);
            out.write_register(op_reg(0xE0, voice, false), m.wave);
        }
        if flags & U_FBC != 0 {
            let (fb, conn) = if pair == 0 {
                (s.feedback, s.fbc & 1)
            } else {
                (0, (s.fbc >> 1) & 1)
            };
            let mut v = fb | conn;
            if self.is_opl3() {
                v |= 0x30;
                if pan <= R_PAN_THRESH {
                    v &= !0x10; // 只留右聲道（SB Pro 2 的 CHA 為左）
                } else if pan >= L_PAN_THRESH {
                    v &= !0x20;
                }
            }
            out.write_register(voice_reg(0xC0, voice), v);
        }
        if flags & U_FREQ != 0 && pair == 0 {
            if s.key_on {
                let ch = &self.chans[usize::from(s.channel)];
                let (lo, hi) =
                    ail_frequency(s.note, s.transpose, ch.pitch_lsb, ch.pitch_msb, ch.range);
                out.write_register(voice_reg(0xA0, voice), lo);
                out.write_register(voice_reg(0xB0, voice), hi | 0x20);
                // 含 KON 位元的值，Note Off 時取來清除 KON。
                return Some(hi | 0x20);
            }
            out.write_register(voice_reg(0xB0, voice), s.kbf_shadow & 0xDF);
        }
        None
    }
}

/// 把 `0xA0`、`0xB0`、`0xC0` 之類每聲部一個的暫存器位址算出來。
fn voice_reg(base: u8, voice: usize) -> u16 {
    let array = (voice / 9) as u16;
    (array << 8) | u16::from(base + (voice % 9) as u8)
}

/// 每運算元的暫存器位址。`carrier` 為 `true` 時取載波器。
fn op_reg(base: u8, voice: usize, carrier: bool) -> u16 {
    let array = (voice / 9) as u16;
    let off = OP_OFFSET[voice % 9] + if carrier { 3 } else { 0 };
    (array << 8) | u16::from(base + off)
}

/// 初始化暫存器表（`array0_init`、`array1_init`）。
fn init_value(reg: u16, second: bool) -> u8 {
    let r = (reg & 0xFF) as u8;
    match r {
        0x01 if !second => 0x20,
        0x04 if !second => 0x60,
        0x05 if second => 0x01,
        0x20..=0x35 => 1,
        0x40..=0x55 => 63,
        0x60..=0x75 => 255,
        0x80..=0x95 => 15,
        0xBD if !second => DEF_AV_DEPTH,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::tests::{build_gtl, timbre2, timbre4};

    fn bank3() -> Arc<Bank> {
        // 旋律 patch 0 與 1、打擊樂 note 0x26。patch 0 的連接位元為 1（加成），patch 1 為 0。
        let gtl = build_gtl(&[
            (0, 0, timbre2(0, 1)),
            (1, 0, timbre2(12, 0)),
            (68, 0, timbre2(0, 0)),
            (0x26, PERCUSSION_BANK, timbre2(0x30, 0)),
        ]);
        Arc::new(Bank::parse(&gtl, ChipMode::Opl3).unwrap())
    }

    fn driver() -> (Driver, Vec<(u16, u8)>) {
        let mut d = Driver::new(bank3());
        let mut w = Vec::new();
        d.reset(&mut w);
        w.clear();
        (d, w)
    }

    #[test]
    fn reset_writes_initial_register_map() {
        let mut d = Driver::new(bank3());
        let mut w: Vec<(u16, u8)> = Vec::new();
        d.reset(&mut w);
        // 開頭：OPL3 NEW 位元，再回到 2-op 模式。
        assert_eq!(w[0], (0x105, 1));
        assert_eq!(w[1], (0x104, 0));
        assert!(w.contains(&(0x01, 0x20)));
        assert!(w.contains(&(0x04, 0x60)));
        assert!(w.contains(&(0xBD, 0xC0)));
        assert!(w.contains(&(0x40, 63)));
        assert!(w.contains(&(0x60, 255)));
        assert!(w.contains(&(0x80, 15)));
        assert!(w.contains(&(0x155, 63)));
        assert_eq!(d.voice_count(), 18);
    }

    #[test]
    fn frequency_matches_known_pitches() {
        // 中央 C（MIDI 60）。AIL 的音高折算：note-24 = 36，再 +12 = 48（半音序號），八度 4，
        // 表內第 0 格 0x2b2 + 該八度減一 = block 3。
        // A4（69）= 440 Hz 對應 F-Number 與 block 的組合：以 f = fnum * 49716 / 2^(20-block) 驗算。
        for (note, hz) in [
            (60u8, 261.63f64),
            (69, 440.0),
            (72, 523.25),
            (48, 130.81),
            (84, 1046.5),
        ] {
            let (lo, hi) = ail_frequency(note, 0, 0, 0x40, 2);
            let fnum = (u32::from(hi & 3) << 8) | u32::from(lo);
            let block = u32::from(hi >> 2) & 7;
            let f = f64::from(fnum) * 49716.0 / f64::from(1u32 << (20 - block));
            assert!(
                (f / hz - 1.0).abs() < 0.01,
                "note {note}: {f} Hz != {hz} Hz"
            );
        }
    }

    #[test]
    fn frequency_bend_up_and_down() {
        let (lo0, hi0) = ail_frequency(60, 0, 0, 0x40, 12);
        // 彈音輪全上：+12 半音就是整整升一個八度，block 加 1、F-Number 相同或相差 1 內。
        let (lo1, hi1) = ail_frequency(60, 0, 0x7F, 0x7F, 12);
        let f = |lo: u8, hi: u8| {
            let fnum = (u32::from(hi & 3) << 8) | u32::from(lo);
            f64::from(fnum) * f64::from(1u32 << ((hi >> 2) & 7))
        };
        let ratio = f(lo1, hi1) / f(lo0, hi0);
        assert!((ratio - 2.0).abs() < 0.02, "ratio {ratio}");
        let (lo2, hi2) = ail_frequency(60, 0, 0, 0, 12);
        let ratio = f(lo2, hi2) / f(lo0, hi0);
        assert!((ratio - 0.5).abs() < 0.01, "ratio {ratio}");
    }

    #[test]
    fn frequency_never_panics_over_full_range() {
        for note in 0..=127u8 {
            for t in [-60i8, -12, 0, 12, 60] {
                for (l, m) in [(0u8, 0u8), (0, 0x40), (0x7F, 0x7F)] {
                    for r in [0u8, 2, 12, 127] {
                        let (_, hi) = ail_frequency(note, t, l, m, r);
                        assert!(hi >> 2 <= 7);
                    }
                }
            }
        }
    }

    #[test]
    fn note_on_writes_operator_registers_then_keys_on_last() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 127), &mut w);
        assert!(!w.is_empty());
        // 最後兩筆是 A0、B0，B0 帶 KON。
        let n = w.len();
        let (reg_a, _) = w[n - 2];
        let (reg_b, val_b) = w[n - 1];
        assert_eq!(reg_a & 0xF0, 0xA0);
        assert_eq!(reg_b & 0xF0, 0xB0);
        assert_ne!(val_b & 0x20, 0, "KON");
        // 聲部 0：調變器 0x20、載波器 0x23。
        assert!(w.iter().any(|&(r, _)| r == 0x20));
        assert!(w.iter().any(|&(r, _)| r == 0x23));
        // 連接位元 0（FM）：載波器縮放，調變器等級保持 TL。patch 1 的 mod TL = 0x10 → 0x10。
        assert!(w.contains(&(0x40, 0x10)));
        assert_eq!(d.active_notes(), 1);
    }

    #[test]
    fn transpose_and_percussion_key() {
        // patch 1 的 transpose = +12：與直接送 key 72 的 patch 68（transpose 0）同音高。
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 100), &mut w);
        let a = w.iter().rev().take(2).copied().collect::<Vec<_>>();
        let (mut d2, mut w2) = driver();
        d2.send(ChannelMessage::program(0, 68), &mut w2);
        d2.send(ChannelMessage::note_on(0, 72, 100), &mut w2);
        let b = w2.iter().rev().take(2).copied().collect::<Vec<_>>();
        assert_eq!(a[0].1, b[0].1);
        assert_eq!(a[1].1, b[1].1);
        // 打擊樂：聲道 9、key 0x26，音高取自音色 transpose 欄 0x30（48）。
        let (mut d3, mut w3) = driver();
        d3.send(ChannelMessage::note_on(9, 0x26, 100), &mut w3);
        let (lo, hi) = ail_frequency(0x30, 0, 0, 0x40, 12);
        let n = w3.len();
        assert_eq!(w3[n - 2].1, lo);
        assert_eq!(w3[n - 1].1, hi | 0x20);
        // 沒有音色的打擊樂 note 不發聲。
        let (mut d4, mut w4) = driver();
        d4.send(ChannelMessage::note_on(9, 0x27, 100), &mut w4);
        assert!(w4.is_empty());
    }

    #[test]
    fn note_off_keys_off_and_frees_voice() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 100), &mut w);
        w.clear();
        d.send(ChannelMessage::note_off(0, 60), &mut w);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].0 & 0xF0, 0xB0);
        assert_eq!(w[0].1 & 0x20, 0, "KON 已清除");
        assert_eq!(d.active_notes(), 0);
        // 力度 0 的 Note On 等同 Note Off。
        d.send(ChannelMessage::note_on(0, 61, 100), &mut w);
        w.clear();
        d.send(ChannelMessage::note_on(0, 61, 0), &mut w);
        assert_eq!(d.active_notes(), 0);
    }

    #[test]
    fn voices_are_assigned_round_robin() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        let mut voices = Vec::new();
        for k in 0..4u8 {
            w.clear();
            d.send(ChannelMessage::note_on(0, 60 + k, 100), &mut w);
            let b0 = w.iter().rev().find(|&&(r, _)| r & 0xF0 == 0xB0).unwrap().0;
            voices.push(b0 & 0x0F);
            d.send(ChannelMessage::note_off(0, 60 + k), &mut w);
        }
        // 放開後仍往後走，不立刻重用同一聲部。
        assert_eq!(voices, vec![0, 1, 2, 3]);
    }

    #[test]
    fn eighteen_voices_then_steal() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::program(1, 1), &mut w);
        for k in 0..18u8 {
            d.send(ChannelMessage::note_on(0, 40 + k, 100), &mut w);
        }
        assert_eq!(d.active_notes(), 18);
        // 第 19 個音來自另一個聲道，此時聲道 0 占 18 個聲部，應搶其一。
        d.send(ChannelMessage::note_on(1, 80, 100), &mut w);
        assert_eq!(d.active_notes(), 18);
        // 搶走後聲道 1 的音有聲部。
        d.send(ChannelMessage::note_off(1, 80), &mut w);
        assert_eq!(d.active_notes(), 17);
    }

    #[test]
    fn sustain_pedal_defers_note_off() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::controller(0, CC_SUSTAIN, 127), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 100), &mut w);
        d.send(ChannelMessage::note_off(0, 60), &mut w);
        assert_eq!(d.active_notes(), 1);
        d.send(ChannelMessage::controller(0, CC_SUSTAIN, 0), &mut w);
        assert_eq!(d.active_notes(), 0);
    }

    #[test]
    fn volume_scales_carrier_level() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 127), &mut w);
        // 聲部 0 的載波器等級暫存器 0x43。patch 的 car TL = 0（最大聲）。
        let level = |w: &[(u16, u8)]| w.iter().rev().find(|&&(r, _)| r == 0x43).unwrap().1 & 0x3F;
        let full = level(&w);
        w.clear();
        d.send(ChannelMessage::controller(0, CC_PART_VOLUME, 40), &mut w);
        let quiet = level(&w);
        assert!(
            quiet > full,
            "音量降低時 TL（衰減量）應增加：{full} -> {quiet}"
        );
        // 0 音量：TL 為 63（最小聲）。
        w.clear();
        d.send(ChannelMessage::controller(0, CC_PART_VOLUME, 0), &mut w);
        assert_eq!(level(&w), 63);
    }

    #[test]
    fn pan_selects_output_side() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::controller(0, CC_PANPOT, 0), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 127), &mut w);
        let c0 = |w: &[(u16, u8)]| w.iter().rev().find(|&&(r, _)| r == 0xC0).unwrap().1;
        assert_eq!(c0(&w) & 0x30, 0x20, "pan 最左以下：只有 CHB（右）");
        w.clear();
        d.send(ChannelMessage::controller(0, CC_PANPOT, 127), &mut w);
        assert_eq!(c0(&w) & 0x30, 0x10);
        w.clear();
        d.send(ChannelMessage::controller(0, CC_PANPOT, 64), &mut w);
        assert_eq!(c0(&w) & 0x30, 0x30);
    }

    #[test]
    fn modulation_wheel_sets_vibrato_bit() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 127), &mut w);
        w.clear();
        d.send(ChannelMessage::controller(0, CC_MODULATION, 100), &mut w);
        let v = w.iter().find(|&&(r, _)| r == 0x20).unwrap().1;
        assert_ne!(v & 0x40, 0);
        w.clear();
        d.send(ChannelMessage::controller(0, CC_MODULATION, 0), &mut w);
        let v = w.iter().find(|&&(r, _)| r == 0x20).unwrap().1;
        // 音色 patch 1 的 mod avekm = 0x21，沒有 VIB。
        assert_eq!(v & 0x40, 0);
    }

    #[test]
    fn four_op_uses_connection_select_and_second_array_pair() {
        let gtl = build_gtl(&[(7, 0, timbre4(0))]);
        let bank = Arc::new(Bank::parse(&gtl, ChipMode::Opl3).unwrap());
        let mut d = Driver::new(bank);
        let mut w: Vec<(u16, u8)> = Vec::new();
        d.reset(&mut w);
        w.clear();
        // 預設程式 68 不在庫內，換成 7。
        d.send(ChannelMessage::program(0, 7), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 100), &mut w);
        assert_eq!(w[0], (0x104, 0x01), "第一個 4-op 聲部打開連接選擇位元 0");
        // 第二組在聲部 3：調變器 0x28、載波器 0x2B。
        assert!(w.iter().any(|&(r, _)| r == 0x28));
        assert!(w.iter().any(|&(r, _)| r == 0x2B));
        // KON 只寫在聲部 0。
        assert!(w.iter().any(|&(r, v)| r == 0xB0 && v & 0x20 != 0));
        assert!(!w.iter().any(|&(r, v)| r == 0xB3 && v & 0x20 != 0));
        assert_eq!(d.active_notes(), 1);
        // 放開後聲部全釋放。
        d.send(ChannelMessage::note_off(0, 60), &mut w);
        assert_eq!(d.active_notes(), 0);
    }

    #[test]
    fn opl2_mode_has_nine_voices_and_no_stereo() {
        let gtl = build_gtl(&[(1, 0, timbre2(0, 0))]);
        let bank = Arc::new(Bank::parse(&gtl, ChipMode::Opl2).unwrap());
        let mut d = Driver::new(bank);
        let mut w: Vec<(u16, u8)> = Vec::new();
        d.reset(&mut w);
        assert_eq!(d.voice_count(), 9);
        assert!(!w.iter().any(|&(r, _)| r >= 0x100), "OPL2 不寫第二組暫存器");
        w.clear();
        d.send(ChannelMessage::program(0, 1), &mut w);
        d.send(ChannelMessage::note_on(0, 60, 100), &mut w);
        let c0 = w.iter().find(|&&(r, _)| r == 0xC0).unwrap().1;
        assert_eq!(c0 & 0x30, 0, "OPL2 不設立體聲位元");
    }

    #[test]
    fn silence_releases_everything() {
        let (mut d, mut w) = driver();
        d.send(ChannelMessage::program(0, 1), &mut w);
        for k in 0..5u8 {
            d.send(ChannelMessage::note_on(0, 50 + k, 100), &mut w);
        }
        d.silence(&mut w);
        assert_eq!(d.active_notes(), 0);
    }
}
