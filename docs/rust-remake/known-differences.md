# Rust remake 與 C++ 參考版的已知差異

每列寫 C++ 怎麼做、Rust 怎麼做、理由。解出來而刻意不照做的放第一區；C++ 沒有對應、由 Rust 版自行決定的放第二區。

## 刻意不照做

| 項目 | C++ 參考版 | Rust remake | 理由 |
|---|---|---|---|
| 解析度分支 | 三條分支各自編譯，`kScreenHeight` 為 400 或 480 | 單一程式，`DisplayProfile`（classic／hd-crisp／hd-smooth）執行時選擇 | 一份程式碼涵蓋三種版面 |
| 亂數種子 | `srand(time)`、`mt19937(random_device)` | 預設同樣以時間為種子；對拍模式可指定固定種子 | 對拍需要可重現 |
| 輸入法提交 | `SDL_TEXTINPUT` 只取第一個字 | `Ime::Commit` 的每個字都送出 `KeyDown(Text)` | 一次提交多字時不掉字 |
| 失去焦點 | 修飾鍵狀態維持到下次按鍵事件 | `Focused(false)` 時清除修飾鍵 | 切出視窗後 Ctrl 不會卡住 |
| 事件匯流排 | `EventManager` 回呼在發送點當下執行 | kernel 推入佇列，game 層在該次 kernel 呼叫返回後派送 | 借用規則；接收端只改 UI 狀態，見 ADR 0004 |
| 使用者設定 | 無 `display_profile` | `user.conf` 新增 `display_profile`（classic／hd-crisp／hd-smooth，預設 hd-crisp） | 取代三條解析度分支 |
| RNC 解壓壞封包 | 不檢查邊界，可能越界讀寫；長度 0 時 `crc()` 計數器下溢 | 越界讀成 0，長度不符回 `FileSizeMismatch`，位移超範圍回 `HufDecodeError`；`crc()` 長度 0 回 0 | 安全；合法資料結果相同（384 檔逐檔雜湊一致） |
| 載入失敗的記憶體處理 | `loadOriginalFileToMem` 多配置結尾 NUL；RNC 失敗或空檔時重複釋放 | `Vec` 不含結尾 NUL；失敗回傳錯誤 | 未定義行為不搬 |
| 原版資料檢查 | `original_data.crc` 的 CRC 欄不是十六進位時 `std::stoul` 例外終止 | 記為無效行並判定檢查失敗 | 不讓程式崩潰 |
| `HOME` 未設定 | 未定義行為 | 回 `FileError::HomeNotSet` | 同上 |
| macOS 資源路徑 | `CFBundle` API | 由 `X.app/Contents/MacOS/` 推得 `Resources` | 不依賴 CoreFoundation |
| 錯誤訊息 | 全域 `Error::setError/getError` | 回傳 `FileError`，或由呼叫端持有 `LastError` | 不用全域狀態 |
| 設定檔非 UTF-8 | 原樣保留位元組 | 以 U+FFFD 取代 | Rust `String` 必為 UTF-8 |
| 設定檔空字串轉整數 | 未初始化值 | 0 | 未定義行為不搬 |
| 設定檔缺鍵 | 拋 `key_not_found` | 回 `ConfigError::KeyNotFound` | 錯誤處理慣例 |
| 設定檔換行 | 依平台文字模式 | CRLF 轉 LF 的轉換只在 Windows 目標做 | 同 C++ 在各平台的實際結果 |
| `PortableFile::seek` 超過檔案系統上限 | 立刻失敗 | 下次讀取時失敗 | 檔尾外但在上限內的位置兩者相同 |
| 日誌 | 類別旗標加方法名，自有格式 | `log` crate；遮罩只決定是否開檔，行格式 `[等級] [target]: 訊息` | 用 Rust 生態的記錄器 |
| `uniform_int_distribution` | 依平台 libstdc++／MSVC 實作 | 固定採 x86_64 Linux libstdc++ 的演算法（`uint_fast32_t` 為 64 位元） | 各平台結果一致；以 Linux C++ 版為對拍基準 |
| 戰場字型的 CJK 色調 | `GameFont::drawText` 畫完不還原色彩調變；它與選單 SIZE_3、SIZE_4 及片頭字型共用同一張 16 像素圖集，任務結束後結算標題與主選單的中文沿用最後一次提示的顏色，常是黑色而看不見（C++ 中文版結算畫面截圖可見） | 畫完把 CJK 圖集還原成白色 | 中文化的顯示錯誤；英文不受影響。戰場畫面對照時，對拍補丁 0005 把 C++ 副本改成同樣的修法（`rust/oracle/README.md`） |
| 結算畫面的中文列 | 標題以外的文字以 SIZE_2 放大成 24 像素，列距 14，各列重疊到讀不出來（C++ 中文版三個分支相同） | 中文字形維持 12 像素，西文照常放大兩倍；英文畫面與 C++ 逐像素相同 | 比照中文化補丁對研究畫面的修法（`setDoubleSize(false)`），但 C++ 的作法會連西文一起縮小，Rust 以 `cjk_x2` 只縮中文。戰場畫面對照時，對拍補丁 0006 把 C++ 副本改成同樣的修法 |
| 讀檔時冷凍艙第 9 格以後的幹員 | `AgentManager::loadFromFile` 在冷凍艙空格 `new Agent` 載入後沒有放回 `agents_`。`reset()` 之後只有前 8 格有幹員，存檔裡第 9 格以後的幹員（例如任務中說服來的）連同武器與改造遺失，指向他的小隊欄位維持 `reset()` 後的值 | 建立後先放進該格再載入 | 存檔資料遺失。對拍補丁 0007 把 C++ 副本改成同樣做法，kmeta 的讀檔後存檔繼續逐位元組比對 |
| 開槍自盡的死亡動畫 | `FallDeadHitAction::doExecute` 先播死亡動畫再 `handleDeath`。子彈造成的死亡掉落全部武器，手上選著武器時取消選取觸發 `handleWeaponDeselected`，無條件 `playStandOrWalkAnimation`，倒地的幹員畫成站著（`ped.cpp:831-844`、`weaponholder.cpp:81`） | 先 `handleDeath` 再播死亡動畫 | 顯示錯誤。FallDead 只在開槍自盡（Ctrl+D，沒有 V2 以上胸部改造）時出現；Recoil 路徑之後會再 `playDeadAnimation`，原本就不受影響。對拍補丁 0008 把 C++ 副本改成同樣順序 |
| 全隊陣亡後的結算統計 | `GameplayMenu::onAgentDiedEvent` 不看任務是否已結束。`checkObjectives` 判定失敗後，下一個 tick 幹員進入死亡狀態，每個 `AgentDiedEvent` 再呼叫一次 `endWithStatus`，其中 `updateStats` 每次都把已死的行人重新累加，結算的擊殺數成倍增加 | 任務進行中才以全隊陣亡結束任務 | 結算數字錯誤。對拍補丁 0009 把 C++ 副本改成同樣條件，對拍工具的 `GameplayListeners` 一併改 |
| 名稱欄位的上限 | `TextField` 以字元數限制（公司與玩家名稱 16、存檔名稱 31），存檔卻寫固定位元組數，超過 5 個中文字的公司名稱存檔時被切斷，讀回最後一個字是壞字元 | 上限以 UTF-8 位元組計，放不下的字輸入時就不收 | 玩家看到的名稱與讀回的相同；存檔格式不變，英文名稱行為不變 |

## Rust 自有

| 項目 | 說明 |
|---|---|
| 主迴圈 | winit 由事件迴圈回呼驅動，`BaseApp::run` 的迴圈本體拆成「處理事件」與「每幀更新與繪製」兩個進入點，順序不變 |
| 繪圖 | SDL render target 改為記憶體畫布；縮放取樣採 SDL scale quality "0" 的像素中心最近鄰 |
| 音樂合成 | libADLMIDI 改為 `fs-opl`，音色讀玩家的 `SAMPLE.AD`／`SAMPLE.OPL` |
| 日文、簡體中文 | C++ 只有英、法、義、德文與繁體中文（極道梟雄版）。Rust 版新增 `user.conf` 的 `language = 6` 日文、`7` 簡體中文（0 到 5 不變），語言檔 `lang/japanese.lng`、`lang/chinese-cn.lng`，16 與 12 像素字型包取自 Noto Sans CJK JP、SC（`fonts/japanese-*.fnt`、`fonts/chinese-cn-*.fnt`，`rust/tools/fonts/build-packs.sh` 產生）。選單與簡報的排版、換行規則與繁體中文相同。任務簡報讀 `lang/japanese/missNN.txt`、`lang/chinese-cn/missNN.txt`，repo 不收譯文，沒有時顯示原版英文 `missNN.dat`。對照與譯文格式見 [platforms.md](platforms.md)「遊戲語言」 |
| 觸控覆蓋層文字 | C++ 沒有觸控層。覆蓋層自己的文字寫在 `fs_touch::text`，每則都有繁中、簡中、日文、英文四種寫法，少一種就編譯不過；法、義、德文用英文 |

## 照搬的 C++ 行為

C++ 的怪異行為若玩家看得到或影響存檔，照搬並列在這裡。

| 項目 | 行為 |
|---|---|
| 設定檔寫回 | 值後面的行內註解寫回時消失；最後一行是註解或空行時檔尾多一個空行；只含空白的行記兩次 |
| `PortableFile::read_string` | C++ 註解說會吃掉結尾 NUL，實際不吃；照實際行為 |
| 日誌空遮罩 | C++ 註解說空字串等於全開，實際是全關；照實際行為 |
| `TilePoint::equals` | 不比較 `ox` |
| `AppContext::updateSoundVolume` | 只寫檔，不更新記憶體內的音量值 |
| `Tile::notTransparent` | 索引寫成 `h * kTileHeight + w`（應為寬）；以對拍確認結果與 C++ 相同 |
| RLE sprite 解碼 | 只以整個緩衝區結尾截斷，壞資料可寫進下一列 |
| `getColorFromPalette` | 邊界差一 |
| `FontRange` 的 `strtol` | 數字截成 `u8`、空區段讀成 0、`"0x30-"` 被接受且範圍為空 |
| 換行位移 | 固定用 `text_height(true)`，不管 `x2` |
| `.fnt` 檔頭 | 只比對前 7 個位元組 |
| 音樂音量 | `Mix_VolumeMusic` 對 `Mix_HookMusic` 的輸出無效：音量鍵（Shift 加 `+`／`-`）與 F9 靜音都不改變音樂的實際輸出。`rust/oracle/music-volume.sh` 在 C++ 參考版第 1 關戰場錄音確認，按 Shift+`-` 十次、或按 F9 一次，前後各 8 秒的 RMS 都維持在同一水準 | Rust 預設照搬，`MixerAudio::set_music_volume_applied(true)` 可讓它生效 |
| `MusicManager::currentFile_` | 從不更新，每次 `playSong` 都重新開檔 |
| `stopMusic` | 只清 `is_playing`（`Mix_HaltMusic` 被註解），之後 `resume` 從原處繼續 |
| `SoundManager::loadSounds` | 忽略 `loadSound` 回傳值，載入失敗的樣本仍佔一個索引 |
| 沒有空通道 | 每次播放都記一筆 error 日誌 |
| `createAgent(true)`、`reset(true)` | `onlyWomen ? true : ...` 讓性別旗標為真 |
| `IPAStim` 建構後 | `effect` 為 0（先設 50 又被預設引數蓋掉） |
| `calculateReloadingCost` | 剩餘彈藥超過容量時為負值 |
| `MenuText` 寬度 | 只增不減，置中位置用較大的舊寬度計算 |
| `TeamListBox` 行判定 | 內容起點上方 13 像素內也算第 0 行（有號整數除法向零截斷） |
| 切換鈕快速鍵 | 會解析 `&`，但 `addToggleAction` 不登記快速鍵 |
| `FliMenu` 播放中按 Esc | `handle_unmapped_key` 一律回真，不回上層 |
| `doInitialize` 失敗 | 不顯示錯誤，主迴圈直接結束 |
| HD 背景複製 | `copyFromBackground` 1:1 複製，背景卻是 640×400 拉伸到 480；`selectmenu` 在 HD 下以 `mapY` 座標複製，取到錯位的列 |
| FLI 在 HD | 兩條 HD 分支都沒改 FLI，仍以 2 倍畫在左上 640×400，下方黑邊 |
| `Cars::offset_of_driver` | `uint8`，`driverindx` 永遠不相符，駕駛改由 `addPassenger` 產生 |
| LargeDoor | 行人座標 x、y 對調；`isBlocker` 的 z 判斷錯誤 |
| 超過 8 把的武器 | 裝不下仍然 `setOwner` |
| 射擊武器之間切換 | 只送出 `ShootingWeaponSelected` false，不送 true |
| `init_minimap` | 座標轉換做兩次 |
| `SurfaceType::UNKNOWN` | 值 0x11，與 walkdata 0x11 相撞 |
| 對火車車廂 `dynamic_cast<TrainHead*>` | 得到 null |
| ObjEliminate | 不送任務目標事件 |
| 第 49 關 38 個行人的 tz | 超出地圖高度（13 到 31），由 `setSurfaces` 改成 `mmax_z - 1` |
| 地表 0x11 邊角 (x+1, y+1) | 標記上一層的點，推入待定義清單的卻是同一層的點 |
| 地表 0x00／0x10 下一層不可走 | 直接 `continue`，該點停在 `m_fdDefReq`（原版共 174 點） |
| `getShootableTile` | `bz-- > 0` 找到後多減一次：斜坡上的 `oz` 多半不依坡度；到最底層時 `surfaceAt(-1)` 得 Unknown 算實心，一定找得到 |
| `checkIfBlockersInShootingLine` 的 `maxr` | 預設 -1，與 `checkBlockedByTile` 的 `assert(distanceMax >= 0)` 矛盾 |
| `getPathLengthBetween` | 只檢查地圖格視線，不算路徑（C++ 的 TODO） |
| `moveToDir` 的 `dir_modifier` | 非定點分支連續的 `if` 讓它從 1 直接變成 4，`dir_modifier == 3` 永不成立 |
| 出界判斷 | `(int)floor(px)/256` 向零截斷，行人可越過西、北邊界最多 255 單位，ox／oy 繞回 |
| `createPath` 結束條件 | 任何鄰點有 Constant 旗標就結束，路徑可能停在目標旁的格子再套目的地偏移 |
| `doMove` 距離 | 不考慮 z（C++ 的 TODO） |
| WalkToDirection 負 offX | 比較方向寫錯 |
| `diffuseImpact` 高度檢查 | `gtz > max_z` 用 `cos(angx)`，另一處用 `cos(angz)` |
| `verifyHostilesFound` | 連帶移除載著敵人的車 |
| 小隊迴圈 | 跑 `0..size()` 並取 `member(i)` |
| Walk 的 resume | 蓋掉 failed 狀態 |
| 暫停已暫停的動作 | 存下的狀態是 Suspended |
| WalkBurn | 忽略 WaitForAnim |
| Follow、FollowToShoot | `target_state` 不清掉 |
| `insertHitAction` | 不看 suspend 的結果 |
| `addActionUseMedikit` | 不檢查是否已有動作 |
| 選醫療包 | `ShootingWeaponSelected` false 送兩次 |
| 讀檔時間 | `setTime` 的參數由右至左求值，讀檔後時間回到 85 年 1 日 0 時（C++ 存檔對拍確認） |
| 作弊碼 | `cheatAccelerateTime` 沒有作用；`cheatResurrectAgents`、`cheatOwnAllCountries` 是空的 |
| `FliGameLost` | 分支走不到，工廠不建立 |
| 公司設定改名面板 | AI 切換鈕仍顯示 |
| 地圖、研究在 HD | 沒有 `mapY`，地區與進度圖畫在 400 高的座標上（HD 分支也沒改這兩檔） |
| 隊伍裝備 | 離開時分頁重設但切換鈕沒選回「裝備」；右鍵切換出任務後不更新「接受」鈕；拖曳放回原隊員時武器移到裝備欄最後 |
| 存檔名稱 | 1.2 版以前的財團顏色取最後一個符合者。C++ 存的名稱若在位元組上限處切斷 UTF-8，讀回時壞位元組以 U+FFFD 取代 |

## 音樂（fs-opl 與 libADLMIDI 的差異）

C++ 版以 libADLMIDI（bank 19，即 `SAMPLE.OPL` 的轉存）加 Nuked OPL3 播放。fs-opl 直接依 AIL V2.14 原始碼實作 XMI 序列器與 Yamaha 驅動，晶片用 `nuked-opl3` crate（LGPL-2.1-or-later，與 libADLMIDI 內附版本逐取樣相同）。對拍結果與方法見 `rust/crates/fs-opl/src/lib.rs`。

| 項目 | libADLMIDI | fs-opl |
|---|---|---|
| 聲部配置 | 自有 allocator | AIL 循環配置與優先權搶奪；同時發聲的音色相同，所在晶片聲道不同 |
| 同一 tick 的事件順序 | 換音色排在 Note On 前 | 先放開到期的音，再依序處理事件 |
| 間隔位元組 0 | 0 tick | 1 tick（AIL `serve_driver`）；SYNGAME 第 2 首從開頭起晚 1 tick |
| 曲終 | `ENABLE_END_SILENCE_SKIPPING` 去掉 EOT 前的間隔，並補 1 秒靜音 | 依 EOT 時間，不補靜音；循環每圈最多差 8 tick |
| 速度 | 轉成整數 PPQN 近似，INTRO 慢約 0.056% | 固定 120 Hz |
| 啟動延遲 | 約 43 ms | 約 15 ms |
| 輸出增益 | 內附 Nuked 有 pan law，置中每聲道 -3 dB | 晶片輸出套同樣增益 |
| 換曲 | 同一行程連播會殘留音色快取 | 每次選曲完整重設 |

## 圖形資料層（fs-engine gfx）

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| 解碼讀到資料範圍外 | 越界讀取 | 讀成 0；sprite、tile、調色盤、logo 皆同 |
| 6 位元調色盤的 alpha | `mselect.pal`、`hpal0N.dat` 兩條路徑未設，之後 `setPalette` 補 255 | 轉換時即設 255 |
| cp437 對照碼位 1600 | `codePoint > sizeof(table)` 讀陣列外一格 | 視為沒有對應 |
| 字形排不進圖集、建貼圖失敗 | 未定義或忽略 | 回傳 `false` 或 `Err` |
| `LogoManager::draw` 顏色 ≥ 8、負值、無效編號 | 越界 | 不畫 |
| 動畫表損壞、`fps` 為 0 | 無窮迴圈、除以 0 | 迴圈保護；記錄錯誤並回 `false` |
| 文字壞 UTF-8 | `utf8::next` 不前進而無窮迴圈 | `&str` 必為合法 UTF-8 |
| `setSurfaces` 配置失敗 | `new[]` 失敗回 false | 配置失敗中止程式，函式一律回 true |
| `mdpoints_cp_` 初值 | 未初始化 | 填 0 |
| 地表陣列越界（`checkBlockedByTile`、`isTileSolid`、`getWalkableClosestByZ`、越界的大門格與行人起點） | 未定義行為 | 讀成 0、當作不可走、略過並記錄錯誤；原版 50 關不會走到 |
| `pTargetPosW` 為空又需要時 | 解參考 null | 寫入時略過，讀取時記錄錯誤回 32；C++ 的呼叫者都不會走到 |
| 尋路地表索引越界 | 越界讀寫 | 記錄錯誤，該鄰點當作不可走 |
| `createPath` 找不到下一點又回到同樣狀態 | 不斷推入 (0,0,0) 直到記憶體用盡 | 偵測到重複狀態就清空路徑，初始化回 false；會結束的情況與 C++ 相同 |
| `buildFinalDestinationPath` 路徑為空 | 對空 list 呼叫 `back()` | 略過 |
| `hold_on.path_blocker` 為空 | 解參考 null | 視為不擋路 |
| `moveToDir` 方向 ≥ 256、或非定點且 `bounce=false` 時碰牆 | 每步位移 0 或一直重試同方向，迴圈不會結束 | 記錄錯誤後停下；只在 C++ 確定不會結束時觸發 |
| 尋路除錯輸出 | 起點不可走時 `printf` 兩行 | `log::debug` |
| 行為取出期間收到的事件 | 當下重入處理 | 放回後依序投遞。可觀察後果：持槍者收槍時被說服者跟著收槍並廣播 WeaponCleared，持槍者的警察元件在 C++ 同一輪走到 Default，Rust 停在 CheckReengageOrDefault，下一輪才前進 |
| `hitsByObject`、`persuadedSet` 走訪順序 | 依指標位址 | 依種類再依索引 |
| `ProjectileShot` 起點與瞄準點重合 | `inc` 未初始化 | 取 0 |
| `diffuseImpact` 的 assert | assert | 記錄錯誤 |
| 行為、動作的 null 情況（ShootAction 沒有 currentAction、被說服者 owner 非行人或為空、丟武器索引越界、火車鏈走到盡頭、統計時 weapon owner 為空、停用武器動作時沒有 owner） | 當機 | 記錄錯誤後略過 |
| `dropAllWeapons` 取不到 twd | 未定義 | 用 0 |
| `FontRange` 上限 255 | `uint8_t` 迴圈變數繞回 | 到 255 即停 |
| sprite 圖集緩衝區初值 | 未初始化 | 預填 255（透明） |
| 字型缺 `A` 的 sprite、CJK 圖集缺失 | 空指標取值 | 回 `InitializationFailed` 或略過還原 |
| CJK 字型包載入失敗 | 圖集指標變空，字型仍握舊指標 | 保留原圖集與字型綁定 |
| 自訂動畫文字檔的 `sscanf` | 讀不到 `%c` 時用未初始化變數；每行 1024 位元組上限 | 視為不翻轉；不限行長 |

## 音效（fs-engine sound）

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| 混音後端 | SDL_mixer，載入時 `SDL_ConvertAudio` 轉成 S16 立體聲 | 純 Rust `Mixer`，保留 8 位元原始樣本，算繪時線性內插到輸出取樣率，輸出 f32 並夾在 ±1；取樣點與 SDL 不逐位元相同 |
| 音樂取樣率 | `adl_init(44100)`，SDL 再轉到裝置 | `MusicPlayer` 以 44100 Hz 合成，輸出取樣率不同時線性內插 |
| 音色庫 | libADLMIDI 內建 bank 19 | 第一次 `play_song` 讀玩家的 `SAMPLE.OPL` 並快取；讀不到只記錄錯誤、不播 |
| 音樂檔開啟失敗 | `SDL_CloseAudio()` 加 `adl_close()`，整個音訊關閉，播放器指標懸空 | 只丟掉音樂來源，音效不受影響 |
| 音效 tab/dat 損壞 | 對 NULL 做指標運算、越界讀 | 記錄錯誤並略過；原版資料不會觸發 |
| VOC 標記區塊（4） | SDL_mixer 讀 2 位元組後多略過一次區塊長度 | 依宣告長度略過；原版資料沒有此區塊 |

## kernel 任務外資料層

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| `Weapon::submittedToSearch_` | 放在 `Weapon` | 放在 `WeaponManager`，`Weapon` 建立後不變、以 `Arc` 共用 |
| `ModManager` | 延遲建立加 `preFetch_` | 建構時一次建立 18 個 `Mod` |
| 研究項目 | 完成即 `delete` | arena 保留到下次 `reset` 或讀檔，供事件接收端讀取；之後舊 `ResearchId` 失效 |
| 小隊成員 | 指向冷凍艙幹員的指標 | 存冷凍艙欄位索引，對外以幹員 id 存取；讀檔後的指向與 C++ 相同（已對拍） |
| 不存在的武器或 Mod 類型 | 取得 NULL 後解參考 | 回 `None` 並略過 |
| 研究讀檔失敗、資金係數越界、每小時資金為 0、護盾耗彈參數為 0 | 當機、越界讀、除以 0 | 回 false、不更新、取 0、略過消耗 |
| 讀檔串流失敗 | 照宣稱的數量跑完迴圈 | 中斷迴圈 |
| 讀檔時清除冷凍艙第 4 格以後 | `destroyAgentSlot(i)` 把冷凍艙索引當小隊索引，越界寫入 | 直接刪除冷凍艙第 `i` 格 |
| 研究名稱在多位元組字元中間截斷 | 保留位元組 | 讀回時壞位元組以 U+FFFD 取代 |
| `createAgent` 兩個 `rand()` 引數 | 求值順序未指定，GCC 由右至左 | 固定先抽性別再抽名字（與 GCC 版相同） |

## 選單框架（fs-engine menus、base_app）

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| FLI 壞資料 | 指標越界讀寫；0 大小子區塊無窮迴圈；byte-run 讀過檔尾 | 越界讀成 0、越界寫捨棄；0 大小子區塊回 -1；資料讀完就停。合法資料 1528 格一致 |
| FLI `offscreen_` 初值 | 未初始化 | 填 0；第一格都是整張畫面，結果不受影響 |
| 全域錯誤訊息、`TextField::emptyLbl_`、`Widget::widgetCnt` | 全域或靜態 | 放在 `MenuResources` 或各選單；widget id 只在同一選單內唯一 |
| `setTextFormated` | `vsprintf` 寫進 200 位元組暫存區，超過越界 | 不截斷；引數不足輸出空字串 |
| widget 回呼選單 | widget 持有選單指標 | widget 由 `MenuBase` 持有、以 id 指稱；ListBox 只帶行號 |
| `destroy` | 主程式在 `run` 後呼叫 | `Drop` 呼叫 |
| 命令列解析 | CLI11 | 自寫，支援同樣的寫法 |
| 讀設定的時機 | `initialize` 內 | 主程式開視窗前先讀，因為顯示設定檔要在開視窗前決定 |
| `addImageOption` 的 sprite 不存在 | 空指標取值 | 寬高記為 0 |
| 系統語言 | `SDL_GetPreferredLocales`，只認 en、fr、it、de | 先讀 `LC_ALL`、`LC_MESSAGES`、`LANG`，再讀作業系統偏好清單（`sys-locale`）；另認 `ja` 對應日文，`zh` 依文字與地區對應繁體或簡體中文（文字 Hant 繁體、Hans 簡體優先，其次地區 TW、HK、MO 繁體，CN、SG、MY 簡體；只有 `zh` 或地區不認得時為繁體），讓中日文系統第一次啟動就進對應語言。設定檔 `language` 非 0 時不受影響 |

## kernel 任務模擬

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| 以指標為鍵的集合（hostiles、friends、persuaded） | `std::set<T*>`，走訪順序依記憶體位址 | 以 `ObjRef`／`PedId` 為鍵的 `BTreeSet`／`BTreeMap`，走訪順序固定 |
| 亂數 | 全域 `rand()` 與 `thread_local` mt19937 | 每個 `Mission` 持有一個 `GameRng` |
| 事件與音效 | 發生處直接送出或播放 | 排入 `mission.events`、`mission.sounds`，由 game 層處理。ShootingWeaponSelected（`addArmedPed` 與對其他行人廣播 WeaponOut、WeaponCleared）與 AgentDied（任務進行中且全隊陣亡時 `endWithStatus(Failed)`，條件見「刻意不照做」的全隊陣亡後的結算統計）帶來的 kernel 狀態變更，C++ 在 `GameplayMenu` 的監聽，Rust 在 kernel 內；對拍工具 `dump_kernel.cpp` 的 `GameplayListeners` 照抄 C++ 這兩段（AgentDied 含補丁 0009 的條件） |
| AnimWindow 0x24 的消失動畫 | 編號 1975、1976 超出 HSTA 的 1970 個動畫，讀到索引表外；結果依記憶體內容而定（初值 0 時 `anim=4`，0xAA 時當機），對拍補丁 `0002-oracle-animwindow-0x24.patch` 讓參考版也不播放 | 記錄錯誤、不播放（第 32、34 關） |
| `load_level_data` 短檔 | `memcpy` 越界讀 | 補零 |
| 索引越界（pindx、vindx、scenario） | 越界讀 | 當作找不到 |
| 沒有車頭的 TrainBody、對非汽車 `setDriver`、MediKit／EnergyShield 的 null | 解參考 null | 記錄錯誤後略過 |
| 走訪中刪除地上武器 | 迴圈內 `erase`，tick 中撿武器為未定義行為 | 以索引走訪 |
| `precision` 沒有射擊時 | 除以 0 | 回 0 |
| `Mmuu32::isIn_All`、`Mmuu32::rm` | 無窮迴圈、解參考 `end()`（都沒有呼叫路徑） | 回 true、走到尾端就停 |
| 文字壞 UTF-8 | 無窮迴圈 | 不會 |
| `setSurfaces` 配置失敗 | `new[]` 失敗回 false | 配置失敗中止程式，函式一律回 true |
| `mdpoints_cp_` 初值 | 未初始化 | 填 0 |
| 地表陣列越界（`checkBlockedByTile`、`isTileSolid`、`getWalkableClosestByZ`、越界的大門格與行人起點） | 未定義行為 | 讀成 0、當作不可走、略過並記錄錯誤；原版 50 關不會走到 |
| `pTargetPosW` 為空又需要時 | 解參考 null | 寫入時略過，讀取時記錄錯誤回 32；C++ 的呼叫者都不會走到 |
| 尋路地表索引越界 | 越界讀寫 | 記錄錯誤，該鄰點當作不可走 |
| `createPath` 找不到下一點又回到同樣狀態 | 不斷推入 (0,0,0) 直到記憶體用盡 | 偵測到重複狀態就清空路徑，初始化回 false；會結束的情況與 C++ 相同 |
| `buildFinalDestinationPath` 路徑為空 | 對空 list 呼叫 `back()` | 略過 |
| `hold_on.path_blocker` 為空 | 解參考 null | 視為不擋路 |
| `moveToDir` 方向 ≥ 256、或非定點且 `bounce=false` 時碰牆 | 每步位移 0 或一直重試同方向，迴圈不會結束 | 記錄錯誤後停下；只在 C++ 確定不會結束時觸發 |
| 尋路除錯輸出 | 起點不可走時 `printf` 兩行 | `log::debug` |
| 行為取出期間收到的事件 | 當下重入處理 | 放回後依序投遞。可觀察後果：持槍者收槍時被說服者跟著收槍並廣播 WeaponCleared，持槍者的警察元件在 C++ 同一輪走到 Default，Rust 停在 CheckReengageOrDefault，下一輪才前進 |
| `hitsByObject`、`persuadedSet` 走訪順序 | 依指標位址 | 依種類再依索引 |
| `ProjectileShot` 起點與瞄準點重合 | `inc` 未初始化 | 取 0 |
| `diffuseImpact` 的 assert | assert | 記錄錯誤 |
| 行為、動作的 null 情況（ShootAction 沒有 currentAction、被說服者 owner 非行人或為空、丟武器索引越界、火車鏈走到盡頭、統計時 weapon owner 為空、停用武器動作時沒有 owner） | 當機 | 記錄錯誤後略過 |
| `dropAllWeapons` 取不到 twd | 未定義 | 用 0 |

## 中文簡報

| 項目 | 極道梟雄 C++ 版 | Rust remake |
|---|---|---|
| 繁體中文簡報來源 | 讀 FreeSynd 資料夾的 `lang/chinese-tw/missNN.txt`，由玩家先跑 `tools/apply_public.py` 產生 | 有 txt 就照讀；沒有時由原版 `MISSnn.DAT` 加編譯時內嵌的 `translations_public/missNN.json` 在記憶體中產生，內容與 `apply_public.py` 逐位元組相同（50 關已對拍） |
| 日文、簡體中文簡報來源 | 沒有這兩種語言 | 讀 `lang/japanese/missNN.txt`、`lang/chinese-cn/missNN.txt`（格式同繁中），沒有時讀原版英文 `missNN.dat`。沒有內嵌譯文 |

## 遊戲層（fs-game 第一段）

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| 音訊初始化 | `initialize` 內開 SDL_mixer | 平台層在初始化前開 cpal，再呼叫 `on_audio_device`；沒有裝置時靜音執行 |
| 研究完成事件 | 各選單的監聽回呼 | 只有研究畫面在 tick 處理，地圖與隊伍裝備直接清掉。C++ 的監聽在選單沒顯示時本來就沒有作用 |
| 清單框內容 | 監聽模型自動更新 | 顯示前、時間推進後、動作後重設模型 |
| ModManager | 建構時載入 | `initialize` 時重建，因為需要語言檔 |
| 地區貼圖緩衝區、彈藥容量 0、沒有 logo、地區顏色找不到 | 未初始化讀取、除以 0、越界 | 補零、不畫彈藥條、右箭頭不做事、用黑色 |
| 日誌 | `game.log` | `game.log` 另轉一份到 stderr |
| 自動化 | 無 | `FSR_SCRIPT`（輸入腳本）、`FSR_FIXED_DT`、`FSR_SEED`、`FSR_SYND_DATA` 與 `FSR_DATA_DIR`（設了就不讀 `freesynd.ini`）、`FSR_PROFILE`（蓋過 `user.conf`） |

## 遊戲層（fs-game 第二段）

簡報、戰場、結算、小地圖與隊伍選取。

| 項目 | C++ 參考版 | Rust remake |
|---|---|---|
| 沒有任務時的戰場、結算 | 解參考空指標 | `handle_before_show` 回傳 false |
| kernel 事件 | 監聽回呼當下執行 | 每次 kernel 呼叫後取出 `Mission::events` 與 `Mission::sounds` 派送，小地圖先、選單後；處理中新推入的事件同一輪接著處理 |
| 結算的研究完成事件 | `handleMissionEnd` 期間暫時登記監聽 | 結算後從 `ctrl.events` 取出 `ResearchEnded`，其餘丟棄 |
| 簡報畫面的研究完成事件 | 沒有監聽者 | 取出後丟棄 |
| 任務亂數 | 全域 `rand()` 加 thread_local mt19937（random_device 播種） | GameRng 移進任務、結算時收回；mt19937 由建構時的種子衍生 |
| MapRenderer | 物件池與鏈結串列；左 Alt 畫路徑 | 每格一個 Vec，插入規則相同；沒有路徑除錯 |
| Alt 點地圖 | printf | `log::debug!` |
| `mission_->ped(slot)` 超出行人數 | 越界 | 視為不存在 |
| 小地圖材質 | 地圖大於材質時越界寫入 | 只寫材質範圍內 |

照搬的 C++ 行為：

| 行為 | 影響 |
|---|---|
| 抓到敵方幹員時，`transferAgentToCryoChamber` 把小隊以外所有 `OG_DM_AGENT` 行人都招入，不檢查是否被說服或已死亡 | 任務結束時冷凍艙多出幹員 |
| `check_leader` 選第一個可選、不是原隊長的欄位，不管該欄位有沒有被選取 | Ctrl 群組選取後的隊長可能不在選取中 |
| `setIPAForAgent`、`centerMinimapOnLeader` 以欄位當行人索引 | 幹員欄位與行人索引不一致時指到別人 |
| `scrollOnX` 與 `scrollOnY` 都捲動時，`change` 只取 y 的結果 | 斜向捲動的重繪判斷 |
| 找游標目標時後找到的覆蓋先找到的；武器不更新射程判斷 | 游標形狀 |
| F1 到 F4 得到索引 252 到 255 | 鍵位對應 |
| `handleLeave` 不重設射擊、Tab 等狀態 | 回到戰場時狀態沿用 |
| `checkNewWeaponFound` 在武器移回冷凍艙之後才檢查 | 永遠找不到新武器 |
| 結算畫面的分隔線與 logo 沒有經過 `mapY` | HD 版面位置 |
| 戰場小地圖的十字線初始座標在 viewport 外 | 第一個 tick 之前不畫 |

遊戲層第二段試玩時確認的照搬行為：

| 行為 | 依據 |
|---|---|
| 點擊同一格上的車輛時上車失敗 | `initMovementToDestination` 遇到同一格就失敗 |
| 遊戲層對 ShootingWeaponSelected、AgentDied 只更新選取 | kernel 已處理持槍名單、廣播與全隊陣亡（ADR 0004 補充）；遊戲層再做一次會讓任務結束多次、統計乘倍 |
