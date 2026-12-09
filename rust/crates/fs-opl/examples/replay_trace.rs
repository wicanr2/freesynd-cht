// SPDX-License-Identifier: GPL-3.0-or-later
//! 對拍用工具：把 libADLMIDI 的晶片暫存器寫入記錄（含取樣框位置）重放進 `nuked-opl3`，
//! 再與 libADLMIDI 自己產生的 WAV 逐取樣比對，檢驗晶片模擬器與取樣率轉換的輸出是否一致。
//!
//! 用法：`replay_trace <記錄檔> <libADLMIDI 的 WAV> <取樣率>`
//!
//! 記錄檔每行 `W 暫存器 值 取樣框`，或 `R 取樣率 取樣框`（晶片重設）。（`P` 開頭的 pan 寫入忽略，libADLMIDI 內附的 Nuked 以它做 -3 dB
//! 置中增益，這裡在輸出套同樣的固定增益）。重放時，取樣框 `f` 的寫入在產生第 `f` 個取樣框之前套用。
//! 輸出：差異的最大值、平均值與完全相同的比例。

use std::process::ExitCode;

use nuked_opl3::Opl3Chip;

const GAIN_NUM: i32 = 46340;
const GAIN_DEN: i32 = 65535;

fn gain(s: i16) -> i16 {
    (i32::from(s) * GAIN_NUM / GAIN_DEN) as i16
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        return Err("用法：replay_trace <記錄檔> <wav> <取樣率>".into());
    }
    let rate: u32 = args[3].parse()?;
    let wav = std::fs::read(&args[2])?;
    let oracle: Vec<i16> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    let frames = oracle.len() / 2;

    // 項目：寫入（取樣框、暫存器、值），或晶片重設（暫存器欄為 None）。
    let mut writes: Vec<(u64, Option<u16>, u8)> = Vec::new();
    for line in std::fs::read_to_string(&args[1])?.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("W") => {
                let reg = u16::from_str_radix(it.next().ok_or("缺暫存器")?, 16)?;
                let val = u8::from_str_radix(it.next().ok_or("缺值")?, 16)?;
                let frame: u64 = it.next().ok_or("缺取樣框")?.parse()?;
                writes.push((frame, Some(reg), val));
            }
            Some("R") => {
                let _rate = it.next();
                let frame: u64 = it.next().ok_or("缺取樣框")?.parse()?;
                writes.push((frame, None, 0));
            }
            _ => {}
        }
    }

    let mut chip = Opl3Chip::new(rate);
    let mut dump = std::env::var_os("REPLAY_DUMP")
        .map(std::fs::File::create)
        .transpose()?
        .map(std::io::BufWriter::new);
    let mut next = 0usize;
    let mut max_diff = 0i32;
    let mut sum_diff = 0u64;
    let mut identical = 0usize;
    let mut worst_frame = 0usize;
    for f in 0..frames {
        while next < writes.len() && writes[next].0 <= f as u64 {
            match writes[next].1 {
                Some(reg) => chip.write_register_buffered(reg, writes[next].2),
                None => chip = Opl3Chip::new(rate),
            }
            next += 1;
        }
        let mut buf = [0i16; 2];
        let _ = chip.generate_resampled(&mut buf);
        if let Some(d) = dump.as_mut() {
            use std::io::Write as _;
            d.write_all(&buf[0].to_le_bytes())?;
            d.write_all(&buf[1].to_le_bytes())?;
        }
        for c in 0..2 {
            let mine = i32::from(gain(buf[c]));
            let theirs = i32::from(oracle[f * 2 + c]);
            let d = (mine - theirs).abs();
            if d == 0 {
                identical += 1;
            }
            sum_diff += d as u64;
            if d > max_diff {
                max_diff = d;
                worst_frame = f;
            }
        }
    }
    let n = frames * 2;
    println!(
        "frames={frames} writes={} max|diff|={max_diff} (frame {worst_frame}) mean|diff|={:.4} identical={:.2}%",
        writes.len(),
        sum_diff as f64 / n as f64,
        identical as f64 * 100.0 / n as f64
    );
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
