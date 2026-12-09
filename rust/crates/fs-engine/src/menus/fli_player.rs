// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/menus/fliplayer.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/menus/fliplayer.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! Bullfrog FLI 動畫的解碼與繪製。檔頭 12 位元組（沒有標準 FLC 的 128 位元組標頭），之後是
//! `0xF1FA` 影格與子區塊。只處理子區塊類型 4（COLOR_256）、7（DELTA_FLC）、15（BYTE_RUN）。
//!
//! 調色盤公式是 `(v << 2) | (v & 3)`，與 `mselect.pal` 用的 [`crate::gfx::palette::expand_6bit`] 不同。
//!
//! # 與 C++ 的差異
//!
//! - C++ 以指標越界讀寫（未定義行為）處理截斷或損壞的資料。Rust 版讀到資料範圍外時讀成 0，
//!   寫到畫面或調色盤範圍外的位元組捨棄。合法資料結果相同（22 個 FLI 逐格雜湊一致）。
//! - 大小為 0 的子區塊在 C++ 會讓 `decodeFrame` 停在同一個區塊無窮迴圈；Rust 版視為無效影格，回傳 -1。
//!   BYTE_RUN 讀到資料結尾之後仍未填滿畫面時停止（C++ 繼續讀越界的記憶體）。
//! - `offscreen_` 在 C++ 沒有初始化；Rust 版每次載入都填 0。第一格都是整張的 BYTE_RUN，結果不依賴初值。
//! - 調色盤跨檔保留（C++ 的成員陣列在 `resetPlayer` 時不清除），初值為不透明黑。

use crate::common::{Color, PALETTE_MAX_COLOR, Palette, Point2D};
use crate::gfx::byte_at;
use crate::gfx::canvas::Canvas;
use crate::gfx::texture::Texture;
use fs_utils::io::file::FilePaths;

/// FLI 檔頭，對應 C++ `FliHeader`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FliHeader {
    pub size: u32,
    /// 0xAF12。
    pub type_: u16,
    pub num_frames: u16,
    pub width: u16,
    pub height: u16,
}

/// 子區塊標頭，對應 C++ `ChunkHeader`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChunkHeader {
    pub size: u32,
    pub type_: u16,
}

/// 影格標頭，對應 C++ `FrameTypeChunkHeader`。`decodeFrame` 不使用其中的欄位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameTypeChunkHeader {
    pub header: ChunkHeader,
    pub num_chunks: u16,
    pub delay: u16,
    /// 一律為 0。
    pub reserved: u16,
    pub width_override: u16,
    pub height_override: u16,
}

/// 檔頭類型。
const FLI_TYPE: u16 = 0xAF12;
/// 影格標頭類型。
const FRAME_TYPE: u16 = 0xF1FA;
/// 子區塊標頭長度。
const CHUNK_HEADER_SIZE: usize = 6;
/// 影格標頭長度。
const FRAME_HEADER_SIZE: usize = 16;

const OP_PACKETCOUNT: u16 = 0;
const OP_UNDEFINED: u16 = 1;
const OP_LASTPIXEL: u16 = 2;
const OP_LINESKIPCOUNT: u16 = 3;

fn read_u16(data: &[u8], pos: usize) -> u16 {
    u16::from_le_bytes([byte_at(data, pos), byte_at(data, pos + 1)])
}

fn read_u32(data: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([byte_at(data, pos), byte_at(data, pos + 1), byte_at(data, pos + 2), byte_at(data, pos + 3)])
}

/// FLI 調色盤的 6 位元轉 8 位元：`(v << 2) | (v & 3)`，存回 `uint8_t`。
#[inline]
pub fn fli_color_component(v: u8) -> u8 {
    (((v as u32) << 2) | (v as u32 & 3)) as u8
}

/// FLI 動畫播放器，對應 C++ `FliPlayer`。
#[derive(Clone)]
pub struct FliPlayer {
    /// 檔案內容。`None` 表示沒有載入。
    fli_data: Option<Vec<u8>>,
    /// 下一個要解的影格在 `fli_data` 內的位置。
    current_frame_offset: usize,
    /// 目前影格編號，載入後為 -1。
    current_frame_index: i32,
    /// 索引畫面（寬 × 高）。
    offscreen: Vec<u8>,
    color_palette: Palette,
    fli_info: FliHeader,
    /// 顯示一格用的貼圖。
    texture: Texture,
}

impl std::fmt::Debug for FliPlayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FliPlayer")
            .field("loaded", &self.fli_data.is_some())
            .field("current_frame_index", &self.current_frame_index)
            .field("fli_info", &self.fli_info)
            .finish()
    }
}

impl Default for FliPlayer {
    fn default() -> Self {
        FliPlayer::new()
    }
}

impl FliPlayer {
    pub fn new() -> FliPlayer {
        FliPlayer {
            fli_data: None,
            current_frame_offset: 0,
            current_frame_index: -1,
            offscreen: Vec::new(),
            color_palette: [Color::BLACK; PALETTE_MAX_COLOR],
            fli_info: FliHeader::default(),
            texture: Texture::new(),
        }
    }

    /// 釋放已載入的資料，對應 `resetPlayer`。調色盤與貼圖保留。
    pub fn reset_player(&mut self) {
        self.offscreen = Vec::new();
        self.fli_data = None;
        self.current_frame_offset = 0;
        self.fli_info.num_frames = 0;
        self.fli_info.width = 0;
        self.fli_info.height = 0;
        self.current_frame_index = -1;
    }

    /// 讀原版資料夾的 FLI 檔，對應 `loadFliData`。
    pub fn load_fli_data(&mut self, paths: &FilePaths, filename: &str) -> bool {
        log::debug!(target: "FliPlayer", "Loading data from file {filename}");
        self.reset_player();
        match paths.load_original_file(filename) {
            Ok(data) => self.load_fli_from_data(data),
            Err(_) => {
                log::error!(target: "FliPlayer", "Unable to load FLI file {filename}");
                false
            }
        }
    }

    /// 以記憶體中的檔案內容載入（測試與 `load_fli_data` 共用）。
    pub fn load_fli_from_data(&mut self, data: Vec<u8>) -> bool {
        self.reset_player();
        // 讀檔頭
        self.fli_info.size = read_u32(&data, 0);
        self.fli_info.type_ = read_u16(&data, 4);
        self.fli_info.num_frames = read_u16(&data, 6);
        self.fli_info.width = read_u16(&data, 8);
        self.fli_info.height = read_u16(&data, 10);
        // 移到第一個影格
        self.current_frame_offset = 12;
        self.fli_data = Some(data);

        if self.fli_info.type_ != FLI_TYPE {
            // 簡單檢查是不是 Bullfrog 的 FLI
            log::error!(target: "FliPlayer", "Attempted to load non-FLI data (type = 0x{:04X})", self.fli_info.type_);
            self.reset_player();
            return false;
        }

        let (w, h) = (self.fli_info.width as i32, self.fli_info.height as i32);
        self.offscreen = vec![0; (w * h) as usize];
        self.texture.create_streaming_texture(w, h)
    }

    /// 寬度；沒有載入時為 0。
    pub fn width(&self) -> i32 {
        if self.fli_data.is_some() { self.fli_info.width as i32 } else { 0 }
    }

    /// 高度；沒有載入時為 0。
    pub fn height(&self) -> i32 {
        if self.fli_data.is_some() { self.fli_info.height as i32 } else { 0 }
    }

    /// 還有影格可以顯示，對應 `hasFrames`。
    pub fn has_frames(&self) -> bool {
        self.fli_data.is_some() && self.fli_info.num_frames > 0
    }

    /// 檔頭。`num_frames` 隨解碼遞減。
    pub fn header(&self) -> FliHeader {
        self.fli_info
    }

    /// 目前的調色盤，對應 `getPalette`。
    pub fn palette(&self) -> &Palette {
        &self.color_palette
    }

    /// 目前的調色盤（可變）。
    pub fn palette_mut(&mut self) -> &mut Palette {
        &mut self.color_palette
    }

    /// 目前的索引畫面（寬 × 高）。
    pub fn frame_pixels(&self) -> &[u8] {
        &self.offscreen
    }

    fn is_valid_chunk(type_: u16) -> bool {
        // 即使是合法的區塊類型，也只認得會處理的幾種
        match type_ {
            4 | 7 | 15 | FRAME_TYPE => true,
            _ => {
                log::error!(target: "FliPlayer", "ERROR: isValidChunk(0x{type_:04X}) is NOT a valid chunk");
                false
            }
        }
    }

    fn read_chunk_header(data: &[u8], pos: usize) -> ChunkHeader {
        ChunkHeader { size: read_u32(data, pos), type_: read_u16(data, pos + 4) }
    }

    /// 對應 `readFrameTypeChunkHeader`：讀影格標頭，`pos` 前進 16 位元組。
    fn read_frame_type_chunk_header(data: &[u8], chunk_head: ChunkHeader, pos: &mut usize) -> FrameTypeChunkHeader {
        let p = *pos + CHUNK_HEADER_SIZE;
        *pos += FRAME_HEADER_SIZE;
        FrameTypeChunkHeader {
            header: chunk_head,
            num_chunks: read_u16(data, p),
            delay: read_u16(data, p + 2),
            reserved: read_u16(data, p + 4),
            width_override: read_u16(data, p + 6),
            height_override: read_u16(data, p + 8),
        }
    }

    #[inline]
    fn put(offscreen: &mut [u8], index: usize, v: u8) {
        if let Some(px) = offscreen.get_mut(index) {
            *px = v;
        }
    }

    /// BYTE_RUN：每列一個封包數，每個封包正數為重複、負數為直接複製。對應 `decodeByteRun`。
    fn decode_byte_run(&mut self, data: &[u8], pos: usize) {
        let total = self.fli_info.width as usize * self.fli_info.height as usize;
        let mut ptr = 0usize;
        let mut d = pos;
        while ptr < total {
            if d >= data.len() {
                // 資料已讀完（C++ 繼續讀越界的記憶體）
                break;
            }
            let chunks = byte_at(data, d);
            d += 1;
            for _ in 0..chunks {
                let count = byte_at(data, d) as i8;
                d += 1;
                if count > 0 {
                    let v = byte_at(data, d);
                    for _ in 0..count {
                        Self::put(&mut self.offscreen, ptr, v);
                        ptr += 1;
                    }
                    d += 1;
                } else {
                    let copy_bytes = (-(count as i32)) as u8 as usize;
                    for k in 0..copy_bytes {
                        Self::put(&mut self.offscreen, ptr + k, byte_at(data, d + k));
                    }
                    ptr += copy_bytes;
                    d += copy_bytes;
                }
            }
        }
    }

    /// DELTA_FLC（FLI_SS2）：逐列的操作碼加字組 RLE。對應 `decodeDeltaFLC`。
    fn decode_delta_flc(&mut self, data: &[u8], pos: usize) {
        let w = self.fli_info.width as usize;
        let mut d = pos;
        let mut lines_in_chunk = read_u16(data, d);
        d += 2;
        let mut current_line: u16 = 0;
        let mut packet_count: u16 = 0;

        while lines_in_chunk > 0 {
            lines_in_chunk -= 1;
            // 先處理所有操作碼
            let mut opcode;
            loop {
                opcode = read_u16(data, d);
                d += 2;
                match (opcode >> 14) & 3 {
                    OP_PACKETCOUNT => packet_count = opcode,
                    OP_UNDEFINED => {}
                    OP_LASTPIXEL => {
                        Self::put(
                            &mut self.offscreen,
                            current_line as usize * w + (w.wrapping_sub(1)),
                            (opcode & 0xFF) as u8,
                        );
                    }
                    OP_LINESKIPCOUNT => {
                        current_line = (current_line as i32 + -(opcode as i16 as i32)) as u16;
                    }
                    _ => unreachable!(),
                }
                if (opcode >> 14) & 3 == OP_PACKETCOUNT {
                    break;
                }
            }

            let mut column: u16 = 0;
            // 再處理 RLE 資料
            while packet_count > 0 {
                packet_count -= 1;
                column = column.wrapping_add(byte_at(data, d) as u16);
                d += 1;
                let rle_count = byte_at(data, d) as i8;
                d += 1;
                let base = current_line as usize * w + column as usize;

                if rle_count > 0 {
                    let n = rle_count as usize * 2;
                    for k in 0..n {
                        Self::put(&mut self.offscreen, base + k, byte_at(data, d + k));
                    }
                    d += n;
                    column = column.wrapping_add(n as u16);
                } else if rle_count < 0 {
                    // 小端序的一個字組重複 -rle_count 次
                    let (lo, hi) = (byte_at(data, d), byte_at(data, d + 1));
                    d += 2;
                    let reps = -(rle_count as i16) as usize;
                    for i in 0..reps {
                        Self::put(&mut self.offscreen, base + i * 2, lo);
                        Self::put(&mut self.offscreen, base + i * 2 + 1, hi);
                    }
                    column = column.wrapping_add((reps * 2) as u16);
                } else {
                    // 動畫結束？
                    return;
                }
            }

            current_line = current_line.wrapping_add(1);
        }
    }

    /// 讀 COLOR_256 區塊，對應 `setPalette`。整盤設定時 `nb_color` 設成 256；只更新部分顏色時不變。
    fn set_palette(&mut self, data: &[u8], pos: usize, nb_color: &mut i32) {
        // 調色盤更新的封包數
        let mut num_packets = read_u16(data, pos);
        let mut m = pos + 2;

        let color_at = |m: usize| {
            Color::rgba(
                fli_color_component(byte_at(data, m)),
                fli_color_component(byte_at(data, m + 1)),
                fli_color_component(byte_at(data, m + 2)),
                0xFF,
            )
        };

        if read_u16(data, m) == 0 {
            // 整盤設定
            *nb_color = 256;
            m += 2;
            for (i, c) in self.color_palette.iter_mut().enumerate() {
                *c = color_at(m + i * 3);
            }
        } else {
            // 只更新部分顏色。每個封包先是略過幾個索引，再是連續更新幾個，然後是顏色。
            let mut pal_pos: u8 = 0;
            while num_packets > 0 {
                num_packets -= 1;
                pal_pos = pal_pos.wrapping_add(byte_at(data, m));
                m += 1;
                let nb_color_to_update = byte_at(data, m);
                m += 1;
                for i in 0..nb_color_to_update as usize {
                    // C++ 以 int 相加，超過 255 時寫到陣列外；這裡捨棄。
                    if let Some(c) = self.color_palette.get_mut(pal_pos as usize + i) {
                        *c = color_at(m + i * 3);
                    }
                }
                pal_pos = pal_pos.wrapping_add(nb_color_to_update);
                m += nb_color_to_update as usize * 3;
            }
        }
    }

    /// 解下一格，對應 `decodeFrame`。回傳（影格編號，調色盤色數）；影格編號從 0 起，資料有誤時為 -1。
    /// 色數只在這一格整盤設定調色盤時為 256，否則為 0。
    pub fn decode_frame(&mut self) -> (i32, i32) {
        let Some(data) = self.fli_data.take() else {
            // C++ 對空指標取值；Rust 版視為無效影格。
            return (-1, 0);
        };
        let mut nb_color = 0;
        let mut off = self.current_frame_offset;
        let mut c_header = Self::read_chunk_header(&data, off);
        self.current_frame_index += 1;
        let mut stuck = false;
        loop {
            match c_header.type_ {
                4 => self.set_palette(&data, off + CHUNK_HEADER_SIZE, &mut nb_color),
                7 => self.decode_delta_flc(&data, off + CHUNK_HEADER_SIZE),
                15 => self.decode_byte_run(&data, off + CHUNK_HEADER_SIZE),
                FRAME_TYPE => {
                    let _frame_header = Self::read_frame_type_chunk_header(&data, c_header, &mut off);
                    self.fli_info.num_frames = self.fli_info.num_frames.wrapping_sub(1);
                }
                _ => {}
            }

            if c_header.type_ != FRAME_TYPE {
                if c_header.size == 0 {
                    // C++ 停在同一個區塊無窮迴圈
                    stuck = true;
                    break;
                }
                off = off.wrapping_add(c_header.size as usize);
            }

            c_header = Self::read_chunk_header(&data, off);
            if !(Self::is_valid_chunk(c_header.type_) && c_header.type_ != FRAME_TYPE) {
                break;
            }
        }
        self.current_frame_offset = off;
        self.fli_data = Some(data);

        if !stuck && Self::is_valid_chunk(c_header.type_) {
            self.copy_current_frame_to_screen();
        } else {
            self.current_frame_index = -1;
        }
        (self.current_frame_index, nb_color)
    }

    /// 把目前畫面送進貼圖，對應 `copyCurrentFrameToScreen`。
    fn copy_current_frame_to_screen(&mut self) {
        self.texture.update_streaming_texture(&self.offscreen, &self.color_palette);
    }

    /// 把貼圖裡的目前影格放大兩倍畫到 (0, 0)，對應 `renderFrame`。HD 設定檔下同樣只佔畫布上方 640 × 400（照 C++）。
    pub fn render_frame(&self, canvas: &mut Canvas) {
        self.texture.render_stretch(
            canvas,
            Point2D::new(0, 0),
            Point2D::new(0, 0),
            self.fli_info.width as i32,
            self.fli_info.height as i32,
            2,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 組一個 2 × 2 的 FLI：第 0 格整盤調色盤加 BYTE_RUN，第 1 格 DELTA_FLC，最後是環回影格。
    pub(crate) fn tiny_fli() -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&0u32.to_le_bytes()); // size
        v.extend_from_slice(&FLI_TYPE.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes()); // frames
        v.extend_from_slice(&2u16.to_le_bytes()); // width
        v.extend_from_slice(&2u16.to_le_bytes()); // height
        let frame = |v: &mut Vec<u8>| {
            v.extend_from_slice(&0u32.to_le_bytes());
            v.extend_from_slice(&FRAME_TYPE.to_le_bytes());
            v.extend_from_slice(&[0u8; 10]);
        };
        // 第 0 格
        frame(&mut v);
        // COLOR_256 整盤：封包數 1，略過 0、數量 0（= 256），256 色
        let mut pal = vec![1u8, 0, 0, 0];
        for i in 0..256u32 {
            pal.extend_from_slice(&[(i % 64) as u8, 63, 1]);
        }
        v.extend_from_slice(&((pal.len() + 6) as u32).to_le_bytes());
        v.extend_from_slice(&4u16.to_le_bytes());
        v.extend_from_slice(&pal);
        // BYTE_RUN：每列一個封包，重複 2 次
        let br = [1u8, 2, 7, 1, 2, 9];
        v.extend_from_slice(&((br.len() + 6) as u32).to_le_bytes());
        v.extend_from_slice(&15u16.to_le_bytes());
        v.extend_from_slice(&br);
        // 第 1 格
        frame(&mut v);
        // DELTA_FLC：1 列，略過 1 列（0xFFFF = -1 → +1），封包數 1，第 0 欄複製 1 個字組
        let mut dl = Vec::new();
        dl.extend_from_slice(&1u16.to_le_bytes());
        dl.extend_from_slice(&0xFFFFu16.to_le_bytes());
        dl.extend_from_slice(&1u16.to_le_bytes());
        dl.extend_from_slice(&[0, 1, 3, 4]);
        v.extend_from_slice(&((dl.len() + 6) as u32).to_le_bytes());
        v.extend_from_slice(&7u16.to_le_bytes());
        v.extend_from_slice(&dl);
        // 環回影格
        frame(&mut v);
        v
    }

    #[test]
    fn color_formula_differs_from_mselect() {
        assert_eq!(fli_color_component(63), 255);
        assert_eq!(fli_color_component(1), 5);
        assert_eq!(crate::gfx::palette::expand_6bit(1), 4);
        assert_eq!(fli_color_component(0x41), ((0x41u32 << 2 | 1) & 0xFF) as u8);
    }

    #[test]
    fn decodes_byte_run_and_delta() {
        let mut p = FliPlayer::new();
        assert!(p.load_fli_from_data(tiny_fli()));
        assert!(p.has_frames());
        assert_eq!((p.width(), p.height()), (2, 2));
        assert_eq!(p.decode_frame(), (0, 256));
        assert_eq!(p.frame_pixels(), &[7, 7, 9, 9]);
        assert_eq!(p.palette()[1], Color::rgba(5, 255, 5, 255));
        assert_eq!(p.decode_frame(), (1, 0));
        assert_eq!(p.frame_pixels(), &[7, 7, 3, 4]);
        assert!(!p.has_frames());

        let mut c = Canvas::new(4, 4);
        p.render_frame(&mut c);
        assert_eq!(c.get(3, 3), Some(p.palette()[4]));
    }

    #[test]
    fn rejects_non_fli_and_zero_size_chunk() {
        let mut p = FliPlayer::new();
        assert!(!p.load_fli_from_data(vec![0; 4]));
        assert!(!p.has_frames());
        assert_eq!(p.width(), 0);

        // 大小為 0 的 BYTE_RUN：C++ 無窮迴圈，Rust 回 -1
        let mut d = tiny_fli();
        let pos = d.windows(2).position(|w| w == 15u16.to_le_bytes()).unwrap() - 4;
        d[pos..pos + 4].copy_from_slice(&0u32.to_le_bytes());
        assert!(p.load_fli_from_data(d));
        assert_eq!(p.decode_frame().0, -1);
    }

    #[test]
    fn partial_palette_update_keeps_nb_color_zero() {
        let mut p = FliPlayer::new();
        // 2 個封包：略過 3 更新 1；略過 1 更新 2
        let chunk = [2u8, 0, 3, 1, 10, 20, 30, 1, 2, 1, 1, 1, 2, 2, 2];
        let mut nb = 0;
        p.set_palette(&chunk, 0, &mut nb);
        assert_eq!(nb, 0);
        // (v << 2) | (v & 3)：10 → 42、20 → 80、30 → 122
        assert_eq!(p.palette()[3], Color::rgba(42, 80, 122, 255));
        assert_eq!(p.palette()[4], Color::BLACK);
        assert_eq!(p.palette()[5], Color::rgba(5, 5, 5, 255));
        assert_eq!(p.palette()[6], Color::rgba(10, 10, 10, 255));
    }
}
