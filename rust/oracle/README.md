<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# C++ 參考版對拍資料

C++ 參考版（`~/syndicates/freesynd` commit `6f34330`）加上本目錄的 dump 工具，對玩家自備的原版資料輸出解碼結果的 SHA-256。Rust 測試讀 `expected/*.json`，對同一份資料比對。

`expected/` 只放雜湊、尺寸與數量，不放任何原版資料的位元組、圖片或文字。

## 檔案

| 路徑 | 內容 |
|---|---|
| `build-cpp.sh` | 在 `freesynd-build` 映像內從 `git archive 6f34330` 建 C++ 參考版與 dump 工具，輸出在 `~/syndicates/.rs-cache/cpp-oracle/` |
| `cpp/*.cpp`、`cpp/*.h` | dump 工具 `oracle_dump`，連結參考版的 `fs_utils`、`fs_engine`。kernel 的對拍之後追加，再連結 `fs_kernel` |
| `cpp/CMakeLists.txt`、`cpp/oracle_include.cmake` | 以 `CMAKE_PROJECT_FreeSynd_INCLUDE` 掛進參考版的頂層專案，不修改參考版原始碼 |
| `run-dump.sh` | 掛上原版資料執行 dump，寫 `expected/*.json` 與 `expected/dump.log` |
| `expected/*.json` | 雜湊 |
| `expected/dump.log` | dump 的 stdout：數量、零尺寸 sprite 清單、FLI 檔案結構統計。只有數字，不含資料 |

原版檔案 RNC 解壓後的雜湊另見 `../crates/fs-utils/tests/fixtures/rnc_oracle_sha256.txt`。

## 建置與執行

```
rust/oracle/build-cpp.sh [--asan]     # 建 oracle_dump；--asan 另建 AddressSanitizer 版
rust/oracle/run-dump.sh               # 寫 expected/
rust/oracle/run-dump.sh --asan        # 用 ASan 版跑一遍，只看 stderr 有沒有越界讀取，不寫 expected/
```

- 映像沿用 `freesynd-build:latest`，不新建。
- 只有 conan install（下載 cli11、crcpp、utfcpp 三個純標頭套件）用 `--network bridge`，其餘容器一律 `--network none`。libpng 用映像內系統版，與參考版既有建置一致。Catch2 不裝（`BUILD_TESTING=OFF`）。
- 參考版的 `engine/extern` 要用 FetchContent 抓 libADLMIDI。腳本改用本機既有 clone 的同一個 commit（`git archive`，唯讀），以 `FETCHCONTENT_SOURCE_DIR_LIBADL` 指過去，建置階段不連網。本機沒有這份 clone 時，設 `ORACLE_ALLOW_NET_FETCH=1` 才會從 GitHub 取。
- 建置型態為 Release（`NDEBUG`，assert 不執行），與發行的遊戲相同。
- `run-dump.sh` 用兩種 `ORACLE_FILL`（0x00、0xAA，讓所有 `new` 出來的記憶體先填該位元組）各跑一次，輸出完全相同才寫入 `expected/`。不同表示雜湊依賴參考版未初始化的記憶體，腳本以 3 結束。

## 做法

dump 工具呼叫參考版自己的 `SpriteManager`、`Sprite::loadSprite`、`TileManager`、`AnimationManager`／`OriginalFilesAnimationLoader`、`LogoManager`、`FliPlayer`、`SoundManager::loadSounds`，不重寫解碼。`System`、`FSTexture`、`Audio` 換成假實作，在參考版把緩衝區交給 SDL 或混音器的那一刻攔下來算雜湊，所以不開視窗、不初始化 SDL。

## 雜湊格式

所有雜湊都是小寫十六進位 SHA-256。「索引像素」指每像素一個位元組的調色盤索引，列優先、列與列之間沒有填充，透明為 255。

| 檔案 | 鍵 | 值 |
|---|---|---|
| `palettes.json` | `mselect.pal`、`hpal01.dat` 到 `hpal05.dat` | 256 色轉成 C++ `fs_eng::Palette` 後，依序寫 R、G、B、0xFF 共 1024 位元組的雜湊 |
| `sprites-mspr-0.json`、`sprites-mfnt-0.json`、`sprites-hspr-0.json` | `count`；每個 sprite 編號 | `"<寬>x<高>:<索引像素雜湊>"` |
| `tiles.json` | `count`；每個 tile 編號；`not_alpha` | tile 為 `"<Tile::EType 數值>:<64×48 索引像素雜湊>"`；`not_alpha` 為 256 字元的 `0`／`1` 字串 |
| `animations.json` | `anims`、`frames`、`elements`；`tables`；`table_anims`、`table_frames`、`table_elements` | 數量；表格雜湊 |
| `fli-<檔名去副檔名>.json` | `frames`、`width`、`height`、`decoded`、`end`；每個影格編號 | 影格雜湊 |
| `logos.json` | `count`；每個 logo 編號 | 32×32 索引像素雜湊 |
| `sounds-<tab 檔名去副檔名>.json` | `count`、`entries`、`base`、`skipped`；每個樣本編號 | `"<樣本位元組數>:<SHA-256>"` |
| `kernel-missions.json` | `missionNN.<類別>`：`NN` 為 `01` 到 `50`，類別依序 `map`、`peds`、`vehicles`、`statics`、`weapons`、`sfx`、`objectives` | `"<行數>:<SHA-256>"`。雜湊對象是該類別的欄位摘要文字，每個物件一行、`名稱=值` 以空白分隔、行尾 `\n`，欄位與順序由 `../crates/fs-kernel/src/model/mission_dump.rs` 定義。取樣點在 `MissionManager::loadMission(n)` 回傳後（含 `setSurfaces` 對行人 z 的修正）、`Mission::start` 之前。前置狀態：新遊戲（`WeaponManager::reset`、`ModManager::reset`、`AgentManager::reset(false)`，小隊是前 4 名幹員），載入前 `srand(n)`，語言英文 |
| `kernel-missions.json` | `totals` | 50 關各類別行數的合計，依上列類別順序以 `,` 連接（Rust 目前值 `50,6725,194,5242,2076,400,100`） |
| `kernel-path.json` | `missionNN.path`、`missionNN.dir`：`NN` 為 `01` 到 `50` | `"<行數>:<SHA-256>"`，dump 工具尚未實作。雜湊對象的文字格式與 `../crates/fs-kernel/src/model/ped_pathfinding.rs` 的 `cross_check_with_reference_version` 相同：`path` 每個情境一行 `P <initMovementToDestination 回傳> <speed> <dest_path_ 點數> \| <tx ty tz ox oy oz>, ...`，接著每次 `doMove` 一行 `T <次序> <回傳> <tx ty tz ox oy oz> <dir> <speed> <dest_path_ 點數>`，直到 `dest_path_` 為空或 400 次；`dir` 每次 `moveToDir` 一行 `M <次序> <遮罩> <tx ty tz ox oy oz> <dir> \| <dir_move 的 dir_orig dir_last dir_closest dir_closer dir_modifier modifier_value on_new_tile> \| <dist>`，每個情境最後一行 `R <rand()>`。C++ 在 `moveToDir` 起點不可走時以 `printf` 印出的兩行不計。取樣點與前置狀態同 `kernel-missions.json`。情境以 `lcg`（`s = s * 1664525 + 1013904223`，取 `s >> 8`，種子為 `n`）抽出：`path` 16 個，起點為 `peds_` 中 health 大於 0 且不在車上的行人，目的地為 `mdpoints_` 中 `bfNodeDesc` 含 `m_fdWalkable` 的 tile 加上 0 到 255 的偏移，`doMove` 的 elapsed 從 `{16, 33, 50, 100, 125, 250, 1000}` 抽；`dir` 8 個，各連續呼叫 12 次，參數抽法同上述測試（`bounce` 為假時 `dir_modifier` 設 0，避開 C++ 不會結束的情況）。每個情境前把該行人的位置、方向、速度、`dest_path_`、`state_` 還原為載入時的值 |

### palettes

- `mselect.pal`、`hpal0N.dat` 的轉換是 `(v << 2) | (v >> 4)`，存進 `uint8_t`。FLI 內嵌調色盤的轉換不同，是 `(v << 2) | (v & 3)`。
- 參考版在 `mselect.pal`、`hpal0N.dat` 這兩條路徑沒有設 `FSColor::a`（未初始化），`FSTextureSDL::setPalette` 才把 alpha 寫成 0xFF。FLI 路徑則直接寫 0xFF。雜湊一律用 alpha = 0xFF。
- 所有調色盤檔的分量最大值都是 63，沒有截斷的情形。
- 遊戲用 `hpal01.dat` 到 `hpal05.dat`（`TileManager::setPalette(id)`）。`HPALETTE.DAT` 參考版不讀，不收。

### sprites

- tab 檔每筆 6 位元組：偏移（u32）、寬（u8）、高（u8）。`count` 是 tab 長度除以 6。
- `mspr-0`、`mfnt-0` 為 RLE 格式，`hspr-0` 為區塊格式，與遊戲內建構 `SpriteManager` 的參數相同。
- 雜湊範圍是 `寬 × 高`，不含 `Sprite::stride()` 為了對齊 8 而補的欄位。
- 寬或高為 0 時參考版沒有像素，雜湊取空輸入（`e3b0c442...b855`）。目前資料有 `mspr-0` 的 #0、#83，`mfnt-0` 的 #0，`hspr-0` 的 #0、#1521、#1682。
- 每個 sprite 同時比對了 `Sprite::loadSprite` 直接解出的像素與 `SpriteManager` atlas 內同位置的區塊，全部相同，沒有 sprite 被打包到 atlas 外。

### tiles

- 資料來源是 `col01.dat`（類型）與 `hblk01.dat`（像素）。類型值是 `toTileType` 的結果，檔內不認得的值為 0。
- 像素取自 `TileManager::loadTiles()` 建出的 16×16 tileset。`copyTilePixelsToBuffer` 已把每個 tile 上下翻轉，第 0 列是畫面最上列。
- `not_alpha` 是 `Tile::notTransparent()`。參考版算式的索引寫成 `h * kTileHeight + w`（應為 `kTileWidth`），目前資料上結果與「確實有非透明像素」一致，全透明的 5 個 tile 為 `0`。
- 子 tile 偏移小於 `kTileHeaderLength`（6144）時整個子 tile 留為透明。

### animations

- 資料來源 `HELE-0.ANI`、`HFRA-0.ANI`、`HSTA-0.ANI`，數量為 elements 10486、frames 8948、anims 1970。
- `tables` 的編碼：先 `firstFramePerAnim_`（u16 擴成 i32），再 `frames_` 每筆 `firstElement`、`width`、`height`、`flags`、`nextFrame`，再 `elements_` 每筆 `sprite`（已除以 6）、`off_x`、`off_y`、`flipped`（0／1）、`nextElement`，全部寫成小端序 i32 串接。
- `table_anims`、`table_frames`、`table_elements` 是三段各自的雜湊，只用來定位差異，`tables` 不是它們的雜湊。
- 參考版的 `checkLoadIsOk()` 通過。載入器裡 `sprite % 6 == 0` 的 assert 在 Release 不執行，直接檢查原始檔，沒有違反的筆。

### fli

dump 的迴圈與 `FliMenu::handleTick` 相同：`hasFrames()` 為真就呼叫 `FliPlayer::decodeFrame()`，回傳 -1 就停。

| 欄位 | 內容 |
|---|---|
| `frames`、`width`、`height` | FLI 檔頭 |
| `decoded` | `decodeFrame` 回傳非 -1 的次數 |
| `end` | `exhausted`：`hasFrames()` 變成假而停。`invalid_chunk`：某次 `decodeFrame` 回傳 -1 而停 |
| 影格編號 | `decodeFrame` 的回傳值（從 0 起，目前資料都是連續編號）。值是「索引畫面 320×200 位元組」接「調色盤 RGBA 1024 位元組」的雜湊，取的是 `FliPlayer` 交給 `FSTexture::updateStreamingTexture` 的那一份 |

收錄 22 個檔，來源是 `game/menus/gamemenufactory.cpp` 的 `createFliMenu`、`getShowAnimation`、`getLeaveAnimation`（編輯器只用 `mscrenup.dat`，已在內）。`addFliDesc` 用的 `intro.dat`、`mtitle.dat`、`mscrenup.dat`、`mgamewin.dat`、`mendlose.dat`、`mlosegam.dat`；`getShowAnimation` 的 `moption`、`mbrief`、`mconfup`、`mdebrief`、`mresrch`、`mselect`、`mlosa`、`mmap`；`getLeaveAnimation` 的 `moptout`、`mbrieout`、`mconfout`、`mdeout`、`mresout`、`mselout`、`mlosaout`、`mmapout`。`mlosegam.dat` 在 `createFliMenu` 外層條件（只含 `kMenuIdFliSuccess` 與 `kMenuIdFliFailedMission`）下不會成立，遊戲實際不播，仍收錄。參考版其他位置沒有別的 FLI。

### logos

`mlogos.dat` 解壓後 40960 位元組，是 40 個 32×32 的 logo。參考版只有這一份像素，沒有另外的小 logo。`draw(big = true)` 是 SDL 把同一份放大兩倍，不屬於解碼，所以每個 logo 只有一個雜湊。

### sounds

- 樣本是 `Sound::loadSound` 收到的位元組，已含參考版對取樣率位元組的改寫（見下節）。
- `SOUND-0`、`SOUND-1` 載入同一個向量，`ISNDS-0`、`ISNDS-1` 載入另一個向量。樣本編號是該向量內的索引（`InGameSample` 的值也是這個索引），所以 `sounds-sound-1.json` 的編號接在 `sounds-sound-0.json` 之後，`base` 為該檔第一個樣本的編號。
- 參考版略過大小 ≤ 144 的 tab 項目，所以編號與 tab 內的筆序不同。`skipped` 是被略過的 tab 筆序（從 0 起），`entries` 是載入迴圈走過的筆數。
- 目前資料：`sound-0` 28 筆載入 20、`sound-1` 13 筆載入 13、`isnds-0` 18 筆載入 18、`isnds-1` 17 筆載入 16。各 dat 檔長度等於樣本長度總和。

## 參考版行為備註

給 Rust 移植者，都來自對原始碼與實際資料的觀察。

| 項目 | 行為 |
|---|---|
| FLI 影格數 | 每個檔的 `0xF1FA` 影格標頭都是檔頭 `frames` 加 1，多的是環回影格，檔案剛好在它之後結束。`FliPlayer` 每個 `0xF1FA` 讓計數減 1，解完檔頭宣告的影格數就停，環回影格不解。解最後一個影格時會讀到環回影格的標頭才停下來，所以沒有越界讀取 |
| FLI 區塊 | `decodeFrame` 不使用影格標頭的 size 與 `numChunks`（`mendlose.dat` 有 1 個影格的 `numChunks` 與實際子區塊數不同，不影響結果）。只處理類型 4、7、15。接在別的區塊後面的不明類型會讓 `decodeFrame` 回傳 -1。資料裡只出現這三種 |
| FLI 空影格 | `intro.dat` 有 75 個、`mendlose.dat` 有 23 個沒有子區塊的影格，仍會送出畫面（內容與前一格相同） |
| FLI 調色盤 | `intro.dat` 有 15 個、`mendlose.dat` 有 2 個只更新部分色彩的區塊，其餘檔只有第一格的整盤設定。分量最大值 63 |
| FLI 未初始化記憶體 | `offscreen_` 與 `colorPalette_` 沒有初始化。第一格是整張的 byte-run、且設整盤調色盤，所以結果不依賴初值（0x00 與 0xAA 兩種填值輸出相同） |
| FLI 檔頭 | 12 位元組，沒有標準 FLC 的 128 位元組標頭。`assert(width == 320 && height == 200)` 只在 Debug 建置執行 |
| 取樣率改寫 | `SoundManager::loadSounds` 在向量長度剛好為 13、24、25 時，把該樣本的第 0x1e 位元組改成 0x9c、0x9c、0x38。條件只看向量長度，所以 intro 向量的第 13、24、25 個樣本也被改寫，已在資料上確認。移植時依「向量內序號」套用 |
| 檔案讀取 | `loadOriginalFile` 先試小寫檔名再試大寫，回傳緩衝區比資料多 1 個結尾 `\0` |
| 越界讀取 | 以 ASan 版執行全部 dump，沒有越界讀取 |

## 驗證

- SHA-256 實作在 `oracle_dump` 啟動時以 FIPS 180-4 的向量自測（`oracle_dump --selftest`）。
- 兩種 `ORACLE_FILL` 輸出相同；ASan 版與一般版輸出相同。
- 解出的 FLI 畫面、tileset 目視確認內容正常（本機 `ORACLE_PPM_DIR` 偵錯用，輸出含原版圖像，不進 repo）。

kernel 與選單畫面的對拍格式之後追加在本表。
