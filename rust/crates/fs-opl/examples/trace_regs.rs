// SPDX-License-Identifier: GPL-3.0-or-later
//! 對拍用工具：傾印序列器事件與驅動對每個事件寫出的 OPL 暫存器。
//!
//! 用法：`trace_regs <xmi> <GTL 音色庫> <輸出前綴> [loop 0|1] [最長秒數]`，每首曲子輸出 `<前綴>_song<N>.trace`。
//! `loop` 為 1 時 For／Next 迴圈與曲終重播生效，播到最長秒數為止（預設 600 秒）。
//! 格式：`E tick 狀態 聲道 資料1 資料2` 後接該事件造成的 `W 暫存器 值` 行。
//! 輸出檔含音色資訊衍生的暫存器值，不可放進 repo。

use std::fmt::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use fs_opl::{Bank, ChipMode, Driver, Sequencer, XmiFile};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        return Err("用法：trace_regs <xmi> <gtl> <前綴> [loop 0|1] [最長秒數]".into());
    }
    let looping = args.get(4).is_some_and(|s| s == "1");
    let max_sec: u64 = args.get(5).map(|s| s.parse()).transpose()?.unwrap_or(3600);
    let xmi = XmiFile::parse(&std::fs::read(&args[1])?)?;
    let bank = Arc::new(Bank::parse(&std::fs::read(&args[2])?, ChipMode::Opl3)?);
    for (n, song) in xmi.songs.into_iter().enumerate() {
        let mut drv = Driver::new(Arc::clone(&bank));
        let mut init: Vec<(u16, u8)> = Vec::new();
        drv.reset(&mut init);
        let mut seq = Sequencer::new(Arc::new(song));
        seq.set_loop_enabled(looping);
        let mut out = String::new();
        let limit = 120 * max_sec;
        while !seq.is_done() && seq.ticks() < limit {
            let tick = seq.ticks();
            let mut msgs = Vec::new();
            seq.service(&mut |m| msgs.push(m));
            for m in msgs {
                writeln!(
                    out,
                    "E {tick} {:02X} {} {} {}",
                    m.status & 0xF0,
                    m.channel(),
                    m.data1,
                    m.data2
                )?;
                let mut w: Vec<(u16, u8)> = Vec::new();
                drv.send(m, &mut w);
                for (reg, val) in w {
                    writeln!(out, "W {reg:03X} {val:02X}")?;
                }
            }
        }
        std::fs::write(format!("{}_song{n}.trace", args[3]), out)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("錯誤：{e}");
            ExitCode::FAILURE
        }
    }
}
