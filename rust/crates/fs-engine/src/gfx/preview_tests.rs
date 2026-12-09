// SPDX-License-Identifier: GPL-3.0-or-later
//! 目視檢查用：把主選單的 sprite 集、各種字型與 CJK 字形畫成 PNG。
//!
//! 預設不執行（`#[ignore]`）。需要原版資料（`FSR_SYND_DATA`）與輸出資料夾（`FSR_GFX_PREVIEW_DIR`）：
//!
//! ```text
//! FSR_GFX_PREVIEW_DIR=/輸出/資料夾 cargo test -p fs-engine --lib preview -- --ignored
//! ```
//!
//! 輸出的 PNG 含原版圖像，只放在暫存資料夾，不進 repo。

use crate::common::{Color, Point2D};
use crate::gfx::canvas::Canvas;
use crate::gfx::font_manager::{FontManager, FontSize};
use crate::gfx::palette::palette_from_6bit;
use crate::gfx::sprite_manager::SpriteManager;
use crate::gfx::testutil::{freesynd_paths, original_paths};
use std::path::PathBuf;

fn out_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("FSR_GFX_PREVIEW_DIR")?);
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

#[test]
#[ignore = "目視檢查：需要 FSR_SYND_DATA 與 FSR_GFX_PREVIEW_DIR"]
fn render_menu_sprites_and_cjk_to_png() {
    let (Some(paths), Some(out)) = (original_paths(), out_dir()) else {
        eprintln!("略過：沒有設定 FSR_SYND_DATA 或 FSR_GFX_PREVIEW_DIR");
        return;
    };
    let fs_paths = freesynd_paths();
    let pal = palette_from_6bit(&paths.load_original_file("mselect.pal").unwrap());

    let mut menu = SpriteManager::new(true, SpriteManager::MENU_SPRITES_TEXTURE_WIDTH);
    menu.load_sprites(&paths, "mspr-0.tab", "mspr-0.dat", &pal).unwrap();
    let bg = Color::rgb(40, 40, 64);

    // 1. 選單 sprite 集前段（字型之前的按鈕、箭頭、選取框）。由左到右、由上到下排列。
    let mut sheet = Canvas::new(640, 520);
    sheet.clear(bg);
    let (mut x, mut y, mut row_h) = (4, 4, 0);
    let mut drawn = 0;
    for id in 0..254 {
        let Some(sp) = menu.sprite(id) else { continue };
        let (w, h) = (sp.width(), sp.height());
        if w == 0 || h == 0 {
            continue;
        }
        if x + w + 4 > 640 {
            x = 4;
            y += row_h + 4;
            row_h = 0;
        }
        if y + h > 520 {
            break;
        }
        menu.draw_sprite(&mut sheet, id, x, y, false, false);
        x += w + 4;
        row_h = row_h.max(h);
        drawn += 1;
    }
    eprintln!("選單 sprite：畫了 {drawn} 個");
    sheet.save_png(&out.join("menu-sprites.png")).unwrap();

    // 2. 字型：四種大小的亮暗兩組，以及載入 CJK 字型包後的中文。
    let mut fm = FontManager::new();
    fm.load_fonts(&paths, &menu, &pal, true).unwrap();
    assert!(fm.load_cjk_font(
        fs_paths.get_freesynd_data_full_path("fonts/chinese-16.fnt"),
        fs_paths.get_freesynd_data_full_path("fonts/chinese-12.fnt"),
        &pal
    ));

    // 範例文字中字型包沒有收錄的字，畫出來會是空白。
    for (size, label) in [(FontSize::Size3, "16px"), (FontSize::Size1, "12px")] {
        let font = fm.menu_font(size).unwrap();
        let missing: String = "極道梟雄任務簡報：中文化測試變灰的按鈕雙倍遊戲暫停片頭字幕版本研究武器探員購買裝備"
            .chars()
            .filter(|ch| !font.is_printable(*ch as u32))
            .collect();
        eprintln!("{label} 字型包缺字：{missing}");
    }

    let mut c = Canvas::new(640, 440);
    c.clear(bg);
    let mut y = 6;
    for (size, label) in [
        (FontSize::Size4, "SIZE 4"),
        (FontSize::Size3, "SIZE 3"),
        (FontSize::Size2, "SIZE 2"),
        (FontSize::Size1, "SIZE 1"),
    ] {
        let h = fm.menu_font(size).unwrap().text_height(false);
        fm.draw_menu_text(
            &mut c,
            &menu,
            size,
            6,
            y,
            &format!("{label} DARK: SYNDICATE 0123456789 (A-Z) -.,:/"),
            false,
            false,
        );
        y += h + 4;
        fm.draw_menu_text(
            &mut c,
            &menu,
            size,
            6,
            y,
            &format!("{label} LIGHT: MISSION BRIEFING 1-9 -.,:/"),
            true,
            false,
        );
        y += h + 4;
        fm.draw_menu_text(&mut c, &menu, size, 6, y, "極道梟雄 任務簡報：中文化測試 ABC 123", false, false);
        y += fm.menu_font(size).unwrap().text_height(false).max(16) + 8;
    }
    // 變灰的按鈕標籤與雙倍大小
    fm.draw_menu_text_tinted(
        &mut c,
        &mut menu,
        FontSize::Size2,
        6,
        y,
        "GREYED LABEL 變灰的按鈕",
        Color::rgb(104, 124, 104),
        false,
    );
    y += 24;
    fm.draw_menu_text(&mut c, &menu, FontSize::Size1, 6, y, "x2 DOUBLE 雙倍", true, true);
    y += 40;
    // 戰場字型與 intro 字型
    fm.draw_game_text(&mut c, 6, y, "GAME FONT: PAUSED 遊戲暫停 12345", Color::rgb(255, 255, 0));
    y += 24;
    fm.draw_intro_text(&mut c, 6, y, "INTRO FONT: HELLO 片頭字幕", true);
    c.save_png(&out.join("menu-fonts.png")).unwrap();

    // 3. CJK 字形：16 像素與 12 像素各一排，放大 2 倍方便檢查筆畫。
    let mut g = Canvas::new(640, 220);
    g.clear(bg);
    let text = "極道梟雄中文化版本任務簡報研究武器探員購買裝備";
    fm.draw_menu_text(&mut g, &menu, FontSize::Size3, 6, 6, text, false, true);
    fm.draw_menu_text(&mut g, &menu, FontSize::Size1, 6, 80, text, false, true);
    fm.draw_menu_text(&mut g, &menu, FontSize::Size3, 6, 130, text, false, false);
    fm.draw_menu_text(&mut g, &menu, FontSize::Size1, 6, 160, text, false, false);
    g.save_png(&out.join("cjk-glyphs.png")).unwrap();

    // 4. 圖集本身：16 像素 CJK 圖集左上角，確認打包沒有重疊。
    let atlas = fm.cjk_atlas(crate::gfx::font::CjkAtlasId::Px16).unwrap();
    let mut a = Canvas::new(512, 256);
    a.clear(bg);
    atlas.draw_texture(&mut a, Point2D::new(0, 0), Point2D::new(0, 0), 512, 256);
    a.save_png(&out.join("cjk-atlas-16.png")).unwrap();
    eprintln!("PNG 已寫入 {}", out.display());
}
