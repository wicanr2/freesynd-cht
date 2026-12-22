# 極道梟雄 Rust remake：Android 觸控介面設計

狀態：設計稿，待簽核。日期 2026-12-09。
視覺稿在 [`mockups/`](mockups/)，由 [`gen_mockups.py`](gen_mockups.py) 產生。遊戲畫面都是抽象占位方塊，不含原版美術。

## 1. 原則

原版是滑鼠遊戲。引擎的每個畫面只認三種輸入：滑鼠移動、滑鼠鍵按下與放開、鍵盤按鍵。Android 版在引擎前面加一層翻譯，把手指事件轉成這三種輸入，引擎主流程不改。

- 翻譯層只做兩件事：手勢辨識，以及把辨識結果換成引擎事件。它不直接呼叫遊戲邏輯。
- 覆蓋層顯示什麼，由引擎每幀回報的唯讀快照決定：目前畫面、可點區域、熱鍵、文字輸入焦點、戰場選取狀態。覆蓋層不寫死選單座標，所以 640×400 與 640×480 兩種畫布共用同一套程式。
- 原版元件在手機上夠大就直接點，不夠大才另給放大的代理元件。代理元件送出的仍是「在原元件位置點一下」。
- 螢幕鎖定橫向。

術語依 [`CONTEXT.md`](../../../CONTEXT.md)。下文的「畫布」指固定邏輯畫布，「覆蓋層」指畫在畫布之上或黑邊上的觸控元件，「px」指畫布邏輯像素，「dp」指 Android 密度無關像素。

## 2. 引擎輸入盤點

依據 C++ 參考實作 `freesynd/`，分支 `i18n/zhtw-briefings`，commit `6f34330`。

### 2.1 戰場的滑鼠語意

出處：`game/menus/gameplaymenu.cpp` 的 `handleMouseMotion`（471 行）、`handleMouseDown`（677 行）、`handleClickOnWeaponSelector`（765 行）、`handleClickOnMap`（802 行）、`handleClickOnMinimap`（854 行）、`handleMouseUp`（913 行）。

| 區域 | 輸入 | 行為 |
|---|---|---|
| 地圖（x ≥ 128） | 滑鼠移動 | 判定游標下的目標：路人、車輛、地上的武器。點擊時用的就是這個結果 |
| 地圖 | 左鍵 | 無目標：選取中的幹員走到該點。路人：跟隨。車輛：上下車。武器：撿起 |
| 地圖 | 右鍵按住 | 朝游標位置或目標開火。按住期間移動游標會更新瞄準點，放開停火 |
| 地圖 | 左右鍵同時 | IPA 全開，並朝點擊處邊走邊打 |
| 地圖 | 中鍵拖曳，或按住 Tab 移動 | 捲動地圖，位移乘上 3.0 |
| 幹員選取格 | 左鍵 | 只選這名幹員 |
| IPA 條 | 左鍵按下與拖動 | 設定數值。該幹員在選取中時，選取中的幹員一起變動 |
| 全選條 | 左鍵 | 在全隊與單人之間切換 |
| 武器格 | 左鍵 | 選取或取消選取隊長的武器，其他選取中的幹員跟著換同類武器 |
| 武器格 | 右鍵 | 丟棄該武器 |
| 小地圖 | 左鍵 | 選取中的幹員走到該位置 |

勸服器是武器格裡的一件裝備。選定後，幹員靠近可勸服的目標就會自動發動（`kernel/src/ia/behaviour.cpp` 的 `PersuaderBehaviourComponent::execute`），不需要另外的點擊。

FreeSynd 沒有拖曳框選。多選只有 Ctrl 加選取，以及全選。

### 2.2 鍵盤與修飾鍵

| 鍵 | 畫面 | 行為 | 出處 |
|---|---|---|---|
| 1 到 4 | 戰場 | 選取幹員。400 ms 內連按兩次，畫面置中到該幹員 | `gameplaymenu.cpp` `handleUnMappedKey` |
| 0 | 戰場 | 全選切換 | 同上 |
| 方向鍵 | 戰場 | 捲動地圖，一次 16 px | 同上 |
| W A S D | 戰場 | 平滑捲動 | `handleTick` |
| F5 到 F8 | 戰場 | 選取隊長的第 1 到第 4 件武器 | `handleUnMappedKey` |
| P | 戰場 | 暫停與恢復 | 同上 |
| Esc | 戰場 | 放棄任務 | 同上 |
| Space | 戰場 | 任務結束後進入結算動畫 | 同上 |
| Ctrl + D | 戰場 | 選取中的幹員自毀 | 同上 |
| F1 到 F5 | 主選單 | 五個項目 | `mainmenu.cpp` |
| 左、右 | 世界地圖 | 上一個、下一個可選領地 | `mapmenu.cpp` `handleUnMappedKey` |
| 上、下 | 世界地圖 | 稅率加減 1% | `mapmenu.cpp` `registerHotKey` |
| 左、右 | 任務簡報 | 上一頁、下一頁 | `briefmenu.cpp` |
| 上、下 | 研究 | 經費加減 | `researchmenu.cpp` |
| Enter、Esc | 公司設定子面板 | 確定、取消 | `confmenu.cpp` |
| 項目文字中 `&` 後的字母 | 各選單 | 觸發該項目，例如接受 A、選單 M、簡報 B | `engine/src/menus/widget.cpp` `Option` 建構式 |
| Esc | 各選單 | 回上一層 | `engine/src/menus/menu.cpp` `keyEvent` |
| F9、F10 | 全域 | 音樂開關、音效開關 | 同上 |
| +、− | 全域 | 音效音量。加 Shift 是音樂音量 | 同上 |
| 文字輸入 | 文字欄位有焦點時 | 逐字插入。另認方向鍵、Backspace、Delete、Home、End | `widget.cpp` `TextField::handleKey` |

| 修飾鍵 | 情境 | 語意 |
|---|---|---|
| Ctrl | 點幹員選取格、按 1 到 4 | 加入或移出目前選取 |
| Ctrl | 地圖左鍵：移動、上下車、撿武器 | 排到目前行動之後，不取代目前行動 |
| Ctrl | 武器格左鍵、F5 到 F8 | 醫療包與能量護盾：選取中的幹員全部使用 |
| Ctrl | 武器格右鍵 | 丟棄動作排到目前行動之後 |
| Ctrl | 世界地圖稅率 | 一次加減 10% |
| Shift | + 與 − | 調音樂音量 |
| Alt | 僅除錯版使用 | 不對應 |

隊伍選擇畫面另外用到右鍵（`selectmenu.cpp` 494、541、620 行）：右鍵點幹員格切換出擊或待命；在武器格按下右鍵並拖到另一名幹員的格子後放開，把武器交給他。

### 2.3 原版元件在觸控螢幕上的實際大小

手機以 800×360 dp、畫布縮放 0.9 dp/px 計，平板以 1280×800 dp、縮放 2.0 dp/px 計。Android 建議的最小觸控目標是 48 dp。

| 元件 | 畫布尺寸 px | 手機 dp | 平板 dp |
|---|---|---|---|
| 主選單項目行距 | 34 | 31 | 68 |
| 一般選單按鈕行距 | 28 | 25 | 56 |
| 清單行距 | 14 | 13 | 28 |
| 存檔格行距 | 24 | 22 | 48 |
| 簡報的情報、增強鈕高 | 10 | 9 | 20 |
| 幹員選取格 | 64×46 | 58×41 | 128×92 |
| IPA 條（行距 14） | 56×10 | 50×9 | 112×20 |
| 全選條 | 128×10 | 115×9 | 256×20 |
| 武器格 | 32×32 | 29×29 | 64×64 |
| 路人命中框 | 21×34 | 19×31 | 42×68 |

手機上幾乎所有原版元件都小於 48 dp，平板上清單與 IPA 條仍不足。第 4 到第 6 節的設計都是為了補這個差距。HD 畫布 640×480 在手機上的縮放是 0.75 dp/px，戰場面板更小，選單因 Y 座標放大 1.2 倍，垂直尺寸與 640×400 相同。

## 3. Android 輸入能力查證

### 3.1 查證結果

| 項目 | NativeActivity 後端 | GameActivity 後端 |
|---|---|---|
| `show_soft_input`、`hide_soft_input` | 0.6.1 起可用，以 JNI 呼叫 `InputMethodManager` 實作 | 轉呼叫 `GameActivity_showSoftInput` |
| `text_input_state()` | 回傳空字串的占位值 | 經 `GameActivity_getTextInputState` 取得文字、選取範圍、組字範圍 |
| `set_text_input_state()`、`set_ime_editor_info()` | 空實作，註解標明不支援 | 轉呼叫 GameActivity 對應函式 |
| `InputEvent::TextEvent`、`TextAction` | 不產生，只有 `MotionEvent` 與 `KeyEvent` | 產生。`TextEvent` 帶整段文字與組字範圍 |
| 中文輸入法組字 | 收不到 | 經 `TextEvent` 取得 |

以上依 android-activity 0.6.1（2026-03-30 發布）原始碼。0.6.0 的更新紀錄沒有 NativeActivity 軟鍵盤的條目，0.6.1 才列出「Support for `AndroidApp::show/hide_soft_input()` APIs in the `native-activity` backend」。0.6.1 同時把 GameActivity 升到 4.4.0，並註明不再相容 2.0.2。

winit 0.30.12 在 Android 的行為：

- `Window::set_ime_allowed(true)` 只呼叫 `show_soft_input(true)`，文件寫「iOS / Android: This will show / hide the soft keyboard」。
- `set_ime_cursor_area`、`set_ime_purpose` 在 Android 標為 Unsupported。
- 輸入事件只處理 `MotionEvent` 與 `KeyEvent`。`TextEvent` 落到 `_ => warn!("Unknown android_activity input event ...")`，不會轉成任何 winit 事件。
- 整個 Android 後端沒有送出 `WindowEvent::Ime`。`KeyboardInput` 事件的 `text` 欄位固定是 `None`。
- `InsetsChanged`、`ContentRectChanged` 只記一行 TODO。
- winit 0.30.12 依賴 android-activity 0.6.0，並以 `android-native-activity`、`android-game-activity` 兩個 feature 選後端。
- master 分支（`winit-android/src/event_loop.rs`）現況相同：`TextEvent` 未處理，`safe_area` 固定回傳 0。

### 3.2 結論

玩家可以用系統中文輸入法命名，但不能靠 winit 的 IME 事件。做法是由 Java 端開一個 Android 原生的輸入對話框，組字與選字都在對話框內完成，引擎只收到最後的字串。細節見第 7 節。

連帶的技術選擇：

- 後端用 GameActivity。它繼承 `AppCompatActivity`，可以直接疊 Android 原生元件。專案需要 Gradle 與一個繼承 `GameActivity` 的 Java 類別，這個類別同時承擔檔案選擇、安全區回報與震動。
- android-activity 用 0.6.1，GameActivity AAR 用 4.4.0。
- 不採用「在畫布內即時顯示組字」。技術上可以在 GameActivity 後端每幀輪詢 `AndroidApp::text_input_state()` 繞過 winit，但 android-activity 原始碼註明底層呼叫不是執行緒安全，行為未查證。列為未決問題。
- 若日後被迫改回 NativeActivity：軟鍵盤只能送出有鍵碼對應的字元，中文無法輸入。替代方案是預設名稱清單，或仍以 JNI 開原生對話框，後者需要自備 Java 類別。

### 3.3 字型與長度的連帶限制

- 引擎的文字欄位只接受字型裡有的字（`TextField::handleKey` 呼叫 `isPrintable`）。字型包除了畫面用字，另收該語言通行編碼的全部漢字，供玩家取名：繁中 Big5、日文 JIS X 0208、簡中 GB2312（`rust/tools/fonts/charsets.py`）。日文另收全部假名。字集以外的字會被丟棄；觸控輸入對話框以同一個字集過濾並提示略過幾個字（`fs_engine` 的 `typeable_charset`，西文語言只有原版字型的 CP437 字元）。
- 文字欄位的上限以 UTF-8 位元組計，與存檔的固定欄位相同：公司與玩家名稱 16、存檔名稱 31。一個漢字佔 3 個位元組，公司名稱最多 5 個漢字或 16 個英文字。放不下的字在輸入時就不收，畫面上看到的名稱就是存檔裡的名稱。C++ 以字元數計長，超過 5 個中文字的名稱會在存檔時被切斷。

## 4. 版面與覆蓋層元件

![版面與安全區](mockups/01-layout-safe-area.svg)

### 4.1 畫布擺放

1. 取視窗大小，扣掉左右兩側的瀏海 inset，得到可用矩形。
2. `scale = min(可用寬 / 畫布寬, 可用高 / 畫布高)`，畫布在可用矩形內置中。
3. 單側黑邊寬 `bar = (可用寬 − 畫布寬 × scale) / 2`。

| 裝置 | 畫布 | 縮放 dp/px | 畫布大小 dp | 單側黑邊 dp | 模式 |
|---|---|---|---|---|---|
| 手機 800×360，瀏海 32 | 640×400 | 0.90 | 576×360 | 96 | 停靠 |
| 手機 800×360，瀏海 32 | 640×480 | 0.75 | 480×360 | 144 | 停靠 |
| 平板 1280×800 | 640×400 | 2.00 | 1280×800 | 0 | 浮動 |
| 平板 1280×800 | 640×480 | 1.67 | 1067×800 | 107 | 停靠 |

### 4.2 兩種模式

| 項目 | 停靠模式 | 浮動模式 |
|---|---|---|
| 啟用條件 | `bar ≥ 88 dp` | `bar < 88 dp` |
| 元件位置 | 畫在兩側黑邊，每側一欄，欄寬 88 dp | 浮在畫布的地圖區上 |
| 透明度 | 不透明 | 閒置 60%，按下 90%，手指在地圖上操作時其他元件 25% |
| 選單畫面的情境快捷列 | 右側黑邊 | 畫布右緣內側，同樣一欄。遊戲自己的按鈕短邊有 24 dp 以上就直接點，不列；其餘往下找不蓋住遊戲按鈕、清單與輸入欄的位置。稅率鈕長按一次 10% 只有快捷鈕做得到，一律保留。輸入鈕同樣避讓，兩側都避不開時才蓋住 |
| 原版左側面板 | 手機上不直接點，改用放大面板 | 直接點，觸控區依 6.3 節擴大 |

### 4.3 元件規格

| 元件 | 尺寸 dp | 停靠位置 | 浮動位置 | 出現時機 |
|---|---|---|---|---|
| 系統鈕 ☰ | 88×48，浮動 56×56 | 選單在副手側頂端，戰場在主手側頂端 | 主手側上角 | 全程 |
| 返回鈕 | 88×48 | 副手側，系統鈕下方 | 不顯示，用 Android 返回 | 選單畫面 |
| 情境快捷鈕 | 88×48 | 主手側，由上而下，間距 6 | 同左 | 選單畫面，依快照 |
| 幹員鈕 1 到 4 | 88×52 | 副手側，間距 4 | 不顯示，直接點面板 | 戰場 |
| 全選鈕 | 88×48，浮動 76×56 | 副手側，幹員鈕下方 | 地圖區左上角 | 戰場 |
| IPA 鈕 | 88×48 | 副手側底部 | 不顯示 | 戰場 |
| 暫停鈕 | 88×48，浮動 56×56 | 主手側，系統鈕下方 | 系統鈕旁 | 戰場 |
| 武器鈕 | 88×52 | 主手側 | 不顯示 | 戰場 |
| 接續鈕 | 88×52，浮動直徑 76 | 主手側 | 開火鈕上方 | 戰場 |
| 開火鈕 | 88×108，浮動直徑 108 | 主手側底部 | 主手側下角 | 戰場 |
| 繼續鈕 | 200×56 | 畫布底部置中 | 同左 | 任務結束後 |
| 輸入鈕 ✎ | 88×56 | 主手側頂端 | 同左 | 文字欄位有焦點時 |

共通規則：

- 可點元件最小 48×48 dp，元件間距至少 4 dp，距螢幕邊緣至少 8 dp。
- 主手側預設是右側。設定中開啟「左右手對調」後，兩側欄位互換，浮動元件水平鏡射，畫布位置不變。
- 文字欄位有焦點時，字母熱鍵的快捷鈕全部隱藏，避免按鍵被當成文字。
- 標籤用 APK 內遊戲語言的點陣字型（繁中與西文語言 `fonts/chinese-16.fnt`、`chinese-12.fnt`，日文 `japanese-*.fnt`，簡中 `chinese-cn-*.fnt`）置中繪製，取放得下的最大字級與整數倍率。中間有空白的標籤，折成兩行能用更大的字，或一行放不下時，在使較寬那行最窄的空白處折成兩行（`touch_overlay.rs` 的 `layout`）。中日文標籤沒有空白，只會縮小，或在全形斜線之後折行（日文的「ロード／セーブ」）。2400×1080、2.625 dp/px 的手機上四種語言的標籤都放得進元件，由 `touch_overlay.rs` 的測試 `overlay_labels_fit_their_boxes` 檢查。
- 英文標籤一律大寫。字型包的 ASCII 字形各自貼齊格子上緣，沒有共同基線，小寫的 p、g、y 看起來和大寫等高。

### 4.4 安全區

- 視窗設為沉浸模式並延伸到瀏海區。瀏海 inset 由 Java 端的視窗 inset 監聽器取得，經 JNI 傳給 Rust。winit 0.30 不轉送 inset 事件，不能依賴它。
- 畫布與所有元件都放在扣掉瀏海 inset 之後的矩形內。
- 起點在螢幕左右邊緣 16 dp（`EDGE_GUARD_DP`）內的觸控不進翻譯層，落在覆蓋層元件上的除外。停靠欄與浮動元件離可用矩形邊緣只有 8 dp，與保護帶重疊；元件優先，靠邊那 8 dp 照樣能按。從邊緣滑入、經過元件再離開的手指不觸發元件，開火鈕在鈕外放開也不鎖定。
- 沉浸模式（`BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE`）加手勢導覽時，從左右邊緣滑入的第一下只叫出暫時的系統列，不是返回；系統列還在時（約 3 秒內）再滑一次才是返回，App 收到 `nativeOnBackPressed`。系統的返回手勢區是 30 dp，比 `EDGE_GUARD_DP` 寬；起點在 16 到 30 dp 之間的觸控會先進翻譯層，成為返回手勢時再收到取消。App 沒有設定手勢排除區（`setSystemGestureExclusionRects`）。模擬器上的實測見 [platforms.md](../platforms.md)「Android 執行期驗證」。
- 從下緣上滑同樣先叫出系統列。
- inset 相關的 Android API 名稱未在本次重新查證，第 1 期實作時對照官方文件。

## 5. 選單畫面

### 5.1 共通規則

![主選單](mockups/03-main-menu.svg)

| 規則 | 內容 |
|---|---|
| 直接點選 | 手指按下即送滑鼠移動，項目依原版的游標停留效果亮起。手指滑到別的項目，亮起的項目跟著換。放開才送左鍵點擊 |
| 落點容錯 | 落點不在任何可點區內時，取 12 dp 內最近的可點區。超出則視為原始座標，交給引擎判定 |
| 情境快捷列 | 列出本畫面有熱鍵的項目，點一下送出鍵碼。尺寸不足 24 dp 且沒有熱鍵的項目，由快捷列提供同名鈕，在該項目中心代送一次左鍵點擊 |
| 清單精選 | 清單與存檔格的行距不足 48 dp。手指按在清單上時，反白行跟著手指移動，上方放大鏡顯示該行。手指每移動 48 dp 換一行，放開選定，橫向滑出清單 48 dp 取消 |
| 按住重複 | 稅率、經費、翻頁、小地圖捲動可按住。400 ms 後每 80 ms 重複一次 |
| 返回 | 返回鈕與 Android 返回都送 Esc。主選單按返回先跳出離開確認 |
| 右鍵 | 只有引擎回報「接受右鍵」的區域才有。長按 400 ms 送右鍵，震動提示 |

### 5.2 各畫面

| 畫面 | 視覺稿 | 情境快捷列 | 特別處理 |
|---|---|---|---|
| 主選單 | [03](mockups/03-main-menu.svg) | 公司設定 F1、開始任務 F2、載入與儲存 F3、重新開始 F4、退出遊戲 F5 | 無 |
| 公司設定 | [04](mockups/04-company-naming.svg) | 主面板：接受 A、選單 M。子面板：輸入、確定 Enter、取消 Esc | 命名走第 7 節。顏色與標誌的左右箭頭直接點 |
| 世界地圖 | [05](mockups/05-world-map.svg) | 上一個領地 ←、下一個領地 →、稅 − ↓、稅 + ↑、簡報 B、選單 M | 點領地不做容錯吸附，座標原樣送出。稅率鈕長按改送 Ctrl 加方向鍵 |
| 任務簡報 | [06](mockups/06-briefing.svg) | 上頁 ←、下頁 →、情報、增強、接受 A、選單 M | 情報與增強是代點。內文區左右滑動 48 dp 翻頁。小地圖四個區按住重複 |
| 隊伍選擇 | [07](mockups/07-squad-select.svg) | 研究、隊伍、強化、裝備、接受 A、選單 M。副手側加「全員套用」切換鈕 | 幹員格長按是右鍵。武器格長按後拖曳是右鍵拖曳。三個清單用清單精選 |
| 研究 | [08](mockups/08-research.svg) | 經費 + ↑、經費 − ↓、強化、裝備、接受 A、選單 M | 兩個清單用清單精選。經費鈕只在引擎顯示它們時出現 |
| 任務檢討 | [13](mockups/13-debrief.svg) | 接受 A、選單 M | 進入時寫自動存檔 |
| 載入與儲存 | [14](mockups/14-load-save.svg) | 載入、儲存、命名、選單 M | 存檔格用清單精選。選格不彈鍵盤，按命名才彈。名稱為空時按儲存，先填預設名稱 |

![公司設定與命名](mockups/04-company-naming.svg)

![世界地圖](mockups/05-world-map.svg)

![任務簡報](mockups/06-briefing.svg)

![隊伍選擇與裝備](mockups/07-squad-select.svg)

![研究](mockups/08-research.svg)

![任務檢討](mockups/13-debrief.svg)

![載入與儲存](mockups/14-load-save.svg)

## 6. 戰場

![戰場，手機](mockups/09-battle-phone.svg)

![戰場，平板](mockups/10-battle-tablet.svg)

### 6.1 地圖區手勢

![戰場手勢](mockups/11-battle-gestures.svg)

| 意圖 | 手勢 | 判定門檻 | 誤觸防護 | 回饋 |
|---|---|---|---|---|
| 移動、跟隨、上下車、撿武器 | 點一下 | 位移 < 12 dp，且在長按成立前放開 | 位移一超過 12 dp 就改判為捲動，不送點擊 | 落點畫綠色圓圈 300 ms。吸附到目標時圓圈畫在目標上，顏色改黃 |
| 開火，雙手 | 一指按住開火鈕，另一指碰地圖 | 無延遲 | 開火鈕放開立即停火，即使瞄準的手指還按著 | 開火鈕亮起，瞄準點畫紅色準星 |
| 開火，單手 | 在地圖上長按 | 不動滿 350 ms | 可在設定關閉。350 ms 內移動超過 12 dp 改判為捲動 | 成立時震動 10 ms，畫紅色準星 |
| 連續開火 | 快速點一下開火鈕鎖定，之後每次碰地圖都是開火 | 按下到放開 < 250 ms，期間沒有瞄準 | 鎖定時開火鈕持續亮紅並顯示「鎖定」。再點一下解除。進入任何面板或選單自動解除 | 鎖定與解除各震動一次 |
| 改瞄準點 | 開火中拖動手指 | 每 16 ms 最多送一次 | 手指滑出地圖區時，瞄準點停在最後一個區內位置 | 準星跟著手指 |
| 突擊 | 開火中，第二指點地圖 | 第二指位移 < 12 dp | 只在開火中成立。沒有開火時第二指落下是雙指捲動 | 落點畫紅色圓圈 |
| 接續指令 | 接續鈕亮著時點地圖 | 同「點一下」 | 接續鈕是切換鈕，亮著時顯示黃色外框。進入面板或選單不解除 | 落點圓圈改黃色並標序號 |
| 捲動地圖 | 單指拖曳，或雙指拖曳 | 單指位移 ≥ 12 dp，或第二指落下 | 開火模式開啟時單指拖曳是瞄準，此時用雙指捲動 | 畫面跟著手指，比例 1 比 1 |
| 小地圖移動 | 點畫布上的小地圖 | 同「點一下」 | 小地圖內不做捲動判定 | 無額外回饋 |

目標吸附：落點不在任何目標的命中框內時，找 20 dp 內最近的命中框，把座標改成該框中心。同距離時順序是路人、車輛、武器，與引擎的判定順序一致。開火的按下與拖動也套用吸附。

### 6.2 幹員、IPA、武器

![戰場面板](mockups/12-battle-panels.svg)

| 意圖 | 手機（停靠模式） | 平板（浮動模式） |
|---|---|---|
| 只選一名幹員 | 點幹員鈕 | 點面板上的幹員格 |
| 加入或移出選取 | 長按幹員鈕 400 ms，震動提示 | 長按幹員格 400 ms |
| 畫面置中到幹員 | 400 ms 內連點同一顆幹員鈕兩下 | 無。引擎只在數字鍵上有這個行為，浮動模式不顯示幹員鈕 |
| 全選 | 全選鈕 | 浮動全選鈕 |
| 調 IPA | IPA 鈕開面板。上排選幹員，三條滑桿各佔 56 dp 高的觸控列 | 直接在面板的 IPA 條上按下並左右拖動。每條的觸控區擴成整個行距 28 dp |
| IPA 全開 | IPA 面板的「IPA 全開」鈕 | 用突擊手勢 |
| 選武器、勸服器 | 武器鈕開面板，格子放大到 56 dp，點一下 | 直接點面板的武器格 |
| 全隊使用醫療包或護盾 | 長按武器格 400 ms，動作表選「全隊使用」 | 同左 |
| 丟棄武器 | 動作表選「丟棄」 | 同左 |

IPA 面板與武器面板的畫面內容，取自畫布對應區域的即時影像再放大。覆蓋層不需要知道武器名稱或 IPA 數值，引擎畫什麼，面板就顯示什麼。

### 6.3 系統操作

| 意圖 | 操作 | 送出 |
|---|---|---|
| 暫停與恢復 | 暫停鈕 | P |
| 開系統選單 | 系統鈕，或 Android 返回 | 遊戲未暫停時送 P。關閉選單時再送 P |
| 放棄任務 | 系統選單內，需再確認 | Esc |
| 幹員自毀 | 系統選單內，需再確認 | Ctrl + D |
| 音效、音樂開關 | 系統選單內 | F10、F9 |
| 任務結束後繼續 | 畫布底部的繼續鈕 | Space |

戰場中按 Android 返回不會送 Esc，因為 Esc 在戰場是放棄任務。

## 7. 文字輸入

用到文字輸入的地方只有三處：公司名稱、玩家名稱、存檔名稱。FreeSynd 沒有幹員改名功能，幹員名稱由遊戲指派。

流程：

1. 引擎的文字欄位取得焦點。快照的 `text_capture` 帶出目前文字與長度上限。
2. 覆蓋層顯示輸入鈕。公司設定的命名子面板進入時自動執行下一步，載入與儲存畫面要玩家按「命名」才執行。
3. Rust 經 JNI 呼叫 Java 的 `promptText`。Java 端顯示 `AlertDialog`，內含單行 `EditText`，帶入目前文字，內容超過欄位的位元組數就從尾端刪字（組字中不刪，等輸入法送出選好的字）。對話框標題取自快照的 `text_capture.title`，由各選單的 `touch_extras` 填入：公司設定用命名子面板的標題（「變更公司名稱」「輸入玩家名稱」），載入與儲存用儲存鈕的文字。標題同時當 `EditText` 的提示文字。手機橫向放不下對話框加鍵盤，所以不設 `IME_FLAG_NO_EXTRACT_UI`，讓輸入法改用全螢幕編輯框，提示文字讓玩家在編輯框裡仍看得到正在輸入什麼。
4. 玩家用系統輸入法輸入並按確定。Java 端經 `nativeOnTextPromptResult` 回傳字串，取消則回傳空值。
5. 覆蓋層過濾掉字型沒有的字。有字被過濾時，以 Android Toast 顯示「有 N 個字無法顯示，已略過」。
6. 覆蓋層送出：End、Backspace 重複舊字數次、每個字一個文字事件。
7. 玩家在畫布上看到結果，再按確定或儲存。覆蓋層不代按。

預設存檔名稱：存檔名稱為空時按儲存，覆蓋層先送出 `存檔 MM-DD HH:MM` 的文字事件，再代點儲存。這個格式用到的字必須在字集內。

## 8. 首次啟動、存檔、生命週期

### 8.1 匯入原版資料

![首次啟動](mockups/02-first-run-import.svg)

匯入畫面是 Android 原生介面。此時還沒有原版資料，引擎無法畫任何選單。

| 步驟 | 內容 |
|---|---|
| 啟動檢查 | `synd-data/` 存在且有檢核通過的標記檔就直接進遊戲，否則進匯入畫面 |
| 選擇來源 | 資料夾用 `ACTION_OPEN_DOCUMENT_TREE`，ZIP 檔用 `ACTION_OPEN_DOCUMENT`。兩者都不需要儲存權限 |
| 尋找檔案 | 檔名不分大小寫。從選定位置往下找三層，找到含 `HBLK01.DAT` 的那一層當資料根目錄 |
| 檢核 | 對照 FreeSynd 的 `data/ref/original_data.crc`，共 382 個檔名與 CRC32。清單只含檔名與校驗值，可隨 App 發行 |
| 複製 | 全部通過才複製。寫到 `import_tmp/`，完成後整個目錄改名為 `synd-data/`，檔名統一小寫。原版資料約 11 MB |
| 重建簡報 | 以玩家的資料檔加上 `translations_public/` 的雜湊對照表，在本機產生中文任務簡報。對應桌面版的 `tools/apply_public.py` |
| 失敗 | 列出缺少的檔名與內容不符的檔名，可重新選擇。不做部分匯入 |

Android 11 起，資料夾選擇器不能選內部儲存的根目錄與 `Download` 目錄本身。歡迎畫面的說明要請玩家把資料放在子資料夾。

### 8.2 檔案位置

根目錄是 `AndroidApp::internal_data_path()`，即 App 私有空間。

| 路徑 | 內容 |
|---|---|
| `synd-data/` | 玩家匯入的原版資料 |
| `lang/chinese-tw/` | 本機重建的中文任務簡報 |
| `save/0.fsg` 到 `save/9.fsg` | 十個存檔格，檔名規則同 C++ 版 |
| `save/auto.fsg` | 自動存檔，不出現在十個存檔格內 |
| `freesynd.ini` | 引擎設定 |
| `touch.toml` | 覆蓋層設定：左右手對調、長按開火、震動、浮動元件透明度 |

APK 內只放字型、繁中字串、雜湊對照表、CRC 清單。不放任何原版素材。

### 8.3 生命週期

| 事件 | winit 0.30 的對應 | 動作 |
|---|---|---|
| 視窗建立 | `Event::Resumed` | 建立 wgpu surface 並設定。裝置遺失時重建貼圖 |
| 視窗銷毀 | `Event::Suspended` | 丟棄 surface，保留 device。暫停 cpal 音訊串流。翻譯層強制歸零 |
| 切到背景，戰場中 | 同上 | 遊戲未暫停時送 P。回前景後維持暫停，顯示系統選單，由玩家按繼續 |
| 切到背景，選單中 | 同上 | 寫 `auto.fsg` |
| 進入任務檢討、進入世界地圖 | 無，由畫面代號變化觸發 | 寫 `auto.fsg` |
| 失去焦點但視窗還在 | `WindowEvent::Focused(false)` | 戰場中送 P。winit 0.30 在 Android 是否送出這個事件未查證 |
| 冷啟動 | 無 | `auto.fsg` 比所有存檔格新時，主選單前詢問是否接續 |
| Activity 銷毀 | 無。`MainEvent::Destroy` 只記日誌，事件迴圈不結束 | `MainActivity.onDestroy` 在 `super.onDestroy()` 之前呼叫 `nativeOnDestroy`。執行器在 `about_to_wait` 看到後結束事件迴圈，`android_main` 以 `_exit` 結束行程。一個行程只能建一次事件迴圈，所以不留行程等下一個 Activity。下次開啟是冷啟動 |
| 遊戲執行中從桌面圖示再開 | 無 | 啟動器的 intent 對不上 task 的根（已是 `MainActivity`），系統會把 `ImportActivity` 疊上來。`ImportActivity` 不是 task 的根、又是啟動器 intent 時直接結束，露出原來的遊戲 |

存檔只含公司層進度：資金、領地、幹員、武器、義體、研究（`game/core/gamecontroller.cpp` 的 `saveGameToFile`）。任務進行中的狀態不在存檔內。App 在背景被系統回收時，進行中的任務會遺失，玩家回到進任務前的自動存檔。

## 9. 實作契約

### 9.1 模組邊界

```rust
/// 送進引擎的輸入。語意對應 C++ 的 FS_Event。
pub enum EngineInput {
    /// 絕對座標的滑鼠移動。buttons 是按住中的鍵的位元遮罩。
    MouseMotion { x: i32, y: i32, buttons: u8 },
    /// 相對移動，只在中鍵捲動時使用。引擎以 get_last_mouse_rel_delta() 讀取。
    MouseMotionRel { dx: f32, dy: f32, buttons: u8 },
    MouseDown { x: i32, y: i32, button: MouseButton },
    MouseUp { x: i32, y: i32, button: MouseButton },
    KeyDown { key: KeyCode },
    KeyUp { key: KeyCode },
    /// 文字欄位用，對應 kKeyCode_Text 加 codePoint。
    Text { ch: char },
    /// 設定修飾鍵狀態，對應 isKeyModStatePressed() 的查詢結果。
    Mods { mods: KeyMods },
}

pub enum MouseButton { Left = 1, Middle = 2, Right = 3 }
pub const BTN_LEFT: u8 = 0x01;   // SDL_BUTTON(1)
pub const BTN_MIDDLE: u8 = 0x02; // SDL_BUTTON(2)，同 kMouseMiddleButtonMask
pub const BTN_RIGHT: u8 = 0x04;  // SDL_BUTTON(3)

/// 引擎每幀提供的唯讀快照。座標都是畫布邏輯像素，選單的 Y 已含 640×480 的映射。
pub struct TouchSnapshot {
    pub screen: ScreenId,
    pub canvas: (u16, u16),
    pub zones: Vec<TouchZone>,
    pub hotkeys: Vec<HotKey>,
    pub text_capture: Option<TextCapture>,
    pub battle: Option<BattleSnapshot>,
}

pub enum ScreenId { Main, Conf, Map, Brief, Select, Research, Loading, Gameplay, Debrief, LoadSave, Fli, Logout }

pub struct TouchZone { pub id: u32, pub rect: Rect, pub kind: ZoneKind, pub flags: ZoneFlags, pub label: Option<String> }

pub enum ZoneKind {
    Button,                              // Option、ToggleAction、圖示鈕
    List { pitch: u8, rows: u8 },        // ListBox、TeamListBox、存檔格
    TextField,
    Raw,                                 // 選單自行判定的區域，例如領地圖、簡報小地圖
    AgentSlot(u8),                       // 戰場與隊伍選擇的幹員格，0 到 3
    IpaBar { agent: u8, ipa: u8 },       // ipa：0 腎上腺素、1 感知、2 智力
    SelectAll,
    WeaponCell(u8),                      // 0 到 7
    Minimap,
    MapView,
}

bitflags! { pub struct ZoneFlags: u8 {
    const RIGHT_CLICK  = 1;  // 長按送右鍵
    const RIGHT_DRAG   = 2;  // 長按後拖曳送右鍵拖曳
    const CTRL_VARIANT = 4;  // 長按改送 Ctrl 版本
    const REPEAT       = 8;  // 可按住重複
    const NO_SNAP      = 16; // 不做落點容錯
    const PROMOTE      = 32; // 列入情境快捷列代點
} }

pub struct HotKey { pub key: KeyCode, pub zone: Option<u32>, pub label: String, pub flags: ZoneFlags }
pub struct TextCapture { pub text: String, pub max_bytes: u16, pub title: String }

pub struct BattleSnapshot {
    pub selected: u8,                    // 位元 0 到 3
    pub alive: u8,
    pub paused: bool,
    pub ended: bool,                     // 任務完成或失敗，等待 Space
    pub targets: Vec<Target>,            // 可點目標的命中框，已換成畫布座標
}
pub struct Target { pub rect: Rect, pub kind: TargetKind } // Ped、Vehicle、Weapon

/// 翻譯層。不碰視窗系統，時間由外部傳入，可在桌面以腳本化的觸控序列做單元測試。
impl TouchTranslator {
    pub fn set_viewport(&mut self, window_px: (u32, u32), insets_px: Insets, dp_scale: f32, canvas: (u16, u16));
    pub fn on_touch(&mut self, ev: TouchEvent, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>);
    pub fn on_tick(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>);
    pub fn on_back(&mut self, now_ms: u64, snap: &TouchSnapshot, out: &mut Vec<EngineInput>);
    pub fn on_text_result(&mut self, text: Option<String>, snap: &TouchSnapshot, out: &mut Vec<EngineInput>);
    pub fn force_reset(&mut self, out: &mut Vec<EngineInput>);
    pub fn overlay(&self) -> &OverlayFrame; // 給繪製用：元件矩形、狀態、標記
}
```

`TouchEvent` 來自 winit 的 `WindowEvent::Touch`，帶指標代號、階段、實體像素座標。`dp_scale` 取 `Window::scale_factor()`，第 1 期以實機數值核對它等於 density / 160。

型別的實作在 `rust/crates/fs-touch/src/snapshot.rs`，比上面多了 `ZoneKind::PageText`（簡報內文的左右滑動翻頁）、`ZoneFlags::OFF_HAND`（快捷鈕放在副手側）、`TouchSnapshot::resume_offer`（主選單有可接續的自動存檔，8.3 節）與 `TouchSnapshot::lang`（遊戲語言。覆蓋層自己的文字，即元件、放大面板、系統選單與遊戲層加的快捷鈕標籤，繁中、簡中、日文各用自己的寫法，其餘語言用英文，見 `fs_touch::text`）。`EngineInput` 另有 `App { cmd }`，換成引擎的 `Event::App`，確認接續時送 `app_cmd::RESUME_AUTO_SAVE` 給主選單。快照由 `fs_game::touch::touch_snapshot(&BaseApp<GameState>)` 產生，每幀在事件處理前呼叫一次：

| 來源 | 內容 |
|---|---|
| 目前選單可見且啟用的元件 | 按鈕、清單、文字欄位，代號沿用元件代號，矩形照 `is_mouse_over`（左邊界不含） |
| 選單的快速鍵 | 指向同一元件的熱鍵 |
| 文字欄位焦點 | `text_capture` |
| 各選單的 `touch_extras` | 5.2 節的代點鈕與按住重複、領地圖與簡報小地圖等非元件區、9.7 節的戰場面板、`battle` |

非元件區的代號從 `0x1_0000` 起。測試 `touch_snapshot_*`（`fs-game/src/menus/mission_tests.rs`）以原版資料逐一核對：每個可點區的中心與兩角都落在對應元件或戰場面板的命中判定內，目標框中心經戰場的游標判定抓得到目標。

### 9.2 座標換算

```text
usable   = window − insets（只扣左右瀏海）
scale_px = min(usable.w / canvas.w, usable.h / canvas.h)      實體像素 / 邏輯像素
origin   = usable.origin + (usable.size − canvas.size × scale_px) / 2
logical  = floor((touch_px − origin) / scale_px)
dp       = px / dp_scale
```

- 落在畫布外的觸控只交給覆蓋層元件，不產生引擎事件。
- 送進引擎的座標夾在 `[0, canvas.w − 1] × [0, canvas.h − 1]`。
- 相對位移：`Δlogical = Δtouch_px / scale_px`，保留小數。

### 9.3 門檻常數

| 常數 | 預設值 | 用途 |
|---|---|---|
| `TOUCH_SLOP_DP` | 12 | 點擊與拖曳的分界 |
| `MAP_LONG_PRESS_MS` | 350 | 地圖長按開火 |
| `UI_LONG_PRESS_MS` | 400 | 元件長按：加選、右鍵、動作表、Ctrl 版本 |
| `TAP_MAX_MS` | 500 | 長按開火關閉時，按住超過這個時間再放開不算點擊 |
| `FIRE_LATCH_TAP_MS` | 250 | 開火鈕短按鎖定的上限 |
| `REPEAT_DELAY_MS` | 400 | 按住重複的起始延遲 |
| `REPEAT_INTERVAL_MS` | 80 | 按住重複的間隔 |
| `MOTION_MIN_INTERVAL_MS` | 16 | 滑鼠移動事件的最小間隔 |
| `ZONE_SLOP_DP` | 12 | 選單落點容錯半徑 |
| `TARGET_SNAP_DP` | 20 | 戰場目標吸附半徑 |
| `LIST_ROW_TARGET_DP` | 48 | 清單精選時，手指移動多少換一行 |
| `LIST_CANCEL_DP` | 48 | 清單精選橫向滑出取消的距離 |
| `SWIPE_PAGE_DP` | 48 | 簡報內文滑動翻頁的距離 |
| `EDGE_GUARD_DP` | 16 | 螢幕左右邊緣不收觸控的寬度 |
| `DOCK_MIN_BAR_DP` | 88 | 停靠模式所需的單側黑邊 |
| `MIN_TARGET_DP` | 48 | 元件最小邊長 |
| `EDGE_MARGIN_DP` | 8 | 元件距可用矩形邊緣 |
| `PANEL_DIRECT_MIN_SCALE` | 1.5 | 畫布縮放 dp/px 達到這個值，原版面板才接受直接點 |
| `K_MOUSE_PAN_SPEED` | 3.0 | 引擎中鍵捲動的倍率，沿用 C++ 的值 |
| `PAN_GAIN` | 1.0 | 捲動比例，1.0 表示畫面跟著手指 |
| `OVERLAY_ALPHA_IDLE` | 0.60 | 浮動元件閒置透明度 |
| `OVERLAY_ALPHA_PRESSED` | 0.90 | 浮動元件按下 |
| `OVERLAY_ALPHA_FADED` | 0.25 | 地圖手勢進行中，其他浮動元件 |
| `HAPTIC_TICK_MS` | 10 | 長按成立、鎖定切換、加選的震動 |
| `MARKER_MS` | 300 | 落點標記顯示時間 |
| `ENGINE_DOUBLE_PRESS_MS` | 400 | 引擎自己的數字鍵連按判定，翻譯層不處理，僅列出供測試對照 |

### 9.4 事件序列的寫法

- `Move(p)`：`MouseMotion`，`buttons` 帶目前按住的鍵。
- `Click(B, p)`：`Move(p)`、`MouseDown(B, p)`、`MouseUp(B, p)`。
- `Key(k)`：`KeyDown(k)`、`KeyUp(k)`。
- `Ctrl{ … }`：`Mods(CTRL)`、大括號內的序列、`Mods(空)`。

規則：任何 `MouseDown` 之前都先送 `Move` 到同一點。引擎在滑鼠移動事件裡判定游標下的目標，按下時直接用那個結果。

### 9.5 選單畫面：手勢到事件

`resolve(p)` 是 5.1 節的落點容錯：落在可點區內就用原座標；否則找 `ZONE_SLOP_DP` 內最近、沒有 `NO_SNAP` 的可點區，把座標夾進該區；都沒有就用原座標。

| 手勢 | 條件 | 事件序列 |
|---|---|---|
| 按下 | 落在畫布內 | `Move(resolve(p))` |
| 移動 | 同一指 | `Move(resolve(p))`，受 `MOTION_MIN_INTERVAL_MS` 節流 |
| 放開 | 未觸發長按 | `MouseDown(Left, q)`、`MouseUp(Left, q)`，q 是最後一次 `Move` 的座標 |
| 長按 | 可點區帶 `RIGHT_CLICK`，且不帶 `RIGHT_DRAG` | 成立時 `MouseDown(Right, q)`、`MouseUp(Right, q)`，震動。放開時不再送左鍵 |
| 長按後拖曳 | 可點區帶 `RIGHT_DRAG` | 成立時 `MouseDown(Right, q)`，震動。移動送 `Move(p)`，此時不做容錯。放開送 `MouseUp(Right, p)` |
| 清單精選 | 可點區是 `List`，且行距換算後不足 `LIST_ROW_TARGET_DP` | 按下：`Move(x0, y0)`。移動：`Move(x0, y0 + Δy_dp × pitch / LIST_ROW_TARGET_DP)`，結果夾在清單內。放開：在最後座標送左鍵按下與放開。橫向位移超過 `LIST_CANCEL_DP`：`Move` 到清單外一點，不送點擊 |
| 快捷鈕，熱鍵 | 來自 `hotkeys` | `Key(k)` |
| 快捷鈕，代點 | 來自帶 `PROMOTE` 的可點區 | `Click(Left, 區域中心)` |
| 快捷鈕長按 | 帶 `CTRL_VARIANT` | `Ctrl{ Key(k) }`，之後依 `REPEAT` 重複 |
| 快捷鈕按住 | 帶 `REPEAT` | 首次立即送，`REPEAT_DELAY_MS` 後每 `REPEAT_INTERVAL_MS` 再送 |
| 簡報內文橫向滑動 | `screen == Brief`，起點在內文區，橫向位移 ≥ `SWIPE_PAGE_DP` | 向左滑 `Key(Right)`，向右滑 `Key(Left)` |
| Android 返回 | `screen != Gameplay`，無文字焦點 | `Key(Escape)` |
| Android 返回 | `screen == Main` | 顯示離開確認，確認後 `Key(F5)` |
| 文字輸入結果 | 回傳非空 | `Key(End)`、`Key(Backspace)` 重複舊字數次、每個字一個 `Text` |

清單精選的換算式中，`Δy_dp` 是手指的垂直位移換成 dp，`pitch` 是清單行距的畫布像素。手指移動 `LIST_ROW_TARGET_DP`，送進引擎的游標移動一個行距。行距換算成 dp 已達 `LIST_ROW_TARGET_DP` 的清單不啟用精選，依一般的按下、移動、放開處理。

### 9.6 戰場：手勢到事件

`snap(p)` 是 6.1 節的目標吸附。`in_map(p)` 把座標夾進 `MapView` 區域。

| 手勢 | 條件 | 事件序列 |
|---|---|---|
| 地圖點一下 | 開火模式 Off，接續關 | `Click(Left, snap(p))` |
| 地圖點一下 | 開火模式 Off，接續開 | `Ctrl{ Click(Left, snap(p)) }` |
| 開火開始 | 地圖長按成立，或開火模式非 Off 時按下 | `Move(snap(p))`、`MouseDown(Right, snap(p))` |
| 開火中移動 | 瞄準的手指移動 | `Move(snap(in_map(p)))`，`buttons = BTN_RIGHT` |
| 開火結束 | 瞄準的手指放開，或開火鈕放開，或強制歸零 | `MouseUp(Right, 最後瞄準點)` |
| 突擊 | 開火中，第二指在地圖點一下 | `Move(q)`、`MouseDown(Left, q)`、`MouseUp(Left, q)`、`Move(最後瞄準點)` |
| 捲動開始 | 單指位移 ≥ `TOUCH_SLOP_DP`，或第二指落下 | `MouseDown(Middle, p)` |
| 捲動中 | 手指移動，雙指時取中點位移 | `MouseMotionRel { dx: −Δlogical.x × PAN_GAIN / K_MOUSE_PAN_SPEED, dy: 同理, buttons: BTN_MIDDLE }` |
| 捲動結束 | 所有手指放開 | `MouseUp(Middle, p)` |
| 小地圖點一下 | 落在 `Minimap` | `Click(Left, p)` |
| 幹員鈕點一下 | 第 n 名，n 從 1 起 | `Key(Digit n)` |
| 幹員鈕長按 | 同上 | `Ctrl{ Key(Digit n) }`，震動 |
| 面板幹員格點一下 | 浮動模式 | `Click(Left, 區域中心)` |
| 面板幹員格長按 | 浮動模式 | `Ctrl{ Click(Left, 區域中心) }`，震動 |
| 全選鈕 | 無 | `Key(Digit0)` |
| IPA 滑桿按下 | 比例 f，0 到 1 | `Move(b)`、`MouseDown(Left, b)`，`b = (rect.x + round(f × rect.w), rect.y + rect.h / 2)` |
| IPA 滑桿拖動 | 同上 | `Move(b)`，`buttons = BTN_LEFT` |
| IPA 滑桿放開 | 同上 | `MouseUp(Left, b)` |
| IPA 全開 | 目前幹員 | 腎上腺素、感知、智力三條各送 `Click(Left, (rect.x + rect.w, rect.y + rect.h / 2))` |
| 武器格點一下 | 第 i 格 | `Click(Left, 區域中心)` |
| 武器動作表：全隊使用 | 第 i 格 | `Ctrl{ Click(Left, 區域中心) }` |
| 武器動作表：丟棄 | 第 i 格 | `Click(Right, 區域中心)` |
| 暫停鈕 | 無 | `Key(P)` |
| 開系統選單 | `battle.paused == false` | `Key(P)` |
| 關系統選單 | 選單是自己暫停的 | `Key(P)` |
| 放棄任務 | 已確認 | `Key(Escape)` |
| 幹員自毀 | 已確認 | `Ctrl{ Key(D) }` |
| 繼續鈕 | `battle.ended == true` | `Key(Space)` |
| 音效開關、音樂開關 | 無 | `Key(F10)`、`Key(F9)` |
| 音效音量、音樂音量 | 無 | `Key(Plus)` 或 `Key(Minus)`；音樂加 `Mods(SHIFT)` 包住 |

實作注意：

- 中鍵捲動期間的每個移動事件都要帶 `BTN_MIDDLE`。引擎在 `handleMouseMotion` 裡發現中鍵沒按住就會結束捲動。
- 捲動的負號是因為引擎把滑鼠位移加到視野原點。要讓畫面內容跟著手指走，視野原點要反向移動。
- `MouseDown(Left)` 與 `MouseUp(Left)` 必須成對。引擎用 `isLeftButtonDown_` 判定雙鍵突擊，漏送放開會讓下一次右鍵被當成突擊。
- 引擎在游標進入左側面板時會自己停火。瞄準點夾在地圖區內可以避免手指滑過界時意外停火。
- C++ 的捲動結束會把滑鼠游標移回起點並解除相對模式。這兩個系統呼叫在 Android 是空實作。
- 數字鍵連按置中由引擎以自己的計時判定，翻譯層只管送鍵。

### 9.7 戰場面板的可點區

引擎回報的區域以這張表為準，數值來自 C++ 的座標常數。HD 畫布下戰場面板的座標是否維持不變未查證，以 `hd/640x480` 分支的 `gameplaymenu.cpp` 為準。

| 區域 | 矩形 px | 出處 |
|---|---|---|
| `AgentSlot(n)` | x = (n & 1) × 64，y = (n >> 1) × 100，64×46 | `agentselectorrenderer.cpp` `hasClickedOnAgentSelector` |
| `IpaBar{agent, ipa}` | x = 4 或 68，y = 48 或 148 再加 14 × ipa，56×10 | 同檔 `kIpaBar*` 常數 |
| `SelectAll` | x = 0，y = 90，128×10 | `gameplaymenu.cpp` `handleMouseDown` |
| `WeaponCell(i)` | x = 32 × (i % 4)，y = 207 + 32 × (i / 4)，32×32 | `handleClickOnWeaponSelector` |
| `Minimap` | x = 0，y = 271，寬 128，到畫布底 | `kMiniMapScreenPos` |
| `MapView` | x = 128 起到畫布右緣，全高 | `MapRenderer::kGameplayPanelWidth` |

隊伍選擇畫面的非元件區域（640×400 基準，HD 由引擎套用 Y 映射）：

| 區域 | 矩形 px | 旗標 |
|---|---|---|
| 幹員格 1 到 4 | x 20 到 81 或 82 到 140，y 84 到 150 或 162 到 228 | `RIGHT_CLICK` |
| 全員套用條 | x 20 到 140，y 151 到 161 | `PROMOTE` |
| 武器格 0 到 7 | x = 366 + 32 × (i % 4)，y = 308 + 32 × (i / 4)，32×32 | `RIGHT_DRAG` |

### 9.8 狀態機

![覆蓋層狀態機](mockups/15-overlay-state-machine.svg)

地圖區手勢，以第一根落在 `MapView` 的手指為主：

| 狀態 | 事件 | 條件 | 動作 | 下一狀態 |
|---|---|---|---|---|
| Idle | 按下 | 開火模式 Off | 記錄起點與時間 | Pending |
| Idle | 按下 | 開火模式 Hold 或 Latched | 開火開始 | Aim |
| Pending | 放開 | 位移 < `TOUCH_SLOP_DP`，且未超過 `TAP_MAX_MS` | 地圖點一下 | Idle |
| Pending | 放開 | 超過 `TAP_MAX_MS` | 無 | Idle |
| Pending | 移動 | 位移 ≥ `TOUCH_SLOP_DP` | 捲動開始 | Pan |
| Pending | 第二指按下 | 無 | 捲動開始 | Pan |
| Pending | 計時 | 滿 `MAP_LONG_PRESS_MS`，長按開火開啟 | 開火開始，震動 | Aim |
| Pan | 移動 | 無 | 捲動中 | Pan |
| Pan | 放開 | 還有手指在地圖上 | 以剩下的手指重設基準點 | Pan |
| Pan | 放開 | 最後一指 | 捲動結束 | Idle |
| Aim | 移動 | 瞄準的手指 | 開火中移動 | Aim |
| Aim | 第二指按下後放開 | 位移 < `TOUCH_SLOP_DP` | 突擊 | Aim |
| Aim | 放開 | 瞄準的手指 | 開火結束 | Idle |
| Aim | 開火鈕放開 | 開火模式由 Hold 變 Off | 開火結束。瞄準的手指到放開前不再產生事件 | Idle |
| 任意 | 強制歸零 | 無 | 按住中的右鍵、中鍵依序放開，`Mods(空)` | Idle |

開火模式：

| 狀態 | 事件 | 條件 | 下一狀態 |
|---|---|---|---|
| Off | 開火鈕按下 | 無 | Hold |
| Hold | 開火鈕放開 | 按住 < `FIRE_LATCH_TAP_MS`，且期間沒有進入 Aim | Latched |
| Hold | 開火鈕放開 | 其他 | Off |
| Latched | 開火鈕按下 | 無 | Off |
| 任意 | 強制歸零 | 無 | Off |

覆蓋層模式：

| 模式 | 進入 | 離開 | 觸控去向 |
|---|---|---|---|
| Normal | 預設 | 無 | 元件優先，其餘進翻譯 |
| Panel | IPA 鈕、武器鈕、武器格長按 | 點面板外、關閉鈕、畫面代號改變 | 只有面板與開啟它的按鈕收觸控 |
| SystemMenu | 系統鈕、戰場中按返回、從背景回到戰場、主選單第一次出現且有可接續的自動存檔 | 繼續鈕、返回 | 只有選單收觸控 |
| TextPrompt | 輸入鈕、進入命名子面板 | 對話框回傳 | 由 Android 對話框處理 |
| Suspended | `Event::Suspended` | `Event::Resumed` | 無 |

進入 Panel、SystemMenu、TextPrompt、Suspended，以及快照的畫面代號改變時，都呼叫 `force_reset`。

### 9.9 Java 橋接

`MainActivity` 繼承 `GameActivity`。Rust 以 `AndroidApp::vm_as_ptr()` 與 `activity_as_ptr()` 取得 JNI 入口。

| 方向 | 簽名 | 用途 |
|---|---|---|
| Rust 呼叫 Java | `void promptText(int requestId, String title, String initial, int maxBytes)` | 開輸入對話框 |
| Rust 呼叫 Java | `void haptic(int kind)` | 震動，用 `View.performHapticFeedback`，不需權限 |
| Rust 呼叫 Java | `void toast(int dropped)` | 輸入結果有字被字集濾掉時，提示濾掉幾個字 |
| Rust 呼叫 Java | `void reimportData()` | 回到匯入畫面 |
| Rust 呼叫 Java | `String localeTags()` | Activity 的 `Configuration.getLocales()`，含 Android 13 起的個別 App 語言。`sys_locale` 在 Android 只讀系統屬性，看不到個別 App 語言 |
| Java 呼叫 Rust | `native void nativeOnTextPromptResult(int requestId, String text)`（取消時 `text` 為 null） | 對話框結果 |
| Java 呼叫 Rust | `native void nativeOnInsets(int left, int top, int right, int bottom)` | 安全區，單位實體像素 |
| Java 呼叫 Rust | `native void nativeOnBackPressed()` | Android 返回 |
| Java 呼叫 Rust | `native void nativeOnDestroy()` | Activity 銷毀，見 8.3 節 |

Java 端的字串（匯入畫面、輸入對話框的確定與取消、Toast）放在 `res/values/`（英文，預設）、`res/values-b+zh+Hans/`（簡中）、`res/values-b+zh+Hant/`（繁中）與 `res/values-ja/`（日文）。Android 7 起依語言加文字（script）比對資源，文字沒寫出來時由地區推定，文字不同的資料夾不取用；沒標文字的 `values-zh` 會被推定為簡體，繁體地區（zh-TW、zh-HK）取不到，所以中文一律標文字（Android 文件 Multilingual support 的 Multi-script languages 一節）。Android 依 App 語言挑資源，遊戲在 `user.conf` 的 `language = 0` 時也依 App 語言選語言（`language_from_locales`：`ja` 日文；`zh` 先看文字，Hant 繁體、Hans 簡體，再看地區，TW、HK、MO 繁體，CN、SG、MY 簡體）。兩邊只在沒標地區的 `zh` 不同：Android 推定為簡體，遊戲選繁體中文。App 語言是法、義、德文時，遊戲選用該語言，Java 端沒有這三種字串而顯示英文。其餘語言兩邊都用英文。

匯入流程在獨立的 `ImportActivity` 內完成，不經過 Rust。`DataImporter` 依 APK 內的 `ref/original_data.crc` 把檔案複製到 `import_tmp/`，檔名轉小寫，同時算 CRC32，全部相符才搬進 `synd-data/` 並寫入完成標記。

Java 呼叫 Rust 的回呼在主執行緒，Rust 端只把結果放進佇列，由遊戲迴圈取出後呼叫翻譯層。

## 10. 分期

| 期 | 內容 | 驗收 |
|---|---|---|
| 0 設計簽核 | 本文件與視覺稿。回答第 11 節的問題 | 簽核紀錄寫回本文件 |
| 1 骨架 | Gradle 專案、`MainActivity`、winit 加 wgpu 顯示畫布、cpal 出聲、生命週期、安全區回報、匯入畫面、存檔路徑、輸入對話框 | 真機上匯入資料後看到主選單。切背景再回來畫面正常。對話框可輸入中文並回傳 |
| 2 翻譯層與選單 | `TouchTranslator`、座標換算、落點容錯、情境快捷列、返回鍵、快照的選單部分 | 桌面單元測試涵蓋 9.5 節每一列。真機上不靠任何戰場功能可從主選單走到任務簡報 |
| 3 戰場 | 地圖區狀態機、開火鈕、接續鈕、幹員鈕、IPA 與武器面板、系統選單、任務結束鈕 | 桌面單元測試涵蓋 9.6 節每一列與 9.8 節每個轉移。真機完成第一個任務 |
| 4 各畫面補完 | 清單精選、右鍵長按、右鍵拖曳、按住重複、存檔命名與預設名稱、自動存檔 | 真機上完成買裝備、換義體、研究、存檔、讀檔 |
| 5 手感與真機 | 目標吸附、透明度、左右手對調、震動、平板浮動模式、系統手勢衝突、捲動慣性 | 至少一支 20:9 瀏海手機與一台 16:10 平板。每個手勢連續操作 20 次，記錄誤判次數。使用者 2026-12-10 指示以模擬器驗收，結果見 [platforms.md](../platforms.md)「第 5 期：手勢與版面」 |

翻譯層是純狀態機，第 2、3 期的大部分行為可以在桌面測完。真機測試留給桌面測不到的部分：手指遮擋、門檻手感、系統手勢、輸入法。桌面版另加一個以滑鼠模擬單指觸控的除錯開關，方便開發時試覆蓋層。

## 11. 未決問題

| 編號 | 問題 | 影響 | 建議 |
|---|---|---|---|
| 1 | 地圖長按開火預設開啟或關閉 | 單手可玩性與誤開火的取捨。誤開火會引來警察 | 預設開啟，設定可關。第 5 期依誤判紀錄再定 |
| 2 | 戰場是否維持固定畫布 | C++ 版戰場會把視野擴張到整個視窗（`system_sdl.cpp` `calculateGameViewport`）。本設計依前提採固定畫布，手機兩側黑邊用來放控制列。若改擴張視野，停靠模式不成立，全部改浮動 | 維持固定畫布 |
| 3 | 玩家命名可用的字 | 字集外的字會被丟棄 | 已處理：三種中日文字型包都收該語言通行編碼的全部漢字，見 3.3 節 |
| 4 | 名稱欄位長度以位元組計 | 超過 5 個中文字的公司名稱在存檔時被截斷 | 已處理：不改存檔格式，欄位上限改以位元組計，輸入時就限制，見 3.3 節 |
| 5 | 接受 Gradle 與 Java 膠合層 | GameActivity、檔案選擇、輸入對話框都需要 | 接受。另需決定 minSdk |
| 6 | 任務中途的進度保護 | 背景被回收時任務遺失 | 本期不做。引擎沒有任務快照，屬於引擎功能 |
| 7 | 清單精選是否夠用 | 行距 13 dp 的清單靠滑動選行，實際手感未知 | 要真人試玩才能判斷。不夠用時改成覆蓋層自繪大清單，快照需加清單文字 |
| 8 | 畫布內即時組字 | 目前用對話框，畫面會被遮住 | 不做。若要做，先驗證輪詢 `text_input_state()` 的執行緒安全 |
| 9 | 實體鍵盤、滑鼠、手把 | winit 0.30 的 Android 後端對滑鼠事件只有 TODO | 本期不支援 |
| 10 | 平板 4:3 的上下黑邊 | 目前不利用，一律浮動模式 | 維持 |
| 11 | 存檔備份與匯出 | 存檔在私有空間，解除安裝會消失 | 之後以 `ACTION_CREATE_DOCUMENT` 匯出，另開設計 |
| 12 | android-activity 0.6.1 與 winit 0.30.13 的組合 | 模擬器上已執行：Android 16 的 x86_64 與 arm64-v8a（ARM 轉譯），以及 Android 15 的 16 KB 分頁映像。結果見 [platforms.md](../platforms.md)「Android 執行期驗證」 | 原生 ARM 處理器沒有驗過，列在 platforms.md 的已知限制 |
| 13 | 沉浸模式下的系統返回手勢與邊緣保護寬度 | `EDGE_GUARD_DP` 可能吃掉靠邊的按鈕觸控 | 已處理：覆蓋層元件優先於邊緣保護，見 4.4 節。模擬器上五種邊緣手勢各 20 次都符合預期 |
| 14 | 手指遮住瞄準點 | 開火拖動時看不到目標 | 先靠目標吸附。不夠時加瞄準偏移設定 |

## 12. 出處

查證日期 2026-12-09。

| 內容 | 來源 |
|---|---|
| android-activity 0.6.1 的 `AndroidApp` 方法 | https://docs.rs/android-activity/latest/android_activity/struct.AndroidApp.html （查證時顯示 0.6.1） |
| android-activity 更新紀錄：0.6.0（2024-04-26）、0.6.1（2026-03-30） | https://raw.githubusercontent.com/rust-mobile/android-activity/main/android-activity/CHANGELOG.md |
| NativeActivity 後端的軟鍵盤與文字狀態實作 | https://raw.githubusercontent.com/rust-mobile/android-activity/v0.6.1/android-activity/src/native_activity/mod.rs |
| GameActivity 後端的軟鍵盤、文字狀態、`TextEvent` | https://raw.githubusercontent.com/rust-mobile/android-activity/v0.6.1/android-activity/src/game_activity/mod.rs |
| winit 0.30.12 `Window::set_ime_allowed` 等方法的平台說明 | https://docs.rs/winit/0.30.12/winit/window/struct.Window.html |
| winit 0.30.12 Android 後端的事件處理 | https://raw.githubusercontent.com/rust-windowing/winit/v0.30.12/src/platform_impl/android/mod.rs |
| winit 0.30.12 的相依版本與 feature | https://raw.githubusercontent.com/rust-windowing/winit/v0.30.12/Cargo.toml |
| winit master 的 Android 後端 | https://raw.githubusercontent.com/rust-windowing/winit/master/winit-android/src/event_loop.rs |
| 資料夾與檔案選擇器、Android 11 的限制 | https://developer.android.com/training/data-storage/shared/documents-files |
| GameActivity 繼承 `AppCompatActivity`、可整合 `EditText` | https://developer.android.com/games/agdk/game-activity/get-started |
| 引擎輸入處理 | `freesynd/` 分支 `i18n/zhtw-briefings`，commit `6f34330`，檔案與函式見第 2 節 |
| 方法論 | `~/.claude/knowledge-base/retro-cht/retro-keyboard-to-touch/SKILL.md` |
