<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# C++ 參考版對拍資料

C++ 參考版（`~/syndicates/freesynd` commit `6f34330`）加上本目錄的 dump 工具，對玩家自備的原版資料輸出解碼結果與 kernel 狀態的 SHA-256。Rust 測試讀 `expected/*.json`，對同一份資料比對。

`expected/` 只放雜湊、尺寸與數量，不放任何原版資料的位元組、圖片或文字。

## 檔案

| 路徑 | 內容 |
|---|---|
| `build-cpp.sh` | 在 `freesynd-build` 映像內從 `git archive 6f34330` 解開原始碼、套 `cpp/patches/`，建 C++ 參考版與 dump 工具，輸出在 `~/syndicates/.rs-cache/cpp-oracle/`。`--game` 另建遊戲本體 `build/game/freesynd`。`ORACLE_COMMIT`、`ORACLE_CACHE` 可改建其他 commit（HD 分支） |
| `cpp/*.cpp`、`cpp/*.h` | dump 工具 `oracle_dump`，連結參考版的 `fs_utils`、`fs_engine`、`fs_kernel`。kernel 的對拍在 `dump_kernel.cpp` |
| `cpp/patches/*.patch` | 只套在 `.rs-cache` 原始碼副本的對拍補丁。0001 到 0003：亂數種子可由環境變數指定（kernel 與遊戲層）、AnimWindow 0x24 不播放超出動畫表的動畫（見「kernel-ticks」的「對拍補丁」）。0004 到 0006：遊戲本體的腳本驅動，以及兩個中文顯示錯誤改成 Rust 版的修法（見「戰場畫面逐像素對照」） |
| `cpp/CMakeLists.txt`、`cpp/oracle_include.cmake` | 以 `CMAKE_PROJECT_FreeSynd_INCLUDE` 掛進參考版的頂層專案，除上列補丁外不修改參考版原始碼 |
| `run-dump.sh` | 掛上原版資料執行 dump，寫 `expected/*.json`、`expected/dump.log`、`expected/kernel.log` |
| `run-kernel-text.sh` | kernel 對拍除錯：跑一次 kernel 子命令，把 json 與每個取樣點的摘要文字寫到 repo 外的資料夾，見「kernel-ticks」的「除錯」 |
| `kernel-scenarios.txt` | kernel-scenarios 的情境（對我方幹員下的指令），C++ 端與 Rust 測試都讀這個檔 |
| `menu-pixels.sh`、`menu-pixels.txt` | 選單畫面逐像素對照的腳本與情境，見「選單畫面逐像素對照」 |
| `gameplay-pixels.sh` | 以 `rust/tests/play/` 的輸入腳本同時驅動 Rust 與 C++，逐張比對 dump，見「戰場畫面逐像素對照」 |
| `music-volume.sh`、`music-volume/` | C++ 參考版的音樂音量鍵與 F9 是否改變實際輸出：SDL disk 音訊驅動錄音，比較按鍵前後的 RMS。結論記在 `docs/rust-remake/known-differences.md` |
| `expected/*.json` | 雜湊 |
| `expected/dump.log` | 解碼子命令的 stdout：數量、零尺寸 sprite 清單、FLI 檔案結構統計。只有數字，不含資料 |
| `expected/kernel.log` | kernel 子命令的統計：每關的地圖編號、尺寸與物件數，軌跡結束時的任務狀態與物件數。只有數字 |
| `expected/menu-pixels.txt`、`expected/menu-pixels-hd-crisp.txt` | 選單畫面對照的結果（classic、hd-crisp）：每個畫面的 AE。只有數字 |
| `expected/gameplay-pixels.txt` | 戰場畫面對照的結果：每支腳本每張 dump 的 AE。只有檔名與數字 |

原版檔案 RNC 解壓後的雜湊另見 `../crates/fs-utils/tests/fixtures/rnc_oracle_sha256.txt`。

## 建置與執行

```
rust/oracle/build-cpp.sh [--asan]     # 建 oracle_dump；--asan 另建 AddressSanitizer 版
rust/oracle/run-dump.sh               # 寫 expected/（全部子命令）
rust/oracle/run-dump.sh kernel-missions kernel-surfaces kernel-ticks kernel-ticks-all kernel-scenarios   # 只重跑 kernel 的五項
rust/oracle/run-dump.sh --asan        # 用 ASan 版跑一遍，只看 stderr 有沒有越界讀取，不寫 expected/
```

- 兩個腳本在 worktree 內執行時，以 git common dir 找回主 repo，C++ repo、`.rs-cache` 與原版資料都用主 repo 上一層的那份（與 `rust/docker/cargo.sh` 相同）。
- 映像沿用 `freesynd-build:latest`，不新建。
- `build-cpp.sh` 解開原始碼後在容器內以 `patch -p1` 套 `cpp/patches/*.patch`，補丁的 SHA-256 記在 `src/.oracle-patches`；補丁有變就重新解開再套。
- 部分子命令時只覆蓋產生的 json；`dump.log` 只在跑了解碼子命令時更新，`kernel.log` 只在跑了 kernel 子命令時更新，內容只有該次跑的 kernel 子命令，所以重跑 kernel 時五項一起跑。kernel 子命令執行期間，參考版程式庫印到 stdout 的訊息轉到輸出資料夾的 `kernel-lib.log`，不收進 `expected/`。
- 只有 conan install（下載 cli11、crcpp、utfcpp 三個純標頭套件）用 `--network bridge`，其餘容器一律 `--network none`。libpng 用映像內系統版，與參考版既有建置一致。Catch2 不裝（`BUILD_TESTING=OFF`）。
- 參考版的 `engine/extern` 要用 FetchContent 抓 libADLMIDI。腳本改用本機既有 clone 的同一個 commit（`git archive`，唯讀），以 `FETCHCONTENT_SOURCE_DIR_LIBADL` 指過去，建置階段不連網。本機沒有這份 clone 時，設 `ORACLE_ALLOW_NET_FETCH=1` 才會從 GitHub 取。
- 建置型態為 Release（`NDEBUG`，assert 不執行），與發行的遊戲相同。
- `run-dump.sh` 用兩種 `ORACLE_FILL`（0x00、0xAA，讓所有 `new` 出來的記憶體先填該位元組）各跑一次，輸出完全相同才寫入 `expected/`。不同表示雜湊依賴參考版未初始化的記憶體，腳本以 3 結束。

## 做法

dump 工具呼叫參考版自己的 `SpriteManager`、`Sprite::loadSprite`、`TileManager`、`AnimationManager`／`OriginalFilesAnimationLoader`、`LogoManager`、`FliPlayer`、`SoundManager::loadSounds`，不重寫解碼。`System`、`FSTexture`、`Audio` 換成假實作，在參考版把緩衝區交給 SDL 或混音器的那一刻攔下來算雜湊，所以不開視窗、不初始化 SDL。

kernel 的對拍同樣呼叫參考版自己的 `MissionManager::loadMission`、`Mission::start`、`Mission::handleTick`，只在取樣點把物件的欄位寫成與 Rust `mission_dump.rs` 相同的摘要文字再算雜湊。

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
| `kernel-missions.json` | `totals` | 50 關各類別行數的合計，依上列類別順序以 `,` 連接（`50,6725,194,5242,2076,400,100`） |
| `kernel-missions.json` | `table` | 每關計數表 50 行的 SHA-256。每行 `NN map=MM XxYxZ peds= veh= sta= gw= cw= obj= inveh=`，與 Rust 測試印出的表逐字相同，表本身在 `kernel.log` |
| `kernel-surfaces.json` | `missionNN.mtsurfaces`、`missionNN.mdpoints`：`NN` 為 `01` 到 `50` | `"<直方圖>:<SHA-256>"`。直方圖是各值的個數，寫成 `<兩位小寫十六進位值>=<個數>`，依值由小到大以 `,` 連接。`mtsurfaces` 的直方圖與雜湊對象是 `Mission::mtsurfaces_` 全部 `mmax_x*mmax_y*mmax_z` 位元組（索引 `x + y*mmax_x + z*mmax_x*mmax_y`，含大門開口的修補）。`mdpoints` 的直方圖對 `bfNodeDesc`，雜湊對象是每點依同一索引寫 `bfNodeDesc`、`dirh`、`dirm`、`dirl` 4 位元組，不含 `lvl` 與 `mdpoints_cp_`。Rust 端由 `../crates/fs-kernel/src/model/mission_surfaces.rs` 的 `dump_surfaces` 產生。取樣點與前置狀態同 `kernel-missions` |
| `kernel-surfaces.json` | `walkable`；`mtsurfaces_totals`；`mdpoints_totals` | 50 關 `bfNodeDesc & m_fdWalkable` 的點數合計（`415707`）；50 關 walkdata 值與 `bfNodeDesc` 值的合計直方圖，格式同上 |
| `kernel-surfaces.json` | `listing` | 上列 100 項依關卡、`mtsurfaces`、`mdpoints` 的順序寫成 `missionNN.<項目> <值>` 一行一項後的 SHA-256，與 Rust 測試 `surfaces_of_all_fifty_missions` 的 listing 雜湊相同。每關的表（尺寸、可走點數、`bfNodeDesc` 直方圖）在 `kernel.log` |
| `kernel-ticks-missionNN.json` | `mission`、`seed_rand`、`seed_mt`、`elapsed`、`diff`、`ticks`、`interval` | 軌跡的設定（整數） |
| `kernel-ticks-missionNN.json` | `tickTTT.<類別>`：`TTT` 為 `000` 到 `600`，每 10 tick 一組，類別依序 `peds`、`vehicles`、`statics`、`weapons`、`objectives`、`mission` | `"<行數>:<SHA-256>"`，前五類的摘要格式同 `kernel-missions`。`mission` 只有一行：`mission status=<Mission::Status 數值，0 進行中、1 中止、2 失敗、3 完成> cur=<cur_objective_>/<目標數> dur=<任務時間毫秒> agents= captured= killed=<敵方幹員,罪犯,平民,警察,守衛> convinced= shots= hits= markers=<sfx 第 4 到 7 個（小隊標記）的位置，以 / 連接>`，除 `cur` 與 `markers` 外取自 `MissionStats`。`tick000` 是 `start` 與 `updateMarkersPosition` 之後、第一個 tick 之前 |
| `kernel-ticks-missionNN.json` | `summary` | 軌跡結束時的統計 `dead=<死亡行人數> hurt=<受傷未死> persuaded=<被說服> ammo=<全部武器減少的彈藥合計> sfx=<期間新建的 sfx 數> shots=<我方射擊數> hits=<我方命中數> status=<running、completed、failed、aborted> obj=<cur_objective_>/<目標數> goals=<各目標的 status，0 未開始、1 進行中、2 失敗、3 完成，以 , 連接> dur=<任務時間毫秒>`。`shots`、`hits`、`dur` 取自 `MissionStats` |
| `kernel-ticks-all.json` | `missions`、`elapsed`、`diff`、`ticks`、`interval`；`missionNN.tickTTT`：`NN` 為 `01` 到 `50`，`TTT` 為 `000` 到 `600`，每 20 tick 一組；`missionNN.summary` | `missions` 為以 `,` 連接的關卡編號；取樣值為 `"<六類行數以 , 連接>:<六類摘要文字依序串接後的 SHA-256>"`；`summary` 同上 |
| `kernel-scenario-<名稱>.json` | `scenario`、`scenario_sha256`、`mission`、`seed_rand`、`seed_mt`、`elapsed`、`diff`、`ticks`、`interval`；`tickTTT.<類別>`；`summary` | 情境名稱與 `kernel-scenarios.txt` 中該段原文的雜湊，其餘同 `kernel-ticks-missionNN.json` |
| `kernel-path.json` | `missionNN.path`、`missionNN.dir`：`NN` 為 `01` 到 `50` | `"<行數>:<SHA-256>"`，dump 工具尚未實作。雜湊對象的文字格式與 `../crates/fs-kernel/src/model/ped_pathfinding.rs` 的 `cross_check_with_reference_version` 相同：`path` 每個情境一行 `P <initMovementToDestination 回傳> <speed> <dest_path_ 點數> | <tx ty tz ox oy oz>, ...`，接著每次 `doMove` 一行 `T <次序> <回傳> <tx ty tz ox oy oz> <dir> <speed> <dest_path_ 點數>`，直到 `dest_path_` 為空或 400 次；`dir` 每次 `moveToDir` 一行 `M <次序> <遮罩> <tx ty tz ox oy oz> <dir> | <dir_move 的 dir_orig dir_last dir_closest dir_closer dir_modifier modifier_value on_new_tile> | <dist>`，每個情境最後一行 `R <rand()>`。C++ 在 `moveToDir` 起點不可走時以 `printf` 印出的兩行不計。取樣點與前置狀態同 `kernel-missions.json`。情境以 `lcg`（`s = s * 1664525 + 1013904223`，取 `s >> 8`，種子為 `n`）抽出：`path` 16 個，起點為 `peds_` 中 health 大於 0 且不在車上的行人，目的地為 `mdpoints_` 中 `bfNodeDesc` 含 `m_fdWalkable` 的 tile 加上 0 到 255 的偏移，`doMove` 的 elapsed 從 `{16, 33, 50, 100, 125, 250, 1000}` 抽；`dir` 8 個，各連續呼叫 12 次，參數抽法同上述測試（`bounce` 為假時 `dir_modifier` 設 0，避開 C++ 不會結束的情況）。每個情境前把該行人的位置、方向、速度、`dest_path_`、`state_` 還原為載入時的值 |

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

### kernel 的共同設定

`dump_kernel.cpp` 建立參考版 kernel 需要的單例，與遊戲 `GameController` 相同的組合，只是不開視窗、不出聲：

| 單例 | 內容 |
|---|---|
| `AppContext` | 在輸出資料夾的 `kernel-work/` 寫 `freesynd.ini`（`freesynd_data_dir` 為參考版的 `data/`，`data_dir` 為原版資料）與 `user.conf`（`language = 4` 即英文；`ai_smart` 不寫，取預設 true） |
| `AnimationManager` | `OriginalFilesAnimationLoader` 載入 HSTA／HFRA／HELE，不載 sprite |
| `SoundManager` | 停用（`canUseAudio()` 為假），kernel 的 `g_SoundMgr.play` 不做事 |
| `TileManager` | `loadTiles()`；`loadMission` 的調色盤編號用 1 |
| `WeaponManager`、`ModManager`、`AgentManager` | `AgentManager` 接上前兩者 |
| `MissionManager` | 整個子命令共用一個，地圖快取跨關保留（與 Rust 測試相同） |

每關載入前的新遊戲狀態：靜態計數器回到行程初值（`WeaponInstance::weaponIdCnt = 0`、`Agent::agentCnt = 1`、`Research::researchCnt = 1`、`SFXObject::sfxIdCnt = 0`，即 Rust 的 `IdCounters::default()`），再依序 `WeaponManager::reset`、`ModManager::reset`、`AgentManager::reset(false)`，然後 `srand(種子)`、`oracleSeedMissionRng(種子)`、`loadMission(n, 1)`。

- 摘要文字由 `Dumper` 以同樣的欄位與格式產生，參考版的 private／protected 成員以 `#define private public` 直接讀（kmeta 的 `golden.cpp` 同樣做法），不加存取函式。`{:#x}` 寫成 `0x%x`（printf 的 `%#x` 對 0 不加前綴），`{:.4}` 寫成 `%.4f`。
- 動作鏈的每種動作都有固定的文字形式（`mission_dump.rs` 的 `action_text`）。C++ 遇到沒有對應的種類時寫 `?unmapped` 並在 `kernel.log` 計數，子命令以 1 結束。目前 50 關載入、kernel-ticks、kernel-ticks-all、kernel-scenarios 都是 0。
- 第 32、34 關各有一個 AnimWindow 0x24，原版建構時播放編號 1975 或 1976 的消失動畫，HSTA 只有 1970 個。`AnimationManager::lastFrame` 讀 `firstFramePerAnim_` 尾端之外（未定義行為）。這個向量由 `push_back` 建成，容量 2048，讀到的是容量內未初始化的部分：`ORACLE_FILL=0` 時讀到 0，`0xAA` 時以 0xAAAA 當影格索引而當機。播完後進入 `AnimWindow::handleAnimationEnded` 的換動畫循環，循環中呼叫 `rand()`，`rand()` 的序列從此與不播放的一方錯開（不加補丁時，第 32、34 關的 `peds` 分別從 tick060、tick040 起與 Rust 不同）。對拍補丁 0002（見「kernel-ticks」的「對拍補丁」）讓參考版與 Rust 一樣不播放，目前動畫為 0。dump 工具另在載入動畫後把容量內、大小之外的部分清成 0（不重新配置），萬一還有別處讀到表外，結果也固定為「讀到 0」。
- 除錯用環境變數：`ORACLE_KERNEL_TEXT_DIR` 有設時把每個摘要文字寫到該資料夾（`missionNN.<類別>.txt`；軌跡為 `<字首>.tickTTT.<類別>.txt`，字首是 `missionNN`、`all-missionNN`、`scenario-<名稱>`），與 Rust 測試 `FSR_KERNEL_DUMP_DIR` 的輸出同名，可直接 `diff`。文字含任務資料，只寫到本機暫存資料夾。

### kernel-missions

逐關 1 到 50，種子為關卡編號（`srand(n)`，mt19937 也以 n 播種，與 Rust 測試的 `GameRng::with_seed(n)` 相同；載入過程只用到 `rand()`），在 `loadMission` 回傳後取樣，不呼叫 `start`。

Rust 端：`crates/fs-kernel/src/mgr/mission_tests.rs` 的 `load_all_fifty_missions` 以 `compare_with_oracle` 逐鍵比對 352 項（350 個摘要加 `totals`、`table`）。以 `load_mission`（含 `set_surfaces`）取樣時 352 項全部一致，測試的 `KNOWN_DIFFS` 為空。

只以 `create_mission` 取樣（沒有 `set_surfaces`）時，`mission49.peds` 另有 38 行的 `tz` 不同（Rust 13 到 31，C++ 12）：C++ `setSurfaces` 把 tz 超出地圖的行人改到 `mmax_z - 1`。

### kernel-surfaces

取樣點、前置狀態與種子同 kernel-missions，讀參考版 `Mission` 的 public 成員 `mtsurfaces_`、`mdpoints_`。`setSurfaces` 先以 `memset` 把兩者清成 0，兩種 `ORACLE_FILL` 輸出相同；`mdpoints_cp_` 沒有清，尋路時才從 `mdpoints_` 整份複製，不列入。

Rust 端：`mission_tests.rs` 的 `surfaces_match_cpp_oracle` 以 `load_mission` 後的 `Mission::dump_surfaces` 逐鍵比對 104 項（100 個每關值加 `walkable`、`mtsurfaces_totals`、`mdpoints_totals`、`listing`），全部一致。`listing` 等於 Rust 測試 `surfaces_of_all_fifty_missions` 的 `EXPECTED_SURFACES_LISTING_SHA256`。

### kernel-ticks、kernel-ticks-all、kernel-scenarios

逐 tick 的模擬軌跡。三個子命令共用 `dump_kernel.cpp` 的 `runTrace`，Rust 端是 `crates/fs-kernel/src/mgr/tick_tests.rs` 的 `run_trace`，步驟相同：

1. 新遊戲狀態與種子同「kernel 的共同設定」，種子為關卡編號 n（`srand(n)` 與 `oracleSeedMissionRng(n)`，都在 `loadMission` 之前），`loadMission(n, 1)`、`Mission::start`、`updateMarkersPosition`（`GameplayMenu::handleBeforeShow` 在 `start` 之後呼叫，`game/menus/gameplaymenu.cpp` 第 245 行）。
2. 登記遊戲層的兩個事件處理（見下方「遊戲層的事件處理」）。
3. 第 t 個 tick（從 0 起）：t > 0 時照 `GameplayMenu::handleTick`（第 273 到 351 行）中改 kernel 狀態的部分跑一個 tick，再執行排在 t 的情境指令；t 是取樣間隔的倍數時取樣。`tick000` 是 `start` 之後、第一個 tick 之前。
4. 結束時寫 `summary`（格式見「雜湊格式」）。

一個 tick 的四步，順序與條件同 `GameplayMenu::handleTick`，elapsed 與 diff 都是 40 毫秒（遊戲的 `tick_count_ - last_animate_tick_ > 33` 每次都成立）：

| 步驟 | C++ 行號 | 內容 |
|---|---|---|
| 1 | 280–284 | 任務進行中時 `MissionStats::incrMissionDuration(40)`、`Mission::checkObjectives()` |
| 2 | 335 | `Mission::handleTick(40, 40)` |
| 3 | 337 | `updateMarkersPosition()`：小隊標記（sfx 第 4 到 7 個）移到活著的幹員頭上 |
| 4 | 342 | `updateIPALevelMeters(40)`：小隊活著的成員 `updateAllIPA(40)` |

dump 工具的 `gameplayTick` 與 Rust 測試的 `gameplay_tick` 逐行照抄這四步（`updateMarkersPosition`、`updateIPALevelMeters` 也照抄），不連結遊戲層。其餘步驟（捲動、小地圖、警告音計時）不改 kernel 狀態。

四步改到的狀態由下列取樣涵蓋：

| 狀態 | 所在類別 |
|---|---|
| 任務狀態、目前目標索引、任務時間、`MissionStats` 的擊殺與說服統計 | `mission` |
| 每個目標的 status | `objectives`（格式同 `kernel-missions`） |
| IPA（每個行人三組 `ipa=<amount>,<dependency>,<effect>`） | `peds` |
| 小隊標記的位置 | `mission` 的 `markers` |

目標與 IPA 沿用既有類別的欄位；任務層級的值原本沒有類別，另開 `mission` 一行，每個取樣點都進雜湊，不一致時測試指出第一個不同的 tick。`summary` 另寫結束時的任務狀態、目標與任務時間，方便在 `kernel.log` 直接閱讀。`peds` 每行另有 `pp=<totalPersuasionPoints_> owner=<說服者索引>`，說服點數的門檻因此可逐 tick 比對。

| 子命令 | 關卡 | 長度 | 取樣 | 指令 | Rust 測試 |
|---|---|---|---|---|---|
| kernel-ticks | 1、2、10（`ORACLE_KERNEL_TICK_MISSIONS` 可另指，以逗號分隔） | 600 tick（遊戲時間 24 秒） | 每 10 tick，六類各一個值 | 無 | `kernel_ticks_match_cpp_oracle` |
| kernel-ticks-all | 1 到 50（`ORACLE_KERNEL_ALL_MISSIONS`） | 600 tick（`ORACLE_KERNEL_ALL_TICKS`） | 每 20 tick（`ORACLE_KERNEL_ALL_INTERVAL`），六類合成一個值 | 無 | `kernel_ticks_all_missions_match_cpp_oracle` |
| kernel-scenarios | 情境檔指定 | 情境檔指定 | 情境檔指定（`ORACLE_KERNEL_SCENARIO_INTERVAL` 可覆蓋） | `kernel-scenarios.txt` | `kernel_scenarios_match_cpp_oracle` |

- 同一行程依序跑多關；單獨跑第 2、10 關（`ORACLE_KERNEL_TICK_MISSIONS`）結果與依序跑逐位元相同，軌跡不受前一關影響。
- 種子會影響結果：以 `ORACLE_KERNEL_TICK_SEED=12345`（只供實驗）重跑，第 2 關 `weapons` 從 `tick000` 起不同（mt19937 決定 `start` 給敵方幹員的武器），第 2、10 關 `peds` 分別從 `tick020`、`tick030` 起不同，`statics` 稍後也不同；第 1 關 600 tick 內與種子無關。
- 沒有指令的軌跡（kernel-ticks 的 3 關、kernel-ticks-all 的 50 關）在 600 tick 結束時都是 `status=running`、`obj=0/<目標數>`、`dur=24000`：第一個目標在第 1 tick 的 `checkObjectives` 變成進行中（`goals` 第一項為 1），沒有目標完成或失敗，其餘目標仍未開始（`kernel.log`）。
- 50 關只有第 37 關發生戰鬥（我方幹員的自衛行為開火，`summary` 有射擊、命中與受傷），其餘 49 關的擊殺、射擊與彈藥統計全為 0。
- 我方幹員的 IPA 初值三項都是 50，`updateAllIPA` 不改任何值；IPA 只在情境下 `ipa` 指令後變化。
- 第 3、6、14、22、35 關有火車（車頭、車廂、尾端車頭），由劇本駕駛的 `DriveTrain` 動作行駛，kernel-ticks-all 的 600 tick 內已涵蓋火車行駛；上下車由情境 `m14-train` 涵蓋。

#### 情境

格式與動詞見 `kernel-scenarios.txt` 檔頭。指令呼叫的是玩家介面也會呼叫的 kernel 函式（`selectWeapon`、`addActionShootAt`、`addActionWalk`、`createActionPickup`、`createActionEnterVehicle`、`addActionDriveVehicle` 等，對應 `game/menus/squadselection.cpp`；`ipa` 對應 `GameplayMenu::setIPAForAgent` 的 `setIPAAmount`），另有兩個測試用動詞：`give` 直接新建武器交給幹員，`bring` 把行人移到幹員旁一格，或移到幹員位置加上指定的世界座標 x 位移。目標一律取「最近的符合行人或車輛」，兩邊算法相同。每段的原文雜湊寫在對拍檔的 `scenario_sha256`，Rust 測試先比對它，情境檔改了沒重跑 `run-dump.sh` 時會直接指出。

`entertrain` 與 `entercar` 都是 `createActionEnterVehicle` 加 `informPersuadedToEnterVehicle`，差在對象與條件：`SquadSelection::enterOrLeaveVehicle` 對火車不分是否已在車上都走上車分支，對汽車則已在同一輛車上時改為下車，所以 `entertrain` 沒有「已在車上就略過」的條件，對象是最近的火車車廂（不含車頭）。下車沒有玩家指令，由 `DriveTrainAction::dropAgents` 在火車到站時處理。

| 情境 | 涵蓋 |
|---|---|
| `m01-pistol` | 手槍，走向守衛反覆開火 |
| `m02-agents` | 走向敵方幹員，敵方 AI 還擊、我方受傷 |
| `m03-weapons` | 機槍、霰彈槍、雷射、火焰槍對人群開火，自動武器的停止射擊 |
| `m05-explosive` | 高斯槍（爆炸）、時限炸彈、長程槍、衝鋒槍 |
| `m09-persuade` | 說服器說服平民，被說服者跟隨主人；之後我方開火 |
| `m15-vehicles` | 上車、駕駛、放下與撿起武器、對車輛開火、車輛毀壞時乘客死亡 |
| `m02-support` | 能量盾持續消耗；受傷的幹員用醫療包回滿（之後自動換回手槍）；敵方幹員還擊 |
| `m03-shotgun-aim`、`m03-shotgun-feet` | 霰彈槍打 256 外的目標各 12 發，瞄準半高與瞄準腳底兩種。aim 12 發全中，feet 12 發有 4 發整發落空 |
| `m14-train` | 搭火車：火車停站時四人走上最近的車廂（第 841 到 845 tick 分別上了車輛索引 2、3、4 的車廂），火車約第 950 tick 開出，第 1325 tick 到另一站時 `dropAgents` 讓乘客在中間車廂的位置下車，第 1379 tick 四人在下車點旁排好隊形；第 1500 tick 火車已開回程。結束時 `status=running obj=0/1 goals=1 dur=60000`，沒有傷亡 |
| `m01-alldead` | 全隊陣亡：0 號放下時限炸彈，爆炸前把最近的平民移到幹員旁；2、3 號先調 IPA（腎上腺素 100、智力 0）。第 423 tick 四人與平民生命歸 0，第 424 tick `checkObjectives` 判定目標失敗、任務失敗；第 425 tick 四人進入死亡狀態，送出四個 `AgentDiedEvent`，任務已結束，不再呼叫 `endWithStatus`，平民擊殺數維持 1（見「遊戲層的事件處理」）。之後任務時間停在 16960 毫秒、目標不再推進，IPA 也不再變化。結束時 `dead=5 status=failed obj=0/1 goals=2 dur=16960` |
| `m24-persuade` | 說服點數門檻：沒有 mod 的幹員說服警察要 8 點，平民各給 1 點。第 10 tick（0 點）與第 500 tick（7 點）把最近的警察移到說服器範圍內，都沒被說服；第 581 tick 說服第 8 個平民後，第 600 tick 再試，警察第 601 tick 受說服器影響、第 651 tick 被說服，點數變成 12。結束時 `persuaded=9 status=running obj=0/1 goals=1 dur=28000` |

結束時的統計見各 json 的 `summary`。

#### 遊戲層的事件處理

C++ kernel 送出 `ShootingWeaponSelectedEvent`、`AgentDiedEvent` 後，改 kernel 狀態的是 game 層的 `GameplayMenu`（`game/menus/gameplaymenu.cpp`）：

| 事件 | `GameplayMenu` 的處理 |
|---|---|
| `ShootingWeaponSelectedEvent` | `onShootingWeaponSelectedEvent`：選上時 `addArmedPed`，再對其他每個行人送 `kBehvEvtWeaponOut`；放下時 `removeArmedPed` 與 `kBehvEvtWeaponCleared` |
| `AgentDiedEvent` | `onAgentDiedEvent`（第 1506 行）：全隊陣亡時 `endWithStatus(kMissionStatusFailed)`。另一段 `updateSelectionForDeadAgent` 只改介面 |

原版 `onAgentDiedEvent` 不看任務是否已結束。生命歸 0 的那個 tick，`checkObjectives` 先以 `ObjectiveDesc::evaluate` 的 `isAllDead` 結束任務；下一個 tick 幹員進入死亡狀態，每個 `AgentDiedEvent` 再呼叫一次 `endWithStatus`。`endWithStatus` 每次都呼叫 `updateStats`，它把所有已死的非小隊行人重新計數後累加到 `MissionStats`，擊殺數成倍增加。Rust 修正這個 bug，只在任務進行中時以全隊陣亡結束任務（`ped.rs` 幹員死亡的處理，`docs/rust-remake/known-differences.md`「刻意不照做」）。參考版套補丁 0009 加上同樣的條件，情境 `m01-alldead` 涵蓋。

Rust 依 ADR 0004 把這兩段放在 kernel 內（`ped_fire_shooting_weapon_selected`、幹員死亡的處理）。dump 工具的 `GameplayListeners` 逐行照抄這兩段（`onAgentDiedEvent` 照抄套補丁 0009 後的版本），在 `start` 之後以 `EventManager::listen` 登記（遊戲在 `handleShow` 登記，同樣在 `start` 之後），軌跡結束時 `remove_listener`。沒有它時，第一次選槍後平民的 Panic 元件就與 Rust 不同（`Panic(0)` 對 `Panic(1)`），情境從 `tick000` 起不一致。

#### 射擊的瞄準點

- `shoot`、`shootcar` 的瞄準點照 `GameplayMenu::getAimedAt` 對準物件時的算法：物件位置加 `sizeZ() >> 1`。`shootfeet` 瞄準位置本身。
- 原版資料的行人尺寸由 `PedManager::initPed` 設為 32×32×256（`mgr/pedmanager.cpp`）。`MapObject` 的預設尺寸是 1×1×2。
- 霰彈槍每發 6 顆彈丸（`ammo.impactNb=6`），由 `InstantImpactShot::diffuseImpact` 以散布角 45 度在 x、y、z 三個方向各偏一次，z 方向的偏移有一半往下。瞄準腳底時往下的彈丸在目標處低於腳底，所以整發落空的機率比瞄準半高時高。
- 同一 `objGroupID` 的行人不擋子彈（`Mission::checkBlockedByObject`），隊友不能當靶。

#### 對拍補丁

`cpp/patches/0001-oracle-rng-seed.patch`：

| 檔案 | 改動 |
|---|---|
| `kernel/src/model/mission.cpp` | `thread_local std::mt19937 rng` 在環境變數 `FSR_ORACLE_MT_SEED` 有設時以它為種子，否則照原樣用 `random_device`；新增 `fs_knl::oracleSeedMissionRng(seed)` 重新播種 |
| `kernel/include/fs-kernel/model/mission.h` | `oracleSeedMissionRng` 的宣告 |
| `game/freesynd.cpp` | 環境變數 `FSR_ORACLE_RAND_SEED` 有設時，在 `srand(time)` 之後以它重新 `srand` |

數值以 `strtoul(…, 0)` 解析。沒設環境變數時行為與原版相同。dump 工具在同一行程內逐關播種，所以呼叫 `oracleSeedMissionRng`；環境變數給之後跑整個遊戲對拍用。`GameSession::rng_`（game 層的 mt19937，新遊戲時分配其他辛迪加的地區、模擬它們的行動）由補丁 0003 處理。

`cpp/patches/0002-oracle-animwindow-0x24.patch`：

| 檔案 | 改動 |
|---|---|
| `kernel/src/model/static.cpp` | AnimWindow 0x24 建構時，消失動畫編號（基準加 8）小於 `g_AnimMgr.getNumAnims()` 才 `playedDisappearAnimation()`。原版資料的 1975、1976 都超出，所以不播放，窗戶停在 `AnimationPlayer` 重設後的狀態（目前動畫 0、不在播放），與 Rust `statics.rs` 相同。其他窗戶不受影響 |

原因見「kernel 的共同設定」的 AnimWindow 0x24。這是參考版的未定義行為，修正對象是參考版，Rust 的期望值不改。

`cpp/patches/0003-oracle-session-rng-seed.patch`：

| 檔案 | 改動 |
|---|---|
| `game/core/gamesession.cpp` | `GameSession::rng_` 在環境變數 `FSR_ORACLE_MT_SEED` 有設時以它為種子，否則照原樣用 `random_device` |

只影響遊戲本體（選單畫面對照用），dump 工具不連結遊戲層，kernel 的期望值不受影響。

0004 到 0006 同樣只改遊戲本體，給戰場畫面對照用，說明見「戰場畫面逐像素對照」。

0007 到 0009 把 Rust 刻意修正的三個 C++ bug 在參考版套上同樣的修法，對拍才能繼續逐項比較。三份補丁對 commit 6f34330 與 3370af7 都適用（兩邊這三個檔案相同）。差異說明見 `docs/rust-remake/known-differences.md`「刻意不照做」。

| 補丁 | 檔案 | 改動 | 影響的對拍 |
|---|---|---|---|
| `0007-oracle-load-agents-beyond-8.patch` | `kernel/src/mgr/agentmanager.cpp` | `loadFromFile` 在冷凍艙空格 `new Agent` 後 `agents_.setAt(i, pAgent)` | kmeta 的 S2 與讀檔後幹員狀態（S2 與 S1 相同） |
| `0008-oracle-fall-dead-order.patch` | `kernel/src/ia/actions.cpp` | `FallDeadHitAction::doExecute` 先 `handleDeath` 再 `playDyingAnimation` | 戰場畫面對照腳本 07 的開槍自盡 |
| `0009-oracle-agent-died-once.patch` | `game/menus/gameplaymenu.cpp` | `onAgentDiedEvent` 的條件加上 `mission_->isRunning()` | 戰場畫面對照腳本 07 的結算；dump 工具的 `GameplayListeners` 同步修改，情境 `m01-alldead` |

#### Rust 端重現

- C++ 的 `rand()`（glibc TYPE_3）與 `Mission` 的 mt19937 各一個，Rust 的 `GameRng` 也正好包這兩個。`GameRng::with_seeds(rand, mt)` 對應 `srand(rand)` 與 `oracleSeedMissionRng(mt)`；`expected/` 一律兩者都是關卡編號。
- 同一個 `GameRng` 從載入一路用到模擬結束。C++ 的 `rand()` 從 `srand(n)` 起依序被載入（靜態物件的計時）、模擬消耗。mt19937 在參考版 kernel 只有 `Mission::assignWeaponsToEnemyAgents`（`start` 呼叫）以 `uniform_int_distribution<int>(0, 255)` 取值，載入時沒有用到。
- 軌跡的每個取樣點都在 `setSurfaces` 之後，載入用 `load_mission`，不能改用 `create_mission`。
- 不一致時測試印出每個類別第一個不一致的 tick。

#### 除錯

```
rust/oracle/run-kernel-text.sh <repo 外的資料夾> kernel-scenarios        # 寫 <資料夾>/json 與 <資料夾>/text
ORACLE_KERNEL_SCENARIO_ONLY=m09-persuade ORACLE_KERNEL_SCENARIO_INTERVAL=1 \
  rust/oracle/run-kernel-text.sh <資料夾> kernel-scenarios                # 只跑一段、每 tick 取樣
rust/docker/cargo.sh --mount <資料夾>/json:/cexp --env FSR_ORACLE_EXPECTED=/cexp \
  --mount <另一個資料夾>:/rdump --env FSR_KERNEL_DUMP_DIR=/rdump test -p fs-kernel -- tick_tests
diff <資料夾>/text/scenario-m09-persuade.tick123.peds.txt <另一個資料夾>/scenario-m09-persuade.tick123.peds.txt
```

- `run-kernel-text.sh` 只跑一種 `ORACLE_FILL`，以 `ORACLE_KERNEL_` 開頭的環境變數都傳進容器，輸出資料夾在 repo 內時拒絕執行。
- 試新情境：把情境檔放在輸出資料夾的 `json/` 底下，C++ 端設 `ORACLE_KERNEL_SCENARIOS=/out/<檔名>`，Rust 端設 `FSR_KERNEL_SCENARIOS` 指向同一個檔（容器內路徑，例如掛在 `/cexp` 時為 `/cexp/<檔名>`）。
- 文字含任務資料，只寫到本機暫存資料夾。

## 選單畫面逐像素對照

```
rust/oracle/build-cpp.sh --game
rust/oracle/menu-pixels.sh <repo 外的輸出目錄>
```

Rust 版以 `rust/docker/play.sh --profile classic` 跑 `menu-pixels.txt`，C++ 參考版在 `freesynd-build` 映像的 Xvfb 內跑同一份情境：幀號以每幀 20 ms 換算成秒數再乘 1.5，按鍵與點擊由 xdotool 送出。兩邊都是繁體中文、不播片頭，亂數種子都是 1（C++ 以補丁 0001、0003 的環境變數指定）。

| 項目 | 做法 |
|---|---|
| C++ 截圖 | classic 視窗是 1280 × 960（畫布 640 × 400 縱向放大 2.4 倍成 4:3）。截整個畫面，依視窗位置裁切，以 `-sample 640x400!` 最近鄰縮回畫布大小。滑鼠座標同樣依視窗實際比例換算 |
| 游標 | 兩邊都畫在畫面裡（C++ 的 `SystemSDL` 畫進遊戲材質，Rust 畫進畫布），不遮 |
| 時鐘 | 右上角的遊戲時鐘隨經過時間前進，遮掉 (496, 0)–(639, 24) |
| 動畫 | 地圖的連線虛線（5 相位，每 200 ms）、簡報小地圖的閃爍（每 500 ms）、隊伍畫面的選取框虛線（16 相位，每 250 ms）用 `burst`：Rust 涵蓋一整個週期逐張存，C++ 連拍數張。每張 C++ 截圖取它對所有 Rust 截圖的最小 AE |

結果在 `expected/menu-pixels.txt`。主選單、公司設定、研究、存讀檔遮掉時鐘後 AE 為 0；地圖、簡報、隊伍畫面（預設、武器資訊、隊伍名單、強化）的每張 C++ 截圖都與某一張 Rust 截圖完全相同，地圖連線 5 個相位全部出現在 C++ 截圖中，選取框 16 個相位出現 12 個。C++ 以實際時間執行，連拍截到的相位數與未遮時鐘的 AE 隨截圖時機變動，每次執行可能不同（例如地圖連線截到 4 或 5 個相位）；判定只看遮時鐘後的 AE 與每張連拍的最小 AE。

這組畫面同時是字型繪製的對拍：選單的西文字型（`FontSize::Size1` 到 `Size4`，反白與一般）、CJK 12 與 16 像素字形、數字與金額字型都在其中，逐像素相同。

### HD（hd-crisp）

```
ORACLE_COMMIT=3370af7 ORACLE_CACHE=~/syndicates/.rs-cache/cpp-oracle-hd480 rust/oracle/build-cpp.sh --game
MP_PROFILE=hd-crisp rust/oracle/menu-pixels.sh <repo 外的輸出目錄>
```

C++ 參考版改用 `hd/640x480` 分支（commit 3370af7，同樣套 `cpp/patches/` 的全部補丁），Rust 以 `--profile hd-crisp` 跑同一份 `menu-pixels.txt`。情境檔的座標仍是 640 × 400 版面，`click`、`move` 的 y 由腳本依 `map_y` 換成 y × 480 ÷ 400（取整）。視窗同為 1280 × 960，640 × 480 畫布縱橫都放大 2 倍，截圖以 `-sample 640x480!` 縮回；時鐘遮罩的下緣同樣經 `map_y`，為 28。

`hd/1024x768` 分支與 `hd/640x480` 只差 `system_sdl.cpp`：視窗 1024 × 768、選單不限整數倍縮放、遊戲材質線性取樣，兩者的 `kScreenHeight` 都是 480，畫布內容相同。所以 Rust 的 hd-smooth 在畫布層由這組涵蓋，視窗縮放的換算由 `fs-platform` 的 `viewport` 單元測試涵蓋。

結果在 `expected/menu-pixels-hd-crisp.txt`：與 classic 相同，單張畫面遮掉時鐘後 AE 為 0，連拍的每張 C++ 截圖都與某一張 Rust 截圖完全相同，選取框 16 個相位出現 14 個。

輸出目錄的 `rs/`、`cpp/`、`diff/` 是原版畫面，不進 repo。

## 戰場畫面逐像素對照

```
ORACLE_COMMIT=3370af7 ORACLE_CACHE=~/syndicates/.rs-cache/cpp-oracle-hd480 rust/oracle/build-cpp.sh --game
rust/oracle/gameplay-pixels.sh rust/tests/play/06-gameplay-success.txt <repo 外的輸出目錄>
```

選單對照以實際時間驅動 C++，戰場則不行：戰場每個 tick 的結果取決於經過的時間，截圖差一幀畫面就不同。這組改由同一份輸入腳本、同一個虛擬時鐘推進兩邊。C++ 參考版套補丁 0004 後讀環境變數 `FSR_SCRIPT` 的腳本，每幀固定 20 毫秒，在指定幀把遊戲貼圖讀回存檔；Rust 端是 `rust/docker/play.sh --profile hd-crisp`。兩邊的亂數種子都是 1，音效都關。

| 項目 | 做法 |
|---|---|
| 畫面設定 | Rust hd-crisp，C++ `hd/640x480` 分支（commit 3370af7），畫布都是 640 × 480。`rust/tests/play/` 的座標是這個版面。`hd/1024x768` 只差視窗大小與縮放濾鏡，畫布由這組涵蓋 |
| 輸入 | 第 N 幀的指令在該幀 `handleTick` 之前直接以引擎事件送進選單管理器。兩邊都不收真實的滑鼠、鍵盤事件，游標從畫布中央開始，遊戲的 warp 移動腳本的游標 |
| 截圖 | C++ 以 `SDL_RenderReadPixels` 讀回遊戲貼圖（畫布加游標，縮放之前），Rust 存畫布加游標。不遮罩，遊戲時鐘也逐像素比對 |
| 比對 | ImageMagick `compare -metric AE`。每張都是 0，腳本才以 0 結束 |

| 補丁 | 改動 |
|---|---|
| `0004-oracle-script-driver.patch` | `BaseApp::run` 讀腳本、推進虛擬時鐘、把指令轉成 `FS_Event`。`SystemSDL` 的 `getTicks`、`getMousePos`、修飾鍵與 warp 改用腳本的狀態，`pumpEvents` 丟掉真實輸入，`updateScreen` 存 PPM。指令與語意照 Rust `crates/fs-platform/src/runner.rs` 的「輸入腳本格式」，觸控指令略過 |
| `0005-oracle-cjk-tint-reset.patch` | `GameFont::drawText` 畫完把 CJK 圖集的色彩調變還原成白色 |
| `0006-oracle-debrief-cjk-single.patch` | 任務檢討標題以外的文字，中文字形維持單倍：`MenuFont::drawText`、`Font::textWidth` 加參數 `cjkX2`，`MenuText` 加 `setCjkDoubleSize` |

0005、0006 把 C++ 的兩個中文顯示錯誤改成 Rust 版的修法（`docs/rust-remake/known-differences.md` 的「戰場字型的 CJK 色調」「結算畫面的中文列」）。少了它們，任務結束後的結算與選單畫面必定不同，其餘內容就比不到。兩者都只作用在中文字形，英文畫面與原版相同，進戰場之前的選單畫面也不受影響。

色彩調變（任務提示、變灰的按鈕）：C++ 以 `SDL_RENDERER_ACCELERATED` 繪製，GPU 把貼圖色乘上調變色後轉回 8 位元時取最近整數。Rust `crates/fs-engine/src/gfx/texture.rs` 的 `modulate_channel` 照這個算法，即 `(c × m + 127) ÷ 255`。

結果在 `expected/gameplay-pixels.txt`：`rust/tests/play/` 的 01 到 07 共 100 張 dump，AE 全部為 0。涵蓋公司設定與改名、研究、隊伍裝備、存讀檔、簡報、載入畫面、戰場（選幹員、小地圖行軍、上下車、手槍瞄準與射擊、IPA、放下與撿起武器、說服、邊走邊射、Ctrl+D 自殺）、任務成功、失敗與放棄的動畫、結算。觸控腳本（08、09）沒有對應的 C++ 版本，不在其中。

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
| 越界讀取 | 以 ASan 版（`-fsanitize-recover=address`）執行全部子命令，只有一處：kernel 載入 `GAME48.DAT` 時，`rnc::unpack` 的位元讀取器在壓縮串流結尾預讀 2 位元組，讀到 `loadOriginalFile` 緩衝區（檔長加 1 個 `\0`）之外 1 位元組。預讀的位元不會被用到，解壓結果通過 CRC 檢查，ASan 版與一般版、兩種 `ORACLE_FILL` 的輸出都相同。Rust 的 `dernc.rs` 對串流外讀 0。AnimWindow 0x24 的越界讀取落在向量容量之內，ASan 不報（見「kernel 的共同設定」） |

## 驗證

- SHA-256 實作在 `oracle_dump` 啟動時以 FIPS 180-4 的向量自測（`oracle_dump --selftest`）。
- 兩種 `ORACLE_FILL` 輸出相同；ASan 版與一般版輸出相同（kernel 子命令也是）。
- 解出的 FLI 畫面、tileset 目視確認內容正常（本機 `ORACLE_PPM_DIR` 偵錯用，輸出含原版圖像，不進 repo）。
- kernel-missions 的 `totals`、`table` 與 kernel-surfaces 的合計、`listing` 和 Rust 測試寫死的基準值相同；kernel-missions 不一致的項目以兩邊的摘要文字 `diff` 確認只差上述欄位。

