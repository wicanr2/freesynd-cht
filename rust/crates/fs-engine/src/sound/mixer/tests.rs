// SPDX-License-Identifier: GPL-3.0-or-later
//! 混音器的單元測試。合成波形用 8 位元無號值：0x80 為 0，0xC0 為 +0.5，0x40 為 -0.5。

use std::sync::Arc;

use super::*;
use crate::sound::audio::{Audio, EChannel, EFormat, EFrequency};
use crate::sound::test_util::{synthetic_bank, synthetic_xmi};

/// 單聲道樣本。
fn mono(rate: u32, data: Vec<u8>) -> VocSample {
    VocSample {
        rate,
        channels: 1,
        data,
    }
}

/// 以 `rate` 算繪 `frames` 個立體聲取樣框。
fn render_stereo(m: &mut Mixer, rate: u32, frames: usize) -> Vec<f32> {
    let mut out = vec![9.0; frames * 2];
    m.render(&mut out, 2, rate);
    out
}

fn left(buf: &[f32]) -> Vec<f32> {
    buf.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

#[test]
fn new_mixer_has_sixteen_channels_at_full_volume() {
    let mut m = Mixer::new();
    assert_eq!(m.num_channels(), 16);
    assert_eq!(m.volume(-1, -1), 128);
    for i in 0..16 {
        assert_eq!(m.volume(i, -1), 128);
    }
    assert_eq!(m.playing(-1), 0);
    assert_eq!(m.volume_music(-1), 128);
}

#[test]
fn play_picks_first_free_channel_and_fails_when_all_busy() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0xC0; 1000]));
    for expected in 0..16 {
        assert_eq!(m.play_channel(-1, Some(id), 0), expected);
    }
    assert_eq!(m.playing(-1), 16);
    // 沒有空通道
    assert_eq!(m.play_channel(-1, Some(id), 0), -1);
    // 停掉 3 號，下一個落在 3
    m.halt_channel(3);
    assert_eq!(m.playing(3), 0);
    assert_eq!(m.play_channel(-1, Some(id), 0), 3);
    // 停掉全部
    m.halt_channel(-1);
    assert_eq!(m.playing(-1), 0);
}

#[test]
fn play_on_explicit_channel_replaces_what_is_there() {
    let mut m = Mixer::new();
    let a = m.add_chunk(mono(1000, vec![0xC0; 100])); // +0.5
    let b = m.add_chunk(mono(1000, vec![0x40; 100])); // -0.5
    assert_eq!(m.play_channel(5, Some(a), 0), 5);
    assert_eq!(m.play_channel(5, Some(b), 0), 5);
    assert_eq!(m.playing(-1), 1);
    let out = render_stereo(&mut m, 1000, 4);
    assert!(left(&out).iter().all(|&s| s == -0.5));
}

#[test]
fn play_rejects_missing_chunk_and_bad_channel() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0x80; 10]));
    assert_eq!(m.play_channel(-1, None, 0), -1);
    assert_eq!(m.play_channel(16, Some(id), 0), -1);
    assert_eq!(m.play_channel(-2, Some(id), 0), -1);
    assert_eq!(m.playing(-1), 0);
}

#[test]
fn volume_follows_mix_volume_semantics() {
    let mut m = Mixer::new();
    // 0 號通道設為 0，其餘 128：平均 = 15 * 128 / 16 = 120（整數除法）
    assert_eq!(m.volume(0, 0), 128);
    assert_eq!(m.volume(-1, -1), 120);
    // 設全部：回傳設定前的平均，之後每個通道都是新值
    assert_eq!(m.volume(-1, 100), 120);
    assert_eq!(m.volume(7, -1), 100);
    assert_eq!(m.volume(-1, -1), 100);
    // 大於 128 夾成 128，回傳舊值
    assert_eq!(m.volume(0, 500), 100);
    assert_eq!(m.volume(0, -1), 128);
    // 負值只查詢
    assert_eq!(m.volume(1, -5), 100);
    assert_eq!(m.volume(1, -1), 100);
    // 超出範圍的通道不 panic
    assert_eq!(m.volume(99, 10), 0);
}

#[test]
fn volume_chunk_returns_previous_and_clamps() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0x80; 4]));
    assert_eq!(m.volume_chunk(Some(id), -1), 128);
    assert_eq!(m.volume_chunk(Some(id), 32), 128);
    assert_eq!(m.volume_chunk(Some(id), 1000), 32);
    assert_eq!(m.volume_chunk(Some(id), -1), 128);
    assert_eq!(m.volume_chunk(None, 10), -1);
    m.free_chunk(id);
    assert_eq!(m.volume_chunk(Some(id), 10), -1);
}

#[test]
fn gain_is_channel_volume_times_chunk_volume() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0xC0; 64])); // +0.5
    // 滿音量
    m.play_channel(0, Some(id), 0);
    let out = render_stereo(&mut m, 1000, 4);
    assert!(out.iter().all(|&s| s == 0.5), "{out:?}");
    // 通道音量 64：增益 0.5
    m.halt_channel(-1);
    m.volume(-1, 64);
    m.play_channel(0, Some(id), 0);
    let out = render_stereo(&mut m, 1000, 4);
    assert!(out.iter().all(|&s| s == 0.25), "{out:?}");
    // 通道 100、樣本 32：整數 100 * 32 / 128 = 25，增益 25/128
    m.halt_channel(-1);
    m.volume(-1, 100);
    m.volume_chunk(Some(id), 32);
    m.play_channel(0, Some(id), 0);
    let out = render_stereo(&mut m, 1000, 4);
    let expect = 0.5 * 25.0 / 128.0;
    assert!(out.iter().all(|&s| (s - expect).abs() < 1e-7), "{out:?}");
    // 通道音量 0：靜音
    m.halt_channel(-1);
    m.volume(-1, 0);
    m.play_channel(0, Some(id), 0);
    let out = render_stereo(&mut m, 1000, 4);
    assert!(out.iter().all(|&s| s == 0.0));
}

#[test]
fn chunk_volume_change_affects_playing_channel() {
    // SDL_mixer 每個回呼重算 `通道音量 * chunk->volume`，所以播放中改樣本音量也會生效。
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0xC0; 64]));
    m.play_channel(0, Some(id), 0);
    let first = render_stereo(&mut m, 1000, 4);
    assert_eq!(first[0], 0.5);
    m.volume_chunk(Some(id), 64);
    let second = render_stereo(&mut m, 1000, 4);
    assert_eq!(second[0], 0.25);
}

#[test]
fn non_looping_sample_plays_once_and_frees_channel() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0xC0, 0xC0, 0xC0, 0xC0]));
    m.play_channel(-1, Some(id), 0);
    let out = render_stereo(&mut m, 1000, 8);
    assert_eq!(left(&out), [0.5, 0.5, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(m.playing(0), 0);
    // 剛好播完的那次算繪，通道就已經空閒
    m.play_channel(-1, Some(id), 0);
    let _ = render_stereo(&mut m, 1000, 4);
    assert_eq!(m.playing(0), 0);
}

#[test]
fn loops_count_extra_repeats() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0xC0, 0xC0, 0xC0, 0xC0]));
    // loops = 2：共播 3 次
    m.play_channel(-1, Some(id), 2);
    let out = render_stereo(&mut m, 1000, 16);
    let nonzero = left(&out).iter().filter(|&&s| s != 0.0).count();
    assert_eq!(nonzero, 12);
    assert_eq!(m.playing(0), 0);
    // loops = 1：共播 2 次
    m.play_channel(-1, Some(id), 1);
    let out = render_stereo(&mut m, 1000, 16);
    assert_eq!(left(&out).iter().filter(|&&s| s != 0.0).count(), 8);
}

#[test]
fn negative_loops_repeat_until_halted() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0xC0; 3]));
    m.play_channel(-1, Some(id), -1);
    for _ in 0..10 {
        let out = render_stereo(&mut m, 1000, 50);
        assert!(left(&out).iter().all(|&s| s == 0.5));
        assert_eq!(m.playing(0), 1);
    }
    m.halt_channel(0);
    let out = render_stereo(&mut m, 1000, 8);
    assert!(out.iter().all(|&s| s == 0.0));
}

#[test]
fn looping_wraps_across_render_calls() {
    let mut m = Mixer::new();
    // 三個取樣不同的值，循環跨回呼邊界時順序不亂
    let id = m.add_chunk(mono(1000, vec![0xA0, 0xC0, 0xE0]));
    m.play_channel(-1, Some(id), -1);
    let mut all = Vec::new();
    for _ in 0..4 {
        all.extend(left(&render_stereo(&mut m, 1000, 5)));
    }
    let expect: Vec<f32> = (0..20).map(|i| [0.25, 0.5, 0.75][i % 3]).collect();
    assert_eq!(all, expect);
}

#[test]
fn two_channels_sum_and_output_is_clamped() {
    let mut m = Mixer::new();
    let a = m.add_chunk(mono(1000, vec![0xE0; 8])); // +0.75
    m.play_channel(-1, Some(a), 0);
    m.play_channel(-1, Some(a), 0);
    let out = render_stereo(&mut m, 1000, 4);
    assert!(out.iter().all(|&s| s == 1.0), "{out:?}");
    // 未達飽和時線性相加
    m.halt_channel(-1);
    let b = m.add_chunk(mono(1000, vec![0xB0; 8])); // +0.375
    m.play_channel(-1, Some(b), 0);
    m.play_channel(-1, Some(b), 0);
    let out = render_stereo(&mut m, 1000, 4);
    assert!(out.iter().all(|&s| s == 0.75), "{out:?}");
}

#[test]
fn upsampling_uses_linear_interpolation() {
    let mut m = Mixer::new();
    // 1000 Hz 的樣本在 4000 Hz 輸出：每個輸出取樣前進 0.25
    let id = m.add_chunk(mono(1000, vec![0x80, 0xC0]));
    m.play_channel(-1, Some(id), 0);
    let l = left(&render_stereo(&mut m, 4000, 10));
    let expect = [0.0, 0.125, 0.25, 0.375, 0.5, 0.5, 0.5, 0.5, 0.0, 0.0];
    for (i, (a, b)) in l.iter().zip(expect).enumerate() {
        assert!((a - b).abs() < 1e-6, "第 {i} 個：{a} 對 {b}");
    }
}

#[test]
fn looping_interpolates_from_last_to_first_sample() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, vec![0x80, 0xC0]));
    m.play_channel(-1, Some(id), -1);
    let l = left(&render_stereo(&mut m, 2000, 8));
    // 位置 0, 0.5, 1, 1.5, 2(=0), 2.5(=0.5)...
    let expect = [0.0, 0.25, 0.5, 0.25, 0.0, 0.25, 0.5, 0.25];
    for (i, (a, b)) in l.iter().zip(expect).enumerate() {
        assert!((a - b).abs() < 1e-6, "第 {i} 個：{a} 對 {b}");
    }
}

#[test]
fn downsampling_and_odd_ratio_stay_in_range() {
    let mut m = Mixer::new();
    let data: Vec<u8> = (0..2000)
        .map(|i| (128.0 + 100.0 * (i as f32 * 0.05).sin()) as u8)
        .collect();
    let id = m.add_chunk(mono(11025, data));
    m.play_channel(-1, Some(id), 0);
    // 11025 Hz 樣本在 8000 Hz 輸出（降取樣）；所有值有限、在範圍內
    let out = render_stereo(&mut m, 8000, 3000);
    assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    assert!(out.iter().any(|&s| s.abs() > 0.3));
    assert_eq!(m.playing(0), 0);
}

#[test]
fn stereo_chunk_keeps_left_and_right() {
    let mut m = Mixer::new();
    let id = m.add_chunk(VocSample {
        rate: 1000,
        channels: 2,
        data: vec![0xC0, 0x40, 0xC0, 0x40],
    });
    m.play_channel(-1, Some(id), 0);
    let out = render_stereo(&mut m, 1000, 4);
    assert_eq!(out, [0.5, -0.5, 0.5, -0.5, 0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn output_channel_mapping() {
    let mut m = Mixer::new();
    let id = m.add_chunk(VocSample {
        rate: 1000,
        channels: 2,
        data: [0xC0u8, 0x80].repeat(4),
    });
    // 單聲道輸出：左右平均
    m.halt_channel(-1);
    m.play_channel(-1, Some(id), 0);
    let mut mono_out = vec![9.0; 4];
    m.render(&mut mono_out, 1, 1000);
    assert_eq!(mono_out, [0.25; 4]);
    // 四聲道輸出：前兩個放左右，其餘為 0
    m.halt_channel(-1);
    m.play_channel(-1, Some(id), 0);
    let mut quad = vec![9.0; 8];
    m.render(&mut quad, 4, 1000);
    assert_eq!(quad, [0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0]);
    // 長度不是聲道數整數倍時，多出來的部分填 0
    m.halt_channel(-1);
    m.play_channel(-1, Some(id), 0);
    let mut odd = vec![9.0; 5];
    m.render(&mut odd, 2, 1000);
    assert_eq!(odd, [0.5, 0.0, 0.5, 0.0, 0.0]);
    // 空緩衝與零取樣率不 panic
    m.render(&mut [], 2, 44100);
    let mut z = vec![9.0; 4];
    m.render(&mut z, 2, 0);
    assert_eq!(z, [0.0; 4]);
    m.render(&mut z, 0, 44100);
}

#[test]
fn free_chunk_halts_its_channels_and_slot_is_reused() {
    let mut m = Mixer::new();
    let a = m.add_chunk(mono(1000, vec![0xC0; 100]));
    let b = m.add_chunk(mono(1000, vec![0x40; 100]));
    m.play_channel(-1, Some(a), -1);
    m.play_channel(-1, Some(b), -1);
    m.free_chunk(a);
    assert_eq!(m.playing(0), 0);
    assert_eq!(m.playing(1), 1);
    let c = m.add_chunk(mono(1000, vec![0xE0; 10]));
    assert_eq!(c, a, "釋放的位置被重用");
    // 通道 0 不會誤播新樣本
    let out = render_stereo(&mut m, 1000, 2);
    assert_eq!(out[0], -0.5);
    // 已釋放的樣本不能播
    m.free_chunk(c);
    assert_eq!(m.play_channel(-1, Some(c), 0), -1);
}

#[test]
fn zero_length_chunk_does_not_occupy_a_channel() {
    let mut m = Mixer::new();
    let id = m.add_chunk(mono(1000, Vec::new()));
    assert_eq!(m.play_channel(-1, Some(id), 0), 0);
    assert_eq!(m.playing(0), 0);
    assert_eq!(m.play_channel(-1, Some(id), 0), 0);
}

#[test]
fn allocate_channels_resizes() {
    let mut m = Mixer::new();
    m.volume(15, 10);
    assert_eq!(m.allocate_channels(4), 4);
    assert_eq!(m.num_channels(), 4);
    assert_eq!(m.allocate_channels(20), 20);
    // 新通道音量為 128，舊通道保持
    assert_eq!(m.volume(15, -1), 128);
    assert_eq!(m.volume(19, -1), 128);
}

// ---- 音樂 ----

fn music_audio() -> MixerAudio {
    let a = MixerAudio::new();
    assert!(a.init(
        EFrequency::Default,
        EFormat::Default,
        EChannel::Default,
        1024
    ));
    assert!(a.open_file(&synthetic_xmi(), &synthetic_bank()));
    a
}

/// 算繪音樂直到不再有聲音，回傳 (算繪的取樣框數, 峰值, 是否全為有限值)。
fn drain_music(a: &MixerAudio, rate: u32, max_seconds: f64) -> (usize, f32, bool) {
    let mut total = 0usize;
    let mut peak = 0f32;
    let mut finite = true;
    let mut buf = vec![0.0f32; 1024 * 2];
    while (total as f64) < max_seconds * f64::from(rate) {
        lock_mixer(a.mixer()).render(&mut buf, 2, rate);
        total += 1024;
        finite &= buf.iter().all(|s| s.is_finite());
        peak = peak.max(buf.iter().fold(0.0, |p, s| p.max(s.abs())));
        if !lock_mixer(a.mixer()).is_music_active() {
            break;
        }
    }
    (total, peak, finite)
}

#[test]
fn music_is_silent_until_played() {
    let a = music_audio();
    assert!(lock_mixer(a.mixer()).has_music());
    assert!(!lock_mixer(a.mixer()).is_music_active());
    let out = render_stereo(&mut lock_mixer(a.mixer()), 44100, 512);
    assert!(out.iter().all(|&s| s == 0.0));
}

#[test]
fn music_plays_to_the_end_then_deactivates() {
    let a = music_audio();
    a.play_music(0, false);
    assert!(lock_mixer(a.mixer()).is_music_active());
    let (frames, peak, finite) = drain_music(&a, 44100, 5.0);
    assert!(finite);
    assert!(peak > 0.005, "有聲音，峰值 {peak}");
    assert!(peak <= 1.0);
    // 曲長 1 秒，以 1024 取樣框為單位算繪，誤差在兩個區塊內
    let secs = frames as f64 / 44100.0;
    assert!((0.95..1.1).contains(&secs), "長度 {secs}");
    assert!(!lock_mixer(a.mixer()).is_music_active(), "曲終後旗標歸零");
}

#[test]
fn music_at_other_output_rate_has_same_duration() {
    for rate in [48000u32, 22050, 96000] {
        let a = music_audio();
        a.play_music(0, false);
        let (frames, peak, finite) = drain_music(&a, rate, 5.0);
        assert!(finite);
        assert!(peak > 0.005, "{rate} Hz 峰值 {peak}");
        let secs = frames as f64 / f64::from(rate);
        assert!((0.9..1.2).contains(&secs), "{rate} Hz 長度 {secs}");
        assert!(!lock_mixer(a.mixer()).is_music_active());
    }
}

#[test]
fn pause_freezes_and_resume_continues_from_same_place() {
    let a = music_audio();
    a.play_music(0, false);
    let mut buf = vec![0.0f32; 2 * 4410];
    // 先播 0.1 秒
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    assert!(buf.iter().any(|&s| s != 0.0));
    a.pause_music();
    // 暫停 3 秒也不會前進
    for _ in 0..30 {
        lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
        assert!(buf.iter().all(|&s| s == 0.0));
    }
    a.resume_music();
    // 還剩約 0.9 秒
    let (frames, peak, _) = drain_music(&a, 44100, 5.0);
    let secs = frames as f64 / 44100.0;
    assert!(peak > 0.0);
    assert!((0.8..1.0).contains(&secs), "剩餘 {secs}");
}

#[test]
fn stop_only_clears_flag_like_cpp_and_resume_continues() {
    // C++ 的 stopMusic 只設 is_playing = 0，之後 resumeMusic 從原處繼續。
    let a = music_audio();
    a.play_music(0, false);
    let mut buf = vec![0.0f32; 2 * 4410];
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    a.stop_music();
    assert!(!lock_mixer(a.mixer()).is_music_active());
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    assert!(buf.iter().all(|&s| s == 0.0));
    a.resume_music();
    let (frames, _, _) = drain_music(&a, 44100, 5.0);
    assert!((frames as f64 / 44100.0) < 1.0);
}

#[test]
fn play_music_restarts_from_the_beginning() {
    let a = music_audio();
    a.play_music(0, false);
    let mut buf = vec![0.0f32; 2 * 22050];
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100); // 0.5 秒
    a.play_music(0, false);
    let (frames, _, _) = drain_music(&a, 44100, 5.0);
    let secs = frames as f64 / 44100.0;
    assert!((0.95..1.1).contains(&secs), "重新播放，長度 {secs}");
}

#[test]
fn select_other_song_uses_its_length() {
    let a = music_audio();
    a.play_music(1, false);
    let (frames, peak, _) = drain_music(&a, 44100, 5.0);
    assert!(peak > 0.0);
    // 第 1 首 10 tick = 約 0.083 秒 = 3675 取樣框，以 1024 為單位算繪最多 5 個區塊
    assert!((3675..=5 * 1024).contains(&frames), "{frames}");
}

#[test]
fn bad_song_number_keeps_previous_state_and_does_not_panic() {
    let a = music_audio();
    a.play_music(99, false);
    a.play_music(-1, true);
    let mut buf = vec![0.0f32; 1024];
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    assert!(buf.iter().all(|s| s.is_finite()));
}

#[test]
fn loop_flag_keeps_the_song_going() {
    let a = music_audio();
    a.play_music(0, true);
    let mut buf = vec![0.0f32; 2 * 4410];
    let mut produced_after_end = false;
    for i in 0..30 {
        lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
        // 曲長 1 秒：3 秒內仍在播放
        assert!(
            lock_mixer(a.mixer()).is_music_active(),
            "第 {i} 個 0.1 秒時停了"
        );
        if i > 12 && buf.iter().any(|&s| s != 0.0) {
            produced_after_end = true;
        }
    }
    assert!(produced_after_end, "第一圈之後仍有聲音");
}

#[test]
fn music_volume_value_is_stored_but_not_applied_by_default() {
    // 照搬 C++：Mix_VolumeMusic 對 Mix_HookMusic 的輸出無效。
    let peak = |applied: bool, volume: i32| {
        let a = music_audio();
        a.set_music_volume_applied(applied);
        a.set_music_volume(volume);
        assert_eq!(a.music_volume(), volume);
        a.play_music(0, false);
        drain_music(&a, 44100, 5.0).1
    };
    let full = peak(false, 128);
    assert!(full > 0.005);
    assert_eq!(peak(false, 0), full, "預設不套用，音量 0 仍有聲音");
    assert_eq!(peak(true, 0), 0.0, "套用後音量 0 為靜音");
    let half = peak(true, 64);
    assert!(
        half > 0.0 && (half / full - 0.5).abs() < 0.05,
        "半音量 {half} 對 {full}"
    );
}

#[test]
fn bad_music_file_is_rejected_and_drops_the_player() {
    let a = music_audio();
    assert!(!a.open_file(b"not an xmi file at all", &synthetic_bank()));
    assert!(!lock_mixer(a.mixer()).has_music());
    // 沒有音樂時的操作都安全
    a.play_music(0, false);
    a.pause_music();
    a.resume_music();
    a.stop_music();
    let mut buf = vec![1.0f32; 256];
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    assert!(buf.iter().all(|&s| s == 0.0));
}

#[test]
fn music_and_effects_are_mixed_together() {
    let a = music_audio();
    let mut s = a.create_sound();
    assert!(s.load_sound(&crate::sound::mixer::voc::tests::simple_voc(
        0x9c,
        &[0xC0; 2000]
    )));
    a.play_music(0, false);
    s.play(-1, 0);
    // 44100 Hz 輸出，10000 Hz 的樣本：2000 個取樣約 0.2 秒
    let mut buf = vec![0.0f32; 2 * 4410];
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    // 音效是常數 +0.5，音樂在其上起伏；整段平均應明顯偏正
    let mean: f32 = buf.iter().sum::<f32>() / buf.len() as f32;
    assert!(mean > 0.4, "平均 {mean}");
    assert!(buf.iter().all(|s| s.abs() <= 1.0));
}

// ---- MixerAudio ----

#[test]
fn uninitialized_audio_ignores_commands_like_cpp() {
    let a = MixerAudio::new();
    assert!(!a.is_initialized());
    assert_eq!(a.music_volume(), -1);
    assert_eq!(a.sound_volume(-1), -1);
    a.set_music_volume(10);
    a.set_sound_volume(10, -1);
    a.stop_sound(-1);
    assert!(!a.quit(), "未初始化時 quit 回傳 false");
    assert_eq!(a.max_volume(), 128);
    // 初始化後才有作用
    assert!(a.init(EFrequency::Hz22050, EFormat::Default, EChannel::Stereo, 512));
    assert!(a.is_initialized());
    assert_eq!(a.sound_volume(-1), 128);
    a.set_sound_volume(40, -1);
    assert_eq!(a.sound_volume(-1), 40);
    a.set_sound_volume(90, 2);
    assert_eq!(a.sound_volume(2), 90);
    assert_eq!(a.sound_volume(-1), (15 * 40 + 90) / 16);
    a.set_music_volume(77);
    assert_eq!(a.music_volume(), 77);
    // 再次初始化只記錄錯誤、回傳 true
    assert!(a.init(
        EFrequency::Default,
        EFormat::Default,
        EChannel::Default,
        1024
    ));
    assert!(a.quit());
    assert!(!a.is_initialized());
    assert_eq!(a.sound_volume(-1), -1);
}

#[test]
fn quit_stops_everything() {
    let a = music_audio();
    let mut s = a.create_sound();
    assert!(s.load_sound(&crate::sound::mixer::voc::tests::simple_voc(
        0x9c,
        &[0xC0; 5000]
    )));
    a.play_music(0, true);
    s.play(-1, -1);
    assert!(a.quit());
    let mut buf = vec![1.0f32; 512];
    lock_mixer(a.mixer()).render(&mut buf, 2, 44100);
    assert!(buf.iter().all(|&x| x == 0.0));
    assert_eq!(lock_mixer(a.mixer()).playing(-1), 0);
}

#[test]
fn sound_objects_load_play_stop_and_free() {
    let a = MixerAudio::new();
    a.init(
        EFrequency::Default,
        EFormat::Default,
        EChannel::Default,
        1024,
    );
    let mut s = a.create_sound();
    // 尚未載入：播放失敗（只記錄錯誤），設定音量失敗
    s.play(-1, 0);
    assert!(!s.set_volume(10));
    assert!(!s.load_sound(b"garbage that is not a voc file"));
    assert_eq!(lock_mixer(a.mixer()).playing(-1), 0);
    assert!(s.load_sound(&crate::sound::mixer::voc::tests::simple_voc(
        0x9c,
        &[0xC0; 200]
    )));
    assert!(s.set_volume(64));
    s.play(-1, -1);
    assert_eq!(lock_mixer(a.mixer()).playing(-1), 1);
    s.stop(0);
    assert_eq!(lock_mixer(a.mixer()).playing(-1), 0);
    // 重新載入換掉舊資料
    s.play(-1, -1);
    assert!(s.load_sound(&crate::sound::mixer::voc::tests::simple_voc(
        0x9c,
        &[0x40; 200]
    )));
    assert_eq!(lock_mixer(a.mixer()).playing(-1), 0, "換掉樣本時停掉舊的");
    // 丟棄 Sound 時釋放樣本並停止通道
    s.play(-1, -1);
    drop(s);
    assert_eq!(lock_mixer(a.mixer()).playing(-1), 0);
    assert_eq!(lock_mixer(a.mixer()).chunk_count(), 0);
}

#[test]
fn shared_handle_renders_through_the_trait_object() {
    let a = MixerAudio::new();
    a.init(
        EFrequency::Default,
        EFormat::Default,
        EChannel::Default,
        1024,
    );
    let mut s = a.create_sound();
    assert!(s.load_sound(&crate::sound::mixer::voc::tests::simple_voc(
        0x9c,
        &[0xC0; 400]
    )));
    s.play(-1, 0);
    let shared = a.shared();
    let mut buf = vec![0.0f32; 2 * 512];
    shared.lock().unwrap().render(&mut buf, 2, 10000);
    assert_eq!(buf[0], 0.5);
    assert!(Arc::strong_count(a.mixer()) >= 3);
}

#[test]
fn mixer_state_is_shared_across_threads() {
    // 音訊執行緒反覆算繪，同時遊戲執行緒反覆播放與停止，不應死鎖或 panic。
    let a = Arc::new(MixerAudio::new());
    a.init(
        EFrequency::Default,
        EFormat::Default,
        EChannel::Default,
        1024,
    );
    let shared = a.shared();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let t = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0.0f32; 2 * 256];
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                shared.lock().unwrap().render(&mut buf, 2, 44100);
                assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            }
        })
    };
    let mut s = a.create_sound();
    assert!(s.load_sound(&crate::sound::mixer::voc::tests::simple_voc(
        0x9c,
        &[0xE0; 300]
    )));
    for i in 0..2000 {
        s.play(-1, i % 3);
        if i % 7 == 0 {
            a.stop_sound(-1);
        }
        a.set_sound_volume(i % 129, -1);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    t.join().unwrap();
}

// ---- 聽測用 WAV ----

/// 把一段音樂與幾個音效混成 WAV，供人耳檢查。需要原版資料；輸出放在環境變數
/// `FSR_SOUND_WAV_DIR` 指定的資料夾（沒設定則為系統暫存目錄），不放進 repo。
///
/// ```text
/// FSR_SOUND_WAV_DIR=/cache/target/wav cargo test -p fs-engine render_demo_wav -- --ignored --nocapture
/// ```
#[test]
#[ignore = "產生聽測用 WAV；需要原版資料，輸出不入庫"]
fn render_demo_wav() {
    use crate::app_context::AppContext;
    use crate::sound::musicmanager::{MusicManager, MusicSong};
    use crate::sound::soundmanager::SoundManager;
    use crate::sound::test_util::write_wav;
    use fs_utils::io::file::FilePaths;

    let Some(data) = fs_utils::testdata::synd_data_dir() else {
        eprintln!("略過：沒有原版資料");
        return;
    };
    let out_dir = std::env::var_os("FSR_SOUND_WAV_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&out_dir).unwrap();

    /// 腳本動作。時間單位為秒。
    enum Act {
        Song(MusicSong, bool),
        Pause,
        Resume,
        Sfx(usize, i32, i32),
        Stop(i32),
    }
    use Act::*;
    let script: Vec<(f64, Act)> = vec![
        (0.0, Song(MusicSong::Assassinate, true)),
        (1.0, Sfx(1, -1, 0)), // PISTOL
        (1.4, Sfx(1, -1, 0)),
        (2.0, Sfx(0, -1, 0)),  // SHOTGUN
        (3.0, Sfx(6, -1, 0)),  // EXPLOSION
        (3.2, Sfx(5, -1, 0)),  // GLASS_BREAKING
        (4.0, Sfx(2, -1, 0)),  // LASER
        (4.5, Sfx(7, -1, 0)),  // UZI
        (5.0, Sfx(20, -1, 0)), // MENU_UP（樣本音量 1/4）
        (5.5, Sfx(21, -1, 0)), // MENU_CHANGE
        (6.0, Sfx(10, -1, 0)), // PERSUADE
        (6.5, Sfx(16, -1, 0)), // DOOR
        (7.0, Sfx(12, -1, 0)), // SPEECH_SELECTED
        (8.0, Pause),
        (8.6, Resume),
        (9.0, Sfx(3, 7, -1)), // FLAME，固定在通道 7 無限循環
        (10.5, Stop(7)),
        (11.0, Sfx(14, -1, 0)), // SPEECH_MISSION_COMPLETED
        (11.0, Song(MusicSong::MissionCompleted, false)),
    ];
    let seconds = 16.0;

    for rate in [44100u32, 48000] {
        let mut ctx = AppContext::default();
        ctx.paths = FilePaths::new(".", &data, ".", ".");
        let audio = Arc::new(MixerAudio::new());
        assert!(audio.init(
            EFrequency::Default,
            EFormat::Default,
            EChannel::Default,
            1024
        ));
        audio.set_sound_volume(100, -1);
        let mut sm = SoundManager::new();
        sm.initialize(&ctx, audio.clone(), false, false);
        let mut mm = MusicManager::new();
        mm.initialize(false, audio.clone());

        let block = 512usize;
        let total_blocks = (seconds * f64::from(rate)) as usize / block;
        let mut pcm: Vec<f32> = Vec::with_capacity(total_blocks * block * 2);
        let mut next = 0usize;
        let mut buf = vec![0.0f32; block * 2];
        for b in 0..total_blocks {
            let t = (b * block) as f64 / f64::from(rate);
            while next < script.len() && script[next].0 <= t {
                match &script[next].1 {
                    Song(s, l) => mm.play_song(&ctx.paths, *s, *l),
                    Pause => mm.pause(),
                    Resume => mm.resume(),
                    Sfx(i, ch, loops) => sm.play(*i, *ch, *loops),
                    Stop(ch) => sm.stop(*ch),
                }
                next += 1;
            }
            lock_mixer(audio.mixer()).render(&mut buf, 2, rate);
            pcm.extend_from_slice(&buf);
        }
        assert_eq!(next, script.len());
        let peak = pcm.iter().fold(0f32, |p, s| p.max(s.abs()));
        let rms =
            (pcm.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt();
        let path = out_dir.join(format!("fsr-sound-demo-{rate}.wav"));
        write_wav(&path, rate, 2, &pcm).unwrap();
        eprintln!(
            "{}：{seconds} 秒，峰值 {peak:.3}，RMS {rms:.4}",
            path.display()
        );
        assert!(pcm.iter().all(|s| s.is_finite()));
        assert!(peak > 0.05 && peak <= 1.0);
    }
}
