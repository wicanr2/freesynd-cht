# ADR 0003：Android 的輸入後端、命名輸入與戰場版面

日期：2026-12-09。狀態：採用。設計細節見 [`docs/rust-remake/android/ui-design.md`](../rust-remake/android/ui-design.md)，以下回應該文件第 11 節的未決問題。

## 決定

| 問題 | 決定 | 理由 |
|---|---|---|
| Activity 後端 | GameActivity（android-activity 0.6.1，AAR 4.4.0），Gradle 加一個 Kotlin 膠合類別 | NativeActivity 收不到組字；檔案選擇、inset、命名對話框都需要 Java 端 |
| minSdk | 26（Android 8.0） | cpal 的 Android 後端走 AAudio，需要 API 26 |
| 命名輸入 | Kotlin 端 `AlertDialog` 加 `EditText`，確定後把字串交回引擎，翻譯層逐字送 `KeyDown(Text)` | winit 0.30 在 Android 不發 `Ime` 事件，這條路不依賴它 |
| 戰場畫布 | 保留 C++ 的「戰場視野擴張到可用區域」。Android 的可用區域是螢幕扣掉兩側停靠的控制列，`viewport::calculate` 改吃這個內縮後的矩形 | 桌面行為與 C++ 相同；手機控制列不遮地圖 |
| 地圖長按開火 | 預設開啟，設定可關 | 單手操作需要；誤觸代價由設定緩解 |
| 命名字集 | 維持 CJK 點陣字型的 `charset.txt` 範圍，字集外的字在輸入對話框即時提示 | 字型由字集產生；擴充字集是獨立工作 |
| 名稱長度 | 存檔格式照 C++（16 位元組），不改 | 存檔相容；截斷行為登記在 known-differences |
| 任務中途進度保護、畫布內組字、實體鍵盤滑鼠手把、4:3 平板上下黑邊、存檔匯出 | 本期不做 | 與 C++ 版行為一致或屬新功能 |

## 待真機驗證

android-activity 0.6.1 與 winit 0.30.13 的組合、返回手勢與邊緣保護、`Focused(false)` 是否送出。列在 Android 分期第 1 期。
