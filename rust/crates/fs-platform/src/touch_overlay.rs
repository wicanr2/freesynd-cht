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
//! 標籤用遊戲的 CJK 點陣字型（`fonts/chinese-16.fnt`、`chinese-12.fnt`，含 ASCII）。字高約 16 dp：字形以整數倍放大，
//! 倍率取 dp 比例四捨五入，放不下就降倍率，最後改用 12 像素字型。遊戲字集沒有的字：
//!
//! - 音 樂 棄 閉：用本模組內建的補字 [`SUPPLEMENT_16`]、[`SUPPLEMENT_12`]，與遊戲字型同一條流程點陣化。
//!   補字只給覆蓋層畫標籤，不列入 [`OverlayFont::charset`]，輸入對話框照樣濾掉遊戲字型畫不出的字。
//! - ☰ 畫三條橫槓，✎ 畫一支斜筆。
//! - 其他缺字畫空心方框。
//!
//! 遊戲字集補上這四個字後（worklist `feat-touch-charset`），字型檔的字形優先，補字不再使用。

use std::collections::{HashMap, HashSet};

use fs_engine::gfx::canvas::Canvas;
use fs_engine::gfx::font_manager::CjkPack;
use fs_touch::{
    MarkerColor, OverlayFrame, OverlayMode, PxRect, Rect as CanvasRect, Shape, Viewport, Widget, WidgetKind,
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

/// 覆蓋層標籤用到、遊戲字集（`tools/charset.txt`）沒有的字，16 像素版。
///
/// 每列一個 `u16`，最左邊的像素在位元 15，與 `.fnt` 相同。來源：`tools/ttf2fnt.py` 以
/// `NotoSansCJK-Regular.ttc --face-index 3 --size 16 --render-size 16` 點陣化（SIL OFL 1.1），
/// 與 `fonts/chinese-16.fnt` 同參數；同一流程重做「返」「回」，與字型檔逐位元組相同。
#[rustfmt::skip]
pub const SUPPLEMENT_16: [(char, [u16; 16]); 4] = [
    ('音', [0x0100, 0x0180, 0x3FFC, 0x0810, 0x0C30, 0x0420, 0x7FFE, 0x0000,
            0x1FF8, 0x1008, 0x1008, 0x1FF8, 0x1008, 0x1008, 0x1FF8, 0x1008]),
    ('樂', [0x1088, 0x1108, 0x2BC8, 0x2A52, 0x727C, 0x13C8, 0x2A4A, 0x7FDE,
            0x0002, 0x0180, 0x7FFE, 0x0180, 0x0DB0, 0x198C, 0x6186, 0x0180]),
    ('棄', [0x0180, 0x0100, 0x7FFE, 0x0C30, 0x3FF8, 0x2004, 0x1198, 0x7FFE,
            0x1198, 0x1FF8, 0x0180, 0x7FFE, 0x0990, 0x1998, 0x3186, 0x0180]),
    ('閉', [0x7E7E, 0x6246, 0x7E7E, 0x6246, 0x6246, 0x7E7E, 0x60C6, 0x60C6,
            0x6FF6, 0x60C6, 0x61C6, 0x66C6, 0x6CC6, 0x6186, 0x601C, 0x0000]),
];

/// [`SUPPLEMENT_16`] 的 12 像素版：最左邊的像素在位元 11，參數改為 `--size 12 --render-size 12`。
#[rustfmt::skip]
pub const SUPPLEMENT_12: [(char, [u16; 12]); 4] = [
    ('音', [0x0040, 0x07FE, 0x0108, 0x0108, 0x07FE, 0x0000, 0x03FC, 0x0204, 0x03FC, 0x0204, 0x0204, 0x03FC]),
    ('樂', [0x0244, 0x02F4, 0x059A, 0x06FC, 0x0396, 0x07FE, 0x0000, 0x07FE, 0x0040, 0x014C, 0x0646, 0x0000]),
    ('棄', [0x0040, 0x07FE, 0x0308, 0x03F6, 0x0240, 0x07FE, 0x0248, 0x01F8, 0x07FE, 0x0148, 0x0244, 0x0402]),
    ('閉', [0x079E, 0x04A2, 0x079E, 0x04A2, 0x079E, 0x0422, 0x05FA, 0x0422, 0x0462, 0x04A2, 0x0522, 0x046E]),
];

/// 一種大小的字形包。
#[derive(Debug, Clone)]
struct GlyphPack {
    size: i32,
    index: HashMap<u32, usize>,
    /// 每個字形 `size × size` 個布林值。
    bits: Vec<Vec<bool>>,
    /// 每個字形的前進寬度（像素，未放大）。
    advance: Vec<i32>,
    /// 索引小於此值的字形來自遊戲字型檔，其餘是補字。
    game_glyphs: usize,
}

impl GlyphPack {
    fn from_pack(p: CjkPack) -> GlyphPack {
        let size = p.glyph_size;
        let mut index = HashMap::new();
        let mut bits = Vec::with_capacity(p.pixels.len());
        let mut advance = Vec::with_capacity(p.pixels.len());
        for (i, (cp, pix)) in p.codepoints.iter().zip(p.pixels).enumerate() {
            index.insert(*cp, i);
            let b: Vec<bool> = pix.iter().map(|&v| v == 252).collect();
            let adv = if *cp < 0x80 {
                // ASCII 以字形實際寬度排列，空白取四分之一字寬
                let used = (0..size)
                    .rev()
                    .find(|&x| (0..size).any(|y| b[(y * size + x) as usize]))
                    .map(|x| x + 2)
                    .unwrap_or(size / 4);
                used.max(size / 4)
            } else {
                size
            };
            bits.push(b);
            advance.push(adv);
        }
        let game_glyphs = bits.len();
        GlyphPack { size, index, bits, advance, game_glyphs }
    }

    /// 加入字型檔沒有的補字。字形大小不符的表略過。
    fn supplement<const N: usize>(&mut self, table: &[(char, [u16; N])]) {
        if N as i32 != self.size {
            return;
        }
        let size = self.size;
        for (ch, rows) in table {
            let cp = *ch as u32;
            if self.index.contains_key(&cp) {
                continue;
            }
            let b: Vec<bool> =
                (0..size * size).map(|i| rows[(i / size) as usize] & (1 << (size - 1 - i % size)) != 0).collect();
            self.index.insert(cp, self.bits.len());
            self.bits.push(b);
            self.advance.push(size);
        }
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
        for p in &mut packs {
            p.supplement(&SUPPLEMENT_16);
            p.supplement(&SUPPLEMENT_12);
        }
        (!packs.is_empty()).then_some(OverlayFont { packs })
    }

    /// 最大字形包裡來自遊戲字型檔的碼位，給翻譯層過濾輸入結果用。不含補字：遊戲本身畫不出它們。
    pub fn charset(&self) -> HashSet<u32> {
        let p = &self.packs[0];
        p.index.iter().filter(|&(_, &i)| i < p.game_glyphs).map(|(&cp, _)| cp).collect()
    }

    /// 覆蓋層畫得出這個字（字型檔或補字）。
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

    /// 畫一行字，置中於 `r`。
    fn draw_centered(&self, img: &mut OverlayImage, text: &str, r: &PxRect, max_scale: i32, c: Rgba) {
        if text.is_empty() {
            return;
        }
        let pad = (r.h * 0.1).max(2.0);
        let (pi, s) = self.fit(text, r.w - 2.0 * pad, r.h - 2.0 * pad, max_scale);
        let p = &self.packs[pi];
        let w = p.measure(text, s) as f64;
        let x = (r.center().0 - w / 2.0).round() as i32;
        let y = (r.center().1 - (p.size * s) as f64 / 2.0).round() as i32;
        self.draw(img, text, x, y, pi, s, c);
    }

    fn draw(&self, img: &mut OverlayImage, text: &str, x: i32, y: i32, pi: usize, s: i32, c: Rgba) {
        let p = &self.packs[pi];
        let mut pen = x;
        for ch in text.chars() {
            match p.index.get(&(ch as u32)) {
                Some(&gi) => {
                    let b = &p.bits[gi];
                    for gy in 0..p.size {
                        for gx in 0..p.size {
                            if b[(gy * p.size + gx) as usize] {
                                for dy in 0..s {
                                    for dx in 0..s {
                                        img.blend(pen + gx * s + dx, y + gy * s + dy, c);
                                    }
                                }
                            }
                        }
                    }
                }
                None => draw_missing(img, ch, pen, y, p.size * s, c),
            }
            pen += p.advance_of(ch) * s;
        }
    }
}

/// 字集缺字的替代標記，畫在 `size × size` 的格子裡。
fn draw_missing(img: &mut OverlayImage, ch: char, x: i32, y: i32, size: i32, c: Rgba) {
    let (x, y, sz) = (x as f64, y as f64, size as f64);
    let t = (sz / 8.0).max(1.0);
    match ch {
        '☰' => {
            for k in [0.25, 0.5, 0.75] {
                let cy = y + sz * k;
                img.fill(x + sz * 0.12, cy - t / 2.0, x + sz * 0.88, cy + t / 2.0, c);
            }
        }
        '✎' => {
            // 由左下往右上的筆桿，左下角留一點筆尖
            let n = (sz * 0.7) as i32;
            for i in 0..n {
                let px = x + sz * 0.15 + i as f64;
                let py = y + sz * 0.85 - i as f64;
                img.fill(px, py - t / 2.0, px + t, py + t / 2.0, c);
            }
            img.fill(x + sz * 0.08, y + sz * 0.86, x + sz * 0.2, y + sz * 0.94, c);
        }
        _ => img.stroke_rect(&PxRect::new(x + sz * 0.15, y + sz * 0.1, sz * 0.7, sz * 0.8), (sz / 16.0).max(1.0), c),
    }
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
    let max_scale = (vp.dp_scale.round() as i32).max(1);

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
            let top = sm.items.iter().map(|i| i.rect.y).fold(sm.rect.bottom(), f64::min);
            let r = PxRect::new(sm.rect.x, sm.rect.y, sm.rect.w, (top - sm.rect.y).max(d(24.0)));
            font.draw_centered(img, t, &r, max_scale, WHITE);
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
        // 覆蓋層標籤用到、遊戲字集沒有的字（worklist feat-touch-charset）：音 樂 棄 閉 用補字，☰ ✎ 畫成圖形
        let cs = f.charset();
        let not_in_game: String = "☰✎音樂棄閉".chars().filter(|&c| !cs.contains(&(c as u32))).collect();
        assert_eq!(not_in_game, "☰✎音樂棄閉");
        let missing: String = "☰✎音樂棄閉".chars().filter(|&c| !f.has(c)).collect();
        assert_eq!(missing, "☰✎");
        assert!(f.packs.iter().all(|p| "音樂棄閉".chars().all(|c| p.index.contains_key(&(c as u32)))));
        assert!(cs.contains(&('返' as u32)) && cs.len() + 4 == f.packs[0].index.len());
        let (pi, s) = f.fit("返回", 264.0, 144.0, 3);
        assert_eq!((f.packs[pi].size, s), (16, 3));
        // 放不下時降倍率，再改用 12 像素
        let (pi, s) = f.fit("音效音量 +", 60.0, 40.0, 3);
        assert_eq!(f.packs[pi].size, 12);
        assert_eq!(s, 1);
    }

    /// 補字表照 `.fnt` 格式編碼後經 `CjkPack::parse` 讀回，與補字解碼的像素相同（位元順序一致）。
    #[test]
    fn supplement_bits_match_fnt_decoding() {
        fn check<const N: usize>(magic: &[u8; 8], table: &[(char, [u16; N])]) {
            let mut data = magic.to_vec();
            data.extend_from_slice(&(table.len() as u32).to_le_bytes());
            for (ch, _) in table {
                data.extend_from_slice(&(*ch as u32).to_le_bytes());
            }
            for (_, rows) in table {
                for r in rows {
                    data.extend_from_slice(&r.to_be_bytes());
                }
            }
            let parsed = GlyphPack::from_pack(CjkPack::parse(&data).expect("補字編碼應可解析"));
            let mut supp = GlyphPack {
                size: N as i32,
                index: HashMap::new(),
                bits: Vec::new(),
                advance: Vec::new(),
                game_glyphs: 0,
            };
            supp.supplement(table);
            for (ch, _) in table {
                let cp = *ch as u32;
                assert_eq!(parsed.bits[parsed.index[&cp]], supp.bits[supp.index[&cp]], "{ch} {N} 像素");
                assert!(supp.bits[supp.index[&cp]].iter().any(|&b| b), "{ch} 不應是空白字形");
            }
        }
        check(b"FSCJK16\0", &SUPPLEMENT_16);
        check(b"FSCJK12\0", &SUPPLEMENT_12);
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
}
