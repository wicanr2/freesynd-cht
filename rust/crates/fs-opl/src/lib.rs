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
//! 公開入口是 [`MusicPlayer`]。
//!
//! # 依據
//!
//! - 檔案格式與驅動語意依 John Miles 公開的 AIL V2.14 原始碼（`XMIDI.ASM`、`YAMAHA.INC`；
//!   2000-05-26 起為 open-source freeware，可供任何人為任何目的使用）。
//! - libADLMIDI 的 bank 19（`AIL (Syndicate) :MT-32:`）內容與極道梟雄原版 `SAMPLE.OPL` 相同，
//!   只是改存成它自己的格式。這裡直接讀玩家自備的 GTL（`SAMPLE.OPL` 為 OPL3 版，
//!   `SAMPLE.AD` 為 OPL2 版，兩檔位元組相同），repo 不收任何音色資料。
//! - 晶片模擬用 `nuked-opl3` 0.1.0（LGPL-2.1-or-later，與 GPL-3.0-or-later 相容）。
//!   對同一份暫存器寫入記錄，它的輸出與 libADLMIDI 內附的 C 版 Nuked-OPL3 逐取樣相同
//!   （寫入緩衝容量同為 1024、不計 pan law 時）。
//!
//! # 與 libADLMIDI 的差異
//!
//! | 項目 | 這裡 | libADLMIDI |
//! |---|---|---|
//! | 聲部配置 | AIL 的循環配置與優先權搶奪 | libADLMIDI 自己的 channel allocator，同一時刻發聲的音色集合相同，所在晶片聲道不同 |
//! | 同一 tick 的事件順序 | 先放開到期的音，再依檔內順序處理事件 | 轉成 MIDI 後排序，換音色排在 Note On 前，到期 Note Off 的位置不固定 |
//! | 間隔位元組為 0 | 算 1 個 tick（`XMIDI.ASM` 的服務迴圈） | 算 0 |
//! | 曲終 | 依 EOT 事件的時間 | 編譯選項 `ENABLE_END_SILENCE_SKIPPING`：EOT 單獨一列時，去掉它前面的間隔，每圈短 0 到 8 tick |
//! | 速度 | 固定 120 Hz，tempo meta 不影響 | 轉檔時以整數 PPQN 近似，INTRO.XMI 慢約 0.056% |
//! | 曲末靜音 | 不補 | 預設補 1 秒（`postSongWaitDelay`） |
//! | 輸出增益 | 晶片輸出乘 46340/65535（-3 dB） | 內附的 Nuked 以 pan law 達成同樣增益，逐聲道先縮放再加總，兩者相差在 12 LSB 內 |
//! | 啟動延遲 | 初始化寫入約 500 筆，約 15 ms | 約 2400 筆，約 43 ms（寫入緩衝容量 2048，每筆延遲 2 個晶片取樣） |
//! | 換曲 | 晶片與驅動完整重設 | 音色快取跨曲保留，單一行程連續播多首時，後面的曲子偶爾缺少運算元暫存器寫入 |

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
