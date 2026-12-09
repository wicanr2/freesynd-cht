// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `game/menus/agentselectorrenderer.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `game/menus/agentselectorrenderer.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 戰場左側控制面板上方的四個幹員選取格：背景、生命值、幹員動畫與 IPA（腎上腺素、知覺、智力）條，
//! 以及點擊位置的判定。

use fs_engine::common::{Color, Palette, Point2D, game_color};
use fs_engine::gfx::animation_manager::AnimationManager;
use fs_engine::gfx::canvas::Canvas;
use fs_kernel::model::ipa_stim::{IPAStim, IPAType};
use fs_kernel::model::map_object::ShootableMapObject;
use fs_kernel::model::mission::Mission;
use fs_kernel::model::squad::Squad;
use fs_utils::common::boxify;

use crate::menus::squad_selection::SquadSelection;

/// IPA 條的寬與高。
pub const IPA_BAR_WIDTH: i32 = 56;
pub const IPA_BAR_HEIGHT: i32 = 10;
/// 第 1、3 格與第 2、4 格 IPA 條的左緣。
const IPA_BAR_LEFT_13: i32 = 4;
const IPA_BAR_LEFT_24: i32 = 68;
/// 第 1、2 格與第 3、4 格 IPA 條（腎上腺素）的上緣。
const IPA_BAR_TOP_12: i32 = 48;
const IPA_BAR_TOP_34: i32 = 148;
/// 三種 IPA 條之間的距離。
const IPA_Y_OFFSET: i32 = 14;

/// 玩家點在控制面板的什麼地方，對應 `SelectorEvent`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorEvent {
    /// 沒有點到選取格或 IPA 條，對應 `kNone`。
    None,
    /// 點到幹員選取格，對應 `kSelectAgent`。
    SelectAgent { agent_slot: usize },
    /// 點到 IPA 條，對應 `kSelectIpa`。
    SelectIpa { agent_slot: usize, ipa_type: IPAType, percentage: u8 },
}

/// 對應 C++ `AgentSelectorRenderer`。沒有狀態。
#[derive(Debug, Clone, Copy, Default)]
pub struct AgentSelectorRenderer;

impl AgentSelectorRenderer {
    /// 玩家是否點到幹員選取格或 IPA 條。對應 `hasClickedOnAgentSelector`。
    pub fn has_clicked_on_agent_selector(&self, x: i32, y: i32) -> SelectorEvent {
        if y < 46 {
            SelectorEvent::SelectAgent { agent_slot: if x < 64 { 0 } else { 1 } }
        } else if (42 + 48 + 10..42 + 48 + 10 + 46).contains(&y) {
            SelectorEvent::SelectAgent { agent_slot: if x < 64 { 2 } else { 3 } }
        } else {
            self.scan_coords_for_ipa(x, y)
        }
    }

    /// 點擊位置是否在某個 IPA 條上，對應 `scanCoordsForIPA`。
    fn scan_coords_for_ipa(&self, x: i32, y: i32) -> SelectorEvent {
        let types = [IPAType::Adrenaline, IPAType::Perception, IPAType::Intelligence];
        for a in 0..Squad::MAX_SLOT {
            let bar_left = Self::get_ipa_bar_left_for_agent(a);
            if x >= bar_left && x <= bar_left + IPA_BAR_WIDTH {
                for t in types {
                    let bar_top = Self::get_ipa_bar_top(a, t);
                    if y >= bar_top && y <= bar_top + IPA_BAR_HEIGHT {
                        return SelectorEvent::SelectIpa {
                            agent_slot: a,
                            ipa_type: t,
                            percentage: Self::get_percentage(bar_left, x),
                        };
                    }
                }
            }
        }
        SelectorEvent::None
    }

    /// 任一 x 座標換算成該幹員 IPA 條的百分比，超出條的範圍時取端點。對應 `getPercentageAnyX`。
    pub fn get_percentage_any_x(&self, agent: usize, mut x: i32) -> u8 {
        let bar_left = Self::get_ipa_bar_left_for_agent(agent);
        if x < bar_left {
            x = bar_left;
        }
        if x > bar_left + IPA_BAR_WIDTH {
            x = bar_left + IPA_BAR_WIDTH;
        }
        Self::get_percentage(bar_left, x)
    }

    /// 某格某種 IPA 條的上緣，對應 `getIpaBarTop`。
    fn get_ipa_bar_top(agent: usize, ipa_type: IPAType) -> i32 {
        let top = if agent > 1 { IPA_BAR_TOP_34 } else { IPA_BAR_TOP_12 };
        match ipa_type {
            IPAType::Adrenaline => top,
            IPAType::Perception => top + IPA_Y_OFFSET,
            IPAType::Intelligence => top + 2 * IPA_Y_OFFSET,
        }
    }

    /// 某格所有 IPA 條的左緣，對應 `getIpaBarLeftForAgent`。
    /// 第 `agent` 名幹員第 `ipa`（0 腎上腺素、1 感知、2 智力）條的命中範圍 `(x, y, w, h)`。
    /// `scan_coords_for_ipa` 兩端都含，所以寬高各多 1。給觸控快照用（Rust 版新增）。
    pub(crate) fn ipa_bar_bounds(agent: usize, ipa: u8) -> (i32, i32, i32, i32) {
        let t = match ipa {
            0 => IPAType::Adrenaline,
            1 => IPAType::Perception,
            _ => IPAType::Intelligence,
        };
        (
            Self::get_ipa_bar_left_for_agent(agent),
            Self::get_ipa_bar_top(agent, t),
            IPA_BAR_WIDTH + 1,
            IPA_BAR_HEIGHT + 1,
        )
    }

    fn get_ipa_bar_left_for_agent(agent: usize) -> i32 {
        if agent % 2 == 1 { IPA_BAR_LEFT_24 } else { IPA_BAR_LEFT_13 }
    }

    /// 對應 `getPercentage`：`(uint8_t)(((float)offset / (float)kIpaBarWidth) * 100.0)`。
    fn get_percentage(left: i32, x: i32) -> u8 {
        let offset = x - left;
        (f64::from(offset as f32 / IPA_BAR_WIDTH as f32) * 100.0) as u8
    }

    /// IPA 條的顏色，對應 `colourForIpaType`。
    fn colour_for_ipa_type(ipa_type: IPAType, palette: &Palette) -> Color {
        match ipa_type {
            IPAType::Adrenaline => palette[game_color::LIGHT_RED as usize],
            IPAType::Perception => palette[game_color::BLUE as usize],
            IPAType::Intelligence => palette[game_color::LIGHT_BROWN as usize],
        }
    }

    /// IPA 效果條的暗色，對應 `dim_colour`。
    fn dim_colour(ipa_type: IPAType, palette: &Palette) -> Color {
        match ipa_type {
            IPAType::Adrenaline => palette[game_color::DARK_RED as usize],
            IPAType::Perception => palette[game_color::BLUE_GREY as usize],
            IPAType::Intelligence => palette[game_color::DARK_BROWN as usize],
        }
    }

    /// 畫一條 IPA：目前值到依賴值之間的亮色條、效果值到依賴值之間的暗色條、依賴值的白線。對應 `drawIPABar`。
    fn draw_ipa_bar(canvas: &mut Canvas, agent: usize, stim: &IPAStim, palette: &Palette) {
        // 百分比換成像素：float × (float / 100.0) 以 double 計算後截斷
        let to_px = |v: u8| (f64::from(IPA_BAR_WIDTH as f32) * (f64::from(f32::from(v)) / 100.0)) as i32;
        let amount_x = to_px(stim.amount());
        let effect_x = to_px(stim.effect());
        let dependency_x = to_px(stim.dependency());
        let ipa_type = stim.type_();
        let bar_left = Self::get_ipa_bar_left_for_agent(agent);
        let bar_top = Self::get_ipa_bar_top(agent, ipa_type);

        // 目前值到依賴值之間的條
        let (left, width) = boxify(amount_x, dependency_x);
        if width > 0 {
            canvas.draw_fill_rect(
                Point2D::new(bar_left + left, bar_top),
                width,
                IPA_BAR_HEIGHT,
                Self::colour_for_ipa_type(ipa_type, palette),
            );
        }

        // 與目前值相同時不畫（C++ 註解）
        if amount_x != effect_x {
            let (left, width) = boxify(effect_x, dependency_x);
            if width > 0 {
                canvas.draw_fill_rect(
                    Point2D::new(bar_left + left, bar_top),
                    width,
                    IPA_BAR_HEIGHT,
                    Self::dim_colour(ipa_type, palette),
                );
            }
        }

        // 依賴值的白色直線
        canvas.draw_vline(
            Point2D::new(bar_left + dependency_x, bar_top),
            IPA_BAR_HEIGHT,
            palette[game_color::WHITE as usize],
        );
    }

    /// 畫一格幹員選取格，對應 `drawSelectorForAgent`。
    fn draw_selector_for_agent(
        canvas: &mut Canvas,
        anim_mgr: &AnimationManager,
        agent_slot: usize,
        mission: &Mission,
        is_selected: bool,
        palette: &Palette,
    ) {
        // 奇偶決定左右
        let top_x = (agent_slot as i32 & 0x01) * 64;
        // 第 3、4 格畫在 (46 + 44 + 10)
        let top_y = (agent_slot as i32 >> 1) * (46 + 44 + 10);
        let sprite_selected = 1772 + agent_slot as i32;
        let sprite_unselected = 1748 + if agent_slot > 1 { agent_slot as i32 + 2 } else { agent_slot as i32 };

        // 選取格的背景
        anim_mgr.draw_sprite(
            canvas,
            if is_selected { sprite_selected } else { sprite_unselected },
            &Point2D::new(top_x, top_y),
        );
        anim_mgr.draw_sprite(canvas, if is_selected { 1778 } else { 1754 }, &Point2D::new(top_x, top_y + 46));

        let Some(pid) = mission.get_squad().member(agent_slot) else {
            return;
        };
        let agent = mission.ped(pid);
        // 生命值
        let sh = agent.shootable();
        let ydiff = 36 * sh.health() / sh.start_health();
        canvas.draw_fill_rect(
            Point2D::new(top_x + 51, top_y + 6 + 36 - ydiff),
            7,
            ydiff,
            palette[game_color::WHITE as usize],
        );

        // 選取格內的幹員動畫
        let top = Point2D::new(top_x + 32, top_y + 38);
        agent.draw_selector_anim(canvas, anim_mgr, &top, mission.weapons());

        // 活著的幹員才畫 IPA
        if sh.is_alive() {
            Self::draw_ipa_bar(canvas, agent_slot, agent.adrenaline(), palette);
            Self::draw_ipa_bar(canvas, agent_slot, agent.perception(), palette);
            Self::draw_ipa_bar(canvas, agent_slot, agent.intelligence(), palette);
        }
    }

    /// 畫四格幹員選取格，對應 `render`。
    pub fn render(
        &self,
        canvas: &mut Canvas,
        anim_mgr: &AnimationManager,
        selection: &SquadSelection,
        mission: &Mission,
        palette: &Palette,
    ) {
        for a in 0..Squad::MAX_SLOT {
            Self::draw_selector_for_agent(canvas, anim_mgr, a, mission, selection.is_agent_selected(a), palette);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_areas() {
        let r = AgentSelectorRenderer;
        assert_eq!(r.has_clicked_on_agent_selector(10, 10), SelectorEvent::SelectAgent { agent_slot: 0 });
        assert_eq!(r.has_clicked_on_agent_selector(100, 45), SelectorEvent::SelectAgent { agent_slot: 1 });
        assert_eq!(r.has_clicked_on_agent_selector(10, 100), SelectorEvent::SelectAgent { agent_slot: 2 });
        assert_eq!(r.has_clicked_on_agent_selector(64, 145), SelectorEvent::SelectAgent { agent_slot: 3 });
        // 第 1 格的腎上腺素條：左緣 4、上緣 48，x = 32 為 50%
        assert_eq!(
            r.has_clicked_on_agent_selector(32, 50),
            SelectorEvent::SelectIpa { agent_slot: 0, ipa_type: IPAType::Adrenaline, percentage: 50 }
        );
        // 第 4 格的智力條：左緣 68、上緣 148 + 28
        assert_eq!(
            r.has_clicked_on_agent_selector(68 + 56, 148 + 28 + 10),
            SelectorEvent::SelectIpa { agent_slot: 3, ipa_type: IPAType::Intelligence, percentage: 100 }
        );
        // 兩條之間的空隙（上緣 48 + 10 之後到 62 之前）
        assert_eq!(r.has_clicked_on_agent_selector(32, 60), SelectorEvent::None);
        // 全選鈕的位置不是選取格
        assert_eq!(r.has_clicked_on_agent_selector(32, 95), SelectorEvent::None);
    }

    #[test]
    fn percentage_clamps_and_truncates() {
        let r = AgentSelectorRenderer;
        assert_eq!(r.get_percentage_any_x(0, -20), 0);
        assert_eq!(r.get_percentage_any_x(1, 500), 100);
        // 1 / 56 * 100 = 1.78… 截斷為 1
        assert_eq!(r.get_percentage_any_x(0, 5), 1);
        assert_eq!(r.get_percentage_any_x(1, 68 + 28), 50);
    }
}
