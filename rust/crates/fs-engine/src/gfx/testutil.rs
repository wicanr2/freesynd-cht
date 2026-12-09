// SPDX-License-Identifier: GPL-3.0-or-later
//! 圖形層單元測試共用的小工具：合成 sprite 資料、確定性亂數、原版資料與對拍 json 的位置。
//! 只在測試建置中編譯。

use crate::common::{Color, PALETTE_MAX_COLOR, Palette};
use fs_utils::io::file::FilePaths;
use std::path::PathBuf;

/// 確定性的線性同餘亂數，測試資料用。
pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Lcg {
        Lcg(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407))
    }

    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    /// 0 到 `n - 1`。
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32() % n
    }
}

/// 每個索引一個不同顏色的調色盤，alpha 255。
pub fn test_palette() -> Palette {
    let mut p = [Color::BLACK; PALETTE_MAX_COLOR];
    for (i, c) in p.iter_mut().enumerate() {
        *c = Color::rgb(i as u8, (i as u8).wrapping_mul(3), (i as u8).wrapping_add(7));
    }
    p
}

/// 把一列像素（長度為 8 的倍數，255 為透明）編成區塊格式：每 8 個像素 5 個位元組。
pub fn encode_blocks_row(row: &[u8]) -> Vec<u8> {
    assert_eq!(row.len() % 8, 0);
    let mut out = Vec::new();
    for chunk in row.chunks(8) {
        let mut b = [0u8; 5];
        for (i, &px) in chunk.iter().enumerate() {
            let bit = 7 - i;
            if px == 255 {
                b[0] |= 1 << bit;
            } else {
                assert!(px < 16, "區塊格式的顏色索引只有 4 位元");
                for k in 0..4 {
                    b[1 + k] |= ((px >> k) & 1) << bit;
                }
            }
        }
        out.extend_from_slice(&b);
    }
    out
}

/// 把一列像素（`None` 為透明）編成 RLE：連續像素為正長度加像素，連續透明為負長度，最後 0 結束該列。
pub fn encode_rle_row(row: &[Option<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < row.len() {
        let opaque = row[i].is_some();
        let mut j = i;
        while j < row.len() && row[j].is_some() == opaque && j - i < if opaque { 127 } else { 128 } {
            j += 1;
        }
        let n = j - i;
        if opaque {
            out.push(n as u8);
            out.extend(row[i..j].iter().map(|p| p.unwrap()));
        } else {
            out.push((256 - n) as u8);
        }
        i = j;
    }
    out.push(0);
    out
}

/// 預期的 sprite 像素（寬 × 高，列優先，255 為透明）。
#[derive(Debug, Clone)]
pub struct ExpectedSprite {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// 合成的 `.tab`／`.dat`，附上預期的解碼結果。
#[derive(Debug, Default, Clone)]
pub struct SyntheticSprites {
    pub tab: Vec<u8>,
    pub dat: Vec<u8>,
    pub expected: Vec<ExpectedSprite>,
}

impl SyntheticSprites {
    /// 加一個 sprite；`pixels` 為 `w × h`，255 透明。尺寸為 0 時 `.dat` 不增加內容。
    pub fn push_raw(&mut self, w: i32, h: i32, pixels: &[u8], rle: bool) {
        assert_eq!(pixels.len(), (w * h) as usize);
        let offset = self.dat.len() as u32;
        self.tab.extend_from_slice(&offset.to_le_bytes());
        self.tab.push(w as u8);
        self.tab.push(h as u8);
        if w > 0 && h > 0 {
            let stride = ((w + 7) / 8 * 8) as usize;
            for y in 0..h as usize {
                let row = &pixels[y * w as usize..(y + 1) * w as usize];
                if rle {
                    let r: Vec<Option<u8>> = row.iter().map(|&p| if p == 255 { None } else { Some(p) }).collect();
                    self.dat.extend(encode_rle_row(&r));
                } else {
                    let mut padded = row.to_vec();
                    padded.resize(stride, 255);
                    self.dat.extend(encode_blocks_row(&padded));
                }
            }
        }
        self.expected.push(ExpectedSprite { width: w, height: h, pixels: pixels.to_vec() });
    }

    /// 產生 `n` 個隨機尺寸的 sprite（尺寸 0 到 40 × 0 到 30，約 5% 為零尺寸）。
    pub fn generate(n: usize, rle: bool, seed: u64) -> SyntheticSprites {
        let mut rng = Lcg::new(seed);
        let mut s = SyntheticSprites::default();
        for _ in 0..n {
            let (w, h) = if rng.below(20) == 0 {
                (0, rng.below(5) as i32)
            } else {
                (1 + rng.below(40) as i32, 1 + rng.below(30) as i32)
            };
            let pixels: Vec<u8> =
                (0..w * h).map(|_| if rng.below(4) == 0 { 255 } else { rng.below(16) as u8 }).collect();
            s.push_raw(w, h, &pixels, rle);
        }
        s
    }
}

/// 原版資料夾的路徑設定。環境變數 `FSR_SYND_DATA` 沒設定時回傳 `None`，呼叫端略過測試。
pub fn original_paths() -> Option<FilePaths> {
    let dir = fs_utils::testdata::synd_data_dir()?;
    Some(FilePaths::new(fs_utils::testdata::freesynd_data_dir(), dir, PathBuf::new(), PathBuf::from(".")))
}

/// FreeSynd 自有資料夾（`rust/assets`）的路徑設定，不含原版資料。
pub fn freesynd_paths() -> FilePaths {
    FilePaths::new(
        fs_utils::testdata::freesynd_data_dir(),
        PathBuf::from("./data/"),
        PathBuf::new(),
        PathBuf::from("."),
    )
}

/// 讀對拍用的 `expected/<name>`。找不到（還沒放進來）時回傳 `None`，呼叫端略過。
///
/// 搜尋順序：環境變數 `FSR_ORACLE_EXPECTED` 指的資料夾，然後 `rust/oracle/expected/`。
pub fn oracle_json(name: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::var_os("FSR_ORACLE_EXPECTED") {
        dirs.push(PathBuf::from(d));
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../oracle/expected"));
    for d in dirs {
        let p = d.join(name);
        if let Ok(text) = std::fs::read_to_string(&p) {
            let v: serde_json::Value =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} 不是合法 JSON：{e}", p.display()));
            return match v {
                serde_json::Value::Object(m) => Some(m),
                _ => panic!("{} 不是 JSON 物件", p.display()),
            };
        }
    }
    None
}

/// 原版資料與對拍 json 都在時回傳（資料路徑、json）；缺任一個就印出略過原因並回傳 `None`。
pub fn oracle_case(json_name: &str) -> Option<(FilePaths, serde_json::Map<String, serde_json::Value>)> {
    let Some(paths) = original_paths() else {
        eprintln!("略過 {json_name}：沒有設定 FSR_SYND_DATA");
        return None;
    };
    let Some(json) = oracle_json(json_name) else {
        eprintln!("略過 {json_name}：找不到 expected/{json_name}");
        return None;
    };
    Some((paths, json))
}

/// 小寫十六進位 SHA-256。
pub fn sha256_hex(data: &[u8]) -> String {
    fs_utils::testdata::sha256::sha256_hex(data)
}
