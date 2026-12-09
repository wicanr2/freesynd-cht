// SPDX-License-Identifier: GPL-3.0-or-later
//! 對拍用工具：把 XMI 每首曲子轉成 WAV，並傾印序列器層級的事件時間線。
//!
//! 用法：`oracle_dump <xmi> <GTL 音色庫> <輸出前綴> <取樣率> <loop 0|1> [最長秒數]`
//!
//! 輸出：
//! - `<前綴>_song<N>.wav`：該曲的 16 位元立體聲 PCM。
//! - `<前綴>_song<N>.events`：每行 `tick 狀態 聲道 資料1 資料2`，tick 為 120 Hz 服務次數。
//! - 標準輸出：每首的長度、RMS、峰值與大跳變次數。
//!
//! 輸出檔含合成音訊，不可放進 repo。

use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::ExitCode;

use fs_opl::{ChipMode, MusicPlayer, PlayState};

fn write_wav(path: &str, rate: u32, pcm: &[i16]) -> std::io::Result<()> {
    let mut f = BufWriter::new(File::create(path)?);
    let data_len = (pcm.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in pcm {
        f.write_all(&s.to_le_bytes())?;
    }
    f.flush()
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 6 {
        return Err("用法：oracle_dump <xmi> <gtl> <前綴> <取樣率> <loop 0|1> [最長秒數]".into());
    }
    let xmi = std::fs::read(&args[1])?;
    let gtl = std::fs::read(&args[2])?;
    let prefix = &args[3];
    let rate: u32 = args[4].parse()?;
    let looping = args[5] == "1";
    let max_sec: f64 = args.get(6).map(|s| s.parse()).transpose()?.unwrap_or(900.0);

    let mut p = MusicPlayer::new(rate);
    p.open_with_gtl(&xmi, &gtl, ChipMode::Opl3)?;
    println!("file={} songs={}", args[1], p.song_count());
    for n in 0..p.song_count() {
        if let Some(tl) = p.timeline(n) {
            let mut ev = BufWriter::new(File::create(format!("{prefix}_song{n}.events"))?);
            for e in &tl.events {
                let m = e.message;
                writeln!(
                    ev,
                    "{} {:02X} {} {} {}",
                    e.tick,
                    m.status & 0xF0,
                    m.channel(),
                    m.data1,
                    m.data2
                )?;
            }
            ev.flush()?;
            let c = tl.counts();
            println!(
                "song {n}: seq_len={:.3}s end_tick={} noteon={} noteoff={} cc={} prog={} bend={} other={}",
                tl.seconds(),
                tl.end_tick,
                c.note_on,
                c.note_off,
                c.controller,
                c.program,
                c.pitch_bend,
                c.other
            );
        }

        p.set_loop(looping);
        p.select_song(n)?;
        p.play();
        let max_frames = (max_sec * f64::from(rate)) as usize;
        let mut pcm: Vec<i16> = Vec::new();
        let mut buf = vec![0i16; 2 * 1024];
        while p.state() == PlayState::Playing && pcm.len() / 2 < max_frames {
            let got = p.render(&mut buf);
            pcm.extend_from_slice(&buf[..got * 2]);
        }
        let frames = pcm.len() / 2;
        let mut sumsq = 0.0f64;
        let mut peak = 0.0f64;
        let mut clicks = 0u64;
        let mut last = [0i16; 2];
        for fr in pcm.as_chunks::<2>().0 {
            for c in 0..2 {
                let v = f64::from(fr[c]);
                sumsq += v * v;
                peak = peak.max(v.abs());
                if (i32::from(fr[c]) - i32::from(last[c])).abs() > 12000 {
                    clicks += 1;
                }
                last[c] = fr[c];
            }
        }
        let rms = (sumsq / (frames.max(1) * 2) as f64).sqrt();
        println!(
            "song {n}: rendered={:.3}s frames={frames} rms={rms:.1} peak={peak:.0} jumps>12000={clicks}",
            frames as f64 / f64::from(rate)
        );
        write_wav(&format!("{prefix}_song{n}.wav"), rate, &pcm)?;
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
