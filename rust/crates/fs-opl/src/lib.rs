// SPDX-License-Identifier: GPL-3.0-or-later
//! XMI 音樂合成。取代 C++ 版的 libADLMIDI（Nuked OPL3、bank 19）。
//!
//! 純 Rust，不連結任何 C／C++ 函式庫。管線：
//!
//! ```text
//! XMI 檔 ──▶ xmi（解析）──▶ sequencer（120 Hz tick、音符持續時間、For／Next 迴圈）
//!                                  │ MIDI 聲道訊息
//! SAMPLE.OPL ──▶ bank（GTL）──▶ driver（AIL Yamaha 驅動：聲部配置、音量、音高、pan）
//!                                  │ OPL3 暫存器寫入
//!                          nuked-opl3（Nuked-OPL3 1.8 的 Rust 移植）──▶ PCM
//! ```
//!
//! 公開入口是 [`MusicPlayer`]。依據與已知差異：
//!
//! - 檔案格式與驅動語意依 John Miles 公開的 AIL V2.14 原始碼（`XMIDI.ASM`、`YAMAHA.INC`；
//!   2000-05-26 起為 open-source freeware，可供任何人為任何目的使用）。
//! - libADLMIDI 的 bank 19（`AIL (Syndicate) :MT-32:`）是極道梟雄原版 `SAMPLE.OPL` 轉成它自己
//!   的格式後內嵌的；這裡直接讀玩家自備的 GTL，repo 不收任何音色資料。
//! - 與 libADLMIDI 不同之處：聲部配置照 AIL 的循環配置而不是 libADLMIDI 的 channel allocator；
//!   XMI 轉 MIDI 的步驟省略，序列器直接依 AIL 的服務迴圈運作；時間基準固定為每秒 120 tick，
//!   檔內的 tempo meta 不影響速度。晶片取樣率轉換用 Nuked 的線性內插。

pub mod bank;
pub mod driver;
pub mod player;
pub mod sequencer;
pub mod xmi;

pub use bank::{Bank, BankError, ChipMode};
pub use driver::{ChannelMessage, Driver, RegisterSink};
pub use player::{MusicPlayer, PlayState, PlayerError};
pub use sequencer::{Sequencer, Timeline, TimelineEvent};
pub use xmi::{XmiError, XmiEvent, XmiFile, XmiSong};
