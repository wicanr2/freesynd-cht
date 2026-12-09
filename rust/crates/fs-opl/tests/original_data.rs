// SPDX-License-Identifier: GPL-3.0-or-later
//! 用玩家自備的原版資料驗證。環境變數 `FSR_SYND_DATA` 指向含 `INTRO.XMI`、`SYNGAME.XMI`、
//! `SAMPLE.OPL`、`SAMPLE.AD` 的目錄；沒有設定就略過，不算失敗。
//!
//! 預期值（曲數、tick 長度、事件數）出自 2026-12 對 libADLMIDI（bank 19、Nuked、單晶片）的對拍，
//! 見 crate 文件。repo 內不放任何原版資料、音色位元組或合成音訊，這裡只有統計數字。

use std::path::PathBuf;

use fs_opl::sequencer::timeline;
use fs_opl::{Bank, ChipMode, MusicPlayer, PlayState, XmiFile};

fn data_dir() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("FSR_SYND_DATA")?);
    p.is_dir().then_some(p)
}

fn read(name: &str) -> Option<Vec<u8>> {
    let dir = data_dir()?;
    match std::fs::read(dir.join(name)) {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("略過：讀不到 {name}：{e}");
            None
        }
    }
}

/// 每首曲子：(曲長 tick、Note On 數、控制器數、換音色數)。
type SongStat = (u64, usize, usize, usize);

const INTRO: [SongStat; 1] = [(13714, 2675, 11, 28)];
const SYNGAME: [SongStat; 5] = [
    (13829, 316, 8, 8),
    (4406, 238, 3, 13),
    (14400, 2294, 10, 19),
    (864, 36, 4, 4),
    (696, 144, 7, 7),
];

fn check_timelines(xmi: &[u8], expected: &[SongStat]) {
    let file = XmiFile::parse(xmi).unwrap();
    assert_eq!(file.songs.len(), expected.len());
    if let Some(declared) = file.declared_songs {
        assert_eq!(usize::from(declared), expected.len());
    }
    for (i, song) in file.songs.iter().enumerate() {
        let tl = timeline(&std::sync::Arc::new(song.clone()));
        let c = tl.counts();
        let got = (tl.end_tick, c.note_on, c.controller, c.program);
        assert_eq!(got, expected[i], "曲 {i}");
        assert_eq!(
            c.note_on, c.note_off,
            "曲 {i}：每個 Note On 都有對應的 Note Off"
        );
        assert_eq!(c.pitch_bend, 0, "曲 {i}");
    }
}

#[test]
fn bank_parses_in_both_chip_modes() {
    let (Some(opl), Some(ad)) = (read("SAMPLE.OPL"), read("SAMPLE.AD")) else {
        return;
    };
    let b3 = Bank::parse(&opl, ChipMode::Opl3).unwrap();
    let b2 = Bank::parse(&ad, ChipMode::Opl2).unwrap();
    assert!(b3.melodic_count() > 100, "旋律音色 {}", b3.melodic_count());
    assert!(
        b3.percussion_count() > 20,
        "打擊樂音色 {}",
        b3.percussion_count()
    );
    // 兩個檔案的音色表相同：OPL2 模式只收 2-op，OPL3 模式多收 4-op，其餘一致。
    assert_eq!(b3.len() - b3.four_op_count(), b2.len());
    for (patch, bank, t) in b2.iter() {
        let o = b3.timbre(patch, bank).expect("OPL2 的音色 OPL3 模式也要有");
        assert_eq!(o.modulator, t.modulator);
        assert_eq!(o.carrier, t.carrier);
    }
}

#[test]
fn intro_matches_oracle_statistics() {
    let Some(xmi) = read("INTRO.XMI") else { return };
    check_timelines(&xmi, &INTRO);
}

#[test]
fn syngame_matches_oracle_statistics() {
    let Some(xmi) = read("SYNGAME.XMI") else {
        return;
    };
    check_timelines(&xmi, &SYNGAME);
}

/// 逐首轉成 PCM（取前 20 秒），檢查有聲音、沒有爆音、結果可重現。
#[test]
fn songs_render_audibly_and_deterministically() {
    let (Some(intro), Some(syngame), Some(gtl)) =
        (read("INTRO.XMI"), read("SYNGAME.XMI"), read("SAMPLE.OPL"))
    else {
        return;
    };
    for (xmi, songs) in [(&intro, 1usize), (&syngame, 5usize)] {
        for n in 0..songs {
            let render = || {
                let mut p = MusicPlayer::new(44100);
                p.open_with_gtl(xmi, &gtl, ChipMode::Opl3).unwrap();
                assert_eq!(p.song_count(), songs);
                p.set_loop(false);
                p.select_song(n).unwrap();
                p.play();
                let mut pcm = Vec::new();
                let mut buf = vec![0i16; 2 * 2048];
                while p.state() == PlayState::Playing && pcm.len() < 2 * 44100 * 20 {
                    let got = p.render(&mut buf);
                    pcm.extend_from_slice(&buf[..got * 2]);
                }
                pcm
            };
            let a = render();
            let b = render();
            assert_eq!(a, b, "曲 {n} 的輸出應可重現");
            let rms = (a.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>()
                / a.len() as f64)
                .sqrt();
            let peak = a.iter().map(|s| i32::from(*s).abs()).max().unwrap_or(0);
            let frames = a.as_chunks::<2>().0;
            let jumps = frames.iter().zip(frames.iter().skip(1)).filter(|(x, y)| {
                (i32::from(x[0]) - i32::from(y[0])).abs() > 12000
                    || (i32::from(x[1]) - i32::from(y[1])).abs() > 12000
            });
            assert!(rms > 300.0, "曲 {n}：RMS {rms} 太小，幾乎沒聲音");
            assert!(peak < 32000, "曲 {n}：峰值 {peak} 接近削波");
            assert_eq!(jumps.count(), 0, "曲 {n}：出現爆音（相鄰取樣差超過 12000）");
        }
    }
}

#[test]
fn full_length_render_matches_sequencer_length() {
    let (Some(xmi), Some(gtl)) = (read("SYNGAME.XMI"), read("SAMPLE.OPL")) else {
        return;
    };
    let mut p = MusicPlayer::new(44100);
    p.open_with_gtl(&xmi, &gtl, ChipMode::Opl3).unwrap();
    // 曲 3 最短（864 tick = 7.2 秒）。
    p.select_song(3).unwrap();
    p.play();
    let mut frames = 0usize;
    let mut buf = vec![0i16; 2 * 4096];
    while p.state() == PlayState::Playing {
        frames += p.render(&mut buf);
        assert!(frames < 44100 * 60, "沒有在合理時間內結束");
    }
    let secs = frames as f64 / 44100.0;
    assert!((secs - 7.2).abs() < 0.02, "輸出長度 {secs} 秒");
    assert!(p.is_finished());
}
