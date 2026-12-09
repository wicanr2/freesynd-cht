# 極道梟雄 Rust remake：平台建置與打包

所有建置都在 Docker 內進行。產物放在 `<freesynd-cht 上一層>/.rs-cache/dist/`，不進 repo。原版遊戲資料不進公開發行包；打包腳本的 `--with-data` 只供個人使用。

## 總覽

| 平台 | 腳本 | 建置環境 | 產物 |
|---|---|---|---|
| Linux x86_64 | `rust/packaging/linux-appimage.sh` | `freesynd-rs-build`（Debian bookworm）建執行檔，`freesynd-dist`（Ubuntu 22.04）跑 appimagetool | `<名稱>-x86_64.AppImage` |
| Windows x64 | `rust/packaging/windows-zip.sh` | `freesynd-rs-build` 以 `x86_64-pc-windows-gnu` 交叉編譯，`uv:python3.12` 組 zip | `<名稱>-win64.zip` |
| macOS universal（x86_64 + arm64） | `rust/packaging/macos-app.sh` | `freesynd-rs-macos`（`rust/docker/Dockerfile.macos`：Ubuntu 24.04、osxcross SDK 15.5、Rust 1.100.1）交叉編譯 | `<名稱>-mac-universal.tar.gz`（`.app` 加 `啟用.command`） |
| Android | 待做 | NDK、GameActivity、Gradle | APK |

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

## 驗證

| 平台 | 方法 |
|---|---|
| Linux | Xvfb 加 mesa lavapipe 在容器內啟動 AppImage（`APPIMAGE_EXTRACT_AND_RUN=1`），以輸入腳本走玩家路徑並存畫布 |
| Windows | Wine 加 lavapipe 啟動 exe |
| macOS | 只能做靜態檢查：雙架構、arm64 有 `LC_CODE_SIGNATURE`、只連系統框架。功能需在 Mac 上確認 |
| Android | 模擬器與真機，見 [android/ui-design.md](android/ui-design.md) 第 10 節 |

