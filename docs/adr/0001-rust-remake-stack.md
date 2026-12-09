# ADR 0001：Rust remake 的技術棧與授權

日期：2026-12-09。狀態：採用。

## 決定

| 項目 | 決定 |
|---|---|
| 授權 | GPL-3.0-or-later。Rust 版逐檔移植 FreeSynd 的 C++ 程式碼，屬衍生著作 |
| 放置 | `freesynd-cht` repo 的 `rust/` Cargo workspace，分支 `rust-remake` |
| 對齊版本 | 上游 `fa27909` 加 patches 00 到 07；三條解析度分支改成執行時的 `DisplayProfile` |
| 視窗與事件 | winit 0.30.13 |
| 繪圖 | 軟體繪製到 RGBA8 畫布，wgpu 31.0.1 上傳成貼圖後縮放呈現 |
| 音訊輸出 | cpal 0.18.2，混音器自寫 |
| 音樂 | `fs-opl`：XMI 解析、OPL3 模擬、執行時讀玩家原版的 AIL 音色庫，取代 libADLMIDI |
| Android | winit 的 `android-game-activity`（android-activity 0.6.1 的 GameActivity 後端） |

## 理由

- 使用者選定純 Rust 視窗與繪圖棧，交叉編譯不需要 C 相依的 SDL。
- 原版畫面是 8 位元索引色，640×400 或 640×480 的畫布用 CPU 繪製足夠快，GPU 只負責縮放與 letterbox。軟體畫布也讓 headless 測試與逐像素對拍不需要 GPU。
- GameActivity 提供 `TextInputState` 與軟鍵盤，命名畫面才有機會接系統中文輸入法；NativeActivity 沒有。實際能力由 Android 介面設計文件查證。
- libADLMIDI 是 C++ 函式庫，與純 Rust 的取向不合；它的 bank 19 本身取材自原版遊戲的音色檔，直接讀玩家自備的 `SAMPLE.AD`／`SAMPLE.OPL` 更忠實，repo 也不必內嵌任何音色資料。

## 代價

- C++ 版仰賴 SDL 的行為（事件語意、縮放取樣、混音音量曲線）要在 Rust 版自己重現，逐項在 known-differences 登記。
- `fs-opl` 的聲音不會與 libADLMIDI 逐樣本相同，驗收改用音符時序與音色對照。
