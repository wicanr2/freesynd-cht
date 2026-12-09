// SPDX-License-Identifier: GPL-3.0-or-later
//! cpal 音訊輸出。對應 C++ 版 `SdlMixerAudio::init` 開啟音訊裝置的部分；混音在 fs-engine。

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use fs_engine::sound::SharedAudio;

/// 開啟中的輸出串流。丟棄即停止。
pub struct AudioOut {
    stream: cpal::Stream,
    pub sample_rate: u32,
    pub channels: usize,
}

/// 以預設輸出裝置開啟串流。沒有裝置時回傳 None（遊戲照常進行，只是沒聲音，與 C++ 相同）。
pub fn start(src: SharedAudio) -> Option<AudioOut> {
    let host = cpal::default_host();
    let Some(dev) = host.default_output_device() else {
        log::info!(target: "Audio", "沒有音訊輸出裝置，不播放聲音");
        return None;
    };
    let sup = match dev.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            log::info!(target: "Audio", "讀不到輸出設定：{e}");
            return None;
        }
    };
    let config = sup.config();
    let channels = config.channels as usize;
    let rate = config.sample_rate;
    let err = |e| log::error!(target: "Audio", "串流錯誤：{e}");
    let stream = match sup.sample_format() {
        cpal::SampleFormat::F32 => {
            let src = src.clone();
            dev.build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _| match src.lock() {
                    Ok(mut s) => s.render(data, channels, rate),
                    Err(_) => data.fill(0.0),
                },
                err,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let src = src.clone();
            let mut scratch: Vec<f32> = Vec::new();
            dev.build_output_stream::<i16, _, _>(
                config,
                move |data: &mut [i16], _| {
                    scratch.resize(data.len(), 0.0);
                    match src.lock() {
                        Ok(mut s) => s.render(&mut scratch, channels, rate),
                        Err(_) => scratch.fill(0.0),
                    }
                    for (d, s) in data.iter_mut().zip(scratch.iter()) {
                        *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            )
        }
        other => {
            log::info!(target: "Audio", "不支援的取樣格式 {other:?}");
            return None;
        }
    };
    let stream = match stream {
        Ok(s) => s,
        Err(e) => {
            log::info!(target: "Audio", "無法建立串流：{e}");
            return None;
        }
    };
    if let Err(e) = stream.play() {
        log::info!(target: "Audio", "無法開始播放：{e}");
        return None;
    }
    log::info!(target: "Audio", "音訊輸出 {rate} Hz、{channels} 聲道");
    Some(AudioOut { stream, sample_rate: rate, channels })
}

impl AudioOut {
    /// 暫停輸出（Android 切背景，設計文件 8.3 節）。
    pub fn pause(&self) {
        if let Err(e) = self.stream.pause() {
            log::info!(target: "Audio", "無法暫停串流：{e}");
        }
    }

    /// 恢復輸出。
    pub fn resume(&self) {
        if let Err(e) = self.stream.play() {
            log::info!(target: "Audio", "無法恢復串流：{e}");
        }
    }
}
