# 極道梟雄 Rust remake：平台建置與打包

所有建置都在 Docker 內進行。產物放在 `<freesynd-cht 上一層>/.rs-cache/dist/`，不進 repo。原版遊戲資料不進公開發行包；打包腳本的 `--with-data` 只供個人使用。

## 總覽

| 平台 | 腳本 | 建置環境 | 產物 |
|---|---|---|---|
| Linux x86_64 | `rust/packaging/linux-appimage.sh` | `freesynd-rs-build`（Debian bookworm）建執行檔，`freesynd-dist`（Ubuntu 22.04）跑 appimagetool | `<名稱>-x86_64.AppImage` |
| Windows x64 | `rust/packaging/windows-zip.sh` | `freesynd-rs-build` 以 `x86_64-pc-windows-gnu` 交叉編譯，`uv:python3.12` 組 zip | `<名稱>-win64.zip` |
| macOS universal（x86_64 + arm64） | `rust/packaging/macos-app.sh` | `freesynd-rs-macos`（`rust/docker/Dockerfile.macos`：Ubuntu 24.04、osxcross SDK 15.5、Rust 1.100.1）交叉編譯 | `<名稱>-mac-universal.tar.gz`（`.app` 加 `啟用.command`） |
| Android（arm64-v8a、x86_64） | `rust/packaging/android-apk.sh` | `freesynd-rs-android`（`rust/docker/Dockerfile.android`：`freesynd-rs-build` 加 JDK 17、SDK 36、NDK 29.0.14206865、Gradle 9.9.3） | `<名稱>-android.apk`（debug 簽章） |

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
- Linux 上執行不了 macOS 執行檔，功能要在 Mac 上確認。

## Android

- 映像：`docker build -t freesynd-rs-android:latest -f rust/docker/Dockerfile.android rust/docker`。以 `freesynd-rs-build` 為基底，加 JDK 17、SDK platform 36、build-tools 36.0.0、NDK 29.0.14206865、Gradle 9.9.3。cmdline-tools 比對 SHA-1，Gradle 比對 SHA-256。建置時以 `sdkmanager --licenses` 接受 Android SDK 授權，這是必要步驟；映像只供本機建置。
- 第一次打包加 `--net`，Gradle 相依（AGP 9.5.3、appcompat 1.7.1、games-activity 4.4.0）快取在 `.rs-cache/gradle`；之後不開網路，以 Gradle `--offline` 建置。cargo 的 target 目錄可用 `FSR_ANDROID_TARGET` 改到別處（例如 `/dev/shm`）。
- `libfreesynd.so` 以 NDK 的 `<triple>26-clang` 連結（minSdk 26），連結旗標 `-z max-page-size=16384`。Gradle 專案在 `rust/apps/freesynd-android/android/`，`.so` 與資料由腳本放在 `.rs-cache/android-build/`，經 `-PfsJniLibs`、`-PfsAssets` 交給 Gradle，原始碼目錄不留 `build/`。
- APK 只含 `rust/assets`（字型、翻譯等），不含原版資料。首次啟動由 `ImportActivity` 從資料夾或 zip 匯入，依 `ref/original_data.crc` 逐檔核對 CRC32，全部相符才換上新的 `synd-data/`。路徑配置見 `FilePaths::for_android`（設計文件 8.2 節）。
- 打包腳本內建靜態驗收，失敗就中止：apksigner、aapt2 badging（套件、minSdk 26、targetSdk 36、啟動 Activity）、兩個 ABI 的 `.so`、APK 內沒有原版資料檔名、NEEDED 只有系統程式庫、LOAD 區段與 zipalign 16 KB 對齊、JNI 進入點有匯出。
- 觸控快照由 `fs_game::touch::touch_snapshot_for` 產生（各選單的可點區、熱鍵、文字焦點、戰場面板與目標），Android 與桌面觸控模擬共用。
- 桌面觸控模擬：`FSR_TOUCH_SIM=1`，參數 `FSR_TOUCH_SIM_SIZE`（預設 `2400x1080`）、`FSR_TOUCH_SIM_DP`、`FSR_TOUCH_SIM_INSETS`（左,右，實體像素），滑鼠左鍵當單指，Esc 當返回。`rust/docker/play.sh` 會轉送這些變數，範例腳本 `rust/tests/play/08-touch-sim.txt`。
- 自動存檔（設計文件 8.3 節）：Android 與桌面觸控模擬打開 `GameState::set_auto_save`，切到背景（不在任務中）、進入任務檢討與世界地圖時寫 `save/auto.fsg`。啟動時 `auto.fsg` 比十個存檔格都新，觸控覆蓋層在主選單詢問是否接續，確定後讀入並進世界地圖。覆蓋層以 `Event::App`（C++ 沒有的應用程式指令）通知主選單。桌面一般模式不寫也不問，行為同 C++。兩段式觸控模擬腳本 `rust/tests/play/09-touch-resume-1.txt`、`09-touch-resume-2.txt` 走完整流程；腳本的 `stap 名稱` 點系統選單項目。
- 尚未在模擬器或真機執行：JNI 呼叫、GameActivity 生命週期、inset、匯入流程、切到背景時的處理都還沒有執行期證據，見 worklist `ver-android-runtime`。

## 驗證

| 平台 | 方法 |
|---|---|
| Linux | `rust/packaging/verify-desktop.sh`：Xvfb 加 mesa lavapipe 在容器內啟動 AppImage（`APPIMAGE_EXTRACT_AND_RUN=1`），以 `tests/play/04-accept-mission.txt` 走主選單到戰場再到結算，畫布與開發版逐像素相同 |
| Windows | 同一支腳本：Wine 9 加 lavapipe，經 zip 附的 `play-wine.sh` 啟動，畫布與開發版逐像素相同。`play-wine.sh` 設 `WGPU_BACKEND=vulkan`，因為 Wine 9 的 d3d12 沒有實作 `D3DCompile`，wgpu 的 DX12 後端建裝置會失敗 |
| macOS | 只能做靜態檢查：雙架構、arm64 有 `LC_CODE_SIGNATURE`、只連系統框架。功能需在 Mac 上確認 |
| Android | 模擬器與真機，見 [android/ui-design.md](android/ui-design.md) 第 10 節 |


### Android 執行期驗證

尚未執行。預定做法：

1. 另建模擬器映像 `freesynd-rs-android-emu`：以 `freesynd-rs-android` 為基底，`sdkmanager "emulator" "platform-tools" "system-images;android-36;google_apis;x86_64"`，約再佔 2 到 3 GB。不沿用機器上其他專案的模擬器映像。
2. 容器帶 `--device /dev/kvm --group-add <kvm 的 GID>`、`--network none`，記憶體 6 GB 上下。容器內 `avdmanager create avd`，`emulator -no-window -no-audio -gpu swiftshader_indirect -no-snapshot`，`adb wait-for-device` 後 `adb install -r`。
3. 原版資料：debug APK 可用 `run-as` 逐檔寫進 `files/synd-data/`（檔名小寫）並建完成標記；或把 zip 放進 `/sdcard/Download`，以 `adb shell input` 或 uiautomator 走真的匯入畫面。
4. 操作與觀察：`am start -n io.github.wicanr2.freesyndcht/.ImportActivity`、`adb logcat -s freesynd GameActivity AndroidRuntime`、`adb exec-out screencap -p`、`input tap`、`input keyevent KEYCODE_BACK`／`KEYCODE_HOME` 加 `am start`（暫停與恢復）、`cmd overlay enable com.android.internal.display.cutout.emulation.corner`（瀏海 inset）、`run-as … cat files/game.log`。
5. 16 KB 分頁：改用 SDK 的 16 KB 分頁系統映像，名稱以 `sdkmanager --list` 為準。
