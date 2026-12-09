// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/sound/sound.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 音效庫選擇、音效編號，以及 `Sound` 抽象。C++ 的 `DefaultSound`（沒有 SDL_mixer 時的空實作）
//! 對應 [`DefaultSound`]。

/// 選擇音效庫，對應 `SampleType`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleType {
    /// `kSampleIntro`
    Intro,
    /// `kSampleGame`
    Game,
}

/// 不需要音效，對應 `kNoSound`。
pub const NO_SOUND: usize = 9999;

/// 對應 `InGameSample`。數值等於遊戲音效向量內的索引，順序不可更動。
///
/// 轉成索引用 [`InGameSample::index`] 或 `usize::from`。`NoSound`（-1）依 C++ 隱式轉成 `size_t`
/// 的結果是 `usize::MAX`，超出向量範圍，`SoundManager::play` 因此不會播放。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum InGameSample {
    Shotgun = 0,
    Pistol,
    Laser,
    Flame,
    FlamingDeath,
    GlassBreaking,
    Explosion,
    Uzi,
    Longrange,
    Minigun,
    Persuade,
    TrackingPong,
    SpeechSelected,
    Gaussgun,
    SpeechMissionCompleted,
    SpeechMissionFailed,
    Door,
    Timebomb,
    Door2,
    PutdownWeapon,
    MenuUp = 20,
    MenuChange,
    Fireworks,
    SpeechNo,
    /// 任務失敗：燈與螢幕撞擊。
    MonitorImpact,
    /// 任務失敗：燈破裂。
    GlassBreaking2,
    Applause,
    ApplauseZoom,
    FireworksApplause,
    ExplosionBig,
    MenuAfterMission,
    FallingCommandShip,
    /// 任務失敗：按下椅子上的按鈕。
    PressButton,
    NoSound = -1,
}

impl InGameSample {
    /// 與 C++ 把 `InGameSample` 傳給 `size_t` 參數時相同的轉換（-1 變成 `usize::MAX`）。
    pub fn index(self) -> usize {
        self as i32 as usize
    }
}

impl From<InGameSample> for usize {
    fn from(s: InGameSample) -> usize {
        s.index()
    }
}

/// 音效抽象，對應純虛擬類別 `Sound`。
///
/// 實作：[`crate::sound::mixer::MixerSound`]（純 Rust 混音器）與 [`DefaultSound`]（空實作）。
pub trait Sound: Send {
    /// 在 `channel` 播放，重複 `loops` 次（-1 為無限循環）。`channel` 為 -1 時用第一個空閒通道。
    fn play(&self, channel: i32, loops: i32);
    /// 停止 `channel`。
    fn stop(&self, channel: i32);
    /// 設定這個樣本自己的音量（0 到最大音量）。成功回傳 true。
    fn set_volume(&mut self, volume: i32) -> bool;
    /// 由原版資源的位元組載入樣本。成功回傳 true。
    fn load_sound(&mut self, sound_data: &[u8]) -> bool;
}

/// 空實作，什麼都不做，對應 `DefaultSound`。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultSound;

impl Sound for DefaultSound {
    fn play(&self, _channel: i32, _loops: i32) {}
    fn stop(&self, _channel: i32) {}
    fn set_volume(&mut self, _volume: i32) -> bool {
        true
    }
    fn load_sound(&mut self, _sound_data: &[u8]) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_game_sample_values_match_cpp_enum() {
        assert_eq!(InGameSample::Shotgun.index(), 0);
        assert_eq!(InGameSample::PutdownWeapon.index(), 19);
        assert_eq!(InGameSample::MenuUp.index(), 20);
        assert_eq!(InGameSample::MenuChange.index(), 21);
        assert_eq!(InGameSample::SpeechNo.index(), 23);
        assert_eq!(InGameSample::ExplosionBig.index(), 29);
        assert_eq!(InGameSample::PressButton.index(), 32);
        assert_eq!(InGameSample::NoSound.index(), usize::MAX);
        assert_eq!(usize::from(InGameSample::Door2), 18);
    }

    #[test]
    fn default_sound_is_inert() {
        let mut s = DefaultSound;
        s.play(-1, 0);
        s.stop(-1);
        assert!(s.set_volume(10));
        assert!(s.load_sound(&[1, 2, 3]));
    }
}
