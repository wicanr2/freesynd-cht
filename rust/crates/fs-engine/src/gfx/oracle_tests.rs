// SPDX-License-Identifier: GPL-3.0-or-later
//! 對拍測試：以玩家自備的原版資料跑 Rust 實作，與 C++ 參考版的輸出（`rust/oracle/expected/*.json`）比對雜湊。
//!
//! 原版資料（環境變數 `FSR_SYND_DATA`）或 json 缺少時略過並印出原因，兩者都在時必須全部一致。
//! 格式見 `rust/oracle/README.md`「雜湊格式」。
//! json 放的是雜湊、尺寸與數量，這個檔案也只含雜湊，不含任何原版資料。

use crate::gfx::animation_loader::{AnimationLoader, OriginalFilesAnimationLoader};
use crate::gfx::animation_manager::AnimationManager;
use crate::gfx::logo_manager::LogoManager;
use crate::gfx::palette::{empty_palette, palette_from_6bit, palette_to_rgba_bytes};
use crate::gfx::sprite::Sprite;
use crate::gfx::sprite_manager::SpriteManager;
use crate::gfx::testutil::{oracle_case, sha256_hex};
use crate::gfx::tile_manager::TileManager;
use serde_json::{Map, Value};

type Json = Map<String, Value>;

fn jstr<'a>(json: &'a Json, key: &str) -> &'a str {
    json.get(key).and_then(Value::as_str).unwrap_or_else(|| panic!("json 缺少字串欄位 {key}"))
}

fn jint(json: &Json, key: &str) -> i64 {
    json.get(key).and_then(Value::as_i64).unwrap_or_else(|| panic!("json 缺少整數欄位 {key}"))
}

/// 收集不一致項目，最後一次斷言，讓一次執行就看到所有差異。
#[derive(Default)]
struct Diffs {
    items: Vec<String>,
    checked: usize,
}

impl Diffs {
    fn check(&mut self, what: impl Into<String>, got: &str, want: &str) {
        self.checked += 1;
        if got != want {
            self.items.push(format!("{}：得到 {got}，預期 {want}", what.into()));
        }
    }

    fn finish(self, name: &str) {
        eprintln!("{name}：比對 {} 項，不一致 {} 項", self.checked, self.items.len());
        assert!(
            self.items.is_empty(),
            "{name} 有 {} 項與 C++ 參考版不一致，前 20 項：\n{}",
            self.items.len(),
            self.items.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
        );
    }
}

fn le_i32_bytes(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn oracle_palettes() {
    let Some((paths, json)) = oracle_case("palettes.json") else { return };
    let mut d = Diffs::default();
    for name in ["mselect.pal", "hpal01.dat", "hpal02.dat", "hpal03.dat", "hpal04.dat", "hpal05.dat"] {
        let data = paths.load_original_file(name).unwrap_or_else(|e| panic!("讀不到 {name}：{e}"));
        let pal = palette_from_6bit(&data);
        d.check(name, &sha256_hex(&palette_to_rgba_bytes(&pal)), jstr(&json, name));
    }
    assert_eq!(json.len(), 6, "palettes.json 的項目數");
    d.finish("palettes");
}

/// 一個 sprite 集的對拍：直接解碼與圖集內同位置的區塊都要與 json 相同。
fn check_sprite_set(json_name: &str, tab_file: &str, dat_file: &str, rle: bool, texture_width: usize) {
    let Some((paths, json)) = oracle_case(json_name) else { return };
    let tab = paths.load_original_file(tab_file).unwrap();
    let dat = paths.load_original_file(dat_file).unwrap();
    let count = tab.len() / Sprite::TAB_ENTRY_SIZE;
    assert_eq!(count as i64, jint(&json, "count"), "{json_name} 的 sprite 數");

    let mut sm = SpriteManager::new(rle, texture_width);
    sm.load_sprites(&paths, tab_file, dat_file, &empty_palette()).unwrap();
    assert_eq!(sm.sprite_count() as i64, jint(&json, "count"));
    let atlas = sm.texture().and_then(|t| t.surface_pixels()).expect("圖集沒有 surface");

    let mut d = Diffs::default();
    let mut zero_size = Vec::new();
    for i in 0..count {
        let entry = Sprite::read_tab_entry(&tab, i);
        let sprite = Sprite::from_entry(entry);
        let (w, h) = (entry.width as usize, entry.height as usize);
        let want = jstr(&json, &i.to_string());

        // 直接解碼：每列只取 width 個位元組，不含 stride 補的欄位
        let mut direct = Vec::with_capacity(w * h);
        if let Some(px) = sprite.load_sprite(&dat, &entry, rle) {
            let stride = sprite.stride() as usize;
            for y in 0..h {
                direct.extend_from_slice(&px[y * stride..y * stride + w]);
            }
        }
        d.check(format!("{json_name} #{i} 直接解碼"), &format!("{w}x{h}:{}", sha256_hex(&direct)), want);

        // 圖集內的區塊
        let sp = sm.sprite(i as i32).expect("sprite 編號超出範圍");
        let loc = sp.texture_location();
        let mut region = Vec::with_capacity(w * h);
        if w > 0 && h > 0 {
            for y in 0..h {
                let off = (loc.y as usize + y) * texture_width + loc.x as usize;
                region.extend_from_slice(&atlas[off..off + w]);
            }
        }
        d.check(format!("{json_name} #{i} 圖集"), &format!("{w}x{h}:{}", sha256_hex(&region)), want);
        if w == 0 || h == 0 {
            zero_size.push(i);
        }
    }
    eprintln!("{json_name}：{count} 個 sprite，零尺寸 {zero_size:?}");
    d.finish(json_name);
}

#[test]
fn oracle_sprites_mspr_0() {
    check_sprite_set(
        "sprites-mspr-0.json",
        "mspr-0.tab",
        "mspr-0.dat",
        true,
        SpriteManager::MENU_SPRITES_TEXTURE_WIDTH,
    );
}

#[test]
fn oracle_sprites_mfnt_0() {
    check_sprite_set(
        "sprites-mfnt-0.json",
        "mfnt-0.tab",
        "mfnt-0.dat",
        true,
        SpriteManager::MENU_SPRITES_TEXTURE_WIDTH,
    );
}

#[test]
fn oracle_sprites_hspr_0() {
    check_sprite_set(
        "sprites-hspr-0.json",
        "hspr-0.tab",
        "hspr-0.dat",
        false,
        AnimationManager::ANIM_SPRITES_TEXTURE_WIDTH,
    );
}

#[test]
fn oracle_tiles() {
    let Some((paths, json)) = oracle_case("tiles.json") else { return };
    let mut tm = TileManager::new();
    tm.load_tiles(&paths).unwrap();
    let tex = tm.texture().expect("沒有 tileset 貼圖");
    let atlas = tex.surface_pixels().expect("tileset 沒有 surface");
    let (tw, th) = (crate::gfx::tile::TILE_WIDTH as usize, crate::gfx::tile::TILE_HEIGHT as usize);
    assert_eq!((tex.width(), tex.height()), (1024, 768));
    assert_eq!(jint(&json, "count"), 256);

    let mut d = Diffs::default();
    let mut not_alpha = String::new();
    for id in 0..256usize {
        let tile = tm.get_tile(id as u8).expect("tile 不存在");
        let (col, row) = (id % 16, id / 16);
        let mut region = Vec::with_capacity(tw * th);
        for y in 0..th {
            let off = (row * th + y) * 1024 + col * tw;
            region.extend_from_slice(&atlas[off..off + tw]);
        }
        d.check(
            format!("tile #{id}"),
            &format!("{}:{}", tile.type_().value(), sha256_hex(&region)),
            jstr(&json, &id.to_string()),
        );
        not_alpha.push(if tile.not_transparent() { '1' } else { '0' });
    }
    d.check("not_alpha", &not_alpha, jstr(&json, "not_alpha"));
    d.finish("tiles");
}

#[test]
fn oracle_animations() {
    let Some((paths, json)) = oracle_case("animations.json") else { return };
    let mut m = AnimationManager::new();
    OriginalFilesAnimationLoader.load_animations(&paths, &mut m).unwrap();
    assert!(m.check_tables().is_ok());

    let mut d = Diffs::default();
    d.check("anims", &m.get_num_anims().to_string(), &jint(&json, "anims").to_string());
    d.check("frames", &m.frames().len().to_string(), &jint(&json, "frames").to_string());
    d.check("elements", &m.elements().len().to_string(), &jint(&json, "elements").to_string());

    let anims: Vec<i32> = m.first_frame_per_anim().iter().map(|&v| v as i32).collect();
    let frames: Vec<i32> = m
        .frames()
        .iter()
        .flat_map(|f| [f.first_element as i32, f.width, f.height, f.flags, f.next_frame as i32])
        .collect();
    let elements: Vec<i32> = m
        .elements()
        .iter()
        .flat_map(|e| [e.sprite, e.off_x, e.off_y, e.flipped as i32, e.next_element as i32])
        .collect();
    let (a, f, e) = (le_i32_bytes(&anims), le_i32_bytes(&frames), le_i32_bytes(&elements));
    d.check("table_anims", &sha256_hex(&a), jstr(&json, "table_anims"));
    d.check("table_frames", &sha256_hex(&f), jstr(&json, "table_frames"));
    d.check("table_elements", &sha256_hex(&e), jstr(&json, "table_elements"));
    let all: Vec<u8> = [a, f, e].concat();
    d.check("tables", &sha256_hex(&all), jstr(&json, "tables"));
    d.finish("animations");
}

#[test]
fn oracle_animations_via_check_load_is_ok() {
    // 遊戲實際呼叫的順序：載入器填表，再由 check_load_is_ok 讀 hspr-0 並檢查表格一致。
    let Some((paths, json)) = oracle_case("animations.json") else { return };
    let mut m = AnimationManager::new();
    OriginalFilesAnimationLoader.load_animations(&paths, &mut m).unwrap();
    m.check_load_is_ok(&paths).unwrap();
    assert_eq!(m.get_num_anims() as i64, jint(&json, "anims"));
    assert_eq!(m.frames().len() as i64, jint(&json, "frames"));
    assert_eq!(m.elements().len() as i64, jint(&json, "elements"));
    assert_eq!(m.sprites_manager().sprite_count(), 1802);
}

#[test]
fn oracle_logos() {
    let Some((paths, json)) = oracle_case("logos.json") else { return };
    let mut lm = LogoManager::new();
    lm.load_logos(&paths, &empty_palette()).unwrap();
    let tex = lm.texture().expect("沒有 logo 貼圖");
    let atlas = tex.surface_pixels().expect("logo 貼圖沒有 surface");
    assert_eq!((tex.width(), tex.height()), (1024, 64));
    assert_eq!(lm.num_logos() as i64, jint(&json, "count"));

    let mut d = Diffs::default();
    for i in 0..lm.num_logos() as usize {
        let (col, row) = (i % 32, i / 32);
        let mut region = Vec::with_capacity(32 * 32);
        for y in 0..32 {
            let off = (row * 32 + y) * 1024 + col * 32;
            region.extend_from_slice(&atlas[off..off + 32]);
        }
        d.check(format!("logo #{i}"), &sha256_hex(&region), jstr(&json, &i.to_string()));
    }
    d.finish("logos");
}
