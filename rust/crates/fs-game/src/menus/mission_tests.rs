// SPDX-License-Identifier: GPL-3.0-or-later
//! 簡報、戰場與結算選單，以及任務結束後同步冷凍艙的測試（Rust 版新增）。都需要原版資料（`FSR_SYND_DATA`）。
//!
//! 戰場的任務以 `MissionManager::create_mission` 建立（不建地表），測試不推進任務（每個選單實例的 tick 合計不超過 33 ms），
//! 也不做需要地表或行人行為的操作（點地圖、選取射擊武器、拖曳以外的射擊）。
//!
//! 設定 `FSR_GAME_PREVIEW_DIR` 時把畫面存成 PNG；`FSR_MENUS_PROFILE` 選顯示設定檔。

use fs_engine::common::{Color, Point2D, map_y};
use fs_engine::io::keys::{Key, KeyCode, key_mod};
use fs_engine::menus::menu::{
    MOUSE_LEFT_BUTTON, MOUSE_MIDDLE_BUTTON, MOUSE_MIDDLE_BUTTON_MASK, key_event, key_up_event, leave, mouse_down_event,
    mouse_motion_event, mouse_up_event, render,
};
use fs_engine::menus::{FormatArg, Menu, MenuCtx, MenuFactory, WidgetId, c_format};
use fs_engine::system::{CursorKind, System};
use fs_kernel::events::{KernelEvent, MissionStatus};
use fs_kernel::mgr::agent_manager::MAX_AGENT;
use fs_kernel::model::ids::{ObjRef, PedId};
use fs_kernel::model::ipa_stim::IPAType;
use fs_kernel::model::map_object::{MapObject, ShootableMapObject};
use fs_kernel::model::mission::Mission;
use fs_kernel::model::ped::OG_DM_AGENT;
use fs_kernel::model::research::ResType;
use fs_kernel::model::weapon::{WeaponInstance, WeaponType};

use super::tests::{Harness, count_painted, save_preview};
use crate::app::GameState;
use crate::core::game_session::StatusBlk;
use crate::menus::agent_selector_renderer::{AgentSelectorRenderer, SelectorEvent};
use crate::menus::brief_menu::{BriefMenu, MINI_MAP_SCREEN_POS};
use crate::menus::debrief_menu::DebriefMenu;
use crate::menus::game_menu_factory::GameMenuFactory;
use crate::menus::game_menu_id::{
    MENU_ID_BRIEF, MENU_ID_CONF, MENU_ID_LD_SAVE, MENU_ID_MAIN, MENU_ID_MAP, MENU_ID_RESEARCH, MENU_ID_SELECT,
};
use crate::menus::game_menu_id::{MENU_ID_FLI_MISSION_ABORTED, MENU_ID_FLI_SUCCESS};
use crate::menus::gameplay_menu::GameplayMenu;
use crate::menus::minimap_renderer::Zoom;
use crate::touch::{EXTRA_ZONE_ID_BASE, screen_of, snapshot_of_menu};
use fs_touch::{ScreenId, TargetKind, ZoneFlags, ZoneKind};

/// 選第一個可玩的地區，資金設成一百萬。
fn select_first_available_block(h: &mut Harness) -> usize {
    let s = h.game.ctrl.session_mut();
    let idx = (0..50).find(|&i| s.block(i).status == StatusBlk::Avail).expect("沒有可玩的地區");
    s.set_selected_block_id(idx as u8);
    s.set_money(1_000_000);
    idx
}

/// 以 `create_mission` 建立選取地區的任務（不建地表）。
fn install_mission(h: &mut Harness) {
    let GameState { ctrl, anim, .. } = &mut h.game;
    assert!(ctrl.create_selected_mission_without_surfaces(&h.app, anim), "建立任務失敗");
}

/// 按下並放開滑鼠左鍵（放開時處理事件）。
fn click(menu: &mut dyn Menu<GameState>, ctx: &mut MenuCtx<'_, GameState>, x: i32, y: i32) {
    mouse_down_event(menu, ctx, Point2D::new(x, y), MOUSE_LEFT_BUTTON);
    mouse_up_event(menu, ctx, Point2D::new(x, y), MOUSE_LEFT_BUTTON);
}

/// 點某個按鈕的中央。
fn click_widget(menu: &mut dyn Menu<GameState>, ctx: &mut MenuCtx<'_, GameState>, id: WidgetId) {
    let a = menu.base().action(id).expect("按鈕").action_base();
    let (x, y) = (a.x() + a.width() / 2, a.y() + a.height() / 2);
    click(menu, ctx, x, y);
}

/// 清掉畫布再畫（遊戲裡由選單管理器先畫背景）。
fn fresh_render(menu: &mut dyn Menu<GameState>, ctx: &mut MenuCtx<'_, GameState>) {
    ctx.canvas.clear(Color::TRANSPARENT);
    render(menu, ctx);
}

fn press(menu: &mut dyn Menu<GameState>, ctx: &mut MenuCtx<'_, GameState>, code: KeyCode) {
    key_event(menu, ctx, Key::code(code));
}

fn is_enabled(menu: &dyn Menu<GameState>, id: WidgetId) -> bool {
    menu.base().action(id).is_some_and(|a| a.action_base().is_widget_enabled())
}

fn is_visible(menu: &dyn Menu<GameState>, id: WidgetId) -> bool {
    menu.base().action(id).is_some_and(|a| a.action_base().is_visible())
}

fn static_text(menu: &dyn Menu<GameState>, id: WidgetId) -> String {
    menu.base().get_static(id).map_or(String::new(), |s| s.text().to_string())
}

fn non_empty_lines(menu: &BriefMenu) -> usize {
    menu.page().iter().filter(|l| !l.is_empty()).count()
}

#[test]
fn brief_buys_info_and_enhancement_and_scrolls() {
    let Some(mut h) = Harness::with_original_data("brief") else { return };
    select_first_available_block(&mut h);
    let mut ctx = h.ctx();
    let mut menu = BriefMenu::new(&mut ctx);
    assert!(menu.handle_before_show(&mut ctx));
    let [info_but, enh_but, next_but, prev_but] = menu.button_ids();
    let [txt_money, txt_info, txt_enh] = menu.text_ids();
    let (nb_infos, nb_enhts) = {
        let b = menu.briefing().expect("簡報");
        (b.nb_infos(), b.nb_enhts())
    };
    assert!(nb_infos >= 1 && nb_enhts >= 1);
    assert_eq!(ctx.game.ctrl.session().selected_block().info_level, 0);
    assert_eq!(menu.minimap_renderer().common.zoom, Zoom::X4);
    assert!(!menu.minimap_renderer().draws_enemies());
    assert!(!is_visible(&menu, prev_but), "第一頁不顯示上一頁");
    let lines_before = non_empty_lines(&menu);
    assert!(lines_before > 0);
    fresh_render(&mut menu, &mut ctx);
    save_preview(ctx.canvas, "brief-start");

    // 買完所有情報：每次扣掉這一級的價格，價格欄換成下一級，買完停用按鈕
    for lvl in 0..nb_infos {
        let money = ctx.game.ctrl.session().money();
        let cost = menu.briefing().unwrap().info_cost(lvl);
        assert!(is_enabled(&menu, info_but));
        click_widget(&mut menu, &mut ctx, info_but);
        assert_eq!(ctx.game.ctrl.session().money(), money - cost as u32, "第 {lvl} 級情報");
        assert_eq!(i32::from(ctx.game.ctrl.session().selected_block().info_level), lvl + 1);
        assert_eq!(static_text(&menu, txt_money), (money - cost as u32).to_string());
        if lvl + 1 < nb_infos {
            assert_eq!(static_text(&menu, txt_info), menu.briefing().unwrap().info_cost(lvl + 1).to_string());
        }
    }
    assert!(!is_enabled(&menu, info_but));
    assert_eq!(static_text(&menu, txt_info), "");
    assert!(non_empty_lines(&menu) >= lines_before, "買情報後簡報變長");
    // 停用後再點不扣錢
    let money = ctx.game.ctrl.session().money();
    click_widget(&mut menu, &mut ctx, info_but);
    assert_eq!(ctx.game.ctrl.session().money(), money);

    // 買完所有強化：小地圖每次縮小一級，買完畫出敵人
    for lvl in 0..nb_enhts {
        let money = ctx.game.ctrl.session().money();
        let cost = menu.briefing().unwrap().enhance_cost(lvl);
        let maxtile = menu.minimap_renderer().common.mm_maxtile;
        click_widget(&mut menu, &mut ctx, enh_but);
        assert_eq!(ctx.game.ctrl.session().money(), money - cost as u32, "第 {lvl} 級強化");
        let mm = &menu.minimap_renderer().common;
        assert_eq!(mm.mm_maxtile, 120 / mm.pixpertile);
        assert!(mm.mm_maxtile >= maxtile, "縮小後顯示更多 tile");
        if lvl + 1 < nb_enhts {
            assert_eq!(static_text(&menu, txt_enh), menu.briefing().unwrap().enhance_cost(lvl + 1).to_string());
        }
    }
    assert!(menu.minimap_renderer().draws_enemies());
    assert!(!is_enabled(&menu, enh_but));
    assert_eq!(static_text(&menu, txt_enh), "");
    assert_eq!(menu.minimap_renderer().common.zoom, BriefMenu::to_zoom_level(nb_enhts as u8));

    // 翻頁：有下一頁時，下一頁從第 10 行開始，上一頁回到第一頁
    if is_visible(&menu, next_but) {
        let first_page = menu.page().to_vec();
        click_widget(&mut menu, &mut ctx, next_but);
        assert_eq!(menu.start_line(), 10);
        assert!(is_visible(&menu, prev_but));
        assert_ne!(menu.page(), &first_page[..]);
        fresh_render(&mut menu, &mut ctx);
        save_preview(ctx.canvas, "brief-page2");
        click_widget(&mut menu, &mut ctx, prev_but);
        assert_eq!(menu.start_line(), 0);
        assert_eq!(menu.page(), &first_page[..]);
        assert!(!is_visible(&menu, prev_but));
    } else {
        eprintln!("這個任務的簡報只有一頁");
    }

    // 小地圖的捲動區：上緣經 mapY，方框內左 40、右 40、上 40、下 40 像素
    let mm_y = map_y(MINI_MAP_SCREEN_POS.y);
    let step = 30 / menu.minimap_renderer().common.pixpertile;
    let w0 = menu.minimap_renderer().common.world;
    assert!(menu.handle_mouse_down(&mut ctx, Point2D::new(510, mm_y + 60), MOUSE_LEFT_BUTTON));
    let w1 = menu.minimap_renderer().common.world;
    assert_eq!(w1.tx, (w0.tx - step).max(0), "往左捲");
    assert_eq!(w1.ty, w0.ty);
    assert!(menu.handle_mouse_down(&mut ctx, Point2D::new(560, mm_y + 10), MOUSE_LEFT_BUTTON));
    let w2 = menu.minimap_renderer().common.world;
    assert_eq!(w2.ty, (w1.ty - step).max(0), "往上捲");
    assert_eq!(w2.tx, w1.tx);
    assert!(menu.handle_mouse_down(&mut ctx, Point2D::new(600, mm_y + 100), MOUSE_LEFT_BUTTON));
    let w3 = menu.minimap_renderer().common.world;
    assert!(w3.tx >= w2.tx && w3.ty >= w2.ty, "往右下捲");
    // 中央不捲動但吃掉事件；方框外不處理
    assert!(menu.handle_mouse_down(&mut ctx, Point2D::new(560, mm_y + 60), MOUSE_LEFT_BUTTON));
    assert_eq!(menu.minimap_renderer().common.world, w3);
    assert!(!menu.handle_mouse_down(&mut ctx, Point2D::new(560, mm_y - 1), MOUSE_LEFT_BUTTON));
    assert!(!menu.handle_mouse_down(&mut ctx, Point2D::new(560, mm_y + 120), MOUSE_LEFT_BUTTON));
    assert!(!menu.handle_mouse_down(&mut ctx, Point2D::new(560, mm_y + 60), 3));

    menu.handle_tick(&mut ctx, 16);
    fresh_render(&mut menu, &mut ctx);
    save_preview(ctx.canvas, "brief-bought");
    leave(&mut menu, &mut ctx);
    assert!(menu.briefing().is_none());
}

#[test]
fn debrief_shows_stats_and_finished_research() {
    let Some(mut h) = Harness::with_original_data("debrief") else { return };
    let block_idx = select_first_available_block(&mut h);
    install_mission(&mut h);

    // 開始第一個武器研究並給最高經費，任務時間長到足以完成
    let (rid, projected_hours) = {
        let rm = h.game.ctrl.session_mut().research_manager_mut();
        let rid = rm.get_available_weapons_search().get(0).expect("沒有武器研究").research;
        rm.start(rid);
        let r = rm.research_mut(rid).unwrap();
        while r.incr_funding() {}
        (rid, r.get_projected_hour())
    };
    let duration = (projected_hours as u32 + 2) * 4000;
    {
        let (m, wm, counters) = h.game.ctrl.mission_weapons_counters();
        let m = m.unwrap();
        m.start(wm, counters);
        m.stats_mut().incr_shots(10);
        m.stats_mut().incr_hits(7);
        m.stats_mut().incr_mission_duration(duration);
        m.end_with_status(MissionStatus::Completed);
        m.stats_mut().incr_police_killed();
        m.stats_mut().incr_police_killed();
        m.stats_mut().incr_civil_killed();
    }
    let stats = h.game.ctrl.mission().unwrap().stats().clone();

    let mut ctx = h.ctx();
    let mut menu = DebriefMenu::new(&mut ctx);
    assert!(menu.handle_before_show(&mut ctx));
    let [status, used, captured, time, agt, crim, civ, pol, guard, conv, prec] = menu.stats_field_ids();
    let [search, weap1, weap2] = menu.research_field_ids();
    assert_eq!(menu.static_text(status), ctx.get_message("DEBRIEF_MIS_COMP"));
    assert_eq!(menu.static_text(used), stats.nb_agents().to_string());
    assert_eq!(menu.static_text(captured), stats.nb_agent_captured().to_string());
    let (days, hours) = ctx.game.ctrl.session().current_time().get_day_hour_from_period(duration);
    let fmt = ctx.get_message("DEBRIEF_TIME_FORMAT");
    assert_eq!(menu.static_text(time), c_format(&fmt, &[FormatArg::from(hours), FormatArg::from(days)]));
    assert_eq!(menu.static_text(agt), stats.enemy_killed().to_string());
    assert_eq!(menu.static_text(crim), stats.criminal_killed().to_string());
    assert_eq!(menu.static_text(civ), "1");
    assert_eq!(menu.static_text(pol), "2");
    assert_eq!(menu.static_text(guard), stats.guard_killed().to_string());
    assert_eq!(menu.static_text(conv), stats.convinced().to_string());
    assert_eq!(menu.static_text(prec), "70%");

    // 研究在結算時完成，顯示研究的武器
    let rm = ctx.game.ctrl.session().research_manager();
    let r = rm.research(rid).unwrap();
    assert_eq!(r.get_type(), ResType::Equips);
    let weapon_name = ctx.game.ctrl.weapon_manager().get_weapon(r.get_search_weapon()).unwrap().get_name().to_string();
    let fmt = ctx.get_message("DEBRIEF_SEARCH");
    assert_eq!(menu.static_text(search), c_format(&fmt, &[FormatArg::Str(&weapon_name)]));
    // C++ 在武器移回冷凍艙後才檢查，找不到新武器
    assert_eq!(menu.static_text(weap1), "");
    assert_eq!(menu.static_text(weap2), "");

    // 任務成功：地區完成，後續地區開放
    let session = ctx.game.ctrl.session();
    assert_eq!(session.block(block_idx).status, StatusBlk::Finished);
    if let Some(next) = session.block(block_idx).next {
        for t in next.split(':').filter(|t| !t.is_empty()) {
            let id: usize = t.parse().unwrap();
            assert_ne!(session.block(id).status, StatusBlk::Unavail, "後續地區 {id}");
        }
    }
    fresh_render(&mut menu, &mut ctx);
    assert!(count_painted(ctx.canvas) > 0);
    save_preview(ctx.canvas, "debrief");

    leave(&mut menu, &mut ctx);
    assert!(ctx.game.ctrl.mission().is_none(), "離開時刪除任務");
    assert_eq!(menu.static_text(search), "");
}

/// 只有失敗與放棄時的狀態文字。
#[test]
fn debrief_status_for_failed_and_aborted() {
    let Some(mut h) = Harness::with_original_data("debrief-status") else { return };
    let block_idx = select_first_available_block(&mut h);
    for (st, key) in [(MissionStatus::Failed, "DEBRIEF_MIS_FAILED"), (MissionStatus::Aborted, "DEBRIEF_MIS_ABORT")] {
        install_mission(&mut h);
        h.game.ctrl.mission_mut().unwrap().end_with_status(st);
        let mut ctx = h.ctx();
        let mut menu = DebriefMenu::new(&mut ctx);
        assert!(menu.handle_before_show(&mut ctx));
        assert_eq!(menu.static_text(menu.stats_field_ids()[0]), ctx.get_message(key));
        assert_eq!(menu.static_text(menu.stats_field_ids()[10]), ctx.get_message("DEBRIEF_NO_BULLET"));
        leave(&mut menu, &mut ctx);
        // 沒有成功：地區照舊
        assert_eq!(ctx.game.ctrl.session().block(block_idx).status, StatusBlk::Avail);
    }
}

/// 冷凍艙中第 `slot` 格幹員身上的武器種類。
fn cryo_weapon_types(h: &Harness, slot: usize) -> Vec<WeaponType> {
    h.game
        .ctrl
        .agents()
        .squad_member(slot)
        .map_or(Vec::new(), |a| a.weapons.weapons().iter().map(|w| w.get_class().get_type()).collect())
}

fn nb_agents(h: &Harness) -> usize {
    (0..MAX_AGENT).filter(|&i| h.game.ctrl.agents().agent(i).is_some()).count()
}

#[test]
fn transfer_agent_to_cryo_chamber_matches_save() {
    let Some(mut h) = Harness::with_original_data("cryo") else { return };
    select_first_available_block(&mut h);
    install_mission(&mut h);
    let squad_size = h.game.ctrl.mission().unwrap().get_squad().size();
    assert_eq!(squad_size, 4);

    // 第 1 格陣亡，第 0 格在任務中撿到通行卡
    {
        let (m, wm, counters) = h.game.ctrl.mission_weapons_counters();
        let m = m.unwrap();
        let p0 = m.get_squad().member(0).unwrap();
        let p1 = m.get_squad().member(1).unwrap();
        m.ped_mut(p1).shootable_mut().set_health(0);
        let card = WeaponInstance::create_instance(wm.get_weapon(WeaponType::AccessCard).unwrap(), -1, counters);
        let wid = m.add_weapon_instance(card);
        m.ped_add_weapon(p0, wid);
        m.weapon_mut(wid).set_owner(Some(p0));
        m.end_with_status(MissionStatus::Failed);
    }
    let expected0: Vec<WeaponType> = {
        let m = h.game.ctrl.mission().unwrap();
        let p0 = m.ped(m.get_squad().member(0).unwrap());
        (0..p0.num_weapons()).map(|i| m.weapon(p0.weapon(i).unwrap()).get_class().get_type()).collect()
    };
    assert_eq!(expected0.last(), Some(&WeaponType::AccessCard));
    let agents_before = nb_agents(&h);

    {
        let GameState { ctrl, anim, .. } = &mut h.game;
        ctrl.handle_mission_end(&h.app, anim);
    }
    assert!(h.game.ctrl.agents().squad_member(1).is_none(), "陣亡的幹員從冷凍艙刪除");
    assert_eq!(nb_agents(&h), agents_before - 1);
    assert_eq!(cryo_weapon_types(&h, 0), expected0);
    // 武器移走了，行人身上沒有
    let m = h.game.ctrl.mission().unwrap();
    assert_eq!(m.ped(m.get_squad().member(0).unwrap()).num_weapons(), 0);

    // 存檔再讀回，冷凍艙一致
    assert!(h.game.ctrl.save_game_to_file(&h.app.paths, 3, "CRYO"));
    let before: Vec<Vec<WeaponType>> = (0..4).map(|s| cryo_weapon_types(&h, s)).collect();
    h.game.ctrl.destroy_mission();
    assert!(h.game.ctrl.reset(&h.app));
    assert!(h.game.ctrl.load_game_from_file(&h.app, &h.res.logos, 3));
    let after: Vec<Vec<WeaponType>> = (0..4).map(|s| cryo_weapon_types(&h, s)).collect();
    assert_eq!(before, after);
    assert!(h.game.ctrl.agents().squad_member(1).is_none());
    assert_eq!(nb_agents(&h), agents_before - 1);
}

#[test]
fn transfer_recruits_every_enemy_agent_when_captured() {
    let Some(mut h) = Harness::with_original_data("cryo-captured") else { return };
    select_first_available_block(&mut h);
    install_mission(&mut h);
    let nb_enemy_agents = {
        let m = h.game.ctrl.mission_mut().unwrap();
        m.end_with_status(MissionStatus::Completed);
        m.stats_mut().incr_agent_captured();
        let size = m.get_squad().size();
        (size..m.num_peds()).filter(|&i| m.ped(PedId(i as u16)).obj_group_def() == OG_DM_AGENT).count()
    };
    let agents_before = nb_agents(&h);
    {
        let GameState { ctrl, anim, .. } = &mut h.game;
        ctrl.transfer_agent_to_cryo_chamber(anim);
    }
    // C++ 原樣：不論是否被說服或已死亡，每個敵方幹員都加入（冷凍艙滿了為止）
    assert_eq!(nb_agents(&h), (agents_before + nb_enemy_agents).min(MAX_AGENT));
}

/// 小隊第 `slot` 格的行人。
fn member(m: &Mission, slot: usize) -> PedId {
    m.get_squad().member(slot).unwrap()
}

fn mission(h: &Harness) -> &Mission {
    h.game.ctrl.mission().unwrap()
}

// 戰場測試每個動作重新取一次 MenuCtx，動作之間直接檢查 HeadlessSystem。

fn g_click(menu: &mut GameplayMenu, h: &mut Harness, x: i32, y: i32) {
    click(menu, &mut h.ctx(), x, y);
}

fn g_press(menu: &mut GameplayMenu, h: &mut Harness, code: KeyCode) {
    press(menu, &mut h.ctx(), code);
}

fn g_motion(menu: &mut GameplayMenu, h: &mut Harness, x: i32, y: i32, state: u32) {
    mouse_motion_event(menu, &mut h.ctx(), Point2D::new(x, y), state);
}

fn g_tick(menu: &mut GameplayMenu, h: &mut Harness, elapsed: u32) {
    assert!(menu.handle_tick(&mut h.ctx(), elapsed));
}

fn g_render(menu: &mut GameplayMenu, h: &mut Harness, name: &str) {
    fresh_render(menu, &mut h.ctx());
    assert!(count_painted(&h.canvas) > 0);
    save_preview(&h.canvas, name);
}

/// 在地圖區找一個看得到的非小隊行人，回傳它與游標要放的位置（行人框的中央）。
fn find_hover_point(menu: &GameplayMenu, m: &Mission, gw: i32, gh: i32) -> Option<(ObjRef, Point2D)> {
    let o = menu.display_origin();
    let map = m.get_map();
    for i in m.get_squad().size()..m.num_peds() {
        let pid = PedId(i as u16);
        let p = m.ped(pid);
        if !(p.shootable().is_alive() && p.base().is_drawable()) {
            continue;
        }
        let b = p.base();
        let sc = map.tile_to_screen_point(b.position());
        let (px, py) = (sc.x - 10, sc.y - (1 + b.tile_z()) * 16 - (b.off_z() * 16) / 128);
        let (x, y) = (px + 10 - o.x + 128, py + 17 - o.y);
        // 後面的車輛與武器迴圈會覆蓋行人：避開車輛與地上武器所在的框
        let covered = m.vehicles().iter().any(|v| {
            let s = map.tile_to_screen_point(v.base().position());
            let (vx, vy) = (s.x - 20, s.y - 10 - v.base().tile_z() * 16);
            let (mx, my) = (x - 128 + o.x, y + o.y);
            mx >= vx && my >= vy && mx < vx + 40 && my < vy + 32
        });
        if x > 128 && x < gw && (0..gh).contains(&y) && !covered {
            return Some((ObjRef::Ped(pid), Point2D::new(x, y)));
        }
    }
    None
}

#[test]
fn gameplay_input_and_rendering() {
    let Some(mut h) = Harness::with_original_data("gameplay") else { return };
    select_first_available_block(&mut h);
    // 第 0 格幹員只帶通行卡與掃描器（不能射擊，選取時不觸發行人行為）
    {
        let (agents, wm, counters, _) = h.game.ctrl.agents_weapons_counters();
        let a = agents.squad_member_mut(0).unwrap();
        while a.weapons.remove_weapon_at_index(0).is_some() {}
        a.weapons.add_weapon(WeaponInstance::create_instance(
            wm.get_weapon(WeaponType::AccessCard).unwrap(),
            -1,
            counters,
        ));
        a.weapons.add_weapon(WeaponInstance::create_instance(
            wm.get_weapon(WeaponType::Scanner).unwrap(),
            -1,
            counters,
        ));
    }
    install_mission(&mut h);
    let mut menu = GameplayMenu::new(&mut h.ctx());
    assert!(menu.handle_before_show(&mut h.ctx()));
    assert!(h.sys.native);
    let (gw, gh) = (h.sys.game_width(), h.sys.game_height());
    assert_eq!(menu.selection().get_leader_slot(), 0);
    assert_eq!(menu.selection().size(), 1);
    assert_eq!(menu.minimap_renderer().center(), Some(member(mission(&h), 0)));
    let origin0 = menu.display_origin();
    g_render(&mut menu, &mut h, "gameplay-start");

    // ---- 幹員選取 ----
    g_click(&mut menu, &mut h, 100, 10);
    assert_eq!(menu.selection().selected_slots(), vec![1]);
    assert_eq!(menu.selection().get_leader_slot(), 1);
    // Ctrl：加入群組，隊長不變
    h.sys.key_mods = key_mod::LCTRL;
    g_click(&mut menu, &mut h, 10, 110);
    assert_eq!(menu.selection().selected_slots(), vec![1, 2]);
    assert_eq!(menu.selection().get_leader_slot(), 1);
    // Ctrl 再點隊長：移出群組，隊長換成第一個可選而且不是原隊長的欄位（C++ 不管它有沒有被選取）
    g_click(&mut menu, &mut h, 100, 10);
    assert_eq!(menu.selection().selected_slots(), vec![2]);
    assert_eq!(menu.selection().get_leader_slot(), 0);
    h.sys.key_mods = 0;
    // 全選鈕
    g_click(&mut menu, &mut h, 10, 95);
    assert_eq!(menu.selection().size(), 4);
    assert!(menu.is_select_all_pressed());
    g_render(&mut menu, &mut h, "gameplay-select-all");
    // 0 鍵：只留隊長
    g_press(&mut menu, &mut h, KeyCode::Key0);
    assert_eq!(menu.selection().selected_slots(), vec![0]);
    assert!(!menu.is_select_all_pressed());
    // 2 鍵選第 1 格，小地圖跟著新隊長（C++ 以欄位當行人索引）
    g_press(&mut menu, &mut h, KeyCode::Key2);
    assert_eq!(menu.selection().selected_slots(), vec![1]);
    assert_eq!(menu.minimap_renderer().center(), Some(PedId(1)));
    g_press(&mut menu, &mut h, KeyCode::Key1);
    assert_eq!(menu.selection().selected_slots(), vec![0]);

    // ---- 捲動：方向鍵在下一個 tick 捲 16 像素 ----
    g_press(&mut menu, &mut h, KeyCode::Right);
    g_tick(&mut menu, &mut h, 16);
    assert_eq!(menu.display_origin(), Point2D::new(origin0.x + 16, origin0.y));
    g_press(&mut menu, &mut h, KeyCode::Down);
    g_tick(&mut menu, &mut h, 16);
    assert_eq!(menu.display_origin(), Point2D::new(origin0.x + 16, origin0.y + 16));
    // 提示列：任務進行中先顯示任務目標
    assert_eq!(menu.hint(), mission(&h).objective_msg());
    // 400 ms 內連按兩次 1：畫面回到第 0 格幹員
    g_press(&mut menu, &mut h, KeyCode::Key1);
    assert_eq!(menu.display_origin(), origin0);

    // ---- IPA：點條設定，拖曳時改所有選取的幹員，放開後停止 ----
    let p0 = member(mission(&h), 0);
    // 第 1 格的腎上腺素條：左緣 4、上緣 48，x = 32 是 50%
    mouse_down_event(&mut menu, &mut h.ctx(), Point2D::new(32, 50), MOUSE_LEFT_BUTTON);
    assert_eq!(menu.ipa_change(), Some((IPAType::Adrenaline, 0)));
    assert_eq!(mission(&h).ped(p0).adrenaline().amount(), 50);
    // 拖曳超出條的右端：取 100%
    h.res.reset_since_mouse_down();
    g_motion(&mut menu, &mut h, 120, 50, 1);
    assert_eq!(mission(&h).ped(p0).adrenaline().amount(), 100);
    mouse_up_event(&mut menu, &mut h.ctx(), Point2D::new(120, 50), MOUSE_LEFT_BUTTON);
    assert_eq!(menu.ipa_change(), None);
    g_motion(&mut menu, &mut h, 10, 50, 0);
    assert_eq!(mission(&h).ped(p0).adrenaline().amount(), 100);
    // 第 2 格的知覺條（左緣 68、上緣 62）：最左端是 0%
    let p1 = member(mission(&h), 1);
    g_click(&mut menu, &mut h, 68, 63);
    assert_eq!(mission(&h).ped(p1).perception().amount(), 0);
    g_render(&mut menu, &mut h, "gameplay-ipa");

    // ---- 武器面板 ----
    let card = mission(&h).ped(p0).weapon(0).unwrap();
    g_click(&mut menu, &mut h, 10, 210);
    assert_eq!(mission(&h).ped(p0).selected_weapon(), Some(card));
    g_render(&mut menu, &mut h, "gameplay-weapon");
    // F5 是第 1 把：再選一次就取消
    g_press(&mut menu, &mut h, KeyCode::F5);
    assert_eq!(mission(&h).ped(p0).selected_weapon(), None);
    // F1 得到索引 252，不做事
    g_press(&mut menu, &mut h, KeyCode::F1);
    assert_eq!(mission(&h).ped(p0).selected_weapon(), None);
    // 沒有武器的格子
    g_click(&mut menu, &mut h, 100, 240);
    assert_eq!(mission(&h).ped(p0).selected_weapon(), None);

    // ---- 游標 ----
    g_motion(&mut menu, &mut h, 50, 300, 0);
    assert_eq!(h.sys.cursor, CursorKind::PointerYellow);
    // 把第一個看得到的路人移到隊長左上兩格，確保在畫面內（測試不推進任務，只影響繪製與點選）
    {
        let m = h.game.ctrl.mission_mut().unwrap();
        let lp = *m.ped(member(m, 0)).base().position();
        let first = (m.get_squad().size()..m.num_peds()).map(|i| PedId(i as u16)).find(|&p| {
            let p = m.ped(p);
            p.shootable().is_alive() && p.base().is_drawable()
        });
        if let Some(p) = first {
            m.ped_mut(p).base_mut().set_position(lp.tx - 2, lp.ty, lp.tz, lp.ox, lp.oy, lp.oz);
        }
    }
    let (obj, pt) = find_hover_point(&menu, mission(&h), gw, gh).expect("畫面上沒有路人");
    g_motion(&mut menu, &mut h, pt.x, pt.y, 0);
    assert_eq!(menu.target(), Some(obj));
    // 選取的幹員沒有拿武器：不在射程內
    assert_eq!(h.sys.cursor, CursorKind::Target);
    g_render(&mut menu, &mut h, "gameplay-target");
    // 地圖區沒有物件的地方
    g_motion(&mut menu, &mut h, gw - 2, 2, 0);
    if menu.target().is_none() {
        assert_eq!(h.sys.cursor, CursorKind::Pointer);
    }

    // ---- 平移：中鍵按住時藏游標，放開時恢復；Tab 加移動也會平移 ----
    mouse_down_event(&mut menu, &mut h.ctx(), Point2D::new(300, 200), MOUSE_MIDDLE_BUTTON);
    assert!(menu.is_panning());
    assert!(!h.sys.cursor_visible);
    g_motion(&mut menu, &mut h, 310, 200, MOUSE_MIDDLE_BUTTON_MASK);
    mouse_up_event(&mut menu, &mut h.ctx(), Point2D::new(310, 200), MOUSE_MIDDLE_BUTTON);
    assert!(!menu.is_panning());
    assert!(h.sys.cursor_visible);
    g_press(&mut menu, &mut h, KeyCode::Tab);
    g_motion(&mut menu, &mut h, 320, 200, 0);
    assert!(menu.is_panning());
    key_up_event(&mut menu, &mut h.ctx(), Key::code(KeyCode::Tab));
    assert!(!menu.is_panning());
    assert!(h.sys.cursor_visible);

    // ---- 暫停：P 切換，暫停時 tick 與按鍵都不動 ----
    g_press(&mut menu, &mut h, KeyCode::P);
    assert!(menu.base().paused);
    let o = menu.display_origin();
    g_press(&mut menu, &mut h, KeyCode::Left);
    g_tick(&mut menu, &mut h, 1000);
    assert_eq!(menu.display_origin(), o);
    g_render(&mut menu, &mut h, "gameplay-paused");
    g_press(&mut menu, &mut h, KeyCode::P);
    assert!(!menu.base().paused);

    // ---- 幹員陣亡事件：取消選取、藏起標記 ----
    let p3 = member(mission(&h), 3);
    {
        let m = h.game.ctrl.mission_mut().unwrap();
        m.ped_mut(p3).shootable_mut().set_health(0);
        m.events.push(KernelEvent::AgentDied { ped: p3 });
    }
    g_click(&mut menu, &mut h, 100, 110);
    assert!(!menu.selection().is_agent_selected(3), "陣亡的幹員不能選");
    let id = usize::from(mission(&h).ped(p3).id());
    assert!(!mission(&h).sfx_objects()[id + 4].base().is_drawable());
    assert!(mission(&h).is_running());

    // ---- 除錯鍵 F11 結束任務，空白鍵前往成功動畫 ----
    if cfg!(debug_assertions) {
        g_press(&mut menu, &mut h, KeyCode::F11);
        assert!(mission(&h).completed());
        g_press(&mut menu, &mut h, KeyCode::Space);
        assert_eq!(h.nav.next_menu_id(), MENU_ID_FLI_SUCCESS);
    }
    leave(&mut menu, &mut h.ctx());
    assert!(!h.sys.native);
    assert_eq!(menu.selection().size(), 0);
}

#[test]
fn gameplay_wasd_pan_and_escape() {
    let Some(mut h) = Harness::with_original_data("gameplay-wasd") else { return };
    select_first_available_block(&mut h);
    install_mission(&mut h);
    let mut menu = GameplayMenu::new(&mut h.ctx());
    assert!(menu.handle_before_show(&mut h.ctx()));
    let o = menu.display_origin();

    // WASD：速度以 1 - exp(-0.02 × elapsed) 趨近 1 像素／毫秒，整數部分才捲動
    h.sys.keys_down = vec![KeyCode::D, KeyCode::S];
    let (mut vel, mut acc, mut moved) = (0.0f32, 0.0f32, 0i32);
    for _ in 0..2 {
        g_tick(&mut menu, &mut h, 16);
        let alpha = 1.0f32 - (-0.02f32 * 16.0).exp();
        vel += alpha * (1.0 - vel);
        acc += vel * 16.0;
        let ip = acc as i32;
        moved += ip;
        acc -= ip as f32;
    }
    assert!(moved > 0);
    assert_eq!(menu.display_origin(), Point2D::new(o.x + moved, o.y + moved));
    h.sys.keys_down.clear();

    // Esc：放棄任務並前往放棄動畫
    g_press(&mut menu, &mut h, KeyCode::Escape);
    assert_eq!(mission(&h).get_status(), MissionStatus::Aborted);
    assert_eq!(h.nav.next_menu_id(), MENU_ID_FLI_MISSION_ABORTED);
    leave(&mut menu, &mut h.ctx());
}

/// 載入選取地區的任務（含地表），回傳顯示好的戰場選單。
fn load_gameplay(h: &mut Harness) -> GameplayMenu {
    select_first_available_block(h);
    {
        let GameState { ctrl, anim, .. } = &mut h.game;
        assert!(ctrl.load_selected_mission(&h.app, anim));
    }
    let mut menu = GameplayMenu::new(&mut h.ctx());
    assert!(menu.handle_before_show(&mut h.ctx()));
    menu
}

/// 固定種子時同一個任務跑兩次結果相同；任務消耗了 `rand()`，結算後 `rand()` 從任務用到的地方接著往下
/// （C++ 的 `rand()` 是全域的一串，見 `game_controller.rs` 的模組說明）。
#[test]
fn mission_rng_is_reproducible_and_handed_back_after_debrief() {
    fn run(tag: &str) -> Option<(Vec<fs_kernel::model::position::TilePoint>, i32, i32, i32)> {
        let mut h = Harness::with_original_data(tag)?;
        let before_mission = h.game.ctrl.rng.clone().rand();
        let mut menu = load_gameplay(&mut h);
        // 30 秒：平民閒逛、暗殺目標走向汽車（這段只用任務專用的 mt19937）
        for _ in 0..1500 {
            g_tick(&mut menu, &mut h, 20);
        }
        // 第 1 名幹員自殺：掉落武器時每把呼叫兩次 rand()
        g_press(&mut menu, &mut h, KeyCode::Key1);
        h.sys.key_mods = key_mod::LCTRL;
        g_press(&mut menu, &mut h, KeyCode::D);
        h.sys.key_mods = 0;
        for _ in 0..50 {
            g_tick(&mut menu, &mut h, 20);
        }
        assert!(!mission(&h).ped(member(mission(&h), 0)).shootable().is_alive());
        let positions = mission(&h).peds().iter().map(|p| *p.base().position()).collect();
        let next_in_mission = mission(&h).rng.clone().rand();
        g_press(&mut menu, &mut h, KeyCode::Escape);
        leave(&mut menu, &mut h.ctx());
        let mut ctx = h.ctx();
        let mut debrief = DebriefMenu::new(&mut ctx);
        assert!(debrief.handle_before_show(&mut ctx));
        let after_debrief = ctx.game.ctrl.rng.rand();
        leave(&mut debrief, &mut ctx);
        Some((positions, before_mission, next_in_mission, after_debrief))
    }
    let Some(a) = run("rng-a") else { return };
    let b = run("rng-b").unwrap();
    assert_eq!(a, b, "同一種子跑兩次，行人位置或亂數不同");
    let (_, before_mission, next_in_mission, after_debrief) = a;
    // 任務期間（幹員掉落武器）消耗了 rand()
    assert_ne!(before_mission, next_in_mission);
    // 放棄任務的結算不用 rand()：結算後的下一個值就是任務裡的下一個值
    assert_eq!(after_debrief, next_in_mission);
}

/// 長時間推進戰場：目標訊號、撤離訊號與警察警告經任務的事件佇列送到小地圖與戰場選單，每次推進後佇列清空。
#[test]
fn long_tick_event_dispatch() {
    let Some(mut h) = Harness::with_original_data("long-tick") else { return };
    let mut menu = load_gameplay(&mut h);

    // 開場的暗殺目標：小地圖以目標為訊號源，訊號圈隨時間擴大後重來
    g_tick(&mut menu, &mut h, 20);
    assert_eq!(menu.minimap_renderer().signal_state().0, 1);
    let mut radii = std::collections::BTreeSet::new();
    for _ in 0..3000 {
        g_tick(&mut menu, &mut h, 20);
        assert!(mission(&h).events.is_empty());
        assert_eq!(menu.minimap_renderer().signal_state().0, 1);
        radii.insert(menu.minimap_renderer().signal_state().1);
    }
    assert!(radii.len() > 3, "訊號圈沒有變化：{radii:?}");

    // 警察警告反覆送出：由戰場選單處理，不留在佇列
    for _ in 0..5 {
        h.game.ctrl.mission_mut().unwrap().events.push(KernelEvent::PoliceWarningEmitted);
        g_tick(&mut menu, &mut h, 20);
        assert!(mission(&h).events.is_empty());
    }

    // 撤離點在隊長腳下：小地圖改畫固定大小的暗紅圈，長時間推進也不變
    let leader = member(mission(&h), 0);
    let mut evacuation_point = fs_kernel::model::position::WorldPoint::default();
    evacuation_point.convert_from_tile_point(mission(&h).ped(leader).base().position());
    h.game.ctrl.mission_mut().unwrap().events.push(KernelEvent::EvacuateObjectiveStarted { evacuation_point });
    g_tick(&mut menu, &mut h, 20);
    for _ in 0..1000 {
        g_tick(&mut menu, &mut h, 20);
        assert_eq!(menu.minimap_renderer().signal_state(), (2, 15, fs_engine::common::game_color::DARK_RED));
    }

    // 目標結束：訊號清除
    h.game.ctrl.mission_mut().unwrap().events.push(KernelEvent::ObjectiveEnded { succeeded: true });
    g_tick(&mut menu, &mut h, 20);
    assert_eq!(menu.minimap_renderer().signal_state().0, 0);
    leave(&mut menu, &mut h.ctx());
}

/// 同一個 tick 內全員陣亡：任務只結束一次。C++ 在最後一名幹員死亡的當下呼叫一次 `endWithStatus(Failed)`（Rust 由 kernel 執行）；
/// 戰場選單收到 `AgentDied` 時若再呼叫，`updateStats` 會重複累計。
#[test]
fn squad_suicide_ends_mission_once() {
    use fs_kernel::model::damage::{DamageToInflict, DamageType};
    use fs_kernel::model::ped::PedType;
    let Some(mut h) = Harness::with_original_data("suicide-once") else { return };
    let mut menu = load_gameplay(&mut h);
    // 先讓一名平民（不是暗殺目標）死亡，結算的統計會計入它
    let m = mission(&h);
    let is_target = |p: PedId| m.objectives().iter().any(|o| o.target() == Some(ObjRef::Ped(p)));
    let civilian = (0..m.num_peds())
        .map(|i| PedId(i as u16))
        .find(|&p| m.ped(p).ped_type() == PedType::Civilian && !is_target(p))
        .unwrap();
    {
        let GameState { ctrl, anim, .. } = &mut h.game;
        let (Some(m), _, counters) = ctrl.mission_weapons_counters() else { panic!() };
        let mut env = fs_kernel::model::mission::SimEnv { anim_mgr: anim, counters };
        let mut d = DamageToInflict {
            dtype: DamageType::Bullet,
            dvalue: 1000,
            d_owner: Some(ObjRef::Ped(member(m, 0))),
            ..Default::default()
        };
        m.ped_handle_hit(civilian, &mut d, &mut env);
    }
    for _ in 0..50 {
        g_tick(&mut menu, &mut h, 20);
    }
    assert!(!mission(&h).ped(civilian).shootable().is_alive());
    assert!(mission(&h).is_running());

    // 全選後 Ctrl+D：四名幹員同一個 tick 死亡
    g_press(&mut menu, &mut h, KeyCode::Key0);
    h.sys.key_mods = key_mod::LCTRL;
    g_press(&mut menu, &mut h, KeyCode::D);
    h.sys.key_mods = 0;
    for _ in 0..50 {
        g_tick(&mut menu, &mut h, 20);
    }
    let m = mission(&h);
    assert!(m.get_squad().is_all_dead(m.peds()));
    assert_eq!(m.get_status(), MissionStatus::Failed);
    assert_eq!(m.stats().civil_killed(), 1);
    leave(&mut menu, &mut h.ctx());
}

// ---- 觸控快照 ----

/// 各選單的觸控快照：每個元件區的中心與兩個角都落在該元件的 `is_mouse_over` 內，觸控落點才會與滑鼠一致；
/// 熱鍵指向存在的可點區；各畫面的特別處理照設計文件 5.2 節。
#[test]
fn touch_snapshot_widget_zones_hit_their_widgets() {
    let Some(mut h) = Harness::with_original_data("touch-menus") else { return };
    select_first_available_block(&mut h);
    let mut factory = GameMenuFactory::new();
    for id in
        [MENU_ID_MAIN, MENU_ID_CONF, MENU_ID_MAP, MENU_ID_BRIEF, MENU_ID_SELECT, MENU_ID_RESEARCH, MENU_ID_LD_SAVE]
    {
        let mut ctx = h.ctx();
        let mut menu = factory.create_custom_menu(&mut ctx, id).unwrap();
        assert!(menu.handle_before_show(&mut ctx), "選單 {id}");
        menu.handle_tick(&mut ctx, 16);
        let snap = snapshot_of_menu(menu.as_ref(), ctx.game, ctx.app.curr_language());
        assert_eq!(snap.screen, screen_of(id));
        let (cw, ch) = (i32::from(snap.canvas.0), i32::from(snap.canvas.1));
        assert!(!snap.zones.is_empty(), "選單 {id} 沒有可點區");
        for z in &snap.zones {
            let r = z.rect;
            let inside = r.x >= 0 && r.y >= 0 && r.x + r.w <= cw && r.y + r.h <= ch;
            assert!(!r.is_empty() && inside, "選單 {id}：{z:?} 超出畫布");
            if z.id < EXTRA_ZONE_ID_BASE {
                let a = menu.base().action(z.id as i32).expect("元件").action_base();
                for (x, y) in [r.center(), (r.x, r.y), (r.x + r.w - 1, r.y + r.h - 1)] {
                    assert!(a.is_mouse_over(Point2D::new(x, y)), "選單 {id}：{z:?} 的 ({x}, {y}) 不在元件上");
                }
            }
        }
        for hk in &snap.hotkeys {
            if let Some(zid) = hk.zone {
                assert!(snap.zone(zid).is_some(), "選單 {id}：熱鍵 {hk:?} 指向不存在的區域");
            }
            // 熱鍵都會變成快捷鈕，沒有標籤就是一顆空白鈕
            assert!(!hk.label.is_empty(), "選單 {id}：熱鍵 {hk:?} 沒有標籤");
        }
        for z in snap.zones.iter().filter(|z| z.flags.contains(ZoneFlags::PROMOTE)) {
            assert!(z.label.as_deref().is_some_and(|l| !l.is_empty()), "選單 {id}：代點鈕 {z:?} 沒有標籤");
        }
        let promoted = snap.zones.iter().filter(|z| z.flags.contains(ZoneFlags::PROMOTE)).count();
        match id {
            MENU_ID_MAIN => {
                for k in [KeyCode::F1, KeyCode::F2, KeyCode::F3, KeyCode::F4, KeyCode::F5] {
                    let hk = snap.hotkeys.iter().find(|h| h.key == k).unwrap_or_else(|| panic!("主選單缺 {k:?}"));
                    assert!(hk.zone.is_some() && !hk.label.is_empty());
                }
            }
            MENU_ID_MAP => {
                assert!(snap.zones.iter().any(|z| z.kind == ZoneKind::Raw && z.flags.contains(ZoneFlags::NO_SNAP)));
                assert_eq!((snap.hotkeys[0].key, snap.hotkeys[1].key), (KeyCode::Left, KeyCode::Right));
                // 稅率鈕只在我方領地顯示；顯示時熱鍵長按送 Ctrl 版本並可重複
                for hk in snap.hotkeys.iter().filter(|h| h.key == KeyCode::Up || h.key == KeyCode::Down) {
                    assert!(hk.flags.contains(ZoneFlags::CTRL_VARIANT | ZoneFlags::REPEAT));
                }
            }
            MENU_ID_BRIEF => {
                assert!(snap.zone_of_kind(ZoneKind::PageText).is_some());
                assert_eq!(snap.zones.iter().filter(|z| z.flags.contains(ZoneFlags::REPEAT)).count(), 4);
                assert_eq!(promoted, 2, "情報與增強");
            }
            MENU_ID_SELECT => {
                for n in 0..4 {
                    let z = snap.zone_of_kind(ZoneKind::AgentSlot(n)).unwrap();
                    assert!(z.flags.contains(ZoneFlags::RIGHT_CLICK));
                }
                for i in 0..8 {
                    let z = snap.zone_of_kind(ZoneKind::WeaponCell(i)).unwrap();
                    assert!(z.flags.contains(ZoneFlags::RIGHT_DRAG));
                }
                assert!(promoted >= 5, "研究、隊伍、強化、裝備、全員套用：{promoted}");
                assert_eq!(snap.zones.iter().filter(|z| z.flags.contains(ZoneFlags::OFF_HAND)).count(), 1);
                assert!(snap.zones.iter().any(|z| matches!(z.kind, ZoneKind::List { pitch: 14, .. })));
            }
            MENU_ID_RESEARCH => assert_eq!(promoted, 2, "強化與裝備"),
            MENU_ID_LD_SAVE => {
                assert_eq!(snap.zones.iter().filter(|z| z.kind == ZoneKind::TextField).count(), 10);
                assert_eq!(promoted, 2, "載入與儲存");
            }
            _ => {}
        }
        leave(menu.as_mut(), &mut ctx);
    }
}

/// 輸入對話框的標題（Android 原生對話框顯示）：設定選單的命名面板用面板標題，載入與儲存用儲存鈕的文字。
#[test]
fn touch_text_capture_has_title() {
    let Some(mut h) = Harness::with_original_data("touch-prompt-title") else { return };
    let mut factory = GameMenuFactory::new();

    let mut ctx = h.ctx();
    let mut menu = factory.create_custom_menu(&mut ctx, MENU_ID_CONF).unwrap();
    assert!(menu.handle_before_show(&mut ctx));
    let snap = snapshot_of_menu(menu.as_ref(), ctx.game, ctx.app.curr_language());
    assert!(snap.text_capture.is_none(), "主面板沒有文字焦點");
    let label = ctx.app.get_message("CONF_COM_NAME_BUT");
    let z = snap.zones.iter().find(|z| z.label.as_deref() == Some(label.as_str())).expect("公司名稱鈕");
    let (x, y) = z.rect.center();
    click(menu.as_mut(), &mut ctx, x, y);
    let tc = snapshot_of_menu(menu.as_ref(), ctx.game, ctx.app.curr_language())
        .text_capture
        .expect("命名面板的文字欄位有焦點");
    assert_eq!(tc.title, ctx.app.get_message("CONF_COM_NAME_MSG"));
    assert!(!tc.title.is_empty());
    leave(menu.as_mut(), &mut ctx);

    let mut menu = factory.create_custom_menu(&mut ctx, MENU_ID_LD_SAVE).unwrap();
    assert!(menu.handle_before_show(&mut ctx));
    let snap = snapshot_of_menu(menu.as_ref(), ctx.game, ctx.app.curr_language());
    let z = snap.zones.iter().find(|z| z.kind == ZoneKind::TextField).expect("存檔格");
    let (x, y) = z.rect.center();
    click(menu.as_mut(), &mut ctx, x, y);
    let tc =
        snapshot_of_menu(menu.as_ref(), ctx.game, ctx.app.curr_language()).text_capture.expect("點存檔格後有文字焦點");
    assert_eq!(tc.title, ctx.app.get_message("LS_SAVE_BUT"));
    assert!(!tc.title.is_empty());
    leave(menu.as_mut(), &mut ctx);
}

/// 戰場的觸控快照：面板各區的中心與角落經戰場的點擊判定得到同一格；戰場狀態；
/// 目標框中心經戰場的游標判定抓得到目標。
#[test]
fn touch_snapshot_battle_matches_panel_hit_tests() {
    let Some(mut h) = Harness::with_original_data("touch-battle") else { return };
    select_first_available_block(&mut h);
    install_mission(&mut h);
    // 把第一個非我方行人移到隊長旁邊一格，讓它一定在開場視野裡
    let civilian = {
        let m = h.game.ctrl.mission_mut().unwrap();
        let civ = PedId(m.get_squad().size() as u16);
        let lp = *m.ped(m.get_squad().member(0).unwrap()).base().position();
        m.ped_mut(civ).base_mut().set_position(lp.tx + 1, lp.ty, lp.tz, lp.ox, lp.oy, lp.oz);
        civ
    };
    let mut menu = GameplayMenu::new(&mut h.ctx());
    assert!(menu.handle_before_show(&mut h.ctx()));
    menu.handle_tick(&mut h.ctx(), 16);
    let snap = snapshot_of_menu(&menu, &h.game, h.app.curr_language());
    assert_eq!(snap.screen, ScreenId::Gameplay);

    let sel = AgentSelectorRenderer;
    let ipa_types = [IPAType::Adrenaline, IPAType::Perception, IPAType::Intelligence];
    let map_view = snap.zone_of_kind(ZoneKind::MapView).expect("地圖區").rect;
    for z in &snap.zones {
        let r = z.rect;
        for (x, y) in [r.center(), (r.x, r.y), (r.x + r.w - 1, r.y + r.h - 1)] {
            let ev = sel.has_clicked_on_agent_selector(x, y);
            match z.kind {
                ZoneKind::AgentSlot(n) => {
                    assert_eq!(ev, SelectorEvent::SelectAgent { agent_slot: usize::from(n) }, "{z:?} ({x}, {y})")
                }
                ZoneKind::IpaBar { agent, ipa } => assert!(
                    matches!(ev, SelectorEvent::SelectIpa { agent_slot, ipa_type, .. }
                        if agent_slot == usize::from(agent) && ipa_type == ipa_types[usize::from(ipa)]),
                    "{z:?} ({x}, {y})：{ev:?}"
                ),
                ZoneKind::SelectAll => {
                    assert_eq!(ev, SelectorEvent::None);
                    assert!((42 + 48..42 + 48 + 10).contains(&y));
                }
                ZoneKind::WeaponCell(i) => {
                    assert_eq!(ev, SelectorEvent::None);
                    assert_eq!(((y - 207) / 32) * 4 + x / 32, i32::from(i), "{z:?} ({x}, {y})");
                }
                ZoneKind::Minimap => assert!(x < 128 && y > 271 && ev == SelectorEvent::None),
                ZoneKind::MapView => assert!(x >= 128),
                _ => panic!("戰場不該有 {z:?}"),
            }
        }
    }

    let b = snap.battle.as_ref().expect("戰場狀態");
    let m = mission(&h);
    let alive = (0..4).filter(|&i| m.get_squad().member(i).is_some_and(|p| m.ped(p).shootable().is_alive()));
    assert_eq!(b.alive, alive.fold(0u8, |acc, i| acc | 1 << i));
    assert_eq!(b.selected, 1, "開場只選第 0 格");
    assert!(!b.paused && !b.ended);
    let civ = m.ped(civilian);
    let diag = format!(
        "路人 {civilian:?} 存活 {} 可繪 {}，目標 {:?}",
        civ.shootable().is_alive(),
        civ.base().is_drawable(),
        b.targets
    );
    assert!(b.targets.iter().any(|t| t.kind == TargetKind::Ped), "{diag}");
    let targets = b.targets.clone();
    for t in &targets {
        let r = t.rect;
        assert!(r.x >= map_view.x && r.x + r.w <= map_view.x + map_view.w && r.y >= 0 && r.y + r.h <= map_view.h);
        // 游標移到目標框中心，戰場自己的目標判定要抓到東西
        let (cx, cy) = r.center();
        mouse_motion_event(&mut menu, &mut h.ctx(), Point2D::new(cx, cy), 0);
        let kind = match menu.target() {
            Some(ObjRef::Ped(_)) => Some(TargetKind::Ped),
            Some(ObjRef::Vehicle(_)) => Some(TargetKind::Vehicle),
            Some(ObjRef::Weapon(_)) => Some(TargetKind::Weapon),
            _ => None,
        };
        assert!(kind.is_some(), "{t:?} 的中心沒有抓到目標");
        // 框重疊時，後找到的種類覆蓋先找到的（照 C++）；中心只落在一個框時種類要相同
        if targets.iter().filter(|o| o.rect.contains((cx, cy))).count() == 1 {
            assert_eq!(kind, Some(t.kind), "{t:?}");
        }
    }
}

/// Android 自動存檔（設計文件 8.3 節）：任務中切到背景不寫，任務檢討與世界地圖進入時寫。
#[test]
fn auto_save_skips_missions_and_writes_on_debrief_and_map() {
    use fs_engine::base_app::AppHooks;
    let Some(mut h) = Harness::with_original_data("autosave") else { return };
    select_first_available_block(&mut h);
    let path = h.app.paths.get_auto_save_path();
    let _ = std::fs::remove_file(&path);
    h.game.set_auto_save(true);

    // 任務進行中：任務狀態不在存檔內，不寫
    install_mission(&mut h);
    let Harness { app, game, sys, .. } = &mut h;
    game.on_suspend(app, sys);
    assert!(!path.exists(), "任務中不該寫自動存檔");

    // 任務檢討：結算後寫入，內容與此刻的存檔相同
    h.game.ctrl.mission_mut().unwrap().end_with_status(MissionStatus::Failed);
    let mut ctx = h.ctx();
    let mut menu = DebriefMenu::new(&mut ctx);
    assert!(menu.handle_before_show(&mut ctx));
    let after_debrief = std::fs::read(&path).expect("任務檢討後應有 auto.fsg");
    assert!(ctx.game.ctrl.save_game_to_file(&ctx.app.paths, 9, "自動存檔"));
    assert_eq!(after_debrief, std::fs::read(ctx.app.paths.get_full_path_for_save_slot(9)).unwrap());
    leave(&mut menu, &mut ctx);

    // 世界地圖：進入時重寫
    std::fs::remove_file(&path).unwrap();
    let mut map = crate::menus::map_menu::MapMenu::new(&mut ctx);
    assert!(map.handle_before_show(&mut ctx));
    assert!(path.exists(), "進入世界地圖應寫 auto.fsg");

    // 關閉時，同樣的流程不寫
    ctx.game.set_auto_save(false);
    std::fs::remove_file(&path).unwrap();
    assert!(map.handle_before_show(&mut ctx));
    assert!(!path.exists());
}

/// Android 冷啟動接續（設計文件 8.3 節）：初始化時 auto.fsg 比存檔格新就提供接續，
/// 主選單收到 `RESUME_AUTO_SAVE` 讀入並進世界地圖。
#[test]
fn resume_auto_save_from_main_menu() {
    use crate::menus::main_menu::MainMenu;
    use fs_engine::base_app::AppHooks;
    use fs_engine::system::app_cmd;
    let Some(mut h) = Harness::with_original_data("resume") else { return };
    for slot in 0..10 {
        let _ = std::fs::remove_file(h.app.paths.get_full_path_for_save_slot(slot));
    }
    // 留下一份資金不同的自動存檔
    h.game.set_auto_save(true);
    h.game.ctrl.session_mut().set_money(123_456);
    assert!(h.game.write_auto_save(&h.app.paths));

    // 自動存檔關閉（桌面版）時不提供接續
    h.game.set_auto_save(false);
    let Harness { app, game, res, .. } = &mut h;
    assert!(game.do_initialize(app, res));
    assert!(!h.game.resume_offer());

    h.game.set_auto_save(true);
    let Harness { app, game, res, .. } = &mut h;
    assert!(game.do_initialize(app, res));
    assert!(h.game.resume_offer());
    assert_ne!(h.game.ctrl.session().money(), 123_456, "初始化重設了公司狀態");

    let mut ctx = h.ctx();
    let mut menu = MainMenu::new(&mut ctx);
    assert!(snapshot_of_menu(&menu, ctx.game, ctx.app.curr_language()).resume_offer);
    // 不認得的指令不處理
    menu.handle_app_command(&mut ctx, 99);
    assert_eq!(ctx.nav.next_menu_id(), -1);
    menu.handle_app_command(&mut ctx, app_cmd::RESUME_AUTO_SAVE);
    assert_eq!(ctx.game.ctrl.session().money(), 123_456);
    assert_eq!(ctx.nav.next_menu_id(), MENU_ID_MAP);
    assert!(!ctx.game.resume_offer());
    assert!(!snapshot_of_menu(&menu, ctx.game, ctx.app.curr_language()).resume_offer);
}
