// SPDX-License-Identifier: GPL-3.0-or-later
//! 覆蓋層繪製：把 `fs_touch::OverlayFrame` 以 CPU 畫成視窗大小的 RGBA 影像，由 presenter 以 alpha 混合疊在畫布上。
//!
//! C++ 版沒有觸控層，本模組沒有對應的 C++ 來源檔。元件位置全由翻譯層決定（設計文件 4.3 節），這裡只決定畫法：
//!
//! | 項目 | 畫法 |
//! |---|---|
//! | 元件 | 實心矩形或圓加 2 dp 外框；按下變亮，亮起用琥珀色（開火鈕用紅色），不可用時變暗。標籤置中 |
//! | 落點標記 | 半徑 14 dp 的圓環，接續指令在右上角標序號 |
//! | 準星 | 紅色圓環加十字 |
//! | 清單放大鏡 | 反白那一行的畫布影像放大到約 48 dp 高，畫在手指上方 |
//! | 放大面板 | 半透明底，項目有畫布來源時放大顯示畫布影像（設計文件 6.2 節），否則畫成按鈕 |
//! | 系統選單 | 全畫面壓暗，置中的選單框，確認頁有標題 |
//!
//! 標籤用遊戲語言的 CJK 點陣字型（`Lang::cjk_font_files`：繁中 `fonts/chinese-16.fnt`、`chinese-12.fnt`，日文、簡中
//! 各有一組，都含 ASCII；西文語言用繁中那組）。覆蓋層文字與符號 ☰ ✎ 都收在各語言的字型檔裡，由 fs-game 的
//! `every_language_has_glyphs_for_its_text` 測試把關；標籤放得進元件由本模組的 `overlay_labels_fit_their_boxes`
//! 測試把關。字高約 16 dp：字形以整數倍放大，倍率取 dp 比例四捨五入，
//! 放不下就降倍率，最後改用 12 像素字型。字型檔沒有的字畫空心方框。ASCII 字形在格子裡不靠左，排列時去掉左右空白，
//! 字間留 2 像素（12 像素字型 1 像素），英文標籤（西文語言版）才不會字距過寬。

use std::collections::{HashMap, HashSet};

use fs_engine::gfx::canvas::Canvas;
use fs_engine::gfx::font_manager::CjkPack;
use fs_touch::{
    MarkerColor, OverlayFrame, OverlayMode, PxRect, Rect as CanvasRect, Shape, SystemMenuView, Viewport, Widget,
    WidgetKind,
};

use crate::viewport::Rect;

/// RGBA8 影像，未預乘 alpha。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayImage {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

type Rgba = [u8; 4];

const WHITE: Rgba = [240, 240, 240, 255];
const TEXT_DIM: Rgba = [130, 130, 136, 255];
const FACE: Rgba = [46, 48, 58, 255];
const FACE_PRESSED: Rgba = [100, 104, 122, 255];
const FACE_LIT: Rgba = [176, 118, 28, 255];
const FACE_FIRE: Rgba = [176, 36, 36, 255];
const FACE_DISABLED: Rgba = [30, 30, 34, 255];
const BORDER: Rgba = [150, 152, 164, 255];
const BORDER_LIT: Rgba = [250, 200, 80, 255];
const GREEN: Rgba = [60, 220, 90, 255];
const YELLOW: Rgba = [250, 214, 40, 255];
const RED: Rgba = [240, 50, 40, 255];

fn with_alpha(c: Rgba, a: f32) -> Rgba {
    [c[0], c[1], c[2], (c[3] as f32 * a.clamp(0.0, 1.0)).round() as u8]
}

impl OverlayImage {
    pub fn new(w: u32, h: u32) -> OverlayImage {
        let (w, h) = (w.max(1), h.max(1));
        OverlayImage { w, h, px: vec![0; (w * h * 4) as usize] }
    }

    pub fn clear(&mut self) {
        self.px.fill(0);
    }

    /// 像素值（測試用）。
    pub fn get(&self, x: u32, y: u32) -> Rgba {
        let i = ((y * self.w + x) * 4) as usize;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }

    /// 以 over 運算子把 `c` 疊在 (x, y)。
    fn blend(&mut self, x: i32, y: i32, c: Rgba) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || c[3] == 0 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let d = &mut self.px[i..i + 4];
        if c[3] == 255 || d[3] == 0 {
            d.copy_from_slice(&c);
            return;
        }
        let sa = c[3] as u32;
        let da = d[3] as u32 * (255 - sa) / 255;
        let oa = sa + da;
        for k in 0..3 {
            d[k] = ((c[k] as u32 * sa + d[k] as u32 * da) / oa) as u8;
        }
        d[3] = oa as u8;
    }

    /// 填 `[x0, x1) × [y0, y1)`，端點四捨五入。
    fn fill(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, c: Rgba) {
        let (x0, x1) = (x0.round().max(0.0) as i32, x1.round().min(self.w as f64) as i32);
        let (y0, y1) = (y0.round().max(0.0) as i32, y1.round().min(self.h as f64) as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, c);
            }
        }
    }

    fn fill_rect(&mut self, r: &PxRect, c: Rgba) {
        self.fill(r.x, r.y, r.right(), r.bottom(), c);
    }

    fn stroke_rect(&mut self, r: &PxRect, t: f64, c: Rgba) {
        let t = t.max(1.0);
        self.fill(r.x, r.y, r.right(), r.y + t, c);
        self.fill(r.x, r.bottom() - t, r.right(), r.bottom(), c);
        self.fill(r.x, r.y + t, r.x + t, r.bottom() - t, c);
        self.fill(r.right() - t, r.y + t, r.right(), r.bottom() - t, c);
    }

    /// 圓環：與圓心距離在 `[r_in, r_out)` 的像素。`r_in` 為 0 時是實心圓。
    fn ring(&mut self, cx: f64, cy: f64, r_out: f64, r_in: f64, c: Rgba) {
        let x0 = (cx - r_out).floor() as i32;
        let x1 = (cx + r_out).ceil() as i32;
        let y0 = (cy - r_out).floor() as i32;
        let y1 = (cy + r_out).ceil() as i32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f64 + 0.5 - cx;
                let dy = y as f64 + 0.5 - cy;
                let d2 = dx * dx + dy * dy;
                if d2 < r_out * r_out && d2 >= r_in * r_in {
                    self.blend(x, y, c);
                }
            }
        }
    }

    /// 把畫布 `src` 區域以最近鄰放大到 `dst`（不透明）。
    fn blit_canvas(&mut self, canvas: &Canvas, src: CanvasRect, dst: &PxRect) {
        let cw = canvas.width();
        let ch = canvas.height();
        if src.is_empty() || dst.w < 1.0 || dst.h < 1.0 {
            return;
        }
        let bytes = canvas.as_rgba_bytes();
        let x0 = dst.x.round() as i32;
        let y0 = dst.y.round() as i32;
        let x1 = dst.right().round() as i32;
        let y1 = dst.bottom().round() as i32;
        for y in y0.max(0)..y1.min(self.h as i32) {
            let sy = src.y + (((y - y0) as f64 + 0.5) * src.h as f64 / (y1 - y0) as f64) as i32;
            for x in x0.max(0)..x1.min(self.w as i32) {
                let sx = src.x + (((x - x0) as f64 + 0.5) * src.w as f64 / (x1 - x0) as f64) as i32;
                if sx < 0 || sy < 0 || sx >= cw || sy >= ch {
                    self.blend(x, y, [0, 0, 0, 255]);
                    continue;
                }
                let i = ((sy * cw + sx) * 4) as usize;
                self.blend(x, y, [bytes[i], bytes[i + 1], bytes[i + 2], 255]);
            }
        }
    }
}

/// 一種大小的字形包。
#[derive(Debug, Clone)]
struct GlyphPack {
    size: i32,
    index: HashMap<u32, usize>,
    /// 每個字形 `size × size` 個布林值。
    bits: Vec<Vec<bool>>,
    /// 每個字形的前進寬度（像素，未放大）。
    advance: Vec<i32>,
    /// 每個字形畫的時候往左移的像素（未放大）。ASCII 字形在格子裡不靠左，畫時去掉左側空白。
    left: Vec<i32>,
}

impl GlyphPack {
    fn from_pack(p: CjkPack) -> GlyphPack {
        let size = p.glyph_size;
        let mut index = HashMap::new();
        let mut bits = Vec::with_capacity(p.pixels.len());
        let mut advance = Vec::with_capacity(p.pixels.len());
        let mut left = Vec::with_capacity(p.pixels.len());
        for (i, (cp, pix)) in p.codepoints.iter().zip(p.pixels).enumerate() {
            index.insert(*cp, i);
            let b: Vec<bool> = pix.iter().map(|&v| v == 252).collect();
            let used = |x: i32| (0..size).any(|y| b[(y * size + x) as usize]);
            let (l, adv) = if *cp < 0x80 {
                // ASCII 以字形實際寬度排列：去掉左右空白，字間留 size / 8（至少 1）像素；空白取四分之一字寬
                match ((0..size).find(|&x| used(x)), (0..size).rev().find(|&x| used(x))) {
                    (Some(l), Some(r)) => (l, r - l + 1 + (size / 8).max(1)),
                    _ => (0, size / 4),
                }
            } else {
                (0, size)
            };
            bits.push(b);
            advance.push(adv);
            left.push(l);
        }
        GlyphPack { size, index, bits, advance, left }
    }

    fn advance_of(&self, ch: char) -> i32 {
        self.index.get(&(ch as u32)).map(|&i| self.advance[i]).unwrap_or(self.size)
    }

    fn measure(&self, text: &str, scale: i32) -> i32 {
        text.chars().map(|c| self.advance_of(c)).sum::<i32>() * scale
    }
}

/// 覆蓋層標籤字型。
#[derive(Debug, Clone)]
pub struct OverlayFont {
    /// 依字形大小由大到小：16、12。
    packs: Vec<GlyphPack>,
}

impl OverlayFont {
    /// 解析 `.fnt`。兩個都解析失敗時回傳 `None`（覆蓋層照畫，只是沒有標籤）。
    pub fn from_bytes(font16: Option<&[u8]>, font12: Option<&[u8]>) -> Option<OverlayFont> {
        let mut packs: Vec<GlyphPack> =
            [font16, font12].into_iter().flatten().filter_map(CjkPack::parse).map(GlyphPack::from_pack).collect();
        packs.sort_by_key(|p| -p.size);
        (!packs.is_empty()).then_some(OverlayFont { packs })
    }

    /// 最大字形包的碼位，給翻譯層過濾輸入結果用：遊戲與覆蓋層用同一份字型檔，畫得出的字相同。
    pub fn charset(&self) -> HashSet<u32> {
        self.packs[0].index.keys().copied().collect()
    }

    /// 覆蓋層畫得出這個字。
    pub fn has(&self, ch: char) -> bool {
        self.packs[0].index.contains_key(&(ch as u32))
    }

    /// 選字形包與倍率：最大倍率 `max_scale` 起往下試，寬高都放得下就用；都放不下用最小的字形包、倍率 1。
    fn fit(&self, text: &str, max_w: f64, max_h: f64, max_scale: i32) -> (usize, i32) {
        for (pi, p) in self.packs.iter().enumerate() {
            let top = if pi == 0 { max_scale.max(1) } else { 1 };
            for s in (1..=top).rev() {
                if (p.measure(text, s) as f64) <= max_w && ((p.size * s) as f64) <= max_h {
                    return (pi, s);
                }
            }
        }
        (self.packs.len() - 1, 1)
    }

    /// 畫一行字（或在空白處折成兩行，見 [`Self::layout`]），置中於 `r` 扣掉留白（[`label_area`]）的範圍。
    fn draw_centered(&self, img: &mut OverlayImage, text: &str, r: &PxRect, max_scale: i32, c: Rgba) {
        if text.is_empty() {
            return;
        }
        let (max_w, max_h) = label_area(r);
        let (lines, pi, s) = self.layout(text, max_w, max_h, max_scale);
        let p = &self.packs[pi];
        let lh = p.size * s;
        let mut y = (r.center().1 - (lh * lines.len() as i32) as f64 / 2.0).round() as i32;
        for line in lines {
            let w = p.measure(line, s) as f64;
            let x = (r.center().0 - w / 2.0).round() as i32;
            self.draw(img, line, x, y, pi, s, c);
            y += lh;
        }
    }

    /// 排一行或在一個空白處或全形斜線之後折成兩行，取字比較大的排法（字高為字形大小乘倍率，同高取一行）。
    /// 兩行時挑較長那行最短的折點。中日文標籤沒有空白，太長時在語言檔用全形斜線留折點。回傳各行、字形包與倍率。
    fn layout<'t>(&self, text: &'t str, max_w: f64, max_h: f64, max_scale: i32) -> (Vec<&'t str>, usize, i32) {
        let (pi, s) = self.fit(text, max_w, max_h, max_scale);
        let one_h = self.packs[pi].size * s;
        let one_fits = (self.packs[pi].measure(text, s) as f64) <= max_w;
        let p0 = &self.packs[0];
        let split = text
            .match_indices([' ', '／'])
            .map(|(i, m)| (if m == " " { &text[..i] } else { &text[..i + m.len()] }, &text[i + m.len()..]))
            .min_by_key(|(a, b)| p0.measure(a, 1).max(p0.measure(b, 1)));
        if let Some((a, b)) = split {
            for (pj, p) in self.packs.iter().enumerate() {
                let top = if pj == 0 { max_scale.max(1) } else { 1 };
                for s2 in (1..=top).rev() {
                    let w = p.measure(a, s2).max(p.measure(b, s2)) as f64;
                    if w <= max_w && ((2 * p.size * s2) as f64) <= max_h {
                        if p.size * s2 > one_h || !one_fits {
                            return (vec![a, b], pj, s2);
                        }
                        return (vec![text], pi, s);
                    }
                }
            }
        }
        (vec![text], pi, s)
    }

    /// [`Self::draw_centered`] 在 `r` 排出的字不超出扣掉留白的範圍。
    #[cfg(test)]
    fn fits(&self, text: &str, r: &PxRect, max_scale: i32) -> bool {
        let (max_w, max_h) = label_area(r);
        let (lines, pi, s) = self.layout(text, max_w, max_h, max_scale);
        let p = &self.packs[pi];
        lines.iter().all(|l| (p.measure(l, s) as f64) <= max_w) && ((p.size * s) as f64) * lines.len() as f64 <= max_h
    }

    fn draw(&self, img: &mut OverlayImage, text: &str, x: i32, y: i32, pi: usize, s: i32, c: Rgba) {
        let p = &self.packs[pi];
        let mut pen = x;
        for ch in text.chars() {
            match p.index.get(&(ch as u32)) {
                Some(&gi) => {
                    let b = &p.bits[gi];
                    let x0 = pen - p.left[gi] * s;
                    for gy in 0..p.size {
                        for gx in 0..p.size {
                            if b[(gy * p.size + gx) as usize] {
                                for dy in 0..s {
                                    for dx in 0..s {
                                        img.blend(x0 + gx * s + dx, y + gy * s + dy, c);
                                    }
                                }
                            }
                        }
                    }
                }
                None => draw_missing(img, pen, y, p.size * s, c),
            }
            pen += p.advance_of(ch) * s;
        }
    }
}

/// 標籤字形的最大放大倍率：dp 比例四捨五入，至少 1。
fn label_max_scale(vp: &Viewport) -> i32 {
    (vp.dp_scale.round() as i32).max(1)
}

/// 標籤在矩形 `r` 裡可用的寬與高：四周各留 `r.h` 的一成，至少 2 像素。
fn label_area(r: &PxRect) -> (f64, f64) {
    let pad = (r.h * 0.1).max(2.0);
    (r.w - 2.0 * pad, r.h - 2.0 * pad)
}

/// 系統選單確認頁的標題區：選單框上緣到第一個項目，至少 24 dp 高。
fn title_rect(sm: &SystemMenuView, vp: &Viewport) -> PxRect {
    let top = sm.items.iter().map(|i| i.rect.y).fold(sm.rect.bottom(), f64::min);
    PxRect::new(sm.rect.x, sm.rect.y, sm.rect.w, (top - sm.rect.y).max(vp.dp_to_px(24.0)))
}

/// 字集缺字的替代標記，畫在 `size × size` 的格子裡。
fn draw_missing(img: &mut OverlayImage, x: i32, y: i32, size: i32, c: Rgba) {
    let (x, y, sz) = (x as f64, y as f64, size as f64);
    img.stroke_rect(&PxRect::new(x + sz * 0.15, y + sz * 0.1, sz * 0.7, sz * 0.8), (sz / 16.0).max(1.0), c);
}

/// 覆蓋層繪製器：保留上一幀的 `OverlayFrame`，內容沒變就不重畫、不重新上傳。
#[derive(Debug)]
pub struct OverlayPainter {
    font: Option<OverlayFont>,
    pub image: OverlayImage,
    last: Option<OverlayFrame>,
}

impl OverlayPainter {
    pub fn new(font: Option<OverlayFont>) -> OverlayPainter {
        OverlayPainter { font, image: OverlayImage::new(1, 1), last: None }
    }

    pub fn font(&self) -> Option<&OverlayFont> {
        self.font.as_ref()
    }

    /// 依本幀狀態更新影像，回傳是否重畫（需要重新上傳）。放大鏡與放大面板取自畫布即時影像，有它們時每幀重畫。
    pub fn update(&mut self, frame: &OverlayFrame, vp: &Viewport, canvas: &Canvas) -> bool {
        let (w, h) = (vp.window.0.max(1), vp.window.1.max(1));
        let live =
            frame.magnifier.is_some() || frame.panel.as_ref().is_some_and(|p| p.items.iter().any(|i| i.src.is_some()));
        let size_changed = self.image.w != w || self.image.h != h;
        if !size_changed && !live && self.last.as_ref() == Some(frame) {
            return false;
        }
        if size_changed {
            self.image = OverlayImage::new(w, h);
        }
        paint(&mut self.image, frame, vp, canvas, self.font.as_ref());
        self.last = Some(frame.clone());
        true
    }
}

/// 把整個覆蓋層畫進 `img`（先清成透明）。
pub fn paint(img: &mut OverlayImage, f: &OverlayFrame, vp: &Viewport, canvas: &Canvas, font: Option<&OverlayFont>) {
    img.clear();
    if f.mode == OverlayMode::Suspended {
        return;
    }
    let d = |dp: f64| vp.dp_to_px(dp);
    let max_scale = label_max_scale(vp);

    for m in &f.markers {
        let c = match m.color {
            MarkerColor::Green => GREEN,
            MarkerColor::Yellow => YELLOW,
            MarkerColor::Red => RED,
        };
        img.ring(m.at.0, m.at.1, d(14.0), d(11.0), c);
        if let (Some(n), Some(font)) = (m.seq, font) {
            let r = PxRect::new(m.at.0 + d(10.0), m.at.1 - d(30.0), d(24.0), d(20.0));
            font.draw_centered(img, &n.to_string(), &r, max_scale, c);
        }
    }
    if let Some((x, y)) = f.crosshair {
        img.ring(x, y, d(16.0), d(13.0), RED);
        let t = d(1.5);
        img.fill(x - d(24.0), y - t, x - d(6.0), y + t, RED);
        img.fill(x + d(6.0), y - t, x + d(24.0), y + t, RED);
        img.fill(x - t, y - d(24.0), x + t, y - d(6.0), RED);
        img.fill(x - t, y + d(6.0), x + t, y + d(24.0), RED);
    }

    for w in &f.widgets {
        draw_widget(img, w, vp, font, max_scale);
    }

    if let Some(m) = &f.magnifier {
        let k = (d(48.0) / m.src.h.max(1) as f64).max(2.0);
        let (w, h) = (m.src.w as f64 * k, m.src.h as f64 * k);
        let x = (m.finger.0 - w / 2.0).clamp(0.0, (vp.window.0 as f64 - w).max(0.0));
        let y = (m.finger.1 - d(40.0) - h).max(0.0);
        let r = PxRect::new(x, y, w, h);
        img.blit_canvas(canvas, m.src, &r);
        img.stroke_rect(&r, d(2.0), BORDER_LIT);
    }

    if let Some(p) = &f.panel {
        img.fill_rect(&p.rect, [16, 16, 20, 235]);
        img.stroke_rect(&p.rect, d(2.0), BORDER);
        for it in &p.items {
            match it.src {
                Some(src) => {
                    // 保持比例，置中放進項目矩形
                    let k = (it.rect.w / src.w.max(1) as f64).min(it.rect.h / src.h.max(1) as f64);
                    let (w, h) = (src.w as f64 * k, src.h as f64 * k);
                    let r = PxRect::new(it.rect.center().0 - w / 2.0, it.rect.center().1 - h / 2.0, w, h);
                    img.fill_rect(&it.rect, [0, 0, 0, 255]);
                    img.blit_canvas(canvas, src, &r);
                }
                None => {
                    img.fill_rect(&it.rect, if it.lit { FACE_LIT } else { FACE });
                    if let Some(font) = font {
                        font.draw_centered(img, &it.label, &it.rect, max_scale, WHITE);
                    }
                }
            }
            img.stroke_rect(&it.rect, d(2.0), if it.lit { BORDER_LIT } else { BORDER });
        }
    }

    if let Some(sm) = &f.system_menu {
        img.fill(0.0, 0.0, vp.window.0 as f64, vp.window.1 as f64, [0, 0, 0, 150]);
        img.fill_rect(&sm.rect, [24, 24, 30, 245]);
        img.stroke_rect(&sm.rect, d(2.0), BORDER);
        if let (Some(t), Some(font)) = (&sm.title, font) {
            font.draw_centered(img, t, &title_rect(sm, vp), max_scale, WHITE);
        }
        for it in &sm.items {
            img.fill_rect(&it.rect, FACE);
            img.stroke_rect(&it.rect, d(2.0), BORDER);
            if let Some(font) = font {
                font.draw_centered(img, &it.label, &it.rect, max_scale, WHITE);
            }
        }
    }
}

fn draw_widget(img: &mut OverlayImage, w: &Widget, vp: &Viewport, font: Option<&OverlayFont>, max_scale: i32) {
    let face = if !w.enabled {
        FACE_DISABLED
    } else if w.pressed {
        FACE_PRESSED
    } else if w.lit {
        if w.kind == WidgetKind::Fire { FACE_FIRE } else { FACE_LIT }
    } else {
        FACE
    };
    let border = if w.lit && w.enabled { BORDER_LIT } else { BORDER };
    let a = w.alpha;
    let t = vp.dp_to_px(2.0);
    match w.shape {
        Shape::Rect => {
            img.fill_rect(&w.rect, with_alpha(face, a));
            img.stroke_rect(&w.rect, t, with_alpha(border, a));
        }
        Shape::Circle => {
            let (cx, cy) = w.rect.center();
            let r = w.rect.w.min(w.rect.h) / 2.0;
            img.ring(cx, cy, r, 0.0, with_alpha(face, a));
            img.ring(cx, cy, r, r - t, with_alpha(border, a));
        }
    }
    if let Some(font) = font {
        let c = if w.enabled { WHITE } else { TEXT_DIM };
        font.draw_centered(img, &w.label, &w.rect, max_scale, with_alpha(c, a));
    }
}

/// 合成視窗截圖：黑底，畫布以最近鄰縮放到 `rect`，再疊上覆蓋層。回傳 RGBA8（不透明）。
/// `wdump` 腳本指令用，與 presenter 的 GPU 合成同樣取像素中心。
pub fn composite(window: (u32, u32), canvas: &Canvas, rect: Rect, overlay: Option<&OverlayImage>) -> Vec<u8> {
    let (ww, wh) = (window.0.max(1) as i32, window.1.max(1) as i32);
    let mut out = vec![0u8; (ww * wh * 4) as usize];
    for px in out.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    let (cw, ch) = (canvas.width(), canvas.height());
    let bytes = canvas.as_rgba_bytes();
    if rect.w > 0 && rect.h > 0 {
        for y in rect.y.max(0)..(rect.y + rect.h).min(wh) {
            let sy = (((y - rect.y) as f64 + 0.5) * ch as f64 / rect.h as f64) as i32;
            for x in rect.x.max(0)..(rect.x + rect.w).min(ww) {
                let sx = (((x - rect.x) as f64 + 0.5) * cw as f64 / rect.w as f64) as i32;
                let si = ((sy.min(ch - 1) * cw + sx.min(cw - 1)) * 4) as usize;
                let di = ((y * ww + x) * 4) as usize;
                out[di..di + 3].copy_from_slice(&bytes[si..si + 3]);
            }
        }
    }
    if let Some(o) = overlay
        && o.w as i32 == ww
        && o.h as i32 == wh
    {
        for (d, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(o.px.as_chunks::<4>().0) {
            let a = s[3] as u32;
            if a == 0 {
                continue;
            }
            for k in 0..3 {
                d[k] = ((s[k] as u32 * a + d[k] as u32 * (255 - a)) / 255) as u8;
            }
        }
    }
    out
}

/// 存 RGBA8 影像成 PNG。
pub fn save_rgba_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(std::io::Error::other)?;
    writer.write_image_data(rgba).map_err(std::io::Error::other)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_engine::common::Color;
    use fs_touch::{Insets, ScreenId, TouchSettings, TouchSnapshot, TouchTranslator};

    fn font() -> Option<OverlayFont> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        let a = std::fs::read(dir.join("chinese-16.fnt")).ok()?;
        let b = std::fs::read(dir.join("chinese-12.fnt")).ok()?;
        OverlayFont::from_bytes(Some(&a), Some(&b))
    }

    #[test]
    fn font_covers_ascii_and_reports_missing_labels() {
        let f = font().expect("rust/assets/fonts 應有 CJK 字型");
        assert!(f.has('A') && f.has('9') && f.has('返') && f.has('鎖'));
        // 覆蓋層標籤用到、遊戲文字沒有的字已補進字型檔（rust/tools/fonts/extra-glyphs.txt），兩種大小都有
        let cs = f.charset();
        assert!(f.packs.iter().all(|p| "☰✎音樂棄閉".chars().all(|c| p.index.contains_key(&(c as u32)))));
        assert!("☰✎音樂棄閉返".chars().all(|c| cs.contains(&(c as u32))));
        assert_eq!(cs.len(), f.packs[0].index.len());
        assert!(!f.has('\u{E000}'), "私用區的字不在字型檔");
        let (pi, s) = f.fit("返回", 264.0, 144.0, 3);
        assert_eq!((f.packs[pi].size, s), (16, 3));
        // 放不下時降倍率，再改用 12 像素
        let (pi, s) = f.fit("音效音量 +", 60.0, 40.0, 3);
        assert_eq!(f.packs[pi].size, 12);
        assert_eq!(s, 1);
    }

    /// 英文標籤（覆蓋層在非中文版用英文）：ASCII 字形去掉左右空白排列，字間 2 像素。
    /// 停靠欄寬 88 dp、高 48 dp，扣掉留白後 3 dp/px 可用約 235 × 115 像素，2.625 dp/px（420 dpi）約 206 × 100 像素。
    #[test]
    fn ascii_labels_are_packed_tightly() {
        let f = font().expect("rust/assets/fonts 應有 CJK 字型");
        let p = &f.packs[0];
        for ch in "ABCWabgilmw?+/".chars() {
            let gi = p.index[&(ch as u32)];
            let b = &p.bits[gi];
            let first = (0..p.size).find(|&x| (0..p.size).any(|y| b[(y * p.size + x) as usize])).unwrap();
            assert_eq!(p.left[gi], first, "{ch} 的左側位移");
            assert!(p.advance[gi] < p.size, "{ch} 的前進寬度 {}", p.advance[gi]);
        }
        assert!(p.advance_of('i') < p.advance_of('W'));
        // 一行可用 2 倍，折成兩行可用 3 倍：取字大的
        assert_eq!(f.fit("PREV REGION", 235.0, 115.0, 3).1, 2);
        let (lines, pi, s) = f.layout("PREV REGION", 235.0, 115.0, 3);
        assert_eq!((lines, f.packs[pi].size, s), (vec!["PREV", "REGION"], 16, 3));
        // 一行只能用最小字時，在空白處折成兩行
        assert_eq!(f.fit("CONFIGURE COMPANY", 206.0, 100.0, 3).1, 1);
        let (lines, pi, s) = f.layout("CONFIGURE COMPANY", 206.0, 100.0, 3);
        assert_eq!((lines, f.packs[pi].size, s), (vec!["CONFIGURE", "COMPANY"], 16, 2));
        // 沒有空白、或一行已夠大，不折
        assert_eq!(f.layout("BACK", 206.0, 100.0, 3).0, ["BACK"]);
        assert_eq!(f.layout("IPA 全開", 206.0, 100.0, 3).0, ["IPA 全開"]);
        // 全形斜線之後也能折，斜線留在第一行
        let ja = fs_engine::common::Lang::Japanese.cjk_font_files();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let read = |n: &str| std::fs::read(assets.join(n)).unwrap();
        let f = OverlayFont::from_bytes(Some(&read(ja.0)), Some(&read(ja.1))).unwrap();
        let (lines, pi, s) = f.layout("ロード／セーブ", 206.0, 100.0, 3);
        assert_eq!((lines, f.packs[pi].size, s), (vec!["ロード／", "セーブ"], 16, 3));
    }

    #[test]
    fn blend_over_transparent_and_opaque() {
        let mut img = OverlayImage::new(4, 1);
        img.blend(0, 0, [200, 100, 50, 128]);
        assert_eq!(img.get(0, 0), [200, 100, 50, 128]);
        img.blend(1, 0, [0, 0, 0, 255]);
        img.blend(1, 0, [255, 255, 255, 128]);
        assert_eq!(img.get(1, 0), [128, 128, 128, 255]);
        img.blend(9, 0, [1, 1, 1, 255]);
    }

    #[test]
    fn docked_menu_widgets_are_painted_in_the_bars() {
        let mut t = TouchTranslator::new(TouchSettings::default());
        t.set_viewport((2400, 1080), Insets::default(), 3.0, (640, 480));
        let snap = TouchSnapshot::new(ScreenId::Map, (640, 480));
        t.on_tick(0, &snap, &mut Vec::new());
        let f = t.overlay().clone();
        let back = f.widget(WidgetKind::Back).expect("返回鈕").rect;
        assert!(back.right() <= f.canvas_rect.x + 1e-9, "返回鈕在左側黑邊：{back:?}");
        let mut canvas = Canvas::new(640, 480);
        canvas.clear(Color::rgb(10, 20, 30));
        let mut p = OverlayPainter::new(font());
        assert!(p.update(&f, t.viewport(), &canvas));
        assert!(!p.update(&f, t.viewport(), &canvas), "內容沒變不重畫");
        let (cx, cy) = back.center();
        assert_eq!(p.image.get(back.x as u32 + 10, cy as u32)[3], 255);
        assert_eq!(p.image.get(1200, 540), [0, 0, 0, 0], "畫布區不蓋東西");
        let shot = composite((2400, 1080), &canvas, Rect { x: 480, y: 0, w: 1440, h: 1080 }, Some(&p.image));
        let at = |x: usize, y: usize| &shot[(y * 2400 + x) * 4..(y * 2400 + x) * 4 + 4];
        assert_eq!(at(1200, 540), [10, 20, 30, 255]);
        assert_eq!(at(10, 1000), [0, 0, 0, 255]);
        assert_ne!(at(cx as usize, cy as usize), [0, 0, 0, 255]);
    }

    /// 標籤放不放得進元件的檢查對象：2400 × 1080、2.625 dp/px、左側安全區 96 像素的手機。
    mod fit {
        use std::collections::BTreeSet;
        use std::path::Path;

        use fs_engine::common::{DisplayProfile, Lang};
        use fs_engine::io::keys::KeyCode;
        use fs_touch::{
            BattleSnapshot, HotKey, Insets, OverlayFrame, PanelItemKind, PanelKind, PxRect, Rect, ScreenId, SysAction,
            TouchEvent, TouchPhase, TouchSettings, TouchSnapshot, TouchTranslator, TouchZone, Viewport, WidgetKind,
            ZoneFlags, ZoneKind, text,
        };
        use fs_utils::io::config_file::ConfigFile;

        use super::super::{OverlayFont, label_max_scale, title_rect};
        use crate::touch::touch_layout;

        const WINDOW: (u32, u32) = (2400, 1080);
        const DP: f32 = 2.625;
        const INSETS: Insets = Insets { left: 96, top: 0, right: 0, bottom: 0 };
        /// 選單按鈕的語言檔鍵：fs-game 各選單 `add_option`、`add_option_ex`、`add_toggle_action` 的標籤。
        /// 按鈕有熱鍵時，翻譯層把按鈕文字做成停靠欄的快捷鈕。
        const BUTTON_KEYS: &[&str] = &[
            "BRIEF_ENH",
            "BRIEF_INFO",
            "BRIEF_MAP",
            "CONF_AI_NORMAL",
            "CONF_AI_SMART",
            "CONF_COL_LOGO_BUT",
            "CONF_COM_NAME_BUT",
            "CONF_OK_BUT",
            "CONF_YOUR_NAME_BUT",
            "LS_LOAD_BUT",
            "LS_SAVE_BUT",
            "MAIN_BEGIN",
            "MAIN_CONF",
            "MAIN_LOAD_SAVE",
            "MAIN_QUIT",
            "MAIN_RESET",
            "MAP_BRIEF_BUT",
            "MENU_ACC_BUT",
            "MENU_CANCEL_BUT",
            "MENU_EQUIP_BUT",
            "MENU_MAIN_BUT",
            "MENU_MODS_BUT",
            "RES_DEC_FUND_BUT",
            "RES_INC_FUND_BUT",
            "RES_RES_BUT",
            "SELECT_BUY_BUT",
            "SELECT_RELOAD_BUT",
            "SELECT_RES_BUT",
            "SELECT_SELL_BUT",
            "SELECT_TEAM_BUT",
        ];

        fn assets() -> std::path::PathBuf {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
        }

        /// 一支手機：翻譯層加上目前的快照與時間。每次點擊之間隔 1 秒，不會被當成連點。
        struct Phone {
            t: TouchTranslator,
            snap: TouchSnapshot,
            now: u64,
        }

        impl Phone {
            fn new(snap: TouchSnapshot) -> Phone {
                let mut t = TouchTranslator::new(TouchSettings::default());
                t.set_viewport(WINDOW, INSETS, DP, snap.canvas);
                let mut p = Phone { t, snap, now: 1000 };
                p.tick();
                p
            }
            fn tick(&mut self) {
                self.t.on_tick(self.now, &self.snap, &mut Vec::new());
            }
            fn touch(&mut self, phase: TouchPhase, (x, y): (f64, f64)) {
                self.t.on_touch(TouchEvent { id: 1, phase, x, y }, self.now, &self.snap, &mut Vec::new());
            }
            fn tap(&mut self, at: (f64, f64)) {
                self.touch(TouchPhase::Started, at);
                self.touch(TouchPhase::Ended, at);
                self.now += 1000;
            }
            fn long_press(&mut self, at: (f64, f64)) {
                self.touch(TouchPhase::Started, at);
                self.now += 600;
                self.tick();
                self.touch(TouchPhase::Ended, at);
                self.now += 1000;
            }
            fn back(&mut self) {
                self.t.on_back(self.now, &self.snap, &mut Vec::new());
            }
            fn widget(&self, k: WidgetKind) -> (f64, f64) {
                self.t.overlay().widget(k).unwrap_or_else(|| panic!("沒有元件 {k:?}")).rect.center()
            }
            fn panel_item(&self, k: PanelItemKind) -> (f64, f64) {
                let p = self.t.overlay().panel.as_ref().expect("面板");
                p.items.iter().find(|i| i.kind == k).unwrap_or_else(|| panic!("沒有面板項目 {k:?}")).rect.center()
            }
            fn sys_item(&self, a: SysAction) -> (f64, f64) {
                let m = self.t.overlay().system_menu.as_ref().expect("系統選單");
                m.items.iter().find(|i| i.action == a).unwrap_or_else(|| panic!("沒有 {a:?}")).rect.center()
            }
        }

        /// 檢查一幀裡的每個標籤，檢查過的記進 `seen`。
        struct Checker {
            lang: Lang,
            font: OverlayFont,
            seen: BTreeSet<String>,
        }

        impl Checker {
            fn label(&mut self, state: &str, label: &str, r: &PxRect, vp: &Viewport) {
                if label.is_empty() {
                    return;
                }
                assert!(
                    self.font.fits(label, r, label_max_scale(vp)),
                    "{:?} {state}：「{label}」放不進 {:.0} × {:.0} 像素",
                    self.lang,
                    r.w,
                    r.h
                );
                self.seen.insert(label.to_owned());
            }
            fn frame(&mut self, state: &str, f: &OverlayFrame, vp: &Viewport) {
                for w in &f.widgets {
                    self.label(state, &w.label, &w.rect, vp);
                }
                if let Some(p) = &f.panel {
                    // 有畫布來源的項目畫影像；沒有來源時畫標籤（武器動作表的「全隊使用」），一律檢查
                    for it in &p.items {
                        self.label(state, &it.label, &it.rect, vp);
                    }
                }
                if let Some(m) = &f.system_menu {
                    for it in &m.items {
                        self.label(state, &it.label, &it.rect, vp);
                    }
                    if let Some(t) = &m.title {
                        self.label(state, t, &title_rect(m, vp), vp);
                    }
                }
            }
            fn phone(&mut self, state: &str, p: &Phone) {
                self.frame(state, p.t.overlay(), p.t.viewport());
            }
        }

        /// 戰場快照：左側面板 128 像素寬（幹員格、IPA 條、全選、武器格、小地圖），其餘是地圖。
        fn battle(lang: Lang, canvas: (u16, u16)) -> TouchSnapshot {
            let mut s = TouchSnapshot::new(ScreenId::Gameplay, canvas);
            s.lang = lang;
            let mut id = 100;
            let mut add = |rect, kind| {
                s.zones.push(TouchZone { id, rect, kind, flags: ZoneFlags::NONE, label: None });
                id += 1;
            };
            for n in 0..4u8 {
                add(Rect::new((n as i32 & 1) * 64, (n as i32 >> 1) * 100, 64, 46), ZoneKind::AgentSlot(n));
            }
            add(Rect::new(0, 90, 128, 10), ZoneKind::SelectAll);
            for i in 0..8u8 {
                add(Rect::new(32 * (i as i32 % 4), 207 + 32 * (i as i32 / 4), 32, 32), ZoneKind::WeaponCell(i));
            }
            add(Rect::new(0, 271, 128, 129), ZoneKind::Minimap);
            add(Rect::new(128, 0, canvas.0 as i32 - 128, canvas.1 as i32), ZoneKind::MapView);
            s.battle = Some(BattleSnapshot { selected: 1, alive: 0x0F, ..Default::default() });
            s
        }

        /// 覆蓋層文字（`fs_touch::text`）與選單按鈕做成的快捷鈕，在繁中、簡中、日文、英文都放得進元件：
        /// 照 `draw_centered` 的排法（降倍率、改 12 像素字型、在空白處折行），字不超出扣掉留白的範圍。
        ///
        /// 走過的狀態：選單停靠欄（返回、快捷鈕）、主選單的離開與接續確認、戰場元件（畫布照 `touch_layout`，
        /// 擴張視野與 640 寬兩種）、IPA 面板、武器面板與動作表、系統選單與兩個確認頁、任務結束的繼續鈕。
        /// 開火鈕鎖定時同一個元件改顯示「鎖定」，直接以開火鈕的矩形檢查。
        #[test]
        fn overlay_labels_fit_their_boxes() {
            let menu_canvas = {
                let l = touch_layout(WINDOW, INSETS, DP, DisplayProfile::HdCrisp, false, 0);
                (l.game_w as u16, l.game_h as u16)
            };
            for lang in [Lang::ChineseTc, Lang::ChineseSc, Lang::Japanese, Lang::English] {
                let (f16, f12) = lang.cjk_font_files();
                let read = |f: &str| std::fs::read(assets().join(f)).unwrap_or_else(|e| panic!("{f}：{e}"));
                let font = OverlayFont::from_bytes(Some(&read(f16)), Some(&read(f12))).expect("字型包");
                let mut c = Checker { lang, font, seen: BTreeSet::new() };

                // 選單：每個按鈕文字與遊戲層的快捷鈕各做成一個快捷鈕
                let lng = ConfigFile::from_file(assets().join(lang.lang_file())).expect("語言檔");
                let mut shortcuts: Vec<String> = BUTTON_KEYS
                    .iter()
                    .map(|k| lng.read::<String>(k).unwrap_or_else(|_| panic!("{lang:?} 沒有 {k}")).replacen('&', "", 1))
                    .collect();
                shortcuts.extend(
                    [text::PREV_REGION, text::NEXT_REGION, text::PREV_PAGE, text::NEXT_PAGE, text::APPLY_ALL]
                        .iter()
                        .map(|t| t.get(lang).to_owned()),
                );
                for label in &shortcuts {
                    let mut s = TouchSnapshot::new(ScreenId::Map, menu_canvas);
                    s.lang = lang;
                    s.hotkeys.push(HotKey {
                        key: KeyCode::F1,
                        zone: None,
                        label: label.clone(),
                        flags: ZoneFlags::NONE,
                    });
                    let p = Phone::new(s);
                    let w = p.t.overlay().widget(WidgetKind::Shortcut(0)).expect("快捷鈕");
                    assert_eq!(&w.label, label);
                    c.phone("選單快捷鈕", &p);
                }

                // 主選單：返回鍵問離開；有較新的自動存檔時問接續
                let mut main = TouchSnapshot::new(ScreenId::Main, menu_canvas);
                main.lang = lang;
                let mut p = Phone::new(main.clone());
                p.back();
                c.phone("離開確認", &p);
                main.resume_offer = true;
                c.phone("接續確認", &Phone::new(main));

                // 戰場
                for native in [true, false] {
                    let l = touch_layout(WINDOW, INSETS, DP, DisplayProfile::HdCrisp, native, 0);
                    let mut p = Phone::new(battle(lang, (l.game_w as u16, l.game_h as u16)));
                    let state = if native { "戰場（擴張視野）" } else { "戰場（640 寬）" };
                    c.phone(state, &p);
                    let fire = p.t.overlay().widget(WidgetKind::Fire).expect("開火鈕").rect;
                    c.label(state, text::LOCK.get(lang), &fire, p.t.viewport());

                    p.tap(p.widget(WidgetKind::Ipa));
                    c.phone("IPA 面板", &p);
                    p.tap(p.panel_item(PanelItemKind::Close));

                    p.tap(p.widget(WidgetKind::Weapons));
                    c.phone("武器面板", &p);
                    p.long_press(p.panel_item(PanelItemKind::WeaponCell(2)));
                    let kind = p.t.overlay().panel.as_ref().map(|v| v.kind);
                    assert_eq!(kind, Some(PanelKind::WeaponActions(2)), "{state} 長按武器格：{:?}", p.t.overlay().mode);
                    c.phone("武器動作表", &p);
                    p.tap(p.panel_item(PanelItemKind::Close));

                    for (action, state) in [(SysAction::Abort, "放棄任務確認"), (SysAction::SelfDestruct, "自毀確認")]
                    {
                        p.tap(p.widget(WidgetKind::System));
                        c.phone("系統選單", &p);
                        p.tap(p.sys_item(action));
                        c.phone(state, &p);
                        p.tap(p.sys_item(SysAction::Cancel));
                        p.tap(p.sys_item(SysAction::Resume));
                    }

                    p.snap.battle.as_mut().unwrap().ended = true;
                    p.tick();
                    assert!(p.t.overlay().widget(WidgetKind::Continue).is_some(), "繼續鈕");
                    c.phone("任務結束", &p);
                }

                // 每則覆蓋層文字都檢查過。存檔名稱與名稱是平台輸入對話框的標題，不畫在覆蓋層上。
                for t in text::ALL.iter().filter(|t| **t != text::SAVE_NAME && **t != text::NAME) {
                    assert!(c.seen.contains(t.get(lang)), "{lang:?} 沒走到「{}」", t.get(lang));
                }
                for s in &shortcuts {
                    assert!(c.seen.contains(s), "{lang:?} 沒走到「{s}」");
                }
            }
        }
    }
}
