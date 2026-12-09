// SPDX-License-Identifier: GPL-3.0-or-later
//! 對應 freesynd-cht 的 `tools/briefing_codec.py` 與 `tools/apply_public.py`。
//!
//! 由玩家自有的原版 `MISSnn.DAT` 加上 repo 內的 `translations_public/missNN.json`，在記憶體中產生
//! 繁體中文簡報，格式與 `apply_public.py` 寫出的 `lang/chinese-tw/missNN.txt` 逐位元組相同，
//! 再交給 `MissionBriefing::load_briefing_utf8` 解析。
//!
//! 譯文表只存原版英文段落的 FNV-1a 64 位元雜湊與中文譯文，不含英文原文；
//! 編譯時以 `include_str!` 內嵌，桌面與 Android 都不需要另外帶檔案。
//!
//! 原版 DAT 解碼規則照 `decode_dat`：去掉結尾的 0 位元組，逐位元組以 Python 的 cp437 編碼表轉成字元
//! （0x00 到 0x7F 對應 ASCII），以 `|` 分段，補足或截成 6 段。段 0、1 是價格，段 2 到 5 是簡報文字。

use std::collections::HashMap;

use fs_engine::gfx::cp437::CP437_TO_UNICODE;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// 第 n 關（1 到 50）的公開譯文表 JSON。
fn public_json(n: u32) -> Option<&'static str> {
    macro_rules! tables {
        ($($i:literal),*) => {
            [$(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../translations_public/miss", $i, ".json"))),*]
        };
    }
    const TABLES: [&str; 50] = tables!(
        "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15", "16", "17", "18",
        "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33", "34", "35", "36",
        "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48", "49", "50"
    );
    TABLES.get(usize::try_from(n).ok()?.checked_sub(1)?).copied()
}

/// FNV-1a 64 位元雜湊。
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |h, &b| (h ^ u64::from(b)).wrapping_mul(FNV_PRIME))
}

/// `hash_en`：段落 UTF-8 位元組的雜湊，16 位小寫十六進位。
pub fn hash_en(section: &str) -> String {
    format!("{:016x}", fnv1a64(section.as_bytes()))
}

/// Python cp437 編碼表的一個位元組。0x00 到 0x7F 對應同值的 ASCII。
fn cp437_char(b: u8) -> char {
    let cp = if b < 0x80 { u32::from(b) } else { CP437_TO_UNICODE[usize::from(b)] };
    char::from_u32(cp).unwrap_or('\u{FFFD}')
}

/// `decode_dat`：已解壓的 DAT 位元組拆成 6 段。
pub fn decode_sections(raw: &[u8]) -> Vec<String> {
    let end = raw.iter().rposition(|&b| b != 0).map_or(0, |p| p + 1);
    let text: String = raw[..end].iter().map(|&b| cp437_char(b)).collect();
    let mut parts: Vec<String> = text.split('|').map(str::to_owned).collect();
    parts.resize(parts.len().max(6), String::new());
    parts.truncate(6);
    parts
}

/// Python `str.isspace` 的近似：Unicode 空白再加上 0x1C 到 0x1F。
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `cost_lines`：價格段中非空白的各行，去掉頭尾空白。
fn cost_lines(section: &str) -> impl Iterator<Item = &str> {
    section.split('\n').map(|l| l.trim_matches(py_isspace)).filter(|l| !l.is_empty())
}

/// 解析公開譯文表成「雜湊 → 中文」。
fn parse_table(json: &str) -> Option<HashMap<String, String>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut lut = HashMap::new();
    for t in v.get("translations")?.as_array()? {
        let (Some(h), Some(zh)) = (t.get("hash").and_then(|x| x.as_str()), t.get("zh").and_then(|x| x.as_str()))
        else {
            continue;
        };
        lut.insert(h.to_owned(), zh.to_owned());
    }
    Some(lut)
}

/// 由第 n 關原版 DAT（已解壓）產生 `apply_public.py` 的 `missNN.txt` 內容。沒有譯文表時回 `None`。
pub fn build_zh_briefing(n: u32, raw_dat: &[u8]) -> Option<String> {
    let lut = parse_table(public_json(n)?)?;
    let en = decode_sections(raw_dat);
    let mut out: Vec<String> = vec![
        format!("# 第 {n:02} 關任務簡報（繁體中文）— 由你的原版 MISS{n:02}.DAT 套用，個人用途"),
        "# 段 0/1 為成本整數（來自原版），段 2 起為譯文。".to_owned(),
        String::new(),
    ];
    out.extend(cost_lines(&en[0]).map(str::to_owned));
    out.push("|".to_owned());
    out.extend(cost_lines(&en[1]).map(str::to_owned));
    out.push("|".to_owned());
    for (i, sec) in en.iter().enumerate().skip(2) {
        if sec.trim_matches(py_isspace).is_empty() {
            continue;
        }
        out.push(lut.get(&hash_en(sec)).cloned().unwrap_or_else(|| "（未翻譯 / untranslated）".to_owned()));
        if i != 5 {
            out.push("|".to_owned());
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_known_values() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash_en("a"), "af63dc4c8601ec8c");
    }

    #[test]
    fn all_tables_parse() {
        for n in 1..=50 {
            let lut = parse_table(public_json(n).unwrap()).unwrap();
            assert!(!lut.is_empty(), "miss{n:02}");
        }
        assert!(public_json(51).is_none());
        assert!(public_json(0).is_none());
    }

    #[test]
    fn decode_pads_and_truncates() {
        let s = decode_sections(b"1\r\n2|3|x\x81y\0\0");
        assert_eq!(s.len(), 6);
        assert_eq!(s[0], "1\r\n2");
        assert_eq!(s[2], "x\u{fc}y");
        assert_eq!(s[5], "");
        assert_eq!(decode_sections(b"a|b|c|d|e|f|g")[5], "f");
    }

    #[test]
    fn synthetic_briefing_round_trip() {
        // 段落雜湊不在表內時寫「未翻譯」，價格行原樣保留
        let txt = build_zh_briefing(1, b" 100\r\n 200 \r\n|50\r\n|hello|||").unwrap();
        let lines: Vec<&str> = txt.lines().collect();
        assert_eq!(&lines[3..], ["100", "200", "|", "50", "|", "（未翻譯 / untranslated）", "|"]);
    }
}

/// 原版資料對拍：50 關產生的內容與 `apply_public.py` 的輸出逐位元組相同。
/// 需要 `FSR_SYND_DATA`，以及 `FSR_ZH_REF` 指向 `apply_public.py` 寫出的 `missNN.txt` 目錄；缺一就略過。
#[cfg(test)]
mod data_tests {
    use super::*;
    use fs_utils::io::dernc;
    use fs_utils::testdata::synd_data_dir;

    #[test]
    fn matches_apply_public_py() {
        let (Some(data), Some(reference)) = (synd_data_dir(), std::env::var_os("FSR_ZH_REF")) else {
            eprintln!("略過：沒有 FSR_SYND_DATA 或 FSR_ZH_REF");
            return;
        };
        let reference = std::path::PathBuf::from(reference);
        let mut untranslated = 0;
        for n in 1..=50u32 {
            let packed = std::fs::read(data.join(format!("MISS{n:02}.DAT"))).unwrap();
            let raw = if dernc::is_rnc_compressed(&packed) { dernc::unpack_to_vec(&packed).unwrap() } else { packed };
            let ours = build_zh_briefing(n, &raw).unwrap();
            let want = std::fs::read_to_string(reference.join(format!("miss{n:02}.txt"))).unwrap();
            assert_eq!(ours, want, "miss{n:02}");
            untranslated += ours.matches("（未翻譯").count();
        }
        assert_eq!(untranslated, 0, "有段落找不到譯文");
    }
}
