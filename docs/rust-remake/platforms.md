# 極道梟雄 Rust remake：平台建置與打包

所有建置都在 Docker 內進行。產物放在 `<freesynd-cht 上一層>/.rs-cache/dist/`，不進 repo。原版遊戲資料不進公開發行包；打包腳本的 `--with-data` 只供個人使用。

## 總覽

| 平台 | 腳本 | 建置環境 | 產物 |
|---|---|---|---|
| Linux x86_64 | `rust/packaging/linux-appimage.sh` | `freesynd-rs-build`（Debian bookworm）建執行檔，`freesynd-dist`（Ubuntu 22.04）跑 appimagetool | `<名稱>-x86_64.AppImage` |
| Windows x64 | `rust/packaging/windows-zip.sh` | `freesynd-rs-build` 以 `x86_64-pc-windows-gnu` 交叉編譯，`uv:python3.12` 組 zip | `<名稱>-win64.zip` |
| macOS universal（x86_64 + arm64） | `rust/packaging/macos-app.sh` | `freesynd-rs-macos`（`rust/docker/Dockerfile.macos`：Ubuntu 24.04、osxcross SDK 15.5、Rust 1.100.1）交叉編譯 | `<名稱>-mac-universal.tar.gz`（`.app` 加 `啟用.command`） |
| Android（arm64-v8a、x86_64） | `rust/packaging/android-apk.sh` | `freesynd-rs-android`（`rust/docker/Dockerfile.android`：`freesynd-rs-build` 加 JDK 17、SDK 36、NDK 29.0.14206865、Gradle 9.9.3） | `<名稱>-android.apk`（debug 簽章） |

## 遊戲語言

`user.conf` 的 `language` 決定遊戲語言。日文與簡體中文是 Rust 版自有的語言，見 [known-differences.md](known-differences.md)「Rust 自有」。

| `language` | 語言 | 語言檔 | 字型包 | 任務簡報 |
|---|---|---|---|---|
| 0 | 跟隨系統，見下方 | | | |
| 1、2、3 | 法、義、德文 | `lang/french.lng`、`italian.lng`、`german.lng` | 不用 | 原版 `miss1NN.dat`、`miss2NN.dat`、`miss3NN.dat` |
| 4 | 英文 | `lang/english.lng` | 不用 | 原版 `missNN.dat` |
| 5 | 繁體中文 | `lang/chinese-tw.lng` | `fonts/chinese-16.fnt`、`chinese-12.fnt` | `lang/chinese-tw/missNN.txt`；沒有時由原版資料加內嵌譯文產生 |
| 6 | 日文 | `lang/japanese.lng` | `fonts/japanese-16.fnt`、`japanese-12.fnt` | `lang/japanese/missNN.txt`；沒有時用原版英文 |
| 7 | 簡體中文 | `lang/chinese-cn.lng` | `fonts/chinese-cn-16.fnt`、`chinese-cn-12.fnt` | `lang/chinese-cn/missNN.txt`；沒有時用原版英文 |

- 檔案都在 FreeSynd 自有資料夾（`rust/assets`，各平台包內的 `data/`）。法、義、德文的語言檔沿用 C++ 版，另補公司設定 AI 切換鈕的 `CONF_AI_NORMAL`、`CONF_AI_SMART`（C++ 版這三種語言沒有，該鈕顯示「?」）。
- 西文語言的選單用原版字型。觸控覆蓋層的英文標籤用繁中字型包的 ASCII 字形。
- `language = 0` 依序看環境變數 `LC_ALL`、`LC_MESSAGES`、`LANG`，再看作業系統的偏好語言清單（Android 看 App 語言），第一個認得的勝出，都不認得用英文。`ja` 為日文；`zh` 先看文字，`Hant` 繁體、`Hans` 簡體，再看地區，TW、HK、MO 繁體，CN、SG、MY 簡體，只有 `zh` 或地區不在上列時為繁體中文（`fs_platform::language_from_locales`）。
- 各平台的預設：Linux AppImage 與 Windows zip 建立的 `user.conf` 寫 `language = 5`，改成 4 為英文、6 日文、7 簡體中文、0 跟隨系統（Windows zip 的 `README-CHT.txt` 有同樣說明）。macOS 與 Android 沒有預設的 `user.conf`，第一次啟動寫入 `language = 0`，跟隨系統或 App 語言。開發用的 `rust/docker/play.sh --language N` 寫同一個值。
- 字型包收該語言畫面上用到的字（ASCII、語言檔、觸控覆蓋層文字 `fs_touch::text`、簡報譯文、CJK 標點與全形字，日文另收全部假名），加上該語言通行編碼的全部漢字，供玩家取名：繁中 Big5、日文 JIS X 0208、簡中 GB2312。六個檔共約 1.7 MB。語言檔、覆蓋層文字或簡報譯文新增了字，以 `rust/tools/fonts/build-packs.sh` 重新產生（Docker，Noto Sans CJK JP／SC），fs-game 的測試 `every_language_has_glyphs_for_its_text` 檢查缺字。

### 簡報譯文

任務簡報是原作的敘事文字，repo 與公開發行包不收日文與簡體中文譯文，沒有譯文時顯示原版英文。譯者自備的譯文放在自己的 FreeSynd 自有資料夾（開發環境為 `rust/assets`），只供個人使用：

| 語言 | 位置 |
|---|---|
| 日文 | `lang/japanese/miss01.txt` 到 `miss50.txt` |
| 簡體中文 | `lang/chinese-cn/miss01.txt` 到 `miss50.txt` |

格式與繁體中文的 `lang/chinese-tw/missNN.txt` 相同（`MissionBriefing::load_briefing_utf8`）：

```
# 第 1 關（檔頭可有以 # 起頭的註解行）
100
200
|
500
|
主簡報
|
第 1 則情報
|
第 2 則情報
```

- UTF-8，檔尾要有換行（最後一個位元組當成結尾，不會顯示）。
- 第一個 `|` 之前是情報價格，一行一個；第二個 `|` 之前是強化價格。價格照原版 DAT，不翻譯，可從 `tools/apply_public.py` 產生的繁中 `lang/chinese-tw/missNN.txt` 抄。
- 之後是簡報各段，以單獨一行的 `|` 分隔，段數是情報數加 1：主簡報，再依序是各則情報。
- 段內單一換行變成一個空白，連續兩個換行是分段。中日文句子寫在同一行，不要在句中換行，否則會多出空白。
- 畫面換行：遇空白換行，一段沒有空白時在任何字之間換行。日文與簡中另有避頭尾，句讀、括弧收尾、長音與小假名不落在行首，括弧開頭不落在行尾。
- 放入譯文後重跑 `rust/tools/fonts/build-packs.sh`，譯文的字才會收進字型包。打包腳本只在 `--with-data` 時收這兩個資料夾，一般版的包不含。

## Linux AppImage

- 執行檔需要的最高 glibc 是 `GLIBC_2.34`，動態連結只有 `libasound.so.2`。Vulkan、EGL、X11、Wayland 都在執行時以 `dlopen` 載入，用主機的驅動，不打包。
- 容器不開網路，appimagetool 不能自行下載 type2 runtime。runtime 事先放在 `.rs-cache/appimage/runtime-x86_64`：可以從既有的 AppImage 擷取 `--appimage-offset` 之前的位元組，或開網路從 `github.com/AppImage/type2-runtime` 下載一次。
- `AppRun` 每次啟動改寫 `~/.config/freesynd-zhtw/freesynd.ini`：`freesynd_data_dir` 指向包內資料，`data_dir` 優先用包內的 `synd-data/`，否則沿用 ini 裡原本的 `data_dir`，再否則用 `~/.config/freesynd-zhtw/synd-data`。`user.conf` 只在不存在時建立，預設繁體中文、`hd-crisp`。
- 設定與存檔資料夾與 C++ 版相同，存檔格式相同，兩版可互讀。

## Windows zip

- Rust 的 `windows-gnu` 目標靜態連結 libgcc，exe 只匯入 Windows 系統 DLL。腳本以 `objdump -p` 檢查匯入表，出現非系統 DLL 就中止。
- 包內檔名一律 ASCII。繁中 Windows 的解壓工具把沒有 UTF-8 旗標的中文檔名當 CP950 解讀，會解出亂碼或直接略過該檔。

| 檔案 | 編碼 | 用途 |
|---|---|---|
| `PLAY-ZHTW.bat` | CP950、CRLF、無 BOM，開頭 `chcp 950` | 檢查 `synd-data\HSPR-0.DAT`，以 `-i . -u .` 啟動 |
| `README-CHT.txt` | UTF-8 with BOM、CRLF | 說明 |
| `play-wine.sh` | UTF-8、LF | Linux 以 Wine 啟動 |
| `freesynd.ini`、`user.conf` | ASCII、CRLF | 相對路徑 `data`、`synd-data` |

- 組包與編碼自檢在同一支 python 內完成：zip 內檔名為 ASCII、`.bat` 能以 CP950 解碼且無 BOM、`.txt` 有 BOM、兩者沒有只用 LF 的行。

## macOS

- 兩個架構各編一次（`x86_64-apple-darwin`、`aarch64-apple-darwin`），`lipo` 合成 universal。最低系統版本 11.0。
- 連結器用 osxcross 的 `<arch>-apple-darwin24.5-clang`，`SDKROOT` 指向映像內的 SDK。相依都是純 Rust 加系統框架（Metal、CoreAudio 經 objc2），不需要 bindgen。
- 打包前的靜態驗收（腳本內建，失敗就中止）：雙架構；arm64 有 `LC_CODE_SIGNATURE`（ld64 自動加的 ad-hoc 簽章，沒有它 Apple Silicon 會以 `Killed: 9` 拒絕）；只連 `/usr/lib/` 與 `/System/Library/`。
- 封包本身不簽。玩家放進原版資料等於改動封包，所以附 `啟用.command`：清除隔離屬性並 `codesign --force --deep -s -`。用 tar.gz 交付以保留執行權限，中文檔名在 tar 內不會有 zip 的編碼問題。
- 資料位置照 C++：FreeSynd 自有資料在 `Contents/Resources/`，原版資料在 `Contents/Resources/data/`，設定與存檔在 `~/.freesynd/`。
- `RUSTUP_TOOLCHAIN` 蓋過 `rust-toolchain.toml`，映像只裝 minimal 工具鏈，不需要 clippy、rustfmt。
- SDK 授權只允許在 Apple 硬體上使用：映像只供本機自用，不推送、不散布。
- Linux 上執行不了 macOS 執行檔。macOS 版的驗收範圍定為 osxcross 交叉編譯加上述靜態檢查（使用者 2026-12-10 決定，不推送、不走 CI），沒有在 Mac 上執行過，能否啟動與功能是否正常都未確認。

## Android

- 映像：`docker build -t freesynd-rs-android:latest -f rust/docker/Dockerfile.android rust/docker`。以 `freesynd-rs-build` 為基底，加 JDK 17、SDK platform 36、build-tools 36.0.0、NDK 29.0.14206865、Gradle 9.9.3。cmdline-tools 比對 SHA-1，Gradle 比對 SHA-256。建置時以 `sdkmanager --licenses` 接受 Android SDK 授權，這是必要步驟；映像只供本機建置。
- 第一次打包加 `--net`，Gradle 相依（AGP 9.5.3、appcompat 1.7.1、games-activity 4.4.0）快取在 `.rs-cache/gradle`；之後不開網路，以 Gradle `--offline` 建置。cargo 的 target 目錄可用 `FSR_ANDROID_TARGET` 改到別處（例如 `/dev/shm`），建置目錄與輸出目錄可用 `FSR_ANDROID_WORK`、`FSR_DIST_DIR` 改到別處，試建置時不覆蓋 `.rs-cache/dist/` 的交付檔。
- `libfreesynd.so` 以 NDK 的 `<triple>26-clang` 連結（minSdk 26），連結旗標 `-z max-page-size=16384`。Gradle 專案在 `rust/apps/freesynd-android/android/`，`.so` 與資料由腳本放在 `.rs-cache/android-build/`，經 `-PfsJniLibs`、`-PfsAssets` 交給 Gradle，原始碼目錄不留 `build/`。
- APK 只含 `rust/assets`（字型、翻譯等），不含原版資料。首次啟動由 `ImportActivity` 從資料夾或 zip 匯入，依 `ref/original_data.crc` 逐檔核對 CRC32，全部相符才換上新的 `synd-data/`。路徑配置見 `FilePaths::for_android`（設計文件 8.2 節）。
- 完整版（`--with-data <原版資料目錄>`，只供個人使用）：`rust/packaging/android-bundle-data.py` 在建置時用同一份 CRC 清單核對，全部相符才把小寫檔名的資料與檢核標記 `fsr-verified` 放進 `assets/synd-data/`，有一個缺檔或不符就中止。`GameFiles.installAssets` 把它當一般 APK 資料複製到私有空間，標記檔最後寫；`ImportActivity` 發現 APK 內附資料就在背景安裝後直接進遊戲，不顯示選檔按鈕。靜態驗收改成檢查原版資料只出現在 `assets/synd-data/`、數量等於 CRC 清單加標記檔。
- 打包腳本內建靜態驗收，失敗就中止：apksigner、aapt2 badging（套件、minSdk 26、targetSdk 36、啟動 Activity）、Java 字串的四組語系與鍵、兩個 ABI 的 `.so`、APK 內沒有原版資料檔名、NEEDED 只有系統程式庫、LOAD 區段與 zipalign 16 KB 對齊、JNI 進入點有匯出。
- 觸控快照由 `fs_game::touch::touch_snapshot_for` 產生（各選單的可點區、熱鍵、文字焦點、戰場面板與目標），Android 與桌面觸控模擬共用。
- 桌面觸控模擬：`FSR_TOUCH_SIM=1`，參數 `FSR_TOUCH_SIM_SIZE`（預設 `2400x1080`）、`FSR_TOUCH_SIM_DP`、`FSR_TOUCH_SIM_INSETS`（左,右，實體像素），滑鼠左鍵當單指，Esc 當返回。`rust/docker/play.sh` 會轉送這些變數，範例腳本 `rust/tests/play/08-touch-sim.txt`。
- 自動存檔（設計文件 8.3 節）：Android 與桌面觸控模擬打開 `GameState::set_auto_save`，切到背景（不在任務中）、進入任務檢討與世界地圖時寫 `save/auto.fsg`。啟動時 `auto.fsg` 比十個存檔格都新，觸控覆蓋層在主選單詢問是否接續，確定後讀入並進世界地圖。覆蓋層以 `Event::App`（C++ 沒有的應用程式指令）通知主選單。桌面一般模式不寫也不問，行為同 C++。兩段式觸控模擬腳本 `rust/tests/play/09-touch-resume-1.txt`、`09-touch-resume-2.txt` 走完整流程；腳本的 `stap 名稱` 點系統選單項目。
- 模擬器上的執行期驗證見下方「Android 執行期驗證」。驗收範圍定為模擬器（使用者 2026-12-10 決定），沒有在真機上執行過，剩下的限制列在該節最後。

## 驗證

| 平台 | 方法 |
|---|---|
| Linux | `rust/packaging/verify-desktop.sh`：Xvfb 加 mesa lavapipe 在容器內啟動 AppImage（`APPIMAGE_EXTRACT_AND_RUN=1`），以 `tests/play/04-accept-mission.txt` 走主選單到戰場再到結算，畫布與開發版逐像素相同。加 `--full` 驗內附原版資料的完整版，容器不掛原版資料 |
| Windows | 同一支腳本：Wine 9 加 lavapipe，經 zip 附的 `play-wine.sh` 啟動，畫布與開發版逐像素相同。`play-wine.sh` 設 `WGPU_BACKEND=vulkan`，因為 Wine 9 的 d3d12 沒有實作 `D3DCompile`，wgpu 的 DX12 後端建裝置會失敗 |
| macOS | 只做靜態檢查：雙架構、arm64 有 `LC_CODE_SIGNATURE`、最低系統版本 11.0、只連系統框架；另以 `grep -a` 確認兩個架構都含當次新增的字串（例如覆蓋層英文標籤）。沒有在 Mac 上執行過 |
| Android | 模擬器：`rust/packaging/android-emu.sh`，見下節。真機沒有測試 |


### Android 執行期驗證

模擬器由 `rust/packaging/android-emu.sh` 管理，跑在 `freesynd-rs-android` 容器內（KVM，預設 `--network none`），不另建映像。

| 項目 | 內容 |
|---|---|
| 準備 | `android-emu.sh setup` 下載 emulator、platform-tools 與系統映像，要網路。SDK 約 5.2 GB（再加 16 KB 分頁映像為 8.9 GB）、AVD 約 3.6 GB，預設放 `/dev/shm`，主機重開機後要重跑。`FSR_EMU_SDK`、`FSR_EMU_AVD`、`FSR_EMU_SHARE` 指到磁碟（例如 `.rs-cache/android-emu/`）就能保留 |
| 系統映像 | `system-images;android-36;google_apis;x86_64`（Android 16），內建 ARM 轉譯（`ro.dalvik.vm.native.bridge=libndk_translation.so`）。16 KB 分頁用 `system-images;android-35;google_apis_ps16k;x86_64`（Android 15，同樣有 ARM 轉譯），`FSR_EMU_AVD` 另給一個目錄。手機規格 1080x2400、420 dpi、沒有實體鍵盤 |
| 空間 | 模擬器開機時要 7.4 GB 可用空間給 userdata 分割區，這是系統映像的下限 |
| 安裝 | `android-emu.sh adb install -r /apk/<名稱>-android.apk`，`/apk` 是 `.rs-cache/dist`（唯讀）。加 `--abi arm64-v8a` 改裝 arm64 的 `.so`，由 ARM 轉譯執行，`pm dump` 的 `primaryCpuAbi` 為 `arm64-v8a` |
| 網路 | `FSR_EMU_NET=1` 時容器開 bridge 網路。Gboard 的注音要連網下載語言資料，測中文輸入時要開 |
| 系統語言 | `adb root` 後 `setprop persist.sys.locale zh-TW`，再 `adb shell stop`、`adb shell start` 重啟 framework |
| 原版資料 | zip 放進 `FSR_EMU_SHARE`（預設 `/dev/shm/fsr-android-share`，容器內 `/share`），`adb push /share/synd-data.zip /sdcard/Download/`，再走真的匯入畫面 |
| 觀察 | `adb logcat -s freesynd`、`adb exec-out screencap -p > /share/<檔名>`、`input tap`、`input keyevent 4`（返回）、`input keyevent 3`（HOME）。Toast 只顯示 2 秒，要在裝置端以迴圈連續 `screencap -p /data/local/tmp/<檔名>` 再 `adb pull`。截圖含原版畫面，留在 `/share`，不進 repo |
| 結束 | `android-emu.sh stop`：`adb emu kill` 後移除容器。強制移除會留下 AVD 鎖檔，`start` 會先清掉 |

2026-12-10 以 x86_64 APK 驗證的結果：

| 項目 | 結果 |
|---|---|
| 匯入 | 沒有資料時進匯入畫面。從系統選檔器選 zip，核對 382 個檔的 CRC32 後複製，接著進開場動畫 |
| 啟動流程 | 開場動畫、標題、主選單。返回鍵可略過開場 |
| 選單觸控 | 公司設定、世界地圖、任務簡報、隊伍選擇。快捷列顯示各畫面的鈕，例如世界地圖的「上一個領地」「下一個領地」、簡報的「下一頁」、隊伍選擇的「全員套用」 |
| 戰場觸控 | 點地面移動、全選後移動、武器面板選槍、地圖長按開火：準星與開火鈕亮起，彈藥條減少 |
| 返回鍵 | 子選單送 Esc。主選單詢問是否離開。戰場叫出系統選單並暫停 |
| 文字輸入 | `promptText` 往返 ASCII 與全形「～」「…」。對話框標題是面板標題，例如「變更公司名稱」。橫向時輸入法用全螢幕編輯框。字型沒有的字被略過，系統日誌有 Toast 紀錄 |
| 切到背景 | HOME 後寫 `auto.fsg`。從桌面圖示再開，回到同一個行程與畫面 |
| Activity 銷毀 | 開發者選項「不保留活動」下按 HOME：事件迴圈結束，行程以 0 結束。再開是冷啟動，主選單詢問是否接續，確定後讀入 `auto.fsg` 進世界地圖 |
| 退出遊戲 | 主選單「退出遊戲」回到桌面，行程以 0 結束 |
| 安全區 | `cmd overlay enable com.android.internal.display.cutout.emulation.corner` 開角落瀏海：回報左 inset 126 px，覆蓋層與畫布在安全區內重新排版 |
| App 語言 | `cmd locale set-app-locales io.github.wicanr2.freesyndcht --locales zh-TW` 後重開，日誌為「App 語言：zh-TW」 |

「不保留活動」對應 `settings put global always_finish_activities 1`。ActivityManager 只在開機時讀這個設定（設定 App 另外呼叫 `setAlwaysFinish` 通知），所以寫入後要 `adb reboot`。

同日以 release APK（`極道梟雄-rust-android.apk`，版本 `0.1.0-2188f0c`）驗證 ABI、分頁大小與中文輸入的結果：

| 項目 | 環境 | 結果 |
|---|---|---|
| arm64-v8a | Android 16，`--abi arm64-v8a`，ARM 轉譯 | 匯入、開場、主選單、公司設定、世界地圖、簡報、隊伍選擇。進戰場後點地面，1 號幹員走到定點 |
| 注音輸入 | 同上，系統語言 zh-TW，開網路 | Gboard 顯示注音鍵盤，點按組字後從候選字列選字。對話框送出「中華」，「華」不在字型字集內被略過，欄位留下「中」 |
| Toast | 同上 | 畫面下方顯示「有 1 個字無法顯示，已略過」約 2 秒 |
| 16 KB 分頁，x86_64 | `google_apis_ps16k`（Android 15），`getconf PAGE_SIZE` 為 16384 | 匯入、開場、主選單，進戰場後點地面移動幹員 |
| 16 KB 分頁，arm64-v8a | 同上，`--abi arm64-v8a`，ARM 轉譯 | 主選單接續 x86_64 版寫下的 `auto.fsg` 進世界地圖，進戰場後點地面移動幹員 |

遊戲畫面與選單快捷鈕跟著遊戲文字（語言檔）。覆蓋層自己的文字（「返回」「暫停」「武器」「開火」「上一個領地」等）與 Java 端的字串也依語言切換：

| 部分 | 繁中 | 簡中 | 日文 | 其他語言 | 實作 |
|---|---|---|---|---|---|
| 覆蓋層的元件、放大面板、系統選單與確認框 | 繁中 | 簡中 | 日文 | 英文 | `fs_touch::text`，語言取 `TouchSnapshot::lang` |
| 遊戲層加的快捷鈕（上一個與下一個領地、上一頁與下一頁、全員套用） | 繁中 | 簡中 | 日文 | 英文 | `fs_game::touch::extra_label`，文字同樣在 `fs_touch::text` |
| Java 端（匯入畫面、輸入對話框的確定與取消、Toast） | `res/values-b+zh+Hant/` | `res/values-b+zh+Hans/` | `res/values-ja/` | `res/values/`（英文） | Android 依 App 語言挑資源 |

英文標籤一律大寫，中間有空白的長標籤可在鈕上折成兩行，見 [android/ui-design.md](android/ui-design.md) 4.3 節。中日文標籤沒有空白，放不下時縮小字級；2400×1080、2.625 dp/px 的手機上四種語言都放得進元件（fs-platform 的測試 `overlay_labels_fit_their_boxes`）。

Java 端的中文一律標文字。Android 7 起依語言加文字（script）比對資源，文字沒寫出來時由地區推定，文字不同的資料夾不取用；沒標文字的 `values-zh` 會被推定為簡體，zh-TW、zh-HK 取不到而顯示英文（Android 文件 Multilingual support 的 Multi-script languages 一節）。所以繁中放 `values-b+zh+Hant`，簡中放 `values-b+zh+Hans`。遊戲的 `language_from_locales` 規則相同，只有沒標地區的 `zh` 不同：Android 推定為簡體，遊戲選繁體中文。`android-apk.sh` 建置前檢查語系資料夾只有這三組、每組的鍵與 `values/` 相同，建置後以 `aapt2 dump resources` 確認四組語系都在。

2026-12-22 以 cfcca93（完整版與一般版 APK）在 x86_64 模擬器（Android 16，2400×1080）上驗證四種語言：

| App 語言 | 一般版的匯入畫面 | 主選單、地圖、簡報、隊伍選擇、戰場、系統選單 |
|---|---|---|
| ja | 日文 | 日文，簡報內文為原版英文 |
| zh-CN | 簡體中文 | 簡體中文，簡報內文為原版英文 |
| zh-TW | 繁體中文 | 繁體中文 |
| zh-HK | 繁體中文 | 沒有走 |
| en-US | 英文 | 英文 |

完整版第一次啟動不經匯入畫面，382 個檔安裝到私有空間後直接進遊戲。

名稱欄位（c8f6ad5）：Gboard 注音逐字選 7 個字，編輯框停在 5 個字（15 位元組），按 DONE 後遊戲欄位顯示同樣 5 個字；英文停在 16 個字。模擬器開網路後要以 `cmd wifi connect-network AndroidWifi open` 連上虛擬 Wi-Fi，Gboard 才會下載注音字典。

以下是加入日文與簡體中文之前的驗證紀錄。2026-12-10 以 0c7ae6e 的 APK 在 x86_64 模擬器（Android 16）上驗證語言切換（en 的匯入步驟用 bceac69 的 APK，英文字串與 0c7ae6e 相同）：

| App 語言 | 結果 |
|---|---|
| en | 匯入畫面英文。從 zip 匯入後，主選單、離開確認、接續確認、世界地圖、簡報、隊伍選擇、戰場、系統選單、放棄任務確認、武器面板的覆蓋層標籤都是大寫英文。公司名稱輸入框標題 CHANGE COMPANY NAME，按鈕 CANCEL、OK，送出 ACME 後遊戲欄位顯示 ACME |
| zh-TW | 匯入畫面與「正在檢查與複製…」為中文，之後開場字幕、主選單、接續確認、世界地圖、戰場系統選單都是中文。輸入框標題「變更公司名稱」，按鈕「取消」「確定」 |
| zh-CN、zh-HK、zh-Hant-TW | 匯入畫面中文 |
| ja | 匯入畫面英文 |

英文的 Toast 沒有觸發：要送出字型沒有的字，`adb shell input text` 只能送 ASCII。桌面觸控模擬（`FSR_TOUCH_SIM_DP=2.625 rust/docker/play.sh --language 4 rust/tests/play/08-touch-sim.txt`）的主選單、離開確認、隊伍選擇與戰場畫面，標籤與模擬器相同。

#### 第 5 期：手勢與版面

設計文件第 10 節第 5 期以模擬器驗收，輸入由 `adb shell input` 送出，每項 20 次。點地面與長按開火用 75fd8b2 的 APK，手機其餘項目用 c8f6ad5，平板用 2ee8f3d；之後的改動只動到浮動模式的元件擺放與稅率快捷鈕的文字。手機為 2400×1080、420 dpi（`FSR_EMU_DEVICE=phone`），平板為 2560×1600、320 dpi（`tablet`），系統導覽設為手勢。

| 裝置 | 項目 | 次數 | 誤判 | 判定方式 |
|---|---|---|---|---|
| 手機 | 單指拖曳捲動 150 ms、600 ms | 各 20 | 0 | 相位相關量地圖位移，每次都是 (370, 184) px；手指移動 (400, 200) px 扣掉 12 dp 門檻為 (372, 186) |
| 手機 | 放開後不續動（沒有捲動慣性，同 C++） | 40 | 0 | 放開後 1 秒的兩張截圖位移為 0 |
| 手機 | 點地面移動 | 20 | 0 | 錄影中綠色落點圈 20 次 |
| 手機 | 長按地圖開火，附震動 | 20 | 0 | 錄影中準星 20 次，`dumpsys vibrator_manager` 有 20 筆 |
| 手機 | 長按幹員鈕加選，附震動 | 20 | 0 | 按鈕顏色交替，震動 20 筆 |
| 手機 | 暫停鈕：中央側 x=2345、邊緣保護帶內 x=2372 | 各 20 | 0 | 按鈕顏色交替 |
| 手機 | 幹員鈕，保護帶內 x=28 | 20 | 0 | 選取顏色交替 |
| 手機 | 從右緣滑過開火鈕 | 20 | 0 | 開火鈕沒有鎖定 |
| 手機 | 左緣、右緣滑入一次 | 各 20 | 0 | 只出現暫時的系統列，遊戲沒有收到返回 |
| 手機 | 左緣、右緣連續滑入兩次 | 各 20 | 0 | 返回，系統選單開啟 |
| 手機 | 下緣上滑一次 | 20 | 0 | 只出現系統列，沒有離開遊戲 |
| 手機 | 目標吸附 | 79 點 | 0 | 沿車輛的水平與垂直線每 8 px 點一次：命中框外 52 px（20 dp）內吸到框中心，框內保留落點，再遠不吸附 |
| 平板 | 拖曳捲動、暫停鈕、保護帶內暫停鈕、開火鈕鎖定 | 各 20 | 0 | 同手機 |
| 平板 4:3（`wm size 2048x1536`） | 浮動模式的系統鈕開與關 | 20 | 0 | 畫面壓暗與恢復 |

| 版面 | 結果 |
|---|---|
| 瀏海（`cutout.emulation.tall`、`corner`、`double`） | 戰場與選單的元件都在安全區內 |
| 左右手對調（`touch.toml` 的 `swap_hands = true`） | 兩側欄位互換，畫布不動 |
| 平板 16:10 | 選單與戰場都是停靠模式 |
| 平板 4:3 | 選單是浮動模式；戰場擴張視野後兩側仍有黑邊，是停靠模式。浮動模式的元件不蓋住遊戲按鈕（fs-game 的測試 `floating_overlay_does_not_cover_game_widgets`） |

2026-12-22 以 bbd6cc3 的完整版 APK 補驗：

| 項目 | 結果 |
|---|---|
| 讀入打完第 1 關的存檔，世界地圖選到己方領地 | 快捷鈕出現「稅 -」「稅 +」。「稅 +」按兩下，30% 變 32%；長按「稅 -」以 10% 為單位連續調降 |
| 1920×1080、480 dpi（16:9，浮動模式）的改名面板 | 輸入鈕在面板下方，「確定」「取消」都沒有被蓋住 |
| 日文、簡體中文第 1 關簡報（9477777 的完整版 APK，內含玩家自備譯文） | 從主選單經世界地圖進簡報，譯文與換行正常 |

模擬器測不到的部分：

- 震動的觸感：模擬器只有震動紀錄（長按為 `HEAVY_CLICK`，切換為 `CLICK`），強弱要在真機上感覺。
- 原生 ARM 處理器：arm64-v8a 的 `.so` 在模擬器上經 ARM 轉譯執行，記憶體順序與效能要在真機確認。
- 手感：手指遮住瞄準點、清單滑動選行是否順手、長按門檻是否合適，要真人試玩。
- `adb shell input` 送的是單指、直線、沒有抖動的觸控，真人手指的誤觸率會比表中高。
