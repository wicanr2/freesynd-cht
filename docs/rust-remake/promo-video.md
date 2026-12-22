# 推廣片：C++ 版與 Rust 版對照

同一款遊戲，左邊是 C++ 版極道梟雄（FreeSynd 中文化），右邊是 Rust remake。兩版吃同一份輸入腳本、同一個虛擬時鐘與亂數種子，畫面逐幀並排；接著是四項看得出差別的地方（三項 C++ 的顯示錯誤或 bug，一項配樂），最後是 Rust 版自有的顯示設定檔、平台與語言。

| 項目 | 內容 |
|---|---|
| 規格 | 1280 × 720、25 fps、H.264（yuv420p）、AAC 192 kbps 立體聲 |
| 長度 | 見「分鏡表」 |
| 成品 | `<syndicates>/.rs-cache/promo/out/極道梟雄-rust-vs-cpp.mp4`，同目錄有 `contact-sheet.png`、`storyboard.tsv`、`check.txt` |
| 腳本 | `rust/tools/promo/`：`make.sh` 總控，`capture.sh`、`assets.sh`、`compose.sh` 三段，`theme.sh` 設計 token，`scripts/` 推廣片專用的輸入腳本，`Dockerfile` 合成映像 |
| 映像 | `freesynd-rs-video:1`（ffmpeg 7.1、ImageMagick 7.1、Noto CJK 含 extra 字重、Python 3.12，基底 `python:3.12-slim`）；另用既有的 `freesynd-build`、`freesynd-rs-build`、`freesynd-wine` |

## 重跑

```
rust/tools/promo/make.sh                      # 擷取、素材、合成三段全跑
rust/tools/promo/make.sh assets compose       # 只重做素材與合成（改字幕、版面時）
rust/tools/promo/capture.sh sync ae           # 只重拍某幾個擷取步驟
PROMO_SIDES=cpp rust/tools/promo/capture.sh sync fail   # 只跑 C++ 那一邊
```

先決條件：C++ repo `<syndicates>/freesynd`、原版資料 `<syndicates>/freesynd/synd-data`、`.rs-cache/dist/` 的 AppImage 與 Windows zip、`.rs-cache/cpp-oracle-hd480/` 的 conan 與 libADLMIDI 快取（建 C++ 副本時複製過來，建置不連網）。`freesynd-rs-video:1` 不存在時 `make.sh` 會自動建置，apt 需要網路。

所有容器 `--cpus 2`（`FSR_CPUS`），cargo 用 `--tgt promo`，ffmpeg 一律 `-threads 2 -preset veryfast`。輸出全部在 repo 外，含原版畫面與音樂，不進版控。

## 三段 pipeline

### 擷取（`capture.sh`）

| 步驟 | 內容 | 輸出 `cap/` |
|---|---|---|
| `cpp-build` | `rust/oracle/build-cpp.sh --game`：commit 3370af7（hd/640x480），`ORACLE_PATCHES="0001 0003 0004"`，建在 `.rs-cache/cpp-oracle-promo/` | |
| `sync` | `rust/tests/play/06-gameplay-success.txt`，兩邊每 2 幀存一張 | `sync/{rs,cpp}/{m,g,p,s}/` |
| `fail` | `07-gameplay-failure.txt`，開槍自盡前後逐幀、結算每 50 幀 | `fail/{rs,cpp}/{k,d}/` |
| `profiles` | Rust `classic`（`scripts/classic.txt`）與 `hd-smooth`（`06-gameplay-success-hd-smooth.txt`） | `profiles/` |
| `lang` | Rust 英文、繁體中文、日文、簡體中文（`scripts/lang.txt`） | `lang/{en,zh,ja,sc}/` |
| `platforms` | `.rs-cache/dist` 的 AppImage 與 Windows zip（Wine）跑 `04-accept-mission.txt`，與 `rust/packaging/verify-desktop.sh` 同樣的執行方式；開發版以 `play.sh --tgt promo` 跑同一份腳本，`report.txt` 記兩個封包對開發版的 AE | `platforms/{linux,windows,dev}/`、`platforms/report.txt` |
| `android` | 收 `.rs-cache/promo-src/android/` 的 `menu.mp4`、`battle.mp4`，轉成 25 fps（選單段 1.75 倍速），抽一格給四平台 | `android/` |
| `audio` | 兩邊跑 `scripts/audio-game.txt` 進第 1 關戰場，錄戰場音樂 | `audio/{cpp,rs}-game.wav` |
| `ae` | `sync` 每對影格的 AE | `sync/ae.txt` |

同步影格的做法：

- `derive` 由原腳本產生衍生腳本：保留輸入指令，去掉原有的 `dump` 與 `exit`，在指定範圍每隔 1 或 2 幀插入 `dump /out/<子目錄>/f<幀號>.png`，最後在結束幀 `exit`。每幀 20 毫秒，每 2 幀一張就是 25 fps 的原速影格，每幀一張以 25 fps 播放就是 0.5 倍速。
- Rust 端是 `rust/docker/play.sh --tgt promo --profile hd-crisp`，dump 存畫布加游標的 PNG。C++ 端照 `rust/oracle/gameplay-pixels.sh` 的方式在 `freesynd-build` 的 Xvfb 內執行，補丁 0004 以 `SDL_RenderReadPixels` 讀回遊戲貼圖，存成 `<檔名>.ppm`。檔名都以幀號命名，合成時兩邊以幀號對齊。
- C++ 副本只套 0001、0003（亂數種子可指定）與 0004（腳本驅動）。0002 只影響第 32、34 關，0005 到 0009 是把 C++ 的中文顯示錯誤與三個 bug 改成 Rust 的修法，推廣片要拍 C++ 原本的樣子，所以都不套。對拍用的 `.rs-cache/cpp-oracle`、`cpp-oracle-hd480` 不動。

錄音的做法：

- C++：SDL 的 disk 音訊驅動，`SDL_DISKAUDIODELAY=0`，混音結果以全速寫成 44100 Hz、S16、立體聲的原始檔。
- Rust：容器沒有音訊裝置。`ALSA_CONFIG_PATH` 指向 `cap/audio/rs/asound.conf`，把預設裝置換成 `plug` 接 `file` 外掛（slave 為 `null`），寫成 S16、立體聲的原始檔。引擎不改。cpal 在這個裝置上選 48000 Hz（日誌「音訊輸出 48000 Hz」），`file` 的格式也定在 48000 Hz，`plug` 就不重新取樣；合成時兩邊再以 `aresample` 統一成 44100 Hz。
- 兩邊的音訊都以全速產生，與畫面時間無關。腳本進戰場後不再輸入，沒有選取幹員的語音，戰場段落只有音樂。`silencedetect`（-60 dB、2 秒）找最後一段靜音的結尾當作戰場音樂的起點，從那裡取 150 秒（夠鋪全片，配樂不必循環），原始檔隨即刪除。

### 素材（`assets.sh`）

背景、字卡、左右分割的框架層（上方標籤列、下方字幕列）、字幕條，以及靜止段落的整張畫面。實機畫面一律最近鄰縮放，不重繪任何遊戲美術。字幕的 AE 張數讀 `cap/sync/ae.txt`。文字超過畫面寬度時腳本中止，字幕不會被裁。

### 合成（`compose.sh`）

每段各自編成無聲 H.264，以幀數計長度；`concat` 串接後鋪配樂。實機影格段落把兩串 640 × 480 影格以 1:1 放在 (0, 80) 與 (640, 80)，右上角是遊戲幀號讀數（`drawtext` 的 `n × 間隔 + 起始幀`）。配樂段落兩邊放同一幀的戰場畫面，播放中的一邊框線加亮並疊上 `showwaves` 即時波形。

配樂：全片用 Rust 版錄到的第 1 關戰場音樂，從曲首連續播放、不循環，錄音不夠長時 `compose.sh` 中止；音軌以 `apad` 再 `atrim` 對齊視訊長度，不用 `-shortest`。差異 4 的兩段換成 C++ 與 Rust 各自的錄音，都從曲首起 8.6 秒。三者套同一個增益（讓 Rust 錄音平均音量到 -17 dB），兩版之間的音量差照實保留，最後以 `alimiter` 壓在 -1 dBFS 以下。

## 設計

`theme.sh` 的色票從本作畫面萃取（方法寫在檔頭，`assets.sh theme-check` 可重跑）：

| Token | 值 | 來源 |
|---|---|---|
| `BG_DEEP` | `#051A00` | 簡報畫面像素數最多的黑綠 |
| `BG_LITE` | `#154F05` | 選單的次深綠 |
| `ACCENT` | `#60FF25` | 選單框線的螢光綠 |
| `TEXT` | `#DFFFFF` | 最亮的非白文字色 |
| `DIM` | `#82AA34` | 戰場面板的淺綠 |
| `AMBER`、`ALERT` | `#E3DB28`、`#FF3C08` | 戰場文字的黃（C++ 標籤）、戰場紅（差異卡） |

與過去兩部推廣片的差異：

| 項目 | 魔法大帝 | 魔法師西蒙 | 本片 |
|---|---|---|---|
| 配色 | 深紫鎏金 | 羊皮紙暖木 | 黑綠底、螢光綠線，取自遊戲選單的夜視綠 |
| 字體 | 襯線（Noto Serif CJK） | 襯線 | 無襯線 Black 字重標題、等寬讀數（科幻、賽博題材） |
| 母題 | 鎏金浮雕標題 | 羊皮紙捲軸 | CRT 掃描線、HUD 四角括號、左右分割中線、幀號讀數 |
| 敘事骨架 | 截圖輪播 | 工程敘事（骨架 A） | 前後對照（骨架 D）為主，穿插實機影格（骨架 E） |
| 節奏 | 每張截圖 6 到 8 秒 | 快切、對白卡 | 實機影格照遊戲原速連續播放（自盡段 0.5 倍速）；章節字卡 3 秒，標題與結尾 8 秒 |

## 分鏡表

總長 149.68 秒（3742 幀）。段落長度以幀數計，`compose.sh` 每次合成都重寫 `out/storyboard.tsv`。

| 段落 | 起（秒） | 迄（秒） | 內容 |
|---|---|---|---|
| 01 title | 0.00 | 8.00 | 標題卡「極道梟雄」，底圖是壓暗的 Rust 戰場畫面 |
| 02 sync-menu | 8.00 | 19.80 | 並排實機：標題、主選單、地圖、簡報、隊伍、載入、進戰場（第 2 到 590 幀，原速）。字幕：同一份輸入、同一個種子、每幀 20 毫秒，295 幀 AE = 0 |
| 03 sync-game | 19.80 | 29.44 | 並排實機：置中、上車、下車、開槍、任務完成（第 2790 到 3270 幀）。241 幀 AE = 0 |
| 04 sync-fli | 29.44 | 40.04 | 並排實機：成功動畫到結算（第 3272 到 3800 幀）。動畫 239 幀相同，最後 26 幀是結算畫面 |
| 05 stat | 40.04 | 45.04 | 數據卡「AE = 0」：對拍腳本 01 到 07 的 100 張畫面與本片擷取的張數 |
| 06 diff | 45.04 | 48.04 | 章節字卡「差異」 |
| 07 debrief | 48.04 | 52.52 | 差異 1：結算畫面，C++ 的中文列疊在一起 |
| 08 debrief-zoom | 52.52 | 57.00 | 差異 1：任務統計十列放大兩倍 |
| 09 tint | 57.00 | 63.00 | 差異 2：任務後的主選單，C++ 中文沿用戰場提示的黃色 |
| 10 tint-debrief | 63.00 | 68.00 | 差異 2：全隊陣亡後的結算，C++ 標題近乎黑色 |
| 11 suicide | 68.00 | 74.28 | 差異 3：開槍自盡，裁 320 × 240 放大兩倍、0.5 倍速（第 3360 到 3516 幀） |
| 12 music-cpp | 74.28 | 82.88 | 差異 4：同一首戰場配樂，C++ libADLMIDI 8.6 秒，左邊框線加亮並疊即時波形 |
| 13 music-rs | 82.88 | 91.48 | 差異 4：Rust fs-opl 8.6 秒，右邊加亮 |
| 14 rust | 91.48 | 94.48 | 章節字卡「Rust 版自有」 |
| 15 profiles | 94.48 | 102.48 | classic、hd-crisp、hd-smooth 三格實機畫面 |
| 16 platforms | 102.48 | 110.48 | Linux AppImage、Windows zip 兩格實機畫面（對開發版 5/5 張 AE = 0），Android 一格模擬器錄影，macOS 一格文字方塊 |
| 17 android-menu | 110.48 | 121.80 | Android 模擬器錄影，1.75 倍速：主選單、地圖、簡報、隊伍選擇到戰場 |
| 18 android-battle | 121.80 | 133.68 | Android 模擬器錄影，原速：全選、點地面移動、拖曳捲動、選手槍、長按開火 |
| 19 lang | 133.68 | 141.68 | 繁中、英文、日文、簡中四格實機的隊伍選擇畫面 |
| 20 end | 141.68 | 149.68 | 結尾卡，底圖是壓暗的 Rust 戰場畫面 |

配樂：01 到 11 與 14 到 20 是 Rust 版錄到的戰場音樂（11 結束時淡出、14 起接續），12、13 換成兩版各自的錄音，最後 3 秒淡出。

## 差異段落的選擇

`docs/rust-remake/known-differences.md` 裡畫面上看得出、而且能以腳本重現的項目：

| 項目 | 片中呈現 | 來源影格 |
|---|---|---|
| 結算畫面的中文列 | 左邊十列中文疊在一起，右邊可讀；再裁左上 320 × 240 放大兩倍 | `sync/*/p/f03800` |
| 戰場字型的 CJK 色調 | 任務結束、存檔後回到主選單，左邊標題與選項沿用戰場最後一則提示的黃色，右邊恢復原色；全隊陣亡後的結算，左邊標題「任務檢討」近乎黑色 | `sync/*/s/f04520`、`fail/*/d/f04900` |
| 開槍自盡的死亡動畫 | Ctrl+D 前後逐幀（第 3360 到 3516 幀），裁幹員所在的 320 × 240 放大兩倍，0.5 倍速。左邊手持武器的幹員死後在地圖與幹員面板都畫成站姿 | `fail/*/k/` |
| 音樂 fs-opl 與 libADLMIDI | 同一首戰場配樂各 8.6 秒 | `audio/{cpp,rs}-game.wav` |

沒有入片的項目與原因：

- 全隊陣亡後的結算統計：`07-gameplay-failure.txt` 沒有擊殺任何行人，C++ 重複結算後的數字仍是 0。以英文介面（language 4）跑同一份衍生腳本，第 4900 到 5200 幀的結算七張兩邊 AE 都是 0。要拍得另寫一份先擊殺再全隊陣亡的腳本。
- 讀檔時冷凍艙第 9 格以後的幹員：需要先說服到第 9 名以上的幹員再存讀檔，現有腳本走不到。

## Android 錄影

`scripts/android-clips.sh` 在模擬器容器內執行，以 `adb shell input` 送觸控、`screenrecord` 錄 1600×720。

```
export FSR_EMU_SHARE=<共用資料夾>
rust/packaging/android-emu.sh start
rust/packaging/android-emu.sh adb install -r /apk/極道梟雄-rust-完整版-android.apk   # 裝好後啟動一次
cp rust/tools/promo/scripts/android-clips.sh "$FSR_EMU_SHARE"/
rust/packaging/android-emu.sh sh /share/android-clips.sh
cp "$FSR_EMU_SHARE"/clips/*.mp4 <syndicates>/.rs-cache/promo-src/android/
rust/tools/promo/capture.sh android
```

## 驗收

`compose.sh` 最後寫 `out/check.txt`：`ffprobe` 的視訊與音訊長度、`volumedetect` 的平均與峰值；並從 8 個段落（01、03、07、10、11、13、16、19）各取中段一幀做成 `out/contact-sheet.png`，逐格檢查標題清晰、字幕沒被裁、左右標示正確、版面有變化。

## 著作權

片中的遊戲畫面與音樂來自玩家自備的原版資料（EA 著作權），只供本機保存與內部展示。要公開發布前，由使用者決定是否改用授權曲或自有素材。
