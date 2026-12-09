// SPDX-License-Identifier: GPL-3.0-or-later
//! FLI 對拍：以玩家自備的原版資料跑 [`FliPlayer`]，與 C++ 參考版的逐格雜湊（`rust/oracle/expected/fli-*.json`）比對。
//!
//! 原版資料（環境變數 `FSR_SYND_DATA`）或 json 缺少時略過並印出原因。雜湊格式見 `rust/oracle/README.md` 的 fli 一節：
//! `decodeFrame` 回傳的影格編號對應「索引畫面 320×200 位元組」接「調色盤 RGBA 1024 位元組」的 SHA-256。
//! 這個檔案只含雜湊的比對邏輯，不含原版資料。

use serde_json::Value;

use crate::gfx::palette::palette_to_rgba_bytes;
use crate::gfx::testutil::{oracle_case, sha256_hex};
use crate::menus::fli_player::FliPlayer;

/// 參考版收錄的 22 個 FLI。
const FLI_FILES: [&str; 22] = [
    "intro", "mtitle", "mscrenup", "mgamewin", "mendlose", "mlosegam", "moption", "mbrief", "mconfup", "mdebrief",
    "mresrch", "mselect", "mlosa", "mmap", "moptout", "mbrieout", "mconfout", "mdeout", "mresout", "mselout",
    "mlosaout", "mmapout",
];

#[test]
fn oracle_fli_frames() {
    let mut checked_files = 0;
    let mut checked_frames = 0;
    let mut diffs: Vec<String> = Vec::new();
    // 所有影格雜湊串起來再算一次，報告用
    let mut all = String::new();
    for name in FLI_FILES {
        let json_name = format!("fli-{name}.json");
        let Some((paths, json)) = oracle_case(&json_name) else { return };
        let get_i = |k: &str| json.get(k).and_then(Value::as_i64).unwrap_or_else(|| panic!("{json_name} 缺少 {k}"));
        let file = format!("{name}.dat");

        // 與 dump 相同：調色盤先設成不透明黑（FliPlayer::new 的初值就是）
        let mut p = FliPlayer::new();
        assert!(p.load_fli_data(&paths, &file), "{file} 載入失敗");
        let hdr = p.header();
        let (frames, w, h) = (hdr.num_frames as i64, hdr.width as i64, hdr.height as i64);
        if (frames, w, h) != (get_i("frames"), get_i("width"), get_i("height")) {
            diffs.push(format!("{file} 檔頭：得到 {frames} {w}×{h}"));
        }

        let mut decoded = 0i64;
        let mut end = "exhausted";
        while p.has_frames() {
            let (idx, _) = p.decode_frame();
            if idx == -1 {
                end = "invalid_chunk";
                break;
            }
            decoded += 1;
            let mut bytes = p.frame_pixels().to_vec();
            bytes.extend_from_slice(&palette_to_rgba_bytes(p.palette()));
            let got = sha256_hex(&bytes);
            let want = json.get(&idx.to_string()).and_then(Value::as_str).unwrap_or("(缺)");
            checked_frames += 1;
            all.push_str(&got);
            if got != want {
                diffs.push(format!("{file} 第 {idx} 格：得到 {got}，預期 {want}"));
            }
        }
        if decoded != get_i("decoded") {
            diffs.push(format!("{file} decoded：得到 {decoded}，預期 {}", get_i("decoded")));
        }
        let want_end = json.get("end").and_then(Value::as_str).unwrap_or("");
        if end != want_end {
            diffs.push(format!("{file} end：得到 {end}，預期 {want_end}"));
        }
        checked_files += 1;
    }
    eprintln!(
        "FLI 對拍：{checked_files} 個檔、{checked_frames} 格，不一致 {} 項；全部影格雜湊的 SHA-256 = {}",
        diffs.len(),
        sha256_hex(all.as_bytes())
    );
    assert!(
        diffs.is_empty(),
        "FLI 與 C++ 參考版不一致，前 20 項：\n{}",
        diffs.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}
