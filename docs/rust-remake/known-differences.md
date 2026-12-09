# Rust remake 與 C++ 參考版的已知差異

每列寫 C++ 怎麼做、Rust 怎麼做、理由。解出來而刻意不照做的放第一區；C++ 沒有對應、由 Rust 版自行決定的放第二區。

## 刻意不照做

| 項目 | C++ 參考版 | Rust remake | 理由 |
|---|---|---|---|
| 解析度分支 | 三條分支各自編譯，`kScreenHeight` 為 400 或 480 | 單一程式，`DisplayProfile`（classic／hd-crisp／hd-smooth）執行時選擇 | 一份程式碼涵蓋三種版面 |
| 亂數種子 | `srand(time)`、`mt19937(random_device)` | 預設同樣以時間為種子；對拍模式可指定固定種子 | 對拍需要可重現 |

## Rust 自有

| 項目 | 說明 |
|---|---|
| 主迴圈 | winit 由事件迴圈回呼驅動，`BaseApp::run` 的迴圈本體拆成「處理事件」與「每幀更新與繪製」兩個進入點，順序不變 |
| 繪圖 | SDL render target 改為記憶體畫布；縮放取樣採 SDL scale quality "0" 的像素中心最近鄰 |
| 音樂合成 | libADLMIDI 改為 `fs-opl`，音色讀玩家的 `SAMPLE.AD`／`SAMPLE.OPL` |
