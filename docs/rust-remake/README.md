# 極道梟雄 Rust remake

把 FreeSynd 引擎（C++）逐模組移植成 Rust，支援 Linux、Windows、macOS、Android。原版遊戲資料仍由玩家自備，程式在執行時讀取。授權 GPL-3.0-or-later，決策見 [ADR 0001](../adr/0001-rust-remake-stack.md)。

## 範圍

| 項目 | 內容 |
|---|---|
| 對齊版本 | 上游 FreeSynd `fa27909` 加本 repo 的 patches 00 到 07：繁中、AI 正常／聰明、各項修正 |
| 解析度 | 三條 C++ 分支合併成執行時的顯示設定檔：`classic`（640×400）、`hd-crisp`（640×480 銳利）、`hd-smooth`（640×480 平滑） |
| 原版資料 | `.DAT`、`.XMI`、`SAMPLE.AD`／`SAMPLE.OPL` 執行時讀取，repo 與公開發行包不收 |
| 遊戲語言 | 英文、繁體中文，加上 Rust 自有的日文與簡體中文（`user.conf` 的 `language` 為 4、5、6、7，0 跟隨系統）；日文、簡體中文的任務簡報沒有譯文，顯示原版英文。法、義、德文沿用 C++ 版的語言檔（`language` 為 1、2、3）。對照見 [platforms.md](platforms.md)「遊戲語言」 |
| 不做 | 改遊戲規則、內嵌任何 EA 素材 |
| C++ 版的 bug | 預設照搬。使用者決定修正的（讀檔遺失第 9 格以後的幹員、自盡後畫成站姿、全隊陣亡統計成倍），Rust 修正，對拍用的 C++ 副本以補丁 0007 到 0009 套同樣修法，列在 `known-differences.md`「刻意不照做」 |

## crate 對照

| crate | C++ 來源 | 內容 |
|---|---|---|
| `fs-utils` | `utils/` | RNC 解壓、小端序檔案、設定檔、路徑、日誌、亂數 |
| `fs-engine` | `engine/`（不含 `system/sdl`、`sound/mixer`） | 畫布與貼圖、調色盤、sprite、tile、字型（含 CJK）、動畫、FLI、選單框架與 widget、音效與音樂管理 |
| `fs-kernel` | `kernel/` | 任務、地圖、行人、車輛、武器、射擊、AI、尋路、各 Manager |
| `fs-game` | `game/` | App、GameController、GameSession、全部遊戲畫面 |
| `fs-opl` | 取代 libADLMIDI | XMI、OPL3、AIL 音色庫 |
| `fs-platform` | `engine/src/system/sdl`、`engine/src/sound/mixer` | winit、wgpu、cpal 後端 |
| `fs-touch` | 無 | Android 觸控翻譯層：手勢到引擎事件的純狀態機（[android/ui-design.md](android/ui-design.md) 第 9 節） |
| `apps/freesynd` | `game/freesynd.cpp` | 桌面主程式 |
| `apps/freesynd-android` | 無 | Android cdylib |

依賴方向：`fs-utils` ← `fs-engine` ← `fs-kernel` ← `fs-game` ← apps；`fs-opl` 給 `fs-engine` 的音樂管理用；`fs-platform` 實作 `fs-engine::system::System`。

## 執行模型

```text
平台層（winit 事件迴圈）
  ├─ 輸入：winit 事件 → fs_engine::system::Event（畫布座標、C++ 鍵碼與修飾鍵語意）
  ├─ 每幀：App::frame(ticks) → MenuManager 處理 tick 與繪製 → Canvas
  ├─ 呈現：Canvas → wgpu 貼圖 → 整數倍縮放或填滿、letterbox
  └─ 音訊：cpal 回呼 → fs-engine 混音器（音效通道 + fs-opl 音樂）
```

畫面比例照上游 `SystemSDL::calculateGameViewport`：選單模式畫布固定 640×H，顯示成 4:3；戰場模式畫布寬高為視窗除以整數倍率 N。

## 驗證

| 層級 | 方法 |
|---|---|
| 工程 | `cargo test`、`cargo clippy -D warnings`、四平台建置 |
| 資料解碼 | C++ 參考版加 dump 工具輸出解碼結果的雜湊，Rust 測試對同一份玩家資料比對 |
| 畫面 | 兩邊輸出邏輯畫布，逐像素比對。選單：C++ 以實際時間執行，從 Xvfb 截 2× 視窗再降取樣（`rust/oracle/menu-pixels.sh`）。戰場與完整玩家路徑：兩邊讀同一份輸入腳本、以虛擬時鐘逐幀推進，C++ 由對拍補丁讀回遊戲貼圖（`rust/oracle/gameplay-pixels.sh`） |
| 模擬 | 固定種子，重現 glibc `random()` 與 libstdc++ 的 mt19937／`uniform_int_distribution`，逐 tick 比對任務狀態摘要 |
| 玩家路徑 | 主選單、簡報、隊伍選擇、戰場、結算、存讀檔，`rust/tests/play/` 的 01 到 07 共 100 張畫面與 C++ 逐像素相同 |
| 平台 | Linux 與 Windows（Wine）的封包畫布與開發版逐像素比對；macOS 以 osxcross 交叉編譯並做 Mach-O 靜態檢查，功能待 Mac 實機；Android 做 APK 靜態檢查、桌面觸控模擬，並在模擬器上走過匯入、選單、戰場、文字輸入（含注音組字）與生命週期，涵蓋 x86_64、arm64-v8a（ARM 轉譯）與 16 KB 分頁映像，原生 ARM 真機待做。細節見 [platforms.md](platforms.md) |

## 分期

| 期 | 內容 | 完成條件 |
|---|---|---|
| P0 | 骨架、建置映像、規範文件 | workspace 編譯通過 |
| P1 | `fs-utils`、圖形資料解碼、`fs-opl` | 解碼結果與 C++ 雜湊一致 |
| P2 | 平台層、主迴圈、選單框架 | Rust 版顯示主選單，與 C++ 畫布逐像素一致 |
| P3 | 全部非戰場畫面與 Manager | 可走到簡報與隊伍選擇 |
| P4 | 任務載入與地圖繪製 | 進戰場畫面與 C++ 一致 |
| P5 | 模擬：行人、AI、武器、尋路、目標 | 固定種子下任務狀態與 C++ 一致 |
| P6 | 音效與音樂 | 音效通道與音樂播放正常 |
| P7 | 四平台打包 | Linux AppImage、Windows zip、macOS .app、Android APK |
| P8 | Android 觸控介面 | 依 [android/ui-design.md](android/ui-design.md) 實作並真機驗證 |
| P9 | 對拍驗收 | 玩家路徑全通，差異都登記在 known-differences |

各期的剩餘項目記在 `docs/rust-remake/worklist.json`，以 `rust/docker/cargo.sh run -q -p fs-worklist -- check` 檢查。

## 文件

- [porting-guide.md](porting-guide.md)：命名、數值忠實度、錯誤處理、測試與建置規範。
- [known-differences.md](known-differences.md)：與 C++ 參考版的差異。
- [android/ui-design.md](android/ui-design.md)：Android 觸控操作設計。
- [platforms.md](platforms.md)：各平台建置與打包。
- `docs/adr/0001` 到 `0005`：技術棧與授權、kernel 物件模型、Android 輸入與版面、事件佇列、選單框架。
